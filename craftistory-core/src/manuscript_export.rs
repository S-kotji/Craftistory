//! Read-only, portable manuscript text exports. Only the existing parsed
//! publication snapshot is used; source HTML attributes, asset URLs, project
//! internals and live links are deliberately not copied into these documents.
use crate::{
    document::{Align, Block, Inline, ListInfo, ListKind, Paragraph, Table},
    html::escape_text,
    publication::PublicationSnapshot,
    Result,
};
use std::fmt::Write as _;

const IMAGE: &str = "[Изображение]";
const BREAK: &str = "[Разрыв страницы]";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManuscriptFormat {
    Txt,
    Markdown,
    Html,
}

impl ManuscriptFormat {
    pub fn extension(self) -> &'static str {
        match self { Self::Txt => "txt", Self::Markdown => "md", Self::Html => "html" }
    }
    pub fn label(self) -> &'static str {
        match self { Self::Txt => "Текст (TXT)", Self::Markdown => "Markdown (MD)", Self::Html => "Веб-страница (HTML)" }
    }
    pub fn limitations(self) -> &'static str {
        match self {
            Self::Txt => "UTF-8: абзацы, заголовки, списки, текст таблиц. Без оформления. Изображения — пометки, ссылки — текст. Рисунки от руки не переносятся.",
            Self::Markdown => "UTF-8: заголовки, списки и таблицы GFM. Стили текста, объединение ячеек и нестандартная нумерация упрощаются. Изображения — пометки, ссылки — текст. Рисунки от руки не переносятся.",
            Self::Html => "Отдельный HTML-файл: текст, базовые стили, списки, таблицы. Без точной вёрстки, шрифтов/цветов и рукописных рисунков. Изображения — пометки, ссылки — текст; внешние ресурсы не загружаются.",
        }
    }
}

// Sequential list numbering, without scanning backwards for every item.
#[derive(Default)]
struct ListCounter(Vec<(ListKind,usize)>);
impl ListCounter {
    fn next(&mut self,info:ListInfo)->usize {
        let level=usize::from(info.level.max(1));
        self.0.truncate(level);
        if self.0.len()<level {
            self.0.resize(level,(info.kind,0));
        }
        let entry=&mut self.0[level-1];
        if entry.0!=info.kind {*entry=(info.kind,0);}
        entry.1=entry.1.saturating_add(1);entry.1
    }
    fn clear(&mut self){self.0.clear();}
}

fn alpha(mut n:usize,upper:bool)->String{
    let base=if upper{b'A'}else{b'a'};
    let mut chars=Vec::new();
    while n>0 {n-=1;chars.push((base+(n%26) as u8) as char);n/=26;}
    chars.into_iter().rev().collect()
}
fn roman(mut n:usize,upper:bool)->String{
    // Match conventional Roman labels for their ordinary usable range.
    if n>3999{return n.to_string();}
    let mut s=String::new();
    for (value,label) in [(1000,"m"),(900,"cm"),(500,"d"),(400,"cd"),(100,"c"),(90,"xc"),(50,"l"),(40,"xl"),(10,"x"),(9,"ix"),(5,"v"),(4,"iv"),(1,"i")]{
        while n>=value {s.push_str(label);n-=value;}
    }
    if upper{s.to_uppercase()}else{s}
}
fn txt_marker(kind:ListKind,n:usize)->String{
    match kind{
        ListKind::Disc=>"•".into(),ListKind::Circle=>"◦".into(),ListKind::Square=>"▪".into(),
        ListKind::Decimal=>format!("{n}."),
        ListKind::LowerAlpha=>format!("{}.",alpha(n,false)),ListKind::UpperAlpha=>format!("{}.",alpha(n,true)),
        ListKind::LowerRoman=>format!("{}.",roman(n,false)),ListKind::UpperRoman=>format!("{}.",roman(n,true)),
    }
}

