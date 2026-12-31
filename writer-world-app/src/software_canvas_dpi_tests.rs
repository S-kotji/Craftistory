//! Real TinySkia Canvas group translation and physical-pixel regression tests.
use super::*;
use iced::advanced::{layout, renderer, widget::Tree, Widget};
use iced_tiny_skia::core::{self, Transformation};
use iced_tiny_skia::core::Renderer as _;
use iced_tiny_skia::graphics::geometry::{self, Renderer as _};

type Tiny = iced_tiny_skia::Renderer;
type TinyFrame = geometry::Frame<Tiny>;
const SCREEN: Size = Size::new(300., 240.);
const CLIP: Rectangle = Rectangle { x: 96., y: 52., width: 156., height: 132. };
const ALL_DPI: [f32;4] = [1.,1.25,1.5,2.];
const VECTOR: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><rect width="16" height="16" fill="#309f33"/><rect x="2" y="2" width="5" height="7" fill="#e1a22b"/></svg>"##;

#[derive(Clone,Copy,Debug)]
enum Part { Primitive, Text, Pretransformed }

fn tiny() -> Tiny { Tiny::new(iced::Font::DEFAULT,iced::Pixels(12.)) }

fn raster(r:&mut Tiny,logical:Size,dpi:f32)->tiny_skia::Pixmap {
    let (w,h)=((logical.width*dpi) as u32,(logical.height*dpi) as u32);
    let mut output=tiny_skia::Pixmap::new(w,h).unwrap();
    let mut mask=tiny_skia::Mask::new(w,h).unwrap();
    let vp=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),dpi as f64);
    r.draw::<&str>(&mut output.as_mut(),&mut mask,&vp,&[Rectangle::with_size(logical)],Color::WHITE,&[]);
    output
}

fn scale_rect(b:Rectangle,s:f32)->Rectangle {
    Rectangle{x:b.x*s,y:b.y*s,width:b.width*s,height:b.height*s}
}
fn pixel(p:&tiny_skia::Pixmap,x:u32,y:u32)->[u8;4] {
    let i=((y*p.width()+x)*4) as usize;
    p.data()[i..i+4].try_into().unwrap()
}

fn fill_scene(frame:&mut TinyFrame,part:Part) {
    match part {
        Part::Primitive => {
            frame.fill_rectangle(Point::new(8.,8.),Size::new(32.,16.),Color::from_rgb8(210,30,50));
            frame.stroke_rectangle(Point::new(48.,12.),Size::new(28.,24.),
                geometry::Stroke::default().with_color(Color::BLACK).with_width(2.));
            frame.fill(&geometry::Path::circle(Point::new(48.,60.),8.),Color::from_rgb8(30,170,70));
            // Cross the outer pane clip deliberately.
            frame.fill_rectangle(Point::new(-16.,54.),Size::new(28.,18.),Color::from_rgb8(30,80,220));
            // Internal frame transforms are already baked into paths. A rotated
            // glyph is emitted as real outline paths, not cached canvas text.
            frame.with_save(|f| {
                f.translate(iced::Vector::new(70.,42.));
                f.rotate(0.25);
                f.fill_text(geometry::Text {content:"А".into(),position:Point::ORIGIN,size:iced::Pixels(16.),color:Color::BLACK,..Default::default()});
            });
        }
        Part::Text => {
            frame.fill_text(geometry::Text {content:"Глава World".into(),position:Point::new(6.,12.),size:iced::Pixels(15.),
                color:Color::BLACK,shaping:core::text::Shaping::Advanced,..Default::default()});
            frame.with_save(|f| {
                f.translate(iced::Vector::new(12.,44.));
                f.scale(1.25);
                f.fill_text(geometry::Text {content:"Маяк".into(),position:Point::ORIGIN,size:iced::Pixels(13.),
                    color:Color::from_rgb8(25,60,150),shaping:core::text::Shaping::Advanced,..Default::default()});
            });
            frame.fill_text(geometry::Text {content:"Видимый текст".into(),position:Point::new(-8.,68.),size:iced::Pixels(13.),
                color:Color::BLACK,shaping:core::text::Shaping::Advanced,..Default::default()});
        }
        Part::Pretransformed => {
            let rgba:Vec<u8>=(0..8*8).flat_map(|i|if i%2==0{[214,35,55,255]}else{[20,144,211,255]}).collect();
            let handle=core::image::Handle::from_rgba(8,8,rgba);
            frame.draw_image(Rectangle{x:8.,y:8.,width:32.,height:32.},
                core::Image::new(handle).filter_method(core::image::FilterMethod::Nearest));
            frame.draw_svg(Rectangle{x:48.,y:12.,width:24.,height:24.},
                core::Svg::new(svg::Handle::from_memory(VECTOR)));
        }
    }
}

