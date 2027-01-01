//! Native widget/reducer creation paths. Generated names use the active
//! language at insertion, while previous stored names and stable IDs stay exact.
use super::*;
use crate::i18n::Locale;
use crate::i18n_catalog::{tr,format,UiKey};
use iced::advanced::widget::Tree;

#[test]
fn actual_new_names_follow_five_locales_without_renaming_existing_rows(){
    let td=tempfile::tempdir().unwrap();
    let path=td.path().join("QA имя проекта.nw");
    let db=ProjectDatabase::open(&path).unwrap();
    let authored=db.create_page("New page — Авторский текст {i}",PageKind::Page,None).unwrap();
    let old_folder=db.create_page("Новая папка",PageKind::Folder,None).unwrap();
    let old_space=db.create_space_file_verified(Some(old_folder)).unwrap();
    let old_board=db.get_page(old_space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse::<i64>().unwrap();
    let old_card=db.create_board_card(old_board,"Авторская сцена","scene",10.,20.).unwrap();
    let (old_map,old_suffix)=db.create_map_file_verified(Some(old_folder),None).unwrap();
    let initial_pages=db.list_pages().unwrap();let initial_cards=db.list_board_cards(old_board).unwrap();
    let size=Size::new(1920.,900.);
    let prior=is_dark();struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}let _restore=Restore(prior);
    let cases=[
        (Locale::Ru,"Новая папка","Новая страница","Пространство","Карта","Сцена","Место 1","Ответ 1"),
        (Locale::En,"New folder","New page","Workspace","Map","Scene","Place 1","Answer 1"),
        (Locale::ZhHans,"新建文件夹","新建页面","工作区","地图","场景","地点 1","回答 1"),
        (Locale::Ja,"新しいフォルダー","新しいページ","ワークスペース","地図","シーン","地点 1","回答 1"),
        (Locale::Es,"Nueva carpeta","Nueva página","Espacio de trabajo","Mapa","Escena","Lugar 1","Respuesta 1"),
    ];
    crate::settings::with_test_file(td.path().join("settings.json"),||{
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));let _=app.update(Message::WindowResized(win,size.width,size.height));app.open_path(path.clone());
        let mut tree=Tree::empty();let mut saved=Vec::new();let mut names=Vec::new();
        // Click the real localized creation confirmation rather than sending
        // a synthetic name to storage. Native text rendering is captured too.
        let accept=|app:&mut App,tree:&mut Tree,locale:Locale,request:u64|{
            let label=tr(locale,UiKey::ShellCreate);
            let labels=toolbar_dropdown::tests::format_labels(app,tree,size);
            let mut found=None;
            for (_,rect) in labels.iter().filter(|(t,_)|t==label) {
                let messages=toolbar_dropdown::tests::click(app,tree,size,rect.center());
                if let Some(m)=messages.into_iter().find(|m|matches!(m,Message::CreationAccept(r)if *r==request)){found=Some(m);break;}
            }
            let _=app.update(found.expect("actual localized create button"));
        };
        for(locale,folder_name,page_name,space_name,map_name,scene_name,place_name,answer_name)in cases{
            app.settings.language=locale;app.settings.dark=matches!(locale,Locale::En|Locale::Ja);set_dark_mode(app.settings.dark);
            let _=app.update(Message::TreeSelect(authored));
            app.tree_selected=None;
            let _=app.update(Message::TreeAction(TreeAction::NewFolder));
            let draft=app.creation_draft.as_ref().unwrap();assert_eq!(draft.title,folder_name);let request=draft.request;
            toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("new-folder-draft-{}",locale.code()));
            accept(&mut app,&mut tree,locale,request);let folder=app.tree_selected.unwrap();
            let folder_row=db.get_page(folder).unwrap().unwrap();assert_eq!(folder_row.title,folder_name);assert!(folder_row.parent_id.is_none());
            let _=app.update(Message::TreeAction(TreeAction::NewPage));let draft=app.creation_draft.as_ref().unwrap();assert_eq!(draft.title,page_name);assert_eq!(draft.parent,Some(folder));let request=draft.request;
            toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("new-page-draft-{}",locale.code()));
            accept(&mut app,&mut tree,locale,request);let page=app.project.as_ref().unwrap().page_id;
            let page_row=db.get_page(page).unwrap().unwrap();assert_eq!(page_row.title,page_name);assert_eq!(page_row.parent_id,Some(folder));
            if locale==Locale::En{
                let _=app.update(Message::TreeAction(TreeAction::NewPage));let req=app.creation_draft.as_ref().unwrap().request;
                accept(&mut app,&mut tree,locale,req);let duplicate=app.project.as_ref().unwrap().page_id;
                assert_ne!(page,duplicate);assert_eq!(db.get_page(duplicate).unwrap().unwrap().title,page_name);
                assert_eq!(db.get_page(duplicate).unwrap().unwrap().parent_id,Some(folder));
                assert_eq!(db.get_page(page).unwrap().unwrap(),page_row);assert_eq!(app.tree_selected,Some(duplicate));
                names.push((duplicate,page_name.to_owned()));
            }
            let _=app.update(Message::TreeAction(TreeAction::NewSpace));let space=app.active_space.unwrap();assert_eq!(app.tree_selected,Some(space));
            let space_row=db.get_page(space).unwrap().unwrap();assert_eq!(space_row.title,space_name);assert_eq!(space_row.parent_id,Some(folder));
            let board=space_row.content.strip_prefix(SPACE_MARK).unwrap().parse::<i64>().unwrap();assert_ne!(board,old_board);
            let _=app.update(Message::BoardAddCard("scene".into()));let card_id=app.selected.unwrap();
            let scene=db.list_board_cards(board).unwrap().into_iter().find(|r|r.id==card_id).unwrap();
            assert_eq!(scene.title,scene_name);assert_eq!(scene.card_type,"scene");
            let _=app.update(Message::BoardAddCard("choice".into()));let choice=app.selected.unwrap();
            let _=app.update(Message::BoardAddOption(choice));assert_eq!(app.board_author.option.as_ref().unwrap().value,answer_name);
            let _=app.update(Message::BoardQuickSave);
            let choice_row=db.list_board_cards(board).unwrap().into_iter().find(|r|r.id==choice).unwrap();
            assert!(writer_world_core::story_graph::normalize_choice_options(card_field_values(&choice_row.extra_json).get("choice_options").unwrap()).contains(&answer_name.to_owned()));
            // The same exact answer name cannot be allocated twice; no
            // translation of prior answers or change of connection identity.
            let _=app.update(Message::BoardAddOption(choice));
            let expected=format(locale,UiKey::BoardAnswerI,&[("i","2")]).unwrap();
            assert_eq!(app.board_author.option.as_ref().unwrap().value,expected);
            let _=app.update(Message::BoardQuickCancel);
            toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("new-board-{}",locale.code()));
            app.tree_selected=Some(page);
            let _=app.update(Message::TreeAction(TreeAction::NewMap));let map=app.active_map_file.unwrap();
            let map_row=db.get_page(map).unwrap().unwrap();assert_eq!(map_row.title,map_name);assert_eq!(map_row.parent_id,Some(folder));
            let suffix=map_row.content.strip_prefix(MAP_MARK).unwrap();assert_ne!(suffix,old_suffix);
            let _=app.update(Message::MapAddMarkerAt{x:160.,y:170.});let marker=app.map_selected.clone().unwrap();
            assert_eq!(app.map.marker(&marker).unwrap().title,place_name);
            let _=app.update(Message::MapFinishRename{id:marker.clone(),blur:false});
            let persisted=MapData::from_value(db.get_project_setting(&format!("{}{}",writer_world_core::map_model::SETTING_KEY,suffix)).unwrap());
            assert_eq!(persisted.marker(&marker).unwrap().title,place_name);
            toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("new-map-{}",locale.code()));
            names.push((folder,folder_name.to_owned()));names.push((page,page_name.to_owned()));names.push((space,space_name.to_owned()));names.push((map,map_name.to_owned()));
            saved.push((board,db.list_board_cards(board).unwrap()));
            // Identity and names of all prior locales and user-authored rows
            // are invariant even while creating identical labels in RU scope.
            for(id,title)in &names{assert_eq!(db.get_page(*id).unwrap().unwrap().title,*title);}
            assert_eq!(db.list_board_cards(old_board).unwrap(),initial_cards);
            for row in &initial_pages{assert_eq!(db.get_page(row.id).unwrap().unwrap(),*row);}
            eprintln!("Audit65 {locale:?}: root folder #{folder} {folder_name:?}, child page #{page} {page_name:?}, space #{space} board #{board} {space_name:?}, map #{map} {map_name:?}, scene #{card_id} {scene_name:?}, marker {marker} {place_name:?}, answer {answer_name:?}");
        }
        let _=app.update(Message::TreeSelect(authored));
        app.settings.language=Locale::En;
        app.open_path(path.clone());
        let reopened=ProjectDatabase::open_read_only(&path).unwrap();
        for(id,title)in names{assert_eq!(reopened.get_page(id).unwrap().unwrap().title,title);}
        for(board,cards)in saved{assert_eq!(reopened.list_board_cards(board).unwrap(),cards);}
        assert_eq!(db.get_page(old_map).unwrap().unwrap().content,format!("{MAP_MARK}{old_suffix}"));
        assert_eq!(db.list_board_cards(old_board).unwrap(),initial_cards);
        assert!(db.list_board_cards(old_board).unwrap().iter().any(|c|c.id==old_card));
        assert_eq!(db.connection().query_row("PRAGMA integrity_check",[],|row|row.get::<_,String>(0)).unwrap(),"ok");
    });
}
