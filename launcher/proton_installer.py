"""Automatic installer & manager for Custom Proton (proton-writewatch-fast) and Wine prefix."""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

from .config import (
    CUSTOM_PROTON_NAME,
    DATA_DIR,
    PROTON_PATCH_RAW_URL,
    PROTON_RELEASE_API,
    detect_proton_installations,
    has_writewatch_fast_markers,
    is_ntdll_writewatch_patched,
    repo_root,
)

LogFn = Callable[[str], None]


@dataclass
class ProtonStatus:
    custom_dir: Path
    base_dir: Path | None
    installed: bool
    patched: bool
    ntdll_sha256: str
    base_version: str
    source_note: str


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def check_custom_proton_status(base_proton_override: str = "") -> ProtonStatus:
    _, base_protons, custom_dir_str = detect_proton_installations()
    custom_dir = Path(custom_dir_str)
    base_dir = Path(base_proton_override) if base_proton_override and Path(base_proton_override).is_dir() else (
        Path(base_protons[0]) if base_protons else None
    )
    ntdll = custom_dir / "files/lib/wine/x86_64-unix/ntdll.so"
    installed = (custom_dir / "files/bin/wine").is_file() and ntdll.is_file()
    patched = is_ntdll_writewatch_patched(custom_dir) if installed else False
    digest = sha256_file(ntdll)[:16] if installed else ""

    base_ver = ""
    ver_file = (custom_dir if installed else base_dir)
    if ver_file and (ver_file / "version").is_file():
        base_ver = (ver_file / "version").read_text(errors="ignore").strip()

    note = ""
    marker = custom_dir / ".proton-writewatch-fast.json"
    if marker.is_file():
        try:
            meta = json.loads(marker.read_text(encoding="utf-8"))
            note = meta.get("source", "")
        except Exception:
            pass
    elif patched:
        note = "symbols verified (ww_rwlock + ww_ranges)"

    return ProtonStatus(
        custom_dir=custom_dir,
        base_dir=base_dir,
        installed=installed,
        patched=patched,
        ntdll_sha256=digest,
        base_version=base_ver,
        source_note=note,
    )


def find_local_patched_ntdll(base_proton: Path | None) -> tuple[Path | None, str]:
    """Search known local locations for an already-built patched `ntdll.so` (preferring staged-v3-ww-views)."""
    candidates: list[tuple[Path, str]] = [
        (repo_root().parent / "wine-fast-build/staged-v3-ww-views/ntdll.so", "local wine-fast-build (staged-v3-ww-views)"),
        (Path("/mnt/d_drive/wine-fast-build/staged-v3-ww-views/ntdll.so"), "local wine-fast-build (staged-v3-ww-views)"),
        (repo_root().parent / "wine-fast-build/staged-v2/ntdll.so", "local wine-fast-build (staged-v2)"),
        (repo_root().parent / "wine-fast-build/build-v3-ww-views/dlls/ntdll/ntdll.so", "local wine-fast-build (build-v3-ww-views)"),
        (DATA_DIR / "ntdll-writewatch-fast.so", "launcher cache"),
        (repo_root().parent / "wine-fast-build/build/dlls/ntdll/ntdll.so", "local wine-fast-build"),
        (repo_root().parent / "proton-writewatch-fast/ntdll.so", "local proton-writewatch-fast"),
    ]
    if base_proton:
        unix_dir = base_proton / "files/lib/wine/x86_64-unix"
        candidates.append((unix_dir / "ntdll.so.custom", f"{base_proton.name} (ntdll.so.custom)"))
        candidates.append((unix_dir / "ntdll.so", f"{base_proton.name} (already patched)"))

    for cand, label in candidates:
        if cand.is_file():
            try:
                data = cand.read_bytes()
                if has_writewatch_fast_markers(data):
                    return cand, label
            except OSError:
                pass
    return None, ""


