//! World catalogue: fixed portrait geometry and short input-safe mode transition.
use super::{board_cards::{clipped_label}, Message, Renderer, Theme, WORLD_TILE_W};
use iced::{advanced::{layout,renderer,widget::{self,tree,Tree},Clipboard,Layout,Renderer as _,Shell,Widget}, event,mouse,Element,Event,Length,Rectangle,Size,Vector};
use std::time::{Duration,Instant};

pub(super) const GALLERY_GAP: f32 = 8.0;
// Default Iced vertical scrollbar overlays the rightmost 10 logical pixels.
const SCROLL_GUTTER: f32 = 12.0;
// The previous actual 480px startup World pane displayed ~107px portraits.
pub(super) const THUMBNAIL_W:f32=107.0;
pub(super) const THUMBNAIL_H:f32=THUMBNAIL_W*1.36;
pub(super) const LIST_TILE_H:f32=THUMBNAIL_H+31.0;
pub(super) const CARD_TILE_H:f32=LIST_TILE_H;
const MAX_DISPLAY_CHARS:usize=512;

/// Craftistory's neutral image placeholder; the real photo occupies exactly
/// the same fixed preview bounds. No localized text or hitbox is added.
pub(super) fn image_placeholder(width:f32,height:f32)->Element<'static,Message>{
    let art=super::icon_sized(include_bytes!("../assets/icons/world-image-placeholder.svg"),width.min(height)*0.58);
    iced::widget::container(art).width(Length::Fixed(width)).height(Length::Fixed(height))
        .center_x(Length::Fixed(width)).center_y(Length::Fixed(height)).clip(true).into()
}


pub(super) fn content_width(column_width:f32)->f32{(column_width-SCROLL_GUTTER).max(0.0)}
pub(super) fn portrait_tile_width(preferred:bool,column_width:f32)->Option<f32>{
    (preferred && content_width(column_width)>=2.*WORLD_TILE_W+GALLERY_GAP).then_some(WORLD_TILE_W)
}
/// A single-card row uses the same right gutter as the two-tile gallery.
/// Keep its original minimum in very narrow/cropped detached viewports and
/// cap its maximum to the two gallery tiles, never changing portrait size.
pub(super) fn card_tile_width(column_width:f32)->f32{
    content_width(column_width).clamp(WORLD_TILE_W,2.*WORLD_TILE_W+GALLERY_GAP)
}


fn normalized_display_name(value:&str)->String{
    let mut out=String::new();let mut space=false;let mut chars=value.chars();
    for ch in chars.by_ref().take(MAX_DISPLAY_CHARS) {
        if ch.is_whitespace(){space=!out.is_empty();}
        else{if space{out.push(' ');space=false;}out.push(ch);}
    }
    if chars.next().is_some(){out.push('…');}
    out
}
pub(super) fn name_line(value:&str,width:f32,font_size:f32)->String{
    clipped_label(&normalized_display_name(value),width.max(0.),font_size,false)
}

/// Display identity is scoped to the entire current category, not the
/// filtered subset. Normalize the same whitespace/cap as the single-line
/// name renderer; no width shaping or persistent cache in this pass.
pub(super) fn duplicate_identity_ids(objects:&[super::WorldObject])->std::collections::HashSet<i64>{
    let mut seen=std::collections::HashMap::<String,i64>::new();
    let mut duplicates=std::collections::HashSet::new();
    for object in objects{
        if let Some(previous)=seen.insert(normalized_display_name(&object.name),object.id){
            duplicates.insert(previous);duplicates.insert(object.id);
        }
    }
    duplicates
}

pub(super) struct IdentityParts {pub name:String,pub badge:String,pub badge_size:f32,pub name_width:f32}
/// Keep the stable ID readable even on the minimum 132px tile. Most IDs
/// retain the normal size. A pathological long i64 ID may need a smaller
/// badge or the whole name row; the passive tooltip always has full ID/name.
pub(super) fn identity_parts(name:&str,id:i64,available:f32,font_size:f32)->IdentityParts{
    let badge=format!("[#{id}]");
    let mut badge_size=font_size;
    while super::board_cards::label_width(&badge,badge_size,false)>available && badge_size>8.{
        badge_size=(badge_size-0.5).max(8.);
    }
    let badge_width=super::board_cards::label_width(&badge,badge_size,false);
    let name_width=(available-badge_width-4.).max(0.);
    let shown=name_line(name,name_width,font_size);
    IdentityParts{name:shown,badge,badge_size,name_width}
}
pub(super) fn identity_tooltip(object:&super::WorldObject)->String{
    let mut result=format!("[#{}] {}",object.id,object.name);
    if !object.short_description.trim().is_empty(){
        let mut chars=object.short_description.chars();
        let short=chars.by_ref().take(120).collect::<String>();
        result.push('\n');result.push_str(&short);if chars.next().is_some(){result.push('…');}
    }
    result
}

