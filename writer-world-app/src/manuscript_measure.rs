//! Text metrics shared with the manuscript canvas.
use hashlink::{LinkedHashMap, linked_hash_map::RawEntryMut};
use std::hash::{BuildHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

use iced::advanced::graphics::text::Paragraph;
use iced::advanced::text::{LineHeight, Paragraph as _, Shaping, Text, Wrapping};
use iced::{alignment, Font, Pixels, Size};
use writer_world_core::document::{CharStyle, DEFAULT_FONT_SIZE_PT};
use writer_world_core::font_measure::{FontMeasurer, FontSet};
use writer_world_core::layout::TextMeasurer;

const DOC_SHAPING: Shaping = Shaping::Basic;

// Basic shaping deliberately keeps the existing Latin/Russian layout, but
// has no cross-font fallback for Han/Kana when e.g. Arial is requested.
// Keep the author's exact font/style and opt into fallback shaping only for
// contiguous CJK script/punctuation runs. UI language never chooses it.
fn cjk_scalar(c:char)->bool{
    matches!(c,'\u{2e80}'..='\u{2fff}'|'\u{3000}'..='\u{30ff}'|'\u{31c0}'..='\u{31ff}'|
        '\u{3400}'..='\u{9fff}'|'\u{f900}'..='\u{faff}'|'\u{ff00}'..='\u{ffef}'|
        '\u{20000}'..='\u{2ffff}'|'\u{30000}'..='\u{323af}')
}
fn variation_selector(c:char)->bool{matches!(c,'\u{fe00}'..='\u{fe0f}'|'\u{e0100}'..='\u{e01ef}')}

/// The same borrowed run boundaries for width, advances and both Canvas
/// painters. No document token, authored font, color, or text is changed.
pub(super) fn doc_runs(mut text:&str)->impl Iterator<Item=(&str,Shaping)>{
    std::iter::from_fn(move||{
        if text.is_ascii(){return (!text.is_empty()).then(||(std::mem::take(&mut text),DOC_SHAPING));}
        let first=text.chars().next()?;
        let cjk=cjk_scalar(first);
        let end=text.char_indices().skip(1).find(|(_,ch)|
            !(cjk&&variation_selector(*ch))&&cjk_scalar(*ch)!=cjk
        ).map_or(text.len(),|(i,_)|i);
        let (run,rest)=text.split_at(end);text=rest;
        Some((run,if cjk{Shaping::Advanced}else{DOC_SHAPING}))
    })
}
const MAX_CACHED_RUNS: usize = 16_384;
const MAX_RUN_TEXT_BYTES: usize = 1024;
const MAX_CACHE_BYTES: usize = 8 * 1024 * 1024;
// hashlink retains freed list nodes for reuse. Budget for *all* allocated
// nodes (including its sentinel/free list), not just live entries. 256 bytes
// is deliberately larger than the key, value, links and allocator overhead.
// At this entry cap the hash table's maximum 64K pointer/control buckets,
// plus its old table during a resize, fit inside the 1 MiB reserve.
const NODE_RESERVE: usize = 256;
const TABLE_RESERVE: usize = 1024 * 1024;
const CACHE_OVERHEAD_RESERVE: usize = (MAX_CACHED_RUNS + 1) * NODE_RESERVE + TABLE_RESERVE;
const MAX_PAYLOAD_BYTES: usize = MAX_CACHE_BYTES - CACHE_OVERHEAD_RESERVE;

pub fn doc_size(style: &CharStyle) -> f32 {
    (style.font_size_pt.unwrap_or(DEFAULT_FONT_SIZE_PT) * 4.0 / 3.0).max(1.0)
}

pub struct ManuscriptMeasurer(FontMeasurer);

pub fn measurer() -> ManuscriptMeasurer {
    // Preserve the established vertical page spacing; widths come from Iced, not Fontdue.
    static FONTS: OnceLock<Arc<FontSet>> = OnceLock::new();
    ManuscriptMeasurer(FontMeasurer::new(FONTS.get_or_init(|| Arc::new(FontSet::load())).clone()))
}

#[derive(Default)]
struct RunMetrics {
    width: f32,
    advances: Vec<f32>,
    // Chosen actual display face for a single shaped run. This lives only
    // in the bounded width cache, never in the authored CharStyle.
    render_font: Option<Font>,
}

fn measure_run(text: &str, font: Font, size: f32) -> RunMetrics {
    let mut runs=doc_runs(text);
    let Some((head,shaping))=runs.next() else{return RunMetrics::default();};
    let mut metrics=measure_shaped_run(head,font,size,shaping);
    for (run,shaping) in runs{
        let next=measure_shaped_run(run,font,size,shaping);
        metrics.width+=next.width;
        metrics.advances.extend(next.advances);
        metrics.render_font=None;
    }
    metrics
}

fn shaped_paragraph(text:&str,font:Font,size:f32,shaping:Shaping)->Paragraph{
    Paragraph::with_text(Text {
        content: text,
        bounds: Size::INFINITY,
        size: Pixels(size),
        line_height: LineHeight::Relative(1.2),
        font,
        horizontal_alignment: alignment::Horizontal::Left,
        vertical_alignment: alignment::Vertical::Top,
        shaping,
        wrapping: Wrapping::None,
    })
}

fn missing_glyphs(paragraph:&Paragraph)->usize{
    paragraph.buffer().layout_runs().flat_map(|run|run.glyphs.iter()).filter(|glyph|glyph.glyph_id==0).count()
}

/// The requested style is always tried first. If Iced's normal fallback
/// cannot find the missing CJK glyphs (notably bold italic with Georgia),
/// select a readable platform face for this run only. Prefer matching
/// serif/sans, weight and style; upright/regular are last resort when the
/// installed CJK fonts do not provide the requested variant.
fn cjk_paragraph(text:&str,requested:Font,size:f32)->(Paragraph,Font){
    let mut paragraph=shaped_paragraph(text,requested,size,Shaping::Advanced);
    let mut missing=missing_glyphs(&paragraph);
    if missing==0{return (paragraph,requested);}
    let serif=match requested.family{
        iced::font::Family::Serif=>true,
        iced::font::Family::Name(name)=>["Georgia","Times New Roman","Cambria","Palatino Linotype","Noto Serif","DejaVu Serif","Liberation Serif"].iter().any(|family|name.eq_ignore_ascii_case(family)),
        _=>false,
    };
    let kana=text.chars().any(|c|matches!(c,'\u{3040}'..='\u{30ff}'|'\u{31f0}'..='\u{31ff}'|'\u{ff66}'..='\u{ff9f}'));
    #[cfg(target_os="windows")]
    let families=match (serif,kana){
        (true,true)=>["Yu Mincho","MS Mincho","SimSun","Yu Gothic UI","Microsoft YaHei UI","MS Gothic"],
        (true,false)=>["SimSun","Yu Mincho","MS Mincho","Microsoft YaHei UI","Yu Gothic UI","MS Gothic"],
        (false,true)=>["Yu Gothic UI","MS Gothic","Microsoft YaHei UI","Yu Mincho","SimSun","MS Mincho"],
        (false,false)=>["Microsoft YaHei UI","Yu Gothic UI","MS Gothic","SimSun","Yu Mincho","MS Mincho"],
    };
    #[cfg(not(target_os="windows"))]
    let families=match (serif,kana){
        (true,true)=>["Noto Serif CJK JP","Noto Serif CJK SC","Noto Sans CJK JP","Noto Sans CJK SC"],
        (true,false)=>["Noto Serif CJK SC","Noto Serif CJK JP","Noto Sans CJK SC","Noto Sans CJK JP"],
        (false,true)=>["Noto Sans CJK JP","Noto Sans CJK SC","Noto Serif CJK JP","Noto Serif CJK SC"],
        (false,false)=>["Noto Sans CJK SC","Noto Sans CJK JP","Noto Serif CJK SC","Noto Serif CJK JP"],
    };
    let mut chosen=requested;
    let variants=[(requested.weight,requested.style),(requested.weight,iced::font::Style::Normal),
        (iced::font::Weight::Normal,iced::font::Style::Normal)];
    for (index,(weight,style)) in variants.into_iter().enumerate(){
        if variants[..index].contains(&(weight,style)){continue;}
        for family in families.into_iter().map(iced::font::Family::Name).chain([iced::Font::DEFAULT.family]){
            let candidate=Font{family,weight,style,..requested};
            if candidate==requested{continue;}
            let probe=shaped_paragraph(text,candidate,size,Shaping::Advanced);
            let remaining=missing_glyphs(&probe);
            if remaining==0{return(probe,candidate);}
            if remaining<missing{missing=remaining;paragraph=probe;chosen=candidate;}
        }
    }
    // A genuinely absent character cannot be manufactured by this editor.
    // Keep the best measured face and its actual missing-glyph behavior.
    (paragraph,chosen)
}

fn measure_shaped_run(text: &str, requested: Font, size: f32, shaping:Shaping) -> RunMetrics {
    let (paragraph,font)=if shaping==Shaping::Advanced{cjk_paragraph(text,requested,size)}
        else{(shaped_paragraph(text,requested,size,shaping),requested)};
    let count = text.chars().count();
    let width = paragraph.min_width();
    if let Some(run) = paragraph.buffer().layout_runs().next() {
        // With Basic shaping an ordinary LTR run has a glyph per scalar, in order.
        if shaping==DOC_SHAPING&&run.glyphs.len()==count&&run.glyphs.iter().all(|glyph|!glyph.level.is_rtl()){
            return RunMetrics { width, advances: run.glyphs.iter().map(|glyph| glyph.w).collect(),render_font:Some(font) };
        }
        // Advanced CJK may map a base Kana + combining dakuten or variation
        // selector to one glyph. Charge its width to the actual UTF-8 cluster
        // start rather than estimating individual combining-mark advances.
        // Core hit-testing snaps inter-atom positions to grapheme boundaries.
        if shaping==Shaping::Advanced&&run.glyphs.iter().all(|glyph|!glyph.level.is_rtl()){
            let starts=text.char_indices().map(|(i,_)|i).collect::<Vec<_>>();
            let mut advances=vec![0.;count];
            let mut valid=true;
            for glyph in run.glyphs{
                if let Ok(index)=starts.binary_search(&glyph.start){advances[index]+=glyph.w;}
                else{valid=false;break;}
            }
            let total: f32=advances.iter().sum();
            if valid&&total.is_finite()&&((total-width).abs()<0.1||total>0.){
                if (total-width).abs()>=0.1{advances.iter_mut().for_each(|advance|*advance*=width/total);}
                return RunMetrics{width,advances,render_font:Some(font)};
            }
        }
    }
    // Complex/RTL text has no reliable scalar-to-glyph map under Basic shaping.
    // Preserve its established logical fallback; advanced CJK uses this only
    // if the renderer supplied no usable cluster mapping.
    let advances = if count > 1 {
        let mut raw = text.chars().map(|ch| measure_shaped_run(ch.encode_utf8(&mut [0; 4]), font, size,shaping).width)
            .collect::<Vec<_>>();
        let total: f32 = raw.iter().sum();
        if total > 0.0 {
            raw.iter_mut().for_each(|advance| *advance *= width / total);
        }
        raw
    } else {
        vec![width; count]
    };
    RunMetrics { width, advances,render_font:Some(font) }
}

#[derive(Debug, PartialEq, Eq)]
struct RunKey {
    font: Font,
    size_bits: u32,
    text: Box<str>,
}

impl Hash for RunKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.font, self.size_bits, self.text.as_ref()).hash(state);
    }
}

