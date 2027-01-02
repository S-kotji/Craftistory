//! Iced tooltip state may retain the last hover when a foreground float
//! captures the next pointer event. Gate its paint by the *current* cursor;
//! suppress background overlays entirely behind an actual modal backdrop.
use super::Message;
use iced::{event, mouse, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};
use iced::advanced::{layout, overlay, renderer, widget::{self, Tree}, Clipboard, Layout, Shell, Widget};

pub(super) struct Guard<'a> {
    child: Element<'a, Message>,
    suppress: bool,
}
impl<'a> Guard<'a> {
    pub(super) fn tooltip(child: impl Into<Element<'a,Message>>) -> Self {
        Self { child: child.into(), suppress:false }
    }
    pub(super) fn suppress(child: Element<'a,Message>) -> Element<'a,Message> {
        Self { child, suppress:true }.into()
    }
}
impl<'a> From<Guard<'a>> for Element<'a,Message> {
    fn from(guard:Guard<'a>)->Self { Element::new(guard) }
}
impl Widget<Message, Theme, Renderer> for Guard<'_> {
    fn tag(&self)->widget::tree::Tag { self.child.as_widget().tag() }
    fn state(&self)->widget::tree::State { self.child.as_widget().state() }
    fn children(&self)->Vec<Tree> { self.child.as_widget().children() }
    fn diff(&self,tree:&mut Tree) { self.child.as_widget().diff(tree) }
    fn size(&self)->Size<Length> { self.child.as_widget().size() }
    fn size_hint(&self)->Size<Length>{self.child.as_widget().size_hint()}
    fn layout(&self,tree:&mut Tree,renderer:&Renderer,limits:&layout::Limits)->layout::Node {
        self.child.as_widget().layout(tree,renderer,limits)
    }
    fn operate(&self,tree:&mut Tree,layout:Layout<'_>,renderer:&Renderer,op:&mut dyn widget::Operation) {
        self.child.as_widget().operate(tree,layout,renderer,op)
    }
    fn draw(&self,tree:&Tree,r:&mut Renderer,t:&Theme,s:&renderer::Style,l:Layout<'_>,c:mouse::Cursor,v:&Rectangle) {
        self.child.as_widget().draw(tree,r,t,s,l,c,v)
    }
    fn on_event(&mut self,tree:&mut Tree,e:Event,l:Layout<'_>,c:mouse::Cursor,r:&Renderer,cb:&mut dyn Clipboard,sh:&mut Shell<'_,Message>,v:&Rectangle)->event::Status {
        self.child.as_widget_mut().on_event(tree,e,l,c,r,cb,sh,v)
    }
    fn mouse_interaction(&self,tree:&Tree,l:Layout<'_>,c:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{
        self.child.as_widget().mouse_interaction(tree,l,c,v,r)
    }
    fn overlay<'b>(&'b mut self,tree:&'b mut Tree,l:Layout<'_>,r:&Renderer,translation:Vector)->Option<overlay::Element<'b,Message,Theme,Renderer>>{
        if self.suppress { return None }
        let bounds=l.bounds()+translation;
        self.child.as_widget_mut().overlay(tree,l,r,translation).map(|child|overlay::Element::new(Box::new(LiveTooltip{child,bounds})))
    }
}
struct LiveTooltip<'a> {child:overlay::Element<'a,Message,Theme,Renderer>,bounds:Rectangle}
impl overlay::Overlay<Message,Theme,Renderer> for LiveTooltip<'_>{
    fn layout(&mut self,r:&Renderer,bounds:Size)->layout::Node{self.child.layout(r,bounds)}
    fn draw(&self,r:&mut Renderer,t:&Theme,s:&renderer::Style,l:Layout<'_>,c:mouse::Cursor){
        if c.is_over(self.bounds){self.child.draw(r,t,s,l,c)}
    }
    fn operate(&mut self,l:Layout<'_>,r:&Renderer,op:&mut dyn widget::Operation){self.child.operate(l,r,op)}
    fn on_event(&mut self,e:Event,l:Layout<'_>,c:mouse::Cursor,r:&Renderer,cb:&mut dyn Clipboard,sh:&mut Shell<'_,Message>)->event::Status{
        if c.is_over(self.bounds){self.child.on_event(e,l,c,r,cb,sh)}else{event::Status::Ignored}
    }
    fn mouse_interaction(&self,l:Layout<'_>,c:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{
        if c.is_over(self.bounds){self.child.mouse_interaction(l,c,v,r)}else{mouse::Interaction::None}
    }
    fn is_over(&self,l:Layout<'_>,r:&Renderer,p:Point)->bool{self.bounds.contains(p)&&self.child.is_over(l,r,p)}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tip,tooltip};
    use iced_tiny_skia::graphics::text::Text as RenderedText;
    #[test]
    fn actual_tooltip_paints_only_under_live_cursor_and_not_behind_modal() {
        let size=Size::new(500.,300.);
        let at=Point::new(10.,10.);
        let available=mouse::Cursor::Available(at);
        let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let build=||->Element<'static,Message>{
            tip(iced::widget::button("Live").width(Length::Fixed(80.)).height(Length::Fixed(28.)).on_press(Message::Noop),
                "LIVE TOOLTIP",tooltip::Position::Bottom).into()
        };
        let mut el=build();let mut tree=Tree::new(el.as_widget());
        let node=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(Size::ZERO,size));
        let l=Layout::new(&node);let mut out=vec![];let mut sh=Shell::new(&mut out);let mut cb=iced::advanced::clipboard::Null;
        el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::CursorMoved{position:at}),l,available,&r,&mut cb,&mut sh,&Rectangle::with_size(size));
        let theme=Theme::Light;let st=renderer::Style{text_color:iced::Color::BLACK};
        let count=|r:&mut Renderer|->usize{
            let Renderer::Secondary(skia)=r else{panic!()};
            skia.layers().iter().flat_map(|l|l.text.iter()).flat_map(|t|t.as_slice()).filter(|t|match t{
                RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().any(|line|line.text()=="LIVE TOOLTIP")).unwrap_or(false),
                RenderedText::Cached{content,..}=>content=="LIVE TOOLTIP",_=>false}).count()
        };
        let mut overlay=el.as_widget_mut().overlay(&mut tree,l,&r,Vector::ZERO).expect("actual pointer creates tooltip");
        let o=overlay.layout(&r,size);
        overlay.draw(&mut r,&theme,&st,Layout::new(&o),available);
        assert!(count(&mut r)>0,"live tool hint should appear");
        let before=count(&mut r);
        overlay.draw(&mut r,&theme,&st,Layout::new(&o),mouse::Cursor::Available(Point::new(400.,200.)));
        overlay.draw(&mut r,&theme,&st,Layout::new(&o),mouse::Cursor::Unavailable);
        assert_eq!(count(&mut r),before,"stale hover cannot paint after cursor moves");
        drop(overlay);
        let mut modal=Guard::suppress(build());tree.diff(modal.as_widget());
        assert!(modal.as_widget_mut().overlay(&mut tree,l,&r,Vector::ZERO).is_none(),"modal blocks background overlay even with retained hover");
        let mut current=build();tree.diff(current.as_widget());
        assert!(current.as_widget_mut().overlay(&mut tree,l,&r,Vector::ZERO).is_some(),"foreground or nonmodal live hover remains intact");
    }
}
