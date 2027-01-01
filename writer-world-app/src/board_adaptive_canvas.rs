//! The optional extension belongs to a card but never changes its base
//! artwork, existing port positions, or stored base width/height.
use super::*;
use crate::i18n_catalog::{UiKey,tr,f,format,localized_text};
use writer_world_core::board_adaptive::{AdaptiveFields,AdaptiveValue,KEY,MAX_SLOTS};

// Keep the base bottom port and arrowhead clear at the normal 40%+ zooms.
const GAP:f32=32.;
const PAD:f32=6.;
const ROW_H:f32=42.;
const ROW_GAP:f32=4.;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum DropTarget { Slot(u64), Append }

/// Avoid decoding the unrelated extra of every ordinary card during panning.
/// Escaped keys in imported JSON are supported as well as native spelling.
pub(super) fn fields(card:&BoardCard)->Option<AdaptiveFields>{
    if !card.extra_json.contains(KEY)&&!card.extra_json.contains("\\u") {return None;}
    AdaptiveFields::read(&card.extra_json).ok().filter(|f|!f.slots.is_empty())
}
fn panel_height(n:usize)->f32{if n==0{0.}else{PAD*2.+n as f32*ROW_H+(n-1) as f32*ROW_GAP}}
fn panel(card:&BoardCard,n:usize)->Option<Rectangle>{
    if n==0{return None;}
    let base=card_size(card);
    Some(Rectangle::new(Point::new(card.x as f32,card.y as f32+base.height+GAP),Size::new(base.width,panel_height(n))))
}
fn slot_rect(panel:Rectangle,index:usize)->Rectangle{
    Rectangle::new(Point::new(panel.x+PAD,panel.y+PAD+index as f32*(ROW_H+ROW_GAP)),Size::new((panel.width-PAD*2.).max(1.),ROW_H))
}

pub(super) fn footprint(card:&BoardCard)->Size{
    let mut size=card_size(card);
    if let Some(fields)=fields(card){size.height+=GAP+panel_height(fields.slots.len());}
    size
}
pub(super) fn contains(card:&BoardCard,point:Point)->bool{
    fields(card).and_then(|f|panel(card,f.slots.len())).is_some_and(|p|p.contains(point))
}
pub(super) fn visual_bounds(card:&BoardCard,z:f32)->Rectangle{
    let mut bounds=board_cards::visual_card_bounds(card,z);
    if let Some(fields)=fields(card){bounds.height+=(GAP+panel_height(fields.slots.len()))*z;}
    bounds
}

#[cfg(test)]
pub(super) fn slot_bounds(card:&BoardCard,id:u64)->Option<Rectangle>{
    let f=fields(card)?;let index=f.slots.iter().position(|row|row.slot_id==id)?;
    Some(slot_rect(panel(card,f.slots.len())?,index))
}

pub(super) fn drop_target(card:&BoardCard,point:Point)->Option<DropTarget>{
    let f=AdaptiveFields::read(&card.extra_json).ok()?;
    if let Some(p)=panel(card,f.slots.len()){
        if p.contains(point){
            // Every visible slot is exactly the same hit/drop rectangle.
            if let Some(row)=f.slots.iter().enumerate().find(|(i,_)|slot_rect(p,*i).contains(point)).map(|(_,r)|r){
                return Some(DropTarget::Slot(row.slot_id));
            }
            // The narrow panel padding is not a hidden insert target.
            return None;
        }
    }
    if f.slots.len()>=MAX_SLOTS||board_cards::hit_world_field(card,point).is_some(){return None;}
    let base=card_size(card);
    let rect=Rectangle::new(Point::new(card.x as f32,card.y as f32),base);
    if !rect.contains(point)||board_cards::special_contains(card,point)==Some(false){return None;}
    // Never use the hub diamond/ending flag as a flexible insertion field.
    if card.card_type=="hub"&&point.y<graph_anchor_point(card,"bottom").y+4.{return None;}
    if card.card_type=="ending"&&point.y<graph_anchor_point(card,"top").y{return None;}
    Some(DropTarget::Append)
}

