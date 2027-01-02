//! Real Craftistory GraphCanvas paint and pointer evidence, using Iced/TinySkia.
//! All names, narrative snippets and procedural raster source images are
//! invented test fixtures. No screenshots of a mockup or other application.
use super::*;
use iced::advanced::{layout,renderer,widget::Tree,Widget};
use craftistory_core::board_fields::{BoardFields,BoardFieldTarget,DialogueLine,Participant,WorldSnapshot};

const LOGICAL: Size=Size::new(1760.,900.);
const ZOOM:f32=1.1;
const OFFSET:(f32,f32)=(13.,15.);
type Images=HashMap<String,(ImageHandle,(u32,u32))>;
type Thumbnails=HashMap<i64,(ImageHandle,(u32,u32))>;

fn card(id:i64,kind:&str,title:&str,content:&str,column:usize,row:usize,fields:BoardFields,json:Value)->BoardCard{
    // Historical B1/A3 authored fixtures retain exact earlier stored geometry.
    // The new-card gallery below creates actual current app defaults separately.
    let (width,height)=match kind{
        "scene"|"dialogue"=>(352.,230.),"condition"=>(256.,210.),"jump"=>(320.,168.),
        "hub"=>(220.,170.),"instruction"=>(256.,146.),"character"=>(310.,180.),
        "location"=>(270.,176.),"page"=>(320.,176.),"item"|"organization"=>(248.,152.),
        "craft"=>(300.,160.),"choice"=>(256.,178.),"ending"=>(220.,140.),_=>(240.,150.),
    };
    BoardCard{id,board_id:1,card_type:kind.into(),title:title.into(),content:content.into(),
        x:26.+column as f64*391., y:35.+row as f64*345.,width,height,
        extra_json:fields.write(&json.to_string()).unwrap(),..Default::default()}
}

fn snapshot(kind:&str,name:&str,file:&str,desc:&str)->WorldSnapshot{
    WorldSnapshot{kind:kind.into(),name:name.into(),short_description:desc.into(),
        description:desc.into(),image_path:format!("qa_assets/{file}.rgba"),..Default::default()}
}
fn participant(id:u64,name:&str,file:&str)->Participant{
    Participant{id,object:snapshot("character",name,file,"Тестовый персонаж")}
}
fn edge(id:i64,a:i64,b:i64,sa:&str,ta:&str,label:&str,kind:&str)->BoardConnection{
    BoardConnection{id,board_id:1,source_card_id:a,target_card_id:b,source_anchor:sa.into(),
        target_anchor:ta.into(),label:label.into(),connection_type:kind.into()}
}

// Distinct original procedural test illustrations. These are source image data,
// not a drawing of the interface. The actual board painter scales and places them.
fn portrait_art(index:u8)->(ImageHandle,(u32,u32)){
    let (w,h)=(88u32,118u32);
    let colors=[[86,118,148],[138,100,122],[68,129,117],[147,123,82],[94,105,155],[144,98,83],[74,115,111],[109,87,135]];
    let base=colors[index as usize%colors.len()];
    let mut rgba=Vec::<u8>::with_capacity((w*h*4) as usize);
    for y in 0..h{
        for x in 0..w{
            let (fx,fy)=(x as f32/w as f32,y as f32/h as f32);
            let ellipse=|cx:f32,cy:f32,rx:f32,ry:f32| ((fx-cx)/rx).powi(2)+((fy-cy)/ry).powi(2)<=1.;
            let shade=(14.*fy).round() as u8;
            let mut px=[base[0]+shade,base[1]+shade,base[2]+shade];
            if ellipse(0.5,0.94,0.41,0.44){px=[37+index*3,45+index*2,52+index*3];}
            if ellipse(0.5,0.42,0.245,0.275){px=[42+index*5,36+index*3,35+index*2];}
            if ellipse(0.5,0.46,0.18,0.215){px=[225,188-index*3,156-index*2];}
            if ellipse(0.435,0.455,0.018,0.015)||ellipse(0.565,0.455,0.018,0.015){px=[37,43,48];}
            if ellipse(0.5,0.55,0.044,0.009){px=[160,99,87];}
            if fy<0.33 && ellipse(0.5,0.40,0.23,0.23){px=[42+index*5,36+index*3,35+index*2];}
            rgba.extend_from_slice(&[px[0],px[1],px[2],255]);
        }
    }
    (ImageHandle::from_rgba(w,h,rgba),(w,h))
}
fn landscape_art(night:bool)->(ImageHandle,(u32,u32)){
    let (w,h)=(180u32,100u32);
    let mut rgba=Vec::<u8>::with_capacity((w*h*4) as usize);
    for y in 0..h{
        for x in 0..w{
            let (fx,fy)=(x as f32/w as f32,y as f32/h as f32);
            let hill_a=0.55-0.18*(fx*13.).sin();
            let hill_b=0.68-0.13*((fx+0.22)*19.).cos();
            let sky=if night{[48,62,100]}else{[137,190,209]};
            let back=if night{[54,77,93]}else{[104,149,150]};
            let front=if night{[39,60,67]}else{[74,116,96]};
            let path=if night{[127,136,135]}else{[193,171,126]};
            let mut px=if fy>hill_b{front}else if fy>hill_a{back}else{sky};
            if (fx-0.73).powi(2)+(fy-0.21).powi(2)<0.004 {px=[246,224,153];}
            if fy>0.67 && (fx-(0.43+(fy-0.67)*0.55)).abs()<0.035+(fy-0.67)*0.14{px=path;}
            rgba.extend_from_slice(&[px[0],px[1],px[2],255]);
        }
    }
    (ImageHandle::from_rgba(w,h,rgba),(w,h))
}
fn symbol_art(key:bool)->(ImageHandle,(u32,u32)){
    let (w,h)=(80u32,80u32);let mut data=Vec::<u8>::with_capacity((w*h*4) as usize);
    for y in 0..h{
        for x in 0..w{
            let (fx,fy)=(x as f32/w as f32,y as f32/h as f32);
            let mut px=if key{[67,84,89]}else{[43,66,92]};
            if key{
                if ((fx-0.35).powi(2)+(fy-0.34).powi(2)<0.027 && (fx-0.35).powi(2)+(fy-0.34).powi(2)>0.008)
                    || (fy>0.40&&fy<0.48&&fx>0.39&&fx<0.78)
                    || (fy>0.47&&fy<0.60&&((fx>0.60&&fx<0.66)||(fx>0.72&&fx<0.78))){px=[242,204,120];}
            }else if (fx-0.5).abs()+(fy-0.5).abs()<0.33 && (fx-0.5).abs()+(fy-0.5).abs()>0.25{
                px=[229,225,199];
            }else if (fx-0.5).abs()<0.055 && fy>0.33&&fy<0.67{px=[229,225,199];}
            data.extend_from_slice(&[px[0],px[1],px[2],255]);
        }
    }
    (ImageHandle::from_rgba(w,h,data),(w,h))
}
// Optional exact artwork from the selected local HTML's inline vector
// illustrations, rendered to PNG by Chromium for like-for-like visual QA.
// This is test-only, is never shipped as a project asset and has no fallback
// on an explicitly requested bad fixture path.
fn reference_art(name:&str, fallback:impl FnOnce()->(ImageHandle,(u32,u32)))->(ImageHandle,(u32,u32)){
    let Some(dir)=std::env::var_os("WW_BOARD_REFERENCE_ART") else {return fallback();};
    let path=PathBuf::from(dir).join(format!("{name}.png"));
    let rgba=::image::open(&path).unwrap_or_else(|e|panic!("could not read QA image {path:?}: {e}")).into_rgba8();
    let (w,h)=rgba.dimensions();
    (ImageHandle::from_rgba(w,h,rgba.into_raw()),(w,h))
}
fn fixture_images()->Images{
    let mut images=Images::new();
    for i in 0..8u8{images.insert(format!("qa_assets/p{i}.rgba"),reference_art(&format!("p{i}"),||portrait_art(i)));}
    images.insert("qa_assets/land-a.rgba".into(),reference_art("pass",||landscape_art(false)));
    images.insert("qa_assets/land-b.rgba".into(),reference_art("valley",||landscape_art(true)));
    images.insert("qa_assets/key.rgba".into(),reference_art("key",||symbol_art(true)));
    images.insert("qa_assets/emblem.rgba".into(),reference_art("guild",||symbol_art(false)));images
}

