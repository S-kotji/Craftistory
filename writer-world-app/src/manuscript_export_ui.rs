//! Basic manuscript formats. Uses the same saved publication scope and
//! explicit manuscript-save gate as PDF, without invoking print layout.
use super::*;
use writer_world_core::{
    manuscript_export::{ManuscriptFormat,render_manuscript},
    publication::PublicationSnapshot,
};
use super::publication_ui::ScopeChoice;

#[derive(Debug,Clone,PartialEq,Eq)]
pub(super) struct Origin{epoch:u64,path:PathBuf}
impl Origin{
    pub(super) fn capture(app:&App)->Option<Self>{
        Some(Self{epoch:app.image_project_epoch,path:app.project.as_ref()?.db.path().to_path_buf()})
    }
    fn current(&self,app:&App)->bool{Self::capture(app).as_ref()==Some(self)}
}
#[derive(Debug,Clone)]
pub(super) enum Action{
    Open(ManuscriptFormat,Option<Origin>),
    Scope(u64,ScopeChoice),
    SaveCurrent(u64),
    Continue(u64),
    Cancel(u64),
    Picked(u64,Option<PathBuf>),
}
struct Pending{request:u64,snapshot:PublicationSnapshot}
struct Dialog{
    id:u64,origin:Origin,format:ManuscriptFormat,scopes:Vec<ScopeChoice>,scope:ScopeChoice,
    picking:Option<Pending>,status:String,
}
#[derive(Default)]
pub(super) struct State{next:u64,dialog:Option<Dialog>}
impl State{
    pub(super) fn open(&self)->bool{self.dialog.is_some()}
    pub(super) fn request(&self)->Option<u64>{self.dialog.as_ref().map(|d|d.id)}
    pub(super) fn reset(&mut self){self.dialog=None;}
    fn next_id(&mut self)->u64{self.next=self.next.wrapping_add(1);self.next}
}
impl App{
    fn manuscript_export_blocked(&self)->bool{
        // Unlike story export, the manuscript may have local editor changes:
        // only its explicit, verified save action can clear that gate.
        self.pending_export.is_some()||self.pending_image_pick.is_some()||self.pending_paste_pick.is_some()||self.dialog_task.is_some()
            ||self.publication.open()||self.vn_export.open()||self.ink.has_pending()||self.ink.mode()
            ||self.creation_draft.is_some()||self.project_creation.is_some()
            ||self.pending_board_delete.is_some()||self.pending_tree_delete.is_some()||self.pending_world_delete.is_some()
            ||self.inline_name_open()||self.board_rename_open()||self.object_rename.is_some()||self.shortcuts_open
            ||self.object_window||self.object_dirty_since.is_some()
            ||self.table_window||self.link_open||self.format_window
            ||self.map_studio.removal_guard.is_some()||self.map_studio.confirm.is_some()||self.board_ux.field_picker.is_some()
            ||self.card_edit.is_some()||self.card_dirty_since.is_some()||self.quick_edit_open()
            ||self.edge_edit.is_some()||self.vars_open||self.dialogue_import_open||self.flow_report.is_some()||self.board_preview.is_some()
            ||self.board_cable_menu.is_some()||self.port_from.is_some()||self.link_from.is_some()||self.world_drag.is_some()
            ||self.drag.is_some()||self.graph_pan_last.is_some()||self.board_band.is_some()
            ||self.map_drag.is_some()||self.map_drawing_mode||self.pending_map_stroke.is_some()
            ||self.drag_page.is_some()||self.drag_link.is_some()||self.drag_split.is_some()||self.float_drag.is_some()
            ||self.shutdown!=ShutdownState::Running
    }
    fn manuscript_snapshot(&self,origin:&Origin,scope:writer_world_core::publication::PublicationScope)->Result<PublicationSnapshot,String>{
        if !origin.current(self){return Err("Проект изменился. Откройте экспорт заново.".into());}
        if self.publication_dirty(){return Err("Сначала сохраните изменения рукописи.".into());}
        let db=&self.project.as_ref().ok_or("Нет открытого проекта")?.db;
        PublicationSnapshot::read(db,scope).map_err(|e|e.to_string())
    }
    pub(super) fn manuscript_export_action(&mut self,action:Action)->Task<Message>{
        match action{
            Action::Open(format,painted)=>{
                if self.menu_open!=Some(Menu::Export){return Task::none();}
                self.menu_open=None;
                if self.manuscript_export.open(){return Task::none();}
                let Some(origin)=painted.filter(|o|o.current(self))else{return Task::none();};
                if self.manuscript_export_blocked(){
                    self.status="Экспорт рукописи не выполнен: сначала завершите открытое редактирование или действие.".into();
                    return Task::none();
                }
                let mut scopes=self.publication_scope_choices();
                // Reuse publication's exact scope IDs; keep long/duplicate
                // path labels compact and visibly distinguished in this picker.
                let mut counts=HashMap::<String,usize>::new();
                for s in &scopes{*counts.entry(s.label.clone()).or_default()+=1;}
                for s in &mut scopes{
                    use writer_world_core::publication::PublicationScope;
                    if let PublicationScope::Chapter(id)|PublicationScope::Folder(id)=s.scope{
                        let duplicate=counts.get(&s.label).copied().unwrap_or(0)>1;
                        s.label=navigation::page_title(&s.label,id,440.,duplicate);
                    }
                }
                let scope=scopes[0].clone();
                let id=self.manuscript_export.next_id();
                self.manuscript_export.dialog=Some(Dialog{id,origin,format,scopes,scope,picking:None,status:String::new()});
                self.ctx=None;self.tab_overflow=None;self.font_grid_open=false;self.float_drag=None;
                self.invalidate_detached_input();self.clear_docked_tree_drag();self.popup_motion=popup_motion::State::default();
                if let Some(motion)=&mut self.tree_motion{motion.resume(Instant::now());}
            }
            Action::Scope(id,scope)=>{
                if let Some(d)=self.manuscript_export.dialog.as_mut().filter(|d|d.id==id&&d.picking.is_none()&&d.scopes.contains(&scope)){
                    d.scope=scope;d.status.clear();
                }
            }
            Action::SaveCurrent(id)=>{
                if !self.manuscript_export.dialog.as_ref().is_some_and(|d|d.id==id&&d.picking.is_none()&&d.origin.current(self))
                    ||self.manuscript_export_blocked(){return Task::none();}
                if self.publication_dirty(){
                    let saved=self.save_project();
                    if let Some(d)=&mut self.manuscript_export.dialog{
                        d.status=if saved&&!self.page_conflict_needed&&!self.page_recovery_needed{"Рукопись сохранена".into()}else{self.status.clone()};
                    }
                }
            }
            Action::Continue(id)=>{
                let Some(d)=self.manuscript_export.dialog.as_ref().filter(|d|d.id==id&&d.picking.is_none())else{return Task::none();};
                if self.manuscript_export_blocked()||!d.origin.current(self){
                    self.manuscript_export.reset();self.status="Экспорт рукописи отменён: проект или состояние изменились.".into();return Task::none();
                }
                let format=d.format;
                let snapshot=match self.manuscript_snapshot(&d.origin,d.scope.scope){
                    Ok(snapshot)=>snapshot,
                    Err(error)=>{self.manuscript_export.dialog.as_mut().unwrap().status=error;return Task::none();}
                };
                let request=self.manuscript_export.next_id();
                let d=self.manuscript_export.dialog.as_mut().unwrap();
                d.picking=Some(Pending{request,snapshot});
                d.status="Выберите новый файл…".into();
                let make:fn()->rfd::AsyncFileDialog=match format{
                    ManuscriptFormat::Txt=>||rfd::AsyncFileDialog::new().set_title("Экспорт рукописи · TXT").add_filter("Текст UTF-8",&["txt"]).set_file_name("WorldWriter.txt"),
                    ManuscriptFormat::Markdown=>||rfd::AsyncFileDialog::new().set_title("Экспорт рукописи · Markdown").add_filter("Markdown",&["md"]).set_file_name("WorldWriter.md"),
                    ManuscriptFormat::Html=>||rfd::AsyncFileDialog::new().set_title("Экспорт рукописи · HTML").add_filter("Веб-страница",&["html"]).set_file_name("WorldWriter.html"),
                };
                return project_creation::pick_save_dialog(self.main_window_id,make)
                    .map(move|path|Message::ManuscriptExport(Action::Picked(request,path)));
            }
            Action::Cancel(id)=>{
                if self.manuscript_export.request()==Some(id){self.manuscript_export.reset();self.status="Экспорт рукописи отменён".into();}
            }
            Action::Picked(request,path)=>self.finish_manuscript_export_pick(request,path),
        }
        Task::none()
    }
    pub(super) fn finish_manuscript_export_pick(&mut self,request:u64,path:Option<PathBuf>){
        let Some(d)=self.manuscript_export.dialog.as_ref().filter(|d|d.picking.as_ref().is_some_and(|p|p.request==request))else{return;};
        if self.manuscript_export_blocked()||!d.origin.current(self){
            self.manuscript_export.reset();self.status="Экспорт рукописи отменён: проект или состояние изменились.".into();return;
        }
        let Some(path)=path else{
            let d=self.manuscript_export.dialog.as_mut().unwrap();d.picking=None;d.status="Выбор файла отменён".into();return;
        };
        let identity=d.picking.as_ref().unwrap().snapshot.content_identity();
        let same=self.manuscript_snapshot(&d.origin,d.scope.scope).is_ok_and(|s|s.content_identity()==identity);
        if !same{
            let d=self.manuscript_export.dialog.as_mut().unwrap();d.picking=None;d.status="Рукопись изменилась во время выбора файла. Повторите экспорт.".into();return;
        }
        let d=self.manuscript_export.dialog.as_mut().unwrap();
        let pending=d.picking.take().unwrap();let format=d.format;
        let result=render_manuscript(&pending.snapshot,format).map_err(|e|e.to_string()).and_then(|bytes|write_new_manuscript(path,format,&bytes));
        match result{
            Ok(path)=>{self.manuscript_export.reset();self.status=format!("{} сохранён: {}",format.label(),path.file_name().unwrap_or_default().to_string_lossy());}
            Err(error)=>d.status=error,
        }
    }
    pub(super) fn manuscript_export_window(&self)->Option<Element<'_,Message>>{
        let d=self.manuscript_export.dialog.as_ref()?;let id=d.id;let dirty=self.publication_dirty();let picking=d.picking.is_some();
        let scope:Element<'_,Message>=if picking{
            text(d.scope.label.clone()).size(FONT_UI).width(Length::Fill).into()
        }else{
            pick_list(d.scopes.clone(),Some(d.scope.clone()),move|scope|Message::ManuscriptExport(Action::Scope(id,scope)))
                .width(Length::Fill).style(combo_style).menu_style(combo_menu_style).into()
        };
        let mut body=iced::widget::column![
            row![text(format!("Экспорт рукописи · {}",d.format.label())).size(FONT_UI+2.),horizontal_space(),text_btn("×",Message::ManuscriptExport(Action::Cancel(id)))].align_y(iced::Alignment::Center),
            hline(),text("Область экспорта").size(FONT_SMALL).color(pal_muted()),scope,
            text("Включаются только текстовые главы в порядке дерева страниц. Доски, карты и объекты мира остаются в проекте.").size(FONT_UI).width(Length::Fill),
            text(d.format.limitations()).size(FONT_SMALL).color(pal_muted()).width(Length::Fill).wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        ].spacing(8);
        if dirty{
            body=body.push(text("Сначала сохраните изменения рукописи.").size(FONT_UI))
                .push(text_btn("Сохранить изменения",Message::ManuscriptExport(Action::SaveCurrent(id))));
        }
        if !d.status.is_empty(){
            body=body.push(text(clip_chars(&d.status,640)).size(FONT_SMALL).width(Length::Fill).wrapping(iced::widget::text::Wrapping::WordOrGlyph));
        }
        let label=if picking{"Выбор файла…".to_owned()}else{format!("Сохранить .{}…",d.format.extension())};
        body=body.push(row![horizontal_space(),text_btn("Отмена",Message::ManuscriptExport(Action::Cancel(id))),
            button(text(label).size(FONT_UI)).padding([6.,12.]).style(ui_btn_style(!picking&&!dirty))
                .on_press_maybe((!picking&&!dirty).then_some(Message::ManuscriptExport(Action::Continue(id))))
        ].spacing(8).align_y(iced::Alignment::Center));
        Some(container(container(body).padding(14).width(Length::Fixed(560.)).style(popup_box_style))
            .width(Length::Fill).height(Length::Fill).center_x(Length::Fill).center_y(Length::Fill).into())
    }
}
fn write_new_manuscript(mut path:PathBuf,format:ManuscriptFormat,bytes:&[u8])->Result<PathBuf,String>{
    use std::io::Write;
    if !path.is_absolute()||path.file_name().is_none(){return Err("Выберите абсолютный путь к новому файлу.".into());}
    if path.extension().is_none(){path.set_extension(format.extension());}
    if !path.extension().is_some_and(|ext|ext.eq_ignore_ascii_case(format.extension())){
        return Err(format!("Выберите файл с расширением .{}",format.extension()));
    }
    match path.symlink_metadata(){
        Ok(_)=>return Err("Файл уже существует. Выберите другое имя.".into()),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
        Err(e)=>return Err(e.to_string()),
    }
    let parent=path.parent().ok_or("Недопустимый путь")?;
    let mut temp=tempfile::NamedTempFile::new_in(parent).map_err(|e|e.to_string())?;
    temp.as_file_mut().write_all(bytes).map_err(|e|e.to_string())?;
    temp.as_file_mut().flush().map_err(|e|e.to_string())?;
    temp.as_file().sync_all().map_err(|e|e.to_string())?;
    temp.persist_noclobber(&path).map_err(|e|e.error.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests{
    use super::*;
    use iced::{Size,Rectangle,advanced::{layout,renderer,widget::Tree,Layout,Shell}};
    use iced_tiny_skia::graphics::text::Text as RenderedText;
    use writer_world_core::publication::PublicationScope;
    const SIZE:Size=Size::new(1500.,800.);
    fn send(app:&mut App,m:Message){let _=app.update(m);}
    fn software()->Renderer{Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(FONT_UI)))}
    fn capture(app:&App,tree:&mut Tree,stage:Option<&str>)->Vec<(String,Rectangle)>{
        use iced::advanced::Renderer as _;
        let mut view=app.main_view();tree.diff(view.as_widget());let mut r=software();
        let n=view.as_widget().layout(tree,&r,&layout::Limits::new(SIZE,SIZE));let viewport=Rectangle::with_size(SIZE);
        let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
        view.as_widget().draw(tree,&mut r,&theme,&style,Layout::new(&n),mouse::Cursor::Unavailable,&viewport);
        if let Some(mut overlay)=view.as_widget_mut().overlay(tree,Layout::new(&n),&r,iced::Vector::ZERO){
            let on=overlay.layout(&r,SIZE);let l=Layout::new(&on);
            r.with_layer(l.bounds(),|r|overlay.draw(r,&theme,&style,l,mouse::Cursor::Unavailable));
        }
        let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
        for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
            let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("
")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
            if let(Some(name),Some(bounds))=(name,t.visible_bounds()){if let Some(clipped)=(bounds*item.transformation()).intersection(&layer.bounds){if clipped.width>1.&&clipped.height>1.{labels.push((name,clipped));}}}
        }}}
        if let(Some(stage),Some(dir))=(stage,std::env::var_os("WW_MANUSCRIPT_FRAMES")){
            let mut pix=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();
            let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);
            skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
            pix.save_png(PathBuf::from(dir).join(format!("{stage}.png"))).unwrap();
        }labels
    }
    fn event(app:&App,tree:&mut Tree,at:Point,event:mouse::Event)->Vec<Message>{
        let mut view=app.main_view();tree.diff(view.as_widget());let r=software();let n=view.as_widget().layout(tree,&r,&layout::Limits::new(SIZE,SIZE));
        let mut out=Vec::new();let mut shell=Shell::new(&mut out);let mut cb=iced::advanced::clipboard::Null;
        let ev=Event::Mouse(event);
        let status=if let Some(mut o)=view.as_widget_mut().overlay(tree,Layout::new(&n),&r,iced::Vector::ZERO){
            let on=o.layout(&r,SIZE);o.on_event(ev.clone(),Layout::new(&on),mouse::Cursor::Available(at),&r,&mut cb,&mut shell)
        }else{event::Status::Ignored};
        if status==event::Status::Ignored{
            view.as_widget_mut().on_event(tree,ev,Layout::new(&n),mouse::Cursor::Available(at),&r,&mut cb,&mut shell,&Rectangle::with_size(SIZE));
        }
        drop(shell);out
    }
    fn press(app:&App,tree:&mut Tree,at:Point)->Vec<Message>{
        let mut out=Vec::new();
        for ev in [mouse::Event::CursorMoved{position:at},mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{out.extend(event(app,tree,at,ev));}
        out
    }
    fn label(app:&App,tree:&mut Tree,name:&str)->Rectangle{
        let labels=capture(app,tree,None);
        labels.iter().rev().find(|(s,r)|s==name&&r.x>450.&&r.x<1060.&&r.y>100.&&r.y<720.)
            .unwrap_or_else(||panic!("actual label {name:?} not found: {labels:?}")).1
    }
    fn click_label(app:&mut App,tree:&mut Tree,name:&str,expect:impl Fn(&Message)->bool)->Message{
        let at=label(app,tree,name).center();let messages=press(app,tree,at);
        let m=messages.into_iter().find(|m|expect(m)).unwrap_or_else(||panic!("native click {name:?} at {at:?} did not emit expected action"));eprintln!("actual {name}: {m:?}");m
    }
    fn menu(app:&mut App,tree:&mut Tree,format:ManuscriptFormat){
        use crate::toolbar_dropdown::tests::locate;
        let(_,m)=locate(app,tree,SIZE,false,|r|r.y<34.&&r.x>SIZE.width-220.&&r.height>12.,|m|matches!(m,Message::ToggleMenu(Menu::Export)));send(app,m);
        let(_,m)=locate(app,tree,SIZE,true,|r|r.height>10.&&r.width>20.,|m|matches!(m,Message::ManuscriptExport(Action::Open(f,_))if *f==format));send(app,m);
        assert!(app.manuscript_export.open(),"actual menu failed: {}",app.status);assert!(!app.popup_motion.active());
    }
    fn choose_scope(app:&mut App,tree:&mut Tree,scope:PublicationScope){
        let dlg=app.manuscript_export.dialog.as_ref().unwrap();
        let desired=dlg.scopes.iter().find(|c|c.scope==scope).unwrap().label.clone();
        let selected=dlg.scope.label.clone();
        if desired==selected{return;}
        let at=label(app,tree,&selected).center();
        let msgs=press(app,tree,at);for m in msgs{send(app,m);}
        let m=click_label(app,tree,&desired,|m|matches!(m,Message::ManuscriptExport(Action::Scope(_,c))if c.scope==scope));send(app,m);
        assert_eq!(app.manuscript_export.dialog.as_ref().unwrap().scope.scope,scope);
    }
    fn pick(app:&mut App,tree:&mut Tree,format:ManuscriptFormat)->u64{
        let m=click_label(app,tree,&format!("Сохранить .{}…",format.extension()),|m|matches!(m,Message::ManuscriptExport(Action::Continue(_))));
        // The actual OS dialog is represented by its native-picker Task;
        // inject only the file callback, without opening a desktop window.
        let _native=app.update(m);
        app.manuscript_export.dialog.as_ref().unwrap().picking.as_ref().unwrap().request
    }
    fn file_callback(app:&mut App,request:u64,path:Option<PathBuf>){send(app,Message::ManuscriptExport(Action::Picked(request,path)));}
    fn open(path:&PathBuf)->App{
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());
        app.show_pages=true;app.show_world=true;send(&mut app,Message::WindowResized(win,SIZE.width,SIZE.height));app
    }
    #[test]
    fn actual_manuscript_exports_menu_scopes_save_gate_no_clobber_and_stale_picker(){
        let td=tempfile::tempdir().unwrap();let path=td.path().join("Рукопись.nw");let db=ProjectDatabase::open(&path).unwrap();
        let first=db.create_page("Первая глава",PageKind::Page,None).unwrap();
        let folder=db.create_page("Архив",PageKind::Folder,None).unwrap();
        let nested=db.create_page("Вторая глава",PageKind::Page,Some(folder)).unwrap();
        let child=db.create_page("Внутри",PageKind::Folder,Some(folder)).unwrap();
        let third=db.create_page("Третья глава",PageKind::Page,Some(child)).unwrap();
        let last=db.create_page("Последняя глава",PageKind::Page,None).unwrap();
        let empty_folder=db.create_page("Пустая папка",PageKind::Folder,None).unwrap();
        for(id,body)in [
            (first,"<h2>Вступление</h2><p>Первый уникальный текст &amp; &lt;знак&gt;.</p><ul><li>Первый пункт</li><li>Второй пункт</li></ul>"),
            (nested,"<h3>Глава архива</h3><p>Второй уникальный текст *[символ]*</p><table><tr><td>Ячейка А</td><td>Ячейка Б</td></tr></table>"),
            (third,"<p>Третий уникальный текст</p><p><img src=\"writerworld-image://1\" width=\"32\" height=\"32\">После изображения</p>"),
            (last,"<p>Последний уникальный текст</p>"),
        ]{db.update_page(id,&PagePatch{content:Some(body.into()),..Default::default()}).unwrap();}
        let board_space=db.create_space_file_verified(None).unwrap();let board=db.get_page(board_space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse::<i64>().unwrap();
        db.update_page(board_space,&PagePatch{title:Some("Секретные доска и карточка".into()),..Default::default()}).unwrap();
        db.create_board_card(board,"Секретная карточка","scene",60.,60.).unwrap();
        let(map_file,_)=db.create_map_file_verified(None,Some(MapData::default().to_value())).unwrap();
        db.update_page(map_file,&PagePatch{title:Some("Секретная карта".into()),..Default::default()}).unwrap();
        let original_cards=db.list_board_cards(board).unwrap();let original_map=db.get_page(map_file).unwrap().unwrap();
        let original_first=db.get_page(first).unwrap().unwrap();let original_nested=db.get_page(nested).unwrap().unwrap();
        let other_path=td.path().join("Другой.nw");let other=ProjectDatabase::open(&other_path).unwrap();other.create_page("Чужая глава",PageKind::Page,None).unwrap();
        crate::settings::with_test_file(td.path().join("settings.json"),||{
            let mut app=open(&path);send(&mut app,Message::TreeSelect(first));assert_eq!(app.project.as_ref().unwrap().page_id,first);
            let mut tree=Tree::empty();app.settings.dark=true;set_dark_mode(true);
            // Set up a real pending manuscript edit; the export must not save
            // it until the separate explicit Save button is clicked.
            app.editor.insert_text("Новое авторское слово ");app.note_editor_edit(Instant::now());
            menu(&mut app,&mut tree,ManuscriptFormat::Txt);capture(&app,&mut tree,Some("txt-dirty-dark"));
            assert_eq!(db.get_page(first).unwrap().unwrap(),original_first);
            let scopes=&app.manuscript_export.dialog.as_ref().unwrap().scopes;
            assert!(scopes.iter().any(|s|s.scope==PublicationScope::All));
            assert!(scopes.iter().any(|s|s.scope==PublicationScope::Chapter(first)));assert!(scopes.iter().any(|s|s.scope==PublicationScope::Folder(folder)));
            assert!(!scopes.iter().any(|s|matches!(s.scope,PublicationScope::Chapter(id)if id==board_space||id==map_file)));
            let save_button=label(&app,&mut tree,"Сохранить .txt…").center();
            assert!(!press(&app,&mut tree,save_button).iter().any(|m|matches!(m,Message::ManuscriptExport(Action::Continue(_)))));
            let m=click_label(&mut app,&mut tree,"Сохранить изменения",|m|matches!(m,Message::ManuscriptExport(Action::SaveCurrent(_))));send(&mut app,m);
            assert!(!app.publication_dirty());assert!(db.get_page(first).unwrap().unwrap().content.contains("Новое авторское слово"));
            choose_scope(&mut app,&mut tree,PublicationScope::Chapter(first));capture(&app,&mut tree,Some("txt-chapter-dark"));
            let count=app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();
            let after_explicit_save=db.list_pages().unwrap();
            let req1=pick(&mut app,&mut tree,ManuscriptFormat::Txt);file_callback(&mut app,req1,None);assert!(app.manuscript_export.open());
            let req2=pick(&mut app,&mut tree,ManuscriptFormat::Txt);assert_ne!(req1,req2);
            let late=td.path().join("старый.txt");file_callback(&mut app,req1,Some(late.clone()));assert!(!late.exists());
            let existing=td.path().join("существует.txt");std::fs::write(&existing,b"keep").unwrap();file_callback(&mut app,req2,Some(existing.clone()));assert_eq!(std::fs::read(&existing).unwrap(),b"keep");
            let req3=pick(&mut app,&mut tree,ManuscriptFormat::Txt);let wrong=td.path().join("неправильный.json");file_callback(&mut app,req3,Some(wrong.clone()));assert!(!wrong.exists());
            let dir=td.path().join("каталог.txt");std::fs::create_dir(&dir).unwrap();
            let req4=pick(&mut app,&mut tree,ManuscriptFormat::Txt);file_callback(&mut app,req4,Some(dir.clone()));assert!(dir.is_dir());
            #[cfg(unix)]{
                let link=td.path().join("ссылка.txt");std::os::unix::fs::symlink(&existing,&link).unwrap();
                let req=pick(&mut app,&mut tree,ManuscriptFormat::Txt);file_callback(&mut app,req,Some(link.clone()));
                assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());assert_eq!(std::fs::read(&existing).unwrap(),b"keep");
            }
            let req5=pick(&mut app,&mut tree,ManuscriptFormat::Txt);let txt=td.path().join("глава.txt");file_callback(&mut app,req5,Some(txt.clone()));assert!(!app.manuscript_export.open());
            let exported=std::fs::read(&txt).unwrap();let expected=render_manuscript(&PublicationSnapshot::read(&db,PublicationScope::Chapter(first)).unwrap(),ManuscriptFormat::Txt).unwrap();assert_eq!(exported,expected);
            let text=String::from_utf8(exported).unwrap();assert!(text.contains("Новое авторское слово")&&text.contains("Первый уникальный текст")&&text.contains("Первый пункт")&&!text.contains("Второй уникальный текст"));
            assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),count);
            // Markdown exports the selected folder including nested chapters,
            // not the current editor tab or unrelated top-level page.
            app.settings.dark=false;set_dark_mode(false);
            menu(&mut app,&mut tree,ManuscriptFormat::Markdown);choose_scope(&mut app,&mut tree,PublicationScope::Folder(folder));
            capture(&app,&mut tree,Some("md-folder-light"));
            let req=pick(&mut app,&mut tree,ManuscriptFormat::Markdown);let md=td.path().join("Архив.md");file_callback(&mut app,req,Some(md.clone()));
            let text=std::fs::read_to_string(&md).unwrap();assert!(text.contains("Вторая глава")&&text.contains("Третья глава")&&text.contains("Ячейка А")&&text.contains("Изображение")&&!text.contains("Первый уникальный текст")&&!text.contains("Последний уникальный текст"));
            assert_eq!(std::fs::read(&md).unwrap(),render_manuscript(&PublicationSnapshot::read(&db,PublicationScope::Folder(folder)).unwrap(),ManuscriptFormat::Markdown).unwrap());
            // HTML all, no extension supplied, native Save callback appends it.
            menu(&mut app,&mut tree,ManuscriptFormat::Html);capture(&app,&mut tree,Some("html-all-light"));
            let req=pick(&mut app,&mut tree,ManuscriptFormat::Html);let without=td.path().join("Рукопись целиком");file_callback(&mut app,req,Some(without.clone()));assert!(!without.exists());
            let html=without.with_extension("html");let text=std::fs::read_to_string(&html).unwrap();
            assert!(text.contains("<html")&&text.contains("Первый уникальный текст")&&text.contains("Второй уникальный текст")&&text.contains("Третий уникальный текст")&&text.contains("Последний уникальный текст"));
            assert!(!text.contains("Секретная карта")&&!text.contains("Секретная карточка")&&!text.contains("ww:")&&!text.contains("writerworld-image://"));
            assert_eq!(std::fs::read(&html).unwrap(),render_manuscript(&PublicationSnapshot::read(&db,PublicationScope::All).unwrap(),ManuscriptFormat::Html).unwrap());
            assert_eq!(db.list_pages().unwrap(),after_explicit_save);
            assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),count);
            // Empty folder is a valid scope choice, but must report that no
            // chapters exist instead of emitting an empty export file.
            menu(&mut app,&mut tree,ManuscriptFormat::Txt);choose_scope(&mut app,&mut tree,PublicationScope::Folder(empty_folder));
            let m=click_label(&mut app,&mut tree,"Сохранить .txt…",|m|matches!(m,Message::ManuscriptExport(Action::Continue(_))));send(&mut app,m);
            let d=app.manuscript_export.dialog.as_ref().unwrap();assert!(d.picking.is_none()&&d.status.contains("нет текстовых глав"));
            capture(&app,&mut tree,Some("empty-folder-light"));
            let m=click_label(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::ManuscriptExport(Action::Cancel(_))));send(&mut app,m);
            // External mutation while a native destination chooser is open
            // invalidates its immutable snapshot, no write or implicit save.
            menu(&mut app,&mut tree,ManuscriptFormat::Txt);let req=pick(&mut app,&mut tree,ManuscriptFormat::Txt);
            db.update_page(nested,&PagePatch{content:Some("<p>Внешнее изменение</p>".into()),..Default::default()}).unwrap();
            let stale=td.path().join("устаревший.txt");file_callback(&mut app,req,Some(stale.clone()));assert!(!stale.exists());assert!(app.manuscript_export.dialog.as_ref().unwrap().status.contains("изменилась"));
            let cancel=click_label(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::ManuscriptExport(Action::Cancel(_))));send(&mut app,cancel);assert!(!app.manuscript_export.open());
            db.update_page(nested,&PagePatch{content:Some(original_nested.content.clone()),..Default::default()}).unwrap();
            // Cancel/reopen/project change never satisfies the old file
            // callback even when it arrives after another project is active.
            menu(&mut app,&mut tree,ManuscriptFormat::Html);let req=pick(&mut app,&mut tree,ManuscriptFormat::Html);
            app.settings.recent.push(other_path.to_string_lossy().to_string());
            send(&mut app,Message::OpenRecent(other_path.clone()));assert!(!app.manuscript_export.open(),"project switch status: {}",app.status);assert_eq!(app.project.as_ref().unwrap().db.path(),other_path);
            let stale=td.path().join("чужой.html");file_callback(&mut app,req,Some(stale.clone()));assert!(!stale.exists());
            assert_eq!(db.list_board_cards(board).unwrap(),original_cards);assert_eq!(db.get_page(map_file).unwrap().unwrap(),original_map);
            assert_eq!(db.get_page(nested).unwrap().unwrap().content,original_nested.content);
            let reopened=ProjectDatabase::open(&path).unwrap();assert!(reopened.get_page(first).unwrap().unwrap().content.contains("Новое авторское слово"));
        });
    }
}