def find_local_patched_wineserver() -> tuple[Path | None, str]:
    """Search known local locations for the patched RB-tree `wineserver` (preferring staged-v3-ww-views)."""
    candidates: list[tuple[Path, str]] = [
        (repo_root().parent / "wine-fast-build/staged-v3-ww-views/wineserver", "local wine-fast-build (staged-v3-ww-views RB-tree)"),
        (Path("/mnt/d_drive/wine-fast-build/staged-v3-ww-views/wineserver"), "local wine-fast-build (staged-v3-ww-views RB-tree)"),
        (repo_root().parent / "wine-fast-build/staged-v2/wineserver", "local wine-fast-build (staged-v2 RB-tree)"),
        (repo_root().parent / "wine-fast-build/build-v3-ww-views/server/wineserver", "local wine-fast-build (build-v3-ww-views RB-tree)"),
    ]
    for cand, label in candidates:
        if cand.is_file():
            return cand, label
    return None, ""


def find_local_patch_file() -> Path | None:
    for cand in [
        repo_root().parent / "wine-fast-build/staged-v3-ww-views/proton-writewatch-fast-v3-ww-views.patch",
        Path("/mnt/d_drive/wine-fast-build/staged-v3-ww-views/proton-writewatch-fast-v3-ww-views.patch"),
        repo_root().parent / "proton-writewatch-fast/proton-writewatch-fast.patch",
        repo_root().parent / "wine-fast-build/proton-writewatch-fast.patch",
        DATA_DIR / "proton-writewatch-fast.patch",
    ]:
        if cand.is_file():
            return cand
    return None


def try_download_prebuilt_ntdll(dest: Path, log: LogFn) -> bool:
    """Attempt to download a prebuilt `ntdll.so` from GitHub Releases of proton-writewatch-fast."""
    log(f"[Proton] Проверяю готовые релизы на GitHub ({PROTON_RELEASE_API})...")
    req = urllib.request.Request(PROTON_RELEASE_API, headers={"User-Agent": "VIctory-Linux-Launcher/1.0"})
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            data = json.loads(resp.read().decode("utf-8"))
        for asset in data.get("assets", []):
            name = asset.get("name", "")
            url = asset.get("browser_download_url", "")
            if name.endswith("ntdll.so") and url:
                log(f"[Proton] Скачиваю готовый {name}...")
                dl_req = urllib.request.Request(url, headers={"User-Agent": "VIctory-Linux-Launcher/1.0"})
                with urllib.request.urlopen(dl_req, timeout=60) as dl:
                    raw = dl.read()
                if has_writewatch_fast_markers(raw):
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    dest.write_bytes(raw)
                    os.chmod(dest, 0o755)
                    log(f"[Proton] Готовый ntdll.so загружен ({len(raw) / (1024*1024):.1f} MiB) ✔")
                    return True
                log("[Proton] Загруженный файл не содержит символов патча — пропускаю.")
    except (urllib.error.URLError, TimeoutError, json.JSONDecodeError, OSError) as e:
        log(f"[Proton] Готовый бинарный релиз недоступен ({e}), перейду к сборке из исходников.")
    return False


def _run_stream(cmd: list[str], cwd: Path | None, log: LogFn) -> int:
    log("$ " + " ".join(cmd))
    proc = subprocess.Popen(
        cmd,
        cwd=str(cwd) if cwd else None,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        errors="replace",
    )
    assert proc.stdout is not None
    for line in proc.stdout:
        log(line.rstrip())
    return proc.wait()


