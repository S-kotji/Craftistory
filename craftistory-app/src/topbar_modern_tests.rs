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

/// Assert the actual main-view native Tree emits the shared held outline at
/// the target, rather than merely checking a style function in isolation.
pub(super) fn assert_pressed_frame_at(app:&App,tree:&mut Tree,size:Size,point:Point){
    let paint=painted(app,tree,size,mouse::Cursor::Available(point));
    assert!(paint.quads.iter().any(|(bounds,_,border)|bounds.contains(point)&&near(border.width,2.5)),
        "missing actual native held button frame at {point:?}");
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
                    let (_,down)=toolbar_dropdown::tests::event_at(&app,&mut tree,size,at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
                    assert!(!down.iter().any(|m|matches!(m,Message::ToggleMenu(_))));
                    let held=painted(&app,&mut tree,size,mouse::Cursor::Available(at));
                    assert_button(&held,&app,b,menu,label,button::Status::Pressed);
                    let (_,messages)=toolbar_dropdown::tests::event_at(&app,&mut tree,size,at,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
                    let mut toggles=messages.into_iter().filter(|m|matches!(m,Message::ToggleMenu(_)));
                    let clicked=toggles.next().expect("actual label press/release must publish a menu message");
                    assert!(matches!(&clicked,Message::ToggleMenu(target) if *target==menu));
                    assert!(toggles.next().is_none());send(&mut app,clicked);assert_eq!(app.menu_open,Some(menu));
                    send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                    let open=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
                    assert_button(&open,&app,b,menu,label,button::Status::Active);
                    // The horizontal menu remains aligned under precisely the
                    // painted trigger. Export keeps its native anchored overlay.
                    // Format-first Export is now a compact six-row list.
                    let (popup_x,popup_y)=if menu==Menu::Export {((size.width-220.).min(b.x),b.y+b.height+4.)} else {(b.x,MENU_BAR_H)};
                    assert!(open.quads.iter().any(|(q,bg,border)|near(q.x,popup_x)&&near(q.y,popup_y)&&q.width>80.&&q.height>40.&&*bg==Background::Color(pal_panel())&&near(border.width,1.)
                        && (menu!=Menu::Export || near(q.width,220.)&&near(q.x+q.width,size.width))),
                        "{label}: popup must be anchored at ({popup_x},{popup_y})");
                    if menu==Menu::Export{
                        use craftistory_core::manuscript_export::ManuscriptFormat;
                        let expected=["TXT (.txt)…","Markdown (.md)…","HTML (.html)…","PDF (.pdf)…","JSON (.json)…","Ren’Py (.rpy)…"];
                        let mut rows=open.labels.iter().filter(|(_,r)|r.x>=popup_x&&r.y>=popup_y&&r.y<popup_y+210.).collect::<Vec<_>>();
                        rows.sort_by(|a,b|a.1.y.total_cmp(&b.1.y));
                        // Labels may include underlying UI; the actual menu
                        // rows must each paint exactly once and route correctly.
                        let found=rows.iter().filter(|(s,_)|expected.contains(&s.as_str())).map(|(s,_)|s.as_str()).collect::<Vec<_>>();
                        assert_eq!(found,expected);
                        assert!(!open.labels.iter().any(|(s,_)|s.starts_with("JSON: изображения")||s.starts_with("Ren’Py: ")));
                        for (i,name) in expected.iter().enumerate(){
                            let r=rows.iter().find(|(s,_)|s.as_str()==*name).unwrap().1;
                            let messages=toolbar_dropdown::tests::click(&app,&mut tree,size,r.center());
                            assert!(messages.iter().any(|m|matches!((i,m),
                                (0,Message::ManuscriptExport(manuscript_export_ui::Action::Open(ManuscriptFormat::Txt,_)))|
                                (1,Message::ManuscriptExport(manuscript_export_ui::Action::Open(ManuscriptFormat::Markdown,_)))|
                                (2,Message::ManuscriptExport(manuscript_export_ui::Action::Open(ManuscriptFormat::Html,_)))|
                                (3,Message::Publication(publication_ui::Action::Open))|(4,Message::ExportGame)|
                                (5,Message::VnExport(vn_export_ui::Action::Open(_))))),"wrong actual Export click for {name}: {messages:?}");
                        }
                    }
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
                assert!(p.labels.iter().any(|(s,r)|s.contains("Craftistory")&&visible(*r)));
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
        let pointer=app.cursor_pos;
        let home=Point::new(size.width-90.,size.height-90.);let length=(home.x-at.x).hypot(home.y-at.y);
        let c=Point::new(at.x-(home.x-at.x)*112./length,at.y-(home.y-at.y)*112./length);
        let move_event=|app:&App,tree:&mut Tree,p:Point|toolbar_dropdown::tests::event_at(app,tree,size,p,Event::Mouse(mouse::Event::CursorMoved{position:p}));
        let redraw=|app:&App,tree:&mut Tree,p:Point,now:Instant|toolbar_dropdown::tests::event_at(app,tree,size,p,Event::Window(iced::window::Event::RedrawRequested(now)));
        let _=move_event(&app,&mut tree,c);let now=Instant::now();
        assert_eq!(app.cursor_pos,pointer);assert_eq!(app.pet_motion.bounds().unwrap().center(),home);assert!(app.pet_motion.moving());
        let mut frames=std::collections::BTreeSet::new();
        for n in 1..160{let _=redraw(&app,&mut tree,c,now+Duration::from_millis(n*33));
            if let pet::Pose::Run{frame,..}=app.pet_motion.pose(){if frames.insert(frame){toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("mascot-run-{frame}"));}}if !app.pet_motion.moving(){break;}}
        assert_eq!(frames.len(),4,"four consecutive running PNG frames must be selected");
        let b=app.pet_motion.bounds().expect("sprite reached independent target");assert!(b.contains(at),"pet {b:?} must reach recent project button at {at:?}");assert!(!app.pet_motion.moving());
        assert!(matches!(app.pet_motion.pose(),pet::Pose::Idle{..}));
        let pix=toolbar_dropdown::tests::raster(&app,&mut tree,size,1.);let (mut inside,mut outside)=(0,0);
        for y in 0..pix.height(){for x in 0..pix.width(){if pix.pixel(x,y)!=base.pixel(x,y){if b.contains(Point::new(x as f32+0.5,y as f32+0.5)){inside+=1;}else{outside+=1;}}}}
        assert!(inside>100,"mascot must really rasterize");assert_eq!(outside,0,"no background/control paint mutation");
        let msgs=toolbar_dropdown::tests::click(&app,&mut tree,size,at);assert!(msgs.iter().any(|m|matches!(m,Message::OpenRecent(q) if q==&path)),"click through sprite must reach true button");
        assert_eq!(app.cursor_pos,pointer);let idle=toolbar_dropdown::tests::raster(&app,&mut tree,size,1.);
        toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,"mascot-idle");let _=redraw(&app,&mut tree,c,now+Duration::from_secs(9));
        assert!(matches!(app.pet_motion.pose(),pet::Pose::Sleep{..}));assert_eq!(app.pet_motion.bounds(),Some(b));
        let sleep=toolbar_dropdown::tests::raster(&app,&mut tree,size,1.);assert_ne!(idle.data(),sleep.data(),"sleep pose must visibly differ from idle");
        toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,"mascot-sleep");
        let _=move_event(&app,&mut tree,home);assert!(matches!(app.pet_motion.pose(),pet::Pose::Run{..}));assert_eq!(app.pet_motion.bounds(),Some(b));
        let _=toolbar_dropdown::tests::event_at(&app,&mut tree,size,home,Event::Mouse(mouse::Event::CursorLeft));assert_eq!(app.pet_motion.bounds(),Some(b));assert!(!app.pet_motion.moving());
        open_about(&mut app,&mut tree);let m=click_label(&app,&mut tree,"Тамагочи: вкл.",|m|matches!(m,Message::ToggleTamagotchi));send(&mut app,m);assert!(!app.settings.tamagotchi&&!Settings::load().tamagotchi);assert!(app.pet_motion.bounds().is_none());
        send(&mut app,Message::ShortcutsClose);let _=move_event(&app,&mut tree,c);assert!(app.pet_motion.bounds().is_none());

    });
}


