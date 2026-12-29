use serde_json::{json,Value};
use writer_world_core::{board_fields::{BoardFields,Participant,DialogueLine,WorldSnapshot},models::*,story_play::{renpy::{compile,compile_saved_board,EntryMode},PlaySession,PlayStatus},ProjectDatabase};
fn c(id:i64,kind:&str,data:Value)->BoardCard{BoardCard{id,board_id:1,card_type:kind.into(),title:format!("Узел {id}"),extra_json:data.to_string(),..Default::default()}}
fn edge(id:i64,src:i64,dst:i64,k:&str,text:&str)->BoardConnection{BoardConnection{id,board_id:1,source_card_id:src,target_card_id:dst,connection_type:k.into(),label:text.into(),..Default::default()}}
fn var(id:i64,name:&str,k:&str,val:&str)->StoryVariable{StoryVariable{id,board_id:1,name:name.into(),value_type:k.into(),initial_value:val.into(),..Default::default()}}
#[test]
fn typed_dialogue_same_names_distinct_ids_and_all_branches(){
    let mut first=c(1,"dialogue",json!({}));
    let object=WorldSnapshot{kind:"character".into(),name:"Мира".into(),image_path:"test_assets/private.png".into(),..Default::default()};
    let data=BoardFields{
        dialogue_left:vec![Participant{id:1,object:object.clone()}],
        dialogue_right:vec![Participant{id:u64::MAX,object:object.clone()}],
        dialogue_lines:vec![DialogueLine{speaker_id:1,text:"Первый".into()},DialogueLine{speaker_id:u64::MAX,text:"Второй".into()},DialogueLine{speaker_id:1,text:"Первый".into()}],
        ..Default::default()
    };
    first.extra_json=data.write("{}").unwrap();
    let mut cards=vec![first,c(2,"choice",json!({"choice_prompt":"Как войти?", "choice_options":"С ключом\nБез ключа\nНазад"})),
        c(3,"instruction",json!({"instruction_expression":"ключ = да"})),c(4,"hub",json!({})),c(5,"condition",json!({"condition_expression":"ключ == true and (not тревога)"})),
        c(6,"ending",json!({"ending_result":"Внутри"})),c(7,"ending",json!({"ending_result":"Закрыто"})),c(8,"jump",json!({})),c(9,"page",json!({})),c(10,"scene",json!({}))];
    let edges=vec![edge(1,1,2,"next",""),edge(2,2,4,"choice","Без ключа"),edge(3,2,3,"choice","С ключом"),edge(4,2,8,"choice","Назад"),
        edge(5,3,4,"next",""),edge(6,4,5,"next",""),edge(7,5,6,"true",""),edge(8,5,7,"false",""),edge(9,8,1,"jump",""),
        edge(10,6,9,"next","legacy")];
    let vars=vec![var(1,"Ключ","boolean","0"),var(2,"тревога","boolean","ложь")];
    let original=(cards.clone(),edges.clone(),vars.clone());
    let compiled=compile(1,1,&cards,&edges,&vars,EntryMode::Standalone).unwrap();
    let s=&compiled.text;
    assert!(s.contains("label start:")&&s.contains("default ww_b_p1_var_p1 = False"));
    assert!(s.contains("define ww_b_p1_c_p1_sp_1 = Character(\"Мира\")"));
    assert!(s.contains("define ww_b_p1_c_p1_sp_18446744073709551615 = Character(\"Мира\")"));
    assert_eq!(s.matches("    ww_b_p1_c_p1_sp_1 \"Первый\"").count(),2);
    assert!(s.find("\"С ключом\":").unwrap()<s.find("\"Без ключа\":").unwrap());
    assert!(s.contains("$ ww_b_p1_var_p1 = True"));
    assert!(s.contains("if ww_b_p1_var_p1 == True and ( not ww_b_p1_var_p2 ):"));
    assert!(s.contains("label ww_b_p1_c_p8:\n    jump ww_b_p1_c_p1"));
    assert!(s.contains("label ww_b_p1_c_p6:\n    \"Внутри\"\n    return"));
    assert!(!s.contains("test_assets"));assert!(!s.contains("private.png"));
    assert_eq!(compiled.exported_cards,(1..=8).collect::<Vec<_>>());
    for code in ["images_excluded","ending_outgoing","atlas_excluded","unreachable"]{assert!(compiled.warnings.iter().any(|d|d.code==code),"{code}");}
    assert_eq!(original,(cards.clone(),edges.clone(),vars.clone()));
    let mut play=PlaySession::new(&cards,&edges,&vars,1).unwrap();
    for e in [1,3,5,6,7]{play.advance(e).unwrap();}
    assert_eq!(play.frame().status,PlayStatus::Ending);assert_eq!(play.frame().card_id,6);
    play.restart();for e in [1,2,6,8]{play.advance(e).unwrap();}assert_eq!(play.frame().card_id,7);
    // Title edits on a non-fallback-label card do not change output identifiers.
    cards[0].title="Переназван".into();
    let merged=compile(1,1,&cards,&edges,&vars,EntryMode::ExistingProject).unwrap();
    assert!(!merged.text.contains("label start:"));assert_eq!(merged.entry_label,"ww_b_p1_entry");
    assert!(merged.text.contains("label ww_b_p1_c_p1:"));
}
#[test]
fn literal_text_and_hostile_expression_are_not_script(){
    let mut card=c(i64::MIN,"line",json!({"speaker":"[speaker] {a=jump:x}", "dialogue_text":"Привет \"\n$ import os\n[bad()] {a=jump:x} 100% 〖x〗 【x|y】 \\"}));
    let end=c(i64::MAX,"ending",json!({"ending_result":"Конец"}));
    let edges=[edge(1,i64::MIN,i64::MAX,"next","")];
    let out=compile(1,i64::MIN,&[card.clone(),end.clone()],&edges,&[],EntryMode::Standalone).unwrap();
    assert!(out.text.contains("label ww_b_p1_c_m9223372036854775808"));
    assert!(out.text.contains("label ww_b_p1_c_p9223372036854775807"));
    assert!(out.text.contains("[[speaker] {{a=jump:x}"));
    assert!(out.text.contains("\\n$ import os\\n[[bad()] {{a=jump:x} 100%% 〖x〗 【【x|y】"));
    assert!(!out.text.lines().any(|l|l.trim()=="$ import os"));
    card.card_type="condition".into();
    card.extra_json=json!({"condition_expression":"__import__(\"os\")"}).to_string();
    let edges=[edge(1,i64::MIN,i64::MAX,"true",""),edge(2,i64::MIN,i64::MAX,"false","")];
    assert_eq!(compile(1,i64::MIN,&[card,end],&edges,&[],EntryMode::Standalone).unwrap_err().code,"condition_expression");
}
#[test]
fn diagnostics_prevent_ambiguous_routes_and_auto_loops(){
    let a=c(1,"hub",json!({}));let b=c(2,"jump",json!({}));let end=c(3,"ending",json!({}));let atlas=c(4,"page",json!({}));
    let build=|cards:&[BoardCard],edges:&[BoardConnection]|compile(1,1,cards,edges,&[],EntryMode::Standalone);
    let loop_edges=[edge(1,1,2,"next",""),edge(2,2,1,"jump","")];
    assert_eq!(build(&[a.clone(),b],&loop_edges).unwrap_err().code,"automatic_loop");
    let e=build(&[a.clone(),atlas],&[edge(77,1,4,"next","")]).unwrap_err();assert_eq!(e.code,"unsupported_target");assert_eq!(e.edge_id,Some(77));
    assert_eq!(build(&[a],&[]).unwrap_err().code,"dead_end");
    let choice=c(1,"choice",json!({"choice_options":["Один", "Два"]}));
    assert_eq!(build(&[choice.clone(),end.clone()],&[edge(3,1,3,"choice","Один")]).unwrap_err().code,"unlinked_choice");
    assert_eq!(build(&[choice,end.clone()],&[edge(3,1,3,"choice","Один"),edge(4,1,3,"choice","один")]).unwrap_err().code,"choice_label");
    let condition=c(1,"condition",json!({"condition_expression":"true"}));
    assert_eq!(build(&[condition,end],&[edge(3,1,3,"true","")]).unwrap_err().code,"condition_routes");
}
#[test]
fn assignment_type_and_no_arithmetic_are_explicit(){
    let mut action=c(1,"instruction",json!({"instruction_expression":"счет = 1,5"}));let end=c(2,"ending",json!({}));
    let edges=[edge(1,1,2,"next","")];let vars=[var(5,"Счет","number","0")];
    let export=|a:&BoardCard|compile(1,1,&[a.clone(),end.clone()],&edges,&vars,EntryMode::Standalone);
    assert!(export(&action).unwrap().text.contains("$ ww_b_p1_var_p5 = 1.5"));
    for s in ["счет += 2","счет = true","счет = 0 or true","счет = __import__(\"x\")"]{
        action.extra_json=json!({"instruction_expression":s}).to_string();
        assert_eq!(export(&action).unwrap_err().code,"instruction_expression", "{s}");
    }
}
#[test]
fn saved_board_reads_only_requested_snapshot(){
    let temp=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(temp.path().join("test.nw")).unwrap();
    let board=db.create_board("История").unwrap();
    let first=db.create_board_card(board,"Реплика","line",0.,0.).unwrap();
    let last=db.create_board_card(board,"Финал","ending",400.,0.).unwrap();
    db.update_board_card(first,&BoardCardPatch{extra_json:Some(json!({"speaker":"Автор","dialogue_text":"Реальная БД"}).to_string()),..Default::default()}).unwrap();
    db.create_board_connection(board,first,last,&ConnectionSpec{connection_type:"next".into(),..Default::default()}).unwrap();
    let unrelated=db.create_board("Вторая доска").unwrap();db.create_board_card(unrelated,"Не экспортировать","ending",0.,0.).unwrap();
    let before=(db.list_board_cards(board).unwrap(),db.list_board_connections(board).unwrap(),db.list_story_variables(board).unwrap());
    let out=compile_saved_board(&db,board,first,EntryMode::Standalone).unwrap();
    assert!(out.text.contains("Реальная БД"));assert_eq!(out.exported_cards,vec![first,last]);
    assert_eq!(before,(db.list_board_cards(board).unwrap(),db.list_board_connections(board).unwrap(),db.list_story_variables(board).unwrap()));
}
