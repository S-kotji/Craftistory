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
    Board { zoom: f32, offset: (f32,f32), guide: bool },
    Map { zoom: f32, offset: (f32,f32) },
}
enum Origin {
    Editor(EditorPickContext),
    Board { space: i64, board: i64 },
    Map(MapWorkspaceTarget),
}
pub(super) struct Gesture {
    pub request: u64,
    pub title: String,
    object: i64,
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
        if matches!(self.role,Role::Target{request,..} if request!=0) && c.is_over(l.bounds()) && c.is_over(*v) {
            return mouse::Interaction::Copy;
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
            || [FloatKind::Publication,FloatKind::ToolGuide,FloatKind::MapRemoval,FloatKind::Shortcuts,FloatKind::InlineName,FloatKind::BoardRename,
                FloatKind::Object,FloatKind::Table,FloatKind::Link,FloatKind::Format,FloatKind::Creation,
                FloatKind::TreeDelete,FloatKind::BoardCard,FloatKind::BoardEdge,FloatKind::BoardDialogue,
                FloatKind::BoardVars,FloatKind::BoardReport].iter().any(|k|self.float_kind_open(*k))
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
        self.world_drag=Some(Gesture{request:self.next_world_drag,title:object.name,object:object_id,epoch,origin,view});
        self.cursor_pos=(origin.x,origin.y);
    }
    pub(super) fn finish_world_drop(&mut self,request:u64,at:DropPoint){
        if !self.world_drag.as_ref().is_some_and(|g|g.request==request){return;}
        let g=self.world_drag.take().unwrap();
        if !g.same_view(self) || !g.travelled(self.cursor_pos) || self.world_drag_blocked(){return;}
        let Some(project)=&self.project else{return};
        let object=match project.db.get_world_object(g.object) {
            Ok(Some(object))=>object,_=>{self.status="Объект больше не существует".into();return;}
        };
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
                let Ok(categories)=project.db.list_categories() else{return};
                let Some(category)=categories.iter().find(|c|c.id==object.category_id) else{return};
                let kind=world_category_card_type(&category.name);
                let mut extra=serde_json::from_str::<Value>(&object.extra_json).unwrap_or_else(|_|json!({}));
                if !extra.is_object(){extra=json!({});}
                extra["short_description"]=Value::String(object.short_description.clone());
                extra["description"]=Value::String(object.description.clone());
                extra["image_path"]=Value::String(object.image_path.clone());
                extra["world_category"]=Value::String(category.name.clone());
                let content=if object.short_description.trim().is_empty(){&object.description}else{&object.short_description};
                match project.db.create_world_linked_card_verified(space,board,&object,&category.name,kind,x,y,content,&extra.to_string()){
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
                let Ok(categories)=project.db.list_categories() else{return};
                let Some(category)=categories.iter().find(|c|c.id==object.category_id) else{return};
                let kind=world_category_card_type(&category.name);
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
        send(&mut app,Message::OpenRecent(0));
        app.show_pages=true;app.show_world=true;app.settings.dark=false;set_dark_mode(false);
        app.world_w=480.;set_world_width(&mut app.panes,SIZE.width,480.);app.fix_pane_sizes(SIZE.width);
        app
    }
    fn render(app:&App,tree:&mut Tree,stage:Option<&str>)->Vec<(String,Rectangle)>{
        let el=app.main_view();tree.diff(el.as_widget());let mut r=software();
        let node=el.as_widget().layout(tree,&r,&layout::Limits::new(SIZE,SIZE));
        let viewport=Rectangle::with_size(SIZE);let theme=app.theme();let palette=theme.extended_palette();
        el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
        let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
        for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
            let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
            if let(Some(name),Some(bounds))=(name,t.visible_bounds()){labels.push((name,bounds*item.transformation()));}
        }}}
        if let (Some(stage),Some(dir))=(stage,std::env::var_os("WW_DND_FRAME_DIR")){
            let(w,h)=(SIZE.width as u32,SIZE.height as u32);let mut pic=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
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
        let mut el=app.main_view();tree.diff(el.as_widget());let r=software();let node=el.as_widget().layout(tree,&r,&layout::Limits::new(SIZE,SIZE));
        let mut out=vec![];let mut sh=Shell::new(&mut out);let mut clip=iced::advanced::clipboard::Null;
        el.as_widget_mut().on_event(tree,Event::Mouse(event),Layout::new(&node),mouse::Cursor::Available(at),&r,&mut clip,&mut sh,&Rectangle::with_size(SIZE));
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
            let painted=render(&app,&mut tree,None);
            let left=app.pane_width(PaneKind::Pages).unwrap_or(0.);let right=SIZE.width-app.pane_width(PaneKind::World).unwrap_or(480.);
            let (_,t)=painted.iter().find(|(t,b)|t==name&&b.x>left&&b.x<right&&b.x.is_finite()&&b.y.is_finite())
                .unwrap_or_else(||panic!("linked card title not painted: {name}, {painted:?}"));
            assert!((t.x-dest.x-14.*app.board_zoom).abs()<2. && (t.y-dest.y-31.*app.board_zoom).abs()<2.,
                "card screen drop mismatch: pointer {dest:?}, title {t:?}, z {}",app.board_zoom);
        }
        let board_before=db.list_board_cards(board).unwrap();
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
        for pos in [Point::new(430.,245.),Point::new(650.,420.)]{
            assert!(drag(&mut app,&mut tree,name,*id,pos).is_some());
        }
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
}
