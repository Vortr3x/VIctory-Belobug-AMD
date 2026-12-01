"""Modern dark-themed PySide6 (Qt6) GUI for VIctory-Linux Launcher."""

from __future__ import annotations

import os
import re
import signal
import subprocess
import sys
from pathlib import Path

from PySide6.QtCore import QObject, Qt, QThread, Signal
from PySide6.QtGui import QColor, QFont, QTextCharFormat, QTextCursor
from PySide6.QtWidgets import (
    QApplication,
    QCheckBox,
    QComboBox,
    QFileDialog,
    QFormLayout,
    QFrame,
    QGridLayout,
    QGroupBox,
    QHBoxLayout,
    QHeaderView,
    QInputDialog,
    QLabel,
    QLineEdit,
    QMainWindow,
    QMessageBox,
    QPlainTextEdit,
    QProgressBar,
    QPushButton,
    QScrollArea,
    QSlider,
    QSpinBox,
    QTableWidget,
    QTableWidgetItem,
    QTabWidget,
    QVBoxLayout,
    QWidget,
)

from . import __version__
from .config import (
    GAMESCOPE_FILTERS,
    OUTPUT_MODES,
    LauncherState,
    ProfileConfig,
    SystemInfo,
    auto_detect_paths,
    build_preset,
    detect_system_info,
    validate_game_dump,
)
from .proton_installer import (
    check_custom_proton_status,
    init_or_repair_prefix,
    install_custom_proton,
    install_desktop_entry,
)
from .runner import build_launch_spec, stop_wineserver

# ─────────────────────────────────────────────────────────────────────────────
# Translations (RU / EN)
# ─────────────────────────────────────────────────────────────────────────────

TR: dict[str, dict[str, str]] = {
    "ru": {
        "title": "VIctory-Linux Launcher",
        "play": "▶  ЗАПУСТИТЬ ИГРУ",
        "stop": "⏹  ОСТАНОВИТЬ",
        "tab_home": "🏠 Главная",
        "tab_gfx": "🖥 Графика и Апскейл",
        "tab_env": "⚙ Переменные окружения",
        "tab_proton": "🧪 Кастомный Proton",
        "tab_log": "📜 Лог и FPS",
        "presets": "Готовые пресеты",
        "paths": "Пути и автоопределение",
        "game_exe": "Дамп игры (game_scarlett_master.exe):",
        "victory_exe": "Бинарник VIctory (victory.exe):",
        "cache_dir": "Папка кэша (шейдеры / PSO):",
        "data_dir": "Папка данных (сохранения):",
        "wine_prefix": "Wine-префикс (WINEPREFIX):",
        "autodetect": "🔍 Автопоиск",
        "browse": "Обзор...",
        "use_diag": "Использовать diagnostics-сборку (diag/victory.exe)",
        "proton_card": "Статус кастомного Proton (proton-writewatch-fast)",
        "install_proton": "🚀 Установить / Обновить Proton-VIctory-WriteWatch",
        "quick_actions": "Инструменты и обслуживание",
        "btn_shaders": "⚡ Предкомпиляция шейдеров",
        "btn_warm": "🔥 Прогрев пайплайнов (warm --used)",
        "btn_open_cache": "📂 Открыть кэш",
        "btn_open_data": "📂 Открыть сохранения",
        "console_group": "Профиль консоли Xbox Series",
        "console_lbl": "Модель консоли:",
        "unimpl_lbl": "Неизвестные импорты (--unimplemented):",
        "internal_gfx": "Внутреннее разрешение и апскейл игры",
        "out_res": "Выходное разрешение (VICTORY_OUTPUT):",
        "render_scale": "Масштаб рендера (VICTORY_RENDER_SCALE):",
        "upscaler": "Внутренний апскейлер (VICTORY_UPSCALER):",
        "fsr4k": "Режим FSR 4K (Series X + FidelityFX DLL):",
        "ffx_dir": "Папка FidelityFX DLL (опционально):",
        "gamescope_group": "Внешний апскейл Gamescope (FSR / NIS) и оверлеи",
        "use_gamescope": "Запускать через Gamescope (рекомендуется для 720p → 1080p/1440p FSR)",
        "gs_res": "Разрешение вывода Gamescope (W × H):",
        "gs_filter": "Фильтр апскейла (-F):",
        "gs_sharp": "Резкость FSR/NIS (--sharpness):",
        "gs_fs": "Полноэкранный режим (-f)",
        "gs_vrr": "Adaptive Sync / VRR (--adaptive-sync)",
        "gs_fps": "Лимит FPS Gamescope (0 = без лимита):",
        "use_mangohud": "Включить MangoHud (мониторинг FPS/VRAM)",
        "use_gamemode": "Включить Feral GameMode (gamemoderun)",
        "pacing_group": "Фреймпейсинг и управление (Клавиатура + Мышь)",
        "frame_ms": "Интервал кадра ms (VICTORY_FRAME_INTERVAL_MS):",
        "title_fps": "Целевой FPS игры (VICTORY_TITLE_FPS):",
        "kbm_gta": "Управление GTA V на клавиатуре + мыши (VICTORY_KBM_GTA=1)",
        "mouse_sens": "Чувствительность мыши:",
        "mouse_inv": "Инверсия оси Y мыши",
        "env_switches": "Переключатели оптимизаций VIctory-Linux (Wave 1 / 2 / 3)",
        "env_wine": "Параметры Wine / Proton / vkd3d-proton / RADV",
        "env_custom": "Дополнительные переменные окружения (KEY = VALUE)",
        "env_add": "+ Добавить переменную",
        "env_del": "− Удалить выбранную",
        "extra_args": "Аргументы игры (после --):",
        "cmd_preview": "Предпросмотр команды запуска",
        "copy_cmd": "📋 Копировать команду",
        "save_profile": "💾 Сохранить",
        "new_profile": "+ Профиль",
        "del_profile": "🗑",
        "proton_mode": "Источник патченного ntdll.so:",
        "base_proton": "Базовый Proton (Steam):",
        "init_prefix": "🔧 Инициализировать / Починить префикс + vkd3d-proton",
        "install_desktop": "🖥 Создать ярлык в меню приложений (.desktop)",
        "refresh_status": "♻ Обновить статус",
        "log_filter": "Фильтр:",
        "log_clear": "Очистить",
        "log_save": "Сохранить лог...",
        "status_ready": "Готов к запуску",
        "status_running": "Выполняется...",
    },
    "en": {
        "title": "VIctory-Linux Launcher",
        "play": "▶  LAUNCH GAME",
        "stop": "⏹  STOP",
        "tab_home": "🏠 Dashboard",
        "tab_gfx": "🖥 Graphics & Upscaling",
        "tab_env": "⚙ Environment Variables",
        "tab_proton": "🧪 Custom Proton",
        "tab_log": "📜 Live Log & FPS",
        "presets": "Quick Presets",
        "paths": "Paths & Auto-Detection",
        "game_exe": "Game Dump (game_scarlett_master.exe):",
        "victory_exe": "VIctory Binary (victory.exe):",
        "cache_dir": "Cache Directory (shaders / PSO):",
        "data_dir": "Data Directory (saves):",
        "wine_prefix": "Wine Prefix (WINEPREFIX):",
        "autodetect": "🔍 Auto-Detect",
        "browse": "Browse...",
        "use_diag": "Use diagnostics build (diag/victory.exe)",
        "proton_card": "Custom Proton Status (proton-writewatch-fast)",
        "install_proton": "🚀 Install / Update Proton-VIctory-WriteWatch",
        "quick_actions": "Tools & Maintenance",
        "btn_shaders": "⚡ Precompile Shaders",
        "btn_warm": "🔥 Warm Pipeline Cache (warm --used)",
        "btn_open_cache": "📂 Open Cache",
        "btn_open_data": "📂 Open Saves",
        "console_group": "Xbox Series Console Profile",
        "console_lbl": "Console Model:",
        "unimpl_lbl": "Unimplemented Imports (--unimplemented):",
        "internal_gfx": "Internal Resolution & Title Upscaling",
        "out_res": "Output Resolution (VICTORY_OUTPUT):",
        "render_scale": "Render Scale (VICTORY_RENDER_SCALE):",
        "upscaler": "Title Upscaler (VICTORY_UPSCALER):",
        "fsr4k": "FSR 4K Mode (Series X + FidelityFX DLL):",
        "ffx_dir": "FidelityFX DLL Directory (optional):",
        "gamescope_group": "External Gamescope Upscaling (FSR / NIS) & Overlays",
        "use_gamescope": "Run via Gamescope (recommended for 720p → 1080p/1440p FSR)",
        "gs_res": "Gamescope Output Resolution (W × H):",
        "gs_filter": "Upscale Filter (-F):",
        "gs_sharp": "FSR/NIS Sharpness (--sharpness):",
        "gs_fs": "Fullscreen (-f)",
        "gs_vrr": "Adaptive Sync / VRR (--adaptive-sync)",
        "gs_fps": "Gamescope FPS Limit (0 = unlimited):",
        "use_mangohud": "Enable MangoHud overlay",
        "use_gamemode": "Enable Feral GameMode (gamemoderun)",
        "pacing_group": "Frame Pacing & Controls (Keyboard + Mouse)",
        "frame_ms": "Frame Interval ms (VICTORY_FRAME_INTERVAL_MS):",
        "title_fps": "Title Target FPS (VICTORY_TITLE_FPS):",
        "kbm_gta": "GTA V PC-style Keyboard + Mouse controls (VICTORY_KBM_GTA=1)",
        "mouse_sens": "Mouse Sensitivity:",
        "mouse_inv": "Invert Mouse Y",
        "env_switches": "VIctory-Linux Performance Switches (Wave 1 / 2 / 3)",
        "env_wine": "Wine / Proton / vkd3d-proton / RADV Environment",
        "env_custom": "Custom Environment Variables (KEY = VALUE)",
        "env_add": "+ Add Variable",
        "env_del": "− Remove Selected",
        "extra_args": "Extra Title Arguments (after --):",
        "cmd_preview": "Generated Launch Command Preview",
        "copy_cmd": "📋 Copy Command",
        "save_profile": "💾 Save",
        "new_profile": "+ Profile",
        "del_profile": "🗑",
        "proton_mode": "Patched ntdll.so source:",
        "base_proton": "Base Proton (Steam):",
        "init_prefix": "🔧 Initialize / Repair Prefix + vkd3d-proton",
        "install_desktop": "🖥 Create Application Menu Entry (.desktop)",
        "refresh_status": "♻ Refresh Status",
        "log_filter": "Filter:",
        "log_clear": "Clear",
        "log_save": "Save Log...",
        "status_ready": "Ready",
        "status_running": "Running...",
    },
}

