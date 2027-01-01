//! Separate, immutable publication snapshot and physical-page model.
//! Existing manuscript editing and pagination are not modified.
use crate::{
    document::{Block, CharStyle, Document, Paragraph},
    layout::{image_dims, line_segments, publication_marker_style, publication_marker_gap, DocumentLayout, LayoutConfig, LineSegment, PageLayout, PlacedItem, TextMeasurer},
    models::Page, Error, ProjectDatabase, Result,
};
use sha1::{Digest,Sha1};
use std::collections::{HashMap, HashSet};

const PX_PER_MM: f32 = 96.0 / 25.4;
const PT_PER_MM: f32 = 72.0 / 25.4;
fn px(mm:f32)->f32 {mm*PX_PER_MM}
fn pt(px:f32)->f32 {px*0.75}
fn invalid(reason:impl Into<crate::error::ValidationMessage>)->Error {Error::Validation(reason.into())}

/// The ordinary editor is tolerant of malformed image attributes. Print must
/// not let that parser turn an explicit invalid dimension into an implicit
/// size or the min-1px clamp. Inspect the authored attributes before parsing.
fn validate_image_geometry(html:&str)->Result<()> {
    use crate::html::{scan_tokens,ScannedToken,Token};
    let mut error=None;
    scan_tokens(html,|token|{
        if error.is_some(){return;}
        if let ScannedToken::Tag(Token::Start{name,attrs,..})=token {
            if name=="img" {
                for (key,value) in attrs {
                    if key=="width"||key=="height" {
                        if !crate::document::parse_length(&value).is_some_and(|v|v.is_finite()&&v>=1.0) {
                            error=Some(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreImageSizeMinPixel, format!("Недопустимый размер изображения ({key}={value}); минимум 1 пиксель"), vec![("key", crate::error::DiagnosticArg::Literal(key.to_string())), ("value", crate::error::DiagnosticArg::Literal(value.to_string()))])));break;
                        }
                    }
                }
            }
        }
    });
    error.map_or(Ok(()),Err)
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum PublicationScope { All, Chapter(i64), Folder(i64) }

#[derive(Clone,Debug)]
pub struct Chapter {
    pub id:i64,
    pub title:String,
    pub folder_titles:Vec<String>,
    pub document:Document,
}

/// Reads only saved manuscript records. Caller may first flush editor state via
/// the application's normal verified save gate. Does not read images or ink.
#[derive(Clone,Debug)]
pub struct PublicationSnapshot {
    chapters:Vec<Chapter>,
    identity:[u8;20],
}
impl PublicationSnapshot {
    pub fn chapters(&self)->&[Chapter] {&self.chapters}
    /// Prepare a print-only document representation without changing the saved
    /// row identity or exposing mutable chapter IDs/titles. The caller must
    /// preserve the authored text and structure; only presentation may differ.
    pub fn try_map_print_documents<E>(&mut self,mut map:impl FnMut(&str,&mut Document)->std::result::Result<(),E>)->std::result::Result<(),E>{
        for chapter in &mut self.chapters { map(&chapter.title,&mut chapter.document)?; }
        Ok(())
    }
    /// Identity of the selected saved manuscript rows, including raw authored
    /// content, order, titles and ancestor paths. Used to reject stale exports.
    pub fn content_identity(&self)->[u8;20] {self.identity}

    pub fn read(project:&ProjectDatabase,scope:PublicationScope)->Result<Self> {
        Self::from_pages(project.list_pages()?,scope)
    }

