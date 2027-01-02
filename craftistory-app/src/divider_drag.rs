//! Give panel splitters exclusive pointer input and end lost header drags.
//! Iced 0.13 PaneGrid forwards the divider press to all child widgets even
//! after entering Action::Resizing. The grab band overlaps the editor's
//! scrollbar, so the same press can also start a scrollbar drag.
use super::*;
use iced::advanced::{layout, overlay, renderer, widget::{self, tree, Tree}, Clipboard, Layout, Shell, Widget};

pub(super) const GRID_SPACING: f32 = 1.0;
pub(super) const GRID_RESIZE_LEEWAY: f32 = 8.0;

enum Kind<'a> {
    Grid(&'a pane_grid::State<PaneKind>),
    Compact { pages: bool, world: bool },
    HeaderRoot { grid_active: bool },
}

struct DividerGuard<'a> {
    content: Element<'a, Message>,
    kind: Kind<'a>,
}

#[derive(Default)]
struct GuardState {
    compact_dragging: bool,
}

pub(super) fn grid<'a>(content: Element<'a, Message>, panes: &'a pane_grid::State<PaneKind>) -> Element<'a, Message> {
    Element::new(DividerGuard { content, kind: Kind::Grid(panes) })
}

pub(super) fn compact<'a>(content: Element<'a, Message>, pages: bool, world: bool) -> Element<'a, Message> {
    if !pages && !world { return content; }
    Element::new(DividerGuard { content, kind: Kind::Compact { pages, world } })
}

/// The main-view boundary sees releases even when a Stack overlay consumes
/// them before the PaneGrid child. It never replaces a valid native drop.
pub(super) fn header_root(content: Element<'_, Message>, grid_active: bool) -> Element<'_, Message> {
    Element::new(DividerGuard { content, kind: Kind::HeaderRoot { grid_active } })
}

fn press(event: &Event) -> bool {
    matches!(event, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        | Event::Touch(iced::touch::Event::FingerPressed { .. }))
}

fn release(event: &Event) -> bool {
    matches!(event, Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
        | Event::Touch(iced::touch::Event::FingerLifted { .. } | iced::touch::Event::FingerLost { .. }))
}

fn movement(event: &Event) -> bool {
    matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. })
        | Event::Touch(iced::touch::Event::FingerMoved { .. }))
}

fn wheel(event: &Event) -> bool {
    matches!(event, Event::Mouse(mouse::Event::WheelScrolled { .. }))
}

fn cancel(event: &Event) -> bool {
    matches!(event, Event::Window(iced::window::Event::Unfocused))
        || matches!(event, Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(Named::Escape), .. }))
}

fn header_input_lost(event: &Event) -> bool {
    cancel(event) || matches!(event,
        Event::Mouse(mouse::Event::CursorLeft)
        | Event::Touch(iced::touch::Event::FingerLost { .. }))
}

/// Each PaneGrid Content in the application has a title bar and body. Iced
/// 0.13 TitleBar lays out its visible controls alongside its padded label.
/// Use these real bounds, not a guessed width or a special-case button ID.
fn over_title_controls(layout: Layout<'_>, cursor: mouse::Cursor) -> bool {
    layout.children().any(|pane| {
        let mut children = pane.children();
        let Some(title) = children.next() else { return false; };
        if children.next().is_none() || !cursor.is_over(title.bounds()) {
            return false;
        }
        let Some(padded) = title.children().next() else { return false; };
        padded.children().skip(1).any(|control| cursor.is_over(control.bounds()))
    })
}

/// Clear only a picked PaneGrid title drag. Split resize, text selection and
/// other independent mouse states must not be reset by this boundary.
fn find_grid_action(tree: &mut Tree) -> Option<&mut pane_grid::state::Action> {
    if tree.tag == tree::Tag::of::<pane_grid::state::Action>() {
        return Some(tree.state.downcast_mut::<pane_grid::state::Action>());
    }
    // There is one grid in the main view. Stop at it without traversing
    // thousands of editor/sidebar descendants or later Stack layers.
    tree.children.iter_mut().find_map(find_grid_action)
}

fn cancel_picked_headers(tree: &mut Tree, shell: &mut Shell<'_, Message>) -> bool {
    if let Some(action) = find_grid_action(tree) {
        if let Some((pane, _)) = action.picked_pane() {
            *action = pane_grid::state::Action::Idle;
            shell.publish(Message::PaneDragged(pane_grid::DragEvent::Canceled { pane }));
            return true;
        }
    }
    false
}

