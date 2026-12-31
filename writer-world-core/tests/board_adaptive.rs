use serde_json::{json, Value};
use writer_world_core::{board_adaptive::{AdaptiveFields,AdaptiveSlot,AdaptiveValue,KEY,MAX_SLOTS,MAX_LABEL_BYTES},
    board_fields::{BoardFields,MAX_TEXT_BYTES},game_export,models::{BoardCard,BoardCardPatch,Category,WorldObjectPatch},ProjectDatabase};

fn fixture(db:&ProjectDatabase)->(i64,i64,BoardCard,BoardCard,Category){
    let space=db.create_space_file_verified(None).unwrap();
    let board=db.connection().query_row("SELECT CAST(substr(content,10) AS INTEGER) FROM pages WHERE id=?1",[space],|r|r.get(0)).unwrap();
    let cat=db.list_categories().unwrap().into_iter().find(|c|c.name=="Организации").unwrap();
    let a=db.create_board_card(board,"Герой","character",12.,34.).unwrap();
    let b=db.create_board_card(board,"Соседняя","note",670.,35.).unwrap();
    let c=db.list_board_cards(board).unwrap();
    (space,board,c.iter().find(|c|c.id==a).unwrap().clone(),c.iter().find(|c|c.id==b).unwrap().clone(),cat)
}
fn card(db:&ProjectDatabase,board:i64,id:i64)->BoardCard{ db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==id).unwrap() }
fn raw_card(db:&ProjectDatabase, original:&BoardCard, extra:&str)->BoardCard{
    db.update_board_card(original.id,&BoardCardPatch{extra_json:Some(extra.into()),..Default::default()}).unwrap();
    card(db,original.board_id,original.id)
}
fn export_card(value:&Value, id:i64)->&Value{
    value["boards"].as_array().unwrap().iter().flat_map(|b|b["cards"].as_array().unwrap()).find(|c|c["id"]==id.to_string()).unwrap()
}

#[test]
fn typed_fields_preserve_legacy_exact_noop_and_never_reuse_ids(){
    let raw=" { \"custom_fields\" : [{\"label\":\"Дубликат\",\"value\":42,\"opaque\":[1,null]}], \"legacy\":{\"x\":1}, \"board_note\":\"текст\" } \n";
    let mut fields=AdaptiveFields::read(raw).unwrap();
    assert_eq!(fields,AdaptiveFields::default());
    assert_eq!(fields.write(raw).unwrap(),raw);
    let a=fields.add_empty("Дубликат".into()).unwrap();
    let b=fields.add_text("Дубликат".into(),"  A\nтекст🙂\n ".into()).unwrap();
    assert_eq!((a,b),(1,2));
    fields.move_to(b,0).unwrap();
    fields.rename(a,String::new()).unwrap();
    let encoded=fields.write(raw).unwrap();
    let mut map:Value=serde_json::from_str(&encoded).unwrap();
    assert!(map.as_object_mut().unwrap().remove(KEY).is_some());
    assert_eq!(map,serde_json::from_str::<Value>(raw).unwrap());
    let mut reopened=AdaptiveFields::read(&encoded).unwrap();
    assert_eq!(reopened,fields);
    assert_eq!(reopened.write(&encoded).unwrap(),encoded);
    assert_eq!(reopened.get(b).unwrap().value,AdaptiveValue::Text{text:"  A\nтекст🙂\n ".into()});
    reopened.remove(a).unwrap();reopened.remove(b).unwrap();
    let removed=reopened.write(&encoded).unwrap();
    assert_eq!(AdaptiveFields::read(&removed).unwrap().next_slot_id,3);
    assert_eq!(reopened.add_empty("Третье".into()).unwrap(),3);
    let mut reused=AdaptiveFields::read(&removed).unwrap();
    reused.slots.push(AdaptiveSlot{slot_id:1,label:String::new(),value:AdaptiveValue::Empty});
    assert!(reused.verify_transition(&AdaptiveFields::read(&removed).unwrap(),None).is_err());
}

