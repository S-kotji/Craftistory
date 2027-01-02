//! Card artwork is only a view of existing titles, fields and graph transitions.
use super::*;
use crate::i18n_catalog::{t,f,UiKey,current_locale};
use crate::i18n::Locale;
use iced::advanced::graphics::text::Paragraph;
use iced::advanced::text::{LineHeight, Paragraph as _, Shaping, Text, Wrapping};
use craftistory_core::story_graph::normalize_choice_options;
use craftistory_core::board_fields::{BoardFields, BoardFieldTarget, WorldSnapshot};

#[derive(Clone, Copy, PartialEq, Eq)]
enum CardKind { Scene, Choice, Ending, Speech, Logic, Note }

fn kind(card: &BoardCard) -> CardKind {
    if is_answer_card(card) {return CardKind::Choice;}
    match card.card_type.as_str() {
        "scene" => CardKind::Scene,
        "choice" => CardKind::Choice,
        "ending" => CardKind::Ending,
        "dialogue" | "line" => CardKind::Speech,
        "condition" | "instruction" | "jump" | "hub" => CardKind::Logic,
        _ => CardKind::Note,
    }
}

/// New cards only. Legacy geometry is still read through the unchanged card_size.
pub(super) fn new_story_dimensions(kind: &str) -> Option<(f64, f64)> {
    craftistory_core::story_graph::new_board_card_dimensions(kind)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Answer { title: String, edge_id: Option<i64>, derived:bool }

impl Answer { fn linked(&self) -> bool { self.edge_id.is_some() } }

fn card_answers(
    card: &BoardCard, fields: &serde_json::Map<String, Value>,
    outgoing: &[&BoardConnection], cards: &HashMap<i64, &BoardCard>,
) -> Vec<Answer> {
    let mut labels: Vec<_> = outgoing.iter().filter_map(|edge| {
        let target = cards.get(&edge.target_card_id)?;
        if (card.card_type=="jump" && !matches!(edge.connection_type.as_str(),"jump"|"choice")) || card.board_id != edge.board_id || card.board_id != target.board_id || story_node_type(&target.card_type).is_none() {
            return None;
        }
        let target_title = if target.title.trim().is_empty() { story_node_type(&target.card_type)?.title } else { target.title.trim() };
        let label = if !edge.label.trim().is_empty() { edge.label.trim().to_owned() } else {
            match edge.connection_type.as_str() {
                "true" => format!("Да: {target_title}"),
                "false" => format!("Нет: {target_title}"),
                _ => target_title.to_owned(),
            }
        };
        Some((label,edge.id,false))
    }).collect();
    let mut answers: Vec<_> = normalize_choice_options(fields.get("choice_options").unwrap_or(&Value::Null))
        .into_iter().map(|title| {
            let matching = labels.iter_mut().find(|(label,_,taken)| !*taken && label.to_lowercase() == title.to_lowercase());
            let edge_id = matching.map(|(_,id,taken)| { *taken=true; *id });
            Answer { title, edge_id, derived:false }
        }).collect();
    answers.extend(labels.into_iter().filter(|(_,_,taken)| !taken).map(|(title,id,_)| Answer { title, edge_id: Some(id),derived:true }));
    let appended=normalize_choice_options(fields.get(craftistory_core::story_graph::ANSWER_TAIL_KEY).unwrap_or(&Value::Null));
    if !appended.is_empty() {
        let rank:HashMap<_,_>=appended.into_iter().enumerate().map(|(i,s)|(s.to_lowercase(),i+1)).collect();
        answers.sort_by_key(|row|rank.get(&row.title.to_lowercase()).copied().unwrap_or(0));
    }
    answers
}

fn displayed_answer<'a>(row:&'a Answer,outgoing:&[&BoardConnection],cards:&HashMap<i64,&BoardCard>)->std::borrow::Cow<'a,str>{
    // Canonical data/equality stay untouched. Only an automatically derived
    // display label is translated, and a user-authored title is never altered.
    if current_locale()==Locale::Ru||!row.derived{return std::borrow::Cow::Borrowed(&row.title);}
    let Some(edge)=row.edge_id.and_then(|id|outgoing.iter().find(|e|e.id==id)) else{return std::borrow::Cow::Borrowed(&row.title);};
    if !edge.label.trim().is_empty(){return std::borrow::Cow::Borrowed(&row.title);}
    let Some(target)=cards.get(&edge.target_card_id) else{return std::borrow::Cow::Borrowed(&row.title);};
    let name=if target.title.trim().is_empty(){display_card_type(&target.card_type)}else{target.title.trim()};
    let value=match edge.connection_type.as_str(){
        "true"=>f(UiKey::BoardYesTargetTitle,&[("target_title",name)]),
        "false"=>f(UiKey::BoardNoTargetTitle,&[("target_title",name)]),
        _=>name.to_owned(),
    };
    std::borrow::Cow::Owned(value)
}

pub(super) fn answer_entries(card:&BoardCard,cards:&[BoardCard],edges:&[BoardConnection])->Vec<(String,Option<i64>)>{
    let out=edges.iter().filter(|e|e.source_card_id==card.id).collect::<Vec<_>>();
    let by_id=cards.iter().map(|c|(c.id,c)).collect();
    card_answers(card,&card_field_values(&card.extra_json),&out,&by_id).into_iter().map(|a|(a.title,a.edge_id)).collect()
}
pub(super) fn answer_panel_height(rows:usize)->f64 {
    (CARD_H+ROW_STEP*rows.saturating_sub(1) as f32) as f64
}

pub(super) const CHOICE_ROW_ANCHOR: &str = "choice-right";
// One compact title row is sufficient until a distinct authored prompt exists.
// This row origin is shared by drawing, hit-testing and choice-row wire anchors.
fn choice_header(card:&BoardCard,fields:&serde_json::Map<String,Value>)->f32 {
    let prompt=fields.get("choice_prompt").and_then(Value::as_str).unwrap_or("").trim();
    if !prompt.is_empty() && prompt!=title(card,"Что выбрать?") {48.} else {30.}
}
const ROW_H: f32=22.;
const ROW_STEP: f32=25.;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CardControl {
    AddOption,
    FieldPicker(BoardFieldTarget),
    EditOption(String),
    EditBound(i64),
    SceneText,
    NoteText,
    RenameTitle,
    EndingTest,
    Follow(i64),
    ChoiceCable(String),
}

struct ChoiceRows {
    rows: Vec<Answer>,
    hidden: usize,
    header: f32,
}

fn choice_rows(card:&BoardCard,outgoing:&[&BoardConnection],cards:&HashMap<i64,&BoardCard>) -> ChoiceRows {
    let v=card_field_values(&card.extra_json);
    let mut rows=card_answers(card,&v,outgoing,cards);
    let header=choice_header(card,&v);
    let capacity=((card_size(card).height-header-13.)/ROW_STEP).floor().max(1.) as usize;
    let trim = if rows.len()>capacity && capacity>=3 {capacity-1} else {capacity};
    let hidden=rows.len().saturating_sub(trim);
    rows.truncate(trim);
    ChoiceRows {rows,hidden,header}
}

fn local_at(card:&BoardCard,x:f32,y:f32) -> Point { Point::new(card.x as f32+x,card.y as f32+y) }
fn row_top(header:f32,i:usize)->f32 {header+ROW_STEP*i as f32}
// B1 uses a calm type kicker and title above the artwork; persisted model
// size/coordinates remain untouched. Smaller legacy nodes use a compact header.
fn atlas_head_h(h:f32)->f32 { if h>=180. {44.} else {36.} }
fn atlas_visual_h(h:f32)->f32 {(h*0.43).clamp(38.,114.)}
const STORY_COMPACT_HEAD:f32=26.;
fn scene_visual_h(h:f32)->f32 {
    // Move the existing header's unused space directly into the scene visual
    // band. Keep the summary region's exact old origin/height, including
    // manually sized cards with several visible text preview rows.
    atlas_visual_h(h)+atlas_head_h(h)-STORY_COMPACT_HEAD
}
fn atlas_dialogue_h(w:f32,h:f32)->f32 {
    // Give portraits the reclaimed header space without taking one pixel from
    // the established dialogue-line preview or changing the card outline.
    let old=atlas_visual_h(h).min(82.).min(((w-48.)/8.).max(20.)*1.6+16.);
    old+atlas_head_h(h)-STORY_COMPACT_HEAD
}
fn scene_body_y(h:f32)->f32 {STORY_COMPACT_HEAD+scene_visual_h(h)+8.}
fn portrait_width(w:f32)->f32 {(w*0.40).min(140.)}
const TERMINAL_FLAG_GAP:f32=26.;
/// Clear corridor for lower-diamond connections; the context stays within
/// the original model extent and cannot obscure an arriving cable.
pub(super) const HUB_PANEL_GAP:f32=16.;
// The bookmark is fully inset so its upper edge remains visible even when the
// card is not selected. The author-side title is a separate real control.
fn note_bookmark_rect(card:&BoardCard)->Rectangle {
    Rectangle::new(local_at(card,10.,8.),Size::new(23.,38.))
}
fn note_title_rect(card:&BoardCard)->Rectangle {
    Rectangle::new(local_at(card,41.,8.),Size::new(card_size(card).width-53.,29.))
}
fn final_title_rect(card:&BoardCard)->Rectangle {
    Rectangle::new(local_at(card,10.,TERMINAL_FLAG_GAP+7.),Size::new(card_size(card).width-22.,24.))
}
fn organization_emblem_rect(card:&BoardCard)->Rectangle {
    let d=(card_size(card).height*0.37).clamp(42.,68.);
    Rectangle::new(local_at(card,10.,10.),Size::new(d,d))
}
fn choice_add_rect(card:&BoardCard,list:&ChoiceRows)->Option<Rectangle>{
    let s=card_size(card);
    let y=row_top(list.header,list.rows.len());
    if list.rows.is_empty()&&list.hidden==0 {
        return Some(Rectangle::new(local_at(card,8.,y),Size::new(s.width-13.,(s.height-y-12.).max(ROW_H))));
    }
    (list.hidden==0 && list.rows.len()<MAX_AUTHORED_ANSWERS && y+ROW_H<=s.height-8.)
        .then(||Rectangle::new(local_at(card,8.,y),Size::new(s.width-13.,ROW_H)))
}
fn compact_title_present(card:&BoardCard,key:UiKey)->bool {
    // Geometry is model-derived, not dependent on the currently displayed
    // locale: a default title created in any supported language is not a
    // reason to reserve an empty internal heading in the next session.
    let name=card.title.trim();
    !(name.is_empty()||name==default_card_title(card)||
        Locale::ALL.iter().any(|locale|name==crate::i18n_catalog::tr(*locale,key)))
}
fn transition_head(card:&BoardCard)->f32 {
    if compact_title_present(card,UiKey::BoardTransition){26.}else{14.}
}
fn condition_head(card:&BoardCard,fields:&serde_json::Map<String,Value>)->f32 {
    let named=compact_title_present(card,UiKey::BoardCondition);
    let prompt=fields.get("condition_expression").and_then(Value::as_str).unwrap_or("");
    let prompt=!prompt.is_empty()&&prompt!=card.title.trim();
    match (named,prompt){
        (true,true)=>42.0_f32.min(atlas_head_h(card_size(card).height)),
        (true,false)|(false,true)=>26.,
        (false,false)=>10.,
    }
}
fn condition_slot(card:&BoardCard)->Rectangle {
    let s=card_size(card);
    let top=condition_head(card,&card_field_values(&card.extra_json));
    let h=(s.height-top-42.).max(40.);
    // Fill the formerly vacant header but keep the context at least as wide
    // as before, and keep the Yes/No ribbon strictly separate.
    let w=(s.width*0.63).min(h).max(s.width*0.50);
    Rectangle::new(local_at(card,(s.width-w)/2.,top),Size::new(w,h))
}
fn instruction_head(card:&BoardCard)->f32 {
    if compact_title_present(card,UiKey::BoardAction){26.}else{10.}
}
fn transition_slot_w(w:f32)->f32 {(w-38.)*0.40}
fn transition_slot_h(card:&BoardCard)->f32 {
    let s=card_size(card);
    let old=(s.height-atlas_head_h(s.height)-44.).max(40.);
    // On ordinary landscape cards grow into the vacant header; on unusually
    // tall saved cards never shrink the existing image slot merely to force
    // an aspect ratio. The lower note and Add Choice control remain separate.
    (s.height-transition_head(card)-44.).max(40.).min((transition_slot_w(s.width)-2.).max(old))
}

fn action_rect(card:&BoardCard) -> Rectangle {
    let w=card_size(card).width;
    if card.card_type=="scene"{
        let h=card_size(card).height;let y=scene_body_y(h);
        return Rectangle::new(local_at(card,8.,y),Size::new(w-16.,(h-y-6.).max(1.)));
    }
    Rectangle::new(local_at(card,12.,card_size(card).height-33.),Size::new((w-24.).min(156.),24.))
}

fn jump_action_rect(card:&BoardCard)->Rectangle{
    let s=card_size(card);
    Rectangle::new(local_at(card,s.width-94.,s.height-32.),Size::new(82.,24.))
}
fn row_socket(card:&BoardCard,header:f32,i:usize)->Point {
    local_at(card,card_size(card).width,row_top(header,i)+ROW_H*0.5)
}

/// The same fixed model rows back the drawing, pointer actions and wire starts.
pub(super) fn choice_wire_origin(card:&BoardCard,outgoing:&[&BoardConnection],cards:&HashMap<i64,&BoardCard>,
    label:Option<&str>,edge_id:Option<i64>) -> Option<Point> {
    if !is_answer_card(card) {return None;}
    let choices=choice_rows(card,outgoing,cards);
    let i=choices.rows.iter().position(|row| match edge_id {
        Some(id)=>row.edge_id==Some(id),
        None=>row.edge_id.is_none() && label.is_some_and(|s|s.trim().to_lowercase()==row.title.trim().to_lowercase()),
    })?;
    Some(row_socket(card,choices.header,i))
}

fn row_has_physical_socket(row:&Answer,outgoing:&[&BoardConnection])->bool {
    row.edge_id.is_none_or(|id|outgoing.iter().any(|e|e.id==id && e.source_anchor==CHOICE_ROW_ANCHOR))
}

pub(super) fn control_at(card:&BoardCard,m:Point,z:f32,outgoing:&[&BoardConnection],cards:&HashMap<i64,&BoardCard>) -> Option<CardControl> {
    if z<0.44 { return None; }
    if z>=0.58 {
        if let Some(target)=hit_world_field(card,m){return Some(CardControl::FieldPicker(target));}
    }
    match card.card_type.as_str() {
        "jump" if !is_answer_card(card)&&z>=0.58&&jump_action_rect(card).contains(m)
            &&card_answers(card,&card_field_values(&card.extra_json),outgoing,cards).len()<MAX_AUTHORED_ANSWERS=>Some(CardControl::AddOption),
        "scene" if z>=0.58 && action_rect(card).contains(m) => Some(CardControl::SceneText),
        "note" if z>=0.58 && note_bookmark_rect(card).contains(m) => Some(CardControl::NoteText),
        "note" if z>=0.58 && note_title_rect(card).contains(m) => Some(CardControl::RenameTitle),
        "ending" if z>=0.58 && final_title_rect(card).contains(m) => Some(CardControl::RenameTitle),
        "ending" if z>=0.58 && action_rect(card).contains(m) => Some(CardControl::EndingTest),
        _ if is_answer_card(card) => {
            let w=card_size(card).width;
            let x=m.x-card.x as f32;
            let y=m.y-card.y as f32;
            let choices=choice_rows(card,outgoing,cards);
            if z>=0.58 && choice_add_rect(card,&choices).is_some_and(|r|r.contains(m)) {return Some(CardControl::AddOption);}
            for (i,row) in choices.rows.iter().enumerate() {
                let top=row_top(choices.header,i);
                let at_port=(x-w).abs()*z<=11. && (y-top-ROW_H*0.5).abs()<=ROW_H*0.48;
                if at_port && row_has_physical_socket(row,outgoing) {
                    return Some(if let Some(id)=row.edge_id {CardControl::Follow(id)} else {CardControl::ChoiceCable(row.title.clone())});
                }
                if z>=0.58 && x>=10. && x<=w-11. && y>=top && y<=top+ROW_H {
                    if let Some(id)=row.edge_id {return Some(if x<35. { CardControl::EditBound(id) } else { CardControl::Follow(id) });}
                    if x>=w-66. {return Some(CardControl::ChoiceCable(row.title.clone()));}
                    return Some(CardControl::EditOption(row.title.clone()));
                }
            }
            None
        }
        _=>None,
    }
}

/// Visible click control under the pointer. The authoritative hit check is
/// still control_at; this only supplies the exact paint extent, and excludes
/// cable sockets/drag handles (including the connected Follow socket).
pub(super) fn control_feedback_rect(card:&BoardCard,m:Point,z:f32,control:&CardControl,
    outgoing:&[&BoardConnection],cards:&HashMap<i64,&BoardCard>)->Option<Rectangle>{
    if z<0.58||control_at(card,m,z,outgoing,cards).as_ref()!=Some(control){return None;}
    let rect=match control{
        CardControl::FieldPicker(target)=>{
            let fields=BoardFields::read(&card.extra_json).unwrap_or_default();
            slot_layout(card,&fields).into_iter().find(|s|s.target==*target&&s.rect.contains(m))?.rect
        }
        CardControl::SceneText|CardControl::EndingTest=>action_rect(card),
        CardControl::NoteText=>note_bookmark_rect(card),
        CardControl::RenameTitle=>if card.card_type=="note"{note_title_rect(card)}else{final_title_rect(card)},
        CardControl::AddOption=>if card.card_type=="jump"&&!is_answer_card(card){jump_action_rect(card)}else{choice_add_rect(card,&choice_rows(card,outgoing,cards))?},
        CardControl::ChoiceCable(_)=>return None,
        CardControl::EditOption(_)|CardControl::EditBound(_)|CardControl::Follow(_)=>{
            let w=card_size(card).width;
            let choices=choice_rows(card,outgoing,cards);
            let index=choices.rows.iter().position(|row|match control{
                CardControl::EditOption(label)=>row.edge_id.is_none()&&row.title==*label,
                CardControl::EditBound(edge)|CardControl::Follow(edge)=>row.edge_id==Some(*edge),
                _=>false,
            })?;
            let y=row_top(choices.header,index);
            let (left,right)=match control{
                CardControl::EditOption(_)=>(10.,w-66.),
                CardControl::EditBound(_)=>(10.,35.),
                _=>{
                    // A bound answer may also follow from its cable socket.
                    // At reduced zoom, that socket's screen-space hit radius
                    // intrudes slightly into the row: do not paint it as a
                    // button or include it within the held border.
                    let right=if row_has_physical_socket(&choices.rows[index],outgoing){(w-11.).min(w-11./z)}else{w-11.};
                    (35.,right)
                },
            };
            if right<=left{return None;}
            Rectangle::new(local_at(card,left,y),Size::new(right-left,ROW_H))
        }
    };
    rect.contains(m).then_some(rect)
}