impl Widget<Message, Theme, Renderer> for DividerGuard<'_> {
    fn tag(&self) -> tree::Tag { tree::Tag::of::<GuardState>() }
    fn state(&self) -> tree::State { tree::State::new(GuardState::default()) }
    fn children(&self) -> Vec<Tree> { vec![Tree::new(self.content.as_widget())] }
    fn diff(&self, tree: &mut Tree) {
        if matches!(self.kind, Kind::Grid(_)) {
            tree.state.downcast_mut::<GuardState>().compact_dragging = false;
        }
        tree.diff_children(&[self.content.as_widget()]);
    }
    fn size(&self) -> Size<Length> { self.content.as_widget().size() }
    fn size_hint(&self) -> Size<Length> { self.content.as_widget().size_hint() }
    fn layout(&self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget().layout(&mut tree.children[0], renderer, limits)
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }
    fn operate(&self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn widget::Operation) {
        self.content.as_widget().operate(&mut tree.children[0], layout, renderer, operation);
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }
    fn overlay<'a>(&'a mut self, tree: &'a mut Tree, layout: Layout<'_>, renderer: &Renderer, translation: iced::Vector) -> Option<overlay::Element<'a, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, translation)
    }

    fn on_event(&mut self, tree: &mut Tree, event: Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, Message>, viewport: &Rectangle) -> event::Status {
        let child = &mut tree.children[0];
        let bounds = layout.bounds();
        match self.kind {
            Kind::Grid(panes) => {
                // Use the real PaneGrid action/tree and its public split geometry.
                // Keep exactly its original spacing, grab band and ratio calculation.
                let action = child.state.downcast_mut::<pane_grid::state::Action>();
                if let Some((pane, _)) = action.picked_pane() {
                    let invalid_release = release(&event)
                        && (!cursor.is_over(bounds) || !cursor.is_over(*viewport)
                            || over_title_controls(layout, cursor)
                            || matches!(event, Event::Touch(iced::touch::Event::FingerLost { .. })));
                    if header_input_lost(&event) || invalid_release || press(&event) {
                        *action = pane_grid::state::Action::Idle;
                        shell.publish(Message::PaneDragged(pane_grid::DragEvent::Canceled { pane }));
                        if invalid_release {
                            // Clear child pressed flags without clicking a control
                            // underneath the released header. Never turn a release
                            // outside the grid into Iced's axis-only edge drop.
                            let _ = self.content.as_widget_mut().on_event(child, event, layout, mouse::Cursor::Unavailable, renderer, clipboard, shell, viewport);
                            return event::Status::Captured;
                        }
                        // A fresh press after a lost release may be a real button
                        // click (or a new drag). Route it normally below.
                    }
                }
                if let Some((split, _)) = action.picked_split() {
                    if cancel(&event) {
                        *action = pane_grid::state::Action::Idle;
                    } else if release(&event) {
                        // Deliver the release to clear any child pointer state.
                        let _ = self.content.as_widget_mut().on_event(child, event, layout, cursor, renderer, clipboard, shell, viewport);
                        return event::Status::Captured;
                    } else if wheel(&event) || press(&event) {
                        return event::Status::Captured;
                    } else if movement(&event) {
                        let splits = panes.layout().split_regions(GRID_SPACING, bounds.size());
                        if let (Some((axis, region, _)), Some(position)) = (splits.get(&split), cursor.position()) {
                            let ratio = match axis {
                                pane_grid::Axis::Horizontal => (position.y - bounds.y - region.y) / region.height,
                                pane_grid::Axis::Vertical => (position.x - bounds.x - region.x) / region.width,
                            }.clamp(0.1, 0.9);
                            shell.publish(Message::PaneResized(pane_grid::ResizeEvent { split, ratio }));
                        }
                        // A resize movement belongs to the splitter, not to an editor
                        // scrollbar, textbox, button or any other child drag.
                        return event::Status::Captured;
                    }
                } else if press(&event) && action.picked_pane().is_none() && panes.maximized().is_none() {
                    if let Some(position) = cursor.position_over(bounds) {
                        let relative = Point::new(position.x - bounds.x, position.y - bounds.y);
                        let splits = panes.layout().split_regions(GRID_SPACING, bounds.size());
                        if let Some((&split, &(axis, region, ratio))) = splits.iter().find(|(_, (axis, region, ratio))|
                            axis.split_line_bounds(*region, *ratio, GRID_SPACING + GRID_RESIZE_LEEWAY).contains(relative))
                        {
                            *action = pane_grid::state::Action::Resizing { split, axis };
                            // Crucial: do not send the same press to the overlapping
                            // editor scrollbar. The divider owns it from the start.
                            return event::Status::Captured;
                        }
                    }
                }
            }
            Kind::HeaderRoot { grid_active } => {
                // In Iced the tree can retain a drag when an overlay handles
                // release before the PaneGrid. End a stale pick on input loss
                // or on the next fresh press, then route the actual event.
                if grid_active && (header_input_lost(&event) || press(&event)) {
                    cancel_picked_headers(child, shell);
                }
                let is_release = release(&event);
                let status = self.content.as_widget_mut().on_event(child, event, layout, cursor, renderer, clipboard, shell, viewport);
                // A normal PaneGrid drop has already finished and its action
                // is Idle. Only cancel a pick still present after release.
                if grid_active && is_release && cancel_picked_headers(child, shell) {
                    return event::Status::Captured;
                }
                return status;
            }
            Kind::Compact { pages, world } => {
                let state = tree.state.downcast_mut::<GuardState>();
                if state.compact_dragging {
                    if wheel(&event) { return event::Status::Captured; }
                    if release(&event) || cancel(&event) {
                        state.compact_dragging = false;
                        // Mouse release already has a global SplitEnd subscription.
                        // Touch release/loss and focus/Escape also abort the compact
                        // drag, without changing unrelated page/link drag state.
                        if !matches!(event, Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))) {
                            shell.publish(Message::SplitCancel);
                        }
                    }
                } else if press(&event) {
                    let is_handle = layout.children().enumerate().any(|(index, child)|
                        ((pages && index == 1) || (world && index == 1 + 2 * usize::from(pages)))
                        && cursor.is_over(child.bounds()));
                    state.compact_dragging = is_handle;
                }
            }
        }
        self.content.as_widget_mut().on_event(child, event, layout, cursor, renderer, clipboard, shell, viewport)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::widget::operation::Scrollable;

    #[derive(Debug, Clone, Copy)]
    struct ScrollInfo {
        bounds: Rectangle,
        content: Rectangle,
        translation: iced::Vector,
    }

    struct ReadScroll(Option<ScrollInfo>,widget::Id);
    impl widget::Operation for ReadScroll {
        fn container(&mut self, _: Option<&widget::Id>, _: Rectangle, children: &mut dyn FnMut(&mut dyn widget::Operation)) {
            children(self);
        }
        fn scrollable(&mut self, _: &mut dyn Scrollable, id: Option<&widget::Id>, bounds: Rectangle, content: Rectangle, translation: iced::Vector) {
            if id == Some(&self.1) {
                assert!(self.0.is_none(), "multiple editor scrollables");
                self.0 = Some(ScrollInfo { bounds, content, translation });
            }
        }
    }

    fn renderer() -> Renderer {
        Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT, iced::Pixels(12.)))
    }

    fn read(element: &Element<'_, Message>, tree: &mut Tree, node: &layout::Node, renderer: &Renderer, editor:scrollable::Id) -> ScrollInfo {
        let mut op = ReadScroll(None,editor.into());
        element.as_widget().operate(tree, Layout::new(node), renderer, &mut op);
        op.0.expect("actual manuscript scrollable")
    }

    fn send(element: &mut Element<'_, Message>, tree: &mut Tree, node: &layout::Node, renderer: &Renderer, size: Size, event: Event, position: Point) -> (event::Status, Vec<Message>) {
        let mut messages = Vec::new();
        let mut clipboard = iced::advanced::clipboard::Null;
        let mut shell = Shell::new(&mut messages);
        let status = element.as_widget_mut().on_event(tree, event, Layout::new(node), mouse::Cursor::Available(position), renderer, &mut clipboard, &mut shell, &Rectangle::with_size(size));
        (status, messages)
    }

    fn stock_grid(panes: &pane_grid::State<PaneKind>) -> Element<'_, Message> {
        pane_grid::PaneGrid::new(panes, |_, kind, _| {
            let body: Element<'_, Message> = match kind {
                PaneKind::Editor => scrollable(container(text("Длинная рукопись")).width(Length::Fill).height(Length::Fixed(5000.)))
                    .id(scrollable::Id::new("editor")).width(Length::Fill).height(Length::Fill).into(),
                _ => container(text("Мир")).width(Length::Fill).height(Length::Fill).into(),
            };
            pane_grid::Content::new(body)
        }).spacing(GRID_SPACING).on_resize(GRID_RESIZE_LEEWAY, Message::PaneResized).width(Length::Fill).height(Length::Fill).into()
    }

    #[test]
    fn stock_iced_pane_grid_reproduces_overlapping_scrollbar_and_divider_press() {
        let panes = pane_grid::State::with_configuration(pane_grid::Configuration::Split {
            axis: pane_grid::Axis::Vertical, ratio: 0.65,
            a: Box::new(pane_grid::Configuration::Pane(PaneKind::Editor)),
            b: Box::new(pane_grid::Configuration::Pane(PaneKind::World)),
        });
        let renderer = renderer();
        let size = Size::new(1000., 500.);
        for guarded in [false, true] {
            let stock = stock_grid(&panes);
            let mut element = if guarded { grid(stock, &panes) } else { stock };
            let mut tree = Tree::new(element.as_widget());
            let node = element.as_widget().layout(&mut tree, &renderer, &layout::Limits::new(size,size));
            let original = read(&element, &mut tree, &node, &renderer,scrollable::Id::new("editor"));
            let grab = Point::new(original.bounds.x + original.bounds.width - 2., original.bounds.y + 400.);
            let (status, _) = send(&mut element, &mut tree, &node, &renderer, size,
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), grab);
            assert_eq!(status, event::Status::Captured);
            let pressed = read(&element, &mut tree, &node, &renderer,scrollable::Id::new("editor"));
            let position = Point::new(grab.x+30.,grab.y-100.);
            let (status, messages) = send(&mut element, &mut tree, &node, &renderer, size,
                Event::Mouse(mouse::Event::CursorMoved { position }), position);
            assert_eq!(status,event::Status::Captured);
            assert!(messages.iter().any(|message| matches!(message, Message::PaneResized(_))), "{messages:?}");
            let moved = read(&element, &mut tree, &node, &renderer,scrollable::Id::new("editor"));
            if guarded {
                assert_eq!(pressed.translation, original.translation);
                assert_eq!(moved.translation, original.translation);
            } else {
                assert_ne!(pressed.translation, original.translation, "the unguarded Iced overlapping press must reproduce the jump");
                assert_ne!(moved.translation, pressed.translation, "the unguarded Iced overlapping drag must reproduce scrolling");
            }
            eprintln!("stock={:} original={:?} pressed={:?} moved={:?}", !guarded, original.translation, pressed.translation, moved.translation);
        }
    }

    fn actual_info(app: &App, tree: &mut Tree, renderer: &Renderer, size: Size) -> ScrollInfo {
        let element = app.main_view();
        tree.diff(element.as_widget());
        let node = element.as_widget().layout(tree, renderer, &layout::Limits::new(size,size));
        read(&element, tree, &node, renderer,app.manuscript_scroll_id())
    }

    fn actual_event(app: &mut App, tree: &mut Tree, renderer: &Renderer, size: Size, event: Event, position: Point) -> (event::Status, Vec<Message>) {
        let (status, messages) = {
            let mut element = app.main_view();
            tree.diff(element.as_widget());
            let node = element.as_widget().layout(tree, renderer, &layout::Limits::new(size,size));
            send(&mut element, tree, &node, renderer, size, event, position)
        };
        for message in &messages {
            let _ = app.update(message.clone());
        }
        (status, messages)
    }

    fn wheel_event(delta: mouse::ScrollDelta) -> Event { Event::Mouse(mouse::Event::WheelScrolled { delta }) }

    fn fixture() -> (tempfile::TempDir, App, Size, iced::window::Id) {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("divider.nw");
        let db = ProjectDatabase::open(&path).unwrap();
        let page = db.create_page("Длинная глава", PageKind::Page, None).unwrap();
        let html = format!("<h1>Глава</h1>{}", "<p>Русская строка. Длинный текст, проверка прокрутки.</p>".repeat(700));
        db.update_page(page, &PagePatch{content:Some(html), ..Default::default()}).unwrap();
        drop(db);
        let (mut app, _) = App::new();
        app.settings.tools_position = "top".into();
        app.show_pages = true;
        app.show_world = true;
        let win = app.main_window_opening.unwrap();
        let _ = app.update(Message::MainWindowOpened(win));
        app.settings.recent = vec![path.to_string_lossy().to_string()];
        let _ = app.update(Message::OpenRecent(path.to_path_buf()));
        assert_eq!(app.project.as_ref().unwrap().page_id, page);
        assert!(app.layout.page_count()>8);
        let size = Size::new(1920.,900.);
        let _ = app.update(Message::WindowResized(win,size.width,size.height));
        (temp, app, size, win)
    }

    #[test]
    fn real_editor_divider_drag_blocks_scroll_and_zoom_only_until_release_or_cancel() {
        let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        struct Restore(u32);
        impl Drop for Restore { fn drop(&mut self) { PAGE_ZOOM.store(self.0,std::sync::atomic::Ordering::Relaxed); } }
        let _restore=Restore(PAGE_ZOOM.load(std::sync::atomic::Ordering::Relaxed));
        let (_temp, mut app, size, win) = fixture();
        let renderer = renderer();
        // Both actual PaneGrid dividers, and both one-sidebar compact handles.
        for (pages, world, right, focus_loss) in [
            (true,true,true,false), (true,true,true,true), (true,true,false,false),
            (true,false,false,false), (false,true,true,true),
        ] {
            PAGE_ZOOM.store(100,std::sync::atomic::Ordering::Relaxed);
            app.show_pages=pages; app.show_world=world;
            app.modifiers=Modifiers::empty();
            app.drag_split=None;
            let mut tree=Tree::empty();
            let original = actual_info(&app,&mut tree,&renderer,size);
            assert!(original.content.height>3.*original.bounds.height);
            let (_, messages) = actual_event(&mut app,&mut tree,&renderer,size,
                wheel_event(mouse::ScrollDelta::Pixels{x:0.,y:-300.}),original.bounds.center());
            assert!(!messages.iter().any(|m| matches!(m, Message::PageZoom(_))));
            let before = actual_info(&app,&mut tree,&renderer,size);
            assert_eq!(before.translation.y,300.);
            let x = if pages && world {
                if right { before.bounds.x+before.bounds.width-2. } else { before.bounds.x+1. }
            } else if right { before.bounds.x+before.bounds.width+3. } else { before.bounds.x-3. };
            let grab=Point::new(x,before.bounds.y+before.bounds.height*0.8);
            let (status, press_messages) = actual_event(&mut app,&mut tree,&renderer,size,
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),grab);
            assert_eq!(status,event::Status::Captured);
            if !(pages && world) {
                assert!(press_messages.iter().any(|m| matches!(m,Message::SplitStart(_))),"{press_messages:?}");
                assert!(app.drag_split.is_some());
            }
            let pressed = actual_info(&app,&mut tree,&renderer,size);
            assert_eq!(pressed.translation,before.translation,"press on the divider must not grab the scrollbar");
            // First wheel arrives immediately after press without any movement,
            // then again with explicit Control and both kinds of wheel delta.
            for ctrl in [false,true] {
                let _ = app.update(Message::ModifiersChanged(win, if ctrl { Modifiers::CTRL } else { Modifiers::empty() }));
                for delta in [
                    mouse::ScrollDelta::Lines{x:0.,y:-1.},mouse::ScrollDelta::Lines{x:0.,y:1.},
                    mouse::ScrollDelta::Pixels{x:0.,y:-96.},mouse::ScrollDelta::Pixels{x:0.,y:96.},
                ] {
                    let center = actual_info(&app,&mut tree,&renderer,size).bounds.center();
                    let (status,messages)=actual_event(&mut app,&mut tree,&renderer,size,wheel_event(delta),center);
                    assert_eq!(status,event::Status::Captured);
                    assert!(!messages.iter().any(|m|matches!(m,Message::PageZoom(_))),"{messages:?}");
                    assert_eq!(actual_info(&app,&mut tree,&renderer,size).translation,before.translation);
                    assert_eq!(page_zoom_percent(),100);
                }
            }
            // Rebuild the real view after both directions of divider resize.
            for dx in [-70., 95.] {
                let position=Point::new(grab.x+dx,grab.y-100.);
                let (status,messages)=actual_event(&mut app,&mut tree,&renderer,size,
                    Event::Mouse(mouse::Event::CursorMoved{position}),position);
                if pages && world {
                    assert_eq!(status,event::Status::Captured);
                    assert!(messages.iter().any(|m|matches!(m,Message::PaneResized(_))),"{messages:?}");
                    assert!(app.pane_width(PaneKind::Editor).unwrap() >= FORMAT_TOOLBAR_WIDTH);
                } else {
                    // Compact divider uses the existing global pointer subscription.
                    let _=app.update(Message::PointerMoved{window_id:win,x:position.x,y:position.y});
                }
                let after=actual_info(&app,&mut tree,&renderer,size);
                assert_eq!(after.translation,before.translation,"scroll changed during resize");
                let (status,messages)=actual_event(&mut app,&mut tree,&renderer,size,
                    wheel_event(mouse::ScrollDelta::Pixels{x:0.,y:125.}),after.bounds.center());
                assert_eq!(status,event::Status::Captured);assert!(!messages.iter().any(|m|matches!(m,Message::PageZoom(_))));
                assert_eq!(actual_info(&app,&mut tree,&renderer,size).translation,before.translation);
            }
            let after=actual_info(&app,&mut tree,&renderer,size);
            if focus_loss {
                let _=actual_event(&mut app,&mut tree,&renderer,size,Event::Window(iced::window::Event::Unfocused),after.bounds.center());
            } else {
                let _=actual_event(&mut app,&mut tree,&renderer,size,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),after.bounds.center());
                let _=app.update(Message::SplitEnd(win));
            }
            assert!(app.drag_split.is_none());
            let _=app.update(Message::ModifiersChanged(win, Modifiers::empty()));
            let after=actual_info(&app,&mut tree,&renderer,size);
            let (_,messages)=actual_event(&mut app,&mut tree,&renderer,size,wheel_event(mouse::ScrollDelta::Lines{x:0.,y:-1.}),after.bounds.center());
            assert!(!messages.iter().any(|m|matches!(m,Message::PageZoom(_))));
            let resumed=actual_info(&app,&mut tree,&renderer,size);
            assert_eq!(resumed.translation.y, before.translation.y+60.,"normal scroll must resume immediately");
            // Clear Iced's normal ongoing scroll transaction and show the
            // pre-existing Ctrl+wheel page zoom still works outside a drag.
            let _=actual_event(&mut app,&mut tree,&renderer,size,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),resumed.bounds.center());
            let _=app.update(Message::ModifiersChanged(win,Modifiers::CTRL));
            let (_,messages)=actual_event(&mut app,&mut tree,&renderer,size,wheel_event(mouse::ScrollDelta::Lines{x:0.,y:1.}),resumed.bounds.center());
            assert!(messages.iter().any(|m|matches!(m,Message::PageZoom(10))),"{messages:?}");
            assert_eq!(page_zoom_percent(),110);
            eprintln!("actual pages={pages} world={world} right={right} focus_loss={focus_loss}: offset {} held through press/move/wheel, resumed {}, zoom {}",before.translation.y,resumed.translation.y,page_zoom_percent());
        }
    }

    fn escape_event() -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape), modified_key: Key::Named(Named::Escape),
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Escape),
            location: keyboard::Location::Standard, modifiers: Modifiers::empty(), text: None,
        })
    }

    fn header_pick_point(pane: Layout<'_>) -> Point {
        let title = pane.children().next().unwrap();
        let padded = title.children().next().unwrap();
        let mut children = padded.children();
        let label = children.next().unwrap().bounds();
        let right = children.next().map(|c| c.bounds().x).unwrap_or(padded.bounds().x+padded.bounds().width);
        assert!(right > label.x+label.width+5., "no blank header area in {title:?}");
        Point::new((label.x+label.width+right)/2., title.bounds().center_y())
    }

    fn stock_title_grid(panes: &pane_grid::State<PaneKind>) -> Element<'_, Message> {
        pane_grid::PaneGrid::new(panes, |_, kind, _| {
            let body = container(text("Панель")).width(Length::Fill).height(Length::Fill);
            let mut title = pane_grid::TitleBar::new(text("Заголовок")).padding([6,8]);
            if *kind == PaneKind::World {
                let controls: Element<'_, Message> = button(text("Кнопка")).on_press(Message::Noop).into();
                title = title.controls(controls).always_show_controls();
            }
            pane_grid::Content::new(body).title_bar(title)
        }).spacing(GRID_SPACING).on_resize(GRID_RESIZE_LEEWAY,Message::PaneResized)
            .on_drag(Message::PaneDragged).width(Length::Fill).height(Length::Fill).into()
    }

    fn picked(tree: &mut Tree) -> Option<pane_grid::Pane> {
        find_grid_action(tree).and_then(|action| action.picked_pane().map(|(pane,_)|pane))
    }

    #[test]
    fn stock_iced_header_drag_sticks_after_input_loss_and_swallowed_release_fixed_at_root() {
        let panes = pane_grid::State::with_configuration(pane_grid::Configuration::Split {
            axis: pane_grid::Axis::Vertical, ratio: 0.6,
            a: Box::new(pane_grid::Configuration::Pane(PaneKind::Editor)),
            b: Box::new(pane_grid::Configuration::Pane(PaneKind::World)),
        });
        let renderer=renderer();
        let size=Size::new(1000.,500.);
        for intercepted_release in [false,true] {
            for guarded in [false,true] {
                let stock=stock_title_grid(&panes);
                let body=if guarded { grid(stock,&panes) } else { stock };
                let body=if intercepted_release {
                    Stack::with_children(vec![body, mouse_area(container(text("")).width(Length::Fill).height(Length::Fill))
                        .on_release(Message::Noop).into()]).into()
                } else { body };
                let mut element=if guarded { header_root(body,true) } else { body };
                let mut tree=Tree::new(element.as_widget());
                let node=element.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(size,size));
                let grid_layout=if intercepted_release { Layout::new(&node).children().next().unwrap() } else { Layout::new(&node) };
                let editor=panes.iter().position(|(_,kind)| *kind==PaneKind::Editor).unwrap();
                let start=header_pick_point(grid_layout.children().nth(editor).unwrap());
                let (_,messages)=send(&mut element,&mut tree,&node,&renderer,size,
                    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),start);
                assert!(messages.iter().any(|m| matches!(m,Message::PaneDragged(pane_grid::DragEvent::Picked{..}))),"{messages:?}");
                assert!(picked(&mut tree).is_some());
                let target=Point::new(800.,300.);
                let _=send(&mut element,&mut tree,&node,&renderer,size,Event::Mouse(mouse::Event::CursorMoved{position:target}),target);
                let termination=if intercepted_release { Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) }
                    else { Event::Window(iced::window::Event::Unfocused) };
                let (_,messages)=send(&mut element,&mut tree,&node,&renderer,size,termination,target);
                assert_eq!(picked(&mut tree).is_some(),!guarded,"guarded={guarded} overlay={intercepted_release}");
                if guarded {
                    assert!(messages.iter().any(|m| matches!(m,Message::PaneDragged(pane_grid::DragEvent::Canceled{..}))),"{messages:?}");
                    assert!(!messages.iter().any(|m| matches!(m,Message::PaneDragged(pane_grid::DragEvent::Dropped{..}))));
                }
                if intercepted_release { assert!(messages.iter().any(|m| matches!(m,Message::Noop))); }
                eprintln!("header root guarded={guarded} overlay_release={intercepted_release} stuck={}",picked(&mut tree).is_some());
            }
        }
    }

    #[derive(Debug,Clone)]
    struct ActualHeader {
        pane: Rectangle,
        blank: Point,
        controls: Vec<Rectangle>,
    }
    fn find_real_grid(l: Layout<'_>) -> Option<Layout<'_>> {
        let children:Vec<_>=l.children().collect();
        if l.bounds().width>=1400. && l.bounds().height>=500. && children.len()==3 &&
            children.iter().all(|pane| {
                let c:Vec<_>=pane.children().collect();
                c.len()==2 && c[0].bounds().height>=20. && c[0].bounds().height<=60. && c[1].bounds().height>=300.
            }) {
            Some(l)
        } else {
            children.into_iter().find_map(find_real_grid)
        }
    }
    fn actual_headers(app: &App, tree: &mut Tree, renderer: &Renderer, size: Size) -> HashMap<PaneKind,ActualHeader> {
        let element=app.main_view();
        tree.diff(element.as_widget());
        let node=element.as_widget().layout(tree,renderer,&layout::Limits::new(size,size));
        let layout=find_real_grid(Layout::new(&node)).expect("actual application PaneGrid layout");
        let mut result=HashMap::new();
        for ((_,kind),pane) in app.panes.iter().zip(layout.children()) {
            let title=pane.children().next().unwrap();
            let padded=title.children().next().unwrap();
            let mut controls=Vec::new();
            if let Some(full)=padded.children().nth(1) {
                let label=padded.children().next().unwrap().bounds();
                assert!((label.x-padded.bounds().x).abs()<0.1,"{kind:?} identity is not left-aligned: {label:?}");
                assert!(label.x+label.width<=full.bounds().x+0.1,"title overlaps controls");
                if *kind==PaneKind::Pages {
                    controls.extend(full.children().map(|c|c.bounds()));
                } else { controls.push(full.bounds()); }
            }
            result.insert(*kind,ActualHeader{pane:pane.bounds(),blank:header_pick_point(pane),controls});
        }
        assert_eq!(result.len(),3);
        result
    }
    fn no_drop(messages: &[Message]) {
        assert!(!messages.iter().any(|m| matches!(m,Message::PaneDragged(pane_grid::DragEvent::Dropped{..}))),"{messages:?}");
    }
    fn mouse_press() -> Event { Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) }
    fn mouse_release() -> Event { Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) }

    #[test]
    fn real_panel_headers_release_cancel_and_controls_do_not_reorder_or_stick() {
        let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        let (_temp,mut app,size,_win)=fixture();
        // Force conventional ordering independent of saved settings from earlier tests.
        app.panes=pane_grid::State::with_configuration(pane_grid::Configuration::Split{
            axis:pane_grid::Axis::Vertical,ratio:0.14,
            a:Box::new(pane_grid::Configuration::Pane(PaneKind::Pages)),
            b:Box::new(pane_grid::Configuration::Split{
                axis:pane_grid::Axis::Vertical,ratio:0.76,
                a:Box::new(pane_grid::Configuration::Pane(PaneKind::Editor)),
                b:Box::new(pane_grid::Configuration::Pane(PaneKind::World)),
            }),
        });
        app.fix_pane_sizes(size.width);
        let renderer=renderer();
        let mut tree=Tree::empty();
        let before=pane_layout_to_json(&app.panes);
        for case in 0..5 {
            let headers=actual_headers(&app,&mut tree,&renderer,size);
            let start=headers[&PaneKind::Editor].blank;
            let target=headers[&PaneKind::World].pane.center();
            let (_,messages)=actual_event(&mut app,&mut tree,&renderer,size,mouse_press(),start);
            assert!(messages.iter().any(|m|matches!(m,Message::PaneDragged(pane_grid::DragEvent::Picked{..}))),"{messages:?}");
            assert!(picked(&mut tree).is_some());
            let _=actual_event(&mut app,&mut tree,&renderer,size,Event::Mouse(mouse::Event::CursorMoved{position:target}),target);
            let (termination,position)=match case {
                0=>(Event::Window(iced::window::Event::Unfocused),target),
                1=>(Event::Mouse(mouse::Event::CursorLeft),target),
                2=>(escape_event(),target),
                // x lies near the left drop edge but y is outside the entire
                // viewport; stock Iced incorrectly tests just one axis.
                3=>(mouse_release(),Point::new(1.,-70.)),
                _=>(mouse_release(),headers[&PaneKind::World].controls[0].center()),
            };
            let (_,messages)=actual_event(&mut app,&mut tree,&renderer,size,termination,position);
            assert!(messages.iter().any(|m|matches!(m,Message::PaneDragged(pane_grid::DragEvent::Canceled{..}))),"{case}: {messages:?}");
            no_drop(&messages);
            assert!(!messages.iter().any(|m|matches!(m,Message::WorldAction(WorldAction::NewCategory))),"{messages:?}");
            assert!(picked(&mut tree).is_none());
            let _=actual_event(&mut app,&mut tree,&renderer,size,Event::Mouse(mouse::Event::CursorMoved{position:target}),target);
            let (_,messages)=actual_event(&mut app,&mut tree,&renderer,size,mouse_release(),target);
            no_drop(&messages);
            assert_eq!(pane_layout_to_json(&app.panes),before,"case {case}");
        }

        // A fresh press over the actual search button recovers from a lost
        // earlier release and still delivers the intended button activation.
        let headers=actual_headers(&app,&mut tree,&renderer,size);
        let _=actual_event(&mut app,&mut tree,&renderer,size,mouse_press(),headers[&PaneKind::Editor].blank);
        assert!(picked(&mut tree).is_some());
        let search=headers[&PaneKind::Pages].controls[0].center();
        let (_,messages)=actual_event(&mut app,&mut tree,&renderer,size,mouse_press(),search);
        assert!(messages.iter().any(|m|matches!(m,Message::PaneDragged(pane_grid::DragEvent::Canceled{..}))));
        assert!(picked(&mut tree).is_none());
        let search_was_open=app.page_search_open;
        let (_,messages)=actual_event(&mut app,&mut tree,&renderer,size,mouse_release(),search);
        no_drop(&messages);
        assert!(messages.iter().any(|m|matches!(m,Message::TogglePageSearch)),"{messages:?}");
        assert_ne!(app.page_search_open,search_was_open);

        // Ordinary header plus and category controls have their exact
        // intended actions and never become pane picks.
        for (kind,index) in [(PaneKind::Pages,1),(PaneKind::World,0)] {
            let headers=actual_headers(&app,&mut tree,&renderer,size);
            let button=headers[&kind].controls[index].center();
            let (_,pressed)=actual_event(&mut app,&mut tree,&renderer,size,mouse_press(),button);
            assert!(!pressed.iter().any(|m|matches!(m,Message::PaneDragged(pane_grid::DragEvent::Picked{..}))));
            assert!(picked(&mut tree).is_none());
            let (_,released)=actual_event(&mut app,&mut tree,&renderer,size,mouse_release(),button);
            no_drop(&released);
            assert!(released.iter().any(|m| match (kind,m) {
                (PaneKind::Pages,Message::PagesPlus) | (PaneKind::World,Message::WorldAction(WorldAction::NewCategory))=>true,
                _=>false,
            }),"{released:?}");
            app.ctx=None;app.menu_open=None;app.world_category_prompt=false;
        }
        assert_eq!(pane_layout_to_json(&app.panes),before);

        // Finally a genuine drop still works through the real Iced
        // deadband and reducer. No header lock remains afterwards.
        let headers=actual_headers(&app,&mut tree,&renderer,size);
        let start=headers[&PaneKind::Editor].blank;
        let target=headers[&PaneKind::World].pane.center();
        let _=actual_event(&mut app,&mut tree,&renderer,size,mouse_press(),start);
        let _=actual_event(&mut app,&mut tree,&renderer,size,Event::Mouse(mouse::Event::CursorMoved {position:target}),target);
        let (_,messages)=actual_event(&mut app,&mut tree,&renderer,size,mouse_release(),target);
        assert!(messages.iter().any(|m|matches!(m,Message::PaneDragged(pane_grid::DragEvent::Dropped{..}))),"{messages:?}");
        assert!(picked(&mut tree).is_none());
        assert_ne!(pane_layout_to_json(&app.panes),before);
        // Compact heading remains static (not turned into a PaneGrid drag).
        app.show_world=false;app.show_pages=true;
        let mut tree=Tree::empty();
        let heading=Point::new(96.,48.);
        let (_,messages)=actual_event(&mut app,&mut tree,&renderer,size,mouse_press(),heading);
        assert!(find_grid_action(&mut tree).is_none());
        assert!(!messages.iter().any(|m|matches!(m,Message::PaneDragged(_))));
    }

    fn floating_header_row(l:Layout<'_>,pos:(f32,f32))->Option<(Point,Point)> {
        let b=l.bounds();
        let c:Vec<_>=l.children().collect();
        if c.len()==2 && (b.x-pos.0-10.).abs()<1. && (b.y-pos.1-10.).abs()<1.
            && b.width>180. && b.width<280. && b.height<50.
            && c[0].bounds().width>100. && c[1].bounds().width<50.
        {
            Some((c[0].bounds().center(),c[1].bounds().center()))
        } else {
            c.into_iter().find_map(|child|floating_header_row(child,pos))
        }
    }
    fn actual_float_targets(app:&App,tree:&mut Tree,renderer:&Renderer,size:Size)->(Point,Point) {
        let element=app.main_view();
        tree.diff(element.as_widget());
        let node=element.as_widget().layout(tree,renderer,&layout::Limits::new(size,size));
        floating_header_row(Layout::new(&node),app.measured_float_origin(FloatKind::Table)).expect("actual table popup title and close button")
    }
    fn start_float_drag(app:&mut App,tree:&mut Tree,renderer:&Renderer,size:Size)->Point {
        let (heading,_)=actual_float_targets(app,tree,renderer,size);
        let (_,messages)=actual_event(app,tree,renderer,size,mouse_press(),heading);
        assert!(messages.iter().any(|m|matches!(m,Message::FloatGrab(FloatKind::Table))),"{messages:?}");
        assert!(app.float_drag.is_some());
        let original=app.table_window_pos;
        for offset in [Point::new(20.,20.),Point::new(70.,40.)] {
            let position=Point::new(heading.x+offset.x,heading.y+offset.y);
            let _=actual_event(app,tree,renderer,size,Event::Mouse(mouse::Event::CursorMoved{position}),position);
        }
        assert_ne!(app.table_window_pos,original);
        Point::new(heading.x+70.,heading.y+40.)
    }

    #[test]
    fn actual_floating_title_releases_on_lost_input_and_normal_close_still_works() {
        let (_temp,mut app,size,win)=fixture();
        let renderer=renderer();
        for case in 0..5 {
            app.table_window=true;
            app.table_window_pos=Some((360.,160.));
            let mut tree=Tree::empty();
            let position=start_float_drag(&mut app,&mut tree,&renderer,size);
            match case {
                0=>{let (_,messages)=actual_event(&mut app,&mut tree,&renderer,size,mouse_release(),position);
                    assert!(messages.iter().any(|m|matches!(m,Message::FloatDrop)),"{messages:?}");},
                1=>{ // Simulate release outside the floating MouseArea; the
                    // global mouse release subscription supplies SplitEnd.
                    let _=actual_event(&mut app,&mut tree,&renderer,size,mouse_release(),Point::new(-20.,-20.));
                    let _=app.update(Message::SplitEnd(win)); },
                2=>{ // Global native focus/cursor-loss subscription.
                    let _=app.update(Message::HeaderInputLost(win)); },
                3=>{ let _=actual_event(&mut app,&mut tree,&renderer,size,escape_event(),position);
                    let _=app.update(Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None)); },
                _=>{ // Another physical press recovers a drag whose release
                    // was never delivered, without activating underlying UI.
                    let (_,messages)=actual_event(&mut app,&mut tree,&renderer,size,mouse_press(),position);
                    assert!(messages.iter().any(|m|matches!(m,Message::FloatDrop)),"{messages:?}"); },
            }
            assert!(app.float_drag.is_none(),"case {case}");
            assert!(app.table_window,"cancel must not close the floating window");
            let fixed=app.table_window_pos;
            let after=Point::new(position.x+100.,position.y+50.);
            let (_,messages)=actual_event(&mut app,&mut tree,&renderer,size,Event::Mouse(mouse::Event::CursorMoved{position:after}),after);
            assert!(!messages.iter().any(|m|matches!(m,Message::FloatMove(_))),"{messages:?}");
            assert_eq!(app.table_window_pos,fixed,"case {case} still followed the cursor");

            // Ordinary close is clickable once not dragging and must never
            // start another header drag.
            let (_,close)=actual_float_targets(&app,&mut tree,&renderer,size);
            let (_,pressed)=actual_event(&mut app,&mut tree,&renderer,size,mouse_press(),close);
            assert!(!pressed.iter().any(|m|matches!(m,Message::FloatGrab(_))));
            let (_,released)=actual_event(&mut app,&mut tree,&renderer,size,mouse_release(),close);
            assert!(released.iter().any(|m|matches!(m,Message::TableWindowClose)),"{released:?}");
            assert!(!app.table_window&&app.float_drag.is_none());
            // Stale queued grab for a closed dialog must not resurrect its overlay.
            let _=app.update(Message::FloatGrab(FloatKind::Table));
            assert!(app.float_drag.is_none());
        }
    }
}
