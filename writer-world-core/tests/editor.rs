use writer_world_core::document::*;
use writer_world_core::editor::{paragraph_len, Editor, Position};

fn pos(block: usize, offset: usize) -> Position {
    Position { block, offset }
}

fn editor(html: &str) -> Editor {
    Editor::new(Document::from_html(html))
}

fn text(editor: &Editor) -> String {
    editor.document().plain_text()
}

fn paragraph(editor: &Editor, index: usize) -> &Paragraph {
    match &editor.document().blocks[index] {
        Block::Paragraph(p) => p,
        other => panic!("ожидался абзац, получено {other:?}"),
    }
}

fn select(editor: &mut Editor, from: Position, to: Position) {
    editor.set_cursor(from, false);
    editor.set_cursor(to, true);
}

#[test]
fn typing_is_coalesced_into_one_undo_step() {
    let mut ed = Editor::new(Document::empty());
    ed.insert_text("При");
    ed.insert_text("вет");
    assert_eq!(text(&ed), "Привет");
    assert_eq!(ed.cursor(), pos(0, 6));
    assert!(ed.undo());
    assert_eq!(text(&ed), "");
    assert!(!ed.undo());
    assert!(ed.redo());
    assert_eq!(text(&ed), "Привет");
    assert_eq!(ed.cursor(), pos(0, 6));
}

#[test]
fn enter_splits_the_paragraph_and_backspace_merges_it_back() {
    let mut ed = editor("<p>Привет мир</p>");
    ed.set_cursor(pos(0, 7), false);
    ed.split_paragraph();
    assert_eq!(text(&ed), "Привет \nмир");
    assert_eq!(ed.cursor(), pos(1, 0));
    ed.delete_backward();
    assert_eq!(text(&ed), "Привет мир");
    assert_eq!(ed.cursor(), pos(0, 7));
    assert_eq!(ed.document().blocks.len(), 1);
}

#[test]
fn undo_reverts_a_paragraph_split() {
    let mut ed = editor("<p>Привет мир</p>");
    ed.set_cursor(pos(0, 7), false);
    ed.split_paragraph();
    assert!(ed.undo());
    assert_eq!(text(&ed), "Привет мир");
    assert_eq!(ed.cursor(), pos(0, 7));
}

#[test]
fn deleting_a_selection_across_paragraphs_merges_the_ends() {
    let mut ed = editor("<p>Один</p><p>Два</p><p>Три</p>");
    select(&mut ed, pos(0, 2), pos(2, 1));
    assert_eq!(ed.selected_text(), "ин\nДва\nТ");
    assert!(ed.delete_selection());
    assert_eq!(text(&ed), "Одри");
    assert_eq!(ed.cursor(), pos(0, 2));
    assert_eq!(ed.document().blocks.len(), 1);
}

#[test]
fn typing_replaces_the_selection() {
    let mut ed = editor("<p>Один</p><p>Два</p>");
    select(&mut ed, pos(1, 0), pos(1, 3));
    ed.insert_text("X");
    assert_eq!(text(&ed), "Один\nX");
    assert_eq!(ed.cursor(), pos(1, 1));
}

#[test]
fn pasted_text_with_newlines_makes_paragraphs() {
    let mut ed = Editor::new(Document::empty());
    ed.insert_text("а\r\nб\nв");
    assert_eq!(text(&ed), "а\nб\nв");
    assert_eq!(ed.document().blocks.len(), 3);
    assert_eq!(ed.cursor(), pos(2, 1));
}

