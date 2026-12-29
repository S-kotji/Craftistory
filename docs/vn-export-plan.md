# WorldWriter — экспорт визуальных новелл (план, не реализовано)

Рекомендация: **Ren'Py первым**. Один пункт «Экспорт → Визуальная новелла → Ren'Py (.rpy)…», действительно выдающий редактируемый сценарий с персонажами, репликами, развилками и концовками, а не переименованный JSON. Следующим — TyranoScript (.ks, веб-ориентированный движок). Ink и Yarn Spinner — отдельная группа «Интерактивный сценарий»; это языки/рантаймы ветвящегося повествования, не самостоятельные полноценные VN-движки. Naninovel — отложить: Unity + приобретаемая лицензия, ограничения EULA. Не включать сторонние SDK в WorldWriter, не требовать аккаунт, оплату или сервер. Текущий JSON для Godot/Unity/UE и PDF не заменять. Пользователь выбирает формат/движок, а затем доску и стартовую карточку.

## 1. Цели и совместимость

| № | Формат | Результат и проверка |
|---|---|---|
| 1 | Ren'Py 8.x | UTF‑8 .rpy + при явном выборе переносимая папка материалов; штатные label/say/menu/if/jump/return. Бесплатный движок, коммерческое использование разрешено. Реальный SDK compile/lint + запуск веток. |
| 2 | TyranoScript V6 | UTF‑8 .ks, `data/scenario/ww_story.ks`, `*label`, `[jump target=*...]`, `[link]/[endlink]` + `[s]`, штатные character/background tag; движок бесплатный. Не обещать, что произвольный .ks превратится в визуально редактируемые компоненты TyranoBuilder — Builder отдельный визуальный интерфейс над Script и допускает вставку script-тегов. Проверять в TyranoScript; совместимость Builder отдельно до объявления. |
| 3 | Ink | .ink с knots/diverts/choices/VAR; MIT, не требуется Unity. Можно проверить реальным inklecate; компилированный JSON Ink отличается от WorldWriter JSON. Это повествование, не полноценный визуальный движок: отрисовка персонажей, сцены, звуки, меню — задача интеграции. |
| 4 | Yarn Spinner | .yarn с node titles, text/option, jump, declarations; команды для визуализации требуют runtime/host bindings. Проверить синтаксис компилятором выбранной версии; при необходимости отдельный каталог для host-интеграции. Не обещать автономную игру. |
| 5 | Naninovel | .nani (генерировать независимый plain-text сценарий в перспективе); @choice/@goto/@if/@set, label, character text; отдельная лицензия Unity-пакета, EULA ограничивает использование Naninovel для создания средств авторинга и конкурирующих продуктов, не включать runtime/исходники и не скачивать для разработки до проверки разрешения/лицензии. Не рекламировать как бесплатный тестируемый движок. |