pub(super) fn contains_cjk(value:&str)->bool {
    // Japanese IME input can intentionally use half-width Kana (including
    // voiced marks) and full-width Latin/punctuation. These are authored
    // text, not an instruction to switch the interface language. Select the
    // same Advanced measure/paint path as conventional Han and Kana.
    value.chars().any(|c|matches!(c,'\u{3040}'..='\u{30ff}'|'\u{3400}'..='\u{9fff}'|'\u{f900}'..='\u{faff}'|'\u{ff01}'..='\u{ff9f}'|'\u{20000}'..='\u{2ffff}'))
}
/// The exact style used by both Paragraph measurement and Canvas paint.
/// UI CJK families match localized_text_in; non-CJK RU/Latin retains the
/// existing Basic default/serif path and spacing.
pub(super) fn label_style(value:&str,bold:bool,serif:bool)->(iced::Font,Shaping){
    let locale=current_locale();
    let mut font=iced::Font {weight:if bold{iced::font::Weight::Bold}else{iced::font::Weight::Normal},
        family:if serif{iced::font::Family::Serif}else{iced::Font::DEFAULT.family},..iced::Font::DEFAULT};
    let advanced=contains_cjk(value)||matches!(locale,Locale::ZhHans|Locale::Ja);
    if advanced{
        #[cfg(target_os="windows")]
        let family=match locale{Locale::ZhHans=>Some("Microsoft YaHei UI"),Locale::Ja=>Some("Yu Gothic UI"),_=>None};
        #[cfg(not(target_os="windows"))]
        let family=match locale{Locale::ZhHans=>Some("Noto Sans CJK SC"),Locale::Ja=>Some("Noto Sans CJK JP"),_=>None};
        if let Some(name)=family{font.family=iced::font::Family::Name(name);}
    }
    (font,if advanced{Shaping::Advanced}else{Shaping::Basic})
}

pub(super) fn label_width(value: &str, size: f32, bold: bool) -> f32 { styled_label_width(value,size,bold,false) }
fn styled_label_width(value: &str, size: f32, bold: bool, serif:bool) -> f32 {
    // Measured with the exact on-screen font. Cache repeats, e.g. every pan frame.
    type Widths = std::cell::RefCell<HashMap<(String,u32,bool,bool,Locale),f32>>;
    thread_local! { static WIDTHS: Widths = Widths::default(); }
    let key=(value.to_owned(),size.to_bits(),bold,serif,current_locale());
    let (font,shaping)=label_style(value,bold,serif);
    if let Some(width) = WIDTHS.with(|cache| cache.borrow().get(&key).copied()) { return width; }
    let width = Paragraph::with_text(Text {
        content: value, bounds: Size::INFINITY, size: iced::Pixels(size), line_height: LineHeight::Relative(1.2),
        font, horizontal_alignment: iced::alignment::Horizontal::Left,
        vertical_alignment: iced::alignment::Vertical::Top, shaping, wrapping: Wrapping::None,
    }).min_width();
    WIDTHS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 8192 { cache.clear(); }
        cache.insert(key,width);
    });
    width
}

pub(super) fn clipped_label(value:&str,available:f32,size:f32,bold:bool)->String { styled_clipped_label(value,available,size,bold,false) }
fn styled_clipped_label(value: &str, available: f32, size: f32, bold: bool, serif:bool) -> String {
    if styled_label_width(value,size,bold,serif) <= available { return value.to_owned(); }
    if styled_label_width("…",size,bold,serif) > available { return String::new(); }
    let ends: Vec<_> = value.char_indices().map(|(offset,_)|offset).chain([value.len()]).collect();
    let (mut lo,mut hi)=(0,ends.len()-1);
    while lo < hi {
        let probe=(lo+hi+1)/2;
        if styled_label_width(&format!("{}…",value[..ends[probe]].trim_end()),size,bold,serif) <= available { lo=probe; }
        else { hi=probe-1; }
    }
    format!("{}…",value[..ends[lo]].trim_end())
}

fn pixel_lines(value:&str,available:f32,size:f32,bold:bool,max_lines:usize)->Vec<String>{styled_pixel_lines(value,available,size,bold,max_lines,false)}
fn styled_pixel_lines(value: &str, available: f32, size: f32, bold: bool, max_lines: usize, serif:bool) -> Vec<String> {
    let source: String = value.chars().take(360).collect();
    // Chinese/Japanese naturally lack inter-word spaces. Break at Unicode
    // scalar boundaries in the board's bounded preview, preserving authored
    // text untouched in the model. The same measured width decides every row.
    if contains_cjk(&source){
        let mut lines=Vec::new();let compact=source.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut rest=compact.as_str();
        while !rest.is_empty()&&lines.len()<max_lines{
            if lines.len()+1==max_lines{lines.push(styled_clipped_label(rest,available,size,bold,serif));break;}
            let mut end=0;
            for (i,c) in rest.char_indices(){
                let next=i+c.len_utf8();
                if styled_label_width(&rest[..next],size,bold,serif)>available&&end>0{break;}
                end=next;
                if styled_label_width(&rest[..end],size,bold,serif)>available{break;}
            }
            if end==0{break;}
            lines.push(styled_clipped_label(rest[..end].trim_end(),available,size,bold,serif));
            rest=rest[end..].trim_start();
        }
        return lines;
    }
    let words: Vec<_> = source.split_whitespace().collect();
    let mut lines=Vec::new();
    let mut rest=words.as_slice();
    while !rest.is_empty() && lines.len()<max_lines {
        if lines.len()+1==max_lines {
            lines.push(styled_clipped_label(&rest.join(" "),available,size,bold,serif));
            break;
        }
        let mut count=1;
        while count<rest.len() && styled_label_width(&rest[..=count].join(" "),size,bold,serif)<=available { count+=1; }
        lines.push(styled_clipped_label(&rest[..count].join(" "),available,size,bold,serif));
        rest=&rest[count..];
    }
    lines
}

struct CardPaint {
    origin: Point,
    size: Size, // shared model geometry, not an independent visual size
    zoom: f32,
    surface: Color,
    quiet: Color,
    row: Color,
    hover: Color,
    line: Color,
    ink: Color,
    muted: Color,
}

pub(super) fn board_ink() -> Color { board_tone(0x1C1C1C, 0xEEF1F7) }
pub(super) fn board_soft_ink() -> Color { board_tone(0x606060, 0xA8B3C4) }
pub(super) fn board_line() -> Color { board_tone(0xCCCCCC, 0x424B5B) }
// Use the real theme setting, not a second board-only accent. Filled decorations
// use the exact color; fine text and strokes keep the hue and only correct
// luminance where the chosen accent is illegible on their own surface.
fn luminance(c:Color)->f32 {
    let linear=|x:f32|if x<=0.04045{x/12.92}else{((x+0.055)/1.055).powf(2.4)};
    0.2126*linear(c.r)+0.7152*linear(c.g)+0.0722*linear(c.b)
}
pub(super) fn contrast_ratio(a:Color,b:Color)->f32 {
    let (a,b)=(luminance(a),luminance(b)); (a.max(b)+0.05)/(a.min(b)+0.05)
}
pub(super) fn contrasting_accent(background:Color, minimum:f32)->Color {
    let color=pal_accent();
    if contrast_ratio(color,background)>=minimum{return color;}
    let toward=if contrast_ratio(Color::BLACK,background)>contrast_ratio(Color::WHITE,background){Color::BLACK}else{Color::WHITE};
    let mix=|t:f32| Color::from_rgb(color.r+(toward.r-color.r)*t,color.g+(toward.g-color.g)*t,color.b+(toward.b-color.b)*t);
    let (mut lo,mut hi)=(0.,1.);
    for _ in 0..12 {let mid=(lo+hi)*0.5;if contrast_ratio(mix(mid),background)>=minimum{hi=mid;}else{lo=mid;}}
    mix(hi)
}
pub(super) fn board_background()->Color {board_tone(0xF2F2F2,0x191E27)}
pub(super) fn board_accent() -> Color { contrasting_accent(board_background(),3.) }
pub(super) fn board_tone(light: u32, dark: u32) -> Color {
    hex(if is_dark() { dark } else { light })
}

impl CardPaint {
    fn new(card: &BoardCard, z: f32) -> Self {
        Self {
            origin: Point::new(card.x as f32 * z, card.y as f32 * z), size: card_size(card), zoom: z,
            surface: hex(0xFBFAF6),
            quiet: hex(0xF3F5EF),
            row: hex(0xEFF2ED),
            hover: hex(0xDCECE4),
            line: hex(0x929B98),
            ink: hex(0x1D2B2F),
            muted: hex(0x64747D),
        }
    }

    fn point(&self, x: f32, y: f32) -> Point {
        Point::new(self.origin.x + x*self.zoom, self.origin.y + y*self.zoom)
    }

    fn scale(&self, w: f32, h: f32) -> Size { Size::new(w*self.zoom,h*self.zoom) }

    fn rect(&self, frame: &mut Frame, x: f32, y: f32, w: f32, h: f32, fill: Color) {
        frame.fill_rectangle(self.point(x,y),self.scale(w,h),fill);
    }

    fn round(&self, frame: &mut Frame, x: f32, y: f32, w: f32, h: f32, r: f32, fill: Color) {
        frame.fill(&rounded_rect(self.point(x,y),self.scale(w,h),r*self.zoom),fill);
    }

    fn font_px(&self, font: f32, floor: f32) -> f32 { (font * self.zoom).max(floor) }

    fn text(&self, frame: &mut Frame, value: &str, x: f32, y: f32, width: f32, font: f32, floor: f32, color: Color, bold: bool) { self.styled_text(frame,value,x,y,width,font,floor,color,bold,false); }
    fn styled_text(&self,frame:&mut Frame,value:&str,x:f32,y:f32,width:f32,font:f32,floor:f32,color:Color,bold:bool,serif:bool){
        let px = self.font_px(font,floor);
        let source: String = value.chars().take(360).collect();
        let value = styled_clipped_label(&source.split_whitespace().collect::<Vec<_>>().join(" "),width*self.zoom,px,bold,serif);
        if value.is_empty() { return; }
        let (font,shaping)=label_style(&value,bold,serif);
        frame.fill_text(canvas::Text {
            content:value,position:self.point(x,y),color,size:iced::Pixels(px),
            font,shaping,..canvas::Text::default()
        });
    }

    fn passage(&self, frame: &mut Frame, value: &str, x: f32, y: f32, width: f32, max_lines: usize) {
        for (i,line) in pixel_lines(value,width*self.zoom,self.font_px(13.,9.),false,max_lines).iter().enumerate() {
            self.text(frame,line,x,y+18.*i as f32,width,13.,9.,self.muted,false);
        }
    }

    fn heading(&self, frame: &mut Frame, value: &str, x: f32, y: f32, width: f32,
        font: f32, max_lines: usize, color: Color) -> f32 {
        let rows=pixel_lines(value,width*self.zoom,self.font_px(font,11.),true,max_lines);
        for (i,line) in rows.iter().enumerate() {
            self.text(frame,line,x,y+(font+1.)*i as f32,width,font,11.,color,true);
        }
        rows.len().saturating_sub(1) as f32*(font+1.)
    }

    fn shape(&self, kind: CardKind) -> canvas::Path {
        let (w,h) = (self.size.width,self.size.height);
        let radius = match kind {
            CardKind::Logic => return canvas::Path::new(|b| {
                b.move_to(self.point(11.,0.));b.line_to(self.point(w-15.,0.));
                b.line_to(self.point(w,15.));b.line_to(self.point(w,h-11.));b.line_to(self.point(w-11.,h));
                b.line_to(self.point(0.,h));b.line_to(self.point(0.,11.));b.close();
            }),
            CardKind::Scene => 11.,
            CardKind::Choice => 8.,
            CardKind::Note => 3.,
            CardKind::Speech => return canvas::Path::new(|b| {
                b.move_to(self.point(11.,0.));b.line_to(self.point(w-11.,0.));b.quadratic_curve_to(self.point(w,0.),self.point(w,11.));
                b.line_to(self.point(w,h-19.));b.quadratic_curve_to(self.point(w,h-8.),self.point(w-11.,h-8.));
                b.line_to(self.point(35.,h-8.));b.line_to(self.point(23.,h));b.line_to(self.point(23.,h-8.));b.line_to(self.point(11.,h-8.));
                b.quadratic_curve_to(self.point(0.,h-8.),self.point(0.,h-19.));b.line_to(self.point(0.,11.));b.quadratic_curve_to(self.point(0.,0.),self.point(11.,0.));b.close();
            }),
            CardKind::Ending => {
                // A flat entry edge and a quiet rounded close, without a second frame.
                let l=10.; let r=(h*0.43).min(w*0.30).min(70.);
                return canvas::Path::new(|b| {
                    b.move_to(self.point(l,0.));
                    b.line_to(self.point(w-r,0.));
                    b.quadratic_curve_to(self.point(w,0.),self.point(w,r));
                    b.line_to(self.point(w,h-r));
                    b.quadratic_curve_to(self.point(w,h),self.point(w-r,h));
                    b.line_to(self.point(l,h));
                    b.quadratic_curve_to(self.point(0.,h),self.point(0.,h-l));
                    b.line_to(self.point(0.,l));
                    b.quadratic_curve_to(self.point(0.,0.),self.point(l,0.));
                    b.close();
                });
            }
        };
        rounded_rect(self.origin,self.scale(w,h),radius*self.zoom)
    }

    fn circle(&self, frame: &mut Frame, x: f32, y: f32, r: f32, color: Color) {
        frame.fill(&canvas::Path::circle(self.point(x,y),r*self.zoom),color);
    }

    fn stripe(&self, frame: &mut Frame, points: &[(f32,f32)], color: Color) {
        let Some(&(x0,y0))=points.first() else{return};
        if points.len()<2{return;}
        let (left,top,right,bottom)=points.iter().fold((x0,y0,x0,y0),|(l,t,r,b),&(x,y)|(l.min(x),t.min(y),r.max(x),b.max(y)));
        let width=(1.6*self.zoom).max(0.9);
        // Iced/TinySkia culls geometrically zero-area stroked paths prior to
        // applying their stroke expansion. The plus, arrow shaft and document
        // rules are exactly such axis-aligned paths. Render their *actual*
        // stroke footprint as a thin filled rectangle in screen coordinates,
        // like the existing flat_board_edge fallback. This also fixes low zoom.
        let a=self.point(left,top);let d=self.scale(right-left,bottom-top);
        if d.height<=f32::EPSILON && d.width>f32::EPSILON{
            frame.fill_rectangle(Point::new(a.x,a.y-width*0.5),Size::new(d.width,width),color);return;
        }
        if d.width<=f32::EPSILON && d.height>f32::EPSILON{
            frame.fill_rectangle(Point::new(a.x-width*0.5,a.y),Size::new(width,d.height),color);return;
        }
        if d.width<=f32::EPSILON && d.height<=f32::EPSILON{return;}
        let path = canvas::Path::new(|b| {
            b.move_to(self.point(x0,y0));
            for (x,y) in &points[1..] { b.line_to(self.point(*x,*y)); }
        });
        frame.stroke(&path,canvas::Stroke::default().with_color(color).with_width(width));
    }
}

fn title<'a>(card: &'a BoardCard, fallback: &'a str) -> &'a str {
    if card.title.trim().is_empty() { fallback } else { &card.title }
}

/// The painted title is an external label, never a new saved node or port.
/// Keep an 11px localized type at overview zoom. At extreme zoom this
/// screen-space band can exceed model spacing; the graph occludes labels
/// against neighboring physical cards instead of painting through them.
pub(super) const TITLE_BAND_H:f32=44.;
const TITLE_FONT_MIN:f32=11.;
const TITLE_GAP:f32=2.5;
pub(super) const TITLE_MIN_SCREEN:f32=TITLE_FONT_MIN*1.2+TITLE_GAP;
pub(super) fn title_padding(z:f32)->f32{(TITLE_BAND_H*z).max(TITLE_MIN_SCREEN)}

