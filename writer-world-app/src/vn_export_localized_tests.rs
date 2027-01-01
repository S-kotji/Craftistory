// Actual Ren'Py menu, scope confirmation, multilingual titles, exact script
// bytes and destination lifecycle. All data are synthetic, no engine runtime.
use iced::advanced::{layout,renderer,Layout,Renderer as _};
use iced_tiny_skia::graphics::text::Text as RenderedText;
use crate::i18n::Locale;
const SZ:Size=Size::new(1500.,800.);
#[derive(Debug)]
struct Record{label:String,rect:Rectangle,glyphs:usize,missing:usize,rows:usize}

fn painted(app:&App,tree:&mut Tree,stage:Option<&str>)->Vec<Record>{
    let mut el=app.main_view();tree.diff(el.as_widget());
    let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
    let node=el.as_widget().layout(tree,&r,&layout::Limits::new(SZ,SZ));let theme=app.theme();let palette=theme.extended_palette();
    let v=Rectangle::with_size(SZ);let style=renderer::Style{text_color:palette.background.base.text};
    el.as_widget().draw(tree,&mut r,&theme,&style,Layout::new(&node),mouse::Cursor::Unavailable,&v);
    if let Some(mut o)=el.as_widget_mut().overlay(tree,Layout::new(&node),&r,iced::Vector::ZERO){let n=o.layout(&r,SZ);let l=Layout::new(&n);r.with_layer(l.bounds(),|r|o.draw(r,&theme,&style,l,mouse::Cursor::Unavailable));}
    let Renderer::Secondary(mut skia)=r else{panic!()};let mut records=Vec::new();
    for layer in skia.layers(){for item in &layer.text{for text in item.as_slice(){
        if let RenderedText::Paragraph{paragraph,..}=text{if let Some(p)=paragraph.upgrade(){
            let label=p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n");
            let glyphs=p.buffer().layout_runs().flat_map(|run|run.glyphs.iter()).collect::<Vec<_>>();
            if let Some(bounds)=text.visible_bounds(){let b=bounds*item.transformation();if let Some(rect)=b.intersection(&layer.bounds){if let Some(rect)=rect.intersection(&v){if rect.width>1.&&rect.height>1.{
                records.push(Record{label,rect,glyphs:glyphs.len(),missing:glyphs.iter().filter(|g|g.glyph_id==0).count(),rows:p.buffer().layout_runs().count()});
            }}}}
        }}
    }}}
    if let(Some(stage),Some(dir))=(stage,std::env::var_os("WW_VN_SCOPE_FRAMES")){
        let mut pix=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();
        let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);
        skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[v],palette.background.base.color,&[]);
        toolbar_dropdown::tests::save_software_evidence(&pix,PathBuf::from(dir).join(format!("{stage}.png")));
    }
    records
}
fn select_native(app:&mut App,tree:&mut Tree,id:i64){
    let _=toolbar_dropdown::tests::raster(app,tree,SZ,1.);
    let view=app.board_viewport.get().unwrap();
    let canvas=toolbar_dropdown::tests::geometry(app,tree,SZ).0.into_iter().find(|r|(r.width-view.width).abs()<0.1&&(r.height-view.height).abs()<0.1).unwrap();
    let c=app.graph_cards.iter().find(|c|c.id==id).unwrap();
    let pos=if c.card_type=="ending"{let _locale=i18n_catalog::enter(app.settings.language);let title=board_cards::external_title(c,app.board_zoom).unwrap();Point::new(title.rect.center().x+app.graph_offset.0,title.rect.center().y+app.graph_offset.1)}else{graph_model_to_screen(Point::new(c.x as f32+40.,c.y as f32+40.),app.board_zoom,app.graph_offset)};
    let at=Point::new(canvas.x+pos.x,canvas.y+pos.y);
    assert!(canvas.contains(at),"native card is outside canvas {id}: {at:?} {canvas:?}");
    let mut seen=false;
    for event in [mouse::Event::CursorMoved{position:at},mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
        let(_,messages)=toolbar_dropdown::tests::event_at(app,tree,SZ,at,Event::Mouse(event));
        for m in messages{if matches!(m.graph_gesture_intent(),Message::GraphPress{id:i,..}if *i==id){seen=true;}send(app,m);}
    }
    assert!(seen,"native graph press did not identify #{id} at {at:?}");
    assert_eq!(Scope::capture(app).unwrap().start,id);
}
fn menu_modal(app:&mut App,tree:&mut Tree,stage:Option<&str>){
    let m=dispatch_menu(app,tree,SZ);
    if let Some(stage)=stage{let labels=painted(app,tree,Some(stage));assert!(labels.iter().any(|r|r.label==tr(app.settings.language,UiKey::DrawExportRenpyMenu)));}
    send(app,m);
}
fn modal_record<'a>(records:&'a[Record],name:&str)->&'a Record{
    records.iter().find(|p|p.label==name&&p.rect.x>=475.&&p.rect.x<1030.&&p.rect.y>60.&&p.rect.y<750.).unwrap_or_else(||panic!("missing actual scope label {name:?}: {records:?}"))
}
fn native_save(app:&mut App,tree:&mut Tree)->u64{
    let request=app.vn_export.request().unwrap();
    let name=tr(app.settings.language,UiKey::VnSaveRpy);
    let m=rendered_click(app,tree,SZ,name,|m|matches!(m,Message::VnExport(Action::Continue(r))if *r==request));
    send(app,m);assert!(app.vn_export.dialog.as_ref().unwrap().picking);request
}
fn native_cancel(app:&mut App,tree:&mut Tree){
    let request=app.vn_export.request().unwrap();
    let m=rendered_click(app,tree,SZ,tr(app.settings.language,UiKey::ExportCancel),|m|matches!(m,Message::VnExport(Action::Cancel(r))if *r==request));
    send(app,m);assert!(!app.vn_export.open());
}
fn save_evidence(name:&str,bytes:&[u8]){if let Some(dir)=std::env::var_os("WW_VN_SCOPE_FRAMES"){std::fs::write(PathBuf::from(dir).join(name),bytes).unwrap();}}

