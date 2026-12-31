//! Place a floating panel by its *actual* laid-out size rather than a guessed
//! title-bar height. The full dialog stays within the host's logical viewport.
use super::{FloatKind, Message};
use iced::advanced::{layout, renderer, widget::{self, Tree}, Clipboard, Layout, Shell, Widget};
use iced::{event, mouse, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};
use std::cell::RefCell;
use std::collections::HashMap;

/// Identity of one logical opening, not of its current widget tree or title.
/// A different request or target must never inherit an automatic anchor.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(super) struct Opening {
    pub epoch:u64,
    pub role:u8,
    pub request:u64,
    pub target:i64,
}

#[derive(Debug,Clone,Copy)]
pub(super) struct Metrics {
    pub rect: Rectangle,
    pub host: Size,
    pub opening: Option<Opening>,
    // Unclamped first-layout origin. If growth requires clamping, shrinking
    // again can restore this origin rather than ratcheting the panel away.
    auto_origin: Option<Point>,
}

fn clamp_axis(pos:f32,host:f32,actual:f32)->f32 {
    if !pos.is_finite() { return 0.; }
    pos.clamp(0.,(host-actual).max(0.))
}

pub(super) fn place<'a>(
    child:Element<'a,Message>, kind:FloatKind, requested:Option<(f32,f32)>,
    opening:Option<Opening>, metrics:&'a RefCell<HashMap<FloatKind,Metrics>>, capture_picker_pointer:bool,
)->Element<'a,Message> {
    Element::new(BoundedFloat {child,kind,requested,opening,metrics,capture_picker_pointer})
}

struct BoundedFloat<'a> {
    child:Element<'a,Message>,
    kind:FloatKind,
    requested:Option<(f32,f32)>,
    opening:Option<Opening>,
    metrics:&'a RefCell<HashMap<FloatKind,Metrics>>,
    capture_picker_pointer:bool,
}

impl Widget<Message,Theme,Renderer> for BoundedFloat<'_> {
    fn size(&self)->Size<Length> { Size::new(Length::Fill,Length::Fill) }
    fn children(&self)->Vec<Tree> {vec![Tree::new(&self.child)]}
    fn diff(&self,tree:&mut Tree) {tree.diff_children(std::slice::from_ref(&self.child));}

    fn layout(&self,tree:&mut Tree,renderer:&Renderer,limits:&layout::Limits)->layout::Node {
        let host=limits.max();
        let node=self.child.as_widget().layout(&mut tree.children[0],renderer,&layout::Limits::new(Size::ZERO,host));
        let size=node.size();
        // First opening and a changed logical host center the actual laid-
        // out panel. Within one opening, content can grow asynchronously
        // (e.g. autosave recovery), so keep its original origin stable under
        // a focused field or mouse press. Manual placement remains separate.
        let auto_origin=if self.requested.is_none(){
            let previous=self.metrics.borrow().get(&self.kind).copied();
            let same=previous.filter(|m|self.opening.is_some()&&m.opening==self.opening&&m.host==host);
            Some(same.and_then(|m|m.auto_origin).unwrap_or_else(||Point::new(
                ((host.width-size.width)*0.5).max(0.),((host.height-size.height)*0.5).max(0.))))
        }else{None};
        let (x,y)=self.requested.unwrap_or_else(||{
            let p=auto_origin.unwrap_or(Point::ORIGIN);(p.x,p.y)
        });
        let position=Point::new(clamp_axis(x,host.width,size.width),
            clamp_axis(y,host.height,size.height));
        self.metrics.borrow_mut().insert(self.kind,Metrics{rect:Rectangle::new(position,size),host,opening:self.opening,auto_origin});
        layout::Node::with_children(host,vec![node.move_to(position)])
    }

    fn operate(&self,tree:&mut Tree,layout:Layout<'_>,renderer:&Renderer,operation:&mut dyn widget::Operation) {
        self.child.as_widget().operate(&mut tree.children[0],layout.children().next().unwrap(),renderer,operation);
    }
    fn draw(&self,tree:&Tree,renderer:&mut Renderer,theme:&Theme,style:&renderer::Style,layout:Layout<'_>,cursor:mouse::Cursor,viewport:&Rectangle) {
        let child=layout.children().next().unwrap();
        let Some(clip)=child.bounds().intersection(viewport) else{return;};
        use iced::advanced::Renderer as _;
        renderer.with_layer(clip,|renderer|self.child.as_widget().draw(&tree.children[0],renderer,theme,style,child,cursor,&clip));
    }
    fn on_event(&mut self,tree:&mut Tree,event:Event,layout:Layout<'_>,cursor:mouse::Cursor,renderer:&Renderer,
        clipboard:&mut dyn Clipboard,shell:&mut Shell<'_,Message>,viewport:&Rectangle)->event::Status {
        let child=layout.children().next().unwrap();
        let form_pointer=(matches!(self.kind,FloatKind::Object)||self.capture_picker_pointer)
            && cursor.is_over(child.bounds()) && cursor.is_over(*viewport)
            && matches!(&event,Event::Mouse(mouse::Event::ButtonPressed(_)|mouse::Event::ButtonReleased(_)|mouse::Event::CursorMoved{..}|mouse::Event::WheelScrolled{..}));
        let clip=child.bounds().intersection(viewport).unwrap_or(Rectangle::new(Point::ORIGIN,Size::ZERO));
        let viewport=if self.kind==FloatKind::Object||self.capture_picker_pointer{&clip}else{viewport};
        let status=self.child.as_widget_mut().on_event(&mut tree.children[0],event,child,cursor,renderer,clipboard,shell,viewport);
        // Opaque only catches mouse presses. The full object form must also
        // absorb otherwise ignored release, movement and wheel events within
        // its painted bounds after the real child has handled them.
        if form_pointer{event::Status::Captured}else{status}
    }
    fn mouse_interaction(&self,tree:&Tree,layout:Layout<'_>,cursor:mouse::Cursor,viewport:&Rectangle,renderer:&Renderer)->mouse::Interaction {
        self.child.as_widget().mouse_interaction(&tree.children[0],layout.children().next().unwrap(),cursor,viewport,renderer)
    }
    fn overlay<'a>(&'a mut self,tree:&'a mut Tree,layout:Layout<'_>,renderer:&Renderer,translation:Vector)
        ->Option<iced::advanced::overlay::Element<'a,Message,Theme,Renderer>> {
        self.child.as_widget_mut().overlay(&mut tree.children[0],layout.children().next().unwrap(),renderer,translation)
    }
}

#[cfg(test)]
mod tests {
    use crate::*;
    use iced::advanced::{layout,renderer,widget::Tree,Layout};
    use iced_tiny_skia::graphics::text::Text as RenderedText;

