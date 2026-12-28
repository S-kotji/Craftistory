//! Manuscript annotations are a separate persisted vector layer; no text edits.
use super::*;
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
    fn label(self) -> &'static str { match self { Self::Pencil=>"Карандаш",Self::Marker=>"Маркер",Self::Pen=>"Фломастер",Self::Brush=>"Кисть",Self::Eraser=>"Ластик" } }
    fn icon(self)->&'static [u8]{
        match self{
            Self::Pencil=>ICON_MAP_DRAW,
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
#[derive(Debug)]
struct Pending { sheet:usize, strokes:Vec<Stroke>, history:History }
#[derive(Debug)]
struct Draft { point:At, points:Vec<(f32,f32)>, pen:Pen, rgb:u32,width:f32, document_instance:u64, document_revision:u64, limit_reached:bool }
#[derive(Debug)]
pub(super) struct State {
    pub(super) enabled:bool,
    panel_open:bool,
    pen:Pen, rgb:Option<u32>, width:f32, color_input:Option<String>,
    wheel_hsv:Option<(f32,f32,f32)>,
    identity:Option<(u64,i64)>,
    raw:Option<String>,
    layer:Layer,
    encoded_sheets:Option<BTreeMap<usize,Vec<u8>>>,
    draft:Option<Draft>,
    pending:Option<Pending>,
    undo:Vec<(usize,Vec<Stroke>)>,
    redo:Vec<(usize,Vec<Stroke>)>,
    load_failed:bool,
}
impl Default for State {
    fn default()->Self { Self { enabled:false,panel_open:false,pen:Pen::Pencil,rgb:None,width:1.5,color_input:None,wheel_hsv:None,
        identity:None,raw:None,layer:BTreeMap::new(),encoded_sheets:None,draft:None,pending:None,undo:Vec::new(),redo:Vec::new(),load_failed:false } }
}

#[derive(Debug,Clone)]
pub(super) enum Action {
    Toggle, FinishDrawing, EraserToggle, PanelToggle, PanelClose, Tool(Pen), Color(u32), ColorAccent, ColorInput(String), ColorApply, HueSat(f32,f32), Brightness(f32), Width(f32),
    Begin(At), Move(At), Finish(Option<At>), Cancel, Undo, Redo, Retry, Discard,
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
    let fail=||"Неверный формат рукописных пометок. Данные не изменены.".to_owned();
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
    pub(super) fn cancel(&mut self){ self.draft=None; }
    pub(super) fn drawing(&self)->bool { self.enabled && !self.load_failed && !self.has_pending() }
    pub(super) fn mode(&self)->bool { self.enabled }
    pub(super) fn erasing(&self)->bool { self.drawing() && self.pen==Pen::Eraser }
    // A failed commit must have reachable retry/discard controls, even if the
    // user hid the settings panel before starting the stroke.
    pub(super) fn panel_visible(&self)->bool { self.panel_open || self.has_pending() }
    fn strokes(&self,sheet:usize)->&[Stroke] {
        self.pending.as_ref().filter(|p|p.sheet==sheet).map(|p|p.strokes.as_slice())
            .or_else(||self.layer.get(&sheet).map(Vec::as_slice)).unwrap_or(&[])
    }
    fn push_point(&mut self,point:At) {
        let Some(draft)=self.draft.as_mut() else{return};
        if point.sheet!=draft.point.sheet ||
            !(0.0..=1.0).contains(&point.x) || !(0.0..=1.0).contains(&point.y) {return;}
        if draft.points.last().copied()!=Some((point.x,point.y)){
            if draft.points.len()>=MAX_POINTS{draft.limit_reached=true;return;}
            draft.points.push((point.x,point.y));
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
            if let Some(p)=at(layout,bounds,cursor) {
                if state.draft.as_ref().is_some_and(|d|d.point.sheet!=p.sheet){*grab=false;captured(Some(Action::Finish(None)))}
                else{captured(Some(Action::Move(p)))}
            }else{*grab=false;captured(Some(Action::Finish(None)))}
        }
        canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))=>{
            if !std::mem::take(grab){ignored()}else{captured(Some(Action::Finish(at(layout,bounds,cursor))))}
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

/// Distance between two closed segments: crossing segments have zero distance.
/// Inputs in document units (not zoomed pixels), including degenerate point segments.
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
pub(super) struct EraserPath { segments: Vec<((f32,f32),(f32,f32))>, bounds:(f32,f32,f32,f32), width:f32,w:f32,h:f32 }
fn point_bounds(points:impl Iterator<Item=(f32,f32)>)->(f32,f32,f32,f32){
    points.fold((f32::INFINITY,f32::INFINITY,f32::NEG_INFINITY,f32::NEG_INFINITY),|(a,b,c,d),(x,y)|(a.min(x),b.min(y),c.max(x),d.max(y)))
}
fn seg_bounds(a:(f32,f32),b:(f32,f32))->(f32,f32,f32,f32){(a.0.min(b.0),a.1.min(b.1),a.0.max(b.0),a.1.max(b.1))}
fn bounds_overlap(a:(f32,f32,f32,f32),b:(f32,f32,f32,f32),r:f32)->bool{
    let r=r+0.001;
    a.0<=b.2+r && b.0<=a.2+r && a.1<=b.3+r && b.1<=a.3+r
}
impl EraserPath {
    pub(super) fn new(points:&[(f32,f32)],width:f32,w:f32,h:f32)->Self{
        let p=|(x,y):(f32,f32)|(x*w,y*h);
        let segments=points.iter().enumerate().map(|(i,&a)|(p(a),p(*points.get(i+1).unwrap_or(&a)))).collect();
        Self{segments,bounds:point_bounds(points.iter().copied().map(p)),width,w,h}
    }
    fn hit(&self,stroke:&Stroke)->bool{self.hit_points(&stroke.points,stroke.width)}
    pub(super) fn hit_points(&self,points:&[(f32,f32)],width:f32)->bool{
        if points.is_empty(){return false;}
        let p=|(x,y):(f32,f32)|(x*self.w,y*self.h);
        let radius=(self.width+width)*0.5;
        if !bounds_overlap(point_bounds(points.iter().copied().map(p)),self.bounds,radius){return false;}
        points.iter().enumerate().any(|(i,&a)|{
            let a=p(a);let b=p(*points.get(i+1).unwrap_or(&points[i]));let bounds=seg_bounds(a,b);
            self.segments.iter().any(|&(c,d)|bounds_overlap(bounds,seg_bounds(c,d),radius)&&segment_distance(a,b,c,d)<=radius)
        })
    }
}
#[cfg(test)]
fn hit(stroke:&Stroke,points:&[(f32,f32)],width:f32,w:f32,h:f32)->bool{EraserPath::new(points,width,w,h).hit(stroke)}

// Keep each gesture reversible as a whole; cap stored snapshots by count/points.
fn push_ink_history(stack:&mut Vec<(usize,Vec<Stroke>)>,sheet:usize,strokes:Vec<Stroke>){
    stack.push((sheet,strokes));
    while stack.len()>24 || (stack.len()>1 && stack.iter().flat_map(|(_,v)|v)
        .map(|s|s.points.len()).sum::<usize>()>250_000){stack.remove(0);}
}

impl App {
    fn close_ink_panel(&mut self) {self.ink.panel_open=false;}
    pub(super) fn refresh_ink(&mut self) {
        let identity=self.project.as_ref().map(|p|(self.image_project_epoch,p.page_id));
        if self.ink.identity==identity {
            if self.active_tab()!=TabKind::Editor {self.ink.enabled=false;self.ink.cancel();self.close_ink_panel();}
            else if self.ink.draft.as_ref().is_some_and(|d| d.document_instance!=self.editor.document_instance() || d.document_revision!=self.editor.document_revision()) {self.ink.cancel();}
            return;
        }
        // A failed save must be explicitly resolved before navigation (gate in App::update).
        if self.ink.has_pending(){return;}
        self.ink.identity=identity;
        self.ink.layer.clear();self.ink.encoded_sheets=None;self.ink.undo.clear();self.ink.redo.clear();self.ink.raw=None;
        self.ink.load_failed=false;self.ink.enabled=false;self.ink.cancel();self.close_ink_panel();
        if let Some(project)=&self.project {
            match project.db.get_page_ink_raw(project.page_id) {
                Ok(None)=>{},
                Ok(Some(raw))=>match decode(&raw) {
                    Ok(layer)=>{self.ink.layer=layer;self.ink.raw=Some(raw);}
                    Err(error)=>{self.ink.load_failed=true;self.status=error;}
                },
                Err(error)=>{self.ink.load_failed=true;self.status=format!("Не удалось прочитать рукописные пометки: {error}");}
            }
        }
    }

    /// Keep a failed commit visible for explicit retry/discard; navigation and
    /// close requests cannot silently lose it. Never overwrite another writer.
    pub(super) fn ink_commit_pending(&mut self)->bool {
        let Some(pending)=self.ink.pending.as_ref() else{return true;};
        let Some(project)=self.project.as_ref() else{return false;};
        if self.ink.identity!=Some((self.image_project_epoch,project.page_id)){return false;}
        // Avoid adding work to opening and first paint: prepare canonical sheet
        // fragments only when the first completed gesture actually needs saving.
        if self.ink.encoded_sheets.is_none(){self.ink.encoded_sheets=Some(encode_sheets(&self.ink.layer));}
        let cache=self.ink.encoded_sheets.as_mut().expect("ink encoding cache");
        let replacement=(!pending.strokes.is_empty()).then(||encode_sheet(pending.sheet,&pending.strokes));
        let encoded=compose_encoded(cache,Some((pending.sheet,replacement.as_deref())));
        if encoded.len()>MAX_INK_BYTES {
            self.status="Слой пометок слишком велик. Не сохранён; можно отменить изменение.".into();
            return false;
        }
        match project.db.save_page_ink_verified(project.page_id,self.ink.raw.as_deref(),&encoded) {
            Ok(())=>{
                let pending=self.ink.pending.take().expect("pending");
                let previous=self.ink.layer.remove(&pending.sheet).unwrap_or_default();
                if !pending.strokes.is_empty(){self.ink.layer.insert(pending.sheet,pending.strokes);}
                if let Some(replacement)=replacement{cache.insert(pending.sheet,replacement);}
                else{cache.remove(&pending.sheet);}
                match pending.history {
                    History::Normal=>{
                        self.ink.redo.clear();
                        push_ink_history(&mut self.ink.undo,pending.sheet,previous);
                    }
                    History::Undo=>{
                        self.ink.undo.pop();
                        push_ink_history(&mut self.ink.redo,pending.sheet,previous);
                    }
                    History::Redo=>{
                        self.ink.redo.pop();
                        push_ink_history(&mut self.ink.undo,pending.sheet,previous);
                    }
                }
                self.ink.raw=Some(encoded);
                self.status="Пометки сохранены".into();true
            }
            Err(error)=>{
                self.status=format!("Пометки не сохранены. Повторите или отмените: {error}");false
            }
        }
    }

    pub(super) fn ink_action(&mut self,action:Action){
        self.refresh_ink();
        match action {
            Action::Retry=>{self.ink_commit_pending();return;}
            Action::Discard=>{
                self.ink.pending=None;self.ink.identity=None;
                self.refresh_ink();self.status="Несохранённое изменение пометок отменено".into();return;
            }
            _=>{}
        }
        if self.ink.has_pending() || self.ink.load_failed || self.active_tab()!=TabKind::Editor || self.project.is_none(){return;}
        match action {
            Action::Toggle=>{self.ink.enabled=!self.ink.enabled;self.ink.cancel();self.close_ink_panel();self.drag_link=None;self.link_hover=None;self.font_preview=None;self.font_grid_open=false;}
            Action::EraserToggle=>{
                if self.ink.erasing() {
                    self.ink_action(Action::Toggle);
                } else {
                    if !self.ink.enabled {self.ink_action(Action::Toggle);}
                    self.ink.pen=Pen::Eraser;self.ink.width=Pen::Eraser.width();
                    self.close_ink_panel();self.ink.cancel();
                    self.status="Ластик: проведите по пометкам, чтобы удалить штрихи. Ctrl+Z — отмена; Ctrl+Y — повтор.".into();
                }
            }
            Action::PanelToggle=>{
                let selecting=!self.ink.enabled||self.ink.pen==Pen::Eraser;
                if !self.ink.enabled {self.ink_action(Action::Toggle);}
                if selecting {
                    if self.ink.pen==Pen::Eraser {
                        self.ink.pen=Pen::Pencil;self.ink.width=Pen::Pencil.width();
                    }
                    // Select drawing on the first click, never open a menu
                    // in the way. A second click opens its color/tool picker.
                    self.close_ink_panel();
                    self.status="Рисование: нажмите карандаш ещё раз для настроек; Esc — выход.".into();
                } else {self.ink.panel_open=!self.ink.panel_open;}
                self.ink.cancel();
            }
            Action::FinishDrawing=>{
                if self.ink.enabled {
                    self.ink_action(Action::Toggle);
                    self.status="Рисование завершено. Можно продолжить ввод текста.".into();
                }
            }
            Action::PanelClose=>{self.close_ink_panel();self.ink.cancel();}
            Action::Tool(pen)=>{self.ink.pen=pen;self.ink.width=pen.width();self.ink.cancel();}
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
                self.status="Цвет пометок: шесть шестнадцатеричных цифр, например #3975b7".into();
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
                self.ink.draft=Some(Draft{point,points:vec![(point.x,point.y)],pen:self.ink.pen,rgb:self.ink.effective_rgb(),width:self.ink.width,document_instance:self.editor.document_instance(),document_revision:self.editor.document_revision(),limit_reached:false});
            }
            Action::Move(point)=>{
                self.ink.push_point(point);
                if self.ink.draft.as_ref().is_some_and(|d|d.limit_reached){self.status="Достигнут предел длины штриха. Начните новый штрих.".into();}
            },
            Action::Finish(point)=>{
                if let Some(point)=point{self.ink.push_point(point);}
                let Some(draft)=self.ink.draft.take() else{return;};
                if draft.document_instance!=self.editor.document_instance() || draft.document_revision!=self.editor.document_revision(){return;}
                let sheet=draft.point.sheet;
                let mut strokes=self.ink.layer.get(&sheet).cloned().unwrap_or_default();
                if draft.pen==Pen::Eraser {
                    let before=strokes.len();
                    let eraser=EraserPath::new(&draft.points,draft.width,self.layout.config.page_width,self.layout.config.page_height);
                    strokes.retain(|stroke|!eraser.hit(stroke));
                    if before==strokes.len(){if draft.limit_reached{self.status="Достигнут предел длины штриха. Начните новый штрих.".into();}return;}
                }else{strokes.push(Stroke{rgb:draft.rgb,width:draft.width,opacity:draft.pen.opacity(),points:draft.points});}
                self.ink.pending=Some(Pending{sheet,strokes,history:History::Normal});
                if self.ink_commit_pending()&&draft.limit_reached{self.status="Достигнут предел длины штриха. Начните новый штрих.".into();}
            }
            Action::Undo|Action::Redo=>{
                self.ink.cancel();
                let redo=matches!(action,Action::Redo);
                let stack=if redo{&self.ink.redo}else{&self.ink.undo};
                if let Some((sheet,strokes))=stack.last().cloned(){
                    self.ink.pending=Some(Pending{sheet,strokes,history:if redo{History::Redo}else{History::Undo}});
                    self.ink_commit_pending();
                }
            }
            Action::Cancel=>self.ink.cancel(),
            _=>{}
        }
    }

    pub(super) fn ink_pencil_button(&self)->Element<'_,Message>{
        let active=self.ink.mode() && !self.ink.erasing();
        let icon=if active { toolbar_icon(ICON_MAP_DRAW,true) } else {
            // One cached handle is sufficient even with arbitrary custom colors.
            // An active icon uses the normal contrasting toolbar foreground.
            static LAST:std::sync::OnceLock<std::sync::Mutex<Option<(u32,svg::Handle)>>> = std::sync::OnceLock::new();
            let rgb=self.ink.effective_rgb();
            let mut last=LAST.get_or_init(||std::sync::Mutex::new(None)).lock().unwrap_or_else(|e|e.into_inner());
            if last.as_ref().is_none_or(|(color,_)|*color!=rgb) {
                let svg_source=std::str::from_utf8(ICON_MAP_DRAW).expect("pencil SVG is UTF-8");
                *last=Some((rgb,svg::Handle::from_memory(thicken_strokes(&svg_source.replace("currentColor",&format!("#{rgb:06x}")),1.0).into_bytes())));
            }
            svg(last.as_ref().expect("cached pencil icon").1.clone())
                .width(Length::Fixed(ICON_PX)).height(Length::Fixed(ICON_PX)).content_fit(iced::ContentFit::Contain).into()
        };
        self.motion_dropdown(popup_motion::Quick::Ink,self.ink.panel_visible(),tip(button(container(icon).center(Length::Fill)).width(Length::Fixed(TOOL_BTN)).height(Length::Fixed(TOOL_BTN))
            .padding(4).style(ui_btn_style(active)).on_press(Message::Ink(Action::PanelToggle)),
            format!("Рисование поверх текста · #{:06x}{}",self.ink.effective_rgb(),if self.ink.rgb.is_none() {" (акцент темы)"}else{""}),tooltip::Position::Bottom).into(),
            ||self.ink_panel(),PANEL_W,Message::Ink(Action::PanelClose))
    }

    pub(super) fn ink_eraser_button(&self)->Element<'_,Message>{
        outlined_icon_button(ICON_ERASER,"Ластик — удалить пометки целыми штрихами (Ctrl+Z / Ctrl+Y)",
            Message::Ink(Action::EraserToggle),self.ink.erasing(),TOOL_BTN,TOOL_BTN)
    }

    pub(super) fn ink_panel(&self)->Element<'_,Message>{
        if self.ink.has_pending(){
            return column![text("Пометки не сохранены").color(pal_muted()).size(FONT_UI),
                row![text_btn("Повторить",Message::Ink(Action::Retry)),
                    text_btn("Отменить последнее изменение",Message::Ink(Action::Discard))].spacing(TOOL_GAP)].spacing(8).into();
        }
        let mut pens=Row::new().spacing(TOOL_GAP).align_y(iced::Alignment::Center);
        for pen in [Pen::Pencil,Pen::Marker,Pen::Pen,Pen::Brush,Pen::Eraser] {
            pens=pens.push(outlined_icon_button(pen.icon(),pen.label(),Message::Ink(Action::Tool(pen)),self.ink.pen==pen,TOOL_BTN,TOOL_BTN));
        }
        let mut colors=Row::new().spacing(TOOL_GAP).align_y(iced::alignment::Vertical::Center);
        let accent=pal_accent_rgb();let automatic=self.ink.rgb.is_none();
        let swatch=|rgb:u32,selected:bool,message:Message|{
            button(text("")).width(Length::Fixed(22.)).height(Length::Fixed(22.))
                .style(move|_,_|button::Style{background:Some(Background::Color(hex(rgb))),
                    border:Border{color:if selected {pal_text()}else{pal_border()},width:if selected {2.}else{1.},radius:11.0.into()},..Default::default()})
                .on_press(message)
        };
        colors=colors.push(tip(swatch(accent,automatic,Message::Ink(Action::ColorAccent)),"Акцент темы (по умолчанию)",tooltip::Position::Bottom));
        for (rgb,name) in [(0x202020,"Чёрный"),(0xE53935,"Красный"),(0xF9A825,"Жёлтый"),(0x2E7D32,"Зелёный"),(0x3975B7,"Синий"),(0x5E35B1,"Фиолетовый")] {
            colors=colors.push(tip(swatch(rgb,self.ink.rgb==Some(rgb),Message::Ink(Action::Color(rgb))),name,tooltip::Position::Bottom));
        }
        let hsv=self.ink.color_hsv();
        let wheel=Stack::with_children(vec![
            iced::widget::image(color_wheel_texture(hsv.2))
                .width(Length::Fixed(INK_COLOR_WHEEL_SIZE)).height(Length::Fixed(INK_COLOR_WHEEL_SIZE)).into(),
            Canvas::new(ColorWheel { hsv, ink: true })
                .width(Length::Fixed(INK_COLOR_WHEEL_SIZE)).height(Length::Fixed(INK_COLOR_WHEEL_SIZE)).into(),
        ]);
        let rgb=self.ink.effective_rgb();
        let sample=container(text("")).width(Length::Fixed(22.)).height(Length::Fixed(22.))
            .style(move|_|container::Style{background:Some(Background::Color(hex(rgb))),border:Border{color:pal_border(),width:1.,radius:11.0.into()},..Default::default()});
        let color_details=column![
            row![sample,text_input("#RRGGBB",&self.ink.displayed_color_input()).size(FONT_UI).width(Length::Fixed(82.))
                .on_input(|s|Message::Ink(Action::ColorInput(s))).on_submit(Message::Ink(Action::ColorApply))]
                .spacing(4).align_y(iced::Alignment::Center),
            text_btn("ОК",Message::Ink(Action::ColorApply)),
            text("Яркость").size(FONT_SMALL),
            iced::widget::slider(0.0..=1.0,hsv.2,|v|Message::Ink(Action::Brightness(v))).step(0.01_f32).width(Length::Fill),
        ].spacing(4).width(Length::Fill);
        column![
            pens,
            row![wheel,color_details].spacing(8).align_y(iced::Alignment::Center),
            colors,
            row![text("Толщина").size(FONT_SMALL),iced::widget::slider(1.0..=32.0,self.ink.width,|v|Message::Ink(Action::Width(v))).step(0.5_f32).width(Length::Fill),
                text(format!("{:.1}",self.ink.width)).size(FONT_SMALL)].spacing(8).align_y(iced::alignment::Vertical::Center),
        ].spacing(8).into()
    }

}

