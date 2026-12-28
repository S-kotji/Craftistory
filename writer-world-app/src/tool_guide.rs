//! Compact, read-only descriptions of the actual toolbar controls.
use super::*;
use iced::widget::column;

struct Entry { icon: Option<&'static [u8]>, label: &'static str, detail: &'static str }
const fn e(icon: &'static [u8], label: &'static str, detail: &'static str)->Entry{Entry{icon:Some(icon),label,detail}}
const fn t(label: &'static str, detail: &'static str)->Entry{Entry{icon:None,label,detail}}
const EDITOR:&[Entry]=&[
    e(ICON_UNDO,"Отмена","Вернуть предыдущее действие (Ctrl+Z)."),
    e(ICON_REDO,"Повтор","Повторить отменённое действие (Ctrl+Y)."),
    t("Стиль","Обычный текст или заголовок."),
    t("Шрифт и размер","Выбрать гарнитуру и размер текста."),
    e(ICON_BOLD,"Полужирный","Выделить текст жирным."),
    e(ICON_ITALIC,"Курсив","Выделить текст курсивом."),
    e(ICON_UNDERLINE,"Подчёркнутый","Подчеркнуть текст."),
    e(include_bytes!("../assets/icons/text-color-palette.svg"),"Цвет текста","Выбрать оттенок текста."),
    t("Выравнивание","Расположить абзац слева, по центру, справа или по ширине."),
    t("Список","Маркеры, цифры, буквы или римские числа."),
    e(ICON_QUOTE,"Цитата","Оформить абзац как цитату."),
    e(ICON_LINK,"Гиперссылка","Вставить ссылку на страницу проекта или адрес."),
    t("Вёрстка и PDF","Экспорт справа вверху. Ссылки на объекты мира по умолчанию не печатаются как активные; включите «Печатать ссылки на объекты мира как текст» и обновите предпросмотр. Исходные ссылки сохранятся."),
    e(ICON_IMAGE,"Изображение","Добавить изображение в документ."),
    e(ICON_TABLE,"Таблица","Вставить таблицу выбранного размера."),
    e(ICON_MAP_DRAW,"Рисование","Первый щелчок — рисование, повторный — инструменты и круг цвета. Завершить внизу или Esc."),
    e(ICON_ERASER,"Ластик","Провести по пометке, чтобы убрать её целиком."),
    e(include_bytes!("../assets/icons/map-inspector.svg"),"Свойства","Открыть или закрыть это руководство."),
];
const BOARD:&[Entry]=&[
    e(include_bytes!("../assets/icons/board-play.svg"),"Пройти историю","Посмотреть сюжет по его веткам."),
    e(include_bytes!("../assets/icons/board-validate.svg"),"Проверить связи","Найти тупики и пропущенные переходы."),
    e(ICON_LINK,"Связать карточки","Потянуть связь от кружка карточки к другой карточке."),
    e(ICON_VIEW_GRID,"Показать всю доску","Вместить текущую схему в рабочую область."),
    e(ICON_PLOT_LAYOUT,"Расположить узлы","Автоматически выровнять карточки по связям."),
    e(ICON_CARD_NEW,"Добавить карточку","Выбрать тип и создать карточку истории."),
    e(include_bytes!("../assets/icons/map-inspector.svg"),"Свойства","Открыть или закрыть это руководство."),
];
const MAP:&[Entry]=&[
    e(ICON_MARKER_NEW,"Добавить место","Щёлкнуть на карте, указать название."),
    e(ICON_LINK_CARDS,"Соединить места","Выбрать первую и вторую метки."),
    e(include_bytes!("../assets/icons/map-pencil.svg"),"Карандаш","Первый щелчок — рисование, повторный — цвет."),
    e(ICON_ERASER,"Ластик","Провести по штрихам, чтобы удалить их целиком."),
    e(include_bytes!("../assets/icons/map-clear-drawings.svg"),"Очистить рисунок","Удалить только штрихи. Ctrl+Z отменяет, Ctrl+Y повторяет."),
    e(ICON_SEARCH,"Найти место","Найти метку по имени (Ctrl+F)."),
    e(ICON_LABELS_ON,"Подписи","Показать или скрыть названия меток."),
    e(include_bytes!("../assets/icons/map-fit.svg"),"Обзор всей карты","Вместить все места и рисунок."),
    e(include_bytes!("../assets/icons/map-inspector.svg"),"Свойства","Выбрать метку или маршрут для просмотра; скрыть или показать эту панель."),
];
fn guide_item(entry:&Entry)->Element<'static,Message>{
    let marker:Element<'static,Message>=match entry.icon{
        Some(bytes)=>container(toolbar_icon(bytes,false)).center(Length::Fixed(28.)).into(),
        // Same arrow glyph and icon font as the actual font selector.
        None=>container(text("\u{e800}").font(iced::Font::with_name("Iced-Icons")).size(FONT_SMALL).color(pal_muted())).center(Length::Fixed(28.)).into(),
    };
    row![marker,column![text(entry.label).size(FONT_UI),text(entry.detail).size(FONT_SMALL).color(pal_muted())].spacing(2).width(Length::Fill)]
        .spacing(8).align_y(iced::Alignment::Start).width(Length::Fill).into()
}
pub(super) fn guide_body(mode:TabKind)->Element<'static,Message>{
    let entries=match mode{TabKind::Editor=>EDITOR,TabKind::Board=>BOARD,TabKind::Map=>MAP};
    let mut list=column![text("Как пользоваться").size(15)].spacing(8);
    if mode==TabKind::Editor{
        // A broad two-column guide avoids a full-height float without shrinking
        // text or hiding any tool. Each column has identical responsive width.
        for pair in entries.chunks(2){
            let mut line=row![guide_item(&pair[0])].spacing(16).align_y(iced::Alignment::Start);
            line=line.push(if let Some(second)=pair.get(1){guide_item(second)}else{horizontal_space().into()});
            list=list.push(line);
        }
    }else{
        for entry in entries{list=list.push(guide_item(entry));}
    }
    if mode==TabKind::Map{list=list.push(hline()).push(text("Фон карты: щёлкните правой кнопкой на свободном месте и выберите команду фона.").size(FONT_SMALL).color(pal_muted()));}
    list.into()
}