/// A bounded LRU of exact Iced results. One-off words evict the oldest
/// entries, not the entire cache; the constantly reused words stay hot.
/// The borrowed lookup avoids allocating a String on every width query.
struct RunCache {
    runs: LinkedHashMap<RunKey, RunMetrics>,
    payload_bytes: usize,
    max_entries: usize,
    max_payload_bytes: usize,
}

impl RunCache {
    fn new() -> Self {
        Self::with_limits(MAX_CACHED_RUNS, MAX_PAYLOAD_BYTES)
    }

    fn with_limits(max_entries: usize, max_payload_bytes: usize) -> Self {
        Self { runs: LinkedHashMap::new(), payload_bytes: 0, max_entries, max_payload_bytes }
    }

    fn payload_charge(text: &str, metrics: &RunMetrics) -> usize {
        // Box<str> holds exactly text.len() bytes. The vector's reserved
        // capacity is charged, not merely its current length. Include a
        // conservative allocation overhead for each dynamic allocation.
        text.len().saturating_add(metrics.advances.capacity().saturating_mul(std::mem::size_of::<f32>()))
            .saturating_add(64)
    }

    fn get(&mut self, font: Font, size_bits: u32, text: &str) -> Option<&RunMetrics> {
        let mut hasher = self.runs.hasher().build_hasher();
        (font, size_bits, text).hash(&mut hasher);
        let hash = hasher.finish();
        match self.runs.raw_entry_mut().from_hash(hash, |key| {
            key.font == font && key.size_bits == size_bits && key.text.as_ref() == text
        }) {
            RawEntryMut::Occupied(mut entry) => {
                entry.to_back();
                Some(entry.into_mut())
            }
            RawEntryMut::Vacant(_) => None,
        }
    }

