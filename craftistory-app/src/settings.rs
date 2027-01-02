//! Настройки программы: тема и список недавних проектов.
//!
//! Хранятся в `%APPDATA%\Craftistory\settings.json`. Ошибки чтения и записи
//! не прерывают работу; несохранённые настройки остаются в памяти для повтора.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{self, Write};
use std::cell::RefCell;
use std::time::{Duration, Instant};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use crate::i18n::Locale;

pub const LIGHT_DEFAULT_ACCENT: u32 = 0xC6C6C6;
pub const DARK_DEFAULT_ACCENT: u32 = 0x4D5134;

/// Local navigation only: no manuscript text, draft, search, or board/map state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectContext {
    pub active_page: Option<i64>,
    pub open_tabs: Vec<i64>,
    pub expanded_folders: Vec<i64>,
}

impl ProjectContext {
    fn from_value(value: &Value) -> Self {
        let ids = |key| {
            let mut seen = HashSet::new();
            value.get(key).and_then(Value::as_array).into_iter().flatten()
                .filter_map(Value::as_i64).filter(|id| *id > 0 && seen.insert(*id)).collect()
        };
        Self {
            active_page: value.get("active_page").and_then(Value::as_i64).filter(|id| *id > 0),
            open_tabs: ids("open_tabs"),
            expanded_folders: ids("expanded_folders"),
        }
    }

    fn value(&self) -> Value {
        json!({"active_page":self.active_page,"open_tabs":self.open_tabs,"expanded_folders":self.expanded_folders})
    }
}

fn context_key(path: &Path) -> Option<String> {
    // Resolve aliases and relative paths; non-representable/unavailable paths
    // deliberately get no context rather than sharing a lossy key.
    fs::canonicalize(path).ok()?.to_str().map(str::to_owned)
}

