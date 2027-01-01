//! Floating publication workspace. A serial worker owns the immutable saved
//! snapshot, actual local fonts and one prepared print layout. Numeric typing
//! never paginates; Apply replaces the snapshot, page navigation is lazy.
use super::{App,FloatKind,Message,RowKind,FONT_UI,FONT_SMALL,ui_btn_style,input_style,combo_style,combo_menu_style,pal_muted,pal_panel,pal_panel_alt,pal_text,pal_border,pal_accent,hline,ImageHandle};
use iced::{Background,Border,Color,Element,Length,Task,Theme};
use crate::i18n_catalog::{UiKey,t,f,tr,localized_text as ltext};
use crate::i18n_notice::{Kind as NoticeKind,Arg};
use iced::widget::{button,checkbox,column,container,horizontal_space,pick_list,row,scrollable,text,text_input,Image};
use std::{collections::HashMap,fmt,path::PathBuf,sync::{Arc,atomic::{AtomicBool,Ordering},mpsc}};
use iced::futures::channel::oneshot;
use writer_world_core::{ProjectDatabase,publication::{MarginsMm,PaperFormat,PrintConfig,PublicationScope}};
use writer_world_pdf::{FontSet,PreparedPublication,PreviewFrame,PrintWorldLinks,prepare_project_with_world_links,write_new_pdf_cancellable};


// The default Russian/Latin path is preserved. CJK controls use the same
// family/fallback shaping as the translated text widgets.
pub(super) fn export_control_shaping()->iced::widget::text::Shaping{
    use crate::i18n::Locale;
    if matches!(crate::i18n_catalog::current_locale(),Locale::ZhHans|Locale::Ja){iced::widget::text::Shaping::Advanced}else{iced::widget::text::Shaping::Basic}
}
pub(super) fn export_control_font()->iced::Font{
    use crate::i18n::Locale;
    #[cfg(target_os="windows")]let font=match crate::i18n_catalog::current_locale(){Locale::ZhHans=>Some("Microsoft YaHei UI"),Locale::Ja=>Some("Yu Gothic UI"),_=>None};
    #[cfg(not(target_os="windows"))]let font=match crate::i18n_catalog::current_locale(){Locale::ZhHans=>Some("Noto Sans CJK SC"),Locale::Ja=>Some("Noto Sans CJK JP"),_=>None};
    font.map(iced::Font::with_name).unwrap_or(iced::Font::DEFAULT)
}

const WIDTH:f32=790.;
// The left PDF rail is 320px; reserve the native picker arrow/padding
// and scrollbar, so even long row labels stay within its actual paint area.
const PDF_SCOPE_LABEL_W:f32=280.;
const PREVIEW_W:u32=380;
const PREVIEW_H:u32=520;
const WORLD_LINK_LABEL:&str="Печатать ссылки на объекты мира как текст";

// Iced's actual Checkbox uses its own embedded CHECKMARK_ICON/font rather
// than a Unicode tick rendered in the ordinary text font (missing glyph on
// some Linux/Windows fonts). Match the application's neutral/accent palette.
fn print_checkbox_style(_: &Theme,status:checkbox::Status)->checkbox::Style{
    let (checked,hover,disabled)=match status{
        checkbox::Status::Active{is_checked}=>(is_checked,false,false),
        checkbox::Status::Hovered{is_checked}=>(is_checked,true,false),
        checkbox::Status::Disabled{is_checked}=>(is_checked,false,true),
    };
    let accent=pal_accent();
    let contrast=if 0.2126*accent.r+0.7152*accent.g+0.0722*accent.b>0.56{Color::BLACK}else{Color::WHITE};
    checkbox::Style{
        background:Background::Color(if checked{accent}else if hover{pal_panel_alt()}else{pal_panel()}),
        icon_color:contrast,
        border:Border{color:if checked{accent}else{pal_border()},width:1.,radius:3.0.into()},
        text_color:Some(if disabled{pal_muted()}else{pal_text()}),
    }
}


#[derive(Debug,Clone,PartialEq,Eq)]
pub(super) struct ScopeChoice{pub(super) scope:PublicationScope,pub(super) label:String}
impl fmt::Display for ScopeChoice{fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str(&self.label)}}
/// A native PickList shares one style across all of its rows and the
/// selected value. Include authored CJK, not just the interface language;
/// otherwise the default Basic path displays missing glyphs in RU/EN/ES.
#[derive(Clone,Copy)]
pub(super) struct ScopePickerStyle{
    pub(super) font:iced::Font,
    pub(super) shaping:iced::widget::text::Shaping,
}
impl ScopePickerStyle{
    fn for_choices(scopes:&[ScopeChoice])->Self{
        let shaping=if scopes.iter().any(|c|crate::board_cards::contains_cjk(&c.label)){
            iced::widget::text::Shaping::Advanced
        }else{export_control_shaping()};
        Self{font:export_control_font(),shaping}
    }
    fn width(self,value:&str)->f32{
        // Same native Iced picker parameters and bounded measured-text cache
        // as the page-link picker. No change to its behavior or options.
        App::page_picker_width_styled(value,self.font,self.shaping)
    }
}

/// Existing compact chapter labels are retained whenever they fit the
/// actual shared PickList shaping. If another row forced Advanced shaping
/// and changed the width, shorten only that label, keeping its ID and useful
/// final word when it fits.
fn fit_chapter_scope(value:&str,suffix:&str,available:f32,style:ScopePickerStyle)->String{
    let room=(available-style.width(suffix)).max(0.);
    let normalized=value.chars().take(512).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    let tail=value.split_whitespace().last().unwrap_or("");
    let tail=if !tail.is_empty()&&tail.chars().take(65).count()<=64&&style.width(&format!("… {tail}"))<=room{
        format!(" {tail}")
    }else{String::new()};
    let starts:Vec<_>=normalized.char_indices().map(|(i,_)|i).chain([normalized.len()]).collect();
    let make=|i:usize|format!("{}…{tail}{suffix}",normalized[..starts[i]].trim_end());
    let(mut lo,mut hi)=(0,starts.len()-1);
    while lo<hi{
        let mid=(lo+hi+1)/2;
        if style.width(&make(mid))<=available{lo=mid;}else{hi=mid-1;}
    }
    make(lo)
}

