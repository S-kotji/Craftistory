//! Native Play toolbar and starting-scene chooser. Exact authored identities,
//! native hover/scroll/click, non-mutating reader and stale request checks.
use super::*;
use crate::{board_workspace::BoardPreview,i18n::Locale,i18n_catalog::{tr,format as localized_format}};
use iced::advanced::{layout,renderer,widget::Tree,Layout,Renderer as _};
use iced_tiny_skia::graphics::text::Text as RenderedText;
const SIZE:Size=Size::new(1500.,800.);
#[derive(Debug)]
struct Painted{label:String,rect:Rectangle,glyphs:usize,missing:usize,rows:usize}

fn apply(app:&mut App,tree:&mut Tree,m:Message){
    use iced::futures::{executor::block_on,StreamExt};
    let task=app.update(m);
    let actions=iced_runtime::task::into_stream(task).map(|stream|block_on(stream.collect::<Vec<_>>())).unwrap_or_default();
    for action in actions{if let iced_runtime::Action::Widget(mut operation)=action{
        let mut view=app.main_view();tree.diff(view.as_widget());
        let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let node=view.as_widget().layout(tree,&r,&layout::Limits::new(SIZE,SIZE));
        view.as_widget_mut().operate(tree,Layout::new(&node),&r,operation.as_mut());
    }}
}
fn paint(app:&App,tree:&mut Tree,cursor:mouse::Cursor,tag:Option<&str>)->Vec<Painted>{
    let mut el=app.main_view();tree.diff(el.as_widget());
    let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
    let node=el.as_widget().layout(tree,&r,&layout::Limits::new(SIZE,SIZE));let theme=app.theme();let palette=theme.extended_palette();
    let v=Rectangle::with_size(SIZE);let style=renderer::Style{text_color:palette.background.base.text};
    el.as_widget().draw(tree,&mut r,&theme,&style,Layout::new(&node),cursor,&v);
    if let Some(mut o)=el.as_widget_mut().overlay(tree,Layout::new(&node),&r,iced::Vector::ZERO){let n=o.layout(&r,SIZE);let l=Layout::new(&n);r.with_layer(l.bounds(),|r|o.draw(r,&theme,&style,l,cursor));}
    let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
    for layer in skia.layers(){for item in &layer.text{for text in item.as_slice(){
        if let RenderedText::Paragraph{paragraph,..}=text{if let Some(p)=paragraph.upgrade(){
            let label=p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n");
            let glyphs=p.buffer().layout_runs().flat_map(|run|run.glyphs.iter()).collect::<Vec<_>>();
            if let Some(bounds)=text.visible_bounds(){let b=bounds*item.transformation();if let Some(rect)=b.intersection(&layer.bounds){if let Some(rect)=rect.intersection(&v){if rect.width>1.&&rect.height>1.{
                labels.push(Painted{label,rect,glyphs:glyphs.len(),missing:glyphs.iter().filter(|g|g.glyph_id==0).count(),rows:p.buffer().layout_runs().count()});
            }}}}
        }}
    }}}
    if let (Some(tag),Some(dir))=(tag,std::env::var_os("WW_STORY_ENTRY_FRAMES")){
        let mut pix=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();
        let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);
        skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[v],palette.background.base.color,&[]);
        toolbar_dropdown::tests::save_software_evidence(&pix,PathBuf::from(dir).join(format!("{tag}.png")));
    }
    labels
}
fn click_label(app:&mut App,tree:&mut Tree,label:&str,expected:impl Fn(&Message)->bool)->Rectangle{
    let labels=paint(app,tree,mouse::Cursor::Unavailable,None);
    for p in labels.iter().filter(|p|p.label==label){
        let at=p.rect.center();let (_,m)=toolbar_dropdown::tests::event_at(app,tree,SIZE,at,Event::Mouse(mouse::Event::CursorMoved{position:at}));for m in m{apply(app,tree,m);}
        let mut messages=toolbar_dropdown::tests::click(app,tree,SIZE,at);
        if messages.iter().any(|m|expected(m)){
            let idx=messages.iter().position(|m|expected(m)).unwrap();let m=messages.remove(idx);
            eprintln!("native click {label:?} at {:?}: {m:?}",p.rect);apply(app,tree,m);return p.rect;
        }
    }
    panic!("native label {label:?} did not emit expected message; actual label records={labels:?}");
}
fn root_label(locale:Locale,title:&str,id:i64)->String{localized_format(locale,UiKey::StoryReaderRootTitleId,&[("p0",title),("p1",&id.to_string())]).unwrap()}
fn open_control(app:&App,tree:&mut Tree)->(Rectangle,Message){toolbar_dropdown::tests::locate(app,tree,SIZE,false,|r|r.y<150.&&r.width>20.&&r.width<45.&&r.height>20.&&r.height<45.,|m|matches!(m,Message::BoardPlayOpen))}
fn choose_state(app:&App)->(i64,u64){match app.board_preview.as_ref().unwrap(){BoardPreview::Choose{selected,request,..}=>(*selected,*request),_=>panic!("expected chooser")}}
fn counter(app:&App)->i64{app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get(0)).unwrap()}

