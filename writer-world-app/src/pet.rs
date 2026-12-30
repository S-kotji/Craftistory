//! Optional, passive mascot decoration. Independent local main-window
//! pointer samples never feed the editor's pointer or drag state.
use super::{Message,MENU_BAR_H};
use iced::{Element,Point,Rectangle,Size,Length,Renderer,Theme,Event,mouse,event,window,Vector};
use iced::advanced::{Widget,Layout,Clipboard,Shell,layout,renderer,widget::{self,Tree},image};
use std::time::Instant;
const SIDE:f32=56.;
#[derive(Default,Debug)]
pub(super) struct Motion{cursor:Option<Point>,pos:Option<Point>,target:Option<Point>,tick:Option<Instant>,phase:f32}
impl Motion {
    pub fn hide(&mut self){*self=Self::default();}
    pub fn moving(&self)->bool{self.pos.zip(self.target).is_some_and(|(p,t)|(p.x-t.x).hypot(p.y-t.y)>0.7)}
    pub fn cursor(&mut self,p:Option<Point>,size:Size,now:Instant){
        let Some(p)=p.filter(|p|p.x.is_finite()&&p.y.is_finite()&&p.x>=0.&&p.y>=0.&&p.x<size.width&&p.y<size.height&&size.width>=SIDE+16.&&size.height>=MENU_BAR_H+SIDE+16.) else{self.hide();return;};
        let was_moving=self.moving();self.cursor=Some(p);
        let right=p.x+84.+SIDE/2.<=size.width-8.;
        let x=(p.x+if right{84.}else{-84.}-SIDE/2.).clamp(8.,size.width-SIDE-8.);
        let y=(p.y+10.).clamp(MENU_BAR_H+8.,size.height-SIDE-8.);
        let target=Point::new(x,y);self.target=Some(target);
        if self.pos.is_none(){self.pos=Some(target);}
        if !was_moving{self.tick=Some(now);}
        if !self.moving(){self.pos=Some(target);self.phase=0.;self.tick=None;}
    }
    pub fn advance(&mut self,now:Instant){
        let Some((p,t))=self.pos.zip(self.target)else{return;};
        if !self.moving(){self.pos=Some(t);self.phase=0.;self.tick=None;return;}
        let Some(dt)=self.tick.and_then(|last|now.checked_duration_since(last))else{return;};self.tick=Some(now);
        let dt=dt.as_secs_f32().min(0.1);let alpha=1.-(-dt*12.).exp();
        self.pos=Some(Point::new(p.x+(t.x-p.x)*alpha,p.y+(t.y-p.y)*alpha));self.phase=(self.phase+dt*13.)%std::f32::consts::TAU;
        if !self.moving(){self.pos=Some(t);self.phase=0.;self.tick=None;}
    }
    pub fn bounds(&self)->Option<Rectangle>{
        let (p,t)=self.pos.zip(self.target)?;let c=self.cursor?;
        let bob=self.phase.sin()*((p.x-t.x).hypot(p.y-t.y)*0.07).min(3.);
        let b=Rectangle::new(Point::new(p.x,p.y+bob),Size::new(SIDE,SIDE));
        // Cursor jumps may land directly on the lagging sprite. Do not mask the pointer.
        let safe=Rectangle::new(Point::new(c.x-18.,c.y-18.),Size::new(36.,36.));
        b.intersection(&safe).is_none().then_some(b)
    }
}
pub(super) fn cursor_event(e:Event,_:event::Status,id:window::Id)->Option<Message>{match e{
    Event::Mouse(mouse::Event::CursorMoved{position})=>Some(Message::PetCursor(id,Some(position))),
    Event::Mouse(mouse::Event::CursorLeft)|Event::Window(window::Event::Unfocused)=>Some(Message::PetCursor(id,None)),_=>None
}}
thread_local!{static ART:image::Handle=image::Handle::from_bytes(&include_bytes!("../assets/WorldWriter-Lotus.png")[..]);}
pub(super) fn art()->image::Handle{ART.with(Clone::clone)}
pub(super) fn decorate<'a>(child:Element<'a,Message>,bounds:Option<Rectangle>)->Element<'a,Message>{
    if let Some(bounds)=bounds{Element::new(Decoration{child,bounds})}else{child}
}
struct Decoration<'a>{child:Element<'a,Message>,bounds:Rectangle}
impl Widget<Message,Theme,Renderer> for Decoration<'_>{
    fn tag(&self)->widget::tree::Tag{self.child.as_widget().tag()}
    fn state(&self)->widget::tree::State{self.child.as_widget().state()}
    fn children(&self)->Vec<Tree>{self.child.as_widget().children()}
    fn diff(&self,t:&mut Tree){self.child.as_widget().diff(t)}
    fn size(&self)->Size<Length>{self.child.as_widget().size()}
    fn size_hint(&self)->Size<Length>{self.child.as_widget().size_hint()}
    fn layout(&self,t:&mut Tree,r:&Renderer,l:&layout::Limits)->layout::Node{self.child.as_widget().layout(t,r,l)}
    fn operate(&self,t:&mut Tree,l:Layout<'_>,r:&Renderer,o:&mut dyn widget::Operation){self.child.as_widget().operate(t,l,r,o)}
    fn on_event(&mut self,t:&mut Tree,e:Event,l:Layout<'_>,c:mouse::Cursor,r:&Renderer,cb:&mut dyn Clipboard,s:&mut Shell<'_,Message>,v:&Rectangle)->event::Status{self.child.as_widget_mut().on_event(t,e,l,c,r,cb,s,v)}
    fn mouse_interaction(&self,t:&Tree,l:Layout<'_>,c:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{self.child.as_widget().mouse_interaction(t,l,c,v,r)}
    fn overlay<'a>(&'a mut self,t:&'a mut Tree,l:Layout<'_>,r:&Renderer,v:Vector)->Option<iced::advanced::overlay::Element<'a,Message,Theme,Renderer>>{self.child.as_widget_mut().overlay(t,l,r,v)}
    fn draw(&self,t:&Tree,r:&mut Renderer,th:&Theme,s:&renderer::Style,l:Layout<'_>,c:mouse::Cursor,v:&Rectangle){
        self.child.as_widget().draw(t,r,th,s,l,c,v);
        let b=self.bounds;let Some(clip)=l.bounds().intersection(v)else{return;};
        if b.x<clip.x||b.y<clip.y||b.x+b.width>clip.x+clip.width||b.y+b.height>clip.y+clip.height{return;}
        if c.position().is_some_and(|p|b.intersection(&Rectangle::new(Point::new(p.x-18.,p.y-18.),Size::new(36.,36.))).is_some()){return;}
        use iced::advanced::{image::Renderer as _,Renderer as _};
        r.with_layer(b,|r|r.draw_image(image::Image::new(art()),b));
    }
}