fn story()->(Vec<BoardCard>,Vec<BoardConnection>){
    let people:Vec<_>=["Лира","Марек","Эва","Рэй","Нери","Том","Кира","Фин"].iter().enumerate()
        .map(|(i,name)|participant((i+1) as u64,name,&format!("p{i}"))).collect();
    let day=snapshot("location","Северный перевал","land-a","Горная дорога");
    let night=snapshot("location","Тихая долина","land-b","Ночная стоянка");
    let key=snapshot("item","Старинный ключ","key","Открывает ворота обсерватории");
    let mut scene=BoardFields::default();
    scene.scene_image=Some(day.clone());scene.scene_participants=people.clone();
    let mut dialogue=BoardFields::default();
    dialogue.dialogue_left=vec![people[0].clone()];dialogue.dialogue_right=vec![people[1].clone(),people[2].clone()];
    dialogue.dialogue_lines=vec![
        DialogueLine{speaker_id:1,text:"Ворота заперты.".into()},
        DialogueLine{speaker_id:2,text:"У меня есть ключ.".into()},
        DialogueLine{speaker_id:3,text:"Тогда идём!".into()},
    ];
    let condition=BoardFields{condition_context:Some(key),..Default::default()};
    let transition=BoardFields{transition_from:Some(day.clone()),transition_to:Some(night.clone()),..Default::default()};
    let hub=BoardFields{hub_context:Some(night),..Default::default()};
    let cards=vec![
        card(1,"scene","Сцена: у перевала","Отряд подходит к запертым воротам.",0,0,scene,json!({})),
        card(2,"dialogue","Разговор у ворот","",1,0,dialogue,json!({})),
        card(3,"choice","Что сделать?","",2,0,BoardFields::default(),json!({"choice_options":["Открыть ворота","Осмотреть замок","Уйти"]})),
        card(4,"condition","Условие: есть ключ?","",3,0,condition,json!({"condition_expression":"Есть ключ?"})),
        card(5,"jump","Переход между локациями","Герои спускаются с перевала.",0,1,transition,json!({"jump_note":"Спуск в долину"})),
        card(6,"hub","Перекрёсток","",1,1,hub,json!({})),
        card(7,"instruction","Действие","",2,1,BoardFields::default(),json!({"instruction_expression":"Открыть ворота","instruction_note":"Продолжение сюжета"})),
        card(8,"ending","Финал: новый путь","Отряд проходит ворота.",3,1,BoardFields::default(),json!({"ending_result":"Отряд проходит ворота."})),
    ];
    let edges=vec![
        edge(1,1,2,"right","left","","next"),
        edge(2,2,3,"right","left","","next"),
        edge(3,3,4,board_cards::CHOICE_ROW_ANCHOR,"left","Открыть ворота","choice"),
        edge(4,4,8,"right","top","","false"),
        edge(5,5,6,"right","left","","jump"),
        edge(6,6,7,"right","left","","next"),
        edge(7,7,8,"right","left","","next"),
        edge(8,4,7,"left","top","","true"),
    ];(cards,edges)
}
fn materials()->(Vec<BoardCard>,Thumbnails){
    let mut thumbnails=Thumbnails::new();
    thumbnails.insert(13,reference_art("key",||symbol_art(true)));
    thumbnails.insert(14,reference_art("guild",||symbol_art(false)));
    if std::env::var_os("WW_BOARD_REFERENCE_ART").is_some(){
        thumbnails.insert(15,reference_art("lantern",||symbol_art(false)));
    }
    let cards=vec![
        card(11,"character","Лира","Проводник северных дорог. Хорошо знает горные тропы.",0,0,BoardFields{portrait:Some(snapshot("character","Лира","p0","Тестовый портрет")),..Default::default()},json!({})),
        card(12,"location","Северный перевал","Дорога к обсерватории.",1,0,BoardFields{location_image:Some(snapshot("location","Перевал","land-a","Тестовый пейзаж")),..Default::default()},json!({})),
        card(13,"item","Старинный ключ","Отпирает ворота.",2,0,BoardFields::default(),json!({"item_type":"Ключ","rarity":"Редкий","properties":"Пропуск в обсерваторию"})),
        card(14,"organization","Гильдия картографов","Составляет карты горных земель.",3,0,BoardFields::default(),json!({})),
        card(15,"craft","Дорожный фонарь","",0,1,BoardFields::default(),json!({"ingredients":[{"name":"Медь","quantity":2},{"name":"Стекло","quantity":1},{"name":"Масло","quantity":3}],"result_name":"Фонарь"})),
        card(16,"page","Письмо проводника","",1,1,BoardFields{page_text:Some("«Если идёте северной дорогой, ищите огни у тихой долины. Не отходите от тропы после заката.»".into()),..Default::default()},json!({})),
        card(17,"note","Заметка автора","Проверить, когда отряд узнаёт о ключе.",2,1,BoardFields::default(),json!({})),
        card(18,"line","Старая реплика","",3,1,BoardFields::default(),json!({"speaker":"Лира","dialogue_text":"Нас ждут."})),
    ];(cards,thumbnails)
}
fn empty()->Vec<BoardCard>{
    let f=BoardFields::default();
    let mut cards=vec![
        card(21,"dialogue","Новый диалог","",0,0,f.clone(),json!({})),
        card(22,"dialogue","Один участник","",1,0,BoardFields{dialogue_left:vec![participant(1,"Лира","p0")],..Default::default()},json!({})),
        card(23,"scene","Новая сцена","",2,0,f.clone(),json!({})),
        card(24,"condition","Новое условие","",3,0,f.clone(),json!({})),
        card(25,"jump","Новый переход","",0,1,f.clone(),json!({})),
        card(26,"hub","Новый хаб","",1,1,f.clone(),json!({})),
        card(27,"choice","Новый выбор","",2,1,f.clone(),json!({})),
        card(28,"location","Новая локация","",3,1,f.clone(),json!({})),
        card(29,"character","Новый персонаж","",0,2,f.clone(),json!({})),
        card(30,"page","Новая страница","",1,2,f.clone(),json!({})),
        card(31,"note","Новая заметка","",2,2,f.clone(),json!({})),
        card(32,"instruction","Новое действие","",3,2,f,json!({})),
    ];
    for (i,c) in cards.iter_mut().enumerate(){c.y=35.+(i/4) as f64*263.;} cards
}
// Additional empty cards not covered in the original empty-story fixture.
fn empty_materials()->Vec<BoardCard>{
    [
        (33,"item","Новый предмет"),
        (34,"organization","Новая организация"),
        (35,"craft","Новый крафт"),
        (36,"ending","Новый финал"),
    ].into_iter().enumerate().map(|(i,(id,kind,title))|
        card(id,kind,title,"",i,0,BoardFields::default(),json!({}))).collect()
}
fn program<'a>(cards:&'a[BoardCard],edges:&'a[BoardConnection],viewport:&'a std::cell::Cell<Option<Size>>,
    thumbs:&'a Thumbnails,images:&'a Images,multi:&'a HashSet<i64>)->GraphCanvas<'a>{
    GraphCanvas{locale:crate::i18n_catalog::current_locale(),cards,edges,selected:None,zoom:ZOOM,viewport,offset:OFFSET,
        pan_active:false,native_surface:None,image_handles:thumbs,snapshot_images:images,adaptive_displays:&board_adaptive_canvas::EMPTY_DISPLAYS,dragged_world_kind:None,port_from:None,port_pointer:None,
        port_anchor:None,choice_label:None,pending_target_anchor:None,drag_active:false,link_mode:false,
        selected_edge:None,multi,band:None}
}
fn render(graph:GraphCanvas<'_>,theme:&Theme,dpi:f32,cursor:mouse::Cursor)->tiny_skia::Pixmap{
    render_at(graph,theme,dpi,cursor,LOGICAL)
}
fn render_at(graph:GraphCanvas<'_>,theme:&Theme,dpi:f32,cursor:mouse::Cursor,logical:Size)->tiny_skia::Pixmap{
    // Same clipped_canvas wrapper as production board_workspace, and same
    // renderer's widget draw and physical DPI path as software_canvas_dpi_tests.
    let element:Element<'_,Message>=crate::clipped_canvas::ordered_clipped_canvas_with_viewport(graph,GraphCanvas::draw_clipped);
    let bounds=Rectangle::with_size(logical);
    let mut renderer=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
    let mut tree=Tree::new(element.as_widget());
    let node=element.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(logical,logical));
    element.as_widget().draw(&tree,&mut renderer,theme,&renderer::Style::default(),iced::advanced::Layout::new(&node),cursor,&bounds);
    let Renderer::Secondary(mut skia)=renderer else{panic!("TinySkia wasn't selected")};
    let size=Size::new((logical.width*dpi).round() as u32,(logical.height*dpi).round() as u32);
    let mut pixels=tiny_skia::Pixmap::new(size.width,size.height).unwrap();
    let mut mask=tiny_skia::Mask::new(size.width,size.height).unwrap();
    let viewport=iced::advanced::graphics::Viewport::with_physical_size(size,dpi as f64);
    skia.draw::<&str>(&mut pixels.as_mut(),&mut mask,&viewport,&[bounds],Color::WHITE,&[]);
    pixels
}
fn pix(p:&tiny_skia::Pixmap,x:u32,y:u32)->[u8;4]{
    let start=((y*p.width()+x)*4) as usize;
    p.data()[start..start+4].try_into().unwrap()
}
fn pixel_model(p:&tiny_skia::Pixmap,card:&BoardCard,x:f32,y:f32,dpi:f32)->[u8;4]{
    let q=graph_model_to_screen(Point::new(card.x as f32+x,card.y as f32+y),ZOOM,OFFSET);
    pix(p,(q.x*dpi).round() as u32,(q.y*dpi).round() as u32)
}
/// Check the actual raster at independent expected icon arm coordinates.
/// The threshold is channel-order independent and deliberately ignores a
/// screenshot's color swizzle: a blank light slot cannot satisfy these checks.
fn assert_ink_near(frame:&tiny_skia::Pixmap,c:&BoardCard,x:f32,y:f32,dpi:f32,label:&str){
    let at=graph_model_to_screen(Point::new(c.x as f32+x,c.y as f32+y),ZOOM,OFFSET);
    let (cx,cy)=((at.x*dpi).round() as i32,(at.y*dpi).round() as i32);
    let present=(-1..=1).any(|dy|(-1..=1).any(|dx|{
        let p=pix(frame,(cx+dx) as u32,(cy+dy) as u32);
        p[..3].iter().all(|v|*v<195)
    }));
    assert!(present,"missing painted {label} on {}: {x},{y}, DPI {dpi}",c.title);
}
fn assert_cross(frame:&tiny_skia::Pixmap,c:&BoardCard,x:f32,y:f32,arm:f32,dpi:f32){
    // Separate arm samples prove both horizontal and vertical strokes existed,
    // not merely a dark pixel or the icon's intersection.
    for (dx,dy) in [(arm,0.),(-arm,0.),(0.,arm),(0.,-arm)]{
        assert_ink_near(frame,c,x+dx,y+dy,dpi,"plus arm");
    }
}
fn rgb_matches(p:[u8;4],rgb:[u8;3],tol:u8)->bool{
    let matches=|v:[u8;3]| p[0].abs_diff(v[0])<=tol && p[1].abs_diff(v[1])<=tol && p[2].abs_diff(v[2])<=tol;
    matches(rgb)||matches([rgb[2],rgb[1],rgb[0]])
}
fn assert_light_near(frame:&tiny_skia::Pixmap,c:&BoardCard,x:f32,y:f32,dpi:f32,label:&str){
    let at=graph_model_to_screen(Point::new(c.x as f32+x,c.y as f32+y),ZOOM,OFFSET);
    let (cx,cy)=((at.x*dpi).round() as i32,(at.y*dpi).round() as i32);
    let present=(-1..=1).any(|dy|(-1..=1).any(|dx|{
        let p=pix(frame,(cx+dx) as u32,(cy+dy) as u32);
        if board_cards::contrast_ratio(Color::BLACK,pal_accent())>=board_cards::contrast_ratio(Color::WHITE,pal_accent()){p[..3].iter().all(|v|*v<80)}else{p[..3].iter().all(|v|*v>185)}
    }));
    assert!(present,"missing light {label} on {}: {x},{y}, DPI {dpi}",c.title);
}
fn assert_flag(frame:&tiny_skia::Pixmap,c:&BoardCard,dark:bool,dpi:f32){
    let w=card_size(c).width;
    // A3: left-facing blue rectangular flag occupying the reserved top
    // of the model rectangle, pole continues to the straight card edge.
    let p=pixel_model(frame,c,w-7.,6.,dpi);
    assert!(rgb_matches(p,accent_rgb(pal_accent()),7),
        "A3 flag missing or wrong palette: {p:?}, dark={dark}, DPI={dpi}");
    let at=graph_model_to_screen(Point::new(c.x as f32+w-1.,c.y as f32+18.),ZOOM,OFFSET);
    let (cx,cy)=((at.x*dpi).round() as i32,(at.y*dpi).round() as i32);
    let expected=accent_rgb(board_cards::board_accent());
    assert!((-1..=1).any(|dx|rgb_matches(pix(frame,(cx+dx) as u32,cy as u32),expected,18)),
        "A3 right pole missing in canvas gap");
}
fn accent_rgb(c:Color)->[u8;3]{[(c.r*255.).round() as u8,(c.g*255.).round() as u8,(c.b*255.).round() as u8]}
fn assert_atlas_palette(frame:&tiny_skia::Pixmap,label:&str,cards:&[BoardCard],dpi:f32){
    let sample=|i:usize,x:f32,y:f32,rgb:[u8;3],what:&str|{
        let p=pixel_model(frame,&cards[i],x,y,dpi);
        assert!(rgb_matches(p,rgb,7),"selected {what} palette missing: {:?} on {}",p,cards[i].title);
    };
    match label {
        "story"=>{
            sample(0,4.,200.,[251,250,246],"B1 paper");
            sample(0,176.,2.5,[251,250,246],"clean B1 scene header (no detached accent stripe)");
            // The branch labels are deliberately separate green/red beds.
            sample(3,25.,190.,[220,234,225],"B1 yes branch");
            sample(3,231.,190.,[241,223,217],"B1 no branch");
            // The chosen branch is a painted vector check, not an unsupported
            // Unicode glyph. Samples on both strokes must contrast with the bed.
            assert_ink_near(frame,&cards[3],51.,193.,dpi,"B1 yes check first stroke");
            assert_ink_near(frame,&cards[3],55.,190.,dpi,"B1 yes check second stroke");
            if std::env::var_os("WW_BOARD_REFERENCE_ART").is_some(){
                // Ref art is opaque; both sides of the filled hub banner must
                // contain actual illustrated pixels, not the former pale bars.
                for (x,y) in [(14.,125.),(card_size(&cards[5]).width-14.,125.)]{
                    let p=pixel_model(frame,&cards[5],x,y,dpi);
                    assert!(p[..3].iter().any(|v|*v<180)&&!rgb_matches(p,[231,236,232],7),"hub banner still letterboxed: {p:?}");
                }
            }
        }
        "materials"=>{
            sample(5,20.,100.,accent_rgb(pal_accent()),"B1 document spine");
            sample(6,card_size(&cards[6]).width-12.,card_size(&cards[6]).height-14.,[251,250,246],"neutral note paper");
            if std::env::var_os("WW_BOARD_REFERENCE_ART").is_some(){
                for x in [9.,card_size(&cards[1]).width-9.]{
                    let p=pixel_model(frame,&cards[1],x,30.,dpi);
                    assert!(p[..3].iter().any(|v|*v<180)&&!rgb_matches(p,[231,236,232],7),"location banner still letterboxed: {p:?}");
                }
            }
        }
        "empty"=>{
            sample(9,20.,100.,accent_rgb(pal_accent()),"B1 empty document spine");
            sample(10,card_size(&cards[10]).width-12.,card_size(&cards[10]).height-14.,[251,250,246],"neutral empty note paper");
        }
        _=>{}
    }
}
fn assert_icon_pixels(frame:&tiny_skia::Pixmap,label:&str,cards:&[BoardCard],dark:bool,dpi:f32){
    match label{
        "empty"=>{
            // These fixed fixture coordinates derive from the agreed sketches,
            // not from the production's private slot_layout/stripe helpers.
            for (i,x,y) in [
                (0,67.,73.4),(1,285.,73.4),(2,95.3,84.45),(2,264.28,84.45),
                (3,128.,97.),(4,64.4,75.),(4,255.6,75.),(5,110.,138.55),
                (7,135.,38.84),(8,70.,80.),
            ] {assert_cross(frame,&cards[i],x,y,4.,dpi);}
            assert_ink_near(frame,&cards[4],160.,75.,dpi,"transition shaft");
            assert_light_near(frame,&cards[9],32.,29.05,dpi,"document upper rule");
            assert_light_near(frame,&cards[9],32.,36.18,dpi,"document lower rule");
        }
        "story"=>{
            assert_cross(frame,&cards[0],334.5,15.,1.8,dpi);
            assert_cross(frame,&cards[1],132.,73.4,4.,dpi);
            assert_cross(frame,&cards[1],206.,73.4,4.,dpi);
            assert_ink_near(frame,&cards[4],160.,75.,dpi,"populated transition shaft");
            assert_flag(frame,&cards[7],dark,dpi);
        }
        "materials"=>{
            assert_ink_near(frame,&cards[4],174.,96.,dpi,"recipe arrow shaft");
            assert_light_near(frame,&cards[5],32.,29.05,dpi,"document upper rule");
            assert_light_near(frame,&cards[5],32.,36.18,dpi,"document lower rule");
        }
        "empty-materials"=>{
            assert_ink_near(frame,&cards[2],174.,96.,dpi,"empty recipe arrow shaft");
            assert_flag(frame,&cards[3],dark,dpi);
        }
        _=>panic!("unexpected fixture {label}"),
    }
}
/// Detect the backend order from the known non-gray dark canvas. Only the
/// PNG export is normalized: raw raster/hit-test assertions and all production
/// palettes remain unchanged. Fail rather than assuming a swizzle.
fn detect_png_swizzle(frame:&tiny_skia::Pixmap)->bool{
    match pix(frame,3,3){
        [25,30,39,255]=>false,
        [39,30,25,255]=>true,
        other=>panic!("Unexpected raw dark canvas palette: {other:?}"),
    }
}
fn save_capture(frame:&tiny_skia::Pixmap,path:PathBuf,swap_rb:bool,dark:bool){
    let mut copy=tiny_skia::Pixmap::from_vec(frame.data().to_vec(),tiny_skia::IntSize::from_wh(frame.width(),frame.height()).unwrap()).unwrap();
    if swap_rb{for px in copy.data_mut().chunks_exact_mut(4){px.swap(0,2);}}
    assert_eq!(pix(&copy,3,3),if dark{[25,30,39,255]}else{[242,242,242,255]},"PNG palette normalization failed");
    copy.save_png(path).unwrap();
}
fn assert_geometry(cards:&[BoardCard]){
    for (i,c) in cards.iter().enumerate(){
        let size=card_size(c);
        let at=graph_model_to_screen(Point::new(c.x as f32,c.y as f32),ZOOM,OFFSET);
        assert!(at.x>=0.&&at.y>=0.&&at.x+size.width*ZOOM<LOGICAL.width&&at.y+size.height*ZOOM<LOGICAL.height,"outside viewport: {}",c.title);
        let model=Rectangle::new(Point::new(c.x as f32,c.y as f32),size);
        assert!(cards[i+1..].iter().all(|other|!model.intersects(&Rectangle::new(Point::new(other.x as f32,other.y as f32),card_size(other)))),"overlap: {}",c.title);
    }
}
fn assert_click(graph:&GraphCanvas<'_>,card:&BoardCard,x:f32,y:f32,target:BoardFieldTarget){
    let model=Point::new(card.x as f32+x,card.y as f32+y);
    assert_eq!(board_cards::hit_world_field(card,model),Some(target));
    let logical=graph_model_to_screen(model,ZOOM,OFFSET);
    let mut state=GraphCanvasState::default();
    let cursor=mouse::Cursor::Available(logical);
    let viewport=Rectangle::with_size(LOGICAL);
    let (status,msg)=canvas::Program::update(graph,&mut state,canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),viewport,cursor);
    assert_eq!(status,event::Status::Captured);assert!(msg.is_none());
    let (status,msg)=canvas::Program::update(graph,&mut state,canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),viewport,cursor);
    assert_eq!(status,event::Status::Captured);
    assert!(matches!(msg,Some(Message::BoardOpenFieldPicker(id,picked)) if id==card.id&&picked==target),"{}",card.title);
}
fn assert_add_choice_click(graph:&GraphCanvas<'_>,card:&BoardCard,x:f32,y:f32){
    let logical=graph_model_to_screen(Point::new(card.x as f32+x,card.y as f32+y),ZOOM,OFFSET);
    let mut state=GraphCanvasState::default();
    let cursor=mouse::Cursor::Available(logical);
    let viewport=Rectangle::with_size(LOGICAL);
    let (status,msg)=canvas::Program::update(graph,&mut state,canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),viewport,cursor);
    assert_eq!(status,event::Status::Captured);assert!(msg.is_none());
    let (status,msg)=canvas::Program::update(graph,&mut state,canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),viewport,cursor);
    assert_eq!(status,event::Status::Captured);
    assert!(matches!(msg,Some(Message::BoardAddOption(id)) if id==card.id),"actual Atlas add: {}",card.title);
}
#[test]
fn actual_external_board_titles_follow_accent_and_accept_mouse_input(){
    let dark_before=is_dark();
    let old_dark=DARK_ACCENT_RGB.load(std::sync::atomic::Ordering::Relaxed);
    let old_light=LIGHT_ACCENT_RGB.load(std::sync::atomic::Ordering::Relaxed);
    struct Restore(bool,u32,u32);
    impl Drop for Restore{fn drop(&mut self){
        set_dark_mode(self.0);
        DARK_ACCENT_RGB.store(self.1,std::sync::atomic::Ordering::Relaxed);
        LIGHT_ACCENT_RGB.store(self.2,std::sync::atomic::Ordering::Relaxed);
    }}
    let _restore=Restore(dark_before,old_dark,old_light);
    let (story,edges)=story();
    let (materials,thumbs)=materials();
    let images=fixture_images();
    let no_images=Thumbnails::new();let no_edges=Vec::new();let multi=HashSet::new();
    let viewport=std::cell::Cell::new(None);
    for (dark,theme,accent) in [(true,Theme::Dark,0xF5A54C),(false,Theme::Light,0x663399)]{
        set_dark_mode(dark);
        let mut settings=settings::Settings::load();
        settings.accent=accent;settings.light_accent=Some(accent);
        set_accents(&settings); // same live theme API as the application
        for (group,cards,connections,thumbnails) in [("story",&story,&edges,&no_images),("materials",&materials,&no_edges,&thumbs)]{
            let graph=program(cards,connections,&viewport,thumbnails,&images,&multi);
            let frame=render(program(cards,connections,&viewport,thumbnails,&images,&multi),&theme,1.,mouse::Cursor::Unavailable);
            for c in cards{
                let label=board_cards::external_title(c,ZOOM).expect("label");
                let r=Rectangle::new(Point::new(label.rect.x+OFFSET.0,label.rect.y+OFFSET.1),label.rect.size());
                let boxes=(r.x.floor() as u32,r.y.floor() as u32,(r.x+r.width).ceil() as u32,(r.y+r.height).ceil() as u32);
                let mut count=0;
                for y in boxes.1..boxes.3{for x in boxes.0..boxes.2{
                    if rgb_matches(pix(&frame,x,y),accent_rgb(pal_accent()),28){count+=1;}
                }}
                assert!(count>=3,"outside title in selected accent not painted: {} ({count})",c.title);
                let model=Point::new(label.rect.center().x/ZOOM,label.rect.center().y/ZOOM);
                assert_eq!(graph.card_at_with_title(model,ZOOM).map(|card|card.id),Some(c.id));
                // Left click on the title selects the node; right click opens its context.
                let cursor=mouse::Cursor::Available(r.center());
                let mut state=GraphCanvasState::default();let bounds=Rectangle::with_size(LOGICAL);
                let (_,left)=canvas::Program::update(&graph,&mut state,canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),bounds,cursor);
                assert!(matches!(left,Some(Message::GraphPress{id,dy,..}) if id==c.id&&
                    if matches!(c.card_type.as_str(),"hub"|"ending"){dy>0.}else{dy<0.}),"title press: {}",c.title);
                let (_,right)=canvas::Program::update(&graph,&mut state,canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)),bounds,cursor);
                assert!(matches!(right,Some(Message::BoardContextAt{menu:CtxMenu::BoardCard(id),..}) if id==c.id));
            }
            assert_atlas_palette(&frame,group,cards,1.);
            // Change only authored titles. Actual outside glyph raster must
            // stay bit-exact and artwork interior must display the new text.
            let renamed:Vec<_>=cards.iter().enumerate().map(|(i,c)|{
                let mut c=c.clone();c.title=format!("Иное авторское название {i}: переправа под вечер");c
            }).collect();
            let renamed_frame=render(program(&renamed,connections,&viewport,thumbnails,&images,&multi),&theme,1.,mouse::Cursor::Unavailable);
            for (c,new) in cards.iter().zip(&renamed){
                let label=board_cards::external_title(c,ZOOM).unwrap();
                let new_label=board_cards::external_title(new,ZOOM).unwrap();
                assert_eq!(label.content,new_label.content,"authored title leaked outside");
                assert_eq!(label.rect,new_label.rect);
                let r=Rectangle::new(Point::new(label.rect.x+OFFSET.0,label.rect.y+OFFSET.1),label.rect.size());
                for y in r.y.floor() as u32..(r.y+r.height).ceil() as u32{for x in r.x.floor() as u32..(r.x+r.width).ceil() as u32{
                    assert_eq!(pix(&frame,x,y),pix(&renamed_frame,x,y),"outside title pixels changed when author renamed card {}",c.id);
                }}
                let at=graph_model_to_screen(Point::new(c.x as f32,c.y as f32),ZOOM,OFFSET);
                let size=card_size(c);
                let changed=((at.y+2.).ceil() as u32..(at.y+size.height*ZOOM-2.).floor() as u32).any(|y|
                    ((at.x+2.).ceil() as u32..(at.x+size.width*ZOOM-2.).floor() as u32).any(|x|pix(&frame,x,y)!=pix(&renamed_frame,x,y)));
                assert!(changed,"authored name not painted inside card {}",c.id);
            }
            for zoom in [BOARD_ZOOM_MIN,0.40,0.50,0.65,1.0]{
                let mut low=program(cards,connections,&viewport,thumbnails,&images,&multi);
                low.zoom=zoom;
                let small=render(low,&theme,1.,mouse::Cursor::Unavailable);
                for c in cards{
                    let label=board_cards::external_title(c,zoom).expect("overview title");
                    assert!(label.rect.height>=13.2-0.01);
                    let expected=match c.card_type.as_str(){
                        "scene"=>"Сцена","dialogue"=>"Диалог","choice"=>"Выбор","condition"=>"Условие",
                        "instruction"=>"Действие","jump"=>"Переход","hub"=>"Хаб","ending"=>"Финал",
                        "character"=>"Персонаж","location"=>"Локация","item"=>"Предмет","organization"=>"Организация",
                        "craft"=>"Крафт","page"=>"Страница","note"=>"Заметка","line"=>"Реплика","event"=>"Событие",_=>"Карточка"
                    };
                    if zoom>=0.40{assert_eq!(label.content,expected,"ordinary overview full localized type");}
                    else{assert!(expected.starts_with(label.content.trim_end_matches('…')),"minimum overview type not author text");}

                    let r=Rectangle::new(Point::new(label.rect.x+OFFSET.0,label.rect.y+OFFSET.1),label.rect.size());
                    let count=(r.y.floor() as u32..(r.y+r.height).ceil() as u32).flat_map(|y|
                        (r.x.floor() as u32..(r.x+r.width).ceil() as u32).map(move|x|(x,y)))
                        .filter(|&(x,y)|rgb_matches(pix(&small,x,y),accent_rgb(pal_accent()),28)).count();
                    assert!(count>=2,"overview title at {zoom} not painted: {} ({count})",c.title);
                }
                if let Some(dir)=std::env::var_os("WW_BOARD_TITLE_FRAMES"){
                    let dir=PathBuf::from(dir);std::fs::create_dir_all(&dir).unwrap();
                    let swap=if dark{detect_png_swizzle(&small)}else{
                        set_dark_mode(true);
                        let mut probe=program(cards,connections,&viewport,thumbnails,&images,&multi);probe.zoom=zoom;
                        let probe=render(probe,&Theme::Dark,1.,mouse::Cursor::Unavailable);
                        set_dark_mode(false);detect_png_swizzle(&probe)
                    };
                    save_capture(&small,dir.join(format!("{group}-overview-{}-{}.png",(zoom*100.) as u32,if dark{"dark"}else{"light"})),swap,dark);
                }
            }
            if let Some(dir)=std::env::var_os("WW_BOARD_TITLE_FRAMES"){
                let dir=PathBuf::from(dir);std::fs::create_dir_all(&dir).unwrap();
                // Existing swizzle detector expects the dark board background.
                // TinySkia backend channel order is identical for both themes.
                let swap=if dark{detect_png_swizzle(&frame)}else{
                    set_dark_mode(true);
                    let probe=render(program(cards,connections,&viewport,thumbnails,&images,&multi),&Theme::Dark,1.,mouse::Cursor::Unavailable);
                    set_dark_mode(false);detect_png_swizzle(&probe)
                };
                save_capture(&frame,dir.join(format!("{group}-accent-{}.png",if dark{"dark"}else{"light"})),swap,dark);
            }
        }
    }
}

