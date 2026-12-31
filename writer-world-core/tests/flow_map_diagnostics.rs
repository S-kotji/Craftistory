use writer_world_core::{ProjectDatabase,Error,error::{DiagnosticArg,DiagnosticCode},models::BoardCard,story_graph::validate_story_flow,map_model::{MapData,SETTING_KEY}};
use serde_json::json;
#[test]
fn report_generated_title_and_branch_labels_are_typed_but_authored_title_is_literal(){
    let cards=[
        BoardCard{id:9007199254741103,board_id:1,card_type:"condition".into(),title:String::new(),..Default::default()},
        BoardCard{id:9007199254741104,board_id:1,card_type:"condition".into(),title:"Условие".into(),..Default::default()},
        BoardCard{id:9007199254741105,board_id:1,card_type:"condition".into(),title:"作者 {title} «Да»".into(),..Default::default()},
    ];
    let findings=validate_story_flow(&cards,&[],&[]);
    assert!(findings.iter().all(|f|f.presentation.is_some()));
    let branches=|id| findings.iter().find(|f|f.card_id==Some(id)&&f.presentation.as_ref().unwrap().code==DiagnosticCode::CoreStoryConditionBranchMissing).unwrap();
    let generated=branches(cards[0].id);let authored=branches(cards[1].id);let arbitrary=branches(cards[2].id);
    assert_eq!(generated.message,"«Условие»: не настроены ветки «Да» и «Нет».");
    assert_eq!(generated.message,authored.message);
    let g=generated.presentation.as_ref().unwrap();
    let DiagnosticArg::Catalog(t)=&g.args[0].1 else {panic!("expected generated fallback")};
    assert_eq!(t.code,DiagnosticCode::CoreNodeTypeCondition);
    let DiagnosticArg::Join(parts,sep)=&g.args[1].1 else{panic!("expected generated branch text")};
    assert_eq!(*sep,"");
    assert_eq!(parts.iter().map(|arg|match arg{DiagnosticArg::Catalog(p)=>p.code,_=>panic!("expected nested branch")}).collect::<Vec<_>>(),vec![DiagnosticCode::CoreConditionYes,DiagnosticCode::CoreQuotedAndSeparator,DiagnosticCode::CoreConditionNo]);
    assert_eq!(authored.presentation.as_ref().unwrap().args[0],("title",DiagnosticArg::Literal("Условие".into())));
    assert_eq!(arbitrary.presentation.as_ref().unwrap().args[0],("title",DiagnosticArg::Literal("作者 {title} «Да»".into())));
    let dead=findings.iter().find(|f|f.card_id==Some(cards[0].id)&&f.presentation.as_ref().unwrap().code==DiagnosticCode::CoreStoryDeadEnd).unwrap();
    assert!(dead.presentation.as_ref().unwrap().args.contains(&("p0",DiagnosticArg::Literal(cards[0].id.to_string()))));
    let mut canonical=generated.clone();canonical.presentation=None;assert_eq!(canonical,*generated);
}
#[test]
fn map_format_and_racing_save_return_typed_exact_diagnostic_without_writes(){
    let dir=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(dir.path().join("map.storyproj")).unwrap();
    db.set_project_setting(SETTING_KEY,&json!([1,2,3])).unwrap();
    let before=db.get_project_setting_raw(SETTING_KEY).unwrap();
    let e=MapData::load(&db).unwrap_err();
    assert_eq!(e.to_string(),"Данные карты имеют неизвестный формат");
    let Error::Validation(msg)=e else{panic!("expected map validation")};
    assert_eq!(msg.presentation().unwrap().code,DiagnosticCode::CoreMapUnknownDataFormat);
    assert_eq!(db.get_project_setting_raw(SETTING_KEY).unwrap(),before);
    db.set_project_setting(SETTING_KEY,&MapData::default().to_value()).unwrap();
    let map=MapData::load(&db).unwrap();
    let exact=db.get_project_setting_raw(SETTING_KEY).unwrap();
    let mut changed=MapData::default().to_value();changed["future"]=json!("作者 {p0}");
    db.set_project_setting(SETTING_KEY,&changed).unwrap();
    let latest=db.get_project_setting_raw(SETTING_KEY).unwrap();
    let e=map.save_preserving_legacy_checked(&db,None,exact.as_deref()).unwrap_err();
    assert_eq!(e.to_string(),"Карта изменена в другом окне. Откройте её снова; изменения не сохранены.");
    let Error::Validation(msg)=e else{panic!("expected stale map validation")};
    assert_eq!(msg.presentation().unwrap().code,DiagnosticCode::CoreMapChangedOtherWindow);
    assert_eq!(db.get_project_setting_raw(SETTING_KEY).unwrap(),latest);
}
