//! Manuscript annotations are a separate persisted vector layer; no text edits.
use super::*;
use crate::i18n_catalog::{UiKey,t,f,localized_text};
use iced::widget::column;
use std::collections::BTreeMap;

const MAX_POINTS: usize = 8192;
const MAX_INK_BYTES: usize = 24 * 1024 * 1024;
pub(super) const PANEL_W: f32 = 260.;
const INK_COLOR_WHEEL_SIZE:f32=112.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pen { Pencil, Marker, Pen, Brush, Eraser }
impl Pen {
    fn width(self) -> f32 { match self { Self::Pencil=>1.5,Self::Marker=>14.,Self::Pen=>3.,Self::Brush=>7.,Self::Eraser=>18. } }
    fn opacity(self) -> f32 { if self==Self::Marker {0.30} else if self==Self::Pencil {0.82} else {1.0} }
    fn label_key(self)->UiKey {match self{Self::Pencil=>UiKey::DrawPencil,Self::Marker=>UiKey::DrawHighlighter,Self::Pen=>UiKey::DrawFeltTip,Self::Brush=>UiKey::DrawBrush,Self::Eraser=>UiKey::DrawEraser}}
    fn label(self) -> &'static str {t(self.label_key())}
    fn icon(self)->&'static [u8]{
        match self{
            Self::Pencil=>include_bytes!("../assets/icons/map-pencil.svg"),
            Self::Marker=>include_bytes!("../assets/icons/ink-marker.svg"),
            Self::Pen=>include_bytes!("../assets/icons/ink-pen.svg"),
            Self::Brush=>include_bytes!("../assets/icons/ink-brush.svg"),
            Self::Eraser=>ICON_ERASER,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct At { sheet: usize, x: f32, y: f32 }
#[derive(Debug, Clone, PartialEq)]
struct Stroke { rgb:u32, width:f32, opacity:f32, points:Vec<(f32,f32)> }
type Layer = BTreeMap<usize, Vec<Stroke>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum History { Normal, Undo, Redo }
/// A normal stroke edits just one physical sheet. A clear command is one
/// history entry spanning the current manuscript chapter, including any
/// offscreen sheets. Keep exact previous raw bytes on whole-layer history.
#[derive(Debug,Clone)]
enum Snapshot {
    Sheet(usize,Vec<Stroke>),
    Whole{layer:Layer,raw:Option<String>},
}
impl Snapshot {
    fn points(&self)->usize {match self{
        Self::Sheet(_,strokes)=>strokes.iter().map(|s|s.points.len()).sum(),
        Self::Whole{layer,..}=>layer.values().flatten().map(|s|s.points.len()).sum(),
    }}
    fn raw_bytes(&self)->usize {match self{Self::Whole{raw:Some(raw),..}=>raw.len(),_=>0}}
}
#[derive(Debug)]
struct Pending { snapshot:Snapshot, history:History }
#[derive(Debug)]
struct Draft { point:At, points:Vec<(f32,f32)>, pen:Pen, rgb:u32,width:f32, document_instance:u64, document_revision:u64, limit_reached:bool,
    eraser_preview:Option<ErasePreview>, edge_reached:bool }

/// The immutable original sheet is indexed once. A new capsule can only
/// affect originals intersecting that segment's expanded AABB. Reclip those
/// against the entire gesture (never the quantized preview fragments), so
/// release commits exactly the geometry seen during dragging. Rendering
/// simply consumes this sparse cache; no geometry clipping or DB on paint.
#[derive(Debug)]
struct ErasePreview {
    bounds:Vec<Bounds>,
    replacements:BTreeMap<usize,Vec<Stroke>>,
    oversized:std::collections::BTreeSet<usize>,
    w:f64,h:f64,
}
impl ErasePreview {
    fn new(original:&[Stroke],w:f64,h:f64)->Self {
        let bounds=original.iter().map(|s|point_bounds(s.points.iter().map(|&(x,y)|(x as f64*w,y as f64*h)))).collect();
        Self{bounds,replacements:BTreeMap::new(),oversized:std::collections::BTreeSet::new(),w,h}
    }
    fn advance(&mut self,original:&[Stroke],gesture:&[(f32,f32)],width:f32) {
        let Some(&end)=gesture.last()else{return;};
        let start=gesture.get(gesture.len().saturating_sub(2)).copied().unwrap_or(end);
        let physical=|(x,y):(f32,f32)|(x as f64*self.w,y as f64*self.h);
        let sweep=seg_bounds(physical(start),physical(end));
        // Construct the current sweep BVH lazily, only if something is near.
        let mut eraser=None;
        for (index,(stroke,bounds)) in original.iter().zip(&self.bounds).enumerate() {
            if !bounds_overlap(*bounds,sweep,(width as f64+stroke.width as f64)*0.5){continue;}
            let eraser=eraser.get_or_insert_with(||{
                let points=gesture.iter().map(|&(x,y)|(x as f64,y as f64)).collect::<Vec<_>>();
                EraserPath::new(&points,width as f64,self.w,self.h)
            });
            let points=stroke.points.iter().map(|&(x,y)|(x as f64,y as f64)).collect::<Vec<_>>();
            self.oversized.remove(&index);
            let Some(fragments)=eraser.clip(&points,stroke.width as f64) else { self.replacements.remove(&index);continue; };
            let mut clipped=Vec::with_capacity(fragments.len());
            for fragment in fragments {
                let points=fragment.iter().map(|p|(p.xy.0 as f32,p.xy.1 as f32)).collect::<Vec<_>>();
                if points.windows(2).any(|p|p[0]!=p[1]) {
                    if points.len()>MAX_POINTS{self.oversized.insert(index);continue;}
                    clipped.push(Stroke{rgb:stroke.rgb,width:stroke.width,opacity:stroke.opacity,points});
                }
            }
            if self.oversized.contains(&index){self.replacements.remove(&index);}else{self.replacements.insert(index,clipped);}
        }
    }
    fn strokes<'a>(&'a self,original:&'a [Stroke])->impl Iterator<Item=&'a Stroke> {
        original.iter().enumerate().flat_map(|(i,stroke)|self.replacements.get(&i).map(Vec::as_slice).unwrap_or_else(||std::slice::from_ref(stroke)).iter())
    }
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(super) struct Scope {identity:Option<(u64,i64)>,document:(u64,u64),generation:u64}

pub(super) fn next_native_gesture()->u64{
    static NEXT:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1,std::sync::atomic::Ordering::Relaxed)
}

#[derive(Debug)]
pub(super) struct State {
    pub(super) enabled:bool,
    panel_open:bool,
    pen:Pen, rgb:Option<u32>, width:f32, color_input:Option<String>,
    wheel_hsv:Option<(f32,f32,f32)>,
    identity:Option<(u64,i64)>,
    observed_document:(u64,u64),scope_generation:u64,
    native_gesture:Option<u64>,last_native_gesture:u64,
    raw:Option<String>,
    layer:Layer,
    encoded_sheets:Option<BTreeMap<usize,Vec<u8>>>,
    draft:Option<Draft>,
    pending:Option<Pending>,
    undo:Vec<Snapshot>,
    redo:Vec<Snapshot>,
    load_failed:bool,
}
impl Default for State {
    fn default()->Self { Self { enabled:false,panel_open:false,pen:Pen::Pencil,rgb:None,width:1.5,color_input:None,wheel_hsv:None,
        identity:None,observed_document:(0,0),scope_generation:0,native_gesture:None,last_native_gesture:0,raw:None,layer:BTreeMap::new(),encoded_sheets:None,draft:None,pending:None,undo:Vec::new(),redo:Vec::new(),load_failed:false } }
}

#[derive(Debug,Clone)]
pub(super) enum Action {
    Scoped{scope:Scope,gesture:Option<u64>,action:Box<Action>},
    Toggle, FinishDrawing, PanelToggle, PanelClose, Tool(Pen), AdjacentTool{pen:Pen,document_instance:u64}, QuickColor(u32), PaletteRing, Clear, Color(u32), ColorAccent, ColorInput(String), ColorApply, HueSat(f32,f32), Brightness(f32), Width(f32),
    Begin(At), Move(At), Edge(At), Finish(Option<At>), Cancel, Undo, Redo, Retry, Discard,
}

// Keep original canonical JSON key order and f32 converted via f64 as
// serde_json::Value did. Streaming avoids intermediate JSON Value allocations.
fn encode_sheet(index:usize,strokes:&[Stroke])->Vec<u8>{
    let mut out=Vec::new();
    out.extend_from_slice(b"{\"index\":");
    serde_json::to_writer(&mut out,&index).expect("encode sheet index");
    out.extend_from_slice(b",\"strokes\":[");
    for (i,s) in strokes.iter().enumerate(){
        if i!=0{out.push(b',');}
        out.extend_from_slice(b"{\"rgb\":");
        serde_json::to_writer(&mut out,&s.rgb).expect("encode rgb");
        out.extend_from_slice(b",\"width\":");
        serde_json::to_writer(&mut out,&(s.width as f64)).expect("encode width");
        out.extend_from_slice(b",\"opacity\":");
        serde_json::to_writer(&mut out,&(s.opacity as f64)).expect("encode opacity");
        out.extend_from_slice(b",\"points\":[");
        for (i,&(x,y)) in s.points.iter().enumerate(){
            if i!=0{out.push(b',');}
            serde_json::to_writer(&mut out,&(x as f64,y as f64)).expect("encode point");
        }
        out.extend_from_slice(b"]}");
    }
    out.extend_from_slice(b"]}");out
}
fn encode_sheets(layer:&Layer)->BTreeMap<usize,Vec<u8>>{
    layer.iter().filter(|(_,v)|!v.is_empty()).map(|(&i,v)|(i,encode_sheet(i,v))).collect()
}
fn compose_encoded(cache:&BTreeMap<usize,Vec<u8>>,replacement:Option<(usize,Option<&[u8]>)>)->String{
    let capacity=cache.values().map(Vec::len).sum::<usize>()+replacement.and_then(|(_,v)|v).map_or(0,<[u8]>::len)+cache.len()+32;
    let mut out=Vec::with_capacity(capacity);out.extend_from_slice(b"{\"version\":1,\"pages\":[");
    let mut first=true;
    let mut append=|v:&[u8]|{if !first{out.push(b',');} first=false;out.extend_from_slice(v);};
    let mut replacement=replacement;
    for (&sheet,raw) in cache {
        if let Some((i,bytes))=replacement.filter(|(i,_)|*i<=sheet){
            if let Some(bytes)=bytes{append(bytes);}
            replacement=None;if i==sheet{continue;}
        }
        append(raw);
    }
    if let Some((_,Some(bytes)))=replacement{append(bytes);}
    out.extend_from_slice(b"]}");
    String::from_utf8(out).expect("ink JSON is UTF-8")
}
#[cfg(test)]
fn encode(layer:&Layer)->String {compose_encoded(&encode_sheets(layer),None)}

fn decode(raw:&str)->Result<Layer,String> {
    let fail=||t(UiKey::DrawInvalidInkFormat).to_owned();
    if raw.len()>MAX_INK_BYTES{return Err(fail());}
    let data:Value=serde_json::from_str(raw).map_err(|_|fail())?;
    if data["version"].as_u64()!=Some(1){return Err(fail());}
    let mut result=Layer::new();
    for page in data["pages"].as_array().ok_or_else(fail)? {
        let index=usize::try_from(page["index"].as_u64().ok_or_else(fail)?).map_err(|_|fail())?;
        if result.contains_key(&index){return Err(fail());}
        let mut strokes=Vec::new();
        for item in page["strokes"].as_array().ok_or_else(fail)? {
            let rgb=u32::try_from(item["rgb"].as_u64().ok_or_else(fail)?).map_err(|_|fail())?;
            let width=item["width"].as_f64().ok_or_else(fail)? as f32;
            let opacity=item["opacity"].as_f64().ok_or_else(fail)? as f32;
            if rgb>0xffffff || !(1.0..=32.).contains(&width) || !(0.1..=1.).contains(&opacity){return Err(fail());}
            let raw_points=item["points"].as_array().ok_or_else(fail)?;
            if raw_points.is_empty() || raw_points.len()>MAX_POINTS{return Err(fail());}
            let mut points=Vec::with_capacity(raw_points.len());
            for p in raw_points {
                let a=p.as_array().ok_or_else(fail)?;
                if a.len()!=2{return Err(fail());}
                let x=a[0].as_f64().ok_or_else(fail)? as f32;
                let y=a[1].as_f64().ok_or_else(fail)? as f32;
                if !(0.0..=1.0).contains(&x)||!(0.0..=1.0).contains(&y){return Err(fail());}
                points.push((x,y));
            }
            strokes.push(Stroke{rgb,width,opacity,points});
        }
        result.insert(index,strokes);
    }
    Ok(result)
}

impl State {
    fn effective_rgb(&self)->u32 { self.rgb.unwrap_or_else(pal_accent_rgb) }
    fn displayed_color_input(&self)->std::borrow::Cow<'_,str> {
        self.color_input.as_deref().map(std::borrow::Cow::Borrowed)
            .unwrap_or_else(||std::borrow::Cow::Owned(format!("#{:06x}",self.effective_rgb())))
    }
    pub(super) fn reset_color_to_accent(&mut self) {
        self.rgb=None;self.color_input=None;self.wheel_hsv=None;
    }
    fn set_rgb(&mut self,rgb:u32) {
        let rgb=rgb.min(0xffffff);
        self.rgb=Some(rgb); self.color_input=Some(format!("#{rgb:06x}"));self.wheel_hsv=None;
    }
    fn color_hsv(&self)->(f32,f32,f32) {
        self.wheel_hsv.unwrap_or_else(||board_ux::rgb_to_hsv(hex(self.effective_rgb())))
    }
    fn set_wheel_hsv(&mut self,hsv:(f32,f32,f32)){
        let color=hsv_color(hsv.0,hsv.1,hsv.2);
        let rgb=((color.r*255.).round() as u32)<<16|((color.g*255.).round() as u32)<<8|(color.b*255.).round() as u32;
        self.set_rgb(rgb);
        // Keep hue/saturation at zero brightness instead of reconstructing
        // them from black; the existing shared wheel uses the same HSV semantics.
        self.wheel_hsv=Some(hsv);
    }
    pub(super) fn has_pending(&self)->bool { self.pending.is_some() }
    pub(super) fn scope(&self)->Scope{Scope{identity:self.identity,document:self.observed_document,generation:self.scope_generation}}
    pub(super) fn scope_action(scope:Scope,gesture:Option<u64>,action:Action)->Message{
        Message::Ink(Action::Scoped{scope,gesture,action:Box::new(action)})
    }
    fn control(&self,action:Action)->Message{Self::scope_action(self.scope(),None,action)}
    pub(super) fn current_native_gesture(&self)->Option<(Scope,u64)>{self.native_gesture.map(|id|(self.scope(),id))}
    fn bump_scope(&mut self){self.scope_generation=self.scope_generation.wrapping_add(1);self.native_gesture=None;}
    pub(super) fn cancel(&mut self){ self.draft=None;self.native_gesture=None; }
    pub(super) fn drawing(&self)->bool { self.enabled && !self.load_failed && !self.has_pending() }
    pub(super) fn mode(&self)->bool { self.enabled }
    pub(super) fn can_step_history(&self, redo:bool)->bool {
        self.drawing() && (if redo { !self.redo.is_empty() } else { !self.undo.is_empty() })
    }
    pub(super) fn erasing(&self)->bool { self.drawing() && self.pen==Pen::Eraser }
    pub(super) fn eraser_gesture_active(&self)->bool {self.draft.as_ref().is_some_and(|d|d.pen==Pen::Eraser)}
    // A failed commit must have reachable retry/discard controls, even if the
    // user hid the settings panel before starting the stroke.
    pub(super) fn panel_visible(&self)->bool { self.panel_open || self.has_pending() }
    fn strokes(&self,sheet:usize)->&[Stroke] {
        if let Some(pending)=self.pending.as_ref(){match &pending.snapshot{
            Snapshot::Sheet(index,strokes) if *index==sheet=>return strokes,
            Snapshot::Whole{layer,..}=>return layer.get(&sheet).map(Vec::as_slice).unwrap_or(&[]),
            _=>{},
        }}
        self.layer.get(&sheet).map(Vec::as_slice).unwrap_or(&[])
    }
    fn update_eraser_preview(&mut self) {
        let Some(draft)=self.draft.as_mut()else{return;};
        let Some(preview)=draft.eraser_preview.as_mut()else{return;};
        let original=self.layer.get(&draft.point.sheet).map(Vec::as_slice).unwrap_or(&[]);
        preview.advance(original,&draft.points,draft.width);
    }
    fn push_point(&mut self,point:At) {
        let Some(draft)=self.draft.as_mut() else{return};
        if draft.edge_reached || point.sheet!=draft.point.sheet ||
            !(0.0..=1.0).contains(&point.x) || !(0.0..=1.0).contains(&point.y) {return;}
        if draft.points.last().copied()!=Some((point.x,point.y)){
            if draft.points.len()>=MAX_POINTS{draft.limit_reached=true;return;}
            draft.points.push((point.x,point.y));
            self.update_eraser_preview();
        }
    }
    fn current_draft(&self)->Option<(usize,Stroke)> {
        let d=self.draft.as_ref()?;
        (d.pen!=Pen::Eraser).then(||(d.point.sheet,Stroke{rgb:d.rgb,width:d.width,opacity:d.pen.opacity(),points:d.points.clone()}))
    }
}

/// Convert the actual scrolled canvas coordinates to normalized paper coordinates.
/// Gaps, paper borders, invisible sheets and the grey workspace cannot be drawn on.
fn at(layout:&DocumentLayout,bounds:Rectangle,cursor:mouse::Cursor)->Option<At> {
    let p=cursor.position_in(bounds)?;
    let (scale,left)=page_geometry(bounds.width,layout.config.page_width);
    let w=layout.config.page_width*scale;
    let h=layout.config.page_height*scale;
    if w<=0.||h<=0.||!w.is_finite()||!h.is_finite()||p.y<PAGE_TOP_GAP{return None;}
    let y=p.y-PAGE_TOP_GAP;
    let stride=h+SCREEN_GAP;
    let sheet=(y/stride).floor() as usize;
    let x=(p.x-left)/w;
    let y=(y-sheet as f32*stride)/h;
    if sheet>=layout.pages.len() || !(0.0..=1.0).contains(&x)||!(0.0..=1.0).contains(&y){return None;}
    Some(At{sheet,x,y})
}

/// End a gesture at the actual intersection with its original sheet, not
/// at the last sampled in-bounds point. Never join separate sheets.
fn eraser_end_at(state:&State,layout:&DocumentLayout,bounds:Rectangle,cursor:mouse::Cursor)->Option<At> {
    let draft=state.draft.as_ref()?;
    if draft.pen!=Pen::Eraser{return at(layout,bounds,cursor);}
    let p=cursor.position()?;
    let (scale,left)=page_geometry(bounds.width,layout.config.page_width);
    let (w,h)=(scale*layout.config.page_width,scale*layout.config.page_height);
    if w<=0.||h<=0.||!w.is_finite()||!h.is_finite(){return None;}
    let sheet=draft.point.sheet;
    let top=PAGE_TOP_GAP+sheet as f32*(h+SCREEN_GAP);
    let end=((p.x-bounds.x-left)/w,(p.y-bounds.y-top)/h);
    if !end.0.is_finite()||!end.1.is_finite(){return None;}
    let start=*draft.points.last()?;
    let dx=end.0-start.0;let dy=end.1-start.1;
    let mut t=1.0_f32;
    if end.0<0. && dx<0. {t=t.min(-start.0/dx);}else if end.0>1. && dx>0. {t=t.min((1.-start.0)/dx);}
    if end.1<0. && dy<0. {t=t.min(-start.1/dy);}else if end.1>1. && dy>0. {t=t.min((1.-start.1)/dy);}
    Some(At{sheet,x:(start.0+dx*t).clamp(0.,1.),y:(start.1+dy*t).clamp(0.,1.)})
}
fn finish_or_cancel(state:&State,layout:&DocumentLayout,bounds:Rectangle,cursor:mouse::Cursor)->Action {
    if state.draft.as_ref().is_some_and(|d|d.pen==Pen::Eraser) {
        // The viewport may suppress pointer coordinates after leaving its
        // clip. Do not silently erase an incomplete gesture in that case.
        if state.draft.as_ref().is_some_and(|d|d.edge_reached){Action::Finish(None)}else{eraser_end_at(state,layout,bounds,cursor).map(|p|Action::Finish(Some(p))).unwrap_or(Action::Cancel)}
    }else{
        let p=at(layout,bounds,cursor);
        if state.erasing()&&p.is_none(){Action::Cancel}else{Action::Finish(p)}
    }
}

pub(super) fn pointer(state:&State,grab:&mut bool,ev:&canvas::Event,bounds:Rectangle,cursor:mouse::Cursor,layout:&DocumentLayout)
    ->Option<(event::Status,Option<Message>)> {
    if !state.mode(){*grab=false;return None;}
    let captured=|action:Option<Action>|Some((event::Status::Captured,action.map(Message::Ink)));
    let ignored=||Some((event::Status::Ignored,None));
    if !state.drawing(){*grab=false;}
    match ev {
        canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))=>{
            if cursor.is_over(bounds) {
                let begin=if state.drawing(){at(layout,bounds,cursor).map(Action::Begin)}else{None};
                *grab=begin.is_some();captured(begin)
            }else{ignored()}
        }
        canvas::Event::Mouse(mouse::Event::CursorMoved{..})=>{
            if !*grab{return ignored();}
            if state.draft.is_none(){
                // The widget may receive movement before App handles Begin.
                // An unavailable/outside position cannot safely be bridged.
                let p=at(layout,bounds,cursor);
                if p.is_none()&&state.erasing(){*grab=false;return captured(Some(Action::Cancel));}
                return captured(p.map(Action::Move));
            }
            if state.draft.as_ref().is_some_and(|d|d.edge_reached){return captured(None);}
            let p=at(layout,bounds,cursor);
            let same=p.is_some_and(|p|state.draft.as_ref().is_some_and(|d|d.point.sheet==p.sheet));
            if same{return captured(p.map(Action::Move));}
            if state.erasing(){
                // Stop the path at the first page boundary; keep the visible
                // preview and mouse grab until release. Never write on move.
                if let Some(edge)=eraser_end_at(state,layout,bounds,cursor){captured(Some(Action::Edge(edge)))}
                else{*grab=false;captured(Some(Action::Cancel))}
            }else{*grab=false;captured(Some(Action::Finish(None)))}
        }
        canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))=>{
            if !std::mem::take(grab){ignored()}else{captured(Some(finish_or_cancel(state,layout,bounds,cursor)))}
        }
        canvas::Event::Mouse(mouse::Event::CursorLeft)=>{
            if std::mem::take(grab){captured(Some(Action::Cancel))}else{ignored()}
        }
        canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) if cursor.is_over(bounds)=>{*grab=false;captured(Some(Action::Cancel))}
        canvas::Event::Mouse(mouse::Event::WheelScrolled{..}) if *grab=>captured(None),
        canvas::Event::Keyboard(keyboard::Event::KeyPressed { key:keyboard::Key::Named(keyboard::key::Named::Escape),.. }) if *grab=>{*grab=false;captured(Some(Action::Cancel))}
        _=>None,
    }
}

