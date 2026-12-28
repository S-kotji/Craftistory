use serde_json::{json,Value};
use writer_world_core::{game_export::snapshot,ProjectDatabase};
use std::io::Write;

#[test]
fn export_all_existing_records_and_private_asset_ids() {
    let dir=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(dir.path().join("test.nw")).unwrap();
    let c=db.connection();
    c.execute_batch("INSERT INTO pages(id,node_type,title,sort_order) VALUES(9007199254740993,'folder','Папка',2);
        INSERT INTO pages(id,parent_id,node_type,title,content,sort_order) VALUES(9007199254740994,9007199254740993,'page','Глава','<p>Привет 🌍 <a href=\"writerworld-world://9007199254740995\">Герой</a><img src=\"C:/private/secret.png\"><a href=\"file:///home/person\">локальная</a></p>',0);
        INSERT INTO world_categories(id,name) VALUES(9007199254740996,'Тест');
        INSERT INTO world_objects(id,category_id,name,image_path,extra_json) VALUES(9007199254740995,9007199254740996,'Герой','C:/private/secret.png','{\"image_path\":\"C:/private/secret.png\",\"related_id\":9007199254740993}');
        INSERT INTO boards(id,title) VALUES(9007199254740997,'Сюжет');
        INSERT INTO pages(id,node_type,title,content) VALUES(9007199254740998,'page','Сюжет','ww:space:9007199254740997');
        INSERT INTO board_cards(id,board_id,card_type,title,content,extra_json,linked_object_type,linked_object_id) VALUES(9007199254740999,9007199254740997,'scene','Scene','Текст','{\"scene_goal\":\"событие\"}','world',9007199254740995);
        INSERT INTO board_cards(id,board_id,card_type,title) VALUES(9007199254741000,9007199254740997,'ending','Финал');
        INSERT INTO board_connections(id,board_id,source_card_id,target_card_id,label) VALUES(9007199254741001,9007199254740997,9007199254740999,9007199254741000,'далее');
        INSERT INTO story_variables(id,board_id,name) VALUES(9007199254741002,9007199254740997,'hero');
        INSERT INTO pages(id,node_type,title,content) VALUES(9007199254741003,'page','Атлас','ww:map:');").unwrap();
    c.execute("INSERT INTO project_meta(key,value) VALUES('map_workspace',?1)",[json!({"background_asset":"C:/private/secret.png","markers":[{"id":"a","title":"А","x":1,"y":2},{"id":"b","title":"Б","x":3,"y":4,"coordinate_anchor":"tip"}],"connections":[{"id":"c","source_id":"a","target_id":"b","world_object_id":9007199254740995_i64}]}).to_string()]).unwrap();
    let before=c.total_changes();
    let v=snapshot(&db).unwrap();
    assert_eq!(v,snapshot(&db).unwrap());
    assert_eq!(c.total_changes(),before);
    assert_eq!(v["format"],"worldwriter-game");
    let page=v["pages"].as_array().unwrap().iter().find(|p|p["id"]=="9007199254740994").unwrap();
    assert_eq!(page["parent_id"],"9007199254740993");
    assert!(page["text"].as_str().unwrap().contains("Привет 🌍"));
    assert!(page["html"].as_str().unwrap().contains("writerworld-world://9007199254740995"));
    assert!(page["html"].as_str().unwrap().contains("worldwriter-asset://"));
    let serialized=v.to_string();assert!(!serialized.contains("private"));assert!(!serialized.contains("file:///home/person"));
    assert_eq!(v["assets"].as_array().unwrap().len(),1);
    let b=v["boards"].as_array().unwrap().iter().find(|b|b["id"]=="9007199254740997").unwrap();
    assert_eq!(b["connections"][0]["source_card_id"],"9007199254740999");
    assert_eq!(b["variables"][0]["id"],"9007199254741002");
    assert_eq!(v["maps"][0]["routes"][0]["world_object_id"],"9007199254740995");
    assert_eq!(v["maps"][0]["markers"][0]["x"],90.0);
    assert_eq!(v["maps"][0]["page_id"],"9007199254741003");
    let other=ProjectDatabase::open(dir.path().join("other.nw")).unwrap();
    assert!(!snapshot(&other).unwrap().to_string().contains("9007199254740993"));
    if let Some(path)=std::env::var_os("WW_GAME_EXPORT_FIXTURE") {
        let mut file=std::fs::File::create(path).unwrap();serde_json::to_writer_pretty(&mut file,&v).unwrap();file.flush().unwrap();
    }
}

#[test]
fn malformed_map_and_duplicate_ids_rejected() {
    let dir=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(dir.path().join("test.nw")).unwrap();
    db.connection().execute("INSERT INTO project_meta(key,value) VALUES('map_workspace',?1)",[json!({"markers":[{"id":"test"},{"id":"test"}]}).to_string()]).unwrap();
    assert!(snapshot(&db).is_err());
    db.connection().execute("UPDATE project_meta SET value='invalid' WHERE key='map_workspace'",[]).unwrap();
    assert!(snapshot(&db).is_err());
}

#[test]
fn large_unicode_manuscript_keeps_text() {
    let dir=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(dir.path().join("test.nw")).unwrap();
    let text="Большой мир 🌍 acción 日本語. ".repeat(60000);
    db.connection().execute("INSERT INTO pages(node_type,title,content) VALUES('page','Huge',?1)",[format!("<p>{text}</p>")]).unwrap();
    let data=snapshot(&db).unwrap();
    let got=data["pages"].as_array().unwrap().iter().find(|p|p["title"]=="Huge").unwrap();
    assert_eq!(got["text"].as_str().unwrap().trim_end(),text.trim_end());
    let roundtrip:Value=serde_json::from_slice(&serde_json::to_vec(&data).unwrap()).unwrap();
    assert_eq!(roundtrip,data);
}

#[test]
fn linked_marker_roundtrip_and_export_rejects_missing_world_source(){
    use writer_world_core::map_model::MapData;
    let dir=tempfile::tempdir().unwrap();
    let path=dir.path().join("marker-link.nw");
    let db=ProjectDatabase::open(&path).unwrap();
    let category=db.list_categories().unwrap()[0].id;
    let object_id=9007199254740995_i64;
    db.connection().execute("INSERT INTO world_objects(id,category_id,name) VALUES(?1,?2,'Source')",[object_id,category]).unwrap();
    let mut map=MapData::default();
    let marker=map.add_world_marker("Source","location",12.5,-8.25,object_id).unwrap();
    map.add_marker("Unlinked","location",1.,2.);
    let (page,suffix)=db.create_map_file_verified(None,Some(map.to_value())).unwrap();
    db.set_active_map(&suffix);
    assert_eq!(MapData::load(&db).unwrap(),map);
    map.move_marker(&marker,51.,-4.);
    map.save_preserving_legacy(&db,Some(page)).unwrap();
    drop(db);
    let db=ProjectDatabase::open(&path).unwrap();
    db.set_active_map(&suffix);
    assert_eq!(MapData::load(&db).unwrap(),map);
    let before=db.connection().total_changes();
    let raw=db.get_project_setting(&format!("map_workspace{suffix}")).unwrap().unwrap();
    let result=snapshot(&db).unwrap();
    let m=result["maps"].as_array().unwrap().iter().find(|m|m["id"]==page.to_string()).unwrap();
    assert_eq!(m["markers"][0]["world_object_id"],"9007199254740995");
    assert_eq!(m["markers"][0]["x"],51.);
    assert!(m["markers"][1].get("world_object_id").is_none());
    assert_eq!(db.connection().total_changes(),before);
    assert_eq!(db.get_project_setting(&format!("map_workspace{suffix}")).unwrap().unwrap(),raw);
    db.delete_world_object(object_id).unwrap();
    let err=snapshot(&db).unwrap_err().to_string();
    assert!(err.contains("Метка ссылается на отсутствующий объект мира"),"{err}");
    assert_eq!(db.get_project_setting(&format!("map_workspace{suffix}")).unwrap().unwrap(),raw);
}
