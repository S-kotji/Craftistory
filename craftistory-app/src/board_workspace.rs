//! Интерактивная доска. Состояние предпросмотра живёт только в памяти окна.
use super::*;
use crate::i18n_catalog::{t,f,UiKey,localized_text};
use iced::widget::column;
use craftistory_core::story_graph::{infer_connection_type, normalize_choice_options};
use craftistory_core::story_play::{PlaySession, PlayStatus};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct NodeTypeChoice{key:&'static str,label:&'static str}
impl std::fmt::Display for NodeTypeChoice{
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.write_str(self.label)}
}
pub(super) enum BoardPreview {
    Choose{ids:Vec<i64>,selected:i64,request:u64},
    Reading { session: PlaySession, route: Vec<i64> },
}

/// Use the same fit scale when evaluating a proposed layout and when the
/// saved layout is actually displayed. Type labels have an 11px floor.
fn fit_scale(viewport:Size, width:f32, height:f32)->f32{
    let (w,h)=(viewport.width.max(48.),viewport.height.max(48.));
    let height=height.max(1.);
    clamp_board_zoom(((w-40.)/width.max(1.))
        .min((h-40.)/(height+board_cards::TITLE_BAND_H))
        .min((h-40.-board_cards::TITLE_MIN_SCREEN)/height).min(1.25))
}

/// Prefer the original compact arrangement. Only if it hides external type
/// labels at the actual fit scale, evaluate a few bounded vertical clearances.
/// This changes no card dimensions, ports, edge semantics or row contents.
pub(super) fn arrange_with_label_clearance(cards:&[BoardCard], edges:&[BoardConnection], viewport:Size)
    ->HashMap<i64,(f64,f64)>
{
    let options=FlowLayoutOptions{start_x:80.,start_y:80.,column_gap:0.,row_gap:0.};
    let sizes:HashMap<_,_>=cards.iter().map(|c|(c.id,board_adaptive_canvas::footprint(c))).collect();
    let plan=|extra:f64|calculate_mixed_board_layout_with_sizes(cards,edges,options,|card|{
        let size=sizes[&card.id];(size.width as f64,size.height as f64+extra)
    });
    let mut chosen=plan(0.);
    if chosen.len()!=cards.len()||cards.len()<2{return chosen;}
    // Work on a private geometry snapshot, never on the active/DB rows.
    let mut geometry=cards.to_vec();
    let mut score=|positions:&HashMap<i64,(f64,f64)>|->Option<usize>{
        if positions.len()!=geometry.len(){return None;}
        let (mut l,mut t,mut r,mut b)=(f32::INFINITY,f32::INFINITY,f32::NEG_INFINITY,f32::NEG_INFINITY);
        for c in &mut geometry {
            (c.x,c.y)=*positions.get(&c.id)?;
            let size=sizes[&c.id];let(x,y)=(c.x as f32,c.y as f32);
            l=l.min(x);t=t.min(y);r=r.max(x+size.width);b=b.max(y+size.height);
        }
        let z=fit_scale(viewport,r-l,b-t);
        let (w,h)=(viewport.width.max(48.),viewport.height.max(48.));
        let padding=board_cards::title_padding(z);
        // Keep the compact result on huge boards which cannot all fit at
        // minimum zoom. Never trade visible bodies for visible labels.
        if (r-l)*z>w || (b-t)*z+padding>h{return None;}
        let offset=((w-(r-l)*z)*0.5-l*z,(h-(b-t)*z+padding)*0.5-t*z);
        let visible=Rectangle::with_size(Size::new(w,h));
        let occlusion=BoardLabelOcclusion::new(&geometry,z);
        Some(geometry.iter().enumerate().filter(|(index,c)|{
            board_cards::external_title(c,z).is_some_and(|title|{
                !occlusion.intersects_except(title.rect,Some(*index)) &&
                visible.contains(Point::new(title.rect.x+offset.0,title.rect.y+offset.1)) &&
                visible.contains(Point::new(title.rect.x+title.rect.width+offset.0-0.01,
                    title.rect.y+title.rect.height+offset.1-0.01))
            })
        }).count())
    };
    let Some(mut best)=score(&chosen)else{return chosen;};
    if best==cards.len(){return chosen;}
    // Smallest successful reserve wins a tie. The final bound covers the
    // fixed-screen title even close to minimum zoom; no endless reflow as
    // added clearance lowers the fit scale.
    for extra in [24.,48.,88.]{
        let candidate=plan(extra);
        if let Some(visible)=score(&candidate){
            if visible>best{chosen=candidate;best=visible;}
            if best==cards.len(){break;}
        }
    }
    chosen
}

const HANDLE_RADIUS_PX: f32 = 13.;
const SNAP_RADIUS_PX: f32 = 13.;
const BOARD_SIDES: [&str; 4] = ["right","left","top","bottom"];

fn nearest_card_port_where(card:&BoardCard,at:Point,eligible:impl Fn(&BoardCard,&str)->bool)->Option<(f32,&'static str)> {
    BOARD_SIDES.into_iter().filter(|anchor|eligible(card,anchor)).map(|anchor| {
        let p=graph_anchor_point(card,anchor);
        ((at.x-p.x).hypot(at.y-p.y),anchor)
    }).min_by(|a,b|a.0.total_cmp(&b.0))
}
fn nearest_card_port(card:&BoardCard,at:Point)->(f32,&'static str) {
    nearest_card_port_where(card,at,|_,_|true).expect("four anchors")
}

pub(super) fn nearest_card_side(card:&BoardCard,at:Point)->&'static str {nearest_card_port(card,at).1}
pub(super) fn near_card(card:&BoardCard,at:Point,zoom:f32)->bool {
    Rectangle::new(Point::new(card.x as f32,card.y as f32),card_size(card))
        .expand(20./zoom.max(0.01)).contains(at)
}

fn visible_gap_port_where(cards:&[BoardCard],at:Point,radius:f32,eligible:impl Fn(&BoardCard,&str)->bool)->Option<(i64,&'static str)> {
    let mut best=None::<(f32,i64,&'static str)>;
    for (index,card) in cards.iter().enumerate().rev() {
        let Some((distance,anchor))=nearest_card_port_where(card,at,&eligible) else{continue;};
        if distance>radius||best.is_some_and(|(d,_,_)|distance>=d){continue;}
        let p=graph_anchor_point(card,anchor);
        // Prefer closest visible port, tie keeps topmost card.
        if cards[index+1..].iter().any(|above|node_contains(above,p)){continue;}
        best=Some((distance,card.id,anchor));
    }
    best.map(|(_,id,anchor)|(id,anchor))
}

fn visible_gap_port(cards:&[BoardCard],at:Point,radius:f32)->Option<(i64,&'static str)> {
    visible_gap_port_where(cards,at,radius,|_,_|true)
}

/// Both pointer hit-testing and painted port affordances use exactly this
/// candidate set. Disabled source ports cannot mask a nearby eligible port.
pub(super) fn board_port_at_where(cards:&[BoardCard],at:Point,zoom:f32,eligible:impl Fn(&BoardCard,&str)->bool)->Option<(i64,&'static str)> {
    let radius=HANDLE_RADIUS_PX/zoom.max(0.01);
    if let Some(card)=cards.iter().rev().find(|c|node_contains(c,at)){
        let (dist,anchor)=nearest_card_port_where(card,at,&eligible)?;
        return (dist<=radius).then_some((card.id,anchor));
    }
    visible_gap_port_where(cards,at,radius,eligible)
}
pub(super) fn board_port_at(cards:&[BoardCard],at:Point,zoom:f32)->Option<(i64,&'static str)> {
    board_port_at_where(cards,at,zoom,|_,_|true)
}
pub(super) fn board_target_at(cards: &[BoardCard], at: Point, zoom: f32, src: i64) -> Option<(i64,&'static str)> {
    let radius=SNAP_RADIUS_PX/zoom.max(0.01);
    if let Some(target)=cards.iter().rev().find(|c|node_contains(c,at)) {
        let (dist,anchor)=nearest_card_port(target,at);
        let source=cards.iter().find(|c|c.id==src)?;
        // A body always belongs to its topmost card, even when a neighbor's port is closer.
        return Some((target.id,if dist<=radius {anchor} else {graph_anchor_pair(source,target).1}));
    }
    visible_gap_port(cards,at,radius)
}

pub(super) struct CableTarget {
    pub id: i64,
    pub anchor: &'static str,
    pub error: Option<UiKey>,
}

pub(super) fn cable_target(cards: &[BoardCard], edges: &[BoardConnection], point: Point, z: f32, src: i64, source_anchor:Option<&str>) -> Option<CableTarget> {
    let (id,anchor)=board_target_at(cards,point,z,src)?;
    Some(CableTarget {id,anchor,error:link_candidate_with_anchor(cards,edges,src,id,source_anchor).err()})
}

#[derive(Clone, Copy, Debug,PartialEq)]
pub(super) struct BoardCableMenu {
    pub from: i64,
    pub board_id: i64,
    pub source_anchor: &'static str,
    pub target_anchor: &'static str,
    pub drop: Point,
}

pub(super) fn cable_spawn_position(cards: &[BoardCard], menu: BoardCableMenu, kind: &str) -> Option<(f64,f64)> {
    let (width,height) = new_story_dimensions(kind)?;
    if !BOARD_SIDES.contains(&menu.target_anchor) { return None; }
    // Place the *painted port*, not the midpoint of the stored rectangle,
    // under the drop. E.g. the ending reserves space above its body for the
    // flag, and the hub routes through a diamond rather than its lower panel.
    // Reuse the same geometry used for painting, snapping and saved edges.
    let prototype = BoardCard {card_type:kind.into(),width,height,..Default::default()};
    let anchor = graph_anchor_point(&prototype,menu.target_anchor);
    let extent = card_size(&prototype);
    let (w,h)=(extent.width as f64,extent.height as f64);
    let (x,y)=(menu.drop.x as f64-anchor.x as f64,menu.drop.y as f64-anchor.y as f64);
    if !x.is_finite() || !y.is_finite() { return None; }
    let covered = cards.iter().any(|c| {
        let size=board_adaptive_canvas::footprint(c);
        x<c.x+size.width as f64+5. && x+w+5.>c.x &&
            y<c.y+size.height as f64+5. && y+h+5.>c.y
    });
    (!covered).then_some((x,y))
}

pub(super) fn cable_spawn_menu(cards: &[BoardCard], edges: &[BoardConnection], from: i64, anchor: &'static str, drop: Point, z: f32) -> Option<BoardCableMenu> {
    let source=cards.iter().find(|c|c.id==from)?;
    if story_node_type(&source.card_type).is_none() || source.card_type=="ending" { return None; }
    if source.card_type=="condition" && connection_kind(source,edges,Some(anchor))=="next" { return None; }
    let active=graph_anchor_point(source,anchor);
    if (drop.x-active.x).hypot(drop.y-active.y)*z < 15. { return None; }
    // Keep the drop point anchored. Try the facing side first; only flip to a
    // different side when fitting a new rectangle would cover an existing card.
    let preferred=opposite_graph_anchor(anchor);
    std::iter::once(preferred).chain(BOARD_SIDES.into_iter().filter(|s|*s!=preferred))
        .map(|target_anchor|BoardCableMenu {from,board_id:source.board_id,source_anchor:anchor,target_anchor,drop})
        .max_by_key(|menu| {
            let room=["scene","choice","ending"].into_iter().filter(|kind|cable_spawn_position(cards,*menu,kind).is_some()).count();
            (room,menu.target_anchor==preferred,std::cmp::Reverse(BOARD_SIDES.iter().position(|a|*a==menu.target_anchor)))
        }).filter(|menu|["scene","choice","ending"].into_iter().any(|kind|cable_spawn_position(cards,*menu,kind).is_some()))
}

// Legacy files can contain several meaningful links to the same destination; only
// block an identical transition, not just a pair of endpoints.
pub(super) fn connection_kind(source:&BoardCard,edges:&[BoardConnection],anchor:Option<&str>)->&'static str{
    if source.card_type=="condition"{
        let desired=match anchor{Some("left")=>Some("true"),Some("right")=>Some("false"),_=>None};
        if let Some(kind)=desired{
            return if edges.iter().any(|e|e.source_card_id==source.id && e.connection_type==kind){"next"}else{kind};
        }
    }
    infer_connection_type(source,edges)
}
pub(super) fn link_candidate(cards: &[BoardCard], edges: &[BoardConnection], src: i64, dst: i64) -> Result<(&'static str,String),UiKey> {
    link_candidate_with_anchor(cards,edges,src,dst,None)
}
pub(super) fn link_candidate_with_anchor(cards: &[BoardCard], edges: &[BoardConnection], src: i64, dst: i64, source_anchor:Option<&str>) -> Result<(&'static str,String),UiKey> {
    if src == dst { return Err(UiKey::BoardACardCannotConnectToItself); }
    let source = cards.iter().find(|c| c.id == src).ok_or(UiKey::BoardSourceCardNotFound)?;
    let target = cards.iter().find(|c| c.id == dst).ok_or(UiKey::BoardTargetCardNotFound)?;
    if source.board_id != target.board_id { return Err(UiKey::BoardCardsAreOnDifferentBoards); }
    let kind = connection_kind(source,edges,source_anchor);
    if source.card_type == "ending" { return Err(UiKey::BoardEndingsCannotHaveOutgoingTransitions); }
    if source.card_type == "condition" && kind == "next" { return Err(UiKey::BoardThisConditionBranchIsAlreadyConnected); }
    let label = if kind == "choice" {
        if board_options::can_grow(source,cards,edges).is_err() &&
            board_options::unbound_count(source,cards,edges)==0 {
            return Err(UiKey::BoardTheCardAlreadyHasTenOptions);
        }
        let values = card_field_values(&source.extra_json);
        let options = normalize_choice_options(values.get("choice_options").unwrap_or(&Value::Null));
        let next = options.iter().find(|o| !edges.iter().any(|e| {
            if e.source_card_id != src || e.board_id != source.board_id { return false; }
            let Some(destination)=cards.iter().find(|c|c.id==e.target_card_id && c.board_id==source.board_id && story_node_type(&c.card_type).is_some()) else { return false; };
            effective_choice_label(e,destination).trim().to_lowercase()==o.to_lowercase()
        }));
        if !options.is_empty() && next.is_none() { return Err(UiKey::BoardAllAnswersAreAlreadyConnectedAddAnOptionTo); }
        next.cloned().unwrap_or_else(|| {
            let fields = card_field_values(&target.extra_json);
            fields.get("menu_text").and_then(Value::as_str).filter(|s|!s.trim().is_empty())
                .map(str::to_owned).unwrap_or_else(|| target.title.trim().to_string())
        })
    } else { String::new() };
    if edges.iter().any(|e| e.source_card_id == src && e.target_card_id == dst && e.board_id == source.board_id &&
        if kind=="choice" {
            effective_choice_label(e,target).trim().to_lowercase()==label.trim().to_lowercase()
        } else {
            e.connection_type == kind || (kind == "next" && matches!(e.connection_type.as_str(),"arrow"|""))
        }) {
        return Err(UiKey::BoardThisConnectionAlreadyExists);
    }
    Ok((kind,label))
}