fn default_card_title(card:&BoardCard)->&str {
    story_node_type(&card.card_type).map_or(match card.card_type.as_str(){
        "character"=>"Персонаж","location"=>"Локация","event"=>"Событие",
        "item"=>"Предмет","organization"=>"Организация","craft"=>"Крафт",
        "page"=>"Страница","note"=>"Заметка","action"=>"Действие","transition"=>"Переход","speech"=>"Реплика",_=>"Карточка",
    }, |t|t.title)
}
/// Stable canonical type names still drive stored default-title detection.
/// This display-only mapping never rewrites the actual BoardCard.
pub(super) fn display_card_type(kind:&str)->&'static str {
    t(match kind{
        "scene"=>UiKey::BoardScene,"dialogue"=>UiKey::BoardDialogueType,
        "choice"=>UiKey::BoardChoice,"condition"=>UiKey::BoardCondition,
        "instruction"|"action"=>UiKey::BoardAction,"jump"|"transition"=>UiKey::BoardTransition,
        "hub"=>UiKey::BoardHubType,"ending"=>UiKey::BoardEnding,
        "line"|"speech"=>UiKey::BoardDialogueLine,"character"=>UiKey::BoardCharacter,
        "location"=>UiKey::BoardLocation,"event"=>UiKey::BoardEvent,
        "item"=>UiKey::BoardItem,"organization"=>UiKey::BoardOrganization,
        "craft"=>UiKey::BoardCrafting,"page"=>UiKey::BoardPage,"note"=>UiKey::BoardNote,
        _=>UiKey::BoardCard,
    })
}
pub(super) fn display_field_target(target:BoardFieldTarget)->&'static str { t(field_target_key(target)) }
pub(super) fn field_target_key(target:BoardFieldTarget)->UiKey {
    use BoardFieldTarget::*;
    match target{
        DialogueLeft=>UiKey::BoardParticipantLeft,DialogueRight=>UiKey::BoardParticipantRight,
        SceneImage=>UiKey::BoardSceneImage,SceneParticipant=>UiKey::BoardSceneParticipant,
        ConditionContext=>UiKey::BoardConditionObject,TransitionFrom=>UiKey::BoardFrom,
        TransitionTo=>UiKey::BoardTo,HubContext=>UiKey::BoardHubContext,
        Portrait=>UiKey::BoardCharacter,LocationImage=>UiKey::BoardLocation,
        ItemImage=>UiKey::BoardItemImage,OrganizationEmblem=>UiKey::BoardOrganizationEmblem,
    }
}
pub(super) struct ExternalTitle {pub rect:Rectangle,pub(super) content:String,px:f32}
pub(super) fn external_title_hover(frame:&mut Frame,card:&BoardCard,pointer:Point,visible:Rectangle){
    let text=clipped_label(display_card_type(&card.card_type),(visible.width-20.).max(0.),13.,true);
    if text.is_empty(){return;}
    let width=label_width(&text,13.,true)+12.;
    let height=24.;
    let point=Point::new((pointer.x+12.).min(visible.x+visible.width-width).max(visible.x),
        (pointer.y-30.).max(visible.y).min(visible.y+visible.height-height));
    let bg=board_background();let ink=contrasting_accent(bg,4.5);
    let path=rounded_rect(point,Size::new(width,height),4.);
    frame.fill(&path,bg);
    frame.stroke(&path,canvas::Stroke::default().with_color(ink).with_width(1.));
    let(font,shaping)=label_style(&text,true,false);
    frame.fill_text(canvas::Text{content:text,position:Point::new(point.x+6.,point.y+4.),color:ink,
        size:iced::Pixels(13.),font,shaping,..canvas::Text::default()});
}
pub(super) fn needs_title_hover(card:&BoardCard,title:&ExternalTitle)->bool{
    title.content!=display_card_type(&card.card_type)
}

pub(super) fn external_title(card:&BoardCard,z:f32)->Option<ExternalTitle>{
    if !z.is_finite()||z<=0.{return None;}
    // A compact type kicker at ordinary zoom, never a large headline.
    // Keep the 11px overview floor; cap close-zoom lettering at 13px.
    let px=(12.*z).clamp(TITLE_FONT_MIN,13.);
    let content=clipped_label(display_card_type(&card.card_type),card_size(card).width*z,px,true);
    if content.is_empty(){return None;}
    let width=label_width(&content,px,true).min(card_size(card).width*z);
    let height=px*1.2;
    let gap=if z<=0.2 {0.5}else{TITLE_GAP};
    let left=card.x as f32*z;let top=card.y as f32*z;
    let above=|edge:f32|Rectangle::new(Point::new(left,edge-height-gap),Size::new(width,height));
    let rect=above(top);
    // Hub and A3 ending have a real rectangular body below their diamond
    // or flag. Anchor the type to that body's top-left corner, not empty
    // canvas above the stored model bounds. At overview zoom keep the old
    // top-left overview label when the body-adjacent space cannot fit it.
    let attached=match card.card_type.as_str(){
        "hub"=>{
            let d=hub_diamond(card);
            let shape=Rectangle::new(Point::new(d.x*z,d.y*z),Size::new(d.width*z,d.height*z)).expand(1.);
            Some(((d.y+d.height+HUB_PANEL_GAP)*z,shape))
        }
        "ending"=>{
            let flag=Rectangle::new(Point::new(left+(card_size(card).width-22.)*z,top+z),
                Size::new(22.*z,(TERMINAL_FLAG_GAP-1.)*z)).expand(1.);
            Some((top+TERMINAL_FLAG_GAP*z,flag))
        }
        _=>None,
    };
    let rect=attached.and_then(|(edge,shape)|{
        // At moderate overview zoom an ending's top port can be close to
        // the wider type label. Try a few extra pixels above the actual
        // body rather than jumping back to the flag's height. Ordinary
        // zoom retains the same short gap used by every other type.
        let extra=if card.card_type=="ending"&&z>0.2&&z<0.58{5}else{0};
        (0..=extra).map(|i|Rectangle::new(Point::new(left,edge-height-gap-i as f32),Size::new(width,height)))
            .find(|candidate|{
                if candidate.intersects(&shape){return false;}
                // Keep the entire label outside the painted port (7.5px
                // radius plus stroke) and its center outside the existing
                // 13px hit/snap zone. Ports retain their original priority.
                ["top","bottom","left","right"].into_iter().all(|side|{
                    let p=graph_anchor_point(card,side);let p=Point::new(p.x*z,p.y*z);
                    let nearest=Point::new(p.x.clamp(candidate.x,candidate.x+candidate.width),
                        p.y.clamp(candidate.y,candidate.y+candidate.height));
                    (nearest.x-p.x).hypot(nearest.y-p.y)>8.5&&
                        (candidate.center_x()-p.x).hypot(candidate.center_y()-p.y)>13.
                })
            })
    }).unwrap_or(rect);
    Some(ExternalTitle{rect,content,px})
}
pub(super) fn draw_external_title(frame:&mut Frame,title:ExternalTitle){
    let(font,shaping)=label_style(&title.content,true,false);
    frame.fill_text(canvas::Text{content:title.content,position:title.rect.position(),
        color:contrasting_accent(board_background(),4.5),size:iced::Pixels(title.px),
        font,shaping,..canvas::Text::default()});
}
// Conservative culling/batching includes the above-card label band even
// without measuring off-screen strings.
pub(super) fn visual_card_bounds(card:&BoardCard,z:f32)->Rectangle {
    let s=card_size(card);
    let pad=title_padding(z);
    Rectangle::new(Point::new(card.x as f32*z,card.y as f32*z-pad),Size::new(s.width*z,s.height*z+pad))
}
// Keep the author's name inside the artwork. An unchanged default type
// title is already represented by the exterior label; names with different
// casing are authored values and remain visible.
fn authored_name(card:&BoardCard)->&str{
    let name=card.title.trim();
    if name==default_card_title(card)||(card.linked_object_id.is_none()&&name==display_card_type(&card.card_type)){""}else{name}
}
fn authored_heading(p:&CardPaint,frame:&mut Frame,card:&BoardCard,x:f32,y:f32,w:f32,size:f32){
    let name=authored_name(card);
    if !name.is_empty(){p.text(frame,name,x,y,w,size,8.,p.ink,true);}
}

fn aspect_fit(container: f32, w: u32, h: u32) -> Size {
    let scale = (container/w.max(1) as f32).min(container/h.max(1) as f32);
    Size::new(w as f32 * scale,h as f32 * scale)
}

/// Cards that do not overlap can share a renderer layer. Keep the existing
/// painter/hit order by flushing before a new card covers any in the batch.
#[derive(Default)]
pub(super) struct CardPaintBatch(Vec<Rectangle>);

impl CardPaintBatch {
    pub(super) fn start_card(&mut self, bounds: Rectangle) -> bool {
        let needs_layer = self.0.iter().any(|other| other.intersects(&bounds));
        if needs_layer { self.0.clear(); }
        self.0.push(bounds);
        needs_layer
    }
}

/// Outgoing transitions are already indexed per card, not scanned for every card.
pub(super) fn draw_card_with_images(
    frame:&mut Frame, card:&BoardCard, z:f32, outline:Color, outline_width:f32,
    outgoing:&[&BoardConnection], cards:&HashMap<i64,&BoardCard>,
    thumbnail:Option<&(ImageHandle,(u32,u32))>, hover:Option<Point>, active_answer:Option<&str>,
    images:&HashMap<String,(ImageHandle,(u32,u32))>,dragged_world_kind:Option<&str>,visible_choice_socket:Option<Point>,
) -> Color {
    let p=CardPaint::new(card,z);
    if let Some(surface)=draw_special_card(frame,&p,card,outline,outline_width,thumbnail,hover,images,outgoing,cards,dragged_world_kind){return surface;}
    let k=kind(card);
    let (w,h)=(p.size.width,p.size.height);
    let detailed=z>=0.58;
    let values=card_field_values(&card.extra_json);
    let field=|k|values.get(k).and_then(Value::as_str).unwrap_or("").trim();
    let content=card.content.trim();
    // Low-saturation type surfaces plus readable pictograms/prefixes: distinct
    // even in either theme, without changing physical/application hit geometry.
    let surface=p.surface; let type_ink=contrasting_accent(surface,3.);
    let body=rounded_rect(p.origin,p.scale(w,h),8.*z);
    let emphasized=outline!=board_line();
    let hover=hover.filter(|at|board_workspace::near_card(card,*at,z));

    frame.fill(&body,surface);
    let hovered=|r:Rectangle| hover.is_some_and(|at|r.contains(at));
    let local_action=|frame:&mut Frame,label:&str| {
        if !detailed {return;}
        let zone=action_rect(card);
        let x=zone.x-card.x as f32;
        let y=zone.y-card.y as f32;
        let hot=hovered(zone);
        // Keep the entire visibly drawn button active, including label and arrow.
        p.round(frame,x,y,zone.width,zone.height,6.,if hot {p.hover} else {p.row});
        p.text(frame,label,x+9.,y+4.,zone.width-28.,12.,9.,if hot{p.ink}else{p.muted},true);
        let cx=x+zone.width-13.; let cy=y+12.;
        p.stripe(frame,&[(cx-2.,cy-3.),(cx+2.,cy),(cx-2.,cy+3.)],p.muted);
    };
    match k {
        CardKind::Scene => {
            let x=14.;
            p.stripe(frame,&[(14.,9.),(26.,9.),(26.,21.),(14.,21.),(14.,9.)],type_ink);
            p.stripe(frame,&[(14.,15.),(26.,15.)],type_ink);
            if detailed {
                authored_heading(&p,frame,card,35.,9.,w-49.,13.);
                let preview=if !field("scene_summary").is_empty() {field("scene_summary")}
                    else if !content.is_empty(){content}else{field("scene_goal")};
                let y=34.;
                let reserved=if detailed {42.} else {12.};
                let n=(((h-reserved-y)/18.).floor() as usize).min(if detailed {3} else {1});
                if n>0 {
                    let mut start=x;
                    if detailed {
                        if let Some((image,(iw,ih)))=thumbnail {
                            if h-reserved-y>30. {
                                let fit=aspect_fit(31.,*iw,*ih);
                                frame.draw_image(Rectangle::new(p.point(x,y+3.),p.scale(fit.width,fit.height)),image);
                                start+=40.;
                            }
                        }
                    }
                    p.passage(frame,preview,start,y,w-start-x,n);
                }
                if detailed {
                    p.rect(frame,x,h-40.,w-2.*x,1./z.max(0.58),p.row);
                    local_action(frame,t(UiKey::BoardSceneText));
                }
            }
        }
        CardKind::Choice => {
            // The chosen Atlas template keeps a single warm-paper surface;
            // row sockets still use the same authoritative model positions.
            p.stripe(frame,&[(14.,13.),(22.,13.),(27.,9.)],type_ink);
            p.stripe(frame,&[(22.,13.),(27.,17.)],type_ink);
            if detailed {
                authored_heading(&p,frame,card,33.,7.,w-46.,13.);
                let name=title(card,"Что выбрать?");
                let prompt=field("choice_prompt");
                if !prompt.is_empty()&&prompt!=name {p.text(frame,prompt,13.,30.,w-26.,13.,9.,p.ink,false);}
            }
            let list=choice_rows(card,outgoing,cards);
            for (i,row) in list.rows.iter().enumerate() {
                let top=row_top(list.header,i);
                let socket=row_socket(card,list.header,i);
                let hot=hover.is_some_and(|m| (m.y-socket.y).abs()<=ROW_H*0.5 &&
                    m.x>=card.x as f32+8. && m.x<=card.x as f32+w+11./z);
                let armed=active_answer.is_some_and(|label|label.trim()==row.title.trim());
                let bed=if hot||armed {p.hover} else {p.row};
                let row_path=rounded_rect(p.point(8.,top),p.scale(w-13.,ROW_H),5.*z);
                frame.fill(&row_path,bed);
                frame.stroke(&row_path,canvas::Stroke::default().with_color(p.line).with_width(0.9*z.max(0.65)));
                if z>=0.44 {
                    // Center text independently of zoom; the port geometry stays in model units.
                    let y=top+(ROW_H-p.font_px(12.,9.)/z)*0.45;
                    if detailed {
                        p.round(frame,12.,top+3.,20.,16.,4.,p.row);
                        let editing=hover.is_some_and(|m|hot && m.x-(card.x as f32)<35.);
                        if editing {
                            p.stripe(frame,&[(17.,top+15.),(18.,top+11.),(25.,top+5.),(28.,top+8.),(21.,top+14.),(17.,top+15.)],p.ink);
                        } else { p.text(frame,&format!("{}",i+1),15.,y,16.,10.,8.,p.muted,true); }
                    }
                    let display=displayed_answer(row,outgoing,cards);
                p.text(frame,&display,if detailed{38.}else{16.},y,w-if row.linked(){if detailed{63.}else{41.}}else if detailed{110.}else{33.},12.,9.,p.ink,false);
                    if row.linked() && !row_has_physical_socket(row,outgoing) {
                        p.stripe(frame,&[(w-22.,top+7.),(w-18.,top+11.),(w-22.,top+15.)],p.muted);
                    }
                } else {
                    p.rect(frame,16.,top+10.,(w-36.)*0.68,1.4/z.max(0.25),p.line);
                }
                if z>=0.44 && visible_choice_socket.is_some_and(|at|at==socket) && row_has_physical_socket(row,outgoing) {
                    let center=p.point(w,top+ROW_H*0.5);
                    let radius=if hot||armed {6.2} else {4.0};
                    let stroke=if hot||armed {board_accent()} else {p.muted};
                    let port=if row.linked() {
                        rounded_rect(Point::new(center.x-radius,center.y-radius),Size::new(2.*radius,2.*radius),2.)
                    } else {canvas::Path::circle(center,radius)};
                    frame.fill(&port,if armed||hot {board_accent()} else if row.linked(){p.muted}else{surface});
                    frame.stroke(&port,canvas::Stroke::default().with_color(stroke).with_width(1.3));
                }
                if !row.linked() && detailed {
                    let tone=if hot{board_accent()}else{p.muted};
                    // Allocate the full existing 55-model-unit goal
                    // action. The plus, its gap and caption remain wholly
                    // inside the same x >= w-66 hit target.
                    p.rect(frame,w-64.,top+10.5,6.,1./z,tone);
                    p.rect(frame,w-61.5,top+8.,1./z,6.,tone);
                    p.text(frame,t(UiKey::BoardGoal),w-54.,top+4.,43.,10.,8.,tone,true);
                }
            }
            if let Some(zone)=choice_add_rect(card,&list) {
                let x=zone.x-card.x as f32; let y=zone.y-card.y as f32;
                p.round(frame,x,y,zone.width,zone.height,4.,if hovered(zone){p.hover}else{p.quiet});
                atlas_dashes(&p,frame,x,y,zone.width,zone.height,type_ink);
                if detailed {
                    if list.rows.is_empty(){
                        let cx=x+zone.width*0.5;let cy=y+zone.height*0.40;
                        p.stripe(frame,&[(cx-5.,cy),(cx+5.,cy)],type_ink);
                        p.stripe(frame,&[(cx,cy-5.),(cx,cy+5.)],type_ink);
                        atlas_center_text(&p,frame,t(UiKey::BoardAddOption2),x+4.,(cy+11.).min(y+zone.height-15.),zone.width-8.,12.,type_ink,true);
                    }else{atlas_center_text(&p,frame,t(UiKey::BoardAddOption),x,y+4.,zone.width,11.,type_ink,true);}
                }
            } else if list.hidden>0 && detailed {
                let y=row_top(list.header,list.rows.len()).min(h-20.);
                p.round(frame,8.,y,(w-16.).min(66.),17.,5.,p.row);
                p.text(frame,&f(UiKey::BoardMore,&[("p0",&list.hidden.to_string())]),16.,y+2.,50.,10.,8.,p.muted,true);
            }
        }
        CardKind::Ending => {
            // The check is content, never a button or a misleading output port.
            let (cx,cy)=(28.,34.);
            p.circle(frame,cx,cy,14.,surface);
            p.stripe(frame,&[(cx-5.,cy),(cx-1.6,cy+3.3),(cx+5.4,cy-4.)],type_ink);
            let x=49.;
            if detailed {
                authored_heading(&p,frame,card,x,10.,w-x-16.,13.);
                let result=if field("ending_result").is_empty(){content}else{field("ending_result")};
                let y=34.;
                let n=(((h-37.-y)/18.).floor() as usize).min(2);
                if detailed && !result.is_empty() && n>0 {p.passage(frame,result,x,y,w-x-16.,n);}
                local_action(frame,t(UiKey::BoardPreviewEnding));
            }
        }
        CardKind::Note => {
            // A square-cornered annotation with a quiet chat cue; it isn't a manuscript page.
            let icon=canvas::Path::new(|b| {
                b.move_to(p.point(14.,10.));b.line_to(p.point(27.,10.));b.line_to(p.point(27.,19.));
                b.line_to(p.point(20.,19.));b.line_to(p.point(16.,22.));b.line_to(p.point(16.,19.));
                b.line_to(p.point(14.,19.));b.close();
            });
            frame.stroke(&icon,canvas::Stroke::default().with_color(type_ink).with_width(z.max(1.)));
            if detailed {
                authored_heading(&p,frame,card,35.,7.,w-50.,13.);
                let x0=14.;
                if detailed {
                    let y=32.;
                    let x=if let Some((image,(iw,ih)))=thumbnail {
                        let fit=aspect_fit(47.,*iw,*ih);
                        frame.draw_image(Rectangle::new(p.point(x0,y+3.),p.scale(fit.width,fit.height)),image);
                        x0+54.
                    } else {x0};
                    let note=card.card_type=="note";
                    let reserved=if note {39.} else {11.};
                    let max=(((h-y-reserved)/18.).floor() as usize).min(4);
                    if max>0 {p.passage(frame,content,x,y,w-x-14.,max);}
                    if note {local_action(frame,t(UiKey::BoardEditNote));}
                }
            }
        }
        CardKind::Speech|CardKind::Logic => {
            if k==CardKind::Speech {
                if card.card_type=="line" {
                    p.stripe(frame,&[(15.,17.),(19.,11.),(19.,17.)],type_ink);
                    p.stripe(frame,&[(22.,17.),(26.,11.),(26.,17.)],type_ink);
                } else {
                    p.stripe(frame,&[(14.,9.),(29.,9.),(29.,18.),(23.,18.),(19.,22.),(19.,18.),(14.,18.),(14.,9.)],type_ink);
                    p.stripe(frame,&[(17.,13.),(26.,13.)],type_ink);
                }
            } else {
                match card.card_type.as_str() {
                    "jump" => {p.stripe(frame,&[(14.,20.),(18.,20.),(18.,12.),(28.,12.)],type_ink);p.stripe(frame,&[(24.,8.),(28.,12.),(24.,16.)],type_ink);}
                    "instruction" => {for (n,l) in [13.,8.,11.].into_iter().enumerate(){let y=10.+5.*n as f32;p.stripe(frame,&[(14.,y),(14.+l,y)],type_ink);}}
                    "hub" => {for y in [8.,15.,22.] {p.stripe(frame,&[(14.,15.),(21.,15.),(27.,y)],type_ink);}}
                    _ => {p.stripe(frame,&[(14.,15.),(21.,8.),(28.,15.),(21.,22.),(14.,15.)],type_ink);}
                }
            }
            if detailed {
                authored_heading(&p,frame,card,35.,7.,w-48.,13.);
                let x=14.;
                if detailed {
                    let fields=visible_card_fields(card);
                    let preview=fields.iter().find(|(key,_)|key!="Говорящий").map_or(content,|(_,v)|v.as_str());
                    let speaker=field("speaker");
                    let y=34.;
                    if !speaker.is_empty(){
                        p.text(frame,speaker,x,y,w-x-12.,11.,9.,p.muted,true);
                        p.passage(frame,preview,x,y+18.,w-x-14.,2);
                    } else {p.passage(frame,preview,x,y,w-x-14.,if card.card_type=="jump"{2}else{3});}
                    if card.card_type=="jump" {
                        if card_answers(card,&values,outgoing,cards).len()<MAX_AUTHORED_ANSWERS {local_action(frame,t(UiKey::BoardAddChoice2));}
                        else{
                            let zone=action_rect(card);
                            p.text(frame,t(UiKey::Board1010Options),zone.x-card.x as f32+9.,zone.y-card.y as f32+4.,zone.width-12.,12.,9.,p.muted,true);
                        }
                    }
                }
            }
        }
    }
    frame.stroke(&body,canvas::Stroke::default().with_color(if emphasized {outline}else{hex(0x98A19F)}).with_width(outline_width));
    surface
}

