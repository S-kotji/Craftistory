//! The story-first authoring controls: append a real transition and name it in place.
use super::*;
use crate::i18n_catalog::{t,f,UiKey,localized_text};
use iced::widget::column;
use writer_world_core::story_graph::normalize_choice_options;

const TITLE_INPUT: &str = "board-story-title";
const ANSWER_INPUT: &str = "board-story-answer";

/// Actions hit directly on a card, distinct from dragging its body or a port.
#[derive(Clone, Debug)]
pub(super) enum BoardInlineAction {
    OpenSceneText,
    RehearseEnding,
    FollowChoice(String),
    FollowChoiceEdge(i64),
}


#[derive(Default)]
pub(super) struct BoardAuthor {
    pub more: bool,
    pub(super) option: Option<board_options::OptionDraft>,
    quick: Option<QuickEdit>,
}

#[derive(Clone, Default)]
struct QuickEdit {
    title: Option<(i64, String)>,
    rename_request: Option<RenameDraft>,
    answer: Option<(i64, String)>,
}
#[derive(Clone)]
struct RenameDraft {
    request:u64,
    epoch:u64,
    space:Option<i64>,
    original:BoardCard,
    error:Option<String>,
    needs_refresh:bool,
}

pub(super) fn focus_quick_title() -> Task<Message> {
    text_input::focus(TITLE_INPUT).chain(text_input::select_all(TITLE_INPUT))
}

pub(super) fn focus_quick_answer() -> Task<Message> {
    text_input::focus(ANSWER_INPUT).chain(text_input::select_all(ANSWER_INPUT))
}

pub(super) fn quick_tab(backward: bool) -> Task<Message> {
    let move_focus = if backward { iced::widget::focus_previous() } else { iced::widget::focus_next() };
    move_focus.chain(text_input::select_all(TITLE_INPUT)).chain(text_input::select_all(ANSWER_INPUT))
}

pub(super) fn leaves_inline_edit(message: &Message) -> bool {
    matches!(message,
        Message::GraphPress { .. } | Message::GraphBandStart { .. } | Message::GraphPortPress { .. }
        | Message::EdgePress { .. } | Message::GraphTerminalPort(_) | Message::CtxOpen(_) | Message::OpenCardEdit
        | Message::BoardContextAt { .. }
        | Message::BoardAddCard(_) | Message::BoardPlayOpen | Message::BoardEdgeLabelOpen(_)
        | Message::Tool(Tool::FlowValidate | Tool::Graph | Tool::MapView)
        | Message::MenuItem(Tool::FlowValidate | Tool::Graph | Tool::MapView)
    )
}

fn answer_text<'a>(edge: &'a BoardConnection, target: Option<&'a BoardCard>) -> &'a str {
    if !edge.label.trim().is_empty() { return edge.label.trim(); }
    target.map_or("Ответ без подписи", |c| c.title.as_str())
}

fn story_btn(label: impl ToString, message: Message, primary: bool) -> button::Button<'static, Message> {
    text_btn(label, message).style(ui_btn_style(primary))
}

fn story_hint<'a>(hint: impl ToString) -> iced::widget::Text<'a> {
    localized_text(hint.to_string()).size(FONT_SMALL).color(pal_muted())
}

fn same_answer(x: &str, y: &str) -> bool {
    x.trim().to_lowercase() == y.trim().to_lowercase()
}

// Use the same effective labels in the quick-add handler and its buttons.
// Existing declared answers may still be linked at the ten-answer limit.
fn answer_taken<'a>(
    cards: &[BoardCard], mut outgoing: impl Iterator<Item=&'a BoardConnection>, name: &str,
) -> bool {
    outgoing.any(|edge| {
        let target = cards.iter().find(|c| c.id == edge.target_card_id);
        target.map_or_else(||same_answer(&edge.label,name),
            |destination|same_answer(&board_workspace::effective_choice_label(edge,destination),name))
    })
}

fn can_append_answer(card:&BoardCard,cards:&[BoardCard],edges:&[BoardConnection],outgoing:&[&BoardConnection])->bool {
    board_options::can_grow(card,cards,edges).is_ok() ||
        normalize_choice_options(card_field_values(&card.extra_json).get("choice_options").unwrap_or(&Value::Null))
            .iter().any(|name| !answer_taken(cards,outgoing.iter().copied(),name))
}

fn answer_append_button(label:&str,message:Message,primary:bool,enabled:bool)->button::Button<'static,Message> {
    story_btn(label,message.clone(),primary&&enabled).on_press_maybe(enabled.then_some(message))
}

/// Existing routes can come from older editors using an ordinary arrow with a
/// title-derived label. Do not silently rebind or duplicate those routes.
fn named_choice_routes<'a>(
    cards: &'a [BoardCard], edges: &'a [BoardConnection],
    source: &'a BoardCard, label: &'a str,
) -> impl Iterator<Item = (i64, i64)> + 'a {
    edges.iter().filter_map(move |edge| {
        if edge.source_card_id != source.id || edge.board_id != source.board_id || (source.card_type=="jump" && !matches!(edge.connection_type.as_str(),"jump"|"choice")) { return None; }
        let target = cards.iter().find(|c| c.id == edge.target_card_id && c.board_id == edge.board_id
            && story_node_type(&c.card_type).is_some())?;
        same_answer(&board_workspace::effective_choice_label(edge, target), label)
            .then_some((edge.id, target.id))
    })
}

/// Keep ordinary arrows independent of declared story answers. For authored
/// choices use the same effective label as the card row, including legacy
/// title-derived (unlabelled) connections.
fn named_answer_edge(edge: &BoardConnection, source: &BoardCard, target: &BoardCard) -> bool {
    is_answer_card(source) && story_node_type(&target.card_type).is_some()
        && (source.card_type != "jump" || matches!(edge.connection_type.as_str(), "jump" | "choice"))
}

pub(super) fn edge_label_for_edit(edge: &BoardConnection, source: &BoardCard, target: &BoardCard) -> String {
    if named_answer_edge(edge, source, target) {
        board_workspace::effective_choice_label(edge, target)
    } else {
        edge.label.clone()
    }
}

/// Caller owns the transaction (the footer may also save a card title).
/// Re-read the exact edge and its related rows inside that transaction rather
/// than overwriting stale cached metadata. Return false for an unchanged draft.
pub(super) fn persist_edge_label(
    db: &ProjectDatabase, original: &BoardConnection, cached_source: &BoardCard,
    cached_target: &BoardCard, initial_label: &str, answer: &str,
) -> Result<bool, String> {
    let stale = || t(UiKey::BoardTheConnectionOrOptionsHaveChangedReopenTheLabel).to_owned();
    if db.get_default_board().map_err(|e| e.to_string())?.map(|b| b.id) != Some(original.board_id) {
        return Err(stale());
    }
    let edges = db.list_board_connections(original.board_id).map_err(|e| e.to_string())?;
    let edge = edges.iter().find(|e| e.id == original.id && *e == original).ok_or_else(stale)?;
    let cards = db.list_board_cards(edge.board_id).map_err(|e| e.to_string())?;
    let source = cards.iter().find(|c| c.id == edge.source_card_id && c.card_type == cached_source.card_type).ok_or_else(stale)?;
    let target = cards.iter().find(|c| c.id == edge.target_card_id && c.card_type == cached_target.card_type).ok_or_else(stale)?;
    let named = named_answer_edge(edge, source, target);
    let was_named = named_answer_edge(original, cached_source, cached_target);
    if named != was_named || (named && source.extra_json != cached_source.extra_json) {
        return Err(stale());
    }
    let old_label = edge_label_for_edit(edge, source, target);
    if old_label != initial_label { return Err(stale()); }
    let answer = answer.trim();
    if answer == initial_label.trim() { return Ok(false); }

    let mut expected_json = None;
    if named {
        if answer.is_empty() { return Err(t(UiKey::BoardEnterTheAnswerText).into()); }
        if named_choice_routes(&cards, &edges, source, answer).any(|(id, _)| id != edge.id) {
            return Err(t(UiKey::BoardThisChoiceAlreadyHasThatAnswer).into());
        }
        let mut values = card_field_values(&source.extra_json);
        let options = normalize_choice_options(values.get("choice_options").unwrap_or(&Value::Null));
        if !same_answer(&old_label, answer) && options.iter().any(|option| same_answer(option, answer)) {
            return Err(t(UiKey::BoardThatAnswerIsAlreadyListedInThisChoiceS).into());
        }
        let declared = options.iter().any(|option| same_answer(option, &old_label));
        if declared && named_choice_routes(&cards, &edges, source, &old_label).any(|(id, _)| id != edge.id) {
            return Err(t(UiKey::BoardThisAnswerHasMultipleConnectionsResolveTheAmbiguityFirst).into());
        }
        let before = values.clone();
        let revised = revise_declared_answer(&mut values, Some(&old_label), answer);
        if declared && !revised {
            return Err(t(UiKey::BoardTheLegacyOptionFormatCannotBeRenamedSafely).into());
        }
        // revise_declared_answer also edits the ordering tail; preserve the
        // change even for standalone legacy edges absent from choice_options.
        if values != before {
            let raw = Value::Object(values).to_string();
            db.update_board_card(source.id, &BoardCardPatch {
                extra_json: Some(raw.clone()), ..Default::default()
            }).map_err(|e| e.to_string())?;
            expected_json = Some(raw);
        }
    }
    db.update_board_connection(edge.id, &ConnectionPatch {
        label: Some(answer.to_owned()), ..Default::default()
    }).map_err(|e| e.to_string())?;

    // UPDATE reporting success alone is insufficient (e.g. IGNORE trigger).
    let mut expected_edge = edge.clone();
    expected_edge.label = answer.to_owned();
    if !db.list_board_connections(edge.board_id).map_err(|e| e.to_string())?
        .iter().any(|row| row == &expected_edge)
        || expected_json.as_ref().is_some_and(|raw| {
            !db.list_board_cards(edge.board_id).is_ok_and(|rows| rows.iter().any(|row| row.id == source.id && row.extra_json == *raw))
        })
    {
        return Err(t(UiKey::BoardCouldNotConfirmThatTheLabelAndOptionWere).into());
    }
    Ok(true)
}