def build_ntdll_from_source(dest: Path, log: LogFn) -> bool:
    """Clone ValveSoftware/wine (experimental_11.0), apply proton-writewatch-fast.patch, build ntdll.so."""
    for tool in ["git", "make", "gcc"]:
        if shutil.which(tool) is None:
            log(f"[ERROR] Для сборки из исходников не найден инструмент `{tool}`.")
            return False

    patch_path = find_local_patch_file()
    with tempfile.TemporaryDirectory(prefix="victory-proton-build-") as tmp_str:
        tmp = Path(tmp_str)
        if patch_path is None:
            patch_path = tmp / "proton-writewatch-fast.patch"
            log(f"[Proton] Скачиваю патч {PROTON_PATCH_RAW_URL}...")
            try:
                req = urllib.request.Request(PROTON_PATCH_RAW_URL, headers={"User-Agent": "VIctory-Linux-Launcher/1.0"})
                with urllib.request.urlopen(req, timeout=30) as resp:
                    patch_path.write_bytes(resp.read())
            except Exception as e:
                log(f"[ERROR] Не удалось скачать патч: {e}")
                return False
        else:
            log(f"[Proton] Использую локальный патч: {patch_path}")

        src_dir = tmp / "wine-src"
        build_dir = tmp / "wine-build"
        build_dir.mkdir(parents=True, exist_ok=True)

        log("[Proton] Клонирую ValveSoftware/wine (ветка experimental_11.0, --depth 1)...")
        rc = _run_stream(
            ["git", "clone", "--depth", "1", "-b", "experimental_11.0", "https://github.com/ValveSoftware/wine.git", str(src_dir)],
            None,
            log,
        )
        if rc != 0:
            log("[ERROR] git clone завершился с ошибкой.")
            return False

        log("[Proton] Применяю proton-writewatch-fast.patch...")
        rc = _run_stream(["git", "-C", str(src_dir), "apply", str(patch_path)], None, log)
        if rc != 0:
            log("[ERROR] Не удалось применить патч (возможно, обновилась ветка upstream Wine).")
            return False

        log("[Proton] Конфигурирую Wine (минимальный набор для dlls/ntdll/ntdll.so)...")
        rc = _run_stream(
            [
                str(src_dir / "configure"),
                "--enable-archs=i386,x86_64",
                "--with-vulkan",
                "--with-x",
                "--without-gstreamer",
                "--without-ffmpeg",
                "--without-freetype",
            ],
            build_dir,
            log,
        )
        if rc != 0:
            log("[ERROR] configure завершился с ошибкой. Проверьте наличие заголовков (gcc, flex, bison, libx11-dev, vulkan-headers).")
            return False

        jobs = str(os.cpu_count() or 4)
        log(f"[Proton] Собираю dlls/ntdll/ntdll.so (-j{jobs})...")
        rc = _run_stream(["make", f"-j{jobs}", "dlls/ntdll/ntdll.so"], build_dir, log)
        built = build_dir / "dlls/ntdll/ntdll.so"
        if rc != 0 or not built.is_file():
            log("[ERROR] Сборка ntdll.so не удалась.")
            return False

        raw = built.read_bytes()
        if not has_writewatch_fast_markers(raw):
            log("[ERROR] Собранный ntdll.so не содержит ожидаемых символов proton-writewatch-fast.")
            return False

        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(built, dest)
        os.chmod(dest, 0o755)
        log(f"[Proton] Сборка ntdll.so завершена успешно ({len(raw) / (1024*1024):.1f} MiB) ✔")
        return True


def _write_compatibilitytool_vdf(custom_dir: Path) -> None:
    vdf = f'''"compatibilitytools"
{{
  "compat_tools"
  {{
    "{CUSTOM_PROTON_NAME}"
    {{
      "install_path" "."
      "display_name" "{CUSTOM_PROTON_NAME} (VIctory-Linux)"
      "from_oslist"  "windows"
      "to_oslist"    "linux"
    }}
  }}
}}
'''
    (custom_dir / "compatibilitytool.vdf").write_text(vdf, encoding="utf-8")