/// Model-space drop/click rectangles. A slot never exists only in the artwork.
/// Filled participant slots share the group target; add/replace is decided by
/// the editor, not by guessing at a pointer position.
#[derive(Clone, Copy, Debug)]
struct FieldSlot {
    target: BoardFieldTarget,
    rect: Rectangle,
    index: Option<usize>,
}
fn slot_layout(card:&BoardCard, fields:&BoardFields)->Vec<FieldSlot> {
    let Size{width:w,height:h}=card_size(card);
    let mut out=Vec::new();
    let mut add=|target,x,y,width,height,index| out.push(FieldSlot{
        target,rect:Rectangle::new(local_at(card,x,y),Size::new(width,height)),index
    });
    let visual_h=atlas_visual_h(h);
    match card.card_type.as_str() {
        "dialogue"=>{
            let left=fields.dialogue_left.len();
            let right=fields.dialogue_right.len();
            let single=left+right==0;
            let mut group=|target,n:usize,from_right:bool,show_add:bool| {
                let shown=n.min(3);
                let cells=shown+usize::from(show_add);
                if cells==0{return;}
                // A single real participant should not be drawn at the size
                // reserved for a hypothetical full group of eight. Each side
                // has its own fixed half so all existing add targets fit.
                let budget=(w-24.)/2.;
                let unit=((budget-(cells-1) as f32*4.)/cells as f32).min(118.);
                for i in 0..shown {
                    let x=if from_right {w-8.-unit-(unit+4.)*i as f32}else{8.+(unit+4.)*i as f32};
                    add(target,x,STORY_COMPACT_HEAD,unit,atlas_dialogue_h(w,h),Some(i));
                }
                if show_add {
                    let x=if from_right {w-8.-unit-(unit+4.)*shown as f32}else{8.+(unit+4.)*shown as f32};
                    add(target,x,STORY_COMPACT_HEAD,unit,atlas_dialogue_h(w,h),None);
                }
            };
            group(BoardFieldTarget::DialogueLeft,left,false,single||right>0);
            if !single {group(BoardFieldTarget::DialogueRight,right,true,true);}
        }
        "scene"=>{
            let split=(w*0.53).max(85.);
            let visual_h=scene_visual_h(h);
            add(BoardFieldTarget::SceneImage,8.,STORY_COMPACT_HEAD,split-12.,visual_h,None);
            let count=fields.scene_participants.len().min(8);
            let cells=(count+1).min(8);
            // Reflow only the existing participant/add fields. No fictional
            // slots, fixed-size board silhouette, and the same rects drive hits.
            let cols=match cells{1=>1,2..=4=>2,_=>4};
            let rows=(cells+cols-1)/cols;
            let bw=(w-split-10.-(cols-1) as f32*2.)/cols as f32;
            let bh=(visual_h-(rows-1) as f32*4.)/rows as f32;
            for i in 0..cells {
                add(BoardFieldTarget::SceneParticipant,split+(bw+2.)*(i%cols) as f32,
                    STORY_COMPACT_HEAD+(bh+4.)*(i/cols) as f32,bw,bh,(i<count).then_some(i));
            }
            if count==8{add(BoardFieldTarget::SceneParticipant,w-27.,6.,19.,18.,None);}
        }
        "condition"=>{
            let r=condition_slot(card);
            add(BoardFieldTarget::ConditionContext,r.x-card.x as f32,r.y-card.y as f32,r.width,r.height,None);
        }
        "jump" if !is_answer_card(card)=> {
            let width=transition_slot_w(w);
            add(BoardFieldTarget::TransitionFrom,8.,transition_head(card),width,transition_slot_h(card),None);
            add(BoardFieldTarget::TransitionTo,w-width-8.,transition_head(card),width,transition_slot_h(card),None);
        }
        "hub"=> {
            let d=hub_diamond(card);
            let panel_y=d.height+HUB_PANEL_GAP;
            let y=panel_y+26.;
            add(BoardFieldTarget::HubContext,8.,y,w-16.,(h-y-8.).max(1.),None);
        }
        "character"=>add(BoardFieldTarget::Portrait,8.,8.,portrait_width(w),h-16.,None),
        "location"=>add(BoardFieldTarget::LocationImage,1.,1.,w-2.,visual_h,None),
        "item"=>{let d=(h-24.).min(w*0.37);add(BoardFieldTarget::ItemImage,12.,12.,d,d,None);}
        "organization"=>{let d=organization_emblem_rect(card).width;add(BoardFieldTarget::OrganizationEmblem,10.,10.,d,d,None);}
        _=>{}
    }
    out
}
pub(super) fn hit_world_field(card:&BoardCard,m:Point)->Option<BoardFieldTarget>{
    if !matches!(card.card_type.as_str(),"dialogue"|"scene"|"condition"|"jump"|"hub"|"character"|"location"|"item"|"organization"){return None;}
    let fields=BoardFields::read(&card.extra_json).unwrap_or_default();
    slot_layout(card,&fields).into_iter().find(|s|s.rect.contains(m)).map(|s|s.target)
}
fn hub_diamond(card:&BoardCard)->Rectangle{
    let size=card_size(card);
    let d=(size.height*0.43).clamp(45.,80.).min(size.width-16.);
    Rectangle::new(local_at(card,(size.width-d)/2.,0.),Size::new(d,d))
}
pub(super) fn special_anchor(card:&BoardCard,anchor:&str)->Option<Point>{
    if card.card_type=="ending" {
        let s=card_size(card);
        let cy=(s.height+TERMINAL_FLAG_GAP)*0.5;
        return Some(match anchor{
            "top"=>local_at(card,s.width*0.5,TERMINAL_FLAG_GAP),
            "bottom"=>local_at(card,s.width*0.5,s.height),
            "left"=>local_at(card,0.,cy),
            _=>local_at(card,s.width,cy),
        });
    }
    if card.card_type=="hub" {
        let d=hub_diamond(card);let c=d.center();
        return Some(match anchor{
            "top"=>Point::new(c.x,d.y), "bottom"=>Point::new(c.x,d.y+d.height),
            "left"=>Point::new(d.x,c.y), _=>Point::new(d.x+d.width,c.y)
        });
    }
    if card.card_type=="condition" && matches!(anchor,"left"|"right"){
        let s=card_size(card);return Some(local_at(card,if anchor=="left"{0.}else{s.width},s.height-18.));
    }
    None
}
pub(super) fn special_contains(card:&BoardCard,m:Point)->Option<bool>{
    if card.card_type=="ending" {
        let s=card_size(card);
        let body=Rectangle::new(local_at(card,0.,TERMINAL_FLAG_GAP),Size::new(s.width,s.height-TERMINAL_FLAG_GAP));
        // Flag and pole are within the stored extent; the rest of the reserved gap is clear canvas.
        let flag=Rectangle::new(local_at(card,s.width-22.,1.),Size::new(22.,14.));
        let pole=Rectangle::new(local_at(card,s.width-3.,1.),Size::new(3.,TERMINAL_FLAG_GAP));
        let inside=|r:Rectangle| m.x>=r.x&&m.x<=r.x+r.width&&m.y>=r.y&&m.y<=r.y+r.height;
        return Some(inside(body)||inside(flag)||inside(pole));
    }
    if card.card_type!="hub"{return None;}
    let d=hub_diamond(card);let c=d.center();
    if (m.x-c.x).abs()+(m.y-c.y).abs()<=d.width/2. {return Some(true);}
    let s=card_size(card);
    Some(Rectangle::new(local_at(card,0.,d.height+HUB_PANEL_GAP),Size::new(s.width,s.height-d.height-HUB_PANEL_GAP)).contains(m))
}
pub(super) fn snapshot_paths(card:&BoardCard)->Vec<String>{
    let f=BoardFields::read(&card.extra_json).unwrap_or_default();
    let mut result=Vec::new();
    for slot in slot_layout(card,&f) {
        if let Some(s)=snap_for(&f,&slot){if !s.image_path.is_empty(){result.push(s.image_path.clone());}}
    }
    result
}
fn snap_for<'a>(fields:&'a BoardFields,s:&FieldSlot)->Option<&'a WorldSnapshot>{
    match s.target{
        BoardFieldTarget::DialogueLeft=>s.index.and_then(|i|fields.dialogue_left.get(i)).map(|p|&p.object),
        BoardFieldTarget::DialogueRight=>s.index.and_then(|i|fields.dialogue_right.get(i)).map(|p|&p.object),
        BoardFieldTarget::SceneParticipant=>s.index.and_then(|i|fields.scene_participants.get(i)).map(|p|&p.object),
        BoardFieldTarget::SceneImage=>fields.scene_image.as_ref(),
        BoardFieldTarget::ConditionContext=>fields.condition_context.as_ref(),
        BoardFieldTarget::TransitionFrom=>fields.transition_from.as_ref(),
        BoardFieldTarget::TransitionTo=>fields.transition_to.as_ref(),
        BoardFieldTarget::HubContext=>fields.hub_context.as_ref(),
        BoardFieldTarget::Portrait=>fields.portrait.as_ref(),
        BoardFieldTarget::LocationImage=>fields.location_image.as_ref(),
        BoardFieldTarget::ItemImage=>fields.item_image.as_ref(),
        BoardFieldTarget::OrganizationEmblem=>fields.organization_emblem.as_ref(),
        _=>None,
    }
}
// Display-only B1 cover previews. No source pixels/assets are modified. A
// bounded lazy cache avoids repeated decode work while panning and zooming.
// Only snapshot handles vetted by the existing project asset resolver may
// trigger a new path read; old linked-object paths continue to aspect-fit.
type AtlasImage=(ImageHandle,(u32,u32));
type AtlasKey=(iced::advanced::image::Id,u32,u32);
const ATLAS_CACHE_BYTES:usize=16*1024*1024;
const ATLAS_CACHE_ENTRIES:usize=256;
const ATLAS_DECODE_PIXELS:u64=32*1024*1024;
const ATLAS_DECODE_BYTES:usize=32*1024*1024;
const ATLAS_PREVIEW_SIDE:u32=384;
const ATLAS_SOURCE_SIDE:u32=8192;
const ATLAS_SOURCE_PIXELS:u64=16*1024*1024;
const ATLAS_SOURCE_BYTES:usize=16*1024*1024;
#[derive(Default)]
struct AtlasPreviewCache{
    entries:HashMap<AtlasKey,Option<AtlasImage>>,
    bytes:usize,
    decoded_pixels:u64,
    decoded_bytes:usize,
}
thread_local!{static ATLAS_PREVIEWS:std::cell::RefCell<AtlasPreviewCache>=std::cell::RefCell::new(AtlasPreviewCache::default());}
pub(super) fn clear_atlas_preview_cache(){
    ATLAS_PREVIEWS.with(|cache|*cache.borrow_mut()=AtlasPreviewCache::default());
}
fn atlas_image_dimensions_ok(w:u32,h:u32)->bool{
    w>0&&h>0&&w<=ATLAS_SOURCE_SIDE&&h<=ATLAS_SOURCE_SIDE&&u64::from(w)*u64::from(h)<=ATLAS_SOURCE_PIXELS
}
fn atlas_destination_aspect(w:f32,h:f32)->Option<(u32,u32)>{
    if !w.is_finite()||!h.is_finite()||w<1.||h<1.{return None;}
    let scale=ATLAS_PREVIEW_SIDE as f32/w.max(h);
    Some(((w*scale).round().clamp(1.,ATLAS_PREVIEW_SIDE as f32) as u32,(h*scale).round().clamp(1.,ATLAS_PREVIEW_SIDE as f32) as u32))
}
fn atlas_crop_image<I>(image:&I,dest:(u32,u32))->Option<AtlasImage>
where I:image::GenericImageView<Pixel=image::Rgba<u8>>{
    let (w,h)=image.dimensions();
    if !atlas_image_dimensions_ok(w,h) {return None;}
    let (dw,dh)=dest;
    let (cw,ch)=if u64::from(w)*u64::from(dh)>u64::from(h)*u64::from(dw){
        (((u64::from(h)*u64::from(dw))/u64::from(dh)).max(1).min(u64::from(w)) as u32,h)
    }else{
        (w,((u64::from(w)*u64::from(dh))/u64::from(dw)).max(1).min(u64::from(h)) as u32)
    };
    let crop=image::imageops::crop_imm(image,(w-cw)/2,(h-ch)/2,cw,ch);
    // Never upscale the source. Sample the bounded view without a full-size
    // extra RGBA clone; small original images stay small in the cache.
    let scale=(dw as f32/cw as f32).min(dh as f32/ch as f32).min(1.);
    let ow=(cw as f32*scale).round().max(1.) as u32;
    let oh=(ch as f32*scale).round().max(1.) as u32;
    let preview=image::imageops::resize(&*crop,ow,oh,image::imageops::FilterType::Triangle);
    Some((ImageHandle::from_rgba(ow,oh,preview.into_raw()),(ow,oh)))
}
fn atlas_real_file(meta:&std::fs::Metadata)->bool{
    if !meta.is_file()||meta.file_type().is_symlink()||meta.len()>ATLAS_SOURCE_BYTES as u64{return false;}
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes()&0x400!=0 {return false;}
    }
    true
}
fn atlas_real_folder(meta:&std::fs::Metadata)->bool{
    if !meta.is_dir()||meta.file_type().is_symlink(){return false;}
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes()&0x400!=0{return false;}
    }
    true
}
fn atlas_read_verified_path(path:&std::path::Path,byte_budget:usize)->Option<Vec<u8>>{
    use std::io::Read;
    // The parent asset directory and file have already passed the strict
    // project resolver. Recheck both before opening, and match the actual
    // opened file metadata before reading a byte.
    let parent=path.parent()?;
    if !atlas_real_folder(&std::fs::symlink_metadata(parent).ok()?){return None;}
    let expected=std::fs::symlink_metadata(path).ok()?;
    if !atlas_real_file(&expected)||expected.len()>byte_budget as u64{return None;}
    let file=std::fs::File::open(path).ok()?;
    let actual=file.metadata().ok()?;
    if !atlas_real_file(&actual)||actual.len()!=expected.len(){return None;}
    #[cfg(unix)]{
        use std::os::unix::fs::MetadataExt;
        if actual.dev()!=expected.dev()||actual.ino()!=expected.ino(){return None;}
    }
    if !atlas_real_folder(&std::fs::symlink_metadata(parent).ok()?)||!atlas_real_file(&std::fs::symlink_metadata(path).ok()?){return None;}
    let mut bytes=Vec::new();
    file.take(byte_budget.min(ATLAS_SOURCE_BYTES) as u64+1).read_to_end(&mut bytes).ok()?;
    if bytes.len()>byte_budget||bytes.len()>ATLAS_SOURCE_BYTES||bytes.len()!=actual.len() as usize{return None;}
    Some(bytes)
}
fn atlas_decode_cover(bytes:&[u8],source:(u32,u32),dest:(u32,u32))->Option<AtlasImage>{
    if bytes.len()>ATLAS_SOURCE_BYTES{return None;}
    let format=image::guess_format(bytes).ok()?;
    let cursor=||std::io::Cursor::new(bytes);
    let dimensions=image::io::Reader::with_format(cursor(),format).into_dimensions().ok()?;
    if dimensions!=source||!atlas_image_dimensions_ok(dimensions.0,dimensions.1){return None;}
    let mut reader=image::io::Reader::with_format(cursor(),format);
    let mut limits=image::io::Limits::default();
    limits.max_image_width=Some(ATLAS_SOURCE_SIDE);
    limits.max_image_height=Some(ATLAS_SOURCE_SIDE);
    limits.max_alloc=Some(128*1024*1024);
    reader.limits(limits);
    let rgba=reader.decode().ok()?.into_rgba8();
    if rgba.dimensions()!=source{return None;}
    atlas_crop_image(&rgba,dest)
}
fn atlas_cover_preview(thumb:&AtlasImage,w:f32,h:f32,verified_path:bool)->Option<AtlasImage>{
    let dest=atlas_destination_aspect(w,h)?;
    let source=thumb.1;
    if !atlas_image_dimensions_ok(source.0,source.1){return None;}
    // Fit is visually equivalent at a matching aspect; avoid decode entirely.
    let source_ratio=source.0 as f32/source.1 as f32;
    let dest_ratio=dest.0 as f32/dest.1 as f32;
    if (source_ratio/dest_ratio-1.).abs()<0.015{return None;}
    if matches!(&thumb.0,ImageHandle::Path(..))&&!verified_path{return None;}
    let key=(thumb.0.id(),dest.0,dest.1);
    ATLAS_PREVIEWS.with(|cache|{
        let mut cache=cache.borrow_mut();
        if let Some(result)=cache.entries.get(&key){return result.clone();}
        let work=u64::from(source.0)*u64::from(source.1);
        if cache.entries.len()>=ATLAS_CACHE_ENTRIES||cache.bytes+(dest.0 as usize*dest.1 as usize*4)>ATLAS_CACHE_BYTES||cache.decoded_pixels+work>ATLAS_DECODE_PIXELS {
            return None;
        }
        if cache.decoded_bytes>=ATLAS_DECODE_BYTES&&matches!(&thumb.0,ImageHandle::Path(..)|ImageHandle::Bytes(..)){return None;}
        // Also bound cumulative compressed inputs: a malformed image could
        // claim tiny dimensions yet contain a very large encoded file.
        let encoded=match &thumb.0{
            ImageHandle::Path(_,path)=>std::fs::symlink_metadata(path).ok().filter(atlas_real_file).map(|m|m.len() as usize).unwrap_or(0),
            ImageHandle::Bytes(_,bytes)=>bytes.len().min(ATLAS_SOURCE_BYTES+1),
            _=>0,
        };
        if cache.decoded_bytes+encoded>ATLAS_DECODE_BYTES{
            // A known too-large input will not fit this generation's
            // remaining allowance; cache the refusal, not its contents.
            cache.entries.insert(key,None);
            return None;
        }
        cache.decoded_pixels+=work;
        cache.decoded_bytes+=encoded;
        let result=match &thumb.0{
            ImageHandle::Rgba{width,height,pixels,..}=>{
                if (*width,*height)!=source||pixels.len()!=source.0 as usize*source.1 as usize*4{None}else{
                    image::ImageBuffer::<image::Rgba<u8>,_>::from_raw(*width,*height,pixels.as_ref()).and_then(|rgba|atlas_crop_image(&rgba,dest))
                }
            }
            ImageHandle::Bytes(_,bytes)=>atlas_decode_cover(bytes.as_ref(),source,dest),
            ImageHandle::Path(_,path)=>atlas_read_verified_path(path,encoded).and_then(|bytes|atlas_decode_cover(&bytes,source,dest)),
        };
        if let Some(image)=&result{cache.bytes+=image.1.0 as usize*image.1.1 as usize*4;}
        // Failures are cached too; malformed/unsupported files aren't retried
        // every frame. All entries are discarded when project image handles refresh.
        cache.entries.insert(key,result.clone());
        result
    })
}

