"""Command-line and environment builder for launching VIctory-Linux via Custom Proton."""

from __future__ import annotations

import os
import shlex
import shutil
import subprocess
from dataclasses import dataclass
from pathlib import Path

from .config import ProfileConfig, detect_mesa_icd, linux_to_wine_path
from .proton_installer import proton_dll_paths


@dataclass
class LaunchSpec:
    argv: list[str]
    env_overrides: dict[str, str]
    cwd: Path

    def full_env(self) -> dict[str, str]:
        env = os.environ.copy()
        env.update(self.env_overrides)
        return env

    def shell_preview(self) -> str:
        parts = [f"{k}={shlex.quote(v)}" for k, v in sorted(self.env_overrides.items())]
        parts.extend(shlex.quote(a) for a in self.argv)
        return " \\\n  ".join(parts)


def parse_resolution(spec: str) -> tuple[int, int]:
    """Parse `<w>x<h>` string, falling back to 1280x720."""
    s = spec.strip().lower()
    if "x" in s:
        a, b = s.split("x", 1)
        try:
            return int(a), int(b)
        except ValueError:
            pass
    return 1280, 720


def build_env(cfg: ProfileConfig) -> dict[str, str]:
    """Build complete Wine + Proton + vkd3d-proton + RADV + VIctory environment overrides."""
    env: dict[str, str] = {}

    # Wine / Proton core
    if cfg.glibc_disable_rseq:
        env["GLIBC_TUNABLES"] = "glibc.pthread.rseq=0"
    if cfg.wine_prefix.strip():
        env["WINEPREFIX"] = str(Path(cfg.wine_prefix).expanduser())
    if cfg.winedebug.strip():
        env["WINEDEBUG"] = cfg.winedebug.strip()
    if cfg.winedlloverrides.strip():
        env["WINEDLLOVERRIDES"] = cfg.winedlloverrides.strip()
    if cfg.proton_no_esync:
        env["PROTON_NO_ESYNC"] = "1"
    if cfg.proton_no_fsync:
        env["PROTON_NO_FSYNC"] = "1"
    if cfg.proton_path.strip():
        dll_paths = proton_dll_paths(cfg.proton_path.strip())
        if dll_paths:
            prev = os.environ.get("WINEDLLPATH", "").strip()
            env["WINEDLLPATH"] = ":".join(dll_paths + ([prev] if prev else []))

    # vkd3d-proton & Mesa RADV (local patched Mesa ICD for Unified Memory; never force nosam)
    if cfg.use_mesa_icd:
        icd_path = cfg.mesa_icd_path.strip() or detect_mesa_icd()
        if icd_path and Path(icd_path).expanduser().is_file():
            env["VK_DRIVER_FILES"] = str(Path(icd_path).expanduser())
    if cfg.vkd3d_config.strip():
        env["VKD3D_CONFIG"] = cfg.vkd3d_config.strip()
    if cfg.radv_perftest.strip():
        env["RADV_PERFTEST"] = cfg.radv_perftest.strip()

    # VIctory paths (converted to Wine Z:\... paths so no manual victory.toml is required)
    if cfg.game_exe.strip():
        game_dir = Path(cfg.game_exe).expanduser().parent
        env["VICTORY_GAME_DIR"] = linux_to_wine_path(game_dir)
    if cfg.cache_dir.strip():
        Path(cfg.cache_dir).expanduser().mkdir(parents=True, exist_ok=True)
        env["VICTORY_CACHE_DIR"] = linux_to_wine_path(cfg.cache_dir)
    if cfg.data_dir.strip():
        Path(cfg.data_dir).expanduser().mkdir(parents=True, exist_ok=True)
        env["VICTORY_DATA_DIR"] = linux_to_wine_path(cfg.data_dir)
    if cfg.fidelityfx_dir.strip():
        env["VICTORY_FIDELITYFX_DIR"] = linux_to_wine_path(cfg.fidelityfx_dir)

    # Resolution & internal upscaling
    if cfg.fsr_4k and cfg.fsr_4k != "0":
        env["VICTORY_FSR_4K"] = cfg.fsr_4k
    else:
        if cfg.output_resolution:
            env["VICTORY_OUTPUT"] = cfg.output_resolution
        if cfg.render_scale and cfg.render_scale != "auto":
            env["VICTORY_RENDER_SCALE"] = cfg.render_scale
        if cfg.upscaler and cfg.upscaler != "auto":
            env["VICTORY_UPSCALER"] = cfg.upscaler

    # Frame pacing & KBM controls
    if cfg.frame_interval_ms.strip():
        env["VICTORY_FRAME_INTERVAL_MS"] = cfg.frame_interval_ms.strip()
    if cfg.title_fps.strip():
        env["VICTORY_TITLE_FPS"] = cfg.title_fps.strip()
    if cfg.kbm_gta:
        env["VICTORY_KBM_GTA"] = "1"
        if cfg.mouse_sens.strip() and cfg.mouse_sens.strip() != "1.0":
            env["VICTORY_MOUSE_SENS"] = cfg.mouse_sens.strip()
        if cfg.mouse_invert_y:
            env["VICTORY_MOUSE_INVERT_Y"] = "1"

    # Wave 1 / 2 / 3 switches
    env["VICTORY_EARLY_DEPTH"] = "1" if cfg.early_depth else "0"
    env["VICTORY_LINK_MESH"] = "1" if cfg.link_mesh else "0"
    env["VICTORY_CLAMP_ENHANCED"] = "1" if cfg.clamp_enhanced else "0"
    env["VICTORY_MESH_ONE_DIM"] = "1" if cfg.mesh_one_dim else "0"
    env["VICTORY_FETCH_GUARD"] = "1" if cfg.fetch_guard else "0"
    env["VICTORY_FRONT_FAST"] = "1" if cfg.front_fast else "0"
    env["VICTORY_CARD_CPU_HEAP"] = "1" if cfg.card_cpu_heap else "0"
    env["VICTORY_WC_NO_BACK"] = "1" if cfg.wc_no_back else "0"
    if cfg.gpu_readonly_split in ("0", "1"):
        env["VICTORY_GPU_READONLY_SPLIT"] = cfg.gpu_readonly_split
    if cfg.send_changed:
        env["VICTORY_SEND_CHANGED"] = "1"
    env["VICTORY_ROOM_REAL"] = "1" if cfg.room_real else "0"
    env["VICTORY_TEXTURE_ROOM_PERCENT"] = str(cfg.texture_room_percent)
    env["VICTORY_ALLOCATOR_TRIM"] = "1" if cfg.allocator_trim else "0"
    env["VICTORY_PORT_DESCRIPTORS"] = "1" if cfg.port_descriptors else "0"
    env["VICTORY_PORT_GUARD"] = "1" if cfg.port_guard else "0"
    env["VICTORY_PORT_JOURNAL"] = "1" if cfg.port_journal else "0"
    env["VICTORY_FILE_CACHE"] = "1" if cfg.file_cache else "0"
    env["VICTORY_MAP_SAME"] = "1" if cfg.map_same else "0"
    env["VICTORY_LIBRARY"] = "1" if cfg.library_cache else "0"
    env["VICTORY_LIBRARY_STORE_LATER"] = "1" if cfg.library_store_later else "0"
    env["VICTORY_PIPELINE_LOWEST"] = "1" if cfg.pipeline_lowest else "0"
    env["VICTORY_DSTORAGE_PRIORITY"] = str(cfg.dstorage_priority)
    env["VICTORY_COMPUTE_WAIT_MS"] = str(max(5000, int(cfg.compute_wait_ms)))
    env["VICTORY_COMPUTE_LATE_WAIT_MS"] = str(max(100, int(cfg.compute_late_wait_ms)))
    env["VICTORY_NO_WATCHDOG"] = "1" if cfg.no_watchdog else "0"
    # Phase-3 Tier-2 Unified Memory & opt-in ports / pipeline book
    env["VICTORY_UM"] = cfg.um_mode.strip() or "auto"
    if int(cfg.um_vram_mb) > 0:
        env["VICTORY_UM_VRAM_MB"] = str(int(cfg.um_vram_mb))
    if cfg.port_private:
        env["VICTORY_PORT_PRIVATE"] = "1"
    if cfg.pipeline_book:
        env["VICTORY_PIPELINE_BOOK"] = "1"
    # Wave 4A visuals & 8 GiB texture stack
    env["VICTORY_DUAL_SOURCE"] = "1" if cfg.dual_source else "0"
    env["VICTORY_SAMPLER_ORDER"] = "1" if cfg.sampler_order else "0"
    env["VICTORY_TWIN_EXACT"] = "1" if cfg.twin_exact else "0"
    env["VICTORY_INDIRECT_REST"] = "1" if cfg.indirect_rest else "0"
    env["VICTORY_AMBIENT_SPECULAR"] = "1,0" if cfg.ambient_specular else "0"
    if cfg.ambient_air.strip():
        env["VICTORY_AMBIENT_AIR"] = cfg.ambient_air.strip()
    env["VICTORY_AMBIENT_NORMALS"] = "title" if cfg.ambient_title_normals else "0"
    env["VICTORY_AMBIENT_CAMERA"] = "title" if cfg.ambient_title_normals else "0"
    env["VICTORY_PC_HOLES"] = "1" if cfg.pc_holes else "0"
    env["VICTORY_TEXTURES_IN_PC"] = "1" if cfg.textures_in_pc else "0"
    env["VICTORY_OVER_CAP_RELAX"] = "1" if cfg.over_cap_relax else "0"
    # Wave 4B watch / shadow / copy-prep / commit backoff
    env["VICTORY_SEND_AVX2"] = "1" if cfg.send_avx2 else "0"
    env["VICTORY_CARD_WINDOWS_DIRECT"] = "1" if cfg.card_windows_direct else "0"
    env["VICTORY_WC_KEEP_STORES"] = "1" if cfg.wc_keep_stores else "0"
    env["VICTORY_WATCH_FAST"] = "1" if cfg.watch_fast else "0"
    env["VICTORY_COMMIT_BACKOFF"] = "1" if cfg.commit_backoff else "0"
    if cfg.log_level.strip():
        env["VICTORY_LOG"] = cfg.log_level.strip()

    # Custom user env vars (applied last so user overrides always win)
    for item in cfg.custom_env:
        if item.get("enabled", True):
            k = str(item.get("key", "")).strip()
            v = str(item.get("value", ""))
            if k:
                env[k] = v

    return env


