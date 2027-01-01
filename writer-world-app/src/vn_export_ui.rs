//! Text-only Ren'Py 8.6.2 UI prototype. The preview captures one exact saved
//! board/start and compiles before the destination is requested. No implicit
//! saves or export on cancellation, stale selection, or existing destination.
use super::*;
use crate::i18n_catalog::{UiKey,t,f,tr,localized_text as ltext};
use crate::i18n_notice::{Kind as NoticeKind,Arg};
use writer_world_core::{models::{BoardCard,BoardConnection,StoryVariable},story_graph::is_story_node_type,story_play::renpy::{self,Diagnostic,EntryMode,RenpyScript}};

#[derive(Debug,Clone,PartialEq,Eq)]
pub(super) struct Scope{
    epoch:u64,path:PathBuf,space:i64,board:i64,start:i64,
}
impl Scope{
    pub(super) fn capture(app:&App)->Option<Self>{
        if app.active_tab()!=TabKind::Board||app.board_preview.is_some()||app.selected_edge.is_some()||app.board_multi.len()!=1{return None;}
        let project=app.project.as_ref()?;
        let start=app.selected?;
        if !app.board_multi.contains(&start){return None;}
        let card=app.graph_cards.iter().find(|c|c.id==start&&is_story_node_type(&c.card_type))?;
        Some(Self{epoch:app.image_project_epoch,path:project.db.path().to_path_buf(),space:app.active_space?,board:card.board_id,start})
    }
}

#[derive(Debug,Clone)]
pub(super) enum Action{
    Open(Option<Scope>),
    Continue(u64),
    Cancel(u64),
    Picked(u64,Option<PathBuf>),
}

#[derive(Debug,Clone,PartialEq)]
struct Snapshot{
    board_title:String, start_title:String, space_title:String,
    cards:Vec<BoardCard>,edges:Vec<BoardConnection>,vars:Vec<StoryVariable>,
}
impl Snapshot{
    fn read(app:&App,scope:&Scope)->Result<Self,Arg>{
        if Scope::capture(app).as_ref()!=Some(scope){return Err(Arg::catalog(UiKey::VnSelectionChanged,vec![]));}
        let db=&app.project.as_ref().ok_or_else(||Arg::catalog(UiKey::ExportNoProject,vec![]))?.db;
        let tx=db.connection().unchecked_transaction().map_err(|e|Arg::literal(e.to_string()))?;
        let page=db.get_page(scope.space).map_err(|e|crate::i18n_core_error::core_error_arg(&e))?.ok_or_else(||Arg::catalog(UiKey::VnBoardMissing,vec![]))?;
        if page.node_type!="page"||page.content!=format!("{SPACE_MARK}{}",scope.board){return Err(Arg::catalog(UiKey::VnBoardLinkChanged,vec![]));}
        let board=db.get_default_board().map_err(|e|crate::i18n_core_error::core_error_arg(&e))?.ok_or_else(||Arg::catalog(UiKey::VnBoardMissing,vec![]))?;
        if board.id!=scope.board{return Err(Arg::catalog(UiKey::VnBoardChanged,vec![]));}
        let cards=db.list_board_cards(scope.board).map_err(|e|crate::i18n_core_error::core_error_arg(&e))?;
        let edges=db.list_board_connections(scope.board).map_err(|e|crate::i18n_core_error::core_error_arg(&e))?;
        let vars=db.list_story_variables(scope.board).map_err(|e|crate::i18n_core_error::core_error_arg(&e))?;
        let start=cards.iter().find(|c|c.id==scope.start&&is_story_node_type(&c.card_type)).ok_or_else(||Arg::catalog(UiKey::VnStoryCardMissing,vec![]))?;
        let snapshot=Self{board_title:board.title,start_title:start.title.clone(),space_title:page.title,cards,edges,vars};
        tx.commit().map_err(|e|Arg::literal(e.to_string()))?;
        Ok(snapshot)
    }
    fn compile(&self,scope:&Scope)->Result<RenpyScript,Arg>{
        // The same pure core compiler as compile_saved_board, using exactly
        // this read-transaction snapshot so the bytes are bound to the preview.
        renpy::compile(scope.board,scope.start,&self.cards,&self.edges,&self.vars,EntryMode::Standalone)
            .map_err(|d|self.diagnostic_arg(scope.board,&d))
    }
    // Resolve only against the immutable read-transaction snapshot that
    // produced this diagnostic. Never use the separately cached canvas or
    // guess a title when a record is absent, belongs to another board or its
    // ID is itself duplicated in corrupt data.
    fn diagnostic_text(&self,board:i64,d:&Diagnostic)->String{
        let same_board=d.board_id==board;
        let board_name=same_board.then(||{
            if safe_excerpt(&self.space_title,48).is_empty(){self.board_title.as_str()}else{self.space_title.as_str()}
        });
        let mut ids=vec![named_id("доска",d.board_id,board_name)];
        if let Some(id)=d.card_id{
            let title=unique_name(self.cards.iter().filter(|c|same_board&&c.board_id==board&&c.id==id).map(|c|c.title.as_str()));
            ids.push(named_id("карточка",id,title));
        }
        if let Some(id)=d.edge_id{
            let label=unique_name(self.edges.iter().filter(|e|same_board&&e.board_id==board&&e.id==id).map(|e|e.label.as_str()));
            ids.push(named_id("связь",id,label));
        }
        if let Some(id)=d.variable_id{
            let name=unique_name(self.vars.iter().filter(|v|same_board&&v.board_id==board&&v.id==id).map(|v|v.name.as_str()));
            ids.push(named_id("переменная",id,name));
        }
        format!("{} · {}",ids.join(", "),safe_diagnostic_message(&d.message))
    }
    fn diagnostic_arg(&self,board:i64,d:&Diagnostic)->Arg{
        let same_board=d.board_id==board;
        let board_name=same_board.then(||if safe_excerpt(&self.space_title,48).is_empty(){self.board_title.as_str()}else{self.space_title.as_str()});
        let named=|kind:UiKey,id:i64,name:Option<&str>|{
            let name=name.map(|s|safe_excerpt(s,48)).unwrap_or_default();
            let suffix=if name.is_empty(){format!(" #{id}")}else{format!(" «{name}» #{id}")};
            Arg::join("",vec![Arg::catalog(kind,vec![]),Arg::literal(suffix)])
        };
        let mut ids=vec![named(UiKey::VnDiagnosticBoard,d.board_id,board_name)];
        if let Some(id)=d.card_id{
            let title=unique_name(self.cards.iter().filter(|c|same_board&&c.board_id==board&&c.id==id).map(|c|c.title.as_str()));ids.push(named(UiKey::VnDiagnosticCard,id,title));
        }
        if let Some(id)=d.edge_id{
            let label=unique_name(self.edges.iter().filter(|e|same_board&&e.board_id==board&&e.id==id).map(|e|e.label.as_str()));ids.push(named(UiKey::VnDiagnosticLink,id,label));
        }
        if let Some(id)=d.variable_id{
            let name=unique_name(self.vars.iter().filter(|v|same_board&&v.board_id==board&&v.id==id).map(|v|v.name.as_str()));ids.push(named(UiKey::VnDiagnosticVariable,id,name));
        }
        let message=Arg::transform(crate::i18n_core_error::renpy_diagnostic_arg(d),safe_diagnostic_message);
        Arg::join(" · ",vec![Arg::join(", ",ids),message])
    }
}
fn unique_name<'a>(mut names:impl Iterator<Item=&'a str>)->Option<&'a str>{
    let first=names.next()?;
    names.next().is_none().then_some(first)
}
fn named_id(kind:&str,id:i64,name:Option<&str>)->String{
    let name=name.map(|s|safe_excerpt(s,48)).unwrap_or_default();
    if name.is_empty(){format!("{kind} #{id}")}else{format!("{kind} «{name}» #{id}")}
}
/// UI-only excerpt: line/control/formatting characters must not disguise IDs,
/// split the notice or create an enormous scroll surface. Ordinary Unicode
/// text is preserved; the ellipsis and full ID make long names unambiguous.
fn safe_display_char(ch:char)->char{
    if ch.is_control()||ch.is_whitespace()||
        matches!(ch,'\u{061c}'|'\u{200b}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{feff}'){
        ' '
    }else{ch}
}
fn safe_excerpt(value:&str,limit:usize)->String{
    debug_assert!(limit>0);
    let mut chars=value.chars().map(safe_display_char).skip_while(|ch|*ch==' ');
    let mut out:String=chars.by_ref().take(limit).collect();
    if chars.any(|ch|ch!=' '){
        out.pop();out.push('…');
    }
    out.trim_end().to_owned()
}
fn safe_diagnostic_message(value:&str)->String{
    let mut chars=value.chars().map(safe_display_char).skip_while(|ch|*ch==' ');
    let head:String=chars.by_ref().take(260).collect();
    if !chars.any(|ch|ch!=' '){return head.trim_end().to_owned();}
    // A long authored field/variable name can be embedded in the middle of
    // a diagnostic. Preserve the final instruction instead of clipping it.
    let prefix:String=head.chars().take(150).collect();
    let tail:Vec<_>=value.chars().rev().map(safe_display_char).skip_while(|ch|*ch==' ').take(109).collect();
    let suffix:String=tail.into_iter().rev().collect();
    format!("{}…{}",prefix.trim_end(),suffix.trim_start())
}
// A confirmation must distinguish long authored names, not simply show
// the common prefix. Keep the scope identity in the compact one-line
// label and expose the full title in a bounded independently scrollable
// region. These are display-only strings; the immutable snapshot is unchanged.
struct PreviewTitle{compact:String,full:Option<String>}
impl PreviewTitle{
    fn new(value:&str,id:i64)->Self{
        let full:String=value.chars().map(safe_display_char).collect();
        let full=full.trim().to_owned();
        // 560px modal minus 2 x 14px padding; reserve a little extra.
        let compact=crate::navigation::page_title(&full,id,520.,true);
        let full=(compact!=format!("{full} · #{id}")).then_some(full);
        Self{compact,full}
    }
    fn view<'a>(&'a self,kind:&'a str)->Column<'a,Message>{
        let mut col=iced::widget::column![
            ltext(kind).size(FONT_SMALL).color(pal_muted()),
            ltext(&self.compact).size(FONT_UI).width(Length::Fill)
        ].spacing(7);
        if let Some(full)=&self.full{
            let details=container(ltext(full).size(FONT_SMALL).width(Length::Fill)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph))
                .padding(iced::Padding{top:0.,right:12.,bottom:0.,left:0.});
            col=col.push(container(scrollable(details).height(Length::Shrink).width(Length::Fill)).max_height(64.));
        }
        col
    }
}
struct Dialog{
    request:u64,scope:Scope,snapshot:Snapshot,script:RenpyScript,warning_texts:Vec<String>,picking:bool,
    board_title:PreviewTitle,start_title:PreviewTitle,
}
#[derive(Default)]
pub(super) struct State{
    next_request:u64,dialog:Option<Dialog>,
}
impl State{
    pub(super) fn open(&self)->bool{self.dialog.is_some()}
    pub(super) fn reset(&mut self){self.dialog=None;}
    pub(super) fn request(&self)->Option<u64>{self.dialog.as_ref().map(|d|d.request)}
    pub(super) fn revision(&self)->u64{self.next_request}
}
impl App{
    fn vn_export_blocked(&self)->bool{
        // Refuse to implicitly save *any* draft or complete a gesture as a
        // side-effect of opening a read-only export or cancelling its picker.
        self.pending_export.is_some()||self.pending_image_pick.is_some()||self.pending_paste_pick.is_some()||self.dialog_task.is_some()
            ||self.publication.open()||self.ink.has_pending()
            ||self.creation_draft.is_some()||self.project_creation.is_some()
            ||self.pending_board_delete.is_some()||self.pending_tree_delete.is_some()||self.pending_world_delete.is_some()
            ||self.inline_name_open()||self.board_rename_open()||self.object_rename.is_some()||self.shortcuts_open
            ||self.object_window||self.object_dirty_since.is_some()||self.editor_dirty_since.is_some()
            ||self.table_window||self.link_open||self.format_window
            ||self.map_studio.removal_guard.is_some()||self.board_ux.field_picker.is_some()
            ||self.card_edit.is_some()||self.card_dirty_since.is_some()||self.quick_edit_open()
            ||self.edge_edit.is_some()||self.vars_open||self.dialogue_import_open
            ||self.board_cable_menu.is_some()||self.port_from.is_some()||self.link_from.is_some()||self.world_drag.is_some()
            ||self.drag.is_some()||self.graph_pan_last.is_some()||self.board_band.is_some()
            ||self.shutdown!=ShutdownState::Running
    }

