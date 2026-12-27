use writer_world_core::{models::{PageKind,PagePatch},storage::ProjectDatabase};

#[test]
fn ink_is_separate_verified_and_cascades_with_page(){
    let dir=tempfile::tempdir().unwrap();
    let path=dir.path().join("test.nw");
    let db=ProjectDatabase::open(&path).unwrap();
    let id=db.create_page("Manuscript",PageKind::Page,None).unwrap();
    db.update_page(id,&PagePatch{content:Some("<p>Some <a href='test'>text</a></p>".into()),..Default::default()}).unwrap();
    let page=db.get_page(id).unwrap().unwrap();
    let a=r#"{"version":1,"pages":[]}"#;
    let b=r#"{"version":1,"pages":[1]}"#;
    db.save_page_ink_verified(id,None,a).unwrap();
    assert_eq!(db.get_page(id).unwrap().unwrap(),page);
    assert_eq!(db.get_page_ink_raw(id).unwrap().as_deref(),Some(a));
    let peer=ProjectDatabase::open(&path).unwrap();
    peer.save_page_ink_verified(id,Some(a),b).unwrap();
    assert!(db.save_page_ink_verified(id,Some(a),a).is_err());
    assert_eq!(db.get_page_ink_raw(id).unwrap().as_deref(),Some(b));
    db.connection().execute_batch("CREATE TRIGGER ink_rewrite AFTER UPDATE ON manuscript_ink BEGIN UPDATE manuscript_ink SET layer='rewrite' WHERE page_id=new.page_id; END;").unwrap();
    assert!(db.save_page_ink_verified(id,Some(b),a).is_err());
    assert_eq!(db.get_page_ink_raw(id).unwrap().as_deref(),Some(b));
    assert_eq!(db.get_page(id).unwrap().unwrap(),page);
    db.connection().execute_batch("DROP TRIGGER ink_rewrite").unwrap();
    let copy=db.duplicate_page(id,"Copy").unwrap();
    assert_eq!(db.get_page_ink_raw(copy).unwrap().as_deref(),Some(b));
    let before=db.list_pages().unwrap();
    db.connection().execute_batch("CREATE TRIGGER ink_duplicate_rewrite AFTER INSERT ON manuscript_ink BEGIN UPDATE manuscript_ink SET layer='rewrite' WHERE page_id=new.page_id; END;").unwrap();
    assert!(db.duplicate_page(id,"Rejected copy").is_err());
    assert_eq!(db.list_pages().unwrap(),before);
    db.connection().execute_batch("DROP TRIGGER ink_duplicate_rewrite").unwrap();
    db.connection().execute("DELETE FROM pages WHERE id=?1",[id]).unwrap();
    assert!(db.get_page_ink_raw(id).unwrap().is_none());
    assert!(db.save_page_ink_verified(id,None,a).is_err());
}