Официальные источники (проверены поиском; версия SDK в QA фиксируется при фактической загрузке):
- [Ren'Py engine / free/open source](https://www.renpy.org/index.html), [download](https://www.renpy.org/latest.html), [license](https://renpy.org/doc/html/license.html), [quickstart](https://renpy.org/doc/html/quickstart.html), [label/jump/return](https://www.renpy.org/doc/html/label.html), [Character/say](https://renpy.org/doc/html/dialogue.html), [menu](https://renpy.org/doc/html/menus.html), [literal text/interpolation and tags](https://www.renpy.org/doc/html/text.html), [CLI compile/lint/test](https://www.renpy.org/doc/html/cli.html).
- [TyranoScript V6 tags](https://tyranoscript.com/tag/), [branching](https://tyranoscript.com/usage/tutorial/link), [TyranoBuilder: отличие от Script](https://tyranobuilder.com/about/), [Builder branches / Script component](https://tyranobuilder.com/tutorials/adding-story-branches-and-player-choices).
- [Ink official repository/compiler/MIT](https://github.com/inkle/ink), [WritingWithInk](https://github.com/inkle/ink/blob/master/Documentation/WritingWithInk.md), [RunningYourInk](https://github.com/inkle/ink/blob/master/Documentation/RunningYourInk.md).
- [Yarn nodes/options](https://docs.yarnspinner.dev/write-yarn-scripts/scripting-fundamentals/lines-nodes-and-options), [jump](https://docs.yarnspinner.dev/write-yarn-scripts/scripting-fundamentals/jumps).
- [Naninovel scripting](https://naninovel.com/guide/scenario-scripting), [choices](https://naninovel.com/guide/choices), [variables](https://naninovel.com/guide/variables), [license/install](https://naninovel.com/guide/getting-started), [EULA](https://naninovel.com/eula).

## 2. Основание в текущих исходниках

Не переносить Python-бету, не парсить UI-геометрию. В 0.82 Beta 1 `writer-world-core/src/game_export.rs::snapshot` читает SQLite в согласованной транзакции; v1 JSON сохраняет строковые ID (включая >2^53), extra_json как данные, граф связей, переменные, карты, страницы и opaque image ID, специально отбрасывая локальные пути. Документация `docs/game-export-v1.md`, `docs/engine-adapters/README.md`. JSON НЕ исполняется и не содержит изображений. Нужен **новый** читатель/компилятор истории, а не ослабление privacy-контракта JSON.

Источники семантики: `writer-world-core/src/story_graph.rs` (9 прежних сюжетных типов и 6 типов связи), `writer-world-core/src/story_play.rs` (прохождение: мир/атлас не являются сюжетными выходами; choice order; condition True/False; jump требует jump edge; legacy choice_jump; action выполняется на каждом посещении; финал не выходит), `writer-world-core/src/story_play/expr.rs` (закрытая ограниченная грамматика). `board-data-draft/writer-world-core/src/board_fields.rs` сейчас проектирует KEY `ww_board_fields_v1`: dialogue_left/right + stable local Participant.id, dialogue_lines[speaker_id,text], scene_image, scene_participants, condition_context, transition_from/to, hub_context, portrait, location_image, page_text. WorldSnapshot копирует name/descriptions/image_path/extra независимо от изменения/удаления объекта. После слияния сверить итоговые имена/типы и новые сюжетные правила; не связывать экспорт с полуготовой копией.

Предлагаемая архитектура: `writer-world-core/src/vn_export/{mod,ir,validate,renpy,assets}.rs`. Один неизменяемый snapshot, типизированный промежуточный NarrativeIR (BoardId/NodeId/EdgeId/SpeakerId/VarId, SourceSpan, Text, DisplayAsset, Sequence of say/menu/branch/assign/jump/end), валидация + форматные backend writers. Общий IR не является новым форматом проекта/новой миграцией. Переиспользовать/restructure существующую типизацию выражений и порядок choice в core, не расходиться отдельным парсером. Адаптеры исходного JSON/MCP остаются как есть. Приложение вызывает export с сохранёнными pending edits по нормальному workflow; чтение не изменяет DB, кроме обычного отдельного Save. API pure `compile(snapshot, options) -> Result<Bundle, Diagnostics>`; I/O запись независимой функцией.

## 3. UX первого Ren'Py экспорта

Окно выбора:
- Сценарная доска (только список существующих; текущая по умолчанию)
- Начальная карточка (по умолчанию единственный сюжетный корень; если несколько — требуется выбор, сортировка ID. Для цикла без корней пользователь выбирает старт. Не считать первое название/координату началом.)
- Режим «Сценарий (.rpy)» (без графических файлов; обозначает проигрываемый текстовый сценарий, не готовую игру) или «Сценарий и изображения (папка)» (явно показывает список/размер файлов). Выбор «Самостоятельный старт» (в пустом Ren'Py проекте заменяется демонстрационный script.rpy вручную; label start включён) либо «В существующий проект» (без label start, инструкция jump/call namespace entry). В MVP допустимо ограничиться первым .rpy+скопируй вместо демо, но нельзя генерировать второй конфликтующий label start и обещать просто вставить.
- Проверка заранее: список ERROR/WARN с названием и board/card/edge/var ID, поля, причина и «Открыть карточку». Показывать реально достижимые финалы и недостижимые карточки/атлас как исключённые. Не обещать поддержку всего мира/рецептов/карт и не выбрасывать без отчёта. Отмена ничего не меняет.
- Выбор новой папки/файла через системный диалог, без перезаписи существующих продуктов пользователя. Для папки сначала staging в родительской папке, проверка всех преобразований и файлов, закрытие/flush, commit rename только при отсутствии целевого пути (платформенный no-replace), убрать staging при ошибке/отмене. Для .rpy -- create_new/temp + атомарная публикация без clobber. Лимиты/прогресс/Cancel; исходники и версии не перезаписывать.
- Отчёт `worldwriter-export-report.json` для папки (schema=1, source IDs, target names, line spans, diagnostics, exported assets sizes/hash, no absolute paths). .rpy standalone — краткий итог UI (без неявной записи соседних файлов); файл содержит только технические фиксированные ASCII/числовые source-id комментарии.
- Папка-результат: `game/ww_story.rpy`, `game/images/ww/<digest>.<ext>`, `README.txt` (инструкции для пустого либо существующего проекта), `worldwriter-export-report.json`. Не включать Ren'Py executable, .rpyc, .py, package distribution или чужой skin. В пользовательском SDK создаётся новый проект через Launcher; содержимое game переносится туда согласно инструкции. Это переносимый сценарий/ресурсы, а не готовый EXE.

## 4. Правила компиляции графа и отображения

Стабильный ASCII namespace, например `ww_b_n42_c_n105` для board 42/card 105; signed i64 encode sign separately (n/p, avoid abs(i64::MIN) overflow; choose unambiguous `p42`/`m42`). `ww_b_p42_var_p9`, `ww_b_p42_c_p105_sp_3` для локального participant u64. Никогда не deriving from names (одно имя может принадлежать двум лицам, Unicode, пробелы, rename, Python keywords); не по индексу/координате. Для linked legacy speaker name, ambiguity диагностировать, использовать anonymous literal speaker или локальный synthetic id из stable card, не resolve по схожему имени. Каждая достигнутая карточка ровно один label, порядок вывода deterministic ID, каждый путь заканчивается явным jump/return; отсутствие перехода ошибка, не падение в следующий по файлу label. Циклы/hub merges не разворачивать/дублировать, прыжок назад в label; не call/return для графа. Собственный старт содержит `jump ww_…`; integration entry при необходимости вызывать по документированному contract; return завершает сценарий на finale согласно режиму.

| Тип WorldWriter | Ren'Py 1-я версия |
|---|---|
| dialogue | `define <speaker> = Character(<literal name>)`, ordered typed lines: speaker id → `<speaker> "реплика"`. Несколько участников и монолог = тот же тип. Legacy content parse только по существующей documented parse_dialogue_script если это действительно сценарные реплики, иначе narrator; legacy dialogue purpose/short desc это авторские данные, не бездумно превращать в речь. Не терять authored text: report. |
| line (старый) | Сохраняется, speaker/dialogue_text (fallback content, narrator), stage_direction в metadata или явно выбранной narration настройке. Удаление типа из NEW creation не затрагивает старые проекты. |
| scene | scene_summary/явное повествовательное content → narrator (goal/meta не говорить игроку); если пользователь явно включил визуальные материалы и scene_image является импортированным изображением фона, определить `image ww_bg_<digest> = "images/ww/..." `, `scene ww_bg_...`; участники лишь метаданные/снимки. Не ставить портреты-карточки автоматически как полноразмерные спрайты, не подменять арт заглушками. |
| choice | prompt как `menu:` caption; каждый вариант/edge с явным label и `jump` на target. Порядок совпадает с PlaySession (declared names + appended-tail + stable edge ID), resolve fallback target title как в PlaySession, проверка пустых/дублирующихся labels и несвязанных объявленных вариантов. Не интерпретировать текст как условный код. |
| condition | `if <compiled typed AST>:` jump true edge; `else:` jump false edge. Одна из каждого вида обязательна. condition_context — только данные, НЕ автоматически проверка наличия предмета. Реальная проверка инвентаря требует declared bool/number в IR; если поле содержится только как картинка, нет expression — ERROR, не подстановка true/false. |
| instruction | Строгое generated `$ ww_var = <compiled AST>` / bounded numeric add/sub; именно один раз на посещение, перед jump; instruction_note/комментарий не исполнять; неизвестная команда → ERROR. |
| jump | Одна связь jump; transition_from/to скопированные локации — контекст; destination background может быть применён по явному правилу «использовать изображение локации как фон» в visual bundle, иначе только отчёт. Связь задаёт реальное направление, не title/jump_target. Старый jump-with-choices → menu с choice/jump edge. |
| hub | Сливает любое число входящих; при одном выходе jump. Если в фактической доске несколько выходов и PlaySession предлагает все — menu equivalent, с подписями; либо ERROR «Выберите переход / создайте Выбор», если итоговые новые правила требуют одного выхода. Hub_context только описание; не меняет логику. |
| ending | Повествовательный ending_result/content если есть, `return`; исходящие legacy связи не исполняются, явное WARNING. |
| character/location/item/organization/craft/notes | Атлас/сведения о мире, не исполняемые карточки. Не генерировать игровые механики/инвентарь автоматически. Исключить из сюжета и показать counts. Если вход/выход на такую карточку выглядит частью ожидаемого маршрута, diagnostic с ID, не обходить молча. |
| page | Пока тип документ-контекст в IR, содержимое независимого page_text. Если после интеграции явно объявлен сюжетным узлом с корректными edges — narrator/show custom screen только при документированном правиле (документ как текстовый блок, без выполнения .txt). Если только атлас — не автоматическое включение в сюжет; экспорт текстом в metadata/report либо отдельный opt-in. |
| прочие legacy/unknown | Неизвестный формат или тип — ошибка на достижимом playable route; недостижимые/atlas records не исполняются, отчёт. |

Обычный сюжетный узел с несколькими исходами: не выбирать первый/последний молча. Если текущее PlaySession представляет их игроку, сохранить choice menu с effective labels и диагностикой ambiguous/duplicate; если UI не обещает такой выбор, требовать явный «Выбор». State-free automatic loops без player interaction (instruction/condition/jump/hub/menu-free переходы) могут заморозить движок; проверить SCC графa автоматических участков и reject возможные циклы без гарантированного интерактивного шага (консервативное объяснение как исправить). Не запрещать обычные циклы возврата через диалог/осмысленный выбор. Не использовать MAX_TRANSITIONS rehearsal как искусственное ограничение выпускаемой истории. Достижимые тупики = ошибка. Недостижимые альтернативные ветви в board = warning, не добавлять второй auto-start. Для полного графа обязательно обе ветки, не только текущая true ветка.

## 5. Выражения и экранирование (критично)

Текущая grammar `story_play/expr.rs`: Bool/finite f64/Text, русские/английские логические ops, сравнения только одинакового типа, ordering numeric, unary not, скобки и documented assignment = += -=. Имена normalize lowercase; дубликаты/невалидные имена, unknown vars и invalid typed initial value → ERROR. Лексер ограничивает 4096 bytes, 128 tokens, depth 16; не расширять для export. Выделить AST из общего парсера с static type check, отдельный interpreter для rehearsal и backend compiler. Не вставлять `condition_expression` / `instruction_expression` / `extra_json` как Python. Никаких eval/exec, import, attr, function-call, subscript, external resource, interpolation, произвольных fields. Bool/num/string сериализуются строго по типу. `default ww_b_..._var_... = True/0.0/"literal"` для rollback/save; `default` не переинициализируется при цикле. Integration entry состояние variables должен документироваться (initial values на новый game; повторный вход сохраняет состояние, reset only explicit action). Validate f64 literals and generated +/- arithmetic, avoid Python integer semantic drift by emitting explicit float literal where Num; guard overflow finite at runtime (known generated fixed helper using standard numeric checks if necessary) or block +=/-= whose semantics cannot be faithfully guaranteed. Validate type and both boolean branches statically: rehearsal eagerly checks both operands, target short-circuit must not skip error (static typed check and invariant values). Test signed zero, finite edge, case duplicate, Cyrillic boolean tokens, commas, string escapes. Type-invalid/unsupported expressions never silently change effect.

Два независимых escaping contexts:
1. **String/code literal**: serializer для Ren'Py say/menu literal: UTF-8 Unicode; backslash, double quote, CR/LF, tabs, reserved/control characters; preserve exact whitespace when possible (Ren'Py collapses adjacent spaces; explicit escaped spaces/\n, report unsupported control chars). Не использовать raw triple-quoted block, multiline text cannot break indent. For Python literals in `Character()`, `default` and comparison string, use separately safe Python quoted serializer (e.g. JSON-compatible only verify Ren'Py accepts Unicode/control escape; do not emit JSON bool/null as Python). Reject NUL or unsupported controls with source diagnostic; normalize CRLF to newline only in display context.
2. **Display text**: Ren'Py evaluates interpolation `[` and tags `{`, percent protection, ruby bracket `〖`; double literal left bracket/brace/lenticular bracket and protect `%` as documented before final string escaping. Apply equally to speaker display names/menu/narration. No raw Ren'Py tags even if provided. A quote/newline cannot emit jump/Python, a literal `[some Python expression]` cannot execute interpolation, `{a=jump:...}` cannot create navigation or open URL. Character display name passed via string and validated actual renderer; ensure escapes not applied twice. **Data** variable strings are not display text; preserve original values exactly. For comments/metadata, avoid raw authored newline; preferably comments only IDs and fixed messages, user text JSON in report. Rich text supported plain-text conversion only when schema says HTML, not heuristic stripping (e.g. text "<3" preserved). HTML never executed.

Illustrative generated script (not tested in engine yet; placeholder ASCII IDs only):
```renpy
define ww_b_p12_c_p8_sp_1 = Character("Мира")
default ww_b_p12_var_p3 = False

label start:
    jump ww_b_p12_c_p8

label ww_b_p12_c_p8:
    ww_b_p12_c_p8_sp_1 "Найдём ключ?"
    jump ww_b_p12_c_p9

label ww_b_p12_c_p9:
    menu:
        "Выбор:"
        "Взять ключ":
            jump ww_b_p12_c_p10
        "Не брать":
            jump ww_b_p12_c_p11

label ww_b_p12_c_p10:
    $ ww_b_p12_var_p3 = True
    jump ww_b_p12_c_p11

label ww_b_p12_c_p11:
    if ww_b_p12_var_p3:
        jump ww_b_p12_c_p12
    else:
        jump ww_b_p12_c_p13

label ww_b_p12_c_p12:
    "Дверь открыта."
    return

label ww_b_p12_c_p13:
    "Дверь закрыта."
    return
```

## 6. Ассеты / переносимые пути

В baseline JSON opaque SHA1 от исходной строки — не content digest; нельзя восстановить локальный path из JSON и нельзя ослабить API. Взять asset references из той же DB snapshot до sanitization, только разрешённые поля (typed image_path / explicit linked image), не рекурсивно извлекать URLs из произвольного extra, HTML или .txt. Reuse project's asset ownership checks: ожидаемый относительный `<project>_assets/<filename>` (нормализовать Windows/Unix separators), canonical root внутри directory проекта, строго проверять прямую принадлежность конкретному проекту, обычный файл, не symlink/junction/reparse point, не path traversal, UNC/drive syntax/network, no downloading. Проверки чтения закрепить за opened handle (race/traversal defense); deny alias outside root. Ограничения на bytes и decoded pixels, decode only supported raster PNG/JPEG/WebP (no SVG/scripts, no executables), prefer safe re-encode nominated formats with no new paid deps. Generated names are digest from actual bytes (e.g. SHA-256, normalize chosen extension) and deduplicate by content; no original filename/path leaks. Copy only explicitly used, valid images into bundle. Text-only mode never reads image bytes, not even remote links; explicit WARN image excluded. Missing/corrupt required image chosen for visual export = error with card/field ID or explicit user-approved text-only retry, no fabricated image definitions. Image dimensions/letterbox guidance; do not assume original portrait is a character sprite. Optional future side-image/portrait feature with documented layout and separate tests. Bound output e.g. .rpy/metadata 64 MiB total text, image count/file and bundle size documented; no reading arbitrary unrelated project data, no embedding third-party executables.

## 7. Acceptance / real QA (once merged)

- Rust unit tests pure deterministic bytes, exact string IDs, two same name characters in different cards, renamed titles not changing labels, locale, >2^53 / i64 min/max, local speaker IDs u64, zero unknown-ID diagnostics. Compare generated compiler IR paths with PlaySession actual outcomes (including after repeated action/hub return).
- Snapshot integration: create real temporary DB, new typed participant sequence incl. monologue/multi-speaker, legacy line, scene summary, 2+ choices (and declared vs legacy/appended order), condition both branches, increment/decrement on revisits, hub merge + loop with visible stop, jump, 2 endings, independent graph/notes and World snapshots then mutate/delete World source, ensure exported authored snapshot unchanged. Page text with quotes/newlines; verify .txt not executed. Save/reopen database exact except ordinary intentional Save; test no partial file on cancel/invalid/no write permission/existing output.
- Bad fixture matrix: missing edge, extra condition edges, unlinked choice, duplicate ID/name/label, unknown type/expression, malformed/unknown typed fields, raw Python injection attempt, string including backslash/quotes/newlines, `[`, `{`, `%`, `〖`, malicious title/path, incomplete/invalid variable, automatic-only loop, non-story edges, legacy finale outgoing (warning), missing/nonlocal/corrupt/too-large asset, traversal/symlink. Confirm text rendering literal, not just syntax.
- Real engine test: use official pinned Ren'Py 8.x SDK in isolated temp project (never existing user project; no OS volume changes, SDL dummy audio / muted). Create clean project using packaged launcher template only as needed. Place generated export, ensure exactly one start label, run documented `renpy.sh <project> compile` and `renpy.sh <project> lint --error-code --all-problems` if supported by pinned SDK. Read diagnostics, assert process status. Run scripted navigation via SDK testcases (`renpy.sh <project> test`, version dependent) or actual offscreen/headless where supported and Xvfb/virtual display (not claim headless if display used). Test choose both menus, both branches, update once/visit, loop and terminal, escape hostile display strings, screenshot if visual mode. No test-executed untrusted content outside sandbox; only generated closed syntax; timeouts and cleanup. Stable source labels do NOT guarantee old Ren'Py saved-game compatibility when text/statement locations change; mention that generated .rpy is intended for integration, not in-place patching of existing games.
- Export UI test with actual Iced clicks/dialog callback and selected board/entry, errors and cancellation, existing file protection, generated bundle opens in SDK; direct file functions alone not enough. Windows native smoke if available; clearly label Linux only otherwise.
- **Status at planning time:** local `command -v renpy`, scan available project/shared/tmp/opt for renpy.sh/renpy.py/inklecate produced no SDK. No compiler/lint/engine run yet; source links only and illustrative manual snippet. Do not assert engine compatibility until actual tool smoke confirms. Do not download large SDK now while root serial integration build is active. When implementing, obtain official SDK directly from [download page](https://www.renpy.org/latest.html) in cloud, pin exact package/version, verify official checksum if provided, run tests there. No paid dependencies, no new SDK in product installer.
