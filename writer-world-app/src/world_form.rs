//! Styled object form using the existing canonical object fields and save gate.
//! The multiline widget state is presentation only, never a new stored schema.
use super::*;
use crate::i18n_catalog::{UiKey,t,localized_text,current_locale};
use iced::widget::text_editor;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug,Clone)]
pub(super) enum Field { Description, Typed(String) }
// Every loaded form has its own generation, even when the user returns to
// the same object ID. Do not advance it for ordinary typing or save, since
// more than one legitimate input may be queued from the same painted form.
static NEXT_FORM: AtomicU64 = AtomicU64::new(1);
pub(super) struct State {
    generation:u64,
    description:text_editor::Content,
    typed:HashMap<String,text_editor::Content>,
    history:HashMap<EditTarget,EditHistory>,
}
impl Default for State {
    fn default() -> Self {
        Self {generation:NEXT_FORM.fetch_add(1,Ordering::Relaxed),description:text_editor::Content::default(),typed:HashMap::new(),history:HashMap::new()}
    }
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(super) struct Scope { epoch:u64, id:Option<i64>, generation:u64 }
impl Scope {
    pub(super) fn capture(app:&App)->Self {
        Self{epoch:app.image_project_epoch,id:app.selected_object,generation:app.world_form.generation}
    }
    pub(super) fn current(self,app:&App)->bool {
        self==Self::capture(app) && self.id.is_some() && app.project.is_some()
            && app.object_window && app.object_rename.is_none()
            && app.object_form_original.as_ref().is_some_and(|o|Some(o.id)==self.id && Some(o.category_id)==app.selected_category)
    }
    pub(super) fn wrap(self,message:Message)->Message {
        Message::WorldFormScoped{scope:self,message:Box::new(message)}
    }
}

pub(super) const WIDTH:f32=530.;
fn content_exact(value:&str)->text_editor::Content{
    // CosmicText's input line iterator drops a terminal empty line. Add one
    // terminator only for such saved values; the logical editor lines then
    // preserve all authored trailing newlines, without using text()'s implicit one.
    if value.ends_with('\n'){text_editor::Content::with_text(&format!("{value}\n"))}
    else{text_editor::Content::with_text(value)}
}
fn text_exact(content:&text_editor::Content)->String{
    // Content::text adds an implicit trailing newline; use actual editor lines.
    content.lines().map(|line|line.to_string()).collect::<Vec<_>>().join("\n")
}
impl State {
    pub(super) fn set_description(&mut self,value:&str){
        if text_exact(&self.description)!=value{self.description=content_exact(value);}
    }
    pub(super) fn sync_typed(&mut self,values:&HashMap<String,String>){
        self.typed.retain(|key,_|values.contains_key(key));
        for (key,value) in values{
            let current=self.typed.entry(key.clone()).or_default();
            if text_exact(current)!=*value{*current=content_exact(value);}
        }
    }
    pub(super) fn edit_description(&mut self,action:text_editor::Action)->Option<String>{
        let edit=matches!(&action,text_editor::Action::Edit(_));self.description.perform(action);
        edit.then(||text_exact(&self.description))
    }
    pub(super) fn edit_typed(&mut self,key:&str,action:text_editor::Action)->Option<String>{
        let editor=self.typed.get_mut(key)?;
        let edit=matches!(&action,text_editor::Action::Edit(_));editor.perform(action);
        edit.then(||text_exact(editor))
    }
}
/// The focused Iced field owns ordinary editing shortcuts in any keyboard
/// layout. Native clipboard calls remain inside Iced's widget event, not the
/// application's manuscript clipboard subscription.
#[derive(Debug,Clone,PartialEq,Eq,Hash)]
pub(super) enum EditTarget { Name, Short, Description, Typed(String), Raw, CraftWanted, CraftBatch }

pub(super) fn keyboard_field<'a>(child:Element<'a,Message>,target:EditTarget)->Element<'a,Message>{
    world_clipped_control(Element::new(KeyboardField{child,target:Some(target),escape:None}))
}
/// Local non-World fields use the same focused native physical clipboard
/// keys, without claiming the World form's own undo history.
pub(super) fn local_clipboard_field<'a>(child:Element<'a,Message>)->Element<'a,Message>{
    Element::new(KeyboardField{child,target:None,escape:None})
}
pub(super) fn local_clipboard_field_with_escape<'a>(child:Element<'a,Message>,escape:Message)->Element<'a,Message>{
    Element::new(KeyboardField{child,target:None,escape:Some(Box::new(escape))})
}
pub(super) fn board_keyboard_field<'a>(child:Element<'a,Message>)->Element<'a,Message>{
    local_clipboard_field(child)
}
struct KeyboardField<'a>{child:Element<'a,Message>,target:Option<EditTarget>,escape:Option<Box<Message>>}
impl iced::advanced::Widget<Message,Theme,Renderer> for KeyboardField<'_>{
    fn tag(&self)->iced::advanced::widget::tree::Tag{self.child.as_widget().tag()}
    fn state(&self)->iced::advanced::widget::tree::State{self.child.as_widget().state()}
    fn children(&self)->Vec<iced::advanced::widget::Tree>{self.child.as_widget().children()}
    fn diff(&self,t:&mut iced::advanced::widget::Tree){self.child.as_widget().diff(t)}
    fn size(&self)->Size<Length>{self.child.as_widget().size()}
    fn size_hint(&self)->Size<Length>{self.child.as_widget().size_hint()}
    fn layout(&self,t:&mut iced::advanced::widget::Tree,r:&Renderer,l:&iced::advanced::layout::Limits)->iced::advanced::layout::Node{
        self.child.as_widget().layout(t,r,l)
    }
    fn operate(&self,t:&mut iced::advanced::widget::Tree,l:iced::advanced::Layout<'_>,r:&Renderer,o:&mut dyn iced::advanced::widget::Operation){
        self.child.as_widget().operate(t,l,r,o)
    }
    fn draw(&self,t:&iced::advanced::widget::Tree,r:&mut Renderer,theme:&Theme,style:&iced::advanced::renderer::Style,l:iced::advanced::Layout<'_>,c:mouse::Cursor,v:&Rectangle){
        self.child.as_widget().draw(t,r,theme,style,l,c,v)
    }
    fn mouse_interaction(&self,t:&iced::advanced::widget::Tree,l:iced::advanced::Layout<'_>,c:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{
        self.child.as_widget().mouse_interaction(t,l,c,v,r)
    }
    fn on_event(&mut self,t:&mut iced::advanced::widget::Tree,mut e:Event,l:iced::advanced::Layout<'_>,c:mouse::Cursor,r:&Renderer,
        clip:&mut dyn iced::advanced::Clipboard,shell:&mut iced::advanced::Shell<'_,Message>,v:&Rectangle)->event::Status{
        use iced::advanced::widget::{self,operation::Focusable};
        struct FocusProbe(bool);
        impl widget::Operation for FocusProbe{
            fn container(&mut self,_:Option<&widget::Id>,_:Rectangle,children:&mut dyn FnMut(&mut dyn widget::Operation)){children(self)}
            fn focusable(&mut self,state:&mut dyn Focusable,_:Option<&widget::Id>){self.0|=state.is_focused();}
        }
        let mut focus=FocusProbe(false);
        if matches!(&e,Event::Keyboard(keyboard::Event::KeyPressed{..}|keyboard::Event::KeyReleased{..})){
            self.child.as_widget().operate(t,l,r,&mut focus);
        }
        let mut local_clipboard_shortcut=false;
        if focus.0 {
            if matches!(&e,Event::Keyboard(keyboard::Event::KeyPressed{key:Key::Named(Named::Escape),..})){
                if let Some(message)=self.escape.as_ref(){
                    shell.publish((**message).clone());return event::Status::Captured;
                }
            }
            match &mut e{
                Event::Keyboard(keyboard::Event::KeyPressed{key,modified_key,physical_key,modifiers,text,..})
                    if (modifiers.command()||modifiers.control())&&!modifiers.alt()=>{
                    let latin=latin_from_physical(physical_key).or_else(||match key.as_ref(){
                        Key::Character("a")=>Some("a"),Key::Character("c")=>Some("c"),Key::Character("x")=>Some("x"),
                        Key::Character("v")=>Some("v"),Key::Character("z")=>Some("z"),Key::Character("y")=>Some("y"),_=>None,
                    });
                    if let (Some("z"|"y"),Some(target))=(latin,self.target.as_ref()){
                        shell.publish(Message::WorldFormHistory{target:target.clone(),redo:modifiers.shift()||latin==Some("y")});
                        return event::Status::Captured;
                    }
                    if let Some(latin @ ("a"|"c"|"x"|"v"))=latin{
                        local_clipboard_shortcut=true;
                        *key=Key::Character(latin.into());*modified_key=key.clone();*text=None;
                    }
                }
                Event::Keyboard(keyboard::Event::KeyReleased{key,..})=>{
                    // Iced 0.13 release supplies no physical key. Latin V
                    // or its Russian-layout М clears the native paste cache.
                    if matches!(key.as_ref(),Key::Character("v"|"V"|"м"|"М")){*key=Key::Character("v".into());}
                }
                _=>{}
            }
        }
        let status=self.child.as_widget_mut().on_event(t,e,l,c,r,clip,shell,v);
        // A no-op clipboard operation (empty clipboard/no selection) is
        // still owned by the focused card field, never by the canvas.
        if self.target.is_none()&&local_clipboard_shortcut{event::Status::Captured}else{status}
    }
    fn overlay<'b>(&'b mut self,t:&'b mut iced::advanced::widget::Tree,l:iced::advanced::Layout<'_>,r:&Renderer,tr:iced::Vector)
        ->Option<iced::advanced::overlay::Element<'b,Message,Theme,Renderer>>{
        self.child.as_widget_mut().overlay(t,l,r,tr)
    }
}
#[derive(Clone,Debug,PartialEq)]
pub(super) enum EditValue{
    Text(String),
    Typed{value:Option<Value>,shown:String},
    Raw{raw:String,shown:HashMap<String,String>},
}
impl EditValue{
    fn bytes(&self)->usize{
        match self{
            Self::Text(v)=>v.len(),
            Self::Typed{value,shown}=>value.as_ref().map_or(0,|v|v.to_string().len())+shown.len(),
            Self::Raw{raw,shown}=>raw.len()+shown.iter().map(|(k,v)|k.len()+v.len()).sum::<usize>(),
        }
    }
}
#[derive(Clone)]
struct EditStep{before:EditValue,after:EditValue}
impl EditStep{fn bytes(&self)->usize{self.before.bytes()+self.after.bytes()}}
#[derive(Default)]
struct EditHistory{undo:Vec<EditStep>,redo:Vec<EditStep>}
impl EditHistory{fn bytes(&self)->usize{self.undo.iter().chain(&self.redo).map(EditStep::bytes).sum()}}
const HISTORY_BYTES:usize=8*1024*1024;
const HISTORY_STEPS:usize=64;

