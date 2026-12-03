#!/usr/bin/env bash
# Verified administrative bootstrap for a managed ZeroDeck installation.
#
# Run only after obtaining the package hashes from the release's SHA256SUMS. Nothing is extracted or
# executed until both archives match caller-supplied SHA-256 digests. A new install never starts or
# enables anything unless `--start` is given. The channel public key (`trusted-root.json`) ships next
# to this script and the channel/release URLs default to this project's GitHub, so a plain install is:
#
#   sudo ./bootstrap.sh \
#     --package zerodeck-v0.1.0-linux-x86_64.tar.gz --sha256 <manual-sha256> \
#     --generation zerodeck-v0.1.0-linux-x86_64.managed.tar.gz --generation-sha256 <managed-sha256> \
#     --start
#
# After that, `sudo zerodeckctl update && sudo zerodeckctl upgrade --start` follows the channel.
set -euo pipefail

PROGRAM="bootstrap.sh"
# SteamOS replaces /usr on every OS update and keeps only part of /var, but /home persists. The
# update root therefore lives in a root-owned sibling of /home/deck, and the controller sits inside
# it. Units in /etc survive only when listed in the atomic-update keep-list (see install_keep_list).
DEFAULT_ROOT="/home/.zerodeck"
DEFAULT_CONTROLLER_ROOT="/home/.zerodeck"
DEFAULT_KEEP_LIST_DIR="/etc/atomic-update.conf.d"
DEFAULT_SYSTEMD_DIR="/etc/systemd/system"
DEFAULT_CONFIG_DIR="/etc/zerodeck"
# /usr/local is read-only on SteamOS, so no PATH link is installed unless one is requested.
DEFAULT_BIN_LINK=""
DEFAULT_DATA_DIR="/home/deck/homebrew"
DEFAULT_READY_URL="http://127.0.0.1:1337"

package=""
package_sha=""
generation=""
generation_sha=""
# The installer pipes this script into `bash /dev/stdin`; that handoff defines BASH_SOURCE as
# /dev/stdin. Other callers may still use `bash -s`, which has no source file. Leave script_dir empty
# in that case instead of silently resolving the caller's working directory, and require an explicit
# trusted root (see the default-trusted-root branch below).
script_dir=""
if [[ -n "${BASH_SOURCE[0]:-}" ]]; then
    script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fi
trusted_root=""
trusted_root_sha=""
# Signed channel documents live on a dedicated branch; release archives on GitHub releases.
metadata_url="https://raw.githubusercontent.com/ygorsimoes/zerodeck/channels/"
targets_url="https://github.com/ygorsimoes/zerodeck/releases/download/"
root="${DEFAULT_ROOT}"
controller_root="${DEFAULT_CONTROLLER_ROOT}"
systemd_dir="${DEFAULT_SYSTEMD_DIR}"
config_dir="${DEFAULT_CONFIG_DIR}"
bin_link="${DEFAULT_BIN_LINK}"
keep_list_dir="${DEFAULT_KEEP_LIST_DIR}"
data_dir="${DEFAULT_DATA_DIR}"
ready_url="${DEFAULT_READY_URL}"
systemctl="systemctl"
convert=0
import_decky=""
start=0
dry_run=0

