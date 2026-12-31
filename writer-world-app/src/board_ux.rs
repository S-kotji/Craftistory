//! Onboarding, named story-node groups and floating board forms.
use super::*;
use crate::i18n_catalog::{t,f,UiKey,localized_text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VarsOrigin {
    pub epoch: u64,
    pub space: Option<i64>,
    pub card: i64,
    pub board: i64,
}

#[derive(Clone, Debug)]
pub(super) enum VarsAction {
    Close,
    Name(String),
    Type(String),
    Initial(String),
    Description(String),
    Add,
    Edit(i64),
    Save,
    CancelEdit,
    Delete(i64),
}

pub(super) struct BoardUx {
    editor_guide_hidden: bool,
    pub board_guide_hidden: bool,
    pub card_pos: Option<(f32,f32)>,
    pub edge_pos: Option<(f32,f32)>,
    pub dialogue_pos: Option<(f32,f32)>,
    pub vars_pos: Option<(f32,f32)>,
    pub vars_request: u64,
    pub vars_origin: Option<VarsOrigin>,
    pub report_pos: Option<(f32,f32)>,
    pub field_picker: Option<board_field_ui::Picker>,
    pub adaptive_confirm:Option<board_adaptive_canvas::Confirm>,
    pub adaptive_request:u64,
    pub field_picker_request: u64,
    pub card_edit_request:u64,
    pub edge_selection_revision:u64,
    pub loaded_file_scope:Option<world_drag::FileScope>,
    pub loaded_layout_revision:u64,
    pub context_create_origin:Option<(GraphSurface,Point)>,
    pub native_graph_gesture:Option<GraphNativeGesture>,
    pub last_graph_gesture:u64,
    pub document_drop_request:u64,
    pub document_drop_error_scope:Option<world_drag::FileScope>,
    pub world_drop_notice_request:u64,
    pub world_drop_error:Option<(world_drag::FileScope,String)>,
}
impl Default for BoardUx {
    fn default() -> Self {
        Self { editor_guide_hidden:false, board_guide_hidden:false,
            card_pos:None, edge_pos:None, dialogue_pos:None,
            vars_pos:None, vars_request:0, vars_origin:None, report_pos:None,field_picker:None,adaptive_confirm:None,adaptive_request:0,field_picker_request:0,card_edit_request:0,edge_selection_revision:0,loaded_file_scope:None,loaded_layout_revision:0,context_create_origin:None,native_graph_gesture:None,last_graph_gesture:0,document_drop_request:0,document_drop_error_scope:None,world_drop_notice_request:0,world_drop_error:None }
    }
}
impl BoardUx {
    pub(super) fn toggle_guide(&mut self, tab:TabKind) {
        match tab {
            TabKind::Editor => self.editor_guide_hidden=!self.editor_guide_hidden,
            TabKind::Board => self.board_guide_hidden=!self.board_guide_hidden,
            TabKind::Map => {},
        }
    }
}

pub(super) fn empty_manuscript(doc:&Document)->bool {
    use writer_world_core::document::Inline;
    // Stop at the first non-empty run; never build a copy of the manuscript.
    // Tables, images, manual breaks and even explicit line breaks are authored.
    doc.blocks.iter().all(|block| match block {
        Block::Paragraph(p) => p.inlines.iter().all(|inline| match inline {
            Inline::Text{text,..} => text.is_empty(),
            Inline::Image{..}|Inline::LineBreak => false,
        }),
        _ => false,
    })
}

pub(super) fn grouped_board_create_entries()->Vec<(String,Message)> {
    let groups: &[(&str,&[&str])]=&[
        (t(UiKey::BoardStory), &["scene","dialogue"]),
        (t(UiKey::BoardLogicAndChoices), &["choice","condition","instruction"]),
        (t(UiKey::BoardTransitionsAndEndings), &["jump","hub","ending"]),
        (t(UiKey::BoardWorldAndMaterials), &["character","location","item","organization","craft","note","page"]),
    ];
    let mut entries=Vec::new();
    for (heading,keys) in groups {
        entries.push((format!("~{heading}"),Message::Noop));
        for key in *keys {
            let label=board_cards::display_card_type(key);
            entries.push((format!("    {}",label),Message::BoardAddCard((*key).to_owned())));
        }
    }
    entries
}

pub(super) fn valid_hex(color:&str)->bool {
    color.as_bytes().len()==7 && color.as_bytes()[0]==b'#' &&
        color.as_bytes()[1..].iter().all(|b| b.is_ascii_hexdigit())
}

pub(super) fn rgb_to_hsv(c:Color)->(f32,f32,f32) {
    let max=c.r.max(c.g).max(c.b);
    let min=c.r.min(c.g).min(c.b);
    let delta=max-min;
    let h=if delta<=f32::EPSILON { 0. } else if max==c.r {
        ((c.g-c.b)/delta).rem_euclid(6.)/6.
    } else if max==c.g { ((c.b-c.r)/delta+2.)/6. }
    else { ((c.r-c.g)/delta+4.)/6. };
    (h,if max<=f32::EPSILON {0.} else {delta/max},max)
}

impl App {
    pub(super) fn editor_start_guide(&self)->Element<'_,Message> {
        if self.board_ux.editor_guide_hidden {
            return container(row![horizontal_space(), text_btn(t(UiKey::BoardGettingStarted),Message::ToggleStartGuide(TabKind::Editor))])
                .padding([3,8]).width(Length::Fill).into();
        }
        let close=outlined_icon_button(ICON_CLOSE,t(UiKey::BoardHideTip),Message::ToggleStartGuide(TabKind::Editor),false,TOOL_BTN,TOOL_BTN);
        container(iced::widget::column![
            row![panel_heading(t(UiKey::BoardFirstPage)),horizontal_space(),close].align_y(iced::Alignment::Center),
            localized_text(t(UiKey::BoardClickTheWhitePageAndStartWritingSelectText))
                .size(FONT_SMALL).color(pal_muted()),
        ].spacing(3)).padding([6,10]).width(Length::Fill).style(popup_box_style).into()
    }

    pub(super) fn push_board_floats<'a>(&'a self,layers:&mut Vec<Element<'a,Message>>) {
        // Common float layout measures and clamps the complete panel.
        if let Some(pending)=&self.board_ux.adaptive_confirm{
            let close=Message::AdaptiveDropConfirm{request:pending.request,scope:pending.scope,accept:false};
            layers.push(mouse_area(container(text("")).width(Length::Fill).height(Length::Fill))
                .on_press(Message::Noop).on_release(close.clone()).on_right_press(Message::Noop).on_right_release(close.clone()).into());
            layers.push(self.float_window(FloatKind::BoardCard,crate::i18n_catalog::t(crate::i18n_catalog::UiKey::AdaptiveReplaceTitle),460.,self.board_ux.card_pos,close,self.adaptive_confirm_panel(pending)));
        }else if let Some(picker)=&self.board_ux.field_picker {
            let close=Message::BoardFieldPicker{request:picker.request,action:board_field_ui::Action::Close};
            layers.push(mouse_area(container(text("")).width(Length::Fill).height(Length::Fill))
                .on_press(Message::Noop).on_release(close.clone()).on_right_press(Message::Noop).on_right_release(close.clone()).into());
            layers.push(self.float_window(FloatKind::BoardCard,t(UiKey::BoardFillFromWorld),500.,self.board_ux.card_pos,close,self.board_field_picker_panel(picker)));
        }else if let Some(edit)=self.card_edit.as_ref().filter(|_|!self.vars_open) {
            let close=if matches!(edit.original.card_type.as_str(),"dialogue"|"page"|"scene"){
                Message::BoardCardEditScoped{scope:edit.typed.scope(edit),action:Box::new(Message::CardEditCancel)}
            }else{Message::CardEditCancel};
            layers.push(self.float_window(FloatKind::BoardCard,t(UiKey::BoardEditCard),500.,self.board_ux.card_pos,close,self.card_edit_panel()));
        }
        if self.edge_edit.is_some() {
            layers.push(self.float_window(FloatKind::BoardEdge,t(UiKey::BoardConnectionLabel),360.,self.board_ux.edge_pos,Message::EdgeLabelCancel,self.edge_label_panel()));
        }
        if self.dialogue_import_open {
            layers.push(self.float_window(FloatKind::BoardDialogue,t(UiKey::BoardImportDialogueFromText),490.,self.board_ux.dialogue_pos,Message::DialogueImportCancel,self.dialogue_import_panel()));
        }
        if self.vars_open {
            layers.push(self.float_window(FloatKind::BoardVars,t(UiKey::BoardStoryVariables),520.,self.board_ux.vars_pos,Message::CardVarsAction{request:self.board_ux.vars_request,action:VarsAction::Close},self.variables_panel()));
        }
        if let Some(report)=&self.flow_report {
            layers.push(self.float_window(FloatKind::BoardReport,t(UiKey::BoardCheckBranchesAndConnections),600.,self.board_ux.report_pos,Message::FlowReportClose,self.flow_report_panel(report)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grouped_creation_exposes_new_types_but_not_legacy_replica() {
        let entries=grouped_board_create_entries();
        let types:Vec<_>=entries.iter().filter_map(|(_,m)|match m {Message::BoardAddCard(k)=>Some(k.as_str()),_=>None}).collect();
        assert_eq!(types,vec!["scene","dialogue","choice","condition","instruction","jump","hub","ending","character","location","item","organization","craft","note","page"]);
        assert_eq!(entries.iter().filter(|(l,m)|l.starts_with('~') && matches!(m,Message::Noop)).count(),4);
        assert!(STORY_NODE_TYPES.iter().filter(|info|info.key!="line").all(|info|types.contains(&info.key)));
    }

    #[test]
    fn empty_guide_never_hides_authored_content_and_can_be_reopened() {
        assert!(empty_manuscript(&Document::empty()));
        assert!(!empty_manuscript(&Document::from_html("<p>Здравствуйте</p>")));
        assert!(!empty_manuscript(&Document::from_html("<p><img src=\"x.png\"></p>")));
        let mut ux=BoardUx::default();
        assert!(!ux.board_guide_hidden && !ux.editor_guide_hidden);
        ux.toggle_guide(TabKind::Editor);
        assert!(ux.editor_guide_hidden && !ux.board_guide_hidden);
        ux.toggle_guide(TabKind::Editor);
        ux.toggle_guide(TabKind::Board);
        assert!(!ux.editor_guide_hidden && ux.board_guide_hidden);
    }

    #[test]
    fn color_picker_hsv_roundtrip_and_hex_guard() {
        for color in [0xE53935,0x000000,0xFFFFFF,0x3975B7,0x00897B] {
            let rgb=hex(color);
            let (h,s,v)=rgb_to_hsv(rgb);
            let back=hsv_color(h,s,v);
            assert!((rgb.r-back.r).abs()<0.0001 && (rgb.g-back.g).abs()<0.0001 && (rgb.b-back.b).abs()<0.0001);
        }
        assert!(valid_hex("#0012Ff"));
        for bad in ["","aabbcc","#f","#xxxxxx","#00😺","💬"] { assert!(!valid_hex(bad)); }
    }
}
