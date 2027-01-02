//! Native welcome recent-project UX: real nested path names, native
//! Iced/TinySkia rows, exact captured OpenRecent path and safe retry.
use super::*;
use iced::advanced::{layout,renderer,widget::{Tree,Widget},Layout,Renderer as _};
use iced_tiny_skia::graphics::text::Text as RenderedText;
use crate::i18n::Locale;

fn send(app:&mut App,m:Message){let _=app.update(m);}
fn setup(path:&PathBuf,title:&str){
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let db=ProjectDatabase::open(path).unwrap();let id=db.create_page(title,PageKind::Page,None).unwrap();
    db.update_page(id,&PagePatch{content:Some(format!("<p>{title}</p>")),..Default::default()}).unwrap();
    db.close().unwrap();
}
fn frame(app:&App,tree:&mut Tree,size:Size,cursor:mouse::Cursor,tag:&str)->Vec<(String,Rectangle)>{
    let mut el=app.main_view();tree.diff(el.as_widget());
    let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
    let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let theme=app.theme();let palette=theme.extended_palette();
    let view=Rectangle::with_size(size);let style=renderer::Style{text_color:palette.background.base.text};
    el.as_widget().draw(tree,&mut r,&theme,&style,Layout::new(&node),cursor,&view);
    if let Some(mut o)=el.as_widget_mut().overlay(tree,Layout::new(&node),&r,iced::Vector::ZERO){
        let n=o.layout(&r,size);let l=Layout::new(&n);r.with_layer(l.bounds(),|r|o.draw(r,&theme,&style,l,cursor));
    }
    let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
    for layer in skia.layers(){for item in &layer.text{for text in item.as_slice(){
        let name=match text{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
        if let (Some(name),Some(bounds))=(name,text.visible_bounds()){
            let b=bounds*item.transformation();if let Some(clipped)=b.intersection(&layer.bounds){if clipped.width>1.&&clipped.height>1.{labels.push((name,clipped));}}
        }
    }}}
    if let Some(dir)=std::env::var_os("WW_RECENT_FRAMES"){
        let mut pix=tiny_skia::Pixmap::new(size.width as u32,size.height as u32).unwrap();
        let mut mask=tiny_skia::Mask::new(size.width as u32,size.height as u32).unwrap();
        let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(size.width as u32,size.height as u32),1.);
        skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[view],palette.background.base.color,&[]);
        toolbar_dropdown::tests::save_software_evidence(&pix,PathBuf::from(dir).join(format!("{tag}.png")));
    }
    labels
}
fn recent_point(app:&App,tree:&mut Tree,size:Size,path:&PathBuf)->Option<(Point,Message)>{
    // Discover the painted row hit from native widget rectangles and actual
    // click output; never infer a recent index from list order.
    let boxes=toolbar_dropdown::tests::geometry(app,tree,size).0;
    for b in boxes.iter().filter(|r|r.x>300.&&r.y>=140.&&r.y+r.height<=size.height-75.&&r.width>30.&&r.height>12.){
        let at=b.center();let mut probe=Tree::empty();
        if let Some(m)=toolbar_dropdown::tests::click(app,&mut probe,size,at).into_iter().find(|m|matches!(m,Message::OpenRecent(p) if p==path)){
            return Some((at,m));
        }
    }
    None
}

