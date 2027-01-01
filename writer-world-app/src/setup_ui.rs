//! Initial setup and reusable preferences screen. All controls edit a local
//! draft; only the explicit Done/Skip action can save a preference. Native
//! folder replies must address the current request, never a later wizard.
use std::path::PathBuf;
use iced::{Alignment, Background, Border, Color, Element, Length, Task};
use iced::widget::{button, column, container, horizontal_space, row, scrollable, text, tooltip, Column, Row};
use iced::widget::text::Shaping;
use crate::{App, Message, Menu, FloatKind, ShutdownState, Theme, i18n::{self, Key, Locale}, settings, project_creation};

#[derive(Debug, Clone)]
pub(super) enum Action {
    Open { epoch: u64 },
    Language(u64, Locale),
    Theme(u64, bool),
    Accent(u64, Option<u32>),
    ChooseFolder(u64),
    FolderPicked(u64, u64, Option<PathBuf>),
    ClearFolder(u64),
    Finish(u64),
    Skip(u64),
    Cancel(u64),
}

#[derive(Debug, Clone)]
enum DraftError { InvalidName, Unavailable(String), SaveFailed }

#[derive(Debug, Clone)]
pub(super) struct Draft {
    pub request: u64,
    pub first_run: bool,
    locale: Locale,
    dark: bool,
    accent: u32,
    light_accent: Option<u32>,
    folder: Option<PathBuf>,
    next_picker: u64,
    picker: Option<u64>,
    error: Option<DraftError>,
}

impl Draft {
    pub(super) fn new(request: u64, first_run: bool, settings: &settings::Settings) -> Self {
        Self { request, first_run, locale: settings.language, dark: settings.dark, accent:settings.accent,
            light_accent:settings.light_accent, folder:settings.default_project_dir.clone(), next_picker:0, picker:None, error:None }
    }

    fn active_accent(&self) -> u32 {
        if self.dark { self.accent } else { self.light_accent.unwrap_or(settings::LIGHT_DEFAULT_ACCENT) }
    }

    fn default_accent_selected(&self) -> bool {
        if self.dark { self.accent==settings::DARK_DEFAULT_ACCENT } else { self.light_accent.is_none() }
    }

    fn set_accent(&mut self, value: Option<u32>) {
        let value=value.filter(|value| *value<=0xffffff);
        if self.dark { self.accent=value.unwrap_or(settings::DARK_DEFAULT_ACCENT); } else { self.light_accent=value; }
    }

    fn apply(&self, settings: &mut settings::Settings) {
        settings.language=self.locale;
        settings.dark=self.dark;
        settings.accent=self.accent;
        settings.light_accent=self.light_accent;
        settings.default_project_dir=self.folder.clone();
    }

    fn folder_problem(&self) -> Option<String> {
        self.folder.as_deref().filter(|path|!path.is_dir()).map(|path|path.display().to_string())
    }

    fn notice(&self) -> Option<String> {
        let error = self.error.clone().or_else(||self.folder_problem().map(DraftError::Unavailable))?;
        Some(match error {
            DraftError::InvalidName=>i18n::tr(self.locale,Key::FolderInvalidEncoding).into(),
            DraftError::Unavailable(path)=>i18n::format(self.locale,Key::FolderUnavailable,&[("path",&path)])
                .unwrap_or_else(|_|i18n::tr(self.locale,Key::FolderChoose).into()),
            DraftError::SaveFailed=>i18n::tr(self.locale,Key::SetupSaveError).into(),
        })
    }
}