// Sweep the eraser against stroke centerlines in document units (not pixels).
// Expand the capsule by the stroke radius, so round cut ends do not protrude
// into the erased area. Use f64 for intersections even for f32 manuscript ink.
type Pt = (f64,f64);
type Bounds = (f64,f64,f64,f64);
fn sub(a:Pt,b:Pt)->Pt {(a.0-b.0,a.1-b.1)}
fn dot(a:Pt,b:Pt)->f64 {a.0*b.0+a.1*b.1}
fn cross(a:Pt,b:Pt)->f64 {a.0*b.1-a.1*b.0}
fn mul(a:Pt,v:f64)->Pt {(a.0*v,a.1*v)}
fn seg_bounds(a:Pt,b:Pt)->Bounds {(a.0.min(b.0),a.1.min(b.1),a.0.max(b.0),a.1.max(b.1))}
fn bounds_union(a:Bounds,b:Bounds)->Bounds {(a.0.min(b.0),a.1.min(b.1),a.2.max(b.2),a.3.max(b.3))}
fn bounds_overlap(a:Bounds,b:Bounds,r:f64)->bool {
    a.0<=b.2+r && b.0<=a.2+r && a.1<=b.3+r && b.1<=a.3+r
}
fn point_bounds(points:impl Iterator<Item=Pt>)->Bounds {
    points.fold((f64::INFINITY,f64::INFINITY,f64::NEG_INFINITY,f64::NEG_INFINITY),|a,p|bounds_union(a,seg_bounds(p,p)))
}
fn finite(p:Pt)->bool {p.0.is_finite()&&p.1.is_finite()}

#[derive(Clone,Copy)]
struct SweepSegment { a:Pt,b:Pt,bounds:Bounds }
// Build once per gesture, not once per stored stroke. AABB tree keeps common
// dense drawings from scanning every eraser segment for every stroke segment.
struct SweepNode { bounds:Bounds, kind:SweepKind }
enum SweepKind { Leaf(Vec<SweepSegment>), Branch(Box<SweepNode>,Box<SweepNode>) }
impl SweepNode {
    fn build(mut segments:Vec<SweepSegment>)->Self {
        let bounds=segments.iter().map(|s|s.bounds).reduce(bounds_union).expect("nonempty sweep");
        let kind=if segments.len()<=8 {SweepKind::Leaf(segments)} else {
            let x=(bounds.2-bounds.0)>=(bounds.3-bounds.1);
            let center=|s:&SweepSegment|if x {s.bounds.0*0.5+s.bounds.2*0.5}else{s.bounds.1*0.5+s.bounds.3*0.5};
            let mid=segments.len()/2;
            segments.select_nth_unstable_by(mid,|a,b|center(a).total_cmp(&center(b)));
            let right=segments.split_off(mid);
            SweepKind::Branch(Box::new(Self::build(segments)),Box::new(Self::build(right)))
        };
        Self{bounds,kind}
    }
    fn intervals(&self,a:Pt,b:Pt,bounds:Bounds,r:f64,out:&mut Vec<(f64,f64)>) {
        if !bounds_overlap(bounds,self.bounds,r){return;}
        match &self.kind {
            SweepKind::Leaf(segs)=>for s in segs {
                if bounds_overlap(bounds,s.bounds,r) {
                    if let Some(interval)=capsule_interval(a,b,s.a,s.b,r){out.push(interval);}
                }
            },
            SweepKind::Branch(a_node,b_node)=>{a_node.intervals(a,b,bounds,r,out);b_node.intervals(a,b,bounds,r,out);}
        }
    }
}

// Convex capsule = middle strip over the segment + two endpoint circles.
// Intersect the input segment A+t(B-A) with each; union is one interval.
// Positive overlap only: exact tangency of a nonzero segment is a no-op.
fn capsule_interval(a:Pt,b:Pt,c:Pt,d:Pt,r:f64)->Option<(f64,f64)> {
    let v=sub(b,a);let len=v.0.hypot(v.1);
    let sweep=sub(d,c);let sweep_len=sweep.0.hypot(sweep.1);
    if !len.is_finite()||!sweep_len.is_finite()||!r.is_finite()||r<=0.{return None;}
    if len==0. {
        let rel=sub(a,c);
        let dist=if sweep_len==0. {rel.0.hypot(rel.1)} else {
            let unit=mul(sweep,1./sweep_len);
            let t=dot(rel,unit);
            if t<0.{rel.0.hypot(rel.1)}else if t>sweep_len {let q=sub(a,d);q.0.hypot(q.1)}else{cross(unit,rel).abs()}
        };
        return (dist<r).then_some((0.,1.));
    }
    let unit=mul(v,1./len);
    let mut result:Option<(f64,f64)>=None;
    let mut add=|lo:f64,hi:f64| {
        let (lo,hi)=(lo.max(0.),hi.min(1.));
        if lo.is_finite()&&hi.is_finite()&&hi>lo {
            result=Some(result.map_or((lo,hi),|(a,b)|(a.min(lo),b.max(hi))));
        }
    };
    for center in [c,d] {
        let rel=sub(center,a);
        let dist=cross(unit,rel).abs();
        if dist<r {
            // Difference-of-squares as (r-dist)(r+dist), avoiding
            // cancellation for intersections close to tangency.
            let half=((r-dist)*(r+dist)).sqrt()/len;
            let t=dot(unit,rel)/len;
            add(t-half,t+half);
        }
    }
    if sweep_len>0. {
        let tangent=mul(sweep,1./sweep_len);
        let rel=sub(a,c);
        let mut lo:f64=0.;let mut hi:f64=1.;
        let mut band=|offset:f64,delta:f64,low:f64,high:f64,strict:bool| {
            if delta==0. {
                if strict {offset>low&&offset<high}else{offset>=low&&offset<=high}
            } else {
                let t1=(low-offset)/delta;let t2=(high-offset)/delta;
                lo=lo.max(t1.min(t2));hi=hi.min(t1.max(t2));hi>lo
            }
        };
        if band(dot(tangent,rel),dot(tangent,v),0.,sweep_len,false) &&
           band(cross(tangent,rel),cross(tangent,v),-r,r,true) {add(lo,hi);}
    }
    result
}

#[derive(Clone,Copy,Debug,PartialEq)]
pub(super) struct ClipPoint {
    pub(super) xy:Pt,
    // Preserve original JSON vertices exactly, including their numeric type.
    pub(super) original:Option<usize>,
}
pub(super) struct EraserPath { root:Option<SweepNode>, width:f64,w:f64,h:f64 }
impl EraserPath {
    pub(super) fn new(points:&[Pt],width:f64,w:f64,h:f64)->Self {
        let p=|q:Pt|(q.0*w,q.1*h);
        let root=if points.is_empty() || !width.is_finite()||width<=0.||!w.is_finite()||!h.is_finite()||w<=0.||h<=0.||
            points.iter().any(|&q|!finite(p(q))) {None} else {
            let mut segments:Vec<_>=points.windows(2).map(|pair| {
                let (a,b)=(p(pair[0]),p(pair[1]));SweepSegment{a,b,bounds:seg_bounds(a,b)}
            }).collect();
            if segments.is_empty(){let a=p(points[0]);segments.push(SweepSegment{a,b:a,bounds:seg_bounds(a,a)});}
            Some(SweepNode::build(segments))
        };
        Self{root,width,w,h}
    }
    /// None means exact no-op. Some(empty) means fully covered, otherwise
    /// return the outside fragments in their original traversal order.
    pub(super) fn clip(&self,points:&[Pt],width:f64)->Option<Vec<Vec<ClipPoint>>> {
        let tree=self.root.as_ref()?;
        let r=(self.width+width)*0.5;
        let p=|q:Pt|(q.0*self.w,q.1*self.h);
        if points.is_empty()||!width.is_finite()||width<=0.||!r.is_finite()||
           points.iter().any(|&q|!finite(p(q)))||
           !bounds_overlap(point_bounds(points.iter().copied().map(p)),tree.bounds,r){return None;}
        let mut intervals=Vec::new();
        if points.len()==1 {
            let a=p(points[0]);tree.intervals(a,a,seg_bounds(a,a),r,&mut intervals);
            return (!intervals.is_empty()).then(Vec::new);
        }
        let vertex=|i:usize,t:f64| {
            if t<=0. {ClipPoint{xy:points[i],original:Some(i)}}
            else if t>=1. {ClipPoint{xy:points[i+1],original:Some(i+1)}}
            else {
                let (a,b)=(points[i],points[i+1]);
                ClipPoint{xy:(a.0+(b.0-a.0)*t,a.1+(b.1-a.1)*t),original:None}
            }
        };
        let mut fragments=Vec::new();let mut current=Vec::new();let mut changed=false;
        for i in 0..points.len()-1 {
            let (a,b)=(p(points[i]),p(points[i+1]));
            intervals.clear();tree.intervals(a,b,seg_bounds(a,b),r,&mut intervals);
            if intervals.is_empty() {
                if current.is_empty(){current.push(vertex(i,0.));}
                current.push(vertex(i,1.));
                continue;
            }
            changed=true;
            intervals.sort_unstable_by(|a,b|a.0.total_cmp(&b.0));
            let mut end=0.;
            for &(lo,hi) in &intervals {
                if lo>end {
                    if current.is_empty(){current.push(vertex(i,end));}
                    current.push(vertex(i,lo));
                }
                // Finish any surviving part before entering this erased interval.
                if !current.is_empty(){fragments.push(std::mem::take(&mut current));}
                end=f64::max(end,hi);
            }
            if end<1. {
                current.push(vertex(i,end));
                current.push(vertex(i,1.));
            }
        }
        if !current.is_empty(){fragments.push(current);}
        // A vertex that lies exactly on a capsule boundary after a fully
        // erased adjoining edge must not become an isolated surviving dot.
        fragments.retain(|f| f.len()>1 && f.windows(2).any(|p|p[0].xy!=p[1].xy));
        changed.then_some(fragments)
    }
}
#[cfg(test)]
fn segment_distance(a:(f32,f32),b:(f32,f32),c:(f32,f32),d:(f32,f32))->f32 {
    fn cross(a:(f32,f32),b:(f32,f32),c:(f32,f32))->f32 {
        (b.0-a.0)*(c.1-a.1)-(b.1-a.1)*(c.0-a.0)
    }
    fn near(p:(f32,f32),a:(f32,f32),b:(f32,f32))->f32 {
        let (dx,dy)=(b.0-a.0,b.1-a.1);
        let len=dx*dx+dy*dy;
        let t=if len>1e-8 {(((p.0-a.0)*dx+(p.1-a.1)*dy)/len).clamp(0.,1.)} else {0.};
        ((p.0-a.0-t*dx).powi(2)+(p.1-a.1-t*dy).powi(2)).sqrt()
    }
    if cross(a,b,c)*cross(a,b,d)<0. && cross(c,d,a)*cross(c,d,b)<0. {0.}
    else {near(a,c,d).min(near(b,c,d)).min(near(c,a,b)).min(near(d,a,b))}
}
#[cfg(test)]
fn hit(stroke:&Stroke,points:&[(f32,f32)],width:f32,w:f32,h:f32)->bool {
    let to64=|p:&[(f32,f32)]|p.iter().map(|&(x,y)|(x as f64,y as f64)).collect::<Vec<_>>();
    EraserPath::new(&to64(points),width as f64,w as f64,h as f64).clip(&to64(&stroke.points),stroke.width as f64).is_some()
}

// Keep each gesture reversible as a whole; cap stored snapshots by count/points.
fn push_ink_history(stack:&mut Vec<Snapshot>,snapshot:Snapshot){
    stack.push(snapshot);
    // Preserve the most recent operation even when a whole chapter exceeds
    // the usual history budget; otherwise Clear would not be undoable.
    while stack.len()>24 || (stack.len()>1 && (stack.iter().map(Snapshot::points).sum::<usize>()>250_000
        || stack.iter().map(Snapshot::raw_bytes).sum::<usize>()>32*1024*1024)){stack.remove(0);}
}

/// Five common colors with a dedicated wheel button. The wheel icon is
/// generated once rather than competing with the full brightness cache.
fn quick_color_ring()->ImageHandle {
    static HANDLE:std::sync::OnceLock<ImageHandle>=std::sync::OnceLock::new();
    HANDLE.get_or_init(||{
        const N:u32=28;let radius=N as f32*0.5;
        let mut pixels=Vec::with_capacity((N*N*4)as usize);
        for y in 0..N{for x in 0..N{
            let(dx,dy)=(x as f32+0.5-radius,y as f32+0.5-radius);
            let distance=dx.hypot(dy);
            let alpha=((radius+0.1-distance).clamp(0.,1.)*(distance-7.).clamp(0.,1.)*255.).round() as u8;
            let hue=(dy.atan2(dx)/std::f32::consts::TAU).rem_euclid(1.);
            let c=hsv_color(hue,1.,1.);
            pixels.extend([(c.r*255.).round()as u8,(c.g*255.).round()as u8,(c.b*255.).round()as u8,alpha]);
        }}
        ImageHandle::from_rgba(N,N,pixels)
    }).clone()
}
pub(super) fn quick_ink_colors<'a>(selected:u32,enabled:bool,color:impl Fn(u32)->Message,ring:Message)->Element<'a,Message>{
    let colors:[(u32,&str);5]=[(0x202020,t(UiKey::DrawBlack)),(0xE53935,t(UiKey::DrawRed)),(0xF9A825,t(UiKey::DrawYellow)),(0x2E7D32,t(UiKey::DrawGreen)),(0x3975B7,t(UiKey::DrawBlue))];
    let mut row=Row::new().spacing(TOOL_GAP).align_y(iced::Alignment::Center);
    for (rgb,name) in colors{
        row=row.push(tip(button(localized_text("")).width(Length::Fixed(24.)).height(Length::Fixed(24.)).padding(0)
            .style(move|_,status|button_feedback::swatch(button::Style{background:Some(Background::Color(hex(rgb))),
                border:Border{color:if rgb==selected{pal_text()}else{pal_border()},width:if rgb==selected{2.}else{1.},radius:12.0.into()},..Default::default()},status))
            .on_press_maybe(enabled.then(||color(rgb))),name,tooltip::Position::Bottom));
    }
    row.push(tip(button(container(iced::widget::image(quick_color_ring()).width(Length::Fixed(22.)).height(Length::Fixed(22.))).center(Length::Fill))
        .width(Length::Fixed(TOOL_BTN)).height(Length::Fixed(TOOL_BTN)).padding(2).style(ui_btn_style(false)).on_press_maybe(enabled.then_some(ring)),
        t(UiKey::DrawDetailedSettings),tooltip::Position::Bottom)).into()
}

