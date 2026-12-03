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
TRUSTED_ROOT=""
ASSUME_YES=0
CHECK_ONLY=0
ALLOW_HTTP=0
UNINSTALL=0
RETAIN=""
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
  --uninstall [--retain DIR] Remove the managed installation and keep user data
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
        --uninstall) UNINSTALL=1; shift ;;
        --help|-h) usage ;;
        *) die "unknown argument: $1" ;;
    esac
done

[[ "${CHANNEL}" == "stable" || "${CHANNEL}" == "testing" ]] || \
    die "--channel must be stable or testing"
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

existing_installation() {
    local path
    for path in \
        /home/.zerodeck/current \
        /home/.zerodeck/state/update.json \
        /home/.zerodeck/bin/zerodeckctl \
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

install_menu_entries() {
    local applications="${ZERODECK_INSTALL_APPLICATIONS_DIR:-${XDG_DATA_HOME:-$(target_home)/.local/share}/applications}"
    mkdir -p "${applications}"
    cat >"${applications}/zerodeck-update.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Update ZeroDeck
Comment=Verify and install the latest signed ZeroDeck release
Exec=sudo /home/.zerodeck/bin/zerodeckctl update --apply
Terminal=true
Icon=system-software-update
Categories=System;
EOF
    cat >"${applications}/zerodeck-doctor.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=ZeroDeck Diagnostics
Comment=Read-only diagnosis of the ZeroDeck installation
Exec=sudo /home/.zerodeck/bin/zerodeckctl doctor
Terminal=true
Icon=utilities-system-monitor
Categories=System;
EOF
    cat >"${applications}/zerodeck-uninstall.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Uninstall ZeroDeck
Comment=Remove ZeroDeck and keep plugins, settings and data
Exec=sudo /home/.zerodeck/bin/zerodeckctl uninstall
Terminal=true
Icon=edit-delete
Categories=System;
EOF
    chmod 0644 "${applications}"/zerodeck-*.desktop
    info "Desktop menu entries installed in ${applications}"
}

if [[ "${UNINSTALL}" -eq 1 ]]; then
    controller="/home/.zerodeck/bin/zerodeckctl"
    [[ -x "${controller}" ]] || die "no managed ZeroDeck installation was found at ${controller}"
    args=(uninstall --user-home "$(target_home)")
    [[ "${ASSUME_YES}" -eq 1 ]] && args+=(--yes)
    [[ -n "${RETAIN}" ]] && args+=(--retain "${RETAIN}")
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

manifest="${work}/${CHANNEL}-install.json"
signature="${manifest}.sig"
info "Verifying the signed ${CHANNEL} install manifest"
download "${METADATA_URL}/${CHANNEL}-install.json" "${manifest}" "${MAX_MANIFEST_BYTES}"
download "${METADATA_URL}/${CHANNEL}-install.json.sig" "${signature}" "${MAX_SIGNATURE_BYTES}"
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
verify_signature "${manifest}" "${signature}" "${keys}" || \
    die "the install manifest signature is not valid for the pinned ZeroDeck keys"

version="" build_id="" tag="" sequence="" manual_name="" manual_digest="" manual_size=""
managed_name="" managed_digest="" managed_size=""
if ! manifest_values "${manifest}" "${CHANNEL}" >"${work}/manifest.tsv" 2>"${work}/manifest.err"; then
    cat "${work}/manifest.err" >&2
    die "the signed install manifest is invalid"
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
if [[ "$(installer_label)" != "development build" && "${INSTALLER_TAG}" != "${tag}" ]]; then
    info "note: this installer came from ${INSTALLER_TAG} while the signed ${CHANNEL} channel selects ${tag}"
    if [[ "${CHANNEL}" == "stable" ]]; then
        info "note: Stable can lag a published release until its VM qualification passes; use --channel testing only if you explicitly want the newer release"
    fi
fi
if [[ -f /home/.zerodeck/current ]]; then
    python3 - "${version}" <<'PY' || \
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
current = Path("/home/.zerodeck/current")
try:
    generation = current.read_text(encoding="utf-8").strip()
    release = Path("/home/.zerodeck/generations") / generation / "release.json"
    installed = json.load(open(release, encoding="utf-8")).get("version", "")
except (OSError, ValueError):
    raise SystemExit(0)
wanted, found = key(sys.argv[1]), key(installed)
if wanted is not None and found is not None and wanted < found:
    raise SystemExit(1)
PY
fi
required_kib=$(( (manual_size + managed_size) / 1024 + MIN_FREE_KIB ))
available_kib="$(df -Pk "${work}" | awk 'NR == 2 {print $4}')"
[[ "${available_kib}" =~ ^[0-9]+$ ]] || die "cannot read free disk space for ${work}"
(( available_kib >= required_kib )) || \
    die "not enough free space in ${work}: need ${required_kib} KiB, have ${available_kib} KiB"
info "download $(( (manual_size + managed_size + 1023) / 1024 )) KiB after confirmation"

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
install_menu_entries || warn "the installation succeeded but the Desktop menu entries could not be written"

cat <<EOF
${PROGRAM}: ZeroDeck ${version} is installed.

Next steps:
  1. Return to Gaming Mode.
  2. Press STEAM and open the ZeroDeck button.
  3. Read the Steam Deck guide if the panel does not appear:
     https://github.com/ygorsimoes/zerodeck/blob/main/docs/guides/steamdeck.md

Desktop menu:
  Update ZeroDeck, ZeroDeck Diagnostics and Uninstall ZeroDeck.
EOF
