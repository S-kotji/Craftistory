//! Compact, read-only descriptions of the actual toolbar controls.
use super::*;
use iced::widget::column;

struct Entry { icon: &'static [u8], label: &'static str, detail: &'static str }
const fn e(icon: &'static [u8], label: &'static str, detail: &'static str)->Entry{Entry{icon,label,detail}}
const EDITOR:&[Entry]=&[
    e(ICON_UNDO,"Отмена","Вернуть предыдущее действие (Ctrl+Z)."),
    e(ICON_REDO,"Повтор","Повторить отменённое действие (Ctrl+Y)."),
    e(include_bytes!("../assets/icons/guide-style.svg"),"Стиль","Обычный текст или заголовок."),
    e(include_bytes!("../assets/icons/guide-font.svg"),"Шрифт и размер","Выбрать гарнитуру и размер текста."),
    e(ICON_BOLD,"Полужирный","Выделить текст жирным."),
    e(ICON_ITALIC,"Курсив","Выделить текст курсивом."),
    e(ICON_UNDERLINE,"Подчёркнутый","Подчеркнуть текст."),
    e(include_bytes!("../assets/icons/text-color-palette.svg"),"Цвет текста","Выбрать оттенок текста."),
    e(ICON_ALIGN_LEFT,"Выравнивание","Расположить абзац слева, по центру, справа или по ширине."),
    e(include_bytes!("../assets/icons/005-list-bullets.svg"),"Список","Маркеры, цифры, буквы или римские числа."),
    e(ICON_QUOTE,"Цитата","Оформить абзац как цитату; повторный щелчок снимает оформление."),
    e(ICON_LINK,"Гиперссылка","Вставить ссылку на страницу проекта или адрес."),
    e(include_bytes!("../assets/icons/guide-pdf-export.svg"),"Вёрстка и PDF","Экспорт справа вверху. Ссылки на объекты мира по умолчанию не печатаются как активные; включите «Печатать ссылки на объекты мира как текст» и обновите предпросмотр. Исходные ссылки сохранятся."),
    e(ICON_IMAGE,"Изображение","Добавить изображение в документ."),
    e(ICON_TABLE,"Таблица","Вставить таблицу выбранного размера."),
    e(include_bytes!("../assets/icons/map-pencil.svg"),"Рисование","Первый щелчок — рисование. Над «Закончить рисование» выберите карандаш, маркер, фломастер, кисть или ластик. Повторный щелчок по активной кнопке рисования (кроме ластика) — цвет и толщина. Выход — кнопка завершения или Esc."),
    e(ICON_ERASER,"Ластик","Выбрать ластик над «Закончить рисование», провести по участку пометки и отпустить кнопку. Щёлкнуть значок карандаша рядом, чтобы рисовать снова. Ctrl+Z — отмена; Ctrl+Y — повтор."),
    e(include_bytes!("../assets/icons/map-inspector.svg"),"Руководство","Открыть или закрыть это руководство."),
];
const BOARD:&[Entry]=&[
    e(include_bytes!("../assets/icons/board-play.svg"),"Пройти историю","Посмотреть сюжет по его веткам."),
    e(include_bytes!("../assets/icons/board-validate.svg"),"Проверить связи","Найти тупики и пропущенные переходы."),
    e(ICON_LINK,"Связать карточки","Потянуть связь от кружка карточки к другой карточке."),
    e(ICON_VIEW_GRID,"Показать всю доску","Вместить текущую схему в рабочую область."),
    e(ICON_PLOT_LAYOUT,"Расположить узлы","Автоматически выровнять карточки по связям."),
    e(ICON_CARD_NEW,"Добавить карточку","Выбрать тип и создать карточку истории."),
    e(include_bytes!("../assets/icons/map-inspector.svg"),"Руководство","Открыть или закрыть это руководство."),
];
const MAP:&[Entry]=&[
    e(ICON_MARKER_NEW,"Добавить место","Щёлкнуть на карте, указать название."),
    e(ICON_LINK_CARDS,"Соединить места","Выбрать первую и вторую метки."),
    e(include_bytes!("../assets/icons/map-pencil.svg"),"Карандаш","Первый щелчок — рисование. Карандаш и ластик — над «Закончить рисование». Повторный щелчок по карандашу на панели — палитра цвета. Выход — кнопка завершения или Esc."),
    e(ICON_ERASER,"Ластик","Выбрать ластик над «Закончить рисование», провести по участку штриха и отпустить кнопку. Щёлкнуть значок карандаша рядом, чтобы рисовать снова. Ctrl+Z — отмена; Ctrl+Y — повтор."),
    e(include_bytes!("../assets/icons/map-clear-drawings.svg"),"Очистить рисунок","Удалить только штрихи. Ctrl+Z отменяет, Ctrl+Y повторяет."),
    e(ICON_SEARCH,"Найти место","Найти метку по имени (Ctrl+F)."),
    e(ICON_LABELS_ON,"Подписи","Показать или скрыть названия меток."),
    e(include_bytes!("../assets/icons/map-fit.svg"),"Обзор всей карты","Вместить все места и рисунок."),
    e(include_bytes!("../assets/icons/map-inspector.svg"),"Руководство","Выбрать метку или маршрут для просмотра; скрыть или показать эту панель."),
];
fn guide_item(entry:&Entry)->Element<'static,Message>{
    let marker:Element<'static,Message>=container(toolbar_icon(entry.icon,false))
        .center(Length::Fixed(28.)).into();
    row![marker,column![text(entry.label).size(FONT_UI),text(entry.detail).size(FONT_SMALL).color(pal_muted())].spacing(2).width(Length::Fill)]
        .spacing(8).align_y(iced::Alignment::Start).width(Length::Fill).into()
}
pub(super) fn guide_body(mode:TabKind)->Element<'static,Message>{
    let entries=match mode{TabKind::Editor=>EDITOR,TabKind::Board=>BOARD,TabKind::Map=>MAP};
    let mut list=column![text("Как пользоваться").size(15)].spacing(8);
    // All three inspectors use the same narrow, vertically scrollable list.
    for entry in entries{list=list.push(guide_item(entry));}
    if mode==TabKind::Map{list=list.push(hline()).push(text("Фон карты: щёлкните правой кнопкой на свободном месте и выберите команду фона.").size(FONT_SMALL).color(pal_muted()));}
    list.into()
}

// Match the existing map inspector geometry; only the main working body
// is split, never the toolbar or the window.
pub(super) const GUIDE_WIDTH:f32=205.;
pub(super) const GUIDE_SIDE_MIN_WIDTH:f32=460.;

pub(super) fn guide_tooltip(open:bool)->&'static str {
    if open {"Скрыть руководство"} else {"Показать руководство"}
}

