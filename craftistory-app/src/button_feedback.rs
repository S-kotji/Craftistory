//! Uniform pointer feedback, paint-only. Iced's native button decides when a
//! press begins and when it publishes; neither layout nor input is replaced.
use super::*;

fn mix(a:Color,b:Color,t:f32)->Color{
    Color::from_rgba(a.r+(b.r-a.r)*t,a.g+(b.g-a.g)*t,a.b+(b.b-a.b)*t,a.a+(b.a-a.a)*t)
}
fn opaque_fill(style:&button::Style)->Color{
    match style.background{
        Some(Background::Color(c)) if c.a>0.=>c,
        _=>pal_panel_alt(),
    }
}
fn ink(color:Color)->Color{
    if board_cards::contrast_ratio(color,Color::BLACK)>=board_cards::contrast_ratio(color,Color::WHITE){Color::BLACK}else{Color::WHITE}
}
/// Keep the style's established idle paint and selected fill. A strong border
/// and deeper fill distinguish a held mouse button even if an accent equals
/// the default surface or is pure white/black. Never reduce text contrast on
/// a selected/accent-colored button (fixed-color SVG children also stay put).
pub(super) fn control(mut base:button::Style,status:button::Status,accented:bool)->button::Style{
    match status{
        button::Status::Active=>{},
        button::Status::Disabled=>{
            // Selected tool SVGs already carry a foreground chosen against
            // the accent (dark ink on pale accents, white ink on dark ones).
            // Muting them to the *theme* background can make them disappear
            // when the user's accent is the opposite of that theme. Keep a
            // muted version of the selected accent and maintain real baked
            // icon contrast; disabled input still has no hover/press state.
            if accented&&base.text_color==on_accent()&&matches!(base.background,Some(Background::Color(c)) if c==pal_accent()){
                let fg=if accent_is_light(){hex(0x111111)}else if is_dark(){hex(0xF4F7FA)}else{hex(0xF7F7F7)};
                let original=pal_accent();
                let toward=if accent_is_light(){Color::WHITE}else{Color::BLACK};
                let muted=mix(original,fg,0.18);
                // Allow margin for antialiasing and actual 8-bit SVG rasterization.
                let mut fill=if board_cards::contrast_ratio(fg,muted)>=6.0{muted}else{mix(original,toward,0.18)};
                if board_cards::contrast_ratio(fg,fill)<6.0{
                    // A saturated custom accent may already have marginal
                    // contrast. Move only as far toward the safe end as needed.
                    let (mut lo,mut hi)=(0.,1.);
                    for _ in 0..12{let mid=(lo+hi)*0.5;if board_cards::contrast_ratio(fg,mix(fill,toward,mid))>=6.0{hi=mid;}else{lo=mid;}}
                    fill=mix(fill,toward,hi);
                }
                let soft=mix(base.text_color,fill,0.20);
                if board_cards::contrast_ratio(soft,fill)>=4.5{base.text_color=soft;}
                base.background=Some(Background::Color(fill));
            }else{
                base.text_color=pal_muted();
                // Ordinary disabled controls retain neutral theme paint.
                if matches!(base.background,Some(Background::Color(c)) if c.a>0.){
                    base.background=Some(Background::Color(pal_bg()));
                }
            }
            if base.border.width>0. {base.border.color=pal_border();base.border.width=1.;}
        }
        button::Status::Hovered|button::Status::Pressed=>{
            let pressed=status==button::Status::Pressed;
            let fill=opaque_fill(&base);
            let toward=if accented{if base.text_color==Color::BLACK{Color::WHITE}else{Color::BLACK}}else{pal_text()};
            let fill=mix(fill,toward,if pressed{0.16}else{0.04});
            base.background=Some(Background::Color(fill));
            base.border.color=if pressed{ink(fill)}else{board_cards::contrasting_accent(fill,3.)};
            base.border.width=if pressed{2.5}else{base.border.width.max(1.)};
        }
    }
    base
}
/// A color chip is a color sample: don't change the actual RGB. Widen its
/// contrast-correct border instead; selected idle indicator stays untouched.
pub(super) fn swatch(mut base:button::Style,status:button::Status)->button::Style{
    let fill=opaque_fill(&base);
    match status{
        button::Status::Active=>{},
        button::Status::Disabled=>{base.border.color=pal_border();base.border.width=1.;base.text_color=pal_muted();},
        button::Status::Hovered=>{base.border.color=ink(fill);base.border.width=base.border.width.max(2.)+0.5;},
        button::Status::Pressed=>{base.border.color=ink(fill);base.border.width=3.5;},
    }
    base
}
pub(super) fn tab_text(theme:&Theme,status:button::Status)->button::Style{
    let mut base=button::text(theme,status);
    // Native text-only tabs previously only dimmed label opacity on hover;
    // this also makes icon-only close controls visually react to a press.
    if matches!(status,button::Status::Hovered|button::Status::Pressed){
        base.border.radius=RADIUS_CTRL.into();
    }
    control(base,status,false)
}

