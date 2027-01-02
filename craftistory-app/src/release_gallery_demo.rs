//! Optional, synthetic release gallery, rendered by the actual application
//! view + Iced layout and TinySkia. No mocked windows, postprocessing or user
//! project data. All source art is original vector illustration.
use super::*;
use std::path::Path;
use craftistory_core::document::Block;
use iced::advanced::widget::Tree;
use craftistory_core::{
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
        // A hyperlink's punctuation may wrap with its word, but must not
        // begin the new line as an independent style fragment.
        use craftistory_core::layout::{line_segments,LineSegment,PlacedItem};
        let doc=app.editor.document();let mut linked=String::new();let mut period_attached=false;
        for page in &app.layout.pages{for item in &page.items{
            let PlacedItem::Lines{block,lines}=item else{continue};
            let Block::Paragraph(para)=&doc.blocks[*block]else{continue};
            for line in lines{
                let mut visible=String::new();
                for seg in line_segments(para,line.start,line.end){
                    if let LineSegment::Text{text,style}=seg{
                        if style.link.as_deref()==Some(format!("writerworld-page://{notes}").as_str()){linked.push_str(&text);}
                        visible.push_str(&text);
                    }
                }
                if visible.contains("chart."){period_attached=true;}
                assert!(!visible.trim_start().starts_with(". Two roads"),"period on its own row: {visible:?}");
                if visible.contains("chart"){eprintln!("gallery authored hyperlink row: {visible:?}");}
            }
        }}
        assert_eq!(linked,"coastal chart");assert!(period_attached);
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


#[test]
fn actual_iced_rich_word_wrap_retains_caret_and_link_range() {
    use craftistory_core::{document::{Block,Document,CharStyle},editor::Position,layout::{DocumentLayout,LayoutConfig,TextMeasurer,line_atom_offsets,line_segments,LineSegment,PlacedItem}};
    let m=measurer();let style=CharStyle::default();
    let mut verified=0;
    for (prefix,word,punct,tail) in [("xxxx ","word","."," tail"),("дом ","карта",","," потом"),("甲乙丙丁 ","日本","。"," 末尾")] {
        let href="https://example.invalid/rich-word";
        let doc=Document::from_html(&format!("<p>{prefix}<a href=\"{href}\">{word}</a>{punct}{tail}</p>"));
        let plain=doc.plain_text();let stored=doc.to_html();
        let width=m.text_width(prefix,&style)+m.text_width(word,&style)+0.05;
        let layout=DocumentLayout::compute(&doc,LayoutConfig{page_width:width+40.,margin:20.,..Default::default()},&m);
        let Block::Paragraph(para)=&doc.blocks[0]else{panic!()};
        let lines=layout.pages.iter().flat_map(|p|p.items.iter()).filter_map(|i|match i{PlacedItem::Lines{block:0,lines}=>Some(lines.as_slice()),_=>None}).flatten().collect::<Vec<_>>();
        let chars=plain.chars().collect::<Vec<_>>();
        let rendered=lines.iter().map(|l|chars[l.start..l.end].iter().collect::<String>()).collect::<Vec<_>>();
        eprintln!("Iced measured width={width:.2} {rendered:?}");
        assert_eq!(rendered.concat(),plain);assert_eq!(rendered[0],prefix);
        assert!(rendered[1].starts_with(&format!("{word}{punct}")));assert!(lines.iter().all(|l|l.width<=l.avail+0.2));
        let linked=lines.iter().flat_map(|l|line_segments(para,l.start,l.end)).filter_map(|s|match s{LineSegment::Text{text,style}if style.link.as_deref()==Some(href)=>Some(text),_=>None}).collect::<String>();
        assert_eq!(linked,word);assert_eq!(doc.to_html(),stored);
        let word_start=prefix.chars().count();let line=lines[1];let offsets=line_atom_offsets(para,line,&m);
        for atom in word_start..=word_start+word.chars().count(){
            let x=line.x+offsets[atom-line.start];let observed=layout.position_at(&doc,&m,0,x,line.y+line.height*0.5).unwrap();
            assert_eq!(observed,Position{block:0,offset:atom});verified+=1;
        }
        let after=layout.caret(&doc,&m,Position{block:0,offset:word_start+word.chars().count()}).unwrap();
        assert_eq!(after.y,line.y);
    }
    assert!(verified>=14);
}

/// Disposable moved project and its same-stem resource folder; emulate the
/// exact relative string emitted by native Windows add_asset() without claiming
/// execution on Windows. The authoring directory is archived before opening.
#[test]
fn actual_open_moved_project_restores_owned_images_across_separators() {
    use std::{fs,path::PathBuf};
    let temp=tempfile::tempdir().unwrap();
    let mut missing=Vec::new();
    for suffix in ["cstory","nw","storyproj"] {
        for windows in [false,true] {
            let fixture=temp.path().join(format!("{suffix}-{windows}"));
            let original=fixture.join("Автор");
            let moved=fixture.join("移動した проект");
            fs::create_dir_all(&original).unwrap();
            let filename=format!("霧の城 Мир.{suffix}");
            let path=original.join(&filename);
            let image_path=original.join("портрет.png");
            let map_path=original.join("карта.png");
            image::RgbaImage::from_fn(64,96,|x,y|image::Rgba([(65+x)as u8,(35+y)as u8,185,255])).save(&image_path).unwrap();
            image::RgbaImage::from_fn(320,180,|x,y|image::Rgba([(55+x%80)as u8,(100+y%80)as u8,52,255])).save(&map_path).unwrap();
            let db=ProjectDatabase::open(&path).unwrap();
            let portrait_native=db.add_asset(&image_path).unwrap().replace('\\',"/");
            let landscape_native=db.add_asset(&map_path).unwrap().replace('\\',"/");
            let stored=|native:&str|if windows {native.replace('/',"\\")}else{native.to_owned()};
            let portrait=stored(&portrait_native);
            let landscape=stored(&landscape_native);
            let portrait_bytes=fs::read(&image_path).unwrap();
            let landscape_bytes=fs::read(&map_path).unwrap();
            // The import sources are not part of the backup.
            fs::remove_file(&image_path).unwrap();
            fs::remove_file(&map_path).unwrap();
            let category=db.list_categories().unwrap().into_iter().find(|c|c.name=="Персонажи").unwrap().id;
            let object=db.create_world_object(category,"Мира").unwrap();
            db.update_world_object(object,&WorldObjectPatch{
                image_path:Some(portrait.clone()),short_description:Some("Точный объект".into()),..Default::default()
            }).unwrap();
            let world=db.get_world_object(object).unwrap().unwrap();
            let chapter=db.create_page("Мир и карта",PageKind::Page,None).unwrap();
            let notes=db.create_page("Ссылка",PageKind::Page,None).unwrap();
            db.update_page(notes,&PagePatch{content:Some("<p>Другой текст</p>".into()),..Default::default()}).unwrap();
            let html=Document::from_html(&format!("<p>Рукопись <a href=\"writerworld-page://{notes}\">ссылка</a></p><p><img src=\"{landscape}\" width=\"320\" height=\"180\"></p>")).to_html();
            assert!(html.contains(&landscape),"fixture must store exact separator: {html}");
            db.update_page(chapter,&PagePatch{content:Some(html.clone()),..Default::default()}).unwrap();
            let space=db.create_space_file_verified(None).unwrap();
            let board=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse::<i64>().unwrap();
            let linked=card(&db,board,"character","Мира","",32.,32.,BoardFields::default(),json!({}));
            db.update_board_card(linked,&BoardCardPatch{linked_object_id:Some(Some(object)),linked_object_type:Some("world".into()),..Default::default()}).unwrap();
            let snapshot=card(&db,board,"character","Мира (снимок)","",400.,32.,BoardFields{portrait:Some(WorldSnapshot::from_world("character",&world).unwrap()),..Default::default()},json!({}));
            edge(&db,board,linked,snapshot,"next","link","right","left");
            let mut map=MapData::default();
            map.background_asset=landscape.clone();
            let marker=map.add_marker("Мира","character",100.,80.);
            assert!(map.set_marker_image(&marker,&portrait));
            map.markers[0].world_object_id=Some(object);
            let dest=map.add_marker("Город","location",210.,120.);
            map.add_connection(&marker,&dest,"Дорога").unwrap();
            let (map_file,_)=db.create_map_file_verified(None,Some(map.to_value())).unwrap();
            let pages=db.list_pages().unwrap();
            let cards=db.list_board_cards(board).unwrap();
            let edges=db.list_board_connections(board).unwrap();
            let map_raw=db.get_project_setting_raw(craftistory_core::map_model::SETTING_KEY).unwrap();
            drop(db);
            // Copy then archive the original pair so not even a stale absolute
            // handle can read the original authoring path.
            fs::create_dir(&moved).unwrap();
            fs::copy(&path,moved.join(&filename)).unwrap();
            let resources="霧の城 Мир_assets";
            fs::create_dir(moved.join(resources)).unwrap();
            for entry in fs::read_dir(original.join(resources)).unwrap() {
                let entry=entry.unwrap();fs::copy(entry.path(),moved.join(resources).join(entry.file_name())).unwrap();
            }
            fs::rename(&original,fixture.join("Архив автора")).unwrap();
            assert!(!original.exists());
            let moved_db=moved.join(&filename);
            assert_eq!(fs::read(moved.join(&portrait_native)).unwrap(),portrait_bytes);
            assert_eq!(fs::read(moved.join(&landscape_native)).unwrap(),landscape_bytes);
            settings::with_test_file(fixture.join("settings.json"),||{
                let mut launch=||{
                    let(mut app,_)=App::new();
                    app.settings.language=i18n::Locale::En;app.settings.dark=true;
                    app.settings.map_guide_folded=true;app.show_pages=true;app.show_world=true;
                    app.settings.recent=vec![moved_db.to_string_lossy().to_string()];
                    ready(&mut app);
                    send(&mut app,Message::OpenRecent(moved_db.clone()));
                    assert!(app.project.is_some());
                    assert_eq!(app.project.as_ref().unwrap().db.path(),moved_db);
                    app
                };
                let record=|missing:&mut Vec<String>,name:&str,handle:Option<&ImageHandle>,expected:&str,bytes:&[u8]|{
                    let correct=if let Some(ImageHandle::Path(_,p))=handle {
                        assert_eq!(p,&moved.join(expected),"must read copied resource only");
                        assert_eq!(fs::read(p).unwrap(),bytes);
                        true
                    }else{false};
                    eprintln!("portability {suffix} windows={windows} {name} visible={correct}");
                    if !correct {missing.push(format!("{suffix}/{windows}/{name}"));}
                };
                let check=|app:&mut App,missing:&mut Vec<String>,capture:bool|{
                    let out=if capture&&suffix=="cstory"{std::env::var_os("WW_PORTABILITY_FRAMES").map(PathBuf::from)}else{None};
                    let frame=|app:&App,name:&str|{
                        if let Some(out)=&out {fs::create_dir_all(out).unwrap();save(app,out,&format!("{}-{name}",if windows{"win"}else{"native"}));}
                    };
                    send(app,Message::CategorySelect(category));
                    send(app,Message::TreeSelect(chapter));
                    assert_eq!(app.active_tab(),TabKind::Editor);
                    record(missing,"manuscript",app.image_handles.get(&landscape),&landscape_native,&landscape_bytes);
                    record(missing,"world",app.object_images.get(&object),&portrait_native,&portrait_bytes);
                    frame(app,"manuscript");
                    send(app,Message::TreeSelect(space));
                    assert_eq!(app.active_tab(),TabKind::Board);
                    record(missing,"linked board",app.graph_image_handles.get(&linked).map(|p|&p.0),&portrait_native,&portrait_bytes);
                    record(missing,"typed board",app.graph_snapshot_images.get(&portrait).map(|p|&p.0),&portrait_native,&portrait_bytes);
                    assert_eq!(app.graph_cards,cards);assert_eq!(app.graph_edges,edges);
                    let _=toolbar_dropdown::tests::raster(app,&mut Tree::empty(),VIEW,1.);
                    app.finish_board_entry_fit();app.fit_board();
                    frame(app,"board");
                    send(app,Message::TreeSelect(map_file));
                    assert_eq!(app.active_tab(),TabKind::Map);
                    assert_eq!(app.map,map);
                    record(missing,"map background",app.map_image_handles.get(&landscape),&landscape_native,&landscape_bytes);
                    record(missing,"map marker",app.map_image_handles.get(&portrait),&portrait_native,&portrait_bytes);
                    let _=toolbar_dropdown::tests::raster(app,&mut Tree::empty(),VIEW,1.);
                    app.fit_map_content();frame(app,"map");
                    send(app,Message::TreeSelect(chapter));
                };
                let mut app=launch();check(&mut app,&mut missing,true);
                let req=app.begin_paste_request().unwrap();
                send(&mut app,Message::EditorPasteText(req,Some("Копия ✓ ".into())));
                let edited=app.editor.document().to_html();
                assert!(edited.contains(&landscape)&&edited.contains("Копия ✓"));
                send(&mut app,Message::Tool(Tool::Save));
                assert!(app.editor_dirty_since.is_none());
                drop(app);
                let mut app=launch();check(&mut app,&mut missing,false);
                assert_eq!(app.editor.document().to_html(),edited);
                let db=&app.project.as_ref().unwrap().db;
                let now=db.list_pages().unwrap();
                assert_eq!(now.iter().filter(|p|p.id!=chapter).collect::<Vec<_>>(),pages.iter().filter(|p|p.id!=chapter).collect::<Vec<_>>());
                assert_eq!(db.get_page(chapter).unwrap().unwrap().content,edited);
                assert_eq!(db.get_world_object(object).unwrap().unwrap(),world);
                assert_eq!(db.list_board_cards(board).unwrap(),cards);
                assert_eq!(db.list_board_connections(board).unwrap(),edges);
                assert_eq!(db.get_project_setting_raw(craftistory_core::map_model::SETTING_KEY).unwrap(),map_raw);
                assert_eq!(fs::read(moved.join(&portrait_native)).unwrap(),portrait_bytes);
                assert_eq!(fs::read(moved.join(&landscape_native)).unwrap(),landscape_bytes);
                assert_eq!(fs::read_dir(moved.join(resources)).unwrap().count(),2);
            });
        }
    }
    assert!(missing.is_empty(),"copied owned image handles missing: {missing:?}");
}
