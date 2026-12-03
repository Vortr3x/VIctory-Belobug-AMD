"""Configuration, hardware/path auto-detection, and presets for VIctory-Linux Launcher."""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Any

APP_ID = "victory-linux-launcher"
CONFIG_DIR = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config")) / "victory-linux"
DATA_DIR = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share")) / "victory-linux"
CONFIG_FILE = CONFIG_DIR / "launcher.json"

CUSTOM_PROTON_NAME = "Proton-VIctory-WriteWatch"
PROTON_PATCH_REPO = "https://github.com/Vortr3x/proton-writewatch-fast"
PROTON_PATCH_RAW_URL = (
    "https://raw.githubusercontent.com/Vortr3x/proton-writewatch-fast/main/proton-writewatch-fast.patch"
)
PROTON_RELEASE_API = "https://api.github.com/repos/Vortr3x/proton-writewatch-fast/releases/latest"

OUTPUT_MODES = ["1280x720", "1664x936", "1920x1080", "2560x1440", "3840x2160", "off"]
GAMESCOPE_FILTERS = ["fsr", "nis", "linear", "nearest", "pixel"]


def repo_root() -> Path:
    """Return the VIctory-Linux repository root containing `launcher/`."""
    return Path(__file__).resolve().parent.parent


def linux_to_wine_path(path: str | Path) -> str:
    """Convert an absolute Linux path into a Wine `Z:\\...` path."""
    raw = str(path).strip()
    if not raw:
        return ""
    if len(raw) >= 2 and raw[1] == ":":
        return raw
    resolved = str(Path(raw).expanduser().resolve())
    return "Z:" + resolved.replace("/", "\\")


def wine_to_linux_path(path: str) -> str:
    """Convert a Wine `Z:\\...` path back to a Linux path if applicable."""
    raw = path.strip().strip("'\"")
    if len(raw) >= 2 and raw[:2].upper() == "Z:":
        return raw[2:].replace("\\", "/")
    return raw


@dataclass
class SystemInfo:
    cpu_model: str = "Unknown CPU"
    cpu_threads: int = os.cpu_count() or 4
    gpu_name: str = "Unknown GPU"
    vram_mib: int = 0
    ram_gib: float = 0.0
    monitor_w: int = 1920
    monitor_h: int = 1080
    monitor_hz: int = 60
    has_ntsync: bool = False
    has_gamescope: bool = False
    has_mangohud: bool = False
    has_gamemode: bool = False
    steam_root: str = ""
    base_proton_paths: list[str] = field(default_factory=list)
    custom_proton_path: str = ""
    custom_proton_installed: bool = False
    custom_proton_patched: bool = False


def detect_steam_roots() -> list[Path]:
    candidates = [
        Path.home() / ".local/share/Steam",
        Path.home() / ".steam/steam",
        Path.home() / ".steam/root",
        Path.home() / ".var/app/com.valvesoftware.Steam/.local/share/Steam",
    ]
    roots: list[Path] = []
    seen: set[Path] = set()
    for p in candidates:
        if p.exists():
            real = p.resolve()
            if real not in seen:
                seen.add(real)
                roots.append(p)
    return roots


def steam_library_folders(steam_root: Path) -> list[Path]:
    libs = [steam_root]
    vdf = steam_root / "steamapps/libraryfolders.vdf"
    if vdf.is_file():
        try:
            text = vdf.read_text(encoding="utf-8", errors="ignore")
            for m in re.finditer(r'"path"\s+"([^"]+)"', text):
                p = Path(m.group(1).replace("\\\\", "/"))
                if p.exists() and p not in libs:
                    libs.append(p)
        except OSError:
            pass
    return libs


