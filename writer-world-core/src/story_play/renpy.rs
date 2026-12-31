//! Text-only, pure Ren'Py prototype. This is NOT a complete project or game.
//! Generated source is closed syntax; authored data is never executable code.
use super::{expr::{self,Scalar,Vars}, PlaySession};
use crate::{board_fields::{BoardFields, KEY},models::{BoardCard,BoardConnection,StoryVariable},story_graph::{is_story_node_type,STORY_CONNECTION_TYPES}};
use serde_json::Value;
use std::collections::{BTreeMap,BTreeSet,VecDeque};

const MAX_SCRIPT_BYTES:usize=64*1024*1024;
const MAX_INPUT_BYTES:usize=64*1024*1024;
const MAX_RECORDS:usize=50_000;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum EntryMode{
    /// For an empty SDK project; replace its demonstration script.
    Standalone,
    /// Namespaced entry only. Caller jumps to the report's entry label.
    ExistingProject,
}
#[derive(Debug,Clone)]
pub struct Diagnostic{
    pub code:&'static str,
    pub board_id:i64,
    pub card_id:Option<i64>,
    pub edge_id:Option<i64>,
    pub variable_id:Option<i64>,
    pub message:String,
    pub presentation:Option<crate::error::DiagnosticPresentation>,
}
impl PartialEq for Diagnostic {
    fn eq(&self,other:&Self)->bool{
        self.code==other.code&&self.board_id==other.board_id&&self.card_id==other.card_id&&
        self.edge_id==other.edge_id&&self.variable_id==other.variable_id&&self.message==other.message
    }
}
impl Eq for Diagnostic{}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct RenpyScript{
    pub text:String,
    pub entry_label:String,
    pub exported_cards:Vec<i64>,
    pub warnings:Vec<Diagnostic>,
}
type Failure=Diagnostic;
type R<T>=Result<T,Failure>;

