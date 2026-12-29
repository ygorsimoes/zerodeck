# shellcheck shell=bash
# Terminal color mode and status message helpers for scripts/dev.
set -euo pipefail

COLOR_FLAG="${COLOR_FLAG:-auto}"
COLOR_ENABLED=0
C_RESET=""
C_BRAND=""
C_OK=""
C_WARN=""
C_FAIL=""
C_INFO=""
C_DIM=""

# Enable color only for an interactive stdout when NO_COLOR, CI and TERM=dumb are absent.
# Explicit --no-color exports NO_COLOR=1; --color forces styling for diagnostics/tests.
dev_terminal_init() {
  local enabled=1
  case "${COLOR_FLAG}" in
    never) enabled=0 ;;
    force) enabled=1 ;;
    auto)
      if [[ -n "${NO_COLOR:-}" ]] || [[ -n "${CI:-}" ]] || [[ "${TERM:-}" == "dumb" ]] || [[ ! -t 1 ]]; then
        enabled=0
      fi
      ;;
    *) enabled=0 ;;
  esac
  COLOR_ENABLED="${enabled}"
  if [[ "${enabled}" -eq 1 ]]; then
    C_RESET=$'\x1b[0m'
    case "${COLORTERM:-}" in
      truecolor|24bit) C_BRAND=$'\x1b[1;38;2;255;90;31m' ;;
      *) C_BRAND=$'\x1b[1;36m' ;;
    esac
    C_OK=$'\x1b[32m'
    C_WARN=$'\x1b[33m'
    C_FAIL=$'\x1b[31m'
    C_INFO=$'\x1b[36m'
    C_DIM=$'\x1b[2m'
  else
    C_RESET=""
    C_BRAND=""
    C_OK=""
    C_WARN=""
    C_FAIL=""
    C_INFO=""
    C_DIM=""
  fi
}

msg() {
  printf '%s\n' "$*"
}

dim() {
  printf '%s%s%s' "${C_DIM:-}" "$1" "${C_RESET:-}"
}

ui_heading() {
  printf '%s%s%s\n' "${C_BRAND:-}" "$1" "${C_RESET:-}"
}

ui_stage() {
  printf '%s==> %s%s\n' "${C_BRAND:-}" "$1" "${C_RESET:-}"
}

ui_row() {
  local level="$1" key="$2" value="$3" fix_text="${4:-}"
  local color="" token="" fix_color=""
  case "${level}" in
    ok) color="${C_OK:-}"; token="[ok]"; fix_color="${C_WARN:-}" ;;
    warn) color="${C_WARN:-}"; token="[warn]"; fix_color="${C_WARN:-}" ;;
    fail) color="${C_FAIL:-}"; token="[fail]"; fix_color="${C_FAIL:-}" ;;
    info) color="${C_INFO:-}"; token="[info]"; fix_color="${C_INFO:-}" ;;
    *) color=""; token="${level}"; fix_color="${C_DIM:-}" ;;
  esac
  printf '%s%-6s%s %s: %s\n' "${color}" "${token}" "${C_RESET:-}" "${key}" "${value}"
  if [[ -n "${fix_text}" ]]; then
    printf '       %sfix:%s %s\n' "${fix_color}" "${C_RESET:-}" "${fix_text}"
  fi
}

fix() {
  printf '       %sfix:%s %s\n' "${C_WARN:-}" "${C_RESET:-}" "$1"
}

step() {
  ui_stage "$1"
}

heading() {
  ui_heading "$1"
}

summary() {
  printf 'doctor: %s ok %s %s warn %s %s fail\n' "$1" "${DOT}" "$2" "${DOT}" "$3"
}