impl App {
    fn close_ink_panel(&mut self) {if self.ink.panel_open{self.ink.panel_open=false;self.ink.bump_scope();}}
    pub(super) fn cancel_ink_eraser_on_transform(&mut self) {
        if self.ink.draft.as_ref().is_some_and(|d|d.pen==Pen::Eraser){self.ink.cancel();}
    }
    fn cancel_overlong_eraser(&mut self)->bool {
        if self.ink.draft.as_ref().is_some_and(|d|d.pen==Pen::Eraser&&d.limit_reached) {
            self.ink.cancel();self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawEraserTooLong);true
        }else{false}
    }
    pub(super) fn refresh_ink(&mut self) {
        let identity=self.project.as_ref().map(|p|(self.image_project_epoch,p.page_id));
        let document=(self.editor.document_instance(),self.editor.document_revision());
        if self.ink.observed_document!=document{
            self.ink.observed_document=document;self.ink.bump_scope();
            if self.ink.draft.as_ref().is_some_and(|d|d.document_instance!=document.0||d.document_revision!=document.1){self.ink.cancel();}
        }
        if self.ink.identity==identity {
            if self.active_tab()!=TabKind::Editor {if self.ink.enabled{self.ink.bump_scope();}self.ink.enabled=false;self.ink.cancel();self.close_ink_panel();}
            else if self.ink.draft.as_ref().is_some_and(|d| d.document_instance!=self.editor.document_instance() || d.document_revision!=self.editor.document_revision()) {self.ink.cancel();}
            return;
        }
        // A failed save must be explicitly resolved before navigation (gate in App::update).
        if self.ink.has_pending(){return;}
        self.ink.identity=identity;self.ink.bump_scope();
        self.ink.layer.clear();self.ink.encoded_sheets=None;self.ink.undo.clear();self.ink.redo.clear();self.ink.raw=None;
        self.ink.load_failed=false;self.ink.enabled=false;self.ink.cancel();self.close_ink_panel();
        if let Some(project)=&self.project {
            match project.db.get_page_ink_raw(project.page_id) {
                Ok(None)=>{},
                Ok(Some(raw))=>{
                    match decode(&raw) {
                        Ok(layer)=>{self.ink.layer=layer;}
                        Err(_)=>{self.ink.load_failed=true;self.set_notice_label(NoticeKind::General,UiKey::DrawInvalidInkFormat);}
                    }
                    // Remember exact observed bytes even if unreadable;
                    // editing remains disabled, deletion still needs consent.
                    self.ink.raw=Some(raw);
                },
                Err(error)=>{self.ink.load_failed=true;self.set_notice_args(NoticeKind::General,UiKey::DrawInkReadFailed,vec![("error",crate::i18n_core_error::core_error_arg(&error))]);}
            }
        }
    }

    pub(super) fn tree_delete_ink_matches(&self,page_id:i64,expected:Option<&str>)->bool{
        self.ink.identity==Some((self.image_project_epoch,page_id))
            &&self.ink.raw.as_deref()==expected
            &&!(self.ink.load_failed&&self.ink.raw.is_none())
    }

    // Only re-read the saved layer after a rejected deletion. No attempt to
    // finish, discard or overwrite an in-progress stroke or failed save.
    pub(super) fn refresh_tree_delete_ink(&mut self)->Result<(),String>{
        let project=self.project.as_ref().ok_or(t(UiKey::DrawProjectClosed))?;
        let id=project.page_id;
        let raw=project.db.get_page_ink_raw(id).map_err(|e|e.to_string())?;
        if self.tree_delete_ink_matches(id,raw.as_deref()){return Ok(());}
        if self.ink.has_pending()||self.ink.draft.is_some(){
            return Err(t(UiKey::DrawInkDraftKept).into());
        }
        let decoded=raw.as_deref().map(decode).transpose();
        self.ink.identity=Some((self.image_project_epoch,id));
        self.ink.raw=raw;self.ink.encoded_sheets=None;self.ink.undo.clear();self.ink.redo.clear();
        match decoded{
            Ok(layer)=>{self.ink.layer=layer.unwrap_or_default();self.ink.load_failed=false;Ok(())}
            Err(error)=>{
                self.ink.layer.clear();self.ink.load_failed=true;self.ink.enabled=false;self.close_ink_panel();Err(error)
            }
        }
    }

    /// Keep a failed commit visible for explicit retry/discard; navigation and
    /// close requests cannot silently lose it. Never overwrite another writer.
    pub(super) fn ink_commit_pending(&mut self)->bool {
        let Some(pending)=self.ink.pending.as_ref() else{return true;};
        let Some(project)=self.project.as_ref() else{return false;};
        if self.ink.identity!=Some((self.image_project_epoch,project.page_id)){return false;}
        // A single-sheet commit retains the existing cached encoding fast
        // path. Whole-layer clear/undo uses one verified compare-and-swap,
        // never a sequence of independent writes per sheet.
        if self.ink.encoded_sheets.is_none(){self.ink.encoded_sheets=Some(encode_sheets(&self.ink.layer));}
        let cache=self.ink.encoded_sheets.as_mut().expect("ink encoding cache");
        let replacement=match &pending.snapshot{
            Snapshot::Sheet(sheet,strokes) if !strokes.is_empty()=>Some(encode_sheet(*sheet,strokes)),
            _=>None,
        };
        let encoded=match &pending.snapshot{
            Snapshot::Sheet(sheet,_)=>compose_encoded(cache,Some((*sheet,replacement.as_deref()))),
            Snapshot::Whole{layer,raw}=>raw.clone().unwrap_or_else(||compose_encoded(&encode_sheets(layer),None)),
        };
        if encoded.len()>MAX_INK_BYTES {
            self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawLayerTooLarge);
            return false;
        }
        match project.db.save_page_ink_verified(project.page_id,self.ink.raw.as_deref(),&encoded) {
            Ok(())=>{
                let pending=self.ink.pending.take().expect("pending");
                let previous=match pending.snapshot{
                    Snapshot::Sheet(sheet,strokes)=>{
                        let previous=self.ink.layer.remove(&sheet).unwrap_or_default();
                        if !strokes.is_empty(){self.ink.layer.insert(sheet,strokes);}
                        if let Some(replacement)=replacement{cache.insert(sheet,replacement);}
                        else{cache.remove(&sheet);}
                        Snapshot::Sheet(sheet,previous)
                    }
                    Snapshot::Whole{layer,..}=>{
                        let previous=std::mem::replace(&mut self.ink.layer,layer);
                        *cache=encode_sheets(&self.ink.layer);
                        Snapshot::Whole{layer:previous,raw:self.ink.raw.take()}
                    }
                };
                match pending.history {
                    History::Normal=>{
                        self.ink.redo.clear();
                        push_ink_history(&mut self.ink.undo,previous);
                    }
                    History::Undo=>{
                        self.ink.undo.pop();
                        push_ink_history(&mut self.ink.redo,previous);
                    }
                    History::Redo=>{
                        self.ink.redo.pop();
                        push_ink_history(&mut self.ink.undo,previous);
                    }
                }
                self.ink.raw=Some(encoded);
                // Each verified history/ink commit paints a new undo/redo
                // target; old native history clicks cannot consume it.
                self.ink.bump_scope();
                self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawInkSaved);true
            }
            Err(error)=>{
                self.set_notice_args(NoticeKind::General,UiKey::DrawSaveInkFailed,vec![("error",crate::i18n_core_error::core_error_arg(&error))]);false
            }
        }
    }

    /// Check native input before generic dirty-form/navigation gates. Old
    /// drawing controls and old mouse gestures must not consume a new owner.
    pub(super) fn ink_native_action_current(&self,action:&Action)->bool{
        let Action::Scoped{scope,gesture,action}=action else{return true;};
        if *scope!=self.ink.scope()||scope.document!=(self.editor.document_instance(),self.editor.document_revision())
            ||self.active_tab()!=TabKind::Editor||self.project.is_none()||self.ink.has_pending()||self.ink.load_failed
            ||self.float_kind_open(FloatKind::Object){return false;}
        if let Some(id)=gesture{
            if !self.ink.drawing()||self.ink.panel_visible(){return false;}
            match action.as_ref(){
                Action::Begin(_)=>*id>self.ink.last_native_gesture,
                Action::Move(_)|Action::Edge(_)|Action::Finish(_)|Action::Cancel=>self.ink.native_gesture==Some(*id),
                _=>false,
            }
        }else{
            match action.as_ref(){
                Action::PanelToggle=>true,
                Action::Undo|Action::Redo=>self.ink.mode()&&self.ink.can_step_history(matches!(action.as_ref(),Action::Redo)),
                Action::FinishDrawing|Action::AdjacentTool{..}|Action::QuickColor(_)|Action::PaletteRing=>self.ink.mode()&&!self.ink.panel_visible(),
                Action::Clear=>self.ink.mode()&&!self.ink.panel_visible()&&self.ink.layer.values().any(|strokes|!strokes.is_empty()),
                Action::PanelClose|Action::Tool(_)|Action::Color(_)|Action::ColorAccent|Action::ColorInput(_)|Action::ColorApply|Action::HueSat(..)|Action::Brightness(_)|Action::Width(_)=>self.ink.mode()&&self.ink.panel_visible(),
                _=>false,
            }
        }
    }

    pub(super) fn ink_action(&mut self,action:Action){
        self.refresh_ink();
        if let Action::Scoped{scope,gesture,action:inner}=action{
            let scoped=Action::Scoped{scope,gesture,action:inner};
            if !self.ink_native_action_current(&scoped){return;}
            let Action::Scoped{action:inner,..}=scoped else{unreachable!()};
            let begin=matches!(inner.as_ref(),Action::Begin(_));
            let finished=matches!(inner.as_ref(),Action::Finish(_)|Action::Cancel);
            // Once emitted, a native Begin cannot start an older gesture
            // after a newer press (even in the same page/session).
            if begin{if let Some(id)=gesture{self.ink.last_native_gesture=id;self.ink.cancel();}}
            self.ink_action(*inner);
            if begin&&self.ink.draft.is_some(){self.ink.native_gesture=gesture;}
            if finished&&self.ink.native_gesture==gesture{self.ink.native_gesture=None;}
            return;
        }
        match action {
            Action::Retry=>{self.ink_commit_pending();return;}
            Action::Discard=>{
                self.ink.pending=None;self.ink.identity=None;
                self.refresh_ink();self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawInkDiscarded);return;
            }
            _=>{}
        }
        if self.ink.has_pending() || self.ink.load_failed || self.active_tab()!=TabKind::Editor || self.project.is_none(){return;}
        match action {
            Action::Toggle=>{self.ink.enabled=!self.ink.enabled;self.ink.bump_scope();self.ink.cancel();self.close_ink_panel();self.drag_link=None;self.link_hover=None;self.font_preview=None;self.font_grid_open=false;}
            Action::PanelToggle=>{
                if self.ink.enabled {
                    self.ink_action(Action::FinishDrawing);
                } else {
                    self.ink_action(Action::Toggle);
                    if self.ink.pen==Pen::Eraser {
                        self.ink.pen=Pen::Pencil;self.ink.width=Pen::Pencil.width();self.ink.bump_scope();
                    }
                    // The compact strip is the drawing UI. Only PaletteRing
                    // opens detailed settings; this trigger always toggles mode.
                    self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawInkToolsAboveFinish);
                }
            }
            Action::FinishDrawing=>{
                if self.ink.enabled {
                    self.ink_action(Action::Toggle);
                    self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawInkFinished);
                }
            }
            Action::PanelClose=>{self.close_ink_panel();self.ink.cancel();}
            Action::AdjacentTool{pen,document_instance}=>{
                // Only the live drawing controls from this document may
                // select a tool. Never reopen drawing after a delayed click.
                if !self.ink.mode()||self.ink.panel_visible()||self.editor.document_instance()!=document_instance{return;}
                if self.ink.pen!=pen{self.ink_action(Action::Tool(pen));}
            }
            Action::Tool(pen)=>{
                self.ink.pen=pen;self.ink.width=pen.width();self.ink.cancel();self.ink.bump_scope();
                if pen==Pen::Eraser{self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawInkEraserStatus);}else{self.set_notice_args(i18n_notice::Kind::General,UiKey::DrawInkPenStatus,vec![("p0",i18n_notice::Arg::catalog(pen.label_key(),vec![]))]);}
            }
            Action::QuickColor(rgb) if self.ink.mode()&&!self.ink.panel_visible()=>{
                self.ink.cancel();self.ink.set_rgb(rgb);self.ink.bump_scope();
            }
            Action::PaletteRing if self.ink.mode()&&!self.ink.panel_visible()=>{
                self.ink.cancel();self.ink.panel_open=true;self.ink.bump_scope();
            }
            Action::Clear if self.ink.mode()&&!self.ink.panel_visible()&&self.ink.layer.values().any(|strokes|!strokes.is_empty())=>{
                self.ink.cancel();
                self.ink.pending=Some(Pending{snapshot:Snapshot::Whole{layer:Layer::new(),raw:None},history:History::Normal});
                if self.ink_commit_pending(){self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawInkChapterCleared);}
            }
            Action::Color(rgb)=>self.ink.set_rgb(rgb),
            Action::ColorAccent=>self.ink.reset_color_to_accent(),
            Action::ColorInput(value)=>self.ink.color_input=Some(value.chars().take(7).collect()),
            Action::ColorApply=>{
                // Confirming the displayed automatic color must not pin the
                // current theme accent as an explicit override across later changes.
                if self.ink.color_input.is_none(){return;}
                let displayed=self.ink.displayed_color_input();
                let input=displayed.trim_start_matches('#');
                if input.len()==6 {
                    if let Ok(rgb)=u32::from_str_radix(input,16){self.ink.set_rgb(rgb);return;}
                }
                self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawInkInvalidHex);
            }
            Action::HueSat(h,s) if h.is_finite()&&s.is_finite()=>{
                let (_,_,v)=self.ink.color_hsv();
                self.ink.set_wheel_hsv((h.rem_euclid(1.),s.clamp(0.,1.),v));
            }
            Action::Brightness(v) if v.is_finite()=>{
                let (h,s,_)=self.ink.color_hsv();
                self.ink.set_wheel_hsv((h,s,v.clamp(0.,1.)));
            }
            Action::Width(width) if width.is_finite()=>self.ink.width=width.clamp(1.,32.),
            Action::Begin(point) if self.ink.drawing() && point.sheet<self.layout.pages.len() &&
                (0.0..=1.0).contains(&point.x) && (0.0..=1.0).contains(&point.y)=>{
                let preview=(self.ink.pen==Pen::Eraser).then(||ErasePreview::new(self.ink.strokes(point.sheet),self.layout.config.page_width as f64,self.layout.config.page_height as f64));
                self.ink.draft=Some(Draft{point,points:vec![(point.x,point.y)],pen:self.ink.pen,rgb:self.ink.effective_rgb(),width:self.ink.width,document_instance:self.editor.document_instance(),document_revision:self.editor.document_revision(),limit_reached:false,eraser_preview:preview,edge_reached:false});
                self.ink.update_eraser_preview();
            }
            Action::Move(point)=>{
                // An already queued move across a page before Begin was
                // reduced has no reliable edge intersection. Cancel safely.
                if self.ink.draft.as_ref().is_some_and(|d|d.pen==Pen::Eraser&&!d.edge_reached&&d.point.sheet!=point.sheet){self.ink.cancel();return;}
                self.ink.push_point(point);
                if self.cancel_overlong_eraser(){return;}
                if self.ink.draft.as_ref().is_some_and(|d|d.limit_reached){self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawInkStrokeLimit);}
            },
            Action::Edge(point)=>{
                if self.ink.draft.as_ref().is_some_and(|d|d.pen==Pen::Eraser&&!d.edge_reached){
                    self.ink.push_point(point);
                    if self.cancel_overlong_eraser(){return;}
                    if let Some(draft)=self.ink.draft.as_mut(){draft.edge_reached=true;}
                }
            }
            Action::Finish(point)=>{
                if point.is_some_and(|p|self.ink.draft.as_ref().is_some_and(|d|d.pen==Pen::Eraser&&!d.edge_reached&&d.point.sheet!=p.sheet)){self.ink.cancel();return;}
                if let Some(point)=point{self.ink.push_point(point);}
                if self.cancel_overlong_eraser(){return;}
                let Some(draft)=self.ink.draft.take() else{return;};
                if draft.document_instance!=self.editor.document_instance() || draft.document_revision!=self.editor.document_revision(){return;}
                let sheet=draft.point.sheet;
                let before=self.ink.layer.get(&sheet).map(Vec::as_slice).unwrap_or(&[]);
                let strokes=if draft.pen==Pen::Eraser {
                    let Some(preview)=draft.eraser_preview else{return;};
                    if !preview.oversized.is_empty(){self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawInkEraseTooManyPoints);return;}
                    if preview.replacements.is_empty(){if draft.limit_reached{self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawInkStrokeLimit);}return;}
                    let strokes=preview.strokes(before).cloned().collect::<Vec<_>>();
                    if strokes.as_slice()==before {if draft.limit_reached{self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawInkStrokeLimit);}return;}
                    strokes
                }else{
                    let mut strokes=before.to_vec();
                    strokes.push(Stroke{rgb:draft.rgb,width:draft.width,opacity:draft.pen.opacity(),points:draft.points});
                    strokes
                };
                self.ink.pending=Some(Pending{snapshot:Snapshot::Sheet(sheet,strokes),history:History::Normal});
                if self.ink_commit_pending()&&draft.limit_reached{self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawInkStrokeLimit);}
            }
            Action::Undo|Action::Redo=>{
                self.ink.cancel();
                let redo=matches!(action,Action::Redo);
                let stack=if redo{&self.ink.redo}else{&self.ink.undo};
                if let Some(snapshot)=stack.last().cloned(){
                    self.ink.pending=Some(Pending{snapshot,history:if redo{History::Redo}else{History::Undo}});
                    self.ink_commit_pending();
                }
            }
            Action::Cancel=>self.ink.cancel(),
            _=>{}
        }
    }

    pub(super) fn ink_pencil_button(&self)->Element<'_,Message>{
        // Match the single 48x28 map control: the selected drawing tool
        // plus an always-visible 13px effective color swatch.
        let active=self.ink.mode();
        let rgb=self.ink.effective_rgb();
        let ink_icon=self.ink.pen.icon();
        let pencil=self.motion_dropdown(popup_motion::Quick::Ink,self.ink.panel_visible(),tip(button(row![
            toolbar_icon(ink_icon,active),
            container(localized_text("")).width(Length::Fixed(13.)).height(Length::Fixed(13.))
                .style(move |_| container::Style {
                    background:Some(Background::Color(hex(rgb))),
                    border:Border{color:pal_muted(),width:1.,radius:2.0.into()}, ..Default::default()
                }),
        ].spacing(5).align_y(iced::Alignment::Center))
            .width(Length::Fixed(48.)).height(Length::Fixed(TOOL_BTN)).padding([4,6])
            .style(ui_btn_style(active)).on_press(self.ink.control(Action::PanelToggle)),
            f(UiKey::DrawEditorTooltipTemplate,&[("p0",if active {t(UiKey::DrawFinish)}else{t(UiKey::DrawEditorOverTextTooltip)}),("rgb",&format!("{rgb:06x}")),("p1",if self.ink.rgb.is_none(){t(UiKey::DrawAccentSuffix)}else{""})]),tooltip::Position::Bottom).into(),
            ||self.ink_panel(),PANEL_W,self.ink.control(Action::PanelClose));
        if active && !self.ink.panel_visible() {
            let finish=button(row![toolbar_icon(ICON_SELECT,true),localized_text(t(UiKey::DrawFinish)).size(FONT_UI).wrapping(iced::widget::text::Wrapping::None)].spacing(4).align_y(iced::Alignment::Center))
                .width(Length::Fixed(DRAW_FINISH_W)).height(Length::Fixed(TOOL_BTN)).padding([4,6])
                .style(ui_btn_style(true)).on_press_maybe((!self.ink.has_pending()).then_some(self.ink.control(Action::FinishDrawing)));
            let mut quick=Row::new().spacing(TOOL_GAP).align_y(iced::Alignment::Center);
            for pen in [Pen::Pencil,Pen::Marker,Pen::Pen,Pen::Brush,Pen::Eraser]{
                quick=quick.push(tip(button(container(toolbar_icon(pen.icon(),self.ink.pen==pen)).center(Length::Fill))
                    .width(Length::Fixed(TOOL_BTN)).height(Length::Fixed(TOOL_BTN)).padding(4)
                    .style(ui_btn_style(self.ink.pen==pen))
                    .on_press_maybe((!self.ink.has_pending()&&!self.ink.load_failed).then_some(self.ink.control(Action::AdjacentTool{pen,document_instance:self.editor.document_instance()}))),
                    pen.label(),tooltip::Position::Bottom));
            }
            quick=quick.push(tip(button(container(toolbar_icon(include_bytes!("../assets/icons/map-clear-drawings.svg"),false)).center(Length::Fill))
                .width(Length::Fixed(TOOL_BTN)).height(Length::Fixed(TOOL_BTN)).padding(4).style(ui_btn_style(false))
                .on_press_maybe(self.ink.layer.values().any(|strokes|!strokes.is_empty()).then_some(self.ink.control(Action::Clear))),
                t(UiKey::DrawClearChapter),tooltip::Position::Bottom));
            let colors=quick_ink_colors(self.ink.effective_rgb(),true,|rgb|self.ink.control(Action::QuickColor(rgb)),self.ink.control(Action::PaletteRing));
            let strip=container(column![quick,colors,finish].spacing(TOOL_GAP)
                .align_x(iced::Alignment::Center)).padding(4).style(popup_box_style);
            toolbar_dropdown::adjacent_action(pencil,strip.into())
        } else {pencil}
    }

    pub(super) fn ink_panel(&self)->Element<'_,Message>{
        if self.ink.has_pending(){
            return column![localized_text(t(UiKey::DrawPendingTitle)).color(pal_muted()).size(FONT_UI),
                row![text_btn(t(UiKey::DrawRetry),Message::Ink(Action::Retry)),
                    text_btn(t(UiKey::DrawDiscardLastChange),Message::Ink(Action::Discard))].spacing(TOOL_GAP)].spacing(8).into();
        }
        let mut pens=Row::new().spacing(TOOL_GAP).align_y(iced::Alignment::Center);
        for pen in [Pen::Pencil,Pen::Marker,Pen::Pen,Pen::Brush,Pen::Eraser] {
            pens=pens.push(outlined_icon_button(pen.icon(),pen.label(),self.ink.control(Action::Tool(pen)),self.ink.pen==pen,TOOL_BTN,TOOL_BTN));
        }
        let mut colors=Row::new().spacing(TOOL_GAP).align_y(iced::alignment::Vertical::Center);
        let accent=pal_accent_rgb();let automatic=self.ink.rgb.is_none();
        let swatch=|rgb:u32,selected:bool,message:Message|{
            button(localized_text("")).width(Length::Fixed(22.)).height(Length::Fixed(22.))
                .style(move|_,status|button_feedback::swatch(button::Style{background:Some(Background::Color(hex(rgb))),
                    border:Border{color:if selected {pal_text()}else{pal_border()},width:if selected {2.}else{1.},radius:11.0.into()},..Default::default()},status))
                .on_press(message)
        };
        colors=colors.push(tip(swatch(accent,automatic,self.ink.control(Action::ColorAccent)),t(UiKey::DrawThemeAccent),tooltip::Position::Bottom));
        for (rgb,name) in [(0x202020,t(UiKey::DrawBlack)),(0xE53935,t(UiKey::DrawRed)),(0xF9A825,t(UiKey::DrawYellow)),(0x2E7D32,t(UiKey::DrawGreen)),(0x3975B7,t(UiKey::DrawBlue)),(0x5E35B1,t(UiKey::DrawPurple))] {
            colors=colors.push(tip(swatch(rgb,self.ink.rgb==Some(rgb),self.ink.control(Action::Color(rgb))),name,tooltip::Position::Bottom));
        }
        let hsv=self.ink.color_hsv();
        let wheel=Stack::with_children(vec![
            iced::widget::image(color_wheel_texture(hsv.2))
                .width(Length::Fixed(INK_COLOR_WHEEL_SIZE)).height(Length::Fixed(INK_COLOR_WHEEL_SIZE)).into(),
            Canvas::new(ColorWheel { hsv, ink: true,palette_request:None,ink_scope:Some(self.ink.scope()) })
                .width(Length::Fixed(INK_COLOR_WHEEL_SIZE)).height(Length::Fixed(INK_COLOR_WHEEL_SIZE)).into(),
        ]);
        let rgb=self.ink.effective_rgb();
        let sample=container(localized_text("")).width(Length::Fixed(22.)).height(Length::Fixed(22.))
            .style(move|_|container::Style{background:Some(Background::Color(hex(rgb))),border:Border{color:pal_border(),width:1.,radius:11.0.into()},..Default::default()});
        let color_details=column![
            row![sample,world_form::local_clipboard_field(text_input("#RRGGBB",&self.ink.displayed_color_input()).size(FONT_UI).width(Length::Fixed(82.))
                .on_input(|s|self.ink.control(Action::ColorInput(s))).on_submit(self.ink.control(Action::ColorApply)).into())]
                .spacing(4).align_y(iced::Alignment::Center),
            text_btn(t(UiKey::DrawOk),self.ink.control(Action::ColorApply)),
            localized_text(t(UiKey::DrawBrightness)).size(FONT_SMALL),
            iced::widget::slider(0.0..=1.0,hsv.2,|v|self.ink.control(Action::Brightness(v))).step(0.01_f32).width(Length::Fill),
        ].spacing(4).width(Length::Fill);
        column![
            pens,
            row![wheel,color_details].spacing(8).align_y(iced::Alignment::Center),
            colors,
            row![localized_text(t(UiKey::DrawThickness)).size(FONT_SMALL),iced::widget::slider(1.0..=32.0,self.ink.width,|v|self.ink.control(Action::Width(v))).step(0.5_f32).width(Length::Fill),
                localized_text(format!("{:.1}",self.ink.width)).size(FONT_SMALL)].spacing(8).align_y(iced::alignment::Vertical::Center),
        ].spacing(8).into()
    }

}