#[test]
fn bold_toggles_on_a_selection_and_back() {
    let mut ed = editor("<p>Привет мир</p>");
    select(&mut ed, pos(0, 0), pos(0, 6));
    assert!(!ed.is_bold());
    ed.toggle_bold();
    assert!(ed.is_bold());
    let runs: Vec<(String, bool)> = paragraph(&ed, 0)
        .inlines
        .iter()
        .map(|i| match i {
            Inline::Text { text, style } => (text.clone(), style.bold),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(runs, vec![("Привет".to_string(), true), (" мир".to_string(), false)]);
    ed.toggle_bold();
    assert_eq!(paragraph(&ed, 0).inlines.len(), 1);
    assert!(ed.undo());
    assert!(ed.is_bold());
}

#[test]
fn typing_style_applies_to_the_next_characters() {
    let mut ed = Editor::new(Document::empty());
    ed.toggle_bold();
    ed.insert_text("a");
    ed.insert_text("b");
    ed.toggle_bold();
    ed.insert_text("c");
    let runs: Vec<(String, bool)> = paragraph(&ed, 0)
        .inlines
        .iter()
        .map(|i| match i {
            Inline::Text { text, style } => (text.clone(), style.bold),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(runs, vec![("ab".to_string(), true), ("c".to_string(), false)]);
}

#[test]
fn font_size_and_color_apply_to_the_selection() {
    let mut ed = editor("<p>Привет</p>");
    select(&mut ed, pos(0, 0), pos(0, 3));
    ed.set_font_size(200.0);
    ed.set_color(Some("#ff0000"));
    match &paragraph(&ed, 0).inlines[0] {
        Inline::Text { text, style } => {
            assert_eq!(text, "При");
            assert_eq!(style.font_size_pt, Some(96.0));
            assert_eq!(style.color.as_deref(), Some("#ff0000"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn lists_toggle_and_enter_on_an_empty_item_leaves_the_list() {
    let mut ed = editor("<p>Один</p><p>Два</p>");
    select(&mut ed, pos(0, 0), pos(1, 2));
    ed.toggle_list(ListKind::Decimal);
    for block in 0..2 {
        assert_eq!(paragraph(&ed, block).list, Some(ListInfo { kind: ListKind::Decimal, level: 1 }));
    }
    ed.toggle_list(ListKind::Decimal);
    for block in 0..2 {
        assert_eq!(paragraph(&ed, block).list, None);
    }

    let mut empty = Editor::new(Document::empty());
    empty.toggle_list(ListKind::Disc);
    assert!(paragraph(&empty, 0).list.is_some());
    empty.split_paragraph();
    assert_eq!(empty.document().blocks.len(), 1);
    assert_eq!(paragraph(&empty, 0).list, None);
}

#[test]
fn list_level_can_be_changed() {
    let mut ed = editor("<ul><li>A</li></ul>");
    ed.change_list_level(1);
    assert_eq!(paragraph(&ed, 0).list.map(|l| l.level), Some(2));
    ed.change_list_level(-5);
    assert_eq!(paragraph(&ed, 0).list.map(|l| l.level), Some(1));
}

#[test]
fn page_break_starts_a_new_page_at_the_cursor() {
    let mut ed = editor("<p>Первая страница вторая</p>");
    ed.set_cursor(pos(0, 16), false);
    ed.insert_page_break();
    assert_eq!(text(&ed), "Первая страница \nвторая");
    assert!(!paragraph(&ed, 0).style.page_break_before);
    assert!(paragraph(&ed, 1).style.page_break_before);
    assert_eq!(ed.document().manual_page_break_count(), 1);
    // Backspace в начале абзаца сначала убирает разрыв страницы.
    ed.set_cursor(pos(1, 0), false);
    ed.delete_backward();
    assert!(!paragraph(&ed, 1).style.page_break_before);
    assert_eq!(ed.document().blocks.len(), 2);
}

#[test]
fn clipboard_structural_guard_checks_exact_selected_atoms_and_no_history() {
    use writer_world_core::editor::CellPos;
    let mut ed=editor("<p>ab<img src='asset.png' width='40' height='30'>cd</p><table><tr><td><p>KEEP TABLE</p></td></tr></table><p><a href='writerworld-page://7'><b>ef</b></a><br>gh</p><p>tail</p>");
    let original=ed.document().clone();let revision=ed.document_revision();
    assert_eq!(paragraph_len(paragraph(&ed,0)),5);
    for (from,to,objects) in [
        (pos(0,0),pos(0,2),false),(pos(0,2),pos(0,3),true),(pos(0,3),pos(0,5),false),
        (pos(0,5),pos(2,0),true),(pos(2,0),pos(2,2),false),(pos(2,0),pos(2,5),false),
    ] {
        select(&mut ed,from,to);
        assert_eq!(ed.selection_has_clipboard_objects(),objects,"selection {from:?}..{to:?}");
        assert_eq!(ed.document(),&original);assert_eq!(ed.document_revision(),revision);assert!(!ed.can_undo());
    }
    ed.enter_cell(CellPos{block:1,row:0,col:0,offset:2});assert!(!ed.selection_has_clipboard_objects());
    let mut break_doc=original.clone();
    let Block::Paragraph(p)=&mut break_doc.blocks[3] else{panic!("paragraph")};p.style.page_break_before=true;
    let mut ed=Editor::new(break_doc.clone());
    select(&mut ed,pos(2,1),pos(3,0));assert!(ed.selection_has_clipboard_objects(),"later manual break would be drained");
    select(&mut ed,pos(3,0),pos(3,2));assert!(!ed.selection_has_clipboard_objects(),"same-paragraph text cut retains its boundary");
    assert_eq!(ed.document(),&break_doc);assert!(!ed.can_undo());
    break_doc.blocks.insert(3,Block::PageBreak);
    let mut ed=Editor::new(break_doc.clone());select(&mut ed,pos(2,1),pos(4,0));assert!(ed.selection_has_clipboard_objects());
    assert_eq!(ed.document(),&break_doc);assert!(!ed.can_undo());
}

#[test]
fn table_is_inserted_after_the_current_paragraph() {
    let mut ed = Editor::new(Document::empty());
    ed.insert_table(2, 3);
    let blocks = &ed.document().blocks;
    assert_eq!(blocks.len(), 3);
    match &blocks[1] {
        Block::Table(table) => {
            assert_eq!(table.rows.len(), 2);
            assert_eq!(table.rows[0].len(), 3);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(ed.cursor(), pos(2, 0));
    ed.insert_text("после таблицы");
    assert_eq!(paragraph(&ed, 2).plain_text(), "после таблицы");
}

#[test]
fn word_movement_skips_whole_words() {
    let mut ed = editor("<p>alpha beta gamma</p>");
    ed.move_to_paragraph_end(false);
    assert_eq!(ed.cursor(), pos(0, 16));
    ed.move_word_left(false);
    assert_eq!(ed.cursor(), pos(0, 11));
    ed.move_word_left(false);
    assert_eq!(ed.cursor(), pos(0, 6));
    ed.move_word_left(false);
    assert_eq!(ed.cursor(), pos(0, 0));
    ed.move_word_right(false);
    assert_eq!(ed.cursor(), pos(0, 6));
    ed.move_word_right(false);
    assert_eq!(ed.cursor(), pos(0, 11));
}

#[test]
fn arrow_keys_cross_paragraph_boundaries_and_collapse_selection() {
    let mut ed = editor("<p>ab</p><p>cd</p>");
    ed.set_cursor(pos(0, 2), false);
    ed.move_right(false);
    assert_eq!(ed.cursor(), pos(1, 0));
    ed.move_left(false);
    assert_eq!(ed.cursor(), pos(0, 2));
    select(&mut ed, pos(0, 0), pos(0, 2));
    ed.move_left(false);
    assert_eq!(ed.cursor(), pos(0, 0));
    assert!(ed.selection_range().is_none());
}

#[test]
fn select_all_covers_every_paragraph() {
    let mut ed = editor("<p>а</p><p>б</p>");
    ed.select_all();
    assert_eq!(ed.selected_text(), "а\nб");
}

#[test]
fn links_apply_to_selection_but_typing_after_them_is_plain() {
    let mut ed = editor("<p>Глава</p>");
    select(&mut ed, pos(0, 0), pos(0, 5));
    ed.insert_link("writerworld-page://3", "");
    match &paragraph(&ed, 0).inlines[0] {
        Inline::Text { style, .. } => assert_eq!(style.link.as_deref(), Some("writerworld-page://3")),
        other => panic!("{other:?}"),
    }
    ed.move_to_paragraph_end(false);
    ed.insert_text("!");
    match paragraph(&ed, 0).inlines.last().unwrap() {
        Inline::Text { text, style } => {
            assert_eq!(text, "!");
            assert_eq!(style.link, None);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn images_and_line_breaks_count_as_one_position_each() {
    let mut ed = Editor::new(Document::empty());
    ed.insert_text("ab");
    ed.insert_image("assets/a.png", Some(100.0), Some(50.0));
    ed.insert_line_break();
    assert_eq!(paragraph_len(paragraph(&ed, 0)), 4);
    assert_eq!(ed.cursor(), pos(0, 4));
}

#[test]
fn quote_formatting_round_trips() {
    let mut ed = editor("<p>Цитата</p>");
    ed.set_quote(true);
    assert_eq!(paragraph(&ed, 0).style.margin_left, Some(24.0));
    assert_eq!(paragraph(&ed, 0).style.background.as_deref(), Some("#f0f0f0"));
    ed.set_quote(false);
    assert_eq!(paragraph(&ed, 0).style.background, None);
}

#[test]
fn quote_toggle_uses_selected_lines_and_undo_preserves_other_formatting() {
    let mut ed = editor("<p>Before</p><p style='text-align:right; margin-top:7px; margin-left:0px; margin-right:0px'><b>Alpha</b> <a href='https://example.test/'>beta</a></p><p>After</p>");
    select(&mut ed, pos(1, 0), pos(2, 0));
    let before = ed.document().clone();
    assert!(!ed.is_quote());
    ed.toggle_quote();
    assert!(ed.is_quote(), "selection ending at the next paragraph excludes it");
    assert_eq!(ed.document().blocks[0], before.blocks[0]);
    assert_eq!(ed.document().blocks[2], before.blocks[2]);
    assert_eq!(paragraph(&ed, 1).style.align, Some(Align::Right));
    assert_eq!(paragraph(&ed, 1).style.margin_top, Some(7.0));
    let quoted = ed.document().clone();
    let mut reopened = Editor::new(Document::from_html(&quoted.to_html()));
    reopened.set_cursor(pos(1, 2), false);
    assert!(reopened.is_quote(), "quote state survives HTML");
    ed.toggle_quote();
    assert!(!ed.is_quote());
    // The chosen fixture has ordinary margins and no pre-existing italic
    // span, so removing the quote restores the exact original format.
    assert_eq!(ed.document(), &before);
    assert!(ed.undo());
    assert_eq!(ed.document(), &quoted);
    assert!(ed.is_quote());
    assert!(ed.undo());
    assert_eq!(ed.document(), &before);
    assert!(!ed.can_undo());
    assert!(ed.redo());
    assert_eq!(ed.document(), &quoted);
    assert!(ed.redo());
    assert_eq!(ed.document(), &before);
    assert!(!ed.can_redo());
}

#[test]
fn mixed_quote_selection_applies_then_removes_with_single_history_step() {
    let mut ed = editor("<p>First</p><p>Second</p><p>Third</p>");
    ed.set_cursor(pos(1, 2), false);
    ed.toggle_quote();
    let mixed = ed.document().clone();
    select(&mut ed, pos(0, 0), pos(2, 0));
    assert!(!ed.is_quote());
    ed.toggle_quote();
    assert!(ed.is_quote());
    assert_eq!(paragraph(&ed, 0).style.background.as_deref(), Some("#f0f0f0"));
    assert_eq!(paragraph(&ed, 1).style.background.as_deref(), Some("#f0f0f0"));
    assert_eq!(ed.document().blocks[2], mixed.blocks[2]);
    assert!(ed.undo());
    assert_eq!(ed.document(), &mixed);
    assert!(!ed.is_quote());
    assert!(ed.redo());
    ed.toggle_quote();
    assert!(!ed.is_quote());
    assert_eq!(paragraph(&ed, 0).style.background, None);
    assert_eq!(paragraph(&ed, 1).style.background, None);
    assert_eq!(ed.document().blocks[2], mixed.blocks[2]);
}

#[test]
fn edited_document_survives_html_round_trip() {
    let mut ed = editor("<p>Один</p>");
    ed.move_to_paragraph_end(false);
    ed.split_paragraph();
    ed.insert_text("Два");
    ed.set_alignment(Align::Center);
    let doc = ed.into_document();
    assert_eq!(Document::from_html(&doc.to_html()), doc);
}

#[test]
fn cursor_color_reflects_pending_typing_color_without_rewriting_existing_text() {
    use writer_world_core::{document::Document, editor::{Editor, Position}};
    let mut editor = Editor::new(Document::from_html("<p>Plain</p>"));
    let old_text = editor.document().to_html();
    assert_eq!(editor.cursor_color(), None);
    editor.set_color(Some("#e53935"));
    assert_eq!(editor.cursor_color().as_deref(), Some("#e53935"));
    assert_eq!(editor.document().to_html(), old_text);
    editor.set_color(None);
    assert_eq!(editor.cursor_color(), None);
    editor.set_color(Some("#e53935"));
    editor.insert_text("A");
    assert!(editor.document().to_html().contains("#e53935"));
    editor.set_cursor(Position { block: 0, offset: 4 }, false);
    assert_eq!(editor.cursor_color(), None);
}

#[test]
fn document_revision_tracks_mutations_and_replacement_but_not_cursor_or_pending_style() {
    let mut ed = editor("<p>АБВ</p><p>ГД</p>");
    let initial = ed.document_revision();
    let instance = ed.document_instance();
    ed.set_cursor(pos(0, 1), false);
    ed.move_right(true);
    ed.move_left(false);
    ed.toggle_bold(); // No selection: only the pending typing style changes.
    assert_eq!(ed.document_revision(), initial);
    assert!(!ed.undo());
    assert_eq!(ed.document_revision(), initial);

    ed.insert_text("X");
    let typed = ed.document_revision();
    assert_ne!(typed, initial);
    ed.insert_text("Y"); // Coalesced typing still invalidates the layout on each edit.
    let coalesced = ed.document_revision();
    assert_ne!(coalesced, typed);
    assert!(ed.undo());
    let undone = ed.document_revision();
    assert_ne!(undone, coalesced);
    assert!(ed.redo());
    assert_ne!(ed.document_revision(), undone);

    ed.set_cursor(pos(0, 0), false);
    ed.set_cursor(pos(0, 2), true);
    let before_format = ed.document_revision();
    ed.set_font_size(24.0);
    assert_ne!(ed.document_revision(), before_format);
    ed.move_to_document_end(false);
    ed.insert_link("https://example.com", "Ссылка");
    let before_color = ed.document_revision();
    ed.color_last_link(6, "#123456");
    assert_ne!(ed.document_revision(), before_color);
    assert_eq!(ed.document_instance(), instance);
    let replacement = Editor::new(ed.document().clone());
    assert_ne!(ed.document_revision(), replacement.document_revision());
    assert_ne!(instance, replacement.document_instance());
}

/// Linear reference model including the paragraph separators in the range.
#[test]
fn rich_move_matches_linear_oracle_for_every_valid_source_and_target_position() {
    let source = "<p>Aаб</p><p>Б😊в</p><p>Вгд</p>";
    let original = editor(source).document().clone();
    let mut positions = Vec::new();
    for (block, item) in original.blocks.iter().enumerate() {
        let Block::Paragraph(p) = item else { panic!("paragraph fixture"); };
        for offset in 0..=paragraph_len(p) {
            positions.push(pos(block, offset));
        }
    }
    let atoms: Vec<_> = original.plain_text().chars().collect();
    assert_eq!(atoms.len() + 1, positions.len());
    for (from_i, from) in positions.iter().copied().enumerate() {
        for (to_i, to) in positions.iter().copied().enumerate().skip(from_i + 1) {
            for (dest_i, dest) in positions.iter().copied().enumerate() {
                let mut ed = Editor::new(original.clone());
                // Reverse half the selections to check restored direction.
                if (from_i + to_i + dest_i) % 2 == 0 { select(&mut ed, from, to); }
                else { select(&mut ed, to, from); }
                let active_end = ed.cursor();
                let revision = ed.document_revision();
                let mut expected = atoms.clone();
                if (from_i..=to_i).contains(&dest_i) {
                    assert!(!ed.move_selection_to(dest));
                    assert_eq!(ed.document_revision(), revision);
                    assert_eq!(ed.document(), &original);
                    assert_eq!(ed.cursor(), active_end);
                    assert_eq!(ed.selection_range(), Some((from, to)));
                    assert!(!ed.can_undo());
                } else {
                    let fragment: Vec<_> = expected.drain(from_i..to_i).collect();
                    let insertion = if dest_i > to_i { dest_i - (to_i - from_i) } else { dest_i };
                    expected.splice(insertion..insertion, fragment.iter().copied());
                    assert!(ed.move_selection_to(dest), "{from:?}..{to:?} -> {dest:?}");
                    assert_eq!(ed.document().plain_text(), expected.iter().collect::<String>(),
                        "{from:?}..{to:?} -> {dest:?}");
                    assert_eq!(ed.selected_text(), fragment.iter().collect::<String>());
                    let moved = ed.document().clone();
                    assert!(ed.undo());
                    assert_eq!(ed.document(), &original);
                    assert_eq!(ed.selection_range(), Some((from, to)));
                    assert_eq!(ed.cursor(), active_end);
                    assert!(!ed.undo());
                    assert!(ed.redo());
                    assert_eq!(ed.document(), &moved);
                }
            }
        }
    }
}

fn character_atoms(p: &Paragraph) -> Vec<Inline> {
    p.inlines.iter().flat_map(|i| match i {
        Inline::Text { text, style } => text.chars().map(|c| Inline::Text {
            text: c.to_string(), style: style.clone(),
        }).collect::<Vec<_>>(),
        other => vec![other.clone()],
    }).collect()
}

#[test]
fn moved_link_selection_keeps_three_urls_styles_unicode_image_and_soft_break() {
    let mut ed = editor(r#"<p>0<a href="writerworld-page://7"><b>Ж😊</b></a><a href="writerworld-object://8"><i>А</i></a><a href="https://example.com"><span style="color:#334455;">Б</span></a><img src="local.png" width="13" height="27" /><br/>9</p><p>xy</p>"#);
    let original = ed.document().clone();
    let rich = character_atoms(paragraph(&ed, 0));
    // Four styled codepoints, an inline image and a soft line break.
    let first = 1;
    let last = 7;
    let fragment = rich[first..last].to_vec();
    assert_eq!(fragment.iter().filter(|i| matches!(i, Inline::Image { .. })).count(), 1);
    assert_eq!(fragment.iter().filter(|i| matches!(i, Inline::LineBreak)).count(), 1);
    select(&mut ed, pos(0, first), pos(0, last));
    assert!(ed.move_selection_to(pos(1,1)));
    assert_eq!(character_atoms(paragraph(&ed,1))[1..7], fragment);
    assert_eq!(paragraph(&ed,0).plain_text(), "09");
    assert_eq!(ed.selection_range(), Some((pos(1,1),pos(1,7))));
    assert!(ed.undo());
    assert_eq!(ed.document(),&original);
    assert!(!ed.undo());
    assert!(ed.redo());
    assert_eq!(character_atoms(paragraph(&ed,1))[1..7], fragment);
}

#[test]
fn rich_multiblock_move_keeps_interior_table_list_and_manual_page_breaks() {
    let mut ed = editor(r#"<p>AB</p><table border="1"><tr><td><p><a href="writerworld-page://7">Т</a></p></td></tr></table><ol><li><b>Список</b></li></ol><p>CD</p><p>ZX</p>"#);
    // Construct manual breaks directly so the test is independent of parsing.
    let mut doc = ed.document().clone();
    assert_eq!(doc.blocks.len(),5);
    for index in [0,2,3,4] {
        let Block::Paragraph(p) = &mut doc.blocks[index] else { panic!("paragraph"); };
        p.style.page_break_before = true;
    }
    ed = Editor::new(doc.clone());
    select(&mut ed,pos(0,0),pos(3,1));
    assert!(ed.move_selection_to(pos(4,1)));
    let blocks = &ed.document().blocks;
    assert_eq!(blocks.len(), 5);
    assert_eq!(blocks[2],doc.blocks[1]);
    assert_eq!(blocks[3],doc.blocks[2]);
    assert_eq!(paragraph(&ed,0).plain_text(),"D");
    assert_eq!(paragraph(&ed,1).plain_text(),"ZAB");
    assert_eq!(paragraph(&ed,4).plain_text(),"CX");
    let breaks = blocks.iter().filter(|b| matches!(b, Block::Paragraph(p) if p.style.page_break_before)).count();
    assert_eq!(breaks,4,"manual breaks must not disappear or duplicate");
    let moved = ed.document().clone();
    assert!(ed.undo());
    assert_eq!(ed.document(), &doc);
    assert!(!ed.undo());
    assert!(ed.redo());
    assert_eq!(ed.document(), &moved);
}

#[test]
fn rich_move_rejects_stale_positions_or_nonparagraph_targets_without_history() {
    let mut ed = editor("<p>ABC</p><table><tr><td><p>Q</p></td></tr></table><p>DEF</p>");
    let original=ed.document().clone();
    select(&mut ed,pos(0,0),pos(0,2));
    let revision=ed.document_revision();
    for target in [pos(0,0),pos(0,2),pos(1,0),pos(2,100),pos(9,0)] {
        assert!(!ed.move_selection_to(target));
        assert_eq!(ed.document(),&original);
        assert_eq!(ed.document_revision(),revision);
        assert_eq!(ed.selection_range(),Some((pos(0,0),pos(0,2))));
        assert!(!ed.undo());
    }
}

#[test]
fn rich_move_refuses_an_ambiguous_paragraph_format_merge_without_losing_any_data() {
    let mut ed = editor("<p>source</p><p style='text-align:right'>right-aligned</p><p>destination</p>");
    let original = ed.document().clone();
    select(&mut ed,pos(0,2),pos(1,2));
    let revision=ed.document_revision();
    assert!(!ed.move_selection_to(pos(2,3)),"would merge differently aligned nonempty paragraphs");
    assert_eq!(ed.document(),&original);
    assert_eq!(ed.document_revision(),revision);
    assert!(!ed.undo());
}

#[test]
fn collapsed_link_deletion_is_directional_atomic_and_preserves_surrounding_format() {
    let html = "<p><b>А </b><a href='writerworld-world://4'><b>Ми</b><i>р 🐾</i></a><span style='color:#334455;'> Б</span></p>";
    let original = Document::from_html(html);
    let removed = Document::from_html("<p><b>А </b><span style='color:#334455;'> Б</span></p>");
    // Link occupies Unicode scalar offsets [2,7). Both keys target the
    // adjacent atom, including when a caret is in a differently styled run.
    for (offset, backward) in [(7,true),(3,true),(5,true),(2,false),(4,false),(6,false)] {
        let mut ed = editor(html);
        ed.set_cursor(pos(0,offset),false);
        if backward { ed.delete_backward(); } else { ed.delete_forward(); }
        assert_eq!(ed.document(), &removed);
        assert_eq!(ed.cursor(),pos(0,2));
        assert!(ed.selection_range().is_none());
        assert!(ed.undo()); assert_eq!(ed.document(),&original); assert_eq!(ed.cursor(),pos(0,offset));
        assert!(!ed.undo()); // exactly one undo step
        assert!(ed.redo()); assert_eq!(ed.document(),&removed);
    }
    let mut before = editor(html);
    before.set_cursor(pos(0,2),false);before.delete_backward();
    assert_eq!(before.document(),&Document::from_html("<p><b>А</b><a href='writerworld-world://4'><b>Ми</b><i>р 🐾</i></a><span style='color:#334455;'> Б</span></p>"));
    let mut after = editor(html);
    after.set_cursor(pos(0,7),false);after.delete_forward();
    assert_eq!(after.document(),&Document::from_html("<p><b>А </b><a href='writerworld-world://4'><b>Ми</b><i>р 🐾</i></a><span style='color:#334455;'>Б</span></p>"));
}

#[test]
fn adjacent_distinct_links_same_url_separated_runs_and_explicit_selection() {
    let html = "<p><a href='writerworld-page://7'>AB</a><a href='https://example.invalid'>CD</a> <a href='writerworld-page://7'><b>EF</b><i>G</i></a>!</p>";
    let mut ed = editor(html);
    ed.set_cursor(pos(0,2),false);ed.delete_backward();
    assert_eq!(text(&ed),"CD EFG!");
    assert_eq!(paragraph(&ed,0).inlines[0],paragraph(&editor(html),0).inlines[1]);
    assert!(ed.undo());ed.delete_forward();
    assert_eq!(text(&ed),"AB EFG!");
    assert!(ed.undo());ed.set_cursor(pos(0,6),false);ed.delete_forward();
    assert_eq!(text(&ed),"ABCD !");
    assert!(ed.undo());
    // An intentional partial selection follows the established ordinary
    // selection rule; it does not delete the unselected part of a hyperlink.
    select(&mut ed,pos(0,0),pos(0,1));ed.delete_backward();
    assert_eq!(text(&ed),"BCD EFG!");
    assert!(matches!(&paragraph(&ed,0).inlines[0],Inline::Text{text,style}
        if text=="B" && style.link.as_deref()==Some("writerworld-page://7")));
}

#[test]
fn link_deletions_do_not_coalesce_with_ordinary_deletions_or_cross_inline_objects() {
    let mut ed = editor("<p>abc<a href='writerworld-page://2'>LINK</a>def</p>");
    ed.set_cursor(pos(0,8),false);ed.delete_backward();
    assert_eq!(text(&ed),"abcLINKef");
    ed.delete_backward();assert_eq!(text(&ed),"abcef");
    ed.delete_backward();assert_eq!(text(&ed),"abef");
    assert!(ed.undo());assert_eq!(text(&ed),"abcef");
    assert!(ed.undo());assert_eq!(text(&ed),"abcLINKef");
    assert!(ed.undo());assert_eq!(text(&ed),"abcLINKdef");
    let html="<p><a href='https://a.invalid'>A</a><br /><a href='https://a.invalid'>B</a><img src='safe.png' width='10' height='10' /><a href='https://a.invalid'>C</a></p>";
    let mut ed=editor(html);
    ed.set_cursor(pos(0,2),false);ed.delete_forward();
    assert_eq!(ed.document(),&Document::from_html("<p><a href='https://a.invalid'>A</a><br /><img src='safe.png' width='10' height='10' /><a href='https://a.invalid'>C</a></p>"));
    assert!(ed.undo());
    ed.set_cursor(pos(0,4),false);
    ed.delete_backward_unit(); // image-specific operation retains scalar/inline semantics
    assert_eq!(ed.document(),&Document::from_html("<p><a href='https://a.invalid'>A</a><br /><a href='https://a.invalid'>BC</a></p>"));
}

#[test]
fn cell_multiline_insert_is_one_history_step_and_preserves_independent_breaks() {
    use writer_world_core::editor::CellPos;
    let mut ed=editor("<p><i>top</i></p><table border='1'><tr><td><p><b>AB界</b></p></td><td><p><a href='https://example.invalid'>сосед</a></p></td></tr></table><p>bottom</p>");
    let original=ed.document().clone();let block=original.blocks.iter().position(|b|matches!(b,Block::Table(_))).unwrap();
    let at=CellPos{block,row:0,col:0,offset:2};ed.enter_cell(at);let original_caret=ed.visual_cell();
    let revision=ed.document_revision();ed.insert_text("");assert_eq!(ed.document_revision(),revision);assert!(!ed.can_undo());
    let cell_text=|ed:&Editor|{
        let Block::Table(t)=&ed.document().blocks[block]else{panic!("table")};
        let Block::Paragraph(p)=&t.rows[0][0].blocks[0]else{panic!("paragraph")};p.plain_text()
    };
    ed.insert_text("x");ed.insert_text("Ж");let typed=ed.document().clone();let typed_caret=ed.visual_cell();
    // Leading-only CRLF previously manufactured a duplicate history step.
    ed.insert_text("\r\n");let line=ed.document().clone();let line_caret=ed.visual_cell();assert_eq!(cell_text(&ed),"ABxЖ\n界");
    assert!(ed.undo());assert_eq!(ed.document(),&typed);assert_eq!(ed.visual_cell(),typed_caret);
    assert!(ed.undo());assert_eq!(ed.document(),&original);assert_eq!(ed.visual_cell(),original_caret);assert!(!ed.can_undo());
    assert!(ed.redo());assert_eq!(ed.document(),&typed);assert!(ed.redo());assert_eq!(ed.document(),&line);assert_eq!(ed.visual_cell(),line_caret);
    ed.insert_text("\r\n\n漢字\r日本語");let pasted=ed.document().clone();let pasted_caret=ed.visual_cell();
    assert_eq!(cell_text(&ed),"ABxЖ\n\n\n漢字\n日本語界");
    assert!(ed.undo());assert_eq!(ed.document(),&line);assert_eq!(ed.visual_cell(),line_caret);
    assert!(ed.redo());assert_eq!(ed.document(),&pasted);assert_eq!(ed.visual_cell(),pasted_caret);
    // Standalone Enter and Shift+Enter are independent commands; typing
    // after them can still coalesce normally without joining a prior paste.
    ed.split_paragraph();let enter=ed.document().clone();ed.insert_line_break();let shifted=ed.document().clone();
    assert!(ed.undo());assert_eq!(ed.document(),&enter);assert!(ed.undo());assert_eq!(ed.document(),&pasted);assert_eq!(ed.visual_cell(),pasted_caret);
    assert!(ed.redo());assert_eq!(ed.document(),&enter);assert!(ed.redo());assert_eq!(ed.document(),&shifted);
    ed.insert_text("A");ed.insert_text("Б");assert!(ed.undo());assert_eq!(ed.document(),&shifted);
    let Block::Table(old)=&original.blocks[block]else{panic!()};let Block::Table(current)=&ed.document().blocks[block]else{panic!()};
    assert_eq!(old.attrs,current.attrs);assert_eq!(old.rows[0][1],current.rows[0][1]);
    for(i,b)in original.blocks.iter().enumerate(){if i!=block{assert_eq!(b,&ed.document().blocks[i]);}}
    assert_eq!(Document::from_html(&pasted.to_html()),pasted);
}

#[test]
fn cell_link_deletion_keeps_table_structure_siblings_and_undo_caret() {
    use writer_world_core::editor::CellPos;
    let html="<p>top</p><table border='1'><tr><td><p><b>L </b><a href='writerworld-page://8'><i>Ж</i>猫🙂</a> R</p></td><td><p><a href='writerworld-page://8'>sibling</a></p></td></tr></table><p>bottom</p>";
    let mut ed=editor(html);
    let original=ed.document().clone();
    let block=ed.document().blocks.iter().position(|b|matches!(b,Block::Table(_))).unwrap();
    let col=0;let row=0;
    for (offset,backward) in [(5,true),(3,true),(2,false),(4,false)] {
        let caret=CellPos{block,row,col,offset};
        ed.enter_cell(caret);
        if backward {ed.delete_backward();}else{ed.delete_forward();}
        let mut expected=original.clone();
        let Block::Table(table)=&mut expected.blocks[block]else{panic!()};
        let Block::Paragraph(p)=&mut table.rows[row][col].blocks[0]else{panic!()};
        p.inlines.retain(|i|!matches!(i,Inline::Text{style,..} if style.link.is_some()));
        assert_eq!(ed.document(),&expected);
        assert_eq!(ed.cell(),Some(CellPos{block,row,col,offset:2}));
        assert!(ed.undo());assert_eq!(ed.document(),&original);assert_eq!(ed.cell(),Some(caret));
    }
}


#[test]
fn recovery_image_replacement_is_single_undo_without_adjacent_changes() {
    let mut ed = editor(r#"<p><b><a href="https://example.invalid/1">А</a></b><img src="first.png" width="120" height="72"/><i>Б🌍</i></p>"#);
    ed.set_cursor(pos(0, 2), false);
    let before=ed.document().clone();let caret=ed.visual_cursor();let revision=ed.document_revision();
    let (_,w,h)=ed.image_before_cursor().unwrap();
    assert!(!ed.replace_image_before_cursor("first.png"));assert_eq!(ed.document_revision(),revision);assert!(!ed.can_undo());
    assert!(ed.replace_image_before_cursor("second.png"));
    assert_eq!(ed.visual_cursor(),caret);assert_ne!(ed.document_revision(),revision);
    assert_eq!(ed.image_before_cursor(),Some(("second.png".into(),w,h)));
    let mut expected=before.clone();
    if let Block::Paragraph(p)=&mut expected.blocks[0] { for inline in &mut p.inlines { if let Inline::Image{src,..}=inline { *src="second.png".into(); } } }
    assert_eq!(ed.document(),&expected);
    assert!(ed.undo());assert_eq!(ed.document(),&before);assert_eq!(ed.visual_cursor(),caret);assert!(!ed.can_undo());assert!(ed.can_redo());
    assert!(!ed.replace_image_before_cursor("first.png"));assert!(ed.can_redo());
    assert!(ed.redo());assert_eq!(ed.document(),&expected);assert_eq!(ed.visual_cursor(),caret);assert!(!ed.can_redo());
    select(&mut ed,pos(0,0),pos(0,2));
    let before=ed.document().clone();let revision=ed.document_revision();
    assert!(!ed.replace_image_before_cursor("third.png"));assert_eq!(ed.document(),&before);assert_eq!(ed.document_revision(),revision);
}

#[test]
fn cell_image_replacement_preserves_exact_target_history_links_siblings_and_dimensions() {
    use writer_world_core::editor::{CellPos,VisualCaret,CaretAffinity};
    let mut ed=editor(r#"<p><img src="outside.png" width="12" height="14"/></p><table><tr><td><p><a href="writerworld-page://7">А</a><img src="first.png" width="40" height="30"/><i>Б🌍</i></p><p><img src="second-paragraph.png" width="20" height="20"/></p></td><td><p><img src="sibling.png" width="40" height="30"/></p></td></tr></table><p>Keep</p>"#);
    let at=VisualCaret{position:CellPos{block:1,row:0,col:0,offset:2},affinity:CaretAffinity::Upstream};
    ed.enter_visual_cell(at);
    let before=ed.document().clone();let rev=ed.document_revision();
    assert_eq!(ed.image_before_cursor(),Some(("first.png".into(),Some(40.),Some(30.))));
    assert!(!ed.replace_image_before_cursor("first.png"));assert_eq!(ed.document_revision(),rev);assert!(!ed.can_undo());
    assert!(ed.replace_image_before_cursor("replacement.png"));
    assert_eq!(ed.visual_cell(),Some(at));assert_eq!(ed.image_before_cursor(),Some(("replacement.png".into(),Some(40.),Some(30.))));
    let mut expected=before.clone();
    let Block::Table(table)=&mut expected.blocks[1] else{panic!("table")};
    let Block::Paragraph(p)=&mut table.rows[0][0].blocks[0] else{panic!("paragraph")};
    for inline in &mut p.inlines{if let Inline::Image{src,..}=inline{*src="replacement.png".into();}}
    assert_eq!(ed.document(),&expected);
    assert!(ed.undo());assert_eq!(ed.document(),&before);assert_eq!(ed.visual_cell(),Some(at));assert!(ed.can_redo());assert!(!ed.can_undo());
    assert!(!ed.replace_image_before_cursor("first.png"));assert!(ed.can_redo());
    assert!(ed.redo());assert_eq!(ed.document(),&expected);assert_eq!(ed.visual_cell(),Some(at));
    // The caret after the link but before the image cannot replace either
    // image, including an image elsewhere in the cell or sibling.
    ed.enter_cell(CellPos{block:1,row:0,col:0,offset:1});
    let rev=ed.document_revision();assert_eq!(ed.image_before_cursor(),None);
    assert!(!ed.replace_image_before_cursor("wrong.png"));assert_eq!(ed.document_revision(),rev);assert_eq!(ed.document(),&expected);
    ed.enter_cell(CellPos{block:1,row:0,col:1,offset:1});
    assert_eq!(ed.image_before_cursor(),Some(("sibling.png".into(),Some(40.),Some(30.))));
}

#[test]
fn cell_word_link_and_unsupported_commands_preserve_other_blocks_and_history() {
    use writer_world_core::editor::CellPos;
    let mut ed = editor("<p>KEEP THIS</p><table><tr><td><p>one two three</p></td><td><p>KEEP SIBLING</p></td></tr></table><p>KEEP BOTTOM</p>");
    ed.set_cursor(pos(0, 5), false);
    let initial = ed.document().clone();
    let block = initial.blocks.iter().position(|b| matches!(b, Block::Table(_))).unwrap();
    let caret = |offset| CellPos { block, row: 0, col: 0, offset };
    let cell_text = |ed: &Editor| {
        let Block::Table(t) = &ed.document().blocks[block] else { panic!("table") };
        let Block::Paragraph(p) = &t.rows[0][0].blocks[0] else { panic!("cell paragraph") };
        p.inlines.iter().filter_map(|i| match i {
            Inline::Text { text, .. } => Some(text.as_str()), _ => None,
        }).collect::<String>()
    };
    let unaffected = |ed: &Editor| {
        assert_eq!(ed.document().blocks.len(), initial.blocks.len());
        for (i, b) in ed.document().blocks.iter().enumerate() {
            if i != block { assert_eq!(b, &initial.blocks[i]); }
        }
        let Block::Table(now) = &ed.document().blocks[block] else { panic!() };
        let Block::Table(old) = &initial.blocks[block] else { panic!() };
        assert_eq!(now.rows[0][1], old.rows[0][1]);
    };

    ed.enter_cell(caret(7));
    let revision = ed.document_revision();
    ed.select_all();
    assert!(ed.selection_range().is_none());
    assert!(!ed.delete_selection());
    ed.move_word_left(true);
    ed.move_to_document_end(true);
    ed.insert_page_break();
    ed.insert_table(2, 2);
    assert_eq!(ed.cell(), Some(caret(7)));
    assert_eq!(ed.document_revision(), revision);
    assert!(!ed.can_undo());
    assert_eq!(ed.document(), &initial);

    ed.delete_word(true);
    assert_eq!(cell_text(&ed), "one  three");
    assert_eq!(ed.cell(), Some(caret(4)));
    unaffected(&ed);
    assert!(ed.undo());
    assert_eq!(ed.document(), &initial);
    assert_eq!(ed.cell(), Some(caret(7)));

    ed.enter_cell(caret(4));
    ed.delete_word(false);
    assert_eq!(cell_text(&ed), "one three");
    unaffected(&ed);
    assert!(ed.undo());
    ed.move_word_right(false);
    assert_eq!(ed.cell(), Some(caret(8)));
    ed.move_word_left(false);
    assert_eq!(ed.cell(), Some(caret(4)));
    assert_eq!(ed.document(), &initial);

    ed.insert_link("writerworld-page://7", "Ж猫");
    ed.color_last_link(2, "#123456");
    assert_eq!(cell_text(&ed), "one Ж猫two three");
    assert_eq!(ed.cell(), Some(caret(6)));
    unaffected(&ed);
    let Block::Table(t) = &ed.document().blocks[block] else { panic!() };
    let Block::Paragraph(p) = &t.rows[0][0].blocks[0] else { panic!() };
    assert!(p.inlines.iter().any(|i| matches!(i, Inline::Text { text, style }
        if text == "Ж猫" && style.link.as_deref() == Some("writerworld-page://7")
            && style.color.as_deref() == Some("#123456"))));
    assert!(ed.undo());
    assert_eq!(ed.document(), &initial);
    assert_eq!(ed.cell(), Some(caret(4)));
    assert!(ed.redo());
    unaffected(&ed);
    assert!(ed.undo());
    ed.enter_cell(caret(0));
    let revision = ed.document_revision();
    ed.delete_word(true);
    assert_eq!(ed.document_revision(), revision);
    ed.enter_cell(caret(13));
    ed.delete_word(false);
    assert_eq!(ed.document_revision(), revision);
    assert_eq!(ed.document(), &initial);
}

#[test]
fn toolbar_format_summary_respects_pending_typing_and_exact_mixed_selection_boundaries() {
    let mut ed=editor("<h2 style='text-align:right;'><span style='font-family:Georgia;font-size:24pt;'>Первый</span></h2><ul><li style='text-align:center;'><span style='font-family:Tahoma;font-size:18pt;'>Второй</span></li></ul>");
    let before=ed.document().clone();let rev=ed.document_revision();
    ed.set_cursor(pos(0,2),false);ed.set_font_family(Some("Consolas"));ed.set_font_size(13.5);
    let format=ed.format_summary();assert_eq!(format.font_family.as_deref(),Some("Consolas"));assert_eq!(format.font_size_pt,Some(13.5));assert_eq!(ed.cursor_font_family(),"Consolas");assert_eq!(ed.cursor_font_size(),13.5);
    assert_eq!(ed.document(),&before);assert_eq!(ed.document_revision(),rev);assert!(!ed.can_undo());
    ed.insert_text("X");assert!(paragraph(&ed,0).inlines.iter().any(|i|matches!(i,Inline::Text{text,style}if text=="X"&&style.font_family.as_deref()==Some("Consolas")&&style.font_size_pt==Some(13.5))));assert!(ed.undo());assert_eq!(ed.document(),&before);
    // Selection ending at the next paragraph's beginning excludes it from
    // both actual paragraph commands and their toolbar summary.
    select(&mut ed,pos(0,0),pos(1,0));let format=ed.format_summary();assert_eq!(format.font_family.as_deref(),Some("Georgia"));assert_eq!(format.font_size_pt,Some(24.));assert_eq!(format.heading,Some(Some(2)));assert_eq!(format.align,Some(Align::Right));assert_eq!(format.list,Some(None));
    select(&mut ed,pos(0,0),pos(1,6));let mixed=ed.format_summary();assert_eq!(mixed.font_family,None);assert_eq!(mixed.font_size_pt,None);assert_eq!(mixed.heading,None);assert_eq!(mixed.align,None);assert_eq!(mixed.list,None);
    select(&mut ed,pos(1,6),pos(0,0));assert_eq!(ed.format_summary(),mixed);assert_eq!(ed.document(),&before);assert!(!ed.can_undo());assert!(ed.can_redo());
    let mut same=editor("<p><span style='font-family:Arial;font-size:12pt;'>А</span>Б</p>");select(&mut same,pos(0,0),pos(0,2));let uniform=same.format_summary();assert_eq!(uniform.font_family.as_deref(),Some("Arial"));assert_eq!(uniform.font_size_pt,Some(12.));
    let mut cell=editor("<p>Body</p><table><tr><td><p>Cell</p></td><td><p>Other</p></td></tr></table><p>End</p>");let old=cell.document().clone();let block=old.blocks.iter().position(|b|matches!(b,Block::Table(_))).unwrap();cell.enter_cell(writer_world_core::editor::CellPos{block,row:0,col:0,offset:2});cell.set_font_family(Some("Georgia"));cell.set_font_size(21.5);assert_eq!(cell.format_summary().font_family.as_deref(),Some("Georgia"));assert_eq!(cell.format_summary().font_size_pt,Some(21.5));assert_eq!(cell.document(),&old);assert!(!cell.can_undo());
}


#[test]
fn toolbar_color_summary_respects_exact_reverse_and_mixed_text_selection_and_pending_style(){
    let mut ed=editor("<p><span style='color:#e53935'>A</span><span style='color:#2e7d32'>B</span>C</p><p><span style='color:#3975b7'>D</span></p>");
    let before=ed.document().clone();let rev=ed.document_revision();
    for (a,b) in [(pos(0,1),pos(0,2)),(pos(0,2),pos(0,1))]{
        select(&mut ed,a,b);assert_eq!(ed.format_summary().color,Some(Some("#2e7d32".into())));assert_eq!(ed.cursor_color().as_deref(),Some("#2e7d32"));
    }
    select(&mut ed,pos(0,2),pos(1,0));assert_eq!(ed.format_summary().color,Some(None));
    select(&mut ed,pos(0,0),pos(0,2));assert_eq!(ed.format_summary().color,None);
    select(&mut ed,pos(0,2),pos(0,0));assert_eq!(ed.format_summary().color,None);
    ed.set_cursor(pos(0,1),false);ed.set_color(Some("#5e35b1"));assert_eq!(ed.format_summary().color,Some(Some("#5e35b1".into())));
    ed.set_color(None);assert_eq!(ed.format_summary().color,Some(None));assert_eq!(ed.document(),&before);assert_eq!(ed.document_revision(),rev);assert!(!ed.can_undo());
    let mut cell=editor("<p>Text</p><table><tr><td><p>Cell</p></td></tr></table>");let block=cell.document().blocks.iter().position(|b|matches!(b,Block::Table(_))).unwrap();let before=cell.document().clone();cell.enter_cell(writer_world_core::editor::CellPos{block,row:0,col:0,offset:2});cell.set_color(Some("#2e7d32"));assert_eq!(cell.format_summary().color,Some(Some("#2e7d32".into())));assert_eq!(cell.document(),&before);assert!(!cell.can_undo());
}
