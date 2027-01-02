//! Short paint-only transitions. Layout and logical/input state never wait.
use super::*;
use iced::advanced::{layout,renderer,widget::{self,Tree},Clipboard,Layout,Shell,Widget,Renderer as _};
use iced::{event,mouse,Event,Length,Rectangle,Size,Vector};

const DURATION:Duration=Duration::from_millis(145);
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Quick { Export,TextColor,Accent,MapColor,Ink,Font }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum RevealEdge{Top,Bottom,Left,Right}
impl RevealEdge{
    fn opposite(self)->Self{match self{Self::Top=>Self::Bottom,Self::Bottom=>Self::Top,Self::Left=>Self::Right,Self::Right=>Self::Left}}
}
pub(super) fn reveal_rect(bounds:Rectangle,fraction:f32,edge:RevealEdge)->Rectangle{
    let f=fraction.clamp(0.,1.);
    match edge{
        RevealEdge::Top=>Rectangle::new(iced::Point::new(bounds.x,bounds.y),Size::new(bounds.width,bounds.height*f)),
        RevealEdge::Bottom=>Rectangle::new(iced::Point::new(bounds.x,bounds.y+bounds.height*(1.-f)),Size::new(bounds.width,bounds.height*f)),
        RevealEdge::Left=>Rectangle::new(iced::Point::new(bounds.x,bounds.y),Size::new(bounds.width*f,bounds.height)),
        RevealEdge::Right=>Rectangle::new(iced::Point::new(bounds.x+bounds.width*(1.-f),bounds.y),Size::new(bounds.width*f,bounds.height)),
    }
}
#[derive(Clone,Copy,Debug)]
pub(super) struct Paint{pub fraction:f32,pub interactive:bool}
impl Paint{
    pub const FULL:Self=Self{fraction:1.,interactive:true};
    pub fn clip_from(self,bounds:Rectangle,edge:RevealEdge)->Rectangle{
        // During opening the controls are faintly previewed in their final
        // locations so every visible target responds immediately. Closing
        // is an inert, geometrically retracting ghost.
        reveal_rect(bounds,if self.interactive{1.}else{self.fraction},edge)
    }
    pub fn clip(self,bounds:Rectangle,up:bool)->Rectangle{self.clip_from(bounds,if up{RevealEdge::Bottom}else{RevealEdge::Top})}
    pub fn veil_from(self,r:&mut Renderer,bounds:Rectangle,viewport:&Rectangle,edge:RevealEdge){
        if !self.interactive{return;}
        let f=self.fraction.clamp(0.,1.);
        if f>=1.{return;}
        // Reveal the fully painted panel from its real anchored edge.
        // Leave an intentionally faint, still-interactive preview ahead of
        // the moving edge, rather than a static whole-panel 22% tint.
        let alpha=0.76*(1.-0.35*f);
        if let Some(clip)=reveal_rect(bounds,1.-f,edge.opposite()).intersection(viewport){
            if clip.width<=0.||clip.height<=0.{return;}
            let color=iced::Color{a:alpha,..super::pal_panel()};
            r.with_layer(clip,|r|r.fill_quad(renderer::Quad{bounds:clip,..Default::default()},Background::Color(color)));
        }
    }
}
#[derive(Clone,Copy)]
struct Motion {start:Instant,opening:bool,fraction:f32}
impl Motion{
    fn new(opening:bool)->Self{Self{start:Instant::now(),opening,fraction:if opening{0.}else{1.}}}
    fn tick(&mut self,now:Instant)->bool{
        let t=(now.saturating_duration_since(self.start).as_secs_f32()/DURATION.as_secs_f32()).clamp(0.,1.);
        let eased=t*t*(3.-2.*t);self.fraction=if self.opening{eased}else{1.-eased};t>=1.
    }
    fn paint(self)->Paint{Paint{fraction:self.fraction,interactive:self.opening}}
}
pub(super) struct ContextPaint{pub entries:Vec<(String,Message)>,pub pos:(f32,f32),motion:Motion}
#[derive(Default)]
pub(super) struct State{
    context:Option<ContextPaint>,menu:Option<(Menu,Motion)>,quick:Option<(Quick,Motion)>,
    guide:Option<Motion>,cable:Option<(BoardCableMenu,Motion)>,tabs:Option<((f32,(f32,f32)),Motion)>,
}
impl State{
    pub fn active(&self)->bool{self.guide.is_some()||self.context.is_some()||self.menu.is_some()||self.quick.is_some()||self.cable.is_some()||self.tabs.is_some()}
    pub fn tick(&mut self,now:Instant){
        if self.guide.as_mut().is_some_and(|x|x.tick(now)){self.guide=None;}
        if self.context.as_mut().is_some_and(|x|x.motion.tick(now)){self.context=None;}
        if self.menu.as_mut().is_some_and(|x|x.1.tick(now)){self.menu=None;}
        if self.quick.as_mut().is_some_and(|x|x.1.tick(now)){self.quick=None;}
        if self.cable.as_mut().is_some_and(|x|x.1.tick(now)){self.cable=None;}
        if self.tabs.as_mut().is_some_and(|x|x.1.tick(now)){self.tabs=None;}
    }
    pub fn context_paint(&self,live:bool)->Paint{self.context.as_ref().map(|m|m.motion.paint()).filter(|p|p.interactive==live).unwrap_or(Paint::FULL)}
    pub fn closing_context(&self)->Option<&ContextPaint>{self.context.as_ref().filter(|x|!x.motion.opening)}
    pub fn menu_paint(&self,menu:Menu,live:bool)->Paint{self.menu.filter(|(m,t)|*m==menu&&t.opening==live).map(|(_,m)|m.paint()).unwrap_or(Paint::FULL)}
    pub fn closing_menu(&self)->Option<Menu>{self.menu.filter(|(_,t)|!t.opening).map(|(m,_)|m)}
    pub fn closing_cable(&self)->Option<BoardCableMenu>{self.cable.filter(|(_,t)|!t.opening).map(|(m,_)|m)}
    pub fn cable_paint(&self,live:bool)->Paint{self.cable.filter(|(_,t)|t.opening==live).map(|(_,m)|m.paint()).unwrap_or(Paint::FULL)}
    pub fn closing_tabs(&self)->Option<(f32,(f32,f32))>{self.tabs.filter(|(_,t)|!t.opening).map(|(m,_)|m)}
    pub fn tabs_paint(&self,live:bool)->Paint{self.tabs.filter(|(_,t)|t.opening==live).map(|(_,m)|m.paint()).unwrap_or(Paint::FULL)}
    pub fn guide_paint(&self,live:bool)->Option<Paint>{
        self.guide.filter(|m|m.opening==live).map(|m|m.paint()).or_else(||live.then_some(Paint::FULL))
    }
    pub fn quick_paint(&self,kind:Quick,live:bool)->Option<Paint>{
        if let Some((q,m))=self.quick.filter(|(q,m)|*q==kind&&m.opening==live){let _=q;return Some(m.paint());}
        live.then_some(Paint::FULL)
    }
}
impl App{
    pub(super) fn quick_kind(&self)->Option<Quick>{
        if self.menu_open==Some(Menu::Export){Some(Quick::Export)}
        else if self.color_window&&self.color_accent&&self.menu_open==Some(Menu::View){Some(Quick::Accent)}
        else if self.map_view&&self.color_window&&self.map_studio.brush_palette_open{Some(Quick::MapColor)}
        else if self.active_tab()==TabKind::Editor&&self.color_window&&!self.color_accent&&!self.map_studio.brush_palette_open{Some(Quick::TextColor)}
        else if self.active_tab()==TabKind::Editor&&self.ink.panel_visible(){Some(Quick::Ink)}
        else if self.active_tab()==TabKind::Editor&&self.font_grid_open{Some(Quick::Font)}
        else{None}
    }
    pub(super) fn sync_popup_motion(&mut self,epoch:u64,old_ctx:Option<CtxMenu>,old_pos:(f32,f32),old_entries:Option<Vec<(String,Message)>>,old_menu:Option<Menu>,old_quick:Option<Quick>,old_cable:Option<BoardCableMenu>,old_tabs:Option<(f32,(f32,f32))>,old_surface:TabKind,old_file:Option<i64>,old_guide:bool){
        // A selected action may open a real floating form or switch workspace.
        // Never paint a closing transient menu over the new view/form.
        let floating=[FloatKind::Publication,FloatKind::MapRemoval,FloatKind::Shortcuts,
            FloatKind::InlineName,FloatKind::BoardRename,FloatKind::Object,FloatKind::Table,FloatKind::Link,
            FloatKind::Format,FloatKind::Creation,FloatKind::TreeDelete,FloatKind::BoardCard,FloatKind::BoardEdge,
            FloatKind::BoardDialogue,FloatKind::BoardVars,FloatKind::BoardReport].iter().any(|kind|self.float_kind_open(*kind));
        if epoch!=self.image_project_epoch || floating || self.vn_export.open() || self.manuscript_export.open() || old_surface!=self.active_tab() || old_file!=self.active_file(){
            self.popup_motion=State::default();return;
        }
        if old_ctx!=self.ctx || (self.ctx.is_some()&&old_pos!=self.ctx_pos){
            self.popup_motion.context=if self.ctx.is_some(){
                self.context_entries().map(|entries|ContextPaint{entries,pos:self.ctx_pos,motion:Motion::new(true)})
            }else{old_entries.map(|entries|ContextPaint{entries,pos:old_pos,motion:Motion::new(false)})};
        }
        let menu=self.menu_open.filter(|m|*m!=Menu::Export);
        let old_menu=old_menu.filter(|m|*m!=Menu::Export);
        if menu!=old_menu{self.popup_motion.menu=menu.map(|m|(m,Motion::new(true))).or_else(||old_menu.map(|m|(m,Motion::new(false))));}
        let guide=self.guide_visible();
        if old_guide!=guide{self.popup_motion.guide=Some(Motion::new(guide));}
        let quick=self.quick_kind();
        if quick!=old_quick{self.popup_motion.quick=quick.map(|k|(k,Motion::new(true))).or_else(||old_quick.map(|k|(k,Motion::new(false))));}
        if old_cable!=self.board_cable_menu{self.popup_motion.cable=self.board_cable_menu.map(|k|(k,Motion::new(true))).or_else(||old_cable.map(|k|(k,Motion::new(false))));}
        if old_tabs!=self.tab_overflow{self.popup_motion.tabs=self.tab_overflow.map(|k|(k,Motion::new(true))).or_else(||old_tabs.map(|k|(k,Motion::new(false))));}
        // A newly opened overlay supersedes an old closing ghost.
        if self.ctx.is_some(){if self.popup_motion.menu.is_some_and(|(_,m)|!m.opening){self.popup_motion.menu=None;}}
        if self.menu_open.is_some(){if self.popup_motion.context.as_ref().is_some_and(|m|!m.motion.opening){self.popup_motion.context=None;}}
    }
    pub(super) fn motion_dropdown<'a>(&'a self,kind:Quick,live:bool,trigger:Element<'a,Message>,body:impl FnOnce()->Element<'a,Message>,width:f32,close:Message)->Element<'a,Message>{
        let paint=self.popup_motion.quick_paint(kind,live);
        // Only drawing selectors allow a second click on the anchor to finish
        // the mode. Other selectors retain ordinary outside-click dismissal.
        let anchor_action=if live {match kind {
            Quick::Ink=>Some(ink_annotations::State::scope_action(self.ink.scope(),None,ink_annotations::Action::PanelToggle)),
            Quick::MapColor=>Some(self.map_ink_action(Message::MapBrushPalette)),
            _=>None,
        }} else {None};
        toolbar_dropdown::select_animated(trigger,paint.map(|p|(body(),p)),width,close,matches!(kind,Quick::Ink|Quick::MapColor),anchor_action)
    }
}