/// One separate renderer batch above all text and images. Clip each sheet,
/// and only visit the visible page range; no scan of distant annotations.
pub(super) fn overlay(ink:&State,renderer:&Renderer,bounds:Rectangle,layout:&DocumentLayout,visible:Rectangle,cursor:mouse::Cursor)->Vec<(Rectangle,canvas::Geometry)>{
    let(scale,left)=page_geometry(bounds.width,layout.config.page_width);
    let w=layout.config.page_width*scale;
    let h=layout.config.page_height*scale;
    let stride=h+SCREEN_GAP;
    let range=visible_page_range(layout.pages.len(),stride,visible);
    let draft=ink.current_draft();
    let eraser=if ink.erasing()&&!ink.panel_visible(){
        let width=ink.draft.as_ref().filter(|d|d.pen==Pen::Eraser).map_or(ink.width,|d|d.width);
        at(layout,bounds,cursor).map(|p|(p.sheet,(p.x,p.y),width))
    }else{None};
    if !range.clone().any(|sheet|!ink.strokes(sheet).is_empty() || draft.as_ref().is_some_and(|(p,_)|*p==sheet) || eraser.is_some_and(|(p,_,_)|p==sheet)){return Vec::new();}
    let mut result=Vec::new();
    for sheet in range {
        if ink.strokes(sheet).is_empty() && !draft.as_ref().is_some_and(|(p,_)|*p==sheet) && !eraser.is_some_and(|(p,_,_)|p==sheet){continue;}
        let top=PAGE_TOP_GAP+sheet as f32*stride;
        let local_paper=Rectangle::new(Point::new(left,top),Size::new(w,h));
        let Some(clip)=local_paper.intersection(&visible)else{continue;};
        let mut frame=clipped_frame(renderer,bounds);
        let draw=|frame:&mut canvas::Frame,stroke:&Stroke|{
            let mut color=hex(stroke.rgb);color.a=stroke.opacity;
            let width=stroke.width*scale;
            let xy=|(x,y):(f32,f32)|Point::new(left+x*w,top+y*h);
            let (minx,miny,maxx,maxy)=stroke.points.iter().fold((f32::INFINITY,f32::INFINITY,f32::NEG_INFINITY,f32::NEG_INFINITY),|(a,b,c,d),&(x,y)|(a.min(x),b.min(y),c.max(x),d.max(y)));
            let margin=width/2.+2.;
            if left+maxx*w+margin<clip.x || left+minx*w-margin>clip.x+clip.width || top+maxy*h+margin<clip.y || top+miny*h-margin>clip.y+clip.height{return;}
            if stroke.points.len()==1 {
                frame.fill(&canvas::Path::circle(xy(stroke.points[0]),width/2.),color);
            } else {
                // Fill the stroked outline once. The software renderer culls
                // raw horizontal/vertical centerlines as zero-area rectangles;
                // its stroke bounds also omit width when deciding paper clips.
                // A real outline has area and correct full-width bounds. Filling
                // once preserves the marker's alpha at joins and self-crossings.
                let mut line=tiny_skia::PathBuilder::new();
                let start=xy(stroke.points[0]); line.move_to(start.x,start.y);
                for &p in &stroke.points[1..] { let p=xy(p); line.line_to(p.x,p.y); }
                let style=tiny_skia::Stroke { width, line_cap:tiny_skia::LineCap::Round,
                    line_join:tiny_skia::LineJoin::Round, ..Default::default() };
                if let Some(outline)=line.finish().and_then(|path|path.stroke(&style,2.0)) {
                    let point=|p:tiny_skia::Point|Point::new(p.x,p.y);
                    let path=canvas::Path::new(|b| {
                        for segment in outline.segments() { match segment {
                            tiny_skia::PathSegment::MoveTo(p)=>b.move_to(point(p)),
                            tiny_skia::PathSegment::LineTo(p)=>b.line_to(point(p)),
                            tiny_skia::PathSegment::QuadTo(a,p)=>b.quadratic_curve_to(point(a),point(p)),
                            tiny_skia::PathSegment::CubicTo(a,c,p)=>b.bezier_curve_to(point(a),point(c),point(p)),
                            tiny_skia::PathSegment::Close=>b.close(),
                        } }
                    });
                    frame.fill(&path,color);
                } else { frame.fill(&canvas::Path::circle(start,width/2.),color); }
            }
        };
        if let Some(preview)=ink.draft.as_ref().filter(|d|d.point.sheet==sheet).and_then(|d|d.eraser_preview.as_ref()) {
            for stroke in preview.strokes(ink.strokes(sheet)){draw(&mut frame,stroke);}
        }else{for stroke in ink.strokes(sheet){draw(&mut frame,stroke);}}
        if let Some((_,stroke))=draft.as_ref().filter(|(p,_)|*p==sheet){draw(&mut frame,stroke);}
        if let Some((_,(x,y),width))=eraser.filter(|(p,_,_)|*p==sheet){
            frame.stroke(&canvas::Path::circle(Point::new(left+x*w,top+y*h),width*scale*0.5),
                canvas::Stroke::default().with_color(pal_muted()).with_width(1.));
        }
        let paper=Rectangle::new(Point::new(bounds.x+left,bounds.y+top),Size::new(w,h));
        result.push((paper,frame.into_geometry()));
    }
    result
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn ink_roundtrip_and_crossing_eraser(){
        let stroke=Stroke{rgb:0x123456,width:4.,opacity:0.3,points:vec![(0.2,0.2),(0.8,0.8)]};
        let layer=BTreeMap::from([(999,vec![stroke.clone()])]);
        assert_eq!(decode(&encode(&layer)).unwrap(),layer);
        assert!(hit(&stroke,&[(0.2,0.8),(0.8,0.2)],2.,800.,1100.));
        assert!(!hit(&stroke,&[(0.01,0.99)],2.,800.,1100.));
        assert!(decode(r#"{"version":2,"pages":[]}"#).is_err());
    }
    #[test]fn partial_capsule_clipping_preserves_sparse_segments_and_tangents(){
        let line=[(0.,0.),(100.,0.)];
        let cutter=EraserPath::new(&[(50.,-20.),(50.,20.)],18.,1.,1.);
        let parts=cutter.clip(&line,2.).unwrap();
        assert_eq!(parts.len(),2);
        let near=|a:f64,b:f64|(a-b).abs()<1e-8;
        assert_eq!(parts[0][0],ClipPoint{xy:line[0],original:Some(0)});
        assert_eq!(parts[1][1],ClipPoint{xy:line[1],original:Some(1)});
        assert!(near(parts[0][1].xy.0,40.)&&near(parts[1][0].xy.0,60.));
        assert_eq!(parts[0][1].original,None);
        assert!(cutter.clip(&[(50.,0.)],2.).unwrap().is_empty());
        assert!(cutter.clip(&[(10.,0.)],2.).is_none());
        assert!(EraserPath::new(&[(50.,10.)],18.,1.,1.).clip(&line,2.).is_none());
        assert!(EraserPath::new(&[(20.,10.),(80.,10.)],18.,1.,1.).clip(&line,2.).is_none());
        let dot=EraserPath::new(&[(0.,0.)],18.,1.,1.).clip(&line,2.).unwrap();
        assert_eq!(dot.len(),1);assert!(near(dot[0][0].xy.0,10.));
        let multi=[(0.,0.),(25.,0.),(75.,0.),(100.,0.)];
        let sweep=EraserPath::new(&[(20.,-100.),(20.,100.),(80.,100.),(80.,-100.)],8.,1.,1.);
        let parts=sweep.clip(&multi,2.).unwrap();
        assert_eq!(parts.len(),3);
        assert!(near(parts[0].last().unwrap().xy.0,15.)&&near(parts[1][0].xy.0,25.)&&near(parts[1].last().unwrap().xy.0,75.)&&near(parts[2][0].xy.0,85.));
        // Rectangular page scale: equal normalized offsets are not equal distances.
        let page=EraserPath::new(&[(0.5,0.4),(0.5,0.6)],18.,200.,1000.);
        let parts=page.clip(&[(0.1,0.5),(0.9,0.5)],2.).unwrap();
        assert_eq!(parts.len(),2);
        assert!(near(parts[0].last().unwrap().xy.0,0.45)&&near(parts[1][0].xy.0,0.55));
        // Repeated crossing intervals merge without phantom fragments; BVH branch.
        let mut repeated=Vec::new();for i in 0..20 {repeated.push((50.,if i%2==0 {-20.}else{20.}));}
        assert_eq!(EraserPath::new(&repeated,18.,1.,1.).clip(&line,2.).unwrap(),cutter.clip(&line,2.).unwrap());
    }
    #[test]fn ink_paper_coordinates_reject_gap_and_margin_at_different_zoom(){
        let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        let doc=Document::from_html("<p>Test</p>");
        let layout=DocumentLayout::compute(&doc,LayoutConfig::default(),&writer_world_core::layout::FixedMeasurer::default());
        for width in [887.,2200.] {
            let bounds=Rectangle::new(Point::new(140.,-55.),Size::new(width,2400.));
            let (s,left)=page_geometry(width,layout.config.page_width);
            let x=left+layout.config.page_width*s*0.25;
            let y=PAGE_TOP_GAP+layout.config.page_height*s*0.5;
            let p=at(&layout,bounds,mouse::Cursor::Available(Point::new(bounds.x+x,bounds.y+y))).unwrap();
            assert_eq!(p.sheet,0); assert!((p.x-0.25).abs()<0.0001);assert!((p.y-0.5).abs()<0.0001);
            assert!(at(&layout,bounds,mouse::Cursor::Available(Point::new(bounds.x+x,bounds.y+PAGE_TOP_GAP+layout.config.page_height*s+SCREEN_GAP/2.))).is_none());
        }
    }
}

#[cfg(test)]
mod actual_ink_tests {
    use super::*;
    use iced::advanced::{layout,renderer,widget::Tree,Widget};

    fn send(app:&mut App,a:Action){let _=app.update(Message::Ink(a));}
    fn fixture()->(tempfile::TempDir,PathBuf,i64,i64,App){
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("ink.nw");
        let db=ProjectDatabase::open(&path).unwrap();
        let a=db.create_page("Ink manuscript",PageKind::Page,None).unwrap();
        let b=db.create_page("Other",PageKind::Page,None).unwrap();
        db.update_page(a,&PagePatch{content:Some("<p><a href='https://example.test/'>Writer World</a> пометки</p>".into()),..PagePatch::default()}).unwrap();
        drop(db);
        let(mut app,_)=App::new();app.open_path(path.clone());app.refresh_ink();
        assert_eq!(app.project.as_ref().unwrap().page_id,a);
        (dir,path,a,b,app)
    }