fn atlas_snapshot_description(s:&WorldSnapshot)->&str{
    if s.short_description.trim().is_empty(){s.description.as_str()}else{s.short_description.as_str()}
}
fn atlas_center_text(p:&CardPaint,frame:&mut Frame,v:&str,x:f32,y:f32,w:f32,size:f32,color:Color,bold:bool){
    if w<=0. {return;}
    let px=p.font_px(size,8.);
    let label=clipped_label(v,w*p.zoom,px,bold);
    let at=(w-label_width(&label,px,bold)/p.zoom)*0.5;
    p.text(frame,&label,x+at.max(0.),y,w-at.max(0.),size,8.,color,bold);
}
fn atlas_dashes(p:&CardPaint,frame:&mut Frame,x:f32,y:f32,w:f32,h:f32,color:Color){
    // A real, bounded outline, not hundreds of zero-area stroked paths.
    if w<=1.||h<=1. {return;}
    let count=|span:f32| ((span/7.).ceil() as usize).clamp(1,64);
    let widths=count(w);let step=w/widths as f32;
    let heights=count(h);let vstep=h/heights as f32;
    let thickness=(1.2/p.zoom).max(0.9);
    for i in 0..widths{
        let at=x+i as f32*step;let len=step*0.57;
        p.rect(frame,at,y,len,thickness,color);
        p.rect(frame,at,y+h-thickness,len,thickness,color);
    }
    for i in 0..heights{
        let at=y+i as f32*vstep;let len=vstep*0.57;
        p.rect(frame,x,at,thickness,len,color);
        p.rect(frame,x+w-thickness,at,thickness,len,color);
    }
}
/// The board artist uses the very same rectangles as drag/drop and click dispatch.
fn draw_special_card(frame:&mut Frame,p:&CardPaint,card:&BoardCard,outline:Color,outline_w:f32,
    thumbnail:Option<&(ImageHandle,(u32,u32))>,hover:Option<Point>,
    images:&HashMap<String,(ImageHandle,(u32,u32))>,outgoing:&[&BoardConnection],cards:&HashMap<i64,&BoardCard>,dragged_world_kind:Option<&str>)->Option<Color>{
    let key=card.card_type.as_str();
    if !matches!(key,"dialogue"|"scene"|"condition"|"jump"|"hub"|"ending"|"note"|"page"|"character"|"location"|"instruction"|"item"|"organization"|"craft") || is_answer_card(card){return None;}
    let fields=BoardFields::read(&card.extra_json).unwrap_or_default();
    let values=card_field_values(&card.extra_json);
    let field=|name|values.get(name).and_then(Value::as_str).unwrap_or("");
    let (w,h)=(p.size.width,p.size.height);
    let z=p.zoom;
    let detailed=z>=0.58;
    let atlas=hex(0xFBFAF6);
    let surface=atlas;
    let row=hex(0xEFF2ED);let ink=hex(0x1D2B2F);let muted=hex(0x64747D);
    let accent=contrasting_accent(surface,3.);let accent_text=contrasting_accent(surface,4.5);let divider=hex(0x929B98);
    let base_outline=hex(0x98A19F);
    let chosen_outline=if outline==board_line(){base_outline}else{outline};
    let border=canvas::Stroke::default().with_color(chosen_outline).with_width(outline_w);
    let body=|frame:&mut Frame,x:f32,y:f32,width:f32,height:f32,r:f32|{
        let body=if r==0. {canvas::Path::rectangle(p.point(x,y),p.scale(width,height))}else{rounded_rect(p.point(x,y),p.scale(width,height),r*z)};
        frame.fill(&body,surface);frame.stroke(&body,border);
    };
    let rim=|frame:&mut Frame,x:f32,y:f32,width:f32,height:f32,r:f32| {
        if width>0.&&height>0. {frame.stroke(&rounded_rect(p.point(x,y),p.scale(width,height),r*z),canvas::Stroke::default().with_color(divider).with_width(z.max(0.9)));}
    };
    let text=|frame:&mut Frame,v:&str,x,y,width,bold|if detailed{p.text(frame,v,x,y,width,if bold{14.}else{12.},9.,if bold{ink}else{muted},bold);};
    let passage=|frame:&mut Frame,v:&str,x:f32,y:f32,width:f32,bottom:f32|{
        if !detailed||width<=0. {return;}
        let n=((bottom-y)/17.).floor().max(0.) as usize;
        let serif=matches!(key,"scene"|"note"|"page");
        if n>0 { for (i,s) in styled_pixel_lines(v,width*z,p.font_px(13.,9.),false,n.min(8),serif).iter().enumerate(){
            p.styled_text(frame,s,x,y+17.*i as f32,width,13.,9.,ink,false,serif);
        }}
    };
    let head=|frame:&mut Frame,x:f32,y:f32,width:f32|{
        if detailed{authored_heading(p,frame,card,x,y+2.,width,13.);}
    };
    let image=|frame:&mut Frame,thumb:&(ImageHandle,(u32,u32)),x:f32,y:f32,width:f32,height:f32|{
        if width<=0.||height<=0. {return;}
        let (iw,ih)=thumb.1;
        if iw==0||ih==0{return;}
        // Preserve the actual image's aspect ratio and original project handle.
        let s=(width/iw as f32).min(height/ih as f32);
        let (iw,ih)=(iw as f32*s,ih as f32*s);
        frame.draw_image(Rectangle::new(p.point(x+(width-iw)*0.5,y+(height-ih)*0.5),p.scale(iw,ih)),&thumb.0);
    };
    let short=if card.content.trim().is_empty(){field("description")}else{card.content.trim()};
    let linked_atlas=card.linked_object_type=="world"&&card.linked_object_id.is_some();
    let show_slots=|frame:&mut Frame|{
        for s in slot_layout(card,&fields){
            let mut x=s.rect.x-card.x as f32;let y=s.rect.y-card.y as f32;
            let (width,height)=(s.rect.width,s.rect.height);
            let snapshot=snap_for(&fields,&s);
            let hot=hover.is_some_and(|m|s.rect.contains(m)) && dragged_world_kind.is_none_or(|kind|s.target.accepts(&card.card_type,kind));
            let fallback=matches!(s.target,BoardFieldTarget::Portrait|BoardFieldTarget::LocationImage|BoardFieldTarget::ItemImage|BoardFieldTarget::OrganizationEmblem);
            let legacy=if fallback{thumbnail}else{None};
            let portrait=s.target==BoardFieldTarget::Portrait;
            let participant=matches!(s.target,BoardFieldTarget::DialogueLeft|BoardFieldTarget::DialogueRight|BoardFieldTarget::SceneParticipant);
            let source_priority=linked_atlas&&fallback&&field(craftistory_core::board_fields::LINKED_IMAGE_PREVIEW_KEY)=="world";
            let snapshot_image=if source_priority{None}else{snapshot.and_then(|v|images.get(&v.image_path))};
            let img=snapshot_image.or(legacy);
            let show_portrait_add=portrait&&!img.is_some_and(|im|im.1.0>0&&im.1.1>0);
            let reserved=if show_portrait_add{20.}else{0.};
            let label=if (linked_atlas&&fallback)||(matches!(s.target,BoardFieldTarget::ItemImage|BoardFieldTarget::OrganizationEmblem)&&authored_name(card).is_empty()){None}
                else{snapshot.map(|v|v.name.as_str()).filter(|name|!name.trim().is_empty())};
            let empty_slot=img.is_none()&&label.is_none();
            let slot_fill=if hot{hex(0xDCECE4)}else if empty_slot{hex(0xF3F5EF)}else{hex(0xE7ECE8)};
            let radius=if key=="location"{5.}else{4.};
            p.round(frame,x,y,width,height,radius,slot_fill);
            if empty_slot{
                if detailed {atlas_dashes(p,frame,x,y,width,height-reserved,accent);}
                if detailed{
                    let cx=x+width/2.;let cy=y+(height-reserved)/2.;
                    let r=(height.min(width)*0.17).clamp(3.,7.);
                    if s.target==BoardFieldTarget::ItemImage {
                        let d=width.min(height);let at=|xx:f32,yy:f32|(x+d*xx,y+d*yy);
                        let a=at(0.43,0.19);let b=at(0.68,0.31);let c=at(0.68,0.60);
                        let d0=at(0.43,0.72);let e=at(0.18,0.60);let f=at(0.18,0.31);let g=at(0.43,0.44);
                        p.stripe(frame,&[a,b,c,d0,e,f,a],accent);p.stripe(frame,&[f,g,b],accent);p.stripe(frame,&[g,d0],accent);
                        let (px,py)=(x+width-13.,y+height-13.);
                        p.stripe(frame,&[(px-5.,py),(px+5.,py)],accent);p.stripe(frame,&[(px,py-5.),(px,py+5.)],accent);
                    }else{
                        p.stripe(frame,&[(cx-r,cy),(cx+r,cy)],accent);
                        p.stripe(frame,&[(cx,cy-r),(cx,cy+r)],accent);
                    }
                    let caption=match s.target{
                        BoardFieldTarget::SceneImage=>t(UiKey::BoardLocation),
                        BoardFieldTarget::SceneParticipant|BoardFieldTarget::DialogueLeft|BoardFieldTarget::DialogueRight=>t(UiKey::BoardParticipant),
                        BoardFieldTarget::ConditionContext=>t(UiKey::BoardItem),
                        BoardFieldTarget::TransitionFrom=>t(UiKey::BoardFrom),
                        BoardFieldTarget::TransitionTo=>t(UiKey::BoardTo),
                        BoardFieldTarget::HubContext=>t(UiKey::BoardContext),
                        BoardFieldTarget::Portrait=>t(UiKey::BoardPortrait),
                        BoardFieldTarget::LocationImage|BoardFieldTarget::ItemImage=>t(UiKey::BoardImage),
                        BoardFieldTarget::OrganizationEmblem=>t(UiKey::BoardEmblem),
                        _=>"",
                    };
                    if s.target!=BoardFieldTarget::ItemImage&&width>=36.&&height-reserved>=50.&&cy+r+4.+10.<=y+height-reserved-2.&&label_width(caption,p.font_px(9.,8.),false)<=(width-4.)*z{
                        atlas_center_text(p,frame,caption,x+2.,cy+r+4.,width-4.,9.,hex(0x64757A),false);
                    }
                }
            }else{
                let distinct_label=label.is_some_and(|name|name.trim()!=card.title.trim());
                // In an assigned portrait/location with no picture, the
                // wrapped text passage below already identifies the snapshot.
                // Keep that full label, not a second identical bottom caption.
                // With a picture the distinct reference still has its own
                // caption; participant and other context slots are unchanged.
                // Suppress it only when the text fallback can paint at
                // least one row (the passage uses 5px inset and 17px rows).
                let text_only_atlas=fallback&&img.is_none()&&detailed&&width>10.&&height-reserved>=22.;
                let reserve=if !text_only_atlas&&label.is_some() && height-reserved>=34. && detailed&&((!portrait&&key!="location")||distinct_label) {if participant{12.}else{17.}}else{0.};
                if let Some(img)=img{
                    let iw=width-2.;let ih=height-2.-reserve-reserved;
                    let cover=detailed&&matches!(s.target,BoardFieldTarget::SceneImage|BoardFieldTarget::TransitionFrom|BoardFieldTarget::TransitionTo|BoardFieldTarget::HubContext|BoardFieldTarget::LocationImage);
                    if let Some(thumb)=cover.then(||atlas_cover_preview(img,iw,ih,snapshot_image.is_some())).flatten(){
                        // Source is cropped in a bounded preview only, so the
                        // normal image renderer needs no nested clip or stretching.
                        image(frame,&thumb,x+1.,y+1.,iw,ih);
                    }else{image(frame,img,x+1.,y+1.,iw,ih);}
                } else if let Some(label)=label{
                    if participant {
                        let initials=label.split_whitespace().take(2).filter_map(|s|s.chars().next()).collect::<String>().to_uppercase();
                        atlas_center_text(p,frame,&initials,x,y+(height-reserve-17.).max(0.)/2.,width,16.,accent_text,true);
                    } else {
                        passage(frame,label,x+5.,y+5.,width-10.,y+height-reserve-reserved);
                        if matches!(s.target,BoardFieldTarget::ConditionContext|BoardFieldTarget::HubContext)&&height>65.{
                            let desc=snapshot.map(|v|if v.short_description.is_empty(){v.description.as_str()}else{v.short_description.as_str()}).unwrap_or("");
                            passage(frame,desc,x+5.,y+26.,width-10.,y+height-reserve-reserved);
                        }
                    }
                }
                if let Some(label)=label.filter(|_|reserve>0.){
                    p.rect(frame,x+1.,y+height-reserve-reserved,width-2.,reserve-1.,hex(0xE7ECE8));
                    if participant{
                        p.text(frame,label,x+2.,y+height-reserve-reserved+1.,width-4.,9.5,8.,ink,true);
                    }else{
                        atlas_center_text(p,frame,label,x+3.,y+height-reserve-reserved+3.,width-6.,10.,ink,true);
                    }
                }
            }
            if show_portrait_add {
                p.round(frame,x+1.,y+height-18.,width-2.,17.,3.,surface);
                frame.stroke(&rounded_rect(p.point(x+1.,y+height-18.),p.scale(width-2.,17.),3.*z),canvas::Stroke::default().with_color(accent).with_width(z.max(0.8)));
                if detailed {atlas_center_text(p,frame,t(UiKey::BoardAddImage),x+2.,y+height-16.,width-4.,10.,accent_text,false);}
            }
            // Filled slots need a persistent neutral contour. Empty slots
            // retain the plus/dashed affordance at detailed zoom.
            if !empty_slot||!detailed {rim(frame,x,y,width,height,radius);}
            if hot && dragged_world_kind.is_some(){
                let rim=rounded_rect(p.point(x,y),p.scale(width,height),radius*z);
                frame.stroke(&rim,canvas::Stroke::default().with_color(board_accent()).with_width(2.0));
            }
            if hot && detailed && snapshot.is_some() && width>30.{
                x+=width-11.;p.stripe(frame,&[(x-3.,y+8.),(x+3.,y+8.)],muted);p.stripe(frame,&[(x,y+5.),(x,y+11.)],muted);
            }
        }
    };
    if key=="hub"{
        let d=hub_diamond(card);let dx=d.x-card.x as f32;let size=d.width;
        let diamond=canvas::Path::new(|b|{b.move_to(p.point(dx+size/2.,0.));b.line_to(p.point(dx+size,size/2.));b.line_to(p.point(dx+size/2.,size));b.line_to(p.point(dx,size/2.));b.close();});
        frame.fill(&diamond,surface);frame.stroke(&diamond,border);
        let panel_y=size+HUB_PANEL_GAP;
        body(frame,0.,panel_y,w,h-panel_y,6.);
        // Hand-drawn cross/loops approximate the B1 command-like hub mark;
        // it is an ornament inside the same actual diamond, not another port.
        let cy=size*0.5;let cx=w*0.5;let radius=(size*0.10).clamp(3.,7.);
        p.stripe(frame,&[(cx-radius,cy-radius),(cx-radius,cy+radius),(cx+radius,cy+radius),(cx+radius,cy-radius),(cx-radius,cy-radius)],accent);
        for (x,y) in [(cx-radius,cy-radius),(cx+radius,cy-radius),(cx-radius,cy+radius),(cx+radius,cy+radius)] {p.circle(frame,x,y,2.2,accent);}
        if detailed {authored_heading(p,frame,card,9.,panel_y+6.,w-18.,13.);}
        show_slots(frame);
        return Some(surface);
    }
    let top=if key=="ending"{TERMINAL_FLAG_GAP}else{0.};
    body(frame,0.,top,w,h-top,match key{"ending"=>0.,"note"=>4.,_=>8.});
    match key{
        "dialogue"=>{
            let y=STORY_COMPACT_HEAD+atlas_dialogue_h(w,h)+8.;
            let hidden=fields.dialogue_left.len().saturating_sub(3)+fields.dialogue_right.len().saturating_sub(3);
            head(frame,12.,6.,if hidden>0{w-95.}else{w-24.});
            if hidden>0&&detailed{p.text(frame,&f(UiKey::BoardHiddenMore,&[("hidden",&hidden.to_string())]),w-76.,7.,66.,10.,8.,muted,true);}
            show_slots(frame);
            if detailed && !fields.dialogue_left.is_empty()&&!fields.dialogue_right.is_empty() {
                let left=slot_layout(card,&fields).iter().filter(|s|s.target==BoardFieldTarget::DialogueLeft).map(|s|s.rect.x-card.x as f32+s.rect.width).fold(0.,f32::max);
                let right=slot_layout(card,&fields).iter().filter(|s|s.target==BoardFieldTarget::DialogueRight).map(|s|s.rect.x-card.x as f32).fold(w,f32::min);
                if right-left>24. {atlas_center_text(p,frame,"···",left+3.,STORY_COMPACT_HEAD+atlas_dialogue_h(w,h)*0.46,right-left-6.,14.,hex(0x9DAEAD),true);}
            }
            if y<h-9. {
                // Keep the genuine conversation region legible as a region
                // at overview zoom even though its authored text is hidden.
                p.rect(frame,12.,y-4.,w-24.,0.9/z,divider);
            }
            if fields.dialogue_lines.is_empty(){
                let v=if field("dialogue_text").is_empty(){short}else{field("dialogue_text")};
                if v.trim().is_empty(){text(frame,t(UiKey::BoardDialogueLines2),12.,y+3.,w-24.,false);}else{passage(frame,v,12.,y+3.,w-24.,h-6.);}
            }else if detailed{
                let mut row_y=y;
                for line in &fields.dialogue_lines{
                    if row_y+17.>h-6.{break;}
                    let speaker=fields.dialogue_left.iter().chain(&fields.dialogue_right).find(|p|p.id==line.speaker_id).map(|p|p.object.name.as_str()).unwrap_or(t(UiKey::BoardProtagonist));
                    p.text(frame,speaker,12.,row_y,w*0.25-9.,11.,8.,accent_text,true);
                    p.styled_text(frame,&line.text,w*0.28,row_y,w*0.72-12.,13.,9.,ink,false,true);
                    p.rect(frame,12.,row_y+17.,w-24.,0.9/z,divider);
                    row_y+=21.;
                }
            }
        }
        "scene"=>{
            let hidden=fields.scene_participants.len().saturating_sub(8);
            head(frame,12.,6.,if fields.scene_participants.len()>=8{w-95.}else{w-24.});
            if hidden>0&&detailed{p.text(frame,&f(UiKey::BoardHiddenMore,&[("hidden",&hidden.to_string())]),w-91.,7.,61.,10.,8.,muted,true);}
            show_slots(frame);
            let scene=if field("scene_summary").is_empty(){short}else{field("scene_summary")};
            let zone=action_rect(card);let y=zone.y-card.y as f32;
            // The real summary/drop region now remains visually separated
            // even when zoom suppresses authored text (no fake lines/content).
            p.rect(frame,8.,y-3.,w-16.,1./z,divider);
            if detailed {
                if hover.is_some_and(|at|zone.contains(at)){p.round(frame,8.,y,zone.width,zone.height,4.,hex(0xE6EEE8));}
                if scene.trim().is_empty(){text(frame,t(UiKey::BoardDescribeWhatHappens),12.,y+5.,w-24.,false);}
                else{passage(frame,scene,12.,y+5.,w-24.,h-7.);}
            }
        }
        "condition"=>{
            let prompt=field("condition_expression");
            let named=compact_title_present(card,UiKey::BoardCondition);
            if detailed {
                if named{authored_heading(p,frame,card,12.,4.,w-24.,13.);}
                if !prompt.is_empty()&&prompt!=card.title.trim(){
                    p.text(frame,prompt,12.,if named{21.}else{8.},w-24.,10.,7.,muted,false);
                }
            }
            show_slots(frame);
            let no=hex(0x8F4C42);let yes=hex(0x2E6350);
            p.round(frame,8.,h-30.,w/2.-12.,22.,4.,hex(0xDCEAE1));p.round(frame,w/2.+4.,h-30.,w/2.-12.,22.,4.,hex(0xF1DFD9));
            rim(frame,8.,h-30.,w/2.-12.,22.,4.);rim(frame,w/2.+4.,h-30.,w/2.-12.,22.,4.);
            // These are output labels, not pretend inline buttons. Lead the
            // eye to the existing, actionable left/right graph ports.
            p.stripe(frame,&[(0.,h-18.),(8.,h-18.)],yes);
            p.stripe(frame,&[(w-8.,h-18.),(w,h-18.)],no);
            if detailed{
                // Center the icon and full localized caption as a single
                // group inside the existing output ribbon. The ribbon and
                // graph anchors do not move; only the internal text budget
                // follows the actual button width rather than a fixed 24/30.
                let button_w=w/2.-12.;
                for (left,label,tone,accept) in [
                    (8.,t(UiKey::BoardYes2),yes,true),
                    (w/2.+4.,t(UiKey::BoardNo2),no,false),
                ] {
                    let available=(button_w-26.).max(1.);
                    let measured=(label_width(label,p.font_px(12.,8.),true)/z).min(available);
                    let start=left+(button_w-(14.+measured))*0.5;
                    let cy=h-19.;
                    if accept{
                        p.stripe(frame,&[(start,cy),(start+3.,cy+3.),(start+8.,cy-4.)],tone);
                    }else{
                        p.stripe(frame,&[(start,cy-3.),(start+6.,cy+3.)],tone);
                        p.stripe(frame,&[(start,cy+3.),(start+6.,cy-3.)],tone);
                    }
                    // Use the entire remaining interior including spare
                    // right padding, with the same renderer/font measure.
                    let text_x=start+14.;
                    let text_w=(left+button_w-6.-text_x).max(1.);
                    p.text(frame,label,text_x,h-27.,text_w,12.,8.,tone,true);
                }
            }
        }
        "jump"=>{
            if transition_head(card)>14.{head(frame,12.,6.,w-24.);}
            show_slots(frame);
            let side=transition_slot_w(w)+8.;
            let y=transition_head(card)+transition_slot_h(card)*0.5;
            p.stripe(frame,&[(side+7.,y),(w-side-7.,y)],accent);
            p.stripe(frame,&[(w-side-16.,y-6.),(w-side-7.,y),(w-side-16.,y+6.)],accent);
            
            let jump=if field("jump_note").is_empty(){short}else{field("jump_note")};
            p.rect(frame,8.,h-36.,w-16.,0.9/z,divider);
            let add=card_answers(card,&values,outgoing,cards).len()<MAX_AUTHORED_ANSWERS;
            passage(frame,jump,12.,h-28.,w-if add{112.}else{24.},h-5.);
            if detailed && add{
                let b=jump_action_rect(card);let x=b.x-card.x as f32;let y=b.y-card.y as f32;
                p.round(frame,x,y,b.width,b.height,4.,if hover.is_some_and(|m|b.contains(m)){p.hover}else{row});
                atlas_center_text(p,frame,t(UiKey::BoardAddChoice),x+2.,y+5.,b.width-4.,11.,accent_text,true);
            }
        }
        "ending"=>{
            // A3, not Atlas: square paper, a blue right rail extending into a
            // rectangular left-facing flag, heading rule and square button.
            let flag_color=pal_accent();
            p.rect(frame,w-3.,top,3.,h-top,flag_color);
            p.rect(frame,w-2.,1.,2.,top-1.,contrasting_accent(board_background(),3.));
            p.rect(frame,w-22.,1.,20.,13.,flag_color);
            let flag_path=canvas::Path::rectangle(p.point(w-22.,1.),p.scale(20.,13.));
            frame.stroke(&flag_path,canvas::Stroke::default().with_color(contrasting_accent(board_background(),3.)).with_width(z.max(0.8)));
            if detailed{
                // The only flag is the actual A3 external flag. A real title
                // control replaces the duplicate internal badge and rule.
                let title_zone=final_title_rect(card);
                let name=authored_name(card);
                if hover.is_some_and(|at|title_zone.contains(at)){p.round(frame,10.,top+7.,title_zone.width,title_zone.height,3.,p.hover);}
                p.text(frame,if name.is_empty(){t(UiKey::BoardTitlePlaceholder)}else{name},14.,top+11.,title_zone.width-8.,13.,8.,if name.is_empty(){muted}else{ink},!name.is_empty());
                let result=if field("ending_result").is_empty(){short}else{field("ending_result")};
                let y=top+34.;
                if result.trim().is_empty(){text(frame,t(UiKey::BoardEndingDescription),10.,y,w-20.,false);}
                else{passage(frame,result,10.,y,w-20.,h-37.);}
                let b=action_rect(card);let x=b.x-card.x as f32;let y=b.y-card.y as f32;
                p.rect(frame,x,y,b.width,b.height,if hover.is_some_and(|m|b.contains(m)){hex(0xE6EDF2)}else{hex(0xFFFFFF)});
                frame.stroke(&canvas::Path::rectangle(p.point(x,y),p.scale(b.width,b.height)),canvas::Stroke::default().with_color(accent).with_width(z.max(0.8)));
                p.rect(frame,x,y,4.,b.height,accent);
                p.text(frame,t(UiKey::BoardPreviewEnding),x+11.,y+5.,b.width-18.,12.,9.,accent_text,true);
            }
        }
        "note"=>{
            let bookmark=canvas::Path::new(|b|{b.move_to(p.point(10.,8.));b.line_to(p.point(33.,8.));b.line_to(p.point(33.,46.));b.line_to(p.point(21.5,36.));b.line_to(p.point(10.,46.));b.close();});
            frame.fill(&bookmark,pal_accent());
            if detailed&&hover.is_some_and(|m|note_bookmark_rect(card).contains(m)){frame.stroke(&bookmark,canvas::Stroke::default().with_color(accent).with_width(z.max(0.8)));}
            if detailed{
                let name=authored_name(card);let zone=note_title_rect(card);
                if hover.is_some_and(|at|zone.contains(at)){p.round(frame,41.,8.,zone.width,zone.height,4.,p.hover);}
                p.text(frame,if name.is_empty(){t(UiKey::BoardTitlePlaceholder)}else{name},45.,14.,zone.width-8.,13.,8.,if name.is_empty(){muted}else{ink},!name.is_empty());
            }
            passage(frame,if short.trim().is_empty(){t(UiKey::BoardWriteANote)}else{short},12.,51.,w-24.,h-6.);
        }
        "page"=>{
            let width=(w*0.16).clamp(33.,65.);
            let spine=canvas::Path::new(|b|{b.move_to(p.point(8.,1.));b.line_to(p.point(width+8.,1.));b.line_to(p.point(width+8.,h-1.));b.line_to(p.point(8.,h-1.));b.quadratic_curve_to(p.point(1.,h-1.),p.point(1.,h-8.));b.line_to(p.point(1.,8.));b.quadratic_curve_to(p.point(1.,1.),p.point(8.,1.));b.close();});
            frame.fill(&spine,pal_accent());
            // A symmetric folded-corner document, fully within the left strip.
            let icon_w=(width*0.62).clamp(17.,31.);
            let l=(width+9.-icon_w)*0.5;let right=l+icon_w;let fold=(icon_w*0.30).min(8.);
            let top=12.;let bottom=top+icon_w*1.35;
            let ivory=if contrast_ratio(Color::BLACK,pal_accent())>=contrast_ratio(Color::WHITE,pal_accent()){Color::BLACK}else{Color::WHITE};
            p.stripe(frame,&[(l,top),(right-fold,top),(right,top+fold),(right,bottom),(l,bottom),(l,top)],ivory);
            p.stripe(frame,&[(right-fold,top),(right-fold,top+fold),(right,top+fold)],ivory);
            for y in [top+icon_w*0.55,top+icon_w*0.78,top+icon_w]{p.stripe(frame,&[(l+4.,y),(right-4.,y)],ivory);}
            head(frame,width+19.,10.,w-width-30.);
            let page=fields.page_text.as_deref().unwrap_or(short);
            passage(frame,if page.trim().is_empty(){t(UiKey::BoardPageText)}else{page},width+19.,31.,w-width-30.,h-8.);
        }
        "character"=>{
            show_slots(frame);let x=portrait_width(w)+20.;
            head(frame,x,12.,w-x-10.);
            let appearance=field("appearance");
            if !appearance.is_empty(){text(frame,appearance,x,31.,w-x-10.,false);}
            let snapshot_desc=if linked_atlas{""}else{fields.portrait.as_ref().map(atlas_snapshot_description).unwrap_or("")};
            let next=if short.is_empty(){if !field("personality").is_empty(){field("personality")}else if !field("relationships").is_empty(){field("relationships")}else{snapshot_desc}}else{short};
            passage(frame,if next.trim().is_empty(){t(UiKey::BoardCharacterDescription)}else{next},x,if appearance.is_empty(){31.}else{48.},w-x-10.,h-8.);
        }
        "location"=>{
            show_slots(frame);let y=atlas_visual_h(h)+10.;
            head(frame,12.,y,w-24.);
            let meta=[field("location_type"),field("geography")].into_iter().filter(|v|!v.is_empty()).collect::<Vec<_>>().join(" · ");
            if !meta.is_empty(){text(frame,&meta,12.,y+24.,w-24.,false);}
            let snapshot_desc=if linked_atlas{""}else{fields.location_image.as_ref().map(atlas_snapshot_description).unwrap_or("")};
            let v=if short.is_empty(){if field("atmosphere").is_empty(){snapshot_desc}else{field("atmosphere")}}else{short};
            passage(frame,if v.trim().is_empty(){t(UiKey::BoardLocationDescription)}else{v},12.,y+if meta.is_empty(){24.}else{41.},w-24.,h-5.);
        }
        "instruction"=>{
            let y=instruction_head(card);
            if y>10.{head(frame,12.,6.,w-24.);}
            let expression=if field("instruction_expression").is_empty(){short}else{field("instruction_expression")};
            let note=field("instruction_note");
            let has_note=!note.trim().is_empty()&&note!=expression;
            let max_rows=if detailed{pixel_lines(expression,(w-32.)*z,p.font_px(13.,9.),false,2).len().max(1)}else{1};
            // No empty note section when none exists: the actual expression
            // region uses the available area. If the note is authored, preserve
            // the prior expression height and give the note the reclaimed header.
            let row_h=if has_note{(max_rows as f32*17.+18.).min(h-y-12.)}else{h-y-10.};
            p.round(frame,8.,y,w-16.,row_h,5.,hex(0xE5EEE4));rim(frame,8.,y,w-16.,row_h,5.);
            if expression.trim().is_empty(){
                if detailed && !has_note{atlas_center_text(p,frame,t(UiKey::BoardWhatHappens),16.,y+(row_h-12.)/2.,w-32.,12.,muted,false);}
                else{text(frame,t(UiKey::BoardWhatHappens),16.,y+9.,w-32.,false);}
            }else{passage(frame,expression,16.,y+9.,w-32.,y+row_h-3.);}
            if has_note{passage(frame,note,12.,y+row_h+8.,w-24.,h-8.);}
        }
        "item"=>{
            let d=(h-24.).min(w*0.37);
            show_slots(frame);
            let x=d+24.;
            let mut y=31.;
            if detailed {
                let name=authored_name(card);
                let fallback=fields.item_image.as_ref().map(|s|s.name.trim()).filter(|v|!v.is_empty()).unwrap_or(t(UiKey::BoardTitlePlaceholder));
                p.text(frame,if name.is_empty(){fallback}else{name},x,10.,w-x-12.,13.,8.,ink,true);
            }
            let rarity=field("rarity").trim();
            if !rarity.is_empty()&&detailed&&y+15.<h-8. {
                let width=((label_width(rarity, p.font_px(10.,8.),true)/z)+14.).min(w-x-12.).max(0.);
                p.round(frame,x,y,width,15.,7.,hex(0xF1E4C9));p.text(frame,rarity,x+6.,y+1.,width-12.,10.,8.,hex(0x735D35),true);
                y+=20.;
            }
            let item_type=field("item_type");
            if !item_type.is_empty()&&y+14.<h-8.{text(frame,item_type,x,y,w-x-12.,false);y+=17.;}
            let desc=if !field("properties").is_empty(){field("properties")}else if !short.is_empty(){short}
                else{fields.item_image.as_ref().map(atlas_snapshot_description).unwrap_or("")};
            passage(frame,desc,x,y,w-x-12.,h-8.);
        }
        "organization"=>{
            let d=organization_emblem_rect(card).width;
            show_slots(frame);
            let x=d+20.;
            if detailed{
                let name=authored_name(card);
                let fallback=fields.organization_emblem.as_ref().map(|s|s.name.trim()).filter(|v|!v.is_empty()).unwrap_or(t(UiKey::BoardTitlePlaceholder));
                p.text(frame,if name.is_empty(){fallback}else{name},x,10.,w-x-10.,13.,8.,ink,true);
            }
            let meta=[field("organization_type"),field("territory")].into_iter().filter(|v|!v.is_empty()).collect::<Vec<_>>().join(" · ");
            if !meta.is_empty(){passage(frame,&meta,x,31.,w-x-10.,10.+d);}
            let y=10.+d+8.;
            p.rect(frame,10.,y,w-20.,0.9/z,divider);
            let v=if !short.is_empty(){short}else if !field("goals").is_empty(){field("goals")}
                else{fields.organization_emblem.as_ref().map(atlas_snapshot_description).unwrap_or("")};
            passage(frame,if v.trim().is_empty(){t(UiKey::BoardOrganizationDescriptionPlaceholder)}else{v},10.,y+6.,w-20.,h-7.);
        }
        "craft"=>{
            head(frame,12.,6.,w-24.);
            let split=w*0.56;let y=atlas_head_h(h)+7.;
            let left_w=split-23.;let x=split+15.;let rw=w-x-10.;let rh=h-y-10.;
            p.round(frame,10.,y,left_w,rh,5.,p.quiet);
            p.round(frame,x,y,rw,rh,5.,row);
            rim(frame,10.,y,left_w,rh,5.);rim(frame,x,y,rw,rh,5.);
            let mid=y+rh*0.5;
            p.stripe(frame,&[(split-9.,mid),(split+10.,mid)],accent);
            p.stripe(frame,&[(split+4.,mid-5.),(split+10.,mid),(split+4.,mid+5.)],accent);
            if detailed{
                atlas_center_text(p,frame,t(UiKey::BoardResources),12.,y+5.,left_w-4.,10.,muted,true);
                p.rect(frame,11.,y+20.,left_w-2.,0.9/z,divider);
            }
            let parsed=values.get("ingredients").and_then(|v|craftistory_core::recipe::parse(v).ok());
            let mut yy=y+25.;
            if let Some(ingredients)=parsed.filter(|ingredients|detailed&&!ingredients.is_empty()){
                let capacity=((h-14.-yy)/19.).floor().max(0.) as usize;
                let visible=if ingredients.len()>capacity&&capacity>1{capacity-1}else{capacity};
                let remaining=ingredients.len().saturating_sub(visible);
                for i in ingredients.into_iter().take(visible){
                    let name=match i.resource{craftistory_core::recipe::Resource::Named(name)=>name,craftistory_core::recipe::Resource::Linked(id)=>f(UiKey::BoardResourceId,&[("id",&id.to_string())])};
                    p.text(frame,&format!("{}×",i.quantity),14.,yy,31.,11.,8.,accent_text,true);
                    p.text(frame,&name,48.,yy,left_w-43.,12.,9.,ink,false);
                    p.rect(frame,12.,yy+16.,left_w-4.,0.8/z,divider);
                    yy+=19.;
                }
                if remaining>0&&yy+12.<=h-12.{p.text(frame,&f(UiKey::BoardMoreRemaining,&[("remaining",&remaining.to_string())]),14.,yy,left_w-8.,10.,8.,muted,false);}
            }else{
                let raw=field("ingredients");let v=if raw.is_empty(){short}else{raw};
                passage(frame,if v.trim().is_empty(){t(UiKey::BoardNoResources)}else{v},15.,yy,left_w-10.,h-12.);
            }
            let result=if field("result_name").is_empty(){field("result")}else{field("result_name")};
            if let Some(im)=thumbnail {image(frame,im,x+2.,y+2.,rw-4.,rh-24.);}
            else if detailed{
                let cx=x+rw/2.;let cy=y+(rh-21.)*0.5;let r=8.;
                p.stripe(frame,&[(cx,cy-r),(cx+r,cy-r*0.4),(cx+r,cy+r*0.5),(cx,cy+r),(cx-r,cy+r*0.5),(cx-r,cy-r*0.4),(cx,cy-r)],accent);
                p.stripe(frame,&[(cx-r,cy-r*0.4),(cx,cy+1.),(cx+r,cy-r*0.4)],accent);p.stripe(frame,&[(cx,cy+1.),(cx,cy+r)],accent);
            }
            if detailed{
                p.rect(frame,x+1.,y+rh-21.,rw-2.,0.9/z,divider);
                atlas_center_text(p,frame,if result.trim().is_empty(){t(UiKey::BoardResult)}else{result},x+3.,y+rh-17.,rw-6.,11.,ink,true);
            }
        }
        _=>{}
    }
    Some(surface)
}

