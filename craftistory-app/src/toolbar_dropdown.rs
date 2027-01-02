//! A quick selector is an Iced overlay of the real trigger, not a floating
//! dialog. Its geometry is remeasured from the current layout every frame.
use super::*;
use iced::advanced::{layout,renderer,widget::{self,Tree},Clipboard,Layout,Shell,Widget,Renderer as _};
use iced::advanced::overlay::{self,Overlay};
use iced::{event,mouse,Event,Length,Point,Rectangle,Size,Vector};

const GAP:f32=4.;
#[derive(Default)]
struct State {outside_pressed:bool,passive_outside:bool,anchor_pressed:bool}
struct Anchor<'a>{trigger:Element<'a,Message>,popup:Option<Element<'a,Message>>,paint:popup_motion::Paint,close:Message,passive:bool,drawing_palette:bool,anchor_action:Option<Message>}

pub(super) fn select<'a>(trigger:Element<'a,Message>,popup:Option<Element<'a,Message>>,width:f32,close:Message)->Element<'a,Message>{
    select_animated(trigger,popup.map(|body|(body,popup_motion::Paint::FULL)),width,close,false,None)
}
pub(super) fn select_animated<'a>(trigger:Element<'a,Message>,popup:Option<(Element<'a,Message>,popup_motion::Paint)>,width:f32,close:Message,drawing_palette:bool,anchor_action:Option<Message>)->Element<'a,Message>{
    let paint=popup.as_ref().map(|(_,p)|*p).unwrap_or(popup_motion::Paint::FULL);
    let popup=popup.map(|(body,_)|container(scrollable(body).width(Length::Fill).height(Length::Shrink))
        .width(Length::Fixed(width)).padding(8).style(popup_box_style).into());
    Element::new(Anchor{trigger,popup,paint,close,passive:false,drawing_palette,anchor_action})
}
/// A nonmodal action adjacent to the drawing trigger: the canvas keeps
/// receiving input outside this button, including complete ink gestures.
pub(super) fn adjacent_action<'a>(trigger:Element<'a,Message>,body:Element<'a,Message>)->Element<'a,Message>{
    Element::new(Anchor{trigger,popup:Some(body),paint:popup_motion::Paint::FULL,close:Message::Noop,passive:true,drawing_palette:false,anchor_action:None})
}
impl Widget<Message,Theme,Renderer> for Anchor<'_>{
    fn tag(&self)->widget::tree::Tag{widget::tree::Tag::of::<State>()}
    fn state(&self)->widget::tree::State{widget::tree::State::new(State::default())}
    fn size(&self)->Size<Length>{self.trigger.as_widget().size()}
    fn size_hint(&self)->Size<Length>{self.trigger.as_widget().size_hint()}
    fn children(&self)->Vec<Tree>{std::iter::once(Tree::new(&self.trigger)).chain(self.popup.as_ref().map(Tree::new)).collect()}
    fn diff(&self,tree:&mut Tree){
        tree.children[0].diff(&self.trigger);
        if let Some(popup)=&self.popup {if tree.children.len()==1 {tree.children.push(Tree::new(popup));}else{tree.children[1].diff(popup);}}
        else{tree.children.truncate(1);*tree.state.downcast_mut::<State>()=State::default();}
        if !self.paint.interactive {*tree.state.downcast_mut::<State>()=State::default();}
    }
    fn layout(&self,tree:&mut Tree,renderer:&Renderer,limits:&layout::Limits)->layout::Node{self.trigger.as_widget().layout(&mut tree.children[0],renderer,limits)}
    fn draw(&self,tree:&Tree,r:&mut Renderer,theme:&Theme,style:&renderer::Style,l:Layout<'_>,cursor:mouse::Cursor,v:&Rectangle){
        self.trigger.as_widget().draw(&tree.children[0],r,theme,style,l,cursor,v);
        // A live drawing-details overlay intentionally owns the anchor's
        // complete gesture so the finish action cannot click through. Native
        // Button never receives that down event. Paint the same held contour
        // from the overlay's *actual* captured state, not a second event or
        // synthetic button action. Other modal/outside presses remain inert.
        if self.paint.interactive&&self.anchor_action.is_some()&&tree.state.downcast_ref::<State>().anchor_pressed&&cursor.is_over(l.bounds())&&v.intersects(&l.bounds()){
            let border=ui_btn_style(true)(theme,button::Status::Pressed).border;
            r.fill_quad(renderer::Quad{bounds:l.bounds(),border,shadow:Default::default()},Color::TRANSPARENT);
        }
    }
    fn operate(&self,tree:&mut Tree,l:Layout<'_>,r:&Renderer,op:&mut dyn widget::Operation){self.trigger.as_widget().operate(&mut tree.children[0],l,r,op)}
    fn on_event(&mut self,tree:&mut Tree,e:Event,l:Layout<'_>,cursor:mouse::Cursor,r:&Renderer,c:&mut dyn Clipboard,s:&mut Shell<'_,Message>,v:&Rectangle)->event::Status{
        self.trigger.as_widget_mut().on_event(&mut tree.children[0],e,l,cursor,r,c,s,v)
    }
    fn mouse_interaction(&self,tree:&Tree,l:Layout<'_>,cursor:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{
        self.trigger.as_widget().mouse_interaction(&tree.children[0],l,cursor,v,r)
    }
    fn overlay<'b>(&'b mut self,tree:&'b mut Tree,l:Layout<'_>,r:&Renderer,translation:Vector)->Option<overlay::Element<'b,Message,Theme,Renderer>>{
        if let Some(popup)=self.popup.as_mut(){
            let state=tree.state.downcast_mut::<State>();
            Some(overlay::Element::new(Box::new(Popup{body:popup,state:&mut tree.children[1],outside:&mut state.outside_pressed,passive_outside:&mut state.passive_outside,anchor_pressed:&mut state.anchor_pressed,
                anchor:l.bounds()+translation,paint:self.paint,close:self.close.clone(),passive:self.passive,drawing_palette:self.drawing_palette,anchor_action:self.anchor_action.clone()})))
        }else{self.trigger.as_widget_mut().overlay(&mut tree.children[0],l,r,translation)}
    }
}
struct Popup<'a,'b>{body:&'a mut Element<'b,Message>,state:&'a mut Tree,outside:&'a mut bool,passive_outside:&'a mut bool,anchor_pressed:&'a mut bool,anchor:Rectangle,paint:popup_motion::Paint,close:Message,passive:bool,drawing_palette:bool,anchor_action:Option<Message>}
impl Overlay<Message,Theme,Renderer> for Popup<'_,'_>{
    fn layout(&mut self,r:&Renderer,host:Size)->layout::Node{
        let above=(self.anchor.y-GAP).max(0.);
        let below=(host.height-self.anchor.y-self.anchor.height-GAP).max(0.);
        let height=above.max(below).min(host.height);
        let node=self.body.as_widget().layout(self.state,r,&layout::Limits::new(Size::ZERO,Size::new(host.width,height)));
        let size=node.size();
        let y=if size.height<=below+0.01{self.anchor.y+self.anchor.height+GAP}else{self.anchor.y-GAP-size.height};
        let x=if self.passive {self.anchor.x+self.anchor.width-size.width}else{self.anchor.x};
        let x=x.clamp(0.,(host.width-size.width).max(0.));
        node.move_to(Point::new(x,y.clamp(0.,(host.height-size.height).max(0.))))
    }
    fn draw(&self,r:&mut Renderer,theme:&Theme,style:&renderer::Style,l:Layout<'_>,cursor:mouse::Cursor){
        if self.paint.interactive{
            self.body.as_widget().draw(self.state,r,theme,style,l,cursor,&l.bounds());
            self.paint.veil_from(r,l.bounds(),&l.bounds(),if l.bounds().y<self.anchor.y{popup_motion::RevealEdge::Bottom}else{popup_motion::RevealEdge::Top});
            return;
        }
        let clip=self.paint.clip(l.bounds(),l.bounds().y<self.anchor.y);
        let cursor=if self.paint.interactive{cursor}else{mouse::Cursor::Unavailable};
        if clip.height>0.{r.with_layer(clip,|r|self.body.as_widget().draw(self.state,r,theme,style,l,cursor,&clip));}
    }
    fn operate(&mut self,l:Layout<'_>,r:&Renderer,op:&mut dyn widget::Operation){if self.paint.interactive{self.body.as_widget().operate(self.state,l,r,op);}}
    fn on_event(&mut self,e:Event,l:Layout<'_>,cursor:mouse::Cursor,r:&Renderer,c:&mut dyn Clipboard,s:&mut Shell<'_,Message>)->event::Status{
        if !self.paint.interactive{return event::Status::Ignored;}
        let b=l.bounds();
        if self.passive {
            // A gesture belongs to the surface where it began. Crossing the
            // strip must not steal an active manuscript/map ink stroke.
            let inside=cursor.is_over(b);
            match &e{
                Event::Mouse(mouse::Event::ButtonPressed(_))=>{
                    if *self.passive_outside||*self.outside{return if *self.outside{event::Status::Captured}else{event::Status::Ignored};}
                    *self.passive_outside=!inside;
                    *self.outside=inside;
                    if !inside{return event::Status::Ignored;}
                }
                Event::Mouse(mouse::Event::ButtonReleased(_)|mouse::Event::CursorLeft)=>{
                    if *self.passive_outside{*self.passive_outside=false;return event::Status::Ignored;}
                    if !*self.outside{return event::Status::Ignored;}
                    *self.outside=false;
                    self.body.as_widget_mut().on_event(self.state,e,l,cursor,r,c,s,&b);
                    return event::Status::Captured;
                }
                Event::Window(iced::window::Event::Unfocused)=>{
                    *self.outside=false;*self.passive_outside=false;return event::Status::Ignored;
                }
                Event::Mouse(_) if *self.passive_outside=>return event::Status::Ignored,
                Event::Mouse(_) if !inside&&!*self.outside=>return event::Status::Ignored,
                Event::Mouse(_)=>{},
                _=>return event::Status::Ignored,
            }
            self.body.as_widget_mut().on_event(self.state,e,l,cursor,r,c,s,&b);
            return event::Status::Captured;
        }
        // Capture the complete outside mouse gesture so its release cannot
        // activate the canvas or another toolbar button after closing.
        match &e{
            Event::Keyboard(keyboard::Event::KeyPressed{key:Key::Named(Named::Escape),..}) if self.drawing_palette=>{
                // Escape is always delivered once by App::keyboard_message,
                // even for a captured event. Publishing the scoped close as
                // well would let that same key finish drawing after the
                // palette closes. Keep the two-stage drawing Escape in App.
                *self.outside=false;*self.anchor_pressed=false;return event::Status::Captured;
            }
            Event::Keyboard(keyboard::Event::KeyPressed{key:Key::Named(Named::Escape),..}) | Event::Window(iced::window::Event::Unfocused)=>{
                *self.outside=false;*self.anchor_pressed=false;s.publish(self.close.clone());return event::Status::Captured;
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) if !cursor.is_over(b)=>{
                *self.outside=true;
                *self.anchor_pressed=*button==mouse::Button::Left&&self.anchor_action.is_some()&&cursor.is_over(self.anchor);
                return event::Status::Captured;
            }
            Event::Mouse(mouse::Event::ButtonReleased(button)) if *self.outside=>{
                let finish=*self.anchor_pressed&&*button==mouse::Button::Left&&cursor.is_over(self.anchor);
                *self.outside=false;*self.anchor_pressed=false;
                s.publish(if finish {self.anchor_action.clone().unwrap_or_else(||self.close.clone())}else{self.close.clone()});
                return event::Status::Captured;
            }
            Event::Mouse(mouse::Event::CursorLeft) if *self.outside=>{*self.outside=false;*self.anchor_pressed=false;s.publish(self.close.clone());return event::Status::Captured;}
            Event::Touch(iced::touch::Event::FingerPressed{position,..}) if !b.contains(*position)=>{
                *self.outside=true;*self.anchor_pressed=self.anchor_action.is_some()&&self.anchor.contains(*position);return event::Status::Captured;
            }
            Event::Touch(iced::touch::Event::FingerLifted{position,..}) if *self.outside=>{
                let finish=*self.anchor_pressed&&self.anchor.contains(*position);
                *self.outside=false;*self.anchor_pressed=false;
                s.publish(if finish {self.anchor_action.clone().unwrap_or_else(||self.close.clone())}else{self.close.clone()});
                return event::Status::Captured;
            }
            Event::Touch(iced::touch::Event::FingerLost{..}) if *self.outside=>{*self.outside=false;*self.anchor_pressed=false;s.publish(self.close.clone());return event::Status::Captured;}
            _=>{}
        }
        if *self.outside{return event::Status::Captured;}
        let input=matches!(&e,Event::Mouse(_)|Event::Keyboard(_)|Event::Touch(_));
        // A drawing palette may leave history shortcuts to the workspace,
        // but only if the focused child did not consume the native key.
        let ink_history=self.drawing_palette&&matches!(&e,
            Event::Keyboard(keyboard::Event::KeyPressed{physical_key,modifiers,..})
                if (modifiers.command()||modifiers.control())&&!modifiers.alt()
                    && matches!(latin_from_physical(physical_key),Some("z"|"y")));
        let status=self.body.as_widget_mut().on_event(self.state,e,l,cursor,r,c,s,&b);
        if ink_history&&status==event::Status::Ignored{return status;}
        if input{event::Status::Captured}else{status}
    }
    fn mouse_interaction(&self,l:Layout<'_>,cursor:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{if self.paint.interactive&&!(self.passive&&*self.passive_outside){self.body.as_widget().mouse_interaction(self.state,l,cursor,v,r)}else{mouse::Interaction::None}}
    fn is_over(&self,l:Layout<'_>,_:&Renderer,p:Point)->bool{// Iced computes the base cursor *after* processing its entire
        // overlay event batch. A passive strip must not mask that cursor:
        // captured events already prevent click-through, ignored events
        // (including a crossing stroke release) must retain their coordinates.
        self.paint.interactive&&!self.passive&&l.bounds().contains(p)}
    fn overlay<'c>(&'c mut self,l:Layout<'_>,r:&Renderer)->Option<overlay::Element<'c,Message,Theme,Renderer>>{
        if self.paint.interactive{self.body.as_widget_mut().overlay(self.state,l,r,Vector::ZERO)}else{None}
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use iced::widget::column;
    fn software()->Renderer{Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)))}
    fn send(app:&mut App,m:Message){let _=app.update(m);}
    fn rects(l:Layout<'_>,out:&mut Vec<Rectangle>){out.push(l.bounds());for c in l.children(){rects(c,out);}}
    pub(crate) fn geometry(app:&App,tree:&mut Tree,size:Size)->(Vec<Rectangle>,Vec<Rectangle>){
        let mut el=app.main_view();tree.diff(el.as_widget());let r=software();let n=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let mut base=vec![];let mut over=vec![];
        rects(Layout::new(&n),&mut base);
        if let Some(mut o)=el.as_widget_mut().overlay(tree,Layout::new(&n),&r,Vector::ZERO){let n=o.layout(&r,size);rects(Layout::new(&n),&mut over);}
        (base,over)
    }
    pub(crate) fn event_at(app:&App,tree:&mut Tree,size:Size,point:Point,e:Event)->(event::Status,Vec<Message>){
        let mut el=app.main_view();tree.diff(el.as_widget());let r=software();let n=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let mut msgs=vec![];let mut shell=Shell::new(&mut msgs);let mut cb=iced::advanced::clipboard::Null;
        let status=if let Some(mut o)=el.as_widget_mut().overlay(tree,Layout::new(&n),&r,Vector::ZERO){let n=o.layout(&r,size);o.on_event(e.clone(),Layout::new(&n),mouse::Cursor::Available(point),&r,&mut cb,&mut shell)}else{event::Status::Ignored};
        let status=if status==event::Status::Ignored{el.as_widget_mut().on_event(tree,e,Layout::new(&n),mouse::Cursor::Available(point),&r,&mut cb,&mut shell,&Rectangle::with_size(size))}else{status};drop(shell);(status,msgs)
    }
    pub(crate) fn actual_history_key(app:&mut App,tree:&mut Tree,size:Size,win:iced::window::Id,
        physical:keyboard::key::Code,letter:&str,modifiers:Modifiers){
        let key=Key::Character(letter.into());
        let event=Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,
            physical_key:keyboard::key::Physical::Code(physical),location:keyboard::Location::Standard,
            modifiers,text:None});
        let (status,messages)=event_at(app,tree,size,Point::new(size.width*0.5,size.height*0.5),event.clone());
        assert_eq!(status,event::Status::Ignored,"unfocused native history key must reach application");
        assert!(messages.is_empty(),"key was consumed twice: {messages:?}");
        let m=App::keyboard_message(&event,status,win).expect("native keyboard relay");
        let _=app.update(m);
        assert!(App::keyboard_message(&event,event::Status::Captured,win).is_none(),"focused input retains its key");
    }
    pub(crate) fn click(app:&App,tree:&mut Tree,size:Size,point:Point)->Vec<Message>{
        let mut msgs=event_at(app,tree,size,point,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))).1;
        msgs.extend(event_at(app,tree,size,point,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))).1);msgs
    }
    pub(crate) fn locate(app:&App,tree:&mut Tree,size:Size,in_overlay:bool,filter:impl Fn(Rectangle)->bool,chosen:impl Fn(&Message)->bool)->(Rectangle,Message){
        let(base,over)=geometry(app,tree,size);let boxes=if in_overlay{over}else{base};let mut seen=vec![];
        for b in boxes.into_iter().filter(|b|filter(*b)){
            let at=b.center();if seen.contains(&at){continue;}seen.push(at);
            let mut probe=Tree::empty();let msgs=click(app,&mut probe,size,at);
            if let Some(m)=msgs.into_iter().find(|m|chosen(m)){return(b,m);}
        }
        panic!("no real message for requested control, candidates {:?}",seen)
    }
    /// Native remaining workspace navigation route after the redundant
    /// square Open button was removed from Pages.
    pub(crate) fn workspace_open_context(app:&mut App,tree:&mut Tree,size:Size,id:i64)->(Rectangle,Message){
        let (row,_)=locate(app,tree,size,false,|r|r.width>70.&&r.height>=TREE_ROW_H-0.1,
            |m|matches!(m,Message::TreeWorkspaceAction{scope,open:false}if scope.row.id==id));
        let (_,messages)=event_at(app,tree,size,row.center(),Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
        let context=messages.into_iter().find(|m|matches!(m,Message::CtxOpen(CtxMenu::Page(target))if *target==id))
            .expect("real workspace row context");
        send(app,context);
        send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
        let label=crate::i18n_catalog::with_locale(app.settings.language,||wt(WKey::ShellOpen));
        let labels=format_labels(app,tree,size);
        for (_,rect) in labels.into_iter().filter(|(name,_)|name==label){
            if let Some(m)=click(app,tree,size,rect.center()).into_iter()
                .find(|m|matches!(m,Message::CtxAction(CtxAction::Page{action:PageCtxAction::Open,..},target)if *target==id)){
                return (row,m);
            }
        }
        panic!("no actual Open context item for workspace {id}");
    }
    fn panel(app:&App,tree:&mut Tree,size:Size,width:f32)->Rectangle{
        let(_,over)=geometry(app,tree,size);
        let b=over.into_iter().find(|b|(b.width-width).abs()<0.2&&b.height>100.&&b.height<size.height).expect("actual popup measured rectangle");
        assert!(b.x>=0.&&b.y>=0.&&b.x+b.width<=size.width+0.1&&b.y+b.height<=size.height+0.1,"outside viewport {b:?}");b
    }
    pub(crate) fn raster(app:&App,tree:&mut Tree,size:Size,scale:f64)->tiny_skia::Pixmap{
        let mut el=app.main_view();tree.diff(el.as_widget());let mut r=software();let n=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};let v=Rectangle::with_size(size);
        el.as_widget().draw(tree,&mut r,&theme,&style,Layout::new(&n),mouse::Cursor::Unavailable,&v);
        if let Some(mut o)=el.as_widget_mut().overlay(tree,Layout::new(&n),&r,Vector::ZERO){let n=o.layout(&r,size);let l=Layout::new(&n);r.with_layer(l.bounds(),|r|o.draw(r,&theme,&style,l,mouse::Cursor::Unavailable));}
        let Renderer::Secondary(mut skia)=r else{panic!()};let(w,h)=((size.width as f64*scale)as u32,(size.height as f64*scale)as u32);let mut p=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),scale);
        skia.draw::<&str>(&mut p.as_mut(),&mut mask,&physical,&[v],palette.background.base.color,&[]);p
    }
    /// Test-only PNG evidence from the TinySkia surface. The actual
    /// production compositor presents native BGRA u32 pixels and its own
    /// screenshot path extracts the RGBA masks. Keep raw raster comparisons
    /// native; swap red/blue only on the copy encoded as a PNG.
    pub(crate) fn save_software_evidence(native:&tiny_skia::Pixmap,path:impl AsRef<std::path::Path>){
        let mut rgba=native.clone();
        for pixel in rgba.data_mut().chunks_exact_mut(4){pixel.swap(0,2);}
        rgba.save_png(path).unwrap();
    }
    pub(crate) fn frame(app:&App,tree:&mut Tree,size:Size,scale:f64,name:&str){
        let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR")else{return;};
        save_software_evidence(&raster(app,tree,size,scale),PathBuf::from(dir).join(format!("{name}.png")));
    }
    pub(crate) fn format_labels(app:&App,tree:&mut Tree,size:Size)->Vec<(String,Rectangle)> {
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let mut el=app.main_view();tree.diff(el.as_widget());let mut r=software();let n=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};let v=Rectangle::with_size(size);
        el.as_widget().draw(tree,&mut r,&theme,&style,Layout::new(&n),mouse::Cursor::Unavailable,&v);
        if let Some(mut o)=el.as_widget_mut().overlay(tree,Layout::new(&n),&r,Vector::ZERO){let n=o.layout(&r,size);let l=Layout::new(&n);r.with_layer(l.bounds(),|r|o.draw(r,&theme,&style,l,mouse::Cursor::Unavailable));}
        let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
            let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};if let (Some(name),Some(bounds))=(name,t.visible_bounds()){labels.push((name,bounds*item.transformation()));}
        }}}labels
    }
    fn format_at(app:&App,tree:&mut Tree,size:Size,name:&str,area:impl Fn(Rectangle)->bool)->Point {
        let labels=format_labels(app,tree,size);labels.iter().find(|(t,r)|t==name&&r.x.is_finite()&&r.y.is_finite()&&r.width.is_finite()&&r.height.is_finite()&&area(*r)).unwrap_or_else(||panic!("format actual label {name:?}: {labels:?}")).1.center()
    }
    fn format_size_pick(app:&App,tree:&mut Tree,size:Size,current:&str,chosen:&str)->Message {
        let at=format_at(app,tree,size,current,|r|r.y>100.&&r.y<145.&&r.x>400.);let msgs=click(app,tree,size,at);assert!(msgs.is_empty(),"native pick opens locally: {msgs:?}");
        let at=format_at(app,tree,size,chosen,|r|r.y>145.&&r.x>400.);
        let mut messages=event_at(app,tree,size,at,Event::Mouse(mouse::Event::CursorMoved{position:at})).1;messages.extend(click(app,tree,size,at));
        messages.into_iter().find(|m|matches!(m,Message::ScopedCharacter(_,CharacterPick::Size(value))if value==chosen)).unwrap_or_else(||panic!("no native size choice {chosen}"))
    }
    fn format_font_open(app:&mut App,tree:&mut Tree,size:Size){
        let(_,m)=locate(app,tree,size,false,|r|(r.width-(toolbar_slots(4)-32.)).abs()<0.5&&r.height>20.,|m|matches!(m,Message::ToggleFontGrid));send(app,m);assert!(app.font_grid_open);
        send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
    }
    fn format_font_option(app:&App,tree:&mut Tree,size:Size,name:&str)->(Point,Message){
        let at=format_at(app,tree,size,name,|r|r.y>145.&&r.x>400.);let mut m=Vec::new();m.extend(click(app,tree,size,at));let selected=m.into_iter().find(|m|matches!(m,Message::FontGridAction(_,FontGridAction::Pick(value))if value==name)).unwrap_or_else(||panic!("no native font choice {name}"));(at,selected)
    }
    fn format_native_escape(app:&mut App,tree:&mut Tree,size:Size,win:iced::window::Id,at:Point)->Vec<Message>{
        let key=Key::Named(Named::Escape);let event=Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(keyboard::key::Code::Escape),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:None});
        let (st,msgs)=event_at(app,tree,size,at,event.clone());let captured=msgs.clone();for m in msgs{send(app,m);}if let Some(m)=App::keyboard_message(&event,st,win){send(app,m);}
        send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));assert!(!app.font_grid_open);captured
    }
    fn format_open_page(app:&mut App,tree:&mut Tree,size:Size,id:i64,title:&str){
        let at=format_at(app,tree,size,title,|r|r.x<225.&&r.y>65.);let m=click(app,tree,size,at).into_iter().find(|m|matches!(m,Message::TreeSelect(clicked)if *clicked==id)).expect("actual page row click");send(app,m);assert_eq!(app.active_file(),Some(id));
    }
    fn format_native_key(app:&mut App,tree:&mut Tree,size:Size,win:iced::window::Id,code:keyboard::key::Code,letter:&str,mods:Modifiers,typed:Option<&str>){
        let key=Key::Character(letter.into());let event=Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(code),location:keyboard::Location::Standard,modifiers:mods,text:typed.map(Into::into)});
        let(st,msgs)=event_at(app,tree,size,Point::new(size.width*0.5,size.height*0.5),event.clone());assert_eq!(st,event::Status::Ignored);
        assert!(msgs.iter().all(|m|matches!(m,Message::LeavePage(..)|Message::HoverPage(..)|Message::HoverItem(..)|Message::HoverPages(..)|Message::Noop)),"only harmless mouse hover fallout before native key: {msgs:?}");for m in msgs{send(app,m);}send(app,App::keyboard_message(&event,st,win).unwrap());
    }
    fn format_type(app:&mut App,tree:&mut Tree,size:Size,win:iced::window::Id,text:&str){
        for ch in text.chars(){let c=ch.to_string();format_native_key(app,tree,size,win,keyboard::key::Code::KeyQ,&c,Modifiers::empty(),Some(&c));}
    }


    // Audit44: native list dropdown must display distinct readable labels
    // without stealing width from the one-row manuscript toolbar.
    #[test]
    fn actual_audit44_list_toolbar_five_locales_readable_native_selection_and_undo(){
        use crate::i18n::Locale;
        use iced::advanced::graphics::text::Paragraph;
        use iced::advanced::text::{Paragraph as _,Text as MeasuredText,LineHeight,Wrapping};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let td=tempfile::tempdir().unwrap();
        settings::with_test_file(td.path().join("settings.json"),||{
        let path=td.path().join("toolbar-lists.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let page=db.create_page("Audit manuscript",PageKind::Page,None).unwrap();
        let authored="Русский English Español 中文 日本語";
        db.update_page(page,&PagePatch{content:Some(format!("<p>{authored}</p><p>Second paragraph</p>")),..Default::default()}).unwrap();
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
        send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());
        app.show_pages=true;app.show_world=true;
        let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));
        send(&mut app,Message::SetToolPosition("top".into()));
        let mut tree=Tree::empty();let doc=app.editor.document().clone();
        format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyA,"ф",Modifiers::CTRL,None);
        let selection=app.editor.selection_range();assert!(selection.is_some());
        let keys=[UiKey::ShellListNone,UiKey::ShellBullets,UiKey::ShellDigits,UiKey::ShellLetters,UiKey::ShellRomanCompact];
        let kinds=[None,Some(ListKind::Disc),Some(ListKind::Decimal),Some(ListKind::LowerAlpha),Some(ListKind::LowerRoman)];
        let canonical=list_options();
        let mut reference=Editor::new(doc.clone());
        let positions=selection.unwrap();reference.set_cursor(positions.0,false);reference.set_cursor(positions.1,true);
        let mut defects=Vec::new();
        // Inspect actual native cached text primitives; reconstructed paragraph
        // uses the same content, renderer font, shaping and font size.
        let check=|app:&App,tree:&mut Tree,trigger:Rectangle,menu:Option<Rectangle>,wanted:Option<&str>,stage:&str,defects:&mut Vec<String>| {
            let mut el=app.main_view();tree.diff(el.as_widget());let mut r=software();
            let n=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
            let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
            el.as_widget().draw(tree,&mut r,&theme,&style,Layout::new(&n),mouse::Cursor::Unavailable,&Rectangle::with_size(size));
            if let Some(mut o)=el.as_widget_mut().overlay(tree,Layout::new(&n),&r,Vector::ZERO){let n=o.layout(&r,size);let l=Layout::new(&n);r.with_layer(l.bounds(),|r|o.draw(r,&theme,&style,l,mouse::Cursor::Unavailable));}
            let Renderer::Secondary(mut skia)=r else{panic!()};let mut found=Vec::new();
            for layer in skia.layers(){for item in &layer.text{for entry in item.as_slice(){
                if let RenderedText::Cached{content,font,shaping,size,clip_bounds,bounds,vertical_alignment,horizontal_alignment,..}=entry{
                    if *vertical_alignment!=iced::alignment::Vertical::Center||*horizontal_alignment!=iced::alignment::Horizontal::Left{continue;}
                    // Left anchor of each actual PickList label. Match menu
                    // versus closed through its position, not text identity.
                    let region=menu.unwrap_or(trigger);
                    if (bounds.x-region.x-8.).abs()>0.5||bounds.y<region.y||bounds.y>region.y+region.height{continue;}
                    if menu.is_some()==bounds.width.is_finite(){continue;}
                    let anchor=Rectangle{x:bounds.x,y:bounds.y-size.0/2.,width:1.,height:size.0};
                    if anchor.intersection(clip_bounds).is_none()||(anchor*item.transformation()).intersection(&layer.bounds).is_none(){continue;}
                    let p=Paragraph::with_text(MeasuredText{content,bounds:Size::INFINITY,size:*size,line_height:LineHeight::Relative(1.2),font:*font,
                        horizontal_alignment:iced::alignment::Horizontal::Left,vertical_alignment:iced::alignment::Vertical::Top,
                        shaping:*shaping,wrapping:Wrapping::None});
                    let glyphs=p.buffer().layout_runs().flat_map(|run|run.glyphs.iter()).collect::<Vec<_>>();
                    let missing=glyphs.iter().filter(|g|g.glyph_id==0).count();
                    let width=p.min_width();
                    let available=if menu.is_some(){region.width-16.}else{region.width-16.-FONT_SMALL};
                    eprintln!("AUDIT44 {stage}: {content:?} width={width:.2}/{available:.2} missing={missing}/{}",glyphs.len());
                    if missing>0||glyphs.is_empty()||width>available+0.5{defects.push(format!("{stage}: {content} width={width:.2}/{available:.2},missing={missing}"));}
                    found.push(content.clone());
                }
            }}}
            found.sort();found.dedup();
            if let Some(wanted)=wanted{assert!(found.iter().any(|s|s==wanted),"{stage}: expected {wanted:?}, painted {found:?}");}
            found
        };
        let trigger=|app:&App,tree:&mut Tree| {
            let(base,_)=geometry(app,tree,size);
            base.into_iter().find(|r|(r.width-toolbar_slots(2)).abs()<0.5&&r.height>22.&&r.height<32.&&r.y>100.&&r.y<145.&&r.x>800.&&r.x<930.).expect("fixed list trigger")
        };
        let initial=trigger(&app,&mut tree);
        for (locale_index,locale) in Locale::ALL.into_iter().enumerate(){
            // Real preferences reducer commits language and appearance without
            // touching the selected authored manuscript.
            let before=app.editor.document().clone();
            app.menu_open=Some(Menu::View);let epoch=app.image_project_epoch;
            send(&mut app,Message::Setup(setup_ui::Action::Open{epoch}));
            let req=app.setup_next_request;assert!(app.setup_draft.is_some());
            send(&mut app,Message::Setup(setup_ui::Action::Language(req,locale)));
            send(&mut app,Message::Setup(setup_ui::Action::Theme(req,locale_index%2==0)));
            send(&mut app,Message::Setup(setup_ui::Action::Finish(req)));
            send(&mut app,Message::MenuClose);send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
            assert_eq!(app.settings.language,locale);assert_eq!(app.editor.document(),&before);
            assert_eq!(app.editor.selection_range(),selection);
            let fixed=trigger(&app,&mut tree);assert_eq!(fixed,initial,"fixed list trigger moved");
            let tag=locale.code();
            // All five full localized options paint in the opened native
            // menu. Each actual selected row uses the canonical action.
            for (index,kind) in kinds.iter().enumerate(){
                assert!(click(&app,&mut tree,size,fixed.center()).is_empty());
                let (_,over)=geometry(&app,&mut tree,size);
                let menu=over.iter().copied().find(|r|r.x<=fixed.x+1.&&r.x+r.width>=fixed.x+fixed.width-1.&&
                    r.y>=fixed.y+fixed.height-1.&&(r.height/keys.len() as f32-27.9).abs()<0.6).unwrap_or_else(||panic!("actual list overlay {over:?}"));
                let stage=format!("{tag}-open-{index}");
                let options=check(&app,&mut tree,fixed,Some(menu),None,&stage,&mut defects);
                for key in keys{let label=crate::i18n_catalog::tr(locale,key);assert!(options.iter().any(|s|s==label),"{stage}: missing full option {label:?}: {options:?}");}
                if index==0 {std::thread::sleep(Duration::from_millis(160));frame(&app,&mut tree,size,1.,&format!("a44-{tag}-open"));}
                let at=Point::new(menu.center_x(),menu.y+menu.height/keys.len() as f32*(index as f32+0.5));
                let mut msgs=event_at(&app,&mut tree,size,at,Event::Mouse(mouse::Event::CursorMoved{position:at})).1;msgs.extend(click(&app,&mut tree,size,at));
                let message=msgs.into_iter().find(|m|matches!(m,Message::ScopedParagraph(_,ParagraphPick::List(v)) if *v==canonical[index])).expect("actual localized list action");
                send(&mut app,message);reference.set_list(*kind);
                assert_eq!(app.editor.document(),reference.document());assert_eq!(app.editor.document().plain_text(),doc.plain_text());assert_eq!(app.editor.selection_range(),selection);
                let selected=check(&app,&mut tree,fixed,None,None,&format!("{tag}-closed-{index}"),&mut defects);
                assert_eq!(selected.len(),1,"closed list paint: {selected:?}");
                let full=crate::i18n_catalog::tr(locale,keys[index]);
                let compact=["No","•","1.","a.","i."][index];
                assert!(selected[0]==full||selected[0]==compact,"unexpected current list caption {selected:?} for {full}");
                // A compact trigger must expose the full localized name on
                // actual hover, in a side tooltip that cannot cover a row.
                let _=event_at(&app,&mut tree,size,fixed.center(),Event::Mouse(mouse::Event::CursorMoved{position:fixed.center()}));
                let tip=format!("{} · {full}",crate::i18n_catalog::tr(locale,UiKey::ShellListType));
                let tip_paint=format_labels(&app,&mut tree,size);
                let full_tip=tip_paint.iter().find(|(t,r)|t==&tip&&r.x+r.width<=fixed.x+0.5).unwrap_or_else(||panic!("{tag}: full current tooltip missing or overlaps trigger {tip:?}"));
                assert!(full_tip.1.width>1.&&full_tip.1.height>1.);
                frame(&app,&mut tree,size,1.,&format!("a44-{tag}-closed-{index}"));
            }
            format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL,None);assert!(reference.undo());assert_eq!(app.editor.document(),reference.document());
            format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyY,"н",Modifiers::CTRL,None);assert!(reference.redo());assert_eq!(app.editor.document(),reference.document());
        }
        let key=Key::Named(Named::ArrowRight);let arrow=Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,
            physical_key:keyboard::key::Physical::Code(keyboard::key::Code::ArrowRight),location:keyboard::Location::Standard,
            modifiers:Modifiers::empty(),text:None});
        let(st,msgs)=event_at(&app,&mut tree,size,Point::new(size.width*0.5,size.height*0.5),arrow.clone());assert_eq!(st,event::Status::Ignored);
        for m in msgs{send(&mut app,m);}
        send(&mut app,App::keyboard_message(&arrow,st,win).expect("native caret right"));
        assert!(app.editor.selection_range().is_none());reference.set_cursor(app.editor.cursor(),false);
        for ch in "文QÑЯ".chars(){let value=ch.to_string();format_type(&mut app,&mut tree,size,win,&value);reference.insert_text(&value);}
        assert_eq!(app.editor.document(),reference.document());assert!(app.editor.document().plain_text().contains("文QÑЯ"));
        format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL,None);assert!(reference.undo());assert_eq!(app.editor.document(),reference.document());
        format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyY,"н",Modifiers::CTRL,None);assert!(reference.redo());assert_eq!(app.editor.document(),reference.document());
        let expected=reference.document().clone();send(&mut app,Message::Tool(Tool::Save));
        assert_eq!(db.get_page(page).unwrap().unwrap().content,expected.to_html());
        let(mut reopened,_)=App::new();reopened.open_path(path);assert_eq!(reopened.editor.document(),&expected);
        eprintln!("AUDIT44 {} defects:\n{}",defects.len(),defects.join("\n"));
        assert!(defects.is_empty(),"actual list dropdown paints clipped/overlapped/missing text");
        });
    }

    #[test]
    fn actual_collapsed_font_and_size_selector_show_next_typing_format_before_text_changes() {
        let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("format-caret.nw");let db=ProjectDatabase::open(&path).unwrap();let page=db.create_page("Рукопись",PageKind::Page,None).unwrap();db.update_page(page,&PagePatch{content:Some("<p>Первый текст</p>".into()),..Default::default()}).unwrap();let before=db.get_page(page).unwrap().unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());app.show_pages=true;app.show_world=true;let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::SetToolPosition("top".into()));let mut tree=Tree::empty();
            let labels=format_labels(&app,&mut tree,size);let origin=labels.iter().find(|(t,r)|t=="Первый текст"&&r.x.is_finite()&&r.y.is_finite()).unwrap().1;let at=Point::new(origin.x+15.,origin.y+5.);let m=click(&app,&mut tree,size,at).into_iter().find(|m|matches!(m,Message::Click{..})).expect("actual manuscript caret click");send(&mut app,m);
            let caret=app.editor.cursor();let doc=app.editor.document().clone();let rev=app.editor.document_revision();assert!(app.editor.selection_range().is_none());let mut issues=Vec::new();
            for dark in [true,false]{
                // Move caret through native arrows, then choose a new typing
                // format without changing the existing document.
                send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                let size_current=format!("{:.0}",app.editor.cursor_font_size());let chosen=if dark{"24"}else{"32"};let m=format_size_pick(&app,&mut tree,size,&size_current,chosen);send(&mut app,m);
                format_font_open(&mut app,&mut tree,size);let font=if dark{"Georgia"}else{"Tahoma"};let(_,m)=format_font_option(&app,&mut tree,size,font);send(&mut app,m);send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let labels=format_labels(&app,&mut tree,size);let painted=labels.iter().filter(|(_,r)|r.y>100.&&r.y<145.&&r.x>400.&&r.x<1000.).map(|(s,_)|s.clone()).collect::<Vec<_>>();
                eprintln!("FORMAT collapsed dark={dark} requested {font}/{chosen}, actual toolbar {painted:?}, reported {}/{}",app.editor.cursor_font_family(),app.editor.cursor_font_size());
                if !painted.iter().any(|s|s==font)||!painted.iter().any(|s|s==chosen){issues.push(format!("dark={dark}: next typing format not visible: {painted:?}"));}
                assert_eq!(app.editor.document(),&doc);assert_eq!(app.editor.document_revision(),rev);assert_eq!(app.editor.cursor(),caret);assert!(!app.editor.can_undo());assert_eq!(db.get_page(page).unwrap().unwrap(),before);
                frame(&app,&mut tree,size,1.,&format!("collapsed-format-dark{dark}"));
            }
            // Actual native typing uses the final picked values, proving the
            // misleading earlier toolbar is not simply a rejected choice.
            format_type(&mut app,&mut tree,size,win,"Q");let expected={let mut e=Editor::new(doc.clone());e.set_cursor(caret,false);e.set_font_family(Some("Tahoma"));e.set_font_size(32.);e.insert_text("Q");e.document().clone()};assert_eq!(app.editor.document(),&expected);
            format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL,None);assert_eq!(app.editor.document(),&doc);
            format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyY,"н",Modifiers::CTRL,None);assert_eq!(app.editor.document(),&expected);send(&mut app,Message::Tool(Tool::Save));assert_eq!(db.get_page(page).unwrap().unwrap().content,expected.to_html());
            let(mut reopened,_)=App::new();reopened.open_path(path);assert_eq!(reopened.editor.document(),&expected);
            assert!(issues.is_empty(),"collapsed current typing format must be accurate: {issues:?}");
        });
    }

    #[test]
    fn actual_font_preview_and_delayed_format_actions_cannot_retarget_new_document() {
        let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("format-stale.nw");let db=ProjectDatabase::open(&path).unwrap();let a=db.create_page("Глава А",PageKind::Page,None).unwrap();let b=db.create_page("Глава Б",PageKind::Page,None).unwrap();
            for (id,txt) in [(a,"Уникальный текст А"),(b,"Совершенно другой текст Б")]{db.update_page(id,&PagePatch{content:Some(format!("<p>{txt}</p>")),..Default::default()}).unwrap();}
            let original=db.list_pages().unwrap();let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path);app.show_pages=true;app.show_world=true;let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::SetToolPosition("top".into()));let mut tree=Tree::empty();
            format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyA,"ф",Modifiers::CTRL,None);let doc_a=app.editor.document().clone();let selection=app.editor.selection_range();assert!(selection.is_some());
            format_font_open(&mut app,&mut tree,size);let at=format_at(&app,&mut tree,size,"Georgia",|r|r.y>145.&&r.x>400.);
            let(st,msgs)=event_at(&app,&mut tree,size,at,Event::Mouse(mouse::Event::CursorMoved{position:at}));assert_eq!(st,event::Status::Captured);assert!(msgs.iter().any(|m|matches!(m,Message::FontGridAction(_,FontGridAction::Preview(s))if s=="Georgia")));for m in msgs{send(&mut app,m);}
            assert!(app.font_preview.as_ref().is_some_and(|p|p.0.plain_text().contains("Уникальный текст А")));assert_eq!(app.editor.document(),&doc_a);assert_eq!(app.editor.selection_range(),selection);
            let(_,old_font)=format_font_option(&app,&mut tree,size,"Georgia");let old_close=format_native_escape(&mut app,&mut tree,size,win,at).into_iter().find(|m|matches!(m,Message::FontGridAction(_,FontGridAction::Close))).expect("actual old Escape close callback");
            let mut issues=Vec::new();if app.font_preview.is_some(){issues.push("preview retained after native Escape");}
            format_open_page(&mut app,&mut tree,size,b,"Глава Б");let doc_b=app.editor.document().clone();format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyA,"ф",Modifiers::CTRL,None);
            format_font_open(&mut app,&mut tree,size);frame(&app,&mut tree,size,1.,"font-preview-reopen-B");
            if app.font_preview.as_ref().is_some_and(|p|p.0.plain_text()!=doc_b.plain_text()){issues.push("old A preview displayed while B open");}
            let current_selection=app.editor.selection_range();send(&mut app,old_font);
            if app.editor.document()!=&doc_b||!app.font_grid_open{issues.push("old native A font action mutated B or closed its newer grid");}
            // Actual fresh B hover and choice still work; replaying the old
            // native Escape close must not consume the new live popup.
            let at_b=format_at(&app,&mut tree,size,"Tahoma",|r|r.y>145.&&r.x>400.);let(_,msgs)=event_at(&app,&mut tree,size,at_b,Event::Mouse(mouse::Event::CursorMoved{position:at_b}));assert!(msgs.iter().any(|m|matches!(m,Message::FontGridAction(_,FontGridAction::Preview(s))if s=="Tahoma")));for m in msgs{send(&mut app,m);}
            assert!(app.font_preview.as_ref().is_some_and(|p|p.0.plain_text()==doc_b.plain_text()));send(&mut app,old_close);assert!(app.font_grid_open);assert!(app.font_preview.as_ref().is_some_and(|p|p.0.plain_text()==doc_b.plain_text()));
            let(_,current)=format_font_option(&app,&mut tree,size,"Tahoma");send(&mut app,current);assert!(!app.font_grid_open&&app.font_preview.is_none());assert_ne!(app.editor.document(),&doc_b);send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
            format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL,None);assert_eq!(app.editor.document(),&doc_b);
            format_open_page(&mut app,&mut tree,size,a,"Глава А");format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyA,"ф",Modifiers::CTRL,None);let current=format!("{:.0}",app.editor.cursor_font_size());let old_size=format_size_pick(&app,&mut tree,size,&current,"24");
            format_open_page(&mut app,&mut tree,size,b,"Глава Б");format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyA,"ф",Modifiers::CTRL,None);
            send(&mut app,old_size);if app.editor.document()!=&doc_b{issues.push("old native A size choice mutated B");}
            if app.editor.document()!=&doc_b{format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL,None);}assert_eq!(app.editor.document(),&doc_b);
            format_open_page(&mut app,&mut tree,size,a,"Глава А");format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyA,"ф",Modifiers::CTRL,None);let(_,old_bold)=locate(&app,&mut tree,size,false,|r|(r.width-TOOL_BTN).abs()<0.5&&(r.height-TOOL_BTN).abs()<0.5,|m|matches!(m,Message::ScopedCharacter(_,CharacterPick::Bold)));
            format_open_page(&mut app,&mut tree,size,b,"Глава Б");format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyA,"ф",Modifiers::CTRL,None);send(&mut app,old_bold);if app.editor.document()!=&doc_b{issues.push("old native A bold button mutated B");}
            eprintln!("FORMAT stale actual issues: {issues:?}, B selection {current_selection:?}");
            if app.editor.document()!=&doc_b{format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL,None);}assert_eq!(app.editor.document(),&doc_b);assert_eq!(db.list_pages().unwrap(),original);
            assert!(issues.is_empty(),"stale native formatting issues: {issues:?}");
        });
    }

    #[test]
    fn actual_mixed_formatting_selection_does_not_claim_one_style_and_bulk_picks_preserve_content() {
        let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("format-mixed.nw");let db=ProjectDatabase::open(&path).unwrap();let page=db.create_page("Рукопись",PageKind::Page,None).unwrap();
            let html="<h2 style='text-align:right;'><span style='font-family:Georgia;font-size:24pt;'>Первый</span></h2><ul><li style='text-align:center;'><span style='font-family:Tahoma;font-size:18pt;'>Второй</span></li></ul>";
            db.update_page(page,&PagePatch{content:Some(html.into()),..Default::default()}).unwrap();let raw=db.get_page(page).unwrap().unwrap();let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());app.show_pages=true;app.show_world=true;let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::SetToolPosition("top".into()));let mut tree=Tree::empty();
            let doc=app.editor.document().clone();let original_text=doc.plain_text();let ps=doc.blocks.iter().filter_map(|b|if let Block::Paragraph(p)=b{Some(p)}else{None}).collect::<Vec<_>>();assert_eq!(ps.len(),2);assert_ne!(ps[0].heading,ps[1].heading);assert_ne!(ps[0].list,ps[1].list);assert_ne!(ps[0].style.align,ps[1].style.align);eprintln!("MIXED fixture {ps:?}");
            format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyA,"ф",Modifiers::CTRL,None);let selection=app.editor.selection_range().unwrap();assert_eq!(selection.0,EditorPosition{block:0,offset:0});let rev=app.editor.document_revision();
            let base=geometry(&app,&mut tree,size).0;
            for dark in [true,false]{
                send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));let labels=format_labels(&app,&mut tree,size);let toolbar=labels.iter().filter(|(_,r)|r.y>100.&&r.y<145.&&r.x>300.&&r.x<1000.).map(|(s,_)|s.clone()).collect::<Vec<_>>();eprintln!("MIXED actual dark={dark} toolbar {toolbar:?}");
                let mixed=toolbar.iter().filter(|s|s.as_str()=="Разные").count();
                let compact_mixed=toolbar.iter().filter(|s|matches!(s.as_str(),"Разн."|"≠")).count();
                let issue=mixed!=3||compact_mixed!=1||!toolbar.iter().any(|s|s=="—");frame(&app,&mut tree,size,1.,&format!("mixed-format-dark{dark}"));assert_eq!(app.editor.document_revision(),rev);assert_eq!(db.get_page(page).unwrap().unwrap(),raw);
                assert!(!issue,"mixed selection toolbar claimed one current formatting rather than mixed: {toolbar:?}");
                for (text,bounds) in labels.iter().filter(|(t,r)|matches!(t.as_str(),"Разные"|"Разн."|"≠"|"—")&&r.y>100.&&r.y<145.){
                    let available=if matches!(text.as_str(),"Разн."|"≠"){toolbar_slots(2)-16.-FONT_SMALL}else{bounds.width};
                    assert!(board_cards::label_width(text,FONT_UI,false)<=available+0.5,"mixed label must fit actual painted bounds {text:?} {bounds:?}");
                }
                assert_eq!(geometry(&app,&mut tree,size).0,base,"mixed indicator must preserve fixed native geometry across themes");
            }
            // Locate each actual PickList trigger by its laid-out label region,
            // independent of whether the current value is mixed or uniform.
            let pick=|app:&App,tree:&mut Tree,range:(f32,f32),value:&str,which:usize|{
                let labels=format_labels(app,tree,size);let at=labels.iter().find(|(t,r)|t!="\u{e800}"&&r.y>100.&&r.y<145.&&r.x>range.0&&r.x<range.1).unwrap_or_else(||panic!("actual pick trigger {range:?}: {labels:?}")).1.center();
                assert!(click(app,tree,size,at).is_empty());let options=match which{0=>style_options(),1=>align_options(),_=>list_options()};let index=options.iter().position(|v|v==value).unwrap();
                let (_,over)=geometry(app,tree,size);let menu=over.iter().copied().find(|r|r.x<at.x&&at.x<r.x+r.width&&(r.height/options.len() as f32-27.9).abs()<0.5).unwrap_or_else(||panic!("actual pick menu {value}: {over:?}"));
                let at=Point::new(menu.center_x(),menu.y+menu.height/options.len() as f32*(index as f32+0.5));let mut out=event_at(app,tree,size,at,Event::Mouse(mouse::Event::CursorMoved{position:at})).1;out.extend(click(app,tree,size,at));
                out.into_iter().find(|m|matches!((which,m),(0,Message::ScopedParagraph(_,ParagraphPick::Style(v)))if v==value)||matches!((which,m),(1,Message::ScopedParagraph(_,ParagraphPick::Align(v)))if v==value)||matches!((which,m),(2,Message::ScopedParagraph(_,ParagraphPick::List(v)))if v==value)).expect("native scoped paragraph pick")
            };
            let mut reference=Editor::new(doc.clone());reference.set_cursor(selection.0,false);reference.set_cursor(selection.1,true);
            for (range,value,kind) in [((345.,470.),"Заголовок 1",0usize),((760.,852.),"Справа",1),((860.,914.),"Цифры",2)]{
                let m=pick(&app,&mut tree,range,value,kind);send(&mut app,m);match kind{0=>reference.set_heading(Some(1)),1=>reference.set_alignment(Align::Right),_=>reference.set_list(Some(ListKind::Decimal))};assert_eq!(app.editor.document(),reference.document());assert_eq!(app.editor.selection_range(),reference.selection_range());assert_eq!(app.editor.document().plain_text(),original_text);
            }
            // Actual mixed root selection remains active across all three
            // paragraph pickers and current font/size choices.
            format_font_open(&mut app,&mut tree,size);let(_,m)=format_font_option(&app,&mut tree,size,"Georgia");send(&mut app,m);send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));reference.set_font_family(Some("Georgia"));
            let current=format!("{:.0}",app.editor.cursor_font_size());let m=format_size_pick(&app,&mut tree,size,&current,"20");send(&mut app,m);reference.set_font_size(20.);assert_eq!(app.editor.document(),reference.document());assert_eq!(app.editor.selection_range(),reference.selection_range());assert_eq!(app.editor.document().plain_text(),original_text);
            let expected=reference.document().clone();format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL,None);assert!(reference.undo());assert_eq!(app.editor.document(),reference.document());format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyY,"н",Modifiers::CTRL,None);assert_eq!(app.editor.document(),&expected);send(&mut app,Message::Tool(Tool::Save));assert_eq!(db.get_page(page).unwrap().unwrap().content,expected.to_html());
        });
    }

    // The full Russian label must be visible, not merely present in the
    // element tree. At minimum window size measure actual shaped runs and
    // visible paint bounds in the same live anchored overlay that receives
    // mouse events. Check both workspaces, all docking alignments/themes.
    #[test]
    fn audit56_actual_map_palette_escape_zoom_and_localized_controls() {
        let temp=tempfile::tempdir().unwrap();
        for (locale,size,dark) in [(i18n::Locale::Ja,Size::new(1500.,800.),true),(i18n::Locale::Es,Size::new(1920.,900.),false)] {
            let tag=format!("{}-{}",locale.code(),size.width as u32);
            settings::with_test_file(temp.path().join(format!("{tag}.json")),||{
                let path=temp.path().join(format!("{tag}.nw"));let db=ProjectDatabase::open(&path).unwrap();
                db.create_page("Рукопись",PageKind::Page,None).unwrap();
                let (map,_)=db.create_map_file_verified(None,Some(MapData::default().to_value())).unwrap();
                let (mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path);
                send(&mut app,Message::SelectTab(map));send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                app.settings.language=locale;app.show_pages=true;app.show_world=true;
                let mut tree=Tree::empty();let square=|r:Rectangle|(r.width-TOOL_BTN).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2;
                let (_,m)=locate(&app,&mut tree,size,false,|r|(r.width-48.).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.map_ink_intent(),Message::MapBrushPalette));send(&mut app,m);
                let (_,m)=locate(&app,&mut tree,size,true,|r|(r.width-24.).abs()<0.2&&(r.height-24.).abs()<0.2,|m|matches!(m.map_ink_intent(),Message::MapQuickColor(0x3975b7)));send(&mut app,m);
                send(&mut app,Message::MapDrawStart{x:10.,y:10.});send(&mut app,Message::MapDrawMove{x:20.,y:30.});send(&mut app,Message::MapDrawFinish);
                let old=app.map.drawings.clone();assert_eq!(old.len(),1);
                let markers=app.map.markers.clone();let connections=app.map.connections.clone();
                let finish=|app:&App,tree:&mut Tree|locate(app,tree,size,true,|r|(r.width-DRAW_FINISH_W).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,
                    |m|matches!(m.map_ink_intent(),Message::MapScopedAction{action,..}if matches!(action.as_ref(),Message::Tool(Tool::MapSelect))));
                let (r,_)=finish(&app,&mut tree);
                let labels=format_labels(&app,&mut tree,size);
                let text=i18n_catalog::tr(locale,UiKey::DrawFinish);
                assert!(labels.iter().any(|(s,b)|s==text&&r.contains(b.center())&&b.x+b.width<=r.x+r.width+0.5));
                frame(&app,&mut tree,size,1.,&format!("audit56-map-{tag}-strip"));
                let open=|app:&mut App,tree:&mut Tree|{let(_,m)=locate(app,tree,size,true,square,|m|matches!(m.map_ink_intent(),Message::MapPaletteRing));send(app,m);send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
                open(&mut app,&mut tree);
                let p=panel(&app,&mut tree,size,240.);
                let labels=format_labels(&app,&mut tree,size);
                for key in [UiKey::ShellBrightness,UiKey::DrawPencilThickness,UiKey::ShellApply,UiKey::ShellDefault]{
                    let text=i18n_catalog::tr(locale,key);assert!(labels.iter().any(|(s,b)|s==text&&p.contains(b.center())&&b.x+b.width<=p.x+p.width+0.5),"missing/clipped map palette label {text} {labels:?}");
                }
                let zoom=app.map_zoom;let offset=app.map_offset;
                let (status,messages)=event_at(&app,&mut tree,size,p.center(),Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Lines{x:0.,y:3.}}));
                assert_eq!(status,event::Status::Captured);for m in messages{send(&mut app,m);}
                assert_eq!(app.map_zoom,zoom);assert_eq!(app.map_offset,offset);
                let (_,m)=locate(&app,&mut tree,size,true,|r|r.width>50.&&r.height>8.&&r.height<30.,|m|matches!(m,Message::PaletteAction(_,PaletteAction::MapWidth(_))));
                let Message::PaletteAction(_,PaletteAction::MapWidth(width))=m else{panic!()};send(&mut app,m);assert_eq!(app.map_studio.brush_width(),width);
                let (_,m)=locate(&app,&mut tree,size,true,|r|r.width>50.&&r.height>8.&&r.height<30.,|m|matches!(m,Message::PaletteAction(_,PaletteAction::Value(_))));
                send(&mut app,m);
                frame(&app,&mut tree,size,1.,&format!("audit56-map-{tag}-palette"));
                let esc=|app:&mut App,tree:&mut Tree,point:Point|{
                    let key=Key::Named(Named::Escape);
                    let e=Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(keyboard::key::Code::Escape),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:None});
                    let(status,messages)=event_at(app,tree,size,point,e.clone());
                    let relay=App::keyboard_message(&e,status,win).expect("one global Escape");
                    eprintln!("MAP Escape {tag} status {status:?}, native {messages:?}, relay {relay:?}");
                    for m in messages{send(app,m);}send(app,relay);
                };
                esc(&mut app,&mut tree,p.center());
                assert!(app.map_drawing_mode&&!app.color_window&&!app.map_studio.brush_palette_open);assert!(app.palette_origin.is_none());
                assert_eq!(app.map_studio.brush_width(),width);assert_eq!(app.map.drawings,old);
                frame(&app,&mut tree,size,1.,&format!("audit56-map-{tag}-first-escape"));
                open(&mut app,&mut tree);
                esc(&mut app,&mut tree,Point::new(size.width*0.5,size.height*0.5));
                assert!(app.map_drawing_mode&&!app.color_window);
                actual_history_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL);assert!(app.map.drawings.is_empty());
                actual_history_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyY,"н",Modifiers::CTRL);assert_eq!(app.map.drawings,old);
                esc(&mut app,&mut tree,Point::new(size.width*0.5,size.height*0.5));assert!(!app.map_drawing_mode);
                assert_eq!(app.map.drawings,old);assert_eq!(app.map.markers,markers);assert_eq!(app.map.connections,connections);
                frame(&app,&mut tree,size,1.,&format!("audit56-map-{tag}-second-escape"));
            });
        }
    }

    #[test]
    fn actual_drawing_main_trigger_toggles_both_surfaces_and_ring_is_only_details() {
        use ink_annotations::{Action,Pen};
        let td=tempfile::tempdir().unwrap();
        settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("Drawing toggle.nw");let db=ProjectDatabase::open(&path).unwrap();
            let page=db.create_page("Глава",PageKind::Page,None).unwrap();
            db.update_page(page,&PagePatch{content:Some("<p>Сохранить текст главы.</p>".into()),..Default::default()}).unwrap();
            let(map,_)=db.create_map_file_verified(None,Some(MapData::default().to_value())).unwrap();
            let (mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());
            app.show_pages=true;app.show_world=true;
            let tick=|app:&mut App|send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
            let square=|r:Rectangle|(r.width-TOOL_BTN).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2;
            for (dark,position,size) in [(true,"top",Size::new(1500.,800.)),(false,"bottom",Size::new(1920.,1080.))] {
                send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                send(&mut app,Message::SetToolPosition(position.into()));
                send(&mut app,Message::WindowResized(win,size.width,size.height));
                for editor in [true,false] {
                    send(&mut app,Message::SelectTab(if editor{page}else{map}));tick(&mut app);
                    let mut tree=Tree::empty();
                    let active=|a:&App|if editor{a.ink.mode()}else{a.map_drawing_mode};
                    let detailed=|a:&App|if editor{a.ink.panel_visible()}else{a.map_studio.brush_palette_open||a.color_window};
                    let erasing=|a:&App|if editor{a.ink.erasing()}else{a.map_studio.erasing};
                    let trigger=|m:&Message|if editor{matches!(m.ink_intent(),Some(Action::PanelToggle))}else{matches!(m.map_ink_intent(),Message::MapBrushPalette)};
                    let ring=|m:&Message|if editor{matches!(m.ink_intent(),Some(Action::PaletteRing))}else{matches!(m.map_ink_intent(),Message::MapPaletteRing)};
                    let finish=|m:&Message|if editor{matches!(m.ink_intent(),Some(Action::FinishDrawing))}else{matches!(m.map_ink_intent(),Message::MapScopedAction{action,..}if matches!(action.as_ref(),Message::Tool(Tool::MapSelect)))};
                    let main_click=|a:&mut App,tr:&mut Tree| {
                        let (rect,_)=locate(a,tr,size,false,|r|(r.width-48.).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,trigger);
                        let at=rect.center();
                        let (_,mut messages)=event_at(a,tr,size,at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
                        assert!(!messages.iter().any(trigger),"drawing acted before release");
                        crate::topbar_modern_tests::assert_pressed_frame_at(a,tr,size,at);
                        messages.extend(event_at(a,tr,size,at,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))).1);
                        assert_eq!(messages.iter().filter(|m|trigger(m)).count(),1,"one native main action: {messages:?}");
                        assert!(!messages.iter().any(|m|matches!(m.ink_intent(),Some(Action::PanelClose))||matches!(m,Message::PaletteAction(_,PaletteAction::Close))));
                        for m in messages{send(a,m);}tick(a);
                        rect
                    };
                    let open_ring=|a:&mut App,tr:&mut Tree| {
                        let(_,m)=locate(a,tr,size,true,square,ring);send(a,m);tick(a);assert!(detailed(a));
                    };
                    assert!(!active(&app)&&!detailed(&app));
                    if editor {
                        app.editor.set_cursor(EditorPosition{block:0,offset:2},false);
                        app.editor.set_cursor(EditorPosition{block:0,offset:5},true);
                    }
                    let selection=app.editor.selection_range();let before=app.editor.document().clone();
                    let anchor=main_click(&mut app,&mut tree);
                    assert!(active(&app)&&!detailed(&app));
                    let (_,fin)=locate(&app,&mut tree,size,true,|r|(r.width-DRAW_FINISH_W).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,finish);
                    frame(&app,&mut tree,size,1.,&format!("a62-{}-{dark}-strip",if editor{"editor"}else{"map"}));
                    // One real stroke, followed by Undo and Redo, before any
                    // exit; compare persistence across toggles.
                    let (p,q)=(Point::new(size.width*0.47,size.height*0.41),Point::new(size.width*0.51,size.height*0.46));
                    for (at,e) in [(p,mouse::Event::ButtonPressed(mouse::Button::Left)),(q,mouse::Event::CursorMoved{position:q}),(q,mouse::Event::ButtonReleased(mouse::Button::Left))] {
                        let(status,msgs)=event_at(&app,&mut tree,size,at,Event::Mouse(e));assert_eq!(status,event::Status::Captured,"draw {msgs:?}");
                        for m in msgs{send(&mut app,m);}
                    }
                    let ink=db.get_page_ink_raw(page).unwrap();let map_saved=app.map.clone();
                    if editor{assert!(ink.is_some());}else{assert!(!map_saved.drawings.is_empty());}
                    actual_history_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL);
                    actual_history_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyY,"н",Modifiers::CTRL);
                    assert_eq!(db.get_page_ink_raw(page).unwrap(),ink);assert_eq!(app.map,map_saved);
                    let exit_anchor=main_click(&mut app,&mut tree);
                    // The map's current mode/status caption can shift the
                    // toolbar vertically by a few pixels. The button size is
                    // fixed and every click uses its freshly measured bounds.
                    assert_eq!(exit_anchor.size(),anchor.size());
                    assert!(!active(&app)&&!detailed(&app));send(&mut app,fin);assert!(!active(&app));
                    assert_eq!(db.get_page_ink_raw(page).unwrap(),ink);assert_eq!(app.map,map_saved);
                    assert_eq!(app.editor.document(),&before);assert_eq!(app.editor.selection_range(),selection);
                    // Active eraser also exits, rather than silently selecting pencil.
                    main_click(&mut app,&mut tree);
                    let (_,m)=locate(&app,&mut tree,size,true,square,|m|if editor{matches!(m.ink_intent(),Some(Action::AdjacentTool{pen:Pen::Eraser,..}))}else{matches!(m.map_ink_intent(),Message::MapScopedAction{action,..}if matches!(action.as_ref(),Message::MapAdjacentTool(true)))});
                    send(&mut app,m);assert!(erasing(&app));main_click(&mut app,&mut tree);assert!(!active(&app)&&!detailed(&app));
                    main_click(&mut app,&mut tree);assert!(active(&app)&&!erasing(&app));
                    open_ring(&mut app,&mut tree);
                    frame(&app,&mut tree,size,1.,&format!("a62-{}-{dark}-ring",if editor{"editor"}else{"map"}));
                    // An outside press/release (including a gesture ending on
                    // the anchor) dismisses only detail, without click-through.
                    let (live_anchor,_)=locate(&app,&mut tree,size,false,
                        |r|(r.width-48.).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,trigger);
                    let outside=Point::new(80.,size.height*0.6);
                    let(_,msgs)=event_at(&app,&mut tree,size,outside,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));assert!(msgs.is_empty());
                    let(_,msgs)=event_at(&app,&mut tree,size,live_anchor.center(),Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
                    assert!(!msgs.iter().any(trigger));for m in msgs{send(&mut app,m);}tick(&mut app);
                    assert!(active(&app)&&!detailed(&app));
                    open_ring(&mut app,&mut tree);
                    if editor{
                        let field=geometry(&app,&mut tree,size).1.into_iter().find(|r|(r.width-82.).abs()<0.2&&r.height>12.&&r.height<40.).expect("hex field");
                        for m in click(&app,&mut tree,size,field.center()){send(&mut app,m);}
                    }
                    main_click(&mut app,&mut tree);assert!(!active(&app)&&!detailed(&app));
                    frame(&app,&mut tree,size,1.,&format!("a62-{}-{dark}-finished",if editor{"editor"}else{"map"}));
                    assert_eq!(db.get_page_ink_raw(page).unwrap(),ink);assert_eq!(app.map,map_saved);assert_eq!(app.editor.document(),&before);
                    // After closing a focused ring, a real key is routed back
                    // to the original manuscript selection, not the hex field.
                    if editor{
                        assert_eq!(app.editor.selection_range(),selection);
                        let k=Key::Character("X".into());let ev=Event::Keyboard(keyboard::Event::KeyPressed{key:k.clone(),modified_key:k,physical_key:keyboard::key::Physical::Code(keyboard::key::Code::KeyX),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:Some("X".into())});
                        let(status,msgs)=event_at(&app,&mut tree,size,p,ev.clone());assert_eq!(status,event::Status::Ignored);for m in msgs{send(&mut app,m);}
                        send(&mut app,App::keyboard_message(&ev,status,win).expect("native manuscript key"));
                        assert_ne!(app.editor.document(),&before);assert!(app.editor.document().to_html().contains("X"));
                        actual_history_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL);assert_eq!(app.editor.document(),&before);
                        assert_eq!(db.get_page_ink_raw(page).unwrap(),ink);
                    }
                }
            }
        });
    }

    #[test]
    fn actual_drawing_finish_label_is_fully_painted_and_clickable() {
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        const LABEL:&str="Закончить рисование";
        use iced::advanced::graphics::text::Paragraph;
        use iced::advanced::text::{LineHeight,Paragraph as _,Shaping,Text,Wrapping};
        // Cluster indices in Basic shaping restart within words in this
        // renderer, so compare full glyph count and measured run width
        // to an unbounded same-font reference (not UTF-8/cluster indices).
        let reference=Paragraph::with_text(Text{content:LABEL,bounds:Size::INFINITY,
            size:iced::Pixels(FONT_UI),line_height:LineHeight::default(),font:iced::Font::DEFAULT,
            horizontal_alignment:iced::alignment::Horizontal::Left,vertical_alignment:iced::alignment::Vertical::Top,
            shaping:Shaping::Basic,wrapping:Wrapping::None});
        let run=reference.buffer().layout_runs().next().unwrap();
        let expected_glyphs=run.glyphs.len();
        let expected_width=run.line_w;
        assert!(expected_glyphs>=18&&expected_width>130.);
        let td=tempfile::tempdir().unwrap();
        settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("finish-label.nw");
            let db=ProjectDatabase::open(&path).unwrap();
            let page=db.create_page("Глава",PageKind::Page,None).unwrap();
            db.update_page(page,&PagePatch{content:Some("<p>Тест</p>".into()),..Default::default()}).unwrap();
            let(mapfile,_)=db.create_map_file_verified(None,Some(MapData::default().to_value())).unwrap();drop(db);
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path);
            app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));
            let mut violations=vec![];
            for surface in [TabKind::Editor,TabKind::Map] {
                send(&mut app,Message::SelectTab(if surface==TabKind::Editor{page}else{mapfile}));
                assert_eq!(app.active_tab(),surface);
                for dark in [false,true] {
                    send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                    for align in [settings::ToolbarAlignment::Center,settings::ToolbarAlignment::Left,settings::ToolbarAlignment::Right] {
                        send(&mut app,Message::SetToolbarAlignment(align));
                        let mut tree=Tree::empty();
                        let is_editor=surface==TabKind::Editor;
                        let(_,start)=locate(&app,&mut tree,size,false,
                            |b|(b.width-48.).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1,
                            |m|if is_editor{matches!(m.ink_intent(),Some(ink_annotations::Action::PanelToggle))}else{matches!(m.map_ink_intent(),Message::MapBrushPalette)});
                        send(&mut app,start);
                        let finish_action=|m:&Message|if is_editor{matches!(m.ink_intent(),Some(ink_annotations::Action::FinishDrawing))}
                            else{matches!(m.map_ink_intent(),Message::MapScopedAction{action,..} if matches!(action.as_ref(),Message::Tool(Tool::MapSelect)))};
                        let (finish,action)=locate(&app,&mut tree,size,true,|b|b.width>=150.&&(b.height-TOOL_BTN).abs()<0.1,finish_action);
                        let (tool,_)=locate(&app,&mut tree,size,true,|b|(b.width-TOOL_BTN).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1,
                            |m|if is_editor{matches!(m.ink_intent(),Some(ink_annotations::Action::AdjacentTool{..}))}
                                else{matches!(m.map_ink_intent(),Message::MapScopedAction{action,..} if matches!(action.as_ref(),Message::MapAdjacentTool(_)))});
                        assert!(tool.y+tool.height<=finish.y+0.1);
                        assert!(finish.x>=0.&&finish.y>=0.&&finish.x+finish.width<=size.width&&finish.y+finish.height<=size.height);
                        let result={
                            let mut el=app.main_view();tree.diff(el.as_widget());
                            let mut r=software();let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
                            let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
                            if let Some(mut o)=el.as_widget_mut().overlay(&mut tree,Layout::new(&n),&r,Vector::ZERO){
                                let on=o.layout(&r,size);let l=Layout::new(&on);
                                r.with_layer(l.bounds(),|r|o.draw(r,&theme,&style,l,mouse::Cursor::Unavailable));
                            }
                            let Renderer::Secondary(mut skia)=r else{panic!()};
                            skia.layers().iter().flat_map(|layer|&layer.text).find_map(|item|item.as_slice().iter().find_map(|t|{
                                let RenderedText::Paragraph{paragraph,..}=t else{return None};
                                let p=paragraph.upgrade()?;
                                if p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")!=LABEL{return None;}
                                let runs=p.buffer().layout_runs().collect::<Vec<_>>();
                                let glyph_count=runs.iter().map(|r|r.glyphs.len()).sum::<usize>();
                                let width=runs.iter().map(|r|r.line_w).fold(0.,f32::max);
                                let visible=t.visible_bounds()?*item.transformation();
                                Some((runs.len(),glyph_count,width,visible))
                            }))
                        };
                        let good=result.is_some_and(|(count,glyphs,width,b)|count==1&&glyphs==expected_glyphs&&(width-expected_width).abs()<0.5
                            &&width<=b.width+0.5&&b.x>=finish.x&&b.y>=finish.y
                            &&b.x+b.width<=finish.x+finish.width+0.5&&b.y+b.height<=finish.y+finish.height+0.5);
                        eprintln!("{surface:?} dark={dark} align={align:?}: finish={finish:?}, label={result:?}, reference glyphs={expected_glyphs}, width={expected_width}");
                        if !good{violations.push(format!("{surface:?} dark={dark} {align:?}: {result:?}"));}
                        if align==settings::ToolbarAlignment::Center{
                            frame(&app,&mut tree,size,1.,&format!("finish-{surface:?}-dark{dark}"));
                        }
                        send(&mut app,action);
                        assert!(!app.ink.mode()&&!app.map_drawing_mode);
                    }
                }
            }
            assert!(violations.is_empty(),"clipped drawing label: {violations:?}");
        });
    }
    #[test]
    fn actual_shared_color_palette_rejects_old_editor_actions_in_new_owners() {
        let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("color-owners.nw");let db=ProjectDatabase::open(&path).unwrap();
            let a=db.create_page("Первый цвет",PageKind::Page,None).unwrap();let b=db.create_page("Второй цвет",PageKind::Page,None).unwrap();
            db.update_page(a,&PagePatch{content:Some("<p>Точный текст</p>".into()),..Default::default()}).unwrap();
            let png=td.path().join("unchanged-color-fixture.png");image::RgbaImage::from_pixel(34,28,image::Rgba([251,17,43,255])).save(&png).unwrap();let asset=db.add_asset(&png).unwrap();let asset_path=db.resolve_asset_path(&asset);let asset_bytes=std::fs::read(&asset_path).unwrap();
            db.update_page(b,&PagePatch{content:Some(format!("<p>Точный текст <img src='{asset}' width='34' height='28'></p>")),..Default::default()}).unwrap();
            let raw_a=db.get_page(a).unwrap().unwrap();let raw_b=db.get_page(b).unwrap().unwrap();let settings_path=td.path().join("settings.json");
            let (mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::SetToolPosition("top".into()));let mut tree=Tree::empty();
            let narrow=|r:Rectangle|(r.width-48.).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2;let swatch=|r:Rectangle|(r.width-24.).abs()<0.2&&(r.height-24.).abs()<0.2;
            let open=|app:&mut App,tree:&mut Tree|{let(_,m)=locate(app,tree,size,false,narrow,|m|matches!(m,Message::ColorWindow(true)));send(app,m);send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
            let choose=|app:&App,tree:&mut Tree,code:&str|locate(app,tree,size,true,swatch,|m|matches!(m,Message::PaletteAction(_,PaletteAction::Set(Some(s))) if s==code)).1;
            let close=|app:&mut App,tree:&mut Tree|format_native_escape(app,tree,size,win,Point::new(600.,450.));
            format_open_page(&mut app,&mut tree,size,a,"Первый цвет");format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyA,"ф",Modifiers::CTRL,None);
            open(&mut app,&mut tree);let old=choose(&app,&mut tree,"#2e7d32");
            let(_,old_wheel)=locate(&app,&mut tree,size,true,|r|(r.width-COLOR_WHEEL_SIZE as f32).abs()<0.2&&(r.height-r.width).abs()<0.2,|m|matches!(m,Message::PaletteAction(_,PaletteAction::Wheel(..))));
            let(_,old_value)=locate(&app,&mut tree,size,true,|r|r.width>100.&&r.height>8.&&r.height<30.,|m|matches!(m,Message::PaletteAction(_,PaletteAction::Value(..))));
            frame(&app,&mut tree,size,1.,"old-editor-palette");
            let old_close=close(&mut app,&mut tree).into_iter().find(|m|matches!(m,Message::PaletteAction(_,PaletteAction::Close))).expect("actual palette close");
            format_open_page(&mut app,&mut tree,size,b,"Второй цвет");format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyA,"ф",Modifiers::CTRL,None);
            open(&mut app,&mut tree);let before=app.editor.document().clone();let rev=app.editor.document_revision();let selected=app.editor.selection_range();let before_hsv=app.color_hsv;let writes=app.project.as_ref().unwrap().db.connection().query_row("SELECT total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();let current=choose(&app,&mut tree,"#3975b7");
            send(&mut app,old_wheel.clone());send(&mut app,old_value.clone());assert_eq!(app.color_hsv,before_hsv);send(&mut app,old.clone());let wrong_document=app.editor.document()!=&before||app.editor.document_revision()!=rev;
            send(&mut app,old_close.clone());let wrong_close=!app.color_window;
            assert_eq!(app.editor.selection_range(),selected);assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("SELECT total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),writes);assert_eq!(db.get_page(b).unwrap().unwrap(),raw_b);
            assert!(app.color_window);send(&mut app,current);assert!(app.editor.document().to_html().contains("#3975b7"));assert!(app.color_window);
            let blue=app.editor.document().clone();let current=choose(&app,&mut tree,"#5e35b1");send(&mut app,current);
            let purple=app.editor.document().clone();assert!(purple.to_html().contains("#5e35b1"));assert!(app.color_window);assert_eq!(app.editor.selection_range(),selected);
            close(&mut app,&mut tree);format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL,None);assert_eq!(app.editor.document(),&blue);
            format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyY,"н",Modifiers::CTRL,None);assert_eq!(app.editor.document(),&purple);
            format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyS,"ы",Modifiers::CTRL,None);
            assert_eq!(ProjectDatabase::open(&path).unwrap().get_page(b).unwrap().unwrap().content,purple.to_html());assert!(purple.to_html().contains(&asset));assert_eq!(std::fs::read(&asset_path).unwrap(),asset_bytes);
            assert_eq!(db.get_page(a).unwrap().unwrap(),raw_a);
            open(&mut app,&mut tree);
            close(&mut app,&mut tree);
            send(&mut app,Message::Tab(TabKind::Map));let(_,m)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m.map_ink_intent(),Message::MapBrushPalette));send(&mut app,m);
            let(_,m)=locate(&app,&mut tree,size,true,|b|(b.width-TOOL_BTN).abs()<0.2&&(b.height-TOOL_BTN).abs()<0.2,|m|matches!(m.map_ink_intent(),Message::MapPaletteRing));send(&mut app,m);
            let brush=app.map_studio.brush_color().into_owned();let map_before=app.map.to_value();let map_hsv=app.map_studio.brush_hsv;send(&mut app,old_wheel.clone());send(&mut app,old_value.clone());assert_eq!(app.map_studio.brush_hsv,map_hsv);send(&mut app,old.clone());assert_eq!(app.map.to_value(),map_before);let wrong_brush=app.map_studio.brush_color()!=brush;frame(&app,&mut tree,size,1.,"old-editor-over-map");
            close(&mut app,&mut tree);let(_,m)=locate(&app,&mut tree,size,false,|r|r.y<34.&&r.x<400.&&r.width>=20.&&r.width<140.&&r.height>=14.,|m|matches!(m,Message::ToggleMenu(Menu::View)));send(&mut app,m);
            let(_,m)=locate(&app,&mut tree,size,false,|r|(r.width-28.).abs()<0.2&&(r.height-28.).abs()<0.2,|m|matches!(m,Message::AccentWindow));send(&mut app,m);
            let accent=app.settings.active_accent();let settings_before=std::fs::read(&settings_path).ok();let hsv=app.color_hsv;send(&mut app,old_wheel);send(&mut app,old_value);assert_eq!(app.color_hsv,hsv);send(&mut app,old);assert_eq!(std::fs::read(&settings_path).ok(),settings_before);let wrong_accent=app.settings.active_accent()!=accent;frame(&app,&mut tree,size,1.,"old-editor-over-accent");
            eprintln!("old editor native swatch changed document={wrong_document}, closed new palette={wrong_close}, changed map brush={wrong_brush}, changed accent={wrong_accent}");
            assert!(!wrong_document&&!wrong_close&&!wrong_brush&&!wrong_accent,"old native palette action escaped its owner");assert_eq!(std::fs::read(&asset_path).unwrap(),asset_bytes);assert_eq!(db.get_page(a).unwrap().unwrap(),raw_a);
        });
    }
    #[test]
    fn actual_reverse_uniform_selection_reports_selected_color_not_preceding_run() {
        let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("reverse-colors.nw");let db=ProjectDatabase::open(&path).unwrap();let page=db.create_page("Цвет выделения",PageKind::Page,None).unwrap();
            db.update_page(page,&PagePatch{content:Some("<p><span style=\"color:#e53935\">A</span><span style=\"color:#2e7d32\">B</span></p>".into()),..Default::default()}).unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path);app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::SetToolPosition("top".into()));let mut tree=Tree::empty();
            let named=|app:&mut App,tree:&mut Tree,named:Named,physical:keyboard::key::Code,mods:Modifiers|{
                let key=Key::Named(named);let event=Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(physical),location:keyboard::Location::Standard,modifiers:mods,text:None});
                let(st,msgs)=event_at(app,tree,size,Point::new(750.,400.),event.clone());assert_eq!(st,event::Status::Ignored);for m in msgs{assert!(matches!(m,Message::LeavePage(..)|Message::HoverPage(..)|Message::HoverItem(..)|Message::HoverPages(..)|Message::Noop));send(app,m);}
                send(app,App::keyboard_message(&event,st,win).unwrap());
            };
            named(&mut app,&mut tree,Named::End,keyboard::key::Code::End,Modifiers::CTRL);assert_eq!(app.editor.cursor().offset,2);
            named(&mut app,&mut tree,Named::ArrowLeft,keyboard::key::Code::ArrowLeft,Modifiers::SHIFT);
            let(start,end)=app.editor.selection_range().expect("native reverse selection");assert_eq!((start.offset,end.offset),(1,2));assert_eq!(app.editor.cursor().offset,1);
            let(anchor,_)=locate(&app,&mut tree,size,false,|r|(r.width-48.).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m,Message::ColorWindow(true)));
            let(base,_)=geometry(&app,&mut tree,size);let r=base.into_iter().find(|r|(r.width-13.).abs()<0.2&&(r.height-13.).abs()<0.2&&anchor.contains(r.center())).expect("native toolbar swatch");
            let pix=raster(&app,&mut tree,size,1.);let at=r.center();let c=&pix.data()[((at.y as u32*pix.width()+at.x as u32)*4)as usize..][..4];
            frame(&app,&mut tree,size,1.,"reverse-selected-swatch");eprintln!("actual reverse selected B green, chip native BGRA {c:?}, reported {:?}",app.editor.cursor_color());
            assert_eq!(c,&[0x32,0x7d,0x2e,255],"actual selected B is green; adjacent unselected A is red");
            let selected=app.editor.selection_range();let before=app.editor.document().clone();
            let(_,m)=locate(&app,&mut tree,size,false,|r|(r.width-48.).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m,Message::ColorWindow(true)));send(&mut app,m);send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
            let(_,m)=locate(&app,&mut tree,size,true,|r|(r.width-24.).abs()<0.2&&(r.height-24.).abs()<0.2,|m|matches!(m,Message::PaletteAction(_,PaletteAction::Set(Some(code)))if code=="#5e35b1"));send(&mut app,m);
            assert!(app.color_window,"valid next swatch keeps native palette open after reverse selection edit");assert_eq!(app.editor.selection_range(),selected);assert_eq!(app.editor.cursor_color().as_deref(),Some("#5e35b1"));
            format_native_escape(&mut app,&mut tree,size,win,Point::new(600.,450.));format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL,None);assert_eq!(app.editor.document(),&before);
            format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyA,"ф",Modifiers::CTRL,None);assert_eq!(app.editor.format_summary().color,None);
            let(base,_)=geometry(&app,&mut tree,size);let dash=base.into_iter().find(|r|(r.width-7.).abs()<0.2&&(r.height-2.).abs()<0.2&&anchor.contains(r.center())).expect("mixed selection renders a font-independent dash in original chip");
            let pix=raster(&app,&mut tree,size,1.);let c=pal_text();let expected=[(c.b*255.).round()as u8,(c.g*255.).round()as u8,(c.r*255.).round()as u8,255];
            let y=dash.center_y().floor()as u32;let x=dash.center_x().floor()as u32;
            for x in x-2..=x+2{let pixel=&pix.data()[((y*pix.width()+x)*4)as usize..][..4];assert_eq!(pixel,&expected,"native mixed dash interior");}
            frame(&app,&mut tree,size,1.,"mixed-selected-color");

        });
    }

    #[test]
    fn actual_text_palette_current_wheel_slider_apply_auto_and_caret_swatch_preserve_history() {
        let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("text-color-current.nw");let db=ProjectDatabase::open(&path).unwrap();let page=db.create_page("Цвет текста",PageKind::Page,None).unwrap();
            db.update_page(page,&PagePatch{content:Some("<p>Цвет текста</p>".into()),..Default::default()}).unwrap();let raw=db.get_page(page).unwrap().unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::SetToolPosition("top".into()));let mut tree=Tree::empty();
            let narrow=|r:Rectangle|(r.width-48.).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2;
            let open=|app:&mut App,tree:&mut Tree|{let(_,m)=locate(app,tree,size,false,narrow,|m|matches!(m,Message::ColorWindow(true)));send(app,m);send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
            let chip=|app:&App,tree:&mut Tree,expected:u32|{
                let(anchor,_)=locate(app,tree,size,false,narrow,|m|matches!(m,Message::ColorWindow(true)));
                let(base,_)=geometry(app,tree,size);let r=base.into_iter().find(|r|(r.width-13.).abs()<0.2&&(r.height-13.).abs()<0.2&&anchor.contains(r.center())).expect("actual 13 px toolbar swatch");
                let p=raster(app,tree,size,1.);let at=r.center();let c=&p.data()[((at.y as u32*p.width()+at.x as u32)*4)as usize..][..4];
                assert_eq!(c,&[(expected&255)as u8,((expected>>8)&255)as u8,((expected>>16)&255)as u8,255],"actual native BGRA swatch {r:?}");
            };
            for dark in [true,false]{
                send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                let labels=format_labels(&app,&mut tree,size);let r=labels.iter().find(|(t,r)|t=="Цвет текста"&&r.x>350.&&r.y>145.&&r.x.is_finite()&&r.y.is_finite()).unwrap().1;let at=Point::new(r.x+15.,r.y+5.);let m=click(&app,&mut tree,size,at).into_iter().find(|m|matches!(m,Message::Click{..})).expect("native caret");send(&mut app,m);
                assert!(app.editor.selection_range().is_none());let doc=app.editor.document().clone();let rev=app.editor.document_revision();let undo=app.editor.can_undo();let redo=app.editor.can_redo();
                open(&mut app,&mut tree);
                let(wheel,_)=locate(&app,&mut tree,size,true,|r|(r.width-COLOR_WHEEL_SIZE as f32).abs()<0.2&&(r.height-r.width).abs()<0.2,|m|matches!(m,Message::PaletteAction(_,PaletteAction::Wheel(..))));
                let point=Point::new(wheel.center_x()+60.,wheel.center_y()+25.);
                let msgs=click(&app,&mut tree,size,point);let m=msgs.into_iter().find(|m|matches!(m,Message::PaletteAction(_,PaletteAction::Wheel(..)))).expect("native noncenter wheel");send(&mut app,m);
                let(_,over)=geometry(&app,&mut tree,size);let slider=over.into_iter().find(|r|r.width>100.&&r.height>8.&&r.height<30.&&r.y>wheel.y+wheel.height&&r.y<wheel.y+wheel.height+75.).expect("actual brightness track");
                let point=Point::new(slider.x+slider.width*if dark{0.25}else{0.75},slider.center_y());let m=click(&app,&mut tree,size,point).into_iter().find(|m|matches!(m,Message::PaletteAction(_,PaletteAction::Value(..)))).expect("native brightness at different value");send(&mut app,m);
                let (h,s,v)=app.color_hsv;assert!(s>0.1&&v>0.1&&v<0.9);let c=hsv_color(h,s,v);let rgb=((c.r*255.).round()as u32)<<16|((c.g*255.).round()as u32)<<8|(c.b*255.).round()as u32;let code=format!("#{rgb:06x}");
                let(_,m)=locate(&app,&mut tree,size,true,|r|r.width>50.&&r.height>15.&&r.height<40.,|m|matches!(m,Message::PaletteAction(_,PaletteAction::Set(Some(value)))if value==&code));send(&mut app,m);
                assert_eq!(app.editor.cursor_color().as_deref(),Some(code.as_str()));assert_eq!(app.editor.document(),&doc);assert_eq!(app.editor.document_revision(),rev);assert_eq!(app.editor.can_undo(),undo);assert_eq!(app.editor.can_redo(),redo);assert_eq!(db.get_page(page).unwrap().unwrap(),raw);
                format_native_escape(&mut app,&mut tree,size,win,Point::new(600.,450.));chip(&app,&mut tree,rgb);frame(&app,&mut tree,size,1.,&format!("caret-custom-dark{dark}"));
                // Reopen and choose Auto from the actual control. At a
                // collapsed caret this changes only next typing style.
                open(&mut app,&mut tree);let(_,m)=locate(&app,&mut tree,size,true,|r|r.width>25.&&r.height>15.&&r.height<40.,|m|matches!(m,Message::PaletteAction(_,PaletteAction::Set(None))));send(&mut app,m);
                assert_eq!(app.editor.cursor_color(),None);assert_eq!(app.editor.document(),&doc);assert_eq!(app.editor.document_revision(),rev);
                format_native_escape(&mut app,&mut tree,size,win,Point::new(600.,450.));chip(&app,&mut tree,0x000000);frame(&app,&mut tree,size,1.,&format!("caret-auto-dark{dark}"));
            }
            // Native selected-text swatch and reset retain all authored text,
            // produce two undo steps, and no write until save.
            format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyA,"ф",Modifiers::CTRL,None);let selected=app.editor.selection_range();let before=app.editor.document().clone();
            open(&mut app,&mut tree);let(_,m)=locate(&app,&mut tree,size,true,|r|(r.width-24.).abs()<0.2&&(r.height-24.).abs()<0.2,|m|matches!(m,Message::PaletteAction(_,PaletteAction::Set(Some(code)))if code=="#2e7d32"));send(&mut app,m);
            let colored=app.editor.document().clone();assert!(colored.to_html().contains("#2e7d32"));assert_eq!(app.editor.selection_range(),selected);
            let(_,m)=locate(&app,&mut tree,size,true,|r|r.width>25.&&r.height>15.&&r.height<40.,|m|matches!(m,Message::PaletteAction(_,PaletteAction::Set(None))));send(&mut app,m);
            let automatic=app.editor.document().clone();assert!(!automatic.to_html().contains("#2e7d32"));assert_eq!(app.editor.selection_range(),selected);assert_eq!(db.get_page(page).unwrap().unwrap(),raw);
            format_native_escape(&mut app,&mut tree,size,win,Point::new(600.,450.));format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL,None);assert_eq!(app.editor.document(),&colored);
            chip(&app,&mut tree,0x2e7d32);format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL,None);assert_eq!(app.editor.document(),&before);
            format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyY,"н",Modifiers::CTRL,None);assert_eq!(app.editor.document(),&colored);format_native_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyY,"н",Modifiers::CTRL,None);assert_eq!(app.editor.document(),&automatic);
            assert!(app.save_project());let stored=ProjectDatabase::open(&path).unwrap().get_page(page).unwrap().unwrap();if automatic==before{assert_eq!(stored,raw);}else{assert_eq!(stored.content,automatic.to_html());}
        });
    }
    #[test]
    fn actual_quick_selectors_anchor_and_preserve_colors_mouse_dpi_no_clickthrough(){
        let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("QA dropdown.nw");let db=ProjectDatabase::open(&path).unwrap();let page=db.create_page("Рукопись",PageKind::Page,None).unwrap();db.update_page(page,&PagePatch{content:Some("<p>Проверка цвета</p>".into()),..Default::default()}).unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path);app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(Tool::SetLight));
            let mut tree=Tree::empty();let narrow=|b:Rectangle|(b.width-48.).abs()<0.2&&(b.height-TOOL_BTN).abs()<0.2;
            let swatch=|b:Rectangle|(b.width-24.).abs()<0.2&&(b.height-24.).abs()<0.2;
            app.editor.set_cursor(EditorPosition{block:0,offset:0},false);app.editor.set_cursor(EditorPosition{block:0,offset:4},true);
            let selection=app.editor.selection_range();let before=geometry(&app,&mut tree,size).0;
            let (anchor,m)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m,Message::ColorWindow(true)));send(&mut app,m);
            assert_eq!(geometry(&app,&mut tree,size).0,before);let pop=panel(&app,&mut tree,size,240.);
            assert!((pop.y-anchor.y-anchor.height-GAP).abs()<0.2,"top {anchor:?} -> {pop:?}");
            assert_eq!(app.editor.selection_range(),selection);
            for scale in [1.,1.25,2.]{frame(&app,&mut tree,size,scale,&format!("editor-color-{}",(scale*100.)as u32));}
            let(_,m)=locate(&app,&mut tree,size,true,swatch,|m|matches!(m,Message::PaletteAction(_,PaletteAction::Set(Some(s))) if s=="#2e7d32"));send(&mut app,m);
            assert!(app.editor.document().to_html().to_lowercase().contains("#2e7d32"));
            let outside=Point::new(80.,600.);let(s,ms)=event_at(&app,&mut tree,size,outside,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));assert_eq!(s,event::Status::Captured);assert!(ms.is_empty());
            let(s,ms)=event_at(&app,&mut tree,size,outside,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));assert_eq!(s,event::Status::Captured);assert!(ms.iter().all(|m|matches!(m,Message::PaletteAction(_,PaletteAction::Close))));for m in ms{send(&mut app,m);}assert!(!app.color_window);
            // Same actual text selector at bottom opens upward.
            send(&mut app,Message::SetToolPosition("bottom".into()));let (anchor,m)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m,Message::ColorWindow(true)));send(&mut app,m);let p=panel(&app,&mut tree,size,240.);
            assert!((p.y+p.height+GAP-anchor.y).abs()<0.2,"bottom {anchor:?} -> {p:?}");frame(&app,&mut tree,size,1.,"editor-color-bottom");
            send(&mut app,Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None));assert!(!app.color_window);
            send(&mut app,Message::SetToolPosition("top".into()));send(&mut app,Message::Tab(TabKind::Map));
            let(_,m)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m.map_ink_intent(),Message::MapBrushPalette));send(&mut app,m);assert!(app.map_drawing_mode&&!app.color_window);let before=geometry(&app,&mut tree,size).0;
            // The ring opens details, still anchored to the main trigger;
            // the normal toolbar geometry does not change.
            let(anchor,_)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m.map_ink_intent(),Message::MapBrushPalette));
            let ring=|app:&App,tree:&mut Tree|locate(app,tree,size,true,|b|(b.width-TOOL_BTN).abs()<0.2&&(b.height-TOOL_BTN).abs()<0.2,|m|matches!(m.map_ink_intent(),Message::MapPaletteRing)).1;
            let m=ring(&app,&mut tree);send(&mut app,m);assert!(app.map_studio.brush_palette_open);
            let p=panel(&app,&mut tree,size,240.);assert!((p.y-anchor.y-anchor.height-GAP).abs()<0.2,"actual map anchor {anchor:?} -> {p:?}");assert_eq!(geometry(&app,&mut tree,size).0,before);
            frame(&app,&mut tree,size,1.,"map-palette-light");let(_,m)=locate(&app,&mut tree,size,true,swatch,|m|matches!(m,Message::PaletteAction(_,PaletteAction::Set(Some(s))) if s=="#3975b7"));send(&mut app,m);assert_eq!(app.map_studio.brush_color(),"#3975b7");
            let old=app.map.drawings.clone();let outside=Point::new(800.,650.);for m in click(&app,&mut tree,size,outside){assert!(matches!(m,Message::PaletteAction(_,PaletteAction::Close)));send(&mut app,m);}assert_eq!(app.map.drawings,old);assert!(app.map_drawing_mode&&!app.color_window);
            let from=Point::new(650.,500.);let to=Point::new(690.,545.);let mut emitted=vec![];
            for (p,e) in [(from,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))),(to,Event::Mouse(mouse::Event::CursorMoved{position:to})),(to,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)))] {
                for m in event_at(&app,&mut tree,size,p,e).1 {emitted.push(format!("{m:?}"));send(&mut app,m);}
            }
            assert_eq!(app.map.drawings.len(),old.len()+1,"actual map draw {emitted:?}");assert_eq!(app.map.drawings.last().unwrap().get("color").unwrap().as_str(),Some("#3975b7"));
            send(&mut app,Message::Tool(Tool::SetDark));assert_eq!(app.map_studio.brush_color(),"#3975b7");let m=ring(&app,&mut tree);send(&mut app,m);frame(&app,&mut tree,size,1.,"map-palette-dark");
            let eraser_choice=|b:Rectangle|(b.height-TOOL_BTN).abs()<0.2&&b.width>100.;
            let(_,stale)=locate(&app,&mut tree,size,true,eraser_choice,|m|matches!(m.map_ink_intent(),Message::MapEraserToggle));
            let drawings=app.map.drawings.clone();
            send(&mut app,Message::ColorWindow(false));send(&mut app,stale);
            assert!(app.map_drawing_mode&&!app.map_studio.erasing&&!app.color_window,"closed palette action must be inert");
            let m=ring(&app,&mut tree);send(&mut app,m);
            let(_,m)=locate(&app,&mut tree,size,true,eraser_choice,|m|matches!(m.map_ink_intent(),Message::MapEraserToggle));send(&mut app,m);
            assert!(app.map_studio.erasing&&app.map_drawing_mode&&!app.color_window&&!app.map_studio.brush_palette_open);
            assert_eq!(app.map.drawings,drawings,"selecting eraser is not erasing");
            let(_,m)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m.map_ink_intent(),Message::MapBrushPalette));send(&mut app,m);
            assert!(!app.map_drawing_mode&&!app.map_studio.erasing&&!app.color_window);
            assert_eq!(app.map_studio.brush_color(),"#3975b7");
            assert_eq!(app.map.drawings,drawings);
            // Open View and its custom accent button through actual hitboxes.
            let(_,m)=locate(&app,&mut tree,size,false,|b|b.y<34.&&b.x<400.&&b.width>=20.&&b.width<140.&&b.height>=14.,|m|matches!(m,Message::ToggleMenu(Menu::View)));send(&mut app,m);
            let(a,m)=locate(&app,&mut tree,size,false,|b|(b.width-28.).abs()<0.2&&(b.height-28.).abs()<0.2,|m|matches!(m,Message::AccentWindow));send(&mut app,m);assert!(app.color_accent&&app.menu_open==Some(Menu::View));
            let p=panel(&app,&mut tree,size,240.);assert!((p.y-a.y-a.height-GAP).abs()<0.2 || (p.y+p.height+GAP-a.y).abs()<0.2);frame(&app,&mut tree,size,1.,"view-accent-dropdown");
            let(_,m)=locate(&app,&mut tree,size,true,swatch,|m|matches!(m,Message::PaletteAction(_,PaletteAction::Set(Some(s))) if s=="#5e35b1"));send(&mut app,m);assert_eq!(app.settings.active_accent(),0x5e35b1);assert_eq!(app.map_studio.brush_color(),"#3975b7");
            for m in click(&app,&mut tree,size,Point::new(1400.,700.)){assert!(matches!(m,Message::PaletteAction(_,PaletteAction::Close)));send(&mut app,m);}assert!(app.menu_open.is_none()&&!app.color_window);assert_eq!(app.map.drawings.last().unwrap().get("color").unwrap().as_str(),Some("#3975b7"));
        });
    }
    #[test]
    fn actual_dropdown_open_middle_close_has_stable_layout_and_no_stale_actions(){
        let td=tempfile::tempdir().unwrap();
        settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("motion.nw");let db=ProjectDatabase::open(&path).unwrap();db.create_page("Навигация",PageKind::Page,None).unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path);
            let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));
            let mut tree=Tree::empty();let narrow=|b:Rectangle|(b.width-48.).abs()<0.2&&(b.height-TOOL_BTN).abs()<0.2;
            let(before,m)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m,Message::ColorWindow(true)));send(&mut app,m);
            let start=Instant::now();
            let paint=app.popup_motion.quick_paint(popup_motion::Quick::TextColor,true).unwrap();assert!(paint.interactive&&paint.fraction<0.1);
            let full=geometry(&app,&mut tree,size);let popup=panel(&app,&mut tree,size,240.);
            let opening=raster(&app,&mut tree,size,1.);frame(&app,&mut tree,size,1.,"quick-opening");
            send(&mut app,Message::PopupMotionTick(start+Duration::from_millis(70)));
            let paint=app.popup_motion.quick_paint(popup_motion::Quick::TextColor,true).unwrap();assert!(paint.fraction>0.&&paint.fraction<1.);
            assert_eq!(geometry(&app,&mut tree,size),full);let middle=raster(&app,&mut tree,size,1.);frame(&app,&mut tree,size,1.,"quick-middle");
            send(&mut app,Message::PopupMotionTick(start+Duration::from_millis(220)));
            let final_frame=raster(&app,&mut tree,size,1.);frame(&app,&mut tree,size,1.,"quick-full");
            let changed=|a:&tiny_skia::Pixmap,b:&tiny_skia::Pixmap,top:f32,bottom:f32|{
                let mut n=0;for y in (popup.y+top*popup.height).ceil() as u32..(popup.y+bottom*popup.height).floor() as u32{
                    for x in (popup.x+2.).ceil() as u32..(popup.x+popup.width-2.).floor() as u32{
                        if a.pixel(x,y)!=b.pixel(x,y){n+=1;}
                    }
                } n
            };
            let initial_top=changed(&opening,&final_frame,0.05,0.35);
            let initial_bottom=changed(&opening,&final_frame,0.65,0.95);
            assert!(initial_top>100 && initial_bottom>100,"opening must be visibly distinct: {initial_top}/{initial_bottom}");
            assert!(changed(&middle,&final_frame,0.05,0.35)<initial_top/4,"revealed top portion should be normal");
            assert!(changed(&middle,&final_frame,0.65,0.95)>100,"bottom remains in animation");
            let swatch=|b:Rectangle|(b.width-24.).abs()<0.2&&(b.height-24.).abs()<0.2;
            let(target,m)=locate(&app,&mut tree,size,true,swatch,|m|matches!(m,Message::PaletteAction(_,PaletteAction::Set(Some(s))) if s=="#2e7d32"));send(&mut app,m);
            send(&mut app,Message::PopupMotionTick(start+Duration::from_millis(220)));assert_eq!(geometry(&app,&mut tree,size),full);
            // Real outside click closes the logic immediately, even while the
            // closing ghost is still painted. Old controls have no input.
            for m in click(&app,&mut tree,size,Point::new(80.,600.)){send(&mut app,m);}
            assert!(!app.color_window);
            let ghost=app.popup_motion.quick_paint(popup_motion::Quick::TextColor,false).unwrap();assert!(!ghost.interactive);
            let msgs=click(&app,&mut tree,size,target.center());assert!(!msgs.iter().any(|m|matches!(m,Message::PaletteAction(_,PaletteAction::Set(..)))));
            frame(&app,&mut tree,size,1.,"quick-closing");
            send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_millis(200)));
            assert!(!app.popup_motion.active());assert!(!geometry(&app,&mut tree,size).1.iter().any(|b|(b.width-240.).abs()<0.2&&b.height>100.),"closed palette must be absent; unrelated tooltips may remain");
            let(after,_)=locate(&app,&mut tree,size,false,narrow,|m|matches!(m,Message::ColorWindow(true)));assert_eq!(before,after);
        });
    }
    #[test]
    fn quick_overlay_corner_and_small_host_measurement(){
        let renderer=software();let host=Size::new(420.,260.);
        let body=column![text("Строка 1"),text("Строка 2"),text("Строка 3"),text("Строка 4"),text("Строка 5"),text("Строка 6"),text_btn("Последняя кнопка",Message::Noop)].spacing(8);
        let trigger:Element<'_,Message>=text_btn("Цвет",Message::Noop).width(Length::Fixed(28.)).height(Length::Fixed(28.)).into();
        let mut el:Element<'_,Message>=container(select(trigger,Some(body.into()),240.,Message::ColorWindow(false)))
            .padding(iced::Padding{left:host.width-30.,top:host.height-30.,right:0.,bottom:0.}).width(Length::Fill).height(Length::Fill).into();
        let mut tree=Tree::new(el.as_widget());let n=el.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(host,host));
        let mut overlay=el.as_widget_mut().overlay(&mut tree,Layout::new(&n),&renderer,Vector::ZERO).unwrap();let node=overlay.layout(&renderer,host);let mut boxes=vec![];rects(Layout::new(&node),&mut boxes);
        let p=boxes.into_iter().find(|r|(r.width-240.).abs()<0.1&&r.height>0.).unwrap();assert!((p.x+p.width-host.width).abs()<0.1);assert!((p.y+p.height+GAP-(host.height-30.)).abs()<0.1);assert!(p.y>=0.);
    }

}

