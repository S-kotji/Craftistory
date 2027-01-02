//! Optional, user-initiated registration for the portable Craftistory file
//! type. No startup code writes the registry. Never touch UserChoice or HKLM.
use std::ffi::OsString;
use std::path::PathBuf;
use craftistory_core::storage::DEFAULT_PROJECT_EXTENSION;

/// Explorer passes exactly one quoted file path. Do not interpret options,
/// filenames of unrelated types, or multiple arguments as an open request.
/// The caller still routes --mcp first and validates the existing database.
pub(super) fn launch_project_arg(args:impl IntoIterator<Item=OsString>)->Option<PathBuf>{
    let mut args=args.into_iter();
    let path=PathBuf::from(args.next()?);
    if args.next().is_some(){return None;}
    path.extension().and_then(|ext|ext.to_str())
        .is_some_and(|ext|ext.eq_ignore_ascii_case(DEFAULT_PROJECT_EXTENSION)).then_some(path)
}

#[cfg(any(test,target_os="windows"))]
mod registration {
    use std::io;

    const PROG_ID:&str="Craftistory.Project";
    const CLASS:&str=r"Software\Classes\Craftistory.Project";
    // Derive every class path from the same canonical project suffix
    // used by project creation and native open dialogs.
    fn extension_key()->String{format!(r"Software\Classes\.{}",super::DEFAULT_PROJECT_EXTENSION)}
    fn open_with_key()->String{format!(r"{}\OpenWithProgids",extension_key())}
    fn user_choice_key()->String{format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.{}\UserChoice",super::DEFAULT_PROJECT_EXTENSION)}
    const ICON_RESOURCE:i32=2;

    #[derive(Debug,Clone,Copy,PartialEq,Eq)]
    pub(crate) enum Outcome {
        Registered,
        OtherDefaultPreserved,
    }
    #[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
    enum Hive { User, Machine }
    trait Registry {
        fn read(&self,hive:Hive,key:&str,name:&str)->io::Result<Option<String>>;
        /// Every write is implicitly HKCU; there is no machine-write API.
        fn write(&mut self,key:&str,name:&str,value:&str)->io::Result<()>;
        fn open_with(&mut self,key:&str)->io::Result<()>;
    }

    fn own(value:Option<&str>)->bool{
        value.is_some_and(|v|v.eq_ignore_ascii_case(PROG_ID))
    }
    fn foreign(value:Option<&str>)->bool{
        value.is_some_and(|v|!v.trim().is_empty()&&!own(Some(v)))
    }
    struct AssociationState{
        user_default:Option<String>,
        machine_default:Option<String>,
        user_choice:Option<String>,
    }
    impl AssociationState{
        fn read(registry:&impl Registry)->io::Result<Self>{
            Ok(Self{
                user_default:registry.read(Hive::User,&extension_key(),"")?,
                machine_default:registry.read(Hive::Machine,&extension_key(),"")?,
                user_choice:registry.read(Hive::User,&user_choice_key(),"ProgId")?,
            })
        }
        fn other_default(&self)->bool{
            foreign(self.user_default.as_deref())||foreign(self.machine_default.as_deref())
                ||self.user_choice.as_deref().is_some_and(|v|!own(Some(v)))
        }
    }

    fn executable_values(exe:&str)->io::Result<(String,String)>{
        // This is a Windows Shell command string, not a command interpreter.
        // Fail closed on ambiguous paths/placeholder characters instead of
        // applying lossy conversion or inventing escaping for executable names.
        let bytes=exe.as_bytes();
        let absolute_drive=bytes.first().is_some_and(u8::is_ascii_alphabetic)
            &&bytes.get(1)==Some(&b':')&&bytes.get(2).is_some_and(|b|matches!(*b,b'\\'|b'/'));
        let absolute_unc=exe.starts_with(r"\\");
        if !(absolute_drive||absolute_unc)||!exe.to_ascii_lowercase().ends_with(".exe")
            ||exe.chars().any(|c|c=='"'||c=='%'||c.is_control()){
            return Err(io::Error::new(io::ErrorKind::InvalidInput,"Invalid portable executable path"));
        }
        // Negative icon index is a resource identifier, not icon ordinal.
        let icon=format!("\"{exe}\",-{ICON_RESOURCE}");
        let command=format!("\"{exe}\" \"%1\"");
        Ok((icon,command))
    }

    fn register(registry:&mut impl Registry,exe:&str)->io::Result<Outcome>{
        let(icon,command)=executable_values(exe)?;
        // Read all potentially competing choices before writing anything.
        // Registry access failures are not equivalent to absent values.
        let initial=AssociationState::read(registry)?;
        registry.write(CLASS,"","Craftistory project")?;
        registry.write(&format!(r"{CLASS}\DefaultIcon"),"",&icon)?;
        registry.write(&format!(r"{CLASS}\shell\open\command"),"",&command)?;
        registry.open_with(&open_with_key())?;
        // A different program may have registered since the initial read.
        // Read again and never replace a foreign association or UserChoice.
        let state=AssociationState::read(registry)?;
        if initial.other_default()||state.other_default(){return Ok(Outcome::OtherDefaultPreserved);}
        // An existing UserChoice (ours) is authoritative; leave it and all
        // current default values untouched. Otherwise claim only an unowned
        // per-user extension when neither registry scope names another app.
        if state.user_choice.is_none()&&!own(state.user_default.as_deref())
            &&!own(state.machine_default.as_deref()){
            registry.write(&extension_key(),"",PROG_ID)?;
        }
        Ok(Outcome::Registered)
    }

    #[cfg(target_os="windows")]
    pub(crate) fn register_current_user()->io::Result<Outcome>{
        use winreg::{RegKey,RegValue};
        use winreg::enums::{HKEY_CURRENT_USER,HKEY_LOCAL_MACHINE,REG_NONE};
        struct WindowsRegistry;
        impl Registry for WindowsRegistry{
            fn read(&self,hive:Hive,key:&str,name:&str)->io::Result<Option<String>>{
                let root=RegKey::predef(match hive{Hive::User=>HKEY_CURRENT_USER,Hive::Machine=>HKEY_LOCAL_MACHINE});
                let opened=match root.open_subkey(key){
                    Ok(key)=>key,
                    Err(error) if error.kind()==io::ErrorKind::NotFound=>return Ok(None),
                    Err(error)=>return Err(error),
                };
                match opened.get_value::<String,_>(name){
                    Ok(value)=>Ok(Some(value)),
                    Err(error) if error.kind()==io::ErrorKind::NotFound=>Ok(None),
                    Err(error)=>Err(error),
                }
            }
            fn write(&mut self,key:&str,name:&str,value:&str)->io::Result<()>{
                let(root,_)=RegKey::predef(HKEY_CURRENT_USER).create_subkey(key)?;
                root.set_value(name,&value)
            }
            fn open_with(&mut self,path:&str)->io::Result<()>{
                let(key,_)=RegKey::predef(HKEY_CURRENT_USER).create_subkey(path)?;
                key.set_raw_value(PROG_ID,&RegValue{bytes:Vec::<u8>::new().into(),vtype:REG_NONE})
            }
        }
        let exe=std::env::current_exe()?;
        if !exe.is_absolute()||!exe.is_file(){
            return Err(io::Error::new(io::ErrorKind::NotFound,"Portable executable not found"));
        }
        let path=exe.to_str().ok_or_else(||io::Error::new(io::ErrorKind::InvalidData,"Unsupported executable path"))?;
        let outcome=register(&mut WindowsRegistry,path)?;
        // Invalidate Explorer's association/icon cache after explicit registration.
        #[link(name="shell32")]
        unsafe extern "system" {
            fn SHChangeNotify(event:i32,flags:u32,item1:*const std::ffi::c_void,item2:*const std::ffi::c_void);
        }
        const SHCNE_ASSOCCHANGED:i32=0x0800_0000;
        const SHCNF_IDLIST:u32=0;
        // SAFETY: documented association-changed event with null PIDLs.
        unsafe{SHChangeNotify(SHCNE_ASSOCCHANGED,SHCNF_IDLIST,std::ptr::null(),std::ptr::null())};
        Ok(outcome)
    }

    #[cfg(test)]
    mod tests{
        use super::*;
        use std::collections::BTreeMap;
        const EXT:&str=r"Software\Classes\.cstory";
        const OPEN_WITH:&str=r"Software\Classes\.cstory\OpenWithProgids";
        const USER_CHOICE:&str=r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.cstory\UserChoice";
        #[derive(Default)]
        struct FakeRegistry{
            values:BTreeMap<(Hive,String,String),String>,
            writes:Vec<(String,String,String)>,
            read_error:bool,
            competing_write:bool,
        }
        impl FakeRegistry{
            fn put(&mut self,hive:Hive,key:&str,name:&str,value:&str){
                self.values.insert((hive,key.into(),name.into()),value.into());
            }
            fn get(&self,hive:Hive,key:&str,name:&str)->Option<&str>{
                self.values.get(&(hive,key.into(),name.into())).map(String::as_str)
            }
        }
        impl Registry for FakeRegistry{
            fn read(&self,hive:Hive,key:&str,name:&str)->io::Result<Option<String>>{
                if self.read_error{return Err(io::Error::new(io::ErrorKind::PermissionDenied,"registry unreadable"));}
                Ok(self.get(hive,key,name).map(str::to_owned))
            }
            fn write(&mut self,key:&str,name:&str,value:&str)->io::Result<()>{
                self.put(Hive::User,key,name,value);
                self.writes.push((key.into(),name.into(),value.into()));
                if self.competing_write&&key==CLASS{
                    self.put(Hive::User,EXT,"","Other.NewApp");
                }
                Ok(())
            }
            fn open_with(&mut self,key:&str)->io::Result<()>{
                self.write(key,PROG_ID,"")
            }
        }
        const EXE:&str=r"C:\Писатель, тест\Craftistory.exe";
        fn assert_scoped(reg:&FakeRegistry){
            assert!(reg.writes.iter().all(|(key,_,_)|
                key==CLASS||key.starts_with(&format!(r"{CLASS}\"))||key==EXT||key==OPEN_WITH));
            assert!(reg.writes.iter().all(|(key,_,_)|!key.contains(".nw")&&!key.contains("UserChoice")));
            assert_eq!(reg.get(Hive::User,OPEN_WITH,PROG_ID),Some(""));
            assert_eq!(reg.get(Hive::User,&format!(r"{CLASS}\DefaultIcon"),""),
                Some(r#""C:\Писатель, тест\Craftistory.exe",-2"#));
            assert_eq!(reg.get(Hive::User,&format!(r"{CLASS}\shell\open\command"),""),
                Some(r#""C:\Писатель, тест\Craftistory.exe" "%1""#));
        }
        #[test]
        fn unclaimed_craftistory_registers_distinct_icon_and_quoted_explorer_open(){
            let mut reg=FakeRegistry::default();
            reg.put(Hive::User,r"Software\Classes\.nw","","Legacy.Editor");
            reg.put(Hive::User,r"Software\Classes\.story","","Different.StoryEditor");
            reg.put(Hive::User,r"Software\Classes\.craftistory","","Different.PrivateEditor");
            reg.put(Hive::User,r"Software\Classes\.storyproj","","Legacy.Project");
            assert_eq!(register(&mut reg,EXE).unwrap(),Outcome::Registered);
            assert_scoped(&reg);
            assert_eq!(reg.get(Hive::User,EXT,""),Some(PROG_ID));
            assert_eq!(reg.get(Hive::User,r"Software\Classes\.nw",""),Some("Legacy.Editor"));
            assert_eq!(reg.get(Hive::User,r"Software\Classes\.story",""),Some("Different.StoryEditor"));
            assert_eq!(reg.get(Hive::User,r"Software\Classes\.craftistory",""),Some("Different.PrivateEditor"));
            assert_eq!(reg.get(Hive::User,r"Software\Classes\.storyproj",""),Some("Legacy.Project"));
        }
        #[test]
        fn foreign_user_machine_and_userchoice_defaults_are_preserved(){
            for (hive,key,name) in [(Hive::User,EXT,""),(Hive::Machine,EXT,""),(Hive::User,USER_CHOICE,"ProgId")]{
                let mut reg=FakeRegistry::default();reg.put(hive,key,name,"Other.Editor");
                assert_eq!(register(&mut reg,EXE).unwrap(),Outcome::OtherDefaultPreserved);
                assert_scoped(&reg);
                assert_eq!(reg.get(hive,key,name),Some("Other.Editor"));
                assert!(reg.writes.iter().all(|(key,_,_)|key!=EXT&&key!=USER_CHOICE));
            }
        }
        #[test]
        fn existing_own_choice_is_retained_and_portable_location_can_be_re_registered(){
            let mut reg=FakeRegistry::default();reg.put(Hive::User,EXT,"",PROG_ID);
            reg.put(Hive::User,USER_CHOICE,"ProgId",PROG_ID);
            reg.put(Hive::User,&format!(r"{CLASS}\DefaultIcon"),"",r#"D:\Old.exe,-2"#);
            assert_eq!(register(&mut reg,EXE).unwrap(),Outcome::Registered);
            assert_scoped(&reg);
            assert!(reg.writes.iter().all(|(key,_,_)|key!=EXT&&key!=USER_CHOICE));
            assert_eq!(reg.get(Hive::User,USER_CHOICE,"ProgId"),Some(PROG_ID));
        }
        #[test]
        fn registry_read_or_executable_validation_failure_is_fail_closed(){
            for exe in ["relative.exe",r#"C:\bad"quote.exe"#,r"C:\file%1.exe","C:\\bad\nname.exe",r"C:\file.txt"]{
                let mut reg=FakeRegistry::default();
                assert!(register(&mut reg,exe).is_err(),"{exe:?}");
                assert!(reg.writes.is_empty());
            }
            let mut reg=FakeRegistry{read_error:true,..Default::default()};
            assert!(register(&mut reg,EXE).is_err());
            assert!(reg.writes.is_empty());
        }
        #[test]
        fn rechecks_before_claiming_default_after_competing_registration(){
            let mut reg=FakeRegistry{competing_write:true,..Default::default()};
            assert_eq!(register(&mut reg,EXE).unwrap(),Outcome::OtherDefaultPreserved);
            assert_scoped(&reg);
            assert_eq!(reg.get(Hive::User,EXT,""),Some("Other.NewApp"));
            assert!(reg.writes.iter().all(|(key,_,_)|key!=EXT));
        }
    }
}

#[cfg(target_os="windows")]
pub(super) use registration::{register_current_user,Outcome};

#[cfg(test)]
#[test]
fn launch_argument_only_one_exact_craftistory_extension(){
    let route=|args:&[&str]|launch_project_arg(args.iter().copied().map(OsString::from));
    let path=r"C:\Мир и сюжет\Новая история.CSTORY";
    assert_eq!(route(&[path]),Some(PathBuf::from(path)));
    for accepted in ["a.cstory","a.CsToRy"]{assert_eq!(route(&[accepted]),Some(PathBuf::from(accepted)));}
    for args in [&[][..],&["--mcp"][..],&["--mcp",path][..],&["--project",path][..],
        &["a.nw"][..],&["a.storyproj"][..],&["a.story"][..],&["a.craftistory"][..],&["a.CRAFTISTORY"][..],&["a.cstory.exe"][..],&["a.cstory","b.cstory"][..]]{
        assert_eq!(route(args),None);
    }
}
