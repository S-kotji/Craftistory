//! Place a floating panel by its *actual* laid-out size rather than a guessed
//! title-bar height. The full dialog stays within the host's logical viewport.
use super::{FloatKind, Message};
use iced::advanced::{layout, renderer, widget::{self, Tree}, Clipboard, Layout, Shell, Widget};
use iced::{event, mouse, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Debug,Clone,Copy)]
pub(super) struct Metrics {
    pub rect: Rectangle,
    pub host: Size,
}

fn clamp_axis(pos:f32,host:f32,actual:f32)->f32 {
    if !pos.is_finite() { return 0.; }
    pos.clamp(0.,(host-actual).max(0.))
}

pub(super) fn place<'a>(
    child:Element<'a,Message>, kind:FloatKind, requested:(f32,f32),
    metrics:&'a RefCell<HashMap<FloatKind,Metrics>>, capture_picker_pointer:bool,
)->Element<'a,Message> {
    Element::new(BoundedFloat {child,kind,requested,metrics,capture_picker_pointer})
}

struct BoundedFloat<'a> {
    child:Element<'a,Message>,
    kind:FloatKind,
    requested:(f32,f32),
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
        let position=Point::new(clamp_axis(self.requested.0,host.width,size.width),
            clamp_axis(self.requested.1,host.height,size.height));
        self.metrics.borrow_mut().insert(self.kind,Metrics{rect:Rectangle::new(position,size),host});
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
    use iced::advanced::{layout,renderer,widget::Tree};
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
            assert_eq!(initial.width,330.);assert_eq!(initial.y,90.);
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
            let message=app.page_context_action(PageCtxAction::Rename,b).unwrap();send(&mut app,message);let req2=app.inline_name.as_ref().unwrap().request;
            send(&mut app,Message::InlineName(req,inline_forms::Action::Input("STALE".into())));assert_eq!(app.rename_text,"Глава Б");
            send(&mut app,Message::InlineName(req2,inline_forms::Action::Input("Глава новая".into())));
            let labels=layout_app(&app,&mut tree,size);let save=by_label(&labels,"Сохранить");hit(&mut app,&mut tree,size,save.center(),|m|matches!(m,Message::InlineName(r,inline_forms::Action::Accept)if *r==req2));
            assert_eq!(db.get_page(a).unwrap().unwrap().title,"Глава А");assert_eq!(db.get_page(b).unwrap().unwrap().title,"Глава новая");
            send(&mut app,Message::WorldAction(WorldAction::NewCategory));let req=app.inline_name.as_ref().unwrap().request;
            let labels=layout_app(&app,&mut tree,size);assert_eq!(by_label(&labels,"QA персонаж"),world);
            send(&mut app,Message::InlineName(req,inline_forms::Action::Input("QA Новая".into())));frame(&app,&mut tree,size,1.,"create-category");
            let labels=layout_app(&app,&mut tree,size);let create=by_label(&labels,"Создать");hit(&mut app,&mut tree,size,create.center(),|m|matches!(m,Message::InlineName(r,inline_forms::Action::Accept)if *r==req));
            let newcat=app.selected_category.unwrap();assert_ne!(newcat,cat);
            send(&mut app,Message::CtxAction(CtxAction::CategoryRename,newcat));let req=app.inline_name.as_ref().unwrap().request;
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
            let message=app.page_context_action(PageCtxAction::Rename,ia).unwrap();send(&mut app,message);let req=app.inline_name.as_ref().unwrap().request;
            send(&mut app,Message::InlineName(req,inline_forms::Action::Input("new".into())));
            a.connection().execute_batch("CREATE TRIGGER reject_name BEFORE UPDATE OF title ON pages BEGIN SELECT RAISE(ABORT,'QA reject'); END;").unwrap();
            send(&mut app,Message::InlineName(req,inline_forms::Action::Accept));assert!(app.inline_name_open());assert_eq!(app.rename_text,"new");assert_eq!(a.get_page(ia).unwrap().unwrap().title,"A");
            a.connection().execute_batch("DROP TRIGGER reject_name").unwrap();a.update_page(ia,&PagePatch{title:Some("external".into()),..Default::default()}).unwrap();
            send(&mut app,Message::InlineName(req,inline_forms::Action::Accept));assert!(!app.inline_name_open());assert_eq!(a.get_page(ia).unwrap().unwrap().title,"external");
            send(&mut app,Message::CtxAction(CtxAction::CategoryRename,ca));let stale=app.inline_name.as_ref().unwrap().request;
            app.open_path(pb);assert!(!app.inline_name_open());send(&mut app,Message::CtxAction(CtxAction::CategoryRename,cb));let now=app.inline_name.as_ref().unwrap().request;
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
