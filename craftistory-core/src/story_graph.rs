//! Граф сюжета: типы узлов, раскладка, разбор диалогов и проверка схемы.
//!
//! Проверки структурные: пользовательские выражения никогда не исполняются.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use serde_json::{json, Map, Value};

use crate::models::{BoardCard, BoardConnection, StoryVariable};

#[derive(Debug, Clone, Copy)]
pub struct NodeTypeInfo {
    pub key: &'static str,
    pub title: &'static str,
    pub color: &'static str,
    pub badge: &'static str,
}

/// Сюжетные узлы живут на той же доске, что и карточки атласа.
/// Значения-ключи короткие и стабильные, чтобы старые проекты не требовали миграции.
pub static STORY_NODE_TYPES: [NodeTypeInfo; 9] = [
    NodeTypeInfo { key: "scene", title: "Сцена", color: "#E6EAF3", badge: "СЦЕНА" },
    NodeTypeInfo { key: "dialogue", title: "Диалог", color: "#E2EAF4", badge: "ДИАЛОГ" },
    NodeTypeInfo { key: "line", title: "Реплика", color: "#E5EDF2", badge: "РЕПЛИКА" },
    NodeTypeInfo { key: "choice", title: "Выбор", color: "#F1E8D8", badge: "ВЫБОР" },
    NodeTypeInfo { key: "condition", title: "Условие", color: "#E8E4F2", badge: "УСЛОВИЕ" },
    NodeTypeInfo { key: "instruction", title: "Действие", color: "#E3ECE4", badge: "ДЕЙСТВИЕ" },
    NodeTypeInfo { key: "jump", title: "Переход", color: "#E9E7E1", badge: "ПЕРЕХОД" },
    NodeTypeInfo { key: "hub", title: "Хаб", color: "#E4ECEB", badge: "ХАБ" },
    NodeTypeInfo { key: "ending", title: "Финал", color: "#E5E8EC", badge: "ФИНАЛ" },
];

pub static STORY_CONNECTION_TYPES: [(&str, &str); 6] = [
    ("next", "Продолжение"),
    ("choice", "Вариант выбора"),
    ("true", "Условие · Да"),
    ("false", "Условие · Нет"),
    ("jump", "Переход"),
    ("loop", "Возврат / цикл"),
];

pub fn story_node_type(key: &str) -> Option<&'static NodeTypeInfo> {
    STORY_NODE_TYPES.iter().find(|info| info.key == key)
}

/// Default dimensions for new board cards only. Existing stored geometry
/// stays authoritative; every new insertion and collision preview shares
/// this table so compact cards are never placed as a different-sized box.
pub fn new_board_card_dimensions(kind: &str) -> Option<(f64, f64)> {
    match kind {
        "scene" => Some((352., 208.)),
        "dialogue" => Some((352., 200.)),
        "line" => Some((300., 160.)),
        "condition" => Some((256., 198.)),
        "jump" => Some((320., 168.)),
        "hub" => Some((220., 170.)),
        "instruction" => Some((256., 146.)),
        "character" => Some((310., 164.)),
        "location" => Some((270., 164.)),
        "page" => Some((320., 152.)),
        "item" | "organization" => Some((248., 140.)),
        "craft" => Some((300., 160.)),
        "choice" => Some((256., 178.)),
        "ending" => Some((220., 140.)),
        "note" | "event" => Some((300., 160.)),
        _ => None,
    }
}

pub fn is_story_node_type(key: &str) -> bool {
    story_node_type(key).is_some()
}

/// No migration: a legacy jump keeps its original semantics until the writer
/// explicitly adds a choice. Merely opening an old board never promotes it.
pub fn is_answer_card(card: &BoardCard) -> bool {
    card.card_type == "choice" || (card.card_type == "jump" &&
        card.extra_json.contains("choice_jump") &&
        parse_extra(card).get("choice_jump").and_then(Value::as_bool) == Some(true))
}

/// Explicitly appended answers follow all existing rows (including legacy
/// routes represented by edges alone). Never rename/rewrite an original edge
/// just to get its position into an ordered list.
pub const ANSWER_TAIL_KEY: &str = "ww_appended_answers";

pub const MAX_AUTHORED_ANSWERS: usize = 10;
/// Свежий набор редактируемых полей для узла (каждый вызов даёт независимую копию).
pub fn initial_story_fields(node_type: &str) -> Map<String, Value> {
    let value = match node_type {
        "scene" => json!({"scene_summary": "", "scene_goal": ""}),
        "dialogue" => json!({"dialogue_purpose": "", "short_description": ""}),
        "line" => json!({"speaker": "", "dialogue_text": "", "stage_direction": "", "menu_text": ""}),
        "choice" => json!({"choice_prompt": "", "choice_options": []}),
        "condition" => json!({"condition_expression": "", "condition_note": ""}),
        "instruction" => json!({"instruction_expression": "", "instruction_note": ""}),
        "jump" => json!({"jump_target": "", "jump_note": ""}),
        "hub" => json!({"hub_description": ""}),
        "ending" => json!({"ending_result": ""}),
        _ => json!({}),
    };
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

// ---- Вспомогательные функции, повторяющие поведение Python ----------------------

/// `str(value or "")` из Python: ложные значения дают пустую строку.
fn py_str_or_empty(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => String::new(),
        Value::Number(n) => {
            if n.as_f64().map_or(false, |f| f == 0.0) {
                String::new()
            } else {
                n.to_string()
            }
        }
        Value::String(s) => s.clone(),
        Value::Array(a) => {
            if a.is_empty() { String::new() } else { value.to_string() }
        }
        Value::Object(o) => {
            if o.is_empty() { String::new() } else { value.to_string() }
        }
    }
}