pub(super) fn effective_choice_label(edge:&BoardConnection,target:&BoardCard)->String {
    if !edge.label.trim().is_empty() { return edge.label.trim().into(); }
    let title=target.title.trim();
    let title=if title.is_empty() {story_node_type(&target.card_type).map_or("Карточка",|t|t.title)} else {title};
    match edge.connection_type.as_str() {
        "true" => format!("Да: {title}"),
        "false" => format!("Нет: {title}"),
        _ => title.into(),
    }
}

pub(super) fn is_edit(m:&Message)->bool {
    use Message::*;
    matches!(m, GraphPress{..}|GraphPortPress{..}|BoardChoicePortPress{..}|BoardCardAction{..}|BoardNoteEdit(_)|GraphCableLeave|GraphCableSpawn(_)|GraphCableCancel|GraphRelease|GraphDrop{..}|GraphMove{..}|GraphBandStart{..}|
        GraphZoomAt{..}|BoardFit|GraphPanStart{..}|GraphPanMove{..}|GraphPanEnd|BoardQuickSelect(_)|
        BoardAddOption(_)|BoardEditOption(_,_)|DeleteSelectedEdge|BoardDeleteEdge(_)|OpenCardEdit|CardEditSave|CardEditCancel|CardEditDiscard|BoardSetCardType{..}|BoardSetEdgeType{..}|
        BoardSetEdgeAnchors{..}|BoardEdgeLabelOpen(_)|EdgeLabelSave|BoardAddCard(_)|DialogueImportCreate|CardVarsOpen(_)|CardVarsAction{..}|
        BoardQuickAdd{..}|BoardQuickRename(_)|BoardQuickEditAnswer(_)|BoardQuickTitle(_)|BoardQuickTitleDone|BoardQuickAnswer(_)|BoardQuickSave|BoardQuickCancel|
        CtxAction(super::CtxAction::ObjAddToBoard{..}|super::CtxAction::BoardDelete{..}|super::CtxAction::BoardLinkSelectedWorld|super::CtxAction::BoardUnlinkWorld,_)|
        Tool(super::Tool::Link|super::Tool::AddNode|super::Tool::DeleteNode|super::Tool::FlowLayout|super::Tool::ChoiceBranches|super::Tool::BoardZoomIn|super::Tool::BoardZoomOut|super::Tool::BoardZoomReset)|
        MenuItem(super::Tool::Link|super::Tool::AddNode|super::Tool::DeleteNode|super::Tool::FlowLayout|super::Tool::ChoiceBranches|super::Tool::BoardZoomIn|super::Tool::BoardZoomOut|super::Tool::BoardZoomReset))
}

fn reader_expression_message(error:&craftistory_core::story_play::ExpressionDiagnostic)->String{
    use craftistory_core::story_play::ExpressionDiagnostic::*;
    use crate::i18n_catalog::{UiKey,t,f};
    match error{
        NumberRange=>t(UiKey::StoryExprNumberRange).into(),
        InvalidNumber(s)=>f(UiKey::StoryExprInvalidNumber,&[("s",s)]),
        BooleanExpected=>t(UiKey::StoryExprBooleanExpected).into(),
        UnknownType(kind)=>f(UiKey::StoryExprUnknownType,&[("kind",kind)]),
        TooLong=>t(UiKey::StoryExprTooLong).into(),
        TooComplex=>t(UiKey::StoryExprTooComplex).into(),
        EscapeInvalid=>t(UiKey::StoryExprEscapeInvalid).into(),
        UnclosedQuote=>t(UiKey::StoryExprUnclosedQuote).into(),
        UnsupportedSymbol(other)=>f(UiKey::StoryExprUnsupportedSymbol,&[("other",other)]),
        DifferentTypes=>t(UiKey::StoryExprDifferentTypes).into(),
        OrderingOnlyNumbers=>t(UiKey::StoryExprOrderingOnlyNumbers).into(),
        ClosingParenExpected=>t(UiKey::StoryExprClosingParenExpected).into(),
        ValueExpected=>t(UiKey::StoryExprValueExpected).into(),
        UnknownVariableN(n)=>f(UiKey::StoryExprUnknownVariableN,&[("n",n)]),
        VariableOrValueExpected=>t(UiKey::StoryExprVariableOrValueExpected).into(),
        ParenDepth=>t(UiKey::StoryExprParenDepth).into(),
        ExtraClosingParen=>t(UiKey::StoryExprExtraClosingParen).into(),
        TrailingUnsupported=>t(UiKey::StoryExprTrailingUnsupported).into(),
        AssignmentExpected=>t(UiKey::StoryExprAssignmentExpected).into(),
        UnknownVariableName(name)=>f(UiKey::StoryExprUnknownVariableName,&[("name",name)]),
        AssignmentTypeChange=>t(UiKey::StoryExprAssignmentTypeChange).into(),
        NumericOps=>t(UiKey::StoryExprNumericOps).into(),
        ActionOps=>t(UiKey::StoryExprActionOps).into()
    }
}
fn reader_diagnostic_message(error:&craftistory_core::story_play::PlayDiagnostic)->String{
    use craftistory_core::story_play::PlayDiagnostic::*;
    use crate::i18n_catalog::{UiKey,t,f};
    match error{
        ExtraFieldsUnreadable=>t(UiKey::StoryCoreExtraFieldsUnreadable).into(),
        DialogueUnreadable=>t(UiKey::StoryCoreDialogueUnreadable).into(),
        EdgeInvalidTarget(id)=>f(UiKey::StoryCoreEdgeInvalidTarget,&[("p0",&id.to_string())]),
        OptionNoTransition(opt)=>f(UiKey::StoryCoreOptionNoTransition,&[("opt",opt)]),
        EndingOutgoingIgnored=>t(UiKey::StoryCoreEndingOutgoingIgnored).into(),
        AmbiguousVariable(name)=>f(UiKey::StoryCoreAmbiguousVariable,&[("p0",name)]),
        InvalidVariableName(name)=>f(UiKey::StoryCoreInvalidVariableName,&[("p0",name)]),
        VariableDiagnostic(name,e)=>f(UiKey::StoryCoreVariableDiagnostic,&[("p0",name),("e",&reader_expression_message(e))]),
        MissingAction=>t(UiKey::StoryCoreMissingAction).into(),
        ActionFailed(e)=>f(UiKey::StoryCoreActionFailed,&[("e",&reader_expression_message(e))]),
        ConditionFailed(e)=>f(UiKey::StoryCoreConditionFailed,&[("e",&reader_expression_message(e))]),
        MultipleOutcomes=>t(UiKey::StoryCoreMultipleOutcomes).into(),
        MissingTrue=>t(UiKey::StoryCoreMissingTrue).into(),
        MissingFalse=>t(UiKey::StoryCoreMissingFalse).into(),
        MissingJump=>t(UiKey::StoryCoreMissingJump).into(),
        NoContinuation=>t(UiKey::StoryCoreNoContinuation).into(),
        TransitionLimit(n)=>f(UiKey::StoryCoreTransitionLimit,&[("p0",&n.to_string())]),
        SelectStart=>t(UiKey::StoryCoreSelectStart).into(),
        DuplicateNode(id)=>f(UiKey::StoryCoreDuplicateNode,&[("p0",&id.to_string())]),
        DuplicateEdge(id)=>f(UiKey::StoryCoreDuplicateEdge,&[("p0",&id.to_string())]),
        BranchUnavailable=>t(UiKey::StoryCoreBranchUnavailable).into()
    }
}
fn reader_fallback_title(kind:&str)->&'static str{
    use crate::i18n_catalog::{UiKey,t};
    t(match kind{"scene"=>UiKey::BoardCardTypeScene,"dialogue"=>UiKey::BoardDialogueType,"line"=>UiKey::BoardDialogueLine,"choice"=>UiKey::BoardCardTypeChoice,"condition"=>UiKey::BoardCondition,"instruction"=>UiKey::BoardAction,"jump"=>UiKey::BoardTransition,"hub"=>UiKey::BoardHubType,"ending"=>UiKey::BoardCardTypeEnding,_=>UiKey::StoryCoreFallbackNode})
}
fn reader_title(session:&PlaySession,id:i64)->String{
    use craftistory_core::story_play::PlayTitle;
    match session.title_source(id){
        Some(PlayTitle::Authored(title))=>title.into(),
        Some(PlayTitle::Fallback(kind))=>reader_fallback_title(kind).into(),
        None=>crate::i18n_catalog::t(crate::i18n_catalog::UiKey::StoryCoreFallbackNode).into(),
    }
}
fn reader_choice(session:&PlaySession,option:&craftistory_core::story_play::PlayChoice)->String{
    use craftistory_core::story_play::PlayChoiceSource;
    use crate::i18n_catalog::{UiKey,f};
    match session.choice_source(option.edge_id){
        Some(PlayChoiceSource::Generated{kind,target_id})=>{
            let title=reader_title(session,target_id);
            match kind{"true"=>f(UiKey::StoryCoreFallbackYes,&[("title",&title)]),"false"=>f(UiKey::StoryCoreFallbackNo,&[("title",&title)]),_=>title}
        }
        Some(PlayChoiceSource::Authored(label))=>label.into(),
        None=>option.label.clone()
    }
}

impl App {
    pub(super) fn cancel_board_link(&mut self) {
        self.board_ux.native_graph_gesture=None;
        self.link_mode = false; self.link_from = None;
        self.port_from = None; self.port_pointer = None; self.board_port_anchor = None; self.board_cable_menu = None; self.choice_cable_label=None;
    }

    pub(super) fn connect_board_cards(&mut self, src:i64, dst:i64, sa:Option<&'static str>, ta:Option<&'static str>) {
        let (kind,label) = match link_candidate_with_anchor(&self.graph_cards,&self.graph_edges,src,dst,sa) {
            Ok(x)=>x,
            Err(e)=>{ self.set_notice_label(crate::i18n_notice::Kind::General,e); if self.link_mode { self.link_from=Some(src); } return; }
        };
        let Some(p) = &self.project else { return };
        let a = self.graph_cards.iter().find(|c|c.id==src).unwrap();
        let b = self.graph_cards.iter().find(|c|c.id==dst).unwrap();
        let (auto_s,auto_t)=graph_anchor_pair(a,b);
        let message = format!("{} → {}{}", a.title, b.title, if !label.is_empty() {format!(" · {label}")} else { String::new() });
        let spec=ConnectionSpec {connection_type:kind.into(),label,source_anchor:if a.card_type=="condition"&&kind=="true"{"left"}else if a.card_type=="condition"&&kind=="false"{"right"}else{sa.unwrap_or(auto_s)}.into(),target_anchor:ta.unwrap_or(auto_t).into()};
        match p.db.create_board_connection(a.board_id,src,dst,&spec) {
            Ok(id)=>{ self.cancel_board_link(); self.select_board_edge(id); self.load_graph(); self.set_notice_arg(crate::i18n_notice::Kind::General,crate::i18n_notice::Arg::literal(message)); }
            Err(e)=>{self.set_notice_args(crate::i18n_notice::Kind::General,UiKey::BoardCouldNotSaveConnectionE,vec![("e",crate::i18n_core_error::core_error_arg(&e))]); if self.link_mode {self.link_from=Some(src);} }
        }
    }

    pub(super) fn board_view_origin(&self)->(f64,f64) {
        let p=graph_screen_to_model(Point::new(30.,28.+board_cards::title_padding(self.board_zoom)),self.board_zoom,self.graph_offset);
        (p.x as f64,p.y as f64)
    }
    pub(super) fn board_free_position(&self,(mut x,y):(f64,f64))->(f64,f64) {
        // Find an unoccupied slot even when existing cards have custom dimensions.
        loop {
            let right=self.graph_cards.iter().filter(|c| {
                let s=board_adaptive_canvas::footprint(c); x<c.x+s.width as f64+30. && x+390.>c.x && y<c.y+s.height as f64+26. && y+256.>c.y
            }).map(|c|c.x+card_size(c).width as f64+42.).fold(x,f64::max);
            if right<=x { return (x,y); } x=right;
        }
    }
    pub(super) fn fit_board(&mut self) {
        self.board_entry_fit_pending=None;
        let viewport = self.board_viewport.get().unwrap_or_else(|| Size::new(
            self.pane_width(PaneKind::Editor).unwrap_or_else(|| self.editor_width()),
            self.window_h - 200.,
        ));
        self.fit_board_to_view(viewport,false);
    }

    /// The new workspace starts with a conservative fit even before the
    /// renderer measures its canvas; the first real measurement may center
    /// it more precisely. Do not retain the old board's cached dimensions.
    pub(super) fn fit_board_on_entry(&mut self) {
        self.board_entry_fit_pending=None;
        self.board_viewport.set(None);
        if self.graph_cards.is_empty(){
            self.board_zoom=1.;self.graph_offset=(0.,0.);return;
        }
        let provisional=Size::new(
            (self.pane_width(PaneKind::Editor).unwrap_or_else(||self.editor_width())-16.).max(48.),
            (self.window_h-250.).max(48.)
        );
        self.fit_board_to_view(provisional,true);
        self.board_entry_fit_pending=Some((self.board_zoom,self.graph_offset));
    }

    pub(super) fn finish_board_entry_fit(&mut self) {
        let Some(initial)=self.board_entry_fit_pending else{return;};
        if !self.graph_view || (self.board_zoom,self.graph_offset)!=initial
            || self.graph_pan_last.is_some() || self.drag.is_some() || self.selected.is_some()
            || self.ctx.is_some() || self.board_preview.is_some() || self.world_drag.is_some()
            || self.board_ux.field_picker.is_some() || self.board_ux.adaptive_confirm.is_some() || self.card_edit.is_some() {
            self.board_entry_fit_pending=None;return;
        }
        let Some(viewport)=self.board_viewport.get() else{return;};
        self.board_entry_fit_pending=None;
        self.fit_board_to_view(viewport,true);
    }

