#!/usr/bin/env bash
# Launch an Xbox Series title under VIctory-Linux + Proton/Wine + vkd3d-proton.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
# shellcheck source=./env.sh
source "$SCRIPT_DIR/env.sh"

DRY_RUN=0
EXTRA_TITLE_ARGS=()

while (( $# > 0 )); do
  case "$1" in
    --dry-run) DRY_RUN=1; shift ;;
    --diag) DIAG=1; shift ;;
    --console)
      CONSOLE="${2:?missing value for --console}"
      shift 2
      ;;
    --console=*)
      CONSOLE="${1#--console=}"
      shift
      ;;
    --output)
      OUTPUT="${2:?missing value for --output}"
      shift 2
      ;;
    --output=*)
      OUTPUT="${1#--output=}"
      shift
      ;;
    -h|--help)
      cat <<'EOF'
Usage: ./run.sh [--dry-run] [--diag] [--console series-s|series-x] [--output WxH] [-- extra title args...]

Environment overrides (or place in ./env.local.sh):
  CONSOLE=series-s|series-x  Console profile (auto: series-s on <=16 GiB RAM or <=9 GiB VRAM, else series-x)
  OUTPUT=1280x720            Override VICTORY_OUTPUT resolution
  UM=auto|1|0                Unified Memory mode (default: auto)
  DIAG=1                     Use diag build instead of release
  PIPELINE_BOOK=1            Export VICTORY_PIPELINE_BOOK=1 (record PSOs for ./warm.sh)
  GAMEMODE=1|0               Wrap with gamemoderun when available (default: 1)
  GAMESCOPE=1                Wrap with gamescope FSR/NIS upscaling (GAMESCOPE_OUT_W/H, GAMESCOPE_FILTER)
  MANGOHUD=1                 Enable MangoHud overlay
  MESA_ICD=/path/to/icd.json Override local Mesa RADV ICD (0 disables VK_DRIVER_FILES)
EOF
      exit 0
      ;;
    --)
      shift
      EXTRA_TITLE_ARGS+=("$@")
      break
      ;;
    *)
      EXTRA_TITLE_ARGS+=("$1")
      shift
      ;;
  esac
done

(( DRY_RUN )) && export VICTORY_DRY_RUN=1
victory_load_env

CONSOLE="$(victory_detect_console)"
if [[ -n "${OUTPUT:-}" ]]; then
  export VICTORY_OUTPUT="$OUTPUT"
fi
if [[ "${PIPELINE_BOOK:-0}" == "1" ]]; then
  export VICTORY_PIPELINE_BOOK=1
fi

if [[ ! -f "$VICTORY_EXE" ]]; then
  echo "[error] victory.exe not found at $VICTORY_EXE (build first with cargo xwin build --release -p victory)" >&2
  exit 1
fi
if [[ -z "${GAME_EXE:-}" || ! -f "$GAME_EXE" ]]; then
  echo "[error] game_scarlett_master.exe not found. Set GAME_EXE=/path/to/game_scarlett_master.exe in ./env.local.sh." >&2
  exit 1
fi

CMD=()
if [[ "${GAMEMODE:-1}" == "1" ]] && command -v gamemoderun >/dev/null 2>&1; then
  CMD+=(gamemoderun)
fi

if [[ "${GAMESCOPE:-0}" == "1" ]] && command -v gamescope >/dev/null 2>&1; then
  _res="${VICTORY_OUTPUT:-1280x720}"
  _in_w="${_res%x*}"
  _in_h="${_res#*x}"
  [[ "$_in_w" =~ ^[0-9]+$ ]] || _in_w=1280
  [[ "$_in_h" =~ ^[0-9]+$ ]] || _in_h=720
  _filter="${GAMESCOPE_FILTER:-fsr}"
  CMD+=(
    gamescope
    -w "$_in_w" -h "$_in_h"
    -W "${GAMESCOPE_OUT_W:-1920}" -H "${GAMESCOPE_OUT_H:-1080}"
    -F "$_filter"
    -f
  )
  if [[ "$_filter" == "fsr" || "$_filter" == "nis" ]]; then
    CMD+=(--sharpness "${GAMESCOPE_SHARPNESS:-5}")
  fi
  if [[ "${MANGOHUD:-0}" == "1" ]] && command -v mangohud >/dev/null 2>&1; then
    CMD+=(--mangoapp)
  fi
  CMD+=(--)
elif [[ "${MANGOHUD:-0}" == "1" ]] && command -v mangohud >/dev/null 2>&1; then
  CMD+=(mangohud)
fi

CMD+=(
  "$WINE_BIN"
  "$VICTORY_EXE"
  run
  --execute
  --console "$CONSOLE"
  "$(victory_to_wine_path "$GAME_EXE")"
)
if (( ${#EXTRA_TITLE_ARGS[@]} > 0 )); then
  CMD+=(-- "${EXTRA_TITLE_ARGS[@]}")
fi

if (( DRY_RUN )); then
  victory_print_dry_run "$CACHE_DIR" "${CMD[@]}"
  exit 0
fi

mkdir -p "$CACHE_DIR" "$DATA_DIR"
cd "$CACHE_DIR"

trap 'victory_stop_wineserver; exit 130' INT TERM
"${CMD[@]}"
