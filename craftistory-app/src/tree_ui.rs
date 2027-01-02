//! Page-tree connector layout and bounded, input-safe folder animation.
use super::{canvas, clipped_frame, pal_muted, CtxMenu, DetachedPanelScope, Message, PageRow, TREE_INDENT, TREE_ROW_H, TREE_ROW_PAD, ICON_PX};
use iced::advanced::{layout, renderer, widget::{self, tree, Tree}, Clipboard, Layout, Renderer as _, Shell, Widget};
use iced::{event, mouse, Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

const DURATION: Duration = Duration::from_millis(170);

/// Keep at most one short animation active. Reversing the same branch uses its
/// current fraction. Input freezes the geometry until the pointer is released.
pub(super) struct Motion {
    pub folder: i64,
    pub opening: bool,
    position: f32,
    last_tick: Instant,
    paused: bool,
}
impl Motion {
    pub(super) fn start(folder: i64, opening: bool, old: Option<Self>, now: Instant) -> Self {
        Self { folder, opening, position: old.map_or(if opening {0.0} else {1.0}, |old| old.position),
            last_tick: now, paused: false }
    }
    pub(super) fn fraction(&self) -> f32 {
        let p = self.position.clamp(0.0,1.0);
        p*p*(3.0-2.0*p)
    }
    pub(super) fn paused(&self) -> bool { self.paused }
    pub(super) fn pause(&mut self) { self.paused=true; }
    pub(super) fn resume(&mut self, now: Instant) {
        if self.paused { self.last_tick=now; self.paused=false; }
    }
    pub(super) fn tick(&mut self, now: Instant) -> bool {
        if self.paused { return false; }
        let step = now.saturating_duration_since(self.last_tick).as_secs_f32()/DURATION.as_secs_f32();
        self.last_tick=self.last_tick.max(now);
        self.position=(self.position + if self.opening {step} else {-step}).clamp(0.0,1.0);
        if self.opening {self.position >= 1.0} else {self.position <= 0.0}
    }
}

/// Index parent links once rather than scan the complete list for every
/// expanded folder. Traversal preserves the database's row order and is
/// iterative, so even deeply nested valid projects do not recurse the stack.
pub(super) fn visible_rows<'a>(pages: &'a [PageRow], expanded: &HashSet<i64>, closing: Option<i64>) -> Vec<(usize, &'a PageRow)> {
    let mut by_parent: HashMap<Option<i64>,Vec<&PageRow>>=HashMap::new();
    for row in pages { by_parent.entry(row.parent_id).or_default().push(row); }
    let mut pending: Vec<_>=by_parent.get(&None).into_iter().flatten().rev().map(|row|(0usize,*row)).collect();
    let mut visited=HashSet::new();
    let mut output=Vec::new();
    while let Some((depth,row))=pending.pop() {
        if !visited.insert(row.id) {continue;}
        output.push((depth,row));
        if row.is_folder && (expanded.contains(&row.id) || closing==Some(row.id)) {
            if let Some(children)=by_parent.get(&Some(row.id)) {
                pending.extend(children.iter().rev().map(|child|(depth+1,*child)));
            }
        }
    }
    output
}

/// For each row and ancestor level, remember whether a following sibling
/// exists before the tree walks above that level. O(sum of visible depths),
/// replacing the old repeated forward scans (quadratic on wide trees).
pub(super) fn following_siblings(depths: &[usize]) -> Vec<Vec<bool>> {
    let mut future=Vec::<bool>::new();
    let mut flags=vec![Vec::new();depths.len()];
    for (index,&depth) in depths.iter().enumerate().rev() {
        flags[index]=(1..=depth).map(|level|future.get(level).copied().unwrap_or(false)).collect();
        future.truncate(depth+1);
        future.resize(depth+1,false);
        future[depth]=true;
    }
    flags
}

#[derive(Clone, Copy)]
pub(super) enum Guide { Blank, Pass, Tee, Elbow }
impl Guide {
    pub(super) fn for_level(last: bool, more: bool) -> Self {
        match (last,more) {(true,true)=>Self::Tee,(true,false)=>Self::Elbow,(false,true)=>Self::Pass,(false,false)=>Self::Blank}
    }
}

