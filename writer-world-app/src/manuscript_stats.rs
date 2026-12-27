//! Exact manuscript statistics without building a flattened copy of the document.
//! The footer may be constructed repeatedly during pointer motion and repaint.
//! One revision is counted once; after edits unchanged inline text is looked up
//! by exact text in a bounded cache, not scanned as Unicode scalars again.
use hashlink::LinkedHashMap;
use std::cell::RefCell;
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};
use writer_world_core::{document::{Block, Inline}, editor::Editor};

const MAX_RUNS: usize = 16_384;
const MAX_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Counts {
    pub(super) words: usize,
    pub(super) chars: usize,
    pub(super) punctuation: usize,
    starts_word: bool,
    ends_word: bool,
}

impl Counts {
    fn whitespace() -> Self {
        Self { chars: 1, ..Self::default() }
    }

    /// Concatenation is exact even across runs split only by character style,
    /// nested table cells, and inline line breaks.
    fn append(&mut self, rhs: Self) {
        if rhs.chars == 0 { return; }
        if self.chars == 0 { *self = rhs; return; }
        self.words += rhs.words;
        if self.ends_word && rhs.starts_word { self.words -= 1; }
        self.chars += rhs.chars;
        self.punctuation += rhs.punctuation;
        self.ends_word = rhs.ends_word;
    }

    #[inline]
    fn is_punctuation(ch: char) -> bool {
        // ASCII and Russian letters are the most common script in this editor.
        // Use the full Unicode table for every other non-whitespace scalar.
        if ch.is_ascii() {
            return matches!(ch, '!'..='#' | '%'..='*' | ','..='/' | ':' | ';' | '?'..='@' | '['..=']' | '_' | '{' | '}');
        }
        if ('А'..='я').contains(&ch) || matches!(ch, 'Ё' | 'ё') || ch.is_whitespace() {
            return false;
        }
        ch.general_category_group() == GeneralCategoryGroup::Punctuation
    }

    fn text(text: &str) -> Self {
        let mut c = Self::default();
        for ch in text.chars() {
            let word = !ch.is_whitespace();
            if c.chars == 0 { c.starts_word = word; }
            if word && !c.ends_word { c.words += 1; }
            c.ends_word = word;
            c.chars += 1;
            // Punctuation follows the Unicode P* categories, not
            // is_ascii_punctuation (which also includes math/currency symbols).
            if Self::is_punctuation(ch) {
                c.punctuation += 1;
            }
        }
        c
    }
}

#[derive(Default)]
struct StatsCache {
    key: Option<(u64, u64)>,
    result: Counts,
    runs: LinkedHashMap<String, Counts>,
    payload_bytes: usize,
    #[cfg(test)] documents_scanned: usize,
    #[cfg(test)] runs_scanned: usize,
}

impl StatsCache {
    fn charge(text: &str) -> usize { text.len().saturating_add(128) }

    fn get(&mut self, editor: &Editor) -> Counts {
        let key = (editor.document_instance(), editor.document_revision());
        if self.key == Some(key) { return self.result; }
        if self.key.is_some_and(|prev| prev.0 != key.0) {
            self.runs.clear();
            self.payload_bytes = 0;
        }
        #[cfg(test)] { self.documents_scanned += 1; }
        self.result = self.blocks(&editor.document().blocks);
        self.key = Some(key);
        self.result
    }

    fn run(&mut self, text: &str) -> Counts {
        if text.is_empty() { return Counts::default(); }
        if let Some(cached) = self.runs.to_back(text) { return *cached; }
        #[cfg(test)] { self.runs_scanned += 1; }
        let c = Counts::text(text);
        let charge = Self::charge(text);
        if charge <= MAX_PAYLOAD_BYTES {
            while self.runs.len() >= MAX_RUNS || self.payload_bytes > MAX_PAYLOAD_BYTES - charge {
                let Some((old, _)) = self.runs.pop_front() else { break; };
                self.payload_bytes -= Self::charge(&old);
            }
            self.runs.insert(text.to_owned(), c);
            self.payload_bytes += charge;
        }
        c
    }

    /// Match Document::plain_text's exact separators: paragraphs, manual
    /// breaks and table rows are separated by '\n', cells by '\t'.
    /// Images do not contribute to manuscript text.
    fn blocks(&mut self, blocks: &[Block]) -> Counts {
        let mut result = Counts::default();
        let mut first_line = true;
        let mut join_line = |line: Counts| {
            if !first_line { result.append(Counts::whitespace()); }
            result.append(line);
            first_line = false;
        };
        for block in blocks {
            match block {
                Block::Paragraph(p) => {
                    let mut line = Counts::default();
                    for inline in &p.inlines {
                        match inline {
                            Inline::Text { text, .. } => line.append(self.run(text)),
                            Inline::LineBreak => line.append(Counts::whitespace()),
                            Inline::Image { .. } => {}
                        }
                    }
                    join_line(line);
                }
                Block::PageBreak => join_line(Counts::default()),
                Block::Table(table) => {
                    for row in &table.rows {
                        let mut line = Counts::default();
                        for (i, cell) in row.iter().enumerate() {
                            if i > 0 { line.append(Counts::whitespace()); }
                            line.append(self.blocks(&cell.blocks));
                        }
                        join_line(line);
                    }
                }
            }
        }
        result
    }
}

