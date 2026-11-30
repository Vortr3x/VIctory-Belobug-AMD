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

- [docs/findings.md](docs/findings.md) — измерения и решения форка;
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

# release (для игры)
cargo xwin build --release --target x86_64-pc-windows-msvc --locked -p victory

# diag (DRED, причины дропов, подробные логи)
cargo xwin build --profile diag --features diagnostics \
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

## Запуск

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

Под Wine D3D12 pipeline library не сохраняется (`CreatePipelineLibrary`
возвращает ошибку), поэтому между запусками пайплайны держит только собственный
кэш vkd3d-proton (`vkd3d-proton.cache` в рабочей папке). Не удаляй его без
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
| `VICTORY_PORT_CONSTANTS` | `0` | Opt-in (`=1`); in-place 32-битная память под Wine не видит записи игры → чёрный мир |
| `VICTORY_PORT_GUARD` | `0` | Opt-in (`=1`); параллельные guard-`VirtualProtect` (мусорные `GetWriteWatch` по view-памяти под Wine отсеиваются уже и при `=0`) |
| `VICTORY_SYNC_FINE` | `0` | Opt-in (`=1`) |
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
- **`VICTORY_PIPELINE_WAIT_MS=500`**, **`VICTORY_SCREEN_WAIT_MS=10000`**, стек
  воркеров компиляции пайплайнов — `64 MiB`.
- **Дополнительные флаги для малого объёма VRAM и стабильности:**
  - `VICTORY_TEXTURE_BUDGET_MB=<MiB>` — жёсткий LRU-лимит стриминговых текстур;
  - `VICTORY_CARD_SPILL=1` — выгрузка старых GPU shadow-буферов в RAM при
    дефиците VRAM;
  - `VICTORY_NO_WATCHDOG=1` — отключает внутренний watchdog-таймер игры.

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

Замеры на опорной системе (RX 6600, i5-9600KF, Proton Experimental 11, нативные
1280×720 в 3D-мире):

| Метрика | Стоковый Proton `ntdll.so` | Фильтр view в VIctory + `proton-writewatch-fast` |
| --- | :---: | :---: |
| `GetWriteWatch` (все потоки / кадр) | 130.2–186.7 мс | **2.0–2.8 мс** (~60–80×) |
| Отклонённых `GetWriteWatch` (view-память) | 341–352 / кадр | **0 / кадр** |
| `GetWriteWatch` (поток отправки) | 28.3–55.8 мс | **3.6–3.7 мс** |
| Синхронизация дескрипторов (Port 2) | 11.5–20.1 мс | **~6.3 мс** |
| Подготовка кадра (`preparing per frame`) | 186–287 мс | **111–126 мс** |
| **FPS в 3D-мире (нативные 720p)** | 3.3–5.1 fps | **7.0–7.8 fps** |
| Ошибки GPU / VRAM | 0 | **0** (`~5.2 / 6.5 GiB` VRAM) |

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
- **Пайплайны** не кэшируются через D3D12 `CreatePipelineLibrary` под Wine
  (между запусками сохраняется только `vkd3d-proton.cache`).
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
- **FQY55kai/ZJOU-VICTORY**, **myokex/victory-amd**, **Geckomacabre**,
  **cxy0072019-sketch** и другие — см. историю коммитов.