    #[test]
    fn audit56_actual_hex_field_russian_clipboard_and_palette_focus() {
        use iced::advanced::{Clipboard,clipboard::Kind,Shell,Layout};
        use keyboard::key::Code;
        use crate::toolbar_dropdown::tests::{locate,geometry,frame,actual_history_key};
        #[derive(Default)]struct LocalClipboard(Option<String>);
        impl Clipboard for LocalClipboard{
            fn read(&self,_:Kind)->Option<String>{self.0.clone()}
            fn write(&mut self,_:Kind,value:String){self.0=Some(value);}
        }
        let temp=tempfile::tempdir().unwrap();
        let mut defects=vec![];
        for (locale,size,dark) in [(i18n::Locale::Ru,Size::new(1500.,800.),false),(i18n::Locale::Es,Size::new(1920.,900.),true)]{
            let tag=format!("{}-{}",locale.code(),size.width as u32);
            settings::with_test_file(temp.path().join(format!("{tag}.json")),||{
                let path=temp.path().join(format!("{tag}.nw"));let db=ProjectDatabase::open(&path).unwrap();
                let page=db.create_page("Рукопись",PageKind::Page,None).unwrap();
                db.update_page(page,&PagePatch{content:Some("<p>Авторская запись</p>".into()),..PagePatch::default()}).unwrap();
                let (mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(path.clone());
                let _=app.update(Message::WindowResized(win,size.width,size.height));let _=app.update(Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                app.settings.language=locale;app.show_pages=true;app.show_world=true;
                let original=db.get_page(page).unwrap().unwrap();
                let mut tree=Tree::empty();let mut cb=LocalClipboard::default();
                let native=|app:&mut App,tree:&mut Tree,cb:&mut LocalClipboard,at:Point,event:Event|{
                    let mut view=app.main_view();tree.diff(view.as_widget());
                    let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                    let node=view.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
                    let mut out=vec![];let mut sh=Shell::new(&mut out);
                    let status=if let Some(mut overlay)=view.as_widget_mut().overlay(tree,Layout::new(&node),&r,iced::Vector::ZERO){
                        let n=overlay.layout(&r,size);overlay.on_event(event.clone(),Layout::new(&n),mouse::Cursor::Available(at),&r,cb,&mut sh)
                    }else{event::Status::Ignored};
                    let status=if status==event::Status::Ignored{view.as_widget_mut().on_event(tree,event.clone(),Layout::new(&node),mouse::Cursor::Available(at),&r,cb,&mut sh,&Rectangle::with_size(size))}else{status};
                    drop(sh);drop(view);
                    for m in out.iter().cloned(){let _=app.update(m);}
                    let relay=App::keyboard_message(&event,status,win);if let Some(m)=relay.clone(){let _=app.update(m);}
                    eprintln!("HEX {tag} {event:?} status={status:?}, native={out:?}, relay={relay:?}");
                    status
                };
                let focus=|app:&mut App,tree:&mut Tree,cb:&mut LocalClipboard,at:Point|{
                    for ev in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{native(app,tree,cb,at,Event::Mouse(ev));}
                };
                let key=|app:&mut App,tree:&mut Tree,cb:&mut LocalClipboard,at:Point,ch:&str,code:Code|{
                    let k=Key::Character(ch.into());let mods=Modifiers::CTRL;
                    native(app,tree,cb,at,Event::Keyboard(keyboard::Event::ModifiersChanged(mods)));
                    let status=native(app,tree,cb,at,Event::Keyboard(keyboard::Event::KeyPressed{key:k.clone(),modified_key:k.clone(),physical_key:keyboard::key::Physical::Code(code),location:keyboard::Location::Standard,modifiers:mods,text:None}));
                    native(app,tree,cb,at,Event::Keyboard(keyboard::Event::KeyReleased{key:k,location:keyboard::Location::Standard,modifiers:mods}));
                    native(app,tree,cb,at,Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::empty())));status
                };
                let (_,m)=locate(&app,&mut tree,size,false,|r|(r.width-48.).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::PanelToggle)));let _=app.update(m);
                let (_,m)=locate(&app,&mut tree,size,true,|r|(r.width-24.).abs()<0.2&&(r.height-24.).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::QuickColor(0x3975b7))));let _=app.update(m);
                assert_eq!(app.ink.effective_rgb(),0x3975b7);
                for a in [Action::Begin(At{sheet:0,x:0.2,y:0.2}),Action::Move(At{sheet:0,x:0.3,y:0.3}),Action::Finish(None)]{send(&mut app,a);}
                let layer=app.ink.layer.clone();let raw=db.get_page_ink_raw(page).unwrap();assert!(!layer.is_empty());
                let (_,m)=locate(&app,&mut tree,size,true,|r|(r.width-TOOL_BTN).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::PaletteRing)));let _=app.update(m);
                let _=app.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let field=geometry(&app,&mut tree,size).1.into_iter().find(|r|(r.width-82.).abs()<0.2&&r.height>12.&&r.height<40.).expect("actual hex field");
                let at=field.center();focus(&mut app,&mut tree,&mut cb,at);
                for (prefix,keys,wanted) in [("ru",["ф","с","ч","м"],"#a12bc3"),("en",["a","c","x","v"],"#0345cd")]{
                    let previous=app.ink.displayed_color_input().into_owned();
                    let previous_rgb=app.ink.effective_rgb();
                    let select=key(&mut app,&mut tree,&mut cb,at,keys[0],Code::KeyA);
                    cb.0=None;let copy=key(&mut app,&mut tree,&mut cb,at,keys[1],Code::KeyC);
                    let copied=cb.0.as_deref()==Some(previous.as_str());
                    let cut=key(&mut app,&mut tree,&mut cb,at,keys[2],Code::KeyX);let empty=app.ink.displayed_color_input().is_empty();
                    cb.0=Some(wanted.into());let paste=key(&mut app,&mut tree,&mut cb,at,keys[3],Code::KeyV);let pasted=app.ink.displayed_color_input()==wanted;
                    frame(&app,&mut tree,size,1.,&format!("hex-{tag}-{prefix}"));
                    eprintln!("HEX clipboard {tag}/{prefix}: {select:?} {copy:?}/{copied} {cut:?}/{empty} {paste:?}/{pasted}; input {}",app.ink.displayed_color_input());
                    if !(copied&&empty&&pasted){defects.push(format!("{tag}/{prefix}: copy={copied} cut={empty} paste={pasted}"));}
                    assert_eq!(app.ink.layer,layer);assert_eq!(db.get_page_ink_raw(page).unwrap(),raw);
                    assert_eq!(app.ink.effective_rgb(),previous_rgb,"editing hex is not applying it");
                    if pasted{
                        let enter=Key::Named(Named::Enter);
                        native(&mut app,&mut tree,&mut cb,at,Event::Keyboard(keyboard::Event::KeyPressed{key:enter.clone(),modified_key:enter,physical_key:keyboard::key::Physical::Code(Code::Enter),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:None}));
                        assert_eq!(app.ink.effective_rgb(),u32::from_str_radix(&wanted[1..],16).unwrap());
                        assert_eq!(app.ink.layer,layer);assert_eq!(db.get_page_ink_raw(page).unwrap(),raw);
                        frame(&app,&mut tree,size,1.,&format!("hex-{tag}-{prefix}-applied"));
                    }
                }
                // Latin serves as positive control on the unfixed build.
                assert_eq!(app.ink.displayed_color_input(),"#0345cd");
                let escape=Key::Named(Named::Escape);
                native(&mut app,&mut tree,&mut cb,at,Event::Keyboard(keyboard::Event::KeyPressed{key:escape.clone(),modified_key:escape,physical_key:keyboard::key::Physical::Code(Code::Escape),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:None}));
                if app.ink.panel_visible()||!app.ink.mode(){defects.push(format!("{tag}: focused Escape did not close only palette: mode={} panel={}",app.ink.mode(),app.ink.panel_visible()));}
                assert!(app.ink.mode()&&!app.ink.panel_visible());
                frame(&app,&mut tree,size,1.,&format!("hex-{tag}-first-escape"));
                // Reopen without focusing any field and exercise the same
                // actual key + subscription path with an unfocused palette.
                let (_,m)=locate(&app,&mut tree,size,true,|r|(r.width-TOOL_BTN).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::PaletteRing)));let _=app.update(m);
                let _=app.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                let esc=||{let k=Key::Named(Named::Escape);Event::Keyboard(keyboard::Event::KeyPressed{key:k.clone(),modified_key:k,physical_key:keyboard::key::Physical::Code(Code::Escape),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:None})};
                native(&mut app,&mut tree,&mut cb,Point::new(size.width*0.5,size.height*0.5),esc());
                assert!(app.ink.mode()&&!app.ink.panel_visible());
                actual_history_key(&mut app,&mut tree,size,win,Code::KeyZ,"я",Modifiers::CTRL);assert!(app.ink.layer.is_empty());
                actual_history_key(&mut app,&mut tree,size,win,Code::KeyY,"н",Modifiers::CTRL);assert_eq!(app.ink.layer,layer);
                assert_eq!(db.get_page(page).unwrap().unwrap(),original);
                // A second Escape with no palette exits drawing, not Undo.
                native(&mut app,&mut tree,&mut cb,Point::new(size.width*0.5,size.height*0.5),esc());
                assert!(!app.ink.mode());assert_eq!(app.ink.layer,layer);
                frame(&app,&mut tree,size,1.,&format!("hex-{tag}-second-escape"));
                // Ordinary text palette must still emit its own scoped close
                // (global drawing-palette exception does not apply to it).
                let (_,m)=locate(&app,&mut tree,size,false,|r|(r.width-48.).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m,Message::ColorWindow(true)));let _=app.update(m);
                let _=app.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));
                assert!(app.color_window);
                let mut out=crate::toolbar_dropdown::tests::event_at(&app,&mut tree,size,at,esc()).1;
                assert_eq!(out.iter().filter(|m|matches!(m,Message::PaletteAction(_,PaletteAction::Close))).count(),1);
                for m in out.drain(..){let _=app.update(m);}
                assert!(!app.color_window);assert_eq!(db.get_page(page).unwrap().unwrap(),original);
            });
        }
        assert!(defects.is_empty(),"actual hex palette defects: {defects:?}");
    }

    #[test]
    fn actual_drawing_strip_quick_color_clear_is_single_reversible_chapter_transaction(){
        use crate::toolbar_dropdown::tests::{locate,raster,frame,actual_history_key};
        let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("strip-settings.json"),||{
            let path=td.path().join("strip.nw");let db=ProjectDatabase::open(&path).unwrap();
            let a=db.create_page("Текущая глава",PageKind::Page,None).unwrap();let b=db.create_page("Другая глава",PageKind::Page,None).unwrap();
            for id in [a,b]{db.update_page(id,&PagePatch{content:Some("<p><a href='https://example.test/'>Не менять текст</a></p>".into()),..Default::default()}).unwrap();}
            let stroke=Stroke{rgb:0x3975b7,width:3.,opacity:0.82,points:vec![(0.2,0.2),(0.3,0.4)]};
            let layer=Layer::from([(0,vec![stroke.clone()]),(7,vec![stroke.clone()])]);
            // Deliberately noncanonical formatting: whole-layer Undo restores
            // exact observed bytes, including an offscreen sheet.
            let raw=serde_json::to_string_pretty(&serde_json::from_str::<Value>(&encode(&layer)).unwrap()).unwrap();
            let other=encode(&Layer::from([(0,vec![stroke])]));
            db.save_page_ink_verified(a,None,&raw).unwrap();db.save_page_ink_verified(b,None,&other).unwrap();
            let a_row=db.get_page(a).unwrap().unwrap();let b_row=db.get_page(b).unwrap().unwrap();
            let (mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(path.clone());
            app.show_pages=true;app.show_world=true;let _=app.update(Message::SetToolPosition("top".into()));
            let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));let mut tree=Tree::empty();
            let square=|r:Rectangle|(r.width-TOOL_BTN).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2;
            let trigger=|app:&App,tree:&mut Tree|locate(app,tree,size,false,|r|(r.width-48.).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::PanelToggle))).1;
            let clear=|app:&App,tree:&mut Tree|locate(app,tree,size,true,square,|m|matches!(m.ink_intent(),Some(Action::Clear)));
            let finish=|app:&App,tree:&mut Tree|locate(app,tree,size,true,|r|(r.width-DRAW_FINISH_W).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::FinishDrawing)));
            let deliver=|app:&mut App,m|{let _=app.update(m);};
            let m=trigger(&app,&mut tree);deliver(&mut app,m);assert!(app.ink.drawing());
            let mut last_clear=None;
            for dark in [false,true]{
                deliver(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                let mut tools=Vec::new();for pen in [Pen::Pencil,Pen::Marker,Pen::Pen,Pen::Brush,Pen::Eraser]{let(r,_)=locate(&app,&mut tree,size,true,square,|m|matches!(m.ink_intent(),Some(Action::AdjacentTool{pen:p,..})if *p==pen));tools.push(r);}
                let (r,clear_msg)=clear(&app,&mut tree);tools.push(r);
                assert!(tools.windows(2).all(|p|(p[1].x-p[0].x-p[0].width-TOOL_GAP).abs()<0.2&&(p[1].y-p[0].y).abs()<0.2));
                let mut quick=Vec::new();let mut blue=None;for rgb in [0x202020,0xE53935,0xF9A825,0x2E7D32,0x3975B7]{
                    let(r,m)=locate(&app,&mut tree,size,true,|r|(r.width-24.).abs()<0.2&&(r.height-24.).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::QuickColor(v))if *v==rgb));quick.push(r);if rgb==0x3975B7{blue=Some(m);}
                }
                let (ring,rmsg)=locate(&app,&mut tree,size,true,square,|m|matches!(m.ink_intent(),Some(Action::PaletteRing)));
                let (end,_)=finish(&app,&mut tree);
                assert!(tools[5].y+TOOL_BTN<=quick[0].y&&ring.y+TOOL_BTN<=end.y&&ring.x>quick[4].x+quick[4].width);
                let _=raster(&app,&mut tree,size,1.);frame(&app,&mut tree,size,1.,&format!("editor-quick-strip-{dark}"));
                deliver(&mut app,blue.unwrap());assert_eq!(app.ink.effective_rgb(),0x3975b7);
                deliver(&mut app,rmsg);assert!(!app.ink.panel_visible(),"stale ring from before swatch must not retarget");
                let(_,m)=locate(&app,&mut tree,size,true,square,|m|matches!(m.ink_intent(),Some(Action::PaletteRing)));deliver(&mut app,m);
                deliver(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));assert!(app.ink.panel_visible());
                let(_,m)=locate(&app,&mut tree,size,true,|r|r.width>50.&&r.height>8.&&r.height<30.,|m|matches!(m.ink_intent(),Some(Action::Width(_))));
                let Some(Action::Width(width))=m.ink_intent()else{panic!()};let expected=*width;deliver(&mut app,m);assert_eq!(app.ink.width,expected);
                deliver(&mut app,Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None));assert!(!app.ink.panel_visible());
                deliver(&mut app,clear_msg);assert_eq!(db.get_page_ink_raw(a).unwrap().as_deref(),Some(raw.as_str()));
                let (_,m)=clear(&app,&mut tree);last_clear=Some(m.clone());
                let writes=|app:&App|app.project.as_ref().unwrap().db.connection().query_row("SELECT total_changes()",[],|r|r.get::<_,i64>(0)).unwrap();
                let before=writes(&app);deliver(&mut app,m);assert_eq!(writes(&app),before+1);assert!(app.ink.layer.is_empty());
                let empty=db.get_page_ink_raw(a).unwrap().unwrap();assert_eq!(decode(&empty).unwrap(),Layer::new());
                assert_eq!(db.get_page_ink_raw(b).unwrap().as_deref(),Some(other.as_str()));
                actual_history_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL);assert_eq!(app.ink.layer,layer);assert_eq!(db.get_page_ink_raw(a).unwrap().as_deref(),Some(raw.as_str()));
                actual_history_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyY,"н",Modifiers::CTRL);assert!(app.ink.layer.is_empty());assert_eq!(db.get_page_ink_raw(a).unwrap().as_deref(),Some(empty.as_str()));
                actual_history_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL);assert_eq!(db.get_page_ink_raw(a).unwrap().as_deref(),Some(raw.as_str()));
            }
            // A stale clear painted in A must not clear B after navigation.
            let (_,m)=finish(&app,&mut tree);deliver(&mut app,m);deliver(&mut app,Message::TreeSelect(b));let m=trigger(&app,&mut tree);deliver(&mut app,m);
            deliver(&mut app,last_clear.unwrap());assert_eq!(db.get_page_ink_raw(b).unwrap().as_deref(),Some(other.as_str()));
            // External mutation after a real clear widget was captured must
            // fail rather than erase new remote strokes. Explicit discard reloads.
            let (_,stale)=clear(&app,&mut tree);let remote=encode(&layer);db.save_page_ink_verified(b,Some(&other),&remote).unwrap();deliver(&mut app,stale);
            assert!(app.ink.has_pending());assert_eq!(db.get_page_ink_raw(b).unwrap().as_deref(),Some(remote.as_str()));
            deliver(&mut app,Message::Ink(Action::Discard));assert!(!app.ink.has_pending());assert_eq!(app.ink.layer,layer);
            let reopened=ProjectDatabase::open(path).unwrap();assert_eq!(reopened.get_page(a).unwrap().unwrap(),a_row);assert_eq!(reopened.get_page(b).unwrap().unwrap(),b_row);
            assert_eq!(reopened.get_page_ink_raw(a).unwrap().as_deref(),Some(raw.as_str()));assert_eq!(reopened.get_page_ink_raw(b).unwrap().as_deref(),Some(remote.as_str()));
        });
    }

    #[test]
    fn actual_old_ink_controls_and_canvas_release_never_retarget_new_document(){
        use crate::toolbar_dropdown::tests::{locate,click,event_at,frame};
        let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("ink-owners.nw");let db=ProjectDatabase::open(&path).unwrap();let a=db.create_page("Первый лист",PageKind::Page,None).unwrap();let b=db.create_page("Второй лист",PageKind::Page,None).unwrap();
            for id in [a,b]{db.update_page(id,&PagePatch{content:Some("<p>Не изменять рукопись</p>".into()),..Default::default()}).unwrap();}
            let a_row=db.get_page(a).unwrap().unwrap();let b_row=db.get_page(b).unwrap().unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(path.clone());app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));let _=app.update(Message::SetToolPosition("top".into()));let mut tree=Tree::empty();
            let trigger=|app:&App,tree:&mut Tree|locate(app,tree,size,false,|r|(r.width-48.).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::PanelToggle))).1;
            let finish=|app:&App,tree:&mut Tree|locate(app,tree,size,true,|r|(r.width-DRAW_FINISH_W).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::FinishDrawing))).1;
            let tool=|app:&App,tree:&mut Tree,pen|locate(app,tree,size,true,|r|(r.width-TOOL_BTN).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::Tool(p)) if *p==pen)).1;
            let color=|app:&App,tree:&mut Tree,rgb|locate(app,tree,size,true,|r|(r.width-22.).abs()<0.2&&(r.height-22.).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::Color(c))if *c==rgb)).1;
            let close=|app:&App,tree:&mut Tree|click(app,tree,size,Point::new(80.,600.)).into_iter().find(|m|matches!(m.ink_intent(),Some(Action::PanelClose))).expect("actual outside closes ink panel");
            let gesture=|app:&App,tree:&mut Tree,p:Point,event:mouse::Event|{
                let(st,msgs)=event_at(app,tree,size,p,Event::Mouse(event));assert_eq!(st,event::Status::Captured,"native paper input {p:?} {msgs:?}");
                msgs.into_iter().find(|m|matches!(m.ink_intent(),Some(Action::Begin(_)|Action::Move(_)|Action::Finish(_)))).expect("native ink canvas callback")
            };
            let deliver=|app:&mut App,m|{let _=app.update(m);};
            let open=|app:&mut App,tree:&mut Tree|{let m=if app.ink.mode(){locate(app,tree,size,true,|r|(r.width-TOOL_BTN).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::PaletteRing))).1}else{trigger(app,tree)};deliver(app,m);deliver(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
            open(&mut app,&mut tree);assert!(app.ink.drawing());
            let p=Point::new(520.,350.);let q=Point::new(580.,380.);
            let m=gesture(&app,&mut tree,p,mouse::Event::ButtonPressed(mouse::Button::Left));deliver(&mut app,m);
            let m=gesture(&app,&mut tree,q,mouse::Event::CursorMoved{position:q});deliver(&mut app,m);
            let m=gesture(&app,&mut tree,q,mouse::Event::ButtonReleased(mouse::Button::Left));deliver(&mut app,m);
            let a_ink=db.get_page_ink_raw(a).unwrap().unwrap();assert_eq!(app.ink.strokes(0).len(),1);
            // Capture real painted finish and an old canvas release before
            // navigation. A later fresh B stroke must not consume them.
            let old_finish=finish(&app,&mut tree);
            let p=Point::new(600.,390.);let q=Point::new(640.,410.);
            let m=gesture(&app,&mut tree,p,mouse::Event::ButtonPressed(mouse::Button::Left));deliver(&mut app,m);
            let m=gesture(&app,&mut tree,q,mouse::Event::CursorMoved{position:q});deliver(&mut app,m);
            let old_release=gesture(&app,&mut tree,q,mouse::Event::ButtonReleased(mouse::Button::Left));
            open(&mut app,&mut tree);assert!(app.ink.panel_visible());
            let old_color=color(&app,&mut tree,0xE53935);let old_pen=tool(&app,&mut tree,Pen::Eraser);
            let wheel=|app:&App,tree:&mut Tree|locate(app,tree,size,true,|r|(r.width-INK_COLOR_WHEEL_SIZE).abs()<0.2&&(r.height-r.width).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::HueSat(..)))).1;
            let brightness=|app:&App,tree:&mut Tree|locate(app,tree,size,true,|r|r.width>50.&&r.height>8.&&r.height<30.,|m|matches!(m.ink_intent(),Some(Action::Brightness(_)))).1;
            let width=|app:&App,tree:&mut Tree|locate(app,tree,size,true,|r|r.width>50.&&r.height>8.&&r.height<30.,|m|matches!(m.ink_intent(),Some(Action::Width(_)))).1;
            let old_wheel=wheel(&app,&mut tree);let old_brightness=brightness(&app,&mut tree);let old_width=width(&app,&mut tree);
            let old_close=close(&app,&mut tree);deliver(&mut app,old_close.clone());
            let(_,row)=locate(&app,&mut tree,size,false,|r|r.x<225.&&r.y>65.&&r.height>18.,|m|matches!(m,Message::TreeSelect(id)if *id==b));deliver(&mut app,row);
            assert_eq!(app.active_file(),Some(b));assert!(!app.ink.mode());assert_eq!(db.get_page_ink_raw(b).unwrap(),None);
            open(&mut app,&mut tree);open(&mut app,&mut tree);assert!(app.ink.panel_visible());
            let m=color(&app,&mut tree,0x3975B7);deliver(&mut app,m);let m=tool(&app,&mut tree,Pen::Brush);deliver(&mut app,m);
            let m=wheel(&app,&mut tree);let Some(Action::HueSat(h,saturation))=m.ink_intent()else{panic!()};let hue=(*h,*saturation);deliver(&mut app,m);assert_eq!((app.ink.color_hsv().0,app.ink.color_hsv().1),hue);
            let m=brightness(&app,&mut tree);let Some(Action::Brightness(v))=m.ink_intent()else{panic!()};let value=*v;deliver(&mut app,m);assert_eq!(app.ink.color_hsv().2,value);
            let m=width(&app,&mut tree);let Some(Action::Width(w))=m.ink_intent()else{panic!()};let width_value=*w;deliver(&mut app,m);assert_eq!(app.ink.width,width_value);assert_ne!(width_value,Pen::Brush.width());
            frame(&app,&mut tree,size,1.,"native-ink-custom-wheel-brightness-width");
            let m=color(&app,&mut tree,0x3975B7);deliver(&mut app,m);
            let before_width=app.ink.width;let hsv=app.ink.color_hsv();deliver(&mut app,old_wheel);deliver(&mut app,old_brightness);deliver(&mut app,old_width);assert_eq!(app.ink.color_hsv(),hsv);assert_eq!(app.ink.width,before_width);
            deliver(&mut app,old_color);let wrong_color=app.ink.effective_rgb()!=0x3975B7;
            deliver(&mut app,old_pen);let wrong_pen=app.ink.pen!=Pen::Brush||app.ink.width!=before_width;
            deliver(&mut app,old_close);let wrong_close=!app.ink.panel_visible();
            if !app.ink.panel_visible(){open(&mut app,&mut tree);}
            if app.ink.panel_visible(){let m=tool(&app,&mut tree,Pen::Brush);deliver(&mut app,m);let m=close(&app,&mut tree);deliver(&mut app,m);}
            deliver(&mut app,old_finish);let wrong_finish=!app.ink.mode();
            if !app.ink.mode(){open(&mut app,&mut tree);}assert!(app.ink.drawing());
            let p=Point::new(700.,430.);let q=Point::new(740.,455.);let end=Point::new(780.,490.);
            let m=gesture(&app,&mut tree,p,mouse::Event::ButtonPressed(mouse::Button::Left));deliver(&mut app,m);
            let m=gesture(&app,&mut tree,q,mouse::Event::CursorMoved{position:q});deliver(&mut app,m);
            let draft=app.ink.draft.as_ref().unwrap().points.clone();
            deliver(&mut app,old_release);let wrong_release=db.get_page_ink_raw(b).unwrap().is_some()||app.ink.draft.as_ref().is_none_or(|d|d.points!=draft);
            frame(&app,&mut tree,size,1.,"old-ink-release-on-new-page");
            let m=gesture(&app,&mut tree,end,mouse::Event::ButtonReleased(mouse::Button::Left));let old_b_release=m.clone();
            let Some(Action::Finish(Some(point)))=m.ink_intent()else{panic!("actual final B endpoint")};let mut expected_points=draft;expected_points.push((point.x,point.y));
            let expected=Stroke{rgb:app.ink.effective_rgb(),width:app.ink.width,opacity:app.ink.pen.opacity(),points:expected_points};deliver(&mut app,m);
            assert_eq!(db.get_page_ink_raw(a).unwrap().as_deref(),Some(a_ink.as_str()));assert_eq!(db.get_page(a).unwrap().unwrap(),a_row);assert_eq!(db.get_page(b).unwrap().unwrap(),b_row);
            eprintln!("old native ink color retarget={wrong_color}, pen retarget={wrong_pen}, close retarget={wrong_close}, finish retarget={wrong_finish}, canvas release retarget={wrong_release}");
            assert!(!wrong_color&&!wrong_pen&&!wrong_close&&!wrong_finish&&!wrong_release,"old ink actions escaped their original document/gesture");
            assert_eq!(app.ink.strokes(0),&[expected]);let first_raw=db.get_page_ink_raw(b).unwrap().unwrap();assert_eq!(decode(&first_raw).unwrap(),app.ink.layer);
            // Old native release from the same document, previous completed
            // gesture cannot truncate or prematurely write another stroke.
            let p=Point::new(460.,490.);let q=Point::new(510.,520.);let end=Point::new(550.,550.);
            let m=gesture(&app,&mut tree,p,mouse::Event::ButtonPressed(mouse::Button::Left));deliver(&mut app,m);
            let m=gesture(&app,&mut tree,q,mouse::Event::CursorMoved{position:q});deliver(&mut app,m);
            let draft=app.ink.draft.as_ref().unwrap().points.clone();
            deliver(&mut app,old_b_release);assert_eq!(app.ink.draft.as_ref().unwrap().points,draft);assert_eq!(db.get_page_ink_raw(b).unwrap().as_deref(),Some(first_raw.as_str()));
            let m=gesture(&app,&mut tree,end,mouse::Event::ButtonReleased(mouse::Button::Left));deliver(&mut app,m);
            let original=db.get_page_ink_raw(b).unwrap().unwrap();let original_strokes=app.ink.strokes(0).to_vec();assert_eq!(original_strokes.len(),2);
            // Actual exposed local eraser on the first stroke only. The
            // preview is never written until current release.
            let(_,m)=locate(&app,&mut tree,size,true,|r|(r.width-TOOL_BTN).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::AdjacentTool{pen:Pen::Eraser,..})));deliver(&mut app,m);assert!(app.ink.erasing());
            let p=Point::new(740.,405.);let q=Point::new(740.,515.);
            let m=gesture(&app,&mut tree,p,mouse::Event::ButtonPressed(mouse::Button::Left));deliver(&mut app,m);
            let m=gesture(&app,&mut tree,q,mouse::Event::CursorMoved{position:q});deliver(&mut app,m);
            let preview=app.ink.draft.as_ref().unwrap().eraser_preview.as_ref().unwrap().strokes(&original_strokes).cloned().collect::<Vec<_>>();
            assert_eq!(preview.len(),3,"local erase splits one stroke, retains the other");assert_eq!(preview.last(),original_strokes.last());assert_eq!(db.get_page_ink_raw(b).unwrap().as_deref(),Some(original.as_str()));
            frame(&app,&mut tree,size,1.,"native-local-erase-preview");
            let m=gesture(&app,&mut tree,q,mouse::Event::ButtonReleased(mouse::Button::Left));deliver(&mut app,m);
            assert_eq!(app.ink.strokes(0),preview.as_slice());let erased=db.get_page_ink_raw(b).unwrap().unwrap();assert_eq!(decode(&erased).unwrap(),app.ink.layer);
            frame(&app,&mut tree,size,1.,"native-local-erase-committed");
            crate::toolbar_dropdown::tests::actual_history_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL);assert_eq!(db.get_page_ink_raw(b).unwrap().as_deref(),Some(original.as_str()));
            crate::toolbar_dropdown::tests::actual_history_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyY,"н",Modifiers::CTRL);assert_eq!(db.get_page_ink_raw(b).unwrap().as_deref(),Some(erased.as_str()));
            for id in [a,b]{let(_,row)=locate(&app,&mut tree,size,false,|r|r.x<225.&&r.y>65.&&r.height>18.,|m|matches!(m,Message::TreeSelect(selected)if *selected==id));deliver(&mut app,row);assert_eq!(app.active_file(),Some(id));assert!(!app.ink.mode());}
            assert_eq!(app.ink.strokes(0),preview.as_slice());let reopened=ProjectDatabase::open(&path).unwrap();assert_eq!(reopened.get_page_ink_raw(b).unwrap().as_deref(),Some(erased.as_str()));assert_eq!(reopened.get_page_ink_raw(a).unwrap().as_deref(),Some(a_ink.as_str()));assert_eq!(reopened.get_page(a).unwrap().unwrap(),a_row);assert_eq!(reopened.get_page(b).unwrap().unwrap(),b_row);
        });
    }

    #[test]
    fn actual_painted_history_buttons_do_not_fall_into_other_editor_mode(){
        use crate::toolbar_dropdown::tests::{locate,event_at,frame};
        use crate::beta9_responsive_format_toolbar_tests::click_toolbar_control;
        let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("history-owner.nw");let db=ProjectDatabase::open(&path).unwrap();let page=db.create_page("История",PageKind::Page,None).unwrap();
            db.update_page(page,&PagePatch{content:Some("<p>Точный текст</p>".into()),..Default::default()}).unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(path.clone());app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));let _=app.update(Message::SetToolPosition("top".into()));let mut tree=Tree::empty();
            let deliver=|app:&mut App,m|{let _=app.update(m);};
            let before=app.editor.document().clone();let key=Key::Character("X".into());let event=Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(keyboard::key::Code::KeyX),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:Some("X".into())});
            let(st,msgs)=event_at(&app,&mut tree,size,Point::new(600.,450.),event.clone());assert_eq!(st,event::Status::Ignored);for m in msgs{assert!(matches!(m,Message::LeavePage(..)|Message::HoverPage(..)|Message::HoverItem(..)|Message::HoverPages(..)|Message::Noop));deliver(&mut app,m);}
            deliver(&mut app,App::keyboard_message(&event,st,win).unwrap());let edited=app.editor.document().clone();assert_ne!(edited,before);assert!(app.editor.can_undo());
            let captured=|app:&App,redo:bool|{let (hit,msgs)=click_toolbar_control(app,EDITOR_MIN_W,usize::from(redo));assert!(hit);msgs.into_iter().find(|m|m.history_intent()==Some(redo)).expect("actual enabled history hitbox")};
            let old_text_undo=captured(&app,false);
            let(_,m)=locate(&app,&mut tree,size,false,|r|(r.width-48.).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::PanelToggle)));deliver(&mut app,m);
            let p=Point::new(540.,350.);let q=Point::new(610.,410.);
            for (p,e) in [(p,mouse::Event::ButtonPressed(mouse::Button::Left)),(q,mouse::Event::CursorMoved{position:q}),(q,mouse::Event::ButtonReleased(mouse::Button::Left))]{
                let(st,msgs)=event_at(&app,&mut tree,size,p,Event::Mouse(e));assert_eq!(st,event::Status::Captured);let m=msgs.into_iter().find(|m|matches!(m.ink_intent(),Some(Action::Begin(_)|Action::Move(_)|Action::Finish(_)))).unwrap();deliver(&mut app,m);
            }
            let stroke=db.get_page_ink_raw(page).unwrap().unwrap();let old_ink_undo=captured(&app,false);assert_eq!(app.ink.strokes(0).len(),1);
            deliver(&mut app,old_text_undo);let wrong_ink=db.get_page_ink_raw(page).unwrap().as_deref()!=Some(stroke.as_str())||app.ink.strokes(0).len()!=1;
            frame(&app,&mut tree,size,1.,"old-manuscript-undo-in-ink-mode");
            let(_,m)=locate(&app,&mut tree,size,true,|r|(r.width-DRAW_FINISH_W).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::FinishDrawing)));deliver(&mut app,m);
            assert!(!app.ink.mode());assert_eq!(app.editor.document(),&edited);
            deliver(&mut app,old_ink_undo);let wrong_text=app.editor.document()!=&edited;frame(&app,&mut tree,size,1.,"old-ink-undo-in-manuscript-mode");
            eprintln!("old manuscript Undo retargeted ink={wrong_ink}; old ink Undo retargeted manuscript={wrong_text}");
            assert!(!wrong_ink&&!wrong_text,"painted Undo must stay in the original history domain");
            let undo=captured(&app,false);deliver(&mut app,undo);assert_eq!(app.editor.document(),&before);let redo=captured(&app,true);deliver(&mut app,redo);assert_eq!(app.editor.document(),&edited);
            assert_eq!(db.get_page_ink_raw(page).unwrap().as_deref(),Some(stroke.as_str()));
            let(_,m)=locate(&app,&mut tree,size,false,|r|(r.width-48.).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.ink_intent(),Some(Action::PanelToggle)));deliver(&mut app,m);
            let undo=captured(&app,false);deliver(&mut app,undo);assert!(app.ink.strokes(0).is_empty());assert_eq!(app.editor.document(),&edited);
            let redo=captured(&app,true);deliver(&mut app,redo);assert_eq!(db.get_page_ink_raw(page).unwrap().as_deref(),Some(stroke.as_str()));assert_eq!(app.editor.document(),&edited);

        });
    }

    #[test]
    fn actual_ink_history_toolbar_never_falls_back_to_manuscript_history(){
        use crate::beta9_responsive_format_toolbar_tests::{assert_history_toolbar,click_toolbar_control};
        let (_dir,_path,page,_other,mut app)=fixture();
        let win=app.main_window_opening.unwrap();
        let _=app.update(Message::MainWindowOpened(win));
        let initial=app.editor.document().clone();
        let _=app.update(Message::Key(win,Key::Character("X".into()),Modifiers::empty(),Some("X".into())));
        let text=app.editor.document().clone();
        assert_ne!(text,initial);
        assert!(app.editor.can_undo());
        assert_history_toolbar(&app,true,false);
        send(&mut app,Action::Toggle);
        assert!(app.ink.mode());
        assert_history_toolbar(&app,false,false);
        let _=app.update(Message::Key(win,Key::Character("z".into()),Modifiers::CTRL,None));
        let _=app.update(Message::Key(win,Key::Character("y".into()),Modifiers::CTRL,None));
        assert_eq!(app.editor.document(),&text);
        send(&mut app,Action::Begin(At{sheet:0,x:0.2,y:0.2}));
        send(&mut app,Action::Move(At{sheet:0,x:0.3,y:0.3}));
        send(&mut app,Action::Finish(None));
        let strokes=app.ink.layer.clone();
        let raw=app.project.as_ref().unwrap().db.get_page_ink_raw(page).unwrap().unwrap();
        assert!(!strokes.is_empty());
        assert_history_toolbar(&app,true,false);
        let click=|app:&mut App,redo:bool| {
            let (captured,messages)=click_toolbar_control(app,EDITOR_MIN_W,usize::from(redo));
            assert!(captured);
            let action=messages.into_iter().find(|m|m.history_intent()==Some(redo)).unwrap();
            let _=app.update(action);
        };
        click(&mut app,false);
        assert!(app.ink.layer.is_empty());
        assert_eq!(app.editor.document(),&text);
        assert_history_toolbar(&app,false,true);
        click(&mut app,true);
        assert_eq!(app.ink.layer,strokes);
        assert_eq!(app.project.as_ref().unwrap().db.get_page_ink_raw(page).unwrap().as_deref(),Some(raw.as_str()));
        let _=app.update(Message::Key(win,Key::Character("z".into()),Modifiers::CTRL,None));
        assert!(app.ink.layer.is_empty());
        assert_history_toolbar(&app,false,true);
        let _=app.update(Message::Key(win,Key::Character("y".into()),Modifiers::CTRL,None));
        assert_eq!(app.ink.layer,strokes);
        assert_history_toolbar(&app,true,false);
        send(&mut app,Action::FinishDrawing);
        assert!(!app.ink.mode());
        click(&mut app,false);
        assert_eq!(app.editor.document(),&initial);
        assert_eq!(app.ink.layer,strokes);
        assert_history_toolbar(&app,false,true);
        click(&mut app,true);
        assert_eq!(app.editor.document(),&text);
        assert_eq!(app.ink.layer,strokes);
    }

    #[test]
    fn actual_editor_eraser_hover_live_preview_and_release_match_at_three_zooms(){
        use iced::advanced::graphics::geometry::Renderer as _;
        use iced::advanced::Renderer as _;
        let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        let saved_zoom=PAGE_ZOOM.load(std::sync::atomic::Ordering::Relaxed);
        struct RestoreZoom(u32);impl Drop for RestoreZoom{fn drop(&mut self){PAGE_ZOOM.store(self.0,std::sync::atomic::Ordering::Relaxed);}}
        let _restore=RestoreZoom(saved_zoom);
        let(_dir,path,page,_other,mut app)=fixture();
        let manuscript=app.editor.document().to_html();
        send(&mut app,Action::Toggle);
        // A hover ring exists even over an otherwise empty white sheet.
        let bounds=Rectangle::with_size(Size::new(1100.,2800.));
        let visible=Rectangle::with_size(Size::new(1100.,900.));
        let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        send(&mut app,Action::Tool(Pen::Eraser));
        PAGE_ZOOM.store(100,std::sync::atomic::Ordering::Relaxed);
        let (scale,left)=page_geometry(bounds.width,app.layout.config.page_width);
        let hover=mouse::Cursor::Available(Point::new(left+scale*app.layout.config.page_width*0.25,PAGE_TOP_GAP+scale*app.layout.config.page_height*0.12));
        assert!(overlay(&app.ink,&r,bounds,&app.layout,visible,mouse::Cursor::Unavailable).is_empty());
        assert_eq!(overlay(&app.ink,&r,bounds,&app.layout,visible,hover).len(),1);
        assert!(app.ink.draft.is_none());
        // Two separate centerlines, including a wide translucent marker.
        for (pen,y) in [(Pen::Pencil,0.12),(Pen::Marker,0.17)] {
            send(&mut app,Action::Tool(pen));send(&mut app,Action::Begin(At{sheet:0,x:0.14,y}));
            send(&mut app,Action::Move(At{sheet:0,x:0.36,y}));send(&mut app,Action::Finish(None));
        }
        let original=app.ink.layer.clone();let raw=app.ink.raw.clone().unwrap();
        send(&mut app,Action::Tool(Pen::Eraser));send(&mut app,Action::Width(18.));
        let draw=|app:&App,cursor:mouse::Cursor,capture:Option<&str>| {
            let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let program=PageCanvas{ locale: crate::i18n::Locale::Ru,doc:app.editor.document(),layout:&app.layout,caret:None,selection:None,image_handles:&app.image_handles,
                dragging:false,ctrl:false,hover:None,ink:Some(&app.ink)};
            for geometry in program.draw_visible(&r,&Theme::Light,bounds,visible){r.draw_geometry(geometry);}
            let geometries=overlay(&app.ink,&r,bounds,&app.layout,visible,cursor);
            for (paper,g) in geometries {if let Some(clip)=paper.intersection(&visible){r.with_layer(clip,|r|r.draw_geometry(g));}}
            let Renderer::Secondary(mut r)=r else{panic!()};let mut pix=tiny_skia::Pixmap::new(1100,900).unwrap();let mut mask=tiny_skia::Mask::new(1100,900).unwrap();
            let vp=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1100,900),1.);
            r.draw::<&str>(&mut pix.as_mut(),&mut mask,&vp,&[visible],Color::WHITE,&[]);
            if let (Some(dir),Some(label))=(std::env::var_os("WW_ERASER_PREVIEW_FRAME_DIR"),capture){pix.save_png(PathBuf::from(dir).join(format!("editor-eraser-{label}.png"))).unwrap();}
            pix.data().to_vec()
        };
        for zoom in [50,100,200] {
            PAGE_ZOOM.store(zoom,std::sync::atomic::Ordering::Relaxed);
            let (s,left)=page_geometry(bounds.width,app.layout.config.page_width);
            let (w,h)=(s*app.layout.config.page_width,s*app.layout.config.page_height);
            let point=|x:f32,y:f32|Point::new(left+w*x,PAGE_TOP_GAP+h*y);
            let mut grab=false;
            let event=|app:&mut App,grab:&mut bool,event,pos| {
                let prog=PageCanvas{ locale: crate::i18n::Locale::Ru,doc:app.editor.document(),layout:&app.layout,caret:None,selection:None,image_handles:&app.image_handles,
                    dragging:false,ctrl:false,hover:None,ink:Some(&app.ink)};
                let(status,msg)=canvas::Program::update(&prog,grab,event,bounds,mouse::Cursor::Available(pos));
                assert_eq!(status,event::Status::Captured);if let Some(msg)=msg{let _=app.update(msg);}
            };
            let before_frame=draw(&app,mouse::Cursor::Unavailable,None);
            let start=point(0.25,0.09);let bend=point(0.25,0.15);let end=point(0.28,0.20);
            if zoom==100 && std::env::var_os("WW_ERASER_PREVIEW_FRAME_DIR").is_some(){let _=draw(&app,mouse::Cursor::Available(start),Some("hover"));}
            event(&mut app,&mut grab,canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),start);
            for p in [bend,end] {event(&mut app,&mut grab,canvas::Event::Mouse(mouse::Event::CursorMoved{position:p}),p);}
            let preview=app.ink.draft.as_ref().unwrap().eraser_preview.as_ref().unwrap().strokes(&original[&0]).cloned().collect::<Vec<_>>();
            assert_eq!(preview.len(),4);assert_eq!(app.ink.layer,original);
            assert_eq!(ProjectDatabase::open(&path).unwrap().get_page_ink_raw(page).unwrap().as_deref(),Some(raw.as_str()));
            let live_frame=draw(&app,mouse::Cursor::Unavailable,None);assert_ne!(live_frame,before_frame);
            let live_dpi=if zoom==100 {Some([1.25_f32,2.0].map(|dpi|raster(&app,Some(&app.ink),bounds,visible,dpi)))}else{None};
            if zoom==100 && std::env::var_os("WW_ERASER_PREVIEW_FRAME_DIR").is_some(){let _=draw(&app,mouse::Cursor::Available(end),Some("held"));}
            event(&mut app,&mut grab,canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),end);
            assert_eq!(app.ink.strokes(0),preview.as_slice());assert_eq!(draw(&app,mouse::Cursor::Unavailable,None),live_frame);
            if let Some(frames)=live_dpi {for (dpi,frame) in [1.25_f32,2.0].into_iter().zip(frames){assert_eq!(raster(&app,Some(&app.ink),bounds,visible,dpi).data(),frame.data());}}
            if zoom==100 && std::env::var_os("WW_ERASER_PREVIEW_FRAME_DIR").is_some(){let _=draw(&app,mouse::Cursor::Available(end),Some("released"));}
            assert_eq!(app.editor.document().to_html(),manuscript);
            let saved=app.ink.raw.clone().unwrap();assert_eq!(decode(&saved).unwrap(),app.ink.layer);
            send(&mut app,Action::Undo);assert_eq!(app.ink.layer,original);assert_eq!(app.ink.raw.as_deref(),Some(raw.as_str()));
            send(&mut app,Action::Redo);assert_eq!(app.ink.strokes(0),preview.as_slice());assert_eq!(app.ink.raw.as_deref(),Some(saved.as_str()));
            send(&mut app,Action::Undo);
            // Cancel during preview without changing transaction history or pixels.
            event(&mut app,&mut grab,canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),point(0.25,0.12));
            assert_ne!(draw(&app,mouse::Cursor::Unavailable,None),before_frame);
            event(&mut app,&mut grab,canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)),point(0.25,0.12));
            assert_eq!(draw(&app,mouse::Cursor::Unavailable,None),before_frame);assert_eq!(app.ink.raw.as_deref(),Some(raw.as_str()));
        }
    }

    #[test]
    fn sparse_preview_cache_matches_full_clip_with_ten_thousand_strokes(){
        let strokes=(0..10000).map(|id|{
            let x=(id%100)as f32/100.;let y=(id/100)as f32/100.;
            Stroke{rgb:id as u32,width:((id%32)+1)as f32,opacity:if id%5==0{0.3}else{1.},points:(0..8).map(|p|(x+p as f32*0.0007,y+p as f32*0.0003)).collect()}
        }).collect::<Vec<_>>();
        let mut preview=ErasePreview::new(&strokes,800.,1100.);let mut gesture=Vec::new();
        let start=std::time::Instant::now();let mut max_step=std::time::Duration::ZERO;
        for p in 0..50 {
            gesture.push((0.3+0.001*(p%2)as f32,0.2+0.003*p as f32));let t=std::time::Instant::now();
            preview.advance(&strokes,&gesture,18.);max_step=max_step.max(t.elapsed());
        }
        eprintln!("editor preview 10k strokes / 80k points, 50 segments: {:?}, max step {:?}",start.elapsed(),max_step);
        assert!(!preview.replacements.is_empty());assert!(preview.oversized.is_empty());
        let points=gesture.iter().map(|&(x,y)|(x as f64,y as f64)).collect::<Vec<_>>();let eraser=EraserPath::new(&points,18.,800.,1100.);
        let expected=strokes.iter().flat_map(|stroke|{
            let points=stroke.points.iter().map(|&(x,y)|(x as f64,y as f64)).collect::<Vec<_>>();
            eraser.clip(&points,stroke.width as f64).map_or_else(||vec![stroke.clone()],|parts|parts.into_iter().filter_map(|part|{
                let points=part.into_iter().map(|p|(p.xy.0 as f32,p.xy.1 as f32)).collect::<Vec<_>>();
                points.windows(2).any(|p|p[0]!=p[1]).then_some(Stroke{rgb:stroke.rgb,width:stroke.width,opacity:stroke.opacity,points})
            }).collect())
        }).collect::<Vec<_>>();
        assert_eq!(preview.strokes(&strokes).cloned().collect::<Vec<_>>(),expected);
    }

    #[test]
    fn editor_eraser_edge_preview_is_not_written_until_release_and_zoom_cancel_is_exact(){
        let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        let old=PAGE_ZOOM.load(std::sync::atomic::Ordering::Relaxed);
        struct Restore(u32);impl Drop for Restore{fn drop(&mut self){PAGE_ZOOM.store(self.0,std::sync::atomic::Ordering::Relaxed);}}
        let _restore=Restore(old);PAGE_ZOOM.store(100,std::sync::atomic::Ordering::Relaxed);
        let(_dir,path,page,_other,mut app)=fixture();send(&mut app,Action::Toggle);send(&mut app,Action::Tool(Pen::Brush));
        send(&mut app,Action::Begin(At{sheet:0,x:0.01,y:0.10}));send(&mut app,Action::Move(At{sheet:0,x:0.01,y:0.20}));send(&mut app,Action::Finish(None));
        send(&mut app,Action::Begin(At{sheet:0,x:0.5,y:0.10}));send(&mut app,Action::Move(At{sheet:0,x:0.5,y:0.20}));send(&mut app,Action::Finish(None));
        let raw=app.ink.raw.clone().unwrap();let original=app.ink.layer.clone();send(&mut app,Action::Tool(Pen::Eraser));
        let bounds=Rectangle::with_size(Size::new(1100.,2800.));let(s,left)=page_geometry(bounds.width,app.layout.config.page_width);let(w,h)=(s*app.layout.config.page_width,s*app.layout.config.page_height);
        let pos=|x:f32|Point::new(left+w*x,PAGE_TOP_GAP+h*0.15);let mut grab=false;
        let evt=|app:&mut App,grab:&mut bool,e,p|{let program=PageCanvas{ locale: crate::i18n::Locale::Ru,doc:app.editor.document(),layout:&app.layout,caret:None,selection:None,image_handles:&app.image_handles,dragging:false,ctrl:false,hover:None,ink:Some(&app.ink)};
            let(status,msg)=canvas::Program::update(&program,grab,e,bounds,mouse::Cursor::Available(p));assert_eq!(status,event::Status::Captured);if let Some(msg)=msg{let _=app.update(msg);}};
        evt(&mut app,&mut grab,canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),pos(0.1));
        let edge=pos(-0.02);evt(&mut app,&mut grab,canvas::Event::Mouse(mouse::Event::CursorMoved{position:edge}),edge);
        let draft=app.ink.draft.as_ref().unwrap();assert!(draft.edge_reached);assert_eq!(draft.points.last().unwrap().0,0.0);
        let preview=draft.eraser_preview.as_ref().unwrap().strokes(&original[&0]).cloned().collect::<Vec<_>>();assert_ne!(preview,original[&0]);
        assert_eq!(ProjectDatabase::open(&path).unwrap().get_page_ink_raw(page).unwrap().as_deref(),Some(raw.as_str()));
        // Queued reentry messages after the boundary event must not extend
        // the sweep across the untouched second stroke.
        let edge_points=app.ink.draft.as_ref().unwrap().points.clone();
        let reentry=At{sheet:0,x:0.7,y:0.15};
        send(&mut app,Action::Move(reentry));assert_eq!(app.ink.draft.as_ref().unwrap().points,edge_points);
        assert_eq!(app.ink.draft.as_ref().unwrap().eraser_preview.as_ref().unwrap().strokes(&original[&0]).cloned().collect::<Vec<_>>(),preview);
        send(&mut app,Action::Finish(Some(reentry)));grab=false;assert_eq!(app.ink.strokes(0),preview.as_slice());
        assert_eq!(app.ink.strokes(0).last(),original[&0].last());
        send(&mut app,Action::Undo);assert_eq!(app.ink.layer,original);
        evt(&mut app,&mut grab,canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),pos(0.01));assert!(app.ink.draft.is_some());
        let _=app.update(Message::PageZoom(10));assert!(app.ink.draft.is_none());assert_eq!(app.ink.raw.as_deref(),Some(raw.as_str()));
        evt(&mut app,&mut grab,canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),pos(0.01));assert_eq!(app.ink.layer,original);
    }

    #[test]
    fn editor_eraser_focus_loss_and_point_limit_cancel_without_persisting(){
        let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        let(_dir,path,page,_other,mut app)=fixture();send(&mut app,Action::Toggle);
        send(&mut app,Action::Begin(At{sheet:0,x:0.2,y:0.2}));send(&mut app,Action::Finish(None));
        let raw=app.ink.raw.clone().unwrap();send(&mut app,Action::Tool(Pen::Eraser));
        let size=Size::new(900.,800.);let viewport=Rectangle::with_size(size);
        let(s,left)=page_geometry(size.width,app.layout.config.page_width);
        let p=Point::new(left+0.2*app.layout.config.page_width*s,PAGE_TOP_GAP+0.2*app.layout.config.page_height*s);
        let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let messages={
            let program=PageCanvas{ locale: crate::i18n::Locale::Ru,doc:app.editor.document(),layout:&app.layout,caret:None,selection:None,image_handles:&app.image_handles,
                dragging:false,ctrl:false,hover:None,ink:Some(&app.ink)};
            let mut widget=ViewportPageCanvas{program,width:Length::Fill,height:Length::Fill,revision:0};
            let mut tree=Tree::new(&widget as &dyn Widget<Message,Theme,Renderer>);
            let node=widget.layout(&mut tree,&r,&layout::Limits::new(size,size));let mut msgs=Vec::new();let mut clipboard=iced::advanced::clipboard::Null;
            for ev in [Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),Event::Window(iced::window::Event::Unfocused)] {
                let mut shell=iced::advanced::Shell::new(&mut msgs);widget.on_event(&mut tree,ev,iced::advanced::Layout::new(&node),mouse::Cursor::Available(p),&r,&mut clipboard,&mut shell,&viewport);
            }
            msgs
        };
        assert!(messages.len()==2&&matches!(messages[0].ink_intent(),Some(Action::Begin(_)))&&matches!(messages[1].ink_intent(),Some(Action::Cancel)));
        for msg in messages {let _=app.update(msg);}assert!(app.ink.draft.is_none());
        send(&mut app,Action::Begin(At{sheet:0,x:0.2,y:0.2}));assert!(app.ink.draft.is_some());
        app.ink.draft.as_mut().unwrap().points.resize(MAX_POINTS,(0.2,0.2));
        send(&mut app,Action::Move(At{sheet:0,x:0.3,y:0.3}));assert!(app.ink.draft.is_none());
        send(&mut app,Action::Finish(None));
        assert_eq!(ProjectDatabase::open(path).unwrap().get_page_ink_raw(page).unwrap().as_deref(),Some(raw.as_str()));
        assert_eq!(app.ink.raw.as_deref(),Some(raw.as_str()));
    }

    #[test]
    fn actual_editor_ink_gesture_preserves_selection_links_and_reopens_then_undoes_erase(){
        let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        let (_dir,path,a,b,mut app)=fixture();
        app.editor.set_cursor(EditorPosition{block:0,offset:0},false);
        app.editor.set_cursor(EditorPosition{block:0,offset:5},true);
        let selection=app.editor.selection_range();let before=app.editor.document().to_html();
        let revision=app.editor.document_revision();
        send(&mut app,Action::Toggle);send(&mut app,Action::Color(0xE53935));send(&mut app,Action::Tool(Pen::Marker));
        let bounds=Rectangle::new(Point::new(100.,-40.),Size::new(900.,2000.));
        let (s,left)=page_geometry(bounds.width,app.layout.config.page_width);
        let (pw,ph)=(app.layout.config.page_width,app.layout.config.page_height);
        let at_point=|x:f32,y:f32|Point::new(bounds.x+left+pw*s*x,bounds.y+PAGE_TOP_GAP+ph*s*y);
        let p=at_point(0.2,0.2);let q=at_point(0.45,0.25);
        let mut state=false;
        for (event,pos) in [
            (canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),p),
            (canvas::Event::Mouse(mouse::Event::CursorMoved{position:q}),q),
            (canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),q)]
        {
            let program=PageCanvas{ locale: crate::i18n::Locale::Ru,doc:app.editor.document(),layout:&app.layout,caret:None,selection,image_handles:&app.image_handles,
                dragging:false,ctrl:false,hover:None,ink:Some(&app.ink)};
            let (status,msg)=canvas::Program::update(&program,&mut state,event,bounds,mouse::Cursor::Available(pos));
            assert_eq!(status,event::Status::Captured);
            let _=app.update(msg.expect("ink message"));
        }
        assert_eq!(app.editor.document().to_html(),before);
        assert_eq!(app.editor.document_revision(),revision);
        assert_eq!(app.editor.selection_range(),selection);
        assert_eq!(app.ink.strokes(0).len(),1);
        let saved=app.project.as_ref().unwrap().db.get_page_ink_raw(a).unwrap().unwrap();
        assert_eq!(decode(&saved).unwrap(),app.ink.layer);assert!(app.ink.encoded_sheets.is_some());
        let _=app.update(Message::SelectPage(b));assert!(app.ink.encoded_sheets.is_none());
        assert!(app.ink.strokes(0).is_empty());assert!(!app.ink.mode());
        let _=app.update(Message::SelectPage(a));
        assert_eq!(app.ink.strokes(0).len(),1);
        let(mut reopened,_)=App::new();reopened.open_path(path.clone());reopened.refresh_ink();
        assert_eq!(reopened.ink.strokes(0).len(),1);assert!(reopened.ink.encoded_sheets.is_none());
        // Open settings from the color ring, then select the eraser through
        // the real overlay. Keep thickness editable.
        reopened.show_pages=true;reopened.show_world=true;
        let win=reopened.main_window_opening.unwrap();
        let _=reopened.update(Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);
        let _=reopened.update(Message::WindowResized(win,size.width,size.height));
        let mut tree=Tree::empty();
        let button_sized=|b:Rectangle|(b.width-TOOL_BTN).abs()<0.2&&(b.height-TOOL_BTN).abs()<0.2;
        let trigger=|app:&App,tree:&mut Tree|toolbar_dropdown::tests::locate(app,tree,size,false,
            |b|(b.width-48.).abs()<0.2&&(b.height-TOOL_BTN).abs()<0.2,
            |m|matches!(m.ink_intent(),Some(Action::PanelToggle))).1;
        let msg=trigger(&reopened,&mut tree);let _=reopened.update(msg);
        assert!(reopened.ink.drawing()&&!reopened.ink.panel_visible());
        let (_,msg)=toolbar_dropdown::tests::locate(&reopened,&mut tree,size,true,button_sized,
            |m|matches!(m.ink_intent(),Some(Action::PaletteRing)));
        let _=reopened.update(msg);assert!(reopened.ink.panel_visible());
        let(_,msg)=toolbar_dropdown::tests::locate(&reopened,&mut tree,size,true,button_sized,
            |m|matches!(m.ink_intent(),Some(Action::Tool(Pen::Eraser))));
        let _=reopened.update(msg);
        assert!(reopened.ink.erasing()&&reopened.ink.panel_visible());
        assert_eq!(reopened.ink.width,Pen::Eraser.width());
        let msgs=toolbar_dropdown::tests::click(&reopened,&mut tree,size,Point::new(500.,700.));
        assert!(msgs.iter().any(|m|matches!(m.ink_intent(),Some(Action::PanelClose))));
        for msg in msgs {let _=reopened.update(msg);}
        assert!(!reopened.ink.panel_visible()&&reopened.ink.erasing());
        assert_eq!(reopened.ink.layer,decode(&saved).unwrap());
        for (event,pos) in [
            (canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),at_point(0.31,0.19)),
            (canvas::Event::Mouse(mouse::Event::CursorMoved{position:at_point(0.31,0.31)}),at_point(0.31,0.31)),
            (canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),at_point(0.31,0.31))]
        {
            let program=PageCanvas{ locale: crate::i18n::Locale::Ru,doc:reopened.editor.document(),layout:&reopened.layout,caret:None,selection:None,image_handles:&reopened.image_handles,
                dragging:false,ctrl:false,hover:None,ink:Some(&reopened.ink)};
            let (status,msg)=canvas::Program::update(&program,&mut state,event,bounds,mouse::Cursor::Available(pos));
            assert_eq!(status,event::Status::Captured);
            let _=reopened.update(msg.expect("eraser event must reach App"));
        }
        let snapshot=|app:&mut App,label:&str| {
            let Some(dir)=std::env::var_os("WW_ERASER_FRAME_DIR") else{return;};
            app.show_pages=true;app.show_world=true;
            if let Some(win)=app.main_window_opening {let _=app.update(Message::MainWindowOpened(win));}
            let win=app.main_window_id.unwrap();
            for (w,h) in [(1500,800),(1920,1080)] {
                let _=app.update(Message::WindowResized(win,w as f32,h as f32));
                let size=Size::new(w as f32,h as f32);let viewport=Rectangle::with_size(size);
                let mut element=app.main_view();let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                let mut tree=Tree::new(element.as_widget());let node=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
                element.as_widget().draw(&tree,&mut r,&app.theme(),&renderer::Style::default(),iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
                let Renderer::Secondary(mut r)=r else{panic!()};let mut pixels=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
                let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
                r.draw::<&str>(&mut pixels.as_mut(),&mut mask,&physical,&[viewport],Color::WHITE,&[]);
                pixels.save_png(PathBuf::from(&dir).join(format!("{label}-{w}.png"))).unwrap();
            }
        };
        snapshot(&mut reopened,"editor-eraser-active");
        let original=decode(&saved).unwrap();
        let clipped=reopened.ink.layer.clone();
        let fragments=reopened.ink.strokes(0);
        assert_eq!(fragments.len(),2);
        let source=&original[&0][0];
        assert_eq!(fragments[0].points.first(),source.points.first());
        assert_eq!(fragments[1].points.last(),source.points.last());
        assert!(fragments[0].points.last().unwrap().0<0.31 && fragments[1].points.first().unwrap().0>0.31);
        for f in fragments {assert_eq!((f.rgb,f.width,f.opacity),(source.rgb,source.width,source.opacity));}
        reopened.on_key(Key::Character("z".into()),Modifiers::CTRL,None);
        assert_eq!(reopened.ink.layer,original);
        reopened.on_key(Key::Character("y".into()),Modifiers::CTRL,None);
        assert_eq!(reopened.ink.layer,clipped);
        let raw=reopened.project.as_ref().unwrap().db.get_page_ink_raw(a).unwrap().unwrap();
        assert_eq!(decode(&raw).unwrap(),reopened.ink.layer);
        let history=reopened.ink.undo.len();
        send(&mut reopened,Action::Begin(At{sheet:0,x:0.99,y:0.99}));send(&mut reopened,Action::Finish(None));
        assert_eq!(reopened.ink.undo.len(),history);
        send(&mut reopened,Action::Begin(At{sheet:0,x:0.2,y:0.2}));send(&mut reopened,Action::Move(At{sheet:0,x:0.45,y:0.25}));
        send(&mut reopened,Action::Cancel);
        assert_eq!(reopened.ink.layer,clipped);assert_eq!(reopened.ink.undo.len(),history);
        assert_eq!(reopened.project.as_ref().unwrap().db.get_page_ink_raw(a).unwrap().as_deref(),Some(raw.as_str()));
        // The same trigger exits even from eraser mode; entering once
        // more selects Pencil. Neither action changes saved ink.
        let _=reopened.update(Message::WindowResized(win,size.width,size.height));
        let msg=trigger(&reopened,&mut tree);let _=reopened.update(msg);
        assert!(!reopened.ink.mode()&&!reopened.ink.panel_visible());
        assert_eq!(reopened.ink.layer,clipped);
        let msg=trigger(&reopened,&mut tree);let _=reopened.update(msg);
        assert!(reopened.ink.drawing()&&!reopened.ink.erasing()&&!reopened.ink.panel_visible());
        assert_eq!(reopened.ink.pen,Pen::Pencil);
        assert_eq!(reopened.ink.layer,clipped);
        // The user requested the drawing-tools strip above Finish. Its
        // live controls are now anchored in a nonmodal overlay, not the
        // old embedded footer. Check the real rectangle and click route.
        let(finish,msg)=toolbar_dropdown::tests::locate(&reopened,&mut tree,size,true,
            |b|(b.width-DRAW_FINISH_W).abs()<0.2&&(b.height-TOOL_BTN).abs()<0.2,
            |m|matches!(m.ink_intent(),Some(Action::FinishDrawing)));
        assert!(finish.x>=0.&&finish.y>=0.&&finish.x+finish.width<=size.width&&finish.y+finish.height<=size.height);
        let (tool,_)=toolbar_dropdown::tests::locate(&reopened,&mut tree,size,true,
            |b|(b.width-TOOL_BTN).abs()<0.2&&(b.height-TOOL_BTN).abs()<0.2,
            |m|matches!(m.ink_intent(),Some(Action::AdjacentTool{pen:Pen::Marker,..})));
        assert!(tool.y+tool.height<=finish.y+0.1);
        if let Some(dir)=std::env::var_os("WW_AUDIT14_FRAME_DIR"){
            let frame=toolbar_dropdown::tests::raster(&reopened,&mut tree,size,1.);
            frame.save_png(PathBuf::from(dir).join("audit14-finish-reopened.png")).unwrap();
        }
        let _=reopened.update(msg);assert!(!reopened.ink.mode());
        assert_eq!(reopened.editor.document().to_html(),before);
        drop(reopened);
        let(mut reopened_again,_)=App::new();reopened_again.open_path(path);reopened_again.refresh_ink();
        assert_eq!(reopened_again.ink.layer,clipped);
        assert_eq!(reopened_again.editor.document().to_html(),before);
    }

    fn assert_pencil_swatch(app:&App,rgb:u32){
        let size=Size::new(100.,50.);let viewport=Rectangle::with_size(size);
        let element=app.ink_pencil_button();let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let mut tree=Tree::new(element.as_widget());
        let node=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(Size::ZERO,size));
        let bounds=iced::advanced::Layout::new(&node).bounds();
        assert_eq!(bounds.size(),Size::new(48.,TOOL_BTN),"same combined tool geometry as the map");
        element.as_widget().draw(&tree,&mut r,&app.theme(),&renderer::Style::default(),iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
        let Renderer::Secondary(mut skia)=r else{panic!("software renderer")};
        let layers=skia.layers();
        let swatches=layers.iter().flat_map(|layer|layer.quads.iter())
            .filter(|(q,b)| (q.bounds.width-13.).abs()<0.01 && (q.bounds.height-13.).abs()<0.01
                && *b==Background::Color(hex(rgb)) && q.border.width==1. && q.border.color==pal_muted())
            .map(|(q,_)|q.bounds).collect::<Vec<_>>();
        assert_eq!(swatches.len(),1,"expected one actual bordered swatch of #{rgb:06x}");
        let swatch=swatches[0];
        // Iced Button::layout uses padded(), not centered positioning:
        // with 4px top padding and an 18px row, the center of the row is
        // y=13, one logical pixel above the center of a 28px button.
        // Match the actual map tool's rendered relative swatch geometry;
        // retaining its shared padding and row alignment is intentional.
        assert!((swatch.center_y()-bounds.center_y()).abs()<=1.01,
            "drawing swatch must be centered to the map's padding: {swatch:?} / {bounds:?}");
        assert!(swatch.x>bounds.center_x() && swatch.x+swatch.width<=bounds.x+bounds.width);
        let icons=layers.iter().flat_map(|layer|layer.images.iter())
            .filter_map(|image|match image { iced_tiny_skia::graphics::Image::Vector(svg,b)=>Some((svg.handle.id(),*b)),_=>None })
            .collect::<Vec<_>>();
        assert_eq!(icons.len(),1,"the combined tool must show one current-tool icon");
        assert_eq!(icons[0].0,toolbar_icon_handle(app.ink.pen.icon(),app.ink.mode(),is_dark()).id());
        let icon=icons[0].1;
        assert!((swatch.x-icon.x-icon.width-5.).abs()<0.01,"drawing icon/swatch gap: {icon:?} / {swatch:?}");
        assert!((icon.center_y()-swatch.center_y()).abs()<0.01,"drawing icon and swatch must share a row center");
        let map_size=Size::new(1000.,50.);let viewport=Rectangle::with_size(map_size);
        let map_tools=app.map_tools();let mut map_r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let mut map_tree=Tree::new(map_tools.as_widget());
        let map_node=map_tools.as_widget().layout(&mut map_tree,&map_r,&layout::Limits::new(Size::ZERO,map_size));
        map_tools.as_widget().draw(&map_tree,&mut map_r,&app.theme(),&renderer::Style::default(),iced::advanced::Layout::new(&map_node),mouse::Cursor::Unavailable,&viewport);
        let Renderer::Secondary(mut map_skia)=map_r else{panic!("software map renderer")};
        let map_layers=map_skia.layers();
        let map_swatches=map_layers.iter().flat_map(|layer|layer.quads.iter())
            .filter(|(q,b)| (q.bounds.width-13.).abs()<0.01 && (q.bounds.height-13.).abs()<0.01
                && *b==Background::Color(parse_color(&app.map_studio.brush_color())) && q.border.width==1. && q.border.color==pal_muted())
            .map(|(q,_)|q.bounds).collect::<Vec<_>>();
        assert_eq!(map_swatches.len(),1,"expected one actual map swatch");
        let map_swatch=map_swatches[0];
        let map_button=map_layers.iter().flat_map(|layer|layer.quads.iter())
            .find_map(|(q,_)| (q.bounds.size()==Size::new(48.,TOOL_BTN) && q.bounds.contains(map_swatch.center())).then_some(q.bounds))
            .expect("actual 48x28 map swatch button");
        assert!((swatch.x-bounds.x-(map_swatch.x-map_button.x)).abs()<0.01,
            "editor and map horizontal swatch padding differ: {swatch:?}/{bounds:?} vs {map_swatch:?}/{map_button:?}");
        assert!((swatch.y-bounds.y-(map_swatch.y-map_button.y)).abs()<0.01,
            "editor and map vertical swatch padding differ: {swatch:?}/{bounds:?} vs {map_swatch:?}/{map_button:?}");
    }

    #[test]
    fn actual_editor_drawing_dropdown_shows_selected_tool_icon_and_color(){
        let (_dir,_path,page,_other,mut app)=fixture();
        app.show_pages=true;app.show_world=true;
        let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));
        let mut tree=Tree::empty();
        assert_eq!(app.ink.pen,Pen::Pencil);
        assert_pencil_swatch(&app,app.ink.effective_rgb());
        let trigger=|app:&App,tree:&mut Tree|toolbar_dropdown::tests::locate(app,tree,size,false,
            |b|(b.width-48.).abs()<0.2&&(b.height-TOOL_BTN).abs()<0.2,
            |m|matches!(m.ink_intent(),Some(Action::PanelToggle))).1;
        let msg=trigger(&app,&mut tree);let _=app.update(msg);assert!(app.ink.mode()&&!app.ink.panel_visible());
        let msg=trigger(&app,&mut tree);let _=app.update(msg);assert!(!app.ink.mode()&&!app.ink.panel_visible());
        let msg=trigger(&app,&mut tree);let _=app.update(msg);assert!(app.ink.mode()&&!app.ink.panel_visible());
        let (_,msg)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,
            |b|(b.width-TOOL_BTN).abs()<0.2&&(b.height-TOOL_BTN).abs()<0.2,
            |m|matches!(m.ink_intent(),Some(Action::PaletteRing)));
        let _=app.update(msg);assert!(app.ink.panel_visible());
        let(_,msg)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,
            |b|(b.width-22.).abs()<0.2&&(b.height-22.).abs()<0.2,
            |m|matches!(m.ink_intent(),Some(Action::Color(0x3975b7))));
        let _=app.update(msg);
        for pen in [Pen::Marker,Pen::Pen,Pen::Brush,Pen::Pencil,Pen::Eraser] {
            let(_,msg)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,
                |b|(b.width-TOOL_BTN).abs()<0.2&&(b.height-TOOL_BTN).abs()<0.2,
                |m|matches!(m.ink_intent(),Some(Action::Tool(chosen)) if *chosen==pen));
            let _=app.update(msg);
            assert_eq!(app.ink.pen,pen);
            assert_pencil_swatch(&app,0x3975b7);
        }
        assert!(app.ink.erasing());
        let msgs=toolbar_dropdown::tests::click(&app,&mut tree,size,Point::new(500.,700.));
        assert!(msgs.iter().any(|m|matches!(m.ink_intent(),Some(Action::PanelClose))));
        for msg in msgs {let _=app.update(msg);}
        assert!(!app.ink.panel_visible());
        assert_pencil_swatch(&app,0x3975b7);
        // The user requested the drawing-tools strip above Finish. Its
        // live controls are now anchored in a nonmodal overlay, not the
        // old embedded footer. Check the real rectangle and click route.
        let(finish,msg)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,
            |b|(b.width-DRAW_FINISH_W).abs()<0.2&&(b.height-TOOL_BTN).abs()<0.2,
            |m|matches!(m.ink_intent(),Some(Action::FinishDrawing)));
        assert!(finish.x>=0.&&finish.y>=0.&&finish.x+finish.width<=size.width&&finish.y+finish.height<=size.height);
        let (tool,_)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,
            |b|(b.width-TOOL_BTN).abs()<0.2&&(b.height-TOOL_BTN).abs()<0.2,
            |m|matches!(m.ink_intent(),Some(Action::AdjacentTool{pen:Pen::Marker,..})));
        assert!(tool.y+tool.height<=finish.y+0.1);
        if let Some(dir)=std::env::var_os("WW_AUDIT14_FRAME_DIR"){
            let frame=toolbar_dropdown::tests::raster(&app,&mut tree,size,1.);
            frame.save_png(PathBuf::from(dir).join("audit14-finish-app.png")).unwrap();
        }
        let _=app.update(msg);
        assert!(!app.ink.mode());assert_eq!(app.ink.pen,Pen::Eraser);
        assert_pencil_swatch(&app,0x3975b7);
        assert!(app.ink.layer.is_empty());
        assert!(app.project.as_ref().unwrap().db.get_page_ink_raw(page).unwrap().is_none());
    }

    #[test]
    fn default_editor_pencil_tracks_accent_but_preserves_overrides_and_existing_strokes(){
        let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        let (_dir,path,page,_other,mut app)=fixture();
        let choose=|app:&mut App,color:Option<&str>| {
            let _=app.update(Message::AccentWindow);
            let _=app.update(Message::ColorSet(color.map(str::to_owned)));
            let _=app.update(Message::ColorWindow(false));
        };
        let snapshot=|app:&App,label:&str| {
            let Some(dir)=std::env::var_os("WW_E_PENCIL_FRAME_DIR") else{return;};
            let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
            let mut element=app.main_view();let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let mut tree=Tree::new(element.as_widget());let node=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));
            element.as_widget().draw(&tree,&mut r,&app.theme(),&renderer::Style::default(),iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
            let Renderer::Secondary(mut r)=r else{panic!()};let mut pixels=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();
            let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);
            r.draw::<&str>(&mut pixels.as_mut(),&mut mask,&physical,&[viewport],Color::WHITE,&[]);
            pixels.save_png(PathBuf::from(dir).join(format!("{label}.png"))).unwrap();
        };
        let _=app.update(Message::Tool(Tool::SetLight));choose(&mut app,None);
        app.show_pages=true;app.show_world=true;
        let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));let _=app.update(Message::WindowResized(win,1500.,800.));
        assert!(app.ink.rgb.is_none());assert_eq!(app.ink.displayed_color_input(),"#c6c6c6");
        assert_pencil_swatch(&app,0xc6c6c6);snapshot(&app,"editor-pencil-inactive-light");
        send(&mut app,Action::PanelToggle);assert!(app.ink.mode()&&!app.ink.panel_visible());
        send(&mut app,Action::PaletteRing);assert!(app.ink.panel_visible());
        assert_pencil_swatch(&app,0xc6c6c6);snapshot(&app,"editor-pencil-default-light");
        send(&mut app,Action::PanelClose);
        let begin=|app:&mut App,y:f32|send(app,Action::Begin(At{sheet:0,x:0.18,y}));
        let finish=|app:&mut App,y:f32|{send(app,Action::Move(At{sheet:0,x:0.5,y}));send(app,Action::Finish(None));};
        begin(&mut app,0.2);choose(&mut app,Some("#3975b7"));finish(&mut app,0.2);
        assert_eq!(app.ink.strokes(0)[0].rgb,0xc6c6c6);assert_eq!(app.ink.displayed_color_input(),"#3975b7");assert_pencil_swatch(&app,0x3975b7);
        begin(&mut app,0.24);finish(&mut app,0.24);
        let _=app.update(Message::Tool(Tool::SetDark));choose(&mut app,None);
        assert_eq!(app.ink.displayed_color_input(),"#4d5134");assert_pencil_swatch(&app,0x4d5134);
        begin(&mut app,0.28);finish(&mut app,0.28);
        send(&mut app,Action::PaletteRing);snapshot(&app,"editor-pencil-default-dark");send(&mut app,Action::Toggle);
        snapshot(&app,"editor-pencil-inactive-dark");send(&mut app,Action::Toggle);
        send(&mut app,Action::Color(0xE53935));let _=app.update(Message::Tool(Tool::SetLight));choose(&mut app,Some("#aa7733"));
        assert_eq!(app.ink.displayed_color_input(),"#e53935");assert_pencil_swatch(&app,0xe53935);
        begin(&mut app,0.32);finish(&mut app,0.32);
        send(&mut app,Action::ColorInput("#12ab34".into()));send(&mut app,Action::ColorApply);
        choose(&mut app,None);assert_eq!(app.ink.effective_rgb(),0x12ab34);assert_pencil_swatch(&app,0x12ab34);
        begin(&mut app,0.36);finish(&mut app,0.36);
        send(&mut app,Action::PaletteRing);snapshot(&app,"editor-pencil-explicit-after-theme-accent");
        send(&mut app,Action::Toggle);assert_pencil_swatch(&app,0x12ab34);snapshot(&app,"editor-pencil-inactive-explicit");
        let colors=|app:&App|app.ink.strokes(0).iter().map(|s|s.rgb).collect::<Vec<_>>();
        let expected=vec![0xc6c6c6,0x3975b7,0x4d5134,0xe53935,0x12ab34];
        assert_eq!(colors(&app),expected);
        let raw=app.project.as_ref().unwrap().db.get_page_ink_raw(page).unwrap().unwrap();
        assert_eq!(decode(&raw).unwrap(),app.ink.layer);
        let(mut reopened,_)=App::new();reopened.open_path(path);reopened.refresh_ink();
        assert_eq!(colors(&reopened),expected);assert!(reopened.ink.rgb.is_none());assert_eq!(reopened.ink.effective_rgb(),settings::LIGHT_DEFAULT_ACCENT);
    }

    #[test]
    fn pencil_defaults_to_saved_accent_on_project_open_without_recoloring_strokes(){
        let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        let settings_dir=tempfile::tempdir().unwrap();
        settings::with_test_file(settings_dir.path().join("settings.json"),||{
            let (_dir,path,page,other,mut app)=fixture();
            let _=app.update(Message::Tool(Tool::SetLight));
            let _=app.update(Message::AccentPicked(0x3975b7));
            assert_eq!(app.ink.effective_rgb(),0x3975b7);
            send(&mut app,Action::PanelToggle);send(&mut app,Action::PaletteRing);
            send(&mut app,Action::ColorApply); // no edit: must stay automatic
            assert!(app.ink.rgb.is_none());
            let _=app.update(Message::AccentPicked(0x168c86));
            assert_eq!(app.ink.effective_rgb(),0x168c86);
            send(&mut app,Action::Color(0xe53935));
            send(&mut app,Action::Begin(At{sheet:0,x:0.2,y:0.2}));
            send(&mut app,Action::Finish(None));
            assert_eq!(app.ink.strokes(0)[0].rgb,0xe53935);
            let _=app.update(Message::Tool(Tool::SetDark));
            let _=app.update(Message::AccentPicked(0x7955a5));
            assert_eq!(app.ink.effective_rgb(),0xe53935);
            let _=app.update(Message::SelectTab(other));
            assert_eq!(app.ink.effective_rgb(),0xe53935);
            let _=app.update(Message::SelectTab(page));
            assert_eq!(app.ink.strokes(0)[0].rgb,0xe53935);
            app.map_studio.selected_brush_color=Some("#12ab34".into());
            app.open_path(path.clone());app.refresh_ink();
            assert!(app.ink.rgb.is_none());assert_eq!(app.ink.effective_rgb(),0x7955a5);
            assert_eq!(app.map_studio.brush_color(),"#7955a5");
            assert_eq!(app.ink.strokes(0)[0].rgb,0xe53935);
            send(&mut app,Action::Color(0x212121));
            send(&mut app,Action::ColorAccent);
            assert_eq!(app.ink.effective_rgb(),0x7955a5);
            let(mut restarted,_)=App::new();restarted.open_path(path);restarted.refresh_ink();
            assert_eq!(restarted.ink.effective_rgb(),0x7955a5);
            assert_eq!(restarted.map_studio.brush_color(),"#7955a5");
            assert_eq!(restarted.ink.strokes(0)[0].rgb,0xe53935);
            // First actual pencil gesture in the new launch: use the
            // non-red saved accent, not the previously persisted red stroke.
            send(&mut restarted,Action::PanelToggle);
            assert!(restarted.ink.mode()&&!restarted.ink.panel_visible());
            let bounds=Rectangle::new(Point::new(100.,-40.),Size::new(900.,2000.));
            let (scale,left)=page_geometry(bounds.width,restarted.layout.config.page_width);
            let (pw,ph)=(restarted.layout.config.page_width,restarted.layout.config.page_height);
            let at_point=|x:f32,y:f32|Point::new(bounds.x+left+pw*scale*x,bounds.y+PAGE_TOP_GAP+ph*scale*y);
            let p=at_point(0.35,0.35);let q=at_point(0.55,0.38);
            let mut grab=false;
            for(event,pos) in [
                (canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),p),
                (canvas::Event::Mouse(mouse::Event::CursorMoved{position:q}),q),
                (canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),q)
            ] {
                let program=PageCanvas{ locale: crate::i18n::Locale::Ru,doc:restarted.editor.document(),layout:&restarted.layout,caret:None,selection:None,image_handles:&restarted.image_handles,
                    dragging:false,ctrl:false,hover:None,ink:Some(&restarted.ink)};
                let(status,msg)=canvas::Program::update(&program,&mut grab,event,bounds,mouse::Cursor::Available(pos));
                assert_eq!(status,event::Status::Captured);
                let _=restarted.update(msg.expect("first restarted pencil gesture"));
            }
            assert_eq!(restarted.ink.strokes(0).iter().map(|s|s.rgb).collect::<Vec<_>>(),[0xe53935,0x7955a5]);
            let raw=restarted.project.as_ref().unwrap().db.get_page_ink_raw(page).unwrap().unwrap();
            assert_eq!(decode(&raw).unwrap(),restarted.ink.layer);
        });
    }

    #[test]
    fn compact_wheel_custom_color_preserves_thickness_and_saved_annotations(){
        let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        let (_dir,_path,_page,_other,mut app)=fixture();
        send(&mut app,Action::PanelToggle);send(&mut app,Action::PaletteRing);
        assert!(app.ink.panel_visible());
        send(&mut app,Action::Tool(Pen::Marker));send(&mut app,Action::Width(18.5));
        send(&mut app,Action::Color(0x3975b7));
        send(&mut app,Action::Begin(At{sheet:0,x:0.2,y:0.2}));send(&mut app,Action::Finish(None));
        send(&mut app,Action::Brightness(0.));
        send(&mut app,Action::HueSat(1./3.,1.));
        assert_eq!(app.ink.effective_rgb(),0);
        send(&mut app,Action::Brightness(1.));
        assert_eq!(app.ink.effective_rgb(),0x00ff00);
        assert_eq!(app.ink.width,18.5);
        assert_eq!(app.ink.strokes(0)[0].rgb,0x3975b7);
        send(&mut app,Action::Begin(At{sheet:0,x:0.4,y:0.4}));send(&mut app,Action::Finish(None));
        assert_eq!(app.ink.strokes(0)[1].rgb,0x00ff00);
        assert_eq!(app.ink.strokes(0)[1].width,18.5);
        send(&mut app,Action::ColorAccent);assert!(app.ink.rgb.is_none());assert_eq!(app.ink.effective_rgb(),pal_accent_rgb());
        assert_eq!(app.ink.strokes(0).len(),2);
    }

    #[test]
    fn ink_conflict_does_not_replace_remote_or_leave_failed_draft_silently(){
        let(_dir,path,a,b,mut app)=fixture();
        send(&mut app,Action::Toggle);
        let peer=ProjectDatabase::open(path).unwrap();
        let remote=encode(&BTreeMap::new());
        peer.save_page_ink_verified(a,None,&remote).unwrap();
        send(&mut app,Action::Begin(At{sheet:0,x:0.2,y:0.2}));
        send(&mut app,Action::Finish(None));assert!(app.ink.has_pending());assert!(app.ink.encoded_sheets.is_some());
        assert!(app.ink.panel_visible());
        send(&mut app,Action::Retry);assert!(app.ink.has_pending());
        assert_eq!(peer.get_page_ink_raw(a).unwrap().as_deref(),Some(remote.as_str()));
        let _=app.update(Message::SelectPage(b));
        assert_eq!(app.project.as_ref().unwrap().page_id,a);
        send(&mut app,Action::Discard);assert!(!app.ink.has_pending());assert!(app.ink.encoded_sheets.is_none());
        assert_eq!(app.ink.raw.as_deref(),Some(remote.as_str()));
        let _=app.update(Message::SelectPage(b));
        assert_eq!(app.project.as_ref().unwrap().page_id,b);
    }

    #[test]
    fn actual_ink_widget_hover_and_batched_grab_no_spurious_messages() {
        let _lock=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        use iced::advanced::Widget;
        let (_dir,_path,_a,_b,mut app)=fixture();send(&mut app,Action::Toggle);
        let size=Size::new(900.,800.);let viewport=Rectangle::with_size(size);
        let program=PageCanvas{ locale: crate::i18n::Locale::Ru,doc:app.editor.document(),layout:&app.layout,caret:None,selection:None,image_handles:&app.image_handles,
            dragging:false,ctrl:false,hover:None,ink:Some(&app.ink)};
        let (scale,left)=page_geometry(size.width,app.layout.config.page_width);
        let at=Point::new(left+0.2*app.layout.config.page_width*scale,PAGE_TOP_GAP+0.2*app.layout.config.page_height*scale);
        let mut widget=ViewportPageCanvas{program,width:Length::Fill,height:Length::Fill,revision:0};
        let mut tree=Tree::new(&widget as &dyn Widget<Message,Theme,Renderer>);
        let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let node=widget.layout(&mut tree,&r,&layout::Limits::new(size,size));
        let mut msgs=Vec::new();let mut clipboard=iced::advanced::clipboard::Null;
        for _ in 0..1000 {
            let ev=mouse::Event::CursorMoved{position:at};
            let mut shell=iced::advanced::Shell::new(&mut msgs);
            assert_eq!(widget.on_event(&mut tree,Event::Mouse(ev),iced::advanced::Layout::new(&node),mouse::Cursor::Available(at),&r,&mut clipboard,&mut shell,&viewport),event::Status::Ignored);
        }
        assert!(msgs.is_empty(),"idle ink hover must emit no messages");
        // Deliver batch before the App consumes Begin. Wheel must not scroll/zoom.
        for ev in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::CursorMoved{position:at},mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Pixels{x:0.,y:100.}},mouse::Event::ButtonReleased(mouse::Button::Left)]{
            let mut shell=iced::advanced::Shell::new(&mut msgs);
            assert_eq!(widget.on_event(&mut tree,Event::Mouse(ev),iced::advanced::Layout::new(&node),mouse::Cursor::Available(at),&r,&mut clipboard,&mut shell,&viewport),event::Status::Captured);
        }
        assert_eq!(msgs.len(),3);drop(widget);
        for msg in msgs{let _=app.update(msg);}assert_eq!(app.ink.strokes(0).len(),1);
        send(&mut app,Action::Begin(At{sheet:0,x:0.2,y:0.2}));
        for i in 0..=MAX_POINTS {send(&mut app,Action::Move(At{sheet:0,x:0.2+(i%2) as f32/100.,y:0.2}));}
        assert!(app.ink.draft.as_ref().unwrap().limit_reached);send(&mut app,Action::Finish(None));
        assert!(app.status.contains("предел"));assert_eq!(app.ink.strokes(0).last().unwrap().points.len(),MAX_POINTS);
        send(&mut app,Action::Undo);assert_eq!(app.ink.strokes(0).len(),1);
    }

    fn raster(app:&App,ink:Option<&State>,bounds:Rectangle,screen:Rectangle,dpi:f32)->tiny_skia::Pixmap{
        let element:Element<'_,Message>=Element::new(ViewportPageCanvas{
            revision:app.editor.document_revision(),
            program:PageCanvas{ locale: crate::i18n::Locale::Ru,doc:app.editor.document(),layout:&app.layout,caret:None,selection:None,image_handles:&app.image_handles,
                dragging:false,ctrl:false,hover:None,ink},
            width:Length::Fixed(bounds.width),height:Length::Fixed(bounds.height)});
        let tree=Tree::new(element.as_widget());
        let node=layout::Node::new(bounds.size()).move_to(Point::new(bounds.x,bounds.y));
        let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        element.as_widget().draw(&tree,&mut r,&Theme::Light,&renderer::Style::default(),iced::advanced::Layout::new(&node),mouse::Cursor::Unavailable,&screen);
        let Renderer::Secondary(mut r)=r else{panic!()};
        let(w,h)=((screen.width*dpi) as u32,(screen.height*dpi) as u32);
        let mut output=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
        let vp=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),dpi as f64);
        r.draw::<&str>(&mut output.as_mut(),&mut mask,&vp,&[screen],Color::WHITE,&[]);
        output
    }

    #[test]
    fn filled_marker_is_continuous_and_translucent_once_at_crossings_and_round_ends(){
        let _zoom=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        struct Restore(u32);impl Drop for Restore{fn drop(&mut self){PAGE_ZOOM.store(self.0,std::sync::atomic::Ordering::Relaxed);}}
        let _restore=Restore(PAGE_ZOOM.load(std::sync::atomic::Ordering::Relaxed));
        PAGE_ZOOM.store(100,std::sync::atomic::Ordering::Relaxed);
        let (_dir,_path,_a,_b,mut app)=fixture();
        let(w,h)=(app.layout.config.page_width,app.layout.config.page_height);
        let bounds=Rectangle::new(Point::new(96.,64.),Size::new(900.,1200.));
        let screen=Rectangle::with_size(Size::new(1100.,760.));
        send(&mut app,Action::Toggle);send(&mut app,Action::Tool(Pen::Marker));send(&mut app,Action::Color(0xE53935));send(&mut app,Action::Width(24.));
        // Horizontal, diagonal and vertical segments cross/rejoin within ONE stroke.
        for (index,(x,y)) in [(200.,300.),(400.,300.),(300.,400.),(300.,250.)].into_iter().enumerate(){
            let at=At{sheet:0,x:x/w,y:y/h};send(&mut app,if index==0 {Action::Begin(at)} else {Action::Move(at)});
        }
        send(&mut app,Action::Finish(None));assert_eq!(app.ink.strokes(0).len(),1);
        for dpi in [1.,1.25,2.] {
            let normal=raster(&app,None,bounds,screen,dpi);
            let marked=raster(&app,Some(&app.ink),bounds,screen,dpi);
            let(s,left)=page_geometry(bounds.width,w);
            let pixel=|image:&tiny_skia::Pixmap,x:f32,y:f32| {
                let x=((bounds.x+left+x*s)*dpi).round() as u32;
                let y=((bounds.y+PAGE_TOP_GAP+y*s)*dpi).round() as u32;
                let off=((y*image.width()+x)*4) as usize;
                <[u8;4]>::try_from(&image.data()[off..off+4]).unwrap()
            };
            let straight=pixel(&marked,250.,300.);let base=pixel(&normal,250.,300.);
            assert_ne!(straight,base); assert!(straight[2]>straight[0] && straight[0]>100 && straight[0]<230, "must be translucent red {straight:?}");
            for (x,y) in [(300.,300.),(350.,350.),(300.,365.),(400.,300.),(191.,300.),(250.,309.)] {
                let color=pixel(&marked,x,y);
                assert!(color.into_iter().zip(straight).all(|(a,b)|a.abs_diff(b)<=2), "stroke at {x},{y}, DPI {dpi}: {color:?} vs {straight:?}");
            }
            for (x,y) in [(186.,300.),(190.,290.),(250.,314.)] {
                assert_eq!(pixel(&marked,x,y),pixel(&normal,x,y),"beyond round end or width at {x},{y}, DPI {dpi}");
            }
        }
    }

    #[test]
    fn ink_is_above_actual_glyph_pixels_and_clipped_to_paper_at_supported_dpi(){
        let _zoom=PAGE_ZOOM_TEST_LOCK.lock().unwrap();
        struct Restore(u32);impl Drop for Restore{fn drop(&mut self){PAGE_ZOOM.store(self.0,std::sync::atomic::Ordering::Relaxed);}}
        let _restore=Restore(PAGE_ZOOM.load(std::sync::atomic::Ordering::Relaxed));
        PAGE_ZOOM.store(100,std::sync::atomic::Ordering::Relaxed);
        let (_dir,_path,_a,_b,mut app)=fixture();
        let line=app.layout.pages[0].items.iter().find_map(|item|if let PlacedItem::Lines{lines,..}=item {lines.first()}else{None}).unwrap();
        let w=app.layout.config.page_width;let h=app.layout.config.page_height;
        let y=(line.y+line.height*0.5)/h;
        let x0=(line.x-4.).max(0.)/w;let x1=((line.x+240.)/w).min(1.);
        send(&mut app,Action::Toggle);send(&mut app,Action::Tool(Pen::Pen));send(&mut app,Action::Color(0xE53935));send(&mut app,Action::Width(24.));
        send(&mut app,Action::Begin(At{sheet:0,x:x0,y}));
        send(&mut app,Action::Move(At{sheet:0,x:x1,y}));send(&mut app,Action::Finish(None));
        // Add a vertical edge stroke; it must not paint the gray canvas outside paper.
        send(&mut app,Action::Begin(At{sheet:0,x:0.,y:0.08}));send(&mut app,Action::Move(At{sheet:0,x:0.,y:0.18}));send(&mut app,Action::Finish(None));
        let bounds=Rectangle::new(Point::new(96.,64.),Size::new(900.,1200.));
        let screen=Rectangle::with_size(Size::new(1100.,760.));
        for dpi in [1.,1.25,2.] {
            let normal=raster(&app,None,bounds,screen,dpi);
            let drawn=raster(&app,Some(&app.ink),bounds,screen,dpi);
            let overwritten_glyphs=normal.data().chunks_exact(4).zip(drawn.data().chunks_exact(4))
                .filter(|(a,b)|a[0]<100&&a[1]<100&&a[2]<100&&b[0]<100&&b[1]<100&&b[2]>150).count();
            assert!(overwritten_glyphs>10,"ink did not overlay glyphs at DPI {dpi}");
            let(s,left)=page_geometry(bounds.width,w);
            let x=((bounds.x+left-3.)*dpi).round() as u32;
            let y=((bounds.y+PAGE_TOP_GAP+h*s*0.12)*dpi).round() as u32;
            let i=((y*normal.width()+x)*4) as usize;
            assert_eq!(&normal.data()[i..i+4],&drawn.data()[i..i+4],"ink leaked across paper boundary");
        }
    }
}

