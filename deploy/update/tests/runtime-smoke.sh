#!/usr/bin/env bash
# Exercise the packaged runtime image end to end against a fixture plugin.
#
#   runtime-smoke.sh <base-url> <expected-build-id> [ok|fail]
#
# Requires the compose `zerodeckd` service to be running with a fixture plugin already installed in
# its home (the daemon discovers plugins at startup). `ok` expects the fixture plugin's `echo`
# method to answer; `fail` expects the backend call to report an error, proving the check is not
# vacuous.
set -euo pipefail

base="${1:?usage: runtime-smoke.sh <base-url> <build-id> [ok|fail]}"
expected_build="${2:?expected build id required}"
expect="${3:-ok}"
[[ "${expect}" == ok || "${expect}" == fail ]] || { echo "expect must be ok or fail" >&2; exit 2; }


json_field() {
    python3 - "$1" "$2" <<'PY'
import json
import sys

document = json.loads(sys.argv[1])
value = document
for key in sys.argv[2].split("."):
    value = value[key]
print(value)
PY
}

curl_auth() {
    curl --silent --show-error --fail --max-time 10 -H "X-Decky-Auth: ${token}" "$@"
}

deadline=$((SECONDS + 60))
until curl --silent --fail --max-time 2 "${base}/healthz" >/dev/null 2>&1; do
    (( SECONDS < deadline )) || { echo "error: ${base}/healthz did not answer" >&2; exit 1; }
    sleep 1
done

token="$(curl --silent --show-error --fail --max-time 10 "${base}/auth/token")"
[[ -n "${token}" ]] || { echo "error: /auth/token returned an empty token" >&2; exit 1; }

ready="$(curl_auth "${base}/readyz")"
reported_build="$(json_field "${ready}" build_id)"
if [[ "${reported_build}" != "${expected_build}" ]]; then
    echo "error: /readyz reports build '${reported_build}', expected '${expected_build}'" >&2
    exit 1
fi
if [[ "$(json_field "${ready}" python_host_ready)" != "True" ]]; then
    echo "error: the packaged Python host is not importable" >&2
    exit 1
fi

for asset in index.js bootstrap.js fallback.js; do
    bytes="$(curl --silent --show-error --fail --max-time 10 "${base}/frontend/${asset}" | wc -c | tr -d ' ')"
    if (( bytes < 100 )); then
        echo "error: packaged frontend/${asset} is empty (${bytes} bytes)" >&2
        exit 1
    fi
done

deadline=$((SECONDS + 60))
response=""
while (( SECONDS < deadline )); do
    response="$(curl --silent --show-error --max-time 15 \
        -H "X-Decky-Auth: ${token}" -H 'Content-Type: application/json' \
        -X POST "${base}/methods/call_plugin_method" \
        -d '{"plugin_name":"CI Echo","method_name":"echo","args":["hello"]}' || true)"
    if [[ -n "${response}" ]]; then
        break
    fi
    sleep 1
done
[[ -n "${response}" ]] || { echo "error: the plugin RPC never answered" >&2; exit 1; }

success="$(json_field "${response}" success)"
if [[ "${expect}" == ok ]]; then
    [[ "${success}" == "True" ]] || {
        echo "error: healthy fixture RPC failed: ${response}" >&2
        exit 1
    }
    value="$(json_field "${response}" result.value)"
    [[ "${value}" == "hello" ]] || {
        echo "error: plugin returned the wrong value: ${response}" >&2
        exit 1
    }
    echo "runtime smoke passed: packaged daemon served the frontend and called the Python worker"
else
    [[ "${success}" == "False" ]] || {
        echo "error: the failing fixture unexpectedly succeeded: ${response}" >&2
        exit 1
    }
    echo "runtime smoke rejected the failing fixture as expected"
fi
