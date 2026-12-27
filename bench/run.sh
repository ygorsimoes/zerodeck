#!/usr/bin/env bash
# Thin bootstrap for the ZeroDeck benchmark binary (zerodeck-bench).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bin="${ZERODECK_BENCH_BIN:-${root}/.blood/bin/zerodeck-bench}"

# Preserve the caller's cwd so relative --output stays relative to it; internal resources use root.
export ZERODECK_BENCH_ROOT="${ZERODECK_BENCH_ROOT:-${root}}"

# Default transport to the repo copy unless caller explicitly overrides.
if [[ -z "${ZERODECK_BENCH_TRANSPORT:-}" ]]; then
  export ZERODECK_BENCH_TRANSPORT="${root}/bench/transport.py"
fi

if [[ ! -x "${bin}" ]]; then
    echo "zerodeck-bench binary not found at ${bin}; build it with: blood build --release bench.main -o .blood/bin/zerodeck-bench (or run: just bench)" >&2
    exit 1
fi

exec "${bin}" "$@"
