//! Optional board-local user-defined fields. Separate from the specialized,
//! independent World snapshots in `board_fields`; a World reference is live.
//! Nothing here requires a table/schema migration or rewrites absent data.
use crate::board_fields::{MAX_FIELDS_BYTES, MAX_TEXT_BYTES};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;

/// The `board_` prefix is reserved for local fields even on atlas mirrors.
pub const KEY: &str = "board_adaptive_v1";
pub const MAX_SLOTS: usize = 64;
pub const MAX_LABEL_BYTES: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AdaptiveValue {
    Empty,
    Text { text: String },
    World { world_object_id: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdaptiveSlot {
    pub slot_id: u64,
    pub label: String,
    pub value: AdaptiveValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdaptiveFields {
    /// A removed ID is never reused, including when all slots are removed.
    pub next_slot_id: u64,
    pub slots: Vec<AdaptiveSlot>,
}

impl Default for AdaptiveFields {
    fn default() -> Self { Self { next_slot_id: 1, slots: Vec::new() } }
}

/// Semantic adaptive validation failure. Display retains the exact legacy
/// diagnostic for CLI, export, logs and other non-UI consumers; the GUI uses
/// the code for locale-specific presentation, never parses the wording.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum AdaptiveErrorCode {
    TooLarge,
    UnknownCardData,
    UnsupportedFields,
    PrepareFailed,
    InvalidFieldCount,
    InvalidField,
    InvalidText,
    InvalidWorldLink,
    FieldsChanged,
    SelectOrDragWorld,
    IdLimit,
    FieldMissing,
    ConfirmReplace,
    InvalidPosition,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct AdaptiveError(pub AdaptiveErrorCode);
impl AdaptiveError {
    pub const fn code(self)->AdaptiveErrorCode{self.0}
}
impl std::fmt::Display for AdaptiveError {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        use AdaptiveErrorCode::*;
        f.write_str(match self.0 {
            TooLarge => "Слишком большой объём данных карточки",
            UnknownCardData => "Неизвестный формат данных карточки. Исходные данные сохранены.",
            UnsupportedFields => "Неподдерживаемые пользовательские поля карточки. Исходные данные сохранены.",
            PrepareFailed => "Не удалось подготовить пользовательские поля",
            InvalidFieldCount => "Некорректное количество пользовательских полей карточки",
            InvalidField => "Некорректное пользовательское поле карточки",
            InvalidText => "Некорректный текст пользовательского поля",
            InvalidWorldLink => "Некорректная ссылка на объект мира",
            FieldsChanged => "Пользовательские поля изменились. Откройте карточку заново.",
            SelectOrDragWorld => "Сначала выберите или перетащите объект мира в поле",
            IdLimit => "Достигнут предел идентификаторов пользовательских полей",
            FieldMissing => "Пользовательское поле больше не существует",
            ConfirmReplace => "Подтвердите замену содержимого поля",
            InvalidPosition => "Некорректная позиция пользовательского поля",
        })
    }
}
impl std::error::Error for AdaptiveError {}
fn error(code:AdaptiveErrorCode)->AdaptiveError{AdaptiveError(code)}

fn valid_text(text: &str, max: usize) -> bool { text.len() <= max && !text.contains('\0') }
fn parse(raw: &str) -> Result<Map<String, Value>, AdaptiveError> {
    if raw.len() > MAX_FIELDS_BYTES { return Err(error(AdaptiveErrorCode::TooLarge)); }
    if raw.trim().is_empty() { return Ok(Map::new()); }
    serde_json::from_str::<Map<String, Value>>(raw).map_err(|_| error(AdaptiveErrorCode::UnknownCardData))
}

impl AdaptiveFields {
    pub fn read(raw: &str) -> Result<Self, AdaptiveError> {
        let map = parse(raw)?;
        let Some(value) = map.get(KEY) else { return Ok(Self::default()); };
        Self::from_value(value)
    }

    /// For callers which have already parsed the existing board extra JSON.
    pub fn from_value(value: &Value) -> Result<Self, AdaptiveError> {
        let fields: Self = serde_json::from_value(value.clone()).map_err(|_| error(AdaptiveErrorCode::UnsupportedFields))?;
        fields.validate()?;
        // Internally tagged enum unit variants can otherwise tolerate extra
        // members. Never accept a shape we would discard when re-encoding.
        if serde_json::to_value(&fields).ok().as_ref()!=Some(value) {
            return Err(error(AdaptiveErrorCode::UnsupportedFields));
        }
        Ok(fields)
    }

    pub fn write(&self, raw: &str) -> Result<String, AdaptiveError> {
        let old = Self::read(raw)?;
        self.validate()?;
        if old == *self { return Ok(raw.to_owned()); }
        let mut map = parse(raw)?;
        if *self == Self::default() { map.remove(KEY); }
        else { map.insert(KEY.into(), serde_json::to_value(self).map_err(|_| error(AdaptiveErrorCode::PrepareFailed))?); }
        let encoded = serde_json::to_string(&map).map_err(|_| error(AdaptiveErrorCode::PrepareFailed))?;
        if encoded.len() > MAX_FIELDS_BYTES { return Err(error(AdaptiveErrorCode::TooLarge)); }
        Ok(encoded)
    }

    pub fn validate(&self) -> Result<(), AdaptiveError> {
        if self.next_slot_id == 0 || self.slots.len() > MAX_SLOTS { return Err(error(AdaptiveErrorCode::InvalidFieldCount)); }
        let mut ids = HashSet::new();
        let mut bytes = 0usize;
        for slot in &self.slots {
            if slot.slot_id == 0 || slot.slot_id >= self.next_slot_id || !ids.insert(slot.slot_id) || !valid_text(&slot.label, MAX_LABEL_BYTES) {
                return Err(error(AdaptiveErrorCode::InvalidField));
            }
            bytes = bytes.saturating_add(slot.label.len());
            match &slot.value {
                AdaptiveValue::Empty => {},
                AdaptiveValue::Text { text } => {
                    if !valid_text(text, MAX_TEXT_BYTES) { return Err(error(AdaptiveErrorCode::InvalidText)); }
                    bytes = bytes.saturating_add(text.len());
                },
                AdaptiveValue::World { world_object_id } if *world_object_id > 0 => {},
                AdaptiveValue::World { .. } => return Err(error(AdaptiveErrorCode::InvalidWorldLink)),
            }
        }
        // Bound input even before conversion to JSON (escaping may add bytes).
        if bytes > MAX_FIELDS_BYTES || serde_json::to_vec(self).map_err(|_| error(AdaptiveErrorCode::PrepareFailed))?.len() > MAX_FIELDS_BYTES {
            return Err(error(AdaptiveErrorCode::TooLarge));
        }
        Ok(())
    }

    pub fn get(&self, slot_id: u64) -> Option<&AdaptiveSlot> {
        self.slots.iter().find(|row| row.slot_id == slot_id)
    }

    pub fn world_references(&self) -> impl Iterator<Item = (u64, i64)> + '_ {
        self.slots.iter().filter_map(|row| match row.value {
            AdaptiveValue::World { world_object_id } => Some((row.slot_id, world_object_id)),
            _ => None,
        })
    }

    /// Structured interoperable response: IDs are decimal strings, so a
    /// JavaScript consumer cannot round a 64-bit SQLite/slot identifier.
    /// Storage keeps the native integer model and raw extra_json paging.
    pub fn portable_value(&self) -> Value {
        serde_json::json!({"next_slot_id":self.next_slot_id.to_string(), "slots":self.slots.iter().map(|row|{
            let value=match &row.value {
                AdaptiveValue::Empty=>serde_json::json!({"kind":"empty"}),
                AdaptiveValue::Text{text}=>serde_json::json!({"kind":"text","text":text}),
                AdaptiveValue::World{world_object_id}=>serde_json::json!({"kind":"world","world_object_id":world_object_id.to_string()}),
            };
            serde_json::json!({"slot_id":row.slot_id.to_string(),"label":row.label,"value":value})
        }).collect::<Vec<_>>()})
    }

    /// Protect identity allocation and prevent generic drafts (including a
    /// combined title/content save) from adding or substituting live refs
    /// without an exact World source verification in the same transaction.
    pub fn verify_transition(&self, prior: &Self, authorized_world: Option<(u64, i64)>) -> Result<(), AdaptiveError> {
        self.validate()?;
        if self.next_slot_id < prior.next_slot_id || self.slots.iter().any(|row| row.slot_id < prior.next_slot_id && prior.get(row.slot_id).is_none()) {
            return Err(error(AdaptiveErrorCode::FieldsChanged));
        }
        for (slot_id, world_id) in self.world_references() {
            if prior.get(slot_id).is_some_and(|row| row.value == (AdaptiveValue::World { world_object_id: world_id })) || authorized_world == Some((slot_id, world_id)) { continue; }
            return Err(error(AdaptiveErrorCode::SelectOrDragWorld));
        }
        Ok(())
    }

    pub fn add_empty(&mut self, label: String) -> Result<u64, AdaptiveError> { self.add(label, AdaptiveValue::Empty) }
    pub fn add_text(&mut self, label: String, text: String) -> Result<u64, AdaptiveError> { self.add(label, AdaptiveValue::Text { text }) }

    pub(crate) fn add(&mut self, label: String, value: AdaptiveValue) -> Result<u64, AdaptiveError> {
        let mut draft = self.clone();
        let id = draft.next_slot_id;
        draft.next_slot_id = id.checked_add(1).ok_or_else(|| error(AdaptiveErrorCode::IdLimit))?;
        draft.slots.push(AdaptiveSlot { slot_id: id, label, value });
        draft.validate()?;
        *self = draft;
        Ok(id)
    }

    pub fn rename(&mut self, slot_id: u64, label: String) -> Result<(), AdaptiveError> {
        let mut draft = self.clone();
        let row = draft.slots.iter_mut().find(|r| r.slot_id == slot_id).ok_or_else(|| error(AdaptiveErrorCode::FieldMissing))?;
        row.label = label;
        draft.validate()?;
        *self = draft;
        Ok(())
    }

    /// Empty/text drafts can edit or clear existing content intentionally.
    pub fn set_text(&mut self, slot_id: u64, text: String) -> Result<(), AdaptiveError> { self.set(slot_id, AdaptiveValue::Text { text }, true) }
    pub fn clear(&mut self, slot_id: u64) -> Result<(), AdaptiveError> { self.set(slot_id, AdaptiveValue::Empty, true) }

    pub(crate) fn set(&mut self, slot_id: u64, value: AdaptiveValue, replace: bool) -> Result<(), AdaptiveError> {
        let mut draft = self.clone();
        let row = draft.slots.iter_mut().find(|r| r.slot_id == slot_id).ok_or_else(|| error(AdaptiveErrorCode::FieldMissing))?;
        if row.value == value { return Ok(()); }
        if row.value != AdaptiveValue::Empty && !replace { return Err(error(AdaptiveErrorCode::ConfirmReplace)); }
        row.value = value;
        draft.validate()?;
        *self = draft;
        Ok(())
    }

    pub fn remove(&mut self, slot_id: u64) -> Result<(), AdaptiveError> {
        let index = self.slots.iter().position(|r| r.slot_id == slot_id).ok_or_else(|| error(AdaptiveErrorCode::FieldMissing))?;
        self.slots.remove(index);
        Ok(())
    }

    /// Position in the final ordered list, without reassigning identity.
    pub fn move_to(&mut self, slot_id: u64, index: usize) -> Result<(), AdaptiveError> {
        let source = self.slots.iter().position(|r| r.slot_id == slot_id).ok_or_else(|| error(AdaptiveErrorCode::FieldMissing))?;
        if index >= self.slots.len() { return Err(error(AdaptiveErrorCode::InvalidPosition)); }
        let row = self.slots.remove(source);
        self.slots.insert(index, row);
        Ok(())
    }
}