pub(super) struct Display {
    pub name:String,
    pub category:Category,
    pub description:String,
    pub image:Option<(ImageHandle,(u32,u32))>,
}
pub(super) type Displays=HashMap<i64,Display>;
#[cfg(test)]
pub(super) static EMPTY_DISPLAYS:std::sync::LazyLock<Displays>=std::sync::LazyLock::new(HashMap::new);

impl App {
    pub(super) fn collect_adaptive_displays(&self,cards:&[BoardCard])->Displays{
        let Some(project)=&self.project else{return HashMap::new();};
        let mut ids=HashSet::new();
        for card in cards{
            if let Some(f)=fields(card){ids.extend(f.world_references().map(|(_,id)|id));}
        }
        if ids.is_empty(){return HashMap::new();}
        let categories=project.db.list_categories().unwrap_or_default().into_iter().map(|c|(c.id,c)).collect::<HashMap<_,_>>();
        let mut displays=HashMap::new();
        for id in ids{
            let Ok(Some(object))=project.db.get_world_object(id)else{continue;};
            let Some(category)=categories.get(&object.category_id)else{continue;};
            let image=project.db.resolve_board_snapshot_asset(&object.image_path).ok().flatten()
                .and_then(|path|image::image_dimensions(&path).ok().map(|size|(ImageHandle::from_path(path),size)));
            let description=if object.short_description.trim().is_empty(){object.description}else{object.short_description};
            displays.insert(id,Display{name:object.name,category:category.clone(),description,image});
        }
        displays
    }
}

fn scale_rect(r:Rectangle,z:f32)->Rectangle{Rectangle::new(Point::new(r.x*z,r.y*z),Size::new(r.width*z,r.height*z))}
fn label(frame:&mut Frame,text:&str,at:Point,width:f32,z:f32,bold:bool,color:Color){
    let size=((if bold{12.0_f32}else{11.0_f32})*z).max(7.);
    let short=text.chars().take(360).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    let value=board_cards::clipped_label(&short,width*z,size,bold);
    if value.is_empty(){return;}
    // Match the exact locale-sensitive font/shaping used to measure the
    // board label; authored content remains untouched apart from preview clipping.
    let (font,shaping)=board_cards::label_style(&short,bold,false);
    frame.fill_text(canvas::Text{content:value,position:Point::new(at.x*z,at.y*z),color,size:iced::Pixels(size),
        font,shaping,..canvas::Text::default()});
}

