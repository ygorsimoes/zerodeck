# shellcheck shell=bash
# Terminal color, width, wrapping, progress timing and spinner helpers for scripts/dev.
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
TERM_TTY=0
TERM_WIDTH=0
SPINNER_PID=""
BUILD_CACHED_COUNT="${BUILD_CACHED_COUNT:-0}"
BUILD_BUILT_COUNT="${BUILD_BUILT_COUNT:-0}"
BUILD_TIME_MS="${BUILD_TIME_MS:-0}"
BUILD_TIME_TEXT="${BUILD_TIME_TEXT:-}"
FRONTEND_STATE="${FRONTEND_STATE:-skipped}"
FRONTEND_TIME_MS="${FRONTEND_TIME_MS:-0}"
FRONTEND_TIME_TEXT="${FRONTEND_TIME_TEXT:-}"
DOWNLOAD_TIME_MS="${DOWNLOAD_TIME_MS:-0}"
DOWNLOAD_TIME_TEXT="${DOWNLOAD_TIME_TEXT:-}"
IMAGE_TIME_MS="${IMAGE_TIME_MS:-0}"
IMAGE_TIME_TEXT="${IMAGE_TIME_TEXT:-}"

# Detect stdout width for TTY output only; pipes and CI see the unwrapped legacy output.
dev_terminal_init_width() {
  TERM_TTY=0
  TERM_WIDTH=0
  [[ -t 1 ]] || return 0
  TERM_TTY=1
  local cols=""
  if [[ -n "${COLUMNS:-}" && "${COLUMNS}" =~ ^[0-9]+$ ]] && (( COLUMNS > 0 )); then
    cols="${COLUMNS}"
  fi
  if [[ -z "${cols}" ]] && command -v stty >/dev/null 2>&1; then
    cols="$(stty size < /dev/tty 2>/dev/null | awk 'NR==1 {print $2}' || true)"
    if [[ -z "${cols}" ]]; then
      cols="$(stty size 2>/dev/null | awk 'NR==1 {print $2}' || true)"
    fi
  fi
  if [[ ( -z "${cols}" || ! "${cols}" =~ ^[0-9]+$ || "${cols}" -le 0 ) ]] \
    && command -v tput >/dev/null 2>&1; then
    cols="$(tput cols 2>/dev/null || true)"
  fi
  if [[ ! "${cols}" =~ ^[0-9]+$ ]] || (( cols <= 0 )); then
    cols=80
  fi
  TERM_WIDTH="${cols}"
}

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
  dev_terminal_init_width
}

# Visible cell count ignoring ANSI SGR sequences (used to wrap colored prefixes).
dev_visible_len() {
  local text="$1" stripped
  stripped="$(printf '%s' "${text}" | sed -E $'s/\x1b\\[[0-9;]*[A-Za-z]//g')"
  printf '%s' "${#stripped}"
}

dev_rstrip() {
  local s="$1"
  while [[ "${s}" == *" " ]]; do
    s="${s% }"
  done
  printf '%s' "${s}"
}

dev_tokenize_text() {
  local text="$1" len=${#1} i=0 ch cur=""
  local in_code=0 in_sq=0 in_dq=0
  local ch_backtick='`' ch_squote="'" ch_dquote='"'
  DEV_TOKENS=()
  while (( i < len )); do
    ch="${text:i:1}"
    if [[ "${ch}" == " " || "${ch}" == $'\t' ]]; then
      if (( in_code || in_sq || in_dq )); then
        cur+="${ch}"
      elif [[ -n "${cur}" ]]; then
        DEV_TOKENS+=("${cur}")
        cur=""
      fi
    else
      if [[ "${ch}" == "${ch_backtick}" ]]; then
        if (( ! in_sq && ! in_dq )); then in_code=$(( 1 - in_code )); fi
        cur+="${ch}"
      elif [[ "${ch}" == "${ch_squote}" ]]; then
        if (( ! in_code && ! in_dq )); then in_sq=$(( 1 - in_sq )); fi
        cur+="${ch}"
      elif [[ "${ch}" == "${ch_dquote}" ]]; then
        if (( ! in_code && ! in_sq )); then in_dq=$(( 1 - in_dq )); fi
        cur+="${ch}"
      else
        cur+="${ch}"
      fi
    fi
    i=$(( i + 1 ))
  done
  if [[ -n "${cur}" ]]; then
    DEV_TOKENS+=("${cur}")
  fi
}

dev_token_is_env_assignment() {
  local tok="$1" i=0 len=${#1} ch
  (( len >= 2 )) || return 1
  ch="${tok:0:1}"
  case "${ch}" in
    [A-Za-z_]) ;;
    *) return 1 ;;
  esac
  while (( i < len )); do
    ch="${tok:i:1}"
    if [[ "${ch}" == "=" ]]; then
      (( i > 0 && i + 1 < len )) || return 1
      local value_ch="${tok:i+1:1}"
      if [[ "${value_ch}" == "]" || "${value_ch}" == "[" ]]; then
        return 1
      fi
      return 0
    fi
    case "${ch}" in
      [A-Za-z0-9_]*) ;;
      *) return 1 ;;
    esac
    i=$(( i + 1 ))
  done
  return 1
}