// Prefer the end of a long folder breadcrumb (the actual leaf and its
// nearest parents), not a repeated root prefix. Keep the stable ID and
// original path separately; label compaction must not influence scope lookup.
fn scope_label(value:&str,scope:PublicationScope,duplicate:bool,available:f32,style:ScopePickerStyle)->String{
    let id=match scope{PublicationScope::All=>return value.to_owned(),PublicationScope::Chapter(id)|PublicationScope::Folder(id)=>id};
    let ordinary=crate::navigation::page_title(value,id,available,duplicate);
    let suffix=format!(" · #{id}");
    let fits=style.width(&ordinary)<=available;
    if !matches!(scope,PublicationScope::Folder(_)){
        return if fits{ordinary}else{fit_chapter_scope(value,&suffix,available,style)};
    }
    if fits&&(ordinary==value||ordinary==format!("{value}{suffix}")){return ordinary;}
    let prefix=t(UiKey::ExportFolderPrefix);
    let path=value.strip_prefix(prefix).unwrap_or(value);
    // Limit the measured suffix to the final display-relevant characters.
    // The full untruncated breadcrumb is shown below the selected option.
    let mut tail:Vec<char>=path.chars().rev().take(512).collect();
    tail.reverse();
    let tail=tail.into_iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    let starts:Vec<_>=tail.char_indices().map(|(i,_)|i).chain([tail.len()]).collect();
    let make=|i:usize|format!("{prefix}…{}{}",tail[starts[i]..].trim_start(),suffix);
    let(mut lo,mut hi)=(0,starts.len()-1);
    while lo<hi{
        let mid=(lo+hi)/2;
        if style.width(&make(mid))<=available{hi=mid;}else{lo=mid+1;}
    }
    make(lo)
}
// Both manuscript exporters and PDF use the same source scope choices and
// identity-preserving display compaction. Only their measured width differs.
pub(super) fn compact_scope_choices(mut scopes:Vec<ScopeChoice>,available:f32)->(Vec<ScopeChoice>,HashMap<i64,String>,ScopePickerStyle){
    // Select the shared style from untruncated names, including a CJK
    // breadcrumb whose visible compact label might later lose those glyphs.
    let style=ScopePickerStyle::for_choices(&scopes);
    let mut counts=HashMap::<String,usize>::new();
    for s in &scopes{*counts.entry(s.label.clone()).or_default()+=1;}
    let mut full_scope_labels=HashMap::new();
    for s in &mut scopes{
        if let PublicationScope::Chapter(id)|PublicationScope::Folder(id)=s.scope{
            let duplicate=counts.get(&s.label).copied().unwrap_or(0)>1;
            let shown=scope_label(&s.label,s.scope,duplicate,available,style);
            if shown!=s.label&&shown!=format!("{} · #{id}",s.label){
                full_scope_labels.insert(id,s.label.clone());
            }
            s.label=shown;
        }
    }
    (scopes,full_scope_labels,style)
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(super) struct FormatChoice(PaperFormat,crate::i18n::Locale);
impl fmt::Display for FormatChoice{fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{
    let (w,h)=self.0.size_mm();
    f.write_str(&crate::i18n_catalog::format(self.1,UiKey::PdfFormatDimensions,&[("p0",&format!("{:?}",self.0)),("w",&format!("{w:.1}")),("h",&format!("{h:.1}"))]).map_err(|_|fmt::Error)?)
}}
#[derive(Debug,Clone,Copy)]
pub(super) enum Field{Top,Bottom,Left,Right,Gutter,First,Footer}
#[derive(Debug,Clone)]
pub(super) enum Action{
    Open,Close,Save,Apply,ChooseFormat(FormatChoice),ChooseScope(ScopeChoice),PresetA4,PresetA5,
    Field(Field,String),Mirror,Numbers,WorldLinksAsText(bool),Prev,Next,Export,Picked(u64,Option<PathBuf>),CancelWork,
    Completed(u64,u64,Result<Reply,String>),
}
#[derive(Debug,Clone)]
pub(super) enum Reply{Frame(u64,Arc<PreviewFrame>),Saved(PathBuf,usize),ExportFailed(u64,String),PageFailed(u64,String)}
#[derive(Clone)]
struct Draft{
    format:PaperFormat,scope:ScopeChoice,top:String,bottom:String,left:String,right:String,gutter:String,first:String,footer:String,
    mirror:bool,numbers:bool,world_links_as_text:bool,
}
impl Draft{
    fn with_preset(c:PrintConfig,scope:ScopeChoice,footer:String)->Self{
        Self{format:c.format,scope,top:c.margins.top.to_string(),bottom:c.margins.bottom.to_string(),left:c.margins.left.to_string(),
            right:c.margins.right.to_string(),gutter:c.gutter_mm.to_string(),first:c.first_page_number.to_string(),footer,mirror:c.mirror,numbers:c.page_numbers,world_links_as_text:false}
    }
    fn config(&self)->Result<PrintConfig,String>{
        let parse=|name:&str,s:&str|s.trim().replace(',',".").parse::<f32>().map_err(|_|f(UiKey::PdfNumericPrompt,&[("name",name)]));
        let c=PrintConfig{format:self.format,
            margins:MarginsMm{top:parse(t(UiKey::PdfFieldTop),&self.top)?,bottom:parse(t(UiKey::PdfFieldBottom),&self.bottom)?,left:parse(t(UiKey::PdfFieldLeft),&self.left)?,right:parse(t(UiKey::PdfFieldRight),&self.right)?},
            mirror:self.mirror,gutter_mm:parse(t(UiKey::PdfFieldBinding),&self.gutter)?,page_numbers:self.numbers,
            first_page_number:if self.numbers{self.first.trim().parse::<u32>().map_err(|_|t(UiKey::PdfFirstPagePrompt))?}else{1}};
        c.validate().map_err(|e|crate::i18n_core_error::core_error_arg(&e).render(crate::i18n_catalog::current_locale()))?;
        if self.numbers&&self.footer.trim().is_empty(){return Err(t(UiKey::PdfSpecifyPageNumberTypeface).into());}
        Ok(c)
    }
}
struct Frame{
    handle:ImageHandle,index:usize,total:usize,number:Option<u32>,width:u32,height:u32,pt_w:f32,pt_h:f32,
}
impl Frame{
    fn new(f:&PreviewFrame)->Self{Self{handle:ImageHandle::from_rgba(f.width_px,f.height_px,f.rgba.clone()),
        index:f.sheet_index,total:f.total,number:f.page_number,width:f.width_px,height:f.height_px,pt_w:f.width_pt,pt_h:f.height_pt}}
}
struct Dialog{
    id:u64,epoch:u64,path:PathBuf,draft:Draft,scopes:Vec<ScopeChoice>,ready:Option<u64>,frame:Option<Frame>,status:String,
    dirty_required:bool,picking:bool,pick_request:Option<(u64,u64)>,busy:bool,close_when_cancelled:bool,
    full_scope_labels:HashMap<i64,String>,
    scope_style:ScopePickerStyle,
}
impl Dialog{
    fn invalidate(&mut self){self.ready=None;self.frame=None;self.status=t(UiKey::PdfRefreshPreviewPrompt).into();}
}
enum Request{
    Prepare{session:u64,path:PathBuf,scope:PublicationScope,config:PrintConfig,footer:String,world_links:PrintWorldLinks},
    Page{session:u64,index:usize},
    Export{session:u64,path:PathBuf},
    Reset,
}
struct Work{
    request:Request,cancel:Arc<AtomicBool>,reply:Option<oneshot::Sender<Result<Reply,String>>>,locale:crate::i18n::Locale,
}
struct WorkerPrepared{session:u64,publication:PreparedPublication}
fn pdf_error_arg(error:&(dyn std::error::Error+'static))->Arg{
    if let Some(d)=error.downcast_ref::<writer_world_pdf::PdfDiagnostic>(){
        if let Some(key)=UiKey::from_code(d.code){
            let mut args=d.args.iter().map(|(name,value)|(*name,Arg::literal(value.clone()))).collect::<Vec<_>>();
            if let Some((name,inner))=&d.nested{args.push((*name,pdf_error_arg(inner.as_ref())));}
            return Arg::catalog(key,args);
        }
    }
    if let Some(e)=error.downcast_ref::<writer_world_core::Error>(){return crate::i18n_core_error::core_error_arg(e);}
    Arg::literal(error.to_string())
}

// Retry a failed font lookup from a fresh installed-font index. Keep the
// immutable resolved faces of every successful prepared preview, so regular
// navigation and saves still use precisely the same fonts.
fn font_resolution_failed(error:&(dyn std::error::Error+'static))->bool{
    error.downcast_ref::<writer_world_pdf::PdfDiagnostic>().is_some_and(|d|
        matches!(d.code,"PdfMissingFontStyle"|"PdfCjkFontUnavailable"|"PdfCjkGlyphUnavailable"|"PdfMissingGlyph"|"PdfFontEmbeddingFailed")
            ||d.nested.as_ref().is_some_and(|(_,inner)|font_resolution_failed(inner.as_ref())))
}

fn worker(rx:mpsc::Receiver<Work>,mut load_fonts:impl FnMut()->writer_world_pdf::PdfResult<FontSet>){
    let mut fonts:Option<FontSet>=None;
    let mut ready:Option<WorkerPrepared>=None;
    for job in rx{
        let _locale=crate::i18n_catalog::enter(job.locale);
        let cancel=||job.cancel.load(Ordering::Acquire);
        let result=match job.request{
            Request::Reset=>{ready=None;fonts=None;continue;},
            Request::Prepare{session,path,scope,config,footer,world_links}=>{
                ready=None;
                let mut refresh_fonts=false;
                let prepared=(||->Result<Reply,String>{
                    if cancel(){return Err(t(UiKey::PdfCancelled).into());}
                    if fonts.is_none(){fonts=Some(load_fonts().map_err(|e|pdf_error_arg(e.as_ref()).render(job.locale))?);}
                    let fonts=fonts.as_ref().unwrap();
                    let db=ProjectDatabase::open_read_only(path).map_err(|e|crate::i18n_core_error::core_error_arg(&e).render(job.locale))?;
                    let publication=prepare_project_with_world_links(&db,scope,config,fonts,&footer,world_links).map_err(|e|{
                        refresh_fonts=font_resolution_failed(e.as_ref());
                        pdf_error_arg(e.as_ref()).render(job.locale)
                    })?;
                    drop(db);
                    if cancel(){return Err(t(UiKey::PdfCancelled).into());}
                    let frame=publication.preview_page(0,fonts,PREVIEW_W,PREVIEW_H).map_err(|e|{
                        refresh_fonts=font_resolution_failed(e.as_ref());
                        pdf_error_arg(e.as_ref()).render(job.locale)
                    })?;
                    if cancel(){return Err(t(UiKey::PdfCancelled).into());}
                    ready=Some(WorkerPrepared{session,publication});
                    Ok(Reply::Frame(session,Arc::new(frame)))
                })();
                if refresh_fonts{fonts=None;}
                prepared
            },
            Request::Page{session,index}=>{
                (||->Result<Reply,String>{
                    let p=ready.as_ref().filter(|p|p.session==session).ok_or(t(UiKey::PdfPreviewOutdated))?;
                    let f=fonts.as_ref().ok_or(t(UiKey::PdfFontsNotPrepared))?;
                    // A page-only failure never replaces the prepared snapshot.
                    let result=(||->Result<Reply,String>{
                        if cancel(){return Err(t(UiKey::PdfCancelled).into());}
                        let frame=p.publication.preview_page(index,f,PREVIEW_W,PREVIEW_H).map_err(|e|pdf_error_arg(e.as_ref()).render(job.locale))?;
                        if cancel(){return Err(t(UiKey::PdfCancelled).into());}
                        Ok(Reply::Frame(session,Arc::new(frame)))
                    })();
                    Ok(result.unwrap_or_else(|error|Reply::PageFailed(session,error)))
                })()
            },
            Request::Export{session,path}=>{
                (||->Result<Reply,String>{
                    let p=ready.as_ref().filter(|p|p.session==session).ok_or(t(UiKey::PdfPreviewOutdated))?;
                    let f=fonts.as_ref().ok_or(t(UiKey::PdfFontsNotPrepared))?;
                    // The prepared snapshot is valid and stays in the worker.
                    // A save-only failure must not invalidate it or the shown page.
                    let result=(||->Result<Reply,String>{
                        if path.symlink_metadata().is_ok(){return Err(t(UiKey::ExportFileExists).into());}
                        if !path.extension().is_some_and(|s|s.eq_ignore_ascii_case("pdf")){return Err(t(UiKey::PdfRequiredExtension).into());}
                        let bytes=p.publication.export(f,cancel).map_err(|e|pdf_error_arg(e.as_ref()).render(job.locale))?;
                        write_new_pdf_cancellable(&path,&bytes,cancel).map_err(|e|pdf_error_arg(e.as_ref()).render(job.locale))?;
                        Ok(Reply::Saved(path,bytes.len()))
                    })();
                    Ok(result.unwrap_or_else(|error|Reply::ExportFailed(session,error)))
                })()
            },
        };
        if let Some(reply)=job.reply{let _=reply.send(result);}
    }
}
pub(super) struct State{
    dialog:Option<Dialog>,pub(super) pos:Option<(f32,f32)>,next:u64,
    worker:Option<mpsc::Sender<Work>>,pending:Option<(u64,Arc<AtomicBool>,Option<(u64,usize)>)>,
}
impl Default for State{
    fn default()->Self{Self{dialog:None,pos:None,next:0,worker:None,pending:None}}
}
impl State{
    pub(super) fn open(&self)->bool{self.dialog.is_some()}
    pub(super) fn opening_request(&self)->Option<u64>{self.dialog.as_ref().map(|d|d.id)}
    pub(super) fn reset(&mut self){
        if let Some((_,flag,_))=self.pending.take(){flag.store(true,Ordering::Release);}
        self.dialog=None;
        if let Some(sender)=&self.worker{let _=sender.send(Work{request:Request::Reset,cancel:Arc::new(AtomicBool::new(false)),reply:None,locale:crate::i18n_catalog::current_locale()});}
    }
    fn next_id(&mut self)->u64{self.next=self.next.wrapping_add(1);self.next}
    fn send(&mut self,dialog_id:u64,request:Request)->Task<Message>{
        // Only one user job can be outstanding per panel. Reset/next open are
        // serialized by the same worker even if a closed preview is finishing.
        if self.pending.is_some(){return Task::none();}
        if self.worker.is_none(){
            let (send,recv)=mpsc::channel();
            if let Err(e)=std::thread::Builder::new().name("ww-publication".into()).spawn(move||worker(recv,||FontSet::load_local(None))){
                if let Some(d)=&mut self.dialog{d.status=f(UiKey::PdfOpenPreviewFailed,&[("e",&e.to_string())]);d.busy=false;}
                return Task::none();
            }
            self.worker=Some(send);
        }
        let page=match &request{Request::Page{session,index}=>Some((*session,*index)),_=>None};
        let job_id=self.next_id();let cancel=Arc::new(AtomicBool::new(false));
        let (reply,receive)=oneshot::channel();
        if self.worker.as_ref().unwrap().send(Work{request,cancel:cancel.clone(),reply:Some(reply),locale:crate::i18n_catalog::current_locale()}).is_err(){
            self.worker=None;
            if let Some(d)=&mut self.dialog{d.status=t(UiKey::PdfPreviewInterrupted).into();d.busy=false;d.ready=None;d.frame=None;}
            return Task::none();
        }
        self.pending=Some((job_id,cancel,page));
        let interrupted=t(UiKey::PdfWorkInterrupted);
        Task::perform(async move{receive.await.unwrap_or_else(|_|Err(interrupted.into()))},
            move|r|Message::Publication(Action::Completed(dialog_id,job_id,r)))
    }
}
impl App{
    pub(super) fn publication_scope_choices(&self)->Vec<ScopeChoice>{
        let mut v=vec![ScopeChoice{scope:PublicationScope::All,label:t(UiKey::ExportWholeProject).into()}];
        if let Some(project)=&self.project{
            if let Some(row)=self.pages.iter().find(|r|r.id==project.page_id&&r.kind==RowKind::Page){
                v.push(ScopeChoice{scope:PublicationScope::Chapter(row.id),label:f(UiKey::PdfCurrentChapter,&[("p0",&row.title)])});
            }
        }
        for r in self.pages.iter().filter(|r|r.kind==RowKind::Folder){
            let mut labels=vec![r.title.clone()];let mut parent=r.parent_id;let mut limit=self.pages.len();
            while let Some(p)=parent{
                if limit==0{break;}limit-=1;
                let Some(row)=self.pages.iter().find(|r|r.id==p)else{break;};
                labels.push(row.title.clone());parent=row.parent_id;
            }
            labels.reverse();v.push(ScopeChoice{scope:PublicationScope::Folder(r.id),label:f(UiKey::ExportFolder,&[("p0",&labels.join(" / "))])});
        }v
    }
    pub(super) fn publication_dirty(&self)->bool{
        self.editor_dirty_since.is_some()||self.page_conflict_needed||self.page_recovery_needed
    }
    fn publication_apply(&mut self)->Task<Message>{
        let dirty=self.publication_dirty();
        let Some(d)=&mut self.publication.dialog else{return Task::none();};
        if d.busy||d.picking{return Task::none();}
        if dirty {
            d.dirty_required=true; d.invalidate();d.status=t(UiKey::PdfSaveChangesForLayout).into();return Task::none();
        }
        d.dirty_required=false;
        if d.epoch!=self.image_project_epoch||!self.project.as_ref().is_some_and(|p|p.db.path()==d.path){self.publication.reset();return Task::none();}
        let config=match d.draft.config(){Ok(c)=>c,Err(e)=>{d.invalidate();d.status=e;return Task::none();}};
        let id=d.id;let path=d.path.clone();let scope=d.draft.scope.scope;let footer=d.draft.footer.trim().to_owned();
        let world_links=if d.draft.world_links_as_text{PrintWorldLinks::AsText}else{PrintWorldLinks::Strict};
        d.ready=None;d.frame=None;d.busy=true;d.status=t(UiKey::PdfPreparingPrintSheets).into();
        let session=self.publication.next_id();
        self.publication.send(id,Request::Prepare{session,path,scope,config,footer,world_links})
    }
    pub(super) fn publication_action(&mut self,a:Action)->Task<Message>{
        match a{
            Action::Open=>{
                self.menu_open=None;
                if self.pending_export.is_some(){self.set_notice_label(NoticeKind::General,UiKey::PdfFinishJsonPicker);return Task::none();}
                if self.publication.open()||self.creation_draft.is_some()||self.object_rename.is_some()||self.pending_tree_delete.is_some()
                    ||self.pending_world_delete.is_some()||self.shortcuts_open||self.inline_name_open()||self.map_studio.removal_guard.is_some(){return Task::none();}
                let Some(project)=&self.project else{return Task::none();};
                let path=project.db.path().to_path_buf();
                let (scopes,full_scope_labels,scope_style)=compact_scope_choices(self.publication_scope_choices(),PDF_SCOPE_LABEL_W);let scope=scopes[0].clone();
                let footer=if cfg!(target_os="windows"){"Arial"}else{"Noto Serif"}.to_owned();
                let id=self.publication.next_id();let dirty=self.publication_dirty();
                self.publication.dialog=Some(Dialog{id,epoch:self.image_project_epoch,path,draft:Draft::with_preset(PrintConfig::document_a4(),scope,footer),
                    scopes,ready:None,frame:None,status:String::new(),dirty_required:dirty,picking:false,pick_request:None,busy:false,close_when_cancelled:false,full_scope_labels,scope_style});
                return self.publication_apply();
            },
            Action::Close=>{
                if let Some(d)=&mut self.publication.dialog{
                    if d.busy{
                        if let Some((_,flag,_))=&self.publication.pending{flag.store(true,Ordering::Release);}
                        d.close_when_cancelled=true;d.status=t(UiKey::PdfCancelling).into();return Task::none();
                    }
                }
                self.publication.reset();if self.float_drag.is_some_and(|(k,_)|k==FloatKind::Publication){self.float_drag=None;}
            },
            Action::Save=>{
                if self.publication.dialog.as_ref().is_some_and(|d|!d.busy&&!d.picking){
                    // Only the explicit manuscript save flow, never a hidden
                    // save-all of unrelated world/board/map drafts.
                    if self.save_project(){return self.publication_apply();}
                    let display=self.display_notice(&self.status);if let Some(d)=&mut self.publication.dialog{d.status=display;}
                }
            },
            Action::Apply=>return self.publication_apply(),
            Action::Completed(dialog_id,job_id,result)=>{
                if !self.publication.pending.as_ref().is_some_and(|(id,_,_)|*id==job_id)
                    || !self.publication.dialog.as_ref().is_some_and(|d|d.id==dialog_id){return Task::none();}
                let (_,flag,page)=self.publication.pending.take().unwrap();
                let Some(d)=&mut self.publication.dialog else{return Task::none();};
                if d.epoch!=self.image_project_epoch||!self.project.as_ref().is_some_and(|p|p.db.path()==d.path){self.publication.reset();return Task::none();}
                d.busy=false;
                if d.close_when_cancelled{
                    if let Ok(Reply::Saved(path,_))=&result{self.set_notice(NoticeKind::General,UiKey::PdfSavedPath,&[("p0",&path.display().to_string())]);}
                    self.publication.reset();return Task::none();
                }
                match result{
                    Ok(Reply::Frame(session,frame))=>{
                        if let Some((expected,index))=page {
                            if d.ready!=Some(expected)||session!=expected||frame.sheet_index!=index||d.frame.is_none(){d.invalidate();return Task::none();}
                            // Cancel may race with an already computed result. Keep the
                            // last *visible* sheet and the same prepared save scope.
                            if flag.load(Ordering::Acquire){d.status=t(UiKey::PdfNavigationCancelled).into();return Task::none();}
                        }
                        d.frame=Some(Frame::new(&frame));d.status=if d.draft.world_links_as_text{t(UiKey::PdfPreviewReadyLinksText)}else{t(UiKey::PdfPreviewReady)}.into();
                        d.ready=Some(session);
                    },
                    Ok(Reply::Saved(path,n))=>{self.set_notice(NoticeKind::General,UiKey::PdfSavedSize,&[("p0",&path.display().to_string()),("p1",&(n/1024).to_string())]);self.publication.reset();},
                    Ok(Reply::ExportFailed(session,error))=>{
                        if d.ready==Some(session)&&d.frame.is_some(){d.status=error;}
                        else{d.invalidate();}
                    },
                    Ok(Reply::PageFailed(session,error))=>{
                        if page.is_some_and(|(expected,_)|expected==session)&&d.ready==Some(session)&&d.frame.is_some(){d.status=error;}
                        else{d.invalidate();}
                    },
                    Err(e)=>{d.status=e;d.ready=None;d.frame=None;}
                }
            },
            Action::Picked(request,path)=>{
                let Some(d)=&mut self.publication.dialog else{return Task::none();};
                let Some((expected,session))=d.pick_request else{return Task::none();};
                if request!=expected||!d.picking||d.ready!=Some(session)||d.epoch!=self.image_project_epoch{return Task::none();}
                d.picking=false;d.pick_request=None;
                let Some(path)=path else{d.status=t(UiKey::PdfSaveCancelled).into();return Task::none();};
                d.busy=true;d.status=t(UiKey::PdfCreating).into();let id=d.id;
                return self.publication.send(id,Request::Export{session,path});
            },
            other=>{
                let Some(d)=&mut self.publication.dialog else{return Task::none();};
                if matches!(other,Action::CancelWork){
                    if let Some((_,flag,_))=&self.publication.pending{flag.store(true,Ordering::Release);d.status=t(UiKey::PdfCancelling).into();}
                    return Task::none();
                }
                if d.busy||d.picking{return Task::none();}
                match other{
                    Action::ChooseFormat(choice)=>{d.draft.format=choice.0;d.invalidate();},
                    Action::ChooseScope(scope)=>{d.draft.scope=scope;d.invalidate();},
                    Action::PresetA4|Action::PresetA5=>{
                        let c=if matches!(other,Action::PresetA4){PrintConfig::document_a4()}else{PrintConfig::book_a5()};
                        let world_links_as_text=d.draft.world_links_as_text;
                        d.draft=Draft::with_preset(c,d.draft.scope.clone(),d.draft.footer.clone());
                        d.draft.world_links_as_text=world_links_as_text;d.invalidate();
                    },
                    Action::Field(field,value)=>{
                        match field{Field::Top=>d.draft.top=value,Field::Bottom=>d.draft.bottom=value,Field::Left=>d.draft.left=value,
                            Field::Right=>d.draft.right=value,Field::Gutter=>d.draft.gutter=value,Field::First=>d.draft.first=value,Field::Footer=>d.draft.footer=value}
                        d.invalidate();
                    },
                    Action::Mirror=>{d.draft.mirror=!d.draft.mirror;d.invalidate();},
                    Action::Numbers=>{d.draft.numbers=!d.draft.numbers;d.invalidate();},
                    Action::WorldLinksAsText(on)=>{if d.draft.world_links_as_text!=on{d.draft.world_links_as_text=on;d.invalidate();}},
                    Action::Prev|Action::Next=>{
                        let Some(session)=d.ready else{return Task::none();};
                        let Some(frame)=&d.frame else{return Task::none();};
                        let target=if matches!(other,Action::Prev){frame.index.saturating_sub(1)}else{(frame.index+1).min(frame.total.saturating_sub(1))};
                        if target==frame.index{return Task::none();}
                        d.busy=true;d.status=t(UiKey::PdfPreparingSheet).into();let id=d.id;
                        return self.publication.send(id,Request::Page{session,index:target});
                    },
                    Action::Export=>{
                        let Some(session)=d.ready.filter(|_|d.frame.is_some()) else{return Task::none();};
                        let request=self.publication.next_id();
                        let d=self.publication.dialog.as_mut().unwrap();
                        d.picking=true;d.pick_request=Some((request,session));
                        let locale=self.settings.language;
                        self.dialog_task=Some(super::project_creation::pick_save_dialog_with(self.main_window_id,move||rfd::AsyncFileDialog::new()
                            .set_title(tr(locale,UiKey::PdfSavePublication)).add_filter("PDF",&["pdf"]).set_file_name("WorldWriter.pdf"))
                            .map(move|path|Message::Publication(Action::Picked(request,path))));
                    },
                    _=>(),
                }
            }
        }
        Task::none()
    }
    pub(super) fn publication_window(&self)->Option<Element<'_,Message>>{
        let d=self.publication.dialog.as_ref()?;
        let enabled=!d.busy&&!d.picking;
        let action=|a|Message::Publication(a);
        let cmd=|label:&'static str,a:Action,on:bool|{
            button(ltext(label).size(FONT_UI)).padding([5.,8.]).style(ui_btn_style(on&&enabled)).on_press_maybe(enabled.then(||action(a)))
        };
        let field=|label:&'static str,value:&str,which:Field|{
            let input=text_input("",value).padding([5.,7.]).style(input_style).width(Length::Fixed(74.));
            // Do not register an active input while the reducer would ignore it.
            // The reducer still guards queued events during preparation/picking.
            let input=if enabled{input.on_input(move|s|Message::Publication(Action::Field(which,s)))}
                else{input.style(|theme,status|{let mut s=input_style(theme,status);s.value=pal_muted();s})};
            row![ltext(label).size(FONT_SMALL).width(Length::Fill),input].align_y(iced::Alignment::Center).spacing(6)
        };
        let formats=PaperFormat::ALL.into_iter().map(|paper|FormatChoice(paper,self.settings.language)).collect::<Vec<_>>();
        // A disabled, read-only control retains the selected value but cannot
        // open a picker or emit a change while the snapshot worker is busy.
        let format:Element<'_,Message>=if enabled{
            pick_list(formats,Some(FormatChoice(d.draft.format,self.settings.language)),|f|Message::Publication(Action::ChooseFormat(f))).width(Length::Fill).text_shaping(export_control_shaping()).font(export_control_font()).style(combo_style).menu_style(combo_menu_style).into()
        }else{button(ltext(FormatChoice(d.draft.format,self.settings.language).to_string())).width(Length::Fill).padding(5.).style(ui_btn_style(false)).into()};
        let scope:Element<'_,Message>=if enabled{
            pick_list(d.scopes.clone(),Some(d.draft.scope.clone()),|s|Message::Publication(Action::ChooseScope(s))).width(Length::Fill).text_size(FONT_UI).text_shaping(d.scope_style.shaping).font(d.scope_style.font).style(combo_style).menu_style(combo_menu_style).into()
        }else{button(ltext(d.draft.scope.to_string()).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).padding(5.).style(ui_btn_style(false)).into()};
        let mut left=column![
            row![cmd(t(UiKey::PdfA4Document),Action::PresetA4,!d.draft.mirror&&d.draft.format==PaperFormat::A4),cmd(t(UiKey::PdfA5Book),Action::PresetA5,d.draft.mirror&&d.draft.format==PaperFormat::A5)].spacing(6),
            ltext(t(UiKey::PdfSheetFormat)).size(FONT_SMALL),
            format,
            ltext(t(UiKey::PdfPublicationScope)).size(FONT_SMALL),
            scope,
        ].spacing(6).width(Length::Fixed(320.));
        let full=match d.draft.scope.scope{
            PublicationScope::All=>None,
            PublicationScope::Chapter(id)|PublicationScope::Folder(id)=>d.full_scope_labels.get(&id),
        };
        if let Some(full)=full{
            // The one-line picker and its disabled/busy counterpart always
            // keep their size. Show the untruncated path only when needed;
            // it is independently bounded so the rest of the form stays usable.
            let details=container(ltext(full.clone()).size(FONT_SMALL).width(Length::Fill)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph))
                .padding(iced::Padding{top:0.,right:12.,bottom:0.,left:0.});
            left=left.push(ltext(t(UiKey::ExportFullPathLabel)).size(FONT_SMALL).color(pal_muted()))
                .push(container(scrollable(details).height(Length::Shrink).width(Length::Fill)).max_height(64.));
        }
        left=left.push(hline()).push(ltext(t(UiKey::PdfMarginsMm)).size(FONT_UI))
            .push(field(t(UiKey::PdfMarginTop),&d.draft.top,Field::Top))
            .push(field(t(UiKey::PdfMarginBottom),&d.draft.bottom,Field::Bottom))
            .push(field(if d.draft.mirror{t(UiKey::PdfMarginInner)}else{t(UiKey::PdfMarginLeft)},&d.draft.left,Field::Left))
            .push(field(if d.draft.mirror{t(UiKey::PdfMarginOuter)}else{t(UiKey::PdfMarginRight)},&d.draft.right,Field::Right))
            .push(field(t(UiKey::PdfGutter),&d.draft.gutter,Field::Gutter))
            .push(checkbox(t(UiKey::PdfMirrorMargins),d.draft.mirror).size(16).spacing(8).text_size(FONT_SMALL).width(Length::Fill)
                .text_shaping(export_control_shaping()).font(export_control_font()).style(print_checkbox_style).on_toggle_maybe(enabled.then_some(|_|Message::Publication(Action::Mirror))))
            .push(hline())
            .push(checkbox(t(UiKey::PdfPageNumbers),d.draft.numbers).size(16).spacing(8).text_size(FONT_SMALL).width(Length::Fill)
                .text_shaping(export_control_shaping()).font(export_control_font()).style(print_checkbox_style).on_toggle_maybe(enabled.then_some(|_|Message::Publication(Action::Numbers))));
        if d.draft.numbers{
            let footer=text_input(t(UiKey::PdfInstalledFont),&d.draft.footer).font(export_control_font()).padding([5.,7.]).style(input_style);
            let footer=if enabled{footer.on_input(|s|Message::Publication(Action::Field(Field::Footer,s)))}
                else{footer.style(|theme,status|{let mut s=input_style(theme,status);s.value=pal_muted();s})};
            left=left.push(field(t(UiKey::PdfFirstNumber),&d.draft.first,Field::First))
                .push(ltext(t(UiKey::PdfPageNumberTypeface)).size(FONT_SMALL))
                .push(footer);
        }
        left=left.push(hline())
            .push(checkbox(t(UiKey::PdfPrintWorldLinksAsText),d.draft.world_links_as_text).size(16).spacing(8).text_size(FONT_SMALL).width(Length::Fill)
                .text_shaping(export_control_shaping()).font(export_control_font()).style(print_checkbox_style).on_toggle_maybe(enabled.then_some(|on|Message::Publication(Action::WorldLinksAsText(on)))));
        if d.dirty_required{left=left.push(ltext(t(UiKey::PdfSaveChangesForLayout)).size(FONT_SMALL)).push(cmd(t(UiKey::ExportSaveChanges),Action::Save,false));}
        else{left=left.push(cmd(t(UiKey::PdfRefreshPreview),Action::Apply,false));}
        let mut right=column![].spacing(6).width(Length::Fill);
        if let Some(f)=&d.frame {
            right=right.push(row![
                button(ltext("‹").size(FONT_UI)).padding(5.).style(ui_btn_style(false)).on_press_maybe((enabled&&f.index>0).then(||action(Action::Prev))),
                horizontal_space(),
                ltext(crate::i18n_catalog::f(UiKey::PdfSheetCount,&[("p0",&(f.index+1).to_string()),("p1",&f.total.to_string()),("p2",&f.number.map(|n|format!(" · № {n}")).unwrap_or_default())])).size(FONT_SMALL),
                horizontal_space(),
                button(ltext("›").size(FONT_UI)).padding(5.).style(ui_btn_style(false)).on_press_maybe((enabled&&f.index+1<f.total).then(||action(Action::Next))),
            ].spacing(5).align_y(iced::Alignment::Center))
            .push(container(Image::new(f.handle.clone()).width(Length::Fixed(f.width as f32)).height(Length::Fixed(f.height as f32))).width(Length::Fill).center_x(Length::Fill))
            .push(ltext(crate::i18n_catalog::f(UiKey::PdfDimensions,&[("p0",&format!("{:.1}",f.pt_w*25.4/72.)),("p1",&format!("{:.1}",f.pt_h*25.4/72.))])).size(FONT_SMALL).color(pal_muted()));
        }else{
            right=right.push(container(ltext(if d.busy{t(UiKey::PdfPreparingSheets)}else{t(UiKey::PdfPreviewNotReady)}).size(FONT_UI).color(pal_muted()))
                .width(Length::Fill).height(Length::Fixed(435.)).center_x(Length::Fill).center_y(Length::Fixed(435.)));
        }
        right=right.push(ltext(&d.status).size(FONT_SMALL));
        let can_export=enabled&&d.ready.is_some()&&d.frame.is_some();
        let body=column![
            row![left,right].spacing(14),
            hline(),
            row![ltext(t(UiKey::PdfSavedTextOnly)).size(FONT_SMALL).color(pal_muted()).width(Length::Fill),
                if d.busy {button(ltext(t(UiKey::PdfCancelAction)).size(FONT_UI)).padding(6.).style(ui_btn_style(false)).on_press(action(Action::CancelWork))}
                else{button(ltext(t(UiKey::ExportClose)).size(FONT_UI)).padding(6.).style(ui_btn_style(false)).on_press(action(Action::Close))},
                button(ltext(t(UiKey::PdfSavePdf)).size(FONT_UI)).padding([6.,10.]).style(ui_btn_style(false)).on_press_maybe(can_export.then(||action(Action::Export)))
            ].spacing(6).align_y(iced::Alignment::Center)
        ].spacing(8);
        Some(self.float_window(FloatKind::Publication,t(UiKey::PdfLayoutExportTitle),WIDTH,self.publication.pos,action(Action::Close),body.into()))
    }
}