def install_custom_proton(
    base_proton_path: str,
    mode: str = "auto",  # "auto" | "source" | "file"
    custom_ntdll_file: str = "",
    log: LogFn = print,
) -> tuple[bool, Path]:
    """Create isolated `Proton-VIctory-WriteWatch` in Steam compatibilitytools.d with patched ntdll.so."""
    _, base_protons, custom_dir_str = detect_proton_installations()
    base_dir = Path(base_proton_path) if base_proton_path else (Path(base_protons[0]) if base_protons else None)
    custom_dir = Path(custom_dir_str)

    if not base_dir or not (base_dir / "files/bin/wine").is_file():
        log("[ERROR] Не найден базовый Proton (установите Proton Experimental в Steam).")
        return False, custom_dir

    cached_ntdll = DATA_DIR / "ntdll-writewatch-fast.so"
    source_label = ""

    if mode == "file":
        src_ntdll = Path(custom_ntdll_file)
        if not src_ntdll.is_file():
            log(f"[ERROR] Указанный ntdll.so не найден: {src_ntdll}")
            return False, custom_dir
        raw = src_ntdll.read_bytes()
        if not has_writewatch_fast_markers(raw):
            log("[WARN] Внимание: выбранный ntdll.so не содержит маркеров proton-writewatch-fast (возможно, обычный).")
        cached_ntdll.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src_ntdll, cached_ntdll)
        source_label = f"custom file ({src_ntdll})"
    elif mode == "source":
        if not build_ntdll_from_source(cached_ntdll, log):
            return False, custom_dir
        source_label = "built from ValveSoftware/wine + proton-writewatch-fast.patch"
    else:
        # Auto mode: local patched -> GitHub release -> source build
        local, label = find_local_patched_ntdll(base_dir)
        if local is not None:
            log(f"[Proton] Найден готовый патченный ntdll.so ({label}): {local}")
            cached_ntdll.parent.mkdir(parents=True, exist_ok=True)
            if local.resolve() != cached_ntdll.resolve():
                shutil.copy2(local, cached_ntdll)
            source_label = label
        elif try_download_prebuilt_ntdll(cached_ntdll, log):
            source_label = "GitHub Release (proton-writewatch-fast)"
        else:
            if not build_ntdll_from_source(cached_ntdll, log):
                return False, custom_dir
            source_label = "built from ValveSoftware/wine + proton-writewatch-fast.patch"

    # Copy base Proton into isolated custom tool dir using CoW reflinks when supported (instant on btrfs/xfs).
    log(f"[Proton] Создаю изолированный {CUSTOM_PROTON_NAME} из {base_dir.name}...")
    custom_dir.parent.mkdir(parents=True, exist_ok=True)
    if custom_dir.exists():
        log("[Proton] Обновляю существующую установку Proton-VIctory-WriteWatch...")
        shutil.rmtree(custom_dir)

    rc = _run_stream(["cp", "-a", "--reflink=auto", str(base_dir), str(custom_dir)], None, log)
    if rc != 0:
        log("[ERROR] Ошибка копирования базового Proton.")
        return False, custom_dir

    target_ntdll = custom_dir / "files/lib/wine/x86_64-unix/ntdll.so"
    backup_ntdll = custom_dir / "files/lib/wine/x86_64-unix/ntdll.so.orig"
    if target_ntdll.is_file() and not backup_ntdll.is_file():
        # If base Proton had ntdll.so.bak, preserve stock backup too
        base_bak = base_dir / "files/lib/wine/x86_64-unix/ntdll.so.bak"
        if base_bak.is_file():
            shutil.copy2(base_bak, backup_ntdll)
        else:
            shutil.copy2(target_ntdll, backup_ntdll)

    shutil.copy2(cached_ntdll, target_ntdll)
    os.chmod(target_ntdll, 0o755)

    # Also install staged RB-tree wineserver (backing up stock wineserver.bak) when available.
    ws_source_label = ""
    ws_sha256 = ""
    local_ws, ws_label = find_local_patched_wineserver()
    if local_ws is not None:
        target_ws = custom_dir / "files/bin/wineserver"
        backup_ws = custom_dir / "files/bin/wineserver.bak"
        if target_ws.is_file() and not backup_ws.is_file():
            base_ws_bak = base_dir / "files/bin/wineserver.bak"
            if base_ws_bak.is_file():
                shutil.copy2(base_ws_bak, backup_ws)
            else:
                shutil.copy2(target_ws, backup_ws)
        shutil.copy2(local_ws, target_ws)
        os.chmod(target_ws, 0o755)
        ws_source_label = ws_label
        ws_sha256 = sha256_file(target_ws)
        log(f"[Proton] Установлен RB-tree wineserver ({ws_label}, backup: wineserver.bak) ✔")

    _write_compatibilitytool_vdf(custom_dir)

    meta = {
        "name": CUSTOM_PROTON_NAME,
        "installed_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "base_proton": str(base_dir),
        "source": source_label,
        "ntdll_sha256": sha256_file(target_ntdll),
        "ntdll_size": target_ntdll.stat().st_size,
        "wineserver_source": ws_source_label,
        "wineserver_sha256": ws_sha256,
    }
    (custom_dir / ".proton-writewatch-fast.json").write_text(json.dumps(meta, indent=2), encoding="utf-8")

    log(f"[Proton] ✅ {CUSTOM_PROTON_NAME} успешно установлен в {custom_dir}")
    log(f"[Proton]    ntdll.so SHA256: {meta['ntdll_sha256'][:16]}... ({source_label})")
    return True, custom_dir


