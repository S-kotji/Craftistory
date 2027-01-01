//! Pointer-driven World references. Source press is resolved from the actual
//! card hitbox, not the last hover event. Only the active canvas can commit.
use super::*;
use crate::i18n_catalog::{UiKey,t,f};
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
            Origin::Board{space,board}=>app.board_file_drop_scope()==Some(FileScope{epoch:self.epoch,space:*space,board:*board}),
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
enum Role { Source { id:i64, epoch:u64, painted_revision:u64 }, Target { request:u64, target:Target } }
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
            Role::Source{id,epoch,painted_revision} if inside && matches!(&e,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)))=>
                c.position().map(|origin|Message::WorldDragStart{object_id:id,epoch,painted_revision,origin}),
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

// Only a blank-canvas import creates a new 360×230 card at this origin
// (both verified storage insertions use that extent). Existing cards and
// manual moves keep their exact dimensions and free-stacking behavior.
fn drop_card_parts(card:&BoardCard,zoom:f32)->[Option<Rectangle>;2] {
    let size=board_adaptive_canvas::footprint(card);
    let body=Rectangle::new(Point::new(card.x as f32*zoom,card.y as f32*zoom),
        Size::new(size.width*zoom,size.height*zoom));
    [Some(body),board_cards::external_title(card,zoom).map(|t|t.rect)]
}

#[derive(Clone,Copy)]
struct DropExclusion {left:f64,right:f64,top:f64,bottom:f64}
impl DropExclusion {
    fn contains(self,x:f64,y:f64)->bool {
        x>self.left&&x<self.right&&y>self.top&&y<self.bottom
    }
}

// For a fixed left edge of the new card, the forbidden y intervals are
// already sorted. Merge overlapping open intervals so their boundary
// (touching is allowed) remains a candidate for the closest free origin.
fn nearest_drop_y(exclusions:&[DropExclusion],x:f64,y:f64,min:f64,max:f64)->Option<f64> {
    let y=y.clamp(min,max);
    let mut run:Option<(f64,f64)>=None;
    let closest=|low:f64,high:f64|match (low>=min,high<=max) {
        (true,true)=>Some(if y-low<high-y{low}else{high}),
        (true,false)=>Some(low),
        (false,true)=>Some(high),
        (false,false)=>None,
    };
    for r in exclusions.iter().filter(|r|x>r.left&&x<r.right) {
        if let Some((low,high))=run {
            if r.top<high {run=Some((low,high.max(r.bottom)));continue;}
            if y>low&&y<high{return closest(low,high);}
            if y<=r.top{return Some(y);}
        }else if y<=r.top{return Some(y);}
        run=Some((r.top,r.bottom));
    }
    if let Some((low,high))=run {
        if y>low&&y<high{return closest(low,high);}
    }
    Some(y)
}

/// Find the nearest clear top-left position in painted screen coordinates.
/// For each existing body/label and each new body/label, their intersection
/// would forbid a rectangle of possible new origins. Between exclusion
/// boundaries, the active vertical intervals do not change; hence the
/// exact nearest safe origin has the requested x or one of those edges.
/// This avoids a grid search, arbitrary rightward drift and zoom-dependent
/// label clipping. Use clearance only if a real overlap requires moving.
fn blank_drop_position(cards:&[BoardCard],kind:&str,(x,y):(f64,f64),zoom:f32,view:Option<(Size,(f32,f32))>)->Option<(f64,f64)> {
    if !x.is_finite()||!y.is_finite()||!zoom.is_finite()||zoom<=0.{return None;}
    let (sx,sy)=((x as f32*zoom) as f64,(y as f32*zoom) as f64);
    if !sx.is_finite()||!sy.is_finite(){return None;}
    let (width,height)=new_story_dimensions(kind).unwrap_or((360.,230.));
    let prototype=BoardCard{card_type:kind.into(),width,height,..Default::default()};
    let incoming=drop_card_parts(&prototype,zoom);
    let mut exclusions=Vec::new();
    for card in cards {
        for old in drop_card_parts(card,zoom).into_iter().flatten(){
            if ![old.x,old.y,old.width,old.height].into_iter().all(f32::is_finite){continue;}
            for new in incoming.into_iter().flatten() {
                exclusions.push(DropExclusion{
                    left:old.x as f64-new.x as f64-new.width as f64,
                    right:old.x as f64+old.width as f64-new.x as f64,
                    top:old.y as f64-new.y as f64-new.height as f64,
                    bottom:old.y as f64+old.height as f64-new.y as f64,
                });
            }
        }
    }
    if !exclusions.iter().any(|r|r.contains(sx,sy)){return Some((x,y));}
    // Small logical-screen gap after moving, to keep antialiased borders
    // and text readable even after conversion back to stored model units.
    const GAP:f64=4.;
    for r in &mut exclusions {r.left-=GAP;r.right+=GAP;r.top-=GAP;r.bottom+=GAP;}
    exclusions.sort_by(|a,b|a.top.total_cmp(&b.top).then(a.bottom.total_cmp(&b.bottom)));
    // A real collision must not create a new card offscreen instead. When
    // the real canvas extent is known, fit every incoming piece inside it,
    // with a small edge margin. Do not pan or zoom the user's board.
    let mut limits=DropExclusion {left:f64::NEG_INFINITY,right:f64::INFINITY,top:f64::NEG_INFINITY,bottom:f64::INFINITY};
    if let Some((size,offset))=view {
        for p in incoming.into_iter().flatten(){
            limits.left=limits.left.max(GAP-offset.0 as f64-p.x as f64);
            limits.right=limits.right.min(size.width as f64-GAP-offset.0 as f64-p.x as f64-p.width as f64);
            limits.top=limits.top.max(GAP-offset.1 as f64-p.y as f64);
            limits.bottom=limits.bottom.min(size.height as f64-GAP-offset.1 as f64-p.y as f64-p.height as f64);
        }
        if limits.left>limits.right||limits.top>limits.bottom{return None;}
    }
    let mut xs=vec![sx.clamp(limits.left,limits.right)];
    xs.extend([limits.left,limits.right].into_iter().filter(|v|v.is_finite()));
    xs.extend(exclusions.iter().flat_map(|r|[r.left,r.right]).filter(|v|*v>=limits.left&&*v<=limits.right));
    xs.sort_by(|a,b|(a-sx).abs().total_cmp(&(b-sx).abs()).then(b.total_cmp(a)));
    xs.dedup();
    let mut best=None::<(f64,f64,f64)>;
    for px in xs {
        let dx=px-sx;
        if best.is_some_and(|(score,_,_)|dx*dx>score){break;}
        let Some(py)=nearest_drop_y(&exclusions,px,sy,limits.top,limits.bottom)else{continue;};
        let score=dx*dx+(py-sy)*(py-sy);
        // Prefer unchanged x for equal distance; thereafter the sorted
        // horizontal order and nearest_drop_y's downward tie break fix
        // the deterministic answer independently of card row order.
        if best.is_none_or(|(old,_,_)|score<old){best=Some((score,px,py));}
    }
    let (_,px,py)=best?;
    let result=(if px==sx{x}else{px/zoom as f64},if py==sy{y}else{py/zoom as f64});
    result.0.is_finite().then_some(result).filter(|r|r.1.is_finite())
}

impl App {
    pub(super) fn world_drag_source<'a>(&self,object:&WorldObject,card:Element<'a,Message>)->Element<'a,Message>{
        let content=mouse_area(card).on_right_press(Message::CtxOpen(CtxMenu::Object(object.id))).into();
        Element::new(PointerWidget{content,role:Role::Source{id:object.id,epoch:self.image_project_epoch,painted_revision:self.world_rows_revision}})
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
        // The scope belongs to the rows actually loaded for this canvas,
        // never a just-read binding that may point at an unseen other board.
        let scope=self.board_ux.loaded_file_scope?;
        (self.project.is_some()&&scope.epoch==self.image_project_epoch&&self.active_space==Some(scope.space)).then_some(scope)
    }
    pub(super) fn board_drop_binding_current(&self,scope:FileScope)->bool{
        self.project.as_ref().is_some_and(|project|{
            project.db.get_page(scope.space).ok().flatten().is_some_and(|page|
                page.node_type=="page"&&page.content==format!("{SPACE_MARK}{}",scope.board))
                &&project.db.get_default_board().ok().flatten().is_some_and(|board|board.id==scope.board)
        })
    }
    fn refresh_stale_blank_drop(&mut self,scope:FileScope){
        let _=self.refresh_board_scope(scope.epoch,Some(scope.space),scope.board);
    }
    pub(super) fn drop_board_text_file(&mut self,scope:FileScope,path:PathBuf,x:f64,y:f64){
        if self.board_file_drop_scope()!=Some(scope) || self.world_drag_blocked()
            || self.drag.is_some() || self.port_from.is_some() || self.ink.has_pending()
            || !x.is_finite() || !y.is_finite() {return;}
        self.clear_world_drop_notice();
        self.board_ux.document_drop_request=self.board_ux.document_drop_request.wrapping_add(1).max(1);
        self.board_ux.document_drop_error_scope=None;
        if !self.board_drop_binding_current(scope){
            self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::WorldTreeDocumentImportWorkspaceChanged);
            self.board_ux.document_drop_error_scope=Some(scope);return;
        }
        if self.graph_cards.iter().any(|c|node_contains(c,Point::new(x as f32,y as f32))){
            self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::WorldTreeDocumentDropOnFreeSpace);
            self.board_ux.document_drop_error_scope=Some(scope);return;
        }
        let result=read_board_text(&path).map_err(|e|(e,false)).and_then(|(title,text)|{
            let project=self.project.as_ref().ok_or_else(||(crate::i18n_notice::Arg::catalog(UiKey::WorldTreeProjectClosed,vec![]),false))?;
            let (x,y)=blank_drop_position(&self.graph_cards,"page",(x,y),self.board_zoom,self.board_viewport.get().map(|size|(size,self.graph_offset)))
                .ok_or_else(||(crate::i18n_notice::Arg::catalog(UiKey::WorldTreeNoBoardSpaceForCard,vec![]),false))?;
            project.db.create_page_card_from_text_snapshot_verified(scope.space,scope.board,&title,&text,x,y,&self.graph_cards)
                .map_err(|e|{let stale=matches!(&e,writer_world_core::Error::Validation(message) if message==writer_world_core::storage::BOARD_DROP_CHANGED);(crate::i18n_core_error::core_error_arg(&e),stale)})
        });
        match result {
            Ok(id)=>{
                if self.refresh_board_scope(scope.epoch,Some(scope.space),scope.board).is_ok(){
                    self.selected=Some(id);self.board_multi.clear();self.selected_edge=None;
                    self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::WorldTreeTextImportedPageCard);
                }else{self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::WorldTreeDocumentImportedOriginalBoard);}
            }
            Err((e,stale))=>{
                if stale{self.refresh_stale_blank_drop(scope);}
                self.set_notice_args(crate::i18n_notice::Kind::General,UiKey::WorldTreeDocumentImportFailed,vec![("e",e)]);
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
    // Keep World board failures in the existing transient, wrapped status
    // treatment instead of clipping the action in the one-line footer.
    // The error owns exactly one board and one attempt, not a generic
    // string prefix that could claim a later unrelated status.
    pub(super) fn board_world_drop_notice(&self)->Option<(FileScope,&str)> {
        let (scope,text)=self.board_ux.world_drop_error.as_ref()?;
        (self.board_file_drop_scope()==Some(*scope)&&self.status==*text).then_some((*scope,text.as_str()))
    }
    pub(super) fn world_drop_status_outside_scope(&self)->bool {
        self.board_ux.world_drop_error.as_ref().is_some_and(|(scope,text)|
            self.status==*text&&self.board_file_drop_scope()!=Some(*scope))
    }
    pub(super) fn clear_world_drop_notice(&mut self) {
        if self.board_ux.world_drop_error.take().is_some_and(|(_,text)|self.status==text) {
            self.status.clear();
        }
    }
    fn begin_world_drop_notice_attempt(&mut self) {
        // Remove the previous panel before initiating a new gesture. The
        // board's origin stays fixed; only its bottom edge may expand.
        self.clear_world_drop_notice();
        self.board_ux.world_drop_notice_request=self.board_ux.world_drop_notice_request.wrapping_add(1).max(1);
    }
    fn world_drop_failure(&mut self,scope:Option<FileScope>,text:impl Into<String>) {
        self.set_notice_arg(crate::i18n_notice::Kind::General,crate::i18n_notice::Arg::literal(text.into()));
        self.record_world_drop_notice(scope);
    }
    fn record_world_drop_notice(&mut self,scope:Option<FileScope>) {
        self.board_ux.world_drop_error=scope.filter(|s|self.board_file_drop_scope()==Some(*s))
            .map(|s|(s,self.status.clone()));
    }
    fn world_drop_failure_key(&mut self,scope:Option<FileScope>,key:UiKey,args:&[(&'static str,&str)]) {
        self.set_notice(crate::i18n_notice::Kind::General,key,args);
        self.board_ux.world_drop_error=scope.filter(|s|self.board_file_drop_scope()==Some(*s))
            .map(|s|(s,self.status.clone()));
    }

    pub(super) fn start_world_drag(&mut self,object_id:i64,epoch:u64,painted_revision:u64,origin:Point){
        if epoch!=self.image_project_epoch{return;}
        let notice_scope=self.board_file_drop_scope();
        if painted_revision!=self.world_rows_revision{
            self.begin_world_drop_notice_attempt();
            self.world_drop_failure_key(notice_scope,UiKey::WorldTreeObjectOrCategoryChangedDrag,&[]);return;
        }
        self.world_drag=None;
        self.clear_docked_tree_drag();
        if epoch!=self.image_project_epoch || self.world_drag_blocked() || self.ink.has_pending() { return; }
        // Detached panels in different native windows do not share pointer
        // coordinates; do not guess a cross-window drop target.
        if self.detached_kinds.contains(&PaneKind::World) || self.detached_kinds.contains(&PaneKind::Editor) {return;}
        self.begin_world_drop_notice_attempt();
        let source=(||{
            let project=self.project.as_ref()?;
            let object=project.db.get_world_object(object_id).ok()??;
            let category=project.db.list_categories().ok()?.into_iter().find(|c|c.id==object.category_id)?;
            if self.selected_category!=Some(object.category_id)||!self.objects.iter().any(|cached|cached==&object)
                ||!self.categories.iter().any(|cached|cached==&category){return None;}
            Some((object,category))
        })();
        let Some((object,category))=source else{
            self.refresh_world();self.world_drop_failure_key(notice_scope,UiKey::WorldTreeObjectOrCategoryChangedDrag,&[]);return;
        };
        let Some(project)=&self.project else{return};
        let kind=world_category_card_type(&category.name).to_owned();
        let view=match self.active_tab(){
            TabKind::Editor=>{
                if self.ink.mode() || self.page_conflict_needed || self.page_recovery_needed {return;}
                let Some(context)=self.editor_pick_context() else{return};
                Origin::Editor(context)
            }
            TabKind::Board=>{
                if self.board_preview.is_some() || self.drag.is_some() || self.port_from.is_some(){return;}
                let Some(scope)=self.board_file_drop_scope() else{return};
                if !self.board_drop_binding_current(scope){
                    self.world_drop_failure_key(Some(scope),UiKey::WorldTreeBoardChangedReopen,&[]);return;
                }
                Origin::Board{space:scope.space,board:scope.board}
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
            let scope=match &g.view{Origin::Board{space,board}=>Some(FileScope{epoch:g.epoch,space:*space,board:*board}),_=>None};
            self.refresh_world();
            self.world_drop_failure_key(scope,UiKey::WorldTreeObjectOrCategoryChangedDrag,&[]);return;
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
                    self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::WorldTreeNestedLinkForbidden);return;
                }
                self.editor.set_visual_cursor(caret,false);
                let url=format!("writerworld-world://{}",object.id);
                let color=self.link_color(&url);
                self.editor.insert_link(&url,&object.name);
                if let Some(color)=color {self.editor.color_last_link(object.name.chars().count(),color);}
                self.goal_x=None;self.link_hover=None;
                self.set_notice(crate::i18n_notice::Kind::General,UiKey::WorldTreeWorldLinkInserted,&[("p0",&format!("{}",object.name))]);
            }
            (Origin::Board{space,board},DropPoint::Board{x,y})=>{
                if self.board_preview.is_some() || self.drag.is_some() || self.port_from.is_some(){return;}
                let scope=FileScope{epoch:g.epoch,space,board};
                if !self.board_drop_binding_current(scope){self.world_drop_failure_key(Some(scope),UiKey::WorldTreeBoardChangedReopen,&[]);return;}
                let point=Point::new(x as f32,y as f32);
                if let Some(expected)=self.graph_cards.iter().rev().find(|c|node_contains(c,point)).cloned(){
                    let Some(target)=board_cards::hit_world_field(&expected,point) else{
                        if let Some(target)=board_adaptive_canvas::drop_target(&expected,point){
                            if let Err(error)=self.attach_adaptive_drop(scope,expected,object,category,target){
                                self.set_notice_arg(crate::i18n_notice::Kind::General,error);
                                self.board_ux.world_drop_error=(self.board_file_drop_scope()==Some(scope))
                                    .then(||(scope,self.status.clone()));
                            }
                        }else{
                            self.world_drop_failure_key(Some(scope),UiKey::WorldTreeWorldDropHint,&[]);
                        }
                        return;
                    };
                    if !target.accepts(&expected.card_type,kind) {
                        self.set_notice_args(crate::i18n_notice::Kind::General,UiKey::WorldTreeObjectIncompatibleWithField,
                            vec![("p0",crate::i18n_notice::Arg::catalog(board_cards::field_target_key(target),vec![]))]);
                        self.board_ux.world_drop_error=(self.board_file_drop_scope()==Some(scope))
                            .then(||(scope,self.status.clone()));return;
                    }
                    let fields=match writer_world_core::board_fields::BoardFields::read(&expected.extra_json) {
                        Ok(fields)=>fields,Err(e)=>{self.set_notice_args(crate::i18n_notice::Kind::General,UiKey::WorldTreeFillFieldFailed,vec![("e",crate::i18n_core_error::validation_arg(&e.0))]);self.record_world_drop_notice(Some(scope));return;}
                    };
                    let choice=board_field_ui::Choice{object,category:category.name.clone(),display_category:world_form::category_label(&category).to_owned(),kind};
                    let occupied=fields.target_is_occupied(target)||(matches!(target,writer_world_core::board_fields::BoardFieldTarget::ItemImage|writer_world_core::board_fields::BoardFieldTarget::OrganizationEmblem)
                        &&expected.linked_object_type=="world"&&expected.linked_object_id.is_some()
                        &&self.graph_image_handles.get(&expected.id).is_some_and(|im|im.1.0>0&&im.1.1>0));
                    if occupied {
                        let previous=self.status.clone();
                        self.begin_board_field_picker(expected,target,Some(choice));
                        // The open picker owns its own feedback; only a
                        // failure to open belongs in the board drop notice.
                        if self.board_ux.field_picker.is_none()&&self.status!=previous {
                            self.record_world_drop_notice(Some(scope));
                        }
                    }else if self.copy_board_field(space,&expected,target,choice,false).is_err(){
                        self.record_world_drop_notice(Some(scope));
                    }
                    return;
                }
                let (kind,content,extra)=world_mirror_fields(&object,&category.name,None);
                let Some((x,y))=blank_drop_position(&self.graph_cards,kind,(x,y),self.board_zoom,self.board_viewport.get().map(|size|(size,self.graph_offset)))else{
                    self.world_drop_failure_key(Some(scope),UiKey::WorldTreeNoBoardSpaceForCard,&[]);return;
                };
                match project.db.create_world_linked_card_snapshot_verified(space,board,&object,&category.name,kind,x,y,&content,&extra,&self.graph_cards){
                    Ok(id)=>{
                        if self.refresh_board_scope(scope.epoch,Some(space),board).is_ok(){
                            self.selected=Some(id);self.board_multi.clear();self.selected_edge=None;
                            self.set_notice(crate::i18n_notice::Kind::General,UiKey::WorldTreeWorldLinkedCardAdded,&[("p0",&format!("{}",object.name))]);
                        }else{self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::WorldTreeLinkedCardAddedOriginalBoard);}
                    }
                    Err(error)=>{
                        if matches!(&error,writer_world_core::Error::Validation(message) if message==writer_world_core::storage::BOARD_DROP_CHANGED){
                            self.refresh_stale_blank_drop(scope);
                        }
                        self.set_notice_args(crate::i18n_notice::Kind::General,UiKey::WorldTreeCreateLinkedCardFailed,vec![("error",crate::i18n_core_error::core_error_arg(&error))]);self.record_world_drop_notice(Some(scope));
                    },
                }
            }
            (Origin::Map(target),DropPoint::Map{x,y})=>{
                if self.current_map_target().as_ref()!=Some(&target) || self.map_drag.is_some()
                    || self.map_studio.renaming.is_some() || !self.map_drawing_points.is_empty(){return;}
                if !writer_world_core::map_model::MARKER_KINDS.iter().any(|(_,k)|*k==kind) {
                    self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::WorldTreeCategoryNoMapMarker);return;
                }
                if !self.map_mutation_allowed(){return;}
                let before=self.map.markers.len();
                let Some(id)=self.map.add_world_marker(&object.name,kind,x,y,object.id) else{return};
                if !self.save_map(){self.map.markers.truncate(before);return;}
                self.refresh_map_world_object_names();self.map_context_select(id);
                self.set_notice(crate::i18n_notice::Kind::General,UiKey::WorldTreeWorldLinkedMarkerAdded,&[("p0",&format!("{}",object.name))]);
            }
            _=>{}
        }
    }
}

