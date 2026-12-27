//! World catalogue geometry and bounded, measured labels.
//! Widths are logical Iced pixels, not inferred from the native window size.
use super::{board_cards::{clipped_label, label_width}, FONT_SMALL, FONT_UI, WORLD_TILE_W};
use serde_json::Value;

pub(super) const GALLERY_GAP: f32 = 8.0;
const MIN_TILE_W: f32 = 88.0;
// Default Iced vertical scrollbar overlays the rightmost 10 logical pixels.
const SCROLL_GUTTER: f32 = 12.0;
pub(super) const ROW_HEIGHT: f32 = 156.0;
pub(super) const TITLE_GAP: f32 = 4.0;
const DESCRIPTION_LINES: usize = 6;
const MAX_DISPLAY_CHARS: usize = 512;

pub(super) fn content_width(column_width: f32) -> f32 {
    (column_width - SCROLL_GUTTER).max(0.0)
}

pub(super) fn portrait_tile_width(preferred: bool, column_width: f32) -> Option<f32> {
    let width = content_width(column_width);
    if !preferred || width < 2.0 * MIN_TILE_W + GALLERY_GAP { return None; }
    Some(((width - GALLERY_GAP) / 2.0).min(WORLD_TILE_W))
}

pub(super) struct HorizontalGeometry {
    pub image_width: f32,
    pub gap: f32,
    pub text_width: f32,
}

pub(super) fn horizontal_geometry(card_width: f32) -> HorizontalGeometry {
    // Match the horizontal card's button padding. Give text priority in the
    // fallback at the smallest supported column width, while restoring the
    // existing 86px image at comfortable sizes.
    let inner = (card_width - 12.0).max(0.0);
    let gap = 8.0f32.min(inner / 4.0);
    let image_width = ((inner - gap) * 0.36).min(86.0).max(0.0);
    let text_width = (inner - image_width - gap).max(0.0);
    HorizontalGeometry { image_width, gap, text_width }
}

// Collapse whitespace in summary labels, with an explicit bounded suffix so a
// long field cannot create unbounded shaping/cache allocations.
fn normalize(value: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    let mut chars = value.chars();
    for ch in chars.by_ref().take(MAX_DISPLAY_CHARS) {
        if ch.is_whitespace() { space = !out.is_empty(); }
        else {
            if space { out.push(' '); space = false; }
            out.push(ch);
        }
    }
    if chars.next().is_some() { out.push('…'); }
    out
}

/// The actual existing typed field is `organizations` in extra_json. Empty
/// or invalid fields are omitted. Legacy string-array data is displayed as a
/// human-readable list, never a JSON dump; no record is changed.
pub(super) fn organization(raw: &str) -> String {
    let Ok(data) = serde_json::from_str::<Value>(raw) else { return String::new(); };
    match data.get("organizations") {
        Some(Value::String(value)) => normalize(value),
        Some(Value::Array(values)) => {
            let mut out = String::new();
            for value in values.iter().filter_map(Value::as_str) {
                let value = normalize(value);
                if value.is_empty() { continue; }
                if !out.is_empty() { out.push_str(", "); }
                out.push_str(&value);
                if out.chars().count() > MAX_DISPLAY_CHARS { break; }
            }
            normalize(&out)
        }
        _ => String::new(),
    }
}

pub(super) fn name_line(value: &str, width: f32, font_size: f32) -> String {
    clipped_label(&normalize(value), width.max(0.0), font_size, false)
}

pub(super) struct TitleParts {
    pub name: String,
    pub organization: String,
    pub name_width: f32,
    pub organization_width: f32,
}

/// Name leads on the left; organization is muted, right aligned, and shares
/// the same line. A short organization gives its unused width to the name,
/// and vice versa. Both are ellipsized against the actual allocated widths.
pub(super) fn title_parts(name: &str, organization: &str, width: f32) -> TitleParts {
    let name = normalize(name);
    let organization = normalize(organization);
    let width = width.max(0.0);
    let min_name = label_width("…", FONT_UI, false);
    let min_org = label_width("…", FONT_SMALL, false);
    if organization.is_empty() || width < min_name + TITLE_GAP + min_org {
        return TitleParts { name: clipped_label(&name, width, FONT_UI, false),
            organization: String::new(), name_width: width, organization_width: 0.0 };
    }
    let shared = width - TITLE_GAP;
    let name_need = label_width(&name, FONT_UI, false).max(min_name);
    let org_need = label_width(&organization, FONT_SMALL, false).max(min_org);
    let mut org_width = org_need.min((shared * 0.42).max(min_org)).min(shared - min_name);
    let mut name_width = shared - org_width;
    if name_need < name_width {
        name_width = name_need;
        org_width = shared - name_width;
    }
    TitleParts { name: clipped_label(&name, name_width, FONT_UI, false),
        organization: clipped_label(&organization, org_width, FONT_SMALL, false),
        name_width, organization_width: org_width }
}

