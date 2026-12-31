//! Naming forms retain an exact target and project epoch independently of selection.
use super::*;
use crate::i18n_catalog::{UiKey,t,localized_text};
use iced::widget::column;

#[derive(Clone,Debug)]
pub(super) enum Action { Input(String), Accept, Cancel }
#[derive(Clone,Debug)]
pub(super) enum Target { Page(PageNameIdentity), NewCategory, Category(Category), Object(i64,String) }
#[derive(Clone,Debug)]
pub(super) struct Draft {pub request:u64, pub epoch:u64, pub target:Target,pub notice:Option<String>}
pub(super) fn focus(id:&'static str)->Task<Message>{
    let id=text_input::Id::new(id);
    text_input::focus(id.clone()).chain(text_input::select_all(id))
}
impl App {
    pub(super) fn focus_inline_name(&self,id:&'static str)->Task<Message> {
        match self.main_window_id {Some(win)=>iced::window::gain_focus(win).chain(focus(id)),None=>focus(id)}
    }
    pub(super) fn allocate_name_request(&mut self)->u64 {
        self.next_inline_name=self.next_inline_name.wrapping_add(1);self.next_inline_name
    }
    pub(super) fn start_inline_name(&mut self,target:Target) {
        let request=self.allocate_name_request();
        self.inline_name=Some(Draft{request,epoch:self.image_project_epoch,target,notice:None});
        self.inline_name_pos=None;
        self.ctx=None;
    }
    pub(super) fn inline_name_open(&self)->bool {
        self.inline_name.as_ref().is_some_and(|d| d.epoch==self.image_project_epoch && match d.target {
            Target::Page(ref identity)=>self.rename_target==Some(identity.id),
            Target::NewCategory=>self.world_category_prompt&&self.world_category_edit_id.is_none(),
            Target::Category(ref category)=>self.world_category_prompt&&self.world_category_edit_id==Some(category.id),
            Target::Object(id,_)=>self.world_object_prompt&&self.world_create_object_origin==Some((d.epoch,id)),
        })
    }
    pub(super) fn cancel_inline_name(&mut self) {
        self.inline_name=None;self.rename_target=None;self.rename_text.clear();
        self.world_category_prompt=false;self.world_category_edit_id=None;self.world_category_name.clear();
        self.clear_world_object_prompt();
        if self.float_drag.is_some_and(|(k,_)|k==FloatKind::InlineName){self.float_drag=None;}
    }
    pub(super) fn name_form_notice(&mut self,notice:String){
        if let Some(d)=self.inline_name.as_mut().filter(|d|matches!(&d.target,Target::Page(_)|Target::Category(_))){d.notice=Some(notice);}
    }
    pub(super) fn validate_inline_name(&mut self)->bool {
        let result=if let (Some(d),Some(p))=(&self.inline_name,&self.project) {
            if !self.inline_name_open(){Ok(false)}else{match &d.target {
                Target::Page(identity)=>p.db.page_name_identity(identity.id).map(|row|row.as_ref()==Some(identity)),
                Target::NewCategory=>Ok(true),
                Target::Category(category)=>p.db.list_categories().map(|rows|rows.iter().any(|r|r==category&&!r.is_default)),
                Target::Object(id,name)=>p.db.list_categories().map(|rows|rows.iter().any(|r|r.id==*id&&r.name==*name)),
            }}
        }else{Ok(false)};
        match result {
            Ok(true)=>true,
            Ok(false)=>{
                if self.inline_name.as_ref().is_some_and(|d|matches!(&d.target,Target::Page(_)|Target::Category(_)))&&self.inline_name_open(){
                    if self.inline_name.as_ref().is_some_and(|d|matches!(&d.target,Target::Category(_))){self.refresh_world();}else{self.refresh_pages();}
                    self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::WorldTreeRenameFailedDraftRetained);
                    self.name_form_notice(t(UiKey::WorldTreeItemChangedRetainRenameDraft).into());
                }else{self.cancel_inline_name();self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::WorldTreeNameOrProjectChanged);}
                false
            },
            Err(e)=>{self.set_notice_args(crate::i18n_notice::Kind::General,UiKey::WorldTreeCheckNameFailed,vec![("e",crate::i18n_core_error::core_error_arg(&e))]);self.name_form_notice(self.display_notice(&self.status));false}
        }
    }
    pub(super) fn inline_name_action(&mut self,request:u64,action:Action) {
        if !self.inline_name_open(){return;}
        let Some(d)=self.inline_name.as_ref().filter(|d|d.request==request).cloned() else{return;};
        match action {
            Action::Cancel=>self.cancel_inline_name(),
            Action::Input(value)=>match d.target {
                Target::Page(..)=>self.rename_text=value,
                Target::NewCategory|Target::Category(..)=>self.world_category_name=value,
                Target::Object(..)=>self.world_create_object_name=value,
            },
            Action::Accept=>match d.target {
                Target::Page(..)=>self.tree_rename(),
                Target::NewCategory=>self.create_world_category_from_prompt(),
                Target::Category(..)=>self.rename_world_category_from_prompt(),
                Target::Object(..)=>self.create_world_object_from_prompt(),
            },
        }
    }
    pub(super) fn push_inline_name<'a>(&'a self,layers:&mut Vec<Element<'a,Message>>) {
        if !self.inline_name_open(){return;}
        let d=self.inline_name.as_ref().unwrap();let req=d.request;
        let (heading,placeholder,id,value,action)=match d.target {
            Target::Page(ref identity)=>(if self.pages.iter().any(|r|r.id==identity.id&&r.is_folder){t(UiKey::WorldTreeRenameFolder)}else{t(UiKey::WorldTreeRenamePage)},t(UiKey::WorldTreeName),"rename-page",&self.rename_text,t(UiKey::WorldTreeSave)),
            Target::NewCategory=>(t(UiKey::WorldTreeCreateCategory),t(UiKey::WorldTreeCategoryName),"world-category-name",&self.world_category_name,t(UiKey::WorldTreeCreate)),
            Target::Category(..)=>(t(UiKey::WorldTreeRenameCategory),t(UiKey::WorldTreeCategoryName),"world-category-name",&self.world_category_name,t(UiKey::WorldTreeSave)),
            Target::Object(..)=>(t(UiKey::WorldTreeCreateObject),t(UiKey::WorldTreeObjectName),"world-create-name",&self.world_create_object_name,t(UiKey::WorldTreeCreate)),
        };
        let cancel=Message::InlineName(req,Action::Cancel);
        let accept=Message::InlineName(req,Action::Accept);
        let mut form=column![localized_text(placeholder).size(FONT_SMALL).color(pal_muted()),
            // TinySkia ignores the inner paragraph viewport. Use the same
            // renderer scissor as World forms without replacing the native
            // text input, its operations, selection or horizontal scroll.
            world_clipped_control(text_input(placeholder,value).font(world_form::form_font()).id(text_input::Id::new(id)).padding([6.5,8.]).style(input_style)
                .on_input(move |v|Message::InlineName(req,Action::Input(v))).on_submit(accept.clone()).into()),
        ].spacing(6);
        if let Some(notice)=&d.notice{
            form=form.push(localized_text(notice.as_str()).size(FONT_SMALL).color(pal_text()).width(Length::Fill).wrapping(iced::widget::text::Wrapping::WordOrGlyph));
        }
        let form=form.push(row![horizontal_space(),text_btn(t(UiKey::WorldTreeCancel),cancel.clone()),text_btn(action,accept).style(ui_btn_style(true))].spacing(6));
        // Modal backdrop prevents any underlying selection from replacing the target.
        layers.push(mouse_area(container(text("")).width(Length::Fill).height(Length::Fill))
            .on_press(cancel.clone()).on_right_press(cancel.clone()).into());
        layers.push(self.float_window(FloatKind::InlineName,heading,380.,self.inline_name_pos,cancel,form.into()));
    }
}
