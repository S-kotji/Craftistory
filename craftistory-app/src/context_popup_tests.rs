use super::*;
use iced::widget::canvas::Program;

fn send(app: &mut App, msg: Message) {
    let _ = app.update(msg);
}

fn fixture() -> (tempfile::TempDir, App, i64, Vec<i64>, i64) {
    let dir = tempfile::tempdir().unwrap();
    let db = ProjectDatabase::open(dir.path().join("Контекст.nw")).unwrap();
    let page_id = db.create_page("Рукопись", PageKind::Page, None).unwrap();
    let board = db.get_default_board().unwrap().unwrap().id;
    let cards: Vec<i64> = [
        ("scene", 40., 32.), ("ending", 600., 32.), ("jump", 40., 210.),
        ("choice", 600., 210.), ("note", 40., 400.),
    ].into_iter().map(|(kind,x,y)| db.create_board_card(board,kind,kind,x,y).unwrap()).collect();
    let edge = db.create_board_connection(board, cards[0], cards[1], &ConnectionSpec {
        connection_type: "next".into(), label: "К финалу".into(),
        source_anchor: "right".into(), target_anchor: "left".into(),
    }).unwrap();
    let (mut app, _) = App::new();
    app.project = Some(OpenProject { db, page_id });
    app.main_window_id = Some(iced::window::Id::unique());
    app.show_tab(TabKind::Board);
    (dir, app, board, cards, edge)
}

fn key(app: &mut App, named: Named) {
    let id = app.main_window_id.unwrap();
    send(app, Message::Key(id, Key::Named(named), Modifiers::default(), None));
}

fn board_right_press(app: &mut App, bounds: Rectangle, viewport_click: Point) {
    let canvas = GraphCanvas {
        locale:app.settings.language,cards: &app.graph_cards, edges: &app.graph_edges, selected: app.selected,
        zoom: app.board_zoom, viewport: &app.board_viewport, offset: app.graph_offset, pan_active: false,native_surface:None,
        image_handles: &app.graph_image_handles,snapshot_images:&app.graph_snapshot_images,adaptive_displays:&app.graph_adaptive_displays,dragged_world_kind:None, port_from: None, port_pointer: None,
        port_anchor: None, choice_label: None, pending_target_anchor: None, drag_active: false,
        link_mode: app.link_mode, selected_edge: app.selected_edge, multi: &app.board_multi, band: None,
    };
    let (status, msg) = canvas.update(
        &mut GraphCanvasState::default(),
        canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)),
        bounds, mouse::Cursor::Available(viewport_click),
    );
    assert_eq!(status, event::Status::Captured);
    send(app, msg.unwrap());
}

#[test]
fn board_actual_right_click_targets_cards_edges_and_empty_even_when_global_cursor_is_stale() {
    let (_dir, mut app, _board, cards, edge) = fixture();
    let bounds = Rectangle { x: 130., y: 94., width: 1100., height: 660. };
    app.cursor_pos = (2., 3.);
    app.graph_offset = (35., 25.);
    for zoom in [0.46, 0.71, 1.0, 1.25] {
        app.board_zoom = zoom;
        let screen = |model: Point| {
            let at = graph_model_to_screen(model, zoom, (35., 25.));
            Point::new(bounds.x + at.x, bounds.y + at.y)
        };
        for (i,id) in cards.iter().copied().enumerate() {
            let c = app.graph_cards.iter().find(|c| c.id == id).unwrap();
            let at = screen(Point::new(c.x as f32 + 35., c.y as f32 + 30.));
            board_right_press(&mut app, bounds, at);
            assert_eq!(app.ctx, Some(CtxMenu::BoardCard(id)));
            assert_eq!(app.ctx_pos, (at.x, at.y));
            assert_eq!(app.selected, Some(id));
            assert_eq!(app.selected_edge, None);
            let options = app.context_entries().unwrap();
            assert_eq!(options.iter().any(|(s,_)| s == "Добавить выбор"), matches!(i, 2 | 3));
            assert!(options.iter().any(|(s,_)| s == "Удалить карточку"));
            send(&mut app, Message::CtxClose);
        }
        let src = app.graph_cards.iter().find(|card| card.id == cards[0]).unwrap();
        let dst = app.graph_cards.iter().find(|card| card.id == cards[1]).unwrap();
        let start = graph_anchor_point(src, "right");
        let end = graph_anchor_point(dst, "left");
        let (c1,c2) = edge_curve_for_anchors(start,end,"right","left",40.);
        let at = screen(bezier_point(start,c1,c2,end,0.5));
        board_right_press(&mut app,bounds,at);
        assert_eq!(app.ctx,Some(CtxMenu::BoardEdge(edge)));
        assert_eq!(app.ctx_pos,(at.x,at.y));
        assert_eq!(app.selected_edge,Some(edge));
        assert_eq!(app.selected,None);
        assert!(app.board_multi.is_empty());
        send(&mut app,Message::CtxClose);

        let at = Point::new(bounds.x + bounds.width - 1., bounds.y + bounds.height - 1.);
        board_right_press(&mut app,bounds,at);
        assert_eq!(app.ctx,Some(CtxMenu::BoardEmpty));
        assert_eq!(app.ctx_pos,(at.x,at.y));
        send(&mut app,Message::CtxClose);
    }
}