#[test]
fn malformed_unknown_namespace_and_bounds_are_not_rewritten(){
    let mut fields=AdaptiveFields::default();
    let first=fields.add_empty(String::new()).unwrap();
    for raw in ["not JSON".into(),"[]".into(),json!({(KEY):{"future":true},"legacy":2}).to_string(),
        json!({(KEY):{"next_slot_id":2,"slots":[{"slot_id":1,"label":"a","value":{"kind":"world","world_object_id":0}}]}}).to_string(),
        json!({(KEY):{"next_slot_id":2,"slots":[{"slot_id":1,"label":"a","value":{"kind":"empty","future":4}}]}}).to_string(),
        json!({(KEY):{"next_slot_id":2,"slots":[{"slot_id":1,"label":"a","value":{"kind":"empty"}},{"slot_id":1,"label":"b","value":{"kind":"empty"}}]}}).to_string()]{
        assert!(AdaptiveFields::read(&raw).is_err(),"{raw}");
        assert!(fields.write(&raw).is_err(),"{raw}");
    }
    let before=fields.clone();
    assert!(fields.rename(first,"a".repeat(MAX_LABEL_BYTES+1)).is_err());
    assert!(fields.set_text(first,"x".repeat(MAX_TEXT_BYTES+1)).is_err());
    assert!(fields.add_text("a".into(),"bad\0text".into()).is_err());
    assert!(fields.move_to(first,1).is_err());
    assert_eq!(fields,before);
    for _ in 1..MAX_SLOTS {fields.add_empty(String::new()).unwrap();}
    let full=fields.clone();assert!(fields.add_empty(String::new()).is_err());assert_eq!(fields,full);
}

#[test]
fn live_world_ref_retains_identity_and_all_other_card_data(){
    let dir=tempfile::tempdir().unwrap();let path=dir.path().join("adaptive.nw");
    let db=ProjectDatabase::open(&path).unwrap();
    let (space,board,original,neighbor,category)=fixture(&db);
    let raw=r#" {"custom_fields":[{"label":"Старое","value":false,"keep":7}],"opaque":{"keep":true}} "#;
    let typed=BoardFields{portrait:Some(writer_world_core::board_fields::WorldSnapshot{kind:"character".into(),name:"Копия героя".into(),description:"Независимый снимок".into(),..Default::default()}),..Default::default()};
    let original=raw_card(&db,&original,&typed.write(raw).unwrap());
    let old_export=game_export::snapshot(&db).unwrap();
    assert!(export_card(&old_export,original.id).get("adaptive_fields").is_none());
    let a=db.create_world_object(category.id,"Гильдия").unwrap();
    let b=db.create_world_object(category.id,"Гильдия").unwrap();
    let object_count=db.list_world_objects(category.id).unwrap().len();
    let source=db.get_world_object(b).unwrap().unwrap();
    let first=db.save_board_adaptive_verified(space,&original,&AdaptiveFields::default()).unwrap();
    assert_eq!(first,original);
    let mut f=AdaptiveFields::default();
    let slot=f.add_empty("Гильдия".into()).unwrap();
    let text=f.add_text("Примечание".into(),"  точный текст\n".into()).unwrap();
    let with_fields=db.save_board_adaptive_verified(space,&first,&f).unwrap();
    let linked=db.attach_world_to_board_adaptive_verified(space,&with_fields,&source,&category,Some(slot),false).unwrap();
    let f=AdaptiveFields::read(&linked.extra_json).unwrap();
    assert_eq!(f.world_references().collect::<Vec<_>>(),vec![(slot,b)]);
    assert_eq!(linked.linked_object_id,None);
    let mut expected=original.clone();expected.extra_json=linked.extra_json.clone();assert_eq!(linked,expected);
    assert_eq!(card(&db,board,neighbor.id),neighbor);
    assert_eq!(db.list_world_objects(category.id).unwrap().len(),object_count);
    let writes=db.connection().total_changes();
    assert_eq!(db.attach_world_to_board_adaptive_verified(space,&linked,&source,&category,Some(slot),false).unwrap(),linked);
    assert_eq!(db.connection().total_changes(),writes);
    let duplicate_source=db.get_world_object(a).unwrap().unwrap();
    assert!(db.attach_world_to_board_adaptive_verified(space,&linked,&duplicate_source,&category,Some(slot),false).is_err());
    assert!(db.attach_world_to_board_adaptive_verified(space,&linked,&duplicate_source,&category,Some(text),false).is_err());
    let mut forged=f.clone();forged.slots[0].value=AdaptiveValue::World{world_object_id:a};
    assert!(db.save_board_adaptive_verified(space,&linked,&forged).is_err());
    assert_eq!(db.connection().total_changes(),writes);
    // Live data is resolved on demand; rename, image/description and category
    // changes do not rewrite the saved board card or create another object.
    let file=dir.path().join("art.png");std::fs::write(&file,b"asset fixture").unwrap();
    let asset=db.add_asset(&file).unwrap();
    let other_category=db.list_categories().unwrap().into_iter().find(|c|c.name=="Предметы").unwrap();
    db.update_world_object(b,&WorldObjectPatch{name:Some("Гильдия Обновлена".into()),description:Some("Описание".into()),image_path:Some(asset.clone()),..Default::default()}).unwrap();
    // Simulate an external valid category move; subsequent references must still resolve by stable ID.
    db.connection().execute("UPDATE world_objects SET category_id=?1 WHERE id=?2",[other_category.id,b]).unwrap();
    let current=db.get_world_object(b).unwrap().unwrap();
    assert_ne!(current,source);
    let resolved=db.resolve_board_adaptive_objects(&f).unwrap();
    assert_eq!(resolved.len(),1);
    assert_eq!(resolved[&b],(current.clone(),other_category.clone()));
    assert_eq!(card(&db,board,linked.id),linked);
    assert!(db.attach_world_to_board_adaptive_verified(space,&linked,&source,&category,None,false).is_err());
    assert!(db.attach_world_to_board_adaptive_verified(space,&linked,&current,&category,None,false).is_err());
    let mut reordered=f.clone();reordered.move_to(text,0).unwrap();
    let saved=db.save_board_adaptive_verified(space,&linked,&reordered).unwrap();
    let exported=game_export::snapshot(&db).unwrap();
    let exported=export_card(&exported,saved.id);
    assert_eq!(exported["adaptive_fields"],reordered.portable_value());
    assert_eq!(serde_json::from_str::<Value>(exported["extra_json"].as_str().unwrap()).unwrap()[KEY],reordered.portable_value());
    assert_eq!(exported["adaptive_fields"]["slots"][1]["value"]["world_object_id"],b.to_string());
    assert_eq!(BoardFields::read(&saved.extra_json).unwrap(),typed);
    let mut extra:Value=serde_json::from_str(&saved.extra_json).unwrap();extra.as_object_mut().unwrap().remove(KEY);
    assert_eq!(extra,serde_json::from_str::<Value>(&original.extra_json).unwrap());
    drop(db);
    let db=ProjectDatabase::open(&path).unwrap();
    assert_eq!(card(&db,board,saved.id),saved);
    assert_eq!(AdaptiveFields::read(&saved.extra_json).unwrap(),reordered);
    assert_eq!(db.resolve_board_adaptive_objects(&reordered).unwrap()[&b].0,current);
}