def wine_binary(proton_path: str) -> Path:
    return Path(proton_path).expanduser() / "files/bin/wine"


def wineserver_binary(proton_path: str) -> Path:
    return Path(proton_path).expanduser() / "files/bin/wineserver"


def build_launch_spec(cfg: ProfileConfig, action: str = "run") -> LaunchSpec:
    """Build LaunchSpec for `run`, `shaders`, or `warm`."""
    wine = str(wine_binary(cfg.proton_path))
    victory_exe = str(Path(cfg.victory_exe).expanduser())
    env = build_env(cfg)

    # Keep vkd3d-proton.cache inside cache_dir instead of polluting repo root
    cwd = Path(cfg.cache_dir).expanduser() if cfg.cache_dir.strip() else Path(victory_exe).parent
    cwd.mkdir(parents=True, exist_ok=True)

    if action == "shaders":
        jobs = str(max(1, (os.cpu_count() or 4)))
        argv = [wine, victory_exe, "shaders", "--jobs", jobs]
        return LaunchSpec(argv=argv, env_overrides=env, cwd=cwd)

    if action == "warm":
        jobs = str(max(1, (os.cpu_count() or 4) * 2 // 3))
        argv = [wine, victory_exe, "warm", "--used", "--jobs", jobs]
        return LaunchSpec(argv=argv, env_overrides=env, cwd=cwd)

    # Main game launch
    argv: list[str] = []
    if cfg.use_gamemode and shutil.which("gamemoderun"):
        argv.append("gamemoderun")

    if cfg.use_gamescope and shutil.which("gamescope"):
        in_w, in_h = parse_resolution(cfg.output_resolution)
        if cfg.fsr_4k and cfg.fsr_4k != "0":
            in_w, in_h = 3840, 2160
        argv.extend([
            "gamescope",
            "-w", str(in_w),
            "-h", str(in_h),
            "-W", str(max(640, cfg.gamescope_out_w)),
            "-H", str(max(360, cfg.gamescope_out_h)),
            "-F", cfg.gamescope_filter or "fsr",
        ])
        if cfg.gamescope_filter in ("fsr", "nis"):
            argv.extend(["--sharpness", str(max(0, min(20, cfg.gamescope_sharpness)))])
        if cfg.gamescope_fullscreen:
            argv.append("-f")
        else:
            argv.append("-b")
        if cfg.gamescope_fps_limit > 0:
            argv.extend(["-r", str(cfg.gamescope_fps_limit)])
        if cfg.gamescope_vrr:
            argv.append("--adaptive-sync")
        if cfg.use_mangohud and shutil.which("mangohud"):
            argv.append("--mangoapp")
        argv.append("--")
    elif cfg.use_mangohud and shutil.which("mangohud"):
        argv.append("mangohud")

    argv.extend([
        wine,
        victory_exe,
        "run",
        "--execute",
        "--console",
        cfg.console_profile,
        "--unimplemented",
        cfg.unimplemented_policy,
        linux_to_wine_path(cfg.game_exe),
    ])
    if cfg.extra_title_args.strip():
        argv.append("--")
        argv.extend(shlex.split(cfg.extra_title_args))

    return LaunchSpec(argv=argv, env_overrides=env, cwd=cwd)


def stop_wineserver(proton_path: str, wine_prefix: str) -> None:
    ws = wineserver_binary(proton_path)
    if not ws.is_file():
        return
    env = os.environ.copy()
    if wine_prefix.strip():
        env["WINEPREFIX"] = str(Path(wine_prefix).expanduser())
    try:
        subprocess.run([str(ws), "-k"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=5)
    except Exception:
        pass