/// Fit six lines under the title inside the fixed-height card. Wrap words
/// where possible (including long unbroken words) and mark any remaining text
/// with an ellipsis. All lines are measured using the same on-screen font.
pub(super) fn description_lines(value: &str, width: f32) -> Vec<String> {
    let source = normalize(value);
    if source.is_empty() || width < label_width("…", FONT_SMALL, false) { return Vec::new(); }
    let mut rest = source.as_str();
    let mut lines = Vec::new();
    while !rest.is_empty() && lines.len() < DESCRIPTION_LINES {
        if label_width(rest, FONT_SMALL, false) <= width {
            lines.push(rest.to_owned());
            break;
        }
        if lines.len() + 1 == DESCRIPTION_LINES {
            lines.push(clipped_label(rest, width, FONT_SMALL, false));
            break;
        }
        let ends: Vec<_> = rest.char_indices().map(|(index, _)| index).chain([rest.len()]).collect();
        let (mut low, mut high) = (0, ends.len()-1);
        while low < high {
            let probe = (low + high + 1) / 2;
            if label_width(&rest[..ends[probe]], FONT_SMALL, false) <= width { low = probe; }
            else { high = probe - 1; }
        }
        if low == 0 {
            lines.push("…".to_string());
            break;
        }
        let mut split = ends[low];
        if !rest[split..].starts_with(' ') {
            if let Some(space) = rest[..split].rfind(' ').filter(|space| *space > 0) { split = space; }
        }
        lines.push(rest[..split].trim_end().to_owned());
        rest = rest[split..].trim_start();
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{App, CtxMenu, Event, Message, Renderer, Theme, WorldObject};
    use iced::{advanced::{layout, widget::{self, operation::Scrollable, Tree}, Clipboard, Layout, Shell}, mouse, Point, Rectangle, Size};

    #[test]
    fn exact_two_columns_threshold_and_card_geometry() {
        assert!(portrait_tile_width(true, 195.99).is_none());
        assert_eq!(portrait_tile_width(true, 196.0), Some(88.0));
        assert!(portrait_tile_width(false, 600.0).is_none());
        assert_eq!(portrait_tile_width(true, 1000.0), Some(WORLD_TILE_W));
        for w in [196.0, 199.0, 240.0, 306.0, 500.0, 1000.0] {
            let tile = portrait_tile_width(true, w).unwrap();
            assert!(2.0*tile+GALLERY_GAP <= content_width(w));
        }
        for w in [36.0, 146.0, 155.0, 200.0, 350.0, 800.0] {
            let g = horizontal_geometry(w);
            assert!((g.image_width + g.gap + g.text_width + 12.0 - w).abs() < 0.01);
            assert!(g.image_width <= 86.0 && g.text_width >= 0.0);
        }
    }

    #[test]
    fn organization_and_titles_fit_measured_widths_without_mutating_objects() {
        assert_eq!(organization(r#"{"organizations":"   Союз  Севера  "}"#), "Союз Севера");
        assert_eq!(organization(r#"{"organizations":["Гильдия", "", "Стража"]}"#), "Гильдия, Стража");
        for raw in ["{}", "not JSON", r#"{"organizations":null}"#, r#"{"organizations":12}"#] {
            assert!(organization(raw).is_empty());
        }
        let name = "Очень длинное имя персонажа с пробелами и кириллицей";
        let org = "Имперская организация с очень длинным названием";
        for w in [60., 86., 120., 200., 750.] {
            let parts = title_parts(name, org, w);
            assert!((parts.name_width + TITLE_GAP + parts.organization_width - w).abs() < 0.01);
            assert!(label_width(&parts.name, FONT_UI, false) <= parts.name_width + 0.01);
            assert!(label_width(&parts.organization, FONT_SMALL, false) <= parts.organization_width + 0.01);
            if w <= 200. {
                assert!(parts.name.ends_with('…') && parts.organization.ends_with('…'));
            }
        }
        let short = title_parts("Лев", "Мир", 200.);
        assert_eq!((short.name.as_str(), short.organization.as_str()), ("Лев","Мир"));
        let none = title_parts("Лев", "", 100.);
        assert_eq!(none.name_width, 100.);
        assert_eq!(none.organization_width, 0.);
        let desc = "Краткое описание с большим количеством слов. ".repeat(100);
        for w in [40., 84., 130., 200.] {
            let lines = description_lines(&desc, w);
            assert_eq!(lines.len(), DESCRIPTION_LINES);
            assert!(lines.last().unwrap().ends_with('…'));
            assert!(lines.iter().all(|line| label_width(line, FONT_SMALL, false) <= w + 0.01));
        }
        assert_eq!(description_lines("Краткое описание", 300.), ["Краткое описание"]);
        let lines = description_lines(&"Ш".repeat(300), 45.);
        assert_eq!(lines.len(), DESCRIPTION_LINES);
        assert!(lines.last().unwrap().ends_with('…'));
    }

    struct ObjectViewport(Option<Rectangle>);
    impl widget::Operation for ObjectViewport {
        fn container(&mut self, _: Option<&widget::Id>, _: Rectangle, children: &mut dyn FnMut(&mut dyn widget::Operation)) {
            children(self);
        }
        fn scrollable(&mut self, _: &mut dyn Scrollable, _: Option<&widget::Id>, bounds: Rectangle, _: Rectangle, _: iced::Vector) {
            if bounds.x > 160.0 {
                assert!(self.0.is_none(), "multiple object scrollables");
                self.0 = Some(bounds);
            }
        }
    }

    #[test]
    fn actual_world_panel_switches_at_real_width_and_keeps_object_events() {
        let (mut app, _) = App::new();
        app.world_list_view = true;
        app.settings.world_gallery = true;
        let items: Vec<_> = (1..=4).map(|id| WorldObject {
            id, name: format!("Персонаж с длинным именем {id}"),
            short_description: "Длинное описание персонажа. ".repeat(100),
            extra_json: r#"{"organizations":"Организация с длинным названием"}"#.into(),
            ..Default::default()
        }).collect();
        app.objects = items.clone();
        let renderer: Renderer = Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT, iced::Pixels(12.)));
        for (width, expected_list) in [(360.,false),(388.,false),(389.,true),(390.,true),(420.,true),(720.,true),(360.,false),(720.,true)] {
            let size = Size::new(width, 800.);
            let mut panel = app.world_panel_inner(false);
            let mut tree = Tree::new(panel.as_widget());
            let node = panel.as_widget().layout(&mut tree, &renderer, &layout::Limits::new(size,size));
            let mut op = ObjectViewport(None);
            panel.as_widget().operate(&mut tree, Layout::new(&node), &renderer, &mut op);
            let bounds = op.0.expect("real World object viewport");
            assert_eq!(portrait_tile_width(true, bounds.width).is_some(), expected_list, "width {width}, actual {bounds:?}");
            let second = if expected_list {
                Point::new(bounds.x + portrait_tile_width(true,bounds.width).unwrap() + GALLERY_GAP + 12., bounds.y + 18.)
            } else {
                Point::new(bounds.x+12., bounds.y + ROW_HEIGHT + 6. + 18.)
            };
            for (id,pos) in [(1,Point::new(bounds.x+12., bounds.y+18.)), (2,second)] {
                let mut messages=Vec::new();
                let mut clipboard=iced::advanced::clipboard::Null;
                let mut shell=Shell::new(&mut messages);
                let mut dispatch = |event| panel.as_widget_mut().on_event(
                    &mut tree, Event::Mouse(event), Layout::new(&node), mouse::Cursor::Available(pos),
                    &renderer, &mut clipboard, &mut shell, &Rectangle::with_size(size));
                dispatch(mouse::Event::CursorMoved{position:pos});
                dispatch(mouse::Event::ButtonPressed(mouse::Button::Left));
                dispatch(mouse::Event::ButtonReleased(mouse::Button::Left));
                dispatch(mouse::Event::ButtonPressed(mouse::Button::Right));
                drop(dispatch);
                drop(shell);
                assert!(messages.iter().any(|message| matches!(message, Message::ObjectSelect(found) if *found == id)), "missing select at {width}/{id}: {messages:?}");
                assert!(messages.iter().any(|message| matches!(message, Message::HoverItem(Some((url, _))) if url == &format!("writerworld-world://{id}"))), "missing drag hover at {width}/{id}: {messages:?}");
                assert!(messages.iter().any(|message| matches!(message, Message::CtxOpen(CtxMenu::Object(found)) if *found==id)), "missing object context at {width}/{id}: {messages:?}");
            }
            // Exercise a real frame, not just synthetic widths.
            let mut renderer = Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT, iced::Pixels(12.)));
            panel.as_widget().draw(&tree,&mut renderer,&Theme::Light,&iced::advanced::renderer::Style::default(),Layout::new(&node),mouse::Cursor::Unavailable,&Rectangle::with_size(size));
        }
        assert!(app.world_list_view && app.settings.world_gallery);
        assert_eq!(app.objects, items);
        app.world_list_view=false;
        app.settings.world_gallery=false;
        let size=Size::new(720.,800.);
        let mut panel=app.world_panel_inner(false);let mut tree=Tree::new(panel.as_widget());
        let node=panel.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(size,size));
        let mut op=ObjectViewport(None);panel.as_widget().operate(&mut tree,Layout::new(&node),&renderer,&mut op);
        let bounds=op.0.unwrap();let pos=Point::new(bounds.x+12.,bounds.y+ROW_HEIGHT+6.+18.);
        let mut messages=Vec::new();let mut clipboard=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
        for event in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)] {
            panel.as_widget_mut().on_event(&mut tree,Event::Mouse(event),Layout::new(&node),mouse::Cursor::Available(pos),&renderer,&mut clipboard,&mut shell,&Rectangle::with_size(size));
        }
        drop(shell);assert!(messages.iter().any(|message| matches!(message,Message::ObjectSelect(2))), "explicit horizontal mode changed");
    }
}