const MOTION:Duration=Duration::from_millis(150);
#[derive(Default)]
struct TransitionState{
    mode:bool,
    start:Option<Instant>,
    pressed:bool,
    blocked:bool,
}
impl TransitionState{
    fn progress(&self,now:Instant)->f32{
        self.start.map_or(1.,|start|(now.saturating_duration_since(start).as_secs_f32()/MOTION.as_secs_f32()).clamp(0.,1.))
    }
    fn alpha(&self,now:Instant)->f32{
        let t=self.progress(now);
        // Brief soft reveal of the reflowed cards. No translated hitboxes:
        // a new gesture can start immediately at the visibly drawn card.
        0.22*(1.-t*t*(3.-2.*t))
    }
}
struct Transition<'a>{body:Element<'a,Message>,mode:bool}
pub(super) fn mode_transition(body:Element<'_,Message>,mode:bool)->Element<'_,Message>{
    Element::new(Transition{body,mode})
}
impl Widget<Message,Theme,Renderer> for Transition<'_>{
    fn tag(&self)->tree::Tag{tree::Tag::of::<TransitionState>()}
    fn state(&self)->tree::State{tree::State::new(TransitionState{mode:self.mode,..Default::default()})}
    fn children(&self)->Vec<Tree>{vec![Tree::new(&self.body)]}
    fn diff(&self,t:&mut Tree){
        let s=t.state.downcast_mut::<TransitionState>();
        if s.mode!=self.mode{
            s.mode=self.mode;s.start=Some(Instant::now());
            // Any old button press must not select a different object after reflow.
            s.blocked|=s.pressed;s.pressed=false;
            t.children[0]=Tree::new(&self.body);
        }else{t.children[0].diff(&self.body);}
    }
    fn size(&self)->Size<Length>{self.body.as_widget().size()}
    fn size_hint(&self)->Size<Length>{self.body.as_widget().size_hint()}
    fn layout(&self,t:&mut Tree,r:&Renderer,l:&layout::Limits)->layout::Node{self.body.as_widget().layout(&mut t.children[0],r,l)}
    fn operate(&self,t:&mut Tree,l:Layout<'_>,r:&Renderer,o:&mut dyn widget::Operation){self.body.as_widget().operate(&mut t.children[0],l,r,o);}
    fn draw(&self,t:&Tree,r:&mut Renderer,theme:&Theme,style:&renderer::Style,l:Layout<'_>,cursor:mouse::Cursor,v:&Rectangle){
        self.body.as_widget().draw(&t.children[0],r,theme,style,l,cursor,v);
        let alpha=t.state.downcast_ref::<TransitionState>().alpha(Instant::now());
        if alpha>0. {
            if let Some(clip)=l.bounds().intersection(v){
                let color=iced::Color{a:alpha,..super::pal_panel()};
                r.with_layer(clip,|r| r.fill_quad(renderer::Quad{bounds:clip,..Default::default()},iced::Background::Color(color)));
            }
        }
    }
    fn on_event(&mut self,t:&mut Tree,e:Event,l:Layout<'_>,cursor:mouse::Cursor,r:&Renderer,c:&mut dyn Clipboard,shell:&mut Shell<'_,Message>,v:&Rectangle)->event::Status{
        let s=t.state.downcast_mut::<TransitionState>();let active=s.progress(Instant::now())<1.;
        if active{shell.request_redraw(iced::window::RedrawRequest::NextFrame);}else{s.start=None;}
        let over=l.bounds().intersection(v).is_some_and(|b|cursor.is_over(b));
        match &e{
            Event::Window(iced::window::Event::Unfocused)|Event::Mouse(mouse::Event::CursorLeft)=>{
                s.blocked=false;s.pressed=false;
            }
            Event::Mouse(mouse::Event::ButtonPressed(_)) if over=>{
                // A fresh physical press is a new transaction, even during
                // the visual reveal. Clear a stale cancelled gesture.
                s.blocked=false;s.pressed=true;
            }
            Event::Mouse(mouse::Event::ButtonReleased(_))=>{
                s.pressed=false;
                if std::mem::take(&mut s.blocked){return event::Status::Captured;}
            }
            Event::Touch(iced::touch::Event::FingerPressed{position,..}) if l.bounds().intersection(v).is_some_and(|b|b.contains(*position))=>{
                // A fresh physical press is a new transaction, even during
                // the visual reveal. Clear a stale cancelled gesture.
                s.blocked=false;s.pressed=true;
            }
            Event::Touch(iced::touch::Event::FingerLifted{..}|iced::touch::Event::FingerLost{..})=>{
                s.pressed=false;if std::mem::take(&mut s.blocked){return event::Status::Captured;}
            }
            _=>{}
        }
        // Paint-only reveal leaves the actual hitbox and global DnD origin
        // identical throughout, including right click, scrolling and touch.
        self.body.as_widget_mut().on_event(&mut t.children[0],e,l,cursor,r,c,shell,v)
    }
    fn mouse_interaction(&self,t:&Tree,l:Layout<'_>,cursor:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{
        self.body.as_widget().mouse_interaction(&t.children[0],l,cursor,v,r)
    }
    fn overlay<'b>(&'b mut self,t:&'b mut Tree,l:Layout<'_>,r:&Renderer,translation:Vector)->Option<iced::advanced::overlay::Element<'b,Message,Theme,Renderer>>{
        self.body.as_widget_mut().overlay(&mut t.children[0],l,r,translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{App, CtxMenu, WorldObject};
    use iced::{advanced::widget::operation::Scrollable, Point};
    #[test]
    fn exact_two_columns_threshold_and_fixed_card_geometry() {
        let threshold=SCROLL_GUTTER+2.*WORLD_TILE_W+GALLERY_GAP;
        assert!(portrait_tile_width(true,threshold-0.01).is_none());
        for width in [threshold,threshold+1.,500.,1000.]{assert_eq!(portrait_tile_width(true,width),Some(WORLD_TILE_W));}
        assert!(portrait_tile_width(false,1000.).is_none());
        assert_eq!(LIST_TILE_H,CARD_TILE_H);
        assert!(THUMBNAIL_W+8.<=WORLD_TILE_W);
        let long="Персонаж с очень длинным названием".repeat(10);
        let name=name_line(&long,WORLD_TILE_W-8.,crate::FONT_SMALL);
        assert!(name.ends_with('…'));
        assert!(crate::board_cards::label_width(&name,crate::FONT_SMALL,false)<=WORLD_TILE_W-8.+0.01);
    }

    #[test]
    fn actual_duplicate_badges_fit_minimum_tile_and_keep_full_i64_identity(){
        use crate::i18n::Locale;
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let (mut app,_)=App::new();app.world_list_view=true;
        let ids=[i64::MAX-1,i64::MAX];
        app.objects=ids.into_iter().map(|id|WorldObject{id,name:"長い同じ ｶﾀｶﾅ authored title".repeat(4),..Default::default()}).collect();
        assert_eq!(duplicate_identity_ids(&app.objects).len(),2);
        // Only whitespace-normalized duplicates get badges. No global
        // IDs for ordinary objects, and filtered views use original set.
        let mut sample=app.objects.clone();sample.push(WorldObject{id:1,name:"Unique QA".into(),..Default::default()});
        assert!(!duplicate_identity_ids(&sample).contains(&1));
        for locale in Locale::ALL{
            app.settings.language=locale;
            let size=Size::new(480.,800.);let viewport=Rectangle::with_size(size);
            crate::i18n_catalog::with_locale(locale,||{
                for id in ids{
                    let parts=identity_parts(&app.objects[0].name,id,WORLD_TILE_W-8.,crate::FONT_SMALL);
                    assert_eq!(parts.badge,format!("[#{id}]"));
                    assert!(crate::board_cards::label_width(&parts.badge,parts.badge_size,false)<=WORLD_TILE_W-8.+0.01);
                    assert!(crate::board_cards::label_width(&parts.name,crate::FONT_SMALL,false)<=parts.name_width+0.01);
                }
                let mut panel=app.world_panel_inner(false);let mut tree=Tree::new(panel.as_widget());
                let mut renderer=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                let node=panel.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(size,size));let mut op=ObjectViewport(None);panel.as_widget().operate(&mut tree,Layout::new(&node),&renderer,&mut op);
                let bounds=op.0.unwrap();assert!(portrait_tile_width(true,bounds.width).is_some());
                let theme=app.theme();let palette=theme.extended_palette();panel.as_widget().draw(&tree,&mut renderer,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
                let Renderer::Secondary(mut skia)=renderer else{panic!()};let mut found=std::collections::HashSet::new();
                for layer in skia.layers(){for item in &layer.text{for entry in item.as_slice(){
                    let RenderedText::Paragraph{paragraph,..}=entry else{continue;};let Some(p)=paragraph.upgrade()else{continue;};
                    let value=p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n");
                    if !ids.iter().any(|id|value==format!("[#{id}]")){continue;}
                    let r=entry.visible_bounds().expect("visible exact full badge")*item.transformation();
                    assert!(r.x>=bounds.x&&r.x+r.width<=bounds.x+bounds.width&&r.y>=bounds.y&&r.y+r.height<=bounds.y+bounds.height);
                    let glyphs=p.buffer().layout_runs().flat_map(|run|run.glyphs.iter()).collect::<Vec<_>>();
                    assert!(!glyphs.is_empty());assert_eq!(glyphs.iter().filter(|g|g.glyph_id==0).count(),0);
                    found.insert(value);
                }}}
                assert_eq!(found.len(),2,"actual full stable badge strings fit {locale:?}");
            });
        }
    }

    #[test]
    fn transition_duration_and_continuity() {
        let now=Instant::now();
        let state=TransitionState{mode:true,start:Some(now),..Default::default()};
        assert!((state.alpha(now)-0.22).abs()<0.001);
        assert!((state.alpha(now+MOTION/2)-0.11).abs()<0.001);
        assert_eq!(state.alpha(now+MOTION),0.);
    }
    struct ObjectViewport(Option<Rectangle>);
    impl widget::Operation for ObjectViewport {
        fn container(&mut self, _: Option<&widget::Id>, _: Rectangle, children: &mut dyn FnMut(&mut dyn widget::Operation)) {
            children(self);
        }
        fn scrollable(&mut self, _: &mut dyn Scrollable, _: Option<&widget::Id>, bounds: Rectangle, _: Rectangle, _: iced::Vector) {
            if bounds.x > 160.0 {
                assert!(self.0.is_none(), "multiple object scrollables");
                self.0 = Some(bounds);
            }
        }
    }

    #[test]
    fn actual_world_panel_switches_at_real_width_and_keeps_object_events() {
        let (mut app, _) = App::new();
        app.world_list_view = true;
        app.settings.world_gallery = true;
        let items: Vec<_> = (1..=4).map(|id| WorldObject {
            id, name: format!("Персонаж с длинным именем {id}"),
            short_description: "Длинное описание персонажа. ".repeat(100),
            extra_json: r#"{"organizations":"Организация с длинным названием"}"#.into(),
            ..Default::default()
        }).collect();
        app.objects = items.clone();
        let renderer: Renderer = Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT, iced::Pixels(12.)));
        for (width, expected_list) in [(360.,false),(476.,false),(477.,true),(478.,true),(480.,true),(720.,true),(360.,false),(720.,true)] {
            let size = Size::new(width, 800.);
            let mut panel = app.world_panel_inner(false);
            let mut tree = Tree::new(panel.as_widget());
            let node = panel.as_widget().layout(&mut tree, &renderer, &layout::Limits::new(size,size));
            let mut op = ObjectViewport(None);
            panel.as_widget().operate(&mut tree, Layout::new(&node), &renderer, &mut op);
            let bounds = op.0.expect("real World object viewport");
            assert_eq!(portrait_tile_width(true, bounds.width).is_some(), expected_list, "width {width}, actual {bounds:?}");
            let second = if expected_list {
                Point::new(bounds.x + portrait_tile_width(true,bounds.width).unwrap() + GALLERY_GAP + 12., bounds.y + 18.)
            } else {
                Point::new(bounds.x+12., bounds.y + CARD_TILE_H + 6. + 18.)
            };
            for (id,pos) in [(1,Point::new(bounds.x+12., bounds.y+18.)), (2,second)] {
                let mut messages=Vec::new();
                let mut clipboard=iced::advanced::clipboard::Null;
                let mut shell=Shell::new(&mut messages);
                let mut dispatch = |event| panel.as_widget_mut().on_event(
                    &mut tree, Event::Mouse(event), Layout::new(&node), mouse::Cursor::Available(pos),
                    &renderer, &mut clipboard, &mut shell, &Rectangle::with_size(size));
                dispatch(mouse::Event::CursorMoved{position:pos});
                dispatch(mouse::Event::ButtonPressed(mouse::Button::Left));
                dispatch(mouse::Event::ButtonReleased(mouse::Button::Left));
                dispatch(mouse::Event::ButtonPressed(mouse::Button::Right));
                drop(dispatch);
                drop(shell);
                assert!(messages.iter().any(|message| matches!(message, Message::ObjectSelect(found) if *found == id)), "missing select at {width}/{id}: {messages:?}");
                assert!(messages.iter().any(|message| matches!(message, Message::WorldDragStart{object_id,epoch,..} if *object_id==id && *epoch==app.image_project_epoch)), "missing actual drag start at {width}/{id}: {messages:?}");
                assert!(messages.iter().any(|message| matches!(message, Message::CtxOpen(CtxMenu::Object(found)) if *found==id)), "missing object context at {width}/{id}: {messages:?}");
            }
            // Exercise a real frame, not just synthetic widths.
            let mut renderer = Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT, iced::Pixels(12.)));
            panel.as_widget().draw(&tree,&mut renderer,&Theme::Light,&iced::advanced::renderer::Style::default(),Layout::new(&node),mouse::Cursor::Unavailable,&Rectangle::with_size(size));
        }
        assert!(app.world_list_view && app.settings.world_gallery);
        assert_eq!(app.objects, items);
        app.world_list_view=false;
        app.settings.world_gallery=false;
        let size=Size::new(720.,800.);
        let mut panel=app.world_panel_inner(false);let mut tree=Tree::new(panel.as_widget());
        let node=panel.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(size,size));
        let mut op=ObjectViewport(None);panel.as_widget().operate(&mut tree,Layout::new(&node),&renderer,&mut op);
        let bounds=op.0.unwrap();let pos=Point::new(bounds.x+12.,bounds.y+CARD_TILE_H+6.+18.);
        let mut messages=Vec::new();let mut clipboard=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
        for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)] {
            panel.as_widget_mut().on_event(&mut tree,Event::Mouse(event),Layout::new(&node),mouse::Cursor::Available(pos),&renderer,&mut clipboard,&mut shell,&Rectangle::with_size(size));
        }
        drop(shell);assert!(messages.iter().any(|message| matches!(message,Message::ObjectSelect(2))), "explicit horizontal mode changed");
    }
    #[test]
    fn actual_fixed_portraits_dpr_and_visible_name() {
        let (mut app,_)=App::new();app.world_list_view=true;
        let original:Vec<_>=(1..=4).map(|id|WorldObject{id,name:format!("Объект {id}"),short_description:"НЕ ПОКАЗЫВАТЬ ОПИСАНИЕ".into(),..Default::default()}).collect();
        app.objects=original.clone();
        let pixels=[73u8,181,99,255].repeat(100*136);
        for id in 1..=4 {app.object_images.insert(id,crate::ImageHandle::from_rgba(100,136,pixels.clone()));}
        let mut previous:Option<Tree>=None;
        for (width,expected_list) in [(480.,true),(478.,true),(476.,false),(420.,false),(360.,false),(476.,false),(478.,true),(480.,true)]{
            let size=Size::new(width,900.);let viewport=Rectangle::with_size(size);
            let mut element=app.world_panel_inner(false);
            let mut tree=previous.take().unwrap_or_else(||Tree::new(element.as_widget()));
            tree.diff(element.as_widget());
            let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let node=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
            let mut op=ObjectViewport(None);element.as_widget().operate(&mut tree,Layout::new(&node),&r,&mut op);
            let bounds=op.0.unwrap();
            assert_eq!(portrait_tile_width(true,bounds.width).is_some(),expected_list,"panel {width}, viewport {bounds:?}");
            // Allow the short transition to settle; no synthetic edit to App state.
            std::thread::sleep(MOTION+Duration::from_millis(5));
            let theme=app.theme();let palette=theme.extended_palette();
            element.as_widget().draw(&tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
            let Renderer::Secondary(ref mut skia)=r else{panic!()};
            use iced_tiny_skia::graphics::{Image as GraphicImage,text::Text as RenderedText};
            let mut image_bounds=Vec::new();let mut labels=Vec::new();
            for layer in skia.layers(){
                for image in &layer.images {if let GraphicImage::Raster(_,rect)=image{image_bounds.push(*rect);}}
                for items in &layer.text{for text in items.as_slice(){
                    match text {
                        RenderedText::Paragraph{paragraph,..}=>if let Some(p)=paragraph.upgrade(){if let Some(rect)=text.visible_bounds(){labels.push((p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n"),rect*items.transformation()));}},
                        RenderedText::Cached{content,..}=>if let Some(rect)=text.visible_bounds(){labels.push((content.clone(),rect*items.transformation()));},
                        _=>{}
                    }
                }}
            }
            image_bounds.sort_by(|a,b|a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
            assert!(image_bounds.len()>=2,"{image_bounds:?}");
            for b in &image_bounds{assert!((b.width-THUMBNAIL_W).abs()<0.5 && (b.height-THUMBNAIL_H).abs()<0.5,"image resized: {b:?}");}
            let b0=image_bounds[0];let b1=image_bounds[1];
            assert_eq!((b0.y-b1.y).abs()<0.1,expected_list);
            let label=labels.iter().find(|(t,_)|t=="Объект 1").expect("visible object name").1;
            assert_eq!(label.y<b0.y,!expected_list,"name must be above in card mode, below in list mode");
            assert!(!labels.iter().any(|(t,_)|t.contains("НЕ ПОКАЗЫВАТЬ")));
            for dpi in [1.0,1.25,1.5,2.0]{
                let(w,h)=((width*dpi)as u32,(900.*dpi)as u32);
                let mut pic=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
                let vp=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),dpi as f64);
                skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&vp,&[viewport],palette.background.base.color,&[]);
                // The native software buffer is BGRA, not PNG RGBA. Native
                // compositor extracts 0xAARRGGBB; use the same channel order.
                for pixel in pic.data_mut().chunks_exact_mut(4){pixel.swap(0,2);}
                let rgb=[73u8,181,99,255];
                let cy=(b0.center_y()*dpi) as u32;let cx=(b0.center_x()*dpi) as u32;
                let sample=|x:u32,y:u32| -> &[u8] {let i=((y*w+x)*4)as usize;&pic.data()[i..i+4]};
                assert_eq!(sample(cx,cy),rgb);
                let mut left=cx;while left>0&&sample(left-1,cy)==rgb{left-=1;}
                let mut right=cx;while right+1<w&&sample(right+1,cy)==rgb{right+=1;}
                let mut top=cy;while top>0&&sample(cx,top-1)==rgb{top-=1;}
                let mut bottom=cy;while bottom+1<h&&sample(cx,bottom+1)==rgb{bottom+=1;}
                assert!(((right-left+1)as f32-THUMBNAIL_W*dpi).abs()<=3.,"pixel photo width at {dpi}");
                assert!(((bottom-top+1)as f32-THUMBNAIL_H*dpi).abs()<=3.,"pixel photo height at {dpi}");
                if let Some(dir)=std::env::var_os("WW_WORLD_FIXED_FRAMES"){
                    pic.save_png(std::path::PathBuf::from(dir).join(format!("{width}-{}-dpi{:03}.png",if expected_list{"list"}else{"card"},(dpi*100.)as u32))).unwrap();
                }
            }
            previous=Some(tree);
        }
        assert_eq!(app.objects,original);
        assert!(app.world_list_view);
    }
    #[test]
    fn actual_world_card_right_gutter_matches_gallery_without_resizing_portraits(){
        let (mut app,_)=App::new();
        app.objects=(1..=4).map(|id|WorldObject{id,name:format!("Объект {id}"),..Default::default()}).collect();
        let pixels=[73u8,181,99,255].repeat(100*136);
        for id in 1..=4{app.object_images.insert(id,crate::ImageHandle::from_rgba(100,136,pixels.clone()));}
        let unchanged=app.objects.clone();let mut misses=Vec::new();
        for dark in [true,false]{
            let _=app.update(Message::Tool(if dark{crate::Tool::SetDark}else{crate::Tool::SetLight}));
            let mut previous:Option<Tree>=None;
            let mut observed=Vec::new();
            // Deliberate one-column choice at the same width as the gallery,
            // narrow responsive fallback, and widen/narrow round trips.
            for (step,width,prefer_gallery,expected_gallery) in [
                (0,360.,false,false),(1,420.,false,false),(2,480.,false,false),
                (3,480.,true,true),(4,360.,true,false),(5,477.,true,true),
                (6,720.,true,true),(7,720.,false,false),(8,360.,false,false),
            ]{
                app.world_list_view=prefer_gallery;
                let size=Size::new(width,900.);let viewport=Rectangle::with_size(size);
                let mut el=app.world_panel_inner(false);
                let mut tree=previous.take().unwrap_or_else(||Tree::new(el.as_widget()));tree.diff(el.as_widget());
                let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                let node=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
                let mut op=ObjectViewport(None);el.as_widget().operate(&mut tree,Layout::new(&node),&r,&mut op);
                let bounds=op.0.expect("actual objects viewport");
                assert_eq!(portrait_tile_width(prefer_gallery,bounds.width).is_some(),expected_gallery);
                std::thread::sleep(MOTION+Duration::from_millis(5));
                let theme=app.theme();let palette=theme.extended_palette();
                el.as_widget().draw(&tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
                let Renderer::Secondary(skia)=&mut r else{panic!()};
                use iced_tiny_skia::graphics::{Image as GraphicImage,text::Text as RenderedText};
                let mut cards:Vec<_>=skia.layers().iter().flat_map(|l|&l.quads).filter_map(|(q,_)|
                    ((q.bounds.height-CARD_TILE_H).abs()<0.5 && q.bounds.x>=bounds.x-0.1 && q.bounds.y>=bounds.y-0.1).then_some(q.bounds)).collect();
                cards.sort_by(|a,b|a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
                assert!(cards.len()>=2,"actual card frame quads {cards:?}");
                let first=cards[0];let second=cards[1];
                assert!((first.x-bounds.x).abs()<0.5,"left edge moved: {first:?}, {bounds:?}");
                assert_eq!((first.y-second.y).abs()<0.1,expected_gallery);
                let actual_right=if expected_gallery{second.x+second.width}else{first.x+first.width};
                let expected_extent=if expected_gallery{2.*WORLD_TILE_W+GALLERY_GAP}else{(bounds.width-SCROLL_GUTTER).clamp(WORLD_TILE_W,2.*WORLD_TILE_W+GALLERY_GAP)};
                let expected_right=bounds.x+expected_extent;
                observed.push((step,actual_right,bounds.x+bounds.width-actual_right));
                if (actual_right-expected_right).abs()>0.5{
                    misses.push((dark,step,width,actual_right,expected_right));
                }
                let mut images=Vec::new();let mut labels=Vec::new();
                for layer in skia.layers(){
                    for img in &layer.images{if let GraphicImage::Raster(_,rect)=img{images.push(*rect);}}
                    for items in &layer.text{for t in items.as_slice(){
                        let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                        if let(Some(name),Some(rect))=(name,t.visible_bounds()){labels.push((name,rect*items.transformation()));}
                    }}
                }
                images.sort_by(|a,b|a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
                assert!(images.len()>=2);
                for rect in &images{assert!((rect.width-THUMBNAIL_W).abs()<0.5&&(rect.height-THUMBNAIL_H).abs()<0.5,"portrait resized {rect:?}");}
                let name=labels.iter().find(|(t,_)|t=="Объект 1").unwrap().1;
                assert_eq!(name.y<images[0].y,!expected_gallery);
                assert!((images[0].center_x()-first.center_x()).abs()<0.5,"portrait no longer centered");
                eprintln!("dark={dark} step={step} panel={width} gallery={expected_gallery} viewport={bounds:?} frame={first:?} right_gap={} photo={:?}",bounds.x+bounds.width-actual_right,images[0]);
                if let Some(dir)=std::env::var_os("WW_WORLD_SPACING_FRAMES"){
                    let(w,h)=(width as u32,900u32);let mut pic=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
                    let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
                    skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
                    for pixel in pic.data_mut().chunks_exact_mut(4){pixel.swap(0,2);}
                    pic.save_png(std::path::PathBuf::from(dir).join(format!("{}-{step}-{width}-{}.png",if dark{"dark"}else{"light"},if expected_gallery{"list"}else{"card"}))).unwrap();
                }
                // Right-hand frame whitespace belongs to the card, not the
                // blank backdrop; never let a newly widened row become dead.
                let hit=Point::new(expected_right-3.,first.y+18.);
                let expected_id=if expected_gallery{2}else{1};
                let mut messages=vec![];let mut clipboard=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
                for event in [mouse::Event::CursorMoved{position:hit},mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    el.as_widget_mut().on_event(&mut tree,Event::Mouse(event),Layout::new(&node),mouse::Cursor::Available(hit),&r,&mut clipboard,&mut shell,&viewport);
                }
                drop(shell);
                if !messages.iter().any(|m|matches!(m,Message::ObjectSelect(id)if *id==expected_id)){misses.push((dark,step,width,actual_right,expected_right));}
                previous=Some(tree);
            }
            // Compare actual rendered right edges, not just computed widths.
            // A narrow gallery is deliberately unavailable, so its card gap
            // matches the real gallery measured exactly at its 477px threshold.
            let measurement=|step|observed.iter().find(|(i,_,_)|*i==step).copied().unwrap();
            let minimum_list=measurement(5).2;
            for step in [0,1,4,8]{
                let got=measurement(step).2;
                if (got-minimum_list).abs()>0.5{misses.push((dark,step,0.,got,minimum_list));}
            }
            for (card,list) in [(2,3),(7,6)]{
                let got=measurement(card).1;let wanted=measurement(list).1;
                if (got-wanted).abs()>0.5{misses.push((dark,card,0.,got,wanted));}
            }
        }
        assert_eq!(app.objects,unchanged);
        assert!(misses.is_empty(),"World card right edge or hit area differs from like-width gallery gutter: {misses:?}");
    }
    #[test]
    fn mode_switch_resets_old_press_and_blocks_phantom_click() {
        // Widget-local state carries through same responsive tree and ignores
        // a gesture begun on old geometry, even after 150ms has elapsed.
        use iced::widget::{button,text};
        let child=|id|button(text("объект")).width(Length::Fixed(132.)).height(Length::Fixed(160.)).on_press(Message::ObjectSelect(id)).into();
        let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let mut a=mode_transition(child(1),true);let mut tree=Tree::new(a.as_widget());
        let size=Size::new(132.,160.);let v=Rectangle::with_size(size);
        let cursor=mouse::Cursor::Available(Point::new(20.,20.));
        let send=|e:Event,widget:&mut Element<'_,Message>,tree:&mut Tree|{
            let n=widget.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
            let mut messages=vec![];let mut clipboard=iced::advanced::clipboard::Null;
            let mut shell=Shell::new(&mut messages);
            widget.as_widget_mut().on_event(tree,e,Layout::new(&n),cursor,&r,&mut clipboard,&mut shell,&v);
            drop(shell);messages
        };
        assert!(send(Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),&mut a,&mut tree).is_empty());
        let mut b=mode_transition(child(2),false);tree.diff(b.as_widget());
        assert!(tree.state.downcast_ref::<TransitionState>().blocked);
        assert!(tree.state.downcast_ref::<TransitionState>().progress(Instant::now())<1.);
        assert!(send(Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),&mut b,&mut tree).is_empty());
        assert!(send(Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),&mut b,&mut tree).is_empty());
        assert!(send(Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),&mut b,&mut tree).iter().any(|m|matches!(m,Message::ObjectSelect(2))));
    }
    #[test]
    fn startup_docked_world_max_is_enforced_by_real_resize_messages() {
        use crate::{PaneKind,WORLD_START_W,WORLD_MIN_W,MAIN_WINDOW_MIN_W};
        use iced::widget::pane_grid;
        let (mut app,_)=App::new();app.show_pages=true;app.show_world=true;
        let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
        let _=app.update(Message::WindowResized(win,1920.,1080.));
        assert!((app.pane_width(PaneKind::World).unwrap()-WORLD_START_W).abs()<1.0);
        fn ids(n:&pane_grid::Node,out:&mut Vec<pane_grid::Split>){if let pane_grid::Node::Split{id,a,b,..}=n{out.push(*id);ids(a,out);ids(b,out);}}
        for width in [1920.,MAIN_WINDOW_MIN_W,1920.]{
            let _=app.update(Message::WindowResized(win,width,800.));
            let mut splits=vec![];ids(app.panes.layout(),&mut splits);
            for split in splits{for ratio in [0.01,0.99,0.01,0.99]{
                let _=app.update(Message::PaneResized(pane_grid::ResizeEvent{split,ratio}));
                let actual=app.pane_width(PaneKind::World).unwrap();
                assert!(actual>=WORLD_MIN_W-1.&&actual<=WORLD_START_W+1.,"width {width}, actual {actual}");
            }}
        }
    }

    #[test]
    fn actual_mode_buttons_restore_docked_width_and_preference() {
        use crate::{PaneKind,PageKind,ProjectDatabase,WORLD_START_W,WORLD_MIN_W,MAIN_WINDOW_MIN_W,ICON_VIEW_GRID,ICON_VIEW_LIST};
        use iced_tiny_skia::graphics::Image as GraphicImage;
        let temp=tempfile::tempdir().unwrap();
        let path=temp.path().join("view-buttons.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        db.create_page("Глава",PageKind::Page,None).unwrap();
        db.create_category(&"Длинное название категории ".repeat(20)).unwrap();
        drop(db);
        crate::settings::with_test_file(temp.path().join("settings.json"),||{
            let(mut app,_)=App::new();app.show_pages=true;app.show_world=true;
            let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
            app.settings.recent=vec![path.to_string_lossy().to_string()];let _=app.update(Message::OpenRecent(path.to_path_buf()));
            let size=Size::new(1920.,900.);let _=app.update(Message::WindowResized(win,size.width,size.height));
            let mut initial=app.main_view();let mut tree=Tree::new(initial.as_widget());drop(initial);
            fn click(app:&mut App,tree:&mut Tree,size:Size,list:bool) {
                let mut el=app.main_view();tree.diff(el.as_widget());
                let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                let n=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let vp=Rectangle::with_size(size);
                let theme=app.theme();let palette=theme.extended_palette();
                el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&n),mouse::Cursor::Unavailable,&vp);
                let Renderer::Secondary(ref mut skia)=r else{panic!()};
                let bytes=if list{ICON_VIEW_GRID}else{ICON_VIEW_LIST};
                let handles=[crate::toolbar_icon_handle(bytes,false,crate::is_dark()).id(),crate::toolbar_icon_handle(bytes,true,crate::is_dark()).id()];
                let bounds=skia.layers().iter().flat_map(|l|&l.images).find_map(|image|
                    match image{GraphicImage::Vector(svg,b) if handles.contains(&svg.handle.id())&&b.x>size.width/2.=>Some(*b),_=>None})
                    .expect("actual World mode button icon");
                let p=bounds.center();let mut messages=vec![];let mut clipboard=iced::advanced::clipboard::Null;
                let mut shell=Shell::new(&mut messages);
                for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    el.as_widget_mut().on_event(tree,Event::Mouse(e),Layout::new(&n),mouse::Cursor::Available(p),&r,&mut clipboard,&mut shell,&vp);
                }
                drop(shell);drop(el);
                let m=messages.into_iter().find(|m|matches!(m,Message::SetWorldView(value) if *value==list)).expect("mode button emitted");
                let _=app.update(m);
            }
            // Full-width, compact fallback and round-trip persistence through
            // the actual widget's divider press/move/release and user buttons.
            fn pointer(app:&mut App,tree:&mut Tree,size:Size,position:Point,event:mouse::Event)->Vec<Message>{
                let messages = {
                    let mut view=app.main_view();tree.diff(view.as_widget());
                    let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                    let n=view.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
                    let mut messages=vec![];let mut clipboard=iced::advanced::clipboard::Null;
                    let mut shell=Shell::new(&mut messages);
                    view.as_widget_mut().on_event(tree,Event::Mouse(event),Layout::new(&n),mouse::Cursor::Available(position),&r,&mut clipboard,&mut shell,&Rectangle::with_size(size));
                    drop(shell);messages
                };
                for m in &messages{let _=app.update(m.clone());}
                messages
            }
            // Inspect the actual World panel after each real divider gesture.
            // Its right object viewport excludes the fixed 160px categories
            // column as well as gutters; using pane width alone would produce
            // an incorrect oracle at the minimum.
            fn check_mode(app:&App,width:f32,expected_gallery:bool){
                let size=Size::new(width,800.);
                let mut panel=app.world_panel_inner(false);
                let mut tree=Tree::new(panel.as_widget());
                let renderer=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                let node=panel.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(size,size));
                let mut op=ObjectViewport(None);
                panel.as_widget().operate(&mut tree,Layout::new(&node),&renderer,&mut op);
                let bounds=op.0.expect("actual object viewport");
                assert_eq!(portrait_tile_width(app.world_list_view,bounds.width).is_some(),expected_gallery,
                    "effective responsive mode at pane {width}, object viewport {bounds:?}");
                let pos=if expected_gallery{
                    Point::new(bounds.x+portrait_tile_width(true,bounds.width).unwrap()+GALLERY_GAP+12.,bounds.y+18.)
                }else{Point::new(bounds.x+12.,bounds.y+CARD_TILE_H+6.+18.)};
                let mut messages=vec![];let mut clipboard=iced::advanced::clipboard::Null;
                let mut shell=Shell::new(&mut messages);
                for e in [mouse::Event::CursorMoved{position:pos},mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    panel.as_widget_mut().on_event(&mut tree,Event::Mouse(e),Layout::new(&node),mouse::Cursor::Available(pos),
                        &renderer,&mut clipboard,&mut shell,&Rectangle::with_size(size));
                }
                drop(shell);
                assert!(messages.iter().any(|m|matches!(m,Message::ObjectSelect(102))),
                    "second object actual hitbox at {width}, expected gallery={expected_gallery}: {messages:?}");
            }
            // Stable test fixture, no project mutation required to inspect
            // object layout and input routing after the drag.
            app.objects=vec![WorldObject{id:101,name:"Первый объект".into(),..Default::default()},WorldObject{id:102,name:"Второй объект".into(),..Default::default()}];
            let size=Size::new(1920.,900.);
            for pages in [true,false] {
                app.show_pages=pages;
                let _=app.update(Message::WindowResized(win,size.width,size.height));
                click(&mut app,&mut tree,size,false);
                assert!(!app.world_list_view);
                let actual_width=|a:&App| a.pane_width(PaneKind::World).unwrap_or_else(||a.side_widths().1);
                check_mode(&app,actual_width(&app),false);
                let grab=Point::new(size.width-actual_width(&app)-if pages {0.5} else {3.},520.);
                // Clicking without moving leaves the manually chosen view intact.
                let _=pointer(&mut app,&mut tree,size,grab,mouse::Event::ButtonPressed(mouse::Button::Left));
                let _=pointer(&mut app,&mut tree,size,grab,mouse::Event::ButtonReleased(mouse::Button::Left));
                let _=app.update(Message::SplitEnd(win));
                assert!(!app.world_list_view&&!crate::Settings::load().world_gallery);
                let _=pointer(&mut app,&mut tree,size,grab,mouse::Event::ButtonPressed(mouse::Button::Left));
                let wide=Point::new(size.width-WORLD_START_W-16.,grab.y);
                let messages=pointer(&mut app,&mut tree,size,wide,mouse::Event::CursorMoved{position:wide});
                if pages {assert!(messages.iter().any(|m|matches!(m,Message::PaneResized(_))),"grid divider was not grabbed");}
                else {let _=app.update(Message::PointerMoved{window_id:win,x:wide.x,y:wide.y});}
                assert!(app.world_list_view);
                assert!(!crate::Settings::load().world_gallery,"do not persist intermediate resize");
                assert!((actual_width(&app)-WORLD_START_W).abs()<1.0);
                let _=pointer(&mut app,&mut tree,size,wide,mouse::Event::ButtonReleased(mouse::Button::Left));
                let _=app.update(Message::SplitEnd(win));
                let saved=crate::Settings::load();assert!(saved.world_gallery);
                assert!((saved.world_width-WORLD_START_W).abs()<1.0);
                check_mode(&app,actual_width(&app),true);
                // Then reverse the actual divider, not a synthetic SetWorldView.
                let grab=Point::new(size.width-actual_width(&app)-if pages {0.5} else {3.},520.);
                let _=pointer(&mut app,&mut tree,size,grab,mouse::Event::ButtonPressed(mouse::Button::Left));
                let narrow=Point::new(size.width-WORLD_MIN_W+8.,grab.y);
                let messages=pointer(&mut app,&mut tree,size,narrow,mouse::Event::CursorMoved{position:narrow});
                if pages{assert!(messages.iter().any(|m|matches!(m,Message::PaneResized(_))),"grid divider reverse");}
                else{let _=app.update(Message::PointerMoved{window_id:win,x:narrow.x,y:narrow.y});}
                let _=pointer(&mut app,&mut tree,size,narrow,mouse::Event::ButtonReleased(mouse::Button::Left));
                let _=app.update(Message::SplitEnd(win));
                let width=actual_width(&app);assert!((width-WORLD_MIN_W).abs()<1.0);
                check_mode(&app,width,false);
                let (reopened,_)=App::new();assert!((reopened.world_w-width).abs()<1.0);
                assert!(reopened.world_list_view,"automatic preference persisted");
            }
            app.show_pages=true;
            for w in [1920.,MAIN_WINDOW_MIN_W,1920.]{
                let size=Size::new(w,900.);let _=app.update(Message::WindowResized(win,w,size.height));
                click(&mut app,&mut tree,size,false);
                assert!(!app.world_list_view);
                assert!((app.pane_width(PaneKind::World).unwrap()-WORLD_MIN_W).abs()<1.0);
                click(&mut app,&mut tree,size,true);
                assert!(app.world_list_view&&app.settings.world_gallery);
                let actual=app.pane_width(PaneKind::World).unwrap();
                if w>=1920.{assert!((actual-WORLD_START_W).abs()<1.0);}
                else{assert!(actual>=WORLD_MIN_W-1.&&actual<WORLD_START_W-1.);assert!(app.status.contains("двух колонок"));}
                assert!(app.pane_width(PaneKind::Editor).unwrap()>=crate::EDITOR_MIN_W-1.);
                assert_eq!(app.world_w,WORLD_START_W);
                click(&mut app,&mut tree,size,true);
                assert!(app.world_list_view);assert!((app.pane_width(PaneKind::World).unwrap()-actual).abs()<1.0);
            }
        });
    }

    #[test]
    fn world_header_and_section_dividers_use_existing_one_pixel_rule() {
        let(mut app,_)=App::new();app.categories=vec![crate::Category{id:1,name:"Организации".into(),..Default::default()}];app.selected_category=Some(1);
        for header in [false,true]{
            let size=Size::new(480.,800.);let view=Rectangle::with_size(size);
            let mut element=app.world_panel_inner(header);let mut tree=Tree::new(element.as_widget());
            let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let n=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
            element.as_widget().draw(&tree,&mut r,&app.theme(),&renderer::Style::default(),Layout::new(&n),mouse::Cursor::Unavailable,&view);
            let Renderer::Secondary(mut skia)=r else{panic!()};
            let rules:Vec<_>=skia.layers().iter().flat_map(|l|&l.quads).filter_map(|(q,b)|
                (q.bounds.height==1.0&&matches!(b,iced::Background::Color(c) if *c==crate::pal_border())).then_some(q.bounds)).collect();
            assert!(rules.iter().any(|b|b.width>450.),"World header rule: {rules:?}");
            let left=rules.iter().find(|b|b.width>=159.&&b.width<=161.).expect("categories rule");
            let right=rules.iter().find(|b|b.x>180.&&b.width>260.&&(b.y-left.y).abs()<=1.).expect("selected category rule");
            assert!(left.x+left.width<right.x);
        }
    }

    #[test]
    fn immediate_fresh_world_drag_and_click_during_reveal() {
        use iced::widget::{button,text};
        let(app,_)=App::new();
        let first=WorldObject{id:1,name:"А".into(),..Default::default()};
        let second=WorldObject{id:2,name:"Б".into(),..Default::default()};
        let make=|object:&WorldObject|app.world_drag_source(object,button(text("объект"))
            .width(Length::Fixed(132.)).height(Length::Fixed(160.)).on_press(Message::ObjectSelect(object.id)).into());
        let a=mode_transition(make(&first),true);let mut tree=Tree::new(a.as_widget());
        let mut b=mode_transition(make(&second),false);tree.diff(b.as_widget());
        let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let size=Size::new(132.,160.);let viewport=Rectangle::with_size(size);let point=Point::new(20.,20.);
        let dispatch=|event:Event,widget:&mut Element<'_,Message>,tree:&mut Tree|{
            let n=widget.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
            let mut messages=vec![];let mut clipboard=iced::advanced::clipboard::Null;
            let mut sh=Shell::new(&mut messages);
            widget.as_widget_mut().on_event(tree,event,Layout::new(&n),mouse::Cursor::Available(point),&r,&mut clipboard,&mut sh,&viewport);
            drop(sh);messages
        };
        // Force a deterministic initial reveal rather than rely on wall time.
        tree.state.downcast_mut::<TransitionState>().start=Some(Instant::now());
        let pressed=dispatch(Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),&mut b,&mut tree);
        assert!(pressed.iter().any(|m|matches!(m,Message::WorldDragStart{object_id:2,epoch,origin,..} if *epoch==app.image_project_epoch&&*origin==point)),"{pressed:?}");
        let released=dispatch(Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),&mut b,&mut tree);
        assert!(released.iter().any(|m|matches!(m,Message::ObjectSelect(2))),"{released:?}");
    }

}
