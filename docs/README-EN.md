# Craftistory

**Write stories, build worlds, and design branching narratives in one local workspace.**

Craftistory (formerly WorldWriter) is a desktop editor for writers, narrative designers, and game developers. Your projects remain local. No installer is required.

[Русский](../README.md) · [Follow @Craftistory on X](https://x.com/Craftistory)

## Download

**Stable 0.82 (WorldWriter):** [Windows x64 ZIP](https://github.com/S-kotji/Craftistory/releases/download/v0.82/WorldWriter-Windows-x64-v0.82.zip) · [Standalone EXE](https://github.com/S-kotji/Craftistory/releases/download/v0.82/WriterWorld.exe)

**Craftistory prerelease:** 0.83 Beta 3 · [ZIP · Windows x64](https://github.com/S-kotji/Craftistory/releases/download/v0.83-beta.3/Craftistory-Windows-x64-v0.83-beta.3.zip) · [EXE · Windows x64](https://github.com/S-kotji/Craftistory/releases/download/v0.83-beta.3/Craftistory.exe)

[All releases](https://github.com/S-kotji/Craftistory/releases) · [Changelog (Russian)](../CHANGELOG-RU.md)

The new prerelease uses `Craftistory.exe`. Previously published releases keep their original filenames.

## One project, a whole world

Actual prerelease application frames from the original Lantern Coast demo project (Linux/Iced/TinySkia, 1920 × 1080), not mockups.

**Manuscript**

![Manuscript](showcase/craftistory-preview/craftistory-manuscript.png)

**Story board**

![Story board](showcase/craftistory-preview/craftistory-story-board.png)

**World map**

![World map](showcase/craftistory-preview/craftistory-world-map.png)


<details>
<summary>More workspaces</summary>

**World editor**

![World editor](showcase/craftistory-preview/craftistory-world-editor.png)

**Story preview**

![Story preview](showcase/craftistory-preview/craftistory-story-preview.png)

**Export**

![Export](showcase/craftistory-preview/craftistory-export.png)

</details>

## Workspaces

- **Manuscript:** paginated editing, a page and folder tree, formatting, images, tables, links, page-title search, tabs, handwriting annotations and text statistics.
- **Story board:** visually connect scenes, dialogue, choices, conditions, transitions and other story elements. Add flexible fields, arrange nodes, and play through branches.
- **World:** organize characters, locations, items, organizations, crafting recipes and custom categories, with descriptions, images and references.
- **Map:** add backgrounds, linked markers, routes, captions and freehand annotations.
- **Export:** UTF-8 plain text, Markdown, HTML, PDF, game-data JSON, and text-only Ren’Py scripts. [PDF](publication-core.md) · [Game data](game-export-v1.md) · [Engine adapters](engine-adapters/README.md).

Available in Russian, English, Simplified Chinese, Japanese, and Spanish. Light and dark themes, accent color, adjustable panels and first-run setup.

## Projects and saving

The new prerelease creates `.cstory` projects. Existing `.nw` and `.storyproj` projects open without renaming. New settings are stored separately under `%APPDATA%/Craftistory`; previous settings are not migrated.

Keep the project file together with its matching resource folder. Back up both before updating. Manual saving and autosaving are available, but are not substitutes for backups.

On Windows, Help → Register .cstory (icon and opening) is designed to optionally register the project type for the current user, without replacing an already selected default application.

## Get started

Download the portable ZIP or standalone Windows x64 EXE from the desired release. Extract the ZIP into its own folder and launch the app. No installer is needed; Windows requires the Microsoft Visual C++ Runtime x64.

## Optional MCP

Connect a compatible AI client to the optional local read-only MCP server. Its 13 tools can read saved manuscript, world and story data. It runs over stdio on request, does not edit projects or execute arbitrary commands. The client can transmit returned text to its chosen model. [Setup and limitations (Russian)](MCP-RU.md).

## Build from source

On Windows, use [Rust](https://rustup.rs/) and Visual Studio C++ Build Tools (MSVC). Run [run.bat](../run.bat) or:

~~~powershell
cd craftistory-app
cargo build --locked --release --bin craftistory-app
~~~

[Run instructions](../README-run.txt) · [Interface](../craftistory-app/) · [Core](../craftistory-core/)

Found a bug? [Open an issue](https://github.com/S-kotji/Craftistory/issues/new) with your version, reproduction steps and a screenshot if possible.
