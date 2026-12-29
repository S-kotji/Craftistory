use super::*;
use writer_world_core::editor::Position;

fn send(app:&mut App,m:Message){let _=app.update(m);}
fn open(path:&PathBuf)->App{
    let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
    send(&mut app,Message::MainWindowOpened(win));
    app.settings.recent=vec![path.to_string_lossy().to_string()];
    send(&mut app,Message::OpenRecent(path.to_path_buf()));
    app
}
fn key(app:&mut App,n:Named) {
    let win=app.main_window_id.unwrap();
    send(app,Message::Key(win,Key::Named(n),Modifiers::empty(),None));
}
fn shortcut(app:&mut App,k:&str) {
    let win=app.main_window_id.unwrap();
    send(app,Message::Key(win,Key::Character(k.into()),Modifiers::CTRL,None));
}
fn click(app:&mut App,position:Position){
    let pt=app.layout.visual_caret(app.editor.document(),&measurer(),VisualCaret::downstream(position)).unwrap();
    send(app,Message::Click{page:pt.page,x:pt.x,y:pt.y+pt.height*0.5});
    assert_eq!(app.editor.cursor(),position);
}
fn click_cell(app:&mut App,position:CellPos){
    let pt=app.layout.visual_cell_caret(app.editor.document(),&measurer(),VisualCaret::downstream(position)).unwrap();
    send(app,Message::Click{page:pt.page,x:pt.x,y:pt.y+pt.height*0.5});
    assert_eq!(app.editor.cell(),Some(position));
}

#[test]
fn app_backspace_delete_remove_link_labels_atomically_and_save_reopen(){
    let td=tempfile::tempdir().unwrap();let path=td.path().join("links.nw");
    let db=ProjectDatabase::open(&path).unwrap();
    let page=db.create_page("QA links",PageKind::Page,None).unwrap();
    let other=db.create_page("Other",PageKind::Page,None).unwrap();
    let original_html="<meta name='qrichtext' content='1'><p><b>лево </b><a href='writerworld-world://4'><b>Мир</b>🙂</a> <a href='writerworld-page://2'>Страница</a> <a href='https://example.invalid'><i>XYZ</i></a> конец</p>";
    db.update_page(page,&PagePatch{content:Some(original_html.into()),..Default::default()}).unwrap();
    db.update_page(other,&PagePatch{content:Some("<p>untouched</p>".into()),..Default::default()}).unwrap();
    drop(db);
    let mut app=open(&path);
    let original=app.editor.document().clone();
    let original_layout=app.layout.clone();
    click(&mut app,Position{block:0,offset:7}); // inside World label
    key(&mut app,Named::Backspace);
    let only_world_removed=Document::from_html("<meta name='qrichtext' content='1'><p><b>лево </b> <a href='writerworld-page://2'>Страница</a> <a href='https://example.invalid'><i>XYZ</i></a> конец</p>");
    assert_eq!(app.editor.document(),&only_world_removed);
    assert_eq!(app.editor.cursor(),Position{block:0,offset:5});
    assert!(app.editor_dirty_since.is_some());
    shortcut(&mut app,"z");
    assert_eq!(app.editor.document(),&original);
    assert_eq!(app.layout,original_layout);
    assert_eq!(app.editor.cursor(),Position{block:0,offset:7});
    assert!(!app.editor.can_undo());
    shortcut(&mut app,"y");assert_eq!(app.editor.document(),&only_world_removed);
    click(&mut app,Position{block:0,offset:6}); // at start of page label
    key(&mut app,Named::Delete);
    let internal_removed=Document::from_html("<meta name='qrichtext' content='1'><p><b>лево </b>  <a href='https://example.invalid'><i>XYZ</i></a> конец</p>");
    assert_eq!(app.editor.document(),&internal_removed);
    click(&mut app,Position{block:0,offset:8}); // inside external URL label
    key(&mut app,Named::Delete);
    let all_removed=Document::from_html("<meta name='qrichtext' content='1'><p><b>лево </b>   конец</p>");
    assert_eq!(app.editor.document(),&all_removed);
    let last=app.editor_dirty_since.unwrap();
    send(&mut app,Message::AutosaveTick(last+Duration::from_millis(700)));
    assert!(app.editor_dirty_since.is_none());
    let saved=app.editor.document().to_html();
    let db=ProjectDatabase::open(&path).unwrap();
    assert_eq!(db.get_page(page).unwrap().unwrap().content,saved);
    assert_eq!(db.get_page(other).unwrap().unwrap().content,"<p>untouched</p>");
    let reopened=open(&path);
    assert_eq!(reopened.editor.document(),&all_removed);
    assert_eq!(reopened.editor.document().to_html(),saved);
}

#[test]
fn real_table_click_delete_undo_and_save_preserve_other_cells(){
    let td=tempfile::tempdir().unwrap();let path=td.path().join("table-links.nw");
    let db=ProjectDatabase::open(&path).unwrap();
    let page=db.create_page("Table",PageKind::Page,None).unwrap();
    let html="<p>top</p><table border='1'><tr><td><p>до <a href='writerworld-page://7'><b>Ж</b>界</a> после</p></td><td><p>other <a href='writerworld-page://7'>same</a></p></td></tr></table><p>bottom</p>";
    db.update_page(page,&PagePatch{content:Some(html.into()),..Default::default()}).unwrap();drop(db);
    let mut app=open(&path);let original=app.editor.document().clone();
    let block=original.blocks.iter().position(|b|matches!(b,Block::Table(_))).unwrap();
    let caret=CellPos{block,row:0,col:0,offset:4};
    click_cell(&mut app,caret);
    key(&mut app,Named::Backspace);
    let mut expected=original.clone();
    let Block::Table(table)=&mut expected.blocks[block]else{panic!()};
    let Block::Paragraph(p)=&mut table.rows[0][0].blocks[0]else{panic!()};
    // Surrounding unlinked runs may normalize into one identical-style span.
    let style=match &p.inlines[0] {
        writer_world_core::document::Inline::Text{style,..}=>style.clone(),_=>panic!()
    };
    p.inlines=vec![writer_world_core::document::Inline::Text{text:"до  после".into(),style}];
    assert_eq!(app.editor.document(),&expected);
    assert_eq!(app.editor.cell(),Some(CellPos{block,row:0,col:0,offset:3}));
    send(&mut app,Message::Tool(Tool::Undo));
    assert_eq!(app.editor.document(),&original);assert_eq!(app.editor.cell(),Some(caret));
    key(&mut app,Named::Delete);
    assert_eq!(app.editor.document(),&expected);
    send(&mut app,Message::Tool(Tool::Save));
    let stored=app.editor.document().to_html();
    let db=ProjectDatabase::open(&path).unwrap();
    assert_eq!(db.get_page(page).unwrap().unwrap().content,stored);
    let reopened=open(&path);
    assert_eq!(reopened.editor.document().to_html(),stored);
}
