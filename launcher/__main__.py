"""Entry point for VIctory-Linux Launcher (GUI + CLI)."""

from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

from .config import LauncherState, auto_detect_paths, detect_system_info, validate_game_dump
from .proton_installer import (
    check_custom_proton_status,
    init_or_repair_prefix,
    install_bin_symlink,
    install_custom_proton,
    install_desktop_entry,
    prefix_needs_repair,
)
from .runner import build_launch_spec, stop_wineserver


def run_cli(args: argparse.Namespace) -> int:
    sys_info = detect_system_info()
    detected = auto_detect_paths()
    state = LauncherState.load(sys_info, detected)
    prof = state.current_profile()

    if args.check:
        st = check_custom_proton_status()
        ok_dump, dump_msg = validate_game_dump(prof.game_exe)
        print(f"CPU:            {sys_info.cpu_model} ({sys_info.cpu_threads}T)")
        print(f"GPU:            {sys_info.gpu_name} ({sys_info.vram_mib} MiB VRAM)")
        print(f"Display:        {sys_info.monitor_w}x{sys_info.monitor_h} @ {sys_info.monitor_hz} Hz")
        print(f"ntsync:         {'OK' if sys_info.has_ntsync else 'missing'}")
        print(f"Wrappers:       gamescope={sys_info.has_gamescope} mangohud={sys_info.has_mangohud} gamemode={sys_info.has_gamemode}")
        print(f"Custom Proton:  {st.custom_dir} (installed={st.installed}, writewatch_patched={st.patched}, sha256={st.ntdll_sha256 or '-'})")
        print(f"Profile:        {prof.name} (console={prof.console_profile}, output={prof.output_resolution}, scale={prof.render_scale})")
        print(f"victory.exe:    {prof.victory_exe}")
        print(f"Game dump:      {prof.game_exe} -> {'OK' if ok_dump else 'MISSING'} ({dump_msg})")
        print(f"Wine prefix:    {prof.wine_prefix}")
        return 0

    if args.install_proton:
        ok, custom_dir = install_custom_proton(
            base_proton_path=args.base_proton or "",
            mode=args.proton_mode,
            custom_ntdll_file=args.ntdll_file or "",
            log=print,
        )
        if not ok:
            return 1
        prof.proton_path = str(custom_dir)
        init_or_repair_prefix(str(custom_dir), prof.wine_prefix, detected.get("vkd3d_dir", ""), log=print)
        state.set_profile(prof)
        state.save()
        return 0

    if args.install_desktop:
        install_desktop_entry(log=print)
        if not args.install_bin:
            return 0

    if args.install_bin:
        install_bin_symlink(log=print)
        return 0

    action = "shaders" if args.shaders else ("warm" if args.warm else "run")
    if args.launch or args.shaders or args.warm:
        if not Path(prof.proton_path, "files/bin/wine").is_file():
            print("[Launcher] Кастомный Proton не установлен — запускаю автоматическую установку...")
            ok, custom_dir = install_custom_proton("", mode="auto", log=print)
            if not ok:
                return 1
            prof.proton_path = str(custom_dir)
            init_or_repair_prefix(str(custom_dir), prof.wine_prefix, detected.get("vkd3d_dir", ""), log=print)
            state.set_profile(prof)
            state.save()
        elif prefix_needs_repair(prof.wine_prefix):
            print("[Launcher] Инициализирую/чиню Wine-префикс (vkd3d-proton, dxgi, libvkd3d-*.dll)...")
            init_or_repair_prefix(prof.proton_path, prof.wine_prefix, detected.get("vkd3d_dir", ""), log=print)
        spec = build_launch_spec(prof, action=action)
        print(spec.shell_preview())
        try:
            return subprocess.call(spec.argv, env=spec.full_env(), cwd=str(spec.cwd))
        except KeyboardInterrupt:
            stop_wineserver(prof.proton_path, prof.wine_prefix)
            return 130

    return -1  # Launch GUI


def main() -> int:
    parser = argparse.ArgumentParser(
        prog="victory-launcher",
        description="VIctory-Linux Launcher — GUI & CLI manager with automatic Custom Proton (proton-writewatch-fast) installation",
    )
    parser.add_argument("--check", action="store_true", help="Print detected hardware, Proton status, and paths")
    parser.add_argument("--install-proton", action="store_true", help="Automatically install/update Proton-VIctory-WriteWatch")
    parser.add_argument("--base-proton", default="", help="Base Proton directory for --install-proton")
    parser.add_argument("--proton-mode", choices=["auto", "source", "file"], default="auto", help="How to acquire patched ntdll.so")
    parser.add_argument("--ntdll-file", default="", help="Path to patched ntdll.so when --proton-mode=file")
    parser.add_argument("--install-desktop", action="store_true", help="Create .desktop menu entry")
    parser.add_argument("--install-bin", action="store_true", help="Create ~/.local/bin/victory-launcher symlink")
    parser.add_argument("--launch", action="store_true", help="Launch the game directly using saved profile")
    parser.add_argument("--shaders", action="store_true", help="Run `victory shaders` offline precompilation")
    parser.add_argument("--warm", action="store_true", help="Run `victory warm --used` pipeline cache warmup")
    args = parser.parse_args()

    rc = run_cli(args)
    if rc != -1:
        return rc

    try:
        from .ui import launch_gui
    except ImportError as e:
        print(
            f"[ERROR] Не удалось загрузить PySide6 для GUI ({e}).\n"
            "Установите PySide6 (например: `sudo pacman -S pyside6` или `pip install PySide6`),\n"
            "либо используйте CLI-режим: `./victory-launcher --check`, `--install-proton`, `--launch`.",
            file=sys.stderr,
        )
        return 1
    return launch_gui()


if __name__ == "__main__":
    raise SystemExit(main())