#[cfg(test)]
#[test]
fn view_alignment_is_persisted_and_real_editor_controls_move_with_guide() {
    use settings::ToolbarAlignment::{Left,Center,Right};
    let temp=tempfile::tempdir().unwrap();
    settings::with_test_file(temp.path().join("settings.json"),||{
        let path=temp.path().join("Alignment.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let chapter=db.create_page("Глава",PageKind::Page,None).unwrap();
        db.update_page(chapter,&PagePatch{content:Some("<p>Тест</p>".into()),..Default::default()}).unwrap();
        let(mut app,_)=App::new();
        app.open_path(path);
        let win=app.main_window_opening.unwrap();
        let _=app.update(Message::MainWindowOpened(win));
        let size=Size::new(1920.,900.);
        let _=app.update(Message::WindowResized(win,size.width,size.height));
        app.show_pages=false; app.show_world=false;
        let mut positions=vec![];
        for alignment in [Left,Center,Right]{
            let mut tree=Tree::empty();
            let(_,view)=tests::locate(&app,&mut tree,size,false,|b|b.y<MENU_BAR_H,|m|matches!(m,Message::ToggleMenu(Menu::View)));
            let _=app.update(view);
            // View is a top-level Stack menu, unlike a true anchored
            // dropdown. Its selectable rows are in the base widget tree.
            let(_,select)=tests::locate(&app,&mut tree,size,false,|b|b.height>15.&&b.y>=MENU_BAR_H,|m|matches!(m,Message::SetToolbarAlignment(a) if *a==alignment));
            let _=app.update(select);
            assert_eq!(settings::Settings::load().toolbar_alignment,alignment);
            let (bold,_)=tests::locate(&app,&mut tree,size,false,|b|(b.width-TOOL_BTN).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1,|m|matches!(m,Message::ScopedCharacter(_,CharacterPick::Bold)));
            let (guide,_)=tests::locate(&app,&mut tree,size,false,|b|(b.width-TOOL_BTN).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1,|m|matches!(m,Message::ToolGuideToggle));
            assert!((bold.center_y()-guide.center_y()).abs()<0.1);
            if alignment==Right {assert!(guide.x<bold.x);} else {assert!(guide.x>bold.x);}
            positions.push(bold.x);
            tests::frame(&app,&mut tree,size,1.,alignment.key());
        }
        assert!(positions[0]<positions[1]&&positions[1]<positions[2],"{positions:?}");
    });
}

/// Keep Iced's native PickList keyboard, option selection, hover and overlay
/// positioning. Live overlay controls appear progressively from the trigger edge.
/// State lives in the widget tree; a closed list has no animation or timer.
pub(super) fn animate_pick<'a>(child:impl Into<Element<'a,Message>>)->Element<'a,Message>{
    Element::new(AnimatedPick{child:child.into(),menu_width:None})
}
/// The list-type trigger remains 60px wide; expand only the native
/// overlay's measurement so localized menu rows do not cross its edge.
pub(super) fn animate_pick_menu_width<'a>(child:impl Into<Element<'a,Message>>,width:f32)->Element<'a,Message>{
    Element::new(AnimatedPick{child:child.into(),menu_width:Some(width)})
}
struct AnimatedPick<'a>{child:Element<'a,Message>,menu_width:Option<f32>}
#[derive(Default)]
struct PickMotion{start:std::cell::Cell<Option<Instant>>}
impl Widget<Message,Theme,Renderer> for AnimatedPick<'_>{
    fn tag(&self)->widget::tree::Tag{widget::tree::Tag::of::<PickMotion>()}
    fn state(&self)->widget::tree::State{widget::tree::State::new(PickMotion::default())}
    fn size(&self)->Size<Length>{self.child.as_widget().size()}
    fn size_hint(&self)->Size<Length>{self.child.as_widget().size_hint()}
    fn children(&self)->Vec<Tree>{vec![Tree::new(&self.child)]}
    fn diff(&self,t:&mut Tree){t.children[0].diff(&self.child);}
    fn layout(&self,t:&mut Tree,r:&Renderer,l:&layout::Limits)->layout::Node{self.child.as_widget().layout(&mut t.children[0],r,l)}
    fn draw(&self,t:&Tree,r:&mut Renderer,theme:&Theme,style:&renderer::Style,l:Layout<'_>,c:mouse::Cursor,v:&Rectangle){self.child.as_widget().draw(&t.children[0],r,theme,style,l,c,v)}
    fn operate(&self,t:&mut Tree,l:Layout<'_>,r:&Renderer,o:&mut dyn widget::Operation){self.child.as_widget().operate(&mut t.children[0],l,r,o);}
    fn on_event(&mut self,t:&mut Tree,e:Event,l:Layout<'_>,c:mouse::Cursor,r:&Renderer,cb:&mut dyn Clipboard,sh:&mut Shell<'_,Message>,v:&Rectangle)->event::Status{
        let status=self.child.as_widget_mut().on_event(&mut t.children[0],e.clone(),l,c,r,cb,sh,v);
        if matches!(e,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))) && status==event::Status::Captured {
            sh.request_redraw(iced::window::RedrawRequest::NextFrame);
        }
        status
    }
    fn mouse_interaction(&self,t:&Tree,l:Layout<'_>,c:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{self.child.as_widget().mouse_interaction(&t.children[0],l,c,v,r)}
    fn overlay<'b>(&'b mut self,t:&'b mut Tree,l:Layout<'_>,r:&Renderer,translation:Vector)->Option<overlay::Element<'b,Message,Theme,Renderer>>{
        let state=t.state.downcast_mut::<PickMotion>();
        let anchor=l.bounds();
        // Iced PickList chooses its menu width from the supplied layout.
        // Only the overlay receives the wider node; draw, hit testing,
        // widget size, base layout and native keyboard state are unmodified.
        let menu_node=self.menu_width.map(|width|layout::Node::new(Size::new(width.max(anchor.width),anchor.height)).move_to(anchor.position()));
        let menu_layout=menu_node.as_ref().map(Layout::new).unwrap_or(l);
        if let Some(child)=self.child.as_widget_mut().overlay(&mut t.children[0],menu_layout,r,translation){
            Some(overlay::Element::new(Box::new(PickOverlay{child,start:&state.start,anchor:anchor+translation})))
        }else{state.start.set(None);None}
    }
}
struct PickOverlay<'a>{child:overlay::Element<'a,Message,Theme,Renderer>,start:&'a std::cell::Cell<Option<Instant>>,anchor:Rectangle}
impl PickOverlay<'_>{fn fraction(&self)->f32{
    let t=(self.start.get().map_or(0.,|start|start.elapsed().as_secs_f32())/0.145).clamp(0.,1.);t*t*(3.-2.*t)
}}
impl Overlay<Message,Theme,Renderer> for PickOverlay<'_>{
    fn layout(&mut self,r:&Renderer,bounds:Size)->layout::Node{self.child.layout(r,bounds)}
    fn draw(&self,r:&mut Renderer,t:&Theme,s:&renderer::Style,l:Layout<'_>,c:mouse::Cursor){
        if self.start.get().is_none(){self.start.set(Some(Instant::now()));}
        self.child.draw(r,t,s,l,c);
        popup_motion::Paint{fraction:self.fraction(),interactive:true}.veil_from(r,l.bounds(),&l.bounds(),if l.bounds().y<self.anchor.y{popup_motion::RevealEdge::Bottom}else{popup_motion::RevealEdge::Top});
    }
    fn operate(&mut self,l:Layout<'_>,r:&Renderer,op:&mut dyn widget::Operation){self.child.operate(l,r,op);}
    fn on_event(&mut self,e:Event,l:Layout<'_>,c:mouse::Cursor,r:&Renderer,cb:&mut dyn Clipboard,sh:&mut Shell<'_,Message>)->event::Status{
        if self.fraction()<1.{sh.request_redraw(iced::window::RedrawRequest::NextFrame);}
        self.child.on_event(e,l,c,r,cb,sh)
    }
    fn mouse_interaction(&self,l:Layout<'_>,c:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{self.child.mouse_interaction(l,c,v,r)}
    fn is_over(&self,l:Layout<'_>,r:&Renderer,p:Point)->bool{self.child.is_over(l,r,p)}
}

#[cfg(test)]
#[test]
fn native_pick_motion_preserves_live_layout_and_option_selection() {
    let mut el=animate_pick(pick_list(vec!["12".to_string(),"16".to_string(),"20".to_string()],Some("12".to_string()),Message::SizePicked).width(Length::Fixed(90.)));
    let mut tree=Tree::new(el.as_widget());
    let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
    let size=Size::new(500.,360.);
    let node=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(Size::ZERO,size));
    let l=Layout::new(&node);let at=l.bounds().center();
    let mut messages=vec![];let mut sh=Shell::new(&mut messages);let mut cb=iced::advanced::clipboard::Null;
    let _=el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),l,mouse::Cursor::Available(at),&r,&mut cb,&mut sh,&Rectangle::with_size(size));
    let _=el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),l,mouse::Cursor::Available(at),&r,&mut cb,&mut sh,&Rectangle::with_size(size));
    {
        let mut overlay=el.as_widget_mut().overlay(&mut tree,l,&r,Vector::ZERO).expect("native picker open");
        let o=overlay.layout(&r,size);
        let b=Layout::new(&o).bounds();
        assert!(b.width>=90.&&b.height>30.);
        let at=Point::new(b.center_x(),b.y+b.height*0.5);
        for event in [mouse::Event::CursorMoved{position:at},mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
            let _=overlay.on_event(Event::Mouse(event),Layout::new(&o),mouse::Cursor::Available(at),&r,&mut cb,&mut sh);
        }
    }
    drop(sh);
    assert!(messages.into_iter().any(|m|matches!(m,Message::SizePicked(_))));
    assert!(tree.state.downcast_ref::<PickMotion>().start.get().is_none(),"layout/input alone must not consume the first rendered animation frame");
}

