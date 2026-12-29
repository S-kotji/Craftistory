//! Styled object form using the existing canonical object fields and save gate.
//! The multiline widget state is presentation only, never a new stored schema.
use super::*;
use iced::widget::text_editor;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug,Clone)]
pub(super) enum Field { Description, Typed(String) }
// Every loaded form has its own generation, even when the user returns to
// the same object ID. Do not advance it for ordinary typing or save, since
// more than one legitimate input may be queued from the same painted form.
static NEXT_FORM: AtomicU64 = AtomicU64::new(1);
pub(super) struct State {
    generation:u64,
    description:text_editor::Content,
    typed:HashMap<String,text_editor::Content>,
}
impl Default for State {
    fn default() -> Self {
        Self {generation:NEXT_FORM.fetch_add(1,Ordering::Relaxed),description:text_editor::Content::default(),typed:HashMap::new()}
    }
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(super) struct Scope { epoch:u64, id:Option<i64>, generation:u64 }
impl Scope {
    pub(super) fn capture(app:&App)->Self {
        Self{epoch:app.image_project_epoch,id:app.selected_object,generation:app.world_form.generation}
    }
    pub(super) fn current(self,app:&App)->bool {
        self==Self::capture(app) && self.id.is_some() && app.project.is_some()
            && app.object_window && app.object_rename.is_none()
            && app.object_form_original.as_ref().is_some_and(|o|Some(o.id)==self.id && Some(o.category_id)==app.selected_category)
    }
    pub(super) fn wrap(self,message:Message)->Message {
        Message::WorldFormScoped{scope:self,message:Box::new(message)}
    }
}

pub(super) const WIDTH:f32=530.;
fn content_exact(value:&str)->text_editor::Content{
    // CosmicText's input line iterator drops a terminal empty line. Add one
    // terminator only for such saved values; the logical editor lines then
    // preserve all authored trailing newlines, without using text()'s implicit one.
    if value.ends_with('\n'){text_editor::Content::with_text(&format!("{value}\n"))}
    else{text_editor::Content::with_text(value)}
}
fn text_exact(content:&text_editor::Content)->String{
    // Content::text adds an implicit trailing newline; use actual editor lines.
    content.lines().map(|line|line.to_string()).collect::<Vec<_>>().join("\n")
}
impl State {
    pub(super) fn set_description(&mut self,value:&str){
        if text_exact(&self.description)!=value{self.description=content_exact(value);}
    }
    pub(super) fn sync_typed(&mut self,values:&HashMap<String,String>){
        self.typed.retain(|key,_|values.contains_key(key));
        for (key,value) in values{
            let current=self.typed.entry(key.clone()).or_default();
            if text_exact(current)!=*value{*current=content_exact(value);}
        }
    }
    pub(super) fn edit_description(&mut self,action:text_editor::Action)->Option<String>{
        let edit=matches!(&action,text_editor::Action::Edit(_));self.description.perform(action);
        edit.then(||text_exact(&self.description))
    }
    pub(super) fn edit_typed(&mut self,key:&str,action:text_editor::Action)->Option<String>{
        let editor=self.typed.get_mut(key)?;
        let edit=matches!(&action,text_editor::Action::Edit(_));editor.perform(action);
        edit.then(||text_exact(editor))
    }
}
/// Relative group labels; original stable keys and labels are never changed.
fn group(key:&str)->&'static str{
    match key {
        "appearance"|"personality"|"motivation"=>"Портрет и характер",
        "biography"|"participation"=>"История",
        "geography"|"location_type"=>"Местность",
        "atmosphere"|"architecture"|"population"|"points_of_interest"=>"Облик и жизнь",
        "date"|"place"=>"Когда и где",
        "participants"|"causes"|"consequences"=>"Участники и ход события",
        "item_type"|"rarity"|"properties"=>"Характеристики",
        "origin"|"owner"|"related_items"=>"Происхождение и связи",
        "organization_type"|"territory"|"leadership"|"departments"|"groups"=>"Структура",
        "goals"=>"Деятельность",
        "result_name"|"ingredients"|"station"=>"Рецепт",
        "requirements"|"craft_time"=>"Условия изготовления",
        "organizations"|"relationships"|"related_events"|"connections"|"resources"=>"Ресурсы и связи",
        _=>"Дополнительные сведения",
    }
}
fn groups(schema:&'static[(&'static str,&'static str)])->Vec<(&'static str,Vec<(&'static str,&'static str)>)>{
    let mut result:Vec<(&str,Vec<(&str,&str)>)>=Vec::new();
    for &(key,label) in schema{
        let name=group(key);
        if let Some((_,fields))=result.iter_mut().find(|(heading,_)|*heading==name){fields.push((key,label));}
        else{result.push((name,vec![(key,label)]));}
    }
    result
}
fn narrative(key:&str)->bool{
    !matches!(key,"location_type"|"date"|"place"|"item_type"|"rarity"|"owner"|"organization_type"|"result_name"|"station"|"craft_time")
}
fn plain_json_field(raw:&str,key:&str)->bool{
    serde_json::from_str::<Value>(raw).ok().filter(Value::is_object)
        .is_some_and(|v|matches!(v.get(key),None|Some(Value::Null|Value::String(_))))
}
fn input_area_style(theme:&Theme,status:text_editor::Status)->text_editor::Style{
    let mut style=text_editor::default(theme,status);
    style.background=Background::Color(pal_bg());
    style.border=Border{color:if status==text_editor::Status::Focused{pal_accent_outline()}else{pal_border()},width:1.,radius:4.0.into()};
    style.value=pal_text();style.placeholder=pal_muted();style.selection=pal_accent();style
}
fn multiline<'a>(content:&'a text_editor::Content,placeholder:&'static str,height:f32,on_action:impl Fn(text_editor::Action)->Message+'a)->Element<'a,Message>{
    world_clipped_control(text_editor(content).placeholder(placeholder).height(Length::Fixed(height)).size(FONT_UI).padding(8)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph).style(input_area_style)
        .key_binding(|event| {
            if event.status==text_editor::Status::Focused && event.key==Key::Named(Named::Tab)
                && !event.modifiers.control()&&!event.modifiers.command()&&!event.modifiers.alt() {
                Some(text_editor::Binding::Custom(Message::WorldFormTab(event.modifiers.shift())))
            }else{text_editor::Binding::from_key_press(event)}
        }).on_action(on_action).into())
}
fn labeled<'a>(label:&'static str,field:Element<'a,Message>)->Element<'a,Message>{
    iced::widget::column![text(label).size(FONT_SMALL).color(pal_muted()),world_clipped_control(container(field).width(Length::Fill).clip(true).into())]
        .spacing(4).width(Length::Fill).into()
}
fn section<'a>(heading:&'static str,body:Column<'a,Message>)->Element<'a,Message>{
    container(iced::widget::column![text(heading).size(FONT_UI+1.).color(pal_text())
        .font(iced::Font{weight:iced::font::Weight::Bold,..Default::default()}),hline(),body].spacing(8))
        .padding(10).width(Length::Fill)
        .style(|_|container::Style{background:Some(Background::Color(pal_panel_alt())),border:Border{color:pal_border(),width:1.,radius:4.0.into()},..Default::default()})
        .into()
}