pub(super) fn draw(frame:&mut Frame,card:&BoardCard,z:f32,surface:Color,outline:Color,outline_width:f32,
    displays:&Displays,hover:Option<Point>,dragged_kind:Option<&str>){
    // GraphCanvas captures an explicit locale at construction and reenters
    // its scope for the delayed draw. Snapshot that locale for this paint.
    let locale=crate::i18n_catalog::current_locale();
    let ink=hex(0x1D2B2F);let muted=hex(0x52636A);let line=hex(0xA9B6B1);
    if let Some(f)=fields(card){
        let bounds=panel(card,f.slots.len()).expect("nonempty fields");
        let screen=scale_rect(bounds,z);let body=rounded_rect(screen.position(),screen.size(),6.*z);
        // A slim inset bracket identifies the panel as part of this card,
        // not another graph node. Keep the central bottom-port corridor free;
        // the bracket is visual only, never a new hit/drop target.
        let rail_x=(bounds.x+10.)*z;
        let rail_top=(bounds.y-GAP)*z;
        let rail_bottom=bounds.y*z;
        let rail=canvas::Path::new(|p|{
            p.move_to(Point::new(rail_x+4.*z,rail_top));
            p.line_to(Point::new(rail_x,rail_top));
            p.line_to(Point::new(rail_x,rail_bottom));
            p.line_to(Point::new(rail_x+4.*z,rail_bottom));
        });
        frame.stroke(&rail,canvas::Stroke::default().with_color(outline).with_width((1.5*z).clamp(0.75,1.5)));
        frame.fill(&body,surface);
        frame.stroke(&body,canvas::Stroke::default().with_color(outline).with_width(outline_width));
        for (i,row) in f.slots.iter().enumerate(){
            let r=slot_rect(bounds,i);let sr=scale_rect(r,z);
            let hot=dragged_kind.is_some()&&hover.is_some_and(|p|r.contains(p));
            let path=rounded_rect(sr.position(),sr.size(),4.*z);
            frame.fill(&path,if hot{hex(0xDCECE4)}else{hex(0xF1F4EF)});
            frame.stroke(&path,canvas::Stroke::default().with_color(if hot{board_cards::contrasting_accent(surface,3.)}else{line}).with_width((1.*z).max(0.7)));
            // At overview zoom preserve the slot outlines; text cannot fit
            // below its glyph height and must not bleed onto other cards.
            if sr.height<19.||sr.width<25.{continue;}
            let left=r.x+7.;let width=r.width-14.;
            let label_top=r.y+3.;let body_top=if row.label.trim().is_empty(){r.y+11.}else{r.y+19.};
            if !row.label.trim().is_empty(){label(frame,&row.label,Point::new(left,label_top),width,z,true,ink);}
            match &row.value{
                AdaptiveValue::Empty=>label(frame,tr(locale,UiKey::AdaptiveEmptyPrompt),Point::new(left,body_top),width,z,false,muted),
                AdaptiveValue::Text{text}=>label(frame,text,Point::new(left,body_top),width,z,false,ink),
                AdaptiveValue::World{world_object_id}=>{
                    if let Some(o)=displays.get(world_object_id){
                        let (mut text_left,mut text_width)=(left,width);
                        if let Some((image,(iw,ih)))=&o.image{
                            let fit=(26./(*iw).max(1) as f32).min(26./(*ih).max(1) as f32);
                            let w=*iw as f32*fit;let h=*ih as f32*fit;
                            // Label stays on top, object image in the content
                            // area: fit to the actual available height.
                            let max_h=if row.label.trim().is_empty(){26.}else{18.};
                            let scale=(max_h/h.max(1.)).min(1.);
                            let (w,h)=(w*scale,h*scale);
                            let image_y=if row.label.trim().is_empty(){r.y+8.}else{r.y+20.};
                            frame.draw_image(scale_rect(Rectangle::new(Point::new(left,image_y),Size::new(w,h)),z),image);
                            text_left+=w+5.;text_width-=w+5.;
                        }
                        let display=if row.label.trim().is_empty(){o.name.clone()}else{format!("{} · {}",o.name,world_form::category_label(&o.category))};
                        label(frame,&display,Point::new(text_left,body_top),text_width,z,false,ink);
                        if row.label.trim().is_empty(){
                            let context=if o.description.trim().is_empty(){world_form::category_label(&o.category).to_owned()}else{format!("{} · {}",world_form::category_label(&o.category),o.description.chars().take(96).collect::<String>())};
                            label(frame,&context,Point::new(text_left,r.y+25.),text_width,z,false,muted);
                        }
                    }else{label(frame,&format(locale,UiKey::AdaptiveObjectUnavailable,&[("world_object_id",&world_object_id.to_string())]).expect("adaptive object id template"),Point::new(left,body_top),width,z,false,muted);}
                }
            }
        }
    }
    if dragged_kind.is_some(){
        if let Some(point)=hover.filter(|p|drop_target(card,*p)==Some(DropTarget::Append)){
            // Visible transient append affordance. It only appears over the
            // actual currently eligible body and does not change hit layout.
            let base=card_size(card);let width=126f32.min(base.width-12.);let height=24.;
            let left=(point.x-width*0.5).clamp(card.x as f32+6.,card.x as f32+base.width-width-6.);
            let top=(point.y-height*0.5).clamp(card.y as f32+6.,card.y as f32+base.height-height-6.);
            let area=scale_rect(Rectangle::new(Point::new(left,top),Size::new(width,height)),z);
            let path=rounded_rect(area.position(),area.size(),5.*z);
            frame.fill(&path,hex(0xDCECE4));frame.stroke(&path,canvas::Stroke::default().with_color(board_cards::contrasting_accent(surface,3.)).with_width(1.5));
            if area.height>=12.{label(frame,tr(locale,UiKey::AdaptiveAppendPrompt),Point::new(left+6.,top+5.),width-12.,z,true,ink);}
        }
    }
}