pub(super) fn handle(app: &mut App, action: Action) -> Task<Message> {
    if app.shutdown != ShutdownState::Running { return Task::none(); }
    if let Action::Open{epoch}=action {
        // The menu entry captures the visible project, not some subsequent one.
        if app.setup_draft.is_none() && epoch==app.image_project_epoch && app.menu_open==Some(Menu::View)
            && app.ctx.is_none() && app.project_creation.is_none() && app.dialog_task.is_none()
            && app.pending_export.is_none() && app.pending_image_pick.is_none() && app.pending_paste_pick.is_none()
            && !app.vn_export.open() && !app.manuscript_export.open() && !app.ink.has_pending()
            && ![FloatKind::Publication,FloatKind::MapRemoval,FloatKind::Shortcuts,FloatKind::InlineName,
                FloatKind::BoardRename,FloatKind::Object,FloatKind::Table,FloatKind::Link,FloatKind::Format,
                FloatKind::Creation,FloatKind::TreeDelete,FloatKind::BoardCard,FloatKind::BoardEdge,
                FloatKind::BoardDialogue,FloatKind::BoardVars,FloatKind::BoardReport].iter().any(|kind|app.float_kind_open(*kind)) {
            app.setup_next_request=app.setup_next_request.wrapping_add(1);
            app.setup_draft=Some(Draft::new(app.setup_next_request,false,&app.settings));
            app.menu_open=None;
            app.pet_motion.suspend();
        }
        return Task::none();
    }
    let request=match &action {
        Action::Language(r,..)|Action::Theme(r,..)|Action::Accent(r,..)|Action::ChooseFolder(r)|Action::FolderPicked(r,..)
            |Action::ClearFolder(r)|Action::Finish(r)|Action::Skip(r)|Action::Cancel(r)=>*r,
        Action::Open{..}=>unreachable!(),
    };
    let Some(draft)=app.setup_draft.as_mut().filter(|draft|draft.request==request) else {return Task::none();};
    match action {
        Action::Language(_,locale)=>{draft.locale=locale;}
        Action::Theme(_,dark)=>{draft.dark=dark;}
        Action::Accent(_,value)=>draft.set_accent(value),
        Action::ChooseFolder(_)=>{
            if draft.picker.is_some(){return Task::none();}
            draft.next_picker=draft.next_picker.wrapping_add(1);
            let pick=draft.next_picker;
            draft.picker=Some(pick);
            let locale=draft.locale;
            let folder=draft.folder.clone();
            return project_creation::pick_directory(app.main_window_id,folder,locale)
                .map(move |path|Message::Setup(Action::FolderPicked(request,pick,path)));
        }
        Action::FolderPicked(_,pick,path)=>{
            if draft.picker!=Some(pick){return Task::none();}
            draft.picker=None;
            if let Some(path)=path {
                // JSON settings do not lossy-convert a native non-Unicode path.
                if !path.is_absolute() || path.to_str().is_none(){draft.error=Some(DraftError::InvalidName);}
                else if !path.is_dir(){draft.error=Some(DraftError::Unavailable(path.display().to_string()));}
                else{draft.folder=Some(path);draft.error=None;}
            }
        }
        Action::ClearFolder(_)=>{draft.folder=None;draft.error=None;draft.picker=None;}
        Action::Cancel(_)=>{if !draft.first_run{app.setup_draft=None;}}
        Action::Finish(_)|Action::Skip(_)=>{
            let skip=matches!(action,Action::Skip(_));
            if skip&&!draft.first_run{return Task::none();}
            if !skip && draft.picker.is_some(){return Task::none();}
            // If a former saved location has since disappeared, preserve the
            // user's preference if unchanged; the native Save dialog falls back
            // to its normal directory on that later launch. A newly chosen
            // location must still exist at the moment we commit it.
            if !skip && draft.folder!=app.settings.default_project_dir {
                if let Some(path)=draft.folder_problem(){draft.error=Some(DraftError::Unavailable(path));return Task::none();}
            }
            // Commit a clone first. A failed atomic replacement must keep the
            // entire previous effective Settings unchanged; retry is explicit.
            let mut next=app.settings.clone();
            if !skip{draft.apply(&mut next);}
            next.setup_completed=true;
            next.save();
            if next.pending_error().is_some(){draft.error=Some(DraftError::SaveFailed);return Task::none();}
            app.settings=next;
            crate::set_dark_mode(app.settings.dark);
            crate::set_accents(&app.settings);
            app.setup_draft=None;
        }
        Action::Open{..}=>unreachable!(),
    }
    Task::none()
}

// Separate the locale-specific UI font from the authored manuscript font.
// Advanced shaping is necessary for mixed Latin/CJK language names or paths.
// Installed fonts are preferred; the full localization gate must probe the
// actual catalog coverage, including Windows without optional language packs.
fn ui_text<'a>(locale:Locale, label:impl Into<String>, size:f32)->iced::widget::Text<'a> {
    let mut t=text(label.into()).size(size).shaping(Shaping::Advanced);
    #[cfg(target_os="windows")]
    let family=match locale{Locale::ZhHans=>Some("Microsoft YaHei UI"),Locale::Ja=>Some("Yu Gothic UI"),_=>None};
    #[cfg(not(target_os="windows"))]
    let family=match locale{Locale::ZhHans=>Some("Noto Sans CJK SC"),Locale::Ja=>Some("Noto Sans CJK JP"),_=>None};
    if let Some(family)=family{t=t.font(iced::Font::with_name(family));}
    t
}

fn label(locale:Locale,key:Key)->iced::widget::Text<'static>{ui_text(locale,i18n::tr(locale,key),crate::FONT_UI)}
fn action_button(locale:Locale,key:Key,action:Action,selected:bool)->button::Button<'static,Message>{
    button(label(locale,key)).padding([7,13]).style(crate::ui_btn_style(selected)).on_press(Message::Setup(action))
}

pub(super) fn detached_notice(app:&App)->Element<'_,Message>{
    let locale=app.setup_draft.as_ref().map(|d|d.locale).unwrap_or(app.settings.language);
    container(label(locale,Key::SettingsElsewhere).color(crate::pal_muted()).wrapping(iced::widget::text::Wrapping::WordOrGlyph)).padding(12)
        .center_x(Length::Fill).center_y(Length::Fill).into()
}

