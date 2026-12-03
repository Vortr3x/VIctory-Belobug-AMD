"""Modern dark-graphite PySide6 (Qt6) GUI for VIctory-Linux Launcher."""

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
    QButtonGroup,
    QCheckBox,
    QComboBox,
    QFileDialog,
    QFormLayout,
    QFrame,
    QGridLayout,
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
    QStackedWidget,
    QTableWidget,
    QTableWidgetItem,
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
    check_vkd3d_release_status,
    detect_mesa_icd,
    detect_system_info,
    validate_game_dump,
)
from .proton_installer import (
    check_custom_proton_status,
    init_or_repair_prefix,
    install_custom_proton,
    install_desktop_entry,
    prefix_needs_repair,
)
from .runner import build_launch_spec, stop_wineserver

# ─────────────────────────────────────────────────────────────────────────────
# Translations (RU / EN) — zero unescaped '&' in buttons/checkables
# ─────────────────────────────────────────────────────────────────────────────

TR: dict[str, dict[str, str]] = {
    "ru": {
        "title": "VIctory-Linux",
        "subtitle": f"v{__version__} · wine-proton-fixes",
        "eyebrow": "XBOX SERIES X|S COMPATIBILITY LAYER",
        "game_title": "Grand Theft Auto VI",
        "play": "▶  Запустить игру",
        "stop": "⏹  Остановить",
        "nav_home": "Главная",
        "nav_gfx": "Графика",
        "nav_mem": "Память и FPS",
        "nav_stack": "Стек и Proton",
        "nav_log": "Лог и FPS",
        "profile_lbl": "ПРОФИЛЬ",
        "save_profile": "Сохранить",
        "new_profile": "+",
        "del_profile": "−",
        "btn_shaders": "Shaders",
        "btn_warm": "Warm PSO",
        "btn_open_cache": "Кэш",
        "btn_open_data": "Сохранения",
        "stack_proton": "Proton-VIctory-WriteWatch v3",
        "stack_vkd3d": "Release vkd3d-proton",
        "stack_mesa": "Mesa RADV UM ICD",
        "presets_hdr": "БЫСТРЫЕ ПРЕСЕТЫ",
        "paths_hdr": "ПУТИ И БИНАРНИК",
        "game_exe": "Дамп игры:",
        "victory_exe": "Бинарник VIctory:",
        "cache_dir": "Папка кэша:",
        "data_dir": "Папка сохранений:",
        "wine_prefix": "Wine-префикс:",
        "autodetect": "Автопоиск",
        "browse": "Обзор",
        "use_diag": "Diagnostics-сборка (diag/victory.exe)",
        # Page 2 — Graphics
        "gfx_title": "Графика и рендер",
        "gfx_sub": "Разрешение, Gamescope FSR/NIS, освещение Wave-4 и стек текстур 8 GiB VRAM",
        "card_display": "КОНСОЛЬ И РАЗРЕШЕНИЕ",
        "card_gamescope": "GAMESCOPE И ОВЕРЛЕИ",
        "card_wave4_vis": "WAVE-4 ВИЗУАЛ И ОСВЕЩЕНИЕ",
        "card_tex8g": "СТЕК ТЕКСТУР 8 GiB VRAM",
        "card_pacing": "ФРЕЙМПЕЙСИНГ И УПРАВЛЕНИЕ",
        "console_lbl": "Профиль консоли:",
        "unimpl_lbl": "Неизвестные импорты:",
        "out_res": "Выход (VICTORY_OUTPUT):",
        "render_scale": "Масштаб рендера:",
        "upscaler": "Внутр. апскейлер:",
        "fsr4k": "Режим FSR 4K:",
        "ffx_dir": "FidelityFX DLL:",
        "use_gamescope": "Запускать через Gamescope (720p → 1080p/1440p FSR)",
        "gs_res": "Вывод Gamescope:",
        "gs_filter": "Фильтр (-F):",
        "gs_sharp": "Резкость:",
        "gs_fps": "Лимит FPS (0 = выкл):",
        "gs_fs": "Полный экран (-f)",
        "gs_vrr": "Adaptive Sync / VRR",
        "use_mangohud": "MangoHud оверлей",
        "use_gamemode": "Feral GameMode",
        "ambient_air_lbl": "Воздушная дымка (AMBIENT_AIR):",
        "tex_room_lbl": "Бюджет текстур VRAM:",
        "frame_ms": "Интервал кадра (ms):",
        "title_fps": "Целевой FPS игры:",
        "kbm_gta": "Управление GTA на клавиатуре и мыши",
        "mouse_sens": "Чувствительность:",
        "mouse_inv": "Инверсия Y",
        # Page 3 — Memory & FPS
        "mem_title": "Память и производительность",
        "mem_sub": "Tier-2 Unified Memory (VkMemoryAliasInfoRADV), Wave-4 watch/shadow и дисциплина CPU",
        "card_um": "TIER-2 LINUX UNIFIED MEMORY",
        "card_cpu": "CPU, RUNTIME И КЭШ PSO",
        "card_watch_shadow": "WAVE-4 WATCH, SHADOW И COPY-PREP",
        "card_core_opts": "БАЗОВЫЕ ОПТИМИЗАЦИИ WAVE 1–3",
        "um_mode_lbl": "Режим Unified Memory:",
        "use_mesa_icd": "Использовать локальный Mesa RADV UM ICD (VK_DRIVER_FILES)",
        "mesa_icd_lbl": "Путь к radeon_icd.x86_64.json:",
        "um_vram_lbl": "Лимит UM VRAM (0 = авто 4/4 GiB):",
        "gpu_ro_lbl": "GPU_READONLY_SPLIT:",
        "compute_wait_lbl": "COMPUTE_WAIT_MS (≥5000):",
        "dstorage_lbl": "DSTORAGE_PRIORITY:",
        # Page 4 — Stack & Proton
        "stack_title": "Стек и кастомный Proton",
        "stack_sub": "Изолированный Proton-VIctory-WriteWatch, Wine/vkd3d-proton, переменные и предпросмотр",
        "card_proton_mgr": "PROTON-VICTORY-WRITEWATCH",
        "card_wine_env": "WINE, VKD3D-PROTON И RADV",
        "card_custom_env": "ПОЛЬЗОВАТЕЛЬСКИЕ ПЕРЕМЕННЫЕ (KEY = VALUE)",
        "card_preview": "КОМАНДА ЗАПУСКА",
        "proton_status_lbl": "Статус:",
        "base_proton": "Базовый Proton:",
        "active_proton": "Активный Proton:",
        "proton_mode": "Источник ntdll.so:",
        "ntdll_file_lbl": "Файл ntdll.so:",
        "vkd3d_dir_lbl": "Папка vkd3d-proton:",
        "install_proton": "Установить / Обновить Proton",
        "init_prefix": "Починить префикс + vkd3d",
        "refresh_status": "Обновить статус",
        "install_desktop": "Создать .desktop",
        "extra_args": "Аргументы игры (--):",
        "env_add": "+ Добавить",
        "env_del": "− Удалить",
        "copy_cmd": "Копировать команду",
        "ph_ntdll_file": "Опционально: путь к патченному ntdll.so",
        "ph_vkd3d_dir": "Папка Release -O3 vkd3d-proton (предпочитает build-rel-latest)",
        "ph_vkd3d_cfg": "Например: dxr11 (пусто = по умолчанию)",
        "ph_radv_perf": "Пусто = стандарт (оставьте ReBAR ВКЛ — не задавайте nosam)",
        "ph_extra_args": "Доп. аргументы игры (после --)",
        "pm_auto": "auto (staged v3 → GitHub Release → сборка из исходников)",
        "pm_source": "source (ValveSoftware/wine + proton-writewatch-fast.patch)",
        "pm_file": "file (указать готовый ntdll.so вручную)",
        # Page 5 — Log & Telemetry
        "log_title": "Лог и телеметрия",
        "log_sub": "Живые метрики кадров, draw calls и вывод Wine / VIctory в реальном времени",
        "kpi_fps": "FPS",
        "kpi_frame": "ВРЕМЯ КАДРА",
        "kpi_draws": "DRAW CALLS",
        "kpi_state": "СОСТОЯНИЕ",
        "log_filter": "Фильтр:",
        "log_f_all": "Все строки",
        "log_f_fps": "Только FPS / кадры",
        "log_f_warn": "Только WARN / ERROR",
        "autoscroll": "Автопрокрутка",
        "log_clear": "Очистить",
        "log_copy": "Копировать",
        "log_save": "Сохранить...",
        "status_ready": "Готов",
        "status_running": "Запущено",
        "status_saved": "Профиль сохранён",
        "status_copied": "Скопировано в буфер",
        "status_desktop": "Ярлык создан",
        "dlg_busy": "Дождитесь завершения текущей задачи.",
        "dlg_install_proton": "Proton-VIctory-WriteWatch ещё не установлен.\nУстановить его автоматически сейчас и запустить игру?",
        "dlg_no_file": "Файл не найден",
        "save_log_title": "Сохранить лог",
        "hint_code_53": "[Подсказка] Код 53 = STATUS_DLL_NOT_FOUND (0xC0000135): Wine не нашёл обязательную DLL (обычно libvkd3d-1.dll / d3d12*.dll / dxgi.dll / vcruntime140.dll). Нажмите «Починить префикс + vkd3d» во вкладке «Стек и Proton» или запустите ./setup.sh; для диагностики выберите WINEDEBUG=+loaddll.",
    },
    "en": {
        "title": "VIctory-Linux",
        "subtitle": f"v{__version__} · wine-proton-fixes",
        "eyebrow": "XBOX SERIES X|S COMPATIBILITY LAYER",
        "game_title": "Grand Theft Auto VI",
        "play": "▶  Launch Game",
        "stop": "⏹  Stop",
        "nav_home": "Play",
        "nav_gfx": "Render",
        "nav_mem": "Unified Memory",
        "nav_stack": "Proton / Stack",
        "nav_log": "Telemetry",
        "profile_lbl": "PROFILE",
        "save_profile": "Save",
        "new_profile": "+",
        "del_profile": "−",
        "btn_shaders": "Shaders",
        "btn_warm": "Warm PSO",
        "btn_open_cache": "Cache",
        "btn_open_data": "Saves",
        "stack_proton": "Proton-VIctory-WriteWatch v3",
        "stack_vkd3d": "Release vkd3d-proton",
        "stack_mesa": "Mesa RADV UM ICD",
        "presets_hdr": "QUICK PRESETS",
        "paths_hdr": "PATHS AND BINARY",
        "game_exe": "Game Dump:",
        "victory_exe": "VIctory Binary:",
        "cache_dir": "Cache Directory:",
        "data_dir": "Saves Directory:",
        "wine_prefix": "Wine Prefix:",
        "autodetect": "Auto-Detect",
        "browse": "Browse",
        "use_diag": "Diagnostics build (diag/victory.exe)",
        # Page 2 — Graphics
        "gfx_title": "Graphics and Render",
        "gfx_sub": "Resolution, Gamescope FSR/NIS, Wave-4 lighting, and 8 GiB VRAM texture stack",
        "card_display": "CONSOLE AND RESOLUTION",
        "card_gamescope": "GAMESCOPE AND OVERLAYS",
        "card_wave4_vis": "WAVE-4 VISUALS AND LIGHTING",
        "card_tex8g": "8 GiB VRAM TEXTURE STACK",
        "card_pacing": "FRAME PACING AND CONTROLS",
        "console_lbl": "Console Profile:",
        "unimpl_lbl": "Unimplemented Imports:",
        "out_res": "Output (VICTORY_OUTPUT):",
        "render_scale": "Render Scale:",
        "upscaler": "Title Upscaler:",
        "fsr4k": "FSR 4K Mode:",
        "ffx_dir": "FidelityFX DLL:",
        "use_gamescope": "Run via Gamescope (720p → 1080p/1440p FSR)",
        "gs_res": "Gamescope Output:",
        "gs_filter": "Filter (-F):",
        "gs_sharp": "Sharpness:",
        "gs_fps": "FPS Limit (0 = off):",
        "gs_fs": "Fullscreen (-f)",
        "gs_vrr": "Adaptive Sync / VRR",
        "use_mangohud": "MangoHud overlay",
        "use_gamemode": "Feral GameMode",
        "ambient_air_lbl": "Air Haze (AMBIENT_AIR):",
        "tex_room_lbl": "Texture VRAM Budget:",
        "frame_ms": "Frame Interval (ms):",
        "title_fps": "Title Target FPS:",
        "kbm_gta": "GTA PC Keyboard and Mouse controls",
        "mouse_sens": "Sensitivity:",
        "mouse_inv": "Invert Y",
        # Page 3 — Memory & FPS
        "mem_title": "Memory and Performance",
        "mem_sub": "Tier-2 Unified Memory (VkMemoryAliasInfoRADV), Wave-4 watch/shadow, and CPU discipline",
        "card_um": "TIER-2 LINUX UNIFIED MEMORY",
        "card_cpu": "CPU, RUNTIME AND PSO CACHE",
        "card_watch_shadow": "WAVE-4 WATCH, SHADOW AND COPY-PREP",
        "card_core_opts": "CORE WAVE 1–3 OPTIMIZATIONS",
        "um_mode_lbl": "Unified Memory Mode:",
        "use_mesa_icd": "Use local Mesa RADV UM ICD (VK_DRIVER_FILES)",
        "mesa_icd_lbl": "Path to radeon_icd.x86_64.json:",
        "um_vram_lbl": "UM VRAM Cap (0 = auto 4/4 GiB):",
        "gpu_ro_lbl": "GPU_READONLY_SPLIT:",
        "compute_wait_lbl": "COMPUTE_WAIT_MS (≥5000):",
        "dstorage_lbl": "DSTORAGE_PRIORITY:",
        # Page 4 — Stack & Proton
        "stack_title": "Proton and Linux Stack",
        "stack_sub": "Isolated Proton-VIctory-WriteWatch, Wine/vkd3d-proton, custom env, and command preview",
        "card_proton_mgr": "PROTON-VICTORY-WRITEWATCH",
        "card_wine_env": "WINE, VKD3D-PROTON AND RADV",
        "card_custom_env": "CUSTOM ENVIRONMENT VARIABLES (KEY = VALUE)",
        "card_preview": "GENERATED LAUNCH COMMAND",
        "proton_status_lbl": "Status:",
        "base_proton": "Base Proton:",
        "active_proton": "Active Proton:",
        "proton_mode": "ntdll.so Source:",
        "ntdll_file_lbl": "ntdll.so File:",
        "vkd3d_dir_lbl": "vkd3d-proton Dir:",
        "install_proton": "Install / Update Proton",
        "init_prefix": "Repair Prefix + vkd3d",
        "refresh_status": "Refresh Status",
        "install_desktop": "Create .desktop",
        "extra_args": "Extra Title Args (--):",
        "env_add": "+ Add",
        "env_del": "− Remove",
        "copy_cmd": "Copy Command",
        "ph_ntdll_file": "Optional: custom patched ntdll.so",
        "ph_vkd3d_dir": "Release -O3 vkd3d-proton dir (prefers build-rel-latest)",
        "ph_vkd3d_cfg": "e.g. dxr11 (empty = default)",
        "ph_radv_perf": "Empty = default (keep ReBAR ON — never set nosam)",
        "ph_extra_args": "Optional title args after --",
        "pm_auto": "auto (staged v3 → GitHub Release → build from source)",
        "pm_source": "source (ValveSoftware/wine + proton-writewatch-fast.patch)",
        "pm_file": "file (custom ntdll.so)",
        # Page 5 — Log & Telemetry
        "log_title": "Live Log and Telemetry",
        "log_sub": "Real-time frame pacing, draw counts, and Wine / VIctory output",
        "kpi_fps": "FPS",
        "kpi_frame": "FRAME TIME",
        "kpi_draws": "DRAW CALLS",
        "kpi_state": "STATE",
        "log_filter": "Filter:",
        "log_f_all": "All",
        "log_f_fps": "FPS / Frames",
        "log_f_warn": "WARN / ERROR",
        "autoscroll": "Auto-scroll",
        "log_clear": "Clear",
        "log_copy": "Copy",
        "log_save": "Save...",
        "status_ready": "Ready",
        "status_running": "Running",
        "status_saved": "Profile saved",
        "status_copied": "Copied to clipboard",
        "status_desktop": "Desktop entry created",
        "dlg_busy": "Another task is currently running.",
        "dlg_install_proton": "Proton-VIctory-WriteWatch is not installed yet.\nInstall it automatically now and launch?",
        "dlg_no_file": "File not found",
        "save_log_title": "Save Log",
        "hint_code_53": "[Hint] Exit code 53 = STATUS_DLL_NOT_FOUND (0xC0000135): Wine could not load a required DLL (usually libvkd3d-1.dll / d3d12*.dll / dxgi.dll / vcruntime140.dll). Click 'Repair Prefix + vkd3d' under Proton / Stack or run ./setup.sh; set WINEDEBUG=+loaddll to trace the exact DLL.",
    },
}

