//! Text-only Ren'Py 8.6.2 UI prototype. The preview captures one exact saved
//! board/start and compiles before the destination is requested. No implicit
//! saves or export on cancellation, stale selection, or existing destination.
use super::*;
use writer_world_core::{models::{BoardCard,BoardConnection,StoryVariable},story_graph::is_story_node_type,story_play::renpy::{self,Diagnostic,EntryMode,RenpyScript}};

#[derive(Debug,Clone,PartialEq,Eq)]
pub(super) struct Scope{
    epoch:u64,path:PathBuf,space:i64,board:i64,start:i64,
}
impl Scope{
    pub(super) fn capture(app:&App)->Option<Self>{
        if app.active_tab()!=TabKind::Board||app.board_preview.is_some()||app.selected_edge.is_some()||app.board_multi.len()!=1{return None;}
        let project=app.project.as_ref()?;
        let start=app.selected?;
        if !app.board_multi.contains(&start){return None;}
        let card=app.graph_cards.iter().find(|c|c.id==start&&is_story_node_type(&c.card_type))?;
        Some(Self{epoch:app.image_project_epoch,path:project.db.path().to_path_buf(),space:app.active_space?,board:card.board_id,start})
    }
}

#[derive(Debug,Clone)]
pub(super) enum Action{
    Open(Option<Scope>),
    Continue(u64),
    Cancel(u64),
    Picked(u64,Option<PathBuf>),
}

#[derive(Debug,Clone,PartialEq)]
struct Snapshot{
    board_title:String, start_title:String, space_title:String,
    cards:Vec<BoardCard>,edges:Vec<BoardConnection>,vars:Vec<StoryVariable>,
}
impl Snapshot{
    fn read(app:&App,scope:&Scope)->Result<Self,String>{
        if Scope::capture(app).as_ref()!=Some(scope){return Err("Изменились проект, доска или выбранная карточка.".into());}
        let db=&app.project.as_ref().ok_or("Нет открытого проекта")?.db;
        let tx=db.connection().unchecked_transaction().map_err(|e|e.to_string())?;
        let page=db.get_page(scope.space).map_err(|e|e.to_string())?.ok_or("Доска больше не существует")?;
        if page.node_type!="page"||page.content!=format!("{SPACE_MARK}{}",scope.board){return Err("Изменилась связь с доской.".into());}
        let board=db.get_default_board().map_err(|e|e.to_string())?.ok_or("Доска больше не существует")?;
        if board.id!=scope.board{return Err("Изменилась активная доска.".into());}
        let cards=db.list_board_cards(scope.board).map_err(|e|e.to_string())?;
        let edges=db.list_board_connections(scope.board).map_err(|e|e.to_string())?;
        let vars=db.list_story_variables(scope.board).map_err(|e|e.to_string())?;
        let start=cards.iter().find(|c|c.id==scope.start&&is_story_node_type(&c.card_type)).ok_or("Сюжетная карточка больше не существует")?;
        let snapshot=Self{board_title:board.title,start_title:start.title.clone(),space_title:page.title,cards,edges,vars};
        tx.commit().map_err(|e|e.to_string())?;
        Ok(snapshot)
    }
    fn compile(&self,scope:&Scope)->Result<RenpyScript,String>{
        // The same pure core compiler as compile_saved_board, using exactly
        // this read-transaction snapshot so the bytes are bound to the preview.
        renpy::compile(scope.board,scope.start,&self.cards,&self.edges,&self.vars,EntryMode::Standalone)
            .map_err(|d|diagnostic_text(&d))
    }
}
fn diagnostic_text(d:&Diagnostic)->String{
    let mut ids=vec![format!("#{}",d.board_id)];
    if let Some(id)=d.card_id{ids.push(format!("карточка #{id}"));}
    if let Some(id)=d.edge_id{ids.push(format!("связь #{id}"));}
    if let Some(id)=d.variable_id{ids.push(format!("переменная #{id}"));}
    format!("{} · {}",ids.join(", "),d.message)
}
struct Dialog{
    request:u64,scope:Scope,snapshot:Snapshot,script:RenpyScript,picking:bool,
}
#[derive(Default)]
pub(super) struct State{
    next_request:u64,dialog:Option<Dialog>,
}
impl State{
    pub(super) fn open(&self)->bool{self.dialog.is_some()}
    pub(super) fn reset(&mut self){self.dialog=None;}
    pub(super) fn request(&self)->Option<u64>{self.dialog.as_ref().map(|d|d.request)}
}
impl App{
    fn vn_export_blocked(&self)->bool{
        // Refuse to implicitly save *any* draft or complete a gesture as a
        // side-effect of opening a read-only export or cancelling its picker.
        self.pending_export.is_some()||self.pending_image_pick.is_some()||self.pending_paste_pick.is_some()||self.dialog_task.is_some()
            ||self.publication.open()||self.ink.has_pending()
            ||self.creation_draft.is_some()||self.project_creation.is_some()
            ||self.pending_board_delete.is_some()||self.pending_tree_delete.is_some()||self.pending_world_delete.is_some()
            ||self.inline_name_open()||self.board_rename_open()||self.object_rename.is_some()||self.shortcuts_open
            ||self.object_window||self.object_dirty_since.is_some()||self.editor_dirty_since.is_some()
            ||self.table_window||self.link_open||self.format_window
            ||self.map_studio.removal_guard.is_some()||self.board_ux.field_picker.is_some()
            ||self.card_edit.is_some()||self.card_dirty_since.is_some()||self.quick_edit_open()
            ||self.edge_edit.is_some()||self.vars_open||self.dialogue_import_open
            ||self.board_cable_menu.is_some()||self.port_from.is_some()||self.link_from.is_some()||self.world_drag.is_some()
            ||self.drag.is_some()||self.graph_pan_last.is_some()||self.board_band.is_some()
            ||self.shutdown!=ShutdownState::Running
    }