#[test]
fn scoped_world_drop_rejects_stale_source_card_binding_and_ignored_trigger(){
    let d=tempfile::tempdir().unwrap();let db=ProjectDatabase::open(d.path().join("stale.nw")).unwrap();
    let (space,board,original,neighbor,category)=fixture(&db);
    let id=db.create_world_object(category.id,"Объект").unwrap();let source=db.get_world_object(id).unwrap().unwrap();
    let mut f=AdaptiveFields::default();let slot=f.add_empty(String::new()).unwrap();
    let prepared=db.save_board_adaptive_verified(space,&original,&f).unwrap();
    assert!(db.attach_world_to_board_adaptive_verified(space,&original,&source,&category,None,false).is_err());
    assert!(db.attach_world_to_board_adaptive_verified(space+1000,&prepared,&source,&category,Some(slot),false).is_err());
    assert!(db.attach_world_to_board_adaptive_verified(space,&prepared,&source,&category,Some(slot+100),false).is_err());
    let wrong_category=db.list_categories().unwrap().into_iter().find(|c|c.id!=category.id).unwrap();
    assert!(db.attach_world_to_board_adaptive_verified(space,&prepared,&source,&wrong_category,None,false).is_err());
    db.connection().execute_batch("CREATE TRIGGER reject_adaptive BEFORE UPDATE OF extra_json ON board_cards BEGIN SELECT RAISE(IGNORE); END;").unwrap();
    let writes=db.connection().total_changes();
    assert!(db.attach_world_to_board_adaptive_verified(space,&prepared,&source,&category,Some(slot),false).is_err());
    f.set_text(slot,"не записать".into()).unwrap();
    assert!(db.save_board_adaptive_verified(space,&prepared,&f).is_err());
    assert_eq!(db.connection().total_changes(),writes);
    assert_eq!(card(&db,board,prepared.id),prepared);
    db.connection().execute_batch("DROP TRIGGER reject_adaptive;").unwrap();
    let linked=db.attach_world_to_board_adaptive_verified(space,&prepared,&source,&category,None,false).unwrap();
    let latest=AdaptiveFields::read(&linked.extra_json).unwrap();assert_eq!(latest.world_references().collect::<Vec<_>>(),vec![(slot+1,id)]);
    assert_eq!(card(&db,board,neighbor.id),neighbor);
    // Source extra must never inject this reserved live-reference namespace
    // into a fresh linked atlas card, bypassing verified field assignment.
    assert!(db.create_world_linked_card_verified(space,board,&source,&category.name,"organization",10.,10.,"",&linked.extra_json).is_err());
    assert_eq!(db.list_board_cards(board).unwrap().len(),2);
}

