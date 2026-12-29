//! The real main view must paint, hit and anchor the five top-level menus on
//! both themes and on the smallest supported window. No hand-picked widget
//! IDs or mocked reducer actions are used to open the menus.
use super::*;
use iced::advanced::{layout, renderer, widget::Tree, Layout};
use iced_tiny_skia::graphics::text::Text as RenderedText;

const MENUS: [(Menu, &str); 5] = [
    (Menu::File,"Файл"), (Menu::View,"Вид"), (Menu::Window,"Окна"),
    (Menu::Help,"Справка"), (Menu::Export,"Экспорт"),
];

#[derive(Default)]
struct Paint {
    quads: Vec<(Rectangle, Background, Border)>,
    labels: Vec<(String, Rectangle)>,
}

fn near(a:f32,b:f32)->bool { (a-b).abs()<0.3 }
fn same_rect(a:Rectangle,b:Rectangle)->bool {
    near(a.x,b.x)&&near(a.y,b.y)&&near(a.width,b.width)&&near(a.height,b.height)
}
fn expected_button(size:Size,menu:Menu,label:&str)->Rectangle {
    let width=App::menu_button_w(label);
    Rectangle {
        x: if menu==Menu::Export {size.width-MENU_INSET_X-width} else {App::menu_x(menu)},
        y:MENU_INSET_Y,width,height:MENU_BUTTON_H,
    }
}

fn painted(app:&App,tree:&mut Tree,size:Size,cursor:mouse::Cursor)->Paint {
    let mut el=app.main_view();tree.diff(el.as_widget());
    let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
    let root=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
    let theme=app.theme();let palette=theme.extended_palette();let viewport=Rectangle::with_size(size);
    let style=renderer::Style{text_color:palette.background.base.text};
    el.as_widget().draw(tree,&mut r,&theme,&style,Layout::new(&root),cursor,&viewport);
    if let Some(mut overlay)=el.as_widget_mut().overlay(tree,Layout::new(&root),&r,iced::Vector::ZERO){
        let node=overlay.layout(&r,size);
        overlay.draw(&mut r,&theme,&style,Layout::new(&node),cursor);
    }
    let Renderer::Secondary(mut skia)=r else{panic!()};let mut paint=Paint::default();
    for layer in skia.layers(){
        paint.quads.extend(layer.quads.iter().map(|(q,b)|(q.bounds,*b,q.border)));
        for item in &layer.text{for t in item.as_slice(){
            let label=match t{
                RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),
                RenderedText::Cached{content,..}=>Some(content.clone()),_=>None,
            };
            if let(Some(label),Some(bounds))=(label,t.visible_bounds()){
                paint.labels.push((label,bounds*item.transformation()));
            }
        }}
    }
    paint
}

fn assert_button(p:&Paint,app:&App,bounds:Rectangle,menu:Menu,label:&str,status:button::Status)->Point {
    let label_box=p.labels.iter().find(|(name,b)|name==label&&b.center().y<MENU_BAR_H)
        .unwrap_or_else(||panic!("missing painted menu label {label:?}: {:?}",p.labels)).1;
    assert!(bounds.contains(label_box.center()),"{label}: painted {label_box:?}, expected {bounds:?}");
    assert!(label_box.x>=bounds.x&&label_box.x+label_box.width<=bounds.x+bounds.width+0.3,
        "clipped {label} label {label_box:?} in {bounds:?}");
    let wanted=top_menu_style(app.menu_open==Some(menu),menu==Menu::Export)(&app.theme(),status);
    assert!(p.quads.iter().any(|(b,bg,border)|same_rect(*b,bounds)&&Some(*bg)==wanted.background&&*border==wanted.border),
        "missing painted button {label} {status:?} at {bounds:?}");
    // Arrow is a separate glyph: label remains itself for accessibility and
    // painting, not a string with an appended punctuation token.
    assert!(p.labels.iter().any(|(name,b)|name=="\u{e800}"&&bounds.contains(b.center())&&b.center().x>label_box.center().x),
        "missing menu arrow in {label}");
    label_box.center()
}

fn send(app:&mut App,m:Message){let _=app.update(m);}