// App's widget view runs on one UI thread. Each cache entry is keyed by the
// editor's globally unique document instance/revision; independent threads
// and editor instances cannot observe stale results.
thread_local! {
    static CACHE: RefCell<StatsCache> = RefCell::new(StatsCache::default());
}
pub(super) fn counts(editor: &Editor) -> Counts {
    CACHE.with(|cache| cache.borrow_mut().get(editor))
}

#[cfg(test)]
mod tests {
    use super::*;
    use writer_world_core::document::{
        Cell, CharStyle, Document, Paragraph, Table,
    };
    use writer_world_core::editor::Position;

    fn paragraph(text: &str) -> Block {
        let mut p = Paragraph::with_defaults();
        p.inlines.push(Inline::Text { text: text.into(), style: CharStyle::default() });
        Block::Paragraph(p)
    }

    #[test]
    fn exact_statistics_across_runs_tables_breaks_images_and_unicode_punctuation() {
        let mut p = Paragraph::with_defaults();
        p.inlines = vec![
            Inline::Text { text: "При".into(), style: CharStyle::default() },
            Inline::Text { text: "вет, «мир»!".into(), style: CharStyle { bold: true, ..CharStyle::default() } },
            Inline::Image { src: "ignore.png".into(), width: None, height: None },
            Inline::LineBreak,
            Inline::Text { text: "— … $ + 🙂 — ¿ 文。".into(), style: CharStyle::default() },
        ];
        let nested = Block::Table(Table { rows: vec![vec![
            Cell { blocks: vec![paragraph("nested: yes!")], ..Cell::default() },
        ]], ..Table::default() });
        let table = Block::Table(Table { rows: vec![
            vec![Cell { blocks: vec![paragraph("One;"), nested], ..Cell::default() }, Cell::default()],
            vec![Cell { blocks: vec![paragraph("second?")], ..Cell::default() }],
        ], ..Table::default() });
        let editor = Editor::new(Document { blocks: vec![Block::Paragraph(p), Block::PageBreak, table, paragraph("")], ..Document::default() });
        let c = counts(&editor);
        let plain = editor.document().plain_text();
        assert_eq!(c.words, editor.document().word_count());
        assert_eq!(c.chars, editor.document().char_count());
        assert_eq!(c.punctuation, plain.chars().filter(|ch| ch.general_category_group() == GeneralCategoryGroup::Punctuation).count());
        assert_eq!(Counts::text("$+«»—…!?。🙂").punctuation, 7);
        for ch in ('\0'..='\u{7f}').chain('А'..='я').chain(['Ё','ё']) {
            assert_eq!(Counts::is_punctuation(ch), ch.general_category_group()==GeneralCategoryGroup::Punctuation, "U+{:04X}", ch as u32);
        }
    }

    #[test]
    fn unchanged_revision_is_constant_work_and_edit_reuses_unchanged_runs() {
        let mut editor = Editor::new(Document { blocks: (0..4096).map(|i|
            paragraph(&format!("{i}: {}", "Проверка текста, «слово»! ".repeat(20)))
        ).collect(), ..Document::default() });
        let mut cache = StatsCache::default();
        let initial = cache.get(&editor);
        assert!(initial.chars > 2_000_000);
        assert_eq!(cache.documents_scanned, 1);
        assert_eq!(cache.runs_scanned, 4096);
        for _ in 0..10 { assert_eq!(cache.get(&editor), initial); }
        editor.set_cursor(Position { block: 5, offset: 1 }, false);
        assert_eq!(cache.get(&editor), initial);
        assert_eq!(cache.documents_scanned, 1);
        editor.insert_text("!");
        let changed = cache.get(&editor);
        assert_eq!(changed.chars, initial.chars + 1);
        assert_eq!(changed.punctuation, initial.punctuation + 1);
        assert_eq!(changed.words, initial.words);
        assert_eq!(cache.documents_scanned, 2);
        // Unchanged paragraphs remain exact cache hits in a 2M-character text.
        assert!(cache.runs_scanned <= 4099, "scanned {} runs", cache.runs_scanned);
        assert!(cache.payload_bytes <= MAX_PAYLOAD_BYTES && cache.runs.len() <= MAX_RUNS);
        let other = Editor::new(Document { blocks: vec![paragraph("Другой текст.")], ..Document::default() });
        assert_eq!(cache.get(&other).words, 2);
        assert_eq!(cache.get(&editor), changed);
    }
}