#[test]
fn actual_settings_save_failure_about_toggle_and_close_never_silently_discard_preferences() {
    use settings::ToolbarAlignment;
    let td=tempfile::tempdir().unwrap();
    let settings_path=td.path().join("settings.json");
    settings::with_test_file(settings_path.clone(),||{
        // A genuine filesystem replacement error in a private synthetic profile.
        let mut initial=Settings::load();
        initial.dark=true;initial.toolbar_alignment=ToolbarAlignment::Center;initial.tamagotchi=false;initial.save();
        let initial_bytes=std::fs::read(&settings_path).unwrap();
        let saved=td.path().join("settings-original.json");
        let(mut app,_)=App::new();
        let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));
        assert!(app.settings.dark&&!app.settings.tamagotchi);
        let mut tree=Tree::empty();
        let click_label=|app:&App,tree:&mut Tree,name:&str,accept:fn(&Message)->bool|{
            let p=painted(app,tree,size,mouse::Cursor::Unavailable);let at=p.labels.iter().rev().find(|(s,_)|s==name).unwrap_or_else(||panic!("missing {name}: {:?}",p.labels)).1.center();
            toolbar_dropdown::tests::click(app,tree,size,at).into_iter().find(accept).unwrap_or_else(||panic!("no real click: {name}"))
        };
        let open_menu=|app:&mut App,tree:&mut Tree,name:&str,menu:Menu|{
            let p=painted(app,tree,size,mouse::Cursor::Unavailable);let at=p.labels.iter().find(|(s,b)|s==name&&b.center().y<MENU_BAR_H).expect("top menu label").1.center();
            let m=toolbar_dropdown::tests::click(app,tree,size,at).into_iter().find(|m|matches!(m,Message::ToggleMenu(v) if *v==menu)).unwrap();send(app,m);send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
        };
        // Block replacement only after initial load, keeping original bytes intact.
        std::fs::rename(&settings_path,&saved).unwrap();std::fs::create_dir(&settings_path).unwrap();
        open_menu(&mut app,&mut tree,"Справка",Menu::Help);
        let m=click_label(&app,&mut tree,"О программе",|m|matches!(m,Message::MenuItem(Tool::About)));send(&mut app,m);
        let m=click_label(&app,&mut tree,"Тамагочи: выкл.",|m|matches!(m,Message::ToggleTamagotchi));send(&mut app,m);
        assert!(app.settings.tamagotchi);assert_eq!(std::fs::read(&saved).unwrap(),initial_bytes);
        let visible=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
        let immediate_warning=visible.labels.iter().any(|(s,_)|s.contains("Настройки не сохранены"));
        toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,"settings-about-write-failed");
        let m=click_label(&app,&mut tree,"Закрыть",|m|matches!(m,Message::ShortcutsClose));send(&mut app,m);send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
        open_menu(&mut app,&mut tree,"Вид",Menu::View);
        let m=click_label(&app,&mut tree,"Справа",|m|matches!(m,Message::SetToolbarAlignment(ToolbarAlignment::Right)));send(&mut app,m);
        assert_eq!(app.settings.toolbar_alignment,ToolbarAlignment::Right);
        // An ordinary native menu action; same handler as native window X.
        send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
        open_menu(&mut app,&mut tree,"Файл",Menu::File);
        let m=click_label(&app,&mut tree,"Выход",|m|matches!(m,Message::MenuItem(Tool::Quit)));send(&mut app,m);
        let exited=app.shutdown!=ShutdownState::Running;
        eprintln!("settings real directory obstruction: immediate About warning={immediate_warning}, shutdown={:?}, status={}",app.shutdown,app.status);
        toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,"settings-failed-exit");
        assert_eq!(std::fs::read(&saved).unwrap(),initial_bytes);
        assert!(!exited,"explicit close silently discards newest preferences after real write failure");
        assert!(immediate_warning,"About toggle offers no immediate failed-write notice");
        let request=app.settings_exit_prompt.unwrap();
        let cancel=click_label(&app,&mut tree,"Отмена",|m|matches!(m,Message::SettingsExit(_,SettingsExitChoice::Cancel)));send(&mut app,cancel);
        assert!(app.settings_exit_prompt.is_none());assert_eq!(app.shutdown,ShutdownState::Running);
        // Current warning stays visible, despite later navigation status.
        let visible=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
        assert!(visible.labels.iter().any(|(s,_)|s=="Настройки не сохранены. Повторим автоматически."));
        // Native window X uses the same cancellable shutdown gate.
        send(&mut app,Message::WindowCloseRequested(win));assert_eq!(app.shutdown,ShutdownState::Running);
        let newer=app.settings_exit_prompt.unwrap();assert_ne!(request,newer);
        send(&mut app,Message::SettingsExit(request,SettingsExitChoice::WithoutSettings));assert_eq!(app.settings_exit_prompt,Some(newer));
        let retry=click_label(&app,&mut tree,"Повторить и выйти",|m|matches!(m,Message::SettingsExit(_,SettingsExitChoice::Retry)));send(&mut app,retry);
        assert_eq!(app.shutdown,ShutdownState::Running);assert_eq!(std::fs::read(&saved).unwrap(),initial_bytes);
        std::fs::remove_dir(&settings_path).unwrap();std::fs::rename(&saved,&settings_path).unwrap();
        send(&mut app,Message::AutosaveTick(Instant::now()+Duration::from_secs(4)));
        assert!(Settings::load().tamagotchi);assert_eq!(Settings::load().toolbar_alignment,ToolbarAlignment::Right);
        toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,"settings-retry-recovered");
        let retry=click_label(&app,&mut tree,"Выйти",|m|matches!(m,Message::SettingsExit(_,SettingsExitChoice::Retry)));send(&mut app,retry);
        assert_eq!(app.shutdown,ShutdownState::ExitDispatched);
        let(fresh,_)=App::new();assert!(fresh.settings.dark&&fresh.settings.tamagotchi);assert_eq!(fresh.settings.toolbar_alignment,ToolbarAlignment::Right);
    });
}