def detect_proton_installations() -> tuple[str, list[str], str]:
    """Return (steam_root, list of base proton dirs, custom proton target dir)."""
    roots = detect_steam_roots()
    primary_root = str(roots[0]) if roots else str(Path.home() / ".local/share/Steam")
    custom_dir = str(Path(primary_root) / "compatibilitytools.d" / CUSTOM_PROTON_NAME)

    found: list[Path] = []
    seen: set[Path] = set()
    for root in roots:
        for lib in steam_library_folders(root):
            common = lib / "steamapps/common"
            if common.is_dir():
                for child in sorted(common.iterdir()):
                    if child.is_dir() and "proton" in child.name.lower():
                        if (child / "files/bin/wine").exists():
                            real = child.resolve()
                            if real not in seen:
                                seen.add(real)
                                found.append(child)
        compat = root / "compatibilitytools.d"
        if compat.is_dir():
            for child in sorted(compat.iterdir()):
                if child.is_dir() and child.name != CUSTOM_PROTON_NAME:
                    if (child / "files/bin/wine").exists():
                        real = child.resolve()
                        if real not in seen:
                            seen.add(real)
                            found.append(child)

    # Prefer Proton - Experimental first (matches proton-writewatch-fast experimental_11.0).
    found.sort(
        key=lambda p: (
            0 if "experimental" in p.name.lower() else 1,
            0 if "11" in p.name else 1,
            p.name.lower(),
        )
    )
    return primary_root, [str(p) for p in found], custom_dir


def has_writewatch_fast_markers(data: bytes) -> bool:
    """Return True if an ntdll.so binary carries proton-writewatch-fast markers (stripped or unstripped)."""
    return (b"ww_rwlock" in data and b"ww_ranges" in data) or b"WINE_WW_VIEWS" in data


def is_ntdll_writewatch_patched(proton_dir: str | Path) -> bool:
    """Check whether a Proton directory has proton-writewatch-fast patched into ntdll.so."""
    p = Path(proton_dir)
    ntdll = p / "files/lib/wine/x86_64-unix/ntdll.so"
    if not ntdll.is_file():
        return False
    marker = p / ".proton-writewatch-fast.json"
    if marker.is_file():
        try:
            meta = json.loads(marker.read_text(encoding="utf-8"))
            if meta.get("ntdll_size") == ntdll.stat().st_size:
                return True
        except Exception:
            pass
    try:
        data = ntdll.read_bytes()
        return has_writewatch_fast_markers(data)
    except OSError:
        return False


def detect_mesa_icd() -> str:
    """Auto-detect local patched Mesa RADV Vulkan ICD JSON (for Unified Memory / RADV_LAZY_L2_WRITEBACK)."""
    root = repo_root()
    candidates = [
        root.parent / "mesa-victory-radv/radeon_icd.x86_64.json",
        Path("/mnt/d_drive/mesa-victory-radv/radeon_icd.x86_64.json"),
        Path.home() / "mesa-victory-radv/radeon_icd.x86_64.json",
        DATA_DIR / "mesa-victory-radv/radeon_icd.x86_64.json",
    ]
    for cand in candidates:
        if cand.is_file():
            return str(cand)
    return ""