/// Persistence bookkeeping is runtime-only, never part of settings.json.
#[derive(Debug, Clone, Default)]
struct SaveState {
    last_saved: Option<(PathBuf, String)>,
    pending_error: Option<String>,
    pending_detail: Option<String>,
    notice: Option<String>,
    retry_at: Option<Instant>,
    #[cfg(test)]
    writes: usize,
    #[cfg(test)]
    attempts: usize,
    #[cfg(test)]
    fail_before_replace: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolbarAlignment { Left, #[default] Center, Right }
impl ToolbarAlignment {
    pub fn key(self) -> &'static str { match self { Self::Left=>"left", Self::Center=>"center", Self::Right=>"right" } }
    fn parse(value: Option<&str>) -> Self { match value { Some("left")=>Self::Left, Some("right")=>Self::Right, _=>Self::Center } }
}

#[derive(Debug, Clone, Default)]
pub struct Settings {
    persistence: RefCell<SaveState>,
    /// A valid legacy settings object is already configured; a fresh installation is not.
    pub setup_completed: bool,
    pub language: Locale,
    /// Only a user-selected default for the native save dialog; no existing projects move.
    pub default_project_dir: Option<PathBuf>,
    /// Тёмная тема (по умолчанию светлая, как в Python-версии до переключения).
    pub dark: bool,
    /// Акцент тёмной темы; сохраняет старый ключ JSON и его значение.
    pub accent: u32,
    /// Независимый акцент светлой темы; старые настройки используют светло-серый.
    pub light_accent: Option<u32>,
    /// Пути недавно открытых проектов, самый свежий первый.
    pub recent: Vec<String>,
    pub project_contexts: BTreeMap<String, ProjectContext>,
    /// Имя последней выбранной категории «Мира» (восстанавливается при открытии проекта).
    pub last_category: String,
    /// Видимость боковых панелей.
    pub pages_visible: bool,
    pub world_visible: bool,
    /// Вид «Мира»: сетка («список») или строки-карточки.
    pub world_gallery: bool,
    /// User-selected visibility, independent of temporary map inspectors.
    pub map_guide_folded: bool,
    /// Предпочтительные ширины боковых панелей в логических пикселях.
    pub pages_width: f32,
    pub world_width: f32,
    /// Дерево расположения панелей PaneGrid (совместимый JSON).
    pub panel_layout: Option<Value>,
    /// Положение панели инструментов относительно центральной рабочей области.
    pub tools_position: String,
    pub toolbar_alignment: ToolbarAlignment,
    pub tamagotchi: bool,
    /// Размеры вынесенных панелей по ключам pages/world: [width, height].
    pub detached_sizes: Value,
    /// Координаты вынесенных панелей по ключам pages/world: [x, y].
    pub detached_positions: Value,
    /// Отдельно вынесенные панели, восстанавливаемые после открытия проекта.
    pub detached_panels: Vec<String>,
    /// Восстанавливать ли группу вкладок «Страницы» + «Мир» после открытия проекта.
    pub detached_group_open: bool,
    /// Активная вкладка сохранённой группы: pages или world.
    pub detached_group_active: String,
}

#[cfg(test)]
thread_local! {
    static TEST_SETTINGS_FILE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Thread-local test settings; even parallel tests cannot overwrite real settings.
#[cfg(test)]
pub(crate) fn with_test_file<R>(path: PathBuf, run: impl FnOnce() -> R) -> R {
    struct Restore(Option<PathBuf>);
    impl Drop for Restore {
        fn drop(&mut self) { TEST_SETTINGS_FILE.with(|slot| { slot.replace(self.0.take()); }); }
    }
    let _restore = Restore(TEST_SETTINGS_FILE.with(|slot| slot.replace(Some(path))));
    run()
}

fn file_path() -> PathBuf {
    #[cfg(test)]
    if let Some(path) = TEST_SETTINGS_FILE.with(|slot| slot.borrow().clone()) { return path; }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    settings_path_under(&base)
}

fn settings_path_under(base: &Path) -> PathBuf {
    base.join("Craftistory").join("settings.json")
}

impl Settings {
    pub fn project_context(&self, path: &Path) -> Option<&ProjectContext> {
        self.project_contexts.get(&context_key(path)?)
    }

    pub fn remember_project_context(&mut self, path: &Path, context: ProjectContext) -> bool {
        let Some(key) = context_key(path) else { return false; };
        if self.project_contexts.get(&key) == Some(&context) { return false; }
        self.project_contexts.insert(key, context);
        true
    }

    pub fn forget_project_context(&mut self, path: &Path) {
        if let Some(key) = context_key(path) { self.project_contexts.remove(&key); }
    }

    pub fn project_directory(&self) -> Option<&Path> {
        self.default_project_dir.as_deref().filter(|path| path.is_dir())
    }

    pub fn active_accent(&self) -> u32 {
        if self.dark { self.accent } else { self.light_accent.unwrap_or(LIGHT_DEFAULT_ACCENT) }
    }

    pub fn set_active_accent(&mut self, value: Option<u32>) {
        let value = value.filter(|v| *v <= 0xFFFFFF);
        if self.dark { self.accent = value.unwrap_or(DARK_DEFAULT_ACCENT); }
        else { self.light_accent = value; }
    }

    pub fn load() -> Settings {
        let path = file_path();
        let value = fs::read_to_string(&path).ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let settings = Self::from_value(value.as_ref().unwrap_or(&Value::Null));
        if value.as_ref().is_some_and(Value::is_object) {
            // Compare the normalized in-memory value, not legacy JSON spelling.
            settings.persistence.borrow_mut().last_saved = Some((path, settings.serialized()));
        }
        settings
    }

    fn from_value(value: &Value) -> Settings {
        let mut settings = Settings { accent: DARK_DEFAULT_ACCENT, pages_visible: true, world_visible: true, world_gallery: true, pages_width: 220.0, world_width: 480.0, tools_position: "top".to_string(), detached_sizes: json!({}), detached_positions: json!({}), detached_group_active: "pages".to_string(), ..Settings::default() };
        settings.setup_completed = value.get("setup_completed").and_then(Value::as_bool).unwrap_or(value.is_object());
        settings.language = Locale::from_code(value.get("language").and_then(Value::as_str));
        settings.default_project_dir = value.get("default_project_dir").and_then(Value::as_str)
            .filter(|path| !path.is_empty() && Path::new(path).is_absolute()).map(PathBuf::from);
        settings.dark = value.get("dark").and_then(Value::as_bool).unwrap_or(false);
        settings.accent = value.get("accent").and_then(Value::as_u64).filter(|v| *v <= 0xFFFFFF).map(|v| v as u32).unwrap_or(DARK_DEFAULT_ACCENT);
        settings.light_accent = value.get("light_accent").and_then(Value::as_u64).filter(|v| *v <= 0xFFFFFF).map(|v| v as u32);
        settings.recent = value
            .get("recent")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        settings.project_contexts = value.get("project_contexts").and_then(Value::as_object)
            .map(|items| items.iter().filter(|(key,value)| !key.is_empty() && value.is_object())
                .map(|(key,value)| (key.to_owned(),ProjectContext::from_value(value))).collect())
            .unwrap_or_default();
        settings.last_category = value.get("last_category").and_then(Value::as_str).unwrap_or("").to_string();
        settings.pages_visible = value.get("pages_visible").and_then(Value::as_bool).unwrap_or(true);
        settings.world_gallery = value.get("world_gallery").and_then(Value::as_bool).unwrap_or(true);
        settings.map_guide_folded = value.get("map_guide_folded").and_then(Value::as_bool).unwrap_or(false);
        settings.world_visible = value.get("world_visible").and_then(Value::as_bool).unwrap_or(true);
        settings.pages_width = value.get("pages_width").and_then(Value::as_f64).map(|v| v as f32).filter(|v| v.is_finite()).unwrap_or(220.0).clamp(180.0, 300.0);
        settings.world_width = value.get("world_width").and_then(Value::as_f64).map(|v| v as f32).filter(|v| v.is_finite()).unwrap_or(480.0).clamp(360.0, 480.0);
        settings.panel_layout = value.get("panel_layout").cloned();
        settings.detached_sizes = value.get("detached_sizes").filter(|v| v.is_object()).cloned().unwrap_or_else(|| json!({}));
        settings.detached_positions = value.get("detached_positions").filter(|v| v.is_object()).cloned().unwrap_or_else(|| json!({}));
        settings.detached_panels = value.get("detached_panels").and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str)
                .filter(|key| matches!(*key, "pages" | "world"))
                .map(str::to_string).collect())
            .unwrap_or_default();
        settings.detached_group_open = value.get("detached_group_open").and_then(Value::as_bool).unwrap_or(false);
        settings.detached_group_active = value.get("detached_group_active").and_then(Value::as_str)
            .filter(|active| matches!(*active, "pages" | "world"))
            .unwrap_or("pages").to_string();
        settings.tools_position = value.get("tools_position").and_then(Value::as_str)
            .filter(|position| matches!(*position, "top" | "bottom"))
            .unwrap_or("top").to_string();
        settings.toolbar_alignment = ToolbarAlignment::parse(value.get("toolbar_alignment").and_then(Value::as_str));
        settings.tamagotchi=value.get("tamagotchi").and_then(Value::as_bool).unwrap_or(false);
        settings
    }

    fn serialized(&self) -> String {
        let project_contexts: serde_json::Map<String, Value> = self.project_contexts.iter()
            .map(|(key,context)| (key.clone(),context.value())).collect();
        let value = json!({ "setup_completed": self.setup_completed, "language": self.language.code(), "default_project_dir": self.default_project_dir.as_deref().and_then(Path::to_str), "project_contexts": project_contexts, "dark": self.dark, "accent": self.accent, "light_accent": self.light_accent, "recent": self.recent, "last_category": self.last_category, "pages_visible": self.pages_visible, "world_visible": self.world_visible, "world_gallery": self.world_gallery, "map_guide_folded": self.map_guide_folded, "pages_width": self.pages_width, "world_width": self.world_width, "panel_layout": self.panel_layout, "tools_position": self.tools_position, "toolbar_alignment": self.toolbar_alignment.key(), "tamagotchi": self.tamagotchi, "detached_sizes": self.detached_sizes, "detached_positions": self.detached_positions, "detached_panels": self.detached_panels, "detached_group_open": self.detached_group_open, "detached_group_active": self.detached_group_active });
        value.to_string()
    }

    /// Keep a complete previous file until the new bytes are safely staged.
    /// tempfile::persist performs same-filesystem replacement on Unix and
    /// Windows, rather than deleting the old file before renaming.
    fn replace_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(dir)?;
        let mut staged = tempfile::NamedTempFile::new_in(dir)?;
        staged.write_all(bytes)?;
        staged.flush()?;
        staged.as_file().sync_all()?;
        #[cfg(test)]
        if self.persistence.borrow().fail_before_replace {
            return Err(io::Error::other("injected replacement failure"));
        }
        staged.persist(path).map_err(|error| error.error)?;
        Ok(())
    }