#[test]
fn board_popup_owns_delete_backspace_and_escape_without_changing_selection_or_link_mode() {
    let (_dir, mut app, board, cards, edge) = fixture();
    for menu in [CtxMenu::BoardEmpty, CtxMenu::BoardCard(cards[2]), CtxMenu::BoardEdge(edge)] {
        send(&mut app, Message::CtxOpen(CtxMenu::BoardCard(cards[0])));
        send(&mut app, Message::CtxOpen(menu.clone()));
        let selection = (app.selected, app.selected_edge, app.board_multi.clone());
        app.link_mode = true;
        app.link_from = Some(cards[0]);
        key(&mut app, Named::Delete);
        key(&mut app, Named::Backspace);
        let db = &app.project.as_ref().unwrap().db;
        assert_eq!(db.list_board_cards(board).unwrap().len(),cards.len());
        assert_eq!(db.list_board_connections(board).unwrap().len(),1);
        assert_eq!(app.ctx,Some(menu));
        key(&mut app, Named::Escape);
        assert_eq!(app.ctx,None);
        assert_eq!((app.selected,app.selected_edge,app.board_multi.clone()),selection);
        assert!(app.link_mode);
        assert_eq!(app.link_from,Some(cards[0]));
    }
    app.cancel_board_link();
    send(&mut app, Message::CtxOpen(CtxMenu::BoardCard(cards[3])));
    send(&mut app, Message::CtxClose);
    key(&mut app, Named::Delete);
    assert_eq!(app.project.as_ref().unwrap().db.list_board_cards(board).unwrap().len(),cards.len());
    let request = app.pending_board_delete.as_ref().unwrap().request;
    send(&mut app, Message::BoardDeleteAccept(request));
    let db = &app.project.as_ref().unwrap().db;
    let remaining = db.list_board_cards(board).unwrap();
    assert_eq!(remaining.len(),cards.len()-1);
    assert!(!remaining.iter().any(|c| c.id == cards[3]));
    assert_eq!(db.list_board_connections(board).unwrap().len(),1);
}

#[test]
fn map_popup_owns_destructive_keys_and_escape_preserves_existing_tool() {
    let (_dir,mut app,_board,_cards,_edge) = fixture();
    app.show_tab(TabKind::Map);
    let marker = app.map.add_marker("Архив","place",30.,28.);
    let target = app.map.add_marker("Ворота","place",210.,28.);
    let route = app.map.add_connection(&marker,&target,"Путь").unwrap();
    for menu in [CtxMenu::MapEmpty {x: 400., y:350.}, CtxMenu::MapMarker(marker.clone()),
                 CtxMenu::MapConnection(route.clone()), CtxMenu::MapCluster(vec![marker.clone(), target.clone()])] {
        app.map_selected = Some(marker.clone());
        send(&mut app, Message::MapContextAt {menu: menu.clone(), screen: Point::new(222.,333.)});
        app.map_studio.placing = true;
        let before = app.map.to_value();
        key(&mut app,Named::Delete);
        key(&mut app,Named::Backspace);
        assert!(app.map_studio.confirm.is_none());
        assert_eq!(app.ctx,Some(menu));
        assert_eq!(app.map.to_value(),before);
        key(&mut app,Named::Escape);
        assert_eq!(app.ctx,None);
        assert!(app.map_studio.placing);
        assert_eq!(app.map.to_value(),before);
    }
    key(&mut app,Named::Escape);
    assert!(!app.map_studio.placing);
}

#[test]
fn board_edge_label_switches_from_popup_to_the_exact_edge_editor_and_saves() {
    let (_dir,mut app,board,cards,edge) = fixture();
    send(&mut app,Message::CtxOpen(CtxMenu::BoardCard(cards[2])));
    send(&mut app,Message::CtxOpen(CtxMenu::BoardEdge(edge)));
    let msg = app.context_entries().unwrap().into_iter().find(|(s,_)|s == "Подпись…").unwrap().1;
    send(&mut app,msg);
    assert_eq!(app.ctx,None);
    let editor = app.edge_edit.as_ref().unwrap();
    assert_eq!(editor.id,edge);
    assert_eq!(editor.label,"К финалу");
    send(&mut app,Message::EdgeLabelInput("Открыть архив".into()));
    send(&mut app,Message::EdgeLabelSave);
    let db = &app.project.as_ref().unwrap().db;
    let got = db.list_board_connections(board).unwrap();
    assert_eq!(got.len(),1);
    assert_eq!(got[0].id,edge);
    assert_eq!(got[0].label,"Открыть архив");
}

fn open_edge_caption(app: &mut App, edge: i64) {
    send(app, Message::CtxOpen(CtxMenu::BoardEdge(edge)));
    let msg = app.context_entries().unwrap().into_iter()
        .find(|(title, _)| title == "Подпись…").unwrap().1;
    send(app, msg);
    assert_eq!(app.edge_edit.as_ref().map(|edit| edit.id), Some(edge));
}

fn change_edge_caption(app: &mut App, label: &str) {
    send(app, Message::EdgeLabelInput(label.to_owned()));
    send(app, Message::EdgeLabelSave);
}

