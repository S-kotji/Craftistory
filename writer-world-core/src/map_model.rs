//! Модель карты мира: метки, связи между метками и рисунки.
//!
//! Хранится в проекте одной записью `map_workspace` (JSON), как у Python-версии.
//! При записи сохраняются расширения прежней записи. Неподдерживаемые форматы
//! меток отклоняются до изменения проекта.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::{json, Map, Value};

use crate::error::Result;
use crate::storage::ProjectDatabase;

pub const SETTING_KEY: &str = "map_workspace";
pub const MARKER_KINDS: [(&str, &str); 5] = [
    ("Место", "location"),
    ("Персонаж", "character"),
    ("Событие", "event"),
    ("Предмет", "item"),
    ("Организация", "organization"),
];
pub const DRAWING_COLOR: &str = "#E53935";
pub const DRAWING_WIDTH: f64 = 4.0;

/// Метка: круглый маркер на карте с названием.
#[derive(Debug, Clone, PartialEq)]
pub struct MapMarker {
    pub id: String,
    pub title: String,
    pub kind: String,
    /// Пустая строка — цвет по умолчанию для вида метки.
    pub color: String,
    pub image_path: String,
    /// Existing object in the project; absent in historical unlinked markers.
    pub world_object_id: Option<i64>,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MapData {
    pub background_asset: String,
    pub markers: Vec<MapMarker>,
    /// Связи храним как есть: поля id, source_id, target_id, title.
    pub connections: Vec<Value>,
    /// Рисунки храним как есть: points, color, width.
    pub drawings: Vec<Value>,
}

static ID_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Новый идентификатор (32 hex-символа, как uuid4().hex в Python).
pub fn new_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let counter = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{nanos:016x}{counter:016x}")
}

fn normalize_kind(kind: &str) -> String {
    if MARKER_KINDS.iter().any(|(_, value)| *value == kind) {
        kind.to_string()
    } else {
        "location".to_string()
    }
}

/// Цвет принимается только в виде #rrggbb; иначе — пустая строка (как в Python через QColor).
fn normalize_color(color: &str) -> String {
    let valid = color.len() == 7
        && color.starts_with('#')
        && color[1..].chars().all(|c| c.is_ascii_hexdigit());
    if valid { color.to_string() } else { String::new() }
}

fn text_field(object: &Map<String, Value>, key: &str) -> String {
    object.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// Accept a positive SQLite ID; imported explicit decimal string IDs may
/// also be read exactly. Never coerce floating-point or arbitrary values.
pub fn marker_world_object_id(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| {
        let raw=value.as_str()?;
        let id=raw.parse::<i64>().ok()?;
        (id.to_string()==raw).then_some(id)
    }).filter(|id|*id>0)
}

/// Historical coordinates are numeric. Converting a large integer to f64
/// must not silently round it, and missing/string coordinates are not zero.
fn exact_coordinate(value: &Value) -> Option<f64> {
    let n = value.as_f64().filter(|n| n.is_finite())?;
    if let Some(i) = value.as_i64() {
        if n as i128 != i as i128 { return None; }
    } else if let Some(i) = value.as_u64() {
        if n as u128 != i as u128 { return None; }
    }
    Some(n)
}

fn marker_coordinates(object: &Map<String, Value>) -> Option<(f64, f64)> {
    let (mut x, mut y) = (exact_coordinate(object.get("x")?)?, exact_coordinate(object.get("y")?)?);
    match object.get("coordinate_anchor") {
        Some(Value::String(s)) if s == "tip" => {},
        // The pre-tip format stored the upper-left corner of a 178×38 card.
        // An absent or empty anchor is the documented legacy representation.
        None => { x += 89.0; y += 19.0; },
        Some(Value::String(s)) if s.is_empty() => { x += 89.0; y += 19.0; },
        _ => return None,
    }
    (x.is_finite() && y.is_finite()).then_some((x,y))
}

fn marker_fields_readable(object: &Map<String, Value>) -> bool {
    object.get("id").and_then(Value::as_str).is_some_and(|id| !id.trim().is_empty())
        && marker_coordinates(object).is_some()
        && ["title", "kind", "color", "image_path"].iter().all(|key|
            object.get(*key).is_none_or(Value::is_string))
        && object.get("kind").and_then(Value::as_str).is_none_or(|kind|
            kind.is_empty() || MARKER_KINDS.iter().any(|(_, k)| *k == kind))
        && object.get("color").and_then(Value::as_str).is_none_or(|color|
            color.is_empty() || !normalize_color(color).is_empty())
        && object.get("world_object_id").is_none_or(|v| v.is_null() || marker_world_object_id(v).is_some())
}