    /// Retain the newest in-memory settings if a write fails. The application
    /// polls retry_due from its existing autosave tick, not on mouse release.
    pub fn save(&self) {
        let path = file_path();
        let contents = self.serialized();
        let unchanged = self.persistence.borrow().last_saved.as_ref()
            .is_some_and(|(saved_path, saved)| saved_path == &path && saved == &contents);
        if unchanged && path.is_file() {
            // A failed change may have since been intentionally reverted.
            self.mark_saved(path, contents);
            return;
        }
        #[cfg(test)]
        { self.persistence.borrow_mut().attempts += 1; }
        match self.replace_file(&path, contents.as_bytes()) {
            Ok(()) => {
                #[cfg(test)]
                { self.persistence.borrow_mut().writes += 1; }
                self.mark_saved(path, contents);
            }
            Err(error) => {
                let mut state = self.persistence.borrow_mut();
                let message = format!("Настройки не сохранены: {error}. Повторим автоматически.");
                if state.pending_error.as_ref() != Some(&message) {
                    state.notice = Some(message.clone());
                }
                state.pending_error = Some(message);
                state.pending_detail = Some(error.to_string());
                state.retry_at = Some(Instant::now() + Duration::from_secs(2));
            }
        }
    }

    fn mark_saved(&self, path: PathBuf, contents: String) {
        let mut state = self.persistence.borrow_mut();
        if state.pending_error.take().is_some() {
            state.notice = Some("Настройки сохранены".into());
        }
        state.pending_detail = None;
        state.retry_at = None;
        state.last_saved = Some((path, contents));
    }