#[cfg(test)]
mod performance_regressions {
    use super::*;
    pub(super) fn original_encode(layer:&Layer)->String {
        let pages:Vec<_>=layer.iter().filter(|(_,v)|!v.is_empty()).map(|(index,strokes)| {
            let strokes:Vec<_>=strokes.iter().map(|s| json!({"rgb":s.rgb,"width":s.width,"opacity":s.opacity,"points":s.points})).collect();
            json!({"index":index,"strokes":strokes})
        }).collect();
        json!({"version":1,"pages":pages}).to_string()
    }
    #[test]
    fn cached_sheet_replacements_are_original_canonical_bytes() {
        let mut layer=Layer::new();
        let mut seed=12345678u32;
        let mut random=||{seed=seed.wrapping_mul(1664525).wrapping_add(1013904223);seed as f32/u32::MAX as f32};
        for sheet in [0,5,7,usize::MAX] {
            let mut strokes=vec![];
            for i in 0..50 {
                let mut points=vec![(-0.0,0.0),(f32::MIN_POSITIVE,1.0),(f32::from_bits(1),0.9)];
                points.extend((0..40).map(|_|(random(),random())));
                strokes.push(Stroke{rgb:i,width:1.0+31.*random(),opacity:0.1+0.9*random(),points});
            }
            layer.insert(sheet,strokes);
        }
        // Empty sheets are intentionally omitted by the canonical encoder.
        let cache=encode_sheets(&layer);let raw=original_encode(&layer);
        assert!(compose_encoded(&cache,None)==raw,"whole canonical payload differs");
        for sheet in [0,1,5,6,9,10,usize::MAX] {
            for replacement in [None,Some(layer[&0].clone())] {
                let encoded=replacement.as_ref().map(|strokes|encode_sheet(sheet,strokes));
                let mut expected=layer.clone();
                if let Some(replacement)=replacement{expected.insert(sheet,replacement);}else{expected.remove(&sheet);}
                assert!(compose_encoded(&cache,Some((sheet,encoded.as_deref())))==original_encode(&expected),"replacement differs: {sheet}");
            }
        }
        let decoded=decode(&raw).unwrap();assert_eq!(decoded,layer);
    }
    #[test]
    fn eraser_broadphase_matches_original_including_points_and_crossings() {
        fn original(stroke:&Stroke,points:&[(f32,f32)],width:f32,w:f32,h:f32)->bool {
            let p=|(x,y):(f32,f32)|(x*w,y*h);
            let segs=|pts:&[(f32,f32)]|pts.iter().enumerate().map(|(i,a)|(*a,*pts.get(i+1).unwrap_or(a))).collect::<Vec<_>>();
            let eraser=segs(points);let radius=(width+stroke.width)*0.5;
            segs(&stroke.points).into_iter().any(|(a,b)| eraser.iter().any(|&(c,d)|segment_distance(p(a),p(b),p(c),p(d))<=radius))
        }
        let mut seed=42u32;let mut rnd=||{seed=seed.wrapping_mul(1664525).wrapping_add(1013904223);seed as f32/u32::MAX as f32};
        for i in 0..5000 {
            let base=(rnd(),rnd());
            let points=(0..1+i%9).map(|_|((base.0+0.05*rnd()).min(1.),(base.1+0.05*rnd()).min(1.))).collect();
            let stroke=Stroke{rgb:0,width:1.+31.*rnd(),opacity:1.,points};
            let base=(rnd(),rnd());
            let path:Vec<_>=(0..1+i%7).map(|_|((base.0+0.06*rnd()).min(1.),(base.1+0.06*rnd()).min(1.))).collect();
            let (width,w,h)=(1.+31.*rnd(),400.+1000.*rnd(),400.+1500.*rnd());
            assert_eq!(hit(&stroke,&path,width,w,h),original(&stroke,&path,width,w,h));
        }
    }
}