#[test]
fn actual_exit_without_preferences_preserves_project_gate_and_prior_profile() {
    use settings::ToolbarAlignment;
    let td=tempfile::tempdir().unwrap();
    let settings_path=td.path().join("settings.json");let saved=td.path().join("settings-good.json");
    settings::with_test_file(settings_path.clone(),||{
        let path=td.path().join("QA Settings Exit.nw");let db=ProjectDatabase::open(&path).unwrap();
        let chapter=db.create_page("Глава",PageKind::Page,None).unwrap();
        db.update_page(chapter,&PagePatch{content:Some("<p>Исходный текст</p>".into()),..Default::default()}).unwrap();
        let other=db.create_page("Не менять",PageKind::Page,None).unwrap();db.update_page(other,&PagePatch{content:Some("<p>Нет изменений</p>".into()),..Default::default()}).unwrap();
        let other_row=db.page_kind_snapshot(other).unwrap().unwrap();drop(db);
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());
        let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));assert_eq!(app.settings.toolbar_alignment,ToolbarAlignment::Center);
        let prior=std::fs::read(&settings_path).unwrap();let mut tree=Tree::empty();
        let click=|app:&App,tree:&mut Tree,name:&str,accept:fn(&Message)->bool|{
            let p=painted(app,tree,size,mouse::Cursor::Unavailable);let at=p.labels.iter().rev().find(|(s,_)|s==name).unwrap_or_else(||panic!("missing {name}: {:?}",p.labels)).1.center();
            toolbar_dropdown::tests::click(app,tree,size,at).into_iter().find(accept).unwrap_or_else(||panic!("no real click: {name}"))
        };
        std::fs::rename(&settings_path,&saved).unwrap();std::fs::create_dir(&settings_path).unwrap();
        let m=click(&app,&mut tree,"Вид",|m|matches!(m,Message::ToggleMenu(Menu::View)));send(&mut app,m);send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
        let m=click(&app,&mut tree,"Справа",|m|matches!(m,Message::SetToolbarAlignment(ToolbarAlignment::Right)));send(&mut app,m);
        assert!(app.settings.pending_error().is_some());assert_eq!(std::fs::read(&saved).unwrap(),prior);
        // Current manuscript dirty before a failed project-save attempt.
        let req=app.begin_paste_request().unwrap();send(&mut app,Message::EditorPasteText(req,Some("Черновик перед выходом ".into())));
        let draft=app.editor.document().to_html();
        app.project.as_ref().unwrap().db.connection().execute_batch("CREATE TRIGGER blocked_exit BEFORE UPDATE OF content ON pages BEGIN SELECT RAISE(ABORT,'QA-project-save-failed'); END;").unwrap();
        send(&mut app,Message::WindowCloseRequested(win));assert_eq!(app.shutdown,ShutdownState::Running);assert!(app.settings_exit_prompt.is_none());
        assert!(app.status.contains("QA-project-save-failed"),"{}",app.status);assert_eq!(app.editor.document().to_html(),draft);
        app.project.as_ref().unwrap().db.connection().execute_batch("DROP TRIGGER blocked_exit").unwrap();
        send(&mut app,Message::WindowCloseRequested(win));assert_eq!(app.shutdown,ShutdownState::Running);assert!(app.settings_exit_prompt.is_some());
        // Project's ordinary save gate succeeded before offering preferences-only discard.
        assert_eq!(app.project.as_ref().unwrap().db.get_page(chapter).unwrap().unwrap().content,draft);
        toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,"settings-project-safe-discard");
        let m=click(&app,&mut tree,"Выйти без настроек",|m|matches!(m,Message::SettingsExit(_,SettingsExitChoice::WithoutSettings)));send(&mut app,m);
        assert_eq!(app.shutdown,ShutdownState::ExitDispatched);assert_eq!(std::fs::read(&saved).unwrap(),prior);
        drop(app);
        std::fs::remove_dir(&settings_path).unwrap();std::fs::rename(&saved,&settings_path).unwrap();
        assert_eq!(std::fs::read(&settings_path).unwrap(),prior);
        let(fresh,_)=App::new();assert_eq!(fresh.settings.toolbar_alignment,ToolbarAlignment::Center);
        let reopened=ProjectDatabase::open_read_only(&path).unwrap();
        assert_eq!(reopened.get_page(chapter).unwrap().unwrap().content,draft);assert_eq!(reopened.page_kind_snapshot(other).unwrap().unwrap(),other_row);
    });
}

