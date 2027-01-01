//! Basic manuscript formats. Uses the same saved publication scope and
//! explicit manuscript-save gate as PDF, without invoking print layout.
use super::*;
use crate::i18n_catalog::{UiKey,t,f,tr,localized_text as ltext};
use crate::i18n_notice::Kind as NoticeKind;
use super::publication_ui::ScopePickerStyle;
use writer_world_core::{
    manuscript_export::{ManuscriptFormat,render_manuscript},
    publication::{PublicationScope,PublicationSnapshot},
};
use super::publication_ui::ScopeChoice;

// Presentation only; core's canonical labels and export format bytes remain unchanged.
fn display_format(format:ManuscriptFormat)->&'static str{match format{
    ManuscriptFormat::Txt=>t(UiKey::CoreManuscriptTxtLabel),
    ManuscriptFormat::Markdown=>format.label(),
    ManuscriptFormat::Html=>t(UiKey::CoreManuscriptHtmlLabel),
}}
fn display_limitations(format:ManuscriptFormat)->&'static str{match format{
    ManuscriptFormat::Txt=>t(UiKey::CoreTxtExportLimitations),
    ManuscriptFormat::Markdown=>t(UiKey::CoreMarkdownExportLimitations),
    ManuscriptFormat::Html=>t(UiKey::CoreHtmlExportLimitations),
}}