    fn fit_board_to_view(&mut self,viewport:Size,actual_title_bounds:bool) {
        if self.graph_cards.is_empty() {return;}
        let (mut l,mut t,mut r,mut b)=(f32::INFINITY,f32::INFINITY,f32::NEG_INFINITY,f32::NEG_INFINITY);
        for c in &self.graph_cards {
            let (x,y)=(c.x as f32,c.y as f32); let size=board_adaptive_canvas::footprint(c);
            if !x.is_finite() || !y.is_finite() {continue;}
            l=l.min(x);t=t.min(y);r=r.max(x+size.width);b=b.max(y+size.height);
        }
        if !l.is_finite() {return;}
        let (w,h) = (viewport.width.max(48.),viewport.height.max(48.));
        // Preserve the overview's preferred upper target of 125%, but use
        // the same valid range as the wheel and footer controls.
        let zoom=fit_scale(viewport,r-l,b-t);
        self.board_zoom=zoom;
        if actual_title_bounds {
            // The zoom uses conservative title padding; center the exact
            // union of body rectangles and painted exterior labels (including
            // hub/ending labels attached to their rectangular bodies).
            let(mut left,mut top,mut right,mut bottom)=(l*zoom,t*zoom,r*zoom,b*zoom);
            for card in &self.graph_cards {
                if let Some(label)=board_cards::external_title(card,zoom) {
                    let rect=label.rect;
                    if [rect.x,rect.y,rect.width,rect.height].into_iter().all(f32::is_finite){
                        left=left.min(rect.x);top=top.min(rect.y);right=right.max(rect.x+rect.width);bottom=bottom.max(rect.y+rect.height);
                    }
                }
            }
            self.graph_offset=((w-right-left)*0.5,(h-bottom-top)*0.5);
        }else{
            let padding=board_cards::title_padding(zoom);
            self.graph_offset=((w-(r-l)*zoom)*0.5-l*zoom,(h-(b-t)*zoom+padding)*0.5-t*zoom);
        }
        // At the existing minimum zoom a very sparse board may span many
        // viewports. Centering its enclosing rectangle can land in a
        // completely empty gap, even though its actual cards are usable.
        // Preserve the overview whenever at least one complete card fits;
        // otherwise center an authored card, preferring the current
        // selection (explicit Fit) and then the stable first card on entry.
        if zoom==BOARD_ZOOM_MIN {
            let footprint=|card:&BoardCard|->Option<Rectangle>{
                let size=board_adaptive_canvas::footprint(card);
                let(mut left,mut top)=(card.x as f32*zoom,card.y as f32*zoom);
                let(mut right,mut bottom)=(left+size.width*zoom,top+size.height*zoom);
                if let Some(title)=board_cards::external_title(card,zoom){
                    let rect=title.rect;
                    if [rect.x,rect.y,rect.width,rect.height].into_iter().all(f32::is_finite){
                        left=left.min(rect.x);top=top.min(rect.y);right=right.max(rect.x+rect.width);bottom=bottom.max(rect.y+rect.height);
                    }
                }
                [left,top,right,bottom].into_iter().all(f32::is_finite).then(||Rectangle::new(Point::new(left,top),Size::new(right-left,bottom-top)))
            };
            let visible=self.graph_cards.iter().filter_map(footprint).any(|rect|{
                let x=rect.x+self.graph_offset.0;let y=rect.y+self.graph_offset.1;
                x>=0.&&y>=0.&&x+rect.width<=w&&y+rect.height<=h
            });
            if !visible{
                let target=self.selected.and_then(|id|self.graph_cards.iter().find(|c|c.id==id)).and_then(footprint)
                    .or_else(||self.graph_cards.iter().filter_map(|c|footprint(c).map(|rect|(c.id,rect))).min_by_key(|(id,_)|*id).map(|(_,rect)|rect));
                if let Some(rect)=target{
                    self.graph_offset=((w-rect.width)*0.5-rect.x,(h-rect.height)*0.5-rect.y);
                }
            }
        }
    }
    pub(super) fn board_card_fully_visible(&self,id:i64)->bool {
        let Some(view)=self.board_viewport.get() else{return false;};
        let Some(card)=self.graph_cards.iter().find(|c|c.id==id) else{return false;};
        let z=self.board_zoom;
        let size=board_adaptive_canvas::footprint(card);
        let point=graph_model_to_screen(Point::new(card.x as f32,card.y as f32),z,self.graph_offset);
        let body=Rectangle::new(point,Size::new(size.width*z,size.height*z));
        let within=|r:Rectangle|r.x>=0.&&r.y>=0.&&r.x+r.width<=view.width&&r.y+r.height<=view.height;
        within(body)&&board_cards::external_title(card,z).is_none_or(|t|within(Rectangle{
            x:t.rect.x+self.graph_offset.0,y:t.rect.y+self.graph_offset.1,..t.rect}))
    }
    pub(super) fn focus_board_card(&mut self,id:i64) {
        if self.graph_cards.len()<=5 {self.fit_board(); return;}
        if let Some(c)=self.graph_cards.iter().find(|c|c.id==id) {
            self.graph_offset=(30.-c.x as f32*self.board_zoom,28.+board_cards::title_padding(self.board_zoom)-c.y as f32*self.board_zoom);
        }
    }

    fn reader_error_notice(&mut self,diagnostic:&craftistory_core::story_play::PlayDiagnostic){
        use craftistory_core::story_play::PlayDiagnostic::*;
        use crate::i18n_catalog::UiKey;
        match diagnostic{
            SelectStart=>self.set_notice_label(i18n_notice::Kind::General,UiKey::StoryCoreSelectStart),
            DuplicateNode(id)=>self.set_notice(i18n_notice::Kind::General,UiKey::StoryCoreDuplicateNode,&[("p0",&id.to_string())]),
            DuplicateEdge(id)=>self.set_notice(i18n_notice::Kind::General,UiKey::StoryCoreDuplicateEdge,&[("p0",&id.to_string())]),
            BranchUnavailable=>self.set_notice_label(i18n_notice::Kind::General,UiKey::StoryCoreBranchUnavailable),
            other=>self.status=other.to_string(),
        }
    }
    pub(super) fn open_board_preview(&mut self) -> Task<Message> {
        if !self.graph_view || self.project.is_none() || self.graph_cards.is_empty() {
            self.set_notice_label(i18n_notice::Kind::General,i18n_catalog::UiKey::StoryReaderNeedsFirstScene); return Task::none();
        }
        if self.card_edit.is_some() || self.edge_edit.is_some() || self.dialogue_import_open || self.vars_open {
            self.set_notice_label(i18n_notice::Kind::General,i18n_catalog::UiKey::StoryReaderFinishEdits); return Task::none();
        }
        self.cancel_board_link(); self.flow_report=None; self.ctx=None;
        self.drag=None; self.graph_pan_last=None; self.board_band=None;
        let roots=PlaySession::starts(&self.graph_cards,&self.graph_edges);
        match roots.as_slice() {
            [id]=>{let id=*id;self.start_board_preview(id)}
            []=>{self.set_notice_label(i18n_notice::Kind::General,i18n_catalog::UiKey::StoryReaderNoNodes);Task::none()}
            _=>{
                static NEXT:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(1);
                let request=NEXT.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
                let selected=roots[0];
                self.board_preview=Some(BoardPreview::Choose{ids:roots,selected,request});
                self.set_notice_label(i18n_notice::Kind::General,i18n_catalog::UiKey::StoryReaderChooseStart);Self::board_reader_top()
            }
        }
    }

    /// The reader's scroll belongs to the displayed frame, not the previous
    /// scene. An actual successful navigation resets only this scrollable.
    fn board_reader_top() -> Task<Message> {
        scrollable::scroll_to(scrollable::Id::new("board-story-reader"),scrollable::AbsoluteOffset::default())
    }

    pub(super) fn choose_board_preview(&mut self,request:u64,id:i64){
        if !self.graph_view||self.project.is_none(){return;}
        if let Some(BoardPreview::Choose{ids,selected,request:current})=&mut self.board_preview{
            if *current==request&&ids.contains(&id)&&self.graph_cards.iter().any(|c|c.id==id){*selected=id;}
        }
    }
    pub(super) fn cancel_board_preview_choice(&mut self,request:u64){
        if matches!(self.board_preview.as_ref(),Some(BoardPreview::Choose{request:current,..})if *current==request){
            self.board_preview=None;self.set_notice_label(i18n_notice::Kind::General,i18n_catalog::UiKey::StoryReaderBoardEdit);
        }
    }
    pub(super) fn confirm_board_preview(&mut self,request:u64,id:i64)->Task<Message>{
        if matches!(self.board_preview.as_ref(),Some(BoardPreview::Choose{ids,selected,request:current})
            if *current==request&&*selected==id&&ids.contains(&id)){
            return self.start_board_preview(id);
        }
        Task::none()
    }
    pub(super) fn start_board_preview(&mut self,id:i64) -> Task<Message> {
        if self.project.is_none() || !self.graph_view {return Task::none();}
        match PlaySession::new_diagnostic(&self.graph_cards,&self.graph_edges,&self.variables,id) {
            Ok(session)=>{self.board_preview=Some(BoardPreview::Reading{session,route:vec![id]}); self.set_notice_label(i18n_notice::Kind::General,i18n_catalog::UiKey::StoryReaderNoWriteStatus);Self::board_reader_top()}
            Err(e)=>{self.reader_error_notice(&e);Task::none()}
        }
    }
    pub(super) fn board_preview_step(&mut self,id:i64) -> Task<Message> {
        if let Some(BoardPreview::Reading{session,route})=&mut self.board_preview {
            match session.advance_diagnostic(id) { Ok(())=>{route.push(session.frame().card_id);return Self::board_reader_top();}, Err(e)=>self.reader_error_notice(&e) }
        }
        Task::none()
    }
    pub(super) fn board_preview_back(&mut self) -> Task<Message> {
        if let Some(BoardPreview::Reading{session,route})=&mut self.board_preview {
            if session.back() {route.pop();return Self::board_reader_top();}
        }
        Task::none()
    }
    pub(super) fn board_preview_restart(&mut self) -> Task<Message> {
        if let Some(BoardPreview::Reading{session,route})=&mut self.board_preview {
            session.restart(); route.truncate(1);return Self::board_reader_top();
        }
        Task::none()
    }