fn line_color() -> Color { Color{a:0.52,..pal_muted()} }

/// Draw a row's ancestor guides as one compact canvas. The 1px lines are
/// centered beneath the preceding 18px icon; curves are soft, not boxy.
struct Guides(Vec<Guide>);
impl canvas::Program<Message> for Guides {
    type State=();
    fn draw(&self,_:&(),renderer:&Renderer,_:&Theme,bounds:Rectangle,_:mouse::Cursor)->Vec<canvas::Geometry>{
        let mut frame=clipped_frame(renderer,bounds);
        let mid=bounds.height*0.5;
        let color=line_color();
        for (index,kind) in self.0.iter().enumerate() {
            let origin=index as f32*TREE_INDENT;
            let x=origin+TREE_ROW_PAD as f32+ICON_PX*0.5;
            if matches!(kind,Guide::Blank) {continue;}
            if matches!(kind,Guide::Pass|Guide::Tee) {
                frame.fill_rectangle(Point::new(x-0.5,0.0),Size::new(1.0,bounds.height),color);
            }
            if matches!(kind,Guide::Tee|Guide::Elbow) {
                let bend=canvas::Path::new(|path|{
                    path.move_to(Point::new(x,if matches!(kind,Guide::Elbow){0.0}else{mid-3.0}));
                    path.line_to(Point::new(x,mid-3.0));
                    path.quadratic_curve_to(Point::new(x,mid),Point::new(x+3.0,mid));
                    path.line_to(Point::new(origin+TREE_INDENT,mid));
                });
                frame.stroke(&bend,canvas::Stroke::default().with_width(1.0).with_color(color));
            }
        }
        vec![frame.into_geometry()]
    }
}
pub(super) fn guides(levels: Vec<Guide>)->Element<'static,Message>{
    if levels.is_empty(){return iced::widget::Row::new().into();}
    let width=levels.len() as f32*TREE_INDENT;
    canvas::Canvas::new(Guides(levels)).width(Length::Fixed(width)).height(Length::Fixed(TREE_ROW_H)).into()
}

