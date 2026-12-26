#!/usr/bin/env bash
# Wave 4 regression check for P0-03:
# `.github/workflows/preview.yml` requires the `ci-package` artifact from `ci.yml`,
# but `.github/workflows/ci.yml` no longer uploads `ci-package`.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
preview_yml="${repo_root}/.github/workflows/preview.yml"
ci_yml="${repo_root}/.github/workflows/ci.yml"

required_names="$(grep -oE '\.name == "[^"]+"' "${preview_yml}" | sed -E 's/\.name == "([^"]+)"/\1/' | sort -u)"
if [[ -z "${required_names}" ]]; then
    echo "error: could not extract required artifact names from ${preview_yml}" >&2
    exit 1
fi

uploaded_names="$(python3 - "${repo_root}/.github/workflows" <<'PY'
import glob, os, re, sys
wf_dir = sys.argv[1]
names = []
for path in sorted(glob.glob(os.path.join(wf_dir, "*.yml"))):
    with open(path, encoding="utf-8") as fh:
        lines = fh.readlines()
    for i, line in enumerate(lines):
        if "actions/upload-artifact" in line:
            window = "".join(lines[i:i+10])
            m = re.search(r"^\s+name:\s*['\"]?([^'\"#\n]+)", window, re.M)
            if m:
                names.append(f"{os.path.basename(path)}:{m.group(1).strip()}")
for item in names:
    print(item)
PY
)"

echo "Required by preview.yml: $(echo "${required_names}" | tr '\n' ' ')"
echo "Uploaded across workflows:"
echo "${uploaded_names}" | sed 's/^/  - /'

missing=0
while IFS= read -r name; do
    [[ -z "${name}" ]] && continue
    if ! grep -q "^ci\.yml:${name}$" <<<"${uploaded_names}"; then
        echo "W4-P0-03 REPRODUCED: preview.yml requires artifact '${name}' from ci.yml, but ci.yml does not upload it" >&2
        missing=1
    fi
done <<<"${required_names}"

exit "${missing}"