#[test]
fn actual_preferences_exit_prompt_owns_controls_over_open_export_and_cancel_restores_export() {
    use settings::ToolbarAlignment;
    use craftistory_core::manuscript_export::ManuscriptFormat;
    let td=tempfile::tempdir().unwrap();
    let settings_path=td.path().join("settings.json");let saved=td.path().join("settings-good.json");
    settings::with_test_file(settings_path.clone(),||{
        let path=td.path().join("QA Settings Export.nw");let db=ProjectDatabase::open(&path).unwrap();
        let chapter=db.create_page("Глава",PageKind::Page,None).unwrap();
        db.update_page(chapter,&PagePatch{content:Some("<p>Не менять</p>".into()),..Default::default()}).unwrap();
        let before=db.page_kind_snapshot(chapter).unwrap().unwrap();drop(db);
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());
        let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));let mut tree=Tree::empty();
        let prior=std::fs::read(&settings_path).unwrap();std::fs::rename(&settings_path,&saved).unwrap();std::fs::create_dir(&settings_path).unwrap();
        use crate::toolbar_dropdown::tests::locate;
        let(_,m)=locate(&app,&mut tree,size,false,|r|r.y<MENU_BAR_H,|m|matches!(m,Message::ToggleMenu(Menu::View)));send(&mut app,m);
        let(_,m)=locate(&app,&mut tree,size,false,|r|r.y>=MENU_BAR_H&&r.height>15.,|m|matches!(m,Message::SetToolbarAlignment(ToolbarAlignment::Right)));send(&mut app,m);
        assert!(app.settings.pending_error().is_some());
        let(_,m)=locate(&app,&mut tree,size,false,|r|r.y<34.&&r.x>size.width-220.&&r.height>12.,|m|matches!(m,Message::ToggleMenu(Menu::Export)));send(&mut app,m);
        let(_,m)=locate(&app,&mut tree,size,true,|r|r.height>10.&&r.width>20.,|m|matches!(m,Message::ManuscriptExport(manuscript_export_ui::Action::Open(ManuscriptFormat::Txt,_))));send(&mut app,m);
        let export=app.manuscript_export.request().unwrap();
        send(&mut app,Message::WindowCloseRequested(win));assert_eq!(app.shutdown,ShutdownState::Running);
        let request=app.settings_exit_prompt.unwrap();assert_eq!(app.manuscript_export.request(),Some(export));
        toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,"settings-exit-over-open-export");
        let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
        let at=p.labels.iter().rev().find(|(s,_)|s=="Выйти без настроек").unwrap().1.center();
        let offered=toolbar_dropdown::tests::click(&app,&mut tree,size,at);
        eprintln!("settings exit over modal: native discard control messages={offered:?}");
        assert!(offered.iter().any(|m|matches!(m,Message::SettingsExit(id,SettingsExitChoice::WithoutSettings) if *id==request)),"existing export modal steals exit prompt button");
        // Cancel instead; same export scope must remain and restore actual controls.
        let(_,cancel)=locate(&app,&mut tree,size,false,|r|r.height>14.&&r.width>20.,|m|matches!(m,Message::SettingsExit(id,SettingsExitChoice::Cancel)if *id==request));send(&mut app,cancel);
        assert!(app.settings_exit_prompt.is_none(),"existing export modal swallowed cancel message");assert_eq!(app.manuscript_export.request(),Some(export));assert_eq!(app.shutdown,ShutdownState::Running);
        send(&mut app,Message::WindowCloseRequested(win));assert!(app.settings_exit_prompt.is_some());
        // Escape is a native window keyboard-subscription message, not a
        // fabricated export cancel action. It must leave the export open.
        send(&mut app,Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None));
        assert!(app.settings_exit_prompt.is_none());assert_eq!(app.manuscript_export.request(),Some(export));
        let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);let at=p.labels.iter().rev().find(|(s,_)|s=="Отмена").unwrap().1.center();
        let cancel=toolbar_dropdown::tests::click(&app,&mut tree,size,at).into_iter().find(|m|matches!(m,Message::ManuscriptExport(manuscript_export_ui::Action::Cancel(id))if *id==export)).expect("native restored export cancel");send(&mut app,cancel);
        assert!(!app.manuscript_export.open());assert_eq!(app.project.as_ref().unwrap().db.page_kind_snapshot(chapter).unwrap().unwrap(),before);
        assert_eq!(std::fs::read(&saved).unwrap(),prior);
    });
}

