//! Optional, passive mascot decoration. Independent local main-window
//! pointer samples never feed the editor's pointer or drag state.
use super::{Message,MENU_BAR_H};
use iced::{Element,Point,Rectangle,Size,Length,Renderer,Theme,Event,mouse,event,window,Vector};
use iced::advanced::{Widget,Layout,Clipboard,Shell,layout,renderer,widget::{self,Tree},image};
use std::time::{Duration,Instant};
const SIDE:f32=56.;
const SLEEP_AFTER:Duration=Duration::from_secs(8);
const RUN_FRAME:Duration=Duration::from_millis(95);
#[derive(Copy,Clone,Debug,PartialEq,Eq)]
pub(super) enum Pose{Idle{left:bool},Run{frame:usize,left:bool},Sleep{left:bool}}
#[derive(Default,Debug)]
pub(super) struct Motion{cursor:Option<Point>,pos:Option<Point>,target:Option<Point>,tick:Option<Instant>,last_activity:Option<Instant>,run_elapsed:Duration,left:bool,sleeping:bool}
impl Motion {
    pub fn hide(&mut self){*self=Self::default();}
    pub fn moving(&self)->bool{self.pos.zip(self.target).is_some_and(|(p,t)|(p.x-t.x).hypot(p.y-t.y)>0.7)}
    /// Idle checks cost two ticks a second and stop entirely once asleep.
    pub fn tick_interval(&self)->Option<Duration>{
        if self.moving(){Some(Duration::from_millis(33))}
        else if self.cursor.is_some()&&!self.sleeping{Some(Duration::from_millis(500))}
        else{None}
    }
    pub fn pose(&self)->Pose{
        if self.moving(){Pose::Run{frame:(self.run_elapsed.as_millis()/RUN_FRAME.as_millis()) as usize%4,left:self.left}}
        else if self.sleeping{Pose::Sleep{left:self.left}}
        else{Pose::Idle{left:self.left}}
    }
    pub fn cursor(&mut self,p:Option<Point>,size:Size,now:Instant){
        let Some(p)=p.filter(|p|p.x.is_finite()&&p.y.is_finite()&&p.x>=0.&&p.y>=0.&&p.x<size.width&&p.y<size.height&&size.width>=SIDE+16.&&size.height>=MENU_BAR_H+SIDE+16.) else{self.hide();return;};
        let was_moving=self.moving();
        if self.cursor!=Some(p){self.last_activity=Some(now);self.sleeping=false;}
        self.cursor=Some(p);
        let right=p.x+84.+SIDE/2.<=size.width-8.;
        let x=(p.x+if right{84.}else{-84.}-SIDE/2.).clamp(8.,size.width-SIDE-8.);
        let y=(p.y+10.).clamp(MENU_BAR_H+8.,size.height-SIDE-8.);
        let target=Point::new(x,y);self.target=Some(target);
        if let Some(pos)=self.pos{if (target.x-pos.x).abs()>0.7{self.left=target.x<pos.x;}}
        else{self.pos=Some(target);self.left=p.x<target.x;}
        if !was_moving&&self.moving(){self.tick=Some(now);self.run_elapsed=Duration::ZERO;}
        if !self.moving(){self.pos=Some(target);self.run_elapsed=Duration::ZERO;self.tick=None;}
    }
    pub fn advance(&mut self,now:Instant){
        let Some((p,t))=self.pos.zip(self.target)else{return;};
        if !self.moving(){
            self.pos=Some(t);self.run_elapsed=Duration::ZERO;self.tick=None;
            if self.last_activity.is_some_and(|last|now.saturating_duration_since(last)>=SLEEP_AFTER){self.sleeping=true;}
            return;
        }
        let Some(dt)=self.tick.and_then(|last|now.checked_duration_since(last))else{return;};self.tick=Some(now);
        let dt=dt.min(Duration::from_millis(100));let seconds=dt.as_secs_f32();let alpha=1.-(-seconds*12.).exp();
        self.pos=Some(Point::new(p.x+(t.x-p.x)*alpha,p.y+(t.y-p.y)*alpha));
        self.run_elapsed+=dt;
        if self.run_elapsed>=RUN_FRAME*4{self.run_elapsed-=RUN_FRAME*4;}
        if !self.moving(){self.pos=Some(t);self.run_elapsed=Duration::ZERO;self.tick=None;}
    }
    pub fn bounds(&self)->Option<Rectangle>{
        let (p,_)=self.pos.zip(self.target)?;let c=self.cursor?;
        let b=Rectangle::new(p,Size::new(SIDE,SIDE));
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
// Dedicated transparent PNG sprites use a shared canvas and baseline. About
// continues using the original portrait (art()), so changing animation frames
// cannot alter that panel. Both directions are pre-mirrored PNGs.
thread_local!{
    static RUN_RIGHT:[image::Handle;4]=[
        image::Handle::from_bytes(&include_bytes!("../assets/mascot/run-r-0.png")[..]),
        image::Handle::from_bytes(&include_bytes!("../assets/mascot/run-r-1.png")[..]),
        image::Handle::from_bytes(&include_bytes!("../assets/mascot/run-r-2.png")[..]),
        image::Handle::from_bytes(&include_bytes!("../assets/mascot/run-r-3.png")[..])];
    static RUN_LEFT:[image::Handle;4]=[
        image::Handle::from_bytes(&include_bytes!("../assets/mascot/run-l-0.png")[..]),
        image::Handle::from_bytes(&include_bytes!("../assets/mascot/run-l-1.png")[..]),
        image::Handle::from_bytes(&include_bytes!("../assets/mascot/run-l-2.png")[..]),
        image::Handle::from_bytes(&include_bytes!("../assets/mascot/run-l-3.png")[..])];
    static IDLE:[image::Handle;2]=[
        image::Handle::from_bytes(&include_bytes!("../assets/mascot/idle-r.png")[..]),
        image::Handle::from_bytes(&include_bytes!("../assets/mascot/idle-l.png")[..])];
    static SLEEP:[image::Handle;2]=[
        image::Handle::from_bytes(&include_bytes!("../assets/mascot/sleep-r.png")[..]),
        image::Handle::from_bytes(&include_bytes!("../assets/mascot/sleep-l.png")[..])];
}
fn sprite(pose:Pose)->image::Handle{match pose{
    Pose::Run{frame,left:false}=>RUN_RIGHT.with(|f|f[frame].clone()),
    Pose::Run{frame,left:true}=>RUN_LEFT.with(|f|f[frame].clone()),
    Pose::Idle{left}=>IDLE.with(|f|f[usize::from(left)].clone()),
    Pose::Sleep{left}=>SLEEP.with(|f|f[usize::from(left)].clone()),
}}
pub(super) fn decorate<'a>(child:Element<'a,Message>,bounds:Option<Rectangle>,pose:Pose)->Element<'a,Message>{
    if let Some(bounds)=bounds{Element::new(Decoration{child,bounds,pose})}else{child}
}
struct Decoration<'a>{child:Element<'a,Message>,bounds:Rectangle,pose:Pose}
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
        r.with_layer(b,|r|r.draw_image(image::Image::new(sprite(self.pose)),b));
    }
}

