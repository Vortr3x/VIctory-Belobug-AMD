# VIctory-Linux

[English](README.md) | **Русский**

Форк [VIctory](https://github.com/Marvisak/VIctory) — слоя совместимости,
который запускает тайтлы Xbox Series X|S на PC из файлов, которые пользователь
достаёт сам. Этот форк нацелен на **Grand Theft Auto VI (Xbox build 1.0.2.1)**
на Linux через **Proton / Wine + vkd3d-proton**, автоматически масштабирует
лимиты VRAM/RAM под видеокарты 4–12+ GiB и убирает узкие места Wine.

> В репозитории нет файлов игры, кода игры и ассетов. Нужна своя копия игры.
> Проект не связан с разработчиком и издателем игры. Лицензия — GPL-3.0-or-later.

---

## Что это

- Трансляция шейдеров консоли (DXBC/DXIL и консольные контейнеры) в D3D12.
- Реализация системных вызовов консоли (XMem, DStorage, GameInput, XGameRuntime
  и т.д.).
- Патчи рендерера под PC: размер вывода, апскейлер, пайплайны, дескрипторы.
- Порт рендерера вместо эмуляции: слой отслеживает графическую память игры и
  отправляет работу напрямую на GPU хоста.

Дополнительно:

- [AGENTS.md](AGENTS.md) — инварианты Linux/Wine/RADV и инженерное руководство;
- [docs/findings.md](docs/findings.md) — реальные замеры и журнал проверенных решений/тупиков;
- [docs/README-fxceless.md](docs/README-fxceless.md) — описание апстрима и полный список флагов;
- [docs/architecture.md](docs/architecture.md) — устройство слоя;
- [docs/fork-ray-tracing.md](docs/fork-ray-tracing.md) — трассировка лучей.

---

## Требования

- Linux x86_64 с Mesa RADV (или другим Vulkan-драйвером); желательны `ntsync` и
  поддержка `PAGEMAP_SCAN` / `userfaultfd` в ядре.
- GPU с D3D12/Vulkan, Shader Model 6.6 и mesh shaders.
- CPU с AVX2.
- Wine 11 / Proton Experimental и **vkd3d-proton master** (стоковый 3.2.0 из
  Proton Experimental падает на шести compute-пайплайнах игры; см.
  [vkd3d-proton](#vkd3d-proton)).
- Опционально, но крайне рекомендуется: **[proton-writewatch-fast](https://github.com/Vortr3x/proton-writewatch-fast)**
  (патч `ntdll.so`, ускоряющий `GetWriteWatch` под Proton в ~60–80×).
- RAM: комфортно от 16 GiB; VRAM: комфортно от 8 GiB (на 4–8 GiB автоматически
  работает адаптивное ограничение мипов текстур; на 12+ GiB автоматически
  открывается полное качество и увеличенные бюджеты буферов/таргетов).
- Rust (версия закреплена в `rust-toolchain.toml`), `cargo-xwin` и таргет
  `x86_64-pc-windows-msvc`.

Опорная конфигурация разработки: Intel i5-9600KF, 16 GiB RAM, AMD RX 6600
(8 GiB, Mesa RADV), Proton Experimental 11 + `proton-writewatch-fast`,
vkd3d-proton master (`71cae09`). Это ориентир, а не требование.

---

## Сборка

```bash
rustup target add x86_64-pc-windows-msvc
cargo install cargo-xwin          # если ещё не установлен

# release (для игры; x86-64-v3 включает кодогенерацию AVX2/BMI2/FMA)
RUSTFLAGS="-C target-cpu=x86-64-v3" cargo xwin build --release \
  --target x86_64-pc-windows-msvc --locked -p victory

# diag (DRED, причины дропов, подробные логи)
RUSTFLAGS="-C target-cpu=x86-64-v3" cargo xwin build --profile diag --features diagnostics \
  --target x86_64-pc-windows-msvc --locked -p victory
```

Бинарники:

```text
target/x86_64-pc-windows-msvc/release/victory.exe
target/x86_64-pc-windows-msvc/diag/victory.exe
```

---

## Настройка

Создай `victory.toml` **вне репозитория** (например, рядом с дампом игры):

```toml
[paths]
# Папка с дампом игры (не сам exe)
game_dir = '/path/to/game/dump'

# Кэш шейдеров и пайплайнов (лучше на быстром диске)
cache_dir = '/path/to/victory-data/cache'

# Сохранения игры
data_dir = '/path/to/victory-data/data'

test_titles = []
```

Пути внутри Wine-префикса обычно пишутся как `Z:\...`; нативные Linux-пути
работают там, где слой читает их сам. Путь к конфигу передаётся через
`VICTORY_CONFIG`.

---

## Быстрый старт: Linux GUI-лаунчер

Самый простой способ настроить и запустить **VIctory-Linux** — встроенный
графический лаунчер на Qt6 (`PySide6`), который также работает в CLI-режиме:

```bash
# Открыть графический лаунчер (интерфейс RU / EN)
./victory-launcher

# Или использовать команды CLI:
./victory-launcher --install-proton   # Установить изолированный Proton-VIctory-WriteWatch (с proton-writewatch-fast)
./victory-launcher --install-desktop  # Добавить ярлык VIctory-Linux Launcher в меню приложений
./victory-launcher --check            # Показать найденный CPU/GPU/монитор, статус Proton и пути
./victory-launcher --shaders          # Заранее перевести все шейдеры
./victory-launcher --warm             # Прогреть кэш пайплайнов (PSO)
./victory-launcher --launch           # Запустить игру сразу с активным профилем
```

Что лаунчер делает автоматически:

- **Изолированный кастомный Proton (`Proton-VIctory-WriteWatch`):** клонирует
  Steam Proton через btrfs/XFS reflink в
  `~/.local/share/Steam/compatibilitytools.d/Proton-VIctory-WriteWatch` (не
  трогая стоковый `Proton - Experimental`), ставит или собирает патченный
  [`proton-writewatch-fast`](https://github.com/Vortr3x/proton-writewatch-fast)
  `ntdll.so`, проверяет его символы и подтягивает `vkd3d-proton` + `dxgi.dll`
  в Wine-префикс.
- **Автоопределение:** сам находит CPU/GPU/VRAM, разрешение и герцовку
  монитора, `ntsync`, `gamescope`/`mangohud`/`gamemode`, `victory.exe`, дамп
  игры (`game_scarlett_master.exe`), а также папки кэша и сохранений — вручную
  править `victory.toml` не требуется.
- **Профили, разрешение и апскейлинг:** готовые пресеты (`8 GiB Balanced`,
  `8 GiB Max FPS`, `12+ GiB High`, `Series S Compat`, `Diagnostics`), профиль
  консоли (`series-x` / `series-s`), выходное разрешение, внутренний масштаб
  рендера, FidelityFX / `VICTORY_FSR_4K` и **Gamescope** FSR/NIS с резкостью,
  VRR и лимитом FPS.
- **Переменные окружения и телеметрия:** переключатели всех волн оптимизаций
  (Wave 1–3), таблица произвольных переменных `KEY=VALUE`, предпросмотр/копия
  команды запуска и живой лог с разбором FPS / времени кадра / числа draw calls.

---

## Ручной запуск

```bash
export PROTON="$HOME/.local/share/Steam/steamapps/common/Proton - Experimental"
export WINEPREFIX="$HOME/.local/share/Steam/steamapps/compatdata/<prefix>/pfx"
export WINEDLLOVERRIDES="d3d12,d3d12core,dxgi=n,b"
export VICTORY_CONFIG='Z:\path\to\victory.toml'

"$PROTON/files/bin/wine" \
  ./target/x86_64-pc-windows-msvc/release/victory.exe \
  run --execute --console series-s \
  'Z:\path\to\game\game_scarlett_master.exe'
```

- `--console series-s` — профиль Series S (облегчённые настройки; под Wine
  `VICTORY_OUTPUT` по умолчанию равен `1280x720` в нативном масштабе 1.0,
  можно переопределить, например `VICTORY_OUTPUT=1920x1080`).
- `--console series-x` — профиль Series X.

На первом запуске слой транслирует шейдеры на лету и собирает пайплайны,
поэтому картинка может появиться не сразу, а мир — оставаться тёмным
минуту-другую, пока стримятся текстуры. Это нормально.

### Ускорить первый запуск

```bash
# перевести все шейдеры заранее (читает game_dir из victory.toml)
"$PROTON/files/bin/wine" ./target/x86_64-pc-windows-msvc/release/victory.exe shaders

# собрать пайплайны, которыми реально рисовали прошлые запуски
"$PROTON/files/bin/wine" ./target/x86_64-pc-windows-msvc/release/victory.exe warm --used
```

Библиотека пайплайнов D3D12 (`CreatePipelineLibrary`, инициализируемая с
`(null, 0)`) работает под Wine / vkd3d-proton и загружает с диска 2 600+
скомпилированных PSO вместе с `vkd3d-proton.cache`. Не удаляй эти кэши без
причины.

---

## vkd3d-proton

Стоковый vkd3d-proton 3.2.0 (Proton Experimental 11) падает на шести
compute-пайплайнах игры. Они отвечают за GPU-куллинг и indirect-вызовы, поэтому
без них мир почти пустой: видны колёса и пара пропсов, остальная геометрия
вообще не сабмитится.

Нужен более новый билд. Проверено на vkd3d-proton master, коммит `71cae09`
(2026-11-25), build `71cae091b06571e`.

Сборка и установка (сначала сохрани оригиналы как `*.orig`):

```bash
git clone --depth 1 --recurse-submodules --shallow-submodules \
  https://github.com/HansKristian-Work/vkd3d-proton.git
cd vkd3d-proton
meson setup --cross-file build-win64.txt build
ninja -C build
x86_64-w64-mingw32-strip build/libs/d3d12/d3d12.dll \
  build/libs/d3d12core/d3d12core.dll

# копия Proton (для новых префиксов)
cp build/libs/d3d12/d3d12.dll build/libs/d3d12core/d3d12core.dll \
  "$PROTON/files/lib/wine/vkd3d-proton/x86_64-windows/"

# существующий префикс (Wine грузит именно эти)
cp build/libs/d3d12/d3d12.dll build/libs/d3d12core/d3d12core.dll \
  "$WINEPREFIX/drive_c/windows/system32/"
```

Запуск с новым билдом пишет в лог `vkd3d-proton - build: 71cae09...` и не пишет
`compiler crashed making a pipeline`. Подойдёт и более свежий билд master с
этим фиксом compute-шейдеров.

---

## Значения по умолчанию под Wine и масштабирование VRAM

### Порты рендерера и отслеживание памяти

| Переменная | По умолчанию под Wine | Пояснение |
| --- | :---: | --- |
| `VICTORY_PORT_DESCRIPTORS` | `1` | Напрямую помечает изменённые чанки дескрипторов (ускоряет синхронизацию с ~100 мс до ~6 мс); `=0` выключает |
| `VICTORY_PORT_JOURNAL` | `1` | Пропускает лишние сравнения страниц при обновлении write-watch; `=0` выключает |
| `VICTORY_PORT_GUARD` | `1` | Параллельные shared-lock guard-`VirtualProtect` + `VICTORY_GUARD_HOT=500` + фильтр view-памяти до `GetWriteWatch`; `=0` выключает |
| `VICTORY_PORT_CONSTANTS` | `0` | Opt-in (`=1`); in-place 32-битная память под Wine не видит записи игры → чёрный мир |
| `VICTORY_WC_NO_BACK` | `1` | Оставляет GPU-записи write-combined card-буферов на GPU при сохранённом трекинге `pending`; `=0` выключает |
| `VICTORY_CARD_CPU_HEAP` | `1` | Хранит CPU-зеркало card-буферов в обычном хипе (`Box<[u8]>`) вместо Vulkan GTT BO + O(dirty) `DIRTY_CARDED`; `=0` выключает |
| `VICTORY_CARD_BATCH` | `1` | Батчит GPU-хэширование/сравнение card-буферов (в ~100× меньше проходов); `=0` выключает |
| `VICTORY_CLAMP_ENHANCED` | `1` | D3D12 Enhanced Barriers (`COMPUTE_SHADING -> EXECUTE_INDIRECT`) + `VICTORY_BATCH_EXACT/TRUST`, `VICTORY_CLAMP_FENCED`, `VICTORY_MESH_ONE_DIM=1` (фиксит чёрные пляжи/террейн) |
| `VICTORY_HOLES_ONCE` | `30` | Кэширует незакомиченные дыры `VirtualQuery` на 30 кадров (+ кросс-сабмишен кэш `PERSISTENT_MAPPED`); `=0` выключает |
| `VICTORY_FILE_CACHE` | `1` | Снимает `FILE_FLAG_NO_BUFFERING` на read-only открытиях, чтобы Linux page cache буферизовал чтение `.rpf`; `=0` выключает |
| `VICTORY_ALLOCATOR_TRIM` | `1` | Пересоздаёт command allocator'ы раз в 30 с (`VICTORY_ALLOCATOR_TRIM_S`), ограничивая рост памяти драйвера; `=0` выключает |
| `VICTORY_FETCH_GUARD` | `1` | Синхронизирует relay-выборки copy-очереди с активными записями direct-очереди, предотвращая TDR на RDNA 2; `=0` выключает |
| `VICTORY_FRONT_FAST` | `1` | Параллельное обновление CPU front-буферов по схеме longest-first + block-claim через пул воркеров; `=0` выключает |
| `VICTORY_GPU_READONLY_SPLIT` | `auto` | Выносит консольные GPU-RO диапазоны (`0x8404` и др.) из `pending`; по умолчанию `1` только при `VICTORY_SEND_CHANGED=1` (`0`/`1` задают явно) |
| `VICTORY_BVH_SIZE_COPY` | `1` | Быстрое GPU-копирование размера BVH после сборки без простоя на CPU-readback; `=0` выключает |
| `VICTORY_EARLY_DEPTH` | `1` | Включает аппаратный Early-Z / Hi-Z (`ForceEarlyDepthStencil`) в транслированных PS (v3), когда это разрешают `DB_SHADER_CONTROL` и выходы; `=0` выключает |
| `VICTORY_LINK_MESH` | `1` | Гибридная обрезка каналов Mesh+PS (`KeptOutputs`), чтобы тяжёлые 32 KiB mesh-шейдеры укладывались в лимит payload D3D12; `=0` выключает |
| `VICTORY_SCALAR_SPLITS` | `1` | Поканальный скалярный сплит в трансляторе v3 (вместе с пакетом RDNA2 `v_med3`/`v_cube*`/`v_bfm_b32`/`ftz` и оптимизациями бит-кода); `=0` выключает |
| `VICTORY_WATER_TILE_SLOTS` | `1` | Безопасная трансляция индексации тайлов воды для Wave32/RDNA2 GPU; `=0` выключает |
| `VICTORY_NO_WATCHDOG` | `1` | Отключает 15-секундный watchdog игры при тяжёлом входе в 3D-мир (`=0` возвращает); `ASSERT_EXIT` (`0x4dcbc9d`) патчится всегда |
| `VICTORY_LEVELS_ON_DEMAND` | `0` | Opt-in (`=1`); sparse/tiled стриминг мипов может давать пропавшие поверхности или GPUVM-фолты на RADV |

### Адаптивная VRAM и стриминг

- **Адаптивное ограничение мипов текстур (`over_cap`):** не трогает UI,
  несжатые (non-BC) и мелкие текстуры (`< 5` мипов или стороны не степени
  двойки), а для стриминговых BC-текстур плавно подбирает потолок по объёму
  и текущей занятости VRAM:
  - бюджет `<= 5 GiB` (карты 4 GiB): 256/128 цвет, 128/64 BC4/BC5 нормали/маски;
  - бюджет `<= 9 GiB` (карты 6–8 GiB): 512/256 цвет, 256/128 BC4/BC5 нормали/маски;
  - бюджет `> 9 GiB` (карты 12+ GiB): 1024 → 512 → 256 (качество апстрима).
  - Переопределяется через `VICTORY_TEXTURE_MAX=<px>` (`0` отключает).
- **`VICTORY_CARD_ROOM_FOR_TARGETS_MB`:** под Wine по умолчанию `1280` при
  бюджете VRAM `<= 9 GiB` и `2560` при `> 9 GiB` (`3072` на Windows).
- **`VICTORY_TEXTURE_ROOM_PERCENT=90`** (50–97), **`VICTORY_TEXTURE_STAGE_MS=250`**
  (до 128 MiB/кадр при `<= 16 GiB` RAM, catch-up ×3 на стартовой очереди;
  управляется через `VICTORY_TEXTURE_STAGE_MB` / `VICTORY_TEXTURE_CATCHUP=0`).
- **`VICTORY_TEXTURE_HASH_EVERY=32`** под Wine (`8` на Windows).
- **`VICTORY_WINDOW_KB=1024`** и **`VICTORY_WINDOW_TAILS=1`** под Wine для
  стабильной работы без RADV GPUVM-сбоев (`4096` на Windows).
- **`VICTORY_RESIDENCY=1`** под Wine (ограничивает prefetch при нехватке
  RAM/commit; `=0` выключает).
- **`VICTORY_AMBIENT=0.8`** под Wine (заглушка непрямого света, чтобы
  интерьеры и ночные сцены не были чёрными; `=0` выключает).
- **`VICTORY_PIPELINE_WAIT_MS=500`**, **`VICTORY_SCREEN_WAIT_MS=10000`**,
  **`VICTORY_COMPUTE_WAIT_MS=10000`** (`VICTORY_COMPUTE_LATE_WAIT_MS=400`,
  защищает одноразовый compute-шейдер лиц `61e54e90adccaf6a`),
  **`VICTORY_LIBRARY_STORE_LATER=1`**, стек воркеров компиляции пайплайнов — `64 MiB`.
- **Оптимизации CPU / памяти / звука:** аллокатор `mimalloc`
  (`VICTORY_ALLOCATOR=system` отключает), `SCRATCH_CHUNK=1 MiB` с удержанием
  тёплого пула, `VICTORY_BURY_ASIDE=1`, `VICTORY_PRELUDE_POOL=1`,
  `VICTORY_CARD_WINDOW_IDLE_MS=30000`, 5-секундная очистка устаревших
  placed-текстур (`STALE_GONE`), `VICTORY_DSTORAGE_PRIORITY=-1`,
  `VICTORY_MAP_SAME=1`, AVX2 `merge_piece_avx2` + `stream_copy_avx2`,
  двухстрочный CPU-детайлинг текстур `RowRuns`, канонизация placed-дескрипторов
  (`VICTORY_OWNERLESS_VIEWS`), фиксы VEH-эмуляции `clzero` для Intel Coffee
  Lake и DSP-конволюция звука (`dsp_convolve.rs` — возвращает звук телефонов,
  радио и реверба).
- **Дополнительные флаги для малого объёма VRAM и стабильности:**
  - `VICTORY_TEXTURE_BUDGET_MB=<MiB>` — жёсткий LRU-лимит стриминговых текстур;
  - `VICTORY_CARD_SPILL=1` — выгрузка старых GPU shadow-буферов в RAM при
    дефиците VRAM.

Любой параметр по умолчанию можно переопределить через соответствующую
переменную `VICTORY_*`.

---

## Производительность и патч Proton `GetWriteWatch`

На стоковом Proton FPS в 3D-мире упирается в CPU и отслеживание памяти внутри
Wine, а не в видеокарту:

- Каждый кадр слой запрашивает изменённые страницы памяти через `GetWriteWatch`.
  В стоковом Wine/Proton вызов `NtGetWriteWatch` упирается в глобальный
  `virtual_mutex`, обходит дерево VMA процесса и читает `PAGEMAP_SCAN` мелкими
  пачками по 256 регионов.
- **На стороне VIctory** этот форк отсеивает известную view-память ещё до
  вызова `GetWriteWatch` (убирая ~340–350 отклонённых вызовов за кадр) и
  включает порты рендерера #2 и #7 по умолчанию под Wine.
- **На стороне Proton** рекомендуется использовать патч-репозиторий
  **[Vortr3x/proton-writewatch-fast](https://github.com/Vortr3x/proton-writewatch-fast)**
  — 3-уровневый патч `ntdll.so` (`virtual_rwlock` с безопасной вложенностью
  read-локов, отдельная таблица `ww_ranges` + `ww_rwlock`, fast-path
  `PAGEMAP_SCAN` без захвата `virtual_rwlock` и буфером `rgns[2048]`).

Замеры на опорной системе (RX 6600 8 GiB, i5-9600KF 6C/6T, 16 GiB RAM,
Proton Experimental 11 + `proton-writewatch-fast`, нативные 1280×720 в
210-секундных прогонах на тёплом кэше в `diag`-сборке; `release`-сборка
работает быстрее без диагностических счётчиков):

| Метрика | Стоковый Proton `ntdll.so` | Волна 1 (`foxhound` + `proton-writewatch-fast`) | Волна 2 (`victory-amd` + `Whiplash` + `x86-64-v3`) | Волна 3A/3B (`fetchguard` + `front_fast` + транслятор v3) |
| --- | :---: | :---: | :---: | :---: |
| `GetWriteWatch` (все потоки / кадр) | 130.2–186.7 мс | 2.0–2.9 мс | ~3.0 мс (0 отклонённых) | **~3.0 мс** (0 отклонённых) |
| Проходы хэширования / сравнения card | 1 353 / 58 | 14 / 5 | 14 / 5 | **14 / 5** |
| Создано upload BO за 210 с | — | 8 435 (5 460 MB) | 1 864 (2 625 MB) | **1 864** (в 4.5× меньше Волны 1) |
| Занято Shared GPU памяти (GTT) | — | 4 279 MB | 3 660 MB (−619 MB) | **3 660 MB** |
| Живые хост-текстуры (VRAM) | — | 3 507 MB | 3 012 MB (−495 MB) | **3 012 MB** (учтён `resting_bytes`) |
| Таблица уникальных дескрипторов | — | 20 MB | 10 MB (в 2× меньше) | **10 MB** |
| `Copies prep` на тяжёлом 3D-кадре | — | — | ~230–310 MB | **178–255 MB (`39.6–76.9 мс`)** |
| **Пик / тяжёлая 3D-сцена (`diag`)** | 3.3–5.1 fps | 7.4 fps пик | 9.4 fps пик (5.80 медиана) | **11.0 fps пик (`91.3 мс`)** (Волна 3A); **6.5 fps** при 2 660 draws (Волна 3B v3) |
| Транслятор шейдеров и GPU VALU-тесты | v2 | v2 | v2 | **v3 (`Early-Z`, линк 32 KiB Mesh+PS, 34/34 VALU-теста на RX 6600)** |
| Кэш шейдеров / PSO на диске | 0 | 2 669+ | 2 669+ | **2 938 трансляций v3 (`host-pipelines.bin` 912 КБ)** |
| Краши / ошибки GPU / отклонённые PSO | 0 | 0 | 0 | **0 / 0 / 0** |

Меню и экраны загрузки ограничены по FPS и работают плавно; скорость в 3D-мире
после патча в основном упирается в оставшиеся вызовы `VirtualProtect` и
CPU-копии shadow-буферов.

---

## Известные ограничения

- **Скорость.** Даже с `proton-writewatch-fast` FPS в мире ограничен CPU:
  сменой прав доступа страниц (`VirtualProtect`) и копированием разделяемой
  памяти под Wine.
- **Трассировка лучей** по умолчанию выключена. Без неё тени и интерьеры могут
  быть слишком тёмными или светлыми; `-RayTracing` включает RT ценой скорости.
- **Стоковый vkd3d-proton 3.2.0** падает на шести compute-пайплайнах; нужно
  обновиться до vkd3d-proton master (см. [vkd3d-proton](#vkd3d-proton)).
- **Текстуры** стримятся первые 1–3 минуты; поверхности могут оставаться
  тёмными или пустыми до разбора стартовой очереди.
- Далёкие объекты и листва могут мерцать; часть текста интерфейса бывает мыльной.

---

## Если что-то не так

**Чёрный экран, но окно живо**

- Проверь, что `VICTORY_PORT_CONSTANTS` не равен `1` (по умолчанию `0`).
- Попробуй явно задать `VICTORY_OUTPUT=1920x1080` или `1280x720`.
- Посмотри лог на строки `renderer port 1`, `no host pipeline`, `device removed`.

**Видны только колёса и пара пропсов, мир почти пустой**

- Не собрались compute-пайплайны GPU-куллинга. Ищи в логе
  `compiler crashed making a pipeline` и поставь vkd3d-proton master (см.
  [vkd3d-proton](#vkd3d-proton)).

**Чёрные лица персонажей / тысячи текстур зависли в очереди на 8 GiB VRAM**

- Убедись, что `VICTORY_LEVELS_ON_DEMAND` не включён (`0` по умолчанию) и
  `VICTORY_TEXTURE_MAX` не задан в `0`.
- Если VRAM всё равно забивается, задай `VICTORY_TEXTURE_BUDGET_MB=2048` и/или
  `VICTORY_CARD_SPILL=1`.

**Пропали модели или часть геометрии**

- Удали устаревший `cache/pipelines/warm-bad.txt` или запусти с
  `VICTORY_WARM_BAD=0`.
- Увеличь `VICTORY_PIPELINE_WAIT_MS` (500 или больше).
- Прогони `victory warm --used`.

**Всё выглядит чёрными силуэтами; ночные сцены слишком тёмные**

- Выключена заглушка непрямого света. Под Wine она включена по умолчанию
  (`VICTORY_AMBIENT=0.8`); `0` выключает, `1` берёт полную оценку.

**В мире висят чёрные ромбы-иконки**

- Это маркеры взаимодействия, пока их текстура не успела загрузиться. Дай
  очереди разгрузиться (`textures picked by index`) и при желании используй
  `VICTORY_TEXTURE_STORE`, чтобы кэшировать уже загруженные текстуры.

**Мало RAM / активный swap**

- Не отключай `VICTORY_RESIDENCY=1` (по умолчанию под Wine).
- При необходимости уменьши `VICTORY_TEXTURE_STAGE_MS` или
  `VICTORY_TEXTURE_STAGE_MB`.

**Диагностика**

```bash
VICTORY_D3D12_DRED=light   # отчёт о device removed (сборка diag)
VICTORY_PANEL=1            # HUD с памятью и таймингами
```

Полный список переключателей — в комментариях в коде и в
[docs/README-fxceless.md](docs/README-fxceless.md).

---

## Лицензия и благодарности

GPL-3.0-or-later, см. [LICENSE](LICENSE). Единственное исключение политики
ассетов описано в [docs/asset-policy.md](docs/asset-policy.md).

Проект опирается на работу:

- **VIctory** — Marvisak и контрибьюторы;
- **fxceless/victory-fork** — основа этого форка;
- **DexNom/VIctory** — RT, cube gradients, sparse textures;
- **Belobug/VIctory-Belobug-AMD** — ambient light, pipeline workers;
- **camqu9/Victory-Belobug-Micro** — идеи адаптивного mip-cap, LRU-бюджета
  текстур, выгрузки card-буферов и отключения watchdog;
- **readmet3xt-lab/foxhound** — фикс vkd3d-proton `CreatePipelineLibrary(null, 0)`,
  батчевое хэширование card-буферов, `mimalloc`, `BURY_ASIDE`, `PRELUDE_POOL`,
  параллельный AVX2 upload, `ROOM_REAL`, `WC_NO_BACK`;
- **eikkapine/victory-amd** — Enhanced Barriers для indirect-clamp и `BATCH_EXACT/TRUST/FENCED`,
  `SCRATCH_CHUNK=1 MiB`, zero-GTT `CardCpu::Cpu`, `DIRTY_CARDED`,
  `PERSISTENT_MAPPED` + `LevelIndex`, `HOLES_ONCE`, `merge_piece_avx2`,
  `canonical_placed`, `Pipeline::cached_host`, `VICTORY_MESH_ONE_DIM`,
  `VICTORY_FILE_CACHE`, `ASSERT_EXIT`, `dsp_convolve`, `VICTORY_FETCH_GUARD`,
  фильтр aliasing-барьеров `pool::pooled()`, readback океана `SW_64KB_R_X`,
  `VICTORY_LINK_MESH` (`KeptOutputs`) и пакет RDNA2 VALU/scalar/opt транслятора v3;
- **Whiplash** — фикс трекинга `pending` для `VICTORY_WC_NO_BACK` (`FIX-05`),
  фиксы VEH `clzero` под Intel, `VICTORY_ALLOCATOR_TRIM`, двухстрочный
  CPU-детайлинг `RowRuns`, `VICTORY_DSTORAGE_PRIORITY`, `VICTORY_FRONT_FAST`,
  `VICTORY_GPU_READONLY_SPLIT`, `VICTORY_EARLY_DEPTH` (аппаратный Early-Z) и
  дисциплина `AGENTS.md`/`findings.md`;
- **FQY55kai/ZJOU-VICTORY**, **myokex/victory-amd**, **Geckomacabre**,
  **cxy0072019-sketch** и другие — см. историю коммитов.