fn field_text(map: &Map<String, Value>, key: &str) -> String {
    map.get(key).map(py_str_or_empty).unwrap_or_default()
}

/// Аналог `str.splitlines()`: учитывает \n, \r, \r\n и «экзотические» разделители.
fn py_splitlines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::take(&mut current));
            }
            '\n' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                lines.push(std::mem::take(&mut current));
            }
            other => current.push(other),
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_digit_like(c: char) -> bool {
    c.is_ascii_digit() || (c.is_numeric() && !c.is_alphabetic())
}

/// Заменяет строки в кавычках пробелом (учитывает экранирование и переводы строк).
fn strip_quoted_literals(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            if let Some(end) = find_literal_end(&chars, i, c) {
                out.push(' ');
                i = end + 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

fn find_literal_end(chars: &[char], start: usize, quote: char) -> Option<usize> {
    let mut j = start + 1;
    while j < chars.len() {
        let c = chars[j];
        if c == '\\' {
            if j + 1 < chars.len() {
                j += 2;
            } else {
                return None;
            }
        } else if c == quote {
            return Some(j);
        } else {
            j += 1;
        }
    }
    None
}

// ---- Варианты выбора и выражения -------------------------------------------------

/// Нормализует список вариантов (многострочный текст или массив): убирает пустые и дубли
/// без учёта регистра, сохраняя первое вхождение.
pub fn normalize_choice_options(options: &Value) -> Vec<String> {
    let raw: Vec<String> = match options {
        Value::String(s) => py_splitlines(s),
        Value::Array(items) => items.iter().map(py_str_or_empty).collect(),
        _ => Vec::new(),
    };
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for item in raw {
        let value = item.trim().to_string();
        let marker = value.to_lowercase();
        if !value.is_empty() && seen.insert(marker) {
            result.push(value);
        }
    }
    result
}

/// Варианты ответа, для которых ещё нет исходящей ветки.
pub fn missing_choice_options(options: &Value, outgoing_edges: &[BoardConnection]) -> Vec<String> {
    let connected: HashSet<String> = outgoing_edges
        .iter()
        .map(|edge| edge.label.trim().to_lowercase())
        .filter(|label| !label.is_empty())
        .collect();
    normalize_choice_options(options)
        .into_iter()
        .filter(|option| !connected.contains(&option.to_lowercase()))
        .collect()
}

/// Идентификаторы вне кавычек, без вычисления выражения.
pub fn extract_story_variable_references(expression: &str) -> BTreeSet<String> {
    let source = strip_quoted_literals(expression);
    let mut result = BTreeSet::new();
    let mut run = String::new();
    for c in source.chars().chain(std::iter::once(' ')) {
        if is_word_char(c) {
            run.push(c);
        } else if !run.is_empty() {
            let starts_with_digit = run.chars().next().map_or(false, is_digit_like);
            if !starts_with_digit {
                result.insert(std::mem::take(&mut run));
            } else {
                run.clear();
            }
        }
    }
    result
}

pub fn expression_has_balanced_parentheses(expression: &str) -> bool {
    let source = strip_quoted_literals(expression);
    let mut depth: i64 = 0;
    for c in source.chars() {
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth < 0 {
                return false;
            }
        }
    }
    depth == 0
}

// ---- Разбор диалога ---------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Utterance {
    pub speaker: String,
    pub dialogue_text: String,
    pub stage_direction: String,
}

/// Разбирает вставленный сценарий: `Имя: реплика`, ремарки в `[квадратных скобках]`
/// относятся к следующей реплике, строки без двоеточия сохраняются как текст без говорящего.
pub fn parse_dialogue_script(source: &str) -> Vec<Utterance> {
    let mut utterances: Vec<Utterance> = Vec::new();
    let mut pending_direction = String::new();
    for raw_line in py_splitlines(source) {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') && line.chars().count() > 2 {
            let inner = line[1..line.len() - 1].trim();
            pending_direction = format!("{pending_direction} {inner}").trim().to_string();
            continue;
        }
        if let Some((speaker, spoken)) = line.split_once(": ") {
            let speaker = speaker.trim();
            let spoken = spoken.trim();
            if !speaker.is_empty() && !spoken.is_empty() && speaker.chars().count() <= 48 {
                utterances.push(Utterance {
                    speaker: speaker.to_string(),
                    dialogue_text: spoken.to_string(),
                    stage_direction: std::mem::take(&mut pending_direction),
                });
                continue;
            }
        }
        utterances.push(Utterance {
            speaker: String::new(),
            dialogue_text: line.to_string(),
            stage_direction: std::mem::take(&mut pending_direction),
        });
    }
    if !pending_direction.is_empty() {
        if let Some(last) = utterances.last_mut() {
            last.stage_direction = format!("{} {}", last.stage_direction, pending_direction)
                .trim()
                .to_string();
        }
    }
    utterances
}