fn diagnostic(board:i64,card:Option<i64>,code:&'static str,message:impl Into<crate::error::ValidationMessage>)->Diagnostic{
    let message=message.into();
    Diagnostic{code,board_id:board,card_id:card,edge_id:None,variable_id:None,message:message.to_string(),presentation:message.presentation().cloned()}
}
fn card_err(c:&BoardCard,code:&'static str,message:impl Into<crate::error::ValidationMessage>)->Diagnostic{diagnostic(c.board_id,Some(c.id),code,message)}
fn edge_err(c:&BoardCard,e:&BoardConnection,code:&'static str,message:impl Into<crate::error::ValidationMessage>)->Diagnostic{
    Diagnostic{edge_id:Some(e.id),..card_err(c,code,message)}
}
fn signed(id:i64)->String{
    // Do not call abs() on i64::MIN; distinguish sign and include all digits.
    format!("{}{}",if id<0{"m"}else{"p"},id.unsigned_abs())
}
fn prefix(board:i64)->String{format!("ww_b_{}",signed(board))}
fn label(board:i64,id:i64)->String{format!("{}_c_{}",prefix(board),signed(id))}
fn speaker_label(c:&BoardCard,id:u64)->String{format!("{}_sp_{id}",label(c.board_id,c.id))}

pub(super) fn scalar_literal_typed(v:&Scalar)->Result<String,crate::error::ValidationMessage>{
    match v{
        Scalar::Bool(v)=>Ok(if *v{"True"}else{"False"}.into()),
        Scalar::Num(v) if v.is_finite()=>Ok(format!("{v:?}")),
        Scalar::Num(_)=>Err(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreNonFiniteNumber,"Неконечное число",vec![])),
        Scalar::Text(s)=>python_literal(s),
    }
}
/// Python string context (variables/comparisons and static Character name).
/// Not interchangeable with a Ren'Py display string: data values must be exact.
fn python_literal(s:&str)->Result<String,crate::error::ValidationMessage>{
    if s.contains('\0'){return Err(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyNulNotAllowed,"NUL недопустим в сценарии",vec![]));}
    let mut out=String::from("\"");
    for ch in s.chars(){
        match ch {
            '\\'=>out.push_str("\\\\"), '"'=>out.push_str("\\\""),
            '\n'=>out.push_str("\\n"), '\r'=>out.push_str("\\r"), '\t'=>out.push_str("\\t"),
            c if c.is_control()||matches!(c,'\u{2028}'|'\u{2029}')=>out.push_str(&format!("\\u{:04x}",c as u32)),
            c=>out.push(c),
        }
    }
    out.push('"');Ok(out)
}
/// Protect text interpolation, tags and ruby notation before quoting.
fn display_data(s:&str)->Result<String,crate::error::ValidationMessage>{
    let mut out=String::new();
    for ch in s.replace("\r\n","\n").replace('\r',"\n").chars(){
        match ch{
            '['=>out.push_str("[["), '{'=>out.push_str("{{"), '%'=>out.push_str("%%"),
            // Ren'Py 8.6.2 SDK's bundled text.html and real tokenizer use
            // U+3010 【 for ruby markup, not U+3016 〖. Escape the actual
            // opening token; 〖 is already literal (doubling would corrupt it).
            // Revalidate this version-specific spelling before targeting 8.6.3+.
            '【'=>out.push_str("【【"),
            '\n'=>out.push('\n'),
            c if c.is_control()||matches!(c,'\u{2028}'|'\u{2029}')=>return Err(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreUnsupportedTextCodepoint,format!("Неподдерживаемый символ текста U+{:04X}",c as u32),vec![("p0",crate::error::DiagnosticArg::Literal(format!("{:04X}",c as u32)))])),
            c=>out.push(c),
        }
    }
    Ok(out)
}
fn say_literal(s:&str)->Result<String,crate::error::ValidationMessage>{
    let mut out=String::from("\"");
    // Ren'Py collapses adjacent spaces. Escape spaces at start/end or in a
    // repeated run so the author's text is retained without introducing code.
    let protected=display_data(s)?;
    let mut chars=protected.chars().peekable();
    let mut at_start=true;let mut previous_space=false;
    while let Some(c)=chars.next(){
        match c{
            '\\'=>out.push_str("\\\\"), '"'=>out.push_str("\\\""), '\n'=>out.push_str("\\n"),
            ' ' if at_start||previous_space||chars.peek().is_none()||chars.peek()==Some(&'\n')=>out.push_str("\\ "),
            c=>out.push(c),
        }
        at_start=c=='\n';previous_space=c==' ';
    }
    out.push('"');Ok(out)
}
fn card_text(c:&BoardCard,s:&str)->R<String>{say_literal(s).map_err(|m|card_err(c,"display_text",m))}
fn character_definition(c:&BoardCard,id:u64,name:&str)->R<String>{
    // Static name; no dynamic Character expression. Reject unsupported
    // whitespace/control in names rather than change speaker identity.
    if name.trim().is_empty()||name.chars().any(|c|matches!(c,'\n'|'\r'|'\t')){
        return Err(card_err(c,"speaker_name",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreParticipantNameEmptyOrMultiline, "У участника пустое или многострочное имя", vec![])));
    }
    let protected=display_data(name).and_then(|v|python_literal(&v)).map_err(|m|card_err(c,"speaker_name",m))?;
    Ok(format!("define {} = Character({protected})",speaker_label(c,id)))
}

#[derive(Default)]
struct CompiledNode{lines:Vec<String>,targets:Vec<i64>,interactive:bool}
impl CompiledNode{
    fn emit_say(&mut self,c:&BoardCard,speaker:Option<&str>,text:&str)->R<()>{
        if text.is_empty(){return Ok(());}
        let text=card_text(c,text)?;
        self.lines.push(format!("    {}{}",speaker.map(|s|format!("{s} ")).unwrap_or_default(),text));self.interactive=true;Ok(())
    }
    fn jump(&mut self,c:&BoardCard,target:i64){self.lines.push(format!("    jump {}",label(c.board_id,target)));self.targets.push(target);}
}

fn field<'a>(c:&BoardCard,data:&'a Value,k:&str)->R<&'a str>{
    match data.get(k){None|Some(Value::Null)=>Ok(""),Some(Value::String(s))=>Ok(s),_=>Err(card_err(c,"field_type",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyTextFieldExpected, format!("Поле {k}: ожидался текст"), vec![("k", crate::error::DiagnosticArg::Literal(k.to_string()))])))}
}
fn read_extra(c:&BoardCard)->R<Value>{
    if c.extra_json.trim().is_empty(){return Ok(serde_json::json!({}));}
    let v:Value=serde_json::from_str(&c.extra_json).map_err(|_|card_err(c,"extra_json",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardExtraDataDamaged, "Дополнительные данные карточки повреждены", vec![])))?;
    if v.is_object(){Ok(v)}else{Err(card_err(c,"extra_json",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardExtraNotObject, "Дополнительные данные не являются объектом", vec![])))}
}
fn metadata(c:&BoardCard,k:&str,warnings:&mut Vec<Diagnostic>){
    warnings.push(card_err(c,"metadata",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyFieldNotNarrativeText, format!("Поле {k} остаётся в проекте и не воспроизводится как текст новеллы."), vec![("k", crate::error::DiagnosticArg::Literal(k.to_string()))])));
}

