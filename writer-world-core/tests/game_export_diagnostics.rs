use serde_json::{json,Value};
use writer_world_core::{game_export::snapshot,ProjectDatabase};
const BOARD:i64=9007199254741011;
const CARD:i64=9007199254741012;
const TARGET:i64=9007199254741013;
const EDGE:i64=9007199254741014;
const MAP:i64=9007199254741015;
const WORLD:i64=9007199254741016;
const MISSING:i64=9007199254741017;
const OTHER_BOARD:i64=9007199254741018;
const OTHER_CARD:i64=9007199254741019;
const OTHER_MAP:i64=9007199254741020;
const KEY:&str="map_workspace:9007199254741015";

fn fixture()->(tempfile::TempDir,ProjectDatabase){
    let d=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(d.path().join("export.nw")).unwrap();
    let c=db.connection();
    let category=db.list_categories().unwrap()[0].id;
    c.execute("INSERT INTO world_objects(id,category_id,name) VALUES(?1,?2,'Объект')",[WORLD,category]).unwrap();
    for b in [BOARD,OTHER_BOARD]{c.execute("INSERT INTO boards(id,title) VALUES(?1,'Одинаковая')",[b]).unwrap();}
    for (id,board) in [(CARD,BOARD),(TARGET,BOARD),(OTHER_CARD,OTHER_BOARD)]{
        c.execute("INSERT INTO board_cards(id,board_id,card_type,title,linked_object_type,linked_object_id) VALUES(?1,?2,'character','Герой','world',?3)",[id,board,WORLD]).unwrap();
    }
    c.execute("INSERT INTO board_connections(id,board_id,source_card_id,target_card_id,label) VALUES(?1,?2,?3,?4,'Дорога')",[EDGE,BOARD,CARD,TARGET]).unwrap();
    c.execute("INSERT INTO pages(id,node_type,title,content) VALUES(?1,'page','Атлас',?2)",rusqlite::params![OTHER_MAP,"ww:map:"]).unwrap();
    c.execute("INSERT INTO pages(id,node_type,title,content) VALUES(?1,'page','Атлас',?2)",rusqlite::params![MAP,format!("ww:map::{MAP}")]).unwrap();
    let raw=json!({"markers":[
        {"id":"marker-a","title":"Порт","kind":"location","x":1,"y":2,"world_object_id":WORLD},
        {"id":"marker-b","title":"Порт","kind":"location","x":3,"y":4,"world_object_id":WORLD}],
        "connections":[{"id":"route-r","title":"Тропа","source_id":"marker-a","target_id":"marker-b","world_object_id":WORLD}],
        "future":{"stay":true}});
    db.set_project_setting("map_workspace",&raw).unwrap();
    db.set_project_setting(KEY,&raw).unwrap();
    (d,db)
}
fn raw(db:&ProjectDatabase)->Value{db.get_project_setting(KEY).unwrap().unwrap()}
fn expect_context(db:&ProjectDatabase,tokens:&[&str]){
    let before=db.connection().total_changes();
    let map_before=db.get_project_setting_raw(KEY).unwrap();
    let err=snapshot(db).unwrap_err().to_string();
    assert_eq!(db.connection().total_changes(),before,"export must not repair or modify project");
    assert_eq!(db.get_project_setting_raw(KEY).unwrap(),map_before);
    for token in tokens{assert!(err.contains(token),"missing {token:?} in diagnostic {err:?}");}
    assert!(err.contains("Проверьте"),"missing actionable recommendation: {err}");
    assert!(!err.contains("C:/private"),"raw private payload leaked: {err}");
}
#[test]
fn export_diagnostic_names_duplicate_board_card_and_exact_missing_world_id(){
    let (_d,db)=fixture();let good=snapshot(&db).unwrap();
    db.connection().execute("UPDATE board_cards SET linked_object_id=?2 WHERE id=?1",[CARD,MISSING]).unwrap();
    expect_context(&db,&["Одинаковая","Герой",&BOARD.to_string(),&CARD.to_string(),&MISSING.to_string(),"объект"]);
    db.connection().execute("UPDATE board_cards SET linked_object_id=?2 WHERE id=?1",[CARD,WORLD]).unwrap();
    assert_eq!(snapshot(&db).unwrap(),good);
}
#[test]
fn export_diagnostic_names_duplicate_map_marker_and_exact_missing_world_id(){
    let (_d,db)=fixture();let good=snapshot(&db).unwrap();
    let original=raw(&db);let mut broken=original.clone();
    broken["markers"][1]["world_object_id"]=json!(MISSING);
    db.set_project_setting(KEY,&broken).unwrap();
    expect_context(&db,&["Атлас","Порт",&MAP.to_string(),"marker-b",&MISSING.to_string(),"объект"]);
    db.set_project_setting(KEY,&original).unwrap();
    assert_eq!(snapshot(&db).unwrap(),good);
}
#[test]
fn export_diagnostic_names_missing_board_edge_endpoints_with_legacy_orphan(){
    let (_d,db)=fixture();let good=snapshot(&db).unwrap();
    let c=db.connection();
    // Legacy/import can contain an orphan; the normal FK-protected editor
    // can't create one. Exercise both sides without changing export rules.
    c.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
    for (source,target) in [(CARD,MISSING),(MISSING,TARGET)]{
        c.execute("UPDATE board_connections SET source_card_id=?2,target_card_id=?3 WHERE id=?1",[EDGE,source,target]).unwrap();
        expect_context(&db,&["Одинаковая","Дорога",&BOARD.to_string(),&EDGE.to_string(),&source.to_string(),&target.to_string(),"карточк"]);
    }
    c.execute("UPDATE board_connections SET source_card_id=?2,target_card_id=?3 WHERE id=?1",[EDGE,CARD,TARGET]).unwrap();
    c.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    assert_eq!(snapshot(&db).unwrap(),good);
}
#[test]
fn export_diagnostic_names_route_and_both_missing_marker_endpoint_ids(){
    let (_d,db)=fixture();let good=snapshot(&db).unwrap();
    let original=raw(&db);
    for (source,target) in [("marker-a","missing-marker"),("missing-marker","marker-b")]{
        let mut broken=original.clone();broken["connections"][0]["source_id"]=json!(source);broken["connections"][0]["target_id"]=json!(target);
        db.set_project_setting(KEY,&broken).unwrap();
        expect_context(&db,&["Атлас","Тропа",&MAP.to_string(),"route-r",source,target,"метк"]);
    }
    db.set_project_setting(KEY,&original).unwrap();assert_eq!(snapshot(&db).unwrap(),good);
}
#[test]
fn export_diagnostic_names_malformed_world_reference_without_leaking_payload(){
    let (_d,db)=fixture();let good=snapshot(&db).unwrap();
    let original=raw(&db);
    for malformed in [json!("C:/private/secret"),json!(1.25),json!("01")]{
        let mut broken=original.clone();broken["markers"][1]["world_object_id"]=malformed.clone();
        db.set_project_setting(KEY,&broken).unwrap();
        expect_context(&db,&["Атлас","Порт",&MAP.to_string(),"marker-b","world_object_id"]);
        broken=original.clone();broken["connections"][0]["world_object_id"]=malformed;
        db.set_project_setting(KEY,&broken).unwrap();
        expect_context(&db,&["Атлас","Тропа",&MAP.to_string(),"route-r","world_object_id"]);
    }
    db.set_project_setting(KEY,&original).unwrap();
    db.connection().execute("UPDATE board_cards SET linked_object_id='C:/private/secret' WHERE id=?1",[CARD]).unwrap();
    expect_context(&db,&["Одинаковая","Герой",&BOARD.to_string(),&CARD.to_string(),"linked_object_id"]);
    db.connection().execute("UPDATE board_cards SET linked_object_id=?2 WHERE id=?1",[CARD,WORLD]).unwrap();
    assert_eq!(snapshot(&db).unwrap(),good);
}
#[test]
fn export_diagnostic_names_route_world_target_and_keeps_same_valid_snapshot(){
    let (_d,db)=fixture();let good=snapshot(&db).unwrap();
    let original=raw(&db);let mut broken=original.clone();
    broken["connections"][0]["world_object_id"]=json!(MISSING);
    db.set_project_setting(KEY,&broken).unwrap();
    expect_context(&db,&["Атлас","Тропа",&MAP.to_string(),"route-r",&MISSING.to_string(),"объект"]);
    db.set_project_setting(KEY,&original).unwrap();assert_eq!(snapshot(&db).unwrap(),good);
}
#[test]
fn export_nested_generated_fallback_and_endpoint_diagnostics_keep_authored_names_literal(){
    use writer_world_core::{Error,error::{DiagnosticArg,DiagnosticCode}};
    let (_d,db)=fixture();let good=snapshot(&db).unwrap();let original=raw(&db);
    db.connection().execute("UPDATE pages SET title='Карта' WHERE id=?1",[MAP]).unwrap();
    let mut broken=original.clone();
    broken["connections"][0]["title"]=json!("Без названия"); // actual author data, not a generated fallback
    broken["connections"][0]["source_id"]=json!("");
    broken["connections"][0]["target_id"]=json!("marker-b");
    db.set_project_setting(KEY,&broken).unwrap();
    let e=snapshot(&db).unwrap_err();
    assert!(e.to_string().contains("отсутствует метка (источник); #без ID → #marker-b. «Карта» / «Без названия»"));
    let Error::Validation(msg)=e else{panic!("expected typed validation")};
    let p=msg.presentation().unwrap();
    assert_eq!(p.code,DiagnosticCode::CoreExportRouteMissingMarker);
    let arg=|key| &p.args.iter().find(|(k,_)|*k==key).unwrap().1;
    assert!(matches!(arg("missing"),DiagnosticArg::Catalog(inner) if inner.code==DiagnosticCode::CoreMissingRouteSource));
    assert!(matches!(arg("p0"),DiagnosticArg::Catalog(inner) if inner.code==DiagnosticCode::CoreDiagnosticWithoutId));
    assert_eq!(arg("map_title"),&DiagnosticArg::Literal("Карта".into()));
    assert_eq!(arg("route_title"),&DiagnosticArg::Literal("Без названия".into()));
    broken["connections"][0]["title"]=json!("");
    broken["connections"][0]["target_id"]=json!("missing");
    db.set_project_setting(KEY,&broken).unwrap();
    let Error::Validation(msg)=snapshot(&db).unwrap_err() else{panic!("expected typed validation")};
    let p=msg.presentation().unwrap();
    assert!(p.args.iter().any(|(k,v)| *k=="missing"&&matches!(v,DiagnosticArg::Catalog(inner) if inner.code==DiagnosticCode::CoreMissingRouteBothEnds)));
    assert!(p.args.iter().any(|(k,v)| *k=="route_title"&&matches!(v,DiagnosticArg::Catalog(inner) if inner.code==DiagnosticCode::CoreDiagnosticUntitled)));
    db.connection().execute("UPDATE pages SET title='Атлас' WHERE id=?1",[MAP]).unwrap();
    db.set_project_setting(KEY,&original).unwrap();
    assert_eq!(snapshot(&db).unwrap(),good);
}