/// Тип связи по умолчанию для новой протянутой стрелки.
pub fn infer_connection_type(source_card: &BoardCard, existing: &[BoardConnection]) -> &'static str {
    let used: Vec<&str> = existing
        .iter()
        .filter(|edge| edge.source_card_id == source_card.id)
        .map(|edge| if edge.connection_type.is_empty() { "next" } else { edge.connection_type.as_str() })
        .collect();
    match source_card.card_type.as_str() {
        "choice" => "choice",
        "condition" => {
            if !used.contains(&"true") {
                "true"
            } else if !used.contains(&"false") {
                "false"
            } else {
                "next"
            }
        }
        "jump" if is_answer_card(source_card) => "choice",
        "jump" => "jump",
        _ => "next",
    }
}

// ---- Раскладка --------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct FlowLayoutOptions {
    pub start_x: f64,
    pub start_y: f64,
    pub column_gap: f64,
    pub row_gap: f64,
}

impl Default for FlowLayoutOptions {
    fn default() -> Self {
        FlowLayoutOptions { start_x: 0.0, start_y: 0.0, column_gap: 470.0, row_gap: 290.0 }
    }
}

/// Детерминированная раскладка слева направо только для сюжетных узлов.
/// Циклы и несколько входящих путей допустимы: берётся минимальная найденная глубина,
/// порядок карточек внутри колонки сохраняется, несвязные цепочки становятся новыми корнями.
/// Карточки атласа не двигаются.
pub fn calculate_flow_layout(
    cards: &[BoardCard],
    connections: &[BoardConnection],
    options: FlowLayoutOptions,
) -> HashMap<i64, (f64, f64)> {
    calculate_flow_layout_with_sizes(cards, connections, options, |card| {
        (card.width.max(220.0), card.height.max(140.0))
    })
}

/// The UI supplies the exact effective bounds used by its renderer. Gaps
/// remain minimum pitches; a larger card expands its column or following row.
/// Atlas cards are stationary obstacles, not extra graph roots.
pub fn calculate_flow_layout_with_sizes(
    cards: &[BoardCard],
    connections: &[BoardConnection],
    options: FlowLayoutOptions,
    size: impl Fn(&BoardCard) -> (f64, f64),
) -> HashMap<i64, (f64, f64)> {
    let flow_cards: Vec<&BoardCard> = cards.iter().filter(|c| is_story_node_type(&c.card_type)).collect();
    if flow_cards.is_empty() {
        return HashMap::new();
    }
    let ids: Vec<i64> = flow_cards.iter().map(|c| c.id).collect();
    let id_set: HashSet<i64> = ids.iter().copied().collect();
    let mut order: HashMap<i64, usize> = HashMap::new();
    for (index, id) in ids.iter().enumerate() {
        order.insert(*id, index);
    }
    let mut outgoing: HashMap<i64, Vec<i64>> = ids.iter().map(|id| (*id, Vec::new())).collect();
    let mut incoming_count: HashMap<i64, usize> = ids.iter().map(|id| (*id, 0)).collect();
    for edge in connections {
        let source = edge.source_card_id;
        let target = edge.target_card_id;
        if id_set.contains(&source) && id_set.contains(&target) {
            let targets = outgoing.entry(source).or_default();
            if !targets.contains(&target) {
                targets.push(target);
                *incoming_count.entry(target).or_insert(0) += 1;
            }
        }
    }
    for targets in outgoing.values_mut() {
        targets.sort_by_key(|id| order.get(id).copied().unwrap_or(0));
    }

    let mut depth: HashMap<i64, usize> = HashMap::new();
    let mut remaining: HashSet<i64> = id_set.clone();
    while !remaining.is_empty() {
        let mut roots: Vec<i64> = ids
            .iter()
            .copied()
            .filter(|id| remaining.contains(id) && incoming_count.get(id).copied().unwrap_or(0) == 0)
            .collect();
        if roots.is_empty() {
            if let Some(first) = ids.iter().copied().find(|id| remaining.contains(id)) {
                roots.push(first);
            }
        }
        let mut queue: VecDeque<(i64, usize)> = roots.iter().map(|id| (*id, 0usize)).collect();
        for id in &roots {
            remaining.remove(id);
        }
        while let Some((current, current_depth)) = queue.pop_front() {
            let entry = depth.entry(current).or_insert(current_depth);
            if current_depth < *entry {
                *entry = current_depth;
            }
            if let Some(targets) = outgoing.get(&current) {
                for target in targets {
                    if remaining.remove(target) {
                        queue.push_back((*target, current_depth + 1));
                    }
                }
            }
        }
    }

    let mut columns: BTreeMap<usize, Vec<i64>> = BTreeMap::new();
    for id in &ids {
        columns.entry(depth.get(id).copied().unwrap_or(0)).or_default().push(*id);
    }
    let sizes: HashMap<_, _> = cards.iter().map(|card| (card.id, size(card))).collect();
    // Sort once for deterministic downward obstacle avoidance. The positive
    // clearance also keeps the painted f32 card bounds visibly separated.
    let mut atlas: Vec<_> = cards.iter().filter(|c| !id_set.contains(&c.id)).collect();
    atlas.sort_by(|a,b| a.y.total_cmp(&b.y).then(a.id.cmp(&b.id)));
    let mut positions = HashMap::new();
    let mut x = options.start_x;
    for node_ids in columns.values() {
        let widest = node_ids.iter().map(|id| sizes[id].0).fold(0.0, f64::max);
        let pitch = |id: &i64| options.row_gap.max(sizes[id].1 + 60.0);
        let total_height: f64 = node_ids.iter().take(node_ids.len().saturating_sub(1)).map(pitch).sum();
        let mut y = options.start_y - total_height / 2.0;
        let obstacles: Vec<_> = atlas.iter().copied().filter(|card| {
            x < card.x + sizes[&card.id].0 + 30.0 && x + widest + 30.0 > card.x
        }).collect();
        for node_id in node_ids {
            let height = sizes[node_id].1;
            for card in &obstacles {
                let bottom = card.y + sizes[&card.id].1;
                if y < bottom + 30.0 && y + height + 30.0 > card.y {
                    y = bottom + 30.0;
                }
            }
            positions.insert(*node_id, (x, y));
            y += pitch(node_id);
        }
        x += options.column_gap.max(widest + 60.0);
    }
    positions
}