/// Resolve an unlinked row using the exact spelling already stored in the list.
fn unbound_choice(
    cards: &[BoardCard], edges: &[BoardConnection], source: i64, label: &str,
) -> Result<String, UiKey> {
    let source = cards.iter().find(|c| c.id == source && is_answer_card(c))
        .ok_or(UiKey::BoardTheOriginalChoiceNoLongerExists)?;
    if named_choice_routes(cards, edges, source, label).next().is_some() {
        return Err(UiKey::BoardThisAnswerAlreadyHasAContinuationOpenItFrom);
    }
    let data = card_field_values(&source.extra_json);
    normalize_choice_options(data.get("choice_options").unwrap_or(&Value::Null))
        .into_iter().find(|option| same_answer(option, label))
        .ok_or_else(|| UiKey::BoardTheAnswerHasChangedOrWasRemovedStartConnecting)
}

pub(super) fn choice_link_allowed(
    cards: &[BoardCard], edges: &[BoardConnection], source: i64, target: i64, label: &str,
) -> Result<(), UiKey> {
    named_choice_label(cards,edges,source,target,label).map(|_| ())
}

fn named_choice_label(
    cards: &[BoardCard], edges: &[BoardConnection], source: i64, target: i64, label: &str,
) -> Result<String, UiKey> {
    let source_card = cards.iter().find(|c| c.id == source).ok_or(UiKey::BoardSourceCardNotFound)?;
    if source == target { return Err(UiKey::BoardACardCannotConnectToItself); }
    if !cards.iter().any(|c| c.id == target && c.board_id == source_card.board_id
        && story_node_type(&c.card_type).is_some())
    {
        return Err(UiKey::BoardSelectAStoryCardOnThisBoard);
    }
    unbound_choice(cards, edges, source, label)
}

/// Preserve other JSON keys and the old choice-options representation. A declared
/// option is only touched when we append a new label or rename its bound edge.
pub(super) fn revise_declared_answer(values: &mut serde_json::Map<String, Value>, old: Option<&str>, new: &str) -> bool {
    if let Some(old)=old {
        if let Some(tail)=values.get_mut(writer_world_core::story_graph::ANSWER_TAIL_KEY).and_then(Value::as_array_mut) {
            for label in tail {
                if label.as_str().is_some_and(|s|same_answer(s,old)){*label=json!(new);}
            }
        }
    }
    match values.get_mut("choice_options") {
        Some(Value::Array(options)) => {
            if let Some(old) = old {
                let mut changed = false;
                for item in options {
                    if item.as_str().is_some_and(|s| same_answer(s, old)) {
                        *item = Value::String(new.to_owned());
                        changed = true;
                    }
                }
                changed
            } else {
                options.push(Value::String(new.to_owned()));
                true
            }
        }
        Some(Value::String(list)) => {
            if let Some(old) = old {
                if !list.lines().any(|s| same_answer(s, old)) { return false; }
                let mut updated = String::new();
                // Keep untouched lines and their newline/CRLF style verbatim.
                for part in list.split_inclusive('\n') {
                    if same_answer(part, old) {
                        updated.push_str(new);
                        updated.push_str(if part.ends_with("\r\n") { "\r\n" } else if part.ends_with('\n') { "\n" } else { "" });
                    } else { updated.push_str(part); }
                }
                *list = updated;
            } else {
                if !list.is_empty() && !list.ends_with('\n') { list.push('\n'); }
                list.push_str(new);
            }
            true
        }
        _ => false,
    }
}

impl App {
    pub(super) fn quick_edit_open(&self) -> bool { self.board_author.quick.is_some() || self.board_author.option.is_some() }