#[test]
fn context_edge_caption_updates_declared_choice_and_tail_atomically() {
    let (_dir, mut app, board, cards, _) = fixture();
    let source = cards[3];
    let db = &app.project.as_ref().unwrap().db;
    // Legacy CRLF representation and ordering metadata.
    let mut raw = json!({"choice_options":"Открыть\r\nДомой\r\nОстаться",
        "ww_appended_answers":["Открыть","Остаться"],"foreign":{"keep":[1,false]}});
    let old = raw.to_string();
    db.update_board_card(source, &BoardCardPatch {extra_json: Some(old.clone()), ..Default::default()}).unwrap();
    let edge = db.create_board_connection(board, source, cards[0],
        &ConnectionSpec {label:"Открыть".into(),connection_type:"choice".into(),
            source_anchor:"choice-right".into(),target_anchor:"left".into()}).unwrap();
    db.create_board_connection(board,source,cards[1], &ConnectionSpec {
        label:"Домой".into(),connection_type:"choice".into(),..Default::default()}).unwrap();
    app.load_graph();
    let before_edges=app.graph_edges.clone();
    let changes=|app:&App|app.project.as_ref().unwrap().db.connection().query_row::<i64,_,_>(
        "SELECT total_changes()",[],|r|r.get(0)).unwrap();
    let before=changes(&app);
    open_edge_caption(&mut app,edge);
    // Unchanged save is truly read-only.
    send(&mut app,Message::EdgeLabelSave);
    assert!(app.edge_edit.is_none());
    assert_eq!(changes(&app),before);
    for duplicate in ["  ДОМОЙ  ","Остаться",""] {
        open_edge_caption(&mut app,edge);
        change_edge_caption(&mut app,duplicate);
        assert!(app.edge_edit.is_some());
        assert_eq!(changes(&app),before);
        send(&mut app,Message::EdgeLabelCancel);
    }

    // An ignored edge UPDATE must roll back a successful JSON UPDATE too.
    app.project.as_ref().unwrap().db.connection().execute_batch(
        "CREATE TRIGGER ignore_caption BEFORE UPDATE OF label ON board_connections BEGIN SELECT RAISE(IGNORE); END;").unwrap();
    open_edge_caption(&mut app,edge);
    change_edge_caption(&mut app,"В архив");
    assert!(app.edge_edit.is_some());
    let db=&app.project.as_ref().unwrap().db;
    assert_eq!(db.list_board_connections(board).unwrap(), before_edges);
    assert_eq!(db.list_board_cards(board).unwrap().iter().find(|c|c.id==source).unwrap().extra_json,old);
    db.connection().execute_batch("DROP TRIGGER ignore_caption").unwrap();
    // Retry same draft; keep row identities, anchors, types and other JSON.
    send(&mut app,Message::EdgeLabelSave);
    assert!(app.edge_edit.is_none());
    let mut expected_edges=before_edges;
    expected_edges.iter_mut().find(|e|e.id==edge).unwrap().label="В архив".into();
    assert_eq!(app.graph_edges,expected_edges);
    raw["choice_options"]=json!("В архив\r\nДомой\r\nОстаться");
    raw["ww_appended_answers"]=json!(["В архив","Остаться"]);
    let got=app.graph_cards.iter().find(|c|c.id==source).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&got.extra_json).unwrap(),raw);
}