#[derive(Debug,Clone,PartialEq,Eq)]
pub(super) struct Origin{epoch:u64,path:PathBuf}
impl Origin{
    pub(super) fn capture(app:&App)->Option<Self>{
        Some(Self{epoch:app.image_project_epoch,path:app.project.as_ref()?.db.path().to_path_buf()})
    }
    fn current(&self,app:&App)->bool{Self::capture(app).as_ref()==Some(self)}
}
#[derive(Debug,Clone)]
pub(super) enum Action{
    Open(ManuscriptFormat,Option<Origin>),
    Scope(u64,ScopeChoice),
    SaveCurrent(u64),
    Continue(u64),
    Cancel(u64),
    Picked(u64,Option<PathBuf>),
}
struct Pending{request:u64,snapshot:PublicationSnapshot}
struct Dialog{
    id:u64,origin:Origin,format:ManuscriptFormat,scopes:Vec<ScopeChoice>,scope:ScopeChoice,
    picking:Option<Pending>,status:String,
    full_scope_labels:HashMap<i64,String>,
    scope_style:ScopePickerStyle,
    failed_path:Option<PathBuf>,
}
struct Success{format:ManuscriptFormat,path:PathBuf,notice:String}
#[derive(Default)]
pub(super) struct State{next:u64,dialog:Option<Dialog>,success:Option<Success>}
impl State{
    pub(super) fn open(&self)->bool{self.dialog.is_some()}
    pub(super) fn request(&self)->Option<u64>{self.dialog.as_ref().map(|d|d.id)}
    pub(super) fn reset(&mut self){self.dialog=None;self.success=None;}
    fn record_success(&mut self,format:ManuscriptFormat,path:PathBuf)->String{
        let notice=format!("{} сохранён: {}",format.label(),display_name(path.file_name().unwrap_or_default()));
        self.success=Some(Success{format,path,notice:notice.clone()});
        notice
    }
    pub(super) fn success_footer(&self,notice:&str,available:impl FnOnce()->f32)->Option<(String,String)>{
        let success=self.success.as_ref().filter(|s|s.notice==notice)?;
        let prefix=f(UiKey::ExportSavedPrefix,&[("p0",display_format(success.format))]);
        let name=display_name(success.path.file_name().unwrap_or_default());
        let visible=compact_success_name(&prefix,&f(UiKey::ExportSavedPrefix,&[("p0",&success.format.extension().to_uppercase())]),&name,available());
        let full=display_name(success.path.as_os_str());
        // The saved path already contains the full basename; don't duplicate
        // a long filename in the hint. A pathological extended path must not make a passive tooltip taller
        // than the viewport. Only that rare path display is abbreviated.
        let mut chars=full.chars();
        let head:String=chars.by_ref().take(1000).collect();
        let headline=f(UiKey::ExportSavedFormat,&[("p0",display_format(success.format))]);
        let hint=if chars.clone().count()>1000{
            let tail:String=chars.rev().take(1000).collect::<Vec<_>>().into_iter().rev().collect();
            f(UiKey::ExportShortPath,&[("headline",&headline),("head",&head),("tail",&tail)])
        }else{f(UiKey::ExportFullPath,&[("headline",&headline),("full",&full)])};
        Some((visible,hint))
    }
    fn next_id(&mut self)->u64{self.next=self.next.wrapping_add(1);self.next}
}
// Display-only: preserve the actual PathBuf for filesystem operations and
// make unusual control characters visible instead of inserting fake lines.
fn display_name(name:&std::ffi::OsStr)->String{
    let mut out=String::new();
    for c in name.to_string_lossy().chars(){
        if c.is_control(){out.extend(c.escape_default());}else{out.push(c);}
    }
    out
}
fn compact_success_name(prefix:&str,short_prefix:&str,name:&str,budget:f32)->String{
    let max_width=budget.min(640.).max(0.);
    let width=|s:&str|board_cards::label_width(s,FONT_UI,false);
    let full=format!("{prefix}{name}");
    if full.chars().count()<=160&&width(&full)<=max_width{return full;}
    let chars:Vec<_>=name.chars().collect();
    // The distinguishing filename ending and extension must remain visible,
    // even if the beginning is one long unbroken word. Use measured space in
    // the actual editor footer, not the width of the whole application.
    let probe=chars[chars.len().saturating_sub(24)..].iter().collect::<String>();
    let prefix=if width(prefix)+width(&probe)+width("…")+24.>max_width{short_prefix}else{prefix};
    let short_full=format!("{prefix}{name}");
    if short_full.chars().count()<=160&&width(&short_full)<=max_width{return short_full;}
    let mut tail_len=32.min(chars.len()/2);
    let available=(max_width-width(prefix)-12.).max(0.);
    let mut tail=chars[chars.len()-tail_len..].iter().collect::<String>();
    while tail_len>1&&width(&tail)>available*0.7{
        tail_len-=1;tail=chars[chars.len()-tail_len..].iter().collect();
    }
    let head=chars[..chars.len()-tail_len].iter().take(96).collect::<String>();
    let room=(available-width(&tail)-width("…")).max(0.);
    let front=board_cards::clipped_label(&head,room,FONT_UI,false);
    format!("{prefix}{}…{tail}",front.strip_suffix('…').unwrap_or(&front))
}
pub(super) fn success_tooltip<'a>(content:impl Into<Element<'a,Message>>,hint:String)->Element<'a,Message>{
    let boxed=|value:String|container(text(value).size(FONT_SMALL).width(Length::Fixed(720.))
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph)).padding(7).style(popup_box_style);
    let body=Stack::new().push(boxed(hint.clone())).push(boxed(hint));
    overlay_guard::Guard::tooltip(tooltip(content,body,tooltip::Position::Top).gap(4)).into()
}
impl App{
    fn manuscript_export_blocked(&self)->bool{
        // Unlike story export, the manuscript may have local editor changes:
        // only its explicit, verified save action can clear that gate.
        self.pending_export.is_some()||self.pending_image_pick.is_some()||self.pending_paste_pick.is_some()||self.dialog_task.is_some()
            ||self.publication.open()||self.vn_export.open()||self.ink.has_pending()||self.ink.mode()
            ||self.creation_draft.is_some()||self.project_creation.is_some()
            ||self.pending_board_delete.is_some()||self.pending_tree_delete.is_some()||self.pending_world_delete.is_some()
            ||self.inline_name_open()||self.board_rename_open()||self.object_rename.is_some()||self.shortcuts_open
            ||self.object_window||self.object_dirty_since.is_some()
            ||self.table_window||self.link_open||self.format_window
            ||self.map_studio.removal_guard.is_some()||self.map_studio.confirm.is_some()||self.board_ux.field_picker.is_some()
            ||self.card_edit.is_some()||self.card_dirty_since.is_some()||self.quick_edit_open()
            ||self.edge_edit.is_some()||self.vars_open||self.dialogue_import_open||self.flow_report.is_some()||self.board_preview.is_some()
            ||self.board_cable_menu.is_some()||self.port_from.is_some()||self.link_from.is_some()||self.world_drag.is_some()
            ||self.drag.is_some()||self.graph_pan_last.is_some()||self.board_band.is_some()
            ||self.map_drag.is_some()||self.map_drawing_mode||self.pending_map_stroke.is_some()
            ||self.drag_page.is_some()||self.drag_link.is_some()||self.drag_split.is_some()||self.float_drag.is_some()
            ||self.shutdown!=ShutdownState::Running
    }
    fn manuscript_snapshot(&self,origin:&Origin,scope:writer_world_core::publication::PublicationScope)->Result<PublicationSnapshot,String>{
        if !origin.current(self){return Err(t(UiKey::ExportProjectChangedReopen).into());}
        if self.publication_dirty(){return Err(t(UiKey::ManuscriptSaveFirst).into());}
        let db=&self.project.as_ref().ok_or(t(UiKey::ExportNoProject))?.db;
        PublicationSnapshot::read(db,scope).map_err(|e|crate::i18n_core_error::core_error_arg(&e).render(self.settings.language))
    }
    pub(super) fn manuscript_export_action(&mut self,action:Action)->Task<Message>{
        match action{
            Action::Open(format,painted)=>{
                if self.menu_open!=Some(Menu::Export){return Task::none();}
                self.menu_open=None;
                if self.manuscript_export.open(){return Task::none();}
                let Some(origin)=painted.filter(|o|o.current(self))else{return Task::none();};
                if self.manuscript_export_blocked(){
                    self.set_notice_label(NoticeKind::General,UiKey::ManuscriptEditInProgress);
                    return Task::none();
                }
                let (scopes,full_scope_labels,scope_style)=super::publication_ui::compact_scope_choices(self.publication_scope_choices(),440.);
                let scope=scopes[0].clone();
                let id=self.manuscript_export.next_id();
                self.manuscript_export.dialog=Some(Dialog{id,origin,format,scopes,scope,picking:None,status:String::new(),full_scope_labels,scope_style,failed_path:None});
                self.ctx=None;self.tab_overflow=None;self.font_grid_open=false;self.float_drag=None;
                self.invalidate_detached_input();self.clear_docked_tree_drag();self.popup_motion=popup_motion::State::default();
                if let Some(motion)=&mut self.tree_motion{motion.resume(Instant::now());}
            }
            Action::Scope(id,scope)=>{
                if let Some(d)=self.manuscript_export.dialog.as_mut().filter(|d|d.id==id&&d.picking.is_none()&&d.scopes.contains(&scope)){
                    d.scope=scope;d.status.clear();d.failed_path=None;
                }
            }
            Action::SaveCurrent(id)=>{
                if !self.manuscript_export.dialog.as_ref().is_some_and(|d|d.id==id&&d.picking.is_none()&&d.origin.current(self))
                    ||self.manuscript_export_blocked(){return Task::none();}
                if self.publication_dirty(){
                    let saved=self.save_project();let display=self.display_notice(&self.status);
                    if let Some(d)=&mut self.manuscript_export.dialog{
                        d.status=if saved&&!self.page_conflict_needed&&!self.page_recovery_needed{t(UiKey::ManuscriptSaved).into()}else{display};
                        d.failed_path=None;
                    }
                }
            }
            Action::Continue(id)=>{
                let Some(d)=self.manuscript_export.dialog.as_ref().filter(|d|d.id==id&&d.picking.is_none())else{return Task::none();};
                if self.manuscript_export_blocked()||!d.origin.current(self){
                    self.manuscript_export.reset();self.set_notice_label(NoticeKind::General,UiKey::ManuscriptExportStateChanged);return Task::none();
                }
                let format=d.format;
                let snapshot=match self.manuscript_snapshot(&d.origin,d.scope.scope){
                    Ok(snapshot)=>snapshot,
                    Err(error)=>{let d=self.manuscript_export.dialog.as_mut().unwrap();d.status=error;d.failed_path=None;return Task::none();}
                };
                let request=self.manuscript_export.next_id();
                let d=self.manuscript_export.dialog.as_mut().unwrap();
                d.picking=Some(Pending{request,snapshot});
                d.status=t(UiKey::ExportPickNewFile).into();d.failed_path=None;
                let locale=self.settings.language;
                let make=move||match format{
                    ManuscriptFormat::Txt=>rfd::AsyncFileDialog::new().set_title(tr(locale,UiKey::ManuscriptTxtTitle)).add_filter(tr(locale,UiKey::ManuscriptTextUtf8),&["txt"]).set_file_name("WorldWriter.txt"),
                    ManuscriptFormat::Markdown=>rfd::AsyncFileDialog::new().set_title(tr(locale,UiKey::ManuscriptMarkdownTitle)).add_filter("Markdown",&["md"]).set_file_name("WorldWriter.md"),
                    ManuscriptFormat::Html=>rfd::AsyncFileDialog::new().set_title(tr(locale,UiKey::ManuscriptHtmlTitle)).add_filter(tr(locale,UiKey::ExportWebPage),&["html"]).set_file_name("WorldWriter.html"),
                };
                return project_creation::pick_save_dialog_with(self.main_window_id,make)
                    .map(move|path|Message::ManuscriptExport(Action::Picked(request,path)));
            }
            Action::Cancel(id)=>{
                if self.manuscript_export.request()==Some(id){self.manuscript_export.reset();self.set_notice_label(NoticeKind::General,UiKey::ManuscriptExportCancelled);}
            }
            Action::Picked(request,path)=>self.finish_manuscript_export_pick(request,path),
        }
        Task::none()
    }
    pub(super) fn finish_manuscript_export_pick(&mut self,request:u64,path:Option<PathBuf>){
        let Some(d)=self.manuscript_export.dialog.as_ref().filter(|d|d.picking.as_ref().is_some_and(|p|p.request==request))else{return;};
        if self.manuscript_export_blocked()||!d.origin.current(self){
            self.manuscript_export.reset();self.set_notice_label(NoticeKind::General,UiKey::ManuscriptExportStateChanged);return;
        }
        let Some(path)=path else{
            let d=self.manuscript_export.dialog.as_mut().unwrap();d.picking=None;d.failed_path=None;d.status=t(UiKey::ExportPickerCancelled).into();return;
        };
        let identity=d.picking.as_ref().unwrap().snapshot.content_identity();
        let same=self.manuscript_snapshot(&d.origin,d.scope.scope).is_ok_and(|s|s.content_identity()==identity);
        if !same{
            let d=self.manuscript_export.dialog.as_mut().unwrap();d.picking=None;d.failed_path=None;d.status=t(UiKey::ManuscriptChangedDuringPicker).into();return;
        }
        let d=self.manuscript_export.dialog.as_mut().unwrap();
        let pending=d.picking.take().unwrap();let format=d.format;
        let bytes=match render_manuscript(&pending.snapshot,format){
            Ok(bytes)=>bytes,Err(error)=>{d.status=crate::i18n_core_error::core_error_arg(&error).render(self.settings.language);d.failed_path=None;return;}
        };
        match write_new_manuscript(path,format,&bytes){
            Ok(path)=>{self.manuscript_export.reset();self.status=self.manuscript_export.record_success(format,path);}
            Err(error)=>{d.status=error.message;d.failed_path=Some(error.path);}
        }
    }
    pub(super) fn manuscript_export_window(&self)->Option<Element<'_,Message>>{
        let d=self.manuscript_export.dialog.as_ref()?;let id=d.id;let dirty=self.publication_dirty();let picking=d.picking.is_some();
        let scope:Element<'_,Message>=if picking{
            ltext(d.scope.label.clone()).size(FONT_UI).width(Length::Fill).into()
        }else{
            pick_list(d.scopes.clone(),Some(d.scope.clone()),move|scope|Message::ManuscriptExport(Action::Scope(id,scope)))
                .width(Length::Fill).text_size(FONT_UI).text_shaping(d.scope_style.shaping).font(d.scope_style.font).style(combo_style).menu_style(combo_menu_style).into()
        };
        let mut body=iced::widget::column![
            row![ltext(f(UiKey::ManuscriptExportTitle,&[("p0",display_format(d.format))])).size(FONT_UI+2.),horizontal_space(),text_btn("×",Message::ManuscriptExport(Action::Cancel(id)))].align_y(iced::Alignment::Center),
            hline(),ltext(t(UiKey::ManuscriptExportScope)).size(FONT_SMALL).color(pal_muted()),scope,
        ].spacing(8);
        let full_label=match d.scope.scope{
            PublicationScope::All=>None,
            PublicationScope::Chapter(id)|PublicationScope::Folder(id)=>d.full_scope_labels.get(&id),
        };
        if let Some(full)=full_label{
            // The compact dropdown keeps its existing one-line geometry.
            // Verify an arbitrarily long selected path before saving without
            // allowing it to cover the action buttons or forcing a wide modal.
            let details=container(ltext(full.clone()).size(FONT_SMALL).width(Length::Fill)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph))
                .padding(iced::Padding{top:0.,right:12.,bottom:0.,left:0.});
            body=body.push(ltext(t(UiKey::ExportFullPathLabel)).size(FONT_SMALL).color(pal_muted()))
                .push(container(scrollable(details).height(Length::Shrink).width(Length::Fill)).max_height(90.));
        }
        body=body.push(ltext(t(UiKey::ManuscriptScopeExplanation)).size(FONT_UI).width(Length::Fill))
            .push(ltext(display_limitations(d.format)).size(FONT_SMALL).color(pal_muted()).width(Length::Fill).wrapping(iced::widget::text::Wrapping::WordOrGlyph));
        if dirty{
            body=body.push(ltext(t(UiKey::ManuscriptSaveFirst)).size(FONT_UI))
                .push(text_btn(t(UiKey::ExportSaveChanges),Message::ManuscriptExport(Action::SaveCurrent(id))));
        }
        if !d.status.is_empty(){
            body=body.push(ltext(clip_chars(&d.status,640)).size(FONT_SMALL).width(Length::Fill).wrapping(iced::widget::text::Wrapping::WordOrGlyph));
        }
        if let Some(path)=&d.failed_path{
            let details=container(ltext(display_name(path.as_os_str())).size(FONT_SMALL).width(Length::Fill)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph))
                .padding(iced::Padding{top:0.,right:12.,bottom:0.,left:0.});
            body=body.push(ltext(t(UiKey::ExportDestinationPath)).size(FONT_SMALL).color(pal_muted()))
                .push(container(scrollable(details).height(Length::Shrink).width(Length::Fill)).max_height(90.));
        }
        let label=if picking{t(UiKey::ExportPickingFile).to_owned()}else{f(UiKey::ManuscriptSaveExtension,&[("p0",d.format.extension())])};
        body=body.push(row![horizontal_space(),text_btn(t(UiKey::ExportCancel),Message::ManuscriptExport(Action::Cancel(id))),
            button(ltext(label).size(FONT_UI)).padding([6.,12.]).style(ui_btn_style(!picking&&!dirty))
                .on_press_maybe((!picking&&!dirty).then_some(Message::ManuscriptExport(Action::Continue(id))))
        ].spacing(8).align_y(iced::Alignment::Center));
        Some(container(container(body).padding(14).width(Length::Fixed(560.)).style(popup_box_style))
            .width(Length::Fill).height(Length::Fill).center_x(Length::Fill).center_y(Length::Fill).into())
    }
}
struct WriteFailure{path:PathBuf,message:String}
impl WriteFailure{
    fn new(path:&std::path::Path,message:impl Into<String>)->Self{Self{path:path.to_path_buf(),message:message.into()}}
    fn io(path:&std::path::Path,error:std::io::Error)->Self{
        use std::io::ErrorKind::*;
        // Report the requested destination instead of tempfile's private
        // intermediate name. The OS kind remains the source of the diagnosis.
        let reason=match error.kind(){
            AlreadyExists=>t(UiKey::ExportFileExists),
            NotFound=>t(UiKey::ExportDestinationMissing),
            NotADirectory=>t(UiKey::ExportPathNotFolder),
            IsADirectory=>t(UiKey::ExportFolderNameExists),
            PermissionDenied|ReadOnlyFilesystem=>t(UiKey::ExportNoWriteAccess),
            InvalidFilename=>t(UiKey::ExportInvalidPathLong),
            InvalidInput=>t(UiKey::ExportInvalidNamePath),
            StorageFull|QuotaExceeded|FileTooLarge=>t(UiKey::ExportDiskFull),
            _=>t(UiKey::ExportWriteFailed),
        };
        let message=if let Some(code)=error.raw_os_error(){f(UiKey::ExportOsError,&[("reason",reason),("code",&code.to_string())])}else{reason.to_owned()};
        Self::new(path,message)
    }
}
fn write_new_manuscript(mut path:PathBuf,format:ManuscriptFormat,bytes:&[u8])->Result<PathBuf,WriteFailure>{
    use std::io::Write;
    if !path.is_absolute()||path.file_name().is_none(){return Err(WriteFailure::new(&path,t(UiKey::ExportAbsolutePath)));}
    if path.extension().is_none(){path.set_extension(format.extension());}
    if !path.extension().is_some_and(|ext|ext.eq_ignore_ascii_case(format.extension())){
        return Err(WriteFailure::new(&path,f(UiKey::ExportRequiredExtension,&[("p0",format.extension())])));
    }
    match path.symlink_metadata(){
        Ok(metadata)=>return Err(WriteFailure::new(&path,if metadata.is_dir(){
            t(UiKey::ExportFolderNameExists)
        }else{t(UiKey::ExportFileExists)})),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
        Err(e)=>return Err(WriteFailure::io(&path,e)),
    }
    let parent=path.parent().ok_or_else(||WriteFailure::new(&path,t(UiKey::ExportInvalidPath)))?;
    let mut temp=tempfile::NamedTempFile::new_in(parent).map_err(|e|WriteFailure::io(&path,e))?;
    temp.as_file_mut().write_all(bytes).map_err(|e|WriteFailure::io(&path,e))?;
    temp.as_file_mut().flush().map_err(|e|WriteFailure::io(&path,e))?;
    temp.as_file_mut().sync_all().map_err(|e|WriteFailure::io(&path,e))?;
    temp.persist_noclobber(&path).map_err(|e|WriteFailure::io(&path,e.error))?;
    Ok(path)
}

