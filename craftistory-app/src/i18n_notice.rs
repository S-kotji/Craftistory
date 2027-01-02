//! Display-only projection of an app notice. Canonical RU text remains an
//! exact compatibility value until every legacy producer is migrated. Typed
//! kind is independent of translated text, and stale metadata cannot attach
//! itself to a newly written, unrelated legacy status.
use crate::{App, i18n::Locale, i18n_catalog::{self,UiKey}};

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(super) enum Kind{
    General, Opened, BoardCounts, MapSelection, SettingsError,
    JsonExportError, VnExportError, VnExportCanceled, CardMoveFailed,
    Clipboard, WorldCategoryLoadError,
}

/// A literal is user/path/OS text and is never translated/reparsed. A Catalog
/// argument is a typed nested diagnostic, rendered again on every locale change.
#[derive(Debug,Clone)]
pub(super) enum Arg{
    Literal(String),
    Catalog{key:UiKey,args:Vec<(&'static str,Arg)>},
    Join{separator:&'static str,parts:Vec<Arg>},
    Transform{value:Box<Arg>,transform:fn(&str)->String},
}
impl Arg{
    pub(super) fn literal(value:impl Into<String>)->Self{Self::Literal(value.into())}
    pub(super) fn catalog(key:UiKey,args:Vec<(&'static str,Arg)>)->Self{Self::Catalog{key,args}}
    pub(super) fn join(separator:&'static str,parts:Vec<Arg>)->Self{Self::Join{separator,parts}}
    pub(super) fn transform(value:Arg,transform:fn(&str)->String)->Self{Self::Transform{value:Box::new(value),transform}}
    pub(super) fn render(&self,locale:Locale)->String{
        match self{Self::Literal(value)=>value.clone(),Self::Catalog{key,args}=>render(locale,*key,args),
            Self::Join{separator,parts}=>parts.iter().map(|part|part.render(locale)).collect::<Vec<_>>().join(separator),
            Self::Transform{value,transform}=>transform(&value.render(locale))}
    }
}
impl From<&str> for Arg {fn from(value:&str)->Self{Self::literal(value)}}
impl From<String> for Arg {fn from(value:String)->Self{Self::literal(value)}}
impl std::fmt::Display for Arg {fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.write_str(&self.render(Locale::Ru))}}
impl Arg {
    #[cfg(test)]
    pub(super) fn contains(&self,fragment:&str)->bool{self.render(Locale::Ru).contains(fragment)}
}
fn render(locale:Locale,key:UiKey,args:&[(&'static str,Arg)])->String{
    let rendered=args.iter().map(|(name,value)|(*name,value.render(locale))).collect::<Vec<_>>();
    let refs=rendered.iter().map(|(name,value)|(*name,value.as_str())).collect::<Vec<_>>();
    match i18n_catalog::format(locale,key,&refs){Ok(text)=>text,Err(error)=>{
        debug_assert!(false,"Invalid typed notice {key:?}: {error:?}");format!("[{key:?}]")
    }}
}
#[derive(Debug,Clone)]
pub(super) struct Notice{
    kind:Kind,
    body:Arg,
    legacy:String,
}
impl Notice{
    fn new(kind:Kind,body:Arg)->Self{
        let legacy=body.render(Locale::Ru);
        Self{kind,body,legacy}
    }
    pub(super) fn initial(key:UiKey)->Self{Self::new(Kind::General,Arg::catalog(key,vec![]))}
    fn render(&self,locale:Locale)->String{self.body.render(locale)}
}
impl App{
    /// A producer supplies explicit typed kind and original/preformatted arguments.
    /// Core error detail is an argument; do not parse arbitrary error strings.
    pub(super) fn set_notice(&mut self,kind:Kind,key:UiKey,args:&[(&'static str,&str)]){
        self.set_notice_args(kind,key,args.iter().map(|(name,value)|(*name,Arg::literal(*value))).collect());
    }
    pub(super) fn set_notice_args(&mut self,kind:Kind,key:UiKey,args:Vec<(&'static str,Arg)>){
        self.set_notice_arg(kind,Arg::catalog(key,args));
    }
    pub(super) fn set_notice_arg(&mut self,kind:Kind,body:Arg){
        let notice=Notice::new(kind,body);
        self.status=notice.legacy.clone();
        self.localized_notice=Some(notice);
    }
    pub(super) fn set_notice_label(&mut self,kind:Kind,key:UiKey){self.set_notice(kind,key,&[]);}
    pub(super) fn current_notice_kind(&self)->Option<Kind>{
        self.localized_notice.as_ref().filter(|notice|notice.legacy==self.status).map(|notice|notice.kind)
    }
    /// Transitional fallback only for not-yet-migrated producers (tracked by
    /// coverage audit). A typed producer is always classified by its own kind.
    pub(super) fn notice_is(&self,kind:Kind,legacy:impl FnOnce(&str)->bool)->bool{
        self.current_notice_kind().map_or_else(||legacy(&self.status),|actual|actual==kind)
    }
    pub(super) fn current_notice_arg(&self)->Arg{
        self.localized_notice.as_ref().filter(|notice|notice.legacy==self.status)
            .map_or_else(||Arg::literal(self.status.clone()),|notice|notice.body.clone())
    }
    pub(super) fn display_notice(&self,canonical:&str)->String{
        if canonical==self.status {
            if let Some(notice)=self.localized_notice.as_ref().filter(|notice|notice.legacy==canonical){
                return notice.render(self.settings.language);
            }
        }
        canonical.to_owned()
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn toolbar_choices_preserve_canonical_ids_across_all_locales(){
        use crate::{style_options,align_options,list_options,localized_choices,selected_localized_choice};
        let groups=[
            (style_options(),vec![UiKey::ShellPlainText,UiKey::ShellHeading1,UiKey::ShellHeading2,UiKey::ShellHeading3,UiKey::ShellHeading4]),
            (align_options(),vec![UiKey::ShellLeft,UiKey::ShellAlignCenter,UiKey::ShellRight,UiKey::ShellJustify]),
            (list_options(),vec![UiKey::ShellListNone,UiKey::ShellBullets,UiKey::ShellDigits,UiKey::ShellLetters,UiKey::ShellRomanCompact]),
        ];
        for (canonical,keys) in groups{
            for locale in Locale::ALL{
                i18n_catalog::with_locale(locale,||{
                    let options=localized_choices(canonical.clone(),&keys);
                    assert_eq!(options.len(),canonical.len());
                    for (n,choice) in options.iter().enumerate(){
                        assert_eq!(choice.canonical,canonical[n]);
                        assert_eq!(choice.label,i18n_catalog::tr(locale,keys[n]));
                        assert_eq!(selected_localized_choice(&options,Some(canonical[n].clone())).unwrap(),*choice);
                    }
                });
            }
        }
    }
    #[test]
    fn localized_notice_preserves_canonical_identity_and_does_not_reparse_values(){
        let (mut app,_)=App::new();
        let title="Автор {p0}: 世界";
        app.set_notice(Kind::Opened,UiKey::ShellOpenedNamed,&[("p0",title)]);
        assert_eq!(app.status,format!("Открыто: {title}"));
        for locale in Locale::ALL{
            app.settings.language=locale;
            assert_eq!(app.current_notice_kind(),Some(Kind::Opened));
            assert_eq!(app.display_notice(&app.status),i18n_catalog::format(locale,UiKey::ShellOpenedNamed,&[("p0",title)]).unwrap());
            assert!(app.display_notice(&app.status).contains(title));
            assert!(app.notice_is(Kind::Opened,|_|false));
            assert!(!app.notice_is(Kind::JsonExportError,|_|true));
        }
        app.set_notice_args(Kind::General,UiKey::ShellSaveError,vec![("error",Arg::catalog(UiKey::ShellImageAddTargetChanged,vec![]))]);
        assert_eq!(app.status,"Ошибка сохранения: Изображение не добавлено: цель выбора изменилась.");
        for locale in Locale::ALL{
            app.settings.language=locale;
            let nested=i18n_catalog::tr(locale,UiKey::ShellImageAddTargetChanged);
            assert_eq!(app.display_notice(&app.status),i18n_catalog::format(locale,UiKey::ShellSaveError,&[("error",nested)]).unwrap());
        }
        app.status="Новая независимая ошибка".into();
        assert_eq!(app.current_notice_kind(),None);
        assert_eq!(app.display_notice(&app.status),app.status);
        assert!(!app.notice_is(Kind::Opened,|_|false));
        app.status="Экспорт не выполнен: старая проверка".into();
        assert!(app.notice_is(Kind::JsonExportError,|s|s.starts_with("Экспорт не выполнен:")));
    }
}