#[test]
fn actual_every_default_card_type_not_repeated_and_dense_fit_titles_visible(){
    let dark_before=is_dark();
    struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}
    let _restore=Restore(dark_before);
    let(mut app,_)=App::new();let mut swizzle=None;
    let(story,_)=story();let(materials,_)=materials();let mut cards:Vec<_>=story.into_iter().chain(materials).collect();
    let no_images=Thumbnails::new();let images=Images::new();let no_edges=Vec::new();let multi=HashSet::new();
    let viewport=std::cell::Cell::new(None);
    for c in &mut cards{
        c.content.clear();c.extra_json="{}".into();c.title=board_cards::external_title(c,1.).unwrap().content;
    }
    for (dark,theme,tag) in [(true,Theme::Dark,"dark"),(false,Theme::Light,"light")]{
        set_dark_mode(dark);
        // All 16 actual card forms, including legacy line. Exact default type
        // inside must look identical to no authored name; case variants are
        // not treated as default names and visibly change inside artwork.
        for (group,subset) in cards.chunks(8).enumerate(){
            let blank:Vec<_>=subset.iter().map(|c|{let mut c=c.clone();c.title.clear();c}).collect();
            let case_names:Vec<_>=subset.iter().map(|c|{let mut c=c.clone();c.title=c.title.to_uppercase();c}).collect();
            let default=render(program(subset,&no_edges,&viewport,&no_images,&images,&multi),&theme,1.,mouse::Cursor::Unavailable);
            let empty=render(program(&blank,&no_edges,&viewport,&no_images,&images,&multi),&theme,1.,mouse::Cursor::Unavailable);
            assert_eq!(default.data(),empty.data(),"default title must not be repeated in artwork");
            let authored=render(program(&case_names,&no_edges,&viewport,&no_images,&images,&multi),&theme,1.,mouse::Cursor::Unavailable);
            for c in subset{
                let at=graph_model_to_screen(Point::new(c.x as f32,c.y as f32),ZOOM,OFFSET);let sz=card_size(c);
                assert!(((at.y+2.).ceil() as u32..(at.y+sz.height*ZOOM-2.).floor() as u32).any(|y|
                    ((at.x+2.).ceil() as u32..(at.x+sz.width*ZOOM-2.).floor() as u32).any(|x|pix(&default,x,y)!=pix(&authored,x,y))),
                    "case-only author title discarded inside {}",c.card_type);
            }
            if let Some(dir)=std::env::var_os("WW_BOARD_TITLE_FRAMES"){
                if dark{swizzle=Some(detect_png_swizzle(&default));}
                let swap=swizzle.expect("dark backend probe");
                save_capture(&default,PathBuf::from(dir).join(format!("defaults-{group}-{tag}.png")),swap,dark);
            }
        }
        let mut dense:Vec<_>=cards.iter().enumerate().map(|(i,c)|{
            let mut c=c.clone();c.title=format!("Авторское длинное кириллическое название {i}: переправа под северным небом");
            c.x=26.+(i%4) as f64*391.;c.y=35.+(i/4) as f64*345.;c
        }).collect();
        // One outlying node forces a real fit-all to the actual 12% limit;
        // the other 16 form closely spaced rows with 11px label floors.
        let mut far=dense[7].clone();far.id=9001;far.x=14200.;far.y=35.;dense.push(far);
        app.graph_cards=dense.clone();app.board_viewport.set(Some(LOGICAL));app.fit_board();
        assert_eq!(app.board_zoom,BOARD_ZOOM_MIN);
        let fitted=app.graph_offset;
        for (zoom,offset,stage,visible_count) in [(0.40,OFFSET,"dense-40",16usize),(app.board_zoom,fitted,"dense-fit-min",17usize)]{
            let mut graph=program(&dense,&no_edges,&viewport,&no_images,&images,&multi);graph.zoom=zoom;graph.offset=offset;
            let frame=render(graph,&theme,1.,mouse::Cursor::Unavailable);
            let mut seen=0;
            for c in &dense{
                let label=board_cards::external_title(c,zoom).unwrap();
                let r=Rectangle::new(Point::new(label.rect.x+offset.0,label.rect.y+offset.1),label.rect.size());
                if !Rectangle::with_size(LOGICAL).contains(r.center()){continue;}
                assert!(r.x>=0.&&r.y>=0.&&r.x+r.width<=LOGICAL.width&&r.y+r.height<=LOGICAL.height,"visible label clipped by fit/viewport: {r:?}");
                if zoom>=0.40{assert_eq!(label.content,board_cards::external_title(c,1.).unwrap().content);}
                assert!(!label.content.contains("Авторское"));
                let count=(r.y.floor() as u32..(r.y+r.height).ceil() as u32).flat_map(|y|
                        (r.x.floor() as u32..(r.x+r.width).ceil() as u32).map(move|x|(x,y)))
                    .filter(|&(x,y)|rgb_matches(pix(&frame,x,y),accent_rgb(board_cards::contrasting_accent(board_cards::board_background(),4.5)),35)).count();
                assert!(count>=2,"{stage} {tag} type missing for {} at {r:?}",c.card_type);seen+=1;
            }
            assert_eq!(seen,visible_count);
            if let Some(dir)=std::env::var_os("WW_BOARD_TITLE_FRAMES"){
                let swap=swizzle.expect("dark backend probe");
                save_capture(&frame,PathBuf::from(dir).join(format!("{stage}-{tag}.png")),swap,dark);
            }
        }
        assert_eq!(app.graph_cards,dense,"fit must never modify data or geometry");
    }
}