#[test]
fn context_edge_caption_rejects_stale_draft_and_preserves_ordinary_arrows() {
    let (_dir, mut app, board, cards, ordinary) = fixture();
    let db=&app.project.as_ref().unwrap().db;
    let raw=r#"{"choice_options":["К финалу"],"unknown":3}"#;
    db.update_board_card(cards[0],&BoardCardPatch{extra_json:Some(raw.to_owned()),..Default::default()}).unwrap();
    app.load_graph();
    open_edge_caption(&mut app,ordinary);
    change_edge_caption(&mut app,"");
    assert!(app.edge_edit.is_none());
    let db=&app.project.as_ref().unwrap().db;
    assert_eq!(db.list_board_cards(board).unwrap().iter().find(|c|c.id==cards[0]).unwrap().extra_json,raw);
    assert_eq!(db.list_board_connections(board).unwrap()[0].label,"");

    let source=cards[3];
    db.update_board_card(source,&BoardCardPatch{extra_json:Some(r#"{"choice_options":["Старое"]}"#.into()),..Default::default()}).unwrap();
    let edge=db.create_board_connection(board,source,cards[1],&ConnectionSpec {label:"Старое".into(),..Default::default()}).unwrap();
    app.load_graph();
    open_edge_caption(&mut app,edge);
    let db=&app.project.as_ref().unwrap().db;
    db.update_board_connection(edge,&ConnectionPatch{label:Some("Внешнее".into()),..Default::default()}).unwrap();
    let before=db.list_board_connections(board).unwrap();
    let before_cards=db.list_board_cards(board).unwrap();
    change_edge_caption(&mut app,"Мой ответ");
    assert!(app.edge_edit.is_some());
    let db=&app.project.as_ref().unwrap().db;
    assert_eq!(db.list_board_connections(board).unwrap(),before);
    assert_eq!(db.list_board_cards(board).unwrap(),before_cards);
    send(&mut app,Message::EdgeLabelCancel);
}

#[test]
fn context_edge_caption_legacy_implicit_choice_renames_bound_row() {
    let (_dir, mut app, board, cards, _) = fixture();
    let source=cards[3];
    let target=cards[1];
    let db=&app.project.as_ref().unwrap().db;
    let original=r#"{"choice_options":["ending","Остаться"],"unknown":21}"#;
    db.update_board_card(source,&BoardCardPatch{extra_json:Some(original.into()),..Default::default()}).unwrap();
    let edge=db.create_board_connection(board,source,target,&ConnectionSpec::default()).unwrap();
    app.load_graph();
    open_edge_caption(&mut app,edge);
    assert_eq!(app.edge_edit.as_ref().unwrap().label,"ending");
    change_edge_caption(&mut app,"Новый финал");
    assert!(app.edge_edit.is_none());
    let card=app.graph_cards.iter().find(|c|c.id==source).unwrap();
    let meta=card_field_values(&card.extra_json);
    assert_eq!(meta.get("choice_options"),Some(&json!(["Новый финал","Остаться"])));
    assert_eq!(meta.get("unknown"),Some(&json!(21)));
    assert_eq!(app.graph_edges.iter().find(|e|e.id==edge).unwrap().label,"Новый финал");
    assert_eq!(board_cards::answer_entries(card,&app.graph_cards,&app.graph_edges),vec![
        ("Новый финал".to_owned(),Some(edge)),("Остаться".to_owned(),None)]);
}

#[test]
fn actual_board_empty_context_keeps_creation_checks_layout_but_removes_three_redundant_commands(){
    let (_dir,mut app,_board,_cards,_edge)=fixture();
    let bounds=Rectangle{x:130.,y:94.,width:1100.,height:660.};
    board_right_press(&mut app,bounds,Point::new(bounds.x+bounds.width-3.,bounds.y+bounds.height-3.));
    assert_eq!(app.ctx,Some(CtxMenu::BoardEmpty));
    let entries=app.context_entries().unwrap();
    let labels=entries.iter().map(|(s,_)|s.as_str()).collect::<Vec<_>>();
    for label in ["Вставить диалог из текста…","Переменные истории…","Соединить две карточки"]{assert!(!labels.contains(&label));}
    assert!(labels.contains(&"Проверить ветки и связи…"));assert!(labels.contains(&"Авторасположить узлы"));
    let grouped=board_ux::grouped_board_create_entries();
    assert_eq!(&labels[..grouped.len()],grouped.iter().map(|(s,_)|s.as_str()).collect::<Vec<_>>().as_slice());
    assert!(app.popup_motion.active());
    send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_millis(200)));
    assert_eq!(app.ctx,Some(CtxMenu::BoardEmpty));assert!(!app.popup_motion.active());
    app.link_mode=true;
    assert!(app.context_entries().unwrap().iter().any(|(s,_)|s=="Отменить соединение карточек"));
}

#[test]
fn story_world_link_context_preserves_narrative_and_stale_target() {
    let (_dir, mut app, board, cards, _) = fixture();
    let db = ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
    let category = db.list_categories().unwrap().into_iter().find(|c| c.name == "Персонажи").unwrap().id;
    let object = db.create_world_object(category, "Источник мира").unwrap();
    db.update_world_object(object, &WorldObjectPatch {
        short_description: Some("Не заменять сюжет".into()), ..Default::default()
    }).unwrap();
    // Cover every recognized narrative type, including choice/condition data.
    let mut story_ids = vec![cards[0], cards[1], cards[2], cards[3]];
    for key in ["dialogue", "line", "condition", "instruction", "hub"] {
        story_ids.push(db.create_board_card(board, key, key, 100., 500.).unwrap());
    }
    let authored = " { \"choice_options\":[\"Домой\",\"Остаться\"], \"condition\":\"score > 4\", \"custom_fields\": {\"новое\":true}, \"board_note\":\"Локально\" } ";
    for &id in &story_ids {
        db.update_board_card(id, &BoardCardPatch {
            title: Some(format!("Авторская карточка {id}")), content: Some("Авторский текст".into()),
            extra_json: Some(authored.into()), ..Default::default()
        }).unwrap();
    }
    db.create_board_connection(board, cards[3], cards[1], &ConnectionSpec {
        connection_type:"choice".into(), label:"Домой".into(), source_anchor:"choice-right".into(), target_anchor:"left".into(),
    }).unwrap();
    app.load_graph();
    app.refresh_world();
    send(&mut app, Message::CategorySelect(category));
    send(&mut app, Message::CtxOpen(CtxMenu::Object(object)));
    send(&mut app, Message::CtxClose);
    assert_eq!(app.selected_object, Some(object));
    let before = db.list_board_cards(board).unwrap();
    let edges = db.list_board_connections(board).unwrap();
    let writes = app.project.as_ref().unwrap().db.connection().total_changes();
    for id in story_ids {
        send(&mut app, Message::CtxOpen(CtxMenu::BoardCard(id)));
        assert!(!app.context_entries().unwrap().iter().any(|(title, _)| title.starts_with("Связать с объектом:")));
        // A queued old action must be refused even if the current menu hides it.
        send(&mut app, Message::CtxAction(CtxAction::BoardLinkSelectedWorld, id));
        assert!(app.status.contains("Сюжетная карточка защищена"));
        assert_eq!(db.list_board_cards(board).unwrap(), before);
        assert_eq!(db.list_board_connections(board).unwrap(), edges);
        assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(), writes);
    }

    // The painted menu initially refers to an atlas card. A second connection
    // retypes it before the action arrives, so checking only the graph cache
    // would still destroy the newly authored narrative.
    let atlas = cards[4];
    send(&mut app, Message::CtxOpen(CtxMenu::BoardCard(atlas)));
    let queued = app.context_entries().unwrap().into_iter()
        .find(|(title, _)| title.starts_with("Связать с объектом:")).unwrap().1;
    db.update_board_card(atlas, &BoardCardPatch {
        card_type: Some("condition".into()), title: Some("Новая схема".into()),
        content: Some("Не перезаписывать".into()), extra_json: Some(authored.into()), ..Default::default()
    }).unwrap();
    let changed = db.list_board_cards(board).unwrap();
    send(&mut app, queued);
    assert!(app.status.contains("Сюжетная карточка защищена"));
    assert_eq!(db.list_board_cards(board).unwrap(), changed);
    assert_eq!(db.list_board_connections(board).unwrap(), edges);
    assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(), writes);
}

