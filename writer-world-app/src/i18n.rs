//! Locale and checked message catalog. UI only: never translate stored keys,
//! authored names/text, format extensions, or export/MCP identifiers.
//!
//! Stage one covers the setup wizard. Subsequent modules add their own keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Locale {
    #[default]
    Ru,
    En,
    ZhHans,
    Ja,
    Es,
}

impl Locale {
    pub const ALL: [Self; 5] = [Self::Ru, Self::En, Self::ZhHans, Self::Ja, Self::Es];

    pub const fn code(self) -> &'static str {
        match self { Self::Ru => "ru", Self::En => "en", Self::ZhHans => "zh-Hans", Self::Ja => "ja", Self::Es => "es" }
    }

    pub fn from_code(value: Option<&str>) -> Self {
        match value { Some("en") => Self::En, Some("zh-Hans") => Self::ZhHans, Some("ja") => Self::Ja, Some("es") => Self::Es, _ => Self::Ru }
    }

    pub const fn native_name(self) -> &'static str {
        match self { Self::Ru => "Русский", Self::En => "English", Self::ZhHans => "简体中文", Self::Ja => "日本語", Self::Es => "Español" }
    }

    const fn index(self) -> usize {
        match self { Self::Ru => 0, Self::En => 1, Self::ZhHans => 2, Self::Ja => 3, Self::Es => 4 }
    }
}

// A single typed definition guarantees that every registered key has exactly
// five values. No runtime fallback hides an incomplete translated catalog.
// Each module's keys are grouped together, with named parameters for dynamic UI.
macro_rules! catalog {
    ($( $key:ident => [$ru:literal, $en:literal, $zh:literal, $ja:literal, $es:literal] ),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Key { $( $key ),+ }
        impl Key {
            pub const ALL: &'static [Self] = &[$(Self::$key),+];
            const fn values(self) -> [&'static str; 5] {
                match self { $(Self::$key => [$ru, $en, $zh, $ja, $es]),+ }
            }
        }
    };
}

catalog! {
    SetupTitle => ["Первоначальная настройка", "First-time setup", "初始设置", "初期設定", "Configuración inicial"],
    SettingsTitle => ["Настройки", "Settings", "设置", "設定", "Configuración"],
    SetupLanguage => ["Язык интерфейса", "Interface language", "界面语言", "表示言語", "Idioma de la interfaz"],
    SetupTheme => ["Тема оформления", "Appearance", "外观", "外観", "Apariencia"],
    SetupLight => ["Светлая", "Light", "浅色", "ライト", "Clara"],
    SetupDark => ["Тёмная", "Dark", "深色", "ダーク", "Oscura"],
    SetupAccent => ["Акцентный цвет", "Accent color", "强调色", "アクセントカラー", "Color de acento"],
    AccentDefault => ["По умолчанию", "Default", "默认", "既定", "Predeterminado"],
    AccentOlive => ["Оливковый", "Olive", "橄榄色", "オリーブ", "Oliva"],
    AccentBlue => ["Синий", "Blue", "蓝色", "青", "Azul"],
    AccentTeal => ["Бирюзовый", "Teal", "蓝绿色", "青緑", "Verde azulado"],
    AccentBurgundy => ["Бордовый", "Burgundy", "酒红色", "バーガンディ", "Burdeos"],
    AccentPurple => ["Фиолетовый", "Purple", "紫色", "紫", "Violeta"],
    AccentGraphite => ["Графитовый", "Graphite", "石墨灰", "グラファイト", "Grafito"],
    SetupFolder => ["Папка для новых проектов", "Folder for new projects", "新项目文件夹", "新規プロジェクトの保存先", "Carpeta para proyectos nuevos"],
    FolderDefault => ["Системная папка по умолчанию", "System default folder", "系统默认文件夹", "システム既定のフォルダー", "Carpeta predeterminada del sistema"],
    FolderChoose => ["Выбрать…", "Choose…", "选择…", "選択…", "Elegir…"],
    FolderClear => ["Сбросить", "Reset", "重置", "リセット", "Restablecer"],
    NewProjectDialog => ["Создать новый проект Writer World", "Create a new Writer World project", "创建新的 Writer World 项目", "Writer World の新規プロジェクトを作成", "Crear un proyecto de Writer World"],
    NewProjectFilter => ["Проект Writer World", "Writer World project", "Writer World 项目", "Writer World プロジェクト", "Proyecto de Writer World"],
    NewProjectFilename => ["Мой проект.nw", "My project.nw", "我的项目.nw", "マイプロジェクト.nw", "Mi proyecto.nw"],
    FolderDialog => ["Выберите папку для новых проектов", "Choose a folder for new projects", "选择新项目的文件夹", "新規プロジェクトの保存先を選択", "Elige una carpeta para los proyectos nuevos"],
    FolderUnavailable => ["Папка недоступна: {path}", "Folder unavailable: {path}", "文件夹不可用：{path}", "フォルダーにアクセスできません：{path}", "Carpeta no disponible: {path}"],
    FolderInvalidEncoding => ["Выберите папку с корректным именем.", "Choose a folder with a valid name.", "请选择名称有效的文件夹。", "有効な名前のフォルダーを選択してください。", "Elige una carpeta con un nombre válido."],
    SetupPreview => ["Предпросмотр", "Preview", "预览", "プレビュー", "Vista previa"],
    SettingsElsewhere => ["Настройки открыты в основном окне", "Settings are open in the main window", "设置已在主窗口打开", "設定はメインウィンドウに表示されています", "La configuración está abierta en la ventana principal"],
    SetupSkip => ["Пропустить", "Skip", "跳过", "スキップ", "Omitir"],
    SetupFinish => ["Готово", "Done", "完成", "完了", "Listo"],
    SettingsCancel => ["Отмена", "Cancel", "取消", "キャンセル", "Cancelar"],
    SetupSaveError => ["Не удалось сохранить настройки. Повторите попытку.", "Could not save settings. Try again.", "无法保存设置，请重试。", "設定を保存できませんでした。もう一度お試しください。", "No se pudo guardar la configuración. Inténtalo de nuevo."],
    // Temporary, explicit coverage disclosure in the private localization candidate.
    // Remove only after all app surfaces are translated and independently verified.
    LocalizationPreview => ["Язык можно изменить в настройках.", "You can change the language in Settings.", "你可以在设置中更改语言。", "言語は設定から変更できます。", "Puedes cambiar el idioma en Configuración."],
}

