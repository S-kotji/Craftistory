//! Настройки программы: тема и список недавних проектов.
//!
//! Хранятся в `%APPDATA%\WriterWorld\settings.json`. Ошибки чтения и записи
//! не прерывают работу: в этом случае берутся значения по умолчанию.

use std::fs;
use std::path::PathBuf;

use serde_json::{json, Value};

pub const LIGHT_DEFAULT_ACCENT: u32 = 0xC6C6C6;
pub const DARK_DEFAULT_ACCENT: u32 = 0x4D5134;

#[derive(Debug, Clone, Default)]
pub struct Settings {
    /// Тёмная тема (по умолчанию светлая, как в Python-версии до переключения).
    pub dark: bool,
    /// Акцент тёмной темы; сохраняет старый ключ JSON и его значение.
    pub accent: u32,
    /// Независимый акцент светлой темы; старые настройки используют светло-серый.
    pub light_accent: Option<u32>,
    /// Пути недавно открытых проектов, самый свежий первый.
    pub recent: Vec<String>,
    /// Имя последней выбранной категории «Мира» (восстанавливается при открытии проекта).
    pub last_category: String,
    /// Видимость боковых панелей.
    pub pages_visible: bool,
    pub world_visible: bool,
    /// Вид «Мира»: сетка («список») или строки-карточки.
    pub world_gallery: bool,
    /// Предпочтительные ширины боковых панелей в логических пикселях.
    pub pages_width: f32,
    pub world_width: f32,
    /// Дерево расположения панелей PaneGrid (совместимый JSON).
    pub panel_layout: Option<Value>,
    /// Положение панели инструментов относительно центральной рабочей области.
    pub tools_position: String,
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

fn file_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("WriterWorld").join("settings.json")
}

impl Settings {
    pub fn active_accent(&self) -> u32 {
        if self.dark { self.accent } else { self.light_accent.unwrap_or(LIGHT_DEFAULT_ACCENT) }
    }

    pub fn set_active_accent(&mut self, value: Option<u32>) {
        let value = value.filter(|v| *v <= 0xFFFFFF);
        if self.dark { self.accent = value.unwrap_or(DARK_DEFAULT_ACCENT); }
        else { self.light_accent = value; }
    }

    pub fn load() -> Settings {
        let value = fs::read_to_string(file_path()).ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or(Value::Null);
        Self::from_value(&value)
    }

    fn from_value(value: &Value) -> Settings {
        let mut settings = Settings { accent: DARK_DEFAULT_ACCENT, pages_visible: true, world_visible: true, world_gallery: true, pages_width: 220.0, world_width: 360.0, tools_position: "top".to_string(), detached_sizes: json!({}), detached_positions: json!({}), detached_group_active: "pages".to_string(), ..Settings::default() };
        settings.dark = value.get("dark").and_then(Value::as_bool).unwrap_or(false);
        settings.accent = value.get("accent").and_then(Value::as_u64).filter(|v| *v <= 0xFFFFFF).map(|v| v as u32).unwrap_or(DARK_DEFAULT_ACCENT);
        settings.light_accent = value.get("light_accent").and_then(Value::as_u64).filter(|v| *v <= 0xFFFFFF).map(|v| v as u32);
        settings.recent = value
            .get("recent")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        settings.last_category = value.get("last_category").and_then(Value::as_str).unwrap_or("").to_string();
        settings.pages_visible = value.get("pages_visible").and_then(Value::as_bool).unwrap_or(true);
        settings.world_gallery = value.get("world_gallery").and_then(Value::as_bool).unwrap_or(true);
        settings.world_visible = value.get("world_visible").and_then(Value::as_bool).unwrap_or(true);
        settings.pages_width = value.get("pages_width").and_then(Value::as_f64).map(|v| v as f32).filter(|v| v.is_finite()).unwrap_or(220.0).clamp(180.0, 300.0);
        settings.world_width = value.get("world_width").and_then(Value::as_f64).map(|v| v as f32).filter(|v| v.is_finite()).unwrap_or(360.0).clamp(360.0, 440.0);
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
        settings
    }

    pub fn save(&self) {
        let path = file_path();
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let value = json!({ "dark": self.dark, "accent": self.accent, "light_accent": self.light_accent, "recent": self.recent, "last_category": self.last_category, "pages_visible": self.pages_visible, "world_visible": self.world_visible, "world_gallery": self.world_gallery, "pages_width": self.pages_width, "world_width": self.world_width, "panel_layout": self.panel_layout, "tools_position": self.tools_position, "detached_sizes": self.detached_sizes, "detached_positions": self.detached_positions, "detached_panels": self.detached_panels, "detached_group_open": self.detached_group_open, "detached_group_active": self.detached_group_active });
        let _ = fs::write(path, value.to_string());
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