pub(super) fn view(app:&App)->Element<'_,Message>{
    let draft=app.setup_draft.as_ref().expect("setup view requires an active draft");
    let locale=draft.locale;let request=draft.request;
    let bold_label=|key|label(locale,key).color(crate::pal_text());
    let title=if draft.first_run{Key::SetupTitle}else{Key::SettingsTitle};
    let mut language=Row::new().spacing(8);
    for value in Locale::ALL{
        language=language.push(button(ui_text(value,value.native_name(),crate::FONT_UI)).width(Length::Fixed(124.))
            .padding([7,10]).style(crate::ui_btn_style(locale==value)).on_press(Message::Setup(Action::Language(request,value))));
    }
    let themes=row![action_button(locale,Key::SetupLight,Action::Theme(request,false),!draft.dark).width(Length::Fixed(124.)),
        action_button(locale,Key::SetupDark,Action::Theme(request,true),draft.dark).width(Length::Fixed(124.))].spacing(8);
    let mut accents=Row::new().spacing(8).align_y(Alignment::Center);
    let defaults=if draft.dark{settings::DARK_DEFAULT_ACCENT}else{settings::LIGHT_DEFAULT_ACCENT};
    for (name,value,color) in [(Key::AccentDefault,None,defaults),(Key::AccentOlive,Some(0x4D5134),0x4D5134),
        (Key::AccentBlue,Some(0x3975B7),0x3975B7),(Key::AccentTeal,Some(0x168C86),0x168C86),
        (Key::AccentBurgundy,Some(0xA33B52),0xA33B52),(Key::AccentPurple,Some(0x7955A5),0x7955A5),
        (Key::AccentGraphite,Some(0x59636E),0x59636E)]{
        if draft.dark && name==Key::AccentOlive{continue;} // same as the dark default, not a duplicate swatch
        let selected=if name==Key::AccentDefault{draft.default_accent_selected()}else{!draft.default_accent_selected()&&draft.active_accent()==color};
        let chosen=if selected{"✓"}else{" "};
        let fill=crate::hex(color);
        let control=button(ui_text(locale,chosen,17.).color(if color==settings::LIGHT_DEFAULT_ACCENT{Color::BLACK}else{Color::WHITE}))
            .width(Length::Fixed(42.)).height(Length::Fixed(36.)).padding([2,10])
            .style(move|theme:&Theme,status|crate::button_feedback::swatch(button::Style{background:Some(Background::Color(fill)),
                border:Border{color:if selected{crate::pal_text()}else{crate::pal_border()},width:if selected{2.}else{1.},radius:5.0.into()},
                ..button::secondary(theme,status)},status))
            .on_press(Message::Setup(Action::Accent(request,value)));
        accents=accents.push(tooltip(control,label(locale,name),tooltip::Position::Bottom));
    }
    // Preview the palette without mutating global theme or either saved accent.
    let preview_bg=if draft.dark{crate::hex(0x30353D)}else{crate::hex(0xF1F1F1)};
    let preview_fg=if draft.dark{crate::hex(0xE7E9ED)}else{crate::hex(0x252525)};
    let preview_color=crate::hex(draft.active_accent());
    let preview=container(row![ui_text(locale,i18n::tr(locale,Key::SetupPreview),crate::FONT_SMALL).color(preview_fg),
        horizontal_space(),container(text("")).width(Length::Fixed(46.)).height(Length::Fixed(18.)).style(move |_|container::Style{
            background:Some(Background::Color(preview_color)),border:Border{radius:3.0.into(),..Border::default()},..Default::default()})]
        .align_y(Alignment::Center).spacing(10)).padding([9,12]).width(Length::Fixed(205.)).style(move |_|container::Style{
            background:Some(Background::Color(preview_bg)), border:Border{color:crate::pal_border(),width:1.,radius:4.0.into()},..Default::default()});
    let accent_row=row![accents,horizontal_space(),preview].spacing(12).align_y(Alignment::Center);
    let shown=draft.folder.as_ref().map(|value|value.display().to_string()).unwrap_or_else(||i18n::tr(locale,Key::FolderDefault).into());
    // A real project path can be much longer than a window. Keep the
    // full authored path readable in its own bounded vertical viewport:
    // neither the folder buttons nor Done/Skip should disappear below it.
    let folder_text=ui_text(locale,shown,crate::FONT_UI).color(crate::pal_text()).wrapping(iced::widget::text::Wrapping::WordOrGlyph);
    // Reserve a gutter even when the floating scrollbar is visible,
    // so that no character can be painted underneath its thumb.
    let folder_text=container(folder_text).width(Length::Fill).padding(iced::Padding{right:12.,..Default::default()});
    let field=container(scrollable(folder_text).height(Length::Shrink).width(Length::Fill))
        .max_height(102.).padding([7,10]).width(Length::Fill).style(crate::popup_box_style);
    let choose=button(label(locale,Key::FolderChoose)).padding([7,13]).style(crate::ui_btn_style(false))
        .on_press_maybe(draft.picker.is_none().then_some(Message::Setup(Action::ChooseFolder(request))));
    let clear=button(label(locale,Key::FolderClear)).padding([7,13]).style(crate::ui_btn_style(false))
        .on_press_maybe(draft.folder.is_some().then_some(Message::Setup(Action::ClearFolder(request))));
    let folder=row![field,choose,clear].spacing(8).align_y(Alignment::Center);
    let footer=row![horizontal_space(),if draft.first_run{action_button(locale,Key::SetupSkip,Action::Skip(request),false)}
        else{action_button(locale,Key::SettingsCancel,Action::Cancel(request),false)},
        button(label(locale,Key::SetupFinish)).padding([7,18]).style(crate::ui_btn_style(true))
            .on_press_maybe(draft.picker.is_none().then_some(Message::Setup(Action::Finish(request))))].spacing(8);
    let mut body=Column::new().spacing(10)
        .push(ui_text(locale,i18n::tr(locale,title),24.).color(crate::pal_text()))
        .push(crate::hline())
        .push(bold_label(Key::SetupLanguage)).push(language)
        .push(bold_label(Key::SetupTheme)).push(themes)
        .push(bold_label(Key::SetupAccent)).push(accent_row)
        .push(bold_label(Key::SetupFolder)).push(folder);
    if locale!=Locale::Ru{body=body.push(ui_text(locale,i18n::tr(locale,Key::LocalizationPreview),crate::FONT_SMALL).color(crate::pal_muted()));}
    if let Some(notice)=draft.notice(){
        let notice=ui_text(locale,notice,crate::FONT_UI).color(if crate::is_dark(){crate::hex(0xF5A5A5)}else{crate::hex(0xA33B3B)}).wrapping(iced::widget::text::Wrapping::WordOrGlyph);
        // Unavailable-path errors contain the same potentially deep path.
        let notice=container(notice).width(Length::Fill).padding(iced::Padding{right:12.,..Default::default()});
        body=body.push(container(scrollable(notice).height(Length::Shrink).width(Length::Fill)).max_height(80.));
    }
    body=body.push(crate::hline()).push(footer);
    let card=container(scrollable(body).width(Length::Fill)).padding(28).width(Length::Fixed(780.)).max_height(680.)
        .style(crate::popup_box_style);
    container(card).center_x(Length::Fill).center_y(Length::Fill).style(|_|container::Style{
        background:Some(Background::Color(crate::pal_bg())),..Default::default()}).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Event, Renderer, Size, Rectangle, Point, mouse};
    use iced::advanced::{layout, renderer, widget::Tree, Layout, Shell};
    use iced_tiny_skia::graphics::text::Text as RenderedText;
    use serde_json::json;
    use std::{fs, path::Path};

    fn send(app:&mut App,action:Action){let _=app.update(Message::Setup(action));}
    fn current(app:&App)->u64{app.setup_draft.as_ref().unwrap().request}
    fn open_window(app:&mut App){let id=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(id));}
    fn settings_menu(app:&mut App){let _=app.update(Message::ToggleMenu(Menu::View));let _=app.update(Message::PopupMotionTick(std::time::Instant::now()+std::time::Duration::from_secs(1)));}
    fn software()->Renderer{Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)))}

    #[derive(Debug)]
    struct Painted { label:String, bounds:Rectangle, missing:usize }
    fn painted(renderer:&mut Renderer)->Vec<Painted>{
        let Renderer::Secondary(skia)=renderer else{panic!()};let mut labels=Vec::new();
        for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
            let (label,missing)=match t{
                RenderedText::Paragraph{paragraph,..}=>{
                    let Some(p)=paragraph.upgrade() else{continue;};
                    let text=p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n");
                    let missing=p.buffer().layout_runs().flat_map(|line|line.glyphs.iter()).filter(|g|g.glyph_id==0).count();
                    (text,missing)
                },
                RenderedText::Cached{content,..}=>(content.clone(),0),
                _=>continue,
            };
            if let Some(bounds)=t.visible_bounds(){let b=bounds*item.transformation();if let Some(clipped)=b.intersection(&layer.bounds){if clipped.width>1.&&clipped.height>1.{labels.push(Painted{label,bounds:clipped,missing});}}}
        }}}
        labels
    }
    fn click(app:&mut App, name:&str, expected:impl Fn(&Action)->bool){
        let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
        let mut el=app.main_view();let mut tree=Tree::new(el.as_widget());let mut r=software();
        let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let theme=app.theme();
        el.as_widget().draw(&tree,&mut r,&theme,&renderer::Style{text_color:theme.extended_palette().background.base.text},Layout::new(&n),mouse::Cursor::Unavailable,&viewport);
        let matches=painted(&mut r).into_iter().filter(|label|label.label==name).collect::<Vec<_>>();
        assert_eq!(matches.len(),1,"no unique painted control {name}: {matches:?}");let at=matches[0].bounds.center();
        let mut messages=vec![];let mut shell=Shell::new(&mut messages);let mut clipboard=iced::advanced::clipboard::Null;
        for ev in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
            el.as_widget_mut().on_event(&mut tree,Event::Mouse(ev),Layout::new(&n),mouse::Cursor::Available(at),&r,&mut clipboard,&mut shell,&viewport);
        }
        drop(shell);drop(el);
        assert_eq!(messages.iter().filter(|m|matches!(m,Message::Setup(a) if expected(a))).count(),1,"{name} wrong actual action at {at:?}: {messages:?}");
        for message in messages{let _=app.update(message);}
    }
    fn language(app:&mut App,locale:Locale){let request=current(app); click(app,locale.native_name(),|a|matches!(a,Action::Language(r,v)if *r==request&&*v==locale));}
    fn stored(path:&Path)->serde_json::Value{serde_json::from_slice(&fs::read(path).unwrap()).unwrap()}

    #[test]
    fn audit55_actual_theme_swatches_remain_separate_and_settings_reopen() {
        let temp=tempfile::tempdir().unwrap();
        let file=temp.path().join("settings.json");
        settings::with_test_file(file.clone(),||{
            let (mut app,_)=App::new_for_launch();open_window(&mut app);
            let request=current(&app);
            let size=Size::new(1500.,800.);
            let pick_swatch=|app:&mut App,r:u64,value:Option<u32>|{
                let mut tree=Tree::empty();
                let (bounds,message)=crate::toolbar_dropdown::tests::locate(app,&mut tree,size,false,
                    |b|(b.width-42.).abs()<0.2&&(b.height-36.).abs()<0.2,
                    |m|matches!(m,Message::Setup(Action::Accent(req,v))if *req==r&&*v==value));
                let actual=crate::toolbar_dropdown::tests::click(app,&mut tree,size,bounds.center());
                assert_eq!(actual.iter().filter(|m|matches!(m,Message::Setup(Action::Accent(req,v))if *req==r&&*v==value)).count(),1);
                assert!(matches!(message,Message::Setup(Action::Accent(..))));
                for message in actual{let _=app.update(message);}
            };
            language(&mut app,Locale::ZhHans);
            pick_swatch(&mut app,request,Some(0x168C86));
            assert_eq!(app.setup_draft.as_ref().unwrap().active_accent(),0x168C86);
            click(&mut app,"深色",|a|matches!(a,Action::Theme(r,true)if *r==request));
            pick_swatch(&mut app,request,Some(0x7955A5));
            assert_eq!(app.setup_draft.as_ref().unwrap().active_accent(),0x7955A5);
            click(&mut app,"浅色",|a|matches!(a,Action::Theme(r,false)if *r==request));
            assert_eq!(app.setup_draft.as_ref().unwrap().active_accent(),0x168C86);
            assert_eq!(app.settings.active_accent(),settings::LIGHT_DEFAULT_ACCENT);
            pick_swatch(&mut app,request,None);
            assert_eq!(app.setup_draft.as_ref().unwrap().active_accent(),settings::LIGHT_DEFAULT_ACCENT);
            pick_swatch(&mut app,request,Some(0x3975B7));
            click(&mut app,"完成",|a|matches!(a,Action::Finish(r)if *r==request));
            assert_eq!(app.settings.active_accent(),0x3975B7);
            assert_eq!(app.settings.accent,0x7955A5);
            let (mut app,_)=App::new_for_launch();open_window(&mut app);
            assert_eq!(app.settings.language,Locale::ZhHans);
            settings_menu(&mut app);
            let epoch=app.image_project_epoch;
            click(&mut app,"设置…",|a|matches!(a,Action::Open{epoch:e}if *e==epoch));
            let request=current(&app);
            click(&mut app,"深色",|a|matches!(a,Action::Theme(r,true)if *r==request));
            assert_eq!(app.setup_draft.as_ref().unwrap().active_accent(),0x7955A5);
            language(&mut app,Locale::En);
            pick_swatch(&mut app,request,None);
            assert_eq!(app.setup_draft.as_ref().unwrap().active_accent(),settings::DARK_DEFAULT_ACCENT);
            click(&mut app,"Cancel",|a|matches!(a,Action::Cancel(r)if *r==request));
            assert_eq!(app.settings.language,Locale::ZhHans);
            assert_eq!(app.settings.accent,0x7955A5);
            assert_eq!(app.settings.light_accent,Some(0x3975B7));
        });
    }

    #[test]
    fn audit55_actual_deep_folder_keeps_setup_controls_accessible() {
        let temp=tempfile::tempdir().unwrap();
        let file=temp.path().join("settings.json");
        // Valid deep directory, each component well below the platform limit.
        // Wide letters force wrapping on the real Iced text layout.
        let mut folder=temp.path().to_path_buf();
        for index in 0..15 {folder.push(format!("{index:02}-{}", "W".repeat(90)));}
        folder.push("作品 日本語 Proyecto");
        fs::create_dir_all(&folder).unwrap();
        let mut moderate=temp.path().to_path_buf();
        for index in 0..5{moderate.push(format!("{index} Рабочие проекты 作品 日本語 Proyecto 2027"));}
        assert!((180..=260).contains(&moderate.to_str().unwrap().chars().count()));
        fs::create_dir_all(&moderate).unwrap();
        let size=Size::new(1500.,800.);
        settings::with_test_file(file.clone(),||{
            let (mut app,_)=App::new_for_launch();open_window(&mut app);
            for locale in [Locale::Es, Locale::Ja]{
                let request=current(&app);
                language(&mut app,locale);
                let choose=i18n::tr(locale,Key::FolderChoose);
                let finish=i18n::tr(locale,Key::SetupFinish);
                // First exercise a normal 180–260-character directory with
                // mixed scripts and spaces, then a late/invalid native reply.
                click(&mut app,choose,|a|matches!(a,Action::ChooseFolder(r)if *r==request));
                let pick=app.setup_draft.as_ref().unwrap().picker.unwrap();
                send(&mut app,Action::FolderPicked(request,pick,Some(moderate.clone())));
                if let Some(dir)=std::env::var_os("WW_SETUP_FRAMES"){
                    let pm=crate::toolbar_dropdown::tests::raster(&app,&mut Tree::empty(),size,1.);
                    crate::toolbar_dropdown::tests::save_software_evidence(&pm,PathBuf::from(dir).join(format!("audit55-moderate-{}.png",locale.code())));
                }
                send(&mut app,Action::FolderPicked(request,pick,Some(folder.clone())));
                assert_eq!(app.setup_draft.as_ref().unwrap().folder.as_ref(),Some(&moderate));
                click(&mut app,choose,|a|matches!(a,Action::ChooseFolder(r)if *r==request));
                let invalid=app.setup_draft.as_ref().unwrap().picker.unwrap();
                send(&mut app,Action::FolderPicked(request,invalid,Some(PathBuf::from("relative-invalid"))));
                assert!(matches!(app.setup_draft.as_ref().unwrap().error,Some(DraftError::InvalidName)));
                assert_eq!(app.setup_draft.as_ref().unwrap().folder.as_ref(),Some(&moderate));
                click(&mut app,choose,|a|matches!(a,Action::ChooseFolder(r)if *r==request));
                let pick=app.setup_draft.as_ref().unwrap().picker.unwrap();
                send(&mut app,Action::FolderPicked(request,pick,Some(folder.clone())));
                let mut tree=Tree::empty();
                if let Some(dir)=std::env::var_os("WW_SETUP_FRAMES"){
                    let pm=crate::toolbar_dropdown::tests::raster(&app,&mut tree,size,1.);
                    crate::toolbar_dropdown::tests::save_software_evidence(&pm,PathBuf::from(dir).join(format!("audit55-deep-{}.png",locale.code())));
                }
                // Wheel events routed through the rendered tree can still
                // reveal the original leaf, not just a shortened caption.
                let (bounds,_)=crate::toolbar_dropdown::tests::geometry(&app,&mut tree,size);
                let path_box=bounds.into_iter().find(|r|r.width>400.&&r.width<600.&&r.height>60.&&r.height<120.).expect("bounded path viewport");
                use crate::toolbar_dropdown::tests::{event_at,format_labels,raster,save_software_evidence};
                let wheel=Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:-3000.}});
                let _=event_at(&app,&mut tree,size,path_box.center(),wheel);
                let labels=format_labels(&app,&mut tree,size);
                assert!(labels.iter().any(|(label,b)|label.contains("作品 日本語 Proyecto")&&b.y+b.height>=path_box.y&&b.y+b.height<=path_box.y+path_box.height+3.), "full leaf not visible after path scroll: {labels:?}");
                if let Some(dir)=std::env::var_os("WW_SETUP_FRAMES"){
                    let pm=raster(&app,&mut tree,size,1.);
                    save_software_evidence(&pm,PathBuf::from(dir).join(format!("audit55-deep-bottom-{}.png",locale.code())));
                }
                // Button correspondence at initial viewport without having to
                // scroll through unbounded path text to find the completion.
                click(&mut app,choose,|a|matches!(a,Action::ChooseFolder(r)if *r==request));
                let pick=app.setup_draft.as_ref().unwrap().picker.unwrap();
                send(&mut app,Action::FolderPicked(request,pick,None));
                assert_eq!(app.setup_draft.as_ref().unwrap().folder.as_ref(),Some(&folder));
                click(&mut app,i18n::tr(locale,Key::FolderClear),|a|matches!(a,Action::ClearFolder(r)if *r==request));
                assert!(app.setup_draft.as_ref().unwrap().folder.is_none());
                click(&mut app,choose,|a|matches!(a,Action::ChooseFolder(r)if *r==request));
                let pick=app.setup_draft.as_ref().unwrap().picker.unwrap();
                send(&mut app,Action::FolderPicked(request,pick,Some(folder.clone())));
                if locale==Locale::Ja{
                    fs::remove_dir(&folder).unwrap();
                    click(&mut app,finish,|a|matches!(a,Action::Finish(r)if *r==request));
                    assert!(matches!(app.setup_draft.as_ref().unwrap().error,Some(DraftError::Unavailable(_))));
                    assert!(!app.settings.setup_completed);
                    if let Some(dir)=std::env::var_os("WW_SETUP_FRAMES"){
                        let pm=raster(&app,&mut Tree::empty(),size,1.);
                        save_software_evidence(&pm,PathBuf::from(dir).join("audit55-deep-unavailable-ja.png"));
                    }
                    // Both path and error remain bounded and reset is available.
                    click(&mut app,i18n::tr(locale,Key::FolderClear),|a|matches!(a,Action::ClearFolder(r)if *r==request));
                    fs::create_dir(&folder).unwrap();
                    click(&mut app,choose,|a|matches!(a,Action::ChooseFolder(r)if *r==request));
                    let pick=app.setup_draft.as_ref().unwrap().picker.unwrap();
                    send(&mut app,Action::FolderPicked(request,pick,Some(folder.clone())));
                    click(&mut app,finish,|a|matches!(a,Action::Finish(r)if *r==request));
                    assert_eq!(app.settings.default_project_dir.as_ref(),Some(&folder));
                }
            }
            assert_eq!(stored(&file)["default_project_dir"],folder.to_str().unwrap());
            assert_eq!(stored(&file)["language"],"ja");
            let (app,_)=App::new_for_launch();
            assert!(app.setup_draft.is_none());
            assert_eq!(app.settings.project_directory(),Some(folder.as_path()));
        });
    }

    #[test]
    fn actual_first_launch_select_finish_and_restart_persist_scope(){
        let temp=tempfile::tempdir().unwrap();let file=temp.path().join("settings.json");
        let folder=temp.path().join("Проекты 日本語");fs::create_dir(&folder).unwrap();fs::write(folder.join("unchanged.txt"),b"safe").unwrap();
        settings::with_test_file(file.clone(),||{
            let (mut app,_)=App::new_for_launch();open_window(&mut app);
            let request=current(&app);assert!(app.setup_draft.as_ref().unwrap().first_run);
            language(&mut app,Locale::En);
            click(&mut app,"Dark",|a|matches!(a,Action::Theme(r,true) if *r==request));
            send(&mut app,Action::Accent(request,Some(0x3975B7)));
            click(&mut app,"Choose…",|a|matches!(a,Action::ChooseFolder(r)if *r==request));
            let pick=app.setup_draft.as_ref().unwrap().picker.unwrap();
            send(&mut app,Action::FolderPicked(request,pick,Some(folder.clone())));
            assert_eq!(app.setup_draft.as_ref().unwrap().folder.as_ref(),Some(&folder));
            // Old native completion cannot alter a resolved picker.
            send(&mut app,Action::FolderPicked(request,pick,Some(temp.path().to_path_buf())));
            assert_eq!(app.setup_draft.as_ref().unwrap().folder.as_ref(),Some(&folder));
            assert!(!app.settings.setup_completed);assert_eq!(app.settings.language,Locale::Ru);assert!(!app.settings.dark);
            assert!(app.settings.default_project_dir.is_none());
            // Stale input behind the full-screen wizard must not mutate settings.
            let _=app.update(Message::AccentPicked(0xA33B52));assert_eq!(app.settings.light_accent,None);
            click(&mut app,"Done",|a|matches!(a,Action::Finish(r)if *r==request));
            assert!(app.setup_draft.is_none());assert!(app.settings.setup_completed);assert_eq!(app.settings.language,Locale::En);
            assert!(app.settings.dark);assert_eq!(app.settings.accent,0x3975B7);assert_eq!(app.settings.light_accent,None);
            assert_eq!(app.settings.project_directory(),Some(folder.as_path()));
            let json=stored(&file);assert_eq!(json["language"],"en");assert_eq!(json["setup_completed"],true);
            assert_eq!(json["default_project_dir"],folder.to_str().unwrap());
            assert_eq!(fs::read(folder.join("unchanged.txt")).unwrap(),b"safe");assert_eq!(fs::read_dir(&folder).unwrap().count(),1);
            let (reopened,_)=App::new_for_launch();assert!(reopened.setup_draft.is_none());assert_eq!(reopened.settings.language,Locale::En);
            assert_eq!(reopened.settings.project_directory(),Some(folder.as_path()));
        });
    }

    #[test]
    fn actual_skip_ignores_draft_legacy_profiles_preserved_and_settings_cancel(){
        let temp=tempfile::tempdir().unwrap();let file=temp.path().join("settings.json");
        settings::with_test_file(file.clone(),||{
            let (mut app,_)=App::new_for_launch();open_window(&mut app);let request=current(&app);
            send(&mut app,Action::Language(request,Locale::Es));send(&mut app,Action::Theme(request,true));
            send(&mut app,Action::Accent(request,Some(0xA33B52)));send(&mut app,Action::ChooseFolder(request));
            let pending=app.setup_draft.as_ref().unwrap().picker.unwrap();
            click(&mut app,"Omitir",|a|matches!(a,Action::Skip(r)if *r==request));
            assert!(app.setup_draft.is_none());assert_eq!(app.settings.language,Locale::Ru);assert!(!app.settings.dark);
            assert_eq!(app.settings.accent,settings::DARK_DEFAULT_ACCENT);assert!(app.settings.default_project_dir.is_none());
            let before=fs::read(&file).unwrap();send(&mut app,Action::FolderPicked(request,pending,Some(temp.path().to_path_buf())));
            assert_eq!(fs::read(&file).unwrap(),before);
            let (reopened,_)=App::new_for_launch();assert!(reopened.setup_draft.is_none());
        });
        let legacy=json!({"dark":true,"accent":0x3975B7,"recent":["history.nw"],"last_category":"Персонажи","tools_position":"bottom"});
        fs::write(&file,legacy.to_string()).unwrap();let before=fs::read(&file).unwrap();
        settings::with_test_file(file.clone(),||{
            let (mut app,_)=App::new_for_launch();open_window(&mut app);assert!(app.setup_draft.is_none());
            assert!(app.settings.setup_completed);assert_eq!(app.settings.language,Locale::Ru);assert!(app.settings.dark);
            assert_eq!(app.settings.accent,0x3975B7);assert_eq!(app.settings.recent,["history.nw"]);
            settings_menu(&mut app);let epoch=app.image_project_epoch;
            click(&mut app,"Настройки…",|a|matches!(a,Action::Open{epoch:e}if *e==epoch));
            let request=current(&app);assert!(!app.setup_draft.as_ref().unwrap().first_run);
            language(&mut app,Locale::Ja);send(&mut app,Action::Theme(request,false));
            click(&mut app,"キャンセル",|a|matches!(a,Action::Cancel(r)if *r==request));
            assert!(app.setup_draft.is_none());assert_eq!(app.settings.language,Locale::Ru);assert!(app.settings.dark);
            assert_eq!(app.settings.accent,0x3975B7);assert_eq!(app.settings.tools_position,"bottom");
            assert_eq!(fs::read(&file).unwrap(),before);
        });
    }

    #[test]
    fn rejected_folder_and_failed_atomic_settings_keep_previous_bytes(){
        let temp=tempfile::tempdir().unwrap();let file=temp.path().join("settings.json");
        let folder=temp.path().join("new");fs::create_dir(&folder).unwrap();
        settings::with_test_file(file.clone(),||{
            let (mut app,_)=App::new_for_launch();open_window(&mut app);let request=current(&app);
            send(&mut app,Action::Language(request,Locale::ZhHans));send(&mut app,Action::ChooseFolder(request));
            let pick=app.setup_draft.as_ref().unwrap().picker.unwrap();
            send(&mut app,Action::FolderPicked(request,pick,Some(folder.clone())));fs::remove_dir(&folder).unwrap();
            send(&mut app,Action::Finish(request));assert!(app.setup_draft.is_some());assert!(!app.settings.setup_completed);
            assert!(matches!(app.setup_draft.as_ref().unwrap().error,Some(DraftError::Unavailable(_))));
            send(&mut app,Action::ClearFolder(request));assert!(app.settings.default_project_dir.is_none());
            // Create a fully valid previous settings file and inject a replace failure.
            app.settings.save();let before=fs::read(&file).unwrap();app.settings.fail_before_replace_for_test(true);
            send(&mut app,Action::Finish(request));assert!(app.setup_draft.is_some());assert_eq!(app.settings.language,Locale::Ru);
            assert!(!app.settings.setup_completed);assert_eq!(fs::read(&file).unwrap(),before);
            assert!(matches!(app.setup_draft.as_ref().unwrap().error,Some(DraftError::SaveFailed)));
            app.settings.fail_before_replace_for_test(false);send(&mut app,Action::Finish(request));
            assert!(app.setup_draft.is_none());assert_eq!(app.settings.language,Locale::ZhHans);assert_eq!(stored(&file)["language"],"zh-Hans");
        });
    }

    #[test]
    fn actual_existing_project_setting_change_does_not_translate_authored_content(){
        use writer_world_core::{storage::ProjectDatabase,models::{PageKind,PagePatch}};
        let t=tempfile::tempdir().unwrap();let file=t.path().join("settings.json");let project_path=t.path().join("Авторский 世界.nw");
        let db=ProjectDatabase::open(&project_path).unwrap();let page=db.create_page("Текст 日本語",PageKind::Page,None).unwrap();
        db.update_page(page,&PagePatch{content:Some("<p>Запись {path} 語 Ñ.</p>".into()),..Default::default()}).unwrap();
        let original=db.get_page(page).unwrap().unwrap();drop(db);
        fs::write(&file,json!({"setup_completed":true,"recent":[project_path.to_str().unwrap()]}).to_string()).unwrap();
        settings::with_test_file(file.clone(),||{
            let (mut app,_)=App::new_for_launch();open_window(&mut app);
            let _=app.update(Message::OpenRecent(project_path.clone()));assert_eq!(app.project.as_ref().unwrap().page_id,page);
            let changes=app.project.as_ref().unwrap().db.connection().total_changes();
            settings_menu(&mut app);let epoch=app.image_project_epoch;
            click(&mut app,"Настройки…",|a|matches!(a,Action::Open{epoch:e}if *e==epoch));let request=current(&app);
            language(&mut app,Locale::Es);click(&mut app,"Listo",|a|matches!(a,Action::Finish(r)if *r==request));
            assert_eq!(app.settings.language,Locale::Es);assert!(app.setup_draft.is_none());
            let opened=app.project.as_ref().unwrap();assert_eq!(opened.page_id,page);assert_eq!(opened.db.connection().total_changes(),changes);
            assert_eq!(opened.db.get_page(page).unwrap().unwrap(),original);
        });
    }

    #[test]
    fn corrupt_settings_are_not_counted_as_completed_setup(){
        let t=tempfile::tempdir().unwrap();let file=t.path().join("settings.json");
        for malformed in ["{broken json", "null", "[]"]{
            fs::write(&file,malformed).unwrap();settings::with_test_file(file.clone(),||{
                let (app,_)=App::new_for_launch();assert!(app.setup_draft.as_ref().is_some_and(|d|d.first_run));
                assert_eq!(app.settings.language,Locale::Ru);assert!(!app.settings.setup_completed);
                assert_eq!(fs::read_to_string(&file).unwrap(),malformed);
            });
        }
        fs::write(&file,json!({"setup_completed":true,"language":"bogus","default_project_dir":"relative"}).to_string()).unwrap();
        settings::with_test_file(file.clone(),||{
            let (app,_)=App::new_for_launch();assert!(app.setup_draft.is_none());assert_eq!(app.settings.language,Locale::Ru);assert!(app.settings.default_project_dir.is_none());
        });
    }

    #[test]
    fn actual_five_languages_layout_and_glyphs_min_large_both_themes(){
        let temp=tempfile::tempdir().unwrap();
        for dark in [false,true] {
            let file=temp.path().join(format!("{dark}.json"));
            fs::write(&file,json!({"setup_completed":false,"dark":dark}).to_string()).unwrap();
            settings::with_test_file(file.clone(),||{
                let (mut app,_)=App::new_for_launch();open_window(&mut app);let request=current(&app);
                for locale in Locale::ALL{
                    send(&mut app,Action::Language(request,locale));
                    for (w,h) in [(1500.,800.),(1920.,1080.)]{
                        let size=Size::new(w,h);let viewport=Rectangle::with_size(size);let win=app.main_window_id.unwrap();
                        let _=app.update(Message::WindowResized(win,w,h));
                        let el=app.main_view();let mut tree=Tree::new(el.as_widget());let mut r=software();
                        let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let theme=app.theme();
                        el.as_widget().draw(&tree,&mut r,&theme,&renderer::Style{text_color:theme.extended_palette().background.base.text},Layout::new(&n),mouse::Cursor::Unavailable,&viewport);
                        let labels=painted(&mut r);
                        let expected=[Key::SetupTitle,Key::SetupLanguage,Key::SetupTheme,Key::SetupLight,Key::SetupDark,Key::SetupAccent,
                            Key::SetupFolder,Key::FolderDefault,Key::FolderChoose,Key::FolderClear,Key::SetupPreview,Key::SetupSkip,Key::SetupFinish];
                        for key in expected {
                            let label=labels.iter().find(|label|label.label==i18n::tr(locale,key)).unwrap_or_else(||panic!("missing {locale:?}/{key:?}/{dark}/{w}: {labels:?}"));
                            assert_eq!(label.missing,0,"missing glyph {locale:?}/{key:?}: {label:?}");
                            assert!(viewport.contains(Point::new(label.bounds.x,label.bounds.y))&&viewport.contains(Point::new(label.bounds.x+label.bounds.width,label.bounds.y+label.bounds.height)),"clipped {locale:?}/{key:?} {label:?}");
                        }
                        for language in Locale::ALL{
                            let label=labels.iter().find(|label|label.label==language.native_name()).unwrap_or_else(||panic!("missing selector {language:?}/{locale:?}"));
                            assert_eq!(label.missing,0,"missing native-name glyph {language:?}: {label:?}");
                        }
                        assert!(!labels.iter().any(|label|matches!(label.label.as_str(),"Файл"|"Вид"|"Экспорт"|"Создать проект…")),"underlying menu leaked to first launch");
                        drop(el);
                        if let Some(dir)=std::env::var_os("WW_SETUP_FRAMES"){
                            let mut tree=Tree::new(app.main_view().as_widget());let pm=crate::toolbar_dropdown::tests::raster(&app,&mut tree,size,1.);
                            crate::toolbar_dropdown::tests::save_software_evidence(&pm,PathBuf::from(dir).join(format!("setup-{}-{dark}-{w}.png",locale.code())));
                        }
                    }
                }
            });
        }
    }
}