#[test]
#[ignore="Visual QA capture; run serially with WW_BOARD_REDESIGN_FRAMES set"]
fn actual_board_redesign_evidence(){
    let dir=PathBuf::from(std::env::var_os("WW_BOARD_REDESIGN_FRAMES").expect("set WW_BOARD_REDESIGN_FRAMES"));
    std::fs::create_dir_all(&dir).unwrap();
    let dark_before=is_dark();
    struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}
    let _restore=Restore(dark_before);
    let images=fixture_images();
    let (story,edges)=story();
    let (materials,thumbs)=materials();
    let empty=empty();
    let empty_materials=empty_materials();
    let no_images=Thumbnails::new();let no_edges=Vec::new();let multi=HashSet::new();
    let viewport=std::cell::Cell::new(None);
    let mut swap_rb=None;
    for (label,cards,connections,thumbnails) in [("story",&story,&edges,&no_images),("materials",&materials,&no_edges,&thumbs),("empty",&empty,&no_edges,&no_images),("empty-materials",&empty_materials,&no_edges,&no_images)] {
        assert_geometry(cards);
        for (dark,theme,theme_name) in [(true,Theme::Dark,"dark"),(false,Theme::Light,"light")] {
            set_dark_mode(dark);
            let graph=program(cards,connections,&viewport,thumbnails,&images,&multi);
            let frame=render(graph,&theme,1.,mouse::Cursor::Unavailable);
            assert_eq!((frame.width(),frame.height()),(1760,900));
            // Choose a point far from grid and board content; verify dark and light canvas actually differ.
            let background=pix(&frame,3,3);
            if dark{assert!(background[0]<100&&background[1]<100&&background[2]<100,"dark theme wasn't painted");}
            else{assert!(background[0]>180&&background[1]>180&&background[2]>180,"light theme wasn't painted");}
            assert!(frame.data().chunks_exact(4).any(|p|p[0]>225&&p[1]>225&&p[2]>225),"light card surfaces missing");
            if dark{
                let detected=detect_png_swizzle(&frame);
                assert!(swap_rb.is_none_or(|old|old==detected),"backend changed channel order");
                swap_rb=Some(detected);
            }
            assert_icon_pixels(&frame,label,cards,dark,1.);
            assert_atlas_palette(&frame,label,cards,1.);
            save_capture(&frame,dir.join(format!("{label}-{theme_name}-dpi100.png")),swap_rb.unwrap(),dark);
            if label=="story"&&dark {
                let hi=render(program(cards,connections,&viewport,thumbnails,&images,&multi),&theme,1.25,mouse::Cursor::Unavailable);
                assert_eq!((hi.width(),hi.height()),(2200,1125));
                // The exact same card interior is painted at the corresponding physical coordinate.
                let a=pixel_model(&frame,&story[0],2.,200.,1.);
                let b=pixel_model(&hi,&story[0],2.,200.,1.25);
                assert!(a[0]>220&&a[1]>220&&a[2]>220&&b[0]>220&&b[1]>220&&b[2]>220,"physical card placement failed");
                assert_icon_pixels(&hi,label,cards,true,1.25);
                assert_eq!(detect_png_swizzle(&hi),swap_rb.unwrap());
                save_capture(&hi,dir.join("story-dark-dpi125.png"),swap_rb.unwrap(),true);
            }
        }
    }
    set_dark_mode(true);
    // Genuine pointer dispatch, not just independently calculated rectangles.
    let graph=program(&empty,&no_edges,&viewport,&no_images,&images,&multi);
    assert_click(&graph,&empty[0],28.,75.,BoardFieldTarget::DialogueLeft);
    assert_click(&graph,&empty[1],324.,75.,BoardFieldTarget::DialogueRight);
    assert_click(&graph,&empty[2],80.,70.,BoardFieldTarget::SceneImage);
    assert_click(&graph,&empty[2],202.,51.,BoardFieldTarget::SceneParticipant);
    assert_click(&graph,&empty[3],128.,88.,BoardFieldTarget::ConditionContext);
    let p=Point::new(empty[0].x as f32+28.,empty[0].y as f32+75.);
    let cursor=mouse::Cursor::Available(graph_model_to_screen(p,ZOOM,OFFSET));
    let graph=program(&empty,&no_edges,&viewport,&no_images,&images,&multi);
    let incompatible=GraphCanvas{dragged_world_kind:Some("location"),..graph};
    let compatible=GraphCanvas{dragged_world_kind:Some("character"),..graph};
    assert_eq!(incompatible.compatible_world_drop_card(p),None);
    assert_eq!(compatible.compatible_world_drop_card(p),Some(empty[0].id));
    assert_eq!(canvas::Program::mouse_interaction(&incompatible,&GraphCanvasState::default(),Rectangle::with_size(LOGICAL),cursor),mouse::Interaction::NotAllowed);
    assert_eq!(canvas::Program::mouse_interaction(&compatible,&GraphCanvasState::default(),Rectangle::with_size(LOGICAL),cursor),mouse::Interaction::Copy);
    let plain=render(GraphCanvas{dragged_world_kind:Some("location"),..graph},&Theme::Dark,1.,mouse::Cursor::Unavailable);
    let denied=render(incompatible,&Theme::Dark,1.,cursor);
    let allowed=render(compatible,&Theme::Dark,1.,cursor);
    assert_eq!(pixel_model(&plain,&empty[0],14.,55.,1.),pixel_model(&denied,&empty[0],14.,55.,1.),"ineligible field highlighted");
    assert_ne!(pixel_model(&plain,&empty[0],14.,55.,1.),pixel_model(&allowed,&empty[0],14.,55.,1.),"eligible field did not highlight");
    save_capture(&allowed,dir.join("empty-dark-valid-drag.png"),swap_rb.unwrap(),true);
    save_capture(&denied,dir.join("empty-dark-incompatible-drag.png"),swap_rb.unwrap(),true);
    assert_click(&graph,&empty[4],52.,75.,BoardFieldTarget::TransitionFrom);
    assert_click(&graph,&empty[4],265.,75.,BoardFieldTarget::TransitionTo);
    assert_click(&graph,&empty[5],110.,125.,BoardFieldTarget::HubContext);
    assert_click(&graph,&empty[7],135.,35.,BoardFieldTarget::LocationImage);
    assert_click(&graph,&empty[8],50.,90.,BoardFieldTarget::Portrait);
    // The full empty body and the next row of an already-filled choice
    // are both real canvas controls, not merely drawn plus symbols.
    assert_add_choice_click(&graph,&empty[6],128.,130.);
    let story_graph=program(&story,&edges,&viewport,&no_images,&images,&multi);
    assert_add_choice_click(&story_graph,&story[2],128.,116.);
    let graph=program(&materials,&no_edges,&viewport,&thumbs,&images,&multi);
    assert_click(&graph,&materials[0],50.,90.,BoardFieldTarget::Portrait);
    // Geometry of the hub and terminal is independent from preview images.
    let hub=&story[5];let d=graph_anchor_point(hub,"top").y;
    assert!((graph_anchor_point(hub,"bottom").y-d)<card_size(hub).height*0.5);
    assert_eq!(board_cards::hit_world_field(hub,graph_anchor_point(hub,"bottom")),None);
    assert_eq!(board_cards::hit_world_field(&empty[0],Point::new(empty[0].x as f32+200.,empty[0].y as f32+80.)),None);
    std::fs::write(dir.join("README.txt"),
        "Фактические кадры Craftistory GraphCanvas / Iced TinySkia, Linux, растеризация CPU.\n\
         Персонажи, названия, текст, процедурные или выбранные референсные иллюстрации — искусственные тестовые данные.\n\
         story: сюжетные карточки с заполненными данными, реальными связями и контекстом.\n\
         materials: персонаж, локация, предмет, организация, крафт, страница, заметка и сохранённая старая реплика.\n\
         empty: пустые/частично заполненные начальные состояния. empty-materials: предмет, организация, рецепт, финал без заполнения. DPI 100%: 1760×900, DPI 125%: 2200×1125.\n\
         PNG нормализован по проверенной палитре тёмного холста; исходные цвета приложения не изменялись.\n\
         Не является Windows GUI-проверкой.").unwrap();
}

