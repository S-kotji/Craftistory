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
    e(include_bytes!("../assets/icons/map-pencil.svg"),"Рисование","Первый щелчок — рисование, повторный — инструменты и круг цвета. Завершить внизу или Esc."),
    e(ICON_ERASER,"Ластик (в меню рисования)","Выбрать ластик в меню рисования, провести по участку пометки и отпустить кнопку. Повторный щелчок по инструменту вернёт карандаш."),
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
    e(include_bytes!("../assets/icons/map-pencil.svg"),"Карандаш","Первый щелчок — рисование, повторный — цвет или ластик."),
    e(ICON_ERASER,"Ластик в меню карандаша","Выбрать ластик, провести по участку штриха и отпустить кнопку. Щелчок по инструменту вернёт карандаш."),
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
        if side {panel.height(Length::Fill).width(GUIDE_WIDTH).into()}
        else {panel.width(Length::Fill).height((self.window_h*0.4).min(GUIDE_WIDTH)).into()}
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
        element.as_widget().draw(&tree,&mut r,&app.theme(),&renderer::Style::default(),iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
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
            skia.draw::<&str>(&mut p.as_mut(),&mut mask,&physical,&[viewport],Color::WHITE,&[]);
            p.save_png(PathBuf::from(dir).join(format!("{label}-{w}.png"))).unwrap();
        }
        dock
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
                    element.as_widget().draw(&tree,&mut r,&theme,&renderer::Style::default(),iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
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
                            let press=main_click(&app,size,at).into_iter().find(|msg|matches!(msg,Message::GraphPress{id,..} if *id==scene)).expect("canvas accessible next to guide");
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
