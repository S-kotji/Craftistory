<div align="center">
  <img src="docs/showcase/worldwriter-logo.png" alt="Мэйдочка — маскот Craftistory" width="144">
  <h1>Craftistory</h1>
  <p><strong>Истории, миры и сюжетные развилки — в одном рабочем пространстве.</strong></p>
  <p>Локальный редактор для писателей, сценаристов и разработчиков игр. Ранее WorldWriter.</p>
  <p><a href="docs/README-EN.md">English</a> · <a href="https://x.com/Craftistory">X · @Craftistory</a></p>
</div>

## Скачать

**Стабильная 0.82 (WorldWriter):** [ZIP · Windows x64](https://github.com/S-kotji/Craftistory/releases/download/v0.82/WorldWriter-Windows-x64-v0.82.zip) · [Отдельный EXE](https://github.com/S-kotji/Craftistory/releases/download/v0.82/WriterWorld.exe)

**Тестовая версия Craftistory:** 0.83 Beta 3 · [ZIP · Windows x64](https://github.com/S-kotji/Craftistory/releases/download/v0.83-beta.3/Craftistory-Windows-x64-v0.83-beta.3.zip) · [EXE · Windows x64](https://github.com/S-kotji/Craftistory/releases/download/v0.83-beta.3/Craftistory.exe)

[Все версии](https://github.com/S-kotji/Craftistory/releases) · [Список изменений](CHANGELOG-RU.md)

Без установки. Проекты хранятся локально. Новая тестовая сборка использует `Craftistory.exe`; старые опубликованные версии остаются под исходными именами файлов.

## Один проект, целый мир

Реальные кадры предварительной сборки Craftistory на оригинальном демонстрационном проекте Lantern Coast (Linux/Iced/TinySkia, 1920 × 1080), не макеты.

**Рукопись**

![Рукопись](docs/showcase/craftistory-preview/craftistory-manuscript.png)

**Сюжетная доска**

![Сюжетная доска](docs/showcase/craftistory-preview/craftistory-story-board.png)

**Карта**

![Карта](docs/showcase/craftistory-preview/craftistory-world-map.png)


<details>
<summary>Ещё рабочие зоны</summary>

**Мир**

![Мир](docs/showcase/craftistory-preview/craftistory-world-editor.png)

**Прохождение истории**

![Прохождение истории](docs/showcase/craftistory-preview/craftistory-story-preview.png)

**Экспорт**

![Экспорт](docs/showcase/craftistory-preview/craftistory-export.png)

</details>

## Рабочие зоны

- **Рукопись:** постраничное редактирование, дерево глав и папок, форматирование, иллюстрации, таблицы и гиперссылки. Поиск по названиям страниц, вкладки, рукописные пометки, статистика текста.
- **Сюжетная доска:** карточки сцен, диалогов, выборов, условий, переходов и других сюжетных элементов; гибкие поля, связи, авторазмещение и прохождение развилок.
- **Мир:** персонажи, локации, предметы, организации, крафты и собственные категории. Описания, изображения и ссылки между объектами.
- **Карта:** фон, метки, маршруты, подписи, ссылки на объекты мира и рисование поверх карты.
- **Экспорт:** TXT (UTF-8), Markdown, HTML, PDF, игровые данные JSON и текстовые сценарии Ren’Py. [PDF](docs/publication-core.md) · [Игровые данные](docs/game-export-v1.md) · [Импортёры для движков](docs/engine-adapters/README.md).

Интерфейс на русском, английском, упрощённом китайском, японском и испанском. Светлая и тёмная темы, акцентный цвет, настраиваемые боковые панели и начальная настройка.

## Проекты и сохранение

В новой тестовой сборке создаются файлы `.cstory`. Существующие `.nw` и `.storyproj` открываются без обязательного переименования. Настройки новой сборки хранятся отдельно в `%APPDATA%/Craftistory`; старые не переносятся.

Храните файл проекта **вместе с одноимённой папкой ресурсов**. Перед обновлением сделайте их резервную копию. Редактор поддерживает ручное сохранение и автосохранение после паузы; при непрерывном редактировании изменённого документа — не реже раза в три минуты. Это не заменяет резервные копии.

В Windows пункт «Справка → Зарегистрировать .cstory (значок и открытие)» предназначен для добровольной регистрации типа файла текущим пользователем, без смены уже назначенного приложения.

## Как начать

1. Скачайте ZIP либо отдельный Windows x64 EXE из нужного релиза.
2. ZIP распакуйте в отдельную папку, запустите программу. Установщик не нужен; на Windows требуется Microsoft Visual C++ Runtime x64.
3. Создайте проект или откройте существующий.

## MCP (по желанию)

Локальный MCP-сервер позволяет совместимому ИИ-клиенту читать сохранённые главы, объекты мира, доски, сюжетные связи, переменные и карту через 13 инструментов. Включается только по вашему решению. Работает через stdio; не редактирует проект и не выполняет произвольные команды. Клиент может передавать полученный текст выбранной модели. [Настройка MCP и ограничения](docs/MCP-RU.md).

## Сборка из исходников

Для Windows нужны [Rust](https://rustup.rs/) и Visual Studio C++ Build Tools (MSVC). Запустите [run.bat](run.bat) либо:

~~~powershell
cd craftistory-app
cargo build --locked --release --bin craftistory-app
~~~

[Инструкция](README-run.txt) · [Интерфейс](craftistory-app/) · [Ядро](craftistory-core/)

Нашли ошибку? [Откройте Issue](https://github.com/S-kotji/Craftistory/issues/new), укажите версию, шаги воспроизведения и, по возможности, приложите снимок экрана.
