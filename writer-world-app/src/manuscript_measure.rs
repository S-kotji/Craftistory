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

pub const DOC_SHAPING: Shaping = Shaping::Basic;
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
}

fn measure_run(text: &str, font: Font, size: f32) -> RunMetrics {
    let paragraph = Paragraph::with_text(Text {
        content: text,
        bounds: Size::INFINITY,
        size: Pixels(size),
        line_height: LineHeight::Relative(1.2),
        font,
        horizontal_alignment: alignment::Horizontal::Left,
        vertical_alignment: alignment::Vertical::Top,
        shaping: DOC_SHAPING,
        wrapping: Wrapping::None,
    });
    let count = text.chars().count();
    let width = paragraph.min_width();
    if let Some(run) = paragraph.buffer().layout_runs().next() {
        // With Basic shaping an ordinary LTR run has a glyph per scalar, in order.
        if run.glyphs.len() == count && run.glyphs.iter().all(|glyph| !glyph.level.is_rtl()) {
            return RunMetrics { width, advances: run.glyphs.iter().map(|glyph| glyph.w).collect() };
        }
    }
    // Complex/RTL text has no reliable scalar-to-glyph map under Basic shaping.
    // Keep logical edit order; where possible retain each character's own advance.
    let advances = if count > 1 {
        let mut raw = text.chars().map(|ch| measure_run(ch.encode_utf8(&mut [0; 4]), font, size).width)
            .collect::<Vec<_>>();
        let total: f32 = raw.iter().sum();
        if total > 0.0 {
            raw.iter_mut().for_each(|advance| *advance *= width / total);
        }
        raw
    } else {
        vec![width; count]
    };
    RunMetrics { width, advances }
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
        let mut font_system = font_system().write().unwrap();
        let mut canvas_cache = cache::Cache::new();
        canvas_cache.allocate(font_system.raw(), cache::Key {
            content: text,
            size,
            line_height: size * 1.2,
            font: super::super::doc_font(style),
            bounds: Size::INFINITY,
            shaping: DOC_SHAPING,
        }).1.min_bounds.width
    }

    fn assert_close(a: f32, b: f32, label: &str) {
        assert!((a - b).abs() < 0.1, "{label}: {a} versus {b}");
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
        let make = |v| RunMetrics { width: v, advances: vec![v] };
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
            cache.insert(font,size,&text,RunMetrics{width:n as f32,advances});
            assert!(cache.payload_bytes<=8192);
            assert!(cache.runs.len()<=2);
            assert_eq!(cache.payload_bytes,cache.runs.iter().map(|(k,v)|RunCache::payload_charge(&k.text,v)).sum::<usize>());
        }
        let before=cache.runs.len();
        cache.insert(font,size,&"x".repeat(1025),RunMetrics::default());
        let huge=RunMetrics {width:1.,advances:Vec::with_capacity(10000)};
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
            cache.insert(font,size,&key,RunMetrics {width:n as f32,advances:vec![0.;16]});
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