#[test]
fn actual_top_menu_geometry_paint_and_clicks_at_minimum_and_wide_in_both_themes(){
    let td=tempfile::tempdir().unwrap();
    settings::with_test_file(td.path().join("settings.json"),||{
        let path=td.path().join("QA верхнее меню.nw");let db=ProjectDatabase::open(&path).unwrap();
        let page=db.create_page("Рукопись",PageKind::Page,None).unwrap();
        db.update_page(page,&PagePatch{content:Some("<p>Проверяем меню</p>".into()),..Default::default()}).unwrap();drop(db);
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));
        app.open_path(path);app.show_pages=true;app.show_world=true;
        let before=app.editor.document().to_html();
        for dark in [false,true] {
            send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
            for size in [Size::new(1500.,800.),Size::new(1920.,1080.)] {
                send(&mut app,Message::WindowResized(win,size.width,size.height));
                let mut tree=Tree::empty();
                let idle=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
                assert!(idle.quads.iter().any(|(b,_,_)|same_rect(*b,Rectangle{x:0.,y:MENU_BAR_H-1.,width:size.width,height:1.})),"menu separator must remain exactly at y=33");
                let mut previous_right=0.0;
                for (menu,label) in MENUS {
                    let b=expected_button(size,menu,label);
                    assert!(b.x>=previous_right&&b.x+b.width<=size.width);
                    previous_right=b.x+b.width;
                    let _=assert_button(&idle,&app,b,menu,label,button::Status::Active);
                }
                for (menu,label) in MENUS {
                    let b=expected_button(size,menu,label);
                    let idle=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
                    let at=assert_button(&idle,&app,b,menu,label,button::Status::Active);
                    let hover=painted(&app,&mut tree,size,mouse::Cursor::Available(at));
                    assert_button(&hover,&app,b,menu,label,button::Status::Hovered);
                    let messages=toolbar_dropdown::tests::click(&app,&mut tree,size,at);
                    let mut toggles=messages.into_iter().filter(|m|matches!(m,Message::ToggleMenu(_)));
                    let clicked=toggles.next().expect("actual label press/release must publish a menu message");
                    assert!(matches!(&clicked,Message::ToggleMenu(target) if *target==menu));
                    assert!(toggles.next().is_none());send(&mut app,clicked);assert_eq!(app.menu_open,Some(menu));
                    send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                    let open=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
                    assert_button(&open,&app,b,menu,label,button::Status::Active);
                    // The horizontal menu remains aligned under precisely the
                    // painted trigger. Export keeps its native anchored overlay.
                    let (popup_x,popup_y)=if menu==Menu::Export {((size.width-300.).min(b.x),b.y+b.height+4.)} else {(b.x,MENU_BAR_H)};
                    assert!(open.quads.iter().any(|(q,bg,border)|near(q.x,popup_x)&&near(q.y,popup_y)&&q.width>80.&&q.height>40.&&*bg==Background::Color(pal_panel())&&near(border.width,1.)),
                        "{label}: popup must be anchored at ({popup_x},{popup_y})");
                    send(&mut app,Message::MenuClose);
                    send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                    assert!(app.menu_open.is_none());
                }
                assert_eq!(app.editor.document().to_html(),before);
                // Optional evidence generated by the actual software renderer.
                toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("modern-topbar-{}-{}",if dark{"dark"}else{"light"},size.width as u32));
            }
        }
        set_dark_mode(false);
    });
}

#[test]
fn actual_export_disabled_on_welcome_and_topbar_states_contrast(){
    let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));
        assert!(app.project.is_none());
        for dark in [false,true] {
            send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
            let mut tree=Tree::empty();let b=expected_button(size,Menu::Export,"Экспорт");
            let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
            let at=assert_button(&p,&app,b,Menu::Export,"Экспорт",button::Status::Disabled);
            let messages=toolbar_dropdown::tests::click(&app,&mut tree,size,at);
            assert!(!messages.iter().any(|m|matches!(m,Message::ToggleMenu(Menu::Export))));
            let normal=top_menu_style(false,false);let export=top_menu_style(false,true);let open=top_menu_style(true,true);
            let theme=app.theme();
            assert_ne!(normal(&theme,button::Status::Active).background,normal(&theme,button::Status::Hovered).background);
            assert_ne!(normal(&theme,button::Status::Hovered).background,normal(&theme,button::Status::Pressed).background);
            assert_ne!(export(&theme,button::Status::Active).background,open(&theme,button::Status::Active).background);
            assert_ne!(export(&theme,button::Status::Disabled).background,export(&theme,button::Status::Active).background);
            let luminance=|c:Color| {
                let linear=|x:f32|if x<=0.04045{x/12.92}else{((x+0.055)/1.055).powf(2.4)};
                0.2126*linear(c.r)+0.7152*linear(c.g)+0.0722*linear(c.b)
            };
            for active in [false,true] {for primary in [false,true] {for status in [button::Status::Active,button::Status::Hovered,button::Status::Pressed] {
                let style=top_menu_style(active,primary)(&theme,status);
                let Some(Background::Color(fill))=style.background else{panic!("menu state must paint a surface")};
                let a=luminance(fill);let b=luminance(style.text_color);
                assert!((a.max(b)+0.05)/(a.min(b)+0.05)>=4.5,"low contrast in {dark}/{active}/{primary}/{status:?}");
            }}}
        }
        set_dark_mode(false);
    });
}
