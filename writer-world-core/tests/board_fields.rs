use writer_world_core::{board_fields::{BoardFields,BoardFieldTarget,DialogueLine,WorldSnapshot,KEY,decode_page_text,MAX_TEXT_BYTES},models::{BoardCardPatch,WorldObjectPatch},game_export,ProjectDatabase};
use serde_json::{json,Value};

fn fixture(db:&ProjectDatabase)->(i64,i64){
    let space=db.create_space_file_verified(None).unwrap();
    let board=db.connection().query_row("SELECT CAST(substr(content,10) AS INTEGER) FROM pages WHERE id=?1",[space],|r|r.get(0)).unwrap();
    (space,board)
}
#[test]
fn copies_are_atomic_independent_and_persistent(){
    use BoardFieldTarget::*;
    let dir=tempfile::tempdir().unwrap();
    let path=dir.path().join("story.nw");
    let db=ProjectDatabase::open(&path).unwrap();
    let (space,board)=fixture(&db);
    let cat=db.list_categories().unwrap().into_iter().find(|c|c.name=="Персонажи").unwrap();
    let oid=db.create_world_object(cat.id,"Ада").unwrap();
    let pic=dir.path().join("portrait.png");
    std::fs::write(&pic,b"fixture asset").unwrap();
    let asset=db.add_asset(&pic).unwrap();
    db.update_world_object(oid,&WorldObjectPatch{name:Some("Ада".into()),description:Some("Описание".into()),image_path:Some(asset.clone()),extra_json:Some(r#"{"appearance":"Серые глаза","future_field":{"x":7}}"#.into()),..Default::default()}).unwrap();
    let source=db.get_world_object(oid).unwrap().unwrap();
    let card_id=db.create_board_card(board,"Диалог","dialogue",10.,10.).unwrap();
    db.update_board_card(card_id,&BoardCardPatch{content:Some("старый текст".into()),extra_json:Some(r#"{"dialogue_purpose":"Смысл","future_legacy":{"a":1}}"#.into()),..Default::default()}).unwrap();
    let initial=db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==card_id).unwrap();
    assert!(db.copy_world_to_board_field_verified(space,&initial,&source,&cat.name,"character",TransitionFrom,false).is_err());
    let card=db.copy_world_to_board_field_verified(space,&initial,&source,&cat.name,"character",DialogueLeft,false).unwrap();
    let count=db.connection().total_changes();
    assert_eq!(db.copy_world_to_board_field_verified(space,&card,&source,&cat.name,"character",DialogueLeft,false).unwrap(),card);
    assert_eq!(db.connection().total_changes(),count);
    assert!(db.copy_world_to_board_field_verified(space,&initial,&source,&cat.name,"character",DialogueRight,false).is_err());
    let mut fields=BoardFields::read(&card.extra_json).unwrap();
    fields.dialogue_lines.push(DialogueLine{speaker_id:fields.dialogue_left[0].id,text:"Привет".into()});
    let card=db.save_board_fields_verified(space,&card,&fields).unwrap();
    assert_eq!(card.content,"старый текст");
    assert_eq!(card.linked_object_id,None);
    db.update_world_object(oid,&WorldObjectPatch{name:Some("Бета".into()),..Default::default()}).unwrap();
    assert!(db.copy_world_to_board_field_verified(space,&card,&source,&cat.name,"character",DialogueRight,false).is_err());
    db.delete_world_object(oid).unwrap();
    drop(db);
    let db=ProjectDatabase::open(&path).unwrap();
    let reopened=db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==card_id).unwrap();
    assert_eq!(reopened,card);
    let raw:Value=serde_json::from_str(&reopened.extra_json).unwrap();
    assert_eq!(raw["future_legacy"]["a"],1);
    assert_eq!(raw["dialogue_purpose"],"Смысл");
    let copied=BoardFields::read(&reopened.extra_json).unwrap();
    assert_eq!(copied.dialogue_left[0].object.name,"Ада");
    assert_eq!(copied.dialogue_left[0].object.extra["future_field"]["x"],7);
    assert!(db.resolve_asset_path(&copied.dialogue_left[0].object.image_path).exists());
    let json=game_export::snapshot(&db).unwrap();
    let board_data=json["boards"].as_array().unwrap().iter().find(|b|b["id"]==board.to_string()).unwrap();
    let exported=board_data["cards"].as_array().unwrap().iter().find(|c|c["id"]==card_id.to_string()).unwrap();
    assert_eq!(exported["board_fields"]["dialogue_lines"][0]["text"],"Привет");
    assert!(exported["board_fields"]["dialogue_left"][0]["object"]["image_asset_id"].as_str().is_some());
    assert!(exported["board_fields"]["dialogue_left"][0]["object"].get("image_path").is_none());
    assert!(!exported.to_string().contains(&asset));
}
#[test]
fn validates_replacement_and_protects_unknown_legacy(){
    let mut fields=BoardFields::default();
    let a=WorldSnapshot{kind:"location".into(),name:"А".into(),..Default::default()};
    let b=WorldSnapshot{name:"Б".into(),..a.clone()};
    fields.apply_snapshot("jump",BoardFieldTarget::TransitionFrom,a.clone(),false).unwrap();
    assert!(fields.apply_snapshot("jump",BoardFieldTarget::TransitionFrom,b.clone(),false).is_err());
    assert_eq!(fields.transition_from,Some(a));
    fields.apply_snapshot("jump",BoardFieldTarget::TransitionFrom,b.clone(),true).unwrap();
    assert_eq!(fields.transition_from,Some(b));
    let raw=json!({(KEY):{"future":7},"unknown":3}).to_string();
    assert!(fields.write(&raw).is_err());
    assert!(fields.write("not JSON").is_err());
    assert!(fields.write("[]").is_err());
    let raw=r#"{"legacy":7,"jump_target":"Old"}"#;
    let encoded=fields.write(raw).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&encoded).unwrap()["legacy"],7);
    assert_eq!(fields.write(&encoded).unwrap(),encoded);
    assert!(!writer_world_core::board_fields::local_asset_shape("../outside.png"));
    assert!(!writer_world_core::board_fields::local_asset_shape("C:\\private\\image.png"));
}

#[test]
fn page_text_is_plain_bounded_and_transactional(){
    let dir=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(dir.path().join("page.nw")).unwrap();
    let (space,board)=fixture(&db);
    let t=decode_page_text(b"\xef\xbb\xbfA\n<script>never execute</script>").unwrap();
    assert!(decode_page_text(&[0xff]).is_err());
    assert!(decode_page_text(b"a\0b").is_err());
    assert!(decode_page_text(&vec![b'x';MAX_TEXT_BYTES+1]).is_err());
    assert!(db.create_page_card_from_text_verified(space+1000,board,"Документ",&t,1.,2.).is_err());
    let id=db.create_page_card_from_text_verified(space,board,"Документ",&t,1.,2.).unwrap();
    let card=db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==id).unwrap();
    assert_eq!(card.content,t);
    assert_eq!((card.width,card.height),(320.,152.));
    assert_eq!(BoardFields::read(&card.extra_json).unwrap().page_text,Some(t));
    db.connection().execute_batch("CREATE TRIGGER reject_document AFTER INSERT ON board_cards BEGIN UPDATE board_cards SET title='changed' WHERE id=NEW.id; END;").unwrap();
    assert!(db.create_page_card_from_text_verified(space,board,"Документ 2","Text",2.,3.).is_err());
    assert_eq!(db.list_board_cards(board).unwrap().len(),1);
}

#[test]
fn blank_canvas_document_and_world_drop_bind_visible_rows_and_space_in_same_transaction(){
    let dir=tempfile::tempdir().unwrap();
    let path=dir.path().join("drop-snapshot.nw");let db=ProjectDatabase::open(&path).unwrap();
    let(space,board)=fixture(&db);let hidden=db.create_board("Hidden").unwrap();
    let category=db.list_categories().unwrap().into_iter().find(|c|c.name=="Персонажи").unwrap();
    let id=db.create_world_object(category.id,"Ада").unwrap();let object=db.get_world_object(id).unwrap().unwrap();
    let original=db.create_board_card(board,"Видимый","note",10.,10.).unwrap();
    db.update_board_card(original,&BoardCardPatch{extra_json:Some(r#"{"opaque":{"keep":7}}"#.into()),..Default::default()}).unwrap();
    db.create_board_card(hidden,"Не менять","note",20.,20.).unwrap();
    let hidden_before=db.list_board_cards(hidden).unwrap();
    let painted=db.list_board_cards(board).unwrap();
    let peer=ProjectDatabase::open(&path).unwrap();peer.create_board_card(board,"Внешний","note",900.,900.).unwrap();
    let actual=db.list_board_cards(board).unwrap();let changes=db.connection().total_changes();
    let text="Абзац

Точный текст  
";
    assert_eq!(db.create_page_card_from_text_snapshot_verified(space,board,"Записка",text,905.,905.,&painted).unwrap_err().to_string(),writer_world_core::storage::BOARD_DROP_CHANGED);
    assert_eq!(db.create_world_linked_card_snapshot_verified(space,board,&object,&category.name,"character",905.,905.,"Описание","{}",&painted).unwrap_err().to_string(),writer_world_core::storage::BOARD_DROP_CHANGED);
    assert_eq!(db.connection().total_changes(),changes);assert_eq!(db.list_board_cards(board).unwrap(),actual);
    let doc=db.create_page_card_from_text_snapshot_verified(space,board,"Записка",text,450.,480.,&actual).unwrap();
    let with_doc=db.list_board_cards(board).unwrap();assert_eq!(&with_doc[..actual.len()],actual.as_slice());
    let imported=with_doc.iter().find(|c|c.id==doc).unwrap();assert_eq!(imported.content,text);assert_eq!((imported.width,imported.height),(320.,152.));
    assert_eq!(BoardFields::read(&imported.extra_json).unwrap().page_text.as_deref(),Some(text));
    let linked=db.create_world_linked_card_snapshot_verified(space,board,&object,&category.name,"character",500.,620.,"Описание","{}",&with_doc).unwrap();
    let saved=db.list_board_cards(board).unwrap();let linked_row=saved.iter().find(|c|c.id==linked).unwrap();assert_eq!(linked_row.linked_object_id,Some(id));assert_eq!((linked_row.x,linked_row.y),(500.,620.));assert_eq!((linked_row.width,linked_row.height),(310.,164.));
    peer.update_page(space,&writer_world_core::models::PagePatch{content:Some(format!("ww:space:{hidden}")),..Default::default()}).unwrap();
    let changes=db.connection().total_changes();
    assert!(db.create_page_card_from_text_snapshot_verified(space,board,"Записка",text,1.,2.,&saved).is_err());
    assert!(db.create_world_linked_card_snapshot_verified(space,board,&object,&category.name,"character",1.,2.,"Описание","{}",&saved).is_err());
    assert_eq!(db.connection().total_changes(),changes);assert_eq!(db.list_board_cards(board).unwrap(),saved);assert_eq!(db.list_board_cards(hidden).unwrap(),hidden_before);
    assert_eq!(db.get_world_object(id).unwrap().unwrap(),object);drop(peer);drop(db);
    let reopened=ProjectDatabase::open_read_only(&path).unwrap();assert_eq!(reopened.list_board_cards(board).unwrap(),saved);assert_eq!(reopened.list_board_cards(hidden).unwrap(),hidden_before);
}

#[test]
fn rehearsal_shows_ordered_typed_lines_and_legacy_narration(){
    use writer_world_core::{story_play::PlaySession,models::{BoardCard,BoardConnection}};
    let mut fields=BoardFields::default();
    let a=WorldSnapshot{kind:"character".into(),name:"Ада".into(),..Default::default()};
    let b=WorldSnapshot{name:"Борис".into(),..a.clone()};
    fields.apply_snapshot("dialogue",BoardFieldTarget::DialogueLeft,a,false).unwrap();
    fields.apply_snapshot("dialogue",BoardFieldTarget::DialogueRight,b,false).unwrap();
    let a=fields.dialogue_left[0].id;
    let b=fields.dialogue_right[0].id;
    fields.dialogue_lines=vec![DialogueLine{speaker_id:a,text:"Привет".into()},DialogueLine{speaker_id:b,text:"Пока".into()},DialogueLine{speaker_id:a,text:"Привет".into()}];
    let card=BoardCard{id:1,board_id:1,card_type:"dialogue".into(),content:"Старый текст".into(),
        extra_json:fields.write(r#"{"dialogue_purpose":"Смысл"}"#).unwrap(),..Default::default()};
    let end=BoardCard{id:2,board_id:1,card_type:"ending".into(),..Default::default()};
    let edge=BoardConnection{id:12,board_id:1,source_card_id:1,target_card_id:2,connection_type:"next".into(),..Default::default()};
    let cards=[card,end];
    let edges=[edge];
    let session=PlaySession::new(&cards,&edges,&[],1).unwrap();
    assert_eq!(session.frame().body,"Смысл\nСтарый текст\nАда: Привет\nБорис: Пока\nАда: Привет");
}

#[test]
fn manually_constructed_snapshot_cannot_point_to_another_project(){
    let dir=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(dir.path().join("own.nw")).unwrap();
    let (space,board)=fixture(&db);
    let id=db.create_board_card(board,"Портрет","character",1.,2.).unwrap();
    let initial=db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==id).unwrap();
    std::fs::create_dir(dir.path().join("other_assets")).unwrap();
    std::fs::write(dir.path().join("other_assets/private.png"),b"private").unwrap();
    let mut fields=BoardFields{portrait:Some(WorldSnapshot{kind:"character".into(),name:"Ада".into(),image_path:"other_assets/private.png".into(),..Default::default()}),..Default::default()};
    assert!(db.resolve_board_snapshot_asset("other_assets/private.png").is_err());
    let before=db.connection().total_changes();
    assert!(db.save_board_fields_verified(space,&initial,&fields).is_err());
    assert_eq!(db.connection().total_changes(),before);
    std::fs::write(dir.path().join("portrait.png"),b"fake image bytes").unwrap();
    fields.portrait.as_mut().unwrap().image_path=db.add_asset(dir.path().join("portrait.png")).unwrap();
    let card=db.save_board_fields_verified(space,&initial,&fields).unwrap();
    assert!(db.resolve_board_snapshot_asset(&fields.portrait.as_ref().unwrap().image_path).unwrap().unwrap().is_file());
    assert_ne!(card.extra_json,initial.extra_json);
}

#[cfg(unix)]
#[test]
fn rejects_symlink_folder_and_file_snapshot_assets(){
    use std::os::unix::fs::symlink;
    let dir=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(dir.path().join("own.nw")).unwrap();
    let other=dir.path().join("other_assets");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("private.png"),b"private").unwrap();
    let own=dir.path().join("own_assets");
    symlink(&other,&own).unwrap();
    assert!(db.resolve_board_snapshot_asset("own_assets/private.png").is_err());
    std::fs::remove_file(&own).unwrap();
    std::fs::create_dir(&own).unwrap();
    symlink(other.join("private.png"),own.join("alias.png")).unwrap();
    assert!(db.resolve_board_snapshot_asset("own_assets/alias.png").is_err());
}

#[test]
fn direct_image_file_preserves_metadata_and_is_reusable_after_reopen(){
    let dir=tempfile::tempdir().unwrap();
    let path=dir.path().join("direct.nw");
    let db=ProjectDatabase::open(&path).unwrap();
    let (space,board)=fixture(&db);
    let id=db.create_board_card(board,"Карточка","character",1.,2.).unwrap();
    let card=db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==id).unwrap();
    let fields=BoardFields{portrait:Some(WorldSnapshot{
        kind:"character".into(),name:"Ада".into(),description:"Описание".into(),
        short_description:"Описание кратко".into(),extra:json!({"appearance":"Серые глаза"}),..Default::default()
    }),..Default::default()};
    let card=db.save_board_fields_verified(space,&card,&fields).unwrap();
    let png=dir.path().join("first.png");
    let second=dir.path().join("other.png");
    image::RgbaImage::from_pixel(17,9,image::Rgba([1,2,3,200])).save(&png).unwrap();
    image::RgbaImage::from_pixel(17,9,image::Rgba([100,110,120,255])).save(&second).unwrap();
    let updated=db.set_board_field_image_verified(space,&card,BoardFieldTarget::Portrait,&png,false).unwrap();
    let first=BoardFields::read(&updated.extra_json).unwrap();
    let mut metadata=first.portrait.clone().unwrap();
    assert!(first.target_has_image(BoardFieldTarget::Portrait));
    let stored=metadata.image_path.clone();
    metadata.image_path.clear();
    assert_eq!(metadata,fields.portrait.unwrap());
    assert_eq!(updated.title,card.title);
    let image_bytes=std::fs::read(&png).unwrap();
    assert_eq!(std::fs::read(db.resolve_board_snapshot_asset(&stored).unwrap().unwrap()).unwrap(),image_bytes);
    let n=db.connection().total_changes();
    assert_eq!(db.set_board_field_image_verified(space,&updated,BoardFieldTarget::Portrait,&png,false).unwrap(),updated);
    assert_eq!(db.connection().total_changes(),n);
    assert!(db.set_board_field_image_verified(space,&updated,BoardFieldTarget::Portrait,&second,false).is_err());
    assert!(db.set_board_field_image_verified(space,&card,BoardFieldTarget::Portrait,&second,true).is_err());
    assert_eq!(std::fs::read_dir(dir.path().join("direct_assets")).unwrap().count(),1);
    let updated2=db.set_board_field_image_verified(space,&updated,BoardFieldTarget::Portrait,&second,true).unwrap();
    assert_eq!(std::fs::read_dir(dir.path().join("direct_assets")).unwrap().count(),2);
    drop(db);
    let db=ProjectDatabase::open(&path).unwrap();
    let reopened=db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==id).unwrap();
    assert_eq!(reopened,updated2);
    let new_fields=BoardFields::read(&reopened.extra_json).unwrap();
    assert_eq!(new_fields.portrait.as_ref().unwrap().name,"Ада");
    assert_ne!(new_fields.target_image_path(BoardFieldTarget::Portrait),Some(stored.as_str()));
    assert!(db.resolve_board_snapshot_asset(&stored).unwrap().unwrap().is_file()); // old/shared image retained
}

#[test]
fn direct_image_invalid_or_trigger_failed_has_no_asset_copy(){
    let dir=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(dir.path().join("invalid.nw")).unwrap();
    let (space,board)=fixture(&db);
    let id=db.create_board_card(board,"Условие","condition",1.,2.).unwrap();
    let card=db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==id).unwrap();
    let bad=dir.path().join("bad.png");
    let good=dir.path().join("good.png");
    let large=dir.path().join("large.png");
    std::fs::write(&bad,b"not a real png").unwrap();
    std::fs::File::create(&large).unwrap().set_len(16*1024*1024+1).unwrap();
    image::RgbaImage::from_pixel(8,6,image::Rgba([11,22,33,255])).save(&good).unwrap();
    let folder=dir.path().join("invalid_assets");
    for file in [&bad,&large] {
        assert!(db.set_board_field_image_verified(space,&card,BoardFieldTarget::ConditionContext,file,false).is_err());
    }
    assert!(db.set_board_field_image_verified(space,&card,BoardFieldTarget::DialogueLeft,&good,false).is_err());
    assert!(db.set_board_field_image_verified(space+1000,&card,BoardFieldTarget::ConditionContext,&good,false).is_err());
    assert!(!folder.exists());
    db.connection().execute_batch("CREATE TRIGGER reject_board_image AFTER UPDATE ON board_cards BEGIN UPDATE board_cards SET title='changed' WHERE id=NEW.id; END;").unwrap();
    assert!(db.set_board_field_image_verified(space,&card,BoardFieldTarget::ConditionContext,&good,false).is_err());
    assert!(!folder.exists());
    assert_eq!(db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==id).unwrap(),card);
    db.connection().execute_batch("DROP TRIGGER reject_board_image").unwrap();
    let saved=db.set_board_field_image_verified(space,&card,BoardFieldTarget::ConditionContext,&good,false).unwrap();
    let field=BoardFields::read(&saved.extra_json).unwrap().condition_context.unwrap();
    assert_eq!(field.kind,"image");
    assert!(field.name.is_empty()&&field.description.is_empty());
    assert!(db.resolve_board_snapshot_asset(&field.image_path).unwrap().unwrap().is_file());
}

