# VIctory на Linux / Wine / Proton

Форк [VIctory](https://github.com/Marvisak/VIctory) — слоя совместимости, который
запускает тайтлы Xbox Series X|S на PC из файлов, которые пользователь достаёт
сам. Этот форк нацелен на запуск **GTA VI (Xbox build 1.0.2.1)** на Linux через
**Proton / Wine + vkd3d-proton (RADV)** и на снижение потребления VRAM/RAM.

> В репозитории нет файлов игры, кода игры и ассетов. Нужна своя копия.
> Проект не связан с разработчиком и издателем игры. Лицензия — GPL-3.0-or-later.

---

## Что это

- Трансляция шейдеров Xbox (DXBC/DXIL + console-пакеты) в D3D12.
- Реализация системных вызовов Xbox (XMem, DStorage, GameInput, XGameRuntime и т.д.).
- Патчи рендерера под PC: разрешение, апскейлер, пайплайны, дескрипторы.
- Порт рендера без эмуляции: слой читает/пишет память игры и отдаёт работу карте.

Основные документы:

- [docs/findings.md](docs/findings.md) — измерения и решения форка;
- [docs/README-fxceless.md](docs/README-fxceless.md) — описание апстрима;
- [docs/architecture.md](docs/architecture.md) — устройство слоя;
- [docs/fork-ray-tracing.md](docs/fork-ray-tracing.md) — трассировка лучей.

---

## Требования

- Linux x86_64, ядро с `ntsync` (желательно), драйвер Mesa RADV.
- GPU с D3D12 / Vulkan, Shader Model 6.6 и mesh shaders.
- CPU с AVX2.
- Wine 11 / Proton Experimental и vkd3d-proton 3.2+.
- RAM: комфортно 16 GiB (на 15.5 GiB возможен swap), VRAM: от 8 GiB.
- Rust (версия закреплена в `rust-toolchain.toml`), `cargo-xwin`, MSVC-таргет.

Целевая конфигурация этого форка: **i5-9600KF, 15.5 GiB RAM, Radeon RX 6600 8 GiB,
RADV 26.3, Proton Experimental 11.0, vkd3d-proton 3.2**.

---

## Сборка

```bash
rustup target add x86_64-pc-windows-msvc
cargo install cargo-xwin          # если ещё не установлен

# release (для игры)
cargo xwin build --release --target x86_64-pc-windows-msvc --locked -p victory

# diag (диагностика: DRED, причины дропов, подробные логи)
cargo xwin build --profile diag --features diagnostics \
  --target x86_64-pc-windows-msvc --locked -p victory
```

Бинарники:

```
target/x86_64-pc-windows-msvc/release/victory.exe
target/x86_64-pc-windows-msvc/diag/victory.exe
```

---

## Настройка

Создай `victory.toml` **вне репозитория** (например, рядом с игрой):

```toml
[paths]
# Папка с дампом игры (без имени exe)
game_dir = 'Z:\mnt\d_drive\GTA 6\GTA6.Xbox.v1.0.2.1-CYBERLEEK'

# Кэш шейдеров и пайплайнов (лучше на быстром диске)
cache_dir = 'Z:\mnt\d_drive\victory-data\cache'

# Сохранения игры
data_dir = 'Z:\mnt\d_drive\victory-data\data'

test_titles = []
```

Путь к конфигу передаётся через `VICTORY_CONFIG`.

---

## Запуск

```bash
WINEPREFIX="/path/to/pfx" \
WINEDLLOVERRIDES="d3d12,d3d12core,dxgi=n,b" \
VICTORY_CONFIG='Z:\mnt\d_drive\GTA 6\victory-data\victory.toml' \
"/path/to/Proton - Experimental/files/bin/wine" \
  ./target/x86_64-pc-windows-msvc/release/victory.exe \
  run --execute --console series-s \
  'Z:\mnt\d_drive\GTA 6\GTA6.Xbox.v1.0.2.1-CYBERLEEK\game_scarlett_master.exe'
```

`--console series-s` — профиль Series S (1080p, мягче картинка).
`--console series-x` — профиль Series X.

Первый запуск: слой переводит шейдеры на лету и собирает пайплайны, поэтому
картинка может появиться не сразу, а мир — оставаться тёмным 1–3 минуты, пока
стримятся текстуры. Это нормально.

### Ускорить первый запуск

```bash
# перевести все шейдеры заранее (читает game_dir из victory.toml)
wine ./target/x86_64-pc-windows-msvc/release/victory.exe shaders

# собрать пайплайны, которыми реально рисовали прошлые запуски
wine ./target/x86_64-pc-windows-msvc/release/victory.exe warm --used
```

Под Wine D3D12 pipeline library не сохраняется (`CreatePipelineLibrary`
возвращает ошибку), поэтому между запусками пайплайны держит только кэш
vkd3d-proton (`vkd3d-proton.cache` в рабочей папке). Не удаляй его без причины.

---

## Что изменено для нормального рендера

В этом форке под Wine по умолчанию **выключены** экспериментальные ускорения,
которые ломали картинку:

| Переменная | По умолчанию | Почему |
|---|---|---|
| `VICTORY_PORT_CONSTANTS` | `0` | in-place 32-битная память под Wine не видит записи игры → чёрный мир |
| `VICTORY_PORT_DESCRIPTORS` | `0` | патч записи дескрипторов ещё тестируется |
| `VICTORY_PORT_GUARD` / `PORT_JOURNAL` | `0` | ещё тестируются |
| `VICTORY_SYNC_FINE` | `0` | ещё тестируется |

Стриминг текстур и пайплайнов приведён к значениям Windows:

- `VICTORY_TEXTURE_STAGE_MS=250` (было 4 под Wine);
- до 128 MiB текстур за проход (было 32 MiB), catch-up ×3;
- `VICTORY_TEXTURE_ROOM_PERCENT=90` (было 52);
- `VICTORY_CARD_ROOM_FOR_TARGETS_MB=3072` (было 1536);
- `VICTORY_PIPELINE_WAIT_MS=500` (было 50);
- `VICTORY_SCREEN_WAIT_MS=10000` (было 250);
- стек воркеров компиляции пайплайнов — 64 MiB (было 16 MiB).

Каждую из них всё ещё можно переопределить через `VICTORY_*`.

---

## Известные ограничения

- **Скорость.** На RX 6600 в открытом мире ориентир — единицы FPS (в меню и
  загрузке — 30). 30 FPS в мире на этом железе недостижимы; узкие места — копии
  памяти, `GetWriteWatch` под Wine и один поток отправки.
- **Трассировка лучей** по умолчанию выключена. Без неё тени и интерьеры могут
  быть слишком тёмными/светлыми; `-RayTracing` включает RT, но медленнее.
- **Несколько compute-пайплайнов** роняют компилятор RADV/vkd3d; слой ловит
  падение и исключает их (`cache/pipelines/warm-bad.txt`).
- **Текстуры** первых 1–3 минут подгружаются поздно (чёрные/пустые поверхности).
- **Pipelines** не кэшируются через D3D12 pipeline library под Wine (см. выше).
- Далёкие объекты и листва могут мерцать; текст интерфейса иногда мыльный.

---

## Если что-то не так

**Чёрный экран, но окно живо**

- Проверь, что `VICTORY_PORT_CONSTANTS` не `1` (по умолчанию `0`).
- Попробуй `VICTORY_OUTPUT=1920x1080`.
- Посмотри лог: строки `renderer port 1`, `no host pipeline`, `device removed`.

**Пропали модели / часть геометрии**

- Не запускай с устаревшим `cache/pipelines/warm-bad.txt`: удали файл или
  запусти с `VICTORY_WARM_BAD=0`.
- Увеличь `VICTORY_PIPELINE_WAIT_MS=500` (или больше).
- Прогони `victory warm --used`.

**Долго чёрный мир после загрузки**

- Это стриминг ~20 000 текстур. Дай 2–3 минуты; проверь в логе
  `textures picked by index: ... uploaded ... waiting`.

**Мало RAM / aggressive swap**

- `VICTORY_RESIDENCY=1` (по умолчанию под Wine) ограничивает prefetch.
- Уменьши `VICTORY_TEXTURE_STAGE_MS`, `VICTORY_TEXTURE_ROOM_PERCENT`,
  `VICTORY_SHADOW_*` при необходимости.

**Диагностика**

```bash
VICTORY_D3D12_DRED=light   # отчёт о device removed (нужна сборка diag)
VICTORY_PANEL=1            # HUD с памятью и таймингами
```

Полный список переключателей — в комментариях там, где они читаются, и в
[docs/README-fxceless.md](docs/README-fxceless.md).

---

## Лицензия и благодарности

GPL-3.0-or-later, см. [LICENSE](LICENSE). Исключение для одного файла описано в
[docs/asset-policy.md](docs/asset-policy.md).

Проект стоит на работе:

- **VIctory** — Marvisak и контрибьюторы;
- **fxceless/victory-fork** — основа этого форка;
- **DexNom/VIctory** — RT, cube gradients, sparse textures;
- **Belobug/VIctory-Belobug-AMD** — ambient light, pipeline workers;
- **FQY55kai/ZJOU-VICTORY**, **myokex/victory-amd**, **Geckomacabre**,
  **cxy0072019-sketch** и другие — см. историю коммитов.

Изменения этого форка делались с помощью Claude Code и OpenCode.
