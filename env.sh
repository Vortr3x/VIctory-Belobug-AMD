#!/usr/bin/env bash
# Shared Linux/Proton environment loader for VIctory-Linux helper scripts
# (`shaders.sh`, `warm.sh`, `run.sh`). Source this file rather than executing it.
#
# Optional per-machine overrides can live in `./env.local.sh` (gitignored).
# Never forces `RADV_PERFTEST=nosam` (full ReBAR stays enabled).

VICTORY_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# Preserve explicit caller overrides before sourcing optional env.local.sh
_caller_diag="${DIAG-}"
_caller_um="${UM-}"
_caller_console="${CONSOLE-}"
_caller_output="${OUTPUT-}"
_caller_gamescope="${GAMESCOPE-}"
_caller_mangohud="${MANGOHUD-}"
_caller_gamemode="${GAMEMODE-}"
_caller_pipeline_book="${PIPELINE_BOOK-}"
_caller_mesa_icd="${MESA_ICD-}"
_caller_auto_install_proton="${AUTO_INSTALL_PROTON-}"
_caller_proton_custom_dir="${PROTON_CUSTOM_DIR-}"

if [[ -f "$VICTORY_ROOT/env.local.sh" ]]; then
  # shellcheck source=/dev/null
  source "$VICTORY_ROOT/env.local.sh"
fi

[[ -n "$_caller_diag" ]] && DIAG="$_caller_diag"
[[ -n "$_caller_um" ]] && UM="$_caller_um"
[[ -n "$_caller_console" ]] && CONSOLE="$_caller_console"
[[ -n "$_caller_output" ]] && OUTPUT="$_caller_output"
[[ -n "$_caller_gamescope" ]] && GAMESCOPE="$_caller_gamescope"
[[ -n "$_caller_mangohud" ]] && MANGOHUD="$_caller_mangohud"
[[ -n "$_caller_gamemode" ]] && GAMEMODE="$_caller_gamemode"
[[ -n "$_caller_pipeline_book" ]] && PIPELINE_BOOK="$_caller_pipeline_book"
[[ -n "$_caller_mesa_icd" ]] && MESA_ICD="$_caller_mesa_icd"
[[ -n "$_caller_auto_install_proton" ]] && AUTO_INSTALL_PROTON="$_caller_auto_install_proton"
[[ -n "$_caller_proton_custom_dir" ]] && PROTON_CUSTOM_DIR="$_caller_proton_custom_dir"
unset _caller_diag _caller_um _caller_console _caller_output \
      _caller_gamescope _caller_mangohud _caller_gamemode _caller_pipeline_book \
      _caller_mesa_icd _caller_auto_install_proton _caller_proton_custom_dir

victory_to_wine_path() {
  local raw="${1:-}"
  if [[ -z "$raw" ]]; then
    return 0
  fi
  if [[ "$raw" =~ ^[A-Za-z]: ]]; then
    printf '%s\n' "$raw"
    return 0
  fi
  local abs
  abs="$(readlink -m "$raw" 2>/dev/null || printf '%s' "$raw")"
  printf 'Z:%s\n' "${abs//\//\\}"
}

victory_ntdll_is_patched() {
  local ntdll="${1:-}/files/lib/wine/x86_64-unix/ntdll.so"
  [[ -f "$ntdll" ]] || return 1
  grep -a -q 'WINE_WW_VIEWS' "$ntdll" 2>/dev/null && return 0
  grep -a -q 'ww_rwlock' "$ntdll" 2>/dev/null && grep -a -q 'ww_ranges' "$ntdll" 2>/dev/null
}

victory_custom_proton_dir() {
  if [[ -n "${PROTON_CUSTOM_DIR:-}" ]]; then
    printf '%s\n' "$PROTON_CUSTOM_DIR"
    return 0
  fi
  local cand
  for cand in \
    "$HOME/.local/share/Steam/compatibilitytools.d/Proton-VIctory-WriteWatch" \
    "$HOME/.steam/steam/compatibilitytools.d/Proton-VIctory-WriteWatch"; do
    if [[ -d "$cand" ]]; then
      printf '%s\n' "$cand"
      return 0
    fi
  done
  printf '%s\n' "$HOME/.local/share/Steam/compatibilitytools.d/Proton-VIctory-WriteWatch"
}