fn marker_from_value(value: &Value) -> Option<MapMarker> {
    let object = value.as_object()?;
    if !marker_fields_readable(object) { return None; }
    let id = text_field(object, "id");
    let title = match text_field(object, "title") {
        raw if raw.is_empty() => "Метка".to_string(),
        raw => raw,
    };
    let (x,y) = marker_coordinates(object)?;
    Some(MapMarker {
        id,
        title,
        kind: normalize_kind(&text_field(object, "kind")),
        color: normalize_color(&text_field(object, "color")),
        image_path: text_field(object, "image_path"),
        world_object_id: object.get("world_object_id").and_then(marker_world_object_id),
        x,
        y,
    })
}

fn marker_to_value(marker: &MapMarker) -> Value {
    let mut value = json!({
        "id": marker.id,
        "title": marker.title,
        "kind": marker.kind,
        "color": marker.color,
        "image_path": marker.image_path,
        "coordinate_anchor": "tip",
        "x": marker.x,
        "y": marker.y,
    });
    // Do not change bytes of unlinked historical markers.
    if let Some(id) = marker.world_object_id { value["world_object_id"] = Value::from(id); }
    value
}

const WORKSPACE_KEYS: [&str; 4] = ["background_asset", "markers", "connections", "drawings"];

/// The editor rejects unsupported representations rather than overwriting them.
/// Keep this predicate shared between opening and the transactional save.
pub fn workspace_readable(raw: Option<&Value>) -> bool {
    let Some(raw) = raw else { return true; };
    if !raw.is_object()
        || !raw.get("background_asset").is_none_or(Value::is_string)
        || !["markers", "connections", "drawings"].iter().all(|key|
            raw.get(key).is_none_or(|v| v.as_array().is_some_and(|arr| arr.iter().all(Value::is_object))))
    { return false; }
    let mut ids = HashSet::new();
    raw.get("markers").and_then(Value::as_array).into_iter().flatten().all(|marker| {
        let Some(object) = marker.as_object() else { return false; };
        marker_fields_readable(object)
            && object.get("id").and_then(Value::as_str).is_some_and(|id| ids.insert(id))
    })
}

/// Serializes exactly the historical map Value, but directly borrows the raw
/// connection/stroke arrays and root extensions. Only editable marker fields
/// and their retained legacy extensions need a temporary Value.
struct WorkspaceView<'a> {
    map: &'a MapData,
    previous: Option<&'a Map<String, Value>>,
}

impl Serialize for WorkspaceView<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let old_markers: HashMap<_, _> = self.previous
            .and_then(|old| old.get("markers")).and_then(Value::as_array).into_iter().flatten()
            .filter_map(|m| Some((m.get("id")?.as_str()?, m.as_object()?))).collect();
        let mut markers = Vec::with_capacity(self.map.markers.len());
        for marker in &self.map.markers {
            let mut value = marker_to_value(marker);
            let fields = value.as_object_mut().expect("marker_to_value produces an object");
            if let Some(old) = old_markers.get(marker.id.as_str()) {
                for (key, value) in *old {
                    // A decoded world association is an editable known field, not
                    // an extension: removing it must never resurrect the old ID.
                    if key == "world_object_id" {
                        if marker.world_object_id.is_some() && marker_world_object_id(value) == marker.world_object_id {
                            fields.insert(key.clone(), value.clone());
                        } else if marker.world_object_id.is_none() && value.is_null() {
                            fields.insert(key.clone(), value.clone());
                        }
                    } else if !fields.contains_key(key) {
                        fields.insert(key.clone(),value.clone());
                    }
                }
            }
            markers.push(value);
        }
        // Preserve the original json! insertion order and extension order.
        let extra = self.previous.map_or(0, |old| old.keys().filter(|key| !WORKSPACE_KEYS.contains(&key.as_str())).count());
        let mut output = serializer.serialize_map(Some(WORKSPACE_KEYS.len() + extra))?;
        output.serialize_entry("background_asset", &self.map.background_asset)?;
        output.serialize_entry("markers", &markers)?;
        output.serialize_entry("connections", &self.map.connections)?;
        output.serialize_entry("drawings", &self.map.drawings)?;
        if let Some(old) = self.previous {
            for (key, value) in old {
                if !WORKSPACE_KEYS.contains(&key.as_str()) { output.serialize_entry(key, value)?; }
            }
        }
        output.end()
    }
}

