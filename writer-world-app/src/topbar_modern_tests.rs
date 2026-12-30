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
fn expected_button(app:&App,size:Size,menu:Menu,label:&str)->Rectangle {
    let width=App::menu_button_w(label);
    Rectangle {
        x: if menu==Menu::Export {size.width-MENU_INSET_X-width} else {app.menu_x(menu)},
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
    assert!(!p.labels.iter().any(|(name,b)|name=="\u{e800}"&&bounds.contains(b.center())),
        "unexpected system menu arrow in {label}");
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
                    let b=expected_button(&app,size,menu,label);
                    assert!(b.x>=previous_right&&b.x+b.width<=size.width);
                    previous_right=b.x+b.width;
                    let _=assert_button(&idle,&app,b,menu,label,button::Status::Active);
                }
                for (menu,label) in MENUS {
                    let b=expected_button(&app,size,menu,label);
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
                    // The published Ren'Py menu expanded the intended width to
                    // 330 px; assert the actual right edge, not its old 300 px width.
                    let (popup_x,popup_y)=if menu==Menu::Export {((size.width-330.).min(b.x),b.y+b.height+4.)} else {(b.x,MENU_BAR_H)};
                    assert!(open.quads.iter().any(|(q,bg,border)|near(q.x,popup_x)&&near(q.y,popup_y)&&q.width>80.&&q.height>40.&&*bg==Background::Color(pal_panel())&&near(border.width,1.)
                        && (menu!=Menu::Export || near(q.width,330.)&&near(q.x+q.width,size.width))),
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
fn actual_welcome_menu_and_topbar_states_contrast(){
    let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));
        assert!(app.project.is_none());
        for dark in [false,true] {
            send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
            let mut tree=Tree::empty();let b=expected_button(&app,size,Menu::Export,"Экспорт");
            let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
            assert!(!p.labels.iter().any(|(label,bounds)|label=="Экспорт"&&bounds.center().y<MENU_BAR_H));
            let messages=toolbar_dropdown::tests::click(&app,&mut tree,size,b.center());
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

#[test]
fn actual_welcome_hides_project_menu_actions_and_restores_after_open_close(){
    let td=tempfile::tempdir().unwrap();
    settings::with_test_file(td.path().join("settings.json"),||{
        let path=td.path().join("QA start.nw");let db=ProjectDatabase::open(&path).unwrap();db.create_page("Рукопись",PageKind::Page,None).unwrap();drop(db);
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));
        app.settings.recent=vec![path.to_string_lossy().into_owned()];
        let x_help=MENU_INSET_X+App::menu_button_w("Файл")+MENU_BUTTON_GAP+App::menu_button_w("Вид")+MENU_BUTTON_GAP;
        let label_at=|p:&Paint,name:&str|p.labels.iter().find(|(s,b)|s==name&&b.y>=MENU_BAR_H).unwrap_or_else(||panic!("missing {name}: {:?}",p.labels)).1.center();
        for dark in [false,true] {
            send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
            for size in [Size::new(1500.,800.),Size::new(1920.,1080.)]{
                send(&mut app,Message::WindowResized(win,size.width,size.height));let mut tree=Tree::empty();
                let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
                let mut top:Vec<_>=p.labels.iter().filter(|(_,r)|r.center().y<MENU_BAR_H).map(|(s,_)|s.as_str()).filter(|s|!s.is_empty()).collect();top.sort();
                let mut wanted=vec!["Файл","Вид","Справка"];wanted.sort();assert_eq!(top,wanted);
                let exp=Rectangle{x:size.width-MENU_INSET_X-App::menu_button_w("Экспорт"),y:MENU_INSET_Y,width:App::menu_button_w("Экспорт"),height:MENU_BUTTON_H};
                assert!(!toolbar_dropdown::tests::click(&app,&mut tree,size,exp.center()).iter().any(|m|matches!(m,Message::ToggleMenu(_))));
                for (menu,label,yes,no) in [
                    (Menu::File,"Файл",&["Новый проект","Открыть проект","QA start.nw","Выход"][..],&["Создать страницу…","Сохранить","Закрыть проект"][..]),
                    (Menu::View,"Вид",&["Светлая тема","Тёмная тема","Выравнивание панели инструментов","По центру","Акцентный цвет"][..],&["Редактор","Доска (граф сюжета)","Карта мира"][..]),
                    (Menu::Help,"Справка",&["О программе","Быстрые клавиши"][..],&["Диагностика страниц"][..]) ] {
                    let b=Rectangle{x:match menu{Menu::File=>MENU_INSET_X,Menu::View=>MENU_INSET_X+App::menu_button_w("Файл")+MENU_BUTTON_GAP,_=>x_help},y:MENU_INSET_Y,width:App::menu_button_w(label),height:MENU_BUTTON_H};
                    let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);let at=assert_button(&p,&app,b,menu,label,button::Status::Active);
                    let m=toolbar_dropdown::tests::click(&app,&mut tree,size,at).into_iter().find(|m|matches!(m,Message::ToggleMenu(target) if *target==menu)).expect("visible trigger click");send(&mut app,m);
                    for hidden in [Menu::Export,Menu::Window]{send(&mut app,Message::MenuHover(hidden));assert_eq!(app.menu_open,Some(menu));send(&mut app,Message::ToggleMenu(hidden));assert_eq!(app.menu_open,Some(menu));}
                    send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                    let popup=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
                    assert!(popup.quads.iter().any(|(q,bg,border)| near(q.x,b.x)&&near(q.y,MENU_BAR_H)&&q.width>80.&&q.height>40.&&*bg==Background::Color(pal_panel())&&near(border.width,1.)));
                    for name in yes{let _=label_at(&popup,name);}
                    for name in no{assert!(!popup.labels.iter().any(|(s,r)|s==name&&r.y>=MENU_BAR_H),"unexpected project action {name}")}
                    send(&mut app,Message::MenuClose);send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                }
                for hidden in [Menu::Export,Menu::Window]{send(&mut app,Message::ToggleMenu(hidden));send(&mut app,Message::MenuHover(hidden));assert!(app.menu_open.is_none());}
                let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);let at=label_at(&p,"QA start");
                let m=toolbar_dropdown::tests::click(&app,&mut tree,size,at).into_iter().find(|m|matches!(m,Message::OpenRecent(q) if q==&path)).expect("recent click");send(&mut app,m);assert!(app.project.is_some());
                let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);let _=assert_button(&p,&app,exp,Menu::Export,"Экспорт",button::Status::Active);assert!(p.labels.iter().any(|(s,r)|s=="Окна"&&r.center().y<MENU_BAR_H));
                let file=Rectangle{x:MENU_INSET_X,y:MENU_INSET_Y,width:App::menu_button_w("Файл"),height:MENU_BUTTON_H};
                let at=assert_button(&p,&app,file,Menu::File,"Файл",button::Status::Active);let m=toolbar_dropdown::tests::click(&app,&mut tree,size,at).into_iter().find(|m|matches!(m,Message::ToggleMenu(Menu::File))).unwrap();send(&mut app,m);send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);let at=label_at(&p,"Закрыть проект");let m=toolbar_dropdown::tests::click(&app,&mut tree,size,at).into_iter().find(|m|matches!(m,Message::MenuItem(Tool::CloseProject))).unwrap();send(&mut app,m);assert!(app.project.is_none());send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);assert!(!p.labels.iter().any(|(s,r)|(s=="Экспорт"||s=="Окна")&&r.center().y<MENU_BAR_H));assert!(p.labels.iter().any(|(s,r)|s=="Справка"&&r.center().y<MENU_BAR_H&&r.x>=x_help));
                toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("welcome-topbar-{}-{}",if dark{"dark"}else{"light"},size.width as u32));
            }
        }
        set_dark_mode(false);
    });
}