#[cfg(test)]
#[test]
fn adjacent_ink_strip_owns_only_gestures_that_start_inside() {
    let host=Size::new(700.,480.);
    let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
    let trigger:Element<'_,Message>=button("Trigger").width(48.).height(TOOL_BTN).into();
    let action:Element<'_,Message>=button("Action").width(164.).height(TOOL_BTN).on_press(Message::Noop).into();
    let mut el=adjacent_action(trigger,action);let mut tree=Tree::new(el.as_widget());
    let base=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(Size::ZERO,host));
    let mut o=el.as_widget_mut().overlay(&mut tree,Layout::new(&base),&r,Vector::ZERO).unwrap();let n=o.layout(&r,host);
    let b=Layout::new(&n).bounds();let inside=b.center();let outside=Point::new(500.,350.);
    let mut cb=iced::advanced::clipboard::Null;let mut msgs=vec![];let mut sh=Shell::new(&mut msgs);
    for (event,point) in [(mouse::Event::ButtonPressed(mouse::Button::Left),outside),(mouse::Event::CursorMoved{position:inside},inside),(mouse::Event::ButtonReleased(mouse::Button::Left),inside)]{
        assert_eq!(o.on_event(Event::Mouse(event),Layout::new(&n),mouse::Cursor::Available(point),&r,&mut cb,&mut sh),event::Status::Ignored);
        assert!(!o.is_over(Layout::new(&n),&r,inside),"passive overlay may not mask base cursor");
    }
    drop(sh);assert!(msgs.is_empty());
    let mut sh=Shell::new(&mut msgs);
    for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
        assert_eq!(o.on_event(Event::Mouse(event),Layout::new(&n),mouse::Cursor::Available(inside),&r,&mut cb,&mut sh),event::Status::Captured);
    }
    drop(sh);assert!(msgs.iter().any(|m|matches!(m,Message::Noop)));
}