/// Serialize only the changed drawing array, borrowing all unrelated fields
/// from the exact workspace read inside the verified SQLite transaction.
struct DrawingEditView<'a> {
    previous: &'a serde_json::Map<String,Value>,
    drawings: &'a [&'a Value],
}
impl serde::Serialize for DrawingEditView<'_> {
    fn serialize<S:serde::Serializer>(&self,serializer:S)->std::result::Result<S::Ok,S::Error>{
        use serde::ser::SerializeMap;
        let mut output=serializer.serialize_map(Some(self.previous.len()))?;
        for (key,value) in self.previous {
            if key=="drawings"{output.serialize_entry(key,self.drawings)?;}
            else{output.serialize_entry(key,value)?;}
        }
        output.end()
    }
}

impl MapData {
    fn validate_for_save(&self) -> Result<()> {
        let mut ids = HashSet::new();
        if self.markers.iter().any(|m| m.id.trim().is_empty() || !ids.insert(m.id.as_str())
            || !m.x.is_finite() || !m.y.is_finite()
            || !MARKER_KINDS.iter().any(|(_, k)| *k == m.kind)
            || (!m.color.is_empty() && normalize_color(&m.color).is_empty())
            || m.world_object_id.is_some_and(|id| id <= 0))
            || self.connections.iter().any(|v| !v.is_object())
            || self.drawings.iter().any(|v| !v.is_object())
        {
            return Err(crate::error::Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreMapUnknownDataFormat,"Данные карты имеют неизвестный формат",vec![])));
        }
        Ok(())
    }

    fn encode_preserving_legacy(&self, previous: Option<&Value>) -> Result<String> {
        if !workspace_readable(previous) {
            return Err(crate::error::Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreMapUnknownDataFormat,"Данные карты имеют неизвестный формат",vec![])));
        }
        self.validate_for_save()?;
        Ok(serde_json::to_string(&WorkspaceView { map:self, previous:previous.and_then(Value::as_object) })?)
    }

    /// Compare the old drawing records and write just the new drawing array.
    /// A competing drawing edit or changed file binding fails without dropping
    /// unknown records; unrelated marker/route/background fields are untouched.
    pub fn save_drawings_verified(&self,db:&ProjectDatabase,file_id:Option<i64>,drawings:&[&Value])->Result<()> {
        self.save_drawings_verified_snapshot(db,file_id,drawings).map(|_| ())
    }

    /// Return the exact pre-write and committed JSON, captured inside the
    /// transaction. The editor must never bless a racing post-commit read.
    pub fn save_drawings_verified_snapshot(&self,db:&ProjectDatabase,file_id:Option<i64>,drawings:&[&Value])->Result<(Option<String>,String)> {
        db.write_bound_map_workspace_encoded(file_id,file_id.is_none(),|previous,_|{
            let object=previous.and_then(Value::as_object).ok_or_else(||crate::error::Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreSourceMapUnavailable,"Исходная карта недоступна",vec![])))?;
            if !workspace_readable(previous) || object.get("drawings").and_then(Value::as_array).map(Vec::as_slice)!=Some(self.drawings.as_slice()) {
                return Err(crate::error::Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreMapDrawingChangedOtherWindow,"Рисунок карты изменился в другом окне. Откройте карту снова.",vec![])));
            }
            Ok(serde_json::to_string(&DrawingEditView{previous:object,drawings})?)
        })
    }

    /// Existing editor workspaces retain unknown legacy fields atomically.
    /// File-less atlases keep the existing legacy identity checks.
    pub fn save_preserving_legacy(&self, db: &ProjectDatabase, file_id: Option<i64>) -> Result<()> {
        db.write_bound_map_workspace_encoded(file_id, file_id.is_none(), |previous,_| {
            self.encode_preserving_legacy(previous)
        }).map(|_| ())
    }

    /// Ordinary whole-workspace edits may only replace the exact raw record
    /// loaded (or last committed) by this editor. Missing records compare
    /// distinctly from JSON null; any racing changes fail in this transaction.
    pub fn save_preserving_legacy_checked(&self, db: &ProjectDatabase, file_id: Option<i64>,
        expected: Option<&str>) -> Result<String> {
        db.write_bound_map_workspace_encoded(file_id,file_id.is_none(),|previous,raw|{
            if raw != expected {
                return Err(crate::error::Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreMapChangedOtherWindow,"Карта изменена в другом окне. Откройте её снова; изменения не сохранены.",vec![])));
            }
            self.encode_preserving_legacy(previous)
        }).map(|(_,committed)| committed)
    }

    /// Low-level projection of already validated JSON. Persisted callers must
    /// check workspace_readable first, or use load, to surface a format error.
    pub fn from_value(value: Option<Value>) -> MapData {
        let Some(Value::Object(object)) = value else {
            return MapData::default();
        };
        let array = |key: &str| object.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
        MapData {
            background_asset: text_field(&object, "background_asset"),
            markers: array("markers").iter().filter_map(marker_from_value).collect(),
            connections: array("connections").into_iter().filter(Value::is_object).collect(),
            drawings: array("drawings").into_iter().filter(Value::is_object).collect(),
        }
    }

    pub fn to_value(&self) -> Value {
        json!({
            "background_asset": self.background_asset,
            "markers": self.markers.iter().map(marker_to_value).collect::<Vec<_>>(),
            "connections": self.connections,
            "drawings": self.drawings,
        })
    }

    pub fn load(db: &ProjectDatabase) -> Result<MapData> {
        let raw = db.get_project_setting(&format!("{SETTING_KEY}{}", db.map_suffix()))?;
        if !workspace_readable(raw.as_ref()) {
            return Err(crate::error::Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreMapUnknownDataFormat,"Данные карты имеют неизвестный формат",vec![])));
        }
        Ok(MapData::from_value(raw))
    }

    pub fn save(&self, db: &ProjectDatabase) -> Result<()> {
        db.write_bound_map_workspace_encoded(None, false, |previous,_| self.encode_preserving_legacy(previous)).map(|_| ())
    }

    /// The editor's file identity and workspace setting are checked and written
    /// in the same SQLite transaction. A concurrent repoint/delete must not
    /// redirect a mutation into a stale workspace.
    pub fn save_for_file(&self, db: &ProjectDatabase, file_id: i64) -> Result<()> {
        db.write_bound_map_workspace_encoded(Some(file_id), false, |previous,_| self.encode_preserving_legacy(previous)).map(|_| ())
    }

    pub fn marker(&self, id: &str) -> Option<&MapMarker> {
        self.markers.iter().find(|m| m.id == id)
    }

    pub fn add_marker(&mut self, title: &str, kind: &str, x: f64, y: f64) -> String {
        let id = new_id();
        let title = title.trim();
        self.markers.push(MapMarker {
            id: id.clone(),
            title: if title.is_empty() { "Метка".to_string() } else { title.to_string() },
            kind: normalize_kind(kind),
            color: String::new(),
            image_path: String::new(),
            world_object_id: None,
            x,
            y,
        });
        id
    }

    /// All five existing marker kinds can refer to an existing World object.
    /// No new category/type is silently invented.
    pub fn add_world_marker(&mut self, title: &str, kind: &str, x: f64, y: f64, object_id: i64) -> Option<String> {
        if object_id <= 0 || !x.is_finite() || !y.is_finite()
            || !MARKER_KINDS.iter().any(|(_, k)| *k == kind) { return None; }
        let id = self.add_marker(title, kind, x, y);
        self.markers.last_mut().expect("new marker").world_object_id = Some(object_id);
        Some(id)
    }

    /// Удаляет метку и все связи, которые к ней ведут.
    pub fn remove_marker(&mut self, id: &str) -> bool {
        let before = self.markers.len();
        self.markers.retain(|m| m.id != id);
        self.connections.retain(|c| {
            c.get("source_id").and_then(Value::as_str) != Some(id)
                && c.get("target_id").and_then(Value::as_str) != Some(id)
        });
        self.markers.len() != before
    }

    pub fn move_marker(&mut self, id: &str, x: f64, y: f64) -> bool {
        match self.markers.iter_mut().find(|m| m.id == id) {
            Some(marker) => {
                marker.x = x;
                marker.y = y;
                true
            }
            None => false,
        }
    }

    pub fn rename_marker(&mut self, id: &str, title: &str) -> bool {
        let title = title.trim();
        if title.is_empty() {
            return false;
        }
        match self.markers.iter_mut().find(|m| m.id == id) {
            Some(marker) => {
                marker.title = title.to_string();
                true
            }
            None => false,
        }
    }

    /// Меняет тип метки, сохраняя её идентификатор, координаты и связи.
    pub fn set_marker_kind(&mut self, id: &str, kind: &str) -> bool {
        let Some(marker) = self.markers.iter_mut().find(|m| m.id == id) else {
            return false;
        };
        marker.kind = normalize_kind(kind);
        true
    }

    /// Устанавливает пользовательский цвет (#rrggbb); пустое значение сбрасывает цвет по типу.
    pub fn set_marker_color(&mut self, id: &str, color: &str) -> bool {
        let Some(marker) = self.markers.iter_mut().find(|m| m.id == id) else {
            return false;
        };
        let normalized = normalize_color(color);
        if !color.trim().is_empty() && normalized.is_empty() {
            return false;
        }
        marker.color = normalized;
        true
    }

    /// Устанавливает путь к изображению проекта либо очищает его.
    pub fn set_marker_image(&mut self, id: &str, asset_path: &str) -> bool {
        let Some(marker) = self.markers.iter_mut().find(|m| m.id == id) else {
            return false;
        };
        marker.image_path = asset_path.trim().to_string();
        true
    }

    /// Обновляет путь фонового изображения карты; пустое значение отключает фон.
    pub fn set_background_asset(&mut self, asset_path: &str) {
        self.background_asset = asset_path.trim().to_string();
    }

    /// Связь между двумя разными существующими метками; `None`, если нельзя.
    /// Цвет по умолчанию совпадает с Python MapWorkspace.
    pub fn add_connection(&mut self, source: &str, target: &str, title: &str) -> Option<String> {
        self.add_connection_with_metadata(source, target, title, "#4C91C7", None)
    }

    /// Создаёт связь с цветом и необязательной привязкой к объекту мира.
    pub fn add_connection_with_metadata(
        &mut self, source: &str, target: &str, title: &str,
        color: &str, world_object_id: Option<i64>,
    ) -> Option<String> {
        if source == target || self.marker(source).is_none() || self.marker(target).is_none() {
            return None;
        }
        let color = normalize_color(color);
        let id = new_id();
        self.connections.push(json!({
            "id": id,
            "source_id": source,
            "target_id": target,
            "title": title.trim(),
            "color": if color.is_empty() { "#4C91C7" } else { color.as_str() },
            "world_object_id": world_object_id,
        }));
        Some(id)
    }

    /// Возвращает запись связи по идентификатору.
    pub fn connection(&self, id: &str) -> Option<&Value> {
        self.connections.iter().find(|c| c.get("id").and_then(Value::as_str) == Some(id))
    }

    /// Переименовывает связь; пустая подпись возвращает маршрут без имени.
    pub fn rename_connection(&mut self, id: &str, title: &str) -> bool {
        let title = title.trim();
        let Some(connection) = self.connections.iter_mut().find(|c| c.get("id").and_then(Value::as_str) == Some(id)) else { return false; };
        if let Some(object) = connection.as_object_mut() {
            object.insert("title".to_string(), Value::String(title.to_string()));
            true
        } else { false }
    }

    /// Изменяет цвет связи, сохраняя остальные поля и неизвестные ключи.
    pub fn set_connection_color(&mut self, id: &str, color: &str) -> bool {
        let color = normalize_color(color);
        if color.is_empty() { return false; }
        let Some(connection) = self.connections.iter_mut().find(|c| c.get("id").and_then(Value::as_str) == Some(id)) else { return false; };
        if let Some(object) = connection.as_object_mut() {
            object.insert("color".to_string(), Value::String(color));
            true
        } else { false }
    }

    /// Привязывает связь к объекту мира либо снимает привязку.
    pub fn set_connection_world_object(&mut self, id: &str, world_object_id: Option<i64>) -> bool {
        let Some(connection) = self.connections.iter_mut().find(|c| c.get("id").and_then(Value::as_str) == Some(id)) else { return false; };
        if let Some(object) = connection.as_object_mut() {
            object.insert("world_object_id".to_string(), world_object_id.map(Value::from).unwrap_or(Value::Null));
            true
        } else { false }
    }

    /// Удаляет одну связь по её идентификатору.
    pub fn remove_connection(&mut self, id: &str) -> bool {
        let before = self.connections.len();
        self.connections.retain(|c| c.get("id").and_then(Value::as_str) != Some(id));
        self.connections.len() != before
    }

    /// Перенаправляет связь на другую существующую метку.
    pub fn retarget_connection(&mut self, id: &str, source: &str, target: &str) -> bool {
        if source == target || self.marker(source).is_none() || self.marker(target).is_none() { return false; }
        let Some(connection) = self.connections.iter_mut().find(|c| c.get("id").and_then(Value::as_str) == Some(id)) else { return false; };
        if let Some(object) = connection.as_object_mut() {
            object.insert("source_id".to_string(), Value::String(source.to_string()));
            object.insert("target_id".to_string(), Value::String(target.to_string()));
            true
        } else { false }
    }

    /// Возвращает все связи, в которых участвует указанная метка.
    pub fn connections_for_marker(&self, marker_id: &str) -> Vec<&Value> {
        self.connections.iter().filter(|c| {
            c.get("source_id").and_then(Value::as_str) == Some(marker_id)
                || c.get("target_id").and_then(Value::as_str) == Some(marker_id)
        }).collect()
    }

    /// Удаляет все связи, не затрагивая сами метки.
    pub fn clear_connections(&mut self) -> usize {
        let count = self.connections.len();
        self.connections.clear();
        count
    }

    pub fn add_drawing(&mut self, points: &[(f64, f64)]) {
        if points.is_empty() {
            return;
        }
        let points: Vec<[f64; 2]> = points.iter().map(|(x, y)| [*x, *y]).collect();
        self.drawings.push(json!({
            "points": points,
            "color": DRAWING_COLOR,
            "width": DRAWING_WIDTH,
        }));
    }

    /// Удаляет рисунок по индексу; возвращает false, если индекс вне диапазона.
    pub fn remove_drawing(&mut self, index: usize) -> bool {
        if index >= self.drawings.len() { return false; }
        self.drawings.remove(index);
        true
    }

    /// Заменяет коллекцию рисунков после проверки структуры точек.
    pub fn replace_drawings(&mut self, drawings: Vec<Value>) {
        self.drawings = drawings.into_iter().filter(|drawing| {
            drawing.get("points").and_then(Value::as_array).is_some_and(|points| !points.is_empty())
        }).collect();
    }

    /// Удаляет последний штрих; возвращает false, если рисунков нет.
    pub fn remove_last_drawing(&mut self) -> bool {
        self.drawings.pop().is_some()
    }

    pub fn clear_drawings(&mut self) {
        self.drawings.clear();
    }
}

