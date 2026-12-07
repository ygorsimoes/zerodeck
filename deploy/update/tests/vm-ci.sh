#!/usr/bin/env bash
# Run the updater VM gate against a pinned Arch Linux cloud image (systemd, SSH, passwordless sudo).
#
#   deploy/update/tests/vm-ci.sh <dist-dir> <tag> <candidate-managed-archive> [candidate-sha256]
#       [candidate-manual-archive] [installer-bundle-dir]
#
# Needs qemu-system-x86_64, qemu-img, cloud-localds (cloud-image-utils), curl, ssh-keygen and the
# archives written by `just dist <tag>` plus a newer managed archive from `just build-vm-candidate`.
# The image digest is pinned here and verified before use.
# This is a generic systemd VM, not SteamOS: it proves update, rollback and crash recovery.
# SteamOS-specific persistence differs on a real device and is not an automated gate.
set -euo pipefail

IMAGE_URL="https://geo.mirror.pkgbuild.com/images/v20261115.625457/Arch-Linux-x86_64-cloudimg-20261115.625457.qcow2"
IMAGE_SHA256="dbd02830f6eb0fe07ef6e5edaddbae8b577ce4296d9e79118904704cce0a1f60"
# The gate must log in as a desktop user, not root: `install.sh` refuses to run as root and the
# uninstaller only accepts a home owned by the user that invoked `sudo` (SUDO_UID).
GUEST_USER="deck"

if [[ $# -lt 3 || $# -gt 6 ]]; then
    echo "usage: vm-ci.sh <dist-dir> <tag> <candidate-managed-archive> [candidate-sha256] [candidate-manual-archive] [installer-bundle-dir]" >&2
    exit 2
fi
dist="$1"
tag="$2"
candidate="$3"
candidate_sha256=""
candidate_manual=""
installer_bundle=""
if [[ $# -ge 4 ]]; then
    candidate_sha256="$4"
fi
if [[ $# -ge 5 && -n "$5" ]]; then
    candidate_manual="$5"
fi
if [[ $# -ge 6 && -n "$6" ]]; then
    installer_bundle="$6"
fi
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-vm-ci.XXXXXX")"
trap 'rm -rf "${work}"' EXIT
work_dir_args=()
if [[ -n "${ZERODECK_VM_WORK_DIR:-}" ]]; then
    work_dir_args=(--work-dir "${ZERODECK_VM_WORK_DIR}")
fi

curl --fail --silent --show-error --location --connect-timeout 10 --max-time 120 \
    --retry 3 --retry-max-time 120 --output "${work}/base.qcow2" "${IMAGE_URL}"
printf '%s  %s\n' "${IMAGE_SHA256}" "${work}/base.qcow2" | sha256sum --check --status || {
    echo "error: the downloaded Arch image does not match its pinned SHA-256" >&2
    exit 1
}

ssh-keygen -q -t ed25519 -N '' -f "${work}/key"
cat >"${work}/user-data" <<YAML
#cloud-config
users:
  - name: ${GUEST_USER}
    gecos: ZeroDeck desktop user
    shell: /bin/bash
    sudo: ALL=(ALL) NOPASSWD:ALL
    ssh_authorized_keys:
      - $(cat "${work}/key.pub")
ssh_pwauth: false
disable_root: true
YAML
printf 'instance-id: zerodeck-vm-ci\nlocal-hostname: zerodeck-vm\n' >"${work}/meta-data"
cloud-localds "${work}/seed.img" "${work}/user-data" "${work}/meta-data"

candidate_args=()
if [[ -n "${candidate_sha256}" ]]; then
    candidate_args=(--candidate-sha256 "${candidate_sha256}")
fi
manual_args=()
if [[ -n "${candidate_manual}" ]]; then
    manual_args=(--candidate-manual "${candidate_manual}")
fi
bundle_args=()
if [[ -n "${installer_bundle}" ]]; then
    bundle_args=(--installer-bundle "${installer_bundle}")
fi

bash "${here}/vm.sh" \
    --image "${work}/base.qcow2" --image-sha256 "${IMAGE_SHA256}" \
    --ssh-key "${work}/key" --ssh-user "${GUEST_USER}" \
    --manual "${dist}/zerodeck-${tag}-linux-x86_64.tar.gz" \
    --managed "${dist}/zerodeck-${tag}-linux-x86_64.managed.tar.gz" \
    --candidate "${candidate}" "${candidate_args[@]}" \
    "${manual_args[@]}" "${bundle_args[@]}" \
    --profile "${ZERODECK_VM_PROFILE:-full}" \
    "${work_dir_args[@]}" \
    --accel kvm \
    --qemu-arg -drive --qemu-arg "file=${work}/seed.img,if=virtio,format=raw,readonly=on"