#[test]
fn actual_character_portrait_hides_add_strip_but_keeps_click_and_drop(){
    let blank=card(61,"character","Пустой","",0,0,BoardFields::default(),json!({}));
    let missing=card(62,"character","Без картинки","",1,0,BoardFields{portrait:Some(snapshot("character","Без картинки","missing-portrait","")),..Default::default()},json!({}));
    let filled=card(63,"character","С портретом","",2,0,BoardFields{portrait:Some(snapshot("character","С портретом","qa-portrait","")),..Default::default()},json!({}));
    let mut legacy=card(64,"character","Связанный","",3,0,BoardFields::default(),json!({}));
    legacy.linked_object_type="world".into();legacy.linked_object_id=Some(1);
    let cards=vec![blank,missing,filled,legacy];
    let color=[12u8,95,175,255];
    let thumb=(ImageHandle::from_rgba(64,100,color.repeat(64*100)),(64,100));
    let images=Images::from([("qa_assets/qa-portrait.rgba".to_owned(),thumb.clone())]);
    let thumbs=Thumbnails::from([(64,thumb)]);
    let edges=Vec::new();let multi=HashSet::new();let viewport=std::cell::Cell::new(None);
    let frame=render(program(&cards,&edges,&viewport,&thumbs,&images,&multi),&Theme::Dark,1.,mouse::Cursor::Unavailable);
    for c in &cards[..2]{
        let h=card_size(c).height;
        assert!(rgb_matches(pixel_model(&frame,c,14.,h-13.,1.),[251,250,246],7),"missing image must retain actual paper add strip: {}",c.title);
    }
    for c in &cards[2..]{
        let h=card_size(c).height;
        for (x,y) in [(25.,h-20.),(60.,h-20.),(95.,h-20.),(60.,h-14.)]{
            assert!(rgb_matches(pixel_model(&frame,c,x,y,1.),[12,95,175],8),"loaded portrait must occupy former add strip without button: {} at {x},{y}",c.title);
        }
    }
    let graph=program(&cards,&edges,&viewport,&thumbs,&images,&multi);
    for c in &cards{
        let h=card_size(c).height;
        assert_click(&graph,c,60.,h-20.,BoardFieldTarget::Portrait);
        let point=Point::new(c.x as f32+60.,c.y as f32+h-20.);
        let compatible=GraphCanvas{dragged_world_kind:Some("character"),..graph};
        let incompatible=GraphCanvas{dragged_world_kind:Some("location"),..graph};
        assert_eq!(compatible.compatible_world_drop_card(point),Some(c.id));
        assert_eq!(incompatible.compatible_world_drop_card(point),None);
    }
}

#[test]
fn actual_linked_image_last_writer_changes_preview_without_losing_local_snapshot(){
    use craftistory_core::board_fields::LINKED_IMAGE_PREVIEW_KEY;
    let snap=snapshot("character","Старый снимок","local","Старые сведения");
    let fields=BoardFields{portrait:Some(snap.clone()),..Default::default()};
    let mut local=card(71,"character","Текущее имя","",0,0,fields.clone(),json!({(LINKED_IMAGE_PREVIEW_KEY):"local"}));
    local.linked_object_type="world".into();local.linked_object_id=Some(1);
    let mut world=card(72,"character","Текущее имя","",1,0,fields.clone(),json!({(LINKED_IMAGE_PREVIEW_KEY):"world"}));
    world.linked_object_type="world".into();world.linked_object_id=Some(1);
    let mut empty=card(73,"character","Текущее имя","",2,0,fields.clone(),json!({(LINKED_IMAGE_PREVIEW_KEY):"world"}));
    empty.linked_object_type="world".into();empty.linked_object_id=Some(1);
    let independent=card(74,"character","Копия","",3,0,fields,json!({(LINKED_IMAGE_PREVIEW_KEY):"world"}));
    let raw=|color:[u8;4]|(ImageHandle::from_rgba(64,100,color.repeat(6400)),(64,100));
    let images=Images::from([("qa_assets/local.rgba".into(),raw([15,80,170,255]))]);
    let thumbs=Thumbnails::from([(71,raw([40,160,50,255])),(72,raw([40,160,50,255]))]);
    let cards=vec![local,world,empty,independent];
    let edges=Vec::new();let multi=HashSet::new();let viewport=std::cell::Cell::new(None);
    let frame=render(program(&cards,&edges,&viewport,&thumbs,&images,&multi),&Theme::Dark,1.,mouse::Cursor::Unavailable);
    for (i,color) in [(0,[15,80,170]),(1,[40,160,50]),(3,[15,80,170])]{
        assert!(rgb_matches(pixel_model(&frame,&cards[i],55.,70.,1.),color,8),"wrong actual image priority {i}");
    }
    assert!(rgb_matches(pixel_model(&frame,&cards[2],14.,card_size(&cards[2]).height-13.,1.),[251,250,246],7),"empty source must show add strip");
    for c in &cards{assert_eq!(BoardFields::read(&c.extra_json).unwrap().portrait.as_ref(),Some(&snap));}
}

/// Baseline-compatible actual raster check. Run this same test-only source on
/// old RC2 to observe the old detached accent, yellow note and multiple ports;
/// run production candidate after applying the fixes.
#[test]
fn actual_visual_stress_contrasting_cards_and_single_hover_port(){
    let prev=is_dark();
    struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}
    let _r=Restore(prev);let (_app,_)=App::new();
    let (mut story,_)=story();let (mut materials,thumbs)=materials();
    // Two full actual groups fit both the 1500x800 stress viewport and normal
    // board zoom. They are real stored-sized cards, not scaled mockup assets.
    for cards in [&mut story,&mut materials]{
        for (i,c) in cards.iter_mut().enumerate(){c.x=45.+(i%4) as f64*360.;c.y=60.+(i/4) as f64*290.;}
    }
    let edges=Vec::new();let images=fixture_images();let no_thumbs=Thumbnails::new();
    let multi=HashSet::new();let viewport=std::cell::Cell::new(None);
    let logical=Size::new(1500.,800.);let mut violations=Vec::new();
    let original_cards=(story.clone(),materials.clone());
    let mut swap=None;
    for (dark,theme,theme_name) in [(true,Theme::Dark,"dark"),(false,Theme::Light,"light")]{
        set_dark_mode(dark);
        for z in [1.,0.65]{
            let screen=|c:&BoardCard,x:f32,y:f32|graph_model_to_screen(Point::new(c.x as f32+x,c.y as f32+y),z,OFFSET);
            let px=|f:&tiny_skia::Pixmap,q:Point|pix(f,q.x.round() as u32,q.y.round() as u32);
            let take=|cards:&[BoardCard],thumbnails:&Thumbnails,cursor|{let mut p=program(cards,&edges,&viewport,thumbnails,&images,&multi);p.zoom=z;render_at(p,&theme,1.,cursor,logical)};
            let base=take(&story,&no_thumbs,mouse::Cursor::Unavailable);
            let object=take(&materials,&thumbs,mouse::Cursor::Unavailable);
            if dark{swap=Some(detect_png_swizzle(&base));}
            // Story headers are neutral at the detached accent's exact former
            // centerline, rather than tiny purple strips ending at white corners.
            for c in story.iter().filter(|c|matches!(c.card_type.as_str(),"scene"|"dialogue"|"choice"|"condition"|"jump"|"instruction")){
                let point=screen(c,card_size(c).width*0.5,2.6);
                if !rgb_matches(px(&base,point),[251,250,246],20){violations.push(format!("detached header {} {theme_name} z{z}: {:?}",c.card_type,px(&base,point)));}
            }
            // Neutral note surface, then top margin and larger bookmark body.
            let note=materials.iter().find(|c|c.card_type=="note").unwrap();
            let area=screen(note,card_size(note).width-14.,card_size(note).height-14.);
            if !rgb_matches(px(&object,area),[251,250,246],8){violations.push(format!("note surface {theme_name} z{z}: {:?}",px(&object,area)));}
            if !rgb_matches(px(&object,screen(note,17.,4.)),[251,250,246],22){violations.push(format!("bookmark extends into top edge {theme_name} z{z}"));}
            if !rgb_matches(px(&object,screen(note,20.,33.)),accent_rgb(pal_accent()),25){violations.push(format!("bookmark body too short {theme_name} z{z}"));}
            // One ordinary port is exposed near the pointer, not all four,
            // and condition ports are not permanently drawn at detailed zoom.
            let c=&story[0];let size=card_size(c);
            let right=screen(c,size.width,size.height*0.5);
            let hover=take(&story,&no_thumbs,mouse::Cursor::Available(Point::new(right.x+2.,right.y)));
            let check_changed=|point:Point|(-3..=3).any(|dy|(-3..=3).any(|dx|{
                let q=Point::new(point.x+dx as f32,point.y+dy as f32);px(&base,q)!=px(&hover,q)
            }));
            if !check_changed(right){violations.push(format!("nearest port not shown {theme_name} z{z}"));}
            for (x,y) in [(0.,size.height*0.5),(size.width*0.5,0.),(size.width*0.5,size.height)]{
                if check_changed(screen(c,x,y)){violations.push(format!("non-nearest port visible {theme_name} z{z} at {x},{y}"));}
            }
            if let Some(dir)=std::env::var_os("WW_STABLE_VISUAL_FRAMES"){
                let dir=PathBuf::from(dir);std::fs::create_dir_all(&dir).unwrap();
                for (name,frame) in [("story",&base),("materials",&object),("port",&hover)]{
                    save_capture(frame,dir.join(format!("{name}-{theme_name}-{}.png",(z*100.)as u32)),swap.unwrap(),dark);
                }
            }
        }
    }
    assert_eq!((story,materials),original_cards,"paint/hover mutated authored model");
    assert!(violations.is_empty(),"actual stress renders: {violations:#?}");
}

#[test]
fn actual_lower_hub_route_arrow_tip_and_hit_use_same_visible_curve(){
    let prev=is_dark();struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}
    let _r=Restore(prev);let (_app,_)=App::new();
    let mut hub=card(1,"hub","Хаб QA","",0,0,BoardFields::default(),json!({}));hub.x=290.;hub.y=80.;
    let mut scene=card(2,"scene","Сцена QA","",0,0,BoardFields::default(),json!({}));scene.x=270.;scene.y=450.;
    let cards=vec![hub,scene];let no_thumbs=Thumbnails::new();let images=Images::new();let multi=HashSet::new();
    let viewport=std::cell::Cell::new(None);let logical=Size::new(1500.,800.);let mut swap=None;
    for (dark,theme,tag) in [(true,Theme::Dark,"dark"),(false,Theme::Light,"light")]{
        set_dark_mode(dark);
        for z in [1.,0.65]{
            for reverse in [false,true]{
                let (a,b,sa,ta)=if reverse{(&cards[0],&cards[1],"bottom","top")}else{(&cards[1],&cards[0],"top","bottom")};
                let edges=[edge(1,a.id,b.id,sa,ta,"","next")];
                let route=board_route(a,Some(b),graph_anchor_point(a,sa),graph_anchor_point(b,ta),sa,ta,40.);
                let corridor=if reverse{route.start.unwrap()}else{route.end.unwrap()};
                let diamond_tip=graph_anchor_point(&cards[0],"bottom");
                assert_eq!(if reverse{corridor.from}else{corridor.to},diamond_tip);
                // Entire terminal approach lies between diamond bottom and
                // rectangular panel, winding outside the panel rather than
                // under its image slot; sampled points are actually clickable.
                let mut graph=program(&cards,&edges,&viewport,&no_thumbs,&images,&multi);graph.zoom=z;
                let frame=render_at(graph,&theme,1.,mouse::Cursor::Unavailable,logical);
                if dark{swap=Some(detect_png_swizzle(&frame));}
                let wire=if dark{[145,160,183]}else{[129,129,129]};
                for t in [0.10,0.24,0.40,0.60,0.78,0.90]{
                    let p=bezier_point(corridor.from,corridor.c1,corridor.c2,corridor.to,t);
                    assert!(p.y>=diamond_tip.y-0.01&&p.y<diamond_tip.y+board_cards::HUB_PANEL_GAP);
                    assert_eq!(graph.edge_at(p,z),Some(1),"visible lower route hit z{z} {reverse} t{t}");
                    let q=graph_model_to_screen(p,z,OFFSET);
                    let x=q.x.round()as i32;let y=q.y.round()as i32;
                    assert!((-2..=2).any(|dy|(-2..=2).any(|dx|rgb_matches(pix(&frame,(x+dx)as u32,(y+dy)as u32),wire,48))),
                        "missing painted lower connection at {q:?} z{z} {reverse} {tag}");
                }
                if !reverse{
                    let last=route.last();
                    assert_eq!(last.to,diamond_tip);
                    assert!((last.c2.x-last.to.x).abs()<0.001&&last.c2.y>last.to.y,
                        "terminal arrow direction must be true upward tangent");
                }
                if let Some(dir)=std::env::var_os("WW_STABLE_VISUAL_FRAMES"){
                    let dir=PathBuf::from(dir);std::fs::create_dir_all(&dir).unwrap();
                    save_capture(&frame,dir.join(format!("hub-{}-{tag}-{}.png",if reverse{"out"}else{"in"},(z*100.)as u32)),swap.unwrap(),dark);
                }
            }
        }
    }
}

