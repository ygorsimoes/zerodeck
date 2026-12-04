#!/usr/bin/env bash
# Download, verify and install ZeroDeck on a Steam Deck.
#
# Normally started by `ZeroDeck-Install.desktop` or the release asset of the same name. Everything
# is downloaded as the invoking user; `sudo` is used only for the packaged bootstrap after the signed
# manifest, both archives and the build identity have been verified.
set -euo pipefail

PROGRAM="install.sh"
CHANNEL="stable"
METADATA_URL="https://raw.githubusercontent.com/ygorsimoes/zerodeck/channels"
TARGETS_URL="https://github.com/ygorsimoes/zerodeck/releases/download"
TRUSTED_KEYS="__ZERODECK_TRUSTED_KEYS__"
INSTALLER_TAG="__ZERODECK_TAG__"
INSTALLER_SHA256="__ZERODECK_INSTALLER_SHA256__"
TRUSTED_ROOT=""
ASSUME_YES=0
CHECK_ONLY=0
ALLOW_HTTP=0
UNINSTALL=0
RETAIN=""
REMOVE_STEAM_DEBUGGING=0
ADD_PATH=0
FORCE_REINSTALL=0
# Root of the managed installation. Production is fixed; the release tests redirect it.
INSTALL_ROOT="${ZERODECK_INSTALL_ROOT:-/home/.zerodeck}"
# A versioned Desktop launcher pins its own release here, so it can never install another tag.
PINNED_TAG="${ZERODECK_INSTALL_PINNED_TAG:-}"
# Signed, release-specific authorization published beside the channels. When present the installer
# freezes these digests and never follows the mutable channel pointer.
DESCRIPTOR_URL="${ZERODECK_INSTALL_DESCRIPTOR_URL:-}"
DESCRIPTOR_SIG_URL="${ZERODECK_INSTALL_DESCRIPTOR_SIG_URL:-${DESCRIPTOR_URL}.sig}"
# `ask` (default), `yes` or `no`. Only an explicit opt-in changes Steam's user-owned marker.
STEAM_DEBUGGING="ask"
# Desktop actions written by this run and the ones the installed controller cannot support.
MENU_INSTALLED=()
MENU_UNAVAILABLE=()
MENU_ENTRIES=()
# `~/.local/bin/zerodeck` when this run created (or already owned) it.
USER_BIN_DIR=""
USER_COMMAND=""
# `1` only when this run created the link, so uninstall can preserve a pre-existing one.
LINK_CREATED=0
LINK_TARGET=""
MAX_MANIFEST_BYTES=$((1024 * 1024))
MAX_SIGNATURE_BYTES=$((64 * 1024))
MAX_DOWNLOAD_SECONDS=900
# Room for the two archives plus the verified manual extraction and filesystem overhead.
MIN_FREE_KIB=$((64 * 1024))