pub(super) fn history_target(message:&Message)->Option<EditTarget>{
    match message{
        Message::ObjectNameInput(_)=>Some(EditTarget::Name),
        Message::ObjectShortInput(_)=>Some(EditTarget::Short),
        Message::ObjectDescInput(_)=>Some(EditTarget::Description),
        Message::ObjectTypedFieldInput{key,..}=>Some(EditTarget::Typed(key.clone())),
        Message::WorldFormEdit{field,action,..} if action.is_edit()=>Some(match field{
            Field::Description=>EditTarget::Description,Field::Typed(key)=>EditTarget::Typed(key.clone()),
        }),
        Message::ObjectExtraEdit(action) if action.is_edit()=>Some(EditTarget::Raw),
        Message::CraftWanted{..}=>Some(EditTarget::CraftWanted),
        Message::CraftBatch{..}=>Some(EditTarget::CraftBatch),
        _=>None,
    }
}
pub(super) fn snapshot(app:&App,target:&EditTarget)->Option<EditValue>{
    Some(match target{
        EditTarget::Name=>EditValue::Text(app.object_name.clone()),
        EditTarget::Short=>EditValue::Text(app.object_short.clone()),
        EditTarget::Description=>EditValue::Text(app.object_desc.clone()),
        EditTarget::CraftWanted=>EditValue::Text(app.world_crafting.wanted.clone()),
        EditTarget::CraftBatch=>EditValue::Text(app.world_crafting.per_batch.clone()),
        EditTarget::Raw=>EditValue::Raw{raw:text_exact(&app.object_extra_json),shown:app.object_typed_values.clone()},
        EditTarget::Typed(key)=>{
            let raw=serde_json::from_str::<Value>(&app.object_extra_json.text()).ok()?;
            EditValue::Typed{value:raw.as_object()?.get(key).cloned(),shown:app.object_typed_values.get(key)?.clone()}
        }
    })
}
impl State {
    fn invalidate_related(&mut self,target:&EditTarget){
        match target{
            EditTarget::Raw=>self.history.retain(|key,_|!matches!(key,EditTarget::Typed(_))),
            EditTarget::Typed(_)=>{self.history.remove(&EditTarget::Raw);}
            _=>{}
        }
    }
    pub(super) fn record(&mut self,target:EditTarget,before:EditValue,after:EditValue){
        if before==after{return;}
        self.invalidate_related(&target);
        let step=EditStep{before,after};
        // Bound memory without truncating authored text. Large documents still
        // edit/save normally; only their old undo history may be evicted.
        if step.bytes()>HISTORY_BYTES{self.history.remove(&target);return;}
        let total=self.history.values().map(EditHistory::bytes).sum::<usize>();
        if total.saturating_add(step.bytes())>HISTORY_BYTES{self.history.clear();}
        let history=self.history.entry(target).or_default();
        history.redo.clear();history.undo.push(step);
        if history.undo.len()>HISTORY_STEPS{history.undo.remove(0);}
    }
}
impl App{
    pub(super) fn apply_world_form_history(&mut self,target:EditTarget,redo:bool){
        if !Scope::capture(self).current(self){return;}
        let step=self.world_form.history.get(&target).and_then(|h|if redo{h.redo.last()}else{h.undo.last()}).cloned();
        let Some(step)=step else{return};
        let (expected,desired)=if redo{(&step.before,&step.after)}else{(&step.after,&step.before)};
        if snapshot(self,&target).as_ref()!=Some(expected){return;}
        let persisted=!matches!(target,EditTarget::CraftWanted|EditTarget::CraftBatch);
        match (&target,desired){
            (EditTarget::Name,EditValue::Text(value))=>self.object_name=value.clone(),
            (EditTarget::Short,EditValue::Text(value))=>self.object_short=value.clone(),
            (EditTarget::Description,EditValue::Text(value))=>{self.object_desc=value.clone();self.world_form.set_description(value);}
            (EditTarget::CraftWanted,EditValue::Text(value))=>self.world_crafting.wanted=value.clone(),
            (EditTarget::CraftBatch,EditValue::Text(value))=>self.world_crafting.per_batch=value.clone(),
            (EditTarget::Raw,EditValue::Raw{raw,shown})=>{
                self.object_extra_json=content_exact(raw);
                self.object_typed_values=shown.clone();
                self.world_form.sync_typed(shown);
            }
            (EditTarget::Typed(key),EditValue::Typed{value,shown})=>{
                let Ok(mut raw)=serde_json::from_str::<Value>(&self.object_extra_json.text())else{return};
                let Some(map)=raw.as_object_mut()else{return};
                if let Some(value)=value{map.insert(key.clone(),value.clone());}else{map.remove(key);}
                let Ok(raw)=serde_json::to_string(&raw)else{return};
                self.object_typed_values.insert(key.clone(),shown.clone());
                self.world_form.sync_typed(&self.object_typed_values);
                self.object_extra_json=content_exact(&raw);
            }
            _=>return,
        }
        self.world_form.invalidate_related(&target);
        if let Some(h)=self.world_form.history.get_mut(&target){
            if redo{h.redo.pop();h.undo.push(step);}else{h.undo.pop();h.redo.push(step);}
        }
        if persisted{self.object_dirty_since=Some(Instant::now());}
    }
}

