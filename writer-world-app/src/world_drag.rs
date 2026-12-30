//! Pointer-driven World references. Source press is resolved from the actual
//! card hitbox, not the last hover event. Only the active canvas can commit.
use super::*;
use iced::advanced::{layout, overlay, renderer, widget::{self, tree, Tree}, Clipboard, Layout, Shell, Widget};

#[derive(Debug, Clone, Copy)]
pub(super) enum DropPoint {
    Editor { page: usize, x: f32, y: f32 },
    Board { x: f64, y: f64 },
    Map { x: f64, y: f64 },
}
#[derive(Clone, Copy)]
pub(super) enum Target {
    Editor { page_width: f32, page_height: f32, pages: usize },
    Board { zoom: f32, offset: (f32,f32), guide: bool, file_scope: Option<FileScope> },
    Map { zoom: f32, offset: (f32,f32) },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FileScope { pub epoch:u64, pub space:i64, pub board:i64 }
enum Origin {
    Editor(EditorPickContext),
    Board { space: i64, board: i64 },
    Map(MapWorkspaceTarget),
}
pub(super) struct Gesture {
    pub request: u64,
    pub title: String,
    pub kind: String,
    object: WorldObject,
    category: Category,
    epoch: u64,
    origin: Point,
    view: Origin,
}
impl Gesture {
    pub(super) fn travelled(&self,p:(f32,f32))->bool {
        (p.0-self.origin.x).abs()+(p.1-self.origin.y).abs()>8.0
    }
    pub(super) fn same_view(&self,app:&App)->bool {
        if app.image_project_epoch!=self.epoch { return false; }
        match &self.view {
            Origin::Editor(o)=>app.active_tab()==TabKind::Editor
                && app.project.as_ref().is_some_and(|p|p.page_id==o.page_id)
                && app.editor.document_instance()==o.instance && app.editor.document_revision()==o.revision,
            Origin::Board{space,..}=>app.active_tab()==TabKind::Board && app.active_space==Some(*space),
            Origin::Map(target)=>app.active_tab()==TabKind::Map && app.current_map_target().as_ref()==Some(target),
        }
    }
}

impl Target {
    fn point(self,local:Point,width:f32)->Option<DropPoint> {
        if !local.x.is_finite() || !local.y.is_finite() { return None; }
        match self {
            Self::Editor{page_width,page_height,pages}=>{
                if local.y<PAGE_TOP_GAP {return None;}
                let (s,left)=page_geometry(width,page_width);
                let stride=page_height*s+SCREEN_GAP;
                let doc_y=local.y-PAGE_TOP_GAP;
                let page=(doc_y/stride).floor() as usize;
                let x=(local.x-left)/s;
                let y=(doc_y-page as f32*stride)/s;
                (page<pages && x.is_finite() && y.is_finite() && (0.0..=page_width).contains(&x)
                    && (0.0..=page_height).contains(&y)).then_some(DropPoint::Editor{page,x,y})
            }
            Self::Board{zoom,offset,..}=>{
                let p=graph_screen_to_model(local,zoom,offset);
                (p.x.is_finite()&&p.y.is_finite()).then_some(DropPoint::Board{x:p.x as f64,y:p.y as f64})
            }
            Self::Map{zoom,offset}=>{
                let p=Point::new((local.x-offset.0)/zoom,(local.y-offset.1)/zoom);
                (p.x.is_finite()&&p.y.is_finite()).then_some(DropPoint::Map{x:p.x as f64,y:p.y as f64})
            }
        }
    }
}
#[derive(Clone, Copy)]
enum Role { Source { id:i64, epoch:u64 }, Target { request:u64, target:Target } }
struct PointerWidget<'a> {
    content:Element<'a,Message>, role:Role,
}
pub(super) fn target<'a>(content:Element<'a,Message>,gesture:Option<&Gesture>,target:Target)->Element<'a,Message>{
    // Keep an identical wrapper tree while idle and dragging, so a press
    // does not reset scrollbars, button state or canvas captures.
    Element::new(PointerWidget{content,role:Role::Target{request:gesture.map_or(0,|g|g.request),target}})
}
impl Widget<Message,Theme,Renderer> for PointerWidget<'_> {
    fn children(&self)->Vec<Tree>{vec![Tree::new(self.content.as_widget())]}
    fn diff(&self,tree:&mut Tree){tree.diff_children(&[self.content.as_widget()]);}
    fn size(&self)->Size<Length>{self.content.as_widget().size()}
    fn size_hint(&self)->Size<Length>{self.content.as_widget().size_hint()}
    fn layout(&self,tree:&mut Tree,renderer:&Renderer,limits:&layout::Limits)->layout::Node{
        self.content.as_widget().layout(&mut tree.children[0],renderer,limits)
    }
    fn draw(&self,tree:&Tree,r:&mut Renderer,t:&Theme,s:&renderer::Style,l:Layout<'_>,c:mouse::Cursor,v:&Rectangle){
        self.content.as_widget().draw(&tree.children[0],r,t,s,l,c,v);
    }
    fn operate(&self,tree:&mut Tree,l:Layout<'_>,r:&Renderer,o:&mut dyn widget::Operation){
        self.content.as_widget().operate(&mut tree.children[0],l,r,o);
    }
    fn mouse_interaction(&self,tree:&Tree,l:Layout<'_>,c:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{
        if let Role::Target{request,target}=self.role {
            if request!=0 && c.is_over(l.bounds()) && c.is_over(*v) {
                if matches!(target,Target::Board{guide:false,..}) {
                    let child=self.content.as_widget().mouse_interaction(&tree.children[0],l,c,v,r);
                    if matches!(child,mouse::Interaction::Copy|mouse::Interaction::NotAllowed){return child;}
                }
                return mouse::Interaction::Copy;
            }
        }
        self.content.as_widget().mouse_interaction(&tree.children[0],l,c,v,r)
    }
    fn overlay<'b>(&'b mut self,tree:&'b mut Tree,l:Layout<'_>,r:&Renderer,translation:iced::Vector)
        ->Option<overlay::Element<'b,Message,Theme,Renderer>>{
        self.content.as_widget_mut().overlay(&mut tree.children[0],l,r,translation)
    }
    fn on_event(&mut self,tree:&mut Tree,e:Event,l:Layout<'_>,c:mouse::Cursor,r:&Renderer,
        clip:&mut dyn Clipboard,shell:&mut Shell<'_,Message>,v:&Rectangle)->event::Status{
        let inside=c.is_over(*v)&&c.is_over(l.bounds());
        // Route only a real release in the active, visible drawing area.
        if let Role::Target{request,target}=&self.role {
            if inside {
                if let (Target::Board { file_scope:Some(scope), .. }, Event::Window(iced::window::Event::FileDropped(path)))=(target,&e) {
                    if let Some(DropPoint::Board{x,y})=c.position_in(l.bounds()).and_then(|p|target.point(p,l.bounds().width)) {
                        shell.publish(Message::BoardTextFileDropped{scope:*scope,path:path.clone(),x,y});
                        return event::Status::Captured;
                    }
                }
            }
            if *request!=0 && inside && matches!(&e,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))) {
                let on_guide_button=matches!(target,Target::Board{guide:true,..})
                    && self.content.as_widget().mouse_interaction(&tree.children[0],l,c,v,r)==mouse::Interaction::Pointer;
                if !on_guide_button {
                    if let Some(at)=c.position_in(l.bounds()).and_then(|p|target.point(p,l.bounds().width)) {
                        shell.publish(Message::WorldDragDrop{request:*request,at});
                    }
                }
                return event::Status::Captured;
            }
        }
        let start=match self.role {
            Role::Source{id,epoch} if inside && matches!(&e,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)))=>
                c.position().map(|origin|Message::WorldDragStart{object_id:id,epoch,origin}),
            _=>None,
        };
        let status=self.content.as_widget_mut().on_event(&mut tree.children[0],e,l,c,r,clip,shell,v);
        if let Some(start)=start {
            // The button may consume the press; still start the gesture from
            // this card, while its ordinary release-to-select remains intact.
            shell.publish(start);
            return event::Status::Captured;
        }
        status
    }
}

impl App {
    pub(super) fn world_drag_source<'a>(&self,object:&WorldObject,card:Element<'a,Message>)->Element<'a,Message>{
        let content=mouse_area(card).on_right_press(Message::CtxOpen(CtxMenu::Object(object.id))).into();
        Element::new(PointerWidget{content,role:Role::Source{id:object.id,epoch:self.image_project_epoch}})
    }
    fn world_drag_blocked(&self)->bool {
        self.ctx.is_some() || self.menu_open.is_some() || self.tab_overflow.is_some()
            || self.font_grid_open || self.color_window || self.map_studio.brush_palette_open
            || self.board_cable_menu.is_some()
            || [FloatKind::Publication,FloatKind::MapRemoval,FloatKind::Shortcuts,FloatKind::InlineName,FloatKind::BoardRename,
                FloatKind::Object,FloatKind::Table,FloatKind::Link,FloatKind::Format,FloatKind::Creation,
                FloatKind::TreeDelete,FloatKind::BoardCard,FloatKind::BoardEdge,FloatKind::BoardDialogue,
                FloatKind::BoardVars,FloatKind::BoardReport].iter().any(|k|self.float_kind_open(*k))
    }
    pub(super) fn board_file_drop_scope(&self)->Option<FileScope>{
        if self.active_tab()!=TabKind::Board || self.board_preview.is_some(){return None;}
        let space=self.active_space?;
        let project=self.project.as_ref()?;
        let page=project.db.get_page(space).ok()??;
        if page.node_type!="page"{return None;}
        let board=page.content.strip_prefix(SPACE_MARK)?.parse().ok()?;
        Some(FileScope{epoch:self.image_project_epoch,space,board})
    }
    pub(super) fn drop_board_text_file(&mut self,scope:FileScope,path:PathBuf,x:f64,y:f64){
        if self.board_file_drop_scope()!=Some(scope) || self.world_drag_blocked()
            || self.drag.is_some() || self.port_from.is_some() || self.ink.has_pending()
            || !x.is_finite() || !y.is_finite() {return;}
        self.board_ux.document_drop_request=self.board_ux.document_drop_request.wrapping_add(1).max(1);
        self.board_ux.document_drop_error_scope=None;
        if self.graph_cards.iter().any(|c|node_contains(c,Point::new(x as f32,y as f32))){
            self.status="Перетащите документ на свободное место доски.".into();
            self.board_ux.document_drop_error_scope=Some(scope);return;
        }
        let result=read_board_text(&path).and_then(|(title,text)|{
            let project=self.project.as_ref().ok_or_else(||"Проект закрыт".to_string())?;
            project.db.create_page_card_from_text_verified(scope.space,scope.board,&title,&text,x,y).map_err(|e|e.to_string())
        });
        match result {
            Ok(id)=>{self.load_graph();self.selected=Some(id);self.board_multi.clear();self.selected_edge=None;self.status="Текст импортирован в карточку «Страница».".into();}
            Err(e)=>{
                self.status=format!("Не удалось импортировать документ: {e}");
                self.board_ux.document_drop_error_scope=Some(scope);
            },
        }
    }
    /// Only the exact current board attempt owns this transient error.
    pub(super) fn board_document_drop_notice(&self)->Option<(FileScope,&str)>{
        if !(self.status.starts_with("Не удалось импортировать документ:") ||
            self.status=="Перетащите документ на свободное место доски.") {return None;}
        let scope=self.board_ux.document_drop_error_scope?;
        (self.board_file_drop_scope()==Some(scope)).then_some((scope,self.status.as_str()))
    }
    pub(super) fn start_world_drag(&mut self,object_id:i64,epoch:u64,origin:Point){
        self.world_drag=None;
        self.drag_page=None;self.drag_link=None;self.hover_item=None;self.hover_page=None;self.link_hover=None;
        if epoch!=self.image_project_epoch || self.world_drag_blocked() || self.ink.has_pending() { return; }
        // Detached panels in different native windows do not share pointer
        // coordinates; do not guess a cross-window drop target.
        if self.detached_kinds.contains(&PaneKind::World) || self.detached_kinds.contains(&PaneKind::Editor) {return;}
        let Some(project)=&self.project else{return};
        let Ok(Some(object))=project.db.get_world_object(object_id) else{return};
        let Ok(categories)=project.db.list_categories() else{return};
        let Some(category)=categories.into_iter().find(|c|c.id==object.category_id) else{return};
        let kind=world_category_card_type(&category.name).to_owned();
        let view=match self.active_tab(){
            TabKind::Editor=>{
                if self.ink.mode() || self.page_conflict_needed || self.page_recovery_needed {return;}
                let Some(context)=self.editor_pick_context() else{return};
                Origin::Editor(context)
            }
            TabKind::Board=>{
                if self.board_preview.is_some() || self.drag.is_some() || self.port_from.is_some(){return;}
                let Some(space)=self.active_space else{return};
                let Ok(Some(page))=project.db.get_page(space) else{return};
                let Some(board)=page.content.strip_prefix(SPACE_MARK).and_then(|v|v.parse::<i64>().ok()) else{return};
                if page.node_type!="page" {return;}
                Origin::Board{space,board}
            }
            TabKind::Map=>{
                if self.map_drag.is_some() || self.pending_map_stroke.is_some() || !self.map_drawing_points.is_empty()
                    || self.map_studio.renaming.is_some() || self.map_studio.read_error.is_some(){return;}
                let Some(context)=self.current_map_target() else{return};
                Origin::Map(context)
            }
        };
        self.next_world_drag=self.next_world_drag.wrapping_add(1).max(1);
        self.world_drag=Some(Gesture{request:self.next_world_drag,title:object.name.clone(),kind,object,category,epoch,origin,view});
        self.cursor_pos=(origin.x,origin.y);
    }
    pub(super) fn finish_world_drop(&mut self,request:u64,at:DropPoint){
        if !self.world_drag.as_ref().is_some_and(|g|g.request==request){return;}
        let g=self.world_drag.take().unwrap();
        if !g.same_view(self) || !g.travelled(self.cursor_pos) || self.world_drag_blocked(){return;}
        // A gesture carries the exact object/category at press, not new data
        // fetched when the pointer is released. Reject stale source before
        // saving any unrelated map draft or mutating the destination.
        let source_current=self.project.as_ref().is_some_and(|project|{
            matches!(project.db.get_world_object(g.object.id),Ok(Some(current)) if current==g.object)
                && project.db.list_categories().is_ok_and(|cats|cats.iter().any(|c|c==&g.category))
        });
        if !source_current {
            self.status="Объект или категория изменились. Повторите перетаскивание.".into();return;
        }
        if matches!(&g.view,Origin::Map(_)) && !self.rename_selected_map_connection(){return;}
        let Some(project)=&self.project else{return};
        let object=g.object;
        let category=g.category;
        let kind=world_category_card_type(&category.name);
        match (g.view,at){
            (Origin::Editor(origin),DropPoint::Editor{page,x,y})=>{
                if self.editor_pick_context()!=Some(origin) || self.ink.mode() || self.page_recovery_needed || self.page_conflict_needed {return;}
                // Do not turn table cells/margins into an unrelated paragraph link.
                if self.layout.visual_cell_at(self.editor.document(),&measurer(),page,x,y).is_some(){return;}
                let Some(caret)=self.layout.visual_position_at(self.editor.document(),&measurer(),page,x,y) else{return};
                if self.editor.inside_link(caret.position){
                    self.status="Нельзя вставить ссылку внутрь другой ссылки".into();return;
                }
                self.editor.set_visual_cursor(caret,false);
                let url=format!("writerworld-world://{}",object.id);
                let color=self.link_color(&url);
                self.editor.insert_link(&url,&object.name);
                if let Some(color)=color {self.editor.color_last_link(object.name.chars().count(),color);}
                self.goal_x=None;self.link_hover=None;
                self.status=format!("Вставлена ссылка: {}",object.name);
            }
            (Origin::Board{space,board},DropPoint::Board{x,y})=>{
                if self.board_preview.is_some() || self.drag.is_some() || self.port_from.is_some(){return;}
                let point=Point::new(x as f32,y as f32);
                if let Some(expected)=self.graph_cards.iter().rev().find(|c|node_contains(c,point)).cloned(){
                    let Some(target)=board_cards::hit_world_field(&expected,point) else{
                        self.status="Перетащите объект в поле карточки или на свободное место.".into();return;
                    };
                    if !target.accepts(&expected.card_type,kind) {
                        self.status=format!("Этот объект не подходит для поля «{}».",target.label());return;
                    }
                    let fields=match writer_world_core::board_fields::BoardFields::read(&expected.extra_json) {
                        Ok(fields)=>fields,Err(e)=>{self.status=format!("Не удалось заполнить поле: {e}");return;}
                    };
                    let choice=board_field_ui::Choice{object,category:category.name.clone(),kind};
                    if fields.target_is_occupied(target) {
                        self.begin_board_field_picker(expected,target,Some(choice));
                    }else{
                        let _=self.copy_board_field(space,&expected,target,choice,false);
                    }
                    return;
                }
                let (kind,content,extra)=world_mirror_fields(&object,&category.name,None);
                match project.db.create_world_linked_card_verified(space,board,&object,&category.name,kind,x,y,&content,&extra){
                    Ok(id)=>{
                        self.load_graph();self.selected=Some(id);self.board_multi.clear();self.selected_edge=None;
                        self.status=format!("На доску добавлена связанная карточка: {}",object.name);
                    }
                    Err(error)=>self.status=format!("Не удалось создать связанную карточку: {error}"),
                }
            }
            (Origin::Map(target),DropPoint::Map{x,y})=>{
                if self.current_map_target().as_ref()!=Some(&target) || self.map_drag.is_some()
                    || self.map_studio.renaming.is_some() || !self.map_drawing_points.is_empty(){return;}
                if !writer_world_core::map_model::MARKER_KINDS.iter().any(|(_,k)|*k==kind) {
                    self.status="Для этой категории нет типа метки карты. Используйте доску или редактор.".into();return;
                }
                if !self.map_mutation_allowed(){return;}
                let before=self.map.markers.len();
                let Some(id)=self.map.add_world_marker(&object.name,kind,x,y,object.id) else{return};
                if !self.save_map(){self.map.markers.truncate(before);return;}
                self.refresh_map_world_object_names();self.map_context_select(id);
                self.status=format!("На карту добавлена связанная метка: {}",object.name);
            }
            _=>{}
        }
    }
}