#[test]
fn dependencies_block_deletion_recheck_and_imported_missing_id_is_not_rebound(){
    let d=tempfile::tempdir().unwrap();let db=ProjectDatabase::open(d.path().join("deletion.nw")).unwrap();
    let (space,board,original,_neighbor,category)=fixture(&db);
    let id=db.create_world_object(category.id,"Гильдия").unwrap();
    let object=db.get_world_object(id).unwrap().unwrap();
    let scope=db.world_delete_scope(id,false).unwrap().unwrap();
    db.check_world_delete(&scope).unwrap();
    let linked=db.attach_world_to_board_adaptive_verified(space,&original,&object,&category,None,false).unwrap();
    let second=db.attach_world_to_board_adaptive_verified(space,&linked,&object,&category,None,false).unwrap();
    // Even a confirmation issued before the refs were created cannot remove.
    for err in [db.check_world_delete(&scope).unwrap_err(),db.delete_world_confirmed(&scope).unwrap_err()]{
        let msg=err.to_string();assert!(msg.contains("мест использования — 1"),"{msg}");assert!(msg.contains("пользовательское поле #1"),"{msg}");
    }
    assert!(db.get_world_object(id).unwrap().is_some());
    let mut fields=AdaptiveFields::read(&second.extra_json).unwrap();
    fields.remove(1).unwrap();let one=db.save_board_adaptive_verified(space,&second,&fields).unwrap();
    assert!(db.delete_world_confirmed(&scope).is_err());
    fields.clear(2).unwrap();let unlinked=db.save_board_adaptive_verified(space,&one,&fields).unwrap();
    db.delete_world_confirmed(&scope).unwrap();
    assert!(db.get_world_object(id).unwrap().is_none());
    assert_eq!(card(&db,board,unlinked.id),unlinked);
    // Deliberately import a legacy/external dangling reference. It must not
    // magically retarget to a newer same-name object or bar unrelated edits.
    let new_id=db.create_world_object(category.id,"Гильдия").unwrap();assert_ne!(new_id,id);
    let mut broken=fields.clone();broken.slots[0].value=AdaptiveValue::World{world_object_id:id};
    let bad_raw=broken.write(&unlinked.extra_json).unwrap();let imported=raw_card(&db,&unlinked,&bad_raw);
    assert!(db.resolve_board_adaptive_objects(&broken).unwrap().is_empty());
    let err=game_export::snapshot(&db).unwrap_err().to_string();
    for token in [format!("#{board}"),format!("#{}",imported.id),"пользовательское поле #2".into(),format!("#{id}")]{assert!(err.contains(&token),"{err}");}
    assert!(db.get_world_object(new_id).unwrap().is_some());
    broken.rename(2,"Нет объекта".into()).unwrap();
    let renamed=db.save_board_adaptive_verified(space,&imported,&broken).unwrap();
    broken.clear(2).unwrap();db.save_board_adaptive_verified(space,&renamed,&broken).unwrap();
    assert!(game_export::snapshot(&db).is_ok());
}