fn group_position(nested:bool)->(f32,f32,f32) {
    // Translation(84,48)*Scale(1.5)*Translation(16,8) maps
    // p→(108,60)+1.5*p (column-vector transforms).
    if nested {(108.,60.,1.5)} else {(96.,64.,1.)}
}

fn group_raster(dpi:f32,nested:bool,cached:bool,clipped:bool,part:Part,physical_reference:bool)->tiny_skia::Pixmap {
    let mut r=tiny();
    // A generous Frame clip reproduces the app's retained clipped_frame
    // convention; the exact outer renderer layer is the real viewport clip.
    let frame_size=Size::new(1024.,1024.);
    let geo=if cached {
        let cache=geometry::Cache::<Tiny>::new();
        drop(cache.draw(&r,frame_size,|frame|fill_scene(frame,part)));
        cache.draw(&r,frame_size,|_|panic!("expected a live cache hit"))
    } else {
        let mut frame=TinyFrame::new(&r,frame_size);
        fill_scene(&mut frame,part);
        frame.into_geometry()
    };
    let clip=if clipped{CLIP}else{Rectangle::with_size(SCREEN)};
    if physical_reference {
        let (x,y,k)=group_position(nested);
        r.start_layer(scale_rect(clip,dpi));
        // Independent, explicit physical origin and scale at unit DPI.
        r.start_transformation(Transformation::translate(x*dpi,y*dpi)*Transformation::scale(k*dpi));
    } else {
        r.start_layer(clip);
        if nested {
            r.start_transformation(Transformation::translate(84.,48.));
            r.start_transformation(Transformation::scale(1.5));
            r.start_transformation(Transformation::translate(16.,8.));
        } else {
            r.start_transformation(Transformation::translate(96.,64.));
        }
    }
    r.draw_geometry(geo);
    if matches!(part,Part::Pretransformed) {
        // A direct quad is not in the group dispatch; its position is already
        // transformed by the renderer's layer and must not be changed by N.
        r.fill_quad(core::renderer::Quad {bounds:Rectangle{x:8.,y:52.,width:24.,height:12.},..Default::default()},
            Color::from_rgb8(40,190,90));
    }
    r.end_transformation();
    if nested&&!physical_reference {r.end_transformation();r.end_transformation();}
    r.end_layer();
    if physical_reference {
        raster(&mut r,Size::new(SCREEN.width*dpi,SCREEN.height*dpi),1.)
    } else {
        raster(&mut r,SCREEN,dpi)
    }
}

fn assert_clip(p:&tiny_skia::Pixmap,dpi:f32,clipped:bool) {
    if !clipped{return;}
    let c=scale_rect(CLIP,dpi);
    // CLIP coordinates intentionally multiples of 4 for integer edges at all DPI.
    for y in 0..p.height(){for x in 0..p.width(){
        if x<(c.x as u32)||x>=((c.x+c.width) as u32)||y<(c.y as u32)||y>=((c.y+c.height) as u32) {
            assert_eq!(pixel(p,x,y),[255;4],"group escaped pane clip at physical {x},{y}, DPI {dpi}");
        }
    }}
}