victory_detect_proton() {
  local cand
  if [[ -n "${PROTON:-}" ]]; then
    PROTON_DIR="$PROTON"
  fi
  if [[ -n "${PROTON_DIR:-}" ]]; then
    if [[ ! -x "$PROTON_DIR/files/bin/wine" ]]; then
      echo "[error] PROTON_DIR has no files/bin/wine: $PROTON_DIR" >&2
      return 1
    fi
  else
    local custom_dir
    custom_dir="$(victory_custom_proton_dir)"
    if [[ -x "$custom_dir/files/bin/wine" ]] && victory_ntdll_is_patched "$custom_dir"; then
      PROTON_DIR="$custom_dir"
    elif [[ "${AUTO_INSTALL_PROTON:-1}" != "0" ]] && [[ -x "$VICTORY_ROOT/setup.sh" ]]; then
      if [[ "${VICTORY_DRY_RUN:-0}" == "1" ]]; then
        echo "# [setup] Proton-VIctory-WriteWatch missing or unpatched at $custom_dir — would auto-run: $VICTORY_ROOT/setup.sh (set AUTO_INSTALL_PROTON=0 to disable)"
      else
        echo "[setup] Proton-VIctory-WriteWatch missing or unpatched — installing via $VICTORY_ROOT/setup.sh ..." >&2
        if "$VICTORY_ROOT/setup.sh"; then
          custom_dir="$(victory_custom_proton_dir)"
          if [[ -x "$custom_dir/files/bin/wine" ]]; then
            PROTON_DIR="$custom_dir"
          fi
        else
          echo "[warn] setup.sh failed — falling back to available Steam Proton." >&2
        fi
      fi
    fi

    if [[ -z "${PROTON_DIR:-}" ]]; then
      local candidates=(
        "$custom_dir"
        "$HOME/.local/share/Steam/steamapps/common/Proton - Experimental"
        "$HOME/.steam/steam/steamapps/common/Proton - Experimental"
      )
      for cand in "${candidates[@]}" \
        "$HOME/.local/share/Steam/compatibilitytools.d"/GE-Proton* \
        "$HOME/.local/share/Steam/steamapps/common"/Proton*; do
        if [[ -x "$cand/files/bin/wine" ]]; then
          PROTON_DIR="$cand"
          break
        fi
      done
    fi
  fi

  if [[ -n "${PROTON_DIR:-}" ]]; then
    export PROTON_DIR
    export WINE_BIN="${WINE_BIN:-$PROTON_DIR/files/bin/wine}"
    export WINESERVER_BIN="${WINESERVER_BIN:-$PROTON_DIR/files/bin/wineserver}"
    local dllp="" cand_dir
    for cand_dir in \
      "$PROTON_DIR/files/lib/vkd3d/x86_64-windows" \
      "$PROTON_DIR/files/lib/vkd3d" \
      "$PROTON_DIR/files/lib/wine/vkd3d-proton/x86_64-windows" \
      "$PROTON_DIR/files/lib/wine/dxvk/x86_64-windows" \
      "$PROTON_DIR/files/lib/wine/x86_64-windows"; do
      if [[ -d "$cand_dir" ]]; then
        dllp="${dllp:+$dllp:}$cand_dir"
      fi
    done
    if [[ -n "$dllp" ]]; then
      export WINEDLLPATH="$dllp${WINEDLLPATH:+:$WINEDLLPATH}"
    fi
  else
    export WINE_BIN="${WINE_BIN:-$(command -v wine 2>/dev/null || echo wine)}"
    export WINESERVER_BIN="${WINESERVER_BIN:-$(command -v wineserver 2>/dev/null || echo wineserver)}"
  fi
}

victory_detect_prefix() {
  if [[ -n "${WINEPREFIX:-}" ]]; then
    export WINEPREFIX
    return 0
  fi
  local xdg_data="${XDG_DATA_HOME:-$HOME/.local/share}"
  local cand
  for cand in \
    "$HOME/.local/share/Steam/steamapps/compatdata/victory_shaders/pfx" \
    "$HOME/.local/share/Steam/steamapps/compatdata/victory_linux/pfx" \
    "$HOME/.steam/steam/steamapps/compatdata/victory_shaders/pfx" \
    "$xdg_data/victory-linux/pfx"; do
    if [[ -d "$cand/drive_c" ]]; then
      export WINEPREFIX="$cand"
      return 0
    fi
  done
  export WINEPREFIX="$xdg_data/victory-linux/pfx"
}

