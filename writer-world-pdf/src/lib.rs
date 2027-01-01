use std::{collections::HashMap, cell::RefCell, rc::Rc, hash::{Hash,Hasher,BuildHasher}, error::Error, fs, io::{Read, Write}, path::{Path,PathBuf}};
use krilla::{Document as PdfDoc, page::PageSettings, color::rgb, geom::{Point,Rect,Size,PathBuilder,Transform},paint::Fill,text::{Font,TextDirection},image::Image,annotation::{Annotation,LinkAnnotation,Target},destination::XyzDestination,action::{Action,LinkAction}};
use writer_world_core::{ProjectDatabase,document::{Block,CharStyle,Document,Inline,Align},layout::TextMeasurer,publication::{PublicationScope,PublicationSnapshot,PrintConfig,PrintLayout,DrawCommand}};
use unicode_script::{Script,UnicodeScript};
mod preview;
pub use preview::PreviewFrame;
pub type PdfResult<T> = std::result::Result<T,Box<dyn Error>>;

/// Typed PDF display diagnostics; canonical Display stays byte-for-byte compatible
/// with existing library clients, rendered PDF content and legacy tests.
#[derive(Debug)]
pub struct PdfDiagnostic{
    pub code:&'static str, pub args:Vec<(&'static str,String)>, legacy:String,
    pub nested:Option<(&'static str,Box<dyn Error>)>,
}
impl std::fmt::Display for PdfDiagnostic{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.write_str(&self.legacy)}}
impl Error for PdfDiagnostic{fn source(&self)->Option<&(dyn Error+'static)>{self.nested.as_ref().map(|(_,e)|e.as_ref())}}
fn pdf_diag(code:&'static str,legacy:impl Into<String>,args:Vec<(&'static str,String)>)->PdfDiagnostic{PdfDiagnostic{code,args,legacy:legacy.into(),nested:None}}
fn pdf_label(code:&'static str,legacy:&'static str)->PdfDiagnostic{pdf_diag(code,legacy,vec![])}
fn pdf_nested(code:&'static str,legacy:String,args:Vec<(&'static str,String)>,name:&'static str,error:Box<dyn Error>)->PdfDiagnostic{PdfDiagnostic{code,args,legacy,nested:Some((name,error))}}

const MAX_ASSET_BYTES:u64=32*1024*1024;
const MAX_IMAGE_PIXELS:u64=16_000_000;
// Only static, already-resolved and embedding-permitted faces enter this LRU.
// Empty runs use metrics saved at face load; exact nonempty shaped runs are
// cached per immutable FontFace instance, size bits and UTF-8 bytes.
const MAX_SHAPE_ENTRIES:usize=8192;
const MAX_SHAPE_TEXT_BYTES:usize=1024;
// Reserve 3 MiB for preallocated map buckets/free nodes, and cap dynamic
// charged payload at 5 MiB. No global process-wide cache.
const MAX_SHAPE_PAYLOAD:usize=5*1024*1024;
type ShapeMetrics=(f32,f32,f32);

#[derive(Hash,PartialEq,Eq)]
struct ShapeKey{face_id:usize,size_bits:u32,text:Box<str>}
#[derive(Clone,Copy,Debug,Default)]
pub struct ShapeCacheStats{
    pub hits:u64,pub misses:u64,pub bypass:u64,pub vertical_fast:u64,
    pub entries:usize,pub charged_payload_bytes:usize,
}
struct ShapeCache{
    runs:hashlink::LinkedHashMap<ShapeKey,ShapeMetrics>,stats:ShapeCacheStats,
    max_entries:usize,max_payload:usize,
}
impl ShapeCache{
    fn new()->Self{Self::with_limits(MAX_SHAPE_ENTRIES,MAX_SHAPE_PAYLOAD)}
    fn with_limits(max_entries:usize,max_payload:usize)->Self{
        Self{runs:hashlink::LinkedHashMap::new(),stats:ShapeCacheStats::default(),max_entries,max_payload}
    }
    fn charge(t:&str)->usize{t.len().saturating_add(64)}
    fn cacheable(&self,t:&str)->bool{
        self.max_entries>0&&t.len()<=MAX_SHAPE_TEXT_BYTES&&Self::charge(t)<=self.max_payload
    }
    fn get(&mut self,face_id:usize,size_bits:u32,t:&str)->Option<ShapeMetrics>{
        use hashlink::linked_hash_map::RawEntryMut;
        if !self.cacheable(t){self.stats.bypass+=1;return None;}
        let mut h=self.runs.hasher().build_hasher();
        (face_id,size_bits,t).hash(&mut h);let hash=h.finish();
        match self.runs.raw_entry_mut().from_hash(hash,|k|k.face_id==face_id&&k.size_bits==size_bits&&k.text.as_ref()==t){
            RawEntryMut::Occupied(mut e)=>{e.to_back();self.stats.hits+=1;Some(*e.into_mut())},
            RawEntryMut::Vacant(_)=>{self.stats.misses+=1;None},
        }
    }
    fn insert(&mut self,face_id:usize,size_bits:u32,t:&str,m:ShapeMetrics){
        if !self.cacheable(t){return;}
        let charge=Self::charge(t);
        while self.runs.len()>=self.max_entries||self.stats.charged_payload_bytes>self.max_payload-charge{
            let Some((old,_))=self.runs.pop_front()else{return;};
            self.stats.charged_payload_bytes-=Self::charge(&old.text);
        }
        let old=self.runs.insert(ShapeKey{face_id,size_bits,text:t.into()},m);
        debug_assert!(old.is_none(),"only insert successful exact miss");
        self.stats.charged_payload_bytes+=charge;
        self.stats.entries=self.runs.len();
    }
}
// LTR horizontal scripts only. Common/inherited characters stay with the
// preceding script (leading punctuation stays with the following one).
// A single legacy run is returned unchanged, including whitespace.
enum LtrScriptRuns<'a>{Single(&'a str),Split(Vec<&'a str>)}
impl<'a> LtrScriptRuns<'a>{fn as_slice(&self)->&[&'a str]{match self{Self::Single(t)=>std::slice::from_ref(t),Self::Split(runs)=>runs}}}
fn ltr_script_runs(t:&str)->PdfResult<LtrScriptRuns<'_>>{
    if t.is_ascii() && !t.chars().any(char::is_control){return Ok(LtrScriptRuns::Single(t));}
    let mut runs=Vec::new();let mut start=0;let mut script=None;
    for (offset,c) in t.char_indices(){
        if c.is_control() || matches!(c,'\u{200E}'|'\u{200F}'|'\u{202A}'..='\u{202E}'|'\u{2066}'..='\u{2069}'){return Err(pdf_label("PdfUnsupportedDirectionalCharacter","Unsupported control or directional character").into());}
        let sc=c.script();
        if matches!(sc,Script::Common|Script::Inherited){continue;}
        if !matches!(sc,Script::Latin|Script::Cyrillic|Script::Greek|Script::Han|Script::Hiragana|Script::Katakana){return Err(pdf_diag("PdfComplexScriptUnsupported",format!("Unsupported mixed or complex script: {:?}",sc),vec![("p0",format!("{:?}",sc))]).into());}
        if script.is_some_and(|last|last!=sc){runs.push(&t[start..offset]);start=offset;}
        script=Some(sc);
    }
    if runs.is_empty(){Ok(LtrScriptRuns::Single(t))}else{runs.push(&t[start..]);Ok(LtrScriptRuns::Split(runs))}
}
fn is_cjk(c:char)->bool{matches!(c.script(),Script::Han|Script::Hiragana|Script::Katakana)||matches!(c,'\u{3000}'..='\u{303F}'|'\u{FF01}'..='\u{FF9F}')}
// Borrow contiguous CJK groups, retaining Kana combining marks and spaces.
// This font selection grouping is independent from the UI language and from
// the finer script partition required for shaping with Krilla/Rustybuzz.
fn print_font_runs(t:&str)->Vec<(&str,bool)>{
    if !t.chars().any(is_cjk){return vec![(t,false)];}
    let mut runs=Vec::new();let mut start=0;let mut cjk=None;
    for (offset,c) in t.char_indices(){
        let next=if is_cjk(c){Some(true)}else if c.script()==Script::Inherited||c.is_whitespace(){None}else{Some(false)};
        if let Some(next)=next{
            if cjk.is_some_and(|old|old!=next){runs.push((&t[start..offset],cjk.unwrap()));start=offset;}
            cjk=Some(next);
        }
    }
    runs.push((&t[start..],cjk.unwrap_or(false)));runs
}
pub struct FontFace {
    bytes:Vec<u8>,index:u32,font:Font,
    // Instance ID, not merely a requested family/weight. Aliases independently
    // resolved from local files can never accidentally share stale cache data.
    cache_id:usize,units_per_em:u16,ascender:i16,descender:i16,line_gap:i16,
}
impl FontFace{
    fn vertical(&self,size:f32)->(f32,f32){
        let unit=size/self.units_per_em as f32;
        // Exact operation order used by the uncached implementation.
        (self.ascender as f32*unit,
        (self.ascender as f32-self.descender as f32+self.line_gap as f32)*unit)
    }
}
type FontKey=(String,bool,bool);
pub struct FontSet {
    db:fontdb::Database,faces:RefCell<HashMap<FontKey,Rc<FontFace>>>,
    shape_cache:RefCell<ShapeCache>,
    #[cfg(feature="benchmark-reference")]
    reference_metrics:bool,
}
impl FontSet {
    /// Resolve installed fonts locally, or only an explicitly chosen font directory.
    /// No font is fetched; only matching faces are loaded and embedded as subsets.
    pub fn load_local(directory:Option<&Path>)->PdfResult<Self>{
        let mut db=fontdb::Database::new();
        if let Some(dir)=directory{
            if !dir.is_dir(){return Err(pdf_label("PdfFontDirectoryMissing","Font directory does not exist").into());}
            db.load_fonts_dir(dir);
        } else { db.load_system_fonts(); }
        Ok(Self{db,faces:RefCell::new(HashMap::new()),shape_cache:RefCell::new(ShapeCache::new()),
            #[cfg(feature="benchmark-reference")] reference_metrics:false})
    }
    /// Benchmark only: the accepted 5557... shape algorithm, excluding the
    /// new fast path and cache. The product default build cannot enable it.
    #[cfg(feature="benchmark-reference")]
    pub fn use_reference_metrics(&mut self){self.reference_metrics=true;}
    /// Diagnostic counters; no authored strings, paths or private content.
    pub fn shape_cache_stats(&self)->ShapeCacheStats{self.shape_cache.borrow().stats}
    fn face(&self,s:&CharStyle)->PdfResult<Rc<FontFace>>{
        let family=s.font_family.as_deref().ok_or_else(||pdf_label("PdfAuthoredFontMissing","Missing authored font family"))?;
        let key=(family.to_owned(),s.bold,s.italic);
        if let Some(face)=self.faces.borrow().get(&key).cloned(){return Ok(face);}
        let style=if s.italic {fontdb::Style::Italic}else{fontdb::Style::Normal};
        let weight=if s.bold {fontdb::Weight::BOLD}else{fontdb::Weight::NORMAL};
        // Strict matching rather than CSS-like fallback: do not synthesize bold
        // or italic, choose wrong face, or silently change author typography.
        let mut candidates:Vec<_>=self.db.faces().filter(|f| f.families.iter().any(|(name,_)|name.eq_ignore_ascii_case(family))
            && f.weight==weight && f.style==style && f.stretch==fontdb::Stretch::Normal).collect();
        candidates.sort_by_key(|f| (f.post_script_name.clone(),match &f.source{fontdb::Source::File(path)=>path.to_string_lossy().into_owned(),_=>String::new()},f.index));
        if candidates.is_empty(){
            return Err(pdf_diag("PdfMissingFontStyle",format!("Установленный шрифт «{family}» с нужным начертанием (bold={}, italic={}) не найден. Выберите/установите именно эту гарнитуру.",s.bold,s.italic),vec![("family",family.to_string()),("p0",s.bold.to_string()),("p1",s.italic.to_string())]).into());
        }
        let mut last_error=String::new();
        let cache_id=self.faces.borrow().len(); // no face eviction/ID reuse
        for candidate in candidates{
            let loaded=self.db.with_face_data(candidate.id,|data,index|->PdfResult<FontFace>{
                if data.len()>64*1024*1024{return Err(pdf_label("PdfFontTooLarge","Font exceeds 64 MiB limit").into());}
                let face=ttf_parser::Face::parse(data,index).map_err(|_|pdf_label("PdfInvalidFontFile","Invalid font file"))?;
                if face.is_variable(){return Err(pdf_label("PdfVariableFontUnsupported","Variable font instances not supported yet").into());}
                if !matches!(face.permissions(),Some(ttf_parser::Permissions::Installable|ttf_parser::Permissions::PreviewAndPrint|ttf_parser::Permissions::Editable))
                    || !face.is_subsetting_allowed() || !face.is_outline_embedding_allowed(){return Err(pdf_label("PdfFontEmbeddingDenied","Font does not permit outline subset embedding").into());}
                let (units_per_em,ascender,descender,line_gap)=(face.units_per_em(),face.ascender(),face.descender(),face.line_gap());
                let bytes=data.to_vec();let font=Font::new(bytes.clone().into(),index).ok_or_else(||pdf_label("PdfUnsupportedFont","Unsupported font"))?;
                Ok(FontFace{bytes,index,font,cache_id,units_per_em,ascender,descender,line_gap})
            });
            match loaded{
                Some(Ok(face))=>{let face=Rc::new(face);self.faces.borrow_mut().insert(key,face.clone());return Ok(face);},
                Some(Err(e))=>last_error=e.to_string(),
                None=>last_error="Could not read installed font file".to_owned()
            }
        }
        Err(pdf_diag("PdfFontEmbeddingFailed",format!("Не удалось законно встроить «{family}» (bold={}, italic={}): {last_error}",s.bold,s.italic),vec![("family",family.to_string()),("p0",s.bold.to_string()),("p1",s.italic.to_string()),("last_error",last_error.to_string())]).into())
    }
    fn size(s:&CharStyle)->PdfResult<f32>{
        let n=s.font_size_pt.ok_or_else(||pdf_label("PdfMissingFontSize","Missing font size"))?;
        if !(1. ..=240.).contains(&n){return Err(pdf_label("PdfInvalidFontSize","Invalid or unsupported font size").into());}Ok(n)
    }
    fn shape(&self,t:&str,s:&CharStyle)->PdfResult<(f32,f32,f32)>{
        #[cfg(feature="benchmark-reference")]
        if self.reference_metrics{return self.shape_reference(t,s);}
        let f=self.face(s)?;
        let size=Self::size(s)?;
        let (asc,height)=f.vertical(size);
        if !asc.is_finite()||!height.is_finite()||height<=0.{return Err(pdf_label("PdfInvalidShapeMetrics","Invalid shape metrics").into());}
        if t.is_empty(){
            self.shape_cache.borrow_mut().stats.vertical_fast+=1;
            return Ok((0.,asc,height));
        }
        let cached=self.shape_cache.borrow_mut().get(f.cache_id,size.to_bits(),t);
        if let Some(metrics)=cached{return Ok(metrics);}
        let face=ttf_parser::Face::parse(&f.bytes,f.index).map_err(|_|pdf_label("PdfBadFont","Bad font"))?;
        let runs=ltr_script_runs(t)?;
        for c in t.chars(){
            if face.glyph_index(c).is_none(){return Err(pdf_diag("PdfMissingGlyph",format!("Missing glyph: U+{:04X}",c as u32),vec![("p0",format!("{:04X}",c as u32))]).into());}
        }
        let rb=rustybuzz::Face::from_face(face);
        let mut width_units=0.0_f32;
        for &run in runs.as_slice(){
            let mut ub=rustybuzz::UnicodeBuffer::new();ub.push_str(run);ub.guess_segment_properties();
            let shaped=rustybuzz::shape(&rb,&[],ub);
            if shaped.glyph_infos().iter().any(|g|g.glyph_id==0){return Err(pdf_diag("PdfMissingGlyph","Missing shaped glyph",vec![("p0",format!("{:04X}",run.chars().next().unwrap_or(' ') as u32))]).into());}
            width_units+=shaped.glyph_positions().iter().map(|g|g.x_advance as f32).sum::<f32>();
        }
        let unit=size/f.units_per_em as f32;
        let width=width_units*unit;
        if ![width,asc,height].iter().all(|n|n.is_finite())||width<0.||height<=0.{return Err(pdf_label("PdfInvalidShapeMetrics","Invalid shape metrics").into());}
        let metrics=(width,asc,height);
        // Only successful glyph/script/geometry validation is cacheable.
        self.shape_cache.borrow_mut().insert(f.cache_id,size.to_bits(),t,metrics);
        Ok(metrics)
    }
    #[cfg(feature="benchmark-reference")]
    fn shape_reference(&self,t:&str,s:&CharStyle)->PdfResult<(f32,f32,f32)>{
        let f=self.face(s)?;
        let size=Self::size(s)?;
        let face=ttf_parser::Face::parse(&f.bytes,f.index).map_err(|_|pdf_label("PdfBadFont","Bad font"))?;
        let mut script=None;
        for c in t.chars(){
            if c.is_control() || matches!(c,'\u{200E}'|'\u{200F}'|'\u{202A}'..='\u{202E}'|'\u{2066}'..='\u{2069}'){return Err(pdf_label("PdfUnsupportedDirectionalCharacter","Unsupported control or directional character").into());}
            let sc=c.script();
            if !matches!(sc,Script::Common|Script::Inherited){
                if !matches!(sc,Script::Latin|Script::Cyrillic|Script::Greek) || script.is_some_and(|last|last!=sc){return Err(pdf_diag("PdfComplexScriptUnsupported",format!("Unsupported mixed or complex script: {:?}",sc),vec![("p0",format!("{:?}",sc))]).into());}
                script=Some(sc);
            }
            if face.glyph_index(c).is_none(){return Err(pdf_diag("PdfMissingGlyph",format!("Missing glyph: U+{:04X}",c as u32),vec![("p0",format!("{:04X}",c as u32))]).into());}
        }
        let rb=rustybuzz::Face::from_slice(&f.bytes,f.index).ok_or_else(||pdf_label("PdfBadShapingFont","Bad shaping font"))?;
        let mut ub=rustybuzz::UnicodeBuffer::new();ub.push_str(t);ub.guess_segment_properties();
        let shaped=rustybuzz::shape(&rb,&[],ub);
        let unit=size/face.units_per_em() as f32;
        let width=shaped.glyph_positions().iter().map(|g|g.x_advance as f32).sum::<f32>()*unit;
        let asc=face.ascender() as f32*unit;
        let height=(face.ascender() as f32-face.descender() as f32+face.line_gap() as f32)*unit;
        if ![width,asc,height].iter().all(|n|n.is_finite())||width<0.||height<=0.{return Err(pdf_label("PdfInvalidShapeMetrics","Invalid shape metrics").into());}
        Ok((width,asc,height))
    }
}
impl TextMeasurer for FontSet {
    fn text_width(&self,t:&str,s:&CharStyle)->f32{self.shape(t,s).map(|m|m.0*4./3.).unwrap_or(f32::NAN)}
    fn line_height(&self,s:&CharStyle)->f32{self.shape("",s).map(|m|m.2*4./3.).unwrap_or(f32::NAN)}
    fn baseline_offset(&self,s:&CharStyle)->f32{self.shape("",s).map(|m|m.1*4./3.).unwrap_or(f32::NAN)}
}
fn color(s:&str)->PdfResult<rgb::Color>{
    let s=s.strip_prefix('#').ok_or_else(||pdf_label("PdfUnsupportedColor","Unsupported color; expected #rrggbb"))?;
    if s.len()!=6||!s.is_ascii(){return Err(pdf_label("PdfInvalidColor","Invalid color").into());}
    let n=u32::from_str_radix(s,16)?;
    Ok(rgb::Color::new((n>>16)as u8,(n>>8)as u8,n as u8))
}
fn rect(x:f32,y:f32,w:f32,h:f32)->PdfResult<Rect>{
    if ![x,y,w,h].iter().all(|n|n.is_finite())||w<=0.||h<=0.{return Err(pdf_label("PdfInvalidRectangle","Invalid rectangle").into());}
    Rect::from_xywh(x,y,w,h).ok_or("Invalid rectangle".into())
}
fn fill_rect(surface:&mut krilla::surface::Surface<'_>,r:Rect,c:rgb::Color){
    let mut p=PathBuilder::new();p.push_rect(r);surface.set_fill(Some(Fill {paint:c.into(),..Fill::default()}));
    if let Some(path)=p.finish(){surface.draw_path(&path);}
}
fn resolve_font_style(doc:&Document,s:&CharStyle)->CharStyle{
    let mut result=s.clone();
    if result.font_family.is_none(){result.font_family=Some(doc.default_font_family.clone());}
    if result.font_size_pt.is_none(){result.font_size_pt=Some(doc.default_font_size_pt);}
    result
}
fn select_print_cjk_font(fonts:&FontSet,text:&str,requested:&CharStyle)->PdfResult<CharStyle>{
    let original=fonts.face(requested)?;
    let covers=|face:&FontFace|ttf_parser::Face::parse(&face.bytes,face.index).ok().is_some_and(|f|text.chars().all(|c|f.glyph_index(c).is_some()));
    if covers(&original){return Ok(requested.clone());}
    let family=requested.font_family.as_deref().unwrap_or_default();
    let name=family.to_ascii_lowercase();let serif=name.contains("serif")&&!name.contains("sans")||["times","georgia","garamond","cambria","mincho","simsun"].iter().any(|s|name.contains(s));
    let kana=text.chars().any(|c|matches!(c.script(),Script::Hiragana|Script::Katakana));
    let families=match (serif,kana){
        (true,true)=>["Noto Serif CJK JP","Noto Serif JP","Yu Mincho","MS Mincho","Noto Serif CJK SC","Noto Serif SC","SimSun","SimSun-ExtB"],
        (true,false)=>["Noto Serif CJK SC","Noto Serif SC","SimSun","SimSun-ExtB","Noto Serif CJK JP","Noto Serif JP","Yu Mincho","MS Mincho"],
        (false,true)=>["Noto Sans CJK JP","Noto Sans JP","Yu Gothic","Meiryo","Noto Sans CJK SC","Noto Sans SC","Microsoft YaHei","DengXian"],
        (false,false)=>["Noto Sans CJK SC","Noto Sans SC","Microsoft YaHei","DengXian","Noto Sans CJK JP","Noto Sans JP","Yu Gothic","Meiryo"],
    };
    let mut missing_glyph=None;
    let mut shaping_error=None;
    for candidate in families{
        let mut style=requested.clone();style.font_family=Some(candidate.to_owned());
        if let Ok(face)=fonts.face(&style){
            // Distinguish an installed, embeddable matching face with a
            // missing character from absence of a matching installed face.
            if let Ok(parsed)=ttf_parser::Face::parse(&face.bytes,face.index){
                if let Some(ch)=text.chars().find(|c|parsed.glyph_index(*c).is_none()){
                    if missing_glyph.is_none(){missing_glyph=Some(ch);}
                }else{match fonts.shape(text,&style){Ok(_)=>return Ok(style),Err(e)=>shaping_error=Some(e)}}
            }
        }
    }
    if let Some(error)=shaping_error{return Err(error);}
    if let Some(ch)=missing_glyph{
        return Err(pdf_diag("PdfCjkGlyphUnavailable",format!("Installed embeddable Chinese/Japanese fonts cannot cover this whole text run (e.g. U+{:04X}). Select a font with the needed characters and refresh the preview, or export TXT/HTML.",ch as u32),vec![("p0",format!("{:04X}",ch as u32))]).into());
    }
    Err(pdf_diag("PdfCjkFontUnavailable",format!("No installed embeddable Chinese/Japanese font matching {family} (bold={}, italic={}). Install a compatible CJK font and refresh the preview, select an available style, or export TXT/HTML.",requested.bold,requested.italic),vec![("family",family.to_owned()),("p0",requested.bold.to_string()),("p1",requested.italic.to_string())]).into())
}
fn resolve_print_cjk_blocks(blocks:&mut [Block],default_family:&str,default_size:f32,fonts:&FontSet)->PdfResult<()>{
    for block in blocks{
        match block{
            Block::Paragraph(p)=>{
                if !p.inlines.iter().any(|inline|matches!(inline,Inline::Text{text,..} if text.chars().any(is_cjk))){continue;}
                let mut out=Vec::with_capacity(p.inlines.len());
                for inline in std::mem::take(&mut p.inlines){
                    if let Inline::Text{text,style}=inline{
                        if !text.chars().any(is_cjk){out.push(Inline::Text{text,style});continue;}
                        // Fail unsupported scripts/controls before trying fallback.
                        ltr_script_runs(&text)?;
                        let mut requested=style.clone();if requested.font_family.is_none(){requested.font_family=Some(default_family.to_owned());}if requested.font_size_pt.is_none(){requested.font_size_pt=Some(default_size);}
                        let mut parts=Vec::new();
                        for (run,cjk) in print_font_runs(&text){
                            let next=if cjk {let chosen=select_print_cjk_font(fonts,run,&requested)?;if chosen.font_family==requested.font_family{style.clone()}else{let mut x=style.clone();x.font_family=chosen.font_family;x}}else{style.clone()};
                            // Avoid creating new token boundaries unless the face
                            // actually changed; preserve legacy layout exactly.
                            if let Some(Inline::Text{text:previous,style:previous_style})=parts.last_mut(){if *previous_style==next{previous.push_str(run);continue;}}
                            parts.push(Inline::Text{text:run.to_owned(),style:next});
                        }
                        // Preserve boundaries between separate authored inlines,
                        // even when a CJK-containing inline keeps its original face.
                        out.extend(parts);
                    }else{out.push(inline);}
                }
                p.inlines=out;
            },
            Block::Table(t)=>for cell in t.rows.iter_mut().flatten(){resolve_print_cjk_blocks(&mut cell.blocks,default_family,default_size,fonts)?;},
            Block::PageBreak=>(),
        }
    }Ok(())
}
/// Conversion of WorldWriter object links is an explicit print-only option.
/// Neither mode edits or rewrites any source hyperlink or its visible label.
#[derive(Debug,Clone,Copy,PartialEq,Eq,Default)]
pub enum PrintWorldLinks {
    #[default]
    Strict,
    AsText,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
enum LinkDisposition{Chapter(usize),HttpUri,WorldText}
fn world_link_id(link:&str)->Option<&str>{
    // writerworld-world:// is emitted by actual World DnD; the legacy
    // writerworld-object:// form also names a world object.
    link.strip_prefix("writerworld-world://").or_else(||link.strip_prefix("writerworld-object://"))
}
fn link_disposition(link:&str,ids:&HashMap<String,usize>,world_text:&std::collections::HashSet<String>)->PdfResult<LinkDisposition>{
    if let Some(i)=ids.get(link){return Ok(LinkDisposition::Chapter(*i));}
    if world_text.contains(link){return Ok(LinkDisposition::WorldText);}
    if (link.starts_with("https://")||link.starts_with("http://")) && link.is_ascii() && !link.chars().any(|c|c.is_control()||c.is_whitespace()) {
        // Require an explicit nonempty authority; no link is visited by this exporter.
        let authority=link.split_once("://").unwrap().1.split(['/', '?','#']).next().unwrap_or("");
        if !authority.is_empty()&&!authority.contains('@') {return Ok(LinkDisposition::HttpUri);}
    }
    Err(pdf_diag("PdfUnsupportedLink",format!("Неподдерживаемая ссылка или цель вне области печати: {link}"),vec![("link",link.to_string())]).into())
}
struct LinkPreflight<'a>{
    db:&'a ProjectDatabase,ids:&'a HashMap<String,usize>,policy:PrintWorldLinks,
    world_text:std::collections::HashSet<String>,
}
impl LinkPreflight<'_>{
    fn validate(&mut self,link:&str)->PdfResult<()>{
        if let Some(raw)=world_link_id(link){
            if self.world_text.contains(link){return Ok(());}
            let id=raw.parse::<i64>().ok().filter(|id|*id>0&&id.to_string()==raw)
                .ok_or_else(||pdf_diag("PdfInvalidWorldLinkId",format!("Некорректный ID объекта мира в ссылке: {link}"),vec![("link",link.to_string())]))?;
            // Read only existence, not the object content/name; the authored
            // label is authoritative. The validated destination set is frozen
            // for the prepared preview/export, not queried again later.
            let exists:bool=self.db.connection().query_row(
                "SELECT EXISTS(SELECT 1 FROM world_objects WHERE id=?1)",[id],|row|row.get(0))?;
            if !exists{return Err(pdf_diag("PdfWorldLinkNotFound",format!("Объект мира с ID {id} не найден: {link}"),vec![("id",id.to_string()),("link",link.to_string())]).into());}
            if self.policy==PrintWorldLinks::Strict {
                return Err(pdf_diag("PdfWorldLinkNotActive",format!("Ссылка на объект мира не печатается как активная. Включите «Печатать ссылки на объекты мира как текст» и обновите предпросмотр. ({link})"),vec![("link",link.to_string())]).into());
            }
            self.world_text.insert(link.to_owned());return Ok(());
        }
        link_disposition(link,self.ids,&self.world_text).map(|_|())
    }
}
/// Frozen original asset bytes are immutable during preview/export. Only
/// visible or actually emitted images are decoded; no new filesystem reads
/// occur after preparation.
struct ApprovedImage{bytes:Vec<u8>,format:image::ImageFormat,w:u32,h:u32}
impl ApprovedImage{
    fn rgba(&self)->PdfResult<image::RgbaImage>{
        let pixels=image::load_from_memory_with_format(&self.bytes,self.format)?.into_rgba8();
        if pixels.dimensions()!=(self.w,self.h){return Err(pdf_label("PdfImageSizeChanged","Размер изображения изменился при декодировании").into());}
        Ok(pixels)
    }
    fn pdf_image(&self)->PdfResult<Image>{
        Ok(Image::from_rgba8(self.rgba()?.into_raw(),self.w,self.h))
    }
}
struct ImageResolver { base:PathBuf, root:PathBuf, cache:HashMap<String,ApprovedImage> }
impl ImageResolver {
    fn new(db:&ProjectDatabase)->PdfResult<Self>{
        let base=db.path().parent().ok_or_else(||pdf_label("PdfMissingProjectParent","Missing project parent"))?.canonicalize()?;
        let stem=db.path().file_stem().and_then(|s|s.to_str()).ok_or_else(||pdf_label("PdfInvalidProjectName","Invalid project name"))?;
        let root=base.join(format!("{stem}_assets"));
        Ok(Self{base,root,cache:HashMap::new()})
    }
    fn get(&mut self,src:&str)->PdfResult<()>{
        if self.cache.contains_key(src){return Ok(());}
        if src.contains(':')||src.is_empty(){return Err(pdf_label("PdfNonProjectImagePath","Non-project image path").into());}
        // WorldWriter stores OS-native relative separators. Normalize only
        // separators, never accept absolute/UNC paths or traversal.
        let portable=src.replace('\\',"/");
        if portable.starts_with('/') || portable.split('/').any(|p|p=="."||p==".."||p.is_empty()){return Err(pdf_label("PdfNonProjectImagePath","Non-project image path").into());}
        let relative=Path::new(&portable);
        if relative.is_absolute()||relative.components().any(|c|!matches!(c,std::path::Component::Normal(_))){return Err(pdf_label("PdfNonProjectImagePath","Non-project image path").into());}
        let candidate=self.base.join(relative);
        if !candidate.starts_with(&self.root){return Err(pdf_label("PdfImageOutsideAssetFolder","Image not in project asset folder").into());}
        let root=self.root.canonicalize()?;
        // A symlinked root is not the selected project's own asset directory.
        if root!=self.root{return Err(pdf_label("PdfAssetRootRedirected","Asset root is redirected").into());}
        let file_path=candidate.canonicalize()?;
        if !file_path.starts_with(&root)||!file_path.is_file(){return Err(pdf_label("PdfImageEscapesAssets","Image escapes project asset folder").into());}
        let mut f=fs::File::open(file_path)?;
        if f.metadata()?.len()>MAX_ASSET_BYTES{return Err(pdf_label("PdfImageByteLimit","Image exceeds byte limit").into());}
        let mut bytes=Vec::new(); std::io::Read::by_ref(&mut f).take(MAX_ASSET_BYTES+1).read_to_end(&mut bytes)?;
        if bytes.len() as u64>MAX_ASSET_BYTES{return Err(pdf_label("PdfImageByteLimit","Image exceeds byte limit").into());}
        // Existing app uses image 0.24; dimensions are inspected before decoding.
        let reader=image::io::Reader::new(std::io::Cursor::new(&bytes)).with_guessed_format()?;
        let (w,h)=reader.into_dimensions()?;
        if w==0||h==0||u64::from(w)*u64::from(h)>MAX_IMAGE_PIXELS{return Err(pdf_label("PdfImagePixelLimit","Image exceeds pixel limit").into());}
        let format=image::guess_format(&bytes)?;
        // Preserve the supplied raster frame. Animated formats are rejected rather than silently flattened.
        if matches!(format,image::ImageFormat::Gif|image::ImageFormat::WebP){return Err(pdf_label("PdfAnimatedOrWebpUnsupported","Animated or WebP input not yet supported; choose static PNG/JPEG/BMP").into());}
        self.cache.insert(src.to_owned(),ApprovedImage{bytes,format,w,h});
        Ok(())
    }
}
fn check_blocks(blocks:&[Block],doc:&Document,fonts:&FontSet,images:&mut ImageResolver,links:&mut LinkPreflight<'_>)->PdfResult<()>{
    for b in blocks{
        match b{
            Block::Paragraph(p)=>{
                if p.style.background.is_some()||p.style.align==Some(Align::Justify){return Err(pdf_label("PdfParagraphStyleUnsupported","Paragraph background/justification is not supported by this print backend").into());}
                // Default style may be required for empty lines or list markers.
                let default=resolve_font_style(doc,&CharStyle::default());fonts.shape("",&default)?;
                for inline in &p.inlines {
                    match inline{
                        Inline::Text{text,style}=>{
                            let s=resolve_font_style(doc,style);
                            fonts.shape(text,&s)?;
                            if let Some(c)=&s.color{color(c)?;}
                            if let Some(l)=&s.link{links.validate(l)?;}
                        },
                        Inline::Image{src,..}=>images.get(src)?,
                        Inline::LineBreak=>(),
                    }
                }
            },
            Block::Table(t)=>{
                // Core currently draws a standard table grid only. Explicit custom styling cannot be discarded.
                for (k,v) in &t.attrs{if k!="border"||v!="1"{return Err(pdf_diag("PdfUnsupportedTableProperty",format!("Unsupported custom table property: {k}"),vec![("k",k.to_string())]).into());}}
                for c in t.rows.iter().flatten(){
                    for (k,v) in &c.attrs{if !matches!(k.as_str(),"colspan"|"rowspan")||v!="1"{return Err(pdf_diag("PdfUnsupportedCellProperty",format!("Unsupported custom cell property: {k}"),vec![("k",k.to_string())]).into());}}
                    check_blocks(&c.blocks,doc,fonts,images,links)?;
                }
            },
            Block::PageBreak=>(),
        }
    }
    Ok(())
}
/// The immutable saved manuscript, physical layout, source image bytes and
/// destination map used by both preview and final PDF. The project is no
/// longer consulted after preparation.
pub struct PreparedPublication{
    snapshot:PublicationSnapshot,layout:PrintLayout,images:ImageResolver,ids:HashMap<String,usize>,footer_family:String,
    world_text:std::collections::HashSet<String>,
}
impl PreparedPublication {
    pub fn page_count(&self)->usize{self.layout.sheets.len()}
    pub fn config(&self)->PrintConfig{self.layout.config}
    pub fn page_number(&self,index:usize)->Option<u32>{self.layout.sheets.get(index).and_then(|p|p.number)}
    pub fn preview_page(&self,index:usize,fonts:&FontSet,max_width:u32,max_height:u32)->PdfResult<PreviewFrame>{
        let draw=self.layout.draw_page_with_footer_font(&self.snapshot,index,fonts,&self.footer_family)?;
        preview::render(self,index,&draw,fonts,max_width,max_height)
    }
}
/// Read saved manuscript only. The caller owns FontSet for the lifetime of
/// preview/export; it must not substitute fonts between these operations.
pub fn prepare_project(db:&ProjectDatabase,scope:PublicationScope,config:PrintConfig,fonts:&FontSet,footer_family:&str)->PdfResult<PreparedPublication>{
    prepare_project_with_world_links(db,scope,config,fonts,footer_family,PrintWorldLinks::Strict)
}
pub fn prepare_project_with_world_links(db:&ProjectDatabase,scope:PublicationScope,config:PrintConfig,fonts:&FontSet,footer_family:&str,policy:PrintWorldLinks)->PdfResult<PreparedPublication>{
    let mut snap=PublicationSnapshot::read(db,scope)?;
    snap.try_map_print_documents(|title,doc|->PdfResult<()>{
        resolve_print_cjk_blocks(&mut doc.blocks,&doc.default_font_family,doc.default_font_size_pt,fonts).map_err(|e|pdf_nested("PdfChapterError",format!("Глава «{}»: {e}",title),vec![("p0",title.to_owned())],"e",e).into())
    })?;
    let mut ids:HashMap<String,usize>=snap.chapters().iter().map(|c|(format!("writerworld-page://{}",c.id),0usize)).collect();
    let mut images=ImageResolver::new(db)?;
    let foot=CharStyle{font_family:Some(footer_family.to_owned()),font_size_pt:Some(9.),..Default::default()};
    if config.page_numbers {fonts.shape("0123456789",&foot)?;}
    let world_text={
        let mut links=LinkPreflight{db,ids:&ids,policy,world_text:std::collections::HashSet::new()};
        for c in snap.chapters(){check_blocks(&c.document.blocks,&c.document,fonts,&mut images,&mut links).map_err(|e|pdf_nested("PdfChapterError",format!("Глава «{}»: {e}",c.title),vec![("p0",c.title.clone())],"e",e))?;}
        links.world_text
    };
    let layout=PrintLayout::compute(&snap,config,fonts)?;
    ids=layout.contents.iter().map(|c|(format!("writerworld-page://{}",c.chapter_id),c.first_sheet)).collect();
    Ok(PreparedPublication{snapshot:snap,layout,images,ids,footer_family:footer_family.to_owned(),world_text})
}
/// Produce real PDF bytes from saved manuscript with real layout, never writes the project.
pub fn export_project(db:&ProjectDatabase,scope:PublicationScope,config:PrintConfig,fonts:&FontSet,footer_family:&str)->PdfResult<Vec<u8>> {
    prepare_project(db,scope,config,fonts,footer_family)?.export(fonts,||false)
}
impl PreparedPublication {
    /// Stream one draw sheet at a time; cancellation is checked between sheets
    /// and expensive asset decoding. No output file exists until caller commits.
    pub fn export(&self,fonts:&FontSet,cancelled:impl Fn()->bool)->PdfResult<Vec<u8>>{
    if cancelled(){return Err(pdf_label("ExportCancelled","Экспорт отменён").into());}
    let mut pdf_images:HashMap<String,Image>=HashMap::new();
    let mut pdf=PdfDoc::new();
    for index in 0..self.layout.sheets.len(){
        if cancelled(){return Err(pdf_label("ExportCancelled","Экспорт отменён").into());}
        let pg=self.layout.draw_page_with_footer_font(&self.snapshot,index,fonts,&self.footer_family)?;
        let mut page=pdf.start_page_with(PageSettings::from_wh(pg.width_pt,pg.height_pt).ok_or_else(||pdf_label("PdfInvalidPage","Invalid page"))?);
        let mut links=vec![];
        let mut surface=page.surface();
        for cmd in &pg.commands{
            match cmd{
                DrawCommand::Rect{x_pt,y_pt,width_pt,height_pt,color:c}=>{
                    if *width_pt==0.||*height_pt==0.{continue;}
                    fill_rect(&mut surface,rect(*x_pt,*y_pt,*width_pt,*height_pt)?,color(c)?);
                },
                DrawCommand::Image{src,x_pt,y_pt,width_pt,height_pt}=>{
                    rect(*x_pt,*y_pt,*width_pt,*height_pt)?;
                    if cancelled(){return Err(pdf_label("ExportCancelled","Экспорт отменён").into());}
                    if !pdf_images.contains_key(src){
                        let asset=self.images.cache.get(src).ok_or_else(||pdf_label("PdfUnapprovedImageReference","Unapproved image reference"))?;
                        pdf_images.insert(src.clone(),asset.pdf_image()?);
                    }
                    let image=pdf_images.get(src).ok_or_else(||pdf_label("PdfPrepareImageFailed","Не удалось подготовить изображение"))?;
                    surface.push_transform(&Transform::from_translate(*x_pt,*y_pt));
                    surface.draw_image(image.clone(),Size::from_wh(*width_pt,*height_pt).ok_or_else(||pdf_label("PdfImageDimensions","Image dimensions"))?);surface.pop();
                },
                DrawCommand::Text{text,x_pt,y_pt,width_pt,height_pt,style:s}=>{
                    if text.is_empty(){continue;}
                    let (actual_width,ascent,actual_height)=fonts.shape(text,s)?;
                    if (actual_width-*width_pt).abs()>0.05||(actual_height-*height_pt).abs()>0.05{return Err(pdf_label("PdfLayoutRendererMismatch","Layout/renderer measurement mismatch").into());}
                    if ![x_pt,y_pt,width_pt,height_pt].iter().all(|v|v.is_finite())||*x_pt<0.||*y_pt<0.||*x_pt+*width_pt>pg.width_pt+0.25||*y_pt+*height_pt>pg.height_pt+0.25{return Err(pdf_label("PdfTextOutsidePage","Text outside page").into());}
                    let f=fonts.face(s)?;let size=FontSet::size(s)?;let baseline=*y_pt+ascent;
                    let c=color(s.color.as_deref().unwrap_or("#000000"))?;
                    surface.set_fill(Some(Fill{paint:c.into(),..Fill::default()}));
                    let runs=ltr_script_runs(text)?;
                    if runs.as_slice().len()==1{
                        surface.draw_text(Point::from_xy(*x_pt,baseline),f.font.clone(),size,text,false,TextDirection::Auto);
                    }else{
                        let mut x=*x_pt;
                        for &run in runs.as_slice(){
                            surface.draw_text(Point::from_xy(x,baseline),f.font.clone(),size,run,false,TextDirection::Auto);
                            x+=fonts.shape(run,s)?.0;
                        }
                    }
                    if s.underline && actual_width>0. {fill_rect(&mut surface,rect(*x_pt,baseline+size*0.08,actual_width,(size*0.06).max(0.5))?,c);}
                    if let Some(l)=&s.link{
                        let disposition=link_disposition(l,&self.ids,&self.world_text)?;
                        // WorldText is intentionally inert; the actual text,
                        // color, underline and placement above are unchanged.
                        if actual_width>0.&&disposition!=LinkDisposition::WorldText {
                            let target=match disposition{
                                LinkDisposition::Chapter(i)=>Target::Destination(XyzDestination::new(i,Point::from_xy(0.,0.)).into()),
                                LinkDisposition::HttpUri=>Target::Action(Action::Link(LinkAction::new(l.clone()))),
                                LinkDisposition::WorldText=>unreachable!(),
                            };
                            links.push(Annotation::new_link(LinkAnnotation::new(rect(*x_pt,*y_pt,actual_width,*height_pt)?,target),Some(text.clone())));
                        }
                    }
                }
            }
        }
        surface.finish();
        for l in links {page.add_annotation(l);}
        page.finish();
    }
    if cancelled(){return Err(pdf_label("ExportCancelled","Экспорт отменён").into());}
    pdf.finish().map_err(|e|format!("{e:?}").into())
    }
}
pub fn write_new_pdf(output:&Path,bytes:&[u8])->PdfResult<()>{
    write_new_pdf_cancellable(output,bytes,||false)
}
pub fn write_new_pdf_cancellable(output:&Path,bytes:&[u8],cancelled:impl Fn()->bool)->PdfResult<()>{
    if cancelled(){return Err(pdf_label("ExportCancelled","Экспорт отменён").into());}
    if !output.extension().is_some_and(|e|e.eq_ignore_ascii_case("pdf")){return Err(pdf_label("PdfChoosePdfPath","Choose a .pdf path").into());}
    if output.symlink_metadata().is_ok(){return Err(pdf_label("PdfDestinationExists","Destination exists").into());}
    let parent=output.parent().filter(|x|!x.as_os_str().is_empty()).unwrap_or_else(||Path::new("."));
    let mut tmp=tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;tmp.as_file_mut().sync_all()?;if cancelled(){return Err(pdf_label("ExportCancelled","Экспорт отменён").into());}tmp.persist_noclobber(output)?;
    Ok(())
}


#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn exact_shape_cache_identity_eviction_and_payload_boundary(){
        let mut c=ShapeCache::with_limits(2,150);
        let a=(12.3_f32,7.4,14.2);
        let b=(7.1_f32,4.2,9.3);
        assert!(c.get(0,12.0_f32.to_bits(),"same").is_none());
        c.insert(0,12.0_f32.to_bits(),"same",a);
        assert_eq!(c.get(0,12.0_f32.to_bits(),"same").unwrap().0.to_bits(),a.0.to_bits());
        // Different face instances and exact size bits never share metrics.
        assert!(c.get(1,12.0_f32.to_bits(),"same").is_none());
        assert!(c.get(0,12.01_f32.to_bits(),"same").is_none());
        assert!(c.get(0,12.0_f32.to_bits(),"Same").is_none());
        c.insert(1,12.0_f32.to_bits(),"same",b);
        assert_eq!(c.get(0,12.0_f32.to_bits(),"same").unwrap().1.to_bits(),a.1.to_bits());
        // LRU touch preserves face 0 and evicts face 1.
        c.insert(2,12.0_f32.to_bits(),"other",b);
        assert!(c.get(1,12.0_f32.to_bits(),"same").is_none());
        assert_eq!(c.get(0,12.0_f32.to_bits(),"same"),Some(a));
        assert_eq!(c.stats.entries,2);
        assert!(c.stats.charged_payload_bytes<=150);
        let long="x".repeat(MAX_SHAPE_TEXT_BYTES+1);
        assert!(c.get(2,12.0_f32.to_bits(),&long).is_none());
        c.insert(2,12.0_f32.to_bits(),&long,b);
        assert_eq!(c.stats.bypass,1);
        assert_eq!(c.stats.entries,2);
        assert!(c.stats.charged_payload_bytes<=150);
    }
    #[test]
    fn empty_font_metrics_match_previous_bits_and_are_finite_when_font_is_available(){
        // Local optional fixture; no bundled font or network dependency.
        let path=Path::new("/usr/share/fonts/truetype/noto");
        if !path.join("NotoSerif-Regular.ttf").is_file(){return;}
        let fonts=FontSet::load_local(Some(path)).unwrap();
        let style=CharStyle{font_family:Some("Noto Serif".into()),font_size_pt:Some(12.0),..Default::default()};
        let f=fonts.face(&style).unwrap();
        let face=ttf_parser::Face::parse(&f.bytes,f.index).unwrap();
        let unit=12.0/face.units_per_em() as f32;
        let old_asc=face.ascender() as f32*unit;
        let old_height=(face.ascender() as f32-face.descender() as f32+face.line_gap() as f32)*unit;
        let m=fonts.shape("",&style).unwrap();
        assert_eq!(m.1.to_bits(),old_asc.to_bits());assert_eq!(m.2.to_bits(),old_height.to_bits());
        for text in ["АБВГ","One more word","1000."]{
            let rb=rustybuzz::Face::from_slice(&f.bytes,f.index).unwrap();
            let mut u=rustybuzz::UnicodeBuffer::new();u.push_str(text);u.guess_segment_properties();
            let old=rustybuzz::shape(&rb,&[],u).glyph_positions().iter().map(|g|g.x_advance as f32).sum::<f32>()*unit;
            let current=fonts.shape(text,&style).unwrap();let hit=fonts.shape(text,&style).unwrap();
            assert_eq!(current.0.to_bits(),old.to_bits());assert_eq!(hit.0.to_bits(),old.to_bits());
        }
        let stats=fonts.shape_cache_stats();
        assert_eq!(stats.hits,3);assert_eq!(stats.misses,3);assert_eq!(stats.vertical_fast,1);
        assert!(fonts.shape("aع",&style).is_err()); // invalid scripts never become a valid cached shape
        assert!(fonts.shape("aع",&style).is_err());
    }

    #[test]
    fn actual_world_link_opt_in_prints_authored_label_and_keeps_other_links(){
        use writer_world_core::{document::Document,editor::{Editor,Position},models::{PageKind,PagePatch}};
        let td=tempfile::tempdir().unwrap();
        let path=td.path().join("World link proof.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let first=db.create_page("Пробуждение",PageKind::Page,None).unwrap();
        let second=db.create_page("Глава вторая",PageKind::Page,None).unwrap();
        let category=db.list_categories().unwrap()[0].id;
        let object=db.create_world_object(category,"Ада").unwrap();
        let family=if cfg!(target_os="windows"){"Arial"}else{"Noto Serif"};
        // Exact authored DnD position, insertion call and color from the real
        // novel-workflow finding. Two normal links are also present.
        let initial=format!("<html><body style='font-family:{family};font-size:12pt'><p>Начало истории архипелага.</p><p><a href='writerworld-page://{second}'>Следующая глава</a> <a href='https://example.com'>Справка</a></p></body></html>");
        let mut editor=Editor::new(Document::from_html(&initial));
        editor.set_cursor(Position{block:0,offset:1},false);
        let world_url=format!("writerworld-world://{object}");
        editor.insert_link(&world_url,"Ада");
        editor.color_last_link("Ада".chars().count(),"#2f6fd0");
        let authored=editor.document().to_html();
        assert!(authored.contains(&world_url)&&authored.contains("Ада"));
        db.update_page(first,&PagePatch{content:Some(authored.clone()),..Default::default()}).unwrap();
        db.update_page(second,&PagePatch{content:Some(format!("<html><body style='font-family:{family};font-size:12pt'><p>Глава вторая.</p></body></html>")),..Default::default()}).unwrap();
        let stale=db.create_page("Пропавший объект",PageKind::Page,None).unwrap();
        db.update_page(stale,&PagePatch{content:Some(format!("<html><body style='font-family:{family};font-size:12pt'><p><a href='writerworld-world://99999'>Нет объекта</a></p></body></html>")),..Default::default()}).unwrap();
        let other=db.create_page("Неподдерживаемая ссылка",PageKind::Page,None).unwrap();
        db.update_page(other,&PagePatch{content:Some(format!("<html><body style='font-family:{family};font-size:12pt'><p><a href='file:///not-an-import'>Путь</a></p></body></html>")),..Default::default()}).unwrap();
        let folder=db.create_page("Книга",PageKind::Folder,None).unwrap();
        // Keep only the two actual book chapters in the selected folder; bad
        // fixtures remain outside that export scope and cannot be accepted.
        db.update_page(first,&PagePatch{parent_id:Some(Some(folder)),..Default::default()}).unwrap();
        db.update_page(second,&PagePatch{parent_id:Some(Some(folder)),..Default::default()}).unwrap();
        let saved=db.get_page(first).unwrap().unwrap();
        let saved_world=db.get_world_object(object).unwrap().unwrap();
        db.close().unwrap();
        let before=fs::read(&path).unwrap();
        let db=ProjectDatabase::open_read_only(&path).unwrap();
        let fonts=FontSet::load_local(None).unwrap();let config=PrintConfig::book_a5();
        let strict=prepare_project(&db,PublicationScope::Folder(folder),config,&fonts,family);
        assert!(strict.err().unwrap().to_string().contains("Печатать ссылки на объекты мира как текст"));
        let prepared=prepare_project_with_world_links(&db,PublicationScope::Folder(folder),config,&fonts,family,PrintWorldLinks::AsText).unwrap();
        assert_eq!(prepared.world_text.len(),1);
        assert_eq!(link_disposition(&world_url,&prepared.ids,&prepared.world_text).unwrap(),LinkDisposition::WorldText);
        assert!(matches!(link_disposition(&format!("writerworld-page://{second}"),&prepared.ids,&prepared.world_text).unwrap(),LinkDisposition::Chapter(_)));
        assert_eq!(link_disposition("https://example.com",&prepared.ids,&prepared.world_text).unwrap(),LinkDisposition::HttpUri);
        let mut legacy=LinkPreflight{db:&db,ids:&prepared.ids,policy:PrintWorldLinks::AsText,world_text:std::collections::HashSet::new()};
        assert!(legacy.validate(&format!("writerworld-object://{object}")).is_ok());
        for malformed in ["writerworld-world://0","writerworld-world://+1","writerworld-world://1?x","writerworld-world://","writerworld-object://99999"]{
            assert!(legacy.validate(malformed).is_err());
        }
        let pg=prepared.layout.draw_page_with_footer_font(&prepared.snapshot,0,&fonts,&prepared.footer_family).unwrap();
        assert!(pg.commands.iter().any(|cmd|matches!(cmd,DrawCommand::Text{text,style,..} if text=="Ада"&&style.link.as_deref()==Some(world_url.as_str())&&style.underline&&style.color.as_deref()==Some("#2f6fd0"))));
        let preview=prepared.preview_page(0,&fonts,380,520).unwrap();
        assert!(preview.rgba.chunks_exact(4).any(|p|p[0]!=255||p[1]!=255||p[2]!=255));
        let pdf=prepared.export(&fonts,||false).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(!pdf.windows(world_url.len()).any(|x|x==world_url.as_bytes()));
        // Actual external PDF parser must verify searchable label and
        // annotations as well; optionally save proof for independent QA.
        if let Some(dir)=std::env::var_os("WW_WORLD_LINK_PRINT_PROOF_DIR"){
            let dir=PathBuf::from(dir);
            fs::write(dir.join("world-link-opt-in.pdf"),&pdf).unwrap();
            image::save_buffer(dir.join("world-link-opt-in-preview.png"),&preview.rgba,preview.width_px,preview.height_px,image::ColorType::Rgba8).unwrap();
        }
        let stale_error=prepare_project_with_world_links(&db,PublicationScope::Chapter(stale),config,&fonts,family,PrintWorldLinks::AsText).err().unwrap().to_string();
        assert!(stale_error.contains("ID 99999")&&stale_error.contains("не найден"));
        let other_error=prepare_project_with_world_links(&db,PublicationScope::Chapter(other),config,&fonts,family,PrintWorldLinks::AsText).err().unwrap().to_string();
        assert!(other_error.contains("file:///not-an-import"));
        assert!(prepare_project_with_world_links(&db,PublicationScope::Chapter(first),config,&fonts,family,PrintWorldLinks::AsText).err().unwrap().to_string().contains("writerworld-page://"));
        assert_eq!(db.connection().total_changes(),0);
        assert_eq!(db.get_page(first).unwrap().unwrap(),saved);
        assert_eq!(db.get_world_object(object).unwrap().unwrap(),saved_world);
        drop(db);
        assert_eq!(fs::read(path).unwrap(),before);
    }
}