    pub(super) fn vn_export_action(&mut self,action:Action)->Task<Message>{
        match action{
            Action::Open(painted)=>{
                if self.menu_open!=Some(Menu::Export){return Task::none();}
                self.menu_open=None;
                if self.vn_export.open(){return Task::none();}
                // Every real attempt gets a revision, even if validation fails
                // before creating a preview. An old dismiss event must never
                // hide a new, identical diagnostic from a later attempt.
                self.vn_export.next_request=self.vn_export.next_request.wrapping_add(1);
                let Some(scope)=painted else{
                    self.set_notice_label(NoticeKind::VnExportError,UiKey::VnSelectStoryCardFirst);
                    return Task::none();
                };
                if self.vn_export_blocked(){self.set_notice_label(NoticeKind::VnExportError,UiKey::VnEditInProgress);return Task::none();}
                let snapshot=match Snapshot::read(self,&scope){Ok(snapshot)=>snapshot,Err(e)=>{self.set_notice_args(NoticeKind::VnExportError,UiKey::VnExportFailed,vec![("e",e)]);return Task::none();}};
                let script=match snapshot.compile(&scope){Ok(script)=>script,Err(e)=>{self.set_notice_args(NoticeKind::VnExportError,UiKey::VnExportFailed,vec![("e",e)]);return Task::none();}};
                // Format the capped warning list once, on open. Rendering the
                // preview must not scan a large saved board on every frame.
                let warning_texts=script.warnings.iter().take(100).map(|d|snapshot.diagnostic_arg(scope.board,d).render(self.settings.language)).collect();
                let board_title=PreviewTitle::new(&snapshot.space_title,scope.board);
                let start_title=PreviewTitle::new(&snapshot.start_title,scope.start);
                self.vn_export.dialog=Some(Dialog{request:self.vn_export.next_request,scope,snapshot,script,warning_texts,picking:false,board_title,start_title});
                // Retire stale contextual/drag UI while a modal owns input.
                self.ctx=None;self.tab_overflow=None;self.font_grid_open=false;self.float_drag=None;self.invalidate_detached_input();
                self.clear_docked_tree_drag();
                if let Some(motion)=&mut self.tree_motion {motion.resume(Instant::now());}
                self.set_notice_label(NoticeKind::General,UiKey::VnVerifiedStart);
                Task::none()
            }
            Action::Cancel(request)=>{
                if self.vn_export.request()==Some(request){self.vn_export.reset();self.set_notice_label(NoticeKind::General,UiKey::VnExportCancelled);}
                Task::none()
            }
            Action::Continue(request)=>{
                let Some(d)=self.vn_export.dialog.as_ref().filter(|d|d.request==request&&!d.picking)else{return Task::none();};
                if self.vn_export_blocked()||!Snapshot::read(self,&d.scope).is_ok_and(|snapshot|snapshot==d.snapshot){
                    self.vn_export.reset();self.set_notice_label(NoticeKind::VnExportCanceled,UiKey::VnExportBoardChanged);return Task::none();
                }
                self.vn_export.dialog.as_mut().unwrap().picking=true;
                let locale=self.settings.language;
                project_creation::pick_save_dialog_with(self.main_window_id,move||{
                    rfd::AsyncFileDialog::new().set_title(tr(locale,UiKey::VnExportDialogTitle))
                        .add_filter(tr(locale,UiKey::VnScript),&["rpy"]).set_file_name("worldwriter_story.rpy")
                }).map(move|path|Message::VnExport(Action::Picked(request,path)))
            }
            Action::Picked(request,path)=>{self.finish_vn_export_pick(request,path);Task::none()}
        }
    }