impl App {
    pub(super) fn guide_docks_left(&self)->bool{
        self.settings.toolbar_alignment==settings::ToolbarAlignment::Right
    }
    pub(super) fn guide_horizontal_edge(&self)->iced::alignment::Horizontal {
        if self.guide_docks_left(){iced::alignment::Horizontal::Left}else{iced::alignment::Horizontal::Right}
    }
    pub(super) fn guide_visible(&self)->bool {
        self.project.is_some() && if self.map_view {!self.map_studio.folded} else {self.tool_guide_open}
    }
    pub(super) fn tool_guide_button(&self)->Element<'static,Message>{
        outlined_icon_button(include_bytes!("../assets/icons/map-inspector.svg"),guide_tooltip(self.tool_guide_open),Message::ToolGuideToggle,self.tool_guide_open,TOOL_BTN,TOOL_BTN)
    }
    pub(super) fn close_tool_guide(&mut self){
        self.tool_guide_open=false;
    }
    pub(super) fn tool_guide_panel(&self, side:bool)->Element<'_,Message>{
        let mode=self.active_tab();
        let heading=match mode{TabKind::Editor=>"РЕДАКТОР",TabKind::Board=>"ДОСКА",TabKind::Map=>"КАРТА МИРА"};
        let fields=column![
            row![text(heading).size(FONT_SMALL).color(pal_muted()),horizontal_space(),
                outlined_icon_button(ICON_CLOSE,guide_tooltip(true),Message::ToolGuideClose,false,TOOL_BTN,TOOL_BTN)]
                .align_y(iced::Alignment::Center),
            text("Руководство").size(20),
            hline(),
            guide_body(mode),
        ].spacing(8).width(Length::Fill).padding(10);
        let panel=container(scrollable(fields)).style(|_| container::Style{
            background:Some(Background::Color(pal_panel())),
            border:Border{color:pal_border(),width:1.,..Default::default()},..Default::default()
        });
        let panel:Element<'_,Message>=if side {panel.height(Length::Fill).width(GUIDE_WIDTH).into()}
        else {panel.width(Length::Fill).height((self.window_h*0.4).min(GUIDE_WIDTH)).into()};
        let paint=self.popup_motion.guide_paint(self.tool_guide_open).unwrap_or(popup_motion::Paint::FULL);
        popup_motion::dock_panel(panel,paint,if !side{popup_motion::RevealEdge::Bottom}else if self.guide_docks_left(){popup_motion::RevealEdge::Left}else{popup_motion::RevealEdge::Right})
    }

}