#[cfg(test)]
pub(super) fn draw_card(frame:&mut Frame,card:&BoardCard,z:f32,outline:Color,outline_w:f32,
 outgoing:&[&BoardConnection],cards:&HashMap<i64,&BoardCard>,
 thumbnail:Option<&(ImageHandle,(u32,u32))>,hover:Option<Point>,active_answer:Option<&str>)->Color{
 draw_card_with_images(frame,card,z,outline,outline_w,outgoing,cards,thumbnail,hover,active_answer,&HashMap::new(),None,None)
}
pub(super) fn terminal_port(frame: &mut Frame, point: Point, radius: f32, stroke: Color, fill: Color) {
    let bounds=Size::new(radius*2.,radius*2.);
    let port=rounded_rect(Point::new(point.x-radius,point.y-radius),bounds,1.5);
    frame.fill(&port,fill);
    frame.stroke(&port,canvas::Stroke::default().with_color(stroke).with_width(1.3));
}

#[cfg(test)]
mod tests {
    use super::*;
    fn card(id:i64,kind:&str,title:&str)->BoardCard {
        BoardCard {
            id,board_id:1,card_type:kind.into(),title:title.into(),content:String::new(),
            x:0.,y:0.,width:248.,height:150.,color:String::new(),
            linked_object_type:String::new(),linked_object_id:None,extra_json:"{}".into(),
        }
    }