    pub fn retry_due(&self, now: Instant) {
        if self.persistence.borrow().retry_at.is_some_and(|time| now >= time) {
            self.save();
        }
    }

    pub fn retry_pending_now(&self) {
        if self.persistence.borrow().retry_at.is_some() {
            self.save();
        }
    }

    pub fn take_notice(&self) -> Option<String> {
        self.persistence.borrow_mut().notice.take()
    }

    /// The unresolved write error remains actionable even after a later
    /// navigation notice replaces the one-shot notification.
    pub fn pending_error(&self) -> Option<String> {
        self.persistence.borrow().pending_error.clone()
    }

    pub(crate) fn pending_error_detail(&self)->Option<String>{self.persistence.borrow().pending_detail.clone()}

    #[cfg(test)]
    pub(crate) fn test_write_counts(&self) -> (usize, usize) {
        let state = self.persistence.borrow();
        (state.attempts, state.writes)
    }

    #[cfg(test)]
    pub(crate) fn fail_before_replace_for_test(&self, fail: bool) {
        self.persistence.borrow_mut().fail_before_replace = fail;
    }
}

#[cfg(test)]
mod separate_accent_tests {
    use super::*;

    #[test]
    fn legacy_light_settings_use_gray_without_losing_original_dark_accent() {
        let mut settings = Settings::from_value(&json!({"dark":false,"accent":0xA33B52,"recent":["test.nw"]}));
        assert_eq!(settings.active_accent(), LIGHT_DEFAULT_ACCENT);
        assert_eq!(settings.accent, 0xA33B52);
        assert_eq!(settings.recent, vec!["test.nw"]);
        settings.dark = true;
        assert_eq!(settings.active_accent(), 0xA33B52);
    }

    #[test]
    fn separate_accents_restore_and_reset_independently() {
        let mut settings = Settings::from_value(&json!({"dark":false,"accent":0xA33B52,"light_accent":0x3975B7}));
        assert_eq!(settings.active_accent(),0x3975B7);
        settings.set_active_accent(Some(0xD9D9D9));
        assert_eq!(settings.active_accent(),0xD9D9D9);
        settings.dark = true;
        assert_eq!(settings.active_accent(),0xA33B52);
        settings.set_active_accent(None);
        assert_eq!(settings.active_accent(),DARK_DEFAULT_ACCENT);
        settings.dark = false;
        assert_eq!(settings.active_accent(),0xD9D9D9);
        settings.set_active_accent(None);
        assert_eq!(settings.active_accent(), LIGHT_DEFAULT_ACCENT);
        assert_eq!(settings.accent,DARK_DEFAULT_ACCENT);
        let invalid = Settings::from_value(&json!({"accent":0x1000000,"light_accent":0x1000000}));
        assert_eq!(invalid.accent,DARK_DEFAULT_ACCENT);
        assert_eq!(invalid.active_accent(),LIGHT_DEFAULT_ACCENT);
    }
}