#[cfg(test)]
mod tests{
    use super::*;
    use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell};
    const WIDTH:u32=330;const HEIGHT:u32=180;
    fn screen()->Rectangle{Rectangle::with_size(Size::new(WIDTH as f32,HEIGHT as f32))}
    fn renderer()->Renderer{Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)))}
    fn pixels(el:&Element<'_,Message>,tree:&mut Tree,theme:&Theme,cursor:mouse::Cursor)->(Rectangle,Vec<u8>){
        let mut r=renderer();let screen=screen();
        let root=el.as_widget().layout(tree,&r,&layout::Limits::new(Size::ZERO,screen.size()));
        let node=Layout::new(&root);let bounds=node.bounds();
        el.as_widget().draw(tree,&mut r,theme,&renderer::Style{text_color:pal_text()},node,cursor,&screen);
        let Renderer::Secondary(mut skia)=r else{panic!()};let physical=Size::new(WIDTH,HEIGHT);
        let mut map=tiny_skia::Pixmap::new(WIDTH,HEIGHT).unwrap();let mut mask=tiny_skia::Mask::new(WIDTH,HEIGHT).unwrap();
        let vp=iced::advanced::graphics::Viewport::with_physical_size(physical,1.);
        skia.draw::<&str>(&mut map.as_mut(),&mut mask,&vp,&[screen],pal_panel(),&[]);
        (bounds,map.data().to_vec())
    }
    fn dispatch(el:&mut Element<'_,Message>,tree:&mut Tree,at:Point,event:Event)->Vec<Message>{
        let r=renderer();let screen=screen();let root=el.as_widget().layout(tree,&r,&layout::Limits::new(Size::ZERO,screen.size()));
        let mut msgs=Vec::new();let mut shell=Shell::new(&mut msgs);let mut cb=iced::advanced::clipboard::Null;
        el.as_widget_mut().on_event(tree,event,Layout::new(&root),mouse::Cursor::Available(at),&r,&mut cb,&mut shell,&screen);
        drop(shell);msgs
    }
    fn compare_within(a:&[u8],b:&[u8],bounds:Rectangle,min:usize){
        let mut changes=0;
        for (i,(a,b)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate(){if a!=b{
            let x=(i%WIDTH as usize) as f32+0.5;let y=(i/WIDTH as usize) as f32+0.5;
            assert!(bounds.expand(1.).contains(Point::new(x,y)),"state changed pixels outside actual control: {x},{y} {bounds:?}");changes+=1;
        }}
        assert!(changes>=min,"insufficient visible feedback: only {changes} pixels");
    }
    fn test_control(name:&str,mut el:Element<'_,Message>,theme:&Theme,enabled:bool){
        let mut tree=Tree::new(el.as_widget());let (bounds,idle)=pixels(&el,&mut tree,theme,mouse::Cursor::Unavailable);
        let at=bounds.center();let outside=Point::new(WIDTH as f32-2.,HEIGHT as f32-2.);let cursor=mouse::Cursor::Available(at);
        let (hover_bounds,hover)=pixels(&el,&mut tree,theme,cursor);assert_eq!(bounds,hover_bounds,"{name}");
        let down=||Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));let up=||Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        assert!(dispatch(&mut el,&mut tree,at,down()).is_empty(),"{name} acted on press-down");
        let (held_bounds,held)=pixels(&el,&mut tree,theme,cursor);assert_eq!(bounds,held_bounds,"{name}");
        if enabled{
            // These are actual TinySkia frames, not merely style equality.
            compare_within(&idle,&hover,bounds,12);compare_within(&hover,&held,bounds,12);
            let default=if is_dark(){settings::DARK_DEFAULT_ACCENT}else{settings::LIGHT_DEFAULT_ACCENT};
            if pal_accent_rgb()==default&&matches!(name,"text/home/dialog/destructive"|"selected icon/drawing/tool"|"document tab close"){
                if let Some(dir)=std::env::var_os("WW_BUTTON_FRAME_DIR"){
                    let label=match name{"text/home/dialog/destructive"=>"text","selected icon/drawing/tool"=>"selected-icon",_=>"tab-close"};
                    for (state,pixels) in [("idle",&idle),("hover",&hover),("held",&held)]{
                        let path=std::path::Path::new(&dir).join(format!("{label}-{}-{state}.png",if is_dark(){"dark"}else{"light"}));
                        ::image::RgbaImage::from_raw(WIDTH,HEIGHT,pixels.clone()).unwrap().save(path).unwrap();
                    }
                }
            }
            let _=dispatch(&mut el,&mut tree,outside,Event::Mouse(mouse::Event::CursorMoved{position:outside}));
            assert_eq!(pixels(&el,&mut tree,theme,mouse::Cursor::Available(outside)).1,idle,"{name} held away from button");
            assert!(dispatch(&mut el,&mut tree,outside,up()).is_empty(),"{name} release outside acted");
            assert_eq!(pixels(&el,&mut tree,theme,cursor).1,hover,"{name} stale press after cancel");
            assert!(dispatch(&mut el,&mut tree,at,down()).is_empty());
            assert_eq!(pixels(&el,&mut tree,theme,cursor).1,held);
            assert_eq!(dispatch(&mut el,&mut tree,at,up()).len(),1,"{name} missing/duplicate native action");
            assert_eq!(pixels(&el,&mut tree,theme,cursor).1,hover,"{name} stale press after click");
        }else{
            assert_eq!(idle,hover,"{name} false hover when disabled");assert_eq!(idle,held,"{name} false pressed when disabled");
            assert!(dispatch(&mut el,&mut tree,at,up()).is_empty(),"{name} disabled acted");
        }
        // A physical keyboard event is not a pointer press. Existing global
        // shortcuts still route outside these controls; no fake held state.
        let key=Key::Named(Named::Enter);
        let _=dispatch(&mut el,&mut tree,at,Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,
            physical_key:keyboard::key::Physical::Code(keyboard::key::Code::Enter),location:keyboard::Location::Standard,
            modifiers:Modifiers::empty(),text:None}));
        assert_eq!(pixels(&el,&mut tree,theme,cursor).1,hover,"{name} keyboard painted pointer press");
    }
    #[test]
    fn button_feedback_native_frames_each_style_family_and_disabled_controls(){
        // Existing tests use shared atomic palette; run with the app test
        // runner's single test thread just like other native paint tests.
        let before=is_dark();let old_dark=DARK_ACCENT_RGB.load(std::sync::atomic::Ordering::Relaxed);
        let old_light=LIGHT_ACCENT_RGB.load(std::sync::atomic::Ordering::Relaxed);
        for dark in [false,true]{set_dark_mode(dark);let theme=if dark{Theme::Dark}else{Theme::Light};
            for accent in [0x000000,0xFFFFFF,0x3975B7,if dark{settings::DARK_DEFAULT_ACCENT}else{settings::LIGHT_DEFAULT_ACCENT}]{
                let a=if dark{&DARK_ACCENT_RGB}else{&LIGHT_ACCENT_RGB};a.store(accent,std::sync::atomic::Ordering::Relaxed);
                test_control("text/home/dialog/destructive",text_btn("Удалить",Message::Noop).into(),&theme,true);
                test_control("icon/editor/map/board",compact_icon_button(ICON_PLUS,Message::Noop,false).into(),&theme,true);
                test_control("selected icon/drawing/tool",compact_icon_button(ICON_PLUS,Message::Noop,true).into(),&theme,true);
                test_control("selected mode tab",tab_button("Текст",true,TabKind::Editor),&theme,true);
                test_control("system top menu",top_menu_button("Файл",Menu::File,false).on_press(Message::Noop).into(),&theme,true);
                test_control("top export",top_menu_button("Экспорт",Menu::Export,false).on_press(Message::Noop).into(),&theme,true);
                test_control("menu/tree flat",button(text("Страница")).style(flat_button_style(false)).on_press(Message::Noop).into(),&theme,true);
                test_control("selected tree flat",button(text("Страница")).style(flat_button_style(true)).on_press(Message::Noop).into(),&theme,true);
                test_control("font/dropdown item",button(text("Формат")).style(|_,s|menu_item_style(false,s)).on_press(Message::Noop).into(),&theme,true);
                test_control("selected font/dropdown item",button(text("Формат")).style(|_,s|menu_item_style(true,s)).on_press(Message::Noop).into(),&theme,true);
                test_control("document tab select",button(text("Рукопись")).style(tab_text).on_press(Message::Noop).into(),&theme,true);
                test_control("document tab close",button(toolbar_icon(ICON_CLOSE,false)).style(tab_text).on_press(Message::Noop).into(),&theme,true);
                for selected in [false,true]{
                    for color in [0x000000,0xFFFFFF,0xE53935]{
                        let style=move |_:&Theme,status|swatch(button::Style{background:Some(Background::Color(hex(color))),
                            border:Border{color:if selected{pal_text()}else{pal_border()},width:if selected{2.}else{1.},radius:12.0.into()},..Default::default()},status);
                        for status in [button::Status::Active,button::Status::Hovered,button::Status::Pressed,button::Status::Disabled]{assert_eq!(style(&theme,status).background,Some(Background::Color(hex(color))));}
                        test_control("drawing/settings swatch",button(text("")).width(24.).height(24.).style(style).on_press(Message::Noop).into(),&theme,true);
                    }
                }
                test_control("disabled primary",button(text("Сохранить")).style(ui_btn_style(true)).into(),&theme,false);
                test_control("disabled secondary",button(text("Сохранить")).style(ui_btn_style(false)).into(),&theme,false);
                test_control("disabled top Export",top_menu_button("Экспорт",Menu::Export,false).into(),&theme,false);
            }
        }
        set_dark_mode(before);DARK_ACCENT_RGB.store(old_dark,std::sync::atomic::Ordering::Relaxed);LIGHT_ACCENT_RGB.store(old_light,std::sync::atomic::Ordering::Relaxed);
    }
    #[test]
    fn button_feedback_canvas_exact_inline_press_and_release(){
        let dark_before=is_dark();
        for dark in [false,true]{set_dark_mode(dark);let theme=if dark{Theme::Dark}else{Theme::Light};
            // Every test card sits alone, with enough room to release outside.
            for kind in ["scene","choice","note","ending","character","jump"]{
                let cards=[BoardCard{id:9,card_type:kind.into(),title:"Проверка".into(),x:25.,y:18.,width:250.,height:142.,extra_json:"{}".into(),..Default::default()}];
                let viewport=std::cell::Cell::new(None);let images=HashMap::new();let multi=HashSet::new();let edges=[];
                let graph=GraphCanvas{locale:i18n_catalog::current_locale(),cards:&cards,edges:&edges,selected:None,zoom:1.,viewport:&viewport,offset:(0.,0.),pan_active:false,native_surface:None,image_handles:&images,snapshot_images:std::sync::LazyLock::force(&EMPTY_BOARD_SNAPSHOT_IMAGES),adaptive_displays:&board_adaptive_canvas::EMPTY_DISPLAYS,dragged_world_kind:None,
                    port_from:None,port_pointer:None,port_anchor:None,choice_label:None,pending_target_anchor:None,drag_active:false,link_mode:false,selected_edge:None,multi:&multi,band:None};
                let by_id=HashMap::from([(9,&cards[0])]);let mut zones=Vec::<(Point,Rectangle,board_cards::CardControl)>::new();
                for y in (18..160).step_by(2){for x in (25..275).step_by(2){
                    let at=Point::new(x as f32,y as f32);
                    if let Some((_,action))=graph.inline_at(at,1.){
                        if let Some(rect)=board_cards::control_feedback_rect(&cards[0],at,1.,&action,&[],&by_id){
                            if !zones.iter().any(|(_,r,a)|*r==rect&&*a==action){zones.push((at,rect,action));}
                        }
                    }
                }}
                assert!(!zones.is_empty(),"no real {kind} controls found");
                let mut el:Element<'_,Message>=Canvas::new(graph).width(WIDTH as f32).height(HEIGHT as f32).into();
                let mut tree=Tree::new(el.as_widget());let outside=Point::new(319.,173.);
                for (at,zone,action) in zones{
                    let cursor=mouse::Cursor::Available(at);let (_,hover)=pixels(&el,&mut tree,&theme,cursor);
                    let down=||Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));let up=||Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
                    assert!(dispatch(&mut el,&mut tree,at,down()).is_empty(),"canvas {kind}/{action:?} acted on press-down");
                    let (_,held)=pixels(&el,&mut tree,&theme,cursor);
                    compare_within(&hover,&held,zone,12);
                    assert!(dispatch(&mut el,&mut tree,outside,up()).is_empty(),"canvas {kind}/{action:?} acted after outside release");
                    assert_eq!(pixels(&el,&mut tree,&theme,cursor).1,hover,"canvas stale held paint");
                    assert!(dispatch(&mut el,&mut tree,at,down()).is_empty());
                    assert_eq!(pixels(&el,&mut tree,&theme,cursor).1,held);
                    let actual=dispatch(&mut el,&mut tree,at,up());
                    // The title rename action needs an active native surface;
                    // this fixture intentionally drives the standalone canvas.
                    let expected=if action==board_cards::CardControl::RenameTitle{0}else{1};
                    assert_eq!(actual.len(),expected,"wrong release for {kind}/{action:?}: {actual:?}");
                    assert_eq!(pixels(&el,&mut tree,&theme,cursor).1,hover);
                }
            }
        }
        set_dark_mode(dark_before);
    }

    #[test]
    fn button_feedback_native_pick_trigger_opened_and_disabled(){
        let before=is_dark();
        for dark in [false,true]{set_dark_mode(dark);let theme=if dark{Theme::Dark}else{Theme::Light};
            let pick=||pick_list(vec!["12".to_string(),"16".to_string()],Some("12".to_string()),Message::SizePicked).width(80.).style(combo_style).menu_style(combo_menu_style);
            let mut el:Element<'_,Message>=pick().into();let mut tree=Tree::new(el.as_widget());let (bounds,idle)=pixels(&el,&mut tree,&theme,mouse::Cursor::Unavailable);
            let at=bounds.center();let cursor=mouse::Cursor::Available(at);let (_,hover)=pixels(&el,&mut tree,&theme,cursor);
            compare_within(&idle,&hover,bounds,12);
            let press=||Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
            assert!(dispatch(&mut el,&mut tree,at,press()).is_empty());let (_,opened)=pixels(&el,&mut tree,&theme,cursor);
            compare_within(&hover,&opened,bounds,12);
            // Open state persists when the pointer leaves for the popup list.
            assert_eq!(pixels(&el,&mut tree,&theme,mouse::Cursor::Unavailable).1,opened);
            let _=dispatch(&mut el,&mut tree,Point::new(319.,173.),press());
            assert_eq!(pixels(&el,&mut tree,&theme,cursor).1,hover);
            let disabled:Element<'_,Message>=Element::new(DisabledParagraphCombo{child:pick().style(|t,s|paragraph_combo_style(t,s,true)).into()});
            test_control("disabled paragraph select",disabled,&theme,false);
        }
        set_dark_mode(before);
    }

    #[test]
    fn button_feedback_disabled_selected_baked_svg_contrast_matrix(){
        let before=is_dark();let old_dark=DARK_ACCENT_RGB.load(std::sync::atomic::Ordering::Relaxed);
        let old_light=LIGHT_ACCENT_RGB.load(std::sync::atomic::Ordering::Relaxed);
        for dark in [false,true]{set_dark_mode(dark);let theme=if dark{Theme::Dark}else{Theme::Light};
            for accent in [0x000000,0xFFFFFF,0x3975B7,0xB700DD,0x00A500]{
                let a=if dark{&DARK_ACCENT_RGB}else{&LIGHT_ACCENT_RGB};a.store(accent,std::sync::atomic::Ordering::Relaxed);
                for (name,bytes) in [("selected-pencil",include_bytes!("../assets/icons/map-pencil.svg").as_slice()),("selected-eraser",ICON_ERASER),("selected-finish",ICON_SELECT)]{
                    // The same native widget composition and baked SVG used
                    // by pending/unavailable selected drawing tools. No SVG
                    // filter or synthetic foreground substitutes the asset.
                    let make=|enabled:bool|->Element<'_,Message>{
                        button(container(toolbar_icon(bytes,true)).center(Length::Fill)).width(TOOL_BTN).height(TOOL_BTN)
                            .padding(4).style(ui_btn_style(true)).on_press_maybe(enabled.then_some(Message::Noop)).into()
                    };
                    let mut disabled=make(false);let mut tree=Tree::new(disabled.as_widget());let (bounds,frame)=pixels(&disabled,&mut tree,&theme,mouse::Cursor::Unavailable);
                    let fill=match ui_btn_style(true)(&theme,button::Status::Disabled).background{Some(Background::Color(c))=>c,_=>panic!()};
                    let count=frame.chunks_exact(4).enumerate().filter(|(i,px)|{
                        let x=(*i%WIDTH as usize) as f32+0.5;let y=(*i/WIDTH as usize) as f32+0.5;
                        // Exclude the border; count only the *rasterized asset*
                        // pixels inside its 18px content box.
                        let center=Rectangle::new(Point::new(bounds.center_x()-9.,bounds.center_y()-9.),Size::new(18.,18.));
                        center.contains(Point::new(x,y))&&board_cards::contrast_ratio(Color::from_rgb8(px[0],px[1],px[2]),fill)>=4.5
                    }).count();
                    assert!(count>=5,"actual disabled baked SVG contrast {dark}/{accent:06x}/{name}, only {count} visible pixels");
                    let enabled=make(true);let mut enabled_tree=Tree::new(enabled.as_widget());
                    assert_ne!(pixels(&enabled,&mut enabled_tree,&theme,mouse::Cursor::Unavailable).1,frame,"disabled selected visually identical to enabled");
                    let at=bounds.center();let c=mouse::Cursor::Available(at);
                    assert_eq!(pixels(&disabled,&mut tree,&theme,c).1,frame,"disabled selected false hover");
                    assert!(dispatch(&mut disabled,&mut tree,at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))).is_empty());
                    assert_eq!(pixels(&disabled,&mut tree,&theme,c).1,frame,"disabled selected false held");
                    assert!(dispatch(&mut disabled,&mut tree,at,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))).is_empty());
                    println!("disabled SVG {dark}/{accent:06x}/{name}: {count} rendered >4.5:1 pixels");
                    if let Some(dir)=std::env::var_os("WW_BUTTON_FRAME_DIR"){
                        if matches!(accent,0x000000|0xFFFFFF){
                            let path=std::path::Path::new(&dir).join(format!("{name}-disabled-{}-{accent:06x}.png",if dark{"dark"}else{"light"}));
                            ::image::RgbaImage::from_raw(WIDTH,HEIGHT,frame).unwrap().save(path).unwrap();
                        }
                    }
                }
            }
        }
        set_dark_mode(before);DARK_ACCENT_RGB.store(old_dark,std::sync::atomic::Ordering::Relaxed);LIGHT_ACCENT_RGB.store(old_light,std::sync::atomic::Ordering::Relaxed);
    }

}