#[cfg(test)]
mod tests{
    use super::*;
    use iced::advanced::{layout,renderer,widget::Tree};
    fn software()->Renderer{Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)))}
    fn click_last(app:&mut App,width:f32){
        let size=Size::new(width,320.);let viewport=Rectangle::with_size(size);let r=software();
        let mut element=app.toolbar();let mut tree=Tree::new(element.as_widget());
        let node=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(Size::ZERO,size));
        let cursor=mouse::Cursor::Available(Point::new(width-20.,20.));
        let mut msgs=Vec::new();let mut cb=iced::advanced::clipboard::Null;
        let mut shell=iced::advanced::Shell::new(&mut msgs);
        for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
            element.as_widget_mut().on_event(&mut tree,Event::Mouse(event),iced::advanced::Layout::new(&node),cursor,&r,&mut cb,&mut shell,&viewport);
        }
        drop(shell);drop(element);
        let mode=app.active_tab();
        let expected=msgs.into_iter().find(|msg|matches!((mode,msg),(TabKind::Map,Message::MapFoldInspector)|(TabKind::Editor|TabKind::Board,Message::ToolGuideToggle))).expect("real rightmost toolbar click");
        let _=app.update(expected);
    }
    fn dock_bounds(layout:iced::advanced::Layout<'_>)->Option<(Rectangle,Rectangle)>{
        let children:Vec<_>=layout.children().collect();
        if children.len()==2 {
            let body=children[0].bounds();let panel=children[1].bounds();
            if (panel.width-GUIDE_WIDTH).abs()<0.5 && body.width>300.
                && (panel.x-body.x-body.width).abs()<0.5
                && (panel.y-body.y).abs()<0.5 && (panel.height-body.height).abs()<0.5 {
                return Some((body,panel));
            }
        }
        layout.children().find_map(dock_bounds)
    }
    fn main_click(app:&App,size:Size,point:Point)->Vec<Message>{
        let viewport=Rectangle::with_size(size);let r=software();
        let mut element=app.main_view();let mut tree=Tree::new(element.as_widget());
        let node=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
        let cursor=mouse::Cursor::Available(point);
        let mut msgs=Vec::new();let mut cb=iced::advanced::clipboard::Null;
        let mut shell=iced::advanced::Shell::new(&mut msgs);
        for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
            element.as_widget_mut().on_event(&mut tree,Event::Mouse(event),iced::advanced::Layout::new(&node),cursor,&r,&mut cb,&mut shell,&viewport);
        }
        drop(shell);msgs
    }
    fn frame(app:&App,label:&str,size:Size)->Option<(Rectangle,Rectangle)>{
        let viewport=Rectangle::with_size(size);let element=app.main_view();let mut r=software();
        let mut tree=Tree::new(element.as_widget());let node=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
        let layout=iced::advanced::Layout::new(&node);
        let dock=if app.tool_guide_open {Some(dock_bounds(layout).expect("guide must occupy its own 205px right-hand column"))}else{None};
        let theme=app.theme();let palette=theme.extended_palette();
        element.as_widget().draw(&tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
        if let Some((body,panel))=dock {
            assert!(panel.x>=0.&&panel.y>=0.&&panel.x+panel.width<=size.width&&panel.y+panel.height<=size.height);
            assert!(body.width>300.&&body.height>200.);
            assert!(app.float_metrics.borrow().is_empty(),"guide must not register a floating window");
        }
        if label!="map-marker" {
            use iced_tiny_skia::graphics::text::Text as RenderedText;
            let Renderer::Secondary(skia)=&mut r else{panic!()};
            // Inspect the painted heading, not just the static entry list.
            let mut found=false;
            for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                let content=match t {
                    RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),
                    RenderedText::Cached{content,..}=>Some(content.clone()),_=>None,
                };
                if content.as_deref()==Some("Руководство") && t.visible_bounds().is_some_and(|b|(b*item.transformation()).y<275.){found=true;}
            }}}
            assert!(found,"guide heading not painted: {label}");
        }
        if let Some(dir)=std::env::var_os("WW_GUIDE_FRAME_DIR"){
            let Renderer::Secondary(mut skia)=r else{panic!()};let(w,h)=(size.width as u32,size.height as u32);
            let mut p=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
            let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
            skia.draw::<&str>(&mut p.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
            p.save_png(PathBuf::from(dir).join(format!("{label}-{w}.png"))).unwrap();
        }
        dock
    }
    // Native Iced supplies the foreground from the active Theme on every draw.
    // Prove it at the actual View menu and docked-guide entry points rather
    // than forcing a black test foreground that the real daemon never uses.
    #[test]
    fn actual_view_theme_switch_keeps_all_settled_guides_readable() {
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let luminance=|c:Color| {
            let lin=|v:f32|if v<=0.04045{v/12.92}else{((v+0.055)/1.055).powf(2.4)};
            0.2126*lin(c.r)+0.7152*lin(c.g)+0.0722*lin(c.b)
        };
        let contrast=|a:Color,b:Color| {
            let (a,b)=(luminance(a),luminance(b));(a.max(b)+0.05)/(a.min(b)+0.05)
        };
        let td=tempfile::tempdir().unwrap();
        settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("guide-contrast.nw");
            let db=ProjectDatabase::open(&path).unwrap();
            let page=db.create_page("Глава",PageKind::Page,None).unwrap();
            db.update_page(page,&PagePatch{content:Some("<p>История мира.</p>".into()),..PagePatch::default()}).unwrap();
            let board=db.get_default_board().unwrap().unwrap().id;
            db.create_board_card(board,"Сцена","scene",40.,40.).unwrap();
            let space=db.create_space_file_verified(None).unwrap();
            let mut map=MapData::default();
            map.add_marker("Архив","location",100.,100.);
            let(mapfile,_)=db.create_map_file_verified(None,Some(map.to_value())).unwrap();drop(db);
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
            let _=app.update(Message::MainWindowOpened(win));app.open_path(path.clone());
            app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
            let _=app.update(Message::WindowResized(win,size.width,size.height));
            let original=app.editor.document().to_html();
            let original_saved=ProjectDatabase::open(&path).unwrap().get_page(page).unwrap().unwrap().content;
            let settle=|a:&mut App|{let _=a.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
            let select_theme=|a:&mut App,tree:&mut Tree,dark:bool|{
                let(_,m)=toolbar_dropdown::tests::locate(a,tree,size,false,|b|b.y<MENU_BAR_H,
                    |m|matches!(m,Message::ToggleMenu(Menu::View)));
                let _=a.update(m);assert_eq!(a.menu_open,Some(Menu::View));settle(a);
                let(_,m)=toolbar_dropdown::tests::locate(a,tree,size,false,|b|b.height>15.&&b.y>=MENU_BAR_H,
                    |m|if dark{matches!(m,Message::MenuItem(Tool::SetDark))}else{matches!(m,Message::MenuItem(Tool::SetLight))});
                let _=a.update(m);
                assert!(a.menu_open.is_none());assert_eq!(a.settings.dark,dark);assert_eq!(is_dark(),dark);
                assert_eq!(settings::Settings::load().dark,dark);settle(a);
            };
            let toggle=|a:&mut App,tree:&mut Tree,mode:TabKind|{
                let(_,m)=toolbar_dropdown::tests::locate(a,tree,size,false,|b|
                    (b.width-TOOL_BTN).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1&&b.y<150.,
                    |m|if mode==TabKind::Map{matches!(m,Message::MapFoldInspector)}else{matches!(m,Message::ToolGuideToggle)});
                let _=a.update(m);settle(a);
            };
            let capture=|a:&App,tree:&mut Tree,mode:TabKind,shown:bool,legacy:bool,tag:&str|{
                let theme=a.theme_for_window(win).unwrap();let palette=theme.extended_palette();
                let expected=[("Руководство",0),("Как пользоваться",1),(match mode{
                    TabKind::Editor=>"Отмена",TabKind::Board=>"Пройти историю",TabKind::Map=>"Добавить место",
                },2)];
                let style=if legacy {renderer::Style::default()}else{renderer::Style{text_color:palette.background.base.text}};
                let element=a.main_view();tree.diff(element.as_widget());let mut r=software();
                let node=element.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
                element.as_widget().draw(tree,&mut r,&theme,&style,iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
                let Renderer::Secondary(mut skia)=r else{panic!()};
                let mut labels=vec![];
                for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                    let(content,color)=match t {
                        RenderedText::Paragraph{paragraph,color,..}=>(paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),*color),
                        RenderedText::Cached{content,color,..}=>(Some(content.clone()),*color),
                        _=>continue,
                    };
                    let Some(content)=content else{continue;};
                    let Some(b)=t.visible_bounds().map(|b|b*item.transformation()) else{continue;};
                    if b.y>=150.&&b.y<450.&&b.x>850.&&b.x<1140.&&b.width.is_finite()&&b.height.is_finite(){
                        if let Some((_,idx))=expected.iter().find(|(label,_)|*label==content){labels.push((*idx,b,color));}
                    }
                }}}
                let(w,h)=(size.width as u32,size.height as u32);
                let mut pix=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
                let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
                skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
                if let Some(dir)=std::env::var_os("WW_GUIDE_FRAME_DIR"){
                    pix.save_png(PathBuf::from(dir).join(format!("{tag}.png"))).unwrap();
                }
                if !shown{assert!(labels.is_empty(),"closed guide still paints labels {labels:?}");return;}
                assert_eq!(labels.len(),3,"actual guide labels {mode:?} {tag}: {labels:?}");
                // TinySkia surface bytes are BGRA in this workflow; recover
                // logical RGB before comparing painted pixels to pal_panel().
                let panel=pal_panel();
                for (idx,b,color) in labels{
                    let text_ratio=contrast(color,panel);
                    let mut pixel_ratio=0f32;let mut pixel_count=0usize;
                    for y in b.y.max(0.).floor() as u32..(b.y+b.height).min(size.height).ceil() as u32{
                        for x in b.x.max(0.).floor() as u32..(b.x+b.width).min(size.width).ceil() as u32{
                            let Some(p)=pix.pixel(x,y)else{continue;};
                            let c=Color::from_rgb8(p.blue(),p.green(),p.red());
                            let ratio=contrast(c,panel);pixel_ratio=pixel_ratio.max(ratio);
                            if ratio>=4.5{pixel_count+=1;}
                        }
                    }
                    eprintln!("{tag}: label={} fg={color:?} bg={panel:?} semantic contrast={text_ratio:.2} raster max contrast={pixel_ratio:.2} pixels>=4.5={pixel_count}",expected[idx].0);
                    if legacy{
                        assert_eq!(color,Color::BLACK);assert!(text_ratio<2.0&&pixel_ratio<2.0,"legacy wrong foreground should reproduce actual screenshot defect");
                    }else{
                        assert_eq!(color,palette.background.base.text);
                        assert!(text_ratio>=4.5&&pixel_ratio>=4.5&&pixel_count>=5,"poor guide contrast {mode:?} {tag} {idx}");
                    }
                }
            };
            for (file,mode) in [(page,TabKind::Editor),(space,TabKind::Board),(mapfile,TabKind::Map)]{
                let _=app.update(Message::SelectTab(file));assert_eq!(app.active_tab(),mode);
                let mut tree=Tree::empty();
                if app.guide_visible(){toggle(&mut app,&mut tree,mode);}
                select_theme(&mut app,&mut tree,false);
                assert!(!app.guide_visible());
                toggle(&mut app,&mut tree,mode);assert!(app.guide_visible());
                capture(&app,&mut tree,mode,true,false,&format!("{mode:?}-light-open"));
                select_theme(&mut app,&mut tree,true);
                assert!(app.guide_visible());
                capture(&app,&mut tree,mode,true,false,&format!("{mode:?}-dark-switch-open"));
                if mode==TabKind::Map{
                    capture(&app,&mut tree,mode,true,true,"Map-dark-legacy-black-harness");
                }
                toggle(&mut app,&mut tree,mode);assert!(!app.guide_visible());
                capture(&app,&mut tree,mode,false,false,&format!("{mode:?}-dark-closed"));
                toggle(&mut app,&mut tree,mode);assert!(app.guide_visible());
                capture(&app,&mut tree,mode,true,false,&format!("{mode:?}-dark-reopened"));
                select_theme(&mut app,&mut tree,false);
                capture(&app,&mut tree,mode,true,false,&format!("{mode:?}-light-switch-open"));
                toggle(&mut app,&mut tree,mode);assert!(!app.guide_visible());
                assert_eq!(app.editor.document().to_html(),original);
            }
            let db=ProjectDatabase::open(path).unwrap();
            assert_eq!(db.get_page(page).unwrap().unwrap().content,original_saved);
        });
    }

    #[test]
    fn actual_drawing_guide_matches_visible_tool_strip_and_scrolls() {
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        use ink_annotations::{Action,Pen};
        use iced::{Vector,advanced::Renderer as _};
        let td=tempfile::tempdir().unwrap();
        settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("drawing-guide.nw");
            let db=ProjectDatabase::open(&path).unwrap();
            let page=db.create_page("Глава",PageKind::Page,None).unwrap();
            db.update_page(page,&PagePatch{content:Some("<p>Рукопись.</p>".into()),..PagePatch::default()}).unwrap();
            let(mapfile,_)=db.create_map_file_verified(None,Some(MapData::default().to_value())).unwrap();drop(db);
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
            let _=app.update(Message::MainWindowOpened(win));app.open_path(path.clone());app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
            let _=app.update(Message::WindowResized(win,size.width,size.height));
            let original=app.editor.document().to_html();
            let settle=|a:&mut App|{let _=a.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
            let start=|a:&mut App,tree:&mut Tree,mode:TabKind|{
                let(_,m)=toolbar_dropdown::tests::locate(a,tree,size,false,
                    |b|(b.width-48.).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1,
                    |m|if mode==TabKind::Editor{matches!(m.ink_intent(),Some(Action::PanelToggle))}else{matches!(m.map_ink_intent(),Message::MapBrushPalette)});
                let _=a.update(m);settle(a);
            };
            let capture=|a:&App,tree:&mut Tree,tag:&str|{
                let mut element=a.main_view();tree.diff(element.as_widget());let mut r=software();
                let node=element.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
                let theme=a.theme();let palette=theme.extended_palette();
                let style=renderer::Style{text_color:palette.background.base.text};
                element.as_widget().draw(tree,&mut r,&theme,&style,iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
                if let Some(mut o)=element.as_widget_mut().overlay(tree,iced::advanced::Layout::new(&node),&r,Vector::ZERO){
                    let n=o.layout(&r,size);let l=iced::advanced::Layout::new(&n);r.with_layer(l.bounds(),|r|o.draw(r,&theme,&style,l,mouse::Cursor::Unavailable));
                }
                let Renderer::Secondary(mut skia)=r else{panic!()};let mut texts=vec![];
                for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                    let content=match t{
                        RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),
                        RenderedText::Cached{content,..}=>Some(content.clone()),_=>None,
                    };
                    if let(Some(content),Some(b))=(content,t.visible_bounds().map(|b|b*item.transformation())){
                        if b.x>925.&&b.x<1134.&&b.y>=148.&&b.y+b.height<=761.&&b.width.is_finite()&&b.height.is_finite(){
                            texts.push(content);
                        }
                    }
                }}}
                if let Some(dir)=std::env::var_os("WW_GUIDE_FRAME_DIR"){
                    let(w,h)=(size.width as u32,size.height as u32);
                    let mut pix=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
                    let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
                    skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
                    pix.save_png(PathBuf::from(dir).join(format!("{tag}.png"))).unwrap();
                }
                eprintln!("{tag}: {:?}",texts);
                texts
            };
            let scroll=|a:&App,tree:&mut Tree,amount:f32|{
                let mut element=a.main_view();tree.diff(element.as_widget());let r=software();
                let node=element.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
                let mut msgs=Vec::new();let mut cb=iced::advanced::clipboard::Null;
                let mut shell=iced::advanced::Shell::new(&mut msgs);
                let event=Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:amount}});
                let _=element.as_widget_mut().on_event(tree,event,iced::advanced::Layout::new(&node),
                    mouse::Cursor::Available(Point::new(1020.,500.)),&r,&mut cb,&mut shell,&viewport);
                drop(shell);assert!(msgs.is_empty(),"guide scrolling must not redirect to canvas: {msgs:?}");
            };
            let mut observed=vec![];
            for (file,mode) in [(page,TabKind::Editor),(mapfile,TabKind::Map)]{
                let _=app.update(Message::SelectTab(file));assert_eq!(app.active_tab(),mode);
                for dark in [false,true]{
                    let _=app.update(Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));settle(&mut app);
                    let mut tree=Tree::empty();
                    if !app.guide_visible(){
                        let(_,m)=toolbar_dropdown::tests::locate(&app,&mut tree,size,false,
                            |b|(b.width-TOOL_BTN).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1&&b.y<150.,
                            |m|if mode==TabKind::Map{matches!(m,Message::MapFoldInspector)}else{matches!(m,Message::ToolGuideToggle)});
                        let _=app.update(m);settle(&mut app);
                    }
                    assert!(app.guide_visible());
                    let tag=format!("{mode:?}-dark{dark}");
                    // Real guide scroll, not a synthetic long-height guide.
                    if mode==TabKind::Editor {scroll(&app,&mut tree,-10000.);}
                    let mut labels=capture(&app,&mut tree,&format!("{tag}-guide"));
                    // On the map, the bottom of the inspector is independently reachable.
                    if mode==TabKind::Map{
                        scroll(&app,&mut tree,-10000.);
                        labels.extend(capture(&app,&mut tree,&format!("{tag}-guide-bottom")));
                        scroll(&app,&mut tree,10000.);
                    }
                    assert!(labels.iter().any(|s|s=="Руководство"),"end of guide reachable: {tag}");
                    if mode==TabKind::Map{assert!(labels.iter().any(|s|s.contains("Фон карты:")));}
                    start(&mut app,&mut tree,mode);
                    assert!(if mode==TabKind::Editor{app.ink.mode()}else{app.map_drawing_mode});
                    let status=app.status.clone();
                    let (finish,_)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,
                        |b|(b.width-DRAW_FINISH_W).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1,
                        |m|if mode==TabKind::Editor{matches!(m.ink_intent(),Some(Action::FinishDrawing))}else{matches!(m.map_ink_intent(),Message::MapScopedAction{action,..} if matches!(action.as_ref(),Message::Tool(Tool::MapSelect)))});
                    let pen_rect=|b:Rectangle|(b.width-TOOL_BTN).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1;
                    if mode==TabKind::Editor {
                        for pen in [Pen::Marker,Pen::Pen,Pen::Brush,Pen::Eraser,Pen::Pencil]{
                            let(b,m)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,pen_rect,
                               |m|matches!(m.ink_intent(),Some(Action::AdjacentTool{pen:p,..}) if *p==pen));
                            assert!(b.y+b.height<=finish.y+0.1);
                            let _=app.update(m);assert_eq!(app.ink.erasing(),pen==Pen::Eraser);
                            let name=match pen{Pen::Pencil=>"Карандаш",Pen::Marker=>"Маркер",Pen::Pen=>"Фломастер",Pen::Brush=>"Кисть",Pen::Eraser=>"Ластик"};
                            assert!(app.status.starts_with(name), "status must follow selected direct tool: {}",app.status);
                        }
                    }else{
                        for eraser in [true,false]{
                            let(b,m)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,pen_rect,
                               |m|matches!(m.map_ink_intent(),Message::MapScopedAction{action,..} if matches!(action.as_ref(),Message::MapAdjacentTool(e) if *e==eraser)));
                            assert!(b.y+b.height<=finish.y+0.1);
                            let _=app.update(m);assert_eq!(app.map_studio.erasing,eraser);
                            assert!(app.status.starts_with(if eraser{"Ластик"}else{"Карандаш"}), "map status: {}",app.status);
                        }
                    }
                    capture(&app,&mut tree,&format!("{tag}-strip"));
                    start(&mut app,&mut tree,mode);
                    assert!(if mode==TabKind::Editor{app.ink.panel_visible()}else{app.map_studio.brush_palette_open});
                    toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("{tag}-palette"));
                    let messages=toolbar_dropdown::tests::click(&app,&mut tree,size,Point::new(800.,650.));
                    assert!(messages.iter().any(|m|if mode==TabKind::Editor{matches!(m.ink_intent(),Some(Action::PanelClose))}else{matches!(m,Message::PaletteAction(_,PaletteAction::Close))}),"actual outside click closes settings {messages:?}");
                    for m in messages{let _=app.update(m);}settle(&mut app);
                    assert!(!(if mode==TabKind::Editor{app.ink.panel_visible()}else{app.map_studio.brush_palette_open}));
                    let(_,m)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,
                        |b|(b.width-DRAW_FINISH_W).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1,
                        |m|if mode==TabKind::Editor{matches!(m.ink_intent(),Some(Action::FinishDrawing))}else{matches!(m.map_ink_intent(),Message::MapScopedAction{action,..} if matches!(action.as_ref(),Message::Tool(Tool::MapSelect)))});
                    let _=app.update(m);assert!(!(if mode==TabKind::Editor{app.ink.mode()}else{app.map_drawing_mode}));
                    assert_eq!(app.editor.document().to_html(),original);
                    observed.push((tag,labels,status));
                }
            }
            // Only after capturing and exercising all four modes/themes, compare
            // the instructions against the controls that really appeared.
            for(tag,labels,status)in observed{
                let guide=labels.join(" ");
                assert!(guide.contains("над «Закончить рисование»")||guide.contains("Над «Закончить рисование»"),"actual guide {tag} still advertises an obsolete menu or finish location: {guide}");
                assert!(!guide.contains("Завершить внизу")&&!guide.contains("Ластик в меню карандаша")&&!guide.contains("Ластик (в меню рисования)"),"{tag}: {guide}");
                assert!(guide.contains("Ctrl+Z")&&guide.contains("Ctrl+Y"),"actual history instructions {tag}");
                if tag.starts_with("Editor"){
                    assert!(guide.contains("фломастер")&&guide.contains("маркер")&&guide.contains("кисть"),"{tag}: {guide}");
                    assert!(status.contains("Закончить рисование"),"actual editor status: {status}");
                }else{assert!(status.contains("Карандаш")&&!status.contains("Кисть"),"map status: {status}");}
            }
        });
    }

    #[test]
    fn guide_name_and_tooltip_follow_visibility_in_all_modes(){
        assert_eq!(guide_tooltip(false),"Показать руководство");
        assert_eq!(guide_tooltip(true),"Скрыть руководство");
        for entries in [EDITOR,BOARD,MAP]{
            let last=entries.last().unwrap();
            assert_eq!(last.label,"Руководство");
            assert_eq!(last.icon,include_bytes!("../assets/icons/map-inspector.svg").as_slice());
        }
    }
    #[test]
    fn guide_has_semantic_svg_icons_in_both_themes_and_widths(){
        // All entries require an icon, not a generic dropdown glyph.
        let expected=[
            ("Стиль",include_bytes!("../assets/icons/guide-style.svg").as_slice()),
            ("Шрифт и размер",include_bytes!("../assets/icons/guide-font.svg").as_slice()),
            ("Выравнивание",ICON_ALIGN_LEFT),
            ("Список",include_bytes!("../assets/icons/005-list-bullets.svg").as_slice()),
            ("Вёрстка и PDF",include_bytes!("../assets/icons/guide-pdf-export.svg").as_slice()),
        ];
        for (label,icon) in expected {
            assert_eq!(EDITOR.iter().find(|entry|entry.label==label).expect("guide row").icon,icon);
        }
        let was_dark=is_dark();
        for (dark,theme) in [(false,Theme::Light),(true,Theme::Dark)] {
            set_dark_mode(dark);
            // 205 px is the actual inspector width; 185 px is its inner width.
            for width in [185.,GUIDE_WIDTH] {
                for (mode,entries) in [(TabKind::Editor,EDITOR),(TabKind::Board,BOARD),(TabKind::Map,MAP)]{
                    let size=Size::new(width,2000.);
                    let viewport=Rectangle::with_size(size);
                    let element=guide_body(mode);
                    let mut r=software();
                    let mut tree=Tree::new(element.as_widget());
                    let node=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(Size::ZERO,size));
                    element.as_widget().draw(&tree,&mut r,&theme,&renderer::Style{text_color:theme.extended_palette().background.base.text},iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
                    let Renderer::Secondary(mut skia)=r else{panic!()};
                    let mut icons=skia.layers().iter().flat_map(|layer|layer.images.iter())
                        .filter_map(|image|match image{
                            iced_tiny_skia::graphics::Image::Vector(svg,bounds)=>Some((svg.handle.id(),*bounds)),
                            _=>None,
                        }).collect::<Vec<_>>();
                    icons.sort_by(|a,b|a.1.y.total_cmp(&b.1.y));
                    assert_eq!(icons.len(),entries.len(),"one painted SVG per guide row");
                    for (entry,(handle,bounds)) in entries.iter().zip(icons) {
                        assert_eq!(handle,toolbar_icon_handle(entry.icon,false,dark).id(),"wrong guide icon: {}",entry.label);
                        assert!((bounds.x-5.).abs()<0.5&&(bounds.width-ICON_PX).abs()<0.5&&(bounds.height-ICON_PX).abs()<0.5
                            &&bounds.y>=0.&&bounds.y+bounds.height<=size.height,"guide geometry: {} {:?}",entry.label,bounds);
                    }
                }
            }
        }
        set_dark_mode(was_dark);
    }

    #[test]
    fn actual_three_guides_rightmost_click_and_frames(){
        let td=tempfile::tempdir().unwrap();
        settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("guide.nw");
            let db=ProjectDatabase::open(&path).unwrap();
            let page=db.create_page("Глава",PageKind::Page,None).unwrap();
            db.update_page(page,&PagePatch{content:Some("<p>История мира.</p>".into()),..PagePatch::default()}).unwrap();
            let board=db.get_default_board().unwrap().unwrap().id;
            let scene=db.create_board_card(board,"Сцена","scene",40.,40.).unwrap();
            let space=db.create_space_file_verified(None).unwrap();
            let mut map=MapData::default();
            let id=map.add_marker("Архив","location",100.,100.);
            map.add_drawing(&[(10.,10.),(30.,25.)]);
            let (mapfile,_)=db.create_map_file_verified(None,Some(map.to_value())).unwrap();
            drop(db);
            let(mut app,_)=App::new();app.open_path(path);app.show_pages=true;app.show_world=true;
            let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
            let _=app.update(Message::Tool(Tool::SetLight));
            for size in [Size::new(1500.,800.),Size::new(1920.,1080.)]{
                let _=app.update(Message::WindowResized(win,size.width,size.height));
                for (file,mode,label) in [(page,TabKind::Editor,"editor"),(space,TabKind::Board,"board"),(mapfile,TabKind::Map,"map")]{
                    let _=app.update(Message::SelectTab(file));assert_eq!(app.active_tab(),mode);
                    let width=app.pane_width(PaneKind::Editor).unwrap_or(EDITOR_MIN_W);
                    if mode==TabKind::Map{
                        if !app.map_studio.folded {click_last(&mut app,width);}
                        assert!(app.map_studio.folded);
                        click_last(&mut app,width);assert!(!app.map_studio.folded);
                        let _=frame(&app,label,size);
                        app.map_context_select(id.clone());assert_eq!(app.map_selected.as_deref(),Some(id.as_str()));
                        let _=frame(&app,"map-marker",size);
                        assert!(!app.tool_guide_open);
                    }else{
                        let orig=app.editor.document().to_html();
                        let cards=app.graph_cards.clone();
                        let folded=app.map_studio.folded;
                        if mode==TabKind::Board {app.graph_offset=(0.,0.);app.board_zoom=1.;app.selected=None;}
                        click_last(&mut app,width);assert!(app.tool_guide_open);
                        assert_eq!(app.active_tab(),mode);
                        let (body,panel)=frame(&app,label,size).unwrap();
                        assert!(body.width+GUIDE_WIDTH>=FORMAT_TOOLBAR_WIDTH-4.,"toolbar width not consumed by inspector");
                        if mode==TabKind::Editor {
                            let _=app.update(Message::Key(win,Key::Character("Ж".into()),Modifiers::empty(),Some("Ж".into())));
                            assert!(app.tool_guide_open&&app.editor.document().plain_text().contains('Ж'));
                            let _=app.update(Message::Key(win,Key::Character("z".into()),Modifiers::CTRL,None));
                            assert_eq!(app.editor.document().to_html(),orig);
                        }else{
                            let at=Point::new(body.x+64.,body.y+64.);
                            let press=main_click(&app,size,at).into_iter().find(|msg|matches!(msg.graph_gesture_intent(),Message::GraphPress{id,..} if *id==scene)).expect("canvas accessible next to guide");
                            let _=app.update(press);assert_eq!(app.selected,Some(scene));
                            let _=app.update(Message::GraphRelease);
                            assert_eq!(app.graph_cards,cards);assert!(app.tool_guide_open);
                        }
                        // X in the inspector and the rightmost toolbar button
                        // both actually close it; clicking elsewhere leaves it open.
                        let close=main_click(&app,size,Point::new(panel.x+panel.width-25.,panel.y+24.))
                            .into_iter().find(|msg|matches!(msg,Message::ToolGuideClose)).expect("inspector close button");
                        let _=app.update(close);assert!(!app.tool_guide_open);
                        click_last(&mut app,width);assert!(app.tool_guide_open);
                        click_last(&mut app,width);assert!(!app.tool_guide_open);
                        click_last(&mut app,width);assert!(app.tool_guide_open);
                        let _=app.update(Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None));
                        assert!(!app.tool_guide_open);
                        assert_eq!(app.map_studio.folded,folded);
                        assert_eq!(app.editor.document().to_html(),orig);
                        assert_eq!(app.graph_cards,cards);
                    }
                }
            }
            // Switch workspaces with the guide still displayed. There is no
            // floating backdrop to trap navigation or leak another mode's guide.
            let _=app.update(Message::SelectTab(page));
            let width=app.pane_width(PaneKind::Editor).unwrap_or(EDITOR_MIN_W);
            click_last(&mut app,width);
            assert!(app.tool_guide_open);
            let _=app.update(Message::SelectTab(space));
            assert_eq!(app.active_tab(),TabKind::Board);assert!(!app.tool_guide_open);
            let width=app.pane_width(PaneKind::Editor).unwrap_or(EDITOR_MIN_W);
            click_last(&mut app,width);assert!(app.tool_guide_open);
            let folded=app.map_studio.folded;
            let _=app.update(Message::SelectTab(mapfile));
            assert_eq!(app.active_tab(),TabKind::Map);assert!(!app.tool_guide_open);
            assert_eq!(app.map_studio.folded,folded);
        });
    }
}