#[test]
fn actual_item_emblem_fields_and_title_controls_dispatch_mouse(){
    let cards=vec![
        card(11,"item","Предмет","",0,0,BoardFields::default(),json!({})),
        card(12,"organization","Организация","",1,0,BoardFields::default(),json!({})),
        card(13,"ending","Финал","",2,0,BoardFields::default(),json!({})),
        card(14,"note","Заметка","",3,0,BoardFields::default(),json!({})),
    ];
    let edges=Vec::new();let no_thumbs=Thumbnails::new();let images=Images::new();let multi=HashSet::new();let viewport=std::cell::Cell::new(None);
    let graph=program(&cards,&edges,&viewport,&no_thumbs,&images,&multi);
    assert_click(&graph,&cards[0],32.,32.,BoardFieldTarget::ItemImage);
    assert_click(&graph,&cards[1],32.,32.,BoardFieldTarget::OrganizationEmblem);
    let surface=GraphSurface{file:world_drag::FileScope{epoch:3,space:2,board:1},revision:4};
    let graph=GraphCanvas{native_surface:Some(surface),..graph};
    for (c,x,y) in [(&cards[2],30.,41.),(&cards[3],60.,20.)]{
        let at=graph_model_to_screen(Point::new(c.x as f32+x,c.y as f32+y),ZOOM,OFFSET);
        let cursor=mouse::Cursor::Available(at);let mut state=GraphCanvasState::default();let bounds=Rectangle::with_size(LOGICAL);
        let (status,m)=canvas::Program::update(&graph,&mut state,canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),bounds,cursor);
        assert_eq!(status,event::Status::Captured);assert!(m.is_none());
        let (status,m)=canvas::Program::update(&graph,&mut state,canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),bounds,cursor);
        assert_eq!(status,event::Status::Captured);assert!(matches!(m,Some(Message::BoardVisualRename{surface:s,id})if s==surface&&id==c.id));
    }
}

#[test]
fn actual_board_five_locale_types_cjk_glyphs_and_stable_hits(){
    use crate::i18n::Locale;
    use crate::i18n_catalog::{current_locale,with_locale};
    use iced::advanced::graphics::text::Paragraph as MeasuredParagraph;
    use iced::advanced::text::{Paragraph as _,Text as MeasuredText,LineHeight,Wrapping};
    let prior=is_dark();struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}
    let _r=Restore(prior);let (_app,_)=App::new();
    let (mut story,_)=story();let (mut materials,thumbs)=materials();
    // Full 16 real card types in two groups, both fit the minimum viewport.
    // These intentionally mixed authored names must never become UI labels.
    story[0].title="原稿 {p0} — Сцена Niñez".into();
    materials[0].title="人物・人物, Елена".into();
    for cards in [&mut story,&mut materials]{
        for (i,c) in cards.iter_mut().enumerate(){c.x=45.+(i%4) as f64*360.;c.y=60.+(i/4) as f64*290.;}
    }
    let before=(story.clone(),materials.clone());
    let edges=Vec::new();let images=fixture_images();let no_thumbs=Thumbnails::new();let multi=HashSet::new();
    let viewport=std::cell::Cell::new(None);let logical=Size::new(1500.,800.);let mut frames=Vec::new();
    let baseline_locale=current_locale();
    for locale in Locale::ALL{
        for (dark,theme,theme_tag) in [(true,Theme::Dark,"dark"),(false,Theme::Light,"light")]{
            set_dark_mode(dark);
            let mut swizzle=None;
            for z in [1.,0.65]{
                for (group,cards,thumbnails) in [("story",&story,&no_thumbs),("materials",&materials,&thumbs)]{
                    let mut graph=program(cards,&edges,&viewport,thumbnails,&images,&multi);
                    graph.locale=locale;graph.zoom=z;
                    // Rendering runs after the view's locale guard has
                    // dropped. Canvas must use its captured language.
                    let frame=render_at(graph,&theme,1.,mouse::Cursor::Unavailable,logical);
                    assert_eq!(current_locale(),baseline_locale,"canvas leaked locale");
                    if dark{swizzle=Some(detect_png_swizzle(&frame));}
                    with_locale(locale,||{
                        for card in cards{
                            let title=board_cards::external_title(card,z).expect("type label");
                            let expected=board_cards::display_card_type(&card.card_type);
                            assert_eq!(title.content,expected,"ordinary zoom should display full type {locale:?} {}",card.card_type);
                            assert!(!title.content.contains("{p0}")&&!title.content.contains("Niñez")&&!title.content.contains("Елена"));
                            let point=Point::new(title.rect.x+OFFSET.0,title.rect.y+OFFSET.1);
                            assert!(point.x>=0.&&point.y>=0.&&point.x+title.rect.width<=logical.width);
                            // Actual ink in the measured title rectangle, not
                            // simply a second string lookup. Same type box is
                            // also actionable through GraphCanvas hit-testing.
                            let count=(point.y.floor() as u32..(point.y+title.rect.height).ceil()as u32).flat_map(|y|
                                (point.x.floor()as u32..(point.x+title.rect.width).ceil()as u32).map(move|x|(x,y)))
                                .filter(|&(x,y)|rgb_matches(pix(&frame,x,y),accent_rgb(board_cards::contrasting_accent(board_cards::board_background(),4.5)),38)).count();
                            assert!(count>=2,"missing real type ink {locale:?}/{} z{z}",card.card_type);
                            let model=Point::new(title.rect.center_x()/z,title.rect.center_y()/z);
                            assert_eq!(graph.card_at_with_title(model,z).map(|c|c.id),Some(card.id),"localized title hit routed wrong card");
                            // Check actual shaped glyph IDs at the exact
                            // renderer style, avoiding a Latin-only font
                            // measurement or a tofu-box count as valid ink.
                            if matches!(locale,Locale::ZhHans|Locale::Ja){
                                let(font,shaping)=board_cards::label_style(expected,true,false);
                                let paragraph=MeasuredParagraph::with_text(MeasuredText{
                                    content:expected,bounds:Size::INFINITY,size:iced::Pixels((12.*z).clamp(11.,13.)),
                                    line_height:LineHeight::Relative(1.2),font,
                                    horizontal_alignment:iced::alignment::Horizontal::Left,vertical_alignment:iced::alignment::Vertical::Top,
                                    shaping,wrapping:Wrapping::None,
                                });
                                let glyphs=paragraph.buffer().layout_runs().flat_map(|run|run.glyphs.iter()).collect::<Vec<_>>();
                                assert!(!glyphs.is_empty()&&glyphs.iter().all(|g|g.glyph_id!=0),"missing CJK type glyph {locale:?}: {expected}");
                            }
                        }
                    });
                    if group=="story"&&dark&&z==1.{frames.push((locale,frame.data().to_vec()));}
                    if let Some(dir)=std::env::var_os("WW_BOARD_LOCALE_FRAMES"){
                        let dir=PathBuf::from(dir);std::fs::create_dir_all(&dir).unwrap();
                        let swap=if let Some(value)=swizzle{value}else{
                            set_dark_mode(true);let probe=render_at(graph,&Theme::Dark,1.,mouse::Cursor::Unavailable,logical);
                            let value=detect_png_swizzle(&probe);set_dark_mode(false);value
                        };
                        save_capture(&frame,dir.join(format!("{group}-{}-{theme_tag}-{}.png",locale.code(),(z*100.)as u32)),swap,dark);
                    }
                }
            }
        }
    }
    let ru=&frames[0].1;
    assert!(frames[1..].iter().all(|(_,p)|p!=ru),"non-RU board did not change");
    assert_eq!((story,materials),before,"locale must never change stored card data");
    assert_eq!(current_locale(),baseline_locale);
}

/// Check actual canvas text submitted to the software renderer, not merely
/// a translation lookup or the presence of some ink. In particular these
/// fixed controls must never submit a clipped or ellipsized translation.
/// Test both default and legacy minimum card widths at normal and lowest
/// detail zoom, retaining the existing button and port geometry.
#[test]
fn actual_board_fixed_control_captions_fit_all_locales(){
    use crate::i18n::Locale;
    use crate::i18n_catalog::{UiKey,tr};
    use iced_tiny_skia::graphics::text::Text as RenderedText;
    let (_app,_)=App::new();
    let mut cards=Vec::new();
    for row in 0..2 {
        for (i,kind) in ["condition","ending","choice","jump"].into_iter().enumerate(){
            let extra=if kind=="choice"{json!({"choice_options":["Road"]})}else{json!({})};
            let mut c=card((row*4+i+1) as i64,kind,"","",i,row,BoardFields::default(),extra);
            if row==1{c.width=NODE_W as f64;}
            c.x=28.+i as f64*360.;
            c.y=50.+row as f64*300.;
            cards.push(c);
        }
    }
    let before=cards.clone();
    let edges=Vec::new();let thumbs=Thumbnails::new();let images=Images::new();let multi=HashSet::new();
    let viewport=std::cell::Cell::new(None);
    let logical=Size::new(1500.,800.);let bounds=Rectangle::with_size(logical);
    for locale in Locale::ALL{
        for z in [1.,0.65,0.58]{
            let graph=GraphCanvas{locale,zoom:z,..program(&cards,&edges,&viewport,&thumbs,&images,&multi)};
            let element:Element<'_,Message>=crate::clipped_canvas::ordered_clipped_canvas_with_viewport(graph,GraphCanvas::draw_clipped);
            let mut renderer=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let mut tree=Tree::new(element.as_widget());
            let node=element.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(logical,logical));
            element.as_widget().draw(&tree,&mut renderer,&Theme::Dark,&renderer::Style::default(),iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&bounds);
            let Renderer::Secondary(mut skia)=renderer else{panic!("TinySkia wasn't selected")};
            let mut labels=Vec::new();
            for layer in skia.layers(){
                for item in &layer.text{
                    for text in item.as_slice(){
                        let name=match text{
                            RenderedText::Cached{content,..}=>Some(content.clone()),
                            RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),
                            _=>None,
                        };
                        if let Some(name)=name{labels.push(name);}
                    }
                }
            }
            for key in [UiKey::BoardYes2,UiKey::BoardNo2,UiKey::BoardPreviewEnding,UiKey::BoardGoal,UiKey::BoardAddChoice]{
                let expected=tr(locale,key);
                let count=labels.iter().filter(|label|label.as_str()==expected).count();
                assert!(count>=2,"{locale:?} zoom {z}: caption {key:?} {expected:?} clipped or absent from one card; count={count}; actual={labels:?}");
            }
            // Verify that the exact authored rows/IDs still exist independently
            // of the painted locale and available width. Existing hit tests
            // cover both the local button and row socket at these zooms.
            assert_eq!(cards,before);
        }
    }
}

