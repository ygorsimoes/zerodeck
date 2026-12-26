#!/usr/bin/env bash
# Enforce the ELF symbol-version ABI floor for release binaries against the packaged runtime.
#
# Defaults match `debian:bookworm-slim` (the `runtime` stage in `Dockerfile`):
#   - libc6 2.36 (numeric GLIBC_* <= 2.36; GLIBC_ABI_DT_RELR requires glibc >= 2.36)
#   - libssl3 3.0.22 (libcrypto.so.3 exports up to OPENSSL_3.0.9, libssl.so.3 up to OPENSSL_3.0.0)
#   - libstdc++ is not installed in `runtime` (any GLIBCXX_* requirement fails unless overridden)
#
# Usage:
#   tools/check-symbol-floor.sh [options] <binary>...
#   tools/check-symbol-floor.sh [options] --stdin <label>
#
# Options:
#   --stdin <label>        Read `readelf -V` output from stdin instead of running `readelf -V`
#   --max-glibc <ver>      Maximum allowed GLIBC_* version (default: $ZERODECK_MAX_GLIBC or 2.36)
#   --max-openssl <ver>    Maximum allowed OPENSSL_* version (default: $ZERODECK_MAX_OPENSSL or 3.0.9)
#   --max-glibcxx <ver>    Maximum allowed GLIBCXX_* version, or `none` (default: $ZERODECK_MAX_GLIBCXX or none)

set -euo pipefail

max_glibc="${ZERODECK_MAX_GLIBC:-2.36}"
max_openssl="${ZERODECK_MAX_OPENSSL:-3.0.9}"
max_glibcxx="${ZERODECK_MAX_GLIBCXX:-none}"
stdin_label=""
use_stdin=0
targets=()

