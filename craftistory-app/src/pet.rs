//! Optional, passive mascot decoration. Independent local main-window
//! pointer samples never feed the editor's pointer or drag state.
use super::{Message,MENU_BAR_H};
use iced::{Element,Point,Rectangle,Size,Length,Renderer,Theme,Event,mouse,event,window,Vector};
use iced::advanced::{Widget,Layout,Clipboard,Shell,layout,renderer,widget::{self,Tree},image};
use std::time::{Duration,Instant};
const SIDE:f32=56.;
const EDGE:f32=8.;
const SLEEP_AFTER:Duration=Duration::from_secs(8);
const RUN_FRAME:Duration=Duration::from_millis(95);
const MOVE_FRAME:Duration=Duration::from_millis(33);
const STAND_OFF:f32=112.;
const TOO_NEAR:f32=72.;
const TOO_FAR:f32=156.;
const MAX_SPEED:f32=560.;
const BRAKE_ACCEL:f32=1700.;
#[derive(Copy,Clone,Debug,PartialEq,Eq)]
pub(super) enum Pose{Idle{left:bool},Run{frame:usize,left:bool},Sleep{left:bool}}
/// The already-built main widget owns passive motion through an interior
/// mutable cell. Pointer and redraw events never publish app messages or
/// invalidate the widget tree/layout. Disabling the feature clears the cell;
/// modal/drag suspension retains the pet's independent location.
#[derive(Default,Debug)]
pub(super) struct Motion(std::cell::RefCell<State>);
#[derive(Default,Debug)]
struct State{cursor:Option<Point>,pos:Option<Point>,target:Option<Point>,tick:Option<Instant>,last_activity:Option<Instant>,run_elapsed:Duration,left:bool,sleeping:bool,speed:f32}
impl Motion {
    pub fn hide(&self){*self.0.borrow_mut()=State::default();}
    pub fn suspend(&self){self.0.borrow_mut().suspend();}
    pub fn resize(&self,size:Size){self.0.borrow_mut().resize(size);}
    pub fn bounds(&self)->Option<Rectangle>{self.0.borrow().bounds()}
    pub fn pose(&self)->Pose{self.0.borrow().pose()}
    #[cfg(test)] pub fn moving(&self)->bool{self.0.borrow().moving()}
    #[cfg(test)] fn deadline(&self,now:Instant)->Option<Instant>{self.0.borrow().deadline(now)}
    #[cfg(test)] fn cursor(&self,p:Option<Point>,size:Size,now:Instant){self.0.borrow_mut().cursor(p,size,now);}
    #[cfg(test)] fn advance(&self,now:Instant){self.0.borrow_mut().advance(now);}
}
impl State {
    fn distance(p:Point,q:Point)->f32{(p.x-q.x).hypot(p.y-q.y)}
    fn valid(size:Size)->bool{size.width.is_finite()&&size.height.is_finite()&&size.width>=SIDE+2.*EDGE&&size.height>=MENU_BAR_H+SIDE+2.*EDGE}
    fn clamped(p:Point,size:Size)->Point{
        let margin=SIDE/2.+EDGE;
        Point::new(p.x.clamp(margin,size.width-margin),p.y.clamp(MENU_BAR_H+margin,size.height-margin))
    }
    fn moving(&self)->bool{self.pos.zip(self.target).is_some_and(|(p,t)|Self::distance(p,t)>0.7)}
    fn pose(&self)->Pose{
        if self.moving(){Pose::Run{frame:(self.run_elapsed.as_millis()/RUN_FRAME.as_millis()) as usize%4,left:self.left}}
        else if self.sleeping{Pose::Sleep{left:self.left}}
        else{Pose::Idle{left:self.left}}
    }
    fn deadline(&self,now:Instant)->Option<Instant>{
        if self.moving(){Some(now+MOVE_FRAME)}
        else if !self.sleeping&&self.pos.is_some(){self.last_activity.map(|last|last+SLEEP_AFTER)}
        else{None}
    }
    fn stop(&mut self){self.target=None;self.tick=None;self.run_elapsed=Duration::ZERO;self.speed=0.;}
    fn suspend(&mut self){self.cursor=None;self.stop();}
    fn resize(&mut self,size:Size){
        if !Self::valid(size){self.suspend();return;}
        self.pos=self.pos.map(|p|Self::clamped(p,size));
        self.suspend();
    }
    /// Choose a point on the *current side of the cursor*, not a fixed
    /// cursor offset. Hysteresis leaves the pet itself stationary when the
    /// pointer wanders in its comfortable band. At a wall, try directions
    /// with sufficient room rather than swapping sides at the screen edge.
    fn follow_target(p:Point,c:Point,size:Size)->Point{
        let dx=p.x-c.x;let dy=p.y-c.y;let distance=dx.hypot(dy);
        let (ux,uy)=if distance>0.01{(dx/distance,dy/distance)}else{(if c.x<size.width/2.{1.}else{-1.},0.)};
        let first=Self::clamped(Point::new(c.x+ux*STAND_OFF,c.y+uy*STAND_OFF),size);
        if Self::distance(first,c)>=TOO_NEAR{return first;}
        // If our preferred direction runs out of viewport, select the closest
        // feasible candidate to the pet. This changes destination, never position.
        [(1.,0.),(-1.,0.),(0.,1.),(0.,-1.),(0.707,0.707),(-0.707,0.707),(0.707,-0.707),(-0.707,-0.707)]
            .into_iter().map(|(x,y)|Self::clamped(Point::new(c.x+x*STAND_OFF,c.y+y*STAND_OFF),size))
            .filter(|q|Self::distance(*q,c)>=TOO_NEAR)
            .min_by(|a,b|Self::distance(*a,p).total_cmp(&Self::distance(*b,p))).unwrap_or(first)
    }
    fn cursor(&mut self,p:Option<Point>,size:Size,now:Instant){
        if !Self::valid(size){self.suspend();return;}
        let Some(c)=p.filter(|p|p.x.is_finite()&&p.y.is_finite()&&p.x>=0.&&p.y>=0.&&p.x<size.width&&p.y<size.height)else{self.suspend();return;};
        if self.cursor!=Some(c){self.last_activity=Some(now);self.sleeping=false;}
        self.cursor=Some(c);
        // Spawn at a consistent home in the window, not next to the first
        // pointer event. Keep this independent position over later pauses.
        let p=Self::clamped(self.pos.unwrap_or(Point::new(size.width-90.,size.height-90.)),size);
        self.pos=Some(p);
        let was_moving=self.moving();let d=Self::distance(p,c);
        if was_moving && (100. ..=124.).contains(&d){self.stop();return;}
        if was_moving || d>TOO_FAR || d<TOO_NEAR{
            let target=Self::follow_target(p,c,size);
            self.target=Some(target);
            if !self.moving(){self.stop();}
            else if !was_moving{self.tick=Some(now);self.run_elapsed=Duration::ZERO;self.speed=0.;self.left=target.x<p.x;}
        }else{self.stop();}
    }
    fn advance(&mut self,now:Instant){
        if self.moving(){
            let Some((p,t))=self.pos.zip(self.target)else{return;};
            let Some(dt)=self.tick.and_then(|last|now.checked_duration_since(last))else{return;};
            self.tick=Some(now);
            // Delayed frames cannot launch the pet across the screen. The
            // bounded time step catches up at natural running speed.
            let dt=dt.min(Duration::from_millis(100));let seconds=dt.as_secs_f32();
            let distance=Self::distance(p,t);
            self.speed=(self.speed+BRAKE_ACCEL*seconds).min(MAX_SPEED).min((2.*BRAKE_ACCEL*distance).sqrt());
            let step=(self.speed*seconds).min(distance);
            if (t.x-p.x).abs()>0.7{self.left=t.x<p.x;}
            if distance-step<=0.7{self.pos=Some(t);self.stop();}
            else{
                let a=step/distance;self.pos=Some(Point::new(p.x+(t.x-p.x)*a,p.y+(t.y-p.y)*a));
                self.run_elapsed+=dt;
                if self.run_elapsed>=RUN_FRAME*4{self.run_elapsed-=RUN_FRAME*4;}
            }
        }
        if !self.moving()&&self.last_activity.is_some_and(|last|now.saturating_duration_since(last)>=SLEEP_AFTER){self.sleeping=true;}
    }
    fn bounds(&self)->Option<Rectangle>{let p=self.pos?;Some(Rectangle::new(Point::new(p.x-SIDE/2.,p.y-SIDE/2.),Size::new(SIDE,SIDE)))}
}
thread_local!{static ART:image::Handle=image::Handle::from_bytes(&include_bytes!("../assets/Craftistory-Lotus.png")[..]);}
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
pub(super) fn decorate<'a>(child:Element<'a,Message>,motion:Option<&'a Motion>)->Element<'a,Message>{
    if let Some(motion)=motion{Element::new(Decoration{child,motion})}else{child}
}
struct Decoration<'a>{child:Element<'a,Message>,motion:&'a Motion}
impl Widget<Message,Theme,Renderer> for Decoration<'_>{
    fn tag(&self)->widget::tree::Tag{self.child.as_widget().tag()}
    fn state(&self)->widget::tree::State{self.child.as_widget().state()}
    fn children(&self)->Vec<Tree>{self.child.as_widget().children()}
    fn diff(&self,t:&mut Tree){self.child.as_widget().diff(t)}
    fn size(&self)->Size<Length>{self.child.as_widget().size()}
    fn size_hint(&self)->Size<Length>{self.child.as_widget().size_hint()}
    fn layout(&self,t:&mut Tree,r:&Renderer,l:&layout::Limits)->layout::Node{self.child.as_widget().layout(t,r,l)}
    fn operate(&self,t:&mut Tree,l:Layout<'_>,r:&Renderer,o:&mut dyn widget::Operation){self.child.as_widget().operate(t,l,r,o)}
    fn on_event(&mut self,t:&mut Tree,e:Event,l:Layout<'_>,c:mouse::Cursor,r:&Renderer,cb:&mut dyn Clipboard,s:&mut Shell<'_,Message>,v:&Rectangle)->event::Status{
        // Observe without ever capturing, publishing, or changing the child's
        // input state. The visible root exists only in the main window.
        {let mut m=self.motion.0.borrow_mut();
        match &e{
            Event::Mouse(mouse::Event::CursorMoved{position})=>m.cursor(Some(*position),l.bounds().size(),Instant::now()),
            Event::Mouse(mouse::Event::CursorLeft)|Event::Window(window::Event::Unfocused)=>m.suspend(),
            Event::Window(window::Event::RedrawRequested(now))=>{
                m.advance(*now);
                if let Some(at)=m.deadline(*now){s.request_redraw(window::RedrawRequest::At(at));}
            }
            _=>{}
        }}
        self.child.as_widget_mut().on_event(t,e,l,c,r,cb,s,v)
    }
    fn mouse_interaction(&self,t:&Tree,l:Layout<'_>,c:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{self.child.as_widget().mouse_interaction(t,l,c,v,r)}
    fn overlay<'a>(&'a mut self,t:&'a mut Tree,l:Layout<'_>,r:&Renderer,v:Vector)->Option<iced::advanced::overlay::Element<'a,Message,Theme,Renderer>>{self.child.as_widget_mut().overlay(t,l,r,v)}
    fn draw(&self,t:&Tree,r:&mut Renderer,th:&Theme,s:&renderer::Style,l:Layout<'_>,c:mouse::Cursor,v:&Rectangle){
        self.child.as_widget().draw(t,r,th,s,l,c,v);
        let Some(b)=self.motion.bounds()else{return;};let Some(clip)=l.bounds().intersection(v)else{return;};
        if b.x<clip.x||b.y<clip.y||b.x+b.width>clip.x+clip.width||b.y+b.height>clip.y+clip.height{return;}
        use iced::advanced::{image::Renderer as _,Renderer as _};
        r.with_layer(b,|r|r.draw_image(image::Image::new(sprite(self.motion.pose())),b));
    }
}