STYLESHEET = """
QMainWindow, QWidget {
    background-color: #11141a;
    color: #e6edf3;
    font-family: "Inter", "Noto Sans", "Segoe UI", sans-serif;
    font-size: 13px;
}
QFrame#HeroBar {
    background-color: #171c24;
    border-bottom: 1px solid #283140;
}
QGroupBox {
    background-color: #171c24;
    border: 1px solid #263040;
    border-radius: 10px;
    margin-top: 14px;
    padding: 14px 12px 12px 12px;
    font-weight: 600;
    color: #9ecbff;
}
QGroupBox::title {
    subcontrol-origin: margin;
    left: 12px;
    padding: 0 6px;
}
QTabWidget::pane {
    border: none;
    background-color: #11141a;
}
QTabBar::tab {
    background-color: #171c24;
    color: #9aa7b8;
    padding: 10px 18px;
    margin-right: 4px;
    border-top-left-radius: 8px;
    border-top-right-radius: 8px;
    font-weight: 600;
}
QTabBar::tab:selected {
    background-color: #212a38;
    color: #ffffff;
    border-bottom: 2px solid #38bdf8;
}
QTabBar::tab:hover {
    color: #e6edf3;
}
QLineEdit, QComboBox, QSpinBox, QPlainTextEdit, QTableWidget {
    background-color: #0d1117;
    border: 1px solid #2e394a;
    border-radius: 6px;
    padding: 6px 8px;
    color: #e6edf3;
    selection-background-color: #2563eb;
}
QLineEdit:focus, QComboBox:focus, QSpinBox:focus, QPlainTextEdit:focus {
    border: 1px solid #38bdf8;
}
QPushButton {
    background-color: #222b38;
    border: 1px solid #334155;
    border-radius: 7px;
    padding: 7px 14px;
    color: #e6edf3;
    font-weight: 600;
}
QPushButton:hover {
    background-color: #2c384a;
    border-color: #475569;
}
QPushButton:pressed {
    background-color: #1c2430;
}
QPushButton:disabled {
    background-color: #1a1f28;
    color: #5c6773;
    border-color: #232a35;
}
QPushButton#PlayButton {
    background-color: #16a34a;
    border: 1px solid #22c55e;
    color: #ffffff;
    font-size: 14px;
    font-weight: 700;
    padding: 10px 24px;
    border-radius: 8px;
}
QPushButton#PlayButton:hover {
    background-color: #15803d;
}
QPushButton#StopButton {
    background-color: #dc2626;
    border: 1px solid #ef4444;
    color: #ffffff;
    font-size: 14px;
    font-weight: 700;
    padding: 10px 18px;
    border-radius: 8px;
}
QPushButton#AccentButton {
    background-color: #0284c7;
    border: 1px solid #38bdf8;
    color: #ffffff;
    font-weight: 700;
}
QPushButton#AccentButton:hover {
    background-color: #0369a1;
}
QPushButton#PresetButton {
    background-color: #1d2532;
    border: 1px solid #334155;
    padding: 10px 12px;
    text-align: left;
    border-radius: 8px;
}
QPushButton#PresetButton:hover {
    background-color: #263347;
    border-color: #38bdf8;
}
QLabel#BadgeOk {
    background-color: #123524;
    color: #4ade80;
    border: 1px solid #166534;
    border-radius: 6px;
    padding: 4px 10px;
    font-weight: 600;
}
QLabel#BadgeWarn {
    background-color: #3b260e;
    color: #fbbf24;
    border: 1px solid #92400e;
    border-radius: 6px;
    padding: 4px 10px;
    font-weight: 600;
}
QLabel#BadgeInfo {
    background-color: #17253a;
    color: #7dd3fc;
    border: 1px solid #1e40af;
    border-radius: 6px;
    padding: 4px 10px;
    font-weight: 600;
}
QCheckBox {
    spacing: 8px;
}
QCheckBox::indicator {
    width: 17px;
    height: 17px;
    border-radius: 4px;
    border: 1px solid #475569;
    background-color: #0d1117;
}
QCheckBox::indicator:checked {
    background-color: #0ea5e9;
    border-color: #38bdf8;
}
QHeaderView::section {
    background-color: #1c2430;
    color: #9ecbff;
    padding: 6px;
    border: 1px solid #2b3545;
}
QScrollArea {
    border: none;
}
QProgressBar {
    border: 1px solid #2e394a;
    border-radius: 6px;
    background-color: #0d1117;
    text-align: center;
    height: 18px;
}
QProgressBar::chunk {
    background-color: #0ea5e9;
    border-radius: 5px;
}
"""


# ─────────────────────────────────────────────────────────────────────────────
# Background Workers (Process Runner & Custom Proton Installer)
# ─────────────────────────────────────────────────────────────────────────────

class TaskWorker(QObject):
    log_line = Signal(str)
    finished = Signal(bool, str)

    def __init__(self, fn):
        super().__init__()
        self._fn = fn

    def run(self) -> None:
        try:
            ok, msg = self._fn(self.log_line.emit)
            self.finished.emit(ok, msg)
        except Exception as e:
            self.log_line.emit(f"[ERROR] {e}")
            self.finished.emit(False, str(e))


class ProcessWorker(QObject):
    log_line = Signal(str)
    telemetry = Signal(float, float, int)  # fps, ms, draws
    finished = Signal(int)

    def __init__(self, argv: list[str], env: dict[str, str], cwd: Path, proton_path: str, wine_prefix: str):
        super().__init__()
        self.argv = argv
        self.env = env
        self.cwd = cwd
        self.proton_path = proton_path
        self.wine_prefix = wine_prefix
        self._proc: subprocess.Popen[str] | None = None

    def run(self) -> None:
        fps_re = re.compile(r"([\d.]+)\s+fps,\s+([\d.]+)\s+ms/frame.*?(\d+)\s+draws/frame")
        try:
            self._proc = subprocess.Popen(
                self.argv,
                env=self.env,
                cwd=str(self.cwd),
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
                errors="replace",
                start_new_session=True,
            )
            assert self._proc.stdout is not None
            for raw in self._proc.stdout:
                line = raw.rstrip("\r\n")
                self.log_line.emit(line)
                m = fps_re.search(line)
                if m:
                    self.telemetry.emit(float(m.group(1)), float(m.group(2)), int(m.group(3)))
            rc = self._proc.wait()
        except Exception as e:
            self.log_line.emit(f"[ERROR] Не удалось запустить процесс: {e}")
            rc = -1
        self.finished.emit(rc)

    def stop(self) -> None:
        if self._proc and self._proc.poll() is None:
            try:
                os.killpg(os.getpgid(self._proc.pid), signal.SIGTERM)
            except Exception:
                try:
                    self._proc.terminate()
                except Exception:
                    pass
        stop_wineserver(self.proton_path, self.wine_prefix)


# ─────────────────────────────────────────────────────────────────────────────
# Main Window
# ─────────────────────────────────────────────────────────────────────────────