#[cfg(test)]
mod persistence_tests {
    use super::*;
    use crate::{App, Message, Split, pane_layout_to_json};
    use iced::widget::pane_grid;

    #[test]
    fn actual_release_commits_only_changed_pane_geometry() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("settings.json");
        with_test_file(path.clone(), || {
            let (mut app, _) = App::new();
            let win = app.main_window_opening.unwrap();
            let _ = app.update(Message::MainWindowOpened(win));
            let _ = app.update(Message::WindowResized(win, 1920., 1080.));
            app.persist_panel_layout();
            let initial = fs::read(&path).unwrap();
            let counts = app.settings.test_write_counts();
            assert_eq!(counts, (1, 1));
            for _ in 0..100 {
                let _ = app.update(Message::PointerDown);
                let _ = app.update(Message::SplitEnd(win));
            }
            assert_eq!(app.settings.test_write_counts(), counts, "ordinary clicks wrote settings");
            assert_eq!(fs::read(&path).unwrap(), initial);

            let (split, ratio) = match app.panes.layout() {
                pane_grid::Node::Split { id, ratio, .. } => (*id, *ratio),
                _ => panic!("expected docked pane split"),
            };
            let _ = app.update(Message::PaneResized(pane_grid::ResizeEvent { split, ratio }));
            let _ = app.update(Message::SplitEnd(win));
            assert_eq!(app.settings.test_write_counts(), counts, "no-op resize wrote settings");
            let before = pane_layout_to_json(&app.panes);
            for n in 1..=25 {
                let _ = app.update(Message::PaneResized(pane_grid::ResizeEvent {
                    split, ratio: ratio + (n as f32 * 0.002),
                }));
                assert_eq!(app.settings.test_write_counts(), counts, "resize frame {n} wrote settings");
                assert_eq!(fs::read(&path).unwrap(), initial);
            }
            let after = pane_layout_to_json(&app.panes);
            assert_ne!(before, after);
            let _ = app.update(Message::SplitEnd(win));
            assert_eq!(app.settings.test_write_counts(), (counts.0 + 1, counts.1 + 1));
            assert_eq!(Settings::load().panel_layout, after);
            let _ = app.update(Message::SplitEnd(win));
            assert_eq!(app.settings.test_write_counts(), (counts.0 + 1, counts.1 + 1));

            // Compact pane divider: clicking it, or returning to its exact
            // original width within one drag, has no persistent effect.
            app.show_world = false;
            app.pages_w = 260.;
            app.persist_panel_layout();
            let counts = app.settings.test_write_counts();
            let baseline = fs::read(&path).unwrap();
            let _ = app.update(Message::SplitStart(Split::Pages));
            let _ = app.update(Message::SplitEnd(win));
            let _ = app.update(Message::SplitStart(Split::Pages));
            let _ = app.update(Message::SplitMove(290.));
            let _ = app.update(Message::SplitMove(260.));
            let _ = app.update(Message::SplitEnd(win));
            assert_eq!(app.settings.test_write_counts(), counts);
            assert_eq!(fs::read(&path).unwrap(), baseline);

            let _ = app.update(Message::SplitStart(Split::Pages));
            let _ = app.update(Message::SplitMove(285.));
            assert_eq!(app.settings.test_write_counts(), counts);
            let _ = app.update(Message::HeaderInputLost(win));
            assert_eq!(app.settings.test_write_counts(), (counts.0 + 1, counts.1 + 1));
            assert_eq!(Settings::load().pages_width, 285.);
            let _ = app.update(Message::SplitEnd(win));
            assert_eq!(app.settings.test_write_counts(), (counts.0 + 1, counts.1 + 1));
        });
    }

    #[test]
    fn failed_atomic_settings_replacement_keeps_exact_bytes_then_retries() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("settings.json");
        with_test_file(path.clone(), || {
            let (mut app, _) = App::new();
            let win = app.main_window_opening.unwrap();
            let _ = app.update(Message::MainWindowOpened(win));
            app.persist_panel_layout();
            let previous = fs::read(&path).unwrap();
            let counts = app.settings.test_write_counts();
            let old = app.settings.active_accent();
            let next = if old == 0x123456 { 0x654321 } else { 0x123456 };
            app.settings.fail_before_replace_for_test(true);
            let before_failure = Instant::now();
            let _ = app.update(Message::AccentPicked(next));
            assert_eq!(app.settings.active_accent(), next);
            assert_eq!(app.settings.test_write_counts(), (counts.0 + 1, counts.1));
            assert!(app.status.contains("Настройки не сохранены"), "{}", app.status);
            assert_eq!(fs::read(&path).unwrap(), previous);
            assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1, "failed staging left a temp file");
            for _ in 0..100 {
                let _ = app.update(Message::SplitEnd(win));
            }
            // Repeated clicks and not-yet-due autosave must not retry.
            let _ = app.update(Message::AutosaveTick(before_failure));
            assert_eq!(app.settings.test_write_counts(), (counts.0 + 1, counts.1));
            app.settings.fail_before_replace_for_test(false);
            let _ = app.update(Message::AutosaveTick(Instant::now() + Duration::from_secs(3)));
            assert_eq!(app.settings.test_write_counts(), (counts.0 + 2, counts.1 + 1));
            assert_eq!(app.status, "Настройки сохранены");
            assert_eq!(Settings::load().active_accent(), next);
            assert_ne!(fs::read(&path).unwrap(), previous);
            assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
            let _ = app.update(Message::AutosaveTick(Instant::now() + Duration::from_secs(5)));
            app.settings.save(); // unchanged explicit save also does not write
            assert_eq!(app.settings.test_write_counts(), (counts.0 + 2, counts.1 + 1));
        });
    }
}