#[test]
fn atlas_world_link_and_source_rename_preserve_legacy_story_reference() {
    let (_dir, mut app, board, cards, _) = fixture();
    let db = ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
    let category = db.list_categories().unwrap().into_iter().find(|c| c.name == "Персонажи").unwrap().id;
    let object = db.create_world_object(category, "Архивариус").unwrap();
    db.update_world_object(object, &WorldObjectPatch {
        short_description:Some("Короткое описание".into()), description:Some("Подробное описание".into()),
        extra_json:Some("{\"custom\":{\"rank\":3}}".into()), ..Default::default()
    }).unwrap();
    let choice = cards[3];
    let atlas = cards[4];
    // Compatibility: a previously linked/retyped story card remains intact
    // when the original World source changes. Other atlas links still mirror.
    db.update_board_card(choice, &BoardCardPatch {
        linked_object_type:Some("world".into()), linked_object_id:Some(Some(object)),
        title:Some("Сюжетный выбор".into()), content:Some("Текст выбора".into()),
        extra_json:Some(" { \"choice_options\":[\"Открыть\"], \"custom_fields\":{\"author\":1} } ".into()), ..Default::default()
    }).unwrap();
    db.create_board_connection(board, choice, cards[1], &ConnectionSpec {
        connection_type:"choice".into(), label:"Открыть".into(), source_anchor:"choice-right".into(), target_anchor:"left".into(),
    }).unwrap();
    db.update_board_card(atlas, &BoardCardPatch {
        extra_json:Some("{\"board_local_note\":\"Моя заметка\"}".into()), ..Default::default()
    }).unwrap();
    app.load_graph(); app.refresh_world();
    let original = db.list_board_cards(board).unwrap();
    let edges = db.list_board_connections(board).unwrap();
    let story = original.iter().find(|c| c.id == choice).unwrap().clone();
    send(&mut app, Message::CategorySelect(category));
    send(&mut app, Message::CtxOpen(CtxMenu::Object(object)));
    send(&mut app, Message::CtxClose);
    // A silently ignored UPDATE and a trigger rewriting another field must
    // both leave every row and connection unchanged, with a reported failure.
    for trigger in [
        format!("CREATE TRIGGER reject_atlas BEFORE UPDATE OF linked_object_id ON board_cards WHEN OLD.id={atlas} BEGIN SELECT RAISE(IGNORE); END;"),
        format!("CREATE TRIGGER reject_atlas AFTER UPDATE OF linked_object_id ON board_cards WHEN OLD.id={atlas} BEGIN UPDATE board_cards SET color='broken' WHERE id={atlas}; END;"),
    ] {
        db.connection().execute_batch(&trigger).unwrap();
        send(&mut app, Message::CtxOpen(CtxMenu::BoardCard(atlas)));
        let link = app.context_entries().unwrap().into_iter().find(|(title,_)| title == "Связать с объектом: Архивариус").unwrap().1;
        send(&mut app, link);
        assert!(app.status.contains("Не удалось подтвердить обновление связанной карточки"));
        assert_eq!(db.list_board_cards(board).unwrap(), original);
        assert_eq!(db.list_board_connections(board).unwrap(), edges);
        db.connection().execute_batch("DROP TRIGGER reject_atlas").unwrap();
    }
    send(&mut app, Message::CtxOpen(CtxMenu::BoardCard(atlas)));
    let link = app.context_entries().unwrap().into_iter().find(|(title,_)| title == "Связать с объектом: Архивариус").unwrap().1;
    send(&mut app, link);
    let now = db.list_board_cards(board).unwrap();
    let linked = now.iter().find(|c| c.id == atlas).unwrap();
    assert_eq!(linked.card_type,"character");
    assert_eq!(linked.title,"Архивариус");
    assert_eq!(linked.content,"Короткое описание");
    assert_eq!(linked.linked_object_type,"world"); assert_eq!(linked.linked_object_id,Some(object));
    assert_eq!(serde_json::from_str::<Value>(&linked.extra_json).unwrap()["board_local_note"],"Моя заметка");
    assert_eq!(now.iter().find(|c| c.id == choice).unwrap(), &story);
    assert_eq!(db.list_board_connections(board).unwrap(), edges);
    // The old narrative reference remains navigable/removable, but no new
    // destructive link action is offered for its story type.
    send(&mut app, Message::CtxOpen(CtxMenu::BoardCard(choice)));
    let entries = app.context_entries().unwrap();
    assert!(entries.iter().any(|(title,_)| title == "Открыть исходный объект в «Мире»"));
    assert!(entries.iter().any(|(title,_)| title == "Отвязать от объекта «Мира»"));
    assert!(!entries.iter().any(|(title,_)| title.starts_with("Связать с объектом:")));
    send(&mut app, Message::CtxClose);

    // Exercise the real World object rename reducer, which calls sync.
    send(&mut app, Message::CtxOpen(CtxMenu::Object(object)));
    let scope=app.world_rename_scope();send(&mut app, Message::CtxAction(CtxAction::ObjRename{scope}, object));
    let request = app.object_rename.as_ref().unwrap().request;
    send(&mut app, Message::ObjectRenameInput { request, value:"Старший архивариус".into() });
    send(&mut app, Message::ObjectRenameSave(request));
    assert!(app.object_rename.is_none());
    let refreshed = db.list_board_cards(board).unwrap();
    let refreshed_atlas = refreshed.iter().find(|c| c.id == atlas).unwrap();
    assert_eq!(refreshed_atlas.title,"Старший архивариус");
    assert_eq!(refreshed_atlas.linked_object_id,Some(object));
    assert_eq!(serde_json::from_str::<Value>(&refreshed_atlas.extra_json).unwrap()["board_local_note"],"Моя заметка");
    assert_eq!(refreshed.iter().find(|c| c.id == choice).unwrap(), &story);
    assert_eq!(db.list_board_connections(board).unwrap(), edges);
}

