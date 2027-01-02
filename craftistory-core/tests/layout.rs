use craftistory_core::document::*;
use craftistory_core::editor::Position;
use craftistory_core::layout::*;

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn pos(block: usize, offset: usize) -> Position {
    Position { block, offset }
}

fn layout(doc: &Document) -> DocumentLayout {
    DocumentLayout::compute(doc, LayoutConfig::default(), &FixedMeasurer::default())
}

fn lines_of(layout: &DocumentLayout, page: usize, block: usize) -> Vec<LineLayout> {
    layout.pages[page]
        .items
        .iter()
        .filter_map(|item| match item {
            PlacedItem::Lines { block: b, lines } if *b == block => Some(lines.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

fn thirty_words() -> Document {
    let words = vec!["слово"; 30].join(" ");
    Document::from_html(&format!("<p>{words}</p>"))
}

#[test]
fn a_short_paragraph_sits_in_the_page_margins() {
    let doc = Document::from_html("<p>Привет</p>");
    let l = layout(&doc);
    assert_eq!(l.page_count(), 1);
    let lines = lines_of(&l, 0, 0);
    assert_eq!(lines.len(), 1);
    assert!(close(lines[0].x, 96.0));
    assert!(close(lines[0].y, 96.0));
    assert!(close(lines[0].width, 48.0));
    assert!(close(lines[0].height, 19.2));
    assert!(lines[0].last_in_paragraph);
}

#[test]
fn long_text_wraps_on_word_boundaries() {
    let l = layout(&thirty_words());
    let lines = lines_of(&l, 0, 0);
    let ranges: Vec<(usize, usize)> = lines.iter().map(|line| (line.start, line.end)).collect();
    assert_eq!(ranges, vec![(0, 72), (72, 144), (144, 179)]);
    assert!(close(lines[1].y, 96.0 + 19.2));
}

#[test]
fn a_word_longer_than_the_line_is_split() {
    let doc = Document::from_html(&format!("<p>{}</p>", "a".repeat(100)));
    let lines = lines_of(&layout(&doc), 0, 0);
    let ranges: Vec<(usize, usize)> = lines.iter().map(|line| (line.start, line.end)).collect();
    assert_eq!(ranges, vec![(0, 75), (75, 100)]);
}

#[test]
fn content_flows_onto_new_pages() {
    let html: String = (0..100).map(|_| "<p>Строка</p>").collect();
    let l = layout(&Document::from_html(&html));
    assert_eq!(l.page_count(), 3);
    assert_eq!(l.pages[0].items.len(), 48);
    assert_eq!(l.pages[1].items.len(), 48);
    assert_eq!(l.pages[2].items.len(), 4);
    let first_on_second = lines_of(&l, 1, 48);
    assert!(close(first_on_second[0].y, 96.0));
}

#[test]
fn manual_page_breaks_start_new_pages() {
    let marker = Document::from_html("<p>Раз</p><div data-ww-manual-page-break=\"1\"></div><p>Два</p>");
    let l = layout(&marker);
    assert_eq!(l.page_count(), 2);
    assert_eq!(lines_of(&l, 1, 2).len(), 1);

    let mut flagged = Document::from_html("<p>Раз</p><p>Два</p>");
    if let Block::Paragraph(p) = &mut flagged.blocks[1] {
        p.style.page_break_before = true;
    }
    assert_eq!(layout(&flagged).page_count(), 2);

    // Разрыв на пустой первой странице ничего не добавляет.
    let leading = Document::from_html("<div data-ww-manual-page-break=\"1\"></div><p>Раз</p>");
    assert_eq!(layout(&leading).page_count(), 1);
}

#[test]
fn paragraph_margins_collapse_to_the_larger_one() {
    let mut doc = Document::from_html("<p>Раз</p><p>Два</p>");
    for block in doc.blocks.iter_mut() {
        if let Block::Paragraph(p) = block {
            p.style.margin_top = Some(4.0);
            p.style.margin_bottom = Some(10.0);
        }
    }
    let l = layout(&doc);
    let first = lines_of(&l, 0, 0);
    let second = lines_of(&l, 0, 1);
    assert!(close(first[0].y, 96.0 + 4.0));
    assert!(close(second[0].y, first[0].y + 19.2 + 10.0));
}

#[test]
fn alignment_and_list_gutter_move_text_but_legacy_first_line_indent_does_not() {
    let mut doc = Document::from_html("<p>abcd</p><p>abcd</p><ul><li>abcd</li></ul>");
    if let Block::Paragraph(p) = &mut doc.blocks[0] {
        p.style.align = Some(Align::Right);
    }
    if let Block::Paragraph(p) = &mut doc.blocks[1] {
        p.style.text_indent = Some(24.0);
    }
    let l = layout(&doc);
    assert!(close(lines_of(&l, 0, 0)[0].x, 96.0 + 602.0 - 32.0));
    // Красная строка отключена в отображении редактора, но исходное поле остаётся в документе.
    assert!(close(lines_of(&l, 0, 1)[0].x, 96.0));
    assert!(matches!(&doc.blocks[1], Block::Paragraph(p) if p.style.text_indent == Some(24.0)));
    let item = &lines_of(&l, 0, 2)[0];
    assert!(close(item.x, 96.0 + 24.0));
    assert_eq!(item.marker.as_deref(), Some("•"));
}

#[test]
fn legacy_indent_zero_and_absent_indent_share_wrapping_caret_and_hit_testing() {
    let words = vec!["слово"; 30].join(" ");
    let doc = Document::from_html(&format!(
        "<p style=\"text-indent:24px\">{words}</p><p style=\"text-indent:0px\">{words}</p><p>{words}</p><p style=\"margin-left:24px\">abcd</p>"
    ));
    let l = layout(&doc);
    let m = FixedMeasurer::default();
    let expected_ranges = vec![(0, 72), (72, 144), (144, 179)];
    for index in 0..3 {
        let lines = lines_of(&l, 0, index);
        assert_eq!(lines.iter().map(|line| (line.start, line.end)).collect::<Vec<_>>(), expected_ranges);
        for line in &lines {
            assert!(close(line.x, 96.0));
            // Canvas starts text at line.x. Caret and click positions must agree on every wrapped line.
            let start = pos(index, line.start);
            let caret = l.caret(&doc, &m, start).unwrap();
            assert!(close(caret.x, line.x));
            assert!(close(caret.y, line.y));
            assert_eq!(l.position_at(&doc, &m, 0, caret.x + 1.0, caret.y + 1.0), Some(start));
            let next = pos(index, line.start + 1);
            let caret = l.caret(&doc, &m, next).unwrap();
            assert!(close(caret.x, line.x + 8.0));
            assert_eq!(l.position_at(&doc, &m, 0, caret.x, caret.y + 1.0), Some(next));
        }
    }
    // Поля абзаца остаются рабочими и не являются красной строкой.
    assert!(close(lines_of(&l, 0, 3)[0].x, 120.0));
}

#[test]
fn images_set_the_line_height() {
    let doc = Document::from_html("<p><img src=\"a.png\" width=\"100\" height=\"50\" /></p>");
    let lines = lines_of(&layout(&doc), 0, 0);
    assert!(close(lines[0].height, 50.0));
    assert!(close(lines[0].width, 100.0));
}

#[test]
fn list_markers_count_per_level() {
    let doc = Document::from_html("<ol><li>a</li><li>b</li><ul><li>c</li></ul><li>d</li></ol>");
    let markers: Vec<Option<String>> = (0..doc.blocks.len()).map(|i| list_marker(&doc.blocks, i)).collect();
    let expected: Vec<Option<String>> = ["1.", "2.", "•", "3."].iter().map(|s| Some(s.to_string())).collect();
    assert_eq!(markers, expected);

    let roman = Document::from_html("<ol type=\"I\"><li>a</li><li>b</li><li>c</li><li>d</li></ol>");
    assert_eq!(list_marker(&roman.blocks, 3).as_deref(), Some("IV."));
    let alpha = Document::from_html("<ol type=\"a\"><li>a</li><li>b</li></ol>");
    assert_eq!(list_marker(&alpha.blocks, 1).as_deref(), Some("b."));
}

#[test]
fn tables_are_laid_out_in_equal_columns() {
    let doc = Document::from_html(
        "<table><tr><td><p>A</p></td><td><p>B</p></td></tr><tr><td><p>C</p></td><td><p>D</p></td></tr></table>",
    );
    let l = layout(&doc);
    match &l.pages[0].items[0] {
        PlacedItem::Table { block, y, rows, width, .. } => {
            assert_eq!(*block, 0);
            assert!(close(*y, 96.0 + 10.0));
            assert!(close(*width, 602.0));
            assert_eq!(rows.len(), 2);
            assert!(close(rows[0].cells[1].x, 96.0 + 301.0));
            assert!(close(rows[0].height, 19.2 + 8.0));
            assert!(close(rows[1].y, rows[0].y + rows[0].height));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn caret_and_hit_testing_agree() {
    let doc = Document::from_html("<p>abcdef</p>");
    let l = layout(&doc);
    let m = FixedMeasurer::default();
    let caret = l.caret(&doc, &m, pos(0, 3)).unwrap();
    assert_eq!(caret.page, 0);
    assert!(close(caret.x, 120.0));
    assert!(close(caret.y, 96.0));
    assert!(close(caret.height, 19.2));

    assert_eq!(l.position_at(&doc, &m, 0, 121.0, 100.0), Some(pos(0, 3)));
    assert_eq!(l.position_at(&doc, &m, 0, 125.0, 100.0), Some(pos(0, 4)));
    assert_eq!(l.position_at(&doc, &m, 0, 700.0, 100.0), Some(pos(0, 6)));
    assert_eq!(l.position_at(&doc, &m, 0, 50.0, 10.0), Some(pos(0, 0)));
}

#[test]
fn caret_on_a_wrapped_paragraph_moves_to_the_next_line() {
    let doc = thirty_words();
    let l = layout(&doc);
    let m = FixedMeasurer::default();
    let end_of_first = l.caret(&doc, &m, pos(0, 71)).unwrap();
    assert!(close(end_of_first.x, 96.0 + 71.0 * 8.0));
    assert!(close(end_of_first.y, 96.0));
    let start_of_second = l.caret(&doc, &m, pos(0, 72)).unwrap();
    assert!(close(start_of_second.x, 96.0));
    assert!(close(start_of_second.y, 96.0 + 19.2));
    // Щелчок правее конца первой строки не переносит курсор на вторую.
    assert_eq!(l.position_at(&doc, &m, 0, 790.0, 100.0), Some(pos(0, 71)));
}

#[test]
fn line_bounds_cover_the_visual_line() {
    let doc = thirty_words();
    let l = layout(&doc);
    assert_eq!(l.line_bounds(pos(0, 80)), Some((pos(0, 72), pos(0, 143))));
    assert_eq!(l.line_bounds(pos(0, 160)), Some((pos(0, 144), pos(0, 179))));
}

#[test]
fn vertical_movement_keeps_the_horizontal_goal() {
    let doc = Document::from_html("<p>abc</p><p>defgh</p>");
    let l = layout(&doc);
    let m = FixedMeasurer::default();
    let (down, goal) = l.vertical_move(&doc, &m, pos(0, 2), 1, None).unwrap();
    assert_eq!(down, pos(1, 2));
    assert!(close(goal, 112.0));
    let (up, _) = l.vertical_move(&doc, &m, pos(1, 4), -1, None).unwrap();
    assert_eq!(up, pos(0, 3));
    assert!(l.vertical_move(&doc, &m, pos(0, 1), -1, None).is_none());
    assert!(l.vertical_move(&doc, &m, pos(1, 1), 1, None).is_none());
}

#[test]
fn bigger_fonts_make_taller_lines() {
    let mut doc = Document::from_html("<p>abc</p>");
    if let Block::Paragraph(p) = &mut doc.blocks[0] {
        if let Inline::Text { style, .. } = &mut p.inlines[0] {
            style.font_size_pt = Some(24.0);
        }
    }
    let lines = lines_of(&layout(&doc), 0, 0);
    assert!(close(lines[0].height, 24.0 * 4.0 / 3.0 * 1.2));
}

#[test]
fn table_layout_keeps_source_row_and_cell_indices() {
    let doc = Document::from_html(
        "<table><tr><th><p>H1</p></th><td><p>A</p></td></tr><tr><td><p>B</p></td><td><p>C</p></td></tr></table>",
    );
    let l = layout(&doc);
    let PlacedItem::Table { rows, .. } = &l.pages[0].items[0] else {
        panic!("expected a table layout");
    };
    assert_eq!(rows[0].source_row, 0);
    assert_eq!(rows[1].source_row, 1);
    assert_eq!(rows[0].cells[0].source_cell, 0);
    assert_eq!(rows[0].cells[1].source_cell, 1);
    assert_eq!(rows[1].cells[1].source_cell, 1);
}

#[test]
fn table_source_row_indices_survive_page_breaks() {
    let rows = (0..50)
        .map(|index| format!("<tr><td><p>Строка {index}</p></td><td><p>Значение {index}</p></td></tr>"))
        .collect::<String>();
    let doc = Document::from_html(&format!("<table>{rows}</table>"));
    let l = layout(&doc);
    assert!(l.page_count() > 1, "test table should span multiple pages");

    let source_rows: Vec<usize> = l
        .pages
        .iter()
        .flat_map(|page| page.items.iter())
        .filter_map(|item| match item {
            PlacedItem::Table { rows, .. } => Some(rows.iter().map(|row| row.source_row).collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(source_rows, (0..50).collect::<Vec<_>>());
}


#[test]
fn line_segments_keep_images_between_text_runs() {
    let document = Document::from_html(
        r#"<p>До<img src="assets/figure.png" width="120" height="80" />после</p>"#,
    );
    let Block::Paragraph(paragraph) = &document.blocks[0] else {
        panic!("expected paragraph");
    };
    let segments = line_segments(paragraph, 0, 8);
    assert_eq!(segments.len(), 3);
    assert!(matches!(&segments[0], LineSegment::Text { text, .. } if text == "До"));
    match &segments[1] {
        LineSegment::Image { src, width, height } => {
            assert_eq!(src, "assets/figure.png");
            assert_eq!(*width, Some(120.0));
            assert_eq!(*height, Some(80.0));
        }
        other => panic!("expected image segment, got {other:?}"),
    }
    assert!(matches!(&segments[2], LineSegment::Text { text, .. } if text == "после"));
}

#[test]
fn style_and_link_boundaries_are_not_word_breaks() {
    let m=FixedMeasurer::default();
    let cases=[
        ("xxxx word. tail", "xxxx <a href=\"https://example.invalid/word\">word</a>. tail",72.),
        ("xxxx word. tail", "xxxx <b>wo</b><i>rd</i>. tail",72.),
        ("дом карта, потом", "дом <a href=\"https://example.invalid/map\">карта</a>, потом",72.),
        ("甲乙丙丁 日本。 末尾", "甲乙丙丁 <b>日本</b>。 末尾",56.),
    ];
    for (plain,rich,width) in cases {
        let plain=Document::from_html(&format!("<p>{plain}</p>"));
        let rich=Document::from_html(&format!("<p>{rich}</p>"));
        assert_eq!(rich.plain_text(),plain.plain_text());
        let original=rich.to_html();
        let config=LayoutConfig{page_width:width+40.,margin:20.,..Default::default()};
        let expected=lines_of(&DocumentLayout::compute(&plain,config,&m),0,0);
        let actual=lines_of(&DocumentLayout::compute(&rich,config,&m),0,0);
        let range=|lines:&[LineLayout]|lines.iter().map(|l|(l.start,l.end)).collect::<Vec<_>>();
        let chars=rich.plain_text().chars().collect::<Vec<_>>();
        let content=|lines:&[LineLayout]|lines.iter().map(|l|chars[l.start..l.end].iter().collect::<String>()).collect::<Vec<_>>();
        eprintln!("style wrap {original}: plain={:?}, rich={:?}",content(&expected),content(&actual));
        assert_eq!(range(&actual),range(&expected),"style/link fragments must not make new word break opportunities");
        assert_eq!(rich.to_html(),original);
    }
}

#[test]
fn mixed_long_words_keep_graphemes_whitespace_and_link_styles() {
    let m=FixedMeasurer::default();
    let html="<p><b>abcde</b><a href=\"https://example.invalid/long\">fghij</a><i>klmnop</i> <b> </b>next<br>last</p>";
    let doc=Document::from_html(html);let original=doc.to_html();
    let plain=doc.plain_text();let config=LayoutConfig{page_width:96.,margin:20.,..Default::default()};
    let layout=DocumentLayout::compute(&doc,config,&m);
    let lines=lines_of(&layout,0,0);
    let Block::Paragraph(para)=&doc.blocks[0]else{panic!()};
    assert_eq!(lines[0].start,0);assert_eq!(lines.last().unwrap().end,plain.chars().count());
    assert!(lines.windows(2).all(|pair|pair[0].end==pair[1].start));
    assert!(lines.iter().all(|l|l.width<=l.avail+0.01));
    let segments=lines.iter().flat_map(|l|line_segments(para,l.start,l.end)).collect::<Vec<_>>();
    let link=segments.iter().filter_map(|s|match s{LineSegment::Text{text,style} if style.link.as_deref()==Some("https://example.invalid/long")=>Some(text.as_str()),_=>None}).collect::<String>();
    assert_eq!(link,"fghij");assert_eq!(doc.to_html(),original);
    let mixed=Document::from_html("<p>aaaa<b>e</b>\u{301}bbbb</p>");
    let ls=lines_of(&DocumentLayout::compute(&mixed,LayoutConfig{page_width:80.,margin:20.,..Default::default()},&m),0,0);
    assert!(!ls.iter().any(|l|l.end==5),"emergency split must not separate combining mark across a styled run");
}
