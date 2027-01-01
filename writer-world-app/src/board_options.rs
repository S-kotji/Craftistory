//! Explicit authoring of answer rows. Old boards are never rewritten on load.
use super::*;
use crate::i18n_catalog::{t,f,UiKey,localized_text};

#[derive(Clone, Debug)]
pub(super) struct OptionDraft {
    id:i64, board:i64, epoch:u64, space:Option<i64>, card_type:String,
    original:Option<String>, pub value:String, needs_refresh:bool,
}
impl OptionDraft {
    pub(super) fn is_new(&self)->bool { self.original.is_none() }
    pub(super) fn recovery_scope(&self)->Option<(u64,Option<i64>,i64)> {
        self.needs_refresh.then_some((self.epoch,self.space,self.board))
    }
}

pub(super) fn can_grow(card:&BoardCard,cards:&[BoardCard],edges:&[BoardConnection])->Result<(),String> {
    (board_cards::answer_entries(card,cards,edges).len() < MAX_AUTHORED_ANSWERS)
        .then_some(()).ok_or_else(||t(UiKey::BoardTheCardAlreadyHasTenOptions).into())
}
pub(super) fn unbound_count(card:&BoardCard,cards:&[BoardCard],edges:&[BoardConnection])->usize {
    board_cards::answer_entries(card,cards,edges).iter().filter(|(_,id)|id.is_none()).count()
}

fn append_option_fields(card:&BoardCard,value:&str)->Result<serde_json::Map<String,Value>,String>{
    let mut fields=card_field_values(&card.extra_json);
    if card.card_type=="jump" {fields.insert("choice_jump".into(),Value::Bool(true));}
    fields.entry("choice_options").or_insert_with(||json!([]));
    if !board_journey::revise_declared_answer(&mut fields,None,value) {return Err(t(UiKey::BoardUnknownAnswerListFormatTheCardWasNotChanged).into());}
    let tail=fields.entry(writer_world_core::story_graph::ANSWER_TAIL_KEY).or_insert_with(||json!([]));
    let tail=tail.as_array_mut().ok_or(t(UiKey::BoardUnknownOptionOrderFormatTheCardWasNotChanged))?;
    tail.push(json!(value));
    Ok(fields)
}