/// One separate renderer batch above all text and images. Clip each sheet,
/// and only visit the visible page range; no scan of distant annotations.
pub(super) fn overlay(ink:&State,renderer:&Renderer,bounds:Rectangle,layout:&DocumentLayout,visible:Rectangle)->Vec<(Rectangle,canvas::Geometry)>{
    let(scale,left)=page_geometry(bounds.width,layout.config.page_width);
    let w=layout.config.page_width*scale;
    let h=layout.config.page_height*scale;
    let stride=h+SCREEN_GAP;
    let range=visible_page_range(layout.pages.len(),stride,visible);
    let draft=ink.current_draft();
    if !range.clone().any(|sheet|!ink.strokes(sheet).is_empty() || draft.as_ref().is_some_and(|(p,_)|*p==sheet)){return Vec::new();}
    let mut result=Vec::new();
    for sheet in range {
        if ink.strokes(sheet).is_empty() && !draft.as_ref().is_some_and(|(p,_)|*p==sheet){continue;}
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
        for stroke in ink.strokes(sheet){draw(&mut frame,stroke);}
        if let Some((_,stroke))=draft.as_ref().filter(|(p,_)|*p==sheet){draw(&mut frame,stroke);}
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
            let program=PageCanvas{doc:app.editor.document(),layout:&app.layout,caret:None,selection,image_handles:&app.image_handles,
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
        let(mut reopened,_)=App::new();reopened.open_path(path);reopened.refresh_ink();
        assert_eq!(reopened.ink.strokes(0).len(),1);assert!(reopened.ink.encoded_sheets.is_none());
        send(&mut reopened,Action::EraserToggle);
        assert!(reopened.ink.erasing());
        for (event,pos) in [
            (canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),at_point(0.31,0.19)),
            (canvas::Event::Mouse(mouse::Event::CursorMoved{position:at_point(0.31,0.31)}),at_point(0.31,0.31)),
            (canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),at_point(0.31,0.31))]
        {
            let program=PageCanvas{doc:reopened.editor.document(),layout:&reopened.layout,caret:None,selection:None,image_handles:&reopened.image_handles,
                dragging:false,ctrl:false,hover:None,ink:Some(&reopened.ink)};
            let (status,msg)=canvas::Program::update(&program,&mut state,event,bounds,mouse::Cursor::Available(pos));
            assert_eq!(status,event::Status::Captured);
            let _=reopened.update(msg.expect("eraser event must reach App"));
        }
        let snapshot=|app:&mut App,label:&str| {
            let Some(dir)=std::env::var_os("WW_ERASER_FRAME_DIR") else{return;};
            app.show_pages=true;app.show_world=true;
            let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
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
        assert!(reopened.ink.strokes(0).is_empty());
        reopened.on_key(Key::Character("z".into()),Modifiers::CTRL,None);
        assert_eq!(reopened.ink.strokes(0).len(),1);
        reopened.on_key(Key::Character("y".into()),Modifiers::CTRL,None);
        assert!(reopened.ink.strokes(0).is_empty());
        let raw=reopened.project.as_ref().unwrap().db.get_page_ink_raw(a).unwrap().unwrap();
        assert_eq!(decode(&raw).unwrap(),reopened.ink.layer);
        send(&mut reopened,Action::EraserToggle);assert!(!reopened.ink.mode());
        assert_eq!(reopened.editor.document().to_html(),before);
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
        snapshot(&app,"editor-pencil-inactive-light");
        send(&mut app,Action::PanelToggle);assert!(app.ink.mode()&&!app.ink.panel_visible());
        send(&mut app,Action::PanelToggle);assert!(app.ink.panel_visible());
        snapshot(&app,"editor-pencil-default-light");
        send(&mut app,Action::PanelClose);
        let begin=|app:&mut App,y:f32|send(app,Action::Begin(At{sheet:0,x:0.18,y}));
        let finish=|app:&mut App,y:f32|{send(app,Action::Move(At{sheet:0,x:0.5,y}));send(app,Action::Finish(None));};
        begin(&mut app,0.2);choose(&mut app,Some("#3975b7"));finish(&mut app,0.2);
        assert_eq!(app.ink.strokes(0)[0].rgb,0xc6c6c6);assert_eq!(app.ink.displayed_color_input(),"#3975b7");
        begin(&mut app,0.24);finish(&mut app,0.24);
        let _=app.update(Message::Tool(Tool::SetDark));choose(&mut app,None);
        assert_eq!(app.ink.displayed_color_input(),"#4d5134");
        begin(&mut app,0.28);finish(&mut app,0.28);
        send(&mut app,Action::PanelToggle);snapshot(&app,"editor-pencil-default-dark");send(&mut app,Action::Toggle);
        snapshot(&app,"editor-pencil-inactive-dark");send(&mut app,Action::Toggle);
        send(&mut app,Action::Color(0xE53935));let _=app.update(Message::Tool(Tool::SetLight));choose(&mut app,Some("#aa7733"));
        assert_eq!(app.ink.displayed_color_input(),"#e53935");
        begin(&mut app,0.32);finish(&mut app,0.32);
        send(&mut app,Action::ColorInput("#12ab34".into()));send(&mut app,Action::ColorApply);
        choose(&mut app,None);assert_eq!(app.ink.effective_rgb(),0x12ab34);
        begin(&mut app,0.36);finish(&mut app,0.36);
        send(&mut app,Action::PanelToggle);snapshot(&app,"editor-pencil-explicit-after-theme-accent");
        send(&mut app,Action::Toggle);snapshot(&app,"editor-pencil-inactive-explicit");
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
            send(&mut app,Action::PanelToggle);send(&mut app,Action::PanelToggle);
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
                let program=PageCanvas{doc:restarted.editor.document(),layout:&restarted.layout,caret:None,selection:None,image_handles:&restarted.image_handles,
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
        send(&mut app,Action::PanelToggle);send(&mut app,Action::PanelToggle);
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
        let program=PageCanvas{doc:app.editor.document(),layout:&app.layout,caret:None,selection:None,image_handles:&app.image_handles,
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
            program:PageCanvas{doc:app.editor.document(),layout:&app.layout,caret:None,selection:None,image_handles:&app.image_handles,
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