#[test]
fn actual_location_hub_selection_keeps_canvas_and_context_edits_exact(){
    use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell};
    use iced_tiny_skia::graphics::text::Text as RenderedText;
    let (_dir,mut app,board,_cards,_edge)=fixture();
    let db=&app.project.as_ref().unwrap().db;
    let location=db.create_board_card(board,"Локация QA","location",420.,400.).unwrap();
    let hub=db.create_board_card(board,"Хаб QA","hub",840.,400.).unwrap();
    let original=db.list_board_cards(board).unwrap();
    let edges=db.list_board_connections(board).unwrap();
    app.load_graph();app.show_pages=false;app.show_world=false;
    app.board_zoom=1.;app.graph_offset=(0.,0.);app.selected=None;app.selected_edge=None;app.board_multi.clear();
    let size=Size::new(1920.,900.);let viewport=Rectangle::with_size(size);
    let win=app.main_window_id.unwrap();send(&mut app,Message::WindowResized(win,size.width,size.height));
    let mut tree=Tree::new(app.main_view().as_widget());
    let render=|app:&App,tree:&mut Tree|->Vec<(String,Rectangle)>{
        let el=app.main_view();tree.diff(el.as_widget());
        let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let theme=app.theme();let palette=theme.extended_palette();
        el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
        let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
        for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
            let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("
")),
                RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
            if let(Some(name),Some(bounds))=(name,t.visible_bounds()){labels.push((name,bounds*item.transformation()));}
        }}}
        labels
    };
    let locate=|app:&App,tree:&mut Tree,label:&str|->Point{
        render(app,tree).iter().rev().find(|(t,b)|t==label&&viewport.contains(b.center()))
            .unwrap_or_else(||panic!("actual painted label {label:?} missing")).1.center()
    };
    let dispatch=|app:&mut App,tree:&mut Tree,at:Point,event:mouse::Event|{
        let (status,messages)={
            let mut el=app.main_view();tree.diff(el.as_widget());
            let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
            let mut messages=vec![];let mut clipboard=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
            let status=el.as_widget_mut().on_event(tree,Event::Mouse(event),Layout::new(&node),mouse::Cursor::Available(at),&r,&mut clipboard,&mut shell,&viewport);
            drop(shell);(status,messages)
        };
        for m in messages.iter().cloned(){send(app,m);}
        (status,messages)
    };
    let click=|app:&mut App,tree:&mut Tree,at:Point,button:mouse::Button|{
        send(app,Message::PointerMoved{window_id:win,x:at.x,y:at.y});
        let (_,mut out)=dispatch(app,tree,at,mouse::Event::ButtonPressed(button));
        if button==mouse::Button::Left{send(app,Message::PointerDownIn(win));}
        let (_,released)=dispatch(app,tree,at,mouse::Event::ButtonReleased(button));out.extend(released);
        if button==mouse::Button::Left{send(app,Message::SplitEnd(win));}
        out
    };
    let assert_no_foot=|app:&App,tree:&mut Tree,expected:Size|{
        let labels=render(app,tree);
        assert_eq!(app.board_viewport.get(),Some(expected),"selection resized the canvas");
        assert!(app.board_context_actions().is_none());
        for unwanted in ["Переименовать","Текст и свойства","Следующая сцена","Добавить выбор","Добавить финал"]{
            assert!(!labels.iter().any(|(name,_)|name==unwanted),"idle footer still paints {unwanted:?}");
        }
    };
    let _=render(&app,&mut tree);
    let before=app.board_viewport.get().expect("actual graph viewport");
    let card_at=|app:&App,tree:&mut Tree,id:i64|->Point{
        fn collect(layout:Layout<'_>,size:Size,out:&mut Vec<Rectangle>){
            let b=layout.bounds();if b.size()==size&&!out.contains(&b){out.push(b);}
            for child in layout.children(){collect(child,size,out);}
        }
        let el=app.main_view();tree.diff(el.as_widget());
        let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let mut found=vec![];
        collect(Layout::new(&node),app.board_viewport.get().unwrap(),&mut found);
        assert_eq!(found.len(),1,"actual canvas layout bounds {found:?}");let b=found[0];
        let card=app.graph_cards.iter().find(|c|c.id==id).unwrap();let s=card_size(card);
        let model=if card.card_type=="hub"{Point::new(card.x as f32+s.width/2.,card.y as f32+(s.height*0.43).clamp(45.,80.).min(s.width-16.)/2.)}
            else{Point::new(card.x as f32+20.,card.y as f32+s.height*0.69)};
        assert!(node_contains(card,model));assert_eq!(board_cards::hit_world_field(card,model),None);
        assert_eq!(app.graph_cards.iter().rev().find(|c|node_contains(c,model)).map(|c|c.id),Some(id));
        let p=graph_model_to_screen(model,app.board_zoom,app.graph_offset);let at=Point::new(b.x+p.x,b.y+p.y);assert!(b.contains(at));at
    };
    for id in [location,hub]{
        let at=card_at(&app,&mut tree,id);
        let out=click(&mut app,&mut tree,at,mouse::Button::Left);
        assert_eq!(app.selected,Some(id),"actual card selection: {out:?}");
        assert_no_foot(&app,&mut tree,before);
    }
    // Real right press on the location and real contextual action button.
    let at=card_at(&app,&mut tree,location);
    let (status,out)=dispatch(&mut app,&mut tree,at,mouse::Event::ButtonPressed(mouse::Button::Right));
    assert_eq!(status,event::Status::Captured);
    assert!(out.iter().any(|m|matches!(m,Message::BoardContextAt{menu:CtxMenu::BoardCard(id),..}if *id==location)));
    assert_eq!(app.ctx,Some(CtxMenu::BoardCard(location)));
    let at=locate(&app,&mut tree,"Переименовать");
    let messages=click(&mut app,&mut tree,at,mouse::Button::Left);
    let stale_rename=messages.into_iter().find(|m|matches!(m,Message::BoardContextEdit{id,rename:true,..}if *id==location))
        .expect("actual painted context rename");
    assert!(app.board_rename_open());assert!(app.ctx.is_none());
    send(&mut app,Message::BoardQuickTitle("Локация обновлена".into()));
    send(&mut app,Message::BoardQuickTitleDone);
    assert!(!app.board_rename_open());
    let saved=app.project.as_ref().unwrap().db.list_board_cards(board).unwrap();
    let mut expected=original;expected.iter_mut().find(|c|c.id==location).unwrap().title="Локация обновлена".into();
    assert_eq!(saved,expected,"Rename must change the contextual location only");
    // Open a different menu, then deliver that old painted callback.
    let at=card_at(&app,&mut tree,hub);
    let (status,out)=dispatch(&mut app,&mut tree,at,mouse::Event::ButtonPressed(mouse::Button::Right));
    assert_eq!(status,event::Status::Captured);
    assert!(out.iter().any(|m|matches!(m,Message::BoardContextAt{menu:CtxMenu::BoardCard(id),..}if *id==hub)));
    send(&mut app,stale_rename);
    assert_eq!(app.ctx,Some(CtxMenu::BoardCard(hub)));assert_eq!(app.selected,Some(hub));
    assert!(!app.board_rename_open());
    // Forged stale project or board tokens must fail even with this exact
    // currently selected ID and still-open matching context menu.
    let epoch=app.image_project_epoch;
    for (project_epoch,board_id) in [(epoch.wrapping_add(1),board),(epoch,board.wrapping_add(1))]{
        send(&mut app,Message::BoardContextEdit{project_epoch,board_id,id:hub,rename:false});
        assert!(app.card_edit.is_none());assert_eq!(app.ctx,Some(CtxMenu::BoardCard(hub)));
    }
    let at=locate(&app,&mut tree,"Текст и свойства");
    let messages=click(&mut app,&mut tree,at,mouse::Button::Left);
    assert!(messages.iter().any(|m|matches!(m,Message::BoardContextEdit{id,rename:false,..}if *id==hub)));
    assert_eq!(app.card_edit.as_ref().map(|edit|edit.id),Some(hub));
    assert_eq!(app.card_edit.as_ref().unwrap().title,"Хаб QA");assert!(app.ctx.is_none());
    send(&mut app,Message::CardEditSave);
    assert!(app.card_edit.is_none());assert_no_foot(&app,&mut tree,before);
    let db=&app.project.as_ref().unwrap().db;
    assert_eq!(db.list_board_cards(board).unwrap(),expected);
    assert_eq!(db.list_board_connections(board).unwrap(),edges);
}