class LauncherWindow(QMainWindow):
    def __init__(self) -> None:
        super().__init__()
        self.sys_info: SystemInfo = detect_system_info()
        self.detected: dict[str, str] = auto_detect_paths()
        self.state: LauncherState = LauncherState.load(self.sys_info, self.detected)
        self.lang: str = self.state.language if self.state.language in TR else "ru"
        self._loading_ui = False

        self._proc_thread: QThread | None = None
        self._proc_worker: ProcessWorker | None = None
        self._task_thread: QThread | None = None
        self._task_worker: TaskWorker | None = None
        self._all_log_lines: list[str] = []

        self.setMinimumSize(1080, 740)
        self.resize(1180, 820)
        self._build_ui()
        self._populate_profile_combo()
        self._load_profile_into_ui(self.state.current_profile())
        self._refresh_proton_status()
        self._apply_language()
        self._update_cmd_preview()

    def t(self, key: str) -> str:
        return TR.get(self.lang, TR["ru"]).get(key, key)

    # ── UI Construction ───────────────────────────────────────────────────────

    def _build_ui(self) -> None:
        central = QWidget()
        self.setCentralWidget(central)
        root_lay = QVBoxLayout(central)
        root_lay.setContentsMargins(0, 0, 0, 0)
        root_lay.setSpacing(0)

        # ── Top Hero Bar ──
        hero = QFrame()
        hero.setObjectName("HeroBar")
        hero_lay = QHBoxLayout(hero)
        hero_lay.setContentsMargins(16, 12, 16, 12)
        hero_lay.setSpacing(12)

        title_col = QVBoxLayout()
        title_col.setSpacing(3)
        self.lbl_title = QLabel(f"VIctory-Linux Launcher  v{__version__}")
        self.lbl_title.setStyleSheet("font-size: 18px; font-weight: 800; color: #f8fafc;")
        vram_txt = f"{self.sys_info.vram_mib / 1024:.1f} GiB VRAM" if self.sys_info.vram_mib else "VRAM ?"
        self.lbl_hw = QLabel(
            f"{self.sys_info.gpu_name} ({vram_txt})  •  {self.sys_info.cpu_threads}T CPU  •  "
            f"{self.sys_info.ram_gib:.0f} GiB RAM  •  {self.sys_info.monitor_w}×{self.sys_info.monitor_h}@{self.sys_info.monitor_hz}Hz"
        )
        self.lbl_hw.setStyleSheet("font-size: 11px; color: #94a3b8;")
        title_col.addWidget(self.lbl_title)
        title_col.addWidget(self.lbl_hw)
        hero_lay.addLayout(title_col, 1)

        # Profile selector
        self.cmb_profile = QComboBox()
        self.cmb_profile.setMinimumWidth(210)
        self.cmb_profile.currentTextChanged.connect(self._on_profile_selected)
        hero_lay.addWidget(self.cmb_profile)

        self.btn_save_prof = QPushButton()
        self.btn_save_prof.clicked.connect(self._save_current_profile)
        hero_lay.addWidget(self.btn_save_prof)

        self.btn_new_prof = QPushButton()
        self.btn_new_prof.clicked.connect(self._create_new_profile)
        hero_lay.addWidget(self.btn_new_prof)

        self.btn_del_prof = QPushButton()
        self.btn_del_prof.setMaximumWidth(36)
        self.btn_del_prof.clicked.connect(self._delete_current_profile)
        hero_lay.addWidget(self.btn_del_prof)

        self.btn_lang = QPushButton("RU / EN")
        self.btn_lang.setMaximumWidth(74)
        self.btn_lang.clicked.connect(self._toggle_language)
        hero_lay.addWidget(self.btn_lang)

        self.btn_play = QPushButton()
        self.btn_play.setObjectName("PlayButton")
        self.btn_play.clicked.connect(lambda: self._start_action("run"))
        hero_lay.addWidget(self.btn_play)

        self.btn_stop = QPushButton()
        self.btn_stop.setObjectName("StopButton")
        self.btn_stop.setVisible(False)
        self.btn_stop.clicked.connect(self._stop_running)
        hero_lay.addWidget(self.btn_stop)

        root_lay.addWidget(hero)

        # ── Tabs ──
        self.tabs = QTabWidget()
        self.tabs.setContentsMargins(12, 8, 12, 8)
        root_lay.addWidget(self.tabs, 1)

        self.tabs.addTab(self._build_home_tab(), "")
        self.tabs.addTab(self._build_gfx_tab(), "")
        self.tabs.addTab(self._build_env_tab(), "")
        self.tabs.addTab(self._build_proton_tab(), "")
        self.tabs.addTab(self._build_log_tab(), "")

        # ── Bottom Status Bar ──
        bar = QFrame()
        bar.setStyleSheet("background-color: #171c24; border-top: 1px solid #263040;")
        bar_lay = QHBoxLayout(bar)
        bar_lay.setContentsMargins(14, 6, 14, 6)
        self.lbl_status = QLabel()
        self.lbl_status.setStyleSheet("color: #94a3b8; font-weight: 600;")
        bar_lay.addWidget(self.lbl_status, 1)

        self.lbl_telemetry = QLabel("FPS: —  |  Frame: — ms  |  Draws: —")
        self.lbl_telemetry.setStyleSheet("color: #4ade80; font-family: monospace; font-weight: 700;")
        bar_lay.addWidget(self.lbl_telemetry)

        self.progress = QProgressBar()
        self.progress.setMaximumWidth(180)
        self.progress.setVisible(False)
        bar_lay.addWidget(self.progress)
        root_lay.addWidget(bar)

    def _scrollable(self, inner: QWidget) -> QScrollArea:
        sc = QScrollArea()
        sc.setWidgetResizable(True)
        sc.setWidget(inner)
        return sc

    # ── Tab 1: Dashboard ──

    def _build_home_tab(self) -> QWidget:
        page = QWidget()
        lay = QVBoxLayout(page)
        lay.setContentsMargins(14, 10, 14, 14)
        lay.setSpacing(12)

        # Presets group
        self.grp_presets = QGroupBox()
        p_lay = QHBoxLayout(self.grp_presets)
        p_lay.setSpacing(8)
        preset_defs = [
            ("balanced_8g", "⚡ 8 GiB Balanced\nSeries X • 720p + FSR"),
            ("max_fps_8g", "🚀 8 GiB Max FPS\nSeries S • 75% + FSR"),
            ("safe_low_vram", "🛡 Safe / Low VRAM\nSeries S • 67% • Safe"),
            ("high_12g", "💎 12+ GiB Quality\nSeries X • 1080p Native"),
            ("diagnostics", "🔬 Diagnostics\ndiag build • Logs/FPS"),
        ]
        for pid, text in preset_defs:
            btn = QPushButton(text)
            btn.setObjectName("PresetButton")
            btn.clicked.connect(lambda _=False, p=pid: self._apply_preset(p))
            p_lay.addWidget(btn)
        lay.addWidget(self.grp_presets)

        # Paths group
        self.grp_paths = QGroupBox()
        g = QGridLayout(self.grp_paths)
        g.setSpacing(8)

        self.ed_game_exe = QLineEdit()
        self.ed_game_exe.textChanged.connect(self._on_paths_changed)
        self.btn_browse_game = QPushButton()
        self.btn_browse_game.clicked.connect(self._browse_game_exe)
        self.btn_autodetect = QPushButton()
        self.btn_autodetect.setObjectName("AccentButton")
        self.btn_autodetect.clicked.connect(self._run_autodetect)
        self.lbl_dump_badge = QLabel()

        self.ed_victory_exe = QLineEdit()
        self.ed_victory_exe.textChanged.connect(self._on_ui_changed)
        self.btn_browse_victory = QPushButton()
        self.btn_browse_victory.clicked.connect(self._browse_victory_exe)
        self.chk_use_diag = QCheckBox()
        self.chk_use_diag.toggled.connect(self._on_diag_toggled)

        self.ed_cache_dir = QLineEdit()
        self.ed_cache_dir.textChanged.connect(self._on_ui_changed)
        self.btn_browse_cache = QPushButton()
        self.btn_browse_cache.clicked.connect(lambda: self._browse_dir(self.ed_cache_dir))

        self.ed_data_dir = QLineEdit()
        self.ed_data_dir.textChanged.connect(self._on_ui_changed)
        self.btn_browse_data = QPushButton()
        self.btn_browse_data.clicked.connect(lambda: self._browse_dir(self.ed_data_dir))

        self.ed_wine_prefix = QLineEdit()
        self.ed_wine_prefix.textChanged.connect(self._on_ui_changed)
        self.btn_browse_pfx = QPushButton()
        self.btn_browse_pfx.clicked.connect(lambda: self._browse_dir(self.ed_wine_prefix))

        self.lbl_game_exe = QLabel()
        self.lbl_victory_exe = QLabel()
        self.lbl_cache_dir = QLabel()
        self.lbl_data_dir = QLabel()
        self.lbl_wine_prefix = QLabel()

        g.addWidget(self.lbl_game_exe, 0, 0)
        g.addWidget(self.ed_game_exe, 0, 1)
        g.addWidget(self.btn_browse_game, 0, 2)
        g.addWidget(self.btn_autodetect, 0, 3)
        g.addWidget(self.lbl_dump_badge, 1, 1, 1, 3)

        g.addWidget(self.lbl_victory_exe, 2, 0)
        g.addWidget(self.ed_victory_exe, 2, 1)
        g.addWidget(self.btn_browse_victory, 2, 2)
        g.addWidget(self.chk_use_diag, 3, 1, 1, 3)

        g.addWidget(self.lbl_cache_dir, 4, 0)
        g.addWidget(self.ed_cache_dir, 4, 1)
        g.addWidget(self.btn_browse_cache, 4, 2)

        g.addWidget(self.lbl_data_dir, 5, 0)
        g.addWidget(self.ed_data_dir, 5, 1)
        g.addWidget(self.btn_browse_data, 5, 2)

        g.addWidget(self.lbl_wine_prefix, 6, 0)
        g.addWidget(self.ed_wine_prefix, 6, 1)
        g.addWidget(self.btn_browse_pfx, 6, 2)
        g.setColumnStretch(1, 1)
        lay.addWidget(self.grp_paths)

        # Custom Proton Status Card
        self.grp_proton_home = QGroupBox()
        ph_lay = QHBoxLayout(self.grp_proton_home)
        ph_lay.setSpacing(10)
        self.badge_proton = QLabel()
        self.badge_ntsync = QLabel("ntsync ✔" if self.sys_info.has_ntsync else "ntsync ⚠")
        self.badge_ntsync.setObjectName("BadgeOk" if self.sys_info.has_ntsync else "BadgeWarn")
        self.badge_gamescope = QLabel("Gamescope ✔" if self.sys_info.has_gamescope else "Gamescope —")
        self.badge_gamescope.setObjectName("BadgeInfo" if self.sys_info.has_gamescope else "BadgeWarn")
        self.btn_install_proton_home = QPushButton()
        self.btn_install_proton_home.setObjectName("AccentButton")
        self.btn_install_proton_home.clicked.connect(lambda _=False: self._install_custom_proton_async(False))
        ph_lay.addWidget(self.badge_proton, 1)
        ph_lay.addWidget(self.badge_ntsync)
        ph_lay.addWidget(self.badge_gamescope)
        ph_lay.addWidget(self.btn_install_proton_home)
        lay.addWidget(self.grp_proton_home)

        # Quick Actions
        self.grp_actions = QGroupBox()
        a_lay = QHBoxLayout(self.grp_actions)
        self.btn_shaders = QPushButton()
        self.btn_shaders.clicked.connect(lambda: self._start_action("shaders"))
        self.btn_warm = QPushButton()
        self.btn_warm.clicked.connect(lambda: self._start_action("warm"))
        self.btn_open_cache = QPushButton()
        self.btn_open_cache.clicked.connect(lambda: self._open_folder(self.ed_cache_dir.text()))
        self.btn_open_data = QPushButton()
        self.btn_open_data.clicked.connect(lambda: self._open_folder(self.ed_data_dir.text()))
        for b in [self.btn_shaders, self.btn_warm, self.btn_open_cache, self.btn_open_data]:
            a_lay.addWidget(b)
        lay.addWidget(self.grp_actions)
        lay.addStretch(1)
        return self._scrollable(page)

    # ── Tab 2: Graphics, Upscaling & Console ──

    def _build_gfx_tab(self) -> QWidget:
        page = QWidget()
        lay = QVBoxLayout(page)
        lay.setContentsMargins(14, 10, 14, 14)
        lay.setSpacing(12)

        # Console Profile
        self.grp_console = QGroupBox()
        cf = QFormLayout(self.grp_console)
        self.cmb_console = QComboBox()
        self.cmb_console.addItem("Xbox Series X (series-x — полная графика / 10+ GiB pool)", "series-x")
        self.cmb_console.addItem("Xbox Series S (series-s — экономный профиль для 8 GiB VRAM)", "series-s")
        self.cmb_console.currentIndexChanged.connect(self._on_ui_changed)

        self.cmb_unimpl = QComboBox()
        self.cmb_unimpl.addItem("trap (безопасный стандарт)", "trap")
        self.cmb_unimpl.addItem("zero (заглушка 0 для отсутствующих импортов)", "zero")
        self.cmb_unimpl.currentIndexChanged.connect(self._on_ui_changed)

        self.lbl_console = QLabel()
        self.lbl_unimpl = QLabel()
        cf.addRow(self.lbl_console, self.cmb_console)
        cf.addRow(self.lbl_unimpl, self.cmb_unimpl)
        lay.addWidget(self.grp_console)

        # Internal Resolution & Upscaling
        self.grp_internal = QGroupBox()
        inf = QFormLayout(self.grp_internal)

        self.cmb_output = QComboBox()
        for m in OUTPUT_MODES:
            lbl = f"{m} (Рекомендуется для 8 GiB)" if m == "1280x720" else ("off (нативное / без патча)" if m == "off" else m)
            self.cmb_output.addItem(lbl, m)
        self.cmb_output.currentIndexChanged.connect(self._on_ui_changed)

        scale_row = QHBoxLayout()
        self.cmb_scale = QComboBox()
        for val, lbl in [
            ("auto", "Auto (дефолт игры / Wine)"),
            ("0.5", "0.50 (50% — макс. FPS)"),
            ("0.67", "0.67 (67% — FSR Quality ratio)"),
            ("0.75", "0.75 (75% — баланс)"),
            ("0.85", "0.85 (85% — высокая чёткость)"),
            ("1.0", "1.00 (100% — нативный рендер)"),
        ]:
            self.cmb_scale.addItem(lbl, val)
        self.cmb_scale.setEditable(True)
        self.cmb_scale.currentTextChanged.connect(self._on_ui_changed)
        scale_row.addWidget(self.cmb_scale)

        self.cmb_upscaler = QComboBox()
        self.cmb_upscaler.addItem("auto (по умолчанию)", "auto")
        self.cmb_upscaler.addItem("6 — Встроенный временной апскейлер игры (Title)", "6")
        self.cmb_upscaler.addItem("7 — AMD FidelityFX (Series S / FSR)", "7")
        self.cmb_upscaler.currentIndexChanged.connect(self._on_ui_changed)

        self.cmb_fsr4k = QComboBox()
        self.cmb_fsr4k.addItem("0 — Выключено", "0")
        self.cmb_fsr4k.addItem("quality — FSR 4K Quality (2560×1440 → 4K)", "quality")
        self.cmb_fsr4k.addItem("balanced — FSR 4K Balanced (2258×1270 → 4K)", "balanced")
        self.cmb_fsr4k.addItem("performance — FSR 4K Performance (1920×1080 → 4K)", "performance")
        self.cmb_fsr4k.currentIndexChanged.connect(self._on_ui_changed)

        ffx_row = QHBoxLayout()
        self.ed_ffx_dir = QLineEdit()
        self.ed_ffx_dir.setPlaceholderText("Путь к папке с amd_fidelityfx_upscaler_dx12.dll (только для FSR 4K)")
        self.ed_ffx_dir.textChanged.connect(self._on_ui_changed)
        btn_ffx = QPushButton("...")
        btn_ffx.setMaximumWidth(40)
        btn_ffx.clicked.connect(lambda: self._browse_dir(self.ed_ffx_dir))
        ffx_row.addWidget(self.ed_ffx_dir, 1)
        ffx_row.addWidget(btn_ffx)

        self.lbl_out_res = QLabel()
        self.lbl_render_scale = QLabel()
        self.lbl_upscaler = QLabel()
        self.lbl_fsr4k = QLabel()
        self.lbl_ffx_dir = QLabel()

        inf.addRow(self.lbl_out_res, self.cmb_output)
        inf.addRow(self.lbl_render_scale, scale_row)
        inf.addRow(self.lbl_upscaler, self.cmb_upscaler)
        inf.addRow(self.lbl_fsr4k, self.cmb_fsr4k)
        inf.addRow(self.lbl_ffx_dir, ffx_row)
        lay.addWidget(self.grp_internal)

        # Gamescope Upscaling & Overlays
        self.grp_gs = QGroupBox()
        gs_lay = QFormLayout(self.grp_gs)
        self.chk_gamescope = QCheckBox()
        self.chk_gamescope.setEnabled(self.sys_info.has_gamescope)
        self.chk_gamescope.toggled.connect(self._on_ui_changed)

        res_row = QHBoxLayout()
        self.spn_gs_w = QSpinBox()
        self.spn_gs_w.setRange(640, 7680)
        self.spn_gs_w.valueChanged.connect(self._on_ui_changed)
        self.spn_gs_h = QSpinBox()
        self.spn_gs_h.setRange(360, 4320)
        self.spn_gs_h.valueChanged.connect(self._on_ui_changed)
        btn_mon = QPushButton(f"Монитор ({self.sys_info.monitor_w}×{self.sys_info.monitor_h})")
        btn_mon.clicked.connect(self._set_monitor_gs_res)
        btn_1080 = QPushButton("1080p")
        btn_1080.clicked.connect(lambda: self._set_gs_res(1920, 1080))
        btn_1440 = QPushButton("1440p")
        btn_1440.clicked.connect(lambda: self._set_gs_res(2560, 1440))
        res_row.addWidget(self.spn_gs_w)
        res_row.addWidget(QLabel("×"))
        res_row.addWidget(self.spn_gs_h)
        res_row.addWidget(btn_mon)
        res_row.addWidget(btn_1080)
        res_row.addWidget(btn_1440)
        res_row.addStretch(1)

        self.cmb_gs_filter = QComboBox()
        for f in GAMESCOPE_FILTERS:
            self.cmb_gs_filter.addItem(f.upper(), f)
        self.cmb_gs_filter.currentIndexChanged.connect(self._on_ui_changed)

        sharp_row = QHBoxLayout()
        self.sld_gs_sharp = QSlider(Qt.Orientation.Horizontal)
        self.sld_gs_sharp.setRange(0, 20)
        self.lbl_gs_sharp_val = QLabel("5")
        self.sld_gs_sharp.valueChanged.connect(lambda v: (self.lbl_gs_sharp_val.setText(str(v)), self._on_ui_changed()))
        sharp_row.addWidget(self.sld_gs_sharp, 1)
        sharp_row.addWidget(self.lbl_gs_sharp_val)

        self.spn_gs_fps = QSpinBox()
        self.spn_gs_fps.setRange(0, 360)
        self.spn_gs_fps.valueChanged.connect(self._on_ui_changed)

        flags_row = QHBoxLayout()
        self.chk_gs_fs = QCheckBox()
        self.chk_gs_fs.toggled.connect(self._on_ui_changed)
        self.chk_gs_vrr = QCheckBox()
        self.chk_gs_vrr.toggled.connect(self._on_ui_changed)
        flags_row.addWidget(self.chk_gs_fs)
        flags_row.addWidget(self.chk_gs_vrr)
        flags_row.addStretch(1)

        wrap_row = QHBoxLayout()
        self.chk_mangohud = QCheckBox()
        self.chk_mangohud.setEnabled(self.sys_info.has_mangohud)
        self.chk_mangohud.toggled.connect(self._on_ui_changed)
        self.chk_gamemode = QCheckBox()
        self.chk_gamemode.setEnabled(self.sys_info.has_gamemode)
        self.chk_gamemode.toggled.connect(self._on_ui_changed)
        wrap_row.addWidget(self.chk_mangohud)
        wrap_row.addWidget(self.chk_gamemode)
        wrap_row.addStretch(1)

        self.lbl_gs_res = QLabel()
        self.lbl_gs_filter = QLabel()
        self.lbl_gs_sharp = QLabel()
        self.lbl_gs_fps = QLabel()

        gs_lay.addRow(self.chk_gamescope)
        gs_lay.addRow(self.lbl_gs_res, res_row)
        gs_lay.addRow(self.lbl_gs_filter, self.cmb_gs_filter)
        gs_lay.addRow(self.lbl_gs_sharp, sharp_row)
        gs_lay.addRow(self.lbl_gs_fps, self.spn_gs_fps)
        gs_lay.addRow("", flags_row)
        gs_lay.addRow("", wrap_row)
        lay.addWidget(self.grp_gs)

        # Frame Pacing & KBM Controls
        self.grp_pacing = QGroupBox()
        pf = QFormLayout(self.grp_pacing)
        self.ed_frame_ms = QLineEdit()
        self.ed_frame_ms.setPlaceholderText("Пусто = стандарт (30 FPS) | 16.667 = 60 FPS | 25 = 40 FPS")
        self.ed_frame_ms.textChanged.connect(self._on_ui_changed)
        self.ed_title_fps = QLineEdit()
        self.ed_title_fps.setPlaceholderText("Пусто = авто | off / 30 / 60")
        self.ed_title_fps.textChanged.connect(self._on_ui_changed)

        self.chk_kbm_gta = QCheckBox()
        self.chk_kbm_gta.toggled.connect(self._on_ui_changed)
        kbm_row = QHBoxLayout()
        self.ed_mouse_sens = QLineEdit()
        self.ed_mouse_sens.setMaximumWidth(90)
        self.ed_mouse_sens.textChanged.connect(self._on_ui_changed)
        self.chk_mouse_inv = QCheckBox()
        self.chk_mouse_inv.toggled.connect(self._on_ui_changed)
        self.lbl_mouse_sens = QLabel()
        kbm_row.addWidget(self.lbl_mouse_sens)
        kbm_row.addWidget(self.ed_mouse_sens)
        kbm_row.addWidget(self.chk_mouse_inv)
        kbm_row.addStretch(1)

        self.lbl_frame_ms = QLabel()
        self.lbl_title_fps = QLabel()
        pf.addRow(self.lbl_frame_ms, self.ed_frame_ms)
        pf.addRow(self.lbl_title_fps, self.ed_title_fps)
        pf.addRow(self.chk_kbm_gta)
        pf.addRow("", kbm_row)
        lay.addWidget(self.grp_pacing)
        lay.addStretch(1)
        return self._scrollable(page)

    # ── Tab 3: Performance & Environment Variables ──

    def _build_env_tab(self) -> QWidget:
        page = QWidget()
        lay = QVBoxLayout(page)
        lay.setContentsMargins(14, 10, 14, 14)
        lay.setSpacing(12)

        # Structured VIctory switches
        self.grp_switches = QGroupBox()
        sg = QGridLayout(self.grp_switches)
        sg.setSpacing(8)

        self.chk_early_depth = QCheckBox("VICTORY_EARLY_DEPTH=1 (Hardware Early-Z / Hi-Z)")
        self.chk_link_mesh = QCheckBox("VICTORY_LINK_MESH=1 (32 KiB Mesh+PS pruning — +71 шейдеров)")
        self.chk_clamp_enh = QCheckBox("VICTORY_CLAMP_ENHANCED=1 (D3D12 Enhanced Barriers)")
        self.chk_mesh_1d = QCheckBox("VICTORY_MESH_ONE_DIM=1 (фикс чёрного террейна/пляжей)")
        self.chk_fetch_guard = QCheckBox("VICTORY_FETCH_GUARD=1 (защита RDNA2 от кросс-очередного TDR)")
        self.chk_front_fast = QCheckBox("VICTORY_FRONT_FAST=1 (параллельный longest-first refresh)")
        self.chk_card_cpu = QCheckBox("VICTORY_CARD_CPU_HEAP=1 (RAM вместо Shared GTT для буферов)")
        self.chk_wc_no_back = QCheckBox("VICTORY_WC_NO_BACK=1 (пропуск readback write-combined)")
        self.chk_send_changed = QCheckBox("VICTORY_SEND_CHANGED=1 (dword-diff аплоад в VRAM)")
        self.chk_room_real = QCheckBox("VICTORY_ROOM_REAL=1 (лимит 256 MiB ниже VRAM бюджета)")
        self.chk_alloc_trim = QCheckBox("VICTORY_ALLOCATOR_TRIM=1 (очистка командных аллокаторов раз в 30с)")
        self.chk_port_desc = QCheckBox("VICTORY_PORT_DESCRIPTORS=1 (быстрое отслеживание дескрипторов)")
        self.chk_port_guard = QCheckBox("VICTORY_PORT_GUARD=1 (shared lock page guards)")
        self.chk_port_journal = QCheckBox("VICTORY_PORT_JOURNAL=1 (шардированный журнал write-watch)")
        self.chk_file_cache = QCheckBox("VICTORY_FILE_CACHE=1 (Linux page cache для .rpf)")
        self.chk_map_same = QCheckBox("VICTORY_MAP_SAME=1 (пропуск повторных маппингов страниц)")
        self.chk_lib = QCheckBox("VICTORY_LIBRARY=1 (кэш ID3D12PipelineLibrary)")
        self.chk_lib_later = QCheckBox("VICTORY_LIBRARY_STORE_LATER=1 (асинхронная запись PSO)")
        self.chk_pipe_low = QCheckBox("VICTORY_PIPELINE_LOWEST=1 (низкий приоритет компиляции PSO)")
        self.chk_no_wd = QCheckBox("VICTORY_NO_WATCHDOG=1 (отключить 15с watchdog RAGE)")

        all_chks = [
            self.chk_early_depth, self.chk_link_mesh,
            self.chk_clamp_enh, self.chk_mesh_1d,
            self.chk_fetch_guard, self.chk_front_fast,
            self.chk_card_cpu, self.chk_wc_no_back,
            self.chk_send_changed, self.chk_room_real,
            self.chk_alloc_trim, self.chk_port_desc,
            self.chk_port_guard, self.chk_port_journal,
            self.chk_file_cache, self.chk_map_same,
            self.chk_lib, self.chk_lib_later,
            self.chk_pipe_low, self.chk_no_wd,
        ]
        for idx, cb in enumerate(all_chks):
            cb.toggled.connect(self._on_ui_changed)
            sg.addWidget(cb, idx // 2, idx % 2)

        # Numeric & combo tunables row
        tune_row = QHBoxLayout()
        self.cmb_gpu_ro = QComboBox()
        self.cmb_gpu_ro.addItem("auto (только при SEND_CHANGED=1)", "auto")
        self.cmb_gpu_ro.addItem("1 (принудительно вкл)", "1")
        self.cmb_gpu_ro.addItem("0 (выкл)", "0")
        self.cmb_gpu_ro.currentIndexChanged.connect(self._on_ui_changed)

        self.spn_tex_room = QSpinBox()
        self.spn_tex_room.setRange(50, 98)
        self.spn_tex_room.setSuffix("%")
        self.spn_tex_room.valueChanged.connect(self._on_ui_changed)

        self.spn_compute_wait = QSpinBox()
        self.spn_compute_wait.setRange(5000, 60000)
        self.spn_compute_wait.setSingleStep(1000)
        self.spn_compute_wait.setSuffix(" ms")
        self.spn_compute_wait.setToolTip("Не ниже 5000 ms (иначе потеряется шейдер blend-shape лица!)")
        self.spn_compute_wait.valueChanged.connect(self._on_ui_changed)

        self.spn_dstorage_prio = QSpinBox()
        self.spn_dstorage_prio.setRange(-2, 1)
        self.spn_dstorage_prio.valueChanged.connect(self._on_ui_changed)

        tune_row.addWidget(QLabel("GPU_READONLY_SPLIT:"))
        tune_row.addWidget(self.cmb_gpu_ro)
        tune_row.addWidget(QLabel("VRAM текстур:"))
        tune_row.addWidget(self.spn_tex_room)
        tune_row.addWidget(QLabel("COMPUTE_WAIT:"))
        tune_row.addWidget(self.spn_compute_wait)
        tune_row.addWidget(QLabel("DSTORAGE_PRIO:"))
        tune_row.addWidget(self.spn_dstorage_prio)
        tune_row.addStretch(1)
        sg.addLayout(tune_row, (len(all_chks) + 1) // 2, 0, 1, 2)
        lay.addWidget(self.grp_switches)

        # Wine / RADV / vkd3d group
        self.grp_wine = QGroupBox()
        wf = QFormLayout(self.grp_wine)
        self.ed_winedebug = QLineEdit()
        self.ed_winedebug.textChanged.connect(self._on_ui_changed)
        self.ed_overrides = QLineEdit()
        self.ed_overrides.textChanged.connect(self._on_ui_changed)
        self.ed_vkd3d_cfg = QLineEdit()
        self.ed_vkd3d_cfg.setPlaceholderText("Например: no_upload_hvv,dxr11 (пусто = стандарт)")
        self.ed_vkd3d_cfg.textChanged.connect(self._on_ui_changed)
        self.ed_radv_perf = QLineEdit()
        self.ed_radv_perf.setPlaceholderText("Например: gpl,nggc (пусто = дефолт Mesa RADV)")
        self.ed_radv_perf.textChanged.connect(self._on_ui_changed)
        self.cmb_log_lvl = QComboBox()
        for lv in ["info", "warn", "error", "debug"]:
            self.cmb_log_lvl.addItem(lv, lv)
        self.cmb_log_lvl.currentIndexChanged.connect(self._on_ui_changed)
        self.ed_extra_args = QLineEdit()
        self.ed_extra_args.setPlaceholderText("Опциональные аргументы title (после --)")
        self.ed_extra_args.textChanged.connect(self._on_ui_changed)

        sync_row = QHBoxLayout()
        self.chk_no_esync = QCheckBox("PROTON_NO_ESYNC=1")
        self.chk_no_esync.toggled.connect(self._on_ui_changed)
        self.chk_no_fsync = QCheckBox("PROTON_NO_FSYNC=1")
        self.chk_no_fsync.toggled.connect(self._on_ui_changed)
        sync_row.addWidget(self.chk_no_esync)
        sync_row.addWidget(self.chk_no_fsync)
        sync_row.addStretch(1)

        wf.addRow("WINEDEBUG:", self.ed_winedebug)
        wf.addRow("WINEDLLOVERRIDES:", self.ed_overrides)
        wf.addRow("VKD3D_CONFIG:", self.ed_vkd3d_cfg)
        wf.addRow("RADV_PERFTEST:", self.ed_radv_perf)
        wf.addRow("VICTORY_LOG:", self.cmb_log_lvl)
        self.lbl_extra_args = QLabel()
        wf.addRow(self.lbl_extra_args, self.ed_extra_args)
        wf.addRow("", sync_row)
        lay.addWidget(self.grp_wine)

        # Custom env table
        self.grp_custom_env = QGroupBox()
        ce_lay = QVBoxLayout(self.grp_custom_env)
        self.tbl_env = QTableWidget(0, 3)
        self.tbl_env.setHorizontalHeaderLabels(["On", "KEY", "VALUE"])
        self.tbl_env.horizontalHeader().setSectionResizeMode(0, QHeaderView.ResizeMode.ResizeToContents)
        self.tbl_env.horizontalHeader().setSectionResizeMode(1, QHeaderView.ResizeMode.Interactive)
        self.tbl_env.horizontalHeader().setSectionResizeMode(2, QHeaderView.ResizeMode.Stretch)
        self.tbl_env.setMinimumHeight(130)
        self.tbl_env.itemChanged.connect(self._on_ui_changed)
        ce_lay.addWidget(self.tbl_env)

        btn_row = QHBoxLayout()
        self.btn_add_env = QPushButton()
        self.btn_add_env.clicked.connect(self._add_env_row)
        self.btn_del_env = QPushButton()
        self.btn_del_env.clicked.connect(self._del_env_row)
        btn_row.addWidget(self.btn_add_env)
        btn_row.addWidget(self.btn_del_env)
        btn_row.addStretch(1)
        ce_lay.addLayout(btn_row)
        lay.addWidget(self.grp_custom_env)

        # Command Preview
        self.grp_preview = QGroupBox()
        pr_lay = QVBoxLayout(self.grp_preview)
        self.txt_preview = QPlainTextEdit()
        self.txt_preview.setReadOnly(True)
        self.txt_preview.setFont(QFont("monospace", 10))
        self.txt_preview.setMaximumHeight(120)
        pr_lay.addWidget(self.txt_preview)
        self.btn_copy_cmd = QPushButton()
        self.btn_copy_cmd.clicked.connect(self._copy_cmd_preview)
        pr_lay.addWidget(self.btn_copy_cmd, 0, Qt.AlignmentFlag.AlignRight)
        lay.addWidget(self.grp_preview)

        return self._scrollable(page)

    # ── Tab 4: Custom Proton & Prefix Manager ──

    def _build_proton_tab(self) -> QWidget:
        page = QWidget()
        lay = QVBoxLayout(page)
        lay.setContentsMargins(14, 10, 14, 14)
        lay.setSpacing(12)

        self.grp_proton_mgr = QGroupBox()
        f = QFormLayout(self.grp_proton_mgr)

        self.lbl_proton_details = QLabel()
        self.lbl_proton_details.setWordWrap(True)
        self.lbl_proton_details.setStyleSheet("padding: 8px; background: #0d1117; border-radius: 6px; font-family: monospace;")

        self.cmb_base_proton = QComboBox()
        self.cmb_base_proton.setEditable(True)
        for p in self.sys_info.base_proton_paths:
            self.cmb_base_proton.addItem(p)

        self.ed_active_proton = QLineEdit()
        self.ed_active_proton.textChanged.connect(self._on_ui_changed)
        btn_br_p = QPushButton("...")
        btn_br_p.setMaximumWidth(40)
        btn_br_p.clicked.connect(lambda: self._browse_dir(self.ed_active_proton))
        ap_row = QHBoxLayout()
        ap_row.addWidget(self.ed_active_proton, 1)
        ap_row.addWidget(btn_br_p)

        self.cmb_proton_mode = QComboBox()
        self.cmb_proton_mode.addItem("Авто (локальный кэш → GitHub Release → сборка из исходников)", "auto")
        self.cmb_proton_mode.addItem("Собрать из исходников (ValveSoftware/wine + proton-writewatch-fast.patch)", "source")
        self.cmb_proton_mode.addItem("Указать готовый ntdll.so вручную", "file")

        ntdll_row = QHBoxLayout()
        self.ed_ntdll_file = QLineEdit()
        self.ed_ntdll_file.setPlaceholderText("Путь к патченному ntdll.so (только для ручного режима)")
        btn_ntdll = QPushButton("...")
        btn_ntdll.setMaximumWidth(40)
        btn_ntdll.clicked.connect(self._browse_ntdll)
        ntdll_row.addWidget(self.ed_ntdll_file, 1)
        ntdll_row.addWidget(btn_ntdll)

        vkd3d_row = QHBoxLayout()
        self.ed_vkd3d_dir = QLineEdit(self.detected.get("vkd3d_dir", ""))
        self.ed_vkd3d_dir.setPlaceholderText("Опционально: папка со своей сборкой vkd3d-proton (d3d12.dll / d3d12core.dll)")
        btn_vkd = QPushButton("...")
        btn_vkd.setMaximumWidth(40)
        btn_vkd.clicked.connect(lambda: self._browse_dir(self.ed_vkd3d_dir))
        vkd3d_row.addWidget(self.ed_vkd3d_dir, 1)
        vkd3d_row.addWidget(btn_vkd)

        self.lbl_base_proton = QLabel()
        self.lbl_proton_mode = QLabel()
        f.addRow("Статус:", self.lbl_proton_details)
        f.addRow(self.lbl_base_proton, self.cmb_base_proton)
        f.addRow("Активный Proton для запуска:", ap_row)
        f.addRow(self.lbl_proton_mode, self.cmb_proton_mode)
        f.addRow("Файл ntdll.so:", ntdll_row)
        f.addRow("vkd3d-proton override:", vkd3d_row)

        act_row = QHBoxLayout()
        self.btn_install_proton_tab = QPushButton()
        self.btn_install_proton_tab.setObjectName("AccentButton")
        self.btn_install_proton_tab.clicked.connect(lambda _=False: self._install_custom_proton_async(False))
        self.btn_init_prefix = QPushButton()
        self.btn_init_prefix.clicked.connect(self._init_prefix_async)
        self.btn_refresh_proton = QPushButton()
        self.btn_refresh_proton.clicked.connect(self._refresh_proton_status)
        self.btn_desktop = QPushButton()
        self.btn_desktop.clicked.connect(self._install_desktop)
        for b in [self.btn_install_proton_tab, self.btn_init_prefix, self.btn_refresh_proton, self.btn_desktop]:
            act_row.addWidget(b)
        f.addRow("", act_row)
        lay.addWidget(self.grp_proton_mgr)

        info_box = QLabel(
            "💡 Изолированная установка Proton-VIctory-WriteWatch создаётся в Steam compatibilitytools.d с помощью CoW-копии "
            "(на btrfs/xfs занимает 0 ГБ дополнительного места), поэтому обновления Steam Proton Experimental никогда не затрут "
            "патч proton-writewatch-fast (ускоряющий NtGetWriteWatch в ~60–80×). При первом нажатии «Запустить игру» лаунчер "
            "установит кастомный Proton автоматически, если он ещё не настроен."
        )
        info_box.setWordWrap(True)
        info_box.setStyleSheet("color: #94a3b8; padding: 10px; background: #171c24; border-radius: 8px; border: 1px solid #263040;")
        lay.addWidget(info_box)
        lay.addStretch(1)
        return self._scrollable(page)

    # ── Tab 5: Live Log & FPS ──

    def _build_log_tab(self) -> QWidget:
        page = QWidget()
        lay = QVBoxLayout(page)
        lay.setContentsMargins(14, 10, 14, 14)
        lay.setSpacing(8)

        ctrl = QHBoxLayout()
        self.lbl_log_filter = QLabel()
        self.cmb_log_filter = QComboBox()
        self.cmb_log_filter.addItem("Все строки (All)", "all")
        self.cmb_log_filter.addItem("Только FPS / кадры", "fps")
        self.cmb_log_filter.addItem("Только WARN / ERROR", "warn")
        self.cmb_log_filter.currentIndexChanged.connect(self._refilter_log)
        self.chk_autoscroll = QCheckBox("Auto-scroll")
        self.chk_autoscroll.setChecked(True)
        self.btn_log_clear = QPushButton()
        self.btn_log_clear.clicked.connect(self._clear_log)
        self.btn_log_save = QPushButton()
        self.btn_log_save.clicked.connect(self._save_log)

        ctrl.addWidget(self.lbl_log_filter)
        ctrl.addWidget(self.cmb_log_filter)
        ctrl.addWidget(self.chk_autoscroll)
        ctrl.addStretch(1)
        ctrl.addWidget(self.btn_log_clear)
        ctrl.addWidget(self.btn_log_save)
        lay.addLayout(ctrl)

        self.txt_log = QPlainTextEdit()
        self.txt_log.setReadOnly(True)
        self.txt_log.setFont(QFont("monospace", 10))
        self.txt_log.setMaximumBlockCount(6000)
        lay.addWidget(self.txt_log, 1)
        return page

    # ── Language ──────────────────────────────────────────────────────────────

    def _apply_language(self) -> None:
        self.setWindowTitle(f"{self.t('title')} v{__version__}")
        self.btn_play.setText(self.t("play"))
        self.btn_stop.setText(self.t("stop"))
        self.btn_save_prof.setText(self.t("save_profile"))
        self.btn_new_prof.setText(self.t("new_profile"))
        self.btn_del_prof.setText(self.t("del_profile"))
        self.tabs.setTabText(0, self.t("tab_home"))
        self.tabs.setTabText(1, self.t("tab_gfx"))
        self.tabs.setTabText(2, self.t("tab_env"))
        self.tabs.setTabText(3, self.t("tab_proton"))
        self.tabs.setTabText(4, self.t("tab_log"))
        self.grp_presets.setTitle(self.t("presets"))
        self.grp_paths.setTitle(self.t("paths"))
        self.lbl_game_exe.setText(self.t("game_exe"))
        self.lbl_victory_exe.setText(self.t("victory_exe"))
        self.lbl_cache_dir.setText(self.t("cache_dir"))
        self.lbl_data_dir.setText(self.t("data_dir"))
        self.lbl_wine_prefix.setText(self.t("wine_prefix"))
        self.btn_autodetect.setText(self.t("autodetect"))
        for b in [self.btn_browse_game, self.btn_browse_victory, self.btn_browse_cache, self.btn_browse_data, self.btn_browse_pfx]:
            b.setText(self.t("browse"))
        self.chk_use_diag.setText(self.t("use_diag"))
        self.grp_proton_home.setTitle(self.t("proton_card"))
        self.btn_install_proton_home.setText(self.t("install_proton"))
        self.grp_actions.setTitle(self.t("quick_actions"))
        self.btn_shaders.setText(self.t("btn_shaders"))
        self.btn_warm.setText(self.t("btn_warm"))
        self.btn_open_cache.setText(self.t("btn_open_cache"))
        self.btn_open_data.setText(self.t("btn_open_data"))
        self.grp_console.setTitle(self.t("console_group"))
        self.lbl_console.setText(self.t("console_lbl"))
        self.lbl_unimpl.setText(self.t("unimpl_lbl"))
        self.grp_internal.setTitle(self.t("internal_gfx"))
        self.lbl_out_res.setText(self.t("out_res"))
        self.lbl_render_scale.setText(self.t("render_scale"))
        self.lbl_upscaler.setText(self.t("upscaler"))
        self.lbl_fsr4k.setText(self.t("fsr4k"))
        self.lbl_ffx_dir.setText(self.t("ffx_dir"))
        self.grp_gs.setTitle(self.t("gamescope_group"))
        self.chk_gamescope.setText(self.t("use_gamescope"))
        self.lbl_gs_res.setText(self.t("gs_res"))
        self.lbl_gs_filter.setText(self.t("gs_filter"))
        self.lbl_gs_sharp.setText(self.t("gs_sharp"))
        self.lbl_gs_fps.setText(self.t("gs_fps"))
        self.chk_gs_fs.setText(self.t("gs_fs"))
        self.chk_gs_vrr.setText(self.t("gs_vrr"))
        self.chk_mangohud.setText(self.t("use_mangohud"))
        self.chk_gamemode.setText(self.t("use_gamemode"))
        self.grp_pacing.setTitle(self.t("pacing_group"))
        self.lbl_frame_ms.setText(self.t("frame_ms"))
        self.lbl_title_fps.setText(self.t("title_fps"))
        self.chk_kbm_gta.setText(self.t("kbm_gta"))
        self.lbl_mouse_sens.setText(self.t("mouse_sens"))
        self.chk_mouse_inv.setText(self.t("mouse_inv"))
        self.grp_switches.setTitle(self.t("env_switches"))
        self.grp_wine.setTitle(self.t("env_wine"))
        self.lbl_extra_args.setText(self.t("extra_args"))
        self.grp_custom_env.setTitle(self.t("env_custom"))
        self.btn_add_env.setText(self.t("env_add"))
        self.btn_del_env.setText(self.t("env_del"))
        self.grp_preview.setTitle(self.t("cmd_preview"))
        self.btn_copy_cmd.setText(self.t("copy_cmd"))
        self.grp_proton_mgr.setTitle(self.t("proton_card"))
        self.lbl_base_proton.setText(self.t("base_proton"))
        self.lbl_proton_mode.setText(self.t("proton_mode"))
        self.btn_install_proton_tab.setText(self.t("install_proton"))
        self.btn_init_prefix.setText(self.t("init_prefix"))
        self.btn_refresh_proton.setText(self.t("refresh_status"))
        self.btn_desktop.setText(self.t("install_desktop"))
        self.lbl_log_filter.setText(self.t("log_filter"))
        self.btn_log_clear.setText(self.t("log_clear"))
        self.btn_log_save.setText(self.t("log_save"))
        if self._proc_thread is None and self._task_thread is None:
            self.lbl_status.setText(self.t("status_ready"))

    def _toggle_language(self) -> None:
        self.lang = "en" if self.lang == "ru" else "ru"
        self.state.language = self.lang
        self.state.save()
        self._apply_language()

    # ── Profile <-> UI Binding ────────────────────────────────────────────────

    def _populate_profile_combo(self) -> None:
        self._loading_ui = True
        self.cmb_profile.clear()
        for name in self.state.profiles:
            self.cmb_profile.addItem(name)
        idx = self.cmb_profile.findText(self.state.active_profile)
        if idx >= 0:
            self.cmb_profile.setCurrentIndex(idx)
        self._loading_ui = False

    def _set_combo_data(self, cmb: QComboBox, value: str) -> None:
        idx = cmb.findData(value)
        if idx >= 0:
            cmb.setCurrentIndex(idx)
        elif cmb.isEditable():
            cmb.setEditText(value)

    def _load_profile_into_ui(self, cfg: ProfileConfig) -> None:
        self._loading_ui = True
        self.ed_game_exe.setText(cfg.game_exe)
        self.ed_victory_exe.setText(cfg.victory_exe)
        self.chk_use_diag.setChecked(cfg.use_diag_build)
        self.ed_cache_dir.setText(cfg.cache_dir)
        self.ed_data_dir.setText(cfg.data_dir)
        self.ed_wine_prefix.setText(cfg.wine_prefix)
        self.ed_active_proton.setText(cfg.proton_path)
        self.ed_ffx_dir.setText(cfg.fidelityfx_dir)

        self._set_combo_data(self.cmb_console, cfg.console_profile)
        self._set_combo_data(self.cmb_unimpl, cfg.unimplemented_policy)
        self._set_combo_data(self.cmb_output, cfg.output_resolution)
        self._set_combo_data(self.cmb_scale, cfg.render_scale)
        self._set_combo_data(self.cmb_upscaler, cfg.upscaler)
        self._set_combo_data(self.cmb_fsr4k, cfg.fsr_4k)

        self.chk_gamescope.setChecked(cfg.use_gamescope and self.sys_info.has_gamescope)
        self.spn_gs_w.setValue(cfg.gamescope_out_w)
        self.spn_gs_h.setValue(cfg.gamescope_out_h)
        self._set_combo_data(self.cmb_gs_filter, cfg.gamescope_filter)
        self.sld_gs_sharp.setValue(cfg.gamescope_sharpness)
        self.lbl_gs_sharp_val.setText(str(cfg.gamescope_sharpness))
        self.chk_gs_fs.setChecked(cfg.gamescope_fullscreen)
        self.chk_gs_vrr.setChecked(cfg.gamescope_vrr)
        self.spn_gs_fps.setValue(cfg.gamescope_fps_limit)
        self.chk_mangohud.setChecked(cfg.use_mangohud and self.sys_info.has_mangohud)
        self.chk_gamemode.setChecked(cfg.use_gamemode and self.sys_info.has_gamemode)

        self.ed_frame_ms.setText(cfg.frame_interval_ms)
        self.ed_title_fps.setText(cfg.title_fps)
        self.chk_kbm_gta.setChecked(cfg.kbm_gta)
        self.ed_mouse_sens.setText(cfg.mouse_sens)
        self.chk_mouse_inv.setChecked(cfg.mouse_invert_y)

        self.chk_early_depth.setChecked(cfg.early_depth)
        self.chk_link_mesh.setChecked(cfg.link_mesh)
        self.chk_clamp_enh.setChecked(cfg.clamp_enhanced)
        self.chk_mesh_1d.setChecked(cfg.mesh_one_dim)
        self.chk_fetch_guard.setChecked(cfg.fetch_guard)
        self.chk_front_fast.setChecked(cfg.front_fast)
        self.chk_card_cpu.setChecked(cfg.card_cpu_heap)
        self.chk_wc_no_back.setChecked(cfg.wc_no_back)
        self._set_combo_data(self.cmb_gpu_ro, cfg.gpu_readonly_split)
        self.chk_send_changed.setChecked(cfg.send_changed)
        self.chk_room_real.setChecked(cfg.room_real)
        self.spn_tex_room.setValue(cfg.texture_room_percent)
        self.chk_alloc_trim.setChecked(cfg.allocator_trim)
        self.chk_port_desc.setChecked(cfg.port_descriptors)
        self.chk_port_guard.setChecked(cfg.port_guard)
        self.chk_port_journal.setChecked(cfg.port_journal)
        self.chk_file_cache.setChecked(cfg.file_cache)
        self.chk_map_same.setChecked(cfg.map_same)
        self.chk_lib.setChecked(cfg.library_cache)
        self.chk_lib_later.setChecked(cfg.library_store_later)
        self.chk_pipe_low.setChecked(cfg.pipeline_lowest)
        self.spn_dstorage_prio.setValue(cfg.dstorage_priority)
        self.spn_compute_wait.setValue(max(5000, cfg.compute_wait_ms))
        self.chk_no_wd.setChecked(cfg.no_watchdog)
        self._set_combo_data(self.cmb_log_lvl, cfg.log_level)

        self.ed_winedebug.setText(cfg.winedebug)
        self.ed_overrides.setText(cfg.winedlloverrides)
        self.ed_vkd3d_cfg.setText(cfg.vkd3d_config)
        self.ed_radv_perf.setText(cfg.radv_perftest)
        self.ed_extra_args.setText(cfg.extra_title_args)
        self.chk_no_esync.setChecked(cfg.proton_no_esync)
        self.chk_no_fsync.setChecked(cfg.proton_no_fsync)

        self.tbl_env.setRowCount(0)
        for item in cfg.custom_env:
            self._append_env_row(item.get("key", ""), item.get("value", ""), item.get("enabled", True))

        self._loading_ui = False
        self._update_dump_badge()
        self._update_cmd_preview()

    def _collect_profile_from_ui(self) -> ProfileConfig:
        scale_data = self.cmb_scale.currentData()
        scale_val = str(scale_data) if scale_data and self.cmb_scale.currentText() == self.cmb_scale.itemText(self.cmb_scale.currentIndex()) else self.cmb_scale.currentText().strip()
        custom_env = []
        for r in range(self.tbl_env.rowCount()):
            c0 = self.tbl_env.item(r, 0)
            c1 = self.tbl_env.item(r, 1)
            c2 = self.tbl_env.item(r, 2)
            k = c1.text().strip() if c1 else ""
            v = c2.text() if c2 else ""
            en = (c0.checkState() == Qt.CheckState.Checked) if c0 else True
            if k:
                custom_env.append({"key": k, "value": v, "enabled": en})

        return ProfileConfig(
            name=self.cmb_profile.currentText() or self.state.active_profile,
            game_exe=self.ed_game_exe.text().strip(),
            victory_exe=self.ed_victory_exe.text().strip(),
            use_diag_build=self.chk_use_diag.isChecked(),
            cache_dir=self.ed_cache_dir.text().strip(),
            data_dir=self.ed_data_dir.text().strip(),
            wine_prefix=self.ed_wine_prefix.text().strip(),
            proton_path=self.ed_active_proton.text().strip(),
            fidelityfx_dir=self.ed_ffx_dir.text().strip(),
            console_profile=str(self.cmb_console.currentData() or "series-x"),
            unimplemented_policy=str(self.cmb_unimpl.currentData() or "trap"),
            extra_title_args=self.ed_extra_args.text().strip(),
            output_resolution=str(self.cmb_output.currentData() or "1280x720"),
            render_scale=scale_val or "auto",
            upscaler=str(self.cmb_upscaler.currentData() or "auto"),
            fsr_4k=str(self.cmb_fsr4k.currentData() or "0"),
            use_gamescope=self.chk_gamescope.isChecked(),
            gamescope_out_w=self.spn_gs_w.value(),
            gamescope_out_h=self.spn_gs_h.value(),
            gamescope_filter=str(self.cmb_gs_filter.currentData() or "fsr"),
            gamescope_sharpness=self.sld_gs_sharp.value(),
            gamescope_fullscreen=self.chk_gs_fs.isChecked(),
            gamescope_fps_limit=self.spn_gs_fps.value(),
            gamescope_vrr=self.chk_gs_vrr.isChecked(),
            use_mangohud=self.chk_mangohud.isChecked(),
            use_gamemode=self.chk_gamemode.isChecked(),
            frame_interval_ms=self.ed_frame_ms.text().strip(),
            title_fps=self.ed_title_fps.text().strip(),
            kbm_gta=self.chk_kbm_gta.isChecked(),
            mouse_sens=self.ed_mouse_sens.text().strip() or "1.0",
            mouse_invert_y=self.chk_mouse_inv.isChecked(),
            early_depth=self.chk_early_depth.isChecked(),
            link_mesh=self.chk_link_mesh.isChecked(),
            clamp_enhanced=self.chk_clamp_enh.isChecked(),
            mesh_one_dim=self.chk_mesh_1d.isChecked(),
            fetch_guard=self.chk_fetch_guard.isChecked(),
            front_fast=self.chk_front_fast.isChecked(),
            card_cpu_heap=self.chk_card_cpu.isChecked(),
            wc_no_back=self.chk_wc_no_back.isChecked(),
            gpu_readonly_split=str(self.cmb_gpu_ro.currentData() or "auto"),
            send_changed=self.chk_send_changed.isChecked(),
            room_real=self.chk_room_real.isChecked(),
            texture_room_percent=self.spn_tex_room.value(),
            allocator_trim=self.chk_alloc_trim.isChecked(),
            port_descriptors=self.chk_port_desc.isChecked(),
            port_guard=self.chk_port_guard.isChecked(),
            port_journal=self.chk_port_journal.isChecked(),
            file_cache=self.chk_file_cache.isChecked(),
            map_same=self.chk_map_same.isChecked(),
            library_cache=self.chk_lib.isChecked(),
            library_store_later=self.chk_lib_later.isChecked(),
            pipeline_lowest=self.chk_pipe_low.isChecked(),
            dstorage_priority=self.spn_dstorage_prio.value(),
            compute_wait_ms=self.spn_compute_wait.value(),
            compute_late_wait_ms=400,
            no_watchdog=self.chk_no_wd.isChecked(),
            log_level=str(self.cmb_log_lvl.currentData() or "info"),
            winedebug=self.ed_winedebug.text().strip(),
            winedlloverrides=self.ed_overrides.text().strip(),
            vkd3d_config=self.ed_vkd3d_cfg.text().strip(),
            radv_perftest=self.ed_radv_perf.text().strip(),
            proton_no_esync=self.chk_no_esync.isChecked(),
            proton_no_fsync=self.chk_no_fsync.isChecked(),
            custom_env=custom_env,
        )

    # ── Event Handlers ────────────────────────────────────────────────────────

    def _on_ui_changed(self, *_args) -> None:
        if self._loading_ui:
            return
        self._update_cmd_preview()

    def _on_paths_changed(self, *_args) -> None:
        self._update_dump_badge()
        self._on_ui_changed()

    def _on_diag_toggled(self, checked: bool) -> None:
        if self._loading_ui:
            return
        target = self.detected.get("victory_diag" if checked else "victory_release", "")
        if target:
            self.ed_victory_exe.setText(target)
        self._on_ui_changed()

    def _on_profile_selected(self, name: str) -> None:
        if self._loading_ui or not name or name not in self.state.profiles:
            return
        self.state.active_profile = name
        self._load_profile_into_ui(self.state.current_profile())

    def _save_current_profile(self) -> None:
        prof = self._collect_profile_from_ui()
        self.state.set_profile(prof)
        self.state.save()
        self.lbl_status.setText(f"💾 Профиль «{prof.name}» сохранён")

    def _create_new_profile(self) -> None:
        name, ok = QInputDialog.getText(self, "Новый профиль", "Введите имя профиля:")
        if ok and name.strip():
            prof = self._collect_profile_from_ui()
            prof.name = name.strip()
            self.state.set_profile(prof)
            self.state.save()
            self._populate_profile_combo()
            self.lbl_status.setText(f"✅ Создан профиль «{prof.name}»")

    def _delete_current_profile(self) -> None:
        if len(self.state.profiles) <= 1:
            QMessageBox.information(self, "Профиль", "Нельзя удалить единственный профиль.")
            return
        cur = self.state.active_profile
        del self.state.profiles[cur]
        self.state.active_profile = next(iter(self.state.profiles))
        self.state.save()
        self._populate_profile_combo()
        self._load_profile_into_ui(self.state.current_profile())

    def _apply_preset(self, preset_id: str) -> None:
        cur = self._collect_profile_from_ui()
        updated = build_preset(preset_id, cur, self.sys_info, self.detected)
        self.state.set_profile(updated)
        self.state.save()
        self._populate_profile_combo()
        self._load_profile_into_ui(updated)
        self.lbl_status.setText(f"⚡ Применён пресет: {updated.name}")

    def _run_autodetect(self) -> None:
        self.detected = auto_detect_paths()
        self.sys_info = detect_system_info()
        if self.detected["game_exe"]:
            self.ed_game_exe.setText(self.detected["game_exe"])
        if self.detected["victory_release"] and not self.chk_use_diag.isChecked():
            self.ed_victory_exe.setText(self.detected["victory_release"])
        elif self.detected["victory_diag"] and self.chk_use_diag.isChecked():
            self.ed_victory_exe.setText(self.detected["victory_diag"])
        if self.detected["cache_dir"]:
            self.ed_cache_dir.setText(self.detected["cache_dir"])
        if self.detected["data_dir"]:
            self.ed_data_dir.setText(self.detected["data_dir"])
        if self.detected["wine_prefix"]:
            self.ed_wine_prefix.setText(self.detected["wine_prefix"])
        if self.detected["vkd3d_dir"]:
            self.ed_vkd3d_dir.setText(self.detected["vkd3d_dir"])
        self._refresh_proton_status()
        self._save_current_profile()
        self.lbl_status.setText("🔍 Автопоиск путей завершён")

    def _update_dump_badge(self) -> None:
        ok, msg = validate_game_dump(self.ed_game_exe.text())
        self.lbl_dump_badge.setText(("✅ " if ok else "⚠ ") + msg)
        self.lbl_dump_badge.setObjectName("BadgeOk" if ok else "BadgeWarn")
        self.lbl_dump_badge.style().unpolish(self.lbl_dump_badge)
        self.lbl_dump_badge.style().polish(self.lbl_dump_badge)

    def _update_cmd_preview(self) -> None:
        prof = self._collect_profile_from_ui()
        try:
            spec = build_launch_spec(prof, action="run")
            self.txt_preview.setPlainText(spec.shell_preview())
        except Exception as e:
            self.txt_preview.setPlainText(f"# {e}")

    def _copy_cmd_preview(self) -> None:
        QApplication.clipboard().setText(self.txt_preview.toPlainText())
        self.lbl_status.setText("📋 Команда запуска скопирована в буфер обмена")

    def _set_monitor_gs_res(self) -> None:
        self._set_gs_res(self.sys_info.monitor_w, self.sys_info.monitor_h)

    def _set_gs_res(self, w: int, h: int) -> None:
        self.spn_gs_w.setValue(w)
        self.spn_gs_h.setValue(h)

    def _browse_game_exe(self) -> None:
        path, _ = QFileDialog.getOpenFileName(self, "Выберите game_scarlett_master.exe", self.ed_game_exe.text() or str(Path.home()), "Executables (*.exe);;All (*)")
        if path:
            self.ed_game_exe.setText(path)

    def _browse_victory_exe(self) -> None:
        path, _ = QFileDialog.getOpenFileName(self, "Выберите victory.exe", self.ed_victory_exe.text() or str(Path.home()), "Executables (*.exe);;All (*)")
        if path:
            self.ed_victory_exe.setText(path)

    def _browse_ntdll(self) -> None:
        path, _ = QFileDialog.getOpenFileName(self, "Выберите патченный ntdll.so", str(Path.home()), "Shared Objects (*.so*);;All (*)")
        if path:
            self.ed_ntdll_file.setText(path)

    def _browse_dir(self, target: QLineEdit) -> None:
        path = QFileDialog.getExistingDirectory(self, "Выберите папку", target.text() or str(Path.home()))
        if path:
            target.setText(path)

    def _open_folder(self, path: str) -> None:
        p = Path(path).expanduser()
        p.mkdir(parents=True, exist_ok=True)
        subprocess.Popen(["xdg-open", str(p)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def _append_env_row(self, key: str = "", value: str = "", enabled: bool = True) -> None:
        prev = self._loading_ui
        self._loading_ui = True
        row = self.tbl_env.rowCount()
        self.tbl_env.insertRow(row)
        chk = QTableWidgetItem()
        chk.setFlags(Qt.ItemFlag.ItemIsUserCheckable | Qt.ItemFlag.ItemIsEnabled | Qt.ItemFlag.ItemIsSelectable)
        chk.setCheckState(Qt.CheckState.Checked if enabled else Qt.CheckState.Unchecked)
        self.tbl_env.setItem(row, 0, chk)
        self.tbl_env.setItem(row, 1, QTableWidgetItem(key))
        self.tbl_env.setItem(row, 2, QTableWidgetItem(value))
        self._loading_ui = prev

    def _add_env_row(self) -> None:
        self._append_env_row("VICTORY_", "1", True)
        self._on_ui_changed()

    def _del_env_row(self) -> None:
        rows = sorted({i.row() for i in self.tbl_env.selectedIndexes()}, reverse=True)
        for r in rows:
            self.tbl_env.removeRow(r)
        self._on_ui_changed()

    # ── Custom Proton & Prefix Management ─────────────────────────────────────

    def _refresh_proton_status(self) -> None:
        st = check_custom_proton_status(self.cmb_base_proton.currentText().strip())
        if st.installed and st.patched:
            self.badge_proton.setText(f"✅ Proton-VIctory-WriteWatch установлен (write-watch fast ✔, {st.ntdll_sha256[:8]})")
            self.badge_proton.setObjectName("BadgeOk")
            if not self.ed_active_proton.text().strip():
                self.ed_active_proton.setText(str(st.custom_dir))
        elif st.installed:
            self.badge_proton.setText("⚠ Proton-VIctory-WriteWatch найден, но ntdll.so не пропатчен")
            self.badge_proton.setObjectName("BadgeWarn")
        else:
            self.badge_proton.setText("⚠ Proton-VIctory-WriteWatch ещё не установлен (нажмите «Установить»)")
            self.badge_proton.setObjectName("BadgeWarn")
        self.badge_proton.style().unpolish(self.badge_proton)
        self.badge_proton.style().polish(self.badge_proton)

        details = (
            f"Custom Proton: {st.custom_dir}\n"
            f"Installed:     {'YES ✔' if st.installed else 'NO'}  |  WriteWatch patch: {'YES ✔' if st.patched else 'NO'}\n"
            f"Base Proton:   {st.base_dir or 'Not found'} ({st.base_version or '—'})\n"
            f"ntdll.so hash: {st.ntdll_sha256 or '—'}  |  Source: {st.source_note or '—'}"
        )
        self.lbl_proton_details.setText(details)

    def _run_background_task(self, title: str, fn, on_done=None) -> None:
        if self._task_thread is not None or self._proc_thread is not None:
            QMessageBox.warning(self, "Занято", "Дождитесь завершения текущей операции.")
            return
        self.tabs.setCurrentIndex(4)
        self._append_log(f"═══ {title} ═══")
        self.lbl_status.setText(title)
        self.progress.setRange(0, 0)
        self.progress.setVisible(True)
        self.btn_play.setEnabled(False)

        self._task_thread = QThread()
        self._task_worker = TaskWorker(fn)
        self._task_worker.moveToThread(self._task_thread)
        self._task_thread.started.connect(self._task_worker.run)
        self._task_worker.log_line.connect(self._append_log)

        def finish(ok: bool, msg: str) -> None:
            self.progress.setVisible(False)
            self.btn_play.setEnabled(True)
            if self._task_thread:
                self._task_thread.quit()
                self._task_thread.wait()
            self._task_thread = None
            self._task_worker = None
            self._refresh_proton_status()
            self.lbl_status.setText(f"✅ {msg}" if ok else f"❌ {msg}")
            if on_done:
                on_done(ok, msg)

        self._task_worker.finished.connect(finish)
        self._task_thread.start()

    def _install_custom_proton_async(self, auto_launch_after: bool = False) -> None:
        base_p = self.cmb_base_proton.currentText().strip()
        mode = str(self.cmb_proton_mode.currentData() or "auto")
        ntdll_file = self.ed_ntdll_file.text().strip()
        pfx = self.ed_wine_prefix.text().strip()
        vkd3d_dir = self.ed_vkd3d_dir.text().strip()

        def task(log):
            ok, custom_dir = install_custom_proton(base_p, mode=mode, custom_ntdll_file=ntdll_file, log=log)
            if not ok:
                return False, "Ошибка установки кастомного Proton"
            init_or_repair_prefix(str(custom_dir), pfx, vkd3d_dir, log=log)
            return True, str(custom_dir)

        def after(ok: bool, custom_dir_str: str) -> None:
            if ok:
                self.ed_active_proton.setText(custom_dir_str)
                self._save_current_profile()
                if auto_launch_after:
                    self._start_action("run")

        self._run_background_task("Установка Proton-VIctory-WriteWatch", task, on_done=after)

    def _init_prefix_async(self) -> None:
        pdir = self.ed_active_proton.text().strip()
        pfx = self.ed_wine_prefix.text().strip()
        vkd3d_dir = self.ed_vkd3d_dir.text().strip()

        def task(log):
            ok = init_or_repair_prefix(pdir, pfx, vkd3d_dir, log=log)
            return ok, ("Префикс готов" if ok else "Ошибка настройки префикса")

        self._run_background_task("Настройка Wine-префикса и vkd3d-proton", task)

    def _install_desktop(self) -> None:
        desktop = install_desktop_entry(log=self._append_log)
        self.lbl_status.setText(f"🖥 Ярлык создан: {desktop}")

    # ── Process Execution (Run / Shaders / Warm) ──────────────────────────────

    def _start_action(self, action: str) -> None:
        if self._proc_thread is not None or self._task_thread is not None:
            return
        prof = self._collect_profile_from_ui()
        self.state.set_profile(prof)
        self.state.save()

        # Auto-install custom Proton if missing!
        if not Path(prof.proton_path, "files/bin/wine").is_file():
            st = check_custom_proton_status(self.cmb_base_proton.currentText().strip())
            if st.installed:
                prof.proton_path = str(st.custom_dir)
                self.ed_active_proton.setText(prof.proton_path)
                self.state.set_profile(prof)
                self.state.save()
            else:
                ans = QMessageBox.question(
                    self,
                    "Автоустановка Proton-VIctory-WriteWatch",
                    "Кастомный Proton (proton-writewatch-fast) ещё не установлен.\n"
                    "Установить его автоматически сейчас и сразу запустить игру?",
                    QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No,
                )
                if ans == QMessageBox.StandardButton.Yes:
                    self._install_custom_proton_async(auto_launch_after=(action == "run"))
                return

        if not Path(prof.victory_exe).is_file():
            QMessageBox.warning(self, "victory.exe не найден", f"Не найден файл:\n{prof.victory_exe}\n\nСоберите VIctory или укажите путь к victory.exe.")
            return
        if action == "run" and not Path(prof.game_exe).is_file():
            QMessageBox.warning(self, "Дамп игры не найден", f"Не найден game_scarlett_master.exe:\n{prof.game_exe}\n\nНажмите «🔍 Автопоиск» или выберите файл.")
            return

        spec = build_launch_spec(prof, action=action)
        self.tabs.setCurrentIndex(4)
        self._append_log(f"═══ Запуск ({action}) ═══\n{spec.shell_preview()}\n")

        self.btn_play.setVisible(False)
        self.btn_stop.setVisible(True)
        self.lbl_status.setText(self.t("status_running"))
        self.lbl_telemetry.setText("FPS: ...  |  Frame: ... ms  |  Draws: ...")

        self._proc_thread = QThread()
        self._proc_worker = ProcessWorker(spec.argv, spec.full_env(), spec.cwd, prof.proton_path, prof.wine_prefix)
        self._proc_worker.moveToThread(self._proc_thread)
        self._proc_thread.started.connect(self._proc_worker.run)
        self._proc_worker.log_line.connect(self._append_log)
        self._proc_worker.telemetry.connect(self._on_telemetry)
        self._proc_worker.finished.connect(self._on_proc_finished)
        self._proc_thread.start()

    def _stop_running(self) -> None:
        if self._proc_worker:
            self._append_log("[Launcher] Останавливаю процесс и wineserver...")
            self._proc_worker.stop()

    def _on_telemetry(self, fps: float, ms: float, draws: int) -> None:
        self.lbl_telemetry.setText(f"FPS: {fps:.1f}  |  Frame: {ms:.1f} ms  |  Draws: {draws}")

    def _on_proc_finished(self, rc: int) -> None:
        if self._proc_thread:
            self._proc_thread.quit()
            self._proc_thread.wait()
        self._proc_thread = None
        self._proc_worker = None
        self.btn_stop.setVisible(False)
        self.btn_play.setVisible(True)
        self.lbl_status.setText(f"Завершено (код {rc})")
        self._append_log(f"═══ Процесс завершён (код {rc}) ═══")

    # ── Logging ───────────────────────────────────────────────────────────────

    def _line_passes_filter(self, line: str) -> bool:
        mode = str(self.cmb_log_filter.currentData() or "all")
        if mode == "fps":
            return "fps," in line or "draws/frame" in line or "═══" in line
        if mode == "warn":
            return any(k in line for k in ("WARN", "ERROR", "[ERROR]", "[WARN]", "refused", "crash", "═══"))
        return True

    def _insert_colored_line(self, line: str) -> None:
        cursor = self.txt_log.textCursor()
        cursor.movePosition(QTextCursor.MoveOperation.End)
        fmt = QTextCharFormat()
        if "ERROR" in line or "panick" in line or "crash" in line.lower():
            fmt.setForeground(QColor("#f87171"))
        elif "WARN" in line:
            fmt.setForeground(QColor("#fbbf24"))
        elif "fps," in line and "draws/frame" in line:
            fmt.setForeground(QColor("#4ade80"))
        elif line.startswith("═══") or line.startswith("[Proton]") or line.startswith("[Prefix]"):
            fmt.setForeground(QColor("#38bdf8"))
        else:
            fmt.setForeground(QColor("#cbd5e1"))
        cursor.setCharFormat(fmt)
        cursor.insertText(line + "\n")
        if self.chk_autoscroll.isChecked():
            self.txt_log.setTextCursor(cursor)
            self.txt_log.ensureCursorVisible()

    def _append_log(self, line: str) -> None:
        self._all_log_lines.append(line)
        if len(self._all_log_lines) > 10000:
            self._all_log_lines = self._all_log_lines[-8000:]
        if self._line_passes_filter(line):
            self._insert_colored_line(line)

    def _refilter_log(self) -> None:
        self.txt_log.clear()
        for line in self._all_log_lines:
            if self._line_passes_filter(line):
                self._insert_colored_line(line)

    def _clear_log(self) -> None:
        self._all_log_lines.clear()
        self.txt_log.clear()

    def _save_log(self) -> None:
        path, _ = QFileDialog.getSaveFileName(self, "Сохранить лог", str(Path.home() / "victory-linux.log"), "Logs (*.log *.txt)")
        if path:
            Path(path).write_text("\n".join(self._all_log_lines) + "\n", encoding="utf-8")
            self.lbl_status.setText(f"💾 Лог сохранён: {path}")

    def closeEvent(self, event) -> None:
        prof = self._collect_profile_from_ui()
        self.state.set_profile(prof)
        self.state.save()
        if self._proc_worker:
            self._proc_worker.stop()
        super().closeEvent(event)


def launch_gui() -> int:
    app = QApplication(sys.argv)
    app.setApplicationName("VIctory-Linux Launcher")
    app.setStyleSheet(STYLESHEET)
    win = LauncherWindow()
    win.show()
    return app.exec()