#[cfg(test)]
#[test]
fn toolbar_alignment_legacy_and_persistent_roundtrip() {
    assert_eq!(Settings::default().toolbar_alignment,ToolbarAlignment::Center);
    assert_eq!(Settings::from_value(&json!({})).toolbar_alignment,ToolbarAlignment::Center);
    assert_eq!(Settings::from_value(&json!({"toolbar_alignment":"bad"})).toolbar_alignment,ToolbarAlignment::Center);
    let td=tempfile::tempdir().unwrap();
    with_test_file(td.path().join("settings.json"),||{
        for choice in [ToolbarAlignment::Right,ToolbarAlignment::Center,ToolbarAlignment::Left] {
            let mut s=Settings::load();
            s.toolbar_alignment=choice;
            s.save();
            assert_eq!(Settings::load().toolbar_alignment,choice);
        }
    });
}


#[cfg(test)]
#[test]
fn craftistory_new_profile_does_not_read_write_or_migrate_writerworld_settings() {
    let tmp=tempfile::tempdir().unwrap();
    let legacy=tmp.path().join("WriterWorld/settings.json");
    fs::create_dir_all(legacy.parent().unwrap()).unwrap();
    let old=b"{\"setup_completed\":true,\"dark\":true,\"language\":\"es\",\"recent\":[\"old.nw\"]}";
    fs::write(&legacy,old).unwrap();
    let new=settings_path_under(tmp.path());
    assert_eq!(new,tmp.path().join("Craftistory/settings.json"));
    assert!(!new.exists());
    with_test_file(new.clone(),||{
        let (app,_)=crate::App::new_for_launch();
        assert!(app.setup_draft.is_some());
        assert!(!app.settings.setup_completed && !app.settings.dark);
        assert_eq!(app.settings.language,Locale::Ru);
        assert!(app.settings.recent.is_empty());
        assert!(!new.exists());
        let mut settings=Settings::load();
        settings.setup_completed=true;settings.language=Locale::En;settings.save();
        let reopened=Settings::load();
        assert!(reopened.setup_completed);assert_eq!(reopened.language,Locale::En);
    });
    assert!(new.is_file());assert_eq!(fs::read(&legacy).unwrap(),old);
    assert_eq!(fs::read_dir(legacy.parent().unwrap()).unwrap().count(),1);
}
