//! Board-local user-defined fields, using stable IDs and an exact form scope.
use super::*;
use writer_world_core::board_adaptive::{AdaptiveError,AdaptiveErrorCode,AdaptiveFields, AdaptiveValue, MAX_SLOTS};
use crate::i18n_catalog::{UiKey,t,f,localized_text};

pub(super) fn adaptive_error_key(code:AdaptiveErrorCode)->UiKey{
    use AdaptiveErrorCode::*;
    match code{
        TooLarge=>UiKey::AdaptiveTooLarge,
        UnknownCardData=>UiKey::AdaptiveUnknownCardData,
        UnsupportedFields=>UiKey::AdaptiveUnsupportedFields,
        PrepareFailed=>UiKey::AdaptivePrepareFailed,
        InvalidFieldCount=>UiKey::AdaptiveInvalidFieldCount,
        InvalidField=>UiKey::AdaptiveInvalidField,
        InvalidText=>UiKey::AdaptiveInvalidText,
        InvalidWorldLink=>UiKey::AdaptiveInvalidWorldLink,
        FieldsChanged=>UiKey::AdaptiveFieldsChanged,
        SelectOrDragWorld=>UiKey::AdaptiveSelectOrDragWorld,
        IdLimit=>UiKey::AdaptiveIdLimit,
        FieldMissing=>UiKey::AdaptiveFieldMissing,
        ConfirmReplace=>UiKey::AdaptiveConfirmReplace,
        InvalidPosition=>UiKey::AdaptiveInvalidPosition,
    }
}
pub(super) fn adaptive_error_text(error:AdaptiveError)->String { t(adaptive_error_key(error.code())).to_owned() }

#[derive(Clone,Copy)]
enum DraftNotice{Protected,Error(AdaptiveErrorCode)}
impl DraftNotice{
    fn text(self)->&'static str{t(match self{Self::Protected=>UiKey::AdaptiveUnknownFieldsProtected,Self::Error(code)=>adaptive_error_key(code)})}
}

/// Same compact button geometry as the old Russian controls; explicit
/// language/font shaping also makes CJK options render and measure correctly.
pub(super) fn adaptive_button(key:UiKey,message:Message)->button::Button<'static,Message>{
    button(localized_text(t(key)).size(FONT_UI)).height(Length::Fixed(TOOL_BTN)).padding([4,10])
        .style(ui_btn_style(false)).on_press(message)
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) struct Scope {
    form: board_dialogue_edit::Scope,
    revision:u64,
}
impl Scope {
    fn current(self,app:&App)->bool{
        self.form.current(app)&&!app.vars_open&&app.board_ux.field_picker.is_none()&&app.board_ux.adaptive_confirm.is_none()
            &&!app.float_kind_open(FloatKind::Object)
            &&app.card_edit.as_ref().is_some_and(|e|e.adaptive.scope(e)==self)
    }
}
#[derive(Clone,Debug)]
pub(super) enum Action {
    Add,
    Label(u64,String),
    Text(u64,text_editor::Action),
    Clear(u64),
    Remove(u64),
    Up(u64),
    Down(u64),
}

pub(super) struct Draft {
    pub fields:Option<AdaptiveFields>,
    pub initial:Option<AdaptiveFields>,
    revision:u64,
    editors:HashMap<u64,text_editor::Content>,
    notice:Option<DraftNotice>,
}
impl Draft {
    pub fn new(raw:&str)->Self{
        match AdaptiveFields::read(raw){
            Ok(fields)=>{
                let editors=fields.slots.iter().filter_map(|row| match &row.value {
                    AdaptiveValue::Empty=>Some((row.slot_id,text_editor::Content::new())),
                    AdaptiveValue::Text{text}=>Some((row.slot_id,board_dialogue_edit::authored_text_editor_content(text))),
                    AdaptiveValue::World{..}=>None,
                }).collect();
                Self{initial:Some(fields.clone()),fields:Some(fields),editors,revision:0,notice:None}
            }
            Err(_)=>Self{initial:None,fields:None,editors:HashMap::new(),revision:0,notice:Some(DraftNotice::Protected)}
        }
    }
    pub fn scope(&self,edit:&CardEdit)->Scope{Scope{form:edit.typed.scope(edit),revision:self.revision}}
    pub fn fingerprint(&self)->String{self.fields.as_ref().and_then(|f|serde_json::to_string(f).ok()).unwrap_or_default()}
    pub fn finish_save(&mut self,raw:&str){
        // Preserve the text editor caret/selection during a successful autosave.
        self.fields=AdaptiveFields::read(raw).ok();self.initial=self.fields.clone();
    }
    pub fn has_rows(&self)->bool{self.fields.as_ref().is_some_and(|f|!f.slots.is_empty())}
}