struct BranchStub;
impl canvas::Program<Message> for BranchStub {
    type State=();
    fn draw(&self,_:&(),renderer:&Renderer,_:&Theme,bounds:Rectangle,_:mouse::Cursor)->Vec<canvas::Geometry>{
        let mut frame=clipped_frame(renderer,bounds);
        // Icon is 18px in a 26px row: start at its lower edge. This joins
        // the parent and its first visible child without touching the glyph.
        let x=bounds.width*0.5-0.5;
        let y=(bounds.height+ICON_PX)*0.5-1.0;
        frame.fill_rectangle(Point::new(x,y),Size::new(1.0,(bounds.height-y).max(0.0)),line_color());
        vec![frame.into_geometry()]
    }
}
pub(super) fn node_icon(icon: Element<'static,Message>,branch_below:bool)->Element<'static,Message>{
    use iced::widget::{container,Stack};
    if !branch_below { return icon; }
    let stub:Element<'static,Message>=canvas::Canvas::new(BranchStub).width(Length::Fixed(ICON_PX)).height(Length::Fixed(TREE_ROW_H)).into();
    Stack::new().push(stub).push(container(icon).center_x(Length::Fixed(ICON_PX)).center_y(Length::Fixed(TREE_ROW_H)))
        .width(Length::Fixed(ICON_PX)).height(Length::Fixed(TREE_ROW_H)).into()
}

/// Resolve the real row press before its button captures the event. One
/// wrapper replaces the previous two nested MouseAreas. This keeps DnD
/// correct when an animation moves a row under a stationary cursor.
struct PageRowWidget<'a>{child:Element<'a,Message>,id:i64,source:Option<(String,String)>,workspace:bool,detached:bool}
#[derive(Default)]
struct RowState{hovered:bool}
pub(super) fn page_row<'a>(child:Element<'a,Message>,id:i64,source:Option<(String,String)>)->Element<'a,Message>{
    Element::new(PageRowWidget{child,id,source,workspace:false,detached:false})
}
pub(super) fn detached_page_row<'a>(child:Element<'a,Message>,id:i64,source:Option<(String,String)>)->Element<'a,Message>{
    Element::new(PageRowWidget{child,id,source,workspace:false,detached:true})
}
pub(super) fn workspace_row<'a>(child:Element<'a,Message>)->Element<'a,Message>{
    Element::new(PageRowWidget{child,id:0,source:None,workspace:true,detached:false})
}
impl Widget<Message,Theme,Renderer> for PageRowWidget<'_>{
    fn tag(&self)->tree::Tag{tree::Tag::of::<RowState>()}
    fn state(&self)->tree::State{tree::State::new(RowState::default())}
    fn children(&self)->Vec<Tree>{vec![Tree::new(self.child.as_widget())]}
    fn diff(&self,tree:&mut Tree){tree.diff_children(&[self.child.as_widget()]);}
    fn size(&self)->Size<Length>{self.child.as_widget().size()}
    fn size_hint(&self)->Size<Length>{self.child.as_widget().size_hint()}
    fn layout(&self,tree:&mut Tree,renderer:&Renderer,limits:&layout::Limits)->layout::Node{
        self.child.as_widget().layout(&mut tree.children[0],renderer,limits)
    }
    fn operate(&self,tree:&mut Tree,layout:Layout<'_>,renderer:&Renderer,operation:&mut dyn widget::Operation){
        self.child.as_widget().operate(&mut tree.children[0],layout,renderer,operation)
    }
    fn draw(&self,tree:&Tree,renderer:&mut Renderer,theme:&Theme,style:&renderer::Style,layout:Layout<'_>,cursor:mouse::Cursor,viewport:&Rectangle){
        self.child.as_widget().draw(&tree.children[0],renderer,theme,style,layout,cursor,viewport)
    }
    fn mouse_interaction(&self,tree:&Tree,layout:Layout<'_>,cursor:mouse::Cursor,viewport:&Rectangle,renderer:&Renderer)->mouse::Interaction{
        self.child.as_widget().mouse_interaction(&tree.children[0],layout,cursor,viewport,renderer)
    }
    fn on_event(&mut self,tree:&mut Tree,event:Event,layout:Layout<'_>,cursor:mouse::Cursor,renderer:&Renderer,clipboard:&mut dyn Clipboard,shell:&mut Shell<'_,Message>,viewport:&Rectangle)->event::Status{
        let over=layout.bounds().intersection(viewport).is_some_and(|bounds|cursor.is_over(bounds));
        if self.workspace{
            if over && matches!(&event,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))){
                shell.publish(Message::TreeMotionPause);
            }
            if over && matches!(&event,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))){
                shell.publish(Message::TreeNonPageDropHit);
            }
            return self.child.as_widget_mut().on_event(&mut tree.children[0],event,layout,if over{cursor}else{mouse::Cursor::Unavailable},renderer,clipboard,shell,viewport);
        }
        let state=tree.state.downcast_mut::<RowState>();
        if over && !state.hovered {
            shell.publish(Message::HoverPage(self.id));
            shell.publish(Message::HoverItem(self.source.clone()));
        } else if !over && state.hovered {
            shell.publish(Message::LeavePage(self.id));
            shell.publish(Message::HoverItem(None));
        }
        state.hovered=over;
        if over && matches!(&event,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))) {
            shell.publish(Message::TreePress(self.id,self.source.clone()));
        }
        if over && matches!(&event,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))) {
            // Exactly the painted, clipped row under the release, independent
            // of hover ordering or the main window's cursor cache.
            shell.publish(Message::DetachedRowDropHit(Some(self.id)));
        }
        if over && matches!(&event,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))) {
            shell.publish(Message::CtxOpen(CtxMenu::Page(self.id)));
            return event::Status::Captured;
        }
        let child_cursor=if over {cursor}else{mouse::Cursor::Unavailable};
        self.child.as_widget_mut().on_event(&mut tree.children[0],event,layout,child_cursor,renderer,clipboard,shell,viewport)
    }
}

/// Pages uses a vertically scrolling, start-aligned tree. Iced clamps an
/// absolute offset to the currently scrollable height when drawing/events,
/// but retains the original hidden value. Once a folder shrinks the list,
/// growing it again can resurrect that hidden offset and move the folder.
/// Commit the actual clamped translation at layout time. This leaves regular
/// wheel/drag geometry untouched and does not change any other scroller.
#[derive(Clone,Copy)]
struct DetachedScroll {scope:DetachedPanelScope,painted_sequence:u64,active:Option<(u64,Point)>}
#[derive(Clone,Copy)]
struct DockedScroll {epoch:u64,painted_sequence:u64,active:Option<(u64,Point)>}
struct PagesScroll<'a> { child: Element<'a, Message>, detached:Option<DetachedScroll>,docked:Option<DockedScroll> }

