//! Native project creation transitions. A shell/storage stall cannot pin the UI reducer.
use std::fmt;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use iced::window::raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle, WindowHandle,
};
use iced::{window, Task};
use craftistory_core::{models::PageKind, storage::{ProjectDatabase,DEFAULT_PROJECT_EXTENSION,has_project_extension}};
use crate::i18n::{self, Key, Locale};
use crate::i18n_notice::Arg;
use crate::i18n_catalog::UiKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Choosing,
    Creating,
}

pub(super) struct Created {
    pub db: ProjectDatabase,
    pub page_id: i64,
}

// Iced's public Message enum is clonable; the SQLite connection itself is not.
// This transfers a single owning connection from the blocking worker to the UI.
#[derive(Clone)]
pub(super) struct Reply(Arc<Mutex<Option<Result<Created, Arg>>>>);

impl fmt::Debug for Reply {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("ProjectCreationReply")
    }
}

impl Reply {
    pub fn from_result(result: Result<Created, Arg>) -> Self {
        Self(Arc::new(Mutex::new(Some(result))))
    }

    pub fn take(self) -> Option<Result<Created, Arg>> {
        self.0.lock().ok()?.take()
    }
}

// rfd 0.15 wants both handle traits, while Iced 0.13 gives a borrowed native window handle.
struct WindowsOwner<'a>(WindowHandle<'a>);

impl HasWindowHandle for WindowsOwner<'_> {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        Ok(self.0)
    }
}

impl HasDisplayHandle for WindowsOwner<'_> {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

fn default_filename(locale:Locale)->String {
    format!("{}.{}",i18n::tr(locale,Key::NewProjectFilename),DEFAULT_PROJECT_EXTENSION)
}

/// A blocked resource destination retains only a transient suggestion;
/// the user still chooses/accepts a path in the ordinary native save dialog.
pub(super) fn destination_suggestion(directory:Option<&Path>,retry:Option<&Path>,locale:Locale)->(String,Option<PathBuf>){
    let filename=retry.and_then(Path::file_name).map(|name|name.to_string_lossy().into_owned())
        .unwrap_or_else(||default_filename(locale));
    let folder=retry.and_then(Path::parent).filter(|path|path.is_dir())
        .or_else(||directory.filter(|path|path.is_dir())).map(Path::to_path_buf);
    (filename,folder)
}

fn save_dialog(directory: Option<&Path>, retry:Option<&Path>, locale: Locale) -> rfd::AsyncFileDialog {
    let (filename,folder)=destination_suggestion(directory,retry,locale);
    let dialog = rfd::AsyncFileDialog::new()
        .set_title(i18n::tr(locale, Key::NewProjectDialog))
        .add_filter(i18n::tr(locale, Key::NewProjectFilter), &[DEFAULT_PROJECT_EXTENSION])
        .set_file_name(filename);
    if let Some(folder) = folder { dialog.set_directory(folder) } else { dialog }
}

fn pick_path(dialog: rfd::AsyncFileDialog) -> Task<Option<PathBuf>> {
    Task::perform(async move { dialog.save_file().await }, |file| {
        file.map(|file| file.path().to_path_buf())
    })
}

pub(super) fn pick_destination(owner: Option<window::Id>, directory: Option<PathBuf>, retry:Option<PathBuf>, locale: Locale) -> Task<Option<PathBuf>> {
    pick_save_dialog_with(owner, move || save_dialog(directory.as_deref(),retry.as_deref(),locale))
}

pub(super) fn pick_save_dialog(owner: Option<window::Id>, make_dialog: fn() -> rfd::AsyncFileDialog) -> Task<Option<PathBuf>> {
    pick_save_dialog_with(owner,make_dialog)
}

pub(super) fn pick_save_dialog_with(owner: Option<window::Id>, make_dialog: impl FnOnce() -> rfd::AsyncFileDialog + Send + 'static) -> Task<Option<PathBuf>> {
    if let Some(id) = owner {
        window::run_with_handle(id, move |handle| {
            let dialog = make_dialog();
            if matches!(handle.as_raw(), RawWindowHandle::Win32(_)) {
                dialog.set_parent(&WindowsOwner(handle))
            } else {
                dialog
            }
        }).then(pick_path)
    } else {
        pick_path(make_dialog())
    }
}