#[test]
fn actual_edge_menu_omits_direction_presets_in_five_locales() {
    use crate::{i18n::Locale, i18n_catalog::{self, UiKey}};
    use iced::advanced::widget::Tree;
    let settings_dir = tempfile::tempdir().unwrap();
    settings::with_test_file(settings_dir.path().join("settings.json"), || {
        let path=settings_dir.path().join("edge-menu.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let _chapter=db.create_page("Manuscript",PageKind::Page,None).unwrap();
        let space=db.create_space_file_verified(None).unwrap();
        let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
        let cards=[db.create_board_card(board,"Source","note",40.,32.).unwrap(),db.create_board_card(board,"Target","note",600.,32.).unwrap()];
        let edge=db.create_board_connection(board,cards[0],cards[1],&ConnectionSpec {connection_type:"next".into(),label:"caption".into(),source_anchor:"right".into(),target_anchor:"left".into()}).unwrap();
        let a=db.create_board_card(board,"Legacy 1","note",40.,320.).unwrap();
        let b=db.create_board_card(board,"Legacy 2","note",600.,320.).unwrap();
        db.create_board_connection(board,b,a,&ConnectionSpec {connection_type:"next".into(),label:"other".into(),source_anchor:"top".into(),target_anchor:"bottom".into()}).unwrap();
        let (mut app,_)=App::new();let win=app.main_window_opening.unwrap();
        send(&mut app,Message::MainWindowOpened(win));
        let size = Size::new(1500., 800.);
        send(&mut app, Message::WindowResized(win, size.width, size.height));
        app.open_path(path);app.show_pages=true;app.show_world=false;
        let mut tree=Tree::empty();
        let (_,m)=toolbar_dropdown::tests::workspace_open_context(&mut app,&mut tree,size,space);send(&mut app,m);
        send(&mut app,Message::TreeMotionTick(Instant::now()+Duration::from_secs(1)));
        send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
        assert_eq!(app.active_space,Some(space));
        app.board_zoom = 0.9;
        app.graph_offset = (0., 0.);
        let before = app.project.as_ref().unwrap().db.list_board_connections(board).unwrap();
        for locale in [Locale::Ru,Locale::En,Locale::ZhHans,Locale::Ja,Locale::Es] {
            app.settings.language = locale;
            let _ = toolbar_dropdown::tests::format_labels(&app, &mut tree, size);
            let viewport = app.board_viewport.get().unwrap();
            let canvas = toolbar_dropdown::tests::geometry(&app, &mut tree, size).0.into_iter().find(|r|
                (r.width-viewport.width).abs()<0.1 && (r.height-viewport.height).abs()<0.1 && r.y>90.).expect("actual board canvas");
            let src = app.graph_cards.iter().find(|c| c.id == cards[0]).unwrap();
            let dst = app.graph_cards.iter().find(|c| c.id == cards[1]).unwrap();
            let (start,end) = (graph_anchor_point(src,"right"),graph_anchor_point(dst,"left"));
            let (c1,c2) = edge_curve_for_anchors(start,end,"right","left",40.);
            let p = graph_model_to_screen(bezier_point(start,c1,c2,end,0.5),app.board_zoom,app.graph_offset);
            let at = Point::new(canvas.x+p.x,canvas.y+p.y);
            let (_, messages) = toolbar_dropdown::tests::event_at(&app,&mut tree,size,at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
            let open = messages.into_iter().find(|m| matches!(m,Message::BoardContextAt {menu:CtxMenu::BoardEdge(id),..} if *id == edge)).expect("actual edge right click");
            send(&mut app,open);
            send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
            assert_eq!(app.ctx,Some(CtxMenu::BoardEdge(edge)));
            let guard = i18n_catalog::enter(locale);
            let entries = app.context_entries().unwrap();
            assert_eq!(entries.len(),9);
            assert!(!entries.iter().any(|(_,m)| matches!(m,Message::BoardSetEdgeAnchors{..})));
            drop(guard);
            let paint = toolbar_dropdown::tests::format_labels(&app,&mut tree,size);
            toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("edge-menu-without-directions-{}",locale.code()));
            for key in [UiKey::ShellPointsRightToLeft,UiKey::ShellPointsBottomToTop,UiKey::ShellPointsTopToBottom,UiKey::ShellPointsLeftToRight] {
                let title = i18n_catalog::tr(locale,key);
                assert!(!paint.iter().any(|(s,_)| s == title),"removed entry painted: {title}");
            }
            for (kind,key) in [("next",UiKey::ShellNext),("true",UiKey::ShellYes),("false",UiKey::ShellNo),("choice",UiKey::ShellOption),("jump",UiKey::ShellTransition)] {
                let title = i18n_catalog::tr(locale,key);
                let mut hit = false;
                for (_,r) in paint.iter().filter(|(s,_)|s.trim_start()==title) {
                    let mut probe = Tree::empty();
                    let out=toolbar_dropdown::tests::click(&app,&mut probe,size,r.center());
                    hit |= out.iter().any(|m|matches!(m,Message::BoardSetEdgeType{id,kind:k} if *id==edge && k==kind));
                }
                assert!(hit,"retained edge type action {locale:?}: {kind}");
            }
            for key in [UiKey::ShellLabelEllipsis,UiKey::BoardDeleteConnection] {
                let title=i18n_catalog::tr(locale,key);
                let mut hit=false;
                for (_,r) in paint.iter().filter(|(s,_)|s==title) {
                    let mut probe=Tree::empty();
                    let out=toolbar_dropdown::tests::click(&app,&mut probe,size,r.center());
                    hit |= out.iter().any(|m|match m {
                        Message::BoardEdgeLabelOpen(id) if key==UiKey::ShellLabelEllipsis => *id==edge,
                        Message::BoardDeleteEdge(scope) if key==UiKey::BoardDeleteConnection => scope.edge.id==edge,
                        _=>false,
                    });
                }
                assert!(hit,"retained action {locale:?}: {title}");
            }
            send(&mut app,Message::CtxClose);
            send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
            assert_eq!(app.project.as_ref().unwrap().db.list_board_connections(board).unwrap(),before);
            assert_eq!(app.graph_edges,before);
            eprintln!("{locale:?}: 9 rows incl. separators; seven native action hits; no direction labels, exact saved anchors");
        }
        app.load_graph();
        assert_eq!(app.graph_edges,before);
    });
}

#[test]
fn panel_drop_persists_without_success_notice_and_reports_write_failure() {
    let d=tempfile::tempdir().unwrap();
    settings::with_test_file(d.path().join("settings.json"), || {
        let (mut app,_)=App::new();
        let old_layout=pane_layout_to_json(&app.panes).unwrap();
        let find=|app:&App,kind|*app.panes.iter().find(|(_,value)|**value==kind).unwrap().0;
        let pane=find(&app,PaneKind::Pages);
        let target=find(&app,PaneKind::World);
        let existing=app.status.clone();
        let drop_event=Message::PaneDragged(pane_grid::DragEvent::Dropped{pane,target:pane_grid::Target::Pane(target,pane_grid::Region::Center)});
        send(&mut app,drop_event);
        let new_layout=pane_layout_to_json(&app.panes).unwrap();
        assert_ne!(old_layout,new_layout);
        assert_eq!(Settings::load().panel_layout,Some(new_layout.clone()));
        assert_eq!(app.status,existing);
        app.settings.fail_before_replace_for_test(true);
        let pane=find(&app,PaneKind::Pages);
        let target=find(&app,PaneKind::World);
        send(&mut app,Message::PaneDragged(pane_grid::DragEvent::Dropped{pane,target:pane_grid::Target::Pane(target,pane_grid::Region::Center)}));
        assert!(app.settings.pending_error_detail().is_some());
        assert_eq!(app.current_notice_kind(),Some(NoticeKind::SettingsError));
        assert_eq!(Settings::load().panel_layout,Some(new_layout));
    });
}