/// Layout the whole explicit board, including atlas cards and their edges.
/// The old story-only API remains for callers that require stationary atlas
/// data. All coordinates here are new only on an explicit layout command.
pub fn calculate_mixed_board_layout_with_sizes(
    cards:&[BoardCard], connections:&[BoardConnection], options:FlowLayoutOptions,
    size:impl Fn(&BoardCard)->(f64,f64),
)->HashMap<i64,(f64,f64)>{
    if cards.is_empty(){return HashMap::new();}
    let mut ids:Vec<_>=cards.iter().map(|c|c.id).collect();
    ids.sort_unstable();ids.dedup();
    if ids.len()!=cards.len(){return HashMap::new();}
    let lookup:HashMap<_,_>=cards.iter().map(|c|(c.id,c)).collect();
    let sizes:HashMap<_,_>=cards.iter().map(|c|(c.id,size(c))).collect();
    if sizes.values().any(|&(w,h)|!w.is_finite()||!h.is_finite()||w<=0.||h<=0.)
        || ![options.start_x,options.start_y,options.column_gap,options.row_gap].iter().all(|v|v.is_finite()) {return HashMap::new();}
    let mut outgoing:HashMap<i64,BTreeSet<i64>>=ids.iter().map(|id|(*id,BTreeSet::new())).collect();
    let mut incoming=outgoing.clone();
    let mut neighbors=outgoing.clone();
    // Only edges whose exact endpoints belong to this board. Parallel labels
    // are not extra layout dependencies, and self loops do not add a layer.
    let mut valid:Vec<_>=connections.iter().filter(|e|e.source_card_id!=e.target_card_id
        && lookup.get(&e.source_card_id).is_some_and(|c|c.board_id==e.board_id)
        && lookup.get(&e.target_card_id).is_some_and(|c|c.board_id==e.board_id)).collect();
    valid.sort_by_key(|e|(e.source_card_id,e.target_card_id,e.id));
    for e in &valid {
        let (a,b)=(e.source_card_id,e.target_card_id);
        outgoing.get_mut(&a).unwrap().insert(b);
        incoming.get_mut(&b).unwrap().insert(a);
        neighbors.get_mut(&a).unwrap().insert(b);
        neighbors.get_mut(&b).unwrap().insert(a);
    }
    // Vote for the direction in which saved physical ports naturally face:
    // right/left, bottom/top, left/right, top/bottom. Unknown legacy source/
    // target names use the historical right/left connection defaults.
    fn anchor_dir(raw:&str,source:bool)->usize {
        let direction=match raw.trim().to_ascii_lowercase().as_str(){
            "top"|"верх"=>3, "bottom"|"низ"=>1, "left"|"слева"=>2,
            "right"|"choice-right"|"справа"=>0, _=>if source{0}else{2},
        };
        if source{direction}else{(direction+2)%4}
    }
    let mut vote_by_node:HashMap<i64,[usize;4]>=ids.iter().map(|id|(*id,[0;4])).collect();
    let mut pairs=HashSet::new();
    for edge in &valid{
        if pairs.insert((edge.source_card_id,edge.target_card_id)){
            let votes=vote_by_node.get_mut(&edge.source_card_id).unwrap();
            votes[anchor_dir(&edge.source_anchor,true)]+=1;
            votes[anchor_dir(&edge.target_anchor,false)]+=1;
        }
    }
    struct Component { positions:Vec<(i64,f64,f64)>, width:f64,height:f64 }
    let mut components=Vec::new();
    let mut remaining:BTreeSet<_>=ids.iter().copied().collect();
    while let Some(&seed)=remaining.iter().next(){
        remaining.remove(&seed);
        let mut queue=VecDeque::from([seed]);let mut members=vec![];
        while let Some(id)=queue.pop_front(){
            members.push(id);
            for &next in &neighbors[&id] {if remaining.remove(&next){queue.push_back(next);}}
        }
        members.sort_unstable();
        let mut votes=[0usize;4];
        for id in &members{for i in 0..4{votes[i]+=vote_by_node[id][i];}}
        let mut direction=0;
        for i in 1..4{if votes[i]>votes[direction]{direction=i;}}
        let vertical=direction%2==1;
        let reverse=direction>=2;
        let mut degrees:HashMap<_,_>=members.iter().map(|id|(*id,incoming[id].len())).collect();
        let mut unfinished:BTreeSet<_>=members.iter().copied().collect();
        let mut ready:BTreeSet<_>=members.iter().copied().filter(|id|degrees[id]==0).collect();
        let mut ranks:HashMap<i64,usize>=members.iter().map(|id|(*id,0)).collect();
        // Preserve the established incoming path when breaking a cycle for
        // layout: choose the furthest reached member, then prefer fewer
        // remaining dependencies and a stable ID tie-break. An arbitrary
        // minimum ID can put a cycle's exit before its actual entry.
        // No actual edge is removed or reversed.
        while !unfinished.is_empty(){
            let id=ready.pop_first().unwrap_or_else(||*unfinished.iter().min_by_key(|&&id|
                (std::cmp::Reverse(ranks[&id]),degrees[&id],id)).unwrap());
            if !unfinished.remove(&id){continue;}
            let next_rank=ranks[&id]+1;
            for &next in &outgoing[&id]{
                if !unfinished.contains(&next){continue;}
                let rank=ranks.get_mut(&next).unwrap();*rank=(*rank).max(next_rank);
                let degree=degrees.get_mut(&next).unwrap();*degree=degree.saturating_sub(1);
                if *degree==0{ready.insert(next);}
            }
        }
        let mut layer_map:BTreeMap<usize,Vec<i64>>=BTreeMap::new();
        for id in members{layer_map.entry(ranks[&id]).or_default().push(id);}
        let mut layers:Vec<Vec<i64>>=layer_map.into_values().collect();
        // A stable barycentric pass in each direction keeps siblings in the
        // same lane as their incoming/outgoing neighbors where possible.
        // Ties retain ID order, so a second auto-arrange is a no-op.
        for backward in [false,true]{
            let mut order:HashMap<i64,f64>=HashMap::new();
            for step in 0..layers.len(){
                let at=if backward{layers.len()-1-step}else{step};
                let score=|id:&i64|{
                    let adjacent=if backward{&outgoing[id]}else{&incoming[id]};
                    let (sum,n)=adjacent.iter().filter_map(|a|order.get(a)).fold((0.,0usize),|(s,n),v|(s+v,n+1));
                    if n==0{0.5}else{sum/n as f64}
                };
                layers[at].sort_by(|a,b|score(a).total_cmp(&score(b)).then(a.cmp(b)));
                let n=layers[at].len();
                for (i,&id) in layers[at].iter().enumerate(){order.insert(id,(i as f64+0.5)/n as f64);}
            }
        }
        let dims=|id:&i64|{let(w,h)=sizes[id];if vertical{(h,w)}else{(w,h)}};
        let major_gap=(if vertical{options.row_gap}else{options.column_gap}).max(0.);
        let minor_gap=(if vertical{options.column_gap}else{options.row_gap}).max(0.);
        let minor_pitch=|id:&i64|minor_gap.max(dims(id).1+44.);
        let minor_extent=|layer:&Vec<i64>|layer.iter().take(layer.len().saturating_sub(1)).map(|id|minor_pitch(id)).sum::<f64>()+dims(layer.last().unwrap()).1;
        let max_minor=layers.iter().map(|layer|minor_extent(layer)).fold(0.,f64::max);
        let mut start=0.;let mut local=Vec::new();let mut end=0.;
        for layer in &layers{
            let widest=layer.iter().map(|id|dims(id).0).fold(0.,f64::max);
            let mut side=(max_minor-minor_extent(layer))*0.5;
            for &id in layer{
                let (major,minor)=dims(&id);
                local.push((id,start+(widest-major)*0.5,side));
                side+=minor_gap.max(minor+44.);
            }
            end=start+widest;
            start+=major_gap.max(widest+72.);
        }
        let positions=local.into_iter().map(|(id,major,minor)|{
            let major=if reverse{end-major-dims(&id).0}else{major};
            if vertical{(id,minor,major)}else{(id,major,minor)}
        }).collect();
        components.push(Component{positions,width:if vertical{max_minor}else{end},height:if vertical{end}else{max_minor}});
    }
    // Keep independent components separate, but do not stretch all of them
    // into one giant column or make stories cross the empty atlas area.
    let row_limit=components.iter().map(|c|c.width).fold(1250.,f64::max);
    let mut x=0.;let mut y=0.;let mut row_height=0.;let mut result=HashMap::new();
    for component in components{
        if x>0.&&x+component.width>row_limit{x=0.;y+=row_height+84.;row_height=0.;}
        for (id,px,py) in component.positions{
            result.insert(id,(options.start_x+x+px,options.start_y+y+py));
        }
        x+=component.width+84.;row_height=f64::max(row_height,component.height);
    }
    if result.values().any(|&(x,y)|!x.is_finite()||!y.is_finite()){return HashMap::new();}
    result
}

