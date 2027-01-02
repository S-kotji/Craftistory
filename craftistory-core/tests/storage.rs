use serde_json::json;
use tempfile::TempDir;
use craftistory_core::models::*;
use craftistory_core::storage::{ProjectDatabase, DEFAULT_CATEGORIES};
use craftistory_core::Error;

fn setup() -> (TempDir, ProjectDatabase) {
    let dir = tempfile::tempdir().unwrap();
    let db = ProjectDatabase::open(dir.path().join("test.storyproj")).unwrap();
    (dir, db)
}

fn root_order(db: &ProjectDatabase) -> Vec<i64> {
    db.list_pages()
        .unwrap()
        .into_iter()
        .filter(|p| p.parent_id.is_none())
        .map(|p| p.id)
        .collect()
}

fn is_validation(error: &Error) -> bool {
    matches!(error, Error::Validation(_))
}

#[test]
fn close_succeeds() {
    let (_dir, db) = setup();
    db.close().unwrap();
}

#[test]
fn invalid_project_is_not_overwritten_during_open() {
    let dir = tempfile::tempdir().unwrap();
    let damaged = dir.path().join("damaged.storyproj");
    let original = b"this is not a SQLite database".to_vec();
    std::fs::write(&damaged, &original).unwrap();

    let result = ProjectDatabase::open(&damaged);
    assert!(matches!(result, Err(Error::Sqlite(_))));
    assert_eq!(std::fs::read(&damaged).unwrap(), original);
}

#[test]
fn schema_version_is_written() {
    let (_dir, db) = setup();
    assert_eq!(db.get_project_setting("schema_version").unwrap(), Some(json!(2)));
}

#[test]
fn default_categories_created() {
    let (_dir, db) = setup();
    let names: Vec<String> = db.list_categories().unwrap().into_iter().map(|c| c.name).collect();
    let expected: Vec<String> = DEFAULT_CATEGORIES.iter().map(|s| s.to_string()).collect();
    assert_eq!(names, expected);
}

#[test]
fn project_settings_round_trip_nested_map_data() {
    let (_dir, db) = setup();
    let map_data = json!({
        "background_asset": "assets/world_map_ab12.png",
        "markers": [
            {"id": "north-port", "title": "Северный порт", "kind": "location", "x": 120.5, "y": -34.0},
            {"id": "battle", "title": "Битва", "kind": "event", "x": 420.0, "y": 95.0},
        ],
    });
    db.set_project_setting("map_workspace", &map_data).unwrap();
    assert_eq!(db.get_project_setting("map_workspace").unwrap(), Some(map_data));
    assert_eq!(db.get_project_setting("missing_key").unwrap(), None);
}

#[test]
fn page_and_folder_persist() {
    let (_dir, db) = setup();
    let folder = db.create_page("Материалы", PageKind::Folder, None).unwrap();
    let page = db.create_page("Пролог", PageKind::Page, Some(folder)).unwrap();
    db.update_page(page, &PagePatch { content: Some("<p>Текст</p>".into()), ..Default::default() })
        .unwrap();
    assert!(db.page_has_children(folder).unwrap());
    assert_eq!(db.get_page(page).unwrap().unwrap().content, "<p>Текст</p>");
}

#[test]
fn page_can_be_moved_into_and_out_of_a_folder() {
    let (_dir, db) = setup();
    let first_folder = db.create_page("Первый раздел", PageKind::Folder, None).unwrap();
    let second_folder = db.create_page("Второй раздел", PageKind::Folder, None).unwrap();
    let page = db.create_page("Сцена", PageKind::Page, Some(first_folder)).unwrap();

    db.move_page(page, Some(second_folder), None).unwrap();
    assert_eq!(db.get_page(page).unwrap().unwrap().parent_id, Some(second_folder));

    db.move_page(page, None, None).unwrap();
    assert_eq!(db.get_page(page).unwrap().unwrap().parent_id, None);
}

#[test]
fn folder_cannot_be_moved_into_itself_or_descendant() {
    let (_dir, db) = setup();
    let parent = db.create_page("Родитель", PageKind::Folder, None).unwrap();
    let child = db.create_page("Дочерняя папка", PageKind::Folder, Some(parent)).unwrap();
    let page = db.create_page("Страница", PageKind::Page, Some(child)).unwrap();

    assert!(is_validation(&db.move_page(parent, Some(child), None).unwrap_err()));
    assert!(is_validation(&db.move_page(child, Some(page), None).unwrap_err()));

    assert_eq!(db.get_page(parent).unwrap().unwrap().parent_id, None);
    assert_eq!(db.get_page(child).unwrap().unwrap().parent_id, Some(parent));
}

#[test]
fn old_page_can_be_moved_into_a_newer_folder() {
    let (_dir, db) = setup();
    let page = db.create_page("Старая страница", PageKind::Page, None).unwrap();
    let folder = db.create_page("Новая папка", PageKind::Folder, None).unwrap();

    db.move_page(page, Some(folder), None).unwrap();
    assert_eq!(db.get_page(page).unwrap().unwrap().parent_id, Some(folder));
    assert_eq!(db.list_pages().unwrap()[0].id, folder);
}

#[test]
fn page_siblings_move_up_and_down_without_skipping() {
    // Fresh database per direction keeps both original regression cases independent.
    for (from, to, expected) in [(2, 0, [2, 0, 1]), (0, 1, [1, 0, 2])] {
        let (_dir, db) = setup();
        let ids = ["Первый", "Второй", "Третий"].map(|title| db.create_page(title, PageKind::Page, None).unwrap());
        // Индекс — итоговая позиция после изъятия перемещаемого элемента.
        db.move_page(ids[from], None, Some(to)).unwrap();
        assert_eq!(root_order(&db), expected.map(|index| ids[index]).to_vec(), "move {from} -> {to}");
    }
}

#[test]
fn world_custom_category_and_object() {
    let (_dir, db) = setup();
    let category = db.create_category("События").unwrap();
    let object = db.create_world_object(category, "Инцидент").unwrap();
    db.update_world_object(
        object,
        &WorldObjectPatch { short_description: Some("Первое событие".into()), ..Default::default() },
    )
    .unwrap();
    assert_eq!(db.get_world_object(object).unwrap().unwrap().short_description, "Первое событие");
}

#[test]
fn default_category_cannot_be_deleted_but_custom_can() {
    let (_dir, db) = setup();
    let default_id = db.list_categories().unwrap()[0].id;
    assert!(!db.delete_category(default_id).unwrap());
    let custom = db.create_category("События").unwrap();
    assert!(db.delete_category(custom).unwrap());
}

#[test]
fn asset_is_copied_next_to_project() {
    let (dir, db) = setup();
    let source = dir.path().join("portrait.png");
    std::fs::write(&source, b"fake-image-data").unwrap();
    let stored = db.add_asset(&source).unwrap();
    let resolved = db.resolve_asset_path(&stored);
    assert!(resolved.exists());
    assert_eq!(std::fs::read(resolved).unwrap(), b"fake-image-data");
}