#[cfg(test)]
mod motion_tests {
    use super::*;
    fn center(m:&Motion)->Point{m.bounds().unwrap().center()}
    #[test]
    fn independent_position_bounded_speed_hysteresis_and_edge_retarget(){
        let t=Instant::now();let size=Size::new(1500.,800.);let m=Motion::default();
        assert_eq!(m.deadline(t),None);
        m.cursor(Some(Point::new(150.,300.)),size,t);let home=center(&m);assert_eq!(home,Point::new(1410.,710.));
        assert!(m.moving());m.advance(t+Duration::from_millis(33));let p=center(&m);
        assert!(State::distance(home,p)<=MAX_SPEED*0.033+0.01&&p!=home);
        let mut frames=std::collections::BTreeSet::new();
        for i in 2..150{m.advance(t+MOVE_FRAME*i);if let Pose::Run{frame,..}=m.pose(){frames.insert(frame);}}
        assert_eq!(frames.len(),4);assert!(!m.moving());let idle=center(&m);assert!((State::distance(idle,Point::new(150.,300.))-STAND_OFF).abs()<2.);
        let c=Point::new(idle.x-105.,idle.y);m.cursor(Some(c),size,t+Duration::from_secs(5));assert_eq!(center(&m),idle);assert!(!m.moving());
        m.cursor(Some(Point::new(1499.,799.)),size,t+Duration::from_secs(6));assert_eq!(center(&m),idle);
        m.advance(t+Duration::from_millis(6033));assert!(State::distance(center(&m),idle)<=MAX_SPEED*0.033+0.01);
        for i in 1..160{m.advance(t+Duration::from_secs(6)+MOVE_FRAME*i);}
        let edge=center(&m);assert!(State::distance(edge,Point::new(1499.,799.))>=TOO_NEAR);assert!(!m.moving());
        m.cursor(None,size,t+Duration::from_secs(12));assert_eq!(center(&m),edge);
        m.advance(t+Duration::from_secs(14));assert!(matches!(m.pose(),Pose::Sleep{..}));assert_eq!(m.deadline(t+Duration::from_secs(14)),None);
        m.cursor(Some(Point::new(15.,50.)),size,t+Duration::from_secs(15));assert_eq!(center(&m),edge);assert!(m.moving());
        m.suspend();assert_eq!(center(&m),edge);assert!(!m.moving());
        m.resize(Size::new(800.,500.));assert!(m.bounds().unwrap().x+SIDE<=800.-EDGE);
        m.hide();assert!(m.bounds().is_none());assert_eq!(m.deadline(t),None);
    }
    #[test]
    fn stationary_sleep_uses_one_deadline_duplicates_do_not_wake(){
        let t=Instant::now();let size=Size::new(1500.,800.);let m=Motion::default();let p=Point::new(1300.,710.);
        m.cursor(Some(p),size,t);assert!(!m.moving());assert_eq!(m.deadline(t),Some(t+SLEEP_AFTER));
        m.cursor(Some(p),size,t+Duration::from_secs(7));assert_eq!(m.deadline(t+Duration::from_secs(7)),Some(t+SLEEP_AFTER));
        m.advance(t+SLEEP_AFTER);assert!(matches!(m.pose(),Pose::Sleep{..}));assert_eq!(m.deadline(t+SLEEP_AFTER),None);
        m.cursor(Some(p),size,t+Duration::from_secs(9));assert!(matches!(m.pose(),Pose::Sleep{..}));
        m.cursor(Some(Point::new(1301.,710.)),size,t+Duration::from_secs(10));assert!(matches!(m.pose(),Pose::Idle{..}));assert_eq!(m.deadline(t+Duration::from_secs(10)),Some(t+Duration::from_secs(18)));
    }
}