    /// The caller only inserts a measured cache miss while holding the lock.
    fn insert(&mut self, font: Font, size_bits: u32, text: &str, metrics: RunMetrics) {
        let charge = Self::payload_charge(text, &metrics);
        if self.max_entries == 0 || charge > self.max_payload_bytes || text.len() > MAX_RUN_TEXT_BYTES {
            return;
        }
        while self.runs.len() >= self.max_entries || self.payload_bytes > self.max_payload_bytes - charge {
            let Some((old_key, old_metrics)) = self.runs.pop_front() else { return; };
            self.payload_bytes -= Self::payload_charge(&old_key.text, &old_metrics);
        }
        let key = RunKey { font, size_bits, text: text.into() };
        let old = self.runs.insert(key, metrics);
        debug_assert!(old.is_none(), "run cache inserts only exact misses");
        self.payload_bytes += charge;
        debug_assert!(self.runs.len() <= self.max_entries && self.payload_bytes <= self.max_payload_bytes);
    }
}

static CACHE: OnceLock<Mutex<RunCache>> = OnceLock::new();

fn with_metrics<T>(text: &str, style: &CharStyle, read: impl FnOnce(&RunMetrics) -> T) -> T {
    let font = super::doc_font(style);
    let size = doc_size(style);
    if text.is_empty() || text.len() > MAX_RUN_TEXT_BYTES {
        return read(&if text.is_empty() { RunMetrics::default() } else { measure_run(text, font, size) });
    }
    let size_bits = size.to_bits();
    let mut cache = CACHE.get_or_init(|| Mutex::new(RunCache::new())).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(measured) = cache.get(font, size_bits, text) {
        return read(measured);
    }
    let measured = measure_run(text, font, size);
    let result = read(&measured);
    cache.insert(font, size_bits, text, measured);
    result
}

/// Called with an individual doc_runs fragment. The same chosen face is
/// recovered from the exact width cache used by wrapping and caret offsets.
pub(super) fn doc_run_font(text:&str,style:&CharStyle,shaping:Shaping)->Font{
    let requested=super::doc_font(style);
    if shaping==DOC_SHAPING{return requested;}
    with_metrics(text,style,|metrics|metrics.render_font.unwrap_or(requested))
}

impl TextMeasurer for ManuscriptMeasurer {
    fn text_width(&self, text: &str, style: &CharStyle) -> f32 {
        with_metrics(text, style, |run| run.width)
    }

    fn text_advances(&self, text: &str, style: &CharStyle) -> Vec<f32> {
        with_metrics(text, style, |run| run.advances.clone())
    }