#[cfg(test)]
mod tests{
    use super::*;
    use iced::{Size,Rectangle,advanced::{layout,renderer,widget::Tree,Layout,Shell}};
    use iced_tiny_skia::graphics::text::Text as RenderedText;
    use writer_world_core::publication::PublicationScope;
    const SIZE:Size=Size::new(1500.,800.);
    fn send(app:&mut App,m:Message){let _=app.update(m);}
    fn software()->Renderer{Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(FONT_UI)))}
    fn capture(app:&App,tree:&mut Tree,stage:Option<&str>)->Vec<(String,Rectangle)>{
        capture_cursor(app,tree,stage,mouse::Cursor::Unavailable)
    }
    fn capture_cursor(app:&App,tree:&mut Tree,stage:Option<&str>,cursor:mouse::Cursor)->Vec<(String,Rectangle)>{
        use iced::advanced::Renderer as _;
        let mut view=app.main_view();tree.diff(view.as_widget());let mut r=software();
        let n=view.as_widget().layout(tree,&r,&layout::Limits::new(SIZE,SIZE));let viewport=Rectangle::with_size(SIZE);
        let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
        view.as_widget().draw(tree,&mut r,&theme,&style,Layout::new(&n),cursor,&viewport);
        if let Some(mut overlay)=view.as_widget_mut().overlay(tree,Layout::new(&n),&r,iced::Vector::ZERO){
            let on=overlay.layout(&r,SIZE);let l=Layout::new(&on);
            r.with_layer(l.bounds(),|r|overlay.draw(r,&theme,&style,l,cursor));
        }
        let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
        for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
            let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("
")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
            // Iced's cached menu text has an infinite width and may report
            // the entire scrolled viewport as its text bounds. For native
            // menu rows use the actual centered text anchor and one line,
            // not the midpoint of the inflated visible rectangle (which
            // would click a different painted row in a long list).
            let bounds=match t{
                RenderedText::Cached{content,bounds,clip_bounds,size,vertical_alignment,..}
                    if *vertical_alignment==iced::alignment::Vertical::Center
                    && app.manuscript_export.dialog.as_ref().is_some_and(|d|d.scopes.iter().any(|c|c.label==*content))=>{
                        Rectangle{x:bounds.x,y:bounds.y-size.0/2.,width:board_cards::label_width(content,size.0,false),height:size.0}.intersection(clip_bounds)
                    }
                _=>t.visible_bounds(),
            };
            if let(Some(name),Some(bounds))=(name,bounds){if let Some(clipped)=(bounds*item.transformation()).intersection(&layer.bounds){if clipped.width>1.&&clipped.height>1.{labels.push((name,clipped));}}}
        }}}
        if let(Some(stage),Some(dir))=(stage,std::env::var_os("WW_MANUSCRIPT_FRAMES")){
            let mut pix=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();
            let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);
            skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
            pix.save_png(PathBuf::from(dir).join(format!("{stage}.png"))).unwrap();
        }labels
    }
    fn event(app:&App,tree:&mut Tree,at:Point,event:mouse::Event)->Vec<Message>{
        let mut view=app.main_view();tree.diff(view.as_widget());let r=software();let n=view.as_widget().layout(tree,&r,&layout::Limits::new(SIZE,SIZE));
        let mut out=Vec::new();let mut shell=Shell::new(&mut out);let mut cb=iced::advanced::clipboard::Null;
        let ev=Event::Mouse(event);
        let status=if let Some(mut o)=view.as_widget_mut().overlay(tree,Layout::new(&n),&r,iced::Vector::ZERO){
            let on=o.layout(&r,SIZE);o.on_event(ev.clone(),Layout::new(&on),mouse::Cursor::Available(at),&r,&mut cb,&mut shell)
        }else{event::Status::Ignored};
        if status==event::Status::Ignored{
            view.as_widget_mut().on_event(tree,ev,Layout::new(&n),mouse::Cursor::Available(at),&r,&mut cb,&mut shell,&Rectangle::with_size(SIZE));
        }
        drop(shell);out
    }
    fn press(app:&App,tree:&mut Tree,at:Point)->Vec<Message>{
        let mut out=Vec::new();
        for ev in [mouse::Event::CursorMoved{position:at},mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{out.extend(event(app,tree,at,ev));}
        out
    }
    fn label(app:&App,tree:&mut Tree,name:&str)->Rectangle{
        let labels=capture(app,tree,None);
        labels.iter().rev().find(|(s,r)|s==name&&r.x>450.&&r.x<1060.&&r.y>100.&&r.y<720.)
            .unwrap_or_else(||panic!("actual label {name:?} not found: {labels:?}")).1
    }
    fn click_label(app:&mut App,tree:&mut Tree,name:&str,expect:impl Fn(&Message)->bool)->Message{
        let at=label(app,tree,name).center();let messages=press(app,tree,at);
        let observed=format!("{messages:?}");let m=messages.into_iter().find(|m|expect(m)).unwrap_or_else(||panic!("native click {name:?} at {at:?} emitted {observed} instead"));eprintln!("actual {name}: {m:?}");m
    }
    fn menu(app:&mut App,tree:&mut Tree,format:ManuscriptFormat){
        use crate::toolbar_dropdown::tests::locate;
        let(_,m)=locate(app,tree,SIZE,false,|r|r.y<34.&&r.x>SIZE.width-220.&&r.height>12.,|m|matches!(m,Message::ToggleMenu(Menu::Export)));send(app,m);
        let(_,m)=locate(app,tree,SIZE,true,|r|r.height>10.&&r.width>20.,|m|matches!(m,Message::ManuscriptExport(Action::Open(f,_))if *f==format));send(app,m);
        assert!(app.manuscript_export.open(),"actual menu failed: {}",app.status);assert!(!app.popup_motion.active());
    }
    fn choose_scope(app:&mut App,tree:&mut Tree,scope:PublicationScope){
        let dlg=app.manuscript_export.dialog.as_ref().unwrap();
        let desired=dlg.scopes.iter().find(|c|c.scope==scope).unwrap().label.clone();
        let selected=dlg.scope.label.clone();
        if desired==selected{return;}
        let at=label(app,tree,&selected).center();
        let msgs=press(app,tree,at);for m in msgs{send(app,m);}
        let m=click_label(app,tree,&desired,|m|matches!(m,Message::ManuscriptExport(Action::Scope(_,c))if c.scope==scope));send(app,m);
        assert_eq!(app.manuscript_export.dialog.as_ref().unwrap().scope.scope,scope);
    }
    fn pick(app:&mut App,tree:&mut Tree,format:ManuscriptFormat)->u64{
        let m=click_label(app,tree,&format!("Сохранить .{}…",format.extension()),|m|matches!(m,Message::ManuscriptExport(Action::Continue(_))));
        // The actual OS dialog is represented by its native-picker Task;
        // inject only the file callback, without opening a desktop window.
        let _native=app.update(m);
        app.manuscript_export.dialog.as_ref().unwrap().picking.as_ref().unwrap().request
    }
    fn file_callback(app:&mut App,request:u64,path:Option<PathBuf>){send(app,Message::ManuscriptExport(Action::Picked(request,path)));}
    fn open(path:&PathBuf)->App{
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());
        app.show_pages=true;app.show_world=true;send(&mut app,Message::WindowResized(win,SIZE.width,SIZE.height));app
    }
    #[test]
    fn actual_manuscript_exports_menu_scopes_save_gate_no_clobber_and_stale_picker(){
        let td=tempfile::tempdir().unwrap();let path=td.path().join("Рукопись.nw");let db=ProjectDatabase::open(&path).unwrap();
        let first=db.create_page("Первая глава",PageKind::Page,None).unwrap();
        let folder=db.create_page("Архив",PageKind::Folder,None).unwrap();
        let nested=db.create_page("Вторая глава",PageKind::Page,Some(folder)).unwrap();
        let child=db.create_page("Внутри",PageKind::Folder,Some(folder)).unwrap();
        let third=db.create_page("Третья глава",PageKind::Page,Some(child)).unwrap();
        let last=db.create_page("Последняя глава",PageKind::Page,None).unwrap();
        let empty_folder=db.create_page("Пустая папка",PageKind::Folder,None).unwrap();
        for(id,body)in [
            (first,"<h2>Вступление</h2><p>Первый уникальный текст &amp; &lt;знак&gt;.</p><ul><li>Первый пункт</li><li>Второй пункт</li></ul>"),
            (nested,"<h3>Глава архива</h3><p>Второй уникальный текст *[символ]*</p><table><tr><td>Ячейка А</td><td>Ячейка Б</td></tr></table>"),
            (third,"<p>Третий уникальный текст</p><p><img src=\"writerworld-image://1\" width=\"32\" height=\"32\">После изображения</p>"),
            (last,"<p>Последний уникальный текст</p>"),
        ]{db.update_page(id,&PagePatch{content:Some(body.into()),..Default::default()}).unwrap();}
        let board_space=db.create_space_file_verified(None).unwrap();let board=db.get_page(board_space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse::<i64>().unwrap();
        db.update_page(board_space,&PagePatch{title:Some("Секретные доска и карточка".into()),..Default::default()}).unwrap();
        db.create_board_card(board,"Секретная карточка","scene",60.,60.).unwrap();
        let(map_file,_)=db.create_map_file_verified(None,Some(MapData::default().to_value())).unwrap();
        db.update_page(map_file,&PagePatch{title:Some("Секретная карта".into()),..Default::default()}).unwrap();
        let original_cards=db.list_board_cards(board).unwrap();let original_map=db.get_page(map_file).unwrap().unwrap();
        let original_first=db.get_page(first).unwrap().unwrap();let original_nested=db.get_page(nested).unwrap().unwrap();
        let other_path=td.path().join("Другой.nw");let other=ProjectDatabase::open(&other_path).unwrap();other.create_page("Чужая глава",PageKind::Page,None).unwrap();
        crate::settings::with_test_file(td.path().join("settings.json"),||{
            let mut app=open(&path);send(&mut app,Message::TreeSelect(first));assert_eq!(app.project.as_ref().unwrap().page_id,first);
            let mut tree=Tree::empty();app.settings.dark=true;set_dark_mode(true);
            // Set up a real pending manuscript edit; the export must not save
            // it until the separate explicit Save button is clicked.
            app.editor.insert_text("Новое авторское слово ");app.note_editor_edit(Instant::now());
            menu(&mut app,&mut tree,ManuscriptFormat::Txt);capture(&app,&mut tree,Some("txt-dirty-dark"));
            assert_eq!(db.get_page(first).unwrap().unwrap(),original_first);
            let scopes=&app.manuscript_export.dialog.as_ref().unwrap().scopes;
            assert!(scopes.iter().any(|s|s.scope==PublicationScope::All));
            assert!(scopes.iter().any(|s|s.scope==PublicationScope::Chapter(first)));assert!(scopes.iter().any(|s|s.scope==PublicationScope::Folder(folder)));
            assert!(!scopes.iter().any(|s|matches!(s.scope,PublicationScope::Chapter(id)if id==board_space||id==map_file)));
            let save_button=label(&app,&mut tree,"Сохранить .txt…").center();
            assert!(!press(&app,&mut tree,save_button).iter().any(|m|matches!(m,Message::ManuscriptExport(Action::Continue(_)))));
            let m=click_label(&mut app,&mut tree,"Сохранить изменения",|m|matches!(m,Message::ManuscriptExport(Action::SaveCurrent(_))));send(&mut app,m);
            assert!(!app.publication_dirty());assert!(db.get_page(first).unwrap().unwrap().content.contains("Новое авторское слово"));
            choose_scope(&mut app,&mut tree,PublicationScope::Chapter(first));capture(&app,&mut tree,Some("txt-chapter-dark"));
            let count=app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();
            let after_explicit_save=db.list_pages().unwrap();
            let req1=pick(&mut app,&mut tree,ManuscriptFormat::Txt);file_callback(&mut app,req1,None);assert!(app.manuscript_export.open());
            let req2=pick(&mut app,&mut tree,ManuscriptFormat::Txt);assert_ne!(req1,req2);
            let late=td.path().join("старый.txt");file_callback(&mut app,req1,Some(late.clone()));assert!(!late.exists());
            let existing=td.path().join("существует.txt");std::fs::write(&existing,b"keep").unwrap();file_callback(&mut app,req2,Some(existing.clone()));assert_eq!(std::fs::read(&existing).unwrap(),b"keep");
            let req3=pick(&mut app,&mut tree,ManuscriptFormat::Txt);let wrong=td.path().join("неправильный.json");file_callback(&mut app,req3,Some(wrong.clone()));assert!(!wrong.exists());
            let dir=td.path().join("каталог.txt");std::fs::create_dir(&dir).unwrap();
            let req4=pick(&mut app,&mut tree,ManuscriptFormat::Txt);file_callback(&mut app,req4,Some(dir.clone()));assert!(dir.is_dir());
            #[cfg(unix)]{
                let link=td.path().join("ссылка.txt");std::os::unix::fs::symlink(&existing,&link).unwrap();
                let req=pick(&mut app,&mut tree,ManuscriptFormat::Txt);file_callback(&mut app,req,Some(link.clone()));
                assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());assert_eq!(std::fs::read(&existing).unwrap(),b"keep");
            }
            let req5=pick(&mut app,&mut tree,ManuscriptFormat::Txt);let txt=td.path().join("глава.txt");file_callback(&mut app,req5,Some(txt.clone()));assert!(!app.manuscript_export.open());
            let exported=std::fs::read(&txt).unwrap();let expected=render_manuscript(&PublicationSnapshot::read(&db,PublicationScope::Chapter(first)).unwrap(),ManuscriptFormat::Txt).unwrap();assert_eq!(exported,expected);
            let text=String::from_utf8(exported).unwrap();assert!(text.contains("Новое авторское слово")&&text.contains("Первый уникальный текст")&&text.contains("Первый пункт")&&!text.contains("Второй уникальный текст"));
            assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),count);
            // Markdown exports the selected folder including nested chapters,
            // not the current editor tab or unrelated top-level page.
            app.settings.dark=false;set_dark_mode(false);
            menu(&mut app,&mut tree,ManuscriptFormat::Markdown);choose_scope(&mut app,&mut tree,PublicationScope::Folder(folder));
            capture(&app,&mut tree,Some("md-folder-light"));
            let req=pick(&mut app,&mut tree,ManuscriptFormat::Markdown);let md=td.path().join("Архив.md");file_callback(&mut app,req,Some(md.clone()));
            let text=std::fs::read_to_string(&md).unwrap();assert!(text.contains("Вторая глава")&&text.contains("Третья глава")&&text.contains("Ячейка А")&&text.contains("Изображение")&&!text.contains("Первый уникальный текст")&&!text.contains("Последний уникальный текст"));
            assert_eq!(std::fs::read(&md).unwrap(),render_manuscript(&PublicationSnapshot::read(&db,PublicationScope::Folder(folder)).unwrap(),ManuscriptFormat::Markdown).unwrap());
            // HTML all, no extension supplied, native Save callback appends it.
            menu(&mut app,&mut tree,ManuscriptFormat::Html);capture(&app,&mut tree,Some("html-all-light"));
            let req=pick(&mut app,&mut tree,ManuscriptFormat::Html);let without=td.path().join("Рукопись целиком");file_callback(&mut app,req,Some(without.clone()));assert!(!without.exists());
            let html=without.with_extension("html");let text=std::fs::read_to_string(&html).unwrap();
            assert!(text.contains("<html")&&text.contains("Первый уникальный текст")&&text.contains("Второй уникальный текст")&&text.contains("Третий уникальный текст")&&text.contains("Последний уникальный текст"));
            assert!(!text.contains("Секретная карта")&&!text.contains("Секретная карточка")&&!text.contains("ww:")&&!text.contains("writerworld-image://"));
            assert_eq!(std::fs::read(&html).unwrap(),render_manuscript(&PublicationSnapshot::read(&db,PublicationScope::All).unwrap(),ManuscriptFormat::Html).unwrap());
            assert_eq!(db.list_pages().unwrap(),after_explicit_save);
            assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),count);
            // Empty folder is a valid scope choice, but must report that no
            // chapters exist instead of emitting an empty export file.
            menu(&mut app,&mut tree,ManuscriptFormat::Txt);choose_scope(&mut app,&mut tree,PublicationScope::Folder(empty_folder));
            let m=click_label(&mut app,&mut tree,"Сохранить .txt…",|m|matches!(m,Message::ManuscriptExport(Action::Continue(_))));send(&mut app,m);
            let d=app.manuscript_export.dialog.as_ref().unwrap();assert!(d.picking.is_none()&&d.status.contains("нет текстовых глав"));
            capture(&app,&mut tree,Some("empty-folder-light"));
            let m=click_label(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::ManuscriptExport(Action::Cancel(_))));send(&mut app,m);
            // External mutation while a native destination chooser is open
            // invalidates its immutable snapshot, no write or implicit save.
            menu(&mut app,&mut tree,ManuscriptFormat::Txt);let req=pick(&mut app,&mut tree,ManuscriptFormat::Txt);
            db.update_page(nested,&PagePatch{content:Some("<p>Внешнее изменение</p>".into()),..Default::default()}).unwrap();
            let stale=td.path().join("устаревший.txt");file_callback(&mut app,req,Some(stale.clone()));assert!(!stale.exists());assert!(app.manuscript_export.dialog.as_ref().unwrap().status.contains("изменилась"));
            let cancel=click_label(&mut app,&mut tree,"Отмена",|m|matches!(m,Message::ManuscriptExport(Action::Cancel(_))));send(&mut app,cancel);assert!(!app.manuscript_export.open());
            db.update_page(nested,&PagePatch{content:Some(original_nested.content.clone()),..Default::default()}).unwrap();
            // Cancel/reopen/project change never satisfies the old file
            // callback even when it arrives after another project is active.
            menu(&mut app,&mut tree,ManuscriptFormat::Html);let req=pick(&mut app,&mut tree,ManuscriptFormat::Html);
            app.settings.recent.push(other_path.to_string_lossy().to_string());
            send(&mut app,Message::OpenRecent(other_path.clone()));assert!(!app.manuscript_export.open(),"project switch status: {}",app.status);assert_eq!(app.project.as_ref().unwrap().db.path(),other_path);
            let stale=td.path().join("чужой.html");file_callback(&mut app,req,Some(stale.clone()));assert!(!stale.exists());
            assert_eq!(db.list_board_cards(board).unwrap(),original_cards);assert_eq!(db.get_page(map_file).unwrap().unwrap(),original_map);
            assert_eq!(db.get_page(nested).unwrap().unwrap().content,original_nested.content);
            let reopened=ProjectDatabase::open(&path).unwrap();assert!(reopened.get_page(first).unwrap().unwrap().content.contains("Новое авторское слово"));
        });
    }
    #[test]
    fn actual_audit42_manuscript_mixed_cjk_scopes_have_readable_native_glyphs_and_exact_output(){
        use crate::i18n::Locale;
        let td=tempfile::tempdir().unwrap();
        let path=td.path().join("CJK-scope.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let current=db.create_page("Current chapter · 原稿",PageKind::Page,None).unwrap();
        let root=db.create_page(&format!("{} 共同根", "非常に長い共通のフォルダ名 ".repeat(20)),PageKind::Folder,None).unwrap();
        let north=db.create_page("北部地区",PageKind::Folder,Some(root)).unwrap();
        let south=db.create_page("南部地区",PageKind::Folder,Some(root)).unwrap();
        let a=db.create_page("資料庫",PageKind::Folder,Some(north)).unwrap();
        let b=db.create_page("資料庫",PageKind::Folder,Some(south)).unwrap();
        let d1=db.create_page("同じ資料",PageKind::Folder,None).unwrap();
        let d2=db.create_page("同じ資料",PageKind::Folder,None).unwrap();
        let latin=db.create_page(&"Long ordinary Latin folder title ".repeat(12),PageKind::Folder,None).unwrap();
        for (f,marker) in [(a,"NORTH_UNIQUE_ZZ"),(b,"SOUTH_UNIQUE_ZZ"),(d1,"DUPLICATE_ONE_ZZ"),(d2,"DUPLICATE_TWO_ZZ"),(latin,"LATIN_UNIQUE_ZZ")]{
            let page=db.create_page("Часть",PageKind::Page,Some(f)).unwrap();
            db.update_page(page,&PagePatch{content:Some(format!("<p>{marker}</p>")),..Default::default()}).unwrap();
        }
        let original=db.list_pages().unwrap();
        crate::settings::with_test_file(td.path().join("settings.json"),||{
            let mut app=open(&path);send(&mut app,Message::TreeSelect(current));
            let changes=app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();
            let mut tree=Tree::empty();let mut issues=Vec::new();
            for (locale,dark,target,format) in [
                (Locale::Ru,true,a,ManuscriptFormat::Txt),
                (Locale::En,false,b,ManuscriptFormat::Markdown),
                (Locale::ZhHans,true,d1,ManuscriptFormat::Html),
                (Locale::Ja,false,d2,ManuscriptFormat::Txt),
                (Locale::Es,true,latin,ManuscriptFormat::Markdown),
            ]{
                app.settings.language=locale;app.settings.dark=dark;set_dark_mode(dark);
                menu(&mut app,&mut tree,format);
                let d=app.manuscript_export.dialog.as_ref().unwrap();
                let wanted=d.scopes.iter().filter(|c|matches!(c.scope,PublicationScope::Folder(id)if [a,b,d1,d2,latin].contains(&id))||c.scope==PublicationScope::Chapter(current)).map(|c|c.label.clone()).collect::<Vec<_>>();
                assert_eq!(wanted.len(),6);
                for (id,context) in [(a,"北部地区"),(b,"南部地区"),(d1,"同じ資料"),(d2,"同じ資料")]{
                    let c=d.scopes.iter().find(|c|c.scope==PublicationScope::Folder(id)).unwrap();
                    assert!(c.label.contains(context)&&c.label.ends_with(&format!("#{id}")),"distinguishing context: {}",c.label);
                }
                let selected=d.scope.label.clone();let at=label(&app,&mut tree,&selected).center();
                for m in press(&app,&mut tree,at){send(&mut app,m);}
                let tag=format!("txt-{}-{}",locale.code(),if dark{"dark"}else{"light"});
                issues.extend(crate::publication_ui::audit42_scope_paint(&app,&mut tree,SIZE,&wanted,true,&format!("{tag}-open")));
                let desired=app.manuscript_export.dialog.as_ref().unwrap().scopes.iter().find(|s|s.scope==PublicationScope::Folder(target)).unwrap().label.clone();
                let chosen=click_label(&mut app,&mut tree,&desired,|m|matches!(m,Message::ManuscriptExport(Action::Scope(_,c))if c.scope==PublicationScope::Folder(target)));
                send(&mut app,chosen);
                assert_eq!(app.manuscript_export.dialog.as_ref().unwrap().scope.scope,PublicationScope::Folder(target));
                issues.extend(crate::publication_ui::audit42_scope_paint(&app,&mut tree,SIZE,&[desired],false,&format!("{tag}-closed")));
                let save=crate::i18n_catalog::format(locale,UiKey::ManuscriptSaveExtension,&[("p0",format.extension())]).unwrap();
                let m=click_label(&mut app,&mut tree,&save,|m|matches!(m,Message::ManuscriptExport(Action::Continue(_))));
                let _native=app.update(m);
                let request=app.manuscript_export.dialog.as_ref().unwrap().picking.as_ref().unwrap().request;
                let output=td.path().join(format!("{tag}.{}",format.extension()));
                file_callback(&mut app,request,Some(output.clone()));
                assert!(!app.manuscript_export.open());
                let expected=render_manuscript(&PublicationSnapshot::read(&db,PublicationScope::Folder(target)).unwrap(),format).unwrap();
                assert_eq!(std::fs::read(&output).unwrap(),expected);
                assert_eq!(ProjectDatabase::open(&path).unwrap().list_pages().unwrap(),original);
                assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),changes);
            }
            assert!(issues.is_empty(),"actual scope rendering defects: {issues:#?}");
        });
    }

    #[test]
    fn actual_manuscript_scope_long_paths_have_readable_distinguishing_context(){
        let td=tempfile::tempdir().unwrap();
        let path=td.path().join("Много папок.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let current=db.create_page("Текущая глава",PageKind::Page,None).unwrap();
        let root=db.create_page(&format!("{}Общий корень", "Очень длинное название ".repeat(20)),PageKind::Folder,None).unwrap();
        let a=db.create_page("СЕВЕРНЫЙ ОТДЕЛ",PageKind::Folder,Some(root)).unwrap();
        let b=db.create_page("ЮЖНЫЙ ОТДЕЛ",PageKind::Folder,Some(root)).unwrap();
        let f1=db.create_page("Архив",PageKind::Folder,Some(a)).unwrap();
        let f2=db.create_page("Архив",PageKind::Folder,Some(b)).unwrap();
        let n1=db.create_page("Рассказ",PageKind::Page,Some(f1)).unwrap();
        let n2=db.create_page("Рассказ",PageKind::Page,Some(f2)).unwrap();
        for (page,body) in [(current,"Текущий текст"),(n1,"Уникальный северный текст"),(n2,"Уникальный южный текст")] {
            db.update_page(page,&PagePatch{content:Some(format!("<p>{body}</p>")),..Default::default()}).unwrap();
        }
        let original=db.list_pages().unwrap();
        crate::settings::with_test_file(td.path().join("settings.json"),||{
            let mut app=open(&path);
            send(&mut app,Message::TreeSelect(current));
            let changes=app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();
            let mut tree=Tree::empty();
            for (dark,target,format,tag) in [(true,f1,ManuscriptFormat::Txt,"dark"),(false,f2,ManuscriptFormat::Markdown,"light")]{
                app.settings.dark=dark;set_dark_mode(dark);
                menu(&mut app,&mut tree,format);
                let selected=app.manuscript_export.dialog.as_ref().unwrap().scope.label.clone();
                let at=label(&app,&mut tree,&selected).center();
                for m in press(&app,&mut tree,at){send(&mut app,m);}
                let labels=capture(&app,&mut tree,Some(&format!("scope-context-{tag}")));
                for id in [f1,f2]{
                    let c=app.manuscript_export.dialog.as_ref().unwrap().scopes.iter().find(|c|c.scope==PublicationScope::Folder(id)).unwrap();
                    eprintln!("scope {id}: {:?}; real rendered: {:?}",c.label,labels.iter().filter(|(s,_)|s==&c.label).collect::<Vec<_>>());
                    assert!(labels.iter().any(|(s,_)|s==&c.label),"scope is absent from actual dropdown");
                    assert!(c.label.contains(if id==f1{"СЕВЕРНЫЙ"}else{"ЮЖНЫЙ"}),"scope hides distinguishing parent in long path: {}",c.label);
                    assert!(c.label.ends_with(&format!("#{}",id)));
                    assert!(board_cards::label_width(&c.label,FONT_UI,false)<=440.);
                }
                let desired=app.manuscript_export.dialog.as_ref().unwrap().scopes.iter().find(|s|s.scope==PublicationScope::Folder(target)).unwrap().label.clone();
                let chosen=click_label(&mut app,&mut tree,&desired,|m|matches!(m,Message::ManuscriptExport(Action::Scope(_,c))if c.scope==PublicationScope::Folder(target)));
                send(&mut app,chosen);
                let d=app.manuscript_export.dialog.as_ref().unwrap();
                assert_eq!(d.scope.scope,PublicationScope::Folder(target));
                let full=&d.full_scope_labels[&target];
                assert!(full.starts_with("Папка: Очень длинное название")&&full.ends_with(if target==f1{"СЕВЕРНЫЙ ОТДЕЛ / Архив"}else{"ЮЖНЫЙ ОТДЕЛ / Архив"}));
                let full=full.clone();
                let shown=capture(&app,&mut tree,Some(&format!("scope-selected-{tag}")));
                assert!(shown.iter().any(|(s,_)|s=="Полный путь"));
                let full_bounds=shown.iter().find(|(s,_)|s.replace('\n'," ")==full).expect("full original breadcrumb rendered").1;
                eprintln!("full preview viewport {full_bounds:?}");
                assert!(full_bounds.height<=92.,"full preview exceeds height budget");
                let save=label(&app,&mut tree,&format!("Сохранить .{}…",format.extension()));
                assert!(save.y>full_bounds.y+full_bounds.height,"preview overlaps Save");
                // Scroll the bounded full path itself and verify Save still reachable.
                for m in event(&app,&mut tree,full_bounds.center(),mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:-300.}}){send(&mut app,m);}
                capture(&app,&mut tree,Some(&format!("scope-full-scroll-{tag}")));
                let request=pick(&mut app,&mut tree,format);
                let output=td.path().join(format!("scope-{tag}.{}",format.extension()));
                file_callback(&mut app,request,Some(output.clone()));
                assert!(!app.manuscript_export.open());
                let bytes=std::fs::read(&output).unwrap();
                assert_eq!(bytes,render_manuscript(&PublicationSnapshot::read(&db,PublicationScope::Folder(target)).unwrap(),format).unwrap());
                let text=String::from_utf8(bytes).unwrap();
                assert!(text.contains(if target==f1{"Уникальный северный текст"}else{"Уникальный южный текст"}));
                assert!(!text.contains(if target==f1{"Уникальный южный текст"}else{"Уникальный северный текст"}));
                assert_eq!(db.list_pages().unwrap(),original);
                assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),changes);
            }
        });
    }

    #[test]
    fn actual_manuscript_scope_many_options_scroll_to_duplicate_exact_id_and_cancel(){
        let td=tempfile::tempdir().unwrap();
        let path=td.path().join("Большая рукопись.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let long_title=format!("{}Последняя глава", "Очень длинная глава ".repeat(24));
        let current=db.create_page(&long_title,PageKind::Page,None).unwrap();
        db.update_page(current,&PagePatch{content:Some("<p>Только текущая глава</p>".into()),..Default::default()}).unwrap();
        for i in 0..44{db.create_page(&format!("Папка {i:02}"),PageKind::Folder,None).unwrap();}
        let a=db.create_page("Дубликат",PageKind::Folder,None).unwrap();
        let b=db.create_page("Дубликат",PageKind::Folder,None).unwrap();
        let empty=db.create_page("Последняя пустая папка",PageKind::Folder,None).unwrap();
        for (f,body) in [(a,"Первый уникальный дубликат"),(b,"Второй уникальный дубликат")]{
            let page=db.create_page("Глава",PageKind::Page,Some(f)).unwrap();
            db.update_page(page,&PagePatch{content:Some(format!("<p>{body}</p>")),..Default::default()}).unwrap();
        }
        let original=db.list_pages().unwrap();
        crate::settings::with_test_file(td.path().join("settings.json"),||{
            let mut app=open(&path);send(&mut app,Message::TreeSelect(current));
            let changes=app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();
            let mut tree=Tree::empty();
            for (dark,target,tag) in [(true,a,"dark"),(false,b,"light")]{
                app.settings.dark=dark;set_dark_mode(dark);menu(&mut app,&mut tree,ManuscriptFormat::Html);
                let at=label(&app,&mut tree,"Весь проект").center();
                for m in press(&app,&mut tree,at){send(&mut app,m);}
                let d=app.manuscript_export.dialog.as_ref().unwrap();
                assert_eq!(d.scopes.len(),49);
                let chapter_label=d.scopes.iter().find(|c|c.scope==PublicationScope::Chapter(current)).unwrap().label.clone();
                assert!(chapter_label.starts_with("Текущая глава:")&&chapter_label.ends_with(&format!("#{current}")));
                let desired=d.scopes.iter().find(|c|c.scope==PublicationScope::Folder(target)).unwrap().label.clone();
                assert_eq!(desired,format!("Папка: Дубликат · #{target}"));
                let labels=capture(&app,&mut tree,Some(&format!("many-top-{tag}")));
                assert!(!labels.iter().any(|(s,_)|s==&desired),"expected target initially outside viewport");
                // Native Iced overlay geometry is bounded by the real viewport;
                // wheel scroll until the target is painted. Find a visible row
                // inside the dropdown, not an arbitrary screen coordinate.
                for _ in 0..12{
                    let visible=capture(&app,&mut tree,None);
                    if visible.iter().any(|(s,r)|s==&desired&&r.y>=20.&&r.y+r.height<=790.){break;}
                    let at=visible.iter().rev().find(|(s,r)|s.starts_with("Папка: Папка ")&&r.y>20.&&r.y+r.height<790.).expect("visible scrollable scope row").1.center();
                    for m in event(&app,&mut tree,at,mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:-230.}}){send(&mut app,m);}
                }
                let shown=capture(&app,&mut tree,Some(&format!("many-bottom-{tag}")));
                for id in [a,b]{assert!(shown.iter().any(|(s,_)|s==&format!("Папка: Дубликат · #{id}")));}
                let at=shown.iter().rev().find(|(s,_)|s==&desired).expect("scrolled target visible").1.center();
                let m=press(&app,&mut tree,at).into_iter().find(|m|matches!(m,Message::ManuscriptExport(Action::Scope(_,c))if c.scope==PublicationScope::Folder(target))).expect("real click exact duplicate ID");
                send(&mut app,m);assert_eq!(app.manuscript_export.dialog.as_ref().unwrap().scope.scope,PublicationScope::Folder(target));
                let stale=pick(&mut app,&mut tree,ManuscriptFormat::Html);
                file_callback(&mut app,stale,None);
                let labels=capture(&app,&mut tree,Some(&format!("many-cancel-{tag}")));
                assert!(labels.iter().any(|(s,_)|s=="Выбор файла отменён"));
                let request=pick(&mut app,&mut tree,ManuscriptFormat::Html);
                let late=td.path().join(format!("late-{tag}.html"));
                file_callback(&mut app,stale,Some(late.clone()));assert!(!late.exists());
                let output=td.path().join(format!("many-{tag}.html"));
                file_callback(&mut app,request,Some(output.clone()));
                assert!(!app.manuscript_export.open());
                let bytes=std::fs::read(output).unwrap();
                assert_eq!(bytes,render_manuscript(&PublicationSnapshot::read(&db,PublicationScope::Folder(target)).unwrap(),ManuscriptFormat::Html).unwrap());
                // The duplicate names must not choose the other folder.
                let text=String::from_utf8(bytes).unwrap();
                assert!(text.contains(if target==a{"Первый уникальный дубликат"}else{"Второй уникальный дубликат"}));
                assert!(!text.contains(if target==a{"Второй уникальный дубликат"}else{"Первый уникальный дубликат"}));
                assert_eq!(db.list_pages().unwrap(),original);
                assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),changes);
            }
            // Existing short-menu regression covers an empty folder and
            // stale file content. Check it can still be reached after scrolling.
            menu(&mut app,&mut tree,ManuscriptFormat::Txt);
            let d=app.manuscript_export.dialog.as_ref().unwrap();
            assert!(d.scopes.iter().any(|c|c.scope==PublicationScope::Folder(empty)));
            // Long current chapter is exact and preview remains bounded.
            let selected=d.scope.label.clone();
            let desired=d.scopes.iter().find(|c|c.scope==PublicationScope::Chapter(current)).unwrap().label.clone();
            let at=label(&app,&mut tree,&selected).center();
            for m in press(&app,&mut tree,at){send(&mut app,m);}
            let choices=capture(&app,&mut tree,Some("many-chapter-menu-light"));
            eprintln!("chapter choice actual glyph: {:?}",choices.iter().filter(|(s,_)|s==&desired).collect::<Vec<_>>());
            let m=click_label(&mut app,&mut tree,&desired,|m|matches!(m,Message::ManuscriptExport(Action::Scope(_,c))if c.scope==PublicationScope::Chapter(current)));
            send(&mut app,m);
            let d=app.manuscript_export.dialog.as_ref().unwrap();
            assert_eq!(d.full_scope_labels[&current],format!("Текущая глава: {long_title}"));
            capture(&app,&mut tree,Some("many-long-chapter-light"));
            let req=pick(&mut app,&mut tree,ManuscriptFormat::Txt);
            let output=td.path().join("chapter.txt");file_callback(&mut app,req,Some(output.clone()));
            assert_eq!(std::fs::read(output).unwrap(),render_manuscript(&PublicationSnapshot::read(&db,PublicationScope::Chapter(current)).unwrap(),ManuscriptFormat::Txt).unwrap());
            assert_eq!(ProjectDatabase::open(&path).unwrap().list_pages().unwrap(),original);
        });
    }

    #[test]
    fn actual_manuscript_markdown_preserves_native_editor_spaces_after_explicit_save(){
        let td=tempfile::tempdir().unwrap();
        let path=td.path().join("Пробелы.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let chapter=db.create_page("Глава  мира",PageKind::Page,None).unwrap();
        let original=db.get_page(chapter).unwrap().unwrap();
        crate::settings::with_test_file(td.path().join("settings.json"),||{
            let mut app=open(&path);send(&mut app,Message::TreeSelect(chapter));
            app.settings.dark=true;set_dark_mode(true);
            let mut tree=Tree::empty();
            // The same native editor text insertion/save path as the user.
            // Two paragraphs, leading/repeated/trailing spaces and literal
            // punctuation; not whitespace collapsed by an HTML import.
            app.editor.insert_text("  Реплика   два  \nПауза    **[x]** ");
            app.note_editor_edit(Instant::now());
            menu(&mut app,&mut tree,ManuscriptFormat::Markdown);
            capture(&app,&mut tree,Some("native-spaces-dirty-dark"));
            assert_eq!(db.get_page(chapter).unwrap().unwrap(),original);
            let disabled=label(&app,&mut tree,"Сохранить .md…").center();
            assert!(!press(&app,&mut tree,disabled).iter().any(|m|matches!(m,Message::ManuscriptExport(Action::Continue(_)))));
            let m=click_label(&mut app,&mut tree,"Сохранить изменения",|m|matches!(m,Message::ManuscriptExport(Action::SaveCurrent(_))));
            send(&mut app,m);assert!(!app.publication_dirty());
            choose_scope(&mut app,&mut tree,PublicationScope::Chapter(chapter));
            let saved=db.list_pages().unwrap();
            let raw=&saved.iter().find(|p|p.id==chapter).unwrap().content;
            assert!(raw.contains("qrichtext")&&raw.contains("  Реплика   два  ")&&raw.contains("Пауза    **[x]** "));
            let changes=app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();
            let request=pick(&mut app,&mut tree,ManuscriptFormat::Markdown);
            let output=td.path().join("native.md");file_callback(&mut app,request,Some(output.clone()));
            assert!(!app.manuscript_export.open());
            let bytes=std::fs::read(&output).unwrap();
            let snapshot=PublicationSnapshot::read(&db,PublicationScope::Chapter(chapter)).unwrap();
            assert_eq!(bytes,render_manuscript(&snapshot,ManuscriptFormat::Markdown).unwrap());
            let txt=render_manuscript(&snapshot,ManuscriptFormat::Txt).unwrap();
            let md=String::from_utf8(bytes).unwrap();
            eprintln!("actual saved TXT: {:?}; actual exported Markdown: {:?}",String::from_utf8_lossy(&txt),md);
            if let Some(dir)=std::env::var_os("WW_MANUSCRIPT_CONTENT_PROOF"){
                let dir=PathBuf::from(dir);
                std::fs::write(dir.join("app-saved.html"),raw).unwrap();
                std::fs::write(dir.join("app-export.txt"),&txt).unwrap();
                std::fs::write(dir.join("app-export.md"),&md).unwrap();
            }
            assert!(String::from_utf8_lossy(&txt).contains("  Реплика   два  \nПауза    **[x]** "));
            assert!(md.contains("# Глава&#32;&#32;мира"));
            assert!(md.contains("&#32;&#32;Реплика&#32;&#32;&#32;два&#32;&#32;"));
            assert!(md.contains("Пауза&#32;&#32;&#32;&#32;\\*\\*\\[x\\]\\*\\*&#32;"));
            assert_eq!(db.list_pages().unwrap(),saved);
            assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),changes);
            assert_eq!(ProjectDatabase::open(&path).unwrap().list_pages().unwrap(),saved);
        });
    }

    #[test]
    fn actual_manuscript_destination_errors_and_long_success_name_are_actionable(){
        let td=tempfile::tempdir().unwrap();
        let db_path=td.path().join("Экспорт.nw");
        let db=ProjectDatabase::open(&db_path).unwrap();
        let chapter=db.create_page("Глава",PageKind::Page,None).unwrap();
        db.update_page(chapter,&PagePatch{content:Some("<p>Уникальный экспорт</p>".into()),..Default::default()}).unwrap();
        let original=db.list_pages().unwrap();
        let existing=td.path().join("Существующий.txt");std::fs::write(&existing,b"keep").unwrap();
        let existing_dir=td.path().join("Каталог.txt");std::fs::create_dir(&existing_dir).unwrap();
        let blocked=td.path().join("Это не папка");std::fs::write(&blocked,b"parent").unwrap();
        let missing=td.path().join("Нет такой папки").join("W".repeat(170)).join("ОШИБКА-ФИНАЛ.txt");
        let wrong=td.path().join("Без правки.json");
        let not_dir=blocked.join("результат.txt");
        let too_long=td.path().join(format!("{}.txt","W".repeat(300)));
        let good_name=format!("{}-УНИКАЛЬНЫЙ-ФИНАЛ.txt","W".repeat(185));
        assert!(good_name.len()<255);
        let good=td.path().join(&good_name);
        let missing_path=missing.to_string_lossy().to_string();
        crate::settings::with_test_file(td.path().join("settings.json"),||{
            let mut app=open(&db_path);send(&mut app,Message::TreeSelect(chapter));
            app.settings.dark=true;set_dark_mode(true);let mut tree=Tree::empty();
            menu(&mut app,&mut tree,ManuscriptFormat::Txt);
            choose_scope(&mut app,&mut tree,PublicationScope::Chapter(chapter));
            let original_changes=app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();
            let mut observations=Vec::new();
            for (dest,stage,reason) in [
                (&missing,"destination-missing-dark","Папка назначения не найдена"),
                (&not_dir,"destination-not-dir-dark","не является папкой"),
                (&existing,"destination-existing-dark","Файл уже существует"),
                (&existing_dir,"destination-existing-directory-dark","уже есть папка"),
                (&wrong,"destination-wrong-extension-dark","расширением .txt"),
                (&PathBuf::from("относительный.txt"),"destination-relative-dark","абсолютный путь"),
                (&too_long,"destination-long-invalid-dark","слишком длин"),
            ] {
                let request=pick(&mut app,&mut tree,ManuscriptFormat::Txt);
                file_callback(&mut app,request,Some(dest.clone()));
                let d=app.manuscript_export.dialog.as_ref().expect("failed destination must keep exact export dialog open");
                assert!(d.picking.is_none());assert_eq!(d.scope.scope,PublicationScope::Chapter(chapter));
                let status=d.status.clone();
                let labels=capture(&app,&mut tree,Some(stage));
                eprintln!("{stage}: status={status:?}; target={dest:?}; actual context={:?}",labels.iter().filter(|(s,r)|r.x>=470.&&r.x<1030.&&(s.contains("путь")||s.contains("file")||s.contains("directory")||s.contains("файл")||s.contains("папк")||s.contains("ФИНАЛ"))).collect::<Vec<_>>());
                let target=dest.to_string_lossy();
                let path_label=labels.iter().find(|(s,_)|s.replace('\n',"").contains(target.as_ref()));
                let shown=path_label.is_some();
                assert_eq!(d.failed_path.as_ref(),Some(dest));
                if let Some((_,bounds))=path_label{
                    assert!(bounds.height<=92.,"target viewport exceeded height budget: {bounds:?}");
                    assert!(label(&app,&mut tree,"Сохранить .txt…").y>bounds.y+bounds.height);
                    if stage=="destination-long-invalid-dark"{
                        for m in event(&app,&mut tree,bounds.center(),mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:-300.}}){send(&mut app,m);}
                        capture(&app,&mut tree,Some("destination-long-invalid-scroll-dark"));
                    }
                }
                observations.push((stage.to_string(),status.contains(reason),shown,status));
            }
            // Real permission failure on the synthetic test directory, not
            // any user data. Restore original mode before asserting results.
            #[cfg(unix)]{
                use std::os::unix::fs::PermissionsExt;
                let deny=td.path().join("Без записи");std::fs::create_dir(&deny).unwrap();
                std::fs::set_permissions(&deny,std::fs::Permissions::from_mode(0o555)).unwrap();
                let probe=deny.join("permission-probe");
                // A privileged test runner can bypass mode bits. Do not claim
                // a permission-denied case on such a host.
                if std::fs::write(&probe,b"").is_ok(){
                    std::fs::remove_file(probe).unwrap();
                    std::fs::set_permissions(&deny,std::fs::Permissions::from_mode(0o755)).unwrap();
                    eprintln!("permission fixture skipped: privileged runner");
                }else{
                    let dest=deny.join("результат.txt");
                    let request=pick(&mut app,&mut tree,ManuscriptFormat::Txt);file_callback(&mut app,request,Some(dest.clone()));
                    std::fs::set_permissions(&deny,std::fs::Permissions::from_mode(0o755)).unwrap();
                    let d=app.manuscript_export.dialog.as_ref().expect("permission error must allow retry");
                    let status=d.status.clone();
                    let labels=capture(&app,&mut tree,Some("destination-denied-dark"));
                    eprintln!("destination-denied-dark: {status:?}, target {dest:?}");
                    assert!(!dest.exists());assert_eq!(d.failed_path.as_ref(),Some(&dest));
                    observations.push(("destination-denied-dark".to_string(),status.contains("Нет доступа на запись"),labels.iter().any(|(s,_)|s.replace('\n',"").contains(dest.to_string_lossy().as_ref())),status));
                }
            }
            assert_eq!(std::fs::read(&existing).unwrap(),b"keep");
            assert!(existing_dir.is_dir()&&std::fs::read_dir(&existing_dir).unwrap().next().is_none());
            assert_eq!(std::fs::read(&blocked).unwrap(),b"parent");
            assert!(!missing.exists()&&!wrong.exists()&&!too_long.exists());
            // Cancellation after a failure must not retain an obsolete error
            // or write on a stale callback; retry the same scope normally.
            let obsolete=pick(&mut app,&mut tree,ManuscriptFormat::Txt);
            file_callback(&mut app,obsolete,None);
            let d=app.manuscript_export.dialog.as_ref().unwrap();
            assert!(d.status.contains("Выбор файла отменён")&&d.picking.is_none()&&d.failed_path.is_none());
            let labels=capture(&app,&mut tree,Some("destination-cancel-dark"));
            assert!(!labels.iter().any(|(s,_)|s.contains(&missing_path)||s=="Путь назначения"));
            app.settings.dark=false;set_dark_mode(false);
            let light_fail=pick(&mut app,&mut tree,ManuscriptFormat::Txt);
            file_callback(&mut app,light_fail,Some(missing.clone()));
            let light_labels=capture(&app,&mut tree,Some("destination-missing-light"));
            assert!(light_labels.iter().any(|(s,_)|s.contains("Папка назначения не найдена")));
            assert!(light_labels.iter().any(|(s,_)|s.replace('\n',"").contains(&missing_path)));
            let request=pick(&mut app,&mut tree,ManuscriptFormat::Txt);
            assert!(app.manuscript_export.dialog.as_ref().unwrap().failed_path.is_none());
            file_callback(&mut app,obsolete,Some(td.path().join("устаревший.txt")));
            assert!(!td.path().join("устаревший.txt").exists());
            file_callback(&mut app,request,Some(good.clone()));
            assert!(!app.manuscript_export.open());
            assert_eq!(std::fs::read(&good).unwrap(),render_manuscript(&PublicationSnapshot::read(&db,PublicationScope::Chapter(chapter)).unwrap(),ManuscriptFormat::Txt).unwrap());
            let labels=capture(&app,&mut tree,Some("destination-long-success-light"));
            let footer=labels.iter().filter(|(s,r)|r.y>740.&&s.contains("сохранён:")).collect::<Vec<_>>();
            eprintln!("actual success footer={footer:?}; actual status={:?}",app.status);
            assert!(!std::fs::read_dir(td.path()).unwrap().any(|e|e.unwrap().file_name().to_string_lossy().starts_with(".tmp")),
                "failed or successful export left a private temporary file");
            assert_eq!(db.list_pages().unwrap(),original);
            assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),original_changes);
            assert_eq!(ProjectDatabase::open(&db_path).unwrap().list_pages().unwrap(),original);
            let mut failures=Vec::new();
            for (stage,reason,shown,status) in observations{
                if !reason||!shown{failures.push(format!("{stage}: readable reason={reason}, actual target shown={shown}, status={status:?}"));}
            }
            let footer_row=footer.iter().find(|(s,_)|s.ends_with("УНИКАЛЬНЫЙ-ФИНАЛ.txt"));
            if let Some((shown,bounds))=footer_row{
                assert!(board_cards::label_width(shown,FONT_UI,false)<=bounds.width+2.,
                    "success text glyphs clipped: width {}, bounds {:?}",board_cards::label_width(shown,FONT_UI,false),bounds);
                let at=bounds.center();
                for m in event(&app,&mut tree,at,mouse::Event::CursorMoved{position:at}){send(&mut app,m);}
                let tooltip=capture_cursor(&app,&mut tree,Some("destination-long-success-tooltip-light"),mouse::Cursor::Available(at));
                let exact=tooltip.iter().find(|(s,r)|r.y<740.&&s.contains(&good_name)&&s.replace('\n',"").contains(good.to_string_lossy().as_ref()));
                assert!(exact.is_some(),"actual success tooltip did not show full saved destination: {tooltip:?}");
                eprintln!("actual full success tooltip bounds {:?}",exact.unwrap().1);
            }else{
                failures.push("Long success footer lost the distinguishing filename suffix".into());
            }
            assert!(failures.is_empty(),"actual path diagnostics defects:\n{}",failures.join("\n"));
        });
    }

}