// ---- Проверка схемы ---------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Success,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Info => "info",
            Level::Warning => "warning",
            Level::Success => "success",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub level: Level,
    pub message: String,
    /// Optional source of this diagnostic, independent of the authored
    /// wording. This is report metadata, not a stored project field.
    pub card_id: Option<i64>,
    pub presentation:Option<crate::error::DiagnosticPresentation>,
}

impl PartialEq for Finding{
    fn eq(&self,other:&Self)->bool{self.level==other.level&&self.message==other.message&&self.card_id==other.card_id}
}
impl Eq for Finding{}
use crate::error::{DiagnosticArg as A,DiagnosticCode as C,DiagnosticPresentation as P,ValidationMessage as M};
fn finding(level: Level, message: M) -> Finding {
    Finding { level, message:message.to_string(), card_id:None,presentation:message.presentation().cloned() }
}
fn card_finding(card_id:i64,level:Level,message:M)->Finding{
    Finding {card_id:Some(card_id),..finding(level,message)}
}
fn generated(code:C)->A{A::Catalog(Box::new(P{code,args:vec![]}))}
/// An authored title that happens to equal a system label remains authored.
fn title_arg(card:&BoardCard,fallback_kind:&str)->A{
    if !card.title.is_empty(){return A::Literal(card.title.clone());}
    generated(match fallback_kind{
        "scene"=>C::CoreNodeTypeScene,"dialogue"=>C::CoreNodeTypeDialogue,"line"=>C::CoreNodeTypeLine,
        "choice"=>C::CoreNodeTypeChoice,"condition"=>C::CoreNodeTypeCondition,"instruction"=>C::CoreNodeTypeAction,
        "jump"=>C::CoreNodeTypeTransition,"hub"=>C::CoreNodeTypeHub,"ending"=>C::CoreNodeTypeEnding,
        _=>C::CoreNode
    })
}
fn missing_branch_arg(missing_true:bool,missing_false:bool)->A{
    let mut parts=Vec::new();
    if missing_true {parts.push(generated(C::CoreConditionYes));}
    if missing_true&&missing_false {parts.push(generated(C::CoreQuotedAndSeparator));}
    if missing_false {parts.push(generated(C::CoreConditionNo));}
    A::Join(parts,"")
}