    fn line_height(&self, style: &CharStyle) -> f32 {
        self.0.line_height(style)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::graphics::text::{cache, font_system};
    use writer_world_core::document::Document;
    use writer_world_core::editor::{Editor, Position};
    use writer_world_core::layout::{DocumentLayout, LayoutConfig};

    // Canvas draws through this Iced cache, at the effective (possibly fractional) zoom.
    fn canvas_width(text: &str, style: &CharStyle, scale: f32) -> f32 {
        let size = doc_size(style) * scale;
        let runs=doc_runs(text).map(|(content,shaping)|(content,shaping,doc_run_font(content,style,shaping))).collect::<Vec<_>>();
        let mut font_system = font_system().write().unwrap();
        let mut canvas_cache = cache::Cache::new();
        runs.into_iter().map(|(content,shaping,font)|canvas_cache.allocate(font_system.raw(), cache::Key {
            content,
            size,
            line_height: size * 1.2,
            font,
            bounds: Size::INFINITY,
            shaping,
        }).1.min_bounds.width).sum()
    }

    fn assert_close(a: f32, b: f32, label: &str) {
        assert!((a - b).abs() < 0.1, "{label}: {a} versus {b}");
    }


    #[test]
    fn actual_audit45_manuscript_mixed_cjk_body_table_glyphs_caret_and_saved_content(){
        use crate::*;
        use iced::advanced::{layout,renderer,widget::Tree,Layout,Renderer as _};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        use crate::toolbar_dropdown::tests::{click,event_at,raster,save_software_evidence};
        use writer_world_core::editor::{CellPos,Position};
        #[derive(Clone,Debug)]
        struct PaintRun { text:String, at:Point, font:iced::Font, px:f32, shaping:iced::widget::text::Shaping, width:f32, missing:usize, glyphs:usize }
        struct ZoomReset(u32);
        impl Drop for ZoomReset{fn drop(&mut self){PAGE_ZOOM.store(self.0,std::sync::atomic::Ordering::Relaxed);}}
        let _zoom=ZoomReset(PAGE_ZOOM.load(std::sync::atomic::Ordering::Relaxed));PAGE_ZOOM.store(100,std::sync::atomic::Ordering::Relaxed);
        let temp=tempfile::tempdir().unwrap();
        settings::with_test_file(temp.path().join("settings.json"),||{
        let path=temp.path().join("mixed-cjk.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let pure=db.create_page("Latin Cyrillic",PageKind::Page,None).unwrap();
        let mixed=db.create_page("Mixed manuscript",PageKind::Page,None).unwrap();
        let pure_html="<p>AUDIT45_PURE Русский AV To ffi</p><p><b>мир ШШШ</b> English Español</p>";
        db.update_page(pure,&PagePatch{content:Some(pure_html.into()),..Default::default()}).unwrap();
        let a="AUDIT45_BODY Русский ";
        let b="霧港中文、日本語か\u{3099}な。";
        let c=" TailLatin";
        let d="雪原漢字カナ。";
        let e="CELL45 ";
        let f="資料館水晶、港";
        let html=format!("<p>{a}{b}{c}</p><p><span style='font-family:Georgia;font-size:15pt;'><b><i>{d}</i></b></span> StyledTail</p><table><tr><td><p>{e}{f} tail</p></td><td>Other cell</td></tr></table><p>END45</p>");
        db.update_page(mixed,&PagePatch{content:Some(html),..Default::default()}).unwrap();
        let pure_before=db.get_page(pure).unwrap().unwrap();
        let original=db.get_page(mixed).unwrap().unwrap();
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
        app.open_path(path.clone());app.show_pages=true;app.show_world=true;
        let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
        let _=app.update(Message::WindowResized(win,size.width,size.height));let _=app.update(Message::SetToolPosition("top".into()));
        let mut tree=Tree::empty();
        let output=std::env::var_os("WW_AUDIT45_FRAME_DIR").map(PathBuf::from);
        let paint=|app:&App,tree:&mut Tree,stage:&str|{
            let element=app.main_view();tree.diff(element.as_widget());
            let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let n=element.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
            let theme=app.theme();let palette=theme.extended_palette();
            element.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&n),mouse::Cursor::Unavailable,&viewport);
            let Renderer::Secondary(mut skia)=r else{panic!()};let mut runs=Vec::new();
            for layer in skia.layers(){for item in &layer.text{for entry in item.as_slice(){
                if let RenderedText::Cached{content,font,shaping,size,clip_bounds,bounds,vertical_alignment,..}=entry{
                    if *vertical_alignment!=iced::alignment::Vertical::Top{continue;}
                    let at=Point::new(bounds.x,bounds.y)*item.transformation();
                    if at.x<240.||at.x>1134.||at.y<150.||at.y>760.{continue;}
                    if !content.contains("AUDIT45")&&!content.contains("TailLatin")&&!content.contains("CELL45")&&!content.contains("StyledTail")&&!content.contains("Other cell")&&!content.contains("END45")&&!content.contains("мир")&&!content.contains("English Español")&&
                        !content.chars().any(|c|matches!(c,'\u{3000}'..='\u{30ff}'|'\u{3400}'..='\u{9fff}')){continue;}
                    let anchor=Rectangle{x:bounds.x,y:bounds.y,width:1.,height:1.};
                    if anchor.intersection(clip_bounds).is_none()||(anchor*item.transformation()).intersection(&layer.bounds).is_none(){continue;}
                    let p=Paragraph::with_text(Text{content,bounds:Size::INFINITY,size:*size,line_height:LineHeight::Relative(1.2),font:*font,
                        horizontal_alignment:alignment::Horizontal::Left,vertical_alignment:alignment::Vertical::Top,shaping:*shaping,wrapping:Wrapping::None});
                    let glyphs=p.buffer().layout_runs().flat_map(|run|run.glyphs.iter()).collect::<Vec<_>>();
                    let missing=glyphs.iter().filter(|g|g.glyph_id==0).count();
                    eprintln!("AUDIT45 {stage} {shaping:?} {} glyphs missing={missing}, width={:.2}, font={:?}: {:?}",glyphs.len(),p.min_width(),font,content);
                    runs.push(PaintRun{text:content.clone(),at,font:*font,px:size.0,shaping:*shaping,width:p.min_width(),missing,glyphs:glyphs.len()});
                }
            }}}
            if let Some(dir)=&output{save_software_evidence(&raster(app,tree,size,1.),dir.join(format!("{stage}.png")));}
            runs
        };
        let open=|app:&mut App,tree:&mut Tree,id:i64,name:&str|{
            let labels=crate::toolbar_dropdown::tests::format_labels(app,tree,size);
            let at=labels.iter().find(|(t,r)|t==name&&r.x<225.&&r.y>65.).expect("actual page row").1.center();
            let m=click(app,tree,size,at).into_iter().find(|m|matches!(m,Message::TreeSelect(v) if *v==id)).unwrap();
            let _=app.update(m);assert_eq!(app.active_file(),Some(id));
        };
        if app.active_file()!=Some(pure){open(&mut app,&mut tree,pure,"Latin Cyrillic");}
        let mut defects=Vec::new();
        for dark in [true,false]{
            let _=app.update(Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
            let runs=paint(&app,&mut tree,&format!("pure-{dark}"));
            assert!(runs.iter().any(|r|r.text.starts_with("AUDIT45_PURE")));
            assert!(runs.iter().all(|r|r.shaping==Shaping::Basic&&r.missing==0),"ordinary script changed: {runs:?}");
        }
        open(&mut app,&mut tree,mixed,"Mixed manuscript");
        let authored=app.editor.document().clone();assert!(app.editor.selection_range().is_none());
        let m=measurer();
        let table=authored.blocks.iter().position(|v|matches!(v,Block::Table(_))).unwrap();
        for (locale,dark,zoom) in [(i18n::Locale::Ru,true,100),(i18n::Locale::Ja,false,90),(i18n::Locale::ZhHans,true,80),(i18n::Locale::En,false,100)]{
            app.settings.language=locale;let _=app.update(Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
            let _=app.update(Message::PageZoom(zoom-page_zoom_percent()));assert_eq!(page_zoom_percent(),zoom);
            let tag=format!("{}-{dark}-{zoom}",locale.code());
            let runs=paint(&app,&mut tree,&tag);
            let body=runs.iter().find(|r|r.text.starts_with("AUDIT45_BODY")).expect("actual body text record, manuscript not blank");
            let cell=runs.iter().find(|r|r.text.starts_with("CELL45")).expect("actual table canvas record");
            for sample in [b,d,f]{
                assert!(runs.iter().any(|r|r.text.contains(sample)), "actual canvas did not emit authored sample {sample:?}: {runs:?}");
            }
            for run in &runs{
                if run.glyphs==0||run.missing>0 {defects.push(format!("{tag}: {:?}, missing {}/{}",run.text,run.missing,run.glyphs));}
            }
            let scale=body.px/doc_size(&CharStyle::default());assert!(scale>0.3&&scale<1.6);
            let font=crate::doc_font(&CharStyle::default());assert_eq!(body.font,font);assert_eq!(cell.font,font);
            let origin=app.layout.caret(&authored,&m,Position{block:0,offset:0}).unwrap();
            let start=Position{block:0,offset:a.chars().count()};
            let end=Position{block:0,offset:a.chars().count()+b.chars().count()};
            let screen_at=|pos:Position|{
                let c=app.layout.caret(&authored,&m,pos).unwrap();assert_eq!(c.page,origin.page);
                Point::new(body.at.x+(c.x-origin.x)*scale,body.at.y+(c.y-origin.y+c.height*0.5)*scale)
            };
            let start_at=screen_at(start);let end_at=screen_at(end);
            let bpaint=runs.iter().find(|r|r.text==b).expect("actual isolated CJK body paint");
            assert_eq!(bpaint.shaping,Shaping::Advanced);
            assert_eq!(bpaint.font,doc_run_font(b,&CharStyle::default(),Shaping::Advanced));
            assert!((bpaint.at.x-start_at.x).abs()<0.2&&(bpaint.at.x+bpaint.width-end_at.x).abs()<0.2,
                "actual visible run boundaries vs caret: {bpaint:?} {start_at:?} {end_at:?}");
            let styled=runs.iter().find(|r|r.text==d).expect("actual bold italic CJK paint");
            let Block::Paragraph(styled_para)=&authored.blocks[1] else{panic!()};
            let writer_world_core::document::Inline::Text{style:authored_style,..}=&styled_para.inlines[0]else{panic!()};
            assert_eq!(authored_style.font_family.as_deref(),Some("Georgia"));assert!(authored_style.bold&&authored_style.italic);
            assert_eq!(styled.font,doc_run_font(d,authored_style,Shaping::Advanced));
            assert_eq!(styled.shaping,Shaping::Advanced);
            assert!((styled.width-m.text_width(d,authored_style)*scale).abs()<0.2);
            let begin=event_at(&app,&mut tree,size,start_at,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))).1;
            let mm=begin.into_iter().find(|v|matches!(v,Message::Click{..})).expect("native body caret press");let _=app.update(mm);assert_eq!(app.editor.cursor(),start);
            let drag=event_at(&app,&mut tree,size,end_at,Event::Mouse(mouse::Event::CursorMoved{position:end_at})).1;
            let mm=drag.into_iter().find(|v|matches!(v,Message::DragSelect{..})).expect("native CJK drag selection");let _=app.update(mm);
            let _=event_at(&app,&mut tree,size,end_at,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
            assert_eq!(app.editor.selection_range(),Some((start,end)));
            paint(&app,&mut tree,&format!("{tag}-selected"));
            let c0=app.layout.cell_caret(&authored,&m,CellPos{block:table,row:0,col:0,offset:0}).unwrap();
            let c1=app.layout.cell_caret(&authored,&m,CellPos{block:table,row:0,col:0,offset:e.chars().count()+2}).unwrap();
            let cell_at=Point::new(cell.at.x+(c1.x-c0.x)*scale,cell.at.y+(c1.y-c0.y+c1.height*0.5)*scale);
            let cp=app.layout.cell_caret(&authored,&m,CellPos{block:table,row:0,col:0,offset:e.chars().count()}).unwrap();
            let ce=app.layout.cell_caret(&authored,&m,CellPos{block:table,row:0,col:0,offset:e.chars().count()+f.chars().count()}).unwrap();
            let fpaint=runs.iter().find(|r|r.text==f).expect("actual isolated CJK table paint");
            assert_eq!(fpaint.font,doc_run_font(f,&CharStyle::default(),Shaping::Advanced));assert_eq!(fpaint.shaping,Shaping::Advanced);
            assert!((fpaint.at.x-(cell.at.x+(cp.x-c0.x)*scale)).abs()<0.2&&(fpaint.at.x+fpaint.width-(cell.at.x+(ce.x-c0.x)*scale)).abs()<0.2);
            let mclick=click(&app,&mut tree,size,cell_at).into_iter().find(|v|matches!(v,Message::Click{..})).expect("actual table caret click");let _=app.update(mclick);
            assert_eq!(app.editor.cell(),Some(CellPos{block:table,row:0,col:0,offset:e.chars().count()+2}));
            let mclick=click(&app,&mut tree,size,start_at).into_iter().find(|v|matches!(v,Message::Click{..})).unwrap();let _=app.update(mclick);
            assert_eq!(app.editor.cursor(),start);assert!(app.editor.cell().is_none());
        }
        let at=app.editor.cursor();let mut reference=Editor::new(authored.clone());reference.set_cursor(at,false);
        for ch in "文QÑЯ".chars(){
            let typed=ch.to_string();let key=Key::Character(typed.clone().into());
            let ev=Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(keyboard::key::Code::KeyQ),location:keyboard::Location::Standard,modifiers:iced::keyboard::Modifiers::empty(),text:Some(typed.clone().into())});
            let(st,msgs)=event_at(&app,&mut tree,size,Point::new(700.,400.),ev.clone());
            assert_eq!(st,event::Status::Ignored);for msg in msgs{let _=app.update(msg);}
            let _=app.update(App::keyboard_message(&ev,st,win).expect("native text input"));reference.insert_text(&typed);
        }
        assert_eq!(app.editor.document(),reference.document());assert_eq!(app.editor.cursor(),reference.cursor());
        crate::toolbar_dropdown::tests::actual_history_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",iced::keyboard::Modifiers::CTRL);assert!(reference.undo());assert_eq!(app.editor.document(),reference.document());
        crate::toolbar_dropdown::tests::actual_history_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyY,"н",iced::keyboard::Modifiers::CTRL);assert!(reference.redo());assert_eq!(app.editor.document(),reference.document());
        assert_eq!(db.get_page(mixed).unwrap().unwrap(),original);
        let expected=reference.document().clone();let _=app.update(Message::Tool(Tool::Save));
        assert_eq!(db.get_page(mixed).unwrap().unwrap().content,expected.to_html());assert_eq!(db.get_page(pure).unwrap().unwrap(),pure_before);
        let(mut reopened,_)=App::new();reopened.open_path(path);if reopened.active_file()!=Some(mixed){let _=reopened.update(Message::TreeSelect(mixed));}assert_eq!(reopened.editor.document(),&expected);
        eprintln!("AUDIT45 {} missing-glyph runs: {:?}",defects.len(),defects);
        assert!(defects.is_empty(),"actual manuscript body/table missing glyphs");
        });
    }


    #[test]
    fn audit45_script_runs_legacy_metrics_cjk_wrap_pagination_and_caret_match(){
        use writer_world_core::{document::Block,layout::{line_atom_offsets,line_segments,LineSegment,PlacedItem}};
        let m=measurer();
        let style=CharStyle::default();
        let cjk="霧港中文、日本語か\u{3099}な。";
        let mixed=format!("AV To ffi Русский {cjk} English Español");
        let runs=doc_runs(&mixed).collect::<Vec<_>>();
        assert_eq!(runs,vec![("AV To ffi Русский ",Shaping::Basic),(cjk,Shaping::Advanced),(" English Español",Shaping::Basic)]);
        assert_eq!(doc_runs("山\u{fe00}海").collect::<Vec<_>>(),vec![("山\u{fe00}海",Shaping::Advanced)]);
        for family in ["Arial","Georgia","Courier New"]{
            for (bold,italic) in [(false,false),(true,true)]{
                let style=CharStyle{font_family:Some(family.into()),bold,italic,..style.clone()};
                for ordinary in ["AV To ffi", "мир Привет ШШШ", "English Español Русский"]{
                    let old=measure_shaped_run(ordinary,super::super::doc_font(&style),doc_size(&style),DOC_SHAPING);
                    assert_eq!(m.text_width(ordinary,&style).to_bits(),old.width.to_bits());
                    assert_eq!(m.text_advances(ordinary,&style),old.advances);
                }
                let adv=m.text_advances(&mixed,&style);
                assert_eq!(adv.len(),mixed.chars().count());
                assert!(adv.iter().all(|v|v.is_finite()&&*v>=0.));
                for zoom in [0.8,0.9,1.,1.35]{
                    assert_close(adv.iter().sum::<f32>()*zoom,canvas_width(&mixed,&style,zoom),&format!("{family} {zoom}"));
                }
            }
        }
        let long=format!("Start {cjk} {}",cjk.repeat(85));
        let doc=Document::from_html(&format!("<p>{long}</p><p>Second paragraph</p>"));
        let layout=DocumentLayout::compute(&doc,LayoutConfig{page_width:310.,page_height:240.,margin:24.,..Default::default()},&m);
        assert!(layout.page_count()>2,"CJK long manuscript should paginate");
        let Block::Paragraph(para)=&doc.blocks[0]else{panic!()};
        let chars=long.chars().collect::<Vec<_>>();
        let mut lines_checked=0;let mut positions_checked=0;
        for (page,page_data) in layout.pages.iter().enumerate(){
            for item in &page_data.items{
                let PlacedItem::Lines{block,lines}=item else{continue};
                if *block!=0{continue;}
                for line in lines{
                    let segments=line_segments(para,line.start,line.end);
                    let [LineSegment::Text{text,style}]=segments.as_slice()else{panic!("single style {segments:?}")};
                    let width=m.text_width(text.trim_end(),style);
                    assert!((width-line.width).abs()<0.2,"painted line width {width} vs layout {}",line.width);
                    assert!(width<=line.avail+0.2,"wrapped CJK line exceeds available width");
                    let offsets=line_atom_offsets(para,line,&m);
                    assert_eq!(offsets.len(),line.end-line.start+1);assert!(offsets.windows(2).all(|w|w[1]>=w[0]));
                    for off in line.start+1..line.end{
                        // Grapheme boundaries only. Before a combining mark
                        // is not a valid native caret position.
                        if chars.get(off).is_some_and(|c|*c=='\u{3099}'||c.is_whitespace())||chars.get(off-1).is_some_and(|c|c.is_whitespace()){continue;}
                        let pos=Position{block:0,offset:off};
                        let x=line.x+offsets[off-line.start];
                        assert_eq!(layout.position_at(&doc,&m,page,x,line.y+line.height*0.5),Some(pos),"native CJK offset on wrapped line {page} {off}");
                        positions_checked+=1;
                    }
                    lines_checked+=1;
                }
            }
        }
        eprintln!("AUDIT45 long CJK pages={} lines={lines_checked} caret_boundaries={positions_checked}",layout.page_count());
        assert!(lines_checked>30&&positions_checked>300);
    }

    #[test]
    fn russian_latin_and_styled_runs_match_the_canvas_at_both_zooms() {
        let m = measurer();
        for font_family in ["Arial", "DejaVu Sans", "Courier New", "Missing family for fallback test"] {
            for (bold, italic) in [(false, false), (true, true)] {
                let style = CharStyle { bold, italic, font_family: Some(font_family.into()), ..Default::default() };
                for text in ["iiii WWWW", "AV To ffi", "мир Привет ШШШ"] {
                    let advance = m.text_advances(text, &style);
                    assert_eq!(advance.len(), text.chars().count());
                    assert!(m.text_width(text, &style) > 1.0);
                    for s in [0.9, 1.35] {
                        assert_close(advance.iter().sum::<f32>() * s, canvas_width(text, &style, s), text);
                    }
                }
            }
        }
    }

    #[test]
    fn typing_and_click_follow_the_same_styled_run_boundaries() {
        let mut editor = Editor::new(Document::from_html("<p></p>"));
        let m = measurer();
        let config = LayoutConfig::default();
        for input in ["М", "и", "нимум ", "iii ", "AV To ШШШ"] {
            editor.insert_text(input);
            let doc = editor.document();
            let layout = DocumentLayout::compute(doc, config, &m);
            let cursor = editor.cursor();
            let origin = layout.caret(doc, &m, Position { block: cursor.block, offset: 0 }).unwrap();
            let caret = layout.caret(doc, &m, cursor).unwrap();
            assert!(caret.x > origin.x);
            assert_eq!(layout.position_at(doc, &m, caret.page, caret.x, caret.y + 1.0), Some(cursor));
        }

        let doc = Document::from_html("<p>мир <b>ШШШ</b> AV To</p>");
        let layout = DocumentLayout::compute(&doc, config, &m);
        let x = |offset| layout.caret(&doc, &m, Position { block: 0, offset }).unwrap().x;
        let regular = CharStyle::default();
        let emphasis = CharStyle { bold: true, ..regular.clone() };
        assert_close(x(4) - x(0), canvas_width("мир ", &regular, 1.0), "first run");
        assert_close(x(7) - x(4), canvas_width("ШШШ", &emphasis, 1.0), "bold run");
        assert_close(x(13) - x(7), canvas_width(" AV To", &regular, 1.0), "last run");
    }
    #[test]
    fn exact_lru_keeps_hot_tokens_across_unique_stream_and_distinguishes_all_key_fields() {
        let mut cache = RunCache::with_limits(3, 4096);
        let font = Font::DEFAULT;
        let size = 14.0_f32.to_bits();
        let make = |v| RunMetrics { width: v, advances: vec![v],..Default::default() };
        cache.insert(font,size,"hot",make(1.));
        for n in 0..200 {
            assert_eq!(cache.get(font,size,"hot").unwrap().width,1.);
            cache.insert(font,size,&format!("unique{n}"),make(n as f32));
            assert!(cache.runs.len()<=3);
            assert!(cache.payload_bytes<=4096);
        }
        assert!(cache.get(font,size,"unique0").is_none());
        assert_eq!(cache.get(font,size,"hot").unwrap().advances,vec![1.]);
        assert!(cache.get(font,15.0_f32.to_bits(),"hot").is_none());
        let bold=Font { weight: iced::font::Weight::Bold, ..font };
        cache.insert(bold,size,"hot",make(7.));
        assert_eq!(cache.get(bold,size,"hot").unwrap().width,7.);
        assert_eq!(cache.get(font,size,"hot").unwrap().width,1.);
        assert!(cache.get(font,size,"HOT").is_none());
    }

    #[test]
    fn cache_bounds_charge_reserved_advance_capacity_and_reject_oversized_runs() {
        let mut cache = RunCache::with_limits(500, 8192);
        let font=Font::DEFAULT;
        let size=12.0_f32.to_bits();
        for n in 0..300 {
            let text=format!("{n:04}{}", "x".repeat(900));
            let mut advances=Vec::with_capacity(700);
            advances.push(n as f32);
            cache.insert(font,size,&text,RunMetrics{width:n as f32,advances,..Default::default()});
            assert!(cache.payload_bytes<=8192);
            assert!(cache.runs.len()<=2);
            assert_eq!(cache.payload_bytes,cache.runs.iter().map(|(k,v)|RunCache::payload_charge(&k.text,v)).sum::<usize>());
        }
        let before=cache.runs.len();
        cache.insert(font,size,&"x".repeat(1025),RunMetrics::default());
        let huge=RunMetrics {width:1.,advances:Vec::with_capacity(10000),..Default::default()};
        cache.insert(font,size,"short",huge);
        assert_eq!(cache.runs.len(),before);
        assert!(cache.get(font,size,"short").is_none());
        assert!(CACHE_OVERHEAD_RESERVE+MAX_PAYLOAD_BYTES<=MAX_CACHE_BYTES);
        assert!(std::mem::size_of::<RunKey>()+std::mem::size_of::<RunMetrics>()+2*std::mem::size_of::<usize>()+64<=NODE_RESERVE);
    }

    #[test]
    fn cache_production_budget_holds_under_repeated_high_cardinality_eviction() {
        let mut cache=RunCache::new();
        let font=Font::DEFAULT;
        let size=12.0_f32.to_bits();
        for n in 0..100_000 {
            let key=format!("unique-{n:06}");
            cache.insert(font,size,&key,RunMetrics {width:n as f32,advances:vec![0.;16],..Default::default()});
            assert!(cache.runs.len()<=MAX_CACHED_RUNS);
            assert!(cache.payload_bytes+CACHE_OVERHEAD_RESERVE<=MAX_CACHE_BYTES);
            // The reserved table includes both old and new tables while growing.
            assert!(cache.runs.capacity()<=MAX_CACHED_RUNS*4);
        }
        assert_eq!(cache.get(font,size,"unique-099999").unwrap().width,99999.);
        assert!(cache.get(font,size,"unique-000000").is_none());
    }

    #[test]
    fn cached_iced_width_and_every_advance_match_direct_measurement_bits() {
        let m=measurer();
        for family in ["Arial","Courier New","DejaVu Sans","Missing family for fallback test"] {
            for (bold,italic) in [(false,false),(true,false),(false,true),(true,true)] {
                for size in [9.,12.,19.5] {
                    let style=CharStyle {font_family:Some(family.into()),bold,italic,font_size_pt:Some(size),..Default::default()};
                    for text in ["","\u{00a0}", "туман Ёжик — мир! ", "AV To ffi", "e\u{301}", "日本語 العربية", "👩‍💻", "a\t b"] {
                        let direct=if text.is_empty(){RunMetrics::default()}else{measure_run(text,super::super::doc_font(&style),doc_size(&style))};
                        for _ in 0..2 {
                            assert_eq!(m.text_width(text,&style).to_bits(),direct.width.to_bits(),"{family} {text:?}");
                            let actual=m.text_advances(text,&style);
                            assert_eq!(actual.iter().map(|v|v.to_bits()).collect::<Vec<_>>(),direct.advances.iter().map(|v|v.to_bits()).collect::<Vec<_>>());
                        }
                    }
                }
            }
        }
        let style=CharStyle::default();
        let long="Ж ".repeat(600);
        let direct=measure_run(&long,super::super::doc_font(&style),doc_size(&style));
        assert_eq!(m.text_width(&long,&style).to_bits(),direct.width.to_bits());
        assert_eq!(m.text_advances(&long,&style).iter().map(|v|v.to_bits()).collect::<Vec<_>>(),direct.advances.iter().map(|v|v.to_bits()).collect::<Vec<_>>());
    }

    #[test]
    fn mixed_layout_and_visual_caret_are_exact_against_uncached_iced_reference() {
        struct Direct(FontMeasurer);
        impl TextMeasurer for Direct {
            fn text_width(&self,text:&str,style:&CharStyle)->f32 {
                if text.is_empty(){0.}else{measure_run(text,super::super::doc_font(style),doc_size(style)).width}
            }
            fn text_advances(&self,text:&str,style:&CharStyle)->Vec<f32> {
                if text.is_empty(){Vec::new()}else{measure_run(text,super::super::doc_font(style),doc_size(style)).advances}
            }
            fn line_height(&self,style:&CharStyle)->f32 {self.0.line_height(style)}
        }
        let direct=Direct(FontMeasurer::new(Arc::new(FontSet::load())));
        let m=measurer();
        let doc=Document::from_html(&format!(
            "<h1>Глава</h1><p>{} <b>ШШШ</b> <i>AV To</i> <a href=\"https://example.com\">ссылка</a></p><ol><li>Первый</li><li>Второй</li></ol><table><tr><td>мир Привет</td><td>AV To</td></tr></table><p>日本語 العربية é — 👩‍💻</p>", "Ж мир ".repeat(70)));
        let config=LayoutConfig::default();
        let cached=DocumentLayout::compute(&doc,config,&m);
        let reference=DocumentLayout::compute(&doc,config,&direct);
        assert_eq!(cached,reference);
        let mut editor=Editor::new(doc.clone());
        for pos in [Position{block:1,offset:0},Position{block:1,offset:5},Position{block:1,offset:120}] {
            editor.set_cursor(pos,false);
            let visual=editor.visual_cursor();
            assert_eq!(cached.visual_caret(&doc,&m,visual),reference.visual_caret(&doc,&direct,visual));
            let rect=cached.visual_caret(&doc,&m,visual).unwrap();
            assert_eq!(cached.visual_position_at(&doc,&m,rect.page,rect.x,rect.y+1.),reference.visual_position_at(&doc,&direct,rect.page,rect.x,rect.y+1.));
        }
        let table=doc.blocks.iter().position(|b|matches!(b,writer_world_core::document::Block::Table(_))).unwrap();
        editor.enter_cell(writer_world_core::editor::CellPos{block:table,row:0,col:1,offset:2});
        let cell=editor.visual_cell().unwrap();
        assert_eq!(cached.visual_cell_caret(&doc,&m,cell),reference.visual_cell_caret(&doc,&direct,cell));
    }

}
