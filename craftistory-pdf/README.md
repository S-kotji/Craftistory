# Craftistory PDF runtime — developer documentation

Reads an existing saved .cstory SQLite project (legacy .nw and .storyproj also supported) read-only, constructs the actual
PublicationSnapshot/PrintLayout, and streams one DrawPage at a time into a
searchable PDF. The database is never opened for migration or edited, and
existing destination PDFs are never overwritten. Core retains its previous
Arial service numbering defaults; this runtime takes an explicitly selected
service font independently of author fonts.

Build with Rust 1.92+ and the pinned Cargo.lock. Tested Rust 1.101.0/Linux.
```sh
cargo build --locked
craftistory-pdf project.cstory system new-document.pdf A4 "Noto Serif"
craftistory-pdf project.cstory /explicit/local/font-dir new-book.pdf A5 "Liberation Serif"
```
The CLI is a developer test runtime; the GUI uses its library through Export → Вёрстка и PDF… (WorldWriter 0.81). It is not a third portable executable.

Font resolution uses fontdb 0.18 (already present in GUI dependency tree) and
only local installed fonts or a user-selected directory. Matches exact family,
style and weight, normal stretch; no synthetic italic/bold, font downloads, or
bundled font files. For horizontal Chinese/Japanese manuscript runs only, if the
authored installed face lacks glyphs, a print-only local CJK fallback may be
selected with the exact weight/style and permitted outline embedding. No saved
author content or formatting is changed. Selection prefers the requested
serif/sans category, Japanese families for groups containing Kana and Chinese
families otherwise; this is not language detection or glyph-variant tagging.
If no matching face can be embedded (including unavailable italic), export
fails with an explicit diagnostic instead of silently degrading the style. Embedding permitted only when OS/2
permissions allow installable/preview-and-print/editable subset outlines.
The user is still responsible for font licensing. Tested OFL Noto Serif and
Liberation Serif from the local Linux font installation; Arial, Times New Roman,
Calibri and other Windows installed fonts are not tested natively.
Fonts are subset-embedded, not rasterized. PDF output is Unicode-searchable.
Rendering and print measurement use identical Rustybuzz shaping, face index,
font size and metrics; actual run width/height is checked against the core
draw command. Existing editor measurement is unchanged.

Limitations at this stage: exact supported document-model styles only. Rejects
unsupported scripts (e.g. RTL or Hangul), missing glyphs, variable font
instances, unsupported paragraph background and justified alignment, custom
table/cell styles, missing/out-of-scope hyperlinks, unsafe or unavailable
images, and GIF/WebP (no silent animation flattening). Supports local static
PNG/JPEG/BMP under the project's own asset directory (32 MiB/16 MP limits).
Actual internal chapter links and ASCII HTTP(S) links work; World object links are rejected by default. An explicit GUI opt-in, “Печатать ссылки на объекты мира как текст”, prints their visible labels without active PDF links and without changing the manuscript; no URL is opened.
No embedded source files, dynamic actions, or JavaScript. No claim of
PDF/A/PDF/UA/commercial prepress; PDF1.7 standard output. Print-specific
formatting and pagination are separate from manuscript editing.

Tested against actual synthetic SQLite fixtures, not a mock draw command:
A4 and A5 (both 3 pages), two exact styles/families in one project, embedded
CID TrueType subset and ToUnicode, internal chapter destination + external
URI, image/table, manual break and page numbers, eight invalid fixture
refusals + absent Arial on Linux, and an existing destination refusal.
Source SQLite SHA remained unchanged. Native Windows and full app package
size have not been verified. Horizontal Han/Hiragana/Katakana with Latin and
Cyrillic text is now supported; CJK line breaking uses the existing grapheme
wrap (not a full Japanese kinsoku or vertical-writing engine). Local OFL Noto
Serif CJK SC/JP TTC/CFF regular and bold were verified as actual CID Type 0C
Unicode subset fonts; no CJK files are shipped. Windows font installation and
permissions differ and have not been tested.

Dependencies: krilla 0.8.2 and pdf-writer (MIT/Apache-2.0; krilla MSRV1.92);
ttf-parser, Rustybuzz, fontdb, image, tempfile (see Cargo.lock).
Font licensing proof: local Noto Serif and Liberation Serif fonts are SIL OFL
according to installed distribution copyright documentation. No font files
are part of this source. Before publishing, verify third-party notices and
package-size delta using the exact Windows release pipeline.

## Print-layout regressions fixed after first independent QA

Publication pagination uses measured list-marker columns per contiguous group
and nesting level, separate from ordinary editor layout. Wrapped rows keep
their hanging indent; marker widths and gaps use the actual measured font and
style. The print-only vertical layout uses each line's maximum ascent and
descent so different author font families/sizes share a real text baseline.
Malformed explicit image size attributes (NaN, infinity, invalid units or
values, dimensions below one layout pixel) fail before the tolerant editor
parser could discard or clamp them. Existing ordinary editor parsing and
layout behavior remain unchanged.

## Bounded measurement cache

Each local immutable resolved face stores its own ascender/descender/line-gap
and units-per-em. Empty metrics avoid font shaping; uncached text uses the same
Rustybuzz shaping configuration, reusing the parsed face. Successful shaped
runs are kept in a bounded per-export LRU keyed by face instance, exact size
bits, and exact UTF-8 bytes: max 8,192 entries, 1,024-byte text runs, 5 MiB
charged dynamic payload (+ conservative 3 MiB bucket/node reserve).
No failed unsupported glyph/script/font checks are cached as valid data.
Set CRAFTISTORY_PDF_METRICS=1 for diagnostics (elapsed, counters, charged bytes,
no manuscript text). Before acceptance compare generated PDF bytes and
geometry against the accepted source freeze and measure identical release
profiles.

Measurement-only single release build: `cargo build --release --locked --features benchmark-reference`.
Run the exact accepted algorithm using CRAFTISTORY_PDF_REFERENCE=1 and run the
optimized path without it, both with CRAFTISTORY_PDF_METRICS=1, on identical
saved projects and font paths. Compare output SHA/bytes before accepting.
The reference code is compile-time gated and default feature set is empty;
the Craftistory product build must NOT enable benchmark-reference.

## Floating layout preview

The prepared publication owns a saved, immutable manuscript/physical layout and
the original bytes of approved project images. Per-sheet preview uses the same
DrawPage, strict resolved fonts, shaped glyph positions and actual TTF/OTF
outlines, page colors/rects/images. Only the preview is a bounded bitmap
(up to 1200x1200); the final PDF remains searchable and embedded-subset text.
Images are decoded lazily from the frozen source bytes. Export consumes the
same prepared snapshot; it never consults a newly changed project. Cancel
checks run between sheets and again before atomic non-overwrite persist.
See release QA for verification of the exact distributed build.

The developer CLI also recognizes the legacy WORLDWRITER_PDF_REFERENCE and WORLDWRITER_PDF_METRICS environment variable aliases.
