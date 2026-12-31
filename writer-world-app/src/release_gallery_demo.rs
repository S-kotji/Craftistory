//! Optional, synthetic release gallery, rendered by the actual application
//! view + Iced layout and TinySkia. No mocked windows, postprocessing or user
//! project data. All source art is original vector illustration.
use super::*;
use std::path::Path;
use iced::advanced::widget::Tree;
use writer_world_core::{
    board_adaptive::{AdaptiveFields,AdaptiveSlot,AdaptiveValue},
    board_fields::{BoardFields,DialogueLine,Participant,WorldSnapshot},
};
const VIEW:Size=Size::new(1920.,1080.);
fn send(a:&mut App,m:Message){let _=a.update(m);}
fn save(a:&App,out:&Path,name:&str) {
    let mut tree=Tree::empty();
    let p=toolbar_dropdown::tests::raster(a,&mut tree,VIEW,1.);
    assert_eq!((p.width(),p.height()),(1920,1080));
    toolbar_dropdown::tests::save_software_evidence(&p,out.join(format!("{name}.png")));
    eprintln!("gallery frame: {name}");
}
fn ready(a:&mut App){
    let w=a.main_window_opening.unwrap();
    send(a,Message::MainWindowOpened(w));
    send(a,Message::WindowResized(w,VIEW.width,VIEW.height));
}
fn world(db:&ProjectDatabase,art:&Path,category:i64,name:&str,image:&str,short:&str,desc:&str,extra:Value)->WorldObject{
    let id=db.create_world_object(category,name).unwrap();
    let asset=db.add_asset(art.join(format!("{image}.png"))).unwrap();
    db.update_world_object(id,&WorldObjectPatch{
        short_description:Some(short.into()),description:Some(desc.into()),
        image_path:Some(asset),extra_json:Some(extra.to_string()),..Default::default()
    }).unwrap();
    db.get_world_object(id).unwrap().unwrap()
}
fn card(db:&ProjectDatabase,board:i64,kind:&str,name:&str,content:&str,x:f64,y:f64,fields:BoardFields,json:Value)->i64{
    let id=db.create_board_card(board,name,kind,x,y).unwrap();
    let (width,height)=new_story_dimensions(kind).unwrap_or((276.,152.));
    db.update_board_card(id,&BoardCardPatch{
        width:Some(width),height:Some(height),content:Some(content.into()),
        extra_json:Some(fields.write(&json.to_string()).unwrap()),..Default::default()
    }).unwrap();
    id
}
fn edge(db:&ProjectDatabase,board:i64,src:i64,dst:i64,kind:&str,label:&str,sa:&str,ta:&str)->i64{
    db.create_board_connection(board,src,dst,&ConnectionSpec{
        connection_type:kind.into(),label:label.into(),source_anchor:sa.into(),target_anchor:ta.into()
    }).unwrap()
}
#[test]
#[ignore = "optional synthetic release screenshot capture; set WW_GALLERY_ART and WW_GALLERY_OUT"]
fn actual_release_gallery_lantern_coast() {
    // All ordinary test runs remain fast and side-effect-free.
    let Some(art)=std::env::var_os("WW_GALLERY_ART") else{return;};
    let art=PathBuf::from(art);
    let out=PathBuf::from(std::env::var_os("WW_GALLERY_OUT").expect("gallery output directory"));
    std::fs::create_dir_all(&out).unwrap();
    let tmp=tempfile::tempdir().unwrap();
    settings::with_test_file(tmp.path().join("settings.json"),||{
        let(mut first,_)=App::new_for_launch();
        ready(&mut first);
        assert!(first.setup_draft.as_ref().is_some_and(|d|d.first_run));
        let req=first.setup_draft.as_ref().unwrap().request;
        send(&mut first,Message::Setup(setup_ui::Action::Language(req,i18n::Locale::En)));
        send(&mut first,Message::Setup(setup_ui::Action::Theme(req,true)));
        send(&mut first,Message::Setup(setup_ui::Action::Accent(req,Some(0x3975B7))));
        save(&first,&out,"01-first-run");
        send(&mut first,Message::Setup(setup_ui::Action::Finish(req)));
        assert!(first.setup_draft.is_none());
        save(&first,&out,"02-start");
        drop(first);

        let path=tmp.path().join("The Lantern Coast.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let cats=db.list_categories().unwrap();
        let cat=|name:&str|cats.iter().find(|c|c.name==name).unwrap().id;
        let characters=cat("Персонажи");
        let locations=cat("Локации");
        let items=cat("Предметы");
        let orgs=cat("Организации");
        let mara=world(&db,&art,characters,"Mara Vale","mara","Cartographer of the coast","Mara maps the coastline by starlight. She brings a steady hand, a lantern and a promise to record what others overlook.",json!({"appearance":"Sea-green coat, brass compass, dark hair","personality":"Observant and quietly determined","motivation":"Recover the lost northern route","biography":"Apprentice cartographer from Amber Harbor","organizations":"Lantern Guild","relationships":"Orin Reed — mentor","participation":"Journey to Starfall Observatory"}));
        let orin=world(&db,&art,characters,"Orin Reed","orin","Keeper of the old lighthouse","Orin reads the tide from the windows of the observatory. He knows which paths remain dry after the moon rises.",json!({}));
        let lyra=world(&db,&art,characters,"Lyra Finch","lyra","Courier of the northern isles","A bright-eyed navigator who can find the smallest inlet from the deck of a passing sailboat.",json!({}));
        let harbor=world(&db,&art,locations,"Amber Harbor","harbor","A sheltered fishing port","The last safe harbor before the northern islands. On clear nights its lamps shine across the water.",json!({"geography":"Sheltered bay below the western cliffs","location_type":"Harbor town","atmosphere":"Morning mist, sea wind and warm lanterns","points_of_interest":"Tidal gate; old watch road"}));
        let observatory=world(&db,&art,locations,"Starfall Observatory","observatory","A lighthouse above the cliffs","The deserted observatory keeps a record of the tides and the first lantern of the coast.",json!({}));
        let lantern=world(&db,&art,items,"Tide Lantern","lantern","Guides the way after dark","A brass lantern with a warm flame. It was given to Mara by the lighthouse keepers.",json!({}));
        let guild=world(&db,&art,orgs,"Lantern Guild","guild","Coastal navigators","An association of cartographers, navigators and keepers who share their maps and observations.",json!({}));
        let manuscript=db.create_page("Manuscript",PageKind::Folder,None).unwrap();
        let chapter=db.create_page("01 · The first light",PageKind::Page,Some(manuscript)).unwrap();
        let chapter2=db.create_page("02 · A path across the tide",PageKind::Page,Some(manuscript)).unwrap();
        let notes=db.create_page("World notes",PageKind::Page,None).unwrap();
        let html=format!(
            r#"<h1 style="text-align:center;margin-bottom:8px;"><span style="font-size:26pt;font-family:'Georgia';color:#283E50;"><b>The Lantern Coast</b></span></h1>
<p style="text-align:center;margin-bottom:15px;"><span style="font-size:13pt;font-family:'Georgia';color:#527078;"><i>Chapter I — The first light</i></span></p>
<p style="text-align:center;margin-bottom:16px;"><img src="{}" width="520" height="292"></p>
<p style="margin-bottom:12px;">At the edge of Amber Harbor, Mara unfolded the chart her grandfather had drawn. The sea was quiet, and the old lighthouse shone gold against the waking sky.</p>
<p style="margin-bottom:12px;"><b>“Follow the lights,”</b> Orin said, handing her the brass lantern. “But listen to the tide. It remembers every path.”</p>
<p style="margin-bottom:12px;">She slipped the lantern into her coat and studied the marks on the <a href="writerworld-page://{}"><u>coastal chart</u></a>. Two roads led north: one along the cliffs, one through the harbor's narrow tidal gate.</p>
<p><i>The choice was hers.</i></p>"#,harbor.image_path,notes
        );
        db.update_page(chapter,&PagePatch{content:Some(html),..Default::default()}).unwrap();
        db.update_page(chapter2,&PagePatch{content:Some("<h1>A path across the tide</h1><p>Mara steps beyond the harbor gates. The first light leads her toward the cliffs.</p>".into()),..Default::default()}).unwrap();
        db.update_page(notes,&PagePatch{content:Some("<h1>Coastal notes</h1><p>Amber Harbor, the Lantern Guild, the tidal gate and Starfall Observatory are connected by the old watch road.</p>".into()),..Default::default()}).unwrap();

        let space=db.create_space_file_verified(None).unwrap();
        db.update_page(space,&PagePatch{title:Some("Story threads".into()),..Default::default()}).unwrap();
        let board=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse::<i64>().unwrap();
        let p_mara=Participant{id:1,object:WorldSnapshot::from_world("character",&mara).unwrap()};
        let p_orin=Participant{id:2,object:WorldSnapshot::from_world("character",&orin).unwrap()};
        let p_lyra=Participant{id:3,object:WorldSnapshot::from_world("character",&lyra).unwrap()};
        let scene=card(&db,board,"scene","The first light","The sky was pale gold above Amber Harbor. Mara unfolded the chart her grandfather had drawn, following the small ink marks along the coast.\n\nOrin held out a brass lantern. “The old lighthouse is waiting for its keeper. Follow the lights, but listen to the tide.”\n\nMara tucked the lantern into her coat. The first path was already visible beyond the harbor gates.",30.,38.,
            BoardFields{scene_image:Some(WorldSnapshot::from_world("location",&harbor).unwrap()),scene_participants:vec![p_mara.clone(),p_orin.clone(),p_lyra],..Default::default()},json!({}));
        let dialogue=card(&db,board,"dialogue","A keeper's promise","",428.,38.,
            BoardFields{dialogue_left:vec![p_mara.clone()],dialogue_right:vec![p_orin],dialogue_lines:vec![
                DialogueLine{speaker_id:1,text:"Which path is safest?".into()},
                DialogueLine{speaker_id:2,text:"Listen to the tide.".into()},
                DialogueLine{speaker_id:1,text:"Then let the lantern lead.".into()}
            ],..Default::default()},json!({}));
        let choice=card(&db,board,"choice","Choose the route","Two roads lead toward Starfall Observatory. The cliffs are longer but safe; the tidal gate opens only while the water is low. Which route will Mara take?",826.,64.,BoardFields::default(),json!({"choice_options":["Cliff road","Tidal gate"]}));
        let ending_a=card(&db,board,"ending","The stars awaken","Mara reaches the observatory at dusk.",1190.,34.,BoardFields::default(),json!({"ending_result":"The old lighthouse shines again."}));
        let ending_b=card(&db,board,"ending","The tide turns","Mara returns safely to Amber Harbor.",1190.,268.,BoardFields::default(),json!({"ending_result":"A new route is marked on the chart."}));
        let char_card=card(&db,board,"character","Mara Vale","A cartographer with a lantern.",32.,378.,
            BoardFields{portrait:Some(p_mara.object),..Default::default()},json!({}));
        let current=db.list_board_cards(board).unwrap().into_iter().find(|c|c.id==char_card).unwrap();
        let adaptive=AdaptiveFields{next_slot_id:3,slots:vec![
            AdaptiveSlot{slot_id:1,label:"Affiliation".into(),value:AdaptiveValue::World{world_object_id:guild.id}},
            AdaptiveSlot{slot_id:2,label:"Equipment".into(),value:AdaptiveValue::World{world_object_id:lantern.id}},
        ]};
        db.update_board_card(char_card,&BoardCardPatch{extra_json:Some(adaptive.write(&current.extra_json).unwrap()),..Default::default()}).unwrap();
        let loc=card(&db,board,"location","Starfall Observatory","The oldest lantern on the coast.",428.,378.,
            BoardFields{location_image:Some(WorldSnapshot::from_world("location",&observatory).unwrap()),..Default::default()},json!({}));
        let page=card(&db,board,"page","A page from the chart","",826.,378.,
            BoardFields{page_text:Some("When the tide falls, follow the lights along the northern shore.".into()),..Default::default()},json!({}));
        let note=card(&db,board,"note","Narrative note","The two routes reveal different sides of Mara's character.",1190.,500.,BoardFields::default(),json!({}));
        let e1=edge(&db,board,scene,dialogue,"next","","right","left");
        let e2=edge(&db,board,dialogue,choice,"next","","right","left");
        edge(&db,board,choice,ending_a,"choice","Cliff road","right","left");
        edge(&db,board,choice,ending_b,"choice","Tidal gate","right","left");
        edge(&db,board,char_card,loc,"next","Explores","right","left");
        // Decorative cards are intentionally independent of story execution.
        assert_ne!(page,note);
        let mut map=MapData::default();
        map.background_asset=db.add_asset(art.join("coast.png")).unwrap();
        let h=map.add_marker("Amber Harbor","location",147.,303.);
        let g=map.add_marker("Tidal Gate","location",393.,338.);
        let o=map.add_marker("Starfall Observatory","location",812.,284.);
        let m=map.add_marker("Lantern Guild","organization",215.,465.);
        let c=map.add_marker("North Watch","event",605.,143.);
        map.set_marker_color(&h,"#925fcc");
        map.set_marker_color(&g,"#B77C56");
        map.set_marker_color(&o,"#4A806F");
        map.set_marker_color(&m,"#7D669F");
        map.set_marker_color(&c,"#527EAB");
        map.add_connection_with_metadata(&h,&g,"Harbor road","#315D72",None).unwrap();
        map.add_connection_with_metadata(&g,&o,"Cliff trail","#315D72",None).unwrap();
        map.add_connection_with_metadata(&h,&m,"Guild path","#76556E",None).unwrap();
        map.add_connection_with_metadata(&g,&c,"Watch road","#315D72",None).unwrap();
        map.add_drawing(&[(484.,561.),(510.,578.),(540.,581.),(570.,567.),(594.,540.)]);
        map.drawings[0]["color"]=json!("#9B584B");
        let (map_file,_)=db.create_map_file_verified(None,Some(map.to_value())).unwrap();
        db.update_page(map_file,&PagePatch{title:Some("Coastal chart".into()),..Default::default()}).unwrap();
        drop(db);

        let(mut app,_)=App::new();
        app.settings.language=i18n::Locale::En;
        app.settings.dark=true;
        app.settings.map_guide_folded=true;
        app.settings.pages_visible=true;
        app.settings.world_visible=true;
        app.settings.world_gallery=true;
        app.settings.recent=vec![path.to_string_lossy().to_string()];
        app.show_pages=true;app.show_world=true;
        app.world_list_view=true;
        ready(&mut app);
        send(&mut app,Message::OpenRecent(path));
        assert!(app.project.is_some());
        app.expanded.insert(manuscript);
        send(&mut app,Message::CategorySelect(characters));
        send(&mut app,Message::TreeSelect(chapter));
        assert_eq!(app.active_tab(),TabKind::Editor);
        assert_eq!(app.project.as_ref().unwrap().page_id,chapter);
        save(&app,&out,"03-manuscript");
        send(&mut app,Message::ToggleMenu(Menu::Export));
        send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(2)));
        save(&app,&out,"04-export");
        send(&mut app,Message::ToggleMenu(Menu::Export));
        app.open_object_editor(mara.id);
        assert!(app.object_window);
        save(&app,&out,"05-world-object");
        // Deliberately close the read-only form before switching files.
        app.object_window=false;
        send(&mut app,Message::TreeSelect(space));
        assert_eq!(app.active_tab(),TabKind::Board);
        assert_eq!(app.graph_cards.len(),9);
        let _=toolbar_dropdown::tests::raster(&app,&mut Tree::empty(),VIEW,1.);
        app.finish_board_entry_fit();
        app.fit_board();
        save(&app,&out,"06-story-board");
        let _=app.start_board_preview(scene);
        assert!(matches!(app.board_preview,Some(BoardPreview::Reading{..})));
        save(&app,&out,"07-story-reader");
        let _=app.board_preview_step(e1);
        let _=app.board_preview_step(e2);
        if let Some(BoardPreview::Reading{session,..})=&app.board_preview{
            assert_eq!(session.frame().card_id,choice);
        }else{panic!("reader closed");}
        save(&app,&out,"08-story-choice");
        send(&mut app,Message::BoardPlayExit);
        send(&mut app,Message::TreeSelect(map_file));
        assert_eq!(app.active_tab(),TabKind::Map);
        assert_eq!(app.map.markers.len(),5);
        assert_eq!(app.map.connections.len(),4);
        let _=toolbar_dropdown::tests::raster(&app,&mut Tree::empty(),VIEW,1.);
        app.fit_map_content();
        save(&app,&out,"09-map");
        // Showcase a second interface language on the same saved project.
        app.settings.language=i18n::Locale::Ru;
        save(&app,&out,"10-map-ru");
    });
}