#[test]
fn board_card_persists() {
    let (_dir, db) = setup();
    let board = db.get_default_board().unwrap().unwrap();
    let card_id = db.create_board_card(board.id, "Начало", "note", 120.0, 230.0).unwrap();
    db.update_board_card(
        card_id,
        &BoardCardPatch {
            title: Some("Первое событие".into()),
            content: Some("Описание".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let card = db.list_board_cards(board.id).unwrap().remove(0);
    assert_eq!(card.title, "Первое событие");
    assert_eq!(card.x, 120.0);
    assert_eq!(card.y, 230.0);
    assert_eq!(card.width, 360.0);
    assert_eq!(card.height, 230.0);
}

#[test]
fn board_card_extra_fields_round_trip() {
    let (_dir, db) = setup();
    let board = db.get_default_board().unwrap().unwrap();
    let card_id = db.create_board_card(board.id, "Астра", "character", 0.0, 0.0).unwrap();
    let fields = json!({
        "short_description": "Капитан экспедиции",
        "description": "Полная биография персонажа.",
        "image_path": "test_assets/astra.png",
    });
    db.update_board_card(
        card_id,
        &BoardCardPatch { extra_json: Some(fields.to_string()), ..Default::default() },
    )
    .unwrap();
    let row = db
        .list_board_cards(board.id)
        .unwrap()
        .into_iter()
        .find(|c| c.id == card_id)
        .unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&row.extra_json).unwrap();
    assert_eq!(parsed, fields);
}

#[test]
fn board_card_type_and_color_persist() {
    let (_dir, db) = setup();
    let board = db.get_default_board().unwrap().unwrap();
    let card_id = db.create_board_card(board.id, "Спайк", "note", 0.0, 0.0).unwrap();
    db.update_board_card(
        card_id,
        &BoardCardPatch {
            card_type: Some("character".into()),
            color: Some("#DCE8F4".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let card = db
        .list_board_cards(board.id)
        .unwrap()
        .into_iter()
        .find(|c| c.id == card_id)
        .unwrap();
    assert_eq!(card.card_type, "character");
    assert_eq!(card.color, "#DCE8F4");
}

#[test]
fn legacy_board_connections_gain_anchor_columns() {
    let dir = tempfile::tempdir().unwrap();
    let legacy = dir.path().join("legacy.storyproj");
    {
        let raw = rusqlite::Connection::open(&legacy).unwrap();
        raw.execute_batch(
            "CREATE TABLE board_connections (\
             id INTEGER PRIMARY KEY AUTOINCREMENT, \
             board_id INTEGER NOT NULL, source_card_id INTEGER NOT NULL, \
             target_card_id INTEGER NOT NULL, connection_type TEXT NOT NULL DEFAULT 'arrow', \
             label TEXT NOT NULL DEFAULT '');\
             INSERT INTO board_connections(board_id, source_card_id, target_card_id, label) \
             VALUES(1, 1, 2, 'legacy');",
        )
        .unwrap();
    }

    let migrated = ProjectDatabase::open(&legacy).unwrap();
    let (source_anchor, target_anchor, label): (String, String, String) = migrated
        .connection()
        .query_row(
            "SELECT source_anchor, target_anchor, label FROM board_connections WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((source_anchor.as_str(), target_anchor.as_str(), label.as_str()), ("right", "left", "legacy"));
    migrated.close().unwrap();
}

#[test]
fn deleting_board_card_removes_all_attached_connections() {
    let (_dir, db) = setup();
    let board = db.get_default_board().unwrap().unwrap();
    let first = db.create_board_card(board.id, "Первая", "note", 0.0, 0.0).unwrap();
    let middle = db.create_board_card(board.id, "Средняя", "note", 0.0, 0.0).unwrap();
    let last = db.create_board_card(board.id, "Последняя", "note", 0.0, 0.0).unwrap();
    let spec = ConnectionSpec::default();
    db.create_board_connection(board.id, first, middle, &spec).unwrap();
    db.create_board_connection(board.id, middle, last, &spec).unwrap();

    // Имитируем старую базу без каскадов.
    db.connection().execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    db.delete_board_card(middle).unwrap();

    assert!(db.list_board_connections(board.id).unwrap().is_empty());
    let mut remaining: Vec<i64> = db.list_board_cards(board.id).unwrap().iter().map(|c| c.id).collect();
    remaining.sort();
    let mut expected = vec![first, last];
    expected.sort();
    assert_eq!(remaining, expected);
}

#[test]
fn board_arrow_connection_persists_and_can_be_removed() {
    let (_dir, db) = setup();
    let board = db.get_default_board().unwrap().unwrap();
    let source = db.create_board_card(board.id, "Начало", "note", 0.0, 0.0).unwrap();
    let target = db.create_board_card(board.id, "Продолжение", "note", 0.0, 0.0).unwrap();
    let spec = ConnectionSpec {
        label: "Далее".into(),
        source_anchor: "bottom".into(),
        target_anchor: "top".into(),
        ..Default::default()
    };
    let connection_id = db.create_board_connection(board.id, source, target, &spec).unwrap();
    let rows = db.list_board_connections(board.id).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].source_card_id, source);
    assert_eq!(rows[0].target_card_id, target);
    assert_eq!(rows[0].label, "Далее");
    assert_eq!(rows[0].source_anchor, "bottom");
    assert_eq!(rows[0].target_anchor, "top");
    db.delete_board_connection(connection_id).unwrap();
    assert!(db.list_board_connections(board.id).unwrap().is_empty());
}

#[test]
fn board_connections_round_trip_all_four_anchor_positions() {
    let (_dir, db) = setup();
    let board = db.get_default_board().unwrap().unwrap();
    let source = db.create_board_card(board.id, "Исходная заметка", "note", 0.0, 0.0).unwrap();
    let target = db.create_board_card(board.id, "Целевая заметка", "note", 0.0, 0.0).unwrap();
    let anchors = ["left", "right", "top", "bottom"];
    let mut created = Vec::new();
    for source_anchor in anchors {
        for target_anchor in anchors {
            let spec = ConnectionSpec {
                source_anchor: source_anchor.into(),
                target_anchor: target_anchor.into(),
                ..Default::default()
            };
            created.push(db.create_board_connection(board.id, source, target, &spec).unwrap());
        }
    }
    let rows = db.list_board_connections(board.id).unwrap();
    assert_eq!(rows.len(), 16);
    let mut ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
    ids.sort();
    created.sort();
    assert_eq!(ids, created);
    let mut pairs: Vec<(String, String)> =
        rows.iter().map(|r| (r.source_anchor.clone(), r.target_anchor.clone())).collect();
    pairs.sort();
    pairs.dedup();
    assert_eq!(pairs.len(), 16);
}

#[test]
fn board_connection_rejects_self_link() {
    let (_dir, db) = setup();
    let board = db.get_default_board().unwrap().unwrap();
    let note = db.create_board_card(board.id, "Заметка", "note", 0.0, 0.0).unwrap();
    let error = db
        .create_board_connection(board.id, note, note, &ConnectionSpec::default())
        .unwrap_err();
    assert!(error.to_string().contains("саму с собой"));
    assert!(db.list_board_connections(board.id).unwrap().is_empty());
}

#[test]
fn board_connections_allow_reverse_direction_and_multiple_anchor_pairs() {
    let (_dir, db) = setup();
    let board = db.get_default_board().unwrap().unwrap();
    let first = db.create_board_card(board.id, "А", "note", 0.0, 0.0).unwrap();
    let second = db.create_board_card(board.id, "Б", "note", 0.0, 0.0).unwrap();
    let forward = db
        .create_board_connection(board.id, first, second, &ConnectionSpec::default())
        .unwrap();
    let reverse_spec = ConnectionSpec {
        source_anchor: "left".into(),
        target_anchor: "right".into(),
        ..Default::default()
    };
    let reverse = db.create_board_connection(board.id, second, first, &reverse_spec).unwrap();
    let rows = db.list_board_connections(board.id).unwrap();
    let mut ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
    ids.sort();
    let mut expected = vec![forward, reverse];
    expected.sort();
    assert_eq!(ids, expected);
}

#[test]
fn story_variables_and_typed_connections_round_trip() {
    let (_dir, db) = setup();
    let board = db.get_default_board().unwrap().unwrap();
    let source = db.create_board_card(board.id, "Выбор", "choice", 0.0, 0.0).unwrap();
    let target = db.create_board_card(board.id, "Ветка", "scene", 0.0, 0.0).unwrap();
    let spec = ConnectionSpec {
        connection_type: "choice".into(),
        label: "Открыть дверь".into(),
        ..Default::default()
    };
    let connection_id = db.create_board_connection(board.id, source, target, &spec).unwrap();
    db.update_board_connection(
        connection_id,
        &ConnectionPatch {
            label: Some("Войти".into()),
            connection_type: Some("choice".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let connection = db.list_board_connections(board.id).unwrap().remove(0);
    assert_eq!(connection.connection_type, "choice");
    assert_eq!(connection.label, "Войти");

    let variable_id = db
        .create_story_variable(board.id, "has_key", "boolean", "true", "Есть ли у героя ключ")
        .unwrap();
    let variable = db.list_story_variables(board.id).unwrap().remove(0);
    assert_eq!(variable.id, variable_id);
    assert_eq!(variable.name, "has_key");
    assert_eq!(variable.initial_value, "true");
    db.update_story_variable(
        variable_id,
        &StoryVariablePatch {
            initial_value: Some("false".into()),
            description: Some("Ключ отсутствует".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let changed = db.list_story_variables(board.id).unwrap().remove(0);
    assert_eq!(changed.initial_value, "false");
    assert_eq!(changed.description, "Ключ отсутствует");
    db.delete_story_variable(variable_id).unwrap();
    assert!(db.list_story_variables(board.id).unwrap().is_empty());
}

#[test]
fn story_variable_validation() {
    let (_dir, db) = setup();
    let board = db.get_default_board().unwrap().unwrap();
    assert!(is_validation(&db.create_story_variable(board.id, "  ", "boolean", "false", "").unwrap_err()));
    assert!(is_validation(&db.create_story_variable(board.id, "x", "color", "false", "").unwrap_err()));
}


#[test]
fn dialogue_sequence_is_created_atomically_with_fields_and_next_edges() {
    use craftistory_core::story_graph::Utterance;
    let (_dir, db) = setup();
    let board = db.get_default_board().unwrap().unwrap();
    let utterances = vec![
        Utterance {
            speaker: "Арина".into(),
            dialogue_text: "Где ты был?".into(),
            stage_direction: "Арина отворачивается".into(),
        },
        Utterance {
            speaker: "Илья".into(),
            dialogue_text: "В старом порту.".into(),
            stage_direction: String::new(),
        },
    ];
    let (dialogue_id, line_ids) = db.create_dialogue_sequence(
        board.id, "Разговор у порта", "Герой выясняет правду", &utterances, 100.0, 140.0,
    ).unwrap();

    assert_eq!(line_ids.len(), 2);
    let cards = db.list_board_cards(board.id).unwrap();
    let dialogue = cards.iter().find(|card| card.id == dialogue_id).unwrap();
    assert_eq!(dialogue.card_type, "dialogue");
    assert_eq!((dialogue.width,dialogue.height),(352.,200.));
    assert_eq!(dialogue.title, "Разговор у порта");
    let dialogue_extra: serde_json::Value = serde_json::from_str(&dialogue.extra_json).unwrap();
    assert_eq!(dialogue_extra["dialogue_purpose"], "Герой выясняет правду");

    let first = cards.iter().find(|card| card.id == line_ids[0]).unwrap();
    let first_extra: serde_json::Value = serde_json::from_str(&first.extra_json).unwrap();
    assert_eq!(first.card_type, "line");
    assert_eq!((first.width,first.height),(300.,160.));
    assert_eq!(first_extra["speaker"], "Арина");
    assert_eq!(first_extra["dialogue_text"], "Где ты был?");
    assert_eq!(first_extra["stage_direction"], "Арина отворачивается");
    assert_eq!(first.x, 570.0);

    let edges = db.list_board_connections(board.id).unwrap();
    assert_eq!(edges.len(), 2);
    assert_eq!(edges[0].source_card_id, dialogue_id);
    assert_eq!(edges[0].target_card_id, line_ids[0]);
    assert_eq!(edges[1].source_card_id, line_ids[0]);
    assert_eq!(edges[1].target_card_id, line_ids[1]);
    assert!(edges.iter().all(|edge| edge.connection_type == "next"));
}

#[test]
fn dialogue_sequence_rejects_empty_title_or_utterances_without_partial_rows() {
    use craftistory_core::story_graph::Utterance;
    let (_dir, db) = setup();
    let board = db.get_default_board().unwrap().unwrap();
    assert!(db.create_dialogue_sequence(board.id, " ", "", &[Utterance::default()], 0.0, 0.0).is_err());
    assert!(db.create_dialogue_sequence(board.id, "Название", "", &[], 0.0, 0.0).is_err());
    assert!(db.list_board_cards(board.id).unwrap().is_empty());
    assert!(db.list_board_connections(board.id).unwrap().is_empty());
}

#[test]
fn renaming_custom_category_keeps_its_objects_and_identifier() {
    let (_dir, db) = setup();
    let category = db.create_category("Черновики").unwrap();
    let object = db.create_world_object(category, "Старая башня").unwrap();
    db.update_world_object(object, &WorldObjectPatch {
        description: Some("История башни".into()), ..Default::default()
    }).unwrap();
    let category_before = db.list_categories().unwrap().into_iter().find(|item| item.id == category).unwrap();
    let objects_before = db.list_world_objects(category).unwrap();
    let path = db.path().to_path_buf();

    // «Локации» уже является встроенной категорией; для успешного переименования имя должно быть свободным.
    db.rename_category(category, "  Архив локаций  ").unwrap();
    db.rename_category(category, "Архив локаций").unwrap(); // собственное имя менять не запрещено
    db.close().unwrap();
    let db = ProjectDatabase::open(path).unwrap();

    let renamed = db.list_categories().unwrap().into_iter().find(|item| item.id == category).unwrap();
    assert_eq!(renamed, Category { name: "Архив локаций".into(), ..category_before });
    assert_eq!(db.list_world_objects(category).unwrap(), objects_before);
    assert_eq!(db.get_world_object(object).unwrap().unwrap().category_id, category);
}

#[test]
fn renaming_category_rejects_duplicate_builtin_and_custom_names_without_changing_records() {
    let (_dir, db) = setup();
    let builtin = db.list_categories().unwrap().into_iter().find(|item| item.name == "Локации").unwrap().id;
    let source = db.create_category("Черновики").unwrap();
    let custom = db.create_category("Архив").unwrap();
    for (id, name) in [(builtin, "Город"), (source, "Старая башня"), (custom, "Документ")] {
        db.create_world_object(id, name).unwrap();
    }
    let categories_before = db.list_categories().unwrap();
    let objects_before: Vec<_> = [builtin, source, custom].into_iter()
        .map(|id| db.list_world_objects(id).unwrap()).collect();

    for name in ["  Локации  ", "Архив"] {
        let error = db.rename_category(source, name).unwrap_err();
        assert!(is_validation(&error), "{error}");
        assert_eq!(error.to_string(), "Категория с таким названием уже существует");
    }
    let path = db.path().to_path_buf();
    db.close().unwrap();
    let db = ProjectDatabase::open(path).unwrap();
    assert_eq!(db.list_categories().unwrap(), categories_before);
    for (id, expected) in [builtin, source, custom].into_iter().zip(objects_before) {
        assert_eq!(db.list_world_objects(id).unwrap(), expected);
    }
}

#[test]
fn creating_category_rejects_existing_builtin_and_custom_names_without_duplicates() {
    let (_dir, db) = setup();
    db.create_category("Архив").unwrap();
    let categories_before = db.list_categories().unwrap();
    for name in ["Локации", "  Архив  "] {
        let error = db.create_category(name).unwrap_err();
        assert!(is_validation(&error), "{error}");
        assert_eq!(error.to_string(), "Категория с таким названием уже существует");
    }
    assert_eq!(db.list_categories().unwrap(), categories_before);
}

#[test]
fn built_in_category_cannot_be_renamed() {
    let (_dir, db) = setup();
    let category = db.list_categories().unwrap()[0].clone();

    db.rename_category(category.id, "Изменённая встроенная").unwrap();

    let unchanged = db.list_categories().unwrap().into_iter().find(|item| item.id == category.id).unwrap();
    assert_eq!(unchanged.name, category.name);
    assert!(unchanged.is_default);
}

#[test]
fn deleting_custom_category_cascades_to_its_objects() {
    let (_dir, db) = setup();
    let category = db.create_category("Временные").unwrap();
    let object = db.create_world_object(category, "Временный объект").unwrap();

    assert!(db.delete_category(category).unwrap());
    assert!(db.get_world_object(object).unwrap().is_none());
    assert!(!db.list_categories().unwrap().iter().any(|item| item.id == category));
}


#[test]
fn renaming_category_rejects_blank_name() {
    let (_dir, db) = setup();
    let category = db.create_category("Заметки").unwrap();
    assert!(is_validation(&db.rename_category(category, "   ").unwrap_err()));
    let unchanged = db.list_categories().unwrap().into_iter().find(|item| item.id == category).unwrap();
    assert_eq!(unchanged.name, "Заметки");
}

#[test]
fn page_updates_require_an_affected_row_but_empty_and_other_patches_keep_existing_semantics() {
    let (_dir, db) = setup();
    let id = db.create_page("Текст", PageKind::Page, None).unwrap();
    let patch = PagePatch { content: Some("<p>Текст</p>".into()), ..Default::default() };
    db.update_page(id, &patch).unwrap();
    db.update_page(id, &patch).unwrap(); // same values still match a row
    db.connection().execute_batch("CREATE TRIGGER ignore_page BEFORE UPDATE ON pages BEGIN SELECT RAISE(IGNORE); END;").unwrap();
    assert!(is_validation(&db.update_page(id, &PagePatch { content: Some("Не записано".into()), ..Default::default() }).unwrap_err()));
    assert_eq!(db.get_page(id).unwrap().unwrap().content, "<p>Текст</p>");
    db.connection().execute_batch("DROP TRIGGER ignore_page;").unwrap();
    db.delete_page(id).unwrap();
    assert!(!db.page_exists(id).unwrap());
    assert!(is_validation(&db.update_page(id, &patch).unwrap_err()));
    db.update_page(id, &PagePatch::default()).unwrap();
    // Non-page SetClause callers retain their old result semantics.
    db.update_world_object(9999, &WorldObjectPatch { name: Some("Не существует".into()), ..Default::default() }).unwrap();
}

#[test]
fn recovery_is_explicit_atomic_checked_and_never_redirects_to_existing_page() {
    let (_dir, db) = setup();
    let old = db.create_page("Старый", PageKind::Page, None).unwrap();
    let other = db.create_page("Другой", PageKind::Page, None).unwrap();
    let html = "<h1>Восстановлено</h1><p><b>Ёж</b> <img src='assets/pic.png'/></p>";
    assert!(db.recover_deleted_page(old, "Копия", html).is_err());
    db.delete_page(old).unwrap();
    let before = db.list_pages().unwrap();
    db.connection().execute_batch("CREATE TRIGGER ignore_recovery BEFORE INSERT ON pages BEGIN SELECT RAISE(IGNORE); END;").unwrap();
    assert!(db.recover_deleted_page(old, "Копия", html).is_err());
    assert_eq!(db.list_pages().unwrap(), before);
    db.connection().execute_batch("DROP TRIGGER ignore_recovery; CREATE TRIGGER alter_recovery AFTER INSERT ON pages BEGIN UPDATE pages SET content='different' WHERE id=NEW.id; END;").unwrap();
    assert!(db.recover_deleted_page(old, "Копия", html).is_err());
    assert_eq!(db.list_pages().unwrap(), before);
    db.connection().execute_batch("DROP TRIGGER alter_recovery;").unwrap();
    let id = db.recover_deleted_page(old, "Копия", html).unwrap();
    assert_ne!(id, old);
    assert_ne!(id, other);
    assert_eq!(db.get_page(id).unwrap().unwrap().content, html);
    assert_eq!(db.get_page(other).unwrap().unwrap(), before[0]);
}

#[test]
fn deliberate_tree_delete_never_removes_last_text_page_and_returns_verified_replacement() {
    let (_dir, db) = setup();
    let folder = db.create_page("Папка", PageKind::Folder, None).unwrap();
    let active = db.create_page("Текст", PageKind::Page, Some(folder)).unwrap();
    let board = db.create_page("Доска", PageKind::Page, None).unwrap();
    db.update_page(board, &PagePatch { content: Some("ww:space:1".into()), ..Default::default() }).unwrap();
    let before = db.list_pages().unwrap();
    assert!(db.delete_page_preserving_editor(active, active).is_err());
    assert!(db.delete_page_preserving_editor(folder, active).is_err());
    assert_eq!(db.list_pages().unwrap(), before);
    let next = db.create_page("Следующий", PageKind::Page, None).unwrap();
    let replacement = db.delete_page_preserving_editor(folder, active).unwrap().unwrap();
    assert_eq!(replacement.id, next);
    assert!(!db.page_exists(active).unwrap());
    assert!(!db.page_exists(folder).unwrap());
    assert!(db.page_exists(board).unwrap());
    assert!(db.delete_page_preserving_editor(board, active).is_err());
    assert!(db.page_exists(board).unwrap());
    assert!(db.delete_page_preserving_editor(board, next).unwrap().is_none());
}

#[test]
fn lazy_map_file_and_workspace_are_atomic_and_retired_maps_not_revived() {
    use serde_json::json;
    use craftistory_core::{map_model::SETTING_KEY, models::PageKind, storage::ProjectDatabase};
    let d=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(d.path().join("lazy.nw")).unwrap();
    db.create_page("Text",PageKind::Page,None).unwrap();
    let value=json!({"markers":[{"id":"a","extension":"keep"}],"connections":[],"drawings":[],"extension":{"unknown":true}});
    for (name, trigger) in [
        ("aborted",format!("CREATE TRIGGER aborted BEFORE INSERT ON project_meta WHEN NEW.key='{SETTING_KEY}' BEGIN SELECT RAISE(ABORT,'no'); END;")),
        ("ignored",format!("CREATE TRIGGER ignored BEFORE INSERT ON project_meta WHEN NEW.key='{SETTING_KEY}' BEGIN SELECT RAISE(IGNORE); END;")),
        ("rewritten",format!("CREATE TRIGGER rewritten AFTER INSERT ON project_meta WHEN NEW.key='{SETTING_KEY}' BEGIN UPDATE project_meta SET value='{{}}' WHERE key=NEW.key; END;")),
        ("flag", "CREATE TRIGGER flag BEFORE INSERT ON project_meta WHEN NEW.key='ww_first_map' BEGIN SELECT RAISE(IGNORE); END;".into()),
        ("page", "CREATE TRIGGER page BEFORE UPDATE OF content ON pages WHEN NEW.content LIKE 'ww:map:%' BEGIN SELECT RAISE(IGNORE); END;".into()),
    ] {
        db.connection().execute_batch(&trigger).unwrap();
        assert!(db.create_map_file_verified(None,Some(value.clone())).is_err());
        assert_eq!(db.list_pages().unwrap().len(),1);
        assert!(db.get_project_setting("ww_first_map").unwrap().is_none());
        assert!(db.get_project_setting(SETTING_KEY).unwrap().is_none());
        db.connection().execute_batch(&format!("DROP TRIGGER {name}")).unwrap();
    }
    let (id,suffix)=db.create_map_file_verified(None,Some(value.clone())).unwrap();
    assert_eq!(suffix,"");
    assert_eq!(db.get_page(id).unwrap().unwrap().content,"ww:map:");
    assert_eq!(db.get_project_setting(SETTING_KEY).unwrap(),Some(value.clone()));
    assert!(db.create_map_file_verified(None,Some(value.clone())).is_err());
    db.delete_page(id).unwrap();
    let second_value=json!({"markers":[],"connections":[],"drawings":[]});
    let (new_id,suffix)=db.create_map_file_verified(None,Some(second_value.clone())).unwrap();
    assert_ne!(id,new_id);
    assert_eq!(suffix,format!(":{new_id}"));
    assert_eq!(db.get_project_setting(SETTING_KEY).unwrap(),Some(value));
    assert_eq!(db.get_project_setting(&format!("{SETTING_KEY}{suffix}")).unwrap(),Some(second_value));
    let reopen=ProjectDatabase::open(db.path()).unwrap();
    assert_eq!(reopen.get_page(new_id).unwrap().unwrap().content,format!("ww:map:{suffix}"));
}

#[test]
fn legacy_map_update_requires_live_unbound_atlas_and_explicit_file_preserves_legacy() {
    use serde_json::json;
    use craftistory_core::{map_model::SETTING_KEY, models::PageKind, storage::ProjectDatabase};
    let d=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(d.path().join("legacy.nw")).unwrap();
    db.create_page("Text",PageKind::Page,None).unwrap();
    let old=json!({"markers":[],"connections":[],"drawings":[],"extension":42});
    let new=json!({"markers":[],"connections":[],"drawings":[],"extension":43});
    assert!(db.write_legacy_map_workspace_verified(new.clone(),|v,_|Ok(v)).is_err());
    db.set_project_setting(SETTING_KEY,&old).unwrap();
    assert!(db.create_map_file_verified(None,Some(new.clone())).is_err());
    db.write_legacy_map_workspace_verified(new.clone(),|v,p|{assert_eq!(p,Some(&old));Ok(v)}).unwrap();
    let (f,suffix)=db.create_map_file_verified(None,None).unwrap();
    assert_eq!(suffix,"");
    assert_eq!(db.get_project_setting(SETTING_KEY).unwrap(),Some(new.clone()));
    assert!(db.write_legacy_map_workspace_verified(old.clone(),|v,_|Ok(v)).is_err());
    assert_eq!(db.get_project_setting(SETTING_KEY).unwrap(),Some(new));
    assert_eq!(db.get_page(f).unwrap().unwrap().content,"ww:map:");
}

#[test]
fn verified_manuscript_write_rolls_back_trigger_rewrites_and_preserves_exact_metadata() {
    use craftistory_core::{storage::ProjectDatabase,models::{PageKind,PagePatch}};
    let tmp=tempfile::tempdir().unwrap();let path=tmp.path().join("manuscript.nw");let db=ProjectDatabase::open(&path).unwrap();
    let folder=db.create_page("Папка",PageKind::Folder,None).unwrap();let other_folder=db.create_page("Другая папка",PageKind::Folder,None).unwrap();
    let id=db.create_page("Исходная",PageKind::Page,Some(folder)).unwrap();let other=db.create_page("Другая",PageKind::Page,None).unwrap();
    db.update_page(id,&PagePatch{content:Some("<p>Оригинал</p>".into()),..Default::default()}).unwrap();db.update_page(other,&PagePatch{content:Some("<p>Не изменять</p>".into()),..Default::default()}).unwrap();
    let trigger_count:i64=db.connection().query_row("SELECT count(*) FROM sqlite_master WHERE type='trigger'",[],|r|r.get(0)).unwrap();assert_eq!(trigger_count,0,"default project has no production triggers");
    let external=ProjectDatabase::open(&path).unwrap();
    external.update_page(id,&PagePatch{title:Some("Внешнее название".into()),parent_id:Some(Some(other_folder)),sort_order:Some(7),..Default::default()}).unwrap();
    let original=external.get_page(id).unwrap().unwrap();let other_original=external.get_page(other).unwrap().unwrap();
    let draft="<p>Редактор — 世界 👩‍💻\0 точные байты</p>";
    let cases=[
        ("BEFORE","SELECT RAISE(ABORT,'reject manuscript');".to_string()),
        ("BEFORE","SELECT RAISE(IGNORE);".to_string()),
        ("AFTER","UPDATE pages SET content=OLD.content WHERE id=NEW.id;".to_string()),
        ("AFTER","UPDATE pages SET content='<p>Другой текст</p>' WHERE id=NEW.id;".to_string()),
        ("AFTER","DELETE FROM pages WHERE id=NEW.id;".to_string()),
        ("AFTER",format!("UPDATE pages SET title='Побочное изменение' WHERE id={other};")),
        ("AFTER","UPDATE pages SET title='Подмена названия',sort_order=98 WHERE id=NEW.id;".to_string()),
    ];
    for (when,body) in cases {
        external.connection().execute_batch(&format!("CREATE TRIGGER manuscript_test {when} UPDATE OF content ON pages WHEN NEW.id={id} BEGIN {body} END;")).unwrap();
        assert!(db.save_text_page_verified(id,draft).is_err(),"trigger {body} must not report success");
        assert_eq!(external.get_page(id).unwrap().unwrap(),original,"original raw row changed under {body}");assert_eq!(external.get_page(other).unwrap().unwrap(),other_original);
        external.connection().execute_batch("DROP TRIGGER manuscript_test;").unwrap();
    }
    db.save_text_page_verified(id,draft).unwrap();let saved=external.get_page(id).unwrap().unwrap();assert_eq!(saved.content,draft);assert_eq!(saved.title,original.title);assert_eq!(saved.parent_id,original.parent_id);assert_eq!(saved.sort_order,original.sort_order);assert_eq!(saved.node_type,original.node_type);assert_eq!(saved.created_at,original.created_at);assert_eq!(external.get_page(other).unwrap().unwrap(),other_original);
    // Same exact content remains a valid ordinary write, with old timestamp semantics.
    db.save_text_page_verified(id,draft).unwrap();assert_eq!(external.get_page(id).unwrap().unwrap().content,draft);
    for marker in ["ww:map:","ww:space:99","ww:unknown:future"]{
        external.update_page(id,&PagePatch{content:Some(marker.into()),..Default::default()}).unwrap();let stored=external.get_page(id).unwrap().unwrap();
        assert!(db.save_text_page_verified(id,draft).is_err());assert_eq!(external.get_page(id).unwrap().unwrap(),stored);
    }
    external.update_page(id,&PagePatch{node_type:Some(PageKind::Folder),content:Some("ordinary content".into()),..Default::default()}).unwrap();let stored=external.get_page(id).unwrap().unwrap();assert!(db.save_text_page_verified(id,draft).is_err());assert_eq!(external.get_page(id).unwrap().unwrap(),stored);
    external.update_page(id,&PagePatch{node_type:Some(PageKind::Page),..Default::default()}).unwrap();db.save_text_page_verified(id,draft).unwrap();
    external.delete_page(id).unwrap();assert!(db.save_text_page_verified(id,draft).is_err());assert!(external.get_page(id).unwrap().is_none());assert_eq!(external.get_page(other).unwrap().unwrap(),other_original);
}

#[test]
fn verified_manuscript_large_content_reopens_byte_exact() {
    use craftistory_core::{storage::ProjectDatabase,models::PageKind};
    let tmp=tempfile::tempdir().unwrap();let path=tmp.path().join("large.nw");let db=ProjectDatabase::open(&path).unwrap();let id=db.create_page("Большая рукопись",PageKind::Page,None).unwrap();
    let html=format!("<p>{}</p>","Вечером над рекой поднялся густой туман. ".repeat(55_000));assert!(html.chars().count()>2_000_000);
    db.save_text_page_verified(id,&html).unwrap();let reopen=ProjectDatabase::open(&path).unwrap();assert_eq!(reopen.get_page(id).unwrap().unwrap().content.as_bytes(),html.as_bytes());
}

#[test]
fn manuscript_compare_and_swap_matches_exact_raw_and_conflict_copy_is_atomic() {
    use craftistory_core::{storage::{ProjectDatabase,TextPageSource},models::{PageKind,PagePatch}};
    let tmp=tempfile::tempdir().unwrap();let path=tmp.path().join("conflict.nw");let a=ProjectDatabase::open(&path).unwrap();
    let folder=a.create_page("Папка",PageKind::Folder,None).unwrap();let id=a.create_page("Глава",PageKind::Page,Some(folder)).unwrap();let other=a.create_page("Другая",PageKind::Page,None).unwrap();
    let original="  <p>Оригинал &amp; текст</p>\n";let remote="<h1>Версия Б</h1><p>Удалённая правка \0 👩‍💻</p>";let local="<h1>Черновик А</h1><p>Локальная правка</p>";
    a.update_page(id,&PagePatch{content:Some(original.into()),..Default::default()}).unwrap();let b=ProjectDatabase::open(&path).unwrap();
    assert_eq!(a.text_page_source(id,original).unwrap(),TextPageSource::Current);assert_eq!(a.text_page_source(id,original.trim()).unwrap(),TextPageSource::Changed);
    b.update_page(id,&PagePatch{title:Some("Новое название".into()),sort_order:Some(9),..Default::default()}).unwrap();assert_eq!(a.text_page_source(id,original).unwrap(),TextPageSource::Current);
    assert_eq!(b.save_text_page_if_unchanged(id,original,remote).unwrap(),TextPageSource::Current);let remote_row=b.get_page(id).unwrap().unwrap();let other_row=b.get_page(other).unwrap().unwrap();
    let writes=a.connection().total_changes();assert_eq!(a.save_text_page_if_unchanged(id,original,local).unwrap(),TextPageSource::Changed);assert_eq!(a.connection().total_changes(),writes);assert_eq!(b.get_page(id).unwrap().unwrap(),remote_row);
    b.connection().execute_batch(&format!("CREATE TRIGGER reject_copy AFTER INSERT ON pages BEGIN UPDATE pages SET title='Побочный эффект' WHERE id={id}; END;")).unwrap();
    assert!(a.recover_conflicted_page(id,original,local).is_err());assert_eq!(b.list_pages().unwrap().len(),3);assert_eq!(b.get_page(id).unwrap().unwrap(),remote_row);assert_eq!(b.get_page(other).unwrap().unwrap(),other_row);b.connection().execute_batch("DROP TRIGGER reject_copy;").unwrap();
    let copy=a.recover_conflicted_page(id,original,local).unwrap();assert_ne!(copy,id);let row=b.get_page(copy).unwrap().unwrap();assert_eq!(row.title,"Копия черновика");assert_eq!(row.parent_id,None);assert_eq!(row.content,local);assert_eq!(b.get_page(id).unwrap().unwrap(),remote_row);
    // Conflict disappeared: ordinary CAS retry is safe, and no duplicate is made.
    b.update_page(id,&PagePatch{content:Some(original.into()),..Default::default()}).unwrap();let count=b.list_pages().unwrap().len();assert!(a.recover_conflicted_page(id,original,local).is_err());assert_eq!(b.list_pages().unwrap().len(),count);
    assert_eq!(a.save_text_page_if_unchanged(id,original,local).unwrap(),TextPageSource::Current);let saved=b.get_page(id).unwrap().unwrap();assert_eq!(saved.content,local);assert_eq!(saved.title,"Новое название");assert_eq!(saved.parent_id,Some(folder));assert_eq!(saved.sort_order,9);
    b.update_page(id,&PagePatch{content:Some("ww:map::17".into()),..Default::default()}).unwrap();let map=b.get_page(id).unwrap().unwrap();assert_eq!(a.text_page_source(id,local).unwrap(),TextPageSource::Repurposed);assert_eq!(a.save_text_page_if_unchanged(id,local,remote).unwrap(),TextPageSource::Repurposed);let copy2=a.recover_conflicted_page(id,local,remote).unwrap();assert_eq!(b.get_page(id).unwrap().unwrap(),map);assert_eq!(b.get_page(copy2).unwrap().unwrap().content,remote);
    b.delete_page(id).unwrap();assert_eq!(a.text_page_source(id,local).unwrap(),TextPageSource::Missing);assert_eq!(a.save_text_page_if_unchanged(id,local,remote).unwrap(),TextPageSource::Missing);assert!(b.get_page(id).unwrap().is_none());
}

fn space_test_board(db: &ProjectDatabase, page: i64) -> i64 {
    db.get_page(page).unwrap().unwrap().content.strip_prefix("ww:space:").unwrap().parse().unwrap()
}

fn space_test_snapshot(db: &ProjectDatabase) -> Vec<Vec<Vec<rusqlite::types::Value>>> {
    ["pages", "boards", "board_cards", "board_connections", "story_variables",
     "world_objects", "world_categories", "project_meta", "sqlite_sequence"]
        .into_iter().map(|table| {
            let order = match table { "project_meta" => "key", "sqlite_sequence" => "name", _ => "id" };
            let mut stmt = db.connection().prepare(&format!("SELECT * FROM {table} ORDER BY {order}")).unwrap();
            let n = stmt.column_count();
            let rows = stmt.query_map([], |row| (0..n).map(|i| row.get::<_, rusqlite::types::Value>(i)).collect::<rusqlite::Result<Vec<_>>>())
                .unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
            rows
        }).collect()
}

#[test]
fn verified_owned_space_deletes_only_last_alias_and_its_graph_even_with_legacy_foreign_keys_off() {
    let (td, db) = setup();
    let path = db.path().to_path_buf();
    let manuscript = db.create_page("Рукопись", PageKind::Page, None).unwrap();
    let legacy = db.get_default_board().unwrap().unwrap();
    let old_card = db.create_board_card(legacy.id, "Старый", "scene", 10., 20.).unwrap();
    let first = db.create_space_file_verified(None).unwrap();
    assert_eq!(space_test_board(&db, first), legacy.id);
    assert!(db.get_project_setting(&format!("ww_owned_space_board:{}", legacy.id)).unwrap().is_none());
    let old_unbound = db.create_board("Неизвестная прежняя доска").unwrap();
    let old_orphan_card = db.create_board_card(old_unbound, "Не удалять", "ending", 20., 30.).unwrap();
    let folder = db.create_page("Папка пространства", PageKind::Folder, None).unwrap();
    let page = db.create_space_file_verified(Some(folder)).unwrap();
    let owned = space_test_board(&db, page);
    assert_ne!(owned, legacy.id);
    assert_ne!(owned, old_unbound);
    let key = format!("ww_owned_space_board:{owned}");
    let provenance = db.get_project_setting(&key).unwrap().unwrap();
    assert_eq!(provenance["page_id"], page);
    assert_eq!(provenance["board_id"], owned);
    let a = db.create_board_card(owned, "Начало", "scene", 0., 0.).unwrap();
    let b = db.create_board_card(owned, "Конец", "ending", 100., 100.).unwrap();
    let edge = db.create_board_connection(owned, a, b, &ConnectionSpec::default()).unwrap();
    let var = db.create_story_variable(owned, "флаг", "boolean", "false", "").unwrap();
    let category = db.list_categories().unwrap()[0].id;
    let world = db.create_world_object(category, "Мир сохранён").unwrap();
    db.update_board_card(a, &BoardCardPatch { linked_object_type: Some("world".into()), linked_object_id: Some(Some(world)), ..Default::default() }).unwrap();
    let copy = db.duplicate_page(page, "Другой вид той же доски").unwrap();
    db.move_page(copy, None, None).unwrap();
    let folder_alias = db.create_page("Импортированный псевдоним", PageKind::Folder, None).unwrap();
    db.update_page(folder_alias, &PagePatch { content: Some(format!("ww:space:+000{owned}")), ..Default::default() }).unwrap();
    let map = db.create_map_file_verified(None, Some(json!({"markers":[], "custom":true}))).unwrap();
    let before_map = db.get_page(map.0).unwrap().unwrap();
    let before_world = db.get_world_object(world).unwrap().unwrap();
    let cards = db.list_board_cards(owned).unwrap();
    let edges = db.list_board_connections(owned).unwrap();
    let vars = db.list_story_variables(owned).unwrap();
    assert_eq!((edges[0].id, vars[0].id), (edge,var));
    // Legacy databases need explicit child removals: turn cascades off.
    db.connection().execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    db.set_active_board(owned);
    db.delete_page_preserving_editor(folder, manuscript).unwrap();
    assert!(!db.page_exists(page).unwrap());
    assert!(!db.page_exists(folder).unwrap());
    assert_eq!(db.get_default_board().unwrap().unwrap().id, owned);
    assert_eq!(db.list_board_cards(owned).unwrap(), cards);
    assert_eq!(db.list_board_connections(owned).unwrap(), edges);
    assert_eq!(db.list_story_variables(owned).unwrap(), vars);
    db.delete_page_preserving_editor(copy, manuscript).unwrap();
    assert!(!db.list_board_cards(owned).unwrap().is_empty());
    db.delete_page_preserving_editor(folder_alias, manuscript).unwrap();
    assert!(db.list_board_cards(owned).unwrap().is_empty());
    assert!(db.list_board_connections(owned).unwrap().is_empty());
    assert!(db.list_story_variables(owned).unwrap().is_empty());
    assert!(db.get_project_setting(&key).unwrap().is_none());
    let exists: bool = db.connection().query_row("SELECT EXISTS(SELECT 1 FROM boards WHERE id=?1)", [owned], |r| r.get(0)).unwrap();
    assert!(!exists);
    assert_eq!(db.get_default_board().unwrap().unwrap(), legacy);
    // Deleting the first legacy wrapper must not erase the old board's user data.
    db.delete_page_preserving_editor(first, manuscript).unwrap();
    assert_eq!(db.list_board_cards(legacy.id).unwrap()[0].id, old_card);
    assert_eq!(db.list_board_cards(old_unbound).unwrap()[0].id, old_orphan_card);
    assert_eq!(db.get_page(map.0).unwrap().unwrap(), before_map);
    assert_eq!(db.get_world_object(world).unwrap().unwrap(), before_world);
    drop(db);
    let reopened=ProjectDatabase::open(&path).unwrap();
    assert_eq!(reopened.get_default_board().unwrap().unwrap(), legacy);
    assert_eq!(reopened.connection().query_row("SELECT COUNT(*) FROM boards", [], |r| r.get::<_,i64>(0)).unwrap(),2);
    assert_eq!(reopened.list_board_cards(old_unbound).unwrap()[0].id,old_orphan_card);
    assert_eq!(reopened.get_page(map.0).unwrap().unwrap(), before_map);
    assert_eq!(reopened.get_world_object(world).unwrap().unwrap(), before_world);
    drop(td);
}

#[test]
fn ambiguous_space_ownership_and_cross_board_edges_are_never_swept_or_cascaded() {
    let (_td, db) = setup();
    let text = db.create_page("Рукопись", PageKind::Page, None).unwrap();
    let default = db.get_default_board().unwrap().unwrap().id;
    let first = db.create_space_file_verified(None).unwrap();
    let old = db.create_board("Старое пространство").unwrap();
    let old_page = db.create_page("Старое", PageKind::Page, None).unwrap();
    db.update_page(old_page, &PagePatch {content:Some(format!("ww:space:{old}")),..Default::default()}).unwrap();
    let old_card = db.create_board_card(old,"Старые данные","scene",0.,0.).unwrap();
    db.delete_page_preserving_editor(old_page,text).unwrap();
    assert_eq!(db.list_board_cards(old).unwrap()[0].id,old_card);

    let page=db.create_space_file_verified(None).unwrap();let owned=space_test_board(&db,page);
    let malformed=db.create_page("Неизвестная ссылка",PageKind::Page,None).unwrap();
    db.update_page(malformed,&PagePatch{content:Some("ww:space:неизвестно".into()),..Default::default()}).unwrap();
    let c=db.create_board_card(owned,"Сохранить при сомнении","scene",0.,0.).unwrap();
    db.delete_page_preserving_editor(page,text).unwrap();
    assert_eq!(db.list_board_cards(owned).unwrap()[0].id,c);
    db.delete_page_preserving_editor(malformed,text).unwrap();
    // Removing an unrelated malformed alias is not permission to sweep old orphans.
    assert_eq!(db.list_board_cards(owned).unwrap()[0].id,c);

    let page=db.create_space_file_verified(None).unwrap();let cross=space_test_board(&db,page);
    let inside=db.create_board_card(cross,"Внутри","scene",0.,0.).unwrap();
    let outside=db.create_board_card(default,"Снаружи","ending",0.,0.).unwrap();
    let edge=db.create_board_connection(default,outside,inside,&ConnectionSpec::default()).unwrap();
    db.delete_page_preserving_editor(page,text).unwrap();
    assert_eq!(db.list_board_cards(cross).unwrap()[0].id,inside);
    assert_eq!(db.list_board_connections(default).unwrap()[0].id,edge);

    let page=db.create_space_file_verified(None).unwrap();let changed=space_test_board(&db,page);
    db.connection().execute("UPDATE boards SET title = 'Изменено извне' WHERE id=?1",[changed]).unwrap();
    let changed_card=db.create_board_card(changed,"Неизвестная принадлежность","scene",0.,0.).unwrap();
    db.delete_page_preserving_editor(page,text).unwrap();
    assert_eq!(db.list_board_cards(changed).unwrap()[0].id,changed_card);
    assert!(db.page_exists(first).unwrap());
    assert!(db.page_exists(text).unwrap());
}

#[test]
fn verified_space_creation_rolls_back_board_page_flag_and_ownership_on_rejected_writes() {
    let (_td,db)=setup();
    db.create_page("Рукопись",PageKind::Page,None).unwrap();
    // Failed first wrapper must not alter legacy board or set retirement flag.
    let before=space_test_snapshot(&db);
    db.connection().execute_batch("CREATE TRIGGER reject_space BEFORE INSERT ON project_meta WHEN NEW.key='ww_first_space' BEGIN SELECT RAISE(IGNORE); END;").unwrap();
    assert!(db.create_space_file_verified(None).is_err());
    assert_eq!(space_test_snapshot(&db),before);
    db.connection().execute_batch("DROP TRIGGER reject_space").unwrap();
    db.create_space_file_verified(None).unwrap();
    let before=space_test_snapshot(&db);
    for sql in [
        "CREATE TRIGGER reject_space BEFORE INSERT ON boards BEGIN SELECT RAISE(ABORT,'no'); END;",
        "CREATE TRIGGER reject_space BEFORE INSERT ON boards BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER reject_space AFTER INSERT ON boards BEGIN UPDATE boards SET title='Испорчено' WHERE id=NEW.id; END;",
        "CREATE TRIGGER reject_space BEFORE INSERT ON pages WHEN NEW.content LIKE 'ww:space:%' BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER reject_space AFTER INSERT ON pages WHEN NEW.content LIKE 'ww:space:%' BEGIN UPDATE pages SET content='ww:space:1' WHERE id=NEW.id; END;",
        "CREATE TRIGGER reject_space BEFORE INSERT ON project_meta WHEN NEW.key LIKE 'ww_owned_space_board:%' BEGIN SELECT RAISE(ABORT,'no'); END;",
        "CREATE TRIGGER reject_space BEFORE INSERT ON project_meta WHEN NEW.key LIKE 'ww_owned_space_board:%' BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER reject_space AFTER INSERT ON project_meta WHEN NEW.key LIKE 'ww_owned_space_board:%' BEGIN UPDATE project_meta SET value='{}' WHERE key=NEW.key; END;",
        "CREATE TRIGGER reject_space AFTER UPDATE ON project_meta WHEN NEW.key='ww_first_space' BEGIN UPDATE project_meta SET value='false' WHERE key=NEW.key; END;",
    ] {
        db.connection().execute_batch(sql).unwrap();
        assert!(db.create_space_file_verified(None).is_err(),"{sql}");
        assert_eq!(space_test_snapshot(&db),before,"{sql}");
        db.connection().execute_batch("DROP TRIGGER reject_space").unwrap();
    }
    let page=db.create_space_file_verified(None).unwrap();
    let board=space_test_board(&db,page);
    assert_eq!(db.get_project_setting(&format!("ww_owned_space_board:{board}")).unwrap().unwrap()["page_id"],page);
}

#[test]
fn verified_space_deletion_rolls_back_page_graph_ownership_and_unrelated_side_effects() {
    let (_td,db)=setup();
    let text=db.create_page("Рукопись",PageKind::Page,None).unwrap();
    let first=db.create_space_file_verified(None).unwrap();
    let folder=db.create_page("Папка",PageKind::Folder,None).unwrap();
    let page=db.create_space_file_verified(Some(folder)).unwrap();
    let board=space_test_board(&db,page);
    let a=db.create_board_card(board,"A","scene",0.,0.).unwrap();
    let b=db.create_board_card(board,"B","ending",1.,1.).unwrap();
    db.create_board_connection(board,a,b,&ConnectionSpec::default()).unwrap();
    db.create_story_variable(board,"var","text","x","").unwrap();
    db.set_active_board(board);
    let before=space_test_snapshot(&db);
    for sql in [
        format!("CREATE TRIGGER reject_space BEFORE DELETE ON pages WHEN OLD.id={page} BEGIN SELECT RAISE(IGNORE); END;"),
        format!("CREATE TRIGGER reject_space AFTER DELETE ON pages WHEN OLD.id={page} BEGIN UPDATE pages SET title='Испорчено' WHERE id={text}; END;"),
        format!("CREATE TRIGGER reject_space BEFORE DELETE ON board_connections WHEN OLD.board_id={board} BEGIN SELECT RAISE(IGNORE); END;"),
        format!("CREATE TRIGGER reject_space BEFORE DELETE ON story_variables WHEN OLD.board_id={board} BEGIN SELECT RAISE(ABORT,'no'); END;"),
        format!("CREATE TRIGGER reject_space BEFORE DELETE ON board_cards WHEN OLD.board_id={board} BEGIN SELECT RAISE(IGNORE); END;"),
        format!("CREATE TRIGGER reject_space BEFORE DELETE ON boards WHEN OLD.id={board} BEGIN SELECT RAISE(ABORT,'no'); END;"),
        format!("CREATE TRIGGER reject_space BEFORE DELETE ON boards WHEN OLD.id={board} BEGIN SELECT RAISE(IGNORE); END;"),
        format!("CREATE TRIGGER reject_space AFTER DELETE ON boards WHEN OLD.id={board} BEGIN UPDATE boards SET title='Испорчено' WHERE id=1; END;"),
        format!("CREATE TRIGGER reject_space BEFORE DELETE ON project_meta WHEN OLD.key='ww_owned_space_board:{board}' BEGIN SELECT RAISE(IGNORE); END;"),
    ] {
        db.connection().execute_batch(&sql).unwrap();
        assert!(db.delete_page_preserving_editor(folder,text).is_err(),"{sql}");
        assert_eq!(space_test_snapshot(&db),before,"{sql}");
        assert_eq!(db.get_default_board().unwrap().unwrap().id,board);
        db.connection().execute_batch("DROP TRIGGER reject_space").unwrap();
    }
    db.delete_page_preserving_editor(folder,text).unwrap();
    assert!(!db.page_exists(folder).unwrap()&&!db.page_exists(page).unwrap());
    assert!(db.page_exists(text).unwrap()&&db.page_exists(first).unwrap());
    assert!(db.list_board_cards(board).unwrap().is_empty());
}

#[test]
fn owned_space_with_externally_repurposed_origin_is_preserved_when_last_alias_is_deleted() {
    let (_td,db)=setup();
    let text=db.create_page("Основной текст",PageKind::Page,None).unwrap();
    db.create_space_file_verified(None).unwrap(); // legacy default
    let origin=db.create_space_file_verified(None).unwrap();
    let board=space_test_board(&db,origin);
    let alias=db.duplicate_page(origin,"Прежняя ссылка").unwrap();
    let card=db.create_board_card(board,"Не терять данные", "scene",0.,0.).unwrap();
    let key=format!("ww_owned_space_board:{board}");
    let provenance=db.get_project_setting(&key).unwrap();
    db.update_page(origin,&PagePatch{content:Some("<p>Внешние изменения</p>".into()),..Default::default()}).unwrap();
    db.delete_page_preserving_editor(alias,text).unwrap();
    assert!(!db.page_exists(alias).unwrap());
    assert_eq!(db.get_page(origin).unwrap().unwrap().content,"<p>Внешние изменения</p>");
    assert_eq!(db.list_board_cards(board).unwrap()[0].id,card);
    assert_eq!(db.get_project_setting(&key).unwrap(),provenance);
}

#[test]
fn verified_world_object_rename_is_name_only_noop_and_atomic_against_stale_or_rewritten_rows() {
    let (td,db)=setup();
    let path=db.path().to_path_buf();
    let cat=db.create_category("Мир").unwrap();
    let a=db.create_world_object(cat,"Старое имя").unwrap();
    let b=db.create_world_object(cat,"Другой объект").unwrap();
    db.update_world_object(a,&WorldObjectPatch{
        short_description:Some("Краткое".into()),description:Some("Описание".into()),
        image_path:Some("shared/картинка.png".into()),extra_json:Some(" { \"local\" : [1,2], \"name\":\"старое\" } ".into()),..Default::default()
    }).unwrap();
    let before=db.get_world_object(a).unwrap().unwrap();let before_b=db.get_world_object(b).unwrap().unwrap();
    let writes=db.connection().total_changes();
    assert_eq!(db.rename_world_object_verified(a,&before.name,&before.name).unwrap(),(before.clone(),false));
    assert_eq!(db.rename_world_object_verified(a,&before.name,"  Старое имя ").unwrap(),(before.clone(),false));
    assert!(db.rename_world_object_verified(a,&before.name,"   ").is_err());
    assert_eq!(db.connection().total_changes(),writes);
    for sql in [
        format!("CREATE TRIGGER reject_rename BEFORE UPDATE OF name ON world_objects WHEN OLD.id={a} BEGIN SELECT RAISE(IGNORE); END;"),
        format!("CREATE TRIGGER reject_rename BEFORE UPDATE OF name ON world_objects WHEN OLD.id={a} BEGIN SELECT RAISE(ABORT,'no'); END;"),
        format!("CREATE TRIGGER reject_rename AFTER UPDATE OF name ON world_objects WHEN OLD.id={a} BEGIN UPDATE world_objects SET name='Переписано' WHERE id={a}; END;"),
        format!("CREATE TRIGGER reject_rename AFTER UPDATE OF name ON world_objects WHEN OLD.id={a} BEGIN UPDATE world_objects SET extra_json='{{}}' WHERE id={a}; END;"),
        format!("CREATE TRIGGER reject_rename AFTER UPDATE OF name ON world_objects WHEN OLD.id={a} BEGIN UPDATE world_objects SET description='Переписано' WHERE id={b}; END;"),
    ] {
        db.connection().execute_batch(&sql).unwrap();
        assert!(db.rename_world_object_verified(a,&before.name,"Новое имя").is_err(),"{sql}");
        assert_eq!(db.get_world_object(a).unwrap().unwrap(),before);
        assert_eq!(db.get_world_object(b).unwrap().unwrap(),before_b);
        db.connection().execute_batch("DROP TRIGGER reject_rename").unwrap();
    }
    let external=ProjectDatabase::open(&path).unwrap();
    external.update_world_object(a,&WorldObjectPatch{name:Some("Чужая версия".into()),..Default::default()}).unwrap();
    let remote=external.get_world_object(a).unwrap().unwrap();
    assert!(db.rename_world_object_verified(a,&before.name,"Не перезаписывать").is_err());
    assert_eq!(db.get_world_object(a).unwrap().unwrap(),remote);
    external.update_world_object(a,&WorldObjectPatch{description:Some("Внешнее описание".into()),..Default::default()}).unwrap();
    let remote=external.get_world_object(a).unwrap().unwrap();
    let (updated,changed)=db.rename_world_object_verified(a,&remote.name,"  Имя 世界  ").unwrap();
    assert!(changed);
    let mut expected=remote;expected.name="Имя 世界".into();expected.updated_at=updated.updated_at.clone();
    assert_eq!(updated,expected);
    external.delete_world_object(b).unwrap();
    assert!(db.rename_world_object_verified(b,&before_b.name,"Не восстанавливать").is_err());
    assert!(db.get_world_object(b).unwrap().is_none());
    drop(external);drop(db);
    let reopened=ProjectDatabase::open(&path).unwrap();
    assert_eq!(reopened.get_world_object(a).unwrap().unwrap(),updated);
    assert!(reopened.get_world_object(b).unwrap().is_none());
    drop(td);
}

#[test]
fn verified_board_drag_is_atomic_and_position_only_against_rejected_or_rewritten_updates() {
    let (_td, db) = setup();
    let path = db.path().to_path_buf();
    let space = db.create_space_file_verified(None).unwrap();
    let board = space_test_board(&db, space);
    let other_space = db.create_space_file_verified(None).unwrap();
    let other_board = space_test_board(&db, other_space);
    let a = db.create_board_card(board, "Сцена", "scene", 10., 20.).unwrap();
    let b = db.create_board_card(board, "Диалог", "dialogue", 420., 120.).unwrap();
    let c = db.create_board_card(other_board, "Другая доска", "note", 89., 96.).unwrap();
    db.update_board_card(a, &BoardCardPatch {
        content: Some("Сцена с данными 世界".into()),
        extra_json: Some(" { \"custom\" : [1,2], \"name\" : \"сохранить\" } ".into()),
        width: Some(300.), height: Some(210.), color: Some("#101010".into()),
        ..Default::default()
    }).unwrap();
    db.create_board_connection(board, a, b, &ConnectionSpec::default()).unwrap();
    let before = db.list_board_cards(board).unwrap();
    let unrelated = db.list_board_cards(other_board).unwrap();
    let edges = db.list_board_connections(board).unwrap();
    let changes = [
        BoardPositionChange { id: a, original: (10., 20.), proposed: (13.5, 25.25) },
        BoardPositionChange { id: b, original: (420., 120.), proposed: (423.5, 125.25) },
    ];
    let count = db.connection().total_changes();
    let unchanged = changes.map(|change| BoardPositionChange { proposed: change.original, ..change });
    db.move_board_cards_verified(space, board, &unchanged).unwrap();
    assert_eq!(db.connection().total_changes(), count);
    assert!(db.move_board_cards_verified(space, board, &[changes[0], changes[0]]).is_err());
    assert!(db.move_board_cards_verified(space, board, &[BoardPositionChange { proposed: (f64::NAN, 1.), ..changes[0] }]).is_err());
    assert_eq!(db.connection().total_changes(), count);
    for sql in [
        format!("CREATE TRIGGER reject_move BEFORE UPDATE OF x,y ON board_cards WHEN OLD.id={b} BEGIN SELECT RAISE(ABORT,'no'); END;"),
        format!("CREATE TRIGGER reject_move BEFORE UPDATE OF x,y ON board_cards WHEN OLD.id={b} BEGIN SELECT RAISE(IGNORE); END;"),
        format!("CREATE TRIGGER reject_move AFTER UPDATE OF x,y ON board_cards WHEN OLD.id={b} BEGIN UPDATE board_cards SET x=999 WHERE id={b}; END;"),
        format!("CREATE TRIGGER reject_move AFTER UPDATE OF x,y ON board_cards WHEN OLD.id={b} BEGIN UPDATE board_cards SET content='other' WHERE id={a}; END;"),
        format!("CREATE TRIGGER reject_move AFTER UPDATE OF x,y ON board_cards WHEN OLD.id={b} BEGIN UPDATE board_cards SET y=888 WHERE id={c}; END;"),
    ] {
        db.connection().execute_batch(&sql).unwrap();
        assert!(db.move_board_cards_verified(space, board, &changes).is_err(), "{sql}");
        assert_eq!(db.list_board_cards(board).unwrap(), before);
        assert_eq!(db.list_board_cards(other_board).unwrap(), unrelated);
        assert_eq!(db.list_board_connections(board).unwrap(), edges);
        let reopened = ProjectDatabase::open(&path).unwrap();
        assert_eq!(reopened.list_board_cards(board).unwrap(), before);
        assert_eq!(reopened.list_board_cards(other_board).unwrap(), unrelated);
        drop(reopened);
        db.connection().execute_batch("DROP TRIGGER reject_move").unwrap();
    }
    db.move_board_cards_verified(space, board, &changes).unwrap();
    let mut expected = before;
    for (row, change) in expected.iter_mut().zip(changes) { (row.x, row.y) = change.proposed; }
    assert_eq!(db.list_board_cards(board).unwrap(), expected);
    assert_eq!(db.list_board_cards(other_board).unwrap(), unrelated);
    assert_eq!(db.list_board_connections(board).unwrap(), edges);
    drop(db);
    let reopened = ProjectDatabase::open(path).unwrap();
    assert_eq!(reopened.list_board_cards(board).unwrap(), expected);
    assert_eq!(reopened.list_board_cards(other_board).unwrap(), unrelated);
    assert_eq!(reopened.list_board_connections(board).unwrap(), edges);
}

#[test]
fn verified_board_drag_checks_external_position_card_id_board_and_space_binding() {
    let (_td, db) = setup();
    let space = db.create_space_file_verified(None).unwrap();
    let board = space_test_board(&db, space);
    let other = db.create_space_file_verified(None).unwrap();
    let another_board = space_test_board(&db, other);
    let a = db.create_board_card(board, "Глава", "scene", 10., 20.).unwrap();
    let b = db.create_board_card(board, "Сцена", "scene", 400., 20.).unwrap();
    let ext = ProjectDatabase::open(db.path()).unwrap();
    let changes = [
        BoardPositionChange { id: a, original: (10., 20.), proposed: (15., 30.) },
        BoardPositionChange { id: b, original: (400., 20.), proposed: (405., 30.) },
    ];
    ext.update_board_card(b, &BoardCardPatch { x: Some(422.), ..Default::default() }).unwrap();
    let current = ext.list_board_cards(board).unwrap();
    let count = db.connection().total_changes();
    assert!(db.move_board_cards_verified(space, board, &changes).is_err());
    assert_eq!(db.connection().total_changes(), count);
    assert_eq!(db.list_board_cards(board).unwrap(), current);
    assert_eq!(db.board_card_positions(board, [a,b]).unwrap(), vec![(a,10.,20.), (b,422.,20.)]);
    ext.update_board_card(b, &BoardCardPatch { x: Some(400.), title: Some("Внешнее имя".into()), ..Default::default() }).unwrap();
    ext.update_page(space, &PagePatch { content: Some(format!("ww:space:{another_board}")), ..Default::default() }).unwrap();
    assert!(db.move_board_cards_verified(space, board, &changes).is_err());
    ext.update_page(space, &PagePatch { content: Some(format!("ww:space:{board}")), ..Default::default() }).unwrap();
    ext.connection().execute("UPDATE board_cards SET board_id=?1 WHERE id=?2", [another_board,b]).unwrap();
    assert!(db.move_board_cards_verified(space, board, &changes).is_err());
    assert_eq!(db.board_card_positions(board, [a,b]).unwrap(), vec![(a,10.,20.)]);
    ext.connection().execute("UPDATE board_cards SET board_id=?1 WHERE id=?2", [board,b]).unwrap();
    assert_eq!(db.connection().total_changes(), count);
    db.move_board_cards_verified(space, board, &changes).unwrap();
    assert_eq!(db.list_board_cards(board).unwrap()[1].title, "Внешнее имя");
    assert_eq!(db.board_card_positions(board, [a,b]).unwrap(), vec![(a,15.,30.),(b,405.,30.)]);
    let reverse = changes.map(|change| BoardPositionChange { original: change.proposed, proposed: change.original, ..change });
    ext.delete_board_card(b).unwrap();
    assert!(db.move_board_cards_verified(space, board, &reverse).is_err());
    assert_eq!(db.board_card_positions(board, [a,b]).unwrap(), vec![(a,15.,30.)]);
    ext.delete_page(space).unwrap();
    assert!(db.move_board_cards_verified(space, board, &reverse[..1]).is_err());
    assert_eq!(db.board_card_positions(board, [a]).unwrap(), vec![(a,15.,30.)]);
}

#[test]
fn individual_page_formats_preserve_legacy_defaults_and_duplicate_and_delete() {
    let (dir, db) = setup();
    db.set_project_setting("page_format", &json!(3)).unwrap();
    let old = db.create_page("Старая", PageKind::Page, None).unwrap();
    let folder = db.create_page_with_format("Вложено", PageKind::Folder, None, None).unwrap();
    let new = db.create_page_with_format("Новая", PageKind::Page, Some(folder), Some(2)).unwrap();
    let duplicate = db.duplicate_page(new, "Копия").unwrap();
    assert_eq!(db.page_format_override(old).unwrap(), None);
    assert_eq!(db.get_project_setting("page_format").unwrap(), Some(json!(3)));
    assert_eq!(db.page_format_override(new).unwrap(), Some(2));
    assert_eq!(db.page_format_override(duplicate).unwrap(), Some(2));
    let path=dir.path().join("test.storyproj");
    db.close().unwrap();
    let db=ProjectDatabase::open(path).unwrap();
    assert_eq!(db.page_format_override(new).unwrap(), Some(2));
    assert_eq!(db.get_page(new).unwrap().unwrap().parent_id, Some(folder));
    db.delete_page_preserving_editor(folder, old).unwrap();
    assert_eq!(db.page_format_override(new).unwrap(), None);
    assert_eq!(db.page_format_override(duplicate).unwrap(), None);
    assert_eq!(db.list_pages().unwrap().len(), 1);
}

#[test]
fn invalid_or_rejected_paper_format_creates_no_partial_page() {
    let (_dir, db)=setup();
    let page=db.create_page("Исходная", PageKind::Page, None).unwrap();
    assert!(db.create_page_with_format("  ", PageKind::Page, None, Some(0)).is_err());
    assert!(db.create_page_with_format("Новая", PageKind::Page, None, Some(7)).is_err());
    assert!(db.create_page_with_format("Новая", PageKind::Page, Some(page), Some(0)).is_err());
    db.connection().execute_batch("CREATE TRIGGER reject_format BEFORE INSERT ON page_formats BEGIN SELECT RAISE(IGNORE); END;").unwrap();
    assert!(db.create_page_with_format("Новая", PageKind::Page, None, Some(0)).is_err());
    assert_eq!(db.list_pages().unwrap().len(), 1);
}


#[test]
fn recovery_delete_pages_with_ink_preserves_unrelated_layers_and_checks_failures() {
    for foreign_keys in [true,false] {
        let (_dir,db)=setup();
        let keep=db.create_page_with_format("Живая глава",PageKind::Page,None,Some(3)).unwrap();
        let folder=db.create_page("Папка",PageKind::Folder,None).unwrap();
        let inner=db.create_page("Вложено",PageKind::Folder,Some(folder)).unwrap();
        let gone=db.create_page_with_format("Рисунок",PageKind::Page,Some(inner),Some(2)).unwrap();
        let other=db.create_page("Без рисунка",PageKind::Page,Some(folder)).unwrap();
        db.save_page_ink_verified(keep,None,"{\"keep\":true}").unwrap();
        db.save_page_ink_verified(gone,None,"{\"gone\":true}").unwrap();
        db.connection().execute_batch(if foreign_keys {"PRAGMA foreign_keys=ON"}else{"PRAGMA foreign_keys=OFF"}).unwrap();
        let before=db.list_pages().unwrap();
        db.connection().execute_batch("CREATE TRIGGER reject_ink BEFORE DELETE ON manuscript_ink BEGIN SELECT RAISE(IGNORE); END;").unwrap();
        assert!(db.delete_page_preserving_editor(folder,gone).is_err());
        assert_eq!(db.list_pages().unwrap(),before);assert_eq!(db.page_format_override(gone).unwrap(),Some(2));
        db.connection().execute_batch("DROP TRIGGER reject_ink").unwrap();
        let replacement=db.delete_page_preserving_editor(folder,gone).unwrap().unwrap();assert_eq!(replacement.id,keep);
        for id in [folder,inner,gone,other] {assert!(!db.page_exists(id).unwrap());assert_eq!(db.get_page_ink_raw(id).unwrap(),None);assert_eq!(db.page_format_override(id).unwrap(),None);}
        assert_eq!(db.get_page_ink_raw(keep).unwrap().as_deref(),Some("{\"keep\":true}"));assert_eq!(db.page_format_override(keep).unwrap(),Some(3));
        assert!(db.delete_page_preserving_editor(keep,keep).is_err());assert!(db.get_page_ink_raw(keep).unwrap().is_some());
    }
}

#[test]
fn world_card_drop_atomic_exact_space_and_source_preserved(){
    let (_dir,db)=setup();
    let space=db.create_space_file_verified(None).unwrap();
    let board=db.get_page(space).unwrap().unwrap().content.strip_prefix("ww:space:").unwrap().parse::<i64>().unwrap();
    let other=db.create_space_file_verified(None).unwrap();
    let other_board=db.get_page(other).unwrap().unwrap().content.strip_prefix("ww:space:").unwrap().parse::<i64>().unwrap();
    let category=db.list_categories().unwrap()[0].clone();
    let id=db.create_world_object(category.id,"Original source").unwrap();
    let obj=db.get_world_object(id).unwrap().unwrap();
    let drop=|x,y|db.create_world_linked_card_verified(space,board,&obj,&category.name,"character",x,y,"A sample","{}");
    let card=drop(35.,80.).unwrap();
    let before=db.list_board_cards(board).unwrap();
    assert_eq!(before[0].id,card);
    assert_eq!(before[0].linked_object_id,Some(id));assert_eq!((before[0].width,before[0].height),(310.,164.));
    for trigger in [
        "CREATE TRIGGER reject_drop BEFORE INSERT ON board_cards BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER reject_drop AFTER INSERT ON board_cards BEGIN UPDATE board_cards SET x=999 WHERE id=NEW.id; END;",
        "CREATE TRIGGER reject_drop AFTER INSERT ON board_cards BEGIN UPDATE board_cards SET height=999 WHERE id=NEW.id; END;",
    ] {
        db.connection().execute_batch(trigger).unwrap();
        assert!(drop(400.,160.).is_err(),"{trigger}");
        assert_eq!(db.list_board_cards(board).unwrap(),before);
        db.connection().execute_batch("DROP TRIGGER reject_drop;").unwrap();
    }
    assert!(db.create_world_linked_card_verified(other,board,&obj,&category.name,"character",1.,2.,"A sample","{}").is_err());
    assert!(db.list_board_cards(other_board).unwrap().is_empty());
    assert_eq!(db.get_world_object(id).unwrap().unwrap(),obj);
    let next=drop(400.,160.).unwrap();
    assert_ne!(card,next);assert_eq!(db.list_board_cards(board).unwrap().len(),2);
    assert_eq!(db.list_world_objects(category.id).unwrap(),vec![obj]);
}

#[test]
fn confirmed_board_delete_deduplicates_and_rolls_back_whole_batch() {
    let (_dir, db) = setup();
    let board = db.get_default_board().unwrap().unwrap().id;
    let space = db.create_space_file_verified(None).unwrap();
    let a = db.create_board_card(board,"А","scene",0.,0.).unwrap();
    let b = db.create_board_card(board,"Б","scene",100.,0.).unwrap();
    let c = db.create_board_card(board,"В","ending",200.,0.).unwrap();
    let edge1 = db.create_board_connection(board,a,b,&ConnectionSpec::default()).unwrap();
    let edge2 = db.create_board_connection(board,b,c,&ConnectionSpec::default()).unwrap();
    let other_board = db.create_board("Другая").unwrap();
    let other = db.create_board_card(other_board,"Сохранить","scene",0.,0.).unwrap();
    let cards = db.list_board_cards(board).unwrap();
    let edges = db.list_board_connections(board).unwrap();
    let pages = db.list_pages().unwrap();
    let scope = db.board_delete_scope(space,board,&[b,a,b]).unwrap();
    assert_eq!(scope.cards.iter().map(|c|c.id).collect::<Vec<_>>(),[a,b]);
    assert_eq!(scope.connections.iter().map(|e|e.id).collect::<Vec<_>>(),[edge1,edge2]);
    assert!(db.board_delete_scope(space,board,&[other]).is_err());
    db.connection().execute_batch(&format!("CREATE TRIGGER reject_card BEFORE DELETE ON board_cards WHEN OLD.id={b} BEGIN SELECT RAISE(ABORT,'no'); END;")).unwrap();
    assert!(db.delete_board_confirmed(&scope).is_err());
    assert_eq!(db.list_board_cards(board).unwrap(),cards);
    assert_eq!(db.list_board_connections(board).unwrap(),edges);
    db.connection().execute_batch("DROP TRIGGER reject_card").unwrap();
    db.update_board_card(a,&BoardCardPatch{title:Some("Изменено".into()),..Default::default()}).unwrap();
    assert!(db.delete_board_confirmed(&scope).is_err());
    assert_eq!(db.list_board_cards(board).unwrap().len(),3);
    let scope = db.board_delete_scope(space,board,&[a,b]).unwrap();
    db.delete_board_confirmed(&scope).unwrap();
    assert_eq!(db.list_board_cards(board).unwrap(),vec![cards[2].clone()]);
    assert!(db.list_board_connections(board).unwrap().is_empty());
    assert_eq!(db.list_board_cards(other_board).unwrap()[0].id,other);
    assert_eq!(db.list_pages().unwrap(),pages);
    assert!(db.delete_board_confirmed(&scope).is_err());
}


// The existing-project API is deliberately distinct from permissive creation.
fn assert_open_unchanged(path: &std::path::Path, expected_error: &str) {
    let before=std::fs::read(path).unwrap();
    assert!(ProjectDatabase::open_existing_manuscript(path).unwrap_err().to_string().contains(expected_error));
    assert_eq!(std::fs::read(path).unwrap(), before);
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar=path.as_os_str().to_os_string(); sidecar.push(suffix);
        assert!(!std::path::PathBuf::from(sidecar).exists(), "unexpected {suffix}");
    }
}

#[test]
fn existing_manuscript_rejects_empty_foreign_future_and_no_page_without_writes() {
    let dir=tempfile::tempdir().unwrap();
    let empty=dir.path().join("empty.nw"); std::fs::write(&empty, []).unwrap();
    assert_open_unchanged(&empty, "проектом Craftistory");
    // Both rollback and closed WAL mode are important: ordinary read-only
    // SQLite can otherwise leave new WAL and SHM files behind on a closed WAL DB.
    for (name,mode) in [("foreign-delete.nw","DELETE"),("foreign-wal.nw","WAL")] {
        let foreign=dir.path().join(name);
        let raw=rusqlite::Connection::open(&foreign).unwrap();
        raw.execute_batch(&format!("PRAGMA journal_mode={mode}; CREATE TABLE diary(id INTEGER PRIMARY KEY, text TEXT); INSERT INTO diary(text) VALUES('keep');")).unwrap();
        raw.close().unwrap();
        assert_open_unchanged(&foreign, "проектом Craftistory");
    }
    let lookalike=dir.path().join("lookalike.nw");
    {
        let raw=rusqlite::Connection::open(&lookalike).unwrap();
        raw.execute_batch("CREATE TABLE project_meta(key TEXT PRIMARY KEY,value TEXT NOT NULL);
            INSERT INTO project_meta VALUES('schema_version','2');
            CREATE TABLE pages(id INTEGER PRIMARY KEY,parent_id INTEGER,node_type TEXT,title TEXT,content TEXT,
                sort_order INTEGER,created_at TEXT,updated_at TEXT);
            INSERT INTO pages VALUES(1,NULL,'page','foreign','text',0,'today','today');").unwrap();
        raw.close().unwrap();
    }
    assert_open_unchanged(&lookalike, "проектом Craftistory");
    let malformed=dir.path().join("malformed.nw");
    {
        let db=ProjectDatabase::open(&malformed).unwrap();
        let id=db.create_page("Malformed",PageKind::Page,None).unwrap();
        db.connection().execute("UPDATE pages SET content=x'FF' WHERE id=?1",[id]).unwrap();
        db.close().unwrap();
    }
    assert_open_unchanged(&malformed, "ошибка базы данных");
    let future=dir.path().join("future.nw");
    {
        let db=ProjectDatabase::open(&future).unwrap();
        db.create_page("Future",PageKind::Page,None).unwrap();
        db.connection().execute("UPDATE project_meta SET value='9' WHERE key='schema_version'",[]).unwrap();
        db.close().unwrap();
    }
    assert_open_unchanged(&future, "Версия схемы проекта «9»");
    let no_pages=dir.path().join("no-pages.nw");
    {
        let db=ProjectDatabase::open(&no_pages).unwrap();
        db.create_page("Only folder",PageKind::Folder,None).unwrap();
        db.close().unwrap();
    }
    assert_open_unchanged(&no_pages, "В проекте нет страниц");
    let missing=dir.path().join("missing.nw");
    assert!(ProjectDatabase::open_existing_manuscript(&missing).is_err());
    assert!(!missing.exists());
}

#[test]
fn existing_manuscript_gate_validates_before_flush_and_revalidates_before_migration() {
    let dir=tempfile::tempdir().unwrap();
    let path=dir.path().join("Gate # legacy.nw");
    let page={
        let db=ProjectDatabase::open(&path).unwrap();
        let id=db.create_page("Unchanged",PageKind::Page,None).unwrap();
        db.update_page(id,&PagePatch{content:Some("<p>Exact legacy</p>".into()),..Default::default()}).unwrap();
        db.connection().execute("UPDATE project_meta SET value='1' WHERE key='schema_version'",[]).unwrap();
        db.close().unwrap();id
    };
    let bytes=std::fs::read(&path).unwrap();
    let mut called=0;
    let cancelled=ProjectDatabase::open_existing_manuscript_if(&path,||{called+=1;false}).unwrap();
    assert!(cancelled.is_none());assert_eq!(called,1);assert_eq!(std::fs::read(&path).unwrap(),bytes);
    for suffix in ["-wal","-shm","-journal"] {
        let mut sidecar=path.as_os_str().to_os_string();sidecar.push(suffix);assert!(!std::path::PathBuf::from(sidecar).exists());
    }
    let corrupt=dir.path().join("foreign.nw");std::fs::write(&corrupt,b"not sqlite").unwrap();
    assert!(ProjectDatabase::open_existing_manuscript_if(&corrupt,||{called+=1;true}).is_err());
    assert_eq!(called,1);assert_eq!(std::fs::read(&corrupt).unwrap(),b"not sqlite");
    let raced=ProjectDatabase::open_existing_manuscript_if(&path,||{
        called+=1;
        let db=rusqlite::Connection::open(&path).unwrap();
        db.execute("UPDATE project_meta SET value='99' WHERE key='schema_version'",[]).unwrap();db.close().unwrap();
        true
    }).unwrap_err();
    assert!(raced.to_string().contains("99"));assert_eq!(called,2);
    let db=rusqlite::Connection::open(&path).unwrap();
    let ver:String=db.query_row("SELECT value FROM project_meta WHERE key='schema_version'",[],|row|row.get(0)).unwrap();
    assert_eq!(ver,"99");
    db.execute("UPDATE project_meta SET value='1' WHERE key='schema_version'",[]).unwrap();db.close().unwrap();
    let db=ProjectDatabase::open_existing_manuscript_if(&path,||{called+=1;true}).unwrap().unwrap();
    assert_eq!(called,3);assert_eq!(db.get_page(page).unwrap().unwrap().content,"<p>Exact legacy</p>");
    let ver:String=db.connection().query_row("SELECT value FROM project_meta WHERE key='schema_version'",[],|row|row.get(0)).unwrap();assert_eq!(ver,"2");
    db.close().unwrap();
}

#[test]
fn existing_manuscript_preserves_legacy_migration_and_reads_live_wal() {
    let dir=tempfile::tempdir().unwrap();
    // Hash and unicode in a path exercise URI escaping on every OS.
    let path=dir.path().join("Старая # книга.storyproj");
    let (page, edge)={
        let db=ProjectDatabase::open(&path).unwrap();
        let page=db.create_page("Legacy",PageKind::Page,None).unwrap();
        db.update_page(page,&PagePatch{content:Some("<p>Keep exact</p>".into()),..Default::default()}).unwrap();
        let board=db.get_default_board().unwrap().unwrap().id;
        let a=db.create_board_card(board,"A","scene",0.,0.).unwrap();
        let b=db.create_board_card(board,"B","ending",30.,0.).unwrap();
        let edge=db.create_board_connection(board,a,b,&ConnectionSpec::default()).unwrap();
        db.connection().execute_batch("ALTER TABLE board_connections DROP COLUMN source_anchor;
          ALTER TABLE board_connections DROP COLUMN target_anchor;
          UPDATE project_meta SET value='1' WHERE key='schema_version'").unwrap();
        db.close().unwrap(); (page,edge)
    };
    let migrated=ProjectDatabase::open_existing_manuscript(&path).unwrap();
    assert_eq!(migrated.get_page(page).unwrap().unwrap().content,"<p>Keep exact</p>");
    let actual:(String,String)=migrated.connection().query_row("SELECT source_anchor,target_anchor FROM board_connections WHERE id=?1",[edge],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(actual,("right".into(),"left".into()));
    let version:String=migrated.connection().query_row("SELECT value FROM project_meta WHERE key='schema_version'",[],|r|r.get(0)).unwrap();
    assert_eq!(version,"2");
    migrated.close().unwrap();
    // An unversioned early complete schema remains recognizable.
    let db=ProjectDatabase::open(&path).unwrap();
    db.connection().execute("DELETE FROM project_meta WHERE key='schema_version'",[]).unwrap();
    db.close().unwrap();
    ProjectDatabase::open_existing_manuscript(&path).unwrap().close().unwrap();
    // Visible committed data may exist only in WAL while another app is open.
    let live=dir.path().join("active.nw");
    let primary=ProjectDatabase::open(&live).unwrap();
    primary.connection().execute_batch("PRAGMA wal_autocheckpoint=0; PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    let active_page=primary.create_page("WAL chapter",PageKind::Page,None).unwrap();
    let peer=ProjectDatabase::open_existing_manuscript(&live).unwrap();
    assert_eq!(peer.get_page(active_page).unwrap().unwrap().title,"WAL chapter");
    peer.close().unwrap(); primary.close().unwrap();
}

#[test]
fn world_create_verified_normal_trim_fallback_duplicate_names_and_category_order() {
    let (_dir,db)=setup();
    let category=db.create_category("QA creation").unwrap();
    let other=db.create_category("Other QA creation").unwrap();
    let outside=db.create_world_object(other,"Контроль").unwrap();
    let outside_row=db.get_world_object(outside).unwrap().unwrap();
    let first=db.create_world_object(category,"  Имя 🌍  ").unwrap();
    db.update_world_object(first,&WorldObjectPatch{
        description:Some("Старое описание".into()),image_path:Some("assets/old.png".into()),
        extra_json:Some(r#"{"keep":true}"#.into()),..Default::default()
    }).unwrap();
    let first_row=db.get_world_object(first).unwrap().unwrap();
    assert_eq!(first_row.name,"Имя 🌍");
    let before=db.connection().total_changes();
    let second=db.create_world_object(category,"Имя 🌍").unwrap();
    let fallback=db.create_world_object(category," \t\n ").unwrap();
    assert_ne!(first,second);
    assert_ne!(second,fallback);
    assert_eq!(db.connection().total_changes()-before,2);
    let rows=db.list_world_objects(category).unwrap();
    assert_eq!(rows.len(),3);
    assert_eq!(rows[0],first_row);
    for (row,id,name,order) in [(&rows[1],second,"Имя 🌍",1),(&rows[2],fallback,"Без названия",2)] {
        assert_eq!((row.id,row.category_id,row.name.as_str(),row.sort_order),(id,category,name,order));
        assert!(row.short_description.is_empty()&&row.description.is_empty()&&row.image_path.is_empty());
        assert_eq!(row.extra_json,"{}");
        assert!(!row.created_at.is_empty());
        assert_eq!(row.created_at,row.updated_at);
    }
    assert_eq!(db.list_world_objects(other).unwrap(),vec![outside_row]);
    let reopened=ProjectDatabase::open(db.path()).unwrap();
    assert_eq!(reopened.list_world_objects(category).unwrap(),rows);
}

#[test]
fn world_create_verified_ignored_insert_does_not_return_last_existing_id() {
    let (_dir,db)=setup();
    let category=db.create_category("QA creation").unwrap();
    let old=db.create_world_object(category,"Старый объект").unwrap();
    let rows=db.list_world_objects(category).unwrap();
    assert_eq!(db.connection().last_insert_rowid(),old);
    db.connection().execute_batch("CREATE TRIGGER reject_create BEFORE INSERT ON world_objects BEGIN SELECT RAISE(IGNORE); END;").unwrap();
    let outcome=db.create_world_object(category,"Новый объект");
    assert_eq!(db.list_world_objects(category).unwrap(),rows);
    assert!(matches!(outcome,Err(Error::Validation(_))),"ignored INSERT must be an error, not stale identity: {outcome:?}, previous ID={old}");
    db.connection().execute_batch("DROP TRIGGER reject_create").unwrap();
    let new=db.create_world_object(category,"Новый объект").unwrap();
    assert_ne!(new,old);
    assert_eq!(db.get_world_object(new).unwrap().unwrap().sort_order,1);
    assert_eq!(db.get_world_object(old).unwrap().unwrap(),rows[0]);
}

#[test]
fn world_create_verified_abort_and_missing_category_preserve_old_rows() {
    let (_dir,db)=setup();
    let category=db.create_category("QA creation").unwrap();
    db.create_world_object(category,"Старый").unwrap();
    let rows=db.list_world_objects(category).unwrap();
    let categories=db.list_categories().unwrap();
    db.connection().execute_batch("CREATE TRIGGER reject_create BEFORE INSERT ON world_objects BEGIN SELECT RAISE(ABORT,'no'); END;").unwrap();
    assert!(db.create_world_object(category,"Отклонить").is_err());
    assert_eq!(db.list_world_objects(category).unwrap(),rows);
    db.connection().execute_batch("DROP TRIGGER reject_create").unwrap();
    assert!(db.create_world_object(i64::MAX,"Несуществующая категория").is_err());
    assert!(db.list_world_objects(i64::MAX).unwrap().is_empty());
    assert_eq!(db.list_categories().unwrap(),categories);
    assert_eq!(db.list_world_objects(category).unwrap(),rows);
}

#[test]
fn world_create_verified_rewrite_or_wrong_defaults_roll_back() {
    let (_dir,db)=setup();
    let category=db.create_category("QA creation").unwrap();
    db.create_world_object(category,"Старый").unwrap();
    let rows=db.list_world_objects(category).unwrap();
    for sql in [
        "CREATE TRIGGER rewrite_create AFTER INSERT ON world_objects BEGIN UPDATE world_objects SET name='Переписано',sort_order=999 WHERE id=NEW.id; END;",
        "CREATE TRIGGER rewrite_create AFTER INSERT ON world_objects BEGIN UPDATE world_objects SET short_description='Не пусто',extra_json='[]' WHERE id=NEW.id; END;",
        "CREATE TRIGGER rewrite_create AFTER INSERT ON world_objects BEGIN DELETE FROM world_objects WHERE id=NEW.id; END;",
    ] {
        db.connection().execute_batch(sql).unwrap();
        let outcome=db.create_world_object(category,"Новый");
        assert!(outcome.is_err(),"modified or missing inserted row accepted: {sql}: {outcome:?}");
        assert_eq!(db.list_world_objects(category).unwrap(),rows);
        db.connection().execute_batch("DROP TRIGGER rewrite_create").unwrap();
    }
    let id=db.create_world_object(category,"Новый").unwrap();
    assert_eq!(db.get_world_object(id).unwrap().unwrap().sort_order,1);
}

#[test]
fn world_create_verified_unintended_side_effects_roll_back_even_with_exact_new_row() {
    let (_dir,db)=setup();
    let category=db.create_category("QA creation").unwrap();
    let other=db.create_category("Other QA creation").unwrap();
    db.create_world_object(category,"Старый").unwrap();
    let outside=db.create_world_object(other,"Контроль").unwrap();
    let rows=db.list_world_objects(category).unwrap();
    let other_rows=db.list_world_objects(other).unwrap();
    for sql in [
        format!("CREATE TRIGGER side_create AFTER INSERT ON world_objects BEGIN UPDATE world_objects SET description='Переписано' WHERE id={outside}; END;"),
        "CREATE TRIGGER side_create AFTER INSERT ON world_objects BEGIN UPDATE world_objects SET name=name WHERE id=NEW.id; END;".to_string(),
        format!("CREATE TRIGGER side_create BEFORE INSERT ON world_objects BEGIN UPDATE world_objects SET description='Переписано' WHERE id={outside}; SELECT RAISE(IGNORE); END;"),
    ] {
        db.connection().execute_batch(&sql).unwrap();
        let outcome=db.create_world_object(category,"Новый");
        assert!(outcome.is_err(),"unexpected write accepted: {sql}: {outcome:?}");
        assert_eq!(db.list_world_objects(category).unwrap(),rows);
        assert_eq!(db.list_world_objects(other).unwrap(),other_rows);
        db.connection().execute_batch("DROP TRIGGER side_create").unwrap();
    }
    let id=db.create_world_object(category,"Новый").unwrap();
    assert_eq!(db.get_world_object(id).unwrap().unwrap().sort_order,1);
    assert_eq!(db.list_world_objects(other).unwrap(),other_rows);
}

#[test]
fn world_duplicate_verified_is_exact_atomic_and_rejects_stale_source() {
    let (dir, db) = setup();
    let category = db.list_categories().unwrap()[0].id;
    let a = db.create_world_object(category, "Исходник 🌍").unwrap();
    let other = db.create_world_object(category, "Другой").unwrap();
    db.update_world_object(a, &WorldObjectPatch{
        short_description:Some("краткое".into()),description:Some("длинное\nописание".into()),
        image_path:Some("assets/не трогать.png".into()),extra_json:Some(" [1,{\"legacy\":true}] ".into()),
        ..Default::default()
    }).unwrap();
    let source=db.get_world_object(a).unwrap().unwrap();
    let rows=db.list_world_objects(category).unwrap();
    for sql in [
        "CREATE TRIGGER reject_copy BEFORE INSERT ON world_objects BEGIN SELECT RAISE(ABORT,'no'); END;".to_string(),
        "CREATE TRIGGER reject_copy BEFORE INSERT ON world_objects BEGIN SELECT RAISE(IGNORE); END;".to_string(),
        "CREATE TRIGGER reject_copy AFTER INSERT ON world_objects BEGIN UPDATE world_objects SET extra_json='{}' WHERE id=NEW.id; END;".to_string(),
        format!("CREATE TRIGGER reject_copy AFTER INSERT ON world_objects BEGIN UPDATE world_objects SET description='повреждение' WHERE id={other}; END;"),
    ] {
        db.connection().execute_batch(&sql).unwrap();
        assert!(db.duplicate_world_object_verified(&source).is_err(),"{sql}");
        assert_eq!(db.list_world_objects(category).unwrap(),rows);
        db.connection().execute_batch("DROP TRIGGER reject_copy").unwrap();
    }
    let before=db.connection().total_changes();
    let copy=db.duplicate_world_object_verified(&source).unwrap();
    let mut exact=source.clone();
    exact.id=copy.id;exact.name=format!("{} — копия",source.name);
    exact.sort_order=rows.iter().map(|row|row.sort_order).max().unwrap()+1;
    exact.created_at=copy.created_at.clone();exact.updated_at=copy.updated_at.clone();
    assert_eq!(copy,exact);assert_eq!(db.connection().total_changes()-before,1);
    assert_eq!(db.get_world_object(a).unwrap().unwrap(),source);
    let ext=ProjectDatabase::open(db.path()).unwrap();
    ext.update_world_object(a,&WorldObjectPatch{description:Some("чужое".into()),..Default::default()}).unwrap();
    let saved=ext.list_world_objects(category).unwrap();
    assert!(db.duplicate_world_object_verified(&source).is_err());
    assert_eq!(ext.list_world_objects(category).unwrap(),saved);
    ext.delete_world_object(a).unwrap();
    assert!(db.duplicate_world_object_verified(&source).is_err());
    drop(db);drop(ext);
    let reopened=ProjectDatabase::open(dir.path().join("test.storyproj")).unwrap();
    assert_eq!(reopened.get_world_object(copy.id).unwrap().unwrap(),copy);
    assert!(reopened.get_world_object(a).unwrap().is_none());
}

#[test]
fn world_form_verified_update_preserves_unedited_fields_and_rolls_back() {
    let (_dir,db)=setup();
    let category=db.list_categories().unwrap()[0].id;
    let a=db.create_world_object(category,"Имя").unwrap();
    let b=db.create_world_object(category,"Другой").unwrap();
    db.update_world_object(a,&WorldObjectPatch{extra_json:Some(" [1,2] ".into()),image_path:Some("не трогать".into()),..Default::default()}).unwrap();
    let source=db.get_world_object(a).unwrap().unwrap();
    let rows=db.list_world_objects(category).unwrap();
    let patch=WorldObjectPatch{description:Some("сохранить".into()),..Default::default()};
    for sql in [
        format!("CREATE TRIGGER reject_form BEFORE UPDATE OF description ON world_objects WHEN OLD.id={a} BEGIN SELECT RAISE(ABORT,'no'); END;"),
        format!("CREATE TRIGGER reject_form BEFORE UPDATE OF description ON world_objects WHEN OLD.id={a} BEGIN SELECT RAISE(IGNORE); END;"),
        format!("CREATE TRIGGER reject_form AFTER UPDATE OF description ON world_objects WHEN OLD.id={a} BEGIN UPDATE world_objects SET extra_json='{{}}' WHERE id={a}; END;"),
        format!("CREATE TRIGGER reject_form AFTER UPDATE OF description ON world_objects WHEN OLD.id={a} BEGIN UPDATE world_objects SET name='перезаписано' WHERE id={b}; END;"),
    ]{
        db.connection().execute_batch(&sql).unwrap();
        assert!(db.update_world_object_verified(&source,&patch).is_err(),"{sql}");
        assert_eq!(db.list_world_objects(category).unwrap(),rows);
        db.connection().execute_batch("DROP TRIGGER reject_form").unwrap();
    }
    let before=db.connection().total_changes();
    let (saved,changed)=db.update_world_object_verified(&source,&patch).unwrap();
    let mut exact=source.clone();exact.description="сохранить".into();exact.updated_at=saved.updated_at.clone();
    assert_eq!(saved,exact);assert!(changed);assert_eq!(db.connection().total_changes()-before,1);
    let before=db.connection().total_changes();
    assert_eq!(db.update_world_object_verified(&saved,&patch).unwrap(),(saved.clone(),false));
    assert_eq!(db.connection().total_changes(),before);
    assert!(db.update_world_object_verified(&source,&patch).is_err());
    assert_eq!(db.get_world_object(a).unwrap().unwrap(),saved);
}

#[test]
fn world_context_card_atomic_first_space_and_exact_existing_target() {
    let (_dir,db)=setup();
    let category=db.list_categories().unwrap()[0].clone();
    let id=db.create_world_object(category.id,"Контекст").unwrap();
    let object=db.get_world_object(id).unwrap().unwrap();
    let board=db.get_default_board().unwrap().unwrap().id;
    let existing=db.create_board_card(board,"Не трогать","note",500.,100.).unwrap();
    let pages=db.list_pages().unwrap();let cards=db.list_board_cards(board).unwrap();
    let board_count=||db.connection().query_row("SELECT COUNT(*) FROM boards",[],|r|r.get::<_,i64>(0)).unwrap();
    let before_boards=board_count();
    let meta=||db.connection().query_row("SELECT COUNT(*) FROM project_meta WHERE key='ww_first_space' OR key LIKE 'ww_owned_space_board:%'",[],|r|r.get::<_,i64>(0)).unwrap();
    let before_meta=meta();
    for sql in [
        "CREATE TRIGGER reject_context_card BEFORE INSERT ON board_cards BEGIN SELECT RAISE(ABORT,'no'); END;".to_string(),
        "CREATE TRIGGER reject_context_card BEFORE INSERT ON board_cards BEGIN SELECT RAISE(IGNORE); END;".to_string(),
        "CREATE TRIGGER reject_context_card AFTER INSERT ON board_cards BEGIN UPDATE board_cards SET title='rewrite' WHERE id=NEW.id; END;".to_string(),
        format!("CREATE TRIGGER reject_context_card AFTER INSERT ON board_cards BEGIN UPDATE board_cards SET color='red' WHERE id={existing}; END;"),
    ] {
        db.connection().execute_batch(&sql).unwrap();
        assert!(db.create_world_linked_card_at_end_verified(None,&object,&category.name,"character","описание","{}").is_err());
        assert_eq!(db.list_pages().unwrap(),pages);assert_eq!(db.list_board_cards(board).unwrap(),cards);
        assert_eq!(board_count(),before_boards);assert_eq!(meta(),before_meta);
        assert_eq!(db.get_world_object(id).unwrap().unwrap(),object);
        db.connection().execute_batch("DROP TRIGGER reject_context_card").unwrap();
    }
    let (space,b,new)=db.create_world_linked_card_at_end_verified(None,&object,&category.name,"character","описание","{}").unwrap();
    assert_eq!(b,board);assert_eq!(db.get_page(space).unwrap().unwrap().content,format!("ww:space:{board}"));
    let row=db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==new).unwrap();
    assert_eq!((row.x,row.y),(970.,100.));assert_eq!(row.linked_object_id,Some(id));assert_eq!(row.card_type,"character");assert_eq!((row.width,row.height),(310.,164.));
    let space2=db.create_space_file_verified(None).unwrap();
    let board2=db.get_page(space2).unwrap().unwrap().content.strip_prefix("ww:space:").unwrap().parse::<i64>().unwrap();
    assert_ne!(board,board2);
    let first=db.list_board_cards(board).unwrap();let second=db.list_board_cards(board2).unwrap();
    assert!(db.create_world_linked_card_at_end_verified(None,&object,&category.name,"character","описание","{}").is_err());
    assert!(db.create_world_linked_card_at_end_verified(Some((space,board2)),&object,&category.name,"character","описание","{}").is_err());
    assert_eq!(db.list_board_cards(board).unwrap(),first);assert_eq!(db.list_board_cards(board2).unwrap(),second);
    let (s,b,new)=db.create_world_linked_card_at_end_verified(Some((space2,board2)),&object,&category.name,"character","описание","{}").unwrap();
    assert_eq!((s,b),(space2,board2));assert_eq!(db.list_board_cards(board).unwrap(),first);
    let row=db.list_board_cards(board2).unwrap().into_iter().find(|c|c.id==new).unwrap();
    assert_eq!((row.x,row.y),(80.,80.));assert_eq!(row.linked_object_type,"world");
    assert_eq!(db.get_world_object(id).unwrap().unwrap(),object);
}

#[test]
fn confirmed_world_delete_checks_all_live_reference_types_and_exact_category_membership() {
    let (_dir,db)=setup();
    let category=db.create_category("QA group").unwrap();
    let a=db.create_world_object(category,"A").unwrap();
    let b=db.create_world_object(category,"B").unwrap();
    let craft=db.list_categories().unwrap().into_iter().find(|c|c.name=="Крафты").unwrap().id;
    let recipe=db.create_world_object(craft,"External recipe").unwrap();
    let inside_recipe=db.create_category("Крафт QA").unwrap();
    let inside=db.create_world_object(inside_recipe,"Self-contained").unwrap();
    db.update_world_object(inside,&WorldObjectPatch{extra_json:Some(json!({"ingredients":[{"resource_id":inside,"quantity":1}]}).to_string()),..Default::default()}).unwrap();
    let scope=db.world_delete_scope(category,true).unwrap().unwrap();
    assert!(db.check_world_delete(&scope).is_ok());
    // Repeated style runs and duplicate recipe entries count once per source/target.
    let page=db.create_page("Manuscript",PageKind::Page,None).unwrap();
    db.update_page(page,&PagePatch{content:Some(format!("<p><a href='writerworld-world://{a}'>One</a> <a href='writerworld-object://{a}'>Two</a></p><table><tr><td><p><a href='writerworld-object://{b}'>Cell</a></p></td></tr></table>")),..Default::default()}).unwrap();
    db.update_world_object(recipe,&WorldObjectPatch{extra_json:Some(json!({"ingredients":[{"resource_id":a,"quantity":1},{"resource_id":a,"quantity":2}]}).to_string()),..Default::default()}).unwrap();
    let board=db.create_board("Board dependency").unwrap();
    let card=db.create_board_card(board,"Existing card","scene",0.,0.).unwrap();
    db.update_board_card(card,&BoardCardPatch{linked_object_id:Some(Some(a)),linked_object_type:Some("world".into()),..Default::default()}).unwrap();
    let map=json!({"markers":[{"id":"m1","x":0,"y":0,"world_object_id":a.to_string()},{"id":"m2","x":1,"y":1}],
        "connections":[{"id":"r1","source_id":"m1","target_id":"m2","world_object_id":b}]});
    let (map_page,suffix)=db.create_map_file_verified(None,Some(map.clone())).unwrap();
    let key=format!("map_workspace{suffix}");
    let original=db.list_world_objects(category).unwrap();let original_card=db.list_board_cards(board).unwrap();
    let changes=db.connection().total_changes();
    for err in [db.check_world_delete(&scope).unwrap_err(),db.delete_world_confirmed(&scope).unwrap_err()] {
        let reason=err.to_string();assert!(reason.contains("мест использования — 6"),"{reason}");
        for item in [format!("(#{card}) → объект #{a}"),format!("(#{map_page})"),"ID m1".into(),"ID r1".into(),format!("(#{page}) → объект #{a}"),format!("(#{page}) → объект #{b}"),format!("(объект #{recipe}) → ресурс #{a}")] {
            assert!(reason.contains(&item),"missing {item}: {reason}");
        }
    }
    assert_eq!(db.connection().total_changes(),changes);
    assert_eq!(db.list_world_objects(category).unwrap(),original);
    assert_eq!(db.list_board_cards(board).unwrap(),original_card);
    assert_eq!(db.get_project_setting(&key).unwrap(),Some(map));
    db.update_board_card(card,&BoardCardPatch{linked_object_id:Some(None),linked_object_type:Some(String::new()),..Default::default()}).unwrap();
    db.update_page(page,&PagePatch{content:Some("<p>Text only</p>".into()),..Default::default()}).unwrap();
    db.update_world_object(recipe,&WorldObjectPatch{extra_json:Some("{}".into()),..Default::default()}).unwrap();
    db.set_project_setting(&key,&json!({"markers":[],"connections":[]})).unwrap();
    db.delete_world_confirmed(&scope).unwrap();
    assert!(db.list_world_objects(category).unwrap().is_empty());
    assert!(db.list_board_cards(board).unwrap()[0].linked_object_id.is_none());
    assert!(db.get_world_object(recipe).unwrap().is_some());
    // A reference entirely inside the confirmed removal scope creates no orphan.
    let scope=db.world_delete_scope(inside_recipe,true).unwrap().unwrap();
    db.delete_world_confirmed(&scope).unwrap();
    assert!(db.get_world_object(inside).unwrap().is_none());
}

#[test]
fn confirmed_world_delete_handles_external_map_links_retired_and_malformed_records_without_writes() {
    let (_dir,db)=setup();let other=ProjectDatabase::open(db.path()).unwrap();
    let category=db.create_category("QA group").unwrap();let id=db.create_world_object(category,"A").unwrap();
    let scope=db.world_delete_scope(id,false).unwrap().unwrap();
    assert!(db.check_world_delete(&scope).is_ok());
    let legacy=json!({"markers":[{"id":"legacy","x":5,"y":2,"world_object_id":id}]});
    other.set_project_setting("map_workspace",&legacy).unwrap();
    let changes=db.connection().total_changes();
    assert!(db.delete_world_confirmed(&scope).unwrap_err().to_string().contains("ID legacy"));
    assert_eq!(db.connection().total_changes(),changes);assert_eq!(db.get_project_setting("map_workspace").unwrap(),Some(legacy.clone()));
    // Retired fallback must not become an active dependency.
    other.set_project_setting("ww_first_map",&json!(true)).unwrap();
    assert!(db.check_world_delete(&scope).is_ok());
    let (page,suffix)=other.create_map_file_verified(None,None).unwrap();
    let key=format!("map_workspace{suffix}");
    let raw=format!(" \\n{{\"markers\":[],\"connections\":[{{\"id\":\"uncertain\",\"world_object_id\":\"no-id\"}}]}} \\n");
    // Invalid route references must be reported, not silently discarded.
    let raw=raw.replace("\\n","\n");
    other.connection().execute("INSERT INTO project_meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[&key,&raw]).unwrap();
    let err=db.delete_world_confirmed(&scope).unwrap_err().to_string();assert!(err.contains(&format!("(#{page})")),"{err}");
    assert_eq!(db.connection().total_changes(),changes);assert_eq!(db.get_project_setting_raw(&key).unwrap(),Some(raw));
    other.set_project_setting(&key,&json!({"markers":[]})).unwrap();
    db.delete_world_confirmed(&scope).unwrap();assert!(db.get_world_object(id).unwrap().is_none());
    assert_eq!(db.get_project_setting("map_workspace").unwrap(),Some(legacy));
}

#[test]
fn standalone_board_card_create_verified_is_atomic_and_scope_bound() {
    let (_d,db)=setup();
    let space=db.create_space_file_verified(None).unwrap();
    let board=db.get_default_board().unwrap().unwrap().id;
    let a=db.create_board_card(board,"Сцена QA","scene",0.,0.).unwrap();
    let b=db.create_board_card(board,"Финал QA","ending",460.,0.).unwrap();
    db.create_board_connection(board,a,b,&ConnectionSpec::default()).unwrap();
    let other_space=db.create_space_file_verified(None).unwrap();
    let other_board=db.get_page(other_space).unwrap().unwrap().content.strip_prefix("ww:space:").unwrap().parse::<i64>().unwrap();
    db.create_board_card(other_board,"Сохранить","note",0.,0.).unwrap();
    let original=db.list_board_cards(board).unwrap();
    let edges=db.list_board_connections(board).unwrap();
    let others=db.list_board_cards(other_board).unwrap();
    let create=|| db.create_board_card_verified(space,board,"Проверка","condition",(14.,32.),(256.,210.),"#C4D2B8");
    for trigger in [
        "CREATE TRIGGER reject_create BEFORE INSERT ON board_cards BEGIN SELECT RAISE(ABORT,'no'); END;".to_owned(),
        "CREATE TRIGGER reject_create BEFORE INSERT ON board_cards BEGIN SELECT RAISE(IGNORE); END;".to_owned(),
        "CREATE TRIGGER reject_create AFTER INSERT ON board_cards BEGIN UPDATE board_cards SET title='rewrite' WHERE id=NEW.id; END;".to_owned(),
        format!("CREATE TRIGGER reject_create AFTER INSERT ON board_cards BEGIN UPDATE board_cards SET color='red' WHERE id={a}; END;"),
        "CREATE TRIGGER reject_create AFTER INSERT ON board_cards BEGIN DELETE FROM board_cards WHERE id=NEW.id; END;".to_owned(),
    ] {
        db.connection().execute_batch(&trigger).unwrap();
        assert!(create().is_err(),"{trigger}");
        assert_eq!(db.list_board_cards(board).unwrap(),original);
        assert_eq!(db.list_board_connections(board).unwrap(),edges);
        assert_eq!(db.list_board_cards(other_board).unwrap(),others);
        db.connection().execute_batch("DROP TRIGGER reject_create;").unwrap();
    }
    assert!(db.create_board_card_verified(other_space,board,"Не туда","note",(0.,0.),(360.,230.),"#E8EDF3").is_err());
    assert!(db.create_board_card_verified(space,other_board,"Не туда","note",(0.,0.),(360.,230.),"#E8EDF3").is_err());
    assert!(db.create_board_card_verified(space,board,"Плохая геометрия","note",(f64::NAN,0.),(360.,230.),"#E8EDF3").is_err());
    assert_eq!(db.list_board_cards(board).unwrap(),original);
    assert_eq!(db.list_board_cards(other_board).unwrap(),others);
    let id=create().unwrap();
    let rows=db.list_board_cards(board).unwrap();
    assert_eq!(&rows[..original.len()],&original);
    assert_eq!(rows.len(),original.len()+1);
    assert_eq!(rows.last().unwrap(),&BoardCard{id,board_id:board,card_type:"condition".into(),title:"Проверка".into(),content:"".into(),
        x:14.,y:32.,width:256.,height:210.,color:"#C4D2B8".into(),linked_object_type:"".into(),linked_object_id:None,extra_json:"{}".into()});
    assert_eq!(db.list_board_connections(board).unwrap(),edges);
    assert_eq!(db.list_board_cards(other_board).unwrap(),others);
}

#[test]
fn legacy_board_card_create_rejects_ignored_insert_without_reusing_previous_id(){
    let (_d,db)=setup();
    let board=db.get_default_board().unwrap().unwrap().id;
    let prior=db.create_board_card(board,"До","scene",0.,0.).unwrap();
    let original=db.list_board_cards(board).unwrap();
    db.connection().execute_batch("CREATE TRIGGER ignore_board_insert BEFORE INSERT ON board_cards BEGIN SELECT RAISE(IGNORE); END;").unwrap();
    assert!(db.create_board_card(board,"После","ending",0.,0.).is_err());
    assert_eq!(db.list_board_cards(board).unwrap(),original);
    db.connection().execute_batch("DROP TRIGGER ignore_board_insert;").unwrap();
    let next=db.create_board_card(board,"После","ending",0.,0.).unwrap();
    assert_ne!(prior,next);
    assert_eq!(db.list_board_cards(board).unwrap().len(),2);
}

#[test]
fn confirmed_world_delete_rejects_same_name_external_payload_and_category_member_edits(){
    let (_dir,db)=setup();let other=ProjectDatabase::open(db.path()).unwrap();
    let category=db.create_category("QA content").unwrap();let a=db.create_world_object(category,"Same name").unwrap();
    let b=db.create_world_object(category,"Sibling").unwrap();let sibling=db.get_world_object(b).unwrap().unwrap();
    let item_scope=db.world_delete_scope(a,false).unwrap().unwrap();let category_scope=db.world_delete_scope(category,true).unwrap().unwrap();
    other.update_world_object(a,&WorldObjectPatch{description:Some("External raw description".into()),extra_json:Some(r#"{ "opaque": [7,true] }"#.into()),..Default::default()}).unwrap();
    let rows=db.list_world_objects(category).unwrap();let changes=db.connection().total_changes();
    for scope in [&item_scope,&category_scope]{
        assert!(db.check_world_delete(scope).is_err());
        assert!(db.delete_world_confirmed(scope).is_err());
        assert_eq!(db.list_world_objects(category).unwrap(),rows);
        assert_eq!(db.connection().total_changes(),changes);
    }
    let fresh=db.world_delete_scope(a,false).unwrap().unwrap();db.delete_world_confirmed(&fresh).unwrap();
    assert!(db.get_world_object(a).unwrap().is_none());assert_eq!(db.get_world_object(b).unwrap().unwrap(),sibling);
}

#[test]
fn confirmed_page_delete_rejects_exact_body_ink_format_and_map_payload_changes(){
    let (_td,db)=setup();let other=ProjectDatabase::open(db.path()).unwrap();
    let survivor=db.create_page("Survivor",PageKind::Page,None).unwrap();
    let folder=db.create_page("Folder",PageKind::Folder,None).unwrap();
    let page=db.create_page("Chapter",PageKind::Page,Some(folder)).unwrap();
    db.update_page(page,&PagePatch{content:Some("<p>Old</p>".into()),..Default::default()}).unwrap();
    let scope=db.page_delete_scope(folder).unwrap();
    // Raw direct edits need not update a second-resolution timestamp.
    other.connection().execute("UPDATE pages SET content=?2 WHERE id=?1",rusqlite::params![page,"<p>New</p>"]).unwrap();
    let rows=db.list_pages().unwrap();let writes=db.connection().total_changes();
    assert!(db.delete_page_confirmed(folder,survivor,&scope).is_err());
    assert_eq!(db.list_pages().unwrap(),rows);assert_eq!(db.connection().total_changes(),writes);
    let scope=db.page_delete_scope(folder).unwrap();
    let ink=r#"{"strokes":[{"points":[[12.25,15.5],[20.75,50.25]],"opaque":{"keep":true}}]}"#;
    other.save_page_ink_verified(page,None,ink).unwrap();
    let writes=db.connection().total_changes();
    assert!(db.delete_page_confirmed(folder,survivor,&scope).is_err());
    assert_eq!(db.get_page_ink_raw(page).unwrap().as_deref(),Some(ink));assert_eq!(db.connection().total_changes(),writes);
    let scope=db.page_delete_scope(folder).unwrap();
    other.connection().execute("INSERT INTO page_formats(page_id,format_index) VALUES(?1,4)",[page]).unwrap();
    let writes=db.connection().total_changes();
    assert!(db.delete_page_confirmed(folder,survivor,&scope).is_err());
    assert_eq!(db.page_format_override(page).unwrap(),Some(4));assert_eq!(db.list_pages().unwrap(),rows);assert_eq!(db.connection().total_changes(),writes);
    let fresh=db.page_delete_scope(folder).unwrap();db.delete_page_confirmed(folder,survivor,&fresh).unwrap();
    assert!(!db.page_exists(page).unwrap()&&!db.page_exists(folder).unwrap());
    assert!(db.get_page_ink_raw(page).unwrap().is_none()&&db.page_format_override(page).unwrap().is_none());assert!(db.page_exists(survivor).unwrap());
    // Map pointer cannot be removed after unseen external raw atlas edits.
    let map=db.create_map_file_verified(None,Some(json!({"markers":[],"opaque":{"keep":true}}))).unwrap();
    let key=format!("map_workspace{}",map.1);
    let second=db.create_map_file_verified(None,None).unwrap();let key2=format!("map_workspace{}",second.1);
    db.set_project_setting(&key2,&json!({"markers":[],"opaque":17})).unwrap();
    let scope=db.page_delete_scope(map.0).unwrap();
    let raw=r#"{ "markers":[], "opaque":{"keep":["new",true]} }"#;
    other.connection().execute("UPDATE project_meta SET value=?2 WHERE key=?1",rusqlite::params![key,raw]).unwrap();
    let saved=db.list_pages().unwrap();let writes=db.connection().total_changes();
    assert!(db.delete_page_confirmed(map.0,survivor,&scope).is_err());
    assert_eq!(db.list_pages().unwrap(),saved);assert_eq!(db.get_project_setting_raw(&key).unwrap().as_deref(),Some(raw));assert_eq!(db.connection().total_changes(),writes);
    let fresh=db.page_delete_scope(map.0).unwrap();db.delete_page_confirmed(map.0,survivor,&fresh).unwrap();
    assert!(!db.page_exists(map.0).unwrap());assert_eq!(db.get_project_setting_raw(&key).unwrap().as_deref(),Some(raw));
    assert!(db.page_exists(second.0).unwrap());assert_eq!(db.get_project_setting(&key2).unwrap(),Some(json!({"markers":[],"opaque":17})));
}

#[test]
fn confirmed_space_delete_never_widens_to_newly_owned_graph_or_changed_variables(){
    let (_td,db)=setup();let other=ProjectDatabase::open(db.path()).unwrap();
    let survivor=db.create_page("Survivor",PageKind::Page,None).unwrap();
    let first=db.create_space_file_verified(None).unwrap();let default=space_test_board(&db,first);
    let control=db.create_board_card(default,"Keep","note",5.,6.).unwrap();let default_cards=db.list_board_cards(default).unwrap();
    let space=db.create_space_file_verified(None).unwrap();let board=space_test_board(&db,space);
    let card=db.create_board_card(board,"Chapter","scene",0.,0.).unwrap();let end=db.create_board_card(board,"End","ending",100.,0.).unwrap();
    db.create_board_connection(board,card,end,&ConnectionSpec::default()).unwrap();
    let variable=db.create_story_variable(board,"flag","boolean","false","old").unwrap();
    let alias=db.duplicate_page(space,"External alias").unwrap();
    let old=db.page_delete_scope(space).unwrap();assert!(old[0].owned_board.is_none());
    // Removing a surviving alias would widen the old deletion into a graph cascade.
    other.delete_page(alias).unwrap();let rows=space_test_snapshot(&db);let writes=db.connection().total_changes();
    assert!(db.delete_page_confirmed(space,survivor,&old).is_err());
    assert_eq!(space_test_snapshot(&db),rows);assert_eq!(db.connection().total_changes(),writes);
    let scope=db.page_delete_scope(space).unwrap();assert!(scope[0].owned_board.is_some());
    other.update_story_variable(variable,&StoryVariablePatch{description:Some("externally changed".into()),..Default::default()}).unwrap();
    let rows=space_test_snapshot(&db);let writes=db.connection().total_changes();
    assert!(db.delete_page_confirmed(space,survivor,&scope).is_err());
    assert_eq!(space_test_snapshot(&db),rows);assert_eq!(db.connection().total_changes(),writes);
    let fresh=db.page_delete_scope(space).unwrap();db.delete_page_confirmed(space,survivor,&fresh).unwrap();
    assert!(!db.page_exists(space).unwrap());
    assert!(db.list_board_cards(board).unwrap().is_empty()&&db.list_board_connections(board).unwrap().is_empty()&&db.list_story_variables(board).unwrap().is_empty());
    assert_eq!(db.list_board_cards(default).unwrap(),default_cards);assert_eq!(default_cards[0].id,control);assert!(db.page_exists(first).unwrap()&&db.page_exists(survivor).unwrap());
}

#[test]
fn confirmed_folder_cascade_includes_later_owned_board_unblocked_by_earlier_legacy_link(){
    // The historical cleanup is deterministic by board id. A non-World
    // link on the earlier doomed board can be the sole blocker for a later
    // owned board; deleting A first makes B collectable in the same cascade.
    for target_board_id in [true,false]{
        let (_td,db)=setup();let other=ProjectDatabase::open(db.path()).unwrap();
        let survivor=db.create_page("Survivor",PageKind::Page,None).unwrap();
        let first=db.create_space_file_verified(None).unwrap();let default=space_test_board(&db,first);
        let control=db.create_board_card(default,"Keep","note",5.,6.).unwrap();
        db.create_board_card(default,"Different card and board ids","note",8.,9.).unwrap();
        let default_cards=db.list_board_cards(default).unwrap();
        let folder=db.create_page("Folder",PageKind::Folder,None).unwrap();
        let a=db.create_space_file_verified(Some(folder)).unwrap();let board_a=space_test_board(&db,a);
        let b=db.create_space_file_verified(Some(folder)).unwrap();let board_b=space_test_board(&db,b);
        assert!(board_a<board_b);
        let source=db.create_board_card(board_a,"Legacy link","note",0.,0.).unwrap();
        let target=db.create_board_card(board_b,"External target","note",30.,40.).unwrap();
        assert_ne!(board_b,target,"exercise distinct legacy board-id and card-id links");
        let end=db.create_board_card(board_b,"End","ending",400.,0.).unwrap();
        let edge=db.create_board_connection(board_b,target,end,&ConnectionSpec::default()).unwrap();
        let variable=db.create_story_variable(board_b,"flag","boolean","false","old").unwrap();
        let link=if target_board_id{board_b}else{target};
        db.update_board_card(source,&BoardCardPatch{linked_object_id:Some(Some(link)),linked_object_type:Some("legacy-space".into()),..Default::default()}).unwrap();
        let scope=db.page_delete_scope(folder).unwrap();
        let captured=scope.iter().filter_map(|r|r.owned_board.as_ref().map(|s|s.board.id)).collect::<Vec<_>>();
        other.update_board_card(target,&BoardCardPatch{content:Some("externally changed payload".into()),extra_json:Some(r#"{ "opaque": [99,true] }"#.into()),..Default::default()}).unwrap();
        other.update_story_variable(variable,&StoryVariablePatch{description:Some("external variable".into()),..Default::default()}).unwrap();
        let rows=space_test_snapshot(&db);let writes=db.connection().total_changes();
        let result=db.delete_page_confirmed(folder,survivor,&scope);
        eprintln!("legacy link target board id={target_board_id}; confirmed boards={captured:?}; result={result:?}; A present={}, B cards={:?}",db.page_exists(a).unwrap(),db.list_board_cards(board_b).unwrap().iter().map(|c|c.id).collect::<Vec<_>>());
        assert!(result.is_err(),"externally changed later board must prevent the whole cascade");
        assert_eq!(space_test_snapshot(&db),rows);assert_eq!(db.connection().total_changes(),writes);
        assert_eq!(captured,vec![board_a,board_b]);
        let fresh=db.page_delete_scope(folder).unwrap();db.delete_page_confirmed(folder,survivor,&fresh).unwrap();
        assert!(!db.page_exists(folder).unwrap()&&!db.page_exists(a).unwrap()&&!db.page_exists(b).unwrap());
        for board in [board_a,board_b]{assert!(db.list_board_cards(board).unwrap().is_empty()&&db.list_board_connections(board).unwrap().is_empty()&&db.list_story_variables(board).unwrap().is_empty());}
        assert_eq!(db.list_board_cards(default).unwrap(),default_cards);assert_eq!(default_cards[0].id,control);assert!(db.page_exists(first).unwrap()&&db.page_exists(survivor).unwrap());
        assert!(db.list_board_connections(board_b).unwrap().iter().all(|e|e.id!=edge));
    }
}

#[test]
fn verified_tree_drop_rejects_stale_version_and_rolls_back_trigger_and_keeps_exact_subtree(){
    let (_td,db)=setup();let other=ProjectDatabase::open(db.path()).unwrap();
    let control=db.create_page("Unrelated manuscript",PageKind::Page,None).unwrap();
    db.update_page(control,&PagePatch{content:Some("<p>Keep exact</p>".into()),..Default::default()}).unwrap();
    let old=db.create_page("Old folder",PageKind::Folder,None).unwrap();
    let first=db.create_page("First",PageKind::Page,Some(old)).unwrap();
    let source=db.create_page("Folder to move",PageKind::Folder,Some(old)).unwrap();
    let last=db.create_page("Last",PageKind::Page,Some(old)).unwrap();
    let child=db.create_page("Nested",PageKind::Page,Some(source)).unwrap();
    db.update_page(child,&PagePatch{content:Some("<p>Exact opaque text</p>".into()),..Default::default()}).unwrap();
    let ink=r#"{"version":1,"pages":[{"index":0,"strokes":[{"rgb":16711680,"width":8.0,"opacity":1.0,"points":[[0.2,0.2],[0.8,0.3]]}]}]}"#;
    db.save_page_ink_verified(child,None,ink).unwrap();
    db.connection().execute("INSERT INTO page_formats(page_id,format_index) VALUES(?1,4)",[child]).unwrap();
    let dest=db.create_page("Destination",PageKind::Folder,None).unwrap();
    let existing=db.create_page("Existing",PageKind::Page,Some(dest)).unwrap();
    let version=|db:&ProjectDatabase|->(i64,u64){(db.connection().query_row("PRAGMA data_version",[],|r|r.get(0)).unwrap(),db.connection().total_changes())};
    let (v,c)=version(&db);
    other.update_page(dest,&PagePatch{node_type:Some(PageKind::Page),..Default::default()}).unwrap();
    let rows=db.list_pages().unwrap();let writes=db.connection().total_changes();
    assert!(db.move_page_drop_verified(source,Some(dest),v,c).is_err());
    assert_eq!(db.list_pages().unwrap(),rows);assert_eq!(db.connection().total_changes(),writes);
    other.update_page(dest,&PagePatch{node_type:Some(PageKind::Folder),..Default::default()}).unwrap();
    let before=db.list_pages().unwrap();
    for body in [
        format!("CREATE TRIGGER reject_move BEFORE UPDATE OF parent_id ON pages WHEN OLD.id={source} BEGIN SELECT RAISE(IGNORE); END;"),
        format!("CREATE TRIGGER reject_move AFTER UPDATE OF parent_id ON pages WHEN OLD.id={source} BEGIN UPDATE pages SET content='<p>WRONG</p>' WHERE id={control}; END;"),
        format!("CREATE TRIGGER reject_move AFTER UPDATE OF parent_id ON pages WHEN OLD.id={source} BEGIN UPDATE pages SET parent_id=NULL WHERE id={source}; END;"),
    ]{
        db.connection().execute_batch(&body).unwrap();let (v,c)=version(&db);
        assert!(db.move_page_drop_verified(source,Some(dest),v,c).is_err());assert_eq!(db.list_pages().unwrap(),before);
        db.connection().execute_batch("DROP TRIGGER reject_move").unwrap();
    }
    let child_before=db.get_page(child).unwrap().unwrap();let control_before=db.get_page(control).unwrap().unwrap();
    let (v,c)=version(&db);assert!(db.move_page_drop_verified(source,Some(dest),v,c).unwrap());
    assert_eq!(db.get_page(source).unwrap().unwrap().parent_id,Some(dest));
    assert_eq!(db.get_page(first).unwrap().unwrap().sort_order,0);assert_eq!(db.get_page(last).unwrap().unwrap().sort_order,1);
    assert_eq!(db.get_page(existing).unwrap().unwrap().sort_order,0);assert_eq!(db.get_page(source).unwrap().unwrap().sort_order,1);
    assert_eq!(db.get_page(child).unwrap().unwrap(),child_before);assert_eq!(db.get_page(control).unwrap().unwrap(),control_before);
    assert_eq!(db.get_page_ink_raw(child).unwrap().as_deref(),Some(ink));assert_eq!(db.page_format_override(child).unwrap(),Some(4));
    let before=db.list_pages().unwrap();let (v,c)=version(&db);assert!(!db.move_page_drop_verified(source,Some(dest),v,c).unwrap());
    assert_eq!(db.list_pages().unwrap(),before);assert_eq!(db.connection().total_changes(),c);
}

#[test]
fn verified_page_rename_rejects_moved_identity_and_trigger_side_effects_preserves_raw_body(){
    let (_td,db)=setup();let other=ProjectDatabase::open(db.path()).unwrap();
    let a=db.create_page("Old name",PageKind::Page,None).unwrap();let b=db.create_page("Keep",PageKind::Page,None).unwrap();
    let folder=db.create_page("Folder",PageKind::Folder,None).unwrap();
    let identity=db.page_name_identity(a).unwrap().unwrap();
    other.move_page(a,Some(folder),None).unwrap();
    let rows=db.list_pages().unwrap();let writes=db.connection().total_changes();
    assert!(db.rename_page_verified(&identity,"Local name").is_err());assert_eq!(db.list_pages().unwrap(),rows);assert_eq!(db.connection().total_changes(),writes);
    let identity=db.page_name_identity(a).unwrap().unwrap();
    other.update_page(a,&PagePatch{content:Some("<p>Remote raw body</p>".into()),..Default::default()}).unwrap();
    let expected=db.get_page(a).unwrap().unwrap();let other_row=db.get_page(b).unwrap().unwrap();
    for body in [
        format!("CREATE TRIGGER reject_page_name BEFORE UPDATE OF title ON pages WHEN OLD.id={a} BEGIN SELECT RAISE(IGNORE); END;"),
        format!("CREATE TRIGGER reject_page_name AFTER UPDATE OF title ON pages WHEN OLD.id={a} BEGIN UPDATE pages SET content='WRONG' WHERE id={b}; END;"),
        format!("CREATE TRIGGER reject_page_name AFTER UPDATE OF title ON pages WHEN OLD.id={a} BEGIN UPDATE pages SET content='WRONG' WHERE id={a}; END;"),
    ]{
        db.connection().execute_batch(&body).unwrap();assert!(db.rename_page_verified(&identity,"Local name").is_err());
        assert_eq!(db.get_page(a).unwrap().unwrap(),expected);assert_eq!(db.get_page(b).unwrap().unwrap(),other_row);
        db.connection().execute_batch("DROP TRIGGER reject_page_name").unwrap();
    }
    let (mut saved,changed)=db.rename_page_verified(&identity,"  Local name ").unwrap();assert!(changed);assert_eq!(saved.title,"Local name");
    saved.title=expected.title.clone();saved.updated_at=expected.updated_at.clone();assert_eq!(saved,expected);assert_eq!(db.get_page(b).unwrap().unwrap(),other_row);
    let identity=db.page_name_identity(a).unwrap().unwrap();let writes=db.connection().total_changes();
    assert!(!db.rename_page_verified(&identity,"Local name").unwrap().1);assert_eq!(db.connection().total_changes(),writes);
}

#[test]
fn verified_world_category_rename_checks_exact_identity_noops_and_rolls_back_mirrors() {
    let(_dir,db)=setup();
    let cat=db.create_category("Категория QA").unwrap();
    let other=db.create_category("Другой QA").unwrap();
    let a=db.create_world_object(cat,"Объект QA").unwrap();
    let b=db.create_world_object(other,"Контроль QA").unwrap();
    let board=db.get_default_board().unwrap().unwrap().id;
    let card=db.create_board_card(board,"Карточка QA","note",12.,14.).unwrap();
    db.update_board_card(card,&BoardCardPatch{linked_object_id:Some(Some(a)),linked_object_type:Some("world".into()),extra_json:Some(r#" { "opaque": [1,true] } "#.into()),..Default::default()}).unwrap();
    let objects=(db.get_world_object(a).unwrap().unwrap(),db.get_world_object(b).unwrap().unwrap());
    let saved=db.list_categories().unwrap();let expected=saved.iter().find(|c|c.id==cat).unwrap().clone();
    let before_cards=db.list_board_cards(board).unwrap();
    let writes=db.connection().total_changes();
    for same in ["Категория QA","  Категория QA  "] {
        let (row,changed,())=db.rename_category_verified_with(&expected,same,|_,changed|{assert!(!changed);Ok(())}).unwrap();
        assert_eq!(row,expected);assert!(!changed);
    }
    assert_eq!(db.connection().total_changes(),writes);
    assert!(db.rename_category_verified_with(&expected,"Другой QA",|_,_|Ok(())).is_err());
    let other_db=ProjectDatabase::open(db.path()).unwrap();
    other_db.connection().execute("UPDATE world_categories SET sort_order=sort_order+10 WHERE id=?1",[cat]).unwrap();
    let changed=other_db.list_categories().unwrap();
    let writes=db.connection().total_changes();
    assert!(db.rename_category_verified_with(&expected,"Новое QA",|_,_|Ok(())).is_err());
    assert_eq!(db.connection().total_changes(),writes);assert_eq!(db.list_categories().unwrap(),changed);
    other_db.connection().execute("UPDATE world_categories SET sort_order=?1 WHERE id=?2",[expected.sort_order,cat]).unwrap();
    for sql in [
        format!("CREATE TRIGGER reject_cat BEFORE UPDATE OF name ON world_categories WHEN OLD.id={cat} BEGIN SELECT RAISE(IGNORE); END;"),
        format!("CREATE TRIGGER reject_cat AFTER UPDATE OF name ON world_categories WHEN OLD.id={cat} BEGIN UPDATE world_objects SET description='TRIGGER' WHERE id={b}; END;"),
    ]{
        db.connection().execute_batch(&sql).unwrap();
        assert!(db.rename_category_verified_with(&expected,"Новое QA",|_,_|Ok(())).is_err());
        assert_eq!(db.list_categories().unwrap(),saved);
        assert_eq!(db.get_world_object(a).unwrap().unwrap(),objects.0);
        assert_eq!(db.get_world_object(b).unwrap().unwrap(),objects.1);
        db.connection().execute_batch("DROP TRIGGER reject_cat").unwrap();
    }
    let failure=db.rename_category_verified_with(&expected,"Новое QA",|_,changed|->craftistory_core::Result<()>{
        assert!(changed);
        db.update_board_card(card,&BoardCardPatch{title:Some("Пробная запись".into()),..Default::default()})?;
        Err(Error::Validation("Проверка зеркала отклонена".into()))
    });
    assert!(failure.is_err());assert_eq!(db.list_categories().unwrap(),saved);assert_eq!(db.list_board_cards(board).unwrap(),before_cards);
    let (row,changed,())=db.rename_category_verified_with(&expected," Новое QA ",|category,changed|{
        assert!(changed);assert_eq!(category.name,"Новое QA");
        db.update_board_card(card,&BoardCardPatch{title:Some("Новая категория".into()),..Default::default()})
    }).unwrap();
    assert!(changed);let mut categories=saved;categories.iter_mut().find(|c|c.id==cat).unwrap().name="Новое QA".into();
    assert_eq!(db.list_categories().unwrap(),categories);assert_eq!(row.name,"Новое QA");
    let mut exact_cards=before_cards;exact_cards[0].title="Новая категория".into();assert_eq!(db.list_board_cards(board).unwrap(),exact_cards);
    assert_eq!(db.get_world_object(a).unwrap().unwrap(),objects.0);assert_eq!(db.get_world_object(b).unwrap().unwrap(),objects.1);
    let reopened=ProjectDatabase::open(db.path()).unwrap();assert_eq!(reopened.list_categories().unwrap(),categories);assert_eq!(reopened.list_board_cards(board).unwrap(),exact_cards);
}

#[test]
fn verified_world_name_with_mirrors_guards_move_category_and_exact_rollback_preserves_remote_payload() {
    use craftistory_core::storage::WorldObjectNameIdentity;
    let(_dir,db)=setup();let cat=db.create_category("Изначально").unwrap();let other=db.create_category("Переезд").unwrap();
    let a=db.create_world_object(cat,"Старое").unwrap();let b=db.create_world_object(other,"Другой").unwrap();
    db.update_world_object(a,&WorldObjectPatch{extra_json:Some(r#" { "opaque": [7,true] } "#.into()),image_path:Some("assets/qa.png".into()),description:Some("Текст QA".into()),..Default::default()}).unwrap();
    let source=db.get_world_object(a).unwrap().unwrap();let safe=db.get_world_object(b).unwrap().unwrap();
    let identity=WorldObjectNameIdentity::from_object(&source);
    let category=db.list_categories().unwrap().into_iter().find(|c|c.id==cat).unwrap();
    let board=db.get_default_board().unwrap().unwrap().id;let card=db.create_board_card(board,"Старое","note",10.,20.).unwrap();
    let before_cards=db.list_board_cards(board).unwrap();
    let remote=ProjectDatabase::open(db.path()).unwrap();
    remote.connection().execute("UPDATE world_objects SET category_id=?1 WHERE id=?2",[other,a]).unwrap();
    let moved=remote.get_world_object(a).unwrap().unwrap();let writes=db.connection().total_changes();
    assert!(db.rename_world_object_verified_with(&identity,&category,"Новое",|_,_|Ok(())).is_err());
    assert_eq!(db.connection().total_changes(),writes);assert_eq!(db.get_world_object(a).unwrap().unwrap(),moved);assert_eq!(db.list_board_cards(board).unwrap(),before_cards);
    remote.connection().execute("UPDATE world_objects SET category_id=?1 WHERE id=?2",[cat,a]).unwrap();
    remote.rename_category(cat,"Внешняя").unwrap();
    assert!(db.rename_world_object_verified_with(&identity,&category,"Новое",|_,_|Ok(())).is_err());
    remote.rename_category(cat,"Изначально").unwrap();
    remote.update_world_object(a,&WorldObjectPatch{description:Some("Чужая версия тела".into()),..Default::default()}).unwrap();
    let changed_body=remote.get_world_object(a).unwrap().unwrap();
    let writes=db.connection().total_changes();
    let (same,changed,())=db.rename_world_object_verified_with(&identity,&category,"Старое",|_,changed|{assert!(!changed);Ok(())}).unwrap();
    assert_eq!(same,changed_body);assert!(!changed);assert_eq!(db.connection().total_changes(),writes);
    let result=db.rename_world_object_verified_with(&identity,&category,"Новое",|object,changed|->craftistory_core::Result<()>{
        assert!(changed);assert_eq!(object.description,"Чужая версия тела");
        db.update_board_card(card,&BoardCardPatch{title:Some(object.name.clone()),..Default::default()})?;
        Err(Error::Validation("Зеркало отклонено".into()))
    });
    assert!(result.is_err());assert_eq!(db.get_world_object(a).unwrap().unwrap(),changed_body);assert_eq!(db.list_board_cards(board).unwrap(),before_cards);
    let (updated,changed,())=db.rename_world_object_verified_with(&identity,&category,"Новое",|object,changed|{
        assert!(changed);db.update_board_card(card,&BoardCardPatch{title:Some(object.name.clone()),..Default::default()})
    }).unwrap();
    assert!(changed);let mut expected=changed_body;expected.name="Новое".into();expected.updated_at=updated.updated_at.clone();assert_eq!(updated,expected);
    let mut exact_card=before_cards;exact_card[0].title="Новое".into();assert_eq!(db.list_board_cards(board).unwrap(),exact_card);
    assert_eq!(db.get_world_object(b).unwrap().unwrap(),safe);
    let reopened=ProjectDatabase::open(db.path()).unwrap();assert_eq!(reopened.get_world_object(a).unwrap().unwrap(),updated);assert_eq!(reopened.list_board_cards(board).unwrap(),exact_card);
}

#[test]
fn generated_localized_file_names_and_linked_copies_are_exact_transactional(){
    let (_dir,db)=setup();
    let legacy=db.get_default_board().unwrap().unwrap();
    let first=db.create_space_file_named_verified(None,"Workspace").unwrap();
    let first_row=db.get_page(first).unwrap().unwrap();
    assert_eq!(first_row.title,"Workspace");assert_eq!(first_row.content,format!("ww:space:{}",legacy.id));
    assert_eq!(db.get_default_board().unwrap().unwrap(),legacy);
    let second=db.create_space_file_named_verified(None,"ワークスペース").unwrap();let second_row=db.get_page(second).unwrap().unwrap();
    let owned=second_row.content.strip_prefix("ww:space:").unwrap().parse::<i64>().unwrap();assert_ne!(owned,legacy.id);
    db.set_active_board(owned);assert_eq!(db.get_default_board().unwrap().unwrap().title,"ワークスペース");
    let (a,sa)=db.create_map_file_named_verified(None,None,"Mapa").unwrap();
    let (b,sb)=db.create_map_file_named_verified(None,None,"地图").unwrap();
    assert_ne!(a,b);assert_ne!(sa,sb);
    assert_eq!(db.get_page(a).unwrap().unwrap().content,format!("ww:map:{sa}"));
    assert_eq!(db.get_page(b).unwrap().unwrap().title,"地图");
    assert_eq!(db.get_page(b).unwrap().unwrap().content,format!("ww:map:{sb}"));
    let saved=db.list_pages().unwrap();
    let boards_before: i64=db.connection().query_row("SELECT COUNT(*) FROM boards",[],|r|r.get(0)).unwrap();
    db.connection().execute_batch("CREATE TRIGGER reject_localized AFTER INSERT ON pages BEGIN UPDATE pages SET title='tampered' WHERE id=NEW.id; END;").unwrap();
    assert!(db.create_space_file_named_verified(None,"Espacio de trabajo").is_err());
    assert!(db.create_map_file_named_verified(None,None,"地図").is_err());
    assert_eq!(db.list_pages().unwrap(),saved);
    assert_eq!(db.connection().query_row("SELECT COUNT(*) FROM boards",[],|r|r.get::<_,i64>(0)).unwrap(),boards_before);
    db.connection().execute_batch("DROP TRIGGER reject_localized;").unwrap();
    let category=db.list_categories().unwrap().into_iter().find(|c|c.name=="Персонажи").unwrap();
    let source_id=db.create_world_object(category.id,"Автор {i} 名").unwrap();
    let source=db.get_world_object(source_id).unwrap().unwrap();
    let copy=db.duplicate_world_object_named_verified(&source,"Автор {i} 名 — copy").unwrap();
    assert_ne!(source.id,copy.id);assert_eq!(copy.name,"Автор {i} 名 — copy");
    assert_eq!(db.get_world_object(source_id).unwrap().unwrap(),source);
    let utterances=[craftistory_core::story_graph::Utterance{speaker:"Автор".into(),dialogue_text:"Точный текст".into(),stage_direction:"".into()}];
    let (dialogue,lines)=db.create_dialogue_sequence_named(owned,"New dialogue","Purpose",&utterances,100.,120.,&["Dialogue line 1".into()],"Dialogue lines in sequence: 1").unwrap();
    let rows=db.list_board_cards(owned).unwrap();let root=rows.iter().find(|c|c.id==dialogue).unwrap();let line=rows.iter().find(|c|c.id==lines[0]).unwrap();
    assert_eq!(root.title,"New dialogue");assert_eq!(line.title,"Dialogue line 1");
    assert!(root.extra_json.contains("Dialogue lines in sequence: 1"));
    assert!(line.extra_json.contains("Точный текст"));
    let edge=db.list_board_connections(owned).unwrap();assert_eq!(edge.len(),1);assert_eq!((edge[0].source_card_id,edge[0].target_card_id),(dialogue,lines[0]));
}

#[test]
fn localized_first_world_context_space_keeps_canonical_board_identity(){
    let (_dir,db)=setup();
    let before=db.get_default_board().unwrap().unwrap();
    let category=db.list_categories().unwrap().into_iter().find(|c|c.name=="Персонажи").unwrap();
    let source_id=db.create_world_object(category.id,"Авторский персонаж").unwrap();
    let source=db.get_world_object(source_id).unwrap().unwrap();
    let(space,board,card)=db.create_world_linked_card_at_end_named_space_verified(None,&source,&category.name,"character","Точные данные","{}","Workspace").unwrap();
    assert_eq!(board,before.id);assert_eq!(db.get_default_board().unwrap().unwrap(),before);
    let row=db.get_page(space).unwrap().unwrap();assert_eq!(row.title,"Workspace");assert_eq!(row.content,format!("ww:space:{board}"));
    let card=db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==card).unwrap();
    assert_eq!(card.title,source.name);assert_eq!(card.linked_object_id,Some(source_id));assert_eq!(card.content,"Точные данные");
    assert_eq!(db.get_world_object(source_id).unwrap().unwrap(),source);
}

#[test]
#[cfg(unix)]
fn windows_separator_only_resolves_existing_ordinary_owned_resource() {
    use std::{fs,os::unix::fs::symlink};
    let d=tempfile::tempdir().unwrap();
    let base=d.path();
    let db=ProjectDatabase::open(base.join("Мир.cstory")).unwrap();
    let own=base.join("Мир_assets");
    fs::create_dir(&own).unwrap();
    let image=own.join("портрет.png");
    fs::write(&image,b"owned bytes").unwrap();
    assert_eq!(db.resolve_asset_path("Мир_assets/портрет.png"),image);
    assert_eq!(db.resolve_asset_path("Мир_assets\\портрет.png"),image);
    assert_eq!(db.resolve_asset_path(image.to_str().unwrap()),image);
    let foreign=base.join("Other_assets");
    fs::create_dir(&foreign).unwrap();
    fs::write(foreign.join("портрет.png"),b"unrelated").unwrap();
    fs::write(base.join("private.png"),b"unrelated").unwrap();
    symlink(foreign.join("портрет.png"),own.join("alias.png")).unwrap();
    for stored in [
        "Other_assets\\портрет.png","Мир_assets\\missing.png","Мир_assets\\..\\private.png",
        "Мир_assets\\alias.png","C:\\private.png","\\\\server\\share\\image.png",
        "Мир_assets\\","..\\Мир_assets\\портрет.png","Мир_assets\\../private.png"
    ] {
        let native=base.join(stored);
        assert_eq!(db.resolve_asset_path(stored),native,"must not reinterpret {stored:?}");
        assert!(!native.exists());
    }
    // A symlinked copy of the exact-looking sidecar is also not normalized.
    let moved=base.join("moved");
    fs::create_dir(&moved).unwrap();
    symlink(&own,moved.join("Мир_assets")).unwrap();
    let relocated=ProjectDatabase::open(moved.join("Мир.nw")).unwrap();
    assert_eq!(relocated.resolve_asset_path("Мир_assets\\портрет.png"),moved.join("Мир_assets\\портрет.png"));
    assert_eq!(fs::read(image).unwrap(),b"owned bytes");
    assert_eq!(fs::read(foreign.join("портрет.png")).unwrap(),b"unrelated");
}
