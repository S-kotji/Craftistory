//! Pointer capture for moving a pre-existing, rich manuscript selection.
//! No document mutation while dragging: only the validated drop message edits.
use super::*;

const MOVE_THRESHOLD: f32 = 5.0;

#[derive(Default)]
pub(super) struct PointerState {
    pub(super) selecting: bool,
    pub(super) ink_grab:bool,
    drag: Option<SelectionDrag>,
}

#[derive(Clone, Copy)]
struct SelectionDrag {
    revision: u64,
    selection: (EditorPosition, EditorPosition),
    origin: Point,
    moved: bool,
    preview: Option<CaretRect>,
}

impl SelectionDrag {
    fn valid(&self, revision: u64, program: &PageCanvas<'_>) -> bool {
        self.revision == revision && program.selection == Some(self.selection)
    }

    fn past_threshold(&self, p: Point) -> bool {
        (p.x - self.origin.x).abs() + (p.y - self.origin.y).abs() >= MOVE_THRESHOLD
    }
}

impl PointerState {
    pub(super) fn cancel(&mut self) {
        self.drag = None;
        self.selecting = false;
    }

    pub(super) fn synchronize(&mut self, revision: u64, program: &PageCanvas<'_>) {
        if !program.ink.is_some_and(|ink|ink.drawing()){self.ink_grab=false;}
        if self.drag.is_some_and(|drag| !drag.valid(revision, program)) {
            self.cancel();
        }
    }

    pub(super) fn interaction(&self, revision: u64, program: &PageCanvas<'_>, bounds: Rectangle,
                              cursor: mouse::Cursor) -> Option<mouse::Interaction> {
        if let Some(drag) = self.drag.filter(|drag| drag.valid(revision, program)) {
            return Some(if drag.moved { mouse::Interaction::Grabbing } else { mouse::Interaction::Grab });
        }
        let p = cursor.position_in(bounds)?;
        program.selection.filter(|selection| hit_selection(program, bounds, p, *selection))
            .map(|_| mouse::Interaction::Grab)
    }