#[test]
fn actual_recent_welcome_nested_mixed_paths_visible_and_exact_retry(){
    let td=tempfile::tempdir().unwrap();
    let ordinary=td.path().join("Ordinary.nw");setup(&ordinary,"Ordinary manuscript");
    let mut prefix=td.path().join("Long archive");
    // All components are legal real filesystem names (<255 UTF-8 bytes);
    // both paths share a long prefix and suffix with a distinct central folder.
    for i in 0..2{prefix.push(format!("{i:02}-{}-{}", "LongPathSegmentWithoutSpaces","世界地図東京都".repeat(2)));}
    let suffix=|base:&str|{let p=prefix.join(base).join(format!("tail-{}-{}", "NestedArchiveNoWhitespace","長い研究資料".repeat(2)));p.join(format!("World-{}-{}.nw","物語".repeat(12),"WideName".repeat(8)))};
    let east=suffix("EAST-唯一の識別");
    let west=suffix("WEST-另一个区别");
    let missing=suffix("MOVED-移動済み");
    setup(&east,"East manuscript");setup(&west,"West manuscript");setup(&missing,"Moved manuscript");
    let moved=missing.with_file_name("Moved-copy.nw");std::fs::rename(&missing,&moved).unwrap();let moved_bytes=std::fs::read(&moved).unwrap();
    let mut ghost=td.path().join("Former archive");
    // Extremely long stale paths can survive in the settings without a
    // currently openable SQLite file, e.g. after another machine moved it.
    // Keep this separate from the real moved/opened database fixtures.
    for i in 0..10{ghost.push(format!("{i:02}-{}-{}", "LongPathSegmentWithoutSpaces".repeat(3),"世界地図東京都".repeat(4)));}
    ghost.push("NoLongerHere.nw");
    let size=Size::new(1500.,800.);let paths=[east.clone(),west.clone(),ghost.clone(),missing.clone(),ordinary.clone()];
    eprintln!("Audit66 valid path lengths chars={:?}, bytes={:?}",paths.iter().map(|p|p.to_string_lossy().chars().count()).collect::<Vec<_>>(),paths.iter().map(|p|p.to_string_lossy().len()).collect::<Vec<_>>());
    let prior=is_dark();struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}let _restore=Restore(prior);
    let settings_path=td.path().join("settings.json");
    settings::with_test_file(settings_path.clone(),||{
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,size.width,size.height));
        app.settings.language=Locale::En;app.settings.dark=true;set_dark_mode(true);
        app.settings.recent=vec![ordinary.to_string_lossy().into_owned()];
        let mut tree=Tree::empty();
        frame(&app,&mut tree,size,mouse::Cursor::Unavailable,"ordinary-en-dark");
        app.settings.recent=paths.iter().map(|p|p.to_string_lossy().into_owned()).collect();
        let labels=frame(&app,&mut tree,size,mouse::Cursor::Unavailable,"long-en-dark");
        for (text,rect) in &labels{
            if text.contains("Long archive")||text.contains("Ordinary.nw")||text.contains("World-"){
                eprintln!("paint record scalars={}, text prefix={:?}, suffix={:?}, bounds={rect:?}",text.chars().count(),text.chars().take(65).collect::<String>(),text.chars().rev().take(35).collect::<String>().chars().rev().collect::<String>());
            }
        }
        let points:Vec<_>=paths.iter().map(|p|recent_point(&app,&mut tree,size,p).map(|(at,_)|at)).collect();
        eprintln!("actual native visible recent hit targets={points:?}");assert!(points.iter().all(Option::is_some));
        if let Some(at)=points[0]{
            let _=toolbar_dropdown::tests::event_at(&app,&mut tree,size,at,Event::Mouse(mouse::Event::CursorMoved{position:at}));
            let hover=frame(&app,&mut tree,size,mouse::Cursor::Available(at),"hover-long-en-dark");
            for (text,rect) in &hover{if text.contains("Long archive"){eprintln!("hover path scalars={}, rect={rect:?}",text.chars().count());}}
        }
        // Capture the same nested paths with a CJK locale and ordinary label.
        app.settings.language=Locale::Ja;app.settings.dark=false;set_dark_mode(false);
        frame(&app,&mut tree,size,mouse::Cursor::Unavailable,"long-ja-light");
        app.settings.recent=vec![ordinary.to_string_lossy().into_owned()];
        frame(&app,&mut tree,size,mouse::Cursor::Unavailable,"ordinary-ja-light");
        app.settings.language=Locale::En;app.settings.dark=true;set_dark_mode(true);
        app.settings.recent=vec![ghost.to_string_lossy().into_owned(),ordinary.to_string_lossy().into_owned()];
        let mut tree=Tree::empty();
        let(_,m)=recent_point(&app,&mut tree,size,&ghost).expect("native stale very-long recent row");send(&mut app,m);
        assert!(app.project.is_none());assert!(!ghost.exists());
        frame(&app,&mut tree,size,mouse::Cursor::Unavailable,"very-long-missing-refusal");
        let ordinary_after_refusal=recent_point(&app,&mut tree,size,&ordinary);assert!(ordinary_after_refusal.is_some());
        eprintln!("after very long stale refusal ordinary native target={:?}",ordinary_after_refusal.as_ref().map(|(p,_)|p));
        // Select the exact same-named row from the actual full recent list;
        // keep both same-named projects available on every attempt.
        for(path,title)in [(&east,"East manuscript"),(&west,"West manuscript")]{
            app.settings.recent=paths.iter().map(|p|p.to_string_lossy().into_owned()).collect();let mut tree=Tree::empty();
            let(_,m)=recent_point(&app,&mut tree,size,path).expect("native recent row hit");send(&mut app,m);
            assert_eq!(app.project.as_ref().unwrap().db.path(),path.as_path());
            assert!(app.editor.document().to_html().contains(title));
            send(&mut app,Message::Tool(Tool::CloseProject));
        }
        app.settings.recent=vec![missing.to_string_lossy().into_owned(),ordinary.to_string_lossy().into_owned()];
        let mut tree=Tree::empty();
        let(_,m)=recent_point(&app,&mut tree,size,&missing).expect("native missing recent row");send(&mut app,m);
        assert!(app.project.is_none());assert!(!missing.exists());assert_eq!(std::fs::read(&moved).unwrap(),moved_bytes);
        assert!(app.settings.recent.iter().any(|entry|std::path::Path::new(entry)==missing.as_path()));
        frame(&app,&mut tree,size,mouse::Cursor::Unavailable,"missing-safe-refusal");
        std::fs::rename(&moved,&missing).unwrap();
        let(_,m)=recent_point(&app,&mut tree,size,&missing).expect("native retry after path returned");send(&mut app,m);
        assert_eq!(app.project.as_ref().unwrap().db.path(),missing.as_path());assert!(app.editor.document().to_html().contains("Moved manuscript"));
        send(&mut app,Message::Tool(Tool::CloseProject));drop(app);
        let(mut reopened,_)=App::new();assert!(reopened.settings.recent.iter().any(|p|std::path::Path::new(p)==missing.as_path()));
        let win=reopened.main_window_opening.unwrap();send(&mut reopened,Message::MainWindowOpened(win));send(&mut reopened,Message::WindowResized(win,size.width,size.height));
        let mut tree=Tree::empty();let(_,m)=recent_point(&reopened,&mut tree,size,&missing).expect("restarted recent native row");send(&mut reopened,m);
        assert_eq!(reopened.project.as_ref().unwrap().db.path(),missing.as_path());assert!(reopened.editor.document().to_html().contains("Moved manuscript"));
        for(path,title)in [(&east,"East manuscript"),(&west,"West manuscript"),(&missing,"Moved manuscript"),(&ordinary,"Ordinary manuscript")]{
            let db=ProjectDatabase::open_read_only(path).unwrap();let rows=db.list_pages().unwrap();assert_eq!(rows.len(),1);assert_eq!(rows[0].title,title);
            assert_eq!(db.connection().query_row("PRAGMA integrity_check",[],|row|row.get::<_,String>(0)).unwrap(),"ok");
        }
    });
}

