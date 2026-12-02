#!/usr/bin/env bash
# Install or repair the isolated `Proton-VIctory-WriteWatch` Custom Proton
# (proton-writewatch-fast v3 ntdll.so + RB-tree wineserver + Release vkd3d-proton
# + Wine prefix) without modifying stock Steam `Proton - Experimental` or backups.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
LAUNCHER="$REPO_ROOT/victory-launcher"

DRY_RUN=0
PASS_ARGS=()

while (( $# > 0 )); do
  case "$1" in
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    --base-proton|--proton-mode|--ntdll-file)
      PASS_ARGS+=("$1" "${2:?missing value for $1}")
      shift 2
      ;;
    --base-proton=*|--proton-mode=*|--ntdll-file=*)
      PASS_ARGS+=("$1")
      shift
      ;;
    -h|--help)
      cat <<'EOF'
Usage: ./setup.sh [--dry-run] [--base-proton DIR] [--proton-mode auto|source|file] [--ntdll-file PATH]

Installs or repairs isolated `Proton-VIctory-WriteWatch` in Steam's
compatibilitytools.d (with proton-writewatch-fast v3 ntdll.so, RB-tree
wineserver, Release vkd3d-proton, and Wine prefix) via `./victory-launcher --install-proton`.
Stock `Proton - Experimental` and `*.bak` backups are never modified.
EOF
      exit 0
      ;;
    *)
      PASS_ARGS+=("$1")
      shift
      ;;
  esac
done

if [[ ! -x "$LAUNCHER" ]]; then
  echo "[error] victory-launcher not found or not executable at $LAUNCHER" >&2
  exit 1
fi

CMD=("$LAUNCHER" --install-proton "${PASS_ARGS[@]}")

if (( DRY_RUN )); then
  echo "# [setup] dry-run: would install/repair Proton-VIctory-WriteWatch (stock Proton untouched)"
  printf '  %q' "${CMD[@]}"
  printf '\n'
  exit 0
fi

exec "${CMD[@]}"