#[test]
fn actual_about_menu_modal_closes_and_preserves_project() {
    let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
        let path=td.path().join("QA About.nw");let db=ProjectDatabase::open(&path).unwrap();
        let page=db.create_page("Рукопись",PageKind::Page,None).unwrap();
        db.update_page(page,&PagePatch{content:Some("<p>Точный текст</p>".into()),..Default::default()}).unwrap();
        let cat=db.create_category("QA Мир").unwrap();db.create_world_object(cat,"QA персонаж").unwrap();drop(db);
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));
        let mut tree=Tree::empty();
        for has_project in [false,true] {
            if has_project{app.open_path(path.clone());assert!(app.project.is_some());}
            let before=app.project.as_ref().map(|p|(app.editor.document().to_html(),p.db.list_pages().unwrap(),p.db.list_categories().unwrap(),p.db.list_world_objects(cat).unwrap(),p.db.connection().total_changes()));
            for by_escape in [false,true] {
                let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
                let at=assert_button(&p,&app,expected_button(&app,size,Menu::Help,"Справка"),Menu::Help,"Справка",button::Status::Active);
                let m=toolbar_dropdown::tests::click(&app,&mut tree,size,at).into_iter().find(|m|matches!(m,Message::ToggleMenu(Menu::Help))).unwrap();send(&mut app,m);
                send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
                assert!(!p.labels.iter().any(|(s,_)|s=="Диагностика страниц"));
                let at=p.labels.iter().find(|(s,r)|s=="О программе"&&r.y>=MENU_BAR_H).expect("About popup item").1.center();
                let m=toolbar_dropdown::tests::click(&app,&mut tree,size,at).into_iter().find(|m|matches!(m,Message::MenuItem(Tool::About))).unwrap();send(&mut app,m);
                assert!(app.shortcuts_open&&app.help_about);assert!(app.menu_open.is_none());
                send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
                let visible=|r:Rectangle|r.x>=0.&&r.y>=MENU_BAR_H&&r.x+r.width<=size.width&&r.y+r.height<=size.height;
                assert!(p.labels.iter().any(|(s,r)|s=="О программе"&&visible(*r)));
                assert!(p.labels.iter().any(|(s,r)|s.contains(include_str!("../../BUILD_VERSION.txt").trim())&&visible(*r)),"version must be actually painted on the modal");
                assert!(p.labels.iter().any(|(s,r)|s=="Создатели: Skotji и Мэйдочка"&&visible(*r)));
                assert!(p.labels.iter().any(|(s,r)|s.contains("WorldWriter")&&visible(*r)));
                toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("about-{}",if has_project{"project"}else{"welcome"}));
                if by_escape{send(&mut app,Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None));}else{
                    let at=p.labels.iter().rev().find(|(s,r)|s=="Закрыть"&&visible(*r)).expect("modal close button").1.center();
                    let m=toolbar_dropdown::tests::click(&app,&mut tree,size,at).into_iter().find(|m|matches!(m,Message::ShortcutsClose)).expect("real close button press/release");send(&mut app,m);
                }
                assert!(!app.shortcuts_open&&!app.help_about);
                let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);assert!(!p.labels.iter().any(|(s,_)|s=="О программе"));
                assert_eq!(app.project.as_ref().map(|p|(app.editor.document().to_html(),p.db.list_pages().unwrap(),p.db.list_categories().unwrap(),p.db.list_world_objects(cat).unwrap(),p.db.connection().total_changes())),before);
            }
        }
    });
}