def detect_system_info() -> SystemInfo:
    info = SystemInfo()
    info.has_ntsync = Path("/dev/ntsync").exists()
    info.has_gamescope = shutil.which("gamescope") is not None
    info.has_mangohud = shutil.which("mangohud") is not None
    info.has_gamemode = shutil.which("gamemoderun") is not None

    # CPU model
    try:
        for line in Path("/proc/cpuinfo").read_text(errors="ignore").splitlines():
            if line.lower().startswith("model name"):
                info.cpu_model = line.split(":", 1)[1].strip()
                break
    except OSError:
        pass

    # RAM
    try:
        for line in Path("/proc/meminfo").read_text(errors="ignore").splitlines():
            if line.startswith("MemTotal:"):
                kb = int(line.split()[1])
                info.ram_gib = round(kb / (1024 * 1024), 1)
                break
    except Exception:
        pass

    # GPU VRAM via sysfs (AMD amdgpu exposes mem_info_vram_total)
    try:
        for card in sorted(Path("/sys/class/drm").glob("card[0-9]/device/mem_info_vram_total")):
            vram_bytes = int(card.read_text().strip())
            if vram_bytes > 0:
                info.vram_mib = max(info.vram_mib, vram_bytes // (1024 * 1024))
    except Exception:
        pass

    # GPU name via vulkaninfo or lspci
    try:
        out = subprocess.check_output(
            ["bash", "-lc", "vulkaninfo --summary 2>/dev/null | grep -m1 'deviceName' || lspci 2>/dev/null | grep -iE 'VGA|3D' | head -n1"],
            text=True,
            timeout=3,
        ).strip()
        if "deviceName" in out:
            info.gpu_name = out.split("=", 1)[1].strip()
        elif out:
            info.gpu_name = out.split(":", 2)[-1].strip()
    except Exception:
        pass

    # Primary monitor resolution & refresh via xrandr
    try:
        out = subprocess.check_output(["xrandr", "--current"], text=True, timeout=2, stderr=subprocess.DEVNULL)
        for line in out.splitlines():
            m = re.search(r"(\d{3,4})x(\d{3,4})\s+([\d.]+)\*", line)
            if m:
                info.monitor_w = int(m.group(1))
                info.monitor_h = int(m.group(2))
                info.monitor_hz = max(30, int(round(float(m.group(3)))))
                break
    except Exception:
        pass

    steam_root, protons, custom_dir = detect_proton_installations()
    info.steam_root = steam_root
    info.base_proton_paths = protons
    info.custom_proton_path = custom_dir
    info.custom_proton_installed = (Path(custom_dir) / "files/bin/wine").is_file()
    info.custom_proton_patched = is_ntdll_writewatch_patched(custom_dir)
    return info


def _has_game_manifest(directory: Path) -> bool:
    """Case-insensitive check for MicrosoftGame.config on Linux filesystems."""
    return (directory / "MicrosoftGame.config").is_file() or (directory / "MicrosoftGame.Config").is_file()


def _dir_looks_complete_dump(directory: Path) -> bool:
    """Return True if `directory` has MicrosoftGame.Config or the title's sidecar DLLs."""
    return _has_game_manifest(directory) or (directory / "XboxBvhBuilder.dll").is_file() or (directory / "Bink2Scarlett.dll").is_file()


def auto_detect_paths() -> dict[str, str]:
    """Scan standard Linux paths & existing configs for game dump, victory.exe, cache/data, prefix."""
    root = repo_root()
    detected: dict[str, str] = {
        "victory_release": "",
        "victory_diag": "",
        "game_exe": "",
        "cache_dir": "",
        "data_dir": "",
        "wine_prefix": "",
        "vkd3d_dir": "",
        "mesa_icd": detect_mesa_icd(),
        "fidelityfx_dir": "",
    }

    rel_exe = root / "target/x86_64-pc-windows-msvc/release/victory.exe"
    diag_exe = root / "target/x86_64-pc-windows-msvc/diag/victory.exe"
    local_exe = root / "victory.exe"
    if rel_exe.is_file():
        detected["victory_release"] = str(rel_exe)
    elif local_exe.is_file():
        detected["victory_release"] = str(local_exe)
    if diag_exe.is_file():
        detected["victory_diag"] = str(diag_exe)

    # Check existing victory.toml files first
    toml_candidates: list[Path] = [root / "victory.toml"]
    for base in [Path("/mnt"), Path("/media"), Path.home()]:
        if base.is_dir():
            try:
                for p in base.glob("*/victory-data/victory.toml"):
                    toml_candidates.append(p)
                for p in base.glob("*/*/victory-data/victory.toml"):
                    toml_candidates.append(p)
            except OSError:
                pass

    for toml_path in toml_candidates:
        if not toml_path.is_file():
            continue
        try:
            text = toml_path.read_text(encoding="utf-8", errors="ignore")
            for key, dest in [("game_dir", "game_dir"), ("cache_dir", "cache_dir"), ("data_dir", "data_dir"), ("fidelityfx_dir", "fidelityfx_dir")]:
                m = re.search(rf"^\s*{key}\s*=\s*['\"]([^'\"]+)['\"]", text, re.MULTILINE)
                if m:
                    val = wine_to_linux_path(m.group(1))
                    if dest == "game_dir" and not detected["game_exe"]:
                        cand = Path(val) / "game_scarlett_master.exe"
                        if cand.is_file():
                            detected["game_exe"] = str(cand)
                    elif dest != "game_dir" and not detected[dest] and Path(val).exists():
                        detected[dest] = val
        except OSError:
            pass

    # Search known dump directories first (recognizing GTAVI / GTA 6 and preferring complete dumps with MicrosoftGame.Config).
    if not detected["game_exe"]:
        direct_dirs = [
            root.parent / "GTAVI",
            root.parent / "GTA 6",
            Path("/mnt/d_drive/GTAVI"),
            Path("/mnt/d_drive/GTA 6"),
        ]
        fallback_exe = ""
        for d in direct_dirs:
            candidates = [d / "game_scarlett_master.exe"]
            if d.is_dir():
                try:
                    candidates.extend(sorted(d.glob("*/game_scarlett_master.exe")))
                except OSError:
                    pass
            for hit in candidates:
                if hit.is_file():
                    if _dir_looks_complete_dump(hit.parent):
                        detected["game_exe"] = str(hit)
                        break
                    if not fallback_exe:
                        fallback_exe = str(hit)
            if detected["game_exe"]:
                break
        if not detected["game_exe"] and fallback_exe:
            detected["game_exe"] = fallback_exe

    if not detected["game_exe"]:
        search_roots = [
            Path.home() / "Games",
            Path.home(),
            root.parent,
            Path("/mnt"),
            Path("/media"),
        ]
        seen: set[Path] = set()
        for sr in search_roots:
            if not sr.is_dir():
                continue
            try:
                for depth_pat in ["game_scarlett_master.exe", "*/game_scarlett_master.exe", "*/*/game_scarlett_master.exe", "*/*/*/game_scarlett_master.exe"]:
                    for hit in sr.glob(depth_pat):
                        if hit.is_file() and hit.resolve() not in seen:
                            seen.add(hit.resolve())
                            # Prefer directory that also contains MicrosoftGame.Config / sidecar DLLs
                            if _dir_looks_complete_dump(hit.parent):
                                detected["game_exe"] = str(hit)
                                break
                            if not detected["game_exe"]:
                                detected["game_exe"] = str(hit)
                    if detected["game_exe"] and _dir_looks_complete_dump(Path(detected["game_exe"]).parent):
                        break
            except OSError:
                pass
            if detected["game_exe"] and _dir_looks_complete_dump(Path(detected["game_exe"]).parent):
                break

    # Detect existing Wine prefix
    steam_roots = detect_steam_roots()
    prefix_candidates: list[Path] = []
    for sr in steam_roots:
        prefix_candidates.append(sr / "steamapps/compatdata/victory_shaders/pfx")
        prefix_candidates.append(sr / "steamapps/compatdata/victory_linux/pfx")
    prefix_candidates.append(DATA_DIR / "pfx")
    for pfx in prefix_candidates:
        if (pfx / "drive_c").is_dir():
            detected["wine_prefix"] = str(pfx)
            break
    if not detected["wine_prefix"]:
        detected["wine_prefix"] = str(DATA_DIR / "pfx")

    # Default cache/data outside repo
    if not detected["cache_dir"]:
        detected["cache_dir"] = str(DATA_DIR / "cache")
    if not detected["data_dir"]:
        detected["data_dir"] = str(DATA_DIR / "data")

    # Detect local vkd3d-proton build (prefer Release -O3 build-rel-latest over legacy build/)
    for cand in [
        root.parent / "vkd3d-proton",
        Path("/mnt/d_drive/vkd3d-proton"),
        Path.home() / "vkd3d-proton",
    ]:
        if (
            (cand / "build-rel-latest/libs/d3d12/d3d12.dll").is_file()
            or (cand / "build-rel-71cae09/libs/d3d12/d3d12.dll").is_file()
            or (cand / "x64/d3d12.dll").is_file()
            or (cand / "build/libs/d3d12/d3d12.dll").is_file()
        ):
            detected["vkd3d_dir"] = str(cand)
            break

    return detected


def validate_game_dump(game_exe: str, lang: str = "ru") -> tuple[bool, str]:
    """Check whether `game_exe` looks like a complete Xbox Series game package."""
    p = Path(game_exe.strip())
    if not game_exe.strip():
        return False, ("Не указан путь к game_scarlett_master.exe" if lang == "ru" else "Path to game_scarlett_master.exe is empty")
    if not p.is_file():
        return False, ("Файл не найден" if lang == "ru" else "File not found")
    parent = p.parent
    has_manifest = _has_game_manifest(parent)
    dlls = [f.name for f in parent.glob("*.dll")]
    size_mb = p.stat().st_size / (1024 * 1024)
    if has_manifest:
        if lang == "ru":
            return True, f"Дамп найден ({size_mb:.1f} MiB, MicrosoftGame.Config ✔, {len(dlls)} DLL)"
        return True, f"Dump ready ({size_mb:.1f} MiB, MicrosoftGame.Config OK, {len(dlls)} DLLs)"
    if lang == "ru":
        return True, f"Исполняемый файл найден ({size_mb:.1f} MiB, без MicrosoftGame.Config — проверьте папку с DLL)"
    return True, f"Executable found ({size_mb:.1f} MiB, no MicrosoftGame.Config — verify DLL folder)"


def check_vkd3d_release_status(vkd3d_dir: str, wine_prefix: str) -> tuple[bool, str]:
    """Check whether Release (-O3) vkd3d-proton DLLs are deployed or staged."""
    if wine_prefix:
        core = Path(wine_prefix).expanduser() / "drive_c/windows/system32/d3d12core.dll"
        if core.is_file():
            mb = core.stat().st_size / (1024 * 1024)
            if mb < 25.0:
                return True, f"Prefix Release ({mb:.1f} MiB)"
            return False, f"Prefix Debug -O0 ({mb:.0f} MiB!)"
    if vkd3d_dir:
        rel = Path(vkd3d_dir) / "build-rel-latest/libs/d3d12core/d3d12core.dll"
        if rel.is_file():
            mb = rel.stat().st_size / (1024 * 1024)
            return True, f"Staged build-rel-latest ({mb:.1f} MiB)"
    return False, "Bundled / unverified"


@dataclass
class ProfileConfig:
    name: str = "8 GiB Balanced (RX 6600)"
    # Core paths
    game_exe: str = ""
    victory_exe: str = ""
    use_diag_build: bool = False
    cache_dir: str = ""
    data_dir: str = ""
    wine_prefix: str = ""
    proton_path: str = ""
    fidelityfx_dir: str = ""
    # Console & title CLI
    console_profile: str = "series-s"  # "series-s" (8 GiB UM default) | "series-x"
    unimplemented_policy: str = "trap"  # "trap" | "zero"
    extra_title_args: str = ""
    # Resolution & internal upscaling
    output_resolution: str = "1280x720"  # VICTORY_OUTPUT
    render_scale: str = "1.0"  # VICTORY_RENDER_SCALE ("auto", "0.67", "0.75", "0.85", "1.0")
    upscaler: str = "auto"  # VICTORY_UPSCALER ("auto", "6", "7")
    fsr_4k: str = "0"  # VICTORY_FSR_4K ("0", "quality", "balanced", "performance")
    # Display / Gamescope upscaling & wrappers
    use_gamescope: bool = False
    gamescope_out_w: int = 1920
    gamescope_out_h: int = 1080
    gamescope_filter: str = "fsr"  # fsr | nis | linear | nearest | pixel
    gamescope_sharpness: int = 5  # 0..20
    gamescope_fullscreen: bool = True
    gamescope_fps_limit: int = 0  # 0 = unlimited
    gamescope_vrr: bool = False
    use_mangohud: bool = False
    use_gamemode: bool = True
    # Frame pacing & input
    frame_interval_ms: str = ""  # VICTORY_FRAME_INTERVAL_MS ("" = off)
    title_fps: str = ""  # VICTORY_TITLE_FPS
    kbm_gta: bool = True  # VICTORY_KBM_GTA=1
    mouse_sens: str = "1.0"
    mouse_invert_y: bool = False
    # VIctory-Linux Wave 1 / 2 / 3 switches
    early_depth: bool = True  # VICTORY_EARLY_DEPTH=1
    link_mesh: bool = True  # VICTORY_LINK_MESH=1
    clamp_enhanced: bool = True  # VICTORY_CLAMP_ENHANCED=1
    mesh_one_dim: bool = True  # VICTORY_MESH_ONE_DIM=1
    fetch_guard: bool = True  # VICTORY_FETCH_GUARD=1
    front_fast: bool = True  # VICTORY_FRONT_FAST=1
    card_cpu_heap: bool = True  # VICTORY_CARD_CPU_HEAP=1
    wc_no_back: bool = True  # VICTORY_WC_NO_BACK=1
    gpu_readonly_split: str = "auto"  # "auto" | "1" | "0"
    send_changed: bool = False  # VICTORY_SEND_CHANGED
    room_real: bool = True  # VICTORY_ROOM_REAL=1
    texture_room_percent: int = 90  # VICTORY_TEXTURE_ROOM_PERCENT
    allocator_trim: bool = True  # VICTORY_ALLOCATOR_TRIM=1
    port_descriptors: bool = True  # VICTORY_PORT_DESCRIPTORS=1
    port_guard: bool = True  # VICTORY_PORT_GUARD=1
    port_journal: bool = True  # VICTORY_PORT_JOURNAL=1
    file_cache: bool = True  # VICTORY_FILE_CACHE=1
    map_same: bool = True  # VICTORY_MAP_SAME=1
    library_cache: bool = True  # VICTORY_LIBRARY=1
    library_store_later: bool = True  # VICTORY_LIBRARY_STORE_LATER=1
    pipeline_lowest: bool = True  # VICTORY_PIPELINE_LOWEST=1
    dstorage_priority: int = -1  # VICTORY_DSTORAGE_PRIORITY
    compute_wait_ms: int = 10000  # VICTORY_COMPUTE_WAIT_MS (min 5000)
    compute_late_wait_ms: int = 400  # VICTORY_COMPUTE_LATE_WAIT_MS
    no_watchdog: bool = True  # VICTORY_NO_WATCHDOG=1
    log_level: str = "info"  # VICTORY_LOG
    # Wine / Proton / RADV / vkd3d-proton / Tier-2 Unified Memory
    mesa_icd_path: str = ""  # Path to patched Mesa RADV ICD JSON (empty = auto-detect)
    use_mesa_icd: bool = True  # Export VK_DRIVER_FILES when patched Mesa RADV ICD is found
    um_mode: str = "auto"  # VICTORY_UM ("auto" | "1" | "0")
    um_vram_mb: int = 0  # VICTORY_UM_VRAM_MB (0 = auto dynamic 4/4 GiB split on 8 GiB)
    port_private: bool = False  # VICTORY_PORT_PRIVATE=1 (opt-in <4 GiB userptr + GPU canary)
    pipeline_book: bool = False  # VICTORY_PIPELINE_BOOK=1 (record PSOs for warm --used)
    glibc_disable_rseq: bool = True  # GLIBC_TUNABLES=glibc.pthread.rseq=0
    # Wave 4A visuals & 8 GiB texture stack
    dual_source: bool = True  # VICTORY_DUAL_SOURCE=1
    sampler_order: bool = True  # VICTORY_SAMPLER_ORDER=1
    twin_exact: bool = True  # VICTORY_TWIN_EXACT=1
    indirect_rest: bool = False  # VICTORY_INDIRECT_REST=0 on Wine
    ambient_specular: bool = True  # VICTORY_AMBIENT_SPECULAR=1,0
    ambient_air: str = "1.5"  # VICTORY_AMBIENT_AIR=1.5
    ambient_title_normals: bool = True  # VICTORY_AMBIENT_NORMALS=title & VICTORY_AMBIENT_CAMERA=title
    pc_holes: bool = True  # VICTORY_PC_HOLES=1
    textures_in_pc: bool = True  # VICTORY_TEXTURES_IN_PC=1
    over_cap_relax: bool = True  # VICTORY_OVER_CAP_RELAX=1
    # Wave 4B watch / shadow / copy-prep / commit backoff
    send_avx2: bool = True  # VICTORY_SEND_AVX2=1
    card_windows_direct: bool = True  # VICTORY_CARD_WINDOWS_DIRECT=1
    wc_keep_stores: bool = True  # VICTORY_WC_KEEP_STORES=1
    watch_fast: bool = True  # VICTORY_WATCH_FAST=1
    commit_backoff: bool = True  # VICTORY_COMMIT_BACKOFF=1
    winedebug: str = "-all"
    winedlloverrides: str = "d3d12,d3d12core,dxgi=n,b"
    vkd3d_config: str = ""
    radv_perftest: str = ""
    proton_no_esync: bool = False
    proton_no_fsync: bool = False
    # Arbitrary user env vars: list of {"key": str, "value": str, "enabled": bool}
    custom_env: list[dict[str, Any]] = field(default_factory=list)


def build_preset(preset_id: str, base: ProfileConfig, sys_info: SystemInfo, paths: dict[str, str]) -> ProfileConfig:
    """Apply a named hardware/quality preset while preserving user's paths."""
    cfg = ProfileConfig(**asdict(base))
    cfg.gamescope_out_w = sys_info.monitor_w
    cfg.gamescope_out_h = sys_info.monitor_h
    cfg.use_diag_build = False
    cfg.victory_exe = paths.get("victory_release") or base.victory_exe

    if preset_id == "balanced_8g":
        cfg.name = "8 GiB Balanced (RX 6600)"
        cfg.console_profile = "series-s"
        cfg.output_resolution = "1280x720"
        cfg.render_scale = "1.0"
        cfg.upscaler = "auto"
        cfg.fsr_4k = "0"
        cfg.use_gamescope = sys_info.has_gamescope
        cfg.gamescope_filter = "fsr"
        cfg.gamescope_sharpness = 5
        cfg.texture_room_percent = 90
        cfg.port_descriptors = True
        cfg.early_depth = True
        cfg.link_mesh = True
        cfg.fetch_guard = True
        cfg.front_fast = True
        cfg.card_cpu_heap = True
        cfg.wc_no_back = True
        cfg.gpu_readonly_split = "auto"
        cfg.send_changed = False
        cfg.compute_wait_ms = 10000
        cfg.compute_late_wait_ms = 400
    elif preset_id == "max_fps_8g":
        cfg.name = "8 GiB Max FPS + FSR"
        cfg.console_profile = "series-s"
        cfg.output_resolution = "1280x720"
        cfg.render_scale = "0.75"
        cfg.upscaler = "6"
        cfg.fsr_4k = "0"
        cfg.use_gamescope = sys_info.has_gamescope
        cfg.gamescope_filter = "fsr"
        cfg.gamescope_sharpness = 4
        cfg.texture_room_percent = 85
        cfg.port_descriptors = True
        cfg.early_depth = True
        cfg.link_mesh = True
        cfg.fetch_guard = True
        cfg.front_fast = True
        cfg.card_cpu_heap = True
        cfg.wc_no_back = True
        cfg.gpu_readonly_split = "auto"
        cfg.send_changed = False
        cfg.compute_wait_ms = 5000
        cfg.compute_late_wait_ms = 400
    elif preset_id == "safe_low_vram":
        cfg.name = "Safe Mode (6-8 GiB / Series S)"
        cfg.console_profile = "series-s"
        cfg.output_resolution = "1280x720"
        cfg.render_scale = "0.67"
        cfg.upscaler = "6"
        cfg.fsr_4k = "0"
        cfg.use_gamescope = False
        cfg.texture_room_percent = 75
        cfg.port_descriptors = False
        cfg.early_depth = True
        cfg.link_mesh = True
        cfg.fetch_guard = True
        cfg.front_fast = True
        cfg.card_cpu_heap = True
        cfg.wc_no_back = True
        cfg.gpu_readonly_split = "0"
        cfg.send_changed = False
        cfg.compute_wait_ms = 10000
        cfg.compute_late_wait_ms = 500
    elif preset_id == "high_12g":
        cfg.name = "12-16+ GiB High Quality"
        cfg.console_profile = "series-x"
        cfg.output_resolution = "1920x1080"
        cfg.render_scale = "1.0"
        cfg.upscaler = "auto"
        cfg.fsr_4k = "0"
        cfg.use_gamescope = sys_info.has_gamescope and sys_info.monitor_w > 1920
        cfg.gamescope_filter = "fsr"
        cfg.gamescope_sharpness = 6
        cfg.texture_room_percent = 92
        cfg.port_descriptors = True
        cfg.early_depth = True
        cfg.link_mesh = True
        cfg.fetch_guard = True
        cfg.front_fast = True
        cfg.card_cpu_heap = True
        cfg.wc_no_back = True
        cfg.gpu_readonly_split = "auto"
        cfg.send_changed = False
    elif preset_id == "diagnostics":
        cfg.name = "Diagnostics / Benchmark"
        cfg.console_profile = "series-x"
        cfg.output_resolution = "1280x720"
        cfg.render_scale = "1.0"
        cfg.upscaler = "auto"
        cfg.fsr_4k = "0"
        cfg.use_gamescope = False
        cfg.use_mangohud = False
        cfg.use_diag_build = bool(paths.get("victory_diag"))
        if paths.get("victory_diag"):
            cfg.victory_exe = paths["victory_diag"]
        cfg.frame_interval_ms = ""
        cfg.log_level = "info"
    return cfg


@dataclass
class LauncherState:
    language: str = "ru"  # "ru" | "en"
    active_profile: str = "8 GiB Balanced (RX 6600)"
    profiles: dict[str, dict[str, Any]] = field(default_factory=dict)

    @classmethod
    def load(cls, sys_info: SystemInfo, detected: dict[str, str]) -> "LauncherState":
        if CONFIG_FILE.is_file():
            try:
                raw = json.loads(CONFIG_FILE.read_text(encoding="utf-8"))
                state = cls(
                    language=raw.get("language", "ru"),
                    active_profile=raw.get("active_profile", "8 GiB Balanced (RX 6600)"),
                    profiles=raw.get("profiles", {}),
                )
                if state.profiles:
                    for pdata in state.profiles.values():
                        saved_exe = str(pdata.get("game_exe", "")).strip()
                        best_exe = detected.get("game_exe", "")
                        if best_exe and (
                            not saved_exe
                            or not Path(saved_exe).is_file()
                            or (not _dir_looks_complete_dump(Path(saved_exe).parent) and _dir_looks_complete_dump(Path(best_exe).parent))
                        ):
                            pdata["game_exe"] = best_exe
                        # Migrate legacy mesa_icd -> mesa_icd_path transparently
                        if not str(pdata.get("mesa_icd_path", "")).strip():
                            legacy_icd = str(pdata.get("mesa_icd", "")).strip()
                            if legacy_icd and Path(legacy_icd).is_file():
                                pdata["mesa_icd_path"] = legacy_icd
                            elif detected.get("mesa_icd"):
                                pdata["mesa_icd_path"] = detected["mesa_icd"]
                    return state
            except Exception:
                pass

        # Fresh default configuration populated with auto-detected paths.
        base = ProfileConfig(
            game_exe=detected.get("game_exe", ""),
            victory_exe=detected.get("victory_release") or detected.get("victory_diag", ""),
            cache_dir=detected.get("cache_dir", str(DATA_DIR / "cache")),
            data_dir=detected.get("data_dir", str(DATA_DIR / "data")),
            wine_prefix=detected.get("wine_prefix", str(DATA_DIR / "pfx")),
            proton_path=(
                sys_info.custom_proton_path
                if sys_info.custom_proton_installed
                else (sys_info.base_proton_paths[0] if sys_info.base_proton_paths else sys_info.custom_proton_path)
            ),
            fidelityfx_dir=detected.get("fidelityfx_dir", ""),
            mesa_icd_path=detected.get("mesa_icd", ""),
            use_mesa_icd=bool(detected.get("mesa_icd")),
            gamescope_out_w=sys_info.monitor_w,
            gamescope_out_h=sys_info.monitor_h,
        )
        default_preset = "high_12g" if sys_info.vram_mib >= 11000 else "balanced_8g"
        prof = build_preset(default_preset, base, sys_info, detected)
        return cls(
            language="ru",
            active_profile=prof.name,
            profiles={prof.name: asdict(prof)},
        )

    def current_profile(self) -> ProfileConfig:
        raw = self.profiles.get(self.active_profile)
        if not raw:
            first_key = next(iter(self.profiles))
            self.active_profile = first_key
            raw = self.profiles[first_key]
        valid_fields = set(ProfileConfig.__dataclass_fields__.keys())
        filtered = {k: v for k, v in raw.items() if k in valid_fields}
        if not filtered.get("mesa_icd_path") and raw.get("mesa_icd"):
            filtered["mesa_icd_path"] = str(raw["mesa_icd"])
        return ProfileConfig(**filtered)

    def set_profile(self, prof: ProfileConfig) -> None:
        self.profiles[prof.name] = asdict(prof)
        self.active_profile = prof.name

    def save(self) -> None:
        CONFIG_DIR.mkdir(parents=True, exist_ok=True)
        CONFIG_FILE.write_text(
            json.dumps(asdict(self), indent=2, ensure_ascii=False),
            encoding="utf-8",
        )