/// Keep the producer diagnostic typed until the footer or confirmation
/// is painted. The canonical RU notice still owns the same board/request.
type NoticeArg=crate::i18n_notice::Arg;
#[derive(Debug)]
enum DropFailure{BoardChanged,ProjectClosed,Storage(NoticeArg)}
impl DropFailure{
    fn arg(&self)->NoticeArg{
        match self{
            Self::BoardChanged=>NoticeArg::catalog(UiKey::AdaptiveBoardChangedDrag,vec![]),
            Self::ProjectClosed=>NoticeArg::catalog(UiKey::BoardProjectIsClosed,vec![]),
            Self::Storage(detail)=>detail.clone(),
        }
    }
    fn replacement_arg(&self)->NoticeArg{NoticeArg::catalog(UiKey::AdaptiveReplaceFailed,vec![("error",self.arg())])}
    fn replacement_notice(&self)->String{self.replacement_arg().render(crate::i18n_catalog::current_locale())}
}

/// The target identity is captured from the exact displayed slot, not a
/// mutable ordinal/name looked up when the confirmation is later painted.
enum PriorContent { World{id:i64,name:Option<String>}, Text(String) }
struct ReplacementTarget { ordinal:usize, label:String, prior:PriorContent }

/// Captures exact displayed card and World source before replacement. No DB
/// write happens until the matching request is deliberately confirmed.
pub(super) struct Confirm {
    pub request:u64,
    pub scope:world_drag::FileScope,
    expected:BoardCard,
    source:WorldObject,
    category:Category,
    slot:u64,
    target:ReplacementTarget,
    notice:Option<DropFailure>,
}
impl Confirm {
    pub fn current(&self,app:&App)->bool{
        app.board_file_drop_scope()==Some(self.scope)&&app.graph_cards.iter().any(|c|c==&self.expected)
    }
}
impl App {
    pub(super) fn attach_adaptive_drop(&mut self,scope:world_drag::FileScope,expected:BoardCard,source:WorldObject,category:Category,target:DropTarget)->Result<(),NoticeArg>{
        if self.board_file_drop_scope()!=Some(scope)||self.board_ux.adaptive_confirm.is_some(){return Err(DropFailure::BoardChanged.arg());}
        let f=AdaptiveFields::read(&expected.extra_json).map_err(|error|NoticeArg::catalog(board_adaptive_ui::adaptive_error_key(error.code()),vec![]))?;
        let slot=match target{DropTarget::Slot(id)=>Some(id),DropTarget::Append=>None};
        if let Some(id)=slot{
            let row=f.get(id).ok_or_else(||NoticeArg::catalog(UiKey::AdaptiveFieldMissing,vec![]))?;
            if row.value!=AdaptiveValue::Empty&&row.value!=(AdaptiveValue::World{world_object_id:source.id}){
                let ordinal=f.slots.iter().position(|row|row.slot_id==id).expect("exact existing slot")+1;
                let prior=match &row.value{
                    AdaptiveValue::World{world_object_id}=>PriorContent::World{id:*world_object_id,name:self.graph_adaptive_displays.get(world_object_id).map(|d|d.name.clone())},
                    AdaptiveValue::Text{text}=>{
                        // A preview is sufficient for identifying replaced text;
                        // preserve the full authored payload untouched in expected.
                        let mut chars=text.chars();let mut preview=chars.by_ref().take(120).collect::<String>();
                        if chars.next().is_some(){preview.push('…');}
                        PriorContent::Text(preview)
                    }
                    AdaptiveValue::Empty=>unreachable!("empty slot does not require confirmation"),
                };
                let target=ReplacementTarget{ordinal,label:row.label.clone(),prior};
                self.board_ux.adaptive_request=self.board_ux.adaptive_request.wrapping_add(1).max(1);
                self.board_ux.adaptive_confirm=Some(Confirm{request:self.board_ux.adaptive_request,scope,expected,source,category,slot:id,target,notice:None});
                self.ctx=None;
                return Ok(());
            }
        }
        self.commit_adaptive_drop(scope,&expected,&source,&category,slot,false).map_err(|error|error.arg())
    }
    fn commit_adaptive_drop(&mut self,scope:world_drag::FileScope,expected:&BoardCard,source:&WorldObject,category:&Category,slot:Option<u64>,replace:bool)->Result<(),DropFailure>{
        if self.board_file_drop_scope()!=Some(scope)||!self.graph_cards.iter().any(|c|c==expected){return Err(DropFailure::BoardChanged);}
        let Some(project)=&self.project else{return Err(DropFailure::ProjectClosed);};
        let saved=project.db.attach_world_to_board_adaptive_verified(scope.space,expected,source,category,slot,replace).map_err(|e|DropFailure::Storage(crate::i18n_core_error::core_error_arg(&e)))?;
        if self.refresh_board_scope(scope.epoch,Some(scope.space),scope.board).is_ok(){
            self.selected=Some(saved.id);self.board_multi.clear();self.selected_edge=None;
            self.set_notice(crate::i18n_notice::Kind::General,UiKey::AdaptiveObjectAdded,&[("p0",&source.name)]);
        }else{
            self.set_notice_label(crate::i18n_notice::Kind::General,UiKey::AdaptiveSavedOriginChanged);
        }
        Ok(())
    }
    pub(super) fn adaptive_confirm_action(&mut self,request:u64,scope:world_drag::FileScope,accept:bool){
        let Some(mut pending)=self.board_ux.adaptive_confirm.take()else{return;};
        if pending.request!=request||pending.scope!=scope{self.board_ux.adaptive_confirm=Some(pending);return;}
        if !pending.current(self){return;}
        if !accept{
            if pending.notice.is_some(){let _=self.refresh_board_scope(pending.scope.epoch,Some(pending.scope.space),pending.scope.board);}
            self.float_drag=None;return;
        }
        if pending.notice.is_some(){self.board_ux.adaptive_confirm=Some(pending);return;}
        if let Err(error)=self.commit_adaptive_drop(pending.scope,&pending.expected,&pending.source,&pending.category,Some(pending.slot),true){
            self.set_notice_arg(crate::i18n_notice::Kind::General,error.replacement_arg());pending.notice=Some(error);self.board_ux.adaptive_confirm=Some(pending);
        }
        self.float_drag=None;
    }
    pub(super) fn adaptive_confirm_panel<'a>(&'a self,pending:&'a Confirm)->Element<'a,Message>{
        let action=|accept|Message::AdaptiveDropConfirm{request:pending.request,scope:pending.scope,accept};
        let wrap=|value:String|localized_text(value).size(FONT_UI).wrapping(iced::widget::text::Wrapping::WordOrGlyph).width(Length::Fill);
        let details=if let Some(notice)=&pending.notice{
            iced::widget::column![wrap(notice.replacement_notice())].spacing(6)
        }else{
            let target=&pending.target;
            let number=target.ordinal.to_string();
            let field=if target.label.trim().is_empty(){f(UiKey::AdaptiveReplaceField,&[("p0",&number)])}
                else{f(UiKey::AdaptiveReplaceNamedField,&[("p0",&number),("p1",&target.label)])};
            let previous=match &target.prior{
                PriorContent::World{id,name}=>{
                    let identity=match name{
                        Some(name)=>format!("[#{}] {}",id,name),
                        None=>f(UiKey::AdaptiveObjectUnavailable,&[("world_object_id",&id.to_string())]),
                    };
                    f(UiKey::AdaptiveReplaceCurrentObject,&[("p0",&identity)])
                }
                PriorContent::Text(text)=>f(UiKey::AdaptiveReplaceCurrentText,&[("p0",text)]),
            };
            // Put IDs before long authored names so the identifying portion
            // remains visible even when the wrapped context needs scrolling.
            let incoming=format!("[#{}] {}",pending.source.id,pending.source.name);
            let question=f(UiKey::AdaptiveReplaceQuestion,&[("p0",&incoming),("p1",world_form::category_label(&pending.category))]);
            iced::widget::column![wrap(field),wrap(previous),wrap(question)].spacing(6)
        };
        let mut actions=row![horizontal_space(),board_adaptive_ui::adaptive_button(if pending.notice.is_some(){UiKey::BoardClose}else{UiKey::BoardCancel},action(false))].spacing(6);
        if pending.notice.is_none(){actions=actions.push(board_adaptive_ui::adaptive_button(UiKey::BoardReplace,action(true)).style(ui_btn_style(true)));}
        // Let normal confirmations size to content, but keep the actions
        // visible for very long authored labels/names; the full identity
        // context remains accessible by scrolling instead of truncation.
        // Iced's default scrollbar floats over content; keep a right
        // inset so even wrapped long names are not covered by its thumb.
        // Unlike an embedded scrollbar this does not force a rail in
        // ordinary short confirmations.
        let details=container(scrollable(container(details).padding(iced::Padding{right:14.,..iced::Padding::ZERO}).width(Length::Fill)).height(Length::Shrink))
            .max_height(240.).width(Length::Fill);
        container(iced::widget::column![details,actions].spacing(10)).padding(6).width(Length::Fill).into()
    }
}