#[test]
fn actual_audit47_populated_board_authored_glyphs_overview_and_native_hits(){
    use crate::i18n::Locale;
    use iced::advanced::graphics::text::Paragraph as MeasuredParagraph;
    use iced::advanced::text::{Paragraph as _,Text as MeasuredText,LineHeight,Wrapping};
    use iced_tiny_skia::graphics::text::Text as RenderedText;
    let td=tempfile::tempdir().unwrap();let path=td.path().join("Audit47 populated board.nw");
    let db=ProjectDatabase::open(&path).unwrap();db.create_page("Manuscript",PageKind::Page,None).unwrap();let space=db.create_space_file_verified(None).unwrap();
    let board=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse::<i64>().unwrap();
    let world=|kind:&str,name:&str,description:&str|WorldSnapshot{kind:kind.into(),name:name.into(),short_description:description.into(),description:description.into(),..Default::default()};
    let place=world("location","LOC ｶﾀｶﾅ","夜の町");let person=world("character","PC ｶﾞｯｺｳ","人物");
    let entries=[
        ("scene","SC1 ｶﾀｶﾅ North Очень длинное название сцены","SCB ｶﾞｯｺｳ Мир Story",35.,55.,BoardFields{scene_image:Some(place.clone()),scene_participants:vec![Participant{id:1,object:person.clone()}],..Default::default()},json!({"scene_summary":"SCB ｶﾞｯｺｳ Мир Story"})),
        ("character","CH2 人物 かな Елена Long","CHB ｶﾀｶﾅ Appearance",430.,55.,BoardFields{portrait:Some(person),..Default::default()},json!({"appearance":"CHA ｶﾞｯｺｳ Белые волосы","custom_fields":[{"label":"CF ｶﾀｶﾅ","value":"Группа"}]})),
        ("location","LO3 ＡＢＣ：ＮＯＲＴＨ Локация","LOB 中文風景 かな",790.,55.,BoardFields{location_image:Some(place.clone()),..Default::default()},json!({"location_type":"LOT ｶﾀｶﾅ"})),
        ("hub","HU4 ｶﾞｯｺｳ Hub Узел","",35.,350.,BoardFields{hub_context:Some(place),..Default::default()},json!({})),
        ("ending","FI5 日本語 かな Завершение","FIB ｶﾀｶﾅ End",430.,350.,BoardFields::default(),json!({"ending_result":"FIB ｶﾀｶﾅ End"})),
        ("note","Заметка","NTB ｶﾞｯｺｳ Note",790.,350.,BoardFields::default(),json!({})),
    ];
    let mut ids=Vec::new();for (kind,name,body,x,y,fields,extra) in entries{
        let id=db.create_board_card(board,name,kind,x,y).unwrap();let(w,h)=board_cards::new_story_dimensions(kind).unwrap_or((240.,150.));
        db.update_board_card(id,&BoardCardPatch{content:Some(body.into()),width:Some(w),height:Some(h),extra_json:Some(fields.write(&extra.to_string()).unwrap()),..Default::default()}).unwrap();ids.push(id);
    }
    db.create_board_connection(board,ids[0],ids[3],&ConnectionSpec::default()).unwrap();db.create_board_connection(board,ids[3],ids[4],&ConnectionSpec::default()).unwrap();
    let saved=db.list_board_cards(board).unwrap();let saved_edges=db.list_board_connections(board).unwrap();let saved_pages=db.list_pages().unwrap();
    let prior=is_dark();struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}let _restore=Restore(prior);
    crate::settings::with_test_file(td.path().join("settings.json"),||{
        let size=Size::new(1500.,800.);let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));let _=app.update(Message::WindowResized(win,size.width,size.height));app.open_path(path.clone());
        let _=app.update(Message::TreeSelect(space));assert_eq!(app.active_tab(),TabKind::Board);assert_eq!(app.graph_cards,saved);
        app.show_pages=false;app.show_world=false;app.tool_guide_open=false;app.board_entry_fit_pending=None;app.graph_offset=(0.,0.);app.board_zoom=1.;
        let mut tree=Tree::empty();let mut issues=Vec::new();let mut checks=0;
        let pure_names=["Русский Север Long","Елена North","Город City","Перекресток Hub","Финал End","Заметка"];
        for (locale,dark) in Locale::ALL.into_iter().flat_map(|loc|[(loc,true),(loc,false)]){
            app.settings.language=locale;app.settings.dark=dark;set_dark_mode(dark);app.graph_offset=(0.,0.);app.board_zoom=1.;
            // Actual saved board in the real main view, not a separately drawn mockup.
            for level in [100,40]{
                let zoom=app.board_zoom;
                let mut el=app.main_view();tree.diff(el.as_widget());let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                let node=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let theme=app.theme();let palette=theme.extended_palette();let view=Rectangle::with_size(size);
                el.as_widget().draw(&tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&view);
                let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
                for layer in skia.layers(){for item in &layer.text{for text in item.as_slice(){
                    if let RenderedText::Cached{content,font,shaping,size,bounds,clip_bounds,..}=text{
                        let marker=content.split_whitespace().next().unwrap_or("");
                        if ["SC1","SCB","CH2","CHB","CHA","LO3","LOB","LOT","HU4","FI5","FIB","NTB","LOC","PC"].contains(&marker){
                            let para=MeasuredParagraph::with_text(MeasuredText{content,bounds:Size::INFINITY,size:*size,line_height:LineHeight::Relative(1.2),font:*font,horizontal_alignment:iced::alignment::Horizontal::Left,vertical_alignment:iced::alignment::Vertical::Top,shaping:*shaping,wrapping:Wrapping::None});
                            let glyphs=para.buffer().layout_runs().flat_map(|run|run.glyphs.iter()).collect::<Vec<_>>();let missing=glyphs.iter().filter(|g|g.glyph_id==0).count();
                            eprintln!("Audit47 {locale:?}/{dark}/{level}: {content:?} {:?} glyphs={} missing={missing}, bounds={:?} clip={:?}",shaping,glyphs.len(),*bounds*item.transformation(),*clip_bounds*item.transformation());
                            if level==100{checks+=1;if missing>0{issues.push(format!("{locale:?}/{dark}/{content}: {missing} missing"));}}
                            else{issues.push(format!("authored text submitted in overview {locale:?}/{dark}/{content}"));}
                        }
                        labels.push((content.clone(),*bounds*item.transformation()));
                    }
                }}}
                if level==100{for prefix in ["SC1","CH2","LO3","HU4","FI5"]{assert!(labels.iter().any(|(t,_)|t.starts_with(prefix)),"actual authored heading missing: {prefix}");}}
                let tag=format!("audit47-{}-{}-{level}",locale.code(),if dark{"dark"}else{"light"});
                if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){
                    let mut pix=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();let vp=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);
                    skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&vp,&[view],palette.background.base.color,&[]);toolbar_dropdown::tests::save_software_evidence(&pix,PathBuf::from(dir).join(format!("{tag}.png")));
                }
                drop(el);
                let s=app.board_viewport.get().unwrap();let canvas=toolbar_dropdown::tests::geometry(&app,&mut tree,size).0.into_iter().find(|r|(r.width-s.width).abs()<0.1&&(r.height-s.height).abs()<0.1&&r.y>90.).unwrap();
                crate::i18n_catalog::with_locale(locale,||{
                    for c in &app.graph_cards{
                        let ext=board_cards::external_title(c,zoom).unwrap();let shown=ext.content;
                        let center=Point::new(canvas.x+app.graph_offset.0+ext.rect.center_x(),canvas.y+app.graph_offset.1+ext.rect.center_y());
                        assert!(canvas.contains(center),"card {c:?} outside actual board: {canvas:?} {center:?}");
                        let count=labels.iter().filter(|(t,r)|t==&shown&&canvas.contains(r.position())).count();assert_eq!(count,1,"external type duplicate/missing {tag}: {shown:?}");
                        let (_,messages)=toolbar_dropdown::tests::event_at(&app,&mut tree,size,center,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
                        assert!(messages.into_iter().any(|m|matches!(m,Message::BoardContextAt{menu:CtxMenu::BoardCard(id),..}if id==c.id)),"native title hit for {tag} {}",c.id);
                    }
                });
                if level==100{
                    let at=Point::new(canvas.x+5.,canvas.y+5.);for _ in 0..2{
                        let(_,messages)=toolbar_dropdown::tests::event_at(&app,&mut tree,size,at,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Lines{x:0.,y:-4.}}));
                        let m=messages.into_iter().find(|m|matches!(m,Message::GraphZoomAt{..})).expect("native board zoom wheel");let _=app.update(m);
                    }
                    assert!((app.board_zoom-0.404).abs()<0.003);
                }
            }
        }
        assert_eq!(app.graph_cards,saved);assert_eq!(db.list_board_cards(board).unwrap(),saved);assert_eq!(db.list_board_connections(board).unwrap(),saved_edges);assert_eq!(db.list_pages().unwrap(),saved_pages);
        // Pure RU/Latin comparison at identical geometry and themes (no writes).
        for (i,c) in app.graph_cards.iter_mut().enumerate(){c.title=pure_names[i].into();c.content="Обычный русский текст Ordinary Latin".into();c.extra_json="{}".into();}
        app.graph_adaptive_displays.clear();app.graph_snapshot_images.clear();app.settings.language=Locale::Ru;app.graph_offset=(0.,0.);app.board_zoom=1.;
        for dark in [true,false]{app.settings.dark=dark;set_dark_mode(dark);toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("audit47-pure-{dark}"));}
        eprintln!("Audit47 actual authored paint records={checks}, defects={}",issues.len());assert!(checks>=80);assert!(issues.is_empty(),"{issues:#?}");
    });
}

/// Truncated exterior type is itself a native hover target, not only the
/// physical card below it. Verify the actual main-view renderer's full 13px
/// tooltip record, the absent tooltip away from the node, and the same
/// right-click routing (including the special Hub/Final geometry).
#[test]
fn actual_board_overview_exterior_type_hover_and_clear(){
    use crate::i18n::Locale;
    use crate::i18n_catalog::with_locale;
    use iced_tiny_skia::graphics::text::Text as RenderedText;
    let td=tempfile::tempdir().unwrap();
    let path=td.path().join("Audit59 hover.nw");let db=ProjectDatabase::open(&path).unwrap();
    db.create_page("Manuscript",PageKind::Page,None).unwrap();
    let space=db.create_space_file_verified(None).unwrap();
    let board=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse::<i64>().unwrap();
    let kinds=["note","organization","condition","character","hub","ending"];
    let mut ids=Vec::new();
    for (i,kind) in kinds.into_iter().enumerate(){
        let id=db.create_board_card(board,&format!("AUTHORED_SECRET_NAME_{i}"),kind,100.+(i%3) as f64*650.,160.+(i/3) as f64*570.).unwrap();
        let(w,h)=board_cards::new_story_dimensions(kind).unwrap_or((240.,150.));
        db.update_board_card(id,&BoardCardPatch{width:Some(w),height:Some(h),..Default::default()}).unwrap();
        ids.push(id);
    }
    db.create_board_connection(board,ids[0],ids[3],&ConnectionSpec::default()).unwrap();
    let saved=db.list_board_cards(board).unwrap();let edges=db.list_board_connections(board).unwrap();let pages=db.list_pages().unwrap();
    let prior=is_dark();struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}let _r=Restore(prior);
    crate::settings::with_test_file(td.path().join("settings.json"),||{
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));app.open_path(path.clone());
        let _=app.update(Message::TreeSelect(space));assert_eq!(app.active_tab(),TabKind::Board);
        app.show_pages=false;app.show_world=false;app.tool_guide_open=false;app.board_entry_fit_pending=None;app.graph_offset=(31.,40.);
        let mut tree=Tree::empty();let mut failures=Vec::new();let(mut title_hovers,mut body_hovers,mut full_hovers,mut clears,mut native_hits)=(0,0,0,0,0);
        let draw=|app:&App,tree:&mut Tree,canvas:Rectangle,at:Point,expected:&str,tag:Option<&str>|{
            let mut el=app.main_view();tree.diff(el.as_widget());
            let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let theme=app.theme();let palette=theme.extended_palette();let view=Rectangle::with_size(size);
            el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},iced::advanced::Layout::new(&node),mouse::Cursor::Available(at),&view);
            let Renderer::Secondary(mut skia)=r else{panic!()};let mut tooltips=Vec::new();
            for layer in skia.layers(){for item in &layer.text{for text in item.as_slice(){
                if let RenderedText::Cached{content,size,bounds,..}=text{
                    let r=*bounds*item.transformation();
                    if (size.0-13.).abs()<0.01&&canvas.contains(r.position()){
                        tooltips.push(content.clone());
                    }
                }
            }}}
            assert!(!tooltips.iter().any(|t|t.contains("AUTHORED_SECRET")), "authored text leaked into overview tooltip");
            if let (Some(tag),Some(dir))=(tag,std::env::var_os("WW_DROPDOWN_FRAME_DIR")){
                let mut pix=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();
                let vp=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);
                skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&vp,&[view],palette.background.base.color,&[]);
                toolbar_dropdown::tests::save_software_evidence(&pix,PathBuf::from(dir).join(format!("{tag}.png")));
            }
            tooltips.iter().filter(|t|t.as_str()==expected).count()
        };
        for(locale,dark)in [(Locale::Ru,false),(Locale::En,true),(Locale::Es,false),(Locale::ZhHans,true),(Locale::Ja,false)]{
            app.settings.language=locale;app.settings.dark=dark;set_dark_mode(dark);
            for z in [0.12,0.25,0.40]{
                app.board_zoom=z;
                let _=toolbar_dropdown::tests::raster(&app,&mut tree,size,1.); // real paint measures the canvas
                let geometry=toolbar_dropdown::tests::geometry(&app,&mut tree,size).0;let s=app.board_viewport.get().unwrap();
                let canvas=geometry.into_iter().find(|r|(r.width-s.width).abs()<0.1&&(r.height-s.height).abs()<0.1&&r.y>90.).unwrap();
                let tags=format!("audit59-{}-{}-{}",locale.code(),if dark{"dark"}else{"light"},(z*100.)as u32);
                with_locale(locale,||{
                    for c in &app.graph_cards{
                        let ext=board_cards::external_title(c,z).unwrap();let expected=board_cards::display_card_type(&c.card_type);
                        let model=Point::new(ext.rect.center_x()/z,ext.rect.center_y()/z);
                        assert!(!node_contains(c,model),"exterior pointer test accidentally hit body: {} {z}",c.card_type);
                        let at=Point::new(canvas.x+app.graph_offset.0+ext.rect.center_x(),canvas.y+app.graph_offset.1+ext.rect.center_y());
                        assert!(canvas.contains(at));
                        let _=toolbar_dropdown::tests::event_at(&app,&mut tree,size,at,Event::Mouse(mouse::Event::CursorMoved{position:at}));
                        let clipped=ext.content!=expected;
                        let tag=format!("{tags}-{}-title",c.card_type);
                        let count=draw(&app,&mut tree,canvas,at,expected,(c.card_type=="organization"||c.card_type=="hub"||c.card_type=="ending").then_some(tag.as_str()));
                        if clipped{title_hovers+=1;if count!=1{failures.push(format!("{locale:?}/{z}/{}: {:?} -> {expected:?}; tooltip count {count}",c.card_type,ext.content));}}
                        else{full_hovers+=1;assert_eq!(count,0,"full type should not generate redundant hover");}
                        let(_,messages)=toolbar_dropdown::tests::event_at(&app,&mut tree,size,at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)));
                        assert!(messages.into_iter().any(|m|matches!(m,Message::BoardContextAt{menu:CtxMenu::BoardCard(id),..}if id==c.id)));native_hits+=1;
                        if clipped{
                            let body=Point::new(canvas.x+app.graph_offset.0+(c.x as f32+card_size(c).width*0.5)*z,
                                canvas.y+app.graph_offset.1+(c.y as f32+card_size(c).height*0.86)*z);
                            assert!(node_contains(c,graph_screen_to_model(Point::new(body.x-canvas.x,body.y-canvas.y),z,app.graph_offset)));
                            let tag=format!("{tags}-{}-body",c.card_type);
                            assert_eq!(draw(&app,&mut tree,canvas,body,expected,(c.card_type=="organization").then_some(tag.as_str())),1,"existing body tooltip changed");body_hovers+=1;
                        }
                        let away=Point::new(canvas.x+canvas.width-35.,canvas.y+canvas.height-35.);
                        let _=toolbar_dropdown::tests::event_at(&app,&mut tree,size,away,Event::Mouse(mouse::Event::CursorMoved{position:away}));
                        let tag=format!("{tags}-{}-away",c.card_type);
                        assert_eq!(draw(&app,&mut tree,canvas,away,expected,(c.card_type=="organization").then_some(tag.as_str())),0);clears+=1;
                    }
                });
            }
        }
        assert_eq!(app.graph_cards,saved);assert_eq!(db.list_board_cards(board).unwrap(),saved);assert_eq!(db.list_board_connections(board).unwrap(),edges);assert_eq!(db.list_pages().unwrap(),pages);
        eprintln!("Audit59 exterior truncated hovers={title_hovers}; body={body_hovers}; full={full_hovers}; away={clears}; native right clicks={native_hits}; failures={}",failures.len());
        assert!(title_hovers>=15&&full_hovers>=30);assert!(failures.is_empty(),"{failures:#?}");
    });
}