#[test]
fn actual_world_image_placeholder_replaces_text_and_renders_in_both_themes(){
    let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
        let path=td.path().join("QA Image Placeholder.nw");let db=ProjectDatabase::open(&path).unwrap();
        db.create_page("Рукопись",PageKind::Page,None).unwrap();
        let cat=db.list_categories().unwrap().into_iter().find(|c|c.name=="Персонажи").unwrap().id;
        let id=db.create_world_object(cat,"Placeholder QA").unwrap();drop(db);
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));app.open_path(path);app.show_world=true;
        send(&mut app,Message::CategorySelect(cat));send(&mut app,Message::SetWorldView(false));
        let mut tree=Tree::empty();
        for dark in [false,true] {
            send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
            app.object_images.remove(&id);
            let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
            assert!(!p.labels.iter().any(|(s,_)|s.to_lowercase()=="нет фото"||s=="Нет изображения"));
            let label=p.labels.iter().find(|(s,_)|s=="Placeholder QA").expect("real World card").1;
            let no_photo=toolbar_dropdown::tests::raster(&app,&mut tree,size,1.);
            toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("image-placeholder-{}-gallery",dark));
            let m=toolbar_dropdown::tests::click(&app,&mut tree,size,label.center()).into_iter().find(|m|matches!(m,Message::ObjectSelect(found) if *found==id)).expect("placeholder tile stays clickable");send(&mut app,m);send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
            assert!(app.object_window);
            let p=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);assert!(!p.labels.iter().any(|(s,_)|s=="Нет изображения"));assert!(p.labels.iter().any(|(s,_)|s=="Изменить фото"));
            let form_empty=toolbar_dropdown::tests::raster(&app,&mut tree,size,1.);
            toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("image-placeholder-{}-form",dark));
            app.object_images.insert(id,iced::widget::image::Handle::from_rgba(107,145,[35u8,120,199,255].repeat(107*145)));
            let loaded=toolbar_dropdown::tests::raster(&app,&mut tree,size,1.);assert_ne!(form_empty.data(),loaded.data(),"actual photo replaces placeholder pixels");
            toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("image-placeholder-{}-loaded",dark));
            send(&mut app,Message::ObjectWindowClose);send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
            assert!(!app.object_window);app.object_images.insert(id,iced::widget::image::Handle::from_rgba(107,145,[35u8,120,199,255].repeat(107*145)));let gallery_loaded=toolbar_dropdown::tests::raster(&app,&mut tree,size,1.);assert_ne!(no_photo.data(),gallery_loaded.data());
        }
    });
}