fn compare_groups(part:Part) {
    for dpi in ALL_DPI {for nested in [false,true] {for cached in [false,true] {for clipped in [false,true] {
        let actual=group_raster(dpi,nested,cached,clipped,part,false);
        let reference=group_raster(dpi,nested,cached,clipped,part,true);
        assert!(reference.data().chunks_exact(4).filter(|p|*p!=[255;4]).count()>100,"empty oracle {part:?}");
        assert!(actual.data()==reference.data(),"wrong group origin/scale: {part:?} DPI {dpi} nested={nested} cached={cached} clip={clipped}");
        assert_clip(&actual,dpi,clipped);
        if matches!(part,Part::Primitive) {
            let (x,y,k)=group_position(nested);
            // Known point inside the solid red rectangle; softbuffer stores BGR.
            assert_eq!(pixel(&actual,((x+16.*k)*dpi) as u32,((y+16.*k)*dpi) as u32),[50,30,210,255]);
        }
    }}}}
}

#[test]
fn translated_canvas_primitive_live_and_cache_groups_match_explicit_physical_reference() {
    compare_groups(Part::Primitive);
}

#[test]
fn translated_canvas_text_live_and_cache_groups_match_explicit_physical_reference() {
    compare_groups(Part::Text);
}

#[test]
fn already_transformed_canvas_images_and_direct_quad_keep_single_physical_transform() {
    compare_groups(Part::Pretransformed);
}

fn draw_widget(element:&Element<'_,Message>,tree:&Tree,node:&layout::Node,screen:Rectangle,dpi:f32)->tiny_skia::Pixmap {
    let mut r=Renderer::Secondary(tiny());
    element.as_widget().draw(tree,&mut r,&Theme::Light,&renderer::Style::default(),iced::advanced::Layout::new(node),mouse::Cursor::Unavailable,&screen);
    let Renderer::Secondary(mut r)=r else{panic!()};
    raster(&mut r,screen.size(),dpi)
}
fn logical_cursor(point:Point,dpi:f32)->mouse::Cursor {
    // Native Winit receives the physical pointer, divides by viewport scale.
    let physical=Point::new(point.x*dpi,point.y*dpi);
    mouse::Cursor::Available(Point::new(physical.x/dpi,physical.y/dpi))
}
fn widget_press(element:&mut Element<'_,Message>,tree:&mut Tree,node:&layout::Node,screen:Rectangle,at:Point,dpi:f32)->Message {
    let r=Renderer::Secondary(tiny());
    let mut messages=Vec::new();let mut shell=iced::advanced::Shell::new(&mut messages);
    let mut clipboard=iced::advanced::clipboard::Null;
    let status=element.as_widget_mut().on_event(tree,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        iced::advanced::Layout::new(node),logical_cursor(at,dpi),&r,&mut clipboard,&mut shell,&screen);
    assert_eq!(status,event::Status::Captured);
    drop(shell);
    assert_eq!(messages.len(),1);
    messages.remove(0)
}