    /// Intercept only gestures belonging to an already-selected manuscript
    /// range. Ordinary drag-selection and external link drag stay on the
    /// existing PageCanvas state machine; the Scrollable still receives wheel.
    pub(super) fn on_event(&mut self, revision: u64, program: &PageCanvas<'_>, event: &Event,
                           bounds: Rectangle, cursor: mouse::Cursor)
        -> Option<(event::Status, Option<Message>)>
    {
        self.synchronize(revision, program);
        if matches!(event, Event::Window(iced::window::Event::Unfocused)
            | Event::Mouse(mouse::Event::CursorLeft)) {
            self.cancel();
            return Some((event::Status::Ignored, None));
        }
        if matches!(event, Event::Keyboard(keyboard::Event::KeyPressed { .. })) && self.drag.take().is_some() {
            // Escape and keyboard actions cancel a pending rich drag. Do not
            // send a click/drop or mutate the document; normal key relay follows.
            self.selecting = false;
            return Some((event::Status::Ignored, None));
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                self.drag = None;
                if let (Some(selection), Some(p)) = (program.selection, cursor.position_in(bounds)) {
                    if !program.dragging && hit_selection(program, bounds, p, selection) {
                        self.selecting = false;
                        self.drag = Some(SelectionDrag { revision, selection, origin: p,
                            moved: false, preview: None });
                        return Some((event::Status::Captured, None));
                    }
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(drag) = self.drag.as_mut() {
                    let p = cursor.position_in(bounds);
                    if let Some(p) = p {
                        drag.moved |= drag.past_threshold(p);
                    }
                    drag.preview = if drag.moved {
                        p.and_then(|p| valid_target(program, bounds, p, drag.selection)).map(|(_, rect)| rect)
                    } else { None };
                    return Some((event::Status::Captured, None));
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(drag) = self.drag.take() {
                    self.selecting = false;
                    let message = cursor.position_in(bounds).and_then(|p| {
                        if drag.moved || drag.past_threshold(p) {
                            valid_target(program, bounds, p, drag.selection)
                                .map(|(target, _)| Message::MoveRichSelection {
                                    revision: drag.revision,
                                    source: drag.selection,
                                    target: target.position,
                                })
                        } else {
                            // A click without an actual drag collapses the
                            // selection exactly as an ordinary click.
                            let (page, x, y) = program.locate(p, bounds.width);
                            Some(Message::Click { page, x, y })
                        }
                    });
                    return Some((event::Status::Captured, message));
                }
            }
            _ => {}
        }
        None
    }

    pub(super) fn draw_preview(&self, revision: u64, program: &PageCanvas<'_>,
                               renderer: &Renderer, bounds: Rectangle)
        -> Option<canvas::Geometry>
    {
        let drag = self.drag.filter(|drag| drag.valid(revision, program) && drag.moved)?;
        let caret = drag.preview?;
        let (s, left) = page_geometry(bounds.width, program.layout.config.page_width);
        let stride = program.layout.config.page_height * s + SCREEN_GAP;
        let y = PAGE_TOP_GAP + caret.page as f32 * stride + caret.y * s;
        let mut frame = clipped_frame(renderer, bounds);
        frame.fill_rectangle(Point::new(left + caret.x * s, y),
            Size::new(2.5, caret.height * s), hex(0x3975B7));
        Some(frame.into_geometry())
    }
}

/// Exact painted highlight, rather than a nearest-caret guess in the white
/// margin. Only the selected row interval may initiate a move gesture.
fn hit_selection(program: &PageCanvas<'_>, bounds: Rectangle, p: Point,
                 (start, end): (EditorPosition, EditorPosition)) -> bool {
    let Some((page, x, y)) = sheet_point(program, bounds, p) else { return false };
    let m = measurer();
    let Some(page) = program.layout.pages.get(page) else { return false };
    for item in &page.items {
        let PlacedItem::Lines { block, lines } = item else { continue };
        if *block < start.block || *block > end.block { continue; }
        let Some(Block::Paragraph(paragraph)) = program.doc.blocks.get(*block) else { continue };
        for line in lines {
            if y < line.y || y > line.y + line.height { continue; }
            let from = if *block == start.block { start.offset } else { 0 };
            let to = if *block == end.block { end.offset } else { usize::MAX };
            let lo = from.max(line.start);
            let hi = to.min(line.end);
            let spans_break = to == usize::MAX && line.last_in_paragraph;
            if lo < hi || (spans_break && lo <= line.end) {
                let offsets = line_atom_offsets(paragraph, line, &m);
                let x0 = line.x + offsets[lo - line.start];
                let x1 = line.x + offsets[hi - line.start] + if spans_break { 6.0 } else { 0.0 };
                if x0 < x1 && x >= x0 && x <= x1 { return true; }
            }
        }
    }
    false
}

fn sheet_point(program: &PageCanvas<'_>, bounds: Rectangle, p: Point) -> Option<(usize, f32, f32)> {
    if p.y < PAGE_TOP_GAP { return None; }
    let (page, x, y) = program.locate(p, bounds.width);
    if page >= program.layout.pages.len() || !x.is_finite() || !y.is_finite()
        || x < 0.0 || x > program.layout.config.page_width
        || y < 0.0 || y > program.layout.config.page_height
    {
        return None;
    }
    Some((page, x, y))
}

fn valid_target(program: &PageCanvas<'_>, bounds: Rectangle, p: Point,
                (start, end): (EditorPosition, EditorPosition)) -> Option<(VisualCaret<EditorPosition>, CaretRect)> {
    let (page, x, y) = sheet_point(program, bounds, p)?;
    let m = measurer();
    // A table cell is not a paragraph destination. Never silently relocate
    // the selection to the nearest surrounding prose.
    if program.layout.pages.get(page)?.items.iter().any(|item| {
        let PlacedItem::Table { rows, .. } = item else { return false };
        rows.iter().flat_map(|row| row.cells.iter()).any(|cell|
            x >= cell.x && x <= cell.x + cell.width && y >= cell.y && y <= cell.y + cell.height)
    }) {
        return None;
    }
    let (target,rect) = program.layout.visual_position_with_rect_at(program.doc, &m, page, x, y)?;
    writer_world_core::editor::rich_selection_move_supported(program.doc,start,end,target.position)
        .then_some((target,rect))
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::{layout, widget::{self, Tree}, Layout, Shell, Widget};
    use iced::advanced::widget::operation::Scrollable;

    fn pos(block: usize, offset: usize) -> EditorPosition { EditorPosition { block, offset } }

    fn renderer() -> Renderer {
        Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT, iced::Pixels(12.)))
    }

    fn viewport_for<'a>(app: &'a App, width: f32, height: f32) -> ViewportPageCanvas<'a> {
        ViewportPageCanvas {
            revision: app.editor.document_revision(),
            program: PageCanvas { doc: app.editor.document(), layout: &app.layout, caret: None,
                selection: app.editor.selection_range(), image_handles: &app.image_handles,
                dragging: false, ctrl: false, hover: None, ink: None },
            width: Length::Fixed(width), height: Length::Fixed(height),
        }
    }

    fn press() -> Event { Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) }
    fn release() -> Event { Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) }
    fn movement(point: Point) -> Event { Event::Mouse(mouse::Event::CursorMoved { position: point }) }

    fn caret_point(app: &App, width: f32, at: EditorPosition) -> Point {
        let c = app.layout.visual_caret(app.editor.document(), &measurer(), VisualCaret::downstream(at)).unwrap();
        let (s, left) = page_geometry(width, app.layout.config.page_width);
        let stride = app.layout.config.page_height * s + SCREEN_GAP;
        Point::new(left + c.x * s, PAGE_TOP_GAP + c.page as f32 * stride + (c.y + c.height * 0.5) * s)
    }

    fn fixture() -> (tempfile::TempDir, App, i64, PathBuf, EditorPosition) {
        let td = tempfile::tempdir().unwrap();
        let path = td.path().join("rich-move.nw");
        let db = ProjectDatabase::open(&path).unwrap();
        let id = db.create_page("Три ссылки", PageKind::Page, None).unwrap();
        let html = r#"<p>0<a href="writerworld-page://7"><b>А</b></a><a href="writerworld-object://8"><i>Б</i></a><a href="https://example.com"><span style="color:#334455;">В</span></a>9</p><div data-ww-manual-page-break="1"></div><p>xy</p>"#;
        db.update_page(id, &PagePatch { content: Some(html.into()), ..Default::default() }).unwrap();
        drop(db);
        let (mut app, _) = App::new();
        let win = app.main_window_opening.unwrap();
        let _ = app.update(Message::MainWindowOpened(win));
        app.settings.recent = vec![path.to_string_lossy().to_string()];
        let _ = app.update(Message::OpenRecent(0));
        assert_eq!(app.project.as_ref().unwrap().page_id, id);
        let target = pos(app.editor.document().blocks.len()-1,1);
        assert!(app.layout.visual_caret(app.editor.document(), &measurer(), VisualCaret::downstream(target)).unwrap().page > 0);
        app.editor.set_cursor(pos(0,1),false);
        app.editor.set_cursor(pos(0,4),true);
        assert_eq!(app.editor.selected_text(),"АБВ");
        (td, app, id, path, target)
    }

    #[derive(Default)]
    struct ScrollRead(Option<iced::Vector>);
    impl widget::Operation for ScrollRead {
        fn container(&mut self, _: Option<&widget::Id>, _: Rectangle, children: &mut dyn FnMut(&mut dyn widget::Operation)) {
            children(self);
        }
        fn scrollable(&mut self, _: &mut dyn Scrollable, _: Option<&widget::Id>, _: Rectangle, _: Rectangle,
                      translation: iced::Vector) {
            self.0 = Some(translation);
        }
    }

    fn send(element: &mut Element<'_,Message>, tree: &mut Tree, node: &layout::Node, renderer: &Renderer,
            viewport: Rectangle, event: Event, cursor: mouse::Cursor) -> (event::Status,Vec<Message>) {
        let mut messages=Vec::new();
        let mut clipboard=iced::advanced::clipboard::Null;
        let mut shell=Shell::new(&mut messages);
        let status=element.as_widget_mut().on_event(tree,event,Layout::new(node),cursor,renderer,&mut clipboard,&mut shell,&viewport);
        (status,messages)
    }

    struct RestoreZoom(u32);
    impl Drop for RestoreZoom {
        fn drop(&mut self) { PAGE_ZOOM.store(self.0,std::sync::atomic::Ordering::Relaxed); }
    }

    #[test]
    fn actual_scrollable_grabs_selected_links_and_moves_them_across_pages_atomically() {
        let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        let _restore=RestoreZoom(PAGE_ZOOM.load(std::sync::atomic::Ordering::Relaxed));
        PAGE_ZOOM.store(100,std::sync::atomic::Ordering::Relaxed);
        let (_td,mut app,id,path,target)=fixture();
        let original=app.editor.document().clone();
        let revision=app.editor.document_revision();
        let width=900.0;
        let size=Size::new(width,600.0);
        let viewport=Rectangle::with_size(size);
        let scale=page_geometry(width,app.layout.config.page_width).0;
        let stride=app.layout.config.page_height*scale+SCREEN_GAP;
        let height=PAGE_TOP_GAP+app.layout.pages.len() as f32*stride+SCREEN_PAD;
        let src=caret_point(&app,width,pos(0,2));
        let target_absolute=caret_point(&app,width,target);
        let msg = {
            let mut element:Element<'_,Message>=scrollable(Element::new(viewport_for(&app,width,height)))
                .width(Length::Fill).height(Length::Fill).into();
            let renderer=renderer();
            let mut tree=Tree::new(element.as_widget());
            let node=element.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(size,size));
            let (status,messages)=send(&mut element,&mut tree,&node,&renderer,viewport,press(),mouse::Cursor::Available(src));
            assert_eq!(status,event::Status::Captured);
            assert!(messages.is_empty(),"selection must not collapse on press");
            let moving=Point::new(src.x+20.,src.y+3.);
            let (status,messages)=send(&mut element,&mut tree,&node,&renderer,viewport,movement(moving),mouse::Cursor::Available(moving));
            assert_eq!(status,event::Status::Captured);
            assert!(messages.is_empty(),"no mutation before drop");
            let (status,messages)=send(&mut element,&mut tree,&node,&renderer,viewport,
                Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:-stride}}),
                mouse::Cursor::Available(moving));
            assert_eq!(status,event::Status::Captured);
            assert!(messages.is_empty(),"wheel scroll should not edit the manuscript");
            let mut op=ScrollRead::default();
            element.as_widget().operate(&mut tree,Layout::new(&node),&renderer,&mut op);
            let translation=op.0.expect("actual scrollable state");
            assert!(translation.y>0.0);
            let target_screen=target_absolute-translation;
            assert!(viewport.contains(target_screen),"cross-page target not visible: {target_screen:?}");
            let (status,messages)=send(&mut element,&mut tree,&node,&renderer,viewport,movement(target_screen),mouse::Cursor::Available(target_screen));
            assert_eq!(status,event::Status::Captured);
            assert!(messages.is_empty());
            let (status,mut messages)=send(&mut element,&mut tree,&node,&renderer,viewport,release(),mouse::Cursor::Available(target_screen));
            assert_eq!(status,event::Status::Captured);
            assert_eq!(messages.len(),1);
            let msg=messages.pop().unwrap();
            assert!(matches!(msg,Message::MoveRichSelection { revision:r,source,target:t }
                if r==revision && source==(pos(0,1),pos(0,4)) && t==target),"{msg:?}");
            msg
        };
        let _=app.update(msg.clone());
        assert_eq!(app.editor.selected_text(),"АБВ");
        assert_eq!(app.editor.selection_range(),Some((target,pos(target.block,4))));
        let rich=app.editor.document().clone();
        let Block::Paragraph(original_source)=&original.blocks[0] else { panic!() };
        let Block::Paragraph(moved_target)=&rich.blocks[target.block] else { panic!() };
        // Exact typed runs retain all three addresses, bold/italic/color, and
        // text order; not a new flattened link or a clipboard reconstruction.
        assert_eq!(&moved_target.inlines[1..4],&original_source.inlines[1..4]);
        assert_eq!(rich.plain_text().replace('\n',""),"09xАБВy");
        assert!(app.editor_dirty_since.is_some());
        // Replaying the same queued input must be rejected by revision/range.
        let _=app.update(msg);
        assert_eq!(app.editor.document(),&rich);
        assert!(app.save_all_now());
        assert_eq!(ProjectDatabase::open(&path).unwrap().get_page(id).unwrap().unwrap().content,rich.to_html());
        let win=app.main_window_id.unwrap();
        let _=app.update(Message::Key(win,Key::Character("z".into()),Modifiers::CTRL,None));
        assert_eq!(app.editor.document(),&original);
        assert_eq!(app.editor.selection_range(),Some((pos(0,1),pos(0,4))));
        assert!(!app.editor.can_undo(),"a whole move is one undo step");
        assert!(app.save_all_now());
        assert_eq!(ProjectDatabase::open(&path).unwrap().get_page(id).unwrap().unwrap().content,original.to_html());
    }

    #[test]
    fn actual_widget_cancels_inside_outside_gap_escape_focus_loss_and_stale_selection() {
        let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        let _restore=RestoreZoom(PAGE_ZOOM.load(std::sync::atomic::Ordering::Relaxed));
        PAGE_ZOOM.store(100,std::sync::atomic::Ordering::Relaxed);
        let (_td,app,_id,_path,_target)=fixture();
        let width=900.0;
        let (scale,left)=page_geometry(width,app.layout.config.page_width);
        let stride=app.layout.config.page_height*scale+SCREEN_GAP;
        let height=PAGE_TOP_GAP+app.layout.pages.len() as f32*stride+SCREEN_PAD;
        let viewport=Rectangle::with_size(Size::new(width,height));
        let src=caret_point(&app,width,pos(0,2));
        let valid=caret_point(&app,width,pos(0,5));
        let gap=Point::new(left+30.,PAGE_TOP_GAP+app.layout.config.page_height*scale+SCREEN_GAP/2.);
        let renderer=renderer();
        let node=layout::Node::new(viewport.size());
        for case in 0..6 {
            let mut element=Element::new(viewport_for(&app,width,height));
            let mut tree=Tree::new(element.as_widget());
            let s=|el: &mut Element<'_,Message>,tr:&mut Tree,event,cursor| send(el,tr,&node,&renderer,viewport,event,cursor);
            assert_eq!(s(&mut element,&mut tree,press(),mouse::Cursor::Available(src)).0,event::Status::Captured);
            assert!(s(&mut element,&mut tree,movement(valid),mouse::Cursor::Available(valid)).1.is_empty());
            assert!(tree.state.downcast_ref::<PointerState>().drag.unwrap().preview.is_some());
            let cursor=match case {
                0 => mouse::Cursor::Available(src),
                1 => mouse::Cursor::Unavailable,
                2 => mouse::Cursor::Available(gap),
                3 => {
                    let escape=Event::Keyboard(keyboard::Event::KeyPressed {
                        key:Key::Named(Named::Escape),modified_key:Key::Named(Named::Escape),
                        physical_key:keyboard::key::Physical::Code(keyboard::key::Code::Escape),
                        location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:None,
                    });
                    assert!(s(&mut element,&mut tree,escape,mouse::Cursor::Available(valid)).1.is_empty());
                    mouse::Cursor::Available(valid)
                }
                4 => {
                    assert!(s(&mut element,&mut tree,Event::Window(iced::window::Event::Unfocused),mouse::Cursor::Available(valid)).1.is_empty());
                    mouse::Cursor::Available(valid)
                }
                _ => {
                    // Tree survives a view rebuild, but the revision doesn't.
                    let mut replacement=viewport_for(&app,width,height);
                    replacement.revision=replacement.revision.wrapping_add(1);
                    element=Element::new(replacement);
                    element.as_widget().diff(&mut tree);
                    mouse::Cursor::Available(valid)
                }
            };
            let (_,messages)=s(&mut element,&mut tree,release(),cursor);
            assert!(messages.is_empty(),"invalid drop committed for case {case}: {messages:?}");
            assert!(tree.state.downcast_ref::<PointerState>().drag.is_none());
            assert!(!tree.state.downcast_ref::<PointerState>().selecting);
        }
        let mut element=Element::new(viewport_for(&app,width,height));
        let mut tree=Tree::new(element.as_widget());
        let (_,messages)=send(&mut element,&mut tree,&node,&renderer,viewport,press(),mouse::Cursor::Available(src));
        assert!(messages.is_empty());
        let (_,messages)=send(&mut element,&mut tree,&node,&renderer,viewport,release(),mouse::Cursor::Available(src));
        assert!(matches!(messages.as_slice(),[Message::Click{..}]),"plain click still collapses selection");
        let outside=caret_point(&app,width,pos(0,0));
        let (_,messages)=send(&mut element,&mut tree,&node,&renderer,viewport,press(),mouse::Cursor::Available(outside));
        assert!(matches!(messages.as_slice(),[Message::Click{..}]));
        let (_,messages)=send(&mut element,&mut tree,&node,&renderer,viewport,movement(valid),mouse::Cursor::Available(valid));
        assert!(matches!(messages.as_slice(),[Message::DragSelect{..}]),"ordinary drag selection restored");
        assert_eq!(app.editor.selected_text(),"АБВ");
        assert!(!app.editor.can_undo(),"no UI-only gesture changed document");
    }
}