def _is_vkd3d_debug_build(build_dir: Path) -> bool:
    """Return True if a meson vkd3d-proton build directory is an unoptimized (-O0 / debug) build."""
    opts_file = build_dir / "meson-info/intro-buildoptions.json"
    if not opts_file.is_file():
        return False
    try:
        opts = {o.get("name"): o.get("value") for o in json.loads(opts_file.read_text(encoding="utf-8"))}
        return opts.get("buildtype") == "debug" or str(opts.get("optimization")) == "0"
    except Exception:
        return False


def proton_dll_paths(proton_dir: str | Path) -> list[str]:
    """Return existing Wine DLL search directories inside a Proton distribution."""
    pdir = Path(proton_dir).expanduser()
    rels = [
        "files/lib/vkd3d/x86_64-windows",
        "files/lib/vkd3d",
        "files/lib/wine/vkd3d-proton/x86_64-windows",
        "files/lib/wine/dxvk/x86_64-windows",
        "files/lib/wine/x86_64-windows",
        "files/lib64/wine/vkd3d-proton",
        "files/lib64/wine/dxvk",
        "files/lib64/wine/x86_64-windows",
    ]
    out: list[str] = []
    for rel in rels:
        cand = pdir / rel
        if cand.is_dir():
            out.append(str(cand))
    return out


def prefix_needs_repair(prefix_dir: str | Path) -> bool:
    """Return True if a Wine prefix is uninitialized or missing required vkd3d/d3d12/dxgi DLLs."""
    sys32 = Path(prefix_dir).expanduser() / "drive_c/windows/system32"
    if not sys32.is_dir():
        return True
    required = ("d3d12.dll", "d3d12core.dll", "dxgi.dll", "libvkd3d-1.dll", "vcruntime140.dll")
    for name in required:
        p = sys32 / name
        if not p.is_file() or p.stat().st_size == 0:
            return True
    return False


