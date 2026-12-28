//! Локальное хранилище одного проекта Writer World (SQLite).
//!
//! Схема таблиц и версия схемы совпадают с Python-версией, поэтому проекты
//! открываются и там, и там.

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use sha1::{Digest, Sha1};

use crate::error::{Error, Result};
use crate::models::*;
use crate::story_graph::Utterance;

pub const DEFAULT_CATEGORIES: [&str; 5] = ["Персонажи", "Локации", "Предметы", "Организации", "Крафты"];
const SPACE_FILE_PREFIX: &str = "ww:space:";
const OWNED_SPACE_BOARD_PREFIX: &str = "ww_owned_space_board:";

fn owned_space_board_key(board_id: i64) -> String {
    format!("{OWNED_SPACE_BOARD_PREFIX}{board_id}")
}

fn owned_space_board_record(board: &Board, origin_page: i64) -> serde_json::Value {
    serde_json::json!({"page_id": origin_page, "board_id": board.id,
        "title": board.title, "created_at": board.created_at})
}

fn space_file_board(content: &str) -> Option<i64> {
    content.strip_prefix(SPACE_FILE_PREFIX)?.parse::<i64>().ok().filter(|id| *id > 0)
}


/// Metadata of an exact subtree offered for a user's deletion confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageDeleteEntry {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub node_type: String,
    pub title: String,
    pub marker: Option<String>,
    pub created_at: String,
}