    fn send(app:&mut App,m:Message){let _=app.update(m);}
    fn software()->Renderer{Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)))}
    fn layout_app(app:&App,tree:&mut Tree,size:Size)->Vec<(String,Rectangle)>{
        let el=app.main_view();tree.diff(el.as_widget());let mut r=software();
        let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let viewport=Rectangle::with_size(size);let theme=app.theme();let palette=theme.extended_palette();
        el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
        let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
        for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
            let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
            if let(Some(name),Some(bounds))=(name,t.visible_bounds()){labels.push((name,bounds*item.transformation()));}
        }}}
        labels
    }
    fn frame(app:&App,tree:&mut Tree,size:Size,dpi:f64,name:&str) {
        let Some(dir)=std::env::var_os("WW_FLOAT_FRAME_DIR") else{return;};
        let el=app.main_view();tree.diff(el.as_widget());let mut renderer=software();
        let node=el.as_widget().layout(tree,&renderer,&layout::Limits::new(size,size));
        let theme=app.theme();let pal=theme.extended_palette();let viewport=Rectangle::with_size(size);
        el.as_widget().draw(tree,&mut renderer,&theme,&renderer::Style{text_color:pal.background.base.text},iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
        let Renderer::Secondary(mut skia)=renderer else{panic!()};
        let(w,h)=((size.width as f64*dpi) as u32,(size.height as f64*dpi) as u32);
        let mut pic=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
        let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),dpi);
        skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&physical,&[viewport],pal.background.base.color,&[]);
        pic.save_png(PathBuf::from(dir).join(format!("{name}.png"))).unwrap();
    }
    fn event(app:&App,tree:&mut Tree,size:Size,p:Point,event:Event)->(event::Status,Vec<Message>) {
        let mut el=app.main_view();tree.diff(el.as_widget());let r=software();let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let mut out=vec![];let mut shell=iced::advanced::Shell::new(&mut out);let mut clipboard=iced::advanced::clipboard::Null;
        let status=el.as_widget_mut().on_event(tree,event,iced::advanced::Layout::new(&node),mouse::Cursor::Available(p),&r,&mut clipboard,&mut shell,&Rectangle::with_size(size));
        drop(shell);(status,out)
    }
    fn hit(app:&mut App,tree:&mut Tree,size:Size,p:Point,choose:impl Fn(&Message)->bool) {
        let mut messages=vec![];
        for ev in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)] {
            messages.extend(event(app,tree,size,p,Event::Mouse(ev)).1);
        }
        let m=messages.into_iter().find(choose).unwrap_or_else(||panic!("no button event at {p:?}"));send(app,m);
    }
    fn measured(app:&App,size:Size,kind:FloatKind)->Rectangle {
        let m=app.float_metrics.borrow()[&kind];let r=m.rect;
        assert_eq!(m.host,size);
        assert!(r.x>=0.&&r.y>=0.&&r.x+r.width<=size.width+0.01&&r.y+r.height<=size.height+0.01,"outside host: {r:?} / {size:?}");
        r
    }
    fn resize(app:&mut App,size:Size){
        let win=app.main_window_id.unwrap();send(app,Message::WindowResized(win,size.width,size.height));
    }
    fn by_label(labels:&[(String,Rectangle)],label:&str)->Rectangle {
        labels.iter().rev().find(|(s,_)|s==label).unwrap_or_else(||panic!("missing label {label}: {labels:?}")).1
    }
    fn drag(app:&mut App,tree:&mut Tree,size:Size,kind:FloatKind,target:Point) {
        let _=layout_app(app,tree,size);
        let r=measured(app,size,kind);let header=Point::new(r.x+28.,r.y+19.);
        let (_,m)=event(app,tree,size,header,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
        send(app,m.into_iter().find(|m|matches!(m,Message::FloatGrab(k) if *k==kind)).expect("actual header press"));
        for p in [header,target] {
            let (_,m)=event(app,tree,size,p,Event::Mouse(mouse::Event::CursorMoved{position:p}));
            send(app,m.into_iter().find(|m|matches!(m,Message::FloatMove(_))).expect("actual move capture"));
        }
        let (_,m)=event(app,tree,size,target,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
        send(app,m.into_iter().find(|m|matches!(m,Message::FloatDrop)).expect("actual release"));
        assert!(app.float_drag.is_none());
        let _=layout_app(app,tree,size);
        let r=measured(app,size,kind);
        eprintln!("drag to {target:?} actual {r:?}");
    }


    fn header_close(app:&App,tree:&mut Tree,size:Size,kind:FloatKind)->Rectangle {
        let el=app.main_view();tree.diff(el.as_widget());let r=software();
        let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let panel=measured(app,size,kind);
        fn walk(l:Layout<'_>,panel:Rectangle)->Option<Rectangle>{
            let b=l.bounds();let children=l.children().collect::<Vec<_>>();
            if children.len()==2&&(b.x-panel.x-10.).abs()<1.&&(b.y-panel.y-10.).abs()<1.
                &&(b.width-(panel.width-20.)).abs()<2.&&b.height<50.
                &&children[0].bounds().width>100.&&children[1].bounds().width<50. {
                Some(children[1].bounds())
            }else{children.into_iter().find_map(|c|walk(c,panel))}
        }
        walk(Layout::new(&node),panel).expect("actual header close button geometry")
    }

    fn key_event(key:Key,code:keyboard::key::Code,typed:Option<&str>)->Event{
        Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(code),
            location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:typed.map(Into::into)})
    }

    fn object_close(m:&Message)->bool{
        matches!(m,Message::WorldFormScoped{message,..} if matches!(message.as_ref(),Message::ObjectWindowClose))
    }

    #[test]
    fn actual_world_autosave_recovery_between_header_press_and_release_keeps_target() {
        let dir=tempfile::tempdir().unwrap();let mut failures=Vec::new();
        for size in [Size::new(1500.,800.),Size::new(1920.,900.)]{
            let tag=format!("{}",size.width as u32);
            settings::with_test_file(dir.path().join(format!("settings-{tag}.json")),||{
                let path=dir.path().join(format!("placement-{tag}.nw"));let db=ProjectDatabase::open(&path).unwrap();
                let page=db.create_page("QA Рукопись",PageKind::Page,None).unwrap();
                let cat=db.list_categories().unwrap().into_iter().find(|c|c.name=="Локации").unwrap().id;
                let id=db.create_world_object(cat,"QA Башня").unwrap();
                let other=db.create_world_object(cat,"QA Другой").unwrap();
                db.update_world_object(id,&WorldObjectPatch{short_description:Some("QA Краткое".into()),description:Some("Неприкосновенный текст".into()),extra_json:Some(r#"{"geography":"Север","unknown":[1,2]}"#.into()),..Default::default()}).unwrap();
                let original=db.get_world_object(id).unwrap().unwrap();let other_original=db.get_world_object(other).unwrap().unwrap();
                let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());resize(&mut app,size);
                app.show_world=true;send(&mut app,Message::Tool(if size.width>1500.{Tool::SetDark}else{Tool::SetLight}));
                send(&mut app,Message::CategorySelect(cat));let mut tree=Tree::empty();
                let labels=layout_app(&app,&mut tree,size);hit(&mut app,&mut tree,size,by_label(&labels,"QA Башня").center(),|m|matches!(m,Message::ObjectSelect(i)if *i==id));
                assert!(app.object_window&&app.selected_object==Some(id));
                let labels=layout_app(&app,&mut tree,size);let init=measured(&app,size,FloatKind::Object);
                assert!((init.center_x()-size.width/2.).abs()<1.&&(init.center_y()-size.height/2.).abs()<1.);
                let field=labels.iter().rev().find(|(t,r)|t=="QA Краткое"&&init.contains(r.center())).expect("actual short field").1;
                let at=Point::new(field.x+12.,field.center_y());
                for ev in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    let (_,msgs)=event(&app,&mut tree,size,at,Event::Mouse(ev));for m in msgs{send(&mut app,m);}
                }
                let (_,msgs)=event(&app,&mut tree,size,at,key_event(Key::Named(Named::End),keyboard::key::Code::End,None));for m in msgs{send(&mut app,m);}
                let (_,msgs)=event(&app,&mut tree,size,at,key_event(Key::Character("!".into()),keyboard::key::Code::Digit1,Some("!")));
                assert!(msgs.iter().any(|m|matches!(m,Message::WorldFormScoped{message,..} if matches!(message.as_ref(),Message::ObjectShortInput(v) if v=="QA Краткое!"))),"native field edit {msgs:?}");
                for m in msgs{send(&mut app,m);}
                assert!(app.object_dirty_since.is_some());assert_eq!(app.object_short,"QA Краткое!");
                let before=header_close(&app,&mut tree,size,FloatKind::Object);
                let before_panel=measured(&app,size,FloatKind::Object);
                let labels=layout_app(&app,&mut tree,size);
                let before_field=labels.iter().rev().find(|(t,r)|t=="QA Краткое!"&&before_panel.contains(r.center())).unwrap().1;
                frame(&app,&mut tree,size,1.,&format!("{tag}-before-recovery"));
                // Real write failure on the exact dirty object, during a
                // physical mouse click begun on the title-bar close button.
                db.connection().execute_batch(&format!("CREATE TRIGGER reject_autosave BEFORE UPDATE OF short_description ON world_objects WHEN OLD.id={id} BEGIN SELECT RAISE(ABORT,'QA autosave rejection'); END;")).unwrap();
                let point=Point::new(before.center_x(),before.y+before.height-2.);
                let (status,pressed)=event(&app,&mut tree,size,point,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
                assert_eq!(status,event::Status::Captured);assert!(!pressed.iter().any(object_close),"close acts only on release");
                send(&mut app,Message::AutosaveTick(Instant::now()+Duration::from_secs(2)));
                assert!(app.object_window&&app.object_dirty_since.is_some()&&app.object_discard.is_some(),"{}",app.status);
                assert!(app.status.contains("QA autosave rejection"),"{}",app.status);
                assert_eq!(app.object_short,"QA Краткое!");
                assert_eq!(db.get_world_object(id).unwrap().unwrap(),original);
                let after=header_close(&app,&mut tree,size,FloatKind::Object);
                let after_panel=measured(&app,size,FloatKind::Object);
                let labels=layout_app(&app,&mut tree,size);
                let after_field=labels.iter().rev().find(|(t,r)|t=="QA Краткое!"&&after_panel.contains(r.center())).unwrap().1;
                assert!(labels.iter().any(|(t,_)|t=="Не удалось сохранить черновик"));
                frame(&app,&mut tree,size,1.,&format!("{tag}-failure-between-click"));
                let (status,released)=event(&app,&mut tree,size,point,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
                assert_eq!(status,event::Status::Captured);
                let delivered=released.iter().any(object_close);
                let delta=after_panel.y-before_panel.y;
                eprintln!("WORLD LIVE {tag}: panel {before_panel:?} -> {after_panel:?}, header X {before:?} -> {after:?}, input {before_field:?} -> {after_field:?}, pressed/released physical {point:?}, y delta={delta}, close delivered={delivered}, release={released:?}");
                assert!(after_panel.height>before_panel.height,"fixture must exercise actual recovery height");
                if delta.abs()>0.5||(before_field.y-after_field.y).abs()>0.5||!delivered{
                    failures.push(format!("{tag}: live form shifted {delta}px and close delivered={delivered}"));
                }
                // Restore the exact retry condition and exercise ordinary
                // native close/save rather than fabricating a persistence fix.
                db.connection().execute_batch("DROP TRIGGER reject_autosave").unwrap();
                if let Some(m)=released.into_iter().find(object_close){send(&mut app,m);}
                else{
                    let current=header_close(&app,&mut tree,size,FloatKind::Object);
                    hit(&mut app,&mut tree,size,current.center(),object_close);
                }
                assert!(!app.object_window);assert!(app.object_dirty_since.is_none()&&app.object_discard.is_none());
                let saved=db.get_world_object(id).unwrap().unwrap();let mut expected=original.clone();expected.short_description="QA Краткое!".into();expected.updated_at=saved.updated_at.clone();assert_eq!(saved,expected);
                assert_eq!(db.get_world_object(other).unwrap().unwrap(),other_original);assert_eq!(app.project.as_ref().unwrap().page_id,page);
                send(&mut app,Message::ObjectSelect(id));let _=layout_app(&app,&mut tree,size);
                let reopened=measured(&app,size,FloatKind::Object);assert!((reopened.center_x()-size.width/2.).abs()<1.&&(reopened.center_y()-size.height/2.).abs()<1.);
                assert_eq!(app.object_short,"QA Краткое!");
                frame(&app,&mut tree,size,1.,&format!("{tag}-reopened-after-retry"));
                // A second real recovery, now keep the window open through
                // the successful footer save. Host resize may recenter,
                // but shrinking the content at that host should restore
                // the same opening's measured anchor without further drift.
                let at=value_bounds(&app,&mut tree,size,FloatKind::Object,"QA Краткое!").center();
                append_in_field(&mut app,&mut tree,size,at,"?",|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::ObjectShortInput(v)if v=="QA Краткое!?")));
                db.connection().execute_batch(&format!("CREATE TRIGGER reject_autosave BEFORE UPDATE OF short_description ON world_objects WHEN OLD.id={id} BEGIN SELECT RAISE(ABORT,'QA autosave rejection'); END;")).unwrap();
                send(&mut app,Message::AutosaveTick(Instant::now()+Duration::from_secs(2)));
                assert!(app.object_discard.is_some());
                let resized=if size.width>1500.{Size::new(1500.,800.)}else{Size::new(1920.,900.)};
                resize(&mut app,resized);let error=centered(&app,&mut tree,resized,FloatKind::Object);
                let labels=layout_app(&app,&mut tree,resized);
                db.connection().execute_batch("DROP TRIGGER reject_autosave").unwrap();
                hit(&mut app,&mut tree,resized,by_label(&labels,"Сохранить объект").center(),|m|matches!(m,Message::WorldFormScoped{message,..}if matches!(message.as_ref(),Message::WorldAction(WorldAction::SaveObject))));
                assert!(app.object_window&&app.object_discard.is_none()&&app.object_dirty_since.is_none());
                let _=layout_app(&app,&mut tree,resized);let shrunk=measured(&app,resized,FloatKind::Object);
                assert!(shrunk.height<error.height);assert_eq!((shrunk.x,shrunk.y),(error.x,error.y));
                assert_eq!((app.object_short.as_str(),db.get_world_object(id).unwrap().unwrap().short_description.as_str()),("QA Краткое!?","QA Краткое!?"));
                let second=db.get_world_object(id).unwrap().unwrap();let mut expected=saved;
                expected.short_description="QA Краткое!?".into();expected.updated_at=second.updated_at.clone();assert_eq!(second,expected);
                assert_eq!(db.get_world_object(other).unwrap().unwrap(),other_original);
                frame(&app,&mut tree,resized,1.,&format!("{tag}-same-opening-after-recovery-shrink"));

            });
        }
        assert!(failures.is_empty(),"live automatic placement defects: {failures:#?}");
    }


    // Real native field input; keep precisely the same physical mouse
    // location for subsequent editing after a live validation message.
    fn append_in_field(app:&mut App,tree:&mut Tree,size:Size,point:Point,ch:&str,accept:impl Fn(&Message)->bool){
        for ev in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
            let (_,msgs)=event(app,tree,size,point,Event::Mouse(ev));for m in msgs{send(app,m);}
        }
        let (_,msgs)=event(app,tree,size,point,key_event(Key::Named(Named::End),keyboard::key::Code::End,None));
        for m in msgs{send(app,m);}
        let (_,msgs)=event(app,tree,size,point,key_event(Key::Character(ch.into()),keyboard::key::Code::Digit1,Some(ch)));
        assert!(msgs.iter().any(accept),"physical field click followed by typing must hit exact editor: {msgs:?}");
        for m in msgs{send(app,m);}
    }
    fn value_bounds(app:&App,tree:&mut Tree,size:Size,kind:FloatKind,value:&str)->Rectangle{
        let labels=layout_app(app,tree,size);let panel=measured(app,size,kind);
        labels.iter().rev().find(|(t,r)|t==value&&panel.contains(r.center())).expect("actual input text inside live form").1
    }
    fn centered(app:&App,tree:&mut Tree,size:Size,kind:FloatKind)->Rectangle{
        let _=layout_app(app,tree,size);let r=measured(app,size,kind);
        assert!((r.center_x()-size.width/2.).abs()<1.&&(r.center_y()-size.height/2.).abs()<1.,"{kind:?} must center for new opening/host: {r:?}");
        r
    }

    #[test]
    fn actual_inline_and_board_rename_validation_keeps_field_and_new_request_centers() {
        let d=tempfile::tempdir().unwrap();
        settings::with_test_file(d.path().join("settings.json"),||{
            let path=d.path().join("validation.nw");let db=ProjectDatabase::open(&path).unwrap();
            let page=db.create_page("QA Название",PageKind::Page,None).unwrap();
            let other=db.create_page("QA Второй",PageKind::Page,None).unwrap();
            let space=db.create_space_file_verified(None).unwrap();let board=db.get_default_board().unwrap().unwrap().id;
            let card=db.create_board_card(board,"QA Заметка","note",50.,50.).unwrap();
            let sibling=db.create_board_card(board,"QA Сцена","scene",560.,60.).unwrap();
            let saved_page=db.get_page(page).unwrap().unwrap();let saved_other=db.get_page(other).unwrap().unwrap();
            let saved_cards=db.list_board_cards(board).unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path);
            let min=Size::new(1500.,800.);let wide=Size::new(1920.,900.);resize(&mut app,min);app.show_pages=true;let mut tree=Tree::empty();
            let open_page=|app:&mut App,tree:&mut Tree,id:i64,name:&str|{
                let labels=layout_app(app,tree,min);let at=labels.iter().find(|(s,r)|s==name&&r.x<220.).unwrap().1.center();
                let (_,msgs)=event(app,tree,min,at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
                send(app,Message::PointerMoved{window_id:win,x:at.x,y:at.y});
                send(app,msgs.into_iter().find(|m|matches!(m,Message::CtxOpen(CtxMenu::Page(i))if *i==id)).unwrap());
                send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let labels=layout_app(app,tree,min);hit(app,tree,min,by_label(&labels,"Переименовать").center(),|m|matches!(m,Message::CtxAction(CtxAction::Page{action:PageCtxAction::Rename,..},i)if *i==id));
                assert!(app.inline_name_open());
            };
            open_page(&mut app,&mut tree,page,"QA Название");
            let request=app.inline_name.as_ref().unwrap().request;
            let panel=centered(&app,&mut tree,min,FloatKind::InlineName);
            let field=value_bounds(&app,&mut tree,min,FloatKind::InlineName,"QA Название");
            let at=Point::new(field.x+12.,field.center_y());
            append_in_field(&mut app,&mut tree,min,at,"!",|m|matches!(m,Message::InlineName(r,inline_forms::Action::Input(v))if *r==request&&v=="QA Название!"));
            let before=value_bounds(&app,&mut tree,min,FloatKind::InlineName,"QA Название!");
            db.connection().execute_batch(&format!("CREATE TRIGGER reject_inline BEFORE UPDATE OF title ON pages WHEN OLD.id={page} BEGIN SELECT RAISE(IGNORE); END;")).unwrap();
            let labels=layout_app(&app,&mut tree,min);hit(&mut app,&mut tree,min,by_label(&labels,"Сохранить").center(),|m|matches!(m,Message::InlineName(r,inline_forms::Action::Accept)if *r==request));
            assert!(app.inline_name.as_ref().unwrap().notice.is_some());assert_eq!(app.inline_name.as_ref().unwrap().request,request);
            let after=value_bounds(&app,&mut tree,min,FloatKind::InlineName,"QA Название!");
            let grown=measured(&app,min,FloatKind::InlineName);
            assert!(grown.height>panel.height);
            assert_eq!((grown.x,grown.y),(panel.x,panel.y),"live validation moved same request");
            assert_eq!(before,after,"native field jumped during validation");
            assert_eq!(db.get_page(page).unwrap().unwrap(),saved_page);
            frame(&app,&mut tree,min,1.,"inline-validation-stable");
            db.connection().execute_batch("DROP TRIGGER reject_inline").unwrap();
            append_in_field(&mut app,&mut tree,min,at,"?",|m|matches!(m,Message::InlineName(r,inline_forms::Action::Input(v))if *r==request&&v=="QA Название!?"));
            let labels=layout_app(&app,&mut tree,min);hit(&mut app,&mut tree,min,by_label(&labels,"Сохранить").center(),|m|matches!(m,Message::InlineName(r,inline_forms::Action::Accept)if *r==request));
            assert!(!app.inline_name_open());assert!(!app.float_metrics.borrow().contains_key(&FloatKind::InlineName));
            assert_eq!(db.get_page(page).unwrap().unwrap().title,"QA Название!?");
            open_page(&mut app,&mut tree,other,"QA Второй");
            let next=app.inline_name.as_ref().unwrap().request;assert_ne!(request,next);centered(&app,&mut tree,min,FloatKind::InlineName);
            send(&mut app,Message::InlineName(request,inline_forms::Action::Cancel));assert!(app.inline_name_open());
            let labels=layout_app(&app,&mut tree,min);hit(&mut app,&mut tree,min,by_label(&labels,"Отмена").center(),|m|matches!(m,Message::InlineName(r,inline_forms::Action::Cancel)if *r==next));
            assert_eq!(db.get_page(other).unwrap().unwrap(),saved_other);
            // Same rule for the separate board rename request. Actual
            // validation message grows the live form; host resize is a
            // deliberate re-center for an un-moved form, not content drift.
            send(&mut app,Message::TreeSelect(space));app.select_story_card(card,false);
            send(&mut app,Message::BoardQuickRename(card));assert!(app.board_rename_open());
            let req=app.board_rename_request().unwrap();let root=centered(&app,&mut tree,min,FloatKind::BoardRename);
            let field=value_bounds(&app,&mut tree,min,FloatKind::BoardRename,"QA Заметка");
            let at=Point::new(field.x+12.,field.center_y());
            append_in_field(&mut app,&mut tree,min,at,"!",|m|matches!(m,Message::BoardRename(r,inline_forms::Action::Input(v))if *r==req&&v=="QA Заметка!"));
            let before=value_bounds(&app,&mut tree,min,FloatKind::BoardRename,"QA Заметка!");
            db.connection().execute_batch(&format!("CREATE TRIGGER reject_board BEFORE UPDATE OF title ON board_cards WHEN OLD.id={card} BEGIN SELECT RAISE(IGNORE); END;")).unwrap();
            let labels=layout_app(&app,&mut tree,min);hit(&mut app,&mut tree,min,by_label(&labels,"Готово").center(),|m|matches!(m,Message::BoardRename(r,inline_forms::Action::Accept)if *r==req));
            assert_eq!(app.board_rename_request(),Some(req));assert_eq!(db.list_board_cards(board).unwrap(),saved_cards);
            let after=value_bounds(&app,&mut tree,min,FloatKind::BoardRename,"QA Заметка!");let grown=measured(&app,min,FloatKind::BoardRename);
            assert!(grown.height>root.height);assert_eq!((grown.x,grown.y),(root.x,root.y));assert_eq!(before,after);
            frame(&app,&mut tree,min,1.,"board-validation-stable");
            resize(&mut app,wide);centered(&app,&mut tree,wide,FloatKind::BoardRename);
            resize(&mut app,min);centered(&app,&mut tree,min,FloatKind::BoardRename);
            db.connection().execute_batch("DROP TRIGGER reject_board").unwrap();
            let labels=layout_app(&app,&mut tree,min);hit(&mut app,&mut tree,min,by_label(&labels,"Готово").center(),|m|matches!(m,Message::BoardRename(r,inline_forms::Action::Accept)if *r==req));
            assert!(!app.board_rename_open());assert!(!app.float_metrics.borrow().contains_key(&FloatKind::BoardRename));
            let mut expected=saved_cards;expected.iter_mut().find(|c|c.id==card).unwrap().title="QA Заметка!".into();assert_eq!(db.list_board_cards(board).unwrap(),expected);
            // A new same-kind request without an intervening render has
            // its own measured center, not the validation panel's anchor.
            app.select_story_card(sibling,false);send(&mut app,Message::BoardQuickRename(sibling));
            let next=app.board_rename_request().unwrap();assert_ne!(req,next);centered(&app,&mut tree,min,FloatKind::BoardRename);
            send(&mut app,Message::BoardRename(req,inline_forms::Action::Cancel));assert_eq!(app.board_rename_request(),Some(next));
            let labels=layout_app(&app,&mut tree,min);hit(&mut app,&mut tree,min,by_label(&labels,"Отмена").center(),|m|matches!(m,Message::BoardRename(r,inline_forms::Action::Cancel)if *r==next));assert_eq!(db.list_board_cards(board).unwrap(),expected);
        });
    }

    #[test]
    fn actual_auto_anchors_survive_suspended_editor_and_board_forms_without_stale_reopen(){
        let d=tempfile::tempdir().unwrap();settings::with_test_file(d.path().join("settings.json"),||{
            let path=d.path().join("stacked.nw");let db=ProjectDatabase::open(&path).unwrap();
            let page=db.create_page("QA Рукопись",PageKind::Page,None).unwrap();
            let cat=db.list_categories().unwrap().into_iter().find(|c|c.name=="Локации").unwrap().id;
            let obj=db.create_world_object(cat,"QA Место").unwrap();
            let space=db.create_space_file_verified(None).unwrap();let board=db.get_default_board().unwrap().unwrap().id;
            let id=db.create_board_card(board,"QA Проверка","condition",50.,50.).unwrap();
            let original=db.get_world_object(obj).unwrap().unwrap();let cards=db.list_board_cards(board).unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path);
            let small=Size::new(1500.,800.);let wide=Size::new(1920.,900.);resize(&mut app,small);app.show_world=true;
            let mut tree=Tree::empty();
            send(&mut app,Message::Tool(Tool::InsertLink));
            let original_link=centered(&app,&mut tree,small,FloatKind::Link);
            let req=app.link_float_origin.as_ref().unwrap().0;
            send(&mut app,Message::LinkFloatInput(req,"https://example.invalid/qa".into()));
            let anchor=app.float_metrics.borrow()[&FloatKind::Link];
            send(&mut app,Message::CategorySelect(cat));let labels=layout_app(&app,&mut tree,small);
            hit(&mut app,&mut tree,small,by_label(&labels,"QA Место").center(),|m|matches!(m,Message::ObjectSelect(i)if *i==obj));
            assert!(app.object_window&&app.link_open&&!app.float_kind_open(FloatKind::Link));
            centered(&app,&mut tree,small,FloatKind::Object);
            let suspended=app.float_metrics.borrow()[&FloatKind::Link];assert_eq!(suspended.opening,anchor.opening);assert_eq!(suspended.auto_origin,anchor.auto_origin);
            // Stale hidden callback must still be rejected by existing owner
            // guards; retaining positioning never makes it interactive.
            send(&mut app,Message::LinkFloatInput(req,"STALE".into()));assert_eq!(app.link_input,"https://example.invalid/qa");
            let labels=layout_app(&app,&mut tree,small);hit(&mut app,&mut tree,small,by_label(&labels,"Закрыть").center(),object_close);
            assert_eq!(centered(&app,&mut tree,small,FloatKind::Link),original_link);assert_eq!(app.link_input,"https://example.invalid/qa");
            // Re-suspend, resize the host, then recover the still-same link
            // at its new centered measured position instead of old pixels.
            send(&mut app,Message::ObjectSelect(obj));centered(&app,&mut tree,small,FloatKind::Object);
            resize(&mut app,wide);centered(&app,&mut tree,wide,FloatKind::Object);
            assert_eq!(app.float_metrics.borrow()[&FloatKind::Link].host,small);
            let labels=layout_app(&app,&mut tree,wide);hit(&mut app,&mut tree,wide,by_label(&labels,"Закрыть").center(),object_close);
            centered(&app,&mut tree,wide,FloatKind::Link);assert_eq!(app.link_float_origin.as_ref().unwrap().0,req);
            send(&mut app,Message::LinkFloatClose(req));assert!(!app.float_metrics.borrow().contains_key(&FloatKind::Link));
            // Open and close a second request without intervening layout of
            // the closed state. A stale close must not kill the new request.
            send(&mut app,Message::Tool(Tool::InsertLink));let next=app.link_float_origin.as_ref().unwrap().0;assert_ne!(req,next);
            centered(&app,&mut tree,wide,FloatKind::Link);send(&mut app,Message::LinkFloatClose(req));assert!(app.link_open);
            send(&mut app,Message::LinkFloatClose(next));assert!(!app.link_open);
            send(&mut app,Message::TreeSelect(space));app.select_story_card(id,false);send(&mut app,Message::OpenCardEdit);
            let before=centered(&app,&mut tree,wide,FloatKind::BoardCard);let card_req=app.board_ux.card_edit_request;
            let anchor=app.float_metrics.borrow()[&FloatKind::BoardCard];
            let labels=layout_app(&app,&mut tree,wide);hit(&mut app,&mut tree,wide,by_label(&labels,"Переменные истории…").center(),|m|matches!(m,Message::CardVarsOpen(_)));
            assert!(!app.float_kind_open(FloatKind::BoardCard)&&app.card_edit.is_some());
            centered(&app,&mut tree,wide,FloatKind::BoardVars);
            assert_eq!(app.float_metrics.borrow()[&FloatKind::BoardCard].auto_origin,anchor.auto_origin);
            let req=app.board_ux.vars_request;send(&mut app,Message::CardVarsAction{request:req,action:board_ux::VarsAction::Close});
            assert_eq!(centered(&app,&mut tree,wide,FloatKind::BoardCard),before);
            let labels=layout_app(&app,&mut tree,wide);hit(&mut app,&mut tree,wide,by_label(&labels,"Переменные истории…").center(),|m|matches!(m,Message::CardVarsOpen(_)));
            resize(&mut app,small);centered(&app,&mut tree,small,FloatKind::BoardVars);
            assert_eq!(app.float_metrics.borrow()[&FloatKind::BoardCard].host,wide);
            let req2=app.board_ux.vars_request;send(&mut app,Message::CardVarsAction{request:req2,action:board_ux::VarsAction::Close});
            centered(&app,&mut tree,small,FloatKind::BoardCard);assert_eq!(app.board_ux.card_edit_request,card_req);
            send(&mut app,Message::CardEditCancel);assert!(!app.float_metrics.borrow().contains_key(&FloatKind::BoardCard));
            // Same FloatKind, different form and height. The field picker
            // must not reuse the previous card-editor automatic position.
            send(&mut app,Message::BoardOpenFieldPicker(id,writer_world_core::board_fields::BoardFieldTarget::ConditionContext));
            centered(&app,&mut tree,small,FloatKind::BoardCard);
            let labels=layout_app(&app,&mut tree,small);hit(&mut app,&mut tree,small,by_label(&labels,"Отмена").center(),|m|matches!(m,Message::BoardFieldPicker{action:board_field_ui::Action::Close,..}));
            assert!(!app.float_metrics.borrow().contains_key(&FloatKind::BoardCard));
            assert_eq!(db.list_board_cards(board).unwrap(),cards);assert_eq!(db.get_world_object(obj).unwrap().unwrap(),original);
            assert_eq!(db.get_page(page).unwrap().unwrap().title,"QA Рукопись");
        });
    }

    #[test]
    fn actual_float_wheel_is_owned_by_visible_panel_not_background_canvas() {
        let d=tempfile::tempdir().unwrap();
        let mut defects=Vec::new();
        for size in [Size::new(1500.,800.),Size::new(1920.,900.)]{
            let tag=format!("{}",size.width as u32);
            settings::with_test_file(d.path().join(format!("settings-{tag}.json")),||{
                let path=d.path().join(format!("wheel-{tag}.nw"));let db=ProjectDatabase::open(&path).unwrap();
                let page=db.create_page("QA Рукопись",PageKind::Page,None).unwrap();
                db.update_page(page,&PagePatch{content:Some(format!("<p>{}</p>","Текст главы для проверки прокрутки. ".repeat(600))),..Default::default()}).unwrap();
                let space=db.create_space_file_verified(None).unwrap();let board=db.get_default_board().unwrap().unwrap().id;
                let id=db.create_board_card(board,"QA Условие","condition",50.,50.).unwrap();
                let other=db.create_board_card(board,"QA Финал","ending",640.,350.).unwrap();
                db.create_board_connection(board,id,other,&ConnectionSpec::default()).unwrap();
                for n in 0..20 {db.create_story_variable(board,&format!("QA {n:02}"),"boolean","false","").unwrap();}
                let saved_cards=db.list_board_cards(board).unwrap();let saved_edges=db.list_board_connections(board).unwrap();let saved_vars=db.list_story_variables(board).unwrap();let saved_page=db.get_page(page).unwrap().unwrap();
                let (mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());resize(&mut app,size);
                app.show_pages=true;app.show_world=true;send(&mut app,Message::Tool(if size.width>1500.{Tool::SetDark}else{Tool::SetLight}));
                let mut tree=Tree::empty();send(&mut app,Message::TreeSelect(space));app.graph_offset=(0.,0.);app.board_zoom=1.;
                let _=layout_app(&app,&mut tree,size);let bs=app.board_viewport.get().unwrap();
                let canvas=toolbar_dropdown::tests::geometry(&app,&mut tree,size).0.into_iter().find(|r|(r.width-bs.width).abs()<0.1&&(r.height-bs.height).abs()<0.1&&r.y>90.).unwrap();
                let at=Point::new(canvas.x+75.,canvas.y+75.);
                let (_,msgs)=event(&app,&mut tree,size,at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
                send(&mut app,msgs.into_iter().find(|m|matches!(m,Message::BoardContextAt{menu:CtxMenu::BoardCard(i),..}if *i==id)).expect("native context from actual card"));
                send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let labels=layout_app(&app,&mut tree,size);hit(&mut app,&mut tree,size,by_label(&labels,"Текст и свойства").center(),|m|matches!(m,Message::BoardContextEdit{id:i,rename:false,..}if *i==id));
                assert_eq!(app.card_edit.as_ref().unwrap().id,id);
                let property=centered(&app,&mut tree,size,FloatKind::BoardCard);
                let original_draft=app.card_edit_fingerprint();
                let mut in_board=|app:&mut App,tree:&mut Tree,at:Point,delta:mouse::ScrollDelta,label:&str|{
                    assert!(canvas.contains(at));
                    let before=(app.board_zoom,app.graph_offset);
                    let (status,msgs)=event(app,tree,size,at,Event::Mouse(mouse::Event::WheelScrolled{delta}));
                    let leaks=msgs.iter().any(|m|matches!(m,Message::GraphZoomAt{..}));
                    for m in msgs.clone(){send(app,m);}
                    let after=(app.board_zoom,app.graph_offset);
                    eprintln!("WHEEL {tag} {label} at {at:?} status={status:?} before={before:?} after={after:?} messages={msgs:?}");
                    if leaks||before!=after {defects.push(format!("{tag} {label}: background camera changed {before:?} -> {after:?}"));}
                    // Restore solely the test's camera so each real
                    // independent gesture has the same starting state.
                    (app.board_zoom,app.graph_offset)=before;
                };
                frame(&app,&mut tree,size,1.,&format!("{tag}-property-before-wheel"));
                in_board(&mut app,&mut tree,Point::new(property.x+30.,property.y+17.),mouse::ScrollDelta::Lines{x:0.,y:1.},"property-title");
                in_board(&mut app,&mut tree,Point::new(property.x+3.,property.center_y()),mouse::ScrollDelta::Pixels{x:0.,y:-80.},"property-margin");
                let labels=layout_app(&app,&mut tree,size);hit(&mut app,&mut tree,size,by_label(&labels,"Переменные истории…").center(),|m|matches!(m,Message::CardVarsOpen(_)));
                assert!(app.vars_open);let vars=centered(&app,&mut tree,size,FloatKind::BoardVars);
                in_board(&mut app,&mut tree,Point::new(vars.x+40.,vars.y+15.),mouse::ScrollDelta::Lines{x:0.,y:1.},"variables-title");
                let labels=layout_app(&app,&mut tree,size);let first=by_label(&labels,"QA 00   ·   логическая = false");
                assert!(vars.contains(first.center()));assert!(!labels.iter().any(|(s,_)|s.starts_with("QA 19   ·")));
                let list_point=first.center();
                in_board(&mut app,&mut tree,list_point,mouse::ScrollDelta::Lines{x:0.,y:-100.},"variables-list-scroll");
                let labels=layout_app(&app,&mut tree,size);let last=by_label(&labels,"QA 19   ·   логическая = false");assert!(vars.contains(last.center()),"native list wheel must reach last variable");
                frame(&app,&mut tree,size,1.,&format!("{tag}-variables-at-bottom"));
                in_board(&mut app,&mut tree,list_point,mouse::ScrollDelta::Lines{x:0.,y:-2.},"variables-list-bottom-boundary");
                let labels=layout_app(&app,&mut tree,size);assert!(vars.contains(by_label(&labels,"QA 19   ·   логическая = false").center()));
                let outside=Point::new(canvas.x+16.,canvas.center_y());assert!(!vars.contains(outside));
                let before=(app.board_zoom,app.graph_offset);
                let (_,msgs)=event(&app,&mut tree,size,outside,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Lines{x:0.,y:1.}}));
                assert!(msgs.iter().any(|m|matches!(m,Message::GraphZoomAt{..})),"nonmodal outside wheel must still hit board: {msgs:?}");
                for m in msgs{send(&mut app,m);}
                assert_ne!((app.board_zoom,app.graph_offset),before);assert!(app.vars_open);
                let close=header_close(&app,&mut tree,size,FloatKind::BoardVars);hit(&mut app,&mut tree,size,close.center(),|m|matches!(m,Message::CardVarsAction{action:board_ux::VarsAction::Close,..}));
                assert!(!app.vars_open);assert_eq!(app.card_edit_fingerprint(),original_draft);
                assert_eq!(measured(&app,size,FloatKind::BoardCard),property);
                let labels=layout_app(&app,&mut tree,size);hit(&mut app,&mut tree,size,by_label(&labels,"Закрыть").center(),|m|matches!(m,Message::CardEditCancel));
                assert!(app.card_edit.is_none());
                send(&mut app,Message::TreeSelect(page));send(&mut app,Message::PageZoom(0));
                let (_,m)=toolbar_dropdown::tests::locate(&app,&mut tree,size,false,|r|r.height>12.&&r.width>12.,|m|matches!(m,Message::Tool(Tool::InsertLink)));
                send(&mut app,m);assert!(app.link_open);
                let link=centered(&app,&mut tree,size,FloatKind::Link);
                let req=app.link_float_origin.as_ref().unwrap().0;
                let labels=layout_app(&app,&mut tree,size);let input=by_label(&labels,"Адрес ссылки");assert!(link.contains(input.center()));
                append_in_field(&mut app,&mut tree,size,input.center(),"Q",|m|matches!(m,Message::LinkFloatInput(r,v)if *r==req&&v=="Q"));
                send(&mut app,Message::ModifiersChanged(win,Modifiers::CTRL));
                let before=page_zoom_percent();
                let at=Point::new(link.x+20.,link.y+15.);
                let (status,msgs)=event(&app,&mut tree,size,at,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Lines{x:0.,y:1.}}));
                for m in msgs.clone(){send(&mut app,m);}
                eprintln!("WHEEL {tag} link title Ctrl at {at:?} status={status:?} zoom {before} -> {} messages={msgs:?}",page_zoom_percent());
                if before!=page_zoom_percent()||msgs.iter().any(|m|matches!(m,Message::PageZoom(_))) {defects.push(format!("{tag} link Ctrl wheel changed underlying page zoom"));}
                send(&mut app,Message::ModifiersChanged(win,Modifiers::empty()));
                let input=value_bounds(&app,&mut tree,size,FloatKind::Link,"Q");
                append_in_field(&mut app,&mut tree,size,input.center(),"!",|m|matches!(m,Message::LinkFloatInput(r,v)if *r==req&&v=="Q!"));
                assert_eq!(app.link_input,"Q!");frame(&app,&mut tree,size,1.,&format!("{tag}-link-after-wheel"));
                let close=header_close(&app,&mut tree,size,FloatKind::Link);hit(&mut app,&mut tree,size,close.center(),|m|matches!(m,Message::LinkFloatClose(r)if *r==req));
                assert!(!app.link_open);send(&mut app,Message::PageZoom(0));
                assert_eq!(db.list_board_cards(board).unwrap(),saved_cards);assert_eq!(db.list_board_connections(board).unwrap(),saved_edges);assert_eq!(db.list_story_variables(board).unwrap(),saved_vars);assert_eq!(db.get_page(page).unwrap().unwrap(),saved_page);
            });
        }
        assert!(defects.is_empty(),"visible float wheel defects: {defects:#?}");
    }

    #[test]
    fn actual_variable_and_link_fields_own_russian_clipboard_shortcuts() {
        use iced::advanced::{Clipboard,clipboard::Kind};
        #[derive(Default)]struct LocalClipboard(Option<String>);
        impl Clipboard for LocalClipboard{
            fn read(&self,_:Kind)->Option<String>{self.0.clone()}
            fn write(&mut self,_:Kind,v:String){self.0=Some(v);}
        }
        let d=tempfile::tempdir().unwrap();let mut defects=Vec::new();
        for size in [Size::new(1500.,800.),Size::new(1920.,900.)]{
            let tag=format!("{}",size.width as u32);
            settings::with_test_file(d.path().join(format!("settings-keys-{tag}.json")),||{
                let path=d.path().join(format!("keys-{tag}.nw"));let db=ProjectDatabase::open(&path).unwrap();
                let page=db.create_page("QA Рукопись",PageKind::Page,None).unwrap();
                db.update_page(page,&PagePatch{content:Some("<p>Авторская рукопись не меняется.</p>".into()),..Default::default()}).unwrap();
                let space=db.create_space_file_verified(None).unwrap();let board=db.get_default_board().unwrap().unwrap().id;
                let id=db.create_board_card(board,"QA Условие","condition",50.,50.).unwrap();
                let other=db.create_board_card(board,"QA Финал","ending",610.,80.).unwrap();
                let variable=db.create_story_variable(board,"QA Имя","text","Начальное QA","Описание QA").unwrap();
                let cards=db.list_board_cards(board).unwrap();let vars=db.list_story_variables(board).unwrap();let original_page=db.get_page(page).unwrap().unwrap();
                let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());resize(&mut app,size);app.show_pages=true;app.show_world=true;
                send(&mut app,Message::Tool(if size.width>1500.{Tool::SetDark}else{Tool::SetLight}));
                let mut tree=Tree::empty();let mut cb=LocalClipboard::default();
                let native=|app:&mut App,tree:&mut Tree,cb:&mut LocalClipboard,at:Point,event:Event|{
                    let mut view=app.main_view();tree.diff(view.as_widget());let r=software();let node=view.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
                    let mut out=vec![];let mut sh=iced::advanced::Shell::new(&mut out);
                    let status=view.as_widget_mut().on_event(tree,event.clone(),Layout::new(&node),mouse::Cursor::Available(at),&r,cb,&mut sh,&Rectangle::with_size(size));
                    drop(sh);drop(view);
                    for m in out.iter().cloned(){send(app,m);}
                    let relay=App::keyboard_message(&event,status,win);
                    if let Some(m)=relay.clone(){send(app,m);}
                    eprintln!("KEY {tag} {event:?} status={status:?}, native={out:?}, relay={relay:?}");
                    status
                };
                let focus=|app:&mut App,tree:&mut Tree,cb:&mut LocalClipboard,at:Point|{
                    for ev in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{native(app,tree,cb,at,Event::Mouse(ev));}
                };
                let key=|app:&mut App,tree:&mut Tree,cb:&mut LocalClipboard,at:Point,ch:&str,code:keyboard::key::Code,ctrl:bool|{
                    let k=Key::Character(ch.into());let mods=if ctrl{Modifiers::CTRL}else{Modifiers::empty()};
                    native(app,tree,cb,at,Event::Keyboard(keyboard::Event::ModifiersChanged(mods)));
                    let status=native(app,tree,cb,at,Event::Keyboard(keyboard::Event::KeyPressed{key:k.clone(),modified_key:k.clone(),physical_key:keyboard::key::Physical::Code(code),location:keyboard::Location::Standard,modifiers:mods,text:(!ctrl).then(||ch.into())}));
                    native(app,tree,cb,at,Event::Keyboard(keyboard::Event::KeyReleased{key:k,location:keyboard::Location::Standard,modifiers:mods}));
                    native(app,tree,cb,at,Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::empty())));status
                };
                send(&mut app,Message::TreeSelect(space));app.graph_offset=(0.,0.);app.board_zoom=1.;
                let _=layout_app(&app,&mut tree,size);let bs=app.board_viewport.get().unwrap();
                let canvas=toolbar_dropdown::tests::geometry(&app,&mut tree,size).0.into_iter().find(|r|(r.width-bs.width).abs()<0.1&&(r.height-bs.height).abs()<0.1&&r.y>90.).unwrap();
                let at=Point::new(canvas.x+75.,canvas.y+75.);
                let (_,msgs)=event(&app,&mut tree,size,at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
                send(&mut app,msgs.into_iter().find(|m|matches!(m,Message::BoardContextAt{menu:CtxMenu::BoardCard(i),..}if *i==id)).unwrap());send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let labels=layout_app(&app,&mut tree,size);hit(&mut app,&mut tree,size,by_label(&labels,"Текст и свойства").center(),|m|matches!(m,Message::BoardContextEdit{id:i,rename:false,..}if *i==id));
                let draft=app.card_edit_fingerprint();
                let labels=layout_app(&app,&mut tree,size);hit(&mut app,&mut tree,size,by_label(&labels,"Переменные истории…").center(),|m|matches!(m,Message::CardVarsOpen(_)));
                let labels=layout_app(&app,&mut tree,size);hit(&mut app,&mut tree,size,by_label(&labels,"Изменить").center(),|m|matches!(m,Message::CardVarsAction{action:board_ux::VarsAction::Edit(i),..}if *i==variable));
                let selection=app.board_multi.clone();assert_eq!(selection,HashSet::from([id]));
                for (field,original) in [(0,"QA Имя"),(1,"Начальное QA"),(2,"Описание QA")]{
                    let get=|app:&App|match field{0=>app.var_name.clone(),1=>app.var_initial.clone(),_=>app.var_description.clone()};
                    let at=value_bounds(&app,&mut tree,size,FloatKind::BoardVars,original).center();focus(&mut app,&mut tree,&mut cb,at);
                    let select=key(&mut app,&mut tree,&mut cb,at,"ф",keyboard::key::Code::KeyA,true);
                    cb.0=None;
                    let copy=key(&mut app,&mut tree,&mut cb,at,"с",keyboard::key::Code::KeyC,true);
                    let copied=cb.0.as_deref()==Some(original);
                    let cut=key(&mut app,&mut tree,&mut cb,at,"ч",keyboard::key::Code::KeyX,true);let cleared=get(&app).is_empty();
                    let distinct=format!("{original}?");
                    cb.0=Some(distinct.clone());
                    let paste=key(&mut app,&mut tree,&mut cb,at,"м",keyboard::key::Code::KeyV,true);
                    let pasted=get(&app)==distinct;
                    key(&mut app,&mut tree,&mut cb,at,"ф",keyboard::key::Code::KeyA,true);
                    key(&mut app,&mut tree,&mut cb,at,"!",keyboard::key::Code::Digit1,false);
                    let replaced=get(&app)=="!";
                    let preserved=app.board_multi==selection;
                    eprintln!("VARS {tag} field={field}: select={select:?} copy={copy:?}/{copied} cut={cut:?}/{cleared} paste={paste:?}/{pasted} replace={replaced} selection={:?} expected={selection:?}",app.board_multi);
                    frame(&app,&mut tree,size,1.,&format!("{tag}-vars-ru-{field}"));
                    if !(copied&&cleared&&pasted&&replaced&&preserved){defects.push(format!("{tag} variables field {field} RU clipboard local={copied}/{cleared}/{pasted}/{replaced} selection preserved={preserved}"));}
                    // Recover via the genuinely supported Latin shortcuts, not
                    // a model setter, so other independent fixtures proceed.
                    key(&mut app,&mut tree,&mut cb,at,"a",keyboard::key::Code::KeyA,true);
                    cb.0=Some(original.into());key(&mut app,&mut tree,&mut cb,at,"v",keyboard::key::Code::KeyV,true);
                    assert_eq!(get(&app),original,"Latin native positive control");
                    if app.board_multi!=selection{app.select_story_card(id,false);}
                }
                let labels=layout_app(&app,&mut tree,size);hit(&mut app,&mut tree,size,by_label(&labels,"Отмена").center(),|m|matches!(m,Message::CardVarsAction{action:board_ux::VarsAction::CancelEdit,..}));
                assert_eq!(db.list_story_variables(board).unwrap(),vars);
                // Actual edit/save from the same existing form, with one
                // distinct new clipboard value in the authored description.
                let labels=layout_app(&app,&mut tree,size);hit(&mut app,&mut tree,size,by_label(&labels,"Изменить").center(),|m|matches!(m,Message::CardVarsAction{action:board_ux::VarsAction::Edit(i),..}if *i==variable));
                let at=value_bounds(&app,&mut tree,size,FloatKind::BoardVars,"Описание QA").center();focus(&mut app,&mut tree,&mut cb,at);
                key(&mut app,&mut tree,&mut cb,at,"ф",keyboard::key::Code::KeyA,true);cb.0=Some("Новое описание QA".into());
                key(&mut app,&mut tree,&mut cb,at,"м",keyboard::key::Code::KeyV,true);
                assert_eq!(app.var_description,"Новое описание QA");assert_eq!(app.var_type,"text");
                let request=app.board_ux.vars_request;
                let labels=layout_app(&app,&mut tree,size);hit(&mut app,&mut tree,size,by_label(&labels,"Сохранить").center(),|m|matches!(m,Message::CardVarsAction{request:r,action:board_ux::VarsAction::Save}if *r==request));
                let mut expected_vars=vars.clone();expected_vars[0].description="Новое описание QA".into();
                assert_eq!(db.list_story_variables(board).unwrap(),expected_vars);assert!(app.var_edit_id.is_none());
                let close=header_close(&app,&mut tree,size,FloatKind::BoardVars);hit(&mut app,&mut tree,size,close.center(),|m|matches!(m,Message::CardVarsAction{action:board_ux::VarsAction::Close,..}));
                assert_eq!(app.card_edit_fingerprint(),draft);
                let labels=layout_app(&app,&mut tree,size);hit(&mut app,&mut tree,size,by_label(&labels,"Переменные истории…").center(),|m|matches!(m,Message::CardVarsOpen(_)));
                assert_ne!(request,app.board_ux.vars_request);
                send(&mut app,Message::CardVarsAction{request,action:board_ux::VarsAction::Name("STALE".into())});assert!(app.var_name.is_empty());
                assert_eq!(db.list_story_variables(board).unwrap(),expected_vars);
                let close=header_close(&app,&mut tree,size,FloatKind::BoardVars);hit(&mut app,&mut tree,size,close.center(),|m|matches!(m,Message::CardVarsAction{action:board_ux::VarsAction::Close,..}));
                assert_eq!(app.card_edit_fingerprint(),draft);let labels=layout_app(&app,&mut tree,size);hit(&mut app,&mut tree,size,by_label(&labels,"Закрыть").center(),|m|matches!(m,Message::CardEditCancel));
                send(&mut app,Message::TreeSelect(page));send(&mut app,Message::PageZoom(0));
                let (_,m)=toolbar_dropdown::tests::locate(&app,&mut tree,size,false,|r|r.height>12.&&r.width>12.,|m|matches!(m,Message::Tool(Tool::InsertLink)));send(&mut app,m);
                assert!(app.link_open);let req=app.link_float_origin.as_ref().unwrap().0;
                let doc=app.editor.document().clone();let selected=app.editor.selection_range();let cursor=app.editor.cursor();
                let at=value_bounds(&app,&mut tree,size,FloatKind::Link,"Адрес ссылки").center();focus(&mut app,&mut tree,&mut cb,at);
                cb.0=Some("https://example.invalid/qa".into());key(&mut app,&mut tree,&mut cb,at,"v",keyboard::key::Code::KeyV,true);assert_eq!(app.link_input,"https://example.invalid/qa");
                let local=value_bounds(&app,&mut tree,size,FloatKind::Link,"https://example.invalid/qa").center();focus(&mut app,&mut tree,&mut cb,local);
                key(&mut app,&mut tree,&mut cb,local,"ф",keyboard::key::Code::KeyA,true);
                cb.0=None;key(&mut app,&mut tree,&mut cb,local,"с",keyboard::key::Code::KeyC,true);
                let copied=cb.0.as_deref()==Some("https://example.invalid/qa");
                key(&mut app,&mut tree,&mut cb,local,"ч",keyboard::key::Code::KeyX,true);let cleared=app.link_input.is_empty();
                cb.0=Some("https://example.invalid/new".into());key(&mut app,&mut tree,&mut cb,local,"м",keyboard::key::Code::KeyV,true);let pasted=app.link_input=="https://example.invalid/new";
                let intact=app.editor.document()==&doc&&app.editor.selection_range()==selected&&app.editor.cursor()==cursor&&app.link_float_origin.as_ref().map(|r|r.0)==Some(req);
                eprintln!("LINK {tag}: copy={copied} cut={cleared} paste={pasted} manuscript/cursor/selection/request intact={intact}");
                frame(&app,&mut tree,size,1.,&format!("{tag}-link-ru"));
                if !(copied&&cleared&&pasted&&intact){defects.push(format!("{tag} Link RU clipboard local={copied}/{cleared}/{pasted}, manuscript selection/request intact={intact}"));}
                let close=header_close(&app,&mut tree,size,FloatKind::Link);hit(&mut app,&mut tree,size,close.center(),|m|matches!(m,Message::LinkFloatClose(r)if *r==req));
                assert_eq!(db.get_page(page).unwrap().unwrap(),original_page);
                // Reopen via the real tool and verify stale old request cannot
                // replace the new local input. Insert through ordinary button
                // and save through the normal Ctrl+S action.
                let (_,m)=toolbar_dropdown::tests::locate(&app,&mut tree,size,false,|r|r.height>12.&&r.width>12.,|m|matches!(m,Message::Tool(Tool::InsertLink)));send(&mut app,m);
                let fresh=app.link_float_origin.as_ref().unwrap().0;assert_ne!(fresh,req);assert!(app.link_input.is_empty());
                send(&mut app,Message::LinkFloatInput(req,"https://stale.invalid".into()));assert!(app.link_input.is_empty());
                let at=value_bounds(&app,&mut tree,size,FloatKind::Link,"Адрес ссылки").center();focus(&mut app,&mut tree,&mut cb,at);
                cb.0=Some("https://example.invalid/saved".into());key(&mut app,&mut tree,&mut cb,at,"м",keyboard::key::Code::KeyV,true);
                assert_eq!(app.link_input,"https://example.invalid/saved");
                let labels=layout_app(&app,&mut tree,size);hit(&mut app,&mut tree,size,by_label(&labels,"Вставить").center(),|m|matches!(m,Message::LinkFloatInsert(r)if *r==fresh));
                assert!(!app.link_open);
                let expected_html=app.editor.document().to_html();assert!(expected_html.contains("https://example.invalid/saved")&&expected_html.contains("Авторская рукопись не меняется.")&&!expected_html.contains("stale.invalid"));
                key(&mut app,&mut tree,&mut cb,at,"ы",keyboard::key::Code::KeyS,true);
                let saved_page=db.get_page(page).unwrap().unwrap();assert_eq!(saved_page.content,expected_html);
                let mut expected_page=original_page;expected_page.content=expected_html;expected_page.updated_at=saved_page.updated_at.clone();assert_eq!(saved_page,expected_page);
                assert_eq!(db.list_board_cards(board).unwrap(),cards);assert_eq!(db.list_story_variables(board).unwrap(),expected_vars);
                let _=other;
            });
        }
        assert!(defects.is_empty(),"local Russian clipboard defects: {defects:#?}");
    }

    #[test]
    fn actual_first_open_float_inventory_centers_measured_panels() {
        let d=tempfile::tempdir().unwrap();
        let mut errors=Vec::new();
        for size in [Size::new(1500.,800.),Size::new(1920.,900.)] {
            let tag=format!("{}",size.width as u32);
            let dir=d.path().join(&tag);std::fs::create_dir(&dir).unwrap();
            let settings_path=dir.join("settings.json");
            settings::with_test_file(settings_path.clone(),||{
                let path=dir.join("QA центр окон.nw");let db=ProjectDatabase::open(&path).unwrap();
                let page=db.create_page("QA Рукопись",PageKind::Page,None).unwrap();
                let del=db.create_page("QA Удаляемая",PageKind::Page,None).unwrap();
                let category=db.create_category("QA Персонажи").unwrap();
                let obj=db.create_world_object(category,"QA Герой").unwrap();
                let space=db.create_space_file_verified(None).unwrap();let board=db.get_default_board().unwrap().unwrap().id;
                let scene=db.create_board_card(board,"QA Сцена","scene",40.,80.).unwrap();
                let condition=db.create_board_card(board,"QA Условие","condition",500.,80.).unwrap();
                let ending=db.create_board_card(board,"QA Финал","ending",880.,160.).unwrap();
                let edge=db.create_board_connection(board,scene,ending,&ConnectionSpec{connection_type:"next".into(),label:"QA Ветка".into(),source_anchor:"right".into(),target_anchor:"left".into()}).unwrap();
                let mut map=MapData::default();let marker=map.add_marker("QA Место","location",100.,100.);
                let (map_file,_)=db.create_map_file_verified(None,Some(map.to_value())).unwrap();
                let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path);
                resize(&mut app,size);app.show_pages=true;app.show_world=true;
                if size.width>1500.{send(&mut app,Message::Tool(Tool::SetDark));}
                let mut tree=Tree::empty();
                let mut capture=|app:&App,tree:&mut Tree,kind:FloatKind,name:&str|{
                    let _=layout_app(app,tree,size);
                    assert!(app.float_kind_open(kind),"{name} not open: {}",app.status);
                    let r=measured(app,size,kind);let c=r.center();let c_expected=Point::new(size.width/2.,size.height/2.);
                    eprintln!("FLOAT {tag} {name} actual={r:?} center={c:?} expected={c_expected:?}");
                    frame(app,tree,size,1.,&format!("{tag}-{name}"));
                    if (c.x-c_expected.x).abs()>1.||(c.y-c_expected.y).abs()>1.{errors.push(format!("{tag} {name} {c:?} != {c_expected:?}"));}
                };
                let escape=|app:&mut App|send(app,Message::Key(win,Key::Named(Named::Escape),Modifiers::default(),None));
                let label_hit=|app:&mut App,tree:&mut Tree,label:&str,accept:fn(&Message)->bool|{
                    let labels=layout_app(app,tree,size);hit(app,tree,size,by_label(&labels,label).center(),accept);
                };
                let open_help=|app:&mut App,tree:&mut Tree,label:&str,tool:Tool|{
                    label_hit(app,tree,"Справка",|m|matches!(m,Message::ToggleMenu(Menu::Help)));
                    send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                    let labels=layout_app(app,tree,size);hit(app,tree,size,by_label(&labels,label).center(),|m|matches!(m,Message::MenuItem(t) if std::mem::discriminant(t)==std::mem::discriminant(&tool)));
                };
                open_help(&mut app,&mut tree,"Быстрые клавиши",Tool::Shortcuts);
                capture(&app,&mut tree,FloatKind::Shortcuts,"shortcuts");label_hit(&mut app,&mut tree,"Закрыть",|m|matches!(m,Message::ShortcutsClose));
                open_help(&mut app,&mut tree,"О программе",Tool::About);
                capture(&app,&mut tree,FloatKind::Shortcuts,"about");escape(&mut app);
                send(&mut app,Message::TreeSelect(page));
                send(&mut app,Message::TreeAction(TreeAction::NewPage));capture(&app,&mut tree,FloatKind::Creation,"new-page");
                label_hit(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::CreationCancel(_)));
                send(&mut app,Message::WorldAction(WorldAction::NewCategory));capture(&app,&mut tree,FloatKind::InlineName,"new-category");
                label_hit(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::InlineName(_,inline_forms::Action::Cancel)));
                send(&mut app,Message::TreeSelect(del));send(&mut app,Message::TreeAction(TreeAction::Delete));
                capture(&app,&mut tree,FloatKind::TreeDelete,"delete-page");label_hit(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::TreeDeleteCancel(_)));
                send(&mut app,Message::TreeSelect(page));
                send(&mut app,Message::Tool(Tool::Table));capture(&app,&mut tree,FloatKind::Table,"table");escape(&mut app);
                send(&mut app,Message::Tool(Tool::InsertLink));capture(&app,&mut tree,FloatKind::Link,"link");escape(&mut app);
                send(&mut app,Message::FormatWindow(true));capture(&app,&mut tree,FloatKind::Format,"format");send(&mut app,Message::FormatWindow(false));
                send(&mut app,Message::CategorySelect(category));
                label_hit(&mut app,&mut tree,"QA Герой",|m|matches!(m,Message::ObjectSelect(_)));
                assert_eq!(app.selected_object,Some(obj));capture(&app,&mut tree,FloatKind::Object,"object");
                label_hit(&mut app,&mut tree,"Закрыть",|m|matches!(m,Message::WorldFormScoped{..}));assert!(!app.object_window);
                send(&mut app,Message::TreeSelect(map_file));app.propose_map_removal(MapRemoval::Markers(vec![marker.clone()]));
                capture(&app,&mut tree,FloatKind::MapRemoval,"map-removal");
                label_hit(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::MapRemovalCancel(_)));
                send(&mut app,Message::TreeSelect(space));app.select_story_card(condition,false);
                send(&mut app,Message::OpenCardEdit);capture(&app,&mut tree,FloatKind::BoardCard,"board-card");
                label_hit(&mut app,&mut tree,"Переменные истории…",|m|matches!(m,Message::CardVarsOpen(_)));
                capture(&app,&mut tree,FloatKind::BoardVars,"board-vars");let request=app.board_ux.vars_request;send(&mut app,Message::CardVarsAction{request,action:board_ux::VarsAction::Close});
                send(&mut app,Message::CardEditCancel);
                send(&mut app,Message::BoardQuickRename(condition));capture(&app,&mut tree,FloatKind::BoardRename,"board-rename");
                escape(&mut app);assert!(!app.board_rename_open());
                send(&mut app,Message::BoardEdgeLabelOpen(edge));capture(&app,&mut tree,FloatKind::BoardEdge,"board-edge");
                label_hit(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::EdgeLabelCancel));
                send(&mut app,Message::DialogueImportToggle);capture(&app,&mut tree,FloatKind::BoardDialogue,"board-dialogue");
                label_hit(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::DialogueImportCancel));
                send(&mut app,Message::Tool(Tool::FlowValidate));capture(&app,&mut tree,FloatKind::BoardReport,"board-report");
                label_hit(&mut app,&mut tree,"Закрыть",|m|matches!(m,Message::FlowReportClose));
                // Already-centered independent exporters do not use FloatKind.
                let centered_export=|app:&App,tree:&mut Tree,name:&str|{
                    let el=app.main_view();tree.diff(el.as_widget());let r=software();let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
                    fn centered(l:Layout<'_>,size:Size)->Option<Rectangle>{let b=l.bounds();if (b.width-560.).abs()<0.1&&b.height>100.&&b.height<size.height&&(b.center_x()-size.width/2.).abs()<1.&&(b.center_y()-size.height/2.).abs()<1.{Some(b)}else{l.children().find_map(|c|centered(c,size))}}
                    eprintln!("EXPORT {tag} {name} {:?}",centered(Layout::new(&node),size).expect("centered 560px export modal"));
                    frame(app,tree,size,1.,&format!("{tag}-{name}"));
                };
                let open_export=|app:&mut App,tree:&mut Tree|{label_hit(app,tree,"Экспорт",|m|matches!(m,Message::ToggleMenu(Menu::Export)));send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
                app.select_story_card(scene,false);open_export(&mut app,&mut tree);
                let (_,m)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,|r|r.height>10.&&r.width>20.,|m|matches!(m,Message::VnExport(vn_export_ui::Action::Open(_))));send(&mut app,m);
                assert!(app.vn_export.open(),"{}",app.status);centered_export(&app,&mut tree,"renpy");
                let request=app.vn_export.request().unwrap();send(&mut app,Message::VnExport(vn_export_ui::Action::Cancel(request)));
                send(&mut app,Message::TreeSelect(page));
                use writer_world_core::manuscript_export::ManuscriptFormat;
                for (format,name,_label) in [(ManuscriptFormat::Txt,"txt","Текст рукописи (.txt)…"),(ManuscriptFormat::Markdown,"md","Markdown (.md)…"),(ManuscriptFormat::Html,"html","Веб-страница (.html)…")]{
                    open_export(&mut app,&mut tree);
                    let (_,m)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,|r|r.height>10.&&r.width>20.,|m|matches!(m,Message::ManuscriptExport(manuscript_export_ui::Action::Open(f,_)) if *f==format));send(&mut app,m);
                    assert!(app.manuscript_export.open());centered_export(&app,&mut tree,name);
                    let request=app.manuscript_export.request().unwrap();send(&mut app,Message::ManuscriptExport(manuscript_export_ui::Action::Cancel(request)));
                }
                open_export(&mut app,&mut tree);let (_,m)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,|r|r.height>10.&&r.width>20.,|m|matches!(m,Message::Publication(publication_ui::Action::Open)));send(&mut app,m);capture(&app,&mut tree,FloatKind::Publication,"pdf");
                app.publication.reset();
                // Actual settings persistence failure, not synthetic flag.
                app.settings.save();let saved=dir.join("settings-before.json");
                std::fs::rename(&settings_path,&saved).unwrap();std::fs::create_dir(&settings_path).unwrap();
                send(&mut app,Message::Tool(Tool::ToggleTheme));send(&mut app,Message::WindowCloseRequested(win));
                assert!(app.settings_exit_prompt.is_some());capture(&app,&mut tree,FloatKind::Shortcuts,"settings-exit");
                label_hit(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::SettingsExit(_,SettingsExitChoice::Cancel)));assert!(app.settings_exit_prompt.is_none());
                std::fs::remove_dir(&settings_path).unwrap();std::fs::rename(&saved,&settings_path).unwrap();
                send(&mut app,Message::TreeAction(TreeAction::NewFolder));capture(&app,&mut tree,FloatKind::Creation,"new-folder");
                label_hit(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::CreationCancel(_)));
                send(&mut app,Message::Tool(Tool::New));capture(&app,&mut tree,FloatKind::Creation,"new-project");
                label_hit(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::CreationCancel(_)));
                send(&mut app,Message::CategorySelect(category));send(&mut app,Message::ObjectSelect(obj));
                label_hit(&mut app,&mut tree,"Закрыть",|m|matches!(m,Message::WorldFormScoped{..}));
                send(&mut app,Message::WorldAction(WorldAction::RenameObject));capture(&app,&mut tree,FloatKind::Object,"object-rename");
                label_hit(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::ObjectRenameCancel(_)));
                send(&mut app,Message::WorldAction(WorldAction::DeleteObject));capture(&app,&mut tree,FloatKind::TreeDelete,"world-delete");
                label_hit(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::WorldDeleteCancel(_)));
                send(&mut app,Message::TreeSelect(space));app.select_story_card(condition,false);
                send(&mut app,Message::BoardOpenFieldPicker(condition,writer_world_core::board_fields::BoardFieldTarget::ConditionContext));capture(&app,&mut tree,FloatKind::BoardCard,"board-field-picker");
                label_hit(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::BoardFieldPicker{action:board_field_ui::Action::Close,..}));
                app.select_story_card(condition,false);send(&mut app,Message::Tool(Tool::DeleteNode));capture(&app,&mut tree,FloatKind::TreeDelete,"board-delete");
                label_hit(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::BoardDeleteCancel(_)));
                assert_eq!(db.list_board_cards(board).unwrap().len(),3);
                assert_eq!(db.get_page(del).unwrap().unwrap().title,"QA Удаляемая");assert_eq!(db.get_world_object(obj).unwrap().unwrap().name,"QA Герой");
            });
        }
        assert!(errors.is_empty(),"off-center windows: {errors:#?}");
    }

    #[test]
    fn actual_auto_center_retains_manual_drag_and_explicit_reopen_resets() {
        let d=tempfile::tempdir().unwrap();
        settings::with_test_file(d.path().join("settings.json"),||{
            let path=d.path().join("QA placement.nw");let db=ProjectDatabase::open(&path).unwrap();
            let page=db.create_page("QA Рукопись",PageKind::Page,None).unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path);
            let wide=Size::new(1920.,900.);let small=Size::new(1500.,800.);resize(&mut app,wide);
            let mut tree=Tree::empty();
            let center=|app:&App,tree:&mut Tree,size:Size,kind:FloatKind|{
                let _=layout_app(app,tree,size);let r=measured(app,size,kind);
                assert!((r.center_x()-size.width/2.).abs()<1.&&(r.center_y()-size.height/2.).abs()<1.,"{kind:?} actual {r:?}");
                r
            };
            let escape=|app:&mut App|send(app,Message::Key(win,Key::Named(Named::Escape),Modifiers::default(),None));
            send(&mut app,Message::Tool(Tool::InsertLink));
            let original=center(&app,&mut tree,wide,FloatKind::Link);assert!(app.link_window_pos.is_none());
            resize(&mut app,small);center(&app,&mut tree,small,FloatKind::Link);
            resize(&mut app,wide);assert_eq!(center(&app,&mut tree,wide,FloatKind::Link),original);
            // Real title press and first cursor event lock the offset without
            // changing the logical position or replacing auto placement.
            let at=Point::new(original.x+28.,original.y+19.);
            let (_,m)=event(&app,&mut tree,wide,at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
            send(&mut app,m.into_iter().find(|m|matches!(m,Message::FloatGrab(FloatKind::Link))).unwrap());
            let (_,m)=event(&app,&mut tree,wide,at,Event::Mouse(mouse::Event::CursorMoved{position:at}));
            send(&mut app,m.into_iter().find(|m|matches!(m,Message::FloatMove(_))).unwrap());
            assert!(app.link_window_pos.is_none());assert_eq!(center(&app,&mut tree,wide,FloatKind::Link),original);
            let (_,m)=event(&app,&mut tree,wide,at,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
            send(&mut app,m.into_iter().find(|m|matches!(m,Message::FloatDrop)).unwrap());
            assert!(app.float_drag.is_none());
            drag(&mut app,&mut tree,wide,FloatKind::Link,Point::new(1919.,899.));
            let edge=measured(&app,wide,FloatKind::Link);
            assert!((edge.x+edge.width-wide.width).abs()<0.1&&(edge.y+edge.height-wide.height).abs()<0.1);
            let requested=app.link_window_pos.expect("actual drag stores manual placement");
            frame(&app,&mut tree,wide,1.,"link-manual-wide");
            resize(&mut app,small);let _=layout_app(&app,&mut tree,small);let clamped=measured(&app,small,FloatKind::Link);
            assert!((clamped.x+clamped.width-small.width).abs()<0.1&&(clamped.y+clamped.height-small.height).abs()<0.1);
            assert_eq!(app.link_window_pos,Some(requested));frame(&app,&mut tree,small,1.,"link-manual-clamped");
            escape(&mut app);assert!(!app.link_open);
            send(&mut app,Message::Tool(Tool::InsertLink));let _=layout_app(&app,&mut tree,small);
            assert_eq!(measured(&app,small,FloatKind::Link),clamped);
            resize(&mut app,wide);let _=layout_app(&app,&mut tree,wide);assert_eq!(measured(&app,wide,FloatKind::Link),edge);
            escape(&mut app);assert!(!app.link_open);
            // Creation is an existing explicit-on-open reset type. A later
            // new draft starts in the center even after its prior drag.
            send(&mut app,Message::TreeAction(TreeAction::NewPage));center(&app,&mut tree,wide,FloatKind::Creation);
            drag(&mut app,&mut tree,wide,FloatKind::Creation,Point::new(0.,0.));assert!(app.creation_window_pos.is_some());
            let labels=layout_app(&app,&mut tree,wide);
            hit(&mut app,&mut tree,wide,by_label(&labels,"Отмена").center(),|m|matches!(m,Message::CreationCancel(_)));
            send(&mut app,Message::TreeAction(TreeAction::NewPage));assert!(app.creation_window_pos.is_none());center(&app,&mut tree,wide,FloatKind::Creation);
            resize(&mut app,small);center(&app,&mut tree,small,FloatKind::Creation);
            frame(&app,&mut tree,small,1.,"creation-reset-center");
            let labels=layout_app(&app,&mut tree,small);
            hit(&mut app,&mut tree,small,by_label(&labels,"Отмена").center(),|m|matches!(m,Message::CreationCancel(_)));
            assert_eq!(db.list_pages().unwrap().len(),1);assert_eq!(app.project.as_ref().unwrap().page_id,page);
            send(&mut app,Message::TreeAction(TreeAction::NewPage));center(&app,&mut tree,small,FloatKind::Creation);
            let request=app.creation_draft.as_ref().unwrap().request;
            send(&mut app,Message::CreationTitle(request,"QA Созданная страница".into()));
            let labels=layout_app(&app,&mut tree,small);hit(&mut app,&mut tree,small,by_label(&labels,"Создать").center(),|m|matches!(m,Message::CreationAccept(r)if *r==request));
            assert!(app.creation_draft.is_none());assert_eq!(db.list_pages().unwrap().len(),2);
            assert!(db.list_pages().unwrap().iter().any(|r|r.title=="QA Созданная страница"));
            // Explicit About/Shortcuts positioning still resets; no manual
            // preference is serialized or changes the manuscript.
            send(&mut app,Message::Tool(Tool::Shortcuts));center(&app,&mut tree,small,FloatKind::Shortcuts);
            drag(&mut app,&mut tree,small,FloatKind::Shortcuts,Point::new(0.,0.));
            escape(&mut app);send(&mut app,Message::Tool(Tool::About));center(&app,&mut tree,small,FloatKind::Shortcuts);
            escape(&mut app);assert!(!app.shortcuts_open);
        });
    }
    #[test]
    fn actual_creation_float_corners_resize_controls_and_no_clickthrough() {
        let d=tempfile::tempdir().unwrap();
        settings::with_test_file(d.path().join("settings.json"),||{
            let path=d.path().join("QA окна.nw");let db=ProjectDatabase::open(&path).unwrap();
            let first=db.create_page("Предисловие",PageKind::Page,None).unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path);
            let wide=Size::new(1920.,1080.);resize(&mut app,wide);
            app.show_pages=true;app.show_world=true;
            let mut tree=Tree::new(app.main_view().as_widget());
            let prior=layout_app(&app,&mut tree,wide);
            let base=by_label(&prior,"Предисловие");
            send(&mut app,Message::TreeAction(TreeAction::NewPage));
            let started=layout_app(&app,&mut tree,wide);assert_eq!(by_label(&started,"Предисловие"),base);
            let initial=measured(&app,wide,FloatKind::Creation);
            assert_eq!(initial.width,330.);assert!((initial.center_x()-wide.width/2.).abs()<1.&&(initial.center_y()-wide.height/2.).abs()<1.);
            for target in [Point::new(0.,0.),Point::new(wide.width-1.,0.),
                Point::new(0.,wide.height-1.),Point::new(wide.width-1.,wide.height-1.)] {
                drag(&mut app,&mut tree,wide,FloatKind::Creation,target);
                let r=measured(&app,wide,FloatKind::Creation);
                if target.x==0. {assert_eq!(r.x,0.);}else{assert!((r.x+r.width-wide.width).abs()<0.1);}
                if target.y==0. {assert_eq!(r.y,0.);}else{assert!((r.y+r.height-wide.height).abs()<0.1);}
            }
            let small=Size::new(1500.,800.);resize(&mut app,small);
            let labels=layout_app(&app,&mut tree,small);let r=measured(&app,small,FloatKind::Creation);
            let save=by_label(&labels,"Создать");let cancel=by_label(&labels,"Отмена");
            assert!(r.contains(save.center())&&r.contains(cancel.center()));
            for dpi in [1.0,1.25,2.0]{frame(&app,&mut tree,small,dpi,&format!("edge-{}",(dpi*100.)as u32));}
            // A blank point within the panel captures the mouse instead of
            // activating the manuscript or invoking the outside-cancel layer.
            let p=Point::new(r.x+3.,r.y+4.);
            let(status,out)=event(&app,&mut tree,small,p,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
            assert_eq!(status,event::Status::Captured);assert!(!out.iter().any(|m|matches!(m,Message::Click{..}|Message::TreeSelect(_)|Message::CreationCancel(_))));
            let req=app.creation_draft.as_ref().unwrap().request;
            hit(&mut app,&mut tree,small,cancel.center(),|m|matches!(m,Message::CreationCancel(r) if *r==req));
            assert!(app.creation_draft.is_none());assert_eq!(db.list_pages().unwrap().len(),1);assert_eq!(app.project.as_ref().unwrap().page_id,first);
            // Reduced logical viewport: header remains visible, long format list
            // scrolls its body, bottom cancel/create reachable by wheel.
            let reduced=Size::new(1500.,240.);resize(&mut app,reduced);
            send(&mut app,Message::TreeAction(TreeAction::NewPage));
            let _=layout_app(&app,&mut tree,reduced);
            let r=measured(&app,reduced,FloatKind::Creation);
            assert!(r.height<=reduced.height+0.01);assert_eq!(r.y,0.);
            let p=Point::new(r.x+100.,r.y+120.);
            for _ in 0..5{
                let _=event(&app,&mut tree,reduced,p,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:-300.}}));
            }
            let labels=layout_app(&app,&mut tree,reduced);
            let cancel=by_label(&labels,"Отмена");assert!(r.contains(cancel.center()),"cancel not reachable after scroll: {cancel:?} in {r:?}");
            frame(&app,&mut tree,reduced,1.,"small-scrolled");
            let req=app.creation_draft.as_ref().unwrap().request;
            hit(&mut app,&mut tree,reduced,cancel.center(),|m|matches!(m,Message::CreationCancel(r) if *r==req));
            assert!(app.creation_draft.is_none());
        });
    }
    #[test]
    fn actual_inline_name_forms_do_not_reflow_and_bind_exact_target() {
        let d=tempfile::tempdir().unwrap();settings::with_test_file(d.path().join("settings.json"),||{
            let path=d.path().join("QA формы.nw");let db=ProjectDatabase::open(&path).unwrap();
            let a=db.create_page("Глава А",PageKind::Page,None).unwrap();let b=db.create_page("Глава Б",PageKind::Page,None).unwrap();
            let cat=db.create_category("QA Персонажи").unwrap();
            let object=db.create_world_object(cat,"QA персонаж").unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());
            let size=Size::new(1500.,800.);resize(&mut app,size);app.show_pages=true;app.show_world=true;
            send(&mut app,Message::CategorySelect(cat));let mut tree=Tree::new(app.main_view().as_widget());
            let base=layout_app(&app,&mut tree,size);let first=by_label(&base,"Глава А");let second=by_label(&base,"Глава Б");let world=by_label(&base,"QA персонаж");
            let right=second.center();let (_,m)=event(&app,&mut tree,size,right,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
            let m=m.into_iter().find(|m|matches!(m,Message::CtxOpen(CtxMenu::Page(id))if *id==b)).unwrap();send(&mut app,Message::PointerMoved{window_id:win,x:right.x,y:right.y});send(&mut app,m);
            let labels=layout_app(&app,&mut tree,size);let rename=by_label(&labels,"Переименовать");hit(&mut app,&mut tree,size,rename.center(),|m|matches!(m,Message::CtxAction(CtxAction::Page { action: PageCtxAction::Rename, .. },id) if *id==b));
            assert!(app.inline_name_open());let req=app.inline_name.as_ref().unwrap().request;
            let labels=layout_app(&app,&mut tree,size);assert_eq!(by_label(&labels,"Глава А"),first);assert_eq!(by_label(&labels,"QA персонаж"),world);
            send(&mut app,Message::InlineName(req,inline_forms::Action::Input("Не сохранять".into())));
            drag(&mut app,&mut tree,size,FloatKind::InlineName,Point::new(1499.,799.));
            let labels=layout_app(&app,&mut tree,size);let cancel=by_label(&labels,"Отмена");frame(&app,&mut tree,size,1.,"rename-page");
            hit(&mut app,&mut tree,size,cancel.center(),|m|matches!(m,Message::InlineName(r,inline_forms::Action::Cancel)if *r==req));
            assert_eq!(db.get_page(b).unwrap().unwrap().title,"Глава Б");
            send(&mut app,Message::CtxOpen(CtxMenu::Page(b)));let message=app.page_context_action(PageCtxAction::Rename,b).unwrap();send(&mut app,message);let req2=app.inline_name.as_ref().unwrap().request;
            send(&mut app,Message::InlineName(req,inline_forms::Action::Input("STALE".into())));assert_eq!(app.rename_text,"Глава Б");
            send(&mut app,Message::InlineName(req2,inline_forms::Action::Input("Глава новая".into())));
            let labels=layout_app(&app,&mut tree,size);let save=by_label(&labels,"Сохранить");hit(&mut app,&mut tree,size,save.center(),|m|matches!(m,Message::InlineName(r,inline_forms::Action::Accept)if *r==req2));
            assert_eq!(db.get_page(a).unwrap().unwrap().title,"Глава А");assert_eq!(db.get_page(b).unwrap().unwrap().title,"Глава новая");
            send(&mut app,Message::WorldAction(WorldAction::NewCategory));let req=app.inline_name.as_ref().unwrap().request;
            let labels=layout_app(&app,&mut tree,size);assert_eq!(by_label(&labels,"QA персонаж"),world);
            send(&mut app,Message::InlineName(req,inline_forms::Action::Input("QA Новая".into())));frame(&app,&mut tree,size,1.,"create-category");
            let labels=layout_app(&app,&mut tree,size);let create=by_label(&labels,"Создать");hit(&mut app,&mut tree,size,create.center(),|m|matches!(m,Message::InlineName(r,inline_forms::Action::Accept)if *r==req));
            let newcat=app.selected_category.unwrap();assert_ne!(newcat,cat);
            send(&mut app,Message::CtxOpen(CtxMenu::Category(newcat)));let scope=app.world_rename_scope();send(&mut app,Message::CtxAction(CtxAction::CategoryRename{scope},newcat));let req=app.inline_name.as_ref().unwrap().request;
            send(&mut app,Message::InlineName(req,inline_forms::Action::Input("QA Переименована".into())));frame(&app,&mut tree,size,1.,"rename-category");
            let labels=layout_app(&app,&mut tree,size);let save=by_label(&labels,"Сохранить");hit(&mut app,&mut tree,size,save.center(),|m|matches!(m,Message::InlineName(r,inline_forms::Action::Accept)if *r==req));
            assert!(db.list_categories().unwrap().iter().any(|c|c.id==newcat&&c.name=="QA Переименована"));
            send(&mut app,Message::WorldAction(WorldAction::NewObject));let req=app.inline_name.as_ref().unwrap().request;
            send(&mut app,Message::InlineName(req,inline_forms::Action::Input("QA Новый объект".into())));frame(&app,&mut tree,size,1.,"create-object");
            let labels=layout_app(&app,&mut tree,size);let create=by_label(&labels,"Создать");hit(&mut app,&mut tree,size,create.center(),|m|matches!(m,Message::InlineName(r,inline_forms::Action::Accept)if *r==req));
            assert!(app.object_window);assert_eq!(app.object_name,"QA Новый объект");assert_eq!(db.get_world_object(object).unwrap().unwrap().name,"QA персонаж");
            send(&mut app,Message::ObjectWindowClose);
            send(&mut app,Message::Tool(Tool::SetDark));
            send(&mut app,Message::TreeAction(TreeAction::NewSpace));send(&mut app,Message::Tool(Tool::AddNode));let card=app.graph_cards[0].id;
            let original=app.graph_cards[0].clone();let original_camera=(app.board_zoom,app.graph_offset);
            let _=layout_app(&app,&mut tree,size);let board_before=app.board_viewport.get();assert!(board_before.is_some());
            // The user removed the selected-card footer. Open the exact
            // contextual Rename on a real right press on the painted card,
            // not an update shortcut or removed bottom-bar button.
            let labels=layout_app(&app,&mut tree,size);
            assert!(!labels.iter().any(|(s,_)|s=="Переименовать"));
            fn collect(l:iced::advanced::Layout<'_>,size:Size,out:&mut Vec<Rectangle>){
                let b=l.bounds();if b.size()==size&&!out.contains(&b){out.push(b);}
                for child in l.children(){collect(child,size,out);}
            }
            let at={
                let el=app.main_view();tree.diff(el.as_widget());let r=software();
                let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let mut found=vec![];
                collect(iced::advanced::Layout::new(&n),board_before.unwrap(),&mut found);
                assert_eq!(found.len(),1,"actual board canvas {found:?}");let b=found[0];
                let c=app.graph_cards.iter().find(|c|c.id==card).unwrap();let s=card_size(c);
                let model=Point::new(c.x as f32+20.,c.y as f32+s.height*0.69);
                assert!(node_contains(c,model));
                let p=graph_model_to_screen(model,app.board_zoom,app.graph_offset);
                let at=Point::new(b.x+p.x,b.y+p.y);assert!(b.contains(at));at
            };
            let (status,out)=event(&app,&mut tree,size,at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
            assert_eq!(status,event::Status::Captured);
            let m=out.into_iter().find(|m|matches!(m,Message::BoardContextAt{menu:CtxMenu::BoardCard(id),..} if *id==card)).expect("actual card context");
            send(&mut app,m);
            assert_eq!(app.ctx,Some(CtxMenu::BoardCard(card)));
            let labels=layout_app(&app,&mut tree,size);let rename=by_label(&labels,"Переименовать");
            frame(&app,&mut tree,size,1.,"audit15-board-context-rename");
            hit(&mut app,&mut tree,size,rename.center(),|m|matches!(m,Message::BoardContextEdit{id,rename:true,..}if *id==card));
            assert!(app.board_rename_open());let labels=layout_app(&app,&mut tree,size);assert_eq!(app.board_viewport.get(),board_before);
            assert!(labels.iter().any(|(s,_)|s=="Переименовать карточку"));drag(&mut app,&mut tree,size,FloatKind::BoardRename,Point::new(1499.,799.));
            frame(&app,&mut tree,size,1.,"rename-board");let labels=layout_app(&app,&mut tree,size);let cancel=by_label(&labels,"Отмена");
            hit(&mut app,&mut tree,size,cancel.center(),|m|matches!(m,Message::BoardRename(_,inline_forms::Action::Cancel)));assert!(!app.board_rename_open());
            let _=layout_app(&app,&mut tree,size);assert_eq!(app.board_viewport.get(),board_before);
            assert_eq!(app.graph_cards[0],original);assert_eq!((app.board_zoom,app.graph_offset),original_camera);
            assert_eq!(db.list_board_cards(original.board_id).unwrap(),vec![original.clone()]);
            // Repeat via actual right-click and contextual menu. Obtain the
            // live request from the painted Done button, type the new title
            // into this request, then click Done and verify exact persisted ID.
            let (_,out)=event(&app,&mut tree,size,at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
            send(&mut app,out.into_iter().find(|m|matches!(m,Message::BoardContextAt{menu:CtxMenu::BoardCard(id),..} if *id==card)).unwrap());
            let labels=layout_app(&app,&mut tree,size);let rename=by_label(&labels,"Переименовать");
            hit(&mut app,&mut tree,size,rename.center(),|m|matches!(m,Message::BoardContextEdit{id,rename:true,..}if *id==card));
            let labels=layout_app(&app,&mut tree,size);let done=by_label(&labels,"Готово");
            let mut messages=vec![];
            for ev in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                messages.extend(event(&app,&mut tree,size,done.center(),Event::Mouse(ev)).1);
            }
            let request=messages.into_iter().find_map(|m|if let Message::BoardRename(r,inline_forms::Action::Accept)=m{Some(r)}else{None}).expect("actual live Done button");
            send(&mut app,Message::BoardRename(request,inline_forms::Action::Input("Сцена обновлена".into())));
            let labels=layout_app(&app,&mut tree,size);let done=by_label(&labels,"Готово");
            frame(&app,&mut tree,size,1.,"audit15-board-title-before-save");
            hit(&mut app,&mut tree,size,done.center(),|m|matches!(m,Message::BoardRename(r,inline_forms::Action::Accept)if *r==request));
            assert!(!app.board_rename_open());let mut expected=original;expected.title="Сцена обновлена".into();
            assert_eq!(app.graph_cards,vec![expected.clone()]);assert_eq!(db.list_board_cards(expected.board_id).unwrap(),vec![expected]);
            assert_eq!(db.get_page(a).unwrap().unwrap().title,"Глава А");
            assert_eq!(db.get_page(b).unwrap().unwrap().title,"Глава новая");
            assert_eq!(db.get_world_object(object).unwrap().unwrap().name,"QA персонаж");
            let _=layout_app(&app,&mut tree,size);assert_eq!(app.board_viewport.get(),board_before);
            assert_eq!((app.board_zoom,app.graph_offset),original_camera);
            frame(&app,&mut tree,size,1.,"audit15-board-title-after-save");
            let integrity:String=db.connection().query_row("PRAGMA integrity_check",[],|r|r.get(0)).unwrap();assert_eq!(integrity,"ok");
        });
    }

    #[test]
    fn name_form_stale_target_project_and_failed_save_preserve_exact_records() {
        let d=tempfile::tempdir().unwrap();settings::with_test_file(d.path().join("settings.json"),||{
            let pa=d.path().join("A.nw");let pb=d.path().join("B.nw");let a=ProjectDatabase::open(&pa).unwrap();let b=ProjectDatabase::open(&pb).unwrap();
            let ia=a.create_page("A",PageKind::Page,None).unwrap();let ib=b.create_page("B",PageKind::Page,None).unwrap();assert_eq!(ia,ib);
            let ca=a.create_category("Категория А").unwrap();let cb=b.create_category("Категория Б").unwrap();assert_eq!(ca,cb);
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(pa.clone());
            send(&mut app,Message::CtxOpen(CtxMenu::Page(ia)));let message=app.page_context_action(PageCtxAction::Rename,ia).unwrap();send(&mut app,message);let req=app.inline_name.as_ref().unwrap().request;
            send(&mut app,Message::InlineName(req,inline_forms::Action::Input("new".into())));
            a.connection().execute_batch("CREATE TRIGGER reject_name BEFORE UPDATE OF title ON pages BEGIN SELECT RAISE(ABORT,'QA reject'); END;").unwrap();
            send(&mut app,Message::InlineName(req,inline_forms::Action::Accept));assert!(app.inline_name_open());assert_eq!(app.rename_text,"new");assert_eq!(a.get_page(ia).unwrap().unwrap().title,"A");
            a.connection().execute_batch("DROP TRIGGER reject_name").unwrap();a.update_page(ia,&PagePatch{title:Some("external".into()),..Default::default()}).unwrap();
            send(&mut app,Message::InlineName(req,inline_forms::Action::Accept));assert!(app.inline_name_open());assert_eq!(app.rename_text,"new");assert_eq!(a.get_page(ia).unwrap().unwrap().title,"external");send(&mut app,Message::InlineName(req,inline_forms::Action::Cancel));
            send(&mut app,Message::CtxOpen(CtxMenu::Category(ca)));let scope=app.world_rename_scope();send(&mut app,Message::CtxAction(CtxAction::CategoryRename{scope},ca));let stale=app.inline_name.as_ref().unwrap().request;
            app.open_path(pb);assert!(!app.inline_name_open());send(&mut app,Message::CtxOpen(CtxMenu::Category(cb)));let scope=app.world_rename_scope();send(&mut app,Message::CtxAction(CtxAction::CategoryRename{scope},cb));let now=app.inline_name.as_ref().unwrap().request;
            send(&mut app,Message::InlineName(stale,inline_forms::Action::Input("bad".into())));send(&mut app,Message::InlineName(stale,inline_forms::Action::Accept));
            assert!(app.inline_name_open());assert_eq!(app.world_category_name,"Категория Б");
            send(&mut app,Message::InlineName(now,inline_forms::Action::Input("discard".into())));send(&mut app,Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None));
            assert!(!app.inline_name_open());assert!(b.list_categories().unwrap().iter().any(|c|c.id==cb&&c.name=="Категория Б"));
        });
    }

    #[test]
    fn actual_map_removal_and_shortcuts_floats_do_not_reflow_or_click_through(){
        let d=tempfile::tempdir().unwrap();settings::with_test_file(d.path().join("settings.json"),||{
            let path=d.path().join("QA карты.nw");let db=ProjectDatabase::open(&path).unwrap();db.create_page("Рукопись",PageKind::Page,None).unwrap();
            let mut model=MapData::default();let a=model.add_marker("Столица","location",100.,150.);let b=model.add_marker("Деревня","location",350.,150.);let c=model.add_marker("Башня","location",100.,350.);
            let route=model.add_connection(&a,&b,"Дорога").unwrap();let keep=model.add_connection(&b,&c,"Тропа").unwrap();
            let (file,suffix)=db.create_map_file_verified(None,Some(model.to_value())).unwrap();db.set_active_map(&suffix);
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);resize(&mut app,size);send(&mut app,Message::Tab(TabKind::Map));assert_eq!(app.active_map_file,Some(file));
            let mut tree=Tree::empty();let _=layout_app(&app,&mut tree,size);
            fn canvas_bounds(app:&App,tree:&mut Tree,size:Size)->Rectangle{
                let expected=app.map_viewport_size();
                // Responsive canvas has its own nested layout; infer actual
                // viewport origin from a real empty-space context hit.
                for at in [Point::new(700.,600.),Point::new(750.,450.),Point::new(600.,650.)]{
                    let(_,msgs)=event(app,tree,size,at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
                    if let Some((x,y,screen))=msgs.into_iter().find_map(|m|match m{Message::MapContextAt{menu:CtxMenu::MapEmpty{x,y},screen}=>Some((x,y,screen)),_=>None}){
                        return Rectangle::new(Point::new(screen.x-x as f32*app.map_zoom-app.map_offset.0,screen.y-y as f32*app.map_zoom-app.map_offset.1),expected);
                    }
                }
                panic!("actual empty canvas hit missing")
            }
            fn right_marker(app:&mut App,tree:&mut Tree,size:Size,id:&str)->Rectangle{
                let _=layout_app(app,tree,size);let bounds=canvas_bounds(app,tree,size);let marker=app.map.marker(id).unwrap();
                let at=Point::new(bounds.x+marker.x as f32*app.map_zoom+app.map_offset.0,bounds.y+marker.y as f32*app.map_zoom+app.map_offset.1-9.);
                let(_,msgs)=event(app,tree,size,at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
                send(app,msgs.into_iter().find(|m|matches!(m,Message::MapContextAt{menu:CtxMenu::MapMarker(target),..}if target==id)).expect("actual mapped marker"));bounds
            }
            let base=right_marker(&mut app,&mut tree,size,&a);let labels=layout_app(&app,&mut tree,size);let remove=by_label(&labels,"Удалить метку");let base=Rectangle::new(Point::new(base.x,base.y),app.map_viewport_size());
            hit(&mut app,&mut tree,size,remove.center(),|m|matches!(m,Message::MapRemovalPropose{removal:MapRemoval::Markers(ids),..}if ids==&[a.clone()]));
            let request=app.map_studio.removal_guard.as_ref().unwrap().request;let labels=layout_app(&app,&mut tree,size);assert_eq!(app.map_viewport_size(),base.size());
            assert!(labels.iter().any(|(s,_)|s.contains("Столица")));assert!(labels.iter().any(|(s,_)|s.contains("связанных маршрутов: 1")));
            frame(&app,&mut tree,size,1.,"map-marker-confirm");
            drag(&mut app,&mut tree,size,FloatKind::MapRemoval,Point::new(1499.,799.));
            let outside=Point::new(base.x+360.,base.y+140.);assert!(!measured(&app,size,FloatKind::MapRemoval).contains(outside));
            let(status,msgs)=event(&app,&mut tree,size,outside,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));assert_eq!(status,event::Status::Captured);assert!(msgs.iter().all(|m|matches!(m,Message::Noop)));for m in msgs{send(&mut app,m);}
            assert!(app.map_studio.confirm.is_some());let(status,msgs)=event(&app,&mut tree,size,outside,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));assert_eq!(status,event::Status::Captured);assert!(msgs.iter().all(|m|matches!(m,Message::MapRemovalCancel(r)if *r==request)));for m in msgs{send(&mut app,m);}
            assert!(app.map_studio.confirm.is_none());assert_eq!(app.map,model);assert_eq!(app.map_selected.as_deref(),Some(a.as_str()));assert_eq!(MapData::load(&db).unwrap(),model);
            // Old confirmation cannot affect a later real request.
            right_marker(&mut app,&mut tree,size,&a);let labels=layout_app(&app,&mut tree,size);let remove=by_label(&labels,"Удалить метку");hit(&mut app,&mut tree,size,remove.center(),|m|matches!(m,Message::MapRemovalPropose{..}));
            let next=app.map_studio.removal_guard.as_ref().unwrap().request;assert_ne!(request,next);send(&mut app,Message::MapRemovalAccept(request));assert_eq!(app.map,model);
            let labels=layout_app(&app,&mut tree,size);let accept=by_label(&labels,"Удалить");hit(&mut app,&mut tree,size,accept.center(),|m|matches!(m,Message::MapRemovalAccept(r)if *r==next));assert!(app.map.marker(&a).is_none()&&app.map.marker(&b).is_some()&&app.map.marker(&c).is_some());assert!(app.map.connection(&route).is_none()&&app.map.connection(&keep).is_some());
            let saved=MapData::load(&db).unwrap();assert_eq!(saved,app.map);
            // Help is a real menu action; footer and map canvas stay in place.
            let pref=app.status.clone();let _=layout_app(&app,&mut tree,size);let base=canvas_bounds(&app,&mut tree,size);
            let labels=layout_app(&app,&mut tree,size);let help=by_label(&labels,"Справка");hit(&mut app,&mut tree,size,help.center(),|m|matches!(m,Message::ToggleMenu(Menu::Help)));
            let labels=layout_app(&app,&mut tree,size);let keys=by_label(&labels,"Быстрые клавиши");hit(&mut app,&mut tree,size,keys.center(),|m|matches!(m,Message::MenuItem(Tool::Shortcuts)));
            assert!(app.shortcuts_open);assert_eq!(app.status,pref);let labels=layout_app(&app,&mut tree,size);assert_eq!(app.map_viewport_size(),base.size());
            for k in ["Ctrl+O","Ctrl+N","Ctrl+Shift+N","Ctrl+F","Ctrl+S","Ctrl+Z","Ctrl+Y"]{assert!(labels.iter().any(|(s,_)|s==k),"missing {k}");}
            frame(&app,&mut tree,size,1.,"shortcuts-open");drag(&mut app,&mut tree,size,FloatKind::Shortcuts,Point::new(1499.,799.));
            let labels=layout_app(&app,&mut tree,size);let close=by_label(&labels,"Закрыть");hit(&mut app,&mut tree,size,close.center(),|m|matches!(m,Message::ShortcutsClose));assert!(!app.shortcuts_open);assert_eq!(app.status,pref);assert_eq!(MapData::load(&db).unwrap(),saved);
        });
    }

    #[test]
    fn map_removal_guard_rejects_stale_context_scope_and_external_workspace(){
        let d=tempfile::tempdir().unwrap();settings::with_test_file(d.path().join("settings.json"),||{
            let path=d.path().join("QA old.nw");let other=d.path().join("QA other.nw");let db=ProjectDatabase::open(&path).unwrap();db.create_page("A",PageKind::Page,None).unwrap();
            let mut original=MapData::default();let a=original.add_marker("QA A","location",10.,20.);let b=original.add_marker("QA B","location",100.,20.);let route=original.add_connection(&a,&b,"QA R").unwrap();let (file,suffix)=db.create_map_file_verified(None,Some(original.to_value())).unwrap();db.set_active_map(&suffix);
            let other_db=ProjectDatabase::open(&other).unwrap();other_db.create_page("B",PageKind::Page,None).unwrap();let (other_file,other_suffix)=other_db.create_map_file_verified(None,Some(original.to_value())).unwrap();other_db.set_active_map(&other_suffix);assert_eq!(file,other_file);
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());send(&mut app,Message::Tab(TabKind::Map));
            let old_proposal=app.map_removal_message(MapRemoval::Route(route.clone()));send(&mut app,old_proposal.clone());let old_req=app.map_studio.removal_guard.as_ref().unwrap().request;
            app.open_path(other);send(&mut app,Message::Tab(TabKind::Map));send(&mut app,old_proposal);assert!(app.map_studio.confirm.is_none());
            app.propose_map_removal(MapRemoval::Route(route.clone()));let req=app.map_studio.removal_guard.as_ref().unwrap().request;assert_ne!(old_req,req);send(&mut app,Message::MapRemovalAccept(old_req));assert_eq!(app.map,original);
            app.map.connections[0]["title"]=json!("changed");send(&mut app,Message::MapRemovalAccept(req));assert!(app.map_studio.confirm.is_none());assert_eq!(MapData::load(&other_db).unwrap(),original);
            app.open_path(path);send(&mut app,Message::Tab(TabKind::Map));app.propose_map_removal(MapRemoval::Markers(vec![a.clone()]));let req=app.map_studio.removal_guard.as_ref().unwrap().request;
            let mut remote=original.clone();remote.markers[0].title="Внешнее имя".into();db.set_project_setting(&format!("{}{}",writer_world_core::map_model::SETTING_KEY,suffix),&remote.to_value()).unwrap();
            send(&mut app,Message::MapRemovalAccept(req));assert!(app.map_studio.confirm.is_none());assert_eq!(MapData::load(&db).unwrap(),remote);assert!(app.map.marker(&a).is_some());
        });
    }

}