pub(super) fn scroll_id(edit:&CardEdit)->scrollable::Id {
    scrollable::Id::new(format!("board-properties-{}",edit.typed.request))
}
fn msg(scope:Scope,action:Action)->Message{Message::AdaptiveCardEdit{scope,action}}

impl App {
    pub(super) fn apply_adaptive_edit(&mut self,scope:Scope,action:Action)->Task<Message>{
        if !scope.current(self){return Task::none();}
        let Some(edit)=self.card_edit.as_mut()else{return Task::none();};
        let draft=&mut edit.adaptive;
        let Some(fields)=draft.fields.as_mut()else{return Task::none();};
        draft.notice=None;
        let mut structural=false;
        let mut added=false;
        let result=match action {
            Action::Add=>fields.add_empty(String::new()).map(|id|{
                draft.editors.insert(id,text_editor::Content::new());structural=true;added=true;
            }),
            Action::Label(id,label)=>fields.rename(id,label),
            Action::Text(id,action)=>{
                let Some(editor)=draft.editors.get_mut(&id)else{return Task::none();};
                let Some(slot)=fields.get(id)else{return Task::none();};
                if matches!(slot.value,AdaptiveValue::World{..}){return Task::none();}
                let before=board_dialogue_edit::plain_text(editor);
                editor.perform(action);
                let after=board_dialogue_edit::plain_text(editor);
                if before==after{Ok(())}else{
                    let result=if after.is_empty(){fields.clear(id)}else{fields.set_text(id,after)};
                    if result.is_err(){*editor=board_dialogue_edit::authored_text_editor_content(&before);}
                    result
                }
            }
            Action::Clear(id)=>fields.clear(id).map(|()|{
                draft.editors.insert(id,text_editor::Content::new());structural=true;
            }),
            Action::Remove(id)=>fields.remove(id).map(|()|{draft.editors.remove(&id);structural=true;}),
            Action::Up(id)|Action::Down(id)=>{
                if let Some(at)=fields.slots.iter().position(|row|row.slot_id==id){
                    let next=if matches!(action,Action::Up(_)){at.checked_sub(1)}else{(at+1<fields.slots.len()).then_some(at+1)};
                    match next{Some(next)=>fields.move_to(id,next).map(|()|structural=true),None=>Ok(())}
                }else{Ok(())}
            }
        };
        if let Err(error)=result{
            draft.notice=Some(DraftNotice::Error(error.code()));
            self.set_notice_label(crate::i18n_notice::Kind::General,adaptive_error_key(error.code()));
            return Task::none();
        }
        if structural {draft.revision=draft.revision.wrapping_add(1);}
        if added {scrollable::snap_to(scroll_id(edit),scrollable::RelativeOffset::END)}else{Task::none()}
    }

    pub(super) fn adaptive_add_button(&self,edit:&CardEdit)->button::Button<'static,Message>{
        let message=edit.adaptive.fields.as_ref().is_some_and(|f|f.slots.len()<MAX_SLOTS)
            .then(||msg(edit.adaptive.scope(edit),Action::Add));
        button(localized_text(t(UiKey::BoardAddField)).size(FONT_UI)).height(Length::Fixed(TOOL_BTN)).padding([4,10])
            .style(ui_btn_style(false)).on_press_maybe(message)
    }

    pub(super) fn adaptive_fields_panel<'a>(&'a self,edit:&'a CardEdit)->Option<Element<'a,Message>>{
        let draft=&edit.adaptive;
        let scope=draft.scope(edit);
        let mut panel=iced::widget::column![hline(),localized_text(t(UiKey::AdaptiveAdditionalFields)).size(FONT_SMALL).color(pal_muted())].spacing(6);
        if let Some(notice)=draft.notice{panel=panel.push(localized_text(notice.text()).size(FONT_SMALL).color(pal_muted()));}
        let Some(fields)=draft.fields.as_ref()else{return Some(panel.into());};
        if fields.slots.is_empty(){return draft.notice.is_some().then(||panel.into());}
        let world=&self.graph_adaptive_displays;
        for (index,slot) in fields.slots.iter().enumerate(){
            let id=slot.slot_id;
            let up=button(localized_text(t(UiKey::BoardMoveUp)).size(FONT_SMALL)).height(Length::Fixed(TOOL_BTN)).padding([4.,6.]).style(ui_btn_style(false))
                .on_press_maybe((index>0).then(||msg(scope,Action::Up(id))));
            let down=button(localized_text(t(UiKey::BoardMoveDown)).size(FONT_SMALL)).height(Length::Fixed(TOOL_BTN)).padding([4.,6.]).style(ui_btn_style(false))
                .on_press_maybe((index+1<fields.slots.len()).then(||msg(scope,Action::Down(id))));
            panel=panel.push(row![world_clipped_control(world_form::board_keyboard_field(text_input(t(UiKey::AdaptiveOptionalLabel),&slot.label)
                .font(board_cards::label_style(&slot.label,false,false).0).padding([6.5,8.0]).style(input_style).on_input(move|label|msg(scope,Action::Label(id,label))).width(Length::Fill).into())),
                up,down,button(toolbar_icon(ICON_CLOSE,false)).padding(3).style(ui_btn_style(false)).on_press(msg(scope,Action::Remove(id))),
            ].spacing(4).align_y(iced::Alignment::Center));
            match &slot.value{
                AdaptiveValue::World{world_object_id}=>{
                    let display=world.get(world_object_id).map(|o|format!("{} · {} #{}",o.name,world_form::category_label(&o.category),world_object_id))
                        .unwrap_or_else(||f(UiKey::AdaptiveObjectUnavailable,&[("world_object_id",&world_object_id.to_string())]));
                    panel=panel.push(row![localized_text(display).size(FONT_SMALL).width(Length::Fill).wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                        adaptive_button(UiKey::AdaptiveClear,msg(scope,Action::Clear(id)))].spacing(6).align_y(iced::Alignment::Center));
                }
                AdaptiveValue::Empty|AdaptiveValue::Text{..}=>{
                    if let Some(editor)=draft.editors.get(&id){
                        panel=panel.push(world_form::board_keyboard_field(text_editor(editor).font(board_cards::label_style(match &slot.value{AdaptiveValue::Text{text}=>text.as_str(),_=>""},false,false).0).height(Length::Fixed(62.))
                            .on_action(move|action|msg(scope,Action::Text(id,action))).into()));
                    }
                }
            }
            panel=panel.push(hline());
        }
        Some(panel.into())
    }
}

