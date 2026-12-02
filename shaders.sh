#!/usr/bin/env bash
# Pre-translate all console shaders to DXIL ahead of time (`victory.exe shaders`).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
# shellcheck source=./env.sh
source "$SCRIPT_DIR/env.sh"

DRY_RUN=0
JOBS="${JOBS:-$(nproc 2>/dev/null || echo 4)}"
EXTRA_ARGS=()

while (( $# > 0 )); do
  case "$1" in
    --dry-run) DRY_RUN=1; shift ;;
    --diag) DIAG=1; shift ;;
    --jobs|-j)
      JOBS="${2:?missing value for $1}"
      shift 2
      ;;
    --jobs=*)
      JOBS="${1#--jobs=}"
      shift
      ;;
    -h|--help)
      cat <<'EOF'
Usage: ./shaders.sh [--dry-run] [--diag] [--jobs N] [extra victory shaders args...]

Pre-translates all console shaders into CACHE_DIR/shaders using victory.exe.
Overrides can be passed as environment variables or placed in ./env.local.sh.
EOF
      exit 0
      ;;
    *)
      EXTRA_ARGS+=("$1")
      shift
      ;;
  esac
done

(( DRY_RUN )) && export VICTORY_DRY_RUN=1
victory_load_env

if [[ ! -f "$VICTORY_EXE" ]]; then
  echo "[error] victory.exe not found at $VICTORY_EXE (build first with cargo xwin build --release -p victory)" >&2
  exit 1
fi
if [[ -z "${VICTORY_GAME_DIR:-}" && -z "${VICTORY_CONFIG:-}" ]]; then
  echo "[error] No game dump detected. Set GAME_EXE or GAME_DIR in ./env.local.sh (or VICTORY_CONFIG)." >&2
  exit 1
fi

CMD=("$WINE_BIN" "$VICTORY_EXE" shaders --jobs "$JOBS" "${EXTRA_ARGS[@]}")

if (( DRY_RUN )); then
  victory_print_dry_run "$CACHE_DIR" "${CMD[@]}"
  exit 0
fi

mkdir -p "$CACHE_DIR" "$DATA_DIR"
cd "$CACHE_DIR"

trap 'victory_stop_wineserver; exit 130' INT TERM
"${CMD[@]}"