    fn edge(id:i64,to:i64,label:&str)->BoardConnection {
        BoardConnection {id,board_id:1,source_card_id:1,target_card_id:to,connection_type:"choice".into(),
            label:label.into(),source_anchor:"right".into(),target_anchor:"left".into()}
    }

    #[test]
    fn choice_previews_include_unbound_options_and_labelled_edges_but_not_atlas_connections() {
        let c=card(1,"choice","Что делать?");
        let a=card(2,"ending","Дома");
        let b=card(3,"scene","Позвать помощь");
        let n=card(4,"note","Авторская заметка");
        let cards=[&c,&a,&b,&n].into_iter().map(|card|(card.id,card)).collect();
        let es=[edge(1,2,"Домой"),edge(2,3,""),edge(3,4,"В архив")];
        let fields=card_field_values(r#"{"choice_options":["В архив","ДОМой"],"custom":14}"#);
        let rows=card_answers(&c,&fields,&es.iter().collect::<Vec<_>>(),&cards);
        assert_eq!(rows,[
            Answer{title:"В архив".into(),edge_id:None,derived:false},
            Answer{title:"ДОМой".into(),edge_id:Some(1),derived:false},
            Answer{title:"Позвать помощь".into(),edge_id:Some(2),derived:true},
        ]);
    }

    #[test]
    fn new_choice_row_hit_and_saved_wire_share_one_model_origin_legacy_stays_put() {
        let mut c=card(1,"choice","Что делать?");
        c.x=80.;c.y=60.;c.height=190.;
        c.extra_json=json!({"choice_options":["Старый ответ","Точный ответ","Запасной"]}).to_string();
        let a=card(2,"ending","Дом");
        let cards=[&c,&a].into_iter().map(|card|(card.id,card)).collect();
        let old=edge(1,2,"Старый ответ");
        let mut fresh=edge(2,2,"Точный ответ");
        fresh.source_anchor=CHOICE_ROW_ANCHOR.into();
        let r=[&old,&fresh];
        let header=choice_header(&c,&card_field_values(&c.extra_json));
        let exact=row_socket(&c,header,1);
        assert_eq!(choice_wire_origin(&c,&r,&cards,None,Some(fresh.id)),Some(exact));
        for z in [1.0,0.71,0.46] {
            assert_eq!(control_at(&c,exact,z,&r,&cards),Some(CardControl::Follow(fresh.id)));
            let free=row_socket(&c,header,2);
            assert_eq!(control_at(&c,free,z,&r,&cards),Some(CardControl::ChoiceCable("Запасной".into())));
        }
        assert_eq!(board_edge_origin(&c,&old,0.71,&r,&cards),graph_anchor_point(&c,"right"));
        assert_eq!(board_edge_origin(&c,&fresh,0.3,&r,&cards),graph_anchor_point(&c,"right"));
        assert_eq!(normalize_graph_anchor(CHOICE_ROW_ANCHOR),"right");
    }

    #[test]
    fn hidden_or_removed_row_does_not_remove_the_saved_wire() {
        let mut c=card(1,"choice","Вход");
        c.extra_json=json!({"choice_options":["А","Б","В","Г"]}).to_string();
        let a=card(2,"ending","Дом");
        let cards=[&c,&a].into_iter().map(|card|(card.id,card)).collect();
        let mut e=edge(2,2,"Убрали из списка, но связь оставили");
        e.source_anchor=CHOICE_ROW_ANCHOR.into();
        assert_eq!(choice_wire_origin(&c,&[&e],&cards,None,Some(e.id)),None);
        assert_eq!(board_edge_origin(&c,&e,1.,&[&e],&cards),graph_anchor_point(&c,"right"));
    }

    #[test]
    fn overlap_flushes_a_paint_batch_without_layering_disjoint_cards() {
        let rect = |x, y| Rectangle::new(Point::new(x, y), Size::new(120., 60.));
        let mut batch = CardPaintBatch::default();
        assert!(!batch.start_card(rect(0., 0.)));
        assert!(!batch.start_card(rect(300., 0.)));
        assert!(batch.start_card(rect(95., 36.)));
        // The old batch is behind the new one; meeting an old card alone
        // does not prevent batching with the current one.
        assert!(!batch.start_card(rect(300., 2.)));
        assert!(batch.start_card(rect(304., 30.)));
    }

    #[test]
    fn titles_fit_measured_screen_width_and_wrap_only_when_needed() {
        let short="Сирена над рекой";
        let normal_width=202.*0.71;
        assert_eq!(pixel_lines(short,normal_width,20.*0.71,true,2),[short]);
        let long="Кого предупредить, если переправа уже закрыта?";
        let full=pixel_lines(long,215.,18.,true,2);
        assert_eq!(full.len(),2);
        assert!(full.iter().all(|s|label_width(s,18.,true)<=215.));
        let compact=pixel_lines(long,220.*0.46,11.,true,1);
        assert_eq!(compact.len(),1);
        assert!(label_width(&compact[0],11.,true)<=220.*0.46);
        assert!(compact[0].ends_with('…'));
    }

    #[test]
    fn external_types_fit_above_all_card_types_without_body_overlap() {
        for typ in ["scene","choice","ending","dialogue","condition","note","character","location","event","item","organization","craft","page","action","jump","hub","transition","speech"] {
            let c=card(1,typ,"Сирена над рекой и переправа — длинное название истории с дополнительными словами");
            for (z,expected_px) in [(0.12,11.),(0.21,11.),(0.35,11.),(0.40,11.),(0.44,11.),(0.57,11.),
                (0.90,11.),(1.,12.),(1.05,12.6),(1.10,13.),(1.25,13.),(2.,13.),(4.,13.)] {
                let t=external_title(&c,z).expect("readable title");
                assert!((t.px-expected_px).abs()<0.001,"external label size at {z}: {}",t.px);
                let kind=default_card_title(&c);
                assert_eq!(t.content,clipped_label(kind,card_size(&c).width*z,t.px,true));
                if z>=0.40 {assert_eq!(t.content,kind,"ordinary view shows complete localized type: {typ}");}
                assert!(!t.content.contains("Сирена"));
                assert!(t.px>=TITLE_FONT_MIN);
                assert!(t.rect.width<=card_size(&c).width*z);
                assert_eq!(t.rect.x,c.x as f32*z);
                let max_top=match typ{"hub"=>(hub_diamond(&c).y+hub_diamond(&c).height+HUB_PANEL_GAP)*z,
                    "ending"=>(c.y as f32+TERMINAL_FLAG_GAP)*z,_=>c.y as f32*z};
                assert!(t.rect.y+t.rect.height<=max_top+0.001);
                assert!(t.rect.y>=c.y as f32*z-title_padding(z)-0.01);
                if matches!(typ,"hub"|"ending")&&z>=0.40{
                    let model=Point::new(t.rect.center_x()/z,t.rect.center_y()/z);
                    assert!(!node_contains(&c,model),"special label must be outside body");
                    assert!(board_workspace::board_port_at(std::slice::from_ref(&c),model,z).is_none(),"special title center must not steal port");
                    if z>=1.{assert!((t.rect.y+t.rect.height-(max_top-TITLE_GAP)).abs()<0.01,"attached to real body top: {typ} {z}");}
                }
                assert!(visual_card_bounds(&c,z).contains(t.rect.center()));
            }
            assert!(external_title(&c,0.).is_none());
        }
        for typ in ["hub","ending"]{
            let mut c=card(1,typ,"Автор");
            (c.width,c.height)=new_story_dimensions(typ).unwrap();
            for z in [0.40,1.,1.1]{
                let t=external_title(&c,z).unwrap();
                let body_top=if typ=="hub"{hub_diamond(&c).height+HUB_PANEL_GAP}else{TERMINAL_FLAG_GAP};
                assert!(t.rect.y+t.rect.height>0.,"{typ} at {z} should hug actual rectangle, not flag/diamond top");
                assert!(t.rect.y+t.rect.height<=body_top*z);
                assert!(board_workspace::board_port_at(std::slice::from_ref(&c),Point::new(t.rect.center_x()/z,t.rect.center_y()/z),z).is_none());
            }
        }
        let mut c=card(1,"scene","Сцена");
        assert_eq!(authored_name(&c),"");
        c.title="СЦЕНА".into();assert_eq!(authored_name(&c),"СЦЕНА");
        c.title="Моё название".into();assert_eq!(authored_name(&c),"Моё название");
    }

    #[test]
    fn new_card_extents_match_hit_geometry_and_legacy_size_is_not_rewritten() {
        for kind in ["scene","choice","ending"] {
            let mut n=card(1,kind,"Карточка");
            (n.width,n.height)=new_story_dimensions(kind).unwrap();
            assert_eq!(card_size(&n),Size::new(n.width as f32,n.height as f32));
            let right=graph_anchor_point(&n,"right");
            assert!(node_contains(&n,right));
            assert!(!node_contains(&n,Point::new(right.x+0.5,right.y)));
        }
        let mut old=card(2,"ending","Старый финал");
        old.width=340.;old.height=217.;
        assert_eq!(card_size(&old),Size::new(340.,217.));
    }
    #[test]
    fn field_layout_geometry_and_real_clicks_at_supported_zooms() {
        for kind in ["dialogue","scene","condition","jump","hub","character","location","item","organization"]{
            let mut c=card(1,kind,"Карточка");
            c.x=71.;c.y=-27.;
            for (w,h) in [(220.,140.),new_story_dimensions(kind).unwrap()]{
                c.width=w;c.height=h;
                let slots=slot_layout(&c,&BoardFields::default());
                assert!(!slots.is_empty(),"missing {kind}");
                for (i,s) in slots.iter().enumerate(){
                    assert!(node_contains(&c,s.rect.center()),"{kind} {:?}",s.rect);
                    assert_eq!(hit_world_field(&c,s.rect.center()),Some(s.target));
                    assert!(slots.iter().skip(i+1).all(|other|!s.rect.intersects(&other.rect)));
                    for z in [0.58,1.,2.,3.]{
                        assert_eq!(control_at(&c,s.rect.center(),z,&[],&HashMap::new()),Some(CardControl::FieldPicker(s.target)));
                    }
                    assert_eq!(control_at(&c,s.rect.center(),0.12,&[],&HashMap::new()),None);
                }
            }
        }
        let c=card(1,"choice","Что делать?");
        let point=local_at(&c,20.,choice_header(&c,&card_field_values(&c.extra_json))+ROW_H/2.);
        assert_eq!(control_at(&c,point,1.,&[],&HashMap::new()),Some(CardControl::AddOption));
    }

    #[test]
    fn compact_defaults_keep_distinct_filled_slots_and_preview_budgets(){
        use craftistory_core::board_fields::Participant;
        let participants:Vec<_>=(1..=8).map(|id|Participant{id,object:WorldSnapshot{kind:"character".into(),name:format!("P{id}"),..Default::default()}}).collect();
        let mut scene=card(1,"scene","Сцена");
        (scene.width,scene.height)=new_story_dimensions("scene").unwrap();
        let mut dialogue=card(2,"dialogue","Диалог");
        (dialogue.width,dialogue.height)=new_story_dimensions("dialogue").unwrap();
        let cases=[(&mut scene,BoardFields{scene_participants:participants.clone(),..Default::default()},10usize),
            (&mut dialogue,BoardFields{dialogue_left:participants[..4].to_vec(),dialogue_right:participants[4..].to_vec(),..Default::default()},8usize)];
        for(c,f,count)in cases{
            c.extra_json=f.write("{}").unwrap();
            let slots=slot_layout(c,&f);assert_eq!(slots.len(),count);
            for(i,s)in slots.iter().enumerate(){
                assert!(s.rect.width>=18.&&s.rect.height>=18.&&node_contains(c,s.rect.center()));
                assert_eq!(hit_world_field(c,s.rect.center()),Some(s.target));
                assert!(slots.iter().skip(i+1).all(|other|!s.rect.intersects(&other.rect)));
            }
        }
        let h=card_size(&scene).height;
        assert!(h-7.-(scene_body_y(h)+5.)>=3.*17.);
        let Size{width:w,height:h}=card_size(&dialogue);
        assert!(STORY_COMPACT_HEAD+atlas_dialogue_h(w,h)+8.+2.*21.+17.<=h-6.);
        // All established shapes with compact artwork, including special
        // Hub/Final and three-option Choice, retain their prior dimensions.
        for(kind,expected)in [("hub",(220.,170.)),("ending",(220.,140.)),("choice",(256.,178.)),("jump",(320.,168.)),("craft",(300.,160.))]{
            assert_eq!(new_story_dimensions(kind),Some(expected));
        }
    }

    #[test]
    fn composition_reclaims_header_without_consuming_text_or_moving_outer_bounds() {
        use craftistory_core::board_fields::Participant;
        let people:Vec<_>=(1..=8).map(|id|Participant{id,object:WorldSnapshot{kind:"character".into(),name:format!("P{id}"),..Default::default()}}).collect();
        for (w,h) in [(220.,140.),(352.,208.),(352.,230.),(410.,280.)] {
            let mut scene=card(1,"scene","Длинное авторское название сцены");
            scene.width=w;scene.height=h;
            let h=h as f32;let w=w as f32;
            let old_body=atlas_head_h(h)+atlas_visual_h(h)+8.;
            assert!((scene_body_y(h)-old_body).abs()<0.01,"scene preview extent changed");
            for count in 0..=8 {
                let f=BoardFields{scene_participants:people[..count].to_vec(),..Default::default()};
                scene.extra_json=f.write("{}").unwrap();
                let slots=slot_layout(&scene,&f);
                assert_eq!(slots.len(),1+(count+1).min(8)+usize::from(count==8));
                assert!(slots[0].rect.height>atlas_visual_h(h));
                if count==0{assert!(slots[1].rect.width>(w-w*0.53)*0.70);}
                for (i,s) in slots.iter().enumerate(){
                    assert!(node_contains(&scene,s.rect.center()));
                    assert_eq!(hit_world_field(&scene,s.rect.center()),Some(s.target));
                    assert!(!s.rect.intersects(&action_rect(&scene)));
                    assert!(slots[i+1..].iter().all(|other|!other.rect.intersects(&s.rect)));
                }
            }
            let mut dialogue=card(2,"dialogue","Длинный диалог");dialogue.width=w as f64;dialogue.height=h as f64;
            let previous=atlas_head_h(h)+atlas_visual_h(h).min(82.).min(((w-48.)/8.).max(20.)*1.6+16.)+8.;
            assert!((STORY_COMPACT_HEAD+atlas_dialogue_h(w,h)+8.-previous).abs()<0.01,"dialogue text region changed");
            for left in 0..=4 {for right in 0..=4 {
                let f=BoardFields{dialogue_left:people[..left].to_vec(),dialogue_right:people[4..4+right].to_vec(),..Default::default()};
                dialogue.extra_json=f.write("{}").unwrap();let slots=slot_layout(&dialogue,&f);
                if left+right==0{assert_eq!(slots.len(),1);assert!(slots[0].rect.width>=98.);}
                for (i,s) in slots.iter().enumerate(){
                    assert_eq!(hit_world_field(&dialogue,s.rect.center()),Some(s.target));
                    assert!(s.rect.y+s.rect.height<=dialogue.y as f32+previous-8.+0.01);
                    assert!(slots[i+1..].iter().all(|other|!other.rect.intersects(&s.rect)));
                }
            }}
        }
        let mut jump=card(3,"jump","");jump.width=320.;jump.height=168.;
        for locale in Locale::ALL {
            jump.title=crate::i18n_catalog::tr(locale,UiKey::BoardTransition).into();
            for display in Locale::ALL {crate::i18n_catalog::with_locale(display,||{
                assert_eq!(transition_head(&jump),14.);
                let slots=slot_layout(&jump,&BoardFields::default());
                assert_eq!(slots[0].rect.y,jump.y as f32+14.);
                assert_eq!(slots[0].rect.height,110.);
                assert_eq!(graph_anchor_point(&jump,"right"),local_at(&jump,320.,84.));
                assert_eq!(control_at(&jump,jump_action_rect(&jump).center(),1.,&[],&HashMap::new()),Some(CardControl::AddOption));
                assert!(slots.iter().all(|s|!s.rect.intersects(&jump_action_rect(&jump))));
            });}
        }
        jump.title="Авторский переход / 非常に長い題名".into();
        assert_eq!(transition_head(&jump),26.);
        assert_eq!(transition_slot_h(&jump),98.);
        let mut condition=card(5,"condition","");condition.width=256.;condition.height=210.;
        let mut instruction=card(6,"instruction","");instruction.width=256.;instruction.height=146.;
        for locale in Locale::ALL{
            condition.title=crate::i18n_catalog::tr(locale,UiKey::BoardCondition).into();
            instruction.title=crate::i18n_catalog::tr(locale,UiKey::BoardAction).into();
            for display in Locale::ALL{crate::i18n_catalog::with_locale(display,||{
                let slot=condition_slot(&condition);
                assert_eq!(slot.y,10.);assert_eq!(slot.width,158.);assert_eq!(slot.height,158.);
                assert_eq!(hit_world_field(&condition,slot.center()),Some(BoardFieldTarget::ConditionContext));
                assert_eq!(control_at(&condition,slot.center(),1.,&[],&HashMap::new()),Some(CardControl::FieldPicker(BoardFieldTarget::ConditionContext)));
                assert_eq!(graph_anchor_point(&condition,"left"),local_at(&condition,0.,192.));
                assert_eq!(graph_anchor_point(&condition,"right"),local_at(&condition,256.,192.));
                assert!(slot.y+slot.height<180.,"context overlaps output ribbons");
                assert_eq!(instruction_head(&instruction),10.);
                assert_eq!(card_size(&instruction),Size::new(256.,146.));
            });}
        }
        condition.title="Авторский вопрос".into();
        condition.extra_json=json!({"condition_expression":"Совершенно другой текст / 中文"}).to_string();
        let r=condition_slot(&condition);assert_eq!(r.y,42.);assert_eq!(r.width,128.);assert_eq!(r.height,126.);
        assert_eq!(hit_world_field(&condition,r.center()),Some(BoardFieldTarget::ConditionContext));
        instruction.title="Авторское действие / 中文".into();assert_eq!(instruction_head(&instruction),26.);
        let mut choice=card(4,"choice","Авторский заголовок");choice.width=256.;choice.height=178.;
        for (prompt,expected) in [("",30.),("Авторский заголовок",30.),("Уточняющий вопрос ／ 中文",48.)] {
            choice.extra_json=json!({"choice_prompt":prompt,"choice_options":["А","Б","В"]}).to_string();
            let by_id=HashMap::from([(choice.id,&choice)]);
            let rows=choice_rows(&choice,&[],&by_id);
            assert_eq!(rows.header,expected);assert_eq!(rows.rows.len(),3);
            let add=choice_add_rect(&choice,&rows).unwrap();
            assert_eq!(add.y,expected+75.);
            assert_eq!(control_at(&choice,add.center(),1.,&[],&by_id),Some(CardControl::AddOption));
            let origin=choice_wire_origin(&choice,&[],&by_id,Some("Б"),None).unwrap();
            assert_eq!(origin,local_at(&choice,256.,expected+25.+11.));
            assert_eq!(control_at(&choice,origin,0.565,&[],&by_id),Some(CardControl::ChoiceCable("Б".into())));
        }
    }

    #[test]
    fn portraits_progress_and_hub_wires_use_diamond_not_context() {
        use craftistory_core::board_fields::Participant;
        let mut c=card(1,"dialogue","Диалог");
        let p=Participant{id:1,object:WorldSnapshot{kind:"character".into(),name:"А".into(),..Default::default()}};
        let mut f=BoardFields::default();
        assert_eq!(slot_layout(&c,&f).len(),1);
        f.dialogue_left.push(p.clone());
        assert_eq!(slot_layout(&c,&f).iter().filter(|s|s.index.is_none()).count(),1);
        assert!(slot_layout(&c,&f).iter().any(|s|s.target==BoardFieldTarget::DialogueRight));
        f.dialogue_right.push(Participant{id:2,..p});
        assert_eq!(slot_layout(&c,&f).iter().filter(|s|s.index.is_none()).count(),2);
        c.card_type="hub".into();
        let d=hub_diamond(&c);
        for side in ["top","bottom","left","right"]{
            let at=graph_anchor_point(&c,side);
            assert!((at.x-d.center().x).abs()+(at.y-d.center().y).abs()<=d.width/2.+0.01);
            assert_eq!(hit_world_field(&c,at),None);
        }
        assert!(!node_contains(&c,local_at(&c,2.,2.)));
    }

    #[test]
    fn atlas_add_row_is_an_actual_control_only_with_room_and_under_limit() {
        let mut c=card(1,"choice","Что сделать?");
        c.width=256.;c.height=178.;
        for count in [0,1,3,9,10] {
            c.extra_json=json!({"choice_options":(0..count).map(|i|format!("Вариант {i}")).collect::<Vec<_>>()}).to_string();
            c.height=c.height.max(answer_panel_height(count));
            let cards=HashMap::from([(c.id,&c)]);
            let list=choice_rows(&c,&[],&cards);
            assert_eq!(list.hidden,0);
            let add=choice_add_rect(&c,&list);
            assert_eq!(add.is_some(),count<10);
            if let Some(zone)=add {
                assert!(zone.y+zone.height<=c.y as f32+card_size(&c).height-8.);
                assert_eq!(control_at(&c,zone.center(),1.,&[],&cards),Some(CardControl::AddOption));
                if list.rows.is_empty(){
                    assert!(zone.height>ROW_H);
                    assert_eq!(control_at(&c,Point::new(zone.x+zone.width/2.,zone.y+zone.height-3.),1.,&[],&cards),Some(CardControl::AddOption));
                }
                if !list.rows.is_empty(){
                    assert!(zone.y>c.y as f32+row_top(list.header,list.rows.len()-1)+ROW_H);
                }
            }
        }
        // A short existing card may retain hidden rows; do not paint another
        // live AddOption over them. They remain in the editor.
        c.height=140.;
        let cards=HashMap::from([(c.id,&c)]);
        let list=choice_rows(&c,&[],&cards);
        assert!(list.hidden>0); assert!(choice_add_rect(&c,&list).is_none());
    }

    #[test]
    fn atlas_transition_slots_are_wide_and_footer_action_is_separate() {
        let mut c=card(1,"jump","Переход");
        (c.width,c.height)=new_story_dimensions("jump").unwrap();
        let fields=BoardFields::default();
        let slots=slot_layout(&c,&fields);
        assert_eq!(slots.len(),2);
        for slot in slots {
            assert!(slot.rect.width>slot.rect.height);
            assert!(!slot.rect.intersects(&jump_action_rect(&c)));
            assert_eq!(hit_world_field(&c,slot.rect.center()),Some(slot.target));
        }
        assert_eq!(control_at(&c,jump_action_rect(&c).center(),1.,&[],&HashMap::new()),Some(CardControl::AddOption));
    }

    #[test]
    fn a3_ending_flag_gap_ports_and_square_body_share_model_bounds() {
        let mut c=card(1,"ending","Новый путь");c.x=70.;c.y=-12.;
        let s=card_size(&c);
        assert_eq!(graph_anchor_point(&c,"top"),local_at(&c,s.width/2.,TERMINAL_FLAG_GAP));
        assert_eq!(graph_anchor_point(&c,"left"),local_at(&c,0.,(s.height+TERMINAL_FLAG_GAP)/2.));
        for anchor in ["top","left","right","bottom"]{
            assert!(node_contains(&c,graph_anchor_point(&c,anchor)));
        }
        assert!(node_contains(&c,local_at(&c,s.width-7.,6.)));
        assert!(node_contains(&c,local_at(&c,s.width-1.,18.)));
        assert!(!node_contains(&c,local_at(&c,s.width/2.,6.)));
        assert!(!node_contains(&c,local_at(&c,s.width+0.5,50.)));
        assert_eq!(control_at(&c,action_rect(&c).center(),1.,&[],&HashMap::new()),Some(CardControl::EndingTest));
    }

    #[test]
    fn b1_serif_passage_is_measured_in_its_actual_typeface() {
        let phrase="Проверить, когда отряд узнаёт о ключе, и не обрезать буквы.";
        let lines=styled_pixel_lines(phrase,112.,13.,false,2,true);
        assert_eq!(lines.len(),2);
        assert!(lines.iter().all(|l|styled_label_width(l,13.,false,true)<=112.));
    }

    #[test]
    fn atlas_cover_is_center_crop_aspect_safe_cached_and_never_mutates_pixels(){
        clear_atlas_preview_cache();
        // 4x4 image: red top, green central rows, blue bottom. 2:1 crop
        // must select only central rows, not stretch the full original.
        let mut pixels=Vec::new();
        for row in 0..4 {
            let rgba=match row {0=>[255,0,0,255],3=>[0,0,255,255],_=>[0,255,0,255]};
            for _ in 0..4 {pixels.extend_from_slice(&rgba);}
        }
        let thumb=(ImageHandle::from_rgba(4,4,pixels.clone()),(4,4));
        let crop=atlas_cover_preview(&thumb,200.,100.,false).expect("RGBA cover preview");
        assert_eq!(crop.1,(4,2));
        if let ImageHandle::Rgba{pixels:actual,..}=&crop.0 {
            assert!(actual.chunks_exact(4).all(|p|p==[0,255,0,255]));
        }else{panic!("expected derived RGBA preview");}
        let cached=atlas_cover_preview(&thumb,200.,100.,false).unwrap();
        assert_eq!(crop.0.id(),cached.0.id());
        if let ImageHandle::Rgba{pixels:source,..}=&thumb.0 {assert_eq!(source.as_ref(),pixels.as_slice());}else{panic!();}
        ATLAS_PREVIEWS.with(|cache|{
            let c=cache.borrow();assert_eq!(c.entries.len(),1);assert_eq!(c.bytes,32);assert_eq!(c.decoded_pixels,16);
        });
        clear_atlas_preview_cache();
        ATLAS_PREVIEWS.with(|cache|{let c=cache.borrow();assert!(c.entries.is_empty()&&c.bytes==0&&c.decoded_pixels==0&&c.decoded_bytes==0);});
    }

    #[test]
    fn atlas_cover_path_is_opt_in_bounded_nonmutating_and_caches_failures(){
        clear_atlas_preview_cache();
        let td=tempfile::tempdir().unwrap();
        let file=td.path().join("art.png");
        let art=image::RgbaImage::from_pixel(8,8,image::Rgba([41,112,190,255]));art.save(&file).unwrap();
        let original=std::fs::read(&file).unwrap();
        let thumb=(ImageHandle::from_path(&file),(8,8));
        assert!(atlas_cover_preview(&thumb,120.,60.,false).is_none());
        let crop=atlas_cover_preview(&thumb,120.,60.,true).expect("verified image handle");
        assert_eq!(crop.1,(8,4));
        assert_eq!(std::fs::read(&file).unwrap(),original);
        #[cfg(unix)]{
            let link=td.path().join("link.png");std::os::unix::fs::symlink(&file,&link).unwrap();
            let bad=(ImageHandle::from_path(link),(8,8));
            assert!(atlas_cover_preview(&bad,160.,80.,true).is_none());
        }
        let broken=td.path().join("invalid.png");std::fs::write(&broken,b"invalid").unwrap();
        let bad=(ImageHandle::from_path(&broken),(8,8));
        assert!(atlas_cover_preview(&bad,120.,60.,true).is_none());
        let first=ATLAS_PREVIEWS.with(|cache|cache.borrow().decoded_pixels);
        assert!(atlas_cover_preview(&bad,120.,60.,true).is_none());
        assert_eq!(ATLAS_PREVIEWS.with(|cache|cache.borrow().decoded_pixels),first);
        let enormous=(ImageHandle::from_path(&file),(8193,8));
        assert!(atlas_cover_preview(&enormous,120.,60.,true).is_none());
        // Saturated budgets fail closed without decoding/eviction and the
        // normal aspect-fit renderer is still available.
        ATLAS_PREVIEWS.with(|cache|cache.borrow_mut().bytes=ATLAS_CACHE_BYTES);
        let key=(ImageHandle::from_rgba(4,4,vec![255u8;64]),(4,4));
        assert!(atlas_cover_preview(&key,10.,5.,false).is_none());
        ATLAS_PREVIEWS.with(|cache|{let c=cache.borrow();assert!(c.bytes<=ATLAS_CACHE_BYTES&&c.entries.len()<=ATLAS_CACHE_ENTRIES);});
        clear_atlas_preview_cache();
    }

}