    pub(super) fn graph_surface(&self)->Option<GraphSurface>{
        self.board_file_drop_scope().map(|file|GraphSurface{file,revision:self.board_ux.loaded_layout_revision})
    }
    pub(super) fn board_layout_message(&self,context:bool)->Message{
        self.board_file_drop_scope().map_or(Message::Noop,|scope|Message::BoardLayoutScoped{
            scope,revision:self.board_ux.loaded_layout_revision,context})
    }
    pub(super) fn board_tools(&self) -> Element<'_,Message> {
        if let Some(preview)=&self.board_preview {
            // Persistent navigation even while the story/choices extend
            // beyond the viewport. Keep the end-of-page controls as well,
            // where the reader naturally arrives after the last choice.
            let mut controls=row![i18n_catalog::localized_text(i18n_catalog::t(i18n_catalog::UiKey::StoryReaderTitle)).size(FONT_UI)].spacing(8).align_y(iced::alignment::Vertical::Center);
            match preview{
                BoardPreview::Reading{session,..}=>{
                    controls=controls.push(button(i18n_catalog::localized_text(i18n_catalog::t(i18n_catalog::UiKey::StoryReaderBack)).size(FONT_UI)).height(Length::Fixed(TOOL_BTN)).padding([4,10])
                        .style(ui_btn_style(false)).on_press_maybe(session.can_back().then_some(Message::BoardPlayBack)))
                        .push(text_btn(i18n_catalog::t(i18n_catalog::UiKey::StoryReaderRestart),Message::BoardPlayRestart)).push(text_btn(i18n_catalog::t(i18n_catalog::UiKey::StoryReaderExit),Message::BoardPlayExit));
                }
                BoardPreview::Choose{selected,request,..}=>{
                    controls=controls.push(text_btn(i18n_catalog::t(i18n_catalog::UiKey::MapCancel),Message::BoardPlayCancel{request:*request}))
                        .push(text_btn(i18n_catalog::t(i18n_catalog::UiKey::StoryReaderStart),Message::BoardPlayStart{request:*request,id:*selected}).style(ui_btn_style(true)));
                }
            }
            return self.aligned_toolbar_end(self.aligned_toolbar_start(self.tool_guide_button()).push(controls),self.tool_guide_button()).into();
        }
        if self.graph_cards.is_empty() && self.world_drag.is_none() { return self.aligned_toolbar_end(self.aligned_toolbar_start(self.tool_guide_button()),self.tool_guide_button()).into(); }
        let ib = |bytes,hint,message,active| outlined_icon_button(bytes,hint,message,active,TOOL_BTN,TOOL_BTN);
        let mut bar = row![
            ib(include_bytes!("../assets/icons/board-play.svg"),t(UiKey::BoardPlayThroughStory),Message::BoardPlayOpen,false),
            ib(include_bytes!("../assets/icons/board-validate.svg"),t(UiKey::BoardCheckBranchesAndConnectionsFindDeadEndsAndMissing),Message::Tool(Tool::FlowValidate),false),
            ib(ICON_LINK,t(UiKey::BoardDragTheCircleAtACardSEdgeTo),Message::Tool(Tool::Link),self.link_mode),
            ib(ICON_VIEW_GRID,t(UiKey::BoardFitEntireBoard),Message::BoardFit,false),
            ib(include_bytes!("../assets/icons/074-plot-auto-layout.svg"),t(UiKey::BoardArrangeCardsAutomaticallyByConnections),self.board_layout_message(false),false),
            ib(ICON_CARD_NEW,t(UiKey::BoardAddStandaloneCard),Message::BoardMore,self.board_author.more)
        ].spacing(TOOL_GAP).align_y(iced::alignment::Vertical::Center);
        if self.board_author.more {
            let entries=STORY_NODE_TYPES.iter().filter(|i|i.key!="line")
                .map(|i|NodeTypeChoice{key:i.key,label:board_cards::display_card_type(i.key)}).collect::<Vec<_>>();
            let(font,shaping)=board_cards::label_style(t(UiKey::BoardCardType2),false,false);
            bar=bar.push(pick_list(entries,None::<NodeTypeChoice>,|option|Message::BoardAddCard(option.key.into()))
                .placeholder(t(UiKey::BoardCardType2)).width(Length::Fixed(toolbar_slots(5)))
                .font(font).text_shaping(shaping).text_size(FONT_UI).padding([5.5,8.0]).handle(pick_list::Handle::Arrow { size: Some(iced::Pixels(FONT_SMALL)) })
                .style(combo_style).menu_style(combo_menu_style));
        }
        if self.settings.toolbar_alignment==settings::ToolbarAlignment::Left { bar.push(horizontal_space()).push(self.tool_guide_button()).into() } else { self.aligned_toolbar_end(self.aligned_toolbar_start(self.tool_guide_button()).push(bar),self.tool_guide_button()).into() }
    }
    fn board_cable_popup<'a>(&'a self, graph: Element<'a,Message>, menu: BoardCableMenu,paint:popup_motion::Paint) -> Element<'a,Message> {
        // Build the overlay from the current layout, not the last canvas frame.
        // Its footer can change height on the first frame after a drop.
        let backdrop=mouse_area(container(horizontal_space()).width(Length::Fill).height(Length::Fill))
            .on_press(Message::GraphCableCancel).on_right_press(Message::GraphCableCancel);
        let stack=Stack::new().push(graph);
        let stack=if paint.interactive{stack.push(backdrop)}else{stack};
        stack.push(iced::widget::responsive(move |view| self.board_cable_popup_layer_motion(menu, view,paint)))
            .width(Length::Fill).height(Length::Fill).into()
    }

    fn board_cable_popup_layer(&self, menu: BoardCableMenu, view: Size) -> Element<'_,Message> {
        self.board_cable_popup_layer_motion(menu,view,popup_motion::Paint::FULL)
    }
    fn board_cable_popup_layer_motion(&self, menu: BoardCableMenu, view: Size,paint:popup_motion::Paint) -> Element<'_,Message> {
        use iced::widget::vertical_space;
        let point=graph_model_to_screen(menu.drop,self.board_zoom,self.graph_offset);
        const W:f32=155.;
        const H:f32=151.;
        let x=(if point.x+W+14.<=view.width {point.x+10.} else {point.x-W-10.}).clamp(0.,(view.width-W).max(0.));
        let y=(point.y-12.).clamp(0.,(view.height-H).max(0.));
        let mut choices=Column::new().spacing(3).push(localized_text(t(UiKey::BoardAddAndConnect)).size(FONT_SMALL).color(pal_muted()));
        for (kind,title) in [("scene",t(UiKey::BoardScene)),("choice",t(UiKey::BoardChoice)),("ending",t(UiKey::BoardEnding))] {
            choices=choices.push(button(localized_text(title).size(FONT_UI)).width(Length::Fill).padding([4,8]).style(ui_btn_style(false))
                .on_press_maybe(cable_spawn_position(&self.graph_cards,menu,kind).is_some().then_some(Message::GraphCableSpawn(kind))));
        }
        choices=choices.push(text_btn(t(UiKey::BoardCancel),Message::GraphCableCancel).width(Length::Fill));
        let popup=mouse_area(container(choices).width(Length::Fixed(W)).padding(8).style(popup_box_style)).on_press(Message::Noop);
        column![
            vertical_space().height(Length::Fixed(y)),
            row![horizontal_space().width(Length::Fixed(x)),popup_motion::panel(popup.into(),paint)],
        ].width(Length::Fill).height(Length::Fill).into()
    }

    pub(super) fn board_body(&self) -> Element<'_,Message> {
        if let Some(preview) = &self.board_preview { return self.board_reader(preview); }
        if self.graph_cards.is_empty() {
            let mut guide=column![
                localized_text(t(UiKey::BoardStartYourStory)).size(26),
                text_btn(t(UiKey::BoardCreateFirstScene),Message::BoardQuickAdd { from: None, kind: "scene" }).style(ui_btn_style(true)),
            ].spacing(10).align_x(iced::alignment::Horizontal::Center);
            if self.board_ux.board_guide_hidden {
                guide=guide.push(text_btn(t(UiKey::BoardGettingStarted),Message::ToggleStartGuide(TabKind::Board)));
            } else {
                guide=guide.push(container(column![
                    row![panel_heading(t(UiKey::BoardFirstStory)),horizontal_space(),
                        outlined_icon_button(ICON_CLOSE,t(UiKey::BoardHideTip),Message::ToggleStartGuide(TabKind::Board),false,TOOL_BTN,TOOL_BTN)]
                        .align_y(iced::Alignment::Center),
                    localized_text(t(UiKey::Board1CreateASceneGiveItANameAnd)).size(FONT_UI).color(pal_muted()),
                    localized_text(t(UiKey::Board2DragAConnectionFromACardSEdge)).size(FONT_UI).color(pal_muted()),
                    localized_text(t(UiKey::Board3ToBranchTheStoryAddAChoiceAnd)).size(FONT_UI).color(pal_muted()),
                    localized_text(t(UiKey::Board4PlayThroughStoryLetsYouTestTheReader)).size(FONT_UI).color(pal_muted()),
                    localized_text(t(UiKey::BoardDragATxtOrMdFileOntoTheBoard)).size(FONT_UI).color(pal_muted()),
                ].spacing(7)).max_width(440.).padding(10).style(popup_box_style));
            }
            let guide = mouse_area(container(guide).padding(12).center_x(Length::Fill).center_y(Length::Fill))
                .on_right_press(Message::CtxOpen(CtxMenu::BoardEmpty)).into();
            return world_drag::target(guide,self.world_drag.as_ref(),world_drag::Target::Board {
                zoom:self.board_zoom,offset:self.graph_offset,guide:true,file_scope:self.board_file_drop_scope(),
            });
        }
        let graph = crate::clipped_canvas::ordered_clipped_canvas_with_viewport(GraphCanvas {
            locale:self.settings.language,viewport: &self.board_viewport,
            cards:&self.graph_cards, edges:&self.graph_edges, selected:self.selected, zoom:self.board_zoom,offset:self.graph_offset,
            pan_active:self.graph_pan_last.is_some(),native_surface:self.graph_surface(),drag_active:self.drag.is_some() || self.port_from.is_some() || self.board_band.is_some(), image_handles:&self.graph_image_handles,snapshot_images:&self.graph_snapshot_images,adaptive_displays:&self.graph_adaptive_displays,
            dragged_world_kind:self.world_drag.as_ref().filter(|g|g.same_view(self)&&g.travelled(self.cursor_pos)).map(|g|g.kind.as_str()),
            port_from:self.port_from.or(self.link_from).or(self.board_cable_menu.map(|m|m.from)),
            port_pointer:self.port_pointer.or(self.board_cable_menu.map(|m|(m.drop.x,m.drop.y))),
            port_anchor:self.board_port_anchor.or(self.board_cable_menu.map(|m|m.source_anchor)),
            choice_label:self.choice_cable_label.as_deref(),
            pending_target_anchor:self.board_cable_menu.map(|m|m.target_anchor), link_mode:self.link_mode,
            selected_edge:self.selected_edge, multi:&self.board_multi, band:self.board_band,
        }, GraphCanvas::draw_clipped);
        let graph=world_drag::target(graph,self.world_drag.as_ref(),world_drag::Target::Board {
            zoom:self.board_zoom,offset:self.graph_offset,guide:false,file_scope:self.board_file_drop_scope(),
        });
        let live=self.board_cable_menu.is_some();
        let graph=if let Some(menu)=self.board_cable_menu.or_else(||self.popup_motion.closing_cable()) { self.board_cable_popup(graph,menu,self.popup_motion.cable_paint(live)) } else { graph };
        let mut body=column![graph].height(Length::Fill);
        if let Some(actions)=self.board_context_actions() {
            body=body.push(hline()).push(actions);
        }
        body.into()
    }

    fn board_reader<'a>(&'a self,preview:&'a BoardPreview)->Element<'a,Message> {
        let mut body=Column::new().spacing(12).width(Length::Fill);
        match preview {
            BoardPreview::Choose{ids,selected,request}=>{
                body=body.push(i18n_catalog::localized_text(i18n_catalog::t(i18n_catalog::UiKey::StoryReaderStartHeading)).size(20));
                let mut entries=Column::new().spacing(6).width(Length::Fill);
                for id in ids {
                    if let Some(c)=self.graph_cards.iter().find(|c|c.id==*id) {
                        // Keep the entire wrapped title and stable ID. A
                        // compact list selects first; Start stays available
                        // above the scroll viewport even for many roots.
                        let padding=iced::Padding{top:4.,bottom:TOOL_BTN-4.-FONT_UI*1.3,left:10.,right:10.};
                        entries=entries.push(button(i18n_catalog::localized_text(i18n_catalog::f(i18n_catalog::UiKey::StoryReaderRootTitleId,&[("p0",&c.title),("p1",&id.to_string())])).size(FONT_UI)
                            .line_height(iced::widget::text::LineHeight::Relative(1.3)))
                            .width(Length::Fill).padding(padding).style(ui_btn_style(*selected==*id))
                            .on_press(Message::BoardPlayPick{request:*request,id:*id}));
                    }
                }
                body=body.push(entries);
            }
            BoardPreview::Reading{session,route}=>{
                let (f,diagnostics)=session.frame_with_diagnostics();
                let recent=route.iter().rev().skip(1).take(3).collect::<Vec<_>>();
                let history=recent.into_iter().rev().filter_map(|id|self.graph_cards.iter().find(|c|c.id==*id)).map(|c|clip_chars(&c.title,24)).collect::<Vec<_>>().join(" / ");
                body=body.push(i18n_catalog::localized_text(i18n_catalog::f(i18n_catalog::UiKey::StoryReaderStep,&[("p0",&format!("{:02}",route.len())),("p1",&f.card_id.to_string())])).size(FONT_SMALL).color(pal_muted()));
                if !history.is_empty() {body=body.push(i18n_catalog::localized_text(i18n_catalog::f(i18n_catalog::UiKey::StoryReaderVisited,&[("history",&history)])).size(FONT_SMALL).color(pal_muted()));}
                body=body.push(i18n_catalog::localized_text(reader_title(session,f.card_id)).size(24)).push(hline());
                if !f.body.trim().is_empty() {body=body.push(i18n_catalog::localized_text(f.body).size(16));}
                for diagnostic in diagnostics {body=body.push(i18n_catalog::localized_text(format!("• {}",reader_diagnostic_message(&diagnostic))).size(FONT_UI));}
                let hint=match f.status { PlayStatus::Ending=>i18n_catalog::t(i18n_catalog::UiKey::StoryReaderEndingReached),PlayStatus::DeadEnd=>i18n_catalog::t(i18n_catalog::UiKey::StoryReaderDeadEnd),PlayStatus::Blocked=>i18n_catalog::t(i18n_catalog::UiKey::StoryReaderBlocked),PlayStatus::Limit=>i18n_catalog::t(i18n_catalog::UiKey::StoryReaderStepLimit),PlayStatus::Playing=>if f.choices.len()>1 {i18n_catalog::t(i18n_catalog::UiKey::StoryReaderChooseDirection)} else {i18n_catalog::t(i18n_catalog::UiKey::StoryReaderNextStory)} };
                body=body.push(i18n_catalog::localized_text(hint).size(FONT_UI).color(pal_muted()));
                for option in f.choices {
                    body=body.push(button(i18n_catalog::localized_text(reader_choice(session,&option)).size(FONT_UI)).padding([8,12])
                        .width(Length::Fill).style(ui_btn_style(false)).on_press(Message::BoardPlayChoice(option.edge_id)));
                }
                body=body.push(hline()).push(row![
                    button(i18n_catalog::localized_text(i18n_catalog::t(i18n_catalog::UiKey::StoryReaderBack)).size(FONT_UI)).padding([5,10]).style(ui_btn_style(false)).on_press_maybe(session.can_back().then_some(Message::BoardPlayBack)),
                    text_btn(i18n_catalog::t(i18n_catalog::UiKey::StoryReaderRestart),Message::BoardPlayRestart),text_btn(i18n_catalog::t(i18n_catalog::UiKey::StoryReaderBackToBoard),Message::BoardPlayExit)].spacing(6).wrap());
            }
        }
        scrollable(container(container(body).max_width(640).width(Length::Fill).padding(18).style(popup_box_style)).padding(12).center_x(Length::Fill))
            .id(scrollable::Id::new("board-story-reader")).height(Length::Fill).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app() -> (tempfile::TempDir,App,i64) {
        let dir=tempfile::tempdir().unwrap();
        let db=ProjectDatabase::open(dir.path().join("Доска.nw")).unwrap();
        let board=db.get_default_board().unwrap().unwrap().id;
        let page_id=db.create_page("Глава",PageKind::Page,None).unwrap();
        let (mut a,_)=App::new(); a.project=Some(OpenProject{db,page_id});
        a.show_tab(TabKind::Board);
        (dir,a,board)
    }
    fn changes(a:&App)->i64 { a.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get(0)).unwrap() }
    fn run(a:&mut App,m:Message) {let _=a.update(m);}
    #[test]
    fn actual_named_choice_cable_spawn_final_preserves_mouse_drop_at_two_zooms() {
        actual_cable_spawn_final(false);
    }
    #[test]
    fn actual_story_cable_rejects_ignored_edge_and_retries() {
        actual_cable_spawn_final(true);
    }
    fn actual_cable_spawn_final(inject_ignored_edge:bool) {
        use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let size=Size::new(1100.,650.);let viewport=Rectangle::with_size(size);
        let mut errors=Vec::new();
        for (z,offset,tag) in [(1.,(0.,0.),"100"),(0.65,(37.,19.),"65")] {
            let (_dir,mut a,b)=app();
            let src=a.project.as_ref().unwrap().db.create_board_card(b,"Выбор QA","choice",75.,110.).unwrap();
            let raw=r#"{"choice_options":["Остаться"],"future":19}"#;
            a.project.as_ref().unwrap().db.update_board_card(src,&BoardCardPatch{width:Some(256.),height:Some(178.),extra_json:Some(raw.into()),..Default::default()}).unwrap();
            a.load_graph();a.board_zoom=z;a.graph_offset=offset;
            run(&mut a,Message::Tool(Tool::SetDark));
            let original=a.graph_cards.clone();
            let source=&original[0];let lookup=HashMap::from([(src,source)]);
            let socket=board_cards::choice_wire_origin(source,&[],&lookup,Some("Остаться"),None).unwrap();
            let start=graph_model_to_screen(socket,z,offset);
            let requested=Point::new(700.,340.);
            let end=graph_model_to_screen(requested,z,offset);
            let mut tree=Tree::empty();
            let mouse_event=|a:&mut App,tree:&mut Tree,at:Point,event:mouse::Event| {
                let messages={
                    let mut view=a.board_body();tree.diff(view.as_widget());
                    let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                    let node=view.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
                    let mut messages=vec![];let mut clipboard=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
                    view.as_widget_mut().on_event(tree,Event::Mouse(event),Layout::new(&node),mouse::Cursor::Available(at),&r,&mut clipboard,&mut shell,&viewport);
                    drop(shell);messages
                };
                for m in &messages {eprintln!("actual {tag} at {at:?}: {m:?}");}
                for m in messages.clone(){run(a,m);}
                messages
            };
            let pressed=mouse_event(&mut a,&mut tree,start,mouse::Event::ButtonPressed(mouse::Button::Left));
            assert!(pressed.iter().any(|m|matches!(m.graph_gesture_intent(),Message::BoardChoicePortPress{id,label} if *id==src&&label=="Остаться")),"actual choice row socket");
            mouse_event(&mut a,&mut tree,end,mouse::Event::CursorMoved{position:end});
            let released=mouse_event(&mut a,&mut tree,end,mouse::Event::ButtonReleased(mouse::Button::Left));
            assert!(released.iter().any(|m|matches!(m.graph_gesture_intent(),Message::GraphDrop{..})));
            let menu=a.board_cable_menu.expect("empty drop opens actual cable popup");
            assert_eq!(menu.target_anchor,"left");
            assert!((menu.drop.x-requested.x).abs()<0.001 && (menu.drop.y-requested.y).abs()<0.001);
            assert_eq!(a.graph_cards,original);assert!(a.graph_edges.is_empty());
            run(&mut a,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
            let painted=|a:&App,tree:&mut Tree,stage:&str|{
                let view=a.board_body();tree.diff(view.as_widget());
                let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                let node=view.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
                let theme=a.theme();let palette=theme.extended_palette();
                view.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Available(end),&viewport);
                let Renderer::Secondary(mut skia)=r else{panic!()};let mut hits=Vec::new();
                for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                    let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                    if name.as_deref()==Some("Финал"){if let Some(bounds)=t.visible_bounds(){let center=(bounds*item.transformation()).center();if viewport.contains(center){hits.push(center);}}}
                }}}
                if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){
                    let(w,h)=(size.width as u32,size.height as u32);let mut pix=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
                    let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
                    skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
                    pix.save_png(PathBuf::from(dir).join(format!("board-cable-{tag}-{stage}.png"))).unwrap();
                }
                hits
            };
            let hits=painted(&a,&mut tree,"preview");assert_eq!(hits.len(),1,"actual popup final label");
            if inject_ignored_edge {
                let db=&a.project.as_ref().unwrap().db;
                db.connection().execute_batch("CREATE TRIGGER ignore_story_edge BEFORE INSERT ON board_connections BEGIN SELECT RAISE(IGNORE); END;").unwrap();
                let selection=(a.selected,a.board_multi.clone(),a.selected_edge);
                mouse_event(&mut a,&mut tree,hits[0],mouse::Event::ButtonPressed(mouse::Button::Left));
                let rejected=mouse_event(&mut a,&mut tree,hits[0],mouse::Event::ButtonReleased(mouse::Button::Left));
                assert!(rejected.iter().any(|m|matches!(m,Message::GraphCableSpawn("ending"))));
                painted(&a,&mut tree,"ignored-edge");
                let db=&a.project.as_ref().unwrap().db;
                let rows=db.list_board_cards(b).unwrap();let edges=db.list_board_connections(b).unwrap();
                eprintln!("ignored edge: cards {}, edges {}, status {}",rows.len(),edges.len(),a.status);
                assert_eq!(rows,original,"must roll back new card if connection creation silently fails");
                assert!(edges.is_empty());assert_eq!(a.graph_cards,original);assert!(a.graph_edges.is_empty());
                assert_eq!((a.selected,a.board_multi.clone(),a.selected_edge),selection);
                assert_eq!((a.board_zoom,a.graph_offset),(z,offset));
                assert!(a.status.starts_with("Не удалось добавить продолжение:"));
                assert!(a.board_cable_menu.is_some(),"retain actual popup for retry");
                db.connection().execute_batch("DROP TRIGGER ignore_story_edge;").unwrap();
            }
            mouse_event(&mut a,&mut tree,hits[0],mouse::Event::ButtonPressed(mouse::Button::Left));
            let result=mouse_event(&mut a,&mut tree,hits[0],mouse::Event::ButtonReleased(mouse::Button::Left));
            assert!(result.iter().any(|m|matches!(m,Message::GraphCableSpawn("ending"))));
            run(&mut a,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
            assert!(a.board_cable_menu.is_none());assert_eq!((a.board_zoom,a.graph_offset),(z,offset));
            assert_eq!(a.graph_cards.len(),2);assert_eq!(a.graph_cards[0],original[0]);
            assert_eq!(a.graph_edges.len(),1);let edge=&a.graph_edges[0];
            assert_eq!((edge.source_card_id,edge.label.as_str(),edge.source_anchor.as_str(),edge.target_anchor.as_str()),(src,"Остаться","choice-right","left"));
            let card=a.graph_cards.iter().find(|c|c.id==edge.target_card_id).unwrap();
            assert_eq!((card.card_type.as_str(),card.width,card.height),("ending",220.,140.));
            // The same anchor calculation drives the endpoint, hit-test and
            // port painting; compare in model and actual viewport coordinates.
            let p=graph_anchor_point(card,&edge.target_anchor);
            let screen=graph_model_to_screen(p,z,offset);
            let drop_screen=graph_model_to_screen(menu.drop,z,offset);
            let err=(screen.x-drop_screen.x).hypot(screen.y-drop_screen.y);
            eprintln!("{tag}: target-port {p:?}, mouse drop {:?}, screen drift={err}px",menu.drop);
            assert_eq!(board_target_at(&a.graph_cards,p,z,src),Some((card.id,"left")));
            let db=&a.project.as_ref().unwrap().db;
            assert_eq!(db.list_board_cards(b).unwrap(),a.graph_cards);
            assert_eq!(db.list_board_connections(b).unwrap(),a.graph_edges);
            painted(&a,&mut tree,"created");
            if err>0.001 {errors.push((tag,err,p,menu.drop));}
            run(&mut a,Message::Tool(Tool::SetLight));
        }
        assert!(errors.is_empty(),"the committed target socket must stay at the released mouse point: {errors:?}");
    }

    #[test]
    fn cable_spawn_geometry_uses_each_rendered_port_and_full_card_extent() {
        let drop=Point::new(950.,720.);
        let mut failures=Vec::new();
        for kind in ["scene","choice","ending","hub","condition","dialogue","instruction","jump","character","location","page","item","organization","craft"] {
            let (width,height)=new_story_dimensions(kind).unwrap();
            for target_anchor in BOARD_SIDES {
                let menu=BoardCableMenu{from:1,board_id:1,source_anchor:"right",target_anchor,drop};
                let (x,y)=cable_spawn_position(&[],menu,kind).unwrap();
                let card=BoardCard { card_type:kind.into(),width,height,x,y,..Default::default() };
                let actual=graph_anchor_point(&card,target_anchor);
                if (actual.x-drop.x).hypot(actual.y-drop.y)>0.001 {failures.push((kind,target_anchor,actual));}
                // Placing an existing card over the candidate must not enable an overlapping spawn.
                let blocker=BoardCard {id:99,card_type:"note".into(),width:240.,height:150.,x:x+2.,y:y+2.,..Default::default()};
                assert!(cable_spawn_position(&[blocker],menu,kind).is_none());
            }
        }
        assert!(failures.is_empty(),"new card ports drift from the drop: {failures:?}");
    }

    #[test]
    fn condition_and_action_forms_expose_variables_and_preserve_the_draft() {
        use iced::advanced::{layout,renderer,widget::Tree,Layout};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        use board_ux::VarsAction;
        let (_d,mut a,b)=app();
        let db=&a.project.as_ref().unwrap().db;
        let action=db.create_board_card(b,"Получить ключ","instruction",0.,0.).unwrap();
        let condition=db.create_board_card(b,"Есть ключ?","condition",500.,0.).unwrap();
        let yes=db.create_board_card(b,"Дверь открыта","ending",1000.,0.).unwrap();
        let no=db.create_board_card(b,"Дверь закрыта","ending",1000.,300.).unwrap();
        let next=db.create_board_connection(b,action,condition,&ConnectionSpec::default()).unwrap();
        let true_edge=db.create_board_connection(b,condition,yes,&ConnectionSpec{connection_type:"true".into(),..Default::default()}).unwrap();
        db.create_board_connection(b,condition,no,&ConnectionSpec{connection_type:"false".into(),..Default::default()}).unwrap();
        a.load_graph();
        let size=Size::new(520.,640.);
        // Locate and click the actual Iced button painted in the contextual form.
        let click=|a:&mut App,variables:bool,label:&str| {
            let messages={
                let mut tree=Tree::empty();
                let mut view=if variables { a.variables_panel() } else { a.card_edit_panel() };
                let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                tree.diff(view.as_widget());
                let node=view.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
                let theme=a.theme();let viewport=Rectangle::with_size(size);
                view.as_widget().draw(&tree,&mut r,&theme,&renderer::Style{text_color:theme.extended_palette().background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
                let mut hits=Vec::new();
                if let Renderer::Secondary(ref mut skia)=r {
                    for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                        let title=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                        if title.as_deref()==Some(label){if let Some(bounds)=t.visible_bounds(){let bounds=bounds*item.transformation();if viewport.contains(bounds.center()){hits.push(bounds.center());}}}
                    }}}
                }
                assert_eq!(hits.len(),1,"painted button {label:?}: {hits:?}");
                let mut messages=Vec::new();let mut clipboard=iced::advanced::clipboard::Null;
                let mut shell=iced::advanced::Shell::new(&mut messages);
                for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)] {
                    view.as_widget_mut().on_event(&mut tree,Event::Mouse(event),Layout::new(&node),mouse::Cursor::Available(hits[0]),&r,&mut clipboard,&mut shell,&viewport);
                }
                drop(shell);messages
            };
            assert!(!messages.is_empty(),"button {label:?} produced no action");
            for message in messages {run(a,message);}
        };
        a.selected=Some(action);a.open_card_edit();
        run(&mut a,Message::CardFieldInput{index:0,value:"has_key = true".into()});
        let draft=a.card_edit_fingerprint();let before=changes(&a);
        click(&mut a,false,"Переменные истории…");
        assert!(a.vars_open);assert_eq!(a.card_edit_fingerprint(),draft);assert_eq!(changes(&a),before);
        let request=a.board_ux.vars_request;
        run(&mut a,Message::CardVarsAction{request,action:VarsAction::Name("has_key".into())});
        click(&mut a,true,"Добавить");
        assert_eq!(a.variables.len(),1);assert_eq!(a.variables[0].name,"has_key");assert_eq!(a.variables[0].initial_value,"false");
        assert_eq!(a.card_edit_fingerprint(),draft);
        a.on_key(Key::Named(Named::Escape),Modifiers::empty(),None);
        assert!(!a.vars_open);assert_eq!(a.card_edit_fingerprint(),draft);
        run(&mut a,Message::CardEditSave);
        a.selected=Some(condition);a.open_card_edit();
        run(&mut a,Message::CardFieldInput{index:0,value:"has_key == true".into()});
        let draft=a.card_edit_fingerprint();
        click(&mut a,false,"Переменные истории…");
        assert_eq!(a.variables.len(),1);assert!(a.vars_open);
        assert_ne!(a.board_ux.vars_request,request);
        let writes=changes(&a);
        run(&mut a,Message::CardVarsAction{request,action:VarsAction::Name("stale".into())});
        run(&mut a,Message::CardVarsAction{request,action:VarsAction::Add});
        assert_eq!(changes(&a),writes);assert!(a.var_name.is_empty());
        a.on_key(Key::Named(Named::Escape),Modifiers::empty(),None);
        assert_eq!(a.card_edit_fingerprint(),draft);
        run(&mut a,Message::CardEditSave);
        let db=&a.project.as_ref().unwrap().db;
        let cards=db.list_board_cards(b).unwrap();let edges=db.list_board_connections(b).unwrap();
        let vars=db.list_story_variables(b).unwrap();
        let mut session=PlaySession::new(&cards,&edges,&vars,action).unwrap();
        assert_eq!(session.frame().status,PlayStatus::Playing);
        session.advance(next).unwrap();
        assert_eq!(session.frame().choices.iter().map(|c|c.edge_id).collect::<Vec<_>>(),[true_edge]);
        session.advance(true_edge).unwrap();
        assert_eq!(session.frame().card_id,yes);assert_eq!(session.frame().status,PlayStatus::Ending);
    }

    #[test]
    fn idle_board_has_no_context_strip_and_restores_full_canvas_after_selection() {
        use iced::advanced::{layout,widget::Tree,Layout};
        let (_d,mut a,b)=app();
        let db=&a.project.as_ref().unwrap().db;
        let source=db.create_board_card(b,"Сцена","scene",40.,40.).unwrap();
        let target=db.create_board_card(b,"Финал","ending",560.,40.).unwrap();
        let edge=db.create_board_connection(b,source,target,&ConnectionSpec::default()).unwrap();
        let cards=db.list_board_cards(b).unwrap();
        let edges=db.list_board_connections(b).unwrap();
        a.load_graph();
        a.board_zoom=1.;a.graph_offset=(0.,0.);a.selected=None;a.selected_edge=None;a.board_multi.clear();
        let writes=changes(&a);
        let size=Size::new(1024.,600.);
        let renderer=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let mut tree=Tree::empty();
        let geometry=|a:&App,tree:&mut Tree| {
            let view=a.board_body();tree.diff(view.as_widget());
            let node=view.as_widget().layout(tree,&renderer,&layout::Limits::new(size,size));
            (node.children().len(),node.children()[0].size().height)
        };
        let mouse_event=|a:&mut App,tree:&mut Tree,at:Point,event:mouse::Event| {
            let messages={
                let mut view=a.board_body();tree.diff(view.as_widget());
                let node=view.as_widget().layout(tree,&renderer,&layout::Limits::new(size,size));
                let mut messages=Vec::new();
                let mut clipboard=iced::advanced::clipboard::Null;
                let mut shell=iced::advanced::Shell::new(&mut messages);
                let _=view.as_widget_mut().on_event(tree,Event::Mouse(event),Layout::new(&node),
                    mouse::Cursor::Available(at),&renderer,&mut clipboard,&mut shell,&Rectangle::with_size(size));
                drop(shell);messages
            };
            for m in messages {run(a,m);}
        };
        let click=|a:&mut App,tree:&mut Tree,p:Point| {
            mouse_event(a,tree,p,mouse::Event::ButtonPressed(mouse::Button::Left));
            mouse_event(a,tree,p,mouse::Event::ButtonReleased(mouse::Button::Left));
        };
        assert!(a.board_context_actions().is_none());
        assert_eq!(geometry(&a,&mut tree),(1,size.height));
        // Audit76 gives the former 44px dead header to the actual scene
        // image slot, which now starts at y=26. The old selection probe
        // (local 34,32) is therefore intentionally a FieldPicker control.
        // Select the remaining real neutral heading (local 34,12) instead,
        // and prove both points' intended behavior before exercising it.
        let c=cards.iter().find(|c|c.id==source).unwrap();
        let former=Point::new(74.,72.);let neutral=Point::new(74.,52.);
        assert_eq!(board_cards::hit_world_field(c,former),Some(craftistory_core::board_fields::BoardFieldTarget::SceneImage));
        assert_eq!(board_cards::control_at(c,former,1.,&[],&HashMap::new()),Some(board_cards::CardControl::FieldPicker(craftistory_core::board_fields::BoardFieldTarget::SceneImage)));
        assert!(node_contains(c,neutral));
        assert_eq!(board_cards::hit_world_field(c,neutral),None);
        assert_eq!(board_cards::control_at(c,neutral,1.,&[],&HashMap::new()),None);
        // Selecting a card never shrinks the board or changes its origin.
        click(&mut a,&mut tree,neutral);
        assert_eq!(a.selected,Some(source));assert!(a.board_context_actions().is_none());
        assert_eq!(geometry(&a,&mut tree),(1,size.height));
        // A click on empty canvas clears selection and removes both panel and separator.
        click(&mut a,&mut tree,Point::new(970.,410.));
        assert!(a.board_context_actions().is_none());
        assert_eq!(geometry(&a,&mut tree),(1,size.height));
        // Edge actions and an in-progress cable still need the contextual footer.
        run(&mut a,Message::EdgePress{id:edge});
        assert_eq!(a.selected_edge,Some(edge));assert!(a.board_context_actions().is_some());
        assert_eq!(geometry(&a,&mut tree).0,3);
        run(&mut a,Message::GraphPortPress{id:source,anchor:"top"});
        assert_eq!(a.port_from,Some(source));assert!(a.board_context_actions().is_some());
        assert_eq!(geometry(&a,&mut tree).0,3);
        run(&mut a,Message::GraphCableCancel);
        click(&mut a,&mut tree,Point::new(970.,410.));
        assert!(a.board_context_actions().is_none());
        assert_eq!(geometry(&a,&mut tree),(1,size.height));
        assert_eq!(changes(&a),writes);
        let db=&a.project.as_ref().unwrap().db;
        assert_eq!(db.list_board_cards(b).unwrap(),cards);
        assert_eq!(db.list_board_connections(b).unwrap(),edges);
    }

    #[test]
    fn board_properties_close_and_title_edit_preserve_exact_legacy_payload() {
        let (_d,mut a,b)=app();
        for raw in [
            r#" { "scene_summary" : {"legacy":17}, "scene_goal":"  goal  ", "custom_fields":[{"label":" has spaces ","value":" raw ","legacy":[1,true]},null,{"label":2,"value":"v"}], "unrecognized":{"v":[null,4]} } "#,
            "{malformed legacy field",
            "[1,2,null]",
            r#"{"custom_fields":{"opaque":41}}"#,
        ] {
            let db=&a.project.as_ref().unwrap().db;
            let id=db.create_board_card(b,"  Заголовок  ","scene",0.,0.).unwrap();
            db.update_board_card(id,&BoardCardPatch{content:Some("  текст  \n\n".into()),extra_json:Some(raw.into()),..Default::default()}).unwrap();
            a.load_graph();a.selected=Some(id);
            let original=a.graph_cards.iter().find(|row|row.id==id).unwrap().clone();
            let writes=changes(&a);
            run(&mut a,Message::OpenCardEdit);
            run(&mut a,Message::CardEditCancel);
            assert!(a.card_edit.is_none());
            assert_eq!(changes(&a),writes);
            assert!(a.project.as_ref().unwrap().db.list_board_cards(b).unwrap().contains(&original));
            run(&mut a,Message::OpenCardEdit);
            run(&mut a,Message::CardEditTitle(" Новое название ".into()));
            run(&mut a,Message::CardEditSave);
            assert!(a.card_edit.is_none());
            let mut expected=original;expected.title="Новое название".into();
            assert!(a.project.as_ref().unwrap().db.list_board_cards(b).unwrap().contains(&expected));
            assert_eq!(changes(&a),writes+1);
        }
    }

    #[test]
    fn board_properties_field_patch_preserves_typed_siblings_and_failed_draft() {
        let (_d,mut a,b)=app();
        let db=&a.project.as_ref().unwrap().db;
        let id=db.create_board_card(b,"  Старый  ","scene",0.,0.).unwrap();
        let original_json=json!({"scene_summary":{"legacy":17},"scene_goal":"  цель  ","own":{"v":[null,4]},"custom_fields":[{"label":"Поле","value":" старое ","metadata":{"flag":true}},null,{"label":2,"value":"raw"}]});
        db.update_board_card(id,&BoardCardPatch{content:Some("  содержание  \n\n".into()),extra_json:Some(original_json.to_string()),..Default::default()}).unwrap();
        a.load_graph();a.selected=Some(id);
        let mut expected=a.graph_cards[0].clone();
        run(&mut a,Message::OpenCardEdit);
        run(&mut a,Message::CardFieldInput{index:1,value:"Новая цель".into()});
        run(&mut a,Message::CustomFieldValue{index:0,value:"изменено".into()});
        let db=&a.project.as_ref().unwrap().db;
        db.connection().execute_batch("CREATE TRIGGER reject_props BEFORE UPDATE ON board_cards BEGIN SELECT RAISE(IGNORE); END;").unwrap();
        let writes=changes(&a);
        run(&mut a,Message::CardEditSave);
        assert!(a.card_edit.is_some());
        assert_eq!(changes(&a),writes);
        assert_eq!(a.project.as_ref().unwrap().db.list_board_cards(b).unwrap(),vec![expected.clone()]);
        a.project.as_ref().unwrap().db.connection().execute_batch("DROP TRIGGER reject_props").unwrap();
        assert!(a.persist_card_edit(false));
        let mut proposed=original_json.clone();proposed["scene_goal"]=json!("Новая цель");
        proposed["custom_fields"][0]["value"]=json!("изменено");
        expected.extra_json=proposed.to_string();
        assert_eq!(a.project.as_ref().unwrap().db.list_board_cards(b).unwrap(),vec![expected.clone()]);
        assert_eq!(changes(&a),writes+1);
        run(&mut a,Message::CardEditCancel);
        assert!(a.card_edit.is_none());assert_eq!(changes(&a),writes+1);
        // Even a trigger that writes the correct target but mutates a
        // different card must cause a full rollback.
        let db=&a.project.as_ref().unwrap().db;
        let other_id=db.create_board_card(b,"Соседняя карточка","scene",400.,0.).unwrap();
        let other_before=db.list_board_cards(b).unwrap().into_iter().find(|row|row.id==other_id).unwrap();
        db.connection().execute_batch(&format!("CREATE TRIGGER props_side_effect AFTER UPDATE ON board_cards WHEN NEW.id={id} BEGIN UPDATE board_cards SET title='Побочный эффект' WHERE id={other_id}; END;")).unwrap();
        a.load_graph();a.selected=Some(id);run(&mut a,Message::OpenCardEdit);
        run(&mut a,Message::CardEditTitle("Проверка отката".into()));
        run(&mut a,Message::CardEditSave);
        assert!(a.card_edit.as_ref().unwrap().save_failed);
        assert_eq!(a.project.as_ref().unwrap().db.list_board_cards(b).unwrap(),vec![expected.clone(),other_before.clone()]);
        a.project.as_ref().unwrap().db.connection().execute_batch("DROP TRIGGER props_side_effect").unwrap();
        run(&mut a,Message::CardEditDiscard);
        // A later concurrent edit must not be overwritten by the old form.
        a.selected=Some(id);run(&mut a,Message::OpenCardEdit);
        run(&mut a,Message::CardEditTitle("Местный черновик".into()));
        // The extra discard action must not discard an ordinary active form.
        run(&mut a,Message::CardEditDiscard);
        assert_eq!(a.card_edit.as_ref().unwrap().title,"Местный черновик");
        let other=ProjectDatabase::open(a.project.as_ref().unwrap().db.path()).unwrap();
        other.update_board_card(id,&BoardCardPatch{title:Some("Другой экземпляр".into()),..Default::default()}).unwrap();
        run(&mut a,Message::CardEditSave);
        assert_eq!(a.card_edit.as_ref().unwrap().title,"Местный черновик");
        assert!(a.card_edit.as_ref().unwrap().save_failed);
        expected.title="Другой экземпляр".into();
        let writes=changes(&a);
        run(&mut a,Message::CardEditDiscard);
        assert!(a.card_edit.is_none() && a.card_dirty_since.is_none());
        assert_eq!(changes(&a),writes);
        assert_eq!(other.list_board_cards(b).unwrap(),vec![expected,other_before]);
    }

    #[test]
    fn board_edge_draft_save_mode_and_close_use_atomic_label_guard() {
        let (_d,mut a,b)=app();
        a.remember_saved_editor_html(a.editor.document().to_html(),Some(String::new()));
        let db=&a.project.as_ref().unwrap().db;
        let source=db.create_board_card(b,"Выбор","choice",0.,0.).unwrap();
        let target=db.create_board_card(b,"Финал","ending",720.,0.).unwrap();
        db.update_board_card(source,&BoardCardPatch{extra_json:Some(json!({"choice_options":["Да","Нет"],"own":{"keep":true}}).to_string()),..Default::default()}).unwrap();
        let edge=db.create_board_connection(b,source,target,&ConnectionSpec{connection_type:"choice".into(),label:"Да".into(),..Default::default()}).unwrap();
        a.load_graph();
        let orig_cards=a.graph_cards.clone();let orig_edges=a.graph_edges.clone();
        let writes=changes(&a);
        run(&mut a,Message::BoardEdgeLabelOpen(edge));
        run(&mut a,Message::EdgeLabelSave);
        assert!(a.edge_edit.is_none());assert_eq!(changes(&a),writes);
        run(&mut a,Message::BoardEdgeLabelOpen(edge));
        run(&mut a,Message::EdgeLabelInput("Нет".into()));
        run(&mut a,Message::Tool(Tool::Save));
        assert_eq!(a.edge_edit.as_ref().unwrap().label,"Нет");
        assert!(!a.status.contains("Все изменения сохранены"));
        run(&mut a,Message::Tab(TabKind::Editor));
        assert!(a.graph_view);
        run(&mut a,Message::Tool(Tool::CloseProject));
        assert!(a.project.is_some());
        assert_eq!(a.edge_edit.as_ref().unwrap().label,"Нет");
        assert_eq!(a.project.as_ref().unwrap().db.list_board_cards(b).unwrap(),orig_cards);
        assert_eq!(a.project.as_ref().unwrap().db.list_board_connections(b).unwrap(),orig_edges);
        run(&mut a,Message::EdgeLabelInput("Идти".into()));
        run(&mut a,Message::Tool(Tool::Save));
        assert!(a.edge_edit.is_none());
        assert_eq!(a.graph_edges[0].label,"Идти");
        let meta=card_field_values(&a.graph_cards.iter().find(|row|row.id==source).unwrap().extra_json);
        assert_eq!(meta["choice_options"],json!(["Идти","Нет"]));
        assert_eq!(meta["own"],json!({"keep":true}));
        run(&mut a,Message::BoardEdgeLabelOpen(edge));
        run(&mut a,Message::EdgeLabelInput("Дальше".into()));
        run(&mut a,Message::Tab(TabKind::Editor));
        assert_eq!(a.active_tab(),TabKind::Editor);assert!(a.edge_edit.is_none());
        let db=&a.project.as_ref().unwrap().db;
        assert_eq!(db.list_board_connections(b).unwrap()[0].label,"Дальше");
        let source_row=db.list_board_cards(b).unwrap().into_iter().find(|row|row.id==source).unwrap();
        assert_eq!(card_field_values(&source_row.extra_json)["choice_options"],json!(["Дальше","Нет"]));
    }

    #[test]
    fn recovery_first_cable_popup_cancel_uses_actual_layout_not_stale_canvas() {
        use iced::advanced::{layout, widget::Tree};
        let (_d,mut a,b)=app();
        let src=a.project.as_ref().unwrap().db.create_board_card(b,"Начало","scene",0.,0.).unwrap();
        a.load_graph();a.board_zoom=1.;a.graph_offset=(0.,0.);
        let menu=BoardCableMenu{from:src,board_id:b,source_anchor:"right",target_anchor:"left",drop:Point::new(410.,285.)};
        let renderer=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        for size in [Size::new(500.,300.),Size::new(540.,320.)] {
            a.board_viewport.set(Some(Size::new(620.,450.)));
            let target={
                let layer=a.board_cable_popup_layer(menu,size);let mut tree=Tree::new(layer.as_widget());
                let node=layer.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(size,size));
                let root=iced::advanced::Layout::new(&node);let row=root.children().nth(1).unwrap();
                let popup=row.children().nth(1).unwrap().bounds();
                Point::new(popup.center_x(),popup.y+popup.height-8.-14.)
            };
            let blank:Element<'_,Message>=container(horizontal_space()).width(Length::Fill).height(Length::Fill).into();
            let mut element=a.board_cable_popup(blank,menu,popup_motion::Paint::FULL);let mut tree=Tree::new(element.as_widget());
            let node=element.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(size,size));
            let mut clipboard=iced::advanced::clipboard::Null;
            let mut messages=Vec::new();let mut shell=iced::advanced::Shell::new(&mut messages);
            for ev in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)] {
                element.as_widget_mut().on_event(&mut tree,Event::Mouse(ev),iced::advanced::Layout::new(&node),mouse::Cursor::Available(target),&renderer,&mut clipboard,&mut shell,&Rectangle::with_size(size));
            }
            drop(shell);
            assert!(messages.iter().any(|m| matches!(m,Message::GraphCableCancel)),"cancel at {target:?} got {messages:?}");
            assert!(!messages.iter().any(|m| matches!(m,Message::GraphCableSpawn(_))),"Cancel created a card: {messages:?}");
        }
    }
    #[test]
    fn edge_menu_can_repair_jump_and_rehearse_the_repaired_route() {
        let (_d,mut a,b)=app();
        let db=&a.project.as_ref().unwrap().db;
        let start=db.create_board_card(b,"Переход","jump",0.,0.).unwrap();
        let finish=db.create_board_card(b,"Финал","ending",500.,0.).unwrap();
        let edge=db.create_board_connection(b,start,finish,&ConnectionSpec {
            connection_type:"next".into(),label:"В финал".into(),..Default::default()
        }).unwrap();
        a.load_graph();
        run(&mut a,Message::CtxOpen(CtxMenu::BoardEdge(edge)));
        let entries=a.context_entries().unwrap();
        assert_eq!(entries.iter().filter(|(label,_)|label=="    Переход").count(),1);
        let action=entries.into_iter().find(|(label,_)|label=="    Переход").unwrap().1;
        assert!(matches!(&action,Message::BoardSetEdgeType{id,kind} if *id==edge&&kind=="jump"));
        run(&mut a,action);
        let row=a.project.as_ref().unwrap().db.list_board_connections(b).unwrap().pop().unwrap();
        assert_eq!((row.id,row.connection_type.as_str(),row.label.as_str()),(edge,"jump","В финал"));
        run(&mut a,Message::CtxOpen(CtxMenu::BoardEdge(edge)));
        let entries=a.context_entries().unwrap();
        assert_eq!(entries.iter().filter(|(label,_)|label.starts_with("● ")).count(),1);
        assert!(entries.iter().any(|(label,_)|label=="● Переход"));
        run(&mut a,Message::CtxClose);
        run(&mut a,Message::BoardPlayOpen);
        let Some(BoardPreview::Reading{session,..})=&a.board_preview else {panic!("expected reader")};
        assert_eq!(session.frame().choices.iter().map(|x|x.edge_id).collect::<Vec<_>>(),[edge]);
        run(&mut a,Message::BoardPlayChoice(edge));
        let Some(BoardPreview::Reading{session,..})=&a.board_preview else {panic!("expected reader")};
        assert_eq!(session.frame().status,PlayStatus::Ending);
    }

    #[test]
    fn context_edge_delete_keeps_the_unrelated_selected_card_in_a_legacy_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Старая доска.nw");
        let (board, page, from, to, unrelated, edge) = {
            let db = ProjectDatabase::open(&path).unwrap();
            let board = db.get_default_board().unwrap().unwrap().id;
            let page = db.create_page("Рукопись", PageKind::Page, None).unwrap();
            let from = db.create_board_card(board, "Вход", "scene", 0., 0.).unwrap();
            let to = db.create_board_card(board, "Финал", "ending", 480., 0.).unwrap();
            let unrelated = db.create_board_card(board, "Несвязанная заметка", "note", 0., 300.).unwrap();
            let edge = db.create_board_connection(board, from, to, &ConnectionSpec {
                connection_type: "arrow".into(), label: "Дальше".into(), ..Default::default()
            }).unwrap();
            db.connection().execute_batch("ALTER TABLE board_connections DROP COLUMN source_anchor;
                                            ALTER TABLE board_connections DROP COLUMN target_anchor;
                                            UPDATE project_meta SET value='1' WHERE key='schema_version';").unwrap();
            (board, page, from, to, unrelated, edge)
        };
        let db = ProjectDatabase::open(&path).unwrap();
        let (mut a, _) = App::new();
        a.project = Some(OpenProject { db, page_id: page });
        a.refresh_pages();
        a.show_tab(TabKind::Board);
        assert_eq!(a.graph_edges[0].source_anchor, "right");
        a.graph_press(unrelated, 15., 15.,None);
        run(&mut a, Message::GraphRelease);
        run(&mut a, Message::CtxOpen(CtxMenu::BoardEdge(edge)));
        let delete = a.context_entries().unwrap().into_iter()
            .find(|(label, _)| label == "Удалить связь").unwrap().1;
        run(&mut a, delete);
        assert!(a.graph_edges.is_empty());
        assert!(a.ctx.is_none());
        assert_eq!(a.status, "Связь удалена");
        drop(a);
        let db = ProjectDatabase::open(&path).unwrap();
        assert_eq!(db.list_board_cards(board).unwrap().iter().map(|c| c.id).collect::<Vec<_>>(), [from, to, unrelated]);
        assert!(db.list_board_connections(board).unwrap().is_empty());
    }

    #[test]
    fn card_context_preserves_an_explicit_group_and_replaces_it_outside() {
        let (_dir, mut a, board) = app();
        let db = &a.project.as_ref().unwrap().db;
        let left = db.create_board_card(board, "Первая", "scene", 0., 0.).unwrap();
        let middle = db.create_board_card(board, "Вторая", "scene", 420., 0.).unwrap();
        let right = db.create_board_card(board, "Третья", "scene", 840., 0.).unwrap();
        let edge = db.create_board_connection(board, left, middle, &ConnectionSpec::default()).unwrap();
        a.load_graph();
        a.graph_press(left, 15., 15.,None);
        run(&mut a, Message::GraphRelease);
        a.modifiers = Modifiers::CTRL;
        a.graph_press(middle, 15., 15.,None);
        a.modifiers = Modifiers::empty();
        run(&mut a, Message::CtxOpen(CtxMenu::BoardCard(middle)));
        assert_eq!(a.board_multi, HashSet::from([left, middle]));
        run(&mut a, Message::CtxOpen(CtxMenu::BoardCard(right)));
        assert_eq!(a.board_multi, HashSet::from([right]));
        run(&mut a, Message::CtxClose);
        a.on_key(Key::Named(Named::Delete), Modifiers::empty(), None);
        assert_eq!(a.graph_cards.len(), 3);
        let request = a.pending_board_delete.as_ref().unwrap().request;
        run(&mut a, Message::BoardDeleteAccept(request));
        assert_eq!(a.graph_cards.iter().map(|c| c.id).collect::<Vec<_>>(), [left, middle]);
        assert_eq!(a.graph_edges[0].id, edge);

        a.graph_press(left, 15., 15.,None);
        run(&mut a, Message::GraphRelease);
        a.modifiers = Modifiers::CTRL;
        a.graph_press(middle, 15., 15.,None);
        a.modifiers = Modifiers::empty();
        a.on_key(Key::Named(Named::Delete), Modifiers::empty(), None);
        assert_eq!(a.graph_cards.len(), 2);
        let request = a.pending_board_delete.as_ref().unwrap().request;
        run(&mut a, Message::BoardDeleteAccept(request));
        assert!(a.graph_cards.is_empty());
        assert!(a.graph_edges.is_empty());
    }

    #[test]
    fn drag_preserves_grabbed_side_and_snaps_outside_target_at_scaled_zoom() {
        let (_d,mut a,b)=app();
        let db=&a.project.as_ref().unwrap().db;
        let src=db.create_board_card(b,"А","scene",0.,0.).unwrap();
        let dst=db.create_board_card(b,"Б","ending",500.,0.).unwrap();
        a.load_graph(); a.board_zoom=2.; a.graph_offset=(-80.,31.);
        // The A3 Final has a flag above its body: its actual top port is
        // y+26, not the top of the stored bounding rectangle. At 2x the
        // snap radius remains 13 screen pixels, independent of model space.
        use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell};
        let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
        run(&mut a,Message::Tool(Tool::SetDark));
        let original=a.graph_cards.clone();
        let start=graph_model_to_screen(graph_anchor_point(&original[0],"bottom"),a.board_zoom,a.graph_offset);
        let port=graph_anchor_point(&original[1],"top");
        assert_eq!(port,Point::new(680.,26.));
        let screen=graph_model_to_screen(port,a.board_zoom,a.graph_offset);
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
            for m in messages.clone(){run(a,m);}
            messages
        };
        let frame=|a:&App,tree:&mut Tree,at:Point,tag:&str|{
            let view=a.board_body();tree.diff(view.as_widget());
            let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let node=view.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
            let theme=a.theme();let palette=theme.extended_palette();
            view.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Available(at),&viewport);
            if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){
                let Renderer::Secondary(mut skia)=r else{panic!()};let(w,h)=(size.width as u32,size.height as u32);
                let mut pix=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
                let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
                skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
                pix.save_png(PathBuf::from(dir).join(format!("audit13-scale200-{tag}.png"))).unwrap();
            }
        };
        for (distance,snap,tag) in [(14.,false,"outside"),(12.,true,"inside")] {
            let at=Point::new(screen.x,screen.y-distance);
            let model=graph_screen_to_model(at,a.board_zoom,a.graph_offset);
            assert!(!node_contains(&original[1],model));
            assert_eq!(board_target_at(&original,model,a.board_zoom,src),snap.then_some((dst,"top")));
            let pressed=mouse_event(&mut a,&mut tree,start,mouse::Event::ButtonPressed(mouse::Button::Left));
            assert!(pressed.iter().any(|m|matches!(m.graph_gesture_intent(),Message::GraphPortPress{id,anchor:"bottom"} if *id==src)),"actual bottom socket: {pressed:?}");
            mouse_event(&mut a,&mut tree,at,mouse::Event::CursorMoved{position:at});
            frame(&a,&mut tree,at,tag);
            let released=mouse_event(&mut a,&mut tree,at,mouse::Event::ButtonReleased(mouse::Button::Left));
            assert!(released.iter().any(|m|matches!(m.graph_gesture_intent(),Message::GraphDrop{..})),"actual release: {released:?}");
            assert_eq!(a.graph_edges.len(),usize::from(snap));
            assert_eq!(a.graph_cards,original);
            assert_eq!((a.board_zoom,a.graph_offset),(2.,(-80.,31.)));
            if !snap {
                // This point is in the flag's reserved gap, where no new
                // full card can fit without overlap. Cancel is expected.
                assert!(a.board_cable_menu.is_none());
                assert!(a.port_from.is_none());
                assert!(a.status.contains("Связь отменена"));
            }
            eprintln!("200% distance={distance}px: snapped={snap}, pointer={at:?}, painted={screen:?}");
        }
        assert_eq!(a.graph_edges.len(),1);
        assert_eq!(a.project.as_ref().unwrap().db.list_board_connections(b).unwrap(),a.graph_edges);
        let e=&a.graph_edges[0]; assert_eq!((e.source_card_id,e.target_card_id,e.source_anchor.as_str(),e.target_anchor.as_str()),(src,dst,"bottom","top"));
        a.connect_board_cards(src,dst,None,None);
        assert!(a.status.contains("уже есть")); assert_eq!(a.graph_edges.len(),1);
        run(&mut a,Message::Tool(Tool::Link)); a.graph_press(src,0.,0.,None); a.graph_press(src,0.,0.,None);
        assert_eq!(a.link_from,Some(src)); assert!(a.status.contains("собой"));
        a.on_key(Key::Named(Named::Escape),Modifiers::empty(),None);
        assert!(!a.link_mode && a.link_from.is_none());
    }
    #[test]
    fn nearby_ports_do_not_let_reverse_z_order_steal_the_nearer_socket() {
        let (_d,mut a,b)=app();
        let db=&a.project.as_ref().unwrap().db;
        let left=db.create_board_card(b,"Слева","scene",0.,0.).unwrap();
        let right=db.create_board_card(b,"Справа","scene",386.,0.).unwrap();
        let from=db.create_board_card(b,"Источник","scene",460.,-520.).unwrap();
        a.load_graph();
        let gap=Point::new(366.,115.);
        assert_eq!(board_port_at(&a.graph_cards,gap,0.46),Some((left,"right")));
        assert_eq!(board_target_at(&a.graph_cards,gap,0.46,from),Some((left,"right")));
        // At x=387 the right body owns the pointer, despite overlapping magnetic zones.
        assert_eq!(board_target_at(&a.graph_cards,Point::new(387.,115.),0.46,from),Some((right,"left")));
        a.graph_cards[1].x=359.;
        assert_eq!(board_target_at(&a.graph_cards,Point::new(359.5,118.),0.46,from),Some((right,"left")));
    }

    #[test]
    fn cable_popup_keeps_board_shortcuts_from_changing_selection_or_project() {
        let (_dir, mut a, board) = app();
        let db = &a.project.as_ref().unwrap().db;
        let src = db.create_board_card(board, "Начало", "scene", 0., 0.).unwrap();
        let other = db.create_board_card(board, "Другая сцена", "scene", 400., 0.).unwrap();
        let edge = db.create_board_connection(board, other, src, &ConnectionSpec::default()).unwrap();
        a.load_graph();
        let window = iced::window::Id::unique();
        a.main_window_id = Some(window);
        let before = changes(&a);

        for finish in [Message::Key(window, Key::Named(Named::Escape), Modifiers::empty(), None),
            Message::GraphCableSpawn("ending")]
        {
            run(&mut a, Message::GraphPortPress { id: src, anchor: "right" });
            run(&mut a, Message::GraphMove { x: 710., y: 360. });
            run(&mut a, Message::GraphDrop { x: 710., y: 360. });
            assert!(a.board_cable_menu.is_some());
            for (key, modifiers) in [
                (Key::Named(Named::Delete), Modifiers::empty()),
                (Key::Named(Named::Backspace), Modifiers::empty()),
                (Key::Character("a".into()), Modifiers::CTRL),
                (Key::Named(Named::Delete), Modifiers::CTRL),
            ] {
                run(&mut a, Message::Key(window, key, modifiers, None));
                assert!(a.board_cable_menu.is_some());
                assert_eq!(a.board_multi, HashSet::from([src]));
                assert_eq!(changes(&a), before);
            }
            run(&mut a, finish);
            assert!(a.board_cable_menu.is_none());
            assert!(a.graph_cards.iter().any(|card| card.id == src));
            assert!(a.graph_cards.iter().any(|card| card.id == other));
            assert!(a.graph_edges.iter().any(|link| link.id == edge));
        }
        assert_eq!(a.graph_cards.len(), 3);
        assert_eq!(a.graph_edges.len(), 2);
    }

    #[test]
    fn dropping_on_blank_only_prepares_intent_then_creates_atomically_without_moving_camera() {
        let (d,mut a,b)=app();
        let db=&a.project.as_ref().unwrap().db;
        let src=db.create_board_card(b,"Начало","scene",0.,0.).unwrap();
        a.load_graph(); a.board_zoom=0.46; a.graph_offset=(-75.,97.);
        let at=Point::new(710.,360.);
        let before=changes(&a);
        let window = iced::window::Id::unique();
        a.main_window_id = Some(window);
        for _ in 0..2 {
            run(&mut a,Message::GraphPortPress{id:src,anchor:"right"});
            run(&mut a,Message::GraphMove{x:at.x,y:at.y});
            run(&mut a,Message::GraphDrop{x:at.x,y:at.y});
            assert!(a.board_cable_menu.is_some());
            assert_eq!(changes(&a),before);
            if a.status.contains("Выберите") && a.graph_cards.len()==1 {
                run(&mut a, Message::Key(window, Key::Named(Named::Escape), Modifiers::empty(), None));
                assert!(a.board_cable_menu.is_none()); assert_eq!(changes(&a),before);
            }
        }
        run(&mut a,Message::GraphPortPress{id:src,anchor:"right"});
        run(&mut a,Message::GraphMove{x:at.x,y:at.y});
        run(&mut a,Message::GraphDrop{x:at.x,y:at.y});
        let menu=a.board_cable_menu.unwrap();
        run(&mut a,Message::GraphCableSpawn("choice"));
        assert!(a.board_cable_menu.is_none() && a.quick_edit_open());
        assert_eq!((a.board_zoom,a.graph_offset),(0.46,(-75.,97.)));
        let reopened=ProjectDatabase::open(d.path().join("Доска.nw")).unwrap();
        let cards=reopened.list_board_cards(b).unwrap();
        let edges=reopened.list_board_connections(b).unwrap();
        assert_eq!((cards.len(),edges.len()),(2,1));
        assert_eq!(edges[0].source_anchor,"right");
        assert_eq!(edges[0].target_anchor,menu.target_anchor);
        assert_eq!(graph_anchor_point(&cards[1], &edges[0].target_anchor),at);
    }

    #[test]
    fn rejected_atomic_spawn_keeps_intent_and_no_orphan() {
        let (_d,mut a,b)=app();
        let db=&a.project.as_ref().unwrap().db;
        let src=db.create_board_card(b,"Начало","scene",0.,0.).unwrap();
        db.connection().execute_batch("CREATE TRIGGER reject_spawn BEFORE INSERT ON board_connections BEGIN SELECT RAISE(ABORT,'rollback test'); END;").unwrap();
        a.load_graph();
        run(&mut a,Message::GraphPortPress{id:src,anchor:"right"});
        run(&mut a,Message::GraphMove{x:700.,y:390.});
        run(&mut a,Message::GraphDrop{x:700.,y:390.});
        run(&mut a,Message::GraphCableSpawn("ending"));
        assert!(a.status.contains("rollback test"));
        assert!(a.board_cable_menu.is_some() && !a.quick_edit_open());
        let db=&a.project.as_ref().unwrap().db;
        assert_eq!(db.list_board_cards(b).unwrap().len(),1);
        assert!(db.list_board_connections(b).unwrap().is_empty());
    }

    #[test]
    fn atlas_and_unlabelled_legacy_connections_are_compared_like_story_answers() {
        let (_d,mut a,b)=app();
        let db=&a.project.as_ref().unwrap().db;
        let c=db.create_board_card(b,"Выбор","choice",0.,0.).unwrap();
        let e=db.create_board_card(b,"Мост","ending",600.,0.).unwrap();
        let n=db.create_board_card(b,"Атлас","note",600.,300.).unwrap();
        db.update_board_card(c,&BoardCardPatch{extra_json:Some(json!({"choice_options":["Мост"]}).to_string()),..Default::default()}).unwrap();
        db.create_board_connection(b,c,n,&ConnectionSpec{label:"Мост".into(),..Default::default()}).unwrap();
        a.load_graph();
        assert_eq!(link_candidate(&a.graph_cards,&a.graph_edges,c,e),Ok(("choice","Мост".into())));
        let db=&a.project.as_ref().unwrap().db;
        db.create_board_connection(b,c,e,&Default::default()).unwrap();
        a.load_graph();
        assert!(link_candidate(&a.graph_cards,&a.graph_edges,c,e).is_err());
    }

    #[test]
    fn dropping_from_legacy_choice_does_not_reuse_an_answer_named_by_its_destination() {
        let (_d,mut a,b)=app();
        let db=&a.project.as_ref().unwrap().db;
        let c=db.create_board_card(b,"Выбор","choice",0.,0.).unwrap();
        let e=db.create_board_card(b,"Мост","ending",600.,0.).unwrap();
        db.update_board_card(c,&BoardCardPatch{extra_json:Some(json!({"choice_options":["Мост"],"старое":true}).to_string()),..Default::default()}).unwrap();
        let old=db.create_board_connection(b,c,e,&Default::default()).unwrap();
        a.load_graph();
        run(&mut a,Message::GraphPortPress{id:c,anchor:"bottom"});
        run(&mut a,Message::GraphMove{x:170.,y:390.});
        run(&mut a,Message::GraphDrop{x:170.,y:390.});
        run(&mut a,Message::GraphCableSpawn("ending"));
        assert_eq!(a.graph_edges.len(),2);
        let edge=a.graph_edges.iter().find(|x|x.id!=old).unwrap();
        assert_eq!(edge.label,"Ответ 1");
        assert!(a.graph_edges.iter().find(|x|x.id==old).unwrap().label.is_empty());
        let meta=card_field_values(&a.graph_cards[0].extra_json);
        assert_eq!(meta.get("choice_options"),Some(&json!(["Мост","Ответ 1"])));
        assert_eq!(meta.get("старое"),Some(&json!(true)));
    }

    #[test]
    fn labelled_legacy_arrow_is_one_transition_but_distinct_choices_may_share_their_target() {
        let (_d,mut a,b)=app();
        let db=&a.project.as_ref().unwrap().db;
        let s=db.create_board_card(b,"Сцена","scene",0.,0.).unwrap();
        let c=db.create_board_card(b,"Выбор","choice",480.,0.).unwrap();
        let cond=db.create_board_card(b,"Условие","condition",480.,280.).unwrap();
        let e=db.create_board_card(b,"Выход","ending",960.,0.).unwrap();
        db.update_board_card(c,&BoardCardPatch{extra_json:Some(json!({"choice_options":["Быстро","Медленно"]}).to_string()),..Default::default()}).unwrap();
        db.create_board_connection(b,s,c,&ConnectionSpec{label:"Дальше".into(),..Default::default()}).unwrap();
        a.load_graph();
        a.connect_board_cards(s,c,None,None); assert!(a.status.contains("уже есть")); assert_eq!(a.graph_edges.len(),1);
        a.connect_board_cards(c,e,None,None); a.connect_board_cards(c,e,None,None);
        a.connect_board_cards(cond,e,None,None); a.connect_board_cards(cond,e,None,None);
        assert_eq!(a.graph_edges.iter().map(|edge|(edge.connection_type.as_str(),edge.label.as_str())).collect::<Vec<_>>(),
                   [("arrow","Дальше"),("choice","Быстро"),("choice","Медленно"),("true",""),("false","")]);
    }
    #[test]
    fn branch_builder_preserves_legacy_fields_and_rolls_back_the_whole_failed_batch() {
        let (_d,mut a,b)=app();
        let db=&a.project.as_ref().unwrap().db;
        let id=db.create_board_card(b,"Дверь","choice",10.,20.).unwrap();
        let meta=json!({"choice_options":["Войти","Уйти"],"board_custom":{"v":123}});
        db.update_board_card(id,&BoardCardPatch{extra_json:Some(meta.to_string()),..Default::default()}).unwrap();
        a.load_graph(); a.selected=Some(id); a.open_card_edit();
        let lines=a.card_edit.as_ref().unwrap().choice_lines.as_ref().unwrap().text();
        assert_eq!(lines.trim_end(),"Войти\nУйти");
        run(&mut a,Message::CardEditTitle("Решение".into())); a.save_card_edit();
        assert_eq!(serde_json::from_str::<Value>(&a.graph_cards[0].extra_json).unwrap(),meta);
        a.project.as_ref().unwrap().db.connection().execute_batch("CREATE TRIGGER reject_second BEFORE INSERT ON board_connections WHEN NEW.label='Уйти' BEGIN SELECT RAISE(ABORT,'no'); END;").unwrap();
        a.choice_branches(); assert!(a.status.starts_with("Ветки не созданы"));
        let db=&a.project.as_ref().unwrap().db; assert_eq!(db.list_board_cards(b).unwrap().len(),1); assert!(db.list_board_connections(b).unwrap().is_empty());
        db.connection().execute_batch("DROP TRIGGER reject_second").unwrap();
        a.choice_branches(); assert_eq!(a.graph_edges.len(),2); assert_eq!(a.graph_cards.len(),3);
        assert!(a.graph_cards[1].y+card_size(&a.graph_cards[1]).height as f64<=a.graph_cards[2].y);
        a.choice_branches(); assert_eq!(a.graph_edges.len(),2);
    }
    #[test]
    fn validation_report_captures_delete_and_closes_with_escape() {
        let (_d,mut a,b)=app();
        let db=&a.project.as_ref().unwrap().db;
        let id=db.create_board_card(b,"Сцена","scene",0.,0.).unwrap();
        a.load_graph(); a.selected=Some(id); a.board_multi.insert(id);
        run(&mut a,Message::Tool(Tool::FlowValidate));
        assert!(a.flow_report.is_some());
        a.on_key(Key::Named(Named::Delete),Modifiers::empty(),None);
        assert!(a.graph_cards.iter().any(|c|c.id==id));
        a.on_key(Key::Named(Named::Escape),Modifiers::empty(),None);
        assert!(a.flow_report.is_none());
    }
    #[test]
    fn preview_switches_named_branches_without_modifying_even_one_row() {
        let (d,mut a,b)=app();
        let db=&a.project.as_ref().unwrap().db;
        let start=db.create_board_card(b,"Перекрёсток","choice",0.,0.).unwrap();
        let end=db.create_board_card(b,"Дом","ending",500.,0.).unwrap();
        let stop=db.create_board_card(b,"Пустырь","scene",500.,300.).unwrap();
        let to_end=db.create_board_connection(b,start,end,&ConnectionSpec{connection_type:"choice".into(),label:"Домой".into(),..Default::default()}).unwrap();
        let to_stop=db.create_board_connection(b,start,stop,&ConnectionSpec{connection_type:"choice".into(),label:"В поле".into(),..Default::default()}).unwrap();
        a.load_graph(); let count=changes(&a);
        run(&mut a,Message::BoardPlayOpen); let frame=|a:&App| match a.board_preview.as_ref().unwrap(){
            BoardPreview::Reading{session,..}=>session.frame(), _=>panic!("expected reader")};
        assert_eq!(frame(&a).choices.iter().map(|x|x.label.as_str()).collect::<Vec<_>>(),["Домой","В поле"]);
        run(&mut a,Message::BoardPlayChoice(to_end)); assert_eq!(frame(&a).status,PlayStatus::Ending);
        run(&mut a,Message::BoardAddCard("scene".into())); run(&mut a,Message::DeleteSelectedEdge);
        a.on_key(Key::Named(Named::Delete),Modifiers::empty(),None);
        run(&mut a,Message::BoardPlayBack); run(&mut a,Message::BoardPlayChoice(to_stop)); assert_eq!(frame(&a).status,PlayStatus::DeadEnd);
        run(&mut a,Message::BoardPlayRestart); assert_eq!(frame(&a).card_id,start);
        run(&mut a,Message::BoardPlayExit); assert!(a.board_preview.is_none());
        assert_eq!(changes(&a),count);
        let reopened=ProjectDatabase::open(d.path().join("Доска.nw")).unwrap(); assert_eq!(reopened.list_board_connections(b).unwrap().len(),2);
    }
    #[test]
    fn actual_reader_five_locales_preserve_authored_choice_and_localize_diagnostics(){
        use crate::i18n_catalog::{UiKey,tr};
        use iced::advanced::widget::Tree;
        for locale in i18n::Locale::ALL{
            let (_dir,mut a,b)=app();
            let db=&a.project.as_ref().unwrap().db;
            let source=db.create_board_card(b,"Авторский узел / 作者", "choice",0.,0.).unwrap();
            let end=db.create_board_card(b,"Авторский финал", "ending",400.,0.).unwrap();
            let dead=db.create_board_card(b,"Тупик автора", "scene",400.,240.).unwrap();
            let link=db.create_board_connection(b,source,end,&ConnectionSpec{connection_type:"choice".into(),label:"Да: это текст автора".into(),..Default::default()}).unwrap();
            let dead_link=db.create_board_connection(b,source,dead,&ConnectionSpec{connection_type:"choice".into(),label:"В поле".into(),..Default::default()}).unwrap();
            a.load_graph();a.settings.language=locale;a.window_w=1500.;a.window_h=800.;
            let count=changes(&a);
            run(&mut a,Message::BoardPlayOpen);
            let mut tree=Tree::new(a.main_view().as_widget());
            let size=Size::new(1500.,800.);
            let labels=toolbar_dropdown::tests::format_labels(&a,&mut tree,size);
            for expected in [tr(locale,UiKey::StoryReaderTitle),"Авторский узел / 作者","Да: это текст автора","В поле"]{
                assert!(labels.iter().any(|(label,bounds)|label==expected&&bounds.width>0.&&bounds.height>0.),"{locale:?} missing {expected:?}");
            }
            let _paint=toolbar_dropdown::tests::raster(&a,&mut tree,size,1.);
            run(&mut a,Message::BoardPlayChoice(dead_link));
            let labels=toolbar_dropdown::tests::format_labels(&a,&mut tree,size);
            assert!(labels.iter().any(|(label,_)|label==tr(locale,UiKey::StoryReaderDeadEnd)));
            assert!(labels.iter().any(|(label,_)|label==&format!("• {}",tr(locale,UiKey::StoryCoreNoContinuation))));
            run(&mut a,Message::BoardPlayBack);run(&mut a,Message::BoardPlayChoice(link));
            let labels=toolbar_dropdown::tests::format_labels(&a,&mut tree,size);
            assert!(labels.iter().any(|(label,_)|label==tr(locale,UiKey::StoryReaderEndingReached)));
            assert_eq!(changes(&a),count);
        }
    }

    #[test]
    fn condition_right_branch_can_be_chosen_first_without_changing_truth(){
        let (_dir,mut a,board)=app();
        let db=&a.project.as_ref().unwrap().db;
        let condition=db.create_board_card(board,"Проверка","condition",0.,0.).unwrap();
        let yes=db.create_board_card(board,"Да","ending",400.,0.).unwrap();
        let no=db.create_board_card(board,"Нет","ending",600.,0.).unwrap();
        a.load_graph();
        a.connect_board_cards(condition,no,Some("right"),Some("left"));
        a.connect_board_cards(condition,yes,Some("left"),Some("left"));
        let edges=&a.graph_edges;
        assert!(edges.iter().any(|e|e.source_card_id==condition&&e.target_card_id==no&&e.connection_type=="false"&&e.source_anchor=="right"));
        assert!(edges.iter().any(|e|e.source_card_id==condition&&e.target_card_id==yes&&e.connection_type=="true"&&e.source_anchor=="left"));
        assert_eq!(connection_kind(a.graph_cards.iter().find(|c|c.id==condition).unwrap(),edges,Some("right")),"next");
    }

}
