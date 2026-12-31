use writer_world_core::{manuscript_export::{render_manuscript,ManuscriptFormat as F},models::Page,publication::{PublicationScope as S,PublicationSnapshot}};

fn page(id:i64,parent:Option<i64>,kind:&str,title:&str,sort_order:i64,content:&str)->Page{
    Page{id,parent_id:parent,node_type:kind.into(),title:title.into(),sort_order,content:content.into(),..Default::default()}
}
fn render(rows:Vec<Page>,scope:S,format:F)->String{
    let snap=PublicationSnapshot::from_pages(rows,scope).unwrap();
    String::from_utf8(render_manuscript(&snap,format).unwrap()).unwrap()
}
fn rows(html:&str)->Vec<Page>{
    vec![page(1,None,"folder","Папка & мир",0,""),
         page(2,Some(1),"page","Глава 🌍",1,html),
         page(3,Some(1),"page","Следующая",2,"<p>Вторая глава</p>"),
         page(4,Some(1),"page","Доска",0,"ww:space:4"),
         page(5,None,"page","Карта",1,"ww:map:5"),
         page(6,None,"page","Отдельная",2,"<p>Другой сюжет</p>")]
}
#[test]
fn formats_scope_order_unicode_and_no_internal_pseudopages(){
    for (f,ext) in [(F::Txt,"txt"),(F::Markdown,"md"),(F::Html,"html")]{
        assert_eq!(f.extension(),ext);assert!(!f.label().is_empty());assert!(!f.limitations().is_empty());
        let all=render(rows("<p>Первый текст 世界 😊</p>"),S::All,f);
        let a=all.find("Первый текст 世界 😊").unwrap();let b=all.find("Вторая глава").unwrap();let c=all.find("Другой сюжет").unwrap();
        assert!(a<b&&b<c);assert!(all.contains("Глава 🌍"));
        assert!(!all.contains("ww:space:")&&!all.contains("ww:map:")&&!all.contains("Доска")&&!all.contains("Карта"));
        let folder=render(rows("<p>Первый текст 世界 😊</p>"),S::Folder(1),f);
        assert!(folder.contains("Первый текст 世界 😊")&&folder.contains("Вторая глава")&&!folder.contains("Другой сюжет"));
        let chapter=render(rows("<p>Первый текст 世界 😊</p>"),S::Chapter(2),f);
        assert!(chapter.contains("Первый текст 世界 😊")&&!chapter.contains("Вторая глава")&&!chapter.contains("Другой сюжет"));
        assert!(PublicationSnapshot::from_pages(rows("<p>text</p>"),S::Chapter(4)).is_err());
    }
}
#[test]
fn plain_text_exact_unicode_paragraphs_and_structural_markers(){
    let html=r#"<p>Привет &amp; мир!</p><h2>Заголовок</h2><p>Две<br>строки</p><p><br></p><ol type="A"><li>Первый</li><li>Второй</li></ol><ul><li>Точка</li></ul><table><tr><th>Название</th><th>Значение</th></tr><tr><td>А</td><td>Б</td></tr></table><div data-ww-manual-page-break="1"></div><p>Финал <img src="local.png" width="10" height="10"></p>"#;
    let text=render(rows(html),S::Chapter(2),F::Txt);
    assert!(text.contains("Папка: Папка & мир\nГлава 🌍\n\nПривет & мир!\nЗаголовок\nДве\nстроки\n\n"));
    assert!(text.contains("A. Первый\nB. Второй\n• Точка\n"));
    assert!(text.contains("Название\tЗначение\nА\tБ\n"));
    assert!(text.contains("[Разрыв страницы]\n"));
    assert!(text.contains("Финал [Изображение]"));assert!(!text.contains("local.png"));
}
#[test]
fn markdown_escapes_injection_preserves_headings_list_table_and_page_break(){
    let html=r#"<h2>Заголовок #</h2><p>&lt;script&gt;[ссылка](javascript:alert(1)) **звезда** `код` &amp; &lt;/script&gt;</p><ol><li>Первый</li><li>Второй</li></ol><table><tr><th>Название</th><th>Значение</th></tr><tr><td>А|Б</td><td>В<br>Г</td></tr></table><div data-ww-manual-page-break="1"></div><p><a href="writerworld-page://6">Связь</a><img src="https://invalid.example/a.png" width="10" height="10"></p>"#;
    let md=render(rows(html),S::Chapter(2),F::Markdown);
    assert!(md.contains("# Глава 🌍"));assert!(md.contains("## Заголовок \\#"));
    assert!(md.contains("&lt;script&gt;"));assert!(md.contains(r"\[ссылка\]\(javascript\:alert\(1\)\)"));
    assert!(md.contains(r"\*\*звезда\*\*"));assert!(md.contains(r"\`код\`"));
    assert!(md.contains("1. Первый\n2. Второй\n"));
    assert!(md.contains("| Название | Значение |\n| --- | --- |\n| А\\|Б | В<br>Г |"));
    assert!(md.contains(r"\[Разрыв страницы\]"));
    assert!(md.contains(r"Связь\[Изображение\]"));
    assert!(!md.contains("https://invalid.example")&&!md.contains("writerworld-page:")&&!md.contains("<script>"));
}
#[test]
fn html_standalone_safe_styles_tables_lists_and_no_asset_links(){
    let html=r#"<p align="center"><b>Жирный</b> <i>Курсив</i> <u>Подчёркнутый</u><a href="javascript:alert(1)">Якорь</a></p><h2>&lt;script&gt;Заголовок&lt;/script&gt;</h2><ol type="a"><li>Первый<ul><li>Подпункт</li></ul></li><li>Второй</li></ol><table style="background:url(https://evil.example/x)"><tr><th colspan="2" onclick="alert(1)">Шапка</th></tr><tr><td>Ячейка<br>А</td><td>Б</td></tr></table><div data-ww-manual-page-break="1"></div><p><img src="file:///C:/Secret.png" width="10" height="10"><img src="https://evil.example/a.png" width="10" height="10"></p>"#;
    let doc=render(rows(html),S::Chapter(2),F::Html);
    assert!(doc.starts_with("<!doctype html>\n"));assert!(doc.contains("<meta charset=\"utf-8\">"));assert!(doc.ends_with("</body></html>\n"));
    assert!(doc.contains("<h1>Глава 🌍</h1>"));assert!(doc.contains("class=\"align-center\""));
    assert!(doc.contains("<strong>Жирный</strong>"));assert!(doc.contains("<em>Курсив</em>"));assert!(doc.contains("<u>Подчёркнутый</u>"));
    assert!(doc.contains("&lt;script&gt;Заголовок&lt;/script&gt;"));assert!(!doc.contains("<script>"));
    assert!(doc.contains("<ol type=\"a\">"));assert!(doc.contains("<ul>"));assert!(doc.contains("<li>Подпункт</li></ul>"));
    assert!(doc.contains("<th colspan=\"2\">"));assert!(doc.contains("Ячейка<br>А"));
    assert!(doc.contains("<hr class=\"page-break\">"));
    assert_eq!(doc.matches("[Изображение]").count(),2);
    for forbidden in ["<img","src=","href=","onclick=","javascript:","https://evil.example","file:///C:/Secret.png","url("]{assert!(!doc.contains(forbidden),"{forbidden} in HTML");}
}