/// Replays the same native cursor batches and redraw deadlines through actual
/// Iced UserInterface update/rebuild/draw. Both variants retain the regular
/// ignored-cursor App relay. The old variant additionally routes the exact
/// mascot subscription callback and timer; the new uses the widget scheduler.
/// Measured time covers real widget update, App update, build/layout and draw
/// primitive submission, not GPU present or Windows FPS.
#[test]
fn actual_mascot_replay_message_layout_cost(){
    use iced_runtime::user_interface::{UserInterface,Cache,State as UiState};
    let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
        let path=td.path().join("Pet replay.nw");let db=ProjectDatabase::open(&path).unwrap();
        let page=db.create_page("Manuscript",PageKind::Page,None).unwrap();
        let body=(0..60).map(|i|format!("<p>Replay paragraph {i}: native cursor and mascot redraw workload.</p>")).collect::<String>();
        db.update_page(page,&PagePatch{content:Some(body),..Default::default()}).unwrap();drop(db);
        let size=Size::new(1500.,800.);
        let mut results=vec![];let mut expected=None;
        for _ in 0..3{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,size.width,size.height));
            app.open_path(path.clone());app.settings.tamagotchi=true;app.pet_motion.hide();assert!(!app.pet_blocked());
            let theme=app.theme();let style=renderer::Style{text_color:theme.extended_palette().background.base.text};
            let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let mut cb=iced::advanced::clipboard::Null;
            let mut ui=UserInterface::build(app.view_for_window(win),size,Cache::new(),&mut r);
            let start=Instant::now();let wall=Instant::now();
            let mut mouse_messages=0;let pet_messages=0;let mut rebuilds=0;let mut draws=0;let mut captured=0;let mut normal=0;let mut active_redraws=0;
            let mut p=Point::new(900.,420.);
            // Cursor events are deliberately interleaved with 33ms redraws.
            // Replaying individual native batches models a high-frequency
            // pointer; App coalescing within one batch remains unchanged.
            for i in 0..180u64{
                let tick=i%3==2;
                let now=start+Duration::from_millis(i*11);
                let event=if tick{Event::Window(iced::window::Event::RedrawRequested(now))}else{
                    p=if i%30<15{Point::new(500.+(i%11) as f32*3.,360.)}else{Point::new(1120.-(i%11) as f32*3.,640.)};
                    Event::Mouse(mouse::Event::CursorMoved{position:p})
                };
                let mut msgs=Vec::new();let (state,status)=ui.update(&[event.clone()],mouse::Cursor::Available(p),&mut r,&mut cb,&mut msgs);
                if let UiState::Updated{redraw_request:Some(_)}=state{active_redraws+=1;}
                if !tick{if status[0]==event::Status::Ignored{
                    normal+=1;msgs.push(Message::PointerMoved{window_id:win,x:p.x,y:p.y});
                }else{captured+=1;}}
                mouse_messages+=msgs.len();
                
                if !msgs.is_empty()||matches!(state,UiState::Outdated){
                    let cache=ui.into_cache();for message in msgs{send(&mut app,message);}
                    ui=UserInterface::build(app.view_for_window(win),size,cache,&mut r);rebuilds+=1;
                }
                ui.draw(&mut r,&theme,&style,mouse::Cursor::Available(p));draws+=1;
            }
            let elapsed=wall.elapsed();drop(ui);
            assert_eq!(draws,180);assert_eq!(normal+captured,120);
            let counts=(mouse_messages,pet_messages,rebuilds,draws,normal,captured);
            if let Some(first)=expected{assert_eq!(counts,first);}else{expected=Some(counts);}
            eprintln!("MASCOT_REPLAY variant={} elapsed_ms={:.3} regular={} pet={} rebuilt={} draws={} ignored={} captured={} local_deadlines={}","new",elapsed.as_secs_f64()*1000.,mouse_messages,pet_messages,rebuilds,draws,normal,captured,active_redraws);
            results.push(elapsed.as_secs_f64()*1000.);
        }
        results.sort_by(f64::total_cmp);eprintln!("MASCOT_REPLAY variant={} median_ms={:.3}","new",results[1]);
    });
}

#[test]
fn actual_mascot_idle_scheduler_detached_and_blocked_lifecycle(){
    use iced_runtime::user_interface::{UserInterface,Cache,State as UiState};
    let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));
        app.settings.tamagotchi=true;
        let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let mut cb=iced::advanced::clipboard::Null;let p=Point::new(1300.,710.);
        let mut msgs=Vec::new();
        let bounds;let sleep_time;
        {
            let mut ui=UserInterface::build(app.view_for_window(win),size,Cache::new(),&mut r);
            let (state,_)=ui.update(&[Event::Mouse(mouse::Event::CursorMoved{position:p})],mouse::Cursor::Available(p),&mut r,&mut cb,&mut msgs);
            assert!(matches!(state,UiState::Updated{..}));assert!(msgs.is_empty(),"mascot alone must publish nothing {msgs:?}");
            bounds=app.pet_motion.bounds().unwrap();assert!(!app.pet_motion.moving());
            let now=Instant::now();let (state,_)=ui.update(&[Event::Window(iced::window::Event::RedrawRequested(now))],mouse::Cursor::Available(p),&mut r,&mut cb,&mut msgs);
            let UiState::Updated{redraw_request:Some(iced::window::RedrawRequest::At(at))}=state else{panic!("expected one real idle deadline, got {state:?}");};
            assert!(at>now+Duration::from_secs(7)&&at<=now+Duration::from_secs(8));sleep_time=at+Duration::from_millis(1);
            let (state,_)=ui.update(&[Event::Window(iced::window::Event::RedrawRequested(sleep_time))],mouse::Cursor::Available(p),&mut r,&mut cb,&mut msgs);
            assert!(matches!(state,UiState::Updated{redraw_request:None}));assert!(msgs.is_empty());assert!(matches!(app.pet_motion.pose(),pet::Pose::Sleep{..}));
            let cache=ui.into_cache();let mut ui=UserInterface::build(app.view_for_window(win),size,cache,&mut r);
            let (state,_)=ui.update(&[Event::Window(iced::window::Event::RedrawRequested(sleep_time+Duration::from_secs(2)))],mouse::Cursor::Available(p),&mut r,&mut cb,&mut msgs);
            assert!(matches!(state,UiState::Updated{redraw_request:None}));assert_eq!(app.pet_motion.bounds(),Some(bounds));assert!(matches!(app.pet_motion.pose(),pet::Pose::Sleep{..}));
        }
        // Detached and opening-window views cannot move or wake the main pet.
        let other=iced::window::Id::unique();send(&mut app,Message::DetachedWindowOpened(vec![PaneKind::Pages],other));
        for id in [other,iced::window::Id::unique()]{
            let mut ui=UserInterface::build(app.view_for_window(id),size,Cache::new(),&mut r);
            let q=Point::new(300.,300.);let _=ui.update(&[Event::Mouse(mouse::Event::CursorMoved{position:q}),Event::Window(iced::window::Event::RedrawRequested(sleep_time+Duration::from_secs(3)))],mouse::Cursor::Available(q),&mut r,&mut cb,&mut msgs);
            assert_eq!(app.pet_motion.bounds(),Some(bounds));assert!(matches!(app.pet_motion.pose(),pet::Pose::Sleep{..}));
        }
        // A modal/drag blocks the decoration but does not reset its location.
        send(&mut app,Message::ToggleMenu(Menu::Help));assert!(app.pet_blocked());
        {let mut ui=UserInterface::build(app.view_for_window(win),size,Cache::new(),&mut r);let q=Point::new(400.,400.);
         let _=ui.update(&[Event::Mouse(mouse::Event::CursorMoved{position:q})],mouse::Cursor::Available(q),&mut r,&mut cb,&mut msgs);}
        assert_eq!(app.pet_motion.bounds(),Some(bounds));assert!(!app.pet_motion.moving());
    });
}

