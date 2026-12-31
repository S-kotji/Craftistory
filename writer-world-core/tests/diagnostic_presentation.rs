use writer_world_core::{Error,ProjectDatabase,error::{DiagnosticArg,DiagnosticCode},story_play::renpy::{self,EntryMode},models::BoardCardPatch};
use writer_world_core::board_adaptive::{AdaptiveErrorCode,AdaptiveFields};
fn message(e: &Error)->&writer_world_core::error::ValidationMessage{
    match e{Error::Validation(message)=>message,_=>panic!("not validation: {e}")}
}
#[test]
fn actual_storage_stale_adaptive_and_dependency_keep_canonical_message_and_typed_data(){
    let dir=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(dir.path().join("test.storyproj")).unwrap();
    let space=db.create_space_file_verified(None).unwrap();
    let board:i64=db.connection().query_row("SELECT CAST(substr(content,10) AS INTEGER) FROM pages WHERE id=?1",[space],|r|r.get(0)).unwrap();
    let id=db.create_board_card(board,"literal {p0} 作者","character",12.,34.).unwrap();
    let card=db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==id).unwrap();
    let category=db.list_categories().unwrap().into_iter().find(|c|c.name=="Организации").unwrap();
    let oid=db.create_world_object(category.id,"literal {target}").unwrap();
    let object=db.get_world_object(oid).unwrap().unwrap();
    let linked=db.attach_world_to_board_adaptive_verified(space,&card,&object,&category,None,false).unwrap();
    let scope=db.world_delete_scope(oid,false).unwrap().unwrap();
    let error=db.delete_world_confirmed(&scope).unwrap_err();
    let m=message(&error);
    assert_eq!(m.presentation().unwrap().code,DiagnosticCode::CoreDeletionBlockedByReferences);
    assert!(m.contains("Удаление невозможно: мест использования — 1."));
    assert!(m.contains("literal {p0} 作者"));
    let p=m.presentation().unwrap();
    assert_eq!(p.args[0],("p0",DiagnosticArg::Literal("1".into())));
    let DiagnosticArg::Join(parts,_) = &p.args[1].1 else {panic!("expected nested sample")};
    let DiagnosticArg::Join(sample,_) = &parts[0] else {panic!("expected sample rows")};
    let DiagnosticArg::Catalog(dep) = &sample[0] else {panic!("expected typed reference")};
    assert_eq!(dep.code,DiagnosticCode::CoreAdaptiveDependencyReference);
    assert!(dep.args.contains(&("name",DiagnosticArg::Literal("literal {p0} 作者".into()))));
    assert!(db.get_world_object(oid).unwrap().is_some());
    let mut fields=AdaptiveFields::read(&linked.extra_json).unwrap();
    fields.slots[0].label="x".repeat(writer_world_core::board_adaptive::MAX_LABEL_BYTES+1);
    let error=db.save_board_adaptive_verified(space,&linked,&fields).unwrap_err();
    assert_eq!(message(&error).adaptive_code(),Some(AdaptiveErrorCode::InvalidField));
    assert_eq!(db.list_board_cards(board).unwrap()[0],linked);
    // Raw arbitrary message must not trigger translation even if it equals a catalog label.
    let raw=Error::Validation("Доска изменилась. Повторите перетаскивание.".into());
    assert!(matches!(&raw,Error::Validation(m) if m==writer_world_core::storage::BOARD_DROP_CHANGED));
    assert!(message(&raw).presentation().is_none());
}
#[test]
fn renpy_direct_diagnostic_preserves_old_message_and_equality(){
    let d=renpy::compile(7,999,&[],&[],&[],EntryMode::Standalone).unwrap_err();
    assert_eq!(d.code,"start");
    assert_eq!(d.message,"Выберите сюжетную карточку для начала");
    assert_eq!(d.presentation.as_ref().unwrap().code,DiagnosticCode::CoreChooseStartStoryCard);
    let mut old=d.clone();old.presentation=None;assert_eq!(d,old);
}
#[test]
fn actual_game_export_missing_adaptive_reference_is_typed_and_exact(){
    let dir=tempfile::tempdir().unwrap();let db=ProjectDatabase::open(dir.path().join("x.storyproj")).unwrap();
    let space=db.create_space_file_verified(None).unwrap();
    let board:i64=db.connection().query_row("SELECT CAST(substr(content,10) AS INTEGER) FROM pages WHERE id=?1",[space],|r|r.get(0)).unwrap();
    let id=db.create_board_card(board,"literal {p0} 作者","character",12.,34.).unwrap();
    let mut fields=AdaptiveFields::default();
    let slot=fields.add_empty(String::new()).unwrap();
    fields.slots[0].value=writer_world_core::board_adaptive::AdaptiveValue::World{world_object_id:9007199254741103};
    db.update_board_card(id,&BoardCardPatch{extra_json:Some(fields.write("{}").unwrap()),..Default::default()}).unwrap();
    let e=writer_world_core::game_export::snapshot(&db).unwrap_err();
    let p=message(&e).presentation().unwrap();
    assert_eq!(p.code,DiagnosticCode::CoreAdaptiveExportMissingWorld);
    assert!(p.args.contains(&("target",DiagnosticArg::Literal("9007199254741103".into()))));
    assert!(p.args.contains(&("slot_id",DiagnosticArg::Literal(slot.to_string()))));
    assert!(e.to_string().contains("literal {p0} 作者"));
}