// Inspect actual native pick-list paint records, including the closed selected
// value. Iced draws cached text; measure against the exact cached style and
// clip rather than the separately compacted model strings.
#[cfg(test)]
pub(super) fn audit42_scope_paint(app:&App,tree:&mut iced::advanced::widget::Tree,size:iced::Size,
    wanted:&[String],menu:bool,tag:&str)->Vec<String>{
    use iced::{mouse,Font,Pixels,Rectangle,advanced::{layout,renderer,Layout,Renderer as _,graphics::text::Paragraph,
        text::{Paragraph as _,Text as MeasuredText,LineHeight,Wrapping}}};
    use iced_tiny_skia::graphics::text::Text as RenderedText;
    let mut view=app.main_view();tree.diff(view.as_widget());
    let mut r=crate::Renderer::Secondary(iced_tiny_skia::Renderer::new(Font::DEFAULT,Pixels(FONT_UI)));
    let node=view.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
    let viewport=Rectangle::with_size(size);let theme=app.theme();let palette=theme.extended_palette();
    let style=renderer::Style{text_color:palette.background.base.text};
    view.as_widget().draw(tree,&mut r,&theme,&style,Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
    if let Some(mut o)=view.as_widget_mut().overlay(tree,Layout::new(&node),&r,iced::Vector::ZERO){
        let on=o.layout(&r,size);let l=Layout::new(&on);
        r.with_layer(l.bounds(),|r|o.draw(r,&theme,&style,l,mouse::Cursor::Unavailable));
    }else{assert!(!menu,"actual scope overlay did not open: {tag}");}
    let crate::Renderer::Secondary(mut skia)=r else{panic!()};
    let mut issues=Vec::new();let mut found=std::collections::HashSet::new();
    for layer in skia.layers(){for list in &layer.text{for entry in list.as_slice(){
        if let RenderedText::Cached{content,font,shaping,size,clip_bounds,bounds,vertical_alignment,..}=entry{
            if !wanted.contains(content)||*vertical_alignment!=iced::alignment::Vertical::Center{continue;}
            if menu==bounds.width.is_finite(){continue;}
            let bounds_px=Rectangle{x:bounds.x,y:bounds.y-size.0/2.,width:1.,height:size.0};
            if bounds_px.intersection(clip_bounds).is_none()||(bounds_px*list.transformation()).intersection(&layer.bounds).is_none(){continue;}
            let paragraph=Paragraph::with_text(MeasuredText{content,bounds:iced::Size::INFINITY,size:*size,line_height:LineHeight::Relative(1.2),font:*font,
                horizontal_alignment:iced::alignment::Horizontal::Left,vertical_alignment:iced::alignment::Vertical::Top,
                shaping:*shaping,wrapping:Wrapping::None});
            let glyphs=paragraph.buffer().layout_runs().flat_map(|run|run.glyphs.iter()).collect::<Vec<_>>();
            let zero=glyphs.iter().filter(|g|g.glyph_id==0).count();
            let available=(clip_bounds.x+clip_bounds.width-bounds.x).min(bounds.width);
            let width=paragraph.min_width();
            eprintln!("AUDIT42 {tag} {shaping:?} glyphs={} missing={zero} width={width:.2}/{available:.2}: {content}",glyphs.len());
            if zero>0||glyphs.is_empty()||width>available+1.{
                issues.push(format!("{tag}: missing={zero}, width={width:.2}/{available:.2}: {content}"));
            }
            found.insert(content.clone());
        }
    }}}
    for v in wanted{if !found.contains(v){issues.push(format!("{tag}: no visible cached paint for {v}"));}}
    if let Some(dir)=std::env::var_os("WW_AUDIT42_FRAME_DIR"){
        let mut pix=tiny_skia::Pixmap::new(size.width as u32,size.height as u32).unwrap();
        let mut mask=tiny_skia::Mask::new(size.width as u32,size.height as u32).unwrap();
        let physical=iced::advanced::graphics::Viewport::with_physical_size(iced::Size::new(size.width as u32,size.height as u32),1.);
        skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
        pix.save_png(PathBuf::from(dir).join(format!("{tag}.png"))).unwrap();
    }
    issues
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{PageKind,PagePatch,Menu};
    use iced::{Size,Rectangle,advanced::widget::Tree,futures::{executor::block_on,StreamExt}};
    use crate::toolbar_dropdown::tests::{locate,frame,click};

    fn apply(app:&mut App,m:Message){let t=app.update(m);finish_task(app,t);}
    fn finish_task(app:&mut App,t:Task<Message>){
        if let Some(mut stream)=iced_runtime::task::into_stream(t){
            let mut messages=Vec::new();
            block_on(async{
                while let Some(action)=stream.next().await{
                    if let iced_runtime::Action::Output(m)=action{messages.push(m);}
                }
            });
            for m in messages{apply(app,m);}
        }
    }

    /// Resolve the actual label painted by the floating dialog, then send
    /// the normal press/release through the complete main view. No scanning
    /// hundreds of widget layouts or synthesizing a command.
    fn rendered_click(app:&App,tree:&mut Tree,size:Size,name:&str,chosen:impl Fn(&Message)->bool)->Message{
        use iced::advanced::{layout,renderer,Layout};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        use iced::{mouse,Pixels,Font};
        let el=app.main_view();tree.diff(el.as_widget());
        let mut r=crate::Renderer::Secondary(iced_tiny_skia::Renderer::new(Font::DEFAULT,Pixels(12.)));
        let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let theme=app.theme();let palette=theme.extended_palette();
        el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&Rectangle::with_size(size));
        let crate::Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
        for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
            let label=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
            if let(Some(label),Some(bounds))=(label,t.visible_bounds()){labels.push((label,bounds*item.transformation()));}
        }}}
        let (x,y)=app.measured_float_origin(FloatKind::Publication);
        let hit=labels.iter().find(|(t,b)|t.split_whitespace().eq(name.split_whitespace())&&b.x>=x&&b.x<x+WIDTH&&b.y>=y&&b.y<y+900.&&b.width.is_finite()&&b.height.is_finite())
            .unwrap_or_else(||panic!("actual publication label {name:?} not found: {labels:?}")).1;
        drop(el);
        let messages=click(app,tree,size,hit.center());
        messages.into_iter().find(|m|chosen(m)).unwrap_or_else(||panic!("actual click on publication control {name:?} at {hit:?} did not emit expected action"))
    }

    #[test]
    fn actual_export_menu_publication_preview_page_and_pdf_saved_snapshot(){
        let td=tempfile::tempdir().unwrap();
        let db_path=td.path().join("QA publication.nw");let db=ProjectDatabase::open(&db_path).unwrap();
        let chapter=db.create_page("Глава QA PDF",PageKind::Page,None).unwrap();
        let family=if cfg!(target_os="windows"){"Arial"}else{"Noto Serif"};
        let body=(0..60).map(|i|format!("<p>Строка для печатного документа {i}. История проверяет сохранённый текст.</p>")).collect::<String>();
        let html=format!("<html><body style='font-family:{family};font-size:12pt'>{body}</body></html>");
        db.update_page(chapter,&PagePatch{content:Some(html),..Default::default()}).unwrap();
        let snapshot=db.get_page(chapter).unwrap().unwrap();drop(db);
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(db_path.clone());
        let size=Size::new(1920.,1080.);let _=app.update(Message::WindowResized(win,size.width,size.height));
        let mut tree=Tree::empty();
        let (_,m)=locate(&app,&mut tree,size,false,|r:Rectangle|r.y<34.&&r.x>1700.&&r.height>12.,|m|matches!(m,Message::ToggleMenu(Menu::Export)));apply(&mut app,m);
        let (_,m)=locate(&app,&mut tree,size,true,|r|r.height>10.&&r.width>20.,|m|matches!(m,Message::Publication(Action::Open)));apply(&mut app,m);
        let d=app.publication.dialog.as_ref().unwrap();
        let f=d.frame.as_ref().unwrap_or_else(||panic!("preview status: {}",d.status));
        assert!(f.total>1);assert_eq!(f.index,0);assert!(!app.popup_motion.active(),"no stale export ghost/timer over modal");
        frame(&app,&mut tree,size,1.,"publication-a4");
        // Navigation uses the actual floating dialog hitboxes and asynchronous worker.
        let m=rendered_click(&app,&mut tree,size,"›",|m|matches!(m,Message::Publication(Action::Next)));apply(&mut app,m);
        assert_eq!(app.publication.dialog.as_ref().unwrap().frame.as_ref().unwrap().index,1);
        let m=rendered_click(&app,&mut tree,size,"‹",|m|matches!(m,Message::Publication(Action::Prev)));apply(&mut app,m);
        assert_eq!(app.publication.dialog.as_ref().unwrap().frame.as_ref().unwrap().index,0);
        let m=rendered_click(&app,&mut tree,size,"Книга A5",|m|matches!(m,Message::Publication(Action::PresetA5)));apply(&mut app,m);
        assert!(app.publication.dialog.as_ref().unwrap().frame.is_none());
        let m=rendered_click(&app,&mut tree,size,"Обновить предпросмотр",|m|matches!(m,Message::Publication(Action::Apply)));apply(&mut app,m);
        let d=app.publication.dialog.as_ref().unwrap();
        let f=d.frame.as_ref().unwrap_or_else(||panic!("A5 preview status {}",d.status));
        assert!((f.pt_w*25.4/72.-148.).abs()<0.1);assert!((f.pt_h*25.4/72.-210.).abs()<0.1);
        frame(&app,&mut tree,size,1.,"publication-a5");
        let session=d.ready.unwrap();
        // Click the real save control; inject only the OS save-dialog callback.
        let m=rendered_click(&app,&mut tree,size,"Сохранить PDF…",|m|matches!(m,Message::Publication(Action::Export)));
        let _native_picker=app.update(m);assert!(app.publication.dialog.as_ref().unwrap().picking);
        let request=app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0;
        apply(&mut app,Message::Publication(Action::Picked(request,None)));
        assert!(app.publication.open());
        let m=rendered_click(&app,&mut tree,size,"Сохранить PDF…",|m|matches!(m,Message::Publication(Action::Export)));let _native_picker=app.update(m);
        // An existing destination (or wrong extension) is a save-only error:
        // keep the exact prepared session and visible page, without Apply.
        let existing=td.path().join("existing.pdf");
        std::fs::write(&existing,b"Do not overwrite").unwrap();
        let request=app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0;
        apply(&mut app,Message::Publication(Action::Picked(request,Some(existing.clone()))));
        let d=app.publication.dialog.as_ref().unwrap();
        assert_eq!(std::fs::read(&existing).unwrap(),b"Do not overwrite");
        assert!(d.status.contains("Файл уже существует"));
        assert_eq!(d.ready,Some(session));assert!(!d.picking&&!d.busy);
        assert_eq!(d.frame.as_ref().unwrap().index,0);
        let m=rendered_click(&app,&mut tree,size,"Сохранить PDF…",|m|matches!(m,Message::Publication(Action::Export)));let _native_picker=app.update(m);
        let wrong=td.path().join("wrong.txt");
        let request=app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0;
        apply(&mut app,Message::Publication(Action::Picked(request,Some(wrong.clone()))));
        let d=app.publication.dialog.as_ref().unwrap();
        assert!(d.status.contains("расширением PDF"));assert_eq!(d.ready,Some(session));
        assert!(d.frame.is_some());assert!(!wrong.exists());
        let m=rendered_click(&app,&mut tree,size,"Сохранить PDF…",|m|matches!(m,Message::Publication(Action::Export)));let _native_picker=app.update(m);
        let pdf=td.path().join("QA.pdf");let request=app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0;
        apply(&mut app,Message::Publication(Action::Picked(request,Some(pdf.clone()))));
        assert!(!app.publication.open());assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
        assert_eq!(std::fs::read(existing).unwrap(),b"Do not overwrite");
        if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){std::fs::copy(&pdf,PathBuf::from(dir).join("publication-proof.pdf")).unwrap();}
        assert_eq!(ProjectDatabase::open(&db_path).unwrap().get_page(chapter).unwrap().unwrap(),snapshot);
        // Dirty content must not implicitly save or publish.
        app.editor_dirty_since=Some(std::time::Instant::now());
        apply(&mut app,Message::Publication(Action::Open));
        let d=app.publication.dialog.as_ref().unwrap();assert!(d.dirty_required&&d.ready.is_none()&&!d.busy);
        apply(&mut app,Message::Publication(Action::Close));assert!(!app.publication.open());
        assert_eq!(ProjectDatabase::open(db_path).unwrap().get_page(chapter).unwrap().unwrap(),snapshot);
    }

    #[test]
    fn actual_world_link_print_checkbox_requires_opt_in_and_keeps_source(){
        use writer_world_core::{document::Document,editor::{Editor,Position}};
        let td=tempfile::tempdir().unwrap();
        let db_path=td.path().join("QA world link.nw");
        let db=ProjectDatabase::open(&db_path).unwrap();
        let chapter=db.create_page("Пробуждение",PageKind::Page,None).unwrap();
        let category=db.list_categories().unwrap()[0].id;
        let object=db.create_world_object(category,"Ада").unwrap();
        let family=if cfg!(target_os="windows"){"Arial"}else{"Noto Serif"};
        let html=format!("<html><body style='font-family:{family};font-size:12pt'><p>Начало истории архипелага.</p></body></html>");
        // Same editor insertion and color as real world drag drop handler.
        let mut editor=Editor::new(Document::from_html(&html));
        editor.set_cursor(Position{block:0,offset:1},false);
        let url=format!("writerworld-world://{object}");
        editor.insert_link(&url,"Ада");editor.color_last_link("Ада".chars().count(),"#2f6fd0");
        db.update_page(chapter,&PagePatch{content:Some(editor.document().to_html()),..Default::default()}).unwrap();
        let saved=db.get_page(chapter).unwrap().unwrap();let world=db.get_world_object(object).unwrap().unwrap();drop(db);
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(db_path.clone());
        let size=Size::new(1920.,1080.);let _=app.update(Message::WindowResized(win,size.width,size.height));
        let mut tree=Tree::empty();
        apply(&mut app,Message::Publication(Action::Open));
        let d=app.publication.dialog.as_ref().unwrap();
        assert!(!d.draft.world_links_as_text&&d.ready.is_none()&&d.frame.is_none());
        assert!(d.status.contains(WORLD_LINK_LABEL)&&d.status.contains("не печатается как активная"));
        frame(&app,&mut tree,size,1.,"publication-world-link-strict");
        frame(&app,&mut tree,size,1.25,"publication-world-link-strict");
        let m=rendered_click(&app,&mut tree,size,WORLD_LINK_LABEL,|m|matches!(m,Message::Publication(Action::WorldLinksAsText(true))));
        apply(&mut app,m);
        assert!(app.publication.dialog.as_ref().unwrap().draft.world_links_as_text);
        let m=rendered_click(&app,&mut tree,size,"Книга A5",|m|matches!(m,Message::Publication(Action::PresetA5)));
        apply(&mut app,m);
        assert!(app.publication.dialog.as_ref().unwrap().draft.world_links_as_text,"preset must retain explicit policy");
        let m=rendered_click(&app,&mut tree,size,"Обновить предпросмотр",|m|matches!(m,Message::Publication(Action::Apply)));
        apply(&mut app,m);
        let d=app.publication.dialog.as_ref().unwrap();let f=d.frame.as_ref().unwrap_or_else(||panic!("preview status: {}",d.status));
        assert_eq!(f.total,1);assert!(d.status.contains("как текст"));let session=d.ready.unwrap();
        frame(&app,&mut tree,size,1.,"publication-world-link-opt-in");
        frame(&app,&mut tree,size,1.25,"publication-world-link-opt-in");
        let m=rendered_click(&app,&mut tree,size,"Сохранить PDF…",|m|matches!(m,Message::Publication(Action::Export)));
        let _native_picker=app.update(m);assert!(app.publication.dialog.as_ref().unwrap().picking);
        let pdf=td.path().join("World link proof.pdf");
        let request=app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0;
        apply(&mut app,Message::Publication(Action::Picked(request,Some(pdf.clone()))));
        assert!(!app.publication.open());
        let bytes=std::fs::read(&pdf).unwrap();assert!(bytes.starts_with(b"%PDF-"));
        assert!(!bytes.windows(url.len()).any(|x|x==url.as_bytes()));
        if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){std::fs::copy(&pdf,PathBuf::from(dir).join("publication-world-link-proof.pdf")).unwrap();}
        let db=&app.project.as_ref().unwrap().db;
        assert_eq!(db.get_page(chapter).unwrap().unwrap(),saved);
        assert_eq!(db.get_world_object(object).unwrap().unwrap(),world);
        // A new dialog is strict by default, never silently remembers opt-in.
        apply(&mut app,Message::Publication(Action::Open));
        assert!(!app.publication.dialog.as_ref().unwrap().draft.world_links_as_text);
        assert!(app.publication.dialog.as_ref().unwrap().frame.is_none());
        apply(&mut app,Message::Publication(Action::Close));
    }

    #[test]
    fn json_picker_excludes_pdf_modal_cleans_cancel_and_rejects_stale_requests(){
        let td=tempfile::tempdir().unwrap();
        let db_path=td.path().join("game.nw");let db=ProjectDatabase::open(&db_path).unwrap();
        let chapter=db.create_page("Глава",PageKind::Page,None).unwrap();
        db.update_page(chapter,&PagePatch{content:Some("<p>История</p>".into()),..Default::default()}).unwrap();
        let before=db.get_page(chapter).unwrap().unwrap();drop(db);
        let(mut app,_)=App::new();app.open_path(db_path.clone());
        // Do not execute the native picker; inject only its returned callback.
        let _picker=app.update(Message::ExportGame);
        let (first,epoch)=app.pending_export.unwrap();
        let _=app.update(Message::Publication(Action::Open));
        assert!(!app.publication.open());assert_eq!(app.pending_export,Some((first,epoch)));
        assert!(app.status.contains("JSON"));
        let _=app.update(Message::ExportGamePicked(first,None));assert!(app.pending_export.is_none());
        let _picker=app.update(Message::ExportGame);
        let (second,_)=app.pending_export.unwrap();assert_ne!(first,second);
        let stale=td.path().join("stale.json");
        let _=app.update(Message::ExportGamePicked(first,Some(stale.clone())));
        assert!(!stale.exists());assert_eq!(app.pending_export.unwrap().0,second);
        // Another modal can appear via an independent action. The completion
        // must never be swallowed or mutate hidden drafts in that modal.
        app.shortcuts_open=true;
        let blocked=td.path().join("blocked.json");
        let _=app.update(Message::ExportGamePicked(second,Some(blocked.clone())));
        assert!(app.pending_export.is_none());assert!(!blocked.exists());assert!(app.shortcuts_open);
        app.shortcuts_open=false;
        let _picker=app.update(Message::ExportGame);let (third,_)=app.pending_export.unwrap();
        let existing=td.path().join("exists.json");std::fs::write(&existing,b"untouched").unwrap();
        let _=app.update(Message::ExportGamePicked(third,Some(existing.clone())));
        assert_eq!(std::fs::read(&existing).unwrap(),b"untouched");assert!(app.pending_export.is_none());
        let _picker=app.update(Message::ExportGame);let (fourth,_)=app.pending_export.unwrap();
        let output=td.path().join("game.json");let _=app.update(Message::ExportGamePicked(fourth,Some(output.clone())));
        assert_eq!(app.status,"Экспорт JSON завершён");assert!(app.pending_export.is_none());
        assert!(serde_json::from_slice::<serde_json::Value>(&std::fs::read(output).unwrap()).is_ok());
        assert_eq!(app.project.as_ref().unwrap().db.get_page(chapter).unwrap().unwrap(),before);
        // Project switch invalidates the old picker and allows a new request.
        let _picker=app.update(Message::ExportGame);let (fifth,_)=app.pending_export.unwrap();
        let other_path=td.path().join("other.nw");let other=ProjectDatabase::open(&other_path).unwrap();
        other.create_page("Другая глава",PageKind::Page,None).unwrap();drop(other);
        app.open_path(other_path);assert!(app.pending_export.is_none());
        let _picker=app.update(Message::ExportGame);let (sixth,_)=app.pending_export.unwrap();
        let _=app.update(Message::ExportGamePicked(fifth,Some(stale.clone())));
        assert!(!stale.exists());assert_eq!(app.pending_export.unwrap().0,sixth);
        let _=app.update(Message::ExportGamePicked(sixth,None));assert!(app.pending_export.is_none());
    }

    #[test]
    fn cancelled_pdf_page_navigation_retains_previous_sheet_and_exact_save_scope(){
        let td=tempfile::tempdir().unwrap();let db_path=td.path().join("cancel preview.nw");
        let db=ProjectDatabase::open(&db_path).unwrap();let chapter=db.create_page("Глава",PageKind::Page,None).unwrap();
        let family=if cfg!(target_os="windows"){"Arial"}else{"Noto Serif"};
        let body=(0..60).map(|i|format!("<p>Строка для печатного документа {i}. История проверяет сохранённый текст.</p>")).collect::<String>();
        let html=format!("<html><body style='font-family:{family};font-size:12pt'>{body}</body></html>");
        db.update_page(chapter,&PagePatch{content:Some(html),..Default::default()}).unwrap();
        let before=db.get_page(chapter).unwrap().unwrap();drop(db);
        let(mut app,_)=App::new();app.open_path(db_path);
        apply(&mut app,Message::Publication(Action::Open));
        let scope=ScopeChoice{scope:PublicationScope::Chapter(chapter),label:"Глава".into()};
        apply(&mut app,Message::Publication(Action::ChooseScope(scope.clone())));
        apply(&mut app,Message::Publication(Action::Apply));
        let d=app.publication.dialog.as_ref().unwrap();let session=d.ready.unwrap();
        assert!(d.frame.as_ref().unwrap().total>1);assert_eq!(d.frame.as_ref().unwrap().index,0);
        let total=d.frame.as_ref().unwrap().total;
        // A user cancellation may happen before or after the worker finishes.
        // Hold the real asynchronously computed reply before routing it.
        let task=app.update(Message::Publication(Action::Next));let mut stream=iced_runtime::task::into_stream(task).unwrap();
        let completed=block_on(async{while let Some(action)=stream.next().await{
            if let iced_runtime::Action::Output(m)=action{return m;}
        }panic!("missing page worker completion")});
        assert!(matches!(&completed,Message::Publication(Action::Completed(_,_,Ok(Reply::Frame(_,f)))) if f.sheet_index==1));
        let _=app.update(Message::Publication(Action::CancelWork));apply(&mut app,completed);
        let d=app.publication.dialog.as_ref().unwrap();assert!(!d.busy);assert_eq!(d.ready,Some(session));
        assert_eq!(d.frame.as_ref().unwrap().index,0);assert_eq!(d.frame.as_ref().unwrap().total,total);assert_eq!(d.draft.scope,scope);
        // Retry with no reapply: the worker still has the same prepared scope.
        apply(&mut app,Message::Publication(Action::Next));
        assert_eq!(app.publication.dialog.as_ref().unwrap().frame.as_ref().unwrap().index,1);
        let task=app.update(Message::Publication(Action::Prev));let _=app.update(Message::Publication(Action::CancelWork));
        if let Some(mut pending)=iced_runtime::task::into_stream(task){
            let mut messages=Vec::new();block_on(async{while let Some(action)=pending.next().await{
                if let iced_runtime::Action::Output(m)=action{messages.push(m);}
            }});for m in messages{apply(&mut app,m);}
        }
        let d=app.publication.dialog.as_ref().unwrap();assert!(!d.busy);assert_eq!(d.ready,Some(session));
        assert_eq!(d.frame.as_ref().unwrap().index,1);assert_eq!(d.draft.scope,scope);
        let _picker=app.update(Message::Publication(Action::Export));
        let first=app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0;
        apply(&mut app,Message::Publication(Action::Picked(first,None)));
        let _picker=app.update(Message::Publication(Action::Export));
        let second=app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0;assert_ne!(first,second);
        let stale=td.path().join("stale.pdf");apply(&mut app,Message::Publication(Action::Picked(first,Some(stale.clone()))));
        assert!(!stale.exists());assert_eq!(app.publication.dialog.as_ref().unwrap().pick_request,Some((second,session)));
        let pdf=td.path().join("preserved.pdf");apply(&mut app,Message::Publication(Action::Picked(second,Some(pdf.clone()))));
        assert!(!app.publication.open());assert!(std::fs::read(pdf).unwrap().starts_with(b"%PDF-"));
        assert_eq!(app.project.as_ref().unwrap().db.get_page(chapter).unwrap().unwrap(),before);
    }

    #[test]fn validates_numeric_fields_without_writing_or_pagination(){
        let scope=ScopeChoice{scope:PublicationScope::All,label:"Весь проект".into()};
        let mut d=Draft::with_preset(PrintConfig::book_a5(),scope,"Noto Serif".into());
        d.top="18,5".into();assert_eq!(d.config().unwrap().margins.top,18.5);
        d.top="nan".into();assert!(d.config().is_err());
        d.top="18".into();d.gutter="900".into();assert!(d.config().is_err());
        d.gutter="4".into();d.footer.clear();assert!(d.config().is_err());
        d.numbers=false;assert!(d.config().is_ok());
    }
    // Actual Iced dropdown rows, including their measured visible clip. The
    // Cached row's centered glyph anchor is used, not its inflated viewport
    // rectangle, so the real mouse click chooses the visible option.
    fn scope_labels(app:&App,tree:&mut Tree,size:Size,stage:Option<&str>)->Vec<(String,Rectangle)>{
        use iced::{mouse,Font,Pixels,advanced::{layout,renderer,Layout,Renderer as _}};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let mut view=app.main_view();tree.diff(view.as_widget());
        let mut r=crate::Renderer::Secondary(iced_tiny_skia::Renderer::new(Font::DEFAULT,Pixels(FONT_UI)));
        let node=view.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let viewport=Rectangle::with_size(size);let theme=app.theme();let palette=theme.extended_palette();
        let style=renderer::Style{text_color:palette.background.base.text};
        view.as_widget().draw(tree,&mut r,&theme,&style,Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
        if let Some(mut o)=view.as_widget_mut().overlay(tree,Layout::new(&node),&r,iced::Vector::ZERO){
            let on=o.layout(&r,size);let l=Layout::new(&on);
            r.with_layer(l.bounds(),|r|o.draw(r,&theme,&style,l,mouse::Cursor::Unavailable));
        }
        let crate::Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
        for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
            let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
            let bounds=match t{
                RenderedText::Cached{content,bounds,clip_bounds,size,vertical_alignment,..}
                    if *vertical_alignment==iced::alignment::Vertical::Center
                    && app.publication.dialog.as_ref().is_some_and(|d|d.scopes.iter().any(|c|c.label==*content))=>{
                        Rectangle{x:bounds.x,y:bounds.y-size.0/2.,width:crate::board_cards::label_width(content,size.0,false),height:size.0}.intersection(clip_bounds)
                    }
                _=>t.visible_bounds(),
            };
            if let(Some(name),Some(bounds))=(name,bounds){if let Some(clipped)=(bounds*item.transformation()).intersection(&layer.bounds){if clipped.width>1.&&clipped.height>1.{labels.push((name,clipped));}}}
        }}} 
        if let(Some(stage),Some(dir))=(stage,std::env::var_os("WW_DROPDOWN_FRAME_DIR")){
            let mut pix=tiny_skia::Pixmap::new(size.width as u32,size.height as u32).unwrap();
            let mut mask=tiny_skia::Mask::new(size.width as u32,size.height as u32).unwrap();
            let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(size.width as u32,size.height as u32),1.);
            skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
            pix.save_png(PathBuf::from(dir).join(format!("{stage}.png"))).unwrap();
        }
        labels
    }
    fn scope_event(app:&App,tree:&mut Tree,size:Size,at:iced::Point,e:iced::mouse::Event)->Vec<Message>{
        use iced::{mouse,event,advanced::{layout,Layout,Shell},Event,Font,Pixels};
        let mut view=app.main_view();tree.diff(view.as_widget());
        let r=crate::Renderer::Secondary(iced_tiny_skia::Renderer::new(Font::DEFAULT,Pixels(FONT_UI)));
        let node=view.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
        let mut out=Vec::new();let mut sh=Shell::new(&mut out);let mut cb=iced::advanced::clipboard::Null;
        let ev=Event::Mouse(e);
        let status=if let Some(mut o)=view.as_widget_mut().overlay(tree,Layout::new(&node),&r,iced::Vector::ZERO){
            let on=o.layout(&r,size);o.on_event(ev.clone(),Layout::new(&on),mouse::Cursor::Available(at),&r,&mut cb,&mut sh)
        }else{event::Status::Ignored};
        if status==event::Status::Ignored{
            view.as_widget_mut().on_event(tree,ev,Layout::new(&node),mouse::Cursor::Available(at),&r,&mut cb,&mut sh,&Rectangle::with_size(size));
        }
        drop(sh);out
    }
    fn scope_press(app:&App,tree:&mut Tree,size:Size,at:iced::Point)->Vec<Message>{
        use iced::mouse;
        let mut out=Vec::new();
        for e in [mouse::Event::CursorMoved{position:at},mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{
            out.extend(scope_event(app,tree,size,at,e));
        }
        out
    }
    fn scope_button(app:&App,tree:&mut Tree,size:Size,label:&str)->Rectangle{
        let labels=scope_labels(app,tree,size,None);
        let bounds=app.float_metrics.borrow()[&FloatKind::Publication].rect;
        labels.iter().rev().find(|(s,r)|s==label&&bounds.contains(r.center())).unwrap_or_else(||panic!("actual PDF control {label:?} not found: {labels:?}")).1
    }
    fn scope_choose_button(app:&App,tree:&mut Tree,size:Size,label:&str,accept:impl Fn(&Message)->bool)->Message{
        let bounds=scope_button(app,tree,size,label);
        scope_press(app,tree,size,bounds.center()).into_iter().find(accept).unwrap_or_else(||panic!("PDF control {label:?} did not emit expected message at {bounds:?}"))
    }

    fn open_pdf(app:&mut App,tree:&mut Tree,size:Size){
        let(_,m)=locate(app,tree,size,false,|r|r.y<34.&&r.x>size.width-220.&&r.height>12.,|m|matches!(m,Message::ToggleMenu(Menu::Export)));apply(app,m);
        let(_,m)=locate(app,tree,size,true,|r|r.height>10.&&r.width>20.,|m|matches!(m,Message::Publication(Action::Open)));apply(app,m);
        assert!(app.publication.dialog.as_ref().unwrap().ready.is_some(), "PDF initial preview: {}",app.publication.dialog.as_ref().unwrap().status);
    }
    fn open_scope_menu(app:&mut App,tree:&mut Tree,size:Size){
        let selected=app.publication.dialog.as_ref().unwrap().draft.scope.label.clone();
        let at=scope_button(app,tree,size,&selected).center();
        for m in scope_press(app,tree,size,at){apply(app,m);}
    }
    fn choose_visible_scope(app:&mut App,tree:&mut Tree,size:Size,scope:PublicationScope,labels:&[(String,Rectangle)]){
        let chosen=app.publication.dialog.as_ref().unwrap().scopes.iter().find(|c|c.scope==scope).unwrap().label.clone();
        let at=labels.iter().rev().find(|(s,_)|s==&chosen).expect("exact compact scope visible in actual overlay").1.center();
        let m=scope_press(app,tree,size,at).into_iter().find(|m|matches!(m,Message::Publication(Action::ChooseScope(c))if c.scope==scope)).expect("actual click routes exact scope ID");
        eprintln!("Actual PDF scope click: {m:?} at {at:?}");
        apply(app,m);
        let d=app.publication.dialog.as_ref().unwrap();
        assert_eq!(d.draft.scope.scope,scope);assert!(d.ready.is_none());
    }
    fn verify_full_scope_preview(app:&mut App,tree:&mut Tree,size:Size,scope:PublicationScope,tag:&str){
        let id=match scope{PublicationScope::Chapter(id)|PublicationScope::Folder(id)=>id,_=>panic!()};
        let full=app.publication.dialog.as_ref().unwrap().full_scope_labels[&id].clone();
        let labels=scope_labels(app,tree,size,Some(&format!("pdf-scope-selected-{tag}")));
        assert!(labels.iter().any(|(s,_)|s=="Полный путь"));
        let rect=labels.iter().find(|(s,_)|s==&full).expect("full original path rendered in PDF").1;
        eprintln!("PDF full path {tag} actual viewport {rect:?}");
        assert!(rect.height<=66.&&rect.width<=320.);
        assert!(scope_button(app,tree,size,"Обновить предпросмотр").y>rect.y+rect.height);
        for m in scope_event(app,tree,size,rect.center(),iced::mouse::Event::WheelScrolled{delta:iced::mouse::ScrollDelta::Pixels{x:0.,y:-500.}}){apply(app,m);}
        scope_labels(app,tree,size,Some(&format!("pdf-scope-scroll-{tag}")));
        // The inner preview scroll must not hide Apply or the exact selection.
        assert_eq!(app.publication.dialog.as_ref().unwrap().draft.scope.scope,scope);
        assert!(scope_button(app,tree,size,"Обновить предпросмотр").y<size.height);
    }
    fn prepare_and_export_scope(app:&mut App,tree:&mut Tree,size:Size,scope:PublicationScope,td:&tempfile::TempDir,tag:&str){
        let m=scope_choose_button(app,tree,size,"Обновить предпросмотр",|m|matches!(m,Message::Publication(Action::Apply)));
        let task=app.update(m);
        let d=app.publication.dialog.as_ref().unwrap();assert!(d.busy&&d.ready.is_none());
        let shown=d.draft.scope.label.clone();
        let busy=scope_labels(app,tree,size,Some(&format!("pdf-scope-busy-{tag}")));
        let r=busy.iter().find(|(s,_)|s==&shown).expect("actual busy compact label").1;
        assert!(crate::board_cards::label_width(&shown,FONT_UI,false)<=r.width+1.);
        assert!(!scope_press(app,tree,size,r.center()).iter().any(|m|matches!(m,Message::Publication(Action::ChooseScope(_)))));
        finish_task(app,task);
        let d=app.publication.dialog.as_ref().unwrap();assert_eq!(d.draft.scope.scope,scope);
        assert!(d.ready.is_some()&&d.frame.as_ref().unwrap().total==1);
        let session=d.ready.unwrap();
        scope_labels(app,tree,size,Some(&format!("pdf-scope-preview-{tag}")));
        // The real picker cancellation must keep the prepared scope, then
        // reject its delayed callback after a new Save PDF click.
        let m=scope_choose_button(app,tree,size,"Сохранить PDF…",|m|matches!(m,Message::Publication(Action::Export)));
        let _native=app.update(m);let first=app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0;
        apply(app,Message::Publication(Action::Picked(first,None)));
        let d=app.publication.dialog.as_ref().unwrap();assert_eq!(d.ready,Some(session));assert_eq!(d.draft.scope.scope,scope);
        let m=scope_choose_button(app,tree,size,"Сохранить PDF…",|m|matches!(m,Message::Publication(Action::Export)));
        let _native=app.update(m);let request=app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0;assert_ne!(request,first);
        let stale=td.path().join(format!("stale-{tag}.pdf"));apply(app,Message::Publication(Action::Picked(first,Some(stale.clone()))));
        assert!(!stale.exists());assert_eq!(app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0,request);
        let pdf=td.path().join(format!("scope-{tag}-proof.pdf"));apply(app,Message::Publication(Action::Picked(request,Some(pdf.clone()))));
        assert!(!app.publication.open()&&std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
        if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){std::fs::copy(&pdf,PathBuf::from(dir).join(pdf.file_name().unwrap())).unwrap();}
    }

    #[test]
    fn actual_audit42_pdf_mixed_cjk_scopes_have_readable_native_glyphs_and_exact_output(){
        use crate::i18n::Locale;
        let td=tempfile::tempdir().unwrap();
        let db_path=td.path().join("CJK PDF scope.nw");
        let db=ProjectDatabase::open(&db_path).unwrap();
        let family=if cfg!(target_os="windows"){"Arial"}else{"Noto Serif"};
        let current=db.create_page("Current chapter · 原稿",PageKind::Page,None).unwrap();
        let root=db.create_page(&format!("{} 共同根","非常に長い共通のフォルダ名 ".repeat(20)),PageKind::Folder,None).unwrap();
        let north=db.create_page("北部地区",PageKind::Folder,Some(root)).unwrap();
        let south=db.create_page("南部地区",PageKind::Folder,Some(root)).unwrap();
        let a=db.create_page("資料庫",PageKind::Folder,Some(north)).unwrap();
        let b=db.create_page("資料庫",PageKind::Folder,Some(south)).unwrap();
        let d1=db.create_page("同じ資料",PageKind::Folder,None).unwrap();
        let d2=db.create_page("同じ資料",PageKind::Folder,None).unwrap();
        let latin=db.create_page(&"Long ordinary Latin folder title ".repeat(12),PageKind::Folder,None).unwrap();
        for (f,marker) in [(a,"NORTH_UNIQUE_ZZ"),(b,"SOUTH_UNIQUE_ZZ"),(d1,"DUPLICATE_ONE_ZZ"),(d2,"DUPLICATE_TWO_ZZ"),(latin,"LATIN_UNIQUE_ZZ")]{
            let page=db.create_page("Chapter",PageKind::Page,Some(f)).unwrap();
            db.update_page(page,&PagePatch{content:Some(format!("<html><body style='font-family:{family};font-size:12pt'><p>{marker}</p></body></html>")),..Default::default()}).unwrap();
        }
        db.update_page(current,&PagePatch{content:Some(format!("<html><body style='font-family:{family};font-size:12pt'><p>CURRENT_ONLY_ZZ</p></body></html>")),..Default::default()}).unwrap();
        let saved=db.list_pages().unwrap();
        crate::settings::with_test_file(td.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(db_path.clone());
            app.show_pages=true;app.show_world=true;apply(&mut app,Message::TreeSelect(current));
            let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));
            let changes=app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();
            let mut tree=Tree::empty();let mut issues=Vec::new();
            for (locale,dark,target) in [(Locale::Ru,true,a),(Locale::En,false,b),(Locale::ZhHans,true,d1),(Locale::Ja,false,d2),(Locale::Es,true,latin)]{
                app.settings.language=locale;app.settings.dark=dark;crate::set_dark_mode(dark);
                open_pdf(&mut app,&mut tree,size);
                open_scope_menu(&mut app,&mut tree,size);
                let d=app.publication.dialog.as_ref().unwrap();
                let wanted=d.scopes.iter().filter(|c|matches!(c.scope,PublicationScope::Folder(id)if [a,b,d1,d2,latin].contains(&id))||c.scope==PublicationScope::Chapter(current)).map(|c|c.label.clone()).collect::<Vec<_>>();
                assert_eq!(wanted.len(),6);
                for (id,context) in [(a,"北部地区"),(b,"南部地区"),(d1,"同じ資料"),(d2,"同じ資料")]{
                    let c=d.scopes.iter().find(|c|c.scope==PublicationScope::Folder(id)).unwrap();
                    assert!(c.label.contains(context)&&c.label.ends_with(&format!("#{id}")),"distinguishing context: {}",c.label);
                }
                let tag=format!("pdf-{}-{}",locale.code(),if dark{"dark"}else{"light"});
                issues.extend(audit42_scope_paint(&app,&mut tree,size,&wanted,true,&format!("{tag}-open")));
                let labels=scope_labels(&app,&mut tree,size,None);
                choose_visible_scope(&mut app,&mut tree,size,PublicationScope::Folder(target),&labels);
                let desired=app.publication.dialog.as_ref().unwrap().draft.scope.label.clone();
                issues.extend(audit42_scope_paint(&app,&mut tree,size,&[desired],false,&format!("{tag}-closed")));
                let m=scope_choose_button(&app,&mut tree,size,tr(locale,UiKey::PdfRefreshPreview),|m|matches!(m,Message::Publication(Action::Apply)));
                apply(&mut app,m);
                let d=app.publication.dialog.as_ref().unwrap();
                assert!(d.ready.is_some()&&d.frame.as_ref().unwrap().total==1, "PDF scope preview: {}",d.status);
                assert_eq!(d.draft.scope.scope,PublicationScope::Folder(target));
                let m=scope_choose_button(&app,&mut tree,size,tr(locale,UiKey::PdfSavePdf),|m|matches!(m,Message::Publication(Action::Export)));
                let _native=app.update(m);let request=app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0;
                let output=td.path().join(format!("{tag}.pdf"));
                apply(&mut app,Message::Publication(Action::Picked(request,Some(output.clone()))));
                assert!(!app.publication.open()&&std::fs::read(&output).unwrap().starts_with(b"%PDF-"));
                if let Some(dir)=std::env::var_os("WW_AUDIT42_FRAME_DIR"){std::fs::copy(&output,PathBuf::from(dir).join(output.file_name().unwrap())).unwrap();}
                assert_eq!(ProjectDatabase::open(&db_path).unwrap().list_pages().unwrap(),saved);
                assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),changes);
            }
            assert!(issues.is_empty(),"actual PDF scope rendering defects: {issues:#?}");
        });
    }

    #[test]
    fn actual_pdf_scope_long_and_duplicate_labels_remain_identifiable_at_minimum(){
        let td=tempfile::tempdir().unwrap();
        let db_path=td.path().join("Области PDF.nw");
        let db=ProjectDatabase::open(&db_path).unwrap();
        let family=if cfg!(target_os="windows"){"Arial"}else{"Noto Serif"};
        let current=db.create_page("Текущая глава",PageKind::Page,None).unwrap();
        let root=db.create_page(&format!("{}Общий корень","Очень длинное название ".repeat(20)),PageKind::Folder,None).unwrap();
        let north=db.create_page("СЕВЕРНЫЙ ОТДЕЛ",PageKind::Folder,Some(root)).unwrap();
        let south=db.create_page("ЮЖНЫЙ ОТДЕЛ",PageKind::Folder,Some(root)).unwrap();
        let a=db.create_page("Архив",PageKind::Folder,Some(north)).unwrap();
        let b=db.create_page("Архив",PageKind::Folder,Some(south)).unwrap();
        let dup1=db.create_page("Дубликат",PageKind::Folder,None).unwrap();
        let dup2=db.create_page("Дубликат",PageKind::Folder,None).unwrap();
        for (f,marker) in [(a,"NORTH_UNIQUE_ZZ"),(b,"SOUTH_UNIQUE_ZZ"),(dup1,"DUPLICATE_ONE_ZZ"),(dup2,"DUPLICATE_TWO_ZZ")]{
            let page=db.create_page("Глава",PageKind::Page,Some(f)).unwrap();
            db.update_page(page,&PagePatch{content:Some(format!("<html><body style='font-family:{family};font-size:12pt'><p>{marker}</p></body></html>")),..Default::default()}).unwrap();
        }
        db.update_page(current,&PagePatch{content:Some(format!("<html><body style='font-family:{family};font-size:12pt'><p>CURRENT_ONLY_ZZ</p></body></html>")),..Default::default()}).unwrap();
        let saved=db.list_pages().unwrap();
        crate::settings::with_test_file(td.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(db_path.clone());
            app.show_pages=true;app.show_world=true;apply(&mut app,Message::TreeSelect(current));
            let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));
            let changes=app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();
            let mut tree=Tree::empty();
            for (target,tag,dark) in [(a,"north-dark",true),(b,"south-light",false),(dup2,"duplicate-dark",true)]{
                app.settings.dark=dark;crate::set_dark_mode(dark);
                open_pdf(&mut app,&mut tree,size);
                open_scope_menu(&mut app,&mut tree,size);
                let labels=scope_labels(&app,&mut tree,size,Some(&format!("pdf-scope-menu-{tag}")));
                let d=app.publication.dialog.as_ref().unwrap();
                for (id,word) in [(a,"СЕВЕРНЫЙ"),(b,"ЮЖНЫЙ"),(dup1,"Дубликат"),(dup2,"Дубликат")]{
                    let c=d.scopes.iter().find(|c|c.scope==PublicationScope::Folder(id)).unwrap();
                    let width=crate::board_cards::label_width(&c.label,FONT_UI,false);
                    let actual=labels.iter().filter(|(s,_)|s==&c.label).collect::<Vec<_>>();
                    eprintln!("PDF scope {id}: label={:?}; measured full width={width}; actual rows={actual:?}",c.label);
                    assert!(c.label.contains(word)&&c.label.ends_with(&format!("#{id}"))&&width<=PDF_SCOPE_LABEL_W);
                    assert!(actual.iter().any(|(_,r)|r.width+1.>=width),"not fully painted: {c:?}");
                }
                choose_visible_scope(&mut app,&mut tree,size,PublicationScope::Folder(target),&labels);
                if target==a||target==b{
                    let full=&app.publication.dialog.as_ref().unwrap().full_scope_labels[&target];
                    assert!(full.starts_with("Папка: Очень длинное название")&&full.ends_with(if target==a{"СЕВЕРНЫЙ ОТДЕЛ / Архив"}else{"ЮЖНЫЙ ОТДЕЛ / Архив"}));
                    verify_full_scope_preview(&mut app,&mut tree,size,PublicationScope::Folder(target),tag);
                }else{assert!(!app.publication.dialog.as_ref().unwrap().full_scope_labels.contains_key(&target));}
                prepare_and_export_scope(&mut app,&mut tree,size,PublicationScope::Folder(target),&td,tag);
                assert_eq!(ProjectDatabase::open(&db_path).unwrap().list_pages().unwrap(),saved);
                assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),changes);
            }
        });
    }

    #[test]
    fn actual_pdf_many_scopes_scroll_and_long_current_chapter_export_exact_id(){
        let td=tempfile::tempdir().unwrap();let db_path=td.path().join("Большая рукопись PDF.nw");
        let db=ProjectDatabase::open(&db_path).unwrap();
        let family=if cfg!(target_os="windows"){"Arial"}else{"Noto Serif"};
        let long_title=format!("{}ФИНАЛ","Очень длинная текущая глава ".repeat(20));
        let current=db.create_page(&long_title,PageKind::Page,None).unwrap();
        db.update_page(current,&PagePatch{content:Some(format!("<html><body style='font-family:{family};font-size:12pt'><p>CURRENT_LONG_ZZ</p></body></html>")),..Default::default()}).unwrap();
        for i in 0..45{db.create_page(&format!("Папка {i:02}"),PageKind::Folder,None).unwrap();}
        let a=db.create_page("Дубликат",PageKind::Folder,None).unwrap();let b=db.create_page("Дубликат",PageKind::Folder,None).unwrap();
        for (f,marker) in [(a,"MANY_FIRST_ZZ"),(b,"MANY_SECOND_ZZ")]{
            let id=db.create_page("Глава",PageKind::Page,Some(f)).unwrap();
            db.update_page(id,&PagePatch{content:Some(format!("<html><body style='font-family:{family};font-size:12pt'><p>{marker}</p></body></html>")),..Default::default()}).unwrap();
        }
        let saved=db.list_pages().unwrap();
        crate::settings::with_test_file(td.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(db_path.clone());
            app.show_pages=true;app.show_world=true;apply(&mut app,Message::TreeSelect(current));
            let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));
            app.settings.dark=false;crate::set_dark_mode(false);let mut tree=Tree::empty();
            let changes=app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();
            open_pdf(&mut app,&mut tree,size);open_scope_menu(&mut app,&mut tree,size);
            let d=app.publication.dialog.as_ref().unwrap();assert_eq!(d.scopes.len(),49);
            let target=d.scopes.iter().find(|c|c.scope==PublicationScope::Folder(b)).unwrap().label.clone();
            assert_eq!(target,format!("Папка: Дубликат · #{b}"));
            let top=scope_labels(&app,&mut tree,size,Some("pdf-scope-many-top-light"));
            assert!(!top.iter().any(|(s,_)|s==&target),"expected target outside dropdown viewport");
            for _ in 0..12{
                let labels=scope_labels(&app,&mut tree,size,None);
                if labels.iter().any(|(s,r)|s==&target&&r.y>=20.&&r.y+r.height<=790.){break;}
                let at=labels.iter().rev().find(|(s,r)|s.starts_with("Папка: Папка ")&&r.y>20.&&r.y+r.height<790.).expect("visible scope row to scroll").1.center();
                for m in scope_event(&app,&mut tree,size,at,iced::mouse::Event::WheelScrolled{delta:iced::mouse::ScrollDelta::Pixels{x:0.,y:-240.}}){apply(&mut app,m);}
            }
            let bottom=scope_labels(&app,&mut tree,size,Some("pdf-scope-many-bottom-light"));
            for id in [a,b]{assert!(bottom.iter().any(|(s,_)|s==&format!("Папка: Дубликат · #{id}")));}
            choose_visible_scope(&mut app,&mut tree,size,PublicationScope::Folder(b),&bottom);
            prepare_and_export_scope(&mut app,&mut tree,size,PublicationScope::Folder(b),&td,"many-light");
            app.settings.dark=true;crate::set_dark_mode(true);
            open_pdf(&mut app,&mut tree,size);open_scope_menu(&mut app,&mut tree,size);
            let labels=scope_labels(&app,&mut tree,size,Some("pdf-scope-long-chapter-menu-dark"));
            let d=app.publication.dialog.as_ref().unwrap();let c=d.scopes.iter().find(|c|c.scope==PublicationScope::Chapter(current)).unwrap();
            assert!(c.label.starts_with("Текущая глава:")&&c.label.ends_with(&format!("#{current}")));
            assert!(crate::board_cards::label_width(&c.label,FONT_UI,false)<=PDF_SCOPE_LABEL_W);
            assert_eq!(d.full_scope_labels[&current],format!("Текущая глава: {long_title}"));
            choose_visible_scope(&mut app,&mut tree,size,PublicationScope::Chapter(current),&labels);
            verify_full_scope_preview(&mut app,&mut tree,size,PublicationScope::Chapter(current),"long-chapter-dark");
            prepare_and_export_scope(&mut app,&mut tree,size,PublicationScope::Chapter(current),&td,"long-chapter-dark");
            assert_eq!(ProjectDatabase::open(&db_path).unwrap().list_pages().unwrap(),saved);
            assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("select total_changes()",[],|r|r.get::<_,i64>(0)).unwrap(),changes);
        });
    }

    #[test]
    fn actual_localized_pdf_dialog_selects_exact_scope_at_minimum(){
        use crate::i18n::{Locale};use crate::i18n_catalog::{tr,UiKey};
        let td=tempfile::tempdir().unwrap();crate::settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("localized.pdf-source.nw");let db=ProjectDatabase::open(&path).unwrap();
            let chapter=db.create_page("Авторское имя · 原稿",PageKind::Page,None).unwrap();let saved=db.list_pages().unwrap();drop(db);
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
            let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));app.open_path(path.clone());
            for locale in Locale::ALL{
                app.settings.language=locale;let _=app.update(Message::Tool(crate::Tool::SetDark));
                // A dirty manuscript shows the save gate without preparing a PDF worker.
                app.editor_dirty_since=Some(std::time::Instant::now());let _=app.update(Message::Publication(Action::Open));
                let mut tree=Tree::empty();let d=app.publication.dialog.as_ref().expect("PDF opened");
                assert!(d.scopes.iter().any(|c|c.scope==PublicationScope::All&&c.label==tr(locale,UiKey::ExportWholeProject)));
                assert!(d.scopes.iter().any(|c|c.scope==PublicationScope::Chapter(chapter)&&c.label.contains("Авторское имя")));
                let labels=scope_labels(&app,&mut tree,size,Some(&format!("pdf-locale-{}",locale.code())));
                let rect=app.float_metrics.borrow()[&FloatKind::Publication].rect;
                for key in [UiKey::PdfLayoutExportTitle,UiKey::PdfSheetFormat,UiKey::PdfPublicationScope,UiKey::PdfMirrorMargins,UiKey::PdfSavePdf]{
                    let label=tr(locale,key);let (_,actual)=labels.iter().find(|(s,r)|s==label&&rect.contains(r.center())).unwrap_or_else(||panic!("missing {locale:?}/{key:?}",));
                    assert!(rect.contains(actual.center()));
                }
                // Deferred Display runs outside the view locale scope, but the choice carries its own locale.
                let format=FormatChoice(PaperFormat::A4,locale).to_string();assert!(format.contains("A4"));assert_eq!(format.contains("мм"),locale==Locale::Ru);
                let close=scope_choose_button(&app,&mut tree,size,tr(locale,UiKey::ExportClose),|m|matches!(m,Message::Publication(Action::Close)));
                apply(&mut app,close);assert!(!app.publication.open());app.editor_dirty_since=None;
                assert_eq!(ProjectDatabase::open(&path).unwrap().list_pages().unwrap(),saved);
            }
        });
    }

    #[test]
    fn actual_pdf_typed_diagnostic_keeps_legacy_details_and_projects_five_locales(){
        use crate::i18n::Locale;use crate::i18n_catalog::{UiKey,tr};
        let td=tempfile::tempdir().unwrap();let missing=td.path().join("does-not-exist");
        let error=match FontSet::load_local(Some(&missing)){Err(error)=>error,Ok(_)=>panic!("missing folder must fail")};
        assert_eq!(error.to_string(),"Font directory does not exist");
        let typed=error.downcast_ref::<writer_world_pdf::PdfDiagnostic>().expect("actual typed producer");
        assert_eq!(typed.code,"PdfFontDirectoryMissing");
        let arg=pdf_error_arg(error.as_ref());
        for locale in Locale::ALL{assert_eq!(arg.render(locale),tr(locale,UiKey::PdfFontDirectoryMissing));}
        assert!(!missing.exists());
    }

    #[cfg(target_os="linux")]
    #[test]
    fn audit57_actual_existing_cjk_font_missing_glyph_is_distinct(){
        use std::{fs,path::Path};
        let td=tempfile::tempdir().unwrap();
        let fonts_dir=td.path().join("fonts");fs::create_dir(&fonts_dir).unwrap();
        for (src,name) in [("/usr/share/fonts/truetype/noto/NotoSerif-Regular.ttf","NotoSerif-Regular.ttf"),
            ("/usr/share/fonts/opentype/noto/NotoSerifCJK-Regular.ttc","NotoSerifCJK-Regular.ttc")]{
            assert!(Path::new(src).is_file());fs::copy(src,fonts_dir.join(name)).unwrap();
        }
        let path=td.path().join("unsupported-glyph.nw");let db=ProjectDatabase::open(&path).unwrap();
        let page=db.create_page("Rare Han glyph",PageKind::Page,None).unwrap();
        // U+20000 is a real Han Extension B character, deliberately absent
        // from the two verified local CJK faces. No missing-family ambiguity.
        let html="<html><body style='font-family:Noto Serif;font-size:12pt'><p>English 中文 𠀀 日本語</p></body></html>";
        db.update_page(page,&PagePatch{content:Some(html.into()),..Default::default()}).unwrap();
        let original=db.get_page(page).unwrap().unwrap();
        let fonts=FontSet::load_local(Some(&fonts_dir)).unwrap();
        let error=match prepare_project_with_world_links(&db,PublicationScope::All,PrintConfig::book_a5(),&fonts,"Noto Serif",PrintWorldLinks::Strict){Ok(_)=>panic!("missing glyph must fail closed"),Err(e)=>e};
        let typed=error.downcast_ref::<writer_world_pdf::PdfDiagnostic>().unwrap();
        let nested=typed.nested.as_ref().unwrap().1.downcast_ref::<writer_world_pdf::PdfDiagnostic>().unwrap();
        assert_eq!(nested.code,"PdfCjkGlyphUnavailable");assert!(font_resolution_failed(error.as_ref()));
        for locale in crate::i18n::Locale::ALL{
            let warning=pdf_error_arg(error.as_ref()).render(locale);
            assert!(warning.contains("U+20000")&&warning.contains("TXT")&&warning.contains("HTML"),"{warning}");
            assert!(!warning.contains("{p0}"));eprintln!("Audit57 distinct glyph {locale:?}: {warning}");
        }
        let (send,recv)=mpsc::channel();let dir=fonts_dir.clone();
        let handle=std::thread::spawn(move||worker(recv,||FontSet::load_local(Some(&dir))));
        crate::settings::with_test_file(td.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(path.clone());
            let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));app.publication.worker=Some(send);
            let mut tree=Tree::empty();let(_,m)=locate(&app,&mut tree,size,false,|r|r.y<34.&&r.x>size.width-220.&&r.height>12.,|m|matches!(m,Message::ToggleMenu(Menu::Export)));apply(&mut app,m);
            let(_,m)=locate(&app,&mut tree,size,true,|r|r.height>10.&&r.width>20.,|m|matches!(m,Message::Publication(Action::Open)));apply(&mut app,m);
            let d=app.publication.dialog.as_ref().unwrap();assert!(d.ready.is_none()&&d.frame.is_none()&&!d.busy);assert_eq!(d.status,pdf_error_arg(error.as_ref()).render(crate::i18n::Locale::Ru));
            let save_at=scope_button(&app,&mut tree,size,tr(crate::i18n::Locale::Ru,UiKey::PdfSavePdf)).center();
            assert!(!scope_press(&app,&mut tree,size,save_at).iter().any(|m|matches!(m,Message::Publication(Action::Export))));
            frame(&app,&mut tree,size,1.,"audit57-ru-rare-glyph");
            assert_eq!(db.get_page(page).unwrap().unwrap(),original);
            let m=rendered_click(&app,&mut tree,size,tr(crate::i18n::Locale::Ru,UiKey::ExportClose),|m|matches!(m,Message::Publication(Action::Close)));apply(&mut app,m);assert!(!app.publication.open());
        });
        handle.join().unwrap();
    }

    #[cfg(target_os="linux")]
    #[test]
    fn audit57_actual_missing_cjk_font_retry_and_safe_export(){
        use std::{fs,path::Path,sync::atomic::AtomicUsize};
        use crate::i18n::Locale;
        use writer_world_core::{manuscript_export::{ManuscriptFormat,render_manuscript},publication::PublicationSnapshot};
        let regular=Path::new("/usr/share/fonts/truetype/noto/NotoSerif-Regular.ttf");
        let cjk=Path::new("/usr/share/fonts/opentype/noto/NotoSerifCJK-Regular.ttc");
        assert!(regular.is_file()&&cjk.is_file(),"required already installed local fixture fonts");
        let td=tempfile::tempdir().unwrap();
        let mut defects=vec![];
        for (locale,size,dark) in [(Locale::Ru,Size::new(1500.,800.),false),(Locale::Ja,Size::new(1500.,800.),true),(Locale::ZhHans,Size::new(1920.,900.),true)]{
            let tag=locale.code();
            let fonts_dir=td.path().join(format!("fonts-{tag}"));fs::create_dir(&fonts_dir).unwrap();
            fs::copy(regular,fonts_dir.join("NotoSerif-Regular.ttf")).unwrap();
            let path=td.path().join(format!("audit57-{tag}.nw"));let db=ProjectDatabase::open(&path).unwrap();
            let latin=db.create_page("Latin chapter",PageKind::Page,None).unwrap();
            let mixed=db.create_page("Mixed chapter",PageKind::Page,None).unwrap();
            let latin_html="<html><body style='font-family:Noto Serif;font-size:12pt'><p>Safe Latin Русский.</p></body></html>";
            let mixed_html="<html><body style='font-family:Noto Serif;font-size:12pt'><p>English Русский 中文 日本語 かなカナ。</p><table border='1'><tr><td>TABLE中文</td><td>日本語TABLE</td></tr></table></body></html>";
            db.update_page(latin,&PagePatch{content:Some(latin_html.into()),..Default::default()}).unwrap();
            db.update_page(mixed,&PagePatch{content:Some(mixed_html.into()),..Default::default()}).unwrap();
            let original=db.list_pages().unwrap();
            let (send,recv)=mpsc::channel();let load_count=Arc::new(AtomicUsize::new(0));
            let (dir,count)=(fonts_dir.clone(),load_count.clone());
            let handle=std::thread::spawn(move||worker(recv,||{count.fetch_add(1,Ordering::SeqCst);FontSet::load_local(Some(&dir))}));
            crate::settings::with_test_file(td.path().join(format!("{tag}.json")),||{
                let (mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(path.clone());
                apply(&mut app,Message::TreeSelect(latin));let _=app.update(Message::WindowResized(win,size.width,size.height));let _=app.update(Message::Tool(if dark{crate::Tool::SetDark}else{crate::Tool::SetLight}));
                app.settings.language=locale;app.publication.worker=Some(send);
                let mut tree=Tree::empty();
                let(_,m)=locate(&app,&mut tree,size,false,|r|r.y<34.&&r.x>size.width-220.&&r.height>12.,|m|matches!(m,Message::ToggleMenu(Menu::Export)));apply(&mut app,m);
                let(_,m)=locate(&app,&mut tree,size,true,|r|r.height>10.&&r.width>20.,|m|matches!(m,Message::Publication(Action::Open)));apply(&mut app,m);
                let apply_label=tr(locale,UiKey::PdfRefreshPreview);let save_label=tr(locale,UiKey::PdfSavePdf);
                let status=|app:&App|app.publication.dialog.as_ref().unwrap().status.clone();
                let verify_failed=|app:&mut App,tree:&mut Tree,stage:&str|{
                    let d=app.publication.dialog.as_ref().unwrap();assert!(!d.busy&&!d.picking&&d.ready.is_none()&&d.frame.is_none(),"unexpected export readiness");
                    let text=d.status.clone();
                    let expected=crate::i18n_catalog::format(locale,UiKey::PdfCjkFontUnavailable,&[("family","Noto Serif"),("p0","false"),("p1","false")]).unwrap();
                    assert!(text.contains(&expected),"actual localized font diagnostic: {text:?}");
                    let labels=scope_labels(app,tree,size,None);let dialog=app.float_metrics.borrow()[&FloatKind::Publication].rect;
                    let notice=labels.iter().find(|(s,b)|s==&text&&dialog.contains(b.center())).unwrap_or_else(||panic!("missing actual warning {text}: {labels:?}")).1;
                    assert!(notice.y+notice.height<=size.height+0.5,"warning outside viewport {notice:?}");
                    let save_at=scope_button(app,tree,size,save_label).center();
                    assert!(!scope_press(app,tree,size,save_at).iter().any(|m|matches!(m,Message::Publication(Action::Export))));
                    frame(app,tree,size,1.,&format!("audit57-{tag}-{stage}"));
                    assert!(app.publication.dialog.as_ref().unwrap().ready.is_none());
                };
                verify_failed(&mut app,&mut tree,"missing");
                eprintln!("Audit57 {tag} missing CJK font: {}; loader calls={}",status(&app),load_count.load(Ordering::SeqCst));
                // A valid Latin-only scope remains available, and switching
                // back to the failed whole manuscript must invalidate its
                // old prepared snapshot and any deferred save path.
                open_scope_menu(&mut app,&mut tree,size);let labels=scope_labels(&app,&mut tree,size,None);
                choose_visible_scope(&mut app,&mut tree,size,PublicationScope::Chapter(latin),&labels);
                let m=rendered_click(&app,&mut tree,size,apply_label,|m|matches!(m,Message::Publication(Action::Apply)));apply(&mut app,m);
                assert!(app.publication.dialog.as_ref().unwrap().ready.is_some());frame(&app,&mut tree,size,1.,&format!("audit57-{tag}-latin"));
                let m=rendered_click(&app,&mut tree,size,save_label,|m|matches!(m,Message::Publication(Action::Export)));let _picker=app.update(m);
                let stale=app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0;
                apply(&mut app,Message::Publication(Action::Picked(stale,None)));
                open_scope_menu(&mut app,&mut tree,size);let labels=scope_labels(&app,&mut tree,size,None);
                choose_visible_scope(&mut app,&mut tree,size,PublicationScope::All,&labels);
                let m=rendered_click(&app,&mut tree,size,apply_label,|m|matches!(m,Message::Publication(Action::Apply)));apply(&mut app,m);
                verify_failed(&mut app,&mut tree,"missing-again");
                let occupied=td.path().join(format!("keep-{tag}.pdf"));fs::write(&occupied,b"existing destination").unwrap();
                let late=td.path().join(format!("late-{tag}.pdf"));
                for destination in [occupied.clone(),late.clone()]{apply(&mut app,Message::Publication(Action::Picked(stale,Some(destination))));}
                assert_eq!(fs::read(&occupied).unwrap(),b"existing destination");assert!(!late.exists());
                // TXT/HTML are font-independent, preserve actual saved CJK
                // content including table cells; their menu is available once
                // the PDF panel is closed. No PDF text is altered for fallback.
                let snapshot=PublicationSnapshot::read(&db,PublicationScope::All).unwrap();
                for format in [ManuscriptFormat::Txt,ManuscriptFormat::Html]{
                    let bytes=render_manuscript(&snapshot,format).unwrap();let html=String::from_utf8(bytes).unwrap();
                    for token in ["中文","日本語","TABLE中文","日本語TABLE"]{assert!(html.contains(token));}
                }
                // Add a compatible already-installed local face to ONLY this
                // ephemeral resolver directory. No host font changes. User
                // keeps this same setup dialog and presses Refresh Preview.
                fs::copy(cjk,fonts_dir.join("NotoSerifCJK-Regular.ttc")).unwrap();
                let before=load_count.load(Ordering::SeqCst);
                let m=rendered_click(&app,&mut tree,size,apply_label,|m|matches!(m,Message::Publication(Action::Apply)));apply(&mut app,m);
                let d=app.publication.dialog.as_ref().unwrap();
                if d.ready.is_none(){
                    eprintln!("Audit57 {tag} retry failed: {} loader calls before={before} after={}",d.status,load_count.load(Ordering::SeqCst));
                    frame(&app,&mut tree,size,1.,&format!("audit57-{tag}-retry"));
                    defects.push(format!("{tag}: same-dialog Refresh Preview ignores newly available CJK face"));
                    // Baseline must still support the documented return/reopen recovery.
                    let m=rendered_click(&app,&mut tree,size,tr(locale,UiKey::ExportClose),|m|matches!(m,Message::Publication(Action::Close)));apply(&mut app,m);
                    open_pdf(&mut app,&mut tree,size);
                } else{assert!(load_count.load(Ordering::SeqCst)>before);}
                let d=app.publication.dialog.as_ref().unwrap();assert!(d.ready.is_some()&&d.frame.is_some());
                frame(&app,&mut tree,size,1.,&format!("audit57-{tag}-recovered"));
                let first_frame=match &d.frame.as_ref().unwrap().handle{ImageHandle::Rgba{pixels,..}=>pixels.clone(),_=>panic!("actual preview bytes")};
                let loaded=load_count.load(Ordering::SeqCst);
                let m=rendered_click(&app,&mut tree,size,apply_label,|m|matches!(m,Message::Publication(Action::Apply)));apply(&mut app,m);
                assert_eq!(load_count.load(Ordering::SeqCst),loaded,"ordinary successful preview must reuse font set");
                let d=app.publication.dialog.as_ref().unwrap();
                let ImageHandle::Rgba{pixels,..}=&d.frame.as_ref().unwrap().handle else{panic!("actual repeated preview bytes")};
                assert_eq!(pixels.as_ref(),first_frame.as_ref());
                // Existing valid preview is preserved on an occupied save
                // destination; real Save + OS callback cannot overwrite.
                let session=d.ready.unwrap();
                let m=rendered_click(&app,&mut tree,size,save_label,|m|matches!(m,Message::Publication(Action::Export)));let _picker=app.update(m);
                let request=app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0;
                apply(&mut app,Message::Publication(Action::Picked(request,Some(occupied.clone()))));
                assert_eq!(fs::read(&occupied).unwrap(),b"existing destination");
                assert_eq!(app.publication.dialog.as_ref().unwrap().ready,Some(session));
                let m=rendered_click(&app,&mut tree,size,save_label,|m|matches!(m,Message::Publication(Action::Export)));let _picker=app.update(m);
                let request=app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0;
                let output=td.path().join(format!("recovered-{tag}.pdf"));apply(&mut app,Message::Publication(Action::Picked(request,Some(output.clone()))));
                assert!(!app.publication.open());assert!(fs::read(&output).unwrap().starts_with(b"%PDF-"));
                if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){fs::copy(&output,PathBuf::from(dir).join(format!("audit57-{tag}-recovered.pdf"))).unwrap();}
                assert_eq!(db.list_pages().unwrap(),original);
            });
            handle.join().unwrap();
        }
        assert!(defects.is_empty(),"actual PDF font retry defects: {defects:?}");
    }

    #[test]
    fn actual_audit46_native_pdf_authored_cjk_mixed_text_preview_save_and_diagnostics(){
        use std::path::Path;
        // The integration fixture explicitly uses verified local OFL faces.
        // Product code never downloads or bundles these; missing fonts have
        // their own tested diagnostic, native Windows font set is unverified.
        if !Path::new("/usr/share/fonts/truetype/noto/NotoSerif-Regular.ttf").is_file() || !Path::new("/usr/share/fonts/opentype/noto/NotoSerifCJK-Regular.ttc").is_file(){eprintln!("Audit46 native CJK fixture skipped: local OFL test fonts not installed");return;}
        let td=tempfile::tempdir().unwrap();let path=td.path().join("Audit46.nw");
        let db=ProjectDatabase::open(&path).unwrap();let page=db.create_page("Mixed manuscript",PageKind::Page,None).unwrap();
        let family=if cfg!(target_os="windows"){"Arial"}else{"Noto Serif"};
        let first="English Русский 中文 日本語 かなカナ。";
        let adjacent="A中文Б日本語Z がガ。";
        let bold="粗体太字 Bold Ж";
        let long=(0..23).map(|i|format!("<p>ROW{i:02} 中文文字世界。 日本語の物語かなカナ。 English Русский。</p>")).collect::<String>();
        let unspaced="日本語の文章中文文字世界".repeat(16);
        let html=format!("<html><body style='font-family:{family};font-size:12pt'><p>{first}</p><p>{adjacent}</p><p><b>{bold}</b></p><table border='1'><tr><td>TABLE中文</td><td>日本語TABLE</td></tr></table><p>{unspaced}</p>{long}</body></html>");
        db.update_page(page,&PagePatch{content:Some(html.clone()),..Default::default()}).unwrap();let saved=db.get_page(page).unwrap().unwrap();drop(db);
        crate::settings::with_test_file(td.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(path.clone());
            apply(&mut app,Message::TreeSelect(page));let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));
            let mut tree=Tree::empty();open_pdf(&mut app,&mut tree,size);
            let m=rendered_click(&app,&mut tree,size,"Книга A5",|m|matches!(m,Message::Publication(Action::PresetA5)));apply(&mut app,m);
            let m=rendered_click(&app,&mut tree,size,"Обновить предпросмотр",|m|matches!(m,Message::Publication(Action::Apply)));apply(&mut app,m);
            let d=app.publication.dialog.as_ref().unwrap();eprintln!("Audit46 native preview status={:?}",d.status);
            let total=d.frame.as_ref().expect("real CJK print preview").total;assert!(total>1);
            let session=d.ready.unwrap();
            for i in 0..total{
                let d=app.publication.dialog.as_ref().unwrap();let f=d.frame.as_ref().unwrap();assert_eq!(f.index,i);assert_eq!(f.total,total);
                eprintln!("Audit46 print sheet {} of {total}: {}x{} at {:.2}x{:.2}pt",i+1,f.width,f.height,f.pt_w,f.pt_h);
                frame(&app,&mut tree,size,1.,&format!("audit46-native-preview-{i}"));
                if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){
                    let ImageHandle::Rgba{width,height,pixels,..}=&app.publication.dialog.as_ref().unwrap().frame.as_ref().unwrap().handle else{panic!("actual raw preview")};
                    ::image::save_buffer(PathBuf::from(dir).join(format!("audit46-sheet-{i}.png")),pixels.as_ref(),*width,*height,::image::ColorType::Rgba8).unwrap();
                }
                if i+1<total{let m=rendered_click(&app,&mut tree,size,"›",|m|matches!(m,Message::Publication(Action::Next)));apply(&mut app,m);}
            }
            // Actual button, injected native save callback; no overwrite or stale save.
            let existing=td.path().join("existing.pdf");std::fs::write(&existing,b"Do not overwrite").unwrap();
            let m=rendered_click(&app,&mut tree,size,"Сохранить PDF…",|m|matches!(m,Message::Publication(Action::Export)));let _native=app.update(m);let request=app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0;
            apply(&mut app,Message::Publication(Action::Picked(request,Some(existing.clone()))));
            assert_eq!(std::fs::read(&existing).unwrap(),b"Do not overwrite");assert_eq!(app.publication.dialog.as_ref().unwrap().ready,Some(session));
            let m=rendered_click(&app,&mut tree,size,"Сохранить PDF…",|m|matches!(m,Message::Publication(Action::Export)));let _native=app.update(m);let request=app.publication.dialog.as_ref().unwrap().pick_request.unwrap().0;
            let output=td.path().join("audit46-mixed.pdf");apply(&mut app,Message::Publication(Action::Picked(request,Some(output.clone()))));
            assert!(!app.publication.open()&&std::fs::read(&output).unwrap().starts_with(b"%PDF-"));
            if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){std::fs::copy(&output,PathBuf::from(dir).join("audit46-mixed.pdf")).unwrap();}
            assert_eq!(ProjectDatabase::open(&path).unwrap().get_page(page).unwrap().unwrap(),saved);
        });
        // Unsupported script and lack of an actual matching permitted italic
        // face still fail explicitly rather than substitute/flatten text.
        let db=ProjectDatabase::open(&path).unwrap();let fonts=FontSet::load_local(None).unwrap();
        for (text,code) in [("<p>Latin العربية 中文</p>","PdfComplexScriptUnsupported"),("<p><i>中文日本語</i></p>","PdfCjkFontUnavailable")]{
            if cfg!(target_os="windows")&&code=="PdfCjkFontUnavailable"{continue;}
            db.update_page(page,&PagePatch{content:Some(format!("<html><body style='font-family:{family};font-size:12pt'>{text}</body></html>")),..Default::default()}).unwrap();
            let error=match prepare_project_with_world_links(&db,PublicationScope::All,PrintConfig::book_a5(),&fonts,family,PrintWorldLinks::Strict){Ok(_)=>panic!("unsupported {code} must fail"),Err(e)=>e};
            let typed=error.downcast_ref::<writer_world_pdf::PdfDiagnostic>().unwrap();let nested=typed.nested.as_ref().unwrap().1.downcast_ref::<writer_world_pdf::PdfDiagnostic>().unwrap();
            assert_eq!(nested.code,code);for locale in crate::i18n::Locale::ALL{let msg=pdf_error_arg(error.as_ref()).render(locale);eprintln!("{code} {locale:?}: {msg}");assert!(!msg.contains("{p0}")&&!msg.contains("{family}"));}
        }
        // No permitted CJK font in the selected local directory: a controlled
        // failure with useful advice, rather than a tofu/empty exported PDF.
        db.update_page(page,&PagePatch{content:Some(format!("<html><body style='font-family:{family};font-size:12pt'><p>中文日本語</p></body></html>")),..Default::default()}).unwrap();
        let restricted=FontSet::load_local(Some(Path::new("/usr/share/fonts/truetype/noto"))).unwrap();
        let error=match prepare_project_with_world_links(&db,PublicationScope::All,PrintConfig::book_a5(),&restricted,family,PrintWorldLinks::Strict){Ok(_)=>panic!("missing local CJK faces must fail"),Err(e)=>e};
        let typed=error.downcast_ref::<writer_world_pdf::PdfDiagnostic>().unwrap();let nested=typed.nested.as_ref().unwrap().1.downcast_ref::<writer_world_pdf::PdfDiagnostic>().unwrap();assert_eq!(nested.code,"PdfCjkFontUnavailable");eprintln!("Absent local CJK face: {error}");
        // An explicitly authored CJK face is used directly, not replaced by a
        // guessed locale family. Existing strict style/embedding checks stay on.
        db.update_page(page,&PagePatch{content:Some("<html><body style='font-family:Noto Serif CJK JP;font-size:12pt'><p>日本語がガ。</p></body></html>".into()),..Default::default()}).unwrap();
        let prepared=prepare_project_with_world_links(&db,PublicationScope::All,PrintConfig::book_a5(),&fonts,family,PrintWorldLinks::Strict).unwrap();
        assert_eq!(prepared.page_count(),1);let preview=prepared.preview_page(0,&fonts,366,520).unwrap();assert_eq!(preview.total,1);
        let direct=prepared.export(&fonts,||false).unwrap();assert!(direct.starts_with(b"%PDF-"));
        if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){std::fs::write(PathBuf::from(dir).join("audit46-explicit-jp.pdf"),direct).unwrap();}
    }

}