/// Builds a deterministic, bounded single-board script from a caller-owned
/// immutable snapshot. No DB reads, writing, spawning tools, or reading images.
/// Unsupported route/condition/action is a hard error, with source ID.
/// Warnings explicitly describe intentionally excluded authoring data.
pub fn compile(board:i64,start:i64,cards:&[BoardCard],edges:&[BoardConnection],variables:&[StoryVariable],mode:EntryMode)->Result<RenpyScript,Diagnostic>{
    if cards.len().saturating_add(edges.len()).saturating_add(variables.len())>MAX_RECORDS{return Err(diagnostic(board,None,"record_limit",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyExportRecordLimit, "Лимит экспорта: 50000 записей", vec![])));}
    let input_bytes=cards.iter().fold(0usize,|sum,c|sum.saturating_add(c.title.len()).saturating_add(c.content.len()).saturating_add(c.extra_json.len()))
        .saturating_add(edges.iter().fold(0usize,|sum,e|sum.saturating_add(e.label.len()).saturating_add(e.connection_type.len())))
        .saturating_add(variables.iter().fold(0usize,|sum,v|sum.saturating_add(v.name.len()).saturating_add(v.initial_value.len()).saturating_add(v.value_type.len())));
    if input_bytes>MAX_INPUT_BYTES{return Err(diagnostic(board,None,"input_limit",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyInputLimit, "Лимит входного текста: 64 МиБ", vec![])));}
    let mut by_id=BTreeMap::new();
    for c in cards.iter().filter(|c|c.board_id==board){
        if by_id.insert(c.id,c).is_some(){return Err(card_err(c,"duplicate_card",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDuplicateCardId, "Повторяется ID карточки", vec![])));}
    }
    if !by_id.get(&start).is_some_and(|c|is_story_node_type(&c.card_type)){
        return Err(diagnostic(board,Some(start),"start",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreChooseStartStoryCard, "Выберите сюжетную карточку для начала", vec![])));
    }
    let mut outgoing:BTreeMap<i64,Vec<&BoardConnection>>=BTreeMap::new();let mut edge_ids=BTreeSet::new();
    for e in edges.iter().filter(|e|e.board_id==board) {
        if !edge_ids.insert(e.id){return Err(Diagnostic{edge_id:Some(e.id),..diagnostic(board,None,"duplicate_edge",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDuplicateConnectionId, "Повторяется ID связи", vec![]))});}
        outgoing.entry(e.source_card_id).or_default().push(e);
    }

    // Reuse the rehearsal ordering/effective labels, including appended
    // legacy options. We independently validate every reachable route.
    let board_cards:Vec<_>=by_id.values().map(|c|(**c).clone()).collect();
    let play=PlaySession::new_diagnostic(&board_cards,edges,variables,start).map_err(|m|diagnostic(board,Some(start),"graph",m))?;
    let mut vars=Vars::new();let mut names=BTreeMap::new();let mut defaults=BTreeMap::new();let mut var_ids=BTreeSet::new();
    for v in variables.iter().filter(|v|v.board_id==board){
        let err=|m:crate::error::ValidationMessage|Diagnostic{variable_id:Some(v.id),..diagnostic(board,None,"variable",m)};
        let name=v.name.trim().to_lowercase();
        if !var_ids.insert(v.id){return Err(err(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDuplicateVariableId,"Повторяется ID переменной",vec![])));}
        if !expr::valid_name(&name)||names.contains_key(&name){return Err(err(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyInvalidDuplicateVariable,format!("Недопустимое или повторное имя переменной «{}»",v.name),vec![("p0",crate::error::DiagnosticArg::Literal(v.name.clone()))])));}
        let scalar=Scalar::initial_diagnostic(&v.value_type,&v.initial_value).map_err(|m|err(m.into()))?;
        let id=format!("{}_var_{}",prefix(board),signed(v.id));
        defaults.insert(v.id,format!("default {id} = {}",scalar_literal_typed(&scalar).map_err(err)?));
        names.insert(name.clone(),id);vars.insert(name,scalar);
    }
    let mut nodes:BTreeMap<i64,CompiledNode>=BTreeMap::new();let mut queue=VecDeque::from([start]);let mut seen=BTreeSet::from([start]);let mut definitions=BTreeMap::new();let mut warnings=Vec::new();
    let mut generated=0usize;
    while let Some(id)=queue.pop_front(){
        let c=by_id[&id];
        let raw=read_extra(c)?;
        if c.card_type=="jump"&&raw.get("choice_jump").is_some_and(|v|!v.is_null()&&!v.is_boolean()){return Err(card_err(c,"choice_data",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyChoiceJumpBoolean, "choice_jump: ожидалось логическое значение", vec![])));}
        let fields=BoardFields::read(&c.extra_json).map_err(|e|card_err(c,"typed_fields",e.0))?;
        if raw.get(KEY).is_some(){
            if fields.dialogue_left.iter().chain(&fields.dialogue_right).any(|p|!p.object.image_path.is_empty())||
                fields.scene_participants.iter().any(|p|!p.object.image_path.is_empty())||
                [&fields.scene_image,&fields.condition_context,&fields.transition_from,&fields.transition_to,&fields.hub_context,&fields.portrait,&fields.location_image].into_iter().flatten().any(|s|!s.image_path.is_empty()){
                warnings.push(card_err(c,"images_excluded",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyImagesNotIncluded, "Изображения не входят в текстовый .rpy. Исходные материалы не изменены.", vec![])));
            }
            if fields.scene_image.is_some()||!fields.scene_participants.is_empty()||fields.condition_context.is_some()||fields.transition_from.is_some()||fields.transition_to.is_some()||fields.hub_context.is_some()||fields.portrait.is_some()||fields.location_image.is_some()||fields.page_text.is_some(){
                metadata(c,KEY,&mut warnings);
            }
            if (!fields.dialogue_left.is_empty()||!fields.dialogue_right.is_empty()||!fields.dialogue_lines.is_empty())&&c.card_type!="dialogue"{
                return Err(card_err(c,"incompatible_dialogue",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyTypedLinesWrongCard, "Типизированные реплики находятся не в карточке Диалог", vec![])));
            }
        }
        // Every additional authored field is either used below or explicitly
        // recorded as authoring metadata remaining in the source.
        let consumed:&[&str]=match c.card_type.as_str(){
            "dialogue"=>&[KEY],
            "scene"=>&[KEY,"scene_summary"],
            "line"=>&[KEY,"speaker","dialogue_text"],
            "choice"=>&[KEY,"choice_prompt","choice_options",crate::story_graph::ANSWER_TAIL_KEY],
            "condition"=>&[KEY,"condition_expression"],
            "instruction"=>&[KEY,"instruction_expression"],
            "jump"=>&[KEY,"choice_jump","choice_options",crate::story_graph::ANSWER_TAIL_KEY],
            "ending"=>&[KEY,"ending_result"],
            _=>&[KEY],
        };
        for (k,v) in raw.as_object().unwrap(){
            if !consumed.contains(&k.as_str())&&!v.is_null()&&v.as_str()!=Some("")&&v.as_array().map_or(true,|a|!a.is_empty())&&v.as_object().map_or(true,|m|!m.is_empty()){metadata(c,k,&mut warnings);}
        }
        if c.linked_object_id.is_some(){warnings.push(card_err(c,"world_link",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyLinkedWorldNotAutoLoaded, "Связанный объект Мира не загружается в сценарий автоматически.", vec![])));}
        let mut node=CompiledNode::default();
        match c.card_type.as_str(){
            "dialogue"=>{
                let participants:Vec<_>=fields.dialogue_left.iter().chain(&fields.dialogue_right).collect();
                for p in &participants {
                    let key=(c.id,p.id);let def=character_definition(c,p.id,&p.object.name)?;
                    definitions.insert(key,def);
                    if !p.object.description.is_empty()||!p.object.short_description.is_empty()||!p.object.extra.as_object().is_some_and(|m|m.is_empty()){metadata(c,"описание участника",&mut warnings);}
                }
                if !fields.dialogue_lines.is_empty(){
                    for l in &fields.dialogue_lines{node.emit_say(c,Some(&speaker_label(c,l.speaker_id)),&l.text)?;}
                    if !c.content.is_empty(){metadata(c,"content (прежний текст диалога)",&mut warnings);}
                }else if !c.content.is_empty(){
                    warnings.push(card_err(c,"legacy_dialogue",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyLegacyDialogueNarration, "Текст старого диалога экспортируется как повествование, без предположений о говорящем.", vec![])));
                    node.emit_say(c,None,&c.content)?;
                }else if !participants.is_empty(){
                    warnings.push(card_err(c,"empty_dialogue",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyParticipantsNoLines, "У диалога есть участники, но нет реплик; только переход.", vec![])));
                }
            },
            "line"=>{
                let name=field(c,&raw,"speaker")?;
                let line=field(c,&raw,"dialogue_text")?;
                if !name.trim().is_empty(){
                    definitions.insert((c.id,0),character_definition(c,0,name)?);
                    node.emit_say(c,Some(&speaker_label(c,0)),if line.is_empty(){&c.content}else{line})?;
                }else{node.emit_say(c,None,if line.is_empty(){&c.content}else{line})?;}
                if !line.is_empty()&&!c.content.is_empty()&&line!=c.content{metadata(c,"content (прежний текст реплики)",&mut warnings);}
            },
            "scene"|"ending"=>{
                let k=if c.card_type=="scene"{"scene_summary"}else{"ending_result"};
                let primary=field(c,&raw,k)?;
                node.emit_say(c,None,primary)?;
                if c.content!=primary{node.emit_say(c,None,&c.content)?;}
            },
            "choice"=>{},
            "instruction"|"condition"|"jump"|"hub"=>{
                if !c.content.is_empty(){metadata(c,"content",&mut warnings);}
            },
            _=>return Err(card_err(c,"unsupported_type",{ let __diagnostic_p0 = &(c.card_type); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreUnsupportedNamedType, format!("Тип «{}» не поддержан", __diagnostic_p0), vec![("p0", crate::error::DiagnosticArg::Literal(__diagnostic_p0.to_string()))]) })),
        }

        let all=outgoing.get(&id).map(Vec::as_slice).unwrap_or_default();
        if c.card_type=="ending"{
            if !all.is_empty(){warnings.push(card_err(c,"ending_outgoing",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyEndingOutgoingIgnored, "Исходящие связи финала не исполняются.", vec![])));}
            node.lines.push("    return".into());
        }else{
            for e in all{
                if !STORY_CONNECTION_TYPES.iter().any(|(k,_)|*k==e.connection_type.as_str()){
                    return Err(edge_err(c,e,"edge_type",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreUnknownStoryConnectionType, "Неизвестный тип сюжетной связи", vec![])));
                }
                if !by_id.get(&e.target_card_id).is_some_and(|target|is_story_node_type(&target.card_type)){
                    return Err(edge_err(c,e,"unsupported_target",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyConnectionMissingOrNonstory, "Связь ведёт к отсутствующей или несюжетной карточке", vec![])));
                }
            }
            let route=&play.nodes[&id];
            let exits=&route.exits;
            if exits.is_empty(){return Err(card_err(c,"dead_end",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyContinuationMissing, "Нет продолжения: соедините карточку или используйте Финал.", vec![])));}
            if c.card_type=="condition"{
                for kind in ["true","false"]{
                    if exits.iter().filter(|e|e.kind==kind).count()!=1{return Err(card_err(c,"condition_routes",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyExactlyOneBranch, format!("Нужна ровно одна ветка {kind}"), vec![("kind", crate::error::DiagnosticArg::Literal(kind.to_string()))])));}
                }
                if exits.len()!=2{return Err(card_err(c,"condition_routes",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyConditionOnlyYesNo, "Условие должно иметь только две ветки Да/Нет", vec![])));}
                let expression=expr::renpy_condition(field(c,&raw,"condition_expression")?,&vars,&names)
                    .map_err(|m|card_err(c,"condition_expression",m))?;
                let yes=exits.iter().find(|e|e.kind=="true").unwrap().choice.target_id;
                let no=exits.iter().find(|e|e.kind=="false").unwrap().choice.target_id;
                node.lines.extend([format!("    if {expression}:"),format!("        jump {}",label(board,yes)),"    else:".into(),format!("        jump {}",label(board,no))]);
                node.targets.extend([yes,no]);
            }else{
                if c.card_type=="instruction"{
                    let assignment=expr::renpy_assignment(field(c,&raw,"instruction_expression")?,&vars,&names).map_err(|m|card_err(c,"instruction_expression",m))?;
                    node.lines.push(format!("    $ {assignment}"));
                }
                let answer_card=matches!(route.kind.as_str(),"choice"|"jump-with-choices");
                if route.kind=="jump"&&(exits.len()!=1||exits[0].kind!="jump"){return Err(card_err(c,"jump_route",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyNormalTransitionSingleLink, "Обычный переход требует одну связь типа Переход", vec![])));}
                if route.kind=="jump-with-choices"&&exits.iter().any(|e|!matches!(e.kind.as_str(),"jump"|"choice")){
                    return Err(card_err(c,"jump_route",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyChoiceTransitionConnectionTypes, "Переход с выбором принимает только связи Переход/Выбор", vec![])));
                }
                if answer_card||exits.len()>1{
                    if !answer_card{warnings.push(card_err(c,"implicit_menu",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyOutgoingLinksMenu, "Несколько исходящих связей экспортированы как меню, как в репетиции доски.", vec![])));}
                    let mut keys=BTreeSet::new();
                    for e in exits{
                        if e.choice.label.trim().is_empty()||!keys.insert(e.choice.label.trim().to_lowercase()){
                            return Err(card_err(c,"choice_label",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyEmptyAmbiguousOptionLabel, "Пустая или неоднозначная подпись варианта", vec![])));
                        }
                    }
                    if answer_card&&route.options.iter().chain(&route.appended).any(|o|!keys.contains(&o.trim().to_lowercase())){
                        return Err(card_err(c,"unlinked_choice",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyOptionNoTransition, "Объявленный вариант выбора не имеет перехода", vec![])));
                    }
                    // If the supplied arrays are malformed, normalize_choice_options
                    // may drop entries. Do not silently drop authored choices.
                    for k in ["choice_options",crate::story_graph::ANSWER_TAIL_KEY]{
                        if let Some(v)=raw.get(k){if !v.is_null(){
                            if let Some(a)=v.as_array(){
                                if a.iter().any(|x|!x.as_str().is_some_and(|s|!s.trim().is_empty())){
                                    return Err(card_err(c,"choice_data",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyUnknownOption, format!("{k}: присутствует пустой/неизвестный вариант"), vec![("k", crate::error::DiagnosticArg::Literal(k.to_string()))])));
                                }
                                let set:BTreeSet<_>=a.iter().map(|x|x.as_str().unwrap().trim().to_lowercase()).collect();
                                if set.len()!=a.len(){return Err(card_err(c,"choice_data",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyDuplicateOptions, format!("{k}: повторяются варианты"), vec![("k", crate::error::DiagnosticArg::Literal(k.to_string()))])));}
                            }else if v.is_string(){
                                // Legacy multiline format deliberately has the
                                // same normalization rules as story playback.
                                warnings.push(card_err(c,"legacy_choices",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyLegacyChoiceNormalized, format!("{k}: прежний текстовый список нормализован как при репетиции."), vec![("k", crate::error::DiagnosticArg::Literal(k.to_string()))])));
                            }else{return Err(card_err(c,"choice_data",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyChoiceListExpected, format!("{k}: ожидался список вариантов"), vec![("k", crate::error::DiagnosticArg::Literal(k.to_string()))])));}
                        }}
                    }
                    node.lines.push("    menu:".into());
                    if c.card_type=="choice"{
                        let p=field(c,&raw,"choice_prompt")?;
                        let prompt=if p.is_empty(){&c.content}else{p};
                        if !prompt.is_empty(){node.lines.push(format!("        {}",card_text(c,prompt)?));}
                        if !p.is_empty()&&!c.content.is_empty()&&p!=c.content{metadata(c,"content",&mut warnings);}
                    }
                    for e in exits {
                        node.lines.push(format!("        {}:",card_text(c,&e.choice.label)?));
                        node.lines.push(format!("            jump {}",label(board,e.choice.target_id)));
                        node.targets.push(e.choice.target_id);
                    }
                    node.interactive=true;
                }else{node.jump(c,exits[0].choice.target_id);}
            }
        }
        generated=generated.saturating_add(node.lines.iter().map(|s|s.len()+1).sum());
        if generated>MAX_SCRIPT_BYTES{return Err(card_err(c,"output_limit",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyScriptLimit, "Лимит сценария 64 МиБ", vec![])));}
        for target in &node.targets {if seen.insert(*target){queue.push_back(*target);}}
        nodes.insert(id,node);
    }

    // Reject potential loops with no visible interaction: Ren'Py could
    // otherwise run labels indefinitely without returning control to player.
    let mut indegree:BTreeMap<i64,usize>=nodes.iter().filter(|(_,n)|!n.interactive).map(|(i,_)|(*i,0)).collect();
    for (i,n) in &nodes{if indegree.contains_key(i){for t in &n.targets{if let Some(d)=indegree.get_mut(t){*d+=1;}}}}
    let mut ready:VecDeque<i64>=indegree.iter().filter(|(_,d)|**d==0).map(|(i,_)|*i).collect();
    let mut visited=0;
    while let Some(i)=ready.pop_front(){visited+=1;for t in &nodes[&i].targets{if let Some(d)=indegree.get_mut(t){*d-=1;if *d==0{ready.push_back(*t);}}}}
    if visited!=indegree.len(){
        let blocked=*indegree.iter().find(|(_,d)|**d>0).unwrap().0;
        return Err(card_err(by_id[&blocked],"automatic_loop",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyNoninteractiveLoop, "Возможен цикл без диалога/выбора: он может зависнуть. Добавьте интерактивный шаг.", vec![])));
    }
    for (id,c) in &by_id{if !seen.contains(id){
        warnings.push(card_err(c,if is_story_node_type(&c.card_type){"unreachable"}else{"atlas_excluded"},crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyCardUnreachable, "Карточка не входит в достижимый сюжет выбранного старта.", vec![])));
    }}
    for e in edges.iter().filter(|e|e.board_id==board&&!by_id.contains_key(&e.source_card_id)){
        warnings.push(Diagnostic{edge_id:Some(e.id),..diagnostic(board,Some(e.source_card_id),"orphan_edge",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyConnectionNoSource, "Связь без исходной карточки не входит в сюжет.", vec![]))});
    }
    if !seen.iter().any(|id|by_id[id].card_type=="ending"){
        warnings.push(diagnostic(board,None,"no_ending",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyNoReachableEnding, "Нет достижимого финала. Возможен бесконечный интерактивный сюжет.", vec![])));
    }
    let entry=format!("{}_entry",prefix(board));
    let mut text=String::from("# Generated by WorldWriter. Text-only narrative script.\n");
    if mode==EntryMode::Standalone{text.push_str(&format!("label start:\n    jump {entry}\n\n"));}
    for d in definitions.values().chain(defaults.values()){text.push_str(d);text.push('\n');}
    text.push_str(&format!("\nlabel {entry}:\n    jump {}\n",label(board,start)));
    for (id,node) in &nodes{
        text.push_str(&format!("\nlabel {}:\n",label(board,*id)));
        for l in &node.lines {text.push_str(l);text.push('\n');}
        if text.len()>MAX_SCRIPT_BYTES{return Err(diagnostic(board,Some(*id),"output_limit",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRenpyScriptLimit, "Лимит сценария 64 МиБ", vec![])));}
    }
    Ok(RenpyScript{text,entry_label:entry,exported_cards:nodes.keys().copied().collect(),warnings})
}

/// Snapshot only the requested board from the open database. A read
/// transaction makes cards/edges/variables consistent; it is closed before
/// the potentially longer pure compilation. Pending UI drafts must be saved
/// by the caller using the normal save flow before invoking this function.
pub fn compile_saved_board(db:&crate::ProjectDatabase,board:i64,start:i64,mode:EntryMode)->Result<RenpyScript,Diagnostic>{
    let error=|e:crate::Error|diagnostic(board,None,"snapshot",crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreBoardReadFailed, format!("Не удалось прочитать доску: {e}"), vec![("e", e.as_arg())]));
    let tx=db.connection().unchecked_transaction().map_err(|e|error(e.into()))?;
    let cards=db.list_board_cards(board).map_err(error)?;
    let edges=db.list_board_connections(board).map_err(error)?;
    let vars=db.list_story_variables(board).map_err(error)?;
    tx.commit().map_err(|e|error(e.into()))?;
    compile(board,start,&cards,&edges,&vars,mode)
}