pub(super) fn pages_scrollable<'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    let child = iced::widget::scrollable(content).height(Length::Fill).into();
    Element::new(PagesScroll { child,detached:None,docked:None })
}
/// Address only the matching query/session/host, so a delayed search
/// reset cannot scroll a different project, a new query or a moved panel.
pub(super) fn pages_search_scroll_id(epoch:u64,query_revision:u64,host_revision:u64,owner:Option<iced::window::Id>)->iced::widget::scrollable::Id{
    iced::widget::scrollable::Id::new(format!("pages-search-{epoch}-{query_revision}-{host_revision}-{owner:?}"))
}
pub(super) fn detached_pages_scrollable<'a>(content: Element<'a, Message>, scope: DetachedPanelScope,
    query_revision:u64,painted_sequence:u64, active:Option<(u64,Point)>) -> Element<'a,Message> {
    let child=iced::widget::scrollable(content)
        .id(pages_search_scroll_id(scope.epoch,query_revision,scope.revision,Some(scope.owner)))
        .height(Length::Fill).into();
    Element::new(PagesScroll{child,detached:Some(DetachedScroll{scope,painted_sequence,active}),docked:None})
}

// Preserve Iced's current 10px default, but use the same explicit width
// for real scrollbar geometry and root-drop exclusion.
const DOCKED_SCROLLBAR_WIDTH:f32=10.;
pub(super) fn docked_pages_scrollable<'a>(content:Element<'a,Message>,epoch:u64,query_revision:u64,host_revision:u64,painted_sequence:u64,active:Option<(u64,Point)>)->Element<'a,Message>{
    let scrollbar=iced::widget::scrollable::Scrollbar::default().width(DOCKED_SCROLLBAR_WIDTH).scroller_width(DOCKED_SCROLLBAR_WIDTH);
    let child=iced::widget::scrollable(content).id(pages_search_scroll_id(epoch,query_revision,host_revision,None))
        .direction(iced::widget::scrollable::Direction::Vertical(scrollbar)).height(Length::Fill).into();
    Element::new(PagesScroll{child,detached:None,docked:Some(DockedScroll{epoch,painted_sequence,active})})
}