/// Цвет штриха из сохранённой записи; некорректное значение заменяется на цвет Python по умолчанию.
pub fn drawing_color(drawing: &Value) -> String {
    drawing.get("color").and_then(Value::as_str)
        .filter(|value| value.len() == 7 && value.starts_with('#') && value[1..].chars().all(|c| c.is_ascii_hexdigit()))
        .unwrap_or(DRAWING_COLOR).to_string()
}

/// Толщина штриха из записи; защищает от NaN, бесконечности и непрактичных значений.
pub fn drawing_width(drawing: &Value) -> f64 {
    drawing.get("width").and_then(Value::as_f64)
        .filter(|width| width.is_finite() && *width > 0.0)
        .map(|width| width.clamp(0.5, 40.0))
        .unwrap_or(DRAWING_WIDTH)
}

/// Точки рисунка для отрисовки (битые точки пропускаются).
pub fn drawing_points(drawing: &Value) -> Vec<(f64, f64)> {
    drawing
        .get("points")
        .and_then(Value::as_array)
        .map(|points| {
            points
                .iter()
                .filter_map(|p| {
                    let a = p.as_array()?;
                    Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Идентификаторы меток, которые связывает связь.
pub fn connection_ends(connection: &Value) -> Option<(String, String)> {
    Some((
        connection.get("source_id")?.as_str()?.to_string(),
        connection.get("target_id")?.as_str()?.to_string(),
    ))
}

#[cfg(test)]
mod borrowed_workspace_tests {
    use super::*;

    // Historical editor algorithm, kept as an independent byte-level oracle.
    fn original(mut current: Value, previous: Option<&Value>) -> Value {
        let Some((new, old)) = current.as_object_mut().zip(previous.and_then(Value::as_object)) else { return current; };
        let old_markers: HashMap<_,_> = old.get("markers").and_then(Value::as_array).into_iter().flatten()
            .filter_map(|m| Some((m.get("id")?.as_str()?,m.as_object()?))).collect();
        if let Some(markers) = new.get_mut("markers").and_then(Value::as_array_mut) {
            for marker in markers {
                let Some(fields) = marker.as_object_mut() else { continue; };
                let Some(old_fields) = fields.get("id").and_then(Value::as_str).and_then(|id|old_markers.get(id)) else { continue; };
                for (key,value) in *old_fields { if !fields.contains_key(key) { fields.insert(key.clone(),value.clone()); } }
            }
        }
        for (key,value) in old { if !new.contains_key(key) { new.insert(key.clone(),value.clone()); } }
        current
    }

    #[test]
    fn borrowed_serialization_has_identical_bytes_for_legacy_order_and_pathological_values() {
        let mut map=MapData::default();
        map.background_asset="世界\\assets\n👩‍💻.png".into();
        let duplicate=map.add_marker("Метка \"один\"\nالعربية", "location", -0.0, f64::MAX);
        let removed=map.add_marker("Удалить", "event", 0., 1.);
        map.add_marker("Край", "character", f64::NAN, f64::NEG_INFINITY);
        map.add_connection(&duplicate,&removed,"Маршрут");
        map.add_drawing(&[(-0.,1.0),(f64::MIN_POSITIVE,2.0)]);
        map.connections[0]["z_extension"]=json!({"nested":[null,true,18446744073709551615u64,"\u{0000}\\\""],"a":-0.0});
        map.drawings[0]["other"]=json!({"z":1,"a":{"y":2,"b":3}});
        let mut old=map.to_value();
        old["markers"][0]["obsolete_extension"]=json!(true);
        let mut last_duplicate=old["markers"][0].clone();
        last_duplicate["obsolete_extension"]=json!(null);
        last_duplicate["second_extension"]=json!({"z":0,"x":[1,2.0]});
        last_duplicate["title"]=json!("must not overwrite new title");
        last_duplicate["coordinate_anchor"]=json!("legacy");
        old["markers"].as_array_mut().unwrap().push(last_duplicate);
        old["z_root_extension"]=json!({"b":1,"a":2,"z":null});
        old["a_root_extension"]=json!(["line\n\t",-0.0,18446744073709551615u64]);
        map.remove_marker(&removed);
        map.markers.push(map.markers[0].clone()); // historical duplicate current IDs receive same retained fields
        let raw=r#"{"future":{"z":1,"a":2,"z":3},"markers":[],"drawings":[],"connections":[],"future_2":[null,0,-0.0,1e-200]}"#;
        let parsed:Value=serde_json::from_str(raw).unwrap();
        for model in [&map,&MapData::default()] {
            for previous in [None,Some(&old),Some(&parsed),Some(&json!({})),Some(&json!({"markers":[],"background_asset":17,"top":true}))] {
                // This raw byte oracle exercises the serializer itself, including
                // invalid fixtures no longer accepted by the persistence guard.
                let expected=serde_json::to_string(&original(model.to_value(),previous)).unwrap();
                let actual=serde_json::to_string(&WorkspaceView{map:model,previous:previous.and_then(Value::as_object)}).unwrap();
                assert_eq!(actual,expected);
            }
        }
        assert!(!workspace_readable(Some(&old)));
        assert!(workspace_readable(Some(&parsed)));
        for unsupported in [json!(null),json!("broken"),json!([]),json!({"markers":42}),json!({"drawings":[null]}),json!({"connections":[[]]}),json!({"background_asset":17})] {
            assert!(!workspace_readable(Some(&unsupported)));
        }
    }
}
