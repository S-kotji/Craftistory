//! Scoped World-field picker. The displayed object and card are verified
//! transactionally before copying; snapshots are not live World references.
use super::*;
use crate::i18n_catalog::{t,f,UiKey,localized_text};
use iced::widget::column;
use writer_world_core::board_fields::{BoardFields, BoardFieldTarget};

#[derive(Clone, Debug)]
pub(super) enum Action {
    Search(String), Choose(i64), Confirm, Close,
    PickImage,
    ImagePicked{pick:u64,path:Option<PathBuf>},
    ConfirmImage,
}
#[derive(Clone)]
pub(super) struct Choice {
    pub object: WorldObject,
    pub category: String,
    pub display_category:String,
    pub kind: &'static str,
}
pub(super) struct Picker {
    pub request: u64,
    epoch: u64,
    space: i64,
    expected: BoardCard,
    target: BoardFieldTarget,
    occupied: bool,
    image_allowed: bool,
    image_occupied: bool,
    image_pending: Option<u64>,
    image_confirm: Option<PathBuf>,
    notice:Option<String>,
    retry_disabled:bool,
    query: String,
    options: Vec<Choice>,
    confirm: Option<Choice>,
}
fn choices_for_field(db:&ProjectDatabase,expected:&BoardCard,target:BoardFieldTarget)->Result<Vec<Choice>,String>{
    let cats=db.list_categories().map_err(|e|f(UiKey::BoardCouldNotOpenWorldE,&[("e",&(e).to_string())]))?;
    let mut options=Vec::new();
    for category in cats {
        let kind=world_category_card_type(&category.name);
        if !target.accepts(&expected.card_type,kind){continue;}
        let objects=db.list_world_objects(category.id).map_err(|e|f(UiKey::BoardCouldNotReadCategoryE,&[("e",&(e).to_string())]))?;
        for object in objects {options.push(Choice{object,category:category.name.clone(),display_category:world_form::category_label(&category).to_owned(),kind});}
    }
    Ok(options)
}
// Keep the familiar single-line label for unambiguous rows. Compare the
// *displayed* labels (including ellipsis), before search filters the list, so
// a query cannot change how the same object is identified.
fn choice_label(choice:&Choice)->String{
    let name=board_cards::clipped_label(&choice.object.name,290.,FONT_UI,false);
    let category=board_cards::clipped_label(&choice.display_category,120.,FONT_UI,false);
    format!("{name} · {category}")
}
fn choice_identity(choice:&Choice)->String{
    let prefix=format!("#{}",choice.object.id);
    let context=if !choice.object.short_description.trim().is_empty(){&choice.object.short_description}else{&choice.object.description};
    let context=context.split_whitespace().collect::<Vec<_>>().join(" ");
    if context.is_empty(){return prefix;}
    let prefix=format!("{prefix} · ");
    let context=board_cards::clipped_label(&context,(420.-board_cards::label_width(&prefix,FONT_SMALL,false)).max(0.),FONT_SMALL,false);
    format!("{prefix}{context}")
}
impl Picker {
    pub fn current(&self, app: &App) -> bool {
        self.epoch == app.image_project_epoch && app.active_tab()==TabKind::Board
            && app.active_space==Some(self.space) && app.board_preview.is_none()
            && app.graph_cards.iter().any(|c|c==&self.expected)
    }
}
impl App {
    pub(super) fn open_board_field_picker(&mut self, id:i64, target:BoardFieldTarget) {
        if self.active_tab()!=TabKind::Board || self.board_preview.is_some() || self.drag.is_some()
            || self.port_from.is_some() || self.board_ux.field_picker.is_some() || self.vars_open {return;}
        if let Some(edit)=self.card_edit.as_ref() {
            if edit.original.id!=id || !self.persist_card_edit(true) {return;}
        }
        let Some(card)=self.graph_cards.iter().find(|c|c.id==id).cloned() else{return};
        self.begin_board_field_picker(card,target,None);
    }
    pub(super) fn begin_board_field_picker(&mut self, expected:BoardCard, target:BoardFieldTarget, candidate:Option<Choice>) {
        let Some(space)=self.active_space else{return};
        let Some(project)=&self.project else{return};
        let fields=match BoardFields::read(&expected.extra_json) {
            Ok(f)=>f,Err(e)=>{self.set_notice(crate::i18n_notice::Kind::General,UiKey::BoardCannotEditFieldE,&[("e",&(e).to_string())]);return;}
        };
        let occupied=fields.target_is_occupied(target);
        let image_allowed=target.accepts_image(&expected.card_type);
        // The visible portrait/location may be the linked World thumbnail,
        // not an independently copied BoardFields snapshot. The same
        // displayed image still needs explicit replacement confirmation.
        let visible_linked_image=expected.linked_object_type=="world"&&expected.linked_object_id.is_some()
            && matches!(target,BoardFieldTarget::Portrait|BoardFieldTarget::LocationImage|BoardFieldTarget::ItemImage|BoardFieldTarget::OrganizationEmblem)
            && self.graph_image_handles.get(&expected.id).is_some_and(|im|im.1.0>0&&im.1.1>0);
        // A newly typed item/emblem slot may display the linked source image
        // before any independent snapshot exists. Copying another World
        // object would replace that visible art, so require confirmation.
        let occupied=occupied||(visible_linked_image&&matches!(target,BoardFieldTarget::ItemImage|BoardFieldTarget::OrganizationEmblem));
        let image_occupied=fields.target_has_image(target)||visible_linked_image;
        let options=match choices_for_field(&project.db,&expected,target){
            Ok(options)=>options,Err(error)=>{self.status=error;return;}
        };
        self.board_ux.field_picker_request=self.board_ux.field_picker_request.wrapping_add(1).max(1);
        self.world_drag=None;
        self.ctx=None;
        self.board_ux.field_picker=Some(Picker {
            request:self.board_ux.field_picker_request, epoch:self.image_project_epoch,space,expected,
            target,occupied,image_allowed,image_occupied,image_pending:None,image_confirm:None,notice:None,retry_disabled:false,
            query:String::new(),options,confirm:candidate,
        });
    }
    pub(super) fn board_field_picker_action(&mut self, request:u64, action:Action) {
        let Some(mut picker)=self.board_ux.field_picker.take() else{return};
        if picker.request!=request {self.board_ux.field_picker=Some(picker);return;}
        if !picker.current(self) {
            self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardTheCardHasChangedReopenTheField);return;
        }
        // A stale target must never be rebound to a different saved card. Keep
        // the actionable error visible, but allow only explicit close.
        if picker.retry_disabled && !matches!(&action,Action::Close){
            self.board_ux.field_picker=Some(picker);return;
        }
        // A native dialog may return after picker close, a second request or
        // navigation. Only its exact request can supply the selected file.
        if picker.image_pending.is_some() && !matches!(&action,Action::Close|Action::ImagePicked{..}){
            self.board_ux.field_picker=Some(picker);return;
        }
        if matches!(&action,Action::PickImage) {
            if picker.image_allowed {
                self.next_image_pick=self.next_image_pick.wrapping_add(1).max(1);
                let pick=self.next_image_pick;
                picker.image_pending=Some(pick);
                picker.image_confirm=None;picker.confirm=None;picker.notice=None;
                let dialog=rfd::AsyncFileDialog::new()
                    .set_title(t(UiKey::BoardCardImage))
                    .add_filter(t(UiKey::BoardImages),&["png","jpg","jpeg","bmp","gif","webp"])
                    .pick_file();
                self.dialog_task=Some(Task::perform(dialog,move |file|Message::BoardFieldPicker{request,action:Action::ImagePicked{
                    pick,path:file.map(|f|f.path().to_path_buf())
                }}));
            }
            self.board_ux.field_picker=Some(picker);
            return;
        }
        let mut image=None;
        let choice=match action {
            Action::Close=>{
                if picker.retry_disabled {
                    // A rejected picker must not send the user back to an
                    // obsolete canvas. Refresh only the exact active board,
                    // read-only, before a fresh deliberate field click.
                    match self.refresh_board_scope(picker.epoch,Some(picker.space),picker.expected.board_id){
                        Ok(())=>self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardTheBoardWasRefreshedReopenTheField),
                        Err(error)=>self.set_notice(crate::i18n_notice::Kind::General,UiKey::BoardCouldNotRefreshBoardError,&[("error",&error)]),
                    };
                }
                self.float_drag=None;return;
            }
            Action::Search(query)=>{picker.query=query;picker.confirm=None;picker.image_confirm=None;None}
            Action::Choose(id)=>{
                picker.image_confirm=None;
                let choice=picker.options.iter().find(|o|o.object.id==id).cloned();
                if choice.is_some(){picker.notice=None;}
                if picker.occupied {picker.confirm=choice;None} else {choice}
            }
            Action::Confirm=>picker.confirm.clone().filter(|_|picker.occupied),
            Action::ImagePicked{pick,path}=>{
                if picker.image_pending==Some(pick) {
                    picker.image_pending=None;
                    if let Some(path)=path.filter(|_|picker.image_allowed){
                        if picker.image_occupied {picker.image_confirm=Some(path);}
                        else {image=Some(path);}
                    }
                }
                None
            }
            Action::ConfirmImage=>{
                if picker.image_allowed && picker.image_occupied {image=picker.image_confirm.take();}
                None
            }
            Action::PickImage=>unreachable!("image request handled above"),
        };
        if let Some(path)=image {
            let Some(project)=&self.project else{return};
            // Core performs the exact persistent card verification before
            // importing the selected file and changes only its image.
            match project.db.set_board_field_image_verified(picker.space,&picker.expected,picker.target,&path,picker.image_occupied){
                Ok(card)=>{
                    self.load_graph();self.selected=Some(card.id);self.board_multi.clear();self.selected_edge=None;
                    self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::BoardCardImageSaved);
                    self.float_drag=None;
                }
                Err(error)=>{
                    // A bad file is retryable on the same live target. A
                    // stale saved card is not: invalidate the old controls
                    // just as for rejected World copies, then refresh on
                    // intentional close.
                    if !self.field_picker_saved_target_matches(&picker){
                        self.recover_board_field_picker(picker,error.to_string());
                    }else{
                        self.set_notice(crate::i18n_notice::Kind::General,UiKey::BoardImageUnchangedError,&[("error",&(error).to_string())]);
                        picker.notice=Some(self.display_notice(&self.status));
                        self.board_ux.field_picker=Some(picker);
                    }
                }
            }
        }else if let Some(choice)=choice {
            if let Err(reason)=self.copy_board_field(picker.space,&picker.expected,picker.target,choice,picker.occupied){
                self.recover_board_field_picker(picker,reason);
            }
            self.float_drag=None;
        }else{self.board_ux.field_picker=Some(picker);}
    }
    fn field_picker_saved_target_matches(&self,picker:&Picker)->bool{
        self.project.as_ref().is_some_and(|project|{
            project.db.get_page(picker.space).ok().flatten().is_some_and(|page|
                page.node_type=="page"&&page.content==format!("{SPACE_MARK}{}",picker.expected.board_id))
                && project.db.list_board_cards(picker.expected.board_id).ok().is_some_and(|cards|
                    cards.iter().any(|c|c==&picker.expected))
        })
    }
    fn recover_board_field_picker(&mut self,mut picker:Picker,reason:String){
        // Failure means no transaction committed. Never let a queued confirm
        // or a native callback for the old options act on the refreshed list.
        self.board_ux.field_picker_request=self.board_ux.field_picker_request.wrapping_add(1).max(1);
        picker.request=self.board_ux.field_picker_request;
        picker.confirm=None;picker.image_confirm=None;picker.image_pending=None;
        let reason=if reason=="Объект изменился. Повторите перетаскивание." {t(UiKey::BoardTheObjectHasChanged).to_owned()}else{reason};
        // The destination is still the exact originally displayed saved
        // card, or retry is disabled. A new copy always verifies in storage
        // again; refreshing source choices does not relax that check.
        let refreshed=self.project.as_ref().and_then(|project|{
            if !self.field_picker_saved_target_matches(&picker){return None;}
            Some(choices_for_field(&project.db,&picker.expected,picker.target))
        });
        let target_unavailable=refreshed.is_none();
        let advice=match refreshed{
            Some(Ok(options))=>{
                picker.options=options;picker.query.clear();
                t(UiKey::BoardTheListWasRefreshedSelectTheObjectAgain).to_owned()
            }
            Some(Err(error))=>{
                picker.retry_disabled=true;picker.options.clear();
                f(UiKey::BoardErrorCloseTheWindowAndReopenTheField,&[("error",&(error).to_string())])
            }
            None=>{
                picker.retry_disabled=true;picker.options.clear();
                t(UiKey::BoardTheCardIsUnavailableOrHasChangedCloseThe).to_owned()
            }
        };
        picker.notice=Some(if target_unavailable{
            // The generic storage reason also asks to reopen the card.
            // Replace that duplicate instruction with the one safe action.
            f(UiKey::BoardFieldUnchangedAdvice,&[("advice",&(advice).to_string())])
        }else{f(UiKey::BoardFieldUnchangedReasonAdvice,&[("reason",&(reason).to_string()),("advice",&(advice).to_string())])});
        self.status=picker.notice.clone().unwrap();
        self.board_ux.field_picker=Some(picker);
    }
    pub(super) fn copy_board_field(&mut self,space:i64,expected:&BoardCard,target:BoardFieldTarget,choice:Choice,replace:bool)->Result<(),String>{
        let Some(project)=&self.project else{return Err(t(UiKey::BoardProjectIsClosed2).into())};
        match project.db.copy_world_to_board_field_verified(space,expected,&choice.object,&choice.category,choice.kind,target,replace){
            Ok(card)=>{
                self.load_graph();self.selected=Some(card.id);self.board_multi.clear();self.selected_edge=None;
                self.set_notice(crate::i18n_notice::Kind::General,UiKey::BoardDataCopied,&[("p0",&(choice.object.name).to_string())]);Ok(())
            }
            Err(error)=>{let reason=error.to_string();self.set_notice_args(crate::i18n_notice::Kind::General,UiKey::BoardCouldNotFillFieldReason,vec![("reason",crate::i18n_core_error::core_error_arg(&error))]);Err(reason)}
        }
    }
    pub(super) fn board_field_picker_panel<'a>(&'a self,picker:&'a Picker)->Element<'a,Message>{
        let r=picker.request;
        if picker.retry_disabled {
            return column![
                localized_text(board_cards::display_field_target(picker.target)).size(FONT_UI),
                localized_text(picker.notice.as_deref().unwrap_or(t(UiKey::BoardFieldUnchangedReopenTheBoard))).size(FONT_SMALL).width(Length::Fill),
                row![horizontal_space(),text_btn(t(UiKey::BoardCancel),Message::BoardFieldPicker{request:r,action:Action::Close})]
            ].spacing(8).into();
        }
        let query=picker.query.trim().to_lowercase();
        let labels:Vec<_>=picker.options.iter().map(choice_label).collect();
        let mut counts=std::collections::HashMap::new();
        for label in &labels {*counts.entry(label.as_str()).or_insert(0usize)+=1;}
        let ambiguous=|label:&str|counts.get(label).copied().unwrap_or_default()>1;
        let mut options=column![].spacing(5);
        let mut found=0;
        for (choice,label) in picker.options.iter().zip(&labels).filter(|(o,_)|query.is_empty() || o.object.name.to_lowercase().contains(&query) || o.category.to_lowercase().contains(&query)||o.display_category.to_lowercase().contains(&query)){
            found+=1;
            let action=Message::BoardFieldPicker{request:r,action:Action::Choose(choice.object.id)};
            if ambiguous(label){
                let details=column![
                    localized_text(label.clone()).size(FONT_UI).wrapping(iced::widget::text::Wrapping::None),
                    localized_text(choice_identity(choice)).size(FONT_SMALL).wrapping(iced::widget::text::Wrapping::None).color(pal_muted()),
                ].spacing(2);
                options=options.push(button(details).padding([4,10]).style(ui_btn_style(false)).on_press(action).width(Length::Fill));
            }else{
                options=options.push(text_btn(label,action).width(Length::Fill));
            }
        }
        if found==0 {options=options.push(localized_text(t(UiKey::BoardNoMatchingObjectsInWorld)).size(FONT_SMALL).color(pal_muted()));}
        let mut body=column![
            localized_text(board_cards::display_field_target(picker.target)).size(FONT_UI),
            localized_text(t(UiKey::BoardChooseAnObjectItsDataWillBeCopiedInto)).size(FONT_SMALL).color(pal_muted()),
            text_input(t(UiKey::BoardSearchByNameOrCategory), &picker.query).font(board_cards::label_style(&picker.query,false,false).0).padding([6.5,8.0]).style(input_style)
                .on_input(move |query| Message::BoardFieldPicker{request:r,action:Action::Search(query)}),
            scrollable(options).spacing(6.).height(Length::Fixed(205.)),
        ].spacing(8);
        if picker.image_allowed {
            let label=if picker.image_occupied{t(UiKey::BoardReplaceImageFromComputer)}else{t(UiKey::BoardAddImageFromComputer)};
            let pick=button(localized_text(label).size(FONT_UI)).padding([7.,9.]).style(ui_btn_style(false))
                .on_press_maybe(picker.image_pending.is_none().then(||Message::BoardFieldPicker{request:r,action:Action::PickImage}));
            body=body.push(hline()).push(pick);
            if picker.image_pending.is_some(){body=body.push(localized_text(t(UiKey::BoardWaitingForFileSelection)).size(FONT_SMALL).color(pal_muted()));}
        }
        if let Some(notice)=&picker.notice{body=body.push(localized_text(notice.clone()).size(FONT_SMALL));}
        if let Some(path)=&picker.image_confirm {
            let name=path.file_name().and_then(|n|n.to_str()).unwrap_or(t(UiKey::BoardSelectedImage));
            let name=board_cards::clipped_label(name,370.,FONT_UI,false);
            body=body.push(localized_text(f(UiKey::BoardReplaceTheImageWithNameObjectDataWillNot,&[("name",&(name).to_string())])).size(FONT_SMALL))
                .push(text_btn(t(UiKey::BoardReplaceImage),Message::BoardFieldPicker{request:r,action:Action::ConfirmImage}));
        }
        if let Some(choice)=&picker.confirm {
            let name=board_cards::clipped_label(&choice.object.name,380.,FONT_UI,false);
            body=body.push(localized_text(f(UiKey::BoardReplaceTheFieldContentsWithName,&[("name",&(name).to_string())])).size(FONT_UI));
            if ambiguous(&choice_label(choice)){
                body=body.push(localized_text(choice_identity(choice)).size(FONT_SMALL).color(pal_muted()));
            }
            body=body.push(text_btn(t(UiKey::BoardReplace),Message::BoardFieldPicker{request:r,action:Action::Confirm}));
        }
        body.push(row![horizontal_space(),text_btn(t(UiKey::BoardCancel),Message::BoardFieldPicker{request:r,action:Action::Close})]).into()
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    fn send(app:&mut App,m:Message){let _=app.update(m);}
    fn image_action(app:&mut App,action:Action){
        let request=app.board_ux.field_picker.as_ref().unwrap().request;
        send(app,Message::BoardFieldPicker{request,action});
    }
    fn begin_file_pick(app:&mut App)->(u64,u64){
        // Drop the returned asynchronous Task: the native UI itself requires
        // a real desktop, while the actual reducer/callback is exercised here.
        image_action(app,Action::PickImage);
        let picker=app.board_ux.field_picker.as_ref().unwrap();
        (picker.request,picker.image_pending.unwrap())
    }
    fn image_callback(app:&mut App,request:u64,pick:u64,path:PathBuf){
        send(app,Message::BoardFieldPicker{request,action:Action::ImagePicked{pick,path:Some(path)}});
    }
    #[test]
    fn own_image_picker_replaces_only_image_and_rejects_stale_native_callback(){
        let dir=tempfile::tempdir().unwrap();
        crate::settings::with_test_file(dir.path().join("settings.json"),||{
            let path=dir.path().join("ImagePicker.nw");let db=ProjectDatabase::open(&path).unwrap();
            db.create_page("Глава",PageKind::Page,None).unwrap();
            let space=db.create_space_file_verified(None).unwrap();
            let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
            let id=db.create_board_card(board,"Локация","location",20.,20.).unwrap();
            let other=db.create_board_card(board,"Другой","location",500.,20.).unwrap();
            let first=dir.path().join("first.png");let next=dir.path().join("next.png");
            image::RgbaImage::from_pixel(2,2,image::Rgba([1,2,3,255])).save(&first).unwrap();
            image::RgbaImage::from_pixel(2,2,image::Rgba([6,7,8,255])).save(&next).unwrap();
            let categories=db.list_categories().unwrap();
            let category=categories.iter().find(|c|c.name=="Локации").unwrap();
            let object_id=db.create_world_object(category.id,"Порт").unwrap();
            db.update_world_object(object_id,&WorldObjectPatch{short_description:Some("Описание".into()),..Default::default()}).unwrap();
            let original=db.get_world_object(object_id).unwrap().unwrap();
            let (mut app,_)=App::new();let win=app.main_window_opening.unwrap();
            send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,1920.,900.));
            app.settings.detached_panels.clear();app.settings.detached_group_open=false;
            app.settings.recent=vec![path.to_string_lossy().to_string()];
            send(&mut app,Message::OpenRecent(path.clone()));send(&mut app,Message::TreeSelect(space));
            let open=|app:&mut App,id|send(app,Message::BoardOpenFieldPicker(id,BoardFieldTarget::LocationImage));
            open(&mut app,id);image_action(&mut app,Action::Choose(object_id));
            let initial=db.list_board_cards(board).unwrap();
            let snapshot=BoardFields::read(&initial[0].extra_json).unwrap().location_image.unwrap();
            assert_eq!(snapshot.name,"Порт");assert!(snapshot.image_path.is_empty());
            open(&mut app,id);
            let (request,pick)=begin_file_pick(&mut app);
            image_callback(&mut app,request,pick.wrapping_add(1),next.clone());
            assert_eq!(db.list_board_cards(board).unwrap(),initial);
            image_callback(&mut app,request,pick,first.clone());
            let after=db.list_board_cards(board).unwrap();
            let saved=BoardFields::read(&after[0].extra_json).unwrap().location_image.unwrap();
            assert_eq!(saved.name,snapshot.name);assert_eq!(saved.short_description,snapshot.short_description);
            assert!(db.resolve_asset_path(&saved.image_path).is_file());
            assert_eq!(db.get_world_object(object_id).unwrap().unwrap(),original);
            // Existing image is not overwritten when the native picker returns;
            // it needs one more explicit confirmation.
            open(&mut app,id);let (request,pick)=begin_file_pick(&mut app);
            image_callback(&mut app,request,pick,next.clone());
            assert!(app.board_ux.field_picker.as_ref().unwrap().image_confirm.is_some());
            assert_eq!(db.list_board_cards(board).unwrap(),after);
            image_action(&mut app,Action::ConfirmImage);
            let replaced=db.list_board_cards(board).unwrap();
            let changed=BoardFields::read(&replaced[0].extra_json).unwrap().location_image.unwrap();
            assert_ne!(saved.image_path,changed.image_path);assert_eq!(changed.name,saved.name);
            // Old native completion cannot affect a newly opened field.
            open(&mut app,id);let (old_request,old_pick)=begin_file_pick(&mut app);
            image_action(&mut app,Action::Close);open(&mut app,other);
            image_callback(&mut app,old_request,old_pick,first.clone());
            assert_eq!(db.list_board_cards(board).unwrap(),replaced);
            let (request,pick)=begin_file_pick(&mut app);
            db.update_board_card(other,&BoardCardPatch{title:Some("Изменён извне".into()),..Default::default()}).unwrap();
            let external=db.list_board_cards(board).unwrap();
            image_callback(&mut app,request,pick,first.clone());
            assert_eq!(db.list_board_cards(board).unwrap(),external);
            assert!(app.status.contains("не изменено"));
        });
    }
}