// CommonMark punctuation escapes prevent authored text from becoming links,
// raw HTML, headings, lists, emphasis, code fences or GFM table delimiters.
// Actual line breaks are represented by our own safe markup, not raw input.
// Native saved manuscripts retain ASCII spaces exactly; GFM readers collapse
// ordinary repeated spaces and trim paragraph/heading/list/cell boundaries.
// Encode only runs and edge spaces as literal U+0020 character references,
// including either side of a line break. Keep one interior space readable,
// and leave structural Markdown separators to their respective writers.
fn md_literal(out:&mut String,text:&str){
    let mut chars=text.chars().peekable();
    let mut previous=None;
    while let Some(c)=chars.next(){
        match c{
            ' '=>{
                let mut count=1usize;
                while chars.peek()==Some(&' '){chars.next();count+=1;}
                let edge=matches!(previous,None|Some('\n'|'\r'))
                    ||matches!(chars.peek().copied(),None|Some('\n'|'\r'));
                if count>1||edge{
                    for _ in 0..count{out.push_str("&#32;");}
                }else{out.push(' ');}
            }
            '&'=>out.push_str("&amp;"),'<'=>out.push_str("&lt;"),'>'=>out.push_str("&gt;"),
            '\n'=>out.push_str("<br>"),'\r'=>out.push_str("&#13;"),'\t'=>out.push_str("&#9;"),
            '\\'|'!'|'"'|'#'|'$'|'%'|'\''|'('|')'|'*'|'+'|','|'-'|'.'|'/'|':'|';'|'='|'?'|'@'|'['|']'|'^'|'_'|'`'|'{'|'|'|'}'|'~'=>{out.push('\\');out.push(c);}
            _=>out.push(c),
        }
        previous=Some(c);
    }
}
fn inline_plain(out:&mut String,p:&Paragraph){
    for inline in &p.inlines {
        match inline{
            Inline::Text{text,..}=>out.push_str(text),
            Inline::Image{..}=>out.push_str(IMAGE),
            Inline::LineBreak=>out.push('\n'),
        }
    }
}
fn inline_md(out:&mut String,p:&Paragraph){
    // Plain text composition first retains the run boundaries' exact bytes
    // without accidentally assembling Markdown syntax across runs.
    let mut content=String::new();inline_plain(&mut content,p);md_literal(out,&content);
}
fn inline_html(out:&mut String,p:&Paragraph){
    for n in &p.inlines{
        match n {
            Inline::Text{text,style}=>{
                if style.bold {out.push_str("<strong>");}
                if style.italic {out.push_str("<em>");}
                if style.underline {out.push_str("<u>");}
                out.push_str(&escape_text(text));
                if style.underline {out.push_str("</u>");}
                if style.italic {out.push_str("</em>");}
                if style.bold {out.push_str("</strong>");}
            }
            Inline::LineBreak=>out.push_str("<br>"),
            Inline::Image{..}=>out.push_str("<span class=\"omitted-image\">[Изображение]</span>"),
        }
    }
}
fn txt_blocks(out:&mut String,blocks:&[Block]){
    let mut count=ListCounter::default();
    for b in blocks {
        match b{
            Block::Paragraph(p)=>{
                if p.style.page_break_before {count.clear();out.push_str(BREAK);out.push('\n');}
                if let Some(info)=p.list{
                    let n=count.next(info);
                    for _ in 1..info.level.max(1){out.push_str("  ");}
                    out.push_str(&txt_marker(info.kind,n));out.push(' ');
                }else{count.clear();}
                inline_plain(out,p);out.push('\n');
            }
            Block::PageBreak=>{count.clear();out.push_str(BREAK);out.push('\n');}
            Block::Table(t)=>{
                count.clear();
                for row in &t.rows{
                    for (i,c) in row.iter().enumerate(){
                        if i!=0{out.push('\t');}
                        // Each cell is rendered in its authored block order;
                        // remove *only* our final separator, not authored LF.
                        let mut cell=String::new();txt_blocks(&mut cell,&c.blocks);
                        if cell.ends_with('\n'){cell.pop();}
                        out.push_str(&cell);
                    }out.push('\n');
                }
            }
        }
    }
}
fn md_table(out:&mut String,t:&Table){
    let cols=t.rows.iter().map(|r|r.len()).max().unwrap_or(0);
    if cols==0{return;}
    let header=t.rows.first().is_some_and(|r|r.len()==cols&&r.iter().all(|c|c.header));
    let write_row=|out:&mut String,row:Option<&[crate::document::Cell]>|{
        out.push('|');
        for i in 0..cols{
            out.push(' ');
            if let Some(cell)=row.and_then(|r|r.get(i)){
                // Plain projection retains every authored cell/block, then
                // escape the result as one GFM cell (including any LF).
                let mut plain=String::new();txt_blocks(&mut plain,&cell.blocks);
                if plain.ends_with('\n'){plain.pop();}
                md_literal(out,&plain);
            }
            out.push_str(" |");
        }
        out.push('\n');
    };
    write_row(out,if header{t.rows.first().map(Vec::as_slice)}else{None});
    out.push('|');for _ in 0..cols{out.push_str(" --- |");}out.push('\n');
    for row in t.rows.iter().skip(if header{1}else{0}){write_row(out,Some(row));}
    out.push('\n');
}
#[derive(Default)]
struct MdList(Vec<(u8,ListKind,usize,usize,usize)>);
impl MdList{
    fn prefix(&mut self,out:&mut String,info:ListInfo){
        let level=info.level.max(1);
        while self.0.last().is_some_and(|e|e.0>level){self.0.pop();}
        if self.0.last().is_some_and(|e|e.0==level&&e.1!=info.kind){self.0.pop();}
        if !self.0.last().is_some_and(|e|e.0==level){
            let indent=self.0.last().map_or(0,|e|e.3+e.4.max(4));
            self.0.push((level,info.kind,0,indent,0));
        }
        let entry=self.0.last_mut().unwrap();entry.2=entry.2.saturating_add(1);
        for _ in 0..entry.3{out.push(' ');}
        if info.kind.is_ordered(){
            let mark=format!("{}. ",entry.2);entry.4=mark.len();out.push_str(&mark);
        }else{entry.4=2;out.push_str("- ");}
    }
    fn clear(&mut self){self.0.clear();}
}