#[test]
fn actual_story_entry_hover_and_duplicate_multilingual_scene_identity(){
    let td=tempfile::tempdir().unwrap();let path=td.path().join("story-entry.nw");
    let db=ProjectDatabase::open(&path).unwrap();
    db.create_page("Authored manuscript",PageKind::Page,None).unwrap();
    let board=db.get_default_board().unwrap().unwrap().id;let space=db.create_space_file_verified(None).unwrap();
    let title="Arrival / 港口の物語";let a=db.create_board_card(board,title,"scene",60.,60.).unwrap();
    let b=db.create_board_card(board,title,"scene",60.,360.).unwrap();
    let long=format!("Archive-{}-{}-LAST", "MixedNoSpace".repeat(12),"世界地図物語".repeat(10));
    let long_id=db.create_board_card(board,&long,"scene",60.,660.).unwrap();
    let a_body="EAST exact manuscript / 東の門";let b_body="WEST exact manuscript / 西の門";
    for (id,body) in [(a,a_body),(b,b_body),(long_id,"Long unique manuscript")]{
        db.update_board_card(id,&BoardCardPatch{content:Some(body.into()),..Default::default()}).unwrap();
    }
    let a_end=db.create_board_card(board,"East ending","ending",650.,60.).unwrap();
    let b_end=db.create_board_card(board,"West ending","ending",650.,360.).unwrap();
    let e1=db.create_board_connection(board,a,a_end,&ConnectionSpec{connection_type:"next".into(),label:"East branch".into(),..Default::default()}).unwrap();
    let e2=db.create_board_connection(board,b,b_end,&ConnectionSpec{connection_type:"next".into(),label:"West branch".into(),..Default::default()}).unwrap();
    let mut last_id=0;let mut last_title=String::new();
    for i in 0..22{last_title=format!("Entry {i:02} / 入り口");last_id=db.create_board_card(board,&last_title,"scene",60.+(i%4) as f64*360.,960.+(i/4) as f64*200.).unwrap();}
    let cards=db.list_board_cards(board).unwrap();let edges=db.list_board_connections(board).unwrap();
    let vars=db.list_story_variables(board).unwrap();let prior=is_dark();struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}let _restore=Restore(prior);
    let baseline=std::env::var_os("WW_STORY_ENTRY_BASELINE").is_some();
    for (locale,dark) in [(Locale::Ru,true),(Locale::En,false),(Locale::ZhHans,true),(Locale::Ja,false),(Locale::Es,true)]{
        let tag=format!("{}-{}",locale.code(),if dark{"dark"}else{"light"});
        settings::with_test_file(td.path().join(format!("{tag}.json")),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let mut tree=Tree::empty();
            apply(&mut app,&mut tree,Message::MainWindowOpened(win));apply(&mut app,&mut tree,Message::WindowResized(win,SIZE.width,SIZE.height));
            app.settings.dark=dark;set_dark_mode(dark);app.settings.language=locale;
            app.settings.recent=vec![path.to_string_lossy().into_owned()];apply(&mut app,&mut tree,Message::OpenRecent(path.clone()));apply(&mut app,&mut tree,Message::TreeSelect(space));
            app.show_pages=true;app.show_world=true;assert!(app.graph_view);
            let initial=counter(&app);
            let (r,_) = open_control(&app,&mut tree);
            let at=r.center();let (_,messages)=toolbar_dropdown::tests::event_at(&app,&mut tree,SIZE,at,Event::Mouse(mouse::Event::CursorMoved{position:at}));
            for m in messages{apply(&mut app,&mut tree,m);}
            let hover=paint(&app,&mut tree,mouse::Cursor::Available(at),Some(&format!("{tag}-hover")));
            let expected=tr(locale,UiKey::BoardPlayThroughStory);
            let actual=hover.iter().filter(|p|p.label==expected||p.label=="Пройти историю").collect::<Vec<_>>();
            eprintln!("{tag}: Play hover expected {expected:?}; actual {actual:?}");
            assert!(!actual.is_empty(),"actual tooltip missing");
            assert!(actual.iter().all(|p|p.missing==0&&p.glyphs>0));
            if !baseline {assert!(actual.iter().all(|p|p.label==expected),"actual unlocalized Play tooltip");}
            let click=toolbar_dropdown::tests::click(&app,&mut tree,SIZE,at).into_iter().find(|m|matches!(m,Message::BoardPlayOpen)).expect("native Play icon");
            apply(&mut app,&mut tree,click);
            let initial_choice=choose_state(&app);assert_eq!(initial_choice.0,a);
            let chooser=paint(&app,&mut tree,mouse::Cursor::Unavailable,Some(&format!("{tag}-chooser")));
            for (name,id) in [(title,a),(title,b),(long.as_str(),long_id)]{
                let target=root_label(locale,name,id);let label=chooser.iter().find(|p|p.label==target).expect("exact authored title and ID");
                eprintln!("{tag}: root {id} glyphs={} missing={} rows={} rect={:?}",label.glyphs,label.missing,label.rows,label.rect);
                assert!(label.glyphs>0&&label.missing==0);
                assert!(label.rect.height>=label.rows as f32*FONT_UI*1.3-0.3,"visible entire entry {label:?}");
            }
            click_label(&mut app,&mut tree,tr(locale,UiKey::MapCancel),|m|matches!(m,Message::BoardPlayCancel{request}if *request==initial_choice.1));
            assert!(app.board_preview.is_none());
            let (_,m)=open_control(&app,&mut tree);apply(&mut app,&mut tree,m);
            let second_request=choose_state(&app).1;
            apply(&mut app,&mut tree,Message::BoardPlayPick{request:initial_choice.1,id:b});
            apply(&mut app,&mut tree,Message::BoardPlayStart{request:initial_choice.1,id:a});
            apply(&mut app,&mut tree,Message::BoardPlayCancel{request:initial_choice.1});
            assert_eq!(choose_state(&app),(a,second_request));
            for(id,body,edge,end,branch)in [(b,b_body,e2,b_end,"West branch"),(a,a_body,e1,a_end,"East branch")]{
                click_label(&mut app,&mut tree,&root_label(locale,title,id),|m|matches!(m,Message::BoardPlayPick{id:i,..}if *i==id));
                assert_eq!(choose_state(&app).0,id);
                click_label(&mut app,&mut tree,tr(locale,UiKey::StoryReaderStart),|m|matches!(m,Message::BoardPlayStart{id:i,..}if *i==id));
                assert!(matches!(app.board_preview.as_ref(),Some(BoardPreview::Reading{session,..})if session.frame().card_id==id&&session.frame().body==body));
                let stage=format!("{tag}-west");let labels=paint(&app,&mut tree,mouse::Cursor::Unavailable,(id==b).then_some(stage.as_str()));
                assert!(labels.iter().any(|p|p.label==body&&p.missing==0));
                click_label(&mut app,&mut tree,branch,|m|matches!(m,Message::BoardPlayChoice(i)if *i==edge));
                assert!(matches!(app.board_preview.as_ref(),Some(BoardPreview::Reading{session,..})if session.frame().card_id==end));
                click_label(&mut app,&mut tree,tr(locale,UiKey::StoryReaderExit),|m|matches!(m,Message::BoardPlayExit));
                let (_,m)=open_control(&app,&mut tree);apply(&mut app,&mut tree,m);
            }
            let at=Point::new(750.,450.);
            let (_,messages)=toolbar_dropdown::tests::event_at(&app,&mut tree,SIZE,at,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Lines{x:0.,y:-400.}}));
            for m in messages{apply(&mut app,&mut tree,m);}
            paint(&app,&mut tree,mouse::Cursor::Unavailable,Some(&format!("{tag}-scrolled")));
            click_label(&mut app,&mut tree,&root_label(locale,&last_title,last_id),|m|matches!(m,Message::BoardPlayPick{id,..}if *id==last_id));
            click_label(&mut app,&mut tree,tr(locale,UiKey::StoryReaderStart),|m|matches!(m,Message::BoardPlayStart{id,..}if *id==last_id));
            assert!(matches!(app.board_preview.as_ref(),Some(BoardPreview::Reading{session,..})if session.frame().card_id==last_id));
            click_label(&mut app,&mut tree,tr(locale,UiKey::StoryReaderExit),|m|matches!(m,Message::BoardPlayExit));
            assert_eq!(counter(&app),initial);assert_eq!(db.list_board_cards(board).unwrap(),cards);assert_eq!(db.list_board_connections(board).unwrap(),edges);assert_eq!(db.list_story_variables(board).unwrap(),vars);
        });
    }
    let reopened=ProjectDatabase::open(&path).unwrap();assert_eq!(reopened.list_board_cards(board).unwrap(),cards);assert_eq!(reopened.list_board_connections(board).unwrap(),edges);assert_eq!(reopened.list_story_variables(board).unwrap(),vars);
    // Stale selection simulation on the same synthetic snapshot: remove only
    // the in-memory chosen scene and its link, never modify the persisted DB.
    // The previously valid Start message cannot open a different scene.
    settings::with_test_file(td.path().join("stale.json"),||{
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let mut tree=Tree::empty();
        apply(&mut app,&mut tree,Message::MainWindowOpened(win));apply(&mut app,&mut tree,Message::WindowResized(win,SIZE.width,SIZE.height));
        app.settings.language=Locale::En;
        app.settings.recent=vec![path.to_string_lossy().into_owned()];apply(&mut app,&mut tree,Message::OpenRecent(path.clone()));apply(&mut app,&mut tree,Message::TreeSelect(space));
        let initial=counter(&app);let(_,m)=open_control(&app,&mut tree);apply(&mut app,&mut tree,m);
        click_label(&mut app,&mut tree,&root_label(Locale::En,title,b),|m|matches!(m,Message::BoardPlayPick{id,..}if *id==b));
        let request=choose_state(&app).1;app.graph_cards.retain(|c|c.id!=b);app.graph_edges.retain(|e|e.source_card_id!=b&&e.target_card_id!=b);
        click_label(&mut app,&mut tree,tr(Locale::En,UiKey::StoryReaderStart),|m|matches!(m,Message::BoardPlayStart{id,..}if *id==b));
        assert!(matches!(app.board_preview,Some(BoardPreview::Choose{selected,..})if selected==b));
        click_label(&mut app,&mut tree,tr(Locale::En,UiKey::MapCancel),|m|matches!(m,Message::BoardPlayCancel{request:r}if *r==request));
        assert!(app.board_preview.is_none());assert_eq!(counter(&app),initial);
    });
    assert_eq!(reopened.list_board_cards(board).unwrap(),cards);assert_eq!(reopened.list_board_connections(board).unwrap(),edges);assert_eq!(reopened.list_story_variables(board).unwrap(),vars);
}