/// Gallery of actual newly inserted dimensions, not hypothetical card sizes.
/// The prior filled/empty gallery remains an exact legacy-geometry fixture.
#[test]
fn actual_new_card_compact_default_gallery_keeps_existing_cards(){
    let td=tempfile::tempdir().unwrap();let path=td.path().join("Audit60 compact cards.nw");let db=ProjectDatabase::open(&path).unwrap();
    db.create_page("Manuscript",PageKind::Page,None).unwrap();let space=db.create_space_file_verified(None).unwrap();
    let board=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse::<i64>().unwrap();
    let legacy_scene=db.create_board_card(board,"Сохранённая сцена","scene",-2200.25,-90.5).unwrap();
    db.update_board_card(legacy_scene,&BoardCardPatch{width:Some(352.),height:Some(230.),content:Some("Старое содержание".into()),..Default::default()}).unwrap();
    let legacy_note=db.create_board_card(board,"Авторская заметка","note",-1700.5,-95.25).unwrap();
    db.update_board_card(legacy_note,&BoardCardPatch{width:Some(411.),height:Some(279.),content:Some("Длинная авторская заметка".into()),extra_json:Some(r#"{"untouched":{"int":123}}"#.into()),..Default::default()}).unwrap();
    db.create_board_connection(board,legacy_scene,legacy_note,&ConnectionSpec::default()).unwrap();
    let old=db.list_board_cards(board).unwrap();let old_edges=db.list_board_connections(board).unwrap();
    let prior=is_dark();struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}let _r=Restore(prior);
    let(story,story_edges)=story();let(materials,material_thumbs)=materials();
    let all:Vec<_>=story.into_iter().chain(materials).collect();
    let images=fixture_images();let no_images=Thumbnails::new();let multi=HashSet::new();let viewport=std::cell::Cell::new(None);let no_edges=Vec::new();
    crate::settings::with_test_file(td.path().join("settings.json"),||{
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));let _=app.update(Message::WindowResized(win,1500.,800.));app.open_path(path.clone());
        let _=app.update(Message::TreeSelect(space));assert_eq!(app.active_tab(),TabKind::Board);
        let mut ids=Vec::new();
        for (i,c) in all.iter().enumerate(){
            let at=Point::new(26.+(i%4) as f32*430.,35.+(i/4) as f32*345.);
            app.add_card_of_type_at(&c.card_type,Some(at));
            let id=app.selected.expect("new card selected");assert!(!ids.contains(&id));ids.push(id);
            let fresh=app.graph_cards.iter().find(|r|r.id==id).unwrap();
            assert_eq!(fresh.card_type,c.card_type);assert_eq!((fresh.x,fresh.y),(at.x as f64,at.y as f64));
            eprintln!("Audit60 actual new {} {}x{} at ({},{})",fresh.card_type,fresh.width,fresh.height,fresh.x,fresh.y);
            assert_eq!((fresh.width,fresh.height),new_story_dimensions(&c.card_type).unwrap_or((360.,230.)));
        }
        let empty=db.list_board_cards(board).unwrap();assert_eq!(&empty[..2],&old);assert_eq!(empty.len(),18);assert_eq!(db.list_board_connections(board).unwrap(),old_edges);
        // Same saved geometry and IDs, only authored fixture contents added.
        for(c,&id)in all.iter().zip(&ids){
            db.update_board_card(id,&BoardCardPatch{title:Some(c.title.clone()),content:Some(c.content.clone()),extra_json:Some(c.extra_json.clone()),..Default::default()}).unwrap();
        }
        for e in story_edges{
            let a=all.iter().position(|c|c.id==e.source_card_id).unwrap();let b=all.iter().position(|c|c.id==e.target_card_id).unwrap();
            db.create_board_connection(board,ids[a],ids[b],&ConnectionSpec{source_anchor:e.source_anchor,target_anchor:e.target_anchor,label:e.label,connection_type:e.connection_type,..Default::default()}).unwrap();
        }
        app.load_graph();let filled=db.list_board_cards(board).unwrap();let links=db.list_board_connections(board).unwrap();
        assert_eq!(&filled[..2],&old);assert_eq!(&links[..old_edges.len()],&old_edges);assert_eq!(filled,app.graph_cards);
        let thumbs:Thumbnails=all.iter().zip(&ids).filter_map(|(c,id)|material_thumbs.get(&c.id).cloned().map(|t|(*id,t))).collect();
        for(old_empty,new_filled)in empty.iter().skip(2).zip(filled.iter().skip(2)){
            assert_eq!((old_empty.id,old_empty.x,old_empty.y,old_empty.width,old_empty.height),(new_filled.id,new_filled.x,new_filled.y,new_filled.width,new_filled.height));
        }
        for (tag,rows) in [("empty",&empty),("filled",&filled)]{
            for group in 0..2{
                let cards:Vec<_>=rows.iter().skip(2+group*8).take(8).enumerate().map(|(i,c)|{
                    let mut c=c.clone();c.x=26.+(i%4) as f64*391.;c.y=35.+(i/4) as f64*345.;c
                }).collect();assert_geometry(&cards);
                let edges=if tag=="filled"&&group==0{&links[old_edges.len()..]}else{&no_edges[..]};
                for(dark,theme,theme_name)in [(true,Theme::Dark,"dark"),(false,Theme::Light,"light")]{
                    set_dark_mode(dark);
                    let frame=render(program(&cards,edges,&viewport,if tag=="filled"{&thumbs}else{&no_images},&images,&multi),&theme,1.,mouse::Cursor::Unavailable);
                    let swap=if dark{detect_png_swizzle(&frame)}else{set_dark_mode(true);let probe=render(program(&cards,edges,&viewport,if tag=="filled"{&thumbs}else{&no_images},&images,&multi),&Theme::Dark,1.,mouse::Cursor::Unavailable);set_dark_mode(false);detect_png_swizzle(&probe)};
                    if let Some(dir)=std::env::var_os("WW_BOARD_COMPACT_FRAMES"){save_capture(&frame,PathBuf::from(dir).join(format!("{tag}-{group}-{theme_name}.png")),swap,dark);}
                }
            }
        }
        // Reopening retains exact storage and legacy geometry.
        app.open_path(path.clone());let _=app.update(Message::TreeSelect(space));assert_eq!(app.graph_cards,filled);
        assert_eq!(db.list_board_cards(board).unwrap(),filled);assert_eq!(db.list_board_connections(board).unwrap(),links);
        let legacy:Vec<_>=old.iter().enumerate().map(|(i,c)|{let mut c=c.clone();c.x=26.+i as f64*510.;c.y=35.;c}).collect();
        for(dark,theme,tag)in [(true,Theme::Dark,"dark"),(false,Theme::Light,"light")]{
            set_dark_mode(dark);let frame=render(program(&legacy,&old_edges,&viewport,&no_images,&images,&multi),&theme,1.,mouse::Cursor::Unavailable);
            let swap=if dark{detect_png_swizzle(&frame)}else{set_dark_mode(true);let probe=render(program(&legacy,&old_edges,&viewport,&no_images,&images,&multi),&Theme::Dark,1.,mouse::Cursor::Unavailable);set_dark_mode(false);detect_png_swizzle(&probe)};
            if let Some(dir)=std::env::var_os("WW_BOARD_COMPACT_FRAMES"){save_capture(&frame,PathBuf::from(dir).join(format!("legacy-{tag}.png")),swap,dark);}
        }
    });
}

/// Real renderer evidence at the user's two fixed overview/detail zooms.
/// The test is intentionally independent of private layout helpers, so the
/// same fixture and test are runnable against the previous composition.
#[test]
fn actual_card_composition_fixed_geometry_gallery(){
    let (story,edges)=story();let (materials,thumbs)=materials();
    let images=fixture_images();let no_images=Thumbnails::new();let no_edges=Vec::new();
    let multi=HashSet::new();let viewport=std::cell::Cell::new(None);
    let prior=is_dark();struct Restore(bool);impl Drop for Restore{fn drop(&mut self){set_dark_mode(self.0);}}let _r=Restore(prior);
    set_dark_mode(true);
    for (group,base,links,thumbnails) in [("story",&story,&edges,&no_images),("materials",&materials,&no_edges,&thumbs)]{
        for tag in ["empty","filled"]{
            let mut cards=base.to_vec();
            if tag=="empty"{for c in &mut cards{
                c.title=board_cards::display_card_type(&c.card_type).to_owned();c.content.clear();c.extra_json="{}".into();
            }}
            let original_geometry:Vec<_>=base.iter().map(|c|(c.id,c.x,c.y,c.width,c.height)).collect();
            let no_data=Vec::new();
            let actual_links=if tag=="empty"{&no_data}else{links};
            let actual_thumbs=if tag=="empty"{&no_images}else{thumbnails};
            for (name,zoom,logical) in [("detail",1.,Size::new(1760.,900.)),("overview",0.565,Size::new(1100.,580.))]{
                let graph=GraphCanvas{zoom,..program(&cards,actual_links,&viewport,actual_thumbs,&images,&multi)};
                let frame=render_at(graph,&Theme::Dark,1.,mouse::Cursor::Unavailable,logical);
                assert_eq!((frame.width(),frame.height()),(logical.width as u32,logical.height as u32));
                let swap=detect_png_swizzle(&frame);
                if let Some(dir)=std::env::var_os("WW_CARD_COMPOSITION_FRAMES"){
                    save_capture(&frame,PathBuf::from(dir).join(format!("{group}-{tag}-{name}.png")),swap,true);
                }
                assert_eq!(cards.iter().map(|c|(c.id,c.x,c.y,c.width,c.height)).collect::<Vec<_>>(),original_geometry);
            }
        }
    }
}