#[test]
fn item_and_organization_image_slots_use_verified_storage_and_preserve_legacy_fields() {
    use BoardFieldTarget::*;
    let d=tempfile::tempdir().unwrap();
    let path=d.path().join("VisualSlots.nw");
    let db=ProjectDatabase::open(&path).unwrap();
    let (space,board)=fixture(&db);
    let p=d.path().join("first.png");let q=d.path().join("replace.png");
    image::RgbaImage::from_pixel(8,8,image::Rgba([32,94,152,255])).save(&p).unwrap();
    image::RgbaImage::from_pixel(9,8,image::Rgba([171,62,92,255])).save(&q).unwrap();
    let mut saved=Vec::new();
    for (index,kind,category,target,wrong) in [
        (0,"item","Предметы",ItemImage,OrganizationEmblem),
        (1,"organization","Организации",OrganizationEmblem,ItemImage)
    ]{
        let id=db.create_board_card(board,kind,kind,120.*index as f64,10.).unwrap();
        let raw=r#"{ "opaque" : { "keep" : 42 } }"#;
        db.update_board_card(id,&BoardCardPatch{extra_json:Some(raw.into()),..Default::default()}).unwrap();
        let old=db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==id).unwrap();
        assert_eq!(BoardFields::read(raw).unwrap().write(raw).unwrap(),raw);
        assert!(db.set_board_field_image_verified(space,&old,wrong,&p,false).is_err());
        assert_eq!(db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==id).unwrap(),old);
        let cat=db.list_categories().unwrap().into_iter().find(|c|c.name==category).unwrap();
        let object_id=db.create_world_object(cat.id,"Источник").unwrap();
        let object=db.get_world_object(object_id).unwrap().unwrap();
        // Copy first, then image only: the source name remains and no original object is modified.
        let copied=db.copy_world_to_board_field_verified(space,&old,&object,category,kind,target,false).unwrap();
        let image=db.set_board_field_image_verified(space,&copied,target,&p,false).unwrap();
        assert!(db.set_board_field_image_verified(space,&image,target,&q,false).is_err());
        assert!(db.set_board_field_image_verified(space,&old,target,&q,true).is_err());
        let replacement=db.set_board_field_image_verified(space,&image,target,&q,true).unwrap();
        let fields=BoardFields::read(&replacement.extra_json).unwrap();
        let snapshot=if kind=="item"{fields.item_image.as_ref().unwrap()}else{fields.organization_emblem.as_ref().unwrap()};
        assert_eq!(snapshot.name,"Источник");
        assert_eq!(db.get_world_object(object_id).unwrap().unwrap(),object);
        assert_eq!(std::fs::read(db.resolve_asset_path(&snapshot.image_path)).unwrap(),std::fs::read(&q).unwrap());
        assert_eq!(fields.image_paths().collect::<Vec<_>>(),[snapshot.image_path.as_str()]);
        assert_eq!(serde_json::from_str::<Value>(&replacement.extra_json).unwrap()["opaque"]["keep"],42);
        let explicit=serde_json::to_value(&fields).unwrap();
        let slot=if kind=="item"{"item_image"}else{"organization_emblem"};
        assert!(explicit[slot].is_object());
        assert!(explicit.get(if kind=="item"{"organization_emblem"}else{"item_image"}).is_none());
        let exported=game_export::snapshot(&db).unwrap();
        let card=exported["boards"].as_array().unwrap().iter().find(|b|b["id"]==board.to_string()).unwrap()["cards"].as_array().unwrap().iter().find(|c|c["id"]==id.to_string()).unwrap();
        assert!(card["board_fields"][slot]["image_asset_id"].as_str().is_some());
        assert!(card["board_fields"][slot].get("image_path").is_none());
        saved.push(replacement);
    }
    drop(db);
    let db=ProjectDatabase::open(&path).unwrap();
    assert_eq!(db.list_board_cards(board).unwrap(),saved);
}