pub const fn tr(locale: Locale, key: Key) -> &'static str { key.values()[locale.index()] }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatError { MalformedTemplate, UnknownArgument, MissingArgument, DuplicateArgument }

// Parse only ASCII braces; the text and all replacements remain UTF-8. Values
// are written verbatim, not parsed a second time (paths/user content may have braces).
fn fields(template: &str) -> Result<Vec<&str>, FormatError> {
    let mut result = Vec::new();
    let mut rest = template;
    while let Some(index) = rest.find(['{', '}']) {
        if rest.as_bytes()[index] == b'}' { return Err(FormatError::MalformedTemplate); }
        rest = &rest[index+1..];
        let end = rest.find('}').ok_or(FormatError::MalformedTemplate)?;
        let name = &rest[..end];
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err(FormatError::MalformedTemplate);
        }
        result.push(name);
        rest = &rest[end+1..];
    }
    Ok(result)
}

pub fn format(locale: Locale, key: Key, args: &[(&str, &str)]) -> Result<String, FormatError> {
    let template = tr(locale, key);
    let expected = fields(template)?;
    for (i,(name,_)) in args.iter().enumerate() {
        if args[..i].iter().any(|(old,_)| old==name) { return Err(FormatError::DuplicateArgument); }
        if !expected.contains(name) { return Err(FormatError::UnknownArgument); }
    }
    if expected.iter().any(|name| !args.iter().any(|(actual,_)| actual==name)) { return Err(FormatError::MissingArgument); }
    let mut out = String::new();
    let mut rest = template;
    while let Some(start)=rest.find('{') {
        out.push_str(&rest[..start]);
        let suffix = &rest[start+1..];
        let end = suffix.find('}').ok_or(FormatError::MalformedTemplate)?;
        let name = &suffix[..end];
        let value=args.iter().find(|(k,_)| *k==name).ok_or(FormatError::MissingArgument)?.1;
        out.push_str(value);
        rest = &suffix[end+1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_catalog_and_identical_named_placeholder_multisets() {
        assert_eq!(Locale::ALL.len(), 5);
        assert_eq!(Locale::ALL.iter().map(|locale|locale.code()).collect::<std::collections::HashSet<_>>().len(),5);
        assert_eq!(Key::ALL.iter().copied().collect::<std::collections::HashSet<_>>().len(), Key::ALL.len());
        for &key in Key::ALL {
            let mut reference = fields(tr(Locale::Ru,key)).unwrap();
            reference.sort_unstable();
            for locale in Locale::ALL {
                let text=tr(locale,key);
                assert!(!text.trim().is_empty(), "{key:?}/{locale:?}");
                let mut actual=fields(text).unwrap_or_else(|_|panic!("malformed {key:?}/{locale:?}"));
                actual.sort_unstable();
                assert_eq!(actual,reference,"{key:?}/{locale:?}");
                if locale!=Locale::Ru {
                    assert!(!text.chars().any(|ch| ('\u{0400}'..='\u{052f}').contains(&ch)),"Russian leak {key:?}/{locale:?}");
                }
            }
        }
    }

    #[test]
    fn locale_roundtrip_and_literal_parameter_replacement() {
        for locale in Locale::ALL {
            assert_eq!(Locale::from_code(Some(locale.code())), locale);
            let path="C:/Мир/{path}/项目/日本語/Ñ/🌙";
            let actual=format(locale,Key::FolderUnavailable,&[("path",path)]).unwrap();
            assert_eq!(actual.matches(path).count(),1);
            assert_eq!(actual,tr(locale,Key::FolderUnavailable).replace("{path}",path));
            assert_eq!(format(locale,Key::FolderUnavailable,&[]),Err(FormatError::MissingArgument));
            assert_eq!(format(locale,Key::FolderUnavailable,&[("other","x")]),Err(FormatError::UnknownArgument));
            assert_eq!(format(locale,Key::FolderUnavailable,&[("path","x"),("path","y")]),Err(FormatError::DuplicateArgument));
        }
        assert_eq!(Locale::from_code(None),Locale::Ru);
        assert_eq!(Locale::from_code(Some("unsupported")),Locale::Ru);
        for malformed in ["{", "}", "{}", "{a b}", "{a{b}"] { assert!(fields(malformed).is_err()); }
    }
}