#[cfg(test)]
#[test]
fn guide_paint_finishes_without_idle_motion_and_close_is_inert() {
    let td=tempfile::tempdir().unwrap();
    settings::with_test_file(td.path().join("settings.json"),||{
        let path=td.path().join("Guide motion.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        db.create_page("Глава",PageKind::Page,None).unwrap();
        let(mut app,_)=App::new();app.open_path(path);
        assert!(!app.tool_guide_open);
        let _=app.update(Message::ToolGuideToggle);
        assert!(app.tool_guide_open);
        let paint=app.popup_motion.guide_paint(true).unwrap();assert!(paint.interactive);
        assert!(app.popup_motion.active());
        let _=app.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
        assert_eq!(app.popup_motion.guide_paint(true).unwrap().fraction,1.);
        assert!(!app.popup_motion.active());
        let _=app.update(Message::ToolGuideClose);
        assert!(!app.tool_guide_open);
        assert!(!app.popup_motion.guide_paint(false).unwrap().interactive);
        let _=app.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
        assert!(app.popup_motion.guide_paint(false).is_none());
        assert!(!app.popup_motion.active());
    });
}

/// Row positioning can be mirrored while preserving child-zero as the content
/// subtree. Delegate everything except geometry to the standard Iced Row.
pub(super) fn dock_row<'a>(body:Element<'a,Message>,guide:Element<'a,Message>,left:bool)->Element<'a,Message> {
    let child:Element<'a,Message>=row![body,guide].height(Length::Fill).into();
    Element::new(MirroredDock{child,left})
}
struct MirroredDock<'a>{child:Element<'a,Message>,left:bool}
impl iced::advanced::Widget<Message,Theme,Renderer> for MirroredDock<'_>{
    fn tag(&self)->iced::advanced::widget::tree::Tag{self.child.as_widget().tag()}
    fn state(&self)->iced::advanced::widget::tree::State{self.child.as_widget().state()}
    fn children(&self)->Vec<iced::advanced::widget::Tree>{self.child.as_widget().children()}
    fn diff(&self,t:&mut iced::advanced::widget::Tree){self.child.as_widget().diff(t)}
    fn size(&self)->Size<Length>{self.child.as_widget().size()}
    fn size_hint(&self)->Size<Length>{self.child.as_widget().size_hint()}
    fn layout(&self,t:&mut iced::advanced::widget::Tree,r:&Renderer,l:&iced::advanced::layout::Limits)->iced::advanced::layout::Node{
        let node=self.child.as_widget().layout(t,r,l);
        if !self.left || node.children().len()!=2 {return node;}
        let mut children=node.children().to_vec();
        let body=children[0].bounds();let guide=children[1].bounds();
        children[0].move_to_mut(Point::new(body.x+guide.width,body.y));
        children[1].move_to_mut(Point::new(body.x,guide.y));
        iced::advanced::layout::Node::with_children(node.size(),children)
    }
    fn draw(&self,t:&iced::advanced::widget::Tree,r:&mut Renderer,theme:&Theme,s:&iced::advanced::renderer::Style,l:iced::advanced::Layout<'_>,c:mouse::Cursor,v:&Rectangle){self.child.as_widget().draw(t,r,theme,s,l,c,v)}
    fn operate(&self,t:&mut iced::advanced::widget::Tree,l:iced::advanced::Layout<'_>,r:&Renderer,o:&mut dyn iced::advanced::widget::Operation){self.child.as_widget().operate(t,l,r,o)}
    fn on_event(&mut self,t:&mut iced::advanced::widget::Tree,e:Event,l:iced::advanced::Layout<'_>,c:mouse::Cursor,r:&Renderer,cb:&mut dyn iced::advanced::Clipboard,sh:&mut iced::advanced::Shell<'_,Message>,v:&Rectangle)->event::Status{self.child.as_widget_mut().on_event(t,e,l,c,r,cb,sh,v)}
    fn mouse_interaction(&self,t:&iced::advanced::widget::Tree,l:iced::advanced::Layout<'_>,c:mouse::Cursor,v:&Rectangle,r:&Renderer)->mouse::Interaction{self.child.as_widget().mouse_interaction(t,l,c,v,r)}
    fn overlay<'b>(&'b mut self,t:&'b mut iced::advanced::widget::Tree,l:iced::advanced::Layout<'_>,r:&Renderer,translation:iced::Vector)->Option<iced::advanced::overlay::Element<'b,Message,Theme,Renderer>>{self.child.as_widget_mut().overlay(t,l,r,translation)}
}

#[cfg(test)]
#[test]
fn actual_guide_docks_and_toolbar_group_centers_at_native_minimum() {
    fn dock(l:iced::advanced::Layout<'_>)->Option<(Rectangle,Rectangle)>{
        let children:Vec<_>=l.children().collect();
        if children.len()==2{
            let body=children[0].bounds();let panel=children[1].bounds();
            if (panel.width-GUIDE_WIDTH).abs()<0.5&&body.width>300.&&
                (panel.y-body.y).abs()<0.5&&(panel.height-body.height).abs()<0.5&&
                ((panel.x-body.x-body.width).abs()<0.5||(body.x-panel.x-panel.width).abs()<0.5){return Some((body,panel));}
        }
        l.children().find_map(dock)
    }
    let td=tempfile::tempdir().unwrap();
    settings::with_test_file(td.path().join("settings.json"),||{
        let path=td.path().join("Alignment.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let chapter=db.create_page("Глава",PageKind::Page,None).unwrap();
        db.update_page(chapter,&PagePatch{content:Some("<p>История.</p>".into()),..PagePatch::default()}).unwrap();
        let board=db.get_default_board().unwrap().unwrap().id;
        db.create_board_card(board,"Сцена","scene",40.,40.).unwrap();
        let space=db.create_space_file_verified(None).unwrap();
        let (map,_)=db.create_map_file_verified(None,Some(MapData::default().to_value())).unwrap();
        drop(db);
        let(mut app,_)=App::new();app.open_path(path);app.show_pages=true;app.show_world=true;
        let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));
        let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        use settings::ToolbarAlignment::{Left,Center,Right};
        for (page,mode) in [(chapter,TabKind::Editor),(space,TabKind::Board),(map,TabKind::Map)]{
            let _=app.update(Message::SelectTab(page));
            assert_eq!(app.active_tab(),mode);
            if mode==TabKind::Map{if app.map_studio.folded {let _=app.update(Message::MapFoldInspector);}}
            else if !app.tool_guide_open {let _=app.update(Message::ToolGuideToggle);}
            for alignment in [Left,Center,Right]{
                let _=app.update(Message::SetToolbarAlignment(alignment));
                let width=app.pane_width(PaneKind::Editor).unwrap_or(EDITOR_MIN_W);
                let mut toolbar=app.toolbar();let mut tree=iced::advanced::widget::Tree::new(toolbar.as_widget());
                let n=toolbar.as_widget().layout(&mut tree,&r,&iced::advanced::layout::Limits::new(Size::ZERO,Size::new(width,320.)));
                let l=iced::advanced::Layout::new(&n);
                let pane=l.children().next().unwrap().children().next().unwrap();
                let row=if mode==TabKind::Editor{pane.children().next().unwrap()}else{pane};
                let controls=row.children().collect::<Vec<_>>();
                let guide=if alignment==Right{controls[0].bounds()}else{controls.last().unwrap().bounds()};
                let (first,last)=match (mode,alignment){
                    (TabKind::Editor,Left)=>(controls[0].bounds(),controls[10].bounds()),
                    (TabKind::Editor,_)=>(controls[2].bounds(),controls[12].bounds()),
                    (_,Left)=>(controls[0].bounds(),controls[controls.len()-3].bounds()),
                    (_,_)=>{let b=controls[2].bounds();(b,b)},
                };
                assert!(first.x>=row.bounds().x-0.1&&last.x+last.width<=row.bounds().x+row.bounds().width+0.1);
                assert!((first.center_y()-guide.center_y()).abs()<0.1);
                let center=(first.x+last.x+last.width)/2.;
                if alignment==Center{assert!((center-row.bounds().center_x()).abs()<0.51,"{mode:?} centered group {center} != {:?}",row.bounds());}
                if alignment==Right{assert!(guide.x<first.x&&first.x>=guide.x+guide.width-0.1);}else{assert!(guide.x>=last.x+last.width-0.1);}
                drop(toolbar);
                let main=app.main_view();let mut tree=iced::advanced::widget::Tree::new(main.as_widget());
                let node=main.as_widget().layout(&mut tree,&r,&iced::advanced::layout::Limits::new(size,size));
                if mode==TabKind::Map {
                    // Map uses Iced Responsive, whose outer layout node has no
                    // children: its real dock is resolved during draw/events.
                    // Inspect the painted heading from the live main view,
                    // and compare with the actual toolbar guide button.
                    let mut paint_renderer=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                    let theme=app.theme();
                    main.as_widget().draw(&tree,&mut paint_renderer,&theme,&iced::advanced::renderer::Style{text_color:theme.extended_palette().background.base.text},
                        iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&Rectangle::with_size(size));
                    let Renderer::Secondary(mut skia)=paint_renderer else{panic!()};
                    use iced_tiny_skia::graphics::text::Text as RenderedText;
                    let heading=skia.layers().iter().flat_map(|layer|&layer.text)
                        .find_map(|item|item.as_slice().iter().find_map(|t|{
                            let content=match t{
                                RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),
                                RenderedText::Cached{content,..}=>Some(content.clone()),_=>None,
                            };
                            if content.as_deref()==Some("Руководство"){t.visible_bounds().map(|b|b*item.transformation())}else{None}
                        })).expect("real map guide heading was not painted");
                    let mut hit_tree=iced::advanced::widget::Tree::empty();
                    let(button,_)=toolbar_dropdown::tests::locate(&app,&mut hit_tree,size,false,
                        |b|(b.width-TOOL_BTN).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1&&b.y<140.,
                        |m|matches!(m,Message::MapFoldInspector));
                    // Left: heading and guide button are at the same edge.
                    // Right: heading starts near the left of the 205px panel.
                    let expected_x=if alignment==Right{button.x-6.+10.}else{button.x+button.width+6.-GUIDE_WIDTH+10.};
                    assert!((heading.x-expected_x).abs()<8.,"map guide {heading:?}, expected leading edge {expected_x}, alignment {alignment:?}");
                }else{
                    let (body,panel)=dock(iced::advanced::Layout::new(&node)).unwrap_or_else(||panic!("actual {mode:?} guide alongside canvas for {alignment:?}"));
                    if alignment==Right{assert!(panel.x<body.x);}else{assert!(body.x<panel.x);}
                }
                drop(main);
            }
        }
    });
}

