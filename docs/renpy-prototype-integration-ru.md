# Ren'Py core prototype — отдельный патч, не релиз

`renpy-core.patch` применяется поверх интегрированной типизированной доски (board_fields + story_play) из `ww082-redesign/source`. Точка входа `writer_world_core::story_play::renpy`:
```rust
use writer_world_core::story_play::renpy::{compile_saved_board, EntryMode};
let script = compile_saved_board(&db, board_id, start_id, EntryMode::Standalone)?;
// script.text — UTF-8 .rpy, script.exported_cards / script.warnings — отчёт.
// Diagnostic содержит код, board/card/edge/variable ID, сообщение.
// Встраивание в существующий проект: EntryMode::ExistingProject, script.entry_label.
// Diagnostic намеренно отдельный core type: в UI отобразить message и ID.
```
`compile_saved_board` читает карточки/связи/переменные одной доски в согласованной read transaction, затем закрывает её перед чистой компиляцией. `compile` принимает неизменяемые срезы моделей. Ни одной файловой операции, загрузки ассета, SDK, изменения проекта/данных, нового пакета или запуска стороннего кода. Выход только Rust String; UI/file write/Save API, folder bundle и tkinter/GUI в пакет **не входят**.

Поддерживаются: typed dialogue speakers and ordered lines, legacy line (speaker + text), legacy dialogue content (narrator с явным warning), scene/ending text, choice (+ порядок из PlaySession, legacy strings), condition (closed typed grammar), explicit assignment = (ровно одно событие на посещение), jump / legacy jump with choices, hub / automatic edges, interactive loops and endings. Unsupported `+=`/`-=` reject (нет finite runtime overflow contract; нельзя выдавать несовпадающую семантику). Page/atlas excluded with diagnostic; unknown or atlas target blocks route; metadata + images excluded explicitly, no private paths in script; copied typed snapshots not refreshed from original World. Automatic no-interaction cycle hard error. Text tags, interpolation, quotes and Unicode controls escaped/rejected per documented contexts; verify actual renderer before claiming complete literal rendering.

В first release GUI: выбрать одну доску и старт, сохранить обычные авторские pending edits, вызвать compile_saved_board, показать предупреждения с ID, предложить сохранить новый .rpy (create_new / no overwrite; атомарная публикация). Standalone label start заменяет demo script in a new empty Ren'Py project; ExistingProject omits start, public namespaced label entry. Это не готовая игра и не EXE. Не перезаписывать проект Ren'Py/WorldWriter, не подключать user Python. Устойчивые IDs не гарантируют совместимость сохранений Ren'Py после изменений текста. Текущий JSON/MCP и source schema неизменны.

Тесты: `cd writer-world-core && cargo test --test renpy_export` (5 bounded cases incl. real temp DB); также `cargo test --test story_play`. В этом draft не запускались: root управляет serial build. Patch application `git apply --check --whitespace=error-all` на merged source пройден. Реальный SDK отсутствовал; после merge обязательно официальный pinned Ren'Py 8.x `renpy.sh <temp-project> compile` / `lint --error-code` и actual branch/testcases. Не считать unit syntax check реальной игрой. Сценарий из test fixture можно сохранить в отдельный temp project из generated output; добавить unit fixture gate WW_RENPY_FIXTURE если понадобится, затем independent verification обеих веток и буквального текста. Опциональный bundle с images требует отдельной secure asset copier, explicit consent scope, validation и tests; см. vn-export-plan.md.

Официальные источники: https://renpy.org/doc/html/dialogue.html, https://renpy.org/doc/html/label.html, https://renpy.org/doc/html/menus.html, https://renpy.org/doc/html/text.html, https://renpy.org/doc/html/cli.html.