    pub(super) fn finish_vn_export_pick(&mut self,request:u64,path:Option<PathBuf>){
        if !self.vn_export.dialog.as_ref().is_some_and(|d|d.request==request&&d.picking){return;}
        let d=self.vn_export.dialog.take().unwrap();
        let Some(path)=path else{self.set_notice_label(NoticeKind::General,UiKey::VnExportCancelled);return;};
        if self.vn_export_blocked()||!Snapshot::read(self,&d.scope).is_ok_and(|snapshot|snapshot==d.snapshot){
            self.set_notice_label(NoticeKind::VnExportCanceled,UiKey::VnExportBoardChanged);return;
        }
        match write_script(&path,&d.script.text){
            Ok(())=>self.set_notice(NoticeKind::General,UiKey::VnSavedCount,&[("p0",&d.script.exported_cards.len().to_string())]),
            Err(e)=>self.set_notice_args(NoticeKind::VnExportError,UiKey::VnExportFailed,vec![("e",e)]),
        }
    }

    pub(super) fn vn_export_window(&self)->Option<Element<'_,Message>>{
        let d=self.vn_export.dialog.as_ref()?;
        let request=d.request;
        let mut warnings=Column::new().spacing(5);
        // Keep the modal responsive even for very large boards. A capped
        // preview must explicitly say when the complete warning list is longer.
        for warning in &d.warning_texts{
            warnings=warnings.push(ltext(warning).size(FONT_SMALL).width(Length::Fill).wrapping(iced::widget::text::Wrapping::WordOrGlyph));
        }
        if d.script.warnings.len()>100{warnings=warnings.push(ltext(f(UiKey::VnAdditionalWarnings,&[("p0",&(d.script.warnings.len()-100).to_string())])).size(FONT_SMALL));}
        let body=iced::widget::column![
            row![ltext(t(UiKey::VnExportTitle)).size(FONT_UI+2.0),horizontal_space(),
                text_btn("×",Message::VnExport(Action::Cancel(request)))].align_y(iced::Alignment::Center),
            hline(),
            d.board_title.view(t(UiKey::VnBoard)),
            d.start_title.view(t(UiKey::VnStartingCard)),
            ltext(f(UiKey::VnCounts,&[("p0",&d.script.exported_cards.len().to_string()),("p1",&d.script.warnings.len().to_string())])).size(FONT_SMALL),
            hline(),
            ltext(t(UiKey::VnOutputExplanation)).size(FONT_UI).width(Length::Fill),
            // The native 10px rail floats over content; reserve it plus
            // a 2px gutter without changing the viewport or controls.
            scrollable(container(warnings).padding(iced::Padding{top:0.,right:12.,bottom:0.,left:0.}).width(Length::Fill))
                .height(Length::Fixed(if d.script.warnings.is_empty(){0.}else{160.})).width(Length::Fill),
            row![horizontal_space(),text_btn(t(UiKey::ExportCancel),Message::VnExport(Action::Cancel(request))),
                button(ltext(if d.picking{t(UiKey::ExportPickingFile)}else{t(UiKey::VnSaveRpy)}).size(FONT_UI)).padding([6.,12.]).style(ui_btn_style(true))
                    .on_press_maybe((!d.picking).then_some(Message::VnExport(Action::Continue(request))))].spacing(8).align_y(iced::Alignment::Center)
        ].spacing(7);
        let card=container(body).padding(14).width(Length::Fixed(560.)).style(popup_box_style);
        Some(container(card).width(Length::Fill).height(Length::Fill).center_x(Length::Fill).center_y(Length::Fill).into())
    }
}
fn write_script(path:&std::path::Path,script:&str)->Result<(),Arg>{
    use std::io::Write;
    if !path.is_absolute()||!path.extension().is_some_and(|ext|ext.eq_ignore_ascii_case("rpy")){
        return Err(Arg::catalog(UiKey::VnAbsolutePath,vec![]));
    }
    match path.symlink_metadata(){
        Ok(_)=>return Err(Arg::catalog(UiKey::ExportFileExists,vec![])),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
        Err(e)=>return Err(Arg::literal(e.to_string())),
    }
    let parent=path.parent().ok_or_else(||Arg::catalog(UiKey::ExportInvalidPath,vec![]))?;
    let mut temp=tempfile::NamedTempFile::new_in(parent).map_err(|e|Arg::literal(e.to_string()))?;
    temp.as_file_mut().write_all(script.as_bytes()).map_err(|e|Arg::literal(e.to_string()))?;
    temp.as_file_mut().flush().map_err(|e|Arg::literal(e.to_string()))?;
    temp.as_file().sync_all().map_err(|e|Arg::literal(e.to_string()))?;
    temp.persist_noclobber(path).map_err(|e|Arg::literal(e.error.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    use iced::{Size,Rectangle,advanced::widget::Tree};
    use crate::{PageKind,BoardCardPatch,ConnectionSpec};
    use crate::toolbar_dropdown::tests::{locate,click};

    fn send(app:&mut App,m:Message){let _=app.update(m);}
    fn dispatch_menu(app:&mut App,tree:&mut Tree,size:Size)->Message{
        let (_,m)=locate(app,tree,size,false,|r:Rectangle|r.y<34.&&r.x>size.width-220.&&r.height>12.,|m|matches!(m,Message::ToggleMenu(Menu::Export)));
        send(app,m);
        let (_,m)=locate(app,tree,size,true,|r|r.height>10.&&r.width>20.,|m|matches!(m,Message::VnExport(Action::Open(_))));
        m
    }
    fn rendered_click(app:&App,tree:&mut Tree,size:Size,name:&str,chosen:impl Fn(&Message)->bool)->Message{
        use iced::advanced::{layout,renderer,Layout};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        use iced::{mouse,Pixels,Font};
        let el=app.main_view();tree.diff(el.as_widget());
        let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(Font::DEFAULT,Pixels(12.)));
        let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let theme=app.theme();let palette=theme.extended_palette();
        el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&Rectangle::with_size(size));
        let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
        for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
            let label=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
            if let(Some(label),Some(bounds))=(label,t.visible_bounds()){labels.push((label,bounds*item.transformation()));}
        }}}
        let hit=labels.iter().find(|(t,b)|t.split_whitespace().eq(name.split_whitespace())&&b.x>size.width/2.-300.&&b.x<size.width/2.+300.&&b.y>100.&&b.y<size.height-100.)
            .unwrap_or_else(||panic!("actual Ren’Py button {name:?} not found: {labels:?}")).1;
        drop(el);
        click(app,tree,size,hit.center()).into_iter().find(|m|chosen(m)).unwrap_or_else(||panic!("actual Ren’Py click on {name:?} at {hit:?} failed"))
    }
    fn select_start(app:&mut App,id:i64){
        send(app,Message::GraphPress{id,dx:0.,dy:0.,pointer:None});send(app,Message::GraphRelease);
        assert!(Scope::capture(app).is_some(),"explicit board selection required");
    }
    #[test]
    fn actual_menu_start_confirmation_cancel_stale_and_readback(){
        let temp=tempfile::tempdir().unwrap();
        let db_path=temp.path().join("vn.nw");
        let db=ProjectDatabase::open(&db_path).unwrap();
        let chapter=db.create_page("Глава",PageKind::Page,None).unwrap();
        let folder=db.create_page("Папка",PageKind::Folder,None).unwrap();
        let space=db.create_space_file_verified(None).unwrap();
        let b:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
        let start=db.create_board_card(b,"Герой","line",30.,30.).unwrap();
        let end=db.create_board_card(b,"Финал","ending",500.,30.).unwrap();
        db.update_board_card(start,&BoardCardPatch{extra_json:Some(serde_json::json!({"speaker":"Мэй","dialogue_text":"Текст с [name] и {tag}"}).to_string()),..Default::default()}).unwrap();
        let edge=db.create_board_connection(b,start,end,&ConnectionSpec{connection_type:"next".into(),..Default::default()}).unwrap();
        let other_space=db.create_space_file_verified(None).unwrap();let other_board:i64=db.get_page(other_space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
        let other_start=db.create_board_card(other_board,"Чужая история","ending",20.,20.).unwrap();
        let before=(db.list_board_cards(b).unwrap(),db.list_board_connections(b).unwrap(),db.list_story_variables(b).unwrap());
        drop(db);
        crate::settings::with_test_file(temp.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(db_path.clone());
            let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));
            let mut tree=Tree::empty();
            // The same real menu is discoverable in manuscript mode but
            // cannot silently create/open a board or choose a starting card.
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            assert!(!app.vn_export.open());assert!(app.status.contains("выберите одну сюжетную карточку"));
            app.open_file_after_save(space);assert_eq!(app.active_space,Some(space));
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            assert!(!app.vn_export.open());
            select_start(&mut app,start);

            let m=dispatch_menu(&mut app,&mut tree,size);
            // Reproduce an out-of-order global release from a stale docked
            // tree gesture; opening the modal must never move a page.
            app.drag_page=Some((chapter,(0.,0.))); app.hover_page=Some(folder);
            app.over_pages=true; app.cursor_pos=(100.,100.);
            app.drag_link=Some(("stale".into(),"stale".into(),(0.,0.)));
            send(&mut app,m);
            assert!(app.drag_page.is_none()&&app.drag_link.is_none());
            send(&mut app,Message::SplitEnd(win));
            assert_eq!(app.project.as_ref().unwrap().db.get_page(chapter).unwrap().unwrap().parent_id,None);
            let d=app.vn_export.dialog.as_ref().unwrap();
            assert_eq!(d.scope.start,start);assert_eq!(d.scope.board,b);assert_eq!(d.scope.space,space);assert!(!d.picking);
            assert!(d.script.text.contains("Character(\"Мэй\")"));assert!(!app.popup_motion.active());
            let request=d.request;
            let m=rendered_click(&app,&mut tree,size,"Отмена",|m|matches!(m,Message::VnExport(Action::Cancel(r)) if *r==request));send(&mut app,m);
            assert!(!app.vn_export.open());

            // Start the OS picker by clicking the real confirmation button,
            // inject only callback instead of invoking a desktop file dialog.
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            let first=app.vn_export.request().unwrap();
            let m=rendered_click(&app,&mut tree,size,"Сохранить .rpy…",|m|matches!(m,Message::VnExport(Action::Continue(r)) if *r==first));
            send(&mut app,m);assert!(app.vn_export.dialog.as_ref().unwrap().picking);
            // JSON/PDF are not allowed to start under active VN modal/picker.
            send(&mut app,Message::ExportGame);send(&mut app,Message::Publication(publication_ui::Action::Open));
            assert!(app.pending_export.is_none()&&!app.publication.open());
            send(&mut app,Message::VnExport(Action::Picked(first,None)));assert!(!app.vn_export.open());
            assert_eq!((app.project.as_ref().unwrap().db.list_board_cards(b).unwrap(),app.project.as_ref().unwrap().db.list_board_connections(b).unwrap(),app.project.as_ref().unwrap().db.list_story_variables(b).unwrap()),before);

            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            let second=app.vn_export.request().unwrap();assert_ne!(first,second);
            send(&mut app,Message::VnExport(Action::Continue(second)));
            let stale=temp.path().join("stale.rpy");
            send(&mut app,Message::VnExport(Action::Picked(first,Some(stale.clone()))));
            assert!(!stale.exists()&&app.vn_export.dialog.as_ref().unwrap().picking);
            let existing=temp.path().join("exists.rpy");std::fs::write(&existing,b"keep").unwrap();
            send(&mut app,Message::VnExport(Action::Picked(second,Some(existing.clone()))));
            assert_eq!(std::fs::read(&existing).unwrap(),b"keep");assert!(!app.vn_export.open());

            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            let third=app.vn_export.request().unwrap();send(&mut app,Message::VnExport(Action::Continue(third)));
            let out=temp.path().join("story.rpy");send(&mut app,Message::VnExport(Action::Picked(third,Some(out.clone()))));
            let expected=renpy::compile_saved_board(&app.project.as_ref().unwrap().db,b,start,EntryMode::Standalone).unwrap();
            assert_eq!(std::fs::read_to_string(out).unwrap(),expected.text);
            assert!(!app.vn_export.open());

            // External committed route change between preview and callback.
            // Current data is never overwritten or exported silently.
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            let fourth=app.vn_export.request().unwrap();send(&mut app,Message::VnExport(Action::Continue(fourth)));
            app.project.as_ref().unwrap().db.update_board_connection(edge,&crate::ConnectionPatch{label:Some("Изменённая связь".into()),..Default::default()}).unwrap();
            let changed=temp.path().join("changed.rpy");send(&mut app,Message::VnExport(Action::Picked(fourth,Some(changed.clone()))));
            assert!(!changed.exists()&&!app.vn_export.open());assert!(app.status.contains("данные изменились"));
            // Validation occurs before a save chooser is possible, including
            // when the cached drawn graph has not yet been refreshed.
            app.project.as_ref().unwrap().db.delete_board_connection(edge).unwrap();
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            assert!(!app.vn_export.open());assert!(app.status.contains("Нет продолжения"));

            // A painted menu message must not silently export a different
            // active board. Even explicit programmatic navigation cannot
            // make the old scope target a new file.
            let old=dispatch_menu(&mut app,&mut tree,size);
            app.open_file_after_save(other_space);select_start(&mut app,other_start);
            app.menu_open=Some(Menu::Export);send(&mut app,old);
            assert!(!app.vn_export.open());
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            let request=app.vn_export.request().unwrap();send(&mut app,Message::VnExport(Action::Continue(request)));
            // Programmatic project reload clears pending dialog; delayed old
            // OS completion must leave new project untouched.
            app.open_path(db_path.clone());assert!(!app.vn_export.open());
            let late=temp.path().join("late.rpy");send(&mut app,Message::VnExport(Action::Picked(request,Some(late.clone()))));
            assert!(!late.exists());
        });
    }

    #[test]
    fn actual_minimum_renpy_export_failure_shows_full_actionable_notice(){
        use crate::toolbar_dropdown::tests::{frame,geometry,raster};
        let t=tempfile::tempdir().unwrap();let path=t.path().join("broken.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let chapter=db.create_page("Рукопись",PageKind::Page,None).unwrap();
        db.update_page(chapter,&PagePatch{content:Some("<p>Рукопись остаётся без изменений.</p>".into()),..Default::default()}).unwrap();
        let space=db.create_space_file_verified(None).unwrap();
        let b:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
        db.update_page(space,&PagePatch{title:Some("Глава побега".into()),..Default::default()}).unwrap();
        let first=db.create_board_card(b,"Начало","scene",40.,50.).unwrap();
        let card=9007199254741102_i64;
        db.connection().execute("UPDATE board_cards SET id=?1 WHERE id=?2",[card,first]).unwrap();
        let end=db.create_board_card(b,"Финал","ending",550.,50.).unwrap();
        db.update_board_card(end,&BoardCardPatch{content:Some("Конец".into()),..Default::default()}).unwrap();
        let before=db.list_board_cards(b).unwrap();let manuscript=db.get_page(chapter).unwrap().unwrap();
        crate::settings::with_test_file(t.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());
            app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));
            send(&mut app,Message::Tool(Tool::SetDark));
            app.open_file_after_save(space);assert_eq!(app.active_space,Some(space));
            let mut tree=Tree::empty();let _=raster(&app,&mut tree,size,1.);frame(&app,&mut tree,size,1.,"vn-before-selection");
            let view=app.board_viewport.get().unwrap();
            let canvas=geometry(&app,&mut tree,size).0.into_iter().find(|r|(r.width-view.width).abs()<0.1&&(r.height-view.height).abs()<0.1).unwrap();
            let pos=graph_model_to_screen(Point::new(60.,80.),app.board_zoom,app.graph_offset);
            let at=Point::new(canvas.x+pos.x,canvas.y+pos.y);
            use iced::advanced::{layout,Layout,Shell};
            let actual_pointer=|app:&mut App,tree:&mut Tree,e:mouse::Event|{
                let mut el=app.main_view();tree.diff(el.as_widget());let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let mut msgs=vec![];let mut shell=Shell::new(&mut msgs);let mut cb=iced::advanced::clipboard::Null;
                el.as_widget_mut().on_event(tree,Event::Mouse(e),Layout::new(&node),mouse::Cursor::Available(at),&r,&mut cb,&mut shell,&Rectangle::with_size(size));drop(shell);drop(el);msgs
            };
            let messages=actual_pointer(&mut app,&mut tree,mouse::Event::ButtonPressed(mouse::Button::Left));
            assert!(messages.iter().any(|m|matches!(m.graph_gesture_intent(),Message::GraphPress{id,..} if *id==card)),"actual canvas click {at:?} messages {messages:?}");
            for m in messages{send(&mut app,m);}
            for m in actual_pointer(&mut app,&mut tree,mouse::Event::ButtonReleased(mouse::Button::Left)){send(&mut app,m);}
            assert!(app.drag.is_none());assert_eq!(Scope::capture(&app).map(|s|s.start),Some(card));
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
            frame(&app,&mut Tree::empty(),size,1.,"vn-dead-end-failure");
            assert!(!app.vn_export.open());assert!(app.status.contains("Нет продолжения"),"{}",app.status);assert!(app.status.contains(&card.to_string()));
            assert!(app.status.contains("Глава побега")&&app.status.contains("Начало"),"diagnostic must identify the named board and exact card: {}",app.status);
            assert_eq!(db.list_board_cards(b).unwrap(),before);assert!(db.list_board_connections(b).unwrap().is_empty());
            assert_eq!(db.get_page(chapter).unwrap().unwrap(),manuscript);
            // Long actionable error must be shown as its own wrapping notice,
            // not as a clipped one-line footer next to counters and zoom.
            let (r,dismiss)=locate(&app,&mut Tree::empty(),size,false,
                |r|r.y>size.height-160.&&r.y+r.height<size.height-TOOL_BTN,
                |m|matches!(m,Message::DismissExportNotice{..}));
            assert!(r.x>=0.&&r.x+r.width<=size.width);
            let notice=app.status.clone();assert!(notice.contains("соедините карточку или используйте Финал"));
            assert_eq!(app.export_error_notice(),Some(notice.as_str()));
            // Inspect the actual shaped paragraph. All diagnostic text fits
            // into its visible wrapping bounds; the actionable clause is not
            // hidden behind the footer clipping region.
            {
                use iced::advanced::renderer;
                use iced_tiny_skia::graphics::text::Text as RenderedText;
                let mut tree=Tree::empty();let el=app.main_view();tree.diff(el.as_widget());let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                let node=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let theme=app.theme();let palette=theme.extended_palette();
                el.as_widget().draw(&tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&Rectangle::with_size(size));
                let Renderer::Secondary(mut skia)=r else{panic!()};let mut actual=None;
                for layer in skia.layers(){for item in &layer.text{for text in item.as_slice(){
                    if let RenderedText::Paragraph{paragraph,..}=text{if let Some(p)=paragraph.upgrade(){
                        let content=p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n");
                        if content==notice {let bounds=text.visible_bounds().unwrap()*item.transformation();let runs=p.buffer().layout_runs().collect::<Vec<_>>();actual=Some((bounds,runs.len(),runs.iter().map(|r|r.glyphs.len()).sum::<usize>()));}
                    }}
                }}}
                let (bounds,runs,glyphs)=actual.expect("full rendered error paragraph");
                eprintln!("Ren'Py notice bounds={bounds:?}, lines={runs}, glyphs={glyphs}, chars={}",notice.chars().count());
                assert!(runs>=2&&glyphs>=notice.chars().count()-runs&&bounds.x>=0.&&bounds.x+bounds.width<=size.width&&bounds.y>=size.height-160.&&bounds.y+bounds.height<size.height-TOOL_BTN);
            }
            send(&mut app,dismiss.clone());assert!(app.export_error_notice().is_none()&&app.status.is_empty());
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);assert_eq!(app.status,notice);
            send(&mut app,dismiss.clone());assert_eq!(app.status,notice,"old queued dismissal cannot hide identical new error");
            let (_,now)=locate(&app,&mut Tree::empty(),size,false,
                |r|r.y>size.height-160.&&r.y+r.height<size.height-TOOL_BTN,
                |m|matches!(m,Message::DismissExportNotice{..}));send(&mut app,now);
            assert!(app.export_error_notice().is_none());

            // Repair the fixture as a committed board edit and reopen cache.
            // Actual UI export then writes precisely that saved snapshot.
            let choice=db.create_board_card(b,"Выбор","choice",440.,300.).unwrap();
            let other=db.create_board_card(b,"Другой финал","ending",550.,550.).unwrap();
            db.update_board_card(card,&BoardCardPatch{content:Some("Текст [имя] {тег} 100%".into()),..Default::default()}).unwrap();
            db.update_board_card(choice,&BoardCardPatch{extra_json:Some(serde_json::json!({"choice_prompt":"Куда?","choice_options":["Первый путь","Второй путь"]}).to_string()),..Default::default()}).unwrap();
            db.update_board_card(other,&BoardCardPatch{content:Some("Иной конец".into()),..Default::default()}).unwrap();
            db.create_board_connection(b,card,choice,&ConnectionSpec{connection_type:"next".into(),..Default::default()}).unwrap();
            for (dst,name) in [(end,"Первый путь"),(other,"Второй путь")]{db.create_board_connection(b,choice,dst,&ConnectionSpec{connection_type:"choice".into(),label:name.into(),..Default::default()}).unwrap();}
            let repaired=(db.list_board_cards(b).unwrap(),db.list_board_connections(b).unwrap(),db.list_story_variables(b).unwrap());
            app.load_graph();select_start(&mut app,card);
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            let request=app.vn_export.request().expect("preview of repaired story");
            assert_eq!(app.vn_export.dialog.as_ref().unwrap().script.exported_cards.len(),4);
            frame(&app,&mut Tree::empty(),size,1.,"vn-repaired-preview");
            // Existing output must not be overwritten even if the native OS
            // file picker approved that path. Only its callback is injected.
            let m=rendered_click(&app,&mut tree,size,"Сохранить .rpy…",|m|matches!(m,Message::VnExport(Action::Continue(r)) if *r==request));send(&mut app,m);
            let existing=t.path().join("existing.rpy");std::fs::write(&existing,b"keep-existing").unwrap();
            send(&mut app,Message::VnExport(Action::Picked(request,Some(existing.clone()))));
            assert_eq!(std::fs::read(&existing).unwrap(),b"keep-existing");assert!(app.export_error_notice().unwrap().contains("Файл уже существует"));
            frame(&app,&mut Tree::empty(),size,1.,"vn-no-overwrite");
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);let request=app.vn_export.request().unwrap();
            let m=rendered_click(&app,&mut tree,size,"Сохранить .rpy…",|m|matches!(m,Message::VnExport(Action::Continue(r)) if *r==request));send(&mut app,m);
            let output=t.path().join("repaired.rpy");send(&mut app,Message::VnExport(Action::Picked(request,Some(output.clone()))));
            let script=std::fs::read_to_string(&output).unwrap();assert_eq!(script,renpy::compile_saved_board(&db,b,card,EntryMode::Standalone).unwrap().text);
            assert!(app.status.contains("карточек 4")&&app.export_error_notice().is_none());send(&mut app,dismiss);assert!(app.status.contains("карточек 4"));
            assert_eq!((db.list_board_cards(b).unwrap(),db.list_board_connections(b).unwrap(),db.list_story_variables(b).unwrap()),repaired);
            assert_eq!(db.get_page(chapter).unwrap().unwrap(),manuscript);
            if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){std::fs::write(PathBuf::from(dir).join("vn-exported.rpy"),script).unwrap();}
            frame(&app,&mut Tree::empty(),size,1.,"vn-export-success");
        });
    }

    #[test]
    fn actual_preview_warnings_identify_duplicate_named_cards_by_id(){
        use crate::toolbar_dropdown::tests::frame;
        use iced::advanced::{layout,renderer,Layout};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let t=tempfile::tempdir().unwrap();let path=t.path().join("warnings.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let chapter=db.create_page("Рукопись",PageKind::Page,None).unwrap();
        db.update_page(chapter,&PagePatch{content:Some("<p>Не изменять.</p>".into()),..Default::default()}).unwrap();
        let space=db.create_space_file_verified(None).unwrap();
        db.update_page(space,&PagePatch{title:Some("Хроника".into()),..Default::default()}).unwrap();
        let b:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
        let start=db.create_board_card(b,"Финал","ending",40.,50.).unwrap();
        let a=db.create_board_card(b,"Старый маршрут","scene",560.,50.).unwrap();
        let z=db.create_board_card(b,"Старый маршрут","scene",560.,350.).unwrap();
        let title=format!("Длинный путь\n\u{202e}{}", "Старинный проход ".repeat(20));
        let long=db.create_board_card(b,&title,"scene",1600.,500.).unwrap();
        let before=(db.list_board_cards(b).unwrap(),db.list_board_connections(b).unwrap(),db.list_story_variables(b).unwrap(),db.get_page(chapter).unwrap().unwrap());
        let expected=renpy::compile_saved_board(&db,b,start,EntryMode::Standalone).unwrap();
        assert_eq!(expected.warnings.len(),3);
        crate::settings::with_test_file(t.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());
            app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(Tool::SetDark));
            app.open_file_after_save(space);select_start(&mut app,start);
            let mut tree=Tree::empty();let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            let request=app.vn_export.request().expect("warning-only preview");
            assert_eq!(app.vn_export.dialog.as_ref().unwrap().script,expected);
            frame(&app,&mut Tree::empty(),size,1.,"vn-named-warning-preview");
            // Read the actual wrapped paragraphs painted in the modal, not a
            // helper string or card title visible behind the modal.
            let el=app.main_view();tree.diff(el.as_widget());
            let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let node=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let theme=app.theme();let palette=theme.extended_palette();
            el.as_widget().draw(&tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&Rectangle::with_size(size));
            let Renderer::Secondary(mut skia)=r else{panic!()};let mut warnings=Vec::new();
            for layer in skia.layers(){for item in &layer.text{for text in item.as_slice(){
                if let RenderedText::Paragraph{paragraph,..}=text{if let Some(p)=paragraph.upgrade(){
                    let content=p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n");
                    if content.contains("Карточка не входит в достижимый сюжет"){
                        let bounds=text.visible_bounds().unwrap()*item.transformation();
                        let runs=p.buffer().layout_runs().collect::<Vec<_>>();
                        warnings.push((content,bounds,runs.len(),runs.iter().map(|run|run.glyphs.len()).sum::<usize>()));
                    }
                }}
            }}}
            assert_eq!(warnings.len(),3,"{warnings:?}");
            for id in [a,z,long]{
                let (label,bounds,runs,glyphs)=warnings.iter().find(|(t,..)|t.contains(&format!("#{}",id))).unwrap_or_else(||panic!("warning for #{id} missing: {warnings:?}"));
                assert!(label.contains("Хроника"),"warning must identify the named board: {label}");
                if id==long{assert!(label.contains("Длинный путь")&&label.contains("…")&&!label.contains('\u{202e}')&&!label.contains('\n'),"{label}");}
                else{assert!(label.contains("Старый маршрут"),"warning must identify the exact card: {label}");}
                assert!(bounds.x>=470.&&bounds.x+bounds.width<=1030.&&bounds.y>=100.&&bounds.y+bounds.height<=700.);
                assert!(*glyphs>=label.chars().count()-*runs,"warning must be shaped fully: {label}, {glyphs} glyphs");
            }
            drop(el);
            let m=rendered_click(&app,&mut tree,size,"Сохранить .rpy…",|m|matches!(m,Message::VnExport(Action::Continue(r)) if *r==request));send(&mut app,m);
            let output=t.path().join("story.rpy");send(&mut app,Message::VnExport(Action::Picked(request,Some(output.clone()))));
            assert_eq!(std::fs::read_to_string(output).unwrap(),expected.text);
            assert_eq!((db.list_board_cards(b).unwrap(),db.list_board_connections(b).unwrap(),db.list_story_variables(b).unwrap(),db.get_page(chapter).unwrap().unwrap()),before);
        });
    }

    #[test]
    fn actual_edge_and_variable_errors_use_saved_names_not_stale_canvas(){
        use crate::toolbar_dropdown::tests::frame;
        let t=tempfile::tempdir().unwrap();let path=t.path().join("named-errors.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let chapter=db.create_page("Рукопись",PageKind::Page,None).unwrap();
        let space=db.create_space_file_verified(None).unwrap();
        db.update_page(space,&PagePatch{title:Some("Лабиринт".into()),..Default::default()}).unwrap();
        let b:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
        let start=db.create_board_card(b,"Старое название","scene",40.,50.).unwrap();
        let end=db.create_board_card(b,"Финал","ending",560.,50.).unwrap();
        let edge=db.create_board_connection(b,start,end,&ConnectionSpec{connection_type:"bad-kind".into(),label:"Старая ветка".into(),..Default::default()}).unwrap();
        let var=db.create_story_variable(b,"Лишний счётчик","number","0","").unwrap();
        crate::settings::with_test_file(t.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());
            app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));send(&mut app,Message::Tool(Tool::SetDark));
            app.open_file_after_save(space);select_start(&mut app,start);
            // Simulate an external committed rename after the board is drawn.
            db.update_board_card(start,&BoardCardPatch{title:Some("Точное имя".into()),..Default::default()}).unwrap();
            db.update_board_connection(edge,&crate::ConnectionPatch{label:Some("Неверная ветка".into()),..Default::default()}).unwrap();
            assert!(app.graph_cards.iter().any(|c|c.id==start&&c.title=="Старое название"));
            let mut tree=Tree::empty();
            let core=renpy::compile_saved_board(&db,b,start,EntryMode::Standalone).unwrap_err();
            assert_eq!(core.variable_id,Some(var));
            let saved=(db.list_board_cards(b).unwrap(),db.list_board_connections(b).unwrap(),db.list_story_variables(b).unwrap(),db.get_page(chapter).unwrap().unwrap());
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            frame(&app,&mut Tree::empty(),size,1.,"vn-named-variable-error");
            assert!(app.export_error_notice().unwrap().contains(&format!("переменная «Лишний счётчик» #{var}")));
            assert!(!app.vn_export.open());
            assert_eq!((db.list_board_cards(b).unwrap(),db.list_board_connections(b).unwrap(),db.list_story_variables(b).unwrap(),db.get_page(chapter).unwrap().unwrap()),saved);
            db.delete_story_variable(var).unwrap();
            let core=renpy::compile_saved_board(&db,b,start,EntryMode::Standalone).unwrap_err();
            assert_eq!(core.edge_id,Some(edge));assert_eq!(core.card_id,Some(start));
            let saved=(db.list_board_cards(b).unwrap(),db.list_board_connections(b).unwrap(),db.list_story_variables(b).unwrap(),db.get_page(chapter).unwrap().unwrap());
            let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
            frame(&app,&mut Tree::empty(),size,1.,"vn-named-edge-error");
            let status=app.export_error_notice().unwrap();
            assert!(status.contains("доска «Лабиринт»")&&status.contains(&format!("карточка «Точное имя» #{start}"))&&status.contains(&format!("связь «Неверная ветка» #{edge}")));
            assert!(!status.contains("Старое название")&&!status.contains("Старая ветка"));
            assert!(!app.vn_export.open());
            assert_eq!((db.list_board_cards(b).unwrap(),db.list_board_connections(b).unwrap(),db.list_story_variables(b).unwrap(),db.get_page(chapter).unwrap().unwrap()),saved);
        });
    }

    #[test]
    fn diagnostic_snapshot_names_keep_full_ids_and_fall_back_for_corrupt_records(){
        let board=91;
        let c1=BoardCard{id:9007199254741102,board_id:board,title:"Архив".into(),..Default::default()};
        let c2=BoardCard{id:9007199254741103,board_id:board,title:"Архив".into(),..Default::default()};
        let c3=BoardCard{id:4,board_id:board,title:"Не та запись".into(),..Default::default()};
        let c4=BoardCard{id:4,board_id:board,title:"Другая запись".into(),..Default::default()};
        let foreign=BoardCard{id:5,board_id:92,title:"Чужая карточка".into(),..Default::default()};
        let edge=BoardConnection{id:8,board_id:board,label:"Путь ↗".into(),..Default::default()};
        let var=StoryVariable{id:9,board_id:board,name:"Уровень".into(),..Default::default()};
        let snapshot=Snapshot{board_title:"Служебное имя".into(),space_title:"Глава 2".into(),start_title:"Архив".into(),cards:vec![c1,c2,c3,c4,foreign],edges:vec![edge],vars:vec![var]};
        let d=Diagnostic{code:"fixture",board_id:board,card_id:Some(9007199254741102),edge_id:Some(8),variable_id:Some(9),message:"Исправьте маршрут.".into(),presentation:None};
        let message=snapshot.diagnostic_text(board,&d);
        assert_eq!(message,"доска «Глава 2» #91, карточка «Архив» #9007199254741102, связь «Путь ↗» #8, переменная «Уровень» #9 · Исправьте маршрут.");
        let duplicate_title=Diagnostic{card_id:Some(9007199254741103),..d.clone()};
        assert!(snapshot.diagnostic_text(board,&duplicate_title).contains("карточка «Архив» #9007199254741103"));
        for id in [4,5,404]{
            let missing=Diagnostic{card_id:Some(id),edge_id:Some(808),variable_id:Some(909),..d.clone()};
            let text=snapshot.diagnostic_text(board,&missing);
            assert!(text.contains(&format!("карточка #{id}"))&&text.contains("связь #808")&&text.contains("переменная #909"),"{text}");
            assert!(!text.contains("Чужая")&&!text.contains("Не та запись")&&!text.contains("Другая запись"));
        }
        let foreign=Diagnostic{board_id:92,card_id:Some(5),..d.clone()};
        assert_eq!(snapshot.diagnostic_text(board,&foreign),"доска #92, карточка #5, связь #8, переменная #9 · Исправьте маршрут.");
        assert_eq!(safe_excerpt("  Имя\n\t\u{202e}А\0Б\u{2069} ",48),"Имя   А Б");
        assert_eq!(safe_excerpt("🚂🚂🚂🚂🚂",4),"🚂🚂🚂…");
        assert_eq!(named_id("карточка",42,Some("\n\u{202e}")),"карточка #42");
        assert!(named_id("карточка",42,Some(&"😀".repeat(5000))).chars().count()<=65);
        let mut huge=snapshot.clone();huge.space_title="🚂".repeat(5000);
        huge.cards[0].title="𐍈".repeat(5000);huge.edges[0].label="Я".repeat(5000);huge.vars[0].name="N".repeat(5000);
        let long=Diagnostic{message:"К".repeat(10000),..d};
        let text=huge.diagnostic_text(board,&long);
        assert!(text.chars().count()+("Экспорт Ren’Py не выполнен: ".chars().count())<=640);
        assert!(text.contains("#9007199254741102")&&text.contains("#8")&&text.contains("#9")&&text.contains('…'));
        let embedded=format!("Поле {} остаётся в проекте и не воспроизводится как текст новеллы.","ОЧЕНЬДЛИННОЕ".repeat(900));
        let shown=safe_diagnostic_message(&embedded);assert!(shown.starts_with("Поле ")&&shown.ends_with("остаётся в проекте и не воспроизводится как текст новеллы.")&&shown.chars().count()<=260);
    }

    #[test]
    fn actual_long_scope_preview_preserves_distinguishing_titles_and_exact_saved_board(){
        use crate::toolbar_dropdown::tests::{frame,geometry,raster};
        use iced::advanced::{layout,renderer,Layout,Shell};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let temp=tempfile::tempdir().unwrap();
        let db_path=temp.path().join("long-scope.nw");
        let db=ProjectDatabase::open(&db_path).unwrap();
        let chapter=db.create_page("Рукопись",PageKind::Page,None).unwrap();
        let prefix="Одинаковое длинное название ".repeat(24);
        let mut cases=Vec::new();
        for (board_tail,card_tail,marker,dark,theme_name) in [("СЕВЕР","ВОСТОК","NORTH_EXACT_ZZ",true,"dark"),("ЮГ","ЗАПАД","SOUTH_EXACT_ZZ",false,"light"),("СЕВЕР","ВОСТОК","DUPLICATE_EXACT_ZZ",true,"duplicate-dark")]{
            let space=db.create_space_file_verified(None).unwrap();
            let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
            let board_name=format!("{prefix}{board_tail}");
            let card_name=format!("{prefix}{card_tail}");
            db.update_page(space,&PagePatch{title:Some(board_name.clone()),..Default::default()}).unwrap();
            let start=db.create_board_card(board,&card_name,"ending",40.,50.).unwrap();
            db.update_board_card(start,&BoardCardPatch{content:Some(marker.into()),..Default::default()}).unwrap();
            // The other same-prefix card is deliberately unreachable.
            let duplicate_name=if theme_name=="duplicate-dark"{card_name.clone()}else{format!("{prefix}ДУБЛЬ")};
            let duplicate=db.create_board_card(board,&duplicate_name,"ending",650.,50.).unwrap();
            db.update_board_card(duplicate,&BoardCardPatch{content:Some("WRONG_UNREACHABLE_ZZ".into()),..Default::default()}).unwrap();
            cases.push((space,board,start,board_name,card_name,board_tail,card_tail,marker,dark,theme_name));
        }
        let before:Vec<_>=cases.iter().map(|(space,board,..)|(db.get_page(*space).unwrap(),db.list_board_cards(*board).unwrap(),db.list_board_connections(*board).unwrap(),db.list_story_variables(*board).unwrap())).collect();
        let manuscript=db.get_page(chapter).unwrap();
        crate::settings::with_test_file(temp.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();send(&mut app,Message::MainWindowOpened(win));app.open_path(db_path.clone());
            app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);send(&mut app,Message::WindowResized(win,size.width,size.height));
            let mut violations=Vec::new();
            for (space,board,start,board_name,card_name,board_tail,card_tail,marker,dark,theme_name) in &cases{
                send(&mut app,Message::Tool(if *dark{Tool::SetDark}else{Tool::SetLight}));
                let mut tree=Tree::empty();
                let (row_bounds,open)=locate(&app,&mut tree,size,false,
                    |r|r.y>90.&&r.y<600.&&r.width>=26.&&r.height>12.,
                    |m|matches!(m,Message::TreeWorkspaceAction{scope,open:true} if scope.row.id==*space));
                eprintln!("{theme_name}: actual board row page #{space} at {row_bounds:?}");
                send(&mut app,open);assert_eq!(app.active_space,Some(*space));
                send(&mut app,Message::TreeMotionTick(Instant::now()+Duration::from_secs(1)));
                let _=raster(&app,&mut tree,size,1.);
                let view=app.board_viewport.get().unwrap();
                let canvas=geometry(&app,&mut tree,size).0.into_iter().find(|r|(r.width-view.width).abs()<0.1&&(r.height-view.height).abs()<0.1).unwrap();
                let pos=graph_model_to_screen(Point::new(60.,80.),app.board_zoom,app.graph_offset);
                let at=Point::new(canvas.x+pos.x,canvas.y+pos.y);
                for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
                    let mut el=app.main_view();tree.diff(el.as_widget());let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(FONT_UI)));
                    let node=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let mut msgs=vec![];let mut shell=Shell::new(&mut msgs);let mut cb=iced::advanced::clipboard::Null;
                    el.as_widget_mut().on_event(&mut tree,Event::Mouse(e),Layout::new(&node),mouse::Cursor::Available(at),&r,&mut cb,&mut shell,&Rectangle::with_size(size));drop(shell);drop(el);
                    for m in msgs{send(&mut app,m);}
                }
                assert_eq!(Scope::capture(&app).map(|s|(s.board,s.start)),Some((*board,*start)));
                let changes=app.project.as_ref().unwrap().db.connection().total_changes();
                let m=dispatch_menu(&mut app,&mut tree,size);send(&mut app,m);
                let d=app.vn_export.dialog.as_ref().unwrap();
                assert_eq!((d.scope.board,d.scope.start),(*board,*start));assert_eq!(&d.snapshot.space_title,board_name);assert_eq!(&d.snapshot.start_title,card_name);
                let expected=renpy::compile_saved_board(&db,*board,*start,EntryMode::Standalone).unwrap();
                assert_eq!(d.script,expected);
                let request=d.request;
                frame(&app,&mut Tree::empty(),size,1.,&format!("vn-long-scope-{theme_name}"));
                let el=app.main_view();tree.diff(el.as_widget());let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(FONT_UI)));
                let node=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let theme=app.theme();let palette=theme.extended_palette();
                el.as_widget().draw(&tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&Rectangle::with_size(size));
                let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
                for layer in skia.layers(){for item in &layer.text{for text in item.as_slice(){
                    if let RenderedText::Paragraph{paragraph,..}=text{if let Some(p)=paragraph.upgrade(){
                        let content=p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n");
                        let Some(bounds)=text.visible_bounds()else{continue;};let bounds=bounds*item.transformation();
                        if bounds.x>470.&&bounds.x<1030.&&bounds.y>75.&&bounds.y<725.&&content.contains("Одинаковое длинное название"){
                            labels.push((content,bounds,p.buffer().layout_runs().count()));
                        }
                    }}
                }}}
                let mut scroll_targets=Vec::new();
                for (tail,id,full) in [(*board_tail,*board,board_name),(*card_tail,*start,card_name)]{
                    let needle=format!(" · #{id}");
                    let Some((label,bounds,lines))=labels.iter().find(|(t,..)|t.ends_with(&needle)&&t.contains(tail))else{
                        violations.push(format!("{theme_name}: ID #{id} absent in {labels:?}"));continue;
                    };
                    eprintln!("{theme_name} scope #{id}: {label:?} {bounds:?} {lines} line(s)");
                    if !label.contains(tail)||*lines!=1||bounds.x+bounds.width>1016.{
                        violations.push(format!("{theme_name}: scope #{id} hides {tail} or wraps/overflows: {label:?} {bounds:?} {lines} lines"));
                    }
                    // Full title is independently accessible for long compaction.
                    if !labels.iter().any(|(t,..)|t==full){violations.push(format!("{theme_name}: full title for #{id} unavailable"));}
                    scroll_targets.push((*bounds,tail));
                }
                drop(el);
                // Independently scroll both actual bounded title areas; the
                // entire surrounding frame, including save, must stay fixed.
                for (bounds,tail) in scroll_targets{
                    let top=bounds.y+bounds.height+7.;
                    let at=Point::new(bounds.x+200.,top+32.);
                    let before=raster(&app,&mut tree,size,1.);
                    let mut view=app.main_view();tree.diff(view.as_widget());let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(FONT_UI)));
                    let node=view.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let mut msgs=vec![];let mut sh=Shell::new(&mut msgs);let mut cb=iced::advanced::clipboard::Null;
                    for e in [mouse::Event::CursorMoved{position:at},mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:-10000.}}]{
                        view.as_widget_mut().on_event(&mut tree,Event::Mouse(e),Layout::new(&node),mouse::Cursor::Available(at),&r,&mut cb,&mut sh,&Rectangle::with_size(size));
                    }
                    drop(sh);drop(view);
                    for m in msgs{send(&mut app,m);}
                    let after=raster(&app,&mut tree,size,1.);
                    let(mut min_x,mut min_y,mut max_x,mut max_y,mut count)=(1500,800,0,0,0);
                    for (i,(a,b)) in before.data().chunks_exact(4).zip(after.data().chunks_exact(4)).enumerate(){
                        if a!=b{let x=i%1500;let y=i/1500;min_x=min_x.min(x);min_y=min_y.min(y);max_x=max_x.max(x);max_y=max_y.max(y);count+=1;}
                    }
                    eprintln!("{theme_name} {tail}: scroll changed {count} pixels within ({min_x},{min_y})-({max_x},{max_y})");
                    assert!(count>50&&min_x>=480&&max_x<=1017&&min_y as f32>=top-2.&&max_y as f32<=top+66.,"actual title scrolling must not move any other controls");
                    if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){after.save_png(PathBuf::from(dir).join(format!("vn-long-scope-scroll-{theme_name}-{tail}.png"))).unwrap();}
                }
                let m=rendered_click(&app,&mut tree,size,"Сохранить .rpy…",|m|matches!(m,Message::VnExport(Action::Continue(r)) if *r==request));send(&mut app,m);
                frame(&app,&mut Tree::empty(),size,1.,&format!("vn-long-scope-picking-{theme_name}"));
                let output=temp.path().join(format!("{theme_name}.rpy"));send(&mut app,Message::VnExport(Action::Picked(request,Some(output.clone()))));
                let bytes=std::fs::read(&output).unwrap();
                assert_eq!(bytes,expected.text.as_bytes());assert!(expected.text.contains(marker)&&!expected.text.contains("WRONG_UNREACHABLE_ZZ"));
                assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),changes,"export must neither save nor mutate project");
                if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){std::fs::write(PathBuf::from(dir).join(format!("vn-long-scope-{theme_name}.rpy")),bytes).unwrap();}
            }
            assert_eq!(cases.iter().map(|(space,board,..)|(db.get_page(*space).unwrap(),db.list_board_cards(*board).unwrap(),db.list_board_connections(*board).unwrap(),db.list_story_variables(*board).unwrap())).collect::<Vec<_>>(),before);
            assert_eq!(db.get_page(chapter).unwrap(),manuscript);
            assert!(violations.is_empty(),"actual Ren’Py preview usability defects: {violations:#?}");
        });
    }

    #[test]
    fn write_script_refuses_wrong_extension_and_existing_file(){
        let temp=tempfile::tempdir().unwrap();
        let wrong=temp.path().join("story.txt");assert!(write_script(&wrong,"test").is_err());assert!(!wrong.exists());
        let existing=temp.path().join("Story.RPY");std::fs::write(&existing,b"untouched").unwrap();
        assert!(write_script(&existing,"other").is_err());assert_eq!(std::fs::read(&existing).unwrap(),b"untouched");
        let wanted=temp.path().join("story.rpy");write_script(&wanted,"# generated\n").unwrap();
        assert_eq!(std::fs::read_to_string(&wanted).unwrap(),"# generated\n");
    }
    mod audit68 { use super::*; include!("vn_export_localized_tests.rs"); include!("vn_warning_gutter_tests.rs"); }

}
