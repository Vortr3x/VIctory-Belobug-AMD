# VIctory на Linux / Wine / Proton

[English](README.md) | **Русский**

Форк [VIctory](https://github.com/Marvisak/VIctory) — слоя совместимости,
который запускает тайтлы Xbox Series X|S на PC из файлов, которые пользователь
достаёт сам. Этот форк нацелен на **GTA VI (Xbox build 1.0.2.1)** на Linux через
**Proton / Wine + vkd3d-proton** и старается держать потребление VRAM/RAM под
контролем.

> В репозитории нет файлов игры, кода игры и ассетов. Нужна своя копия игры.
> Проект не связан с разработчиком и издателем игры. Лицензия — GPL-3.0-or-later.

---

## Что это

- Трансляция шейдеров консоли (DXBC/DXIL и консольные контейнеры) в D3D12.
- Реализация системных вызовов консоли (XMem, DStorage, GameInput, XGameRuntime
  и т.д.).
- Патчи рендерера под PC: размер вывода, апскейлер, пайплайны, дескрипторы.
- Порт рендера вместо эмуляции: слой отслеживает графическую память игры и
  отдаёт работу карте.

Дополнительно:

- [docs/findings.md](docs/findings.md) — измерения и решения форка;
- [docs/README-fxceless.md](docs/README-fxceless.md) — описание апстрима;
- [docs/architecture.md](docs/architecture.md) — устройство слоя;
- [docs/fork-ray-tracing.md](docs/fork-ray-tracing.md) — трассировка лучей.

---

## Требования

- Linux x86_64, `ntsync` в ядре (желательно), Mesa RADV (или проприетарный
  драйвер Vulkan).
- GPU с D3D12/Vulkan, Shader Model 6.6 и mesh shaders.
- CPU с AVX2.
- Wine 11 / Proton Experimental и **vkd3d-proton master** (3.2.0 из Proton
  Experimental падает на шести compute-пайплайнах игры; см.
  [vkd3d-proton](#vkd3d-proton)).
- RAM: комфортно 16 GiB и больше; VRAM: от 8 GiB.
- Rust (версия закреплена в `rust-toolchain.toml`), `cargo-xwin` и MSVC-таргет.

Конфигурация, на которой шла разработка: AMD RX 6600 (RADV), Proton
Experimental 11, vkd3d-proton 3.2, 16 GiB RAM. Это ориентир, а не требование.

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

```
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
export WINEPREFIX="$HOME/.local/share/Steam/steamapps/compatdata/<prefix>/pfx"
export WINEDLLOVERRIDES="d3d12,d3d12core,dxgi=n,b"
export VICTORY_CONFIG='Z:\path\to\victory.toml'

"$PROTON/files/bin/wine" \
  ./target/x86_64-pc-windows-msvc/release/victory.exe \
  run --execute --console series-s \
  'Z:\path\to\game\game_scarlett_master.exe'
```

- `--console series-s` — профиль Series S (1080p, мягче картинка).
- `--console series-x` — профиль Series X.

Первый запуск: слой переводит шейдеры на лету и собирает пайплайны, поэтому
картинка может появиться не сразу, а мир — оставаться тёмным минуту-другую пока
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

## vkd3d-proton

Стоковый vkd3d-proton 3.2.0 (Proton Experimental 11) падает на шести
compute-пайплайнах игры. Они строят GPU-куллинг и indirect-аргументы, поэтому без
них мир почти пустой: видны колёса и пара пропсов, остальная геометрия вообще не
сабмитится.

Нужен более новый билд. Проверено на vkd3d-proton master, коммит `71cae09`
(2026-11-25), application version 3.2.0, build `71cae091b06571e`.

Сборка и установка (оригиналы сохрани как `*.orig`):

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
`compiler crashed making a pipeline`. Более новые, чем 3.2.0, сборки тоже должны
подойти — важен фикс для этих compute-шейдеров.

---

## Что изменено для нормального рендера

Эти эксперименты раньше включались под Wine по умолчанию и ломали картинку;
теперь они opt-in (`=1`):

| Переменная | По умолчанию | Почему |
|---|---|---|
| `VICTORY_PORT_CONSTANTS` | `0` | in-place 32-битная память под Wine не видит записи игры → чёрный мир |
| `VICTORY_PORT_DESCRIPTORS` | `0` | ещё тестируется |
| `VICTORY_PORT_GUARD` / `PORT_JOURNAL` | `0` | ещё тестируются |
| `VICTORY_SYNC_FINE` | `0` | ещё тестируется |

Стриминг текстур и пайплайнов приведён к значениям Windows:

- `VICTORY_TEXTURE_STAGE_MS=250` (под Wine было 4);
- до 128 MiB текстур за проход (под Wine было 32 MiB), catch-up ×3;
- `VICTORY_TEXTURE_ROOM_PERCENT=90` (было 52);
- `VICTORY_CARD_ROOM_FOR_TARGETS_MB=3072` (было 1536);
- `VICTORY_PIPELINE_WAIT_MS=500` (было 50);
- `VICTORY_SCREEN_WAIT_MS=10000` (было 250);
- стек воркеров компиляции пайплайнов: 64 MiB (было 16 MiB);
- `VICTORY_AMBIENT=0.8` под Wine: заглушка для непрямого света, который игра
  ищет лучами. Без неё ночные сцены и интерьеры остаются чёрными; `0`
  выключает.

Каждую из них всё ещё можно переопределить через `VICTORY_*`.

---

## Производительность на стоковом Proton

Нормального FPS на стоковом Proton ждать не стоит. Узкое место — Wine, а не GPU:

- Слою нужно каждый кадр узнавать, какие участки памяти игры изменились. На
  Windows для этого есть `GetWriteWatch`; под Wine этот вызов обходит **весь
  список VMA** — O(VMAs). При десятках тысяч маппингов один вызов стоит около
  0.1 мс, а слой делает много вызовов за кадр, поэтому только отслеживание
  памяти съедает десятки миллисекунд CPU на кадр.
- Слой также копирует и сравнивает память, которую делят игра и карта. Это
  вторая крупная статья расходов CPU.
- Стоковый Proton не сохраняет D3D12 pipeline library под Wine, поэтому
  пайплайны пересобираются каждый запуск.
- Компилятор DXBC/DXIL в vkd3d-proton однопоточный на пайплайн; сборка тысяч
  пайплайнов на первом запуске занимает минуты.

В форке есть Wine-эксперименты, снижающие стоимость write-watch (регистрация
watch-ов, объединение регионов, reader/writer lock в `ntdll`), но в стоковый
Proton они не входят. Без них мир работает на единицах FPS даже на быстрой
карте: GPU большую часть времени простаивает, а CPU занят отслеживанием памяти.
Если нужен больший FPS — работать надо в Wine (`GetWriteWatch`,
`NtGetWriteWatch`, регистрация write-watch), а не в рендерере.

Меню и экраны загрузки ограничены 30 FPS и обычно выглядят нормально; FPS в
мире ограничен описанным выше.

---

## Известные ограничения

- **Скорость.** FPS в мире ограничен отслеживанием памяти и копиями под Wine
  (см. выше). GPU часто ждёт с пустой очередью.
- **Трассировка лучей** по умолчанию выключена. Без неё тени и интерьеры могут
  быть слишком тёмными или светлыми; `-RayTracing` включает RT ценой скорости.
- **Стоковый vkd3d-proton 3.2.0** падает на шести compute-пайплайнах; слой ловит
  падение и исключает их, из-за чего мир остаётся почти пустым. Обнови
  vkd3d-proton (см. [vkd3d-proton](#vkd3d-proton)); на master они собираются.
- **Текстуры** первых минут подгружаются поздно; поверхности могут быть
  чёрными или пустыми.
- **Пайплайны** не кэшируются через D3D12 pipeline library под Wine.
- Далёкие объекты и листва могут мерцать; часть текста интерфейса мыльная.

---

## Если что-то не так

**Чёрный экран, но окно живо**

- Проверь, что `VICTORY_PORT_CONSTANTS` не `1` (по умолчанию `0`).
- Попробуй `VICTORY_OUTPUT=1920x1080`.
- Посмотри лог: строки `renderer port 1`, `no host pipeline`, `device removed`.

**Видны только колёса и пара пропсов, мир почти пустой**

- Не хватает compute-пайплайнов GPU-куллинга. Ищи в логе
  `compiler crashed making a pipeline` и обнови vkd3d-proton (см.
  [vkd3d-proton](#vkd3d-proton)).

**Пропали модели или часть геометрии**

- Не держи устаревший `cache/pipelines/warm-bad.txt`: удали файл или запусти с
  `VICTORY_WARM_BAD=0`. Записи без fingerprint применяются к каждому запуску.
- Увеличь `VICTORY_PIPELINE_WAIT_MS` (500 или больше).
- Прогони `victory warm --used`.

**Всё выглядит чёрными силуэтами; ночные сцены слишком тёмные**

- Выключена заглушка непрямого света. Под Wine она включена по умолчанию
  (`VICTORY_AMBIENT=0.8`); `0` выключает, `1` берёт всю оценку.

**В мире висят чёрные ромбы-иконки**

- Это маркеры взаимодействия игры. Пока их текстура не загружена, они
  показывают нейтральную (чёрную) текстуру. Дай очереди текстур разгрузиться
  (`textures picked by index`), а на следующих запусках используй
  `VICTORY_TEXTURE_STORE`, чтобы уже виденные текстуры оставались.

**Мир долго остаётся тёмным после загрузки**

- Стримятся десятки тысяч текстур. Дай 2–3 минуты и проверь в логе
  `textures picked by index: ... uploaded ... waiting`.

**Мало RAM / активный swap**

- `VICTORY_RESIDENCY=1` (по умолчанию под Wine) ограничивает prefetch.
- При необходимости уменьши `VICTORY_TEXTURE_STAGE_MS` и
  `VICTORY_TEXTURE_ROOM_PERCENT`.

**Диагностика**

```bash
VICTORY_D3D12_DRED=light   # отчёт о device removed (сборка diag)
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