impl App {
    pub(super) fn tool_guide_button(&self)->Element<'static,Message>{
        outlined_icon_button(include_bytes!("../assets/icons/map-inspector.svg"),if self.tool_guide_open{"Скрыть свойства и руководство"}else{"Показать свойства и руководство"},Message::ToolGuideToggle,self.tool_guide_open,TOOL_BTN,TOOL_BTN)
    }
    pub(super) fn close_tool_guide(&mut self){
        self.tool_guide_open=false;
        if self.float_drag.is_some_and(|(kind,_)|kind==FloatKind::ToolGuide){self.float_drag=None;}
    }
    pub(super) fn tool_guide_window(&self)->Element<'_,Message>{
        let mode=self.active_tab();
        let title=match mode{TabKind::Editor=>"Свойства · Редактор",TabKind::Board=>"Свойства · Доска",TabKind::Map=>"Свойства · Карта"};
        let body=column![hline(),guide_body(mode)].spacing(8);
        self.float_window(FloatKind::ToolGuide,title,if mode==TabKind::Editor{560.}else{380.},self.tool_guide_pos,Message::ToolGuideClose,body.into())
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
    fn frame(app:&App,label:&str,size:Size){
        let viewport=Rectangle::with_size(size);let element=app.main_view();let mut r=software();
        let mut tree=Tree::new(element.as_widget());let node=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
        element.as_widget().draw(&tree,&mut r,&app.theme(),&renderer::Style::default(),iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
        if app.tool_guide_open {let m=app.float_metrics.borrow()[&FloatKind::ToolGuide];assert!(m.rect.x>=0.&&m.rect.y>=0.&&m.rect.x+m.rect.width<=size.width&&m.rect.y+m.rect.height<=size.height);}
        let Some(dir)=std::env::var_os("WW_GUIDE_FRAME_DIR")else{return;};
        let Renderer::Secondary(mut skia)=r else{panic!()};let(w,h)=(size.width as u32,size.height as u32);
        let mut p=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
        let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
        skia.draw::<&str>(&mut p.as_mut(),&mut mask,&physical,&[viewport],Color::WHITE,&[]);
        p.save_png(PathBuf::from(dir).join(format!("{label}-{w}.png"))).unwrap();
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
            db.create_board_card(board,"Сцена","scene",40.,40.).unwrap();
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
                        frame(&app,label,size);
                        app.map_context_select(id.clone());assert_eq!(app.map_selected.as_deref(),Some(id.as_str()));
                        frame(&app,"map-marker",size);
                    }else{
                        click_last(&mut app,width);assert!(app.tool_guide_open);
                        assert_eq!(app.active_tab(),mode);
                        frame(&app,label,size);
                        let _=app.update(Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None));
                        assert!(!app.tool_guide_open);
                    }
                }
            }
        });
    }
}