    pub(super) fn cancel_board_quick(&mut self) {
        let recovery=self.board_author.option.take().and_then(|draft|draft.recovery_scope());
        self.close_board_quick_without_write(UiKey::BoardEditingCanceledTheCardAndItsConnectionsWerePreserved);
        if let Some((epoch,space,board))=recovery{
            match self.refresh_board_scope(epoch,space,board){
                Ok(())=>self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardDraftClosedTheBoardWasRefreshed),
                Err(error)=>self.set_notice(crate::i18n_notice::Kind::General,UiKey::BoardDraftClosedReopenTheBoardError,&[("error",&error)]),
            };
        }
    }

    fn close_board_quick_without_write(&mut self,status:UiKey){
        let recovery=self.board_author.quick.as_ref().and_then(|q|q.rename_request.as_ref())
            .filter(|r|r.needs_refresh).map(|r|(r.epoch,r.space,r.original.board_id));
        self.board_author.quick=None;
        if let Some((epoch,space,board))=recovery{
            // A rejected rename may have been caused by an externally
            // changed row. Reopen the exact visible board read-only so the
            // next deliberate rename uses current data, not a stale draft.
            match self.refresh_board_scope(epoch,space,board){
                Ok(())=>self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardDraftClosedTheBoardWasRefreshed),
                Err(error)=>self.set_notice(crate::i18n_notice::Kind::General,UiKey::BoardDraftClosedReopenTheBoardError,&[("error",&error)]),
            }
        }else{self.set_notice_label(crate::i18n_notice::Kind::General,status);}
    }

    pub(super) fn change_quick_title(&mut self, value: String) {
        if let Some(q)=self.board_author.quick.as_mut(){
            if let Some((_,title))=q.title.as_mut(){*title=value;}
            if let Some(rename)=q.rename_request.as_mut(){rename.error=None;}
        }
    }

    pub(super) fn change_quick_answer(&mut self, value: String) {
        if let Some(draft)=self.board_author.option.as_mut() { draft.value=value; return; }
        if let Some((_, answer)) = self.board_author.quick.as_mut().and_then(|q| q.answer.as_mut()) { *answer = value; }
    }

    pub(super) fn finish_story_title(&mut self) -> Task<Message> {
        if self.board_author.quick.as_ref().and_then(|q|q.title.as_ref()).is_some_and(|(_,v)|v.trim().is_empty()) {
            self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardEnterACardTitle);
            Task::none()
        } else if self.board_author.quick.as_ref().is_some_and(|q|q.answer.is_some()) {
            focus_quick_answer()
        } else {
            let _ = self.persist_board_quick();
            Task::none()
        }
    }

    pub(super) fn select_story_card(&mut self, id: i64, reveal: bool) {
        self.selected = Some(id);
        self.selected_edge = None;
        self.board_multi.clear();
        self.board_multi.insert(id);
        if reveal { self.reveal_story_card(id, None); }
    }

    pub(super) fn edit_story_title(&mut self, id: i64) -> Task<Message> {
        if !self.persist_board_quick() { return Task::none(); }
        if let Some(c) = self.graph_cards.iter().find(|c| c.id == id) {
            let original=c.clone();let request=self.allocate_name_request();
            self.board_rename_pos=None;
            self.board_author.quick = Some(QuickEdit { title: Some((id, original.title.clone())), answer: None,
                rename_request:Some(RenameDraft{request,epoch:self.image_project_epoch,space:self.active_space,original,error:None,needs_refresh:false}) });
            return focus_quick_title();
        }
        Task::none()
    }

    pub(super) fn edit_story_answer(&mut self, id: i64) -> Task<Message> {
        if !self.persist_board_quick() { return Task::none(); }
        if let Some(e) = self.graph_edges.iter().find(|e| e.id == id && self.is_choice_edge(e)) {
            let Some(source) = self.graph_cards.iter().find(|c| c.id == e.source_card_id) else { return Task::none() };
            let Some(target) = self.graph_cards.iter().find(|c| c.id == e.target_card_id) else { return Task::none() };
            self.board_author.quick = Some(QuickEdit { title: None, answer: Some((id, edge_label_for_edit(e, source, target))), rename_request:None });
            return focus_quick_answer();
        }
        Task::none()
    }

    pub(super) fn run_board_inline_action(&mut self, card_id: i64, action: BoardInlineAction) -> Task<Message> {
        if !self.graph_view || self.project.is_none() || self.board_preview.is_some() {
            return Task::none();
        }
        if self.edge_edit.is_some() || self.vars_open || self.dialogue_import_open {
            self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardFinishEditingInTheOpenPanelFirst);
            return Task::none();
        }
        if matches!(action, BoardInlineAction::OpenSceneText)
            && self.card_edit.as_ref().is_some_and(|edit|edit.id == card_id)
        {
            return Task::none();
        }
        if !self.persist_board_quick() { return Task::none(); }
        if !self.finish_board_inline_text_edit() { return Task::none(); }
        let Some(card) = self.graph_cards.iter().find(|c|c.id == card_id) else { return Task::none(); };
        match action {
            BoardInlineAction::OpenSceneText => {
                self.cancel_board_link();
                self.select_story_card(card_id, false);
                self.open_card_edit();
            }
            BoardInlineAction::RehearseEnding if card.card_type == "ending" => {
                self.cancel_board_link();
                return self.start_board_preview(card_id);
            }
            BoardInlineAction::FollowChoice(label) if is_answer_card(card) => {
                let mut routes = named_choice_routes(&self.graph_cards, &self.graph_edges, card, &label);
                let first = routes.next();
                let ambiguous = routes.next().is_some();
                drop(routes);
                match (first,ambiguous) {
                    (Some((_,target)), false) => self.reveal_choice_destination(card_id,target),
                    (Some(_), true) => self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardTheAnswerHasSeveralLegacyConnectionsOpenTheDesired),
                    _ => self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardTheAnswerHasNoContinuationYet),
                }
            }
            BoardInlineAction::FollowChoiceEdge(edge_id) if is_answer_card(card) => {
                let target = self.story_outgoing(card_id).find(|e|e.id == edge_id && e.board_id == card.board_id).map(|e|e.target_card_id);
                if let Some(target) = target { self.reveal_choice_destination(card_id,target); }
                else { self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardTheConnectionNoLongerExists); }
            }
            _ => {}
        }
        Task::none()
    }

    pub(super) fn finish_board_inline_text_edit(&mut self) -> bool {
        if self.card_edit.is_some() {
            if self.card_dirty_since.is_some() && !self.persist_card_edit(true) { return false; }
            self.card_edit = None;
        }
        true
    }

    fn reveal_choice_destination(&mut self, source: i64, target: i64) {
        self.cancel_board_link();
        self.select_story_card(target,false);
        self.reveal_story_card(target,Some(source));
        self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardAnswerContinuationOpened);
    }

    /// The gesture already chose an answer. Persist it as-is, not the next
    /// free answer. Re-read inside the transaction so a stale picker cannot
    /// overwrite a route or bind an answer removed by another writer.
    pub(super) fn drop_named_choice(
        &mut self, source: i64, label: &str, target: i64,
        source_anchor: Option<&'static str>, target_anchor: Option<&'static str>,
    ) {
        if !self.graph_view || self.board_preview.is_some() || !self.persist_board_quick() { return; }
        if !self.finish_board_inline_text_edit() { return; }
        let Some(project) = &self.project else { return; };
        let result = (|| -> Result<i64,String> {
            let tx = project.db.connection().unchecked_transaction().map_err(|e|e.to_string())?;
            let board = project.db.get_default_board().map_err(|e|e.to_string())?
                .ok_or(t(UiKey::BoardNoActiveBoardFound))?;
            let cards = project.db.list_board_cards(board.id).map_err(|e|e.to_string())?;
            let edges = project.db.list_board_connections(board.id).map_err(|e|e.to_string())?;
            let label = named_choice_label(&cards,&edges,source,target,label).map_err(|key|t(key).to_owned())?;
            let a = cards.iter().find(|c| c.id == source).ok_or(t(UiKey::BoardChoiceNotFound))?;
            let b = cards.iter().find(|c| c.id == target).ok_or(t(UiKey::BoardTargetNotFound))?;
            let (default_source,default_target) = graph_anchor_pair(a,b);
            let edge = project.db.create_board_connection(board.id,source,target,&ConnectionSpec {
                connection_type: "choice".into(), label,
                source_anchor: source_anchor.unwrap_or(default_source).into(),
                target_anchor: target_anchor.unwrap_or(default_target).into(),
            }).map_err(|e|e.to_string())?;
            tx.commit().map_err(|e|e.to_string())?;
            Ok(edge)
        })();
        match result {
            Ok(id) => {
                self.cancel_board_link();
                self.select_board_edge(id);
                self.load_graph();
                self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardAnswerConnectedToTheContinuation);
            }
            Err(error) => self.set_notice(crate::i18n_notice::Kind::General,UiKey::BoardCouldNotConnectAnswerError,&[("error",&(error).to_string())]),
        }
    }

    pub(super) fn create_named_choice_with_drop(
        &mut self, menu: BoardCableMenu, kind: &'static str, label: &str,
    ) -> Task<Message> {
        self.create_story_step_impl(Some(menu.from),kind,Some(menu),Some(label))
    }

    pub(super) fn create_story_step(&mut self, from: Option<i64>, kind: &'static str) -> Task<Message> {
        self.create_story_step_with_drop(from,kind,None)
    }

    pub(super) fn create_story_step_with_drop(&mut self, from:Option<i64>,kind:&'static str, drop:Option<BoardCableMenu>) -> Task<Message> {
        self.create_story_step_impl(from,kind,drop,None)
    }

    fn create_story_step_impl(&mut self, from:Option<i64>,kind:&'static str, drop:Option<BoardCableMenu>, named_choice:Option<&str>) -> Task<Message> {
        if !self.graph_view || self.board_preview.is_some() || !self.persist_board_quick() { return Task::none(); }
        if named_choice.is_some() {
            if !self.finish_board_inline_text_edit() { return Task::none(); }
        } else if self.card_edit.is_some() && !self.persist_card_edit(true) { return Task::none(); }
        let Some(info) = story_node_type(kind) else { return Task::none(); };
        let Some((card_w,card_h)) = new_story_dimensions(kind) else { return Task::none(); };
        if !matches!(kind, "scene" | "choice" | "ending") || (from.is_none() && !self.graph_cards.is_empty()) { return Task::none(); }
        let Some(project) = &self.project else { return Task::none(); };
        let Ok(Some(board)) = project.db.get_default_board() else { return Task::none(); };
        let dropped = if let Some(menu)=drop {
            if menu.board_id!=board.id || Some(menu.from)!=from { self.board_cable_menu=None; return Task::none(); }
            let Some(pos)=board_workspace::cable_spawn_position(&self.graph_cards,menu,kind) else {
                self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardTheCardDoesNotFitHere); return Task::none();
            };
            Some((menu,pos))
        } else { None };
        let title = match (from, kind) {
            (None, _) => t(UiKey::BoardFirstScene),
            (_, "scene") => t(UiKey::BoardNewScene),
            (_, "choice") => t(UiKey::BoardNewChoice),
            _ => t(UiKey::BoardNewEnding),
        };
        let mut transition = None;
        let mut prompt_for_answer = false;
        let mut source_patch = None;
        let pos = if let Some(id) = from {
            let Some(card) = self.graph_cards.iter().find(|c| c.id == id && c.board_id == board.id) else { return Task::none(); };
            let outgoing: Vec<_> = self.story_outgoing(id).cloned().collect();
            let kind = board_workspace::connection_kind(card,&outgoing,dropped.as_ref().map(|(menu,_)|menu.source_anchor));
            let allowed = if dropped.is_some() {
                story_node_type(&card.card_type).is_some() && card.card_type != "ending"
            } else { can_append(card,outgoing.len()) };
            if !allowed || (card.card_type == "condition" && kind == "next") {
                self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardTheCardAlreadyHasAContinuation);
                return Task::none();
            }
            let mut label = String::new();
            if let Some(answer) = named_choice {
                match unbound_choice(&self.graph_cards,&self.graph_edges,id,answer) {
                    Ok(answer) => label=answer,
                    Err(error) => { self.set_notice_label(NoticeKind::General,error); return Task::none(); }
                }
            } else if kind == "choice" {
                let mut values = card_field_values(&card.extra_json);
                let options = normalize_choice_options(values.get("choice_options").unwrap_or(&Value::Null));
                let answer_taken = |name: &str| answer_taken(&self.graph_cards,outgoing.iter(),name);
                if let Some(option) = options.iter().find(|o| !answer_taken(o)) {
                    label = option.clone();
                } else {
                    if let Err(e)=board_options::can_grow(card,&self.graph_cards,&self.graph_edges) {
                        self.status=e; return Task::none();
                    }
                    label = (1..).map(|i|f(UiKey::BoardAnswerI,&[("i",&i.to_string())])).find(|name| {
                        !answer_taken(name) && !options.iter().any(|o| same_answer(o,name))
                    }).unwrap_or_else(||t(UiKey::BoardAnswer).into());
                    // Do not impose a list on edge-only projects. If the author was already
                    // using a list, add the new named choice to the same list atomically.
                    if !options.is_empty() && revise_declared_answer(&mut values, None, &label) {
                        source_patch = Some((id, Value::Object(values).to_string()));
                    }
                    prompt_for_answer = true;
                }
            }
            let mut spec=ConnectionSpec {connection_type:kind.into(),label,..Default::default()};
            if let Some((menu,_))=dropped {
                spec.source_anchor=menu.source_anchor.into();
                spec.target_anchor=menu.target_anchor.into();
            }
            if card.card_type=="condition" && matches!(kind,"true"|"false"){
                spec.source_anchor=if kind=="true"{"left"}else{"right"}.into();
            }
            transition=Some((id,spec));
            if let Some((_,pos))=dropped { pos } else {
                let slot = card.y + if kind == "choice" { 208. * outgoing.len() as f64 } else { 0. };
                self.free_story_slot(card.x + card_size(card).width as f64 + 68., slot, card_w, card_h)
            }
        } else {
            self.board_view_origin()
        };
        let result = (|| -> Result<(i64, Option<i64>), String> {
            let db=&project.db;
            let tx = db.connection().unchecked_transaction().map_err(|e| e.to_string())?;
            let space=self.active_space.ok_or(t(UiKey::BoardSourceBoardIsUnavailable2))?;
            if !db.get_page(space).map_err(|e|e.to_string())?
                .is_some_and(|page|page.node_type=="page"&&page.content==format!("{SPACE_MARK}{}",board.id)){
                return Err(t(UiKey::BoardTheBoardHasChangedReopenIt).into());
            }
            // Position and source fields came from the displayed cards. Named
            // answer retries may use newly bound edges after the exact answer
            // is revalidated below, preserving the existing retry workflow.
            let mut cards=db.list_board_cards(board.id).map_err(|e|e.to_string())?;
            let mut edges=db.list_board_connections(board.id).map_err(|e|e.to_string())?;
            if cards!=self.graph_cards||(named_choice.is_none()&&edges!=self.graph_edges) {
                return Err(t(UiKey::BoardTheBoardChangedInAnotherWindowReopenIt).into());
            }
            if let (Some(answer),Some((source,spec))) = (named_choice,transition.as_ref()) {
                if unbound_choice(&cards,&edges,*source,answer).map_err(|key|t(key).to_owned())? != spec.label {
                    return Err(t(UiKey::BoardTheAnswerHasChangedStartConnectingAgain).into());
                }
            }
            if ![pos.0,pos.1,card_w,card_h].iter().all(|v|v.is_finite())||card_w<=0.||card_h<=0.{
                return Err(t(UiKey::BoardInvalidCardDimensionsOrPosition).into());
            }
            let before=tx.total_changes();
            // The final design is inserted once. No transient default-card update
            // can be silently ignored, and the same transaction includes the edge.
            if tx.execute("INSERT INTO board_cards(board_id,card_type,title,x,y,width,height,color) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                (board.id,kind,title,pos.0,pos.1,card_w,card_h,info.color)).map_err(|e|e.to_string())?!=1{
                return Err(t(UiKey::BoardCardWasNotCreated).into());
            }
            let id=tx.last_insert_rowid();
            cards.push(BoardCard{id,board_id:board.id,card_type:kind.into(),title:title.into(),content:String::new(),
                x:pos.0,y:pos.1,width:card_w,height:card_h,color:info.color.into(),
                linked_object_type:String::new(),linked_object_id:None,extra_json:"{}".into()});
            let mut writes=1u64;
            let edge = if let Some((source, spec)) = &transition {
                let edge=db.create_board_connection(board.id,*source,id,spec).map_err(|e|e.to_string())?;
                if tx.changes()!=1{return Err(t(UiKey::BoardConnectionWasNotCreated).into());}
                edges.push(BoardConnection{id:edge,board_id:board.id,source_card_id:*source,target_card_id:id,
                    connection_type:spec.connection_type.clone(),label:spec.label.clone(),source_anchor:spec.source_anchor.clone(),
                    target_anchor:spec.target_anchor.clone()});
                writes+=1;
                Some(edge)
            } else { None };
            if let Some((source, raw)) = source_patch {
                let src=cards.iter_mut().find(|c|c.id==source).ok_or(t(UiKey::BoardSourceCardIsUnavailable))?;
                db.update_board_card(source,&BoardCardPatch{extra_json:Some(raw.clone()),..Default::default()}).map_err(|e|e.to_string())?;
                if tx.changes()!=1{return Err(t(UiKey::BoardTheAnswerWasNotSaved).into());}
                src.extra_json=raw;writes+=1;
            }
            if let Some((source,spec))=&transition {
                if spec.connection_type=="choice" {
                    let i=cards.iter().position(|c|c.id==*source).ok_or(t(UiKey::BoardSourceCardIsUnavailable))?;
                    let needed=board_cards::answer_panel_height(board_cards::answer_entries(&cards[i],&cards,&edges).len());
                    if needed>cards[i].height {
                        db.update_board_card(*source,&BoardCardPatch{height:Some(needed),..Default::default()}).map_err(|e|e.to_string())?;
                        if tx.changes()!=1{return Err(t(UiKey::BoardCardSizeWasNotSaved).into());}
                        cards[i].height=needed;writes+=1;
                    }
                }
            }
            // A trigger can ignore or rewrite data despite a successful SQL
            // statement. Check the complete expected card/edge rows before commit.
            if tx.total_changes().checked_sub(before)!=Some(writes)
                ||db.list_board_cards(board.id).map_err(|e|e.to_string())?!=cards
                ||db.list_board_connections(board.id).map_err(|e|e.to_string())?!=edges{
                return Err(t(UiKey::BoardCouldNotConfirmCreationOfTheContinuation).into());
            }
            tx.commit().map_err(|e| e.to_string())?;
            Ok((id, edge))
        })();
        let (id, edge) = match result {
            Ok(value) => value,
            Err(error) => { self.set_notice(crate::i18n_notice::Kind::General,UiKey::BoardCouldNotAddContinuationError,&[("error",&(error).to_string())]); return Task::none(); }
        };
        self.cancel_board_link();
        self.load_graph();
        self.select_story_card(id, false);
        if dropped.is_none() { self.reveal_story_card(id, from); }
        self.board_author.quick = Some(QuickEdit {
            title: Some((id, title.into())),
            rename_request:None,
            answer: edge.filter(|_| prompt_for_answer).zip(transition.map(|(_, spec)| spec.label)),
        });
        self.set_notice_label(crate::i18n_notice::Kind::General,if from.is_none(){UiKey::BoardFirstSceneCreated}else{UiKey::BoardCardAddedAndConnectedToThePreviousOne});
        focus_quick_title()
    }

    fn free_story_slot(&self, mut x: f64, y: f64, card_w: f64, card_h: f64) -> (f64,f64) {
        loop {
            let right = self.graph_cards.iter().filter(|c| {
                let s = board_adaptive_canvas::footprint(c);
                x < c.x + s.width as f64 + 24. && x + card_w + 24. > c.x &&
                    y < c.y + s.height as f64 + 20. && y + card_h + 20. > c.y
            }).map(|c|c.x + card_size(c).width as f64 + 42.).fold(x,f64::max);
            if right <= x { return (x,y); }
            x = right;
        }
    }

    fn reveal_story_card(&mut self, id: i64, previous: Option<i64>) {
        let Some(card) = self.graph_cards.iter().find(|c| c.id == id) else { return; };
        let view = self.board_viewport.get().unwrap_or_else(|| Size::new(self.editor_width(), (self.window_h - 250.).max(150.)));
        let z = self.board_zoom;
        let size = board_adaptive_canvas::footprint(card);
        let mut x = card.x as f32 * z;
        let mut y = card.y as f32 * z;
        let mut width = size.width * z;
        let mut height = size.height * z;
        let available_h = (view.height - 46.).max(100.);
        if let Some(previous) = previous.and_then(|id|self.graph_cards.iter().find(|c|c.id==id)) {
            let previous_size=board_adaptive_canvas::footprint(previous);
            let px=previous.x as f32*z; let py=previous.y as f32*z;
            let left=x.min(px); let top=y.min(py);
            let span_x=(x+width).max(px+previous_size.width*z)-left;
            let span_y=(y+height).max(py+previous_size.height*z)-top;
            if span_x + 52. <= view.width { x=left; width=span_x; }
            if span_y + 52. <= available_h { y=top; height=span_y; }
        }
        let keep_visible = |near: f32, extent: f32, viewport: f32| {
            const MARGIN: f32 = 26.;
            if extent + MARGIN * 2. > viewport || near < MARGIN {
                MARGIN - near
            } else if near + extent > viewport - MARGIN {
                viewport - MARGIN - near - extent
            } else { 0. }
        };
        self.graph_offset.0 += keep_visible(x + self.graph_offset.0,width,view.width);
        self.graph_offset.1 += keep_visible(y + self.graph_offset.1,height,available_h);
    }

    fn unique_choice_parent(&self, id: i64) -> Option<i64> {
        let mut parents = self.graph_edges.iter()
            .filter(|edge| edge.target_card_id == id && self.is_choice_edge(edge))
            .map(|edge| edge.source_card_id);
        let first = parents.next()?;
        parents.all(|id|id==first).then_some(first)
    }

    pub(super) fn story_outgoing(&self, id: i64) -> impl Iterator<Item = &BoardConnection> {
        self.graph_edges.iter().filter(move |e| e.source_card_id == id &&
            self.graph_cards.iter().any(|c| c.id == e.target_card_id && c.board_id == e.board_id && story_node_type(&c.card_type).is_some()))
    }

    fn is_choice_edge(&self, edge: &BoardConnection) -> bool {
        self.graph_cards.iter().find(|c| c.id == edge.source_card_id && c.board_id == edge.board_id)
            .zip(self.graph_cards.iter().find(|c| c.id == edge.target_card_id && c.board_id == edge.board_id))
            .is_some_and(|(source, target)| named_answer_edge(edge, source, target))
    }

    /// Rename only the exact card represented by this dialog. A rejected
    /// SQLite UPDATE is not success; retain the author's text for retry.
    fn persist_board_rename(&mut self)->bool{
        let Some(q)=self.board_author.quick.as_ref()else{return true;};
        let (Some(rename),Some((id,value)))=(&q.rename_request,&q.title)else{return false;};
        let result=(||->Result<bool,String>{
            let original=&rename.original;
            if *id!=original.id||self.image_project_epoch!=rename.epoch||self.active_space!=rename.space
                ||!self.graph_view||self.board_preview.is_some(){
                return Err(t(UiKey::BoardTheBoardHasChangedCancelAndReopenTheCard).into());
            }
            // Imported names are data: an untouched field is a no-op, even
            // when it contains leading/trailing whitespace or is empty.
            if *value==original.title{return Ok(false);}
            let next=value.trim();
            if next.is_empty(){return Err(t(UiKey::BoardEnterACardTitleOrSelectCancel).into());}
            if next==original.title{return Ok(false);}
            let db=&self.project.as_ref().ok_or(t(UiKey::BoardProjectIsClosed))?.db;
            let tx=db.connection().unchecked_transaction().map_err(|e|e.to_string())?;
            if !db.get_default_board().map_err(|e|e.to_string())?.is_some_and(|b|b.id==original.board_id)
                ||rename.space.is_some_and(|space|!db.get_page(space).ok().flatten().is_some_and(|p|
                    p.node_type=="page"&&p.content==format!("{SPACE_MARK}{}",original.board_id))){
                return Err(t(UiKey::BoardTheWorkspaceHasChangedCancelAndReopenTheCard).into());
            }
            if !db.list_board_cards(original.board_id).map_err(|e|e.to_string())?.iter().any(|c|c==original){
                return Err(t(UiKey::BoardTheCardHasChangedCancelAndReopenTheRename).into());
            }
            let mut expected=original.clone();expected.title=next.to_owned();
            let writes=db.connection().total_changes();
            db.update_board_card(*id,&BoardCardPatch{title:Some(expected.title.clone()),..Default::default()}).map_err(|e|e.to_string())?;
            if db.connection().total_changes().checked_sub(writes)!=Some(1)
                ||!db.list_board_cards(original.board_id).map_err(|e|e.to_string())?.iter().any(|c|c==&expected){
                return Err(t(UiKey::BoardTitleChangeCouldNotBeConfirmedRetryOrCancel).into());
            }
            tx.commit().map_err(|e|e.to_string())?;
            Ok(true)
        })();
        match result{
            Ok(changed)=>{
                if changed{
                    self.board_author.quick=None;self.load_graph();
                    if self.status.starts_with("Доска · карточек:"){self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardChangesSaved);}
                }else{self.close_board_quick_without_write(UiKey::BoardTitleIsUnchanged);}
                true
            }
            Err(error)=>{
                if let Some(rename)=self.board_author.quick.as_mut().and_then(|q|q.rename_request.as_mut()){
                    rename.error=Some(f(UiKey::BoardCouldNotSaveError,&[("error",&(error).to_string())]));
                    rename.needs_refresh=true;
                }
                self.set_notice(crate::i18n_notice::Kind::General,UiKey::BoardCouldNotSaveError,&[("error",&(error).to_string())]);
                false
            }
        }
    }

    pub(super) fn persist_board_quick(&mut self) -> bool {
        // Navigation, project save and unrelated clicks must never implicitly
        // confirm a new answer. Existing answer edits retain their old autosave.
        if self.board_author.option.as_ref().is_some_and(|draft|draft.is_new()) {
            self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardFinishAddingTheOptionSelectDoneOrCancel);
            return false;
        }
        if self.board_author.option.is_some() && !self.save_board_option() {return false;}
        if self.board_author.quick.as_ref().is_some_and(|q|q.rename_request.is_some()){return self.persist_board_rename();}
        let Some(draft) = self.board_author.quick.as_ref() else { return true; };
        let Some(project) = &self.project else { return false; };
        if draft.title.as_ref().is_some_and(|(_,s)|s.trim().is_empty()) {
            self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardEnterACardTitleOrSelectKeepAsIs);
            return false;
        }
        if draft.answer.as_ref().is_some_and(|(_,s)|s.trim().is_empty()) {
            self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardEnterTheAnswerTextOrSelectKeepAsIs);
            return false;
        }
        let title = draft.title.as_ref().and_then(|(id, title)| {
            let card = self.graph_cards.iter().find(|c| c.id == *id)?;
            let title = title.trim();
            (!title.is_empty() && title != card.title).then(|| (*id, title.to_string()))
        });
        let answer = if let Some((id, answer)) = draft.answer.as_ref() {
            let Some(edge) = self.graph_edges.iter().find(|e| e.id == *id) else {
                self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardTheConnectionNoLongerExists);
                return false;
            };
            let Some(source) = self.graph_cards.iter().find(|c| c.id == edge.source_card_id) else { return false };
            let Some(target) = self.graph_cards.iter().find(|c| c.id == edge.target_card_id) else { return false };
            let initial = edge_label_for_edit(edge, source, target);
            (answer.trim() != initial.trim()).then(|| (edge, source, target, initial, answer.clone()))
        } else { None };
        if title.is_none() && answer.is_none() {
            self.board_author.quick = None;
            return true;
        }
        let result = (|| -> Result<(), String> {
            let tx = project.db.connection().unchecked_transaction().map_err(|e| e.to_string())?;
            if let Some((id, title)) = title {
                project.db.update_board_card(id, &BoardCardPatch { title: Some(title), ..Default::default() }).map_err(|e| e.to_string())?;
            }
            if let Some((edge, source, target, initial, answer)) = answer {
                persist_edge_label(&project.db, edge, source, target, &initial, &answer)?;
            }
            tx.commit().map_err(|e| e.to_string())
        })();
        match result {
            Ok(()) => { self.board_author.quick = None; self.load_graph(); self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardChangesSaved); true }
            Err(error) => { self.set_notice(crate::i18n_notice::Kind::General,UiKey::BoardCouldNotSaveError,&[("error",&(error).to_string())]); false }
        }
    }

    pub(super) fn board_rename_open(&self)->bool { self.board_author.quick.as_ref().is_some_and(|q|q.rename_request.is_some()) }
    pub(super) fn board_rename_request(&self)->Option<u64>{self.board_author.quick.as_ref()?.rename_request.as_ref().map(|r|r.request)}
    pub(super) fn board_rename_action(&mut self,request:u64,action:inline_forms::Action) {
        if !self.board_author.quick.as_ref().and_then(|q|q.rename_request.as_ref()).is_some_and(|r|r.request==request&&r.epoch==self.image_project_epoch){return;}
        match action {inline_forms::Action::Input(v)=>self.change_quick_title(v),inline_forms::Action::Accept=>{let _=self.persist_board_quick();},inline_forms::Action::Cancel=>self.cancel_board_quick()}
    }
    pub(super) fn push_board_rename<'a>(&'a self,layers:&mut Vec<Element<'a,Message>>) {
        let Some(q)=self.board_author.quick.as_ref() else{return;};
        let (Some(rename),Some((_,value)))=(&q.rename_request,&q.title) else{return;};let request=rename.request;
        let cancel=Message::BoardRename(request,inline_forms::Action::Cancel);
        let accept=Message::BoardRename(request,inline_forms::Action::Accept);
        let mut form=column![story_hint(t(UiKey::BoardCardTitle)),world_clipped_control(world_form::board_keyboard_field(text_input(t(UiKey::BoardEnterATitle),value).font(board_cards::label_style(value,false,false).0).id(TITLE_INPUT)
            .on_input(move|v|Message::BoardRename(request,inline_forms::Action::Input(v))).on_submit(accept.clone()).style(input_style).padding([5,8]).into()))].spacing(6);
        if let Some(error)=&rename.error{
            form=form.push(localized_text(error).size(FONT_SMALL).color(if is_dark(){hex(0xF5A5A5)}else{hex(0xA33B3B)})
                .width(Length::Fill).wrapping(iced::widget::text::Wrapping::WordOrGlyph));
        }
        let form=form.push(row![horizontal_space(),story_btn(t(UiKey::BoardCancel),cancel.clone(),false),story_btn(t(UiKey::BoardDone),accept,true)].spacing(6));
        layers.push(self.float_window(FloatKind::BoardRename,t(UiKey::BoardRenameCard),380.,self.board_rename_pos,cancel,form.into()));
    }

    pub(super) fn board_context_actions(&self) -> Option<Element<'_, Message>> {
        let mut content = Column::new().spacing(5).width(Length::Fill);
        if let Some(draft)=&self.board_author.option {
            content=content.push(row![story_hint(t(UiKey::BoardOptionText)),
                world_form::board_keyboard_field(text_input(t(UiKey::BoardEnterAnAnswer), &draft.value).font(board_cards::label_style(&draft.value,false,false).0).id(ANSWER_INPUT).on_input(Message::BoardQuickAnswer)
                    .on_submit(Message::BoardQuickSave).style(input_style).padding([5,8]).width(Length::Fill).into()),
                story_btn(t(UiKey::BoardDone),Message::BoardQuickSave,true),story_btn(t(UiKey::BoardCancel),Message::BoardQuickCancel,false)
            ].spacing(6).align_y(iced::alignment::Vertical::Center));
        } else if let Some(draft) = self.board_author.quick.as_ref().filter(|q|q.rename_request.is_none()) {
            let mut inputs = Row::new().spacing(6);
            if let Some((_, value)) = &draft.title {
                inputs = inputs.push(column![story_hint(t(UiKey::BoardCardTitle)),
                    world_form::board_keyboard_field(text_input(t(UiKey::BoardEnterATitle), value).font(board_cards::label_style(value,false,false).0).id(TITLE_INPUT).on_input(Message::BoardQuickTitle)
                        .on_submit(Message::BoardQuickTitleDone).style(input_style).padding([5,8]).width(Length::Fill).into())].spacing(2));
            }
            if let Some((_, value)) = &draft.answer {
                inputs = inputs.push(column![story_hint(t(UiKey::BoardWhatWillThePlayerChoose)),
                    world_form::board_keyboard_field(text_input(t(UiKey::BoardEnterAnAnswer2), value).font(board_cards::label_style(value,false,false).0).id(ANSWER_INPUT).on_input(Message::BoardQuickAnswer)
                        .on_submit(Message::BoardQuickSave).style(input_style).padding([5,8]).width(Length::Fill).into())].spacing(2));
            }
            content = content.push(inputs).push(row![
                story_btn(t(UiKey::BoardDone), Message::BoardQuickSave, true),
                story_btn(t(UiKey::BoardKeepAsIs), Message::BoardQuickCancel, false),
            ].spacing(6).wrap());
        } else if self.link_mode || self.port_from.is_some() || self.board_cable_menu.is_some() {
            let hint = if self.board_cable_menu.is_some() { t(UiKey::BoardChooseACardToCreate2) }
                else if self.port_from.is_some() { t(UiKey::BoardReleaseOnACardOrCreateANewOne) }
                else if self.link_from.is_some() { t(UiKey::BoardSelectTheCardTheTransitionLeadsTo) }
                else { t(UiKey::BoardSpecifyWhereTheTransitionStarts) };
            content = content.push(row![story_hint(hint),story_btn(t(UiKey::BoardCancelConnection),Message::GraphCableCancel,false)].spacing(8).wrap());
        } else if let Some(edge) = self.selected_edge.and_then(|id|self.graph_edges.iter().find(|e| e.id == id)) {
            let target=self.graph_cards.iter().find(|c|c.id==edge.target_card_id);
            let label=if crate::i18n_catalog::current_locale()!=crate::i18n::Locale::Ru&&edge.label.trim().is_empty(){
                target.map_or(t(UiKey::BoardUnlabeledAnswer),|card|if card.title.trim().is_empty(){board_cards::display_card_type(&card.card_type)}else{card.title.as_str()})
            }else{answer_text(edge,target)};
            let edit = if self.is_choice_edge(edge) { Message::BoardQuickEditAnswer(edge.id) } else { Message::BoardEdgeLabelOpen(edge.id) };
            content = content.push(row![
                story_hint(f(UiKey::BoardTransition2,&[("p0",&(clip_chars(label,30)).to_string())])),
                story_btn(t(UiKey::BoardEditLabel),edit,false),
                story_btn(t(UiKey::BoardDeleteConnection),self.board_edge_delete_message(edge,false),false),
            ].spacing(8).wrap());
        } else {
            // No actionable selection or active connection: leave the board
            // canvas unobstructed. The tool guide still explains connections.
            return None;
        }
        Some(container(content).width(Length::Fill).padding([8,10]).style(|_| container::Style {
            background: Some(Background::Color(pal_panel())),
            ..Default::default()
        }).into())
    }
}