#[cfg(test)]
#[test]
fn actual_native_pick_opening_frame_reveals_from_trigger_without_input_delay(){
    let mut el=animate_pick(pick_list(vec!["12".to_string(),"16".to_string(),"20".to_string(),"24".to_string()],Some("12".to_string()),Message::SizePicked).width(Length::Fixed(90.)));
    let mut tree=Tree::new(el.as_widget());
    let software=||Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
    let size=Size::new(500.,360.);
    let r=software();
    let node=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(Size::ZERO,size));
    let l=Layout::new(&node);let at=l.bounds().center();
    let mut messages=vec![];let mut sh=Shell::new(&mut messages);let mut cb=iced::advanced::clipboard::Null;
    let _=el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),l,mouse::Cursor::Available(at),&r,&mut cb,&mut sh,&Rectangle::with_size(size));
    let _=el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),l,mouse::Cursor::Available(at),&r,&mut cb,&mut sh,&Rectangle::with_size(size));
    drop(sh);
    let mut capture=|elapsed:Option<u64>|{
        tree.state.downcast_ref::<PickMotion>().start.set(elapsed.map(|ms|Instant::now()-Duration::from_millis(ms)));
        let mut r=software();
        let theme=Theme::Light;let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
        let mut overlay=el.as_widget_mut().overlay(&mut tree,l,&r,Vector::ZERO).expect("pick open");
        let o=overlay.layout(&r,size);let layout=Layout::new(&o);let rect=layout.bounds();
        r.with_layer(rect,|r|overlay.draw(r,&theme,&style,layout,mouse::Cursor::Unavailable));
        drop(overlay);
        let Renderer::Secondary(mut skia)=r else{panic!()};let mut pix=tiny_skia::Pixmap::new(500,360).unwrap();let mut mask=tiny_skia::Mask::new(500,360).unwrap();let v=Rectangle::with_size(size);
        skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&iced::advanced::graphics::Viewport::with_physical_size(Size::new(500,360),1.),&[v],palette.background.base.color,&[]);
        (rect,pix)
    };
    let (a,opening)=capture(None);let (b,middle)=capture(Some(70));let(c,full)=capture(Some(220));assert_eq!(a,b);assert_eq!(b,c);
    let changed=|first:&tiny_skia::Pixmap,last:&tiny_skia::Pixmap,top:f32,bottom:f32|{
        let mut n=0;for y in (a.y+a.height*top).ceil() as u32..(a.y+a.height*bottom).floor() as u32{
            for x in (a.x+2.).ceil() as u32..(a.x+a.width-2.).floor() as u32{if first.pixel(x,y)!=last.pixel(x,y){n+=1;}}
        }n
    };
    let initial=changed(&opening,&full,0.05,0.35);
    assert!(initial>20&&changed(&opening,&full,0.65,0.95)>20,"actual opening must be visible");
    assert!(changed(&middle,&full,0.05,0.35)<initial/4,"revealed top remains normal");
    assert!(changed(&middle,&full,0.65,0.95)>20,"bottom is still revealing");
}
