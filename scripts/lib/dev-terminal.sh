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

# Decide whether ANSI color is allowed. Explicit --color/--no-color wins; otherwise color is
# limited to interactive terminals when NO_COLOR, CI and TERM=dumb are all absent.
dev_terminal_init() {
  local enabled=1
  case "${COLOR_FLAG}" in
    never) enabled=0 ;;
    force) enabled=1 ;;
    auto)
      if [[ -n "${NO_COLOR+x}" ]] || [[ -n "${CI:-}" ]] || [[ "${TERM:-}" == "dumb" ]]; then
        enabled=0
      elif [[ ! -t 1 || ! -t 2 ]]; then
        enabled=0
      fi
      ;;
    *) enabled=0 ;;
  esac
  COLOR_ENABLED="${enabled}"
  if [[ "${enabled}" -eq 1 ]]; then
    C_RESET=$'\x1b[0m'
    C_BRAND=$'\x1b[38;2;255;90;31m'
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

step() {
  printf '%s==> %s%s\n' "${C_BRAND:-}" "$1" "${C_RESET:-}"
}

heading() {
  printf '%s%s%s\n' "${C_BRAND:-}" "$1" "${C_RESET:-}"
}

ok() {
  printf '%s[ok]%s   %s\n' "${C_OK:-}" "${C_RESET:-}" "$1"
}

warn() {
  printf '%s[warn]%s %s\n' "${C_WARN:-}" "${C_RESET:-}" "$1"
  if [[ $# -ge 2 ]]; then
    printf '       %sfix:%s %s\n' "${C_WARN:-}" "${C_RESET:-}" "$2"
  fi
}

fail() {
  printf '%s[fail]%s %s\n' "${C_FAIL:-}" "${C_RESET:-}" "$1"
  if [[ $# -ge 2 ]]; then
    printf '       %sfix:%s %s\n' "${C_FAIL:-}" "${C_RESET:-}" "$2"
  fi
}

info() {
  printf '%s[info]%s %s\n' "${C_INFO:-}" "${C_RESET:-}" "$1"
}

fix() {
  printf '       %sfix:%s %s\n' "${C_WARN:-}" "${C_RESET:-}" "$1"
}

summary() {
  printf 'doctor: %s ok %s %s warn %s %s fail\n' "$1" "${DOT}" "$2" "${DOT}" "$3"
}