#[test]
fn exact_large_ids_export_and_malformed_own_data_are_not_repaired(){
    let d=tempfile::tempdir().unwrap();let db=ProjectDatabase::open(d.path().join("large.nw")).unwrap();
    let (space,board,original,_neighbor,category)=fixture(&db);
    let id=9_007_199_254_741_011i64;
    db.connection().execute("INSERT INTO world_objects(id,category_id,name) VALUES(?1,?2,'Объект')",[id,category.id]).unwrap();
    let object=db.get_world_object(id).unwrap().unwrap();
    let fields=AdaptiveFields{next_slot_id:9_007_199_254_741_023,slots:vec![]};
    let saved=db.save_board_adaptive_verified(space,&original,&fields).unwrap();
    let linked=db.attach_world_to_board_adaptive_verified(space,&saved,&object,&category,None,false).unwrap();
    let export=game_export::snapshot(&db).unwrap();let exported=export_card(&export,linked.id);
    assert_eq!(exported["adaptive_fields"]["slots"][0]["slot_id"],"9007199254741023");
    assert_eq!(exported["adaptive_fields"]["slots"][0]["value"]["world_object_id"],"9007199254741011");
    assert_eq!(exported["adaptive_fields"]["next_slot_id"],"9007199254741024");
    let malformed=raw_card(&db,&linked,&json!({(KEY):{"future":true},"other":{"keep":1}}).to_string());
    let before=db.connection().total_changes();
    let scope=db.world_delete_scope(id,false).unwrap().unwrap();
    assert!(db.delete_world_confirmed(&scope).is_err());
    assert!(db.save_board_adaptive_verified(space,&malformed,&AdaptiveFields::default()).is_err());
    assert!(db.attach_world_to_board_adaptive_verified(space,&malformed,&object,&category,None,false).is_err());
    assert!(game_export::snapshot(&db).is_err());
    assert_eq!(db.connection().total_changes(),before);
    assert_eq!(card(&db,board,malformed.id),malformed);
}

#[test]
fn category_delete_counts_unique_card_target_and_leaves_legacy_unknown_data(){
    let d=tempfile::tempdir().unwrap();let db=ProjectDatabase::open(d.path().join("category.nw")).unwrap();
    let (space,board,original,neighbor,_)=fixture(&db);
    let category_id=db.create_category("Свои организации").unwrap();
    let category=db.list_categories().unwrap().into_iter().find(|c|c.id==category_id).unwrap();
    let a=db.create_world_object(category_id,"Первый").unwrap();
    let b=db.create_world_object(category_id,"Второй").unwrap();
    let object=db.get_world_object(a).unwrap().unwrap();
    let scope=db.world_delete_scope(category_id,true).unwrap().unwrap();
    let neighbor=raw_card(&db,&neighbor,"legacy uninterpretable JSON");
    db.check_world_delete(&scope).unwrap();
    db.update_board_card(original.id,&BoardCardPatch{linked_object_id:Some(Some(a)),linked_object_type:Some("world".into()),..Default::default()}).unwrap();
    let primary=card(&db,board,original.id);
    let linked=db.attach_world_to_board_adaptive_verified(space,&primary,&object,&category,None,false).unwrap();
    let object_b=db.get_world_object(b).unwrap().unwrap();
    let twice=db.attach_world_to_board_adaptive_verified(space,&linked,&object_b,&category,None,false).unwrap();
    let msg=db.delete_world_confirmed(&scope).unwrap_err().to_string();
    assert!(msg.contains("мест использования — 2"),"{msg}");
    assert!(msg.contains("пользовательское поле #2"),"{msg}");
    let mut fields=AdaptiveFields::read(&twice.extra_json).unwrap();
    fields.remove(1).unwrap();fields.remove(2).unwrap();
    let no_adaptive=db.save_board_adaptive_verified(space,&twice,&fields).unwrap();
    assert!(db.delete_world_confirmed(&scope).is_err());
    db.update_board_card(no_adaptive.id,&BoardCardPatch{linked_object_id:Some(None),linked_object_type:Some(String::new()),..Default::default()}).unwrap();
    db.delete_world_confirmed(&scope).unwrap();
    assert!(db.get_world_object(a).unwrap().is_none());assert!(db.get_world_object(b).unwrap().is_none());
    assert_eq!(card(&db,board,neighbor.id),neighbor);
}