victory_detect_exe() {
  local rel="$VICTORY_ROOT/target/x86_64-pc-windows-msvc/release/victory.exe"
  local diag="$VICTORY_ROOT/target/x86_64-pc-windows-msvc/diag/victory.exe"
  local local_exe="$VICTORY_ROOT/victory.exe"

  if [[ -n "${VICTORY_EXE:-}" ]]; then
    return 0
  fi
  if [[ "${DIAG:-0}" == "1" ]]; then
    if [[ -f "$diag" ]]; then
      VICTORY_EXE="$diag"
    elif [[ -f "$rel" ]]; then
      VICTORY_EXE="$rel"
    fi
  else
    if [[ -f "$rel" ]]; then
      VICTORY_EXE="$rel"
    elif [[ -f "$local_exe" ]]; then
      VICTORY_EXE="$local_exe"
    elif [[ -f "$diag" ]]; then
      VICTORY_EXE="$diag"
    fi
  fi
  export VICTORY_EXE="${VICTORY_EXE:-$rel}"
}

victory_detect_mesa_icd() {
  local requested="${MESA_ICD:-${VICTORY_MESA_ICD:-}}"
  if [[ "$requested" == "0" || "$requested" == "off" ]]; then
    return 0
  fi
  if [[ -n "${VK_DRIVER_FILES:-}" ]]; then
    export VK_DRIVER_FILES
    return 0
  fi
  local xdg_data="${XDG_DATA_HOME:-$HOME/.local/share}"
  local cand
  for cand in \
    "$requested" \
    "$VICTORY_ROOT/../mesa-victory-radv/radeon_icd.x86_64.json" \
    "$HOME/mesa-victory-radv/radeon_icd.x86_64.json" \
    "$xdg_data/victory-linux/mesa-victory-radv/radeon_icd.x86_64.json"; do
    if [[ -n "$cand" && -f "$cand" ]]; then
      export VK_DRIVER_FILES="$cand"
      return 0
    fi
  done
}