struct CommitClampedOffset;
impl widget::Operation for CommitClampedOffset {
    fn container(&mut self, _: Option<&widget::Id>, _: Rectangle, _: &mut dyn FnMut(&mut dyn widget::Operation)) {
        // Only visit the Pages scroller itself, not its contents.
    }
    fn scrollable(&mut self, state: &mut dyn widget::operation::Scrollable, _: Option<&widget::Id>,
        _: Rectangle, _: Rectangle, translation: iced::Vector) {
        state.scroll_to(iced::widget::scrollable::AbsoluteOffset { x: translation.x, y: translation.y });
    }
}
impl Widget<Message, Theme, Renderer> for PagesScroll<'_> {
    // The wrapped Widget is always the same standard Scrollable: preserve all
    // of its state/children, pointer transactions, hit testing and overlays.
    fn tag(&self) -> tree::Tag { self.child.as_widget().tag() }
    fn state(&self) -> tree::State { self.child.as_widget().state() }
    fn children(&self) -> Vec<Tree> { self.child.as_widget().children() }
    fn diff(&self, tree: &mut Tree) { self.child.as_widget().diff(tree); }
    fn size(&self) -> Size<Length> { self.child.as_widget().size() }
    fn size_hint(&self) -> Size<Length> { self.child.as_widget().size_hint() }
    fn layout(&self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let node = self.child.as_widget().layout(tree, renderer, limits);
        self.child.as_widget().operate(tree, Layout::new(&node), renderer, &mut CommitClampedOffset);
        node
    }
    fn operate(&self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn widget::Operation) {
        self.child.as_widget().operate(tree, layout, renderer, operation);
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.child.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.child.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
    }
    fn on_event(&mut self, tree: &mut Tree, event: Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer,
        clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, Message>, viewport: &Rectangle) -> event::Status {
        if let Some(docked)=self.docked{
            let bounds=layout.bounds();
            let at=bounds.intersection(viewport).and_then(|visible|cursor.position_over(visible));
            let released=matches!(&event,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
            // Iced suppresses content hits over an overflowing scrollbar.
            // That absence is not an empty tree/root target.
            let over_scrollbar=layout.children().next().is_some_and(|content|content.bounds().height>bounds.height)
                &&at.is_some_and(|point|point.x>=bounds.x+bounds.width-DOCKED_SCROLLBAR_WIDTH);
            let mut out=Vec::new();let mut local=Shell::new(&mut out);
            let status=self.child.as_widget_mut().on_event(tree,event,layout,cursor,renderer,clipboard,&mut local,viewport);
            let travelled=at.zip(docked.active).is_some_and(|(point,(_,origin))|(point.x-origin.x).abs()+(point.y-origin.y).abs()>8.0);
            let hit=std::cell::Cell::new(false);
            shell.merge(local,|message|match message{
                Message::TreePress(id,source)=>at.map(|at|Message::DockedPagePress{epoch:docked.epoch,painted_sequence:docked.painted_sequence,id,source,at}).unwrap_or(Message::Noop),
                Message::DetachedRowDropHit(target)=>{
                    hit.set(true);at.zip(docked.active).map(|(at,(request,_))|Message::DockedPageDrop{epoch:docked.epoch,request,target,at}).unwrap_or(Message::Noop)
                }
                Message::TreeNonPageDropHit=>{
                    hit.set(true);
                    docked.active.filter(|_|travelled).map(|(request,_)|Message::DockedPageReject{epoch:docked.epoch,request}).unwrap_or(Message::Noop)
                }
                Message::TreeSelect(_)|Message::TreeWorkspaceAction{..}|Message::SearchResultSelect(_)|Message::TreeWorkspaceChild(..)|Message::ChapterOpen(..) if travelled=>Message::Noop,
                other=>other,
            });
            // The existing empty area of the docked scroller is the root
            // drop zone. Do not infer it from old global hover.
            if released&&travelled&&!hit.get(){
                if let Some((at,(request,_)))=at.zip(docked.active){
                    shell.publish(if over_scrollbar{Message::DockedPageReject{epoch:docked.epoch,request}}
                        else{Message::DockedPageDrop{epoch:docked.epoch,request,target:None,at}});
                }
            }
            return status;
        }
        let Some(detached)=self.detached else {
            return self.child.as_widget_mut().on_event(tree,event,layout,cursor,renderer,clipboard,shell,viewport);
        };
        let at=layout.bounds().intersection(viewport).and_then(|bounds|cursor.position_over(bounds));
        let mut out=Vec::new();
        let mut local=Shell::new(&mut out);
        let status=self.child.as_widget_mut().on_event(tree,event,layout,cursor,renderer,clipboard,&mut local,viewport);
        // Scrollable translates the cursor while dispatching to children.
        // Capture the true window-local coordinate here for both endpoints.
        let travelled=at.zip(detached.active).is_some_and(|(point,(_,origin))|
            (point.x-origin.x).abs()+(point.y-origin.y).abs()>8.0);
        shell.merge(local,|message|match message {
            Message::TreePress(id,_) => at.map(|at|Message::DetachedPagePress{scope:detached.scope,painted_sequence:detached.painted_sequence,id,at}).unwrap_or(Message::Noop),
            Message::DetachedRowDropHit(target) => at.zip(detached.active).map(|(at,(request,_))|Message::DetachedPageDrop{
                scope:detached.scope,request,target,at}).unwrap_or(Message::Noop),
            Message::TreeNonPageDropHit=>Message::Noop,
            Message::TreeSelect(_)|Message::TreeWorkspaceAction{..}|Message::SearchResultSelect(_)|Message::TreeWorkspaceChild(..)|Message::ChapterOpen(..) if travelled=>Message::Noop,
            other=>other,
        });
        status
    }
    fn overlay<'a>(&'a mut self, tree: &'a mut Tree, layout: Layout<'_>, renderer: &Renderer, translation: iced::Vector)
        -> Option<iced::advanced::overlay::Element<'a, Message, Theme, Renderer>> {
        self.child.as_widget_mut().overlay(tree, layout, renderer, translation)
    }
}

