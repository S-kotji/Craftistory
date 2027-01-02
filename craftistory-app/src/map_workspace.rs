//! Interactive tools and inspector for the map. All tool/viewport state is transient:
//! opening a map or cancelling a gesture does not change the stored map.
use super::*;
use crate::i18n_catalog::{UiKey,t,f,localized_text};
use iced::advanced::widget::{tree, Tree};
use iced::advanced::{layout, renderer, Clipboard, Layout, Shell, Widget};
use iced::widget::{column, TextInput};

const ICON_MAP_INSPECTOR: &[u8] = include_bytes!("../assets/icons/map-inspector.svg");
const ICON_MAP_FIT: &[u8] = include_bytes!("../assets/icons/map-fit.svg");



// For large projects, shape only the selected object and one visible page.
// A narrow ordered SQL stream reads full authored names (not compact labels)
// and holds at most PAGE_SIZE complete rows. No persistent search cache.
const WORLD_SEARCH_THRESHOLD:usize=128;
#[derive(Debug,Clone)]
pub(super) enum WorldSearchAction { Open,Close,Query(String),Page(usize),Choose(Option<i64>) }
#[derive(Debug,Clone)]
pub(super) struct WorldSearchScope {
    endpoint:MapEndpointScope,generation:u64,filter_revision:u64,total_changes:Option<u64>,locale:crate::i18n::Locale,
}
#[derive(Default)]
pub(super) struct WorldSearchState {
    endpoint:Option<MapEndpointScope>,generation:u64,filter_revision:u64,query:String,page:usize,
}
impl WorldSearchState{
    pub(super) fn close(&mut self){
        self.endpoint=None;self.query.clear();self.page=0;self.generation=self.generation.wrapping_add(1);self.filter_revision=0;
    }
}
use craftistory_core::storage::{WorldSearchRow,WORLD_SEARCH_PAGE_SIZE};
fn world_search_compact(row:&WorldSearchRow)->String{
    let style=MapPickerStyle::new(board_cards::contains_cjk(&row.category)||board_cards::contains_cjk(&row.name));
    let o=WorldObject{id:row.id,name:row.name.clone(),..Default::default()};
    App::map_world_object_compact_label(Some(&row.category),&o,style)
}
fn world_search_full(row:&WorldSearchRow)->String{format!("{} / {} [#{}]",row.category,row.name,row.id)}
fn world_search_same_context(a:&MapEndpointScope,b:&MapEndpointScope)->bool{
    a.project_epoch==b.project_epoch&&a.workspace==b.workspace&&a.route_id==b.route_id&&a.context_revision==b.context_revision
}
impl App{
    pub(super) fn map_world_search_large(&self)->Result<bool,()>{
        let db=&self.project.as_ref().ok_or(())?.db;
        db.world_search_large(WORLD_SEARCH_THRESHOLD).map_err(|_|())
    }
    fn map_world_search_row(&self,id:i64)->Result<Option<WorldSearchRow>,()>{
        self.project.as_ref().ok_or(())?.db.world_search_row(id).map_err(|_|())
    }
    pub(super) fn map_world_search_caption(&self,id:Option<i64>)->String{
        match id{
            None=>t(UiKey::MapUnlinked).into(),
            Some(id)=>match self.map_world_search_row(id){
                Ok(Some(row))=>world_search_compact(&row),
                _=>format!("{} [#{}]",t(UiKey::MapObjectNotFound),id),
            }
        }
    }
    fn map_world_search_scope(&self)->WorldSearchScope{
        WorldSearchScope{endpoint:self.map_endpoint_scope(),generation:self.map_world_search.generation,
            filter_revision:self.map_world_search.filter_revision,total_changes:self.project.as_ref().map(|p|p.db.connection().total_changes()),locale:self.settings.language}
    }
    pub(super) fn map_world_search_open(&self)->bool{
        self.map_view && self.map_world_search_large().unwrap_or(true) && self.map_world_search.endpoint.as_ref().is_some_and(|opened|world_search_same_context(opened,&self.map_endpoint_scope()))
    }
    fn map_world_search_scope_current(&self,scope:&WorldSearchScope,filter:bool)->bool{
        let now=self.map_world_search_scope();
        scope.endpoint==now.endpoint&&scope.endpoint.data_version.is_some()
            &&scope.total_changes.is_some()&&scope.total_changes==now.total_changes
            &&scope.generation==now.generation&&scope.locale==now.locale&&(!filter||scope.filter_revision==now.filter_revision)
            &&self.map_view && self.map_connection_selected.is_some()
    }
    pub(super) fn map_world_search_action(&mut self,scope:WorldSearchScope,action:WorldSearchAction){
        // Close is always non-mutating and remains available after DB change.
        if matches!(action,WorldSearchAction::Close){
            if self.map_world_search_open() && scope.generation==self.map_world_search.generation
                &&world_search_same_context(&scope.endpoint,&self.map_endpoint_scope()){self.map_world_search.close();}
            return;
        }
        let filter=!matches!(action,WorldSearchAction::Query(_));
        if !self.map_world_search_scope_current(&scope,filter)||!self.map_world_search_large().unwrap_or(true){
            self.set_notice_label(NoticeKind::General,UiKey::MapWorldSearchStale);return;
        }
        if matches!(action,WorldSearchAction::Open){
            if !self.map_endpoint_context_current(&scope.endpoint){return;}
            self.map_world_search.close();
            self.map_world_search.endpoint=Some(scope.endpoint);
            return;
        }
        if !self.map_world_search_open(){return;}
        match action{
            WorldSearchAction::Query(query)=>{
                if query!=self.map_world_search.query{
                    self.map_world_search.query=query;self.map_world_search.page=0;
                    self.map_world_search.filter_revision=self.map_world_search.filter_revision.wrapping_add(1);
                }
            }
            WorldSearchAction::Page(page)=>{
                self.map_world_search.page=page;
                self.map_world_search.filter_revision=self.map_world_search.filter_revision.wrapping_add(1);
            }
            WorldSearchAction::Choose(id)=>{
                if !self.map_endpoint_context_current(&scope.endpoint){return;}
                let Some(project)=&self.project else{return;};
                if let Some(id)=id{
                    let Ok(page)=project.db.world_search_page(&self.map_world_search.query,self.map_world_search.page) else{
                        self.set_notice_label(NoticeKind::General,UiKey::MapWorldSearchFailed);return;
                    };
                    if !page.rows.iter().any(|r|r.id==id)||!self.map_world_search_scope_current(&scope,true){
                        self.set_notice_label(NoticeKind::General,UiKey::MapWorldSearchStale);return;
                    }
                }
                self.set_map_connection_world_object(id);
                let actual=self.map_connection_selected.as_deref().and_then(|r|self.map.connection(r)).and_then(|r|r.get("world_object_id")).and_then(Value::as_i64);
                if actual==id&&self.map_studio.save_error.is_none(){self.map_world_search.close();}
            }
            _=>{}
        }
    }
    fn map_world_search_tip<'a>(&self,child:Element<'a,Message>,full:String)->Element<'a,Message>{
        let boxed=||container(localized_text(full.clone()).size(FONT_SMALL).wrapping(iced::widget::text::Wrapping::WordOrGlyph)).max_width(360.).padding(7).style(popup_box_style);
        let body=Stack::new().push(boxed()).push(boxed());
        overlay_guard::Guard::tooltip(tooltip(child,body,if self.guide_docks_left(){tooltip::Position::Right}else{tooltip::Position::Left}).gap(4)).into()
    }
    fn map_world_search_view(&self,selected:Option<i64>)->Element<'_,Message>{
        let scope=self.map_world_search_scope();
        let event=|action|Message::MapWorldSearch{scope:scope.clone(),action};
        let selected_row=selected.map(|id|self.map_world_search_row(id));
        let selected_label=match &selected_row{
            None=>t(UiKey::MapUnlinked).to_owned(),
            Some(Ok(Some(row)))=>world_search_compact(&row),
            _=>format!("{} [#{}]",t(UiKey::MapObjectNotFound),selected.unwrap()),
        };
        let label=container(localized_text(selected_label).size(FONT_SMALL).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true);
        let selected_child:Element<'_,Message>=match selected_row{
            Some(Ok(Some(row)))=>self.map_world_search_tip(label.into(),world_search_full(&row)),
            _=>label.into(),
        };
        let mut body=column![selected_child].spacing(3);
        if !self.map_world_search_open(){
            body=body.push(map_button(t(UiKey::MapWorldSearchOpen),event(WorldSearchAction::Open)).width(Length::Fill));
            if self.map_world_search_large().is_err(){body=body.push(hint(t(UiKey::MapWorldSearchFailed)));}
            return body.into();
        }
        let input_scope=scope.clone();
        body=body.push(world_form::local_clipboard_field_with_escape(text_input(t(UiKey::MapWorldSearchHint),&self.map_world_search.query)
            .font(world_form::form_font()).size(FONT_SMALL).padding(5).style(input_style)
            .on_input(move |query|Message::MapWorldSearch{scope:input_scope.clone(),action:WorldSearchAction::Query(query)}).into(),event(WorldSearchAction::Close)));
        let mut actions=Row::new().spacing(3).push(map_button(t(UiKey::MapCancel),event(WorldSearchAction::Close)));
        if selected.is_some(){actions=actions.push(map_button(t(UiKey::MapWorldSearchUnlink),event(WorldSearchAction::Choose(None))));}
        body=body.push(actions.wrap());
        let mut page= self.project.as_ref().ok_or(()).and_then(|p|p.db.world_search_page(&self.map_world_search.query,self.map_world_search.page).map_err(|_|()));
        if !self.map_world_search_scope_current(&scope,true){page=Err(());}
        if let Ok(page)=page{
            if page.total==0{body=body.push(hint(t(UiKey::MapWorldSearchNoResults)));}
            else{
                let first=page.page*WORLD_SEARCH_PAGE_SIZE+1;let last=first+page.rows.len()-1;
                body=body.push(hint(f(UiKey::MapWorldSearchPage,&[("first",&first.to_string()),("last",&last.to_string()),("total",&page.total.to_string())])));
                let mut nav=Row::new().spacing(3);
                if page.page>0{nav=nav.push(map_button(t(UiKey::MapWorldSearchPrevious),event(WorldSearchAction::Page(page.page-1))));}
                if last<page.total{nav=nav.push(map_button(t(UiKey::MapWorldSearchNext),event(WorldSearchAction::Page(page.page+1))));}
                body=body.push(nav.wrap());
                for row in page.rows{
                    let is_selected=selected==Some(row.id);
                    let button=button(localized_text(world_search_compact(&row)).size(FONT_SMALL).wrapping(iced::widget::text::Wrapping::None))
                        .width(Length::Fill).height(TOOL_BTN).padding([4,6]).style(ui_btn_style(is_selected))
                        .on_press(event(WorldSearchAction::Choose(Some(row.id))));
                    body=body.push(self.map_world_search_tip(button.into(),world_search_full(&row)));
                }

            }
        }else{body=body.push(hint(t(UiKey::MapWorldSearchFailed)));}
        body.into()
    }
}

// Background must be drawn as a separate widget layer, not a second geometry in
// one Canvas: iced_wgpu batches the meshes of a layer before all its images.
struct MapBackground<'a> {
    zoom: f32,
    offset: (f32, f32),
    image: Option<(&'a ImageHandle, (u32, u32))>,
}

impl canvas::Program<Message> for MapBackground<'_> {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<canvas::Geometry> {
        let mut frame = clipped_frame(renderer, bounds);
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), if is_dark() { Color::from_rgb8(0x20,0x24,0x2A) } else { Color::from_rgb8(0xF8,0xF8,0xF8) });
        frame.translate(iced::Vector::new(self.offset.0, self.offset.1));
        let step = 40. * self.zoom.max(0.5);
        let color = if is_dark() { Color::from_rgb8(0x30,0x36,0x3E) } else { Color::from_rgb8(0xEA,0xEA,0xEA) };
        let (x0,y0) = (-self.offset.0,-self.offset.1);
        let mut x = graph_grid_origin(self.offset.0,step);
        while x < x0 + bounds.width { frame.fill_rectangle(Point::new(x,y0),Size::new(1.,bounds.height),color); x += step; }
        let mut y = graph_grid_origin(self.offset.1,step);
        while y < y0 + bounds.height { frame.fill_rectangle(Point::new(x0,y),Size::new(bounds.width,1.),color); y += step; }
        if let Some((handle,(width,height))) = self.image {
            let scale = (2400. / width.max(1) as f32).min(1600. / height.max(1) as f32).min(1.) * self.zoom;
            let size = Size::new(width as f32 * scale,height as f32 * scale);
            frame.draw_image(Rectangle::new(Point::ORIGIN,size),canvas::Image::new(handle.clone()).filter_method(iced::widget::image::FilterMethod::Linear));
        }
        vec![frame.into_geometry()]
    }
}

pub(super) struct RoutePath<'a> {
    pub data: &'a Value,
    pub points: Vec<Point>,
}

impl RoutePath<'_> {
    pub fn midpoint(&self) -> Point {
        if self.points.len() == 2 {
            Point::new((self.points[0].x + self.points[1].x) * 0.5, (self.points[0].y + self.points[1].y) * 0.5)
        } else {
            self.points[self.points.len() / 2]
        }
    }
}

fn route_endpoints(route: &Value) -> Option<(&str,&str)> {
    Some((route.get("source_id")?.as_str()?, route.get("target_id")?.as_str()?))
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
enum RouteProblem { MissingId, BothMarkers, FirstMarker, SecondMarker }
impl RouteProblem {
    fn label(self)->&'static str{t(match self{
        Self::MissingId=>UiKey::MapProblemId,Self::BothMarkers=>UiKey::MapProblemBothMarkers,
        Self::FirstMarker=>UiKey::MapProblemFirstMarker,Self::SecondMarker=>UiKey::MapProblemSecondMarker,
    })}
}
fn route_problem(route: &Value, ids: &HashSet<&str>) -> Option<RouteProblem> {
    if !route.get("id").and_then(Value::as_str).is_some_and(|id|!id.is_empty()) {
        return Some(RouteProblem::MissingId);
    }
    let source = route.get("source_id").and_then(Value::as_str).is_some_and(|id|ids.contains(id));
    let target = route.get("target_id").and_then(Value::as_str).is_some_and(|id|ids.contains(id));
    match (source,target) {
        (false,false) => Some(RouteProblem::BothMarkers),
        (false,true) => Some(RouteProblem::FirstMarker),
        (true,false) => Some(RouteProblem::SecondMarker),
        (true,true) => None,
    }
}

/// Conservatively enclose all points in their unpanned screen coordinates.
/// Invalid geometry must fall back to the original drawing/hit test.
pub(super) fn map_point_bounds(points: &[Point]) -> Option<Rectangle> {
    let first = *points.first()?;
    if points.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) { return None; }
    let (xmin,xmax,ymin,ymax)=points.iter().fold((first.x,first.x,first.y,first.y),|(xmin,xmax,ymin,ymax),p|
        (xmin.min(p.x),xmax.max(p.x),ymin.min(p.y),ymax.max(p.y)));
    let (width,height)=(xmax-xmin,ymax-ymin);
    (width.is_finite() && height.is_finite()).then(||Rectangle::new(Point::new(xmin,ymin),Size::new(width,height)))
}

fn map_roundoff(bounds: &Rectangle) -> f32 {
    [bounds.x,bounds.y,bounds.x+bounds.width,bounds.y+bounds.height]
        .into_iter().map(f32::abs).fold(0.01,f32::max)*f32::EPSILON*8.+0.01
}

/// Miter joins may extend beyond the half stroke. Keep the whole stroke,
/// including its joins and AA, whenever the conservative hull touches the clip.
pub(super) fn map_shape_visible(hull: Option<Rectangle>, visible: &Rectangle, stroke: f32) -> bool {
    if !stroke.is_finite() { return true; }
    hull.is_none_or(|h|h.expand(stroke*4.+2.+map_roundoff(&h)).intersects(visible))
}

/// Canonical route lane with the exact existing points, sampled only when
/// drawing or hit-testing may need them. Labels use the same midpoint sample.
pub(super) struct RouteGeometry<'a> {
    pub data: &'a Value,
    a: Point,
    b: Point,
    controls: Option<(Point,Point)>,
    pub hull: Option<Rectangle>,
}

impl<'a> RouteGeometry<'a> {
    fn new(data: &'a Value,a:Point,b:Point,mut lane:f32)->Self {
        let (dx,dy)=(b.x-a.x,b.y-a.y);
        let distance=dx.hypot(dy);
        let controls=if lane==0. && distance>=25. { None } else {
            if distance<25. {lane+=if lane<0.{-24.}else{24.};}
            let (tx,ty)=if distance>0.001 {(dx/distance,dy/distance)}else{(1.,0.)};
            let arm=(distance/3.).max(17.);
            let bend=lane*(4./3.);
            let c1=Point::new(a.x+tx*arm-ty*bend,a.y+ty*arm+tx*bend);
            let c2=Point::new(b.x-tx*arm-ty*bend,b.y-ty*arm+tx*bend);
            Some((c1,c2))
        };
        let hull=match controls { Some((c1,c2))=>map_point_bounds(&[a,c1,c2,b]), None=>map_point_bounds(&[a,b]) };
        Self{data,a,b,controls,hull}
    }
    fn sample(&self,i:usize)->Point {
        let Some((c1,c2))=self.controls else {return if i==0{self.a}else{self.b};};
        let t=i as f32/20.; let u=1.-t;
        let (a0,a1,a2,a3)=(u*u*u,3.*u*u*t,3.*u*t*t,t*t*t);
        Point::new(a0*self.a.x+a1*c1.x+a2*c2.x+a3*self.b.x,a0*self.a.y+a1*c1.y+a2*c2.y+a3*self.b.y)
    }
    pub(super) fn points(&self)->Vec<Point> {
        if self.controls.is_none(){vec![self.a,self.b]}else{(0..=20).map(|i|self.sample(i)).collect()}
    }
    pub(super) fn midpoint(&self)->Point {
        if self.controls.is_none(){Point::new((self.a.x+self.b.x)*0.5,(self.a.y+self.b.y)*0.5)}
        else{self.sample(10)}
    }
    fn distance(&self,at:Point)->f32 {
        if self.hull.is_some_and(|h|!h.expand(8.+map_roundoff(&h)).contains(at)){return f32::INFINITY;}
        let last=if self.controls.is_none(){1}else{20};
        let mut previous=self.sample(0);
        let mut best=f32::INFINITY;
        for i in 1..=last {let next=self.sample(i);best=best.min(point_segment_distance(at,previous,next));previous=next;}
        best
    }
}

/// Keep old route records intact. Lay out both A→B and B→A on separate screen-space
/// lanes from one canonical pair so a reversed route cannot pick the same curve.
pub(super) fn route_geometries(map: &MapData, zoom: f32) -> Vec<RouteGeometry<'_>> {
    let markers: HashMap<_,_> = map.markers.iter().map(|m|(m.id.as_str(),m)).collect();
    let mut groups: HashMap<(&str,&str),Vec<usize>> = HashMap::new();
    let mut ready = Vec::new();
    for route in &map.connections {
        if !route.get("id").and_then(Value::as_str).is_some_and(|id|!id.is_empty()) { continue; }
        let Some((source,target)) = route_endpoints(route) else { continue; };
        let key = if source <= target {(source,target)} else {(target,source)};
        let (Some(a),Some(b)) = (markers.get(key.0),markers.get(key.1)) else { continue; };
        groups.entry(key).or_default().push(ready.len());
        ready.push((route, Point::new(a.x as f32 * zoom,a.y as f32 * zoom), Point::new(b.x as f32 * zoom,b.y as f32 * zoom)));
    }
    let mut lanes = vec![0.;ready.len()];
    for group in groups.values() {
        let center = (group.len() - 1) as f32 * 0.5;
        for (i,&j) in group.iter().enumerate() { lanes[j] = (i as f32 - center) * 24.; }
    }
    ready.into_iter().zip(lanes).map(|((data,a,b),lane)|RouteGeometry::new(data,a,b,lane)).collect()
}

pub(super) fn nearest_route_geometry<'a>(routes:&[RouteGeometry<'a>],at:Point)->Option<&'a Value> {
    routes.iter().rev().map(|r|(r.distance(at),r.data)).filter(|(distance,_)|*distance<=8.)
        .min_by(|(a,_),(b,_)|a.total_cmp(b)).map(|(_,data)|data)
}

/// Reference materialization retained for existing geometry tests and the pixel oracle.
pub(super) fn route_paths(map:&MapData,zoom:f32)->Vec<RoutePath<'_>> {
    route_geometries(map,zoom).into_iter().map(|g|RoutePath{data:g.data,points:g.points()}).collect()
}

#[cfg(test)]
fn route_curve(a: Point, b: Point, mut lane: f32) -> Vec<Point> {
    let (dx,dy) = (b.x-a.x,b.y-a.y);
    let distance = dx.hypot(dy);
    if lane == 0. && distance >= 25. { return vec![a,b]; }
    if distance < 25. { lane += if lane < 0. {-24.} else {24.}; }
    let (tx,ty) = if distance > 0.001 {(dx/distance,dy/distance)} else {(1.,0.)};
    let arm = (distance/3.).max(17.);
    let bend = lane * (4./3.);
    let c1 = Point::new(a.x + tx*arm - ty*bend, a.y + ty*arm + tx*bend);
    let c2 = Point::new(b.x - tx*arm - ty*bend, b.y - ty*arm + tx*bend);
    (0..=20).map(|i| {
        let t=i as f32/20.; let u=1.-t;
        let (a0,a1,a2,a3)=(u*u*u,3.*u*u*t,3.*u*t*t,t*t*t);
        Point::new(a0*a.x+a1*c1.x+a2*c2.x+a3*b.x,a0*a.y+a1*c1.y+a2*c2.y+a3*b.y)
    }).collect()
}

pub(super) fn nearest_route<'a>(paths: &[RoutePath<'a>], at: Point) -> Option<&'a Value> {
    paths.iter().rev().filter(|r| r.data.get("id").and_then(Value::as_str).is_some_and(|id|!id.is_empty()))
        .map(|r| {
            let distance = r.points.windows(2).map(|p|point_segment_distance(at,p[0],p[1])).fold(f32::INFINITY,f32::min);
            (distance,r.data)
        }).filter(|(distance,_)|*distance<=8.)
        .min_by(|(a,_),(b,_)|a.total_cmp(b)).map(|(_,data)|data)
}

/// Exact dynamic occupancy of all route captions, including offscreen ones.
/// The grid only supplies intersection candidates. Both modes use the same
/// original strict rectangle predicate, and callers insert in route order.
pub(super) struct RouteLabelOccupancy {
    rects:Vec<Rectangle>,
    indexed:bool,
    cells:HashMap<(i64,i64),Vec<usize>>,
    overflow:Vec<usize>,
}
impl RouteLabelOccupancy {
    const CELL:f32=128.;
    const MAX_CELLS:i128=64;
    fn grid_cells(rect:Rectangle)->Option<(i64,i64,i64,i64)> {
        if ![rect.x,rect.y,rect.width,rect.height,rect.x+rect.width,rect.y+rect.height].iter().all(|v|v.is_finite())
            || rect.width<0. || rect.height<0. {return None;}
        let cell=|v:f32|(v/Self::CELL).floor() as i64;
        let (x0,x1,y0,y1)=(cell(rect.x),cell(rect.x+rect.width),cell(rect.y),cell(rect.y+rect.height));
        let nx=i128::from(x1)-i128::from(x0)+1;
        let ny=i128::from(y1)-i128::from(y0)+1;
        if nx<=0||ny<=0||nx>Self::MAX_CELLS||ny>Self::MAX_CELLS||nx*ny>Self::MAX_CELLS{return None;}
        Some((x0,x1,y0,y1))
    }
    pub(super) fn new(indexed:bool)->Self{Self{rects:Vec::new(),indexed,cells:HashMap::new(),overflow:Vec::new()}}
    pub(super) fn intersects(&self,candidate:Rectangle)->bool {
        let hit=|i:usize|candidate.intersection(&self.rects[i]).is_some();
        if !self.indexed{return self.rects.iter().any(|other|candidate.intersection(other).is_some());}
        let Some((x0,x1,y0,y1))=Self::grid_cells(candidate)else{return self.rects.iter().any(|other|candidate.intersection(other).is_some());};
        if self.overflow.iter().copied().any(hit){return true;}
        for x in x0..=x1{for y in y0..=y1{
            if self.cells.get(&(x,y)).is_some_and(|ids|ids.iter().copied().any(hit)){return true;}
        }}
        false
    }
    pub(super) fn push(&mut self,rect:Rectangle){
        let index=self.rects.len();self.rects.push(rect);
        if !self.indexed{return;}
        if let Some((x0,x1,y0,y1))=Self::grid_cells(rect){
            for x in x0..=x1{for y in y0..=y1{self.cells.entry((x,y)).or_default().push(index);}}
        }else{self.overflow.push(index);}
    }
}


#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(super) struct MapInkScope {
    epoch:u64,file:Option<i64>,creating:bool,context:u64,generation:u64,
    drawing:bool,erasing:bool,palette:Option<u64>,
}

pub(super) fn next_map_ink_gesture()->u64{
    static NEXT:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1,std::sync::atomic::Ordering::Relaxed)
}

/// A transient map notice retains the exact legacy Russian value for scoped
/// recovery checks while rendering its typed details in the current locale.
#[derive(Clone,Debug)]
pub(super) struct MapError {
    canonical:String,
    pub(super) arg:i18n_notice::Arg,
}
impl MapError {
    pub(super) fn new(arg:i18n_notice::Arg)->Self{
        Self{canonical:arg.render(i18n::Locale::Ru),arg}
    }
    pub(super) fn label(key:UiKey)->Self{Self::new(i18n_notice::Arg::catalog(key,vec![]))}
    fn render(&self)->String{self.arg.render(i18n_catalog::current_locale())}
}
impl PartialEq for MapError{
    fn eq(&self,other:&Self)->bool{self.canonical==other.canonical}
}
impl Eq for MapError{}
impl std::ops::Deref for MapError{
    type Target=str;
    fn deref(&self)->&str{&self.canonical}
}

#[derive(Default, Debug)]
pub(super) struct MapStudio {
    pub read_error: Option<MapError>,
    pub save_error: Option<MapError>,
    pub needs_file: bool,
    pub placing: bool,
    pub renaming: Option<String>,
    rename_error: Option<MapError>,
    pub folded: bool,
    pub details: bool,
    pub viewport: std::cell::Cell<Option<Size>>,
    pub confirm: Option<MapRemoval>,
    pub removal_guard: Option<MapRemovalGuard>,
    pub context_revision:u64,
    pub route_name_revision:u64,
    pub route_color_revision:u64,
    pub marker_color_revision:u64,
    next_removal:u64,
    pub selected_brush_color: Option<String>,
    pub stroke_color: Option<String>,
    pub brush_width: Option<f32>,
    pub stroke_width: Option<f32>,
    pub erasing: bool,
    pub eraser_preview: Option<map_ink::EraserPreview>,
    pub ink_history: map_ink::History,
    /// Identity of a successful, coherent load (or first materialization).
    /// No map record or undo snapshot is duplicated here.
    pub loaded_workspace: Option<(u64,MapWorkspaceTarget,i64)>,
    /// Exact persisted raw workspace bound to the loaded project/file. None
    /// inside the tuple means the setting has not yet been created.
    pub save_snapshot: Option<(u64,MapWorkspaceTarget,Option<String>)>,
    pub brush_palette_open: bool,
    pub brush_hsv: Option<(f32,f32,f32)>,
    pub(super) ink_scope_generation:u64,
    pub(super) native_ink_gesture:Option<u64>,
    pub(super) last_native_ink_gesture:u64,
}
impl MapStudio {
    pub(super) fn bump_ink_scope(&mut self){
        self.ink_scope_generation=self.ink_scope_generation.wrapping_add(1);
        self.native_ink_gesture=None;
    }
    pub(super) fn brush_color(&self)->std::borrow::Cow<'_,str> {
        // A selected custom color remains independent of the UI accent.
        self.selected_brush_color.as_deref().map(std::borrow::Cow::Borrowed)
            .unwrap_or_else(||std::borrow::Cow::Owned(format!("#{:06x}",pal_accent_rgb())))
    }
    pub(super) fn stroke_color(&self)->&str {
        self.stroke_color.as_deref().unwrap_or(craftistory_core::map_model::DRAWING_COLOR)
    }
    pub(super) fn brush_width(&self)->f32{self.brush_width.unwrap_or(craftistory_core::map_model::DRAWING_WIDTH as f32)}
    pub(super) fn stroke_width(&self)->f32{self.stroke_width.unwrap_or(craftistory_core::map_model::DRAWING_WIDTH as f32)}
}

#[derive(Clone, Debug)]
pub(super) enum MapRemoval {
    Markers(Vec<String>),
    Route(String),
    Background,
    Drawings,
    PendingStroke,
}

/// A button is bound to the workspace and context that made it visible.
#[derive(Clone,Debug,PartialEq,Eq)]
pub(super) struct MapContextToken {epoch:u64,target:Option<MapWorkspaceTarget>,revision:u64}
#[derive(Debug)]
pub(super) struct MapRemovalGuard {pub request:u64,context:MapContextToken,scope:u64,raw:Option<u64>}

fn fingerprint<T:std::hash::Hash>(value:&T)->u64 {
    use std::hash::Hasher;let mut h=std::collections::hash_map::DefaultHasher::new();value.hash(&mut h);h.finish()
}

fn route_touches(route:&Value,ids:&HashSet<&str>)->bool {
    route.get("source_id").and_then(Value::as_str).is_some_and(|id|ids.contains(id))||route.get("target_id").and_then(Value::as_str).is_some_and(|id|ids.contains(id))
}

/// Preserve extension keys on the saved map and its markers (routes/brush strokes stay raw JSON).
/// Never resurrect a deliberately removed marker or old coordinate fields from a known key.
#[cfg(test)]
pub(super) fn keep_legacy_fields(mut current: Value, previous: Option<&Value>) -> Value {
    let Some((new, old)) = current.as_object_mut().zip(previous.and_then(Value::as_object)) else { return current; };
    let old_markers: HashMap<_,_> = old.get("markers").and_then(Value::as_array).into_iter().flatten()
        .filter_map(|m| Some((m.get("id")?.as_str()?,m.as_object()?))).collect();
    if let Some(markers) = new.get_mut("markers").and_then(Value::as_array_mut) {
        for marker in markers {
            let Some(fields) = marker.as_object_mut() else { continue; };
            let Some(old_fields) = fields.get("id").and_then(Value::as_str).and_then(|id|old_markers.get(id)) else { continue; };
            for (key,value) in *old_fields { if !fields.contains_key(key) { fields.insert(key.clone(),value.clone()); } }
        }
    }
    for (key,value) in old { if !new.contains_key(key) { new.insert(key.clone(),value.clone()); } }
    current
}

pub(super) fn readable(raw: Option<&Value>) -> bool {
    craftistory_core::map_model::workspace_readable(raw)
}

fn map_button<'a>(label: impl ToString, message: Message) -> button::Button<'a, Message> {
    button(localized_text(label.to_string()).size(FONT_UI)).height(TOOL_BTN).padding([4,8]).style(ui_btn_style(false)).on_press(message)
}

fn chip<'a>(label: impl ToString, message: Message, active: bool) -> button::Button<'a, Message> {
    map_button(label, message).style(ui_btn_style(active))
}

fn hint<'a>(label: impl ToString) -> iced::widget::Text<'a> {
    localized_text(label.to_string()).size(FONT_SMALL).color(pal_muted())
}

/// Accept a click away without intercepting the target's action.
struct MarkerNameField<'a> {
    input: TextInput<'a, Message>,
    id: String,
}

impl Widget<Message, Theme, Renderer> for MarkerNameField<'_> {
    fn size(&self) -> Size<Length> { Widget::size(&self.input) }
    fn tag(&self) -> tree::Tag { self.input.tag() }
    fn state(&self) -> tree::State { self.input.state() }
    fn diff(&self, tree: &mut Tree) { self.input.diff(tree); }
    fn layout(&self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        Widget::layout(&self.input, tree, renderer, limits)
    }
    fn operate(&self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn iced::advanced::widget::Operation) {
        self.input.operate(tree, layout, renderer, op);
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style,
            layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        Widget::draw(&self.input, tree, renderer, theme, style, layout, cursor, viewport);
    }
    fn on_event(&mut self, tree: &mut Tree, event: Event, layout: Layout<'_>, cursor: mouse::Cursor,
                renderer: &Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, Message>,
                viewport: &Rectangle) -> event::Status {
        if matches!(&event, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left | mouse::Button::Right))
            | Event::Touch(iced::touch::Event::FingerPressed { .. }))
        {
            if !cursor.is_over(layout.bounds()) {
                shell.publish(Message::MapFinishRename { id: self.id.clone(), blur: true });
            } else if matches!(&event, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))) {
                return event::Status::Captured;
            }
        }
        if matches!(&event, Event::Window(iced::window::Event::Unfocused)) {
            shell.publish(Message::MapFinishRename { id: self.id.clone(), blur: true });
        }
        self.input.on_event(tree, event, layout, cursor, renderer, clipboard, shell, viewport)
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor,
                         viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.input.mouse_interaction(tree, layout, cursor, viewport, renderer)
    }
}

fn name_input_id(id: &str) -> text_input::Id {
    text_input::Id::new(format!("map-marker-name-{id}"))
}

fn marker_name_bounds(anchor: Point, canvas: Size) -> Rectangle {
    let edge = 5.0_f32.min(canvas.width.min(canvas.height) * 0.25);
    let width = 204.0_f32.min((canvas.width - 2. * edge).max(0.));
    let height = 34.0_f32.min((canvas.height - 2. * edge).max(0.));
    let above = anchor.y - height - 19.;
    let y = if above >= edge { above } else { anchor.y + 19. };
    Rectangle::new(
        Point::new(
            (anchor.x - width * 0.5).clamp(edge, (canvas.width - width - edge).max(edge)),
            y.clamp(edge, (canvas.height - height - edge).max(edge)),
        ),
        Size::new(width, height),
    )
}

pub(super) fn leaves_name_edit(message: &Message) -> bool {
    matches!(message,
        Message::MapAddMarkerAt { .. } | Message::MapContextAt { .. } | Message::MapBeginRename(_) |
        Message::MapPress { .. } | Message::MapClusterPress { .. } | Message::MarkerPick { .. } |
        Message::MapContextSelect(_) | Message::MapContextSelectConnection(_) |
        Message::MapContextStartLink(_) | Message::MapContextSelectAndImage(_) |
        Message::MapContextSelectAndClearImage(_) | Message::MapContextSetKind { .. } |
        Message::MapRemovalPropose{..} | Message::MapOpenWorldObject(_) |
        Message::MarkerBrowserToggle | Message::MapReload | Message::MapRemovalAccept(_) | Message::MapBrushPalette | Message::MapEraserToggle | Message::MapAdjacentTool(_) |
        Message::Tool(Tool::MapView | Tool::MapSelect | Tool::AddMarker | Tool::MapLink | Tool::MapDraw |
            Tool::CloseProject | Tool::Open | Tool::New | Tool::Quit) |
        Message::TreeAction(_) | Message::WindowCloseRequested(_) |
        Message::Tab(_) | Message::SelectTab(_) | Message::CloseTab(_) | Message::TreeSelect(_) |
        Message::CtxOpen(CtxMenu::MapMarker(_) | CtxMenu::MapEmpty { .. } | CtxMenu::MapConnection(_) | CtxMenu::MapCluster(_))
    )
}

/// The existing marker-name blur paths also leave the selected route. Do
/// not let a failed draft disappear behind another panel or map.
pub(super) fn leaves_route_name_edit(message: &Message) -> bool {
    // A removal request has its own target token; validate it before
    // touching an unrelated pending title. propose_map_removal guards it.
    if matches!(message, Message::MapRemovalPropose{..} | Message::MapRemovalAccept(_)) { return false; }
    leaves_name_edit(message) || matches!(message,
        Message::MapFoldInspector | Message::MapConnectionDelete |
        Message::MapContextUnlinkWorldObject(_) |
        Message::Tool(Tool::Graph | Tool::Editor | Tool::DeleteMarker)
    )
}

impl App {
    pub(super) fn begin_marker_rename(&mut self, id: String) -> Task<Message> {
        if self.map_studio.read_error.is_some() { return Task::none(); }
        let Some(marker) = self.map.marker(&id) else { return Task::none(); };
        self.map_rename_text = marker.title.clone();
        self.map_studio.renaming = Some(id.clone());
        self.map_studio.rename_error = None;
        let size = self.map_viewport_size();
        let screen = Point::new(
            marker.x as f32 * self.map_zoom + self.map_offset.0,
            marker.y as f32 * self.map_zoom + self.map_offset.1,
        );
        if screen.x < 0. || screen.x > size.width || screen.y < 0. || screen.y > size.height {
            self.recenter_selected_map_marker();
        }
        text_input::focus(name_input_id(&id)).chain(text_input::select_all(name_input_id(&id)))
    }

    pub(super) fn update_marker_name(&mut self, id: &str, value: String) {
        if self.map_studio.renaming.as_deref() == Some(id) {
            self.map_rename_text = value;
            self.map_studio.rename_error = None;
        }
    }

    fn marker_name_preview(&self) -> Option<(&str, &str)> {
        let id = self.map_studio.renaming.as_deref()?;
        let draft = self.map_rename_text.trim();
        (!draft.is_empty()).then_some((id, draft))
    }

    pub(super) fn cancel_marker_rename(&mut self) {
        if self.map_studio.renaming.take().is_some() {
            self.map_rename_text.clear();
            self.map_studio.rename_error = None;
            let key=if self.map_studio.save_error.is_some()&&!self.map_reselect_is_current(){UiKey::MapRenameDraftDiscarded}else{UiKey::MapRenameUnchanged};
            self.set_notice_label(i18n_notice::Kind::General,key);
        }
    }

    pub(super) fn finish_marker_rename(&mut self, blur: bool) -> bool {
        let Some(id) = self.map_studio.renaming.clone() else { return true; };
        if self.map_studio.read_error.is_some() || (blur && self.map_studio.rename_error.is_some()) {
            return false;
        }
        let Some(old_title) = self.map.marker(&id).map(|marker| marker.title.clone()) else {
            self.cancel_marker_rename();
            return true;
        };
        let title = self.map_rename_text.trim();
        if title.is_empty() {
            if blur { self.cancel_marker_rename(); return true; }
            self.set_notice_label(i18n_notice::Kind::General,UiKey::MapRenameEmpty);
            return false;
        }
        if title != old_title {
            self.map.rename_marker(&id, title);
            let earlier_save_error = self.map_studio.save_error.clone();
            if !self.save_map() {
                let error = self.map_studio.save_error.take().unwrap_or_else(|| MapError::new(self.current_notice_arg()));
                if let Some(marker) = self.map.markers.iter_mut().find(|marker| marker.id == id) {
                    marker.title = old_title;
                }
                // Keep the existing reload affordance for a stale loaded
                // map even after Escape clears the inline rename error.
                // A local retryable failure keeps its previous notice only.
                self.map_studio.save_error = if !self.map_reselect_is_current(){Some(error.clone())}else{earlier_save_error};
                self.map_studio.rename_error = Some(MapError::new(i18n_notice::Arg::catalog(UiKey::MapRenameFailed,vec![("error",error.arg)])));
                return false;
            }
            self.set_notice_label(i18n_notice::Kind::General,UiKey::MapRenameSaved);
        }
        self.map_studio.renaming = None;
        self.map_studio.rename_error = None;
        self.map_rename_text.clear();
        true
    }

    pub(super) fn cancel_map_tool(&mut self) {
        self.map_world_search.close();
        self.map_studio.bump_ink_scope();
        self.map_studio.placing = false;
        self.map_link_mode = false;
        self.map_link_from = None;
        self.map_drawing_mode = false;self.map_studio.erasing=false;
        if self.map_studio.brush_palette_open {
            self.map_studio.brush_palette_open = false;
            self.color_window = false;
        }
        self.cancel_map_drawing_gesture();
        self.cancel_map_drag();
        self.invalidate_map_removal();
    }

    /// Refuse a stale route gesture before using any marker IDs. Camera
    /// changes never replace the loaded workspace stamp or the chosen source.
    pub(super) fn map_route_context_current(&mut self) -> bool {
        if !self.map_view || !self.map_mutation_allowed() { return false; }
        if !self.map_reselect_is_current() {
            self.map_link_mode = false;
            self.map_link_from = None;
            self.set_notice_label(i18n_notice::Kind::General,UiKey::MapRouteStale);
            return false;
        }
        if self.map_link_from.as_deref().is_some_and(|id| self.map.marker(id).is_none()) {
            self.map_link_from = None;
            self.set_notice_label(i18n_notice::Kind::General,UiKey::MapRouteStartDeleted);
            return false;
        }
        true
    }

    pub(super) fn start_map_route(&mut self, from: Option<String>) {
        if !self.rename_selected_map_connection() { return; }
        self.cancel_map_tool();
        if !self.map_route_context_current() { return; }
        if self.map.markers.len() < 2 {
            self.set_notice_label(i18n_notice::Kind::General,UiKey::MapRouteNeedsTwo);
            return;
        }
        self.map_link_mode = true;
        self.map_link_from = from.filter(|id| self.map.marker(id).is_some());
        self.set_map_tool_notice();
    }

    pub(super) fn select_map_route_end(&mut self, id: String) {
        if !self.map_link_mode || !self.map_route_context_current() { return; }
        if self.map.marker(&id).is_none() { return; }
        let Some(from) = self.map_link_from.clone() else {
            self.map_link_from = Some(id);
            self.set_map_tool_notice();
            return;
        };
        if from == id {
            self.set_notice_label(i18n_notice::Kind::General,UiKey::MapRouteSamePlace);
            return;
        }
        if !self.map_mutation_allowed() { return; }
        let before = self.map.connections.len();
        if let Some(route) = self.map.add_connection(&from, &id, "") {
            if self.save_map() {
                self.map_context_select_connection(route);
                self.map_studio.folded = false;
            } else { self.map.connections.truncate(before); }
        }
    }

    pub(super) fn map_viewport_size(&self) -> Size {
        self.map_studio.viewport.get().unwrap_or_else(|| Size::new(self.editor_width(), (self.window_h - 175.).max(120.)))
    }

    fn set_map_tool_notice(&mut self){
        if self.map_studio.renaming.is_some(){self.set_notice_label(i18n_notice::Kind::General,UiKey::MapRenameHint);return;}
        let key=if self.map_studio.placing{UiKey::MapPlaceHint}else if self.map_studio.erasing{UiKey::DrawMapEraserHover}else if self.map_drawing_mode{UiKey::DrawMapPencilHover}else if self.map_link_mode{
            if let Some(title)=self.map_link_from.as_deref().and_then(|id|self.map.marker(id)).map(|m|m.title.clone()){
                self.set_notice(i18n_notice::Kind::General,UiKey::MapRouteSecondHint,&[("p0",&title)]);return;
            }
            UiKey::MapRouteFirstHint
        }else{UiKey::MapPanHint};
        self.set_notice_label(i18n_notice::Kind::General,key);
    }
    fn map_tool_hint(&self) -> String {
        if self.map_studio.renaming.is_some() {
            return t(UiKey::MapRenameHint).into();
        }
        if self.map_studio.placing { return t(UiKey::MapPlaceHint).into(); }
        if self.map_studio.erasing {return t(UiKey::DrawMapEraserHover).into();}
        if self.map_drawing_mode { return t(UiKey::DrawMapPencilHover).into(); }
        if self.map_link_mode {
            return match self.map_link_from.as_deref().and_then(|id| self.map.marker(id)) {
                Some(m) => f(UiKey::MapRouteSecondHint,&[("p0",m.title.as_str())]),
                None => t(UiKey::MapRouteFirstHint).into()
            };
        }
        t(UiKey::MapPanHint).into()
    }

    pub(super) fn map_ink_scope(&self)->MapInkScope{
        MapInkScope{epoch:self.image_project_epoch,file:self.active_map_file,creating:self.map_studio.needs_file,
            context:self.map_studio.context_revision,generation:self.map_studio.ink_scope_generation,
            drawing:self.map_drawing_mode,erasing:self.map_studio.erasing,
            palette:self.palette_origin.as_ref().and_then(|(id,_)|self.map_studio.brush_palette_open.then_some(*id))}
    }
    pub(super) fn map_ink_action(&self,action:Message)->Message{
        Message::MapInkScoped{scope:self.map_ink_scope(),gesture:None,action:Box::new(action)}
    }
    // A native event may not reach another map, panel, drawing session or
    // physical gesture. Validate before dirty/rename/recovery gates.
    pub(super) fn map_native_ink_current(&self,scope:MapInkScope,gesture:Option<u64>,action:&Message)->bool{
        if scope!=self.map_ink_scope()||!self.map_view||self.project.is_none()||self.pending_map_stroke.is_some()
            ||self.map_studio.read_error.is_some()||self.map_studio.confirm.is_some()||self.float_kind_open(FloatKind::Object){return false;}
        if let Some(id)=gesture{
            if !self.map_drawing_mode||self.map_studio.brush_palette_open{return false;}
            match action{
                Message::MapDrawStart{..}=>id>self.map_studio.last_native_ink_gesture,
                Message::MapDrawMove{..}|Message::MapDrawFinish|Message::MapEraseFinishAt{..}|Message::MapDrawCancel=>self.map_studio.native_ink_gesture==Some(id),
                _=>false,
            }
        }else{
            match action{
                Message::MapBrushPalette=>true,
                Message::MapQuickColor(_)|Message::MapPaletteRing|Message::MapRemovalPropose{removal:MapRemoval::Drawings,..}=>
                    self.map_drawing_mode&&!self.map_studio.brush_palette_open,
                Message::MapEraserToggle=>self.map_drawing_mode&&self.map_studio.brush_palette_open&&!self.map_studio.erasing,
                // Retain the pre-existing stable map context/selection
                // validation as well as this live drawing-strip guard.
                Message::MapScopedAction{action,..}=>self.map_drawing_mode&&!self.map_studio.brush_palette_open&&
                    matches!(action.as_ref(),Message::MapAdjacentTool(_)|Message::Tool(Tool::MapSelect)),
                _=>false,
            }
        }
    }

    pub(super) fn map_context_token(&self)->MapContextToken {
        MapContextToken{epoch:self.image_project_epoch,target:self.current_map_target(),revision:self.map_studio.context_revision}
    }
    /// Keep a popup/inspector action tied to the exact map that painted it.
    /// The context menu itself must still be open for a popup-origin action.
    pub(super) fn map_scoped_action(&self,menu:Option<CtxMenu>,action:Message)->Message {
        Message::MapScopedAction{token:self.map_context_token(),menu,selected:self.map_selected.clone(),route:self.map_connection_selected.clone(),action:Box::new(action)}
    }
    pub(super) fn map_action_target_exists(&self,action:&Message)->bool {
        match action {
            Message::MapContextSelect(id) | Message::MapBeginRename(id) |
            Message::MapContextStartLink(id) | Message::MapContextSelectAndImage(id) |
            Message::MapContextSelectAndClearImage(id) | Message::MapContextSetKind{id,..}
                => self.map.marker(id).is_some(),
            Message::MapContextSelectConnection(id) | Message::MapContextUnlinkWorldObject(id)
                => self.map.connection(id).is_some(),
            Message::MapSetKind(_) | Message::MapChooseMarkerImage | Message::MapClearMarkerImage
                => self.map_selected.as_deref().is_some_and(|id|self.map.marker(id).is_some()),
            _ => true,
        }
    }
    pub(super) fn map_removal_message(&self,removal:MapRemoval)->Message {
        Message::MapRemovalPropose{token:self.map_context_token(),removal}
    }
    pub(super) fn invalidate_map_removal(&mut self){
        self.map_studio.confirm=None;self.map_studio.removal_guard=None;
        self.map_studio.context_revision=self.map_studio.context_revision.wrapping_add(1);
        if self.float_drag.is_some_and(|(k,_)|k==FloatKind::MapRemoval){self.float_drag=None;}
    }
    // Hash only the affected in-memory records; drawings may be very large,
    // so do not allocate another copy just for a confirmation dialog.
    fn removal_scope(&self,removal:&MapRemoval)->Option<u64>{
        match removal {
            MapRemoval::Markers(ids)=>{
                let requested=ids.iter().map(String::as_str).collect::<HashSet<_>>();if requested.is_empty(){return None;}
                let markers:Vec<_>=self.map.markers.iter().filter(|m|requested.contains(m.id.as_str())).map(|m|
                    (&m.id,&m.title,&m.kind,&m.color,&m.image_path,m.x.to_bits(),m.y.to_bits())).collect();
                if markers.len()!=requested.len(){return None;}
                let routes=self.map.connections.iter().filter(|r|route_touches(r,&requested)).collect::<Vec<_>>();
                Some(fingerprint(&(markers,routes)))
            },
            MapRemoval::Route(id)=>self.map.connection(id).map(fingerprint),
            MapRemoval::Background=>Some(fingerprint(&self.map.background_asset)),
            MapRemoval::Drawings=>Some(fingerprint(&self.map.drawings)),
            MapRemoval::PendingStroke=>self.pending_map_stroke.as_ref().map(|target|fingerprint(&(
                target,self.map_studio.stroke_color(),self.map_studio.stroke_width().to_bits(),self.map_drawing_points.iter().map(|(x,y)|(x.to_bits(),y.to_bits())).collect::<Vec<_>>())))
        }
    }
    // A changed persistent workspace after opening the confirmation must not
    // be overwritten by the old UI. Read only the raw value, not a second map.
    fn map_removal_raw(&self)->Result<u64,String>{
        let p=self.project.as_ref().ok_or_else(||t(UiKey::MapProjectNotOpen).to_string())?;
        let key=format!("{}{}",craftistory_core::map_model::SETTING_KEY,p.db.map_suffix());
        let raw:Option<String>=p.db.connection().query_row("SELECT (SELECT value FROM project_meta WHERE key=?1)",[key],|r|r.get(0)).map_err(|e|e.to_string())?;
        Ok(fingerprint(&raw))
    }
    pub(super) fn propose_map_removal(&mut self,removal:MapRemoval){
        if !self.map_view||self.project.is_none(){return;}
        if !matches!(removal,MapRemoval::PendingStroke) && !self.rename_selected_map_connection(){return;}
        if matches!(removal,MapRemoval::Drawings)&&self.map.drawings.is_empty(){self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawMapNothingClear);return;}
        if matches!(removal,MapRemoval::PendingStroke)&&self.pending_map_stroke.is_none(){return;}
        if self.pending_map_stroke.is_some()&&!matches!(removal,MapRemoval::PendingStroke){
            self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawMapPendingResolve);return;
        }
        if self.map_studio.confirm.is_some(){return;}
        // Preserve the drawing session behind its guarded clear dialog.
        // Cancel/confirm return to the same exposed strip, never to a hidden mode.
        let keep_drawing=matches!(removal,MapRemoval::Drawings)&&self.map_drawing_mode;
        let was_erasing=self.map_studio.erasing;
        self.cancel_map_tool();self.ctx=None;
        if keep_drawing{self.map_drawing_mode=true;self.map_studio.erasing=was_erasing;}
        let Some(scope)=self.removal_scope(&removal)else{self.set_notice_label(i18n_notice::Kind::General,UiKey::MapRemovalElementMissing);return;};
        let raw=if matches!(removal,MapRemoval::PendingStroke){None}else{match self.map_removal_raw(){Ok(r)=>Some(r),Err(e)=>{self.set_notice(i18n_notice::Kind::General,UiKey::MapRemovalCheckFailed,&[("e",&e.to_string())]);return;}}};
        self.map_studio.next_removal=self.map_studio.next_removal.wrapping_add(1);
        let request=self.map_studio.next_removal;
        self.map_studio.removal_guard=Some(MapRemovalGuard{request,context:self.map_context_token(),scope,raw});
        self.map_studio.confirm=Some(removal);self.map_removal_pos=None;
        if let Some(win)=self.main_window_id{self.dialog_task=Some(iced::window::gain_focus(win));}
    }
    pub(super) fn cancel_map_removal(&mut self,request:u64){
        if self.map_studio.removal_guard.as_ref().is_some_and(|g|g.request==request){self.invalidate_map_removal();self.set_notice_label(i18n_notice::Kind::General,UiKey::MapRemovalCancelled);}
    }
    pub(super) fn accept_map_removal(&mut self,request:u64){
        let Some(guard)=self.map_studio.removal_guard.as_ref().filter(|g|g.request==request)else{return;};
        let Some(removal)=self.map_studio.confirm.as_ref()else{return;};
        if !self.map_view||guard.context!=self.map_context_token()||self.removal_scope(removal)!=Some(guard.scope){
            self.invalidate_map_removal();self.set_notice_label(i18n_notice::Kind::General,UiKey::MapRemovalChanged);return;
        }
        if let Some(expected)=guard.raw{match self.map_removal_raw(){
            Ok(actual) if actual==expected=>{},Ok(_)=>{self.invalidate_map_removal();self.set_notice_label(i18n_notice::Kind::General,UiKey::MapRemovalExternalChanged);return;},
            Err(e)=>{self.set_notice(i18n_notice::Kind::General,UiKey::MapRemovalCheckFailed,&[("e",&e.to_string())]);return;}
        }}
        if self.route_name_dirty() && !matches!(removal,MapRemoval::PendingStroke) {
            self.invalidate_map_removal();
            self.set_notice_label(i18n_notice::Kind::General,UiKey::MapRemovalNameDirty);
            return;
        }
        let removal=self.map_studio.confirm.take().unwrap();
        let success = match &removal {
            MapRemoval::Markers(ids) => self.delete_map_ids(ids.iter().cloned().collect()),
            MapRemoval::Route(id) => self.delete_map_connection_id(id),
            MapRemoval::Background => self.clear_map_background(),
            MapRemoval::Drawings => self.clear_map_ink(),
            MapRemoval::PendingStroke => {
                self.pending_map_stroke = None;
                self.map_drawing_points.clear();
                self.map_studio.save_error = None;
                self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawMapPendingDiscarded);
                true
            }
        };
        if !success { self.map_studio.confirm = Some(removal); }else{self.invalidate_map_removal();}
    }

    #[cfg(test)]
    pub(super) fn apply_map_removal(&mut self){if let Some(request)=self.map_studio.removal_guard.as_ref().map(|g|g.request){self.accept_map_removal(request);}}

    pub(super) fn map_removal_window(&self,request:u64,removal:&MapRemoval)->Element<'_,Message>{
        let mut content=Column::new().spacing(8).push(hline());
        let (heading,question,confirm)=match removal {
            MapRemoval::Markers(ids)=>{
                let requested=ids.iter().map(String::as_str).collect::<HashSet<_>>();
                let linked=self.map.connections.iter().filter(|r|route_touches(r,&requested)).count();
                let titles=self.map.markers.iter().filter(|m|requested.contains(m.id.as_str())).take(3)
                    .map(|m|format!("«{}»",clip_chars(&m.title,44))).collect::<Vec<_>>().join(", ");
                let rest=if requested.len()>3{f(UiKey::MapRemovalCountMore,&[("p0",&(requested.len()-3).to_string())])}else{String::new()};
                content=content.push(localized_text(format!("{titles}{rest}")).size(FONT_UI))
                    .push(localized_text(f(UiKey::MapRemovalMarkerCount,&[("p0",&requested.len().to_string()),("linked",&linked.to_string())])).size(FONT_SMALL).color(pal_muted()));
                (t(UiKey::MapRemovalTitle),t(UiKey::MapRemovalMarkersQuestion).into(),t(UiKey::MapDelete))
            },
            MapRemoval::Route(id)=>{
                if let Some(route)=self.map.connection(id){
                    let title=route.get("title").and_then(Value::as_str).filter(|s|!s.trim().is_empty()).unwrap_or(t(UiKey::MapUnnamedRoute));
                    let endpoint=|key|route.get(key).and_then(Value::as_str).and_then(|id|self.map.marker(id)).map(|m|clip_chars(&m.title,34)).unwrap_or_else(||t(UiKey::MapMarkerNotFound).into());
                    content=content.push(localized_text(format!("«{}»",clip_chars(title,72))).size(FONT_UI))
                        .push(localized_text(f(UiKey::MapRouteEndpoints,&[("p0",&endpoint("source_id")),("p1",&endpoint("target_id"))])).size(FONT_SMALL).color(pal_muted()));
                }
                (t(UiKey::MapRemovalTitle),t(UiKey::MapRemovalRouteQuestion).into(),t(UiKey::MapDelete))
            },
            MapRemoval::Background=>(t(UiKey::MapRemovalTitle),t(UiKey::MapRemovalBackgroundQuestion).into(),t(UiKey::MapDelete)),
            MapRemoval::Drawings=>(t(UiKey::DrawMapClearTitle),f(UiKey::DrawMapClearQuestion,&[("p0",&self.map.drawings.len().to_string())]),t(UiKey::DrawClearConfirm)),
            MapRemoval::PendingStroke=>(t(UiKey::DrawMapDiscardStroke),t(UiKey::DrawMapDiscardQuestion).into(),t(UiKey::DrawMapDiscardStroke)),
        };
        let cancel=Message::MapRemovalCancel(request);
        content=content.push(localized_text(question).size(FONT_UI)).push(row![horizontal_space(),
            text_btn(t(UiKey::MapCancel),cancel.clone()).style(ui_btn_style(true)),text_btn(confirm,Message::MapRemovalAccept(request))].spacing(6));
        self.float_window(FloatKind::MapRemoval,heading,420.,self.map_removal_pos,cancel,content.into())
    }

    fn map_pencil_menu(&self) -> Element<'_,Message> {
        column![
            button(row![toolbar_icon(ICON_ERASER,false),localized_text(t(UiKey::DrawEraser)).size(FONT_UI)]
                .spacing(7).align_y(iced::Alignment::Center))
                .width(Length::Fill).height(Length::Fixed(TOOL_BTN)).padding([4,8])
                .style(ui_btn_style(self.map_studio.erasing)).on_press_maybe((!self.map_studio.erasing).then(||self.map_ink_action(Message::MapEraserToggle))),
            self.color_form(),
        ].spacing(8).into()
    }

    pub(super) fn map_tools(&self) -> Element<'_, Message> {
        if let Some(error) = &self.map_studio.read_error {
            return row![hint(f(UiKey::DrawMapReadFailed,&[("error",&error.render())])), map_button(t(UiKey::DrawRetry), Message::MapReload)].spacing(8).into();
        }
        let active = self.map_studio.placing || self.map_drawing_mode || self.map_link_mode;
        let icon = |bytes, label, action, selected| outlined_icon_button(bytes, label, action, selected, TOOL_BTN, TOOL_BTN);
        // Selection is the default mode. The drawing control enters drawing
        // or returns to selection, including from the eraser. Only the ring
        // opens details; the compact strip selects the pencil and eraser.
        let swatch = parse_color(&self.map_studio.brush_color());
        let active_drawing=self.map_drawing_mode;
        let erasing=self.map_studio.erasing;
        let brush_icon=if erasing {ICON_ERASER} else {include_bytes!("../assets/icons/map-pencil.svg").as_slice()};
        let brush_color = self.motion_dropdown(popup_motion::Quick::MapColor,self.color_window&&self.map_studio.brush_palette_open,tip(button(row![
            toolbar_icon(brush_icon, active_drawing),
            container(localized_text("")).width(Length::Fixed(13.)).height(Length::Fixed(13.))
                .style(move |_| container::Style {
                    background:Some(Background::Color(swatch)),
                    border:Border{color:pal_muted(),width:1.,radius:2.0.into()}, ..Default::default()
                }),
        ].spacing(5).align_y(iced::Alignment::Center))
            .width(Length::Fixed(48.)).height(Length::Fixed(TOOL_BTN)).padding([4,6])
            .style(ui_btn_style(active_drawing)).on_press(self.map_ink_action(Message::MapBrushPalette)),
            f(UiKey::DrawMapTooltipTemplate,&[("p0",if active_drawing {t(UiKey::DrawFinish)}else{t(UiKey::DrawMapPencilTooltip)}),("p1",self.map_studio.brush_color().as_ref())]),tooltip::Position::Bottom).into(),
            ||self.map_pencil_menu(),240.,self.palette_action(PaletteAction::Close));
        let brush_color=if active_drawing&&!self.map_studio.brush_palette_open&&self.map_studio.confirm.is_none(){
            let quick=|bytes,hint,eraser|tip(button(container(toolbar_icon(bytes,self.map_studio.erasing==eraser)).center(Length::Fill))
                .width(Length::Fixed(TOOL_BTN)).height(Length::Fixed(TOOL_BTN)).padding(4)
                .style(ui_btn_style(self.map_studio.erasing==eraser))
                .on_press_maybe((self.pending_map_stroke.is_none()&&self.map_studio.read_error.is_none()).then(||self.map_ink_action(self.map_scoped_action(None,Message::MapAdjacentTool(eraser))))),
                hint,tooltip::Position::Bottom);
            let clear=tip(button(container(toolbar_icon(include_bytes!("../assets/icons/map-clear-drawings.svg"),false)).center(Length::Fill))
                .width(Length::Fixed(TOOL_BTN)).height(Length::Fixed(TOOL_BTN)).padding(4).style(ui_btn_style(false))
                .on_press_maybe((self.pending_map_stroke.is_none()&&!self.map.drawings.is_empty()).then(||self.map_ink_action(self.map_removal_message(MapRemoval::Drawings)))),
                t(UiKey::DrawClearStrokes),tooltip::Position::Bottom);
            let quick=row![
                quick(include_bytes!("../assets/icons/map-pencil.svg").as_slice(),t(UiKey::DrawPencil),false),
                quick(ICON_ERASER,t(UiKey::DrawEraser),true),clear,
            ].spacing(TOOL_GAP);
            let selected=((swatch.r*255.).round()as u32)<<16|((swatch.g*255.).round()as u32)<<8|(swatch.b*255.).round()as u32;
            let colors=ink_annotations::quick_ink_colors(selected,self.pending_map_stroke.is_none()&&self.map_studio.read_error.is_none(),|rgb|self.map_ink_action(Message::MapQuickColor(rgb)),self.map_ink_action(Message::MapPaletteRing));
            // Same existing select/cancel operation, tied to this exact map.
            let finish=button(row![toolbar_icon(ICON_SELECT,true),localized_text(t(UiKey::DrawFinish)).size(FONT_UI).wrapping(iced::widget::text::Wrapping::None)].spacing(4).align_y(iced::Alignment::Center))
                .width(Length::Fixed(DRAW_FINISH_W)).height(Length::Fixed(TOOL_BTN)).padding([4,6])
                .style(ui_btn_style(true))
                .on_press_maybe((self.pending_map_stroke.is_none()).then(||self.map_ink_action(self.map_scoped_action(None,Message::Tool(Tool::MapSelect)))));
            let strip=container(column![quick,colors,finish].spacing(TOOL_GAP)
                .align_x(iced::Alignment::Center)).padding(4).style(popup_box_style);
            toolbar_dropdown::adjacent_action(brush_color,strip.into())
        }else{brush_color};
        let mut tools = row![
            icon(ICON_MARKER_NEW, t(UiKey::MapAddPlace), Message::Tool(Tool::AddMarker), self.map_studio.placing),
            icon(ICON_LINK_CARDS, t(UiKey::MapConnectPlacesTooltip), Message::Tool(Tool::MapLink), self.map_link_mode),
            icon(ICON_SEARCH, t(UiKey::MapSearchPlaces), Message::MarkerBrowserToggle, self.browser_open),
            icon(if self.map_labels_visible { ICON_LABELS_ON } else { ICON_LABELS_OFF },
                if self.map_labels_visible { t(UiKey::MapHideLabels) } else { t(UiKey::MapShowLabels) },
                Message::ToggleMapLabels, self.map_labels_visible),
            icon(ICON_MAP_FIT, t(UiKey::MapFit), Message::MapFitAll, false),
            // Drawing tools stay together at the right end of the fixed icon row.
            brush_color,
        ].spacing(TOOL_GAP).align_y(iced::Alignment::Center);
        // Keep a single tool row. The mode directions are available in the
        // bottom status/tooltip; retry notices appear on demand. Destructive
        // confirmation belongs to the separate bounded floating layer.
        let flexible = |message:String| container(localized_text(message).size(FONT_SMALL).color(pal_muted())
            .wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true);
        if self.settings.toolbar_alignment==settings::ToolbarAlignment::Left {
        if self.pending_map_stroke.is_some() {
            let error = self.map_studio.save_error.as_ref().map(MapError::render).unwrap_or_else(||t(UiKey::DrawMapSourceUnavailable).into());
            tools=tools.push(flexible(f(UiKey::DrawMapStrokeNotSaved,&[("error",&error)])))
                .push(map_button(t(UiKey::DrawRetry), Message::MapTrySave)).push(map_button(t(UiKey::DrawMapDiscardStroke), self.map_removal_message(MapRemoval::PendingStroke)));
        } else if let Some(error) = &self.map_studio.rename_error {
            tools=tools.push(flexible(error.render())).push(map_button(t(UiKey::DrawRetry), Message::MapTrySave));
        } else if let Some(error) = &self.map_studio.save_error {
            tools=tools.push(flexible(f(UiKey::DrawMapChangeNotSaved,&[("error",&error.render())])))
                .push(map_button(t(UiKey::DrawMapRefresh), Message::MapReload));
        } else if active {
            tools=tools.push(flexible(self.map_tool_hint()));
            if !active_drawing{
                tools=tools.push(map_button(t(UiKey::MapCancel), Message::Tool(Tool::MapSelect)));
            }
        }
        else { tools=tools.push(horizontal_space()); }
        return tools.push(icon(ICON_MAP_INSPECTOR, tool_guide::guide_tooltip(!self.map_studio.folded), Message::MapFoldInspector,!self.map_studio.folded)).into();
        }
        let mode_notice = if self.pending_map_stroke.is_some() {
            let error = self.map_studio.save_error.as_ref().map(MapError::render).unwrap_or_else(||t(UiKey::DrawMapSourceUnavailable).into());
            Some((f(UiKey::DrawMapStrokeNotSaved,&[("error",&error)]),row![map_button(t(UiKey::DrawRetry), Message::MapTrySave),map_button(t(UiKey::DrawMapDiscardStroke), self.map_removal_message(MapRemoval::PendingStroke))].spacing(TOOL_GAP)))
        } else if let Some(error) = &self.map_studio.rename_error {
            Some((error.render(),row![map_button(t(UiKey::DrawRetry), Message::MapTrySave)].spacing(TOOL_GAP)))
        } else if let Some(error) = &self.map_studio.save_error {
            Some((f(UiKey::DrawMapChangeNotSaved,&[("error",&error.render())]),row![map_button(t(UiKey::DrawMapRefresh), Message::MapReload)].spacing(TOOL_GAP)))
        } else if active {
            let actions=if active_drawing{Row::new()}
                else{row![map_button(t(UiKey::MapCancel), Message::Tool(Tool::MapSelect))].spacing(TOOL_GAP)};
            Some((self.map_tool_hint(),actions))
        } else { None };
        let guide=||icon(ICON_MAP_INSPECTOR, tool_guide::guide_tooltip(!self.map_studio.folded), Message::MapFoldInspector,!self.map_studio.folded);
        match (self.settings.toolbar_alignment,mode_notice) {
            (settings::ToolbarAlignment::Left,notice)=>{
                if let Some((notice,actions))=notice {tools=tools.push(flexible(notice)).push(actions);}
                else {tools=tools.push(horizontal_space());}
                tools.push(guide()).into()
            },
            (settings::ToolbarAlignment::Right,notice)=>{
                let mut row=Row::new().spacing(TOOL_GAP).align_y(iced::Alignment::Center).push(guide());
                if let Some((notice,actions))=notice {row=row.push(flexible(notice)).push(tools).push(actions);}
                else {row=row.push(horizontal_space()).push(tools);}
                row.into()
            },
            (settings::ToolbarAlignment::Center,notice)=>{
                if let Some((notice,actions))=notice {
                    // The notice consumes only the remaining space and never
                    // takes over the fixed-width drawing/recovery actions.
                    self.aligned_toolbar_end(Row::new().align_y(iced::Alignment::Center).push(iced::widget::Space::with_width(TOOL_BTN)).push(flexible(notice)).push(tools).push(actions),guide()).into()
                }else{self.aligned_toolbar_end(self.aligned_toolbar_start(guide()).push(tools),guide()).into()}
            }
        }
    }

    pub(super) fn map_workspace(&self) -> Element<'_, Message> {
        if self.map_studio.read_error.is_some() {
            return container(localized_text(t(UiKey::DrawMapNotEditable))).center(Length::Fill).into();
        }
        // Iced evaluates responsive widgets after main_view's locale guard
        // has been dropped. Re-enter for this deferred layout only.
        let locale=self.settings.language;
        iced::widget::responsive(move |size| crate::i18n_catalog::with_locale(locale,||self.map_panes(size))).into()
    }

    fn map_canvas(&self, size: Size) -> Element<'_, Message> {
        let canvas = crate::clipped_canvas::ordered_clipped_canvas_with_viewport(MapCanvas {
            locale:self.settings.language,drawing_scope:Some(self.map_ink_scope()),
            map: &self.map, offset: self.map_offset, selected: self.map_selected.as_deref(),
            multi: &self.map_multi, zoom: self.map_zoom, show_labels: self.map_labels_visible,
            name_preview: self.marker_name_preview(),
            drawing_mode: self.map_drawing_mode, erasing:self.map_studio.erasing, drawing_preview: &self.map_drawing_points,eraser_preview:self.map_studio.eraser_preview.as_ref(),
            drawing_preview_color: self.map_studio.stroke_color(),drawing_preview_width:self.map_studio.stroke_width(),
            placing: self.map_studio.placing, linking: self.map_link_mode, link_from: self.map_link_from.as_deref(),
            selected_route: self.map_connection_selected.as_deref(), viewport: &self.map_studio.viewport,
            image_handles: &self.map_image_handles,
            world_object_names: &self.map_world_object_names,
        }, MapCanvas::draw_clipped);
        let background = clipped_canvas(MapBackground {
            zoom: self.map_zoom, offset: self.map_offset,
            image: self.map_image_handles.get(&self.map.background_asset)
                .zip(self.map_image_sizes.get(&self.map.background_asset).copied()),
        });
        let canvas=world_drag::target(canvas,self.world_drag.as_ref(),world_drag::Target::Map {
            zoom:self.map_zoom,offset:self.map_offset,
        });
        let mut layers = vec![background, canvas];
        if let Some(marker) = self.map_studio.renaming.as_deref().and_then(|id| self.map.marker(id)) {
            let bounds = marker_name_bounds(Point::new(
                marker.x as f32 * self.map_zoom + self.map_offset.0,
                marker.y as f32 * self.map_zoom + self.map_offset.1,
            ), size);
            let id = marker.id.clone();
            let input = text_input(t(UiKey::MapPlaceNameInput), &self.map_rename_text).font(board_cards::label_style(&self.map_rename_text,false,false).0)
                .id(name_input_id(&id))
                .on_input(move |value| Message::MapRenameInput { id: id.clone(), value })
                .on_submit(Message::MapFinishRename { id: marker.id.clone(), blur: false })
                .width(Length::Fixed(bounds.width))
                .size(FONT_UI)
                .padding([6, 8])
                .style(input_style);
            let field = world_form::local_clipboard_field(Element::new(MarkerNameField { input, id: marker.id.clone() }));
            layers.push(container(field)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(iced::Padding { top: bounds.y, left: bounds.x, right: 0., bottom: 0. })
                .clip(true).into());
        }
        iced::widget::stack(layers).into()
    }

    /// Marker names are authored data, not a docked-panel height constraint.
    /// Keep a one-line heading and show the exact full name in a passive
    /// bounded tooltip; rename continues to receive the original string.
    fn map_marker_inspector_title<'a>(title: &'a str, available: f32, position: tooltip::Position) -> Element<'a, Message> {
        const SIZE:f32=18.;
        let width=|v:&str|board_cards::label_width(v,SIZE,false);
        let mut shown=world_cards::name_line(title,available,SIZE);
        if shown.ends_with('…') {
            let tail=title.split_whitespace().last().unwrap_or("");
            // Avoid shaping pathological unbroken imported names; short
            // identifying suffixes distinguish near-identical long names.
            if tail.chars().take(25).count()<=24 {
                let tw=width(tail);
                if tw>0.&&tw<=available*0.55 {
                    let head=world_cards::name_line(title,(available-tw-width(" ")).max(0.),SIZE);
                    if head.ends_with('…')&&head!="…" {
                        let candidate=format!("{head} {tail}");
                        if width(&candidate)<=available {shown=candidate;}
                    }
                }
            }
        }
        let child=container(localized_text(shown.clone()).size(SIZE).wrapping(iced::widget::text::Wrapping::None))
            .width(Length::Fill).clip(true);
        if shown==title{return child.into();}
        let boxed=||container(localized_text(title.to_owned()).size(FONT_SMALL)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph))
            .max_width(360.).padding(7).style(popup_box_style);
        let body=Stack::new().push(boxed()).push(boxed());
        overlay_guard::Guard::tooltip(tooltip(child,body,position).gap(4)).into()
    }

    fn map_panes(&self, size: Size) -> Element<'_, Message> {
        // The nested responsive canvas owns the localized marker rename
        // input and is also laid out later than its parent callback.
        let locale=self.settings.language;
        let canvas: Element<'_, Message> = iced::widget::responsive(move |canvas_size| crate::i18n_catalog::with_locale(locale,||self.map_canvas(canvas_size))).into();
        let Some(paint)=self.popup_motion.guide_paint(!self.map_studio.folded) else {return canvas;};
        let mut fields = Column::new().spacing(8).width(Length::Fill).padding(10);
        let marker_ids: HashSet<_> = self.map.markers.iter().map(|m|m.id.as_str()).collect();
        if self.browser_open {
            fields = fields.push(self.marker_browser_panel());
        } else if self.map_link_mode {
            fields = fields.push(hint(t(UiKey::MapNewRouteHeading))).push(localized_text(t(UiKey::MapConnectPlaces)).size(18))
                .push(hint(self.map_tool_hint()))
                .push(hint(t(UiKey::MapSelectOverlappingHint)))
                .push(map_button(t(UiKey::MapFindPlace), Message::MarkerBrowserToggle))
                .push(map_button(t(UiKey::MapCancel), Message::Tool(Tool::MapSelect)));
        } else if let Some(m) = self.map_selected.as_deref().and_then(|id| self.map.marker(id)) {
            let title = self.marker_name_preview().filter(|(id, _)| *id == m.id)
                .map_or(m.title.as_str(), |(_, draft)| draft);
            // The side panel is 205px wide, including 20px padding and the
            // scrollbar reserve. A detached/narrow workspace docks it below.
            let title_width=if size.width>=460.{173.}else{(size.width-32.).max(1.)};
            let tip_position=if size.width<460.{tooltip::Position::Top}else if self.guide_docks_left(){tooltip::Position::Right}else{tooltip::Position::Left};
            fields = fields.push(hint(t(UiKey::MapSelectedMarkerHeading))).push(Self::map_marker_inspector_title(title,title_width,tip_position))
                .push(map_button(t(UiKey::MapRenameButton), self.map_scoped_action(None,Message::MapBeginRename(m.id.clone()))).width(Length::Fill))
                .push(map_button(t(UiKey::MapConnectTo),self.map_scoped_action(None,Message::MapContextStartLink(m.id.clone()))).width(Length::Fill))
                .push(hint(t(UiKey::MapMarkerType)))
                .push(Row::with_children(craftistory_core::map_model::MARKER_KINDS.iter().map(|(name, key)| {
                    chip(map_marker_kind_label(key), self.map_scoped_action(None,Message::MapSetKind(key.to_string())), m.kind == *key).into()
                })).spacing(3).wrap());
            fields = fields.push(chip(t(UiKey::MapAppearance), Message::MapToggleDetails, self.map_studio.details));
            if self.map_studio.details {
                fields = fields.push(hint(map_marker_image_label(m)))
                    .push(map_button(t(UiKey::MapChooseImage), self.map_scoped_action(None,Message::MapChooseMarkerImage)));
                if !m.image_path.is_empty() { fields = fields.push(map_button(t(UiKey::MapRemoveImage), self.map_scoped_action(None,Message::MapClearMarkerImage))); }
                let color_scope=self.map_marker_color_scope();
                let input_scope=color_scope.clone();
                fields = fields.push(hint(t(UiKey::MapMarkerColor)))
                    .push(world_form::local_clipboard_field(text_input("#RRGGBB", &self.map_marker_color_input)
                        .on_input(move |value|Message::MapMarkerColorInput{value,scope:input_scope.clone()})
                        .on_submit(Message::MapMarkerColorApply(color_scope.clone())).padding(6).style(input_style).into()))
                    .push(row![map_button(t(UiKey::DrawApply),Message::MapMarkerColorApply(color_scope.clone())), map_button(t(UiKey::MapColorByType),Message::MapMarkerColorReset(color_scope))].spacing(3).wrap())
                    .push(self.map_swatches(true));
            }
            if let Some(id)=m.world_object_id {
                let name=self.map_world_object_names.get(&id);
                fields=fields.push(hint(f(UiKey::MapLinkedWorldObject,&[("p0",name.map(String::as_str).unwrap_or(t(UiKey::MapObjectNotFound)))])));
                if name.is_some() { fields=fields.push(map_button(t(UiKey::MapOpenWorldObject),Message::MapOpenWorldObject(id))); }
            }
            fields = fields.push(map_button(t(UiKey::MapDeleteMarker), self.map_removal_message(MapRemoval::Markers(vec![m.id.clone()]))));
        } else if let Some(route) = self.map_connection_selected.as_deref().and_then(|id| self.map.connection(id)) {
            fields = fields.push(hint(t(UiKey::MapSelectedRouteHeading))).push(localized_text(t(UiKey::MapRouteProperties)).size(18));
            if let Some(problem) = route_problem(route,&marker_ids) {
                let hint_text = if problem == RouteProblem::BothMarkers {
                    t(UiKey::MapBothMarkersMissingHint)
                } else { t(UiKey::MapOneMarkerMissingHint) };
                fields = fields.push(localized_text(f(UiKey::MapRouteHiddenReason,&[("problem",problem.label())])).size(FONT_SMALL))
                    .push(hint(hint_text));
            }
            let marker_options=self.map_marker_options();
            let selected_id=route.get("world_object_id").and_then(Value::as_i64);
            let name_scope=self.map_route_name_scope();
            let input_scope=name_scope.clone();
            fields = fields.push(world_form::local_clipboard_field(text_input(t(UiKey::MapRouteNameInput), &self.map_connection_title)
                    .on_input(move |value| Message::MapConnectionTitleInput{value,scope:input_scope.clone()})
                    .on_submit(Message::MapConnectionRename(name_scope.clone())).padding(6).style(input_style).into()));
            if self.route_name_dirty() {
                fields = fields.push(row![map_button(t(UiKey::MapSaveName), Message::MapConnectionRename(name_scope.clone())),
                    map_button(t(UiKey::MapCancel), Message::MapConnectionNameCancel(name_scope))].spacing(3).wrap());
            } else {
                fields = fields.push(map_button(t(UiKey::MapSaveName), Message::MapConnectionRename(name_scope)));
            }
            fields = fields.push(hint(t(UiKey::MapFirstMarker)))
                .push(self.map_endpoint_picker(marker_options.clone(),true))
                .push(hint(t(UiKey::MapSecondMarker)))
                .push(self.map_endpoint_picker(marker_options,false))
                .push(hint(t(UiKey::MapWorldObject)));
            if self.map_world_search_large().unwrap_or(true) {
                fields=fields.push(self.map_world_search_view(selected_id));
            }else{
                let world_scope=self.map_endpoint_scope();
                let (object_options,object_style)=self.map_connection_world_object_options_styled();
                let selected_object=object_options.iter().find(|o|o.object_id==selected_id).cloned().or_else(||object_options.first().cloned());
                fields=fields.push(pick_list(object_options, selected_object, move |choice| Message::MapConnectionWorldObject {value:choice.object_id,scope:world_scope.clone()})
                    .font(object_style.font).text_shaping(object_style.shaping).text_size(FONT_SMALL).width(Length::Fill).style(combo_style).menu_style(combo_menu_style));
            }
            if let Some(id) = route.get("world_object_id").and_then(Value::as_i64) {
                fields = fields.push(map_button(t(UiKey::MapOpenWorldObject), Message::MapOpenWorldObject(id)));
            }
            fields = fields.push(chip(t(UiKey::MapRouteColor), Message::MapToggleDetails, self.map_studio.details));
            if self.map_studio.details {
                let color_scope=self.map_route_color_scope();
                let input_scope=color_scope.clone();
                fields = fields.push(world_form::local_clipboard_field(text_input("#RRGGBB", &self.map_connection_color_input)
                    .on_input(move |value|Message::MapConnectionColorInput{value,scope:input_scope.clone()})
                    .on_submit(Message::MapConnectionColorApply(color_scope.clone())).padding(6).style(input_style).into()))
                    .push(row![map_button(t(UiKey::DrawApply),Message::MapConnectionColorApply(color_scope.clone())), map_button(t(UiKey::MapReset),Message::MapConnectionColorReset(color_scope))].spacing(3).wrap())
                    .push(self.map_swatches(false));
            }
            fields = fields.push(map_button(t(UiKey::MapDeleteRoute), self.map_removal_message(MapRemoval::Route(self.map_connection_selected.clone().unwrap()))));
        } else {
            let broken = self.map.connections.iter().filter(|r|route_problem(r,&marker_ids).is_some()).count();
            fields = fields.push(row![hint(t(UiKey::MapWorldHeading)),horizontal_space(),
                outlined_icon_button(ICON_CLOSE,tool_guide::guide_tooltip(true),Message::MapFoldInspector,false,TOOL_BTN,TOOL_BTN)]
                .align_y(iced::Alignment::Center)).push(localized_text(t(UiKey::MapGuideTitle)).size(20))
                .push(hint(f(UiKey::MapCounts,&[("p0",&self.map.markers.len().to_string()),("p1",&(self.map.connections.len()-broken).to_string())])))
                .push(hint(t(UiKey::MapChooseToolOrMarker)));
        }
        if !self.browser_open && !self.map_link_mode {
            let problems: Vec<_> = self.map.connections.iter()
                .filter_map(|route|route_problem(route,&marker_ids).map(|problem|(route,problem)))
                .collect();
            if !problems.is_empty() {
                fields = fields.push(iced::widget::horizontal_rule(1))
                    .push(localized_text(f(UiKey::MapInvalidRoutesCount,&[("p0",&problems.len().to_string())])).size(FONT_UI))
                    .push(hint(t(UiKey::MapInvalidRoutesHint)));
                for (route,problem) in problems {
                    let title = route.get("title").and_then(Value::as_str).filter(|title|!title.trim().is_empty()).unwrap_or(t(UiKey::MapUnnamedRoute));
                    let label = format!("{title} · {}",problem.label());
                    if let Some(id) = route.get("id").and_then(Value::as_str).filter(|id|!id.is_empty()) {
                        fields = fields.push(button(localized_text(label).size(FONT_SMALL))
                            .width(Length::Fill).padding(6).style(ui_btn_style(false))
                            .on_press(self.map_scoped_action(None,Message::MapContextSelectConnection(id.to_owned()))));
                    } else { fields = fields.push(hint(label)); }
                }
            }
        }
        if !self.browser_open && !self.map_link_mode {
            fields=fields.push(hline()).push(tool_guide::guide_body(TabKind::Map));
        }
        let panel = container(scrollable(fields)).style(|_| container::Style {
            background: Some(Background::Color(pal_panel())),
            border: Border {color: pal_border(), width: 1., ..Default::default()}, ..Default::default()
        });
        let side=size.width>=460.;
        let panel=popup_motion::dock_panel(if side {panel.height(Length::Fill).width(205).into()}
            else {panel.width(Length::Fill).height((size.height*0.4).min(205.)).into()},paint,if !side{popup_motion::RevealEdge::Bottom}else if self.guide_docks_left(){popup_motion::RevealEdge::Left}else{popup_motion::RevealEdge::Right});
        if self.map_studio.folded {
            let ghost=container(panel).width(Length::Fill).height(Length::Fill)
                .align_x(self.guide_horizontal_edge()).align_y(iced::alignment::Vertical::Bottom);
            Stack::with_children(vec![canvas,ghost.into()]).height(Length::Fill).into()
        } else if side { tool_guide::dock_row(canvas,panel,self.guide_docks_left()) } else { column![canvas,panel].into() }
    }

    fn map_swatches(&self, marker: bool) -> Element<'_, Message> {
        let colors: &[(UiKey, &str)] = if marker {
            &[(UiKey::DrawTurquoise,"#2FAFA3"),(UiKey::DrawOchre,"#D98A4E"),(UiKey::DrawPurple,"#9876BD"),(UiKey::DrawBlue,"#568FC5")]
        } else {
            &[(UiKey::DrawBlue,"#4C91C7"),(UiKey::DrawGreen,"#4E9A72"),(UiKey::DrawRed,"#D65A5A"),(UiKey::DrawPurple,"#9670C2"),(UiKey::DrawOchre,"#D98A4E"),(UiKey::DrawTurquoise,"#2FAFA3")]
        };
        Row::with_children(colors.iter().map(|(name,col)| {
            let msg = if marker { Message::MapMarkerColorPreset{color:col.to_string(),scope:self.map_marker_color_scope()} } else {
                Message::MapConnectionColorPreset{color:col.to_string(),scope:self.map_route_color_scope()}
            };
            tip(button(localized_text("●").color(parse_color(col))).style(ui_btn_style(false)).padding([2,4]).on_press(msg), t(*name), tooltip::Position::Top).into()
        })).spacing(2).wrap().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> (tempfile::TempDir,App) {
        let dir = tempfile::tempdir().unwrap();
        let db = ProjectDatabase::open(dir.path().join("Атлас.nw")).unwrap();
        let id = db.create_page("Текст",PageKind::Page,None).unwrap();
        let path = db.path().to_path_buf();
        drop(db);
        let (mut app,_) = App::new();
        app.open_path(path);
        assert_eq!(app.project.as_ref().unwrap().page_id,id);
        app.show_tab(TabKind::Map);
        (dir,app)
    }

    #[test]
    fn actual_map_text_fields_own_physical_russian_clipboard_and_save_only_target(){
        use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell,Clipboard,clipboard::Kind};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        #[derive(Default)]struct LocalClipboard(Option<String>);
        impl Clipboard for LocalClipboard{
            fn read(&self,_:Kind)->Option<String>{self.0.clone()}
            fn write(&mut self,_:Kind,v:String){self.0=Some(v);}
        }
        let d=tempfile::tempdir().unwrap();let mut defects=Vec::new();
        for size in [Size::new(1500.,800.),Size::new(1920.,900.)]{
            let tag=format!("{}",size.width as u32);
            settings::with_test_file(d.path().join(format!("settings-{tag}.json")),||{
                let path=d.path().join(format!("map-{tag}.nw"));let db=ProjectDatabase::open(&path).unwrap();
                let page=db.create_page("QA Рукопись",PageKind::Page,None).unwrap();
                db.update_page(page,&PagePatch{content:Some("<p>Не изменять рукопись.</p>".into()),..Default::default()}).unwrap();
                let mut map=MapData::default();
                let a=map.add_marker("Башня QA","location",100.,180.);let b=map.add_marker("Порт QA","location",450.,180.);let c=map.add_marker("Лагерь QA","event",300.,410.);
                assert!(map.set_marker_color(&a,"#123456"));
                let route=map.add_connection(&a,&b,"Тропа QA").unwrap();let other_route=map.add_connection(&b,&c,"Не трогать").unwrap();
                assert!(map.set_connection_color(&route,"#112233"));map.connections[0]["future_route"]=json!({"keep":[17,true]});
                map.add_drawing(&[(12.125,30.125),(44.25,34.75)]);map.drawings[0]["future_ink"]=json!(["keep",17]);
                let mut expected=map.to_value();expected["future_root"]=json!({"opaque":[false,7]});expected["markers"][2]["future_marker"]=json!({"keep":6});
                let (file,suffix)=db.create_map_file_verified(None,Some(expected.clone())).unwrap();let key=format!("{}{}",craftistory_core::map_model::SETTING_KEY,suffix);
                let mut second=expected.clone();second["markers"][0]["title"]=json!("Другая карта");
                let (other_file,other_suffix)=db.create_map_file_verified(None,None).unwrap();
                let other_key=format!("{}{}",craftistory_core::map_model::SETTING_KEY,other_suffix);
                db.set_project_setting(&other_key,&second).unwrap();let other_original=db.get_project_setting_raw(&other_key).unwrap();
                let original_pages=db.list_pages().unwrap();let original_page=db.get_page(page).unwrap().unwrap();
                let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let send=|app:&mut App,m:Message|{let _=app.update(m);};
                send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());send(&mut app,Message::WindowResized(win,size.width,size.height));app.show_pages=true;app.show_world=true;
                app.settings.detached_panels.clear();app.settings.detached_group_open=false;
                send(&mut app,Message::SetToolPosition("top".into()));send(&mut app,Message::Tool(if size.width>1500.{Tool::SetDark}else{Tool::SetLight}));send(&mut app,Message::TreeSelect(file));
                assert_eq!(app.active_map_file,Some(file));assert!(app.map_reselect_is_current());app.map_zoom=1.;app.map_offset=(0.,0.);app.map_labels_visible=true;
                let viewport=Rectangle::with_size(size);let mut tree=Tree::empty();let mut cb=LocalClipboard::default();
                let software=||Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
                let draw=|app:&App,tree:&mut Tree,stage:Option<&str>|{
                    let el=app.main_view();tree.diff(el.as_widget());let mut r=software();let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let theme=app.theme();let palette=theme.extended_palette();
                    el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
                    let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
                    for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                        let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|line|line.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                        if let(Some(name),Some(bounds))=(name,t.visible_bounds()){labels.push((name,bounds*item.transformation()));}
                    }}}
                    if let(Some(stage),Some(dir))=(stage,std::env::var_os("WW_MAP_KEY_FRAMES")){
                        let(w,h)=(size.width as u32,size.height as u32);let mut pic=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
                        let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
                        skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
                        pic.save_png(PathBuf::from(dir).join(format!("{tag}-{stage}.png"))).unwrap();
                    }
                    labels
                };
                let native=|app:&mut App,tree:&mut Tree,cb:&mut LocalClipboard,at:Point,event:Event|{
                    let mut view=app.main_view();tree.diff(view.as_widget());let r=software();let node=view.as_widget().layout(tree,&r,&layout::Limits::new(size,size));
                    let mut out=vec![];let mut sh=Shell::new(&mut out);
                    let status=view.as_widget_mut().on_event(tree,event.clone(),Layout::new(&node),mouse::Cursor::Available(at),&r,cb,&mut sh,&viewport);
                    drop(sh);drop(view);
                    for m in out.iter().cloned(){send(app,m);}
                    let relay=App::keyboard_message(&event,status,win);if let Some(m)=relay.clone(){send(app,m);}
                    if let Event::Keyboard(keyboard::Event::ModifiersChanged(mods))=&event {if status==event::Status::Ignored {send(app,Message::ModifiersChanged(win,*mods));}}
                    eprintln!("MAPKEY {tag} {event:?} status={status:?}, native={out:?}, relay={relay:?}");
                    (status,out)
                };
                let click=|app:&mut App,tree:&mut Tree,cb:&mut LocalClipboard,at:Point|{
                    let mut messages=vec![];
                    for ev in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)]{messages.extend(native(app,tree,cb,at,Event::Mouse(ev)).1);}
                    send(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));messages
                };
                let button=|app:&mut App,tree:&mut Tree,cb:&mut LocalClipboard,label:&str|{
                    let labels=draw(app,tree,None);let at=labels.iter().rev().find(|(t,r)|t==label&&r.x>=0.&&r.x+r.width<=size.width&&r.y>=0.&&r.y+r.height<=size.height).unwrap_or_else(||panic!("actual button {label:?}: {labels:?}")).1.center();
                    click(app,tree,cb,at)
                };
                let key_event=|app:&mut App,tree:&mut Tree,cb:&mut LocalClipboard,at:Point,ch:&str,code:keyboard::key::Code,ctrl:bool|{
                    let k=Key::Character(ch.into());let mods=if ctrl{Modifiers::CTRL}else{Modifiers::empty()};
                    native(app,tree,cb,at,Event::Keyboard(keyboard::Event::ModifiersChanged(mods)));
                    let out=native(app,tree,cb,at,Event::Keyboard(keyboard::Event::KeyPressed{key:k.clone(),modified_key:k.clone(),physical_key:keyboard::key::Physical::Code(code),location:keyboard::Location::Standard,modifiers:mods,text:(!ctrl).then(||ch.into())}));
                    native(app,tree,cb,at,Event::Keyboard(keyboard::Event::KeyReleased{key:k,location:keyboard::Location::Standard,modifiers:mods}));
                    native(app,tree,cb,at,Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::empty())));out
                };
                let enter=|app:&mut App,tree:&mut Tree,cb:&mut LocalClipboard,at:Point|{
                    native(app,tree,cb,at,Event::Keyboard(keyboard::Event::KeyPressed{key:Key::Named(Named::Enter),modified_key:Key::Named(Named::Enter),physical_key:keyboard::key::Physical::Code(keyboard::key::Code::Enter),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:None})).1
                };
                let canvas=|app:&App,tree:&mut Tree|{
                    let _=draw(app,tree,None);let sz=app.map_viewport_size();let rects=toolbar_dropdown::tests::geometry(app,tree,size).0;
                    if let Some(r)=rects.iter().copied().find(|r|(r.width-sz.width).abs()<1.&&(r.height-sz.height).abs()<1.&&r.y>90.){return r;}
                    if let Some(r)=rects.iter().copied().find(|r|(r.width-sz.width-205.).abs()<4.&&(r.height-sz.height).abs()<2.&&r.y>90.){return Rectangle::new(Point::new(r.x+if app.guide_docks_left(){r.width-sz.width}else{0.},r.y),sz);}
                    Rectangle::new(Point::new(app.pane_width(PaneKind::Pages).unwrap_or(240.)+1.,148.),sz)
                };
                let select=|app:&mut App,tree:&mut Tree,cb:&mut LocalClipboard,marker:bool|{
                    let r=canvas(app,tree);let model=if marker{Point::new(100.,180.)}else{Point::new(275.,180.)};
                    let at=Point::new(r.x+model.x*app.map_zoom+app.map_offset.0,r.y+model.y*app.map_zoom+app.map_offset.1);
                    let out=click(app,tree,cb,at);
                    if marker{assert!(out.iter().any(|m|matches!(m,Message::MapPress{id,..}if id==&a)),"actual marker press {out:?}");assert_eq!(app.map_selected.as_deref(),Some(a.as_str()));}
                    else{assert!(out.iter().any(|m|matches!(m,Message::MapContextSelectConnection(id)if id==&route)),"actual route click {out:?}");assert_eq!(app.map_connection_selected.as_deref(),Some(route.as_str()));}
                };
                let inspector_field=|app:&App,tree:&mut Tree,value:&str|{
                    let r=canvas(app,tree);let labels=draw(app,tree,None);
                    let (_,r)=labels.iter().rev().find(|(s,b)|s==value&&!r.contains(b.center())&&b.y>140.&&b.y+b.height<size.height-30.).unwrap_or_else(||panic!("actual value {value:?}: {labels:?}"));
                    r.center()
                };
                let verify=|app:&App,expected:&Value|{
                    assert_eq!(app.active_map_file,Some(file));assert_eq!(db.get_project_setting_raw(&other_key).unwrap(),other_original);assert_eq!(db.list_pages().unwrap(),original_pages);
                    assert_eq!(db.get_project_setting(&key).unwrap().as_ref(),Some(expected));
                    assert_eq!(db.get_project_setting_raw(&key).unwrap().as_deref(),Some(serde_json::to_string(expected).unwrap().as_str()));
                    assert_eq!(app.map,MapData::from_value(Some(expected.clone())));assert_eq!(db.get_page(page).unwrap().unwrap(),original_page);
                };
                let value=|app:&App,kind:u8|match kind{0=>app.map_rename_text.clone(),1=>app.map_marker_color_input.clone(),2=>app.map_connection_title.clone(),3=>app.map_connection_color_input.clone(),_=>app.map_marker_search.clone()};
                let mut exercise=|app:&mut App,tree:&mut Tree,cb:&mut LocalClipboard,at:Point,kind:u8,original:&str,target:&str,expected:&Value|{
                    assert_eq!(value(app,kind),original);
                    let before_raw=db.get_project_setting_raw(&key).unwrap();let before_map=app.map.clone();let camera=(app.map_zoom,app.map_offset);let selection=(app.map_selected.clone(),app.map_connection_selected.clone(),app.map_multi.clone());
                    let history=format!("{:?}",app.map_studio.ink_history);let writes=app.project.as_ref().unwrap().db.connection().total_changes();
                    click(app,tree,cb,at);
                    let select=key_event(app,tree,cb,at,"ф",keyboard::key::Code::KeyA,true).0;
                    cb.0=None;let copy=key_event(app,tree,cb,at,"с",keyboard::key::Code::KeyC,true).0;let copied=cb.0.as_deref()==Some(original);
                    let (cut,cut_messages)=key_event(app,tree,cb,at,"ч",keyboard::key::Code::KeyX,true);let cleared=value(app,kind).is_empty();
                    cb.0=Some(target.into());let paste=key_event(app,tree,cb,at,"м",keyboard::key::Code::KeyV,true).0;let pasted=value(app,kind)==target;
                    key_event(app,tree,cb,at,"ф",keyboard::key::Code::KeyA,true);key_event(app,tree,cb,at,"!",keyboard::key::Code::Digit1,false);let replaced=value(app,kind)=="!";
                    let preserved=(app.map_selected.clone(),app.map_connection_selected.clone(),app.map_multi.clone())==selection;
                    eprintln!("MAPFIELD {tag} kind={kind}: select={select:?} copy={copy:?}/{copied} cut={cut:?}/{cleared} paste={paste:?}/{pasted} replace={replaced} selection={preserved} value={:?}",value(app,kind));
                    draw(app,tree,Some(&format!("field-{kind}-ru")));
                    if !(copied&&cleared&&pasted&&replaced&&preserved){defects.push(format!("{tag} map field {kind} local={copied}/{cleared}/{pasted}/{replaced} selection={preserved}"));}
                    // Existing native focused text fields own Ctrl+Z/Y
                    // without an isolated local undo stack; don't relay the
                    // drawing history action while a text input is focused.
                    let before_undo=value(app,kind);
                    let (undo,undo_messages)=key_event(app,tree,cb,at,"я",keyboard::key::Code::KeyZ,true);
                    let (redo,redo_messages)=key_event(app,tree,cb,at,"н",keyboard::key::Code::KeyY,true);
                    eprintln!("MAPFOCUS {tag} kind={kind}: RU Z={undo:?} Y={redo:?} value unchanged={}",value(app,kind)==before_undo);
                    assert_eq!((undo,redo),(event::Status::Captured,event::Status::Captured));
                    assert!(undo_messages.is_empty()&&redo_messages.is_empty());
                    assert_eq!(value(app,kind),before_undo);
                    if kind==1||kind==3{
                        // The intermediate ! is invalid HEX. Actual Enter
                        // invokes the existing validator; nothing stored.
                        let messages=enter(app,tree,cb,at);
                        assert!(messages.iter().any(|m|if kind==1{matches!(m,Message::MapMarkerColorApply(_))}else{matches!(m,Message::MapConnectionColorApply(_))}));
                        assert!(app.status.contains("#RRGGBB"),"actual invalid HEX feedback {}",app.status);assert_eq!(value(app,kind),before_undo);
                    }
                    assert_eq!((app.map_zoom,app.map_offset),camera);assert_eq!(app.map,before_map);assert_eq!(format!("{:?}",app.map_studio.ink_history),history);
                    assert_eq!(db.get_project_setting_raw(&key).unwrap(),before_raw);assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),writes);
                    // Latin positive control and fixture recovery, then leave
                    // the intended final exact clipboard value for real Save.
                    key_event(app,tree,cb,at,"a",keyboard::key::Code::KeyA,true);cb.0=Some(original.into());key_event(app,tree,cb,at,"v",keyboard::key::Code::KeyV,true);assert_eq!(value(app,kind),original);
                    key_event(app,tree,cb,at,"ф",keyboard::key::Code::KeyA,true);cb.0=Some(target.into());key_event(app,tree,cb,at,"м",keyboard::key::Code::KeyV,true);
                    let queued=cut_messages.into_iter().find(|m|matches!(m,Message::MapMarkerColorInput{value,..}|Message::MapConnectionTitleInput{value,..}|Message::MapConnectionColorInput{value,..}if value.is_empty()));
                    if value(app,kind)!=target {key_event(app,tree,cb,at,"a",keyboard::key::Code::KeyA,true);cb.0=Some(target.into());key_event(app,tree,cb,at,"v",keyboard::key::Code::KeyV,true);}
                    assert_eq!(value(app,kind),target);verify(app,expected);
                    assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),writes);
                    queued
                };

                select(&mut app,&mut tree,&mut cb,true);assert!(button(&mut app,&mut tree,&mut cb,"Переименовать…").iter().any(|m|matches!(m,Message::MapScopedAction{action,..}if matches!(action.as_ref(),Message::MapBeginRename(id)if id==&a))));
                let r=canvas(&app,&mut tree);let local=marker_name_bounds(Point::new(100.,180.),r.size());let at=Point::new(r.x+local.center_x(),r.y+local.center_y());
                exercise(&mut app,&mut tree,&mut cb,at,0,"Башня QA","Башня новая",&expected);
                assert!(enter(&mut app,&mut tree,&mut cb,at).iter().any(|m|matches!(m,Message::MapFinishRename{id,blur:false}if id==&a)));
                expected["markers"][0]["title"]=json!("Башня новая");verify(&app,&expected);assert!(app.map_studio.renaming.is_none());
                assert!(button(&mut app,&mut tree,&mut cb,"Оформление").iter().any(|m|matches!(m,Message::MapToggleDetails)));
                let at=inspector_field(&app,&mut tree,"#123456");
                let marker_late=exercise(&mut app,&mut tree,&mut cb,at,1,"#123456","#ABCDEF",&expected);
                assert!(button(&mut app,&mut tree,&mut cb,"Применить").iter().any(|m|matches!(m,Message::MapMarkerColorApply(_))));
                expected["markers"][0]["color"]=json!("#ABCDEF");verify(&app,&expected);
                let m=marker_late.expect("actual native empty marker HEX callback from before Save");send(&mut app,m);assert_eq!(app.map_marker_color_input,"#ABCDEF");assert!(app.status.contains("изменились"));verify(&app,&expected);
                draw(&app,&mut tree,Some("marker-saved"));

                select(&mut app,&mut tree,&mut cb,false);
                let at=inspector_field(&app,&mut tree,"Тропа QA");
                let route_late=exercise(&mut app,&mut tree,&mut cb,at,2,"Тропа QA","Новый путь",&expected);
                assert!(app.route_name_dirty());
                assert!(button(&mut app,&mut tree,&mut cb,"Сохранить имя").iter().any(|m|matches!(m,Message::MapConnectionRename(_))));
                expected["connections"][0]["title"]=json!("Новый путь");verify(&app,&expected);assert!(!app.route_name_dirty());
                let m=route_late.expect("actual native empty route title callback from before Save");send(&mut app,m);assert_eq!(app.map_connection_title,"Новый путь");assert!(app.status.contains("изменились"));verify(&app,&expected);
                if !app.map_studio.details {assert!(button(&mut app,&mut tree,&mut cb,"Цвет маршрута").iter().any(|m|matches!(m,Message::MapToggleDetails)));}
                let at=inspector_field(&app,&mut tree,"#112233");
                let color_late=exercise(&mut app,&mut tree,&mut cb,at,3,"#112233","#C0FFEE",&expected);
                assert!(button(&mut app,&mut tree,&mut cb,"Применить").iter().any(|m|matches!(m,Message::MapConnectionColorApply(_))));
                expected["connections"][0]["color"]=json!("#C0FFEE");verify(&app,&expected);
                let m=color_late.expect("actual native empty route HEX callback from before Save");send(&mut app,m);assert_eq!(app.map_connection_color_input,"#C0FFEE");assert!(app.status.contains("изменились"));verify(&app,&expected);
                draw(&app,&mut tree,Some("route-saved"));

                let (_,m)=toolbar_dropdown::tests::locate(&app,&mut tree,size,false,|r|r.width<=TOOL_BTN+2.&&r.height>=TOOL_BTN-1.,|m|matches!(m,Message::MarkerBrowserToggle));send(&mut app,m);assert!(app.browser_open);
                let at=inspector_field(&app,&mut tree,"Название или тип…");click(&mut app,&mut tree,&mut cb,at);
                cb.0=Some("Башня".into());key_event(&mut app,&mut tree,&mut cb,at,"v",keyboard::key::Code::KeyV,true);assert_eq!(app.map_marker_search,"Башня");
                exercise(&mut app,&mut tree,&mut cb,at,4,"Башня","Порт",&expected);assert!(app.browser_open);
                let area=canvas(&app,&mut tree);let labels=draw(&app,&mut tree,Some("search-filtered"));let at=labels.iter().find(|(s,r)|s=="Порт QA"&&!area.contains(r.center())).unwrap().1.center();
                assert!(click(&mut app,&mut tree,&mut cb,at).iter().any(|m|matches!(m,Message::MarkerPick{id,..}if id==&b)));
                assert_eq!(app.map_selected.as_deref(),Some(b.as_str()));assert!(!app.browser_open);verify(&app,&expected);
                assert_eq!(app.map.connection(&other_route).unwrap()["title"],"Не трогать");
                send(&mut app,Message::TreeSelect(other_file));assert_eq!(db.get_project_setting_raw(&other_key).unwrap(),other_original);
                send(&mut app,Message::TreeSelect(file));verify(&app,&expected);
                draw(&app,&mut tree,Some("reopened"));
                let reopen=ProjectDatabase::open_read_only(&path).unwrap();assert_eq!(reopen.get_project_setting(&key).unwrap(),Some(expected));assert_eq!(reopen.get_project_setting_raw(&other_key).unwrap(),other_original);
            });
        }
        assert!(defects.is_empty(),"actual map Russian clipboard defects: {defects:#?}");
    }

    #[test]
    fn actual_old_map_brush_eraser_and_release_never_retarget_new_atlas(){
        use crate::toolbar_dropdown::tests::{locate,event_at,frame};
        use iced::advanced::widget::Tree;
        let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
            let path=td.path().join("map-owners.nw");let db=ProjectDatabase::open(&path).unwrap();let chapter=db.create_page("Рукопись",PageKind::Page,None).unwrap();
            db.update_page(chapter,&PagePatch{content:Some("<p>Не изменять рукопись</p>".into()),..Default::default()}).unwrap();
            let make_map=|name:&str|{let mut map=MapData::default();let a=map.add_marker(name,"location",100.,100.);let b=map.add_marker("Маршрут","location",200.,150.);map.add_connection(&a,&b,"Сохранить маршрут");map.connections[0]["opaque"]=json!({"keep":[1,2,"данные"]});
                map.drawings.push(json!({"points":[[0.,250.],[1000.,250.]],"width":4.,"color":"#ce3322","opaque":{"keep":true}}));
                map.drawings.push(json!({"points":[[0.,400.],[1000.,400.]],"width":2.,"color":"#224477","opaque":"second"}));map};
            let map_a=make_map("Первая метка");let map_b=make_map("Вторая метка");
            let(a,sa)=db.create_map_file_verified(None,Some(map_a.to_value())).unwrap();let(b,sb)=db.create_map_file_verified(None,None).unwrap();
            let key_a=format!("{}{}",craftistory_core::map_model::SETTING_KEY,sa);let key_b=format!("{}{}",craftistory_core::map_model::SETTING_KEY,sb);let mut b_value=map_b.to_value();b_value["root_opaque"]=json!({"keep":[42,true,"данные"]});db.set_project_setting(&key_b,&b_value).unwrap();
            let original_a=db.get_project_setting_raw(&key_a).unwrap().unwrap();let original_b=db.get_project_setting_raw(&key_b).unwrap().unwrap();let text=db.get_page(chapter).unwrap().unwrap();
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(path.clone());app.show_pages=true;app.show_world=true;
            let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));let _=app.update(Message::SetToolPosition("top".into()));let mut tree=Tree::empty();
            let deliver=|app:&mut App,m|{let _=app.update(m);};
            let open_map=|app:&mut App,tree:&mut Tree,id|{let(_,m)=crate::toolbar_dropdown::tests::workspace_open_context(app,tree,size,id);deliver(app,m);assert_eq!(app.active_map_file,Some(id));assert!(app.map_view);app.map_zoom=1.;app.map_offset=(0.,0.);};
            let trigger=|app:&App,tree:&mut Tree|locate(app,tree,size,false,|r|(r.width-48.).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.map_ink_intent(),Message::MapBrushPalette)).1;
            let open_brush=|app:&mut App,tree:&mut Tree|{let m=if app.map_drawing_mode{locate(app,tree,size,true,|r|(r.width-TOOL_BTN).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.map_ink_intent(),Message::MapPaletteRing)).1}else{trigger(app,tree)};deliver(app,m);deliver(app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
            let eraser=|app:&App,tree:&mut Tree|locate(app,tree,size,true,|r|(r.height-TOOL_BTN).abs()<0.2&&r.width>100.,|m|matches!(m.map_ink_intent(),Message::MapEraserToggle)).1;
            let finish=|app:&App,tree:&mut Tree|locate(app,tree,size,true,|r|(r.width-DRAW_FINISH_W).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.map_ink_intent(),Message::MapScopedAction{action,..}if matches!(action.as_ref(),Message::Tool(Tool::MapSelect)))).1;
            let gesture=|app:&App,tree:&mut Tree,p:Point,e:mouse::Event|{
                let(st,msgs)=event_at(app,tree,size,p,Event::Mouse(e));assert_eq!(st,event::Status::Captured,"native atlas gesture {p:?} {msgs:?}");
                msgs.into_iter().find(|m|matches!(m.map_ink_intent(),Message::MapDrawStart{..}|Message::MapDrawMove{..}|Message::MapEraseFinishAt{..}|Message::MapDrawFinish)).expect("native map ink canvas callback")
            };
            let quick=|app:&App,tree:&mut Tree,rgb|locate(app,tree,size,true,|r|(r.width-24.).abs()<0.2&&(r.height-24.).abs()<0.2,|m|matches!(m.map_ink_intent(),Message::MapQuickColor(v)if *v==rgb)).1;
            let ring=|app:&App,tree:&mut Tree|locate(app,tree,size,true,|r|(r.width-TOOL_BTN).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.map_ink_intent(),Message::MapPaletteRing)).1;
            let width=|app:&App,tree:&mut Tree|locate(app,tree,size,true,|r|r.width>50.&&r.height>8.&&r.height<30.,|m|matches!(m,Message::PaletteAction(_,PaletteAction::MapWidth(_)))).1;
            let clear=|app:&App,tree:&mut Tree|locate(app,tree,size,true,|r|(r.width-TOOL_BTN).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.map_ink_intent(),Message::MapRemovalPropose{removal:MapRemoval::Drawings,..})).1;
            open_map(&mut app,&mut tree,a);let old_trigger=trigger(&app,&mut tree);open_brush(&mut app,&mut tree);let old_finish=finish(&app,&mut tree);
            let old_color=quick(&app,&mut tree,0xE53935);let old_ring=ring(&app,&mut tree);let old_clear=clear(&app,&mut tree);open_brush(&mut app,&mut tree);
            let old_width=width(&app,&mut tree);let old_eraser=eraser(&app,&mut tree);deliver(&mut app,old_eraser.clone());assert!(app.map_studio.erasing);
            let p=Point::new(650.,320.);let q=Point::new(650.,430.);let end=Point::new(810.,580.);
            let m=gesture(&app,&mut tree,p,mouse::Event::ButtonPressed(mouse::Button::Left));let old_begin=m.clone();deliver(&mut app,m);
            let m=gesture(&app,&mut tree,q,mouse::Event::CursorMoved{position:q});let old_move=m.clone();deliver(&mut app,m);
            let old_release=gesture(&app,&mut tree,end,mouse::Event::ButtonReleased(mouse::Button::Left));
            assert_eq!(db.get_project_setting_raw(&key_a).unwrap().as_deref(),Some(original_a.as_str()));
            open_map(&mut app,&mut tree,b);assert!(!app.map_drawing_mode);
            deliver(&mut app,old_trigger);let wrong_trigger=app.map_drawing_mode;
            if !app.map_drawing_mode{open_brush(&mut app,&mut tree);}assert!(app.map_drawing_mode);
            let original_color=app.map_studio.brush_color().into_owned();deliver(&mut app,old_color);deliver(&mut app,old_ring);deliver(&mut app,old_clear);
            assert_eq!(app.map_studio.brush_color(),original_color);assert!(!app.map_studio.brush_palette_open&&app.map_studio.confirm.is_none());
            let old_same_finish=finish(&app,&mut tree);open_brush(&mut app,&mut tree);assert!(app.map_studio.brush_palette_open);
            let original_width=app.map_studio.brush_width();deliver(&mut app,old_width);assert_eq!(app.map_studio.brush_width(),original_width);
            deliver(&mut app,old_same_finish);let wrong_same_finish=!app.map_drawing_mode||!app.map_studio.brush_palette_open;
            if !app.map_drawing_mode{open_brush(&mut app,&mut tree);}if !app.map_studio.brush_palette_open{open_brush(&mut app,&mut tree);}
            deliver(&mut app,old_eraser);let wrong_eraser=app.map_studio.erasing||!app.map_studio.brush_palette_open;
            if app.map_studio.brush_palette_open{let m=eraser(&app,&mut tree);deliver(&mut app,m);}
            assert!(app.map_studio.erasing&&app.map_drawing_mode);
            deliver(&mut app,old_finish);let wrong_finish=!app.map_drawing_mode;assert!(!wrong_finish,"existing cross-atlas Finish scope");
            // Gradient picker does not silently switch away from the eraser.
            let m=ring(&app,&mut tree);deliver(&mut app,m);assert!(app.map_studio.erasing&&app.map_studio.brush_palette_open);
            deliver(&mut app,Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None));assert!(app.map_studio.erasing&&!app.map_studio.brush_palette_open);
            let p=Point::new(700.,325.);let q=Point::new(700.,455.);let end=Point::new(700.,470.);
            let m=gesture(&app,&mut tree,p,mouse::Event::ButtonPressed(mouse::Button::Left));
            let Message::MapDrawStart{x,y}=m.map_ink_intent()else{panic!("actual model origin")};let origin=Point::new(p.x-*x as f32,p.y-*y as f32);deliver(&mut app,m);
            let m=gesture(&app,&mut tree,q,mouse::Event::CursorMoved{position:q});deliver(&mut app,m);
            let draft=app.map_drawing_points.clone();let preview=app.map_studio.eraser_preview.as_ref().unwrap();
            let fragments=preview.fragments(0).expect("native sweep intersects only first stroke").to_vec();assert_eq!(fragments.len(),2);assert!(preview.fragments(1).is_none());
            let mut expected=fragments;expected.push(map_b.drawings[1].clone());
            let writes=app.project.as_ref().unwrap().db.connection().total_changes();
            deliver(&mut app,old_begin);deliver(&mut app,old_move);assert_eq!(app.map_drawing_points,draft);
            deliver(&mut app,old_release);let wrong_release=db.get_project_setting_raw(&key_b).unwrap().as_deref()!=Some(original_b.as_str())||app.map_drawing_points!=draft;
            assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),writes);
            frame(&app,&mut tree,size,1.,"old-atlas-release-over-fresh-eraser");
            if !wrong_release{let m=gesture(&app,&mut tree,end,mouse::Event::ButtonReleased(mouse::Button::Left));deliver(&mut app,m);}
            assert_eq!(db.get_project_setting_raw(&key_a).unwrap().as_deref(),Some(original_a.as_str()));assert_eq!(db.get_page(chapter).unwrap().unwrap(),text);
            eprintln!("old atlas native brush trigger retarget={wrong_trigger}, palette eraser retarget={wrong_eraser}, cross-atlas Finish retarget={wrong_finish}, Finish before new palette retarget={wrong_same_finish}, canvas release retarget={wrong_release}");
            assert!(!wrong_trigger&&!wrong_eraser&&!wrong_finish&&!wrong_same_finish&&!wrong_release,"old map drawing action escaped its original atlas/gesture");
            assert_eq!(app.map.drawings,expected);let erased=db.get_project_setting_raw(&key_b).unwrap().unwrap();
            let mut expected_value=b_value.clone();expected_value["drawings"]=json!(expected);assert_eq!(serde_json::from_str::<Value>(&erased).unwrap(),expected_value);
            frame(&app,&mut tree,size,1.,"native-map-local-erase-committed");
            crate::toolbar_dropdown::tests::actual_history_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyZ,"я",Modifiers::CTRL);assert_eq!(db.get_project_setting_raw(&key_b).unwrap().as_deref(),Some(original_b.as_str()));
            crate::toolbar_dropdown::tests::actual_history_key(&mut app,&mut tree,size,win,keyboard::key::Code::KeyY,"н",Modifiers::CTRL);assert_eq!(db.get_project_setting_raw(&key_b).unwrap().as_deref(),Some(erased.as_str()));
            // The currently painted pencil strip and same-atlas new physical
            // gesture have their own scope; a previous completed release
            // must not commit the next stroke early.
            let(_,m)=locate(&app,&mut tree,size,true,|r|(r.width-TOOL_BTN).abs()<0.2&&(r.height-TOOL_BTN).abs()<0.2,|m|matches!(m.map_ink_intent(),Message::MapScopedAction{action,..}if matches!(action.as_ref(),Message::MapAdjacentTool(false))));deliver(&mut app,m);assert!(app.map_drawing_mode&&!app.map_studio.erasing);
            // Actual new swatch, dedicated color ring and width slider.
            let m=quick(&app,&mut tree,0x3975B7);deliver(&mut app,m);assert_eq!(app.map_studio.brush_color(),"#3975b7");
            let m=ring(&app,&mut tree);deliver(&mut app,m);deliver(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));assert!(app.map_studio.brush_palette_open);
            let m=width(&app,&mut tree);let Message::PaletteAction(_,PaletteAction::MapWidth(expected_width))=&m else{panic!()};let expected_width=*expected_width;
            deliver(&mut app,m);assert_eq!(app.map_studio.brush_width(),expected_width);assert_ne!(expected_width,4.);
            let _=crate::toolbar_dropdown::tests::raster(&app,&mut tree,size,1.);frame(&app,&mut tree,size,1.,"native-map-ring-width");
            deliver(&mut app,Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None));assert!(!app.map_studio.brush_palette_open);
            let p=Point::new(550.,500.);let q=Point::new(590.,525.);
            let m=gesture(&app,&mut tree,p,mouse::Event::ButtonPressed(mouse::Button::Left));deliver(&mut app,m);let m=gesture(&app,&mut tree,q,mouse::Event::CursorMoved{position:q});deliver(&mut app,m);
            let first_points=app.map_drawing_points.clone();let first_color=app.map_studio.brush_color().into_owned();
            let m=gesture(&app,&mut tree,q,mouse::Event::ButtonReleased(mouse::Button::Left));let old_pencil_release=m.clone();deliver(&mut app,m);
            let first_raw=db.get_project_setting_raw(&key_b).unwrap().unwrap();let last=app.map.drawings.last().unwrap();
            assert_eq!(last["points"],json!(first_points.iter().map(|&(x,y)|[x,y]).collect::<Vec<_>>()));assert_eq!(last["color"],json!(first_color));assert_eq!(drawing_width(last),expected_width as f64);
            let p=Point::new(800.,500.);let q=Point::new(840.,535.);
            let m=gesture(&app,&mut tree,p,mouse::Event::ButtonPressed(mouse::Button::Left));deliver(&mut app,m);let m=gesture(&app,&mut tree,q,mouse::Event::CursorMoved{position:q});deliver(&mut app,m);
            let points=app.map_drawing_points.clone();deliver(&mut app,old_pencil_release);assert_eq!(app.map_drawing_points,points);assert_eq!(db.get_project_setting_raw(&key_b).unwrap().as_deref(),Some(first_raw.as_str()));
            let m=gesture(&app,&mut tree,q,mouse::Event::ButtonReleased(mouse::Button::Left));deliver(&mut app,m);assert_eq!(app.map.drawings.last().unwrap()["points"],json!(points.iter().map(|&(x,y)|[x,y]).collect::<Vec<_>>()));
            let final_raw=db.get_project_setting_raw(&key_b).unwrap().unwrap();let mut persisted:Value=serde_json::from_str(&final_raw).unwrap();let mut expected_root=b_value.clone();persisted.as_object_mut().unwrap().remove("drawings");expected_root.as_object_mut().unwrap().remove("drawings");assert_eq!(persisted,expected_root);
            let m=finish(&app,&mut tree);deliver(&mut app,m);assert!(!app.map_drawing_mode);
            // Real map selection still wins over drawing after Finish;
            // current marker and route remain usable and untouched.
            let marker=&map_b.markers[0];let mp=Point::new(origin.x+marker.x as f32,origin.y+marker.y as f32);
            let(_,msgs)=event_at(&app,&mut tree,size,mp,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));let m=msgs.into_iter().find(|m|matches!(m,Message::MapPress{id,..}if id==&marker.id)).expect("native current marker selection");deliver(&mut app,m);
            let(_,msgs)=event_at(&app,&mut tree,size,mp,Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));for m in msgs{deliver(&mut app,m);}assert_eq!(app.map_selected.as_deref(),Some(marker.id.as_str()));
            let rp=Point::new(origin.x+150.,origin.y+125.);let(_,msgs)=event_at(&app,&mut tree,size,rp,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));let m=msgs.into_iter().find(|m|matches!(m,Message::MapContextSelectConnection(_))).expect("native current route selection");deliver(&mut app,m);assert_eq!(app.map_connection_selected.as_deref(),map_b.connections[0]["id"].as_str());
            assert_eq!(db.get_project_setting_raw(&key_b).unwrap().as_deref(),Some(final_raw.as_str()));
            frame(&app,&mut tree,size,1.,"native-map-marker-route-after-finish");
            open_map(&mut app,&mut tree,a);open_map(&mut app,&mut tree,b);assert!(!app.map_drawing_mode);
            let reopened=ProjectDatabase::open(&path).unwrap();assert_eq!(reopened.get_project_setting_raw(&key_a).unwrap().as_deref(),Some(original_a.as_str()));assert_eq!(reopened.get_project_setting_raw(&key_b).unwrap().as_deref(),Some(final_raw.as_str()));assert_eq!(reopened.get_page(chapter).unwrap().unwrap(),text);
        });
    }

    #[test]
    fn actual_long_marker_browser_and_cluster_rows_compact_exact_search_scroll(){
        use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let (_dir,mut app)=project();
        let name="Очень длинное название северного места ".repeat(5);
        let add=|app:&mut App,title:&str,id:&str,x:f64,y:f64|{
            app.map.add_marker(title,"location",x,y);app.map.markers.last_mut().unwrap().id=id.into();id.to_owned()
        };
        let a=add(&mut app,&format!("{name}Альфа"),"long-a-abcdef",150.,180.);
        let b=add(&mut app,&format!("{name}Альфа"),"long-b-abcdef",150.,180.);
        let c=add(&mut app,&format!("{name}Бета"),"long-c-abcdef",150.,180.);
        let short=add(&mut app,"Якорь","short",400.,360.);
        let mut last=String::new();for n in 0..30 {last=add(&mut app,&format!("Шкаф {n:02}"),&format!("short-{n:02}"),400.,180.);}
        let route=app.map.add_connection(&a,&short,"Тропа").unwrap();app.map.connections[0]["legacy"]=json!(17);
        app.map.add_drawing(&[(20.,20.),(40.,40.)]);assert!(app.save_map());let original=app.map.clone();
        let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
        let _=app.update(Message::WindowResized(win,size.width,size.height));
        app.settings.detached_panels.clear();app.settings.detached_group_open=false;
        app.map_zoom=1.;app.map_offset=(0.,0.);app.map_labels_visible=true;
        let settle=|a:&mut App|{let _=a.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
        let software=||Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let mut tree=Tree::empty();
        let capture=|app:&App,tree:&mut Tree,stage:Option<&str>|{
            let mut el=app.main_view();tree.diff(el.as_widget());let mut r=software();let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let l=Layout::new(&node);
            let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
            el.as_widget().draw(tree,&mut r,&theme,&style,l,mouse::Cursor::Unavailable,&viewport);
            let Renderer::Secondary(mut skia)=r else{panic!()};let mut actual=vec![];
            for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                if let(Some(name),Some(bounds))=(name,t.visible_bounds()){actual.push((name,bounds*item.transformation()));}
            }}}
            if let (Some(stage),Some(dir))=(stage,std::env::var_os("WW_MAP_BROWSER_LONG_FRAMES")){
                let mut pic=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();
                let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);
                skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
                for pixel in pic.data_mut().chunks_exact_mut(4){pixel.swap(0,2);}
                pic.save_png(PathBuf::from(dir).join(format!("{stage}.png"))).unwrap();
            }
            actual
        };
        let dispatch=|app:&App,tree:&mut Tree,at:Point,event:Event|{
            let mut el=app.main_view();tree.diff(el.as_widget());let r=software();let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let l=Layout::new(&node);
            let mut messages=vec![];let mut cb=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
            let status=el.as_widget_mut().on_event(tree,event,l,mouse::Cursor::Available(at),&r,&mut cb,&mut shell,&viewport);drop(shell);(status,messages)
        };
        let click=|app:&App,tree:&mut Tree,at:Point|toolbar_dropdown::tests::click(app,tree,size,at);
        let apply=|app:&mut App,messages:Vec<Message>|{for m in messages{let _=app.update(m);}settle(app);};
        let find=|actual:&[(String,Rectangle)],label:&str|actual.iter().find(|(s,b)|s==label&&b.x>900.&&b.y>=148.&&b.y+b.height<=761.).unwrap_or_else(||panic!("missing browser control {label}: {actual:?}")).1.center();
        let open=|app:&mut App,tree:&mut Tree|{
            let (_,m)=toolbar_dropdown::tests::locate(app,tree,size,false,|r|r.width<=TOOL_BTN+2.&&r.height>=TOOL_BTN-1.,|m|matches!(m,Message::MarkerBrowserToggle));
            let was=app.browser_open;apply(app,vec![m]);assert_eq!(app.browser_open,!was);
        };
        let cluster=|app:&mut App,large:bool|{
            app.map_selected=None;app.map_multi.clear();app.map_zoom=1.;app.map_offset=(0.,0.);
            // Right-click the actual cluster glyph on the map widget. Use
            // the registered action, never fabricate the member ID list.
            let msg={let mut el=app.map_canvas(Size::new(689.,613.));let mut tree=Tree::new(el.as_widget());let r=software();let sz=Size::new(689.,613.);let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(sz,sz));
                let mut messages=vec![];let mut cb=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
                el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)),Layout::new(&n),mouse::Cursor::Available(Point::new(if large{400.}else{150.},180.)),&r,&mut cb,&mut shell,&Rectangle::with_size(sz));drop(shell);
                messages.into_iter().find(|m|matches!(m,Message::MapContextAt{menu:CtxMenu::MapCluster(ids),..}if ids.len()==if large{30}else{3})).expect("actual cluster context click")};
            let msg=match msg{Message::MapContextAt{menu,..}=>Message::MapContextAt{menu,screen:if large{Point::new(1390.,730.)}else{Point::new(391.,327.)}},_=>unreachable!()};
            apply(app,vec![msg]);assert!(matches!(&app.ctx,Some(CtxMenu::MapCluster(ids)) if ids.len()==if large{30}else{3}));
        };
        for (dark,tag) in [(true,"dark"),(false,"light")]{
            let _=app.update(Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
            if app.browser_open{open(&mut app,&mut tree);}open(&mut app,&mut tree);
            if !app.map_marker_search.is_empty(){let labels=capture(&app,&mut tree,None);let msgs=click(&app,&mut tree,find(&labels,"Очистить"));assert!(msgs.iter().any(|m|matches!(m,Message::MapMarkerSearchClear)));apply(&mut app,msgs);assert!(app.map_marker_search.is_empty());}
            let initial=capture(&app,&mut tree,Some(&format!("{tag}-browser")));
            eprintln!("{tag} browser actual long rows {:?}",initial.iter().filter(|(s,b)|s.contains('…')&&b.x>900.).collect::<Vec<_>>());
            // Right scrollbar no longer covers the row's arrow; all three
            // long names and the first short name are simultaneously visible.
            assert!(initial.iter().any(|(s,r)|s=="Шкаф 00"&&r.x>900.&&r.y+r.height<440.));
            assert!(initial.iter().filter(|(s,r)|s=="›"&&r.x>900.&&r.x<1130.).all(|(_,r)|r.x+r.width<1107.));
            let search=find(&initial,"Название или тип…");let msgs=click(&app,&mut tree,search);apply(&mut app,msgs);
            let enter=|app:&mut App,tree:&mut Tree,value:&str|{
                for ch in value.chars(){let c=ch.to_string();let key=Key::Character(c.clone().into());
                    let (_,msgs)=dispatch(app,tree,search,Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(keyboard::key::Code::KeyU),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:Some(c.into())}));
                    assert!(msgs.iter().any(|m|matches!(m,Message::MapMarkerSearchInput(_))),"native search input {msgs:?}");apply(app,msgs);
                }
                assert_eq!(app.map_marker_search,value);
            };
            enter(&mut app,&mut tree,"Альфа");let filtered=capture(&app,&mut tree,Some(&format!("{tag}-filter-alpha")));
            assert!(filtered.iter().any(|(s,_)|s.starts_with("Поиск мест · 2 из")));
            // The exact rendered title is a bounded label, not a row ID.
            let mut rows:Vec<_>=filtered.iter().filter(|(s,b)|s.contains("Альфа")&&s.contains("abcdef")&&b.x>900.).collect();rows.sort_by(|x,y|x.1.y.total_cmp(&y.1.y));
            assert_eq!(rows.len(),2,"both long duplicate rows must fit simultaneously: {filtered:?}");
            assert_ne!(rows[0].0,rows[1].0);assert!(rows.iter().all(|(s,r)|r.height<22.&&board_cards::label_width(s,FONT_UI,false)<=132.));
            assert!(rows[1].1.y-rows[0].1.y<60.,"rows must not wrap or hide the second marker");
            let at=rows.iter().find(|(s,_)|s.contains("b-abcdef")).unwrap().1.center();
            let queued=click(&app,&mut tree,at).into_iter().find(|m|matches!(m,Message::MarkerPick{id,..}if id==&b)).expect("actual duplicate row exact ID");
            let camera=(app.map_zoom,app.map_offset);let prev=app.map_selected.clone();open(&mut app,&mut tree);assert!(!app.browser_open);
            apply(&mut app,vec![queued.clone()]);assert_eq!(app.map_selected,prev);assert_eq!((app.map_zoom,app.map_offset),camera);
            open(&mut app,&mut tree);apply(&mut app,vec![queued]);assert!(app.browser_open);assert_eq!(app.map_selected,prev);
            let initial=capture(&app,&mut tree,None);let search=find(&initial,"Название или тип…");let msgs=click(&app,&mut tree,search);apply(&mut app,msgs);
            // Hidden distinguishing suffix remains searchable, not merely the clipped text.
            enter(&mut app,&mut tree,"Бета");let filtered=capture(&app,&mut tree,Some(&format!("{tag}-filter-beta")));
            assert!(filtered.iter().any(|(s,_)|s.starts_with("Поиск мест · 1 из")));
            let (_,r)=filtered.iter().find(|(s,r)|s.contains("Бета")&&s.contains('…')&&r.x>900.).expect("visible distinct Beta row");
            let pick=click(&app,&mut tree,r.center()).into_iter().find(|m|matches!(m,Message::MarkerPick{id,..}if id==&c)).expect("exact Beta row");apply(&mut app,vec![pick]);assert_eq!(app.map_selected.as_deref(),Some(c.as_str()));assert!(!app.browser_open);
            let marker=app.map.marker(&c).unwrap();let vp=app.map_viewport_size();assert_eq!(app.map_offset,(vp.width*0.5-marker.x as f32*app.map_zoom,vp.height*0.5-marker.y as f32*app.map_zoom));
            cluster(&mut app,false);
            let entries=capture(&app,&mut tree,Some(&format!("{tag}-cluster")));
            let mut cluster_rows:Vec<_>=entries.iter().filter(|(s,r)|s.contains('…')&&(s.ends_with("Бета")||s.contains("Альфа"))&&r.x>391.&&r.x<860.).collect();cluster_rows.sort_by(|x,y|x.1.y.total_cmp(&y.1.y));
            eprintln!("{tag} cluster compact rows {cluster_rows:?}");assert_eq!(cluster_rows.len(),3,"all three cluster marker rows visible at once");assert!(cluster_rows.iter().all(|(s,r)|r.height<22.&&board_cards::label_width(s,FONT_UI,false)<=324.));
            assert!(cluster_rows[2].1.y-cluster_rows[0].1.y<70.);
            let at=cluster_rows.iter().find(|(s,_)|s.contains("b-abcdef")).unwrap().1.center();
            let queued=click(&app,&mut tree,at).into_iter().find(|m|matches!(m,Message::MapScopedAction{action,..}if matches!(action.as_ref(),Message::MapContextSelect(id)if id==&b))).expect("actual cluster member exact ID");
            let _=app.update(Message::CtxClose);settle(&mut app);apply(&mut app,vec![queued]);assert!(app.map_selected.is_none());
            cluster(&mut app,false);let entries=capture(&app,&mut tree,None);let at=entries.iter().find(|(s,r)|s.contains("a-abcdef")&&r.x>391.&&r.x<860.).unwrap().1.center();
            let pick=click(&app,&mut tree,at).into_iter().find(|m|matches!(m,Message::MapScopedAction{action,..}if matches!(action.as_ref(),Message::MapContextSelect(id)if id==&a))).unwrap();apply(&mut app,vec![pick]);assert_eq!(app.map_selected.as_deref(),Some(a.as_str()));assert!(app.ctx.is_none());
            cluster(&mut app,true);let entries=capture(&app,&mut tree,Some(&format!("{tag}-large-cluster")));
            let at=entries.iter().find(|(s,r)|s=="Шкаф 00"&&r.x>1000.).unwrap().1.center();
            assert!(!entries.iter().any(|(s,r)|s=="Шкаф 29"&&r.x>1000.&&r.y+r.height<=size.height));
            for _ in 0..8{let (_,msgs)=dispatch(&app,&mut tree,at,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Lines{x:0.,y:-5.}}));apply(&mut app,msgs);}
            let entries=capture(&app,&mut tree,Some(&format!("{tag}-large-scroll")));
            let (_,r)=entries.iter().find(|(s,r)|s=="Шкаф 29"&&r.x>1000.&&r.y+r.height<=size.height).expect("last large cluster row reachable by scrolling");
            let pick=click(&app,&mut tree,r.center()).into_iter().find(|m|matches!(m,Message::MapScopedAction{action,..}if matches!(action.as_ref(),Message::MapContextSelect(id)if id==&last))).expect("actual scrolled final row exact member");apply(&mut app,vec![pick]);assert_eq!(app.map_selected.as_deref(),Some(last.as_str()));assert!(app.ctx.is_none());
            assert_eq!(app.map,original);assert_eq!(MapData::load(&app.project.as_ref().unwrap().db).unwrap(),original);assert_eq!(app.map.connection(&route),original.connection(&route));assert_eq!(app.map.marker(&short),original.marker(&short));
            // Reset camera so the next theme reproduces the same real cluster.
            app.map_selected=None;app.map_multi.clear();app.map_zoom=1.;app.map_offset=(0.,0.);tree=Tree::empty();
        }
    }

    // The full suite can leave different dock widths/open panes in settings.
    // These are actual painted inspector labels, whose column has 10px
    // padding inside the 205px side panel. Never assume an absolute x.
    fn painted_map_inspector(labels:&[(String,Rectangle)],size:Size)->Rectangle{
        let (_,heading)=labels.iter().find(|(s,r)|
            matches!(s.as_str(),"ВЫБРАННАЯ МЕТКА"|"ВЫБРАННЫЙ МАРШРУТ"|"КАРТА МИРА")
                &&r.width.is_finite()&&r.height.is_finite()&&r.y>90.)
            .unwrap_or_else(||panic!("actual inspector header missing: {labels:?}"));
        let left=heading.x-10.;
        let panel=Rectangle::new(Point::new(left,0.),Size::new(tool_guide::GUIDE_WIDTH,size.height));
        assert!(panel.x>=0.&&panel.x+panel.width<=size.width+0.1&&panel.contains(heading.center()),"painted inspector {panel:?}, header {heading:?}");
        panel
    }
    fn inside_painted_inspector(panel:Rectangle,b:Rectangle)->bool{
        b.width.is_finite()&&b.height.is_finite()&&b.x>=panel.x&&b.x+b.width<=panel.x+panel.width+0.1
    }
    // A Responsive may expose its outer dock rather than the nested canvas
    // through layout traversal. Combine actual painted panel x with the
    // actual canvas viewport to identify either representation.
    fn painted_map_canvas(app:&App,tree:&mut iced::advanced::widget::Tree,size:Size,labels:&[(String,Rectangle)])->Rectangle{
        let panel=painted_map_inspector(labels,size);
        let s=app.map_viewport_size();
        let x=if app.guide_docks_left(){panel.x+panel.width}else{panel.x-s.width};
        let outer_x=x.min(panel.x);
        let rects=toolbar_dropdown::tests::geometry(app,tree,size).0;
        if let Some(r)=rects.iter().copied().find(|r|(r.x-x).abs()<2.&&(r.width-s.width).abs()<2.&&(r.height-s.height).abs()<2.&&r.y>90.){
            return r;
        }
        if let Some(r)=rects.iter().copied().find(|r|(r.x-outer_x).abs()<2.&&(r.width-s.width-panel.width).abs()<4.&&(r.height-s.height).abs()<2.&&r.y>90.){
            return Rectangle::new(Point::new(x,r.y),s);
        }
        // Some Responsive trees hide nested layout entirely. The selected
        // marker in this fixture has no image, so its real canvas glyph
        // gives a measured origin in the same TinySkia paint coordinates.
        let marker=app.map_selected.as_deref().and_then(|id|app.map.marker(id)).expect("selected marker for painted canvas");
        assert!(marker.image_path.is_empty());
        let scale=app.map_zoom.clamp(0.6,1.6);
        let glyph=t(match marker.kind.as_str(){"character"=>UiKey::MapGlyphCharacter,"event"=>UiKey::MapGlyphEvent,"item"=>UiKey::MapGlyphItem,"organization"=>UiKey::MapGlyphOrganization,_=>UiKey::MapGlyphPlace});
        let local_x=marker.x as f32*app.map_zoom+app.map_offset.0-3.5*scale;
        let local_y=marker.y as f32*app.map_zoom+app.map_offset.1-6.5*scale;
        let (_,paint)=labels.iter().find(|(label,r)|label==glyph&&(r.x-x-local_x).abs()<2.&&r.y.is_finite())
            .unwrap_or_else(||panic!("painted map canvas not found: panel={panel:?}, viewport={s:?}, geometry={rects:?}, labels={labels:?}"));
        let canvas=Rectangle::new(Point::new(paint.x-local_x,paint.y-local_y),s);
        assert!(canvas.y>90.&&canvas.y+canvas.height<=size.height+1.);
        canvas
    }

    #[test]
    fn actual_marker_inspector_long_heading_stays_compact_and_retains_full_rename_scope(){
        use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let (_dir,mut app)=project();
        let prefix="Очень длинное название северного места ".repeat(5);
        let title_a=format!("{prefix}Альфа");let title_b=format!("{prefix}Бета");
        let a=app.map.add_marker(&title_a,"location",100.,180.);
        let b=app.map.add_marker(&title_b,"character",250.,180.);
        let c=app.map.add_marker("Край","event",400.,180.);
        let route=app.map.add_connection(&a,&c,"Тропа").unwrap();
        assert!(app.save_map());let original=app.map.clone();
        let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
        let _=app.update(Message::WindowResized(win,size.width,size.height));
        app.settings.detached_panels.clear();app.settings.detached_group_open=false;
        app.map_zoom=1.;app.map_offset=(0.,0.);app.map_labels_visible=true;
        let settle=|a:&mut App|{let _=a.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
        let software=||Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let mut tree=Tree::empty();
        let labels=|r:&mut Renderer|{
            let Renderer::Secondary(skia)=r else{panic!()};let mut out=Vec::new();
            for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                if let(Some(name),Some(bounds))=(name,t.visible_bounds()){out.push((name,bounds*item.transformation()));}
            }}}
            out
        };
        let draw=|app:&App,tree:&mut Tree,hover:Option<Point>,stage:Option<&str>|{
            let mut el=app.main_view();tree.diff(el.as_widget());let mut r=software();let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let l=Layout::new(&node);
            let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
            let cursor=hover.map(mouse::Cursor::Available).unwrap_or(mouse::Cursor::Unavailable);
            el.as_widget().draw(tree,&mut r,&theme,&style,l,cursor,&viewport);
            if hover.is_some(){
                let mut overlay=el.as_widget_mut().overlay(tree,l,&r,iced::Vector::ZERO).expect("passive title tooltip");
                let n=overlay.layout(&r,size);overlay.draw(&mut r,&theme,&style,Layout::new(&n),cursor);
            }
            let actual=labels(&mut r);
            if let (Some(stage),Some(dir))=(stage,std::env::var_os("WW_MAP_INSPECTOR_FRAMES")){
                let Renderer::Secondary(mut skia)=r else{panic!()};let mut pic=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();
                let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);
                skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
                for pixel in pic.data_mut().chunks_exact_mut(4){pixel.swap(0,2);}
                pic.save_png(PathBuf::from(dir).join(format!("{stage}.png"))).unwrap();
            }
            actual
        };
        let dispatch=|app:&App,tree:&mut Tree,at:Point,event:Event|{
            let mut el=app.main_view();tree.diff(el.as_widget());let r=software();let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let l=Layout::new(&node);
            let mut messages=vec![];let mut cb=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
            let status=el.as_widget_mut().on_event(tree,event,l,mouse::Cursor::Available(at),&r,&mut cb,&mut shell,&viewport);drop(shell);(status,messages)
        };
        let select=|app:&mut App,id:&str,x:f32|{
            let msg={let mut el=app.map_canvas(Size::new(689.,613.));let mut tree=Tree::new(el.as_widget());let r=software();let sz=Size::new(689.,613.);let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(sz,sz));
                let mut messages=vec![];let mut cb=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
                el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),Layout::new(&n),mouse::Cursor::Available(Point::new(x,180.)),&r,&mut cb,&mut shell,&Rectangle::with_size(sz));drop(shell);
                messages.into_iter().find(|m|matches!(m,Message::MapPress{id:i,..}if i==id)).expect("actual marker click")};
            let _=app.update(msg);let _=app.update(Message::MapRelease);settle(app);assert_eq!(app.map_selected.as_deref(),Some(id));
        };
        let pt=|actual:&[(String,Rectangle)],name:&str|{let panel=painted_map_inspector(actual,size);actual.iter().find(|(s,b)|s==name&&inside_painted_inspector(panel,*b)&&b.y+b.height<=761.).unwrap_or_else(||panic!("missing inspector control {name}: {actual:?}")).1.center()};
        let click=|app:&App,tree:&mut Tree,at:Point|toolbar_dropdown::tests::click(app,tree,size,at);
        let apply=|app:&mut App,messages:Vec<Message>|{for m in messages{let _=app.update(m);}settle(app);};
        let key=|key:Key,code:keyboard::key::Code,mods:Modifiers,typed:Option<&str>|Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,
            physical_key:keyboard::key::Physical::Code(code),location:keyboard::Location::Standard,modifiers:mods,text:typed.map(Into::into)});
        let enter=|app:&mut App,tree:&mut Tree,at:Point,value:&str,save:bool,id:&str|{
            apply(app,click(app,tree,at));
            apply(app,dispatch(app,tree,at,Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::CTRL))).1);
            apply(app,dispatch(app,tree,at,key(Key::Character("a".into()),keyboard::key::Code::KeyA,Modifiers::CTRL,None)).1);
            apply(app,dispatch(app,tree,at,Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::empty()))).1);
            for ch in value.chars(){let c=ch.to_string();let (_,m)=dispatch(app,tree,at,key(Key::Character(c.clone().into()),keyboard::key::Code::KeyU,Modifiers::empty(),Some(&c)));
                assert!(m.iter().any(|m|matches!(m,Message::MapRenameInput{id:i,..}if i==id)),"actual inline typing must emit scoped name input {m:?}");apply(app,m);}
            assert_eq!(app.map_rename_text,value);
            if save {let (_,m)=dispatch(app,tree,at,key(Key::Named(Named::Enter),keyboard::key::Code::Enter,Modifiers::empty(),None));assert!(m.iter().any(|m|matches!(m,Message::MapFinishRename{id:i,blur:false}if i==id)),"actual Enter submit {m:?}");apply(app,m);}
            else {app.on_key(Key::Named(Named::Escape),Modifiers::empty(),None);}
            assert!(app.map_studio.renaming.is_none());
        };
        for (dark,tag) in [(true,"dark"),(false,"light")]{
            let _=app.update(Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
            app.map_studio.details=false;select(&mut app,&c,400.);
            let short=draw(&app,&mut tree,None,Some(&format!("{tag}-short")));
            let short_panel=painted_map_inspector(&short,size);
            let short_heading=short.iter().find(|(s,b)|s=="Край"&&inside_painted_inspector(short_panel,*b)).unwrap().1;
            let short_rename=pt(&short,"Переименовать…");
            let mut stale=None;
            for (id,full,x,suffix) in [(&a,&title_a,100.,"Альфа"),(&b,&title_b,250.,"Бета")]{
                select(&mut app,id,x);
                let actual=draw(&app,&mut tree,None,Some(&format!("{tag}-{suffix}")));
                let panel=painted_map_inspector(&actual,size);
                let (shown,heading)=actual.iter().find(|(s,b)|s.starts_with("Очень")&&s.contains('…')&&s.ends_with(suffix)&&inside_painted_inspector(panel,*b)).unwrap_or_else(||panic!("compact title missing {actual:?}"));
                assert!(heading.height<=24.&&heading.x+board_cards::label_width(shown,18.,false)<=panel.x+panel.width-10.+0.1,"actual title overflow {heading:?}");
                assert!((heading.height-short_heading.height).abs()<0.1);assert!((pt(&actual,"Переименовать…").y-short_rename.y).abs()<0.1);
                for name in ["Соединить с…","Тип метки","Оформление","Удалить метку…"]{let _=pt(&actual,name);}
                eprintln!("{tag} {suffix}: header height {:.1}px, rename y {:.1}, title {shown:?}",heading.height,pt(&actual,"Переименовать…").y);
                let at=heading.center();let (_,m)=dispatch(&app,&mut tree,at,Event::Mouse(mouse::Event::CursorMoved{position:at}));assert!(m.iter().all(|m|!matches!(m,Message::MapScopedAction{..}|Message::MapFinishRename{..})));apply(&mut app,m);
                let hovered=draw(&app,&mut tree,Some(at),Some(&format!("{tag}-hover-{suffix}")));
                assert!(hovered.iter().any(|(s,r)|s==full&&r.width<=360.&&r.x>=0.&&r.x+r.width<=size.width&&r.y>=0.&&r.y+r.height<=size.height),"full tooltip missing {hovered:?}");
                assert_eq!(app.map,original);
                let (_,m)=dispatch(&app,&mut tree,short_rename,Event::Mouse(mouse::Event::CursorMoved{position:short_rename}));apply(&mut app,m);
                let messages=click(&app,&mut tree,pt(&actual,"Переименовать…"));
                let rename=messages.iter().find(|m|matches!(m,Message::MapScopedAction{action,..}if matches!(action.as_ref(),Message::MapBeginRename(i)if i==id))).expect("actual rename action").clone();
                if id==&a{stale=Some(rename.clone());}else{let _=app.update(stale.take().unwrap());assert!(app.map_studio.renaming.is_none());}
                apply(&mut app,messages);assert_eq!(app.map_studio.renaming.as_deref(),Some(id.as_str()));assert_eq!(&app.map_rename_text,full);
                let renaming=draw(&app,&mut tree,None,Some(&format!("{tag}-rename-{suffix}")));
                let canvas=painted_map_canvas(&app,&mut tree,size,&renaming);
                let local=marker_name_bounds(Point::new(x,180.),canvas.size());
                let input=Point::new(canvas.x+local.center_x(),canvas.y+local.center_y());
                enter(&mut app,&mut tree,input,"QA",false,id);
                assert_eq!(app.map,original);assert_eq!(MapData::load(&app.project.as_ref().unwrap().db).unwrap(),original);
            }
            // Every expanded action stays reachable, including scoped type,
            // link, color and delete (the latter only proposes confirmation).
            let actual=draw(&app,&mut tree,None,None);let details=click(&app,&mut tree,pt(&actual,"Оформление"));assert!(details.iter().any(|m|matches!(m,Message::MapToggleDetails)));apply(&mut app,details);
            let expanded=draw(&app,&mut tree,None,Some(&format!("{tag}-expanded")));
            for name in ["Цвет метки","Выбрать картинку…","Применить","По типу","Удалить метку…"]{let _=pt(&expanded,name);}
            let messages=click(&app,&mut tree,pt(&expanded,"Удалить метку…"));assert!(messages.iter().any(|m|matches!(m,Message::MapRemovalPropose{removal:MapRemoval::Markers(ids),..}if ids==&vec![b.clone()])));apply(&mut app,messages);assert!(app.map_studio.confirm.is_some());app.on_key(Key::Named(Named::Escape),Modifiers::empty(),None);assert_eq!(app.map,original);
            let expanded=draw(&app,&mut tree,None,None);let stale=click(&app,&mut tree,pt(&expanded,"Переименовать…")).into_iter().find(|m|matches!(m,Message::MapScopedAction{action,..}if matches!(action.as_ref(),Message::MapBeginRename(_)))).unwrap();
            // Closing the map invalidates the previously painted action.
            let _=app.update(Message::Tool(Tool::Editor));assert!(!app.map_view);let _=app.update(stale);assert!(app.map_studio.renaming.is_none());let _=app.update(Message::Tool(Tool::MapView));assert!(app.map_view);assert_eq!(app.map,original);
        }
        select(&mut app,&b,250.);app.map_studio.details=false;
        let actual=draw(&app,&mut tree,None,None);let rename=click(&app,&mut tree,pt(&actual,"Переименовать…"));apply(&mut app,rename);
        assert_eq!(app.map_rename_text,title_b);let renaming=draw(&app,&mut tree,None,None);
        let canvas=painted_map_canvas(&app,&mut tree,size,&renaming);
        let local=marker_name_bounds(Point::new(250.,180.),canvas.size());
        enter(&mut app,&mut tree,Point::new(canvas.x+local.center_x(),canvas.y+local.center_y()),"QA",true,&b);
        let mut expected=original.clone();expected.rename_marker(&b,"QA");assert_eq!(app.map,expected);assert_eq!(MapData::load(&app.project.as_ref().unwrap().db).unwrap(),expected);assert_eq!(expected.connection(&route),original.connection(&route));
        let reopened=ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();assert_eq!(MapData::load(&reopened).unwrap(),expected);
    }

    #[test]
    fn actual_map_inspector_conflict_cancel_reload_and_retry_keeps_exact_saved_map(){
        use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let (dir,mut app)=project();
        let a=app.map.add_marker("Башня QA","location",100.,180.);
        let b=app.map.add_marker("Порт QA","location",450.,180.);
        let c=app.map.add_marker("Лагерь QA","event",300.,410.);
        let route=app.map.add_connection(&a,&b,"Тропа QA").unwrap();
        let other_route=app.map.add_connection(&b,&c,"Не трогать").unwrap();
        app.map.connections[0]["future_route"]=json!({"keep":[17,true]});
        app.map.add_drawing(&[(12.125,30.125),(44.25,34.75)]);
        let source_bg=dir.path().join("qa-background.png");let source_marker=dir.path().join("qa-marker.png");
        image::RgbaImage::from_pixel(32,16,image::Rgba([30,60,90,255])).save(&source_bg).unwrap();
        image::RgbaImage::from_pixel(16,24,image::Rgba([90,20,55,255])).save(&source_marker).unwrap();
        let db=&app.project.as_ref().unwrap().db;
        let bg=db.add_asset(&source_bg).unwrap();let portrait=db.add_asset(&source_marker).unwrap();
        let paths=[db.resolve_asset_path(&bg),db.resolve_asset_path(&portrait)];
        let asset_bytes=paths.iter().map(|p|std::fs::read(p).unwrap()).collect::<Vec<_>>();
        app.map.set_background_asset(&bg);assert!(app.map.set_marker_image(&c,&portrait));assert!(app.save_map());
        let file=app.active_map_file.unwrap();let db_path=app.project.as_ref().unwrap().db.path().to_path_buf();
        let external=ProjectDatabase::open(&db_path).unwrap();let suffix=app.project.as_ref().unwrap().db.map_suffix();
        external.set_active_map(&suffix);let key=format!("{}{}",craftistory_core::map_model::SETTING_KEY,suffix);
        let mut expected=external.get_project_setting(&key).unwrap().unwrap();
        expected["future_root"]=json!({"opaque":[false,7]});expected["markers"][2]["future_marker"]=json!({"keep":6});
        external.set_project_setting(&key,&expected).unwrap();
        let (other_file,other_suffix)=external.create_map_file_verified(None,None).unwrap();
        let other_key=format!("{}{}",craftistory_core::map_model::SETTING_KEY,other_suffix);
        external.set_project_setting(&other_key,&expected).unwrap();
        let other_original=external.get_project_setting_raw(&other_key).unwrap();
        let pages=external.list_pages().unwrap();
        let win=app.main_window_opening.unwrap();let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
        let send=|app:&mut App,m:Message|{let _=app.update(m);};
        send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,size.width,size.height));
        app.show_pages=true;app.show_world=true;app.settings.detached_panels.clear();app.settings.detached_group_open=false;
        send(&mut app,Message::Tool(Tool::SetDark));send(&mut app,Message::MapReload);
        assert_eq!(app.active_map_file,Some(file));assert_ne!(file,other_file);
        app.map_zoom=1.;app.map_offset=(0.,0.);app.map_labels_visible=true;
        let settle=|app:&mut App|{let _=app.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
        let software=||Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let mut tree=Tree::empty();
        let draw=|app:&App,tree:&mut Tree,stage:Option<&str>|{
            let el=app.main_view();tree.diff(el.as_widget());let mut r=software();let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let theme=app.theme();let palette=theme.extended_palette();
            el.as_widget().draw(tree,&mut r,&theme,&renderer::Style{text_color:palette.background.base.text},Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
            let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
            for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                if let(Some(name),Some(bounds))=(name,t.visible_bounds()){labels.push((name,bounds*item.transformation()));}
            }}}
            if let(Some(stage),Some(dir))=(stage,std::env::var_os("WW_DROPDOWN_FRAME_DIR")){
                let mut pix=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();
                let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);
                skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
                pix.save_png(PathBuf::from(dir).join(format!("{stage}.png"))).unwrap();
            }
            labels
        };
        let dispatch=|app:&App,tree:&mut Tree,at:Point,event:Event|{
            let mut el=app.main_view();tree.diff(el.as_widget());let r=software();let node=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let mut msgs=Vec::new();let mut cb=iced::advanced::clipboard::Null;let mut sh=Shell::new(&mut msgs);
            let status=el.as_widget_mut().on_event(tree,event,Layout::new(&node),mouse::Cursor::Available(at),&r,&mut cb,&mut sh,&viewport);drop(sh);(status,msgs)
        };
        let apply=|app:&mut App,msgs:Vec<Message>|{for m in msgs{send(app,m);}settle(app);};
        let click=|app:&mut App,tree:&mut Tree,at:Point|{let msgs=toolbar_dropdown::tests::click(app,tree,size,at);apply(app,msgs.clone());msgs};
        let canvas=|app:&App,tree:&mut Tree|{
            let _=draw(app,tree,None);let s=app.map_viewport_size();
            let rects=toolbar_dropdown::tests::geometry(app,tree,size).0;
            if let Some(r)=rects.iter().copied().find(|r|(r.width-s.width).abs()<1.&&(r.height-s.height).abs()<1.&&r.y>90.){return r;}
            // Responsive's outer layout is returned by geometry; the nested
            // canvas reports its actual paint viewport from the renderer.
            if let Some(r)=rects.iter().copied().find(|r|(r.width-s.width-205.).abs()<4.&&(r.height-s.height).abs()<2.&&r.y>90.){
                return Rectangle::new(Point::new(r.x+if app.guide_docks_left(){r.width-s.width}else{0.},r.y),s);
            }
            // Same docked minimum layout used by the prior real inspector
            // gesture regression. The click itself must emit the exact ID.
            let origin=Point::new(app.pane_width(PaneKind::Pages).unwrap_or(240.)+1.,148.);
            eprintln!("responsive viewport {s:?}, using docked origin {origin:?}");
            Rectangle::new(origin,s)
        };
        let select=|app:&mut App,tree:&mut Tree,marker:bool|{
            let r=canvas(app,tree);let model=if marker{Point::new(100.,180.)}else{Point::new(275.,180.)};
            let at=Point::new(r.x+model.x*app.map_zoom+app.map_offset.0,r.y+model.y*app.map_zoom+app.map_offset.1);
            let msgs=click(app,tree,at);
            if marker{assert!(msgs.iter().any(|m|matches!(m,Message::MapPress{id,..}if id==&a)),"actual marker press {msgs:?}");assert_eq!(app.map_selected.as_deref(),Some(a.as_str()));}
            else{assert!(msgs.iter().any(|m|matches!(m,Message::MapContextSelectConnection(id)if id==&route)),"actual route click {msgs:?}");assert_eq!(app.map_connection_selected.as_deref(),Some(route.as_str()));}
        };
        let button=|app:&mut App,tree:&mut Tree,name:&str|{
            let labels=draw(app,tree,None);let (_,r)=labels.iter().rev().find(|(t,r)|t==name&&r.x>=0.&&r.x+r.width<=size.width&&r.y>=0.&&r.y+r.height<=size.height).unwrap_or_else(||panic!("actual button {name:?} not found: {labels:?}"));click(app,tree,r.center())
        };
        let key_event=|key:Key,code:keyboard::key::Code,mods:Modifiers,typed:Option<&str>|Event::Keyboard(keyboard::Event::KeyPressed{
            key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(code),location:keyboard::Location::Standard,modifiers:mods,text:typed.map(Into::into)});
        let edit_input=|app:&mut App,tree:&mut Tree,at:Point,value:&str,kind:u8|{
            click(app,tree,at);
            apply(app,dispatch(app,tree,at,Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::CTRL))).1);
            apply(app,dispatch(app,tree,at,key_event(Key::Character("a".into()),keyboard::key::Code::KeyA,Modifiers::CTRL,None)).1);
            apply(app,dispatch(app,tree,at,Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::empty()))).1);
            for ch in value.chars(){let v=ch.to_string();let (_,msgs)=dispatch(app,tree,at,key_event(Key::Character(v.clone().into()),keyboard::key::Code::KeyU,Modifiers::empty(),Some(&v)));
                assert!(msgs.iter().any(|m|match kind{0=>matches!(m,Message::MapRenameInput{id,..}if id==&a),1=>matches!(m,Message::MapConnectionTitleInput{..}),_=>matches!(m,Message::MapConnectionColorInput{..})}),"actual title/color native input {msgs:?}");apply(app,msgs);
            }
        };
        let inspect_input=|app:&App,tree:&mut Tree,value:&str|{
            let labels=draw(app,tree,None);let panel=painted_map_inspector(&labels,size);let (_,r)=labels.iter().rev().find(|(s,r)|s==value&&inside_painted_inspector(panel,*r)&&r.y>140.&&r.y<720.).unwrap_or_else(||panic!("actual inspector value {value:?}: {labels:?}"));Point::new(r.x+10.,r.center_y())
        };
        let verify=|app:&App,expected:&Value,stored:bool|{
            assert_eq!(app.active_map_file,Some(file));assert_eq!(external.get_project_setting_raw(&other_key).unwrap(),other_original);assert_eq!(external.list_pages().unwrap(),pages);
            assert_eq!(external.get_project_setting(&key).unwrap().as_ref(),Some(expected));
            assert_eq!(external.get_project_setting_raw(&key).unwrap().as_deref(),Some(serde_json::to_string(expected).unwrap().as_str()));
            assert_eq!(paths.iter().map(|p|std::fs::read(p).unwrap()).collect::<Vec<_>>(),asset_bytes);
            if stored{assert_eq!(app.map,MapData::from_value(Some(expected.clone())));assert!(app.map_image_handles.contains_key(&bg)&&app.map_image_handles.contains_key(&portrait));}
        };
        let mut violations=Vec::new();
        // Real marker name edit, then exact concurrent saved map change.
        select(&mut app,&mut tree,true);
        let msgs=button(&mut app,&mut tree,"Переименовать…");assert!(msgs.iter().any(|m|matches!(m,Message::MapScopedAction{action,..}if matches!(action.as_ref(),Message::MapBeginRename(id)if id==&a))));
        assert_eq!(app.map_studio.renaming.as_deref(),Some(a.as_str()));
        let r=canvas(&app,&mut tree);let local=marker_name_bounds(Point::new(100.,180.),r.size());
        let at=Point::new(r.x+local.center_x(),r.y+local.center_y());
        edit_input(&mut app,&mut tree,at,"Мой",0);assert_eq!(app.map_rename_text,"Мой");
        let before=app.map.clone();
        expected["markers"][0]["title"]=json!("Внешняя башня");expected["markers"][1]["title"]=json!("Внешний порт");
        external.set_project_setting(&key,&expected).unwrap();let writes=app.project.as_ref().unwrap().db.connection().total_changes();
        let (_,msgs)=dispatch(&app,&mut tree,at,key_event(Key::Named(Named::Enter),keyboard::key::Code::Enter,Modifiers::empty(),None));
        assert!(msgs.iter().any(|m|matches!(m,Message::MapFinishRename{id,blur:false}if id==&a)));apply(&mut app,msgs);
        assert_eq!(app.map,before);assert_eq!(app.map_rename_text,"Мой");assert!(app.map_studio.rename_error.is_some());verify(&app,&expected,false);
        draw(&app,&mut tree,Some("map-marker-conflict-dark"));
        // Escape is routed by the same native keyboard subscription as the application.
        let escape=key_event(Key::Named(Named::Escape),keyboard::key::Code::Escape,Modifiers::empty(),None);
        let (status,msgs)=dispatch(&app,&mut tree,at,escape.clone());apply(&mut app,msgs);send(&mut app,App::keyboard_message(&escape,status,win).expect("native Escape relay"));
        assert!(app.map_studio.renaming.is_none());assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),writes);
        let labels=draw(&app,&mut tree,Some("map-marker-cancel-dark"));
        if labels.iter().any(|(t,_)|t=="Обновить карту"){
            let msgs=button(&mut app,&mut tree,"Обновить карту");assert!(msgs.iter().any(|m|matches!(m,Message::MapReload)));
        }else{violations.push("marker conflict cancellation loses the actual reload button".to_owned());send(&mut app,Message::MapReload);}
        verify(&app,&expected,true);
        let labels=draw(&app,&mut tree,Some("map-marker-reload-dark"));
        if !labels.iter().any(|(t,..)|t=="· Карта обновлена"){violations.push(format!("marker reload leaves misleading status {:?}",app.footer_notice()));}
        select(&mut app,&mut tree,true);button(&mut app,&mut tree,"Переименовать…");
        let r=canvas(&app,&mut tree);let local=marker_name_bounds(Point::new(100.,180.),r.size());let at=Point::new(r.x+local.center_x(),r.y+local.center_y());
        assert_eq!(app.map_rename_text,"Внешняя башня");edit_input(&mut app,&mut tree,at,"Готово",0);
        let (_,msgs)=dispatch(&app,&mut tree,at,key_event(Key::Named(Named::Enter),keyboard::key::Code::Enter,Modifiers::empty(),None));apply(&mut app,msgs);
        expected["markers"][0]["title"]=json!("Готово");verify(&app,&expected,true);assert_eq!(app.status,"Название места сохранено.");
        draw(&app,&mut tree,Some("map-marker-retry-dark"));

        // Route color uses the same workspace guard, but a stale current
        // inspector should expose the existing explicit reload affordance.
        send(&mut app,Message::Tool(Tool::SetLight));select(&mut app,&mut tree,false);
        let msgs=button(&mut app,&mut tree,"Цвет маршрута");assert!(msgs.iter().any(|m|matches!(m,Message::MapToggleDetails)));
        let color=app.map_connection_color_input.clone();let at=inspect_input(&app,&mut tree,&color);
        edit_input(&mut app,&mut tree,at,"#ABCDEF",2);assert_eq!(app.map_connection_color_input,"#ABCDEF");
        let before=app.map.clone();
        expected["connections"][0]["title"]=json!("Внешний маршрут");expected["connections"][0]["color"]=json!("#102030");
        external.set_project_setting(&key,&expected).unwrap();let writes=app.project.as_ref().unwrap().db.connection().total_changes();
        let msgs=button(&mut app,&mut tree,"Применить");
        assert!(msgs.iter().any(|m|matches!(m,Message::MapConnectionColorApply(_))));assert_eq!(app.map,before);assert_eq!(app.map_connection_color_input,"#ABCDEF");assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),writes);
        verify(&app,&expected,false);
        let labels=draw(&app,&mut tree,Some("map-route-color-conflict-light"));
        if labels.iter().any(|(t,_)|t=="Обновить карту"){
            let msgs=button(&mut app,&mut tree,"Обновить карту");assert!(msgs.iter().any(|m|matches!(m,Message::MapReload)));
        }else{violations.push("stale route color has no actual reload button".to_owned());send(&mut app,Message::MapReload);}
        verify(&app,&expected,true);
        let labels=draw(&app,&mut tree,Some("map-route-color-reload-light"));
        if !labels.iter().any(|(t,..)|t=="· Карта обновлена"){violations.push(format!("route color reload leaves misleading status {:?}",app.footer_notice()));}
        select(&mut app,&mut tree,false);button(&mut app,&mut tree,"Цвет маршрута");
        assert_eq!(app.map_connection_color_input,"#102030");assert_eq!(app.map_connection_title,"Внешний маршрут");
        let at=inspect_input(&app,&mut tree,"#102030");edit_input(&mut app,&mut tree,at,"#C0FFEE",2);button(&mut app,&mut tree,"Применить");
        expected["connections"][0]["color"]=json!("#C0FFEE");verify(&app,&expected,true);assert_eq!(app.status,"Цвет связи изменён");
        draw(&app,&mut tree,Some("map-route-color-retry-light"));

        // Existing route-name cancellation/reload guard must still preserve
        // external state and tell the user when the reload actually finished.
        let title=app.map_connection_title.clone();let at=inspect_input(&app,&mut tree,&title);edit_input(&mut app,&mut tree,at,"Черновик",1);
        assert!(app.route_name_dirty());expected["connections"][0]["title"]=json!("Сохранённое имя");
        external.set_project_setting(&key,&expected).unwrap();let writes=app.project.as_ref().unwrap().db.connection().total_changes();
        button(&mut app,&mut tree,"Сохранить имя");assert!(app.route_name_dirty());assert_eq!(app.map_connection_title,"Черновик");verify(&app,&expected,false);
        draw(&app,&mut tree,Some("map-route-name-conflict-light"));
        button(&mut app,&mut tree,"Отмена");assert!(!app.route_name_dirty());assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),writes);
        let msgs=button(&mut app,&mut tree,"Обновить карту");assert!(msgs.iter().any(|m|matches!(m,Message::MapReload)));
        verify(&app,&expected,true);let labels=draw(&app,&mut tree,Some("map-route-name-reload-light"));
        if !labels.iter().any(|(t,..)|t=="· Карта обновлена"){violations.push(format!("route name reload leaves misleading status {:?}",app.footer_notice()));}
        select(&mut app,&mut tree,false);assert_eq!(app.map_connection_title,"Сохранённое имя");
        let at=inspect_input(&app,&mut tree,"Сохранённое имя");edit_input(&mut app,&mut tree,at,"Новый путь",1);button(&mut app,&mut tree,"Сохранить имя");
        expected["connections"][0]["title"]=json!("Новый путь");verify(&app,&expected,true);assert_eq!(app.status,"Подпись связи обновлена");
        draw(&app,&mut tree,Some("map-route-name-retry-light"));
        assert_eq!(app.map.connection(&other_route).unwrap()["title"],"Не трогать");
        let reopen=ProjectDatabase::open(&db_path).unwrap();reopen.set_active_map(&suffix);assert_eq!(MapData::load(&reopen).unwrap(),app.map);
        assert!(violations.is_empty(),"actual map inspector recovery defects: {violations:#?}");
    }

    #[test]
    fn actual_marker_swatch_click_keeps_painted_marker_scope() {
        let (_dir,mut app)=project();
        let a=app.map.add_marker("A","location",10.,20.);
        let b=app.map.add_marker("B","event",30.,40.);
        assert!(app.save_map());
        let _=app.update(Message::MapContextSelect(a.clone()));
        let _=app.update(Message::MapToggleDetails);
        let click=|app:&App,index:usize| {
            let mut element=app.map_swatches(true);
            let mut tree=Tree::new(element.as_widget());
            let renderer=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let screen=Rectangle::with_size(Size::new(200.,80.));
            let node=element.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(Size::ZERO,screen.size()));
            let field=Layout::new(&node);
            let cursor=mouse::Cursor::Available(field.children().nth(index).unwrap().bounds().center());
            let mut clipboard=iced::advanced::clipboard::Null;
            let mut messages=Vec::new();
            let mut shell=Shell::new(&mut messages);
            for e in [mouse::Event::ButtonPressed(mouse::Button::Left),mouse::Event::ButtonReleased(mouse::Button::Left)] {
                element.as_widget_mut().on_event(&mut tree,Event::Mouse(e),field,cursor,&renderer,&mut clipboard,&mut shell,&screen);
            }
            drop(shell);
            assert_eq!(messages.len(),1,"actual swatch click emits exactly one action");
            messages.pop().unwrap()
        };
        let old=click(&app,0);
        assert!(matches!(&old,Message::MapMarkerColorPreset{color,scope} if color=="#2FAFA3" && scope.marker_id.as_deref()==Some(a.as_str())));
        let _=app.update(Message::MapContextSelect(b.clone()));
        let raw=MapData::load(&app.project.as_ref().unwrap().db).unwrap();
        let _=app.update(old);
        assert_eq!(app.map,raw);
        assert_eq!(MapData::load(&app.project.as_ref().unwrap().db).unwrap(),raw);
        let new=click(&app,1);
        assert!(matches!(&new,Message::MapMarkerColorPreset{color,scope} if color=="#D98A4E" && scope.marker_id.as_deref()==Some(b.as_str())));
        let _=app.update(new);
        assert_eq!(app.map.marker(&a).unwrap().color,"");
        assert_eq!(app.map.marker(&b).unwrap().color,"#D98A4E");
        assert_eq!(MapData::load(&app.project.as_ref().unwrap().db).unwrap(),app.map);
    }

    #[test]
    fn ctrl_deselection_does_not_remove_that_marker_or_its_route() {
        let (_dir, mut app) = project();
        let a = app.map.add_marker("А", "location", 40., 70.);
        let b = app.map.add_marker("Б", "location", 400., 70.);
        let c = app.map.add_marker("В", "location", 700., 70.);
        let keep = app.map.add_connection(&b, &c, "Оставить").unwrap();
        app.map_press(a.clone(), 0., 0.);
        app.map_release();
        app.modifiers = Modifiers::CTRL;
        app.map_press(b.clone(), 0., 0.);
        app.map_press(b.clone(), 0., 0.);
        assert_eq!(app.map_selected.as_deref(), Some(a.as_str()));
        assert_eq!(app.map_multi, HashSet::from([a.clone()]));

        app.on_key(Key::Named(Named::Delete), Modifiers::empty(), None);
        assert!(matches!(&app.map_studio.confirm, Some(MapRemoval::Markers(ids)) if ids == &[a.clone()]));
        app.apply_map_removal();
        let saved = MapData::load(&app.project.as_ref().unwrap().db).unwrap();
        assert!(saved.marker(&a).is_none());
        assert!(saved.marker(&b).is_some());
        assert!(saved.connection(&keep).is_some());
        assert_eq!(app.footer_notice(), "", "no redundant deletion notice in the footer");
        assert_eq!(app.surface_statistics(), "Карта · меток: 2");

        app.map_press(b.clone(), 0., 0.);
        app.map_press(b.clone(), 0., 0.);
        app.on_key(Key::Named(Named::Delete), Modifiers::empty(), None);
        assert!(app.map_studio.confirm.is_none(), "deselecting the last marker must clear primary");
    }

    #[test]
    fn select_all_switches_route_to_marker_group_before_delete_confirmation() {
        let (_dir,mut app)=project();
        let a=app.map.add_marker("А","location",10.,20.);
        let b=app.map.add_marker("Б","event",100.,50.);
        let route=app.map.add_connection(&a,&b,"Путь").unwrap();
        assert!(app.save_map());
        let before=app.map.to_value();
        let _=app.update(Message::MapContextSelectConnection(route.clone()));
        assert_eq!(app.map_connection_selected.as_deref(),Some(route.as_str()));
        app.on_key(Key::Character("a".into()),Modifiers::CTRL,None);
        assert!(app.map_connection_selected.is_none());
        assert_eq!(app.map_multi,HashSet::from([a.clone(),b.clone()]));
        assert!(app.map_selected.as_ref().is_some_and(|id|app.map_multi.contains(id)));
        assert!(app.map_connection_title.is_empty() && app.map_connection_source.is_empty()
            && app.map_connection_target.is_empty() && app.map_connection_world_object.is_empty()
            && app.map_connection_color_input.is_empty());
        app.on_key(Key::Named(Named::Delete),Modifiers::empty(),None);
        assert!(matches!(&app.map_studio.confirm,Some(MapRemoval::Markers(ids))
            if ids.iter().cloned().collect::<HashSet<_>>()==HashSet::from([a,b])));
        let req=app.map_studio.removal_guard.as_ref().unwrap().request;
        let _=app.update(Message::MapRemovalCancel(req));
        assert_eq!(app.map.to_value(),before);
        assert_eq!(MapData::load(&app.project.as_ref().unwrap().db).unwrap().to_value(),before);
    }

    #[test]
    fn scoped_map_popup_actions_never_mutate_a_stale_or_repointed_target() {
        let (_dir,mut app)=project();
        let a=app.map.add_marker("А","location",10.,20.);
        let b=app.map.add_marker("Б","location",100.,50.);
        let c=app.map.add_marker("В","event",250.,50.);
        assert!(app.map.set_marker_image(&a,"a.png"));
        assert!(app.map.set_marker_image(&b,"b.png"));
        let first=app.map.add_connection(&a,&c,"Один").unwrap();
        let second=app.map.add_connection(&b,&c,"Два").unwrap();
        let db=&app.project.as_ref().unwrap().db;
        let category=db.list_categories().unwrap()[0].id;
        let object=db.create_world_object(category,"Объект QA").unwrap();
        assert!(app.map.set_connection_world_object(&first,Some(object)));
        assert!(app.map.set_connection_world_object(&second,Some(object)));
        assert!(app.save_map());
        let screen=Point::new(560.,250.);
        let popup_message=|app:&App,label:&str|app.context_entries().unwrap().into_iter()
            .find(|(name,_)|name==label).unwrap().1;
        let _=app.update(Message::MapContextAt{menu:CtxMenu::MapMarker(a.clone()),screen});
        let clear=popup_message(&app,"Убрать изображение");
        let kinds=app.context_entries().unwrap();
        let kind=kinds.into_iter().find(|(_,msg)|matches!(msg,Message::MapScopedAction{action,..}
            if matches!(action.as_ref(),Message::MapContextSetKind{kind,..} if kind=="event"))).unwrap().1;
        let image=popup_message(&app,"Выбрать изображение…");
        // Fresh popup action still targets A exactly.
        let _=app.update(clear.clone());
        assert_eq!(app.map.marker(&a).unwrap().image_path,"");
        assert_eq!(app.map.marker(&b).unwrap().image_path,"b.png");
        let _=app.update(Message::MapContextAt{menu:CtxMenu::MapMarker(a.clone()),screen});
        let stale_kind=app.context_entries().unwrap().into_iter().find(|(_,msg)|matches!(msg,Message::MapScopedAction{action,..}
            if matches!(action.as_ref(),Message::MapContextSetKind{kind,..} if kind=="event"))).unwrap().1;
        let _=app.update(Message::MapContextSelect(b.clone()));
        let raw=|app:&App|app.project.as_ref().unwrap().db.get_project_setting_raw(&format!("{}{}",craftistory_core::map_model::SETTING_KEY,app.project.as_ref().unwrap().db.map_suffix())).unwrap();
        let before=raw(&app);
        let before_model=app.map.clone();
        let changes=app.project.as_ref().unwrap().db.connection().total_changes();
        for stale in [clear,kind,image,stale_kind] {
            let _=app.update(stale);
            assert_eq!(app.map,before_model);
            assert_eq!(app.map_selected.as_deref(),Some(b.as_str()));
            assert_eq!(raw(&app),before);
            assert!(app.pending_image_pick.is_none());
        }
        // A missing target ID must not leave the prior B selected then alter B.
        let _=app.update(Message::MapContextSetKind{id:"deleted".into(),kind:"event".into()});
        let _=app.update(Message::MapContextSelectAndClearImage("deleted".into()));
        assert_eq!(app.map,before_model);
        assert_eq!(app.map_selected.as_deref(),Some(b.as_str()));
        assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),changes);
        let _=app.update(Message::MapContextAt{menu:CtxMenu::MapConnection(first.clone()),screen});
        let unlink=popup_message(&app,"Снять привязку к объекту Мира");
        let scope=app.map_endpoint_scope();
        let old_pick=Message::MapConnectionWorldObject{value:None,scope};
        let _=app.update(Message::MapContextSelectConnection(second.clone()));
        let _=app.update(unlink);
        let _=app.update(old_pick);
        let _=app.update(Message::MapContextUnlinkWorldObject("deleted".into()));
        assert_eq!(app.map_connection_selected.as_deref(),Some(second.as_str()));
        assert_eq!(app.map,before_model);
        assert_eq!(raw(&app),before);
        // Current dropdown remains functional; it must affect only second.
        let scope=app.map_endpoint_scope();
        let _=app.update(Message::MapConnectionWorldObject{value:None,scope});
        assert_eq!(app.map.connection(&first).unwrap()["world_object_id"],object);
        assert!(app.map.connection(&second).unwrap().get("world_object_id").is_none_or(Value::is_null));
        // Repoint the underlying map file with a second connection while its
        // popup is open. The stale menu cannot change even the local selection.
        let _=app.update(Message::MapContextAt{menu:CtxMenu::MapMarker(b.clone()),screen});
        let stale=popup_message(&app,"Убрать изображение");
        let file=app.active_map_file.unwrap();
        let external=ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
        external.update_page(file,&PagePatch{content:Some("ww:map::99999".into()),..Default::default()}).unwrap();
        let before=raw(&app);
        let before_model=app.map.clone();
        let _=app.update(stale);
        assert_eq!(app.map,before_model);
        assert_eq!(app.map_selected.as_deref(),Some(b.as_str()));
        assert_eq!(raw(&app),before);
        assert!(app.status.contains("изменились"));
    }

    #[test]
    fn map_popup_preserves_a_manual_group_and_actions_use_the_clicked_target() {
        let (_dir, mut app) = project();
        let a = app.map.add_marker("А", "location", 45., 100.);
        let b = app.map.add_marker("Б", "location", 440., 120.);
        let c = app.map.add_marker("В", "location", 750., 160.);
        let route = app.map.add_connection(&b, &c, "Выбранный маршрут").unwrap();
        let other_route = app.map.add_connection(&a, &c, "Оставить").unwrap();
        app.map_press(a.clone(), 0., 0.);
        app.map_release();
        app.modifiers = Modifiers::CTRL;
        app.map_press(b.clone(), 0., 0.);
        app.map_studio.folded = true;
        let screen = Point::new(560., 250.);

        let _ = app.update(Message::MapContextAt { menu: CtxMenu::MapMarker(a.clone()), screen });
        assert_eq!(app.map_selected.as_deref(), Some(a.as_str()));
        assert_eq!(app.map_multi, HashSet::from([a.clone(), b.clone()]));
        assert!(app.context_entries().unwrap().iter().any(|(_, msg)| matches!(msg,
            Message::MapRemovalPropose{removal:MapRemoval::Markers(ids),..} if ids.len() == 2 && ids.contains(&a) && ids.contains(&b))));

        let _ = app.update(Message::MapContextAt { menu: CtxMenu::MapMarker(c.clone()), screen });
        assert!(!app.context_entries().unwrap().iter().any(|(_, msg)| matches!(msg, Message::MapRemovalPropose{removal:MapRemoval::Markers(ids),..} if ids.len()>1)));
        assert_eq!(app.map_multi, HashSet::from([c.clone()]));
        assert_eq!(app.map_selected.as_deref(), Some(c.as_str()));

        let _ = app.update(Message::MapContextAt { menu: CtxMenu::MapConnection(route.clone()), screen });
        assert_eq!(app.map_connection_selected.as_deref(), Some(route.as_str()));
        let action = app.context_entries().unwrap().into_iter()
            .find_map(|(_, msg)| match &msg { Message::MapRemovalPropose{removal:MapRemoval::Route(id),..} if *id == route => Some(msg), _ => None })
            .unwrap();
        let _ = app.update(action);
        assert!(matches!(&app.map_studio.confirm, Some(MapRemoval::Route(id)) if *id == route));
        app.apply_map_removal();
        assert!(app.map.connection(&route).is_none());
        assert!(app.map.connection(&other_route).is_some());
        assert!(app.map.marker(&b).is_some());
    }

    #[test]
    fn map_popup_closes_on_escape_outside_or_drawing() {
        let (_dir, mut app) = project();
        let a = app.map.add_marker("А", "location", 50., 85.);
        app.map_press(a.clone(), 0., 0.);
        app.map_release();
        let screen = Point::new(650., 420.);
        let popup = Message::MapContextAt { menu: CtxMenu::MapEmpty { x: 400., y: 200. }, screen };

        let _ = app.update(popup.clone());
        app.on_key(Key::Named(Named::Escape), Modifiers::empty(), None);
        assert!(app.ctx.is_none());
        assert!(app.map.marker(&a).is_some());

        let _ = app.update(popup.clone());
        let _ = app.update(Message::CtxClose);
        assert!(app.ctx.is_none());
        let _ = app.update(popup.clone());
        let _ = app.update(Message::Tool(Tool::MapDraw));
        assert!(app.map_drawing_mode);
        assert!(app.ctx.is_none(), "first canvas click should draw, not dismiss the old popup");
        assert!(app.map.marker(&a).is_some());

    }

    #[test]
    fn place_connect_rename_move_then_reopen_preserves_old_map_and_metadata() {
        let (_dir,mut app)=project();
        let db = &app.project.as_ref().unwrap().db;
        let old = json!({"future":{"weather":"rain"},"markers":[{
            "id":"a","title":"Башня","kind":"location","x":10.,"y":12.,"coordinate_anchor":"tip","image_path":"portrait.png","oldKey":17
        }],"connections":[],"drawings":[{"points":[[12.,10.]],"color":"#010203"}],"background_asset":"фон.png"});
        let key = format!("{}{}",craftistory_core::map_model::SETTING_KEY,db.map_suffix());
        db.set_project_setting(&key,&old).unwrap();
        app.load_map();
        app.apply_tool(Tool::AddMarker);
        assert!(app.map_studio.placing); assert_eq!(app.map.markers.len(),1);
        let _=app.update(Message::MapAddMarkerAt{x:90.,y:100.});
        let new=app.map_selected.clone().unwrap();
        assert!(!app.map_studio.placing);
        let _ = app.update(Message::MapRenameInput { id: new.clone(), value: "Архив".into() });
        let _ = app.update(Message::MapFinishRename { id: new.clone(), blur: false });
        app.apply_tool(Tool::MapLink); app.map_press("a".into(),0.,0.); app.map_press("a".into(),0.,0.);
        assert!(app.map.connections.is_empty()); assert_eq!(app.map_link_from.as_deref(),Some("a"));
        app.map_press(new.clone(),0.,0.); let route=app.map_connection_selected.clone().unwrap();
        assert!(!app.map_link_mode); assert_eq!(app.map.connections.len(),1);
        app.map_connection_title="Восточная тропа".into(); app.rename_selected_map_connection();
        app.map_press(new.clone(),4.,6.); app.map_move(104.,209.); app.map_release();
        let db=&app.project.as_ref().unwrap().db;
        let saved=MapData::load(db).unwrap();
        assert_eq!(saved.drawings,old["drawings"].as_array().unwrap().clone());
        assert_eq!(saved.background_asset,"фон.png");
        let here=saved.marker(&new).unwrap(); assert_eq!((&here.title[..],here.x,here.y),("Архив",100.,203.));
        assert_eq!(saved.marker("a").unwrap().image_path,"portrait.png");
        assert_eq!(saved.connection(&route).unwrap()["title"],"Восточная тропа");
        let raw=db.get_project_setting(&key).unwrap().unwrap();
        assert_eq!(raw["future"],old["future"]); assert_eq!(raw["markers"][0]["oldKey"],17);
    }

    #[test]
    fn ordinary_map_save_rejects_external_records_and_keeps_rename_and_stroke_drafts() {
        let (_dir,mut app)=project();
        let a=app.map.add_marker("Локальная метка","location",10.,20.);
        let b=app.map.add_marker("Другая метка","event",30.,40.);
        assert!(app.save_map());
        let external=ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
        let suffix=app.project.as_ref().unwrap().db.map_suffix();
        external.set_active_map(&suffix);
        let key=format!("{}{}",craftistory_core::map_model::SETTING_KEY,suffix);
        let local=app.map.clone();
        let mut remote=MapData::load(&external).unwrap();
        let added=remote.add_marker("Удалённый экземпляр","location",50.,60.);
        assert!(remote.rename_marker(&b,"Имя из второго окна"));
        remote.add_drawing(&[(20.,20.),(30.,30.)]);
        remote.save_preserving_legacy(&external,app.active_map_file).unwrap();
        let remote_raw=external.get_project_setting_raw(&key).unwrap();
        let _=app.update(Message::MapBeginRename(a.clone()));
        let _=app.update(Message::MapRenameInput{id:a.clone(),value:"Мой черновик".into()});
        let _=app.update(Message::MapFinishRename{id:a.clone(),blur:false});
        assert_eq!(app.map,local);
        assert_eq!(app.map_studio.renaming.as_deref(),Some(a.as_str()));
        assert_eq!(app.map_rename_text,"Мой черновик");
        assert!(app.map_studio.rename_error.as_ref().unwrap().contains("другом окне"));
        assert_eq!(external.get_project_setting_raw(&key).unwrap(),remote_raw);
        app.cancel_marker_rename();
        let _=app.update(Message::Tool(Tool::MapDraw));
        let _=app.update(Message::MapDrawStart{x:0.,y:0.});
        let _=app.update(Message::MapDrawMove{x:10.,y:10.});
        let _=app.update(Message::MapDrawFinish);
        assert!(app.pending_map_stroke.is_some());
        assert_eq!(app.map_drawing_points,vec![(0.,0.),(10.,10.)]);
        assert_eq!(app.map,local);
        assert_eq!(external.get_project_setting_raw(&key).unwrap(),remote_raw);
        let _=app.update(Message::MapTrySave);
        assert!(app.pending_map_stroke.is_some());
        assert_eq!(external.get_project_setting_raw(&key).unwrap(),remote_raw);
        let _=app.update(Message::MapDiscardStroke);
        app.apply_map_removal();
        let _=app.update(Message::MapReload);
        assert_eq!(app.map,remote);
        assert!(app.map.marker(&added).is_some());
        let _=app.update(Message::MapBeginRename(a.clone()));
        let _=app.update(Message::MapRenameInput{id:a.clone(),value:"Повтор".into()});
        let _=app.update(Message::MapFinishRename{id:a.clone(),blur:false});
        assert_eq!(MapData::load(&external).unwrap(),app.map);
        assert_eq!(app.map.marker(&a).unwrap().title,"Повтор");
        assert_eq!(app.map.marker(&b).unwrap().title,"Имя из второго окна");
        assert_eq!(app.map.drawings,remote.drawings);
    }

    #[test]
    fn ink_only_merge_does_not_bless_stale_full_map_and_exact_raw_conflicts() {
        let (_dir,mut app)=project();
        let a=app.map.add_marker("Метка","location",10.,20.);
        app.map.add_drawing(&[(0.,0.),(10.,10.)]);
        assert!(app.save_map());
        let external=ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
        let suffix=app.project.as_ref().unwrap().db.map_suffix();
        external.set_active_map(&suffix);
        let key=format!("{}{}",craftistory_core::map_model::SETTING_KEY,suffix);
        // Same JSON with different bytes must not pass the optimistic guard.
        let raw=external.get_project_setting_raw(&key).unwrap().unwrap();
        let whitespace=format!(" \n{raw} \n");
        external.connection().execute("UPDATE project_meta SET value=?2 WHERE key=?1",[&key,&whitespace]).unwrap();
        let _=app.update(Message::MapContextSelect(a.clone()));
        let _=app.update(Message::MapMarkerColorPreset{color:"#010203".into(),scope:app.map_marker_color_scope()});
        assert!(app.map_studio.save_error.is_some());
        assert_eq!(external.get_project_setting_raw(&key).unwrap().as_deref(),Some(whitespace.as_str()));
        let _=app.update(Message::MapReload);
        let mut remote=MapData::load(&external).unwrap();
        assert!(remote.rename_marker(&a,"Внешнее имя"));
        remote.save_preserving_legacy(&external,app.active_map_file).unwrap();
        assert!(app.clear_map_ink());
        assert!(MapData::load(&external).unwrap().drawings.is_empty());
        assert_eq!(MapData::load(&external).unwrap().marker(&a).unwrap().title,"Внешнее имя");
        let merged=external.get_project_setting_raw(&key).unwrap();
        let _=app.update(Message::MapContextSelect(a.clone()));
        let _=app.update(Message::MapMarkerColorPreset{color:"#010203".into(),scope:app.map_marker_color_scope()});
        assert!(app.map_studio.save_error.is_some());
        assert_eq!(external.get_project_setting_raw(&key).unwrap(),merged);
        // Drawing history remains reversible, while another whole save
        // still needs reload to incorporate the externally renamed marker.
        app.map_ink_history_step(false,false);
        assert_eq!(MapData::load(&external).unwrap().drawings,remote.drawings);
        let _=app.update(Message::MapReload);
        assert!(app.clear_map_ink());
        let _=app.update(Message::MapContextSelect(a.clone()));
        let _=app.update(Message::MapMarkerColorPreset{color:"#010203".into(),scope:app.map_marker_color_scope()});
        assert!(app.map_studio.save_error.is_none());
        let stored=MapData::load(&external).unwrap();
        assert_eq!(stored,app.map);
        assert_eq!(stored.marker(&a).unwrap().title,"Внешнее имя");
        assert_eq!(stored.marker(&a).unwrap().color,"#010203");
        assert!(stored.drawings.is_empty());
    }

    #[test]
    fn queued_cluster_click_during_route_keeps_source_until_explicit_endpoint() {
        let (_dir, mut app)=project();
        let a=app.map.add_marker("Старт", "location", 30.,60.);
        let b=app.map.add_marker("Башня", "location", 160.,120.);
        let c=app.map.add_marker("Архив", "location", 180.,120.);
        let d=app.map.add_marker("Гавань", "location", 350.,60.);
        // Two places with exactly coincident coordinates remain selectable by
        // the existing marker browser, even at the maximum camera scale.
        let e=app.map.add_marker("Порт", "location", 350.,60.);
        let old_route=app.map.add_connection(&b,&d,"Старый путь").unwrap();
        assert!(app.save_map());
        let key=format!("{}{}",craftistory_core::map_model::SETTING_KEY,app.project.as_ref().unwrap().db.map_suffix());
        let raw=|app:&App|app.project.as_ref().unwrap().db.get_project_setting(&key).unwrap().unwrap();
        let writes=|app:&App|app.project.as_ref().unwrap().db.connection().total_changes();
        let before=raw(&app);let before_writes=writes(&app);
        let bounds=Rectangle{x:30.,y:40.,width:500.,height:360.};
        let event=|app:&App,state:&mut MapCanvasState,at:Point,event:canvas::Event| {
            let canvas=MapCanvas{
                locale:i18n::Locale::Ru,drawing_scope:None,
                map:&app.map, selected:app.map_selected.as_deref(), multi:&app.map_multi,
                zoom:app.map_zoom, offset:app.map_offset, show_labels:false, name_preview:None,
                placing:false, linking:app.map_link_mode, link_from:app.map_link_from.as_deref(),
                selected_route:app.map_connection_selected.as_deref(), viewport:&app.map_studio.viewport,
                drawing_mode:false, erasing:false, drawing_preview:&[],eraser_preview:None,
                drawing_preview_color:craftistory_core::map_model::DRAWING_COLOR,drawing_preview_width:craftistory_core::map_model::DRAWING_WIDTH as f32,
                image_handles:&app.map_image_handles, world_object_names:&app.map_world_object_names,
            };
            canvas::Program::update(&canvas,state,event,bounds,
                mouse::Cursor::Available(Point::new(bounds.x+at.x,bounds.y+at.y)))
        };
        let marker_click=|app:&App,state:&mut MapCanvasState,id:&str| {
            let marker=app.map.marker(id).unwrap();
            let at=Point::new(marker.x as f32*app.map_zoom+app.map_offset.0,marker.y as f32*app.map_zoom+app.map_offset.1);
            let (status,msg)=event(app,state,at,canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
            assert_eq!(status, event::Status::Captured);
            assert!(matches!(&msg,Some(Message::MapPress{id:actual,..}) if actual==id),"{msg:?}");
            msg.unwrap()
        };
        let mut state=MapCanvasState::default();
        // Capture a real Iced cluster click in the ordinary view. Linking
        // intentionally reveals all individual markers on a freshly drawn
        // canvas; a previously emitted cluster action is the stale path.
        let (status,queued)=event(&app,&mut state,Point::new(170.,120.),canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
        assert_eq!(status,event::Status::Captured);
        assert!(matches!(&queued,Some(Message::MapClusterPress{ids}) if ids==&[b.clone(),c.clone()]));
        let queued=queued.unwrap();
        app.apply_tool(Tool::MapLink);
        let first=marker_click(&app,&mut state,&a);let _=app.update(first);
        assert_eq!(app.map_link_from.as_deref(),Some(a.as_str()));
        let previous_selection=app.map_selected.clone();let previous_group=app.map_multi.clone();
        let _=app.update(queued.clone());
        assert!(app.map_link_mode);assert_eq!(app.map_link_from.as_deref(),Some(a.as_str()));
        assert_eq!(app.map_selected,previous_selection);assert_eq!(app.map_multi,previous_group);
        assert_eq!(app.map_zoom,3.0);assert_eq!(raw(&app),before);assert_eq!(writes(&app),before_writes);
        let camera=(app.map_zoom,app.map_offset);
        let _=app.update(Message::MapClusterPress{ids:vec!["absent".into(),b.clone()]});
        assert_eq!((app.map_zoom,app.map_offset),camera);assert_eq!(app.map_link_from.as_deref(),Some(a.as_str()));
        let (_,wheel)=event(&app,&mut state,Point::new(250.,180.),canvas::Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Lines{x:0.,y:-1.}}));
        assert!(matches!(&wheel,Some(Message::MapZoomAt{..})));let _=app.update(wheel.unwrap());
        let start=Point::new(250.,180.);let end=Point::new(265.,188.);
        let _=event(&app,&mut state,start,canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle)));
        let (_,pan)=event(&app,&mut state,end,canvas::Event::Mouse(mouse::Event::CursorMoved{position:Point::new(bounds.x+end.x,bounds.y+end.y)}));
        assert!(matches!(&pan,Some(Message::MapPan{..})));let _=app.update(pan.unwrap());
        let _=event(&app,&mut state,end,canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Middle)));
        assert!(app.map_link_mode);assert_eq!(app.map_link_from.as_deref(),Some(a.as_str()));
        assert_eq!(raw(&app),before);assert_eq!(writes(&app),before_writes);
        app.on_key(Key::Named(Named::Escape),Modifiers::empty(),None);
        assert!(!app.map_link_mode);assert!(app.map_link_from.is_none());assert_eq!(raw(&app),before);

        // Normal cluster selection remains unchanged, and an actual explicit
        // canvas endpoint creates exactly one route after the queued zoom.
        app.map_zoom=1.;app.map_offset=(0.,0.);
        let _=app.update(queued.clone());assert_eq!(app.map_selected.as_deref(),Some(b.as_str()));
        assert_eq!(raw(&app),before);assert_eq!(writes(&app),before_writes);
        let _=app.update(Message::MapContextStartLink(a.clone()));
        let _=app.update(queued);
        let second=marker_click(&app,&mut state,&c);let _=app.update(second);
        assert!(!app.map_link_mode);assert!(app.map_link_from.is_none());
        let selected=app.map_connection_selected.clone().unwrap();let saved=MapData::load(&app.project.as_ref().unwrap().db).unwrap();
        assert_eq!(saved.connections.len(),2);
        assert_eq!(saved.connection(&old_route),app.map.connection(&old_route));
        assert_eq!(saved.connection(&selected).unwrap()["source_id"],a);
        assert_eq!(saved.connection(&selected).unwrap()["target_id"],c);

        // The existing search endpoint path is explicit: merely opening and
        // entering a query for overlapped markers does not add a connection.
        let before_search=raw(&app);let search_writes=writes(&app);
        let _=app.update(Message::MapContextStartLink(a.clone()));
        assert_eq!(app.map_zoom,3.0);
        let _=app.update(Message::MarkerBrowserToggle);
        let _=app.update(Message::MapMarkerSearchInput("Порт".into()));
        assert!(app.browser_open);assert_eq!(app.map_link_from.as_deref(),Some(a.as_str()));
        assert_eq!(raw(&app),before_search);assert_eq!(writes(&app),search_writes);
        let _=app.update(Message::MarkerPick { id:e.clone(),scope:app.marker_browser_scope() });
        let route=app.map_connection_selected.clone().unwrap();
        assert_eq!(app.map.connection(&route).unwrap()["target_id"],e);
        assert_eq!(app.map.connections.len(),3);

        // An external writer removing the starting marker invalidates the
        // loaded workspace; reject the stale cluster without saving over it.
        let _=app.update(Message::MapContextStartLink(a.clone()));
        let external=ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
        let mut external_raw=raw(&app);
        external_raw["markers"].as_array_mut().unwrap().retain(|m|m["id"]!=a);
        external_raw["connections"].as_array_mut().unwrap().retain(|r|r["source_id"]!=a && r["target_id"]!=a);
        external.set_project_setting(&key,&external_raw).unwrap();
        let _=app.update(Message::MapClusterPress{ids:vec![b,c.clone()]});
        assert!(!app.map_link_mode);assert!(app.map_link_from.is_none());
        assert_eq!(raw(&app),external_raw);
        let _=app.update(Message::MarkerPick { id:c,scope:app.marker_browser_scope() });assert_eq!(raw(&app),external_raw);
    }

    #[test]
    fn clear_strokes_confirmation_is_atomic_and_undoable_in_normal_map_mode(){
        let (_dir,mut app)=project();
        let db=&app.project.as_ref().unwrap().db;
        let key=format!("{}{}",craftistory_core::map_model::SETTING_KEY,db.map_suffix());
        let before=json!({
            "future":{"weather":"rain"},
            "markers":[{"id":"a","title":"Башня","kind":"location","x":10.,"y":12.,"oldKey":17},
                       {"id":"b","title":"Архив","kind":"location","x":20.,"y":22.}],
            "connections":[{"id":"route","source_id":"a","target_id":"b","title":"Тропа","custom":"kept"}],
            "drawings":[{"points":[[12.,10.]],"color":"#010203","custom":7},{"points":[[3.,5.],[4.,5.]],"color":"#abcdef"}],
            "background_asset":"фон.png"
        });
        db.set_project_setting(&key,&before).unwrap();app.load_map();
        let original=app.map.clone();
        let raw=|app:&App|app.project.as_ref().unwrap().db.get_project_setting(&key).unwrap().unwrap();
        let msg=app.map_removal_message(MapRemoval::Drawings);
        let _=app.update(msg);
        assert!(matches!(app.map_studio.confirm,Some(MapRemoval::Drawings)));assert_eq!(raw(&app),before);
        let request=app.map_studio.removal_guard.as_ref().unwrap().request;
        let _=app.update(Message::MapRemovalCancel(request));assert_eq!(raw(&app),before);
        let msg=app.map_removal_message(MapRemoval::Drawings);let _=app.update(msg);
        let request=app.map_studio.removal_guard.as_ref().unwrap().request;
        let _=app.update(Message::MapRemovalAccept(request));
        let mut cleared=before.clone();cleared["drawings"]=json!([]);
        assert_eq!(raw(&app),cleared);
        assert!(app.map.drawings.is_empty());assert_eq!(app.map.markers,original.markers);
        assert_eq!(app.map.connections,original.connections);assert_eq!(app.map.background_asset,original.background_asset);
        assert!(!app.map_drawing_mode);
        app.on_key(Key::Character("z".into()),Modifiers::CTRL,None);
        assert_eq!(raw(&app),before);assert_eq!(app.map.drawings,original.drawings);
        app.on_key(Key::Character("y".into()),Modifiers::CTRL,None);
        assert_eq!(raw(&app),cleared);assert!(app.map.drawings.is_empty());
        let msg=app.map_removal_message(MapRemoval::Drawings);let _=app.update(msg);
        assert!(app.map_studio.confirm.is_none());assert_eq!(raw(&app),cleared);
        app.on_key(Key::Character("z".into()),Modifiers::CTRL,None);
        assert_eq!(raw(&app),before);
        app.load_map();assert_eq!(app.map.drawings,original.drawings);assert_eq!(raw(&app),before);
    }

    #[test]
    fn cancelling_every_tool_and_destructive_prompt_is_read_only() {
        let (_dir,mut app)=project();
        let a=app.map.add_marker("А","location",0.,0.); app.map.add_marker("Б","event",120.,50.);
        app.map.add_drawing(&[(0.,0.),(10.,10.)]); app.map.set_background_asset("фон");
        let before=app.map.to_value();
        for (tool, status) in [
            (Tool::AddMarker,"Добавление места отменено"),
            (Tool::MapLink,"Создание маршрута отменено"),
            (Tool::MapDraw,"Рисование выключено"),
        ] {
            app.apply_tool(tool);
            if app.map_link_mode { app.map_press(a.clone(),0.,0.); }
            if app.map_drawing_mode { let _=app.update(Message::MapDrawStart{x:0.,y:0.}); }
            app.on_key(Key::Named(Named::Escape),Modifiers::empty(),None);
            assert_eq!(app.status, status);
            assert!(!app.map_studio.placing && !app.map_link_mode && !app.map_drawing_mode);
            assert!(app.map_link_from.is_none() && app.map_drawing_points.is_empty());
            assert_eq!(app.map.to_value(),before);
        }
        for remove in [MapRemoval::Markers(vec![a]), MapRemoval::Drawings, MapRemoval::Background] {
            app.propose_map_removal(remove); app.cancel_map_tool();
            app.apply_map_removal(); assert_eq!(app.map.to_value(),before);
        }
    }

    #[test]
    fn fit_uses_actual_canvas_and_includes_drawings_without_moving_records() {
        let (_dir,mut app)=project();
        app.map.add_marker("Запад","location",100.,260.);
        app.map.add_drawing(&[(550.,-100.),(15000.,300.)]);
        let before=app.map.to_value();
        app.map_studio.viewport.set(Some(Size::new(490.,330.))); app.fit_map_content();
        for (x,y) in [(100.,260.),(550.,-100.),(15000.,300.)] {
            let (px,py)=(x*app.map_zoom+app.map_offset.0,y*app.map_zoom+app.map_offset.1);
            assert!((0. ..=490.).contains(&px) && (0. ..=330.).contains(&py));
        }
        assert_eq!(app.map.to_value(),before);
    }

    #[test]
    fn inspector_can_address_two_places_with_the_same_title() {
        let (_dir,mut app)=project();
        let a=app.map.add_marker("Склад","location",50.,50.);
        let b=app.map.add_marker("Склад","location",150.,50.);
        let options=app.map_marker_options();
        assert_ne!(options[0].label,options[1].label);
        assert_eq!(options[0].id,a);
        assert_eq!(options[1].id,b);
    }

    #[test]
    fn duplicate_map_browse_and_cluster_labels_preserve_names_and_select_exact_markers() {
        let (_dir,mut app)=project();
        let a=app.map.add_marker("Склад","location",50.,50.);
        let b=app.map.add_marker("Склад","location",50.,50.);
        // A literal marker title can collide with a generated short suffix.
        let suffix:String=a.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
        let literal=format!("Склад ({suffix})");
        let c=app.map.add_marker(&literal,"location",50.,50.);
        assert!(app.save_map());
        let before=app.map.to_value();
        let writes=app.project.as_ref().unwrap().db.connection().total_changes();
        let labels=app.map_marker_display_labels();
        assert_ne!(labels[&a],labels[&b]);
        assert_ne!(labels[&a],labels[&c]);
        assert_ne!(labels[&b],labels[&c]);
        assert_eq!(labels[&c],literal);
        // Browser renders these exact labels and still selects via stable ID.
        let _=app.update(Message::MarkerBrowserToggle);
        let _=app.update(Message::MapMarkerSearchInput("Склад".into()));
        let _browser=app.marker_browser_panel();
        drop(_browser);
        let _=app.update(Message::MarkerPick { id:a.clone(),scope:app.marker_browser_scope() });
        assert_eq!(app.map_selected.as_deref(),Some(a.as_str()));
        // Context menu uses the same labels; pick the actual returned callback,
        // not an ID inferred from the duplicate display text.
        let _=app.update(Message::MapContextAt{menu:CtxMenu::MapCluster(vec![a.clone(),b.clone(),c.clone()]),screen:Point::new(560.,250.)});
        let entries=app.context_entries().unwrap();
        for id in [&a,&b,&c] {
            assert_eq!(entries.iter().filter(|(label,_)|label==&labels[id]).count(),1);
        }
        let pick=entries.into_iter().find(|(label,_)|label==&labels[&b]).unwrap().1;
        assert!(matches!(&pick,Message::MapScopedAction{action,..} if matches!(&**action,Message::MapContextSelect(id) if id==&b)));
        let _=app.update(pick);
        assert_eq!(app.map_selected.as_deref(),Some(b.as_str()));
        assert_eq!(app.map.marker(&a).unwrap().title,"Склад");
        assert_eq!(app.map.marker(&b).unwrap().title,"Склад");
        assert_eq!(app.map.marker(&c).unwrap().title,literal);
        assert_eq!(app.map.to_value(),before);
        let db=&app.project.as_ref().unwrap().db;
        assert_eq!(db.connection().total_changes(),writes);
        assert_eq!(MapData::load(db).unwrap().to_value(),before);
    }

    /// Drive the exact widget used in route properties, including the opened
    /// Iced menu and a real mouse selection of its row (not a forged label).
    fn pick_route_endpoint(app: &App, source_end: bool, target: &str) -> Message {
        use iced::advanced::{layout, widget::Tree, Layout, Shell};
        let options=app.map_marker_options();
        let index=options.iter().position(|o|o.id==target).unwrap();
        let count=options.len();
        let mut picker=app.map_endpoint_picker(options,source_end);
        let mut tree=Tree::new(picker.as_widget());
        let renderer=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let node=picker.as_widget().layout(&mut tree,&renderer,&layout::Limits::new(Size::ZERO,Size::new(320.,60.)));
        let field=Layout::new(&node);
        let cursor=mouse::Cursor::Available(field.bounds().center());
        let screen=Rectangle::with_size(Size::new(1500.,800.));
        let mut clipboard=iced::advanced::clipboard::Null;
        let mut messages=Vec::new();
        let mut shell=Shell::new(&mut messages);
        let down=Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        assert_eq!(picker.as_widget_mut().on_event(&mut tree,down.clone(),field,cursor,
            &renderer,&mut clipboard,&mut shell,&screen),event::Status::Captured);
        let mut overlay=picker.as_widget_mut().overlay(&mut tree,field,&renderer,iced::Vector::ZERO)
            .expect("actual endpoint menu opened");
        let menu=overlay.layout(&renderer,screen.size());
        let layout=Layout::new(&menu);
        let bounds=layout.bounds();
        let row_height=bounds.height/count as f32;
        assert!(row_height>0.);
        let point=Point::new(bounds.center_x(),bounds.y+(index as f32+0.5)*row_height);
        let cursor=mouse::Cursor::Available(point);
        overlay.on_event(Event::Mouse(mouse::Event::CursorMoved{position:point}),layout,cursor,&renderer,&mut clipboard,&mut shell);
        assert_eq!(overlay.on_event(down,layout,cursor,&renderer,&mut clipboard,&mut shell),event::Status::Captured);
        drop(overlay);drop(shell);
        assert_eq!(messages.len(),1);
        let msg=messages.pop().unwrap();
        if source_end {assert!(matches!(&msg,Message::MapConnectionSource{marker_id,..} if marker_id==target));}
        else {assert!(matches!(&msg,Message::MapConnectionTarget{marker_id,..} if marker_id==target));}
        msg
    }

    #[test]
    fn actual_route_endpoint_picker_uses_exact_ids_despite_colliding_titles() {
        let (_dir,mut app)=project();
        let add=|app:&mut App,title:&str,id:&str,x:f64| {
            app.map.add_marker(title,"location",x,50.);
            app.map.markers.last_mut().unwrap().id=id.to_string();
            id.to_string()
        };
        let a=add(&mut app,"Башня","tower-a-abcdef",50.);
        let b=add(&mut app,"Башня","tower-b-abcdef",150.);
        let literal=add(&mut app,"Башня (abcdef)","literal-a",250.);
        let full_literal=add(&mut app,"Башня (tower-a-abcdef)","literal-b",350.);
        let start=add(&mut app,"Начало","start",450.);
        let end=add(&mut app,"Конец","end",550.);
        let first=app.map.add_connection(&start,&end,"Основной маршрут").unwrap();
        let other=app.map.add_connection(&start,&full_literal,"Другой маршрут").unwrap();
        app.map.connections[0]["legacy"]=json!({"custom":42});
        assert!(app.save_map());
        app.map_context_select_connection(first.clone());
        let options=app.map_marker_options();
        let labels=options.iter().map(|o|o.label.as_str()).collect::<HashSet<_>>();
        assert_eq!(labels.len(),options.len());
        assert_eq!(options.iter().find(|o|o.id==literal).unwrap().label,"Башня (abcdef)");
        assert_eq!(options.iter().find(|o|o.id==full_literal).unwrap().label,"Башня (tower-a-abcdef)");
        let original_titles=app.map.markers.iter().map(|m|m.title.clone()).collect::<Vec<_>>();
        for target in [&literal,&a,&b] {
            let before=app.map.to_value();
            let writes=app.project.as_ref().unwrap().db.connection().total_changes();
            let msg=pick_route_endpoint(&app,false,target);
            assert_eq!(app.map.to_value(),before);
            assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),writes);
            let _=app.update(msg);
            assert_eq!(app.map_connection_selected.as_deref(),Some(first.as_str()));
            assert_eq!(app.map.connection(&first).unwrap()["target_id"],target.as_str());
            assert_eq!(app.map.connection(&first).unwrap()["source_id"],start.as_str());
            assert_eq!(app.map.connection(&first).unwrap()["legacy"],json!({"custom":42}));
            assert_eq!(app.map.connection(&first).unwrap()["title"],"Основной маршрут");
            assert_eq!(app.map.connection(&other).unwrap()["target_id"],full_literal.as_str());
            let reopened=MapData::load(&app.project.as_ref().unwrap().db).unwrap();
            assert_eq!(reopened.connections,app.map.connections);
        }
        let msg=pick_route_endpoint(&app,true,&a);
        let _=app.update(msg);
        assert_eq!(app.map.connection(&first).unwrap()["source_id"],a.as_str());
        assert_eq!(app.map.connection(&first).unwrap()["target_id"],b.as_str());
        assert_eq!(app.map.markers.iter().map(|m|m.title.clone()).collect::<Vec<_>>(),original_titles);
        // A queued menu action cannot retarget another selected route.
        let stale=pick_route_endpoint(&app,false,&literal);
        app.map_context_select_connection(other.clone());
        let before=app.map.to_value();
        let _=app.update(stale);
        assert_eq!(app.map.to_value(),before);
        assert_eq!(app.map_connection_selected.as_deref(),Some(other.as_str()));
        assert!(app.status.contains("изменились"));
        // Nor may a stale option recreate a marker deleted after the menu was opened.
        app.map_context_select_connection(first.clone());
        let stale=pick_route_endpoint(&app,false,&literal);
        assert!(app.map.remove_marker(&literal));assert!(app.save_map());
        let before=app.map.to_value();
        let _=app.update(stale);
        assert_eq!(app.map.to_value(),before);
        assert!(app.status.contains("не существует"));
        // An external writer after menu creation invalidates the action.
        let stale=pick_route_endpoint(&app,false,&end);
        let external=ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
        external.set_project_setting("qa_endpoint_external_change",&json!(true)).unwrap();
        let _=app.update(stale);
        assert_eq!(app.map.to_value(),before);
        assert!(app.status.contains("изменились"));
        let reopened=MapData::load(&app.project.as_ref().unwrap().db).unwrap();
        assert_eq!(reopened.to_value(),before);
        // If a marker was deleted externally *before* opening a still-stale
        // inspector, choosing it must not resurrect it on disk either.
        external.set_active_map(&app.project.as_ref().unwrap().db.map_suffix());
        let mut remote=MapData::load(&external).unwrap();
        assert!(remote.remove_marker(&end));
        remote.save_preserving_legacy(&external,app.active_map_file).unwrap();
        let stale=pick_route_endpoint(&app,false,&end);
        let _=app.update(stale);
        assert_eq!(app.map.to_value(),before);
        assert_eq!(MapData::load(&external).unwrap(),remote);
        assert!(app.status.contains("изменились"));
    }

    #[test]
    fn route_association_uses_same_stable_id_in_every_locale_even_when_name_equals_unlinked(){
        use crate::i18n_catalog::{UiKey,tr,with_locale};
        let (_dir,mut app)=project();
        let db=ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
        let cat=db.create_category("Авторская категория").unwrap();
        let authored_id=db.create_world_object(cat,"Без привязки").unwrap();
        let a=app.map.add_marker("Авторское место","location",100.,100.);
        let b=app.map.add_marker("Другое место","location",400.,100.);
        let route=app.map.add_connection(&a,&b,"Авторская связь").unwrap();assert!(app.save_map());
        let _=app.update(Message::MapContextSelectConnection(route.clone()));
        for locale in i18n::Locale::ALL{
            app.settings.language=locale;
            with_locale(locale,||{
                let options=app.map_connection_world_object_options();
                assert_eq!(options[0].object_id,None);assert_eq!(options[0].label,tr(locale,UiKey::MapUnlinked));
                let object=options.iter().find(|o|o.object_id==Some(authored_id)).unwrap();
                assert!(object.label.ends_with(&format!("[#{authored_id}]")),"{locale:?}: {:?}",object.label);assert_ne!(object.label,options[0].label);
                assert_ne!(object,&options[0]);
            });
            let scope=app.map_endpoint_scope();
            let _=app.update(Message::MapConnectionWorldObject{value:Some(authored_id),scope});
            assert_eq!(app.map.connection(&route).unwrap().get("world_object_id").and_then(Value::as_i64),Some(authored_id));
            let scope=app.map_endpoint_scope();
            let _=app.update(Message::MapConnectionWorldObject{value:None,scope});
            assert_eq!(app.map.connection(&route).unwrap().get("world_object_id").and_then(Value::as_i64),None);
        }
        assert_eq!(db.get_world_object(authored_id).unwrap().unwrap().name,"Без привязки");
    }

    #[test]
    fn actual_route_world_picker_long_labels_show_ids_and_save_exact_link(){
        use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let (_dir,mut app)=project();
        let db=ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
        let category=format!("Длинная категория {}", "Путеводитель северной дороги ".repeat(5));
        let cat=db.create_category(&category).unwrap();
        let base="Путешественник очень длинное имя ".repeat(5);
        let object_a=db.create_world_object(cat,&format!("{base}Альфа")).unwrap();
        let object_b=db.create_world_object(cat,&format!("{base}Бета")).unwrap();
        let object_c=db.create_world_object(cat,&format!("{base}Бета")).unwrap();
        let originals=[object_a,object_b,object_c].map(|id|db.get_world_object(id).unwrap().unwrap());
        let a=app.map.add_marker("Начало","location",100.,100.);
        let b=app.map.add_marker("Конец","location",400.,100.);
        let c=app.map.add_marker("Второй путь","location",100.,300.);
        let d=app.map.add_marker("Другой конец","location",400.,300.);
        let first=app.map.add_connection(&a,&b,"Главный маршрут").unwrap();
        let other=app.map.add_connection(&c,&d,"Другой маршрут").unwrap();
        app.map.connections[0]["legacy"]=json!({"custom":42});
        assert!(app.save_map());
        let original_map=app.map.clone();
        let win=app.main_window_opening.unwrap();
        let _=app.update(Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
        let _=app.update(Message::WindowResized(win,size.width,size.height));
        app.settings.detached_panels.clear();app.settings.detached_group_open=false;
        app.map_zoom=1.;app.map_offset=(0.,0.);
        let settle=|a:&mut App|{let _=a.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
        let software=||Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let labels=|r:&mut Renderer|{
            let Renderer::Secondary(skia)=r else{panic!()};let mut out=Vec::new();
            for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                if let(Some(name),Some(bounds))=(name,t.visible_bounds()){out.push((name,bounds*item.transformation()));}
            }}}
            out
        };
        let capture=|r:&mut Renderer,stage:&str|{
            if let Some(dir)=std::env::var_os("WW_MAP_WORLD_PICKER_FRAMES"){
                let Renderer::Secondary(skia)=r else{panic!()};
                let(w,h)=(size.width as u32,size.height as u32);
                let mut pic=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
                let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
                skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&physical,&[viewport],Color::WHITE,&[]);
                for pixel in pic.data_mut().chunks_exact_mut(4){pixel.swap(0,2);}
                pic.save_png(PathBuf::from(dir).join(format!("{stage}.png"))).unwrap();
            }
        };
        // Same actual MapCanvas widget as the workspace, click a route
        // midpoint through Iced rather than setting selected ID directly.
        let select_route=|app:&mut App,id:&str,y:f32|{
            let msg={
                let mut el=app.map_canvas(Size::new(900.,600.));let mut tree=Tree::new(el.as_widget());
                let r=software();let sz=Size::new(900.,600.);
                let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(sz,sz));
                let at=Point::new(250.,y);let mut out=Vec::new();let mut clipboard=iced::advanced::clipboard::Null;
                let mut shell=Shell::new(&mut out);
                el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),Layout::new(&n),mouse::Cursor::Available(at),&r,&mut clipboard,&mut shell,&Rectangle::with_size(sz));
                drop(shell);out.into_iter().find(|m|matches!(m,Message::MapContextSelectConnection(i)if i==id)).expect("actual route canvas click")
            };
            let _=app.update(msg);settle(app);assert_eq!(app.map_connection_selected.as_deref(),Some(id));
        };
        let mut failures=Vec::new();
        // Inspect the actual native pick-list overlay inside the full host at
        // the minimum size, then click its displayed row. Stable ID is read
        // only from the actual emitted callback, never forged.
        let mut pick=|app:&App,target:Option<i64>,stage:&str|{
            let selected=app.map_connection_world_object.clone();
            let options=app.map_connection_world_object_options();
            let wanted=options.iter().find(|o|o.object_id==target).unwrap().label.clone();
            let mut el=app.main_view();let mut tree=Tree::new(el.as_widget());let mut r=software();
            let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let l=Layout::new(&n);
            let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
            el.as_widget().draw(&tree,&mut r,&theme,&style,l,mouse::Cursor::Unavailable,&viewport);
            let old=labels(&mut r);
            let field=old.iter().find(|(s,_)|s==&selected).unwrap_or_else(||panic!("actual selected field {selected:?} missing: {old:?}")).1;
            let at=Point::new(field.x+5.,field.center_y());
            let width=board_cards::label_width(&selected,FONT_SMALL,false);
            if selected!="Без привязки" && width>140.{failures.push(format!("{stage} selected width {width:.1}"));}
            capture(&mut r,&format!("{stage}-closed"));
            let mut messages=vec![];let mut cb=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
            let down=Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
            assert_eq!(el.as_widget_mut().on_event(&mut tree,down.clone(),l,mouse::Cursor::Available(at),&r,&mut cb,&mut shell,&viewport),event::Status::Captured);
            let mut overlay=el.as_widget_mut().overlay(&mut tree,l,&r,iced::Vector::ZERO).expect("actual World-object overlay opened");
            let menu=overlay.layout(&r,size);let ml=Layout::new(&menu);
            overlay.draw(&mut r,&theme,&style,ml,mouse::Cursor::Available(at));
            let shown=labels(&mut r);
            for id in [object_a,object_b,object_c]{
                let option=&options.iter().find(|o|o.object_id==Some(id)).unwrap().label;
                let (_,rect)=shown.iter().rev().find(|(s,_)|s==option).expect("actual menu row");
                let width=board_cards::label_width(option,FONT_SMALL,false);
                eprintln!("{stage} #{id} width {width:.1}, rendered {rect:?}, menu {:?}",ml.bounds());
                // Cached native menu text reports the remaining scroll clip
                // height rather than glyph height. Width of the actual
                // displayed string, its right edge, and its suffix are the
                // relevant single-line visibility oracle.
                if width>140.||width>rect.width||rect.x+width>field.x+160.{failures.push(format!("{stage} #{id} clipped ({width:.1})"));}
                let tail=if id==object_a{"Альфа"}else{"Бета"};
                assert!(option.contains(tail),"long-name distinguishing suffix lost: {option:?}");
            }
            capture(&mut r,&format!("{stage}-open"));
            let rect=shown.iter().rev().find(|(s,_)|s==&wanted).expect("real row").1;
            let at=Point::new(rect.x+5.,rect.center_y());let cursor=mouse::Cursor::Available(at);
            overlay.on_event(Event::Mouse(mouse::Event::CursorMoved{position:at}),ml,cursor,&r,&mut cb,&mut shell);
            assert_eq!(overlay.on_event(down,ml,cursor,&r,&mut cb,&mut shell),event::Status::Captured);
            drop(overlay);drop(shell);
            let msg=messages.into_iter().find(|m|matches!(m,Message::MapConnectionWorldObject{value,..}if value==&target)).expect("actual picked ID");
            msg
        };
        for (dark,tag) in [(true,"dark"),(false,"light")]{
            let _=app.update(Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
            select_route(&mut app,&first,100.);
            for (step,target) in [Some(object_a),Some(object_b),Some(object_c),None].into_iter().enumerate(){
                let before=app.map.clone();
                let msg=pick(&app,target,&format!("{tag}-{step}"));
                assert_eq!(app.map,before);
                let _=app.update(msg);
                let mut expected=before.clone();assert!(expected.set_connection_world_object(&first,target));
                assert_eq!(app.map,expected);assert_eq!(MapData::load(&app.project.as_ref().unwrap().db).unwrap(),expected);
            }
            let stale=pick(&app,Some(object_b),&format!("{tag}-stale"));
            select_route(&mut app,&other,300.);
            let before=app.map.clone();let _=app.update(stale);assert_eq!(app.map,before);
            assert!(app.status.contains("изменились"));
            assert_eq!(app.map.connection(&other),original_map.connection(&other));
        }
        // Every source object remains exact; the route snapshots are linked,
        // not copied, and clearing the route never deletes the World objects.
        for source in &originals{assert_eq!(db.get_world_object(source.id).unwrap().unwrap(),*source);}
        assert!(failures.is_empty(),"World object ID suffix exceeds actual narrow control: {failures:?}");
    }

    #[test]
    fn actual_audit43_deferred_map_marker_controls_menu_and_nested_rename_use_selected_locale(){
        use crate::i18n::Locale;
        use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell,Renderer as _};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let settings_dir=tempfile::tempdir().unwrap();
        settings::with_test_file(settings_dir.path().join("settings.json"),||{
        let(_dir,mut app)=project();
        let db=ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
        let authored="原稿 · 港";let id=app.map.add_marker(authored,"location",100.,150.);
        assert!(app.save_map());assert!(app.map_reselect_is_current());
        let before=app.map.clone();
        db.set_active_map(&app.project.as_ref().unwrap().db.map_suffix());
        let pages=db.list_pages().unwrap();
        let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
        let _=app.update(Message::WindowResized(win,size.width,size.height));
        app.settings.detached_panels.clear();app.settings.detached_group_open=false;
        app.map_zoom=1.;app.map_offset=(0.,0.);
        let settle=|a:&mut App|{let _=a.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
        let software=||Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(FONT_UI)));
        let canvas_event=|app:&App,button:mouse::Button|{
            let sz=Size::new(900.,600.);let mut el=app.map_canvas(sz);let mut tree=Tree::new(el.as_widget());
            let r=software();let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(sz,sz));
            let mut messages=vec![];let mut cb=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
            el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonPressed(button)),Layout::new(&n),
                mouse::Cursor::Available(Point::new(100.,150.)),&r,&mut cb,&mut shell,&Rectangle::with_size(sz));
            if button==mouse::Button::Left{
                el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonReleased(button)),Layout::new(&n),
                    mouse::Cursor::Available(Point::new(100.,150.)),&r,&mut cb,&mut shell,&Rectangle::with_size(sz));
            }
            drop(shell);messages
        };
        let draw=|app:&App,tree:&mut Tree,stage:&str|{
            let mut el=app.main_view();tree.diff(el.as_widget());let mut r=software();
            let n=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let l=Layout::new(&n);
            let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
            el.as_widget().draw(tree,&mut r,&theme,&style,l,mouse::Cursor::Unavailable,&viewport);
            if let Some(mut o)=el.as_widget_mut().overlay(tree,l,&r,iced::Vector::ZERO){
                let on=o.layout(&r,size);let ol=Layout::new(&on);
                r.with_layer(ol.bounds(),|r|o.draw(r,&theme,&style,ol,mouse::Cursor::Unavailable));
            }
            let Renderer::Secondary(mut skia)=r else{panic!()};let mut labels=Vec::new();
            for layer in skia.layers(){for list in &layer.text{for entry in list.as_slice(){
                let name=match entry{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                if let(Some(name),Some(bounds))=(name,entry.visible_bounds()){
                    if let Some(bounds)=(bounds*list.transformation()).intersection(&layer.bounds){if bounds.width>1.&&bounds.height>1.{labels.push((name,bounds));}}
                }
            }}}
            if let Some(dir)=std::env::var_os("WW_AUDIT43_FRAME_DIR"){
                let mut pix=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();
                let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);
                skia.draw::<&str>(&mut pix.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
                pix.save_png(PathBuf::from(dir).join(format!("{stage}.png"))).unwrap();
            }
            labels
        };
        let press=canvas_event(&app,mouse::Button::Left);
        assert!(press.iter().any(|m|matches!(m,Message::MapPress{id:marker,..}if marker==&id)));
        for m in press{let _=app.update(m);}settle(&mut app);
        assert_eq!(app.map_selected.as_deref(),Some(id.as_str()));
        let mut tree=Tree::empty();
        for (locale,dark) in [(Locale::Ru,true),(Locale::En,false),(Locale::ZhHans,true),(Locale::Ja,false),(Locale::Es,true)]{
            app.settings.language=locale;let _=app.update(Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));settle(&mut app);
            let tag=format!("marker-{}-{}",locale.code(),if dark{"dark"}else{"light"});
            let labels=draw(&app,&mut tree,&format!("{tag}-inspector"));
            for key in [UiKey::MapSelectedMarkerHeading,UiKey::MapRenameButton,UiKey::MapConnectTo,UiKey::MapMarkerType,UiKey::MapAppearance,UiKey::MapDeleteMarker]{
                let expected=crate::i18n_catalog::tr(locale,key);
                assert!(labels.iter().any(|(s,_)|s==expected),"{tag} missing live {key:?}: {expected:?}");
            }
            assert_eq!(crate::i18n_catalog::current_locale(),Locale::Ru,"deferred marker locale leaked");
            let rename_label=crate::i18n_catalog::tr(locale,UiKey::MapRenameButton);
            let at=labels.iter().find(|(s,_)|s==rename_label).unwrap().1.center();
            let msg=toolbar_dropdown::tests::click(&app,&mut tree,size,at).into_iter().find(|m|matches!(m,Message::MapScopedAction{action,..}if matches!(action.as_ref(),Message::MapBeginRename(marker)if marker==&id))).expect("actual localized marker rename action");
            assert!(app.map_reselect_is_current(),"test fixture stale map before localized rename");
            let _=app.update(msg);assert_eq!(app.map_studio.renaming.as_deref(),Some(id.as_str()),"actual localized rename: {}",app.status);
            assert_eq!(app.map_rename_text,authored);
            // Empty draft reveals the nested responsive input placeholder.
            // No save is attempted; previous native clipboard/rename tests
            // cover editing keys and exact persisted marker title.
            let _=app.update(Message::MapRenameInput{id:id.clone(),value:String::new()});
            let labels=draw(&app,&mut tree,&format!("{tag}-rename"));
            let placeholder=crate::i18n_catalog::tr(locale,UiKey::MapPlaceNameInput);
            assert!(labels.iter().any(|(s,_)|s==placeholder),"{tag} actual nested input placeholder missing {placeholder:?}");
            let _=app.update(Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None));assert!(app.map_studio.renaming.is_none());
            let menu=canvas_event(&app,mouse::Button::Right).into_iter().find(|m|matches!(m,Message::MapContextAt{menu:CtxMenu::MapMarker(marker),..}if marker==&id)).expect("native context menu hit marker");
            let _=app.update(menu);settle(&mut app);
            let labels=draw(&app,&mut tree,&format!("{tag}-menu"));
            // Both the inspector and the native-painted context menu expose
            // the locale's actual rename action for the same marker.
            assert!(labels.iter().filter(|(s,_)|s==rename_label).count()>=2,"{tag} missing localized context rename: {labels:?}");
            let _=app.update(Message::Key(win,Key::Named(Named::Escape),Modifiers::empty(),None));settle(&mut app);
            assert!(app.ctx.is_none());
            assert_eq!(crate::i18n_catalog::current_locale(),Locale::Ru);
            assert_eq!(app.map,before);assert_eq!(MapData::load(&db).unwrap(),before);assert_eq!(db.list_pages().unwrap(),pages);
        }
        // A caller's non-default synchronous locale is restored as well.
        crate::i18n_catalog::with_locale(Locale::Es,||{
            draw(&app,&mut tree,"marker-nested-locale-restored");
            assert_eq!(crate::i18n_catalog::current_locale(),Locale::Es);
        });
        assert_eq!(crate::i18n_catalog::current_locale(),Locale::Ru);
        });
    }

    #[test]
    fn actual_audit43_map_route_mixed_cjk_native_picker_glyphs_and_saved_ids(){
        use crate::i18n::Locale;
        use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell,Renderer as _,graphics::text::Paragraph,
            text::{Paragraph as _,Text as MeasuredText,LineHeight,Wrapping}};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        #[derive(Clone,Copy)]enum Kind{Source,Target,World}
        let settings_dir=tempfile::tempdir().unwrap();
        settings::with_test_file(settings_dir.path().join("settings.json"),||{
        let (_dir,mut app)=project();
        let db=ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
        let cat=db.create_category("資料館").unwrap();
        let latin_cat=db.create_category("Ordinary Latin").unwrap();
        let oa=db.create_world_object(cat,"同じ記録").unwrap();
        let ob=db.create_world_object(cat,"同じ記録").unwrap();
        let oc=db.create_world_object(cat,&format!("{} 北方","共同地域の非常に長い資料名 ".repeat(9))).unwrap();
        let od=db.create_world_object(cat,&format!("{} 南方","共同地域の非常に長い資料名 ".repeat(9))).unwrap();
        let ol=db.create_world_object(latin_cat,&format!("{} FinalName","Very long ordinary Latin title ".repeat(8))).unwrap();
        let saved_objects=[oa,ob,oc,od,ol].map(|id|db.get_world_object(id).unwrap().unwrap());
        let add=|app:&mut App,title:&str,id:&str,x:f64,y:f64|{
            app.map.add_marker(title,"location",x,y);
            app.map.markers.last_mut().unwrap().id=id.into();id.to_owned()
        };
        let start=add(&mut app,"Start","start-id",100.,100.);
        let end=add(&mut app,"End","end-id",400.,100.);
        let other_a=add(&mut app,"Other start","other-start",100.,300.);
        let other_b=add(&mut app,"Other end","other-end",400.,300.);
        let a=add(&mut app,"同じ港","port-a-111111",100.,450.);
        let b=add(&mut app,"同じ港","port-b-222222",230.,450.);
        let c=add(&mut app,&format!("{} 北方","共同地域の非常に長い場所名 ".repeat(9)),"port-c-333333",360.,450.);
        let d=add(&mut app,&format!("{} 北方","共同地域の非常に長い場所名 ".repeat(9)),"port-d-444444",490.,450.);
        let e=add(&mut app,&format!("{} 南方","共同地域の非常に長い場所名 ".repeat(9)),"port-e-555555",620.,450.);
        let first=app.map.add_connection(&start,&end,"QA route").unwrap();
        let other=app.map.add_connection(&other_a,&other_b,"Keep route").unwrap();
        app.map.connections[0]["legacy"]=json!({"custom":42});
        app.map.connections[0]["color"]=json!("#4C91C7");
        assert!(app.save_map());
        let saved_pages=db.list_pages().unwrap();
        let original_map=app.map.clone();
        let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
        let _=app.update(Message::WindowResized(win,size.width,size.height));
        app.settings.detached_panels.clear();app.settings.detached_group_open=false;
        app.map_zoom=1.;app.map_offset=(0.,0.);
        let settle=|a:&mut App|{let _=a.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
        let software=||Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(FONT_UI)));
        let labels=|r:&mut Renderer|{
            let Renderer::Secondary(skia)=r else{panic!()};let mut out=Vec::new();
            for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                if let(Some(name),Some(bounds))=(name,t.visible_bounds()){out.push((name,bounds*item.transformation()));}
            }}}
            out
        };
        let capture=|r:&mut Renderer,stage:&str,theme:&Theme|{
            if let Some(dir)=std::env::var_os("WW_AUDIT43_FRAME_DIR"){
                let Renderer::Secondary(skia)=r else{panic!()};
                let(w,h)=(size.width as u32,size.height as u32);
                let mut pic=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
                let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
                skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&physical,&[viewport],theme.extended_palette().background.base.color,&[]);
                pic.save_png(PathBuf::from(dir).join(format!("{stage}.png"))).unwrap();
            }
        };
        // MapCanvas native click, before a route is retargeted.
        let route_click={
            let mut el=app.map_canvas(Size::new(900.,600.));let mut tree=Tree::new(el.as_widget());
            let r=software();let sz=Size::new(900.,600.);
            let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(sz,sz));
            let at=Point::new(250.,100.);let mut out=Vec::new();let mut clipboard=iced::advanced::clipboard::Null;
            let mut shell=Shell::new(&mut out);
            el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),Layout::new(&n),mouse::Cursor::Available(at),&r,&mut clipboard,&mut shell,&Rectangle::with_size(sz));
            drop(shell);out.into_iter().find(|m|matches!(m,Message::MapContextSelectConnection(id)if id==&first)).expect("actual map route click")
        };
        let _=app.update(route_click);settle(&mut app);
        assert_eq!(app.map_connection_selected.as_deref(),Some(first.as_str()));
        let mut defects=Vec::new();
        // Inspect the exact cached text style from real Iced paint. The same
        // text metrics/picker width must cover menu rows and the selected field.
        let check=|r:&mut Renderer,wanted:&[String],menu:bool,stage:&str,defects:&mut Vec<String>|{
            let Renderer::Secondary(skia)=r else{panic!()};
            let mut found=HashSet::new();
            for layer in skia.layers(){for list in &layer.text{for entry in list.as_slice(){
                if let RenderedText::Cached{content,font,shaping,size,clip_bounds,bounds,vertical_alignment,..}=entry{
                    if !wanted.contains(content)||*vertical_alignment!=iced::alignment::Vertical::Center||menu==bounds.width.is_finite(){continue;}
                    let anchor=Rectangle{x:bounds.x,y:bounds.y-size.0/2.,width:1.,height:size.0};
                    if anchor.intersection(clip_bounds).is_none()||(anchor*list.transformation()).intersection(&layer.bounds).is_none(){continue;}
                    let paragraph=Paragraph::with_text(MeasuredText{content,bounds:Size::INFINITY,size:*size,line_height:LineHeight::Relative(1.2),font:*font,
                        horizontal_alignment:iced::alignment::Horizontal::Left,vertical_alignment:iced::alignment::Vertical::Top,
                        shaping:*shaping,wrapping:Wrapping::None});
                    let glyphs=paragraph.buffer().layout_runs().flat_map(|run|run.glyphs.iter()).collect::<Vec<_>>();
                    let missing=glyphs.iter().filter(|g|g.glyph_id==0).count();
                    let width=paragraph.min_width();
                    let available=(clip_bounds.x+clip_bounds.width-bounds.x).min(bounds.width).min(140.);
                    eprintln!("AUDIT43 {stage} {shaping:?} glyphs={} missing={missing} width={width:.2}/{available:.2}: {content}",glyphs.len());
                    if missing>0||glyphs.is_empty()||width>available+1.{defects.push(format!("{stage}: missing={missing}, width={width:.2}/{available:.2}, {content}"));}
                    found.insert(content.clone());
                }
            }}}
            for value in wanted{if !found.contains(value){defects.push(format!("{stage}: missing visible cached row {value}"));}}
        };
        let pick=|app:&App,kind:Kind,target_marker:Option<&str>,target_object:Option<i64>,stage:&str,defects:&mut Vec<String>|{
            let desired_locale=app.settings.language;
            let heading_key=match kind{Kind::Source=>UiKey::MapFirstMarker,Kind::Target=>UiKey::MapSecondMarker,Kind::World=>UiKey::MapWorldObject};
            let mut el=app.main_view();let mut tree=Tree::new(el.as_widget());let mut r=software();
            let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let l=Layout::new(&n);
            let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
            el.as_widget().draw(&tree,&mut r,&theme,&style,l,mouse::Cursor::Unavailable,&viewport);
            let old=labels(&mut r);
            let expected_heading=crate::i18n_catalog::tr(desired_locale,heading_key);
            let locale=if old.iter().any(|(s,_)|s==expected_heading){desired_locale}else{
                let actual=crate::i18n_catalog::tr(Locale::Ru,heading_key);
                assert!(old.iter().any(|(s,_)|s==actual),"neither expected nor default heading painted");
                defects.push(format!("{stage}: expected {expected_heading:?}, actually painted {actual:?}"));
                eprintln!("AUDIT43 {stage} DEFERRED LOCALE expected {expected_heading:?}, actual {actual:?}");
                Locale::Ru
            };
            let (options,index,selected,heading)=crate::i18n_catalog::with_locale(locale,||match kind{
                Kind::Source|Kind::Target=>{
                    let choices=app.map_endpoint_display_options(app.map_marker_options());
                    let selected_id=if matches!(kind,Kind::Source){&app.map_connection_source}else{&app.map_connection_target};
                    let selected=choices.iter().find(|o|&o.id==selected_id).unwrap().label.clone();
                    let index=choices.iter().position(|o|Some(o.id.as_str())==target_marker).unwrap();
                    for id in [&a,&b,&c,&d]{
                        let option=choices.iter().find(|o|&o.id==id).unwrap();
                        let suffix=option.label.rsplit_once(" (").and_then(|(_,tail)|tail.strip_suffix(')')).expect("same-name marker suffix");
                        assert!(id.ends_with(suffix)&&choices.iter().filter(|o|o.id.ends_with(suffix)).count()==1,"unique actual marker suffix {option:?}");
                    }
                    assert_eq!(choices.iter().find(|o|o.id==start).unwrap().label,"Start");
                    (choices.into_iter().map(|o|o.label).collect::<Vec<_>>(),index,selected,
                        if matches!(kind,Kind::Source){UiKey::MapFirstMarker}else{UiKey::MapSecondMarker})
                },
                Kind::World=>{
                    let choices=app.map_connection_world_object_options();
                    let selected_id=app.map.connection(&first).unwrap().get("world_object_id").and_then(Value::as_i64);
                    let selected=choices.iter().find(|o|o.object_id==selected_id).unwrap().label.clone();
                    let index=choices.iter().position(|o|o.object_id==target_object).unwrap();
                    for id in [oa,ob,oc,od,ol]{
                        let option=choices.iter().find(|o|o.object_id==Some(id)).unwrap();
                        assert!(option.label.ends_with(&format!("[#{id}]")),"unique actual object ID {option:?}");
                    }
                    (choices.into_iter().map(|o|o.label).collect::<Vec<_>>(),index,selected,UiKey::MapWorldObject)
                }
            });
            assert_eq!(options.iter().collect::<HashSet<_>>().len(),options.len());
            let heading=crate::i18n_catalog::tr(locale,heading);
            let h=old.iter().find(|(s,_)|s==heading).unwrap_or_else(||panic!("actual heading {heading:?} missing")).1;
            let at=Point::new(h.x+15.,h.y+h.height+12.);
            check(&mut r,&[selected.clone()],false,&format!("{stage}-closed"),defects);
            capture(&mut r,&format!("{stage}-closed"),&theme);
            let mut messages=vec![];let mut cb=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
            let down=Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
            assert_eq!(el.as_widget_mut().on_event(&mut tree,down.clone(),l,mouse::Cursor::Available(at),&r,&mut cb,&mut shell,&viewport),event::Status::Captured);
            let mut overlay=el.as_widget_mut().overlay(&mut tree,l,&r,iced::Vector::ZERO).expect("actual inspector picker opened");
            let menu=overlay.layout(&r,size);let ml=Layout::new(&menu);
            let mut overlay_renderer=software();
            overlay_renderer.with_layer(ml.bounds(),|r|overlay.draw(r,&theme,&style,ml,mouse::Cursor::Available(at)));
            let mut shown=labels(&mut overlay_renderer);
            shown.sort_by(|x,y|x.1.center_y().total_cmp(&y.1.center_y()));
            assert_eq!(shown.iter().map(|(s,_)|s).collect::<Vec<_>>(),options.iter().collect::<Vec<_>>(),"actual row labels and ordering");
            check(&mut overlay_renderer,&options,true,&format!("{stage}-open"),defects);
            r.with_layer(ml.bounds(),|r|overlay.draw(r,&theme,&style,ml,mouse::Cursor::Available(at)));
            capture(&mut r,&format!("{stage}-open"),&theme);
            let rect=shown[index].1;
            let at=Point::new(rect.x+5.,rect.center_y());let cursor=mouse::Cursor::Available(at);
            overlay.on_event(Event::Mouse(mouse::Event::CursorMoved{position:at}),ml,cursor,&r,&mut cb,&mut shell);
            assert_eq!(overlay.on_event(down,ml,cursor,&r,&mut cb,&mut shell),event::Status::Captured);
            drop(overlay);drop(shell);
            messages.into_iter().find(|m|match m{
                Message::MapConnectionSource{marker_id,..}=>matches!(kind,Kind::Source)&&Some(marker_id.as_str())==target_marker,
                Message::MapConnectionTarget{marker_id,..}=>matches!(kind,Kind::Target)&&Some(marker_id.as_str())==target_marker,
                Message::MapConnectionWorldObject{value,..}=>matches!(kind,Kind::World)&&*value==target_object,
                _=>false
            }).expect("actual native row emitted requested stable ID")
        };
        for (locale,dark,src,dst,obj) in [(Locale::Ru,true,&a,&b,oa),(Locale::En,false,&c,&d,ob),(Locale::ZhHans,true,&a,&b,oc),(Locale::Ja,false,&c,&d,od),(Locale::Es,true,&a,&e,ol)]{
            app.settings.language=locale;let _=app.update(Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));settle(&mut app);
            for (kind,m,o,tag) in [(Kind::Source,Some(src.as_str()),None,"source"),(Kind::Target,Some(dst.as_str()),None,"target"),(Kind::World,None,Some(obj),"world")]{
                let stage=format!("{}-{}-{tag}",locale.code(),if dark{"dark"}else{"light"});
                let before=app.map.clone();let writes=app.project.as_ref().unwrap().db.connection().total_changes();
                let msg=pick(&app,kind,m,o,&stage,&mut defects);
                assert_eq!(app.map,before);assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),writes);
                let mut expected=before.clone();
                let old=before.connection(&first).unwrap();
                match kind{
                    Kind::Source=>assert!(expected.retarget_connection(&first,m.unwrap(),old["target_id"].as_str().unwrap())),
                    Kind::Target=>assert!(expected.retarget_connection(&first,old["source_id"].as_str().unwrap(),m.unwrap())),
                    Kind::World=>assert!(expected.set_connection_world_object(&first,o)),
                }
                let _=app.update(msg);settle(&mut app);
                assert_eq!(app.map,expected);assert_eq!(app.map.connection(&other),original_map.connection(&other));
                db.set_active_map(&app.project.as_ref().unwrap().db.map_suffix());
                assert_eq!(MapData::load(&db).unwrap(),expected);
                assert_eq!(app.map.markers,original_map.markers);
            }
            // Repaint the three *newly selected* values under this locale,
            // not just the previously selected value observed above.
            let mut el=app.main_view();let mut tree=Tree::new(el.as_widget());let mut r=software();
            let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let l=Layout::new(&n);
            let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
            el.as_widget().draw(&tree,&mut r,&theme,&style,l,mouse::Cursor::Unavailable,&viewport);
            let painted=labels(&mut r);
            let active=if painted.iter().any(|(s,_)|s==crate::i18n_catalog::tr(locale,UiKey::MapFirstMarker)){locale}else{Locale::Ru};
            let expected=crate::i18n_catalog::with_locale(active,||{
                let markers=app.map_endpoint_display_options(app.map_marker_options());
                let objects=app.map_connection_world_object_options();
                vec![markers.iter().find(|o|o.id==*src).unwrap().label.clone(),
                    markers.iter().find(|o|o.id==*dst).unwrap().label.clone(),
                    objects.iter().find(|o|o.object_id==Some(obj)).unwrap().label.clone()]
            });
            let tag=format!("{}-{}-new-selected",locale.code(),if dark{"dark"}else{"light"});
            check(&mut r,&expected,false,&tag,&mut defects);capture(&mut r,&tag,&theme);
            assert_eq!(crate::i18n_catalog::current_locale(),Locale::Ru,"deferred callback leaked locale");
        }
        let reopen=ProjectDatabase::open(db.path()).unwrap();reopen.set_active_map(&app.project.as_ref().unwrap().db.map_suffix());
        assert_eq!(MapData::load(&reopen).unwrap(),app.map);
        for source in &saved_objects{assert_eq!(reopen.get_world_object(source.id).unwrap().unwrap(),*source);}
        assert_eq!(reopen.list_pages().unwrap(),saved_pages);
        assert!(defects.is_empty(),"actual map route picker rendering defects: {defects:#?}");
        });
    }

    #[test]
    fn actual_route_endpoint_long_marker_labels_fit_and_select_exact_both_ends(){
        use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let (_dir,mut app)=project();
        let start=app.map.add_marker("Начало","location",100.,100.);
        let end=app.map.add_marker("Конец","location",400.,100.);
        let other_a=app.map.add_marker("Другой старт","location",100.,300.);
        let other_b=app.map.add_marker("Другой финиш","location",400.,300.);
        let title="Очень длинное название северного места ".repeat(5);
        let add=|app:&mut App,title:&str,id:&str,x:f64|{
            app.map.add_marker(title,"location",x,480.);
            app.map.markers.last_mut().unwrap().id=id.into();id.to_owned()
        };
        let a=add(&mut app,&format!("{title}Альфа"),"long-a-abcdef",100.);
        let b=add(&mut app,&format!("{title}Альфа"),"long-b-abcdef",250.);
        let c=add(&mut app,&format!("{title}Бета"),"long-c-abcdef",400.);
        let first=app.map.add_connection(&start,&end,"Главный маршрут").unwrap();
        let other=app.map.add_connection(&other_a,&other_b,"Другой маршрут").unwrap();
        app.map.connections[0]["legacy"]=json!({"custom":42});
        app.map.connections[0]["color"]=json!("#4C91C7");
        assert!(app.save_map());
        let original_map=app.map.clone();
        let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
        let _=app.update(Message::WindowResized(win,size.width,size.height));
        app.settings.detached_panels.clear();app.settings.detached_group_open=false;
        app.map_zoom=1.;app.map_offset=(0.,0.);
        let settle=|a:&mut App|{let _=a.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));};
        let software=||Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let labels=|r:&mut Renderer|{
            let Renderer::Secondary(skia)=r else{panic!()};let mut out=Vec::new();
            for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                if let(Some(name),Some(bounds))=(name,t.visible_bounds()){out.push((name,bounds*item.transformation()));}
            }}}
            out
        };
        let capture=|r:&mut Renderer,stage:&str|{
            if let Some(dir)=std::env::var_os("WW_MAP_ENDPOINT_FRAMES"){
                let Renderer::Secondary(skia)=r else{panic!()};
                let(w,h)=(size.width as u32,size.height as u32);
                let mut pic=tiny_skia::Pixmap::new(w,h).unwrap();let mut mask=tiny_skia::Mask::new(w,h).unwrap();
                let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(w,h),1.);
                skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&physical,&[viewport],Color::WHITE,&[]);
                for pixel in pic.data_mut().chunks_exact_mut(4){pixel.swap(0,2);}
                pic.save_png(PathBuf::from(dir).join(format!("{stage}.png"))).unwrap();
            }
        };
        let select_route=|app:&mut App,id:&str,y:f32|{
            let msg={
                let mut el=app.map_canvas(Size::new(900.,600.));let mut tree=Tree::new(el.as_widget());
                let r=software();let sz=Size::new(900.,600.);
                let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(sz,sz));
                let at=Point::new(250.,y);let mut out=Vec::new();let mut clipboard=iced::advanced::clipboard::Null;
                let mut shell=Shell::new(&mut out);
                el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),Layout::new(&n),mouse::Cursor::Available(at),&r,&mut clipboard,&mut shell,&Rectangle::with_size(sz));
                drop(shell);out.into_iter().find(|m|matches!(m,Message::MapContextSelectConnection(i)if i==id)).expect("actual route canvas click")
            };
            let _=app.update(msg);settle(app);assert_eq!(app.map_connection_selected.as_deref(),Some(id));
        };
        let mut failures=Vec::new();
        let mut pick=|app:&App,source_end:bool,target:&str,stage:&str|{
            let options=app.map_marker_options();
            let index=options.iter().position(|o|o.id==target).unwrap();
            let mut el=app.main_view();let mut tree=Tree::new(el.as_widget());let mut r=software();
            let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let l=Layout::new(&n);
            let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
            el.as_widget().draw(&tree,&mut r,&theme,&style,l,mouse::Cursor::Unavailable,&viewport);
            let old=labels(&mut r);
            let heading=if source_end{"Первая метка"}else{"Вторая метка"};
            let h=old.iter().find(|(s,_)|s==heading).expect("actual route endpoint heading").1;
            let at=Point::new(h.x+15.,h.y+h.height+12.);
            capture(&mut r,&format!("{stage}-closed"));
            let mut messages=vec![];let mut cb=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut messages);
            let down=Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
            assert_eq!(el.as_widget_mut().on_event(&mut tree,down.clone(),l,mouse::Cursor::Available(at),&r,&mut cb,&mut shell,&viewport),event::Status::Captured);
            let mut overlay=el.as_widget_mut().overlay(&mut tree,l,&r,iced::Vector::ZERO).expect("actual endpoint overlay opened");
            let menu=overlay.layout(&r,size);let ml=Layout::new(&menu);
            let mut overlay_renderer=software();
            overlay.draw(&mut overlay_renderer,&theme,&style,ml,mouse::Cursor::Available(at));
            let mut shown=labels(&mut overlay_renderer);
            shown.sort_by(|a,b|a.1.center_y().total_cmp(&b.1.center_y()));
            assert_eq!(shown.len(),options.len(),"actual menu rows: {shown:?}");
            let unique=shown.iter().map(|(s,_)|s.as_str()).collect::<HashSet<_>>();
            assert_eq!(unique.len(),shown.len(),"rendered endpoint options must be distinct");
            for (option,(label,rect)) in options.iter().zip(&shown){
                let width=board_cards::label_width(label,FONT_SMALL,false);
                if width>140.||width>rect.width||rect.x+width>h.x+160.{failures.push(format!("{stage} {} clipped ({width:.1})",option.id));}
                if option.id==start{assert_eq!(label,"Начало");}
                if option.id==end{assert_eq!(label,"Конец");}
                if option.id==a||option.id==b{
                    assert!(label.contains("Альфа"),"distinguishing name suffix lost: {label}");
                    let suffix=label.rsplit_once(" (").and_then(|(_,tail)|tail.strip_suffix(')')).expect("duplicate marker ID suffix");
                    assert!(option.id.ends_with(suffix)&&options.iter().filter(|o|o.id.ends_with(suffix)).count()==1,
                        "visible ID suffix must uniquely resolve marker {}, got {suffix:?}",option.id);
                }
                if option.id==c{
                    assert!(label.contains("Бета"),"near-identical name suffix lost: {label}");
                    assert!(!label.contains('('),"unique shortened name needs no ID: {label}");
                }
                eprintln!("{stage} {} label {label:?}, measured {width:.1}, row {rect:?}",option.id);
            }
            // The chosen field paints the same exact label as its menu row.
            let selected_id=if source_end{&app.map_connection_source}else{&app.map_connection_target};
            let selected_index=options.iter().position(|o|&o.id==selected_id).unwrap();
            let selected=&shown[selected_index].0;
            let field=old.iter().filter(|(s,b)|s==selected&&b.x>=h.x-2.&&b.x<h.x+30.)
                .min_by(|a,b|(a.1.center_y()-at.y).abs().total_cmp(&(b.1.center_y()-at.y).abs()))
                .expect("actual selected label equals native picker row").1;
            if board_cards::label_width(selected,FONT_SMALL,false)>140.||field.x+board_cards::label_width(selected,FONT_SMALL,false)>h.x+160.{
                failures.push(format!("{stage} selected label clipped"));
            }
            overlay.draw(&mut r,&theme,&style,ml,mouse::Cursor::Available(at));
            capture(&mut r,&format!("{stage}-open"));
            let rect=shown[index].1;
            let at=Point::new(rect.x+5.,rect.center_y());let cursor=mouse::Cursor::Available(at);
            overlay.on_event(Event::Mouse(mouse::Event::CursorMoved{position:at}),ml,cursor,&r,&mut cb,&mut shell);
            assert_eq!(overlay.on_event(down,ml,cursor,&r,&mut cb,&mut shell),event::Status::Captured);
            drop(overlay);drop(shell);
            messages.into_iter().find(|m|match m{
                Message::MapConnectionSource{marker_id,..}=>source_end&&marker_id==target,
                Message::MapConnectionTarget{marker_id,..}=>!source_end&&marker_id==target,_=>false
            }).expect("actual endpoint row emitted exact stable ID")
        };
        for (dark,tag) in [(true,"dark"),(false,"light")]{
            let _=app.update(Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
            select_route(&mut app,&first,100.);
            for (step,source_end,target) in [(0,true,a.as_str()),(1,false,b.as_str()),(2,false,c.as_str()),(3,true,start.as_str()),(4,false,end.as_str())]{
                let before=app.map.clone();let msg=pick(&app,source_end,target,&format!("{tag}-{step}"));
                assert_eq!(app.map,before);
                let mut expected=before.clone();
                let old=before.connection(&first).unwrap();
                let source=if source_end{target}else{old["source_id"].as_str().unwrap()};
                let dest=if source_end{old["target_id"].as_str().unwrap()}else{target};
                assert!(expected.retarget_connection(&first,source,dest));
                let _=app.update(msg);assert_eq!(app.map,expected);assert_eq!(MapData::load(&app.project.as_ref().unwrap().db).unwrap(),expected);
            }
            let before=app.map.clone();
            let invalid=pick(&app,true,&end,&format!("{tag}-same"));
            let _=app.update(invalid);assert_eq!(app.map,before);assert!(app.status.contains("саму с собой"));
            let stale=pick(&app,false,&b,&format!("{tag}-stale"));
            select_route(&mut app,&other,300.);
            let _=app.update(stale);assert_eq!(app.map,before);assert!(app.status.contains("изменились"));
            assert_eq!(app.map,original_map);
        }
        assert!(failures.is_empty(),"endpoint native labels overflow actual narrow picker: {failures:?}");
    }

    #[test]
    fn actual_visible_map_marker_caption_over_route_selects_and_removes_only_marker(){
        use iced::advanced::widget::Tree;
        let mut defects=Vec::new();
        for (zoom,dark,button,tag) in [(0.71,true,mouse::Button::Left,"71-dark-key"),(1.0,false,mouse::Button::Right,"100-light-menu")] {
            let d=tempfile::tempdir().unwrap();let path=d.path().join("map-caption.nw");let db=ProjectDatabase::open(&path).unwrap();
            let chapter=db.create_page("Рукопись",PageKind::Page,None).unwrap();db.update_page(chapter,&PagePatch{content:Some("<p>Рукопись не изменяется.</p>".into()),..Default::default()}).unwrap();
            let mut atlas=MapData::default();
            let left=atlas.add_marker("А","location",0.,200.);let right=atlas.add_marker("Б","location",450.,204.);
            let route=atlas.add_connection(&left,&right,"").unwrap();
            let caption="Северный архив";let target=atlas.add_marker(caption,"location",100.,200.);
            let unrelated=atlas.add_marker("Маяк","location",400.,360.);
            atlas.add_drawing(&[(60.,320.),(120.,345.),(180.,310.)]);
            let image=d.path().join("map-image.png");image::RgbaImage::from_pixel(600,420,image::Rgba([203,212,204,255])).save(&image).unwrap();
            let asset=db.add_asset(&image).unwrap();let asset_path=db.resolve_asset_path(&asset);let image_bytes=std::fs::read(&asset_path).unwrap();
            atlas.background_asset=asset.clone();atlas.markers.iter_mut().find(|m|m.id==unrelated).unwrap().image_path=asset.clone();
            let (map,_)=db.create_map_file_verified(None,Some(atlas.to_value())).unwrap();let pages=db.list_pages().unwrap();
            let mut expected=atlas.clone();assert!(expected.remove_marker(&target));assert_eq!(expected.connections,atlas.connections);
            settings::with_test_file(d.path().join("settings.json"),||{
                let size=Size::new(1500.,800.);let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();
                let send=|app:&mut App,m:Message|{let _=app.update(m);};
                send(&mut app,Message::MainWindowOpened(win));send(&mut app,Message::WindowResized(win,size.width,size.height));app.open_path(path.clone());
                send(&mut app,Message::SelectTab(map));app.show_pages=false;app.show_world=false;app.settings.detached_panels.clear();app.settings.detached_group_open=false;
                app.map_zoom=zoom;app.map_offset=(18.,12.);app.map_labels_visible=true;send(&mut app,Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                assert_eq!(app.map,atlas);let suffix=app.project.as_ref().unwrap().db.map_suffix();
                let mut tree=Tree::empty();let drawn=toolbar_dropdown::tests::format_labels(&app,&mut tree,size);
                assert!(drawn.iter().any(|(s,_)|s==caption),"actual foreground caption must be visible: {drawn:?}");
                // The responsive widget does not expose its internal layout
                // in the generic rect traversal. Use the actual painted text
                // origin: the renderer draws it at box+(5,3)*scale. At both
                // zooms the box starts at x=115,y=190 in model coordinates,
                // so +20,+7 lands at (140,200) inside it and on the unrelated
                // slightly sloped route (within 2px here), beyond every symbol's hit radius.
                let text=drawn.iter().find(|(t,r)|t==caption&&r.x.is_finite()&&r.y.is_finite()).expect("actual caption text origin").1;
                let label_at=Point::new(text.x+20.*zoom,text.y+7.*zoom);
                let ordinary=Point::new(label_at.x+180.*zoom,label_at.y);
                eprintln!("Audit91 {tag}: actual painted caption origin {text:?}, pointer {label_at:?}");
                toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("{tag}-initial"));
                let click=|app:&mut App,tree:&mut Tree,at:Point,b:mouse::Button|{
                    send(app,Message::PointerMoved{window_id:win,x:at.x,y:at.y});
                    let mut messages=vec![];
                    for ev in [mouse::Event::ButtonPressed(b),mouse::Event::ButtonReleased(b)]{
                        let (_,out)=toolbar_dropdown::tests::event_at(app,tree,size,at,Event::Mouse(ev));
                        for m in out{messages.push(format!("{m:?}"));send(app,m);}
                    }
                    messages
                };
                let m=click(&mut app,&mut tree,ordinary,mouse::Button::Left);assert_eq!(app.map_connection_selected.as_deref(),Some(route.as_str()),"ordinary route click {m:?}");
                assert_eq!(app.map,atlas);toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("{tag}-ordinary"));
                let m=click(&mut app,&mut tree,label_at,button);
                let chosen_marker=app.map_selected.clone();let chosen_route=app.map_connection_selected.clone();
                eprintln!("Audit91 {tag}: caption {target}, selected marker {chosen_marker:?}, route {chosen_route:?}, unrelated {route}, screen {label_at:?}, native {m:?}");
                if button==mouse::Button::Right{send(&mut app,Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));}
                toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("{tag}-picked"));
                if button==mouse::Button::Left{
                    let key=Key::Named(Named::Delete);let event=Event::Keyboard(keyboard::Event::KeyPressed{key:key.clone(),modified_key:key,physical_key:keyboard::key::Physical::Code(keyboard::key::Code::Delete),location:keyboard::Location::Standard,modifiers:Modifiers::empty(),text:None});
                    let(status,messages)=toolbar_dropdown::tests::event_at(&app,&mut tree,size,label_at,event.clone());for m in messages{send(&mut app,m);}
                    let m=App::keyboard_message(&event,status,win).expect("actual keyboard Delete relay");send(&mut app,m);
                }else{
                    let wanted=if chosen_marker.is_some(){"Удалить метку"}else{"Удалить связь"};
                    let labels=toolbar_dropdown::tests::format_labels(&app,&mut tree,size);
                    let at=labels.iter().find(|(t,r)|t==wanted&&r.x.is_finite()&&r.y.is_finite()&&r.width.is_finite()&&r.height.is_finite()).expect("actual context menu Delete label").1.center();
                    let remove=toolbar_dropdown::tests::click(&app,&mut tree,size,at).into_iter().find(|m|matches!(m,Message::MapRemovalPropose{removal:MapRemoval::Markers(_)|MapRemoval::Route(_),..})).expect("native context Delete exact action");send(&mut app,remove);
                }
                assert!(app.map_studio.confirm.is_some());assert_eq!(app.map,atlas);
                toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("{tag}-confirm"));
                let(_,confirm)=toolbar_dropdown::tests::locate(&app,&mut tree,size,false,|r|r.width>30.&&r.height>18.,|m|matches!(m,Message::MapRemovalAccept(_)));send(&mut app,confirm);
                let saved=MapData::load(&app.project.as_ref().unwrap().db).unwrap();
                eprintln!("Audit91 {tag}: saved marker ids {:?}, route ids {:?}",saved.markers.iter().map(|m|m.id.as_str()).collect::<Vec<_>>(),saved.connections.iter().map(|r|r["id"].as_str().unwrap()).collect::<Vec<_>>());
                toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,&format!("{tag}-deleted"));
                assert_eq!(saved,app.map);assert_eq!(saved.drawings,atlas.drawings);assert_eq!(saved.background_asset,atlas.background_asset);assert_eq!(saved.marker(&left),atlas.marker(&left));assert_eq!(saved.marker(&right),atlas.marker(&right));assert_eq!(saved.marker(&unrelated),atlas.marker(&unrelated));
                assert_eq!(std::fs::read(&asset_path).unwrap(),image_bytes);assert_eq!(db.list_pages().unwrap(),pages);
                let reopened=ProjectDatabase::open(&path).unwrap();reopened.set_active_map(&suffix);assert_eq!(MapData::load(&reopened).unwrap(),saved);
                if chosen_marker.as_deref()!=Some(target.as_str())||chosen_route.is_some()||saved!=expected{defects.push(format!("{tag}: visible marker caption chose marker {chosen_marker:?}, route {chosen_route:?}; saved target marker={} route={}",saved.marker(&target).is_some(),saved.connection(&route).is_some()));}
            });
        }
        assert!(defects.is_empty(),"visible marker box must select and delete only its owner: {defects:#?}");
    }

    #[test]
    fn visible_marker_caption_cache_uses_exact_current_layout_and_bounded_dense_hover(){
        use iced::widget::canvas::Program;
        let (_d,app)=project();let owner=app.map_ink_scope();
        let mut map=MapData::default();let a=map.add_marker("Северный архив","location",100.,200.);let b=map.add_marker("Порт","location",450.,204.);
        let viewport=std::cell::Cell::new(None);let images=HashMap::new();let names=HashMap::new();let empty=HashSet::new();
        let cv=MapCanvas{locale:i18n::Locale::Ru,drawing_scope:Some(owner),map:&map,selected:None,multi:&empty,zoom:1.,offset:(18.,12.),show_labels:true,name_preview:None,placing:false,linking:false,link_from:None,selected_route:None,viewport:&viewport,drawing_mode:false,erasing:false,drawing_preview:&[],eraser_preview:None,drawing_preview_color:"#FF0000",drawing_preview_width:2.,image_handles:&images,world_object_names:&names};
        let size=Size::new(1200.,700.);let bounds=Rectangle::with_size(size);let state=MapCanvasState::default();
        let renderer=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let _=cv.draw(&state,&renderer,&Theme::Dark,bounds,mouse::Cursor::Unavailable);
        let (index,rect)=state.caption_hits.borrow().as_ref().unwrap().rects[0];assert_eq!(map.markers[index].id,a);
        let at=Point::new(rect.center_x()+cv.offset.0,rect.center_y()+cv.offset.1);
        assert_eq!(cv.mouse_interaction(&state,bounds,mouse::Cursor::Available(at)),mouse::Interaction::Pointer);
        let (_,m)=cv.update(&mut MapCanvasState::default(),canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)),bounds,mouse::Cursor::Available(at));
        assert!(matches!(m,Some(Message::MapContextAt{menu:CtxMenu::MapMarker(ref id),..})if id==&a));assert_eq!(state.caption_rebuilds.get(),0);
        let selected_set=HashSet::from([a.clone()]);
        let changed=MapCanvas{zoom:0.71,offset:(40.,18.),..cv};
        let selected=MapCanvas{selected:Some(&a),multi:&selected_set,..cv};let hidden=MapCanvas{show_labels:false,..cv};
        let renamed=MapCanvas{name_preview:Some((&a,"Другое название")),..cv};let linked=MapCanvas{linking:true,link_from:Some(&b),..cv};
        let foreign=MapCanvas{drawing_scope:None,..cv};let locale=MapCanvas{locale:i18n::Locale::Ja,..cv};
        let mut modified=map.clone();assert!(modified.move_marker(&a,280.,400.));let moved=MapCanvas{map:&modified,..cv};
        {let cached=state.caption_hits.borrow();let cached=cached.as_ref().unwrap();for variant in [changed,selected,hidden,renamed,linked,foreign,locale,moved]{assert!(!cached.current(&variant,size,None));}
            assert!(!cached.current(&cv,Size::new(1190.,690.),None));assert!(!cached.current(&cv,size,Some(&b)));}
        let moved_layout=moved.marker_layout();let new_caption=moved.marker_captions(&moved_layout,None,size)[0].as_ref().unwrap().bounds;
        let new_at=Point::new(new_caption.center_x()+moved.offset.0,new_caption.center_y()+moved.offset.1);
        assert_eq!(moved.marker_caption_hit(&moved_layout,&state,new_at,size),Some(0));assert_eq!(state.caption_rebuilds.get(),1);
        assert_eq!(moved.marker_caption_hit(&moved_layout,&state,at,size),None,"old marker rectangle must not survive move");assert_eq!(state.caption_rebuilds.get(),1);
        let hidden_layout=hidden.marker_layout();assert_eq!(hidden.marker_caption_hit(&hidden_layout,&state,at,size),None);
        let selected_hidden=MapCanvas{show_labels:false,..selected};let l=selected_hidden.marker_layout();let fallback=selected_hidden.marker_caption(0,None,None,size).unwrap().bounds;
        let fallback_at=Point::new(fallback.center_x()+cv.offset.0,fallback.center_y()+cv.offset.1);
        assert_eq!(selected_hidden.marker_caption_hit(&l,&state,fallback_at,size),Some(0),"only actual selected caption remains with labels off");
        assert!(linked.marker_caption_hit(&linked.marker_layout(),&state,at,size).is_none());
        let drawing=MapCanvas{drawing_mode:true,..cv};assert!(drawing.marker_caption_hit(&drawing.marker_layout(),&state,at,size).is_none());
        let placing=MapCanvas{placing:true,..cv};assert!(placing.marker_caption_hit(&placing.marker_layout(),&state,at,size).is_none());
        // Dense real program draw seeds one exact cache; repeated native
        // mouse_interaction must not reshape 2000 names. Compare the old
        // equivalent hit path (same unchanged symbol/route methods) to the
        // current full Program input path in the same runner/fixture.
        let mut dense=MapData::default();for n in 0..2000{dense.add_marker("Очень длинная подпись места Альфа","location",(n%50)as f64*70.,(n/50)as f64*70.);}
        let dc=MapCanvas{map:&dense,offset:(0.,0.),..cv};let ds=MapCanvasState::default();let dense_size=Size::new(3500.,2800.);let dbounds=Rectangle::with_size(dense_size);
        let started=Instant::now();let _=dc.draw(&ds,&renderer,&Theme::Dark,dbounds,mouse::Cursor::Unavailable);let draw_time=started.elapsed();
        let spots:Vec<_>=ds.caption_hits.borrow().as_ref().unwrap().rects.iter().take(40).map(|(_,r)|r.center()).collect();assert_eq!(spots.len(),40);assert_eq!(ds.caption_rebuilds.get(),0);
        let old=Instant::now();for p in &spots{let model=Point::new(p.x/dc.zoom,p.y/dc.zoom);let _=std::hint::black_box(dc.marker_layout().hit(&dc,*p).is_some()||dc.route_at(model).is_some());}let old_time=old.elapsed();
        let new=Instant::now();for p in &spots{assert_eq!(dc.mouse_interaction(&ds,dbounds,mouse::Cursor::Available(*p)),mouse::Interaction::Pointer);}let new_time=new.elapsed();
        assert_eq!(ds.caption_rebuilds.get(),0,"dense hover reshaped captions instead of using the actual painted layout");
        eprintln!("Audit91 dense 2000-marker actual program draw={draw_time:?}; 40 old-equivalent pointer hits={old_time:?}; 40 current native pointer hits={new_time:?}; caption rebuilds=0");
        assert!(new_time<Duration::from_secs(2),"dense repeated hit must stay bounded");
    }

    #[test]
    fn actual_dense_marker_captions_avoid_symbols_and_other_names_preserve_drag_and_data(){
        use iced::advanced::{layout,renderer,widget::Tree,Layout};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let (_dir,mut app)=project();
        let prefix="Очень длинное название северного места ".repeat(5);
        let a=app.map.add_marker(&format!("{prefix}Альфа"),"location",100.,180.);
        let b=app.map.add_marker(&format!("{prefix}Альфа"),"character",250.,180.);
        let c=app.map.add_marker(&format!("{prefix}Бета"),"event",400.,180.);
        let short=app.map.add_marker("Край","location",100.,40.);
        let d=app.map.add_marker("Лес","location",400.,430.);
        let route=app.map.add_connection(&a,&d,"Тропа").unwrap();
        assert!(app.save_map());let original=app.map.clone();
        let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
        let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
        let _=app.update(Message::WindowResized(win,size.width,size.height));
        app.settings.detached_panels.clear();app.settings.detached_group_open=false;
        fn canvas(a:&App)->MapCanvas<'_>{MapCanvas{locale:i18n::Locale::Ru,drawing_scope:None,map:&a.map,selected:a.map_selected.as_deref(),multi:&a.map_multi,
            zoom:a.map_zoom,offset:a.map_offset,show_labels:a.map_labels_visible,name_preview:None,placing:false,linking:false,link_from:None,
            selected_route:a.map_connection_selected.as_deref(),viewport:&a.map_studio.viewport,drawing_mode:false,erasing:false,
            drawing_preview:&[],eraser_preview:None,drawing_preview_color:craftistory_core::map_model::DRAWING_COLOR,drawing_preview_width:craftistory_core::map_model::DRAWING_WIDTH as f32,
            image_handles:&a.map_image_handles,world_object_names:&a.map_world_object_names}}
        let frame=|app:&App,stage:&str|{
            let el=app.main_view();let mut tree=Tree::new(el.as_widget());let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
            let node=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(size,size));let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
            el.as_widget().draw(&tree,&mut r,&theme,&style,Layout::new(&node),mouse::Cursor::Unavailable,&viewport);
            let Renderer::Secondary(mut skia)=r else{panic!()};let mut actual=vec![];
            for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){if let RenderedText::Cached{content,..}=t{actual.push(content.clone());}}}}
            let mut pic=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();
            let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);
            skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
            for pixel in pic.data_mut().chunks_exact_mut(4){pixel.swap(0,2);}
            if let Some(dir)=std::env::var_os("WW_MAP_CAPTION_FRAMES"){pic.save_png(PathBuf::from(dir).join(format!("{stage}.png"))).unwrap();}
            actual
        };
        for (dark,tag) in [(true,"dark"),(false,"light")]{
            let _=app.update(Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
            app.map_selected=None;app.map_multi.clear();app.map_labels_visible=true;
            for z in [1.,0.4,0.3]{
                app.map_zoom=z;app.map_offset=(0.,0.);
                let painted=frame(&app,&format!("{tag}-{z}"));
                let v=app.map_studio.viewport.get().unwrap();let cv=canvas(&app);let layout=cv.marker_layout();let captions=cv.marker_captions(&layout,None,v);
                let scale=z.clamp(0.6,1.6);let label_rects=captions.iter().filter_map(|l|l.as_ref()).collect::<Vec<_>>();
                for (i,l) in label_rects.iter().enumerate(){
                    assert!(painted.contains(&l.text),"caption {} not painted by actual main view",l.text);
                    assert!(board_cards::label_width(&l.text,11.*scale,false)<=l.bounds.width-10.*scale+0.01);
                    for other in &label_rects[i+1..]{assert!(!l.bounds.expand(scale*0.5).intersects(&other.bounds.expand(scale*0.5)));}
                    for (n,m) in app.map.markers.iter().enumerate(){if !layout.hidden.contains(&n){let radius=10.*scale+1.5;let box_=Rectangle::new(Point::new(m.x as f32*z-radius,m.y as f32*z-radius),Size::new(radius*2.,radius*2.));assert!(!l.bounds.intersects(&box_));}}
                    for (p,_) in &layout.clusters{assert!(!l.bounds.intersects(&Rectangle::new(Point::new(p.x-22.,p.y-22.),Size::new(44.,44.))));}
                }
                if z==1.{
                    assert_eq!(label_rects.len(),5,"all visible sparse/dense names fit by relocation");
                    assert_eq!(captions[3].as_ref().unwrap().text,"Край");assert_eq!(captions[4].as_ref().unwrap().text,"Лес");
                    assert!(captions[..3].iter().all(|l|l.as_ref().unwrap().text.contains('…')));
                    assert!(captions[2].as_ref().unwrap().text.contains("Бета"));
                }
                // Hover and selected captions allocated before ordinary labels.
                let hover=cv.marker_captions(&layout,Some(&b),v);
                if !layout.hidden.contains(&1){assert!(hover[1].is_some(),"hover priority");}
                assert_eq!(app.map,original);
                eprintln!("{tag} {z}x: {} visible captions, {} clusters",label_rects.len(),layout.clusters.len());
            }
            app.map_zoom=1.;app.map_labels_visible=false;let _=frame(&app,&format!("{tag}-off"));app.map_labels_visible=true;
            let canvas_bounds=Rectangle::with_size(app.map_studio.viewport.get().unwrap());let mut state=MapCanvasState::default();
            let send=|app:&mut App,state:&mut MapCanvasState,at:Point,event:mouse::Event|{
                let (_,m)=canvas::Program::update(&canvas(app),state,canvas::Event::Mouse(event),canvas_bounds,mouse::Cursor::Available(at));
                let _=app.update(m.expect("real mouse action"));
            };
            let start=Point::new(250.,180.);let end=Point::new(280.,220.);
            send(&mut app,&mut state,start,mouse::Event::ButtonPressed(mouse::Button::Left));assert_eq!(app.map_selected.as_deref(),Some(b.as_str()));
            let _=frame(&app,&format!("{tag}-selected"));
            send(&mut app,&mut state,end,mouse::Event::CursorMoved{position:end});
            send(&mut app,&mut state,end,mouse::Event::ButtonReleased(mouse::Button::Left));
            let mut expected=original.clone();expected.move_marker(&b,280.,220.);assert_eq!(app.map,expected);assert_eq!(MapData::load(&app.project.as_ref().unwrap().db).unwrap(),expected);
            assert_eq!(expected.connection(&route),original.connection(&route));assert_eq!(expected.marker(&a),original.marker(&a));assert_eq!(expected.marker(&c),original.marker(&c));assert_eq!(expected.marker(&short),original.marker(&short));
            app.on_key(Key::Character("z".into()),Modifiers::CTRL,None); // map drag undo isn't defined in every version; restore by actual inverse drag.
            if app.map!=original {
                send(&mut app,&mut state,end,mouse::Event::ButtonPressed(mouse::Button::Left));
                send(&mut app,&mut state,start,mouse::Event::CursorMoved{position:start});
                send(&mut app,&mut state,start,mouse::Event::ButtonReleased(mouse::Button::Left));
            }
            assert_eq!(app.map,original);assert_eq!(MapData::load(&app.project.as_ref().unwrap().db).unwrap(),original);
        }
        // Bounded 2000-marker layout: 60px separation means no clustering.
        for n in 0..2000{app.map.add_marker("Очень длинная подпись места Альфа","location",(n%50)as f64*70.,(n/50)as f64*70.);}
        app.map_selected=None;app.map_multi.clear();app.map_zoom=1.;let cv=canvas(&app);let layout=cv.marker_layout();let started=Instant::now();let labels=cv.marker_captions(&layout,None,Size::new(3500.,2800.));
        eprintln!("2000 marker caption layout: {:?}; {} labels",started.elapsed(),labels.iter().flatten().count());
        assert!(labels.iter().flatten().count()>500);
        assert!(started.elapsed()<Duration::from_secs(8),"layout should remain bounded at 2000 markers");
    }

    #[test]
    fn parallel_reversed_routes_remain_separately_selectable_at_every_zoom() {
        let mut map=MapData::default();
        let a=map.add_marker("Высота","location",130.,40.);
        let b=map.add_marker("Долина","location",145.,420.);
        let red=map.add_connection(&a,&b,"Красная").unwrap();
        let blue=map.add_connection(&b,&a,"Синяя").unwrap();
        let before=map.to_value();
        for zoom in [0.3,1.,3.] {
            let paths=route_paths(&map,zoom);
            assert_eq!(paths.len(),2);
            for (p,id) in paths.iter().zip([&red,&blue]) {
                assert_eq!(nearest_route(&paths,p.midpoint()).and_then(|r|r.get("id")?.as_str()),Some(id.as_str()));
            }
            assert!(paths[0].midpoint().distance(paths[1].midpoint()) > 22.);
        }
        assert_eq!(map.to_value(),before);
    }

    #[test]
    fn coincident_markers_still_offer_distinct_selectable_paths() {
        let mut map=MapData::default();
        let a=map.add_marker("Та же точка","location",35.,35.);
        let b=map.add_marker("Другое место","event",35.,35.);
        let red=map.add_connection(&a,&b,"Красная").unwrap();
        let blue=map.add_connection(&a,&b,"Синяя").unwrap();
        let paths=route_paths(&map,1.);
        for (p,id) in paths.iter().zip([red,blue]) {
            assert_eq!(nearest_route(&paths,p.midpoint()).and_then(|r|r.get("id")?.as_str()),Some(id.as_str()));
            assert!(p.midpoint().distance(Point::new(35.,35.))>32.);
        }
    }

    #[test]
    fn orphan_diagnostic_preserves_record_and_can_restore_an_endpoint() {
        let (_dir,mut app)=project();
        let a=app.map.add_marker("Восстановленное место","location",50.,50.);
        let b=app.map.add_marker("Склад","location",150.,55.);
        app.map.connections.push(json!({"id":"old","target_id":b,"title":"Старая тропа","legacy":17}));
        let markers: HashSet<_>=app.map.markers.iter().map(|m|m.id.as_str()).collect();
        assert_eq!(route_problem(&app.map.connections[0],&markers),Some(RouteProblem::FirstMarker));
        assert!(route_paths(&app.map,1.).is_empty());
        app.map_context_select_connection("old".into());
        assert!(app.map_connection_source.is_empty());
        assert_eq!(app.map_connection_target,b);
        let scope=app.map_endpoint_scope();
        app.set_map_connection_endpoint(true,&a,&scope);
        let routes=route_paths(&app.map,1.);
        assert_eq!(routes.len(),1);
        assert_eq!(routes[0].data["source_id"],a);
        assert_eq!(routes[0].data["legacy"],17);
        let reopened=MapData::load(&app.project.as_ref().unwrap().db).unwrap();
        assert_eq!(reopened.connections,app.map.connections);
    }

    #[test]
    fn switching_away_from_brush_cancels_the_unfinished_stroke() {
        let (_dir,mut app)=project();
        app.apply_tool(Tool::MapDraw);
        let _=app.update(Message::MapDrawStart{x:100.,y:100.});
        let _=app.update(Message::MapDrawMove{x:140.,y:140.});
        app.apply_tool(Tool::MapSelect);
        let _=app.update(Message::MapDrawFinish);
        assert!(app.map.drawings.is_empty());
    }

    #[test]
    fn brush_palette_uses_selected_color_only_for_new_strokes() {
        let (_dir,mut app)=project();
        let chapter_before=app.editor.document().to_html();
        app.apply_tool(Tool::MapDraw);
        let _=app.update(Message::MapPaletteRing);
        assert!(app.color_window && app.map_studio.brush_palette_open);
        let _=app.update(Message::ColorSet(Some("#3975B7".into())));
        let _=app.update(Message::MapDrawStart{x:10.,y:10.});
        // Changing the next color during a stroke may not rewrite the capture.
        let _=app.update(Message::ColorSet(Some("#2E7D32".into())));
        let _=app.update(Message::MapDrawMove{x:20.,y:20.});
        let _=app.update(Message::MapDrawFinish);
        assert_eq!(drawing_color(&app.map.drawings[0]),"#3975B7");
        let _=app.update(Message::MapDrawStart{x:40.,y:40.});
        let _=app.update(Message::MapDrawFinish);
        assert_eq!(drawing_color(&app.map.drawings[0]),"#3975B7");
        assert_eq!(drawing_color(&app.map.drawings[1]),"#2E7D32");
        let reopened=MapData::load(&app.project.as_ref().unwrap().db).unwrap();
        assert_eq!(reopened.drawings,app.map.drawings);
        assert_eq!(app.editor.document().to_html(),chapter_before);
        let _=app.update(Message::ColorSet(Some("#wrong!".into())));
        assert_eq!(app.map_studio.brush_color(),"#2E7D32");
        let _=app.update(Message::ColorSet(None));
        assert_eq!(app.map_studio.brush_color(),format!("#{:06x}",pal_accent_rgb()));
        assert!(app.map_studio.selected_brush_color.is_none());
        let _=app.update(Message::ColorWindow(false));
        assert!(!app.map_studio.brush_palette_open);
    }

    #[test]
    fn opening_an_empty_atlas_is_read_only_until_first_edit() {
        let (_dir,mut app)=project();
        app.refresh_pages(); let pages=app.pages.len(); app.load_map();
        assert_eq!(app.pages.len(),pages);
        assert!(app.active_map_file.is_none() && app.map_studio.needs_file);
        app.apply_tool(Tool::AddMarker); app.cancel_map_tool();
        assert_eq!(app.pages.len(),pages);
        let _ = app.add_marker_at(70.,80.);
        assert!(app.active_map_file.is_some()); assert_eq!(app.pages.len(),pages+1);
        assert_eq!(app.project.as_ref().map(|p| MapData::load(&p.db).unwrap().markers.len()), Some(1));
    }

    #[test]
    fn actual_map_error_banners_use_typed_details_across_five_locales(){
        use crate::i18n_catalog::{UiKey,tr,format};
        use iced::advanced::widget::Tree;
        let (_dir,mut app)=project();
        let _=app.add_marker_at(70.,80.);
        let db=ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
        let key=format!("{}{}",craftistory_core::map_model::SETTING_KEY,app.project.as_ref().unwrap().db.map_suffix());
        let invalid=json!({"markers":"not an array","special":"Авторский текст"});
        db.set_project_setting(&key,&invalid).unwrap();
        assert!(!app.load_map());
        let size=Size::new(1500.,800.);app.window_w=size.width;app.window_h=size.height;
        let mut tree=Tree::new(app.main_view().as_widget());
        for locale in i18n::Locale::ALL{
            app.settings.language=locale;
            let expected=format(locale,UiKey::DrawMapReadFailed,&[("error",tr(locale,UiKey::DrawMapUnknownFormatPeriod))]).unwrap();
            let labels=toolbar_dropdown::tests::format_labels(&app,&mut tree,size);
            assert!(labels.iter().any(|(label,_)|label==&expected),"{locale:?}: missing {expected}");
            assert_eq!(app.map_studio.read_error.as_deref(),Some(tr(i18n::Locale::Ru,UiKey::DrawMapUnknownFormatPeriod)));
            assert!(!app.save_map());
            assert_eq!(db.get_project_setting(&key).unwrap(),Some(invalid.clone()));
        }
        // Render a real core map conflict (typed at the failing save), not a
        // manufactured localized display string. Original bytes must survive.
        db.set_project_setting(&key,&json!({"markers":[],"connections":[],"drawings":[]})).unwrap();
        assert!(app.load_map());
        let external=json!({"markers":[],"connections":[],"drawings":[],"other":"Авторский текст"});
        db.set_project_setting(&key,&external).unwrap();
        assert!(!app.save_map());
        for locale in i18n::Locale::ALL{
            app.settings.language=locale;
            let expected=format(locale,UiKey::DrawMapChangeNotSaved,&[("error",tr(locale,UiKey::CoreMapChangedOtherWindow))]).unwrap();
            let labels=toolbar_dropdown::tests::format_labels(&app,&mut tree,size);
            assert!(labels.iter().any(|(label,_)|label==&expected),"{locale:?}: missing {expected}");
            assert_eq!(db.get_project_setting(&key).unwrap(),Some(external.clone()));
        }
    }

    #[test]
    fn unsupported_map_records_are_not_overwritten() {
        let (_dir,mut app)=project(); app.refresh_pages(); app.load_map();
        let db=&app.project.as_ref().unwrap().db;
        let key=format!("{}{}",craftistory_core::map_model::SETTING_KEY,db.map_suffix());
        let invalid=json!({"markers":"not an array","special":42});db.set_project_setting(&key,&invalid).unwrap();
        app.load_map(); assert!(app.map_studio.read_error.is_some()); app.save_map();
        assert_eq!(app.project.as_ref().unwrap().db.get_project_setting(&key).unwrap(),Some(invalid));
    }
    #[test]
    fn actual_audit48_world_picker_native_frame_latency_and_exact_choices(){
        use crate::i18n::Locale;
        use iced::advanced::{layout,renderer,widget::Tree,Layout,Shell,Renderer as _};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        use std::hash::{Hash,Hasher};
        let profiles=tempfile::tempdir().unwrap();
        let size=Size::new(1500.,800.);let viewport=Rectangle::with_size(size);
        let software=||Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(FONT_UI)));
        let labels=|r:&mut Renderer|{
            let Renderer::Secondary(skia)=r else{panic!()};let mut out=Vec::new();
            for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                if let(Some(name),Some(bounds))=(name,t.visible_bounds()){out.push((name,bounds*item.transformation()));}
            }}}out
        };
        let reset=||MAP_PICKER_AUDIT.with(|c|c.set(MapPickerAuditStats::default()));
        let stats=||MAP_PICKER_AUDIT.with(|c|c.get());
        let report=|count:usize,phase:&str,index:usize,elapsed:std::time::Duration,view:std::time::Duration,layout:std::time::Duration,draw:std::time::Duration|{
            let s=stats();eprintln!("AUDIT48 N={count} phase={phase} sample={index} ms={:.3} view_ms={:.3} layout_ms={:.3} draw_ms={:.3} builds={} sql_queries={} sql_ms={:.3} label_ms={:.3} rows={}",elapsed.as_secs_f64()*1000.,view.as_secs_f64()*1000.,layout.as_secs_f64()*1000.,draw.as_secs_f64()*1000.,s.builds,s.queries,s.sql_ns as f64/1e6,s.label_ns as f64/1e6,s.rows);
        };
        // Large worlds now use Audit50's intentionally different searchable
        // control; this legacy native benchmark retains the unchanged small UI.
        for count in [100usize]{
            settings::with_test_file(profiles.path().join(format!("settings-{count}.json")),||{
                let (_dir,mut app)=project();let db=ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
                let cats=["Atlas North","資料館","Персонажи QA","Archiv East","物語の地域","World Test"].map(|n|db.create_category(n).unwrap());
                let tx=db.connection().unchecked_transaction().unwrap();let mut ids=Vec::new();
                for i in 0..count{
                    let cat=cats[i%cats.len()];let name=match i%5{
                        0=>"Same name 同じ記録".to_owned(),1=>format!("Very long ordinary Latin title from a distant northern region {i:05}"),
                        2=>format!("共同地域の非常に長い資料名 物語の記録 北方 {i:05}"),3=>format!("Объект номер {i:05} длинное название для карты"),
                        _=>format!("Mixed ｶﾀｶﾅ 資料 World {i:05}"),
                    };
                    tx.execute("INSERT INTO world_objects(category_id,name,short_description,description,sort_order) VALUES(?1,?2,?3,?4,?5)",(cat,name,"QA description","Synthetic story context",(i/cats.len()) as i64)).unwrap();ids.push(tx.last_insert_rowid());
                }tx.commit().unwrap();
                let add=|app:&mut App,title:&str,id:&str,x:f64,y:f64|{app.map.add_marker(title,"location",x,y);app.map.markers.last_mut().unwrap().id=id.into();id.to_owned()};
                let a=add(&mut app,"Start","a",100.,100.);let b=add(&mut app,"End","b",400.,100.);let c=add(&mut app,"Other start","c",100.,300.);let d=add(&mut app,"Other end","d",400.,300.);
                let route=app.map.add_connection(&a,&b,"Picker QA route").unwrap();let other=app.map.add_connection(&c,&d,"Other route").unwrap();
                assert!(app.map.set_connection_world_object(&route,Some(ids[0])));assert!(app.map.set_connection_world_object(&other,Some(ids[1])));assert!(app.save_map());
                app.refresh_map_world_object_names();
                let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));let _=app.update(Message::WindowResized(win,size.width,size.height));
                app.settings.detached_panels.clear();app.settings.detached_group_open=false;app.settings.language=Locale::En;app.settings.dark=true;set_dark_mode(true);app.show_pages=false;app.show_world=false;app.map_zoom=1.;app.map_offset=(0.,0.);
                let saved_map=app.map.clone();let saved_pages=db.list_pages().unwrap();
                let select=|app:&mut App,id:&str,y:f32|{
                    let msg={let sz=Size::new(900.,600.);let mut el=app.map_canvas(sz);let mut tree=Tree::new(el.as_widget());let r=software();let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(sz,sz));
                        let mut out=Vec::new();let mut cb=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut out);
                        el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),Layout::new(&n),mouse::Cursor::Available(Point::new(250.,y)),&r,&mut cb,&mut shell,&Rectangle::with_size(sz));drop(shell);out.into_iter().find(|m|matches!(m,Message::MapContextSelectConnection(n)if n==id)).expect("native real map route click")};
                    let _=app.update(msg);let _=app.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));assert_eq!(app.map_connection_selected.as_deref(),Some(id));
                };
                reset();let start=Instant::now();select(&mut app,&route,100.);report(count,"cold-select",0,start.elapsed(),Duration::ZERO,Duration::ZERO,Duration::ZERO);
                let mut tree=Tree::empty();
                // Persistent actual Iced widget tree; every application view is
                // rebuilt and laid out/drawn. Include real software raster paint.
                let frame=|app:&App,tree:&mut Tree,open:bool,phase:&str,index:usize,capture:bool|{
                    reset();let start=Instant::now();let mut el=app.main_view();tree.diff(el.as_widget());let view_time=start.elapsed();let mut r=software();let ls=Instant::now();
                    let n=el.as_widget().layout(tree,&r,&layout::Limits::new(size,size));let l=Layout::new(&n);let layout_time=ls.elapsed();let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};let ds=Instant::now();
                    el.as_widget().draw(tree,&mut r,&theme,&style,l,mouse::Cursor::Unavailable,&viewport);
                    let shown=labels(&mut r);let heading=crate::i18n_catalog::tr(app.settings.language,UiKey::MapWorldObject);let h=shown.iter().find(|(t,_)|t==heading).expect("actual World picker heading").1;let at=Point::new(h.x+15.,h.y+h.height+12.);
                    assert!(shown.iter().any(|(t,_)|t.ends_with(&format!("[#{}]",app.map.connection(app.map_connection_selected.as_deref().unwrap()).unwrap().get("world_object_id").unwrap().as_i64().unwrap()))),"selected native caption");
                    let mut out=Vec::new();let mut cb=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut out);let down=Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
                    if open{
                        assert_eq!(el.as_widget_mut().on_event(tree,down.clone(),l,mouse::Cursor::Available(at),&r,&mut cb,&mut shell,&viewport),event::Status::Captured);
                        let mut overlay=el.as_widget_mut().overlay(tree,l,&r,iced::Vector::ZERO).expect("native World dropdown opens");let menu=overlay.layout(&r,size);let ml=Layout::new(&menu);
                        r.with_layer(ml.bounds(),|r|overlay.draw(r,&theme,&style,ml,mouse::Cursor::Available(at)));drop(overlay);
                        let painted=labels(&mut r);assert!(painted.iter().filter(|(t,_)|t.contains("[#")).count()>1,"actual native popup options visible");
                        assert_eq!(el.as_widget_mut().on_event(tree,down,l,mouse::Cursor::Available(at),&r,&mut cb,&mut shell,&viewport),event::Status::Captured);
                        // The main view also contains tooltip overlays, so an
                        // empty overlay object is not proof of picker state.
                        if let Some(mut closed)=el.as_widget_mut().overlay(tree,l,&r,iced::Vector::ZERO){
                            let node=closed.layout(&r,size);let mut cr=software();closed.draw(&mut cr,&theme,&style,Layout::new(&node),mouse::Cursor::Unavailable);
                            assert!(!labels(&mut cr).iter().any(|(t,_)|t.contains("[#")),"native menu canceled without choice");
                        }
                    }
                    drop(shell);assert!(out.is_empty(),"opening/cancel must not send selection");
                    let Renderer::Secondary(mut skia)=r else{panic!()};let mut pic=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();
                    let physical=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&physical,&[viewport],palette.background.base.color,&[]);
                    report(count,phase,index,start.elapsed(),view_time,layout_time,ds.elapsed());
                    if capture{if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){toolbar_dropdown::tests::save_software_evidence(&pic,PathBuf::from(dir).join(format!("map-picker-{count}-{phase}.png")));}}
                };
                frame(&app,&mut tree,false,"cold-frame",0,true);
                for i in 0..3{frame(&app,&mut tree,false,"closed",i,i==0);}
                for i in 0..3{frame(&app,&mut tree,true,"reopen",i,i==0);}
                for (i,(id,y)) in [(&other,300.),(&route,100.),(&other,300.)].into_iter().enumerate(){reset();let start=Instant::now();select(&mut app,id,y);report(count,"warm-select",i,start.elapsed(),Duration::ZERO,Duration::ZERO,Duration::ZERO);}
                let choices=crate::i18n_catalog::with_locale(Locale::En,||app.map_connection_world_object_options());assert_eq!(choices.len(),count+1);let mut hasher=std::collections::hash_map::DefaultHasher::new();for row in &choices{row.object_id.hash(&mut hasher);row.label.hash(&mut hasher);}
                eprintln!("AUDIT48 N={count} exact_choice_hash={:016x} count={} first={:?} last={:?}",hasher.finish(),choices.len(),choices.first().unwrap().label,choices.last().unwrap().label);
                assert_eq!(choices.iter().filter_map(|o|o.object_id).collect::<HashSet<_>>().len(),count);
                let (cached_rows,charged)={let cache=app.map_world_picker_cache.borrow();let snap=cache.as_ref().expect("bounded snapshot fits fixture");(snap.options.len(),map_world_picker_cache_charge(&snap.options,&snap.key))};
                assert_eq!(cached_rows,count+1);assert!(charged<=MAP_WORLD_PICKER_CACHE_MAX_BYTES);eprintln!("AUDIT48 N={count} retained_rows={cached_rows} conservative_bytes={charged}");
                assert_eq!(app.map,saved_map);assert_eq!(MapData::load(&db).unwrap(),saved_map);assert_eq!(db.list_pages().unwrap(),saved_pages);
            });
        }
    }


    #[test]
    fn actual_audit48_picker_cache_version_locale_error_and_project_boundaries(){
        use crate::i18n::Locale;
        use std::rc::Rc;
        let td=tempfile::tempdir().unwrap();settings::with_test_file(td.path().join("settings.json"),||{
            let(_dir,mut app)=project();let original=app.project.as_ref().unwrap().db.path().to_path_buf();let db=ProjectDatabase::open(&original).unwrap();
            let cat=db.create_category("OldCat").unwrap();let a=db.create_world_object(cat,"Same port").unwrap();let b=db.create_world_object(cat,"Same port").unwrap();
            app.map.add_marker("A","location",100.,100.);app.map.add_marker("B","location",400.,100.);let ids=app.map.markers.iter().map(|m|m.id.clone()).collect::<Vec<_>>();let route=app.map.add_connection(&ids[0],&ids[1],"QA route").unwrap();
            assert!(app.map.set_connection_world_object(&route,Some(a)));assert!(app.save_map());app.refresh_map_world_object_names();
            let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));app.settings.language=Locale::En;app.settings.dark=true;set_dark_mode(true);app.show_pages=false;app.show_world=false;
            assert!(app.map_context_select_connection(route.clone()));let before_map=app.map.clone();let pages=db.list_pages().unwrap();let mut tree=iced::advanced::widget::Tree::empty();
            let choices=|app:&App|crate::i18n_catalog::with_locale(app.settings.language,||app.map_connection_world_object_options_styled());
            let label=|rows:&[MapWorldObjectOption],id:i64|rows.iter().find(|o|o.object_id==Some(id)).unwrap().label.clone();
            let visible=|app:&App,tree:&mut iced::advanced::widget::Tree,want:&str|assert!(toolbar_dropdown::tests::format_labels(app,tree,size).iter().any(|(s,_)|s==want),"actual selected picker paint missing {want:?}");
            let (old,style)=choices(&app);assert_eq!(style.shaping,iced::widget::text::Shaping::Basic);assert!(Rc::ptr_eq(&old,&choices(&app).0));visible(&app,&mut tree,&label(&old,a));let old_scope=app.map_endpoint_scope();
            // Commit by another SQLite connection changes data_version. The
            // very next actual selected picker paint must show the new name.
            db.update_world_object(a,&WorldObjectPatch{name:Some("ｶﾀｶﾅ".into()),..Default::default()}).unwrap();
            let (external,style)=choices(&app);assert!(!Rc::ptr_eq(&old,&external));assert_eq!(style.shaping,iced::widget::text::Shaping::Advanced);assert!(label(&external,a).contains("ｶﾀｶﾅ"));visible(&app,&mut tree,&label(&external,a));assert!(Rc::ptr_eq(&external,&choices(&app).0));
            let _=app.update(Message::MapConnectionWorldObject{value:Some(b),scope:old_scope});assert_eq!(app.map,before_map,"stale native scope cannot change route");
            // The identical connection does not increment its data_version,
            // therefore total_changes must invalidate independently.
            let v=app.project.as_ref().unwrap().db.connection().query_row("PRAGMA data_version",[],|r|r.get::<_,i64>(0)).unwrap();
            app.project.as_ref().unwrap().db.update_world_object(a,&WorldObjectPatch{name:Some("Local port".into()),..Default::default()}).unwrap();
            assert_eq!(app.project.as_ref().unwrap().db.connection().query_row("PRAGMA data_version",[],|r|r.get::<_,i64>(0)).unwrap(),v);
            let (local,style)=choices(&app);assert!(!Rc::ptr_eq(&external,&local));assert_eq!(style.shaping,iced::widget::text::Shaping::Basic);assert!(label(&local,a).contains("Local port"));visible(&app,&mut tree,&label(&local,a));
            app.project.as_ref().unwrap().db.rename_category(cat,"NewCat").unwrap();let (renamed,_)=choices(&app);assert!(!Rc::ptr_eq(&local,&renamed));assert!(label(&renamed,a).contains("NewCat"));visible(&app,&mut tree,&label(&renamed,a));
            app.settings.language=Locale::Ja;let (jp,style)=choices(&app);assert!(!Rc::ptr_eq(&renamed,&jp));assert_eq!(style.shaping,iced::widget::text::Shaping::Advanced);assert_eq!(jp[0].label,crate::i18n_catalog::tr(Locale::Ja,UiKey::MapUnlinked));visible(&app,&mut tree,&label(&jp,a));assert!(Rc::ptr_eq(&jp,&choices(&app).0));
            app.settings.language=Locale::En;let (en,_)=choices(&app);assert!(!Rc::ptr_eq(&jp,&en));
            // Rollback must not leave an immutable snapshot of transient rows.
            let tx=app.project.as_ref().unwrap().db.connection().unchecked_transaction().unwrap();tx.execute("UPDATE world_objects SET name='Uncommitted' WHERE id=?1",[a]).unwrap();
            let (dirty,_)=choices(&app);assert!(label(&dirty,a).contains("Uncommitted"));assert!(app.map_world_picker_cache.borrow().is_none());tx.rollback().unwrap();
            let (clean,_)=choices(&app);assert_eq!(label(&clean,a),label(&en,a));assert!(!Rc::ptr_eq(&dirty,&clean));
            // External removal of a different duplicate invalidates choices
            // without altering the selected linked ID or any map data.
            db.delete_world_object(b).unwrap();let (deleted,_)=choices(&app);assert!(!deleted.iter().any(|o|o.object_id==Some(b)));assert_eq!(app.map,before_map);visible(&app,&mut tree,&label(&deleted,a));
            // Reversible synthetic DB-schema fault: category rows load but the
            // object query fails. Incomplete/failed snapshots are never reused.
            db.connection().execute_batch("ALTER TABLE world_objects RENAME TO world_objects_audit48_missing").unwrap();
            MAP_PICKER_AUDIT.with(|c|c.set(MapPickerAuditStats::default()));let (failure,_)=choices(&app);let (failure2,_)=choices(&app);assert_eq!(failure.len(),1);assert_eq!(failure2.len(),1);assert!(!Rc::ptr_eq(&failure,&failure2));assert!(app.map_world_picker_cache.borrow().is_none());assert_eq!(MAP_PICKER_AUDIT.with(|c|c.get()).builds,2);
            db.connection().execute_batch("ALTER TABLE world_objects_audit48_missing RENAME TO world_objects").unwrap();let (restored,_)=choices(&app);assert_eq!(label(&restored,a),label(&deleted,a));visible(&app,&mut tree,&label(&restored,a));
            let check:String=db.connection().query_row("PRAGMA integrity_check",[],|r|r.get(0)).unwrap();assert_eq!(check,"ok");assert_eq!(db.list_pages().unwrap(),pages);assert_eq!(MapData::load(&db).unwrap(),before_map);
            let snapshot=app.map_world_picker_cache.borrow();let key=&snapshot.as_ref().unwrap().key;let oversized=vec![MapWorldObjectOption{object_id:Some(1),label:"X".repeat(400)};MAP_WORLD_PICKER_CACHE_MAX_ROWS];assert!(map_world_picker_cache_charge(&oversized,key)>MAP_WORLD_PICKER_CACHE_MAX_BYTES);drop(snapshot);
            // Project switch and reopening (same stable IDs may exist) must
            // discard the prior snapshot. Existing World refresh can eagerly
            // populate a NEW snapshot while opening, so verify its key/data.
            let other=td.path().join("Other.nw");let other_db=ProjectDatabase::open(&other).unwrap();other_db.create_page("Manuscript",PageKind::Page,None).unwrap();let oc=other_db.create_category("New Project").unwrap();let oid=other_db.create_world_object(oc,"SECOND_PROJECT_ONLY").unwrap();
            let epoch=app.image_project_epoch;app.open_path(other.clone());assert_eq!(app.project.as_ref().unwrap().db.path(),other.as_path(),"{}",app.status);assert_ne!(app.image_project_epoch,epoch);
            if let Some(new)=app.map_world_picker_cache.borrow().as_ref(){assert_eq!(new.key.path,other);assert!(!Rc::ptr_eq(&restored,&new.options));}
            let (different,_)=choices(&app);assert_eq!(different.len(),2);assert!(label(&different,oid).contains("SECOND"));
            let epoch=app.image_project_epoch;app.open_path(original.clone());assert_eq!(app.project.as_ref().unwrap().db.path(),original.as_path(),"{}",app.status);assert_ne!(app.image_project_epoch,epoch);
            if let Some(new)=app.map_world_picker_cache.borrow().as_ref(){assert_eq!(new.key.path,original);assert!(!Rc::ptr_eq(&different,&new.options));}
            let (reopened,_)=choices(&app);assert_eq!(label(&reopened,a),label(&restored,a));assert!(!Rc::ptr_eq(&restored,&reopened));assert!(!reopened.iter().any(|o|o.label.contains("SECOND")));
            eprintln!("AUDIT48 exact version invalidation: external/local writes, locale, rollback, removal, SQL-error bypass, project switch/reopen, bounded payload, native caption and stale scope PASS");
        });
    }

    #[test]
    fn actual_audit49_verified_route_association_rekey_external_interleavings_and_rollback(){
        use crate::i18n::Locale;
        use std::rc::Rc;
        let td=tempfile::tempdir().unwrap();
        settings::with_test_file(td.path().join("settings.json"),||{
            let(_dir,mut app)=project();
            let db=ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
            let cat=db.create_category("Audit49").unwrap();
            let a=db.create_world_object(cat,"Same place").unwrap();let b=db.create_world_object(cat,"Same place").unwrap();
            app.map.add_marker("A","location",100.,100.);app.map.add_marker("B","location",400.,100.);
            let ids=app.map.markers.iter().map(|m|m.id.clone()).collect::<Vec<_>>();
            let route=app.map.add_connection(&ids[0],&ids[1],"Audit49 route").unwrap();
            assert!(app.map.set_connection_world_object(&route,Some(a)));assert!(app.save_map());assert!(!app.map_studio.needs_file);app.refresh_map_world_object_names();
            let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));
            app.settings.language=Locale::En;app.settings.dark=true;set_dark_mode(true);app.show_pages=false;app.show_world=false;
            assert!(crate::i18n_catalog::with_locale(Locale::En,||app.map_context_select_connection(route.clone())));
            let choices=|app:&App|crate::i18n_catalog::with_locale(Locale::En,||app.map_connection_world_object_options_styled().0);
            let prior=|app:&App|crate::i18n_catalog::with_locale(Locale::En,||app.map_world_picker_prior_route_link());
            let rekey=|app:&App,key:Option<MapWorldPickerKey>|crate::i18n_catalog::with_locale(Locale::En,||app.map_world_picker_after_verified_route_link(key));
            let label=|rows:&[MapWorldObjectOption],id:i64|rows.iter().find(|o|o.object_id==Some(id)).unwrap().label.clone();
            let commit=|app:&mut App,id:i64|{assert!(matches!(app.commit_map_connection(&route,|m|m.set_connection_world_object(&route,Some(id))),MapMutationResult::Saved));assert_eq!(app.map.connection(&route).unwrap().get("world_object_id").unwrap().as_i64(),Some(id));assert_eq!(MapData::load(&db).unwrap(),app.map);};
            let mut tree=iced::advanced::widget::Tree::empty();
            let visible=|app:&App,tree:&mut iced::advanced::widget::Tree,want:&str|assert!(toolbar_dropdown::tests::format_labels(app,tree,size).iter().any(|(s,_)|s==want),"actual caption missing {want:?}");
            let patch=|s:&str|WorldObjectPatch{name:Some(s.into()),..Default::default()};
            let stable=choices(&app);let before=prior(&app).unwrap();
            let scope=app.map_endpoint_scope();MAP_PICKER_AUDIT.with(|c|c.set(MapPickerAuditStats::default()));
            let _=app.update(Message::MapConnectionWorldObject{value:Some(b),scope});
            let after=prior(&app).expect("native route-only commit rekeys");
            assert_eq!(after.data_version,before.data_version);assert_eq!(after.total_changes,before.total_changes+1);
            let still=choices(&app);assert!(Rc::ptr_eq(&stable,&still));assert_eq!(MAP_PICKER_AUDIT.with(|c|c.get()).builds,0);
            visible(&app,&mut tree,&label(&still,b));
            // These direct verified commits deterministically interleave a real
            // second SQLite writer AFTER native scope/prior capture; no mock
            // version. Stale native scope BEFORE capture is tested in Audit48.
            let key=prior(&app).unwrap();db.update_world_object(a,&patch("PreExt")).unwrap();commit(&mut app,a);rekey(&app,Some(key));
            assert!(app.map_world_picker_cache.borrow().is_none());let pre=choices(&app);assert!(!Rc::ptr_eq(&still,&pre));assert!(label(&pre,a).contains("PreExt"));visible(&app,&mut tree,&label(&pre,a));
            let key=prior(&app).unwrap();commit(&mut app,b);db.update_world_object(b,&patch("PostExt")).unwrap();rekey(&app,Some(key));
            assert!(app.map_world_picker_cache.borrow().is_none());let post=choices(&app);assert!(!Rc::ptr_eq(&pre,&post));assert!(label(&post,b).contains("PostExt"));visible(&app,&mut tree,&label(&post,b));
            let key=prior(&app).unwrap();commit(&mut app,a);rekey(&app,Some(key));assert!(Rc::ptr_eq(&post,&choices(&app)));
            db.update_world_object(a,&patch("LateExt")).unwrap();let late=choices(&app);assert!(!Rc::ptr_eq(&post,&late));assert!(label(&late,a).contains("LateExt"));visible(&app,&mut tree,&label(&late,a));
            // A same-connection World update is also ineligible for rekey.
            assert!(app.load_map());assert!(crate::i18n_catalog::with_locale(Locale::En,||app.map_context_select_connection(route.clone())));
            let refreshed=choices(&app);app.project.as_ref().unwrap().db.update_world_object(b,&patch("Local")).unwrap();
            assert!(prior(&app).is_none());
            let scope=app.map_endpoint_scope();let _=app.update(Message::MapConnectionWorldObject{value:Some(b),scope});
            let fresh=choices(&app);assert!(!Rc::ptr_eq(&refreshed,&fresh));assert!(label(&fresh,b).contains("Local"));assert_eq!(app.map.connection(&route).unwrap().get("world_object_id").unwrap().as_i64(),Some(b));visible(&app,&mut tree,&label(&fresh,b));
            // Storage explicitly rejects extra rows touched by trigger.
            let key=format!("{}{}",craftistory_core::map_model::SETTING_KEY,app.project.as_ref().unwrap().db.map_suffix()).replace(char::from(39), "''");
            db.connection().execute_batch(&format!("CREATE TRIGGER audit49_map_world_side_effect AFTER UPDATE ON project_meta WHEN NEW.key = '{key}' BEGIN UPDATE world_objects SET name='SHOULD ROLLBACK' WHERE id={a}; END;")).unwrap();
            assert!(app.load_map());assert!(crate::i18n_catalog::with_locale(Locale::En,||app.map_context_select_connection(route.clone())));
            let old=app.map.clone();let pre_fail=choices(&app);assert!(prior(&app).is_some());
            let scope=app.map_endpoint_scope();let _=app.update(Message::MapConnectionWorldObject{value:Some(a),scope});
            assert_eq!(app.map,old);assert_eq!(MapData::load(&db).unwrap(),old);assert_eq!(db.get_world_object(a).unwrap().unwrap().name,"LateExt");
            assert!(app.map_world_picker_cache.borrow().is_none(),"failed verified write discards snapshot");
            let rolled=choices(&app);assert!(!Rc::ptr_eq(&pre_fail,&rolled));assert_eq!(label(&rolled,a),label(&pre_fail,a));visible(&app,&mut tree,&label(&rolled,b));
            db.connection().execute_batch("DROP TRIGGER audit49_map_world_side_effect").unwrap();
            assert_eq!(db.connection().query_row("PRAGMA integrity_check",[],|row|row.get::<_,String>(0)).unwrap(),"ok");
            eprintln!("AUDIT49 native rekey, actual SQLite external before commit/after commit/after rekey, same-connection invalidation, trigger rollback, captions and integrity PASS");
        });
    }

    #[test]
    fn actual_audit50_large_world_search_native_input_pagination_and_exact_association(){
        use crate::i18n::Locale;
        use iced::advanced::widget::Tree;
        use keyboard::key::Code;
        let td=tempfile::tempdir().unwrap();
        let size=Size::new(1500.,800.);
        for count in [1000usize,5000]{
            settings::with_test_file(td.path().join(format!("settings-{count}.json")),||{
                let (_dir,mut app)=project();
                let db=ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
                let cats=["Atlas North","資料館","Персонажи QA","Archiv East","物語の地域","World Test"].map(|n|db.create_category(n).unwrap());
                let tx=db.connection().unchecked_transaction().unwrap();let mut ids=Vec::new();
                for i in 0..count{
                    let cat=cats[i%cats.len()];let name=match i%5{
                        0=>"Same name 同じ記録".to_owned(),1=>format!("Very long ordinary Latin title from a distant northern region {i:05}"),
                        2=>format!("共同地域の非常に長い資料名 物語の記録 北方 {i:05}"),3=>format!("Объект номер {i:05} длинное название для карты"),
                        _=>format!("Mixed ｶﾀｶﾅ 資料 World {i:05}"),
                    };
                    tx.execute("INSERT INTO world_objects(category_id,name,short_description,description,sort_order) VALUES(?1,?2,?3,?4,?5)",(cat,name,"QA description","Synthetic story context",(i/cats.len()) as i64)).unwrap();ids.push(tx.last_insert_rowid());
                }tx.commit().unwrap();
                let add=|app:&mut App,title:&str,id:&str,x:f64,y:f64|{app.map.add_marker(title,"location",x,y);app.map.markers.last_mut().unwrap().id=id.into();id.to_owned()};
                let a=add(&mut app,"Start","a",100.,100.);let b=add(&mut app,"End","b",400.,100.);
                let c=add(&mut app,"Other start","c",100.,300.);let d=add(&mut app,"Other end","d",400.,300.);
                let route=app.map.add_connection(&a,&b,"Picker QA route").unwrap();let other=app.map.add_connection(&c,&d,"Other route").unwrap();
                assert!(app.map.set_connection_world_object(&route,Some(ids[0])));assert!(app.map.set_connection_world_object(&other,Some(ids[1])));assert!(app.save_map());app.refresh_map_world_object_names();
                let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));let _=app.update(Message::WindowResized(win,size.width,size.height));
                app.settings.detached_panels.clear();app.settings.detached_group_open=false;app.settings.language=Locale::En;app.settings.dark=true;set_dark_mode(true);app.show_pages=false;app.show_world=false;app.map_zoom=1.;app.map_offset=(0.,0.);
                let saved_map=app.map.clone();let saved_pages=db.list_pages().unwrap();let mut tree=Tree::empty();
                let select=|app:&mut App,id:&str,y:f32|{
                    let msg={let sz=Size::new(900.,600.);let mut el=app.map_canvas(sz);let mut tree=Tree::new(el.as_widget());let r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(FONT_UI)));
                        let n=el.as_widget().layout(&mut tree,&r,&layout::Limits::new(sz,sz));let mut out=Vec::new();let mut cb=iced::advanced::clipboard::Null;let mut shell=Shell::new(&mut out);
                        el.as_widget_mut().on_event(&mut tree,Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),Layout::new(&n),mouse::Cursor::Available(Point::new(250.,y)),&r,&mut cb,&mut shell,&Rectangle::with_size(sz));drop(shell);out.into_iter().find(|m|matches!(m,Message::MapContextSelectConnection(n)if n==id)).expect("native route click")};
                    let _=app.update(msg);let _=app.update(Message::PopupMotionTick(Instant::now()+Duration::from_secs(1)));assert_eq!(app.map_connection_selected.as_deref(),Some(id));
                };
                let painted=|app:&App,tree:&mut Tree|toolbar_dropdown::tests::format_labels(app,tree,size);
                let label=|app:&App,tree:&mut Tree,text:&str|painted(app,tree).into_iter().find(|(s,b)|s==text&&b.y>=0.&&b.y+b.height<=size.height&&b.x>=0.&&b.x+b.width<=size.width)
                    .unwrap_or_else(||panic!("missing visible label {text:?}: {:?}",painted(app,tree))).1.center();
                let click=|app:&mut App,tree:&mut Tree,p:Point|toolbar_dropdown::tests::click(app,tree,size,p);
                let control=|app:&mut App,tree:&mut Tree,text:&str,want:&dyn Fn(&WorldSearchAction)->bool|{
                    let at=label(app,tree,text);
                    click(app,tree,at).into_iter().find(|m|matches!(m,Message::MapWorldSearch{action,..}if want(action))).unwrap_or_else(||panic!("no native search action {text:?}"))
                };
                let localized=|app:&App,key|crate::i18n_catalog::tr(app.settings.language,key);
                let open=|app:&mut App,tree:&mut Tree|{
                    let text=localized(app,UiKey::MapWorldSearchOpen);let m=control(app,tree,text,&|a|matches!(a,WorldSearchAction::Open));
                    let _=app.update(m);assert!(app.map_world_search_open());
                };
                let key=|app:&mut App,tree:&mut Tree,at:Point,k:Key,code:Code,mods:Modifiers,typed:Option<&str>|{
                    let event=Event::Keyboard(keyboard::Event::KeyPressed{key:k.clone(),modified_key:k,physical_key:keyboard::key::Physical::Code(code),location:keyboard::Location::Standard,modifiers:mods,text:typed.map(Into::into)});
                    let (status,msgs)=toolbar_dropdown::tests::event_at(app,tree,size,at,event.clone());
                    for m in msgs{let _=app.update(m);}
                    if let Some(m)=App::keyboard_message(&event,status,win){let _=app.update(m);}
                    status
                };
                let focus=|app:&mut App,tree:&mut Tree|{
                    let at=label(app,tree,localized(app,UiKey::MapWorldSearchHint));
                    for m in click(app,tree,at){let _=app.update(m);}at
                };
                let typed=|app:&mut App,tree:&mut Tree,at:Point,text:&str|{
                    for c in text.chars(){let c=c.to_string();assert_eq!(key(app,tree,at,Key::Character(c.clone().into()),Code::KeyQ,Modifiers::empty(),Some(&c)),event::Status::Captured);}
                    assert_eq!(app.map_world_search.query,text);
                };
                let frame=|app:&App,tree:&mut Tree,name:&str|{
                    let start=Instant::now();let pic=toolbar_dropdown::tests::raster(app,tree,size,1.);
                    let elapsed=start.elapsed().as_secs_f64()*1000.;
                    if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){toolbar_dropdown::tests::save_software_evidence(&pic,PathBuf::from(dir).join(format!("a50-{count}-{name}.png")));}
                    elapsed
                };
                let start=Instant::now();select(&mut app,&route,100.);let select_ms=start.elapsed().as_secs_f64()*1000.;let first=frame(&app,&mut tree,"closed");
                assert!(app.map_world_picker_cache.borrow().is_none(),"no old all-shaped option list");
                assert!(painted(&app,&mut tree).iter().any(|(s,_)|s.ends_with(&format!("[#{}]",ids[0]))));
                let start=Instant::now();open(&mut app,&mut tree);let first_open=frame(&app,&mut tree,"open");let open_ms=start.elapsed().as_secs_f64()*1000.;
                eprintln!("AUDIT50 N={count} select_ms={select_ms:.3} first_frame_ms={first:.3} first_open_frame_ms={first_open:.3} open_gesture_ms={open_ms:.3}");
                assert!(db.world_search_large(128).unwrap());
                let all=db.world_search_page("",0).unwrap();assert_eq!(all.total,count);assert_eq!(all.rows.len(),8);
                let last=db.world_search_page("",usize::MAX).unwrap();assert_eq!(last.page,(count-1)/8);assert_eq!(last.rows.len(),((count-1)%8)+1);
                let p=focus(&mut app,&mut tree);let start=Instant::now();typed(&mut app,&mut tree,p,"同じ");let query_frame=frame(&app,&mut tree,"duplicate");eprintln!("AUDIT50 N={count} duplicate_query_frame_ms={query_frame:.3} query_gesture_ms={:.3}",start.elapsed().as_secs_f64()*1000.);
                let results=db.world_search_page("同じ",0).unwrap();assert_eq!(results.total,count/5);assert!(results.rows.iter().any(|r|r.id==ids[30]));
                let stale=control(&mut app,&mut tree,&world_search_compact(results.rows.iter().find(|r|r.id==ids[30]).unwrap()),&|a|matches!(a,WorldSearchAction::Choose(Some(id))if *id==ids[30]));
                let text=localized(&app,UiKey::MapWorldSearchNext);let next=control(&mut app,&mut tree,text,&|a|matches!(a,WorldSearchAction::Page(1)));let _=app.update(next);assert_eq!(app.map_world_search.page,1);
                let _=app.update(stale.clone());assert_eq!(app.map,saved_map,"stale prior result page declined");
                let text=localized(&app,UiKey::MapWorldSearchPrevious);let previous=control(&mut app,&mut tree,text,&|a|matches!(a,WorldSearchAction::Page(0)));let _=app.update(previous);
                let m=control(&mut app,&mut tree,&world_search_compact(results.rows.iter().find(|r|r.id==ids[30]).unwrap()),&|a|matches!(a,WorldSearchAction::Choose(Some(id))if *id==ids[30]));
                let start=Instant::now();let _=app.update(m);eprintln!("AUDIT50 N={count} duplicate_save_ms={:.3}",start.elapsed().as_secs_f64()*1000.);
                assert!(!app.map_world_search_open());assert_eq!(app.map.connection(&route).unwrap().get("world_object_id").unwrap().as_i64(),Some(ids[30]));assert_eq!(MapData::load(&db).unwrap(),app.map);
                open(&mut app,&mut tree);let p=focus(&mut app,&mut tree);
                let late=format!("{:05}",count-3);let start=Instant::now();typed(&mut app,&mut tree,p,&late);let late_frame=frame(&app,&mut tree,"late");eprintln!("AUDIT50 N={count} late_query_frame_ms={late_frame:.3} query_gesture_ms={:.3}",start.elapsed().as_secs_f64()*1000.);
                let match_rows=db.world_search_page(&late,0).unwrap();assert_eq!(match_rows.total,1);assert_eq!(match_rows.rows[0].id,ids[count-3]);
                let before=app.map.clone();assert_eq!(key(&mut app,&mut tree,p,Key::Named(Named::Enter),Code::Enter,Modifiers::empty(),None),event::Status::Captured);assert_eq!(app.map,before,"Enter never implicitly links");
                let m=control(&mut app,&mut tree,&world_search_compact(&match_rows.rows[0]),&|a|matches!(a,WorldSearchAction::Choose(Some(id))if *id==ids[count-3]));let _=app.update(m);
                assert_eq!(app.map.connection(&route).unwrap().get("world_object_id").unwrap().as_i64(),Some(ids[count-3]));assert_eq!(MapData::load(&db).unwrap(),app.map);
                open(&mut app,&mut tree);let text=localized(&app,UiKey::MapWorldSearchUnlink);let m=control(&mut app,&mut tree,text,&|a|matches!(a,WorldSearchAction::Choose(None)));let _=app.update(m);
                assert!(app.map.connection(&route).unwrap().get("world_object_id").and_then(Value::as_i64).is_none());
                open(&mut app,&mut tree);let p=focus(&mut app,&mut tree);let id_query=format!("#{}",ids[0]);typed(&mut app,&mut tree,p,&id_query);
                let restored=db.world_search_page(&id_query,0).unwrap();assert_eq!(restored.total,1);
                let m=control(&mut app,&mut tree,&world_search_compact(&restored.rows[0]),&|a|matches!(a,WorldSearchAction::Choose(Some(id))if *id==ids[0]));let _=app.update(m);
                assert_eq!(app.map,saved_map);assert_eq!(MapData::load(&db).unwrap(),saved_map);assert_eq!(db.list_pages().unwrap(),saved_pages);
                // Actual focused Russian-layout Ctrl+A replaces query; Escape
                // closes only this search and does not change the route.
                open(&mut app,&mut tree);let p=focus(&mut app,&mut tree);typed(&mut app,&mut tree,p,"Объект");
                let _=toolbar_dropdown::tests::event_at(&app,&mut tree,size,p,Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::CTRL)));
                assert_eq!(key(&mut app,&mut tree,p,Key::Character("ф".into()),Code::KeyA,Modifiers::CTRL,None),event::Status::Captured);
                let _=toolbar_dropdown::tests::event_at(&app,&mut tree,size,p,Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::empty())));
                assert_eq!(key(&mut app,&mut tree,p,Key::Character("ｶ".into()),Code::KeyQ,Modifiers::empty(),Some("ｶ")),event::Status::Captured);assert_eq!(app.map_world_search.query,"ｶ");
                assert_eq!(key(&mut app,&mut tree,p,Key::Named(Named::Escape),Code::Escape,Modifiers::empty(),None),event::Status::Captured);
                assert!(!app.map_world_search_open());assert_eq!(app.map,saved_map);
                // Five locale + light/dark native frames, full-result query
                // names beyond ellipsis and exact IDs are independent of UI.
                for (locale,dark) in [(Locale::Ru,true),(Locale::En,false),(Locale::Es,true),(Locale::ZhHans,false),(Locale::Ja,true)]{
                    app.settings.language=locale;app.settings.dark=dark;set_dark_mode(dark);
                    open(&mut app,&mut tree);let p=focus(&mut app,&mut tree);typed(&mut app,&mut tree,p,"資料");
                    assert!(db.world_search_page("資料",0).unwrap().total>0);
                    frame(&app,&mut tree,&format!("locale-{locale:?}-{dark}"));
                    assert_eq!(key(&mut app,&mut tree,p,Key::Named(Named::Escape),Code::Escape,Modifiers::empty(),None),event::Status::Captured);assert!(!app.map_world_search_open());
                }
                assert_eq!(app.map,saved_map);assert_eq!(MapData::load(&db).unwrap(),saved_map);
                eprintln!("AUDIT50 N={count} exact duplicate, late title, stable ID restore, unlink, pagination, five locales, Ctrl+A/Enter/Escape native PASS");
            });
        }
    }

    #[test]
    fn actual_audit50_world_search_scope_versions_errors_and_full_tooltip(){
        use crate::i18n::Locale;
        use iced::advanced::{renderer,widget::Tree};
        use iced_tiny_skia::graphics::text::Text as RenderedText;
        let td=tempfile::tempdir().unwrap();
        settings::with_test_file(td.path().join("settings.json"),||{
            let(_dir,mut app)=project();
            let db=ProjectDatabase::open(app.project.as_ref().unwrap().db.path()).unwrap();
            let category="Проверка 資料";
            let cat=db.create_category(category).unwrap();
            let title=format!("{} уникальный хвост ÁRBOL ｶﾀｶﾅ 資料","Очень длинное название объекта ".repeat(5));
            let a=db.create_world_object(cat,&title).unwrap();let b=db.create_world_object(cat,&title).unwrap();
            let tx=db.connection().unchecked_transaction().unwrap();
            for i in 0..126{tx.execute("INSERT INTO world_objects(category_id,name,sort_order) VALUES(?1,?2,?3)",(cat,format!("Object {i:03}"),i+2)).unwrap();}
            tx.commit().unwrap();
            assert!(!db.world_search_large(128).unwrap());db.create_world_object(cat,"Object 126").unwrap();
            assert!(db.world_search_large(128).unwrap());
            let mut ids=HashSet::new();for i in 0..17{let page=db.world_search_page("",i).unwrap();assert_eq!(page.total,129);assert_eq!(page.page,i);for row in page.rows{assert!(ids.insert(row.id));}}assert_eq!(ids.len(),129);
            for query in ["уникальный хвост","árbol","ｶﾀｶﾅ","資料","проверка"]{
                let page=db.world_search_page(query,0).unwrap();
                assert!(page.rows.iter().any(|r|r.id==a)&&page.rows.iter().any(|r|r.id==b),"full-name/category query {query:?}");
            }
            assert_eq!(db.world_search_page(&format!("[#{b}]"),0).unwrap().rows[0].id,b);
            assert_eq!(db.world_search_page("Nothing at all",0).unwrap().total,0);
            let p=app.map.add_marker("A","location",100.,100.);let q=app.map.add_marker("B","location",400.,100.);let r=app.map.add_marker("C","location",400.,300.);
            let route=app.map.add_connection(&p,&q,"QA route").unwrap();let other=app.map.add_connection(&p,&r,"Other route").unwrap();
            assert!(app.map.set_connection_world_object(&route,Some(a)));assert!(app.map.set_connection_world_object(&other,Some(a)));assert!(app.save_map());app.refresh_map_world_object_names();
            let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));app.settings.language=Locale::En;app.settings.dark=true;set_dark_mode(true);app.show_pages=false;app.show_world=false;
            assert!(crate::i18n_catalog::with_locale(Locale::En,||app.map_context_select_connection(route.clone())));
            let old=app.map.clone();let mut tree=Tree::empty();
            let labels=|app:&App,tree:&mut Tree|toolbar_dropdown::tests::format_labels(app,tree,size);
            let at=|app:&App,tree:&mut Tree,name:&str|labels(app,tree).into_iter().find(|(s,b)|s==name&&b.y>=0.&&b.y+b.height<=761.).unwrap_or_else(||panic!("missing {name:?}: {:?}",labels(app,tree))).1.center();
            let get=|app:&App,tree:&mut Tree,name:&str,pred:&dyn Fn(&WorldSearchAction)->bool|{
                let point=at(app,tree,name);toolbar_dropdown::tests::click(app,tree,size,point).into_iter().find(|m|matches!(m,Message::MapWorldSearch{action,..}if pred(action))).unwrap_or_else(||panic!("no actual control {name:?}"))
            };
            let open=|app:&mut App,tree:&mut Tree|{let m=get(app,tree,"Find object",&|a|matches!(a,WorldSearchAction::Open));let _=app.update(m);assert!(app.map_world_search_open());};
            let choose=|app:&App,tree:&mut Tree,id:i64|{let row=db.world_search_row(id).unwrap().unwrap();get(app,tree,&world_search_compact(&row),&|a|matches!(a,WorldSearchAction::Choose(Some(value))if *value==id))};
            let query=|app:&mut App,text:&str|{let scope=app.map_world_search_scope();let _=app.update(Message::MapWorldSearch{scope,action:WorldSearchAction::Query(text.into())});};
            open(&mut app,&mut tree);
            let row=db.world_search_row(b).unwrap().unwrap();let hover=at(&app,&mut tree,&world_search_compact(&row));
            let _=toolbar_dropdown::tests::event_at(&app,&mut tree,size,hover,Event::Mouse(mouse::Event::CursorMoved{position:hover}));
            {
                let viewport=Rectangle::with_size(size);let cursor=mouse::Cursor::Available(hover);
                let mut el=app.main_view();tree.diff(el.as_widget());let mut rr=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(FONT_UI)));
                let node=el.as_widget().layout(&mut tree,&rr,&layout::Limits::new(size,size));let l=Layout::new(&node);let theme=app.theme();let palette=theme.extended_palette();let style=renderer::Style{text_color:palette.background.base.text};
                el.as_widget().draw(&tree,&mut rr,&theme,&style,l,cursor,&viewport);
                let mut overlay=el.as_widget_mut().overlay(&mut tree,l,&rr,iced::Vector::ZERO).expect("actual tooltip overlay");let n=overlay.layout(&rr,size);overlay.draw(&mut rr,&theme,&style,Layout::new(&n),cursor);drop(overlay);
                let Renderer::Secondary(mut skia)=rr else{panic!()};let full=world_search_full(&row);
                let mut actual=Vec::new();for layer in skia.layers(){for item in &layer.text{for t in item.as_slice(){
                    let name=match t{RenderedText::Paragraph{paragraph,..}=>paragraph.upgrade().map(|p|p.buffer().lines.iter().map(|l|l.text()).collect::<Vec<_>>().join("\n")),RenderedText::Cached{content,..}=>Some(content.clone()),_=>None};
                    if let(Some(name),Some(bounds))=(name,t.visible_bounds()){
                        if name==full{
                            if let RenderedText::Paragraph{paragraph,..}=t{
                                if let Some(p)=paragraph.upgrade(){let glyphs=p.buffer().layout_runs().flat_map(|run|run.glyphs.iter()).collect::<Vec<_>>();assert!(!glyphs.is_empty());assert_eq!(glyphs.iter().filter(|g|g.glyph_id==0).count(),0,"actual mixed-script tooltip glyph fallback");}
                            }
                        }
                        actual.push((name,bounds*item.transformation()));
                    }
                }}}
                assert!(actual.iter().any(|(s,b)|s==&full&&b.width<=360.&&b.x>=0.&&b.x+b.width<=size.width&&b.y>=0.&&b.y+b.height<=size.height),"full original name/category/ID tooltip missing {actual:?}");
                if let Some(dir)=std::env::var_os("WW_DROPDOWN_FRAME_DIR"){let mut pic=tiny_skia::Pixmap::new(1500,800).unwrap();let mut mask=tiny_skia::Mask::new(1500,800).unwrap();let phys=iced::advanced::graphics::Viewport::with_physical_size(Size::new(1500,800),1.);skia.draw::<&str>(&mut pic.as_mut(),&mut mask,&phys,&[viewport],palette.background.base.color,&[]);toolbar_dropdown::tests::save_software_evidence(&pic,PathBuf::from(dir).join("a50-full-tooltip.png"));}
            }
            let old_zoom=app.map_zoom;let point=Point::new(1400.,700.);let scroll=|app:&mut App,tree:&mut Tree,dy:f32|{
                let(st,msgs)=toolbar_dropdown::tests::event_at(app,tree,size,point,Event::Mouse(mouse::Event::WheelScrolled{delta:mouse::ScrollDelta::Lines{x:0.,y:dy}}));
                assert_eq!(st,event::Status::Captured);assert!(!msgs.iter().any(|m|matches!(m,Message::MapZoomAt{..})));for m in msgs{let _=app.update(m);}
            };
            scroll(&mut app,&mut tree,-5.);assert_eq!(app.map_zoom,old_zoom);assert_eq!(app.map,old);
            toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,"a50-inner-scroll");
            scroll(&mut app,&mut tree,20.);assert_eq!(app.map_zoom,old_zoom);
            // Old native callback cannot survive local World mutation, filter,
            // external version change, another route or cancel/reopen.
            query(&mut app,"уникальный хвост");let stale=choose(&app,&mut tree,b);
            app.project.as_ref().unwrap().db.update_world_object(b,&WorldObjectPatch{name:Some("LOCAL QA".into()),..Default::default()}).unwrap();
            let _=app.update(stale);assert_eq!(app.map,old);assert_eq!(db.world_search_page("уникальный хвост",0).unwrap().total,1);
            query(&mut app,"local qa");let stale=choose(&app,&mut tree,b);
            db.update_world_object(b,&WorldObjectPatch{name:Some("EXTERNAL QA".into()),..Default::default()}).unwrap();
            let _=app.update(stale);assert_eq!(app.map,old);
            query(&mut app,"external qa");let fresh=choose(&app,&mut tree,b);let _=app.update(fresh);assert_eq!(app.map,old,"external map stamp requires reopen");
            assert!(app.load_map());assert!(crate::i18n_catalog::with_locale(Locale::En,||app.map_context_select_connection(route.clone())));
            open(&mut app,&mut tree);query(&mut app,"external qa");let stale=choose(&app,&mut tree,b);
            assert!(crate::i18n_catalog::with_locale(Locale::En,||app.map_context_select_connection(other.clone())));let _=app.update(stale.clone());assert_eq!(app.map,old);
            assert!(crate::i18n_catalog::with_locale(Locale::En,||app.map_context_select_connection(route.clone())));open(&mut app,&mut tree);query(&mut app,"external qa");let old_callback=choose(&app,&mut tree,b);
            let cancel=get(&app,&mut tree,"Cancel",&|a|matches!(a,WorldSearchAction::Close));let _=app.update(cancel);open(&mut app,&mut tree);let _=app.update(old_callback);assert_eq!(app.map,old);
            query(&mut app,"not present");assert!(labels(&app,&mut tree).iter().any(|(s,_)|s=="No results"));
            query(&mut app,"external qa");
            db.connection().execute_batch("ALTER TABLE world_objects RENAME TO world_objects_a50_missing").unwrap();
            assert!(labels(&app,&mut tree).iter().any(|(s,_)|s=="Could not read objects. Retry the search."));toolbar_dropdown::tests::frame(&app,&mut tree,size,1.,"a50-query-error");
            db.connection().execute_batch("ALTER TABLE world_objects_a50_missing RENAME TO world_objects").unwrap();
            assert!(app.load_map());assert!(crate::i18n_catalog::with_locale(Locale::En,||app.map_context_select_connection(route.clone())));
            open(&mut app,&mut tree);query(&mut app,"external qa");let m=choose(&app,&mut tree,b);let _=app.update(m);
            assert_eq!(app.map.connection(&route).unwrap().get("world_object_id").unwrap().as_i64(),Some(b));assert_eq!(MapData::load(&db).unwrap(),app.map);
            // Same route IDs in another map are not authorization to reuse a
            // queued choice. Actual new atlas selection, with exact raw data.
            open(&mut app,&mut tree);query(&mut app,&format!("#{a}"));let old_map_event=choose(&app,&mut tree,a);
            let identical=app.map.clone();let (file,suffix)=db.create_map_file_verified(None,None).unwrap();let key=format!("{}{}",craftistory_core::map_model::SETTING_KEY,suffix);
            db.set_project_setting(&key,&identical.to_value()).unwrap();let new_raw=db.get_project_setting_raw(&key).unwrap();
            app.refresh_pages();let _=app.update(Message::TreeSelect(file));assert_eq!(app.active_map_file,Some(file));assert_eq!(app.map,identical);
            assert!(crate::i18n_catalog::with_locale(Locale::En,||app.map_context_select_connection(route.clone())));
            let _=app.update(old_map_event);assert_eq!(app.map,identical);assert_eq!(db.get_project_setting_raw(&key).unwrap(),new_raw);
            let path=td.path().join("Other.nw");let other_db=ProjectDatabase::open(&path).unwrap();other_db.create_page("Text",PageKind::Page,None).unwrap();
            app.open_path(path);let _=app.update(stale);assert_eq!(app.project.as_ref().unwrap().db.path(),other_db.path());assert_eq!(db.connection().query_row("PRAGMA integrity_check",[],|row|row.get::<_,String>(0)).unwrap(),"ok");
            eprintln!("AUDIT50 full tooltip, scroll, all 129 IDs across pages, Unicode full-name/category queries, local/external/filter/route/reopen/atlas/project stale, SQL error and DB integrity PASS");
        });
    }

}

#[cfg(test)]
#[path = "map_viewport_tests.rs"]
mod viewport_tests;

#[cfg(test)]
mod beta9_map_perf_tests {
    use super::*;
    use iced::advanced::{layout,renderer,widget::Tree,Widget};

    fn fixture()->(MapData,String,String,String,HashMap<String,ImageHandle>,HashMap<i64,String>) {
        let mut map=MapData::default();
        let west=map.add_marker("Запад WWWWW\nдлинная строка","location",-600.,125.);
        let east=map.add_marker("Восток العربية 👩‍💻","location",1200.,160.);
        let a=map.add_marker("Причал","character",100.,100.);
        let b=map.add_marker("Маяк","event",420.,145.);
        let c=map.add_marker("Холм","item",325.,355.);
        let d=map.add_marker("Кластер","organization",340.,360.);
        let e=map.add_marker("Совпадение","location",340.,360.);
        let far=map.add_marker("Дальняя метка","location",3000.,3200.);
        let far2=map.add_marker("Дальняя метка 2","event",3400.,3500.);
        let cross=map.add_connection(&west,&east,"Пересечение WWWWW\nМаршрут العربية").unwrap();
        let selected=map.add_connection_with_metadata(&a,&b,"Маршрут к маяку","#FF8800",Some(42)).unwrap();
        map.add_connection(&b,&a,"Обратная дорога");
        map.add_connection(&a,&b,"Параллельная дорога");
        map.add_connection(&c,&d,"Короткая");
        map.add_connection(&d,&e,"На месте");
        map.add_connection(&far,&far2,"Далеко за видимой частью");
        map.add_drawing(&[(-900.,270.),(1200.,290.)]);
        map.add_drawing(&[(5.,8.)]);
        map.add_drawing(&[(250.,250.),(260.,340.),(270.,250.)]);
        map.add_drawing(&[(5000.,5000.),(5100.,5150.)]);
        map.drawings.push(json!({"points":[[12.,18.],"bad",[25.,36.]],"width":40.,"color":"#EF3344","extension":17}));
        map.set_background_asset("bg");
        map.set_marker_image(&a,"portrait");
        let mut handles=HashMap::new();
        let rgba=(0..280*160).flat_map(|i|[(i%251)as u8,((i/280)%251)as u8,100,255]).collect::<Vec<_>>();
        handles.insert("bg".into(),ImageHandle::from_rgba(280,160,rgba));
        let rgba=(0..32*32).flat_map(|i|[(i%255)as u8,200,60,220]).collect::<Vec<_>>();
        handles.insert("portrait".into(),ImageHandle::from_rgba(32,32,rgba));
        let names=HashMap::from([(42,"Предмет мира: очень длинное имя WWWWW — العربية 👩‍💻".into())]);
        (map,a,selected,cross,handles,names)
    }

    fn program<'a>(map:&'a MapData,selected:Option<&'a str>,selected_route:Option<&'a str>,
        viewport:&'a std::cell::Cell<Option<Size>>,images:&'a HashMap<String,ImageHandle>,multi:&'a HashSet<String>,
        names:&'a HashMap<i64,String>,preview:&'a [(f64,f64)],zoom:f32,offset:(f32,f32),show_labels:bool)->MapCanvas<'a>{
        MapCanvas{locale:i18n::Locale::Ru,drawing_scope:None,map,selected,multi,zoom,offset,show_labels,name_preview:None,placing:false,linking:false,
            link_from:None,selected_route,viewport,drawing_mode:false,erasing:false,drawing_preview:preview,eraser_preview:None,drawing_preview_color:craftistory_core::map_model::DRAWING_COLOR,drawing_preview_width:craftistory_core::map_model::DRAWING_WIDTH as f32,image_handles:images,world_object_names:names}
    }

    fn actual_pixels(c:MapCanvas<'_>,background:bool,optimize:bool,bounds:Rectangle,clip:Rectangle,cursor:mouse::Cursor)->Vec<u8> {
        actual_pixels_dpi(c,background,optimize,bounds,clip,cursor,1.)
    }
    fn actual_pixels_dpi(c:MapCanvas<'_>,background:bool,optimize:bool,bounds:Rectangle,clip:Rectangle,cursor:mouse::Cursor,dpi:f32)->Vec<u8> {
        let physical=Size::new((1040.*dpi) as u32,(820.*dpi) as u32);
        let background=clipped_canvas(MapBackground {
            zoom:c.zoom,offset:c.offset,
            image:background.then(||(c.image_handles.get("bg").unwrap(),(280,160))),
        });
        let foreground=if optimize{crate::clipped_canvas::ordered_clipped_canvas_with_viewport(c,MapCanvas::draw_clipped)}
        else{crate::clipped_canvas::ordered_clipped_canvas_with_viewport(c,|p,_state,r,_theme,b,cur,v|p.draw_map(r,b,cur,v,false))};
        let element:Element<'_,Message>=iced::widget::stack(vec![background,foreground]).into();
        let mut r=Renderer::Secondary(iced_tiny_skia::Renderer::new(iced::Font::DEFAULT,iced::Pixels(12.)));
        let mut tree=Tree::new(element.as_widget());
        let node=element.as_widget().layout(&mut tree,&r,&layout::Limits::new(bounds.size(),bounds.size())).move_to(bounds.position());
        element.as_widget().draw(&tree,&mut r,&Theme::Light,&renderer::Style::default(),Layout::new(&node),cursor,&clip);
        let Renderer::Secondary(mut r)=r else{panic!()};
        let mut pixmap=tiny_skia::Pixmap::new(physical.width,physical.height).unwrap();
        let mut mask=tiny_skia::Mask::new(physical.width,physical.height).unwrap();
        let viewport=iced::advanced::graphics::Viewport::with_physical_size(physical,dpi as f64);
        let screen=Rectangle::with_size(Size::new(1040.,820.));
        r.draw::<&str>(&mut pixmap.as_mut(),&mut mask,&viewport,&[screen],Color::WHITE,&[]);
        pixmap.data().to_vec()
    }

    #[test]
    fn actual_map_eraser_held_preview_matches_released_pixels_and_never_writes_early(){
        let td=tempfile::tempdir().unwrap();let path=td.path().join("map-eraser-preview.nw");
        let db=ProjectDatabase::open(&path).unwrap();db.create_page("Глава",PageKind::Page,None).unwrap();
        let mut map=MapData::default();
        map.drawings.push(json!({"points":[[0,100],[1000,100]],"width":4.,"color":"#ce3322","meta":{"preserve":"this"}}));
        // A nearby second line must stay untouched on a one-line sweep.
        map.drawings.push(json!({"points":[[0,200],[1000,200]],"width":2.,"color":"#224477"}));
        let (mapfile,_)=db.create_map_file_verified(None,Some(map.to_value())).unwrap();drop(db);
        let (mut app,_)=App::new();app.open_path(path);let _=app.update(Message::SelectTab(mapfile));
        assert!(app.map_view);assert_eq!(app.map.drawings,map.drawings);
        let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));
        let _=app.update(Message::WindowResized(win,1500.,800.));
        // Select the real palette entry through its painted control.
        let _=app.update(Message::MapBrushPalette);let _=app.update(Message::MapPaletteRing);
        let mut tree=Tree::empty();let (_,m)=toolbar_dropdown::tests::locate(&app,&mut tree,Size::new(1500.,800.),true,
            |b|(b.height-TOOL_BTN).abs()<0.2&&b.width>100.,|m|matches!(m.map_ink_intent(),Message::MapEraserToggle));
        let _=app.update(m);assert!(app.map_studio.erasing&&app.map_drawing_mode);
        let bounds=Rectangle::new(Point::new(31.,37.),Size::new(900.,720.));
        let center=Point::new(bounds.x+450.,bounds.y+320.);
        fn current(app:&App)->MapCanvas<'_>{
            MapCanvas{locale:i18n::Locale::Ru,drawing_scope:None,map:&app.map,selected:None,multi:&app.map_multi,zoom:app.map_zoom,offset:app.map_offset,
                show_labels:false,name_preview:None,placing:false,linking:false,link_from:None,selected_route:None,
                viewport:&app.map_studio.viewport,drawing_mode:app.map_drawing_mode,erasing:app.map_studio.erasing,
                drawing_preview:&app.map_drawing_points,eraser_preview:app.map_studio.eraser_preview.as_ref(),
                drawing_preview_color:app.map_studio.stroke_color(),drawing_preview_width:app.map_studio.stroke_width(),image_handles:&app.map_image_handles,world_object_names:&app.map_world_object_names}
        }
        let raw=|app:&App|app.project.as_ref().unwrap().db.get_project_setting(&format!("{}{}",craftistory_core::map_model::SETTING_KEY,app.project.as_ref().unwrap().db.map_suffix())).unwrap().unwrap();
        let writes=|app:&App|app.project.as_ref().unwrap().db.connection().total_changes();
        let original=app.map.drawings.clone();let original_raw=raw(&app);
        for (zoom,dpi) in [(0.3f32,1.),(1.,1.25),(3.,2.)]{
            app.map_zoom=zoom;app.map_offset=(450.-500.*zoom,320.-100.*zoom);
            let before=actual_pixels_dpi(current(&app),false,true,bounds,bounds,mouse::Cursor::Unavailable,dpi);
            let writes_before=writes(&app);let mut state=MapCanvasState::default();
            let send=|app:&mut App,state:&mut MapCanvasState,at:Point,event:mouse::Event|{
                let (status,msg)=canvas::Program::update(&current(app),state,canvas::Event::Mouse(event),bounds,mouse::Cursor::Available(at));
                assert_eq!(status,event::Status::Captured);let _=app.update(msg.expect("actual canvas gesture"));
            };
            // Fast move crosses the center line, then a short turn. No extra
            // movement event is required for a release at the delivered endpoint.
            let start=Point::new(center.x,center.y-20.);let end=Point::new(center.x,center.y+12.);
            send(&mut app,&mut state,start,mouse::Event::ButtonPressed(mouse::Button::Left));
            assert_eq!(writes(&app),writes_before);assert_eq!(raw(&app),original_raw);
            let turned=Point::new(start.x+0.25,start.y+0.25);
            send(&mut app,&mut state,turned,mouse::Event::CursorMoved{position:turned});
            assert_eq!(app.map_drawing_points.len(),2,"subpixel move must not be discarded at {zoom}x");
            send(&mut app,&mut state,end,mouse::Event::CursorMoved{position:end});
            assert!(app.map_studio.eraser_preview.as_ref().unwrap().fragments(0).is_some());
            assert!(app.map_studio.eraser_preview.as_ref().unwrap().fragments(1).is_none());
            assert_eq!(app.map.drawings,original);assert_eq!(writes(&app),writes_before);assert_eq!(raw(&app),original_raw);
            let held=actual_pixels_dpi(current(&app),false,true,bounds,bounds,mouse::Cursor::Unavailable,dpi);
            assert_ne!(before,held,"eraser must visibly remove ink before release at {zoom}x");
            let pixel=|pixels:&[u8],x:f32,y:f32|{let row=(y*dpi) as usize;let col=(x*dpi) as usize;let width=(1040.*dpi) as usize;let i=(row*width+col)*4;pixels[i..i+4].to_vec()};
            // Ink at the center disappears, nearby ink survives outside the 18px diameter.
            assert_ne!(pixel(&before,center.x,center.y),pixel(&held,center.x,center.y));
            for dx in [-14.,14.]{assert_eq!(pixel(&before,center.x+dx,center.y),pixel(&held,center.x+dx,center.y));}
            assert_eq!(pixel(&before,center.x-12.,center.y),pixel(&held,center.x-12.,center.y));
            // An optional actual Iced frame with the same hover cursor on both
            // sides of release (the circle is not a painted replacement layer).
            let hover=mouse::Cursor::Available(end);
            let held_hover=actual_pixels_dpi(current(&app),false,true,bounds,bounds,hover,dpi);
            send(&mut app,&mut state,end,mouse::Event::ButtonReleased(mouse::Button::Left));
            assert!(app.map_studio.eraser_preview.is_none()&&app.map_drawing_points.is_empty());
            assert_eq!(app.map.drawings.len(),3);assert_eq!(app.map.drawings[2],original[1]);
            assert!(writes(&app)>writes_before);assert_eq!(MapData::load(&app.project.as_ref().unwrap().db).unwrap().drawings,app.map.drawings);
            let committed=actual_pixels_dpi(current(&app),false,true,bounds,bounds,mouse::Cursor::Unavailable,dpi);
            let commit_hover=actual_pixels_dpi(current(&app),false,true,bounds,bounds,hover,dpi);
            assert_eq!(held,committed,"held preview and commit pixels differ at zoom {zoom}, DPI {dpi}");
            assert_eq!(held_hover,commit_hover,"held hover and commit pixels differ at zoom {zoom}, DPI {dpi}");
            if zoom==1. {if let Some(dir)=std::env::var_os("WW_MAP_ERASER_PREVIEW_FRAME_DIR"){
                let dir=PathBuf::from(dir);let width=(1040.*dpi) as u32;let height=(820.*dpi) as u32;
                for (name,data) in [("map-before",before),("map-held",held_hover),("map-released",commit_hover)]{
                    tiny_skia::Pixmap::from_vec(data,tiny_skia::IntSize::from_wh(width,height).unwrap()).unwrap().save_png(dir.join(format!("{name}.png"))).unwrap();
                }
            }}
            let erased=app.map.drawings.clone();app.on_key(Key::Character("z".into()),Modifiers::CTRL,None);
            assert_eq!(app.map.drawings,original);assert_eq!(raw(&app),original_raw);
            app.on_key(Key::Character("y".into()),Modifiers::CTRL,None);assert_eq!(app.map.drawings,erased);
            app.on_key(Key::Character("z".into()),Modifiers::CTRL,None);assert_eq!(app.map.drawings,original);
            // Clicking, then cancelling an eraser preview, must leave raw data
            // and undo stack untouched even with a non-default pan/zoom.
            let writes_before=writes(&app);let mut state=MapCanvasState::default();
            send(&mut app,&mut state,center,mouse::Event::ButtonPressed(mouse::Button::Left));
            assert!(app.map_studio.eraser_preview.as_ref().unwrap().fragments(0).is_some());
            send(&mut app,&mut state,center,mouse::Event::ButtonPressed(mouse::Button::Right));
            assert!(app.map_studio.eraser_preview.is_none());assert_eq!(app.map.drawings,original);assert_eq!(writes(&app),writes_before);
        }
        // Real Canvas can queue fast events before App processes Start.
        // The empty preview in that batch cannot reset the pointer grab.
        app.map_zoom=1.;app.map_offset=(450.-500.,320.-100.);
        let mut state=MapCanvasState::default();let mut messages=Vec::new();
        let start=Point::new(center.x,center.y-20.);let end=Point::new(center.x,center.y+12.);
        let writes_before=writes(&app);
        {
            let canvas=current(&app);
            for (event,at) in [(mouse::Event::ButtonPressed(mouse::Button::Left),start),
                (mouse::Event::CursorMoved{position:end},end),(mouse::Event::ButtonReleased(mouse::Button::Left),end)] {
                let (status,msg)=canvas::Program::update(&canvas,&mut state,canvas::Event::Mouse(event),bounds,mouse::Cursor::Available(at));
                assert_eq!(status,event::Status::Captured);messages.push(msg.expect("batched eraser gesture"));
            }
        }
        assert!(matches!(messages.as_slice(),[Message::MapDrawStart{..},Message::MapDrawMove{..},Message::MapEraseFinishAt{..}]));
        assert_eq!(writes(&app),writes_before);assert_eq!(raw(&app),original_raw);
        for msg in messages {let _=app.update(msg);}
        assert_eq!(app.map.drawings.len(),3);assert_eq!(app.map.drawings[2],original[1]);
        app.on_key(Key::Character("z".into()),Modifiers::CTRL,None);assert_eq!(app.map.drawings,original);
    }

    #[test]
    fn actual_flat_routes_visible_and_native_selection_keeps_exact_routes(){
        use iced::widget::canvas::Program;
        let mut defects=Vec::new();
        for (z,dark,tag) in [(0.71,true,"71-dark"),(1.,false,"100-light")] {
            let td=tempfile::tempdir().unwrap();let path=td.path().join("flat-routes.nw");
            let db=ProjectDatabase::open(&path).unwrap();db.create_page("Глава",PageKind::Page,None).unwrap();
            let mut atlas=MapData::default();
            let a=atlas.add_marker("A","location",80.,120.);let b=atlas.add_marker("B","location",650.,120.);
            let c=atlas.add_marker("C","location",500.,210.);let d=atlas.add_marker("D","location",500.,630.);
            let e=atlas.add_marker("E","location",80.,320.);let f=atlas.add_marker("F","location",320.,500.);
            let h=atlas.add_connection_with_metadata(&a,&b,"","#E84C31",None).unwrap();
            let v=atlas.add_connection_with_metadata(&c,&d,"","#3779CF",None).unwrap();
            let s=atlas.add_connection_with_metadata(&e,&f,"","#19A05B",None).unwrap();
            atlas.add_drawing(&[(20.,650.),(50.,670.),(120.,635.)]);
            let (page,_)=db.create_map_file_verified(None,Some(atlas.to_value())).unwrap();drop(db);
            settings::with_test_file(td.path().join("settings.json"),||{
                let (mut app,_)=App::new();app.open_path(path.clone());let _=app.update(Message::SelectTab(page));
                let _=app.update(Message::Tool(if dark{Tool::SetDark}else{Tool::SetLight}));
                assert_eq!(app.map,atlas);let suffix=app.project.as_ref().unwrap().db.map_suffix();
                let viewport=std::cell::Cell::new(None);let images=HashMap::new();let multi=HashSet::new();let names=HashMap::new();
                let bounds=Rectangle::new(Point::new(31.,37.),Size::new(900.,720.));
                let offset=(18.,12.);
                let mut no_routes=atlas.clone();no_routes.connections.clear();
                let control=actual_pixels(program(&no_routes,None,None,&viewport,&images,&multi,&names,&[],z,offset,false),false,true,bounds,bounds,mouse::Cursor::Unavailable);
                let mut only_sloped=atlas.clone();only_sloped.connections.retain(|r|r["id"]==s.as_str());
                let sloped=actual_pixels(program(&only_sloped,None,None,&viewport,&images,&multi,&names,&[],z,offset,false),false,true,bounds,bounds,mouse::Cursor::Unavailable);
                let save=|name:&str,data:&Vec<u8>|{if let Some(dir)=std::env::var_os("WW_FLAT_ROUTE_FRAMES"){
                    tiny_skia::Pixmap::from_vec(data.clone(),tiny_skia::IntSize::from_wh(1040,820).unwrap()).unwrap().save_png(PathBuf::from(dir).join(format!("{tag}-{name}.png"))).unwrap();
                }};
                save("control",&control);save("sloped-only",&sloped);
                let pixels_changed=|data:&[u8],at:Point|{let x=at.x.round() as usize;let y=at.y.round() as usize;
                    (y-7..=y+7).flat_map(|row|(x-16..=x+16).map(move|col|(row*1040+col)*4)).filter(|&i|data[i..i+4]!=control[i..i+4]).count()};
                let screen=|x:f32,y:f32|Point::new(bounds.x+offset.0+x*z,bounds.y+offset.1+y*z);
                let cases=[("horizontal",&h,screen(360.,120.)),("vertical",&v,screen(500.,420.)),("sloped",&s,screen(200.,410.))];
                let base=program(&atlas,None,None,&viewport,&images,&multi,&names,&[],z,offset,false);
                let idle=actual_pixels(base,false,true,bounds,bounds,mouse::Cursor::Unavailable);
                let reference=actual_pixels(base,false,false,bounds,bounds,mouse::Cursor::Unavailable);
                assert_eq!(idle,reference,"application hull culling and raw reference diverge");
                save("idle",&idle);
                for (kind,id,at) in cases {
                    let cv=program(&atlas,None,None,&viewport,&images,&multi,&names,&[],z,offset,false);
                    let mut state=MapCanvasState::default();
                    assert_eq!(cv.mouse_interaction(&state,bounds,mouse::Cursor::Available(at)),mouse::Interaction::Pointer);
                    let (_,msg)=cv.update(&mut state,canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),bounds,mouse::Cursor::Available(at));
                    let msg=msg.expect("native route selection");let _=app.update(msg);assert_eq!(app.map_connection_selected.as_deref(),Some(id.as_str()));
                    let selected=program(&atlas,None,Some(id),&viewport,&images,&multi,&names,&[],z,offset,false);
                    let active=actual_pixels(selected,false,true,bounds,bounds,mouse::Cursor::Unavailable);
                    let ref_active=actual_pixels(selected,false,false,bounds,bounds,mouse::Cursor::Unavailable);
                    assert_eq!(active,ref_active,"active culling differs");
                    save(&format!("{kind}-selected"),&active);
                    let idle_count=pixels_changed(&idle,at);let active_count=pixels_changed(&active,at);
                    eprintln!("Audit92 {tag} {kind}: route {id}, native selection exact, ordinary pixels={idle_count}, active pixels={active_count}, screen {at:?}");
                    if idle_count==0 || active_count==0 {defects.push(format!("{tag} {kind}: idle {idle_count}, active {active_count}"));}
                    assert_eq!(app.map,atlas);
                }
                let reopened=ProjectDatabase::open(&path).unwrap();reopened.set_active_map(&suffix);
                assert_eq!(MapData::load(&reopened).unwrap(),atlas);
            });
        }
        assert!(defects.is_empty(),"positive-length visible routes missing in software raster: {defects:?}");
    }

    #[test]
    fn flat_route_strokes_respect_partial_canvas_clip_at_fractional_dpi(){
        let mut map=MapData::default();
        let a=map.add_marker("A","location",-300.,220.);let b=map.add_marker("B","location",1000.,220.);
        let c=map.add_marker("C","location",350.,-300.);let d=map.add_marker("D","location",350.,950.);
        let h=map.add_connection_with_metadata(&a,&b,"","#E84C31",None).unwrap();
        map.add_connection_with_metadata(&c,&d,"","#3779CF",None).unwrap();
        let mut empty=map.clone();empty.connections.clear();
        let viewport=std::cell::Cell::new(None);let images=HashMap::new();let names=HashMap::new();let multi=HashSet::new();
        let bounds=Rectangle::new(Point::new(31.,37.),Size::new(900.,720.));
        let clip=Rectangle::new(Point::new(180.,140.),Size::new(500.,360.));
        for dpi in [1.0,1.5,2.0] {
            let draw=|map:&MapData,selected:Option<&str>,clip:Rectangle|actual_pixels_dpi(program(map,None,selected,&viewport,&images,&multi,&names,&[],1.,(18.,12.),false),false,true,bounds,clip,mouse::Cursor::Unavailable,dpi);
            let before=draw(&empty,None,clip);
            let actual=draw(&map,Some(&h),clip);
            let full=draw(&map,Some(&h),bounds);
            let w=(1040.*dpi) as usize;
            let mut inside=0;let mut outside=0;let mut core_diff=0;
            for (i,(a,b)) in before.chunks_exact(4).zip(actual.chunks_exact(4)).enumerate(){
                let x=(i%w)as f32/dpi;let y=(i/w)as f32/dpi;
                if a!=b {
                    if x>=clip.x-1.&&x<clip.x+clip.width+1.&&y>=clip.y-1.&&y<clip.y+clip.height+1.{inside+=1;}else{outside+=1;}
                }
                if x>clip.x+3.&&x<clip.x+clip.width-3.&&y>clip.y+3.&&y<clip.y+clip.height-3.&&b!=&full[i*4..(i+1)*4]{core_diff+=1;}
            }
            eprintln!("Audit92 fractional DPI {dpi}: route pixels inside clip {inside}, outside {outside}, interior reference diffs {core_diff}");
            assert!(inside>1000);assert_eq!(outside,0);assert_eq!(core_diff,0);
        }
    }

    #[test]
    fn exact_map_pixels_for_crossing_routes_label_order_clusters_pan_zoom_and_real_rgba(){
        let(map,selected,route,cross,images,names)=fixture();
        let viewport=std::cell::Cell::new(None);let multi=HashSet::from([selected.clone()]);
        let bounds=Rectangle::new(Point::new(31.,37.),Size::new(900.,720.));
        let partial=Rectangle::new(Point::new(120.,92.),Size::new(650.,510.));
        let preview=[(-120.,260.),(120.,240.),(900.,275.)];
        let cases = [
            (0.15,(0.,0.),bounds,false,true,0),(0.3,(0.,0.),bounds,true,true,0),(0.65,(0.,0.),bounds,false,true,0),
            (1.,(0.,0.),bounds,true,true,0),(1.5,(-110.,-80.),bounds,false,true,0),(3.,(-320.,-280.),partial,true,true,0),
            (1.,(420.,80.),bounds,false,true,0),(1.,(-220.,-290.),bounds,true,true,0),(1.,(-2800.,-3100.),bounds,true,true,0),
            (0.65,(-20.,80.),partial,false,true,0),(1.,(0.,0.),partial,true,false,0),(1.5,(-120.,-120.),partial,true,true,1),
            (1.,(0.,0.),bounds,true,true,2),(1.,(0.,0.),bounds,false,true,3),(1.,(0.,155.),partial,false,true,0),
            (1.,(-1400.,0.),partial,true,true,0),
        ];
        for (i,(zoom,offset,clip,bg,labels,interaction)) in cases.into_iter().enumerate(){
            let mut canvas=program(&map,Some(&selected),Some(&route),&viewport,&images,&multi,&names,&preview,zoom,offset,labels);
            if interaction==1 {canvas.linking=true;canvas.link_from=Some(&selected);}
            if interaction==2 {canvas.name_preview=Some((&selected,"Черновик имени — WWWWW 👩‍💻"));}
            if interaction==3 {canvas.drawing_mode=true;canvas.selected_route=Some(&cross);}
            let cursor=mouse::Cursor::Available(Point::new(231.,157.));
            eprintln!("pixel case {i}");
            let original=actual_pixels(canvas,bg,false,bounds,clip,cursor);
            let optimized=actual_pixels(canvas,bg,true,bounds,clip,cursor);
            assert_eq!(optimized,original,"map pixel mismatch case {i}, zoom={zoom}, offset={offset:?}");
            assert!(optimized.chunks_exact(4).any(|p|p!=[255,255,255,255]));
        }
    }

    #[test]
    fn canonical_curve_samples_and_nearest_route_match_original_for_all_lanes(){
        let data=json!({"id":"route"});
        for n in 0..2000 {
            let a=Point::new(-2000.+((n*7919)%5000)as f32,-1500.+((n*3571)%4000)as f32);
            let b=if n%9==0{a}else{Point::new(-2000.+((n*5311)%5000)as f32,-1500.+((n*1277)%4000)as f32)};
            let lane=((n%15)as f32-7.)*24.;
            let current=RouteGeometry::new(&data,a,b,lane);
            let original=route_curve(a,b,lane);
            assert_eq!(current.points(),original);
            assert_eq!(current.midpoint(),RoutePath{data:&data,points:original}.midpoint());
        }
        let(map,_,_,_,_,_)=fixture();
        for zoom in [0.15,0.3,0.65,1.,1.5,3.] {
            let original=route_paths(&map,zoom);let fast=route_geometries(&map,zoom);
            for i in 0..2000 {
                let p=Point::new(-650.+((i*127)%1950)as f32*zoom,-350.+((i*103)%1400)as f32*zoom);
                assert_eq!(nearest_route_geometry(&fast,p),nearest_route(&original,p),"zoom={zoom} point={p:?}");
            }
            for route in &original {
                for &p in &route.points {assert_eq!(nearest_route_geometry(&fast,p),nearest_route(&original,p));}
            }
        }
        let visible=Rectangle::new(Point::ORIGIN,Size::new(900.,720.));
        let crossing=RouteGeometry::new(&data,Point::new(-500.,200.),Point::new(1500.,200.),0.);
        assert!(map_shape_visible(crossing.hull,&visible,9.));
        let offscreen=RouteGeometry::new(&data,Point::new(3000.,2000.),Point::new(3200.,2200.),0.);
        assert!(!map_shape_visible(offscreen.hull,&visible,9.));
    }

    #[test]
    fn dynamic_caption_occupancy_index_preserves_every_original_candidate_in_global_order(){
        let mut original=RouteLabelOccupancy::new(false);
        let mut optimized=RouteLabelOccupancy::new(true);
        for n in 0..4000 {
            let mid=Point::new(((n*397)%3000)as f32-1500.,((n*599)%2200)as f32-1100.);
            let scale=0.65+(n%13)as f32*0.05;
            let w=(n%250+5)as f32*scale;let h=19.*scale;
            let candidates=[(5.*scale,-9.*scale),(-w-5.*scale,-9.*scale),(5.*scale,9.*scale),(-w-5.*scale,9.*scale),(5.*scale,-28.*scale),(-w-5.*scale,-28.*scale)]
                .map(|(x,y)|Rectangle::new(Point::new(mid.x+x,mid.y+y),Size::new(w,h)));
            let want=candidates.iter().copied().find(|r|!original.intersects(*r)).or_else(||(n%17==0).then_some(candidates[0]));
            let got=candidates.iter().copied().find(|r|!optimized.intersects(*r)).or_else(||(n%17==0).then_some(candidates[0]));
            assert_eq!(got,want,"caption {n}");
            if let Some(r)=want {original.push(r);optimized.push(r);}
        }
        let large=Rectangle::new(Point::new(-100000.,-100000.),Size::new(300000.,3000.));
        original.push(large);optimized.push(large);
        for p in [Point::new(-99800.,-99800.),Point::new(128.,256.),Point::new(4000.,4000.)] {
            let r=Rectangle::new(p,Size::new(40.,20.));
            assert_eq!(optimized.intersects(r),original.intersects(r));
        }
        assert_eq!(optimized.rects,original.rects);
    }
}

#[cfg(test)]
#[test]
fn exposed_map_pencil_and_eraser_are_real_scoped_strip_controls() {
    let td=tempfile::tempdir().unwrap();
    settings::with_test_file(td.path().join("settings.json"),||{
        let path=td.path().join("Map tools.nw");let db=ProjectDatabase::open(&path).unwrap();
        db.create_page("Глава",PageKind::Page,None).unwrap();
        let (map,_)=db.create_map_file_verified(None,Some(MapData::default().to_value())).unwrap();drop(db);
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(path);
        let _=app.update(Message::SelectTab(map));assert!(app.map_view);
        let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));
        let pen_rect=|b:Rectangle|(b.width-TOOL_BTN).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1;
        for align in [settings::ToolbarAlignment::Left,settings::ToolbarAlignment::Center,settings::ToolbarAlignment::Right]{
            let _=app.update(Message::SetToolbarAlignment(align));
            let _=app.update(Message::MapBrushPalette);assert!(app.map_drawing_mode);
            let mut tree=iced::advanced::widget::Tree::empty();
            let color=app.map_studio.brush_color().into_owned();
            let find=|m:&Message,eraser:bool|matches!(m.map_ink_intent(),Message::MapScopedAction{action,..} if matches!(action.as_ref(),Message::MapAdjacentTool(value) if *value==eraser));
            let finish_message=|m:&Message|matches!(m.map_ink_intent(),Message::MapScopedAction{action,..} if matches!(action.as_ref(),Message::Tool(Tool::MapSelect)));
            let (finish,_)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,
                |b|(b.width-DRAW_FINISH_W).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1,finish_message);
            let (b,erase)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,pen_rect,|m|find(m,true));
            assert!(b.x>=0.&&b.y>=0.&&b.x+b.width<=size.width&&b.y+b.height<=size.height);
            assert!(b.y+b.height<=finish.y+0.1,"eraser must be above finish");
            let _=app.update(erase.clone());assert!(app.map_studio.erasing&&app.map_drawing_mode);
            let (b,pencil)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,pen_rect,|m|find(m,false));
            assert!(b.y+b.height<=finish.y+0.1,"pencil must be above finish");
            let _=app.update(pencil);assert!(!app.map_studio.erasing&&app.map_drawing_mode);
            assert_eq!(app.map_studio.brush_color(),color);
            // Real Finish action exits; old scoped event cannot start a mode.
            let (_,finish)=toolbar_dropdown::tests::locate(&app,&mut tree,size,true,
                |b|(b.width-DRAW_FINISH_W).abs()<0.1&&(b.height-TOOL_BTN).abs()<0.1,finish_message);
            let _=app.update(finish);assert!(!app.map_drawing_mode);
            let _=app.update(erase);assert!(!app.map_drawing_mode&&!app.map_studio.erasing);
        }
    });
}

#[cfg(test)]
#[test]
fn native_ctrl_history_routes_to_map_in_strip_palette_and_after_exit() {
    use keyboard::key::Code;
    let td=tempfile::tempdir().unwrap();
    settings::with_test_file(td.path().join("settings.json"),||{
        let path=td.path().join("Native map history.nw");let db=ProjectDatabase::open(&path).unwrap();
        db.create_page("Глава",PageKind::Page,None).unwrap();
        let (map,_)=db.create_map_file_verified(None,Some(MapData::default().to_value())).unwrap();drop(db);
        let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let _=app.update(Message::MainWindowOpened(win));app.open_path(path);
        let _=app.update(Message::SelectTab(map));assert!(app.map_view);
        let size=Size::new(1500.,800.);let _=app.update(Message::WindowResized(win,size.width,size.height));
        let _=app.update(Message::MapBrushPalette);assert!(app.map_drawing_mode);
        let _=app.update(Message::MapDrawStart{x:0.,y:0.});
        let _=app.update(Message::MapDrawMove{x:12.,y:15.});
        let _=app.update(Message::MapDrawFinish);
        let strokes=app.map.drawings.clone();assert_eq!(strokes.len(),1);
        let markers=app.map.markers.clone();let connections=app.map.connections.clone();
        let mut tree=iced::advanced::widget::Tree::empty();
        let mut native=|app:&mut App,code,letter,mods|toolbar_dropdown::tests::actual_history_key(app,&mut tree,size,win,code,letter,mods);
        native(&mut app,Code::KeyZ,"я",Modifiers::CTRL);assert!(app.map.drawings.is_empty());
        native(&mut app,Code::KeyY,"н",Modifiers::CTRL);assert_eq!(app.map.drawings,strokes);
        let _=app.update(Message::MapPaletteRing);assert!(app.map_studio.brush_palette_open);
        native(&mut app,Code::KeyZ,"z",Modifiers::CTRL);assert!(app.map.drawings.is_empty());
        native(&mut app,Code::KeyY,"y",Modifiers::CTRL);assert_eq!(app.map.drawings,strokes);
        native(&mut app,Code::KeyZ,"я",Modifiers::CTRL);assert!(app.map.drawings.is_empty());
        native(&mut app,Code::KeyZ,"Я",Modifiers::CTRL|Modifiers::SHIFT);assert_eq!(app.map.drawings,strokes);
        native(&mut app,Code::KeyZ,"z",Modifiers::CTRL);assert!(app.map.drawings.is_empty());
        native(&mut app,Code::KeyY,"н",Modifiers::CTRL);assert_eq!(app.map.drawings,strokes);
        assert!(app.map_studio.brush_palette_open);
        let _=app.update(Message::Tool(Tool::MapSelect));assert!(!app.map_drawing_mode);
        native(&mut app,Code::KeyZ,"я",Modifiers::CTRL);assert!(app.map.drawings.is_empty());
        native(&mut app,Code::KeyY,"н",Modifiers::CTRL);assert_eq!(app.map.drawings,strokes);
        assert_eq!(app.map.markers,markers);assert_eq!(app.map.connections,connections);
    });

}