fn read_board_text(path:&std::path::Path)->Result<(String,String),String>{
    use std::{fs,io::Read};
    use writer_world_core::board_fields::{decode_page_text,MAX_TEXT_BYTES};
    let ext=path.extension().and_then(|s|s.to_str()).unwrap_or_default();
    if !ext.eq_ignore_ascii_case("txt")&&!ext.eq_ignore_ascii_case("md"){return Err("Поддерживаются текстовые файлы .txt и .md".into());}
    let max=MAX_TEXT_BYTES+3;
    let metadata=fs::symlink_metadata(path).map_err(|e|e.to_string())?;
    if !metadata.file_type().is_file(){return Err("Файл не является обычным текстовым документом".into());}
    if metadata.len()>max as u64{return Err("Размер документа превышает 256 КиБ".into());}
    let file=fs::File::open(path).map_err(|e|e.to_string())?;
    let metadata=file.metadata().map_err(|e|e.to_string())?;
    if !metadata.is_file(){return Err("Некорректный текстовый документ".into());}
    if metadata.len()>max as u64{return Err("Размер документа превышает 256 КиБ".into());}
    let mut bytes=Vec::with_capacity(metadata.len() as usize);
    file.take(max as u64+1).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    if bytes.strip_prefix(&[0xEF,0xBB,0xBF]).unwrap_or(&bytes).len()>MAX_TEXT_BYTES {
        return Err("Размер документа превышает 256 КиБ".into());
    }
    let text=decode_page_text(&bytes).map_err(|e|e.to_string())?;
    let title=path.file_stem().and_then(|s|s.to_str()).map(str::trim).filter(|s|!s.is_empty()).unwrap_or("Страница").chars().take(240).collect();
    Ok((title,text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced_tiny_skia::graphics::text::Text as RenderedText;
    const SIZE:Size=Size::new(1920.,900.);
    fn send(app:&mut App,m:Message){let _=app.update(m);}
    fn software()->Renderer{Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)))}
    fn fixture()->(tempfile::TempDir,PathBuf,i64,i64,i64,Vec<(i64,i64,String,String)>) {
        let d=tempfile::tempdir().unwrap();
        let path=d.path().join("WorldDrag.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let page=db.create_page("Глава QA",PageKind::Page,None).unwrap();
        db.update_page(page,&PagePatch{content:Some((0..7).map(|i|format!("<p>Строка для QA {i}</p>")).collect::<String>()),..Default::default()}).unwrap();
        let space=db.create_space_file_verified(None).unwrap();
        let (map,_)=db.create_map_file_verified(None,None).unwrap();
        let categories=db.list_categories().unwrap();
        let mut objects=Vec::new();
        for (category,name,kind) in [("Персонажи","Ада QA","character"),("Локации","Порт QA","location"),("Предметы","Ключ QA","item"),("Организации","Орден QA","organization"),("События","Праздник QA","event"),("Крафты","Рецепт QA","craft"),("Своя категория","Заметка QA","note")]{
            let category=categories.iter().find(|c|c.name==category).map(|c|c.id).unwrap_or_else(||db.create_category(category).unwrap());
            let id=db.create_world_object(category,name).unwrap();
            db.update_world_object(id,&WorldObjectPatch{short_description:Some("Описание QA".into()),..Default::default()}).unwrap();
            objects.push((category,id,name.to_string(),kind.to_string()));
        }
        drop(db);(d,path,page,space,map,objects)
    }
    fn open(path:&PathBuf)->App{
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
        send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,SIZE.width,SIZE.height));
        app.settings.detached_panels.clear();app.settings.detached_group_open=false;app.settings.recent=vec![path.to_string_lossy().to_string()];
        send(&mut app,Message::OpenRecent(path.to_path_buf()));
        app.show_pages=true;app.show_world=true;app.settings.dark=false;set_dark_mode(false);
        app.world_w=480.;set_world_width(&mut app.panes,SIZE.width,480.);app.fix_pane_sizes(SIZE.width);
        app
    }
    fn render(app:&App,tree:&mut Tree,stage:Option<&str>)->Vec<(String,Rectangle)>{render_at_size(app,tree,SIZE,stage)}
    fn render_at_size(app:&App,tree:&mut Tree,size:Size,stage:Option<&str>)->Vec<(String,Rectangle)>{
        let el=app.main_view();tree.diff(el.as_widget());let mut r=software();
        let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let viewport=Rectangle::with_size(size);let theme=app.theme();let palette=theme.extended_palette();
        el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
        let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
        for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
            let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
            if let(Some(name),Some(bounds))=(name,t.visible_bounds()){labels.push((name,bounds*item.transformation()));}
        }}}
        if let (Some(stage),Some(dir))=(stage,std::env::var_os("WW_DND_FRAME_DIR")){
            let(w,h)=(size.width as u32,size.height as u32);let mut pic=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
            let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
            skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
            pic.save_png(PathBuf::from(dir).join(format!("{stage}.png"))).unwrap();
        }
        labels
    }
    fn label(app:&App,tree:&mut Tree,name:&str)->Rectangle{
        let ls=render(app,tree,None);
        ls.iter().rev().find(|(s,b)|s==name && b.x>=0.&&b.x+b.width<=SIZE.width&&b.y>=0.&&b.y+b.height<=SIZE.height)
            .unwrap_or_else(||panic!("no rendered label {name:?}: {ls:?}")).1
    }
    fn event(app:&mut App,tree:&mut Tree,at:Point,event:mouse::Event)->Vec<Message>{
        dispatch_event(app,tree,at,Event::Mouse(event))
    }
    fn dispatch_event(app:&mut App,tree:&mut Tree,at:Point,event:Event)->Vec<Message>{dispatch_event_at_size(app,tree,SIZE,at,event)}
    fn dispatch_event_at_size(app:&mut App,tree:&mut Tree,size:Size,at:Point,event:Event)->Vec<Message>{
        let mut el=app.main_view();tree.diff(el.as_widget());let r=software();let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let mut out=vec![];let mut sh=Shell::new(&mut out);let mut clip=iced::advanced::clipboard::Null;
        el.as_widget_mut().on_event(tree,event,Layout::new(&node),mouse::Cursor::Available(at),&r,&mut clip,&mut sh,&Rectangle::with_size(size));
        drop(sh);out
    }
    fn press(app:&mut App,tree:&mut Tree,at:Point,id:i64)->u64 {
        // Real UI dispatch, then runtime's global press subscriber.
        let msgs=event(app,tree,at,mouse::Event::ButtonPressed(mouse::Button::Left));
        assert!(msgs.iter().any(|m|matches!(m,Message::WorldDragStart{object_id,..}if *object_id==id)),"{msgs:?}");
        for m in msgs{send(app,m);}
        send(app,Message::PointerDown);
        app.world_drag.as_ref().unwrap().request
    }
    fn move_to(app:&mut App,tree:&mut Tree,at:Point){
        for m in event(app,tree,at,mouse::Event::CursorMoved{position:at}) {send(app,m);}
        send(app,Message::PointerMoved{window_id:app.main_window_id.unwrap(),x:at.x,y:at.y});
    }
    fn release(app:&mut App,tree:&mut Tree,at:Point,request:u64)->Option<DropPoint>{
        let msgs=event(app,tree,at,mouse::Event::ButtonReleased(mouse::Button::Left));
        let at=msgs.iter().find_map(|m|match m{Message::WorldDragDrop{request:r,at}if *r==request=>Some(*at),_=>None});
        for m in msgs{send(app,m);}
        send(app,Message::SplitEnd(app.main_window_id.unwrap()));
        // Runtime Task::done fallback after dispatch of widget release.
        send(app,Message::WorldDragCancel(request));
        assert!(app.world_drag.is_none());
        at
    }
    fn drag(app:&mut App,tree:&mut Tree,source:&str,id:i64,to:Point)->Option<DropPoint>{
        let left=SIZE.width-app.pane_width(PaneKind::World).unwrap_or(480.);
        let labels=render(app,tree,None);
        let from=labels.iter().find(|(t,b)|t==source && b.x>=left&&b.x+b.width<=SIZE.width&&b.y>=0.&&b.y+b.height<=SIZE.height)
            .unwrap_or_else(||panic!("World source label {source:?} not found in World pane: {labels:?}")).1.center();
        move_to(app,tree,from);
        let request=press(app,tree,from,id);move_to(app,tree,to);release(app,tree,to,request)
    }
    fn select(app:&mut App,cat:i64,grid:bool){
        send(app,Message::CategorySelect(cat));send(app,Message::SetWorldView(grid));
    }

    /// Re-shape the actual cached canvas primitive with its own rendered
    /// font, line height and alignment. Canvas text may have an unbounded
    /// layout box; the glyph extent, not that box, must fit in the artwork.
    fn board_caption_bounds(app:&App,tree:&mut Tree,authored:&str,localized_type:&str)->Vec<(String,Rectangle)>{
        use iced::advanced::graphics::text::Paragraph;
        use iced::advanced::text::{LineHeight,Paragraph as _,Text,Wrapping};
        let el=app.main_view();tree.diff(el.as_widget());let mut r=software();
        let n=el.as_widget().layout(tree,&r,&layout::Limits::new(SIZE,SIZE));let theme=app.theme();let palette=theme.extended_palette();
        el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&n),mouse::Cursor::Unavailable,&Rectangle::with_size(SIZE));
        let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
        for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
            let RenderedText::Cached{content,bounds,size,line_height,font,horizontal_alignment,vertical_alignment,shaping,..}=t else{continue;};
            if content!=authored&&content!=localized_type{continue;}
            if t.visible_bounds().is_none(){continue;}
            let measured=Paragraph::with_text(Text{content,bounds:Size::INFINITY,size:*size,line_height:LineHeight::Absolute(*line_height),font:*font,
                horizontal_alignment:*horizontal_alignment,vertical_alignment:*vertical_alignment,shaping:*shaping,wrapping:Wrapping::None}).min_bounds();
            let x=bounds.x-match horizontal_alignment{iced::alignment::Horizontal::Left=>0.,iced::alignment::Horizontal::Center=>measured.width/2.,iced::alignment::Horizontal::Right=>measured.width};
            let y=bounds.y-match vertical_alignment{iced::alignment::Vertical::Top=>0.,iced::alignment::Vertical::Center=>measured.height/2.,iced::alignment::Vertical::Bottom=>measured.height};
            let rect=Rectangle::new(Point::new(x,y),measured)*item.transformation();
            if rect.width>0.&&rect.height>0.&&rect.x.is_finite()&&rect.y.is_finite()&&rect.intersects(&layer.bounds){labels.push((content.clone(),rect));}
        }}}
        labels
    }
    fn assert_linked_caption(app:&App,tree:&mut Tree,card:&BoardCard,top_left:Point){
        // This is the locale-independent persisted type mapped to the
        // actual localized external kicker, not the author's custom name.
        let localized_type=match card.card_type.as_str(){
            "character"=>"Персонаж","location"=>"Локация","item"=>"Предмет","organization"=>"Организация",
            "event"=>"Событие","craft"=>"Крафт","note"=>"Заметка",other=>panic!("unexpected fixture card type {other}"),
        };
        let z=app.board_zoom;let size=card_size(card);
        let body=Rectangle::new(top_left,Size::new(size.width*z,size.height*z));
        let band=Rectangle::new(Point::new(body.x,body.y-board_cards::title_padding(z)),Size::new(body.width,board_cards::title_padding(z)));
        let labels=board_caption_bounds(app,tree,&card.title,localized_type);
        let inside=|r:Rectangle,area:Rectangle|r.x>=area.x-2.&&r.y>=area.y-2.&&r.x+r.width<=area.x+area.width+2.&&r.y+r.height<=area.y+area.height+2.;
        let names=labels.iter().filter(|(s,r)|s==&card.title&&inside(*r,body)).collect::<Vec<_>>();
        let kinds=labels.iter().filter(|(s,r)|s==localized_type&&inside(*r,band)&&r.y+r.height<=body.y+1.).collect::<Vec<_>>();
        eprintln!("linked caption {} at {z} {}: body={body:?}, authored={names:?}, type={kinds:?}",card.id,if app.settings.dark{"dark"}else{"light"});
        assert_eq!(names.len(),1,"expected one complete authored name inside actual card rectangle; labels={labels:?}, body={body:?}");
        assert_eq!(kinds.len(),1,"expected separate complete localized type over actual card rectangle; labels={labels:?}, band={band:?}");
        assert!(!labels.iter().any(|(s,r)|s==&card.title&&inside(*r,band)),"authored name must not be duplicated outside card");
        assert!(!labels.iter().any(|(s,r)|s==localized_type&&inside(*r,body)),"localized type must not be duplicated inside card");
    }

    #[test]
    fn actual_world_cards_drag_to_board_map_editor_and_reopen(){
        let(_dir,path,page,space,map,objects)=fixture();crate::settings::with_test_file(_dir.path().join("drag-settings.json"),||{let mut app=open(&path);let db=ProjectDatabase::open(&path).unwrap();
        let originals=objects.iter().map(|o|db.get_world_object(o.1).unwrap().unwrap()).collect::<Vec<_>>();
        let mut tree=Tree::new(app.main_view().as_widget());
        send(&mut app,Message::TreeSelect(space));assert_eq!(app.active_tab(),TabKind::Board);
        let board=app.project.as_ref().unwrap().db.get_default_board().unwrap().unwrap().id;
        assert!(app.graph_cards.is_empty());
        // Exercise the real viewport conversion while zoomed/panned.
        app.board_zoom=0.65;app.graph_offset=(25.,35.);
        let mut canvas_origin=None;
        // Both actual World modes and several category types. The first
        // drop targets the empty board, subsequent drops the actual canvas.
        for (index,(cat,id,name,kind)) in objects.iter().enumerate(){
            select(&mut app,*cat,index%2==0);
            let dest=Point::new(395.+(index%3) as f32*280.,205.+(index/3) as f32*185.);
            let Some(DropPoint::Board{x,y})=drag(&mut app,&mut tree,name,*id,dest) else{panic!("board drop absent {name}: {}",app.status);};
            let cards=db.list_board_cards(board).unwrap();
            let card=cards.last().unwrap();
            assert_eq!(cards.len(),index+1);assert_eq!((&card.title,&card.card_type),(name,kind));assert_eq!(card.linked_object_id,Some(*id));
            assert_eq!((card.x,card.y),(x,y));assert_eq!(card.linked_object_type,"world");
            // The release's exact stored model point is the artwork's
            // screen top-left. Recover the actual viewport origin from this
            // native drag, then check the two separately painted labels.
            let local=graph_model_to_screen(Point::new(x as f32,y as f32),app.board_zoom,app.graph_offset);
            let origin=Point::new(dest.x-local.x,dest.y-local.y);
            if let Some(previous)=canvas_origin{
                let previous:Point=previous;
                assert!((origin.x-previous.x).abs()<2.&&(origin.y-previous.y).abs()<2.,"board viewport shifted during drop");
            }
            canvas_origin=Some(origin);
            assert_linked_caption(&app,&mut tree,card,dest);
        }
        let board_before=db.list_board_cards(board).unwrap();
        // Verify the exact same persisted cards at ordinary zoom and in both
        // themes. Pan each target fully on-screen; this changes only camera
        // view, not any saved position or linked object.
        let origin=canvas_origin.expect("actual board viewport origin");
        let previous_zoom=app.board_zoom;let previous_offset=app.graph_offset;
        for (z,dark) in [(0.65,true),(1.,false),(1.,true)]{
            app.settings.dark=dark;set_dark_mode(dark);app.board_zoom=z;
            for card in &board_before{
                app.graph_offset=(100.-card.x as f32*z,150.-card.y as f32*z);
                let local=graph_model_to_screen(Point::new(card.x as f32,card.y as f32),z,app.graph_offset);
                let top_left=Point::new(origin.x+local.x,origin.y+local.y);
                assert_linked_caption(&app,&mut tree,card,top_left);
            }
            render(&app,&mut tree,Some(if z<1.{"world-linked-captions-overview-dark"}else if dark{"world-linked-captions-close-dark"}else{"world-linked-captions-close-light"}));
        }
        app.board_zoom=previous_zoom;app.graph_offset=previous_offset;app.settings.dark=false;set_dark_mode(false);
        assert_eq!(db.list_board_cards(board).unwrap(),board_before);
        render(&app,&mut tree,Some("world-linked-board"));
        send(&mut app,Message::TreeSelect(map));assert_eq!(app.active_tab(),TabKind::Map);
        for (index,(cat,id,name,kind)) in objects.iter().take(5).enumerate(){
            select(&mut app,*cat,index%2!=0);
            let dest=Point::new(430.+index as f32*90.,285.+index as f32*40.);
            let Some(DropPoint::Map{x,y})=drag(&mut app,&mut tree,name,*id,dest)else{panic!("map drop absent {name}: {}",app.status)};
            let marker=app.map.markers.last().unwrap();assert_eq!(marker.world_object_id,Some(*id));assert_eq!((&marker.title,&marker.kind),(name,kind));assert_eq!((marker.x,marker.y),(x,y));
            let painted=render(&app,&mut tree,None);
            let left=app.pane_width(PaneKind::Pages).unwrap_or(0.);let right=SIZE.width-app.pane_width(PaneKind::World).unwrap_or(480.);
            let (_,t)=painted.iter().find(|(t,b)|t==name&&b.x>left&&b.x<right&&b.x.is_finite()&&b.y.is_finite()).expect("placed marker label");
            let scale=app.map_zoom.clamp(0.6,1.6);
            assert!((t.x-dest.x-20.*scale).abs()<2. && (t.y-dest.y+7.*scale).abs()<2.,"map screen drop mismatch: pointer {dest:?}, label {t:?}");
        }
        render(&app,&mut tree,Some("world-linked-map"));
        let map_before=app.map.clone();
        let open_point=label(&app,&mut tree,"Открыть объект").center();
        let mut seen=false;
        for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)] {
            for m in event(&mut app,&mut tree,open_point,e) {
                if matches!(&m,Message::MapOpenWorldObject(id)if *id==objects[4].1){seen=true;}
                send(&mut app,m);
            }
        }
        assert!(seen && app.selected_object==Some(objects[4].1), "linked source open: seen={seen} selection={:?} status={}",app.selected_object,app.status);
        for (cat,id,name,_) in &objects[5..] {
            select(&mut app,*cat,false);
            assert!(matches!(drag(&mut app,&mut tree,name,*id,Point::new(500.,300.)),Some(DropPoint::Map{..})));
            assert_eq!(app.map,map_before,"unsupported category must not create location");
            assert!(app.status.contains("нет типа метки"));
        }
        send(&mut app,Message::TreeSelect(page));assert_eq!(app.active_tab(),TabKind::Editor);
        for (index,(cat,id,name,_)) in objects.iter().enumerate(){
            select(&mut app,*cat,index%2==0);
            // Canvas text proof exposes a finite painted origin but not a
            // finite text-box size in TinySkia. Use the actual line origin.
            let name_line=format!("Строка для QA {index}");
            let labels=render(&app,&mut tree,None);
            let (_,text)=labels.iter().find(|(t,b)|t==&name_line&&b.x.is_finite()&&b.y.is_finite()).expect("painted document line");
            let dest=Point::new(text.x+12.,text.y+5.);
            assert!(matches!(drag(&mut app,&mut tree,name,*id,dest),Some(DropPoint::Editor{..})));
            let html=app.editor.document().to_html();
            assert!(html.contains(&format!("writerworld-world://{id}")) && html.contains(name),"{html}");
        }
        let html=app.editor.document().to_html();
        let(cat,id,name,_)=&objects[0];select(&mut app,*cat,false);
        assert!(drag(&mut app,&mut tree,name,*id,Point::new(330.,350.)).is_none());
        assert_eq!(app.editor.document().to_html(),html,"gray area is not a sheet");
        assert!(app.save_project());
        render(&app,&mut tree,Some("world-linked-editor"));
        assert_eq!(db.get_page(page).unwrap().unwrap().content,html);
        assert_eq!(db.list_board_cards(board).unwrap(),board_before);
        assert_eq!(objects.iter().map(|o|db.get_world_object(o.1).unwrap().unwrap()).collect::<Vec<_>>(),originals);
        drop(app);
        let mut reopened=open(&path);send(&mut reopened,Message::TreeSelect(map));
        let mut persisted=reopened.map.clone();
        assert_eq!(persisted.markers.len(), map_before.markers.len());
        for (marker,expected) in persisted.markers.iter_mut().zip(&map_before.markers) {
            // Legacy JSON floating-point parser may round by one ULP.
            assert!((marker.x-expected.x).abs()<1e-10 && (marker.y-expected.y).abs()<1e-10);
            marker.x=expected.x;marker.y=expected.y;
        }
        assert_eq!(persisted,map_before);
        send(&mut reopened,Message::TreeSelect(space));assert_eq!(reopened.graph_cards,board_before);
        send(&mut reopened,Message::TreeSelect(page));assert_eq!(reopened.editor.document().to_html(),html);
        });
    }
    #[test]
    fn actual_world_drag_cancel_invalid_release_stale_project_and_repeat(){
        let(_dir,path,_page,space,_map,objects)=fixture();crate::settings::with_test_file(_dir.path().join("drag-settings.json"),||{let mut app=open(&path);let db=ProjectDatabase::open(&path).unwrap();
        send(&mut app,Message::TreeSelect(space));let board=app.project.as_ref().unwrap().db.get_default_board().unwrap().unwrap().id;
        let(cat,id,name,_)=&objects[0];select(&mut app,*cat,false);
        let mut tree=Tree::new(app.main_view().as_widget());
        let src=label(&app,&mut tree,name).center();move_to(&mut app,&mut tree,src);
        let r=press(&mut app,&mut tree,src,*id);let dst=Point::new(420.,220.);move_to(&mut app,&mut tree,dst);
        let win=app.main_window_id.unwrap();
        send(&mut app,Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None));
        assert!(release(&mut app,&mut tree,dst,r).is_none());
        assert!(db.list_board_cards(board).unwrap().is_empty());
        let src=label(&app,&mut tree,name).center();move_to(&mut app,&mut tree,src);let r=press(&mut app,&mut tree,src,*id);
        let outside=Point::new(10.,10.);move_to(&mut app,&mut tree,outside);assert!(release(&mut app,&mut tree,outside,r).is_none());
        assert!(db.list_board_cards(board).unwrap().is_empty());
        // A normal click still opens exactly the clicked World object.
        let src=label(&app,&mut tree,name).center();move_to(&mut app,&mut tree,src);
        let r=press(&mut app,&mut tree,src,*id);assert!(release(&mut app,&mut tree,src,r).is_none());
        assert!(app.object_window&&app.selected_object==Some(*id));
        send(&mut app,Message::ObjectWindowClose);
        let first=Point::new(430.,245.);
        let Some(DropPoint::Board{x,y})=drag(&mut app,&mut tree,name,*id,first) else{panic!("first linked drop absent")};
        let initial=db.list_board_cards(board).unwrap();
        assert_eq!(initial.len(),1);
        let card=&initial[0];
        let size=card_size(card);
        let zoom=app.board_zoom;
        // A linked character occupies a real rectangle. The right-hand body
        // area is not its portrait field and cannot become a second card.
        let local=Point::new(size.width*0.8,size.height*0.75);
        let model=Point::new(x as f32+local.x,y as f32+local.y);
        assert!(node_contains(card,model));
        assert_eq!(board_cards::hit_world_field(card,model),None);
        let body=Point::new(first.x+local.x*zoom,first.y+local.y*zoom);
        assert!(drag(&mut app,&mut tree,name,*id,body).is_some());
        assert_eq!(db.list_board_cards(board).unwrap(),initial);
        // The second drop is deliberately beyond the actual drawn right edge,
        // not an old fixed coordinate that happens to overlap enlarged cards.
        let blank=Point::new(first.x+size.width*zoom+45.,first.y+20.);
        let Some(DropPoint::Board{x,y})=drag(&mut app,&mut tree,name,*id,blank) else{panic!("second linked drop absent")};
        assert!(!node_contains(card,Point::new(x as f32,y as f32)));
        assert_eq!(db.list_board_cards(board).unwrap().len(),2);
        // Both drops reference the same source; no duplicate World object.
        assert_eq!(db.list_world_objects(*cat).unwrap().len(),1);
        let src=label(&app,&mut tree,name).center();move_to(&mut app,&mut tree,src);let r=press(&mut app,&mut tree,src,*id);
        let(_other,path2,_p2,space2,_m2,objects2)=fixture();assert_eq!(objects2[0].1,*id);
        app.open_path(path2.clone());send(&mut app,Message::TreeSelect(space2));
        let board2=app.project.as_ref().unwrap().db.get_default_board().unwrap().unwrap().id;
        send(&mut app,Message::WorldDragDrop{request:r,at:DropPoint::Board{x:1.,y:1.}});
        let db2=ProjectDatabase::open(&path2).unwrap();
        assert!(db2.list_board_cards(board2).unwrap().is_empty());assert_eq!(db.list_board_cards(board).unwrap().len(),2);
        });
    }
    #[test]
    fn actual_document_drop_errors_readable_and_recoverable(){
        use writer_world_core::board_fields::BoardFields;
        let(dir,path,page,space,_map,_objects)=fixture();
        crate::settings::with_test_file(dir.path().join("document-drop-settings.json"),||{
            let mut app=open(&path);let db=ProjectDatabase::open(&path).unwrap();
            let size=Size::new(1500.,800.);let win=app.main_window_id.unwrap();
            send(&mut app,Message::WindowResized(win,size.width,size.height));
            send(&mut app,Message::Tool(Tool::SetDark));
            send(&mut app,Message::TreeSelect(space));
            app.board_zoom=1.;app.graph_offset=(0.,0.);
            let scope=app.board_file_drop_scope().unwrap();
            let saved_page=db.get_page(page).unwrap().unwrap();
            let saved_space=db.get_page(space).unwrap().unwrap();
            let mut tree=Tree::empty();
            let valid=dir.path().join("Письмо героя.txt");
            let document=(0..35).map(|i|format!("Строка {i}: древний свиток — письмо героя.    ")).collect::<Vec<_>>().join("\n")+"\n\n";
            std::fs::write(&valid,&document).unwrap();
            let drop_file=|app:&mut App,tree:&mut Tree,point:Point,file:&PathBuf|{
                let messages=dispatch_event_at_size(app,tree,size,point,Event::Window(iced::window::Event::FileDropped(file.clone())));
                assert!(messages.iter().any(|m|matches!(m,Message::BoardTextFileDropped{scope:s,..}if *s==scope)),"actual file drop missing: {messages:?}");
                for m in messages{send(app,m);}
            };
            let invalid=dir.path().join("huge.md");std::fs::write(&invalid,vec![65;writer_world_core::board_fields::MAX_TEXT_BYTES+4]).unwrap();
            drop_file(&mut app,&mut tree,Point::new(500.,200.),&valid);
            let cards=db.list_board_cards(scope.board).unwrap();
            assert_eq!(cards.len(),1);assert_eq!(cards[0].card_type,"page");
            assert_eq!(cards[0].content,document);assert_eq!(BoardFields::read(&cards[0].extra_json).unwrap().page_text.as_deref(),Some(document.as_str()));
            drop_file(&mut app,&mut tree,Point::new(950.,470.),&invalid);
            let notice=app.status.clone();
            assert!(notice.contains("256 КиБ"),"actual oversized drop must be rejected: {notice}");
            assert_eq!(db.list_board_cards(scope.board).unwrap(),cards);
            assert_eq!(db.get_page(page).unwrap().unwrap(),saved_page);
            assert_eq!(db.get_page(space).unwrap().unwrap(),saved_space);
            let labels=render_at_size(&app,&mut tree,size,Some("document-drop-size-error"));
            assert!(labels.iter().any(|(s,b)|s==&notice&&b.x>=0.&&b.x+b.width<=size.width&&b.y>=0.&&b.y+b.height<=size.height),
                "complete message must be shown as readable document import error, not truncated to footer: {:?}",labels.iter().filter(|(s,_)|s.contains("Не удалось импортировать")).collect::<Vec<_>>());
            assert!(labels.iter().any(|(s,_)|s=="Закрыть"),"a visible dismiss button is required without permanent clutter");
            let click=|app:&mut App,tree:&mut Tree,point:Point,predicate:&dyn Fn(&Message)->bool|{
                let mut selected=None;
                for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(e)){
                        if predicate(&m){selected=Some(m.clone());}
                        send(app,m);
                    }
                }
                send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                selected.expect("actual visible button click")
            };
            let button=|app:&App,tree:&mut Tree,label:&str|{
                render_at_size(app,tree,size,None).into_iter().rev()
                    .find(|(s,b)|s==label&&b.x>=0.&&b.y>=0.&&b.x+b.width<=size.width&&b.y+b.height<=size.height)
                    .unwrap_or_else(||panic!("actual button not found: {label}")).1.center()
            };
            let label_check=|app:&App,tree:&mut Tree,expected:&str,frame:&str|{
                assert!(app.status.contains(expected),"unexpected status: {}",app.status);
                let labels=render_at_size(app,tree,size,Some(frame));
                assert!(labels.iter().any(|(s,b)|s==&app.status&&b.x>=0.&&b.x+b.width<=size.width&&b.y>=0.&&b.y+b.height<=size.height));
                assert!(labels.iter().any(|(s,_)|s=="Закрыть"));
            };
            let dismissal=|app:&mut App,tree:&mut Tree|{
                let point=button(app,tree,"Закрыть");
                click(app,tree,point,&|m|matches!(m,Message::DismissDocumentDropNotice{..}))
            };
            let stale=dismissal(&mut app,&mut tree);
            assert!(app.board_document_drop_notice().is_none());assert!(app.status.is_empty());
            render_at_size(&app,&mut tree,size,Some("document-drop-dismissed"));
            drop_file(&mut app,&mut tree,Point::new(950.,470.),&invalid);
            let repeated=app.status.clone();
            send(&mut app,stale.clone());
            assert_eq!(app.status,repeated,"old dismiss must not close a repeated identical failure");
            assert!(app.board_document_drop_notice().is_some());
            // Real events for all rejection branches, including the limit
            // boundary that previously hid behind the generic validation error.
            let bad_encoding=dir.path().join("bad.txt");std::fs::write(&bad_encoding,[0xff,0xff]).unwrap();
            let bad_type=dir.path().join("script.exe");std::fs::write(&bad_type,b"not a text extension").unwrap();
            let borderline=dir.path().join("borderline.md");std::fs::write(&borderline,vec![65;writer_world_core::board_fields::MAX_TEXT_BYTES+1]).unwrap();
            for (file,expected,frame) in [(&bad_encoding,"UTF-8","document-drop-encoding-error"),(&bad_type,".txt и .md","document-drop-extension-error"),(&borderline,"256 КиБ","document-drop-size-boundary")] {
                drop_file(&mut app,&mut tree,Point::new(950.,470.),file);label_check(&app,&mut tree,expected,frame);
                assert_eq!(db.list_board_cards(scope.board).unwrap(),cards);
            }
            drop_file(&mut app,&mut tree,Point::new(650.,300.),&valid);
            label_check(&app,&mut tree,"свободное место доски","document-drop-occupied");
            assert_eq!(db.list_board_cards(scope.board).unwrap(),cards);
            // A valid BOM-marked Markdown document replaces the error with
            // success; an old dismiss request cannot clear that newer status.
            let second=dir.path().join("Карта.md");
            let second_text="Заголовок\n\nСвободная строка.  \n".to_owned();
            let mut bytes=vec![0xef,0xbb,0xbf];bytes.extend(second_text.as_bytes());std::fs::write(&second,&bytes).unwrap();
            drop_file(&mut app,&mut tree,Point::new(940.,470.),&second);
            assert_eq!(app.status,"Текст импортирован в карточку «Страница».");
            assert!(app.board_document_drop_notice().is_none());
            send(&mut app,stale);assert_eq!(app.status,"Текст импортирован в карточку «Страница».");
            let imported=db.list_board_cards(scope.board).unwrap();assert_eq!(imported.len(),2);assert_eq!(imported[0],cards[0]);
            assert_eq!(imported[1].content,second_text);
            assert_eq!(BoardFields::read(&imported[1].extra_json).unwrap().page_text.as_deref(),Some(second_text.as_str()));

            let open_form=|app:&mut App,tree:&mut Tree|{
                let point=Point::new(650.,300.);
                let msgs=dispatch_event_at_size(app,tree,size,point,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
                assert!(msgs.iter().any(|m|matches!(m,Message::BoardContextAt{menu:CtxMenu::BoardCard(i),..}if *i==cards[0].id)),"actual page context: {msgs:?}");
                for m in msgs{send(app,m);}
                send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let point=button(app,tree,"Текст и свойства");
                click(app,tree,point,&|m|matches!(m,Message::BoardContextEdit{id,rename:false,..}if *id==cards[0].id));
                assert_eq!(app.card_edit.as_ref().map(|edit|edit.id),Some(cards[0].id));
            };
            let content_click=|app:&mut App,tree:&mut Tree|{
                let rect=render_at_size(app,tree,size,None).into_iter().find(|(s,_)|s=="Текст документа").expect("visible document text field label").1;
                let point=Point::new(rect.x+35.,rect.y+rect.height+25.);
                click(app,tree,point,&|m|matches!(m,Message::BoardDialogueEdit{action:board_dialogue_edit::Action::Content(_),..}));
                point
            };
            let type_at_end=|app:&mut App,tree:&mut Tree,ch:char|{
                let at=content_click(app,tree);
                let end=Key::Named(Named::End);
                let key=Key::Character(ch.to_string().into());
                for (key,physical,modifiers,text) in [(end,keyboard::key::Code::End,Modifiers::CTRL,None),(key,keyboard::key::Code::KeyU,Modifiers::empty(),Some(ch.to_string().into()))]{
                    let messages=dispatch_event_at_size(app,tree,size,at,Event::Keyboard(keyboard::Event::KeyPressed{
                        key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(physical),location:keyboard::Location::Standard,modifiers,text,
                    }));
                    assert!(messages.iter().any(|m|matches!(m,Message::BoardDialogueEdit{action:board_dialogue_edit::Action::Content(_),..})),"actual focused document input key: {messages:?}");
                    for m in messages{send(app,m);}
                }
            };
            open_form(&mut app,&mut tree);
            assert_eq!(board_dialogue_edit::plain_text(&app.card_edit.as_ref().unwrap().content),document);
            render_at_size(&app,&mut tree,size,Some("document-edit-open"));
            // Close an unchanged imported document without any normalization.
            let point=button(&app,&mut tree,"Закрыть");
            click(&mut app,&mut tree,point,&|m|matches!(m,Message::BoardCardEditScoped{action,..}if matches!(action.as_ref(),Message::CardEditCancel)));
            assert!(app.card_edit.is_none());assert_eq!(db.list_board_cards(scope.board).unwrap(),imported);
            open_form(&mut app,&mut tree);
            type_at_end(&mut app,&mut tree,'Ж');
            let edited=document.clone()+"Ж";
            assert_eq!(board_dialogue_edit::plain_text(&app.card_edit.as_ref().unwrap().content),edited);
            render_at_size(&app,&mut tree,size,Some("document-edit-end"));
            let point=button(&app,&mut tree,"Сохранить");
            click(&mut app,&mut tree,point,&|m|matches!(m,Message::BoardCardEditScoped{action,..}if matches!(action.as_ref(),Message::CardEditSave)));
            assert!(app.card_edit.is_none());
            let saved=db.list_board_cards(scope.board).unwrap();assert_eq!(saved[1],imported[1]);
            assert_eq!(saved[0].content,edited);
            assert_eq!(BoardFields::read(&saved[0].extra_json).unwrap().page_text.as_deref(),Some(edited.as_str()));
            let mut expected=imported[0].clone();expected.content=edited.clone();expected.extra_json=saved[0].extra_json.clone();assert_eq!(saved[0],expected);
            // Actual fresh project reopen, then conflict and discard through
            // the rendered card form cannot erase data from the other writer.
            drop(app);let mut app=open(&path);let win=app.main_window_id.unwrap();send(&mut app,Message::WindowResized(win,size.width,size.height));
            send(&mut app,Message::Tool(Tool::SetDark));send(&mut app,Message::TreeSelect(space));app.board_zoom=1.;app.graph_offset=(0.,0.);
            let mut tree=Tree::empty();
            open_form(&mut app,&mut tree);
            assert_eq!(board_dialogue_edit::plain_text(&app.card_edit.as_ref().unwrap().content),edited);
            type_at_end(&mut app,&mut tree,'Б');
            db.update_board_card(cards[0].id,&BoardCardPatch{title:Some("Внешнее имя".into()),..Default::default()}).unwrap();
            let external=db.list_board_cards(scope.board).unwrap();
            let point=button(&app,&mut tree,"Сохранить");
            click(&mut app,&mut tree,point,&|m|matches!(m,Message::BoardCardEditScoped{action,..}if matches!(action.as_ref(),Message::CardEditSave)));
            assert!(app.card_edit.as_ref().unwrap().save_failed);assert_eq!(db.list_board_cards(scope.board).unwrap(),external);
            let point=button(&app,&mut tree,"Отбросить черновик");
            click(&mut app,&mut tree,point,&|m|matches!(m,Message::BoardCardEditScoped{action,..}if matches!(action.as_ref(),Message::CardEditDiscard)));
            assert!(app.card_edit.is_none());assert_eq!(db.list_board_cards(scope.board).unwrap(),external);
            assert_eq!(db.get_page(page).unwrap().unwrap(),saved_page);assert_eq!(db.get_page(space).unwrap().unwrap(),saved_space);
            assert_eq!(std::fs::read(&valid).unwrap(),document.as_bytes());
            assert_eq!(std::fs::read(&second).unwrap(),bytes);

        });
    }

    fn actual_control_glyphs(app:&App,tree:&mut Tree,size:Size,names:&[&str])->Vec<(String,Vec<u16>)>{
        let el=app.main_view();tree.diff(el.as_widget());let mut r=software();
        let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let viewport=Rectangle::with_size(size);let theme=app.theme();let palette=theme.extended_palette();
        el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
        let Renderer::Secondary(mut skia)=r else{panic!()};let mut found=Vec::new();
        for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
            if let RenderedText::Paragraph{paragraph,..}=t{
                if let Some(p)=paragraph.upgrade(){
                    let name=p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n");
                    if names.iter().any(|n|*n==name){let ids=p.buffer().layout_runs().flat_map(|run|run.glyphs.iter().map(|g|g.glyph_id)).collect::<Vec<_>>();found.push((name,ids));}
                }
            }
        }}}
        found
    }

    #[test]
    fn actual_craft_calculator_identifies_invalid_quantity_fields_and_preserves_recipe(){
        let(dir,path,page,_space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("craft-calculator-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();
            let items=objects[2].0;let crafts=objects[5].0;
            let name="Медная руда высшего качества с северного рудника — редкий материал для кузницы";
            let ore=db.create_world_object(items,name).unwrap();
            let other=db.create_world_object(items,name).unwrap();
            let recipe=db.create_world_object(crafts,"Заготовки QA").unwrap();
            let raw=json!({"ingredients":[{"resource_id":ore,"quantity":3},{"resource_id":other,"quantity":2},{"name":name,"quantity":5},{"name":"Уголь","quantity":7}],"result_name":"Заготовки","custom":{"keep":true}}).to_string();
            db.update_world_object(recipe,&WorldObjectPatch{extra_json:Some(raw),description:Some("Описание  \n\n".into()),..Default::default()}).unwrap();
            let before=db.list_world_objects(crafts).unwrap();
            let saved_items=db.list_world_objects(items).unwrap();let saved_page=db.get_page(page).unwrap().unwrap();
            let size=Size::new(1500.,800.);
            let fresh=|dark|{
                let mut app=open(&path);let win=app.main_window_id.unwrap();
                send(&mut app,Message::WindowResized(win,size.width,size.height));
                send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));app
            };
            let labels=|app:&App,tree:&mut Tree|render_at_size(app,tree,size,None);
            let locate=|app:&App,tree:&mut Tree,label:&str|labels(app,tree).into_iter().rev()
                .find(|(s,b)|s==label&&b.x>=0.&&b.y>=0.&&b.x+b.width<=size.width&&b.y+b.height<=size.height)
                .unwrap_or_else(||panic!("actual label not found: {label}")).1;
            let click=|app:&mut App,tree:&mut Tree,point:Point,predicate:&dyn Fn(&Message)->bool|{
                let mut all=vec![];
                for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(event)){all.push(m.clone());send(app,m);}
                }
                send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                if !all.iter().any(predicate){panic!("actual click missing at {point:?}: {all:?}");}
            };
            let open_recipe=|app:&mut App,tree:&mut Tree|{
                if app.selected_category!=Some(crafts){
                    let at=locate(app,tree,"Крафты").center();
                    click(app,tree,at,&|m|matches!(m,Message::CategorySelect(id)if *id==crafts));
                }
                let at=locate(app,tree,"Заготовки QA").center();
                click(app,tree,at,&|m|matches!(m,Message::ObjectSelect(id)if *id==recipe));
                assert!(app.object_window&&app.selected_object==Some(recipe));
            };
            let rect=|app:&App|app.float_metrics.borrow()[&FloatKind::Object].rect;
            let in_body=|app:&App,r:Rectangle|{
                let o=rect(app);
                r.x>=o.x+10.&&r.x+r.width<=o.x+o.width-10.&&r.y>=o.y+38.&&r.y+r.height<=o.y+o.height-52.
            };
            let scroll=|app:&mut App,tree:&mut Tree,dy:f32|{
                let o=rect(app);let at=Point::new(o.x+o.width-15.,o.y+o.height/2.);
                for m in dispatch_event_at_size(app,tree,size,at,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:dy}})){send(app,m);}
            };
            let find=|app:&mut App,tree:&mut Tree,label:&str,dy:f32|{
                for _ in 0..18{
                    if let Some((_,r))=labels(app,tree).into_iter().find(|(s,r)|s==label&&in_body(app,*r)){return r;}
                    scroll(app,tree,dy);
                }
                panic!("could not scroll to actual {label}");
            };
            let field=|m:&Message,wanted:bool|matches!(m,Message::WorldFormScoped{message,..}if match message.as_ref(){Message::CraftWanted{..}=>wanted,Message::CraftBatch{..}=>!wanted,_=>false});
            let input=|app:&mut App,tree:&mut Tree,wanted:bool,new:&str|{
                let label=if wanted{"Нужно изделий"}else{"Выход за изготовление"};
                let mut r=find(app,tree,label,-70.);
                for _ in 0..5{
                    if r.y+r.height+38.<=rect(app).y+rect(app).height-52.{break;}
                    scroll(app,tree,-70.);r=find(app,tree,label,-70.);
                }
                let at=Point::new(r.x+25.,r.y+r.height+18.);
                // Focus real native text field, then Russian-layout Ctrl+A.
                for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    for m in dispatch_event_at_size(app,tree,size,at,Event::Mouse(event)){send(app,m);}
                }
                let press=|app:&mut App,tree:&mut Tree,key:Key,physical:keyboard::key::Code,modifiers:Modifiers,typed:Option<String>|{
                    for m in dispatch_event_at_size(app,tree,size,at,Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers))){send(app,m);}
                    let msgs=dispatch_event_at_size(app,tree,size,at,Event::Keyboard(keyboard::Event::KeyPressed{
                        key:key.clone(),modified_key:key.clone(),physical_key:keyboard::key::Physical::Code(physical),location:keyboard::Location::Standard,modifiers,text:typed.map(Into::into),
                    }));
                    for m in msgs.iter().cloned(){send(app,m);}
                    for m in dispatch_event_at_size(app,tree,size,at,Event::Keyboard(keyboard::Event::KeyReleased{key,location:keyboard::Location::Standard,modifiers})){send(app,m);}
                    msgs
                };
                press(app,tree,Key::Character("ф".into()),keyboard::key::Code::KeyA,Modifiers::CTRL,None);
                let mut edited=press(app,tree,Key::Named(Named::Backspace),keyboard::key::Code::Backspace,Modifiers::empty(),None);
                assert!(edited.iter().any(|m|field(m,wanted)),"actual field clear {label}: {edited:?}");
                for ch in new.chars(){
                    let code=match ch{'0'=>keyboard::key::Code::Digit0,'7'=>keyboard::key::Code::Digit7,'3'=>keyboard::key::Code::Digit3,'x'=>keyboard::key::Code::KeyX,_=>unreachable!()};
                    let ms=press(app,tree,Key::Character(ch.to_string().into()),code,Modifiers::empty(),Some(ch.to_string()));
                    assert!(ms.iter().any(|m|field(m,wanted)),"actual input {label}: {ms:?}");edited.extend(ms);
                }
                let actual=if wanted{&app.world_crafting.wanted}else{&app.world_crafting.per_batch};
                assert_eq!(actual,new,"actual editable input {label}");
                edited.into_iter().rev().find(|m|field(m,wanted)).unwrap()
            };
            let valid_summary="Изготовлений: 3 · Получится: 9 · Остаток: 2";
            let ingredients_hint="В поле «Ингредиенты»: Дерево: 3 (каждый ресурс с новой строки). Количество — на одно изготовление.";
            let old_error="Количество должно быть положительным целым числом";
            let wanted_error="«Нужно изделий»: введите положительное целое число.";
            let batch_error="«Выход за изготовление»: введите положительное целое число.";
            let mut violations=vec![];
            for dark in [true,false]{
                let theme=if dark{"dark"}else{"light"};
                let mut app=fresh(dark);let mut tree=Tree::empty();
                open_recipe(&mut app,&mut tree);
                let count=app.project.as_ref().unwrap().db.connection().total_changes();
                let _=labels(&app,&mut tree);assert_eq!(rect(&app).width,world_form::WIDTH,"Craft form should keep the existing width");
                // Real scrolling below the recipe fields and keyboard quantity editing.
                let r=find(&mut app,&mut tree,"Нужно изделий",-110.);
                let target_y=rect(&app).y+270.;
                if r.y>target_y{scroll(&mut app,&mut tree,target_y-r.y);}
                let stale=input(&mut app,&mut tree,true,"7");input(&mut app,&mut tree,false,"3");
                let summary=find(&mut app,&mut tree,valid_summary,-70.);
                let mut row_rects=vec![];
                for (n,q) in [(format!("{name} · объект #{ore}"),"9"),(format!("{name} · объект #{other}"),"6"),(format!("{name} · по названию"),"15"),("Уголь".into(),"21")] {
                    let r=find(&mut app,&mut tree,&n,-45.);
                    assert!(r.height>=if n=="Уголь"{16.}else{32.},"resource name clipped vertically: {r:?}");
                    let ls=labels(&app,&mut tree);
                    let amount=ls.iter().find(|(s,b)|s==q&&in_body(&app,*b)&&b.height>=16.&&(b.y-r.y).abs()<4.&&b.x>r.x+100.).unwrap_or_else(||panic!("no actual amount {q} for {n}")).1;
                    assert!(amount.x+amount.width<=rect(&app).x+rect(&app).width-20.-15.+1.,"quantity has no visual gap from scrollbar: {amount:?}");
                    row_rects.push((n,q,r,amount));
                }
                eprintln!("{theme} valid summary={summary:?}; rows={row_rects:?}");
                render_at_size(&app,&mut tree,size,Some(&format!("craft-{theme}-valid")));
                // Scroll back just far enough for both quantity inputs.
                for _ in 0..16{
                    if labels(&app,&mut tree).iter().any(|(s,r)|s=="Нужно изделий"&&in_body(&app,*r)&&r.y+r.height+35.<rect(&app).y+rect(&app).height-52.){break;}
                    scroll(&mut app,&mut tree,60.);
                }
                input(&mut app,&mut tree,true,"");
                let ls=labels(&app,&mut tree);
                render_at_size(&app,&mut tree,size,Some(&format!("craft-{theme}-wanted-empty")));
                let has=|app:&App,ls:&Vec<(String,Rectangle)>,label:&str|ls.iter().any(|(s,b)|s==label&&in_body(app,*b)&&b.height>=15.);
                if !has(&app,&ls,wanted_error)||has(&app,&ls,ingredients_hint){violations.push(format!("{theme} empty wanted: generic={} irrelevant ingredient guidance={}",has(&app,&ls,old_error),has(&app,&ls,ingredients_hint)));}
                assert!(!has(&app,&ls,valid_summary),"invalid quantity must not display stale result");
                input(&mut app,&mut tree,true,"x");
                let ls=labels(&app,&mut tree);
                if !has(&app,&ls,wanted_error)||has(&app,&ls,ingredients_hint){violations.push(format!("{theme} invalid wanted text is not attributed to wanted field"));}
                input(&mut app,&mut tree,true,"7");
                input(&mut app,&mut tree,false,"0");
                let ls=labels(&app,&mut tree);
                render_at_size(&app,&mut tree,size,Some(&format!("craft-{theme}-batch-zero")));
                if !has(&app,&ls,batch_error)||has(&app,&ls,ingredients_hint){violations.push(format!("{theme} invalid batch: generic={} irrelevant ingredient guidance={}",has(&app,&ls,old_error),has(&app,&ls,ingredients_hint)));}
                assert!(!has(&app,&ls,valid_summary));
                input(&mut app,&mut tree,true,"");
                let ls=labels(&app,&mut tree);
                render_at_size(&app,&mut tree,size,Some(&format!("craft-{theme}-both-invalid")));
                if !has(&app,&ls,wanted_error)||!has(&app,&ls,batch_error)||has(&app,&ls,ingredients_hint){violations.push(format!("{theme} two invalid fields are not identified independently"));}
                input(&mut app,&mut tree,true,"7");input(&mut app,&mut tree,false,"3");
                find(&mut app,&mut tree,valid_summary,-70.);
                assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
                assert!(app.object_dirty_since.is_none());
                assert_eq!(db.list_world_objects(crafts).unwrap(),before);assert_eq!(db.list_world_objects(items).unwrap(),saved_items);
                assert_eq!(db.get_page(page).unwrap().unwrap(),saved_page);
                // Close via actual footer; old visible input callback cannot
                // write into the next generation of the same recipe form.
                let at=locate(&app,&mut tree,"Закрыть").center();
                click(&mut app,&mut tree,at,&|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::ObjectWindowClose)));
                assert!(!app.object_window);
                open_recipe(&mut app,&mut tree);assert_eq!(app.world_crafting.wanted,"1");
                send(&mut app,stale);assert_eq!(app.world_crafting.wanted,"1");assert_eq!(app.world_crafting.per_batch,"1");
                assert!(app.object_dirty_since.is_none());assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
                assert_eq!(db.list_world_objects(crafts).unwrap(),before);assert_eq!(db.list_world_objects(items).unwrap(),saved_items);
                // The old ingredient-format hint remains useful for an
                // actual ingredient error with valid default quantities.
                let at=locate(&app,&mut tree,"Закрыть").center();
                click(&mut app,&mut tree,at,&|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::ObjectWindowClose)));
                let at=locate(&app,&mut tree,&objects[5].2).center();
                click(&mut app,&mut tree,at,&|m|matches!(m,Message::ObjectSelect(id)if *id==objects[5].1));
                assert_eq!((&app.world_crafting.wanted,&app.world_crafting.per_batch),(&"1".to_string(),&"1".to_string()));
                let r=find(&mut app,&mut tree,"Добавьте ингредиенты с количеством на одно изготовление",-110.);
                let target=rect(&app).y+280.;if r.y>target{scroll(&mut app,&mut tree,target-r.y);}
                let h=find(&mut app,&mut tree,ingredients_hint,-70.);
                assert!(h.height>=30.,"actual ingredient hint must be readable");
                render_at_size(&app,&mut tree,size,Some(&format!("craft-{theme}-ingredient-error")));
                assert!(app.object_dirty_since.is_none());assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
                assert_eq!(db.list_world_objects(crafts).unwrap(),before);
            }
            assert!(violations.is_empty(),"actual calculator validation: {violations:?}");
        });
    }

    #[test]
    fn actual_dialogue_scene_form_controls_clear_scrollbar(){
        use writer_world_core::board_fields::{BoardFields,BoardFieldTarget,DialogueLine,Participant,WorldSnapshot};
        use crate::board_dialogue_edit::Action;
        let(dir,path,page,space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("dialogue-controls-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();
            let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
            let dialogue=db.create_board_card(board,"Диалог QA","dialogue",75.,75.).unwrap();
            let scene=db.create_board_card(board,"Сцена QA","scene",75.,380.).unwrap();
            let person=|id,name:&str|Participant{id,object:WorldSnapshot{kind:"character".into(),name:name.into(),..Default::default()}};
            let fields=BoardFields{
                dialogue_left:vec![person(11,"Герой с чрезвычайно длинным именем и фамилией"),person(12,"Левый запасной участник")],
                dialogue_right:vec![person(37,"Страж с таким же длинным именем и фамилией"),person(38,"Правый запасной участник")],
                dialogue_lines:vec![DialogueLine{speaker_id:11,text:"Первая  \n".into()},DialogueLine{speaker_id:37,text:"Вторая\n\n".into()},DialogueLine{speaker_id:11,text:"Третья".into()}],
                ..Default::default()
            };
            let scene_fields=BoardFields{scene_participants:vec![person(42,"Первый участник сцены с длинным именем и фамилией"),person(43,"Второй участник сцены с длинным именем и фамилией")],..Default::default()};
            let legacy=r#"{"legacy":{"typed":[7,false]}}"#;
            let description="Описание  \n\n";
            for (id,raw) in [(dialogue,fields.write(legacy).unwrap()),(scene,scene_fields.write(legacy).unwrap())]{
                db.update_board_card(id,&BoardCardPatch{content:Some(description.into()),extra_json:Some(raw),..Default::default()}).unwrap();
            }
            let initial=db.list_board_cards(board).unwrap();
            let saved_page=db.get_page(page).unwrap().unwrap();let saved_space=db.get_page(space).unwrap().unwrap();
            let size=Size::new(1500.,800.);
            let fresh=|dark|{
                let mut app=open(&path);let win=app.main_window_id.unwrap();
                send(&mut app,Message::WindowResized(win,size.width,size.height));
                send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                send(&mut app,Message::TreeSelect(space));app.board_zoom=1.;app.graph_offset=(0.,0.);app
            };
            let locate=|app:&App,tree:&mut Tree,label:&str|render_at_size(app,tree,size,None).into_iter().rev()
                .find(|(s,b)|s==label&&b.x>=0.&&b.y>=0.&&b.x+b.width<=size.width&&b.y+b.height<=size.height)
                .unwrap_or_else(||panic!("actual label not found: {label}")).1;
            let clicks=|app:&mut App,tree:&mut Tree,point:Point|{
                let mut all=vec![];
                for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(event)){all.push(m.clone());send(app,m);}
                }
                send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                all
            };
            let click=|app:&mut App,tree:&mut Tree,point:Point,predicate:&dyn Fn(&Message)->bool|{
                let ms=clicks(app,tree,point);
                ms.into_iter().find(|m|predicate(m)).unwrap_or_else(||panic!("actual click missing at {point:?}"))
            };
            let open_form=|app:&mut App,tree:&mut Tree,id:i64,point:Point|{
                let msgs=dispatch_event_at_size(app,tree,size,point,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
                assert!(msgs.iter().any(|m|matches!(m,Message::BoardContextAt{menu:CtxMenu::BoardCard(i),..}if *i==id)),"actual card context {id}: {msgs:?}");
                for m in msgs{send(app,m);}
                send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let at=locate(app,tree,"Текст и свойства").center();
                click(app,tree,at,&|m|matches!(m,Message::BoardContextEdit{id:i,rename:false,..}if *i==id));
                assert_eq!(app.card_edit.as_ref().map(|edit|edit.id),Some(id));
            };
            let close=|app:&mut App,tree:&mut Tree,label:&str|{
                let at=locate(app,tree,label).center();
                click(app,tree,at,&|m|matches!(m,Message::BoardCardEditScoped{action,..}if matches!(action.as_ref(),Message::CardEditSave|Message::CardEditCancel)));
                assert!(app.card_edit.is_none());
            };
            // The footer actions share the scrollable's right edge. The default
            // 10px Iced track lies inside that edge; real mouse events use it.
            let lane=|app:&App,tree:&mut Tree|{
                let save=locate(app,tree,"Сохранить");
                save.x+save.width // text ends exactly one 10px button padding before panel edge
            };
            let wheel=|app:&mut App,tree:&mut Tree,amount:f32|{
                let at=Point::new(lane(app,tree)+5.,250.);
                for m in dispatch_event_at_size(app,tree,size,at,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:amount}})){send(app,m);}
            };
            let visible=|r:Rectangle|r.y>=163.&&r.y+r.height<=376.;
            let find=|app:&mut App,tree:&mut Tree,label:&str,dy:f32|{
                for _ in 0..30{
                    if let Some((_,r))=render_at_size(app,tree,size,None).into_iter().find(|(s,r)|s==label&&visible(*r)){return r;}
                    wheel(app,tree,dy);
                }
                panic!("could not scroll to actual {label}");
            };
            let row_label=|app:&App,tree:&mut Tree,label:&str,y:f32|{
                render_at_size(app,tree,size,None).into_iter().find(|(s,r)|s==label&&visible(*r)&&(r.center().y-y).abs()<4.).map(|(_,r)|r)
            };
            let mut violations=vec![];
            for dark in [true,false]{
                let theme=if dark{"dark"}else{"light"};
                let mut app=fresh(dark);let mut tree=Tree::empty();
                open_form(&mut app,&mut tree,dialogue,Point::new(400.,245.));
                let right=lane(&app,&mut tree);
                let add=find(&mut app,&mut tree,"+ Участник справа",-42.);
                render_at_size(&app,&mut tree,size,Some(&format!("controls-{theme}-dialogue-add")));
                if add.x+add.width+10.>right-4.{violations.push(format!("{theme} dialogue add touches scrollbar"));}
                let first=find(&mut app,&mut tree,"1.",-42.);
                let y=first.center().y;
                let remove=row_label(&app,&mut tree,"Удалить",y).expect("reply delete visible");
                let up=row_label(&app,&mut tree,"Вверх",y);
                let down=row_label(&app,&mut tree,"Вниз",y);
                render_at_size(&app,&mut tree,size,Some(&format!("controls-{theme}-dialogue-row")));
                eprintln!("{theme} lane={right:.1}, reply delete={remove:?}, up={up:?}, down={down:?}");
                if remove.x+remove.width+10.>right-4.{violations.push(format!("{theme} reply Delete extends into scrollbar"));}
                if up.is_none()||down.is_none(){violations.push(format!("{theme} reorder controls have no readable labels"));}
                let glyphs=actual_control_glyphs(&app,&mut tree,size,&["Вверх","Вниз","Удалить","↑","↓"]);
                eprintln!("{theme} rendered glyph IDs: {glyphs:?}");
                for (name,count) in [("Вверх",5),("Вниз",4),("Удалить",7)]{
                    if !glyphs.iter().any(|(s,ids)|s==name&&ids.len()==count&&ids.iter().all(|id|*id!=0)){
                        violations.push(format!("{theme} missing or incomplete control glyphs: {name}"));
                    }
                }
                let labels=render_at_size(&app,&mut tree,size,None);
                let right_crosses=labels.iter().filter(|(s,r)|s=="×"&&visible(*r)&&r.x>700.).collect::<Vec<_>>();
                assert_eq!(right_crosses.len(),2,"both right participant rows reachable");
                for (_,r) in right_crosses{
                    if r.x+r.width+10.>right-4.{violations.push(format!("{theme} dialogue participant Remove extends into scrollbar"));}
                }
                let speaker=labels.iter().find(|(s,r)|s.ends_with(" · слева #11")&&visible(*r)).expect("full selected speaker side and ID");
                assert!(speaker.0.contains("...")||speaker.0.contains('…'),"long name should elide without losing side/id: {}",speaker.0);
                assert!(speaker.1.x+speaker.1.width<up.map(|r|r.x).unwrap_or(remove.x),"speaker text must not overlap row controls");
                close(&mut app,&mut tree,"Закрыть");
                open_form(&mut app,&mut tree,scene,Point::new(400.,565.));
                let right=lane(&app,&mut tree);
                let add=find(&mut app,&mut tree,"+ Участник",-42.);
                let cross=find(&mut app,&mut tree,"×",-42.);
                render_at_size(&app,&mut tree,size,Some(&format!("controls-{theme}-scene")));
                eprintln!("{theme} lane={right:.1}, scene add={add:?}, remove={cross:?}");
                if add.x+add.width+9.>right-4.{violations.push(format!("{theme} Scene Add extends into scrollbar"));}
                if cross.x+cross.width+10.>right-4.{violations.push(format!("{theme} Scene Remove extends into scrollbar"));}
                close(&mut app,&mut tree,"Закрыть");
                assert_eq!(db.list_board_cards(board).unwrap(),initial);
            }
            assert!(violations.is_empty(),"real minimum form geometry: {violations:?}");

            // Actual product action path. Use the same real rendered hit
            // rectangles with state/generation checks on every click.
            let mut app=fresh(true);let mut tree=Tree::empty();
            let dpoint=Point::new(400.,245.);let spoint=Point::new(400.,565.);
            let draft=|app:&App|app.card_edit.as_ref().unwrap().typed.fields.clone().unwrap();
            open_form(&mut app,&mut tree,dialogue,dpoint);
            let first=find(&mut app,&mut tree,"1.",-42.);
            let up=row_label(&app,&mut tree,"Вверх",first.center().y).unwrap();
            let down=row_label(&app,&mut tree,"Вниз",first.center().y).unwrap();
            let before=draft(&app);
            let disabled=clicks(&mut app,&mut tree,up.center());
            assert!(!disabled.iter().any(|m|matches!(m,Message::BoardDialogueEdit{action:Action::MoveUp(_),..})));
            assert_eq!(draft(&app),before);
            let stale=click(&mut app,&mut tree,down.center(),&|m|matches!(m,Message::BoardDialogueEdit{action:Action::MoveDown(0),..}));
            let mut expected=fields.clone();expected.dialogue_lines.swap(0,1);
            assert_eq!(draft(&app),expected);send(&mut app,stale);assert_eq!(draft(&app),expected);
            let third=find(&mut app,&mut tree,"3.",-42.);
            let down=row_label(&app,&mut tree,"Вниз",third.center().y).unwrap();
            render_at_size(&app,&mut tree,size,Some("controls-dark-last-disabled"));
            assert!(!clicks(&mut app,&mut tree,down.center()).iter().any(|m|matches!(m,Message::BoardDialogueEdit{action:Action::MoveDown(_),..})));
            assert_eq!(draft(&app),expected);
            let up=row_label(&app,&mut tree,"Вверх",third.center().y).unwrap();
            click(&mut app,&mut tree,up.center(),&|m|matches!(m,Message::BoardDialogueEdit{action:Action::MoveUp(2),..}));
            expected.dialogue_lines.swap(1,2);assert_eq!(draft(&app),expected);
            let third=find(&mut app,&mut tree,"3.",-42.);
            let delete=row_label(&app,&mut tree,"Удалить",third.center().y).unwrap();
            // Click very near the right border of the visible Delete button,
            // in the area that previously sat under the floating scrollbar.
            let x=delete.x+delete.width+7.;
            click(&mut app,&mut tree,Point::new(x,delete.center().y),&|m|matches!(m,Message::BoardDialogueEdit{action:Action::Delete(2),..}));
            expected.dialogue_lines.remove(2);assert_eq!(draft(&app),expected);
            let add=find(&mut app,&mut tree,"+ Реплика",-42.);
            click(&mut app,&mut tree,add.center(),&|m|matches!(m,Message::BoardDialogueEdit{action:Action::AddLine,..}));
            expected.dialogue_lines.push(DialogueLine{speaker_id:11,text:String::new()});
            assert_eq!(draft(&app),expected);
            // Scroll back to participant rows. Right-hand second participant
            // doesn't speak; right-edge remove must dispatch exact ID 38.
            let _=find(&mut app,&mut tree,"+ Участник справа",42.);
            let mut remove_at=None;
            for _ in 0..14{
                let labels=render_at_size(&app,&mut tree,size,None);
                let p=labels.iter().find(|(s,r)|s.starts_with("Правый запасной")&&visible(*r));
                if let Some((_,p))=p{
                    remove_at=labels.iter().find(|(s,r)|s=="×"&&visible(*r)&&r.x>700.&&(r.center().y-p.center().y).abs()<5.).map(|(_,r)|Point::new(r.x+r.width+7.,r.center().y));
                    if remove_at.is_some(){break;}
                }
                wheel(&mut app,&mut tree,-20.);
            }
            click(&mut app,&mut tree,remove_at.expect("exact participant row"),&|m|matches!(m,Message::BoardDialogueEdit{action:Action::RemoveParticipant(38),..}));
            expected.dialogue_right.retain(|p|p.id!=38);assert_eq!(draft(&app),expected);
            close(&mut app,&mut tree,"Сохранить");
            let saved=db.list_board_cards(board).unwrap();
            assert_eq!(BoardFields::read(&saved[0].extra_json).unwrap(),expected);
            assert_eq!(saved[0].content,description);assert_eq!(saved[1],initial[1]);
            assert_eq!(serde_json::from_str::<Value>(&saved[0].extra_json).unwrap()["legacy"],json!({"typed":[7,false]}));
            // Actual participant Add on both forms and actual picker row.
            open_form(&mut app,&mut tree,dialogue,dpoint);
            let add=find(&mut app,&mut tree,"+ Участник справа",-42.);
            click(&mut app,&mut tree,add.center(),&|m|matches!(m,Message::BoardDialogueEdit{action:Action::AddParticipant(BoardFieldTarget::DialogueRight),..}));
            assert!(app.card_edit.is_none()&&app.board_ux.field_picker.is_some());
            let world=&objects[0].2;
            let label=format!("{world} · Персонажи");let at=locate(&app,&mut tree,&label).center();
            click(&mut app,&mut tree,at,&|m|matches!(m,Message::BoardFieldPicker{action:board_field_ui::Action::Choose(id),..}if *id==objects[0].1));
            assert!(app.board_ux.field_picker.is_none());
            let after=db.list_board_cards(board).unwrap();let actual=BoardFields::read(&after[0].extra_json).unwrap();
            assert_eq!(actual.dialogue_lines,expected.dialogue_lines);assert_eq!(actual.dialogue_left,expected.dialogue_left);
            assert_eq!(actual.dialogue_right.len(),2);assert_eq!(actual.dialogue_right[0],expected.dialogue_right[0]);assert_eq!(actual.dialogue_right[1].object.name,*world);
            assert_eq!(after[0].content,description);assert_eq!(after[1],initial[1]);
            open_form(&mut app,&mut tree,scene,spoint);
            let _=find(&mut app,&mut tree,"+ Участник",-42.);
            let cross=find(&mut app,&mut tree,"×",-42.);
            click(&mut app,&mut tree,Point::new(cross.x+cross.width+7.,cross.center().y),&|m|matches!(m,Message::BoardDialogueEdit{action:Action::RemoveSceneParticipant(42),..}));
            let add=find(&mut app,&mut tree,"+ Участник",42.);
            click(&mut app,&mut tree,Point::new(add.x+add.width+6.,add.center().y),&|m|matches!(m,Message::BoardDialogueEdit{action:Action::AddParticipant(BoardFieldTarget::SceneParticipant),..}));
            let at=locate(&app,&mut tree,&label).center();
            click(&mut app,&mut tree,at,&|m|matches!(m,Message::BoardFieldPicker{action:board_field_ui::Action::Choose(id),..}if *id==objects[0].1));
            let final_rows=db.list_board_cards(board).unwrap();
            let actual=BoardFields::read(&final_rows[1].extra_json).unwrap();
            assert_eq!(actual.scene_participants.len(),2);assert_eq!(actual.scene_participants[0],scene_fields.scene_participants[1]);
            assert_eq!(actual.scene_participants[1].object.name,*world);
            assert_eq!(final_rows[0],after[0]);assert_eq!(final_rows[1].content,description);
            assert_eq!(serde_json::from_str::<Value>(&final_rows[1].extra_json).unwrap()["legacy"],json!({"typed":[7,false]}));
            drop(app);let mut app=fresh(false);let mut tree=Tree::empty();
            open_form(&mut app,&mut tree,dialogue,dpoint);close(&mut app,&mut tree,"Закрыть");
            open_form(&mut app,&mut tree,scene,spoint);close(&mut app,&mut tree,"Закрыть");
            assert_eq!(db.list_board_cards(board).unwrap(),final_rows);
            assert_eq!(db.get_page(page).unwrap().unwrap(),saved_page);assert_eq!(db.get_page(space).unwrap().unwrap(),saved_space);
        });
    }

    #[test]
    fn actual_dialogue_replies_and_scene_note_preserve_authored_rows(){
        use writer_world_core::board_fields::{BoardFields,DialogueLine,Participant,WorldSnapshot};
        let(dir,path,page,space,_map,_objects)=fixture();
        crate::settings::with_test_file(dir.path().join("dialogue-row-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();
            let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
            let dialogue=db.create_board_card(board,"Две реплики","dialogue",75.,75.).unwrap();
            let scene=db.create_board_card(board,"Сцена QA","scene",75.,75.).unwrap();
            let note=db.create_board_card(board,"Заметка QA","note",75.,75.).unwrap();
            let person=|id,name:&str|Participant{id,object:WorldSnapshot{kind:"character".into(),name:name.into(),..Default::default()}};
            let reply="Ответ  \n\n".to_string();
            let untouched="Соседняя реплика  \n".to_string();
            let description="Описание  \n\n".to_string();
            let fields=BoardFields{dialogue_left:vec![person(11,"Герой")],dialogue_right:vec![person(37,"Страж")],
                dialogue_lines:vec![DialogueLine{speaker_id:11,text:reply.clone()},DialogueLine{speaker_id:37,text:untouched.clone()}],..Default::default()};
            let scene_fields=BoardFields{scene_participants:vec![person(42,"Герой")],..Default::default()};
            let legacy=r#"{"legacy":{"typed":[7,false]}}"#;
            for (id,raw,x,y) in [(dialogue,fields.write(legacy).unwrap(),75.,75.),(scene,scene_fields.write(legacy).unwrap(),75.,380.),(note,legacy.into(),490.,75.)]{
                db.update_board_card(id,&BoardCardPatch{content:Some(description.clone()),extra_json:Some(raw),x:Some(x),y:Some(y),..Default::default()}).unwrap();
            }
            let saved_page=db.get_page(page).unwrap().unwrap();let saved_space=db.get_page(space).unwrap().unwrap();
            let initial=db.list_board_cards(board).unwrap();
            let size=Size::new(1500.,800.);
            let fresh=||{
                let mut app=open(&path);let win=app.main_window_id.unwrap();
                send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(Tool::SetDark));
                send(&mut app,Message::TreeSelect(space));app.board_zoom=1.;app.graph_offset=(0.,0.);app
            };
            let mut app=fresh();let mut tree=Tree::empty();
            let button=|app:&App,tree:&mut Tree,label:&str|render_at_size(app,tree,size,None).into_iter().rev()
                .find(|(s,b)|s==label&&b.x>=0.&&b.y>=0.&&b.x+b.width<=size.width&&b.y+b.height<=size.height)
                .unwrap_or_else(||panic!("actual label not found: {label}")).1.center();
            let click=|app:&mut App,tree:&mut Tree,point:Point,predicate:&dyn Fn(&Message)->bool|{
                let mut seen=false;
                for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(e)){seen|=predicate(&m);send(app,m);}
                }
                send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                assert!(seen,"actual click missing at {point:?}");
            };
            let open_form=|app:&mut App,tree:&mut Tree,id:i64,point:Point|{
                let msgs=dispatch_event_at_size(app,tree,size,point,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
                assert!(msgs.iter().any(|m|matches!(m,Message::BoardContextAt{menu:CtxMenu::BoardCard(i),..}if *i==id)),"actual card context {id}: {msgs:?}");
                for m in msgs{send(app,m);}
                send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let at=button(app,tree,"Текст и свойства");
                click(app,tree,at,&|m|matches!(m,Message::BoardContextEdit{id:i,rename:false,..}if *i==id));
                assert_eq!(app.card_edit.as_ref().map(|edit|edit.id),Some(id));
            };
            let typed=|m:&Message,index:Option<usize>|match index {
                Some(index)=>matches!(m,Message::BoardDialogueEdit{action:board_dialogue_edit::Action::Text(i,_),..}if *i==index),
                None=>matches!(m,Message::BoardDialogueEdit{action:board_dialogue_edit::Action::Content(_),..}|Message::CardEditAction(_)),
            };
            let append=|app:&mut App,tree:&mut Tree,at:Point,index:Option<usize>,ch:char|{
                click(app,tree,at,&|m|typed(m,index));
                for (key,physical,modifiers,text) in [(Key::Named(Named::End),keyboard::key::Code::End,Modifiers::CTRL,None),
                    (Key::Character(ch.to_string().into()),keyboard::key::Code::KeyU,Modifiers::empty(),Some(ch.to_string().into()))]{
                    let messages=dispatch_event_at_size(app,tree,size,at,Event::Keyboard(keyboard::Event::KeyPressed{
                        key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(physical),location:keyboard::Location::Standard,modifiers,text,
                    }));
                    assert!(messages.iter().any(|m|typed(m,index)),"actual focused key {index:?}: {messages:?}");
                    for m in messages{send(app,m);}
                }
            };
            let action=|app:&mut App,tree:&mut Tree,label:&str|{
                let at=button(app,tree,label);
                click(app,tree,at,&|m| match m {
                    Message::BoardCardEditScoped{action,..}=>matches!(action.as_ref(),Message::CardEditSave|Message::CardEditCancel|Message::CardEditDiscard),
                    Message::CardEditSave|Message::CardEditCancel|Message::CardEditDiscard=>true,_=>false
                });
            };
            let dpoint=Point::new(400.,245.);
            open_form(&mut app,&mut tree,dialogue,dpoint);
            let dlabel=button(&app,&mut tree,"Описание диалога");
            let description_at=Point::new(dlabel.x+400.,dlabel.y+20.);
            // Actual wheel over title scrolls the participant and reply form.
            let mut row_at=None;
            for _i in 0..18 {
                let labels=render_at_size(&app,&mut tree,size,None);
                if let Some((_,r))=labels.iter().find(|(s,b)|s=="1."&&b.y>=145.&&b.y+b.height+65.<370.){
                    row_at=Some(Point::new(r.x+70.,r.y+r.height+32.));break;
                }
                let messages=dispatch_event_at_size(&mut app,&mut tree,size,description_at,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:-45.}}));
                for m in messages{send(&mut app,m);}
            }
            let at=row_at.expect("first reply reachable by actual mouse wheel");
            render_at_size(&app,&mut tree,size,Some("dialogue-rows-before"));
            append(&mut app,&mut tree,at,Some(0),'Ж');
            render_at_size(&app,&mut tree,size,Some("dialogue-rows-edited"));
            action(&mut app,&mut tree,"Сохранить");
            let after=db.list_board_cards(board).unwrap();
            let saved=BoardFields::read(&after[0].extra_json).unwrap();
            assert_eq!(saved.dialogue_lines[0].text,reply.clone()+"Ж","terminal empty line in actual dialogue editor must not be lost");
            assert_eq!(saved.dialogue_lines[1].text,untouched);
            let mut expected=fields.clone();expected.dialogue_lines[0].text=reply.clone()+"Ж";
            assert_eq!(saved,expected);assert_eq!(after[0].content,description);
            assert_eq!(after[1..],initial[1..]);
            assert_eq!(serde_json::from_str::<Value>(&after[0].extra_json).unwrap()["legacy"],json!({"typed":[7,false]}));
            // Fresh project reopen retains the exact edited reply and no-op close.
            drop(app);let mut app=fresh();let mut tree=Tree::empty();
            open_form(&mut app,&mut tree,dialogue,dpoint);action(&mut app,&mut tree,"Закрыть");
            assert_eq!(db.list_board_cards(board).unwrap(),after);
            for (id,point,tag) in [(dialogue,dpoint,"dialogue-description"),(note,Point::new(770.,245.),"note"),(scene,Point::new(400.,565.),"scene")]{
                open_form(&mut app,&mut tree,id,point);
                let label=button(&app,&mut tree,if id==dialogue{"Описание диалога"}else{"Описание"});
                let before=db.list_board_cards(board).unwrap().into_iter().find(|r|r.id==id).unwrap();
                render_at_size(&app,&mut tree,size,Some(&format!("{tag}-rows-before")));
                let at=Point::new(label.x,label.y+34.);
                append(&mut app,&mut tree,at,None,'Я');
                let newline=dispatch_event_at_size(&mut app,&mut tree,size,at,Event::Keyboard(keyboard::Event::KeyPressed{key:Key::Named(Named::Enter),modified_key:Key::Named(Named::Enter),physical_key:keyboard::key::Physical::Code(keyboard::key::Code::Enter),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:None}));
                assert!(newline.iter().any(|m|typed(m,None)));for m in newline{send(&mut app,m);}
                render_at_size(&app,&mut tree,size,Some(&format!("{tag}-rows-edited")));
                action(&mut app,&mut tree,"Сохранить");
                let row=db.list_board_cards(board).unwrap().into_iter().find(|r|r.id==id).unwrap();
                assert_eq!(row.content,description.clone()+"Я\n","terminal empty row lost in {tag}");
                let mut expected=before;expected.content=description.clone()+"Я\n";assert_eq!(row,expected);
                open_form(&mut app,&mut tree,id,point);
                assert_eq!(board_dialogue_edit::plain_text(&app.card_edit.as_ref().unwrap().content),row.content);
                action(&mut app,&mut tree,"Закрыть");
                assert_eq!(db.list_board_cards(board).unwrap().into_iter().find(|r|r.id==id).unwrap(),row);
            }
            // Actual external change conflict; discard the unsaved draft only.
            let point=Point::new(770.,245.);open_form(&mut app,&mut tree,note,point);
            let label=button(&app,&mut tree,"Описание");append(&mut app,&mut tree,Point::new(label.x,label.y+34.),None,'Б');
            db.update_board_card(note,&BoardCardPatch{title:Some("Внешнее имя".into()),..Default::default()}).unwrap();
            let external=db.list_board_cards(board).unwrap();action(&mut app,&mut tree,"Сохранить");
            assert!(app.card_edit.as_ref().unwrap().save_failed);action(&mut app,&mut tree,"Отбросить черновик");
            assert!(app.card_edit.is_none());assert_eq!(db.list_board_cards(board).unwrap(),external);
            assert_eq!(db.get_page(page).unwrap().unwrap(),saved_page);assert_eq!(db.get_page(space).unwrap().unwrap(),saved_space);
        });
    }

    #[test]
    fn actual_file_drop_and_scope_guards(){
        use writer_world_core::board_fields::BoardFields;
        let(dir,path,page,space,_map,_objects)=fixture();
        crate::settings::with_test_file(dir.path().join("file-drop-settings.json"),||{
            let mut app=open(&path);
            let db=ProjectDatabase::open(&path).unwrap();
            send(&mut app,Message::TreeSelect(space));
            let scope=app.board_file_drop_scope().unwrap();
            let board=scope.board;
            let file=dir.path().join("Записка.txt");std::fs::write(&file,"Первый абзац\nВторой абзац").unwrap();
            let mut tree=Tree::new(app.main_view().as_widget());
            let messages=dispatch_event(&mut app,&mut tree,Point::new(420.,220.),Event::Window(iced::window::Event::FileDropped(file.clone())));
            assert!(messages.iter().any(|m|matches!(m,Message::BoardTextFileDropped{scope:s,..} if *s==scope)),"{messages:?}");
            for m in messages {send(&mut app,m);}
            let cards=db.list_board_cards(board).unwrap();
            assert_eq!(cards.len(),1);
            assert_eq!(cards[0].card_type,"page");
            assert_eq!(cards[0].title,"Записка");
            assert_eq!(BoardFields::read(&cards[0].extra_json).unwrap().page_text.as_deref(),Some("Первый абзац\nВторой абзац"));
            for (name,bytes) in [("bad.txt",vec![0xff]),("huge.md",vec![65;writer_world_core::board_fields::MAX_TEXT_BYTES+4]),("script.exe",vec![65])]{
                let p=dir.path().join(name);std::fs::write(&p,bytes).unwrap();
                send(&mut app,Message::BoardTextFileDropped{scope,path:p,x:1000.,y:1000.});
                assert_eq!(db.list_board_cards(board).unwrap(),cards);
            }
            send(&mut app,Message::TreeSelect(page));
            send(&mut app,Message::BoardTextFileDropped{scope,path:file,x:1000.,y:1000.});
            assert_eq!(db.list_board_cards(board).unwrap(),cards);
        });
    }

    #[test]
    fn field_picker_drag_scope_occupied_topmost_and_click(){
        use writer_world_core::board_fields::{BoardFields,BoardFieldTarget};
        use crate::board_field_ui::Action;
        let(dir,path,_page,space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("field-drop-settings.json"),||{
            let mut app=open(&path);let db=ProjectDatabase::open(&path).unwrap();
            send(&mut app,Message::TreeSelect(space));let board=app.board_file_drop_scope().unwrap().board;
            let condition=db.create_board_card(board,"Проверка","condition",75.,75.).unwrap();
            app.load_graph();
            let object=&objects[2];select(&mut app,object.0,false);
            let card=app.graph_cards.iter().find(|c|c.id==condition).unwrap().clone();
            // The chosen Atlas layout reserves a larger title header; use
            // the central context slot rather than the old y=40 header edge.
            let field=Point::new(card.x as f32+card_size(&card).width/2.,card.y as f32+card_size(&card).height/2.);
            assert_eq!(board_cards::hit_world_field(&card,field),Some(BoardFieldTarget::ConditionContext));
            let mut tree=Tree::new(app.main_view().as_widget());
            // Use a real native file-drop event outside the card to recover
            // the layout's model origin (no guessed toolbar or pane offsets).
            app.board_zoom=1.;app.graph_offset=(0.,0.);
            let probe=Point::new(900.,420.);
            let messages=dispatch_event(&mut app,&mut tree,probe,Event::Window(iced::window::Event::FileDropped(dir.path().join("unused.txt"))));
            let (x,y)=messages.iter().find_map(|m|match m{Message::BoardTextFileDropped{x,y,..}=>Some((*x,*y)),_=>None}).unwrap();
            let dest=Point::new(probe.x-x as f32+field.x,probe.y-y as f32+field.y);
            // Real World press/move/release into rendered field.
            assert!(drag(&mut app,&mut tree,&object.2,object.1,dest).is_some());
            let saved=db.list_board_cards(board).unwrap();
            assert_eq!(saved.len(),1);
            assert_eq!(BoardFields::read(&saved[0].extra_json).unwrap().condition_context.unwrap().name,object.2);
            assert!(saved[0].linked_object_id.is_none());
            let other=&objects[1];select(&mut app,other.0,false);
            assert!(drag(&mut app,&mut tree,&other.2,other.1,dest).is_some());
            let request=app.board_ux.field_picker.as_ref().unwrap().request;
            assert_eq!(db.list_board_cards(board).unwrap(),saved);
            send(&mut app,Message::BoardFieldPicker{request:request.wrapping_add(1),action:Action::Confirm});
            assert_eq!(db.list_board_cards(board).unwrap(),saved);
            send(&mut app,Message::BoardFieldPicker{request,action:Action::Close});
            assert_eq!(db.list_board_cards(board).unwrap(),saved);
            // Actual click on populated field opens a picker. Replace
            // requires an explicit confirmation; editing World is not needed.
            for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                for m in event(&mut app,&mut tree,dest,e){send(&mut app,m);}
            }
            let request=app.board_ux.field_picker.as_ref().expect("field click").request;
            send(&mut app,Message::BoardFieldPicker{request,action:Action::Choose(other.1)});
            assert_eq!(db.list_board_cards(board).unwrap(),saved);
            send(&mut app,Message::BoardFieldPicker{request,action:Action::Confirm});
            let replaced=db.list_board_cards(board).unwrap();
            assert_eq!(BoardFields::read(&replaced[0].extra_json).unwrap().condition_context.unwrap().name,other.2);
            // Paint an overlapping note in front. A drop here must neither
            // edit the hidden compatible field nor spawn another linked card.
            let note=db.create_board_card(board,"Перекрытие","note",75.,75.).unwrap();
            app.load_graph();
            assert_eq!(app.graph_cards.last().unwrap().id,note);
            assert!(drag(&mut app,&mut tree,&other.2,other.1,dest).is_some());
            let after=db.list_board_cards(board).unwrap();assert_eq!(after.len(),2);assert_eq!(after[0],replaced[0]);
        });
    }

    #[test]
    fn actual_occupied_field_stale_copy_preserves_picker_and_requires_fresh_choice(){
        use crate::board_field_ui::Action;
        use writer_world_core::board_fields::{BoardFields,BoardFieldTarget};
        let(dir,path,page,space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("field-copy-retry.json"),||{
            let mut app=open(&path);let db=ProjectDatabase::open(&path).unwrap();
            let size=Size::new(1500.,800.);let win=app.main_window_id.unwrap();
            send(&mut app,Message::WindowResized(win,size.width,size.height));
            send(&mut app,Message::Tool(Tool::SetDark));
            send(&mut app,Message::TreeSelect(space));let board=app.board_file_drop_scope().unwrap().board;
            let id=db.create_board_card(board,"Проверка","condition",75.,75.).unwrap();
            app.load_graph();app.board_zoom=1.;app.graph_offset=(0.,0.);
            let mut tree=Tree::empty();
            let card=app.graph_cards.iter().find(|c|c.id==id).unwrap();
            let field=Point::new(card.x as f32+card_size(card).width/2.,card.y as f32+card_size(card).height/2.);
            assert_eq!(board_cards::hit_world_field(card,field),Some(BoardFieldTarget::ConditionContext));
            let probe=Point::new(800.,420.);
            let messages=dispatch_event_at_size(&mut app,&mut tree,size,probe,Event::Window(iced::window::Event::FileDropped(dir.path().join("unused.txt"))));
            let(x,y)=messages.iter().find_map(|m|match m{Message::BoardTextFileDropped{x,y,..}=>Some((*x,*y)),_=>None}).unwrap();
            let dest=Point::new(probe.x-x as f32+field.x,probe.y-y as f32+field.y);
            let settle=|a:&mut App|send(a,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
            let drag=|app:&mut App,tree:&mut Tree,source:&str,object_id:i64,dest:Point|{
                let left=size.width-app.pane_width(PaneKind::World).unwrap_or(360.);
                let labels=render_at_size(app,tree,size,None);
                let from=labels.iter().find(|(t,b)|t==source&&b.x>=left&&b.x+b.width<=size.width&&b.y>=0.&&b.y+b.height<=size.height)
                    .unwrap_or_else(||panic!("source {source:?} not rendered: {labels:?}")).1.center();
                for m in dispatch_event_at_size(app,tree,size,from,Event::Mouse(mouse::Event::CursorMoved{position:from})){send(app,m);}
                send(app,Message::PointerMoved{window_id:win,x:from.x,y:from.y});
                let messages=dispatch_event_at_size(app,tree,size,from,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
                assert!(messages.iter().any(|m|matches!(m,Message::WorldDragStart{object_id:i,..}if *i==object_id)));
                for m in messages{send(app,m);}send(app,Message::PointerDown);
                let request=app.world_drag.as_ref().unwrap().request;
                for m in dispatch_event_at_size(app,tree,size,dest,Event::Mouse(mouse::Event::CursorMoved{position:dest})){send(app,m);}
                send(app,Message::PointerMoved{window_id:win,x:dest.x,y:dest.y});
                let messages=dispatch_event_at_size(app,tree,size,dest,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
                assert!(messages.iter().any(|m|matches!(m,Message::WorldDragDrop{request:r,at:DropPoint::Board{..}}if *r==request)));
                for m in messages{send(app,m);}send(app,Message::SplitEnd(win));send(app,Message::WorldDragCancel(request));
                assert!(app.world_drag.is_none());settle(app);
            };
            let click=|app:&mut App,tree:&mut Tree,point:Point,choose:&dyn Fn(&Message)->bool|{
                let mut selected=None;
                for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(event)){
                        if choose(&m){selected=Some(m.clone());}
                        send(app,m);
                    }
                }
                settle(app);selected.expect("actual button action")
            };
            let button=|app:&App,tree:&mut Tree,name:&str|{
                let(_,b)=render_at_size(app,tree,size,None).into_iter().rev()
                    .find(|(s,b)|s==name&&b.x.is_finite()&&b.y.is_finite()&&b.width.is_finite()&&b.height.is_finite()&&b.x>=0.&&b.x+b.width<=size.width&&b.y>=0.&&b.y+b.height<=size.height)
                    .unwrap_or_else(||panic!("actual button {name:?} not fully in window"));
                b.center()
            };
            let old=&objects[2];select(&mut app,old.0,false);
            drag(&mut app,&mut tree,&old.2,old.1,dest);
            let before=db.list_board_cards(board).unwrap();
            assert_eq!(before.len(),1);assert!(before[0].linked_object_id.is_none());
            assert_eq!(BoardFields::read(&before[0].extra_json).unwrap().condition_context.unwrap().name,old.2);
            let new=&objects[1];select(&mut app,new.0,false);drag(&mut app,&mut tree,&new.2,new.1,dest);
            let request=app.board_ux.field_picker.as_ref().expect("occupied drop opens picker").request;
            assert_eq!(db.list_board_cards(board).unwrap(),before);
            render_at_size(&app,&mut tree,size,Some("copy-stale-confirm"));
            // Another writer changes the saved World row between the real drop
            // and the real confirmation; the original copied field must survive.
            db.update_world_object(new.1,&WorldObjectPatch{name:Some("Новый порт".into()),short_description:Some("Свежие данные".into()),..Default::default()}).unwrap();
            let saved_source=db.get_world_object(new.1).unwrap().unwrap();
            let saved_page=db.get_page(page).unwrap().unwrap();
            let pt=button(&app,&mut tree,"Заменить");
            let stale=click(&mut app,&mut tree,pt,&|m|matches!(m,Message::BoardFieldPicker{request:r,action:Action::Confirm}if *r==request));
            assert_eq!(db.list_board_cards(board).unwrap(),before);
            assert_eq!(db.get_world_object(new.1).unwrap().unwrap(),saved_source);
            assert_eq!(db.get_page(page).unwrap().unwrap(),saved_page);
            let failure_labels=render_at_size(&app,&mut tree,size,Some("copy-stale-failure"));
            eprintln!("after actual rejection: picker={} status={}",app.board_ux.field_picker.is_some(),app.status);
            assert!(app.board_ux.field_picker.is_some(),"failed copy must retain visible field picker and repair instructions, not close into status: {}",app.status);
            assert!(failure_labels.iter().any(|(s,b)|s==&app.status&&b.y>=0.&&b.y+b.height<=size.height&&b.x>=0.&&b.x+b.width<=size.width),
                "complete repair notice must be rendered inside the window");
            let fresh=app.board_ux.field_picker.as_ref().unwrap().request;
            assert_ne!(fresh,request,"stale button events must not act on refreshed options");
            send(&mut app,stale);assert_eq!(db.list_board_cards(board).unwrap(),before);
            assert_eq!(app.board_ux.field_picker.as_ref().unwrap().request,fresh);
            let pt=button(&app,&mut tree,"Новый порт · Локации");
            click(&mut app,&mut tree,pt,&|m|matches!(m,Message::BoardFieldPicker{request:r,action:Action::Choose(o)}if *r==fresh&&*o==new.1));
            assert_eq!(db.list_board_cards(board).unwrap(),before,"fresh choice still needs explicit overwrite");
            let pt=button(&app,&mut tree,"Отмена");
            click(&mut app,&mut tree,pt,&|m|matches!(m,Message::BoardFieldPicker{request:r,action:Action::Close}if *r==fresh));
            assert!(app.board_ux.field_picker.is_none());assert_eq!(db.list_board_cards(board).unwrap(),before);
            // Real field click, fresh exact source and explicit replacement.
            click(&mut app,&mut tree,dest,&|m|matches!(m,Message::BoardOpenFieldPicker(i,BoardFieldTarget::ConditionContext)if *i==id));
            let reopened=app.board_ux.field_picker.as_ref().unwrap().request;
            let pt=button(&app,&mut tree,"Новый порт · Локации");
            click(&mut app,&mut tree,pt,&|m|matches!(m,Message::BoardFieldPicker{request:r,action:Action::Choose(o)}if *r==reopened&&*o==new.1));
            let pt=button(&app,&mut tree,"Заменить");
            click(&mut app,&mut tree,pt,&|m|matches!(m,Message::BoardFieldPicker{request:r,action:Action::Confirm}if *r==reopened));
            assert!(app.board_ux.field_picker.is_none());
            let after=db.list_board_cards(board).unwrap();assert_eq!(after.len(),1);
            let mut exact=before[0].clone();exact.extra_json=after[0].extra_json.clone();assert_eq!(after[0],exact);
            let copied=BoardFields::read(&after[0].extra_json).unwrap().condition_context.unwrap();
            assert_eq!(copied.name,saved_source.name);assert_eq!(copied.short_description,saved_source.short_description);
            assert!(after[0].linked_object_id.is_none());
            db.update_world_object(new.1,&WorldObjectPatch{name:Some("Другой порт".into()),..Default::default()}).unwrap();
            app.load_graph();assert_eq!(db.list_board_cards(board).unwrap(),after);assert_eq!(app.graph_cards,after);
            assert_eq!(db.get_page(page).unwrap().unwrap(),saved_page);
            render_at_size(&app,&mut tree,size,Some("copy-stale-success"));
            // Stale destination is never rebound silently: old target picker
            // closes only, and the other writer's saved title is untouched.
            select(&mut app,old.0,false);drag(&mut app,&mut tree,&old.2,old.1,dest);
            let request=app.board_ux.field_picker.as_ref().unwrap().request;
            db.update_board_card(id,&writer_world_core::models::BoardCardPatch{title:Some("Другая проверка".into()),..Default::default()}).unwrap();
            let externally_changed=db.list_board_cards(board).unwrap();
            let pt=button(&app,&mut tree,"Заменить");
            click(&mut app,&mut tree,pt,&|m|matches!(m,Message::BoardFieldPicker{request:r,action:Action::Confirm}if *r==request));
            assert_eq!(db.list_board_cards(board).unwrap(),externally_changed);
            let closed_only=app.board_ux.field_picker.as_ref().expect("safe close-only picker").request;
            assert_ne!(closed_only,request);
            let labels=render_at_size(&app,&mut tree,size,Some("copy-stale-target"));
            assert!(labels.iter().any(|(s,b)|s==&app.status&&b.y>=0.&&b.y+b.height<=size.height&&b.x>=0.&&b.x+b.width<=size.width));
            assert!(!labels.iter().any(|(s,_)|s=="Заменить"||s=="Поиск по названию или категории"));
            send(&mut app,Message::BoardFieldPicker{request:closed_only,action:Action::Choose(old.1)});
            assert_eq!(db.list_board_cards(board).unwrap(),externally_changed);
            let pt=button(&app,&mut tree,"Отмена");
            click(&mut app,&mut tree,pt,&|m|matches!(m,Message::BoardFieldPicker{request:r,action:Action::Close}if *r==closed_only));
            assert!(app.board_ux.field_picker.is_none());assert_eq!(db.list_board_cards(board).unwrap(),externally_changed);
        });
    }

    #[test]
    fn actual_world_field_picker_distinguishes_same_named_sources_and_preserves_snapshots(){
        use crate::board_field_ui::Action;
        use writer_world_core::board_fields::{BoardFields,BoardFieldTarget,WorldSnapshot};
        let(dir,path,page,space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("field-copy-identity.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();
            let cat=objects[0].0;
            let name="Двойник QA";
            let mut sources=Vec::new();
            for (i,desc) in ["Северный архивариус","Южный лекарь"].iter().enumerate(){
                let id=db.create_world_object(cat,name).unwrap();
                let img=dir.path().join(format!("portrait-{i}.png"));
                image::RgbaImage::from_pixel(8,12,image::Rgba([30+i as u8*150,60,90,255])).save(&img).unwrap();
                let asset=db.add_asset(&img).unwrap();
                db.update_world_object(id,&WorldObjectPatch{
                    short_description:Some(desc.to_string()),description:Some(format!("Полное описание {i}")),
                    image_path:Some(asset),extra_json:Some(format!(r#"{{"variant":{i}}}"#)),..Default::default()
                }).unwrap();
                sources.push(db.get_world_object(id).unwrap().unwrap());
            }
            let long_category=format!("Длинная категория {}", "Широкое название ".repeat(8));
            let long_cat=db.create_category(&long_category).unwrap();
            let long_name=format!("{name} {}", "Широкое название ".repeat(10));
            let long_id=db.create_world_object(long_cat,&long_name).unwrap();
            let long_source=db.get_world_object(long_id).unwrap().unwrap();
            let mut app=open(&path);let size=Size::new(1500.,800.);let win=app.main_window_id.unwrap();
            send(&mut app,Message::WindowResized(win,size.width,size.height));
            send(&mut app,Message::TreeSelect(space));let board=app.board_file_drop_scope().unwrap().board;
            let id=db.create_board_card(board,"Проверка","condition",75.,75.).unwrap();
            app.load_graph();app.board_zoom=1.;app.graph_offset=(0.,0.);
            let mut tree=Tree::empty();
            let card=app.graph_cards.iter().find(|c|c.id==id).unwrap();
            let field=Point::new(card.x as f32+card_size(card).width/2.,card.y as f32+card_size(card).height/2.);
            let probe=Point::new(800.,420.);
            let messages=dispatch_event_at_size(&mut app,&mut tree,size,probe,Event::Window(iced::window::Event::FileDropped(dir.path().join("unused.txt"))));
            let(x,y)=messages.iter().find_map(|m|match m{Message::BoardTextFileDropped{x,y,..}=>Some((*x,*y)),_=>None}).unwrap();
            let dest=Point::new(probe.x-x as f32+field.x,probe.y-y as f32+field.y);
            let settle=|a:&mut App|send(a,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
            let click=|app:&mut App,tree:&mut Tree,point:Point|{
                let mut out=Vec::new();
                for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(event)){out.push(m.clone());send(app,m);}
                }
                settle(app);out
            };
            let button=|app:&App,tree:&mut Tree,name:&str|{
                render_at_size(app,tree,size,None).into_iter().rev()
                    .find(|(s,b)|s==name&&b.x>=0.&&b.x+b.width<=size.width&&b.y>=0.&&b.y+b.height<=size.height)
                    .unwrap_or_else(||panic!("actual button missing {name:?}")).1.center()
            };
            let open_picker=|app:&mut App,tree:&mut Tree|{
                assert!(click(app,tree,dest).iter().any(|m|matches!(m,Message::BoardOpenFieldPicker(i,BoardFieldTarget::ConditionContext)if *i==id)));
            };
            let search=|app:&mut App,tree:&mut Tree|{
                let pt=button(app,tree,"Поиск по названию или категории");
                let click_messages=click(app,tree,pt);
                assert!(app.board_ux.field_picker.is_some(),"search mouse release must not dismiss picker: {click_messages:?}");
                let mut expected=String::new();
                for ch in name.chars(){
                    expected.push(ch);
                    let key=keyboard::Key::Character(ch.to_string().into());
                    let msgs=dispatch_event_at_size(app,tree,size,pt,Event::Keyboard(keyboard::Event::KeyPressed{
                        key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(keyboard::key::Code::KeyU),
                        location:keyboard::Location::Standard,modifiers:keyboard::Modifiers::empty(),text:Some(ch.to_string().into())}));
                    assert!(msgs.iter().any(|m|matches!(m,Message::BoardFieldPicker{action:Action::Search(q),..} if q==&expected)),"actual search {expected:?} at {pt:?}: {msgs:?}");
                    for m in msgs{send(app,m);}settle(app);
                }
            };
            let initial=db.list_board_cards(board).unwrap();
            let page_before=db.get_page(page).unwrap().unwrap();
            let mut missing=0;
            for (theme,tag) in [(Tool::SetDark,"dark"),(Tool::SetLight,"light")]{
                send(&mut app,Message::Tool(theme)); open_picker(&mut app,&mut tree);render_at_size(&app,&mut tree,size,Some(&format!("field-duplicate-before-search-{tag}")));search(&mut app,&mut tree);
                let labels=render_at_size(&app,&mut tree,size,Some(&format!("field-duplicate-{tag}")));
                eprintln!("duplicate {tag} labels: {:?}",labels.iter().filter(|(s,_)|s.contains(name)||s.contains("архивариус")||s.contains("лекарь")).collect::<Vec<_>>());
                for source in &sources{
                    let identity=format!("#{} · {}",source.id,source.short_description);
                    if !labels.iter().any(|(s,b)|s==&identity&&b.x>=0.&&b.x+b.width<=size.width&&b.y>=0.&&b.y+b.height<=size.height){missing+=1;}
                }
                let long_label=format!("{} · {}",board_cards::clipped_label(&long_name,290.,FONT_UI,false),
                    board_cards::clipped_label(&long_category,120.,FONT_UI,false));
                assert!(long_label.contains('…'));
                let rect=labels.iter().find(|(t,_)|t==&long_label).expect("long choice visible in filtered results").1;
                let modal=app.float_metrics.borrow()[&FloatKind::BoardCard].rect;
                assert!(rect.x>=modal.x&&rect.x+rect.width<=modal.x+modal.width-20.&&rect.y+rect.height<=modal.y+modal.height,
                    "long label within picker gutter: {rect:?}, {modal:?}");
                let pt=button(&app,&mut tree,"Отмена");click(&mut app,&mut tree,pt);
                assert_eq!(db.list_board_cards(board).unwrap(),initial);
            }
            open_picker(&mut app,&mut tree);search(&mut app,&mut tree);
            let outside=Point::new(1050.,600.);
            assert!(click(&mut app,&mut tree,outside).iter().any(|m|matches!(m,Message::BoardFieldPicker{action:Action::Close,..})));
            assert!(app.board_ux.field_picker.is_none());assert_eq!(db.list_board_cards(board).unwrap(),initial);
            assert_eq!(missing,0,"same named World choices must show distinctive actual identities in both themes");
            open_picker(&mut app,&mut tree);search(&mut app,&mut tree);
            let identity=|source:&WorldObject|format!("#{} · {}",source.id,source.short_description);
            let pt=button(&app,&mut tree,&identity(&sources[1]));
            assert!(click(&mut app,&mut tree,pt).iter().any(|m|matches!(m,Message::BoardFieldPicker{action:Action::Choose(i),..}if *i==sources[1].id)));
            let saved=db.list_board_cards(board).unwrap();
            let snapshot=BoardFields::read(&saved[0].extra_json).unwrap().condition_context.unwrap();
            assert_eq!(snapshot,WorldSnapshot::from_world("character",&sources[1]).unwrap());assert!(saved[0].linked_object_id.is_none());
            open_picker(&mut app,&mut tree);search(&mut app,&mut tree);
            let pt=button(&app,&mut tree,&identity(&sources[0]));
            click(&mut app,&mut tree,pt);assert_eq!(db.list_board_cards(board).unwrap(),saved);
            let labels=render_at_size(&app,&mut tree,size,Some("field-duplicate-confirm"));
            assert!(labels.iter().any(|(s,_)|s==&format!("Заменить содержимое поля на «{name}»?")));
            assert!(labels.iter().filter(|(s,_)|s==&identity(&sources[0])).count()>=2,"confirmation must repeat selected identity");
            let pt=button(&app,&mut tree,"Отмена");click(&mut app,&mut tree,pt);
            assert_eq!(db.list_board_cards(board).unwrap(),saved);
            open_picker(&mut app,&mut tree);search(&mut app,&mut tree);
            let pt=button(&app,&mut tree,&identity(&sources[0]));click(&mut app,&mut tree,pt);
            let pt=button(&app,&mut tree,"Заменить");click(&mut app,&mut tree,pt);
            let after=db.list_board_cards(board).unwrap();
            let snapshot=BoardFields::read(&after[0].extra_json).unwrap().condition_context.unwrap();
            assert_eq!(snapshot,WorldSnapshot::from_world("character",&sources[0]).unwrap());
            let mut expected=initial[0].clone();expected.extra_json=after[0].extra_json.clone();assert_eq!(after[0],expected);
            assert_eq!(db.get_world_object(long_id).unwrap().unwrap(),long_source);
            for source in &sources{assert_eq!(db.get_world_object(source.id).unwrap().unwrap(),*source);}
            assert_eq!(db.get_page(page).unwrap().unwrap(),page_before);
            app.load_graph();assert_eq!(app.graph_cards,after);
        });
    }

    #[test]
    fn actual_long_world_categories_remain_one_row_and_exact_context(){
        let(dir,path,page,space,_map,_objects)=fixture();
        crate::settings::with_test_file(dir.path().join("long-category.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();
            let prefix="Запредельно длинная категория ".repeat(5);
            let name_a=format!("{prefix}Альфа");
            let name_b=format!("{prefix}Бета");
            let cat_a=db.create_category(&name_a).unwrap();let cat_b=db.create_category(&name_b).unwrap();
            let obj_a=db.create_world_object(cat_a,"Северный герой QA").unwrap();
            let obj_b=db.create_world_object(cat_b,"Южный герой QA").unwrap();
            let objects_before=[db.get_world_object(obj_a).unwrap().unwrap(),db.get_world_object(obj_b).unwrap().unwrap()];
            let original=db.list_categories().unwrap();let page_before=db.get_page(page).unwrap().unwrap();
            let mut app=open(&path);let win=app.main_window_id.unwrap();
            let mut tree=Tree::empty();let compact=world_cards::name_line(&name_a,128.,FONT_UI);
            assert_eq!(compact,world_cards::name_line(&name_b,128.,FONT_UI));assert!(compact.ends_with('…'));
            let settle=|a:&mut App|send(a,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
            let click=|app:&mut App,tree:&mut Tree,size:Size,point:Point,right:bool|{
                let mut out=Vec::new();
                let button=if right{mouse::Button::Right}else{mouse::Button::Left};
                for event in [mouse::Event::CursorMoved{position:point},mouse::Event::ButtonPressed(button),mouse::Event::ButtonReleased(button)]{
                    for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(event)){out.push(m.clone());send(app,m);}
                }
                settle(app);out
            };
            let button=|app:&App,tree:&mut Tree,size:Size,name:&str|{
                render_at_size(app,tree,size,None).into_iter().rev()
                    .find(|(s,b)|s==name&&b.x>=0.&&b.x+b.width<=size.width&&b.y>=0.&&b.y+b.height<=size.height)
                    .unwrap_or_else(||panic!("actual button missing {name:?}")).1.center()
            };
            let mut unavailable=0;
            for (dark,tag) in [(true,"dark"),(false,"light")]{
                send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                for (width,pane,layout) in [(1500.,360.,"narrow"),(1920.,480.,"expanded")]{
                    let size=Size::new(width,800.);
                    send(&mut app,Message::WindowResized(win,size.width,size.height));
                    set_world_width(&mut app.panes,width,pane);app.world_w=pane;app.fix_pane_sizes(width);settle(&mut app);
                    let labels=render_at_size(&app,&mut tree,size,Some(&format!("category-{tag}-{layout}")));
                    let mut matches:Vec<_>=labels.iter().filter(|(s,b)|s==&compact&&b.x>size.width-pane&&b.x+b.width<size.width-pane+170.).map(|(_,b)|*b).collect();
                    matches.sort_by(|a,b|a.y.total_cmp(&b.y));
                    eprintln!("category {tag}-{layout}: {:?}",labels.iter().filter(|(s,_)|s.starts_with("Запредельно")||s=="Предметы и производство"||s=="Предметы"||s=="Крафты").collect::<Vec<_>>());
                    if matches.len()!=2{unavailable+=1;continue;}
                    assert!((matches[1].y-matches[0].y)<30.&&matches[0].height<21.&&matches[1].height<21.,"category rows expanded: {matches:?}");
                    assert!(labels.iter().any(|(s,b)|s=="Крафты"&&b.y+b.height<=size.height),"production group displaced");
                    let hover=|app:&mut App,tree:&mut Tree,point:Point,expect:&str,stage:&str|{
                        for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(mouse::Event::CursorMoved{position:point})){send(app,m);}
                        let mut el=app.main_view();tree.diff(el.as_widget());let mut r=software();
                        let n=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let vp=Rectangle::with_size(size);
                        let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
                        el.as_widget().draw(tree,&mut r,&theme,&style,Layout::new(&n),mouse::Cursor::Available(point),&vp);
                        {
                            let mut overlay=el.as_widget_mut().overlay(tree,Layout::new(&n),&r,iced::Vector::ZERO).expect("actual category tooltip overlay");
                            let layout=overlay.layout(&r,size);
                            overlay.draw(&mut r,&theme,&style,Layout::new(&layout),mouse::Cursor::Available(point));
                        }
                        let Renderer::Secondary(mut skia)=r else{panic!()};let mut actual=Vec::new();
                        for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                            let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                            if let(Some(name),Some(bounds))=(name,t.visible_bounds()){actual.push((name,bounds*item.transformation()));}
                        }}}
                        assert!(actual.iter().any(|(s,b)|s==expect&&b.width<=360.&&b.x>=0.&&b.x+b.width<=size.width&&b.y>=0.&&b.y+b.height<=size.height),"full category tooltip clipped or missing: {actual:?}");
                        if let Some(dir)=std::env::var_os("WW_DND_FRAME_DIR"){
                            let(w,h)=(size.width as u32,size.height as u32);let mut pic=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
                            let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
                            skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&physical,&[vp],palette.background.base.color,&[]);
                            pic.save_png(PathBuf::from(dir).join(format!("{stage}.png"))).unwrap();
                        }
                    };
                    hover(&mut app,&mut tree,matches[0].center(),&name_a,&format!("category-hover-{tag}-{layout}"));
                    hover(&mut app,&mut tree,matches[1].center(),&name_b,&format!("category-hover-b-{tag}-{layout}"));
                    assert!(click(&mut app,&mut tree,size,matches[0].center(),false).iter().any(|m|matches!(m,Message::CategorySelect(id)if *id==cat_a)));
                    assert_eq!(app.selected_category,Some(cat_a));assert_eq!(app.objects,vec![objects_before[0].clone()]);
                    assert!(click(&mut app,&mut tree,size,matches[1].center(),false).iter().any(|m|matches!(m,Message::CategorySelect(id)if *id==cat_b)));
                    assert_eq!(app.selected_category,Some(cat_b));assert_eq!(app.objects,vec![objects_before[1].clone()]);
                    let labels=render_at_size(&app,&mut tree,size,Some(&format!("category-selected-{tag}-{layout}")));
                    assert!(labels.iter().any(|(s,b)|s.starts_with("Запредельно")&&s.ends_with('…')&&b.x>size.width-pane+170.&&b.height<21.&&b.x+b.width<=size.width),"selected category header must be single row");
                    let right=matches[1].center();send(&mut app,Message::PointerMoved{window_id:win,x:right.x,y:right.y});
                    assert!(click(&mut app,&mut tree,size,right,true).iter().any(|m|matches!(m,Message::CtxOpen(CtxMenu::Category(id))if *id==cat_b)));
                    let pt=button(&app,&mut tree,size,"Переименовать");
                    assert!(click(&mut app,&mut tree,size,pt,false).iter().any(|m|matches!(m,Message::CtxAction(CtxAction::CategoryRename,id)if *id==cat_b)));
                    assert_eq!(app.world_category_name,name_b,"rename must receive full stored name");
                    let req=app.inline_name.as_ref().unwrap().request;
                    send(&mut app,Message::InlineName(req,inline_forms::Action::Input("Не сохранять".into())));
                    let pt=button(&app,&mut tree,size,"Отмена");click(&mut app,&mut tree,size,pt,false);
                    assert_eq!(db.list_categories().unwrap(),original);
                }
            }
            assert_eq!(unavailable,0,"long categories need a compact actual row in both themes and widths");
            assert_eq!(db.list_categories().unwrap(),original);
            assert_eq!(db.get_world_object(obj_a).unwrap().unwrap(),objects_before[0]);
            assert_eq!(db.get_world_object(obj_b).unwrap().unwrap(),objects_before[1]);
            // The unshown suffix is still searchable in the real Board
            // field picker. A category's clipped presentation is not its key.
            use crate::board_field_ui::Action;
            use writer_world_core::board_fields::{BoardFields,BoardFieldTarget,WorldSnapshot};
            let size=Size::new(1920.,800.);
            send(&mut app,Message::TreeSelect(space));
            let board=app.board_file_drop_scope().unwrap().board;
            let id=db.create_board_card(board,"Проверка","condition",75.,75.).unwrap();
            app.load_graph();app.board_zoom=1.;app.graph_offset=(0.,0.);
            let card=app.graph_cards.iter().find(|c|c.id==id).unwrap();
            let field=Point::new(card.x as f32+card_size(card).width/2.,card.y as f32+card_size(card).height/2.);
            let probe=Point::new(800.,420.);
            let messages=dispatch_event_at_size(&mut app,&mut tree,size,probe,Event::Window(iced::window::Event::FileDropped(dir.path().join("unused.txt"))));
            let(x,y)=messages.iter().find_map(|m|match m{Message::BoardTextFileDropped{x,y,..}=>Some((*x,*y)),_=>None}).unwrap();
            let dest=Point::new(probe.x-x as f32+field.x,probe.y-y as f32+field.y);
            assert!(click(&mut app,&mut tree,size,dest,false).iter().any(|m|matches!(m,Message::BoardOpenFieldPicker(i,BoardFieldTarget::ConditionContext)if *i==id)));
            let pt=button(&app,&mut tree,size,"Поиск по названию или категории");
            click(&mut app,&mut tree,size,pt,false);
            let mut query=String::new();
            for ch in "Бета".chars(){
                query.push(ch);let key=keyboard::Key::Character(ch.to_string().into());
                let msgs=dispatch_event_at_size(&mut app,&mut tree,size,pt,Event::Keyboard(keyboard::Event::KeyPressed{
                    key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(keyboard::key::Code::KeyU),
                    location:keyboard::Location::Standard,modifiers:keyboard::Modifiers::empty(),text:Some(ch.to_string().into())}));
                assert!(msgs.iter().any(|m|matches!(m,Message::BoardFieldPicker{action:Action::Search(q),..} if q==&query)),"{msgs:?}");
                for m in msgs{send(&mut app,m);}
            }
            let labels=render_at_size(&app,&mut tree,size,Some("category-hidden-suffix-search"));
            assert!(labels.iter().any(|(s,_)|s.starts_with("Южный герой QA · ")));
            assert!(!labels.iter().any(|(s,_)|s.starts_with("Северный герой QA · ")));
            let target=labels.iter().find(|(s,_)|s.starts_with("Южный герой QA · ")).unwrap().1.center();
            assert!(click(&mut app,&mut tree,size,target,false).iter().any(|m|matches!(m,Message::BoardFieldPicker{action:Action::Choose(i),..}if *i==obj_b)));
            let saved=db.list_board_cards(board).unwrap();
            let copied=BoardFields::read(&saved[0].extra_json).unwrap().condition_context.unwrap();
            assert_eq!(copied,WorldSnapshot::from_world("note",&objects_before[1]).unwrap());assert!(saved[0].linked_object_id.is_none());
            // Save a rename of only the exact second category. Its original
            // full value was previously verified on open/cancel in all themes.
            let mut positions:Vec<_>=render_at_size(&app,&mut tree,size,None).into_iter().filter(|(s,b)|s==&compact&&b.x>1440.&&b.x<1610.).map(|(_,b)|b).collect();
            positions.sort_by(|a,b|a.y.total_cmp(&b.y));assert_eq!(positions.len(),2);
            let right=positions[1].center();send(&mut app,Message::PointerMoved{window_id:win,x:right.x,y:right.y});
            assert!(click(&mut app,&mut tree,size,right,true).iter().any(|m|matches!(m,Message::CtxOpen(CtxMenu::Category(i))if *i==cat_b)));
            let pt=button(&app,&mut tree,size,"Переименовать");click(&mut app,&mut tree,size,pt,false);
            assert_eq!(app.world_category_name,name_b);
            let req=app.inline_name.as_ref().unwrap().request;
            let renamed=format!("{name_b} новая");
            send(&mut app,Message::InlineName(req,inline_forms::Action::Input(renamed.clone())));
            let pt=button(&app,&mut tree,size,"Сохранить");
            assert!(click(&mut app,&mut tree,size,pt,false).iter().any(|m|matches!(m,Message::InlineName(r,inline_forms::Action::Accept)if *r==req)));
            let mut expected=original.clone();expected.iter_mut().find(|c|c.id==cat_b).unwrap().name=renamed;
            assert_eq!(db.list_categories().unwrap(),expected);
            assert_eq!(db.list_board_cards(board).unwrap(),saved);
            assert_eq!(db.get_world_object(obj_a).unwrap().unwrap(),objects_before[0]);
            assert_eq!(db.get_world_object(obj_b).unwrap().unwrap(),objects_before[1]);
            assert_eq!(db.get_page(page).unwrap().unwrap(),page_before);
        });
    }

    #[test]
    fn exact_world_drag_source_rejects_object_and_category_changes_after_press(){
        let(dir,path,_page,space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("drag-source-snapshot.json"),||{
            let mut app=open(&path);let db=ProjectDatabase::open(&path).unwrap();
            send(&mut app,Message::TreeSelect(space));let board=app.board_file_drop_scope().unwrap().board;
            let (category,id,name,kind)=&objects[0];
            select(&mut app,*category,false);let mut tree=Tree::new(app.main_view().as_widget());
            let dest=Point::new(420.,220.);
            let source=label(&app,&mut tree,name).center();move_to(&mut app,&mut tree,source);
            let request=press(&mut app,&mut tree,source,*id);
            assert_eq!(app.world_drag.as_ref().unwrap().kind,*kind);
            db.update_world_object(*id,&WorldObjectPatch{short_description:Some("Изменилось после нажатия".into()),..Default::default()}).unwrap();
            move_to(&mut app,&mut tree,dest);
            assert!(release(&mut app,&mut tree,dest,request).is_some());
            assert!(db.list_board_cards(board).unwrap().is_empty());
            // Only custom category names are mutable; use the fixture's
            // custom category for the separate category-change regression.
            let (category,id,name,_)=objects.last().unwrap();
            select(&mut app,*category,false);
            let source=label(&app,&mut tree,name).center();move_to(&mut app,&mut tree,source);
            let request=press(&mut app,&mut tree,source,*id);
            db.rename_category(*category,"Новая категория").unwrap();
            move_to(&mut app,&mut tree,dest);
            assert!(release(&mut app,&mut tree,dest,request).is_some());
            assert!(db.list_board_cards(board).unwrap().is_empty());
            assert!(app.status.contains("изменились"));
            // A fresh gesture captures the new exact row and may commit.
            app.load_objects(*category);
            assert!(drag(&mut app,&mut tree,name,*id,dest).is_some());
            assert_eq!(db.list_board_cards(board).unwrap().len(),1);
        });
    }

}