fn can_append(card: &BoardCard, outgoing: usize) -> bool {
    if is_answer_card(card) {return true;}
    story_node_type(&card.card_type).is_some() && match card.card_type.as_str() {
        "ending" => false, "choice" => true, "condition" => outgoing < 2, _ => outgoing == 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use writer_world_core::story_play::{PlaySession, PlayStatus};

    fn fixture() -> (tempfile::TempDir, App, i64) {
        let dir = tempfile::tempdir().unwrap();
        let db = ProjectDatabase::open(dir.path().join("История.nw")).unwrap();
        let page_id = db.create_page("Рукопись",PageKind::Page,None).unwrap();
        let board = db.get_default_board().unwrap().unwrap().id;
        let (mut app,_) = App::new();
        app.project = Some(OpenProject {db,page_id});
        app.show_tab(TabKind::Board);
        (dir,app,board)
    }

    fn send(app: &mut App,message: Message) { let _ = app.update(message); }

    fn add(app: &mut App, from: Option<i64>, kind: &'static str) -> i64 {
        send(app,Message::BoardQuickAdd{from,kind});
        assert!(app.quick_edit_open());
        app.selected.unwrap()
    }

    fn name(app:&mut App,title:&str,answer:Option<&str>) {
        send(app,Message::BoardQuickTitle(title.into()));
        if let Some(answer)=answer { send(app,Message::BoardQuickAnswer(answer.into())); }
        send(app,Message::BoardQuickSave);
        assert!(!app.quick_edit_open());
    }

    #[test]
    fn append_answer_buttons_disable_only_after_all_ten_answers_are_connected() {
        use iced::advanced::{layout,widget::Tree};
        for kind in ["scene","ending"] {
            let (_dir,mut app,b)=fixture();
            let db=&app.project.as_ref().unwrap().db;
            let source=db.create_board_card(b,"Выбор","choice",0.,0.).unwrap();
            let labels=(1..=10).map(|i|format!("Ответ {i}")).collect::<Vec<_>>();
            db.update_board_card(source,&BoardCardPatch{
                extra_json:Some(json!({"choice_options":labels}).to_string()),..Default::default()
            }).unwrap();
            for (i,label) in labels.iter().take(9).enumerate() {
                let target=db.create_board_card(b,&format!("Сцена {i}"),"scene",1000.,i as f64*300.).unwrap();
                db.create_board_connection(b,source,target,&ConnectionSpec{
                    connection_type:"choice".into(),label:label.clone(),..Default::default()
                }).unwrap();
            }
            app.load_graph();
            let can_append=|a:&App| {
                let card=a.graph_cards.iter().find(|c|c.id==source).unwrap();
                let outgoing=a.story_outgoing(source).collect::<Vec<_>>();
                assert!(board_options::can_grow(card,&a.graph_cards,&a.graph_edges).is_err());
                can_append_answer(card,&a.graph_cards,&a.graph_edges,&outgoing)
            };
            let mouse_message=|enabled:bool| {
                let renderer=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                let mut widget:Element<'_,Message>=answer_append_button(
                    "+ Ответ",Message::BoardQuickAdd{from:Some(source),kind},kind=="scene",enabled).into();
                let mut tree=Tree::new(widget.as_widget());
                let size=Size::new(500.,100.);
                let node=widget.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(Size::ZERO,size));
                let cursor=mouse::Cursor::Available(iced::advanced::Layout::new(&node).bounds().center());
                let mut clipboard=iced::advanced::clipboard::Null;
                let mut messages=Vec::new();
                let mut shell=iced::advanced::Shell::new(&mut messages);
                for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)] {
                    let _=widget.as_widget_mut().on_event(&mut tree,Event::Mouse(event),iced::advanced::Layout::new(&node),
                        cursor,&renderer,&mut clipboard,&mut shell,&Rectangle::with_size(size));
                }
                drop(shell);
                assert_eq!(messages.len(),usize::from(enabled));
                messages.pop()
            };
            let message=mouse_message(can_append(&app)).expect("the tenth declared answer may be linked");
            send(&mut app,message);assert_eq!(app.graph_edges.len(),10);
            assert!(app.graph_edges.iter().any(|e|e.source_card_id==source&&e.label==labels[9]));
            send(&mut app,Message::BoardQuickCancel);
            assert!(mouse_message(can_append(&app)).is_none());
            let original_cards=app.graph_cards.clone();let original_edges=app.graph_edges.clone();
            for kind in ["scene","ending"] {
                send(&mut app,Message::BoardQuickAdd{from:Some(source),kind});
                assert_eq!(app.graph_cards,original_cards);
                assert_eq!(app.graph_edges,original_edges);
                assert!(app.status.contains("десять"));
            }
        }
    }

    #[test]
    fn empty_board_to_two_direct_endings_without_ports_or_zoom_change() {
        let (dir,mut app,b)=fixture();
        app.board_zoom = 0.9;
        let first = add(&mut app,None,"scene"); name(&mut app,"Ночь",None);
        let choice = add(&mut app,Some(first),"choice"); name(&mut app,"Где искать?",None);
        let archive = add(&mut app,Some(choice),"ending"); name(&mut app,"Архив",Some("Открыть архив"));
        send(&mut app,Message::BoardQuickSelect(choice));
        let exit = add(&mut app,Some(choice),"ending"); name(&mut app,"Выход",Some("Уйти"));
        assert_eq!(app.unique_choice_parent(archive),Some(choice));
        assert_eq!(app.unique_choice_parent(exit),Some(choice));
        send(&mut app,Message::BoardQuickSelect(choice));
        assert_eq!(app.selected,Some(choice));
        assert_eq!(app.board_zoom,0.9);
        let db=ProjectDatabase::open(dir.path().join("История.nw")).unwrap();
        let cards=db.list_board_cards(b).unwrap(); let edges=db.list_board_connections(b).unwrap();
        assert_eq!((cards.len(),edges.len()),(4,3));
        let mut play=PlaySession::new(&cards,&edges,&[],first).unwrap();
        play.advance(play.frame().choices[0].edge_id).unwrap();
        for (label,end) in [("Открыть архив",archive),("Уйти",exit)] {
            let id=play.frame().choices.into_iter().find(|c|c.label==label).unwrap().edge_id;
            play.advance(id).unwrap();
            assert_eq!(play.frame().card_id,end);
            assert_eq!(play.frame().status,PlayStatus::Ending);
            assert!(play.back());
        }
    }

    #[test]
    fn injected_link_failure_never_inserts_an_orphan() {
        let (_,mut app,b)=fixture();
        let first=add(&mut app,None,"scene"); name(&mut app,"Старт",None);
        app.project.as_ref().unwrap().db.connection().execute_batch("CREATE TRIGGER reject_link BEFORE INSERT ON board_connections BEGIN SELECT RAISE(ABORT,'no'); END;").unwrap();
        send(&mut app,Message::BoardQuickAdd{from:Some(first),kind:"choice"});
        assert!(app.status.contains("Не удалось добавить"));
        let db=&app.project.as_ref().unwrap().db;
        assert_eq!(db.list_board_cards(b).unwrap().len(),1);
        assert!(db.list_board_connections(b).unwrap().is_empty());
        assert_eq!(app.selected,Some(first));
        db.connection().execute_batch("DROP TRIGGER reject_link").unwrap();
        let _=add(&mut app,Some(first),"choice");
    }

    #[test]
    fn quick_rename_preserves_legacy_declared_options_and_rejects_duplicate() {
        let (_,mut app,b)=fixture();
        let db=&app.project.as_ref().unwrap().db;
        let c=db.create_board_card(b,"Выбор","choice",0.,0.).unwrap();
        let a=db.create_board_card(b,"Архив","ending",316.,0.).unwrap();
        let e=db.create_board_card(b,"Дом","ending",316.,193.).unwrap();
        db.update_board_card(c,&BoardCardPatch{extra_json:Some(json!({"choice_options":"Открыть\r\nДомой","unknown":{"v":2}}).to_string()),..Default::default()}).unwrap();
        let edge=db.create_board_connection(b,c,a,&ConnectionSpec{label:"Открыть".into(),..Default::default()}).unwrap();
        db.create_board_connection(b,c,e,&ConnectionSpec{label:"Домой".into(),..Default::default()}).unwrap();
        app.load_graph();
        send(&mut app,Message::BoardQuickEditAnswer(edge));
        send(&mut app,Message::BoardQuickAnswer("Домой".into()));
        send(&mut app,Message::BoardQuickSave);
        assert!(app.quick_edit_open()); assert!(app.status.contains("уже есть"));
        send(&mut app,Message::BoardQuickAnswer("В архив".into()));
        send(&mut app,Message::BoardQuickSave);
        assert!(!app.quick_edit_open());
        let meta=card_field_values(&app.graph_cards[0].extra_json);
        assert_eq!(meta.get("choice_options").and_then(Value::as_str),Some("В архив\r\nДомой"));
        assert_eq!(meta.get("unknown"),Some(&json!({"v":2})));
    }

    fn test_rows(app:&mut App, board:i64, raw:&str) -> (i64,i64,i64) {
        let db=&app.project.as_ref().unwrap().db;
        let choice=db.create_board_card(board,"Развилка","choice",10.,120.).unwrap();
        let a=db.create_board_card(board,"Мост","scene",450.,120.).unwrap();
        let b=db.create_board_card(board,"Финал","ending",450.,390.).unwrap();
        db.update_board_card(choice,&BoardCardPatch{extra_json:Some(raw.to_owned()),..Default::default()}).unwrap();
        app.load_graph();
        (choice,a,b)
    }

    #[test]
    fn named_drop_uses_clicked_row_not_first_unconnected_row_and_keeps_old_geometry() {
        let (dir,mut app,b)=fixture();
        let raw=r#"{"choice_options":"Первый\r\nМост\r\nТретий","foreign":{"keep":17}}"#;
        let (source,target,other)=test_rows(&mut app,b,raw);
        let db=&app.project.as_ref().unwrap().db;
        let old=db.create_board_connection(b,source,target,&ConnectionSpec {
            source_anchor:"низ".into(),target_anchor:"верх".into(),..Default::default()
        }).unwrap();
        app.load_graph();
        let previous=app.graph_edges[0].clone();
        assert!(choice_link_allowed(&app.graph_cards,&app.graph_edges,source,target,"Мост").is_err());
        assert!(choice_link_allowed(&app.graph_cards,&app.graph_edges,source,other,"Не было").is_err());
        assert!(choice_link_allowed(&app.graph_cards,&app.graph_edges,source,target,"Третий").is_ok());
        app.drop_named_choice(source,"  ТРЕТИЙ ",target,Some("choice-right"),Some("left"));
        assert_eq!(app.graph_edges.len(),2);
        let edge=app.graph_edges[1].clone();
        assert_eq!((edge.source_card_id,edge.target_card_id,edge.label.as_str(),edge.source_anchor.as_str()),
            (source,target,"Третий","choice-right"));
        assert_eq!(app.graph_edges[0],previous);
        app.drop_named_choice(source,"Третий",other,Some("choice-right"),Some("left"));
        assert_eq!(app.graph_edges.len(),2);
        assert!(app.status.contains("уже есть"));
        let _=app.run_board_inline_action(source,BoardInlineAction::FollowChoiceEdge(old));
        assert_eq!(app.selected,Some(target));
        let _=app.run_board_inline_action(source,BoardInlineAction::FollowChoice("Третий".into()));
        assert_eq!(app.selected,Some(target));
        let db=ProjectDatabase::open(dir.path().join("История.nw")).unwrap();
        assert_eq!(db.list_board_cards(b).unwrap()[0].extra_json,raw);
        let saved=db.list_board_connections(b).unwrap();
        assert_eq!(saved,vec![previous,edge]);
        assert_eq!(normalize_graph_anchor(&saved[1].source_anchor),"right");
    }

    #[test]
    fn named_picker_rolls_back_on_insert_failure_rechecks_stale_rows_and_can_retry() {
        let (_,mut app,b)=fixture();
        let raw=r#"{"choice_options":["Остаться","Уйти","Спросить"],"future":19}"#;
        let (source,target,_)=test_rows(&mut app,b,raw);
        let menu=BoardCableMenu { from:source,board_id:b,source_anchor:"choice-right",target_anchor:"left",drop:Point::new(950.,720.) };
        app.board_cable_menu=Some(menu);
        app.project.as_ref().unwrap().db.connection().execute_batch("CREATE TRIGGER reject_named BEFORE INSERT ON board_connections BEGIN SELECT RAISE(ABORT,'no'); END;").unwrap();
        let _=app.create_named_choice_with_drop(menu,"ending","Уйти");
        assert!(app.status.contains("Не удалось добавить"));
        let db=&app.project.as_ref().unwrap().db;
        assert_eq!(db.list_board_cards(b).unwrap().len(),3);
        assert!(db.list_board_connections(b).unwrap().is_empty());
        assert!(app.board_cable_menu.is_some());
        db.connection().execute_batch("DROP TRIGGER reject_named").unwrap();
        // Simulate older cache, not older storage: another author just bound "Уйти".
        db.create_board_connection(b,source,target,&ConnectionSpec { label:"Уйти".into(),..Default::default() }).unwrap();
        let _=app.create_named_choice_with_drop(menu,"ending","Уйти");
        assert!(app.status.contains("уже есть"));
        let db=&app.project.as_ref().unwrap().db;
        assert_eq!(db.list_board_cards(b).unwrap().len(),3);
        assert_eq!(db.list_board_connections(b).unwrap().len(),1);
        assert!(app.board_cable_menu.is_some());
        let _=app.create_named_choice_with_drop(menu,"ending","Спросить");
        let db=&app.project.as_ref().unwrap().db;
        let edges=db.list_board_connections(b).unwrap();
        let cards=db.list_board_cards(b).unwrap();
        assert_eq!((cards.len(),edges.len()),(4,2));
        assert_eq!(cards[0].extra_json,raw);
        assert_eq!((&edges[1].label[..],&edges[1].source_anchor[..]),("Спросить","choice-right"));
        assert_eq!(graph_anchor_point(&cards[3],"left"),menu.drop);
        assert!(app.board_cable_menu.is_none());
    }

    #[test]
    fn card_actions_open_the_exact_legacy_route_and_rehearse_a_final_without_writes() {
        let (_,mut app,b)=fixture();
        let (source,first,last)=test_rows(&mut app,b,r#"{"choice_options":["Повтор"]}"#);
        let db=&app.project.as_ref().unwrap().db;
        let spec=ConnectionSpec { label:"Повтор".into(),..Default::default() };
        db.create_board_connection(b,source,first,&spec).unwrap();
        let exact=db.create_board_connection(b,source,last,&spec).unwrap();
        db.update_board_card(last,&BoardCardPatch{extra_json:Some(r#"{"ending_result":"Конец","future":["оставить"]}"#.into()),..Default::default()}).unwrap();
        app.load_graph();
        let count = |app:&App| app.project.as_ref().unwrap().db.connection().query_row::<i64,_,_>("SELECT total_changes()",[],|r|r.get(0)).unwrap();
        let before=count(&app);
        let _=app.run_board_inline_action(source,BoardInlineAction::FollowChoice("Повтор".into()));
        assert!(app.status.contains("несколько"));
        let _=app.run_board_inline_action(source,BoardInlineAction::FollowChoiceEdge(exact));
        assert_eq!(app.selected,Some(last));
        let _=app.run_board_inline_action(first,BoardInlineAction::OpenSceneText);
        assert_eq!(app.card_edit.as_ref().map(|edit|edit.id),Some(first));
        let _=app.run_board_inline_action(last,BoardInlineAction::RehearseEnding);
        let Some(board_workspace::BoardPreview::Reading{session,..})=&app.board_preview else {panic!("expected a rehearsal");};
        assert_eq!(session.frame().status,PlayStatus::Ending);
        assert_eq!(session.frame().body,"Конец");
        assert_eq!(count(&app),before);
    }
    #[test]
    fn jump_context_ten_named_paths_reopen_and_rehearse_all_ten() {
        let (dir,mut a,b)=fixture();
        let db=&a.project.as_ref().unwrap().db;
        let src=db.create_board_card(b,"Куда ведёт след?","jump",0.,0.).unwrap();
        db.update_board_card(src,&BoardCardPatch{extra_json:Some(r#"{"jump_note":"Источник","own":{"v":3}}"#.into()),..Default::default()}).unwrap();
        // Legacy stored dimensions deliberately retained. Arrange the ten
        // targets in view so the entire sequence uses real canvas gestures.
        let ends:Vec<_>=(1..=10).map(|i|db.create_board_card(b,&format!("Финал {i}"),"ending",
            480.+((i-1)%2) as f64*400.,15.+((i-1)/2) as f64*255.).unwrap()).collect();
        a.load_graph(); a.board_zoom=0.65;a.graph_offset=(30.,20.);
        send(&mut a,Message::Tool(Tool::SetDark));
        let mut h=a.graph_cards[0].height;
        let width=a.graph_cards[0].width;
        let size=Size::new(1280.,900.);let viewport=Rectangle::with_size(size);
        use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell};
        let mut tree=Tree::empty();
        let mouse_event=|a:&mut App,tree:&mut Tree,at:Point,event:mouse::Event|{
            let messages={
                let mut view=a.board_body();tree.diff(view.as_widget());
                let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                let node=view.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
                let mut messages=vec![];let mut clipboard=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
                view.as_widget_mut().on_event(tree,Event::Mouse(event),Layout::new(&node),mouse::Cursor::Available(at),&r,&mut clipboard,&mut shell,&viewport);
                drop(shell);messages
            };
            for m in messages.clone(){send(a,m);}
            messages
        };
        let frame=|a:&App,tree:&mut Tree,tag:Option<&str>|{
            use iced_tiny_skia::graphics::text::Text as RenderedText;
            let view=a.board_body();tree.diff(view.as_widget());
            let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let node=view.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
            let theme=a.theme();let palette=theme.extended_palette();
            view.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
            let Renderer::Secondary(mut skia)=r else{panic!()};
            let mut labels=HashMap::<String,Vec<Point>>::new();
            for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                if let (Some(name),Some(bounds))=(name,t.visible_bounds()){
                    let center=(bounds*item.transformation()).center();
                    if viewport.contains(center){labels.entry(name).or_default().push(center);}
                }
            }}}
            if let (Some(dir),Some(tag))=(std::env::var_os("WW_DROPDOWN_FRAME_DIR"),tag){
                let(w,h)=(size.width as u32,size.height as u32);
                let mut pix=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
                let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
                skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
                pix.save_png(PathBuf::from(dir).join(format!("audit13-ten-paths-{tag}.png"))).unwrap();
            }
            labels
        };
        let mut ids=Vec::new();
        for (i,dst) in ends.iter().enumerate() {
            send(&mut a,Message::CtxOpen(CtxMenu::BoardCard(src)));
            let action=a.context_entries().unwrap().into_iter().find(|(t,_)|t=="Добавить выбор").unwrap().1;
            send(&mut a,action);
            let name=format!("Путь {}",i+1);
            send(&mut a,Message::BoardQuickAnswer(name.clone())); send(&mut a,Message::BoardQuickSave);
            assert!(!a.quick_edit_open(),"{}",a.status);
            let card=&a.graph_cards[0];
            // Existing spare height must be preserved; only grow when the
            // displayed rows require more space. Every row must stay visible.
            assert_eq!(card.height,h.max(board_cards::answer_panel_height(i+1)));
            assert_eq!(card.width,width.max(256.));
            h=card.height;
            let (at,start)={
                let by_id=a.graph_cards.iter().map(|c|(c.id,c)).collect::<HashMap<_,_>>();
                let outs=a.graph_edges.iter().filter(|e|e.source_card_id==src).collect::<Vec<_>>();
                let mut origins=vec![];
                for (j,id) in ids.iter().enumerate(){
                    let p=board_cards::choice_wire_origin(card,&outs,&by_id,None,Some(*id)).expect("all linked rows visible");
                    assert_eq!(board_cards::control_at(card,p,a.board_zoom,&outs,&by_id),Some(board_cards::CardControl::Follow(*id)));
                    origins.push((j,p));
                }
                let socket=board_cards::choice_wire_origin(card,&outs,&by_id,Some(&name),None).expect("new unlinked row visible");
                assert_eq!(board_cards::control_at(card,socket,a.board_zoom,&outs,&by_id),Some(board_cards::CardControl::ChoiceCable(name.clone())));
                assert!(socket.y>=card.y as f32 && socket.y+11.<=card.y as f32+card.height as f32);
                assert!(origins.iter().all(|(j,p)| p.x==socket.x && (socket.y-p.y-25.*(i-*j) as f32).abs()<0.001));
                let c=by_id[dst];
                (graph_model_to_screen(graph_anchor_point(c,"left"),a.board_zoom,a.graph_offset),
                    graph_model_to_screen(socket,a.board_zoom,a.graph_offset))
            };
            assert!(viewport.contains(start)&&viewport.contains(at));
            let pressed=mouse_event(&mut a,&mut tree,start,mouse::Event::ButtonPressed(mouse::Button::Left));
            assert!(pressed.iter().any(|m|matches!(m.graph_gesture_intent(),Message::BoardChoicePortPress{id,label} if *id==src && label==&name)),"actual row socket: {pressed:?}");
            mouse_event(&mut a,&mut tree,at,mouse::Event::CursorMoved{position:at});
            let released=mouse_event(&mut a,&mut tree,at,mouse::Event::ButtonReleased(mouse::Button::Left));
            assert!(released.iter().any(|m|matches!(m.graph_gesture_intent(),Message::GraphDrop{..})));
            let e=a.graph_edges.iter().find(|e|e.label==name).unwrap();
            assert_eq!(e.source_anchor,board_cards::CHOICE_ROW_ANCHOR);
            assert_eq!(e.target_card_id,*dst);ids.push(e.id);
        }
        frame(&a,&mut tree,Some("all-linked"));
        let old=a.graph_cards[0].clone();
        send(&mut a,Message::BoardAddOption(src));
        assert!(a.status.contains("десять"));assert_eq!(a.graph_cards[0],old);
        let reopened=ProjectDatabase::open(dir.path().join("История.nw")).unwrap();
        let cards=reopened.list_board_cards(b).unwrap();let edges=reopened.list_board_connections(b).unwrap();
        assert_eq!(cards[0].card_type,"jump");assert_eq!(card_field_values(&cards[0].extra_json)["own"],json!({"v":3}));
        let by_id=cards.iter().map(|c|(c.id,c)).collect::<HashMap<_,_>>();
        let outs=edges.iter().filter(|e|e.source_card_id==src).collect::<Vec<_>>();
        assert_eq!(cards,a.graph_cards);assert_eq!(edges,a.graph_edges);
        for id in &ids {
            assert!(board_cards::choice_wire_origin(&cards[0],&outs,&by_id,None,Some(*id)).is_some());
        }
        a.project.as_mut().unwrap().db=reopened;a.load_graph();a.selected=Some(src);
        // Inspect all ten full-size labels and confirm their painted sockets
        // still respond to a real mouse click after reopening.
        a.board_zoom=1.;a.graph_offset=(30.,20.);
        frame(&a,&mut tree,Some("reopened-100"));
        for (i,id) in ids.iter().enumerate(){
            let c=&a.graph_cards[0];
            let out=a.graph_edges.iter().filter(|e|e.source_card_id==src).collect::<Vec<_>>();
            let lookup=a.graph_cards.iter().map(|c|(c.id,c)).collect::<HashMap<_,_>>();
            let p=board_cards::choice_wire_origin(c,&out,&lookup,None,Some(*id)).unwrap();
            let at=graph_model_to_screen(p,a.board_zoom,a.graph_offset);
            mouse_event(&mut a,&mut tree,at,mouse::Event::ButtonPressed(mouse::Button::Left));
            let released=mouse_event(&mut a,&mut tree,at,mouse::Event::ButtonReleased(mouse::Button::Left));
            assert!(released.iter().any(|m|matches!(m,Message::BoardCardAction{id:card,action:BoardInlineAction::FollowChoiceEdge(edge)} if *card==src&&edge==id)));
            assert_eq!(a.selected,Some(ends[i]));
            a.graph_offset=(30.,20.);a.selected=Some(src);
        }
        send(&mut a,Message::BoardPlayOpen);
        if let Some(BoardPreview::Choose{request,..})=a.board_preview.as_ref(){
            let request=*request;send(&mut a,Message::BoardPlayPick{request,id:src});send(&mut a,Message::BoardPlayStart{request,id:src});
        }
        let labels=frame(&a,&mut tree,Some("reader"));
        for i in 1..=10 {assert_eq!(labels[&format!("Путь {i}")].len(),1);}
        let current=|a:&App| match a.board_preview.as_ref().unwrap(){BoardPreview::Reading{session,..}=>session.frame(),_=>panic!()};
        for (i,id) in ids.into_iter().enumerate() {
            let name=format!("Путь {}",i+1);
            assert_eq!(current(&a).choices.len(),10);assert_eq!(current(&a).choices[i].label,name);
            let labels=frame(&a,&mut tree,None);let at=labels[&name][0];
            mouse_event(&mut a,&mut tree,at,mouse::Event::ButtonPressed(mouse::Button::Left));
            let released=mouse_event(&mut a,&mut tree,at,mouse::Event::ButtonReleased(mouse::Button::Left));
            assert!(released.iter().any(|m|matches!(m,Message::BoardPlayChoice(edge) if *edge==id)));
            assert_eq!(current(&a).card_id,ends[i]);assert_eq!(current(&a).status,PlayStatus::Ending);
            let labels=frame(&a,&mut tree,None);let at=labels["Назад"][0];
            mouse_event(&mut a,&mut tree,at,mouse::Event::ButtonPressed(mouse::Button::Left));
            let released=mouse_event(&mut a,&mut tree,at,mouse::Event::ButtonReleased(mouse::Button::Left));
            assert!(released.iter().any(|m|matches!(m,Message::BoardPlayBack)));
        }
        let db=&a.project.as_ref().unwrap().db;
        assert_eq!(db.list_board_cards(b).unwrap(),cards);
        assert_eq!(db.list_board_connections(b).unwrap(),edges);
    }

    #[test]
    fn old_jump_without_opt_in_is_unchanged_and_old_route_survives_first_option() {
        let (_d,mut a,b)=fixture();let db=&a.project.as_ref().unwrap().db;
        let s=db.create_board_card(b,"Шлюз","jump",10.,30.).unwrap();
        let y=db.create_board_card(b,"Дом","ending",600.,100.).unwrap();
        let n=db.create_board_card(b,"Склад","ending",600.,350.).unwrap();
        let legacy=db.create_board_connection(b,s,y,&ConnectionSpec{connection_type:"jump".into(),..Default::default()}).unwrap();
        db.create_board_connection(b,s,n,&ConnectionSpec{connection_type:"arrow".into(),..Default::default()}).unwrap();
        a.load_graph();let old_edges=a.graph_edges.clone();
        let frame=|a:&App|PlaySession::new(&a.graph_cards,&a.graph_edges,&[],s).unwrap().frame();
        assert_eq!(frame(&a).choices.len(),1);assert_eq!(frame(&a).choices[0].edge_id,legacy);
        send(&mut a,Message::BoardAddOption(s));send(&mut a,Message::BoardQuickAnswer("Дом".into()));send(&mut a,Message::BoardQuickSave);
        assert!(a.quick_edit_open());assert!(a.status.contains("существует"));
        send(&mut a,Message::BoardQuickAnswer("К соседу".into()));send(&mut a,Message::BoardQuickSave);
        assert!(!a.quick_edit_open());assert_eq!(a.graph_edges,old_edges);
        a.drop_named_choice(s,"К соседу",n,None,None);
        let f=frame(&a);assert_eq!(f.choices.len(),2);assert!(f.choices.iter().any(|e|e.edge_id==legacy));
        assert!(f.choices.iter().any(|c|c.target_id==n && c.label=="К соседу"));
        assert!(!f.choices.iter().any(|c|c.label=="Склад"));
    }

    #[test]
    fn old_edge_only_routes_stay_before_appended_answers_in_canvas_and_player() {
        let (_d,mut a,b)=fixture();let db=&a.project.as_ref().unwrap().db;
        let s=db.create_board_card(b,"Маршруты","jump",0.,0.).unwrap();
        let ends=(1..=10).map(|i|db.create_board_card(b,&format!("Финал {i}"),"ending",650.,i as f64*270.).unwrap()).collect::<Vec<_>>();
        let names=(1..=10).map(|i|format!("Дорога {i}")).collect::<Vec<_>>();
        for i in 0..8 {
            db.create_board_connection(b,s,ends[i],&ConnectionSpec{connection_type:"jump".into(),label:names[i].clone(),..Default::default()}).unwrap();
        }
        let old=db.list_board_connections(b).unwrap();a.load_graph();
        for i in 8..10 {
            send(&mut a,Message::BoardAddOption(s));send(&mut a,Message::BoardQuickAnswer(names[i].clone()));send(&mut a,Message::BoardQuickSave);
            a.drop_named_choice(s,&names[i],ends[i],Some(board_cards::CHOICE_ROW_ANCHOR),Some("left"));
        }
        assert_eq!(&a.graph_edges[..8],old.as_slice());
        let shown=board_cards::answer_entries(&a.graph_cards[0],&a.graph_cards,&a.graph_edges);
        assert_eq!(shown.into_iter().map(|(s,_)|s).collect::<Vec<_>>(),names);
        let frame=PlaySession::new(&a.graph_cards,&a.graph_edges,&[],s).unwrap().frame();
        assert_eq!(frame.choices.into_iter().map(|c|c.label).collect::<Vec<_>>(),names);
    }

}