#[cfg(test)]
#[test]
fn exposed_editor_tools_select_by_real_click_and_preserve_palette_at_minimum() {
    let td=tempfile::tempdir().unwrap();
    settings::with_test_file(td.path().join("settings.json"),||{
        let path=td.path().join("Tools.nw");let db=ProjectDatabase::open(&path).unwrap();
        let chapter=db.create_page("Глава",PageKind::Page,None).unwrap();
        db.update_page(chapter,&PagePatch{content:Some("<p>Тест</p>".into()),..Default::default()}).unwrap();
        drop(db);
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(path);
        let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));
        let pen_rect=|b:Rectangle|(b.width-TOOL_BTN).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1;
        for alignment in [settings::ToolbarAlignment::Left,settings::ToolbarAlignment::Center,settings::ToolbarAlignment::Right]{
            let _=app.update(Message::SetToolbarAlignment(alignment));
            if !app.ink.mode(){let _=app.update(Message::Ink(Action::PanelToggle));}
            let mut tree=iced::advanced::widget::Tree::empty();
            app.ink.set_rgb(0x3975b7);
            let (initial_finish,_)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,
                |b|(b.width-DRAW_FINISH_W).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1,
                |m|matches!(m.ink_intent(),Some(Action::FinishDrawing)));
            for pen in [Pen::Marker,Pen::Pen,Pen::Brush,Pen::Eraser,Pen::Pencil]{
                let (bounds,message)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,pen_rect,
                    |m|matches!(m.ink_intent(),Some(Action::AdjacentTool{pen:p,..}) if *p==pen));
                assert!(bounds.x>=0.&&bounds.y>=0.&&bounds.x+bounds.width<=size.width&&bounds.y+bounds.height<=size.height);
                assert!(bounds.y+bounds.height<=initial_finish.y+0.1,"tool must be above finish: {bounds:?} vs {initial_finish:?}");
                let _=app.update(message);assert_eq!(app.ink.pen,pen);assert!(app.ink.mode());assert_eq!(app.ink.effective_rgb(),0x3975b7);
            }
            // Existing picker is still available and the direct strip gets out of the way.
            let (_,toggle)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,pen_rect,
                |m|matches!(m.ink_intent(),Some(Action::PaletteRing)));
            let _=app.update(toggle);assert!(app.ink.panel_visible());
            let _=app.update(Message::Ink(Action::PanelClose));
            let (finish,message)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,
                |b|(b.width-DRAW_FINISH_W).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1,
                |m|matches!(m.ink_intent(),Some(Action::FinishDrawing)));
            assert!(finish.y<700.);let _=app.update(message);assert!(!app.ink.mode());
        }
    });
}