fn pick_folder(dialog: rfd::AsyncFileDialog) -> Task<Option<PathBuf>> {
    Task::perform(async move { dialog.pick_folder().await }, |folder| folder.map(|f| f.path().to_path_buf()))
}

pub(super) fn pick_directory(owner: Option<window::Id>, directory: Option<PathBuf>, locale: Locale) -> Task<Option<PathBuf>> {
    let make_dialog=move || {
        let dialog=rfd::AsyncFileDialog::new().set_title(i18n::tr(locale,Key::FolderDialog));
        if let Some(path)=directory.as_deref().filter(|path| path.is_dir()) { dialog.set_directory(path) } else { dialog }
    };
    if let Some(id)=owner {
        window::run_with_handle(id,move |handle| {
            let dialog=make_dialog();
            if matches!(handle.as_raw(),RawWindowHandle::Win32(_)){dialog.set_parent(&WindowsOwner(handle))}else{dialog}
        }).then(pick_folder)
    } else { pick_folder(make_dialog()) }
}

pub(super) fn normalized_path(mut path: PathBuf) -> PathBuf {
    if path.extension().map_or(true, |ext| !ext.eq_ignore_ascii_case(DEFAULT_PROJECT_EXTENSION)) {
        path.set_extension(DEFAULT_PROJECT_EXTENSION);
    }
    path
}

// The unpublished private candidate used .craftistory; an explicit old
// database open remains valid, but this suffix is never advertised/registered.
// Avoid silently creating a new sibling that would share any old assets.
fn occupied_project_suffix(path:&Path)->bool{
    has_project_extension(path)||path.extension().is_some_and(|ext|ext.eq_ignore_ascii_case("craftistory"))
}

/// Match the existing asset import naming convention without creating,
/// deleting, adopting, or inspecting contents of any resource folder.
fn resource_destination(path:&Path)->PathBuf{
    let stem=path.file_stem().map(|name|name.to_string_lossy()).unwrap_or_default();
    let folder=path.parent().filter(|dir|!dir.as_os_str().is_empty()).unwrap_or_else(||Path::new("."));
    folder.join(format!("{stem}_assets"))
}

fn verify_resource_destination(path:&Path)->Result<(),Arg>{
    match std::fs::symlink_metadata(path){
        Ok(_)=>Err(Arg::catalog(UiKey::ProjectResourcePathOccupied,vec![("p0",Arg::literal(path.display().to_string()))])),
        Err(error) if error.kind()==ErrorKind::NotFound=>Ok(()),
        Err(error)=>Err(path_error(UiKey::ProjectResourcePathCheckFailed,path,Arg::literal(error.to_string()))),
    }
}

#[cfg(test)]
thread_local!{
    // Deterministic race fixture at the exact pre-publication boundary.
    // No hook, state, or callback exists in the production executable.
    static BEFORE_PROJECT_PUBLISH:std::cell::RefCell<Option<Box<dyn FnOnce()>>>=std::cell::RefCell::new(None);
}

fn existing_file(path: &Path) -> Arg {
    Arg::catalog(UiKey::ProjectFileExists,vec![("p0",Arg::literal(path.display().to_string()))])
}
fn path_error(key:UiKey,path:&Path,error:Arg)->Arg{
    Arg::catalog(key,vec![("p0",Arg::literal(path.display().to_string())),("error",error)])
}
fn detail_error(key:UiKey,error:Arg)->Arg{Arg::catalog(key,vec![("error",error)])}