/// A panel with its exact normal layout and event routing; only its drawing is
/// clipped. Ghosts never capture press, release, scroll, keyboard, or overlays.
pub(super) fn panel<'a>(child:Element<'a,Message>,paint:Paint)->Element<'a,Message>{
    dock_panel(child,paint,RevealEdge::Top)
}
/// A live menu must also capture otherwise ignored keys before they reach a
/// focused text field beneath the stack. The closing ghost remains inert.
pub(super) fn dock_panel<'a>(child:Element<'a,Message>,paint:Paint,edge:RevealEdge)->Element<'a,Message>{
    Element::new(PaintPanel{child,paint,modal_keys:false,edge})
}
pub(super) fn menu_panel<'a>(child:Element<'a,Message>,paint:Paint)->Element<'a,Message>{
    Element::new(PaintPanel{child,paint,modal_keys:true,edge:RevealEdge::Top})
}
struct PaintTag;
struct PaintPanel<'a>{child:Element<'a,Message>,paint:Paint,modal_keys:bool,edge:RevealEdge}
impl Widget<Message,Theme,Renderer> for PaintPanel<'_>{
    fn tag(&self)->widget::tree::Tag{widget::tree::Tag::of::<PaintTag>()}
    fn size(&self)->Size<Length>{self.child.as_widget().size()}
    fn size_hint(&self)->Size<Length>{self.child.as_widget().size_hint()}
    fn children(&self)->Vec<Tree>{vec![Tree::new(self.child.as_widget())]}
    fn diff(&self,t:&mut Tree){t.diff_children(&[self.child.as_widget()]);}
    fn layout(&self,t:&mut Tree,r:&Renderer,l:&layout::Limits)->layout::Node{self.child.as_widget().layout(&mut t.children[0],r,l)}
    fn draw(&self,t:&Tree,r:&mut Renderer,theme:&Theme,style:&renderer::Style,l:Layout<'_>,cursor:mouse::Cursor,v:&Rectangle){
        if self.paint.interactive{
            self.child.as_widget().draw(&t.children[0],r,theme,style,l,cursor,v);
            self.paint.veil_from(r,l.bounds(),v,self.edge);
            return;
        }
        if let Some(clip)=self.paint.clip_from(l.bounds(),self.edge).intersection(v){
            let cursor=if self.paint.interactive{cursor}else{mouse::Cursor::Unavailable};
            r.with_layer(clip,|r|self.child.as_widget().draw(&t.children[0],r,theme,style,l,cursor,&clip));
        }
    }
    fn operate(&self,t:&mut Tree,l:Layout<'_>,r:&Renderer,op:&mut dyn widget::Operation){if self.paint.interactive{self.child.as_widget().operate(&mut t.children[0],l,r,op);}}
    fn on_event(&mut self,t:&mut Tree,e:Event,l:Layout<'_>,cursor:mouse::Cursor,r:&Renderer,c:&mut dyn Clipboard,s:&mut Shell<'_,Message>,v:&Rectangle)->event::Status{
        if !self.paint.interactive { return event::Status::Ignored; }
        let modal_key = self.modal_keys && matches!(&e, Event::Keyboard(
            keyboard::Event::KeyPressed{..} | keyboard::Event::KeyReleased{..}));
        let status=self.child.as_widget_mut().on_event(&mut t.children[0],e,l,cursor,r,c,s,v);
        if modal_key { event::Status::Captured } else { status }
    }
    fn mouse_interaction(&self,t:&Tree,l:Layout<'_>,cursor:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{
        if self.paint.interactive{self.child.as_widget().mouse_interaction(&t.children[0],l,cursor,v,r)}else{mouse::Interaction::None}
    }
    fn overlay<'b>(&'b mut self,t:&'b mut Tree,l:Layout<'_>,r:&Renderer,translation:Vector)->Option<iced::advanced::overlay::Element<'b,Message,Theme,Renderer>>{
        if self.paint.interactive{self.child.as_widget_mut().overlay(&mut t.children[0],l,r,translation)}else{None}
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn paint_only_panel_has_exact_geometry_instant_click_and_inert_ghost(){
        let renderer=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let size=Size::new(250.,160.);let viewport=Rectangle::with_size(size);
        let mut tree=Tree::empty();
        let mut baseline=None;
        for paint in [Paint{fraction:0.,interactive:true},Paint{fraction:0.5,interactive:true},Paint::FULL,Paint{fraction:0.5,interactive:false}]{
            let mut el=panel(iced::widget::column![text("First"),iced::widget::vertical_space().height(Length::Fixed(90.)),text_btn("Last",Message::ColorWindow(true))].width(Length::Fill).into(),paint);
            tree.diff(el.as_widget());
            let n=el.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(Size::ZERO,size));
            let l=Layout::new(&n);
            if paint.interactive{assert_eq!(paint.clip(l.bounds(),false),l.bounds());}let bounds=l.children().last().unwrap().bounds();
            if let Some(b)=baseline{assert_eq!(bounds,b);}else{baseline=Some(bounds);}
            let mut msgs=Vec::new();let mut shell=Shell::new(&mut msgs);let mut cb=iced::advanced::clipboard::Null;
            for e in [Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))] {
                el.as_widget_mut().on_event(&mut tree,e,l,mouse::Cursor::Available(bounds.center()),&renderer,&mut cb,&mut shell,&viewport);
            }
            drop(shell);
            assert_eq!(msgs.iter().any(|m|matches!(m,Message::ColorWindow(true))),paint.interactive);
        }
    }
}