dev_token_is_prose_stop() {
  local tok="$1" core last
  [[ "${tok}" == "("* ]] && return 0
  core="${tok}"
  while [[ -n "${core}" ]]; do
    last="${core: -1}"
    case "${last}" in
      ','|'.'|';'|':'|')'|']') core="${core%?}" ;;
      *) break ;;
    esac
  done
  while [[ "${core}" == "("* ]]; do core="${core#(}"; done
  core="${core,,}"
  case "${core}" in
    and|or|to|in|for|from|with|when|then|so|before|after|while|is|are|as|but|it|that|this|will|can|needs|the|a|an|of|if|at|by|on|into|via|not|use|using)
      return 0
      ;;
  esac
  return 1
}

dev_token_starts_command() {
  local tok="$1" next="${2:-}" has_next="${3:-0}" core
  [[ "${tok}" == *: ]] && return 1
  case "${tok}" in
    './'*|'../'*) return 0 ;;
  esac
  if dev_token_is_env_assignment "${tok}"; then
    return 0
  fi
  core="${tok}"
  case "${core}" in
    zerodeck|zerodeckctl|zerodeckd|zerodeck-policy|zerodeck-release|zerodeck-install|zerodeck-recover|zerodeck-signer)
      return 0
      ;;
    git)
      [[ "${has_next}" -eq 1 ]] || return 1
      case "${next}" in
        config|status|clone|rev-parse|log|diff|checkout|switch|commit|init|fetch) return 0 ;;
      esac
      return 1
      ;;
    chown|chmod|source|docker|pnpm|curl|wget|bash|sh|env|python3|make|systemctl|just)
      [[ "${has_next}" -eq 1 ]] || return 1
      case "${next}" in
        -*) return 0 ;;
        /*|./*|../*|'~/'*|'$'*|'"'*|"'"*) return 0 ;;
      esac
      case "${core}:${next}" in
        docker:build|docker:run|docker:image|docker:compose|docker:info|pnpm:install|pnpm:build|pnpm:exec|just:check|just:test|just:dev|just:fmt|just:setup)
          return 0
          ;;
      esac
      return 1
      ;;
  esac
  return 1
}

dev_merge_command_units() {
  DEV_UNITS=()
  local i=0 n=${#DEV_TOKENS[@]} tok next has_next unit arg
  while (( i < n )); do
    tok="${DEV_TOKENS[$i]}"
    has_next=0
    next=""
    if (( i + 1 < n )); then
      has_next=1
      next="${DEV_TOKENS[$(( i + 1 ))]}"
    fi
    if dev_token_starts_command "${tok}" "${next}" "${has_next}"; then
      unit="${tok}"
      i=$(( i + 1 ))
      while (( i < n )); do
        arg="${DEV_TOKENS[$i]}"
        if dev_token_is_prose_stop "${arg}"; then
          break
        fi
        unit+=" ${arg}"
        i=$(( i + 1 ))
      done
      DEV_UNITS+=("${unit}")
    else
      DEV_UNITS+=("${tok}")
      i=$(( i + 1 ))
    fi
  done
}

# Wrap one logical line at word boundaries. Copyable command/URL/path units stay intact; a unit
# that does not fit on the current line moves to its own line instead of being split or truncated.
dev_wrap_lines() {
  local text="$1" first_prefix="${2:-}" cont_prefix="${3:-}" width="${4:-${TERM_WIDTH:-0}}"
  DEV_WRAPPED_LINES=()
  if [[ -z "${width}" || ! "${width}" =~ ^[0-9]+$ || "${width}" -le 0 ]]; then
    DEV_WRAPPED_LINES=("${first_prefix}${text}")
    return 0
  fi
  dev_tokenize_text "${text}"
  dev_merge_command_units
  if [[ ${#DEV_UNITS[@]} -eq 0 ]]; then
    DEV_WRAPPED_LINES=("${first_prefix}")
    return 0
  fi
  local line="${first_prefix}" line_len has_unit=0 unit ulen cand prefix_w
  line_len="$(dev_visible_len "${line}")"
  for unit in "${DEV_UNITS[@]}"; do
    ulen="$(dev_visible_len "${unit}")"
    if (( has_unit == 0 )); then
      if (( line_len + ulen <= width )); then
        line+="${unit}"
        line_len=$(( line_len + ulen ))
        has_unit=1
      else
        if (( line_len > 0 )); then
          DEV_WRAPPED_LINES+=("$(dev_rstrip "${line}")")
          line=""
          line_len=0
        fi
        prefix_w="$(dev_visible_len "${cont_prefix}")"
        if (( prefix_w + ulen > width && ulen <= width )); then
          line="${unit}"
          line_len="${ulen}"
        else
          line="${cont_prefix}${unit}"
          line_len=$(( prefix_w + ulen ))
        fi
        has_unit=1
      fi
    else
      cand=$(( line_len + 1 + ulen ))
      if (( cand <= width )); then
        line+=" ${unit}"
        line_len="${cand}"
      else
        DEV_WRAPPED_LINES+=("${line}")
        prefix_w="$(dev_visible_len "${cont_prefix}")"
        if (( prefix_w + ulen > width && ulen <= width )); then
          line="${unit}"
          line_len="${ulen}"
        else
          line="${cont_prefix}${unit}"
          line_len=$(( prefix_w + ulen ))
        fi
        has_unit=1
      fi
    fi
  done
  if (( has_unit == 1 )); then
    DEV_WRAPPED_LINES+=("${line}")
  else
    DEV_WRAPPED_LINES+=("$(dev_rstrip "${first_prefix}")")
  fi
}

dev_print_wrapped() {
  dev_wrap_lines "$@"
  local line
  for line in "${DEV_WRAPPED_LINES[@]}"; do
    printf '%s\n' "${line}"
  done
}

msg() {
  printf '%s\n' "$*"
}

dim() {
  printf '%s%s%s' "${C_DIM:-}" "$1" "${C_RESET:-}"
}

ui_heading() {
  if [[ "${TERM_WIDTH:-0}" -gt 0 ]]; then
    dev_wrap_lines "$1" "" "  " "${TERM_WIDTH}"
    local line
    for line in "${DEV_WRAPPED_LINES[@]}"; do
      printf '%s%s%s\n' "${C_BRAND:-}" "${line}" "${C_RESET:-}"
    done
  else
    printf '%s%s%s\n' "${C_BRAND:-}" "$1" "${C_RESET:-}"
  fi
}

ui_stage() {
  if [[ "${TERM_WIDTH:-0}" -gt 0 ]]; then
    dev_wrap_lines "==> $1" "" "    " "${TERM_WIDTH}"
    local line
    for line in "${DEV_WRAPPED_LINES[@]}"; do
      printf '%s%s%s\n' "${C_BRAND:-}" "${line}" "${C_RESET:-}"
    done
  else
    printf '%s==> %s%s\n' "${C_BRAND:-}" "$1" "${C_RESET:-}"
  fi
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
  if [[ "${TERM_WIDTH:-0}" -gt 0 ]]; then
    local row_prefix
    row_prefix="$(printf '%s%-6s%s %s: ' "${color}" "${token}" "${C_RESET:-}" "${key}")"
    dev_print_wrapped "${value}" "${row_prefix}" "       " "${TERM_WIDTH}"
    if [[ -n "${fix_text}" ]]; then
      dev_print_wrapped "${fix_text}" "       ${fix_color}fix:${C_RESET:-} " "            " "${TERM_WIDTH}"
    fi
  else
    printf '%s%-6s%s %s: %s\n' "${color}" "${token}" "${C_RESET:-}" "${key}" "${value}"
    if [[ -n "${fix_text}" ]]; then
      printf '       %sfix:%s %s\n' "${fix_color}" "${C_RESET:-}" "${fix_text}"
    fi
  fi
}

fix() {
  if [[ "${TERM_WIDTH:-0}" -gt 0 ]]; then
    dev_print_wrapped "$1" "       ${C_WARN:-}fix:${C_RESET:-} " "            " "${TERM_WIDTH}"
  else
    printf '       %sfix:%s %s\n' "${C_WARN:-}" "${C_RESET:-}" "$1"
  fi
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

# --- Progress timing, reuse markers, compact summary and spinner -----------------------------

dev_now_ms() {
  local t="" sec="" frac="" ms=""
  if [[ -n "${EPOCHREALTIME:-}" ]]; then
    t="${EPOCHREALTIME}"
    sec="${t%[.,]*}"
    frac="${t#*[.,]}"
    frac="${frac}000"
    printf '%s' "$(( 10#${sec} * 1000 + 10#${frac:0:3} ))"
    return 0
  fi
  ms="$(date +%s%3N 2>/dev/null || true)"
  if [[ "${ms}" =~ ^[0-9]+$ ]]; then
    printf '%s' "${ms}"
    return 0
  fi
  printf '%s000' "${SECONDS:-0}"
}

dev_format_duration() {
  local ms="${1:-0}"
  [[ "${ms}" =~ ^[0-9]+$ ]] || ms=0
  if (( ms < 60000 )); then
    local tenths=$(( (ms + 50) / 100 ))
    printf '%d.%ds' "$(( tenths / 10 ))" "$(( tenths % 10 ))"
  else
    local secs=$(( (ms + 50) / 1000 ))
    printf '%dm %ds' "$(( secs / 60 ))" "$(( secs % 60 ))"
  fi
}

dev_stage_finish() {
  local label="$1" start_ms="$2" out_var="$3" now ms text
  now="$(dev_now_ms)"
  ms=$(( now - start_ms ))
  (( ms < 0 )) && ms=0
  text="$(dev_format_duration "${ms}")"
  printf -v "${out_var}_MS" '%s' "${ms}"
  printf -v "${out_var}_TEXT" '%s' "${text}"
  if [[ "${TERM_TTY:-0}" -eq 1 ]]; then
    ui_stage "${label}: ${text}"
  fi
}

dev_record_download_time() {
  local start_ms="$1" label="$2" now ms elapsed
  now="$(dev_now_ms)"
  ms=$(( now - start_ms ))
  (( ms < 0 )) && ms=0
  elapsed="$(dev_format_duration "${ms}")"
  DOWNLOAD_TIME_MS=$(( ${DOWNLOAD_TIME_MS:-0} + ms ))
  DOWNLOAD_TIME_TEXT="$(dev_format_duration "${DOWNLOAD_TIME_MS}")"
  if [[ "${TERM_TTY:-0}" -eq 1 ]]; then
    ui_stage "${label}: ${elapsed}"
  fi
}

dev_record_image_time() {
  local start_ms="$1" label="$2" now ms elapsed
  now="$(dev_now_ms)"
  ms=$(( now - start_ms ))
  (( ms < 0 )) && ms=0
  elapsed="$(dev_format_duration "${ms}")"
  IMAGE_TIME_MS=$(( ${IMAGE_TIME_MS:-0} + ms ))
  IMAGE_TIME_TEXT="$(dev_format_duration "${IMAGE_TIME_MS}")"
  if [[ "${TERM_TTY:-0}" -eq 1 ]]; then
    ui_stage "${label}: ${elapsed}"
  fi
}

dev_build_summary_line() {
  local dot="${DOT:-$'\xc2\xb7'}"
  local line="summary: ${BUILD_CACHED_COUNT:-0} cached, ${BUILD_BUILT_COUNT:-0} built ${dot} build ${BUILD_TIME_TEXT:-0.0s} ${dot} frontend ${FRONTEND_STATE:-skipped}"
  if [[ "${FRONTEND_STATE:-}" == "built" && -n "${FRONTEND_TIME_TEXT:-}" ]]; then
    line+=" (${FRONTEND_TIME_TEXT})"
  fi
  if [[ -n "${DOWNLOAD_TIME_TEXT:-}" ]]; then
    line+=" ${dot} downloads ${DOWNLOAD_TIME_TEXT}"
  fi
  if [[ -n "${IMAGE_TIME_TEXT:-}" ]]; then
    line+=" ${dot} image ${IMAGE_TIME_TEXT}"
  fi
  printf '%s' "${line}"
}

dev_print_summary() {
  [[ "${TERM_TTY:-0}" -eq 1 ]] || return 0
  local line
  line="$(dev_build_summary_line)"
  dev_wrap_lines "${line}" "" "  " "${TERM_WIDTH}"
  for line in "${DEV_WRAPPED_LINES[@]}"; do
    printf '%s\n' "${line}"
  done
}

spinner_enabled() {
  [[ "${TERM_TTY:-0}" -eq 1 ]] || return 1
  [[ "${COLOR_ENABLED:-0}" -eq 1 ]] || return 1
  [[ -z "${NO_COLOR:-}" && -z "${CI:-}" && "${TERM:-}" != "dumb" ]] || return 1
  return 0
}

spinner_stop() {
  if [[ -n "${SPINNER_PID:-}" ]]; then
    kill "${SPINNER_PID}" 2>/dev/null || true
    wait "${SPINNER_PID}" 2>/dev/null || true
    SPINNER_PID=""
    if [[ "${TERM_TTY:-0}" -eq 1 ]]; then
      printf '\r\033[K'
    fi
  fi
}

spinner_start() {
  local label="$1"
  spinner_stop
  spinner_enabled || return 0
  (
    local frames=('|' '/' '-' '\\') i=0
    while :; do
      printf '\r%s%s%s %s' "${C_INFO:-}" "${frames[$i]}" "${C_RESET:-}" "${label}"
      i=$(( (i + 1) % 4 ))
      sleep 0.1
    done
  ) &
  SPINNER_PID=$!
}

run_with_spinner() {
  local label="$1"
  shift
  if ! spinner_enabled; then
    "$@"
    return $?
  fi
  spinner_start "${label}"
  local rc=0
  set +e
  "$@"
  rc=$?
  set -e
  spinner_stop
  return "${rc}"
}