#[cfg(test)]
pub(super) fn create_at(path: PathBuf) -> Result<Created, Arg> {
    create_at_with_format(path, 0)
}
#[cfg(test)]
pub(super) fn create_at_with_format(path:PathBuf,format:usize)->Result<Created,Arg>{
    create_at_with_locale(path,format,Locale::Ru)
}
fn create_at_with_locale(path: PathBuf, format: usize, locale:Locale) -> Result<Created, Arg> {
    if format >= super::PAGE_FORMATS.len() { return Err(Arg::catalog(UiKey::ProjectInvalidPaper,vec![])); }
    let normalized = normalized_path(path.clone());
    // If the user selected an existing legacy project by its old suffix,
    // refuse creation rather than silently making a sibling with .cstory.
    // This leaves the original database and sidecars untouched.
    if normalized != path && occupied_project_suffix(&path) {
        match std::fs::symlink_metadata(&path) {
            Ok(_) => return Err(existing_file(&path)),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(path_error(UiKey::ProjectVerifyFailed,&path,Arg::literal(error.to_string()))),
        }
    }
    let path = normalized;
    // symlink_metadata also treats a dangling symlink as an occupied filename.
    match std::fs::symlink_metadata(&path) {
        Ok(_) => return Err(existing_file(&path)),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(path_error(UiKey::ProjectVerifyFailed,&path,Arg::literal(error.to_string()))),
    }

    // Create a complete database next to the destination and atomically install it
    // without replacing anything. Checking exists() alone does not close the race.
    let folder = path.parent().filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    // Resource folders are keyed by file stem, not extension. Never create a
    // sibling project of the same stem that would silently share assets.
    // Windows usually resolves case via its filesystem; also scan actual
    // entries on every OS for case-sensitive folders and mixed suffixes.
    #[cfg(windows)]
    for suffix in ["nw","storyproj","craftistory"]{
        let sibling=path.with_extension(suffix);
        match std::fs::symlink_metadata(&sibling){
            Ok(_) => return Err(existing_file(&sibling)),
            Err(error) if error.kind()==ErrorKind::NotFound=>{},
            Err(error)=>return Err(path_error(UiKey::ProjectVerifyFailed,&sibling,Arg::literal(error.to_string()))),
        }
    }
    for entry in std::fs::read_dir(folder)
        .map_err(|error|path_error(UiKey::ProjectVerifyFailed,&path,Arg::literal(error.to_string())))?{
        let entry=entry.map_err(|error|path_error(UiKey::ProjectVerifyFailed,&path,Arg::literal(error.to_string())))?;
        let sibling=entry.path();
        if sibling.file_stem()==path.file_stem() && occupied_project_suffix(&sibling){
            return Err(existing_file(&sibling));
        }
    }
    let resources=resource_destination(&path);
    verify_resource_destination(&resources)?;
    let working = tempfile::Builder::new().prefix(".craftistory-new-").suffix(&format!(".{}",DEFAULT_PROJECT_EXTENSION))
        .tempfile_in(folder)
        .map_err(|error| path_error(UiKey::ProjectCreateFailed,&path,Arg::literal(error.to_string())))?
        .into_temp_path();
    let db = ProjectDatabase::open_with_initial_board_title(&working,crate::i18n_catalog::tr(locale,UiKey::ProjectInitialBoardName))
        .map_err(|error| path_error(UiKey::ProjectCreateDatabaseFailed,&path,crate::i18n_core_error::core_error_arg(&error)))?;
    db.set_project_setting("page_format", &serde_json::json!(format))
        .map_err(|error| detail_error(UiKey::ProjectSaveFormatFailed,crate::i18n_core_error::core_error_arg(&error)))?;
    let page_id = db.create_page(crate::i18n_catalog::tr(locale,UiKey::ProjectInitialPageName),PageKind::Page,None)
        .map_err(|error| detail_error(UiKey::ProjectCreateFirstPageFailed,crate::i18n_core_error::core_error_arg(&error)))?;
    db.close().map_err(|error| detail_error(UiKey::ProjectFinishDatabaseFailed,crate::i18n_core_error::core_error_arg(&error)))?;

    #[cfg(test)]
    BEFORE_PROJECT_PUBLISH.with(|slot|{let hook=slot.borrow_mut().take();if let Some(hook)=hook{hook();}});
    // An orphan resource path can appear while the temporary DB is prepared.
    // Recheck before publication; on refusal TempPath removes only our temp DB.
    verify_resource_destination(&resources)?;
    working.persist_noclobber(&path).map_err(|error| {
        if error.error.kind() == ErrorKind::AlreadyExists {
            existing_file(&path)
        } else {
            Arg::catalog(UiKey::ProjectSaveNewFailed,vec![("p0",Arg::literal(path.display().to_string())),("p1",Arg::literal(error.error.to_string()))])
        }
    })?;
    let db = ProjectDatabase::open(&path).map_err(|error|
        path_error(UiKey::ProjectCreatedOpenFailed,&path,crate::i18n_core_error::core_error_arg(&error)))?;
    Ok(Created { db, page_id })
}