fn read_board_text(path:&std::path::Path)->Result<(String,String),crate::i18n_notice::Arg>{
    use crate::i18n_notice::Arg;
    use std::{fs,io::Read};
    use writer_world_core::board_fields::{decode_page_text,MAX_TEXT_BYTES};
    let ext=path.extension().and_then(|s|s.to_str()).unwrap_or_default();
    if !ext.eq_ignore_ascii_case("txt")&&!ext.eq_ignore_ascii_case("md"){return Err(Arg::catalog(UiKey::WorldTreeTextFileTypesSupported,vec![]));}
    let max=MAX_TEXT_BYTES+3;
    let metadata=fs::symlink_metadata(path).map_err(|e|Arg::literal(e.to_string()))?;
    if !metadata.file_type().is_file(){return Err(Arg::catalog(UiKey::WorldTreeFileNotTextDocument,vec![]));}
    if metadata.len()>max as u64{return Err(Arg::catalog(UiKey::WorldTreeDocumentTooLarge,vec![]));}
    let file=fs::File::open(path).map_err(|e|Arg::literal(e.to_string()))?;
    let metadata=file.metadata().map_err(|e|Arg::literal(e.to_string()))?;
    if !metadata.is_file(){return Err(Arg::catalog(UiKey::WorldTreeInvalidTextDocument,vec![]));}
    if metadata.len()>max as u64{return Err(Arg::catalog(UiKey::WorldTreeDocumentTooLarge,vec![]));}
    let mut bytes=Vec::with_capacity(metadata.len() as usize);
    file.take(max as u64+1).read_to_end(&mut bytes).map_err(|e|Arg::literal(e.to_string()))?;
    if bytes.strip_prefix(&[0xEF,0xBB,0xBF]).unwrap_or(&bytes).len()>MAX_TEXT_BYTES {
        return Err(Arg::catalog(UiKey::WorldTreeDocumentTooLarge,vec![]));
    }
    let text=decode_page_text(&bytes).map_err(|e|crate::i18n_core_error::validation_arg(&e.0))?;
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
    // Locate the actual scrollable viewport, not an absolute position from
    // the old top-left popup placement. Layout updates its opening metrics.
    fn card_form_viewport(app:&App,tree:&mut Tree,size:Size)->Rectangle {
        let view=app.main_view();tree.diff(view.as_widget());let r=software();
        let node=view.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let origin=app.measured_float_origin(FloatKind::BoardCard);
        let height=(app.window_h*0.27).clamp(112.,265.);
        let expected=(origin.0+20.,origin.1+52.);
        fn walk(l:Layout<'_>,expected:(f32,f32),height:f32,out:&mut Vec<Rectangle>){
            let b=l.bounds();
            if (b.x-expected.0).abs()<0.2&&(b.y-expected.1).abs()<0.2
                &&(b.width-460.).abs()<0.2&&(b.height-height).abs()<0.2 {out.push(b);}
            for c in l.children(){walk(c,expected,height,out);}
        }
        let mut found=Vec::new();walk(Layout::new(&node),expected,height,&mut found);
        let b=*found.first().unwrap_or_else(||panic!("actual card form scroll viewport missing: {origin:?}, {height}"));
        assert!(found.iter().all(|r|*r==b));
        assert!(b.x>=0.&&b.y>=0.&&b.x+b.width<=size.width&&b.y+b.height<=size.height);
        b
    }
    fn card_form_row_visible(view:Rectangle,row:Rectangle)->bool {
        row.y>=view.y+1.&&row.y+row.height<=view.y+view.height-2.
            &&row.x>=view.x&&row.x+row.width<=view.x+view.width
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
        // A linked character's right-hand body is an explicit append
        // affordance, not its portrait field and never a second card.
        let local=Point::new(size.width*0.8,size.height*0.75);
        let model=Point::new(x as f32+local.x,y as f32+local.y);
        assert!(node_contains(card,model));
        assert_eq!(board_cards::hit_world_field(card,model),None);
        let body=Point::new(first.x+local.x*zoom,first.y+local.y*zoom);
        assert!(drag(&mut app,&mut tree,name,*id,body).is_some());
        let with_adaptive=db.list_board_cards(board).unwrap();assert_eq!(with_adaptive.len(),1);
        let fields=writer_world_core::board_adaptive::AdaptiveFields::read(&with_adaptive[0].extra_json).unwrap();
        assert_eq!(fields.world_references().collect::<Vec<_>>(),vec![(1,*id)]);
        let mut unchanged=with_adaptive[0].clone();unchanged.extra_json=initial[0].extra_json.clone();assert_eq!(unchanged,initial[0]);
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
            let original_locale=app.settings.language;
            for locale in crate::i18n::Locale::ALL{
                app.settings.language=locale;
                let projected=app.display_notice(&notice);
                assert_eq!(app.board_document_drop_notice(),Some((scope,notice.as_str())));
                assert_eq!(app.status,notice,"locale must not replace the canonical dismissal identity");
                let painted=render_at_size(&app,&mut tree,size,None);
                assert!(painted.iter().any(|(s,_)|s==&projected),"missing projected document error {locale:?}");
                if locale!=crate::i18n::Locale::Ru{assert_ne!(projected,notice);}
            }
            app.settings.language=original_locale;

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

    #[test]
    fn actual_document_native_scroll_and_multilingual_roundtrip(){
        use writer_world_core::board_fields::BoardFields;
        let(dir,path,page,space,_map,_objects)=fixture();
        crate::settings::with_test_file(dir.path().join("document-scroll-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();let saved_page=db.get_page(page).unwrap().unwrap();let saved_space=db.get_page(space).unwrap().unwrap();
            let board:i64=saved_space.content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
            let filename=format!("Записка-{}-日本語-ΑΩ-Конец","архив".repeat(15));
            let file=dir.path().join(format!("{filename}.md"));
            let document=(0..60).map(|i|format!("Строка {i:02} — письмо 日本語 αβ.  ")).collect::<Vec<_>>().join("\r\n")+"\r\n\r\n";
            std::fs::write(&file,document.as_bytes()).unwrap();let mut expected=document.replace("\r\n","\n");
            fn editor_rows(app:&App,tree:&mut Tree,size:Size)->(Rectangle,Vec<(usize,String)>){
                let el=app.main_view();tree.diff(el.as_widget());let mut r=software();let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let viewport=Rectangle::with_size(size);let theme=app.theme();let palette=theme.extended_palette();
                el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
                let Renderer::Secondary(mut skia)=r else{panic!()};let mut found=None;
                for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){if let RenderedText::Editor{editor,..}=t{if let Some(ed)=editor.upgrade(){if ed.buffer().lines.len()>50{let r=t.visible_bounds().expect("visible editor")*item.transformation();let rows=ed.buffer().layout_runs().map(|run|(run.line_i,run.text.to_owned())).collect::<Vec<_>>();found=Some((r,rows));}}}}}}
                found.expect("actual rendered document editor")
            }
            for (size,dark,tag) in [(Size::new(1500.,800.),true,"dark"),(Size::new(1920.,900.),false,"light")]{
                let mut app=open(&path);let win=app.main_window_id.unwrap();send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));send(&mut app,Message::TreeSelect(space));app.board_zoom=1.;app.graph_offset=(0.,0.);
                let scope=app.board_file_drop_scope().unwrap();let mut tree=Tree::empty();let at=Point::new(500.,220.);
                let click=|app:&mut App,tree:&mut Tree,point:Point,predicate:&dyn Fn(&Message)->bool|{let mut seen=false;for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(e)){seen|=predicate(&m);send(app,m);}}send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));assert!(seen,"actual click missing {point:?}");};
                let button=|app:&App,tree:&mut Tree,label:&str|render_at_size(app,tree,size,None).into_iter().rev().find(|(s,b)|s==label&&b.x>=0.&&b.y>=0.&&b.x+b.width<=size.width&&b.y+b.height<=size.height).expect("painted button").1.center();
                if dark{let messages=dispatch_event_at_size(&mut app,&mut tree,size,at,Event::Window(iced::window::Event::FileDropped(file.clone())));assert!(messages.iter().any(|m|matches!(m,Message::BoardTextFileDropped{scope:s,..}if *s==scope)));for m in messages{send(&mut app,m);}}
                let rows=db.list_board_cards(board).unwrap();assert_eq!(rows.len(),1);let card=rows[0].clone();assert_eq!(card.title,filename);assert_eq!(card.card_type,"page");assert_eq!(card.content,if dark{document.clone()}else{expected.clone()});
                let msgs=dispatch_event_at_size(&mut app,&mut tree,size,Point::new(600.,290.),Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));assert!(msgs.iter().any(|m|matches!(m,Message::BoardContextAt{menu:CtxMenu::BoardCard(i),..}if *i==card.id)),"{msgs:?}");for m in msgs{send(&mut app,m);}send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let p=button(&app,&mut tree,"Текст и свойства");click(&mut app,&mut tree,p,&|m|matches!(m,Message::BoardContextEdit{id,rename:false,..}if *id==card.id));
                assert_eq!(board_dialogue_edit::plain_text(&app.card_edit.as_ref().unwrap().content),expected);
                render_at_size(&app,&mut tree,size,Some(&format!("{tag}-page-top")));let (editor,top)=editor_rows(&app,&mut tree,size);assert_eq!(top[0].0,0);
                let float=app.float_metrics.borrow()[&FloatKind::BoardCard].rect;
                assert!((float.center_x()-size.width/2.).abs()<0.1&&(float.center_y()-size.height/2.).abs()<0.1);
                let save_at=button(&app,&mut tree,"Сохранить");let close_at=button(&app,&mut tree,"Закрыть");
                eprintln!("{tag}: long document visible {} rows, {:.1}px editor, panel {float:?}",top.len(),editor.height);
                assert!(top.len()>=16&&editor.height>=240.,"long Page must offer a genuinely larger editor: {editor:?}, {} rows",top.len());
                let zoom=app.board_zoom;let offset=app.graph_offset;let point=editor.center();
                for _ in 0..4{let messages=dispatch_event_at_size(&mut app,&mut tree,size,point,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Lines{x:0.,y:-2.}}));assert!(messages.iter().any(|m|matches!(m,Message::BoardDialogueEdit{action:board_dialogue_edit::Action::Content(text_editor::Action::Scroll{..}),..})),"wheel must reach the actual document editor: {messages:?}");for m in messages{send(&mut app,m);}}
                let (scrolled,visible)=editor_rows(&app,&mut tree,size);eprintln!("{tag}: document editor {editor:?}, before row {}, wheel row {}, zoom {zoom}",top[0].0,visible[0].0);assert!(visible[0].0>20,"wheel did not reach later authored text");assert_eq!(editor,scrolled);assert_eq!(app.board_zoom,zoom);assert_eq!(app.graph_offset,offset);
                render_at_size(&app,&mut tree,size,Some(&format!("{tag}-page-scrolled")));
                let at=Point::new(scrolled.x+20.,scrolled.y+20.);click(&mut app,&mut tree,at,&|m|matches!(m,Message::BoardDialogueEdit{action:board_dialogue_edit::Action::Content(_),..}));
                let row=app.card_edit.as_ref().unwrap().content.cursor_position().0;assert!(row>=visible[0].0&&row<=visible.last().unwrap().0,"mouse caret must follow the scrolled text, got {row}");
                let home=Key::Named(Named::Home);let ch=if dark{'Ж'}else{'文'};
                for(key,physical,text)in [(home,keyboard::key::Code::Home,None),(Key::Character(ch.to_string().into()),keyboard::key::Code::KeyU,Some(ch.to_string().into()))]{let messages=dispatch_event_at_size(&mut app,&mut tree,size,at,Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(physical),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text}));assert!(messages.iter().any(|m|matches!(m,Message::BoardDialogueEdit{action:board_dialogue_edit::Action::Content(_),..})));for m in messages{send(&mut app,m);}}
                let byte=expected.split_inclusive('\n').take(row).map(str::len).sum();expected.insert(byte,ch);assert_eq!(board_dialogue_edit::plain_text(&app.card_edit.as_ref().unwrap().content),expected,"mouse edit must modify only the scrolled authored row");render_at_size(&app,&mut tree,size,Some(&format!("{tag}-page-edited")));
                assert_eq!(app.float_metrics.borrow()[&FloatKind::BoardCard].rect,float);assert_eq!(button(&app,&mut tree,"Сохранить"),save_at);assert_eq!(button(&app,&mut tree,"Закрыть"),close_at);
                let p=button(&app,&mut tree,"Сохранить");click(&mut app,&mut tree,p,&|m|matches!(m,Message::BoardCardEditScoped{action,..}if matches!(action.as_ref(),Message::CardEditSave)));assert!(app.card_edit.is_none());let saved=db.list_board_cards(board).unwrap();assert_eq!(saved.len(),1);assert_eq!(saved[0].content,expected);assert_eq!(BoardFields::read(&saved[0].extra_json).unwrap().page_text.as_deref(),Some(expected.as_str()));let mut unchanged=card;unchanged.content=expected.clone();unchanged.extra_json=saved[0].extra_json.clone();assert_eq!(saved[0],unchanged);assert_eq!(db.get_page(page).unwrap().unwrap(),saved_page);assert_eq!(db.get_page(space).unwrap().unwrap(),saved_space);assert_eq!(std::fs::read(&file).unwrap(),document.as_bytes());
            }
            let reopened=ProjectDatabase::open(&path).unwrap();assert_eq!(reopened.list_board_cards(board).unwrap()[0].content,expected);
        });
    }

    #[test]
    fn actual_document_editor_compact_opening_resize_and_adaptive_fields(){
        use writer_world_core::{board_fields::BoardFields,board_adaptive::{AdaptiveFields,AdaptiveValue}};
        let(dir,path,_page,space,_map,_objects)=fixture();
        crate::settings::with_test_file(dir.path().join("document-layout-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
            let short="Краткая записка.";let long=(0..60).map(|i|format!("Текст {i:02} — письмо.")).collect::<Vec<_>>().join("\n")+"\n\n";
            let page=db.create_board_card(board,"Документ с полями","page",60.,60.).unwrap();let small=db.create_board_card(board,"Краткая страница","page",430.,60.).unwrap();let note=db.create_board_card(board,"Заметка","note",60.,360.).unwrap();
            let mut fields=AdaptiveFields::default();let mut last=0;
            for i in 0..5{last=fields.add_empty(format!("Поле документа {i:02}")).unwrap();fields.set_text(last,format!("Значение поля {i:02}")).unwrap();}
            let raw=fields.write(&BoardFields{page_text:Some(long.clone()),..Default::default()}.write(r#"{"legacy":{"check":17}}"#).unwrap()).unwrap();
            db.update_board_card(page,&BoardCardPatch{content:Some(long.clone()),extra_json:Some(raw),..Default::default()}).unwrap();
            db.update_board_card(small,&BoardCardPatch{content:Some(short.into()),extra_json:Some(BoardFields{page_text:Some(short.into()),..Default::default()}.write("{}").unwrap()),..Default::default()}).unwrap();
            db.update_board_card(note,&BoardCardPatch{content:Some(short.into()),..Default::default()}).unwrap();
            let cards=db.list_board_cards(board).unwrap();let mut app=open(&path);let win=app.main_window_id.unwrap();let min=Size::new(1500.,800.);let big=Size::new(1920.,900.);
            send(&mut app,Message::WindowResized(win,min.width,min.height));send(&mut app,Message::Tool(Tool::SetDark));send(&mut app,Message::TreeSelect(space));app.board_zoom=1.;app.graph_offset=(0.,0.);
            let mut tree=Tree::empty();
            let click=|app:&mut App,tree:&mut Tree,size:Size,point:Point,predicate:&dyn Fn(&Message)->bool|{let mut seen=false;for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(e)){seen|=predicate(&m);send(app,m);}}send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));assert!(seen,"actual click missing {point:?}");};
            let button=|app:&App,tree:&mut Tree,size:Size,label:&str|render_at_size(app,tree,size,None).into_iter().rev().find(|(s,b)|s==label&&b.x>=0.&&b.y>=0.&&b.x+b.width<=size.width&&b.y+b.height<=size.height).expect("painted button").1.center();
            let open_card=|app:&mut App,tree:&mut Tree,size:Size,id:i64|{
                render_at_size(app,tree,size,None);let board_size=app.board_viewport.get().unwrap();let zones=crate::toolbar_dropdown::tests::geometry(app,tree,size).0;
                let canvas=zones.iter().copied().find(|r|(r.width-board_size.width).abs()<0.1&&(r.height-board_size.height).abs()<0.1&&r.y>90.).unwrap();
                let c=app.graph_cards.iter().find(|c|c.id==id).unwrap();let local=graph_model_to_screen(Point::new(c.x as f32+60.,c.y as f32+60.),app.board_zoom,app.graph_offset);let at=Point::new(canvas.x+local.x,canvas.y+local.y);
                let msgs=dispatch_event_at_size(app,tree,size,at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));assert!(msgs.iter().any(|m|matches!(m,Message::BoardContextAt{menu:CtxMenu::BoardCard(i),..}if *i==id)),"{msgs:?}");for m in msgs{send(app,m);}send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let at=button(app,tree,size,"Текст и свойства");click(app,tree,size,at,&|m|matches!(m,Message::BoardContextEdit{id:i,rename:false,..}if *i==id));assert_eq!(app.card_edit.as_ref().unwrap().id,id);
            };
            let close=|app:&mut App,tree:&mut Tree,size:Size|{let p=button(app,tree,size,"Закрыть");click(app,tree,size,p,&|m|matches!(m,Message::CardEditCancel)||matches!(m,Message::BoardCardEditScoped{action,..}if matches!(action.as_ref(),Message::CardEditCancel)));assert!(app.card_edit.is_none());};
            let measured=|app:&App,tree:&mut Tree,size:Size,tag:Option<&str>|{render_at_size(app,tree,size,tag);let m=app.float_metrics.borrow()[&FloatKind::BoardCard];assert_eq!(m.host,size);assert!(m.rect.x>=0.&&m.rect.y>=0.&&m.rect.x+m.rect.width<=size.width+0.01&&m.rect.y+m.rect.height<=size.height+0.01);m.rect};
            let editor=|app:&App,tree:&mut Tree,size:Size,first:&str|{
                let el=app.main_view();tree.diff(el.as_widget());let mut r=software();let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let viewport=Rectangle::with_size(size);let theme=app.theme();let palette=theme.extended_palette();el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
                let Renderer::Secondary(mut skia)=r else{panic!()};let mut found=None;
                for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){if let RenderedText::Editor{editor,..}=t{if let Some(ed)=editor.upgrade(){if ed.buffer().lines.first().is_some_and(|l|l.text()==first){found=t.visible_bounds().map(|r|r*item.transformation());}}}}}}
                found.expect("visible exact native editor")
            };
            // Short Page and Note stay precisely at the established 76px
            // native control; no new window size or unrelated design change.
            for(id,tag)in [(small,"short-page"),(note,"note")]{open_card(&mut app,&mut tree,min,id);let r=measured(&app,&mut tree,min,Some(tag));let e=editor(&app,&mut tree,min,short);assert!((e.height-66.).abs()<0.1);assert!((r.height-322.).abs()<2.,"compact form {r:?}");close(&mut app,&mut tree,min);}
            // Existing fields are editable below the long editor. Opening
            // alone never changes authored text or the raw adaptive payload.
            open_card(&mut app,&mut tree,min,page);let first=long.lines().next().unwrap();let start=measured(&app,&mut tree,min,Some("adaptive-long-top"));let e=editor(&app,&mut tree,min,first);assert!(e.height>=240.);assert_eq!(db.list_board_cards(board).unwrap(),cards);
            assert!((start.center_x()-min.width/2.).abs()<0.1&&(start.center_y()-min.height/2.).abs()<0.1);
            // Real host resize recenters the automatic anchor and scales only
            // the bounded document viewport. Save/Close remain inside host.
            send(&mut app,Message::WindowResized(win,big.width,big.height));let larger=measured(&app,&mut tree,big,Some("adaptive-long-resized"));assert!(larger.height>start.height&&larger.height<big.height);assert!((larger.center_x()-big.width/2.).abs()<0.1&&(larger.center_y()-big.height/2.).abs()<0.1);
            assert!(editor(&app,&mut tree,big,first).height>e.height);let _=button(&app,&mut tree,big,"Сохранить");let _=button(&app,&mut tree,big,"Закрыть");
            send(&mut app,Message::WindowResized(win,min.width,min.height));assert_eq!(measured(&app,&mut tree,min,None),start);
            // Native header grab, move and release, then resize and retain
            // the manual origin exactly (within host bounds).
            let head=Point::new(start.x+28.,start.y+19.);let target=Point::new(head.x-75.,head.y-35.);
            let events=dispatch_event_at_size(&mut app,&mut tree,min,head,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));send(&mut app,events.into_iter().find(|m|matches!(m,Message::FloatGrab(FloatKind::BoardCard))).expect("actual header press"));
            for at in [head,target]{let msgs=dispatch_event_at_size(&mut app,&mut tree,min,at,Event::Mouse(mouse::Event::CursorMoved{position:at}));send(&mut app,msgs.into_iter().find(|m|matches!(m,Message::FloatMove(_))).expect("actual header move"));}
            let msgs=dispatch_event_at_size(&mut app,&mut tree,min,target,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));send(&mut app,msgs.into_iter().find(|m|matches!(m,Message::FloatDrop)).expect("actual header release"));
            let moved=measured(&app,&mut tree,min,Some("adaptive-long-moved"));assert_eq!((moved.x,moved.y),(start.x-75.,start.y-35.));send(&mut app,Message::WindowResized(win,big.width,big.height));let resized=measured(&app,&mut tree,big,None);assert_eq!((resized.x,resized.y),(moved.x,moved.y));send(&mut app,Message::WindowResized(win,min.width,min.height));assert_eq!(measured(&app,&mut tree,min,None),moved);
            let save=button(&app,&mut tree,min,"Сохранить");let close_at=button(&app,&mut tree,min,"Закрыть");let zoom=app.board_zoom;let offset=app.graph_offset;
            // The outer property scroller has its own rail, separate from
            // the document editor. Scroll it to the last authored field.
            let gutter=Point::new(moved.x+475.,moved.y+220.);
            for _ in 0..5{for m in dispatch_event_at_size(&mut app,&mut tree,min,gutter,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Lines{x:0.,y:-12.}})){send(&mut app,m);}}
            let labels=render_at_size(&app,&mut tree,min,Some("adaptive-long-bottom"));let at=labels.iter().find(|(s,r)|s=="Поле документа 04"&&r.y>moved.y+50.&&r.y+r.height<save.y-18.).expect("last adaptive label visible above fixed actions").1.center();
            // Clicking/typing a native text input modifies the exact last
            // field without shifting the floating panel or story camera.
            for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{for m in dispatch_event_at_size(&mut app,&mut tree,min,at,Event::Mouse(event)){send(&mut app,m);}}
            for(key,physical,text)in [(Key::Named(Named::End),keyboard::key::Code::End,None),(Key::Character("!".into()),keyboard::key::Code::Digit1,Some("!".into()))]{let messages=dispatch_event_at_size(&mut app,&mut tree,min,at,Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(physical),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:text.clone()}));if text.is_some(){assert!(messages.iter().any(|m|matches!(m,Message::AdaptiveCardEdit{action:board_adaptive_ui::Action::Label(id,_),..}if *id==last)));}for m in messages{send(&mut app,m);}}
            assert_eq!(app.card_edit.as_ref().unwrap().adaptive.fields.as_ref().unwrap().get(last).unwrap().label,"Поле документа 04!");assert_eq!(app.float_metrics.borrow()[&FloatKind::BoardCard].rect,moved);assert_eq!(button(&app,&mut tree,min,"Сохранить"),save);assert_eq!(button(&app,&mut tree,min,"Закрыть"),close_at);assert_eq!(app.board_zoom,zoom);assert_eq!(app.graph_offset,offset);
            render_at_size(&app,&mut tree,min,Some("adaptive-long-field-edited"));click(&mut app,&mut tree,min,save,&|m|matches!(m,Message::BoardCardEditScoped{action,..}if matches!(action.as_ref(),Message::CardEditSave)));assert!(app.card_edit.is_none());
            let after=db.list_board_cards(board).unwrap();let saved=&after[0];assert_eq!(saved.content,long);assert_eq!(BoardFields::read(&saved.extra_json).unwrap().page_text.as_deref(),Some(long.as_str()));fields.rename(last,"Поле документа 04!".into()).unwrap();assert_eq!(AdaptiveFields::read(&saved.extra_json).unwrap(),fields);assert_eq!(&after[1..],&cards[1..]);assert!(matches!(fields.get(last).unwrap().value,AdaptiveValue::Text{..}));assert_eq!(serde_json::from_str::<Value>(&saved.extra_json).unwrap()["legacy"],json!({"check":17}));
            // Reopening retains exact authored text, adaptive field identity,
            // and expanded layout, even after an unrelated property edit.
            drop(app);let mut app=open(&path);let win=app.main_window_id.unwrap();send(&mut app,Message::WindowResized(win,min.width,min.height));send(&mut app,Message::TreeSelect(space));app.board_zoom=1.;app.graph_offset=(0.,0.);let mut tree=Tree::empty();open_card(&mut app,&mut tree,min,page);assert_eq!(board_dialogue_edit::plain_text(&app.card_edit.as_ref().unwrap().content),long);assert_eq!(app.card_edit.as_ref().unwrap().adaptive.fields.as_ref(),Some(&fields));assert!(editor(&app,&mut tree,min,first).height>=240.);close(&mut app,&mut tree,min);assert_eq!(db.list_board_cards(board).unwrap(),after);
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
    fn actual_craft_structured_ingredient_quantity_edit_keeps_intermediate_draft(){
        let(dir,path,page,_space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("craft-structured-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();
            let items=objects[2].0;let crafts=objects[5].0;
            let ore=db.create_world_object(items,"Медная руда II").unwrap();
            let recipe=db.create_world_object(crafts,"Слитки QA").unwrap();
            let raw=json!({"ingredients":[{"note":"оставить","object_id":ore,"quantity":3}],"result_name":"Слитки","custom":{"keep":true}});
            db.update_world_object(recipe,&WorldObjectPatch{extra_json:Some(raw.to_string()),description:Some("Описание  \n\n".into()),..Default::default()}).unwrap();
            let before=db.list_world_objects(crafts).unwrap();
            let saved_items=db.list_world_objects(items).unwrap();let saved_page=db.get_page(page).unwrap().unwrap();
            let size=Size::new(1500.,800.);
            let mut app=open(&path);let win=app.main_window_id.unwrap();
            send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(Tool::SetDark));
            let mut tree=Tree::empty();
            let locate=|app:&App,tree:&mut Tree,label:&str|render_at_size(app,tree,size,None).into_iter().rev()
                .find(|(s,b)|s==label&&b.x>=0.&&b.y>=0.&&b.x+b.width<=size.width&&b.y+b.height<=size.height)
                .unwrap_or_else(||panic!("actual label not found: {label}")).1;
            let click=|app:&mut App,tree:&mut Tree,point:Point,predicate:&dyn Fn(&Message)->bool|{
                let mut all=vec![];
                for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(event)){all.push(m.clone());send(app,m);}
                }
                send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                assert!(all.iter().any(predicate),"actual click missing at {point:?}: {all:?}");
            };
            let at=locate(&app,&mut tree,"Крафты").center();
            click(&mut app,&mut tree,at,&|m|matches!(m,Message::CategorySelect(id)if *id==crafts));
            let at=locate(&app,&mut tree,"Слитки QA").center();
            click(&mut app,&mut tree,at,&|m|matches!(m,Message::ObjectSelect(id)if *id==recipe));
            assert!(app.object_window&&app.selected_object==Some(recipe));
            let rect=|app:&App|app.float_metrics.borrow()[&FloatKind::Object].rect;
            let scroll=|app:&mut App,tree:&mut Tree,dy:f32|{
                let o=rect(app);let at=Point::new(o.x+o.width-15.,o.y+o.height/2.);
                for m in dispatch_event_at_size(app,tree,size,at,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:dy}})){send(app,m);}
            };
            let find=|app:&mut App,tree:&mut Tree,label:&str,dy:f32,below:f32|{
                for _ in 0..26 {
                    let ls=render_at_size(app,tree,size,None);let o=rect(app);
                    if let Some((_,r))=ls.into_iter().find(|(s,r)|s==label&&r.y>=o.y+38.&&r.y+r.height+below<=o.y+o.height-52.){return r;}
                    scroll(app,tree,dy);
                }
                panic!("could not scroll to actual {label}");
            };
            let focus=|app:&mut App,tree:&mut Tree,at:Point|{
                for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    for m in dispatch_event_at_size(app,tree,size,at,Event::Mouse(event)){send(app,m);}
                }
            };
            let r=find(&mut app,&mut tree,"Ингредиенты",-75.,38.);let at=Point::new(r.x+25.,r.y+r.height+18.);
            focus(&mut app,&mut tree,at);
            let press_at=|app:&mut App,tree:&mut Tree,at:Point,key:Key,physical:keyboard::key::Code,mods:Modifiers,typed:Option<String>|{
                for m in dispatch_event_at_size(app,tree,size,at,Event::Keyboard(keyboard::Event::ModifiersChanged(mods))){send(app,m);}
                let msgs=dispatch_event_at_size(app,tree,size,at,Event::Keyboard(keyboard::Event::KeyPressed{
                    key:key.clone(),modified_key:key.clone(),physical_key:keyboard::key::Physical::Code(physical),location:keyboard::Location::Standard,modifiers:mods,text:typed.map(Into::into),
                }));
                for m in msgs.iter().cloned(){send(app,m);}
                for m in dispatch_event_at_size(app,tree,size,at,Event::Keyboard(keyboard::Event::KeyReleased{key,location:keyboard::Location::Standard,modifiers:mods})){send(app,m);}
                for m in dispatch_event_at_size(app,tree,size,at,Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::empty()))){send(app,m);}
                msgs
            };
            let press=|app:&mut App,tree:&mut Tree,key:Key,physical:keyboard::key::Code,typed:Option<String>|
                press_at(app,tree,at,key,physical,Modifiers::empty(),typed);
            let original=app.object_typed_values["ingredients"].clone();
            assert!(original.ends_with("3}]"),"{original}");
            render_at_size(&app,&mut tree,size,Some("craft-structured-before"));
            press(&mut app,&mut tree,Key::Named(Named::End),keyboard::key::Code::End,None);
            for _ in 0..2{press(&mut app,&mut tree,Key::Named(Named::ArrowLeft),keyboard::key::Code::ArrowLeft,None);}
            let msgs=press(&mut app,&mut tree,Key::Named(Named::Backspace),keyboard::key::Code::Backspace,None);
            let invalid=original.strip_suffix("3}]").unwrap().to_string()+"}]";
            assert!(msgs.iter().any(|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::ObjectTypedFieldInput{key,value}if key=="ingredients"&&value==&invalid))),"actual quantity deletion not dispatched: {msgs:?}");
            render_at_size(&app,&mut tree,size,Some("craft-structured-middle"));
            assert_eq!(db.list_world_objects(crafts).unwrap(),before);
            assert_eq!(app.object_typed_values["ingredients"],invalid,"ordinary quantity edit must not silently revert incomplete JSON");
            // Native next keystroke completes the existing structured value.
            let msgs=press(&mut app,&mut tree,Key::Character("4".into()),keyboard::key::Code::Digit4,Some("4".into()));
            let expected=original.strip_suffix("3}]").unwrap().to_string()+"4}]";
            assert!(msgs.iter().any(|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::ObjectTypedFieldInput{key,value}if key=="ingredients"&&value==&expected))),"actual quantity insertion not dispatched: {msgs:?}");
            assert_eq!(app.object_typed_values["ingredients"],expected);
            let mut expected_raw=raw.clone();expected_raw["ingredients"][0]["quantity"]=json!(4);
            assert_eq!(serde_json::from_str::<Value>(&app.object_extra_json.text()).unwrap(),expected_raw);
            render_at_size(&app,&mut tree,size,Some("craft-structured-valid"));
            assert!(app.status!=world_crafting::INGREDIENTS_DRAFT_NOTICE);
            // Undo the real quantity insertion with Russian-layout Ctrl+Z:
            // the incomplete draft is restored, not silently replaced by old JSON.
            let msgs=press_at(&mut app,&mut tree,at,Key::Character("я".into()),keyboard::key::Code::KeyZ,Modifiers::CTRL,None);
            assert!(msgs.iter().any(|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::WorldFormHistory{target:world_form::EditTarget::Typed(key),redo:false}if key=="ingredients"))),"actual RU undo: {msgs:?}");
            assert_eq!(app.object_typed_values["ingredients"],invalid);
            assert_eq!(serde_json::from_str::<Value>(&app.object_extra_json.text()).unwrap(),raw);
            let notice=world_crafting::INGREDIENTS_DRAFT_NOTICE;
            let count=app.project.as_ref().unwrap().db.connection().total_changes();
            // The real calculator must show the pending-edit notice instead of
            // calculating the old quantity while the draft is incomplete.
            let calc=find(&mut app,&mut tree,"Нужно изделий",-75.,110.);
            let mut seen=false;
            for _ in 0..8{
                let ls=render_at_size(&app,&mut tree,size,None);let o=rect(&app);
                if ls.iter().any(|(s,r)|s==notice&&r.y>calc.y&&r.y+r.height<=o.y+o.height-52.){
                    assert!(!ls.iter().any(|(s,_)|s.starts_with("Изготовлений:")));seen=true;break;
                }
                scroll(&mut app,&mut tree,-45.);
            }
            assert!(seen,"actual calculator pending-edit notice absent");
            render_at_size(&app,&mut tree,size,Some("craft-structured-pending-calculator"));
            let save=locate(&app,&mut tree,"Сохранить объект").center();
            click(&mut app,&mut tree,save,&|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::WorldAction(WorldAction::SaveObject))));
            assert_eq!(db.list_world_objects(crafts).unwrap(),before);
            assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
            assert_eq!(app.object_typed_values["ingredients"],invalid);assert!(app.object_window&&app.object_discard.is_some());
            assert_eq!(app.status,notice);
            render_at_size(&app,&mut tree,size,Some("craft-structured-save-rejected"));
            // Raw JSON cannot overwrite the unsaved structured-field draft.
            let raw_label=find(&mut app,&mut tree,"Пользовательские поля (JSON). Неизвестные ключи сохраняются.",-75.,75.);
            let raw_at=Point::new(raw_label.x+25.,raw_label.y+raw_label.height+28.);
            focus(&mut app,&mut tree,raw_at);
            let msgs=press_at(&mut app,&mut tree,raw_at,Key::Character("Ж".into()),keyboard::key::Code::KeyU,Modifiers::empty(),Some("Ж".into()));
            assert!(msgs.iter().any(|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::ObjectExtraEdit(action)if action.is_edit()))),"actual raw input: {msgs:?}");
            assert_eq!(serde_json::from_str::<Value>(&app.object_extra_json.text()).unwrap(),raw);
            assert_eq!(app.object_typed_values["ingredients"],invalid);
            // Re-focus the actual ingredient field and redo the valid edit.
            let r=find(&mut app,&mut tree,"Ингредиенты",75.,38.);let at=Point::new(r.x+25.,r.y+r.height+18.);
            focus(&mut app,&mut tree,at);
            let msgs=press_at(&mut app,&mut tree,at,Key::Character("н".into()),keyboard::key::Code::KeyY,Modifiers::CTRL,None);
            assert!(msgs.iter().any(|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::WorldFormHistory{target:world_form::EditTarget::Typed(key),redo:true}if key=="ingredients"))),"actual RU redo: {msgs:?}");
            assert_eq!(app.object_typed_values["ingredients"],expected);
            assert_eq!(serde_json::from_str::<Value>(&app.object_extra_json.text()).unwrap(),expected_raw);
            let at=locate(&app,&mut tree,"Сохранить объект").center();
            click(&mut app,&mut tree,at,&|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::WorldAction(WorldAction::SaveObject))));
            let saved=db.get_world_object(recipe).unwrap().unwrap();
            assert_eq!(serde_json::from_str::<Value>(&saved.extra_json).unwrap(),expected_raw);
            let mut wanted=before.iter().find(|o|o.id==recipe).unwrap().clone();wanted.extra_json=saved.extra_json.clone();wanted.updated_at=saved.updated_at.clone();assert_eq!(saved,wanted);
            assert_eq!(db.list_world_objects(items).unwrap(),saved_items);
            assert_eq!(db.get_page(page).unwrap().unwrap(),saved_page);
            // Close a fresh incomplete draft: no save and no implicit discard.
            let r=find(&mut app,&mut tree,"Ингредиенты",75.,38.);let at=Point::new(r.x+25.,r.y+r.height+18.);
            focus(&mut app,&mut tree,at);
            press_at(&mut app,&mut tree,at,Key::Named(Named::End),keyboard::key::Code::End,Modifiers::empty(),None);
            for _ in 0..2{press_at(&mut app,&mut tree,at,Key::Named(Named::ArrowLeft),keyboard::key::Code::ArrowLeft,Modifiers::empty(),None);}
            press_at(&mut app,&mut tree,at,Key::Named(Named::Backspace),keyboard::key::Code::Backspace,Modifiers::empty(),None);
            assert_eq!(app.object_typed_values["ingredients"],invalid);
            let stored=db.list_world_objects(crafts).unwrap();
            let count=app.project.as_ref().unwrap().db.connection().total_changes();
            let close=locate(&app,&mut tree,"Закрыть").center();
            click(&mut app,&mut tree,close,&|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::ObjectWindowClose)));
            assert!(app.object_window&&app.object_discard.is_some());assert_eq!(app.object_typed_values["ingredients"],invalid);
            assert_eq!(db.list_world_objects(crafts).unwrap(),stored);
            let discard=locate(&app,&mut tree,"Отбросить черновик…").center();
            click(&mut app,&mut tree,discard,&|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::WorldAction(WorldAction::RequestDiscardObject(_)))));
            let confirm=locate(&app,&mut tree,"Да, отбросить").center();
            click(&mut app,&mut tree,confirm,&|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::WorldAction(WorldAction::ConfirmDiscardObject(_)))));
            assert!(!app.object_window&&app.object_dirty_since.is_none());
            assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
            assert_eq!(db.list_world_objects(crafts).unwrap(),stored);
            let reopen=locate(&app,&mut tree,"Слитки QA").center();
            click(&mut app,&mut tree,reopen,&|m|matches!(m,Message::ObjectSelect(id)if *id==recipe));
            assert_eq!(app.object_typed_values["ingredients"],expected);
            assert_eq!(serde_json::from_str::<Value>(&app.object_extra_json.text()).unwrap(),expected_raw);
            render_at_size(&app,&mut tree,size,Some("craft-structured-reopened"));
            drop(app);drop(db);
            let reopened=ProjectDatabase::open(&path).unwrap();assert_eq!(reopened.get_world_object(recipe).unwrap().unwrap(),wanted);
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
                let viewport=card_form_viewport(app,tree,size);
                let at=Point::new(lane(app,tree)+5.,viewport.center().y);
                assert!(viewport.contains(at),"actual scroll lane inside viewport: {viewport:?} {at:?}");
                for m in dispatch_event_at_size(app,tree,size,at,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:amount}})){send(app,m);}
            };
            
            let find=|app:&mut App,tree:&mut Tree,label:&str,dy:f32|{
                for _ in 0..30{
                    let vp=card_form_viewport(app,tree,size);
                    if let Some((_,r))=render_at_size(app,tree,size,None).into_iter().find(|(s,r)|s==label&&card_form_row_visible(vp,*r)){return r;}
                    wheel(app,tree,dy);
                }
                panic!("could not scroll to actual {label}");
            };
            let row_label=|app:&App,tree:&mut Tree,label:&str,y:f32|{
                let vp=card_form_viewport(app,tree,size);
                render_at_size(app,tree,size,None).into_iter().find(|(s,r)|s==label&&card_form_row_visible(vp,*r)&&(r.center().y-y).abs()<4.).map(|(_,r)|r)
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
                let vp=card_form_viewport(&app,&mut tree,size);
                eprintln!("actual centered {theme} form viewport {vp:?}");
                let right_crosses=labels.iter().filter(|(s,r)|s=="×"&&card_form_row_visible(vp,*r)&&r.x>vp.center().x).collect::<Vec<_>>();
                assert_eq!(right_crosses.len(),2,"both right participant rows reachable");
                for (_,r) in right_crosses{
                    if r.x+r.width+10.>right-4.{violations.push(format!("{theme} dialogue participant Remove extends into scrollbar"));}
                }
                let speaker=labels.iter().find(|(s,r)|s.ends_with(" · слева #11")&&card_form_row_visible(vp,*r)).expect("full selected speaker side and ID");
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
                let vp=card_form_viewport(&app,&mut tree,size);
                let labels=render_at_size(&app,&mut tree,size,None);
                let p=labels.iter().find(|(s,r)|s.starts_with("Правый запасной")&&card_form_row_visible(vp,*r));
                if let Some((_,p))=p{
                    remove_at=labels.iter().find(|(s,r)|s=="×"&&card_form_row_visible(vp,*r)&&r.x>vp.center().x&&(r.center().y-p.center().y).abs()<5.).map(|(_,r)|Point::new(r.x+r.width+7.,r.center().y));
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
    fn actual_dialogue_scene_ambiguous_participant_removal_labels(){
        use writer_world_core::board_fields::{BoardFields,DialogueLine,Participant,WorldSnapshot};
        use crate::board_dialogue_edit::Action;
        let(dir,path,page,space,_map,_objects)=fixture();
        crate::settings::with_test_file(dir.path().join("participant-identity-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();
            let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
            let dialogue=db.create_board_card(board,"Диалог QA","dialogue",75.,75.).unwrap();
            let scene=db.create_board_card(board,"Сцена QA","scene",75.,380.).unwrap();
            let person=|id,name:&str|Participant{id,object:WorldSnapshot{kind:"character".into(),name:name.into(),short_description:format!("Участник {id}"),..Default::default()}};
            let left=person(11,"Дубликат участника чрезвычайно длинное имя Север");
            let right=person(12,"Дубликат участника чрезвычайно длинное имя Юг");
            let df=BoardFields{dialogue_left:vec![left.clone(),right.clone()],dialogue_lines:vec![DialogueLine{speaker_id:11,text:"Не менять реплику  \n\n".into()}],..Default::default()};
            let sf=BoardFields{scene_participants:vec![person(42,"Тёзка"),person(43,"Тёзка")],..Default::default()};
            let legacy=r#"{"legacy":{"typed":[7,false]}}"#;
            for (id,raw) in [(dialogue,df.write(legacy).unwrap()),(scene,sf.write(legacy).unwrap())]{
                db.update_board_card(id,&BoardCardPatch{content:Some("Точный текст  \n\n".into()),extra_json:Some(raw),..Default::default()}).unwrap();
            }
            let before=db.list_board_cards(board).unwrap();
            let saved_page=db.get_page(page).unwrap().unwrap();let saved_space=db.get_page(space).unwrap().unwrap();
            let size=Size::new(1500.,800.);
            let mut app=open(&path);let win=app.main_window_id.unwrap();
            send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(Tool::SetDark));send(&mut app,Message::TreeSelect(space));app.board_zoom=1.;app.graph_offset=(0.,0.);
            let mut tree=Tree::empty();
            let locate=|app:&App,tree:&mut Tree,label:&str|render_at_size(app,tree,size,None).into_iter().rev()
                .find(|(s,b)|s==label&&b.x>=0.&&b.y>=0.&&b.x+b.width<=size.width&&b.y+b.height<=size.height)
                .unwrap_or_else(||panic!("actual label not found: {label}")).1;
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
                let at=locate(app,tree,"Текст и свойства").center();
                click(app,tree,at,&|m|matches!(m,Message::BoardContextEdit{id:i,rename:false,..}if *i==id));
                assert_eq!(app.card_edit.as_ref().map(|edit|edit.id),Some(id));
            };
            let close=|app:&mut App,tree:&mut Tree,label:&str|{
                let at=locate(app,tree,label).center();
                click(app,tree,at,&|m|matches!(m,Message::BoardCardEditScoped{action,..}if matches!(action.as_ref(),Message::CardEditSave|Message::CardEditCancel)));
                assert!(app.card_edit.is_none());
            };
            let wheel=|app:&mut App,tree:&mut Tree,amount:f32|{
                let viewport=card_form_viewport(app,tree,size);
                let save=locate(app,tree,"Сохранить");let at=Point::new(save.x+save.width+5.,viewport.center().y);
                assert!(viewport.contains(at));
                for m in dispatch_event_at_size(app,tree,size,at,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:amount}})){send(app,m);}
            };
            
            let mut violations=vec![];
            for (id,point,prefix,tag,target) in [(dialogue,Point::new(400.,245.),"Дубликат","dialogue",12u64),(scene,Point::new(400.,565.),"Тёзка","scene",43u64)]{
                open_form(&mut app,&mut tree,id,point);
                let mut rows=vec![];
                for _ in 0..30{
                    let vp=card_form_viewport(&app,&mut tree,size);
                    let labels=render_at_size(&app,&mut tree,size,None);
                    rows=labels.into_iter().filter(|(s,r)|s.starts_with(prefix)&&card_form_row_visible(vp,*r)).collect();
                    if rows.len()==2{break;}
                    wheel(&mut app,&mut tree,-24.);
                }
                assert_eq!(rows.len(),2,"both actual participant rows visible: {rows:?}");
                rows.sort_by(|a,b|a.1.y.total_cmp(&b.1.y));
                eprintln!("{tag} real participant label rows {rows:?}");
                render_at_size(&app,&mut tree,size,Some(&format!("participant-{tag}-before")));
                let distinct=rows[0].0!=rows[1].0&&rows[1].0.ends_with(&format!("#{target}"))&&if id==dialogue{rows[0].0.contains("Север")&&rows[1].0.contains("Юг")}else{rows[0].0.ends_with("#42")};
                if !distinct {violations.push(format!("{tag} participants indistinguishable: {:?}",rows.iter().map(|r|&r.0).collect::<Vec<_>>()));close(&mut app,&mut tree,"Закрыть");continue;}
                let labels=render_at_size(&app,&mut tree,size,None);
                let vp=card_form_viewport(&app,&mut tree,size);
                let cross=labels.iter().find(|(s,r)|s=="×"&&card_form_row_visible(vp,*r)&&r.x>rows[1].1.x&&(r.center().y-rows[1].1.center().y).abs()<4.).expect("matching visible remove control").1;
                assert!(rows[1].1.x+rows[1].1.width<cross.x,"label must not cover Remove: {rows:?} {cross:?}");
                click(&mut app,&mut tree,cross.center(),&|m|matches!(m,Message::BoardDialogueEdit{action:Action::RemoveParticipant(i)|Action::RemoveSceneParticipant(i),..}if *i==target));
                close(&mut app,&mut tree,"Сохранить");
                let saved=db.list_board_cards(board).unwrap();
                let mut expected=if id==dialogue{df.clone()}else{sf.clone()};
                expected.dialogue_left.retain(|p|p.id!=target);expected.scene_participants.retain(|p|p.id!=target);
                let idx=if id==dialogue{0}else{1};let mut expected_row=before[idx].clone();expected_row.extra_json=expected.write(&before[idx].extra_json).unwrap();
                assert_eq!(saved[idx],expected_row,"remove exact indicated participant only");
                assert_eq!(ProjectDatabase::open(&path).unwrap().list_board_cards(board).unwrap(),saved);
                render_at_size(&app,&mut tree,size,Some(&format!("participant-{tag}-after")));
            }
            assert!(violations.is_empty(),"actual visible participant remove labels: {violations:?}");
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
                let select=dispatch_event_at_size(app,tree,size,at,Event::Keyboard(keyboard::Event::KeyPressed{
                    key:Key::Character("ф".into()),modified_key:Key::Character("ф".into()),physical_key:keyboard::key::Physical::Code(keyboard::key::Code::KeyA),
                    location:keyboard::Location::Standard,modifiers:Modifiers::CTRL,text:None,
                }));
                assert!(select.iter().any(|m|match m{
                    Message::BoardDialogueEdit{action:board_dialogue_edit::Action::Text(i,text_editor::Action::SelectAll),..}=>index==Some(*i),
                    Message::BoardDialogueEdit{action:board_dialogue_edit::Action::Content(text_editor::Action::SelectAll),..}|Message::CardEditAction(text_editor::Action::SelectAll)=>index.is_none(),
                    _=>false,
                }),"actual RU Ctrl+A must reach exact typed editor: {select:?}");
                for m in select{send(app,m);}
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
            let _description=button(&app,&mut tree,"Описание диалога");
            let viewport=card_form_viewport(&app,&mut tree,size);
            let description_at=Point::new(viewport.x+viewport.width-5.,viewport.center().y);
            eprintln!("actual centered dialogue edit viewport {viewport:?}; wheel {description_at:?}");
            // Actual wheel over the scroll lane scrolls the participant and reply form.
            let mut row_at=None;
            for _i in 0..18 {
                let labels=render_at_size(&app,&mut tree,size,None);
                if let Some((_,r))=labels.iter().find(|(s,b)|s=="1."&&card_form_row_visible(viewport,*b)&&b.y+b.height+65.<viewport.y+viewport.height-6.){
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
    fn actual_world_and_documents_near_card_drops_keep_body_and_type_labels_clear(){
        use writer_world_core::board_fields::BoardFields;
        // Test actual card+type rectangles independently of placement code.
        // Hub/Ending occupy their full existing model extent; the label is
        // laid out in screen coordinates at the real overview zoom.
        fn occupied(card:&BoardCard,z:f32)->Vec<Rectangle>{
            let size=card_size(card);
            let mut out=vec![Rectangle::new(Point::new(card.x as f32*z,card.y as f32*z),Size::new(size.width*z,size.height*z))];
            if let Some(title)=board_cards::external_title(card,z){out.push(title.rect);}
            out
        }
        let overlaps=|a:&BoardCard,b:&BoardCard,z:f32| occupied(a,z).iter().any(|r|occupied(b,z).iter().any(|s|r.intersects(s)));
        let mut violations=Vec::new();
        // Both actual drag entry points, at 100% and fractional overview.
        // The second row tests a label-only collision, not just body overlap.
        for (z,world,label_only) in [(1.,true,false),(1.,false,true),(0.65,true,true),(0.65,false,false)]{
            let tag=format!("near-drop-{}-{}-{}",if world{"world"}else{"text"},(z*100_f32).round(),if label_only{"label"}else{"body"});
            let(dir,path,page,space,_map,objects)=fixture();
            crate::settings::with_test_file(dir.path().join("near-drop-settings.json"),||{
                let db=ProjectDatabase::open(&path).unwrap();
                let mut app=open(&path);send(&mut app,Message::TreeSelect(space));
                send(&mut app,Message::Tool(Tool::SetDark));
                app.board_zoom=z;app.graph_offset=if z==1.{(0.,0.)}else{(13.25,17.75)};
                let camera=(app.board_zoom,app.graph_offset);
                let scope=app.board_file_drop_scope().unwrap();
                let mut tree=Tree::empty();let target=Point::new(700.,425.);
                let valid=dir.path().join(if z==1.{"Записка.txt"}else{"Записка.md"});
                let text="Первая строка\n\nТочный текст и пробелы.  \n";
                std::fs::write(&valid,&text).unwrap();let original_bytes=std::fs::read(&valid).unwrap();
                let file_drop=|a:&mut App,t:&mut Tree,point:Point|{
                    dispatch_event(a,t,point,Event::Window(iced::window::Event::FileDropped(valid.clone())))
                        .into_iter().find(|m|matches!(m,Message::BoardTextFileDropped{scope:s,..}if *s==scope)).expect("native FileDropped event")
                };
                let (x,y)=match file_drop(&mut app,&mut tree,target){Message::BoardTextFileDropped{x,y,..}=>(x,y),_=>unreachable!()};
                // Existing body starts to the right/below the cursor; or
                // ends exactly 4 screen pixels before the cursor for the
                // title-only case. A blank release is intentional.
                let old_xy=if label_only{(x-20.,y-230.-4./z as f64)}else{(x+30.,y+65.)};
                let old_id=db.create_board_card(scope.board,"Предыдущая карточка QA","location",old_xy.0,old_xy.1).unwrap();
                // Store explicitly non-default dimensions and opaque data.
                db.update_board_card(old_id,&BoardCardPatch{width:Some(360.),height:Some(230.),extra_json:Some(r#"{"untouched":{"int":123}}"#.into()),..Default::default()}).unwrap();
                let original=db.list_board_cards(scope.board).unwrap();
                let edges=db.list_board_connections(scope.board).unwrap();
                let old=&original[0];assert!(!node_contains(old,Point::new(x as f32,y as f32)));
                let source_id=objects[0].1;let source=db.get_world_object(source_id).unwrap().unwrap();
                let kind=if world{"character"}else{"page"};let (width,height)=new_story_dimensions(kind).unwrap();
                let prototype=BoardCard {card_type:kind.into(),x,y,width,height,..Default::default()};
                assert!(overlaps(old,&prototype,z),"fixture must create a visible rendering conflict");
                let body_a=occupied(old,z)[0];let body_b=occupied(&prototype,z)[0];
                assert_eq!(body_a.intersects(&body_b),!label_only,"label-only fixture cannot overlap card body");
                // The release point itself does not hit either the old
                // body or actual exterior type label.
                let cursor=Point::new(x as f32*z,y as f32*z);
                assert!(occupied(old,z).iter().all(|r|!r.contains(cursor)));
                app.load_graph();app.board_zoom=camera.0;app.graph_offset=camera.1;
                let (cat,id,name,_)=&objects[0];select(&mut app,*cat,false);
                let manuscript=db.get_page(page).unwrap().unwrap();let space_row=db.get_page(space).unwrap().unwrap();
                let capture=|app:&App,tree:&mut Tree,name:&str|{
                    // Native GUI always paints the canvas before a drop; optional
                    // evidence must not control whether that frame exists.
                    let _=render(app,tree,None);
                    assert!(app.board_viewport.get().is_some());
                    if let Some(dir)=std::env::var_os("WW_DND_FRAME_DIR"){
                        let pix=toolbar_dropdown::tests::raster(app,tree,SIZE,1.);
                        toolbar_dropdown::tests::save_software_evidence(&pix,&PathBuf::from(dir).join(format!("{name}.png")));
                    }
                };
                capture(&app,&mut tree,&format!("{tag}-before"));
                if world{
                    let Some(DropPoint::Board{x:dx,y:dy})=drag(&mut app,&mut tree,name,*id,target)else{panic!("native World release")};
                    assert_eq!((dx,dy),(x,y));
                }else{let m=file_drop(&mut app,&mut tree,target);send(&mut app,m);}
                let rows=db.list_board_cards(scope.board).unwrap();
                assert_eq!(rows.len(),2,"{tag} must create one card");
                assert_eq!(rows[0],original[0]);let fresh=&rows[1];
                assert_eq!((fresh.width,fresh.height),(width,height));
                if world{
                    let(kind,content,extra)=world_mirror_fields(&source,"Персонажи",None);
                    assert_eq!(fresh.card_type,kind);assert_eq!(fresh.title,source.name);assert_eq!(fresh.content,content);
                    assert_eq!(fresh.extra_json,extra);assert_eq!(fresh.linked_object_id,Some(source_id));assert_eq!(fresh.linked_object_type,"world");
                }else{
                    assert_eq!(fresh.card_type,"page");assert_eq!(fresh.title,"Записка");assert_eq!(fresh.content,text);
                    assert_eq!(BoardFields::read(&fresh.extra_json).unwrap().page_text.as_deref(),Some(text));
                    assert!(fresh.linked_object_id.is_none());
                }
                assert_eq!(app.selected,Some(fresh.id));assert_eq!(app.graph_cards,rows);assert_eq!((app.board_zoom,app.graph_offset),camera);
                assert_eq!(db.list_board_connections(scope.board).unwrap(),edges);
                let collision=overlaps(&rows[0],fresh,z);
                let distance=((fresh.x-x).hypot(fresh.y-y))*z as f64;
                eprintln!("{tag}: blank=({x},{y}), committed=({},{}), old={old_xy:?}, shift={distance:.3}px, collision={collision}",fresh.x,fresh.y);
                if collision{violations.push(tag.clone());}
                else{
                    assert!(app.board_card_fully_visible(fresh.id),"{tag} displaced card must be fully visible without changing camera");
                    for card in [&rows[0],fresh]{
                        let title=board_cards::external_title(card,z).unwrap();
                        let labels=board_caption_bounds(&app,&mut tree,&card.title,&title.content);
                        let kinds=labels.iter().filter(|(s,_)|s==&title.content).count();
                        assert_eq!(kinds,1,"{tag} both exterior type labels must actually be painted");
                    }
                    // Nearest direction is vertical in these single-neighbor
                    // fixtures (sideways costs much more). Body case clears
                    // the existing title above, label case clears old bottom.
                    let required_y=if label_only{
                        body_a.y+body_a.height-board_cards::external_title(&prototype,z).unwrap().rect.y+body_b.y+4.
                    }else{
                        board_cards::external_title(old,z).unwrap().rect.y-body_b.height-4.
                    };
                    assert_eq!(fresh.x,x,"unchanged axis must retain the exact native model coordinate");
                    assert!((fresh.y*z as f64-required_y as f64).abs()<0.02,"{tag} nearest y {required_y}, actual {}",fresh.y*z as f64);
                }
                capture(&app,&mut tree,&format!("{tag}-after"));
                assert_eq!(db.get_world_object(source_id).unwrap().unwrap(),source);
                assert_eq!(std::fs::read(&valid).unwrap(),original_bytes);
                assert_eq!(db.get_page(page).unwrap().unwrap(),manuscript);assert_eq!(db.get_page(space).unwrap().unwrap(),space_row);
                assert_eq!(ProjectDatabase::open(&path).unwrap().list_board_cards(scope.board).unwrap(),rows);
                // Automatic avoidance applies only to blank imports:
                // deliberately dragging the new card over an old card by
                // its real exterior header remains ordinary free movement.
                if world&&z==1.&&!collision{
                    let origin=Point::new(target.x-x as f32*z-camera.1.0,target.y-y as f32*z-camera.1.1);
                    let label=board_cards::external_title(fresh,z).unwrap().rect;
                    let press_at=Point::new(origin.x+camera.1.0+label.center_x(),origin.y+camera.1.1+label.center_y());
                    let wanted=(old.x+20.,old.y+20.);
                    let release_at=Point::new(press_at.x+(wanted.0-fresh.x) as f32*z,press_at.y+(wanted.1-fresh.y) as f32*z);
                    for m in event(&mut app,&mut tree,press_at,mouse::Event::ButtonPressed(mouse::Button::Left)){send(&mut app,m);}
                    assert!(app.drag.is_some(),"actual title drag was not started");
                    for m in event(&mut app,&mut tree,release_at,mouse::Event::CursorMoved{position:release_at}){send(&mut app,m);}
                    for m in event(&mut app,&mut tree,release_at,mouse::Event::ButtonReleased(mouse::Button::Left)){send(&mut app,m);}
                    let stacked=db.list_board_cards(scope.board).unwrap();
                    assert_eq!(stacked[0],rows[0]);assert!(overlaps(&stacked[0],&stacked[1],z));
                    assert!((stacked[1].x-wanted.0).abs()<0.001&&(stacked[1].y-wanted.1).abs()<0.001);
                    let mut expected=fresh.clone();expected.x=stacked[1].x;expected.y=stacked[1].y;
                    assert_eq!(stacked[1],expected);assert_eq!((app.board_zoom,app.graph_offset),camera);
                    capture(&app,&mut tree,"near-drop-manual-stack");
                    eprintln!("explicit title drag still stacks card exactly at {wanted:?}");
                }
            });
        }
        assert!(violations.is_empty(),"native blank drops covered existing body or outside type label: {violations:?}");
    }

    #[test]
    fn blank_drop_nearest_origin_agrees_with_exhaustive_geometry_oracle(){
        fn rects(card:&BoardCard,z:f32)->Vec<Rectangle>{
            let size=card_size(card);
            let mut r=vec![Rectangle::new(Point::new(card.x as f32*z,card.y as f32*z),Size::new(size.width*z,size.height*z))];
            if let Some(t)=board_cards::external_title(card,z){r.push(t.rect);}
            r
        }
        let cards=[
            BoardCard{id:1,card_type:"location".into(),x:120.,y:170.,width:375.,height:240.,..Default::default()},
            BoardCard{id:2,card_type:"ending".into(),x:440.,y:350.,width:250.,height:165.,..Default::default()},
            BoardCard{id:3,card_type:"hub".into(),x:485.,y:40.,width:220.,height:170.,..Default::default()},
            BoardCard{id:4,card_type:"note".into(),x:760.,y:80.,width:260.,height:175.,..Default::default()},
        ];
        let mut tested=0;let mut collision_count=0;let mut impossible=0;
        for z in [1f32,0.65]{
            let view=(Size::new(1150.,730.),(15.25,18.75));
            let old=cards.iter().flat_map(|c|rects(c,z)).collect::<Vec<_>>();
            for kind in ["character","page"]{
                let(width,height)=new_story_dimensions(kind).unwrap();
                let base=BoardCard{card_type:kind.into(),width,height,..Default::default()};
                let rel=rects(&base,z);
                let minx=rel.iter().map(|r|4.-view.1.0 as f64-r.x as f64).fold(f64::NEG_INFINITY,f64::max);
                let maxx=rel.iter().map(|r|view.0.width as f64-4.-view.1.0 as f64-r.x as f64-r.width as f64).fold(f64::INFINITY,f64::min);
                let miny=rel.iter().map(|r|4.-view.1.1 as f64-r.y as f64).fold(f64::NEG_INFINITY,f64::max);
                let maxy=rel.iter().map(|r|view.0.height as f64-4.-view.1.1 as f64-r.y as f64-r.height as f64).fold(f64::INFINITY,f64::min);
                for desired in [(80.,110.),(100.,150.),(450.,150.),(450.,250.),(515.,240.),(80.,415.),(720.,280.),(780.,300.),(1050.,30.),(620.,515.),(-70.,-80.)]{
                    let mut probe=base.clone();probe.x=desired.0;probe.y=desired.1;
                    let want=rects(&probe,z);
                    let actual=blank_drop_position(&cards,kind,desired,z,Some(view));
                    let mut reversed=cards.clone();reversed.reverse();
                    assert_eq!(actual,blank_drop_position(&reversed,kind,desired,z,Some(view)),"stable regardless of row ordering");
                    tested+=1;
                    if !want.iter().any(|a|old.iter().any(|b|a.intersects(b))){
                        assert_eq!(actual,Some(desired),"clear drop origin must be exact and not snapped for padding");
                        continue;
                    }
                    collision_count+=1;
                    let sx=(desired.0 as f32*z) as f64;let sy=(desired.1 as f32*z) as f64;
                    let mut xs=vec![sx.clamp(minx,maxx),minx,maxx];let mut ys=vec![sy.clamp(miny,maxy),miny,maxy];
                    // Independent brute Cartesian candidates; no interval
                    // merge, scan order or production nearest-search logic.
                    for a in &old{for b in &rel{
                        xs.extend([a.x as f64-b.x as f64-b.width as f64-4.,a.x as f64+a.width as f64-b.x as f64+4.]);
                        ys.extend([a.y as f64-b.y as f64-b.height as f64-4.,a.y as f64+a.height as f64-b.y as f64+4.]);
                    }}
                    let free=|px:f64,py:f64|rel.iter().all(|b|old.iter().all(|a|{
                        let bx=px+b.x as f64;let by=py+b.y as f64;
                        bx+b.width as f64<=a.x as f64-4.+1e-8 || bx>=a.x as f64+a.width as f64+4.-1e-8 ||
                            by+b.height as f64<=a.y as f64-4.+1e-8 || by>=a.y as f64+a.height as f64+4.-1e-8
                    }));
                    let mut optimum=None::<f64>;
                    for px in xs.into_iter().filter(|v|*v>=minx&&*v<=maxx){for py in ys.iter().copied().filter(|v|*v>=miny&&*v<=maxy){
                        if free(px,py){let distance=(px-sx).hypot(py-sy);optimum=Some(optimum.map_or(distance,|v|v.min(distance)));}
                    }}
                    match (actual,optimum){
                        (Some((ax,ay)),Some(want))=>{
                            let (px,py)=(if ax==desired.0{sx}else{ax*z as f64},if ay==desired.1{sy}else{ay*z as f64});
                            assert!(px>=minx-1e-8&&px<=maxx+1e-8&&py>=miny-1e-8&&py<=maxy+1e-8&&free(px,py));
                            assert!(((px-sx).hypot(py-sy)-want).abs()<1e-7,"closest solution differs, {kind} {z} {desired:?}");
                        }
                        (None,None)=>{impossible+=1;}
                        mismatch=>panic!("closest origin feasibility differs {kind} {z} {desired:?}: {mismatch:?}"),
                    }
                }
            }
        }
        eprintln!("nearest-screen exhaustive oracle: {tested} cases, {collision_count} conflicts, {impossible} without feasible full view slot");
        assert!(collision_count>=20&&tested==44);
    }

    // Actual main-view paragraph clipping: compare the full shaped extent
    // of the submitted status against the layer used by TinySkia, rather
    // than reading the complete underlying text from a clipped footer.
    fn actual_world_notice_frame(app:&App,tree:&mut Tree,size:Size,tag:&str)->bool{
        let el=app.main_view();tree.diff(el.as_widget());let mut r=software();
        let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let viewport=Rectangle::with_size(size);let theme=app.theme();let palette=theme.extended_palette();
        el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
        let Renderer::Secondary(mut skia)=r else{panic!()};
        let mut observed=Vec::new();
        for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
            let RenderedText::Paragraph{paragraph,position,transformation,..}=t else{continue;};
            let Some(p)=paragraph.upgrade()else{continue;};
            let text=p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("
");
            if text!=app.status&&text!=format!("· {}",app.status){continue;}
            let mut bounds=Rectangle::new(*position,paragraph.min_bounds);
            match paragraph.horizontal_alignment{
                iced::alignment::Horizontal::Left=>{},
                iced::alignment::Horizontal::Center=>bounds.x-=bounds.width/2.,
                iced::alignment::Horizontal::Right=>bounds.x-=bounds.width,
            }
            match paragraph.vertical_alignment{
                iced::alignment::Vertical::Top=>{},
                iced::alignment::Vertical::Center=>bounds.y-=bounds.height/2.,
                iced::alignment::Vertical::Bottom=>bounds.y-=bounds.height,
            }
            let full=bounds*(*transformation)*item.transformation();
            let clip=layer.bounds.intersection(&viewport).unwrap_or(Rectangle::with_size(Size::ZERO));
            // The retained string can be longer than the visible layout.
            // Compare the actual visible glyph sequence against a clone
            // of the very same shaped paragraph with unbounded dimensions.
            // Basic shaping's cluster byte offsets are per-word, so never
            // mistake a max cluster index for full text coverage.
            let glyphs=|p:&iced_tiny_skia::graphics::text::cosmic_text::Buffer|
                p.layout_runs().flat_map(|run|run.glyphs.iter().map(|g|(g.font_id,g.glyph_id))).collect::<Vec<_>>();
            let actual_glyphs=glyphs(p.buffer());
            let mut reference=p.buffer().clone();
            {
                let mut fs=iced_tiny_skia::graphics::text::font_system().write().unwrap();
                reference.set_wrap(fs.raw(),iced_tiny_skia::graphics::text::cosmic_text::Wrap::None);
                reference.set_size(fs.raw(),None,None);
            }
            let expected_glyphs=glyphs(&reference);
            let complete=full.x>=clip.x-1.&&full.y>=clip.y-1.&&full.x+full.width<=clip.x+clip.width+1.&&full.y+full.height<=clip.y+clip.height+1.
                &&actual_glyphs==expected_glyphs;
            eprintln!("{tag}: status={:?}, full={full:?}, layer clip={clip:?}, visible glyphs={}/{}, complete={complete}",app.status,actual_glyphs.len(),expected_glyphs.len());
            observed.push(complete);
        }}}
        assert_eq!(observed.len(),1,"expected one actual scoped notice or footer for {tag}: {}",app.status);
        if let Some(dir)=std::env::var_os("WW_DND_FRAME_DIR"){
            let(w,h)=(size.width as u32,size.height as u32);let mut pic=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
            let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
            skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
            toolbar_dropdown::tests::save_software_evidence(&pic,&PathBuf::from(dir).join(format!("{tag}.png")));
        }
        observed[0]
    }

    fn actual_world_drag_press_at_size(app:&mut App,tree:&mut Tree,size:Size,name:&str,id:i64)->u64{
        let left=size.width-app.pane_width(PaneKind::World).unwrap_or(480.);
        let from=render_at_size(app,tree,size,None).into_iter().find(|(t,b)|t==name&&b.x>=left&&b.x+b.width<=size.width&&b.y>=0.&&b.y+b.height<=size.height)
            .expect("actual visible World source").1.center();
        for m in dispatch_event_at_size(app,tree,size,from,Event::Mouse(mouse::Event::CursorMoved{position:from})){send(app,m);}
        send(app,Message::PointerMoved{window_id:app.main_window_id.unwrap(),x:from.x,y:from.y});
        let msgs=dispatch_event_at_size(app,tree,size,from,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
        assert!(msgs.iter().any(|m|matches!(m,Message::WorldDragStart{object_id,..}if *object_id==id)));
        for m in msgs{send(app,m);}send(app,Message::PointerDown);
        app.world_drag.as_ref().expect("native World drag starts").request
    }
    fn actual_world_drag_release_at_size(app:&mut App,tree:&mut Tree,size:Size,point:Point,request:u64)->(f64,f64){
        for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(mouse::Event::CursorMoved{position:point})){send(app,m);}
        send(app,Message::PointerMoved{window_id:app.main_window_id.unwrap(),x:point.x,y:point.y});
        let msgs=dispatch_event_at_size(app,tree,size,point,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
        let wanted=msgs.iter().find_map(|m|match m{
            Message::WorldDragDrop{request:r,at:DropPoint::Board{x,y}} if *r==request=>Some((*x,*y)),_=>None,
        }).unwrap_or_else(||panic!("actual board release {msgs:?}"));
        for m in msgs{send(app,m);}
        send(app,Message::SplitEnd(app.main_window_id.unwrap()));send(app,Message::WorldDragCancel(request));
        assert!(app.world_drag.is_none());
        wanted
    }
    #[test]
    fn actual_adaptive_form_empty_multiline_reorder_save_and_stale_scope(){
        use writer_world_core::board_adaptive::{AdaptiveFields,AdaptiveValue};
        use crate::board_adaptive_ui::Action as A;
        let(dir,path,_page,space,_map,_objects)=fixture();
        crate::settings::with_test_file(dir.path().join("adaptive-form-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();let mut app=open(&path);
            let size=Size::new(1500.,800.);let win=app.main_window_id.unwrap();
            send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(Tool::SetDark));
            send(&mut app,Message::TreeSelect(space));let board=app.board_file_drop_scope().unwrap().board;
            let id=db.create_board_card(board,"Герой","character",80.,70.).unwrap();
            let raw=r#"{"custom_fields":[{"label":"Старое","value":false,"keep":7}],"opaque":{"keep":true}}"#;
            db.update_board_card(id,&BoardCardPatch{extra_json:Some(raw.into()),..Default::default()}).unwrap();
            let neighbor=db.create_board_card(board,"Сосед","note",530.,80.).unwrap();
            app.load_graph();app.board_zoom=1.;app.graph_offset=(0.,0.);let mut tree=Tree::empty();
            let probe=Point::new(size.width*0.47,size.height*0.43);
            let msgs=dispatch_event_at_size(&mut app,&mut tree,size,probe,Event::Window(iced::window::Event::FileDropped(dir.path().join("unused.txt"))));
            let(x,y)=msgs.iter().find_map(|m|match m{Message::BoardTextFileDropped{x,y,..}=>Some((*x,*y)),_=>None}).unwrap();
            let origin=Point::new(probe.x-x as f32,probe.y-y as f32);
            let right=Point::new(origin.x+300.,origin.y+140.);
            let click=|app:&mut App,tree:&mut Tree,point:Point,pred:&dyn Fn(&Message)->bool|{
                let mut found=None;
                for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(event)){if pred(&m){found=Some(m.clone());}send(app,m);}
                }
                found.unwrap_or_else(||panic!("actual control missing at {point:?}"))
            };
            let locate=|app:&App,tree:&mut Tree,name:&str|render_at_size(app,tree,size,None).into_iter().rev().find(|(t,r)|t==name&&r.x>=0.&&r.y>=0.&&r.x+r.width<=size.width&&r.y+r.height<=size.height)
                .unwrap_or_else(||panic!("actual label {name:?} missing")).1.center();
            let open_form=|app:&mut App,tree:&mut Tree|{
                let ms=dispatch_event_at_size(app,tree,size,right,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
                assert!(ms.iter().any(|m|matches!(m,Message::BoardContextAt{menu:CtxMenu::BoardCard(i),..}if *i==id)),"{ms:?}");for m in ms{send(app,m);}
                send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let at=locate(app,tree,"Текст и свойства");click(app,tree,at,&|m|matches!(m,Message::BoardContextEdit{id:i,rename:false,..}if *i==id));
            };
            let scroll_end=|app:&mut App,tree:&mut Tree|{
                let v=card_form_viewport(app,tree,size);
                for m in dispatch_event_at_size(app,tree,size,Point::new(v.x+v.width-6.,v.center().y),Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Lines{x:0.,y:-100.}})){send(app,m);}
                v
            };
            open_form(&mut app,&mut tree);
            let add=locate(&app,&mut tree,"+ Поле");
            let stale_add=click(&mut app,&mut tree,add,&|m|matches!(m,Message::AdaptiveCardEdit{action:A::Add,..}));
            let viewport=scroll_end(&mut app,&mut tree);
            let labels=render_at_size(&app,&mut tree,size,Some("adaptive-empty-field"));
            let field=labels.iter().find(|(t,b)|t=="Название (необязательно)"&&card_form_row_visible(viewport,*b)).expect("visible optional label field").1;
            // Focus the actual multiline text editor below its optional label.
            let at=Point::new(field.x+30.,field.y+43.);
            click(&mut app,&mut tree,at,&|m|matches!(m,Message::AdaptiveCardEdit{action:A::Text(1,_),..}));
            for (key,physical,text) in [(Key::Character("Т".into()),keyboard::key::Code::KeyN,Some("Т".into())),
                (Key::Named(Named::Enter),keyboard::key::Code::Enter,None),
                (Key::Character("Я".into()),keyboard::key::Code::KeyZ,Some("Я".into()))]{
                let messages=dispatch_event_at_size(&mut app,&mut tree,size,at,Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,
                    physical_key:keyboard::key::Physical::Code(physical),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text}));
                assert!(messages.iter().any(|m|matches!(m,Message::AdaptiveCardEdit{action:A::Text(1,_),..})),"{messages:?}");for m in messages{send(&mut app,m);}
            }
            assert_eq!(app.card_edit.as_ref().unwrap().adaptive.fields.as_ref().unwrap().get(1).unwrap().value,AdaptiveValue::Text{text:"Т\nЯ".into()});
            let add=locate(&app,&mut tree,"+ Поле");click(&mut app,&mut tree,add,&|m|matches!(m,Message::AdaptiveCardEdit{action:A::Add,..}));
            send(&mut app,stale_add);assert_eq!(app.card_edit.as_ref().unwrap().adaptive.fields.as_ref().unwrap().slots.len(),2);
            scroll_end(&mut app,&mut tree);
            let up=locate(&app,&mut tree,"Вверх");let stale_up=click(&mut app,&mut tree,up,&|m|matches!(m,Message::AdaptiveCardEdit{action:A::Up(2),..}));
            render_at_size(&app,&mut tree,size,Some("adaptive-form-reordered"));
            let save=locate(&app,&mut tree,"Сохранить");click(&mut app,&mut tree,save,&|m|matches!(m,Message::CardEditSave));
            let rows=db.list_board_cards(board).unwrap();let saved=rows.iter().find(|c|c.id==id).unwrap().clone();
            let f=AdaptiveFields::read(&saved.extra_json).unwrap();assert_eq!(f.slots.iter().map(|r|r.slot_id).collect::<Vec<_>>(),vec![2,1]);
            assert_eq!(f.get(2).unwrap().value,AdaptiveValue::Empty);assert_eq!(f.get(1).unwrap().value,AdaptiveValue::Text{text:"Т\nЯ".into()});
            let mut mapped:Value=serde_json::from_str(&saved.extra_json).unwrap();mapped.as_object_mut().unwrap().remove(writer_world_core::board_adaptive::KEY);assert_eq!(mapped,serde_json::from_str::<Value>(raw).unwrap());
            assert_eq!(rows.iter().find(|c|c.id==neighbor).unwrap().extra_json,"{}");
            open_form(&mut app,&mut tree);send(&mut app,stale_up);
            assert_eq!(app.card_edit.as_ref().unwrap().adaptive.fields.as_ref().unwrap(),&f);
            let close=locate(&app,&mut tree,"Закрыть");click(&mut app,&mut tree,close,&|m|matches!(m,Message::CardEditCancel));
            assert_eq!(db.list_board_cards(board).unwrap(),rows);
            drop(app);let mut app=open(&path);send(&mut app,Message::TreeSelect(space));assert_eq!(db.list_board_cards(board).unwrap(),rows);
            assert_eq!(AdaptiveFields::read(&app.graph_cards.iter().find(|c|c.id==id).unwrap().extra_json).unwrap(),f);
        });
    }

    #[test]
    fn actual_adaptive_world_append_slot_confirm_live_update_and_geometry(){
        use writer_world_core::board_adaptive::{AdaptiveFields,AdaptiveValue};
        let(dir,path,_page,space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("adaptive-drop-settings.json"),||{
            for (tag,size,dark) in [("min-dark",Size::new(1500.,800.),true),("wide-light",SIZE,false)]{
                let db=ProjectDatabase::open(&path).unwrap();let mut app=open(&path);let win=app.main_window_id.unwrap();
                send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                send(&mut app,Message::TreeSelect(space));let board=app.board_file_drop_scope().unwrap().board;
                for c in db.list_board_cards(board).unwrap(){db.delete_board_card(c.id).unwrap();}
                let id=db.create_board_card(board,"Герой QA","character",75.,65.).unwrap();
                let original=db.list_board_cards(board).unwrap()[0].clone();
                let org=&objects[3];let replacement=&objects[2];
                let art=dir.path().join(format!("{tag}.png"));image::RgbaImage::from_pixel(17,11,image::Rgba([55,110,160,255])).save(&art).unwrap();
                let asset=db.add_asset(&art).unwrap();
                db.update_world_object(replacement.1,&WorldObjectPatch{name:Some(replacement.2.clone()),image_path:Some(asset.clone()),..Default::default()}).unwrap();
                app.load_graph();app.board_zoom=1.;app.graph_offset=(0.,0.);let mut tree=Tree::empty();render_at_size(&app,&mut tree,size,None);
                let probe=Point::new(size.width*0.47,size.height*0.41);
                let msgs=dispatch_event_at_size(&mut app,&mut tree,size,probe,Event::Window(iced::window::Event::FileDropped(dir.path().join("unused.txt"))));
                let(x,y)=msgs.iter().find_map(|m|match m{Message::BoardTextFileDropped{x,y,..}=>Some((*x,*y)),_=>None}).unwrap();
                let origin=Point::new(probe.x-x as f32,probe.y-y as f32);
                let body=Point::new(original.x as f32+card_size(&original).width*0.8,original.y as f32+card_size(&original).height*0.4);
                assert_eq!(board_cards::hit_world_field(&original,body),None);
                assert_eq!(board_adaptive_canvas::drop_target(&original,body),Some(board_adaptive_canvas::DropTarget::Append));
                select(&mut app,org.0,false);let r=actual_world_drag_press_at_size(&mut app,&mut tree,size,&org.2,org.1);
                actual_world_drag_release_at_size(&mut app,&mut tree,size,Point::new(origin.x+body.x,origin.y+body.y),r);
                let linked=db.list_board_cards(board).unwrap();assert_eq!(linked.len(),1);
                let f=AdaptiveFields::read(&linked[0].extra_json).unwrap();assert_eq!(f.world_references().collect::<Vec<_>>(),vec![(1,org.1)]);
                let mut only_extra=linked[0].clone();only_extra.extra_json=original.extra_json.clone();assert_eq!(only_extra,original);
                for side in ["top","bottom","left","right"]{assert_eq!(graph_anchor_point(&linked[0],side),graph_anchor_point(&original,side));}
                let slot=board_adaptive_canvas::slot_bounds(&linked[0],1).unwrap();
                assert!(slot.y>original.y as f32+card_size(&original).height);
                assert!(node_contains(&linked[0],slot.center()));
                assert!(!node_contains(&linked[0],Point::new(slot.center().x,original.y as f32+card_size(&original).height+4.)));
                assert!(board_adaptive_canvas::visual_bounds(&linked[0],1.).contains(slot.center()));
                let labels=render_at_size(&app,&mut tree,size,Some(&format!("adaptive-{tag}-world-append")));
                assert!(labels.iter().any(|(t,b)|t==&org.2&&b.x>=origin.x+slot.x&&b.x<origin.x+slot.x+slot.width&&b.y>=origin.y+slot.y&&b.y<origin.y+slot.y+slot.height),"actual adaptive world label {labels:?}");
                select(&mut app,replacement.0,false);
                let at=Point::new(origin.x+slot.center().x,origin.y+slot.center().y);
                let button=|app:&mut App,tree:&mut Tree,label:&str,accept:bool|{
                    let at=render_at_size(app,tree,size,None).into_iter().rev().find(|(t,_)|t==label).expect("actual confirm button").1.center();
                    let mut found=false;
                    for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                        for m in dispatch_event_at_size(app,tree,size,at,Event::Mouse(e)){found|=matches!(m,Message::AdaptiveDropConfirm{accept:a,..}if a==accept);send(app,m);}
                    }assert!(found);
                };
                let r=actual_world_drag_press_at_size(&mut app,&mut tree,size,&replacement.2,replacement.1);
                actual_world_drag_release_at_size(&mut app,&mut tree,size,at,r);
                let p=app.board_ux.adaptive_confirm.as_ref().expect("occupied drop asks first");let (request,scope)=(p.request,p.scope);
                send(&mut app,Message::AdaptiveDropConfirm{request,scope:FileScope{epoch:scope.epoch.wrapping_add(1),..scope},accept:true});
                assert_eq!(db.list_board_cards(board).unwrap(),linked);
                button(&mut app,&mut tree,"Отмена",false);assert!(app.board_ux.adaptive_confirm.is_none());assert_eq!(db.list_board_cards(board).unwrap(),linked);
                let r=actual_world_drag_press_at_size(&mut app,&mut tree,size,&replacement.2,replacement.1);
                actual_world_drag_release_at_size(&mut app,&mut tree,size,at,r);
                assert_ne!(app.board_ux.adaptive_confirm.as_ref().unwrap().request,request);
                send(&mut app,Message::AdaptiveDropConfirm{request,scope,accept:true});assert_eq!(db.list_board_cards(board).unwrap(),linked);
                button(&mut app,&mut tree,"Заменить",true);
                let replaced=db.list_board_cards(board).unwrap();assert_eq!(AdaptiveFields::read(&replaced[0].extra_json).unwrap().get(1).unwrap().value,AdaptiveValue::World{world_object_id:replacement.1});
                assert!(app.graph_adaptive_displays[&replacement.1].image.is_some());
                // Actual World form save path must refresh even with no primary
                // atlas mirror of the referenced object on any board.
                send(&mut app,Message::ObjectSelect(replacement.1));let renamed=format!("Предмет {tag}");
                send(&mut app,Message::ObjectNameInput(renamed.clone()));send(&mut app,Message::WorldAction(WorldAction::SaveObject));
                if app.object_window{send(&mut app,Message::ObjectWindowClose);}
                assert_eq!(app.graph_adaptive_displays[&replacement.1].name,renamed);
                assert_eq!(db.list_board_cards(board).unwrap(),replaced);
                let labels=render_at_size(&app,&mut tree,size,Some(&format!("adaptive-{tag}-live-rename")));
                assert!(labels.iter().any(|(t,b)|t==&renamed&&b.x>=origin.x+slot.x&&b.x<origin.x+slot.x+slot.width&&b.y>=origin.y+slot.y&&b.y<origin.y+slot.y+slot.height));
                app.fit_board();assert!(app.board_card_fully_visible(id));
                // Append another row with text and verify no primary geometry
                // or port drift when fitting, arranging or reopening.
                let f=AdaptiveFields::read(&replaced[0].extra_json).unwrap();let mut f=f.clone();f.add_text(String::new(),"Дополнение".into()).unwrap();
                let saved=db.save_board_adaptive_verified(space,&replaced[0],&f).unwrap();app.load_graph();app.fit_board();assert!(app.board_card_fully_visible(id));
                let neighbor=db.create_board_card(board,"Сосед QA","note",saved.x,saved.y+card_size(&saved).height as f64+5.).unwrap();app.load_graph();
                let layout=app.board_layout_message(false);send(&mut app,layout);
                let arranged=db.list_board_cards(board).unwrap();let a=arranged.iter().find(|c|c.id==id).unwrap();let b=arranged.iter().find(|c|c.id==neighbor).unwrap();
                let ra=Rectangle::new(Point::new(a.x as f32,a.y as f32),board_adaptive_canvas::footprint(a));let rb=Rectangle::new(Point::new(b.x as f32,b.y as f32),board_adaptive_canvas::footprint(b));
                assert!(!ra.intersects(&rb),"adaptive footprint must participate in auto arrangement");
                assert_eq!(a.extra_json,saved.extra_json);assert_eq!((a.width,a.height),(original.width,original.height));
                render_at_size(&app,&mut tree,size,Some(&format!("adaptive-{tag}-arranged")));
            }
        });
    }



    #[test]
    fn actual_audit52_duplicate_world_tiles_identify_before_selection_and_drag(){
        use crate::i18n::Locale;
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let(dir,path,_page,space,_map,_objects)=fixture();
        crate::settings::with_test_file(dir.path().join("world-identity-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();
            let cat=db.create_category("Identity QA").unwrap();
            let name="Орден QA";let same_image_name="同じ ｶﾀｶﾅ";
            let a=db.create_world_object(cat,name).unwrap();let b=db.create_world_object(cat,name).unwrap();
            db.update_world_object(a,&WorldObjectPatch{short_description:Some("Northern context".into()),..Default::default()}).unwrap();
            db.update_world_object(b,&WorldObjectPatch{short_description:Some("Southern context".into()),..Default::default()}).unwrap();
            let unique=db.create_world_object(cat,"Unique QA").unwrap();
            let c=db.create_world_object(cat,same_image_name).unwrap();let d=db.create_world_object(cat,same_image_name).unwrap();
            let image_path=dir.path().join("same.png");image::RgbaImage::from_pixel(100,136,image::Rgba([90,135,180,255])).save(&image_path).unwrap();
            let asset=db.add_asset(&image_path).unwrap();for id in [c,d]{db.update_world_object(id,&WorldObjectPatch{image_path:Some(asset.clone()),..Default::default()}).unwrap();}
            let original=db.list_world_objects(cat).unwrap();
            let mut app=open(&path);let win=app.main_window_id.unwrap();send(&mut app,Message::TreeSelect(space));app.settings.language=Locale::En;send(&mut app,Message::Tool(Tool::SetDark));
            let board=app.board_file_drop_scope().unwrap().board;let original_board=db.list_board_cards(board).unwrap();
            let mut tree=Tree::empty();
            let resize=|app:&mut App,pane:f32,size:Size,grid:bool|{
                send(app,Message::WindowResized(win,size.width,size.height));set_world_width(&mut app.panes,size.width,pane);app.world_w=pane;app.fix_pane_sizes(size.width);
                select(app,cat,grid);
            };
            let find=|app:&mut App,tree:&mut Tree,size:Size,id:i64,_name:&str|{
                let left=size.width-app.pane_width(PaneKind::World).unwrap();
                let labels=render_at_size(app,tree,size,None);
                let wanted=format!("[#{id}]");
                let mut candidates=labels.iter().filter(|(t,b)|t==&wanted&&b.x>=left&&b.x+b.width<=size.width&&b.y>=0.&&b.y+b.height<=size.height).map(|(_,b)|b.center()).collect::<Vec<_>>();
                candidates.sort_by(|a,b|a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
                // Use the persistent actual widget tree: a fresh probe
                // would reset the scroll position and test a different row.
                let at=candidates.iter().copied().find(|at|{
                    let mut emitted=Vec::new();
                    for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left),mouse::Event::ButtonPressed(mouse::Button::Right)]{
                        emitted.extend(dispatch_event_at_size(app,tree,size,*at,Event::Mouse(e)));
                    }
                    emitted.iter().any(|m|matches!(m,Message::WorldDragStart{object_id,..}if *object_id==id))
                        &&emitted.iter().any(|m|matches!(m,Message::ObjectSelect(object_id)if *object_id==id))
                        &&emitted.iter().any(|m|matches!(m,Message::CtxOpen(CtxMenu::Object(object_id))if *object_id==id))
                }).unwrap_or_else(||panic!("actual source {id} {wanted:?} not visible; candidates={candidates:?} labels={labels:?}"));
                at
            };
            let hover=|app:&mut App,tree:&mut Tree,size:Size,at:Point,tag:&str|{
                for m in dispatch_event_at_size(app,tree,size,at,Event::Mouse(mouse::Event::CursorMoved{position:at})){send(app,m);}
                let mut el=app.main_view();tree.diff(el.as_widget());let mut r=software();let n=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let vp=Rectangle::with_size(size);
                let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
                el.as_widget().draw(tree,&mut r,&theme,&style,Layout::new(&n),mouse::Cursor::Available(at),&vp);
                let mut overlay=el.as_widget_mut().overlay(tree,Layout::new(&n),&r,iced::Vector::ZERO).expect("actual object tooltip overlay");let layout=overlay.layout(&r,size);
                let mut only=software();overlay.draw(&mut only,&theme,&style,Layout::new(&layout),mouse::Cursor::Available(at));overlay.draw(&mut r,&theme,&style,Layout::new(&layout),mouse::Cursor::Available(at));drop(overlay);
                let Renderer::Secondary(mut skia)=only else{panic!()};let mut labels=Vec::new();
                for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                    let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                    if let(Some(name),Some(bounds))=(name,t.visible_bounds()){
                        if name.contains("[#"){
                            if let RenderedText::Paragraph{paragraph,..}=t{if let Some(p)=paragraph.upgrade(){
                                let glyphs=p.buffer().layout_runs().flat_map(|run|run.glyphs.iter()).collect::<Vec<_>>();
                                assert!(!glyphs.is_empty());assert_eq!(glyphs.iter().filter(|g|g.glyph_id==0).count(),0,"actual duplicate tooltip authored glyph fallback");
                            }}
                        }
                        labels.push((name,bounds*item.transformation()));
                    }
                }}}
                if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){let Renderer::Secondary(mut skia)=r else{panic!()};let(w,h)=(size.width as u32,size.height as u32);let mut pic=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();let phys=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&phys,&[vp],palette.background.base.color,&[]);toolbar_dropdown::tests::save_software_evidence(&pic,PathBuf::from(dir).join(format!("{tag}.png")));}
                labels
            };
            let scroll=|app:&mut App,tree:&mut Tree,size:Size,dy:f32|{
                let p=Point::new(size.width-40.,size.height-100.);
                for m in dispatch_event_at_size(app,tree,size,p,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Lines{x:0.,y:dy}})){send(app,m);}
            };
            for (tag,pane,size,grid) in [("cards",360.,Size::new(1500.,800.),false),("gallery",480.,Size::new(1920.,900.),true)]{
                resize(&mut app,pane,size,grid);render_at_size(&app,&mut tree,size,None);std::thread::sleep(Duration::from_millis(160));
                toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("a52-{tag}-normal"));
                let at_a=find(&mut app,&mut tree,size,a,name);let at_b=find(&mut app,&mut tree,size,b,name);
                assert_ne!(at_a,at_b);
                let ha=hover(&mut app,&mut tree,size,at_a,&format!("a52-{tag}-hover-a"));
                let hb=hover(&mut app,&mut tree,size,at_b,&format!("a52-{tag}-hover-b"));
                eprintln!("AUDIT52 {tag} a={a} pos={at_a:?} tooltip={ha:?}; b={b} pos={at_b:?} tooltip={hb:?}");
                assert!(ha.iter().any(|(s,r)|s.contains(name)&&s.contains(&format!("[#{a}]"))&&s.contains("Northern context")&&r.x>=0.&&r.x+r.width<=size.width&&r.y>=0.&&r.y+r.height<=size.height));
                assert!(hb.iter().any(|(s,r)|s.contains(name)&&s.contains(&format!("[#{b}]"))&&s.contains("Southern context")&&r.x>=0.&&r.x+r.width<=size.width&&r.y>=0.&&r.y+r.height<=size.height));
                // Move to the same-image pair in the single-column view and
                // prove native callback IDs differ although the old labels
                // and images do not.
                if !grid{scroll(&mut app,&mut tree,size,-100.);}
                let pc=find(&mut app,&mut tree,size,c,same_image_name);let pd=find(&mut app,&mut tree,size,d,same_image_name);assert_ne!(pc,pd);
                toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("a52-{tag}-same-image"));
                let hc=hover(&mut app,&mut tree,size,pc,&format!("a52-{tag}-same-image-hover"));
                assert!(hc.iter().any(|(s,r)|s.contains(same_image_name)&&s.contains(&format!("[#{c}]"))&&r.x>=0.&&r.x+r.width<=size.width&&r.y>=0.&&r.y+r.height<=size.height));
                let pd_labels=render_at_size(&app,&mut tree,size,None);assert!(pd_labels.iter().any(|(s,_)|s==&format!("[#{d}]")));
                if !grid{scroll(&mut app,&mut tree,size,100.);}
                assert_eq!(db.list_world_objects(cat).unwrap(),original);assert_eq!(db.list_board_cards(board).unwrap(),original_board);
            }
            // Same identity is visible before a native selection in every
            // interface language, including both themes and half-width Kana.
            for (locale,dark,grid,pane,size) in [(Locale::Ru,true,false,360.,Size::new(1500.,800.)),
                (Locale::Es,false,true,480.,Size::new(1920.,900.)),(Locale::ZhHans,true,false,360.,Size::new(1500.,800.)),(Locale::Ja,false,true,480.,Size::new(1920.,900.))]{
                app.settings.language=locale;send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                resize(&mut app,pane,size,grid);render_at_size(&app,&mut tree,size,None);std::thread::sleep(Duration::from_millis(160));
                let p=find(&mut app,&mut tree,size,a,name);let q=find(&mut app,&mut tree,size,b,name);assert_ne!(p,q);
                toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("a52-locale-{}-{grid}",locale.code()));
                let h=hover(&mut app,&mut tree,size,p,&format!("a52-locale-{}-hover",locale.code()));
                assert!(h.iter().any(|(s,_)|s.contains(&format!("[#{a}]"))&&s.contains("Northern context")));
                if !grid{scroll(&mut app,&mut tree,size,-100.);}
                let p=find(&mut app,&mut tree,size,c,same_image_name);
                let h=hover(&mut app,&mut tree,size,p,&format!("a52-locale-{}-cjk",locale.code()));
                assert!(h.iter().any(|(s,_)|s.contains(same_image_name)&&s.contains(&format!("[#{c}]"))));
                if !grid{scroll(&mut app,&mut tree,size,100.);}
            }
            // Native badge on second duplicate starts its exact real World
            // drag, not the first matching name, and persists the linked ID.
            app.settings.language=Locale::En;send(&mut app,Message::Tool(Tool::SetDark));
            let size=Size::new(1920.,900.);resize(&mut app,480.,size,true);render_at_size(&app,&mut tree,size,None);std::thread::sleep(Duration::from_millis(160));
            let from=find(&mut app,&mut tree,size,b,name);
            for m in dispatch_event_at_size(&mut app,&mut tree,size,from,Event::Mouse(mouse::Event::CursorMoved{position:from})){send(&mut app,m);}
            send(&mut app,Message::PointerMoved{window_id:win,x:from.x,y:from.y});
            let messages=dispatch_event_at_size(&mut app,&mut tree,size,from,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
            assert!(messages.iter().any(|m|matches!(m,Message::WorldDragStart{object_id,..}if *object_id==b)));
            for m in messages{send(&mut app,m);}send(&mut app,Message::PointerDown);
            let request=app.world_drag.as_ref().unwrap().request;
            actual_world_drag_release_at_size(&mut app,&mut tree,size,Point::new(560.,220.),request);
            let linked=db.list_board_cards(board).unwrap();assert_eq!(linked.len(),original_board.len()+1);assert_eq!(linked.last().unwrap().linked_object_id,Some(b));
            assert_eq!(db.list_world_objects(cat).unwrap(),original);
            // Existing search by description filters out one same-name
            // sibling; the surviving badge stays identical, not recalculated
            // from the filtered result alone. Actual input, click and edit.
            let size=Size::new(1500.,800.);resize(&mut app,360.,size,false);render_at_size(&app,&mut tree,size,None);std::thread::sleep(Duration::from_millis(160));
            let labels=render_at_size(&app,&mut tree,size,None);
            let title=labels.iter().filter(|(s,_)|s=="Identity QA").max_by(|(_,a),(_,b)|a.x.total_cmp(&b.x)).unwrap().1;
            let search_at=Point::new(title.x+14.,title.center().y+26.);
            let click_search=|app:&mut App,tree:&mut Tree|{
                let mut messages=Vec::new();for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{messages.extend(dispatch_event_at_size(app,tree,size,search_at,Event::Mouse(e)));}
                assert!(messages.iter().any(|m|matches!(m,Message::ToggleWorldSearch)));for m in messages{send(app,m);}
            };
            click_search(&mut app,&mut tree);assert!(app.world_search_open);
            let ph=render_at_size(&app,&mut tree,size,None).into_iter().find(|(t,_)|t==crate::i18n_catalog::tr(Locale::En,crate::i18n_catalog::UiKey::WorldTreeWorldObjectSearchHint)).unwrap().1.center();
            for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{for m in dispatch_event_at_size(&mut app,&mut tree,size,ph,Event::Mouse(e)){send(&mut app,m);}}
            for ch in "Northern".chars(){let k=Key::Character(ch.to_string().into());let event=Event::Keyboard(keyboard::Event::KeyPressed{key:k.clone(),modified_key:k,physical_key:keyboard::key::Physical::Code(keyboard::key::Code::KeyN),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:Some(ch.to_string().into())});
                let messages=dispatch_event_at_size(&mut app,&mut tree,size,ph,event);assert!(messages.iter().any(|m|matches!(m,Message::ObjectSearchInput(_))));for m in messages{send(&mut app,m);}
            }
            assert_eq!(app.object_search,"Northern");
            let labels=render_at_size(&app,&mut tree,size,None);assert!(labels.iter().any(|(t,_)|t==&format!("[#{a}]")));assert!(!labels.iter().any(|(t,_)|t==&format!("[#{b}]")));
            toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,"a52-filtered-duplicate");
            let at=find(&mut app,&mut tree,size,a,name);
            let messages=toolbar_dropdown::tests::click(&app,&mut tree,size,at);assert!(messages.iter().any(|m|matches!(m,Message::ObjectSelect(id)if *id==a)));
            for m in messages{send(&mut app,m);}assert_eq!(app.selected_object,Some(a));assert!(app.object_window);assert_eq!(app.object_name,name);
            send(&mut app,Message::ObjectNameInput("Northern distinct QA".into()));send(&mut app,Message::WorldAction(WorldAction::SaveObject));
            assert_eq!(db.get_world_object(a).unwrap().unwrap().name,"Northern distinct QA");assert_eq!(db.get_world_object(b).unwrap().unwrap(),original.iter().find(|o|o.id==b).unwrap().clone());
            if app.object_window{send(&mut app,Message::ObjectWindowClose);}
            click_search(&mut app,&mut tree);assert!(!app.world_search_open);
            let labels=render_at_size(&app,&mut tree,size,None);assert!(!labels.iter().any(|(t,_)|t==&format!("[#{a}]")||t==&format!("[#{b}]")));
            assert!(labels.iter().any(|(t,_)|t==name));toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,"a52-after-rename");
            assert_eq!(db.list_board_cards(board).unwrap(),linked);
            for old in original.iter().filter(|o|o.id!=a){assert_eq!(db.get_world_object(old.id).unwrap().unwrap(),*old);}
            assert!(db.get_world_object(unique).unwrap().is_some());
            drop(app);let mut reopened=open(&path);send(&mut reopened,Message::TreeSelect(space));reopened.settings.language=Locale::En;
            let win2=reopened.main_window_id.unwrap();let size=Size::new(1920.,900.);send(&mut reopened,Message::WindowResized(win2,size.width,size.height));set_world_width(&mut reopened.panes,size.width,480.);reopened.world_w=480.;reopened.fix_pane_sizes(size.width);select(&mut reopened,cat,true);
            let mut fresh=Tree::empty();let labels=render_at_size(&reopened,&mut fresh,size,None);
            assert!(!labels.iter().any(|(t,_)|t==&format!("[#{a}]")||t==&format!("[#{b}]")));assert!(labels.iter().any(|(t,_)|t==&format!("[#{c}]"))&&labels.iter().any(|(t,_)|t==&format!("[#{d}]")));
            assert_eq!(db.list_board_cards(board).unwrap(),linked);assert_eq!(db.connection().query_row("PRAGMA integrity_check",[],|row|row.get::<_,String>(0)).unwrap(),"ok");
            eprintln!("AUDIT52 after native duplicate badges in both modes/five locales, tooltip/full identity, actual scroll, unique data, active-filter badge, exact drag/edit, rename/reopen and DB integrity PASS");

        });
    }

    #[test]
    fn actual_audit51_duplicate_adaptive_replacement_identifies_exact_source_and_target(){
        use crate::i18n::Locale;
        use crate::i18n_catalog::{UiKey,tr};
        use writer_world_core::board_adaptive::{AdaptiveFields,AdaptiveValue};
        let(dir,path,_page,space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("adaptive-identity-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();let mut app=open(&path);
            let size=Size::new(1500.,800.);let win=app.main_window_id.unwrap();
            send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(Tool::SetDark));
            app.settings.language=Locale::En;send(&mut app,Message::TreeSelect(space));let board=app.board_file_drop_scope().unwrap().board;
            let org=&objects[3];let category=db.list_categories().unwrap().into_iter().find(|c|c.id==org.0).unwrap();
            let second=db.create_world_object(org.0,&org.2).unwrap();let incoming=db.create_world_object(org.0,&org.2).unwrap();
            // The identical authored names/category are deliberately
            // distinguishable by separate pictures and stable database IDs.
            for (id,rgba) in [(org.1,[140,45,65,255]),(second,[45,130,80,255]),(incoming,[65,80,165,255])]{
                let image=dir.path().join(format!("org-{id}.png"));image::RgbaImage::from_pixel(19,15,image::Rgba(rgba)).save(&image).unwrap();
                let asset=db.add_asset(&image).unwrap();db.update_world_object(id,&WorldObjectPatch{image_path:Some(asset),..Default::default()}).unwrap();
            }
            let id=db.create_board_card(board,"Hero QA","character",75.,65.).unwrap();
            let original=db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==id).unwrap();
            let first=db.attach_world_to_board_adaptive_verified(space,&original,&db.get_world_object(org.1).unwrap().unwrap(),&category,None,false).unwrap();
            let both=db.attach_world_to_board_adaptive_verified(space,&first,&db.get_world_object(second).unwrap().unwrap(),&category,None,false).unwrap();
            let mut fields=AdaptiveFields::read(&both.extra_json).unwrap();fields.rename(1,"Membership".into()).unwrap();fields.rename(2,"Membership".into()).unwrap();
            fields.move_to(2,0).unwrap();
            let title=format!("{} 資料 {p}", "Long custom field name ".repeat(5),p="{p0}");
            let text_id=fields.add_text(title.clone(),"Authored text Ω 漢字\nSecond line".into()).unwrap();let empty_id=fields.add_empty("Other field".into()).unwrap();
            let saved=db.save_board_adaptive_verified(space,&both,&fields).unwrap();
            let neighbor=db.create_board_card(board,"Neighbor QA","note",550.,80.).unwrap();
            let before=db.list_board_cards(board).unwrap();let world_before=db.list_world_objects(org.0).unwrap();
            app.load_graph();app.board_zoom=0.75;app.graph_offset=(0.,0.);app.board_entry_fit_pending=None;
            let mut tree=Tree::empty();select(&mut app,org.0,false);render_at_size(&app,&mut tree,size,Some("a51-multi-board"));
            let probe=Point::new(size.width*0.47,size.height*0.43);
            let msgs=dispatch_event_at_size(&mut app,&mut tree,size,probe,Event::Window(iced::window::Event::FileDropped(dir.path().join("unused.txt"))));
            let (x,y)=msgs.iter().find_map(|m|match m{Message::BoardTextFileDropped{x,y,..}=>Some((*x,*y)),_=>None}).unwrap();
            let origin=Point::new(probe.x-x as f32*app.board_zoom,probe.y-y as f32*app.board_zoom);
            let start=|app:&mut App,tree:&mut Tree,object_id:i64,name:&str|{
                let left=size.width-app.pane_width(PaneKind::World).unwrap_or(480.);
                let labels=render_at_size(app,tree,size,None);let candidates=labels.iter().filter(|(t,b)|{
                    let shown=t.strip_suffix('…').or_else(||t.strip_suffix("..."));
                    (t==name||shown.is_some_and(|p|!p.is_empty()&&name.starts_with(p)))&&b.x>=left&&b.x+b.width<=size.width&&b.y>=0.&&b.y+b.height<=size.height
                }).map(|(_,b)|b.center()).collect::<Vec<_>>();
                let at=candidates.iter().copied().find(|at|{
                    let mut probe=Tree::empty();
                    dispatch_event_at_size(app,&mut probe,size,*at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))).iter().any(|m|matches!(m,Message::WorldDragStart{object_id:id,..}if *id==object_id))
                }).unwrap_or_else(||panic!("native exact duplicate World source {object_id} missing from {candidates:?}"));
                for m in dispatch_event_at_size(app,tree,size,at,Event::Mouse(mouse::Event::CursorMoved{position:at})){send(app,m);}
                send(app,Message::PointerMoved{window_id:app.main_window_id.unwrap(),x:at.x,y:at.y});
                let messages=dispatch_event_at_size(app,tree,size,at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
                assert!(messages.iter().any(|m|matches!(m,Message::WorldDragStart{object_id:id,..}if *id==object_id)));
                for m in messages{send(app,m);}send(app,Message::PointerDown);
                app.world_drag.as_ref().expect("actual duplicate source drag").request
            };
            let drop_slot=|app:&mut App,tree:&mut Tree,slot:u64,source:i64,name:&str|{
                let card=app.graph_cards.iter().find(|c|c.id==id).unwrap().clone();
                let r=board_adaptive_canvas::slot_bounds(&card,slot).unwrap();
                let point=Point::new(origin.x+r.center().x*app.board_zoom,origin.y+r.center().y*app.board_zoom);
                assert!(point.x< size.width-app.pane_width(PaneKind::World).unwrap()&&point.y<size.height-40.);
                let request=start(app,tree,source,name);
                let actual=actual_world_drag_release_at_size(app,tree,size,point,request);
                assert!((actual.0-r.center().x as f64).abs()<0.5&&(actual.1-r.center().y as f64).abs()<0.5,"actual slot hit {actual:?} {r:?}");
            };
            let click=|app:&mut App,tree:&mut Tree,key:UiKey,accept:bool|{
                let label=tr(app.settings.language,key);
                let at=toolbar_dropdown::tests::format_labels(app,tree,size).iter().rev().find(|(t,b)|t==label&&b.x>=0.&&b.y>=0.&&b.x+b.width<=size.width&&b.y+b.height<=size.height).expect("actual confirmation button").1.center();
                let messages=toolbar_dropdown::tests::click(app,tree,size,at);
                assert!(messages.iter().any(|m|matches!(m,Message::AdaptiveDropConfirm{accept:a,..}if *a==accept)));
                for m in messages{send(app,m);}
            };
            let capture=|app:&App,tree:&mut Tree,tag:&str|{
                let labels=toolbar_dropdown::tests::format_labels(app,tree,size);
                toolbar_dropdown::tests::frame(app,tree,size,1.,tag);
                let origin=app.measured_float_origin(FloatKind::BoardCard);
                labels.into_iter().filter(|(_,r)|r.x>=origin.0&&r.x+r.width<=origin.0+460.&&r.y>=origin.1&&r.y+r.height<=origin.1+340.).map(|(x,_)|x).collect::<Vec<_>>()
            };

            let expected_context=|locale:Locale,ordinal:usize,old_id:i64,source:i64,name:&str|{
                crate::i18n_catalog::with_locale(locale,||{
                    let field=crate::i18n_catalog::format(locale,UiKey::AdaptiveReplaceNamedField,&[("p0",&ordinal.to_string()),("p1","Membership")]).unwrap();
                    let old=crate::i18n_catalog::format(locale,UiKey::AdaptiveReplaceCurrentObject,&[("p0",&format!("[#{old_id}] {}",org.2))]).unwrap();
                    let ask=crate::i18n_catalog::format(locale,UiKey::AdaptiveReplaceQuestion,&[("p0",&format!("[#{source}] {name}")),("p1",world_form::category_label(&category))]).unwrap();
                    [field,old,ask]
                })
            };
            for (locale,dark) in [(Locale::En,true),(Locale::Ru,true),(Locale::Es,false),(Locale::ZhHans,true),(Locale::Ja,false)]{
                app.settings.language=locale;send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                for (slot,old_id,ordinal) in [(2,second,1),(1,org.1,2)]{
                    drop_slot(&mut app,&mut tree,slot,incoming,&org.2);assert!(app.board_ux.adaptive_confirm.is_some());
                    let tag=if locale==Locale::En{format!("a51-duplicate-field-{ordinal}")}else{format!("a51-{}-field-{ordinal}",locale.code())};
                    let labels=capture(&app,&mut tree,&tag);
                    eprintln!("AUDIT51 {locale:?} target slot={slot} ordinal={ordinal} prior={old_id} incoming={incoming} modal={labels:?}");
                    for expected in expected_context(locale,ordinal,old_id,incoming,&org.2){assert!(labels.contains(&expected),"complete actual identity {expected:?} missing in {labels:?}");}
                    assert_eq!(db.list_board_cards(board).unwrap(),before);
                    click(&mut app,&mut tree,UiKey::BoardCancel,false);assert!(app.board_ux.adaptive_confirm.is_none());assert_eq!(db.list_board_cards(board).unwrap(),before);
                }
            }
            assert_eq!(db.list_world_objects(org.0).unwrap(),world_before);assert_eq!(db.list_board_cards(board).unwrap().iter().find(|c|c.id==neighbor).unwrap().extra_json,"{}");
            assert_eq!(AdaptiveFields::read(&saved.extra_json).unwrap().get(text_id).unwrap().value,fields.get(text_id).unwrap().value);
            assert_eq!(fields.get(empty_id).unwrap().value,AdaptiveValue::Empty);
            // Long authored target label and existing multiline content are
            // wrapped in the confirmation rather than silently truncated.
            app.settings.language=Locale::En;send(&mut app,Message::Tool(Tool::SetDark));
            drop_slot(&mut app,&mut tree,text_id,incoming,&org.2);let labels=capture(&app,&mut tree,"a51-long-text-target");
            let field=crate::i18n_catalog::format(Locale::En,UiKey::AdaptiveReplaceNamedField,&[("p0","3"),("p1",&title)]).unwrap();
            assert!(labels.contains(&field),"full authored label absent {labels:?}");
            assert!(labels.iter().any(|s|s.starts_with("Current text: Authored text Ω 漢字")&&s.contains("Second line")));
            assert!(labels.iter().any(|s|s.contains(&format!("[#{incoming}]"))));
            click(&mut app,&mut tree,UiKey::BoardCancel,false);assert_eq!(db.list_board_cards(board).unwrap(),before);
            // Deliberate native Replace changes only the clicked stable slot,
            // not the other identically labeled slot, authored text or node.
            drop_slot(&mut app,&mut tree,2,incoming,&org.2);let stale_request=app.board_ux.adaptive_confirm.as_ref().unwrap().request;
            click(&mut app,&mut tree,UiKey::BoardReplace,true);assert!(app.board_ux.adaptive_confirm.is_none());
            let after=db.list_board_cards(board).unwrap();
            let changed=after.iter().find(|c|c.id==id).unwrap();let mut expected=fields.clone();
            expected.slots.iter_mut().find(|r|r.slot_id==2).unwrap().value=AdaptiveValue::World{world_object_id:incoming};
            assert_eq!(AdaptiveFields::read(&changed.extra_json).unwrap(),expected);
            let mut geometry=changed.clone();geometry.extra_json=saved.extra_json.clone();assert_eq!(geometry,saved);
            assert_eq!(after.iter().find(|c|c.id==neighbor),before.iter().find(|c|c.id==neighbor));assert_eq!(after.len(),before.len());assert_eq!(db.list_world_objects(org.0).unwrap(),world_before);
            toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,"a51-after-replace");
            // Actual World save and scoped native image picker completion
            // refresh the live link without altering board-local field data.
            send(&mut app,Message::ObjectSelect(incoming));let renamed="Updated organization 資料";
            send(&mut app,Message::ObjectNameInput(renamed.into()));send(&mut app,Message::WorldAction(WorldAction::SaveObject));
            assert_eq!(app.graph_adaptive_displays[&incoming].name,renamed);
            let replacement_art=dir.path().join("updated-org.png");image::RgbaImage::from_pixel(31,23,image::Rgba([190,130,45,255])).save(&replacement_art).unwrap();
            let retry=Message::WorldAction(WorldAction::PickImage);let request=app.begin_image_pick(&retry).expect("live scoped World image dialog");
            send(&mut app,Message::ImagePicked(request,Box::new(retry),Some(replacement_art)));
            assert_eq!(app.graph_adaptive_displays[&incoming].image.as_ref().unwrap().1,(31,23));assert_eq!(db.list_board_cards(board).unwrap(),after);
            if app.object_window{send(&mut app,Message::ObjectWindowClose);}
            toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,"a51-live-world-refresh");
            // A stale captured source or previous request cannot replace a
            // different occupied slot, even after the confirmation opens.
            select(&mut app,org.0,false);drop_slot(&mut app,&mut tree,1,incoming,renamed);
            let (_request,scope)={let p=app.board_ux.adaptive_confirm.as_ref().unwrap();(p.request,p.scope)};
            send(&mut app,Message::AdaptiveDropConfirm{request:stale_request,scope,accept:true});assert_eq!(db.list_board_cards(board).unwrap(),after);
            db.update_world_object(incoming,&WorldObjectPatch{name:Some("External rename QA".into()),..Default::default()}).unwrap();
            click(&mut app,&mut tree,UiKey::BoardReplace,true);assert!(app.board_ux.adaptive_confirm.is_some());assert_eq!(db.list_board_cards(board).unwrap(),after);
            let stale_labels=capture(&app,&mut tree,"a51-stale-source");assert!(!stale_labels.iter().any(|s|s==tr(Locale::En,UiKey::BoardReplace)));
            click(&mut app,&mut tree,UiKey::BoardClose,false);assert!(app.board_ux.adaptive_confirm.is_none());assert_eq!(db.list_board_cards(board).unwrap(),after);
            assert_eq!(app.graph_adaptive_displays[&incoming].name,"External rename QA");
            assert_eq!(db.get_world_object(incoming).unwrap().unwrap().name,"External rename QA");
            drop(app);let mut reopened=open(&path);send(&mut reopened,Message::TreeSelect(space));
            assert_eq!(db.list_board_cards(board).unwrap(),after);let saved_reopened=reopened.graph_cards.iter().find(|c|c.id==id).unwrap();
            assert_eq!(AdaptiveFields::read(&saved_reopened.extra_json).unwrap(),expected);
            assert_eq!(reopened.graph_adaptive_displays[&incoming].name,"External rename QA");assert_eq!(reopened.graph_adaptive_displays[&incoming].image.as_ref().unwrap().1,(31,23));
            assert_eq!(db.connection().query_row("PRAGMA integrity_check",[],|row|row.get::<_,String>(0)).unwrap(),"ok");
            eprintln!("AUDIT51 AFTER native duplicate identity five locales, exact cancel/replace, long target wrap, live name/image refresh, stale source rejection, reopen and DB integrity PASS");

        });
    }


    #[test]
    fn actual_audit51_long_confirmation_scroll_keeps_actions_and_full_authored_identity(){
        use crate::i18n::Locale;
        use crate::i18n_catalog::{UiKey,tr};
        use writer_world_core::board_adaptive::AdaptiveFields;
        let(dir,path,_page,space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("adaptive-long-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();let mut app=open(&path);
            let size=Size::new(1500.,800.);let win=app.main_window_id.unwrap();
            send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(Tool::SetDark));
            app.settings.language=Locale::En;send(&mut app,Message::TreeSelect(space));let board=app.board_file_drop_scope().unwrap().board;
            let org=&objects[3];let category=db.list_categories().unwrap().into_iter().find(|c|c.id==org.0).unwrap();
            let prior=format!("{} PRIOR-END 資料","Very long original organization name ".repeat(14));
            let incoming_name=format!("{} INCOMING-END 漢字","Very long incoming organization name ".repeat(14));
            db.update_world_object(org.1,&WorldObjectPatch{name:Some(prior.clone()),..Default::default()}).unwrap();
            let incoming=db.create_world_object(org.0,&incoming_name).unwrap();
            let id=db.create_board_card(board,"Hero QA","character",75.,65.).unwrap();
            let original=db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==id).unwrap();
            let linked=db.attach_world_to_board_adaptive_verified(space,&original,&db.get_world_object(org.1).unwrap().unwrap(),&category,None,false).unwrap();
            let label=format!("{} LABEL-END 資料","Very long authored custom field label ".repeat(14));assert!(label.len()<1024);
            let mut fields=AdaptiveFields::read(&linked.extra_json).unwrap();fields.rename(1,label.clone()).unwrap();
            let saved=db.save_board_adaptive_verified(space,&linked,&fields).unwrap();
            let before=db.list_board_cards(board).unwrap();let world_before=db.list_world_objects(org.0).unwrap();
            app.load_graph();app.board_zoom=0.75;app.graph_offset=(0.,0.);app.board_entry_fit_pending=None;
            let scope=app.board_file_drop_scope().unwrap();
            crate::i18n_catalog::with_locale(Locale::En,||app.attach_adaptive_drop(scope,saved,db.get_world_object(incoming).unwrap().unwrap(),category.clone(),board_adaptive_canvas::DropTarget::Slot(1))).unwrap();
            let mut tree=Tree::empty();
            let labels=|app:&App,tree:&mut Tree|toolbar_dropdown::tests::format_labels(app,tree,size);
            let button_at=|labels:&[(String,Rectangle)],key:UiKey|{
                let p=labels.iter().find(|(t,r)|t==tr(Locale::En,key)&&r.x>=0.&&r.y>=0.&&r.x+r.width<=size.width&&r.y+r.height<=size.height).expect("actual reachable action").1;
                p.center()
            };
            let top=labels(&app,&mut tree);
            let cancel_at=button_at(&top,UiKey::BoardCancel);let replace_at=button_at(&top,UiKey::BoardReplace);
            let field=crate::i18n_catalog::format(Locale::En,UiKey::AdaptiveReplaceNamedField,&[("p0","1"),("p1",&label)]).unwrap();
            let old=crate::i18n_catalog::format(Locale::En,UiKey::AdaptiveReplaceCurrentObject,&[("p0",&format!("[#{}] {}",org.1,prior))]).unwrap();
            let ask=crate::i18n_catalog::with_locale(Locale::En,||crate::i18n_catalog::format(Locale::En,UiKey::AdaptiveReplaceQuestion,&[("p0",&format!("[#{incoming}] {incoming_name}")),("p1",world_form::category_label(&category))]).unwrap());
            let field_top=top.iter().find(|(s,_)|s==&field).expect("actual full wrapped field title").1;
            let origin=app.measured_float_origin(FloatKind::BoardCard);let at=Point::new(origin.0+220.,origin.1+130.);
            toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,"a51-long-scroll-top");
            let zoom=app.board_zoom;
            let (st,msgs)=toolbar_dropdown::tests::event_at(&app,&mut tree,size,at,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Lines{x:0.,y:-100.}}));
            assert_eq!(st,event::Status::Captured);for m in msgs{send(&mut app,m);}
            let bottom=labels(&app,&mut tree);
            let prior_row=bottom.iter().find(|(s,_)|s==&old);
            let question=bottom.iter().find(|(s,_)|s==&ask).expect("actual full incoming title after scrolling");
            assert!(question.1.y<replace_at.y,"incoming identity fits before pinned actions {:?}",question.1);
            // The floating scrollbar must not cover the last glyphs of
            // any wrapped line. The modal's internal right edge is inset
            // by its padding; reserve a further 14px content margin.
            assert!(question.1.x+question.1.width<=origin.0+460.-26.+0.5,"actual incoming text overlaps scrollbar {:?}",question.1);
            // The same wrapping labels move up with the scroll area, but
            // both native actions stay at the original screen coordinates.
            if let Some((_,bounds))=bottom.iter().find(|(s,_)|s==&field){assert!(bounds.y<field_top.y-1.);}
            else{assert!(prior_row.is_some()||question.1.height>0.);}
            assert_eq!(button_at(&bottom,UiKey::BoardCancel),cancel_at);assert_eq!(button_at(&bottom,UiKey::BoardReplace),replace_at);assert_eq!(app.board_zoom,zoom);
            toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,"a51-long-scroll-bottom");
            let messages=toolbar_dropdown::tests::click(&app,&mut tree,size,cancel_at);assert!(messages.iter().any(|m|matches!(m,Message::AdaptiveDropConfirm{accept:false,..})));for m in messages{send(&mut app,m);}
            assert!(app.board_ux.adaptive_confirm.is_none());assert_eq!(db.list_board_cards(board).unwrap(),before);assert_eq!(db.list_world_objects(org.0).unwrap(),world_before);
            eprintln!("AUDIT51 long full authored names/title scroll, pinned native actions and cancel PASS");
        });
    }

    #[test]
    fn actual_world_drop_refusals_show_complete_actionable_status_at_min_and_wide(){
        use writer_world_core::board_fields::{BoardFields,BoardFieldTarget};
        let mut violations=vec![];
        for (size,dark,tag) in [(Size::new(1500.,800.),true,"min-dark"),(SIZE,false,"wide-light")]{
            let(dir,path,page,space,_map,objects)=fixture();
            crate::settings::with_test_file(dir.path().join("world-drop-notice-settings.json"),||{
                let db=ProjectDatabase::open(&path).unwrap();let mut app=open(&path);
                let win=app.main_window_id.unwrap();send(&mut app,Message::WindowResized(win,size.width,size.height));
                send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                send(&mut app,Message::TreeSelect(space));
                app.board_zoom=1.;app.graph_offset=(0.,0.);
                let scope=app.board_file_drop_scope().unwrap();
                let (cat,id,name,_)=&objects[0];select(&mut app,*cat,false);
                let big=db.create_board_card(scope.board,"Большая карта","location",20.,20.).unwrap();
                app.load_graph();let mut tree=Tree::empty();render_at_size(&app,&mut tree,size,None);
                let view=app.board_viewport.get().unwrap();
                db.update_board_card(big,&BoardCardPatch{width:Some((view.width-40.) as f64),height:Some((view.height-40.) as f64),..Default::default()}).unwrap();
                app.load_graph();render_at_size(&app,&mut tree,size,None);
                let probe=Point::new(size.width*0.47,size.height*0.45);
                let messages=dispatch_event_at_size(&mut app,&mut tree,size,probe,Event::Window(iced::window::Event::FileDropped(dir.path().join("unused.txt"))));
                let (x,y)=messages.iter().find_map(|m|match m{Message::BoardTextFileDropped{x,y,..}=>Some((*x,*y)),_=>None}).unwrap();
                let origin=Point::new(probe.x-x as f32,probe.y-y as f32);
                let target=Point::new(origin.x+10.,origin.y+60.);
                let manuscript=db.get_page(page).unwrap().unwrap();let space_row=db.get_page(space).unwrap().unwrap();
                let source=db.get_world_object(*id).unwrap().unwrap();
                let before=db.list_board_cards(scope.board).unwrap();
                let count=app.project.as_ref().unwrap().db.connection().total_changes();
                let request=actual_world_drag_press_at_size(&mut app,&mut tree,size,name,*id);
                actual_world_drag_release_at_size(&mut app,&mut tree,size,target,request);
                assert_eq!(app.status,"Нет свободного места для карточки. Уменьшите масштаб или освободите место.");
                assert_eq!(db.list_board_cards(scope.board).unwrap(),before);
                assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
                let stage=format!("world-drop-{tag}-no-slot");
                if !actual_world_notice_frame(&app,&mut tree,size,&stage){violations.push(stage);}

                // Standard occupied portrait, created with actual saved
                // independent snapshot. Incompatible location release must
                // refuse, not overwrite or create a card.
                db.delete_board_card(big).unwrap();
                let character=db.create_board_card(scope.board,"Герой карточки","character",100.,100.).unwrap();
                let old=db.list_board_cards(scope.board).unwrap()[0].clone();
                let saved=db.copy_world_to_board_field_verified(space,&old,&source,"Персонажи","character",BoardFieldTarget::Portrait,false).unwrap();
                assert!(BoardFields::read(&saved.extra_json).unwrap().target_is_occupied(BoardFieldTarget::Portrait));
                let (cat2,id2,name2,_)=&objects[1];select(&mut app,*cat2,false);app.load_graph();
                let field=Point::new(150.,180.);assert_eq!(board_cards::hit_world_field(&saved,field),Some(BoardFieldTarget::Portrait));
                let target=Point::new(origin.x+field.x,origin.y+field.y);
                let count=app.project.as_ref().unwrap().db.connection().total_changes();
                let request=actual_world_drag_press_at_size(&mut app,&mut tree,size,name2,*id2);
                actual_world_drag_release_at_size(&mut app,&mut tree,size,target,request);
                assert_eq!(app.status,format!("Этот объект не подходит для поля «{}».",BoardFieldTarget::Portrait.label()));
                assert_eq!(db.list_board_cards(scope.board).unwrap(),vec![saved.clone()]);
                assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
                assert!(app.board_ux.field_picker.is_none());
                let stage=format!("world-drop-{tag}-bad-field");
                if !actual_world_notice_frame(&app,&mut tree,size,&stage){violations.push(stage);}

                // Real release after an external source name edit while
                // the gesture is held, and then external board change
                // while the actual painted canvas remains unchanged.
                let free=Point::new(origin.x+480.,origin.y+50.);
                select(&mut app,*cat,false);
                let request=actual_world_drag_press_at_size(&mut app,&mut tree,size,name,*id);
                db.update_world_object(*id,&WorldObjectPatch{name:Some("Ада обновлена".into()),..Default::default()}).unwrap();
                let updated=db.get_world_object(*id).unwrap().unwrap();
                let count=app.project.as_ref().unwrap().db.connection().total_changes();
                actual_world_drag_release_at_size(&mut app,&mut tree,size,free,request);
                assert_eq!(app.status,"Объект или категория изменились. Повторите перетаскивание.");
                assert_eq!(db.list_board_cards(scope.board).unwrap(),vec![saved.clone()]);
                assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
                let stage=format!("world-drop-{tag}-stale-source");
                if !actual_world_notice_frame(&app,&mut tree,size,&stage){violations.push(stage);}
                let request=actual_world_drag_press_at_size(&mut app,&mut tree,size,&updated.name,*id);
                db.create_board_card(scope.board,"Внешняя карточка","note",500.,350.).unwrap();
                let external=db.list_board_cards(scope.board).unwrap();
                assert_eq!(app.graph_cards,vec![saved.clone()]);
                let count=app.project.as_ref().unwrap().db.connection().total_changes();
                actual_world_drag_release_at_size(&mut app,&mut tree,size,free,request);
                assert!(app.status.starts_with("Не удалось создать связанную карточку:")&&app.status.contains("Повторите перетаскивание"),"{}",app.status);
                assert_eq!(db.list_board_cards(scope.board).unwrap(),external);
                assert_eq!(app.graph_cards,external);
                assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
                let stage=format!("world-drop-{tag}-stale-board");
                if !actual_world_notice_frame(&app,&mut tree,size,&stage){violations.push(stage);}
                assert_eq!(app.board_world_drop_notice(),Some((scope,app.status.as_str())));
                if dark{
                    let nonce=app.board_ux.world_drop_notice_request;let status=app.status.clone();
                    send(&mut app,Message::Tool(Tool::SetLight));
                    assert!(actual_world_notice_frame(&app,&mut tree,size,"world-drop-min-light-stale-board"));
                    send(&mut app,Message::WindowResized(win,SIZE.width,SIZE.height));
                    assert!(actual_world_notice_frame(&app,&mut tree,SIZE,"world-drop-resized-wide-same-notice"));
                    send(&mut app,Message::WindowResized(win,size.width,size.height));
                    send(&mut app,Message::Tool(Tool::SetDark));
                    assert!(actual_world_notice_frame(&app,&mut tree,size,"world-drop-resized-min-same-notice"));
                    assert_eq!(app.board_ux.world_drop_notice_request,nonce);assert_eq!(app.status,status);
                }
                assert_eq!(db.get_page(page).unwrap().unwrap(),manuscript);assert_eq!(db.get_page(space).unwrap().unwrap(),space_row);
                assert_eq!(db.get_world_object(*id).unwrap().unwrap(),updated);
                assert_eq!(db.list_board_cards(scope.board).unwrap()[0].id,character);
            });
        }
        assert!(violations.is_empty(),"actual World drop refusal text clipped: {violations:?}");
    }

    #[test]
    fn actual_world_drop_notice_dismiss_retry_scope_and_exact_coordinates(){
        let(dir,path,page,space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("world-drop-notice-lifecycle.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();
            let other_space=db.create_space_file_verified(None).unwrap();
            db.update_page(other_space,&PagePatch{title:Some("Вторая доска QA".into()),..Default::default()}).unwrap();
            let other_board=db.get_page(other_space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse::<i64>().unwrap();
            let mut app=open(&path);let size=Size::new(1500.,800.);let win=app.main_window_id.unwrap();
            send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(Tool::SetDark));
            send(&mut app,Message::TreeSelect(space));app.board_zoom=1.;app.graph_offset=(0.,0.);
            let scope=app.board_file_drop_scope().unwrap();
            let character=db.create_board_card(scope.board,"Карточка QA","character",100.,100.).unwrap();
            app.load_graph();let before=db.list_board_cards(scope.board).unwrap();
            let (cat,id,name,_)=&objects[1];select(&mut app,*cat,false);
            let source=db.get_world_object(*id).unwrap().unwrap();let chapter=db.get_page(page).unwrap().unwrap();
            let mut tree=Tree::empty();render_at_size(&app,&mut tree,size,None);
            let baseline_view=app.board_viewport.get().unwrap();
            let probe=Point::new(700.,425.);
            let file_event=|a:&mut App,t:&mut Tree,point:Point,path:&PathBuf|{
                dispatch_event_at_size(a,t,size,point,Event::Window(iced::window::Event::FileDropped(path.clone())))
                    .into_iter().find(|m|matches!(m,Message::BoardTextFileDropped{..})).expect("native board file event")
            };
            let unused=dir.path().join("unused.txt");
            let (px,py)=match file_event(&mut app,&mut tree,probe,&unused){Message::BoardTextFileDropped{x,y,..}=>(x,y),_=>unreachable!()};
            let origin=Point::new(probe.x-px as f32,probe.y-py as f32);
            let field=Point::new(origin.x+150.,origin.y+180.);
            let clear=Point::new(origin.x+500.,origin.y+80.);
            let bad=|a:&mut App,t:&mut Tree|{
                let r=actual_world_drag_press_at_size(a,t,size,name,*id);
                actual_world_drag_release_at_size(a,t,size,field,r);
                assert!(a.status.contains("не подходит для поля"));assert!(a.board_world_drop_notice().is_some());
                assert!(a.board_ux.field_picker.is_none());
            };
            let click_dismiss=|a:&mut App,t:&mut Tree|{
                let labels=render_at_size(a,t,size,None);
                let pt=labels.iter().find(|(s,b)|s=="Закрыть"&&b.y>size.height-160.&&b.y+b.height<=size.height).expect("actual visible notice close").1.center();
                let mut clicked=None;
                for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    for m in dispatch_event_at_size(a,t,size,pt,Event::Mouse(e)){
                        if matches!(&m,Message::DismissWorldDropNotice{..}|Message::DismissDocumentDropNotice{..}){clicked=Some(m.clone());}
                        send(a,m);
                    }
                }
                let selected=clicked.expect("real dismissal mouse click");
                eprintln!("actual dismiss click: {selected:?}");
                selected
            };
            let count=app.project.as_ref().unwrap().db.connection().total_changes();
            bad(&mut app,&mut tree);
            assert!(actual_world_notice_frame(&app,&mut tree,size,"world-drop-lifecycle-first-refusal"));
            assert!(app.board_viewport.get().unwrap().height<baseline_view.height);
            let old=click_dismiss(&mut app,&mut tree);assert!(matches!(old,Message::DismissWorldDropNotice{scope:s,..}if s==scope));
            assert!(app.status.is_empty());assert!(app.board_world_drop_notice().is_none());
            render_at_size(&app,&mut tree,size,Some("world-drop-lifecycle-dismissed"));
            assert_eq!(app.board_viewport.get(),Some(baseline_view));
            bad(&mut app,&mut tree);
            let repeated=app.status.clone();let nonce=app.board_ux.world_drop_notice_request;
            send(&mut app,old.clone());
            assert_eq!(app.status,repeated);assert_eq!(app.board_world_drop_notice(),Some((scope,repeated.as_str())));
            assert_eq!(app.board_ux.world_drop_notice_request,nonce);
            assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
            // Do not click away the second notice: a fresh valid World
            // gesture starts directly from its source and owns no banner.
            let r=actual_world_drag_press_at_size(&mut app,&mut tree,size,name,*id);
            assert!(app.board_world_drop_notice().is_none());
            render_at_size(&app,&mut tree,size,Some("world-drop-lifecycle-retry-active"));
            assert_eq!(app.board_viewport.get(),Some(baseline_view));
            let (x,y)=actual_world_drag_release_at_size(&mut app,&mut tree,size,clear,r);
            assert!((x-500.).abs()<0.01&&(y-80.).abs()<0.01,"banner changed actual native drop point");
            let rows=db.list_board_cards(scope.board).unwrap();assert_eq!(rows.len(),2);assert_eq!(rows[0],before[0]);
            let fresh=&rows[1];assert_eq!((fresh.x,fresh.y),(x,y));assert_eq!(fresh.linked_object_id,Some(*id));
            assert_eq!(app.selected,Some(fresh.id));assert!(app.board_world_drop_notice().is_none());
            let success=app.status.clone();send(&mut app,old.clone());assert_eq!(app.status,success);
            render_at_size(&app,&mut tree,size,Some("world-drop-lifecycle-retry-committed"));
            assert!(app.board_card_fully_visible(fresh.id));
            // Actual repeat, then real captured dismissal event withheld
            // while user switches board. Old action cannot clear a new
            // document notice on a different board or revive old ownership.
            bad(&mut app,&mut tree);
            let labels=render_at_size(&app,&mut tree,size,None);
            let pt=labels.iter().find(|(s,b)|s=="Закрыть"&&b.y>size.height-160.).unwrap().1.center();
            let _=dispatch_event_at_size(&mut app,&mut tree,size,pt,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
            let msgs=dispatch_event_at_size(&mut app,&mut tree,size,pt,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
            let delayed=msgs.into_iter().find(|m|matches!(m,Message::DismissWorldDropNotice{..})).expect("queued real close");
            send(&mut app,Message::TreeSelect(other_space));
            let other_scope=app.board_file_drop_scope().unwrap();assert_eq!(other_scope.board,other_board);assert_ne!(other_scope,scope);
            assert!(app.board_ux.world_drop_error.is_none());assert!(app.board_world_drop_notice().is_none());
            let invalid=dir.path().join("unsupported.exe");std::fs::write(&invalid,b"not document").unwrap();
            let m=file_event(&mut app,&mut tree,probe,&invalid);send(&mut app,m);
            let doc=app.status.clone();assert!(app.board_document_drop_notice().is_some());
            send(&mut app,delayed);assert_eq!(app.status,doc);assert!(app.board_document_drop_notice().is_some());
            let dismiss_document=click_dismiss(&mut app,&mut tree);assert!(matches!(dismiss_document,Message::DismissDocumentDropNotice{scope:s,..}if s==other_scope));
            assert!(app.board_document_drop_notice().is_none());assert!(app.status.is_empty());
            send(&mut app,Message::TreeSelect(space));
            assert_eq!(app.board_file_drop_scope(),Some(scope));assert!(app.board_world_drop_notice().is_none());
            assert_eq!(db.list_board_cards(scope.board).unwrap(),rows);assert!(db.list_board_cards(other_board).unwrap().is_empty());
            assert_eq!(db.get_world_object(*id).unwrap().unwrap(),source);assert_eq!(db.get_page(page).unwrap().unwrap(),chapter);
            assert_eq!(db.list_board_cards(scope.board).unwrap()[0].id,character);
            eprintln!("World notice lifecycle: exact retry ({x},{y}), old dismiss rejected for new attempt/success/other board document; no stale ownership; original rows preserved");
        });
    }

    #[test]
    fn actual_blank_drop_full_view_reports_and_retry_keeps_exact_coordinates(){
        let(dir,path,page,space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("drop-full-view-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();let mut app=open(&path);
            send(&mut app,Message::TreeSelect(space));send(&mut app,Message::Tool(Tool::SetDark));
            app.board_zoom=1.;app.graph_offset=(0.,0.);
            let scope=app.board_file_drop_scope().unwrap();
            // The empty board is a guide rather than GraphCanvas, so seed
            // the actual card before measuring the rendered viewport.
            let big=db.create_board_card(scope.board,"Большая карта","location",20.,20.).unwrap();
            app.load_graph();
            let mut tree=Tree::empty();render(&app,&mut tree,None);
            let view=app.board_viewport.get().unwrap();assert!(view.width>800.&&view.height>600.);
            db.update_board_card(big,&BoardCardPatch{width:Some((view.width-40.) as f64),height:Some((view.height-40.) as f64),..Default::default()}).unwrap();
            app.load_graph();
            let before=db.list_board_cards(scope.board).unwrap();
            let (cat,id,name,_)=&objects[0];select(&mut app,*cat,false);
            let source=db.get_world_object(*id).unwrap().unwrap();let chapter=db.get_page(page).unwrap().unwrap();
            let file=dir.path().join("Записка.md");std::fs::write(&file,b"# exact\n").unwrap();
            let drop_file=|a:&mut App,t:&mut Tree,point:Point|{
                dispatch_event(a,t,point,Event::Window(iced::window::Event::FileDropped(file.clone())))
                    .into_iter().find(|m|matches!(m,Message::BoardTextFileDropped{scope:s,..}if *s==scope)).expect("native file event")
            };
            // Recover canvas origin from the actual event without constants.
            let probe=Point::new(700.,425.);
            let (x,y)=match drop_file(&mut app,&mut tree,probe){Message::BoardTextFileDropped{x,y,..}=>(x,y),_=>unreachable!()};
            let origin=Point::new(probe.x-x as f32,probe.y-y as f32);
            let target=Point::new(origin.x+10.,origin.y+60.);
            let camera=(app.board_zoom,app.graph_offset);
            let count=app.project.as_ref().unwrap().db.connection().total_changes();
            render(&app,&mut tree,Some("near-drop-full-view-before"));
            let m=drop_file(&mut app,&mut tree,target);send(&mut app,m);
            assert!(app.board_document_drop_notice().is_some_and(|(_,text)|text.contains("Уменьшите масштаб")));
            assert_eq!(db.list_board_cards(scope.board).unwrap(),before);
            render(&app,&mut tree,Some("near-drop-full-view-text-refused"));
            assert!(matches!(drag(&mut app,&mut tree,name,*id,target),Some(DropPoint::Board{..})));
            assert!(app.status.contains("Уменьшите масштаб"));
            assert_eq!(db.list_board_cards(scope.board).unwrap(),before);
            assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
            assert_eq!((app.board_zoom,app.graph_offset),camera);
            render(&app,&mut tree,Some("near-drop-full-view-world-refused"));
            // User zooms out, opening a genuinely clear visible slot. No
            // automatic camera movement, and no snap when desired is free.
            app.board_zoom=0.65;app.graph_offset=(10.,-5.);
            let camera=(app.board_zoom,app.graph_offset);
            render(&app,&mut tree,None);
            let target=Point::new(origin.x+view.width-250.,origin.y+60.);
            let m=drop_file(&mut app,&mut tree,target);
            let wanted=match &m{Message::BoardTextFileDropped{x,y,..}=>(*x,*y),_=>unreachable!()};
            send(&mut app,m);
            let rows=db.list_board_cards(scope.board).unwrap();
            assert_eq!(rows.len(),2);assert_eq!(rows[0],before[0]);
            let fresh=&rows[1];assert_eq!((fresh.x,fresh.y),wanted);assert_eq!(fresh.content,"# exact\n");
            assert_eq!(app.selected,Some(fresh.id));assert_eq!((app.board_zoom,app.graph_offset),camera);
            assert_eq!(db.get_world_object(*id).unwrap().unwrap(),source);assert_eq!(db.get_page(page).unwrap().unwrap(),chapter);
            render(&app,&mut tree,Some("near-drop-full-view-retry"));
            assert!(app.board_card_fully_visible(fresh.id));
            eprintln!("full view blocked both actual drop entry points with zero writes; manual zoomed clear retry exact {wanted:?}");
        });
    }

    #[test]
    fn actual_world_drop_rejects_unseen_occupied_target_and_can_retry() {
        let(dir,path,page,space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("world-drop-unseen-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();let mut app=open(&path);
            send(&mut app,Message::TreeSelect(space));app.board_zoom=1.;app.graph_offset=(0.,0.);
            let scope=app.board_file_drop_scope().unwrap();let(cat,id,name,_)=&objects[0];select(&mut app,*cat,false);
            let mut tree=Tree::empty();let target=Point::new(970.,530.);
            let probe=dispatch_event(&mut app,&mut tree,target,Event::Window(iced::window::Event::FileDropped(dir.path().join("unused.txt"))));
            let(x,y)=probe.iter().find_map(|m|match m{Message::BoardTextFileDropped{x,y,..}=>Some((*x,*y)),_=>None}).unwrap();
            let unseen=db.create_board_card(scope.board,"Внешняя карточка","note",x-10.,y-10.).unwrap();
            let before=db.list_board_cards(scope.board).unwrap();let source=db.get_world_object(*id).unwrap().unwrap();
            let manuscript=db.page_kind_snapshot(page).unwrap().unwrap();
            assert!(app.graph_cards.is_empty());
            let empty=render(&app,&mut tree,None);assert!(empty.iter().any(|(s,b)|s.contains("Перетащите файл .txt или .md")&&b.x>=0.&&b.y>=0.&&b.x+b.width<=SIZE.width&&b.y+b.height<=SIZE.height));
            if let Some(dir)=std::env::var_os("WW_DND_FRAME_DIR"){
                let pix=toolbar_dropdown::tests::raster(&app,&mut tree,SIZE,1.);
                toolbar_dropdown::tests::save_software_evidence(&pix,&PathBuf::from(dir).join("document-drop-empty-hint.png"));
            }
            assert!(drag(&mut app,&mut tree,name,*id,target).is_some());
            let rows=db.list_board_cards(scope.board).unwrap();
            eprintln!("World unseen occupied drop wrote={}, status={}",rows!=before,app.status);
            if let Some(dir)=std::env::var_os("WW_DND_FRAME_DIR"){
                let pix=toolbar_dropdown::tests::raster(&app,&mut tree,SIZE,1.);
                toolbar_dropdown::tests::save_software_evidence(&pix,&PathBuf::from(dir).join("world-drop-unseen-occupied.png"));
            }
            assert_eq!(rows,before,"actual World drop inserted over card that appeared externally");
            assert!(app.graph_cards.iter().any(|c|c.id==unseen));
            // An ordinary new drag to a genuinely empty visible point succeeds.
            let free=Point::new(550.,230.);
            let Some(DropPoint::Board{x,y})=drag(&mut app,&mut tree,name,*id,free) else{panic!("native fresh World drop missing")};
            let after=db.list_board_cards(scope.board).unwrap();assert_eq!(after.len(),2);assert_eq!(after[0],before[0]);
            assert_eq!(after[1].linked_object_id,Some(*id));assert_eq!((after[1].x,after[1].y),(x,y));
            assert_eq!(db.get_world_object(*id).unwrap().unwrap(),source);assert_eq!(db.page_kind_snapshot(page).unwrap().unwrap(),manuscript);
        });
    }

    #[test]
    fn actual_document_and_world_drop_reject_rebound_visible_board_and_unseen_occupied_target() {
        let(dir,path,page,space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("drop-rebound-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();
            let board_a=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse::<i64>().unwrap();
            let board_b=db.create_board("Невидимая доска Б").unwrap();
            let card_a=db.create_board_card(board_a,"Видимая сцена А","scene",20.,20.).unwrap();
            db.create_board_card(board_b,"Сцена на невидимой доске Б","scene",50.,50.).unwrap();
            let original_a=db.list_board_cards(board_a).unwrap();let original_b=db.list_board_cards(board_b).unwrap();
            let saved_page=db.page_kind_snapshot(page).unwrap().unwrap();
            let valid=dir.path().join("Письмо героя.txt");let text="Первая строка

Точный текст.  
";std::fs::write(&valid,text).unwrap();
            let bytes=std::fs::read(&valid).unwrap();
            let mut app=open(&path);send(&mut app,Message::TreeSelect(space));app.board_zoom=1.;app.graph_offset=(0.,0.);
            let mut tree=Tree::empty();let point=Point::new(970.,530.);
            let file_drop=|app:&mut App,tree:&mut Tree|{
                let messages=dispatch_event(app,tree,point,Event::Window(iced::window::Event::FileDropped(valid.clone())));
                let m=messages.into_iter().find(|m|matches!(m,Message::BoardTextFileDropped{..})).expect("native FileDropped event on actual board");
                eprintln!("painted drop: {m:?}");m
            };
            let capture=|app:&App,tree:&mut Tree,name:&str|{
                if let Some(dir)=std::env::var_os("WW_DND_FRAME_DIR"){
                    let pix=toolbar_dropdown::tests::raster(app,tree,SIZE,1.);
                    toolbar_dropdown::tests::save_software_evidence(&pix,&PathBuf::from(dir).join(format!("{name}.png")));
                }
            };
            let probe=file_drop(&mut app,&mut tree);
            let(x,y)=match probe{Message::BoardTextFileDropped{x,y,..}=>(x,y),_=>unreachable!()};
            assert!(!node_contains(&original_a[0],Point::new(x as f32,y as f32)));
            // A committed external row now occupies a point still painted as empty.
            let unseen=db.create_board_card(board_a,"Внешняя карточка","note",x-10.,y-10.).unwrap();
            let after_external=db.list_board_cards(board_a).unwrap();
            assert!(app.graph_cards.iter().all(|c|c.id!=unseen));
            let m=file_drop(&mut app,&mut tree);send(&mut app,m);
            let unwanted_occupied=db.list_board_cards(board_a).unwrap()!=after_external;
            eprintln!("unseen occupied drop wrote={unwanted_occupied}, status={}",app.status);
            capture(&app,&mut tree,"document-drop-unseen-occupied");
            assert!(app.status.contains("Повторите перетаскивание"));assert_eq!(app.graph_cards,after_external);
            // Restore this synthetic fixture's target before independently
            // reproducing the current view's rebound file identity.
            if unwanted_occupied{
                let extra=db.list_board_cards(board_a).unwrap().into_iter().find(|c|c.card_type=="page").unwrap();
                db.delete_board_card(extra.id).unwrap();
            }
            db.delete_board_card(unseen).unwrap();
            app.load_graph();assert_eq!(app.graph_cards,original_a);
            db.update_page(space,&PagePatch{content:Some(format!("{SPACE_MARK}{board_b}")),..Default::default()}).unwrap();
            assert_eq!(app.graph_cards,original_a,"old board is still the actual painted canvas");
            capture(&app,&mut tree,"document-drop-before-rebound");
            let m=file_drop(&mut app,&mut tree);send(&mut app,m);
            let wrong_file=db.list_board_cards(board_b).unwrap()!=original_b;
            eprintln!("rebound text drop wrote hidden board={wrong_file}, status={}",app.status);
            capture(&app,&mut tree,"document-drop-rebound");
            assert!(app.status.contains("Откройте его заново"));assert_eq!(app.graph_cards,original_a);
            assert!(app.board_document_drop_notice().is_some());
            // Reset the synthetic binding and visible board before testing
            // the same problem from a real World source drag.
            if wrong_file{
                let extra=db.list_board_cards(board_b).unwrap().into_iter().find(|c|c.card_type=="page").unwrap();
                db.delete_board_card(extra.id).unwrap();
            }
            db.update_page(space,&PagePatch{content:Some(format!("{SPACE_MARK}{board_a}")),..Default::default()}).unwrap();
            app.load_graph();assert_eq!(app.graph_cards,original_a);
            let(cat,id,name,_)=&objects[0];select(&mut app,*cat,false);
            db.update_page(space,&PagePatch{content:Some(format!("{SPACE_MARK}{board_b}")),..Default::default()}).unwrap();
            let left=SIZE.width-app.pane_width(PaneKind::World).unwrap_or(480.);
            let from=render(&app,&mut tree,None).iter().find(|(t,b)|t==name&&b.x>=left&&b.x+b.width<=SIZE.width).unwrap().1.center();
            move_to(&mut app,&mut tree,from);
            let msgs=event(&mut app,&mut tree,from,mouse::Event::ButtonPressed(mouse::Button::Left));assert!(msgs.iter().any(|m|matches!(m,Message::WorldDragStart{object_id,..}if *object_id==*id)));for m in msgs{send(&mut app,m);}send(&mut app,Message::PointerDown);
            if let Some(request)=app.world_drag.as_ref().map(|g|g.request){
                move_to(&mut app,&mut tree,point);let _=release(&mut app,&mut tree,point,request);
            }
            let wrong_world=db.list_board_cards(board_b).unwrap()!=original_b;
            eprintln!("rebound World drop wrote hidden board={wrong_world}, status={}",app.status);
            capture(&app,&mut tree,"world-drop-rebound");
            assert_eq!(db.list_board_cards(board_a).unwrap().into_iter().find(|c|c.id==card_a).unwrap(),original_a[0]);
            assert_eq!(db.page_kind_snapshot(page).unwrap().unwrap(),saved_page);assert_eq!(std::fs::read(&valid).unwrap(),bytes);
            assert!(!unwanted_occupied&&!wrong_file&&!wrong_world,"native drop targets were stale: occupied={unwanted_occupied}, file={wrong_file}, world={wrong_world}");
            assert!(app.status.contains("Откройте её заново"));assert_eq!(app.graph_cards,original_a);
            assert_eq!(db.list_board_cards(board_b).unwrap(),original_b);
            // Deliberately reopen the actual rebound space, then a fresh
            // native file drop belongs to the now-visible board B.
            send(&mut app,Message::Tab(TabKind::Editor));send(&mut app,Message::TreeSelect(space));
            assert_eq!(app.graph_cards,original_b);
            let current_scope=app.board_file_drop_scope().unwrap();assert_eq!(current_scope.board,board_b);
            // Entry-fit now centers the reopened board. The former fixed
            // screen point may strike the centered scene, not blank canvas.
            // Probe the real painted board without sending any drop message,
            // then send exactly one drop to a visible, non-overlapping slot.
            // If fit zoom leaves no room, use the normal zoom-out action.
            let mut fresh=None;
            for _ in 0..12 {
                render(&app,&mut tree,None);
                let probe=file_drop(&mut app,&mut tree);
                let (x,y)=match probe{Message::BoardTextFileDropped{scope:s,x,y,..}=>{
                    assert_eq!(s,current_scope);(x,y)
                },_=>unreachable!()};
                let local=graph_model_to_screen(Point::new(x as f32,y as f32),app.board_zoom,app.graph_offset);
                let origin=Point::new(point.x-local.x,point.y-local.y);
                let view=app.board_viewport.get().expect("painted board viewport");
                'candidate: for y_fraction in [0.20_f32,0.40,0.60,0.80] {
                    for x_fraction in [0.16_f32,0.36,0.56,0.76] {
                        let at=Point::new(origin.x+view.width*x_fraction,origin.y+view.height*y_fraction);
                        let events=dispatch_event(&mut app,&mut tree,at,Event::Window(iced::window::Event::FileDropped(valid.clone())));
                        let Some(message)=events.into_iter().find(|m|matches!(m,Message::BoardTextFileDropped{scope:s,..}if *s==current_scope))else{continue;};
                        let (x,y)=match &message{Message::BoardTextFileDropped{x,y,..}=>(*x,*y),_=>unreachable!()};
                        if app.graph_cards.iter().any(|c|node_contains(c,Point::new(x as f32,y as f32))){continue;}
                        let Some(position)=blank_drop_position(&app.graph_cards,"page",(x,y),app.board_zoom,Some((view,app.graph_offset)))else{continue;};
                        let(width,height)=new_story_dimensions("page").unwrap();
                        let prototype=BoardCard{card_type:"page".into(),width,height,x:position.0,y:position.1,..Default::default()};
                        if !drop_card_parts(&prototype,app.board_zoom).into_iter().flatten().all(|r|{
                            let left=r.x+app.graph_offset.0;let top=r.y+app.graph_offset.1;
                            left>=0.&&top>=0.&&left+r.width<=view.width&&top+r.height<=view.height
                        }){continue;}
                        fresh=Some(message);break 'candidate;
                    }
                }
                if fresh.is_some(){break;}
                let zoom=app.board_zoom;send(&mut app,Message::Tool(Tool::BoardZoomOut));
                assert!(app.board_zoom<zoom,"reopened board has no visible blank import slot");
            }
            let fresh=fresh.expect("actual fresh file drop on visible blank board B");
            eprintln!("painted reopened blank drop: {fresh:?}");
            send(&mut app,fresh);
            assert_eq!(app.status,"Текст импортирован в карточку «Страница».");
            let final_b=db.list_board_cards(board_b).unwrap();assert_eq!(final_b.len(),2);assert_eq!(final_b[0],original_b[0]);
            assert_eq!(final_b[1].content,text);assert_eq!(writer_world_core::board_fields::BoardFields::read(&final_b[1].extra_json).unwrap().page_text.as_deref(),Some(text));
            assert_eq!(db.list_board_cards(board_a).unwrap(),original_a);
            assert_eq!(db.page_kind_snapshot(page).unwrap().unwrap(),saved_page);
            assert_eq!(std::fs::read(&valid).unwrap(),bytes);
            assert!(app.board_card_fully_visible(final_b[1].id));
            capture(&app,&mut tree,"document-drop-reopened-current");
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
            // Topmost non-specialized card receives a visible adaptive field;
            // the hidden condition and original World object remain unchanged.
            assert_eq!(writer_world_core::board_adaptive::AdaptiveFields::read(&after[1].extra_json).unwrap().world_references().collect::<Vec<_>>(),vec![(1,other.1)]);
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
            assert_eq!(app.graph_cards,externally_changed,"close-only stale World copy also refreshes the same saved graph");
        });
    }



    // Capture the real app's rendered geometry and physical raster from the
    // same renderer instance. Rasters are pre-transformed into window
    // logical coordinates; a bad pixel origin is not a card-layout guess.
    fn atlas_raster_probe(app:&App,tree:&mut Tree,size:Size,dpi:f32,stage:Option<&str>)
        ->(tiny_skia::Pixmap,Vec<(Rectangle,(u32,u32))>){
        let el=app.main_view();tree.diff(el.as_widget());let mut r=software();
        let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let viewport=Rectangle::with_size(size);let theme=app.theme();let palette=theme.extended_palette();
        el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
        let Renderer::Secondary(mut skia)=r else{panic!()};
        let handles=skia.layers().iter().flat_map(|l|l.images.iter()).filter_map(|image|
            match image{iced_tiny_skia::graphics::Image::Raster(raster,bounds)=>Some((*bounds,raster.handle.clone())),_=>None}
        ).collect::<Vec<_>>();
        let submitted=handles.iter().map(|(bounds,handle)|{
            let dims=iced_tiny_skia::core::image::Renderer::measure_image(&skia,handle);
            (*bounds,(dims.width,dims.height))
        }).collect();
        let (w,h)=((size.width*dpi).round() as u32,(size.height*dpi).round() as u32);
        let mut pix=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
        let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),dpi as f64);
        skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
        if let (Some(stage),Some(dir))=(stage,std::env::var_os("WW_DND_FRAME_DIR")){
            pix.save_png(PathBuf::from(dir).join(format!("{stage}.png"))).unwrap();
        }
        (pix,submitted)
    }
    fn magenta_bbox(pix:&tiny_skia::Pixmap,area:Rectangle)->Option<(u32,u32,u32,u32)>{
        // Magenta is invariant to the software capture's inherited BGR order.
        // Tight threshold excludes the grayscale card and antialiased fringe.
        let (mut x0,mut y0,mut x1,mut y1)=(pix.width(),pix.height(),0,0);
        let minx=area.x.floor().max(0.) as u32;let miny=area.y.floor().max(0.) as u32;
        let maxx=(area.x+area.width).ceil().max(0.).min(pix.width() as f32) as u32;
        let maxy=(area.y+area.height).ceil().max(0.).min(pix.height() as f32) as u32;
        for y in miny..maxy{for x in minx..maxx{
            let i=((y*pix.width()+x)*4) as usize;
            let p=&pix.data()[i..i+4];
            if p[0]>=222&&p[1]<=30&&p[2]>=222 {
                x0=x0.min(x);y0=y0.min(y);x1=x1.max(x+1);y1=y1.max(y+1);
            }
        }}
        (x1>x0&&y1>y0).then_some((x0,y0,x1,y1))
    }
    fn bbox_matches_raster(b:(u32,u32,u32,u32),r:Rectangle,dpi:f32)->bool{
        let expected=[r.x*dpi,r.y*dpi,(r.x+r.width)*dpi,(r.y+r.height)*dpi];
        [b.0,b.1,b.2,b.3].into_iter().zip(expected).all(|(v,t)|(v as f32-t).abs()<=1.5)
    }
    fn raster_area_pixel_diff(a:&tiny_skia::Pixmap,b:&tiny_skia::Pixmap,rect:Rectangle)->usize{
        assert_eq!((a.width(),a.height()),(b.width(),b.height()));
        let mut changes=0;
        for y in rect.y.floor().max(0.) as u32..(rect.y+rect.height).ceil().min(a.height() as f32) as u32{
            for x in rect.x.floor().max(0.) as u32..(rect.x+rect.width).ceil().min(a.width() as f32) as u32{
                let i=((y*a.width()+x)*4) as usize;
                if a.data()[i..i+4]!=b.data()[i..i+4]{changes+=1;}
            }
        }
        changes
    }

    #[test]
    fn actual_atlas_assigned_caption_once_without_picture_and_live_mirror_remains_distinct(){
        use crate::board_field_ui::Action;
        use writer_world_core::board_fields::{BoardFields,BoardFieldTarget,WorldSnapshot};
        let mut duplicates=Vec::new();
        for (index,target,tag,kind,category,authored,new_name,type_name,placeholder) in [
            (0,BoardFieldTarget::Portrait,"character","character","Персонажи","Герой карточки","Ада B","Персонаж","Портрет"),
            (1,BoardFieldTarget::LocationImage,"location","location","Локации","Склад автора","Порт B","Локация","Изображение"),
        ]{
            let(dir,path,page,space,_map,objects)=fixture();
            crate::settings::with_test_file(dir.path().join("atlas-caption-settings.json"),||{
                let db=ProjectDatabase::open(&path).unwrap();
                let (cat,source_id,source_name,_)=&objects[index];
                let original=db.get_world_object(*source_id).unwrap().unwrap();
                assert!(original.image_path.is_empty());
                let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
                let local_id=db.create_board_card(board,authored,kind,80.,120.).unwrap();
                db.update_board_card(local_id,&BoardCardPatch{extra_json:Some(r#"{"opaque":{"keep":[1,false]}}"#.into()),content:Some("Текст автора".into()),..Default::default()}).unwrap();
                let local_base=db.list_board_cards(board).unwrap()[0].clone();
                let manuscript=db.get_page(page).unwrap().unwrap();let space_row=db.get_page(space).unwrap().unwrap();
                let mut app=open(&path);send(&mut app,Message::TreeSelect(space));select(&mut app,*cat,false);
                send(&mut app,Message::Tool(Tool::SetDark));
                app.board_zoom=1.;app.graph_offset=(0.,0.);
                let mut tree=Tree::empty();
                let origin=|app:&mut App,tree:&mut Tree|{
                    let probe=Point::new(900.,420.);
                    let msgs=dispatch_event(app,tree,probe,Event::Window(iced::window::Event::FileDropped(dir.path().join("unused.txt"))));
                    let(x,y)=msgs.iter().find_map(|m|match m{Message::BoardTextFileDropped{x,y,..}=>Some((*x,*y)),_=>None}).unwrap();
                    Point::new(probe.x-x as f32*app.board_zoom,probe.y-y as f32*app.board_zoom)
                };
                let body_slot=|card:&BoardCard,z:f32,origin:Point|{
                    let size=card_size(card);let body=Rectangle::new(Point::new(origin.x+card.x as f32*z,origin.y+card.y as f32*z),Size::new(size.width*z,size.height*z));
                    let(x,y,w,h)=if target==BoardFieldTarget::Portrait{(8.,8.,(size.width*0.34).min(120.),size.height-16.)}else{(1.,1.,size.width-2.,(size.height*0.43).clamp(38.,114.))};
                    (body,Rectangle::new(Point::new(body.x+x*z,body.y+y*z),Size::new(w*z,h*z)))
                };
                let inside=|r:Rectangle,area:Rectangle|r.x>=area.x-1.&&r.y>=area.y-1.&&r.x+r.width<=area.x+area.width+1.&&r.y+r.height<=area.y+area.height+1.;
                let active_origin=origin(&mut app,&mut tree);
                let (_,slot)=body_slot(&local_base,1.,active_origin);
                let dest=slot.center();
                let model=Point::new(dest.x-active_origin.x,dest.y-active_origin.y);
                assert_eq!(board_cards::hit_world_field(&local_base,model),Some(target));
                let (_,blank_images)=atlas_raster_probe(&app,&mut tree,SIZE,1.,Some(&format!("atlas-caption-{tag}-blank")));
                assert!(!blank_images.iter().any(|(r,_)|slot.contains(r.center())));
                let labels=board_caption_bounds(&app,&mut tree,placeholder,"+ Изображение");
                assert_eq!(labels.iter().filter(|(s,r)|s==placeholder&&inside(*r,slot)).count(),1);
                if target==BoardFieldTarget::Portrait{assert_eq!(labels.iter().filter(|(s,r)|s=="+ Изображение"&&inside(*r,slot)).count(),1);}

                // Native source press/move/release into actual visible
                // blank field, not a synthetic storage-only assignment.
                assert!(matches!(drag(&mut app,&mut tree,source_name,*source_id,dest),Some(DropPoint::Board{..})));
                let assigned=db.list_board_cards(board).unwrap()[0].clone();
                let mut expected=local_base.clone();let mut fields=BoardFields::read(&expected.extra_json).unwrap();
                fields.apply_snapshot(kind,target,WorldSnapshot::from_world(kind,&original).unwrap(),false).unwrap();
                expected.extra_json=fields.write(&expected.extra_json).unwrap();assert_eq!(assigned,expected);
                assert!(db.get_world_object(*source_id).unwrap().unwrap().image_path.is_empty());
                // Native blank-space drag creates the separate canonical
                // linked card. It shows the live object's name as heading,
                // never an extra copy inside the field.
                let blank=Point::new(active_origin.x+600.,active_origin.y+120.);
                let Some(DropPoint::Board{x,y})=drag(&mut app,&mut tree,source_name,*source_id,blank)else{panic!("actual linked World drop")};
                let saved=db.list_board_cards(board).unwrap();
                assert_eq!(saved.len(),2);assert_eq!(saved[0],assigned);
                let linked_id=saved[1].id;assert_eq!(saved[1].linked_object_id,Some(*source_id));assert_eq!((saved[1].x,saved[1].y),(x,y));
                let inspect=|app:&mut App,tree:&mut Tree,stage:&str,reference:&str,canonical:&str,local_image:bool,linked_image:bool,duplicates:&mut Vec<String>|{
                    let z=app.board_zoom;let origin=origin(app,tree);
                    let local=app.graph_cards.iter().find(|c|c.id==local_id).unwrap().clone();
                    let linked=app.graph_cards.iter().find(|c|c.id==linked_id).unwrap().clone();
                    let(local_body,local_slot)=body_slot(&local,z,origin);
                    let(linked_body,linked_slot)=body_slot(&linked,z,origin);
                    let (_pix,rasters)=atlas_raster_probe(app,tree,SIZE,1.,Some(stage));
                    for (slot,has_image) in [(local_slot,local_image),(linked_slot,linked_image)]{
                        assert_eq!(rasters.iter().filter(|(r,_)|slot.contains(r.center())).count(),usize::from(has_image),"{stage}: actual raster presence");
                    }
                    let local_labels=board_caption_bounds(app,tree,authored,reference);
                    let slot_names=local_labels.iter().filter(|(s,r)|s==reference&&inside(*r,local_slot)).collect::<Vec<_>>();
                    let author_names=local_labels.iter().filter(|(s,r)|s==authored&&inside(*r,local_body)).collect::<Vec<_>>();
                    assert_eq!(author_names.len(),usize::from(z>=0.58),"{stage}: authored heading must remain distinguishable");
                    let canonical_labels=board_caption_bounds(app,tree,canonical,type_name);
                    let live_names=canonical_labels.iter().filter(|(s,r)|s==canonical&&inside(*r,linked_body)).count();
                    assert_eq!(live_names,usize::from(z>=0.58),"{stage}: canonical heading exactly once, no slot repeat");
                    assert!(!canonical_labels.iter().any(|(s,r)|s==canonical&&inside(*r,linked_slot)),"{stage} canonical title repeated within linked field");
                    for body in [local_body,linked_body]{
                        let band=Rectangle::new(Point::new(body.x,body.y-board_cards::title_padding(z)),Size::new(body.width,board_cards::title_padding(z)));
                        assert_eq!(canonical_labels.iter().filter(|(s,r)|s==type_name&&inside(*r,band)&&r.y+r.height<=body.y+1.).count(),1);
                        assert_eq!(canonical_labels.iter().filter(|(s,r)|s==type_name&&inside(*r,body)).count(),0);
                    }
                    let add=board_caption_bounds(app,tree,placeholder,"+ Изображение");
                    if target==BoardFieldTarget::Portrait&&z>=0.58{
                        assert_eq!(add.iter().filter(|(s,r)|s=="+ Изображение"&&inside(*r,local_slot)).count(),usize::from(!local_image));
                        assert_eq!(add.iter().filter(|(s,r)|s=="+ Изображение"&&inside(*r,linked_slot)).count(),usize::from(!linked_image));
                    }
                    if z>=0.58&&!linked_image {
                        assert_eq!(add.iter().filter(|(s,r)|s==placeholder&&inside(*r,linked_slot)).count(),1,"{stage}: canonical missing image placeholder");
                    }
                    assert!(!add.iter().any(|(s,r)|s==placeholder&&inside(*r,local_slot)),"{stage} assigned snapshot remains occupied even without picture");
                    eprintln!("{stage}: assigned snapshot caption count={} rects={slot_names:?}, authored={}, canonical={live_names}, actual image local={local_image} linked={linked_image}",slot_names.len(),author_names.len());
                    let expected_count=usize::from(z>=0.58);
                    if slot_names.len()!=expected_count{
                        duplicates.push(format!("{stage}: {} instead of {expected_count}",slot_names.len()));
                    }else if expected_count==1&&!local_image{
                        // Preserve the actual wrapped top reference, not
                        // the shorter bottom caption that was duplicated.
                        let r=slot_names[0].1;
                        assert!((r.x-local_slot.x-5.*z).abs()<0.1&&(r.y-local_slot.y-5.*z).abs()<0.1,
                            "{stage}: sole text-only reference must stay at the original top position {r:?}");
                    }
                    assert_eq!(db.list_board_cards(board).unwrap(),app.graph_cards);
                };
                let matrix=|app:&mut App,tree:&mut Tree,phase:&str,reference:&str,canonical:&str,local_image:bool,linked_image:bool,duplicates:&mut Vec<String>|{
                    let rows=db.list_board_cards(board).unwrap();let writes=app.project.as_ref().unwrap().db.connection().total_changes();
                    for (z,dark) in [(1f32,true),(0.65,false),(0.40,true)]{
                        send(app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                        app.board_zoom=z;app.graph_offset=if z==1.{(0.,0.)}else{(15.25,18.75)};
                        inspect(app,tree,&format!("atlas-caption-{tag}-{phase}-{}-{}",(z*100.).round() as u32,if dark{"dark"}else{"light"}),reference,canonical,local_image,linked_image,duplicates);
                        assert_eq!(db.list_board_cards(board).unwrap(),rows);
                        assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),writes);
                    }
                    app.board_zoom=1.;app.graph_offset=(0.,0.);
                };
                matrix(&mut app,&mut tree,"assigned-no-picture",source_name,source_name,false,false,&mut duplicates);
                assert_eq!(db.get_world_object(*source_id).unwrap().unwrap(),original);

                // Edit the actual World form, save its new name, select a
                // synthetic image via the existing picker with a scoped
                // file callback. The linked heading updates; the local
                // copy is intentionally unchanged until explicit replace.
                let left=SIZE.width-app.pane_width(PaneKind::World).unwrap_or(480.);
                let from=render(&app,&mut tree,None).into_iter().find(|(t,b)|t==source_name&&b.x>=left&&b.x+b.width<=SIZE.width).expect("actual source, not a copied field caption").1.center();
                move_to(&mut app,&mut tree,from);let request=press(&mut app,&mut tree,from,*source_id);
                assert!(release(&mut app,&mut tree,from,request).is_none());
                assert!(app.object_window&&app.selected_object==Some(*source_id));
                let click=|app:&mut App,tree:&mut Tree,point:Point|{
                    let mut out=Vec::new();
                    for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                        for m in event(app,tree,point,e){out.push(m.clone());send(app,m);}
                    }
                    send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                    out
                };
                send(&mut app,Message::ObjectNameInput(new_name.into()));
                let save=label(&app,&mut tree,"Сохранить объект").center();
                assert!(click(&mut app,&mut tree,save).iter().any(|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::WorldAction(WorldAction::SaveObject)))));
                let art=dir.path().join(format!("{tag}.png"));
                let (iw,ih)=if target==BoardFieldTarget::Portrait{(48,80)}else{(96,24)};
                image::RgbaImage::from_pixel(iw,ih,image::Rgba([232,16,232,255])).save(&art).unwrap();
                let photo=label(&app,&mut tree,"Изменить фото").center();
                assert!(click(&mut app,&mut tree,photo).iter().any(|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::WorldAction(WorldAction::PickImage)))));
                let pending=app.pending_image_pick.as_ref().expect("scoped native image picker request").0;
                send(&mut app,Message::ImagePicked(pending,Box::new(Message::WorldAction(WorldAction::PickImage)),Some(art.clone())));
                let current=db.get_world_object(*source_id).unwrap().unwrap();
                assert_eq!(current.name,new_name);assert!(!current.image_path.is_empty());
                let after_source=db.list_board_cards(board).unwrap();
                assert_eq!(after_source[0],assigned);assert_eq!(after_source[1].id,linked_id);assert_eq!(after_source[1].title,new_name);
                send(&mut app,Message::ObjectWindowClose);send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                assert!(!app.object_window);select(&mut app,*cat,false);
                inspect(&mut app,&mut tree,&format!("atlas-caption-{tag}-live-image-snapshot-still-text"),source_name,new_name,false,true,&mut duplicates);
                // Old independent snapshot remains old; actual occupied
                // drop opens confirmation, no write before explicit mouse.
                let (_,slot)=body_slot(&assigned,1.,origin(&mut app,&mut tree));let dest=slot.center();
                assert!(matches!(drag(&mut app,&mut tree,new_name,*source_id,dest),Some(DropPoint::Board{..})));
                let request=app.board_ux.field_picker.as_ref().expect("actual filled-slot replacement picker").request;
                assert_eq!(db.list_board_cards(board).unwrap(),after_source);
                send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let replace=label(&app,&mut tree,"Заменить").center();
                assert!(click(&mut app,&mut tree,replace).iter().any(|m|matches!(m,Message::BoardFieldPicker{request:r,action:Action::Confirm}if *r==request)));
                let after=db.list_board_cards(board).unwrap();
                let mut expected=assigned.clone();let mut fields=BoardFields::read(&assigned.extra_json).unwrap();
                fields.apply_snapshot(kind,target,WorldSnapshot::from_world(kind,&current).unwrap(),true).unwrap();
                expected.extra_json=fields.write(&assigned.extra_json).unwrap();assert_eq!(after[0],expected);
                assert_eq!(after[1],after_source[1]);
                assert_eq!(std::fs::read(db.resolve_asset_path(&current.image_path)).unwrap(),std::fs::read(&art).unwrap());
                matrix(&mut app,&mut tree,"assigned-with-picture",new_name,new_name,true,true,&mut duplicates);
                // The populated slot still has the same actual picker click.
                let (_,slot)=body_slot(&after[0],1.,origin(&mut app,&mut tree));let dest=slot.center();
                assert!(click(&mut app,&mut tree,dest).iter().any(|m|matches!(m,Message::BoardOpenFieldPicker(id,t)if *id==local_id&&*t==target)));
                let cancel=label(&app,&mut tree,"Отмена").center();click(&mut app,&mut tree,cancel);
                assert_eq!(db.list_board_cards(board).unwrap(),after);
                assert_eq!(db.get_world_object(*source_id).unwrap().unwrap(),current);
                assert_eq!(db.get_page(page).unwrap().unwrap(),manuscript);assert_eq!(db.get_page(space).unwrap().unwrap(),space_row);
                assert_eq!(ProjectDatabase::open(&path).unwrap().list_board_cards(board).unwrap(),after);
            });
        }
        assert!(duplicates.is_empty(),"actual atlas snapshot reference must appear exactly once at detailed zoom: {duplicates:?}");
    }

    #[test]
    fn actual_compact_atlas_long_reference_wraps_once_and_preserves_full_saved_name(){
        use iced::advanced::graphics::text::Paragraph;
        use iced::advanced::text::{LineHeight,Paragraph as _,Text,Wrapping};
        use writer_world_core::board_fields::{BoardFields,BoardFieldTarget,WorldSnapshot};
        // Actual shaped canvas labels, not strings from a data model or
        // lower caption guessed from the card type. Include font weight
        // and bounds so a multiline reference is one coherent passage.
        fn painted_labels(app:&App,tree:&mut Tree)->Vec<(String,Rectangle,bool)>{
            let el=app.main_view();tree.diff(el.as_widget());let mut r=software();
            let node=el.as_widget().layout(tree,&r,&layout::Limits::new(SIZE,SIZE));let theme=app.theme();let palette=theme.extended_palette();
            el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&Rectangle::with_size(SIZE));
            let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
            for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                let RenderedText::Cached{content,bounds,size,line_height,font,horizontal_alignment,vertical_alignment,shaping,..}=t else{continue;};
                if t.visible_bounds().is_none(){continue;}
                let measured=Paragraph::with_text(Text{content,bounds:Size::INFINITY,size:*size,line_height:LineHeight::Absolute(*line_height),font:*font,
                    horizontal_alignment:*horizontal_alignment,vertical_alignment:*vertical_alignment,shaping:*shaping,wrapping:Wrapping::None}).min_bounds();
                let x=bounds.x-match horizontal_alignment{iced::alignment::Horizontal::Left=>0.,iced::alignment::Horizontal::Center=>measured.width/2.,iced::alignment::Horizontal::Right=>measured.width};
                let y=bounds.y-match vertical_alignment{iced::alignment::Vertical::Top=>0.,iced::alignment::Vertical::Center=>measured.height/2.,iced::alignment::Vertical::Bottom=>measured.height};
                let rect=Rectangle::new(Point::new(x,y),measured)*item.transformation();
                if rect.width>0.&&rect.height>0.&&rect.x.is_finite()&&rect.y.is_finite()&&rect.intersects(&layer.bounds){
                    labels.push((content.clone(),rect,font.weight==iced::font::Weight::Bold));
                }
            }}}
            labels
        }
        let long_name="Северный архивариус дальних земель хранитель звёздных карт и старинных путеводных журналов путешественников из города Серебряного рассвета";
        for (index,target,kind,category) in [(0,BoardFieldTarget::Portrait,"character","Персонажи"),(1,BoardFieldTarget::LocationImage,"location","Локации")]{
            let(dir,path,page,space,_map,objects)=fixture();
            crate::settings::with_test_file(dir.path().join("compact-atlas-long-settings.json"),||{
                let db=ProjectDatabase::open(&path).unwrap();
                let (cat,id,_,_)=&objects[index];
                db.update_world_object(*id,&WorldObjectPatch{name:Some(long_name.into()),..Default::default()}).unwrap();
                let source=db.get_world_object(*id).unwrap().unwrap();
                let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
                let local_id=db.create_board_card(board,"Карточка автора",kind,80.,120.).unwrap();
                db.update_board_card(local_id,&BoardCardPatch{width:Some(220.),height:Some(140.),extra_json:Some(r#"{"opaque":{"keep":true}}"#.into()),..Default::default()}).unwrap();
                let initial=db.list_board_cards(board).unwrap()[0].clone();
                let manuscript=db.get_page(page).unwrap().unwrap();let space_row=db.get_page(space).unwrap().unwrap();
                let mut app=open(&path);send(&mut app,Message::TreeSelect(space));select(&mut app,*cat,false);
                app.board_zoom=1.;app.graph_offset=(0.,0.);let mut tree=Tree::empty();
                let origin=|app:&mut App,tree:&mut Tree|{
                    let probe=Point::new(900.,420.);
                    let msgs=dispatch_event(app,tree,probe,Event::Window(iced::window::Event::FileDropped(dir.path().join("unused.txt"))));
                    let(x,y)=msgs.iter().find_map(|m|match m{Message::BoardTextFileDropped{x,y,..}=>Some((*x,*y)),_=>None}).unwrap();
                    Point::new(probe.x-x as f32*app.board_zoom,probe.y-y as f32*app.board_zoom)
                };
                let body_slot=|card:&BoardCard,z:f32,origin:Point|{
                    let size=card_size(card);let body=Rectangle::new(Point::new(origin.x+card.x as f32*z,origin.y+card.y as f32*z),Size::new(size.width*z,size.height*z));
                    let(x,y,w,h)=if target==BoardFieldTarget::Portrait{(8.,8.,(size.width*0.34).min(120.),size.height-16.)}else{(1.,1.,size.width-2.,(size.height*0.43).clamp(38.,114.))};
                    (body,Rectangle::new(Point::new(body.x+x*z,body.y+y*z),Size::new(w*z,h*z)))
                };
                let inside=|r:Rectangle,area:Rectangle|r.x>=area.x-1.&&r.y>=area.y-1.&&r.x+r.width<=area.x+area.width+1.&&r.y+r.height<=area.y+area.height+1.;
                let start=origin(&mut app,&mut tree);
                let (_,slot)=body_slot(&initial,1.,start);
                let left=SIZE.width-app.pane_width(PaneKind::World).unwrap_or(480.);
                // The long actual source tile name is itself ellipsized;
                // use its unique visible caption while verifying its ID.
                let visible=render(&app,&mut tree,None).into_iter().find(|(t,b)|t.starts_with("Север")&&b.x>=left&&b.x+b.width<=SIZE.width).expect("actual long World source").0;
                assert_ne!(visible,long_name);
                assert!(matches!(drag(&mut app,&mut tree,&visible,*id,slot.center()),Some(DropPoint::Board{..})));
                let assigned=db.list_board_cards(board).unwrap()[0].clone();
                let mut expected=initial.clone();let mut fields=BoardFields::read(&initial.extra_json).unwrap();
                fields.apply_snapshot(kind,target,WorldSnapshot::from_world(kind,&source).unwrap(),false).unwrap();
                expected.extra_json=fields.write(&initial.extra_json).unwrap();assert_eq!(assigned,expected);
                assert_eq!(source.name,long_name);
                assert!(matches!(drag(&mut app,&mut tree,&visible,*id,Point::new(start.x+510.,start.y+120.)),Some(DropPoint::Board{..})));
                let rows=db.list_board_cards(board).unwrap();assert_eq!(rows.len(),2);assert_eq!(rows[0],assigned);
                let linked=&rows[1];assert_eq!(linked.linked_object_id,Some(*id));assert_eq!(linked.title,long_name);
                let writes=app.project.as_ref().unwrap().db.connection().total_changes();
                for (z,dark) in [(1f32,true),(0.65,false),(0.40,true)]{
                    send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                    app.board_zoom=z;app.graph_offset=if z==1.{(0.,0.)}else{(21.25,17.75)};
                    let origin=origin(&mut app,&mut tree);
                    let (local_body,slot)=body_slot(&assigned,z,origin);
                    let (live_body,live_slot)=body_slot(linked,z,origin);
                    let captions=painted_labels(&app,&mut tree);
                    let mut reference=captions.iter().filter(|(s,r,_)|inside(*r,slot)&&!s.starts_with('+')).collect::<Vec<_>>();
                    reference.sort_by(|a,b|a.1.y.total_cmp(&b.1.y));
                    let live=captions.iter().filter(|(s,r,_)|s.starts_with("Север")&&inside(*r,live_body)).collect::<Vec<_>>();
                    let stage=format!("atlas-caption-compact-{kind}-{}-{}",(z*100.).round() as u32,if dark{"dark"}else{"light"});
                    eprintln!("{stage}: actual reference rows {reference:?}, canonical {live:?}");
                    if z>=0.58{
                        assert!(reference.len()>=2,"{stage} wrapped readable reference missing");
                        assert!(reference[0].0.starts_with("Север"),"{stage} first row lost identity");
                        assert!(reference.iter().any(|(s,_,_)|s.contains('…')),"{stage} long label should clip visibly with ellipsis");
                        // Text-only reference is a single left-aligned
                        // passage, not a second bold summary at the foot.
                        for(i,(_,r,bold))in reference.iter().enumerate(){
                            assert!(!bold,"{stage} duplicated bold bottom reference");
                            assert!((r.x-slot.x-5.*z).abs()<0.1&&(r.y-slot.y-(5.+17.*i as f32)*z).abs()<0.1,"{stage} extra or displaced reference row {r:?}");
                        }
                        assert_eq!(live.len(),1,"{stage} long canonical heading once");
                        assert!(live[0].0.ends_with('…')&&!inside(live[0].1,live_slot));
                        let authored=captions.iter().filter(|(s,r,bold)|s.starts_with("Карточ")&&*bold&&inside(*r,local_body)&&!inside(*r,slot)).collect::<Vec<_>>();
                        assert_eq!(authored.len(),1,"{stage} distinct authored heading, which may be clipped in a compact legacy card");
                        assert_eq!(assigned.title,"Карточка автора");
                    }else{
                        assert!(reference.is_empty()&&live.is_empty(),"{stage} practical overview should remain type-only");
                    }
                    let type_name=if kind=="character"{"Персонаж"}else{"Локация"};
                    for body in [local_body,live_body]{
                        let band=Rectangle::new(Point::new(body.x,body.y-board_cards::title_padding(z)),Size::new(body.width,board_cards::title_padding(z)));
                        assert_eq!(captions.iter().filter(|(s,r,_)|s==type_name&&inside(*r,band)&&r.y+r.height<=body.y+1.).count(),1);
                    }
                    let(_,rasters)=atlas_raster_probe(&app,&mut tree,SIZE,1.,Some(&stage));
                    assert!(!rasters.iter().any(|(r,_)|slot.contains(r.center())||live_slot.contains(r.center())));
                    assert_eq!(db.list_board_cards(board).unwrap(),rows);
                    assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),writes);
                }
                assert_eq!(db.get_world_object(*id).unwrap().unwrap(),source);
                assert_eq!(db.get_page(page).unwrap().unwrap(),manuscript);assert_eq!(db.get_page(space).unwrap().unwrap(),space_row);
                assert_eq!(ProjectDatabase::open(&path).unwrap().list_board_cards(board).unwrap(),rows);
            });
        }
    }

    #[test]
    fn actual_linked_and_local_atlas_raster_bounds_and_type_label_at_zoom(){
        use writer_world_core::board_fields::BoardFieldTarget;
        let mut violations=vec![];
        for (tag,iw,ih,transparent) in [("tall",24,36,false),("wide",48,12,false),("transparent",40,12,true)]{
            let(dir,path,page,space,_map,objects)=fixture();
            crate::settings::with_test_file(dir.path().join("atlas-raster-settings.json"),||{
                let db=ProjectDatabase::open(&path).unwrap();
                let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
                let art=dir.path().join(format!("{tag}.png"));
                image::RgbaImage::from_fn(iw,ih,|x,y|{
                    let alpha=if transparent&&x>3&&x+4<iw&&y>3&&y+4<ih{0}else{255};
                    image::Rgba([232,16,232,alpha])
                }).save(&art).unwrap();
                let source_bytes=std::fs::read(&art).unwrap();
                let (cat,source_id,_,_)=&objects[1];
                let asset=db.add_asset(&art).unwrap();
                db.update_world_object(*source_id,&WorldObjectPatch{
                    image_path:Some(asset.clone()),extra_json:Some(r#"{"opaque":{"keep":true}}"#.into()),..Default::default()
                }).unwrap();
                let source=db.get_world_object(*source_id).unwrap().unwrap();
                let local_id=db.create_board_card(board,"Локальная локация","location",122.,97.5).unwrap();
                let raw=db.list_board_cards(board).unwrap();
                let local=db.set_board_field_image_verified(space,&raw[0],BoardFieldTarget::LocationImage,&art,false).unwrap();
                let (kind,content,extra)=world_mirror_fields(&source,"Локации",None);
                let linked_id=db.create_world_linked_card_snapshot_verified(space,board,&source,"Локации",kind,520.,97.5,&content,&extra,&[local.clone()]).unwrap();
                let saved=db.list_board_cards(board).unwrap();
                let saved_page=db.get_page(page).unwrap().unwrap();
                let saved_space=db.get_page(space).unwrap().unwrap();
                let size=Size::new(1500.,800.);
                let mut app=open(&path);let win=app.main_window_id.unwrap();
                send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(Tool::SetDark));
                send(&mut app,Message::TreeSelect(space));select(&mut app,*cat,false);
                assert_eq!(app.graph_cards,saved);
                let count=app.project.as_ref().unwrap().db.connection().total_changes();
                let mut tree=Tree::empty();
                for z in [1.,0.65,0.40]{
                    // Match the exact prior user-visible 100% geometry first,
                    // then use fractional pan and overview scales.
                    app.board_zoom=z;
                    app.graph_offset=if z==1.{(0.,0.)}else{(13.25,17.75)};
                    let probe=Point::new(800.,420.);
                    let msgs=dispatch_event_at_size(&mut app,&mut tree,size,probe,Event::Window(iced::window::Event::FileDropped(dir.path().join("unused.txt"))));
                    let (x,y)=msgs.iter().find_map(|m|match m{Message::BoardTextFileDropped{x,y,..}=>Some((*x,*y)),_=>None}).unwrap();
                    let origin=Point::new(probe.x-x as f32*z,probe.y-y as f32*z);
                    let stage=format!("atlas-raster-{tag}-{}",(z*100.).round() as u32);
                    let (pix,images)=atlas_raster_probe(&app,&mut tree,size,1.,Some(&stage));
                    // Same exact card geometry and title, but no image handles:
                    // reference only the exterior label's pixels, not the
                    // intentionally different empty artwork inside the body.
                    let thumbs=std::mem::take(&mut app.graph_image_handles);
                    let snapshots=std::mem::take(&mut app.graph_snapshot_images);
                    let (blank,_)=atlas_raster_probe(&app,&mut tree,size,1.,None);
                    app.graph_image_handles=thumbs;app.graph_snapshot_images=snapshots;
                    let split=origin.x+(local.x as f32+card_size(&local).width+520.)*z/2.;
                    for (id,mode) in [(local_id,"local"),(linked_id,"linked")]{
                        let card=saved.iter().find(|c|c.id==id).unwrap();
                        let w=card_size(card).width;let h=card_size(card).height;
                        let body=Rectangle::new(Point::new(origin.x+card.x as f32*z,origin.y+card.y as f32*z),Size::new(w*z,h*z));
                        let inner=Rectangle::new(Point::new(body.x+2.*z,body.y+2.*z),Size::new((w-4.)*z,((h*0.43).clamp(38.,114.)-2.)*z));
                        let candidates=images.iter().filter(|(r,_)|r.center().x>=body.x&&r.center().x<=body.x+body.width&&r.center().y>=body.y&&r.center().y<=body.y+body.height).collect::<Vec<_>>();
                        assert_eq!(candidates.len(),1,"{stage} {mode}: actual raster geometry {images:?}, body={body:?}");
                        let &(submitted,(pw,ph))=candidates[0];
                        // Linked source paths preserve aspect-fit; local
                        // verified cover preview only at detailed zoom.
                        if id==linked_id||z<0.58 {assert_eq!((pw,ph),(iw,ih),"{stage} {mode} must use aspect-fit source");}
                        else if tag=="tall"{
                            assert_eq!(pw,iw);
                            assert!(ph<ih/2,"small local detailed preview must center crop, not warp/upscale source");
                        }
                        let scale=(inner.width/pw as f32).min(inner.height/ph as f32);
                        let (fit_w,fit_h)=(pw as f32*scale,ph as f32*scale);
                        let expected=Rectangle::new(Point::new(inner.x+(inner.width-fit_w)/2.,inner.y+(inner.height-fit_h)/2.),Size::new(fit_w,fit_h));
                        assert!((submitted.x-expected.x).abs()<0.15&&(submitted.y-expected.y).abs()<0.15
                            &&(submitted.width-expected.width).abs()<0.15&&(submitted.height-expected.height).abs()<0.15,
                            "{stage} {mode}: submitted card rectangle wrong {submitted:?} != {expected:?}");
                        // Separate the two cards' test colors at their gap.
                        let (left,right)=if id==local_id{(body.x-25.,split)}else{(split,body.x+body.width+25.)};
                        let area=Rectangle::new(Point::new(left,body.y-30.),Size::new(right-left,body.height+35.));
                        let bbox=magenta_bbox(&pix,area).expect("actual colored asset pixels must exist");
                        let title=board_cards::external_title(card,z).expect("type label must remain readable at practical overview");
                        assert_eq!(title.content,"Локация");
                        let title=Rectangle::new(Point::new(origin.x+title.rect.x,origin.y+title.rect.y),title.rect.size());
                        let label_changes=raster_area_pixel_diff(&pix,&blank,title);
                        eprintln!("{stage} {mode}: body={body:?}, submitted={submitted:?} source={pw}x{ph}, raster={bbox:?}, exterior label changed={label_changes}");
                        if !bbox_matches_raster(bbox,submitted,1.)||label_changes!=0{
                            violations.push(format!("{stage} {mode}: submitted={submitted:?}, actual={bbox:?}, label_changed={label_changes}"));
                        }
                        if transparent {
                            let center=submitted.center();let (x,y)=(center.x.round() as u32,center.y.round() as u32);
                            let offset=((y*pix.width()+x)*4) as usize;
                            let p=&pix.data()[offset..offset+4];
                            assert!(p[1]>100,"transparent center must still expose the slot surface: {stage} {mode} {p:?}");
                        }
                    }
                    assert_eq!(db.list_board_cards(board).unwrap(),saved);
                    assert_eq!(app.graph_cards,saved);
                    assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
                }
                assert_eq!(db.get_world_object(*source_id).unwrap().unwrap(),source);
                let fields=writer_world_core::board_fields::BoardFields::read(&local.extra_json).unwrap();
                let local_asset=fields.target_image_path(BoardFieldTarget::LocationImage).unwrap();
                for p in [&asset,local_asset]{assert_eq!(std::fs::read(db.resolve_asset_path(p)).unwrap(),source_bytes);}
                assert_eq!(db.get_page(page).unwrap().unwrap(),saved_page);assert_eq!(db.get_page(space).unwrap().unwrap(),saved_space);
                drop(app);drop(db);
                let reopened=ProjectDatabase::open(&path).unwrap();assert_eq!(reopened.list_board_cards(board).unwrap(),saved);
            });
        }
        assert!(violations.is_empty(),"actual raster escaped submitted image bounds or altered exterior type label: {violations:#?}");
    }

    #[test]
    fn actual_map_background_raster_fractional_pan_and_dpi_placement(){
        let(dir,path,page,_space,map,_objects)=fixture();
        crate::settings::with_test_file(dir.path().join("map-raster-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();
            let art=dir.path().join("map-source.png");
            image::RgbaImage::from_pixel(24,36,image::Rgba([232,16,232,255])).save(&art).unwrap();
            let source=std::fs::read(&art).unwrap();let asset=db.add_asset(&art).unwrap();
            let size=Size::new(1500.,800.);
            let mut app=open(&path);let win=app.main_window_id.unwrap();
            send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(Tool::SetDark));
            send(&mut app,Message::TreeSelect(map));assert!(app.map_view);
            app.map.set_background_asset(&asset);
            assert!(app.save_map());app.refresh_map_image_handles();
            assert!(app.map_image_handles.contains_key(&asset));
            let original=app.map.clone();let saved_page=db.get_page(page).unwrap().unwrap();
            let original_page=db.get_page(map).unwrap().unwrap();
            let count=app.project.as_ref().unwrap().db.connection().total_changes();
            let mut tree=Tree::empty();let mut violations=vec![];
            for (zoom,dpi) in [(2.75f32,1f32),(2.75,1.25),(1.35,2.)]{
                app.map_zoom=zoom;app.map_offset=(53.25,44.5);
                let stage=format!("map-raster-{}-{}",(zoom*100.).round() as u32,(dpi*100.).round() as u32);
                let (pix,images)=atlas_raster_probe(&app,&mut tree,size,dpi,Some(&stage));
                let candidates=images.iter().filter(|(_,dims)|*dims==(24,36)).collect::<Vec<_>>();
                assert_eq!(candidates.len(),1,"map background geometry {images:?}");
                let submitted=candidates[0].0;
                let zones=crate::toolbar_dropdown::tests::geometry(&app,&mut tree,size).0;
                let canvas=zones.iter().find(|r|
                    (r.x+app.map_offset.0-submitted.x).abs()<0.15
                    &&(r.y+app.map_offset.1-submitted.y).abs()<0.15
                    &&r.width>=submitted.width&&r.height>=submitted.height
                ).unwrap_or_else(||panic!("actual map origin {submitted:?}, offset={:?}, native geometry={zones:?}",app.map_offset));
                assert!((submitted.x-canvas.x-app.map_offset.0).abs()<0.1&&(submitted.y-canvas.y-app.map_offset.1).abs()<0.1
                    &&(submitted.width-24.*zoom).abs()<0.1&&(submitted.height-36.*zoom).abs()<0.1,
                    "actual map submitted rectangle {submitted:?}, viewport={canvas:?}");
                let area=Rectangle::new(Point::new((submitted.x-10.)*dpi,(submitted.y-10.)*dpi),Size::new((submitted.width+20.)*dpi,(submitted.height+20.)*dpi));
                let bbox=magenta_bbox(&pix,area).expect("map image must render");
                eprintln!("{stage}: logical submitted={submitted:?}, physical raster={bbox:?}");
                if !bbox_matches_raster(bbox,submitted,dpi){violations.push(format!("{stage}: submitted={submitted:?} actual={bbox:?}"));}
            }
            assert_eq!(app.map,original);assert_eq!(db.get_page(page).unwrap().unwrap(),saved_page);assert_eq!(db.get_page(map).unwrap().unwrap(),original_page);
            assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
            assert_eq!(std::fs::read(db.resolve_asset_path(&asset)).unwrap(),source);
            assert!(violations.is_empty(),"actual map raster placement: {violations:#?}");
        });
    }

    #[test]
    fn actual_linked_atlas_image_picker_requires_replacement_confirmation(){
        use crate::board_field_ui::Action;
        use writer_world_core::board_fields::{BoardFields,BoardFieldTarget,LINKED_IMAGE_PREVIEW_KEY};
        for (index,target,tag) in [(0,BoardFieldTarget::Portrait,"portrait"),(1,BoardFieldTarget::LocationImage,"location"),(2,BoardFieldTarget::ItemImage,"item"),(3,BoardFieldTarget::OrganizationEmblem,"organization")] {
            let(dir,path,page,space,_map,objects)=fixture();
            crate::settings::with_test_file(dir.path().join("linked-image-picker-settings.json"),||{
                let db=ProjectDatabase::open(&path).unwrap();
                let (cat,source_id,name,_)=&objects[index];
                let original_image=dir.path().join("source.png");
                let replacement=dir.path().join("replacement.png");
                image::RgbaImage::from_pixel(32,48,image::Rgba([46,140,124,255])).save(&original_image).unwrap();
                image::RgbaImage::from_fn(24,36,|x,y|if (x/6+y/6)%2==0{image::Rgba([188,83,60,255])}else{image::Rgba([237,213,122,255])}).save(&replacement).unwrap();
                let asset=db.add_asset(&original_image).unwrap();
                db.update_world_object(*source_id,&WorldObjectPatch{
                    image_path:Some(asset.clone()),extra_json:Some(r#"{"opaque":{"keep":true}}"#.into()),..Default::default()
                }).unwrap();
                let source=db.get_world_object(*source_id).unwrap().unwrap();
                let saved_page=db.get_page(page).unwrap().unwrap();
                let saved_space=db.get_page(space).unwrap().unwrap();
                let assets=||{
                    let mut files=std::fs::read_dir(db.resolve_asset_path(&asset).parent().unwrap()).unwrap()
                        .map(|entry|{let entry=entry.unwrap();(entry.file_name(),std::fs::read(entry.path()).unwrap())}).collect::<Vec<_>>();
                    files.sort_by(|a,b|a.0.cmp(&b.0));files
                };
                let original_assets=assets();
                let mut app=open(&path);let win=app.main_window_id.unwrap();
                send(&mut app,Message::TreeSelect(space));let board=app.board_file_drop_scope().unwrap().board;
                select(&mut app,*cat,false);app.board_zoom=1.;app.graph_offset=(0.,0.);
                let mut tree=Tree::empty();
                // Real drag from World onto empty board: the existing linked image
                // is shown even though the independent local snapshot is empty.
                let dropped=drag(&mut app,&mut tree,name,*source_id,Point::new(430.,245.));
                assert!(matches!(dropped,Some(DropPoint::Board{..})));
                let initial=db.list_board_cards(board).unwrap();
                assert_eq!(initial.len(),1);let id=initial[0].id;
                assert_eq!(initial[0].linked_object_id,Some(*source_id));
                assert!(!BoardFields::read(&initial[0].extra_json).unwrap().target_has_image(target));
                assert!(app.graph_image_handles.get(&id).is_some_and(|im|im.1==(32,48)));
                let size=Size::new(1500.,800.);
                send(&mut app,Message::WindowResized(win,size.width,size.height));
                send(&mut app,Message::Tool(Tool::SetDark));
                app.board_zoom=1.;app.graph_offset=(0.,0.);
                let card=app.graph_cards.iter().find(|c|c.id==id).unwrap();
                let model=match target{
                    BoardFieldTarget::Portrait=>Point::new(card.x as f32+35.,card.y as f32+50.),
                    BoardFieldTarget::LocationImage=>Point::new(card.x as f32+card_size(card).width*0.5,card.y as f32+20.),
                    BoardFieldTarget::ItemImage|BoardFieldTarget::OrganizationEmblem=>Point::new(card.x as f32+30.,card.y as f32+30.),
                    _=>unreachable!(),
                };
                assert_eq!(board_cards::hit_world_field(card,model),Some(target));
                let probe=Point::new(800.,420.);
                let msgs=dispatch_event_at_size(&mut app,&mut tree,size,probe,Event::Window(iced::window::Event::FileDropped(dir.path().join("unused.txt"))));
                let (x,y)=msgs.iter().find_map(|m|match m{Message::BoardTextFileDropped{x,y,..}=>Some((*x,*y)),_=>None}).unwrap();
                let field=Point::new(probe.x-x as f32+model.x,probe.y-y as f32+model.y);
                let settle=|a:&mut App|send(a,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let click=|app:&mut App,tree:&mut Tree,point:Point,predicate:&dyn Fn(&Message)->bool|{
                    let mut seen=false;
                    for e in [mouse::Event::CursorMoved{position:point},mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                        for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(e)){seen|=predicate(&m);send(app,m);}
                    }
                    settle(app);assert!(seen,"actual button/field action missing at {point:?}");
                };
                let button=|app:&App,tree:&mut Tree,label:&str|render_at_size(app,tree,size,None).into_iter().rev()
                    .find(|(t,b)|t==label&&b.x>=0.&&b.y>=0.&&b.x+b.width<=size.width&&b.y+b.height<=size.height)
                    .unwrap_or_else(||panic!("actual button not found: {label}")).1.center();
                let frame=|app:&App,tree:&mut Tree,name:&str|render_at_size(app,tree,size,Some(&format!("linked-{tag}-{name}")));
                let open_picker=|app:&mut App,tree:&mut Tree|{
                    click(app,tree,field,&|m|matches!(m,Message::BoardOpenFieldPicker(i,t)if *i==id&&*t==target));
                    app.board_ux.field_picker.as_ref().unwrap().request
                };
                let begin=|app:&mut App,tree:&mut Tree,request:u64,label:&str|{
                    let pt=button(app,tree,label);
                    click(app,tree,pt,&|m|matches!(m,Message::BoardFieldPicker{request:r,action:Action::PickImage}if *r==request));
                    app.next_image_pick
                };
                let close=|app:&mut App,tree:&mut Tree,request:u64|{
                    let pt=button(app,tree,"Отмена");
                    click(app,tree,pt,&|m|matches!(m,Message::BoardFieldPicker{request:r,action:Action::Close}if *r==request));
                    assert!(app.board_ux.field_picker.is_none());
                };
                let labels=frame(&app,&mut tree,"source");
                assert!(!labels.iter().any(|(s,_)|s=="+ Изображение"),"visible linked source must hide character add caption");
                let request=open_picker(&mut app,&mut tree);
                let labels=frame(&app,&mut tree,"pick");
                let add="Добавить изображение с компьютера…";
                let replace="Заменить изображение с компьютера…";
                let shown=if labels.iter().any(|(s,_)|s==replace){replace}else{add};
                eprintln!("{tag}: linked image picker rendered {shown}");
                let cancelled=begin(&mut app,&mut tree,request,shown);
                send(&mut app,Message::BoardFieldPicker{request,action:Action::ImagePicked{pick:cancelled,path:None}});
                assert_eq!(db.list_board_cards(board).unwrap(),initial);assert_eq!(assets(),original_assets);
                assert_eq!(app.board_ux.field_picker.as_ref().unwrap().request,request);
                let pick=begin(&mut app,&mut tree,request,shown);assert_ne!(pick,cancelled);
                // Inject only the native OS dialog completion (no physical display
                // or native dialog automation); the entry and button are real.
                send(&mut app,Message::BoardFieldPicker{request,action:Action::ImagePicked{pick,path:Some(replacement.clone())}});
                settle(&mut app);
                let confirm_labels=frame(&app,&mut tree,"returned");
                assert_eq!(db.list_board_cards(board).unwrap(),initial,"linked World image replacement must wait for an explicit confirm after file selection");
                assert_eq!(shown,replace);
                assert!(confirm_labels.iter().any(|(s,_)|s=="Заменить изображение"),"actual replacement confirmation is absent");
                assert_eq!(assets(),original_assets,"no unconfirmed image asset creation");
                close(&mut app,&mut tree,request);
                assert_eq!(db.list_board_cards(board).unwrap(),initial);assert_eq!(assets(),original_assets);
                let request2=open_picker(&mut app,&mut tree);
                assert_ne!(request2,request);
                let pick2=begin(&mut app,&mut tree,request2,replace);
                send(&mut app,Message::BoardFieldPicker{request,action:Action::ImagePicked{pick,path:Some(replacement.clone())}});
                assert_eq!(db.list_board_cards(board).unwrap(),initial);
                send(&mut app,Message::BoardFieldPicker{request:request2,action:Action::ImagePicked{pick:pick2,path:Some(replacement.clone())}});
                settle(&mut app);
                assert_eq!(db.list_board_cards(board).unwrap(),initial);
                let pt=button(&app,&mut tree,"Заменить изображение");
                click(&mut app,&mut tree,pt,&|m|matches!(m,Message::BoardFieldPicker{request:r,action:Action::ConfirmImage}if *r==request2));
                assert!(app.board_ux.field_picker.is_none());
                let saved=db.list_board_cards(board).unwrap();
                let fields=BoardFields::read(&saved[0].extra_json).unwrap();
                let stored=fields.target_image_path(target).unwrap();
                assert_eq!(std::fs::read(db.resolve_asset_path(stored)).unwrap(),std::fs::read(&replacement).unwrap());
                let mut desired=initial[0].clone();desired.extra_json=saved[0].extra_json.clone();assert_eq!(saved[0],desired);
                let old:Value=serde_json::from_str(&initial[0].extra_json).unwrap();
                let new:Value=serde_json::from_str(&saved[0].extra_json).unwrap();
                assert_eq!(new[LINKED_IMAGE_PREVIEW_KEY],json!("local"));
                for(k,v)in old.as_object().unwrap(){if k!=LINKED_IMAGE_PREVIEW_KEY{assert_eq!(new.get(k),Some(v),"opaque/linked source data changed: {k}");}}
                assert_eq!(db.get_world_object(*source_id).unwrap().unwrap(),source);
                let new_assets=assets();assert_eq!(new_assets.len(),original_assets.len()+1);
                assert!(original_assets.iter().all(|asset|new_assets.contains(asset)));
                assert_eq!(db.get_page(page).unwrap().unwrap(),saved_page);
                assert_eq!(db.get_page(space).unwrap().unwrap(),saved_space);
                assert_eq!(app.graph_cards,saved);
                let labels=frame(&app,&mut tree,"local");
                assert!(!labels.iter().any(|(s,_)|s=="+ Изображение"));
                drop(app);drop(db);
                let reopened=ProjectDatabase::open(&path).unwrap();assert_eq!(reopened.list_board_cards(board).unwrap(),saved);
            });
        }
    }

    #[test]
    fn actual_board_image_stale_target_closes_only_and_refreshes_for_retry(){
        use crate::board_field_ui::Action;
        use writer_world_core::board_fields::{BoardFields,BoardFieldTarget};
        let(dir,path,page,space,_map,_objects)=fixture();
        crate::settings::with_test_file(dir.path().join("image-stale-target-settings.json"),||{
            let db=ProjectDatabase::open(&path).unwrap();
            let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
            let id=db.create_board_card(board,"Портрет до изменения","character",75.,75.).unwrap();
            let other=db.create_board_card(board,"Соседняя карточка","note",460.,80.).unwrap();
            let image_path=dir.path().join("portrait.png");
            let invalid=dir.path().join("invalid.png");
            image::RgbaImage::from_fn(24,36,|x,y|if (x/6+y/6)%2==0{image::Rgba([90,181,137,255])}else{image::Rgba([227,180,102,255])}).save(&image_path).unwrap();
            std::fs::write(&invalid,b"not an image").unwrap();
            let assets_dir=dir.path().join("WorldDrag_assets");
            let saved_page=db.get_page(page).unwrap().unwrap();
            let saved_space=db.get_page(space).unwrap().unwrap();
            let size=Size::new(1500.,800.);
            let mut app=open(&path);let win=app.main_window_id.unwrap();
            send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(Tool::SetDark));
            send(&mut app,Message::TreeSelect(space));app.board_zoom=1.;app.graph_offset=(0.,0.);
            let mut tree=Tree::empty();
            let model=Point::new(110.,125.);
            assert_eq!(board_cards::hit_world_field(&app.graph_cards[0],model),Some(BoardFieldTarget::Portrait));
            let probe=Point::new(800.,420.);
            let msgs=dispatch_event_at_size(&mut app,&mut tree,size,probe,Event::Window(iced::window::Event::FileDropped(dir.path().join("unused.txt"))));
            let (x,y)=msgs.iter().find_map(|m|match m{Message::BoardTextFileDropped{x,y,..}=>Some((*x,*y)),_=>None}).unwrap();
            let field=Point::new(probe.x-x as f32+model.x,probe.y-y as f32+model.y);
            let settle=|a:&mut App|send(a,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
            let click=|app:&mut App,tree:&mut Tree,point:Point,predicate:&dyn Fn(&Message)->bool|{
                let mut selected=None;
                for e in [mouse::Event::CursorMoved{position:point},mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(e)){if predicate(&m){selected=Some(m.clone());}send(app,m);}
                }
                settle(app);selected.unwrap_or_else(||panic!("actual button/field action missing at {point:?}"))
            };
            let button=|app:&App,tree:&mut Tree,label:&str|render_at_size(app,tree,size,None).into_iter().rev()
                .find(|(t,b)|t==label&&b.x>=0.&&b.y>=0.&&b.x+b.width<=size.width&&b.y+b.height<=size.height)
                .unwrap_or_else(||panic!("actual button not found: {label}")).1.center();
            let frame=|app:&App,tree:&mut Tree,name:&str|render_at_size(app,tree,size,Some(&format!("image-stale-{name}")));
            let open_picker=|app:&mut App,tree:&mut Tree|{
                click(app,tree,field,&|m|matches!(m,Message::BoardOpenFieldPicker(i,BoardFieldTarget::Portrait)if *i==id));
                app.board_ux.field_picker.as_ref().unwrap().request
            };
            let add="Добавить изображение с компьютера…";
            let begin=|app:&mut App,tree:&mut Tree,request:u64|{
                let pt=button(app,tree,add);
                let m=click(app,tree,pt,&|m|matches!(m,Message::BoardFieldPicker{request:r,action:Action::PickImage}if *r==request));
                (app.next_image_pick,m)
            };
            let before=db.list_board_cards(board).unwrap();
            let initial=frame(&app,&mut tree,"empty");
            assert_eq!(initial.iter().filter(|(s,_)|s=="+ Изображение").count(),1,"empty portrait must show the add caption");
            let request=open_picker(&mut app,&mut tree);
            let(pick,old_pick_button)=begin(&mut app,&mut tree,request);
            db.update_board_card(id,&BoardCardPatch{title:Some("Портрет после изменения".into()),content:Some("Свежий текст  
".into()),..Default::default()}).unwrap();
            let external=db.list_board_cards(board).unwrap();
            let old_completion=Message::BoardFieldPicker{request,action:Action::ImagePicked{pick,path:Some(image_path.clone())}};
            send(&mut app,old_completion.clone());settle(&mut app);
            let labels=frame(&app,&mut tree,"rejected");
            assert_eq!(db.list_board_cards(board).unwrap(),external);
            assert!(!assets_dir.exists(),"stale target must not create an asset");
            let failed=app.board_ux.field_picker.as_ref().expect("visible rejection with close action").request;
            assert_ne!(failed,request,"stale image target rejection must invalidate the old picker and stop offering impossible retries");
            assert!(!labels.iter().any(|(s,_)|s==add||s=="Заменить изображение с компьютера…"));
            assert!(labels.iter().any(|(s,_)|s==&app.status));
            send(&mut app,old_pick_button);send(&mut app,old_completion.clone());assert_eq!(db.list_board_cards(board).unwrap(),external);
            let pt=button(&app,&mut tree,"Отмена");
            click(&mut app,&mut tree,pt,&|m|matches!(m,Message::BoardFieldPicker{request:r,action:Action::Close}if *r==failed));
            assert!(app.board_ux.field_picker.is_none());assert_eq!(app.graph_cards,external,"close stale picker must refresh exact still-active board rows");
            assert_eq!(db.list_board_cards(board).unwrap(),external);
            frame(&app,&mut tree,"refreshed");
            let fresh=open_picker(&mut app,&mut tree);assert_ne!(fresh,failed);
            let (bad,_)=begin(&mut app,&mut tree,fresh);
            send(&mut app,Message::BoardFieldPicker{request:fresh,action:Action::ImagePicked{pick:bad,path:Some(invalid.clone())}});
            let labels=frame(&app,&mut tree,"invalid-file");
            assert!(labels.iter().any(|(s,_)|s==add),"ordinary invalid file should keep valid target retry available");
            assert_eq!(app.board_ux.field_picker.as_ref().unwrap().request,fresh);
            assert_eq!(db.list_board_cards(board).unwrap(),external);assert!(!assets_dir.exists());
            let (pick,_)=begin(&mut app,&mut tree,fresh);
            send(&mut app,old_completion);
            assert_eq!(db.list_board_cards(board).unwrap(),external);
            send(&mut app,Message::BoardFieldPicker{request:fresh,action:Action::ImagePicked{pick,path:Some(image_path.clone())}});
            assert!(app.board_ux.field_picker.is_none());
            let saved=db.list_board_cards(board).unwrap();
            let stored_fields=BoardFields::read(&saved[0].extra_json).unwrap();
            let stored=stored_fields.target_image_path(BoardFieldTarget::Portrait).unwrap();
            assert_eq!(std::fs::read(db.resolve_asset_path(stored)).unwrap(),std::fs::read(&image_path).unwrap());
            assert_eq!(std::fs::read_dir(&assets_dir).unwrap().count(),1);
            let mut desired=external[0].clone();desired.extra_json=saved[0].extra_json.clone();assert_eq!(saved[0],desired);
            assert_eq!(saved[1],before.iter().find(|c|c.id==other).unwrap().clone());
            assert_eq!(db.get_page(page).unwrap().unwrap(),saved_page);assert_eq!(db.get_page(space).unwrap().unwrap(),saved_space);
            assert_eq!(app.graph_cards,saved);
            let labels=frame(&app,&mut tree,"saved");
            assert!(!labels.iter().any(|(s,_)|s=="+ Изображение"));
            drop(app);drop(db);
            let reopened=ProjectDatabase::open(&path).unwrap();assert_eq!(reopened.list_board_cards(board).unwrap(),saved);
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
                    assert!(click(&mut app,&mut tree,size,pt,false).iter().any(|m|matches!(m,Message::CtxAction(CtxAction::CategoryRename{..},id)if *id==cat_b)));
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
    fn actual_world_drag_rejects_stale_visible_source_before_press(){
        let(dir,path,_page,space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("drag-stale-before-press.json"),||{
            let mut app=open(&path);let db=ProjectDatabase::open(&path).unwrap();
            send(&mut app,Message::TreeSelect(space));let board=app.board_file_drop_scope().unwrap().board;
            let (category,id,name,_)=&objects[0];let (new_category,_,_,new_kind)=objects.last().unwrap();
            assert_ne!(category,new_category);
            select(&mut app,*category,false);let mut tree=Tree::new(app.main_view().as_widget());
            let source=label(&app,&mut tree,name).center();let dest=Point::new(420.,220.);
            let original=db.get_world_object(*id).unwrap().unwrap();
            db.connection().execute("UPDATE world_objects SET category_id=?1 WHERE id=?2",[new_category,id]).unwrap();
            let moved=db.get_world_object(*id).unwrap().unwrap();let mut expected=original;expected.category_id=*new_category;assert_eq!(moved,expected);
            // The object remains painted in the old category at press, even
            // though a different SQLite connection has moved it.
            assert_eq!(app.selected_category,Some(*category));assert!(app.objects.iter().any(|o|o.id==*id));
            render(&app,&mut tree,Some("world-source-before-stale-press"));move_to(&mut app,&mut tree,source);
            let msgs=event(&mut app,&mut tree,source,mouse::Event::ButtonPressed(mouse::Button::Left));
            assert!(msgs.iter().any(|m|matches!(m,Message::WorldDragStart{object_id,..}if *object_id==*id)));
            let before=db.list_board_cards(board).unwrap();let writes=app.project.as_ref().unwrap().db.connection().total_changes();
            for m in msgs{send(&mut app,m);}
            send(&mut app,Message::PointerDown);
            if let Some(request)=app.world_drag.as_ref().map(|g|g.request){
                move_to(&mut app,&mut tree,dest);assert!(release(&mut app,&mut tree,dest,request).is_some());
            }
            render(&app,&mut tree,Some("world-source-stale-press-result"));
            let actual=db.list_board_cards(board).unwrap();eprintln!("stale painted World source before press: saved cards {}, expected {}",actual.len(),before.len());
            let violation=actual!=before;
            if violation{for c in actual.iter().filter(|c|!before.iter().any(|b|b.id==c.id)){db.delete_board_card(c.id).unwrap();}app.load_graph();}
            else{assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),writes);assert!(!app.objects.iter().any(|o|o.id==*id));assert!(app.status.contains("изменились"));}
            assert_eq!(db.get_world_object(*id).unwrap().unwrap(),moved);
            app.refresh_world();select(&mut app,*new_category,false);
            assert!(drag(&mut app,&mut tree,name,*id,dest).is_some());
            let cards=db.list_board_cards(board).unwrap();assert_eq!(cards.len(),before.len()+1);assert_eq!(cards.last().unwrap().linked_object_id,Some(*id));assert_eq!(cards.last().unwrap().card_type,*new_kind);
            render(&app,&mut tree,Some("world-source-fresh-retry"));
            assert!(!violation,"stale painted source before press silently creates a card from moved object");
        });
    }


    #[test]
    fn actual_world_drag_rejects_delayed_painted_press_after_context_refresh(){
        let(dir,path,_page,space,_map,objects)=fixture();
        crate::settings::with_test_file(dir.path().join("drag-delayed-before-press.json"),||{
            let mut app=open(&path);let db=ProjectDatabase::open(&path).unwrap();
            send(&mut app,Message::TreeSelect(space));let board=app.board_file_drop_scope().unwrap().board;
            let (category,id,name,_)=&objects[0];select(&mut app,*category,false);let mut tree=Tree::new(app.main_view().as_widget());
            let point=label(&app,&mut tree,name).center();move_to(&mut app,&mut tree,point);
            let old=event(&mut app,&mut tree,point,mouse::Event::ButtonPressed(mouse::Button::Left)).into_iter()
                .find(|m|matches!(m,Message::WorldDragStart{object_id,..}if *object_id==*id)).unwrap();
            // The actual queued native press belongs to the old card. The
            // user then opens the object's context, which reloads its row.
            db.update_world_object(*id,&WorldObjectPatch{name:Some("Внешнее имя QA".into()),..Default::default()}).unwrap();
            let actual=db.get_world_object(*id).unwrap().unwrap();
            let events=event(&mut app,&mut tree,point,mouse::Event::ButtonPressed(mouse::Button::Right));
            assert!(events.iter().any(|m|matches!(m,Message::CtxOpen(CtxMenu::Object(i))if *i==*id)));
            for m in events{send(&mut app,m);}
            assert!(app.objects.iter().any(|o|o==&actual));send(&mut app,Message::CtxClose);
            render(&app,&mut tree,Some("world-source-delayed-context-refresh"));
            let before=db.list_board_cards(board).unwrap();let writes=app.project.as_ref().unwrap().db.connection().total_changes();
            send(&mut app,old);send(&mut app,Message::PointerDown);
            if let Some(request)=app.world_drag.as_ref().map(|g|g.request){
                let dest=Point::new(420.,220.);move_to(&mut app,&mut tree,dest);assert!(release(&mut app,&mut tree,dest,request).is_some());
            }
            render(&app,&mut tree,Some("world-source-delayed-context-result"));
            let saved=db.list_board_cards(board).unwrap();eprintln!("delayed painted press after context refresh: saved cards {}, expected {}",saved.len(),before.len());
            assert_eq!(db.get_world_object(*id).unwrap().unwrap(),actual);
            assert_eq!(saved,before,"queued old World drag must not create card of updated row");
            assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),writes);
            assert!(app.world_drag.is_none());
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
            // Rejection has refreshed the visible source/category read-only;
            // the next deliberate gesture may commit without another reload.
            assert!(app.categories.iter().any(|c|c.id==*category&&c.name=="Новая категория"));
            assert!(drag(&mut app,&mut tree,name,*id,dest).is_some());
            assert_eq!(db.list_board_cards(board).unwrap().len(),1);
        });
    }


    #[test]
    fn actual_world_five_locale_aliases_photo_action_and_linked_drop_keep_storage_identity(){
        use crate::i18n::{Locale};
        use crate::i18n_catalog::{UiKey,tr,with_locale};
        let(dir,path,page,_space,_map,objects)=fixture();
        let settings_path=dir.path().join("world-five-locales.json");
        std::fs::write(&settings_path,serde_json::to_vec(&json!({"setup_completed":true,"language":"ru","dark":false,"pages_visible":true,"world_visible":true})).unwrap()).unwrap();
        crate::settings::with_test_file(settings_path.clone(),||{
            let db=ProjectDatabase::open(&path).unwrap();
            let custom_id=db.create_category("Characters").unwrap();
            let custom_object=db.create_world_object(custom_id,"自主名 Ñ").unwrap();
            let (char_cat,source_id,_,_)=&objects[0];
            db.update_world_object(*source_id,&WorldObjectPatch{name:Some("Ли 世界 Ñ".into()),extra_json:Some(r#"{"appearance":"原文 Ñ","custom":{"keep":true}}"#.into()),..Default::default()}).unwrap();
            let source=db.get_world_object(*source_id).unwrap().unwrap();
            let custom=db.get_world_object(custom_object).unwrap().unwrap();
            let categories=db.list_categories().unwrap();
            let chapter=db.get_page(page).unwrap().unwrap();
            let boards:Vec<_>=Locale::ALL.into_iter().map(|locale|(locale,db.create_space_file_verified(None).unwrap())).collect();
            let mut app=open(&path);let size=Size::new(1500.,800.);let win=app.main_window_id.unwrap();
            send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::SetWorldView(false));
            let hit=|app:&mut App,tree:&mut Tree,point:Point,predicate:&dyn Fn(&Message)->bool|{
                let mut seen=false;
                for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    for m in dispatch_event_at_size(app,tree,size,point,Event::Mouse(e)){seen|=predicate(&m);send(app,m);}
                }
                send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                assert!(seen,"actual click missing at {point:?}");
            };
            for (locale,file) in boards {
                app.settings.language=locale;
                let mut tree=Tree::empty();
                send(&mut app,Message::TreeSelect(file));app.board_zoom=1.;app.graph_offset=(0.,0.);
                let scope=app.board_file_drop_scope().unwrap();
                // Every category row is clicked at its actual painted label.
                // This includes a real English display alias collision.
                for (raw,key) in [
                    ("Персонажи",UiKey::WorldTreeBuiltinCharacters),
                    ("Локации",UiKey::WorldTreeBuiltinLocations),
                    ("Предметы",UiKey::WorldTreeBuiltinItems),
                    ("Организации",UiKey::WorldTreeBuiltinOrganizations),
                    ("Крафты",UiKey::WorldTreeBuiltinCrafts),
                ] {
                    let category=categories.iter().find(|c|c.is_default&&c.name==raw).unwrap();
                    assert_eq!(with_locale(locale,||world_form::category_label(category).to_owned()),tr(locale,key));
                    let expected=with_locale(locale,||{
                        if world_form::category_display_collision(category,&categories){
                            navigation::page_title(world_form::category_label(category),category.id,128.,true)
                        }else{world_cards::name_line(world_form::category_label(category),128.,FONT_UI)}
                    });
                    let world_left=size.width-app.pane_width(PaneKind::World).unwrap_or(480.);
                    let labels=render_at_size(&app,&mut tree,size,None);
                    let bounds=labels.iter().find(|(t,b)|t==&expected&&b.x>=world_left-3.&&b.x+b.width<=world_left+165.&&b.y>=0.&&b.y+b.height<=size.height)
                        .unwrap_or_else(||panic!("actual category {locale:?}/{expected}: {labels:?}")).1;
                    assert!(bounds.height<=22.,"one line category at min size: {bounds:?}");
                    hit(&mut app,&mut tree,bounds.center(),&|m|matches!(m,Message::CategorySelect(id)if *id==category.id));
                    assert_eq!(app.selected_category,Some(category.id));
                    assert_eq!(app.settings.last_category,category.name);
                }
                // User-authored custom name remains literal, even if it is
                // the same as the translated built-in label.
                let custom_category=categories.iter().find(|c|c.id==custom_id).unwrap();
                assert_eq!(with_locale(locale,||world_form::category_label(custom_category).to_owned()),"Characters");
                let custom_label=with_locale(locale,||if world_form::category_display_collision(custom_category,&categories){
                    navigation::page_title("Characters",custom_id,128.,true)
                }else{world_cards::name_line("Characters",128.,FONT_UI)});
                if locale==Locale::En {assert!(custom_label.ends_with(&format!("#{custom_id}")));}
                let world_left=size.width-app.pane_width(PaneKind::World).unwrap_or(480.);
                let bounds=render_at_size(&app,&mut tree,size,None).into_iter().find(|(t,b)|t==&custom_label&&b.x>=world_left-3.&&b.x+b.width<=world_left+165.).unwrap().1;
                hit(&mut app,&mut tree,bounds.center(),&|m|matches!(m,Message::CategorySelect(id)if *id==custom_id));
                assert_eq!(app.objects,vec![custom.clone()]);assert_eq!(app.settings.last_category,"Characters");
                let category=categories.iter().find(|c|c.id==*char_cat).unwrap();
                let display=with_locale(locale,||if world_form::category_display_collision(category,&categories){
                    navigation::page_title(world_form::category_label(category),category.id,128.,true)
                }else{world_cards::name_line(world_form::category_label(category),128.,FONT_UI)});
                let bounds=render_at_size(&app,&mut tree,size,None).into_iter().find(|(t,b)|t==&display&&b.x>=world_left-3.&&b.x+b.width<=world_left+165.).unwrap().1;
                hit(&mut app,&mut tree,bounds.center(),&|m|matches!(m,Message::CategorySelect(id)if *id==*char_cat));
                assert_eq!(app.objects,vec![source.clone()]);
                // Native object open, complete photo label, actual emitted
                // PickImage action (do not launch a system file dialog).
                let from=render_at_size(&app,&mut tree,size,None).into_iter().find(|(t,b)|t==&source.name&&b.x>world_left+150.).unwrap().1.center();
                hit(&mut app,&mut tree,from,&|m|matches!(m,Message::ObjectSelect(id)if *id==*source_id));
                assert_eq!(app.selected_object,Some(*source_id));assert!(app.object_window);
                let photo=tr(locale,UiKey::WorldTreeChangePhoto);
                let labels=render_at_size(&app,&mut tree,size,Some(&format!("world-locale-{}-form",locale.code())));
                let text=labels.iter().find(|(s,_)|s==photo).expect("complete localized photo label").1;
                assert!(labels.iter().any(|(s,_)|s==tr(locale,UiKey::WorldTreeWorldFieldAppearance)));
                let glyphs=actual_control_glyphs(&app,&mut tree,size,&[photo]);
                assert!(glyphs.iter().any(|(_,ids)|!ids.is_empty()&&ids.iter().all(|id|*id!=0)),"photo glyphs {locale:?}: {glyphs:?}");
                let (button,_)=toolbar_dropdown::tests::locate(&app,&mut tree,size,false,
                    |r|(r.width-118.).abs()<0.5&&(r.height-(TOOL_BTN+10.)).abs()<0.5,
                    |m|matches!(m,Message::WorldFormScoped{message,..} if matches!(message.as_ref(),Message::WorldAction(WorldAction::PickImage))));
                assert!(text.x>=button.x-0.1&&text.x+text.width<=button.x+button.width+0.1&&text.y>=button.y-0.1&&text.y+text.height<=button.y+button.height+0.1,"photo complete label must fit button {locale:?}: {text:?} {button:?}");
                let close=tr(locale,UiKey::WorldTreeClose);
                let close_at=render_at_size(&app,&mut tree,size,None).into_iter().rev().find(|(s,_)|s==close).unwrap().1.center();
                hit(&mut app,&mut tree,close_at,&|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::ObjectWindowClose)));
                assert!(!app.object_window);
                // Actual native drag of authored multilingual title to blank
                // board; mirror still stores canonical source/category IDs and
                // exact title/JSON, independent of display locale.
                let _=render_at_size(&app,&mut tree,size,None);
                let request=actual_world_drag_press_at_size(&mut app,&mut tree,size,&source.name,*source_id);
                let _=actual_world_drag_release_at_size(&mut app,&mut tree,size,Point::new(340.,425.),request);
                let cards=db.list_board_cards(scope.board).unwrap();assert_eq!(cards.len(),1,"{locale:?} drag: {}",app.status);
                let card=&cards[0];assert_eq!(card.linked_object_id,Some(*source_id));assert_eq!(card.card_type,"character");assert_eq!(card.title,source.name);
                assert_eq!(app.status,format!("На доску добавлена связанная карточка: {}",source.name));
                assert_eq!(app.display_notice(&app.status),crate::i18n_catalog::format(locale,UiKey::WorldTreeWorldLinkedCardAdded,&[("p0",source.name.as_str())]).unwrap());
                let (_,content,extra)=world_mirror_fields(&source,&category.name,None);assert_eq!(card.content,content);assert_eq!(card.extra_json,extra);
                assert_eq!(db.get_world_object(*source_id).unwrap().unwrap(),source);assert_eq!(db.get_world_object(custom_object).unwrap().unwrap(),custom);
                assert_eq!(db.list_categories().unwrap(),categories);assert_eq!(db.get_page(page).unwrap().unwrap(),chapter);
                let saved:Value=serde_json::from_slice(&std::fs::read(&settings_path).unwrap()).unwrap();assert_eq!(saved["last_category"],category.name);
                render_at_size(&app,&mut tree,size,Some(&format!("world-locale-{}-drop",locale.code())));
                eprintln!("{}: 5 default IDs, custom alias, full photo glyphs, native linked drop persisted exact",locale.code());
            }
            assert_eq!(db.connection().query_row("PRAGMA integrity_check",[],|row|row.get::<_,String>(0)).unwrap(),"ok");
        });
    }
}