#[cfg(test)]
mod motion_tests {
    use super::*;
    #[test]
    fn sprite_cycle_wakes_and_sleeps_without_idle_ticks(){
        let t=Instant::now();let size=Size::new(1500.,800.);let mut m=Motion::default();
        assert_eq!(m.tick_interval(),None);
        m.cursor(Some(Point::new(150.,300.)),size,t);assert!(matches!(m.pose(),Pose::Idle{..}));assert_eq!(m.tick_interval(),Some(Duration::from_millis(500)));
        m.cursor(Some(Point::new(950.,420.)),size,t);assert_eq!(m.pose(),Pose::Run{frame:0,left:false});assert_eq!(m.tick_interval(),Some(Duration::from_millis(33)));
        m.advance(t+RUN_FRAME);assert_eq!(m.pose(),Pose::Run{frame:1,left:false});
        m.advance(t+RUN_FRAME*2);assert_eq!(m.pose(),Pose::Run{frame:2,left:false});
        for i in 3..30{m.advance(t+RUN_FRAME*i);}
        assert!(!m.moving());assert!(matches!(m.pose(),Pose::Idle{..}));
        m.cursor(Some(Point::new(950.,420.)),size,t+Duration::from_secs(7)); // duplicates do not reset inactivity
        m.advance(t+SLEEP_AFTER);assert!(matches!(m.pose(),Pose::Sleep{..}));assert_eq!(m.tick_interval(),None);
        m.cursor(Some(Point::new(250.,350.)),size,t+SLEEP_AFTER+Duration::from_secs(1));assert_eq!(m.pose(),Pose::Run{frame:0,left:true});
        m.hide();assert!(m.bounds().is_none());assert_eq!(m.tick_interval(),None);
    }
}