pub(super) async fn create_on_worker(path: PathBuf, format: usize, locale:Locale) -> Reply {
    let (send, receive) = iced::futures::channel::oneshot::channel();
    let worker = std::thread::Builder::new().name("ww-create-project".into()).spawn(move || {
        let _ = send.send(create_at_with_locale(path,format,locale));
    });
    let result = match worker {
        Ok(_) => receive.await.unwrap_or_else(|_| Err(Arg::catalog(UiKey::ProjectCreationInterrupted,vec![]))),
        Err(error) => Err(detail_error(UiKey::ProjectLaunchCreationFailed,Arg::literal(error.to_string()))),
    };
    Reply::from_result(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn creates_and_reopens_a_new_cyrillic_filename_in_each_supported_form() {
        let dir = tempfile::tempdir().unwrap();
        for (requested, expected) in [
            ("Мой проект.nv", "Мой проект.cstory"),
            ("Без расширения", "Без расширения.cstory"),
            ("Верхний.CSTORY", "Верхний.CSTORY"),
            ("Обычный.cstory", "Обычный.cstory"),
            ("Новый.nw", "Новый.cstory"),
            ("Новый старый.storyproj", "Новый старый.cstory"),
            // Windows native dialogue may already append the selected suffix.
            ("Имя.nv.cstory", "Имя.nv.cstory"),
        ] {
            let created = create_at(dir.path().join(requested)).unwrap();
            let dest = dir.path().join(expected);
            assert_eq!(created.db.path(), dest);
            let page = created.db.get_page(created.page_id).unwrap().unwrap();
            assert_eq!(page.title, "Новая страница");
            created.db.close().unwrap();
            let reopened = ProjectDatabase::open(&dest).unwrap();
            assert_eq!(reopened.list_pages().unwrap().len(), 1);
            assert_eq!(reopened.connection().query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0)).unwrap(), "ok");
        }
        assert!(!dir.path().join("Мой проект.nv").exists());
    }

    #[test]
    fn actual_project_worker_captures_locale_without_translating_filename(){
        let dir=tempfile::tempdir().unwrap();
        for(locale,title)in [(Locale::Ru,"Новая страница"),(Locale::En,"New page"),(Locale::ZhHans,"新页面"),(Locale::Ja,"新しいページ"),(Locale::Es,"Página nueva")]{
            let filename=format!("QA authored {{i}} 名 {}.cstory",locale.code());let path=dir.path().join(filename);
            // The thread-local render guard intentionally remains RU; the
            // worker receives the actual locale explicitly.
            let reply=iced::futures::executor::block_on(create_on_worker(path.clone(),0,locale));
            let created=reply.take().unwrap().unwrap();assert_eq!(created.db.path(),path);
            assert_eq!(created.db.get_page(created.page_id).unwrap().unwrap().title,title);
            assert_eq!(created.db.get_default_board().unwrap().unwrap().title,crate::i18n_catalog::tr(locale,UiKey::ProjectInitialBoardName));
            created.db.close().unwrap();
            assert_eq!(ProjectDatabase::open(&path).unwrap().list_pages().unwrap()[0].title,title);
        }
    }

    #[test]
    fn direct_and_normalized_collisions_do_not_change_any_existing_bytes_or_pages() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("Проект.cstory");
        let project = create_at(existing.clone()).unwrap();
        project.db.create_page("Существующий текст", PageKind::Page, None).unwrap();
        project.db.close().unwrap();
        let before = fs::read(&existing).unwrap();
        for requested in [existing.clone(), dir.path().join("Проект.nv")] {
            let Err(error) = create_at(requested) else { panic!("opened existing project as new") };
            assert!(error.contains("уже существует"), "{error}");
        }
        assert_eq!(fs::read(&existing).unwrap(), before);
        assert_eq!(ProjectDatabase::open(&existing).unwrap().list_pages().unwrap().len(), 2);
    }

    #[test]
    fn craftistory_defaults_and_existing_legacy_file_selection_never_rename_or_overwrite(){
        use crate::i18n_catalog;
        let dir=tempfile::tempdir().unwrap();
        for locale in Locale::ALL{
            let filename=default_filename(locale);
            assert!(filename.ends_with(".cstory"));
            assert_eq!(filename,format!("{}.{}",i18n_catalog::tr(locale,UiKey::ProjectDefaultFilename),DEFAULT_PROJECT_EXTENSION));
        }
        assert_eq!(craftistory_core::storage::PROJECT_OPEN_EXTENSIONS,["cstory","nw","storyproj"]);
        // NTFS is normally case-insensitive. Keep all six suffix cases but
        // give each test fixture an independent stem and resource directory.
        for (index,suffix) in ["nw","NW","storyproj","StoRyPrOj","craftistory","CRAFTISTORY"].into_iter().enumerate(){
            let path=dir.path().join(format!("old-{index}-{suffix}.{suffix}"));
            let db=ProjectDatabase::open(&path).unwrap();
            let id=db.create_page("Старое название",PageKind::Page,None).unwrap();
            db.close().unwrap();
            let resource_dir=dir.path().join(format!("{}_assets",path.file_stem().unwrap().to_string_lossy()));
            fs::create_dir(&resource_dir).unwrap();
            let resource=resource_dir.join("original.bin");
            fs::write(&resource,b"existing project resource").unwrap();
            let before=fs::read(&path).unwrap();
            let Err(error)=create_at(path.clone())else{panic!("selected legacy project was treated as new");};
            assert!(error.contains("уже существует"));
            assert_eq!(fs::read(&path).unwrap(),before);
            assert!(!path.with_extension("cstory").exists());
            // Explicit new suffix must not create another project sharing
            // this old file's stem-derived resource directory.
            let Err(error)=create_at(path.with_extension("cstory"))else{panic!("new project shared old resource directory");};
            assert!(error.contains("уже существует"));
            assert!(!path.with_extension("cstory").exists());
            assert_eq!(fs::read(&path).unwrap(),before);
            assert_eq!(fs::read(&resource).unwrap(),b"existing project resource");
            assert_eq!(fs::read_dir(&resource_dir).unwrap().count(),1);
            let reopened=ProjectDatabase::open_existing_manuscript(&path).unwrap();
            assert_eq!(reopened.get_page(id).unwrap().unwrap().title,"Старое название");
        }
        let mixed=dir.path().join("Uppercase.CsToRy");
        let project=create_at(mixed.clone()).unwrap();
        project.db.close().unwrap();
        let before=fs::read(&mixed).unwrap();
        let Err(error)=create_at(mixed.with_extension("cstory"))else{panic!("case-only sibling shares resources");};
        assert!(error.contains("уже существует"));
        assert_eq!(fs::read(&mixed).unwrap(),before);
    }

    // Actual Iced welcome button/creation modal → native picker completion
    // (synthetic path) → real worker Task output → ordinary reducer.
    fn audit82_begin_picker(app:&mut crate::App,tree:&mut iced::advanced::widget::Tree){
        use crate::{Message,Tool,UiKey};
        use crate::toolbar_dropdown::tests::{format_labels,click};
        use std::time::{Instant,Duration};
        let size=iced::Size::new(1500.,800.);
        let at=|app:&crate::App,tree:&mut iced::advanced::widget::Tree,key:UiKey|{
            let label=crate::i18n_catalog::tr(app.settings.language,key);
            format_labels(app,tree,size).into_iter().find(|(text,_)|text==label)
                .unwrap_or_else(||panic!("missing actual creation label {label:?}")).1.center()
        };
        let point=at(app,tree,UiKey::ShellCreateProject);
        let m=click(app,tree,size,point).into_iter().find(|m|matches!(m,Message::Tool(Tool::New))).expect("real welcome creation button");
        let _=app.update(m);
        let request=app.creation_draft.as_ref().unwrap().request;
        let _=app.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
        let point=at(app,tree,UiKey::ShellNextEllipsis);
        let m=click(app,tree,size,point).into_iter().find(|m|matches!(m,Message::CreationAccept(r)if *r==request)).expect("real creation Next");
        // Do not open the OS dialog in Linux software tests. Supply exactly
        // the picker completion message, then execute its actual worker task.
        let _=app.update(m);
        assert_eq!(app.project_creation,Some(Phase::Choosing));
    }
    fn audit82_create_from_welcome(app:&mut crate::App,tree:&mut iced::advanced::widget::Tree,path:PathBuf){
        use crate::Message;
        use iced::futures::{executor::block_on,StreamExt};
        audit82_begin_picker(app,tree);
        let task=app.update(Message::NewProjectPath(Some(path)));
        assert_eq!(app.project_creation,Some(Phase::Creating));
        let stream=iced_runtime::task::into_stream(task).expect("creation worker task");
        let outputs=block_on(stream.collect::<Vec<_>>());
        let mut prepared=outputs.into_iter().filter_map(|a|match a{
            iced_runtime::Action::Output(m @ Message::NewProjectPrepared(_))=>Some(m),
            _=>None,
        });
        let result=prepared.next().expect("actual worker completion");
        assert!(prepared.next().is_none());
        let _=app.update(result);
        assert!(app.project_creation.is_none());
    }

    #[test]
    fn audit82_actual_orphan_asset_destination_refuses_and_safe_retry(){
        use crate::{App,Message,PagePatch};
        use iced::{Size,advanced::widget::Tree};
        use crate::toolbar_dropdown::tests::{format_labels,frame};
        let td=tempfile::tempdir().unwrap();
        let size=Size::new(1500.,800.);
        let old_image=td.path().join("old.png");
        let new_image=td.path().join("new.png");
        image::RgbaImage::from_pixel(8,8,image::Rgba([255,0,0,255])).save(&old_image).unwrap();
        image::RgbaImage::from_pixel(8,8,image::Rgba([0,255,0,255])).save(&new_image).unwrap();
        let old_path=td.path().join("История.nw");
        let old=ProjectDatabase::open(&old_path).unwrap();
        let page=old.create_page("Старое содержание",PageKind::Page,None).unwrap();
        let old_rel=old.add_asset(&old_image).unwrap();
        old.update_page(page,&PagePatch{content:Some(format!("<p>Old</p><p><img src=\"{old_rel}\"></p>")),..Default::default()}).unwrap();
        let old_resource=old.resolve_asset_path(&old_rel);
        let old_bytes=fs::read(&old_resource).unwrap();
        let resource_dir=old_resource.parent().unwrap().to_path_buf();
        old.close().unwrap();
        // User moved only the old database; its real resource folder remains.
        let moved=td.path().join("Archived.nw");fs::rename(&old_path,&moved).unwrap();
        assert!(!old_path.exists());assert_eq!(fs::read_dir(&resource_dir).unwrap().count(),1);
        let target=td.path().join("История.cstory");
        crate::settings::with_test_file(td.path().join("audit82-settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));let _=app.update(Message::WindowResized(win,size.width,size.height));
            let mut tree=Tree::empty();
            for locale in Locale::ALL{
                app.settings.language=locale;
                audit82_create_from_welcome(&mut app,&mut tree,target.clone());
                assert!(app.project.is_none()&&!target.exists());
                assert!(app.settings.recent.is_empty());
                assert_eq!(app.project_creation_path.as_ref(),Some(&target));
                let exact=crate::i18n_catalog::format(locale,UiKey::ProjectResourcePathOccupied,&[("p0",&resource_dir.display().to_string())]).unwrap();
                assert_eq!(app.display_notice(&app.status),exact);
                let name=resource_dir.file_name().unwrap().to_string_lossy();
                assert!(format_labels(&app,&mut tree,size).iter().any(|(label,bounds)|label.contains(name.as_ref())&&bounds.y>=0.&&bounds.y+bounds.height<=size.height),
                    "actual conflict status missing/clipped in {locale:?}");
                frame(&app,&mut tree,size,1.,&format!("audit82-resource-conflict-{}",locale.code()));
                assert_eq!(fs::read(&old_resource).unwrap(),old_bytes);
                assert_eq!(fs::read_dir(&resource_dir).unwrap().count(),1);
                // The exact same suggestion helper feeds the real native save dialog.
                let (filename,folder)=destination_suggestion(None,app.project_creation_path.as_deref(),locale);
                assert_eq!(filename,target.file_name().unwrap().to_string_lossy());
                assert_eq!(folder.as_deref(),target.parent());
            }
            // Canceling the next native picker abandons the one-shot suggestion.
            audit82_begin_picker(&mut app,&mut tree);
            assert!(app.project_creation_path.is_none());
            let _=app.update(Message::NewProjectPath(None));
            assert!(app.project_creation_path.is_none()&&app.project.is_none());
            // Reproduce the refusal again, then use an actual explicit retry
            // and choose a different name. No folder is created until import.
            audit82_create_from_welcome(&mut app,&mut tree,target.clone());
            assert_eq!(app.project_creation_path.as_ref(),Some(&target));
            let retry=td.path().join("Новая история.cstory");
            let fresh_resources=resource_destination(&retry);
            assert!(!fresh_resources.exists());
            audit82_create_from_welcome(&mut app,&mut tree,retry.clone());
            assert!(app.project_creation_path.is_none()&&!fresh_resources.exists());
            assert_eq!(app.project.as_ref().unwrap().db.path(),retry.as_path());
            let db=&app.project.as_ref().unwrap().db;
            let stored=db.add_asset(&new_image).unwrap();
            assert_eq!(db.resolve_asset_path(&stored).parent(),Some(fresh_resources.as_path()));
            assert_eq!(fs::read_dir(&fresh_resources).unwrap().count(),1);
            assert_eq!(fs::read(&old_resource).unwrap(),old_bytes);
            assert_eq!(fs::read_dir(&resource_dir).unwrap().count(),1);
            assert!(!target.exists());
            frame(&app,&mut tree,size,1.,"audit82-explicit-retry-new-project");
            eprintln!("FIXED native create blocked in five locales; exact retry filename/folder retained; new distinct project has lazy separate assets");
        });
        let archived=ProjectDatabase::open_existing_manuscript(&moved).unwrap();
        assert!(archived.get_page(page).unwrap().unwrap().content.contains(&old_rel));
        assert_eq!(archived.resolve_asset_path(&old_rel),old_resource);
        assert_eq!(fs::read(archived.resolve_asset_path(&old_rel)).unwrap(),old_bytes);
        drop(archived);
        let blocker=td.path().join("Файл_assets");fs::write(&blocker,b"existing ordinary file").unwrap();
        let empty=td.path().join("空_assets");fs::create_dir(&empty).unwrap();
        let readonly=td.path().join("Lectura_assets");fs::create_dir(&readonly).unwrap();
        let sentinel=readonly.join("resource.png");fs::copy(&old_image,&sentinel).unwrap();
        let sentinel_bytes=fs::read(&sentinel).unwrap();
        #[cfg(unix)]
        let restore_permissions={
            use std::os::unix::fs::PermissionsExt;
            struct Restore(PathBuf,std::fs::Permissions);
            impl Drop for Restore{fn drop(&mut self){let _=fs::set_permissions(&self.0,self.1.clone());}}
            let original=fs::metadata(&readonly).unwrap().permissions();
            fs::set_permissions(&readonly,std::fs::Permissions::from_mode(0o500)).unwrap();
            Restore(readonly.clone(),original)
        };
        crate::settings::with_test_file(td.path().join("audit82-other-settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));let _=app.update(Message::WindowResized(win,size.width,size.height));
            let mut tree=Tree::empty();
            for (name,resource) in [("Файл",&blocker),("空",&empty),("Lectura",&readonly)]{
                let target=td.path().join(format!("{name}.cstory"));
                audit82_create_from_welcome(&mut app,&mut tree,target.clone());
                assert!(app.project.is_none()&&!target.exists());
                assert_eq!(app.project_creation_path.as_ref(),Some(&target));
                assert!(app.status.contains(&resource.display().to_string()));
                frame(&app,&mut tree,size,1.,&format!("audit82-occupied-{name}"));
            }
            assert_eq!(fs::read(&blocker).unwrap(),b"existing ordinary file");
            assert!(fs::metadata(&blocker).unwrap().is_file());
            assert_eq!(fs::read_dir(&empty).unwrap().count(),0);
            assert_eq!(fs::read(&sentinel).unwrap(),sentinel_bytes);
            assert_eq!(fs::read_dir(&readonly).unwrap().count(),1);
            // Cancel before the picker also clears the pending old name.
            let _=app.update(Message::Tool(crate::Tool::New));
            let req=app.creation_draft.as_ref().unwrap().request;
            let _=app.update(Message::CreationCancel(req));
            assert!(app.project_creation_path.is_none()&&app.project.is_none());
            // Choosing a vanished suggestion folder should retain only the
            // intended filename and fall back to the configured existing folder.
            let vanished=td.path().join("gone").join("Intent.cstory");
            let (filename,folder)=destination_suggestion(Some(td.path()),Some(&vanished),Locale::En);
            assert_eq!(filename,"Intent.cstory");assert_eq!(folder.as_deref(),Some(td.path()));
            // Opening an existing project abandons a prior new-project suggestion.
            let blocked=td.path().join("Файл.cstory");
            audit82_create_from_welcome(&mut app,&mut tree,blocked.clone());
            assert_eq!(app.project_creation_path.as_ref(),Some(&blocked));
            app.open_path(moved.clone());
            assert!(app.project_creation_path.is_none());
            assert_eq!(app.project.as_ref().unwrap().db.path(),moved.as_path());
            assert_eq!(fs::read(&old_resource).unwrap(),old_bytes);
        });
        #[cfg(unix)]
        drop(restore_permissions);
        assert_eq!(fs::read_dir(td.path()).unwrap().filter_map(Result::ok)
            .filter(|f| f.file_name().to_string_lossy().starts_with(".craftistory-new-")).count(),0);
    }

    #[test]
    fn audit82_resource_path_appears_before_publish_never_installs_database(){
        let td=tempfile::tempdir().unwrap();
        let path=td.path().join("Race.cstory");
        let folder=resource_destination(&path);
        let late=folder.clone();
        let sentinel=folder.join("preserve.bin");
        BEFORE_PROJECT_PUBLISH.with(|slot|*slot.borrow_mut()=Some(Box::new(move||{
            fs::create_dir(&late).unwrap();
            fs::write(late.join("preserve.bin"),b"appeared during worker preparation").unwrap();
        })));
        let result=create_at(path.clone());
        BEFORE_PROJECT_PUBLISH.with(|slot|{slot.borrow_mut().take();});
        let Err(error)=result else{panic!("new DB published after a late resource conflict");};
        assert!(matches!(error,Arg::Catalog{key:UiKey::ProjectResourcePathOccupied,..}));
        assert!(!path.exists());
        assert_eq!(fs::read(&sentinel).unwrap(),b"appeared during worker preparation");
        assert_eq!(fs::read_dir(&folder).unwrap().count(),1);
        assert_eq!(fs::read_dir(td.path()).unwrap().count(),1,"temporary DB/sidecars not removed");
    }

    #[test]
    fn concurrent_creates_publish_only_one_valid_project() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("Одно имя.cstory");
        let gate = Arc::new(std::sync::Barrier::new(4));
        let workers = (0..4).map(|_| {
            let (gate, name) = (gate.clone(), dest.clone());
            std::thread::spawn(move || { gate.wait(); create_at(name).is_ok() })
        }).collect::<Vec<_>>();
        let count = workers.into_iter().map(|worker| worker.join().unwrap()).filter(|ok| *ok).count();
        assert_eq!(count, 1);
        assert_eq!(ProjectDatabase::open(dest).unwrap().list_pages().unwrap().len(), 1);
        assert_eq!(fs::read_dir(dir.path()).unwrap().filter_map(Result::ok)
            .filter(|f| f.file_name().to_string_lossy().starts_with(".craftistory-new-")).count(), 0);
    }

    #[test]
    fn invalid_destination_is_visible_and_leaves_no_fake_project() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().join("Несуществующая папка");
        let dest = parent.join("Проект.cstory");
        let Err(error) = create_at(dest.clone()) else { panic!("created in missing folder") };
        assert!(error.contains("Не удалось"), "{error}");
        assert!(!dest.exists() && !parent.exists());
    }
}