#[test]
fn real_editor_canvas_ink_and_logical_hitbox_agree_after_physical_scaling() {
    let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
    struct RestoreZoom(u32);
    impl Drop for RestoreZoom {
        fn drop(&mut self){PAGE_ZOOM.store(self.0,std::sync::atomic::Ordering::Relaxed);}
    }
    let _restore=RestoreZoom(PAGE_ZOOM.load(std::sync::atomic::Ordering::Relaxed));
    PAGE_ZOOM.store(100,std::sync::atomic::Ordering::Relaxed);
    let doc=Document::from_html("<p>Первая строка рукописи</p><p>Вторая строка</p>");
    let layout=DocumentLayout::compute(&doc,LayoutConfig::default(),&measurer());
    let images=HashMap::new();
    let screen=Rectangle::with_size(Size::new(640.,440.));
    let bounds=Rectangle{x:96.,y:64.,width:400.,height:310.};
    for zoom in [100,150] {
        PAGE_ZOOM.store(zoom,std::sync::atomic::Ordering::Relaxed);
        let (s,left)=page_geometry(bounds.width,layout.config.page_width);
        for dpi in ALL_DPI {
            let mut element:Element<'_,Message>=Element::new(ViewportPageCanvas {
                revision: 0,
                program:PageCanvas{ locale: crate::i18n::Locale::Ru,doc:&doc,layout:&layout,caret:None,selection:None,image_handles:&images,dragging:false,ctrl:false,hover:None,ink:None},
                width:Length::Fixed(bounds.width),height:Length::Fixed(bounds.height)
            });
            let mut tree=Tree::new(element.as_widget());
            let node=layout::Node::new(bounds.size()).move_to(Point::new(bounds.x,bounds.y));
            let frame=draw_widget(&element,&tree,&node,screen,dpi);
            let edge=bounds.x+left;
            let y=((bounds.y+PAGE_TOP_GAP+18.)*dpi) as u32;
            assert_ne!(pixel(&frame,((edge-4.)*dpi) as u32,y),[255;4],"left page margin disappeared at DPI {dpi} zoom {zoom}");
            assert_eq!(pixel(&frame,((edge+4.)*dpi) as u32,y),[255;4],"page edge no longer at expected physical position");
            let logical=Point::new(bounds.x+left+100.*s,bounds.y+PAGE_TOP_GAP+110.*s);
            assert!(matches!(widget_press(&mut element,&mut tree,&node,screen,logical,dpi),Message::Click{page:0,x,y} if (x-100.).abs()<0.02&&(y-110.).abs()<0.02));
        }
    }
}

#[test]
fn real_map_canvas_ink_and_logical_hitbox_agree_at_pan_and_zoom_after_physical_scaling() {
    let images=HashMap::new();
    let screen=Rectangle::with_size(Size::new(640.,440.));
    let bounds=Rectangle{x:96.,y:64.,width:400.,height:310.};
    let mut map=MapData::default();
    let marker=map.add_marker("Маяк","location",80.,60.);
    map.set_marker_color(&marker,"#d11020");
    let multi=HashSet::new();let viewport=std::cell::Cell::new(None);let names=HashMap::new();
    for (zoom,offset) in [(1.,(12.,8.)),(1.5,(-8.,12.))] {for dpi in ALL_DPI {
        let program=MapCanvas{locale:i18n::Locale::Ru,drawing_scope:None,map:&map,selected:None,multi:&multi,zoom,offset,show_labels:false,name_preview:None,
            placing:false,linking:false,link_from:None,selected_route:None,viewport:&viewport,drawing_mode:false,erasing:false,drawing_preview:&[],eraser_preview:None,drawing_preview_color:writer_world_core::map_model::DRAWING_COLOR,drawing_preview_width:writer_world_core::map_model::DRAWING_WIDTH as f32,
            image_handles:&images,world_object_names:&names};
        let mut element=clipped_canvas(program);
        let mut tree=Tree::new(element.as_widget());
        let node=layout::Node::new(bounds.size()).move_to(Point::new(bounds.x,bounds.y));
        let frame=draw_widget(&element,&tree,&node,screen,dpi);
        let center=Point::new(bounds.x+80.*zoom+offset.0,bounds.y+60.*zoom+offset.1);
        let (mut x0,mut y0,mut x1,mut y1)=(frame.width(),frame.height(),0,0);
        for (i,p) in frame.data().chunks_exact(4).enumerate() {
            if p==[0x20,0x10,0xd1,255] {
                let x=(i as u32)%frame.width();let y=(i as u32)/frame.width();
                x0=x0.min(x);y0=y0.min(y);x1=x1.max(x+1);y1=y1.max(y+1);
            }
        }
        assert!(x1>x0&&y1>y0,"map marker ink vanished");
        let actual=Point::new((x0+x1) as f32/2.,(y0+y1) as f32/2.);
        assert!((actual.x-center.x*dpi).abs()<2. && (actual.y-center.y*dpi).abs()<2.,
            "map marker ink center {actual:?} != expected {:?} at dpi={dpi}, zoom={zoom}, offset={offset:?}",Point::new(center.x*dpi,center.y*dpi));
        assert!(matches!(widget_press(&mut element,&mut tree,&node,screen,center,dpi),Message::MapPress{id,dx,dy}
            if id==marker&&dx.abs()<0.01&&dy.abs()<0.01));
    }}
}

