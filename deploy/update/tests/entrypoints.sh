#!/usr/bin/env bash
# Exercise the one-command install/uninstall entry point contracts without touching the host.
set -euo pipefail

tests_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${tests_dir}/../../.." && pwd)"

bash -n "${repo_root}/deploy/update/install.sh"
bash -n "${repo_root}/deploy/update/uninstall.sh"
[[ -x "${repo_root}/deploy/update/uninstall.sh" ]]

tmp="$(mktemp -d "${TMPDIR:-/tmp}/zerodeck-entrypoints.XXXXXX")"
trap 'rm -rf "${tmp}"' EXIT
mkdir -p "${tmp}/bin"
log="${tmp}/cli-args"
cli="${tmp}/bin/zerodeck"
# shellcheck disable=SC2016 # $@ expands only when the generated stub runs.
printf '#!/usr/bin/env bash\nprintf "%%s\\n" "$@" > "%s"\n' "${log}" >"${cli}"
chmod 0755 "${cli}"
# shellcheck disable=SC2016 # $@ expands only when the generated stub runs.
printf '#!/usr/bin/env bash\nshift\n[[ "${1:-}" == "--" ]] && shift\nexec "$@"\n' \
    >"${tmp}/bin/sudo"
chmod 0755 "${tmp}/bin/sudo"

PATH="${tmp}/bin:${PATH}" ZERODECK_CLI="${cli}" \
    bash "${repo_root}/deploy/update/uninstall.sh" --yes
expected=$'--yes\nuninstall'
[[ "$(cat "${log}")" == "${expected}" ]] || {
    echo "uninstall.sh did not forward --yes uninstall" >&2
    exit 1
}
rm -f "${log}"

if PATH="${tmp}/bin:${PATH}" ZERODECK_CLI="${cli}" \
    bash "${repo_root}/deploy/update/uninstall.sh" </dev/null >"${tmp}/out" 2>"${tmp}/err"; then
    echo "uninstall.sh accepted noninteractive input without --yes" >&2
    exit 1
fi
grep -q "terminal for confirmation" "${tmp}/err"
[[ ! -e "${log}" ]] || {
    echo "uninstall.sh executed the CLI before confirmation" >&2
    exit 1
}

echo "install/uninstall entrypoint test passed"