/// Relative group labels; original stable keys and labels are never changed.
/// Display aliases only. Existing category names and JSON field keys are
/// identity-bearing project data and are never localized or rewritten.
pub(super) fn category_label(category:&Category)->&str {
    if !category.is_default {return &category.name;}
    match category.name.as_str(){
        "Персонажи"=>t(UiKey::WorldTreeBuiltinCharacters),
        "Локации"=>t(UiKey::WorldTreeBuiltinLocations),
        "Предметы"=>t(UiKey::WorldTreeBuiltinItems),
        "Организации"=>t(UiKey::WorldTreeBuiltinOrganizations),
        "Крафты"=>t(UiKey::WorldTreeBuiltinCrafts),
        _=>&category.name,
    }
}
/// A localized default can share its label with a custom authored category.
/// Use stable ID qualification only in that display collision, never as the
/// stored name or lookup key.
pub(super) fn category_display_collision(category:&Category,all:&[Category])->bool {
    let label=category_label(category);
    all.iter().filter(|c|category_label(c)==label).take(2).count()>1
}
pub(super) fn category_display(category:&Category,all:&[Category])->String {
    let label=category_label(category);
    if category_display_collision(category,all){format!("{label} · #{}",category.id)}else{label.to_owned()}
}
/// Localize only labels from our built-in typed schemas, not user-defined
/// field labels. The stable JSON key and fallback label remain untouched.
pub(super) fn field_label<'a>(key:&str,fallback:&'a str)->&'a str {
    match key {
        "appearance"=>t(UiKey::WorldTreeWorldFieldAppearance),
        "personality"=>t(UiKey::WorldTreeWorldFieldPersonality),
        "motivation"=>t(UiKey::WorldTreeWorldFieldMotivation),
        "biography"=>t(UiKey::WorldTreeWorldFieldBiography),
        "organizations"=>t(UiKey::WorldTreeWorldFieldOrganizations),
        "relationships"=>t(UiKey::WorldTreeWorldFieldRelationships),
        "participation"=>t(UiKey::WorldTreeWorldFieldParticipation),
        "geography"=>t(UiKey::WorldTreeWorldFieldGeography),
        "location_type"=>t(UiKey::WorldTreeWorldFieldLocationType),
        "atmosphere"=>t(UiKey::WorldTreeWorldFieldAtmosphere),
        "architecture"=>t(UiKey::WorldTreeWorldFieldArchitecture),
        "population"=>t(UiKey::WorldTreeWorldFieldPopulation),
        "points_of_interest"=>t(UiKey::WorldTreeWorldFieldPointsOfInterest),
        "resources"=>t(UiKey::WorldTreeWorldFieldResources),
        "connections"=>t(UiKey::WorldTreeWorldFieldConnections),
        "date"=>t(UiKey::WorldTreeWorldFieldDatePeriod),
        "place"=>t(UiKey::WorldTreeWorldFieldPlace),
        "participants"=>t(UiKey::WorldTreeWorldFieldParticipants),
        "causes"=>t(UiKey::WorldTreeWorldFieldCauses),
        "consequences"=>t(UiKey::WorldTreeWorldFieldConsequences),
        "related_events"=>t(UiKey::WorldTreeWorldFieldRelatedEvents),
        "item_type"=>t(UiKey::WorldTreeWorldFieldItemType),
        "rarity"=>t(UiKey::WorldTreeWorldFieldRarity),
        "properties"=>t(UiKey::WorldTreeWorldFieldProperties),
        "origin"=>t(UiKey::WorldTreeWorldFieldOrigin),
        "owner"=>t(UiKey::WorldTreeWorldFieldOwner),
        "related_items"=>t(UiKey::WorldTreeWorldFieldRelatedItems),
        "organization_type"=>t(UiKey::WorldTreeWorldFieldOrganizationType),
        "territory"=>t(UiKey::WorldTreeWorldFieldTerritory),
        "leadership"=>t(UiKey::WorldTreeWorldFieldLeadership),
        "departments"=>t(UiKey::WorldTreeWorldFieldDepartments),
        "groups"=>t(UiKey::WorldTreeWorldFieldGroups),
        "goals"=>t(UiKey::WorldTreeWorldFieldGoals),
        "result_name"=>t(UiKey::WorldTreeWorldFieldResult),
        "ingredients"=>t(UiKey::WorldTreeWorldFieldIngredients),
        "station"=>t(UiKey::WorldTreeWorldFieldStationPlace),
        "requirements"=>t(UiKey::WorldTreeWorldFieldUnlockRequirements),
        "craft_time"=>t(UiKey::WorldTreeWorldFieldCraftTime),
        _=>fallback,
    }
}
pub(super) fn form_font()->iced::Font {
    let locale=current_locale();
    #[cfg(target_os="windows")]
    let font=match locale{crate::i18n::Locale::ZhHans=>Some("Microsoft YaHei UI"),crate::i18n::Locale::Ja=>Some("Yu Gothic UI"),_=>None};
    #[cfg(not(target_os="windows"))]
    let font=match locale{crate::i18n::Locale::ZhHans=>Some("Noto Sans CJK SC"),crate::i18n::Locale::Ja=>Some("Noto Sans CJK JP"),_=>None};
    font.map_or(iced::Font::DEFAULT,iced::Font::with_name)
}

fn group(key:&str)->UiKey{
    match key {
        "appearance"|"personality"|"motivation"=>UiKey::WorldTreeWorldGroupPortraitPersonality,
        "biography"|"participation"=>UiKey::WorldTreeWorldGroupHistory,
        "geography"|"location_type"=>UiKey::WorldTreeWorldGroupTerrain,
        "atmosphere"|"architecture"|"population"|"points_of_interest"=>UiKey::WorldTreeWorldGroupLookAndLife,
        "date"|"place"=>UiKey::WorldTreeWorldGroupWhenWhere,
        "participants"|"causes"|"consequences"=>UiKey::WorldTreeWorldGroupEventParticipantsProgress,
        "item_type"|"rarity"|"properties"=>UiKey::WorldTreeWorldGroupAttributes,
        "origin"|"owner"|"related_items"=>UiKey::WorldTreeWorldGroupOriginConnections,
        "organization_type"|"territory"|"leadership"|"departments"|"groups"=>UiKey::WorldTreeWorldGroupStructure,
        "goals"=>UiKey::WorldTreeWorldGroupActivities,
        "result_name"|"ingredients"|"station"=>UiKey::WorldTreeWorldGroupRecipe,
        "requirements"|"craft_time"=>UiKey::WorldTreeWorldGroupCraftRequirements,
        "organizations"|"relationships"|"related_events"|"connections"|"resources"=>UiKey::WorldTreeWorldGroupResourcesConnections,
        _=>UiKey::WorldTreeWorldGroupAdditionalDetails,
    }
}
fn groups(schema:&'static[(&'static str,&'static str)])->Vec<(UiKey,Vec<(&'static str,&'static str)>)>{
    let mut result:Vec<(UiKey,Vec<(&str,&str)>)>=Vec::new();
    for &(key,label) in schema{
        let name=group(key);
        if let Some((_,fields))=result.iter_mut().find(|(heading,_)|*heading==name){fields.push((key,label));}
        else{result.push((name,vec![(key,label)]));}
    }
    result
}
fn narrative(key:&str)->bool{
    !matches!(key,"location_type"|"date"|"place"|"item_type"|"rarity"|"owner"|"organization_type"|"result_name"|"station"|"craft_time")
}
fn plain_json_field(raw:&str,key:&str)->bool{
    serde_json::from_str::<Value>(raw).ok().filter(Value::is_object)
        .is_some_and(|v|matches!(v.get(key),None|Some(Value::Null|Value::String(_))))
}
fn input_area_style(theme:&Theme,status:text_editor::Status)->text_editor::Style{
    let mut style=text_editor::default(theme,status);
    style.background=Background::Color(pal_bg());
    style.border=Border{color:if status==text_editor::Status::Focused{pal_accent_outline()}else{pal_border()},width:1.,radius:4.0.into()};
    style.value=pal_text();style.placeholder=pal_muted();style.selection=pal_accent();style
}
fn multiline<'a>(content:&'a text_editor::Content,placeholder:&'static str,height:f32,target:EditTarget,on_action:impl Fn(text_editor::Action)->Message+'a)->Element<'a,Message>{
    keyboard_field(text_editor(content).font(form_font()).placeholder(placeholder).height(Length::Fixed(height)).size(FONT_UI).padding(8)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph).style(input_area_style)
        .key_binding(|event| {
            if event.status==text_editor::Status::Focused && event.key==Key::Named(Named::Tab)
                && !event.modifiers.control()&&!event.modifiers.command()&&!event.modifiers.alt() {
                Some(text_editor::Binding::Custom(Message::WorldFormTab(event.modifiers.shift())))
            }else{text_editor::Binding::from_key_press(event)}
        }).on_action(on_action).into(),target)
}
fn labeled<'a>(label:&'static str,field:Element<'a,Message>)->Element<'a,Message>{
    iced::widget::column![localized_text(label).size(FONT_SMALL).color(pal_muted()),world_clipped_control(container(field).width(Length::Fill).clip(true).into())]
        .spacing(4).width(Length::Fill).into()
}
fn section<'a>(heading:&'static str,body:Column<'a,Message>)->Element<'a,Message>{
    container(iced::widget::column![localized_text(heading).size(FONT_UI+1.).color(pal_text())
        .font(iced::Font{weight:iced::font::Weight::Bold,..form_font()}),hline(),body].spacing(8))
        .padding(10).width(Length::Fill)
        .style(|_|container::Style{background:Some(Background::Color(pal_panel_alt())),border:Border{color:pal_border(),width:1.,radius:4.0.into()},..Default::default()})
        .into()
}