def init_or_repair_prefix(
    proton_dir: str,
    prefix_dir: str,
    vkd3d_override_dir: str = "",
    log: LogFn = print,
) -> bool:
    """Initialize Wine prefix via the chosen Proton and ensure Release vkd3d-proton & libvkd3d DLLs are installed."""
    pdir = Path(proton_dir)
    wine = pdir / "files/bin/wine"
    wineserver = pdir / "files/bin/wineserver"
    if not wine.is_file():
        log(f"[ERROR] Не найден wine в {pdir}")
        return False

    pfx = Path(prefix_dir)
    pfx.mkdir(parents=True, exist_ok=True)
    env = os.environ.copy()
    env["WINEPREFIX"] = str(pfx)
    env["WINEDEBUG"] = "-all"
    dll_paths = proton_dll_paths(pdir)
    if dll_paths:
        prev = env.get("WINEDLLPATH", "")
        env["WINEDLLPATH"] = ":".join(dll_paths + ([prev] if prev else []))

    if not (pfx / "drive_c/windows/system32").is_dir():
        log(f"[Prefix] Инициализирую новый Wine-префикс: {pfx}...")
        proc = subprocess.run([str(wine), "wineboot", "-u"], env=env, capture_output=True, text=True)
        if proc.returncode != 0:
            log(f"[WARN] wineboot вернул код {proc.returncode}: {proc.stderr.strip()}")
        subprocess.run([str(wineserver), "-w"], env=env, capture_output=True)

    sys32 = pfx / "drive_c/windows/system32"
    if not sys32.is_dir():
        log("[ERROR] Не удалось создать drive_c/windows/system32 в префиксе.")
        return False

    # Copy Proton's libvkd3d-*.dll (required by wined3d.dll -> d3dcompiler_47.dll; wineboot -u
    # skips default_pfx's broken relative symlinks to libvkd3d-1.dll -> exit code 53 STATUS_DLL_NOT_FOUND).
    copied_vkd3d: list[str] = []
    for rel, dest_dir in [
        ("files/lib/vkd3d/x86_64-windows", sys32),
        ("files/lib/vkd3d/i386-windows", pfx / "drive_c/windows/syswow64"),
    ]:
        src_dir = pdir / rel
        if src_dir.is_dir() and dest_dir.is_dir():
            for dll_name in ("libvkd3d-1.dll", "libvkd3d-shader-1.dll", "libvkd3d-utils-1.dll"):
                src = src_dir / dll_name
                if src.is_file():
                    dst = dest_dir / dll_name
                    if dst.is_symlink():
                        dst.unlink()
                    shutil.copy2(src, dst)
                    if dest_dir == sys32:
                        copied_vkd3d.append(dll_name)
    if copied_vkd3d:
        log(f"[Prefix] Установлены {', '.join(copied_vkd3d)} из {pdir.name} ✔")

    # Ensure vcruntime140 DLLs exist in system32 for victory.exe
    for rel in ["files/lib/wine/x86_64-windows", "files/lib64/wine/x86_64-windows"]:
        src_dir = pdir / rel
        if src_dir.is_dir():
            for dll_name in ("vcruntime140.dll", "vcruntime140_1.dll"):
                src = src_dir / dll_name
                dst = sys32 / dll_name
                if src.is_file() and (not dst.is_file() or dst.is_symlink()):
                    if dst.is_symlink():
                        dst.unlink()
                    shutil.copy2(src, dst)
            break

    # Find best Release (-O3) vkd3d-proton DLLs: prefer build-rel-latest, never install -O0 debug builds.
    dll_sources: list[tuple[Path, Path, str]] = []
    if vkd3d_override_dir:
        vd = Path(vkd3d_override_dir)
        candidates: list[tuple[Path, Path, Path | None, str]] = [
            (vd / "build-rel-latest/libs/d3d12/d3d12.dll", vd / "build-rel-latest/libs/d3d12core/d3d12core.dll", vd / "build-rel-latest", "build-rel-latest"),
            (vd / "build-rel-71cae09/libs/d3d12/d3d12.dll", vd / "build-rel-71cae09/libs/d3d12core/d3d12core.dll", vd / "build-rel-71cae09", "build-rel-71cae09"),
            (vd / "libs/d3d12/d3d12.dll", vd / "libs/d3d12core/d3d12core.dll", vd, vd.name),
            (vd / "x64/d3d12.dll", vd / "x64/d3d12core.dll", None, "x64"),
            (vd / "d3d12.dll", vd / "d3d12core.dll", None, vd.name),
            (vd / "build/libs/d3d12/d3d12.dll", vd / "build/libs/d3d12core/d3d12core.dll", vd / "build", "build"),
        ]
        for d12, core, bdir, tag in candidates:
            if d12.is_file() and core.is_file():
                if bdir is not None and _is_vkd3d_debug_build(bdir):
                    log(f"[Prefix] Пропускаю -O0 debug сборку vkd3d-proton ({bdir}).")
                    continue
                dll_sources.append((d12, core, f"custom Release vkd3d-proton ({vd}/{tag})"))
                break

    # Bundled Proton vkd3d-proton + dxgi
    for rel in [
        "files/lib/wine/vkd3d-proton/x86_64-windows",
        "files/lib64/wine/vkd3d-proton",
    ]:
        cand = pdir / rel
        if (cand / "d3d12.dll").is_file() and (cand / "d3d12core.dll").is_file():
            dll_sources.append((cand / "d3d12.dll", cand / "d3d12core.dll", f"bundled {pdir.name}"))
            break

    if dll_sources:
        d12_src, core_src, label = dll_sources[0]
        for src in [d12_src, core_src]:
            dst = sys32 / src.name
            if dst.is_file() and not (sys32 / f"{src.name}.orig").is_file():
                shutil.copy2(dst, sys32 / f"{src.name}.orig")
            shutil.copy2(src, dst)
        log(f"[Prefix] Установлены d3d12.dll и d3d12core.dll ({label}) ✔")

    # Ensure dxgi.dll (DXVK) is present in system32 if bundled in Proton
    for rel in ["files/lib/wine/dxvk/x86_64-windows", "files/lib64/wine/dxvk"]:
        dxgi_src = pdir / rel / "dxgi.dll"
        if dxgi_src.is_file():
            dst = sys32 / "dxgi.dll"
            if not dst.is_file() or dst.stat().st_size < 1_000_000:
                shutil.copy2(dxgi_src, dst)
                log(f"[Prefix] Установлен DXVK dxgi.dll из {pdir.name} ✔")
            break

    log(f"[Prefix] ✅ Префикс готов: {pfx}")
    return True


