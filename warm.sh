#!/usr/bin/env bash
# Pre-compile host D3D12/Vulkan PSOs into host-pipelines.bin and vkd3d-proton.cache
# (`victory.exe warm --used`).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
# shellcheck source=./env.sh
source "$SCRIPT_DIR/env.sh"

DRY_RUN=0
USE_USED=1
_cores="$(nproc 2>/dev/null || echo 4)"
_default_jobs=$(( _cores * 2 / 3 ))
(( _default_jobs < 1 )) && _default_jobs=1
JOBS="${JOBS:-$_default_jobs}"
EXTRA_ARGS=()

while (( $# > 0 )); do
  case "$1" in
    --dry-run) DRY_RUN=1; shift ;;
    --diag) DIAG=1; shift ;;
    --all) USE_USED=0; shift ;;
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
Usage: ./warm.sh [--dry-run] [--diag] [--jobs N] [--all] [extra victory warm args...]

Pre-compiles host pipelines (PSOs) that earlier runs drew with (`--used`, default;
pass `--all` to warm every known pipeline). Default jobs = nproc*2/3 (safe on 6C/6T).
Tip: run once with `PIPELINE_BOOK=1 ./run.sh` so the pipeline book records every PSO.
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

CMD=("$WINE_BIN" "$VICTORY_EXE" warm)
(( USE_USED )) && CMD+=(--used)
CMD+=(--jobs "$JOBS" "${EXTRA_ARGS[@]}")

if (( DRY_RUN )); then
  victory_print_dry_run "$CACHE_DIR" "${CMD[@]}"
  exit 0
fi

mkdir -p "$CACHE_DIR" "$DATA_DIR"
cd "$CACHE_DIR"

trap 'victory_stop_wineserver; exit 130' INT TERM
"${CMD[@]}"