fn page_delete_scope(conn: &Connection, page_id: i64) -> Result<Vec<PageDeleteEntry>> {
    let mut stmt = conn.prepare(
        "WITH RECURSIVE removed(id) AS (
            SELECT id FROM pages WHERE id = ?1
            UNION SELECT p.id FROM pages p JOIN removed r ON p.parent_id = r.id
         ) SELECT p.id,p.parent_id,p.node_type,p.title,
             CASE WHEN substr(p.content,1,3)='ww:' THEN p.content END,p.created_at
           FROM pages p JOIN removed r ON p.id = r.id ORDER BY p.id")?;
    let rows = stmt.query_map([page_id], |r| Ok(PageDeleteEntry {
        id: r.get(0)?, parent_id: r.get(1)?, node_type: r.get(2)?,
        title: r.get(3)?, marker: r.get(4)?, created_at: r.get(5)?,
    }))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Identity metadata for a World object offered for deletion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldDeleteObject {
    pub id: i64,
    pub category_id: i64,
    pub name: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorldDeleteScope {
    Category { id: i64, name: String, is_default: bool, objects: Vec<WorldDeleteObject> },
    Object { entry: WorldDeleteObject, category_name: String },
}

fn world_delete_entry(row: &Row<'_>) -> rusqlite::Result<WorldDeleteObject> {
    Ok(WorldDeleteObject { id: row.get(0)?, category_id: row.get(1)?, name: row.get(2)?, created_at: row.get(3)? })
}

fn world_delete_scope(conn: &Connection, id: i64, category: bool) -> Result<Option<WorldDeleteScope>> {
    if category {
        let row: Option<(String, i64)> = conn.query_row("SELECT name,is_default FROM world_categories WHERE id=?1",[id],
            |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
        let Some((name,is_default)) = row else { return Ok(None); };
        let mut stmt=conn.prepare("SELECT id,category_id,name,created_at FROM world_objects WHERE category_id=?1 ORDER BY id")?;
        let objects=stmt.query_map([id],world_delete_entry)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Some(WorldDeleteScope::Category { id,name,is_default:is_default!=0,objects }))
    } else {
        Ok(conn.query_row(
            "SELECT o.id,o.category_id,o.name,o.created_at,c.name FROM world_objects o JOIN world_categories c ON c.id=o.category_id WHERE o.id=?1",
            [id],|r|Ok(WorldDeleteScope::Object { entry:world_delete_entry(r)?,category_name:r.get(4)? })
        ).optional()?)
    }
}

/// Result of comparing the exact loaded manuscript source inside SQLite.
/// `Current` means the source matched (and, for a checked write, was committed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextPageSource {
    Current,
    Changed,
    Missing,
    Repurposed,
}

/// Ошибка имени категории должна быть понятна пользователю; прочие ошибки SQLite не скрываем.
fn category_write_error(error: rusqlite::Error) -> Error {
    match &error {
        rusqlite::Error::SqliteFailure(code, _) if code.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE => {
            Error::validation("Категория с таким названием уже существует")
        }
        _ => Error::Sqlite(error),
    }
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS project_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS pages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    parent_id INTEGER NULL REFERENCES pages(id) ON DELETE CASCADE,
    node_type TEXT NOT NULL CHECK(node_type IN ('page', 'folder')),
    title TEXT NOT NULL,
    content TEXT NOT NULL DEFAULT '',
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- Separate compatible extension: older readers keep the original pages columns.
CREATE TABLE IF NOT EXISTS page_formats (
    page_id INTEGER PRIMARY KEY REFERENCES pages(id) ON DELETE CASCADE,
    format_index INTEGER NOT NULL CHECK(format_index BETWEEN 0 AND 6)
);

-- Separate vector layer; page deletion cascades without touching manuscript HTML.
CREATE TABLE IF NOT EXISTS manuscript_ink (
    page_id INTEGER PRIMARY KEY REFERENCES pages(id) ON DELETE CASCADE,
    layer TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS world_categories (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    is_default INTEGER NOT NULL DEFAULT 0,
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS world_objects (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    category_id INTEGER NOT NULL REFERENCES world_categories(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    short_description TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    image_path TEXT NOT NULL DEFAULT '',
    extra_json TEXT NOT NULL DEFAULT '{}',
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS boards (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS board_cards (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    board_id INTEGER NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
    card_type TEXT NOT NULL DEFAULT 'note',
    title TEXT NOT NULL DEFAULT 'Новая карточка',
    content TEXT NOT NULL DEFAULT '',
    x REAL NOT NULL DEFAULT 0,
    y REAL NOT NULL DEFAULT 0,
    width REAL NOT NULL DEFAULT 240,
    height REAL NOT NULL DEFAULT 150,
    color TEXT NOT NULL DEFAULT '#E8EDF3',
    linked_object_type TEXT NOT NULL DEFAULT '',
    linked_object_id INTEGER NULL,
    extra_json TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE IF NOT EXISTS board_connections (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    board_id INTEGER NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
    source_card_id INTEGER NOT NULL REFERENCES board_cards(id) ON DELETE CASCADE,
    target_card_id INTEGER NOT NULL REFERENCES board_cards(id) ON DELETE CASCADE,
    connection_type TEXT NOT NULL DEFAULT 'arrow',
    label TEXT NOT NULL DEFAULT '',
    source_anchor TEXT NOT NULL DEFAULT 'right',
    target_anchor TEXT NOT NULL DEFAULT 'left'
);

CREATE TABLE IF NOT EXISTS story_variables (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    board_id INTEGER NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    value_type TEXT NOT NULL DEFAULT 'boolean',
    initial_value TEXT NOT NULL DEFAULT 'false',
    description TEXT NOT NULL DEFAULT '',
    UNIQUE(board_id, name)
);
";

/// Накопитель `SET col = ?` для динамических UPDATE.
#[derive(Default)]
struct SetClause {
    sets: Vec<String>,
    vals: Vec<Value>,
}

impl SetClause {
    fn push(&mut self, column: &str, value: Value) {
        self.sets.push(format!("{column} = ?"));
        self.vals.push(value);
    }

    fn text(&mut self, column: &str, value: &Option<String>) {
        if let Some(v) = value {
            self.push(column, Value::Text(v.clone()));
        }
    }

    fn real(&mut self, column: &str, value: Option<f64>) {
        if let Some(v) = value {
            self.push(column, Value::Real(v));
        }
    }

    fn run(self, conn: &Connection, table: &str, id: i64, touch_updated_at: bool) -> Result<()> {
        if self.sets.is_empty() {
            return Ok(());
        }
        self.run_affected(conn, table, id, touch_updated_at).map(|_| ())
    }

    fn run_affected(mut self, conn: &Connection, table: &str, id: i64, touch_updated_at: bool) -> Result<usize> {
        if touch_updated_at {
            self.sets.push("updated_at = CURRENT_TIMESTAMP".to_string());
        }
        self.vals.push(Value::Integer(id));
        let sql = format!("UPDATE {table} SET {} WHERE id = ?", self.sets.join(", "));
        Ok(conn.execute(&sql, params_from_iter(self.vals.iter()))?)
    }
}

fn opt_int(value: Option<i64>) -> Value {
    value.map_or(Value::Null, Value::Integer)
}

fn absolute_path(path: &Path) -> Result<PathBuf> {
    Ok(std::path::absolute(path)?)
}

fn table_columns(conn: &Connection, table: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let names = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(names)
}

fn page_from_row(row: &Row<'_>) -> rusqlite::Result<Page> {
    Ok(Page {
        id: row.get("id")?,
        parent_id: row.get("parent_id")?,
        node_type: row.get("node_type")?,
        title: row.get("title")?,
        content: row.get("content")?,
        sort_order: row.get("sort_order")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn category_from_row(row: &Row<'_>) -> rusqlite::Result<Category> {
    Ok(Category {
        id: row.get("id")?,
        name: row.get("name")?,
        is_default: row.get::<_, i64>("is_default")? != 0,
        sort_order: row.get("sort_order")?,
    })
}

fn world_object_from_row(row: &Row<'_>) -> rusqlite::Result<WorldObject> {
    Ok(WorldObject {
        id: row.get("id")?,
        category_id: row.get("category_id")?,
        name: row.get("name")?,
        short_description: row.get("short_description")?,
        description: row.get("description")?,
        image_path: row.get("image_path")?,
        extra_json: row.get("extra_json")?,
        sort_order: row.get("sort_order")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn board_from_row(row: &Row<'_>) -> rusqlite::Result<Board> {
    Ok(Board {
        id: row.get("id")?,
        title: row.get("title")?,
        created_at: row.get("created_at")?,
    })
}

fn card_from_row(row: &Row<'_>) -> rusqlite::Result<BoardCard> {
    Ok(BoardCard {
        id: row.get("id")?,
        board_id: row.get("board_id")?,
        card_type: row.get("card_type")?,
        title: row.get("title")?,
        content: row.get("content")?,
        x: row.get("x")?,
        y: row.get("y")?,
        width: row.get("width")?,
        height: row.get("height")?,
        color: row.get("color")?,
        linked_object_type: row.get("linked_object_type")?,
        linked_object_id: row.get("linked_object_id")?,
        extra_json: row.get("extra_json")?,
    })
}

fn connection_from_row(row: &Row<'_>) -> rusqlite::Result<BoardConnection> {
    Ok(BoardConnection {
        id: row.get("id")?,
        board_id: row.get("board_id")?,
        source_card_id: row.get("source_card_id")?,
        target_card_id: row.get("target_card_id")?,
        connection_type: row.get("connection_type")?,
        label: row.get("label")?,
        source_anchor: row.get("source_anchor")?,
        target_anchor: row.get("target_anchor")?,
    })
}

fn variable_from_row(row: &Row<'_>) -> rusqlite::Result<StoryVariable> {
    Ok(StoryVariable {
        id: row.get("id")?,
        board_id: row.get("board_id")?,
        name: row.get("name")?,
        value_type: row.get("value_type")?,
        initial_value: row.get("initial_value")?,
        description: row.get("description")?,
    })
}

fn is_valid_value_type(value: &str) -> bool {
    matches!(value, "boolean" | "number" | "text")
}

#[derive(Debug)]
pub struct ProjectDatabase {
    path: PathBuf,
    conn: Connection,
    /// Открытое «Пространство» (доска); `None` — первая доска проекта.
    active_board: std::cell::Cell<Option<i64>>,
    /// Ключ настроек открытой карты; пусто — исходная карта проекта.
    active_map: std::cell::RefCell<String>,
}

impl ProjectDatabase {
    pub fn set_active_board(&self, id: i64) {
        self.active_board.set(Some(id));
    }

    pub fn set_active_map(&self, suffix: &str) {
        *self.active_map.borrow_mut() = suffix.to_string();
    }

    pub fn map_suffix(&self) -> String {
        self.active_map.borrow().clone()
    }

    pub fn create_board(&self, title: &str) -> Result<i64> {
        self.conn.execute("INSERT INTO boards(title) VALUES(?1)", params![title])?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Открывает проект (создаёт, если файла нет) и при необходимости мигрирует схему.
    /// Повреждённый файл не изменяется: при ошибке соединение просто закрывается.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = absolute_path(path.as_ref())?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&path)?;
        let db = ProjectDatabase { path, conn, active_board: Default::default(), active_map: Default::default() };
        db.conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;")?;
        db.initialize()?;
        Ok(db)
    }

    /// Open an existing project without creation, migration, or schema writes.
    /// Used by the isolated publication integration harness.
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        let path = absolute_path(path.as_ref())?;
        let conn = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(ProjectDatabase { path, conn, active_board: Default::default(), active_map: Default::default() })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Прямой доступ к соединению (для диагностики и тестов).
    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    fn initialize(&self) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute_batch(SCHEMA)?;
        // Миграция проектов ранних прототипов: старые стрелки получают точки привязки.
        let columns = table_columns(&tx, "board_connections")?;
        if !columns.iter().any(|c| c == "source_anchor") {
            tx.execute_batch("ALTER TABLE board_connections ADD COLUMN source_anchor TEXT NOT NULL DEFAULT 'right'")?;
        }
        if !columns.iter().any(|c| c == "target_anchor") {
            tx.execute_batch("ALTER TABLE board_connections ADD COLUMN target_anchor TEXT NOT NULL DEFAULT 'left'")?;
        }
        tx.execute("INSERT OR REPLACE INTO project_meta(key, value) VALUES('schema_version', '2')", [])?;
        let categories: i64 = tx.query_row("SELECT COUNT(*) FROM world_categories", [], |r| r.get(0))?;
        if categories == 0 {
            for (index, name) in DEFAULT_CATEGORIES.iter().enumerate() {
                tx.execute(
                    "INSERT INTO world_categories(name, is_default, sort_order) VALUES(?1, 1, ?2)",
                    params![*name, index as i64],
                )?;
            }
        }
        let boards: i64 = tx.query_row("SELECT COUNT(*) FROM boards", [], |r| r.get(0))?;
        if boards == 0 {
            tx.execute("INSERT INTO boards(title) VALUES(?1)", params!["Основная доска"])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Закрывает проект, сообщая об ошибке закрытия.
    pub fn close(self) -> Result<()> {
        self.conn.close().map_err(|(_, e)| Error::Sqlite(e))
    }

    // ---- Страницы ----------------------------------------------------------------

    pub fn list_pages(&self) -> Result<Vec<Page>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM pages ORDER BY COALESCE(parent_id, 0), sort_order, title COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], page_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn get_page(&self, page_id: i64) -> Result<Option<Page>> {
        Ok(self
            .conn
            .query_row("SELECT * FROM pages WHERE id = ?1", params![page_id], page_from_row)
            .optional()?)
    }

    pub fn create_page(&self, title: &str, kind: PageKind, parent_id: Option<i64>) -> Result<i64> {
        let next: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM pages WHERE parent_id IS ?1",
            params![parent_id],
            |r| r.get(0),
        )?;
        let title = title.trim();
        let title = if title.is_empty() { "Без названия" } else { title };
        self.conn.execute(
            "INSERT INTO pages(parent_id, node_type, title, sort_order) VALUES(?1, ?2, ?3, ?4)",
            params![parent_id, kind.as_str(), title, next],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// New ordinary page with an optional individual paper format. The parent's
    /// identity and both writes are checked in the same transaction.
    pub fn create_page_with_format(&self, title: &str, kind: PageKind, parent_id: Option<i64>, format: Option<usize>) -> Result<i64> {
        let title = title.trim();
        if title.is_empty() || format.is_some_and(|f| f > 6) || (kind == PageKind::Folder && format.is_some()) {
            return Err(Error::validation("Укажите допустимое название и формат листа"));
        }
        let tx = self.conn.unchecked_transaction()?;
        if let Some(parent) = parent_id {
            let folder: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE id=?1 AND node_type='folder')", [parent], |r| r.get(0))?;
            if !folder { return Err(Error::validation("Выбранная папка больше недоступна")); }
        }
        let next: i64 = tx.query_row("SELECT COALESCE(MAX(sort_order), -1) + 1 FROM pages WHERE parent_id IS ?1", [parent_id], |r| r.get(0))?;
        let before = tx.total_changes();
        if tx.execute("INSERT INTO pages(parent_id,node_type,title,sort_order) VALUES(?1,?2,?3,?4)", params![parent_id,kind.as_str(),title,next])? != 1 {
            return Err(Error::validation("Создание страницы отклонено"));
        }
        let id = tx.last_insert_rowid();
        if let Some(format) = format {
            if tx.execute("INSERT INTO page_formats(page_id,format_index) VALUES(?1,?2)", params![id,format as i64])? != 1 {
                return Err(Error::validation("Формат листа не сохранён"));
            }
        }
        let actual: Option<Page> = tx.query_row("SELECT * FROM pages WHERE id=?1", [id], page_from_row).optional()?;
        let stored: Option<i64> = tx.query_row("SELECT format_index FROM page_formats WHERE page_id=?1", [id], |r| r.get(0)).optional()?;
        if !actual.is_some_and(|p| p.title == title && p.node_type == kind.as_str() && p.parent_id == parent_id && p.content.is_empty() && p.sort_order == next)
            || stored != format.map(|f| f as i64) || tx.total_changes().checked_sub(before) != Some(1 + u64::from(format.is_some())) {
            return Err(Error::validation("Создание страницы не подтверждено"));
        }
        tx.commit()?;
        Ok(id)
    }

    pub fn page_format_override(&self, page_id: i64) -> Result<Option<usize>> {
        let value: Option<i64> = self.conn.query_row("SELECT format_index FROM page_formats WHERE page_id=?1", [page_id], |r| r.get(0)).optional()?;
        Ok(value.filter(|v| (0..=6).contains(v)).map(|v| v as usize))
    }

    /// Inserts the copy and its content atomically. Folders are copied without children.
    pub fn duplicate_page(&self, source_id: i64, title: &str) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        let inserted = tx.execute(
            "INSERT INTO pages(parent_id, node_type, title, content, sort_order)
             SELECT source.parent_id, source.node_type, ?2,
                    CASE WHEN source.node_type = 'folder' THEN '' ELSE source.content END,
                    (SELECT COALESCE(MAX(sibling.sort_order), -1) + 1
                     FROM pages AS sibling WHERE sibling.parent_id IS source.parent_id)
             FROM pages AS source WHERE source.id = ?1",
            params![source_id, title],
        )?;
        if inserted == 0 {
            return Err(Error::validation("Страница для копирования больше не существует."));
        }
        let id = tx.last_insert_rowid();
        let original: Option<i64> = tx.query_row(
            "SELECT f.format_index FROM page_formats f JOIN pages p ON p.id=f.page_id WHERE f.page_id=?1 AND p.node_type='page' AND substr(p.content,1,3)<>'ww:'",
            [source_id], |r| r.get(0)).optional()?;
        if let Some(format) = original {
            if tx.execute("INSERT INTO page_formats(page_id,format_index) VALUES(?1,?2)", params![id, format])? != 1
                || tx.query_row("SELECT format_index FROM page_formats WHERE page_id=?1", [id], |r| r.get::<_,i64>(0)).optional()? != original {
                return Err(Error::validation("Формат копии страницы не сохранён"));
            }
        }
        let original_ink:Option<String>=tx.query_row(
            "SELECT i.layer FROM manuscript_ink i JOIN pages p ON p.id=i.page_id WHERE i.page_id=?1 AND p.node_type='page' AND substr(p.content,1,3)<>'ww:'",
            [source_id],|r|r.get(0)).optional()?;
        if let Some(layer)=original_ink.as_ref(){
            let before=tx.total_changes();
            if tx.execute("INSERT INTO manuscript_ink(page_id,layer) VALUES(?1,?2)",params![id,layer])?!=1
                || tx.query_row("SELECT layer FROM manuscript_ink WHERE page_id=?1",[id],|r|r.get::<_,String>(0)).optional()?.as_ref()!=Some(layer)
                || tx.total_changes().checked_sub(before)!=Some(1) {
                return Err(Error::validation("Рукописные пометки копии страницы не сохранены"));
            }
        }
        tx.commit()?;
        Ok(id)
    }

    pub fn update_page(&self, page_id: i64, patch: &PagePatch) -> Result<()> {
        let mut set = SetClause::default();
        set.text("title", &patch.title);
        set.text("content", &patch.content);
        if let Some(parent) = patch.parent_id {
            set.push("parent_id", opt_int(parent));
        }
        if let Some(order) = patch.sort_order {
            set.push("sort_order", Value::Integer(order));
        }
        if let Some(kind) = patch.node_type {
            set.push("node_type", Value::Text(kind.as_str().to_string()));
        }
        if set.sets.is_empty() {
            return Ok(());
        }
        if set.run_affected(&self.conn, "pages", page_id, true)? == 0 {
            return Err(Error::validation("Страница не обновлена: запись отсутствует или изменение отклонено"));
        }
        Ok(())
    }

    /// Persist the manuscript buffer only after the exact text row is verified.
    /// A successful UPDATE count alone does not prove a trigger retained the
    /// submitted bytes. Reject retargeted files and roll back all side effects.
    /// General page metadata updates keep their existing API and semantics.
    pub fn save_text_page_verified(&self, page_id: i64, content: &str) -> Result<()> {
        match self.write_text_page_checked(page_id, None, content)? {
            TextPageSource::Current => Ok(()),
            TextPageSource::Missing => Err(Error::validation("Исходная страница отсутствует")),
            TextPageSource::Repurposed => Err(Error::validation("Исходная страница больше не является текстовой. Текст остался в редакторе.")),
            TextPageSource::Changed => Err(Error::validation("Исходная страница изменилась")),
        }
    }

    /// Compare the exact bytes loaded by the editor and commit only if its source
    /// still matches. Neither timestamps nor a canonicalized HTML reconstruction
    /// can distinguish independent same-second edits to the same textual row.
    pub fn save_text_page_if_unchanged(&self, page_id: i64, expected: &str, content: &str) -> Result<TextPageSource> {
        self.write_text_page_checked(page_id, Some(expected), content)
    }

    /// Non-writing source check for clean saves and same-page reselects.
    pub fn text_page_source(&self, page_id: i64, expected: &str) -> Result<TextPageSource> {
        Self::text_page_source_on(&self.conn, page_id, expected)
    }

    fn text_page_source_on(conn: &Connection, page_id: i64, expected: &str) -> Result<TextPageSource> {
        let actual: Option<(bool,bool)> = conn.query_row(
            "SELECT node_type='page' AND typeof(content)='text' AND substr(content,1,3)<>'ww:', CAST(content AS BLOB)=CAST(?2 AS BLOB) FROM pages WHERE id=?1",
            params![page_id,expected], |r| Ok((r.get(0)?,r.get(1)?)),
        ).optional()?;
        Ok(match actual {
            None => TextPageSource::Missing,
            Some((false,_)) => TextPageSource::Repurposed,
            Some((true,false)) => TextPageSource::Changed,
            Some((true,true)) => TextPageSource::Current,
        })
    }

    fn write_text_page_checked(&self, page_id: i64, expected: Option<&str>, content: &str) -> Result<TextPageSource> {
        let tx = self.conn.unchecked_transaction()?;
        let target: Option<(String, Option<i64>, String, i64, String, bool, bool)> = tx.query_row(
            "SELECT node_type,parent_id,title,sort_order,created_at,typeof(content)='text' AND substr(content,1,3)<>'ww:', ?2 IS NULL OR CAST(content AS BLOB)=CAST(?2 AS BLOB) FROM pages WHERE id=?1",
            params![page_id,expected], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?)),
        ).optional()?;
        let Some((kind,parent,title,order,created,is_text,matches)) = target else { return Ok(TextPageSource::Missing); };
        if kind != "page" || !is_text { return Ok(TextPageSource::Repurposed); }
        if !matches { return Ok(TextPageSource::Changed); }
        let target = (kind,parent,title,order,created,true);
        // Match the existing PagePatch timestamp semantics; the schema defines
        // no production triggers which need additional writes on manuscript saves.
        let before = tx.total_changes();
        let affected = tx.execute("UPDATE pages SET content=?2, updated_at=CURRENT_TIMESTAMP WHERE id=?1",
            params![page_id,content])?;
        let actual: Option<(String, Option<i64>, String, i64, String, bool)> = tx.query_row(
            "SELECT node_type,parent_id,title,sort_order,created_at,typeof(content)='text' AND substr(content,1,3)<>'ww:' AND CAST(content AS BLOB)=CAST(?2 AS BLOB) FROM pages WHERE id=?1",
            params![page_id,content], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?)),
        ).optional()?;
        if affected != 1 || actual.as_ref() != Some(&target) || tx.total_changes().checked_sub(before) != Some(1) {
            return Err(Error::validation("Текст страницы не сохранён: запись изменена или отклонена. Текст остался в редакторе."));
        }
        tx.commit()?;
        Ok(TextPageSource::Current)
    }

    pub fn page_exists(&self, page_id: i64) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1)", [page_id], |r| r.get(0))?)
    }

    /// Explicit recovery of the editor buffer after its original row disappeared.
    /// The missing-row check and exact-content insert share one transaction.
    pub fn recover_deleted_page(&self, missing_id: i64, title: &str, content: &str) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1)", [missing_id], |r| r.get(0))?;
        if exists { return Err(Error::validation("Исходная страница существует. Сохраните её обычным способом.")); }
        let title = title.trim();
        let title = if title.is_empty() { "Восстановленная страница" } else { title };
        let id = Self::insert_recovered_text(&tx, missing_id, title, content)?;
        tx.commit()?;
        Ok(id)
    }

    /// Explicit local draft copy after a text-source conflict; same root-level
    /// recovery policy as a deleted page. Never update the original source row.
    pub fn recover_conflicted_page(&self, source_id: i64, expected: &str, content: &str) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        if Self::text_page_source_on(&tx,source_id,expected)? == TextPageSource::Current {
            return Err(Error::validation("Исходная версия восстановлена. Сохраните черновик обычным способом."));
        }
        let id = Self::insert_recovered_text(&tx,source_id,"Копия черновика",content)?;
        tx.commit()?;
        Ok(id)
    }

    fn insert_recovered_text(conn: &Connection, source_id: i64, title: &str, content: &str) -> Result<i64> {
        let next: i64 = conn.query_row("SELECT COALESCE(MAX(sort_order), -1) + 1 FROM pages WHERE parent_id IS NULL", [], |r| r.get(0))?;
        let before=conn.total_changes();
        let affected = conn.execute("INSERT INTO pages(parent_id, node_type, title, content, sort_order) VALUES(NULL, 'page', ?1, ?2, ?3)",
            params![title, content, next])?;
        if affected != 1 { return Err(Error::validation("Не удалось создать восстановленную страницу")); }
        let id = conn.last_insert_rowid();
        let actual: Option<Page> = conn.query_row("SELECT * FROM pages WHERE id = ?1", [id], page_from_row).optional()?;
        if id == source_id || conn.total_changes().checked_sub(before) != Some(1) || !actual.is_some_and(|p| p.content == content && p.node_type == "page" && p.title == title
            && p.parent_id.is_none() && p.sort_order == next) {
            return Err(Error::validation("Не удалось проверить содержимое восстановленной страницы"));
        }
        Ok(id)
    }

    /// User-requested tree deletion. Never delete the last ordinary text page,
    /// and never mistake an externally missing active row for a local deletion.
    /// Return the exact replacement only if this deletion removes the active page.
    pub fn delete_page_preserving_editor(&self, page_id: i64, active_id: i64) -> Result<Option<Page>> {
        self.delete_page_preserving_editor_impl(page_id, active_id, None)
    }

    /// Read only metadata, not manuscript bodies, when proposing a deletion.
    pub fn page_delete_scope(&self, page_id: i64) -> Result<Vec<PageDeleteEntry>> {
        page_delete_scope(&self.conn, page_id)
    }

    /// Check the exact confirmed subtree inside the same transaction as the
    /// cascade, so a concurrent rename/move/new child cannot widen consent.
    pub fn delete_page_confirmed(&self, page_id: i64, active_id: i64, expected: &[PageDeleteEntry]) -> Result<Option<Page>> {
        self.delete_page_preserving_editor_impl(page_id, active_id, Some(expected))
    }

    fn delete_page_preserving_editor_impl(&self, page_id: i64, active_id: i64, expected: Option<&[PageDeleteEntry]>) -> Result<Option<Page>> {
        let tx = self.conn.unchecked_transaction()?;
        if let Some(expected) = expected {
            if expected.is_empty() || page_delete_scope(&tx, page_id)? != expected {
                return Err(Error::validation("Элемент или его содержимое изменились. Подтвердите удаление заново."));
            }
        }
        let active_exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1)", [active_id], |r| r.get(0))?;
        if !active_exists {
            return Err(Error::validation("Текущая страница отсутствует"));
        }
        // Capture the exact user-requested subtree before removing anything.
        // Leave manuscript bodies in SQLite; only space markers are needed.
        let removed = {
            let mut stmt = tx.prepare(
                "WITH RECURSIVE removed(id) AS (
                    SELECT id FROM pages WHERE id = ?1
                    UNION SELECT p.id FROM pages p JOIN removed r ON p.parent_id = r.id
                 )
                 SELECT p.id, CASE WHEN substr(p.content, 1, 9) = 'ww:space:' THEN p.content END
                 FROM pages p JOIN removed r ON p.id = r.id ORDER BY p.id")?;
            let rows = stmt.query_map([page_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        };
        if removed.is_empty() {
            return Err(Error::validation("Элемент не найден или удаление отклонено"));
        }
        let (active_removed, replacement): (bool, Option<i64>) = tx.query_row(
            "WITH RECURSIVE removed(id) AS (
                SELECT id FROM pages WHERE id = ?1
                UNION SELECT p.id FROM pages p JOIN removed r ON p.parent_id = r.id
             )
             SELECT EXISTS(SELECT 1 FROM removed WHERE id = ?2),
                (SELECT id FROM pages WHERE node_type = 'page' AND substr(content, 1, 3) <> 'ww:'
                 AND id NOT IN (SELECT id FROM removed)
                 ORDER BY COALESCE(parent_id, 0), sort_order, title COLLATE NOCASE LIMIT 1)",
            params![page_id, active_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let Some(replacement_id) = replacement else {
            return Err(Error::validation("Нельзя удалить последнюю текстовую страницу проекта"));
        };
        let (format_count, ink_count): (u64, u64) = tx.query_row(
            "WITH RECURSIVE removed(id) AS (
                SELECT id FROM pages WHERE id=?1 UNION SELECT p.id FROM pages p JOIN removed r ON p.parent_id=r.id
             ) SELECT (SELECT COUNT(*) FROM page_formats WHERE page_id IN (SELECT id FROM removed)),
                      (SELECT COUNT(*) FROM manuscript_ink WHERE page_id IN (SELECT id FROM removed))",
            [page_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let before = tx.total_changes();
        // Delete both dependent layers explicitly so imported databases with
        // foreign key enforcement disabled are cleaned up as well. Validate
        // each count, then the total including triggers and page cascades.
        for (table, count) in [("page_formats", format_count), ("manuscript_ink", ink_count)] {
            let sql = format!("WITH RECURSIVE removed(id) AS (SELECT id FROM pages WHERE id=?1 UNION SELECT p.id FROM pages p JOIN removed r ON p.parent_id=r.id) DELETE FROM {table} WHERE page_id IN (SELECT id FROM removed)");
            if tx.execute(&sql, [page_id])? as u64 != count {
                return Err(Error::validation("Не удалось удалить дополнительные данные страницы"));
            }
        }
        // Explicitly address the whole subtree, including imported databases
        // without working cascades. The CTE and deltas are checked together.
        let affected = tx.execute(
            "WITH RECURSIVE removed(id) AS (
                SELECT id FROM pages WHERE id = ?1
                UNION SELECT p.id FROM pages p JOIN removed r ON p.parent_id = r.id
             ) DELETE FROM pages WHERE id IN (SELECT id FROM removed)",
            [page_id])?;
        if affected == 0 || tx.total_changes().checked_sub(before) != Some(removed.len() as u64 + format_count + ink_count) {
            return Err(Error::validation("Элемент не найден или удаление отклонено"));
        }
        {
            let mut check = tx.prepare("SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1 UNION ALL SELECT 1 FROM page_formats WHERE page_id=?1 UNION ALL SELECT 1 FROM manuscript_ink WHERE page_id=?1)")?;
            for (id, _) in &removed {
                if check.query_row([id], |r| r.get::<_, bool>(0))? {
                    return Err(Error::validation("Не удалось проверить удаление вложенных страниц"));
                }
            }
        }
        let (target_exists, active_exists): (bool, bool) = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1), EXISTS(SELECT 1 FROM pages WHERE id = ?2)",
            params![page_id, active_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        if target_exists || active_exists == active_removed {
            return Err(Error::validation("Не удалось проверить удаление страницы"));
        }
        let replacement = if active_removed {
            Some(tx.query_row("SELECT * FROM pages WHERE id = ?1 AND node_type = 'page' AND substr(content, 1, 3) <> 'ww:'",
                [replacement_id], page_from_row).optional()?
                .ok_or_else(|| Error::validation("Не удалось проверить оставшуюся текстовую страницу"))?)
        } else {
            // Deleting another file must not load a potentially huge chapter body.
            let remains: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1 AND node_type = 'page' AND substr(content, 1, 3) <> 'ww:')",
                [replacement_id], |r| r.get(0))?;
            if !remains { return Err(Error::validation("Не удалось проверить оставшуюся текстовую страницу")); }
            None
        };
        // Only boards explicitly registered when newly created are eligible.
        // Legacy/default/ambiguous/shared boards are never collected globally.
        let mut candidates: Vec<_> = removed.iter().filter_map(|(_, marker)|
            marker.as_deref().and_then(space_file_board)).collect();
        candidates.sort_unstable();
        candidates.dedup();
        let mut deleted_boards = Vec::new();
        if !candidates.is_empty() {
            let surviving = {
                let mut stmt = tx.prepare("SELECT content FROM pages WHERE substr(content, 1, 9) = 'ww:space:'")?;
                let rows = stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                rows
            };
            // A malformed alias cannot safely be assigned to any board.
            // Retain every uncertain candidate rather than guess ownership.
            if surviving.iter().all(|raw| space_file_board(raw).is_some()) {
                let referenced: HashSet<_> = surviving.iter().filter_map(|raw| space_file_board(raw)).collect();
                for board_id in candidates {
                    if !referenced.contains(&board_id) && Self::delete_owned_space_board(&tx, board_id)? {
                        deleted_boards.push(board_id);
                    }
                }
            }
        }
        tx.commit()?;
        if self.active_board.get().is_some_and(|id| deleted_boards.contains(&id)) {
            self.active_board.set(None);
        }
        Ok(replacement)
    }

    /// The caller holds the tree-deletion transaction and has checked surviving
    /// page aliases. Never guess which pre-existing board belongs to a page.
    fn delete_owned_space_board(tx: &Connection, board_id: i64) -> Result<bool> {
        let default: Option<i64> = tx.query_row("SELECT MIN(id) FROM boards", [], |r| r.get(0))?;
        if default == Some(board_id) { return Ok(false); }
        let key = owned_space_board_key(board_id);
        let raw: Option<String> = tx.query_row("SELECT value FROM project_meta WHERE key = ?1", [&key], |r| r.get(0)).optional()?;
        let Some(raw) = raw else { return Ok(false); };
        let Some(board) = tx.query_row("SELECT * FROM boards WHERE id = ?1", [board_id], board_from_row).optional()? else {
            return Ok(false);
        };
        let Ok(owner) = serde_json::from_str::<serde_json::Value>(&raw) else { return Ok(false); };
        let Some(origin) = owner.get("page_id").and_then(|v| v.as_i64()).filter(|id| *id > 0) else {
            return Ok(false);
        };
        if owner != owned_space_board_record(&board, origin) { return Ok(false); }
        // If the original owner still exists, but no longer points here, an
        // externally repurposed row makes this alias's ownership uncertain.
        // A genuine last alias after the original page was deleted is fine.
        let origin_remains: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1)",
            [origin], |r| r.get(0))?;
        if origin_remains { return Ok(false); }
        // The current UI disallows cross-board edges, but old/imported records
        // and direct storage clients may have them. Never cascade into another
        // board or remove a graph that has an uncertain externally linked row.
        let cross_board: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM board_connections e
                LEFT JOIN board_cards s ON s.id = e.source_card_id
                LEFT JOIN board_cards t ON t.id = e.target_card_id
                WHERE (e.board_id = ?1 AND (s.board_id IS NOT ?1 OR t.board_id IS NOT ?1))
                   OR (e.board_id <> ?1 AND (s.board_id = ?1 OR t.board_id = ?1)))
             OR EXISTS(SELECT 1 FROM board_cards c WHERE c.board_id <> ?1
                   AND c.linked_object_type NOT IN ('', 'world')
                   AND (c.linked_object_id = ?1 OR c.linked_object_id IN
                       (SELECT id FROM board_cards WHERE board_id = ?1)))",
            [board_id], |r| r.get(0))?;
        if cross_board { return Ok(false); }

        let before = tx.total_changes();
        let mut expected = 0u64;
        // Explicitly delete owned graph rows for old schemas with FK cascades
        // disabled or missing. All external/world assets are left untouched.
        for table in ["board_connections", "story_variables", "board_cards"] {
            let count: u64 = tx.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE board_id = ?1"),
                [board_id], |r| r.get(0))?;
            if tx.execute(&format!("DELETE FROM {table} WHERE board_id = ?1"), [board_id])? as u64 != count {
                return Err(Error::validation("Удаление данных пространства отклонено"));
            }
            expected += count;
        }
        if tx.execute("DELETE FROM boards WHERE id = ?1", [board_id])? != 1
            || tx.execute("DELETE FROM project_meta WHERE key = ?1 AND value = ?2", params![key, raw])? != 1
        {
            return Err(Error::validation("Удаление пространства отклонено"));
        }
        expected += 2;
        let remains: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM boards WHERE id = ?1)
                OR EXISTS(SELECT 1 FROM board_connections WHERE board_id = ?1)
                OR EXISTS(SELECT 1 FROM board_cards WHERE board_id = ?1)
                OR EXISTS(SELECT 1 FROM story_variables WHERE board_id = ?1)
                OR EXISTS(SELECT 1 FROM project_meta WHERE key = ?2)",
            params![board_id, key], |r| r.get(0))?;
        if remains || tx.total_changes().checked_sub(before) != Some(expected) {
            return Err(Error::validation("Не удалось проверить удаление пространства"));
        }
        Ok(true)
    }

    fn sibling_ids(&self, parent: Option<i64>) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT id FROM pages WHERE parent_id IS ?1 ORDER BY sort_order, title COLLATE NOCASE, id",
        )?;
        let ids = stmt
            .query_map(params![parent], |r| r.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(ids)
    }

    /// Переносит страницу или папку в папку либо меняет порядок среди соседей.
    /// `index` — итоговая позиция в списке соседей (`None` — в конец). Циклы папок запрещены.
    pub fn move_page(&self, page_id: i64, parent_id: Option<i64>, index: Option<usize>) -> Result<()> {
        let source = self
            .get_page(page_id)?
            .ok_or_else(|| Error::validation("Элемент для перемещения не найден."))?;

        if let Some(destination) = parent_id {
            match self.get_page(destination)? {
                Some(folder) if folder.node_type == "folder" => {}
                _ => return Err(Error::validation("Перемещать элементы можно только внутрь существующей папки.")),
            }
            let mut seen: HashSet<i64> = HashSet::new();
            let mut ancestor = Some(destination);
            while let Some(ancestor_id) = ancestor {
                if ancestor_id == page_id {
                    return Err(Error::validation("Нельзя переместить папку внутрь самой себя или её потомка."));
                }
                if !seen.insert(ancestor_id) {
                    break; // защита от цикла в повреждённых данных
                }
                ancestor = self.get_page(ancestor_id)?.and_then(|a| a.parent_id);
            }
        }

        let old_parent_id = source.parent_id;
        let old_siblings = self.sibling_ids(old_parent_id)?;
        let mut new_siblings = if old_parent_id == parent_id {
            old_siblings.clone()
        } else {
            self.sibling_ids(parent_id)?
        };
        new_siblings.retain(|id| *id != page_id);
        let destination_index = index.map_or(new_siblings.len(), |i| i.min(new_siblings.len()));
        new_siblings.insert(destination_index, page_id);

        let tx = self.conn.unchecked_transaction()?;
        if old_parent_id != parent_id {
            tx.execute(
                "UPDATE pages SET parent_id = ?1, updated_at = CURRENT_TIMESTAMP WHERE id = ?2",
                params![parent_id, page_id],
            )?;
            for (order, sibling_id) in old_siblings.iter().enumerate() {
                if *sibling_id != page_id {
                    tx.execute(
                        "UPDATE pages SET sort_order = ?1 WHERE id = ?2",
                        params![order as i64, sibling_id],
                    )?;
                }
            }
        }
        for (order, sibling_id) in new_siblings.iter().enumerate() {
            tx.execute(
                "UPDATE pages SET sort_order = ?1, updated_at = CURRENT_TIMESTAMP WHERE id = ?2",
                params![order as i64, sibling_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_page(&self, page_id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM pages WHERE id = ?1", params![page_id])?;
        Ok(())
    }

    pub fn page_has_children(&self, page_id: i64) -> Result<bool> {
        let found: Option<i64> = self
            .conn
            .query_row("SELECT 1 FROM pages WHERE parent_id = ?1 LIMIT 1", params![page_id], |r| r.get(0))
            .optional()?;
        Ok(found.is_some())
    }

    // ---- Категории мира ----------------------------------------------------------

    pub fn list_categories(&self) -> Result<Vec<Category>> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM world_categories ORDER BY sort_order, name COLLATE NOCASE")?;
        let rows = stmt.query_map([], category_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn create_category(&self, name: &str) -> Result<i64> {
        let clean = name.trim();
        if clean.is_empty() {
            return Err(Error::validation("Название категории не может быть пустым"));
        }
        let next: i64 = self
            .conn
            .query_row("SELECT COALESCE(MAX(sort_order), -1) + 1 FROM world_categories", [], |r| r.get(0))?;
        self.conn.execute(
            "INSERT INTO world_categories(name, is_default, sort_order) VALUES(?1, 0, ?2)",
            params![clean, next],
        ).map_err(category_write_error)?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Переименовывает только пользовательские (не встроенные) категории.
    pub fn rename_category(&self, category_id: i64, name: &str) -> Result<()> {
        let clean = name.trim();
        if clean.is_empty() {
            return Err(Error::validation("Название категории не может быть пустым"));
        }
        self.conn.execute(
            "UPDATE world_categories SET name = ?1 WHERE id = ?2 AND is_default = 0",
            params![clean, category_id],
        ).map_err(category_write_error)?;
        Ok(())
    }

    /// Возвращает `false`, если категории нет или она встроенная.
    pub fn delete_category(&self, category_id: i64) -> Result<bool> {
        let is_default: Option<i64> = self
            .conn
            .query_row("SELECT is_default FROM world_categories WHERE id = ?1", params![category_id], |r| r.get(0))
            .optional()?;
        match is_default {
            None | Some(1) => Ok(false),
            Some(v) if v != 0 => Ok(false),
            Some(_) => {
                self.conn.execute("DELETE FROM world_categories WHERE id = ?1", params![category_id])?;
                Ok(true)
            }
        }
    }

    /// Read only the identity and membership of the proposed World deletion.
    pub fn world_delete_scope(&self, id: i64, category: bool) -> Result<Option<WorldDeleteScope>> {
        world_delete_scope(&self.conn,id,category)
    }

    /// The confirmed World scope is compared inside the deletion transaction.
    /// No trigger can silently delete or edit additional records.
    pub fn delete_world_confirmed(&self, expected: &WorldDeleteScope) -> Result<()> {
        let (id,category)=match expected {
            WorldDeleteScope::Category{id,is_default,..} => {
                if *is_default { return Err(Error::validation("Встроенные категории нельзя удалять")); }
                (*id,true)
            }
            WorldDeleteScope::Object{entry,..} => (entry.id,false),
        };
        let tx=self.conn.unchecked_transaction()?;
        if world_delete_scope(&tx,id,category)?.as_ref()!=Some(expected) {
            return Err(Error::validation("Объект, категория или её состав изменились. Подтвердите удаление заново."));
        }
        let before=tx.total_changes();
        let wanted=if let WorldDeleteScope::Category{objects,..}=expected {
            // Explicitly remove the exact confirmed member set even when a
            // legacy/imported connection has disabled foreign keys.
            if tx.execute("DELETE FROM world_objects WHERE category_id=?1",[id])?!=objects.len()
                || tx.execute("DELETE FROM world_categories WHERE id=?1 AND is_default=0",[id])?!=1
            { return Err(Error::validation("Удаление категории отклонено")); }
            let remains:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM world_categories WHERE id=?1 UNION ALL SELECT 1 FROM world_objects WHERE category_id=?1)",[id],|r|r.get(0))?;
            if remains { return Err(Error::validation("Не удалось проверить удаление категории")); }
            for object in objects {
                let remains:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM world_objects WHERE id=?1)",[object.id],|r|r.get(0))?;
                if remains { return Err(Error::validation("Не удалось проверить удаление объекта категории")); }
            }
            objects.len() as u64+1
        } else {
            if tx.execute("DELETE FROM world_objects WHERE id=?1",[id])?!=1 {
                return Err(Error::validation("Удаление объекта отклонено"));
            }
            let remains:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM world_objects WHERE id=?1)",[id],|r|r.get(0))?;
            if remains { return Err(Error::validation("Не удалось проверить удаление объекта")); }
            1
        };
        if tx.total_changes().checked_sub(before)!=Some(wanted) {
            return Err(Error::validation("Удаление изменило непредусмотренные записи"));
        }
        tx.commit()?;
        Ok(())
    }

    // ---- Объекты мира ------------------------------------------------------------

    pub fn list_world_objects(&self, category_id: i64) -> Result<Vec<WorldObject>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM world_objects WHERE category_id = ?1 ORDER BY sort_order, name COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![category_id], world_object_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn get_world_object(&self, object_id: i64) -> Result<Option<WorldObject>> {
        Ok(self
            .conn
            .query_row("SELECT * FROM world_objects WHERE id = ?1", params![object_id], world_object_from_row)
            .optional()?)
    }

    pub fn create_world_object(&self, category_id: i64, name: &str) -> Result<i64> {
        let next: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM world_objects WHERE category_id = ?1",
            params![category_id],
            |r| r.get(0),
        )?;
        let name = name.trim();
        let name = if name.is_empty() { "Без названия" } else { name };
        self.conn.execute(
            "INSERT INTO world_objects(category_id, name, sort_order) VALUES(?1, ?2, ?3)",
            params![category_id, name, next],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_world_object(&self, object_id: i64, patch: &WorldObjectPatch) -> Result<()> {
        let mut set = SetClause::default();
        set.text("name", &patch.name);
        set.text("short_description", &patch.short_description);
        set.text("description", &patch.description);
        set.text("image_path", &patch.image_path);
        set.text("extra_json", &patch.extra_json);
        set.run(&self.conn, "world_objects", object_id, true)
    }

    /// Commit only the deliberately edited name. A stale rename prompt must
    /// never overwrite a newer name or report success for a deleted object.
    /// The remaining world-object fields, including raw JSON, stay untouched.
    pub fn rename_world_object_verified(&self, object_id: i64, expected_name: &str, proposed_name: &str) -> Result<(WorldObject, bool)> {
        let tx = self.conn.unchecked_transaction()?;
        let original = tx.query_row("SELECT * FROM world_objects WHERE id = ?1", [object_id], world_object_from_row)
            .optional()?.ok_or_else(|| Error::validation("Объект больше не существует"))?;
        if original.name != expected_name {
            return Err(Error::validation("Название объекта уже изменилось. Откройте переименование заново."));
        }
        // The untouched imported spelling is not rewritten just by pressing Save.
        if proposed_name == expected_name {
            tx.commit()?;
            return Ok((original, false));
        }
        let name = proposed_name.trim();
        if name.is_empty() {
            return Err(Error::validation("Введите название объекта"));
        }
        if name == original.name {
            tx.commit()?;
            return Ok((original, false));
        }
        let before = tx.total_changes();
        if tx.execute("UPDATE world_objects SET name = ?2, updated_at = CURRENT_TIMESTAMP WHERE id = ?1",
            params![object_id, name])? != 1
        {
            return Err(Error::validation("Переименование объекта отклонено"));
        }
        let updated = tx.query_row("SELECT * FROM world_objects WHERE id = ?1", [object_id], world_object_from_row)
            .optional()?.ok_or_else(|| Error::validation("Объект исчез во время переименования"))?;
        let mut expected = original;
        expected.name = name.to_string();
        expected.updated_at = updated.updated_at.clone();
        if updated != expected || tx.total_changes().checked_sub(before) != Some(1) {
            return Err(Error::validation("Не удалось проверить сохранение названия объекта"));
        }
        tx.commit()?;
        Ok((updated, true))
    }

    pub fn delete_world_object(&self, object_id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM world_objects WHERE id = ?1", params![object_id])?;
        Ok(())
    }

    // ---- Файлы -------------------------------------------------------------------

    /// Копирует изображение рядом с проектом и возвращает путь относительно проекта.
    /// Имя строится из SHA-1 содержимого (считается кусками, без чтения файла целиком в память).
    pub fn add_asset(&self, source_path: impl AsRef<Path>) -> Result<String> {
        let source = absolute_path(source_path.as_ref())?;
        if !source.is_file() {
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                source.display().to_string(),
            )));
        }
        let project_stem = self
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let asset_dir_name = format!("{project_stem}_assets");
        let parent = self.path.parent().unwrap_or_else(|| Path::new("."));
        let asset_dir = parent.join(&asset_dir_name);
        fs::create_dir_all(&asset_dir)?;

        let mut hasher = Sha1::new();
        let mut file = fs::File::open(&source)?;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        let digest: String = hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        let short = &digest[..10];

        let stem = source
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let extension = source
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
            .unwrap_or_default();
        let file_name = format!("{stem}_{short}{extension}");
        let destination = asset_dir.join(&file_name);
        if !destination.exists() {
            fs::copy(&source, &destination)?;
        }
        Ok(Path::new(&asset_dir_name).join(&file_name).to_string_lossy().into_owned())
    }

    pub fn resolve_asset_path(&self, stored_path: &str) -> PathBuf {
        let path = Path::new(stored_path);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.path.parent().unwrap_or_else(|| Path::new(".")).join(path)
        }
    }

    /// Optional vector layer, never part of manuscript HTML.
    pub fn get_page_ink_raw(&self, page_id: i64) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT layer FROM manuscript_ink WHERE page_id=?1", [page_id], |r| r.get(0)).optional()?)
    }

    /// Compare exact raw bytes and verify only the intended layer changes.
    /// A concurrent editor, repurposed/deleted page or rewriting trigger cannot
    /// overwrite someone else's notes or claim a false successful save.
    pub fn save_page_ink_verified(&self, page_id: i64, expected: Option<&str>, layer: &str) -> Result<()> {
        let tx=self.conn.unchecked_transaction()?;
        let source:Option<Page>=tx.query_row("SELECT * FROM pages WHERE id=?1",[page_id],page_from_row).optional()?;
        let Some(source)=source else {return Err(Error::validation("Исходная страница отсутствует"));};
        if source.node_type!="page" || source.content.starts_with("ww:") {
            return Err(Error::validation("Исходный файл больше не является текстовой страницей"));
        }
        let old:Option<String>=tx.query_row("SELECT layer FROM manuscript_ink WHERE page_id=?1",[page_id],|r|r.get(0)).optional()?;
        if old.as_deref()!=expected {return Err(Error::validation("Пометки уже изменены в другой копии редактора"));}
        let before=tx.total_changes();
        let affected=tx.execute("INSERT INTO manuscript_ink(page_id,layer) VALUES(?1,?2) ON CONFLICT(page_id) DO UPDATE SET layer=excluded.layer",params![page_id,layer])?;
        let actual:Option<String>=tx.query_row("SELECT layer FROM manuscript_ink WHERE page_id=?1",[page_id],|r|r.get(0)).optional()?;
        let now:Option<Page>=tx.query_row("SELECT * FROM pages WHERE id=?1",[page_id],page_from_row).optional()?;
        if affected!=1 || actual.as_deref()!=Some(layer) || now.as_ref()!=Some(&source) || tx.total_changes().checked_sub(before)!=Some(1) {
            return Err(Error::validation("Не удалось проверить сохранение пометок. Черновик остался в редакторе."));
        }
        tx.commit()?;Ok(())
    }

    // ---- Настройки проекта (JSON в project_meta) ----------------------------------

    pub fn get_project_setting(&self, key: &str) -> Result<Option<serde_json::Value>> {
        let raw: Option<String> = self
            .conn
            .query_row("SELECT value FROM project_meta WHERE key = ?1", params![key], |r| r.get(0))
            .optional()?;
        Ok(raw.map(|raw| match serde_json::from_str::<serde_json::Value>(&raw) {
            Ok(value) => value,
            Err(_) => serde_json::Value::String(raw),
        }))
    }

    /// Commit the map workspace and optional exact file binding atomically.
    /// The merge hook sees the previous raw JSON in the same transaction, so the
    /// Beta.8 editor can preserve unknown legacy fields without an external read
    /// race. Other project settings keep their existing API and semantics.
    pub fn write_map_workspace_verified(
        &self, file_id: Option<i64>, value: serde_json::Value,
        merge: impl FnOnce(serde_json::Value, Option<&serde_json::Value>) -> Result<serde_json::Value>,
    ) -> Result<()> {
        self.write_bound_map_workspace(file_id, false, value, merge)
    }

    /// The pre-file atlas is a real legacy workspace, not a blank lazy map.
    /// Refuse to overwrite a newly created map file or resurrect a removed atlas.
    pub fn write_legacy_map_workspace_verified(
        &self, value: serde_json::Value,
        merge: impl FnOnce(serde_json::Value, Option<&serde_json::Value>) -> Result<serde_json::Value>,
    ) -> Result<()> {
        self.write_bound_map_workspace(None, true, value, merge)
    }

    fn write_bound_map_workspace(
        &self, file_id: Option<i64>, legacy: bool, value: serde_json::Value,
        merge: impl FnOnce(serde_json::Value, Option<&serde_json::Value>) -> Result<serde_json::Value>,
    ) -> Result<()> {
        self.write_bound_map_workspace_encoded(file_id, legacy, |previous| {
            Ok(serde_json::to_string(&merge(value, previous)?)?)
        })
    }

    /// Internal encoder boundary: both map representations use the same verified
    /// transaction, previous-value parser, file identity, and exact SQL check.
    pub(crate) fn write_bound_map_workspace_encoded(
        &self, file_id: Option<i64>, legacy: bool,
        encode: impl FnOnce(Option<&serde_json::Value>) -> Result<String>,
    ) -> Result<()> {
        let suffix = self.map_suffix();
        let key = format!("{}{}", crate::map_model::SETTING_KEY, suffix);
        let tx = self.conn.unchecked_transaction()?;
        if legacy {
            let competing_file: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pages WHERE node_type = 'page' AND substr(content, 1, 7) = 'ww:map:')",
                [], |r| r.get(0))?;
            let flag: Option<String> = tx.query_row("SELECT value FROM project_meta WHERE key = 'ww_first_map'", [], |r| r.get(0)).optional()?;
            let legacy_retired = match flag.as_deref() {
                None => false,
                Some(raw) => serde_json::from_str::<bool>(raw).map_err(|_| Error::validation("Неизвестный формат признака первой карты"))?,
            };
            if !suffix.is_empty() || competing_file || legacy_retired {
                return Err(Error::validation("Атлас изменился. Откройте карту снова."));
            }
        }
        if let Some(id) = file_id {
            let marker = format!("ww:map:{suffix}");
            let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1 AND node_type = 'page' AND content = ?2)",
                params![id, marker], |r| r.get(0))?;
            if !exists {
                return Err(Error::validation("Исходная карта удалена или переназначена"));
            }
        }
        let previous_raw: Option<String> = tx.query_row(
            "SELECT value FROM project_meta WHERE key = ?1", [&key], |r| r.get(0)).optional()?;
        if legacy && previous_raw.is_none() {
            return Err(Error::validation("Исходный атлас удалён. Откройте карту снова."));
        }
        let previous = previous_raw.map(|raw| serde_json::from_str(&raw).unwrap_or_else(|_| serde_json::Value::String(raw)));
        let encoded = encode(previous.as_ref())?;
        let before = tx.total_changes();
        let affected = tx.execute(
            "INSERT INTO project_meta(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![&key, &encoded],
        )?;
        let exact: Option<bool> = tx.query_row("SELECT value = ?2 FROM project_meta WHERE key = ?1",
            params![&key, &encoded], |r| r.get(0)).optional()?;
        if affected != 1 || exact != Some(true) || tx.total_changes().checked_sub(before) != Some(1) {
            return Err(Error::validation("Запись карты не сохранена: изменение отклонено"));
        }
        tx.commit()?;
        Ok(())
    }

    /// Atomically create a tree space, its standalone board (if needed) and
    /// ownership metadata. The first legacy/default board is borrowed, never
    /// registered as owned; existing project boards are not retroactively marked.
    pub fn create_space_file_verified(&self, parent_id: Option<i64>) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        let flag: Option<String> = tx.query_row("SELECT value FROM project_meta WHERE key = 'ww_first_space'", [], |r| r.get(0)).optional()?;
        let retired = match flag.as_deref() {
            None => false,
            Some(raw) => serde_json::from_str::<bool>(raw).map_err(|_| Error::validation("Неизвестный формат признака первого пространства"))?,
        };
        let existing: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pages WHERE substr(content, 1, 9) = 'ww:space:')",
            [], |r| r.get(0))?;
        let sort_order: i64 = tx.query_row("SELECT COALESCE(MAX(sort_order), -1) + 1 FROM pages WHERE parent_id IS ?1",
            [parent_id], |r| r.get(0))?;
        let legacy = if !retired && !existing {
            tx.query_row("SELECT * FROM boards ORDER BY id LIMIT 1", [], board_from_row).optional()?
        } else { None };
        let before = tx.total_changes();
        let (board, owned) = if let Some(board) = legacy {
            (board, false)
        } else {
            if tx.execute("INSERT INTO boards(title) VALUES('Пространство')", [])? != 1 {
                return Err(Error::validation("Доска пространства не создана"));
            }
            let board_id = tx.last_insert_rowid();
            let board = tx.query_row("SELECT * FROM boards WHERE id = ?1", [board_id], board_from_row).optional()?
                .filter(|b| b.title == "Пространство")
                .ok_or_else(|| Error::validation("Не удалось проверить новую доску"))?;
            (board, true)
        };
        let marker = format!("{SPACE_FILE_PREFIX}{}", board.id);
        if tx.execute("INSERT INTO pages(parent_id, node_type, title, content, sort_order) VALUES(?1, 'page', 'Пространство', ?2, ?3)",
            params![parent_id, marker, sort_order])? != 1
        {
            return Err(Error::validation("Файл пространства не создан"));
        }
        let id = tx.last_insert_rowid();
        if tx.execute("INSERT INTO project_meta(key, value) VALUES('ww_first_space', 'true') ON CONFLICT(key) DO UPDATE SET value = excluded.value", [])? != 1 {
            return Err(Error::validation("Файл пространства не сохранён"));
        }
        let mut expected = 2;
        let mut owner = None;
        if owned {
            let key = owned_space_board_key(board.id);
            let value = owned_space_board_record(&board, id).to_string();
            if tx.execute("INSERT INTO project_meta(key, value) VALUES(?1, ?2)", params![key, value])? != 1 {
                return Err(Error::validation("Не удалось зарегистрировать новую доску"));
            }
            expected += 2; // board row and ownership entry
            owner = Some((key, value));
        }
        let page = tx.query_row("SELECT * FROM pages WHERE id = ?1", [id], page_from_row).optional()?;
        let exact_board = tx.query_row("SELECT * FROM boards WHERE id = ?1", [board.id], board_from_row).optional()? == Some(board);
        let flag: Option<String> = tx.query_row("SELECT value FROM project_meta WHERE key = 'ww_first_space'", [], |r| r.get(0)).optional()?;
        let exact_owner = match owner {
            Some((key, value)) => tx.query_row("SELECT value FROM project_meta WHERE key = ?1", [&key],
                |r| r.get::<_, String>(0)).optional()? == Some(value),
            None => true,
        };
        if !page.is_some_and(|p| p.node_type == "page" && p.title == "Пространство"
            && p.parent_id == parent_id && p.sort_order == sort_order && p.content == marker)
            || !exact_board || flag.as_deref() != Some("true") || !exact_owner
            || tx.total_changes().checked_sub(before) != Some(expected)
        {
            return Err(Error::validation("Не удалось проверить создание пространства"));
        }
        tx.commit()?;
        Ok(id)
    }

    /// Create a map file and retirement flag atomically. An optional initial
    /// workspace is the first actual mutation of a blank atlas; its file,
    /// flag and content must either all be committed or all be rolled back.
    pub fn create_map_file_verified(&self, parent_id: Option<i64>, initial: Option<serde_json::Value>) -> Result<(i64, String)> {
        let tx = self.conn.unchecked_transaction()?;
        let existing: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pages WHERE node_type = 'page' AND substr(content, 1, 7) = 'ww:map:')",
            [], |r| r.get(0))?;
        let flag: Option<String> = tx.query_row("SELECT value FROM project_meta WHERE key = 'ww_first_map'", [], |r| r.get(0)).optional()?;
        let retired = match flag.as_deref() {
            None => false,
            Some(raw) => serde_json::from_str::<bool>(raw).map_err(|_| Error::validation("Неизвестный формат признака первой карты"))?,
        };
        if initial.is_some() && existing {
            return Err(Error::validation("Файл карты уже появился. Откройте карту снова."));
        }
        let first = !retired && !existing;
        if initial.is_some() && first {
            let legacy_exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM project_meta WHERE key = ?1)",
                [crate::map_model::SETTING_KEY], |r| r.get(0))?;
            if legacy_exists {
                return Err(Error::validation("Атлас уже содержит данные. Откройте карту снова."));
            }
        }
        let sort_order: i64 = tx.query_row("SELECT COALESCE(MAX(sort_order), -1) + 1 FROM pages WHERE parent_id IS ?1",
            [parent_id], |r| r.get(0))?;
        let before = tx.total_changes();
        if tx.execute("INSERT INTO pages(parent_id, node_type, title, sort_order) VALUES(?1, 'page', 'Карта', ?2)",
            params![parent_id, sort_order])? != 1 {
            return Err(Error::validation("Файл карты не создан"));
        }
        let id = tx.last_insert_rowid();
        let suffix = if first { String::new() } else { format!(":{id}") };
        let marker = format!("ww:map:{suffix}");
        if tx.execute("UPDATE pages SET content = ?2 WHERE id = ?1", params![id, marker])? != 1
            || tx.execute("INSERT INTO project_meta(key, value) VALUES('ww_first_map', 'true') ON CONFLICT(key) DO UPDATE SET value = excluded.value", [])? != 1
        {
            return Err(Error::validation("Файл карты не сохранён"));
        }
        let mut expected_writes = 3;
        let mut expected_workspace = None;
        if let Some(value) = initial {
            let key = format!("{}{}", crate::map_model::SETTING_KEY, suffix);
            let encoded = serde_json::to_string(&value)?;
            // This must be a new workspace, not an upsert of somebody else's data.
            if tx.execute("INSERT INTO project_meta(key, value) VALUES(?1, ?2)", params![key, encoded])? != 1 {
                return Err(Error::validation("Данные новой карты не сохранены"));
            }
            expected_writes += 1;
            expected_workspace = Some((key, encoded));
        }
        let page = tx.query_row("SELECT * FROM pages WHERE id = ?1", [id], page_from_row).optional()?;
        let flag: Option<String> = tx.query_row("SELECT value FROM project_meta WHERE key = 'ww_first_map'", [], |r| r.get(0)).optional()?;
        let exact_workspace = match expected_workspace {
            Some((key, encoded)) => tx.query_row("SELECT value = ?2 FROM project_meta WHERE key = ?1", params![key, encoded], |r| r.get::<_, bool>(0)).optional()? == Some(true),
            None => true,
        };
        if !page.is_some_and(|p| p.node_type == "page" && p.title == "Карта" && p.parent_id == parent_id && p.sort_order == sort_order && p.content == marker)
            || flag.as_deref() != Some("true") || !exact_workspace
            || tx.total_changes().checked_sub(before) != Some(expected_writes)
        {
            return Err(Error::validation("Не удалось проверить создание файла карты"));
        }
        tx.commit()?;
        Ok((id, suffix))
    }

    pub fn set_project_setting(&self, key: &str, value: &serde_json::Value) -> Result<()> {
        let encoded = serde_json::to_string(value)?;
        self.conn.execute(
            "INSERT INTO project_meta(key, value) VALUES(?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, encoded],
        )?;
        Ok(())
    }

    // ---- Доски -------------------------------------------------------------------

    pub fn get_default_board(&self) -> Result<Option<Board>> {
        Ok(self
            .conn
            .query_row("SELECT * FROM boards ORDER BY (id = ?1) DESC, id LIMIT 1", params![self.active_board.get().unwrap_or(0)], board_from_row)
            .optional()?)
    }

    pub fn list_board_cards(&self, board_id: i64) -> Result<Vec<BoardCard>> {
        let mut stmt = self.conn.prepare("SELECT * FROM board_cards WHERE board_id = ?1 ORDER BY id")?;
        let rows = stmt.query_map(params![board_id], card_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn create_board_card(&self, board_id: i64, title: &str, card_type: &str, x: f64, y: f64) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO board_cards(board_id, card_type, title, x, y, width, height) \
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![board_id, card_type, title, x, y, 360.0_f64, 230.0_f64],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Insert a World-linked card in the exact open space. A failed
    /// verification/trigger rolls back the whole insertion, not just its link.
    pub fn create_world_linked_card_verified(&self, space: i64, board: i64,
        object: &WorldObject, category: &str, kind: &str, x: f64, y: f64,
        content: &str, extra_json: &str) -> Result<i64> {
        if !x.is_finite() || !y.is_finite() || object.id <= 0 {
            return Err(Error::validation("Некорректное положение карточки"));
        }
        let tx = self.conn.unchecked_transaction()?;
        let binding = tx.query_row("SELECT node_type,content FROM pages WHERE id=?1", [space],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).optional()?;
        let board_exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM boards WHERE id=?1)", [board], |r| r.get(0))?;
        if !board_exists || !binding.is_some_and(|(k,c)| k == "page" && space_file_board(&c) == Some(board)) {
            return Err(Error::validation("Пространство изменилось. Откройте его заново."));
        }
        let current = tx.query_row("SELECT * FROM world_objects WHERE id=?1", [object.id], world_object_from_row).optional()?;
        let current_category: Option<String> = tx.query_row("SELECT name FROM world_categories WHERE id=?1", [object.category_id], |r| r.get(0)).optional()?;
        if current.as_ref() != Some(object) || current_category.as_deref() != Some(category) {
            return Err(Error::validation("Объект изменился. Повторите перетаскивание."));
        }
        let before = tx.total_changes();
        if tx.execute("INSERT INTO board_cards(board_id,card_type,title,content,x,y,width,height,linked_object_type,linked_object_id,extra_json) VALUES(?1,?2,?3,?4,?5,?6,360,230,'world',?7,?8)",
            params![board,kind,object.name,content,x,y,object.id,extra_json])? != 1 {
            return Err(Error::validation("Создание карточки отклонено"));
        }
        let id = tx.last_insert_rowid();
        let actual = tx.query_row("SELECT * FROM board_cards WHERE id=?1", [id], card_from_row).optional()?;
        if !actual.is_some_and(|c| c.board_id==board && c.card_type==kind && c.title==object.name
            && c.content==content && c.x==x && c.y==y && c.width==360.0 && c.height==230.0
            && c.linked_object_type=="world" && c.linked_object_id==Some(object.id) && c.extra_json==extra_json)
            || tx.total_changes().checked_sub(before) != Some(1) {
            return Err(Error::validation("Не удалось проверить создание связанной карточки"));
        }
        tx.commit()?;
        Ok(id)
    }

    /// Создаёт карточку диалога, карточки реплик и связи `next` одной транзакцией.
    /// Если любая вставка завершится ошибкой, SQLite откатит всю цепочку.
    pub fn create_dialogue_sequence(
        &self,
        board_id: i64,
        title: &str,
        purpose: &str,
        utterances: &[Utterance],
        start_x: f64,
        start_y: f64,
    ) -> Result<(i64, Vec<i64>)> {
        let title = title.trim();
        if title.is_empty() {
            return Err(Error::validation("Введите название диалога."));
        }
        if utterances.is_empty() {
            return Err(Error::validation("Добавьте хотя бы одну реплику."));
        }
        if !start_x.is_finite() || !start_y.is_finite() {
            return Err(Error::validation("Некорректное положение цепочки на доске."));
        }

        let dialogue_color = crate::story_graph::story_node_type("dialogue")
            .map(|info| info.color)
            .unwrap_or("#E2EAF4");
        let line_color = crate::story_graph::story_node_type("line")
            .map(|info| info.color)
            .unwrap_or("#E5EDF2");
        let dialogue_extra = serde_json::json!({
            "dialogue_purpose": purpose.trim(),
            "short_description": format!("Реплик в цепочке: {}", utterances.len()),
        });
        let dialogue_extra = serde_json::to_string(&dialogue_extra)?;

        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO board_cards(
                board_id, card_type, title, content, x, y, width, height, color,
                linked_object_type, linked_object_id, extra_json
             ) VALUES(?1, 'dialogue', ?2, '', ?3, ?4, 360, 230, ?5, '', NULL, ?6)",
            params![board_id, title, start_x, start_y, dialogue_color, dialogue_extra],
        )?;
        let dialogue_id = tx.last_insert_rowid();

        let mut line_ids = Vec::with_capacity(utterances.len());
        let mut previous_id = dialogue_id;
        // В приложении карточки имеют ширину 360 px; между карточками оставляем 110 px.
        let spacing_x = 470.0_f64;
        for (index, utterance) in utterances.iter().enumerate() {
            let line_title = format!("Реплика {}", index + 1);
            let extra = serde_json::json!({
                "speaker": utterance.speaker,
                "dialogue_text": utterance.dialogue_text,
                "stage_direction": utterance.stage_direction,
                "menu_text": "",
            });
            let extra = serde_json::to_string(&extra)?;
            let x = start_x + spacing_x * (index + 1) as f64;
            tx.execute(
                "INSERT INTO board_cards(
                    board_id, card_type, title, content, x, y, width, height, color,
                    linked_object_type, linked_object_id, extra_json
                 ) VALUES(?1, 'line', ?2, '', ?3, ?4, 360, 230, ?5, '', NULL, ?6)",
                params![board_id, line_title, x, start_y, line_color, extra],
            )?;
            let line_id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO board_connections(
                    board_id, source_card_id, target_card_id, connection_type, label,
                    source_anchor, target_anchor
                 ) VALUES(?1, ?2, ?3, 'next', '', 'right', 'left')",
                params![board_id, previous_id, line_id],
            )?;
            line_ids.push(line_id);
            previous_id = line_id;
        }

        tx.commit()?;
        Ok((dialogue_id, line_ids))
    }

    pub fn update_board_card(&self, card_id: i64, patch: &BoardCardPatch) -> Result<()> {
        let mut set = SetClause::default();
        set.text("card_type", &patch.card_type);
        set.text("title", &patch.title);
        set.text("content", &patch.content);
        set.real("x", patch.x);
        set.real("y", patch.y);
        set.real("width", patch.width);
        set.real("height", patch.height);
        set.text("color", &patch.color);
        set.text("linked_object_type", &patch.linked_object_type);
        if let Some(linked) = patch.linked_object_id {
            set.push("linked_object_id", opt_int(linked));
        }
        set.text("extra_json", &patch.extra_json);
        set.run(&self.conn, "board_cards", card_id, false)
    }

    /// Re-read only the requested cards' positions in a consistent snapshot,
    /// used after rollback; absent IDs were removed or reassigned.
    pub fn board_card_positions(&self, board_id: i64, ids: impl IntoIterator<Item = i64>) -> Result<Vec<(i64, f64, f64)>> {
        let tx = self.conn.unchecked_transaction()?;
        let mut positions = Vec::new();
        {
            let mut select = tx.prepare("SELECT id,x,y FROM board_cards WHERE board_id=?1 AND id=?2")?;
            for id in ids {
                if let Some(position) = select.query_row(params![board_id, id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?
                {
                    positions.push(position);
                }
            }
        }
        tx.commit()?;
        Ok(positions)
    }

    /// Persist the complete drag in one transaction. The original space must
    /// still name this board and every participating card still have the same
    /// starting position. A rejected or altered update rolls back the group.
    pub fn move_board_cards_verified(&self, space_id: i64, board_id: i64, changes: &[BoardPositionChange]) -> Result<()> {
        if changes.is_empty() { return Ok(()); }
        let mut ids = HashSet::new();
        if changes.iter().any(|change| !ids.insert(change.id)
            || ![change.original.0, change.original.1, change.proposed.0, change.proposed.1].iter().all(|v| v.is_finite()))
        {
            return Err(Error::validation("Некорректные координаты карточек"));
        }
        let tx = self.conn.unchecked_transaction()?;
        let binding = tx.query_row("SELECT node_type,content FROM pages WHERE id=?1", [space_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).optional()?;
        let board_exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM boards WHERE id=?1)", [board_id], |r| r.get(0))?;
        if !board_exists || !binding.is_some_and(|(kind, content)| kind == "page" && space_file_board(&content) == Some(board_id)) {
            return Err(Error::validation("Пространство изменилось или больше не существует. Откройте его заново."));
        }
        let mut expected = Vec::with_capacity(changes.len());
        {
            let mut select = tx.prepare("SELECT * FROM board_cards WHERE id=?1 AND board_id=?2")?;
            for change in changes {
                let mut row = select.query_row(params![change.id, board_id], card_from_row).optional()?
                    .ok_or_else(|| Error::validation("Карточка больше не находится на этой доске"))?;
                if (row.x, row.y) != change.original {
                    return Err(Error::validation("Положение карточки уже изменилось. Повторите перемещение."));
                }
                (row.x, row.y) = change.proposed;
                expected.push(row);
            }
        }
        let before = tx.total_changes();
        let mut writes = 0u64;
        for change in changes.iter().filter(|change| change.original != change.proposed) {
            if tx.execute("UPDATE board_cards SET x=?3,y=?4 WHERE id=?1 AND board_id=?2",
                params![change.id, board_id, change.proposed.0, change.proposed.1])? != 1
            {
                return Err(Error::validation("Перемещение карточки отклонено"));
            }
            writes += 1;
        }
        {
            let mut select = tx.prepare("SELECT * FROM board_cards WHERE id=?1 AND board_id=?2")?;
            for row in &expected {
                let actual = select.query_row(params![row.id, board_id], card_from_row).optional()?;
                if actual.as_ref() != Some(row) {
                    return Err(Error::validation("Не удалось проверить сохранённые позиции карточек"));
                }
            }
        }
        // The project schema has no production triggers that require extra
        // changes for position updates; fail closed if an external trigger
        // modifies any row/metadata/relationship during this drag.
        if tx.total_changes().checked_sub(before) != Some(writes) {
            return Err(Error::validation("Перемещение изменило посторонние данные"));
        }
        tx.commit()?;
        Ok(())
    }

    /// Сначала явно удаляет входящие и исходящие стрелки (это же чинит проекты ранних схем без каскадов).
    pub fn delete_board_card(&self, card_id: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM board_connections WHERE source_card_id = ?1 OR target_card_id = ?1",
            params![card_id],
        )?;
        tx.execute("DELETE FROM board_cards WHERE id = ?1", params![card_id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_board_connections(&self, board_id: i64) -> Result<Vec<BoardConnection>> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM board_connections WHERE board_id = ?1 ORDER BY id")?;
        let rows = stmt
            .query_map(params![board_id], connection_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn create_board_connection(
        &self,
        board_id: i64,
        source_card_id: i64,
        target_card_id: i64,
        spec: &ConnectionSpec,
    ) -> Result<i64> {
        if source_card_id == target_card_id {
            return Err(Error::validation("Нельзя соединить карточку саму с собой"));
        }
        self.conn.execute(
            "INSERT INTO board_connections(\
             board_id, source_card_id, target_card_id, connection_type, label, source_anchor, target_anchor\
             ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                board_id,
                source_card_id,
                target_card_id,
                spec.connection_type,
                spec.label,
                spec.source_anchor,
                spec.target_anchor
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_board_connection(&self, connection_id: i64, patch: &ConnectionPatch) -> Result<()> {
        let mut set = SetClause::default();
        set.text("connection_type", &patch.connection_type);
        set.text("label", &patch.label);
        set.text("source_anchor", &patch.source_anchor);
        set.text("target_anchor", &patch.target_anchor);
        set.run(&self.conn, "board_connections", connection_id, false)
    }

    pub fn delete_board_connection(&self, connection_id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM board_connections WHERE id = ?1", params![connection_id])?;
        Ok(())
    }

    // ---- Переменные сюжета ---------------------------------------------------------

    pub fn list_story_variables(&self, board_id: i64) -> Result<Vec<StoryVariable>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM story_variables WHERE board_id = ?1 ORDER BY name COLLATE NOCASE, id",
        )?;
        let rows = stmt
            .query_map(params![board_id], variable_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn create_story_variable(
        &self,
        board_id: i64,
        name: &str,
        value_type: &str,
        initial_value: &str,
        description: &str,
    ) -> Result<i64> {
        let clean_name = name.trim();
        let clean_type = value_type.trim().to_lowercase();
        if clean_name.is_empty() {
            return Err(Error::validation("Имя переменной не может быть пустым."));
        }
        if !is_valid_value_type(&clean_type) {
            return Err(Error::validation("Неизвестный тип переменной."));
        }
        self.conn.execute(
            "INSERT INTO story_variables(board_id, name, value_type, initial_value, description) \
             VALUES(?1, ?2, ?3, ?4, ?5)",
            params![board_id, clean_name, clean_type, initial_value, description],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_story_variable(&self, variable_id: i64, patch: &StoryVariablePatch) -> Result<()> {
        if let Some(name) = &patch.name {
            if name.trim().is_empty() {
                return Err(Error::validation("Имя переменной не может быть пустым."));
            }
        }
        if let Some(value_type) = &patch.value_type {
            if !is_valid_value_type(&value_type.to_lowercase()) {
                return Err(Error::validation("Неизвестный тип переменной."));
            }
        }
        let mut set = SetClause::default();
        set.text("name", &patch.name);
        set.text("value_type", &patch.value_type);
        set.text("initial_value", &patch.initial_value);
        set.text("description", &patch.description);
        set.run(&self.conn, "story_variables", variable_id, false)
    }

    pub fn delete_story_variable(&self, variable_id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM story_variables WHERE id = ?1", params![variable_id])?;
        Ok(())
    }
}