#[test]
fn actual_tamagotchi_about_toggle_paint_pointer_passthrough_and_persistence(){
    let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
        let path=td.path().join("QA Pet.nw");let db=ProjectDatabase::open(&path).unwrap();db.create_page("Рукопись",PageKind::Page,None).unwrap();drop(db);
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));
        app.settings.recent=vec![path.to_string_lossy().into_owned()];let mut tree=Tree::empty();assert!(!app.settings.tamagotchi&&!app.pet_motion.moving());
        let click_label=|app:&App,tree:&mut Tree,name:&str,accept:fn(&Message)->bool|{
            let p=painted(app,tree,size,mouse::Cursor::Unavailable);let at=p.labels.iter().rev().find(|(s,_)|s==name).unwrap_or_else(||panic!("missing {name}: {:?}",p.labels)).1.center();
            toolbar_dropdown::tests::click(app,tree,size,at).into_iter().find(accept).unwrap_or_else(||panic!("no real click: {name}"))
        };
        let open_about=|app:&mut App,tree:&mut Tree|{let m=click_label(app,tree,"Справка",|m|matches!(m,Message::ToggleMenu(Menu::Help)));send(app,m);send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));let m=click_label(app,tree,"О программе",|m|matches!(m,Message::MenuItem(Tool::About)));send(app,m);send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
        open_about(&mut app,&mut tree);
        let m=click_label(&app,&mut tree,"Тамагочи: выкл.",|m|matches!(m,Message::ToggleTamagotchi));send(&mut app,m);assert!(app.settings.tamagotchi&&Settings::load().tamagotchi);assert!(app.pet_motion.bounds().is_none());
        let m=click_label(&app,&mut tree,"Закрыть",|m|matches!(m,Message::ShortcutsClose));send(&mut app,m);send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
        let base=toolbar_dropdown::tests::raster(&app,&mut tree,size,1.);
        let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);let at=p.labels.iter().find(|(s,_)|s=="QA Pet").unwrap().1.center();
        let pointer=app.cursor_pos;let c=Point::new(at.x-84.,at.y-38.);
        let captured=pet::cursor_event(Event::Mouse(mouse::Event::CursorMoved{position:c}),event::Status::Captured,win).unwrap();send(&mut app,captured);
        assert_eq!(app.cursor_pos,pointer);let b=app.pet_motion.bounds().expect("sprite seeded near target");assert!(b.contains(at));assert!(!app.pet_motion.moving());
        let pix=toolbar_dropdown::tests::raster(&app,&mut tree,size,1.);let (mut inside,mut outside)=(0,0);
        for y in 0..pix.height(){for x in 0..pix.width(){if pix.pixel(x,y)!=base.pixel(x,y){if b.contains(Point::new(x as f32+0.5,y as f32+0.5)){inside+=1;}else{outside+=1;}}}}
        assert!(inside>100,"mascot must really rasterize");assert_eq!(outside,0,"no background/control paint mutation");
        let msgs=toolbar_dropdown::tests::click(&app,&mut tree,size,at);assert!(msgs.iter().any(|m|matches!(m,Message::OpenRecent(q) if q==&path)),"click through sprite must reach true button");
        let other=iced::window::Id::unique();send(&mut app,Message::PetCursor(other,Some(Point::new(30.,100.))));assert_eq!(app.pet_motion.bounds(),Some(b));
        let ignored=pet::cursor_event(Event::Mouse(mouse::Event::CursorMoved{position:Point::new(600.,450.)}),event::Status::Ignored,win).unwrap();send(&mut app,ignored);assert!(app.pet_motion.moving());
        let now=Instant::now();send(&mut app,Message::PetTick(now+Duration::from_millis(33)));assert_ne!(app.pet_motion.bounds(),Some(b));
        for n in 2..40{send(&mut app,Message::PetTick(now+Duration::from_millis(n*33)));}
        assert!(!app.pet_motion.moving());assert_eq!(app.cursor_pos,pointer);assert!(app.pet_motion.bounds().is_some());
        let m=pet::cursor_event(Event::Mouse(mouse::Event::CursorLeft),event::Status::Captured,win).unwrap();send(&mut app,m);assert!(app.pet_motion.bounds().is_none()&&!app.pet_motion.moving());
        open_about(&mut app,&mut tree);let m=click_label(&app,&mut tree,"Тамагочи: вкл.",|m|matches!(m,Message::ToggleTamagotchi));send(&mut app,m);assert!(!app.settings.tamagotchi&&!Settings::load().tamagotchi);assert!(app.pet_motion.bounds().is_none());
        send(&mut app,Message::ShortcutsClose);send(&mut app,Message::PetCursor(win,Some(c)));assert!(app.pet_motion.bounds().is_none());
    });
}
