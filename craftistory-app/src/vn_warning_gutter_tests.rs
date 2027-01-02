// Audit69 native warning rail: inspect real Iced paint quads and shaped
// non-space glyph hitboxes at multiple scroll positions; never infer text
// width from an unrelated font or mutate diagnostic/export data.
#[derive(Debug)]
struct WarningPaint {
    rail:Option<Rectangle>,thumb:Option<Rectangle>,labels:Vec<String>,
    glyphs:usize,missing:usize,collisions:usize,max_right:f32,
    last_rows:usize,last_visible_rows:usize,buttons:Vec<(String,Rectangle)>,
}
fn warning_paint(app:&App,tree:&mut Tree,cursor:mouse::Cursor,stage:&str)->WarningPaint{
    let dialog=app.vn_export.dialog.as_ref();let titles=dialog.map(|d|d.warning_texts.as_slice()).unwrap_or_default();
    let mut el=app.main_view();tree.diff(el.as_widget());
    let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
    let node=el.as_widget().layout(tree,&r,&layout::Limits::new(SZ,SZ));let theme=app.theme();let palette=theme.extended_palette();
    let view=Rectangle::with_size(SZ);
    el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),cursor,&view);
    let Renderer::Secondary(mut skia)=r else{panic!()};
    let rails=skia.layers().iter().flat_map(|layer|&layer.quads).filter_map(|(q,bg)|{
        let b=q.bounds;
        (b.x>995.&&b.x<1020.&&(b.width-10.).abs()<0.1&&(b.height-160.).abs()<0.1&&matches!(bg,Background::Color(c)if c.a>0.99)).then_some(b)
    }).collect::<Vec<_>>();
    assert!(rails.len()<=1,"unique painted dense warning track: {rails:?}");
    let rail=rails.first().copied();
    let thumb=rail.and_then(|rail|skia.layers().iter().flat_map(|layer|&layer.quads).find_map(|(q,bg)|{
        let b=q.bounds;
        ((b.x-rail.x).abs()<0.1&&(b.width-10.).abs()<0.1&&b.height<159.9&&b.y>=rail.y-0.1&&b.y+b.height<=rail.y+rail.height+0.1&&matches!(bg,Background::Color(c)if c.a>0.99)).then_some(b)
    }));
    let mut result=WarningPaint{rail,thumb,labels:vec![],glyphs:0,missing:0,collisions:0,max_right:0.,last_rows:0,last_visible_rows:0,buttons:vec![]};
    for layer in skia.layers(){for item in &layer.text{for text in item.as_slice(){
        if let RenderedText::Paragraph{paragraph,position,clip_bounds,transformation,..}=text{if let Some(p)=paragraph.upgrade(){
            let label=p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n");
            let is_warning=titles.iter().any(|s|s==&label);
            if !is_warning {
                if label==tr(app.settings.language,UiKey::VnSaveRpy)||label==tr(app.settings.language,UiKey::ExportCancel){
                    if let Some(bounds)=text.visible_bounds(){let b=bounds*item.transformation();if b.x>470.&&b.x<1030.&&b.y>100.&&b.y<750.{result.buttons.push((label,b));}}
                }
                continue;
            }
            // Paragraphs are left/top-aligned; apply the same transforms and
            // scroll clipping as the actual TinySkia primitive, not a guess
            // based on the modal's nominal width.
            let origin=*position**transformation*item.transformation();
            let clip=(*clip_bounds**transformation*item.transformation()).intersection(&layer.bounds).and_then(|b|b.intersection(&view));
            let Some(clip)=clip else{continue};
            let last=titles.last()==Some(&label);
            let mut row_visible=false;
            for run in p.buffer().layout_runs(){
                if last{result.last_rows+=1;}
                let mut visible=false;
                for glyph in run.glyphs.iter(){
                    if run.text.get(glyph.start..glyph.end).is_some_and(|s|s.chars().all(char::is_whitespace)){continue;}
                    let b=Rectangle{ x:origin.x+glyph.x, y:origin.y+run.line_top, width:glyph.w, height:run.line_height };
                    if b.width<=0.||b.height<=0.{continue;}
                    if let Some(v)=b.intersection(&clip){
                        if v.width<=0.01||v.height<=0.01{continue;}
                        visible=true;row_visible=true;
                        result.glyphs+=1;result.missing+=usize::from(glyph.glyph_id==0);result.max_right=result.max_right.max(v.x+v.width);
                        if rail.is_some_and(|r|v.intersection(&r).is_some_and(|i|i.width>0.25&&i.height>0.25)){result.collisions+=1;}
                    }
                }
                if last&&visible{result.last_visible_rows+=1;}
            }
            if row_visible{result.labels.push(label);}
        }}
    }}}
    if let Some(dir)=std::env::var_os("WW_VN_SCOPE_FRAMES"){
        let mut pix=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();
        let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);
        skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[view],palette.background.base.color,&[]);
        toolbar_dropdown::tests::save_software_evidence(&pix,PathBuf::from(dir).join(format!("{stage}.png")));
    }
    eprintln!("{stage}: rail={:?} thumb={:?} visible_warnings={} visible_glyphs={} missing={} collisions={} max_right={:.2} last_rows={}/{} buttons={:?}",result.rail,result.thumb,result.labels.len(),result.glyphs,result.missing,result.collisions,result.max_right,result.last_visible_rows,result.last_rows,result.buttons);
    result
}
fn warning_event(app:&mut App,tree:&mut Tree,at:Point,event:mouse::Event){
    let(_,messages)=toolbar_dropdown::tests::event_at(app,tree,SZ,at,Event::Mouse(event));for m in messages{send(app,m);}
}
fn warning_select_exterior(app:&mut App,tree:&mut Tree,id:i64){
    let _=toolbar_dropdown::tests::raster(app,tree,SZ,1.);
    let view=app.board_viewport.get().unwrap();
    let canvas=toolbar_dropdown::tests::geometry(app,tree,SZ).0.into_iter().find(|r|(r.width-view.width).abs()<0.1&&(r.height-view.height).abs()<0.1).unwrap();
    let c=app.graph_cards.iter().find(|c|c.id==id).unwrap();
    let _locale=i18n_catalog::enter(app.settings.language);
    let title=board_cards::external_title(c,app.board_zoom).unwrap();
    let at=Point::new(canvas.x+title.rect.center().x+app.graph_offset.0,canvas.y+title.rect.center().y+app.graph_offset.1);
    let mut seen=false;
    for event in [mouse::Event::CursorMoved{position:at},mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
        let(_,messages)=toolbar_dropdown::tests::event_at(app,tree,SZ,at,Event::Mouse(event));
        for m in messages{if matches!(m.graph_gesture_intent(),Message::GraphPress{id:i,..}if *i==id){seen=true;}send(app,m);}
    }
    assert!(seen&&Scope::capture(app).unwrap().start==id,"actual exterior card #{id}");
}
#[test]
fn actual_dense_warning_rail_glyph_collision_and_last_warning_drag(){
    let td=tempfile::tempdir().unwrap();let path=td.path().join("warning-gutter.nw");let db=ProjectDatabase::open(&path).unwrap();
    let chapter=db.create_page("Unchanged manuscript",PageKind::Page,None).unwrap();
    let space=db.create_space_file_verified(None).unwrap();let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
    let board_title=format!("港口の物語 {} BOARD-END 東京都","世界地図MixedArchive ".repeat(24));
    let full_title=format!("世界地図の入口 {} ROOT-END 唯一", "物語MixedScene ".repeat(31));
    db.update_page(space,&PagePatch{title:Some(board_title.clone()),..Default::default()}).unwrap();
    let a=db.create_board_card(board,&full_title,"scene",60.,60.).unwrap();
    let b=db.create_board_card(board,&full_title,"scene",60.,420.).unwrap();
    for(id,body)in [(a,"EAST_EXACT 東の門"),(b,"WEST_EXACT 西の門")]{db.update_board_card(id,&BoardCardPatch{content:Some(body.into()),..Default::default()}).unwrap();}
    for (root,side,y) in [(a,"EAST",60.),(b,"WEST",420.)]{
        let choice=db.create_board_card(board,&format!("{side} decision"),"choice",500.,y).unwrap();
        db.update_board_card(choice,&BoardCardPatch{content:Some(format!("{side} choose / 選択")),..Default::default()}).unwrap();
        db.create_board_connection(board,root,choice,&ConnectionSpec{connection_type:"next".into(),..Default::default()}).unwrap();
        for(i,direction)in ["North 北","South 南"].iter().enumerate(){
            let end=db.create_board_card(board,&format!("{side} {direction} ending"),"ending",1000.,y+i as f64*160.).unwrap();
            db.update_board_card(end,&BoardCardPatch{content:Some(format!("{side} {direction} RESULT")),..Default::default()}).unwrap();
            db.create_board_connection(board,choice,end,&ConnectionSpec{connection_type:"choice".into(),label:format!("{side} {direction}"),..Default::default()}).unwrap();
        }
    }
    let mut last_id=0;
    for i in 0..18{last_id=db.create_board_card(board,&format!("Unused {i:02} / 別の場面"),"ending",60.+(i%4) as f64*440.,900.+(i/4) as f64*230.).unwrap();}
    let short_space=db.create_space_file_verified(None).unwrap();let short_board:i64=db.get_page(short_space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
    db.update_page(short_space,&PagePatch{title:Some("Short board".into()),..Default::default()}).unwrap();
    let short_end=db.create_board_card(short_board,"Short ending","ending",60.,60.).unwrap();
    db.update_board_card(short_end,&BoardCardPatch{content:Some("Short original text".into()),..Default::default()}).unwrap();
    let invalid=db.create_board_card(short_board,"Missing route","scene",500.,60.).unwrap();
    let zero_space=db.create_space_file_verified(None).unwrap();let zero_board:i64=db.get_page(zero_space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
    db.update_page(zero_space,&PagePatch{title:Some("No warnings".into()),..Default::default()}).unwrap();
    let zero=db.create_board_card(zero_board,"Done","ending",60.,60.).unwrap();
    let original=(db.get_page(space).unwrap(),db.get_page(chapter).unwrap(),db.list_board_cards(board).unwrap(),db.list_board_connections(board).unwrap(),db.list_story_variables(board).unwrap());
    let expected=renpy::compile_saved_board(&db,board,a,EntryMode::Standalone).unwrap();assert_eq!(expected.warnings.len(),22);
    assert_eq!(expected.text.as_bytes().len(),501,"same exact Audit68 root script fixture");
    let prior=is_dark();struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}let _restore=Restore(prior);
    let baseline=std::env::var_os("WW_WARNING_BASELINE").is_some();let mut all_collisions=0;
    for(locale,dark)in [(Locale::Ru,true),(Locale::En,false),(Locale::ZhHans,true),(Locale::Ja,false),(Locale::Es,true)]{
        let tag=format!("{}-{}",locale.code(),if dark{"dark"}else{"light"});
        settings::with_test_file(td.path().join(format!("{tag}.json")),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,SZ.width,SZ.height));
            app.settings.language=locale;app.settings.dark=dark;set_dark_mode(dark);app.open_path(path.clone());app.show_pages=true;app.show_world=true;app.open_file_after_save(space);
            let mut tree=Tree::empty();select_native(&mut app,&mut tree,a);let changes=app.project.as_ref().unwrap().db.connection().total_changes();
            menu_modal(&mut app,&mut tree,None);let d=app.vn_export.dialog.as_ref().unwrap();
            assert_eq!(d.scope.start,a);assert_eq!(d.script,expected);assert_eq!(d.warning_texts.len(),22);
            let last=d.warning_texts.last().unwrap().clone();assert!(last.contains(&format!("#{last_id}"))&&last.contains("Unused 17"));
            let top=warning_paint(&app,&mut tree,mouse::Cursor::Unavailable,&format!("{tag}-top"));
            let rail=top.rail.expect("actual 160px opaque track");let thumb=top.thumb.expect("actual scrollbar thumb");
            assert!(top.glyphs>0&&top.missing==0&&top.last_visible_rows==0);
            let at=thumb.center();warning_event(&mut app,&mut tree,at,mouse::Event::CursorMoved{position:at});
            let hovered=warning_paint(&app,&mut tree,mouse::Cursor::Available(at),&format!("{tag}-hover"));
            assert_eq!(hovered.rail,Some(rail));assert_eq!(hovered.thumb,Some(thumb));assert_eq!(hovered.buttons,top.buttons);
            let inside=Point::new(rail.x-200.,rail.center_y());
            warning_event(&mut app,&mut tree,inside,mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:-190.}});
            let middle=warning_paint(&app,&mut tree,mouse::Cursor::Unavailable,&format!("{tag}-middle"));
            let middle_thumb=middle.thumb.unwrap();assert!(middle_thumb.y>thumb.y&&middle.labels!=top.labels);assert_eq!(middle.buttons,top.buttons);
            let start=middle_thumb.center();let end=Point::new(start.x,rail.y+rail.height-1.);
            warning_event(&mut app,&mut tree,start,mouse::Event::CursorMoved{position:start});
            warning_event(&mut app,&mut tree,start,mouse::Event::ButtonPressed(mouse::Button::Left));
            warning_event(&mut app,&mut tree,end,mouse::Event::CursorMoved{position:end});
            warning_event(&mut app,&mut tree,end,mouse::Event::ButtonReleased(mouse::Button::Left));
            let bottom=warning_paint(&app,&mut tree,mouse::Cursor::Unavailable,&format!("{tag}-bottom"));
            assert!(bottom.thumb.unwrap().y>middle_thumb.y);
            assert!(bottom.labels.contains(&last)&&bottom.last_rows>0&&bottom.last_rows==bottom.last_visible_rows,"last warning after actual drag {bottom:?}");
            assert_eq!(bottom.buttons,top.buttons);
            for p in [&top,&middle,&bottom]{
                assert!(p.glyphs>0&&p.missing==0);all_collisions+=p.collisions;
                if !baseline{assert_eq!(p.collisions,0,"warning glyphs intersect actual opaque rail: {p:?}");assert!(p.max_right<=rail.x-1.0,"warning text must retain gutter: {p:?}");}
            }
            if locale==Locale::Ru{
                let request=native_save(&mut app,&mut tree);let out=td.path().join("root-one.rpy");
                send(&mut app,Message::VnExport(Action::Picked(request,Some(out.clone()))));
                let bytes=std::fs::read(&out).unwrap();assert_eq!(bytes,expected.text.as_bytes());
                save_evidence("root-one.rpy",&bytes);
            }else{native_cancel(&mut app,&mut tree);}
            assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),changes);
            if matches!(locale,Locale::Ru|Locale::En|Locale::Es){
                app.open_file_after_save(short_space);warning_select_exterior(&mut app,&mut tree,short_end);menu_modal(&mut app,&mut tree,None);
                let short=warning_paint(&app,&mut tree,mouse::Cursor::Unavailable,&format!("{tag}-short"));
                assert!(short.rail.is_none()&&short.labels.len()==1&&short.missing==0);native_cancel(&mut app,&mut tree);
                app.open_file_after_save(zero_space);warning_select_exterior(&mut app,&mut tree,zero);menu_modal(&mut app,&mut tree,None);
                let zero=warning_paint(&app,&mut tree,mouse::Cursor::Unavailable,&format!("{tag}-zero"));
                assert!(zero.rail.is_none()&&zero.labels.is_empty());native_cancel(&mut app,&mut tree);
                if locale==Locale::En{
                    app.open_file_after_save(short_space);warning_select_exterior(&mut app,&mut tree,invalid);menu_modal(&mut app,&mut tree,None);
                    assert!(!app.vn_export.open());assert!(app.display_notice(&app.status).contains(tr(locale,UiKey::CoreRenpyContinuationMissing)));
                    let failure=warning_paint(&app,&mut tree,mouse::Cursor::Unavailable,"en-invalid-no-continuation");assert!(failure.rail.is_none());
                }
            }
        });
    }
    eprintln!("total actual visible nonspace glyph hitboxes overlapping opaque warning rail={all_collisions}");
    if baseline{assert!(all_collisions>0,"baseline must reproduce real warning rail collision");}else{assert_eq!(all_collisions,0);}
    assert_eq!((db.get_page(space).unwrap(),db.get_page(chapter).unwrap(),db.list_board_cards(board).unwrap(),db.list_board_connections(board).unwrap(),db.list_story_variables(board).unwrap()),original);
    let reopened=ProjectDatabase::open(&path).unwrap();assert_eq!(reopened.list_board_cards(board).unwrap(),original.2);assert_eq!(reopened.list_board_connections(board).unwrap(),original.3);
}