#[test]
fn automatic_manuscript_black_matches_real_explicit_reference_and_preserves_links() {
    use writer_world_core::document::{CharStyle, Inline};
    let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
    struct RestoreZoom(u32);
    impl Drop for RestoreZoom {
        fn drop(&mut self){PAGE_ZOOM.store(self.0,std::sync::atomic::Ordering::Relaxed);}
    }
    let _restore=RestoreZoom(PAGE_ZOOM.load(std::sync::atomic::Ordering::Relaxed));
    PAGE_ZOOM.store(100,std::sync::atomic::Ordering::Relaxed);

    assert_eq!(manuscript_run_color(&CharStyle::default()),Color::BLACK);
    assert_eq!(manuscript_run_color(&CharStyle{color:Some("#0e1014".into()),..Default::default()}),INK);
    assert_eq!(manuscript_run_color(&CharStyle{color:Some("#c040b0".into()),..Default::default()}),Color::from_rgb8(0xc0,0x40,0xb0));
    assert_eq!(manuscript_run_color(&CharStyle{link:Some("writerworld-page://7".into()),..Default::default()}),INK);
    assert_eq!(manuscript_run_color(&CharStyle{color:Some("#3975b7".into()),link:Some("writerworld-page://7".into()),..Default::default()}),Color::from_rgb8(0x39,0x75,0xb7));
    assert_eq!(parse_color("invalid"),INK); // shared non-manuscript fallback is unchanged.

    let doc=Document::from_html(concat!(
        "<p><span style='font-size:28pt;font-weight:700;'>DEFAULT BLACK</span></p>",
        "<p><span style='font-size:28pt;font-weight:700;color:#0e1014;'>EXPLICIT OLD</span></p>",
        "<p><a href='writerworld-page://7'><span style='font-size:28pt;font-weight:700;color:#3975b7;'>BLUE LINK</span></a></p>",
        "<p><a href='https://example.invalid'><span style='font-size:28pt;font-weight:700;'>LEGACY LINK</span></a></p>",
        "<table><tr><td><p><span style='font-size:24pt;font-weight:700;'>CELL BLACK</span></p></td>",
        "<td><p><span style='font-size:24pt;font-weight:700;color:#c040b0;'>CELL COLOR</span></p></td></tr></table>",
        "<ul><li><b>List marker</b></li></ul>"
    ));
    // Independent explicit-color oracle: should rasterize identically, but does
    // not depend on manuscript_run_color's automatic-color branch.
    fn apply_oracle(blocks:&mut [Block]) {
        for block in blocks {
            match block {
                Block::Paragraph(p)=>for inline in &mut p.inlines {
                    if let Inline::Text{style,..}=inline {
                        if style.color.is_none() {
                            style.color=Some(if style.link.is_some(){"#0e1014"}else{"#000000"}.into());
                        }
                    }
                },
                Block::Table(t)=>for row in &mut t.rows{for cell in row{apply_oracle(&mut cell.blocks);}},
                Block::PageBreak=>{},
            }
        }
    }
    let mut oracle=doc.clone();apply_oracle(&mut oracle.blocks);
    let canonical=doc.to_html();
    assert!(canonical.contains("#0e1014"));
    assert!(canonical.contains("#3975b7"));
    assert!(!canonical.contains("#000000")); // automatic stays implicit in storage
    assert_eq!(Document::from_html(&canonical),doc);
    fn render(doc:&Document,dpi:f32)->tiny_skia::Pixmap {
        let geometry=DocumentLayout::compute(doc,LayoutConfig::default(),&measurer());
        let images=HashMap::new();
        let size=Size::new(1100.,900.);let bounds=Rectangle::with_size(size);
        let element:Element<'_,Message>=Element::new(ViewportPageCanvas{
            revision:0,program:PageCanvas{ locale: crate::i18n::Locale::Ru,doc,layout:&geometry,caret:None,selection:None,image_handles:&images,dragging:false,ctrl:false,hover:None,ink:None},
            width:Length::Fixed(size.width),height:Length::Fixed(size.height)
        });
        let tree=Tree::new(element.as_widget());
        let node=layout::Node::new(size);
        draw_widget(&element,&tree,&node,bounds,dpi)
    }
    for dpi in [1.,1.25] {
        let actual=render(&doc,dpi);let reference=render(&oracle,dpi);
        assert!(actual.data()==reference.data(),"automatic manuscript color disagrees with explicit reference at DPI {dpi}");
        let pixels=actual.data().chunks_exact(4);
        let count=|rgb:[u8;3]| pixels.clone().filter(|p|
            *p==[rgb[0],rgb[1],rgb[2],255]||*p==[rgb[2],rgb[1],rgb[0],255]).count();
        let black=count([0,0,0]);let old=count([0x0e,0x10,0x14]);let blue=count([0x39,0x75,0xb7]);let custom=count([0xc0,0x40,0xb0]);
        assert!(black>50&&old>50&&blue>50&&custom>50,"glyph colors black={black} old={old} blue={blue} custom={custom}");
        eprintln!("MANUSCRIPT COLOR dpi={dpi}: explicit-reference exact, black={black} old={old} blue={blue} custom={custom}");
    }
    assert_eq!(doc.to_html(),canonical);
}