#[test]
fn actual_mascot_does_not_consume_docked_folder_drag(){
    let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
        let path=td.path().join("Pet drag.nw");let db=ProjectDatabase::open(&path).unwrap();
        let source=db.create_page("Pet source",PageKind::Folder,None).unwrap();let target=db.create_page("Pet target",PageKind::Folder,None).unwrap();
        let child=db.create_page("Pet child",PageKind::Page,Some(source)).unwrap();let original=db.get_page(child).unwrap().unwrap();drop(db);
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));app.open_path(path.clone());
        app.settings.tamagotchi=true;app.show_pages=true;app.expanded.insert(source);app.tree_motion=None;
        let mut tree=Tree::empty();
        let p=Point::new(1300.,710.);let _=toolbar_dropdown::tests::event_at(&app,&mut tree,size,p,Event::Mouse(mouse::Event::CursorMoved{position:p}));
        let pet=app.pet_motion.bounds().expect("enabled mascot");assert!(!app.pet_blocked());
        let labels=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);let a=labels.labels.iter().find(|(t,r)|t=="Pet source"&&r.x<300.).unwrap().1.center();let b=labels.labels.iter().find(|(t,r)|t=="Pet target"&&r.x<300.).unwrap().1.center();
        let move_cursor=|app:&mut App,tree:&mut Tree,at:Point|{
            send(app,Message::PointerMoved{window_id:win,x:at.x,y:at.y});let (_,msgs)=toolbar_dropdown::tests::event_at(app,tree,size,at,Event::Mouse(mouse::Event::CursorMoved{position:at}));for m in msgs{send(app,m);}
        };
        move_cursor(&mut app,&mut tree,a);send(&mut app,Message::PointerDownIn(win));
        let (_,msgs)=toolbar_dropdown::tests::event_at(&app,&mut tree,size,a,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));for m in msgs{send(&mut app,m);}
        assert_eq!(app.drag_page.map(|(i,_)|i),Some(source));assert!(app.pet_blocked());assert_eq!(app.pet_motion.bounds(),Some(pet));
        move_cursor(&mut app,&mut tree,b);let (_,msgs)=toolbar_dropdown::tests::event_at(&app,&mut tree,size,b,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));for m in msgs{send(&mut app,m);}send(&mut app,Message::SplitEnd(win));
        assert!(app.drag_page.is_none());assert_eq!(app.pet_motion.bounds(),Some(pet));
        let db=ProjectDatabase::open(path).unwrap();assert_eq!(db.get_page(source).unwrap().unwrap().parent_id,Some(target));assert_eq!(db.get_page(child).unwrap().unwrap(),original);
    });
}


