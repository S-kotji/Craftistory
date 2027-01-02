//! Shared typed UI string runtime. The generated definitions contain no user
//! content or persisted schema aliases, and every key has all five locales.
//! App view/update scope is synchronous and RAII-restored; native task closures
//! must capture an explicit Locale. Canvas programs retain their own locale
//! and reenter this scope when actually drawing/measuring.
use crate::i18n::{FormatError, Locale};
use std::cell::Cell;

include!("i18n_catalog_entries.rs");
macro_rules! define_catalog {
    ($( $key:ident => ($raw:expr, $normalized:expr, $fields:expr, $behavior:expr), )+) => {
        #[derive(Debug,Clone,Copy,PartialEq,Eq,Hash)]
        pub enum UiKey { $( $key ),+ }
        impl UiKey {
            pub const ALL: &'static [Self] = &[$(Self::$key),+];
            pub fn from_code(code:&str)->Option<Self>{match code{$(stringify!($key)=>Some(Self::$key),)+_=>None}}
            pub const fn code(self)->&'static str{match self{$(Self::$key=>stringify!($key)),+}}
            const fn raw_values(self)->[&'static str;5] { match self { $(Self::$key=>$raw),+ } }
            const fn normalized_values(self)->[&'static str;5] { match self { $(Self::$key=>$normalized),+ } }
            pub const fn fields(self)->&'static [&'static str] { match self { $(Self::$key=>$fields),+ } }
            /// True means the caller must separate typed behavior/storage from display.
            pub const fn behavior_review(self)->bool { match self { $(Self::$key=>$behavior),+ } }
        }
    };
}
catalog_entries!(define_catalog);

const fn index(locale:Locale)->usize {
    match locale{Locale::Ru=>0,Locale::En=>1,Locale::ZhHans=>2,Locale::Ja=>3,Locale::Es=>4}
}

/// Static display text. If a key has parameters, call format()/f() instead.
/// Raw lookup intentionally preserves source syntax for literal-brace UI labels.
pub const fn tr(locale:Locale,key:UiKey)->&'static str { key.raw_values()[index(locale)] }

thread_local! { static CURRENT:Cell<Locale>=const{Cell::new(Locale::Ru)}; }
/// Restores the previous synchronous view/update locale even during unwinding.
/// Do not hold this guard across an await or pass it between threads.
#[must_use]
pub struct LocaleGuard{previous:Locale,_not_send:std::marker::PhantomData<std::rc::Rc<()>>}
impl Drop for LocaleGuard{fn drop(&mut self){CURRENT.set(self.previous);}}
pub fn enter(locale:Locale)->LocaleGuard{
    LocaleGuard{previous:CURRENT.replace(locale),_not_send:std::marker::PhantomData}
}
pub fn current_locale()->Locale{CURRENT.get()}
pub fn with_locale<R>(locale:Locale,callback:impl FnOnce()->R)->R{let _scope=enter(locale);callback()}
pub fn t(key:UiKey)->&'static str{tr(current_locale(),key)}

// Values are not rescanned: user-authored names and native paths may contain
// braces, quotes, arbitrary Unicode, and even strings that resemble fields.
fn format_named(template:&str,args:&[(&str,&str)])->Result<String,FormatError>{
    let mut out=String::with_capacity(template.len());let mut rest=template;
    while let Some(at)=rest.find(['{','}']){
        out.push_str(&rest[..at]);let suffix=&rest[at..];
        if suffix.starts_with("{{"){out.push('{');rest=&suffix[2..];continue;}
        if suffix.starts_with("}}"){out.push('}');rest=&suffix[2..];continue;}
        if suffix.starts_with('}'){return Err(FormatError::MalformedTemplate);}
        let end=suffix.find('}').ok_or(FormatError::MalformedTemplate)?;
        let field=&suffix[1..end];
        if field.is_empty()||!field.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_'){return Err(FormatError::MalformedTemplate);}
        let value=args.iter().find(|(name,_)|*name==field).ok_or(FormatError::MissingArgument)?.1;
        out.push_str(value);rest=&suffix[end+1..];
    }
    out.push_str(rest);Ok(out)
}

/// Dynamic display text. Supply normalized names exactly; anonymous Rust
/// placeholders use p0,p1,… in source order. Preformat numeric presentation
/// (`{:02}`, `{:.1}`, etc.) in Rust and pass the resultant string. Named Rust
/// captures preserve names. The generated catalog keeps each locale's ordering.
pub fn format(locale:Locale,key:UiKey,args:&[(&str,&str)])->Result<String,FormatError>{
    let expected=key.fields();
    for (i,(name,_)) in args.iter().enumerate(){
        if args[..i].iter().any(|(prior,_)|prior==name){return Err(FormatError::DuplicateArgument);}
        if !expected.contains(name){return Err(FormatError::UnknownArgument);}
    }
    if expected.iter().any(|name|!args.iter().any(|(other,_)|other==name)){return Err(FormatError::MissingArgument);}
    if expected.is_empty(){return Ok(tr(locale,key).to_owned());}
    format_named(key.normalized_values()[index(locale)],args)
}
/// Convenient for verified synchronous view labels. A bad call is explicit,
/// not a hidden Russian fallback. Debug/test runs fail at the wrong key/args.
pub fn f(key:UiKey,args:&[(&str,&str)])->String{
    match format(current_locale(),key,args){Ok(value)=>value,Err(error)=>{
        debug_assert!(false,"invalid catalog arguments: {key:?}: {error:?}");
        format!("[{:?}]",key)
    }}
}

// UI only. Keep the existing Basic path for RU/Latin labels so accepted
// Russian geometry and manuscript metrics do not change; mixed CJK text
// requires fallback shaping even when the interface language itself is RU.
// This helper does not apply to the rich manuscript's separate layout metrics.
pub fn localized_text_in<'a>(locale:Locale,value:impl Into<String>)->iced::widget::Text<'a>{
    use iced::widget::text::Shaping;
    let value=value.into();
    let has_cjk=value.chars().any(|c|matches!(c,'\u{3040}'..='\u{30ff}'|'\u{3400}'..='\u{9fff}'|'\u{f900}'..='\u{faff}'|'\u{20000}'..='\u{2ffff}'));
    let mut out=iced::widget::text(value);
    if has_cjk||matches!(locale,Locale::ZhHans|Locale::Ja){
        out=out.shaping(Shaping::Advanced);
        #[cfg(target_os="windows")]
        let font=match locale{Locale::ZhHans=>Some("Microsoft YaHei UI"),Locale::Ja=>Some("Yu Gothic UI"),_=>None};
        #[cfg(not(target_os="windows"))]
        let font=match locale{Locale::ZhHans=>Some("Noto Sans CJK SC"),Locale::Ja=>Some("Noto Sans CJK JP"),_=>None};
        if let Some(name)=font{out=out.font(iced::Font::with_name(name));}
    }
    out
}
pub fn localized_text<'a>(value:impl Into<String>)->iced::widget::Text<'a>{localized_text_in(current_locale(),value)}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn generated_catalog_complete_all_locales_and_dynamic_fields(){
        assert_eq!(UiKey::ALL.iter().copied().collect::<std::collections::HashSet<_>>().len(),UiKey::ALL.len());
        for &key in UiKey::ALL{
            assert_eq!(UiKey::from_code(key.code()),Some(key));
            let fields=key.fields();let args=fields.iter().map(|name|(*name,"literal {p0} 世界 Ñ" )).collect::<Vec<_>>();
            assert_eq!(fields.iter().copied().collect::<std::collections::HashSet<_>>().len(),fields.len(),"{key:?}");
            for locale in Locale::ALL{
                assert!(!tr(locale,key).trim().is_empty(),"{locale:?}/{key:?}");
                let result=format(locale,key,&args).unwrap_or_else(|error|panic!("{locale:?}/{key:?}: {error:?}"));
                if !args.is_empty(){assert!(result.contains("literal {p0} 世界 Ñ"),"missing exact insertion {locale:?}/{key:?}");}
                else{assert_eq!(result,tr(locale,key));}
            }
        }
    }
    #[test]
    fn scopes_are_nested_restored_and_thread_local(){
        assert_eq!(current_locale(),Locale::Ru);
        with_locale(Locale::Es,||{
            assert_eq!(current_locale(),Locale::Es);
            with_locale(Locale::Ja,||assert_eq!(current_locale(),Locale::Ja));
            assert_eq!(current_locale(),Locale::Es);
            assert_eq!(std::thread::spawn(current_locale).join().unwrap(),Locale::Ru);
            let result=std::panic::catch_unwind(||with_locale(Locale::ZhHans,||panic!("scope restore")));
            assert!(result.is_err());assert_eq!(current_locale(),Locale::Es);
        });
        assert_eq!(current_locale(),Locale::Ru);
    }
}