    /// The same path for in-memory fixtures; no dependence on SQLite row order.
    pub fn from_pages(rows:Vec<Page>,scope:PublicationScope)->Result<Self> {
        let mut pages=HashMap::with_capacity(rows.len());
        let mut children:HashMap<Option<i64>,Vec<i64>>=HashMap::new();
        for row in rows {
            let id=row.id;
            children.entry(row.parent_id).or_default().push(id);
            if pages.insert(id,row).is_some(){return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDuplicatePageId, "Повторяющийся ID страницы", vec![])));}
        }
        for row in pages.values() {
            if let Some(parent)=row.parent_id {
                if !pages.get(&parent).is_some_and(|p|p.node_type=="folder") {
                    return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageOutsideValidFolder, "Страница находится вне корректной папки", vec![])));
                }
            }
            if row.node_type!="folder" && row.node_type!="page" {
                return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreUnsupportedPageType, "Неподдерживаемый тип страницы", vec![])));
            }
        }
        for list in children.values_mut(){
            list.sort_by(|a,b|{
                let a=&pages[a];let b=&pages[b];
                (a.sort_order,a.title.to_ascii_lowercase(),a.id).cmp(&(b.sort_order,b.title.to_ascii_lowercase(),b.id))
            });
        }
        let is_text=|p:&Page|p.node_type=="page"&&!p.content.starts_with("ww:");
        let chosen=match scope {
            PublicationScope::All=>None,
            PublicationScope::Chapter(id)=>{
                if !pages.get(&id).is_some_and(is_text){return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreChooseTextChapter, "Выберите текстовую главу", vec![])));}
                Some(id)
            }
            PublicationScope::Folder(id)=>{
                if !pages.get(&id).is_some_and(|p|p.node_type=="folder"){return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreChooseFolder, "Выберите папку", vec![])));}
                Some(id)
            }
        };
        // Iterative DFS, no recursion depth imposed by nested folders.
        // Leave event removes the folder title, preserving ancestor paths.
        enum Visit{Enter(i64,bool),Leave}
        let mut stack:Vec<_>=children.get(&None).into_iter().flatten().rev().map(|&id|Visit::Enter(id,chosen.is_none())).collect();
        let mut ancestors=Vec::new();
        let mut visited=HashSet::new();
        let mut chapters=Vec::new();
        let mut digest=Sha1::new();
        while let Some(event)=stack.pop(){
            match event {
                Visit::Leave=>{ancestors.pop();},
                Visit::Enter(id,selected)=>{
                    if !visited.insert(id){return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageTreeCycle, "Цикл в дереве страниц", vec![])));}
                    let row=&pages[&id];
                    let selected=selected||chosen==Some(id);
                    if row.node_type=="folder" {
                        ancestors.push(row.title.clone());
                        stack.push(Visit::Leave);
                        for child in children.get(&Some(id)).into_iter().flatten().rev(){stack.push(Visit::Enter(*child,selected));}
                    } else if selected && is_text(row) {
                        digest.update(id.to_le_bytes());
                        digest.update((row.title.len() as u64).to_le_bytes());digest.update(row.title.as_bytes());
                        digest.update((row.content.len() as u64).to_le_bytes());digest.update(row.content.as_bytes());
                        for folder in &ancestors {digest.update((folder.len() as u64).to_le_bytes());digest.update(folder.as_bytes());}
                        validate_image_geometry(&row.content).map_err(|error|invalid({ let __diagnostic_p0 = &(row.title); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreChapterDiagnostic, format!("Глава «{}»: {error}", __diagnostic_p0), vec![("p0", crate::error::DiagnosticArg::Literal(__diagnostic_p0.to_string())), ("error", error.as_arg())]) }))?;
                        let document=Document::from_html(&row.content);
                        // The ordinary editor doesn't lay out nested tables in
                        // cells; refuse an unsupported print rather than lose text.
                        for b in &document.blocks {
                            if let Block::Table(t)=b{
                                if t.rows.iter().flatten().flat_map(|c|&c.blocks).any(|b|matches!(b,Block::Table(_))){
                                    return Err(invalid({ let __diagnostic_p0 = &(row.title); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreNestedTableUnsupported, format!("Вложенная таблица в главе «{}» пока не поддерживается", __diagnostic_p0), vec![("p0", crate::error::DiagnosticArg::Literal(__diagnostic_p0.to_string()))]) }));
                                }
                            }
                        }
                        chapters.push(Chapter{id,title:row.title.clone(),folder_titles:ancestors.clone(),document});
                    }
                }
            }
        }
        if visited.len()!=pages.len(){return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageTreeCycleOrUnreachable, "Цикл или недоступная ветвь в дереве страниц", vec![])));}
        if chapters.is_empty(){return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportNoTextChapters, "В выбранной области нет текстовых глав", vec![])));}
        Ok(Self{chapters,identity:digest.finalize().into()})
    }
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum PaperFormat { A4,A3,A5,B5,Letter,Legal,Executive }
impl PaperFormat {
    pub const ALL:[Self;7]=[Self::A4,Self::A3,Self::A5,Self::B5,Self::Letter,Self::Legal,Self::Executive];
    /// ISO A, JIS B5 (as in editor), exact US inch-derived formats.
    pub fn size_mm(self)->(f32,f32){
        match self {
            Self::A4=>(210.,297.),Self::A3=>(297.,420.),Self::A5=>(148.,210.),Self::B5=>(182.,257.),
            Self::Letter=>(215.9,279.4),Self::Legal=>(215.9,355.6),Self::Executive=>(184.15,266.7)
        }
    }
}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct MarginsMm {pub top:f32,pub bottom:f32,pub left:f32,pub right:f32}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct PrintConfig {
    pub format:PaperFormat,
    pub margins:MarginsMm,
    /// When mirrored, left is inside, right is outside. Gutter is added to inside.
    /// Without mirroring, gutter is added to the left of every page.
    pub mirror:bool,
    pub gutter_mm:f32,
    pub page_numbers:bool,
    pub first_page_number:u32,
}
impl PrintConfig {
    pub fn document_a4()->Self {Self{format:PaperFormat::A4,margins:MarginsMm{top:25.4,bottom:25.4,left:25.4,right:25.4},mirror:false,gutter_mm:0.,page_numbers:true,first_page_number:1}}
    pub fn book_a5()->Self {Self{format:PaperFormat::A5,margins:MarginsMm{top:18.,bottom:20.,left:18.,right:15.},mirror:true,gutter_mm:4.,page_numbers:true,first_page_number:1}}
    pub fn validate(self)->Result<()> {
        let m=self.margins;
        if [m.top,m.bottom,m.left,m.right,self.gutter_mm].iter().any(|v|!v.is_finite()||*v<0.){return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreMarginsFiniteNonnegative, "Поля должны быть конечными неотрицательными числами", vec![])));}
        let (w,h)=self.format.size_mm();
        if w-m.left-m.right-self.gutter_mm<20. || h-m.top-m.bottom<20. {
            return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreMarginsInsufficientTextArea, "Поля оставляют слишком мало места для текста (менее 20 мм)", vec![])));
        }
        if self.page_numbers && (m.bottom<8. || self.first_page_number==0) {return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageNumberMarginRequired, "Для нумерации нужны нижнее поле от 8 мм и положительный номер", vec![])));}
        Ok(())
    }
    pub fn geometry(self,sheet_index:usize)->Result<SheetGeometry> {
        self.validate()?;
        let (w,h)=self.format.size_mm();let m=self.margins;
        let (left,right)=if self.mirror && sheet_index%2==1 {(m.right,m.left+self.gutter_mm)}else{(m.left+self.gutter_mm,m.right)};
        Ok(SheetGeometry{width_mm:w,height_mm:h,width_px:px(w),height_px:px(h),
            content_x_px:px(left),content_y_px:px(m.top),content_width_px:px(w-left-right),content_height_px:px(h-m.top-m.bottom),
            footer_center_x_px:px(w)/2.,footer_center_y_px:px(h-m.bottom/2.)})
    }
}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct SheetGeometry {
    pub width_mm:f32,pub height_mm:f32,
    pub width_px:f32,pub height_px:f32,
    pub content_x_px:f32,pub content_y_px:f32,pub content_width_px:f32,pub content_height_px:f32,
    pub footer_center_x_px:f32,pub footer_center_y_px:f32,
}
#[derive(Clone,Debug,PartialEq)]
pub struct PrintSheet {
    pub chapter_index:usize,
    pub chapter_sheet_index:usize,
    pub number:Option<u32>,
    pub geometry:SheetGeometry,
    /// Coordinates relative to the printable content rectangle; translate once.
    pub page:PageLayout,
}
#[derive(Clone,Debug,PartialEq)]
pub struct ChapterEntry {
    pub chapter_id:i64,pub title:String,pub folder_titles:Vec<String>,
    pub first_sheet:usize,pub first_page_number:u32,
}
#[derive(Clone,Debug,PartialEq)]
pub struct PrintLayout {
    pub config:PrintConfig,
    pub sheets:Vec<PrintSheet>,
    pub contents:Vec<ChapterEntry>,
    snapshot_identity:[u8;20],
}
/// Resolve omitted font fields using the immutable chapter defaults. The same
/// wrapper measures and constructs draw commands, avoiding different metrics.
struct ChapterMeasure<'a>{base:&'a dyn TextMeasurer,doc:&'a Document}
impl ChapterMeasure<'_>{
    fn style(&self,style:&CharStyle)->CharStyle{
        let mut v=style.clone();
        if v.font_family.is_none(){v.font_family=Some(self.doc.default_font_family.clone());}
        if v.font_size_pt.is_none(){v.font_size_pt=Some(self.doc.default_font_size_pt);}
        v
    }
}
impl TextMeasurer for ChapterMeasure<'_>{
    fn text_width(&self,t:&str,s:&CharStyle)->f32{self.base.text_width(t,&self.style(s))}
    fn text_advances(&self,t:&str,s:&CharStyle)->Vec<f32>{self.base.text_advances(t,&self.style(s))}
    fn line_height(&self,s:&CharStyle)->f32{self.base.line_height(&self.style(s))}
    fn baseline_offset(&self,s:&CharStyle)->f32{self.base.baseline_offset(&self.style(s))}
}
fn valid_rect(x:f32,y:f32,w:f32,h:f32,maxw:f32,maxh:f32)->bool{
    [x,y,w,h].iter().all(|v|v.is_finite()) && x>=-0.1&&y>=-0.1&&w>=0.&&h>=0.&&x+w<=maxw+0.5&&y+h<=maxh+0.5
}
impl PrintLayout {
    pub fn compute(snapshot:&PublicationSnapshot,config:PrintConfig,m:&dyn TextMeasurer)->Result<Self>{
        let geometry=config.geometry(0)?;
        // Existing pagination receives a virtual content-only sheet. No change
        // to existing LayoutConfig, editor dimensions or table placement.
        let layout_config=LayoutConfig{page_width:geometry.content_width_px,page_height:geometry.content_height_px,margin:0.,list_indent:24.};
        let mut sheets=Vec::new();let mut contents=Vec::new();
        for (chapter_index,chapter) in snapshot.chapters().iter().enumerate(){
            let first=sheets.len();
            let start=config.first_page_number.checked_add(u32::try_from(first).map_err(|_|invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreTooManySheets, "Слишком много листов", vec![])))?).ok_or_else(||invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageNumberTooLarge, "Номер страницы слишком большой", vec![])))?;
            contents.push(ChapterEntry{chapter_id:chapter.id,title:chapter.title.clone(),folder_titles:chapter.folder_titles.clone(),first_sheet:first,first_page_number:start});
            let measure=ChapterMeasure{base:m,doc:&chapter.document};
            let layout=DocumentLayout::compute_publication(&chapter.document,layout_config,&measure);
            for (chapter_sheet_index,page) in layout.pages.into_iter().enumerate(){
                for item in &page.items {
                    let okay=match item{
                        PlacedItem::Lines{lines,..}=>lines.iter().all(|l|valid_rect(l.x,l.y,l.width,l.height,geometry.content_width_px,geometry.content_height_px)),
                        PlacedItem::Table{x,y,width,height,..}=>valid_rect(*x,*y,*width,*height,geometry.content_width_px,geometry.content_height_px),
                    };
                    if !okay {return Err(invalid({ let __diagnostic_p0 = &(chapter.title); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreChapterContentDoesNotFit, format!("Содержимое главы «{}» не помещается на лист: увеличьте формат или уменьшите поля/объект", __diagnostic_p0), vec![("p0", crate::error::DiagnosticArg::Literal(__diagnostic_p0.to_string()))]) }));}
                }
                let index=sheets.len();
                let number=config.first_page_number.checked_add(u32::try_from(index).map_err(|_|invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreTooManySheets, "Слишком много листов", vec![])))?).ok_or_else(||invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageNumberTooLarge, "Номер страницы слишком большой", vec![])))?;
                sheets.push(PrintSheet{chapter_index,chapter_sheet_index,number:config.page_numbers.then_some(number),geometry:config.geometry(index)?,page});
            }
        }
        Ok(Self{config,sheets,contents,snapshot_identity:snapshot.identity})
    }
    /// Book spread order: first sheet is recto on the right, then verso/recto.
    pub fn spreads(&self)->Vec<[Option<usize>;2]>{
        let n=self.sheets.len();
        if n==0{return Vec::new();}
        let mut out=vec![[None,Some(0)]];
        for i in (1..n).step_by(2){out.push([Some(i),(i+1<n).then_some(i+1)]);}
        out
    }

    /// Produce one immutable physical draw page on demand. No file reads; image
    /// sources are opaque project references for an explicit consumer resolver.
    pub fn draw_page(&self,snapshot:&PublicationSnapshot,page_index:usize,m:&dyn TextMeasurer)->Result<DrawPage>{
        self.draw_page_with_footer_font(snapshot,page_index,m,"Arial")
    }

    /// Choose a service-font explicitly, never alter the author manuscript.
    pub fn draw_page_with_footer_font(&self,snapshot:&PublicationSnapshot,page_index:usize,m:&dyn TextMeasurer,footer_family:&str)->Result<DrawPage>{
        if self.snapshot_identity!=snapshot.identity{return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreLayoutWrongManuscriptSnapshot, "Раскладка относится к другому снимку рукописи", vec![])));}
        let sheet=self.sheets.get(page_index).ok_or_else(||invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreSheetNotFound, "Лист не найден", vec![])))?;
        let chapter=&snapshot.chapters()[sheet.chapter_index];
        let measure=ChapterMeasure{base:m,doc:&chapter.document};
        let g=sheet.geometry;
        let mut commands=Vec::new();
        let rect=|x,y,w,h,color:&str|DrawCommand::Rect{x_pt:pt(x),y_pt:pt(y),width_pt:pt(w),height_pt:pt(h),color:color.to_owned()};
        for item in &sheet.page.items {
            match item {
                PlacedItem::Lines{block,lines}=>{
                    let Some(Block::Paragraph(p))=chapter.document.blocks.get(*block)else{return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreManuscriptChanged, "Рукопись изменилась", vec![])))};
                    draw_lines(&mut commands,p,lines,g,&measure)?;
                },
                PlacedItem::Table{block,rows,..}=>{
                    let Some(Block::Table(t))=chapter.document.blocks.get(*block)else{return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreManuscriptChanged, "Рукопись изменилась", vec![])))};
                    for row in rows{
                        for cell in &row.cells{
                            let source=t.rows.get(row.source_row).and_then(|r|r.get(cell.source_cell)).ok_or_else(||invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreTableCellNotFound, "Ячейка таблицы не найдена", vec![])))?;
                            let x=g.content_x_px+cell.x;let y=g.content_y_px+cell.y;let w=cell.width;let h=cell.height;
                            if source.header{commands.push(rect(x,y,w,h,"#F0F3F7"));}
                            let stroke=1.0_f32.min(w).min(h);
                            for (rx,ry,rw,rh) in [(x,y,w,stroke),(x,y+h-stroke,w,stroke),(x,y,stroke,h),(x+w-stroke,y,stroke,h)]{
                                commands.push(rect(rx,ry,rw,rh,"#AAB3BE"));
                            }
                            for placed in &cell.blocks{
                                match source.blocks.get(placed.block){
                                    Some(Block::Paragraph(p))=>draw_lines(&mut commands,p,&placed.lines,g,&measure)?,
                                    _=>return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreUnsupportedTableBlock, "Неподдерживаемый блок таблицы", vec![]))),
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(number)=sheet.number{
            let text=number.to_string();let style=CharStyle{font_family:Some(footer_family.to_owned()),font_size_pt:Some(9.),color:Some("#000000".into()),..Default::default()};
            let w=m.text_width(&text,&style);let h=m.line_height(&style);
            if !valid_rect(g.footer_center_x_px-w/2.,g.footer_center_y_px-h/2.,w,h,g.width_px,g.height_px){return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageNumberDoesNotFit, "Номер страницы не помещается", vec![])));}
            commands.push(DrawCommand::Text{text,x_pt:pt(g.footer_center_x_px-w/2.),y_pt:pt(g.footer_center_y_px-h/2.),width_pt:pt(w),height_pt:pt(h),style});
        }
        Ok(DrawPage{width_pt:g.width_mm*PT_PER_MM,height_pt:g.height_mm*PT_PER_MM,commands})
    }
}

