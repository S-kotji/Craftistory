use serde_json::json;
use writer_world_core::{models::{BoardCard,BoardConnection,StoryVariable},story_play::renpy::{compile,EntryMode},error::{DiagnosticArg,DiagnosticCode}};
fn card(id:i64,kind:&str,extra:serde_json::Value)->BoardCard{BoardCard{id,board_id:1,card_type:kind.into(),title:format!("Автор {id}"),extra_json:extra.to_string(),..Default::default()}}
fn edge(id:i64,kind:&str)->BoardConnection{BoardConnection{id,board_id:1,source_card_id:1,target_card_id:2,connection_type:kind.into(),..Default::default()}}
#[test]
fn renpy_uses_actual_typed_expression_and_variable_producers(){
    let cards=[card(1,"condition",json!({"condition_expression":"неизвестно"})),card(2,"ending",json!({}))];
    let edges=[edge(1,"true"),edge(2,"false")];
    let e=compile(1,1,&cards,&edges,&[],EntryMode::Standalone).unwrap_err();
    assert_eq!(e.code,"condition_expression");
    assert_eq!(e.message,"Неизвестная или некорректная переменная «неизвестно»");
    let p=e.presentation.unwrap();
    assert_eq!(p.code,DiagnosticCode::CoreUnknownInvalidVariableN);
    assert_eq!(p.args,vec![("n",DiagnosticArg::Literal("неизвестно".into()))]);
    let variable=StoryVariable{id:9,board_id:1,name:"имя".into(),value_type:"number".into(),initial_value:"作者 {s}".into(),..Default::default()};
    let e=compile(1,1,&cards,&edges,&[variable],EntryMode::Standalone).unwrap_err();
    assert_eq!(e.code,"variable");assert_eq!(e.variable_id,Some(9));
    assert_eq!(e.message,"Некорректное число: 作者 {s}");
    let p=e.presentation.unwrap();assert_eq!(p.code,DiagnosticCode::CoreInvalidNumber);
    assert_eq!(p.args,vec![("s",DiagnosticArg::Literal("作者 {s}".into()))]);
}
