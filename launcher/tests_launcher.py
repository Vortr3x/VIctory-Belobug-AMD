"""Unit tests for VIctory-Linux Launcher (config, presets, runner, Proton status)."""

from __future__ import annotations

import unittest
from pathlib import Path

from launcher.config import (
    ProfileConfig,
    SystemInfo,
    build_preset,
    linux_to_wine_path,
    wine_to_linux_path,
)
from launcher.runner import build_env, build_launch_spec, parse_resolution


class LauncherTests(unittest.TestCase):
    def test_wine_path_round_trip(self) -> None:
        self.assertEqual(linux_to_wine_path("/mnt/d_drive/GTA 6/game.exe"), r"Z:\mnt\d_drive\GTA 6\game.exe")
        self.assertEqual(wine_to_linux_path(r"Z:\mnt\d_drive\GTA 6\game.exe"), "/mnt/d_drive/GTA 6/game.exe")
        self.assertEqual(linux_to_wine_path(r"C:\already\wine.exe"), r"C:\already\wine.exe")

    def test_compute_wait_never_drops_below_5000ms(self) -> None:
        cfg = ProfileConfig(compute_wait_ms=100, cache_dir="/tmp/v_test_cache", data_dir="/tmp/v_test_data")
        env = build_env(cfg)
        self.assertEqual(env["VICTORY_COMPUTE_WAIT_MS"], "5000")

    def test_winedllpath_and_manifest_case_insensitivity(self) -> None:
        import tempfile
        from launcher.config import validate_game_dump
        from launcher.proton_installer import prefix_needs_repair

        with tempfile.TemporaryDirectory() as td:
            p = Path(td)
            (p / "files/lib/vkd3d/x86_64-windows").mkdir(parents=True)
            cfg = ProfileConfig(proton_path=str(p), cache_dir=td, data_dir=td)
            env = build_env(cfg)
            self.assertIn("files/lib/vkd3d/x86_64-windows", env["WINEDLLPATH"])

            # Empty prefix needs repair (prevents exit code 53 STATUS_DLL_NOT_FOUND)
            self.assertTrue(prefix_needs_repair(p / "pfx"))

            # Capital-C MicrosoftGame.Config recognized
            dump = p / "dump"
            dump.mkdir()
            exe = dump / "game_scarlett_master.exe"
            exe.write_bytes(b"MZ" + b"\0" * 1024)
            (dump / "MicrosoftGame.Config").write_text("<Game/>", encoding="utf-8")
            ok, msg = validate_game_dump(str(exe), lang="en")
            self.assertTrue(ok)
            self.assertIn("MicrosoftGame.Config OK", msg)

    def test_presets_apply_expected_profiles(self) -> None:
        sys_info = SystemInfo(monitor_w=2560, monitor_h=1440, has_gamescope=True, vram_mib=8176)
        base = ProfileConfig(game_exe="/tmp/game.exe", victory_exe="/tmp/victory.exe")
        paths = {"victory_release": "/tmp/rel/victory.exe", "victory_diag": "/tmp/diag/victory.exe"}

        bal = build_preset("balanced_8g", base, sys_info, paths)
        self.assertEqual(bal.console_profile, "series-s")
        self.assertEqual(bal.output_resolution, "1280x720")
        self.assertTrue(bal.use_gamescope)
        self.assertEqual((bal.gamescope_out_w, bal.gamescope_out_h), (2560, 1440))

        safe = build_preset("safe_low_vram", base, sys_info, paths)
        self.assertEqual(safe.console_profile, "series-s")
        self.assertFalse(safe.port_descriptors)

        diag = build_preset("diagnostics", base, sys_info, paths)
        self.assertEqual(diag.victory_exe, "/tmp/diag/victory.exe")
        self.assertTrue(diag.use_diag_build)

    def test_launch_spec_gamescope_and_custom_env_override(self) -> None:
        cfg = ProfileConfig(
            game_exe="/tmp/game_scarlett_master.exe",
            victory_exe="/tmp/victory.exe",
            cache_dir="/tmp/v_test_cache",
            data_dir="/tmp/v_test_data",
            wine_prefix="/tmp/v_test_pfx",
            proton_path="/tmp/proton",
            console_profile="series-s",
            output_resolution="1280x720",
            use_gamescope=True,
            gamescope_out_w=2560,
            gamescope_out_h=1440,
            gamescope_filter="fsr",
            gamescope_sharpness=6,
            use_gamemode=False,
            custom_env=[
                {"key": "VICTORY_EARLY_DEPTH", "value": "0", "enabled": True},
                {"key": "IGNORED_VAR", "value": "1", "enabled": False},
            ],
        )
        spec = build_launch_spec(cfg, action="run")
        self.assertEqual(spec.env_overrides["VICTORY_EARLY_DEPTH"], "0")
        self.assertNotIn("IGNORED_VAR", spec.env_overrides)
        self.assertIn("--console", spec.argv)
        self.assertIn("series-s", spec.argv)
        self.assertEqual(parse_resolution("1664x936"), (1664, 936))
        self.assertEqual(spec.cwd, Path("/tmp/v_test_cache"))

    def test_wave4_and_unified_memory_env_switches(self) -> None:
        cfg = ProfileConfig(
            cache_dir="/tmp/v_test_cache",
            data_dir="/tmp/v_test_data",
            um_mode="auto",
            um_vram_mb=4096,
            port_private=True,
            pipeline_book=True,
            ambient_specular=True,
            ambient_title_normals=True,
            ambient_air="1.5",
            use_mesa_icd=False,
        )
        env = build_env(cfg)
        self.assertEqual(env["VICTORY_UM"], "auto")
        self.assertEqual(env["VICTORY_UM_VRAM_MB"], "4096")
        self.assertEqual(env["VICTORY_PORT_PRIVATE"], "1")
        self.assertEqual(env["VICTORY_PIPELINE_BOOK"], "1")
        self.assertEqual(env["VICTORY_DUAL_SOURCE"], "1")
        self.assertEqual(env["VICTORY_SAMPLER_ORDER"], "1")
        self.assertEqual(env["VICTORY_TWIN_EXACT"], "1")
        self.assertEqual(env["VICTORY_INDIRECT_REST"], "0")
        self.assertEqual(env["VICTORY_AMBIENT_SPECULAR"], "1,0")
        self.assertEqual(env["VICTORY_AMBIENT_NORMALS"], "title")
        self.assertEqual(env["VICTORY_AMBIENT_CAMERA"], "title")
        self.assertEqual(env["VICTORY_PC_HOLES"], "1")
        self.assertEqual(env["VICTORY_TEXTURES_IN_PC"], "1")
        self.assertEqual(env["VICTORY_OVER_CAP_RELAX"], "1")
        self.assertEqual(env["VICTORY_SEND_AVX2"], "1")
        self.assertEqual(env["VICTORY_CARD_WINDOWS_DIRECT"], "1")
        self.assertEqual(env["VICTORY_WC_KEEP_STORES"], "1")
        self.assertEqual(env["VICTORY_WATCH_FAST"], "1")
        self.assertEqual(env["VICTORY_COMMIT_BACKOFF"], "1")
        self.assertEqual(env["GLIBC_TUNABLES"], "glibc.pthread.rseq=0")
        self.assertNotIn("VK_DRIVER_FILES", env)
        self.assertNotIn("RADV_PERFTEST", env)


if __name__ == "__main__":
    unittest.main()