#[derive(Clone,Debug,PartialEq)]
pub struct DrawPage{pub width_pt:f32,pub height_pt:f32,pub commands:Vec<DrawCommand>}
#[derive(Clone,Debug,PartialEq)]
pub enum DrawCommand{
    /// Top-left layout position, not text baseline. Output uses actual font
    /// metrics to resolve baseline. Link remains data, not a network request.
    Text{text:String,x_pt:f32,y_pt:f32,width_pt:f32,height_pt:f32,style:CharStyle},
    Image{src:String,x_pt:f32,y_pt:f32,width_pt:f32,height_pt:f32},
    Rect{x_pt:f32,y_pt:f32,width_pt:f32,height_pt:f32,color:String},
}
fn draw_lines(out:&mut Vec<DrawCommand>,p:&Paragraph,lines:&[crate::layout::LineLayout],g:SheetGeometry,m:&ChapterMeasure<'_>)->Result<()>{
    for line in lines{
        let y=g.content_y_px+line.y;
        let mut x=g.content_x_px+line.x;
        let segments=line_segments(p,line.start,line.end);
        let marker_style=line.marker.as_ref().map(|_|m.style(&publication_marker_style(p)));
        let mut baseline=0.0_f32;
        // A shared baseline per visual line, not a shared top box. The
        // publication layout already expanded the line's vertical extent.
        for segment in &segments{
            if let LineSegment::Text{style,..}=segment{
                let style=m.style(style);let a=m.baseline_offset(&style);let h=m.line_height(&style);
                if !a.is_finite()||!h.is_finite()||a<0.0||a>h{return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidTextBaseline, "Некорректная базовая линия текста", vec![])));}
                baseline=baseline.max(a);
            }
        }
        if let (Some(marker),Some(style))=(&line.marker,&marker_style){
            let w=m.text_width(marker,style);let h=m.line_height(style);let a=m.baseline_offset(style);
            if ![w,h,a].iter().all(|v|v.is_finite())||w<=0.0||h<=0.0||a<0.0||a>h {return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreListMarkerMeasureFailed, "Не удалось измерить маркер списка", vec![])));}
            baseline=baseline.max(a);
            // Right-align the marker in the reserved hanging column; the gap
            // and its measured width match the print geometry plan exactly.
            let mx=x-w-publication_marker_gap(m,style);
            if mx<g.content_x_px-0.1 {return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreListMarkerDoesNotFit, "Маркер списка не помещается на лист", vec![])));}
            out.push(DrawCommand::Text{text:marker.clone(),x_pt:pt(mx),y_pt:pt(y+baseline-a),width_pt:pt(w),height_pt:pt(h),style:style.clone()});
        }
        for segment in segments{
            match segment {
                LineSegment::Text{text,style}=>{
                    let style=m.style(&style);
                    let w=m.base.text_width(&text,&style);let h=m.base.line_height(&style);let a=m.base.baseline_offset(&style);
                    if !w.is_finite()||!h.is_finite()||!a.is_finite()||w<0.||h<0.||a<0.||a>h{return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidTextDimensions, "Некорректные размеры текста", vec![])));}
                    let top=y+baseline-a;
                    if top+h > y+line.height+0.5{return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreTextDoesNotFitBaseline, "Текст не помещается на общую базовую линию", vec![])));}
                    out.push(DrawCommand::Text{text,x_pt:pt(x),y_pt:pt(top),width_pt:pt(w),height_pt:pt(h),style}); x+=w;
                }
                LineSegment::Image{src,width,height}=>{
                    // Defensive typed-model validation as well as raw HTML preflight.
                    if [width,height].into_iter().flatten().any(|v|!v.is_finite()||v<1.0){return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidImageSize, "Недопустимый размер изображения", vec![])));}
                    let (w,h)=image_dims(width,height,line.avail);
                    if !valid_rect(x-g.content_x_px,y-g.content_y_px,w,h,g.content_width_px,g.content_height_px){return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreImageOutsidePrintArea, "Изображение не помещается в область печати", vec![])));}
                    out.push(DrawCommand::Image{src,x_pt:pt(x),y_pt:pt(y),width_pt:pt(w),height_pt:pt(h)});x+=w;
                }
            }
        }
    }
    Ok(())
}
