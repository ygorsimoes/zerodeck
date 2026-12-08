#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "${tmp}"' EXIT
export PATH="${tmp}:${PATH}"
export alias_log="${tmp}/docker.log"

cat >"${tmp}/gh" <<'SH'
#!/usr/bin/env bash
[[ "$*" == 'api repos/Owner/ZeroDeck/releases?per_page=100' ]] || exit 1
printf '%s\n' "${fixture_releases:?}"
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
command_prefix="buildx imagetools create --prefer-index=false"
image="ghcr.io/owner/zerodeck"

# No published release yet: only the immutable version tag is created.
: >"${alias_log}"
export fixture_releases='[]'
promote v0.1.8
diff -u - "${alias_log}" <<EOF
${command_prefix} --tag ${image}:0.1.8 ${image}@${digest}
EOF

# A beta moves the opt-in alias only when it is the newest published beta.
: >"${alias_log}"
export fixture_releases='[{"tag_name":"v0.1.9-beta.2","draft":false,"prerelease":true},{"tag_name":"v0.1.9-beta.1","draft":false,"prerelease":true}]'
promote v0.1.9-beta.1
diff -u - "${alias_log}" <<EOF
${command_prefix} --tag ${image}:0.1.9-beta.1 ${image}@${digest}
EOF

: >"${alias_log}"
promote v0.1.9-beta.2
diff -u - "${alias_log}" <<EOF
${command_prefix} --tag ${image}:0.1.9-beta.2 --tag ${image}:beta ${image}@${digest}
EOF

# A stable release that is not the newest stable gets only its immutable version tag.
: >"${alias_log}"
export fixture_releases='[{"tag_name":"v0.1.8","draft":false,"prerelease":false},{"tag_name":"v0.1.7","draft":false,"prerelease":false}]'
promote v0.1.7
diff -u - "${alias_log}" <<EOF
${command_prefix} --tag ${image}:0.1.7 ${image}@${digest}
EOF

# The newest stable also moves the minor and latest aliases.
: >"${alias_log}"
promote v0.1.8
diff -u - "${alias_log}" <<EOF
${command_prefix} --tag ${image}:0.1.8 --tag ${image}:0.1 --tag ${image}:latest ${image}@${digest}
EOF

echo "image aliases: monotonic promotion and refusal paths passed"