    pub(super) fn vn_export_action(&mut self,action:Action)->Task<Message>{
        match action{
            Action::Open(painted)=>{
                if self.menu_open!=Some(Menu::Export){return Task::none();}
                self.menu_open=None;
                if self.vn_export.open(){return Task::none();}
                let Some(scope)=painted else{
                    self.status="Ren’Py: откройте доску и выберите одну сюжетную карточку, с которой начнётся новелла.".into();
                    return Task::none();
                };
                if self.vn_export_blocked(){self.status="Ren’Py: сначала завершите открытое редактирование или действие.".into();return Task::none();}
                let snapshot=match Snapshot::read(self,&scope){Ok(snapshot)=>snapshot,Err(e)=>{self.status=format!("Ren’Py: {e}");return Task::none();}};
                let script=match snapshot.compile(&scope){Ok(script)=>script,Err(e)=>{self.status=format!("Экспорт Ren’Py не выполнен: {e}");return Task::none();}};
                self.vn_export.next_request=self.vn_export.next_request.wrapping_add(1);
                self.vn_export.dialog=Some(Dialog{request:self.vn_export.next_request,scope,snapshot,script,picking:false});
                // Retire stale contextual/drag UI while a modal owns input.
                self.ctx=None;self.tab_overflow=None;self.font_grid_open=false;self.float_drag=None;self.invalidate_detached_input();
                self.clear_docked_tree_drag();
                if let Some(motion)=&mut self.tree_motion {motion.resume(Instant::now());}
                self.status="Ren’Py: сценарий проверен. Подтвердите выбранную начальную карточку.".into();
                Task::none()
            }
            Action::Cancel(request)=>{
                if self.vn_export.request()==Some(request){self.vn_export.reset();self.status="Экспорт Ren’Py отменён".into();}
                Task::none()
            }
            Action::Continue(request)=>{
                let Some(d)=self.vn_export.dialog.as_ref().filter(|d|d.request==request&&!d.picking)else{return Task::none();};
                if self.vn_export_blocked()||Snapshot::read(self,&d.scope).as_ref()!=Ok(&d.snapshot){
                    self.vn_export.reset();self.status="Экспорт Ren’Py отменён: доска или её данные изменились. Откройте экспорт заново.".into();return Task::none();
                }
                self.vn_export.dialog.as_mut().unwrap().picking=true;
                project_creation::pick_save_dialog(self.main_window_id,||{
                    rfd::AsyncFileDialog::new().set_title("Экспорт сценария Ren'Py 8.6.2 (.rpy)")
                        .add_filter("Сценарий Ren’Py",&["rpy"]).set_file_name("worldwriter_story.rpy")
                }).map(move|path|Message::VnExport(Action::Picked(request,path)))
            }
            Action::Picked(request,path)=>{self.finish_vn_export_pick(request,path);Task::none()}
        }
    }