#[cfg(test)]
#[test]
fn native_ctrl_history_routes_to_ink_in_strip_and_palette_in_both_layouts() {
    use keyboard::key::Code;
    let td=tempfile::tempdir().unwrap();
    settings::with_test_file(td.path().join("settings.json"),||{
        let path=td.path().join("Native ink history.nw");let db=ProjectDatabase::open(&path).unwrap();
        let chapter=db.create_page("Глава",PageKind::Page,None).unwrap();
        db.update_page(chapter,&PagePatch{content:Some("<p>Тест</p>".into()),..Default::default()}).unwrap();drop(db);
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(path);
        let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));
        let initial=app.editor.document().clone();
        let _=app.update(Message::Key(win,Key::Character("X".into()),Modifiers::empty(),Some("X".into())));
        let text=app.editor.document().clone();assert_ne!(text,initial);
        let _=app.update(Message::Ink(Action::PanelToggle));assert!(app.ink.mode());
        for action in [Action::Begin(At{sheet:0,x:0.2,y:0.2}),Action::Move(At{sheet:0,x:0.3,y:0.3}),Action::Finish(None)] {
            let _=app.update(Message::Ink(action));
        }
        let strokes=app.ink.layer.clone();assert!(!strokes.is_empty());
        let mut tree=iced::advanced::widget::Tree::empty();
        let mut native=|app:&mut App,code,letter,mods|toolbar_dropdown::tests::actual_history_key(app,&mut tree,size,win,code,letter,mods);
        native(&mut app,Code::KeyZ,"я",Modifiers::CTRL);assert!(app.ink.layer.is_empty());assert_eq!(app.editor.document(),&text);
        native(&mut app,Code::KeyY,"н",Modifiers::CTRL);assert_eq!(app.ink.layer,strokes);
        let _=app.update(Message::Ink(Action::PaletteRing));assert!(app.ink.panel_visible());
        native(&mut app,Code::KeyZ,"z",Modifiers::CTRL);assert!(app.ink.layer.is_empty());assert_eq!(app.editor.document(),&text);
        native(&mut app,Code::KeyY,"y",Modifiers::CTRL);assert_eq!(app.ink.layer,strokes);
        native(&mut app,Code::KeyZ,"я",Modifiers::CTRL);assert!(app.ink.layer.is_empty());
        native(&mut app,Code::KeyZ,"Я",Modifiers::CTRL|Modifiers::SHIFT);assert_eq!(app.ink.layer,strokes);
        native(&mut app,Code::KeyZ,"z",Modifiers::CTRL);assert!(app.ink.layer.is_empty());
        native(&mut app,Code::KeyY,"н",Modifiers::CTRL);assert_eq!(app.ink.layer,strokes);
        assert!(app.ink.panel_visible());assert_eq!(app.editor.document(),&text);
        let _=app.update(Message::Ink(Action::FinishDrawing));assert!(!app.ink.mode());
        native(&mut app,Code::KeyZ,"я",Modifiers::CTRL);
        assert_eq!(app.editor.document(),&initial);assert_eq!(app.ink.layer,strokes);
    });
}