fn actual_theme_control(app:&App,tree:&mut Tree,size:Size,expected:&str)->(Rectangle,usize,usize){
    let el=app.main_view();tree.diff(el.as_widget());
    let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
    let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let theme=app.theme();
    el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:theme.extended_palette().background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&Rectangle::with_size(size));
    let Renderer::Secondary(mut skia)=r else{panic!()};let mut found=Vec::new();
    for layer in skia.layers(){for item in &layer.text{for text in item.as_slice(){
        if let RenderedText::Paragraph{paragraph,..}=text{if let Some(p)=paragraph.upgrade(){
            let name=p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n");
            if name==expected{
                let glyphs=p.buffer().layout_runs().flat_map(|run|run.glyphs.iter()).collect::<Vec<_>>();
                let b=text.visible_bounds().expect("visible theme label")*item.transformation();
                assert_eq!(b.intersection(&layer.bounds),Some(b),"theme label clipped");
                assert_eq!(p.buffer().layout_runs().count(),1,"theme label should remain one row");
                found.push((b,glyphs.len(),glyphs.iter().filter(|g|g.glyph_id==0).count()));
            }
        }}
    }}}
    assert_eq!(found.len(),1,"exactly one painted {expected:?}");found[0]
}

#[test]
fn actual_welcome_theme_switch_readable_and_toggles_all_five_locales(){
    let td=tempfile::tempdir().unwrap();let size=Size::new(1500.,800.);
    let prior=is_dark();struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}let _restore=Restore(prior);
    let allow_missing=std::env::var_os("WW_THEME_BASELINE").is_some();
    for locale in Locale::ALL{
        let settings_path=td.path().join(format!("{}.json",locale.code()));
        settings::with_test_file(settings_path.clone(),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,size.width,size.height));
            app.settings.language=locale;app.settings.dark=true;set_dark_mode(true);app.settings.recent.clear();
            let mut tree=Tree::empty();
            for dark in [true,false]{
                assert_eq!(app.settings.dark,dark);assert_eq!(is_dark(),dark);
                let tag=format!("theme-{}-{}",locale.code(),if dark{"dark"}else{"light"});
                frame(&app,&mut tree,size,mouse::Cursor::Unavailable,&tag);
                let expected=i18n_catalog::tr(locale,if dark{UiKey::ShellEnableLightTheme}else{UiKey::ShellEnableDarkTheme});
                let (bounds,count,missing)=actual_theme_control(&app,&mut tree,size,&expected);
                eprintln!("{tag}: glyphs={count} missing={missing} {bounds:?} {expected:?}");
                assert!(count>0);if !allow_missing{assert_eq!(missing,0,"welcome theme toggle {locale:?} dark={dark}");}
                let messages=toolbar_dropdown::tests::click(&app,&mut tree,size,bounds.center());
                assert_eq!(messages.iter().filter(|m|matches!(m,Message::Tool(Tool::ToggleTheme))).count(),1,"one native theme action");
                for message in messages{send(&mut app,message);}
                assert_eq!(app.settings.dark,!dark);assert_eq!(is_dark(),!dark);
                let settings:serde_json::Value=serde_json::from_slice(&std::fs::read(&settings_path).unwrap()).unwrap();
                assert_eq!(settings["dark"].as_bool(),Some(!dark),"persisted actual theme click");
            }
        });
    }
}