usage() {
    cat >&2 <<EOF
usage: ${PROGRAM} --package <manual.tar.gz> --sha256 <hex>
                  --generation <managed.tar.gz> --generation-sha256 <hex>
                  [--trusted-root <trusted-root.json> --trusted-root-sha256 <hex>]
                  [--metadata-url URL] [--targets-url URL]
                  [--convert-existing-zerodeck] [--import-inactive-decky PATH]
                  [--start] [--dry-run] [--ready-url URL]
                  [--root DIR] [--controller-root DIR] [--systemd-dir DIR]
                  [--config-dir DIR] [--bin-link PATH] [--data-dir DIR]
                  [--systemctl PATH]

The package and generation hashes must come from outside the downloaded files (the release's
SHA256SUMS or another trusted channel). trusted-root.json holds the channel public key(s); it
ships next to this script and is installed as the trust anchor for \`zerodeckctl update\`.
EOF
    exit 2
}

die() {
    echo "${PROGRAM}: error: $*" >&2
    exit 1
}

warn() {
    echo "${PROGRAM}: warning: $*" >&2
}

need_value() {
    [[ $# -ge 2 && -n "$2" ]] || die "$1 requires a value"
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --package) need_value "$@"; package="$2"; shift 2 ;;
        --sha256) need_value "$@"; package_sha="$2"; shift 2 ;;
        --generation) need_value "$@"; generation="$2"; shift 2 ;;
        --generation-sha256) need_value "$@"; generation_sha="$2"; shift 2 ;;
        --trusted-root) need_value "$@"; trusted_root="$2"; shift 2 ;;
        --trusted-root-sha256) need_value "$@"; trusted_root_sha="$2"; shift 2 ;;
        --metadata-url) need_value "$@"; metadata_url="$2"; shift 2 ;;
        --targets-url) need_value "$@"; targets_url="$2"; shift 2 ;;
        --root) need_value "$@"; root="$2"; shift 2 ;;
        --controller-root) need_value "$@"; controller_root="$2"; shift 2 ;;
        --systemd-dir) need_value "$@"; systemd_dir="$2"; shift 2 ;;
        --config-dir) need_value "$@"; config_dir="$2"; shift 2 ;;
        --bin-link) need_value "$@"; bin_link="$2"; shift 2 ;;
        --keep-list-dir) need_value "$@"; keep_list_dir="$2"; shift 2 ;;
        --data-dir) need_value "$@"; data_dir="$2"; shift 2 ;;
        --ready-url) need_value "$@"; ready_url="$2"; shift 2 ;;
        --systemctl) need_value "$@"; systemctl="$2"; shift 2 ;;
        --convert-existing-zerodeck) convert=1; shift ;;
        --import-inactive-decky) need_value "$@"; import_decky="$2"; shift 2 ;;
        --start) start=1; shift ;;
        --dry-run) dry_run=1; shift ;;
        --help|-h) usage ;;
        *) die "unknown argument: $1" ;;
    esac
done

[[ -n "${package}" ]] || usage
[[ -n "${generation}" ]] || usage
if [[ -z "${trusted_root}" ]]; then
    # The public key ships inside the verified manual archive, next to this script.
    [[ -n "${script_dir}" ]] || die "${PROGRAM} was started without a source file (for example \
         through 'bash -s'); pass --trusted-root PATH --trusted-root-sha256 HEX, or run the \
         packaged bootstrap from the file extracted from the verified archive"
    trusted_root="${script_dir}/trusted-root.json"
    [[ -z "${trusted_root_sha}" ]] || die "--trusted-root-sha256 needs --trusted-root"
    [[ -f "${trusted_root}" ]] || die "trusted-root.json not found next to ${PROGRAM}"
    trusted_root_sha="$(sha256sum "${trusted_root}" | cut -d' ' -f1)"
fi
[[ "${package_sha}" =~ ^[0-9A-Fa-f]{64}$ ]] || die "--sha256 must be a 64-character SHA-256 hex digest"
[[ "${generation_sha}" =~ ^[0-9A-Fa-f]{64}$ ]] || die "--generation-sha256 must be a SHA-256 digest"
[[ "${trusted_root_sha}" =~ ^[0-9A-Fa-f]{64}$ ]] || die "--trusted-root-sha256 must be a SHA-256 digest"
[[ "${generation}" == *.managed.tar.gz ]] || die "the generation must be the .managed.tar.gz asset"
[[ -f "${package}" ]] || die "package not found: ${package}"
[[ -f "${generation}" ]] || die "managed generation not found: ${generation}"
[[ -f "${trusted_root}" ]] || die "trusted root not found: ${trusted_root}"
if [[ "${systemctl}" == */* ]]; then
    [[ -x "${systemctl}" ]] || die "systemctl not executable: ${systemctl}"
else
    command -v "${systemctl}" >/dev/null 2>&1 || die "systemctl not executable: ${systemctl}"
fi
command -v python3 >/dev/null 2>&1 || die "python3 is required"
if [[ -n "${metadata_url}" && ! "${metadata_url}" =~ ^https?:// ]]; then
    die "--metadata-url must be an http(s) URL"
fi
if [[ -n "${targets_url}" && ! "${targets_url}" =~ ^https?:// ]]; then
    die "--targets-url must be an http(s) URL"
fi
[[ "${ready_url}" =~ ^https?://[^/]+ ]] || die "--ready-url must be an http(s) URL"

sha256_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        python3 - "$1" <<'PY'
import hashlib, sys
print(hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest())
PY
    fi
}

check_digest() {
    local file="$1" expected="$2" label="$3" actual expected_lower
    actual="$(sha256_file "${file}")"
    expected_lower="$(printf '%s' "${expected}" | tr '[:upper:]' '[:lower:]')"
    if [[ "${actual}" != "${expected_lower}" ]]; then
        die "${label} SHA-256 mismatch: expected ${expected_lower}, got ${actual}"
    fi
}

# Destructive installation paths require root. Tests and operators may redirect every path below a
# temporary prefix; that never touches a system location, so it needs no privilege. Every default
# path must be overridden together: a partial override must not let an unprivileged caller write a
# remaining system path.
if [[ "$(id -u)" -ne 0 ]]; then
    [[ "${root}" != "${DEFAULT_ROOT}" ]] || \
        die "bootstrap must run as root or redirect every install path with --root"
    [[ "${controller_root}" != "${DEFAULT_CONTROLLER_ROOT}" ]] || \
        die "bootstrap must run as root or redirect every install path with --controller-root"
    [[ "${systemd_dir}" != "${DEFAULT_SYSTEMD_DIR}" ]] || \
        die "bootstrap must run as root or redirect every install path with --systemd-dir"
    [[ "${config_dir}" != "${DEFAULT_CONFIG_DIR}" ]] || \
        die "bootstrap must run as root or redirect every install path with --config-dir"
    [[ -z "${DEFAULT_BIN_LINK}" || "${bin_link}" != "${DEFAULT_BIN_LINK}" ]] || \
        die "bootstrap must run as root or redirect every install path with --bin-link"
fi

ensure_private_dir() {
    local path="$1" mode="$2"
    mkdir -p "${path}"
    chmod "${mode}" "${path}"
    if [[ "$(id -u)" -eq 0 ]]; then
        chown root:root "${path}"
    fi
}

ensure_owned_tree() {
    local path="$1"
    [[ "$(id -u)" -eq 0 ]] || return 0
    local owner mode
    owner="$(python3 - "${path}" <<'PY'
import os, sys
print(os.stat(sys.argv[1]).st_uid)
PY
)"
    [[ "${owner}" == "0" ]] || die "${path} must be owned by root, found uid ${owner}"
    mode="$(python3 - "${path}" <<'PY'
import os, sys
print(os.stat(sys.argv[1]).st_mode & 0o777)
PY
)"
    if (( (mode & 8#022) != 0 )); then
        die "${path} must not be group/other writable (mode ${mode})"
    fi
}

ensure_safe_ancestors() {
    local path="$1"
    [[ "$(id -u)" -eq 0 ]] || return 0
    python3 - "${path}" <<'PY'
import os
import sys

path = os.path.abspath(sys.argv[1])
current = os.path.sep
for part in [part for part in path.split(os.path.sep) if part]:
    current = os.path.join(current, part)
    try:
        metadata = os.lstat(current)
    except FileNotFoundError:
        break
    if os.path.islink(current):
        raise SystemExit(f"install path ancestor is a symlink: {current}")
    if metadata.st_uid != 0:
        raise SystemExit(f"install path ancestor is not root-owned: {current}")
    if metadata.st_mode & 0o022:
        raise SystemExit(f"install path ancestor is group/other writable: {current}")
PY
}

ensure_install_path() {
    local path="$1"
    [[ -L "${path}" ]] && die "install path must not be a symlink: ${path}"
    ensure_safe_ancestors "${path}"
    if [[ -e "${path}" ]]; then
        ensure_owned_tree "${path}"
    fi
}

# Validate the controller PATH link before any mutation. A repeat install or convert has an
# intentional symlink to this controller; anything else at that path is not ours to replace.
validate_bin_link() {
    [[ -n "${bin_link}" ]] || return 0
    if [[ -L "${bin_link}" ]]; then
        local target
        target="$(readlink "${bin_link}")"
        [[ "${target}" == "${controller_bin}" ]] || \
            die "refusing to replace an unexpected controller symlink: ${bin_link} -> ${target}"
    elif [[ -e "${bin_link}" ]]; then
        die "refusing to replace a non-symlink controller path: ${bin_link}"
    fi
}

verify_root_owned_tree() {
    local path="$1"
    [[ "$(id -u)" -eq 0 ]] || return 0
    python3 - "${path}" <<'PY'
import os, sys
root = sys.argv[1]
for base, dirs, files in os.walk(root):
    for name in [base, *[os.path.join(base, entry) for entry in dirs + files]]:
        metadata = os.lstat(name)
        if os.path.islink(name):
            raise SystemExit(f"existing generation contains a symlink: {name}")
        if metadata.st_uid != 0:
            raise SystemExit(f"existing generation path is not root-owned: {name}")
        if metadata.st_mode & 0o022:
            raise SystemExit(f"existing generation path is group/other writable: {name}")
PY
}

ensure_install_path "${root}"
ensure_install_path "${controller_root}"
ensure_install_path "${systemd_dir}"
ensure_install_path "${config_dir}"
[[ -z "${bin_link}" ]] || ensure_safe_ancestors "$(dirname "${bin_link}")"
for path in generations state tuf staging backup import; do
    [[ -L "${root}/${path}" ]] && die "update root child must not be a symlink: ${root}/${path}"
done
if [[ "${dry_run}" -eq 0 ]]; then
    ensure_private_dir "${root}" 0755
    ensure_private_dir "${root}/generations" 0755
    ensure_private_dir "${root}/state" 0700
    ensure_private_dir "${root}/tuf" 0700
    ensure_private_dir "${root}/staging" 0700
    ensure_private_dir "${root}/backup" 0700
    ensure_owned_tree "${root}"
    work="${root}/.bootstrap-$$"
else
    # A dry run must not create or chmod any system path.
    work="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-bootstrap-dry-run.XXXXXX")"
fi
umask 077
mkdir -p "${work}"
cleanup() {
    rm -rf "${work}"
}
trap cleanup EXIT

# ── Copy first, verify the copies, and never re-open a caller-controlled path ─────────────────
# Hashing the original path and then extracting it lets an attacker replace the file between the
# two opens. The root-only work directory is owned by this process for its lifetime; every later
# read (trusted-root parse, extraction, install) uses these copies.
inputs="${work}/inputs"
mkdir -p "${inputs}"
cp -- "${package}" "${inputs}/package.tar.gz"
cp -- "${generation}" "${inputs}/generation.tar.gz"
cp -- "${trusted_root}" "${inputs}/root.json"
for input in package.tar.gz generation.tar.gz root.json; do
    [[ -f "${inputs}/${input}" && ! -L "${inputs}/${input}" ]] || \
        die "verified input copy is not a regular file: ${inputs}/${input}"
done
: >"${work}/.inputs-copied"

check_digest "${inputs}/package.tar.gz" "${package_sha}" "manual package"
check_digest "${inputs}/generation.tar.gz" "${generation_sha}" "managed generation"
check_digest "${inputs}/root.json" "${trusted_root_sha}" "trusted root"

python3 - "${inputs}/root.json" <<'PY'
import json
import re
import sys

path = sys.argv[1]
try:
    document = json.load(open(path, encoding="utf-8"))
except (OSError, json.JSONDecodeError) as error:
    raise SystemExit(f"trusted keys file is not valid JSON: {error}")
keys = document.get("keys") if isinstance(document, dict) else None
if set(document) != {"keys"} or not isinstance(keys, list) or not keys:
    raise SystemExit('trusted keys file must be {"keys": ["<64 hex chars>", ...]}')
if any(not isinstance(key, str) or not re.fullmatch(r"[0-9a-f]{64}", key) for key in keys):
    raise SystemExit("trusted keys must be 32-byte lowercase hex ed25519 public keys")
PY
: >"${work}/.inputs-verified"

sync_tree() {
    python3 - "$1" <<'PY'
import os
import sys

root = sys.argv[1]
for base, directories, files in os.walk(root, topdown=False):
    for name in files:
        with open(os.path.join(base, name), "rb") as handle:
            os.fsync(handle.fileno())
    for name in directories:
        path = os.path.join(base, name)
        try:
            descriptor = os.open(path, os.O_RDONLY)
        except OSError:
            continue
        try:
            os.fsync(descriptor)
        finally:
            os.close(descriptor)
descriptor = os.open(root, os.O_RDONLY)
try:
    os.fsync(descriptor)
finally:
    os.close(descriptor)
PY
}

sync_dir() {
    python3 - "$1" <<'PY'
import os
import sys

path = sys.argv[1]
descriptor = os.open(path, os.O_RDONLY)
try:
    os.fsync(descriptor)
finally:
    os.close(descriptor)
PY
}

extract_archive() {
    local archive="$1" destination="$2" label="$3"
    python3 - "${archive}" "${destination}" "${label}" <<'PY'
import os
import sys
import tarfile
from pathlib import PurePosixPath

archive, destination, label = sys.argv[1:4]
try:
    handle = tarfile.open(archive, "r:gz")
except (tarfile.TarError, OSError) as error:
    raise SystemExit(f"{label} is not a readable gzip tar archive: {error}")
seen = set()
try:
    for member in handle.getmembers():
        if member.issym() or member.islnk():
            raise SystemExit(f"{label} contains a link: {member.name!r}")
        if not (member.isfile() or member.isdir()):
            raise SystemExit(f"{label} contains an unsupported entry: {member.name!r}")
        name = str(PurePosixPath(member.name))
        if name.startswith("/") or any(part == ".." for part in PurePosixPath(name).parts):
            raise SystemExit(f"{label} contains an unsafe path: {member.name!r}")
        normalized = "/".join(part for part in PurePosixPath(name).parts if part not in ("", "."))
        if not normalized or normalized in seen:
            raise SystemExit(f"{label} contains an empty or duplicate path: {member.name!r}")
        seen.add(normalized)
    os.makedirs(destination, mode=0o755)
    for member in handle.getmembers():
        name = "/".join(part for part in PurePosixPath(str(PurePosixPath(member.name))).parts if part not in ("", "."))
        target = os.path.join(destination, *name.split("/"))
        if member.isdir():
            os.makedirs(target, mode=0o755, exist_ok=True)
            os.chmod(target, 0o755)
            continue
        os.makedirs(os.path.dirname(target), mode=0o755, exist_ok=True)
        extracted = handle.extractfile(member)
        if extracted is None:
            raise SystemExit(f"{label} cannot read {member.name!r}")
        with open(target, "wb") as output:
            for chunk in iter(lambda: extracted.read(1024 * 1024), b""):
                output.write(chunk)
        mode = 0o755 if (member.mode & 0o111) else 0o644
        os.chmod(target, mode)
finally:
    handle.close()
PY
}

extract_archive "${inputs}/package.tar.gz" "${work}/manual" "manual package"
extract_archive "${inputs}/generation.tar.gz" "${work}/managed" "managed generation"


if ! python3 - "${work}/manual" "${work}/managed" >"${work}/identity" <<'PY'
import json
import os
import re
import sys

manual, managed = sys.argv[1:3]
SEMVER = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$")

def fail(message):
    raise SystemExit(message)

def require_file(root, relative, executable=False):
    path = os.path.join(root, relative)
    if not os.path.isfile(path) or os.path.islink(path):
        fail(f"required file is missing: {path}")
    if executable and not os.access(path, os.X_OK):
        fail(f"required executable is not executable: {path}")

def require_tree(root, relative):
    path = os.path.join(root, relative)
    if not os.path.isdir(path) or os.path.islink(path):
        fail(f"required directory is missing: {path}")
    if not any(files for _base, _dirs, files in os.walk(path)):
        fail(f"required directory has no files: {path}")

def identity(root, prefix=""):
    path = os.path.join(root, prefix, "release.json")
    if not os.path.isfile(path):
        fail(f"missing release manifest: {path}")
    document = json.load(open(path, encoding="utf-8"))
    if document.get("schema") != 1:
        fail(f"{path} must use schema 1")
    if not isinstance(document.get("version"), str) or not SEMVER.match(document["version"]):
        fail(f"{path} has an invalid version")
    if not isinstance(document.get("build_id"), str) or not document["build_id"].strip():
        fail(f"{path} has an empty build_id")
    return document

entries = [entry for entry in os.listdir(manual) if entry not in (".", "..")]
if len(entries) != 1 or not os.path.isdir(os.path.join(manual, entries[0])):
    fail(f"manual package must contain one wrapper directory, found {sorted(entries)}")
wrapper = entries[0]
if not re.fullmatch(r"zerodeck-.+-linux-[A-Za-z0-9_]+", wrapper):
    fail(f"unexpected manual package wrapper: {wrapper!r}")
manual_root = os.path.join(manual, wrapper)
require_file(manual_root, "bin/zerodeckd", executable=True)
require_file(manual_root, "bin/zerodeckctl", executable=True)
require_file(manual_root, "bootstrap.sh", executable=True)
for unit in (
    "zerodeck.service",
    "zerodeck-apply.service",
    "zerodeck-recovery.service",
    "zerodeck-check.service",
    "zerodeck-check.timer",
):
    require_file(manual_root, f"systemd/{unit}")
require_tree(manual_root, "python")
require_tree(manual_root, "frontend")
manual_identity = identity(manual_root)

top = {entry for entry in os.listdir(managed) if entry not in (".", "..")}
if top != {"release.json", "bin", "python", "frontend"}:
    fail(f"managed generation has unexpected root entries: {sorted(top)}")
require_file(managed, "bin/zerodeckd", executable=True)
require_tree(managed, "python")
require_tree(managed, "frontend")
managed_identity = identity(managed)
if manual_identity["version"] != managed_identity["version"] or manual_identity["build_id"] != managed_identity["build_id"]:
    fail(
        "manual and managed assets were not built from the same inputs: "
        f"{manual_identity} vs {managed_identity}"
    )
print(manual_identity["version"])
print(manual_identity["build_id"])
PY
then
    die "manual and managed assets failed layout or identity validation"
fi
identity_version="$(sed -n '1p' "${work}/identity")"
identity_build_id="$(sed -n '2p' "${work}/identity")"
if [[ -z "${identity_version}" || -z "${identity_build_id}" ]]; then
    die "could not read the release identity from the verified archives"
fi
wrapper="$(python3 - "${work}/manual" <<'PY'
import os, sys
root = sys.argv[1]
entries = [entry for entry in os.listdir(root) if entry not in (".", "..")]
print(entries[0])
PY
)"
manual_root="${work}/manual/${wrapper}"
digest="$(printf '%s' "${generation_sha}" | tr '[:upper:]' '[:lower:]')"
generation_dir="${root}/generations/${digest}"
controller_bin="${controller_root}/bin/zerodeckctl"
import_root="${root}/import"
units=(zerodeck.service zerodeck-apply.service zerodeck-recovery.service zerodeck-check.service zerodeck-check.timer)

decky_active() {
    local unit
    for unit in decky.service decky-loader.service plugin_loader.service; do
        if "${systemctl}" is-active --quiet "${unit}" >/dev/null 2>&1; then
            return 0
        fi
    done
    return 1
}

service_active() {
    "${systemctl}" is-active --quiet zerodeck.service >/dev/null 2>&1
}

validate_decky_import() {
    [[ -n "${import_decky}" ]] || return 0
    [[ -d "${import_decky}" ]] || die "inactive Decky path is not a directory: ${import_decky}"
    [[ -L "${import_root}" ]] && die "the import staging path must not be a symlink: ${import_root}"
    if [[ -e "${import_root}" && -n "$(ls -A "${import_root}" 2>/dev/null)" ]]; then
        die "${import_root} already contains staged imports; refusing to overwrite it. \
             Resolve or remove the staged import after review."
    fi
}

if decky_active; then
    die "Decky Loader is running (decky.service/decky-loader.service/plugin_loader.service is \
         active). Stop it explicitly first; this script never stops or rewrites a running Decky \
         installation."
fi
validate_decky_import

existing=0
for unit in "${units[@]}"; do
    [[ -e "${systemd_dir}/${unit}" ]] && existing=1
done
[[ -e "${controller_bin}" ]] && existing=1
[[ -e "${root}/current" || -e "${root}/state/update.json" ]] && existing=1
if [[ "${existing}" -eq 1 && "${convert}" -eq 0 ]]; then
    die "an existing ZeroDeck installation was found under ${root} or ${controller_root}; \
         pass --convert-existing-zerodeck to retain its data and previous generation"
fi

for path in \
    "${controller_bin}" \
    "${root}/current" \
    "${root}/state/update.json" \
    "${root}/state/apply.json" \
    "${config_dir}/trusted-root.json" \
    "${config_dir}/update.env"; do
    [[ -L "${path}" ]] && die "refusing to replace a symlinked installation path: ${path}"
done
for unit in "${units[@]}"; do
    [[ -L "${systemd_dir}/${unit}" ]] && die "refusing to replace a symlinked unit: ${systemd_dir}/${unit}"
done
validate_bin_link

was_active=0
if service_active; then
    was_active=1
    if [[ "${start}" -eq 0 ]]; then
        die "zerodeck.service is running; pass --start to stop and restart it as part of the \
             conversion, or stop it explicitly before bootstrapping"
    fi
fi

if [[ "${dry_run}" -eq 1 ]]; then
    echo "${PROGRAM}: verified ${package} and ${generation}"
    echo "${PROGRAM}: would install generation ${digest} (version ${identity_version}, build ${identity_build_id})"
    echo "${PROGRAM}: would install controller to ${controller_bin}"
    echo "${PROGRAM}: would install units to ${systemd_dir}"
    echo "${PROGRAM}: start requested: ${start}"
    exit 0
fi

# ── Install the generation under its verified archive digest ───────────────────────────────────
generation_existed=0
if [[ -L "${generation_dir}" ]]; then
    die "generation path must not be a symlink: ${generation_dir}"
fi
if [[ -d "${generation_dir}" ]]; then
    generation_existed=1
    verify_root_owned_tree "${generation_dir}"
    python3 - "${generation_dir}/release.json" "${identity_version}" "${identity_build_id}" <<'PY'
import json, sys
path, version, build_id = sys.argv[1:4]
try:
    document = json.load(open(path, encoding="utf-8"))
except (OSError, json.JSONDecodeError) as error:
    raise SystemExit(f"existing generation manifest is unreadable: {error}")
if document.get("schema") != 1 or document.get("version") != version or document.get("build_id") != build_id:
    raise SystemExit("an existing generation directory has a different identity; refusing to overwrite it")
PY
else
    staged_generation="${root}/generations/.bootstrap-${digest}-$$"
    rm -rf "${staged_generation}"
    mv "${work}/managed" "${staged_generation}"
    if [[ "$(id -u)" -eq 0 ]]; then
        chown -R root:root "${staged_generation}"
    fi
    find "${staged_generation}" -type d -exec chmod 0755 {} +
    find "${staged_generation}" -type f -exec chmod 0644 {} +
    chmod 0755 "${staged_generation}/bin/zerodeckd"
    # Persist the complete generation tree before `current` can reference it; a power loss after
    # the switch must never leave an empty or partially written generation.
    sync_tree "${staged_generation}"
    sync_dir "${root}/generations"
    mv "${staged_generation}" "${generation_dir}"
    sync_dir "${root}/generations"
fi

temp_controller="${manual_root}/bin/zerodeckctl"
check_arguments=(--root "${root}" bootstrap --generation "${digest}" --check)
if [[ "${convert}" -eq 1 ]]; then
    check_arguments+=(--convert-existing-zerodeck)
fi
if ! "${temp_controller}" "${check_arguments[@]}"; then
    if [[ "${generation_existed}" -eq 0 ]]; then
        rm -rf "${generation_dir}"
    fi
    die "the new controller refused the bootstrap plan (pending activation, corrupt state, or an \
         unsafe existing installation); nothing was replaced"
fi

# ── Snapshot everything the conversion can replace, then install ──────────────────────────────
backup_dir="${root}/backup/bootstrap-$(date -u +%Y%m%dT%H%M%SZ)-$$"
mkdir -p "${backup_dir}/systemd" "${backup_dir}/config" "${backup_dir}/root"
chmod 0700 "${backup_dir}"
[[ -e "${controller_bin}" ]] && cp -a "${controller_bin}" "${backup_dir}/controller"
if [[ -n "${bin_link}" ]] && [[ -e "${bin_link}" || -L "${bin_link}" ]]; then
    cp -a "${bin_link}" "${backup_dir}/bin-link"
fi
keep_file="${keep_list_dir}/zerodeck.conf"
if [[ -f "${keep_file}" ]]; then
    cp -a "${keep_file}" "${backup_dir}/keep-list"
fi
for unit in "${units[@]}"; do
    if [[ -e "${systemd_dir}/${unit}" ]]; then
        cp -a "${systemd_dir}/${unit}" "${backup_dir}/systemd/${unit}"
    fi
done
if [[ -d "${systemd_dir}/zerodeck.service.d" ]]; then
    cp -a "${systemd_dir}/zerodeck.service.d" "${backup_dir}/systemd/dropins"
fi
for name in current state/update.json state/apply.json; do
    if [[ -e "${root}/${name}" ]]; then
        mkdir -p "$(dirname "${backup_dir}/root/${name}")"
        cp -a "${root}/${name}" "${backup_dir}/root/${name}"
    fi
done
for name in trusted-root.json update.env; do
    if [[ -e "${config_dir}/${name}" ]]; then
        cp -a "${config_dir}/${name}" "${backup_dir}/config/${name}"
    fi
done
# Restore exact enablement, not merely unit files: `systemctl enable` owns the *.wants links.
: >"${backup_dir}/enabled.tsv"
for unit in "${units[@]}"; do
    if state="$("${systemctl}" is-enabled "${unit}" 2>/dev/null)"; then
        rc=0
    else
        rc=$?
        state="${state:-disabled}"
    fi
    printf '%s\t%s\t%s\n' "${unit}" "${rc}" "${state}" >>"${backup_dir}/enabled.tsv"
done
chmod 0600 "${backup_dir}/enabled.tsv"
{
    printf 'version=%s\n' "${identity_version}"
    printf 'build_id=%s\n' "${identity_build_id}"
    printf 'generation=%s\n' "${digest}"
    printf 'was_active=%s\n' "${was_active}"
    printf 'converted=%s\n' "${existing}"
} >"${backup_dir}/MANIFEST"
chmod 0600 "${backup_dir}/MANIFEST"

if [[ "${was_active}" -eq 1 ]]; then
    "${systemctl}" stop zerodeck.service || die "cannot stop the existing zerodeck.service"
fi

install_controller() {
    mkdir -p "$(dirname "${controller_bin}")"
    chmod 0755 "$(dirname "${controller_bin}")"
    local staged="${controller_bin}.new.$$"
    install -m 0755 "${temp_controller}" "${staged}"
    mv "${staged}" "${controller_bin}"
    if [[ "$(id -u)" -eq 0 ]]; then
        chown root:root "${controller_bin}"
    fi
}

install_bin_link() {
    [[ -n "${bin_link}" ]] || return 0
    local directory staged
    directory="$(dirname "${bin_link}")"
    mkdir -p "${directory}"
    chmod 0755 "${directory}"
    if [[ -e "${bin_link}" && ! -L "${bin_link}" ]]; then
        echo "${PROGRAM}: error: refusing to replace a non-symlink controller path: ${bin_link}" >&2
        return 1
    fi
    if [[ -L "${bin_link}" ]]; then
        if [[ "$(readlink "${bin_link}")" == "${controller_bin}" ]]; then
            return 0
        fi
        echo "${PROGRAM}: error: refusing to replace an unexpected controller symlink: ${bin_link}" >&2
        return 1
    fi
    staged="${directory}/.zerodeckctl.$$"
    ln -s "${controller_bin}" "${staged}"
    mv -f "${staged}" "${bin_link}"
    if [[ "$(id -u)" -eq 0 ]]; then
        chown -h root:root "${bin_link}"
    fi
}

install_config() {
    mkdir -p "${config_dir}"
    chmod 0755 "${config_dir}"
    local staged="${config_dir}/.trusted-root.$$"
    install -m 0644 "${inputs}/root.json" "${staged}"
    mv "${staged}" "${config_dir}/trusted-root.json"
    local env_staged="${config_dir}/.update.env.$$"
    {
        echo "# Generated by ZeroDeck bootstrap.sh; keep this file root-owned."
        echo "ZERODECK_UPDATE_TRUSTED_ROOT=${config_dir}/trusted-root.json"
        [[ -n "${metadata_url}" ]] && echo "ZERODECK_UPDATE_METADATA_URL=${metadata_url}"
        [[ -n "${targets_url}" ]] && echo "ZERODECK_UPDATE_TARGETS_URL=${targets_url}"
    } >"${env_staged}"
    chmod 0644 "${env_staged}"
    mv "${env_staged}" "${config_dir}/update.env"
    if [[ "$(id -u)" -eq 0 ]]; then
        chown -R root:root "${config_dir}/trusted-root.json" "${config_dir}/update.env"
    fi
}

install_units() {
    local unit staged
    mkdir -p "${systemd_dir}"
    chmod 0755 "${systemd_dir}"
    for unit in "${units[@]}"; do
        if [[ -L "${systemd_dir}/${unit}" ]]; then
            echo "${PROGRAM}: error: refusing to replace a symlinked unit: ${systemd_dir}/${unit}" >&2
            return 1
        fi
        staged="${systemd_dir}/.${unit}.new.$$"
        install -m 0644 "${manual_root}/systemd/${unit}" "${staged}"
        mv "${staged}" "${systemd_dir}/${unit}"
        if [[ "$(id -u)" -eq 0 ]]; then
            chown root:root "${systemd_dir}/${unit}"
        fi
    done
}

# SteamOS (3.6+) discards every /etc file that is not allow-listed when it installs an OS update.
# The directory only exists there; elsewhere nothing is written. The enablement symlinks matter as
# much as the units: without them the units survive but come back disabled.
install_keep_list() {
    [[ -d "${keep_list_dir}" ]] || return 0
    local staged="${keep_list_dir}/.zerodeck.conf.new.$$"
    {
        echo "# Generated by ZeroDeck bootstrap.sh: keep the managed loader across SteamOS updates."
        for unit in "${units[@]}"; do
            echo "/etc/systemd/system/${unit}"
        done
        echo "/etc/systemd/system/*.wants/zerodeck*"
        echo "/etc/systemd/system/zerodeck*.service.d/*"
        echo "/etc/zerodeck/trusted-root.json"
        echo "/etc/zerodeck/update.env"
        echo "/etc/atomic-update.conf.d/zerodeck.conf"
    } >"${staged}" || return 1
    chmod 0644 "${staged}" || return 1
    mv "${staged}" "${keep_list_dir}/zerodeck.conf" || return 1
    if [[ "$(id -u)" -eq 0 ]]; then
        chown root:root "${keep_list_dir}/zerodeck.conf" || return 1
    fi
}

rollback_install() {
    local reason="$1"
    set +e
    "${systemctl}" stop zerodeck.service >/dev/null 2>&1
    local unit
    for unit in "${units[@]}"; do
        rm -f "${systemd_dir}/${unit}"
        if [[ -e "${backup_dir}/systemd/${unit}" ]]; then
            cp -a "${backup_dir}/systemd/${unit}" "${systemd_dir}/${unit}"
        fi
    done
    if [[ -f "${backup_dir}/enabled.tsv" ]]; then
        while IFS=$'\t' read -r unit rc state; do
            if [[ "${rc}" == "0" && "${state}" == "enabled" ]]; then
                "${systemctl}" enable "${unit}" >/dev/null 2>&1 || \
                    warn "could not restore enabled state for ${unit} (${state})"
            else
                "${systemctl}" disable "${unit}" >/dev/null 2>&1 || true
            fi
        done <"${backup_dir}/enabled.tsv"
    else
        for unit in "${units[@]}"; do
            "${systemctl}" disable "${unit}" >/dev/null 2>&1 || true
        done
    fi
    if [[ -e "${backup_dir}/controller" ]]; then
        mkdir -p "$(dirname "${controller_bin}")"
        cp -a "${backup_dir}/controller" "${controller_bin}"
    else
        rm -f "${controller_bin}"
    fi
    if [[ -n "${bin_link}" ]]; then
        rm -f "${bin_link}"
        if [[ -e "${backup_dir}/bin-link" || -L "${backup_dir}/bin-link" ]]; then
            cp -a "${backup_dir}/bin-link" "${bin_link}"
        fi
    fi
    rm -f "${keep_file}"
    if [[ -e "${backup_dir}/keep-list" ]]; then
        cp -a "${backup_dir}/keep-list" "${keep_file}"
    fi
    local name
    for name in trusted-root.json update.env; do
        rm -f "${config_dir}/${name}"
        if [[ -e "${backup_dir}/config/${name}" ]]; then
            cp -a "${backup_dir}/config/${name}" "${config_dir}/${name}"
        fi
    done
    for name in current state/update.json state/apply.json; do
        rm -f "${root}/${name}"
        if [[ -e "${backup_dir}/root/${name}" ]]; then
            mkdir -p "$(dirname "${root}/${name}")"
            cp -a "${backup_dir}/root/${name}" "${root}/${name}"
        fi
    done
    if [[ "${generation_existed}" -eq 0 ]]; then
        rm -rf "${generation_dir}"
    fi
    "${systemctl}" daemon-reload >/dev/null 2>&1
    if [[ "${was_active}" -eq 1 ]]; then
        "${systemctl}" start zerodeck.service >/dev/null 2>&1 || \
            warn "previous zerodeck.service did not restart; inspect it manually"
    fi
    set -e
    echo "${PROGRAM}: rolled back to the previous installation after: ${reason}" >&2
}

if ! install_controller; then
    rollback_install "controller installation failed"
    exit 1
fi
if ! install_config; then
    rollback_install "trusted root or update environment installation failed"
    exit 1
fi
if ! install_bin_link; then
    rollback_install "controller PATH link installation failed"
    exit 1
fi
# Phase 1: switch `current` and record a pending transaction. The generation is not marked
# `last_confirmed` until the daemon has actually served the matching authenticated `/readyz`
# identity (or until a no-start bootstrap explicitly confirms it below).
if ! "${controller_bin}" --root "${root}" bootstrap --generation "${digest}" --prepare \
        $( [[ "${convert}" -eq 1 ]] && echo --convert-existing-zerodeck ); then
    rollback_install "controller bootstrap prepare failed"
    exit 1
fi
chmod 0600 "${root}/state/update.json" 2>/dev/null || true
chmod 0644 "${root}/current" 2>/dev/null || true

if ! install_units; then
    rollback_install "systemd unit installation failed"
    exit 1
fi
if ! install_keep_list; then
    rollback_install "SteamOS keep-list installation failed"
    exit 1
fi
if ! "${systemctl}" daemon-reload; then
    rollback_install "systemctl daemon-reload failed"
    exit 1
fi

confirm_bootstrap() {
    if ! "${controller_bin}" --root "${root}" bootstrap --confirm; then
        rollback_install "controller bootstrap confirmation failed"
        exit 1
    fi
}

wait_for_ready() {
    local invocation
    invocation="$("${systemctl}" show -p InvocationID --value zerodeck.service 2>/dev/null || true)"
    if [[ -z "${invocation}" ]]; then
        echo "${PROGRAM}: error: zerodeck.service has no InvocationID after start" >&2
        return 1
    fi
    python3 - "${ready_url}" "${identity_version}" "${identity_build_id}" "${invocation}" <<'PY'
import json
import sys
import time
import urllib.error
import urllib.request

base, version, build_id, invocation = sys.argv[1:5]
base = base.rstrip("/")
deadline = time.monotonic() + 60
last = "no readiness response"
while time.monotonic() < deadline:
    try:
        with urllib.request.urlopen(f"{base}/auth/token", timeout=5) as response:
            token = response.read().decode("utf-8").strip()
        request = urllib.request.Request(
            f"{base}/readyz", headers={"X-Decky-Auth": token}
        )
        with urllib.request.urlopen(request, timeout=5) as response:
            document = json.loads(response.read())
        if document.get("version") != version:
            last = f"/readyz version {document.get('version')!r} != {version!r}"
        elif document.get("build_id") != build_id:
            last = f"/readyz build_id {document.get('build_id')!r} != {build_id!r}"
        elif document.get("python_host_ready") is not True:
            last = "/readyz reports python_host_ready is not true"
        elif document.get("invocation_id") != invocation:
            last = (
                f"/readyz invocation_id {document.get('invocation_id')!r} "
                f"!= systemd InvocationID {invocation!r}"
            )
        else:
            raise SystemExit(0)
    except (OSError, ValueError, urllib.error.URLError) as error:
        last = str(error)
    time.sleep(0.2)
raise SystemExit(f"zerodeck.service did not become ready: {last}")
PY
}

if [[ -n "${import_decky}" ]]; then
    imported_at="$(date -u +%Y%m%dT%H%M%SZ)"
    staged_import="${import_root}/decky-${imported_at}-$$"
    if ! mkdir -p "${import_root}" "${staged_import}" \
        || ! chmod 0700 "${import_root}" "${staged_import}" \
        || ! cp -a "${import_decky}/." "${staged_import}/"; then
        rm -rf "${staged_import}"
        rollback_install "inactive Decky import failed"
        exit 1
    fi
    if [[ "$(id -u)" -eq 0 ]]; then
        chown -R root:root "${import_root}"
    fi
    python3 - "${root}/state/import.json" "${import_decky}" "${staged_import}" \
        "${data_dir}" "${imported_at}" <<'PY'
import json, os, sys
path, source, staged, expected_data, imported_at = sys.argv[1:6]
document = {
    "schema": 1,
    "source": os.path.abspath(source),
    "staged_path": os.path.abspath(staged),
    "expected_data_root": os.path.abspath(expected_data),
    "imported_at": imported_at,
    "copy_only": True,
    "root_plugins": "blocked",
    "activated": False,
    "adoption": "review the staged copy, then install individual plugins with a verified package; imported root plugins are never activated from this staging tree",
}
temp = path + ".tmp"
with open(temp, "w", encoding="utf-8") as handle:
    json.dump(document, handle, indent=2)
    handle.write("\n")
os.replace(temp, path)
PY
    chmod 0644 "${root}/state/import.json"
    echo "${PROGRAM}: staged inactive Decky import at ${staged_import}; nothing was activated"
    echo "${PROGRAM}: imported root plugins are blocked and the host data root ${data_dir} was not created"
fi

if [[ "${start}" -eq 1 ]]; then
    if ! "${systemctl}" enable zerodeck-recovery.service zerodeck.service; then
        rollback_install "could not enable the managed units"
        exit 1
    fi
    # `start` already waits for a Type=notify unit to send READY=1; `--wait` additionally blocks
    # until the long-running daemon exits, which is never the intent here.
    if ! "${systemctl}" start zerodeck.service; then
        rollback_install "zerodeck.service did not start"
        exit 1
    fi
    active=0
    for (( attempt = 0; attempt < 30; attempt++ )); do
        state="$("${systemctl}" show -p ActiveState --value zerodeck.service 2>/dev/null || true)"
        pid="$("${systemctl}" show -p MainPID --value zerodeck.service 2>/dev/null || true)"
        if [[ "${state}" == "active" && "${pid}" =~ ^[0-9]+$ && "${pid}" -gt 0 ]]; then
            active=1
            break
        fi
        sleep 1
    done
    if [[ "${active}" -eq 0 ]]; then
        rollback_install "zerodeck.service did not become active with a main process"
        exit 1
    fi
    if ! wait_for_ready; then
        rollback_install "zerodeck.service did not serve the expected authenticated readiness identity"
        exit 1
    fi
    confirm_bootstrap
else
    # The operator explicitly chose not to start the service. There is no process to probe, so
    # record the generation as confirmed and keep the units disabled/stopped.
    confirm_bootstrap
fi

echo "${PROGRAM}: installed generation ${digest} (version ${identity_version}, build ${identity_build_id})"
echo "${PROGRAM}: controller ${controller_bin}"
echo "${PROGRAM}: previous installation backup ${backup_dir}"
if [[ "${start}" -eq 1 ]]; then
    echo "${PROGRAM}: zerodeck.service started"
else
    echo "${PROGRAM}: units installed but not enabled or started; rerun with --start or use systemctl"
fi

