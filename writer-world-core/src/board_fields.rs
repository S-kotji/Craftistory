//! Versioned typed board data stored in the existing extra_json column.
//! A copied snapshot is independent of the World object's existence or future edits.
use crate::{models::WorldObject,error::{ValidationMessage,DiagnosticCode as C}};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fmt;
pub const KEY: &str = "ww_board_fields_v1";
/// Last explicit image edit on a linked atlas card; independent snapshots remain stored.
pub const LINKED_IMAGE_PREVIEW_KEY:&str="board_linked_image_preview";
pub const MAX_FIELDS_BYTES: usize = 1024 * 1024;
pub const MAX_TEXT_BYTES: usize = 256 * 1024;
pub const MAX_PARTICIPANTS: usize = 128;
pub const MAX_LINES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldsError(pub ValidationMessage);
impl fmt::Display for FieldsError { fn fmt(&self, f:&mut fmt::Formatter<'_>)->fmt::Result {f.write_str(&self.0)} }
impl std::error::Error for FieldsError {}
impl From<FieldsError> for ValidationMessage {fn from(error:FieldsError)->Self{error.0}}
fn error(code:C,message:&str)->FieldsError { FieldsError(ValidationMessage::localized(code,message,vec![])) }
fn parse(raw:&str)->Result<Map<String,Value>,FieldsError> {
    if raw.len()>MAX_FIELDS_BYTES {return Err(error(C::CoreCardDataTooLarge,"Слишком большой объём данных карточки"));}
    if raw.trim().is_empty(){return Ok(Map::new());}
    serde_json::from_str::<Map<String,Value>>(raw).map_err(|_|error(C::CoreUnknownCardDataFormat,"Неизвестный формат данных карточки. Исходные данные сохранены."))
}
fn text_ok(text:&str)->bool {text.len()<=MAX_TEXT_BYTES && !text.contains('\0')}
/// Accept only the app's two-component relative project asset spelling, from
/// Windows or Unix. Ownership and symlink checks are made by storage on copy.
pub fn local_asset_shape(path:&str)->bool {
    if path.is_empty(){return true;}
    if path.len()>1024 || path.contains(':') || path.contains('\0') {return false;}
    let parts:Vec<_>=path.split(|c| c=='/' || c=='\\').collect();
    parts.len()==2 && parts[0].ends_with("_assets")
        && parts[0]!="_assets" && !parts[1].is_empty() && parts[1]!="." && parts[1]!=".."
        && !parts.iter().any(|p|p.trim()!=*p)
}

#[derive(Debug,Clone,PartialEq,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct WorldSnapshot {
    pub kind:String, pub name:String, pub short_description:String,
    pub description:String, pub image_path:String, pub extra:Value,
}
impl Default for WorldSnapshot {
    fn default()->Self {Self{kind:String::new(),name:String::new(),short_description:String::new(),description:String::new(),image_path:String::new(),extra:Value::Object(Map::new())}}
}
impl WorldSnapshot {
    pub fn from_world(kind:&str,world:&WorldObject)->Result<Self,FieldsError>{
        // Extra data in old World objects can be malformed or non-object.
        // Store as a literal string if malformed, not as invented fields.
        if world.extra_json.len()>MAX_TEXT_BYTES{return Err(error(C::CoreWorldObjectDataTooLarge,"Слишком большие данные объекта мира"));}
        let extra=if world.extra_json.trim().is_empty(){Value::Object(Map::new())}
            else {serde_json::from_str(&world.extra_json).unwrap_or_else(|_|Value::String(world.extra_json.clone()))};
        let snapshot=Self{kind:kind.into(), name:world.name.clone(),short_description:world.short_description.clone(),
            description:world.description.clone(),image_path:world.image_path.clone(),extra};
        snapshot.validate()?;
        Ok(snapshot)
    }
    fn validate(&self)->Result<(),FieldsError>{
        if self.kind.is_empty() || self.kind.len()>64 || !text_ok(&self.name) || !text_ok(&self.short_description)
            || !text_ok(&self.description) || !local_asset_shape(&self.image_path)
            || self.extra.to_string().len()>MAX_TEXT_BYTES {return Err(error(C::CoreInvalidWorldObjectImageData,"Некорректные данные объекта мира или изображения"));}
        Ok(())
    }
}
#[derive(Debug,Clone,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Participant { pub id:u64, pub object:WorldSnapshot }
#[derive(Debug,Clone,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DialogueLine { pub speaker_id:u64, pub text:String }
#[derive(Debug,Clone,PartialEq,Default,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct BoardFields {
    pub dialogue_left:Vec<Participant>, pub dialogue_right:Vec<Participant>,
    pub dialogue_lines:Vec<DialogueLine>,
    pub scene_image:Option<WorldSnapshot>, pub scene_participants:Vec<Participant>,
    pub condition_context:Option<WorldSnapshot>, pub transition_from:Option<WorldSnapshot>,
    pub transition_to:Option<WorldSnapshot>, pub hub_context:Option<WorldSnapshot>,
    pub portrait:Option<WorldSnapshot>, pub location_image:Option<WorldSnapshot>,
    pub page_text:Option<String>,
    // Optional additive fields; old projects and prior exports without them
    // retain the exact former serialization.
    #[serde(skip_serializing_if="Option::is_none")]
    pub item_image:Option<WorldSnapshot>,
    #[serde(skip_serializing_if="Option::is_none")]
    pub organization_emblem:Option<WorldSnapshot>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardFieldTarget {
    DialogueLeft,DialogueRight,SceneImage,SceneParticipant,ConditionContext,
    TransitionFrom,TransitionTo,HubContext,Portrait,LocationImage,ItemImage,OrganizationEmblem,
}
impl BoardFieldTarget {
    pub fn accepts_image(self,card_type:&str)->bool {
        use BoardFieldTarget::*;
        match self {
            Portrait=>card_type=="character",
            LocationImage=>card_type=="location",
            ItemImage=>card_type=="item", OrganizationEmblem=>card_type=="organization",
            SceneImage=>card_type=="scene",
            ConditionContext=>card_type=="condition",
            TransitionFrom|TransitionTo=>matches!(card_type,"jump"|"transition"),
            HubContext=>card_type=="hub",
            DialogueLeft|DialogueRight|SceneParticipant=>false,
        }
    }
    pub fn accepts_kind(&self,kind:&str)->bool {
        use BoardFieldTarget::*;
        match self {
            DialogueLeft|DialogueRight|SceneParticipant|Portrait=>kind=="character",
            SceneImage=>matches!(kind,"location"|"event"),
            TransitionFrom|TransitionTo|LocationImage=>kind=="location",
            ItemImage=>kind=="item", OrganizationEmblem=>kind=="organization",
            ConditionContext|HubContext=>!kind.is_empty(),
        }
    }
    pub fn label(&self)->&'static str {
        use BoardFieldTarget::*;
        match self {
            DialogueLeft=>"Участник слева",DialogueRight=>"Участник справа",
            SceneImage=>"Изображение сцены",SceneParticipant=>"Участник сцены",
            ConditionContext=>"Объект проверки",TransitionFrom=>"Откуда",TransitionTo=>"Куда",
            HubContext=>"Контекст хаба",Portrait=>"Персонаж",LocationImage=>"Локация",
            ItemImage=>"Изображение предмета",OrganizationEmblem=>"Эмблема организации",
        }
    }
    pub fn accepts(self,card_type:&str,kind:&str)->bool {
        match self {
            Self::DialogueLeft|Self::DialogueRight=>card_type=="dialogue"&&kind=="character",
            Self::SceneParticipant=>card_type=="scene"&&kind=="character",
            Self::SceneImage=>card_type=="scene"&&matches!(kind,"location"|"event"),
            Self::ConditionContext=>card_type=="condition",
            Self::TransitionFrom|Self::TransitionTo=>matches!(card_type,"jump"|"transition")&&kind=="location",
            Self::HubContext=>card_type=="hub",
            Self::Portrait=>card_type=="character"&&kind=="character",
            Self::LocationImage=>card_type=="location"&&kind=="location",
            Self::ItemImage=>card_type=="item"&&kind=="item",
            Self::OrganizationEmblem=>card_type=="organization"&&kind=="organization",
        }
    }
}
impl BoardFields {
    /// Enumerate only rendered snapshot image references, not inert strings
    /// within a World's copied extra data.
    pub fn image_paths(&self)->impl Iterator<Item=&str> {
        self.dialogue_left.iter().chain(&self.dialogue_right).chain(&self.scene_participants)
            .map(|p|&p.object)
            .chain([&self.scene_image,&self.condition_context,&self.transition_from,&self.transition_to,&self.hub_context,&self.portrait,&self.location_image,&self.item_image,&self.organization_emblem].into_iter().flatten())
            .map(|s|s.image_path.as_str()).filter(|p|!p.is_empty())
    }
    pub fn target_image_path(&self,target:BoardFieldTarget)->Option<&str> {
        use BoardFieldTarget::*;
        let slot=match target {
            SceneImage=>&self.scene_image,ConditionContext=>&self.condition_context,
            TransitionFrom=>&self.transition_from,TransitionTo=>&self.transition_to,
            HubContext=>&self.hub_context,Portrait=>&self.portrait,LocationImage=>&self.location_image,
            ItemImage=>&self.item_image,OrganizationEmblem=>&self.organization_emblem,
            DialogueLeft|DialogueRight|SceneParticipant=>return None,
        };
        slot.as_ref().map(|s|s.image_path.as_str()).filter(|p|!p.is_empty())
    }
    pub fn target_has_image(&self,target:BoardFieldTarget)->bool {
        self.target_image_path(target).is_some()
    }
    /// Change the image only: existing copied name/description/extra remain
    /// authoritative. A new slot with no World object stores only the image.
    pub(crate) fn apply_image(&mut self,card_type:&str,target:BoardFieldTarget,path:&str,replace:bool)->Result<(),FieldsError>{
        if !target.accepts_image(card_type)||path.is_empty()||!local_asset_shape(path){
            return Err(error(C::CoreImageIncompatibleField,"Изображение не подходит для выбранного поля"));
        }
        let mut draft=self.clone();
        use BoardFieldTarget::*;
        let (slot,kind)=match target {
            SceneImage=>(&mut draft.scene_image,"location"),
            ConditionContext=>(&mut draft.condition_context,"image"),
            TransitionFrom=>(&mut draft.transition_from,"location"),
            TransitionTo=>(&mut draft.transition_to,"location"),
            HubContext=>(&mut draft.hub_context,"image"),
            Portrait=>(&mut draft.portrait,"character"),
            LocationImage=>(&mut draft.location_image,"location"),
            ItemImage=>(&mut draft.item_image,"item"),
            OrganizationEmblem=>(&mut draft.organization_emblem,"organization"),
            _=>unreachable!(),
        };
        if let Some(s)=slot.as_mut() {
            if s.image_path==path{return Ok(());}
            if !s.image_path.is_empty()&&!replace{return Err(error(C::CoreConfirmImageReplacement,"Подтвердите замену изображения."));}
            s.image_path=path.into();
        }else{
            *slot=Some(WorldSnapshot{kind:kind.into(),image_path:path.into(),..WorldSnapshot::default()});
        }
        draft.validate()?;
        *self=draft;
        Ok(())
    }
    pub fn target_is_occupied(&self,target:BoardFieldTarget)->bool {
        use BoardFieldTarget::*;
        match target {
            DialogueLeft|DialogueRight|SceneParticipant=>false,
            SceneImage=>self.scene_image.is_some(),ConditionContext=>self.condition_context.is_some(),
            TransitionFrom=>self.transition_from.is_some(),TransitionTo=>self.transition_to.is_some(),
            HubContext=>self.hub_context.is_some(),Portrait=>self.portrait.is_some(),LocationImage=>self.location_image.is_some(),
            ItemImage=>self.item_image.is_some(),OrganizationEmblem=>self.organization_emblem.is_some(),
        }
    }
    pub fn read(raw:&str)->Result<Self,FieldsError>{
        let map=parse(raw)?;
        let Some(value)=map.get(KEY) else {return Ok(Self::default());};
        let fields:Self=serde_json::from_value(value.clone()).map_err(|_|error(C::CoreUnsupportedCardFieldsOriginalPreserved,"Неподдерживаемые поля карточки. Исходные данные сохранены."))?;
        fields.validate()?;
        Ok(fields)
    }
    /// Preserve all keys outside our namespace. Unknown or invalid namespace
    /// data is protected instead of silently rewritten by a newer/older editor.
    pub fn write(&self,raw:&str)->Result<String,FieldsError>{
        let old=Self::read(raw)?;
        self.validate()?;
        if old==*self{return Ok(raw.to_owned());}
        let mut map=parse(raw)?;
        if *self==Self::default(){map.remove(KEY);} else {
            map.insert(KEY.into(),serde_json::to_value(self).map_err(|_|error(C::CoreCardFieldsPrepareFailed,"Не удалось подготовить поля карточки"))?);
        }
        let encoded=serde_json::to_string(&map).map_err(|_|error(C::CoreCardFieldsPrepareFailed,"Не удалось подготовить поля карточки"))?;
        if encoded.len()>MAX_FIELDS_BYTES{return Err(error(C::CoreCardDataTooLarge,"Слишком большой объём данных карточки"));}
        Ok(encoded)
    }
    pub fn validate(&self)->Result<(),FieldsError>{
        let dialogue_count=self.dialogue_left.len().saturating_add(self.dialogue_right.len());
        if dialogue_count>MAX_PARTICIPANTS || self.scene_participants.len()>MAX_PARTICIPANTS || self.dialogue_lines.len()>MAX_LINES{
            return Err(error(C::CoreCardParticipantLineLimit,"Достигнут предел участников или реплик карточки"));
        }
        let mut ids=HashSet::new();
        for p in self.dialogue_left.iter().chain(self.dialogue_right.iter()){
            p.object.validate()?;
            if p.id==0||!ids.insert(p.id)||p.object.kind!="character" {return Err(error(C::CoreInvalidDialogueParticipant,"Некорректный участник диалога"));}
        }
        for line in &self.dialogue_lines{
            if !ids.contains(&line.speaker_id)||!text_ok(&line.text){return Err(error(C::CoreInvalidDialogueLine,"Некорректная реплика"));}
        }
        for p in &self.scene_participants{
            p.object.validate()?;
            if p.id==0||!ids.insert(p.id)||p.object.kind!="character"{return Err(error(C::CoreInvalidSceneParticipant,"Некорректный участник сцены"));}
        }
        for s in [&self.scene_image,&self.condition_context,&self.transition_from,&self.transition_to,&self.hub_context,&self.portrait,&self.location_image,&self.item_image,&self.organization_emblem].into_iter().flatten(){s.validate()?;}
        if self.transition_from.as_ref().is_some_and(|s|s.kind!="location")||self.transition_to.as_ref().is_some_and(|s|s.kind!="location")
            ||self.portrait.as_ref().is_some_and(|s|s.kind!="character")||self.location_image.as_ref().is_some_and(|s|s.kind!="location")
            ||self.item_image.as_ref().is_some_and(|s|s.kind!="item")
            ||self.organization_emblem.as_ref().is_some_and(|s|s.kind!="organization")
            ||self.scene_image.as_ref().is_some_and(|s|!matches!(s.kind.as_str(),"location"|"event"))
            ||self.page_text.as_ref().is_some_and(|t|!text_ok(t)){return Err(error(C::CoreIncompatibleCardData,"Несовместимые данные карточки"));}
        Ok(())
    }
    pub fn apply_snapshot(&mut self,card_type:&str,target:BoardFieldTarget,snapshot:WorldSnapshot,replace:bool)->Result<(),FieldsError>{
        if !target.accepts(card_type,&snapshot.kind){return Err(error(C::CoreObjectTypeUnfitField,"Этот тип объекта не подходит для выбранного поля"));}
        snapshot.validate()?;
        let mut draft=self.clone();
        let id=draft.dialogue_left.iter().chain(&draft.dialogue_right).chain(&draft.scene_participants).map(|p|p.id).max().unwrap_or(0);
        use BoardFieldTarget::*;
        let list=match target {
            DialogueLeft=>Some(&mut draft.dialogue_left),DialogueRight=>Some(&mut draft.dialogue_right),
            SceneParticipant=>Some(&mut draft.scene_participants),_=>None,
        };
        if let Some(list)=list{
            if list.iter().any(|p|p.object==snapshot){return Ok(());}
            let id=id.checked_add(1).ok_or_else(||error(C::CoreParticipantIdLimit,"Предел ID участников"))?;
            list.push(Participant{id,object:snapshot});
        }else{
            let slot=match target {
                SceneImage=>&mut draft.scene_image, ConditionContext=>&mut draft.condition_context,
                TransitionFrom=>&mut draft.transition_from, TransitionTo=>&mut draft.transition_to,
                HubContext=>&mut draft.hub_context, Portrait=>&mut draft.portrait, LocationImage=>&mut draft.location_image,
                ItemImage=>&mut draft.item_image,OrganizationEmblem=>&mut draft.organization_emblem,
                _=>unreachable!(),
            };
            if slot.as_ref()==Some(&snapshot){return Ok(());}
            if slot.is_some()&&!replace{return Err(error(C::CoreFieldOccupiedConfirmReplacement,"Поле заполнено. Подтвердите замену."));}
            *slot=Some(snapshot);
        }
        draft.validate()?;
        *self=draft;
        Ok(())
    }
}
/// Decoding does not read a filesystem or import anything except plain text.
pub fn decode_page_text(bytes:&[u8])->Result<String,FieldsError>{
    if bytes.len()>MAX_TEXT_BYTES+3{return Err(error(C::CoreTextDocumentTooLarge,"Текстовый документ слишком большой"));}
    let body=bytes.strip_prefix(&[0xEF,0xBB,0xBF]).unwrap_or(bytes);
    let text=std::str::from_utf8(body).map_err(|_|error(C::CoreTextFileMustBeUtf8,"Текстовый файл должен быть в UTF-8"))?;
    if !text_ok(text){return Err(error(C::CoreInvalidTextDocument,"Некорректный текстовый документ"));}
    Ok(text.into())
}