fn md_blocks(out:&mut String,blocks:&[Block]){
    let mut count=MdList::default();
    let mut list_active=false;
    for b in blocks{
        match b{
            Block::Paragraph(p)=>{
                if p.style.page_break_before{
                    if list_active{out.push('\n');list_active=false;}
                    count.clear();md_literal(out,BREAK);out.push_str("\n\n");
                }
                if let Some(info)=p.list{
                    if !list_active&& !out.ends_with("\n\n"){out.push('\n');}
                    list_active=true;
                    count.prefix(out,info);
                    if let Some(h @ 1..=6)=p.heading{for _ in 0..h{out.push('#');}out.push(' ');}
                    inline_md(out,p);out.push('\n');
                }else{
                    if list_active{out.push('\n');list_active=false;}
                    count.clear();
                    if let Some(h @ 1..=6)=p.heading{for _ in 0..h{out.push('#');}out.push(' ');}
                    inline_md(out,p);out.push_str("\n\n");
                }
            }
            Block::PageBreak=>{
                if list_active{out.push('\n');list_active=false;}
                count.clear();md_literal(out,BREAK);out.push_str("\n\n");
            }
            Block::Table(t)=>{
                if list_active{out.push('\n');list_active=false;}
                count.clear();md_table(out,t);
            }
        }
    }
    if list_active{out.push('\n');}
}
fn alignment(out:&mut String,p:&Paragraph){
    if let Some(a)=p.style.align{
        let name=match a{Align::Left=>"left",Align::Center=>"center",Align::Right=>"right",Align::Justify=>"justify"};
        let _=write!(out," class=\"align-{name}\"");
    }
}
fn html_para(out:&mut String,p:&Paragraph){
    let tag=match p.heading{Some(1)=>"h1",Some(2)=>"h2",Some(3)=>"h3",Some(4)=>"h4",Some(5)=>"h5",Some(6)=>"h6",_=>"p"};
    let _=write!(out,"<{tag}");alignment(out,p);out.push('>');
    if p.inlines.is_empty(){out.push_str("<br>");}else{inline_html(out,p);}
    let _=writeln!(out,"</{tag}>");
}
fn html_list_open(out:&mut String,kind:ListKind){
    out.push_str(match kind{
        ListKind::Disc=>"<ul>",ListKind::Circle=>"<ul class=\"circle\">",ListKind::Square=>"<ul class=\"square\">",
        ListKind::Decimal=>"<ol>",ListKind::LowerAlpha=>"<ol type=\"a\">",ListKind::UpperAlpha=>"<ol type=\"A\">",
        ListKind::LowerRoman=>"<ol type=\"i\">",ListKind::UpperRoman=>"<ol type=\"I\">",
    });
}
fn html_list_close(out:&mut String,kind:ListKind){out.push_str(if kind.is_ordered(){"</ol>"}else{"</ul>"});}
fn close_html_lists(out:&mut String,stack:&mut Vec<(u8,ListKind)>,level:u8){
    while stack.last().is_some_and(|e|e.0>level){
        out.push_str("</li>");html_list_close(out,stack.pop().unwrap().1);
    }
}
fn html_list_item(out:&mut String,p:&Paragraph,info:ListInfo,stack:&mut Vec<(u8,ListKind)>){
    // Keep source levels in the stack even if a legacy group starts
    // deeper or skips levels. Normalize skipped levels without inventing
    // phantom list items or accidentally nesting later siblings.
    let level=info.level.max(1);
    close_html_lists(out,stack,level);
    if stack.last().is_some_and(|e|e.0==level){
        out.push_str("</li>");
        if stack.last().unwrap().1!=info.kind{
            html_list_close(out,stack.pop().unwrap().1);
        }
    }
    if !stack.last().is_some_and(|e|e.0==level){html_list_open(out,info.kind);stack.push((level,info.kind));}
    out.push_str("<li");alignment(out,p);out.push('>');
    if let Some(h @ 1..=6)=p.heading{let _=write!(out,"<h{h}>");inline_html(out,p);let _=write!(out,"</h{h}>");}
    else if p.inlines.is_empty(){out.push_str("<br>");}else{inline_html(out,p);}
}
fn html_table(out:&mut String,t:&Table){
    out.push_str("<table>\n");
    for row in &t.rows{
        out.push_str("<tr>");
        for c in row{
            let tag=if c.header{"th"}else{"td"};
            let _=write!(out,"<{tag}");
            let cs=c.colspan();let rs=c.rowspan();
            if (2..=1000).contains(&cs){let _=write!(out," colspan=\"{cs}\"");}
            if (2..=65534).contains(&rs){let _=write!(out," rowspan=\"{rs}\"");}
            out.push('>');html_blocks(out,&c.blocks);let _=write!(out,"</{tag}>");
        }out.push_str("</tr>\n");
    }out.push_str("</table>\n");
}
fn html_break(out:&mut String){out.push_str("<hr class=\"page-break\">\n");}
fn html_blocks(out:&mut String,blocks:&[Block]){
    let mut stack=Vec::new();
    for b in blocks{
        match b{
            Block::Paragraph(p)=>{
                if p.style.page_break_before{close_html_lists(out,&mut stack,0);html_break(out);}
                if let Some(info)=p.list{html_list_item(out,p,info,&mut stack);}
                else{close_html_lists(out,&mut stack,0);html_para(out,p);}
            }
            Block::PageBreak=>{close_html_lists(out,&mut stack,0);html_break(out);}
            Block::Table(t)=>{close_html_lists(out,&mut stack,0);html_table(out,t);}
        }
    }
    close_html_lists(out,&mut stack,0);
}
const HTML_START:&str=r#"<!doctype html>
<html lang="ru"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Рукопись</title><style>
body{max-width:76ch;margin:2rem auto;padding:0 1rem;font-family:system-ui,sans-serif;line-height:1.55;overflow-wrap:anywhere}
article+article{border-top:1px solid #bbb;margin-top:3rem;padding-top:1.5rem}
p,h1,h2,h3,h4,h5,h6,li,td,th,.folder{white-space:pre-wrap;overflow-wrap:anywhere}
.folder{color:#555;font-size:.9em}.omitted-image{color:#555}
table{border-collapse:collapse;max-width:100%;margin:1rem 0}td,th{border:1px solid #bbb;padding:.45rem;vertical-align:top}
td p,th p{margin:.3rem 0}ul.circle{list-style-type:circle}ul.square{list-style-type:square}
.align-left{text-align:left}.align-center{text-align:center}.align-right{text-align:right}.align-justify{text-align:justify}
.page-break{border:0;border-top:1px dashed #bbb;margin:1.5rem 0}@media print{.page-break{break-after:page}article+article{break-before:page;border:0}}
</style></head><body>
"#;

/// Render a saved manuscript snapshot as a self-contained UTF-8 byte stream.
/// This never reads or writes files and never dereferences image/link URLs.
pub fn render_manuscript(snapshot:&PublicationSnapshot,format:ManuscriptFormat)->Result<Vec<u8>>{
    let mut out=String::new();
    if format==ManuscriptFormat::Html{out.push_str(HTML_START);}
    for (i,c) in snapshot.chapters().iter().enumerate(){
        match format{
            ManuscriptFormat::Txt=>{
                if i!=0{out.push_str("\n\n");}
                if !c.folder_titles.is_empty(){out.push_str("Папка: ");out.push_str(&c.folder_titles.join(" / "));out.push('\n');}
                out.push_str(&c.title);out.push_str("\n\n");txt_blocks(&mut out,&c.document.blocks);
            }
            ManuscriptFormat::Markdown=>{
                if i!=0&&!out.ends_with("\n\n"){out.push('\n');}
                if !c.folder_titles.is_empty(){out.push_str("Папка: ");md_literal(&mut out,&c.folder_titles.join(" / "));out.push_str("\n\n");}
                out.push_str("# ");md_literal(&mut out,&c.title);out.push_str("\n\n");md_blocks(&mut out,&c.document.blocks);
            }
            ManuscriptFormat::Html=>{
                out.push_str("<article>\n");
                if !c.folder_titles.is_empty(){out.push_str("<p class=\"folder\">Папка: ");out.push_str(&escape_text(&c.folder_titles.join(" / ")));out.push_str("</p>\n");}
                out.push_str("<h1>");out.push_str(&escape_text(&c.title));out.push_str("</h1>\n");
                html_blocks(&mut out,&c.document.blocks);out.push_str("</article>\n");
            }
        }
    }
    if format==ManuscriptFormat::Html{out.push_str("</body></html>\n");}
    Ok(out.into_bytes())
}