/// Layout the branch once at full height, and expose only a changing vertical
/// slice. Following rows move smoothly; the real child hitboxes remain aligned.
/// Closing ghost rows are never interactive; opening rows are only interactive
/// inside the visible clipped slice.
struct Reveal<'a>{child:Element<'a,Message>,fraction:f32,interactive:bool}
struct RevealTag;
pub(super) fn reveal<'a>(child:Element<'a,Message>,fraction:f32,interactive:bool)->Element<'a,Message>{
    Element::new(Reveal{child,fraction:fraction.clamp(0.0,1.0),interactive})
}
impl Widget<Message,Theme,Renderer> for Reveal<'_>{
    fn tag(&self)->tree::Tag{tree::Tag::of::<RevealTag>()}
    fn children(&self)->Vec<Tree>{vec![Tree::new(self.child.as_widget())]}
    fn diff(&self,tree:&mut Tree){tree.diff_children(&[self.child.as_widget()]);}
    fn size(&self)->Size<Length>{Size{width:Length::Fill,height:Length::Shrink}}
    fn layout(&self,tree:&mut Tree,renderer:&Renderer,limits:&layout::Limits)->layout::Node{
        let child=self.child.as_widget().layout(&mut tree.children[0],renderer,&limits.clone().width(Length::Fill).height(Length::Shrink));
        let size=child.size();
        layout::Node::with_children(Size::new(size.width,size.height*self.fraction),vec![child])
    }
    fn operate(&self,tree:&mut Tree,layout:Layout<'_>,renderer:&Renderer,operation:&mut dyn widget::Operation){
        if self.interactive && layout.bounds().height>0.0 {
            self.child.as_widget().operate(&mut tree.children[0],layout.children().next().unwrap(),renderer,operation);
        }
    }
    fn draw(&self,tree:&Tree,renderer:&mut Renderer,theme:&Theme,style:&renderer::Style,layout:Layout<'_>,cursor:mouse::Cursor,viewport:&Rectangle){
        let Some(clip)=layout.bounds().intersection(viewport).filter(|r|r.height>0.0&&r.width>0.0)else{return;};
        let child_cursor=if self.interactive&&cursor.is_over(clip){cursor}else{mouse::Cursor::Unavailable};
        renderer.with_layer(clip,|renderer|self.child.as_widget().draw(&tree.children[0],renderer,theme,style,layout.children().next().unwrap(),child_cursor,&clip));
    }
    fn mouse_interaction(&self,tree:&Tree,layout:Layout<'_>,cursor:mouse::Cursor,viewport:&Rectangle,renderer:&Renderer)->mouse::Interaction{
        if self.interactive {
            if let Some(clip)=layout.bounds().intersection(viewport).filter(|clip|cursor.is_over(*clip)){
                return self.child.as_widget().mouse_interaction(&tree.children[0],layout.children().next().unwrap(),cursor,&clip,renderer);
            }
        }
        mouse::Interaction::None
    }
    fn on_event(&mut self,tree:&mut Tree,event:Event,layout:Layout<'_>,cursor:mouse::Cursor,renderer:&Renderer,clipboard:&mut dyn Clipboard,shell:&mut Shell<'_,Message>,viewport:&Rectangle)->event::Status{
        let clip=layout.bounds().intersection(viewport).filter(|r|r.width>0.0&&r.height>0.0);
        let child_cursor=if self.interactive&&clip.is_some_and(|clip|cursor.is_over(clip)){cursor}else{mouse::Cursor::Unavailable};
        let child_viewport=clip.unwrap_or(Rectangle::with_size(Size::ZERO));
        // Even when clipped, release/leave events clear the original button
        // and hover state. No hidden row can acquire a pointer press.
        self.child.as_widget_mut().on_event(&mut tree.children[0],event,layout.children().next().unwrap(),child_cursor,renderer,clipboard,shell,&child_viewport)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{App,RowKind};
    use iced::widget::{button,text,Column};
    fn page(id:i64,parent:Option<i64>,folder:bool)->PageRow {
        PageRow{id,parent_id:parent,is_folder:folder,kind:if folder{RowKind::Folder}else{RowKind::Page},title:format!("Страница {id}"),headings:Vec::new(),source_marker:None,created_at:String::new()}
    }
    #[test]
    fn tree_index_and_guide_plan_match_existing_order_without_repeated_scans(){
        let pages=vec![page(1,None,true),page(2,Some(1),false),page(3,Some(1),true),page(4,Some(3),false),page(5,None,false),page(6,Some(1),false),page(7,None,true)];
        let expanded=HashSet::from([1,3]);
        let rows=visible_rows(&pages,&expanded,None);
        assert_eq!(rows.iter().map(|(d,p)|(*d,p.id)).collect::<Vec<_>>(),[(0,1),(1,2),(1,3),(2,4),(1,6),(0,5),(0,7)]);
        let depths=rows.iter().map(|(d,_)|*d).collect::<Vec<_>>();
        let flags=following_siblings(&depths);
        for (i,&depth) in depths.iter().enumerate(){for level in 1..=depth{
            let original=depths[i+1..].iter().take_while(|d|**d>=level).any(|d|*d==level);
            assert_eq!(flags[i][level-1],original);
        }}
        let closed=HashSet::from([3]);
        assert_eq!(visible_rows(&pages,&closed,None).len(),3);
        assert_eq!(visible_rows(&pages,&closed,Some(1)).len(),7);
        let mut broad=vec![page(0,None,true)];
        broad.extend((1..=10000).map(|id|page(id,Some(0),false)));
        let rows=visible_rows(&broad,&HashSet::from([0]),None);
        assert_eq!(rows.len(),10001);
        let flags=following_siblings(&rows.iter().map(|(d,_)|*d).collect::<Vec<_>>());
        assert_eq!(flags[1],vec![true]);assert_eq!(flags[10000],vec![false]);
    }
    #[test]
    fn folder_motion_reverses_without_jumps_and_pauses_while_pointer_held(){
        let start=Instant::now();
        let mut motion=Motion::start(1,true,None,start);
        assert_eq!(motion.fraction(),0.0);
        assert!(!motion.tick(start+Duration::from_millis(85)));
        assert!((motion.fraction()-0.5).abs()<0.001);
        motion.pause();assert!(!motion.tick(start+Duration::from_secs(2)));
        assert!((motion.fraction()-0.5).abs()<0.001);
        motion.resume(start+Duration::from_secs(2));
        let mut motion=Motion::start(1,false,Some(motion),start+Duration::from_secs(2));
        assert!((motion.fraction()-0.5).abs()<0.001);
        assert!(motion.tick(start+Duration::from_secs(3)));
        assert_eq!(motion.fraction(),0.0);
    }
    fn renderer()->Renderer{Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)))}
    fn dispatch(widget:&mut Element<'_,Message>,tree:&mut Tree,node:&layout::Node,renderer:&Renderer,size:Size,pos:Point)->Vec<Message>{
        let mut messages=Vec::new();let mut clipboard=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
        for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
            widget.as_widget_mut().on_event(tree,Event::Mouse(event),Layout::new(node),mouse::Cursor::Available(pos),renderer,&mut clipboard,&mut shell,&Rectangle::with_size(size));
        }
        drop(shell);messages
    }
    #[test]
    fn actual_reveal_widget_only_visible_open_rows_accept_clicks_or_drag_start(){
        let renderer=renderer();let size=Size::new(200.,120.);
        for interactive in [true,false]{
            let mut branch=Column::new().width(Length::Fill);
            for id in 1..=3{
                branch=branch.push(page_row(button(text(format!("Страница {id}"))).width(Length::Fill).height(Length::Fixed(TREE_ROW_H)).on_press(Message::TreeSelect(id)).into(),id,Some((format!("writerworld-page://{id}"),format!("Страница {id}")))));
            }
            let mut widget=reveal(branch.into(),1.0/3.0,interactive);let mut tree=Tree::new(widget.as_widget());
            let node=widget.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(Size::ZERO,size));
            assert!((node.size().height-TREE_ROW_H).abs()<0.01);
            assert!((node.children()[0].size().height-3.0*TREE_ROW_H).abs()<0.01);
            let visible=dispatch(&mut widget,&mut tree,&node,&renderer,size,Point::new(30.,10.));
            assert_eq!(visible.iter().any(|m|matches!(m,Message::TreeSelect(1))),interactive);
            assert_eq!(visible.iter().any(|m|matches!(m,Message::TreePress(1,_))),interactive);
            let hidden=dispatch(&mut widget,&mut tree,&node,&renderer,size,Point::new(30.,TREE_ROW_H+10.));
            assert!(!hidden.iter().any(|m|matches!(m,Message::TreeSelect(_)|Message::TreePress(..))));
        }
    }
    struct ContentHeight(Option<f32>);
    impl widget::Operation for ContentHeight{
        fn container(&mut self,_:Option<&widget::Id>,_:Rectangle,children:&mut dyn FnMut(&mut dyn widget::Operation)){children(self)}
        fn scrollable(&mut self,_:&mut dyn widget::operation::Scrollable,_:Option<&widget::Id>,_:Rectangle,content:Rectangle,_:iced::Vector){self.0=Some(content.height)}
    }
    fn actual_sidebar_height(app:&App)->f32{
        let view=app.sidebar_inner(false);let mut tree=Tree::new(view.as_widget());let renderer=renderer();
        let size=Size::new(250.,600.);let node=view.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(size,size));
        let mut op=ContentHeight(None);view.as_widget().operate(&mut tree,Layout::new(&node),&renderer,&mut op);
        op.0.unwrap()
    }
    #[test]
    fn app_real_sidebar_animates_height_and_leaves_logical_tree_immediately_correct(){
        let(mut app,_)=App::new();
        let main=app.main_window_opening.unwrap();
        let _=app.update(Message::MainWindowOpened(main));
        app.pages=vec![page(1,None,true),page(2,Some(1),false),page(3,Some(1),false),page(4,None,false)];
        // Scrollable content height is floored at viewport height. Fill the tree
        // beyond that floor so this measures real revealing row geometry.
        app.pages.extend((1000..1030).map(|id|page(id,None,false)));
        let collapsed=actual_sidebar_height(&app); assert!(collapsed>600.0);
        let _=app.update(Message::TreeSelect(1));assert!(app.expanded.contains(&1));
        assert_eq!(app.sidebar_rows().len(),34);
        let start=app.tree_motion.as_ref().unwrap().last_tick;
        let initial=actual_sidebar_height(&app);assert!((initial-collapsed).abs()<0.01);
        let _=app.update(Message::TreeMotionTick(start+Duration::from_millis(85)));
        let half=actual_sidebar_height(&app);
        assert!((half-collapsed-TREE_ROW_H).abs()<0.1);
        let _=app.update(Message::PointerDown);
        let _=app.update(Message::TreeMotionTick(start+Duration::from_secs(2)));
        assert!((actual_sidebar_height(&app)-half).abs()<0.01);
        let _=app.update(Message::SplitEnd(main));
        let resumed=app.tree_motion.as_ref().unwrap().last_tick;
        let _=app.update(Message::TreeMotionTick(resumed+Duration::from_secs(1)));
        assert!(app.tree_motion.is_none());
        let fully=actual_sidebar_height(&app);assert!((fully-collapsed-2.0*TREE_ROW_H).abs()<0.1);
        let _=app.update(Message::TreeSelect(1));assert!(!app.expanded.contains(&1));
        assert_eq!(app.sidebar_rows().len(),32);
        let start=app.tree_motion.as_ref().unwrap().last_tick;
        assert!((actual_sidebar_height(&app)-fully).abs()<0.01);
        let _=app.update(Message::TreeMotionTick(start+Duration::from_millis(85)));
        assert!((actual_sidebar_height(&app)-half).abs()<0.1);
        let _=app.update(Message::TreeMotionTick(start+Duration::from_secs(1)));
        assert!(app.tree_motion.is_none());
        assert!((actual_sidebar_height(&app)-collapsed).abs()<0.01);
        let _=app.update(Message::TreeSelect(1));assert!(app.tree_motion.is_some());
        let _=app.update(Message::SearchInput("Страница 2".into()));
        assert!(app.tree_motion.is_none());assert_eq!(app.sidebar_rows().len(),1);
    }
}