def install_desktop_entry(log: LogFn = print) -> Path:
    """Create a `.desktop` application shortcut in `~/.local/share/applications/`."""
    apps_dir = Path.home() / ".local/share/applications"
    apps_dir.mkdir(parents=True, exist_ok=True)
    root = repo_root().resolve()
    launcher_bin = root / "victory-launcher"
    desktop_file = apps_dir / "victory-linux-launcher.desktop"
    content = f"""[Desktop Entry]
Type=Application
Name=VIctory-Linux Launcher
Comment=Launch Xbox Series titles on Linux with Custom Proton (proton-writewatch-fast)
Exec="{launcher_bin}"
Path={root}
Icon=applications-games
Terminal=false
Categories=Game;Utility;
"""
    desktop_file.write_text(content, encoding="utf-8")
    os.chmod(desktop_file, 0o755)
    log(f"[Desktop] Ярлык создан: {desktop_file} ✔")
    return desktop_file


def install_bin_symlink(log: LogFn = print) -> Path:
    """Create a `~/.local/bin/victory-launcher` symlink pointing to the resolved launcher script."""
    bin_dir = Path.home() / ".local/bin"
    bin_dir.mkdir(parents=True, exist_ok=True)
    target = repo_root().resolve() / "victory-launcher"
    link_path = bin_dir / "victory-launcher"
    if link_path.exists() or link_path.is_symlink():
        link_path.unlink()
    link_path.symlink_to(target)
    log(f"[Bin] Симлинк создан: {link_path} -> {target} ✔")
    return link_path
