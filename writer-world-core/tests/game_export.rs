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
    db.connection().execute("INSERT INTO project_meta(key,value) VALUES('map_workspace',?1)",[json!({"markers":[{"id":"test","x":1,"y":2},{"id":"test","x":3,"y":4}]}).to_string()]).unwrap();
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
    assert!(err.contains("отсутствует объект мира"),"{err}");
    assert!(err.contains(&format!("Карта #{page}"))&&err.contains(&marker)&&err.contains(&format!("#{object_id}"))&&err.contains("Source"),"{err}");
    assert_eq!(db.get_project_setting(&format!("map_workspace{suffix}")).unwrap().unwrap(),raw);
}

#[test]
fn export_excludes_retired_atlas_but_keeps_live_and_prefile_maps() {
    use writer_world_core::models::PageKind;
    let dir = tempfile::tempdir().unwrap();
    let db = ProjectDatabase::open(dir.path().join("retired-atlas.nw")).unwrap();
    let manuscript = db.create_page("Text", PageKind::Page, None).unwrap();
    let c = db.connection();
    // A real pre-file atlas, with unknown recovery data and legacy coordinates.
    let original = r#" { "background_asset":"legacy-bg.png", "markers":[
        {"id":"a","title":"Old A","x":1,"y":2},
        {"id":"b","title":"Old B","x":3,"y":4,"coordinate_anchor":"tip","future":42}],
        "connections":[{"id":"ab","source_id":"a","target_id":"b","title":"Old route"}],
        "future":{"weather":"rain"} } "#;
    c.execute("INSERT INTO project_meta(key,value) VALUES('map_workspace',?1)", [original]).unwrap();
    let stored = |key: &str| c.query_row("SELECT value FROM project_meta WHERE key=?1", [key],
        |r|r.get::<_, String>(0)).unwrap();
    let read = || {
        let before = c.total_changes();
        let pages = db.list_pages().unwrap();
        let out = snapshot(&db).unwrap();
        assert_eq!(snapshot(&db).unwrap(), out);
        assert_eq!(c.total_changes(), before, "export must not write");
        assert_eq!(db.list_pages().unwrap(), pages);
        assert_eq!(stored("map_workspace"), original, "preserve exact recovery metadata");
        out
    };
    let legacy = read();
    assert_eq!(legacy["maps"].as_array().unwrap().len(), 1);
    assert_eq!(legacy["maps"][0]["id"], "legacy");
    assert!(legacy["maps"][0]["page_id"].is_null());
    assert_eq!(legacy["maps"][0]["markers"][0]["x"], 90.0);
    assert_eq!(legacy["maps"][0]["routes"][0]["id"], "ab");
    assert_eq!(legacy["assets"].as_array().unwrap().len(), 1);
    db.set_project_setting("ww_first_map", &json!(false)).unwrap();
    assert_eq!(read(), legacy);

    // Creating the first map file binds the legacy data without rewriting it.
    let (first, suffix) = db.create_map_file_verified(None, None).unwrap();
    assert_eq!(suffix, "");
    assert_eq!(db.get_project_setting("ww_first_map").unwrap(), Some(json!(true)));
    let bound = read();
    assert_eq!(bound["maps"].as_array().unwrap().len(), 1);
    assert_eq!(bound["maps"][0]["id"], first.to_string());
    assert_eq!(bound["maps"][0]["page_id"], first.to_string());
    assert_eq!(bound["maps"][0]["markers"], legacy["maps"][0]["markers"]);
    assert_eq!(bound["maps"][0]["routes"], legacy["maps"][0]["routes"]);
    assert_eq!(bound["assets"], legacy["assets"]);

    let second_raw = json!({"background_asset":"second-bg.png","markers":[
        {"id":"current","title":"Current","x":25,"y":-8,"coordinate_anchor":"tip"}]});
    let (second, suffix) = db.create_map_file_verified(None, None).unwrap();
    let second_key = format!("map_workspace{suffix}");
    db.set_project_setting(&second_key, &second_raw).unwrap();
    let second_stored = stored(&second_key);
    let both = read();
    assert_eq!(both["maps"].as_array().unwrap().len(), 2);
    assert_eq!(both["assets"].as_array().unwrap().len(), 2);
    assert_eq!(both["maps"][0], bound["maps"][0]);
    assert_eq!(both["maps"][1]["id"], second.to_string());
    assert_eq!(both["maps"][1]["markers"][0]["id"], "current");
    assert_eq!(both["maps"][1]["markers"][0]["x"], 25.0);

    // Use the same verified page deletion path as the UI. Retained metadata
    // must not appear as a second map or resurrect after the last file is gone.
    let scope = db.page_delete_scope(first).unwrap();
    db.delete_page_confirmed(first, manuscript, &scope).unwrap();
    let remaining = read();
    assert_eq!(remaining["maps"], json!([both["maps"][1]]));
    assert_eq!(remaining["assets"].as_array().unwrap().len(), 1);
    assert_eq!(stored(&second_key), second_stored);
    let scope = db.page_delete_scope(second).unwrap();
    db.delete_page_confirmed(second, manuscript, &scope).unwrap();
    // A correctly parsed boolean marker should not depend on JSON whitespace.
    c.execute("UPDATE project_meta SET value=' true ' WHERE key='ww_first_map'", []).unwrap();
    let retired = read();
    assert_eq!(retired["maps"], json!([]));
    assert_eq!(retired["assets"], json!([]));
    assert_eq!(stored("ww_first_map"), " true ");
    assert_eq!(stored(&second_key), second_stored);
    assert!(!retired.to_string().contains("Old route"));

    // Even an unreadable retired recovery record is not a live export input.
    // The existing malformed_map_and_duplicate_ids_rejected test still covers
    // strict validation of actual, pre-retirement map data.
    c.execute("UPDATE project_meta SET value='unreadable recovery' WHERE key='map_workspace'", []).unwrap();
    let before = c.total_changes();
    assert_eq!(snapshot(&db).unwrap(), retired);
    assert_eq!(stored("map_workspace"), "unreadable recovery");
    assert_eq!(stored("ww_first_map"), " true ");
    assert_eq!(c.total_changes(), before);
}