pub(super) fn body(app:&App)->Element<'_,Message>{
    let category=app.categories.iter().find(|c|Some(c.id)==app.selected_category).map(|c|c.name.as_str()).unwrap_or("Мир");
    let id=app.selected_object.unwrap_or_default();let epoch=app.image_project_epoch;
    let photo:Element<'_,Message>=app.object_images.get(&id).map_or_else(
        ||container(text("Нет изображения").size(FONT_SMALL).color(pal_muted())).center_x(Length::Fixed(110.)).center_y(Length::Fixed(124.)).into(),
        |handle|Image::new(handle.clone()).width(Length::Fixed(110.)).height(Length::Fixed(124.)).content_fit(iced::ContentFit::Contain).into());
    let preview=container(photo).center_x(Length::Fixed(118.)).center_y(Length::Fixed(132.))
        .style(|_|container::Style{background:Some(Background::Color(pal_bg())),border:Border{color:pal_border(),width:1.,radius:4.0.into()},..Default::default()});
    let photo_column=iced::widget::column![preview,text_btn("Изменить фото",Message::WorldAction(WorldAction::PickImage)).width(Length::Fill)].spacing(6).width(Length::Fixed(118.));
    let identity=iced::widget::column![
        container(text(category.to_owned()).size(FONT_SMALL).color(pal_muted())).width(Length::Fill).clip(true),
        labeled("Название",text_input("Введите имя или название объекта",&app.object_name).padding([6.,8.]).style(input_style).on_input(Message::ObjectNameInput).width(Length::Fill).into()),
        labeled("Краткое описание",text_input("Одна фраза о главном",&app.object_short).id(text_input::Id::new("world-object-short")).padding([6.,8.]).style(input_style).on_input(Message::ObjectShortInput).width(Length::Fill).into()),
    ].spacing(8).width(Length::Fill);
    let mut form=iced::widget::column![
        section("Основное",iced::widget::column![row![photo_column,identity].spacing(12).align_y(iced::Alignment::Start)]),
        section("Описание",iced::widget::column![labeled("Полное описание",multiline(&app.world_form.description,"Расскажите подробнее",112.,move|action|Message::WorldFormEdit{epoch,id,field:Field::Description,action}))]),
    ].spacing(10);
    let raw=app.object_extra_json.text();
    for (heading,fields) in groups(world_typed_field_schema(category)) {
        let mut content=Column::new().spacing(10);
        for (key,label) in fields{
            let value=app.object_typed_values.get(key).map(String::as_str).unwrap_or("");
            let editor:Element<'_,Message>=if narrative(key)&&plain_json_field(&raw,key) {
                if let Some(editor)=app.world_form.typed.get(key) {
                    multiline(editor,label,72.,move|action|Message::WorldFormEdit{epoch,id,field:Field::Typed(key.into()),action})
                } else {
                    text_input(label,value).on_input(move|value|Message::ObjectTypedFieldInput{key:key.into(),value}).style(input_style).padding([6.,8.]).width(Length::Fill).into()
                }
            }else{
                text_input(label,value).on_input(move|value|Message::ObjectTypedFieldInput{key:key.into(),value})
                    .style(input_style).padding([6.,8.]).width(Length::Fill).into()
            };
            content=content.push(labeled(label,editor));
        }
        form=form.push(section(heading,content));
        if heading=="Рецепт"{
            form=form.push(section("Калькулятор материалов",iced::widget::column![world_crafting::body(app)]));
        }
    }
    // Preserve raw custom fields and all original types. The technical editor
    // remains reachable in the same form but doesn't dominate primary fields.
    form=form.push(section("Дополнительные данные",iced::widget::column![
        text("Пользовательские поля (JSON). Неизвестные ключи сохраняются.").size(FONT_SMALL).color(pal_muted()),
        multiline(&app.object_extra_json,"{}",100.,Message::ObjectExtraEdit),
    ].spacing(6)));
    let body:Element<'_,Message>=container(form).width(Length::Fill).id(iced::widget::container::Id::new("world-object-form")).into();
    let scope=Scope::capture(app);
    body.map(move|message|scope.wrap(message))
}