#[test]
fn markdown_preserves_authored_whitespace_in_native_saved_text_and_tables(){
    use writer_world_core::document::Document;
    // The editor's own native save dialect preserves authored whitespace
    // (ordinary HTML imports intentionally collapse it). Include a split
    // char-style run, explicit line break, heading, list and table cells.
    let native=r#"<html><head><meta name="qrichtext" content="1" /></head><body><p>Абзац  <b> </b>Раздел  </p><p> Пробел<br>  Строка </p><h2>Заголовок    два  </h2><ul><li> Пункт   один  </li></ul><table><tr><th>Название</th><th>Значение</th></tr><tr><td>Ячейка   А  </td><td>  Б<br>  В  </td></tr></table><p>&lt;тег&gt;  **[x]**</p></body></html>"#;
    let canonical=Document::from_html(native).to_html();
    let pages=vec![page(1,None,"folder","Папка  мира",0,""),page(2,Some(1),"page","Глава  мира",0,&canonical)];
    let txt=render(pages.clone(),S::Chapter(2),F::Txt);
    let md=render(pages.clone(),S::Chapter(2),F::Markdown);
    let html=render(pages,S::Chapter(2),F::Html);
    eprintln!("native TXT:\n{txt}\nnative Markdown:\n{md}");
    if let Some(dir)=std::env::var_os("WW_MANUSCRIPT_CONTENT_PROOF"){
        let dir=std::path::PathBuf::from(dir);
        std::fs::write(dir.join("core-native.html"),&canonical).unwrap();
        std::fs::write(dir.join("core-native.txt"),&txt).unwrap();
        std::fs::write(dir.join("core-native.md"),&md).unwrap();
        std::fs::write(dir.join("core-export.html"),&html).unwrap();
    }
    assert!(txt.contains("Папка: Папка  мира\nГлава  мира\n\nАбзац   Раздел  \n Пробел\n  Строка \nЗаголовок    два  \n"));
    assert!(txt.contains("•  Пункт   один  \n"));
    assert!(txt.contains("Ячейка   А  \t  Б\n  В  \n"));
    assert!(html.contains("Абзац  <strong> </strong>Раздел  "));
    assert!(html.contains(" Пробел<br>  Строка "));
    // Ordinary consecutive/edge spaces in Markdown are collapsed/trimmed by
    // GFM readers. Numeric references preserve literal U+0020, not NBSP.
    for expected in [
        "Папка: Папка&#32;&#32;мира",
        "# Глава&#32;&#32;мира",
        "Абзац&#32;&#32;&#32;Раздел&#32;&#32;",
        "&#32;Пробел<br>&#32;&#32;Строка&#32;",
        "## Заголовок&#32;&#32;&#32;&#32;два&#32;&#32;",
        "- &#32;Пункт&#32;&#32;&#32;один&#32;&#32;",
        "| Ячейка&#32;&#32;&#32;А&#32;&#32; | &#32;&#32;Б<br>&#32;&#32;В&#32;&#32; |",
        "&lt;тег&gt;&#32;&#32;\\*\\*\\[x\\]\\*\\*",
    ]{assert!(md.contains(expected),"native Markdown loses authored text: {expected:?}");}
}