pub(super) fn body(app:&App)->Element<'_,Message>{
    let selected=app.categories.iter().find(|c|Some(c.id)==app.selected_category);
    let category=selected.map(|c|c.name.as_str()).unwrap_or("Мир");
    let displayed_category=selected.map(category_label).unwrap_or_else(||t(UiKey::WorldTreeWorld));
    let id=app.selected_object.unwrap_or_default();let epoch=app.image_project_epoch;
    let photo:Element<'_,Message>=app.object_images.get(&id).map_or_else(
        ||world_cards::image_placeholder(110.,124.),
        |handle|Image::new(handle.clone()).width(Length::Fixed(110.)).height(Length::Fixed(124.)).content_fit(iced::ContentFit::Contain).into());
    let preview=container(photo).center_x(Length::Fixed(118.)).center_y(Length::Fixed(132.))
        .style(|_|container::Style{background:Some(Background::Color(pal_bg())),border:Border{color:pal_border(),width:1.,radius:4.0.into()},..Default::default()});
    // Fixed portrait geometry is unchanged. The action can wrap to two
    // lines, so its label is never silently clipped by the 118px column.
    let photo_action=button(localized_text(t(UiKey::WorldTreeChangePhoto)).size(FONT_SMALL)
        .width(Length::Fill).align_x(iced::alignment::Horizontal::Center)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph))
        .width(Length::Fill).height(Length::Fixed(TOOL_BTN+10.)).padding([4,4])
        .style(ui_btn_style(false)).on_press(Message::WorldAction(WorldAction::PickImage));
    let photo_column=iced::widget::column![preview,tip(photo_action,t(UiKey::WorldTreeChangePhoto),tooltip::Position::Bottom)].spacing(6).width(Length::Fixed(118.));
    let identity=iced::widget::column![
        container(localized_text(displayed_category).size(FONT_SMALL).color(pal_muted())).width(Length::Fill).clip(true),
        labeled(t(UiKey::WorldTreeName),keyboard_field(text_input(t(UiKey::WorldTreeEnterObjectNameHint),&app.object_name).font(form_font()).padding([6.,8.]).style(input_style).on_input(Message::ObjectNameInput).width(Length::Fill).into(),EditTarget::Name)),
        labeled(t(UiKey::WorldTreeShortDescription),keyboard_field(text_input(t(UiKey::WorldTreeOneSentenceSummaryHint),&app.object_short).font(form_font()).id(text_input::Id::new("world-object-short")).padding([6.,8.]).style(input_style).on_input(Message::ObjectShortInput).width(Length::Fill).into(),EditTarget::Short)),
    ].spacing(8).width(Length::Fill);
    let mut form=iced::widget::column![
        section(t(UiKey::WorldTreeWorldGroupBasics),iced::widget::column![row![photo_column,identity].spacing(12).align_y(iced::Alignment::Start)]),
        section(t(UiKey::WorldTreeDescription),iced::widget::column![labeled(t(UiKey::WorldTreeFullDescription),multiline(&app.world_form.description,t(UiKey::WorldTreeDetailedDescriptionHint),112.,EditTarget::Description,move|action|Message::WorldFormEdit{epoch,id,field:Field::Description,action}))]),
    ].spacing(10);
    let raw=app.object_extra_json.text();
    for (heading,fields) in groups(world_typed_field_schema(category)) {
        let mut content=Column::new().spacing(10);
        for (key,label) in fields{
            let label=field_label(key,label);
            let value=app.object_typed_values.get(key).map(String::as_str).unwrap_or("");
            let editor:Element<'_,Message>=if narrative(key)&&plain_json_field(&raw,key) {
                if let Some(editor)=app.world_form.typed.get(key) {
                    multiline(editor,label,72.,EditTarget::Typed(key.into()),move|action|Message::WorldFormEdit{epoch,id,field:Field::Typed(key.into()),action})
                } else {
                    keyboard_field(text_input(label,value).font(form_font()).on_input(move|value|Message::ObjectTypedFieldInput{key:key.into(),value}).style(input_style).padding([6.,8.]).width(Length::Fill).into(),EditTarget::Typed(key.into()))
                }
            }else{
                keyboard_field(text_input(label,value).font(form_font()).on_input(move|value|Message::ObjectTypedFieldInput{key:key.into(),value})
                    .style(input_style).padding([6.,8.]).width(Length::Fill).into(),EditTarget::Typed(key.into()))
            };
            content=content.push(labeled(label,editor));
            if key=="ingredients" && world_crafting::structured_ingredients_pending(app){
                content=content.push(localized_text(t(UiKey::WorldTreeCraftIngredientsJsonRequired)).size(FONT_SMALL).color(pal_muted()).wrapping(iced::widget::text::Wrapping::WordOrGlyph));
            }
        }
        form=form.push(section(t(heading),content));
        if heading==UiKey::WorldTreeWorldGroupRecipe{
            form=form.push(section(t(UiKey::WorldTreeMaterialsCalculator),iced::widget::column![world_crafting::body(app)]));
        }
    }
    // Preserve raw custom fields and all original types. The technical editor
    // remains reachable in the same form but doesn't dominate primary fields.
    form=form.push(section(t(UiKey::WorldTreeWorldExtraData),iced::widget::column![
        localized_text(t(UiKey::WorldTreeCustomJsonFieldsHint)).size(FONT_SMALL).color(pal_muted()),
        multiline(&app.object_extra_json,"{}",100.,EditTarget::Raw,Message::ObjectExtraEdit),
    ].spacing(6)));
    let body:Element<'_,Message>=container(form).width(Length::Fill).id(iced::widget::container::Id::new("world-object-form")).into();
    let scope=Scope::capture(app);
    body.map(move|message|scope.wrap(message))
}