usage() {
    echo "usage: $0 [--stdin <label>] [--max-glibc X.Y] [--max-openssl X.Y.Z] [--max-glibcxx X.Y.Z|none] <binary>..." >&2
    exit 2
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --stdin)
            [[ $# -ge 2 ]] || usage
            use_stdin=1
            stdin_label="$2"
            shift 2
            ;;
        --max-glibc)
            [[ $# -ge 2 ]] || usage
            max_glibc="$2"
            shift 2
            ;;
        --max-openssl)
            [[ $# -ge 2 ]] || usage
            max_openssl="$2"
            shift 2
            ;;
        --max-glibcxx)
            [[ $# -ge 2 ]] || usage
            max_glibcxx="$2"
            shift 2
            ;;
        -h|--help)
            usage
            ;;
        --)
            shift
            targets+=("$@")
            break
            ;;
        -*)
            echo "check-symbol-floor: unknown option: $1" >&2
            usage
            ;;
        *)
            targets+=("$1")
            shift
            ;;
    esac
done

if [[ "${use_stdin}" -eq 1 ]]; then
    [[ "${#targets[@]}" -eq 0 ]] || usage
else
    [[ "${#targets[@]}" -gt 0 ]] || usage
    command -v readelf >/dev/null 2>&1 || {
        echo "check-symbol-floor: readelf not found (install binutils)" >&2
        exit 1
    }
fi

validate_ver() {
    local name="$1" val="$2" allow_none="${3:-0}"
    if [[ "${allow_none}" -eq 1 && "${val}" == "none" ]]; then
        return 0
    fi
    if ! printf '%s' "${val}" | grep -qE '^[0-9]+(\.[0-9]+)*$'; then
        echo "check-symbol-floor: invalid ${name}: '${val}'" >&2
        exit 2
    fi
}

validate_ver "max-glibc" "${max_glibc}" 0
validate_ver "max-openssl" "${max_openssl}" 0
validate_ver "max-glibcxx" "${max_glibcxx}" 1

check_stream() {
    local label="$1"
    awk \
        -v label="${label}" \
        -v max_glibc="${max_glibc}" \
        -v max_openssl="${max_openssl}" \
        -v max_glibcxx="${max_glibcxx}" '
        function ver_gt(a, b,    pa, pb, na, nb, n, i, va, vb) {
            na = split(a, pa, ".")
            nb = split(b, pb, ".")
            n = (na > nb) ? na : nb
            for (i = 1; i <= n; i++) {
                va = (i <= na) ? pa[i] + 0 : 0
                vb = (i <= nb) ? pb[i] + 0 : 0
                if (va > vb) return 1
                if (va < vb) return 0
            }
            return 0
        }
        function record_ver(family, ver, max_ver) {
            if (family == "GLIBC") {
                if (hi_glibc == "" || ver_gt(ver, hi_glibc)) hi_glibc = ver
                if (ver_gt(ver, max_ver)) {
                    printf "check-symbol-floor: %s requires GLIBC_%s (exceeds floor %s)\n", label, ver, max_ver > "/dev/stderr"
                    failed = 1
                }
            } else if (family == "OPENSSL") {
                if (hi_openssl == "" || ver_gt(ver, hi_openssl)) hi_openssl = ver
                if (ver_gt(ver, max_ver)) {
                    printf "check-symbol-floor: %s requires OPENSSL_%s (exceeds floor %s)\n", label, ver, max_ver > "/dev/stderr"
                    failed = 1
                }
            } else if (family == "GLIBCXX") {
                if (hi_glibcxx == "" || ver_gt(ver, hi_glibcxx)) hi_glibcxx = ver
                if (max_ver == "none") {
                    printf "check-symbol-floor: %s requires GLIBCXX_%s (disallowed: libstdc++ is not in runtime)\n", label, ver > "/dev/stderr"
                    failed = 1
                } else if (ver_gt(ver, max_ver)) {
                    printf "check-symbol-floor: %s requires GLIBCXX_%s (exceeds floor %s)\n", label, ver, max_ver > "/dev/stderr"
                    failed = 1
                }
            }
        }
        BEGIN {
            in_ver_r = 0
            saw_ver_r = 0
            failed = 0
            hi_glibc = ""
            hi_openssl = ""
            hi_glibcxx = ""
            saw_dt_relr = 0
        }
        /^Version needs section '\''\.gnu\.version_r'\''/ {
            in_ver_r = 1
            saw_ver_r = 1
            next
        }
        in_ver_r && /^[^[:space:]]/ {
            in_ver_r = 0
        }
        in_ver_r {
            for (i = 1; i < NF; i++) {
                if ($i == "Name:") {
                    sym = $(i + 1)
                    if (sym ~ /^GLIBC_[0-9]+(\.[0-9]+)*$/) {
                        record_ver("GLIBC", substr(sym, 7), max_glibc)
                    } else if (sym ~ /^OPENSSL_[0-9]+(\.[0-9]+)*$/) {
                        record_ver("OPENSSL", substr(sym, 9), max_openssl)
                    } else if (sym ~ /^GLIBCXX_[0-9]+(\.[0-9]+)*$/) {
                        record_ver("GLIBCXX", substr(sym, 9), max_glibcxx)
                    } else if (sym == "GLIBC_ABI_DT_RELR") {
                        saw_dt_relr = 1
                        if (ver_gt("2.36", max_glibc)) {
                            printf "check-symbol-floor: %s requires GLIBC_ABI_DT_RELR (needs glibc >= 2.36, floor is %s)\n", label, max_glibc > "/dev/stderr"
                            failed = 1
                        }
                    } else if (sym ~ /^GLIBC_ABI_/) {
                        printf "check-symbol-floor: %s requires unrecognized glibc ABI tag %s\n", label, sym > "/dev/stderr"
                        failed = 1
                    }
                    break
                }
            }
        }
        END {
            if (!saw_ver_r) {
                printf "check-symbol-floor: %s: missing .gnu.version_r section in readelf -V output\n", label > "/dev/stderr"
                exit 1
            }
            if (hi_glibc == "") {
                printf "check-symbol-floor: %s: no GLIBC_* version entries found in .gnu.version_r\n", label > "/dev/stderr"
                exit 1
            }
            if (failed) {
                exit 1
            }
            summary = sprintf("GLIBC_%s", hi_glibc)
            if (saw_dt_relr) summary = summary " (+DT_RELR>=2.36)"
            if (hi_openssl != "") summary = summary sprintf(" OPENSSL_%s", hi_openssl)
            if (hi_glibcxx != "") summary = summary sprintf(" GLIBCXX_%s", hi_glibcxx)
            printf "check-symbol-floor: ok %s (%s)\n", label, summary
        }
    '
}

overall=0
if [[ "${use_stdin}" -eq 1 ]]; then
    check_stream "${stdin_label}" || overall=1
else
    for bin in "${targets[@]}"; do
        if [[ ! -f "${bin}" ]]; then
            echo "check-symbol-floor: missing binary: ${bin}" >&2
            overall=1
            continue
        fi
        # LC_ALL=C keeps section headers stable across locales.
        if ! LC_ALL=C readelf -V "${bin}" | check_stream "${bin}"; then
            overall=1
        fi
    done
fi

exit "${overall}"