#[test]
fn export_rejects_missing_or_wrong_kind_manuscript_targets_without_rewriting() {
    let dir=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(dir.path().join("links.nw")).unwrap();
    let c=db.connection();
    c.execute_batch("INSERT INTO pages(id,node_type,title) VALUES(1001,'page','Source'),(1002,'page','Target'),(1003,'folder','Folder');
        INSERT INTO boards(id,title) VALUES(1004,'Board');
        INSERT INTO pages(id,node_type,title,content) VALUES(1005,'page','Board','ww:space:1004'),(1006,'page','Map','ww:map:');
        INSERT INTO world_categories(id,name) VALUES(1007,'Characters');
        INSERT INTO world_objects(id,category_id,name) VALUES(9007199254740993,1007,'Person');").unwrap();
    let set = |html:&str| { c.execute("UPDATE pages SET content=?1 WHERE id=1001",[html]).unwrap(); };
    let read = || c.query_row("SELECT content FROM pages WHERE id=1001",[],|r|r.get::<_,String>(0)).unwrap();
    let valid=r#"<p><a href='writerworld-page://1002'>Page</a><a href='writerworld-object://9007199254740993'>Legacy</a><a href='writerworld-world://9007199254740993'>World</a><a href='file:///secret'>Private text</a></p>"#;
    set(valid);
    let before=c.total_changes();
    let output=snapshot(&db).unwrap();
    let page=output["pages"].as_array().unwrap().iter().find(|p|p["id"]=="1001").unwrap();
    for link in ["writerworld-page://1002","writerworld-object://9007199254740993","writerworld-world://9007199254740993"] {
        assert!(page["html"].as_str().unwrap().contains(link));
    }
    assert!(!page["html"].as_str().unwrap().contains("file:///secret"));
    assert!(page["text"].as_str().unwrap().contains("Private text"));
    assert_eq!(read(),valid);assert_eq!(c.total_changes(),before);
    for (scheme,target) in [("page",1003),("page",1005),("page",1006),("page",9999),("world",9999),("object",9999)] {
        let html=format!("<table><tr><td><p><a href='writerworld-{scheme}://{target}'>Сохраняемый текст</a></p></td></tr></table>");
        set(&html);let before=c.total_changes();
        let error=snapshot(&db).unwrap_err().to_string();
        assert!(error.contains("#1001")&&error.contains(&format!("#{target}")),"{error}");
        assert_eq!(read(),html);assert_eq!(c.total_changes(),before);
    }
    set(valid);
    c.execute("DELETE FROM pages WHERE id=1002",[]).unwrap();
    let before=c.total_changes();
    let error=snapshot(&db).unwrap_err().to_string();
    assert!(error.contains("#1001")&&error.contains("#1002"),"{error}");
    assert_eq!(read(),valid);assert_eq!(c.total_changes(),before);
}

#[test]
fn export_requires_folder_parents_and_acyclic_hierarchy() {
    let dir=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(dir.path().join("tree.nw")).unwrap();
    let c=db.connection();
    c.execute_batch("INSERT INTO pages(id,node_type,title) VALUES(1011,'folder','A'),(1012,'folder','B'),(1013,'page','Text');
        UPDATE pages SET parent_id=1011 WHERE id=1012; UPDATE pages SET parent_id=1012 WHERE id=1013;").unwrap();
    let before=c.total_changes();let output=snapshot(&db).unwrap();
    assert_eq!(c.total_changes(),before);
    assert_eq!(output["pages"].as_array().unwrap().iter().find(|p|p["id"]=="1013").unwrap()["parent_id"],"1012");
    let parent = |id:i64|c.query_row("SELECT parent_id FROM pages WHERE id=?1",[id],|r|r.get::<_,Option<i64>>(0)).unwrap();
    let reject = |id:i64,new_parent:i64,needle:&str| {
        let old=parent(id);
        c.execute("UPDATE pages SET parent_id=?1 WHERE id=?2",[new_parent,id]).unwrap();
        let before=c.total_changes();
        let error=snapshot(&db).unwrap_err().to_string();
        assert!(error.contains(needle),"{error}");
        assert_eq!(parent(id),Some(new_parent));assert_eq!(c.total_changes(),before);
        c.execute("UPDATE pages SET parent_id=?1 WHERE id=?2",rusqlite::params![old,id]).unwrap();
    };
    reject(1012,1013,"родитель #1013");
    reject(1011,1011,"Цикл вложенности папок");
    reject(1011,1012,"Цикл вложенности папок");
    c.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
    reject(1013,9099,"отсутствующую папку #9099");
    c.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    assert_eq!(snapshot(&db).unwrap(),output);
}

#[test]
fn export_validates_only_recognized_recipe_links_in_native_and_string_arrays() {
    let dir=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(dir.path().join("recipes.nw")).unwrap();
    let c=db.connection();
    c.execute_batch("INSERT INTO world_categories(id,name) VALUES(1021,'Тестовые крафты'),(1022,'Custom fields'),(1023,'Предметы и крафты');
        INSERT INTO world_objects(id,category_id,name) VALUES(1024,1021,'Рецепт'),(1025,1022,'Custom'),(1026,1023,'Item'),(9007199254740993,1022,'Resource');").unwrap();
    let set = |id:i64,raw:&str|c.execute("UPDATE world_objects SET extra_json=?1 WHERE id=?2",rusqlite::params![raw,id]).unwrap();
    let broken=r#"{"ingredients":[{"resource_id":9999,"quantity":1}],"extra":{"resource_id":9999}}"#;
    set(1025,broken);set(1026,broken); // unrecognized category/precedence: arbitrary metadata, not typed recipes
    let read = ||c.query_row("SELECT extra_json FROM world_objects WHERE id=1024",[],|r|r.get::<_,String>(0)).unwrap();
    let valid=json!({"ingredients":[{"resource_id":9007199254740993_i64,"quantity":2},{"object_id":"9007199254740993","amount":"3"},{"name":"Незавершённое имя","quantity":1}],"custom":{"resource_id":9999}});
    for raw in [valid.to_string(),json!({"ingredients":valid["ingredients"].to_string()}).to_string(),json!({"ingredients":"Свободный старый текст"}).to_string(),json!({"ingredients":{"name":2}}).to_string()] {
        set(1024,&raw);let before=c.total_changes();
        let output=snapshot(&db).unwrap();
        assert_eq!(c.total_changes(),before);assert_eq!(read(),raw);
        let custom=output["world_objects"].as_array().unwrap().iter().find(|o|o["id"]=="1025").unwrap();
        let extra:Value=serde_json::from_str(custom["extra_json"].as_str().unwrap()).unwrap();assert_eq!(extra["ingredients"][0]["resource_id"],"9999");
    }
    for (ingredient,needle) in [(json!({"resource_id":9999,"quantity":1}),"ресурс #9999"),(json!({"object_id":"9999","count":1}),"ресурс #9999"),(json!({"resource_id":true,"quantity":1}),"Некорректный ID ресурса")] {
        let list=json!([ingredient]);
        for ingredients in [list.clone(),Value::String(list.to_string())] {
            let raw=json!({"ingredients":ingredients,"opaque":{"resource_id":9999}}).to_string();
            set(1024,&raw);let before=c.total_changes();
            let error=snapshot(&db).unwrap_err().to_string();
            assert!(error.contains("#1024")&&error.contains(needle),"{error}");
            assert_eq!(c.total_changes(),before);assert_eq!(read(),raw);
        }
    }
    set(1024,&valid.to_string());
    db.delete_world_object(9007199254740993).unwrap();
    let before=c.total_changes();
    assert!(snapshot(&db).unwrap_err().to_string().contains("#9007199254740993"));
    assert_eq!(c.total_changes(),before);
}

#[test]
fn export_route_world_id_requires_marker_compatible_positive_exact_ids() {
    let dir=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(dir.path().join("routes.nw")).unwrap();
    let c=db.connection();
    let category=db.list_categories().unwrap()[0].id;
    c.execute("INSERT INTO world_objects(id,category_id,name) VALUES(9007199254740993,?1,'Source')",[category]).unwrap();
    c.execute("INSERT INTO pages(id,node_type,title,content) VALUES(1041,'page','Map','ww:map:')",[]).unwrap();
    for target in [Value::Null,json!(9007199254740993_i64),json!("9007199254740993"),json!(false),json!(1.5),json!(0),json!(""),json!("+1"),json!("01"),json!({}),json!(9999)] {
        let workspace=json!({"markers":[{"id":"a","x":1,"y":2},{"id":"b","x":3,"y":4}],"connections":[{"id":"my-route","source_id":"a","target_id":"b","world_object_id":target}],"legacy":"keep"}).to_string();
        c.execute("INSERT INTO project_meta(key,value) VALUES('map_workspace',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[&workspace]).unwrap();
        let before=c.total_changes();let out=snapshot(&db);
        match &target {
            Value::Null=>assert!(out.unwrap()["maps"][0]["routes"][0]["world_object_id"].is_null()),
            v if *v==json!(9007199254740993_i64)||*v==json!("9007199254740993")=>assert_eq!(out.unwrap()["maps"][0]["routes"][0]["world_object_id"],"9007199254740993"),
            _=>{let error=out.unwrap_err().to_string();assert!(error.contains("#1041")&&error.contains("my-route"),"{error}");},
        }
        assert_eq!(c.query_row("SELECT value FROM project_meta WHERE key='map_workspace'",[],|r|r.get::<_,String>(0)).unwrap(),workspace);
        assert_eq!(c.total_changes(),before);
    }
}

#[test]
fn unsupported_marker_encodings_never_export_as_default_markers() {
    let dir=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(dir.path().join("map-encoding.nw")).unwrap();
    let c=db.connection();
    let base=json!({"id":"a","title":"A","x":1,"y":2,"coordinate_anchor":"tip"});
    for (field,value) in [("id",json!(99)),("x",json!("99")),("y",json!(null)),
        ("coordinate_anchor",json!("unknown")),("kind",json!("future")),("title",json!(false)),
        ("world_object_id",json!("01")),("color",json!("#123")),("image_path",json!([1]))] {
        let mut bad=base.clone();bad[field]=value;
        let raw=format!(" \n{} \n",json!({"markers":[bad],"future":true}));
        c.execute("INSERT INTO project_meta(key,value) VALUES('map_workspace',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[&raw]).unwrap();
        let before=c.total_changes();
        assert!(snapshot(&db).is_err(),"{raw}");
        assert_eq!(c.total_changes(),before);
        assert_eq!(c.query_row("SELECT value FROM project_meta WHERE key='map_workspace'",[],|r|r.get::<_,String>(0)).unwrap(),raw);
    }
    // A recognized legacy empty anchor still migrates exactly once for export.
    let mut legacy=base;legacy["coordinate_anchor"]=json!("");
    let raw=json!({"markers":[legacy]});
    db.set_project_setting("map_workspace",&raw).unwrap();
    let out=snapshot(&db).unwrap();
    assert_eq!(out["maps"][0]["markers"][0]["x"],90.);
    assert_eq!(out["maps"][0]["markers"][0]["y"],21.);
    assert_eq!(db.get_project_setting("map_workspace").unwrap(),Some(raw));
}