#[test]
fn actual_craftistory_and_legacy_welcome_drop_recent_and_unsupported_guards(){
    let prior=is_dark();struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}let _restore=Restore(prior);
    let td=tempfile::tempdir().unwrap();
    let cases=[
        (td.path().join("Новая история.cstory"),"Current manuscript"),
        (td.path().join("Upper.CSTORY"),"Upper case"),
        (td.path().join("旧プロジェクト.NW"),"Legacy .nw"),
        (td.path().join("Historia.StoryProj"),"Legacy .storyproj"),
    ];
    for (path,title) in &cases{setup(path,title);}
    let invalid=td.path().join("foreign.cstory");std::fs::write(&invalid,b"not sqlite").unwrap();
    let missing=td.path().join("missing.cstory");
    let text=td.path().join("board.txt");std::fs::write(&text,"board text").unwrap();
    let external_story=td.path().join("other-application.story");std::fs::write(&external_story,b"unrelated format").unwrap();
    let private_candidate=td.path().join("Former-private.craftistory");setup(&private_candidate,"Private candidate manuscript");
    let size=Size::new(1500.,800.);
    let file=td.path().join("settings.json");
    std::fs::write(&file,serde_json::json!({"language":"en","dark":true}).to_string()).unwrap();
    settings::with_test_file(file.clone(),||{
        for (index,(path,title)) in cases.iter().enumerate(){
            let (mut welcome,_)=App::new_for_launch();let win=welcome.main_window_opening.unwrap();send(&mut welcome,Message::MainWindowOpened(win));send(&mut welcome,Message::WindowResized(win,size.width,size.height));
            assert!(welcome.project.is_none()&&welcome.setup_draft.is_none());
            let drop_event=|p:&PathBuf|Event::Window(iced::window::Event::FileDropped(p.clone()));
            assert!(App::project_drop_message(&drop_event(&text),event::Status::Ignored,win).is_none());
            assert!(App::project_drop_message(&drop_event(&external_story),event::Status::Ignored,win).is_none());
            assert!(App::project_drop_message(&drop_event(&private_candidate),event::Status::Ignored,win).is_none());
            assert!(App::project_drop_message(&drop_event(path),event::Status::Captured,win).is_none());
            let wrong=iced::window::Id::unique();
            let m=App::project_drop_message(&drop_event(path),event::Status::Ignored,wrong).unwrap();
            send(&mut welcome,m);assert!(welcome.project.is_none());
            for rejected in [&invalid,&missing]{
                let m=App::project_drop_message(&drop_event(rejected),event::Status::Ignored,win).unwrap();
                send(&mut welcome,m);
                assert!(welcome.project.is_none());
                assert_eq!(std::fs::read(&invalid).unwrap(),b"not sqlite");
                assert!(!missing.exists());
                assert!(!welcome.settings.recent.iter().any(|entry|std::path::Path::new(entry)==rejected));
            }
            let m=App::project_drop_message(&drop_event(path),event::Status::Ignored,win).unwrap();
            send(&mut welcome,m);
            let opened=welcome.project.as_ref().unwrap();
            assert_eq!(opened.db.path(),path.as_path());
            assert_eq!(opened.db.get_page(opened.page_id).unwrap().unwrap().title,*title);
            assert!(welcome.editor.document().to_html().contains(*title));
            assert_eq!(welcome.settings.recent.first().map(String::as_str),path.to_str());
            // A project drop can never switch the active board/manuscript.
            let m=App::project_drop_message(&drop_event(&cases[(index+1)%cases.len()].0),event::Status::Ignored,win).unwrap();
            send(&mut welcome,m);
            assert_eq!(welcome.project.as_ref().unwrap().db.path(),path.as_path());
            drop(welcome);
            let (mut recent,_)=App::new_for_launch();let win=recent.main_window_opening.unwrap();send(&mut recent,Message::MainWindowOpened(win));send(&mut recent,Message::WindowResized(win,size.width,size.height));
            assert!(recent.project.is_none());
            let mut tree=Tree::empty();
            frame(&recent,&mut tree,size,mouse::Cursor::Unavailable,&format!("craftistory-recent-{index}"));
            let (_,m)=recent_point(&recent,&mut tree,size,path).expect("actual painted recent row resolves exact stored suffix");
            send(&mut recent,m);
            let opened=recent.project.as_ref().unwrap();
            assert_eq!(opened.db.path(),path.as_path());
            assert_eq!(opened.db.get_page(opened.page_id).unwrap().unwrap().title,*title);
        }
        let saved=Settings::load();
        for (path,_) in &cases{assert!(saved.recent.iter().any(|entry|std::path::Path::new(entry)==path));}
        // A private pre-release valid DB remains manually openable through
        // existing validation; it is not an advertised or dropped suffix.
        assert_eq!(saved.recent.len(),cases.len());
        let(mut manual,_)=App::new_for_launch();let win=manual.main_window_opening.unwrap();send(&mut manual,Message::MainWindowOpened(win));
        manual.open_path(private_candidate.clone());
        assert_eq!(manual.project.as_ref().unwrap().db.path(),private_candidate.as_path());
        assert!(manual.editor.document().to_html().contains("Private candidate manuscript"));
        assert!(!private_candidate.with_extension("cstory").exists());
        drop(manual);
        // Fresh first-run setup must not be bypassed by an external drop.
        settings::with_test_file(td.path().join("fresh.json"),||{
            let (mut fresh,_)=App::new_for_launch();let win=fresh.main_window_opening.unwrap();send(&mut fresh,Message::MainWindowOpened(win));
            assert!(fresh.setup_draft.is_some());
            let event=Event::Window(iced::window::Event::FileDropped(cases[0].0.clone()));
            send(&mut fresh,App::project_drop_message(&event,event::Status::Ignored,win).unwrap());
            assert!(fresh.setup_draft.is_some()&&fresh.project.is_none());
        });
    });
}