#[test]
fn actual_renpy_multilingual_duplicate_scope_and_exact_script_bytes(){
    let td=tempfile::tempdir().unwrap();let path=td.path().join("multilingual-scope.nw");let db=ProjectDatabase::open(&path).unwrap();
    let chapter=db.create_page("Unchanged manuscript",PageKind::Page,None).unwrap();
    let space=db.create_space_file_verified(None).unwrap();let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
    let board_title=format!("港口の物語 {} BOARD-END 東京都","世界地図MixedArchive ".repeat(24));
    let full_title=format!("世界地図の入口 {} ROOT-END 唯一", "物語MixedScene ".repeat(31));
    db.update_page(space,&PagePatch{title:Some(board_title.clone()),..Default::default()}).unwrap();
    let a=db.create_board_card(board,&full_title,"scene",60.,60.).unwrap();
    let b=db.create_board_card(board,&full_title,"scene",60.,420.).unwrap();
    let a_text="EAST_EXACT 東の門";let b_text="WEST_EXACT 西の門";
    for (id,body) in [(a,a_text),(b,b_text)]{db.update_board_card(id,&BoardCardPatch{content:Some(body.into()),..Default::default()}).unwrap();}
    let mut endings=Vec::new();
    for (root,side,y) in [(a,"EAST",60.),(b,"WEST",420.)]{
        let choice=db.create_board_card(board,&format!("{side} decision"),"choice",500.,y).unwrap();
        db.update_board_card(choice,&BoardCardPatch{content:Some(format!("{side} choose / 選択")),..Default::default()}).unwrap();
        db.create_board_connection(board,root,choice,&ConnectionSpec{connection_type:"next".into(),..Default::default()}).unwrap();
        let mut own=vec![];
        for (i,direction) in ["North 北","South 南"].iter().enumerate(){
            let end=db.create_board_card(board,&format!("{side} {direction} ending"),"ending",1000.,y+i as f64*160.).unwrap();
            db.update_board_card(end,&BoardCardPatch{content:Some(format!("{side} {direction} RESULT")),..Default::default()}).unwrap();
            db.create_board_connection(board,choice,end,&ConnectionSpec{connection_type:"choice".into(),label:format!("{side} {direction}"),..Default::default()}).unwrap();
            own.push(end);
        }
        endings.push((root,choice,own));
    }
    for i in 0..18{db.create_board_card(board,&format!("Unused {i:02} / 別の場面"),"ending",60.+(i%4) as f64*440.,900.+(i/4) as f64*230.).unwrap();}
    let short_space=db.create_space_file_verified(None).unwrap();
    let short_board:i64=db.get_page(short_space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
    db.update_page(short_space,&PagePatch{title:Some("Short board".into()),..Default::default()}).unwrap();
    let short=db.create_board_card(short_board,"Short ending","ending",60.,60.).unwrap();
    db.update_board_card(short,&BoardCardPatch{content:Some("Short original text".into()),..Default::default()}).unwrap();
    let original=(db.get_page(space).unwrap(),db.get_page(chapter).unwrap(),db.list_board_cards(board).unwrap(),db.list_board_connections(board).unwrap(),db.list_story_variables(board).unwrap());
    let prior=is_dark();struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}let _restore=Restore(prior);
    let baseline=std::env::var_os("WW_VN_SCOPE_BASELINE").is_some();
    for (locale,dark) in [(Locale::Ru,true),(Locale::En,false),(Locale::ZhHans,true),(Locale::Ja,false),(Locale::Es,true)]{
        let tag=format!("{}-{}",locale.code(),if dark{"dark"}else{"light"});
        settings::with_test_file(td.path().join(format!("{tag}.json")),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,SZ.width,SZ.height));
            app.settings.language=locale;app.settings.dark=dark;set_dark_mode(dark);app.open_path(path.clone());app.show_pages=true;app.show_world=true;
            app.open_file_after_save(space);assert_eq!(app.active_space,Some(space));let mut tree=Tree::empty();
            let counts=app.project.as_ref().unwrap().db.connection().total_changes();
            for (root,choice,ends) in &endings{
                select_native(&mut app,&mut tree,*root);
                let name=format!("{tag}-id{root}");
                let menu_stage=format!("{tag}-menu");
                menu_modal(&mut app,&mut tree,(*root==a).then_some(menu_stage.as_str()));
                let d=app.vn_export.dialog.as_ref().expect("real export confirmation");
                assert_eq!((d.scope.board,d.scope.start),(board,*root));assert_eq!(d.snapshot.start_title,full_title);assert_eq!(d.snapshot.space_title,board_title);
                let expected=renpy::compile_saved_board(&db,board,*root,EntryMode::Standalone).unwrap();assert_eq!(d.script,expected);
                assert_eq!(expected.exported_cards.len(),4);assert!(expected.exported_cards.contains(root)&&expected.exported_cards.contains(choice)&&ends.iter().all(|id|expected.exported_cards.contains(id)));
                let compact_board=d.board_title.compact.clone();let compact_start=d.start_title.compact.clone();
                assert!(compact_board.ends_with(&format!(" · #{board}")));assert!(compact_start.ends_with(&format!(" · #{root}")));
                assert_eq!(d.board_title.full.as_deref(),Some(board_title.as_str()));assert_eq!(d.start_title.full.as_deref(),Some(full_title.as_str()));
                let records=painted(&app,&mut tree,Some(&format!("{name}-scope")));
                let mut missing=0;let mut targets=Vec::new();
                for label in [tr(locale,UiKey::VnBoard),compact_board.as_str(),board_title.as_str(),tr(locale,UiKey::VnStartingCard),compact_start.as_str(),full_title.as_str()]{
                    let p=modal_record(&records,label);eprintln!("{name}: scope scalars={} glyphs={} missing={} rows={} rect={:?} suffix={:?}",label.chars().count(),p.glyphs,p.missing,p.rows,p.rect,label.chars().rev().take(24).collect::<String>().chars().rev().collect::<String>());
                    assert!(p.glyphs>0);missing+=p.missing;
                    if label==compact_board||label==compact_start{assert_eq!(p.rows,1,"compact scope wraps");targets.push(p.rect);}
                }
                eprintln!("{name}: total missing scope glyphs {missing}");
                if !baseline{assert_eq!(missing,0,"actual multilingual scope glyphs");}
                // On the first root for each locale scroll both independent
                // full title viewports and keep Save/Cancel anchored.
                if *root==a{
                    let before_records=records.iter().filter(|p|p.label==tr(locale,UiKey::VnSaveRpy)||p.label==tr(locale,UiKey::ExportCancel)).map(|p|(p.label.clone(),p.rect)).collect::<Vec<_>>();
                    for (i,bounds) in targets.iter().enumerate(){
                        let at=Point::new(bounds.x+200.,bounds.y+bounds.height+38.);
                        let before=toolbar_dropdown::tests::raster(&app,&mut tree,SZ,1.);
                        for event in [mouse::Event::CursorMoved{position:at},mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:-10000.}}]{
                            let (_,messages)=toolbar_dropdown::tests::event_at(&app,&mut tree,SZ,at,Event::Mouse(event));for m in messages{send(&mut app,m);}
                        }
                        let after=toolbar_dropdown::tests::raster(&app,&mut tree,SZ,1.);
                        assert_ne!(before.data(),after.data(),"full title scroll actually changes the viewport");
                        let labels=painted(&app,&mut tree,Some(&format!("{name}-scroll{i}")));
                        let after_records=labels.iter().filter(|p|p.label==tr(locale,UiKey::VnSaveRpy)||p.label==tr(locale,UiKey::ExportCancel)).map(|p|(p.label.clone(),p.rect)).collect::<Vec<_>>();
                        assert_eq!(before_records,after_records,"title scroll preserves action bounds");
                    }
                    if locale==Locale::En{
                        native_cancel(&mut app,&mut tree);menu_modal(&mut app,&mut tree,None);
                        let req=native_save(&mut app,&mut tree);send(&mut app,Message::VnExport(Action::Picked(req,None)));assert!(!app.vn_export.open());
                        menu_modal(&mut app,&mut tree,None);let req=native_save(&mut app,&mut tree);
                        let occupied=td.path().join("existing.rpy");std::fs::write(&occupied,b"KEEP_EXISTING").unwrap();
                        send(&mut app,Message::VnExport(Action::Picked(req,Some(occupied.clone()))));assert_eq!(std::fs::read(&occupied).unwrap(),b"KEEP_EXISTING");assert!(!app.vn_export.open());
                        assert!(app.display_notice(&app.status).contains(tr(locale,UiKey::ExportFileExists)));
                        painted(&app,&mut tree,Some("en-existing-refused"));menu_modal(&mut app,&mut tree,None);
                    }
                }
                let req=native_save(&mut app,&mut tree);painted(&app,&mut tree,Some(&format!("{name}-picking")));
                let out=td.path().join(format!("{name}.rpy"));send(&mut app,Message::VnExport(Action::Picked(req,Some(out.clone()))));
                let bytes=std::fs::read(&out).unwrap();assert_eq!(bytes,expected.text.as_bytes());assert!(!app.vn_export.open());
                let script=String::from_utf8(bytes.clone()).unwrap();let marker=if *root==a{a_text}else{b_text};
                assert!(script.contains(marker)&&!script.contains(if *root==a{b_text}else{a_text}));
                assert!(script.contains(&format!("label ww_b_p{board}_entry:\n    jump ww_b_p{board}_c_p{root}")));
                assert!(script.contains("menu:")&&script.contains("North 北")&&script.contains("South 南"));
                for end in ends{assert!(script.contains(&format!("jump ww_b_p{board}_c_p{end}")));}
                save_evidence(&format!("{name}.rpy"),&bytes);
                assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),counts);
            }
            if matches!(locale,Locale::Ru|Locale::En|Locale::Es){
                app.open_file_after_save(short_space);assert_eq!(app.active_space,Some(short_space));select_native(&mut app,&mut tree,short);
                menu_modal(&mut app,&mut tree,None);painted(&app,&mut tree,Some(&format!("{tag}-short-control")));native_cancel(&mut app,&mut tree);
            }
        });
    }
    assert_eq!((db.get_page(space).unwrap(),db.get_page(chapter).unwrap(),db.list_board_cards(board).unwrap(),db.list_board_connections(board).unwrap(),db.list_story_variables(board).unwrap()),original);
    // Deliberate external synthetic delete after picker starts. The export
    // receives no permission to write a script for a changed/stale scene.
    settings::with_test_file(td.path().join("stale.json"),||{
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,SZ.width,SZ.height));
        app.settings.language=Locale::En;app.settings.dark=false;set_dark_mode(false);app.open_path(path.clone());app.show_pages=true;app.show_world=true;app.open_file_after_save(space);
        let mut tree=Tree::empty();select_native(&mut app,&mut tree,b);menu_modal(&mut app,&mut tree,None);let req=native_save(&mut app,&mut tree);
        let counts=app.project.as_ref().unwrap().db.connection().total_changes();
        db.delete_board_card(b).unwrap();let after_delete=(db.list_board_cards(board).unwrap(),db.list_board_connections(board).unwrap());
        let forbidden=td.path().join("stale-deleted.rpy");
        send(&mut app,Message::VnExport(Action::Picked(req,Some(forbidden.clone()))));
        assert!(!forbidden.exists()&&!app.vn_export.open());assert!(app.display_notice(&app.status).contains(tr(Locale::En,UiKey::VnExportBoardChanged)));
        painted(&app,&mut tree,Some("en-stale-callback-refused"));
        menu_modal(&mut app,&mut tree,None);assert!(!app.vn_export.open());assert!(app.display_notice(&app.status).contains(tr(Locale::En,UiKey::VnStoryCardMissing)));
        painted(&app,&mut tree,Some("en-deleted-card-refused"));
        assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),counts);
        assert_eq!((db.list_board_cards(board).unwrap(),db.list_board_connections(board).unwrap()),after_delete);
    });
}