victory_detect_paths() {
  local xdg_data="${XDG_DATA_HOME:-$HOME/.local/share}"
  local parent_dir
  parent_dir="$(dirname "$VICTORY_ROOT")"

  if [[ -z "${VICTORY_CONFIG:-}" ]]; then
    local cfg
    for cfg in \
      "$VICTORY_ROOT/victory.toml" \
      "$parent_dir/victory-data/victory.toml"; do
      if [[ -f "$cfg" ]]; then
        export VICTORY_CONFIG="$(victory_to_wine_path "$cfg")"
        break
      fi
    done
  fi

  if [[ -z "${GAME_EXE:-}" && -n "${GAME_DIR:-}" && -f "$GAME_DIR/game_scarlett_master.exe" ]]; then
    GAME_EXE="$GAME_DIR/game_scarlett_master.exe"
  fi
  if [[ -z "${GAME_EXE:-}" ]]; then
    local cand fallback_exe=""
    for cand in \
      "$parent_dir/GTAVI/game_scarlett_master.exe" \
      "$parent_dir/GTAVI"/*/game_scarlett_master.exe \
      "$parent_dir/GTA 6/game_scarlett_master.exe" \
      "$parent_dir/GTA 6"/*/game_scarlett_master.exe \
      "$HOME/Games"/*/game_scarlett_master.exe; do
      if [[ -f "$cand" ]]; then
        local cdir
        cdir="$(dirname "$cand")"
        if [[ -f "$cdir/MicrosoftGame.Config" || -f "$cdir/MicrosoftGame.config" || -f "$cdir/XboxBvhBuilder.dll" ]]; then
          GAME_EXE="$cand"
          break
        fi
        [[ -z "$fallback_exe" ]] && fallback_exe="$cand"
      fi
    done
    [[ -z "${GAME_EXE:-}" && -n "$fallback_exe" ]] && GAME_EXE="$fallback_exe"
  fi
  if [[ -n "${GAME_EXE:-}" && -z "${GAME_DIR:-}" ]]; then
    GAME_DIR="$(dirname "$GAME_EXE")"
  fi

  if [[ -z "${CACHE_DIR:-}" ]]; then
    if [[ -d "$parent_dir/victory-data" ]]; then
      CACHE_DIR="$parent_dir/victory-data/cache"
    else
      CACHE_DIR="$xdg_data/victory-linux/cache"
    fi
  fi
  if [[ -z "${DATA_DIR:-}" ]]; then
    if [[ -d "$parent_dir/victory-data" ]]; then
      DATA_DIR="$parent_dir/victory-data/data"
    else
      DATA_DIR="$xdg_data/victory-linux/data"
    fi
  fi

  export GAME_EXE="${GAME_EXE:-}"
  export GAME_DIR="${GAME_DIR:-}"
  export CACHE_DIR DATA_DIR

  if [[ -n "$GAME_DIR" && -z "${VICTORY_GAME_DIR:-}" ]]; then
    export VICTORY_GAME_DIR="$(victory_to_wine_path "$GAME_DIR")"
  fi
  if [[ -z "${VICTORY_CACHE_DIR:-}" ]]; then
    export VICTORY_CACHE_DIR="$(victory_to_wine_path "$CACHE_DIR")"
  fi
  if [[ -z "${VICTORY_DATA_DIR:-}" ]]; then
    export VICTORY_DATA_DIR="$(victory_to_wine_path "$DATA_DIR")"
  fi
}

victory_detect_console() {
  if [[ -n "${CONSOLE:-}" ]]; then
    printf '%s\n' "$CONSOLE"
    return 0
  fi
  local ram_mib=0 vram_mib=0 f bytes
  if [[ -r /proc/meminfo ]]; then
    ram_mib="$(awk '/^MemTotal:/ { printf "%d", $2 / 1024 }' /proc/meminfo)"
  fi
  for f in /sys/class/drm/card[0-9]/device/mem_info_vram_total; do
    if [[ -r "$f" ]]; then
      bytes="$(cat "$f" 2>/dev/null || echo 0)"
      if [[ "$bytes" =~ ^[0-9]+$ ]] && (( bytes > 0 )); then
        local cur=$(( bytes / 1048576 ))
        (( cur > vram_mib )) && vram_mib="$cur"
      fi
    fi
  done
  if (( ram_mib > 0 && ram_mib <= 18432 )) || (( vram_mib > 0 && vram_mib <= 9216 )); then
    printf 'series-s\n'
  else
    printf 'series-x\n'
  fi
}

victory_stop_wineserver() {
  if [[ -n "${WINESERVER_BIN:-}" && -x "$WINESERVER_BIN" ]]; then
    "$WINESERVER_BIN" -k >/dev/null 2>&1 || true
  fi
}

victory_print_dry_run() {
  local cwd="$1"; shift
  echo "# cwd: $cwd"
  local vars=(
    WINEPREFIX WINEDEBUG WINEDLLOVERRIDES WINEDLLPATH GLIBC_TUNABLES VK_DRIVER_FILES
    VICTORY_CONFIG VICTORY_GAME_DIR VICTORY_CACHE_DIR VICTORY_DATA_DIR
    VICTORY_OUTPUT VICTORY_UM VICTORY_PIPELINE_BOOK VICTORY_COMPUTE_WAIT_MS
    VICTORY_INDIRECT_REST VICTORY_AMBIENT_AIR VICTORY_DUAL_SOURCE VICTORY_TWIN_EXACT
    VICTORY_DSTORAGE_PRIORITY VICTORY_PIPELINE_LOWEST
  )
  local k
  for k in "${vars[@]}"; do
    if [[ -n "${!k:-}" ]]; then
      printf '%s=%q \\\n' "$k" "${!k}"
    fi
  done
  local first=1 a
  for a in "$@"; do
    if (( first )); then
      printf '  %q' "$a"
      first=0
    else
      printf ' %q' "$a"
    fi
  done
  printf '\n'
}

victory_load_env() {
  victory_detect_proton
  victory_detect_prefix
  victory_detect_exe
  victory_detect_mesa_icd
  victory_detect_paths

  export WINEDEBUG="${WINEDEBUG:--all}"
  export WINEDLLOVERRIDES="${WINEDLLOVERRIDES:-d3d12,d3d12core,dxgi=n,b}"
  export GLIBC_TUNABLES="${GLIBC_TUNABLES:-glibc.pthread.rseq=0}"

  # Unified Memory auto-activation (seamlessly falls back to Wave-4 on stock Mesa
  # or on <10 GiB GTT hosts running --console series-x)
  export VICTORY_UM="${UM:-${VICTORY_UM:-auto}}"

  # Enforce mandatory >=5000 ms floor (protects once-only compute passes like head blend-shapes)
  local cw="${VICTORY_COMPUTE_WAIT_MS:-10000}"
  if [[ "$cw" =~ ^[0-9]+$ ]] && (( cw < 5000 )); then
    cw=5000
  fi
  export VICTORY_COMPUTE_WAIT_MS="$cw"

  # Wave-4 winning defaults & 6-core/non-SMT priority discipline
  export VICTORY_INDIRECT_REST="${VICTORY_INDIRECT_REST:-0}"
  export VICTORY_AMBIENT_AIR="${VICTORY_AMBIENT_AIR:-1.5}"
  export VICTORY_DUAL_SOURCE="${VICTORY_DUAL_SOURCE:-1}"
  export VICTORY_TWIN_EXACT="${VICTORY_TWIN_EXACT:-1}"
  export VICTORY_DSTORAGE_PRIORITY="${VICTORY_DSTORAGE_PRIORITY:--1}"
  export VICTORY_PIPELINE_LOWEST="${VICTORY_PIPELINE_LOWEST:-1}"
}