#[cfg(test)]
#[test]
fn actual_guide_open_reveal_follows_both_dock_edges(){
    use iced::advanced::{layout,renderer,widget::Tree,Layout};
    let td=tempfile::tempdir().unwrap();
    settings::with_test_file(td.path().join("settings.json"),||{
        let path=td.path().join("Guide.nw");let db=ProjectDatabase::open(&path).unwrap();db.create_page("Глава",PageKind::Page,None).unwrap();drop(db);
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(path);
        let size=Size::new(GUIDE_WIDTH,640.);
        let capture=|app:&App|{
            let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let panel=app.tool_guide_panel(true);let mut tree=Tree::new(panel.as_widget());
            let n=panel.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let l=Layout::new(&n);
            let theme=app.theme();let palette=theme.extended_palette();let v=Rectangle::with_size(size);
            panel.as_widget().draw(&tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},l,mouse::Cursor::Unavailable,&v);
            let Renderer::Secondary(mut skia)=r else{panic!()};let(w,h)=(size.width as u32,size.height as u32);
            let mut pix=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
            skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.),&[v],palette.background.base.color,&[]);
            pix
        };
        let changed=|a:&tiny_skia::Pixmap,b:&tiny_skia::Pixmap,from:f32,to:f32|{
            let mut n=0;for y in 4..210{for x in (size.width*from).ceil() as u32..(size.width*to).floor() as u32{if a.pixel(x,y)!=b.pixel(x,y){n+=1;}}}n
        };
        for align in [settings::ToolbarAlignment::Center,settings::ToolbarAlignment::Right] {
            let _=app.update(Message::SetToolbarAlignment(align));
            if app.tool_guide_open{let _=app.update(Message::ToolGuideClose);let _=app.update(Message::PopupMotionTick(Instant::now()+Duration::from_millis(220)));}
            let _=app.update(Message::ToolGuideToggle);let start=Instant::now();
            let opening=capture(&app);let _=app.update(Message::PopupMotionTick(start+Duration::from_millis(70)));let mid=capture(&app);
            let _=app.update(Message::PopupMotionTick(start+Duration::from_millis(220)));let full=capture(&app);
            let (revealed,pending)=if align==settings::ToolbarAlignment::Right{((0.05,0.35),(0.65,0.95))}else{((0.65,0.95),(0.05,0.35))};
            let before=changed(&opening,&full,revealed.0,revealed.1);
            assert!(before>50&&changed(&opening,&full,pending.0,pending.1)>50,"opening visible in both halves");
            assert!(changed(&mid,&full,revealed.0,revealed.1)<before/4,"revealed side must be normal: {align:?}");
            assert!(changed(&mid,&full,pending.0,pending.1)>50,"opposite side still revealing: {align:?}");
        }
    });
}