#[test]
fn new_automatic_text_and_opening_existing_manuscript_keep_implicit_color_in_storage() {
    let dir=tempfile::tempdir().unwrap();
    let path=dir.path().join("automatic-black.nw");
    let db=ProjectDatabase::open(&path).unwrap();
    let id=db.create_page("QA",PageKind::Page,None).unwrap();
    let raw="<p>Старый текст</p><p><span style='color:#0e1014;'>Старый явный цвет</span></p><p><a href='writerworld-page://7'><span style='color:#3975b7;'>Ссылка</span></a></p>";
    db.update_page(id,&PagePatch{content:Some(raw.into()),..Default::default()}).unwrap();
    drop(db);
    let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
    let _=app.update(Message::MainWindowOpened(win));
    app.settings.recent=vec![path.to_string_lossy().to_string()];
    let _=app.update(Message::OpenRecent(path.to_path_buf()));
    assert!(app.editor.cursor_color().is_none());
    let original=app.editor.document().clone();
    let writes=app.project.as_ref().unwrap().db.connection().total_changes();
    let _=app.update(Message::Tool(Tool::Save));
    assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),writes);
    let external=ProjectDatabase::open(&path).unwrap();
    assert_eq!(external.get_page(id).unwrap().unwrap().content,raw);
    app.editor.set_cursor(EditorPosition{block:0,offset:12},false);
    let _=app.update(Message::Key(win,Key::Character("!".into()),Modifiers::empty(),Some("!".into())));
    assert!(app.editor.cursor_color().is_none());
    let Block::Paragraph(first)=&app.editor.document().blocks[0]else{panic!()};
    assert_eq!(first.plain_text(),"Старый текст!");
    assert!(first.inlines.iter().all(|i|matches!(i,writer_world_core::document::Inline::Text{style,..} if style.color.is_none())));
    assert_eq!(&app.editor.document().blocks[1..],&original.blocks[1..]);
    let last=app.editor_dirty_since.unwrap();
    let _=app.update(Message::AutosaveTick(last+Duration::from_millis(700)));
    assert!(app.editor_dirty_since.is_none());
    let saved=external.get_page(id).unwrap().unwrap().content;
    assert_eq!(saved,app.editor.document().to_html());
    assert!(!saved.contains("#000000"));
    assert!(saved.contains("#0e1014")&&saved.contains("#3975b7"));
    assert_eq!(Document::from_html(&saved),*app.editor.document());
}