#[cfg(test)]
mod localization_tests {
    use super::*;
    use crate::{i18n::Locale,i18n_catalog::{tr,format}};
    #[test]
    fn actual_stale_adaptive_source_error_reprojects_confirmation_without_touching_card(){
        let dir=tempfile::tempdir().unwrap();
        let db=ProjectDatabase::open(dir.path().join("adaptive-stale.nw")).unwrap();
        let space=db.create_space_file_verified(None).unwrap();
        let board:i64=db.get_page(space).unwrap().unwrap().content.strip_prefix(SPACE_MARK).unwrap().parse().unwrap();
        let category=db.list_categories().unwrap().into_iter().find(|c|c.name=="Организации").unwrap();
        let object=db.create_world_object(category.id,"Автор {error} 作者").unwrap();
        let source=db.get_world_object(object).unwrap().unwrap();
        db.create_board_card(board,"Герой","character",50.,50.).unwrap();
        let card=db.list_board_cards(board).unwrap()[0].clone();
        db.update_world_object(object,&WorldObjectPatch{name:Some("Новое имя {p0}".into()),..Default::default()}).unwrap();
        let error=db.attach_world_to_board_adaptive_verified(space,&card,&source,&category,None,false).unwrap_err();
        let failure=DropFailure::Storage(crate::i18n_core_error::core_error_arg(&error));
        assert_eq!(failure.arg().render(Locale::Ru),error.to_string());
        for locale in Locale::ALL{
            let nested=tr(locale,UiKey::CoreAdaptiveSourceChanged);
            assert_eq!(failure.arg().render(locale),nested);
            assert_eq!(failure.replacement_arg().render(locale),format(locale,UiKey::AdaptiveReplaceFailed,&[("error",nested)]).unwrap());
        }
        assert_eq!(db.list_board_cards(board).unwrap(),vec![card]);
    }
}
