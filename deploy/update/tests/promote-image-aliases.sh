#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "${tmp}"' EXIT
export PATH="${tmp}:${PATH}"
export alias_log="${tmp}/docker.log"

cat >"${tmp}/gh" <<'SH'
#!/usr/bin/env bash
[[ "$*" == 'api repos/Owner/ZeroDeck/releases/latest --jq .tag_name' ]] || exit 1
printf '%s\n' "${fixture_latest:?}"
SH
cat >"${tmp}/docker" <<'SH'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"${alias_log}"
SH
chmod +x "${tmp}/gh" "${tmp}/docker"

digest="sha256:$(printf 'a%.0s' {1..64})"
promote() {
    bash "${here}/../promote-image-aliases.sh" Owner/ZeroDeck "$1" "${digest}" "${1#v}"
}

unset fixture_latest
if promote v0.1.8; then
    echo "image aliases: proceeded without a verified latest release" >&2
    exit 1
fi
test ! -e "${alias_log}"

command_prefix="buildx imagetools create --prefer-index=false"
image="ghcr.io/owner/zerodeck"
promote v0.1.9-beta.1
export fixture_latest=v0.1.8
promote v0.1.7
promote v0.1.8
diff -u - "${alias_log}" <<EOF
${command_prefix} --tag ${image}:0.1.9-beta.1 --tag ${image}:beta ${image}@${digest}
${command_prefix} --tag ${image}:0.1.7 ${image}@${digest}
${command_prefix} --tag ${image}:0.1.8 --tag ${image}:0.1 --tag ${image}:latest ${image}@${digest}
EOF
echo "image aliases: qualified digest promotion and refusal paths passed"