    pub(super) fn finish_vn_export_pick(&mut self,request:u64,path:Option<PathBuf>){
        if !self.vn_export.dialog.as_ref().is_some_and(|d|d.request==request&&d.picking){return;}
        let d=self.vn_export.dialog.take().unwrap();
        let Some(path)=path else{self.status="Экспорт Ren’Py отменён".into();return;};
        if self.vn_export_blocked()||Snapshot::read(self,&d.scope).as_ref()!=Ok(&d.snapshot){
            self.status="Экспорт Ren’Py отменён: доска или её данные изменились. Откройте экспорт заново.".into();return;
        }
        match write_script(&path,&d.script.text){
            Ok(())=>self.status=format!("Ren’Py: сохранён текстовый сценарий, карточек {}",d.script.exported_cards.len()),
            Err(e)=>self.status=format!("Экспорт Ren’Py не выполнен: {e}"),
        }
    }

    pub(super) fn vn_export_window(&self)->Option<Element<'_,Message>>{
        let d=self.vn_export.dialog.as_ref()?;
        let request=d.request;
        let mut warnings=Column::new().spacing(5);
        // Keep the modal responsive even for very large boards. A capped
        // preview must explicitly say when the complete warning list is longer.
        for warning in d.script.warnings.iter().take(100){
            warnings=warnings.push(text(diagnostic_text(warning)).size(FONT_SMALL).width(Length::Fill));
        }
        if d.script.warnings.len()>100{warnings=warnings.push(text(format!("Ещё предупреждений: {}. Исходные данные остаются в проекте.",d.script.warnings.len()-100)).size(FONT_SMALL));}
        let body=iced::widget::column![
            row![text("Визуальная новелла · Ren’Py 8.6.2").size(FONT_UI+2.0),horizontal_space(),
                text_btn("×",Message::VnExport(Action::Cancel(request)))].align_y(iced::Alignment::Center),
            hline(),
            text("Доска").size(FONT_SMALL).color(pal_muted()),
            text(format!("{} · #{}",clip_chars(&d.snapshot.space_title,120),d.scope.board)).size(FONT_UI).width(Length::Fill),
            text("Начальная карточка").size(FONT_SMALL).color(pal_muted()),
            text(format!("{} · #{}",clip_chars(&d.snapshot.start_title,120),d.scope.start)).size(FONT_UI).width(Length::Fill),
            text(format!("Карточек сценария: {} · Предупреждений: {}",d.script.exported_cards.len(),d.script.warnings.len())).size(FONT_SMALL),
            hline(),
            text("Будет создан текстовый .rpy: диалоги, развилки, переходы и финалы. Картинки, файлы и несюжетные сведения не включаются. Это сценарий для нового проекта Ren’Py, не готовая игра.").size(FONT_UI).width(Length::Fill),
            scrollable(warnings).height(Length::Fixed(if d.script.warnings.is_empty(){0.}else{160.})).width(Length::Fill),
            row![horizontal_space(),text_btn("Отмена",Message::VnExport(Action::Cancel(request))),
                button(text(if d.picking{"Выбор файла…"}else{"Сохранить .rpy…"}).size(FONT_UI)).padding([6.,12.]).style(ui_btn_style(true))
                    .on_press_maybe((!d.picking).then_some(Message::VnExport(Action::Continue(request))))].spacing(8).align_y(iced::Alignment::Center)
        ].spacing(7);
        let card=container(body).padding(14).width(Length::Fixed(560.)).style(popup_box_style);
        Some(container(card).width(Length::Fill).height(Length::Fill).center_x(Length::Fill).center_y(Length::Fill).into())
    }
}
fn write_script(path:&std::path::Path,script:&str)->Result<(),String>{
    use std::io::Write;
    if !path.is_absolute()||!path.extension().is_some_and(|ext|ext.eq_ignore_ascii_case("rpy")){
        return Err("Выберите абсолютный путь к новому файлу .rpy".into());
    }
    match path.symlink_metadata(){
        Ok(_)=>return Err("Файл уже существует. Выберите другое имя.".into()),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
        Err(e)=>return Err(e.to_string()),
    }
    let parent=path.parent().ok_or("Недопустимый путь")?;
    let mut temp=tempfile::NamedTempFile::new_in(parent).map_err(|e|e.to_string())?;
    temp.as_file_mut().write_all(script.as_bytes()).map_err(|e|e.to_string())?;
    temp.as_file_mut().flush().map_err(|e|e.to_string())?;
    temp.as_file().sync_all().map_err(|e|e.to_string())?;
    temp.persist_noclobber(path).map_err(|e|e.error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    use iced::{Size,Rectangle,advanced::widget::Tree};
    use crate::{PageKind,BoardCardPatch,ConnectionSpec};
    use crate::toolbar_dropdown::tests::{locate,click};

    fn send(app:&mut App,m:Message){let _=app.update(m);}
    fn dispatch_menu(app:&mut App,tree:&mut Tree,size:Size)->Message{
        let (_,m)=locate(app,tree,size,false,|r:Rectangle|r.y<34.&&r.x>1700.&&r.height>12.,|m|matches!(m,Message::ToggleMenu(Menu::Export)));
        send(app,m);
        let (_,m)=locate(app,tree,size,true,|r|r.height>10.&&r.width>20.,|m|matches!(m,Message::VnExport(Action::Open(_))));
        m
    }
    fn rendered_click(app:&App,tree:&mut Tree,size:Size,name:&str,chosen:impl Fn(&Message)->bool)->Message{
        use iced::advanced::{layout,renderer,Layout};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        use iced::{mouse,Pixels,Font};
        let el=app.main_view();tree.diff(el.as_widget());
        let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(Font::DEFAULT,Pixels(12.)));
        let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let theme=app.theme();let palette=theme.extended_palette();
        el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&Rectangle::with_size(size));
        let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
        for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
            let label=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
            if let(Some(label),Some(bounds))=(label,t.visible_bounds()){labels.push((label,bounds*item.transformation()));}
        }}}
        let hit=labels.iter().find(|(t,b)|t.split_whitespace().eq(name.split_whitespace())&&b.x>size.width/2.-300.&&b.x<size.width/2.+300.&&b.y>100.&&b.y<size.height-100.)
            .unwrap_or_else(||panic!("actual Ren’Py button {name:?} not found: {labels:?}")).1;
        drop(el);
        click(app,tree,size,hit.center()).into_iter().find(|m|chosen(m)).unwrap_or_else(||panic!("actual Ren’Py click on {name:?} at {hit:?} failed"))
    }
    fn select_start(app:&mut App,id:i64){
        send(app,Message::GraphPress{id,dx:0.,dy:0.});send(app,Message::GraphRelease);
        assert!(Scope::capture(app).is_some(),"explicit board selection required");
    }
    #[test]
    fn actual_menu_start_confirmation_cancel_stale_and_readback(){
        let temp=tempfile::tempdir().unwrap();
        let db_path=temp.path().join("vn.nw");
        let db=ProjectDatabase::open(&db_path).unwrap();
        let chapter=db.create_page("Глава",PageKind::Page,None).unwrap();
        let folder=db.create_page("Папка",PageKind::Folder,None).unwrap();
        let space=db.create_space_file_verified(None).unwrap();
        let b:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
        let start=db.create_board_card(b,"Герой","line",30.,30.).unwrap();
        let end=db.create_board_card(b,"Финал","ending",500.,30.).unwrap();
        db.update_board_card(start,&BoardCardPatch{extra_json:Some(serde_json::json!({"speaker":"Мэй","dialogue_text":"Текст с [name] и {tag}"}).to_string()),..Default::default()}).unwrap();
        let edge=db.create_board_connection(b,start,end,&ConnectionSpec{connection_type:"next".into(),..Default::default()}).unwrap();
        let other_space=db.create_space_file_verified(None).unwrap();let other_board:i64=db.get_page(other_space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
        let other_start=db.create_board_card(other_board,"Чужая история","ending",20.,20.).unwrap();
        let before=(db.list_board_cards(b).unwrap(),db.list_board_connections(b).unwrap(),db.list_story_variables(b).unwrap());
        drop(db);
        crate::settings::with_test_file(temp.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(db_path.clone());
            let size=Size::new(1920.,1080.);send(&mut app,Message::WindowResized(win,size.width,size.height));
            let mut tree=Tree::empty();
            // The same real menu is discoverable in manuscript mode but
            // cannot silently create/open a board or choose a starting card.
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            assert!(!app.vn_export.open());assert!(app.status.contains("выберите одну сюжетную карточку"));
            app.open_file_after_save(space);assert_eq!(app.active_space,Some(space));
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            assert!(!app.vn_export.open());
            select_start(&mut app,start);

            let m=dispatch_menu(&mut app,&mut tree,size);
            // Reproduce an out-of-order global release from a stale docked
            // tree gesture; opening the modal must never move a page.
            app.drag_page=Some((chapter,(0.,0.))); app.hover_page=Some(folder);
            app.over_pages=true; app.cursor_pos=(100.,100.);
            app.drag_link=Some(("stale".into(),"stale".into(),(0.,0.)));
            send(&mut app,m);
            assert!(app.drag_page.is_none()&&app.drag_link.is_none());
            send(&mut app,Message::SplitEnd(win));
            assert_eq!(app.project.as_ref().unwrap().db.get_page(chapter).unwrap().unwrap().parent_id,None);
            let d=app.vn_export.dialog.as_ref().unwrap();
            assert_eq!(d.scope.start,start);assert_eq!(d.scope.board,b);assert_eq!(d.scope.space,space);assert!(!d.picking);
            assert!(d.script.text.contains("Character(\"Мэй\")"));assert!(!app.popup_motion.active());
            let request=d.request;
            let m=rendered_click(&app,&mut tree,size,"Отмена",|m|matches!(m,Message::VnExport(Action::Cancel(r)) if *r==request));send(&mut app,m);
            assert!(!app.vn_export.open());

            // Start the OS picker by clicking the real confirmation button,
            // inject only callback instead of invoking a desktop file dialog.
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            let first=app.vn_export.request().unwrap();
            let m=rendered_click(&app,&mut tree,size,"Сохранить .rpy…",|m|matches!(m,Message::VnExport(Action::Continue(r)) if *r==first));
            send(&mut app,m);assert!(app.vn_export.dialog.as_ref().unwrap().picking);
            // JSON/PDF are not allowed to start under active VN modal/picker.
            send(&mut app,Message::ExportGame);send(&mut app,Message::Publication(publication_ui::Action::Open));
            assert!(app.pending_export.is_none()&&!app.publication.open());
            send(&mut app,Message::VnExport(Action::Picked(first,None)));assert!(!app.vn_export.open());
            assert_eq!((app.project.as_ref().unwrap().db.list_board_cards(b).unwrap(),app.project.as_ref().unwrap().db.list_board_connections(b).unwrap(),app.project.as_ref().unwrap().db.list_story_variables(b).unwrap()),before);

            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            let second=app.vn_export.request().unwrap();assert_ne!(first,second);
            send(&mut app,Message::VnExport(Action::Continue(second)));
            let stale=temp.path().join("stale.rpy");
            send(&mut app,Message::VnExport(Action::Picked(first,Some(stale.clone()))));
            assert!(!stale.exists()&&app.vn_export.dialog.as_ref().unwrap().picking);
            let existing=temp.path().join("exists.rpy");std::fs::write(&existing,b"keep").unwrap();
            send(&mut app,Message::VnExport(Action::Picked(second,Some(existing.clone()))));
            assert_eq!(std::fs::read(&existing).unwrap(),b"keep");assert!(!app.vn_export.open());

            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            let third=app.vn_export.request().unwrap();send(&mut app,Message::VnExport(Action::Continue(third)));
            let out=temp.path().join("story.rpy");send(&mut app,Message::VnExport(Action::Picked(third,Some(out.clone()))));
            let expected=renpy::compile_saved_board(&app.project.as_ref().unwrap().db,b,start,EntryMode::Standalone).unwrap();
            assert_eq!(std::fs::read_to_string(out).unwrap(),expected.text);
            assert!(!app.vn_export.open());

            // External committed route change between preview and callback.
            // Current data is never overwritten or exported silently.
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            let fourth=app.vn_export.request().unwrap();send(&mut app,Message::VnExport(Action::Continue(fourth)));
            app.project.as_ref().unwrap().db.update_board_connection(edge,&crate::ConnectionPatch{label:Some("Изменённая связь".into()),..Default::default()}).unwrap();
            let changed=temp.path().join("changed.rpy");send(&mut app,Message::VnExport(Action::Picked(fourth,Some(changed.clone()))));
            assert!(!changed.exists()&&!app.vn_export.open());assert!(app.status.contains("данные изменились"));
            // Validation occurs before a save chooser is possible, including
            // when the cached drawn graph has not yet been refreshed.
            app.project.as_ref().unwrap().db.delete_board_connection(edge).unwrap();
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            assert!(!app.vn_export.open());assert!(app.status.contains("Нет продолжения"));

            // A painted menu message must not silently export a different
            // active board. Even explicit programmatic navigation cannot
            // make the old scope target a new file.
            let old=dispatch_menu(&mut app,&mut tree,size);
            app.open_file_after_save(other_space);select_start(&mut app,other_start);
            app.menu_open=Some(Menu::Export);send(&mut app,old);
            assert!(!app.vn_export.open());
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            let request=app.vn_export.request().unwrap();send(&mut app,Message::VnExport(Action::Continue(request)));
            // Programmatic project reload clears pending dialog; delayed old
            // OS completion must leave new project untouched.
            app.open_path(db_path.clone());assert!(!app.vn_export.open());
            let late=temp.path().join("late.rpy");send(&mut app,Message::VnExport(Action::Picked(request,Some(late.clone()))));
            assert!(!late.exists());
        });
    }

    #[test]
    fn write_script_refuses_wrong_extension_and_existing_file(){
        let temp=tempfile::tempdir().unwrap();
        let wrong=temp.path().join("story.txt");assert!(write_script(&wrong,"test").is_err());assert!(!wrong.exists());
        let existing=temp.path().join("Story.RPY");std::fs::write(&existing,b"untouched").unwrap();
        assert!(write_script(&existing,"other").is_err());assert_eq!(std::fs::read(&existing).unwrap(),b"untouched");
        let wanted=temp.path().join("story.rpy");write_script(&wanted,"# generated\n").unwrap();
        assert_eq!(std::fs::read_to_string(&wanted).unwrap(),"# generated\n");
    }
}