pub(super) fn tab(backward:bool)->Task<Message>{
    use iced::advanced::widget::{operate,operation};
    let scope=iced::widget::container::Id::new("world-object-form").into();
    if backward{operate(operation::scope(scope,operation::focusable::focus_previous()))}
    else{operate(operation::scope(scope,operation::focusable::focus_next()))}
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn all_schema_fields_grouped_once_and_names_unchanged(){
        for category in ["Персонажи","Локации","Предметы","Организации","События","Крафты","Другие"]{
            let schema=world_typed_field_schema(category);
            let actual:Vec<_>=groups(schema).into_iter().flat_map(|(_,fields)|fields).collect();
            assert_eq!(actual.len(),schema.len());
            for field in schema{assert_eq!(actual.iter().filter(|v|*v==field).count(),1);}
        }
    }
    #[test]
    fn exact_multiline_text_and_nontext_json_preservation(){
        let mut s=State::default();for v in ["","строка","строка\nвторая","строка\n","строка\n\n"]{
            s.set_description(v);assert_eq!(text_exact(&s.description),v);
        }
        assert!(plain_json_field(r#"{"geography":"горная"}"#,"geography"));
        assert!(plain_json_field("{}","geography"));
        assert!(!plain_json_field(r#"{"resources":["рудник"]}"#,"resources"));
    }
    #[test]
    fn actual_project_form_save_close_reopen_and_stale_edit() {
        let temp=tempfile::tempdir().unwrap();
        let path=temp.path().join("world-form.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        db.create_page("Глава",PageKind::Page,None).unwrap();
        let cat=db.list_categories().unwrap().into_iter().find(|c|c.name=="Локации").unwrap().id;
        let object=db.create_world_object(cat,"Башня рассвета").unwrap();
        let other=db.create_world_object(cat,"Другой объект").unwrap();
        let portrait=temp.path().join("portrait.png");image::RgbaImage::from_pixel(100,136,image::Rgba([52,112,173,255])).save(&portrait).unwrap();
        let stored=db.add_asset(&portrait).unwrap();
        let raw=r#"{"geography":"Горы","resources":["руда","вода"],"custom":{"number":7}}"#;
        db.update_world_object(object,&WorldObjectPatch{
            short_description:Some("Старинная башня".into()),description:Some("Первая строка\nВторая строка\n".into()),image_path:Some(stored.clone()),extra_json:Some(raw.into()),..Default::default()
        }).unwrap();
        crate::settings::with_test_file(temp.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
            let send=|app:&mut App,m|{let _=app.update(m);};
            send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,1500.,800.));app.open_path(path.clone());
            send(&mut app,Message::CategorySelect(cat));send(&mut app,Message::ObjectSelect(object));
            assert!(app.object_window&&app.selected_object==Some(object));
            assert_eq!(text_exact(&app.world_form.description),"Первая строка\nВторая строка\n");
            let epoch=app.image_project_epoch;
            send(&mut app,Message::WorldFormEdit{epoch,id:object,field:Field::Description,action:text_editor::Action::Move(text_editor::Motion::DocumentEnd)});
            send(&mut app,Message::WorldFormEdit{epoch,id:object,field:Field::Description,action:text_editor::Action::Edit(text_editor::Edit::Insert('Ж'))});
            assert_eq!(app.object_desc,"Первая строка\nВторая строка\nЖ");
            send(&mut app,Message::WorldFormEdit{epoch,id:object,field:Field::Typed("geography".into()),action:text_editor::Action::Move(text_editor::Motion::DocumentEnd)});
            send(&mut app,Message::WorldFormEdit{epoch,id:object,field:Field::Typed("geography".into()),action:text_editor::Action::Edit(text_editor::Edit::Enter)});
            send(&mut app,Message::WorldFormEdit{epoch,id:object,field:Field::Typed("geography".into()),action:text_editor::Action::Edit(text_editor::Edit::Insert('Ю'))});
            send(&mut app,Message::WorldAction(WorldAction::SaveObject));
            let saved=db.get_world_object(object).unwrap().unwrap();
            assert_eq!(saved.description,"Первая строка\nВторая строка\nЖ");
            let extra:Value=serde_json::from_str(&saved.extra_json).unwrap();assert_eq!(extra["geography"],"Горы\nЮ");assert_eq!(extra["resources"],json!(["руда","вода"]));assert_eq!(extra["custom"],json!({"number":7}));assert_eq!(saved.image_path,stored);
            send(&mut app,Message::ObjectWindowClose);assert!(!app.object_window);
            send(&mut app,Message::ObjectSelect(other));assert_eq!(app.selected_object,Some(other));
            send(&mut app,Message::WorldFormEdit{epoch,id:object,field:Field::Description,action:text_editor::Action::Edit(text_editor::Edit::Insert('X'))});
            assert_eq!(app.object_desc,"");
            send(&mut app,Message::ObjectSelect(object));assert_eq!(app.object_desc,saved.description);assert_eq!(app.object_typed_values["geography"],"Горы\nЮ");
            // Invalid custom data prevents verified close, keeping the draft.
            app.object_extra_json=text_editor::Content::with_text("{invalid");
            app.object_dirty_since=Some(Instant::now());send(&mut app,Message::ObjectWindowClose);assert!(app.object_window);
            assert_eq!(db.get_world_object(object).unwrap().unwrap(),saved);
            app.object_extra_json=text_editor::Content::with_text(&saved.extra_json);
            send(&mut app,Message::ObjectWindowClose);assert!(!app.object_window);
        });
    }

    #[test]
    fn painted_world_form_callbacks_cannot_touch_another_or_reopened_form() {
        use iced::advanced::{layout,widget::{self,Tree},Layout,Shell};
        let temp=tempfile::tempdir().unwrap();
        let create=|name:&str| {
            let path=temp.path().join(name);let db=ProjectDatabase::open(&path).unwrap();
            db.create_page("Глава",PageKind::Page,None).unwrap();
            let category=db.list_categories().unwrap().into_iter().find(|c|c.name=="Локации").unwrap().id;
            let first=db.create_world_object(category,"Башня").unwrap();
            let second=db.create_world_object(category,"Город").unwrap();
            (path,db,category,first,second)
        };
        let (path,db,category,a,b)=create("first.nw");
        let (other_path,other_db,other_category,other_a,_)=create("second.nw");
        assert_eq!(a,other_a,"fixture must reuse a persistent object ID across projects");
        let picture=temp.path().join("portrait.png");
        image::RgbaImage::from_pixel(8,8,image::Rgba([1,2,3,255])).save(&picture).unwrap();
        crate::settings::with_test_file(temp.path().join("settings.json"),|| {
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
            let send=|app:&mut App,m|{let _=app.update(m);};
            send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,1500.,800.));
            app.open_path(path);send(&mut app,Message::CategorySelect(category));send(&mut app,Message::ObjectSelect(a));
            let painted_scope=Scope::capture(&app);assert!(painted_scope.current(&app));
            // Focus the actual painted short-description input, then capture
            // its native Iced keyboard callback without dispatching it yet.
            let painted_input={
                let size=Size::new(1500.,800.);let mut el=app.main_view();
                let renderer=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                let mut tree=Tree::new(el.as_widget());let node=el.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(size,size));
                let mut focus=widget::operation::focusable::focus(text_input::Id::new("world-object-short").into());
                el.as_widget().operate(&mut tree,Layout::new(&node),&renderer,&mut focus);
                let mut messages=vec![];let mut clipboard=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
                let key=Key::Character("Ж".into());
                let event=Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(keyboard::key::Code::KeyA),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:Some("Ж".into())});
                assert_eq!(el.as_widget_mut().on_event(&mut tree,event,Layout::new(&node),mouse::Cursor::Unavailable,&renderer,&mut clipboard,&mut shell,&Rectangle::with_size(size)),iced::event::Status::Captured);
                drop(shell);
                messages.into_iter().find(|m|matches!(m,Message::WorldFormScoped{scope,message} if *scope==painted_scope&&matches!(message.as_ref(),Message::ObjectShortInput(value) if value=="Ж"))).expect("actual painted input callback")
            };
            send(&mut app,painted_input.clone());assert_eq!(app.object_short,"Ж");
            send(&mut app,painted_scope.wrap(Message::WorldAction(WorldAction::SaveObject)));
            let saved_a=db.get_world_object(a).unwrap().unwrap();assert_eq!(saved_a.short_description,"Ж");
            let late=[
                painted_input,
                painted_scope.wrap(Message::ObjectNameInput("НЕ ТОТ ОБЪЕКТ".into())),
                painted_scope.wrap(Message::ObjectTypedFieldInput{key:"location_type".into(),value:"Чужое поле".into()}),
                painted_scope.wrap(Message::ObjectExtraEdit(text_editor::Action::Edit(text_editor::Edit::Insert('X')))),
                painted_scope.wrap(Message::WorldFormEdit{epoch:app.image_project_epoch,id:a,field:Field::Description,action:text_editor::Action::Edit(text_editor::Edit::Insert('X'))}),
                painted_scope.wrap(Message::WorldAction(WorldAction::SaveObject)),
                painted_scope.wrap(Message::WorldAction(WorldAction::PickImage)),
                painted_scope.wrap(Message::ObjectWindowClose),
            ];
            // Start an image request for A; closing/reopening A must not
            // accept its stale native completion either.
            let retry=Message::WorldAction(WorldAction::PickImage);
            let request=app.begin_image_pick(&retry).unwrap();
            send(&mut app,Message::ObjectSelect(b));
            let scope_b=Scope::capture(&app);assert_ne!(painted_scope,scope_b);
            send(&mut app,scope_b.wrap(Message::ObjectShortInput("Черновик Б".into())));
            let original_b=db.get_world_object(b).unwrap().unwrap();
            let typed=app.object_typed_values.clone();let raw=app.object_extra_json.text();
            let writes=app.project.as_ref().unwrap().db.connection().query_row("SELECT total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();
            for m in &late {send(&mut app,m.clone());}
            assert_eq!(app.selected_object,Some(b));assert!(app.object_window);
            assert!(app.object_dirty_since.is_some());assert_eq!(app.object_name,original_b.name);assert_eq!(app.object_short,"Черновик Б");
            assert_eq!(app.object_typed_values,typed);assert_eq!(app.object_extra_json.text(),raw);assert_eq!(app.object_desc,original_b.description);
            assert_eq!(app.pending_image_pick.as_ref().map(|p|p.0),Some(request),"old photo callback did not replace pending request");
            assert_eq!(db.get_world_object(b).unwrap().unwrap(),original_b);
            assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("SELECT total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),writes);
            send(&mut app,scope_b.wrap(Message::WorldAction(WorldAction::SaveObject)));
            assert_eq!(db.get_world_object(b).unwrap().unwrap().short_description,"Черновик Б");
            // Same persistent A, new loaded generation; old signals cannot
            // edit the new form or save/close it, even within one project.
            send(&mut app,Message::ObjectSelect(a));assert_ne!(Scope::capture(&app),painted_scope);
            for m in &late {send(&mut app,m.clone());}
            send(&mut app,Message::ImagePicked(request,Box::new(retry),Some(picture)));
            assert!(app.object_window);assert!(app.object_dirty_since.is_none());assert_eq!(db.get_world_object(a).unwrap().unwrap(),saved_a);
            assert_eq!(app.object_name,saved_a.name);assert_eq!(app.object_short,saved_a.short_description);
            assert!(app.pending_image_pick.is_none());
            app.open_path(other_path);send(&mut app,Message::CategorySelect(other_category));send(&mut app,Message::ObjectSelect(other_a));
            let original_other=other_db.get_world_object(other_a).unwrap().unwrap();
            let writes=app.project.as_ref().unwrap().db.connection().query_row("SELECT total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();
            for m in &late {send(&mut app,m.clone());}
            assert!(app.object_window&&app.object_dirty_since.is_none());assert_eq!(app.object_short,original_other.short_description);assert_eq!(app.object_name,original_other.name);
            assert_eq!(other_db.get_world_object(other_a).unwrap().unwrap(),original_other);assert!(app.pending_image_pick.is_none());
            assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("SELECT total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),writes);
        });
    }

    #[test]
    fn form_rendered_footer_scroll_and_dpi() {
        use iced::advanced::{layout,renderer,widget::{self,Tree},Layout};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join("visual-form.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        db.create_page("Глава",PageKind::Page,None).unwrap();
        let cat=db.list_categories().unwrap().into_iter().find(|c|c.name=="Локации").unwrap().id;
        let object=db.create_world_object(cat,"Лунная библиотека").unwrap();
        db.update_world_object(object,&WorldObjectPatch{
            short_description:Some("Тихий архив на краю города".into()),description:Some("На крыше башни открыта обзорная галерея.\nСеверное окно выходит на реку.".into()),
            extra_json:Some(json!({"geography":"Крутой берег","location_type":"Город","atmosphere":"Спокойная","architecture":"Каменная башня","population":"Архивариусы","points_of_interest":"Старый маяк","resources":["книги","чернила"],"connections":"Северная тропа"}).to_string()),..Default::default()
        }).unwrap();drop(db);
        crate::settings::with_test_file(temp.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let send=|app:&mut App,m|{let _=app.update(m);};
            send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,1500.,800.));app.open_path(path);
            send(&mut app,Message::CategorySelect(cat));send(&mut app,Message::ObjectSelect(object));
            let rgba=[55u8,120,165,255].repeat(100*136);app.object_images.insert(object,ImageHandle::from_rgba(100,136,rgba));
            let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
            let mut element=app.main_view();let mut tree=Tree::new(element.as_widget());
            let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let n=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
            let theme=app.theme();let palette=theme.extended_palette();
            let measure=|r:&mut Renderer,tree:&Tree|{
                element.as_widget().draw(tree,r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&n),mouse::Cursor::Unavailable,&viewport);
            };
            measure(&mut r,&tree);
            let rect=app.float_metrics.borrow()[&FloatKind::Object].rect;
            assert!(rect.x>=0.&&rect.y>=0.&&rect.x+rect.width<=size.width&&rect.y+rect.height<=size.height);
            let Renderer::Secondary(mut skia)=r else{panic!()};
            let labels=|skia:&mut iced_tiny_skia::Renderer|{
                let mut out=vec![];
                for layer in skia.layers(){for item in &layer.text{for text in item.as_slice(){
                    let name=match text{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                    if let(Some(name),Some(bounds))=(name,text.visible_bounds()){out.push((name,bounds*item.transformation()));}
                }}}out
            };
            let first=labels(&mut skia);for label in ["Основное","Название","Краткое описание","Полное описание","Сохранить объект","Закрыть"]{
                let b=first.iter().find(|(t,_)|t==label).expect(label).1;assert!(b.y>=rect.y&&b.y+b.height<=rect.y+rect.height+1.);
            }
            let capture=|skia:&mut iced_tiny_skia::Renderer,stage:&str|{
                for dpi in [1.,1.25,2.]{
                    let(w,h)=((size.width*dpi)as u32,(size.height*dpi)as u32);
                    let mut pix=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
                    let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),dpi as f64);
                    skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
                    for p in pix.data_mut().chunks_exact_mut(4){p.swap(0,2);}
                    if let Some(dir)=std::env::var_os("WW_WORLD_FORM_FRAMES"){pix.save_png(PathBuf::from(dir).join(format!("{stage}-dpi{:03}.png",(dpi*100.)as u32))).unwrap();}
                }
            };
            capture(&mut skia,"location-top");
            // Scroll the actual body by its exact ID while footer stays fixed.
            struct ScrollEnd(widget::Id);
            impl widget::Operation for ScrollEnd{
                fn container(&mut self,_:Option<&widget::Id>,_:Rectangle,children:&mut dyn FnMut(&mut dyn widget::Operation)){children(self);}
                fn scrollable(&mut self,state:&mut dyn widget::operation::Scrollable,id:Option<&widget::Id>,_:Rectangle,_:Rectangle,_:iced::Vector){
                    if id==Some(&self.0){state.scroll_to(scrollable::AbsoluteOffset{x:0.,y:10000.});}
                }
            }
            let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            element.as_widget().operate(&mut tree,Layout::new(&n),&r,&mut ScrollEnd(scrollable::Id::new("world-object-scroll").into()));
            measure(&mut r,&tree);let Renderer::Secondary(mut skia)=r else{panic!()};
            let last=labels(&mut skia);
            assert!(last.iter().any(|(t,b)|t=="Дополнительные данные"&&b.y>=rect.y&&b.y<=rect.y+rect.height));
            let before=first.iter().find(|(t,_)|t=="Сохранить объект").unwrap().1;
            let after=last.iter().find(|(t,_)|t=="Сохранить объект").unwrap().1;
            assert_eq!(before,after,"save footer moved with scroll");
            capture(&mut skia,"location-bottom");
        });
    }

}