usage() {
    cat >&2 <<EOF
usage: ${PROGRAM} [options]

Install or repair ZeroDeck on a Steam Deck.

  --channel stable|testing   Signed loader channel (default: stable)
  --check                    Verify the release and print the plan without installing
  --yes                      Skip the confirmation prompt
  --trusted-root PATH        Use another pinned keys file (default: embedded keys)
  --metadata-url URL         Signed channel directory (default: project channels branch)
  --targets-url URL          Release asset directory (default: project releases)
  --allow-http               Allow plain HTTP (local tests only; never use for a real install)
  --enable-steam-debugging   Create Steam's CEF marker after an explicit decision (restart required)
  --no-enable-steam-debugging
                             Never change Steam's CEF marker (the default when noninteractive)
  --uninstall [--retain DIR] Remove the managed installation and keep user data
  --remove-steam-debugging   Also remove a CEF marker that ZeroDeck created (uninstall only)
  --add-path                 Add ~/.local/bin to the shell PATH with marked, reversible blocks
                             (~/.bashrc and ~/.profile for Bash; ~/.zshrc for Zsh)
  --force-reinstall          Run the host transaction even when the same build is installed
  --help                     Show this message

The installer shows the launcher tag, channel and selected release before it downloads the archives.
It then asks for confirmation and for the password of your desktop account (the input is invisible);
if you never set one, cancel and run \`passwd\` in Konsole first.
EOF
    exit 2
}

die() {
    echo "${PROGRAM}: error: $*" >&2
    exit 1
}

info() {
    echo "${PROGRAM}: $*"
}

warn() {
    echo "${PROGRAM}: warning: $*" >&2
}

need_value() {
    [[ $# -ge 2 && -n "$2" ]] || die "$1 requires a value"
}

installer_label() {
    case "${INSTALLER_TAG}" in
        "") printf 'development build' ;;
        *) printf '%s' "${INSTALLER_TAG}" ;;
    esac
}

target_home() {
    if [[ -n "${ZERODECK_INSTALL_USER_HOME:-}" ]]; then
        printf '%s' "${ZERODECK_INSTALL_USER_HOME}"
        return 0
    fi
    if [[ "$(id -u)" -eq 0 && -n "${SUDO_USER:-}" ]] && command -v getent >/dev/null 2>&1; then
        local home
        home="$(getent passwd "${SUDO_USER}" | cut -d: -f6)"
        if [[ -n "${home}" ]]; then
            printf '%s' "${home}"
            return 0
        fi
    fi
    printf '%s' "${HOME}"
}

controller_path() {
    printf '%s' "${ZERODECK_INSTALL_CONTROLLER:-/home/.zerodeck/bin/zerodeckctl}"
}

user_bin_dir() {
    printf '%s' "${ZERODECK_INSTALL_USER_BIN_DIR:-${XDG_BIN_HOME:-$(target_home)/.local/bin}}"
}

path_missing() {
    local directory="$1"
    case ":${PATH}:" in
        *":${directory}:"*) return 1 ;;
    esac
    return 0
}

sudo_prefix() {
    if [[ "$(id -u)" -eq 0 ]]; then
        printf ''
    else
        printf 'sudo '
    fi
}

# A desktop entry interpolates the controller path into an Exec line, so only a plain absolute path
# is accepted there. Anything else (whitespace, quotes, shell metacharacters) falls back to omitting
# the privileged action instead of writing a line that could run something else.
desktop_exec_safe() {
    [[ "$1" =~ ^/[A-Za-z0-9._/-]+$ ]]
}

# Prints the installed controller's own help text for one subcommand. Only the Clap parser runs:
# probing never stages, starts, installs or removes anything.
controller_help() {
    local controller
    controller="$(controller_path)"
    [[ -x "${controller}" ]] || return 1
    "${controller}" "$@" --help 2>/dev/null
}

# Capabilities come from the installed controller, not from the launcher or channel version: a new
# launcher can install an older Stable payload (#49).
controller_supports() {
    local help
    case "$1" in
        doctor)
            controller_help doctor >/dev/null || return 1
            ;;
        update-apply)
            help="$(controller_help update)" || return 1
            grep -q -- '--apply' <<<"${help}" || return 1
            ;;
        update-upgrade)
            controller_help update >/dev/null || return 1
            help="$(controller_help upgrade)" || return 1
            grep -q -- '--start' <<<"${help}" || return 1
            ;;
        uninstall)
            controller_help uninstall >/dev/null || return 1
            ;;
        *)
            return 1
            ;;
    esac
    return 0
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --channel) need_value "$@"; CHANNEL="$2"; shift 2 ;;
        --metadata-url) need_value "$@"; METADATA_URL="$2"; shift 2 ;;
        --targets-url) need_value "$@"; TARGETS_URL="$2"; shift 2 ;;
        --trusted-root) need_value "$@"; TRUSTED_ROOT="$2"; shift 2 ;;
        --retain) need_value "$@"; RETAIN="$2"; shift 2 ;;
        --check|--dry-run) CHECK_ONLY=1; shift ;;
        --yes) ASSUME_YES=1; shift ;;
        --allow-http) ALLOW_HTTP=1; shift ;;
        --enable-steam-debugging) STEAM_DEBUGGING="yes"; shift ;;
        --no-enable-steam-debugging) STEAM_DEBUGGING="no"; shift ;;
        --remove-steam-debugging) REMOVE_STEAM_DEBUGGING=1; shift ;;
        --add-path) ADD_PATH=1; shift ;;
        --force-reinstall) FORCE_REINSTALL=1; shift ;;
        --uninstall) UNINSTALL=1; shift ;;
        --help|-h) usage ;;
        *) die "unknown argument: $1" ;;
    esac
done

if [[ "$(id -u)" -eq 0 && "${UNINSTALL}" -eq 0 && "${ZERODECK_INSTALL_ALLOW_ROOT:-0}" != "1" ]]; then
    die "run the installer as your desktop user; it asks for sudo only for the verified host transaction"
fi
[[ "${CHANNEL}" == "stable" || "${CHANNEL}" == "testing" ]] || \
    die "--channel must be stable or testing"
[[ "${REMOVE_STEAM_DEBUGGING}" -eq 0 || "${UNINSTALL}" -eq 1 ]] || \
    die "--remove-steam-debugging is only valid with --uninstall"
METADATA_URL="${METADATA_URL%/}"
TARGETS_URL="${TARGETS_URL%/}"
[[ "${METADATA_URL}" =~ ^https?:// ]] || die "--metadata-url must be an http(s) URL"
[[ "${TARGETS_URL}" =~ ^https?:// ]] || die "--targets-url must be an http(s) URL"

sha256_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        die "sha256sum or shasum is required"
    fi
}

download() {
    local url="$1" destination="$2" maximum="$3" status=0
    local proto=()
    if [[ "${ALLOW_HTTP}" -eq 0 ]]; then
        proto=(--proto '=https' --tlsv1.2)
    fi
    curl --fail --silent --show-error --location "${proto[@]}" \
        --retry 3 --retry-delay 1 --retry-connrefused --connect-timeout 15 \
        --max-time "${MAX_DOWNLOAD_SECONDS}" --max-filesize "${maximum}" \
        --output "${destination}" "${url}" || status=$?
    if [[ "${status}" -ne 0 ]]; then
        rm -f "${destination}"
        if [[ "${status}" -eq 63 ]]; then
            die "refusing ${url}: it is larger than the expected ${maximum} bytes"
        fi
        die "cannot download ${url} (curl exit ${status})"
    fi
}

verify_signature() {
    local document="$1" signature="$2" keys="$3" key
    command -v openssl >/dev/null 2>&1 || die "openssl is required to verify the signed manifest"
    local work
    work="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-signature.XXXXXX")"
    python3 - "${signature}" "${work}/sig.bin" <<'PY'
import sys
raw = bytes.fromhex(open(sys.argv[1], encoding="utf-8").read().strip())
if len(raw) != 64:
    raise SystemExit("signature is not a 64-byte ed25519 value")
open(sys.argv[2], "wb").write(raw)
PY
    for key in ${keys}; do
        [[ "${key}" =~ ^[0-9a-f]{64}$ ]] || die "trusted key is not a 32-byte lowercase hex value"
        python3 - "${key}" "${work}/key.der" <<'PY'
import sys
raw = bytes.fromhex(sys.argv[1])
open(sys.argv[2], "wb").write(bytes.fromhex("302a300506032b6570032100") + raw)
PY
        openssl pkey -pubin -inform DER -in "${work}/key.der" -out "${work}/key.pem" 2>/dev/null || \
            die "cannot read the trusted key"
        if openssl pkeyutl -verify -pubin -inkey "${work}/key.pem" -rawin \
            -in "${document}" -sigfile "${work}/sig.bin" >/dev/null 2>&1; then
            rm -rf "${work}"
            return 0
        fi
    done
    rm -rf "${work}"
    return 1
}

manifest_values() {
    python3 - "$1" "$2" <<'PY'
import json
import re
import sys
import time

path, channel = sys.argv[1:3]
document = json.load(open(path, encoding="utf-8"))
if document.get("schema") != 1:
    raise SystemExit("install manifest schema is not 1")
if document.get("channel") != channel:
    raise SystemExit("install manifest is for another channel")
if not isinstance(document.get("expires"), int) or document["expires"] <= int(time.time()):
    raise SystemExit("install manifest is expired")
for key in ("version", "build_id", "tag"):
    if not isinstance(document.get(key), str) or not document[key]:
        raise SystemExit(f"install manifest has no {key}")
if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?", document["tag"]):
    raise SystemExit("install manifest tag is not a release tag")
for name in ("manual", "managed"):
    asset = document.get(name)
    if not isinstance(asset, dict):
        raise SystemExit(f"install manifest has no {name} asset")
    if not re.fullmatch(r"[A-Za-z0-9._-]+", asset.get("name", "")) or ".." in asset.get("name", ""):
        raise SystemExit(f"install manifest has an unsafe {name} name")
    if not re.fullmatch(r"[0-9a-f]{64}", asset.get("digest", "")):
        raise SystemExit(f"install manifest has an invalid {name} digest")
    if not isinstance(asset.get("size"), int) or asset["size"] <= 0:
        raise SystemExit(f"install manifest has an invalid {name} size")
values = {
    "sequence": str(document["sequence"]),
    "version": document["version"],
    "build_id": document["build_id"],
    "tag": document["tag"],
    "manual_name": document["manual"]["name"],
    "manual_digest": document["manual"]["digest"],
    "manual_size": str(document["manual"]["size"]),
    "managed_name": document["managed"]["name"],
    "managed_digest": document["managed"]["digest"],
    "managed_size": str(document["managed"]["size"]),
}
for key, value in values.items():
    print(f"{key}\t{value}")
PY
}

# Parses the signed release-specific install descriptor written by `update-channels.sh`.
descriptor_values() {
    python3 - "$1" "$2" <<'PY'
import json
import re
import sys
import time

path, pinned = sys.argv[1:3]
document = json.load(open(path, encoding="utf-8"))
if document.get("schema") != 1:
    raise SystemExit("install descriptor schema is not 1")
tag = document.get("tag")
if not isinstance(tag, str) or not re.fullmatch(
    r"v[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?", tag
):
    raise SystemExit("install descriptor tag is not a release tag")
if pinned and tag != pinned:
    raise SystemExit("install descriptor is for another release")
if not isinstance(document.get("expires"), int) or document["expires"] <= int(time.time()):
    raise SystemExit("install descriptor is expired")
for key in ("version", "build_id", "source_sha"):
    if not isinstance(document.get(key), str) or not document[key]:
        raise SystemExit(f"install descriptor has no {key}")
expected = {
    "manual": f"zerodeck-{tag}-linux-x86_64.tar.gz",
    "managed": f"zerodeck-{tag}-linux-x86_64.managed.tar.gz",
}
for name, asset_name in expected.items():
    asset = document.get(name)
    if not isinstance(asset, dict):
        raise SystemExit(f"install descriptor has no {name} asset")
    if asset.get("name") != asset_name:
        raise SystemExit(f"install descriptor {name} name does not match the tag")
    if not re.fullmatch(r"[0-9a-f]{64}", asset.get("digest", "")):
        raise SystemExit(f"install descriptor has an invalid {name} digest")
    if not isinstance(asset.get("size"), int) or asset["size"] <= 0:
        raise SystemExit(f"install descriptor has an invalid {name} size")
values = {
    "sequence": str(document.get("sequence", 0)),
    "version": document["version"],
    "build_id": document["build_id"],
    "tag": tag,
    "manual_name": document["manual"]["name"],
    "manual_digest": document["manual"]["digest"],
    "manual_size": str(document["manual"]["size"]),
    "managed_name": document["managed"]["name"],
    "managed_digest": document["managed"]["digest"],
    "managed_size": str(document["managed"]["size"]),
}
for key, value in values.items():
    print(f"{key}\t{value}")
PY
}

existing_installation() {
    local path
    for path in \
        "${INSTALL_ROOT}/current" \
        "${INSTALL_ROOT}/state/update.json" \
        "${INSTALL_ROOT}/bin/zerodeckctl" \
        /etc/systemd/system/zerodeck.service \
        /etc/systemd/system/zerodeck-apply.service; do
        [[ -e "${path}" ]] && return 0
    done
    return 1
}

preflight() {
    [[ "$(uname -m)" == "x86_64" ]] || die "ZeroDeck releases currently target x86_64 SteamOS"
    for tool in curl tar python3 openssl systemctl; do
        command -v "${tool}" >/dev/null 2>&1 || die "${tool} is required"
    done
    if [[ "$(id -u)" -ne 0 ]]; then
        command -v sudo >/dev/null 2>&1 || die "sudo is required"
    fi
    command -v sha256sum >/dev/null 2>&1 || command -v shasum >/dev/null 2>&1 || \
        die "sha256sum or shasum is required"
    local unit
    for unit in decky.service decky-loader.service plugin_loader.service; do
        if systemctl is-active --quiet "${unit}" >/dev/null 2>&1; then
            die "Decky Loader is active (${unit}). Stop Decky before installing ZeroDeck; its files are never modified."
        fi
    done
    if python3 - <<'PY'
import socket, sys
with socket.socket() as sock:
    sock.settimeout(1)
    try:
        sock.connect(("127.0.0.1", 1337))
    except OSError:
        sys.exit(1)
sys.exit(0)
PY
    then
        if existing_installation && systemctl is-active --quiet zerodeck.service; then
            info "the existing ZeroDeck service is using port 1337; it will be restarted"
        else
            die "port 1337 is already in use; stop the other service (Decky or Syncthing) before installing"
        fi
    fi
}

sudo_requires_password() {
    [[ "$(id -u)" -ne 0 ]] || return 1
    command -v sudo >/dev/null 2>&1 || return 1
    ! sudo -n true >/dev/null 2>&1
}

explain_sudo() {
    [[ "${ASSUME_YES}" -eq 0 ]] || return 0
    if sudo_requires_password; then
        cat <<EOF
${PROGRAM}: administrator access
  The install step asks for the password of your desktop account (the password is not echoed).
  If you never set one, answer N and run \`passwd\` in Konsole first, then start the installer again.
  ZeroDeck never creates or changes your password and never enables passwordless sudo.
EOF
    fi
}

confirm_install() {
    [[ "${ASSUME_YES}" -eq 0 ]] || return 0
    explain_sudo
    local answer
    read -r -p "${PROGRAM}: download and install ZeroDeck ${version} (${CHANNEL}) now? [y/N] " answer || \
        die "cancelled"
    [[ "${answer}" =~ ^[Yy]$ ]] || die "cancelled"
}

# Legacy controllers have no `doctor`. This helper is read-only, runs as the desktop user (never
# through sudo) and prints the two scopes separately: service/daemon readiness and Steam CEF
# integration. The auth token stays in memory and is never printed.
install_diagnostics_helper() {
    local directory script
    directory="${XDG_DATA_HOME:-$(target_home)/.local/share}/zerodeck"
    script="${directory}/zerodeck-diagnostics.sh"
    desktop_exec_safe "${directory}/x" || return 1
    mkdir -p "${directory}"
    cat >"${script}" <<'SCRIPT'
#!/usr/bin/env bash
# Read-only ZeroDeck diagnostics for controllers that do not ship `zerodeckctl doctor`.
set -uo pipefail
base="${ZERODECK_DIAGNOSTICS_URL:-http://127.0.0.1:1337}"
section() { printf '\n== %s ==\n' "$1"; }
bounded() { head -c 4000; }

section "ZeroDeck service"
if command -v systemctl >/dev/null 2>&1; then
    systemctl status zerodeck.service --no-pager -l 2>&1 | bounded
else
    echo "systemctl is not available"
fi

section "Recent log (current boot)"
if command -v journalctl >/dev/null 2>&1; then
    journalctl -u zerodeck.service -b -n 40 --no-pager 2>&1 | bounded
else
    echo "journalctl is not available"
fi

section "Daemon readiness"
ready=""
if command -v curl >/dev/null 2>&1; then
    token="$(curl -fsS --max-time 3 "${base}/auth/token" 2>/dev/null)" || token=""
    if [[ -z "${token}" ]]; then
        echo "the daemon did not answer ${base}/auth/token (not running, or another address/port)"
    else
        ready="$(curl -fsS --max-time 3 -H "X-Decky-Auth: ${token}" "${base}/readyz" 2>/dev/null)" || ready=""
        if [[ -z "${ready}" ]]; then
            echo "the daemon did not answer /readyz"
        else
            printf '%s\n' "${ready}" | bounded
        fi
    fi
else
    echo "curl is not available"
fi

section "Steam integration"
if [[ -n "${ready}" ]]; then
    token="$(curl -fsS --max-time 3 "${base}/auth/token" 2>/dev/null)" || token=""
    cef="$(curl -fsS --max-time 3 -H "X-Decky-Auth: ${token}" "${base}/cef/status" 2>/dev/null)" || cef=""
    if [[ -z "${cef}" ]]; then
        echo "the daemon did not answer /cef/status (CEF supervisor unavailable)"
    else
        printf '%s\n' "${cef}" | bounded
    fi
fi

printf '\nA working service does not prove the Steam overlay is mounted.\n'
printf 'If the panel is still missing, see the Steam Deck guide:\n'
printf 'https://github.com/ygorsimoes/zerodeck/blob/main/docs/guides/steamdeck.md\n'
SCRIPT
    chmod 0755 "${script}"
    printf '%s' "${script}"
}

install_menu_entries() {
    local applications controller prefix
    applications="${ZERODECK_INSTALL_APPLICATIONS_DIR:-${XDG_DATA_HOME:-$(target_home)/.local/share}/applications}"
    controller="$(controller_path)"
    prefix="$(sudo_prefix)"
    MENU_INSTALLED=()
    MENU_UNAVAILABLE=()
    MENU_ENTRIES=()
    mkdir -p "${applications}"

    write_entry() {
        local name="$1" content="$2" path digest created=1
        path="${applications}/${name}"
        if [[ -e "${path}" ]]; then
            if cmp -s <(printf '%s' "${content}") "${path}"; then
                created=0
            else
                warn "not replacing the existing ${path}: it differs from the installer version"
                MENU_INSTALLED+=("${name}")
                return 0
            fi
        else
            printf '%s' "${content}" >"${path}" || return 0
            chmod 0644 "${path}" 2>/dev/null || true
        fi
        digest="$(sha256_file "${path}")"
        MENU_ENTRIES+=("desktop"$'\t'"${path}"$'\t'"${digest}"$'\t'"${created}")
        MENU_INSTALLED+=("${name}")
    }

    if ! desktop_exec_safe "${controller}"; then
        warn "the controller path cannot be embedded in a desktop entry: ${controller}"
        MENU_UNAVAILABLE=(update diagnostics uninstall)
        info "no privileged desktop actions were written"
        return 0
    fi

    if controller_supports update-apply; then
        write_entry zerodeck-update.desktop "[Desktop Entry]
Type=Application
Name=Update ZeroDeck
Comment=Verify and install the latest signed ZeroDeck release
Exec=${prefix}${controller} update --apply
Terminal=true
Icon=system-software-update
Categories=System;
"
    elif controller_supports update-upgrade; then
        # 0.1.1 stages with `update` and activates with `upgrade --start`; both are fixed,
        # root-owned absolute paths inside one authorized shell.
        write_entry zerodeck-update.desktop "[Desktop Entry]
Type=Application
Name=Update ZeroDeck
Comment=Verify and install the latest signed ZeroDeck release
Exec=${prefix}bash -c \"${controller} update && ${controller} upgrade --start\"
Terminal=true
Icon=system-software-update
Categories=System;
"
    else
        MENU_UNAVAILABLE+=(update)
    fi

    if controller_supports doctor; then
        write_entry zerodeck-doctor.desktop "[Desktop Entry]
Type=Application
Name=ZeroDeck Diagnostics
Comment=Read-only diagnosis of the ZeroDeck installation
Exec=${prefix}${controller} doctor
Terminal=true
Icon=utilities-system-monitor
Categories=System;
"
    else
        local helper
        if helper="$(install_diagnostics_helper)"; then
            write_entry zerodeck-doctor.desktop "[Desktop Entry]
Type=Application
Name=ZeroDeck Diagnostics
Comment=Read-only diagnosis of the ZeroDeck installation
Exec=bash \"${helper}\"
Terminal=true
Icon=utilities-system-monitor
Categories=System;
"
        else
            MENU_UNAVAILABLE+=(diagnostics)
        fi
    fi

    if controller_supports uninstall; then
        local uninstall_home=""
        if desktop_exec_safe "$(target_home)"; then
            uninstall_home=" --user-home $(target_home)"
        fi
        write_entry zerodeck-uninstall.desktop "[Desktop Entry]
Type=Application
Name=Uninstall ZeroDeck
Comment=Remove ZeroDeck and keep plugins, settings and data
Exec=${prefix}${controller} uninstall${uninstall_home}
Terminal=true
Icon=edit-delete
Categories=System;
"
    else
        MENU_UNAVAILABLE+=(uninstall)
    fi

    info "Desktop menu entries installed in ${applications}"
}

# The public command is a user-level link to the verified root-owned controller. It is a
# convenience, not a trust anchor: a missing path or the exact same link is the only thing this
# replaces, and uninstall removes it only while it still resolves to the managed controller.
install_user_command() {
    local directory link target owner
    directory="$(user_bin_dir)"
    USER_BIN_DIR="${directory}"
    link="${directory}/zerodeck"
    target="$(controller_path)"
    if ! desktop_exec_safe "${target}"; then
        warn "not publishing zerodeck: unusable controller path ${target}"
        return 1
    fi
    [[ -x "${target}" ]] || {
        warn "not publishing zerodeck: ${target} is not executable"
        return 1
    }
    # The production controller is root-owned. Tests and redirected installs opt out explicitly.
    if [[ -z "${ZERODECK_INSTALL_CONTROLLER:-}" ]]; then
        owner="$(stat -c '%u' "${target}" 2>/dev/null || stat -f '%u' "${target}" 2>/dev/null || echo unknown)"
        [[ "${owner}" == "0" ]] || {
            warn "not publishing zerodeck: ${target} is not owned by root (uid ${owner})"
            return 1
        }
    fi
    if [[ -d "${directory}" ]]; then
        owner="$(stat -c '%u' "${directory}" 2>/dev/null || stat -f '%u' "${directory}" 2>/dev/null || echo unknown)"
        [[ "${owner}" == "$(id -u)" ]] || {
            warn "not writing ${link}: ${directory} is not owned by this user"
            return 1
        }
    fi
    mkdir -p "${directory}"
    if [[ -L "${link}" ]]; then
        if [[ "$(readlink "${link}")" == "${target}" ]]; then
            USER_COMMAND="${link}"
            LINK_TARGET="${target}"
            LINK_CREATED=0
            return 0
        fi
        warn "not replacing an existing zerodeck link: ${link} -> $(readlink "${link}")"
        return 1
    fi
    if [[ -e "${link}" ]]; then
        warn "not replacing an existing zerodeck command: ${link}"
        return 1
    fi
    ln -s "${target}" "${link}" || {
        warn "cannot create the zerodeck link at ${link}"
        return 1
    }
    USER_COMMAND="${link}"
    LINK_TARGET="${target}"
    LINK_CREATED=1
    info "Public command installed: ${link} -> ${target}"
}

# Runs the verified payload's user-facing preflight. The payload predates the subcommand on old
# Stable releases: print the read-only result and never provision anything in that case.
steam_preflight() {
    local controller="${wrapper}/bin/zerodeckctl" output answer parsed prerequisite detail
    [[ -x "${controller}" ]] || {
        info "this payload has no user-runnable controller; Steam was not changed"
        return 0
    }
    if ! "${controller}" steam-preflight --help >/dev/null 2>&1; then
        info "this payload predates the Steam preflight; enable CEF debugging manually if needed"
        return 0
    fi
    # Read the structured contract; a payload that only knows the human line falls back below.
    output="$("${controller}" steam-preflight --home "$(target_home)" --json 2>&1)" || {
        warn "${output:-the Steam preflight failed}; Steam was not changed"
        return 0
    }
    parsed="$(printf '%s' "${output}" | python3 -c 'import json, sys
try:
    document = json.load(sys.stdin)
except (json.JSONDecodeError, UnicodeDecodeError):
    print("")
else:
    print(document.get("prerequisite", ""), "|", document.get("detail", ""))')"
    if [[ -n "${parsed}" ]]; then
        prerequisite="${parsed%% | *}"
        detail="${parsed#* | }"
        info "steam debugging: ${prerequisite} · ${detail}"
    else
        prerequisite=""
        info "${output}"
        case "${output}" in
            *"steam debugging: marker_absent"*) prerequisite=marker_absent ;;
            *"steam debugging: steam_not_running"*) prerequisite=steam_not_running ;;
        esac
    fi
    case "${prerequisite}" in
        marker_absent|steam_not_running) ;;
        marker_present)
            info "the CEF marker already exists; fully restart Steam to load it"
            return 0
            ;;
        *)
            if [[ "${STEAM_DEBUGGING}" == "yes" ]]; then
                warn "CEF debugging was requested but cannot be enabled safely: ${output}"
            fi
            return 0
            ;;
    esac
    [[ "${STEAM_DEBUGGING}" == "no" ]] && return 0
    if [[ "${STEAM_DEBUGGING}" == "ask" ]]; then
        if [[ "${ASSUME_YES}" -eq 1 ]] || [[ ! -t 0 ]]; then
            info "Steam was not changed; pass --enable-steam-debugging to opt in"
            return 0
        fi
        read -r -p "${PROGRAM}: enable Steam CEF debugging? It requires quitting and restarting Steam. [y/N] " answer || return 0
        [[ "${answer}" =~ ^[Yy]$ ]] || {
            info "Steam was not changed"
            return 0
        }
    fi
    if "${controller}" steam-preflight --home "$(target_home)" --enable-marker; then
        info "Steam CEF debugging is enabled; quit Steam completely and start it again"
    else
        warn "the CEF marker could not be enabled; the daemon is still installed"
    fi
}

PATH_BLOCK_BEGIN="# >>> zerodeck PATH >>>"
PATH_BLOCK_END="# <<< zerodeck PATH <<<"
# Recorded as `file<TAB>sha256` for the uninstall provenance file.
PATH_BLOCKS=()

# True only when the active generation is exactly the authorized digest, durably confirmed, with no
# pending transaction, a compatible controller, an untouched host layout and a daemon that proves
# the same build, invocation and Python readiness. Anything unproven falls back to the host plan.
repair_identity_ok() {
    local current controller invocation
    [[ -r "${INSTALL_ROOT}/current" ]] || return 1
    current="$(tr -d '[:space:]' <"${INSTALL_ROOT}/current")"
    [[ "${current}" == "${managed_digest}" ]] || return 1
    controller="$(controller_path)"
    [[ -x "${controller}" ]] || return 1
    [[ ! -L "${controller}" ]] || return 1
    if [[ -z "${ZERODECK_INSTALL_CONTROLLER:-}" ]]; then
        [[ "$(stat -c '%u' "${controller}" 2>/dev/null)" == "0" ]] || return 1
    fi
    [[ "$("${controller}" --version 2>/dev/null)" == *" ${version}" ]] || return 1
    local systemd_dir="${ZERODECK_INSTALL_SYSTEMD_DIR:-/etc/systemd/system}"
    local config_dir="${ZERODECK_INSTALL_CONFIG_DIR:-/etc/zerodeck}"
    [[ -f "${systemd_dir}/zerodeck.service" && ! -L "${systemd_dir}/zerodeck.service" ]] || \
        return 1
    [[ -f "${config_dir}/trusted-root.json" && ! -L "${config_dir}/trusted-root.json" ]] || \
        return 1
    systemctl is-active --quiet zerodeck.service || return 1
    invocation="$(systemctl show -p InvocationID --value zerodeck.service 2>/dev/null)" || return 1
    [[ -n "${invocation}" ]] || return 1
    local ready="${ZERODECK_INSTALL_READY_URL:-http://127.0.0.1:1337}"
    python3 - "${INSTALL_ROOT}" "${version}" "${build_id}" "${invocation}" "${managed_digest}" \
        "${ready}" <<'PY'
import json
import sys
import urllib.request

root, version, build_id, invocation, digest, base = sys.argv[1:7]
try:
    status = json.load(open(root + "/public-status.json", encoding="utf-8"))
    release = json.load(
        open(f"{root}/generations/{digest}/release.json", encoding="utf-8")
    )
except (OSError, ValueError):
    raise SystemExit(1)
if status.get("schema") != 1 or status.get("pending") is not None:
    raise SystemExit(1)
if status.get("current") != digest or status.get("last_confirmed") != digest:
    raise SystemExit(1)
if release.get("version") != version or release.get("build_id") != build_id:
    raise SystemExit(1)
try:
    with urllib.request.urlopen(f"{base}/auth/token", timeout=3) as response:
        token = response.read(4096).decode().strip()
    request = urllib.request.Request(f"{base}/readyz", headers={"X-Decky-Auth": token})
    with urllib.request.urlopen(request, timeout=3) as response:
        ready = json.load(response)
    if ready.get("version") != version or ready.get("build_id") != build_id:
        raise SystemExit(1)
    if not ready.get("python_host_ready") or ready.get("invocation_id") != invocation:
        raise SystemExit(1)
    with urllib.request.urlopen(f"{base}/frontend/index.js", timeout=3) as response:
        if response.status != 200:
            raise SystemExit(1)
except Exception:
    raise SystemExit(1)
PY
}

write_path_block() {
    local file="$1" directory="$2" block digest
    if [[ "${directory}" =~ [^/A-Za-z0-9._+@-] ]]; then
        warn "not writing ${file}: the command directory contains unsafe shell characters"
        return 0
    fi
    if [[ -e "${file}" && ! -f "${file}" ]]; then
        warn "not writing ${file}: it is not a regular file"
        return 0
    fi
    mkdir -p "$(dirname "${file}")" 2>/dev/null || true
    block="$(printf '%s\ncase ":$PATH:" in *":%s:"*) ;; *) export PATH="%s:$PATH";; esac\n%s' \
        "${PATH_BLOCK_BEGIN}" "${directory}" "${directory}" "${PATH_BLOCK_END}")"
    if [[ -f "${file}" ]] && grep -qF "${PATH_BLOCK_BEGIN}" "${file}"; then
        if ! grep -qF "${block}" "${file}"; then
            warn "${file} already has a zerodeck block that does not add ${directory}; edit or remove it, then run the installer again"
        fi
        return 0
    fi
    printf '\n%s\n' "${block}" >>"${file}" || {
        warn "cannot update ${file}; add ${directory} to PATH manually"
        return 0
    }
    # Hash exactly the bytes written, including the trailing newline, so uninstall can prove it is
    # still the installer's block and not a user edit.
    digest="$(sha256_file <(printf '%s\n' "${block}"))"
    PATH_BLOCKS+=("shell"$'\t'"${file}"$'\t'"${digest}"$'\t'"1")
    info "Added ${directory} to ${file}; open a new terminal to use zerodeck"
}

# Records what this run created under the user's home. Uninstall removes only unchanged entries.
write_integration_record() {
    local record="${ZERODECK_INSTALL_INTEGRATION:-$(target_home)/.local/state/zerodeck/install-integration.json}"
    [[ -n "${USER_COMMAND}" || "${#PATH_BLOCKS[@]}" -gt 0 || "${#MENU_ENTRIES[@]}" -gt 0 ]] || \
        return 0
    mkdir -p "$(dirname "${record}")" || {
        warn "cannot record the public command in ${record}"
        return 0
    }
    local link_created_arg="${LINK_CREATED}"
    python3 - "${record}" "$(id -un)" "$(target_home)" "${USER_COMMAND}" \
        "${LINK_TARGET}" "${link_created_arg}" \
        "${PATH_BLOCKS[@]}" "${MENU_ENTRIES[@]}" <<'PY'
import json
import os
import sys
import tempfile

path, user, home, link, target, link_created, *entries = sys.argv[1:]
previous = {}
try:
    previous = json.load(open(path, encoding="utf-8"))
except (OSError, ValueError, TypeError):
    previous = {}

previous_links = []
if isinstance(previous.get("links"), list):
    for entry in previous["links"]:
        if isinstance(entry, dict) and isinstance(entry.get("path"), str):
            previous_links.append({
                "path": entry["path"],
                "target": entry.get("target", ""),
                "created": bool(entry.get("created", False)),
            })
elif isinstance(previous.get("link"), str):
    # Schema 1 did not distinguish a created link from a pre-existing matching one.
    previous_links.append({"path": previous["link"], "target": "", "created": False})

shell_files = []
desktop_entries = []
for entry in entries:
    kind, _, rest = entry.partition("\t")
    file_path, _, rest = rest.partition("\t")
    digest, _, created = rest.partition("\t")
    record = {"path": file_path, "sha256": digest, "created": created == "1"}
    if kind == "shell":
        shell_files.append(record)
    elif kind == "desktop":
        desktop_entries.append(record)

def merge(new, field):
    known = {entry["path"] for entry in new}
    previous_created = {
        entry["path"]: bool(entry.get("created", False))
        for entry in (previous.get(field, []) or [])
        if isinstance(entry, dict) and isinstance(entry.get("path"), str)
    }
    merged = []
    for entry in new:
        # The same unchanged artifact seen again was created by an earlier installer run.
        if not entry["created"] and previous_created.get(entry["path"]):
            entry["created"] = True
        merged.append(entry)
    for entry in previous.get(field, []) or []:
        if isinstance(entry, dict) and isinstance(entry.get("path"), str) and entry["path"] not in known:
            merged.append({
                "path": entry["path"],
                "sha256": entry.get("sha256", ""),
                "created": bool(entry.get("created", False)),
            })
    return merged

links = previous_links
if link:
    previous_created = any(
        entry["path"] == link and entry.get("created") for entry in previous_links
    )
    links = [{
        "path": link,
        "target": target,
        "created": link_created == "1" or previous_created,
    }]
    for entry in previous_links:
        if entry["path"] != link:
            links.append(entry)

document = {
    "schema": 2,
    "user": user,
    "home": os.path.realpath(home),
    "links": links,
    "shell_files": merge(shell_files, "shell_files"),
    "desktop_entries": merge(desktop_entries, "desktop_entries"),
}
directory = os.path.dirname(path)
os.makedirs(directory, exist_ok=True)
handle = tempfile.NamedTemporaryFile(
    "w", encoding="utf-8", dir=directory, prefix=".install-integration.", delete=False
)
temporary = handle.name
try:
    json.dump(document, handle, indent=2)
    handle.write("\n")
    handle.flush()
    os.fsync(handle.fileno())
    handle.close()
    os.chmod(temporary, 0o644)
    os.replace(temporary, path)
    directory_fd = os.open(directory, os.O_RDONLY)
    try:
        os.fsync(directory_fd)
    finally:
        os.close(directory_fd)
except BaseException:
    handle.close()
    try:
        os.unlink(temporary)
    except OSError:
        pass
    raise
PY
    chmod 0644 "${record}" 2>/dev/null || true
}

# Asks once, with a terminal, before changing shell startup files. Noninteractive callers must pass
# --add-path or the download entry point stays an explicit fallback.
maybe_prompt_path_setup() {
    [[ "${CHECK_ONLY}" -eq 0 && "${ADD_PATH}" -eq 0 && -t 0 && "$(id -u)" -ne 0 ]] || return 0
    local directory answer
    directory="$(user_bin_dir)"
    path_missing "${directory}" || return 0
    read -r -p "${PROGRAM}: add ${directory} to your shell PATH so new terminals find zerodeck? [Y/n] " answer || return 0
    case "${answer}" in
        ""|[Yy]) ADD_PATH=1 ;;
        *) info "PATH unchanged; run ${directory}/zerodeck or rerun the installer with --add-path" ;;
    esac
}

bash_login_file() {
    local candidate
    for candidate in .bash_profile .bash_login .profile; do
        if [[ -f "$(target_home)/${candidate}" ]]; then
            printf '%s' "$(target_home)/${candidate}"
            return 0
        fi
    done
    printf '%s' "$(target_home)/.profile"
}

# Checks a real non-login and login Bash with an isolated HOME, not the installer's current PATH.
verify_shell_path() {
    local directory="$1" found ok=1
    for mode in interactive login; do
        case "${mode}" in
            interactive)
                found="$(env -i HOME="$(target_home)" PATH=/usr/bin:/bin TERM=dumb \
                    bash --rcfile "$(target_home)/.bashrc" -ic 'type -P zerodeck' 2>/dev/null)" || found=""
                ;;
            login)
                found="$(env -i HOME="$(target_home)" PATH=/usr/bin:/bin TERM=dumb \
                    bash -lc 'type -P zerodeck' 2>/dev/null)" || found=""
                ;;
        esac
        if [[ "${found}" != "${directory}/zerodeck" ]]; then
            warn "a fresh ${mode} Bash did not resolve zerodeck; use ${directory}/zerodeck or add it to PATH manually"
            ok=0
        fi
    done
    [[ "${ok}" -eq 1 ]] && info "verified zerodeck in a fresh interactive and login Bash"
    return 0
}

# A user-level link is only useful when the shell can see its directory. Blocks are opt-in, marked
# and idempotent; the absolute controller path remains the recovery path if one is removed.
install_path_snippet() {
    [[ -n "${USER_COMMAND}" ]] || return 0
    local directory shell login_file
    directory="$(dirname "${USER_COMMAND}")"
    if path_missing "${directory}"; then
        if [[ "${ADD_PATH}" -ne 1 ]]; then
            info "${directory} is not on PATH; use ${USER_COMMAND} or rerun with --add-path"
        else
            shell="$(getent passwd "$(id -un)" 2>/dev/null | cut -d: -f7 || true)"
            case "${shell}" in
                */zsh)
                    # ZDOTDIR overrides the startup-file directory for Zsh.
                    write_path_block "${ZDOTDIR:-$(target_home)}/.zshrc" "${directory}"
                    write_path_block "${ZDOTDIR:-$(target_home)}/.zprofile" "${directory}"
                    ;;
                */fish)
                    warn "fish does not read POSIX startup files; add ${directory} to fish_user_paths or use ${USER_COMMAND}"
                    ;;
                *)
                    # Stock SteamOS opens Konsole with interactive Bash, which reads ~/.bashrc; the
                    # login file is the first one Bash actually reads.
                    write_path_block "$(target_home)/.bashrc" "${directory}"
                    login_file="$(bash_login_file)"
                    write_path_block "${login_file}" "${directory}"
                    verify_shell_path "${directory}"
                    ;;
            esac
        fi
    fi
}

if [[ "${UNINSTALL}" -eq 1 ]]; then
    controller="/home/.zerodeck/bin/zerodeckctl"
    [[ -x "${controller}" ]] || die "no managed ZeroDeck installation was found at ${controller}"
    args=(uninstall --user-home "$(target_home)")
    [[ "${ASSUME_YES}" -eq 1 ]] && args+=(--yes)
    [[ -n "${RETAIN}" ]] && args+=(--retain "${RETAIN}")
    if [[ "${REMOVE_STEAM_DEBUGGING}" -eq 1 ]] \
        && "${controller}" steam-preflight --help >/dev/null 2>&1; then
        if [[ "$(id -u)" -eq 0 ]]; then
            warn "run --remove-steam-debugging as the desktop user; the CEF marker was retained"
        else
            "${controller}" steam-preflight --home "$(target_home)" --disable-marker || \
                warn "the CEF marker was retained"
        fi
    fi
    explain_sudo
    if [[ "$(id -u)" -eq 0 ]]; then
        exec "${controller}" "${args[@]}"
    fi
    exec sudo "${controller}" "${args[@]}"
fi

if [[ "${ZERODECK_INSTALL_SKIP_PREFLIGHT:-0}" != "1" ]]; then
    preflight
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-install.XXXXXX")"
cleanup() {
    rm -rf "${work}"
    if [[ "${ZERODECK_INSTALL_PAUSE:-0}" == "1" && -t 0 && -t 1 ]]; then
        echo
        read -r -p "Press Enter to close..." _ || true
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

keys="${TRUSTED_KEYS}"
if [[ -n "${TRUSTED_ROOT}" ]]; then
    [[ -f "${TRUSTED_ROOT}" ]] || die "trusted root not found: ${TRUSTED_ROOT}"
    keys="$(python3 - "${TRUSTED_ROOT}" <<'PY'
import json, sys
document = json.load(open(sys.argv[1], encoding="utf-8"))
if set(document) != {"keys"} or not isinstance(document["keys"], list) or not document["keys"]:
    raise SystemExit("trusted root must be {\"keys\": [\"<64 hex>\", ...]}")
print(" ".join(document["keys"]))
PY
)"
fi

manifest="${work}/${CHANNEL}-install.json"
signature="${manifest}.sig"
installer_helper=""
if [[ -n "${DESCRIPTOR_URL}" ]]; then
    descriptor="${work}/install-release.json"
    descriptor_sig="${descriptor}.sig"
    info "Verifying the signed release install descriptor for ${PINNED_TAG:-${CHANNEL}}"
    download "${DESCRIPTOR_URL}" "${descriptor}" "${MAX_MANIFEST_BYTES}"
    download "${DESCRIPTOR_SIG_URL}" "${descriptor_sig}" "${MAX_SIGNATURE_BYTES}"
    verify_signature "${descriptor}" "${descriptor_sig}" "${keys}" || \
        die "the release install descriptor signature is not valid for the pinned ZeroDeck keys"
    descriptor_values "${descriptor}" "${PINNED_TAG}" >"${work}/manifest.tsv" || \
        die "the signed release install descriptor is invalid or expired"
else
    info "Verifying the signed ${CHANNEL} install manifest"
    download "${METADATA_URL}/${CHANNEL}-install.json" "${manifest}" "${MAX_MANIFEST_BYTES}"
    download "${METADATA_URL}/${CHANNEL}-install.json.sig" "${signature}" "${MAX_SIGNATURE_BYTES}"
    verify_signature "${manifest}" "${signature}" "${keys}" || \
        die "the install manifest signature is not valid for the pinned ZeroDeck keys"
fi

# The pinned helper gives the installer the same typed manifest/plan checks the controller uses.
# Older releases have no helper asset, so the shell path above remains the compatibility floor.
if [[ -z "${DESCRIPTOR_URL}" && "${INSTALLER_SHA256}" =~ ^[0-9a-f]{64}$ ]]; then
    installer_helper="${work}/zerodeck-install"
    download "${TARGETS_URL}/${INSTALLER_TAG}/zerodeck-install-linux-x86_64" \
        "${installer_helper}" $((64 * 1024 * 1024))
    actual_helper_digest="$(sha256_file "${installer_helper}")"
    [[ "${actual_helper_digest}" == "${INSTALLER_SHA256}" ]] || \
        die "the install helper does not match its pinned digest"
    chmod 0755 "${installer_helper}"
    keys_json="${work}/trusted-keys.json"
    python3 - "${keys_json}" ${keys} <<'PY'
import json, sys
keys = sys.argv[2:]
if not keys or any(len(key) != 64 for key in keys):
    raise SystemExit("trusted keys are not 32-byte hex values")
with open(sys.argv[1], "w", encoding="utf-8") as handle:
    json.dump({"keys": keys}, handle)
PY
    "${installer_helper}" verify \
        --manifest "${manifest}" --signature "${signature}" --keys "${keys_json}" \
        --channel "${CHANNEL}" >/dev/null || \
        die "the install helper rejected the signed install manifest"
fi

version="" build_id="" tag="" sequence="" manual_name="" manual_digest="" manual_size=""
managed_name="" managed_digest="" managed_size=""
if [[ -z "${DESCRIPTOR_URL}" ]]; then
    if ! manifest_values "${manifest}" "${CHANNEL}" >"${work}/manifest.tsv" 2>"${work}/manifest.err"; then
        cat "${work}/manifest.err" >&2
        die "the signed install manifest is invalid"
    fi
fi
while IFS=$'\t' read -r key value; do
    case "${key}" in
        sequence) sequence="${value}" ;;
        version) version="${value}" ;;
        build_id) build_id="${value}" ;;
        tag) tag="${value}" ;;
        manual_name) manual_name="${value}" ;;
        manual_digest) manual_digest="${value}" ;;
        manual_size) manual_size="${value}" ;;
        managed_name) managed_name="${value}" ;;
        managed_digest) managed_digest="${value}" ;;
        managed_size) managed_size="${value}" ;;
    esac
done <"${work}/manifest.tsv"
[[ -n "${version}" && -n "${tag}" && -n "${sequence}" && -n "${manual_digest}" && \
    -n "${managed_digest}" ]] || die "the signed install manifest is incomplete"
info "installer $(installer_label)"
info "channel ${CHANNEL} -> ZeroDeck ${version} (${tag})"
if [[ -n "${PINNED_TAG}" && "${tag}" != "${PINNED_TAG}" ]]; then
    die "this installer was published for ${PINNED_TAG}, but the signed ${CHANNEL} channel selects ${tag}; nothing was changed. Download the installer for ${tag}, or wait until ${PINNED_TAG} reaches the ${CHANNEL} channel."
fi
if [[ "$(installer_label)" != "development build" && "${INSTALLER_TAG}" != "${tag}" ]]; then
    info "note: this installer came from ${INSTALLER_TAG} while the signed ${CHANNEL} channel selects ${tag}"
    if [[ "${CHANNEL}" == "stable" ]]; then
        info "note: Stable can lag a published release until its VM qualification passes; use --channel testing only if you explicitly want the newer release"
    fi
fi
if [[ -f "${INSTALL_ROOT}/current" ]]; then
    python3 - "${version}" "${INSTALL_ROOT}" <<'PY' || \
        die "the signed install manifest is older than the installed generation"
import json
import sys
from pathlib import Path
def key(version):
    main, _, prerelease = version.partition("-")
    try:
        numbers = tuple(int(part) for part in main.split("."))
    except ValueError:
        return None
    return (numbers, 0 if not prerelease else -1, prerelease)
root = Path(sys.argv[2])
try:
    generation = (root / "current").read_text(encoding="utf-8").strip()
    release = root / "generations" / generation / "release.json"
    installed = json.load(open(release, encoding="utf-8")).get("version", "")
except (OSError, ValueError):
    raise SystemExit(0)
wanted, found = key(sys.argv[1]), key(installed)
if wanted is not None and found is not None and wanted < found:
    raise SystemExit(1)
PY
fi

maybe_prompt_path_setup

# Re-running the installer for the exact authorized build is a repair of user-level items, not a new
# host transaction: no archives, no bootstrap backup and no daemon restart (#57, CLI-07).
if [[ "${CHECK_ONLY}" -eq 0 && "${FORCE_REINSTALL}" -eq 0 ]] && repair_identity_ok; then
    info "ZeroDeck ${version} (${build_id}, ${managed_digest}) is installed and healthy; repairing user-level items only"
    if [[ "$(id -u)" -ne 0 ]]; then
        install_menu_entries || warn "the Desktop menu entries could not be written"
        install_user_command || true
        install_path_snippet || true
        write_integration_record
    fi
    info "No distribution archives were downloaded and the daemon was not restarted; pass --force-reinstall to run the host transaction again"
    exit 0
fi

required_kib=$(( (manual_size + managed_size) / 1024 + MIN_FREE_KIB ))
available_kib="$(df -Pk "${work}" | awk 'NR == 2 {print $4}')"
[[ "${available_kib}" =~ ^[0-9]+$ ]] || die "cannot read free disk space for ${work}"
(( available_kib >= required_kib )) || \
    die "not enough free space in ${work}: need ${required_kib} KiB, have ${available_kib} KiB"
info "download $(( (manual_size + managed_size + 1023) / 1024 )) KiB after confirmation"

if [[ -n "${installer_helper}" ]]; then
    plan_args=(plan --manifest "${manifest}" --signature "${signature}" \
        --keys "${keys_json}" --channel "${CHANNEL}" \
        --free-bytes "$((available_kib * 1024))")
    installed_version="$(python3 - "${INSTALL_ROOT}" <<'PY'
import json
import sys
from pathlib import Path
root = Path(sys.argv[1])
try:
    current = (root / "current").read_text(encoding="utf-8").strip()
    release = root / "generations" / current / "release.json"
    print(json.load(open(release, encoding="utf-8")).get("version", ""))
except (OSError, ValueError):
    print("")
PY
)"
    if [[ -n "${installed_version}" ]]; then
        plan_args+=(--installed-version "${installed_version}")
    fi
    "${installer_helper}" "${plan_args[@]}" >/dev/null || \
        die "the install helper rejected the plan (downgrade, disk space or identity)"
fi

if [[ "${CHECK_ONLY}" -eq 0 ]]; then
    confirm_install
fi

manual="${work}/${manual_name}"
managed="${work}/${managed_name}"
info "Downloading ZeroDeck ${version} (${build_id})"
download "${TARGETS_URL}/${tag}/${manual_name}" "${manual}" "${manual_size}"
download "${TARGETS_URL}/${tag}/${managed_name}" "${managed}" "${managed_size}"
for pair in "${manual}:${manual_digest}:${manual_size}" "${managed}:${managed_digest}:${managed_size}"; do
    file="${pair%%:*}"
    rest="${pair#*:}"
    expected_digest="${rest%%:*}"
    expected_size="${rest##*:}"
    actual_size="$(wc -c <"${file}" | tr -d ' ')"
    [[ "${actual_size}" == "${expected_size}" ]] || \
        die "size mismatch for $(basename "${file}"): expected ${expected_size}, got ${actual_size}"
    actual_digest="$(sha256_file "${file}")"
    [[ "${actual_digest}" == "${expected_digest}" ]] || \
        die "SHA-256 mismatch for $(basename "${file}")"
done

mkdir -p "${work}/manual"
tar -xzf "${manual}" -C "${work}/manual" --no-same-owner --no-same-permissions
wrapper="$(find "${work}/manual" -mindepth 1 -maxdepth 1 -type d -print -quit)"
[[ -n "${wrapper}" && -x "${wrapper}/bootstrap.sh" && -f "${wrapper}/trusted-root.json" ]] || \
    die "the verified manual archive does not contain the packaged bootstrap"
python3 - "${wrapper}/release.json" "${version}" "${build_id}" <<'PY'
import json, sys
document = json.load(open(sys.argv[1], encoding="utf-8"))
if document.get("schema") != 1 or document.get("version") != sys.argv[2] or document.get("build_id") != sys.argv[3]:
    raise SystemExit("the manual archive identity does not match the signed install manifest")
PY
info "Verified ZeroDeck ${version} for ${CHANNEL}"
info "  manual  ${manual_digest}"
info "  managed ${managed_digest}"
info "  data    /home/deck/homebrew is preserved"

if [[ "${CHECK_ONLY}" -eq 1 ]]; then
    info "check passed; nothing was installed"
    exit 0
fi

steam_preflight

root_digest="$(sha256_file "${wrapper}/trusted-root.json")"
bootstrap_args=(
    --package "${manual}"
    --sha256 "${manual_digest}"
    --generation "${managed}"
    --generation-sha256 "${managed_digest}"
    --trusted-root "${wrapper}/trusted-root.json"
    --trusted-root-sha256 "${root_digest}"
    --start
)
if existing_installation; then
    bootstrap_args+=(--convert-existing-zerodeck)
    info "Existing installation detected; converting and retaining the previous generation"
fi
# Pipe the verified bootstrap into root's bash through /dev/stdin instead of executing a user-writable
# path as root. /dev/stdin also gives BASH_SOURCE a value, so an older packaged bootstrap that reads
# BASH_SOURCE under `set -u` stays compatible; the bootstrap still re-verifies every input.
if [[ "$(id -u)" -eq 0 ]]; then
    bash /dev/stdin "${bootstrap_args[@]}" <"${wrapper}/bootstrap.sh"
else
    sudo bash /dev/stdin "${bootstrap_args[@]}" <"${wrapper}/bootstrap.sh"
fi
if [[ "$(id -u)" -ne 0 ]]; then
    install_menu_entries || warn "the installation succeeded but the Desktop menu entries could not be written"
    install_user_command || true
    install_path_snippet || true
    write_integration_record
else
    info "root install: user-level link, PATH and Desktop entries were skipped"
fi

controller="$(controller_path)"
cat <<EOF
${PROGRAM}: ZeroDeck ${version} is installed.

Runtime: the managed generation is installed and the daemon has started.
Steam:   Gaming Mode overlay availability was not verified by the installer. A running service
         does not prove that Steam loaded the panel.

Next steps:
  1. Restart Steam (or return to Gaming Mode if Steam is not running).
  2. Press STEAM and open the ZeroDeck panel.
  3. If it does not appear, run "ZeroDeck Diagnostics" from the Desktop menu and follow
     https://github.com/ygorsimoes/zerodeck/blob/main/docs/guides/steamdeck.md

Desktop menu:
EOF
for entry in "${MENU_INSTALLED[@]}"; do
    case "${entry}" in
        zerodeck-update.desktop) printf '  - Update ZeroDeck\n' ;;
        zerodeck-doctor.desktop) printf '  - ZeroDeck Diagnostics\n' ;;
        zerodeck-uninstall.desktop) printf '  - Uninstall ZeroDeck\n' ;;
    esac
done
if [[ -n "${USER_COMMAND}" ]]; then
    printf '\nPublic command: %s\n' "${USER_COMMAND}"
    case ":${PATH}:" in
        *":$(dirname "${USER_COMMAND}"):"*) ;;
        *)
            printf 'It is not on PATH in this session. Open a new terminal, or add:\n'
            printf '  export PATH="%s:$PATH"\n' "$(dirname "${USER_COMMAND}")"
            ;;
    esac
    printf 'The absolute controller path keeps working if the link is removed:\n  %s\n' "${controller}"
fi
if [[ "${#MENU_UNAVAILABLE[@]}" -gt 0 ]]; then
    printf 'Unavailable with the installed controller: %s\n' "${MENU_UNAVAILABLE[*]}"
fi
if [[ " ${MENU_UNAVAILABLE[*]} " == *" update "* ]]; then
    printf 'Update ZeroDeck from the signed channel with:\n'
    printf '  sudo %s update && sudo %s upgrade --start\n' "${controller}" "${controller}"
fi
