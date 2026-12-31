//! Dialogue and document controls bound to the exact open CardEdit draft.
//! A structure generation invalidates queued row callbacks after a move,
//! insertion or removal; participant selection always uses stable IDs.
use super::*;
use crate::i18n_catalog::{t,f,UiKey,localized_text};
use iced::widget::column;
use writer_world_core::board_fields::{BoardFields, BoardFieldTarget, DialogueLine, MAX_LINES, MAX_PARTICIPANTS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Scope {
    pub request: u64,
    pub epoch: u64,
    pub space: Option<i64>,
    pub card: i64,
    pub board: i64,
    pub revision: u64,
}
impl Scope {
    pub fn current(self,app:&App)->bool {
        app.image_project_epoch==self.epoch && app.active_space==self.space && app.graph_view
            && app.board_preview.is_none() && app.card_edit.as_ref().is_some_and(|edit|edit.typed.scope(edit)==self)
    }
}
#[derive(Clone, Debug)]
pub(super) enum Action {
    Title(String),
    Content(text_editor::Action),
    AddParticipant(BoardFieldTarget),
    RemoveParticipant(u64),
    RemoveSceneParticipant(u64),
    AddLine,
    Delete(usize),
    MoveUp(usize),
    MoveDown(usize),
    Speaker(usize,u64),
    Text(usize,text_editor::Action),
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Speaker {
    id:u64,
    label:String,
}
impl std::fmt::Display for Speaker {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {f.write_str(&self.label)}
}
pub(super) struct Draft {
    pub request:u64,
    revision:u64,
    pub fields:Option<BoardFields>,
    pub initial:Option<BoardFields>,
    error:Option<String>,
    notice:Option<String>,
    editors:Vec<text_editor::Content>,
}
impl Draft {
    pub fn new(request:u64,raw:&str)->Self {
        match BoardFields::read(raw) {
            Ok(fields)=>{
                let editors=fields.dialogue_lines.iter().map(|line|authored_text_editor_content(&line.text)).collect();
                Self{request,revision:0,initial:Some(fields.clone()),fields:Some(fields),error:None,notice:None,editors}
            }
            Err(error)=>Self{request,revision:0,initial:None,fields:None,error:Some(error.to_string()),notice:None,editors:Vec::new()},
        }
    }
    fn bump(&mut self){self.revision=self.revision.wrapping_add(1);}
    pub fn scope(&self,edit:&CardEdit)->Scope {
        Scope{request:self.request,epoch:edit.epoch,space:edit.space,card:edit.id,board:edit.original.board_id,revision:self.revision}
    }
    pub fn finish_save(&mut self,raw:&str){
        // No reconstruction of editors here: preserve editing caret/selection
        // during periodic autosave. Rebase only the typed payload.
        self.fields=BoardFields::read(raw).ok();
        self.initial=self.fields.clone();
    }
    pub fn fingerprint(&self)->String {
        self.fields.as_ref().and_then(|f|serde_json::to_string(f).ok()).unwrap_or_default()
    }
    fn speakers(&self)->Vec<Speaker>{
        let Some(fields)=&self.fields else{return vec![]};
        fields.dialogue_left.iter().map(|p|(p,t(UiKey::BoardLeft2)))
            .chain(fields.dialogue_right.iter().map(|p|(p,t(UiKey::BoardRight2))))
            .map(|(p,side)|Speaker{id:p.id,label:format!("{} · {} #{}",board_cards::clipped_label(&p.object.name,122.,FONT_SMALL,false),side,p.id)})
            .collect()
    }
}
/// Cosmic Text's line iterator treats a terminal line ending as the
/// delimiter of the previous row and does not add the last empty row.
/// Give prose editors a delimiter for that last row as well, so moving to
/// the end, inserting text, or deleting a line retains authored whitespace.
pub(super) fn authored_text_editor_content(text:&str)->text_editor::Content {
    match text.chars().last() {
        Some(ending @ ('\n'|'\r'))=>{
            let mut rows=String::with_capacity(text.len()+1);
            rows.push_str(text);
            rows.push(ending);
            text_editor::Content::with_text(&rows)
        }
        _=>text_editor::Content::with_text(text),
    }
}
/// Unlike Content::text(), no synthetic final newline is added. A real line
/// break and a legitimate trailing space in authored prose remain data.
pub(super) fn plain_text(content:&text_editor::Content)->String{
    let mut result=String::new();
    for (i,line) in content.lines().enumerate(){if i>0{result.push('\n');}result.push_str(&line);}
    result
}
/// Only the card kinds whose content is authored prose use exact text.
pub(super) fn preserves_card_prose(kind:&str)->bool {
    matches!(kind,"page"|"dialogue"|"scene"|"note")
}
pub(super) fn card_content_text(kind:&str,content:&text_editor::Content)->String {
    if preserves_card_prose(kind){plain_text(content)}else{content.text()}
}
/// Participant removal must identify the same stable ID used by the speaker
/// picker. Qualify only names that really collide in the painted list; keep
/// unique labels and card artwork unchanged. Retain the last word of a long
/// name when it fits with the ID, rather than lose the distinguishing surname.
fn participant_labels(participants:&[writer_world_core::board_fields::Participant],available:f32,size:f32)->Vec<String>{
    let shown:Vec<_>=participants.iter().map(|p|board_cards::clipped_label(&p.object.name,available,size,false)).collect();
    let width=|s:&str|board_cards::label_width(s,size,false);
    let mut qualify:Vec<_>=shown.iter().map(|name|shown.iter().filter(|n|*n==name).count()>1).collect();
    let labelled=|p:&writer_world_core::board_fields::Participant|{
        let suffix=format!(" #{}",p.id);
        let room=(available-width(&suffix)).max(0.);
        let prefix=board_cards::clipped_label(&p.object.name,room,size,false);
        let tail=p.object.name.split_whitespace().last().unwrap_or("");
        let compact=if prefix.ends_with('…') && !tail.is_empty() && tail.chars().take(65).count()<=64 && width(&format!("… {tail}"))<=room {
            let start=board_cards::clipped_label(&p.object.name,(room-width(&format!(" {tail}"))).max(0.),size,false);
            let candidate=format!("{start} {tail}");
            if width(&candidate)<=room {candidate}else{prefix}
        }else{prefix};
        let result=format!("{compact}{suffix}");
        if width(&result)<=available {result}else{format!("#{}",p.id)}
    };
    // Authored text can itself resemble an ID-qualified label. In that case
    // disambiguate the other row as well, never use display text as an ID.
    loop {
        let labels:Vec<_>=participants.iter().enumerate().map(|(i,p)|if qualify[i]{labelled(p)}else{shown[i].clone()}).collect();
        let mut changed=false;
        for (i,label) in labels.iter().enumerate(){
            if !qualify[i]&&labels.iter().filter(|other|*other==label).count()>1{qualify[i]=true;changed=true;}
        }
        if !changed{return labels;}
    }
}
fn participant_remove_hint(label:&str,participant:&writer_world_core::board_fields::Participant,scene:bool)->Element<'static,Message>{
    let action=if scene{t(UiKey::BoardRemoveSceneParticipant)}else{t(UiKey::BoardRemoveParticipant)};
    let hint=if label.ends_with(&format!(" #{}",participant.id))||label==format!("#{}",participant.id){
        format!("{action} #{}\n{}",participant.id,participant.object.name)
    }else{action.to_owned()};
    container(localized_text(hint).size(FONT_SMALL).wrapping(iced::widget::text::Wrapping::WordOrGlyph)).max_width(340.).into()
}
fn action_message(scope:Scope,action:Action)->Message { Message::BoardDialogueEdit{scope,action} }

impl App {
    pub(super) fn apply_board_dialogue_edit(&mut self,scope:Scope,action:Action){
        if !scope.current(self){return;}
        let Some(edit)=self.card_edit.as_mut() else {return};
        if !matches!(edit.original.card_type.as_str(),"dialogue"|"page"|"scene"){return;}
        match action {
            Action::Title(value)=>{edit.title=value;return;}
            Action::Content(action)=>{edit.content.perform(action);return;}
            Action::AddParticipant(target)=>{
                let allowed=(edit.original.card_type=="dialogue" &&
                    matches!(target,BoardFieldTarget::DialogueLeft|BoardFieldTarget::DialogueRight))
                    || (edit.original.card_type=="scene" && target==BoardFieldTarget::SceneParticipant);
                if edit.typed.fields.is_some() && allowed {
                    self.open_board_field_picker(scope.card,target);
                }
                return;
            }
            Action::RemoveSceneParticipant(id)=>{
                if edit.original.card_type=="scene" {
                    let typed=&mut edit.typed;
                    if let Some(fields)=typed.fields.as_mut(){
                        let before=fields.scene_participants.len();
                        fields.scene_participants.retain(|p|p.id!=id);
                        if fields.scene_participants.len()!=before {typed.bump();}
                    }
                }
                return;
            }
            _=>{}
        }
        if edit.original.card_type!="dialogue"{return;}
        let typed=&mut edit.typed;
        let Some(fields)=typed.fields.as_mut() else{return};
        let lines=&mut fields.dialogue_lines;
        typed.notice=None;
        match action {
            Action::RemoveParticipant(id)=>{
                if lines.iter().any(|line|line.speaker_id==id) {
                    let reason=t(UiKey::BoardYouCannotRemoveAParticipantWhoStillHasDialogue);
                    typed.notice=Some(reason.into());self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardYouCannotRemoveAParticipantWhoStillHasDialogue);return;
                }
                let old=fields.dialogue_left.len()+fields.dialogue_right.len();
                fields.dialogue_left.retain(|p|p.id!=id);
                fields.dialogue_right.retain(|p|p.id!=id);
                if old!=fields.dialogue_left.len()+fields.dialogue_right.len(){typed.bump();}
            }
            Action::AddLine=>{
                let Some(speaker)=fields.dialogue_left.first().or_else(||fields.dialogue_right.first()) else{return};
                if lines.len()>=MAX_LINES{self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardDialogueLineLimitReached);return;}
                lines.push(DialogueLine{speaker_id:speaker.id,text:String::new()});
                typed.editors.push(text_editor::Content::new());typed.bump();
            }
            Action::Delete(index) if index<lines.len()=>{lines.remove(index);typed.editors.remove(index);typed.bump();}
            Action::MoveUp(index) if index>0 && index<lines.len()=>{lines.swap(index,index-1);typed.editors.swap(index,index-1);typed.bump();}
            Action::MoveDown(index) if index<lines.len().saturating_sub(1)=>{lines.swap(index,index+1);typed.editors.swap(index,index+1);typed.bump();}
            Action::Speaker(index,id) if index<lines.len() && fields.dialogue_left.iter().chain(&fields.dialogue_right).any(|p|p.id==id)=>{
                lines[index].speaker_id=id;
            }
            Action::Text(index,action) if index<lines.len()=>{
                let editor=&mut typed.editors[index];
                let before=plain_text(editor);editor.perform(action);
                let after=plain_text(editor);
                if after!=before{lines[index].text=after;}
            }
            _=>{}
        }
    }
    pub(super) fn board_scene_panel<'a>(&'a self,edit:&'a CardEdit)->Element<'a,Message>{
        let scope=edit.typed.scope(edit);
        let mut panel=column![hline(),panel_heading(t(UiKey::BoardSceneParticipants))].spacing(6);
        if let Some(error)=&edit.typed.error{
            return panel.push(localized_text(error.clone()).size(FONT_SMALL).color(pal_muted())).into();
        }
        let Some(fields)=&edit.typed.fields else{return panel.into()};
        panel=panel.push(row![
            localized_text(f(UiKey::BoardTotal,&[("p0",&(fields.scene_participants.len()).to_string())])).size(FONT_SMALL).color(pal_muted()),
            horizontal_space(),
            button(localized_text(t(UiKey::BoardAddParticipant)).size(FONT_UI)).padding([4.,9.]).style(ui_btn_style(false))
                .on_press_maybe((fields.scene_participants.len()<MAX_PARTICIPANTS)
                    .then(||action_message(scope,Action::AddParticipant(BoardFieldTarget::SceneParticipant)))),
        ].spacing(6).align_y(iced::Alignment::Center));
        if fields.scene_participants.len()>8{
            panel=panel.push(localized_text(t(UiKey::BoardTheFirstEightPortraitsAreVisibleOnTheBoard)).size(FONT_SMALL).color(pal_muted()));
        }
        for (participant,name) in fields.scene_participants.iter().zip(participant_labels(&fields.scene_participants,315.,FONT_UI)){
            let remove=text_btn("×",action_message(scope,Action::RemoveSceneParticipant(participant.id)));
            let hint=participant_remove_hint(&name,participant,true);
            panel=panel.push(row![localized_text(name).size(FONT_UI).width(Length::Fill),
                tooltip(remove,hint,tooltip::Position::Top)]
                .spacing(4).align_y(iced::Alignment::Center));
        }
        panel.into()
    }
    pub(super) fn board_dialogue_panel<'a>(&'a self,edit:&'a CardEdit)->Element<'a,Message>{
        let scope=edit.typed.scope(edit);
        let mut panel=column![hline(),panel_heading(t(UiKey::BoardDialogueLines))].spacing(6);
        if let Some(error)=&edit.typed.error{
            return panel.push(localized_text(error.clone()).size(FONT_SMALL).color(pal_muted())).into();
        }
        let speakers=edit.typed.speakers();
        let speaker_text=speakers.iter().map(|speaker|speaker.label.as_str()).collect::<Vec<_>>().join(" ");
        let(speaker_font,speaker_shaping)=board_cards::label_style(&speaker_text,false,false);
        panel=panel.push(row![
            text_btn(t(UiKey::BoardAddParticipantOnLeft),action_message(scope,Action::AddParticipant(BoardFieldTarget::DialogueLeft))),
            text_btn(t(UiKey::BoardAddParticipantOnRight),action_message(scope,Action::AddParticipant(BoardFieldTarget::DialogueRight))),
        ].spacing(6));
        let Some(fields)=&edit.typed.fields else{return panel.into()};
        if !speakers.is_empty(){
            let participant_list=|label:&str,participants:&[writer_world_core::board_fields::Participant]|{
                let mut group=column![localized_text(label.to_owned()).size(FONT_SMALL).color(pal_muted())].spacing(3);
                for (p,name) in participants.iter().zip(participant_labels(participants,145.,FONT_SMALL)) {
                    let remove=text_btn("×",action_message(scope,Action::RemoveParticipant(p.id)));
                    let hint=participant_remove_hint(&name,p,false);
                    group=group.push(row![localized_text(name).size(FONT_SMALL).width(Length::Fill),
                        tooltip(remove,hint,tooltip::Position::Top)].spacing(4).align_y(iced::Alignment::Center));
                }
                group.width(Length::Fill)
            };
            panel=panel.push(row![participant_list(t(UiKey::BoardLeft),&fields.dialogue_left),participant_list(t(UiKey::BoardRight),&fields.dialogue_right)].spacing(8));
        }
        if let Some(notice)=&edit.typed.notice {panel=panel.push(localized_text(notice.clone()).size(FONT_SMALL));}
        if speakers.is_empty(){
            return panel.push(localized_text(t(UiKey::BoardAddAParticipantFromWorldToWriteALine)).size(FONT_SMALL).color(pal_muted())).into();
        }
        for (index,line) in fields.dialogue_lines.iter().enumerate(){
            let selected=speakers.iter().find(|p|p.id==line.speaker_id).cloned();
            // Use ordinary localized labels, not arrow-font glyphs that
            // can render as missing-character boxes on bundled fonts.
            let up=button(localized_text(t(UiKey::BoardMoveUp)).size(FONT_SMALL)).height(Length::Fixed(TOOL_BTN)).padding([4.,6.]).style(ui_btn_style(false))
                .on_press_maybe((index>0).then(||action_message(scope,Action::MoveUp(index))));
            let down=button(localized_text(t(UiKey::BoardMoveDown)).size(FONT_SMALL)).height(Length::Fixed(TOOL_BTN)).padding([4.,6.]).style(ui_btn_style(false))
                .on_press_maybe((index+1<fields.dialogue_lines.len()).then(||action_message(scope,Action::MoveDown(index))));
            panel=panel.push(row![
                localized_text(format!("{}.",index+1)).size(FONT_SMALL),
                pick_list(speakers.clone(),selected,move |p|action_message(scope,Action::Speaker(index,p.id)))
                    .font(speaker_font).text_shaping(speaker_shaping).text_size(FONT_SMALL).padding([4.,7.]).style(combo_style).menu_style(combo_menu_style).width(Length::Fill),
                up,down,
                text_btn(t(UiKey::BoardDelete),action_message(scope,Action::Delete(index))),
            ].spacing(4).align_y(iced::Alignment::Center))
            .push(world_form::board_keyboard_field(text_editor(&edit.typed.editors[index]).font(board_cards::label_style("",false,false).0).height(Length::Fixed(62.))
                .on_action(move |action|action_message(scope,Action::Text(index,action))).into()));
        }
        panel.push(button(localized_text(t(UiKey::BoardAddLine)).size(FONT_UI)).padding([5.,10.]).style(ui_btn_style(false))
            .on_press_maybe((fields.dialogue_lines.len()<MAX_LINES).then(||action_message(scope,Action::AddLine)))).into()
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use writer_world_core::board_fields::{Participant,WorldSnapshot};
    use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell};
    use iced_tiny_skia::graphics::text::Text as RenderedText;

    fn send(app:&mut App,m:Message){let _=app.update(m);}
    fn dispatch(app:&mut App,action:Action){
        let e=app.card_edit.as_ref().unwrap();
        send(app,action_message(e.typed.scope(e),action));
    }
    fn open(path:&PathBuf,space:i64)->App{
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
        send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,1920.,900.));
        app.settings.detached_panels.clear();app.settings.detached_group_open=false;
        app.settings.recent=vec![path.to_string_lossy().to_string()];
        send(&mut app,Message::OpenRecent(path.clone()));send(&mut app,Message::TreeSelect(space));
        app
    }
    fn select_card(app:&mut App,id:i64){
        app.selected=Some(id);send(app,Message::OpenCardEdit);
        assert_eq!(app.card_edit.as_ref().unwrap().id,id);
    }
    fn rendered_participant_or_line_click(app:&mut App,scene:bool,label:&str){
        let size=Size::new(480.,1200.);
        let viewport=Rectangle::with_size(size);
        let edit=app.card_edit.as_ref().unwrap();
        let mut element=if scene{app.board_scene_panel(edit)}else{app.board_dialogue_panel(edit)};
        let mut tree=Tree::new(element.as_widget());
        let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let node=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(Size::ZERO,size));
        let theme=app.theme();let palette=theme.extended_palette();
        element.as_widget().draw(&tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
        let Renderer::Secondary(skia)=&mut r else{panic!()};
        let at=skia.layers().iter().flat_map(|layer|&layer.text).flat_map(|item|item.as_slice().iter().map(move |t|(item,t))).find_map(|(item,t)|{
            let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
            if name.as_deref()==Some(label){t.visible_bounds().map(|bounds|(bounds*item.transformation()).center())}else{None}
        }).expect("actual visible participant/line button");
        let mut messages=vec![];
        for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)] {
            let mut shell=Shell::new(&mut messages);let mut clip=iced::advanced::clipboard::Null;
            element.as_widget_mut().on_event(&mut tree,Event::Mouse(event),Layout::new(&node),mouse::Cursor::Available(at),&r,&mut clip,&mut shell,&viewport);
        }
        drop(element);
        assert!(messages.iter().any(|m|if scene{
            matches!(m,Message::BoardDialogueEdit{action:Action::AddParticipant(BoardFieldTarget::SceneParticipant),..})
        }else{matches!(m,Message::BoardDialogueEdit{action:Action::AddLine,..})}),"{messages:?}");
        for m in messages{send(app,m);}
    }

    #[test]
    fn dialogue_structural_edit_save_reopen_and_stale_controls(){
        let dir=tempfile::tempdir().unwrap();
        crate::settings::with_test_file(dir.path().join("settings.json"),||{
            let path=dir.path().join("dialogue.nw");let db=ProjectDatabase::open(&path).unwrap();db.create_page("Глава",PageKind::Page,None).unwrap();
            let space=db.create_space_file_verified(None).unwrap();let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
            let first=db.create_board_card(board,"Диалог","dialogue",20.,20.).unwrap();
            let second=db.create_board_card(board,"Другой","dialogue",200.,200.).unwrap();
            let participant=|id,name:&str|Participant{id,object:WorldSnapshot{kind:"character".into(),name:name.into(),..Default::default()}};
            let fields=BoardFields{dialogue_left:vec![participant(11,"Герой")],dialogue_right:vec![participant(37,"Герой")],..Default::default()};
            let raw=fields.write(r#"{"legacy": {"typed": [7, false]}}"#).unwrap();
            db.update_board_card(first,&BoardCardPatch{content:Some("Старое описание".into()),extra_json:Some(raw),..Default::default()}).unwrap();
            let mut app=open(&path,space);select_card(&mut app,first);
            rendered_participant_or_line_click(&mut app,false,"+ Реплика");
            let first_scope=app.card_edit.as_ref().unwrap().typed.scope(app.card_edit.as_ref().unwrap());
            dispatch(&mut app,Action::Speaker(0,37));
            dispatch(&mut app,Action::Text(0,text_editor::Action::Edit(text_editor::Edit::Paste(std::sync::Arc::new("Ответ".into())))));
            dispatch(&mut app,Action::AddLine);
            // Old row index callbacks cannot target a shifted/new row.
            send(&mut app,action_message(first_scope,Action::Delete(0)));
            dispatch(&mut app,Action::Speaker(1,11));
            dispatch(&mut app,Action::Text(1,text_editor::Action::Edit(text_editor::Edit::Paste(std::sync::Arc::new("Вопрос".into())))));
            dispatch(&mut app,Action::MoveUp(1));
            dispatch(&mut app,Action::AddLine);
            dispatch(&mut app,Action::Delete(2));
            let stale=app.card_edit.as_ref().unwrap().typed.scope(app.card_edit.as_ref().unwrap());
            send(&mut app,Message::CardEditSave);
            let saved=db.list_board_cards(board).unwrap();
            assert_eq!(saved[0].content,"Старое описание");
            let fields=BoardFields::read(&saved[0].extra_json).unwrap();
            assert_eq!(fields.dialogue_lines,vec![DialogueLine{speaker_id:11,text:"Вопрос".into()},DialogueLine{speaker_id:37,text:"Ответ".into()}]);
            assert_eq!(serde_json::from_str::<Value>(&saved[0].extra_json).unwrap()["legacy"],json!({"typed":[7,false]}));
            select_card(&mut app,second);
            send(&mut app,action_message(stale,Action::Title("Нельзя".into())));
            send(&mut app,action_message(stale,Action::AddLine));
            assert_eq!(app.card_edit.as_ref().unwrap().title,"Другой");
            dispatch(&mut app,Action::AddLine);
            assert!(app.card_edit.as_ref().unwrap().typed.fields.as_ref().unwrap().dialogue_lines.is_empty());
            send(&mut app,Message::CardEditSave);
            assert_eq!(db.list_board_cards(board).unwrap(),saved);
            // Fresh form (including same ID reopen) must not use a previous scope.
            select_card(&mut app,first);send(&mut app,action_message(stale,Action::Delete(0)));
            assert_eq!(app.card_edit.as_ref().unwrap().typed.fields.as_ref().unwrap().dialogue_lines,fields.dialogue_lines);
            send(&mut app,Message::CardEditSave);
            assert_eq!(db.list_board_cards(board).unwrap(),saved);
            select_card(&mut app,first);
            let before=app.card_edit.as_ref().unwrap().typed.fields.clone();
            dispatch(&mut app,Action::RemoveParticipant(37));
            assert_eq!(app.card_edit.as_ref().unwrap().typed.fields,before);
            assert!(app.card_edit.as_ref().unwrap().typed.notice.is_some());
            dispatch(&mut app,Action::Speaker(1,11));
            dispatch(&mut app,Action::RemoveParticipant(37));
            send(&mut app,Message::CardEditSave);
            let after=BoardFields::read(&db.list_board_cards(board).unwrap()[0].extra_json).unwrap();
            assert!(after.dialogue_right.is_empty());
            assert_eq!(after.dialogue_lines,vec![DialogueLine{speaker_id:11,text:"Вопрос".into()},DialogueLine{speaker_id:11,text:"Ответ".into()}]);
        });
    }

    #[test]
    fn page_editor_represents_exact_lf_rows_and_trailing_spaces(){
        for value in ["","текст","строка  ","строка  \n","строка\n\n","\n","\n\n","\nстрока\n","a\n\nb  \n"] {
            let content=authored_text_editor_content(value);
            assert_eq!(plain_text(&content),value,"Page rows must preserve the authored final line");
        }
        // The text widget uses LF internally for CRLF; it must still
        // represent every row rather than silently losing a final one.
        for (text,expected) in [("a\r\n","a\n"),("a\r\n\r\n","a\n\n"),("a\r","a\n"),("a\n\r","a\n")] {
            assert_eq!(plain_text(&authored_text_editor_content(text)),expected);
        }
    }

    #[test]
    fn page_content_and_typed_data_update_together_and_preserve_unknown_namespace(){
        let dir=tempfile::tempdir().unwrap();
        crate::settings::with_test_file(dir.path().join("settings.json"),||{
            let path=dir.path().join("page.nw");let db=ProjectDatabase::open(&path).unwrap();db.create_page("Глава",PageKind::Page,None).unwrap();
            let space=db.create_space_file_verified(None).unwrap();let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
            let id=db.create_page_card_from_text_verified(space,board,"Записка","Привет",100.,100.).unwrap();
            let card=db.list_board_cards(board).unwrap().pop().unwrap();
            let mut raw:Value=serde_json::from_str(&card.extra_json).unwrap();raw["unrelated"]=json!([1,2,3]);
            db.update_board_card(id,&BoardCardPatch{extra_json:Some(raw.to_string()),..Default::default()}).unwrap();
            let mut app=open(&path,space);select_card(&mut app,id);
            dispatch(&mut app,Action::Content(text_editor::Action::SelectAll));
            dispatch(&mut app,Action::Content(text_editor::Action::Edit(text_editor::Edit::Paste(std::sync::Arc::new("Новый текст  \nстрока".into())))));
            let exact=plain_text(&app.card_edit.as_ref().unwrap().content);
            assert_eq!(exact,"Новый текст  \nстрока");
            send(&mut app,Message::CardEditSave);
            let saved=db.list_board_cards(board).unwrap().pop().unwrap();
            assert_eq!(saved.content,exact);
            assert_eq!(BoardFields::read(&saved.extra_json).unwrap().page_text.as_deref(),Some(exact.as_str()));
            assert_eq!(serde_json::from_str::<Value>(&saved.extra_json).unwrap()["unrelated"],json!([1,2,3]));
            select_card(&mut app,id);
            assert_eq!(plain_text(&app.card_edit.as_ref().unwrap().content),exact);
            send(&mut app,Message::CardEditSave);
            assert_eq!(db.list_board_cards(board).unwrap().pop().unwrap(),saved);
            // Unknown future namespace must never be destructively migrated.
            let mut unknown:Value=serde_json::from_str(&saved.extra_json).unwrap();
            unknown[writer_world_core::board_fields::KEY]["future"]=json!(true);
            db.update_board_card(id,&BoardCardPatch{extra_json:Some(unknown.to_string()),..Default::default()}).unwrap();
            app.load_graph();select_card(&mut app,id);
            dispatch(&mut app,Action::Content(text_editor::Action::Edit(text_editor::Edit::Insert('X'))));
            send(&mut app,Message::CardEditSave);
            assert!(app.card_edit.as_ref().unwrap().save_failed);
            let still=db.list_board_cards(board).unwrap().pop().unwrap();assert_eq!(still.content,exact);assert_eq!(still.extra_json,unknown.to_string());
        });
    }
    #[test]
    fn scene_overflow_add_remove_uses_stable_ids_and_preserves_scene_content(){
        let dir=tempfile::tempdir().unwrap();
        crate::settings::with_test_file(dir.path().join("settings.json"),||{
            let path=dir.path().join("scene.nw");let db=ProjectDatabase::open(&path).unwrap();
            db.create_page("Глава",PageKind::Page,None).unwrap();
            let space=db.create_space_file_verified(None).unwrap();let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
            let first=db.create_board_card(board,"Сцена","scene",20.,20.).unwrap();
            let second=db.create_board_card(board,"Другая сцена","scene",500.,20.).unwrap();
            let participants=(1u64..=9).map(|id|Participant{id,object:WorldSnapshot{kind:"character".into(),name:"Одно имя".into(),short_description:format!("Участник {id}"),..Default::default()}}).collect::<Vec<_>>();
            let fields=BoardFields{scene_participants:participants.clone(),scene_image:Some(WorldSnapshot{kind:"location".into(),name:"Локация".into(),..Default::default()}),..Default::default()};
            let raw=fields.write(r#"{"scene_note":{"keep":true}}"#).unwrap();
            db.update_board_card(first,&BoardCardPatch{content:Some("Текст сцены".into()),extra_json:Some(raw),..Default::default()}).unwrap();
            let category=db.list_categories().unwrap().into_iter().find(|c|c.name=="Персонажи").unwrap();
            let object=db.create_world_object(category.id,"Новый участник").unwrap();
            let mut app=open(&path,space);select_card(&mut app,first);
            let stale=app.card_edit.as_ref().unwrap().typed.scope(app.card_edit.as_ref().unwrap());
            dispatch(&mut app,Action::RemoveSceneParticipant(2));
            send(&mut app,action_message(stale,Action::RemoveSceneParticipant(3)));
            assert_eq!(app.card_edit.as_ref().unwrap().typed.fields.as_ref().unwrap().scene_participants.iter().map(|p|p.id).collect::<Vec<_>>(),vec![1,3,4,5,6,7,8,9]);
            // Real overflow + action after eight portraits enters the picker,
            // persisting the previous removal only for this exact scene.
            rendered_participant_or_line_click(&mut app,true,"+ Участник");
            let request=app.board_ux.field_picker.as_ref().expect("scene picker").request;
            send(&mut app,Message::BoardFieldPicker{request,action:board_field_ui::Action::Choose(object)});
            let saved=db.list_board_cards(board).unwrap();
            let actual=BoardFields::read(&saved[0].extra_json).unwrap();
            assert_eq!(actual.scene_participants.len(),9);
            assert_eq!(actual.scene_participants.iter().map(|p|p.id).collect::<Vec<_>>(),vec![1,3,4,5,6,7,8,9,10]);
            assert_eq!(actual.scene_image,fields.scene_image);
            assert_eq!(saved[0].content,"Текст сцены");
            assert_eq!(serde_json::from_str::<Value>(&saved[0].extra_json).unwrap()["scene_note"],json!({"keep":true}));
            select_card(&mut app,second);send(&mut app,action_message(stale,Action::RemoveSceneParticipant(1)));
            send(&mut app,Message::CardEditSave);
            assert_eq!(db.list_board_cards(board).unwrap(),saved);
            select_card(&mut app,first);assert_eq!(app.card_edit.as_ref().unwrap().typed.fields.as_ref().unwrap().scene_participants,actual.scene_participants);
        });
    }

}