// The public product name changes, not project contents, configuration keys,
// document URI schemes, or the legacy portable executable name.
#[test]
fn craftistory_brand_actual_welcome_about_titles_and_legacy_project_all_locales(){
    let temp=tempfile::tempdir().unwrap();
    let path=temp.path().join("WorldWriter legacy.nw");
    let db=ProjectDatabase::open(&path).unwrap();
    let page=db.create_page("WorldWriter authored heading",PageKind::Page,None).unwrap();
    let target=db.create_page("Target",PageKind::Page,None).unwrap();
    let html=format!("<p>Writer World authored text <a href='writerworld-page://{target}'>Keep legacy link</a></p>");
    db.update_page(page,&PagePatch{content:Some(html.clone()),..Default::default()}).unwrap();
    let original_pages=db.list_pages().unwrap();drop(db);
    let size=Size::new(1500.,800.);
    for locale in i18n::Locale::ALL{
        let file=temp.path().join(format!("legacy-{}.json",locale.code()));
        let legacy=serde_json::json!({"language":locale.code(),"dark":true,"accent":0x7955A5,"recent":[path.to_str().unwrap()]});
        std::fs::write(&file,legacy.to_string()).unwrap();
        let original_settings=std::fs::read(&file).unwrap();
        settings::with_test_file(file.clone(),||{
            let(mut app,_)=App::new_for_launch();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));
            send(&mut app,Message::WindowResized(win,size.width,size.height));
            assert!(app.setup_draft.is_none(),"legacy settings do not reopen onboarding");
            assert_eq!(app.settings.language,locale);
            assert_eq!(app.settings.accent,0x7955A5);
            assert_eq!(app.settings.recent,[path.to_str().unwrap()]);
            assert_eq!(std::fs::read(&file).unwrap(),original_settings);
            assert_eq!(app.title_for_window(win),"Craftistory");
            for (panes,active,key) in [
                (vec![PaneKind::Pages],PaneKind::Pages,UiKey::ShellWindowPages),
                (vec![PaneKind::World],PaneKind::World,UiKey::ShellWindowWorld),
                (vec![PaneKind::Editor],PaneKind::Editor,UiKey::ShellWindowEditor),
                (vec![PaneKind::Pages,PaneKind::World],PaneKind::Pages,UiKey::ShellWindowPanelGroup),
            ]{
                let id=iced::window::Id::unique();
                app.detached_windows.insert(id,DetachedWindow{panes,active});
                let title=app.title_for_window(id);
                assert!(title.starts_with("Craftistory — "));
                assert_eq!(title,i18n_catalog::tr(locale,key));
                app.detached_windows.remove(&id);
            }
            for key in [UiKey::ProjectFileFilter,UiKey::ProjectNewDialogTitle,UiKey::ShellAboutApp,UiKey::ShellProjectFileFilter,UiKey::ShellQuitApp,UiKey::CoreUnsupportedWriterWorldFile,UiKey::CoreUnsupportedProjectVersion]{
                let label=i18n_catalog::tr(locale,key);
                assert!(label.contains("Craftistory")&&!label.contains("WorldWriter")&&!label.contains("Writer World"),"{locale:?}: {key:?}: {label}");
            }
            for key in [i18n::Key::NewProjectDialog,i18n::Key::NewProjectFilter]{
                assert!(i18n::tr(locale,key).contains("Craftistory"));
            }
            let mut tree=Tree::empty();
            let assert_brand=|p:&Paint|{
                assert!(p.labels.iter().any(|(s,r)|s=="Craftistory"&&r.x>=0.&&r.y>=MENU_BAR_H&&r.x+r.width<=size.width&&r.y+r.height<=size.height),"{locale:?} missing painted brand");
                assert!(!p.labels.iter().any(|(s,_)|s=="Writer World"||s=="WorldWriter"),"{locale:?} stale bare brand");
            };
            assert_brand(&painted(&app,&mut tree,size,mouse::Cursor::Unavailable));
            toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("craftistory-welcome-{}",locale.code()));
            for has_project in [false,true]{
                if has_project{
                    app.open_path(path.clone());assert!(app.project.is_some());
                    assert_eq!(app.title_for_window(win),"WorldWriter legacy · Craftistory");
                    assert_eq!(app.project.as_ref().unwrap().db.list_pages().unwrap(),original_pages);
                    assert_eq!(app.project.as_ref().unwrap().db.get_page(page).unwrap().unwrap().content,html);
                }
                let paint=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
                let label=i18n_catalog::tr(locale,UiKey::ShellMenuHelp);
                let at=paint.labels.iter().find(|(s,r)|s==label&&r.center().y<MENU_BAR_H).expect("painted Help").1.center();
                let m=toolbar_dropdown::tests::click(&app,&mut tree,size,at).into_iter().find(|m|matches!(m,Message::ToggleMenu(Menu::Help))).unwrap();
                send(&mut app,m);send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let paint=painted(&app,&mut tree,size,mouse::Cursor::Unavailable);
                let about=i18n_catalog::tr(locale,UiKey::ShellAbout);
                let at=paint.labels.iter().find(|(s,r)|s==about&&r.y>=MENU_BAR_H).expect("painted About").1.center();
                let m=toolbar_dropdown::tests::click(&app,&mut tree,size,at).into_iter().find(|m|matches!(m,Message::MenuItem(Tool::About))).unwrap();
                send(&mut app,m);send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                assert!(app.shortcuts_open&&app.help_about);
                assert_brand(&painted(&app,&mut tree,size,mouse::Cursor::Unavailable));
                toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("craftistory-about-{}-{}",locale.code(),if has_project{"project"}else{"welcome"}));
                send(&mut app,Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None));
                assert!(!app.shortcuts_open&&!app.help_about);
            }
            let reopened=Settings::load();
            assert_eq!(reopened.language,locale);assert_eq!(reopened.accent,0x7955A5);
            assert_eq!(reopened.recent.first().map(String::as_str),path.to_str());
            assert_eq!(app.project.as_ref().unwrap().db.list_pages().unwrap(),original_pages);
        });
    }
    let fresh=temp.path().join("fresh.json");
    settings::with_test_file(fresh,||{
        let(mut app,_)=App::new_for_launch();
        let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));
        assert!(app.setup_draft.as_ref().is_some_and(|d|d.first_run));
        assert_eq!(app.title_for_window(win),"Craftistory");
    });
}