fn parse_extra(card: &BoardCard) -> Map<String, Value> {
    let raw = if card.extra_json.is_empty() { "{}" } else { card.extra_json.as_str() };
    match serde_json::from_str::<Value>(raw) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// Находит практичные проблемы графа, не исполняя пользовательские скрипты.
pub fn validate_story_flow(
    cards: &[BoardCard],
    connections: &[BoardConnection],
    variables: &[StoryVariable],
) -> Vec<Finding> {
    // Узлы в исходном порядке (порядок сообщений важен для интерфейса).
    let mut flow: Vec<&BoardCard> = Vec::new();
    let mut flow_ids: HashSet<i64> = HashSet::new();
    for card in cards {
        if is_story_node_type(&card.card_type) && flow_ids.insert(card.id) {
            flow.push(card);
        }
    }
    if flow.is_empty() {
        return vec![finding(
            Level::Info,
            M::localized(C::CoreBoardNoStoryNodes,"На доске пока нет сюжетных узлов. Добавьте сцену, диалог или выбор.".to_string(),vec![]),
        )];
    }

    let edges: Vec<&BoardConnection> = connections
        .iter()
        .filter(|e| flow_ids.contains(&e.source_card_id) && flow_ids.contains(&e.target_card_id))
        .collect();
    let mut outgoing: HashMap<i64, Vec<&BoardConnection>> = flow.iter().map(|c| (c.id, Vec::new())).collect();
    let mut incoming: HashMap<i64, Vec<&BoardConnection>> = flow.iter().map(|c| (c.id, Vec::new())).collect();
    for edge in edges.iter().copied() {
        outgoing.entry(edge.source_card_id).or_default().push(edge);
        incoming.entry(edge.target_card_id).or_default().push(edge);
    }

    let mut findings: Vec<Finding> = Vec::new();
    // Existing atlas references are not story branches. Truly missing endpoints
    // should not disappear silently when the playable subgraph is filtered.
    let all_ids: HashSet<_> = cards.iter().map(|card| card.id).collect();
    for edge in connections {
        if (flow_ids.contains(&edge.source_card_id) && !all_ids.contains(&edge.target_card_id))
            || (flow_ids.contains(&edge.target_card_id) && !all_ids.contains(&edge.source_card_id))
        {
            findings.push(finding(Level::Warning, { let __diagnostic_p0=&(edge.id); let __diagnostic_p1=&(edge.source_card_id); let __diagnostic_p2=&(edge.target_card_id); M::localized(C::CoreStoryConnectionMissingCard,format!("Связь #{} ссылается на отсутствующую карточку (#{} → #{}).", __diagnostic_p0, __diagnostic_p1, __diagnostic_p2),vec![("p0",A::Literal(__diagnostic_p0.to_string())), ("p1",A::Literal(__diagnostic_p1.to_string())), ("p2",A::Literal(__diagnostic_p2.to_string()))]) }));
        }
    }
    let roots: Vec<i64> = flow
        .iter()
        .map(|c| c.id)
        .filter(|id| incoming.get(id).map_or(true, |v| v.is_empty()))
        .collect();
    if roots.is_empty() {
        findings.push(finding(
            Level::Warning,
            M::localized(C::CoreNoStartingPoint,"Не найдено начальной точки: у каждого сюжетного узла есть входящая связь.".to_string(),vec![]),
        ));
    }

    for card in &flow {
        let node_type = card.card_type.as_str();
        let default_title = story_node_type(node_type).map_or("Узел", |info| info.title);
        let title = if card.title.is_empty() { default_title } else { card.title.as_str() };
        let title_kind=card.card_type.as_str();
        let node_edges: Vec<&BoardConnection> = outgoing.get(&card.id).cloned().unwrap_or_default();
        let extra = parse_extra(card);

        if is_answer_card(card) {
            if node_edges.len() < 2 {
                findings.push(card_finding(card.id, Level::Warning, M::localized(C::CoreStoryChoiceTwoOutcomes,format!("«{title}»: у выбора должно быть минимум два исхода."),vec![("title",title_arg(card, title_kind))])));
            }
            let unlabeled = node_edges.iter().filter(|e| e.label.trim().is_empty()).count();
            if unlabeled > 0 {
                findings.push(card_finding(card.id, Level::Warning, M::localized(C::CoreStoryUnlabeledOutcomes,format!("«{title}»: {unlabeled} исход(а) без подписи варианта."),vec![("title",title_arg(card, title_kind)), ("unlabeled",A::Literal(unlabeled.to_string()))])));
            }
            let options_value = extra.get("choice_options").cloned().unwrap_or(Value::Null);
            let options = normalize_choice_options(&options_value);
            let labels: HashSet<_> = node_edges.iter().map(|edge| edge.label.trim().to_lowercase()).filter(|label| !label.is_empty()).collect();
            // The original board also allows authors to label connections by hand.
            // Those are real choices even if choice_options was never populated.
            if options.len() < 2 && labels.len() < 2 {
                findings.push(card_finding(card.id, Level::Warning, M::localized(C::CoreStoryChoiceRequiresTwoOptions,format!("«{title}»: добавьте минимум два разных варианта ответа."),vec![("title",title_arg(card, title_kind))])));
            }
            if !options.is_empty() {
                let owned_edges: Vec<BoardConnection> = node_edges.iter().map(|e| (*e).clone()).collect();
                let missing = missing_choice_options(&options_value, &owned_edges);
                if !missing.is_empty() {
                    let shown: Vec<&str> = missing.iter().take(4).map(String::as_str).collect();
                    findings.push(card_finding(card.id, 
                        Level::Warning,
                        { let __diagnostic_p0=&(shown.join(", ")); M::localized(C::CoreStoryChoiceBranchesMissing,format!("«{title}»: не созданы ветки для вариантов: {}.", __diagnostic_p0),vec![("title",title_arg(card, title_kind)), ("p0",A::Literal(__diagnostic_p0.to_string()))]) },
                    ));
                }
            }
        } else if node_type == "condition" {
            let edge_types: Vec<&str> = node_edges
                .iter()
                .map(|e| if e.connection_type.is_empty() { "next" } else { e.connection_type.as_str() })
                .collect();
            let mut missing: Vec<&str> = Vec::new();
            if !edge_types.contains(&"true") {
                missing.push("Да");
            }
            if !edge_types.contains(&"false") {
                missing.push("Нет");
            }
            if !missing.is_empty() {
                findings.push(card_finding(card.id, Level::Warning, { let __diagnostic_p0=&(missing.join("» и «")); M::localized(C::CoreStoryConditionBranchMissing,format!("«{title}»: не настроены ветки «{}».", __diagnostic_p0),vec![("title",title_arg(card, title_kind)), ("p0",missing_branch_arg(!edge_types.contains(&"true"),!edge_types.contains(&"false")))]) }));
            }
            let true_count = edge_types.iter().filter(|t| **t == "true").count();
            let false_count = edge_types.iter().filter(|t| **t == "false").count();
            if true_count > 1 || false_count > 1 {
                findings.push(card_finding(card.id, Level::Warning, M::localized(C::CoreStoryDuplicateConditionBranch,format!("«{title}»: у условия повторяется ветка «Да» или «Нет». Проверьте связи."),vec![("title",title_arg(card, title_kind))])));
            }
            let expression = field_text(&extra, "condition_expression").trim().to_string();
            if expression.is_empty() {
                findings.push(card_finding(card.id, Level::Warning, M::localized(C::CoreStoryConditionMissing,format!("«{title}»: не задано условие проверки."),vec![("title",title_arg(card, title_kind))])));
            } else if !expression_has_balanced_parentheses(&expression) {
                findings.push(card_finding(card.id, Level::Warning, M::localized(C::CoreStoryConditionParentheses,format!("«{title}»: проверьте скобки в условии."),vec![("title",title_arg(card, title_kind))])));
            }
        } else if node_type == "instruction" {
            let instruction = field_text(&extra, "instruction_expression").trim().to_string();
            if instruction.is_empty() {
                findings.push(card_finding(card.id, Level::Info, M::localized(C::CoreStoryActionMissing,format!("«{title}»: не описано действие над состоянием истории."),vec![("title",title_arg(card, title_kind))])));
            } else if !expression_has_balanced_parentheses(&instruction) {
                findings.push(card_finding(card.id, Level::Warning, M::localized(C::CoreStoryActionParentheses,format!("«{title}»: проверьте скобки в действии."),vec![("title",title_arg(card, title_kind))])));
            }
        } else if node_type == "jump" && !node_edges.iter().any(|e| e.connection_type == "jump") {
            findings.push(card_finding(card.id, Level::Warning, M::localized(C::CoreStoryTransitionNeedsLink,format!("«{title}»: переходу нужна связь типа «Переход» с целевым узлом."),vec![("title",title_arg(card, title_kind))])));
        } else if node_type == "ending" && !node_edges.is_empty() {
            findings.push(card_finding(card.id, Level::Warning, M::localized(C::CoreStoryEndingOutgoing,format!("«{title}»: финальный узел имеет исходящие связи. Уберите их или смените тип узла."),vec![("title",title_arg(card, title_kind))])));
        } else if node_type == "hub" && node_edges.is_empty() {
            findings.push(card_finding(card.id, Level::Info, M::localized(C::CoreStoryHubNoOutgoing,format!("«{title}»: хаб пока не имеет исходящих переходов. Подключите к нему продолжения или точки возврата."),vec![("title",title_arg(card, title_kind))])));
        } else if node_type == "line" {
            let mut text = field_text(&extra, "dialogue_text");
            if text.is_empty() {
                text = card.content.clone();
            }
            if text.trim().is_empty() {
                findings.push(card_finding(card.id, Level::Info, M::localized(C::CoreStoryEmptyLine,format!("«{title}»: текст реплики пока пуст."),vec![("title",title_arg(card, title_kind))])));
            }
        } else if node_type == "dialogue" && node_edges.is_empty() {
            let internal=crate::board_fields::BoardFields::read(&card.extra_json)
                .is_ok_and(|fields|!fields.dialogue_lines.is_empty());
            if !internal { findings.push(card_finding(card.id, Level::Info, M::localized(C::CoreStoryEmptyDialogue,format!("«{title}»: диалог пока не содержит связанных реплик или сцен."),vec![("title",title_arg(card, title_kind))]))); }
        }
    }

    // Обход в ширину от всех корней находит недостижимые узлы.
    let mut visited: HashSet<i64> = HashSet::new();
    let mut queue: VecDeque<i64> = roots.iter().copied().collect();
    while let Some(current) = queue.pop_front() {
        if !visited.insert(current) {
            continue;
        }
        if let Some(out) = outgoing.get(&current) {
            for edge in out {
                if !visited.contains(&edge.target_card_id) {
                    queue.push_back(edge.target_card_id);
                }
            }
        }
    }
    for card in &flow {
        if !visited.contains(&card.id) {
            let title = if card.title.is_empty() { "Узел" } else { card.title.as_str() };
            let title_kind="";
            findings.push(card_finding(card.id, Level::Warning, M::localized(C::CoreStoryUnreachableNode,format!("«{title}»: узел не достижим от начальной точки."),vec![("title",title_arg(card, title_kind))])));
        } else if card.card_type != "ending" && outgoing.get(&card.id).is_some_and(|edges| edges.is_empty()) {
            // Atlas references are not playable edges. Match the rehearsal's
            // structural dead-end case, without executing scripts or imposing
            // a single root on a board containing several independent stories.
            let default_title = story_node_type(&card.card_type).map_or("Узел", |info| info.title);
            let title = if card.title.is_empty() { default_title } else { card.title.as_str() };
            let title_kind=card.card_type.as_str();
            findings.push(card_finding(card.id, Level::Warning, { let __diagnostic_p0=&(card.id); M::localized(C::CoreStoryDeadEnd,format!("«{title}» (#{}): тупик — нет исходящих сюжетных связей. Добавьте продолжение или используйте узел «Финал».", __diagnostic_p0),vec![("title",title_arg(card, title_kind)), ("p0",A::Literal(__diagnostic_p0.to_string()))]) }));
        }
    }

    let variable_names: Vec<String> = variables
        .iter()
        .filter(|row| !row.name.trim().is_empty())
        .map(|row| row.name.clone())
        .collect();
    let lowered: HashSet<String> = variable_names.iter().map(|n| n.to_lowercase()).collect();
    if lowered.len() != variable_names.len() {
        findings.push(finding(
            Level::Warning,
            M::localized(C::CoreCaseInsensitiveVariableDuplicates,"В списке переменных есть имена, отличающиеся только регистром. Переименуйте дубликаты.".to_string(),vec![]),
        ));
    }
    const RESERVED: [&str; 15] = [
        "true", "false", "and", "or", "not", "равно", "больше", "меньше", "да", "нет", "истина", "ложь", "и", "или", "не",
    ];
    for card in &flow {
        let node_type = card.card_type.as_str();
        if node_type != "condition" && node_type != "instruction" {
            continue;
        }
        let extra = parse_extra(card);
        let key = if node_type == "condition" { "condition_expression" } else { "instruction_expression" };
        let expression = field_text(&extra, key);
        let unknown: Vec<String> = extract_story_variable_references(&expression)
            .into_iter()
            .filter(|name| {
                let lower = name.to_lowercase();
                !RESERVED.contains(&lower.as_str()) && !lowered.contains(&lower)
            })
            .collect();
        if !unknown.is_empty() {
            let role = if node_type == "condition" { "Условие" } else { "Действие" };
            let title = if card.title.is_empty() { role } else { card.title.as_str() };
            let title_kind=node_type;
            findings.push(card_finding(card.id, Level::Warning, { let __diagnostic_p0=&(unknown.join(", ")); M::localized(C::CoreStoryUnknownVariables,format!("«{title}»: неизвестные переменные: {}.", __diagnostic_p0),vec![("title",title_arg(card, title_kind)), ("p0",A::Literal(__diagnostic_p0.to_string()))]) }));
        }
    }

    if findings.is_empty() {
        findings.push(finding(
            Level::Success,
            { let __diagnostic_p0=&(flow.len()); let __diagnostic_p1=&(edges.len()); M::localized(C::CoreStoryStructureLooksConnected,format!("Схема выглядит связной: {} узлов и {} связей. Проверка не исполняет скрипты, а проверяет структуру.", __diagnostic_p0, __diagnostic_p1),vec![("p0",A::Literal(__diagnostic_p0.to_string())), ("p1",A::Literal(__diagnostic_p1.to_string()))]) },
        ));
    }
    findings
}