# ─────────────────────────────────────────────────────────────────────────────
# Matte Obsidian / Slate Stylesheet (Heroic / SteamOS / Linear aesthetic)
# ─────────────────────────────────────────────────────────────────────────────

STYLESHEET = """
QMainWindow, QWidget {
    background-color: #141820;
    color: #e6edf3;
    font-family: "Inter", "Noto Sans", "Segoe UI", sans-serif;
    font-size: 12.5px;
}
QFrame#Sidebar {
    background-color: #0e1116;
    border-right: 1px solid #202736;
}
QFrame#Sidebar QLabel {
    background-color: transparent;
}
QLabel#BrandTitle {
    font-size: 17px;
    font-weight: 800;
    color: #f0f6fc;
    letter-spacing: -0.3px;
}
QLabel#BrandSub {
    font-size: 11px;
    color: #8b949e;
}
QLabel#SidebarSection {
    font-size: 10px;
    font-weight: 700;
    color: #6e7681;
    letter-spacing: 0.8px;
}
QLabel#PageTitle {
    font-size: 20px;
    font-weight: 800;
    color: #f0f6fc;
}
QLabel#PageSub {
    font-size: 12px;
    color: #8b949e;
}
QLabel#CardTitle {
    font-size: 10.5px;
    font-weight: 700;
    color: #8b949e;
    letter-spacing: 0.9px;
}
QLabel#Eyebrow {
    font-size: 10px;
    font-weight: 800;
    color: #e04f33;
    letter-spacing: 1.1px;
}
QLabel#HeroTitle {
    font-size: 23px;
    font-weight: 800;
    color: #f0f6fc;
}
QLabel#Muted {
    color: #8b949e;
    font-size: 11.5px;
}
QLabel#FieldLabel {
    color: #c9d1d9;
    font-weight: 500;
}
QFrame#HeroCard {
    background-color: #1b202b;
    border: 1px solid #2a3345;
    border-radius: 12px;
}
QFrame#Card, QFrame#HealthCard, QFrame#KpiCard {
    background-color: #1b202b;
    border: 1px solid #262d3d;
    border-radius: 10px;
}
QFrame#HeroCard QLabel, QFrame#Card QLabel, QFrame#Card QCheckBox,
QFrame#HealthCard QLabel, QFrame#KpiCard QLabel {
    background-color: transparent;
}
QLabel#KpiValue {
    font-size: 22px;
    font-weight: 800;
    color: #f0f6fc;
    font-family: "JetBrains Mono", "Fira Code", monospace;
}
QLabel#KpiValueGreen {
    font-size: 22px;
    font-weight: 800;
    color: #22c55e;
    font-family: "JetBrains Mono", "Fira Code", monospace;
}
QPushButton#NavBtn {
    background-color: transparent;
    border: none;
    border-left: 3px solid transparent;
    border-radius: 6px;
    padding: 9px 12px;
    text-align: left;
    color: #8b949e;
    font-size: 13px;
    font-weight: 600;
}
QPushButton#NavBtn:hover {
    background-color: #161b24;
    color: #e6edf3;
}
QPushButton#NavBtn:checked {
    background-color: #1b202b;
    color: #f0f6fc;
    border-left: 3px solid #e04f33;
}
QPushButton {
    background-color: #212836;
    border: 1px solid #30394d;
    border-radius: 7px;
    padding: 6px 12px;
    color: #e6edf3;
    font-weight: 600;
}
QPushButton:hover {
    background-color: #2a3345;
    border-color: #414e68;
}
QPushButton:pressed {
    background-color: #1a202c;
}
QPushButton:disabled {
    background-color: #181d26;
    color: #545d68;
    border-color: #232a38;
}
QPushButton#PlayButton {
    background-color: #e04f33;
    border: 1px solid #f06246;
    color: #ffffff;
    font-size: 14px;
    font-weight: 800;
    padding: 11px 24px;
    border-radius: 8px;
}
QPushButton#PlayButton:hover {
    background-color: #f06246;
}
QPushButton#PlayButton:pressed {
    background-color: #c74127;
}
QPushButton#StopButton {
    background-color: #b91c1c;
    border: 1px solid #ef4444;
    color: #ffffff;
    font-size: 14px;
    font-weight: 800;
    padding: 11px 22px;
    border-radius: 8px;
}
QPushButton#SecondaryBtn {
    background-color: #141820;
    border: 1px solid #2d3648;
    border-radius: 7px;
    padding: 6px 11px;
    color: #c9d1d9;
    font-size: 12px;
    font-weight: 600;
}
QPushButton#SecondaryBtn:hover {
    background-color: #242c3b;
    color: #f0f6fc;
    border-color: #435069;
}
QPushButton#PresetButton {
    background-color: #151a23;
    border: 1px solid #283142;
    border-radius: 8px;
    padding: 9px 10px;
    text-align: left;
    color: #e6edf3;
    font-size: 12px;
    font-weight: 600;
}
QPushButton#PresetButton:hover {
    background-color: #202736;
    border-color: #e04f33;
}
QPushButton#LangPill {
    background-color: #171c25;
    border: 1px solid #2a3345;
    border-radius: 6px;
    padding: 5px 10px;
    color: #c9d1d9;
    font-size: 11.5px;
    font-weight: 700;
}
QPushButton#LangPill:hover {
    border-color: #e04f33;
    color: #f0f6fc;
}
QLineEdit, QComboBox, QSpinBox, QPlainTextEdit, QTableWidget {
    background-color: #0f131a;
    border: 1px solid #283142;
    border-radius: 6px;
    padding: 6px 9px;
    color: #e6edf3;
    selection-background-color: #e04f33;
    selection-color: #ffffff;
}
QLineEdit:focus, QComboBox:focus, QSpinBox:focus, QPlainTextEdit:focus {
    border-color: #e04f33;
}
QComboBox::drop-down {
    border: none;
    width: 22px;
}
QComboBox QAbstractItemView {
    background-color: #161b24;
    border: 1px solid #2e384b;
    color: #e6edf3;
    selection-background-color: #e04f33;
}
QLabel#PillOk {
    background-color: #112a1d;
    color: #22c55e;
    border: 1px solid #1d4d33;
    border-radius: 10px;
    padding: 2px 9px;
    font-size: 11px;
    font-weight: 700;
}
QLabel#PillWarn {
    background-color: #2d210b;
    color: #f59e0b;
    border: 1px solid #594013;
    border-radius: 10px;
    padding: 2px 9px;
    font-size: 11px;
    font-weight: 700;
}
QLabel#PillMuted {
    background-color: #151a23;
    color: #94a3b8;
    border: 1px solid #293245;
    border-radius: 10px;
    padding: 2px 9px;
    font-size: 11px;
    font-weight: 600;
}
QCheckBox {
    spacing: 8px;
    color: #d8dee6;
}
QCheckBox::indicator {
    width: 16px;
    height: 16px;
    border-radius: 4px;
    border: 1px solid #3c475d;
    background-color: #0f131a;
}
QCheckBox::indicator:checked {
    background-color: #e04f33;
    border-color: #f06246;
}
QCheckBox:disabled {
    color: #545d68;
}
QSlider::groove:horizontal {
    height: 5px;
    background: #0f131a;
    border: 1px solid #283142;
    border-radius: 3px;
}
QSlider::handle:horizontal {
    background: #e04f33;
    width: 14px;
    margin: -5px 0;
    border-radius: 7px;
}
QHeaderView::section {
    background-color: #151a23;
    color: #8b949e;
    padding: 6px;
    border: none;
    border-bottom: 1px solid #262d3d;
    font-weight: 700;
    font-size: 11px;
}
QScrollArea {
    border: none;
    background-color: #141820;
}
QScrollArea > QWidget > QWidget {
    background-color: #141820;
}
QScrollBar:vertical {
    background: #141820;
    width: 8px;
    margin: 0;
}
QScrollBar::handle:vertical {
    background: #2b3446;
    min-height: 28px;
    border-radius: 4px;
}
QScrollBar::handle:vertical:hover {
    background: #3d4961;
}
QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical {
    height: 0;
}
QScrollBar:horizontal {
    background: #141820;
    height: 8px;
    margin: 0;
}
QScrollBar::handle:horizontal {
    background: #2b3446;
    min-width: 28px;
    border-radius: 4px;
}
QScrollBar::add-line:horizontal, QScrollBar::sub-line:horizontal {
    width: 0;
}
QProgressBar {
    border: 1px solid #262d3d;
    border-radius: 4px;
    background-color: #0f131a;
    height: 6px;
    text-align: center;
}
QProgressBar::chunk {
    background-color: #e04f33;
    border-radius: 3px;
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
            self.log_line.emit(f"[ERROR] Failed to launch process: {e}")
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
# UI Helpers
# ─────────────────────────────────────────────────────────────────────────────


def _make_card(title_label: QLabel | None = None, name: str = "Card") -> tuple[QFrame, QVBoxLayout]:
    frame = QFrame()
    frame.setObjectName(name)
    lay = QVBoxLayout(frame)
    lay.setContentsMargins(16, 14, 16, 14)
    lay.setSpacing(10)
    if title_label is not None:
        title_label.setObjectName("CardTitle")
        lay.addWidget(title_label)
    return frame, lay


def _repolish(widget: QWidget, obj_name: str) -> None:
    widget.setObjectName(obj_name)
    widget.style().unpolish(widget)
    widget.style().polish(widget)


# ─────────────────────────────────────────────────────────────────────────────
# Main Window
# ─────────────────────────────────────────────────────────────────────────────


class LauncherWindow(QMainWindow):
    def __init__(self) -> None:
        super().__init__()
        self.setStyleSheet(STYLESHEET)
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

        self.setMinimumSize(1080, 700)
        self.resize(1220, 780)
        self._build_ui()
        self._populate_profile_combo()
        self._load_profile_into_ui(self.state.current_profile())
        self._refresh_stack_health()
        self._apply_language()
        self._update_cmd_preview()
        self.btn_play.setFocus()

    def t(self, key: str) -> str:
        return TR.get(self.lang, TR["ru"]).get(key, key)

    # ── UI Construction ───────────────────────────────────────────────────────

    def _build_ui(self) -> None:
        central = QWidget()
        self.setCentralWidget(central)
        root = QHBoxLayout(central)
        root.setContentsMargins(0, 0, 0, 0)
        root.setSpacing(0)

        # ── Left Navigation Sidebar (216px fixed) ──
        sidebar = QFrame()
        sidebar.setObjectName("Sidebar")
        sidebar.setFixedWidth(216)
        sb = QVBoxLayout(sidebar)
        sb.setContentsMargins(14, 18, 14, 14)
        sb.setSpacing(12)

        brand_box = QVBoxLayout()
        brand_box.setSpacing(2)
        self.lbl_brand = QLabel("VIctory-Linux")
        self.lbl_brand.setObjectName("BrandTitle")
        self.lbl_brand_sub = QLabel(f"v{__version__} · wine-proton-fixes")
        self.lbl_brand_sub.setObjectName("BrandSub")
        brand_box.addWidget(self.lbl_brand)
        brand_box.addWidget(self.lbl_brand_sub)
        sb.addLayout(brand_box)

        # Profile selector block
        prof_box = QVBoxLayout()
        prof_box.setSpacing(6)
        self.lbl_profile_sec = QLabel()
        self.lbl_profile_sec.setObjectName("SidebarSection")
        prof_box.addWidget(self.lbl_profile_sec)

        self.cmb_profile = QComboBox()
        self.cmb_profile.setStyleSheet("padding: 5px 6px; font-size: 11.5px;")
        self.cmb_profile.currentTextChanged.connect(self._on_profile_selected)
        prof_box.addWidget(self.cmb_profile)

        p_btns = QHBoxLayout()
        p_btns.setSpacing(6)
        self.btn_save_prof = QPushButton()
        self.btn_save_prof.setObjectName("SecondaryBtn")
        self.btn_save_prof.clicked.connect(self._save_current_profile)
        self.btn_new_prof = QPushButton("+")
        self.btn_new_prof.setObjectName("SecondaryBtn")
        self.btn_new_prof.setFixedWidth(30)
        self.btn_new_prof.clicked.connect(self._create_new_profile)
        self.btn_del_prof = QPushButton("−")
        self.btn_del_prof.setObjectName("SecondaryBtn")
        self.btn_del_prof.setFixedWidth(30)
        self.btn_del_prof.clicked.connect(self._delete_current_profile)
        p_btns.addWidget(self.btn_save_prof, 1)
        p_btns.addWidget(self.btn_new_prof)
        p_btns.addWidget(self.btn_del_prof)
        prof_box.addLayout(p_btns)
        sb.addLayout(prof_box)

        # Divider
        div = QFrame()
        div.setFrameShape(QFrame.Shape.HLine)
        div.setStyleSheet("background-color: #202736; max-height: 1px;")
        sb.addWidget(div)

        # 5 Nav items
        self.nav_group = QButtonGroup(self)
        self.nav_group.setExclusive(True)
        self.nav_buttons: list[QPushButton] = []
        nav_lay = QVBoxLayout()
        nav_lay.setSpacing(4)
        for idx in range(5):
            btn = QPushButton()
            btn.setObjectName("NavBtn")
            btn.setCheckable(True)
            btn.clicked.connect(lambda _=False, i=idx: self.set_page(i))
            self.nav_group.addButton(btn, idx)
            self.nav_buttons.append(btn)
            nav_lay.addWidget(btn)
        self.nav_buttons[0].setChecked(True)
        sb.addLayout(nav_lay)

        sb.addStretch(1)

        # Progress indicator (for background Proton/prefix tasks)
        self.progress = QProgressBar()
        self.progress.setTextVisible(False)
        self.progress.setVisible(False)
        sb.addWidget(self.progress)

        # Sidebar Footer: RU/EN pill + Status + Hardware summary
        self.btn_lang = QPushButton("RU  /  EN")
        self.btn_lang.setObjectName("LangPill")
        self.btn_lang.clicked.connect(self._toggle_language)
        sb.addWidget(self.btn_lang)

        self.lbl_status = QLabel()
        self.lbl_status.setObjectName("Muted")
        self.lbl_status.setWordWrap(True)
        sb.addWidget(self.lbl_status)

        vram_gb = f"{self.sys_info.vram_mib / 1024:.0f} GiB" if self.sys_info.vram_mib else "VRAM ?"
        short_gpu = self.sys_info.gpu_name.replace("AMD Radeon ", "").split("(")[0].strip() or "GPU"
        self.lbl_hw_footer = QLabel(
            f"{short_gpu} · {vram_gb}\n"
            f"{self.sys_info.cpu_threads}T · {self.sys_info.ram_gib:.0f} GiB RAM\n"
            f"{self.sys_info.monitor_w}×{self.sys_info.monitor_h} @ {self.sys_info.monitor_hz}Hz"
        )
        self.lbl_hw_footer.setStyleSheet("color: #6e7681; font-size: 10.5px; line-height: 1.35;")
        sb.addWidget(self.lbl_hw_footer)

        root.addWidget(sidebar)

        # ── Main Stacked Pages ──
        self.pages = QStackedWidget()
        self.pages.addWidget(self._build_home_page())
        self.pages.addWidget(self._build_gfx_page())
        self.pages.addWidget(self._build_mem_page())
        self.pages.addWidget(self._build_stack_page())
        self.pages.addWidget(self._build_log_page())
        root.addWidget(self.pages, 1)

    def set_page(self, index: int) -> None:
        self.pages.setCurrentIndex(index)
        if 0 <= index < len(self.nav_buttons):
            self.nav_buttons[index].setChecked(True)

    def _scrollable(self, inner: QWidget) -> QScrollArea:
        sc = QScrollArea()
        sc.setWidgetResizable(True)
        sc.setFrameShape(QFrame.Shape.NoFrame)
        sc.setWidget(inner)
        return sc

    # ── Page 1: Play / Dashboard ──────────────────────────────────────────────

    def _build_home_page(self) -> QWidget:
        page = QWidget()
        lay = QVBoxLayout(page)
        lay.setContentsMargins(24, 20, 24, 20)
        lay.setSpacing(14)

        # Hero Banner
        hero = QFrame()
        hero.setObjectName("HeroCard")
        hl = QHBoxLayout(hero)
        hl.setContentsMargins(22, 18, 22, 18)
        hl.setSpacing(16)

        left_col = QVBoxLayout()
        left_col.setSpacing(6)
        self.lbl_eyebrow = QLabel()
        self.lbl_eyebrow.setObjectName("Eyebrow")
        self.lbl_game_title = QLabel()
        self.lbl_game_title.setObjectName("HeroTitle")
        left_col.addWidget(self.lbl_eyebrow)
        left_col.addWidget(self.lbl_game_title)

        pills_row = QHBoxLayout()
        pills_row.setSpacing(6)
        vram_txt = f"{self.sys_info.vram_mib / 1024:.0f} GiB VRAM" if self.sys_info.vram_mib else "VRAM ?"
        short_gpu = self.sys_info.gpu_name.split("(")[0].strip() or "AMD GPU"
        short_cpu = re.sub(r"\(R\)|\(TM\)|CPU.*", "", self.sys_info.cpu_model).strip() or "CPU"
        for text, style_name in [
            (f"{short_gpu} · {vram_txt}", "PillMuted"),
            (f"{short_cpu} · {self.sys_info.cpu_threads}T", "PillMuted"),
            (f"{self.sys_info.monitor_w}×{self.sys_info.monitor_h}@{self.sys_info.monitor_hz}Hz", "PillMuted"),
            ("ntsync" if self.sys_info.has_ntsync else "no ntsync", "PillOk" if self.sys_info.has_ntsync else "PillWarn"),
        ]:
            p = QLabel(text)
            p.setObjectName(style_name)
            pills_row.addWidget(p)
        pills_row.addStretch(1)
        left_col.addLayout(pills_row)
        hl.addLayout(left_col, 1)

        # Right Action Column
        act_col = QVBoxLayout()
        act_col.setSpacing(8)
        act_col.setAlignment(Qt.AlignmentFlag.AlignRight | Qt.AlignmentFlag.AlignVCenter)

        play_row = QHBoxLayout()
        play_row.setSpacing(8)
        self.btn_play = QPushButton()
        self.btn_play.setObjectName("PlayButton")
        self.btn_play.setMinimumWidth(190)
        self.btn_play.setMinimumHeight(44)
        self.btn_play.clicked.connect(lambda: self._start_action("run"))
        self.btn_stop = QPushButton()
        self.btn_stop.setObjectName("StopButton")
        self.btn_stop.setMinimumWidth(150)
        self.btn_stop.setMinimumHeight(44)
        self.btn_stop.setVisible(False)
        self.btn_stop.clicked.connect(self._stop_running)
        play_row.addWidget(self.btn_play)
        play_row.addWidget(self.btn_stop)
        act_col.addLayout(play_row)

        sub_row = QHBoxLayout()
        sub_row.setSpacing(6)
        self.btn_shaders = QPushButton()
        self.btn_shaders.setObjectName("SecondaryBtn")
        self.btn_shaders.clicked.connect(lambda: self._start_action("shaders"))
        self.btn_warm = QPushButton()
        self.btn_warm.setObjectName("SecondaryBtn")
        self.btn_warm.clicked.connect(lambda: self._start_action("warm"))
        self.btn_open_cache = QPushButton()
        self.btn_open_cache.setObjectName("SecondaryBtn")
        self.btn_open_cache.clicked.connect(lambda: self._open_folder(self.ed_cache_dir.text()))
        self.btn_open_data = QPushButton()
        self.btn_open_data.setObjectName("SecondaryBtn")
        self.btn_open_data.clicked.connect(lambda: self._open_folder(self.ed_data_dir.text()))
        for b in [self.btn_shaders, self.btn_warm, self.btn_open_cache, self.btn_open_data]:
            sub_row.addWidget(b)
        act_col.addLayout(sub_row)
        hl.addLayout(act_col)
        lay.addWidget(hero)

        # 3-Card Stack Health Strip
        health_row = QHBoxLayout()
        health_row.setSpacing(12)

        def _health_card() -> tuple[QFrame, QLabel, QLabel, QLabel]:
            card = QFrame()
            card.setObjectName("HealthCard")
            cl = QVBoxLayout(card)
            cl.setContentsMargins(14, 12, 14, 12)
            cl.setSpacing(6)
            top = QHBoxLayout()
            lbl_t = QLabel()
            lbl_t.setStyleSheet("font-weight: 700; color: #f0f6fc; font-size: 12.5px;")
            pill = QLabel()
            pill.setObjectName("PillMuted")
            top.addWidget(lbl_t, 1)
            top.addWidget(pill)
            sub = QLabel()
            sub.setObjectName("Muted")
            sub.setWordWrap(True)
            cl.addLayout(top)
            cl.addWidget(sub)
            return card, lbl_t, pill, sub

        c_pr, self.lbl_hc_proton_t, self.pill_hc_proton, self.lbl_hc_proton_s = _health_card()
        c_vk, self.lbl_hc_vkd3d_t, self.pill_hc_vkd3d, self.lbl_hc_vkd3d_s = _health_card()
        c_ms, self.lbl_hc_mesa_t, self.pill_hc_mesa, self.lbl_hc_mesa_s = _health_card()
        for c in (c_pr, c_vk, c_ms):
            health_row.addWidget(c, 1)
        lay.addLayout(health_row)

        # Presets Card
        self.lbl_presets_hdr = QLabel()
        presets_card, p_card_lay = _make_card(self.lbl_presets_hdr)
        p_row = QHBoxLayout()
        p_row.setSpacing(8)
        self.preset_buttons: dict[str, QPushButton] = {}
        preset_defs = [
            ("balanced_8g", "8 GiB Balanced\nSeries S · UM · 720p FSR"),
            ("max_fps_8g", "8 GiB Max FPS\nSeries S · 75% FSR"),
            ("safe_low_vram", "Safe / Low VRAM\nSeries S · 67% Safe"),
            ("high_12g", "12+ GiB Quality\nSeries X · 1080p Native"),
            ("diagnostics", "Diagnostics\ndiag build · Counters"),
        ]
        for pid, text in preset_defs:
            btn = QPushButton(text)
            btn.setObjectName("PresetButton")
            btn.clicked.connect(lambda _=False, p=pid: self._apply_preset(p))
            self.preset_buttons[pid] = btn
            p_row.addWidget(btn, 1)
        p_card_lay.addLayout(p_row)
        lay.addWidget(presets_card)

        # Paths & Binary Card
        self.lbl_paths_hdr = QLabel()
        paths_card, pc_lay = _make_card(self.lbl_paths_hdr)
        g = QGridLayout()
        g.setHorizontalSpacing(10)
        g.setVerticalSpacing(8)

        self.lbl_game_exe = QLabel()
        self.lbl_game_exe.setObjectName("FieldLabel")
        self.ed_game_exe = QLineEdit()
        self.ed_game_exe.textChanged.connect(self._on_paths_changed)
        self.btn_browse_game = QPushButton()
        self.btn_browse_game.setObjectName("SecondaryBtn")
        self.btn_browse_game.clicked.connect(self._browse_game_exe)
        self.btn_autodetect = QPushButton()
        self.btn_autodetect.clicked.connect(self._run_autodetect)

        dump_row = QHBoxLayout()
        self.lbl_dump_badge = QLabel()
        self.lbl_dump_badge.setObjectName("PillMuted")
        dump_row.addWidget(self.lbl_dump_badge)
        dump_row.addStretch(1)

        self.lbl_victory_exe = QLabel()
        self.lbl_victory_exe.setObjectName("FieldLabel")
        self.ed_victory_exe = QLineEdit()
        self.ed_victory_exe.textChanged.connect(self._on_ui_changed)
        self.btn_browse_victory = QPushButton()
        self.btn_browse_victory.setObjectName("SecondaryBtn")
        self.btn_browse_victory.clicked.connect(self._browse_victory_exe)
        self.chk_use_diag = QCheckBox()
        self.chk_use_diag.toggled.connect(self._on_diag_toggled)

        self.lbl_cache_dir = QLabel()
        self.lbl_cache_dir.setObjectName("FieldLabel")
        self.ed_cache_dir = QLineEdit()
        self.ed_cache_dir.textChanged.connect(self._on_ui_changed)
        self.btn_browse_cache = QPushButton()
        self.btn_browse_cache.setObjectName("SecondaryBtn")
        self.btn_browse_cache.clicked.connect(lambda: self._browse_dir(self.ed_cache_dir))

        self.lbl_data_dir = QLabel()
        self.lbl_data_dir.setObjectName("FieldLabel")
        self.ed_data_dir = QLineEdit()
        self.ed_data_dir.textChanged.connect(self._on_ui_changed)
        self.btn_browse_data = QPushButton()
        self.btn_browse_data.setObjectName("SecondaryBtn")
        self.btn_browse_data.clicked.connect(lambda: self._browse_dir(self.ed_data_dir))

        self.lbl_wine_prefix = QLabel()
        self.lbl_wine_prefix.setObjectName("FieldLabel")
        self.ed_wine_prefix = QLineEdit()
        self.ed_wine_prefix.textChanged.connect(self._on_paths_changed)
        self.btn_browse_pfx = QPushButton()
        self.btn_browse_pfx.setObjectName("SecondaryBtn")
        self.btn_browse_pfx.clicked.connect(lambda: self._browse_dir(self.ed_wine_prefix))

        g.addWidget(self.lbl_game_exe, 0, 0)
        g.addWidget(self.ed_game_exe, 0, 1)
        g.addWidget(self.btn_browse_game, 0, 2)
        g.addWidget(self.btn_autodetect, 0, 3)
        g.addLayout(dump_row, 1, 1, 1, 3)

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

        pc_lay.addLayout(g)
        lay.addWidget(paths_card)
        lay.addStretch(1)
        return self._scrollable(page)

    # ── Page 2: Graphics & Render (2-column card layout) ──────────────────────

    def _build_gfx_page(self) -> QWidget:
        page = QWidget()
        lay = QVBoxLayout(page)
        lay.setContentsMargins(24, 20, 24, 20)
        lay.setSpacing(14)

        self.lbl_gfx_title = QLabel()
        self.lbl_gfx_title.setObjectName("PageTitle")
        self.lbl_gfx_sub = QLabel()
        self.lbl_gfx_sub.setObjectName("PageSub")
        lay.addWidget(self.lbl_gfx_title)
        lay.addWidget(self.lbl_gfx_sub)

        cols = QHBoxLayout()
        cols.setSpacing(14)
        left_col = QVBoxLayout()
        left_col.setSpacing(14)
        right_col = QVBoxLayout()
        right_col.setSpacing(14)

        # Left 1: Console & Internal Resolution
        self.lbl_card_display = QLabel()
        c_disp, dl = _make_card(self.lbl_card_display)
        df = QFormLayout()
        df.setSpacing(9)
        self.cmb_console = QComboBox()
        self.cmb_console.addItem("Xbox Series S (series-s · 8 GiB UM)", "series-s")
        self.cmb_console.addItem("Xbox Series X (series-x · 12+ GiB)", "series-x")
        self.cmb_console.currentIndexChanged.connect(self._on_ui_changed)

        self.cmb_unimpl = QComboBox()
        self.cmb_unimpl.addItem("trap (default)", "trap")
        self.cmb_unimpl.addItem("zero (stub 0)", "zero")
        self.cmb_unimpl.currentIndexChanged.connect(self._on_ui_changed)

        self.cmb_output = QComboBox()
        for m in OUTPUT_MODES:
            self.cmb_output.addItem(f"{m} (8 GiB)" if m == "1280x720" else m, m)
        self.cmb_output.currentIndexChanged.connect(self._on_ui_changed)

        self.cmb_scale = QComboBox()
        for val, lbl in [
            ("auto", "auto"),
            ("0.5", "0.50 (50%)"),
            ("0.67", "0.67 (67%)"),
            ("0.75", "0.75 (75%)"),
            ("0.85", "0.85 (85%)"),
            ("1.0", "1.00 (Native)"),
        ]:
            self.cmb_scale.addItem(lbl, val)
        self.cmb_scale.setEditable(True)
        self.cmb_scale.currentTextChanged.connect(self._on_ui_changed)

        self.cmb_upscaler = QComboBox()
        self.cmb_upscaler.addItem("auto", "auto")
        self.cmb_upscaler.addItem("6 — Title Temporal", "6")
        self.cmb_upscaler.addItem("7 — AMD FidelityFX", "7")
        self.cmb_upscaler.currentIndexChanged.connect(self._on_ui_changed)

        self.cmb_fsr4k = QComboBox()
        self.cmb_fsr4k.addItem("0 — Off", "0")
        self.cmb_fsr4k.addItem("quality (1440p → 4K)", "quality")
        self.cmb_fsr4k.addItem("balanced (1270p → 4K)", "balanced")
        self.cmb_fsr4k.addItem("performance (1080p → 4K)", "performance")
        self.cmb_fsr4k.currentIndexChanged.connect(self._on_ui_changed)

        ffx_row = QHBoxLayout()
        self.ed_ffx_dir = QLineEdit()
        self.ed_ffx_dir.setPlaceholderText("amd_fidelityfx_upscaler_dx12.dll dir")
        self.ed_ffx_dir.textChanged.connect(self._on_ui_changed)
        btn_ffx = QPushButton("...")
        btn_ffx.setObjectName("SecondaryBtn")
        btn_ffx.setFixedWidth(34)
        btn_ffx.clicked.connect(lambda: self._browse_dir(self.ed_ffx_dir))
        ffx_row.addWidget(self.ed_ffx_dir, 1)
        ffx_row.addWidget(btn_ffx)

        self.lbl_console = QLabel()
        self.lbl_unimpl = QLabel()
        self.lbl_out_res = QLabel()
        self.lbl_render_scale = QLabel()
        self.lbl_upscaler = QLabel()
        self.lbl_fsr4k = QLabel()
        self.lbl_ffx_dir = QLabel()
        df.addRow(self.lbl_console, self.cmb_console)
        df.addRow(self.lbl_unimpl, self.cmb_unimpl)
        df.addRow(self.lbl_out_res, self.cmb_output)
        df.addRow(self.lbl_render_scale, self.cmb_scale)
        df.addRow(self.lbl_upscaler, self.cmb_upscaler)
        df.addRow(self.lbl_fsr4k, self.cmb_fsr4k)
        df.addRow(self.lbl_ffx_dir, ffx_row)
        dl.addLayout(df)
        left_col.addWidget(c_disp)

        # Left 2: Gamescope & Overlays
        self.lbl_card_gs = QLabel()
        c_gs, gsl = _make_card(self.lbl_card_gs)
        self.chk_gamescope = QCheckBox()
        self.chk_gamescope.setEnabled(self.sys_info.has_gamescope)
        self.chk_gamescope.toggled.connect(self._on_ui_changed)
        gsl.addWidget(self.chk_gamescope)

        gsf = QFormLayout()
        gsf.setSpacing(8)
        res_row = QHBoxLayout()
        res_row.setSpacing(6)
        self.spn_gs_w = QSpinBox()
        self.spn_gs_w.setRange(640, 7680)
        self.spn_gs_w.valueChanged.connect(self._on_ui_changed)
        self.spn_gs_h = QSpinBox()
        self.spn_gs_h.setRange(360, 4320)
        self.spn_gs_h.valueChanged.connect(self._on_ui_changed)
        btn_1080 = QPushButton("1080p")
        btn_1080.setObjectName("SecondaryBtn")
        btn_1080.clicked.connect(lambda: self._set_gs_res(1920, 1080))
        btn_1440 = QPushButton("1440p")
        btn_1440.setObjectName("SecondaryBtn")
        btn_1440.clicked.connect(lambda: self._set_gs_res(2560, 1440))
        res_row.addWidget(self.spn_gs_w)
        res_row.addWidget(QLabel("×"))
        res_row.addWidget(self.spn_gs_h)
        res_row.addWidget(btn_1080)
        res_row.addWidget(btn_1440)

        self.cmb_gs_filter = QComboBox()
        for f in GAMESCOPE_FILTERS:
            self.cmb_gs_filter.addItem(f.upper(), f)
        self.cmb_gs_filter.currentIndexChanged.connect(self._on_ui_changed)

        sharp_row = QHBoxLayout()
        self.sld_gs_sharp = QSlider(Qt.Orientation.Horizontal)
        self.sld_gs_sharp.setRange(0, 20)
        self.lbl_gs_sharp_val = QLabel("5")
        self.lbl_gs_sharp_val.setFixedWidth(22)
        self.sld_gs_sharp.valueChanged.connect(
            lambda v: (self.lbl_gs_sharp_val.setText(str(v)), self._on_ui_changed())
        )
        sharp_row.addWidget(self.sld_gs_sharp, 1)
        sharp_row.addWidget(self.lbl_gs_sharp_val)

        self.spn_gs_fps = QSpinBox()
        self.spn_gs_fps.setRange(0, 360)
        self.spn_gs_fps.valueChanged.connect(self._on_ui_changed)

        self.lbl_gs_res = QLabel()
        self.lbl_gs_filter = QLabel()
        self.lbl_gs_sharp = QLabel()
        self.lbl_gs_fps = QLabel()
        gsf.addRow(self.lbl_gs_res, res_row)
        gsf.addRow(self.lbl_gs_filter, self.cmb_gs_filter)
        gsf.addRow(self.lbl_gs_sharp, sharp_row)
        gsf.addRow(self.lbl_gs_fps, self.spn_gs_fps)
        gsl.addLayout(gsf)

        gs_flags = QGridLayout()
        gs_flags.setSpacing(6)
        self.chk_gs_fs = QCheckBox()
        self.chk_gs_fs.toggled.connect(self._on_ui_changed)
        self.chk_gs_vrr = QCheckBox()
        self.chk_gs_vrr.toggled.connect(self._on_ui_changed)
        self.chk_mangohud = QCheckBox()
        self.chk_mangohud.setEnabled(self.sys_info.has_mangohud)
        self.chk_mangohud.toggled.connect(self._on_ui_changed)
        self.chk_gamemode = QCheckBox()
        self.chk_gamemode.setEnabled(self.sys_info.has_gamemode)
        self.chk_gamemode.toggled.connect(self._on_ui_changed)
        gs_flags.addWidget(self.chk_gs_fs, 0, 0)
        gs_flags.addWidget(self.chk_gs_vrr, 0, 1)
        gs_flags.addWidget(self.chk_mangohud, 1, 0)
        gs_flags.addWidget(self.chk_gamemode, 1, 1)
        gsl.addLayout(gs_flags)
        left_col.addWidget(c_gs)
        left_col.addStretch(1)

        # Right 1: Wave-4 Visuals & Lighting
        self.lbl_card_w4v = QLabel()
        c_w4v, w4l = _make_card(self.lbl_card_w4v)
        self.chk_dual_source = QCheckBox("VICTORY_DUAL_SOURCE=1 (Dual-Source Blending)")
        self.chk_sampler_order = QCheckBox("VICTORY_SAMPLER_ORDER=1 (Canonical Sampler Order)")
        self.chk_twin_exact = QCheckBox("VICTORY_TWIN_EXACT=1 (Exact Raw Buffer Twins)")
        self.chk_indirect_rest = QCheckBox("VICTORY_INDIRECT_REST=1 (Rest Indirect Args; off on Wine)")
        self.chk_amb_spec = QCheckBox("VICTORY_AMBIENT_SPECULAR=1,0 (Specular Ray-Miss)")
        self.chk_amb_normals = QCheckBox("VICTORY_AMBIENT_NORMALS/CAMERA=title (Eyes / Interiors)")
        for cb in (
            self.chk_dual_source,
            self.chk_sampler_order,
            self.chk_twin_exact,
            self.chk_indirect_rest,
            self.chk_amb_spec,
            self.chk_amb_normals,
        ):
            cb.toggled.connect(self._on_ui_changed)
            w4l.addWidget(cb)
        air_row = QHBoxLayout()
        self.lbl_ambient_air = QLabel()
        self.ed_ambient_air = QLineEdit()
        self.ed_ambient_air.setMaximumWidth(90)
        self.ed_ambient_air.setPlaceholderText("1.5")
        self.ed_ambient_air.textChanged.connect(self._on_ui_changed)
        air_row.addWidget(self.lbl_ambient_air)
        air_row.addWidget(self.ed_ambient_air)
        air_row.addStretch(1)
        w4l.addLayout(air_row)
        right_col.addWidget(c_w4v)

        # Right 2: 8 GiB VRAM & Texture Stack
        self.lbl_card_tex = QLabel()
        c_tex, tl = _make_card(self.lbl_card_tex)
        self.chk_pc_holes = QCheckBox("VICTORY_PC_HOLES=1 (Free Unused Host Texture Holes)")
        self.chk_tex_in_pc = QCheckBox("VICTORY_TEXTURES_IN_PC=1 (Cold Textures in PC RAM)")
        self.chk_over_cap = QCheckBox("VICTORY_OVER_CAP_RELAX=1 (Relax Mip Caps when VRAM Free)")
        self.chk_room_real = QCheckBox("VICTORY_ROOM_REAL=1 (Real 256 MiB VRAM Safety Headroom)")
        for cb in (self.chk_pc_holes, self.chk_tex_in_pc, self.chk_over_cap, self.chk_room_real):
            cb.toggled.connect(self._on_ui_changed)
            tl.addWidget(cb)
        tr_row = QHBoxLayout()
        self.lbl_tex_room = QLabel()
        self.spn_tex_room = QSpinBox()
        self.spn_tex_room.setRange(50, 98)
        self.spn_tex_room.setSuffix("%")
        self.spn_tex_room.valueChanged.connect(self._on_ui_changed)
        tr_row.addWidget(self.lbl_tex_room)
        tr_row.addWidget(self.spn_tex_room)
        tr_row.addStretch(1)
        tl.addLayout(tr_row)
        right_col.addWidget(c_tex)

        # Right 3: Frame Pacing & KBM Controls
        self.lbl_card_pacing = QLabel()
        c_pac, pl = _make_card(self.lbl_card_pacing)
        pf = QFormLayout()
        pf.setSpacing(8)
        self.ed_frame_ms = QLineEdit()
        self.ed_frame_ms.setPlaceholderText("empty = 30 FPS | 16.667 = 60 FPS")
        self.ed_frame_ms.textChanged.connect(self._on_ui_changed)
        self.ed_title_fps = QLineEdit()
        self.ed_title_fps.setPlaceholderText("empty = auto | off / 30 / 60")
        self.ed_title_fps.textChanged.connect(self._on_ui_changed)
        self.lbl_frame_ms = QLabel()
        self.lbl_title_fps = QLabel()
        pf.addRow(self.lbl_frame_ms, self.ed_frame_ms)
        pf.addRow(self.lbl_title_fps, self.ed_title_fps)
        pl.addLayout(pf)

        self.chk_kbm_gta = QCheckBox()
        self.chk_kbm_gta.toggled.connect(self._on_ui_changed)
        pl.addWidget(self.chk_kbm_gta)
        kbm_row = QHBoxLayout()
        self.lbl_mouse_sens = QLabel()
        self.ed_mouse_sens = QLineEdit()
        self.ed_mouse_sens.setMaximumWidth(75)
        self.ed_mouse_sens.textChanged.connect(self._on_ui_changed)
        self.chk_mouse_inv = QCheckBox()
        self.chk_mouse_inv.toggled.connect(self._on_ui_changed)
        kbm_row.addWidget(self.lbl_mouse_sens)
        kbm_row.addWidget(self.ed_mouse_sens)
        kbm_row.addWidget(self.chk_mouse_inv)
        kbm_row.addStretch(1)
        pl.addLayout(kbm_row)
        right_col.addWidget(c_pac)
        right_col.addStretch(1)

        cols.addLayout(left_col, 1)
        cols.addLayout(right_col, 1)
        lay.addLayout(cols)
        return self._scrollable(page)

    # ── Page 3: Memory & FPS (Unified Memory + Wave-4 Watch/Shadow) ──────────

    def _build_mem_page(self) -> QWidget:
        page = QWidget()
        lay = QVBoxLayout(page)
        lay.setContentsMargins(24, 20, 24, 20)
        lay.setSpacing(14)

        self.lbl_mem_title = QLabel()
        self.lbl_mem_title.setObjectName("PageTitle")
        self.lbl_mem_sub = QLabel()
        self.lbl_mem_sub.setObjectName("PageSub")
        lay.addWidget(self.lbl_mem_title)
        lay.addWidget(self.lbl_mem_sub)

        cols = QHBoxLayout()
        cols.setSpacing(14)
        left_col = QVBoxLayout()
        left_col.setSpacing(14)
        right_col = QVBoxLayout()
        right_col.setSpacing(14)

        # Left 1: Tier-2 Unified Memory
        self.lbl_card_um = QLabel()
        c_um, uml = _make_card(self.lbl_card_um)
        umf = QFormLayout()
        umf.setSpacing(9)
        self.cmb_um_mode = QComboBox()
        self.cmb_um_mode.setSizeAdjustPolicy(QComboBox.SizeAdjustPolicy.AdjustToMinimumContentsLengthWithIcon)
        self.cmb_um_mode.addItem("auto (Recommended · RADV UM)", "auto")
        self.cmb_um_mode.addItem("1 — Force Unified Memory", "1")
        self.cmb_um_mode.addItem("0 — Disable (Wave-4 fallback)", "0")
        self.cmb_um_mode.currentIndexChanged.connect(self._on_um_changed)

        self.spn_um_vram = QSpinBox()
        self.spn_um_vram.setRange(0, 32768)
        self.spn_um_vram.setSingleStep(512)
        self.spn_um_vram.setSuffix(" MiB")
        self.spn_um_vram.valueChanged.connect(self._on_ui_changed)

        icd_row = QHBoxLayout()
        self.ed_mesa_icd = QLineEdit()
        self.ed_mesa_icd.setPlaceholderText("/mnt/d_drive/mesa-victory-radv/radeon_icd.x86_64.json")
        self.ed_mesa_icd.textChanged.connect(self._on_um_changed)
        btn_icd = QPushButton("...")
        btn_icd.setObjectName("SecondaryBtn")
        btn_icd.setFixedWidth(34)
        btn_icd.clicked.connect(self._browse_mesa_icd)
        icd_row.addWidget(self.ed_mesa_icd, 1)
        icd_row.addWidget(btn_icd)

        self.lbl_um_mode = QLabel()
        self.lbl_um_vram = QLabel()
        self.lbl_mesa_icd = QLabel()
        umf.addRow(self.lbl_um_mode, self.cmb_um_mode)
        umf.addRow(self.lbl_um_vram, self.spn_um_vram)
        umf.addRow(self.lbl_mesa_icd, icd_row)
        uml.addLayout(umf)

        self.chk_use_mesa_icd = QCheckBox()
        self.chk_use_mesa_icd.toggled.connect(self._on_um_changed)
        self.chk_port_private = QCheckBox("VICTORY_PORT_PRIVATE=1 (Opt-in <4 GiB userptr + 64B GPU canary)")
        self.chk_port_private.toggled.connect(self._on_ui_changed)
        self.chk_pipeline_book = QCheckBox("VICTORY_PIPELINE_BOOK=1 (Record PSOs for warm --used)")
        self.chk_pipeline_book.toggled.connect(self._on_ui_changed)
        uml.addWidget(self.chk_use_mesa_icd)
        uml.addWidget(self.chk_port_private)
        uml.addWidget(self.chk_pipeline_book)
        left_col.addWidget(c_um)

        # Left 2: CPU, Runtime & PSO Cache
        self.lbl_card_cpu = QLabel()
        c_cpu, cpul = _make_card(self.lbl_card_cpu)
        self.chk_glibc_rseq = QCheckBox("GLIBC_TUNABLES=glibc.pthread.rseq=0 (Prevent Wine rseq stalls)")
        self.chk_pipe_low = QCheckBox("VICTORY_PIPELINE_LOWEST=1 (Low-priority PSO workers)")
        self.chk_no_wd = QCheckBox("VICTORY_NO_WATCHDOG=1 (Disable 15s RAGE load watchdog)")
        self.chk_alloc_trim = QCheckBox("VICTORY_ALLOCATOR_TRIM=1 (Trim command allocators every 30s)")
        self.chk_file_cache = QCheckBox("VICTORY_FILE_CACHE=1 (Linux page cache for .rpf reads)")
        self.chk_map_same = QCheckBox("VICTORY_MAP_SAME=1 (Skip redundant page remaps)")
        self.chk_lib = QCheckBox("VICTORY_LIBRARY=1 (ID3D12PipelineLibrary disk cache)")
        self.chk_lib_later = QCheckBox("VICTORY_LIBRARY_STORE_LATER=1 (Async PSO cache store)")
        for cb in (
            self.chk_glibc_rseq,
            self.chk_pipe_low,
            self.chk_no_wd,
            self.chk_alloc_trim,
            self.chk_file_cache,
            self.chk_map_same,
            self.chk_lib,
            self.chk_lib_later,
        ):
            cb.toggled.connect(self._on_ui_changed)
            cpul.addWidget(cb)

        cf = QFormLayout()
        cf.setSpacing(8)
        self.spn_compute_wait = QSpinBox()
        self.spn_compute_wait.setRange(5000, 60000)
        self.spn_compute_wait.setSingleStep(1000)
        self.spn_compute_wait.setSuffix(" ms")
        self.spn_compute_wait.valueChanged.connect(self._on_ui_changed)
        self.spn_dstorage_prio = QSpinBox()
        self.spn_dstorage_prio.setRange(-2, 1)
        self.spn_dstorage_prio.valueChanged.connect(self._on_ui_changed)
        self.lbl_compute_wait = QLabel()
        self.lbl_dstorage = QLabel()
        cf.addRow(self.lbl_compute_wait, self.spn_compute_wait)
        cf.addRow(self.lbl_dstorage, self.spn_dstorage_prio)
        cpul.addLayout(cf)
        left_col.addWidget(c_cpu)
        left_col.addStretch(1)

        # Right 1: Wave-4 Watch / Shadow / Copy-Prep
        self.lbl_card_ws = QLabel()
        c_ws, wsl = _make_card(self.lbl_card_ws)
        self.chk_send_avx2 = QCheckBox("VICTORY_SEND_AVX2=1 (AVX2 Shadow Page Diff / Take)")
        self.chk_card_direct = QCheckBox("VICTORY_CARD_WINDOWS_DIRECT=1 (Direct Card Windows)")
        self.chk_wc_keep = QCheckBox("VICTORY_WC_KEEP_STORES=1 (Retain WC GPU Stores)")
        self.chk_watch_fast = QCheckBox("VICTORY_WATCH_FAST=1 (Lean VEH / Fast Write-Watch)")
        self.chk_commit_backoff = QCheckBox("VICTORY_COMMIT_BACKOFF=1 (Commit Headroom Backoff)")
        self.chk_wc_no_back = QCheckBox("VICTORY_WC_NO_BACK=1 (Skip WC Readbacks Safely)")
        self.chk_card_cpu = QCheckBox("VICTORY_CARD_CPU_HEAP=1 (Zero-GTT Host Heap Mirrors)")
        self.chk_send_changed = QCheckBox("VICTORY_SEND_CHANGED=1 (Dword-Diff VRAM Upload)")
        for cb in (
            self.chk_send_avx2,
            self.chk_card_direct,
            self.chk_wc_keep,
            self.chk_watch_fast,
            self.chk_commit_backoff,
            self.chk_wc_no_back,
            self.chk_card_cpu,
            self.chk_send_changed,
        ):
            cb.toggled.connect(self._on_ui_changed)
            wsl.addWidget(cb)
        ro_row = QHBoxLayout()
        self.lbl_gpu_ro = QLabel()
        self.cmb_gpu_ro = QComboBox()
        self.cmb_gpu_ro.addItem("auto (on with SEND_CHANGED=1)", "auto")
        self.cmb_gpu_ro.addItem("1 (force on)", "1")
        self.cmb_gpu_ro.addItem("0 (off)", "0")
        self.cmb_gpu_ro.currentIndexChanged.connect(self._on_ui_changed)
        ro_row.addWidget(self.lbl_gpu_ro)
        ro_row.addWidget(self.cmb_gpu_ro, 1)
        wsl.addLayout(ro_row)
        right_col.addWidget(c_ws)

        # Right 2: Core Wave 1–3 Shader & Barrier Optimizations
        self.lbl_card_core = QLabel()
        c_core, cl = _make_card(self.lbl_card_core)
        self.chk_early_depth = QCheckBox("VICTORY_EARLY_DEPTH=1 (Hardware Early-Z / Hi-Z)")
        self.chk_link_mesh = QCheckBox("VICTORY_LINK_MESH=1 (32 KiB Mesh+PS Pruning)")
        self.chk_clamp_enh = QCheckBox("VICTORY_CLAMP_ENHANCED=1 (D3D12 Enhanced Barriers)")
        self.chk_mesh_1d = QCheckBox("VICTORY_MESH_ONE_DIM=1 (1D Mesh Fix for Beaches/Terrain)")
        self.chk_fetch_guard = QCheckBox("VICTORY_FETCH_GUARD=1 (Cross-Queue RDNA2 TDR Guard)")
        self.chk_front_fast = QCheckBox("VICTORY_FRONT_FAST=1 (Parallel Longest-First Refresh)")
        self.chk_port_desc = QCheckBox("VICTORY_PORT_DESCRIPTORS=1 (Direct Descriptor Tracking)")
        self.chk_port_guard = QCheckBox("VICTORY_PORT_GUARD=1 (Shared-Lock Page Guards)")
        self.chk_port_journal = QCheckBox("VICTORY_PORT_JOURNAL=1 (Sharded Write-Watch Journal)")
        for cb in (
            self.chk_early_depth,
            self.chk_link_mesh,
            self.chk_clamp_enh,
            self.chk_mesh_1d,
            self.chk_fetch_guard,
            self.chk_front_fast,
            self.chk_port_desc,
            self.chk_port_guard,
            self.chk_port_journal,
        ):
            cb.toggled.connect(self._on_ui_changed)
            cl.addWidget(cb)
        right_col.addWidget(c_core)
        right_col.addStretch(1)

        cols.addLayout(left_col, 1)
        cols.addLayout(right_col, 1)
        lay.addLayout(cols)
        return self._scrollable(page)

    # ── Page 4: Proton & Stack ────────────────────────────────────────────────

    def _build_stack_page(self) -> QWidget:
        page = QWidget()
        lay = QVBoxLayout(page)
        lay.setContentsMargins(24, 20, 24, 20)
        lay.setSpacing(14)

        self.lbl_stack_title = QLabel()
        self.lbl_stack_title.setObjectName("PageTitle")
        self.lbl_stack_sub = QLabel()
        self.lbl_stack_sub.setObjectName("PageSub")
        lay.addWidget(self.lbl_stack_title)
        lay.addWidget(self.lbl_stack_sub)

        # Proton Manager Card
        self.lbl_card_pm = QLabel()
        c_pm, pml = _make_card(self.lbl_card_pm)
        pmf = QFormLayout()
        pmf.setSpacing(9)

        self.lbl_proton_details = QLabel()
        self.lbl_proton_details.setWordWrap(True)
        self.lbl_proton_details.setStyleSheet(
            "padding: 10px 12px; background-color: #0f131a; border: 1px solid #262d3d; "
            "border-radius: 6px; font-family: monospace; font-size: 11.5px; color: #c9d1d9;"
        )

        self.cmb_base_proton = QComboBox()
        self.cmb_base_proton.setEditable(True)
        for p in self.sys_info.base_proton_paths:
            self.cmb_base_proton.addItem(p)

        ap_row = QHBoxLayout()
        self.ed_active_proton = QLineEdit()
        self.ed_active_proton.textChanged.connect(self._on_ui_changed)
        btn_br_p = QPushButton("...")
        btn_br_p.setObjectName("SecondaryBtn")
        btn_br_p.setFixedWidth(34)
        btn_br_p.clicked.connect(lambda: self._browse_dir(self.ed_active_proton))
        ap_row.addWidget(self.ed_active_proton, 1)
        ap_row.addWidget(btn_br_p)

        self.cmb_proton_mode = QComboBox()
        self.cmb_proton_mode.addItem("auto (staged v3 → GitHub Release → build from source)", "auto")
        self.cmb_proton_mode.addItem("source (ValveSoftware/wine + proton-writewatch-fast.patch)", "source")
        self.cmb_proton_mode.addItem("file (custom ntdll.so)", "file")

        ntdll_row = QHBoxLayout()
        self.ed_ntdll_file = QLineEdit()
        self.ed_ntdll_file.setPlaceholderText("Optional: custom patched ntdll.so")
        btn_ntdll = QPushButton("...")
        btn_ntdll.setObjectName("SecondaryBtn")
        btn_ntdll.setFixedWidth(34)
        btn_ntdll.clicked.connect(self._browse_ntdll)
        ntdll_row.addWidget(self.ed_ntdll_file, 1)
        ntdll_row.addWidget(btn_ntdll)

        vkd_row = QHBoxLayout()
        self.ed_vkd3d_dir = QLineEdit(self.detected.get("vkd3d_dir", ""))
        self.ed_vkd3d_dir.setPlaceholderText("Release -O3 vkd3d-proton dir (prefers build-rel-latest)")
        self.ed_vkd3d_dir.textChanged.connect(self._refresh_stack_health)
        btn_vkd = QPushButton("...")
        btn_vkd.setObjectName("SecondaryBtn")
        btn_vkd.setFixedWidth(34)
        btn_vkd.clicked.connect(lambda: self._browse_dir(self.ed_vkd3d_dir))
        vkd_row.addWidget(self.ed_vkd3d_dir, 1)
        vkd_row.addWidget(btn_vkd)

        self.lbl_p_status = QLabel()
        self.lbl_base_proton = QLabel()
        self.lbl_active_proton = QLabel()
        self.lbl_proton_mode = QLabel()
        self.lbl_ntdll_file = QLabel()
        self.lbl_vkd3d_dir = QLabel()
        pmf.addRow(self.lbl_p_status, self.lbl_proton_details)
        pmf.addRow(self.lbl_base_proton, self.cmb_base_proton)
        pmf.addRow(self.lbl_active_proton, ap_row)
        pmf.addRow(self.lbl_proton_mode, self.cmb_proton_mode)
        pmf.addRow(self.lbl_ntdll_file, ntdll_row)
        pmf.addRow(self.lbl_vkd3d_dir, vkd_row)
        pml.addLayout(pmf)

        act_row = QHBoxLayout()
        act_row.setSpacing(8)
        self.btn_install_proton = QPushButton()
        self.btn_install_proton.clicked.connect(lambda _=False: self._install_custom_proton_async(False))
        self.btn_init_prefix = QPushButton()
        self.btn_init_prefix.setObjectName("SecondaryBtn")
        self.btn_init_prefix.clicked.connect(self._init_prefix_async)
        self.btn_refresh_proton = QPushButton()
        self.btn_refresh_proton.setObjectName("SecondaryBtn")
        self.btn_refresh_proton.clicked.connect(self._refresh_stack_health)
        self.btn_desktop = QPushButton()
        self.btn_desktop.setObjectName("SecondaryBtn")
        self.btn_desktop.clicked.connect(self._install_desktop)
        for b in (self.btn_install_proton, self.btn_init_prefix, self.btn_refresh_proton, self.btn_desktop):
            act_row.addWidget(b)
        act_row.addStretch(1)
        pml.addLayout(act_row)
        lay.addWidget(c_pm)

        # Wine / vkd3d / RADV Environment Card
        self.lbl_card_wine = QLabel()
        c_wine, wl = _make_card(self.lbl_card_wine)
        wf = QFormLayout()
        wf.setSpacing(8)
        self.ed_winedebug = QLineEdit()
        self.ed_winedebug.textChanged.connect(self._on_ui_changed)
        self.ed_overrides = QLineEdit()
        self.ed_overrides.textChanged.connect(self._on_ui_changed)
        self.ed_vkd3d_cfg = QLineEdit()
        self.ed_vkd3d_cfg.setPlaceholderText("e.g. dxr11 (empty = default)")
        self.ed_vkd3d_cfg.textChanged.connect(self._on_ui_changed)
        self.ed_radv_perf = QLineEdit()
        self.ed_radv_perf.setPlaceholderText("Empty = default (keep ReBAR ON — never set nosam)")
        self.ed_radv_perf.textChanged.connect(self._on_ui_changed)
        self.cmb_log_lvl = QComboBox()
        for lv in ("info", "warn", "error", "debug"):
            self.cmb_log_lvl.addItem(lv, lv)
        self.cmb_log_lvl.currentIndexChanged.connect(self._on_ui_changed)
        self.ed_extra_args = QLineEdit()
        self.ed_extra_args.setPlaceholderText("Optional title args after --")
        self.ed_extra_args.textChanged.connect(self._on_ui_changed)

        sync_row = QHBoxLayout()
        self.chk_no_esync = QCheckBox("PROTON_NO_ESYNC=1")
        self.chk_no_esync.toggled.connect(self._on_ui_changed)
        self.chk_no_fsync = QCheckBox("PROTON_NO_FSYNC=1")
        self.chk_no_fsync.toggled.connect(self._on_ui_changed)
        sync_row.addWidget(self.chk_no_esync)
        sync_row.addWidget(self.chk_no_fsync)
        sync_row.addStretch(1)

        self.lbl_extra_args = QLabel()
        wf.addRow("WINEDEBUG:", self.ed_winedebug)
        wf.addRow("WINEDLLOVERRIDES:", self.ed_overrides)
        wf.addRow("VKD3D_CONFIG:", self.ed_vkd3d_cfg)
        wf.addRow("RADV_PERFTEST:", self.ed_radv_perf)
        wf.addRow("VICTORY_LOG:", self.cmb_log_lvl)
        wf.addRow(self.lbl_extra_args, self.ed_extra_args)
        wf.addRow("", sync_row)
        wl.addLayout(wf)
        lay.addWidget(c_wine)

        # Custom Env Table Card
        self.lbl_card_cenv = QLabel()
        c_ce, cel = _make_card(self.lbl_card_cenv)
        self.tbl_env = QTableWidget(0, 3)
        self.tbl_env.setHorizontalHeaderLabels(["On", "KEY", "VALUE"])
        self.tbl_env.horizontalHeader().setSectionResizeMode(0, QHeaderView.ResizeMode.ResizeToContents)
        self.tbl_env.horizontalHeader().setSectionResizeMode(1, QHeaderView.ResizeMode.Interactive)
        self.tbl_env.horizontalHeader().setSectionResizeMode(2, QHeaderView.ResizeMode.Stretch)
        self.tbl_env.setColumnWidth(1, 240)
        self.tbl_env.setMinimumHeight(115)
        self.tbl_env.itemChanged.connect(self._on_ui_changed)
        cel.addWidget(self.tbl_env)

        env_btns = QHBoxLayout()
        self.btn_add_env = QPushButton()
        self.btn_add_env.setObjectName("SecondaryBtn")
        self.btn_add_env.clicked.connect(self._add_env_row)
        self.btn_del_env = QPushButton()
        self.btn_del_env.setObjectName("SecondaryBtn")
        self.btn_del_env.clicked.connect(self._del_env_row)
        env_btns.addWidget(self.btn_add_env)
        env_btns.addWidget(self.btn_del_env)
        env_btns.addStretch(1)
        cel.addLayout(env_btns)
        lay.addWidget(c_ce)

        # Command Preview Card
        self.lbl_card_prev = QLabel()
        c_pr, prl = _make_card(self.lbl_card_prev)
        self.txt_preview = QPlainTextEdit()
        self.txt_preview.setReadOnly(True)
        self.txt_preview.setFont(QFont("monospace", 10))
        self.txt_preview.setMaximumHeight(120)
        prl.addWidget(self.txt_preview)
        self.btn_copy_cmd = QPushButton()
        self.btn_copy_cmd.setObjectName("SecondaryBtn")
        self.btn_copy_cmd.clicked.connect(self._copy_cmd_preview)
        prl.addWidget(self.btn_copy_cmd, 0, Qt.AlignmentFlag.AlignRight)
        lay.addWidget(c_pr)
        lay.addStretch(1)
        return self._scrollable(page)

    # ── Page 5: Live Log & Telemetry ──────────────────────────────────────────

    def _build_log_page(self) -> QWidget:
        page = QWidget()
        lay = QVBoxLayout(page)
        lay.setContentsMargins(24, 20, 24, 20)
        lay.setSpacing(14)

        self.lbl_log_title = QLabel()
        self.lbl_log_title.setObjectName("PageTitle")
        self.lbl_log_sub = QLabel()
        self.lbl_log_sub.setObjectName("PageSub")
        lay.addWidget(self.lbl_log_title)
        lay.addWidget(self.lbl_log_sub)

        # 4 KPI Cards Row
        kpi_row = QHBoxLayout()
        kpi_row.setSpacing(12)

        def _kpi_card(val_name: str = "KpiValue") -> tuple[QFrame, QLabel, QLabel]:
            card = QFrame()
            card.setObjectName("KpiCard")
            kl = QVBoxLayout(card)
            kl.setContentsMargins(16, 12, 16, 12)
            kl.setSpacing(4)
            lbl_k = QLabel()
            lbl_k.setObjectName("CardTitle")
            lbl_v = QLabel("—")
            lbl_v.setObjectName(val_name)
            kl.addWidget(lbl_k)
            kl.addWidget(lbl_v)
            return card, lbl_k, lbl_v

        k1, self.lbl_kpi_fps_t, self.lbl_kpi_fps_v = _kpi_card("KpiValueGreen")
        k2, self.lbl_kpi_ms_t, self.lbl_kpi_ms_v = _kpi_card()
        k3, self.lbl_kpi_draws_t, self.lbl_kpi_draws_v = _kpi_card()
        k4, self.lbl_kpi_state_t, self.lbl_kpi_state_v = _kpi_card()
        for k in (k1, k2, k3, k4):
            kpi_row.addWidget(k, 1)
        lay.addLayout(kpi_row)

        # Log controls + output card
        log_card, ll = _make_card(None)
        ctrl = QHBoxLayout()
        ctrl.setSpacing(8)
        self.lbl_log_filter = QLabel()
        self.cmb_log_filter = QComboBox()
        self.cmb_log_filter.addItem("All", "all")
        self.cmb_log_filter.addItem("FPS / Frames", "fps")
        self.cmb_log_filter.addItem("WARN / ERROR", "warn")
        self.cmb_log_filter.currentIndexChanged.connect(self._refilter_log)
        self.chk_autoscroll = QCheckBox("Auto-scroll")
        self.chk_autoscroll.setChecked(True)
        self.btn_log_clear = QPushButton()
        self.btn_log_clear.setObjectName("SecondaryBtn")
        self.btn_log_clear.clicked.connect(self._clear_log)
        self.btn_log_copy = QPushButton()
        self.btn_log_copy.setObjectName("SecondaryBtn")
        self.btn_log_copy.clicked.connect(self._copy_log)
        self.btn_log_save = QPushButton()
        self.btn_log_save.setObjectName("SecondaryBtn")
        self.btn_log_save.clicked.connect(self._save_log)

        ctrl.addWidget(self.lbl_log_filter)
        ctrl.addWidget(self.cmb_log_filter)
        ctrl.addWidget(self.chk_autoscroll)
        ctrl.addStretch(1)
        ctrl.addWidget(self.btn_log_clear)
        ctrl.addWidget(self.btn_log_copy)
        ctrl.addWidget(self.btn_log_save)
        ll.addLayout(ctrl)

        self.txt_log = QPlainTextEdit()
        self.txt_log.setReadOnly(True)
        self.txt_log.setFont(QFont("monospace", 10))
        self.txt_log.setMaximumBlockCount(6000)
        ll.addWidget(self.txt_log, 1)
        lay.addWidget(log_card, 1)
        return page

    # ── Language ──────────────────────────────────────────────────────────────

    def _apply_language(self) -> None:
        self.setWindowTitle(f"{self.t('title')}  v{__version__}")
        self.lbl_brand.setText(self.t("title"))
        self.lbl_brand_sub.setText(self.t("subtitle"))
        self.lbl_profile_sec.setText(self.t("profile_lbl"))
        self.btn_save_prof.setText(self.t("save_profile"))
        self.btn_new_prof.setText(self.t("new_profile"))
        self.btn_del_prof.setText(self.t("del_profile"))
        self.btn_lang.setText("RU  /  en" if self.lang == "ru" else "ru  /  EN")

        nav_keys = ("nav_home", "nav_gfx", "nav_mem", "nav_stack", "nav_log")
        for btn, key in zip(self.nav_buttons, nav_keys):
            btn.setText(self.t(key))

        # Page 1
        self.lbl_eyebrow.setText(self.t("eyebrow"))
        self.lbl_game_title.setText(self.t("game_title"))
        self.btn_play.setText(self.t("play"))
        self.btn_stop.setText(self.t("stop"))
        self.btn_shaders.setText(self.t("btn_shaders"))
        self.btn_warm.setText(self.t("btn_warm"))
        self.btn_open_cache.setText(self.t("btn_open_cache"))
        self.btn_open_data.setText(self.t("btn_open_data"))
        self.lbl_hc_proton_t.setText(self.t("stack_proton"))
        self.lbl_hc_vkd3d_t.setText(self.t("stack_vkd3d"))
        self.lbl_hc_mesa_t.setText(self.t("stack_mesa"))
        self.lbl_presets_hdr.setText(self.t("presets_hdr"))
        self.lbl_paths_hdr.setText(self.t("paths_hdr"))
        self.lbl_game_exe.setText(self.t("game_exe"))
        self.lbl_victory_exe.setText(self.t("victory_exe"))
        self.lbl_cache_dir.setText(self.t("cache_dir"))
        self.lbl_data_dir.setText(self.t("data_dir"))
        self.lbl_wine_prefix.setText(self.t("wine_prefix"))
        self.btn_autodetect.setText(self.t("autodetect"))
        for b in (
            self.btn_browse_game,
            self.btn_browse_victory,
            self.btn_browse_cache,
            self.btn_browse_data,
            self.btn_browse_pfx,
        ):
            b.setText(self.t("browse"))
        self.chk_use_diag.setText(self.t("use_diag"))

        # Page 2
        self.lbl_gfx_title.setText(self.t("gfx_title"))
        self.lbl_gfx_sub.setText(self.t("gfx_sub"))
        self.lbl_card_display.setText(self.t("card_display"))
        self.lbl_card_gs.setText(self.t("card_gamescope"))
        self.lbl_card_w4v.setText(self.t("card_wave4_vis"))
        self.lbl_card_tex.setText(self.t("card_tex8g"))
        self.lbl_card_pacing.setText(self.t("card_pacing"))
        self.lbl_console.setText(self.t("console_lbl"))
        self.lbl_unimpl.setText(self.t("unimpl_lbl"))
        self.lbl_out_res.setText(self.t("out_res"))
        self.lbl_render_scale.setText(self.t("render_scale"))
        self.lbl_upscaler.setText(self.t("upscaler"))
        self.lbl_fsr4k.setText(self.t("fsr4k"))
        self.lbl_ffx_dir.setText(self.t("ffx_dir"))
        self.chk_gamescope.setText(self.t("use_gamescope"))
        self.lbl_gs_res.setText(self.t("gs_res"))
        self.lbl_gs_filter.setText(self.t("gs_filter"))
        self.lbl_gs_sharp.setText(self.t("gs_sharp"))
        self.lbl_gs_fps.setText(self.t("gs_fps"))
        self.chk_gs_fs.setText(self.t("gs_fs"))
        self.chk_gs_vrr.setText(self.t("gs_vrr"))
        self.chk_mangohud.setText(self.t("use_mangohud"))
        self.chk_gamemode.setText(self.t("use_gamemode"))
        self.lbl_ambient_air.setText(self.t("ambient_air_lbl"))
        self.lbl_tex_room.setText(self.t("tex_room_lbl"))
        self.lbl_frame_ms.setText(self.t("frame_ms"))
        self.lbl_title_fps.setText(self.t("title_fps"))
        self.chk_kbm_gta.setText(self.t("kbm_gta"))
        self.lbl_mouse_sens.setText(self.t("mouse_sens"))
        self.chk_mouse_inv.setText(self.t("mouse_inv"))

        # Page 3
        self.lbl_mem_title.setText(self.t("mem_title"))
        self.lbl_mem_sub.setText(self.t("mem_sub"))
        self.lbl_card_um.setText(self.t("card_um"))
        self.lbl_card_cpu.setText(self.t("card_cpu"))
        self.lbl_card_ws.setText(self.t("card_watch_shadow"))
        self.lbl_card_core.setText(self.t("card_core_opts"))
        self.lbl_um_mode.setText(self.t("um_mode_lbl"))
        self.chk_use_mesa_icd.setText(self.t("use_mesa_icd"))
        self.lbl_mesa_icd.setText(self.t("mesa_icd_lbl"))
        self.lbl_um_vram.setText(self.t("um_vram_lbl"))
        self.lbl_gpu_ro.setText(self.t("gpu_ro_lbl"))
        self.lbl_compute_wait.setText(self.t("compute_wait_lbl"))
        self.lbl_dstorage.setText(self.t("dstorage_lbl"))

        # Page 4
        self.lbl_stack_title.setText(self.t("stack_title"))
        self.lbl_stack_sub.setText(self.t("stack_sub"))
        self.lbl_card_pm.setText(self.t("card_proton_mgr"))
        self.lbl_card_wine.setText(self.t("card_wine_env"))
        self.lbl_card_cenv.setText(self.t("card_custom_env"))
        self.lbl_card_prev.setText(self.t("card_preview"))
        self.lbl_p_status.setText(self.t("proton_status_lbl"))
        self.lbl_base_proton.setText(self.t("base_proton"))
        self.lbl_active_proton.setText(self.t("active_proton"))
        self.lbl_proton_mode.setText(self.t("proton_mode"))
        self.lbl_ntdll_file.setText(self.t("ntdll_file_lbl"))
        self.lbl_vkd3d_dir.setText(self.t("vkd3d_dir_lbl"))
        self.btn_install_proton.setText(self.t("install_proton"))
        self.btn_init_prefix.setText(self.t("init_prefix"))
        self.btn_refresh_proton.setText(self.t("refresh_status"))
        self.btn_desktop.setText(self.t("install_desktop"))
        self.lbl_extra_args.setText(self.t("extra_args"))
        self.btn_add_env.setText(self.t("env_add"))
        self.btn_del_env.setText(self.t("env_del"))
        self.btn_copy_cmd.setText(self.t("copy_cmd"))

        # Page 5
        self.lbl_log_title.setText(self.t("log_title"))
        self.lbl_log_sub.setText(self.t("log_sub"))
        self.lbl_kpi_fps_t.setText(self.t("kpi_fps"))
        self.lbl_kpi_ms_t.setText(self.t("kpi_frame"))
        self.lbl_kpi_draws_t.setText(self.t("kpi_draws"))
        self.lbl_kpi_state_t.setText(self.t("kpi_state"))
        self.lbl_log_filter.setText(self.t("log_filter"))
        self.btn_log_clear.setText(self.t("log_clear"))
        self.btn_log_copy.setText(self.t("log_copy"))
        self.btn_log_save.setText(self.t("log_save"))
        self.chk_autoscroll.setText(self.t("autoscroll"))
        self.cmb_log_filter.setItemText(0, self.t("log_f_all"))
        self.cmb_log_filter.setItemText(1, self.t("log_f_fps"))
        self.cmb_log_filter.setItemText(2, self.t("log_f_warn"))
        self.cmb_proton_mode.setItemText(0, self.t("pm_auto"))
        self.cmb_proton_mode.setItemText(1, self.t("pm_source"))
        self.cmb_proton_mode.setItemText(2, self.t("pm_file"))
        self.ed_ntdll_file.setPlaceholderText(self.t("ph_ntdll_file"))
        self.ed_vkd3d_dir.setPlaceholderText(self.t("ph_vkd3d_dir"))
        self.ed_vkd3d_cfg.setPlaceholderText(self.t("ph_vkd3d_cfg"))
        self.ed_radv_perf.setPlaceholderText(self.t("ph_radv_perf"))
        self.ed_extra_args.setPlaceholderText(self.t("ph_extra_args"))

        self._update_dump_badge()
        self._refresh_stack_health()
        if self._proc_thread is None and self._task_thread is None:
            self.lbl_status.setText(self.t("status_ready"))
            self.lbl_kpi_state_v.setText(self.t("status_ready"))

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

        # Tier-2 UM & Mesa ICD
        self._set_combo_data(self.cmb_um_mode, cfg.um_mode)
        self.spn_um_vram.setValue(max(0, int(cfg.um_vram_mb)))
        icd = cfg.mesa_icd_path.strip() or self.detected.get("mesa_icd", "")
        self.ed_mesa_icd.setText(icd)
        self.chk_use_mesa_icd.setChecked(cfg.use_mesa_icd)
        self.chk_port_private.setChecked(cfg.port_private)
        self.chk_pipeline_book.setChecked(cfg.pipeline_book)
        self.chk_glibc_rseq.setChecked(cfg.glibc_disable_rseq)

        # Wave-4A visuals & 8 GiB textures
        self.chk_dual_source.setChecked(cfg.dual_source)
        self.chk_sampler_order.setChecked(cfg.sampler_order)
        self.chk_twin_exact.setChecked(cfg.twin_exact)
        self.chk_indirect_rest.setChecked(cfg.indirect_rest)
        self.chk_amb_spec.setChecked(cfg.ambient_specular)
        self.ed_ambient_air.setText(cfg.ambient_air)
        self.chk_amb_normals.setChecked(cfg.ambient_title_normals)
        self.chk_pc_holes.setChecked(cfg.pc_holes)
        self.chk_tex_in_pc.setChecked(cfg.textures_in_pc)
        self.chk_over_cap.setChecked(cfg.over_cap_relax)

        # Wave-4B watch / shadow
        self.chk_send_avx2.setChecked(cfg.send_avx2)
        self.chk_card_direct.setChecked(cfg.card_windows_direct)
        self.chk_wc_keep.setChecked(cfg.wc_keep_stores)
        self.chk_watch_fast.setChecked(cfg.watch_fast)
        self.chk_commit_backoff.setChecked(cfg.commit_backoff)

        # Core Wave 1–3 switches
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
        for ed in (
            self.ed_game_exe,
            self.ed_victory_exe,
            self.ed_cache_dir,
            self.ed_data_dir,
            self.ed_wine_prefix,
            self.ed_active_proton,
            self.ed_mesa_icd,
            self.ed_vkd3d_dir,
            self.ed_ffx_dir,
        ):
            ed.setCursorPosition(0)
        self._update_dump_badge()
        self._refresh_stack_health()
        self._update_cmd_preview()

    def _collect_profile_from_ui(self) -> ProfileConfig:
        scale_data = self.cmb_scale.currentData()
        scale_val = (
            str(scale_data)
            if scale_data and self.cmb_scale.currentText() == self.cmb_scale.itemText(self.cmb_scale.currentIndex())
            else self.cmb_scale.currentText().strip()
        )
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
            console_profile=str(self.cmb_console.currentData() or "series-s"),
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
            mesa_icd_path=self.ed_mesa_icd.text().strip(),
            use_mesa_icd=self.chk_use_mesa_icd.isChecked(),
            um_mode=str(self.cmb_um_mode.currentData() or "auto"),
            um_vram_mb=self.spn_um_vram.value(),
            port_private=self.chk_port_private.isChecked(),
            pipeline_book=self.chk_pipeline_book.isChecked(),
            glibc_disable_rseq=self.chk_glibc_rseq.isChecked(),
            dual_source=self.chk_dual_source.isChecked(),
            sampler_order=self.chk_sampler_order.isChecked(),
            twin_exact=self.chk_twin_exact.isChecked(),
            indirect_rest=self.chk_indirect_rest.isChecked(),
            ambient_specular=self.chk_amb_spec.isChecked(),
            ambient_air=self.ed_ambient_air.text().strip() or "1.5",
            ambient_title_normals=self.chk_amb_normals.isChecked(),
            pc_holes=self.chk_pc_holes.isChecked(),
            textures_in_pc=self.chk_tex_in_pc.isChecked(),
            over_cap_relax=self.chk_over_cap.isChecked(),
            send_avx2=self.chk_send_avx2.isChecked(),
            card_windows_direct=self.chk_card_direct.isChecked(),
            wc_keep_stores=self.chk_wc_keep.isChecked(),
            watch_fast=self.chk_watch_fast.isChecked(),
            commit_backoff=self.chk_commit_backoff.isChecked(),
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

    def _on_um_changed(self, *_args) -> None:
        if self._loading_ui:
            return
        self._refresh_stack_health()
        self._update_cmd_preview()

    def _on_paths_changed(self, *_args) -> None:
        self._update_dump_badge()
        self._refresh_stack_health()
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
        self.lbl_status.setText(f"{self.t('status_saved')}: {prof.name}")

    def _create_new_profile(self) -> None:
        title = "Новый профиль" if self.lang == "ru" else "New Profile"
        prompt = "Имя профиля:" if self.lang == "ru" else "Profile name:"
        name, ok = QInputDialog.getText(self, title, prompt)
        if ok and name.strip():
            prof = self._collect_profile_from_ui()
            prof.name = name.strip()
            self.state.set_profile(prof)
            self.state.save()
            self._populate_profile_combo()
            self.lbl_status.setText(f"+ {prof.name}")

    def _delete_current_profile(self) -> None:
        if len(self.state.profiles) <= 1:
            msg = "Нельзя удалить единственный профиль." if self.lang == "ru" else "Cannot delete the last profile."
            QMessageBox.information(self, "VIctory-Linux", msg)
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
        self.lbl_status.setText(f"Preset: {updated.name}")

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
        if self.detected.get("mesa_icd"):
            self.ed_mesa_icd.setText(self.detected["mesa_icd"])
            self.chk_use_mesa_icd.setChecked(True)
        self._refresh_stack_health()
        self._save_current_profile()

    def _update_dump_badge(self) -> None:
        ok, msg = validate_game_dump(self.ed_game_exe.text(), lang=self.lang)
        self.lbl_dump_badge.setText(("OK · " if ok else "! · ") + msg)
        _repolish(self.lbl_dump_badge, "PillOk" if ok else "PillWarn")

    def _update_cmd_preview(self) -> None:
        prof = self._collect_profile_from_ui()
        try:
            spec = build_launch_spec(prof, action="run")
            self.txt_preview.setPlainText(spec.shell_preview())
        except Exception as e:
            self.txt_preview.setPlainText(f"# {e}")

    def _copy_cmd_preview(self) -> None:
        QApplication.clipboard().setText(self.txt_preview.toPlainText())
        self.lbl_status.setText(self.t("status_copied"))

    def _set_gs_res(self, w: int, h: int) -> None:
        self.spn_gs_w.setValue(w)
        self.spn_gs_h.setValue(h)

    def _browse_game_exe(self) -> None:
        path, _ = QFileDialog.getOpenFileName(
            self, "game_scarlett_master.exe", self.ed_game_exe.text() or str(Path.home()), "Executables (*.exe);;All (*)"
        )
        if path:
            self.ed_game_exe.setText(path)

    def _browse_victory_exe(self) -> None:
        path, _ = QFileDialog.getOpenFileName(
            self, "victory.exe", self.ed_victory_exe.text() or str(Path.home()), "Executables (*.exe);;All (*)"
        )
        if path:
            self.ed_victory_exe.setText(path)

    def _browse_ntdll(self) -> None:
        path, _ = QFileDialog.getOpenFileName(self, "ntdll.so", str(Path.home()), "Shared Objects (*.so*);;All (*)")
        if path:
            self.ed_ntdll_file.setText(path)

    def _browse_mesa_icd(self) -> None:
        path, _ = QFileDialog.getOpenFileName(
            self, "radeon_icd.x86_64.json", self.ed_mesa_icd.text() or str(Path.home()), "Vulkan ICD (*.json);;All (*)"
        )
        if path:
            self.ed_mesa_icd.setText(path)

    def _browse_dir(self, target: QLineEdit) -> None:
        path = QFileDialog.getExistingDirectory(self, "Select Directory", target.text() or str(Path.home()))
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

    # ── Stack Health Strip & Proton Status ────────────────────────────────────

    def _refresh_stack_health(self) -> None:
        st = check_custom_proton_status(self.cmb_base_proton.currentText().strip())
        if st.installed and st.patched:
            self.pill_hc_proton.setText("Active" if self.lang == "en" else "Активен")
            _repolish(self.pill_hc_proton, "PillOk")
            self.lbl_hc_proton_s.setText(f"ntdll.so {st.ntdll_sha256[:8]} · RB-tree wineserver")
            if not self.ed_active_proton.text().strip():
                self.ed_active_proton.setText(str(st.custom_dir))
        elif st.installed:
            self.pill_hc_proton.setText("Unpatched" if self.lang == "en" else "Без патча")
            _repolish(self.pill_hc_proton, "PillWarn")
            self.lbl_hc_proton_s.setText("Install/repair in Proton / Stack")
        else:
            self.pill_hc_proton.setText("Missing" if self.lang == "en" else "Не установлен")
            _repolish(self.pill_hc_proton, "PillWarn")
            self.lbl_hc_proton_s.setText("Auto-installs on first launch")

        # Release vkd3d-proton card
        vk_ok, vk_msg = check_vkd3d_release_status(self.ed_vkd3d_dir.text().strip(), self.ed_wine_prefix.text().strip())
        self.pill_hc_vkd3d.setText("Release -O3" if vk_ok else "Check")
        _repolish(self.pill_hc_vkd3d, "PillOk" if vk_ok else "PillWarn")
        self.lbl_hc_vkd3d_s.setText(vk_msg)

        # Mesa RADV UM ICD card
        icd_path = self.ed_mesa_icd.text().strip() or detect_mesa_icd()
        icd_ok = self.chk_use_mesa_icd.isChecked() and bool(icd_path) and Path(icd_path).expanduser().is_file()
        um_mode = str(self.cmb_um_mode.currentData() or "auto")
        if icd_ok and um_mode != "0":
            self.pill_hc_mesa.setText("UM Ready")
            _repolish(self.pill_hc_mesa, "PillOk")
            self.lbl_hc_mesa_s.setText(f"VICTORY_UM={um_mode} · {Path(icd_path).parent.name}")
        elif icd_ok:
            self.pill_hc_mesa.setText("Wave-4")
            _repolish(self.pill_hc_mesa, "PillMuted")
            self.lbl_hc_mesa_s.setText("ICD loaded · VICTORY_UM=0")
        else:
            self.pill_hc_mesa.setText("Stock Mesa")
            _repolish(self.pill_hc_mesa, "PillMuted")
            self.lbl_hc_mesa_s.setText("Wave-4 fallback path")

        if self.lang == "ru":
            details = (
                f"Кастомный Proton: {st.custom_dir}\n"
                f"Установлен:       {'ДА' if st.installed else 'НЕТ'}  |  Патч WriteWatch v3: {'ДА' if st.patched else 'НЕТ'}\n"
                f"Базовый Proton:   {st.base_dir or 'Не найден'} ({st.base_version or '—'})\n"
                f"Хэш ntdll.so:     {st.ntdll_sha256 or '—'}  |  Источник: {st.source_note or '—'}"
            )
        else:
            details = (
                f"Custom Proton: {st.custom_dir}\n"
                f"Installed:     {'YES' if st.installed else 'NO'}  |  WriteWatch v3: {'YES' if st.patched else 'NO'}\n"
                f"Base Proton:   {st.base_dir or 'Not found'} ({st.base_version or '—'})\n"
                f"ntdll.so hash: {st.ntdll_sha256 or '—'}  |  Source: {st.source_note or '—'}"
            )
        self.lbl_proton_details.setText(details)

    def _run_background_task(self, title: str, fn, on_done=None) -> None:
        if self._task_thread is not None or self._proc_thread is not None:
            QMessageBox.warning(self, "VIctory-Linux", self.t("dlg_busy"))
            return
        self.set_page(4)
        self._append_log(f"═══ {title} ═══")
        self.lbl_status.setText(title)
        self.lbl_kpi_state_v.setText(self.t("status_running"))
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
            self._refresh_stack_health()
            self.lbl_status.setText(msg)
            self.lbl_kpi_state_v.setText(self.t("status_ready"))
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
                return False, "Proton install failed"
            init_or_repair_prefix(str(custom_dir), pfx, vkd3d_dir, log=log)
            return True, str(custom_dir)

        def after(ok: bool, custom_dir_str: str) -> None:
            if ok:
                self.ed_active_proton.setText(custom_dir_str)
                self._save_current_profile()
                if auto_launch_after:
                    self._start_action("run")

        self._run_background_task("Install Proton-VIctory-WriteWatch", task, on_done=after)

    def _init_prefix_async(self, _checked: bool = False, auto_action: str = "") -> None:
        pdir = self.ed_active_proton.text().strip()
        pfx = self.ed_wine_prefix.text().strip()
        vkd3d_dir = self.ed_vkd3d_dir.text().strip()

        def task(log):
            ok = init_or_repair_prefix(pdir, pfx, vkd3d_dir, log=log)
            return ok, ("Prefix ready" if ok else "Prefix repair failed")

        def after(ok: bool, _msg: str) -> None:
            if ok and auto_action:
                self._start_action(auto_action)

        self._run_background_task("Repair Wine Prefix + Release vkd3d-proton", task, on_done=after if auto_action else None)

    def _install_desktop(self) -> None:
        desktop = install_desktop_entry(log=self._append_log)
        self.lbl_status.setText(f"{self.t('status_desktop')}: {desktop.name}")

    # ── Process Execution (Run / Shaders / Warm) ──────────────────────────────

    def _start_action(self, action: str) -> None:
        if self._proc_thread is not None or self._task_thread is not None:
            return
        prof = self._collect_profile_from_ui()
        self.state.set_profile(prof)
        self.state.save()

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
                    "Proton-VIctory-WriteWatch",
                    self.t("dlg_install_proton"),
                    QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No,
                )
                if ans == QMessageBox.StandardButton.Yes:
                    self._install_custom_proton_async(auto_launch_after=(action == "run"))
                return

        if not Path(prof.victory_exe).is_file():
            QMessageBox.warning(self, "victory.exe", f"{self.t('dlg_no_file')}:\n{prof.victory_exe}")
            return
        if action == "run" and not Path(prof.game_exe).is_file():
            QMessageBox.warning(self, "game_scarlett_master.exe", f"{self.t('dlg_no_file')}:\n{prof.game_exe}")
            return

        if prefix_needs_repair(prof.wine_prefix):
            self._append_log("[Prefix] Missing required DLLs in system32 (prevents exit code 53) — repairing prefix...")
            self._init_prefix_async(auto_action=action)
            return

        spec = build_launch_spec(prof, action=action)
        self.set_page(4)
        self._append_log(f"═══ Launch ({action}) ═══\n{spec.shell_preview()}\n")

        self.btn_play.setVisible(False)
        self.btn_stop.setVisible(True)
        self.lbl_status.setText(self.t("status_running"))
        self.lbl_kpi_state_v.setText(self.t("status_running"))
        self.lbl_kpi_fps_v.setText("...")
        self.lbl_kpi_ms_v.setText("...")
        self.lbl_kpi_draws_v.setText("...")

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
            self._append_log("[Launcher] Stopping process and wineserver...")
            self._proc_worker.stop()

    def _on_telemetry(self, fps: float, ms: float, draws: int) -> None:
        self.lbl_kpi_fps_v.setText(f"{fps:.1f}")
        self.lbl_kpi_ms_v.setText(f"{ms:.1f} ms")
        self.lbl_kpi_draws_v.setText(f"{draws:,}")

    def _on_proc_finished(self, rc: int) -> None:
        if self._proc_thread:
            self._proc_thread.quit()
            self._proc_thread.wait()
        self._proc_thread = None
        self._proc_worker = None
        self.btn_stop.setVisible(False)
        self.btn_play.setVisible(True)
        self.lbl_status.setText(f"Exit {rc}")
        self.lbl_kpi_state_v.setText(f"Exit {rc}")
        self._append_log(f"═══ Process exited (code {rc}) ═══")
        if rc == 53:
            self._append_log(f"[ERROR] {self.t('hint_code_53')}")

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
            fmt.setForeground(QColor("#f59e0b"))
        elif "fps," in line and "draws/frame" in line:
            fmt.setForeground(QColor("#22c55e"))
        elif line.startswith("═══") or line.startswith("[Proton]") or line.startswith("[Prefix]"):
            fmt.setForeground(QColor("#93c5fd"))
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

    def _copy_log(self) -> None:
        QApplication.clipboard().setText("\n".join(self._all_log_lines))
        self.lbl_status.setText(self.t("status_copied"))

    def _save_log(self) -> None:
        path, _ = QFileDialog.getSaveFileName(
            self, self.t("save_log_title"), str(Path.home() / "victory-linux.log"), "Logs (*.log *.txt)"
        )
        if path:
            Path(path).write_text("\n".join(self._all_log_lines) + "\n", encoding="utf-8")
            self.lbl_status.setText(f"Saved: {Path(path).name}")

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