pub(super) fn tab(backward:bool)->Task<Message>{
    use iced::advanced::widget::{operate,operation};
    let scope=iced::widget::container::Id::new("world-object-form").into();
    if backward{operate(operation::scope(scope,operation::focusable::focus_previous()))}
    else{operate(operation::scope(scope,operation::focusable::focus_next()))}
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn all_schema_fields_grouped_once_and_names_unchanged(){
        for category in ["Персонажи","Локации","Предметы","Организации","События","Крафты","Другие"]{
            let schema=world_typed_field_schema(category);
            let actual:Vec<_>=groups(schema).into_iter().flat_map(|(_,fields)|fields).collect();
            assert_eq!(actual.len(),schema.len());
            for field in schema{assert_eq!(actual.iter().filter(|v|*v==field).count(),1);}
        }
    }
    #[test]
    fn exact_multiline_text_and_nontext_json_preservation(){
        let mut s=State::default();for v in ["","строка","строка\nвторая","строка\n","строка\n\n"]{
            s.set_description(v);assert_eq!(text_exact(&s.description),v);
        }
        assert!(plain_json_field(r#"{"geography":"горная"}"#,"geography"));
        assert!(plain_json_field("{}","geography"));
        assert!(!plain_json_field(r#"{"resources":["рудник"]}"#,"resources"));
    }
    #[test]
    fn actual_project_form_save_close_reopen_and_stale_edit() {
        let temp=tempfile::tempdir().unwrap();
        let path=temp.path().join("world-form.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        db.create_page("Глава",PageKind::Page,None).unwrap();
        let cat=db.list_categories().unwrap().into_iter().find(|c|c.name=="Локации").unwrap().id;
        let object=db.create_world_object(cat,"Башня рассвета").unwrap();
        let other=db.create_world_object(cat,"Другой объект").unwrap();
        let portrait=temp.path().join("portrait.png");image::RgbaImage::from_pixel(100,136,image::Rgba([52,112,173,255])).save(&portrait).unwrap();
        let stored=db.add_asset(&portrait).unwrap();
        let raw=r#"{"geography":"Горы","resources":["руда","вода"],"custom":{"number":7}}"#;
        db.update_world_object(object,&WorldObjectPatch{
            short_description:Some("Старинная башня".into()),description:Some("Первая строка\nВторая строка\n".into()),image_path:Some(stored.clone()),extra_json:Some(raw.into()),..Default::default()
        }).unwrap();
        crate::settings::with_test_file(temp.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
            let send=|app:&mut App,m|{let _=app.update(m);};
            send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,1500.,800.));app.open_path(path.clone());
            send(&mut app,Message::CategorySelect(cat));send(&mut app,Message::ObjectSelect(object));
            assert!(app.object_window&&app.selected_object==Some(object));
            assert_eq!(text_exact(&app.world_form.description),"Первая строка\nВторая строка\n");
            let epoch=app.image_project_epoch;
            send(&mut app,Message::WorldFormEdit{epoch,id:object,field:Field::Description,action:text_editor::Action::Move(text_editor::Motion::DocumentEnd)});
            send(&mut app,Message::WorldFormEdit{epoch,id:object,field:Field::Description,action:text_editor::Action::Edit(text_editor::Edit::Insert('Ж'))});
            assert_eq!(app.object_desc,"Первая строка\nВторая строка\nЖ");
            send(&mut app,Message::WorldFormEdit{epoch,id:object,field:Field::Typed("geography".into()),action:text_editor::Action::Move(text_editor::Motion::DocumentEnd)});
            send(&mut app,Message::WorldFormEdit{epoch,id:object,field:Field::Typed("geography".into()),action:text_editor::Action::Edit(text_editor::Edit::Enter)});
            send(&mut app,Message::WorldFormEdit{epoch,id:object,field:Field::Typed("geography".into()),action:text_editor::Action::Edit(text_editor::Edit::Insert('Ю'))});
            send(&mut app,Message::WorldAction(WorldAction::SaveObject));
            let saved=db.get_world_object(object).unwrap().unwrap();
            assert_eq!(saved.description,"Первая строка\nВторая строка\nЖ");
            let extra:Value=serde_json::from_str(&saved.extra_json).unwrap();assert_eq!(extra["geography"],"Горы\nЮ");assert_eq!(extra["resources"],json!(["руда","вода"]));assert_eq!(extra["custom"],json!({"number":7}));assert_eq!(saved.image_path,stored);
            send(&mut app,Message::ObjectWindowClose);assert!(!app.object_window);
            send(&mut app,Message::ObjectSelect(other));assert_eq!(app.selected_object,Some(other));
            send(&mut app,Message::WorldFormEdit{epoch,id:object,field:Field::Description,action:text_editor::Action::Edit(text_editor::Edit::Insert('X'))});
            assert_eq!(app.object_desc,"");
            send(&mut app,Message::ObjectSelect(object));assert_eq!(app.object_desc,saved.description);assert_eq!(app.object_typed_values["geography"],"Горы\nЮ");
            // Invalid custom data prevents verified close, keeping the draft.
            app.object_extra_json=text_editor::Content::with_text("{invalid");
            app.object_dirty_since=Some(Instant::now());send(&mut app,Message::ObjectWindowClose);assert!(app.object_window);
            assert_eq!(db.get_world_object(object).unwrap().unwrap(),saved);
            app.object_extra_json=text_editor::Content::with_text(&saved.extra_json);
            send(&mut app,Message::ObjectWindowClose);assert!(!app.object_window);
        });
    }

    #[test]
    fn painted_world_form_callbacks_cannot_touch_another_or_reopened_form() {
        use iced::advanced::{layout,widget::{self,Tree},Layout,Shell};
        let temp=tempfile::tempdir().unwrap();
        let create=|name:&str| {
            let path=temp.path().join(name);let db=ProjectDatabase::open(&path).unwrap();
            db.create_page("Глава",PageKind::Page,None).unwrap();
            let category=db.list_categories().unwrap().into_iter().find(|c|c.name=="Локации").unwrap().id;
            let first=db.create_world_object(category,"Башня").unwrap();
            let second=db.create_world_object(category,"Город").unwrap();
            (path,db,category,first,second)
        };
        let (path,db,category,a,b)=create("first.nw");
        let (other_path,other_db,other_category,other_a,_)=create("second.nw");
        assert_eq!(a,other_a,"fixture must reuse a persistent object ID across projects");
        let picture=temp.path().join("portrait.png");
        image::RgbaImage::from_pixel(8,8,image::Rgba([1,2,3,255])).save(&picture).unwrap();
        crate::settings::with_test_file(temp.path().join("settings.json"),|| {
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
            let send=|app:&mut App,m|{let _=app.update(m);};
            send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,1500.,800.));
            app.open_path(path);send(&mut app,Message::CategorySelect(category));send(&mut app,Message::ObjectSelect(a));
            let painted_scope=Scope::capture(&app);assert!(painted_scope.current(&app));
            // Focus the actual painted short-description input, then capture
            // its native Iced keyboard callback without dispatching it yet.
            let painted_input={
                let size=Size::new(1500.,800.);let mut el=app.main_view();
                let renderer=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                let mut tree=Tree::new(el.as_widget());let node=el.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(size,size));
                let mut focus=widget::operation::focusable::focus(text_input::Id::new("world-object-short").into());
                el.as_widget().operate(&mut tree,Layout::new(&node),&renderer,&mut focus);
                let mut messages=vec![];let mut clipboard=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
                let key=Key::Character("Ж".into());
                let event=Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(keyboard::key::Code::KeyA),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:Some("Ж".into())});
                assert_eq!(el.as_widget_mut().on_event(&mut tree,event,Layout::new(&node),mouse::Cursor::Unavailable,&renderer,&mut clipboard,&mut shell,&Rectangle::with_size(size)),iced::event::Status::Captured);
                drop(shell);
                messages.into_iter().find(|m|matches!(m,Message::WorldFormScoped{scope,message} if *scope==painted_scope&&matches!(message.as_ref(),Message::ObjectShortInput(value) if value=="Ж"))).expect("actual painted input callback")
            };
            send(&mut app,painted_input.clone());assert_eq!(app.object_short,"Ж");
            send(&mut app,painted_scope.wrap(Message::WorldAction(WorldAction::SaveObject)));
            let saved_a=db.get_world_object(a).unwrap().unwrap();assert_eq!(saved_a.short_description,"Ж");
            let late=[
                painted_input,
                painted_scope.wrap(Message::ObjectNameInput("НЕ ТОТ ОБЪЕКТ".into())),
                painted_scope.wrap(Message::ObjectTypedFieldInput{key:"location_type".into(),value:"Чужое поле".into()}),
                painted_scope.wrap(Message::ObjectExtraEdit(text_editor::Action::Edit(text_editor::Edit::Insert('X')))),
                painted_scope.wrap(Message::WorldFormEdit{epoch:app.image_project_epoch,id:a,field:Field::Description,action:text_editor::Action::Edit(text_editor::Edit::Insert('X'))}),
                painted_scope.wrap(Message::WorldAction(WorldAction::SaveObject)),
                painted_scope.wrap(Message::WorldAction(WorldAction::PickImage)),
                painted_scope.wrap(Message::ObjectWindowClose),
            ];
            // Start an image request for A; closing/reopening A must not
            // accept its stale native completion either.
            let retry=Message::WorldAction(WorldAction::PickImage);
            let request=app.begin_image_pick(&retry).unwrap();
            send(&mut app,Message::ObjectSelect(b));
            let scope_b=Scope::capture(&app);assert_ne!(painted_scope,scope_b);
            send(&mut app,scope_b.wrap(Message::ObjectShortInput("Черновик Б".into())));
            let original_b=db.get_world_object(b).unwrap().unwrap();
            let typed=app.object_typed_values.clone();let raw=app.object_extra_json.text();
            let writes=app.project.as_ref().unwrap().db.connection().query_row("SELECT total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();
            for m in &late {send(&mut app,m.clone());}
            assert_eq!(app.selected_object,Some(b));assert!(app.object_window);
            assert!(app.object_dirty_since.is_some());assert_eq!(app.object_name,original_b.name);assert_eq!(app.object_short,"Черновик Б");
            assert_eq!(app.object_typed_values,typed);assert_eq!(app.object_extra_json.text(),raw);assert_eq!(app.object_desc,original_b.description);
            assert_eq!(app.pending_image_pick.as_ref().map(|p|p.0),Some(request),"old photo callback did not replace pending request");
            assert_eq!(db.get_world_object(b).unwrap().unwrap(),original_b);
            assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("SELECT total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),writes);
            send(&mut app,scope_b.wrap(Message::WorldAction(WorldAction::SaveObject)));
            assert_eq!(db.get_world_object(b).unwrap().unwrap().short_description,"Черновик Б");
            // Same persistent A, new loaded generation; old signals cannot
            // edit the new form or save/close it, even within one project.
            send(&mut app,Message::ObjectSelect(a));assert_ne!(Scope::capture(&app),painted_scope);
            for m in &late {send(&mut app,m.clone());}
            send(&mut app,Message::ImagePicked(request,Box::new(retry),Some(picture)));
            assert!(app.object_window);assert!(app.object_dirty_since.is_none());assert_eq!(db.get_world_object(a).unwrap().unwrap(),saved_a);
            assert_eq!(app.object_name,saved_a.name);assert_eq!(app.object_short,saved_a.short_description);
            assert!(app.pending_image_pick.is_none());
            app.open_path(other_path);send(&mut app,Message::CategorySelect(other_category));send(&mut app,Message::ObjectSelect(other_a));
            let original_other=other_db.get_world_object(other_a).unwrap().unwrap();
            let writes=app.project.as_ref().unwrap().db.connection().query_row("SELECT total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();
            for m in &late {send(&mut app,m.clone());}
            assert!(app.object_window&&app.object_dirty_since.is_none());assert_eq!(app.object_short,original_other.short_description);assert_eq!(app.object_name,original_other.name);
            assert_eq!(other_db.get_world_object(other_a).unwrap().unwrap(),original_other);assert!(app.pending_image_pick.is_none());
            assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("SELECT total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),writes);
        });
    }

    #[test]
    fn form_rendered_footer_scroll_and_dpi() {
        use iced::advanced::{layout,renderer,widget::{self,Tree},Layout};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join("visual-form.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        db.create_page("Глава",PageKind::Page,None).unwrap();
        let cat=db.list_categories().unwrap().into_iter().find(|c|c.name=="Локации").unwrap().id;
        let object=db.create_world_object(cat,"Лунная библиотека").unwrap();
        db.update_world_object(object,&WorldObjectPatch{
            short_description:Some("Тихий архив на краю города".into()),description:Some("На крыше башни открыта обзорная галерея.\nСеверное окно выходит на реку.".into()),
            extra_json:Some(json!({"geography":"Крутой берег","location_type":"Город","atmosphere":"Спокойная","architecture":"Каменная башня","population":"Архивариусы","points_of_interest":"Старый маяк","resources":["книги","чернила"],"connections":"Северная тропа"}).to_string()),..Default::default()
        }).unwrap();drop(db);
        crate::settings::with_test_file(temp.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let send=|app:&mut App,m|{let _=app.update(m);};
            send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,1500.,800.));app.open_path(path);
            send(&mut app,Message::CategorySelect(cat));send(&mut app,Message::ObjectSelect(object));
            let rgba=[55u8,120,165,255].repeat(100*136);app.object_images.insert(object,ImageHandle::from_rgba(100,136,rgba));
            let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
            let mut element=app.main_view();let mut tree=Tree::new(element.as_widget());
            let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let n=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
            let theme=app.theme();let palette=theme.extended_palette();
            let measure=|r:&mut Renderer,tree:&Tree|{
                element.as_widget().draw(tree,r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&n),mouse::Cursor::Unavailable,&viewport);
            };
            measure(&mut r,&tree);
            let rect=app.float_metrics.borrow()[&FloatKind::Object].rect;
            assert!(rect.x>=0.&&rect.y>=0.&&rect.x+rect.width<=size.width&&rect.y+rect.height<=size.height);
            let Renderer::Secondary(mut skia)=r else{panic!()};
            let labels=|skia:&mut iced_tiny_skia::Renderer|{
                let mut out=vec![];
                for layer in skia.layers(){for item in &layer.text{for text in item.as_slice(){
                    let name=match text{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                    if let(Some(name),Some(bounds))=(name,text.visible_bounds()){out.push((name,bounds*item.transformation()));}
                }}}out
            };
            let first=labels(&mut skia);for label in ["Основное","Название","Краткое описание","Полное описание","Сохранить объект","Закрыть"]{
                let b=first.iter().find(|(t,_)|t==label).expect(label).1;assert!(b.y>=rect.y&&b.y+b.height<=rect.y+rect.height+1.);
            }
            let capture=|skia:&mut iced_tiny_skia::Renderer,stage:&str|{
                for dpi in [1.,1.25,2.]{
                    let(w,h)=((size.width*dpi)as u32,(size.height*dpi)as u32);
                    let mut pix=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
                    let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),dpi as f64);
                    skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
                    for p in pix.data_mut().chunks_exact_mut(4){p.swap(0,2);}
                    if let Some(dir)=std::env::var_os("WW_WORLD_FORM_FRAMES"){pix.save_png(PathBuf::from(dir).join(format!("{stage}-dpi{:03}.png",(dpi*100.)as u32))).unwrap();}
                }
            };
            capture(&mut skia,"location-top");
            // Scroll the actual body by its exact ID while footer stays fixed.
            struct ScrollEnd(widget::Id);
            impl widget::Operation for ScrollEnd{
                fn container(&mut self,_:Option<&widget::Id>,_:Rectangle,children:&mut dyn FnMut(&mut dyn widget::Operation)){children(self);}
                fn scrollable(&mut self,state:&mut dyn widget::operation::Scrollable,id:Option<&widget::Id>,_:Rectangle,_:Rectangle,_:iced::Vector){
                    if id==Some(&self.0){state.scroll_to(scrollable::AbsoluteOffset{x:0.,y:10000.});}
                }
            }
            let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            element.as_widget().operate(&mut tree,Layout::new(&n),&r,&mut ScrollEnd(scrollable::Id::new("world-object-scroll").into()));
            measure(&mut r,&tree);let Renderer::Secondary(mut skia)=r else{panic!()};
            let last=labels(&mut skia);
            assert!(last.iter().any(|(t,b)|t=="Дополнительные данные"&&b.y>=rect.y&&b.y<=rect.y+rect.height));
            let before=first.iter().find(|(t,_)|t=="Сохранить объект").unwrap().1;
            let after=last.iter().find(|(t,_)|t=="Сохранить объект").unwrap().1;
            assert_eq!(before,after,"save footer moved with scroll");
            capture(&mut skia,"location-bottom");
        });
    }

    #[test]
    fn actual_world_form_ru_shortcuts_mouse_selection_and_save_footer(){
        use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell,Clipboard,clipboard::Kind};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        #[derive(Default)]
        struct TestClipboard(Option<String>);
        impl Clipboard for TestClipboard{
            fn read(&self,_:Kind)->Option<String>{self.0.clone()}
            fn write(&mut self,_:Kind,value:String){self.0=Some(value)}
        }
        let temp=tempfile::tempdir().unwrap();
        let path=temp.path().join("keyboard-form.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let page=db.create_page("Глава",PageKind::Page,None).unwrap();
        let cat=db.list_categories().unwrap().into_iter().find(|c|c.name=="Локации").unwrap().id;
        let object=db.create_world_object(cat,"Объект").unwrap();
        db.update_world_object(object,&WorldObjectPatch{
            short_description:Some("Первый текст".into()),description:Some("Длинное описание".into()),
            extra_json:Some(r#"{"geography":"Север","unknown":[1,2]}"#.into()),..Default::default()
        }).unwrap();
        crate::settings::with_test_file(temp.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
            let send=|app:&mut App,m|{let _=app.update(m);};
            send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,1500.,800.));
            app.open_path(path);send(&mut app,Message::CategorySelect(cat));send(&mut app,Message::ObjectSelect(object));
            let scope=Scope::capture(&app);
            let manuscript=app.editor.document().to_html();
            let mut size=Size::new(1500.,800.);
            let mut tree=Tree::new(app.main_view().as_widget());
            let mut clipboard=TestClipboard::default();
            let label=|app:&App,tree:&mut Tree,size:Size,name:&str|{
                let mut el=app.main_view();tree.diff(el.as_widget());
                let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
                let theme=app.theme();let palette=theme.extended_palette();
                el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&Rectangle::with_size(size));
                let rect=app.float_metrics.borrow()[&FloatKind::Object].rect;
                let Renderer::Secondary(mut skia)=r else{panic!()};
                for layer in skia.layers().iter().rev(){for item in &layer.text{for t in item.as_slice(){
                    let actual=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                    if let(Some(actual),Some(bounds))=(actual,t.visible_bounds()){
                        let b=bounds*item.transformation();
                        if actual==name&&rect.contains(b.center()){return b;}
                    }
                }}}
                panic!("label {name:?} not visible in object form");
            };
            let dispatch=|app:&mut App,tree:&mut Tree,size:Size,clipboard:&mut TestClipboard,event:Event,cursor:mouse::Cursor|{
                let (status,messages)={
                    let mut el=app.main_view();tree.diff(el.as_widget());
                    let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                    let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
                    let mut out=vec![];let mut shell=Shell::new(&mut out);
                    let status=el.as_widget_mut().on_event(tree,event,Layout::new(&node),cursor,&r,clipboard,&mut shell,&Rectangle::with_size(size));
                    drop(shell);(status,out)
                };
                for m in messages.iter().cloned(){send(app,m);}
                (status,messages)
            };
            let mouse_event=|app:&mut App,tree:&mut Tree,size:Size,cb:&mut TestClipboard,at:Point,event:mouse::Event|{
                dispatch(app,tree,size,cb,Event::Mouse(event),mouse::Cursor::Available(at))
            };
            let key_event=|app:&mut App,tree:&mut Tree,size:Size,cb:&mut TestClipboard,code:keyboard::key::Code,letter:&str,mods:Modifiers|{
                let _=dispatch(app,tree,size,cb,Event::Keyboard(keyboard::Event::ModifiersChanged(mods)),mouse::Cursor::Unavailable);
                let key=Key::Character(letter.into());
                let (status,_)=dispatch(app,tree,size,cb,Event::Keyboard(keyboard::Event::KeyPressed{
                    key:key.clone(),modified_key:key.clone(),physical_key:keyboard::key::Physical::Code(code),
                    location:keyboard::Location::Standard,modifiers:mods,text:None
                }),mouse::Cursor::Unavailable);
                assert_eq!(status,event::Status::Captured,"native key {letter}");
                let _=dispatch(app,tree,size,cb,Event::Keyboard(keyboard::Event::KeyReleased{key,location:keyboard::Location::Standard,modifiers:mods}),mouse::Cursor::Unavailable);
            };
            use keyboard::key::Code;
            // Real mouse selection over the short description; the global
            // pointer subscription must not start a page drag from stale hover.
            let short_label=label(&app,&mut tree,size,"Первый текст");
            let a=Point::new(short_label.x,short_label.center().y);
            let b=Point::new(short_label.x+short_label.width+3.,short_label.center().y);
            app.hover_page=Some(page);
            let _=mouse_event(&mut app,&mut tree,size,&mut clipboard,a,mouse::Event::ButtonPressed(mouse::Button::Left));
            send(&mut app,Message::PointerDownIn(win));assert!(app.drag_page.is_none());
            let _=mouse_event(&mut app,&mut tree,size,&mut clipboard,b,mouse::Event::CursorMoved{position:b});
            let _=mouse_event(&mut app,&mut tree,size,&mut clipboard,b,mouse::Event::ButtonReleased(mouse::Button::Left));
            send(&mut app,Message::SplitEnd(win));
            key_event(&mut app,&mut tree,size,&mut clipboard,Code::KeyC,"с",Modifiers::CTRL);
            assert_eq!(clipboard.0.as_deref(),Some("Первый текст"),"mouse selection should copy exactly");
            // Ctrl+A/C/X/V by physical key in Russian layout, then undo/redo.
            key_event(&mut app,&mut tree,size,&mut clipboard,Code::KeyA,"ф",Modifiers::CTRL);
            key_event(&mut app,&mut tree,size,&mut clipboard,Code::KeyX,"ч",Modifiers::CTRL);
            assert_eq!(app.object_short,"");assert_eq!(clipboard.0.as_deref(),Some("Первый текст"));
            clipboard.0=Some("Новое".into());
            key_event(&mut app,&mut tree,size,&mut clipboard,Code::KeyV,"м",Modifiers::CTRL);
            assert_eq!(app.object_short,"Новое");
            key_event(&mut app,&mut tree,size,&mut clipboard,Code::KeyZ,"я",Modifiers::CTRL);
            assert_eq!(app.object_short,"");
            key_event(&mut app,&mut tree,size,&mut clipboard,Code::KeyY,"н",Modifiers::CTRL);
            assert_eq!(app.object_short,"Новое");
            // Focus the multiline description by a real click below its
            // independently measured field label.
            let desc=label(&app,&mut tree,size,"Полное описание");
            let at=Point::new(desc.x+15.,desc.y+desc.height+22.);
            let _=mouse_event(&mut app,&mut tree,size,&mut clipboard,at,mouse::Event::ButtonPressed(mouse::Button::Left));
            let _=mouse_event(&mut app,&mut tree,size,&mut clipboard,at,mouse::Event::ButtonReleased(mouse::Button::Left));
            key_event(&mut app,&mut tree,size,&mut clipboard,Code::KeyA,"ф",Modifiers::CTRL);
            key_event(&mut app,&mut tree,size,&mut clipboard,Code::KeyC,"с",Modifiers::CTRL);
            assert_eq!(clipboard.0.as_deref(),Some("Длинное описание"));
            key_event(&mut app,&mut tree,size,&mut clipboard,Code::KeyX,"ч",Modifiers::CTRL);
            assert_eq!(app.object_desc,"");
            clipboard.0=Some("Абзац\nСтрока".into());
            key_event(&mut app,&mut tree,size,&mut clipboard,Code::KeyV,"м",Modifiers::CTRL);
            assert_eq!(app.object_desc,"Абзац\nСтрока");
            key_event(&mut app,&mut tree,size,&mut clipboard,Code::KeyZ,"я",Modifiers::CTRL);
            assert_eq!(app.object_desc,"");
            key_event(&mut app,&mut tree,size,&mut clipboard,Code::KeyZ,"я",Modifiers::CTRL|Modifiers::SHIFT);
            assert_eq!(app.object_desc,"Абзац\nСтрока");
            // Even a late global subscription message cannot mutate the
            // hidden manuscript or select its content while the form is open.
            for c in ["a","x","v","z","y","b"]{send(&mut app,Message::Key(win,Key::Character(c.into()),Modifiers::CTRL,None));}
            assert_eq!(app.editor.document().to_html(),manuscript);
            assert!(app.pending_paste_pick.is_none());
            assert!(app.object_dirty_since.is_some());assert!(scope.current(&app));assert_eq!(db.get_world_object(object).unwrap().unwrap().short_description,"Первый текст");
            // Actual painted footer click, not a direct reducer message.
            // Reduced logical host validates layout under Windows scaling.
            size=Size::new(1500.,420.);send(&mut app,Message::WindowResized(win,size.width,size.height));
            let at=label(&app,&mut tree,size,"Сохранить объект").center();
            let (pressed,_)=mouse_event(&mut app,&mut tree,size,&mut clipboard,at,mouse::Event::ButtonPressed(mouse::Button::Left));
            assert_eq!(pressed,event::Status::Captured);send(&mut app,Message::PointerDownIn(win));
            let (released,msg)=mouse_event(&mut app,&mut tree,size,&mut clipboard,at,mouse::Event::ButtonReleased(mouse::Button::Left));
            assert_eq!(released,event::Status::Captured);
            assert!(msg.iter().any(|m|matches!(m,Message::WorldFormScoped{scope:s,message}if *s==scope&&matches!(&**message,Message::WorldAction(WorldAction::SaveObject)))),"Save button did not emit scoped SaveObject: {msg:?}");
            send(&mut app,Message::SplitEnd(win));
            let saved=db.get_world_object(object).unwrap().unwrap();
            assert_eq!(saved.short_description,"Новое");assert_eq!(saved.description,"Абзац\nСтрока");
            assert!(app.object_dirty_since.is_none()&&app.object_window&&scope.current(&app));
            assert_eq!(serde_json::from_str::<Value>(&saved.extra_json).unwrap()["unknown"],json!([1,2]));
            assert_eq!(app.editor.document().to_html(),manuscript);
        });
    }

    #[test]
    fn typed_history_restores_exact_json_types_and_other_fields(){
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join("history.nw");
        let db=ProjectDatabase::open(&path).unwrap();db.create_page("Глава",PageKind::Page,None).unwrap();
        let cat=db.list_categories().unwrap().into_iter().find(|c|c.name=="Локации").unwrap().id;
        let object=db.create_world_object(cat,"Объект").unwrap();
        db.update_world_object(object,&WorldObjectPatch{extra_json:Some(r#"{"geography":["A","B"],"location_type":"Город","unknown":true}"#.into()),..Default::default()}).unwrap();
        crate::settings::with_test_file(temp.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
            let send=|app:&mut App,m|{let _=app.update(m);};
            send(&mut app,Message::MainWindowOpened(win));app.open_path(path);
            send(&mut app,Message::CategorySelect(cat));send(&mut app,Message::ObjectSelect(object));
            let scope=Scope::capture(&app);
            send(&mut app,scope.wrap(Message::ObjectTypedFieldInput{key:"geography".into(),value:String::new()}));
            send(&mut app,scope.wrap(Message::ObjectTypedFieldInput{key:"location_type".into(),value:"Деревня".into()}));
            send(&mut app,scope.wrap(Message::WorldFormHistory{target:EditTarget::Typed("geography".into()),redo:false}));
            let raw:Value=serde_json::from_str(&app.object_extra_json.text()).unwrap();
            assert_eq!(raw["geography"],json!(["A","B"]));assert_eq!(raw["location_type"],"Деревня");assert_eq!(raw["unknown"],true);
            send(&mut app,scope.wrap(Message::WorldFormHistory{target:EditTarget::Typed("geography".into()),redo:true}));
            let raw:Value=serde_json::from_str(&app.object_extra_json.text()).unwrap();
            assert!(raw.get("geography").is_none());assert_eq!(raw["location_type"],"Деревня");
            send(&mut app,scope.wrap(Message::WorldAction(WorldAction::SaveObject)));
            send(&mut app,Message::ObjectWindowClose);send(&mut app,Message::ObjectSelect(object));
            assert!(!scope.current(&app));
            send(&mut app,scope.wrap(Message::WorldFormHistory{target:EditTarget::Typed("geography".into()),redo:false}));
            let saved:Value=serde_json::from_str(&db.get_world_object(object).unwrap().unwrap().extra_json).unwrap();
            assert!(saved.get("geography").is_none());assert_eq!(saved["unknown"],true);
        });
    }

    // Reproduce previously-open editor floats with a real World tile click
    // and runtime physical-key relay. Only a temporary fixture is ever used.
    fn overlapping_editor_float_fixture(which:FloatKind,check:impl FnOnce(&mut App,&ProjectDatabase,i64,i64,&mut iced::advanced::widget::Tree)){
        let temp=tempfile::tempdir().unwrap();
        let path=temp.path().join("World ownership.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let page=db.create_page("Глава",PageKind::Page,None).unwrap();
        db.update_page(page,&PagePatch{content:Some("<p>Охраняемый текст рукописи</p>".into()),..Default::default()}).unwrap();
        let cat=db.list_categories().unwrap().into_iter().find(|c|c.name=="Локации").unwrap().id;
        let object=db.create_world_object(cat,"Башня QA").unwrap();
        db.update_world_object(object,&WorldObjectPatch{short_description:Some("Старое описание".into()),..Default::default()}).unwrap();
        crate::settings::with_test_file(temp.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
            overlap_send(&mut app,Message::MainWindowOpened(win));overlap_send(&mut app,Message::WindowResized(win,1920.,900.));
            app.settings.detached_panels.clear();app.settings.detached_group_open=false;
            app.open_path(path);app.show_pages=true;app.show_world=true;
            overlap_send(&mut app,Message::CategorySelect(cat));
            app.editor.select_all();
            assert_eq!(app.editor.selected_text(),"Охраняемый текст рукописи");
            match which{
                FloatKind::Format=>overlap_send(&mut app,Message::FormatWindow(true)),
                FloatKind::Link=>{
                    overlap_send(&mut app,Message::Tool(Tool::InsertLink));
                    let request=app.link_float_origin.as_ref().unwrap().0;
                    overlap_send(&mut app,Message::LinkFloatInput(request,"https://example.invalid/draft".into()));
                }
                FloatKind::Table=>{
                    overlap_send(&mut app,Message::Tool(Tool::Table));
                    overlap_send(&mut app,Message::TableSize(5,7));
                }
                _=>unreachable!(),
            }
            assert!(app.float_kind_open(which));
            // Position the existing editor float where the World footer is
            // going to be. This is equivalent to dragging its title bar.
            app.object_window_pos=Some((360.,90.));
            match which{FloatKind::Format=>app.format_window_pos=Some((660.,690.)),
                FloatKind::Link=>app.link_window_pos=Some((660.,690.)),
                FloatKind::Table=>app.table_window_pos=Some((660.,690.)),_=>{}}
            let mut tree=iced::advanced::widget::Tree::new(app.main_view().as_widget());
            let tile=overlap_label(&app,&mut tree,"Башня QA",None);
            let mut clipboard=iced::advanced::clipboard::Null;
            let messages=overlap_click(&mut app,&mut tree,tile.center(),&mut clipboard);
            assert!(messages.iter().any(|m|matches!(m,Message::ObjectSelect(id)if *id==object)),"actual World tile: {messages:?}");
            assert!(app.object_window&&app.selected_object==Some(object));
            assert_eq!(app.editor.selected_text(),"Охраняемый текст рукописи");
            check(&mut app,&db,page,object,&mut tree);
        });
    }
    const OVERLAP_VIEW:Size=Size::new(1920.,900.);
    fn overlap_send(app:&mut App,m:Message){let _=app.update(m);}
    fn overlap_label(app:&App,tree:&mut iced::advanced::widget::Tree,name:&str,within:Option<FloatKind>)->Rectangle{
        use iced::advanced::{layout,renderer,Layout};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let el=app.main_view();tree.diff(el.as_widget());
        let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let node=el.as_widget().layout(tree,&r,&layout::Limits::new(OVERLAP_VIEW,OVERLAP_VIEW));
        let theme=app.theme();let palette=theme.extended_palette();
        el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&Rectangle::with_size(OVERLAP_VIEW));
        let rect=within.map(|kind|app.float_metrics.borrow()[&kind].rect);
        let Renderer::Secondary(mut skia)=r else{panic!()};
        for layer in skia.layers().iter().rev(){for item in &layer.text{for t in item.as_slice(){
            let actual=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
            if let(Some(actual),Some(bounds))=(actual,t.visible_bounds()){
                let b=bounds*item.transformation();
                if actual==name&&rect.is_none_or(|r|r.contains(b.center())){return b;}
            }
        }}}
        panic!("missing painted label {name:?}");
    }
    fn overlap_event(app:&mut App,tree:&mut iced::advanced::widget::Tree,event:Event,cursor:mouse::Cursor,clipboard:&mut dyn iced::advanced::Clipboard)->(event::Status,Vec<Message>){
        use iced::advanced::{layout,Layout,Shell};
        let (status,messages)={
            let mut el=app.main_view();tree.diff(el.as_widget());
            let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let node=el.as_widget().layout(tree,&r,&layout::Limits::new(OVERLAP_VIEW,OVERLAP_VIEW));
            let mut out=vec![];let mut shell=Shell::new(&mut out);
            let status=el.as_widget_mut().on_event(tree,event,Layout::new(&node),cursor,&r,clipboard,&mut shell,&Rectangle::with_size(OVERLAP_VIEW));
            drop(shell);(status,out)
        };
        for m in messages.iter().cloned(){overlap_send(app,m);}
        (status,messages)
    }
    fn overlap_click(app:&mut App,tree:&mut iced::advanced::widget::Tree,at:Point,clipboard:&mut dyn iced::advanced::Clipboard)->Vec<Message>{
        let win=app.main_window_id.unwrap();
        overlap_send(app,Message::PointerMoved{window_id:win,x:at.x,y:at.y});
        let (_,mut out)=overlap_event(app,tree,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),mouse::Cursor::Available(at),clipboard);
        overlap_send(app,Message::PointerDownIn(win));
        let (_,released)=overlap_event(app,tree,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),mouse::Cursor::Available(at),clipboard);
        out.extend(released);overlap_send(app,Message::SplitEnd(win));out
    }
    fn overlap_key(app:&mut App,tree:&mut iced::advanced::widget::Tree,key:Key,code:keyboard::key::Code,modifiers:Modifiers,text:Option<&str>)->event::Status{
        let win=app.main_window_id.unwrap();let mut clipboard=iced::advanced::clipboard::Null;
        let _=overlap_event(app,tree,Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)),mouse::Cursor::Unavailable,&mut clipboard);
        let event=Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key.clone(),physical_key:keyboard::key::Physical::Code(code),
            location:keyboard::Location::Standard,modifiers,text:text.map(Into::into)});
        let (status,_)=overlap_event(app,tree,event.clone(),mouse::Cursor::Unavailable,&mut clipboard);
        if let Some(message)=App::keyboard_message(&event,status,win){overlap_send(app,message);}
        let _=overlap_event(app,tree,Event::Keyboard(keyboard::Event::KeyReleased{key,location:keyboard::Location::Standard,modifiers}),mouse::Cursor::Unavailable,&mut clipboard);
        status
    }
    #[test]
    fn actual_world_form_with_existing_format_or_link_owns_unconsumed_physical_cut(){
        for kind in [FloatKind::Format,FloatKind::Link]{
            overlapping_editor_float_fixture(kind,|app,db,page,object,tree|{
                let original=app.editor.document().to_html();let selection=app.editor.selection_range();
                let original_row=db.get_page(page).unwrap().unwrap();
                // No field has focus yet. The physical Russian Ctrl+Ч is
                // ignored by widgets and legitimately delivered via runtime.
                let status=overlap_key(app,tree,Key::Character("ч".into()),keyboard::key::Code::KeyX,Modifiers::CTRL,None);
                assert_eq!(status,event::Status::Ignored,"fixture did not exercise the unconsumed key");
                assert_eq!(app.editor.document().to_html(),original,"hidden manuscript cut with World editor open over {kind:?}");
                assert_eq!(app.editor.selection_range(),selection);
                assert_eq!(db.get_page(page).unwrap().unwrap(),original_row);
                assert_eq!(db.get_world_object(object).unwrap().unwrap().short_description,"Старое описание");
                assert!(app.object_window);
                // Escape closes World, not a pre-existing nonmodal editor float.
                overlap_key(app,tree,Key::Named(Named::Escape),keyboard::key::Code::Escape,Modifiers::empty(),None);
                assert!(!app.object_window);
                assert!(app.float_kind_open(kind));
                if kind==FloatKind::Link{assert_eq!(app.link_input,"https://example.invalid/draft");}
            });
        }
    }
    #[test]
    fn actual_world_form_with_existing_table_owns_escape_and_preserves_draft(){
        overlapping_editor_float_fixture(FloatKind::Table,|app,_db,_page,_object,tree|{
            let original=app.editor.document().to_html();
            overlap_key(app,tree,Key::Named(Named::Escape),keyboard::key::Code::Escape,Modifiers::empty(),None);
            assert!(!app.object_window,"Escape did not close the active World form");
            assert!(app.table_window,"Escape discarded the suspended Table draft");
            assert_eq!(app.table_size,(5,7));
            assert_eq!(app.editor.document().to_html(),original);
        });
    }
    #[test]
    fn actual_world_form_save_footer_not_blocked_by_previous_format_float(){
        overlapping_editor_float_fixture(FloatKind::Format,|app,db,_page,object,tree|{
            let scope=Scope::capture(app);
            let mut clipboard=iced::advanced::clipboard::Null;
            let short=overlap_label(app,tree,"Старое описание",Some(FloatKind::Object));
            overlap_click(app,tree,short.center(),&mut clipboard);
            overlap_key(app,tree,Key::Character("ф".into()),keyboard::key::Code::KeyA,Modifiers::CTRL,None);
            overlap_key(app,tree,Key::Character("Ж".into()),keyboard::key::Code::KeyA,Modifiers::empty(),Some("Ж"));
            assert_eq!(app.object_short,"Ж");
            assert!(app.object_dirty_since.is_some());
            let at=overlap_label(app,tree,"Сохранить объект",Some(FloatKind::Object)).center();
            let events=overlap_click(app,tree,at,&mut clipboard);
            assert!(events.iter().any(|m|matches!(m,Message::WorldFormScoped{scope:s,message}if *s==scope&&matches!(&**message,Message::WorldAction(WorldAction::SaveObject)))),"Save footer covered by previously-open Format float: {events:?}");
            assert_eq!(db.get_world_object(object).unwrap().unwrap().short_description,"Ж");
            assert!(app.object_dirty_since.is_none()&&app.object_window);
            overlap_key(app,tree,Key::Named(Named::Escape),keyboard::key::Code::Escape,Modifiers::empty(),None);
            assert!(!app.object_window&&app.format_window);
        });
    }

    #[test]
    fn actual_world_form_rejects_queued_callbacks_from_suspended_editor_floats(){
        for kind in [FloatKind::Table,FloatKind::Link,FloatKind::Format]{
            overlapping_editor_float_fixture(kind,|app,db,page,_object,tree|{
                let original=app.editor.document().to_html();
                let selection=app.editor.selection_range();
                let row=db.get_page(page).unwrap().unwrap();
                let settings=db.get_project_setting("page_format").unwrap();
                let position=match kind{FloatKind::Table=>app.table_window_pos,FloatKind::Link=>app.link_window_pos,FloatKind::Format=>app.format_window_pos,_=>unreachable!()};
                assert!(!app.float_kind_open(kind),"suspended editor float is still visually open");
                // A stale header press/move and old painted controls must
                // neither move nor close/submit the suspended draft.
                overlap_send(app,Message::FloatGrab(kind));
                overlap_send(app,Message::FloatMove(Point::new(1.,1.)));
                assert!(app.float_drag.is_none());
                match kind {
                    FloatKind::Table=>{
                        let request=app.table_float_origin.as_ref().unwrap().0;
                        overlap_send(app,Message::TableSize(1,1));
                        overlap_send(app,Message::TableFloatInsert(request,1,1));
                        overlap_send(app,Message::TableWindowClose);
                        assert_eq!(app.table_size,(5,7));assert!(app.table_window);
                        assert_eq!(app.table_float_origin.as_ref().unwrap().0,request);
                        assert_eq!(app.table_window_pos,position);
                    }
                    FloatKind::Link=>{
                        let request=app.link_float_origin.as_ref().unwrap().0;
                        overlap_send(app,Message::LinkFloatInput(request,"https://stale.invalid/".into()));
                        overlap_send(app,Message::LinkFloatInsert(request));
                        overlap_send(app,Message::LinkFloatClose(request));
                        assert_eq!(app.link_input,"https://example.invalid/draft");assert!(app.link_open);
                        assert_eq!(app.link_float_origin.as_ref().unwrap().0,request);
                        assert_eq!(app.link_window_pos,position);
                    }
                    FloatKind::Format=>{
                        overlap_send(app,Message::PageFormat(2));
                        overlap_send(app,Message::FormatWindow(false));
                        assert!(app.format_window);assert_eq!(app.format_window_pos,position);
                    }
                    _=>unreachable!(),
                }
                assert_eq!(app.editor.document().to_html(),original);
                assert_eq!(app.editor.selection_range(),selection);
                assert_eq!(db.get_page(page).unwrap().unwrap(),row);
                assert_eq!(db.get_project_setting("page_format").unwrap(),settings);
                overlap_key(app,tree,Key::Named(Named::Escape),keyboard::key::Code::Escape,Modifiers::empty(),None);
                assert!(!app.object_window&&app.float_kind_open(kind));
            });
        }
    }

}