impl App {
    pub(super) fn start_board_option(&mut self,id:i64,existing:Option<String>)->Task<Message>{
        if !self.graph_view || self.board_preview.is_some() || !self.persist_board_quick() ||
            !self.finish_board_inline_text_edit() { return Task::none(); }
        let Some(project)=&self.project else {return Task::none();};
        // Opening the draft is read-only. In particular a legacy jump is not
        // promoted and no placeholder, ordering entry, or geometry is saved.
        let result=(||->Result<OptionDraft,String>{
            let board=project.db.get_default_board().map_err(|e|e.to_string())?.ok_or(t(UiKey::BoardBoardNotFound))?;
            let cards=project.db.list_board_cards(board.id).map_err(|e|e.to_string())?;
            let edges=project.db.list_board_connections(board.id).map_err(|e|e.to_string())?;
            let card=cards.iter().find(|c|c.id==id && matches!(c.card_type.as_str(),"jump"|"choice")).ok_or(t(UiKey::BoardThisCardDoesNotSupportChoices))?;
            let entries=board_cards::answer_entries(card,&cards,&edges);
            let value=if let Some(old)=existing.as_ref() {
                if !entries.iter().any(|(s,edge)|s==old && edge.is_none()) {return Err(t(UiKey::BoardThisAnswerHasAlreadyChanged).into());}
                old.clone()
            } else {
                can_grow(card,&cards,&edges)?;
                let label=(1..).map(|i|f(UiKey::BoardAnswerI,&[("i",&i.to_string())])).find(|name|!entries.iter().any(|(s,_)|s.eq_ignore_ascii_case(name) || s.to_lowercase()==name.to_lowercase())).unwrap();
                // Validate legacy representation, without persisting the result.
                append_option_fields(card,&label)?;
                label
            };
            Ok(OptionDraft{id,board:board.id,epoch:self.image_project_epoch,space:self.active_space,card_type:card.card_type.clone(),original:existing,value,needs_refresh:false})
        })();
        match result {
            Ok(draft)=>{
                self.select_story_card(id,false);
                self.board_author.option=Some(draft);
                self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardEnterTheOptionTextAndSelectDone);
                board_journey::focus_quick_answer()
            }
            Err(e)=>{self.status=e;Task::none()}
        }
    }

    pub(super) fn save_board_option(&mut self)->bool{
        let Some(draft)=self.board_author.option.clone() else{return true;};
        let value=draft.value.trim();
        if value.is_empty(){self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardEnterTheOptionTextOrSelectCancel);return false;}
        if value.contains(['\r','\n']){self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardEnterOneOptionOnASingleLine);return false;}
        if !self.graph_view||draft.epoch!=self.image_project_epoch||draft.space!=self.active_space {
            self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardTheBoardOrProjectHasChangedCancelEditing);return false;
        }
        let Some(project)=&self.project else{return false;};
        let result=(||->Result<bool,String>{
            let db=&project.db;
            let tx=db.connection().unchecked_transaction().map_err(|e|e.to_string())?;
            let board=db.get_default_board().map_err(|e|e.to_string())?.ok_or(t(UiKey::BoardBoardNotFound))?;
            let space=draft.space.ok_or(t(UiKey::BoardSourceBoardIsUnavailable2))?;
            if board.id!=draft.board||!db.get_page(space).map_err(|e|e.to_string())?
                .is_some_and(|p|p.node_type=="page"&&p.content==format!("{SPACE_MARK}{}",board.id)){
                return Err(t(UiKey::BoardTheBoardHasChangedCancelEditing).into());
            }
            // Revalidate against the current saved rows, not a stale painted
            // option list. Other independent options/opaque fields survive.
            let mut cards=db.list_board_cards(board.id).map_err(|e|e.to_string())?;
            let edges=db.list_board_connections(board.id).map_err(|e|e.to_string())?;
            let card=cards.iter().find(|c|c.id==draft.id && c.card_type==draft.card_type && matches!(c.card_type.as_str(),"jump"|"choice")).ok_or(t(UiKey::BoardTheCardHasChangedCancelEditing))?;
            let entries=board_cards::answer_entries(card,&cards,&edges);
            if entries.iter().any(|(s,_)|Some(s.as_str())!=draft.original.as_deref() && s.to_lowercase()==value.to_lowercase()) {return Err(t(UiKey::BoardThisAnswerAlreadyExists).into());}
            let patch=if let Some(original)=draft.original.as_ref(){
                if !is_answer_card(card) || !entries.iter().any(|(s,id)|s==original && id.is_none()){return Err(t(UiKey::BoardTheOptionHasAlreadyChangedCancelEditing).into());}
                // An unchanged unbound label is a real no-op: preserve raw
                // JSON formatting, including unknown fields, without a write.
                if original==value {tx.commit().map_err(|e|e.to_string())?;return Ok(false);}
                let mut fields=card_field_values(&card.extra_json);
                if !board_journey::revise_declared_answer(&mut fields,Some(original),value){return Err(t(UiKey::BoardAnswerIsMissing).into());}
                BoardCardPatch{extra_json:Some(Value::Object(fields).to_string()),..Default::default()}
            } else {
                can_grow(card,&cards,&edges)?;
                let fields=append_option_fields(card,value)?;
                let height=board_cards::answer_panel_height(entries.len()+1).max(card.height);
                BoardCardPatch{width:Some(card.width.max(256.)),height:Some(height),
                    extra_json:Some(Value::Object(fields).to_string()),..Default::default()}
            };
            let id=card.id;
            let mut expected=card.clone();
            if let Some(raw)=&patch.extra_json{expected.extra_json=raw.clone();}
            if let Some(w)=patch.width{expected.width=w;}
            if let Some(h)=patch.height{expected.height=h;}
            let before=tx.total_changes();
            db.update_board_card(id,&patch).map_err(|e|e.to_string())?;
            *cards.iter_mut().find(|c|c.id==id).ok_or(t(UiKey::BoardTheCardIsUnavailable))?=expected;
            // An ignored or rewritten UPDATE must not close the draft or
            // report success; also reject changes to sibling cards or edges.
            if tx.total_changes().checked_sub(before)!=Some(1)||tx.changes()!=1
                ||db.list_board_cards(board.id).map_err(|e|e.to_string())?!=cards
                ||db.list_board_connections(board.id).map_err(|e|e.to_string())?!=edges{
                return Err(t(UiKey::BoardCouldNotConfirmThatTheOptionWasSaved).into());
            }
            tx.commit().map_err(|e|e.to_string())?;
            Ok(true)
        })();
        match result{
            Ok(changed)=>{
                self.board_author.option=None;
                self.load_graph();
                self.set_notice_label(crate::i18n_notice::Kind::General,if changed{UiKey::BoardOptionSavedDragItsOutputToTheNextCard}else{UiKey::BoardTheOptionIsUnchanged});
                true
            },
            Err(e)=>{
                if let Some(draft)=self.board_author.option.as_mut(){draft.needs_refresh=true;}
                self.set_notice(crate::i18n_notice::Kind::General,UiKey::BoardCouldNotSaveOptionE,&[("e",&(e).to_string())]);false
            }
        }
    }
}