#[cfg(test)]
mod localization_tests{
    use super::*;
    use crate::i18n::Locale;
    use crate::i18n_catalog::{tr,format,with_locale};
    use iced::advanced::widget::Tree;
    use writer_world_core::board_adaptive::AdaptiveValue;
    const SIZE:Size=Size::new(1500.,800.);
    fn send(app:&mut App,m:Message){let _=app.update(m);}

    #[test]
    fn actual_adaptive_multilingual_canvas_form_and_confirmation_preserve_data(){
        let d=tempfile::tempdir().unwrap();
        crate::settings::with_test_file(d.path().join("adaptive-locale-settings.json"),||{
            let path=d.path().join("adaptive-locale.nw");let db=ProjectDatabase::open(&path).unwrap();
            db.create_page("Глава QA",PageKind::Page,None).unwrap();
            let space=db.create_space_file_verified(None).unwrap();
            let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
            let category=db.list_categories().unwrap().into_iter().find(|c|c.name=="Организации").unwrap();
            let authored="作者 Ω {p0}";let replacement="Nuevo {p1} 名前";
            let first=db.create_world_object(category.id,authored).unwrap();
            let other=db.create_world_object(category.id,replacement).unwrap();
            let card=db.create_board_card(board,"Герой","character",80.,50.).unwrap();
            let original=db.list_board_cards(board).unwrap()[0].clone();
            let source=db.get_world_object(first).unwrap().unwrap();
            let replacement_source=db.get_world_object(other).unwrap().unwrap();
            let linked=db.attach_world_to_board_adaptive_verified(space,&original,&source,&category,None,false).unwrap();
            let mut fields=AdaptiveFields::read(&linked.extra_json).unwrap();
            let empty=fields.add_empty(String::new()).unwrap();
            let text_id=fields.add_text(String::new(),"Literal {world_object_id} 漢字".into()).unwrap();
            let saved=db.save_board_adaptive_verified(space,&linked,&fields).unwrap();
            let original_rows=db.list_board_cards(board).unwrap();let original_world=db.list_world_objects(category.id).unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
            send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,SIZE.width,SIZE.height));
            app.settings.detached_panels.clear();app.settings.detached_group_open=false;
            app.open_path(path.clone());assert!(app.project.is_some(),"{}",app.status);send(&mut app,Message::TreeSelect(space));assert_eq!(app.board_file_drop_scope().unwrap().board,board);
            for locale in Locale::ALL{
                app.settings.language=locale;app.board_zoom=1.;app.graph_offset=(0.,0.);app.board_entry_fit_pending=None;
                let mut tree=Tree::empty();
                // The widget is created in the app locale, then painted after
                // that synchronous guard exits. Canvas must retain its locale.
                let labels=toolbar_dropdown::tests::format_labels(&app,&mut tree,SIZE);
                let prompt=tr(locale,UiKey::AdaptiveEmptyPrompt);
                assert!(labels.iter().any(|(label,_)|label==prompt),"missing actual adaptive canvas prompt {locale:?}: {labels:?}");
                assert!(labels.iter().any(|(label,_)|label==authored),"authored World name changed {locale:?}");
                assert!(labels.iter().any(|(label,_)|label=="Literal {world_object_id} 漢字"),"authored field text changed {locale:?}");
                let style=with_locale(locale,||board_cards::label_style(prompt,false,false));
                if matches!(locale,Locale::ZhHans|Locale::Ja){assert_eq!(style.1,iced::advanced::text::Shaping::Advanced);}
                let slot=board_adaptive_canvas::slot_bounds(&saved,empty).unwrap();
                assert!(with_locale(locale,||board_cards::label_width(prompt,11.,false))<=slot.width-14.,"adaptive canvas prompt exceeds slot {locale:?}");
                toolbar_dropdown::tests::frame(&app,&mut tree,SIZE,1.,&format!("adaptive-locale-{}-board",locale.code()));
                app.selected=Some(card);send(&mut app,Message::OpenCardEdit);
                let labels=toolbar_dropdown::tests::format_labels(&app,&mut tree,SIZE);
                let add=labels.iter().find(|(label,_)|label==tr(locale,UiKey::BoardAddField)).expect("localized add field button").1;
                assert!(add.x>=0.&&add.y>=0.&&add.x+add.width<=SIZE.width&&add.y+add.height<=SIZE.height);
                let origin=app.measured_float_origin(FloatKind::BoardCard);
                let scroll_at=Point::new(origin.0+465.,origin.1+140.);
                let (_,messages)=toolbar_dropdown::tests::event_at(&app,&mut tree,SIZE,scroll_at,
                    Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Lines{x:0.,y:-100.}}));
                for message in messages{send(&mut app,message);}
                let labels=toolbar_dropdown::tests::format_labels(&app,&mut tree,SIZE);
                assert!(labels.iter().any(|(label,_)|label==tr(locale,UiKey::AdaptiveOptionalLabel)),"localized optional label not rendered {locale:?}");
                toolbar_dropdown::tests::frame(&app,&mut tree,SIZE,1.,&format!("adaptive-locale-{}-form",locale.code()));
                send(&mut app,Message::CardEditCancel);assert!(app.card_edit.is_none());
                // Open the existing occupied-slot confirmation with the exact
                // saved source and target; no mutation until explicit choice.
                let scope=app.board_file_drop_scope().unwrap();
                with_locale(locale,||app.attach_adaptive_drop(scope,saved.clone(),replacement_source.clone(),category.clone(),board_adaptive_canvas::DropTarget::Slot(1))).unwrap();
                let incoming=format!("[#{}] {}",other,replacement);
                let expected=with_locale(locale,||format(locale,UiKey::AdaptiveReplaceQuestion,&[("p0",&incoming),("p1",world_form::category_label(&category))]).unwrap());
                let labels=toolbar_dropdown::tests::format_labels(&app,&mut tree,SIZE);
                assert!(labels.iter().any(|(label,_)|label==&expected),"localized confirmation/user name missing {locale:?}");
                let cancel=labels.iter().find(|(label,_)|label==tr(locale,UiKey::BoardCancel)).expect("localized cancel button").1.center();
                toolbar_dropdown::tests::frame(&app,&mut tree,SIZE,1.,&format!("adaptive-locale-{}-confirm",locale.code()));
                let messages=toolbar_dropdown::tests::click(&app,&mut tree,SIZE,cancel);
                assert!(messages.iter().any(|m|matches!(m,Message::AdaptiveDropConfirm{accept:false,..})),"native localized cancel must retain behavior {messages:?}");
                for message in messages{send(&mut app,message);}
                assert!(app.board_ux.adaptive_confirm.is_none());
                assert_eq!(db.list_board_cards(board).unwrap(),original_rows);
                assert_eq!(db.list_world_objects(category.id).unwrap(),original_world);
                let field=AdaptiveFields::read(&saved.extra_json).unwrap();
                assert_eq!(field.get(text_id).unwrap().value,AdaptiveValue::Text{text:"Literal {world_object_id} 漢字".into()});
                assert_eq!(field.get(empty).unwrap().value,AdaptiveValue::Empty);
            }
        });
    }

    #[test]
    fn adaptive_validation_projects_typed_codes_and_legacy_display_is_exact(){
        let mut fields=AdaptiveFields::default();let id=fields.add_empty(String::new()).unwrap();
        let error=fields.set_text(id,"bad\0text".into()).unwrap_err();
        assert_eq!(error.code(),AdaptiveErrorCode::InvalidText);
        assert_eq!(error.to_string(),tr(Locale::Ru,UiKey::AdaptiveInvalidText));
        for locale in Locale::ALL{
            assert_eq!(with_locale(locale,||adaptive_error_text(error)),tr(locale,UiKey::AdaptiveInvalidText));
            assert_eq!(fields.get(id).unwrap().value,AdaptiveValue::Empty);
        }
    }
}
