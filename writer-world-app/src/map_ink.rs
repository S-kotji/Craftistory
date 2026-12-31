//! Partial-stroke erasing and reversible gestures for the separate map drawing layer.
use super::*;
use crate::i18n_catalog::{UiKey,t,f};
const MAX_POINTS:usize=8192;
const GESTURES:usize=24;
const HISTORY_POINTS:usize=250_000;
pub(super) const ERASER_SCREEN_WIDTH:f32=18.;

#[derive(Clone, Debug)]
pub(super) enum Change {
    Added(Vec<(usize,Value)>),
    Removed(Vec<(usize,Value)>),
    Replaced(Vec<Replacement>),
}
#[derive(Clone, Debug)]
pub(super) struct Replacement { index:usize, original:Value, fragments:Vec<Value> }
impl Change {
    fn entries(&self)->&[(usize,Value)] {match self{Self::Added(v)|Self::Removed(v)=>v,Self::Replaced(_)=> &[]}}
    fn inserts(&self,undo:bool)->bool {matches!(self,Self::Added(_))!=undo}
    fn points(&self)->usize {
        let n=|v:&Value|v["points"].as_array().map_or(0,Vec::len);
        match self{Self::Replaced(edits)=>edits.iter().map(|e|n(&e.original)+e.fragments.iter().map(n).sum::<usize>()).sum(),
            _=>self.entries().iter().map(|(_,v)|n(v)).sum()}
    }
    // Return input ranges for sparse replacements. Validate each original
    // or fragment sequence before building the borrowed transaction.
    fn replacement_ranges(edits:&[Replacement],existing:&[Value],undo:bool)->Option<Vec<(usize,usize)>> {
        if edits.is_empty(){return None;}
        let mut original_end=0usize;let mut live_end=0usize;
        let mut ranges=Vec::with_capacity(edits.len());
        for edit in edits {
            let gap=edit.index.checked_sub(original_end)?;
            let start=live_end.checked_add(gap)?;
            let end=start.checked_add(if undo {edit.fragments.len()}else{1})?;
            let actual=existing.get(start..end)?;
            if undo {
                if actual!=edit.fragments.as_slice(){return None;}
            } else if actual!=std::slice::from_ref(&edit.original){return None;}
            ranges.push((start,end));live_end=end;original_end=edit.index.checked_add(1)?;
        }
        Some(ranges)
    }
    /// Borrow every surviving JSON record in original order. Refuse an index
    /// mismatch before the transaction, rather than deleting an unrelated item.
    fn planned<'a>(&'a self,existing:&'a [Value],undo:bool)->Option<Vec<&'a Value>> {
        if let Self::Replaced(edits)=self {
            let ranges=Self::replacement_ranges(edits,existing,undo)?;
            let mut next=Vec::with_capacity(existing.len());
            let mut cursor=0;
            for (edit,(start,end)) in edits.iter().zip(ranges) {
                next.extend(existing[cursor..start].iter());
                if undo {next.push(&edit.original);}else{next.extend(edit.fragments.iter());}
                cursor=end;
            }
            next.extend(existing[cursor..].iter());
            return Some(next);
        }
        let entries=self.entries();
        if entries.is_empty() || entries.windows(2).any(|p|p[0].0>=p[1].0){return None;}
        if self.inserts(undo) {
            let count=existing.len().checked_add(entries.len())?;
            if entries.last()?.0>=count{return None;}
            let mut retained=existing.iter();
            let mut added=entries.iter().peekable();
            let mut next=Vec::with_capacity(count);
            for i in 0..count {
                if added.peek().is_some_and(|(index,_)|*index==i){next.push(&added.next()?.1);}
                else{next.push(retained.next()?);}
            }
            Some(next)
        }else{
            for (index,value) in entries {if existing.get(*index)!=Some(value){return None;}}
            let mut removed=entries.iter().peekable();
            let mut next=Vec::with_capacity(existing.len().saturating_sub(entries.len()));
            for (i,value) in existing.iter().enumerate(){
                if removed.peek().is_some_and(|(index,_)|*index==i){removed.next();}
                else{next.push(value);}
            }
            Some(next)
        }
    }
    fn apply_local(&self,existing:&mut Vec<Value>,undo:bool){
        if let Self::Replaced(edits)=self {
            let ranges=Self::replacement_ranges(edits,existing,undo).expect("replacement already verified before commit");
            let mut retained=std::mem::take(existing).into_iter();
            let mut cursor=0;
            for (edit,(start,end)) in edits.iter().zip(ranges) {
                existing.extend(retained.by_ref().take(start-cursor));
                for _ in start..end {let _=retained.next();}
                if undo {existing.push(edit.original.clone());}else{existing.extend(edit.fragments.iter().cloned());}
                cursor=end;
            }
            existing.extend(retained);
            return;
        }
        if self.inserts(undo){restore_indexed_records(existing,self.entries().to_vec());}
        else {
            let mut removed=self.entries().iter().peekable();
            let mut i=0;
            existing.retain(|_|{
                let keep=!removed.peek().is_some_and(|(index,_)|*index==i);
                if !keep{removed.next();}
                i+=1;keep
            });
        }
    }
}
#[derive(Debug,Default)]
pub(super) struct History {
    target:Option<MapWorkspaceTarget>,
    undo:Vec<Change>,
    redo:Vec<Change>,
}
fn push(stack:&mut Vec<Change>,change:Change){
    stack.push(change);
    while stack.len()>GESTURES || (stack.len()>1 && stack.iter().map(Change::points).sum::<usize>()>HISTORY_POINTS){stack.remove(0);}
}
impl History{
    fn bind(&mut self,target:Option<MapWorkspaceTarget>){
        if self.target!=target{self.undo.clear();self.redo.clear();self.target=target;}
    }
    fn normal(&mut self,target:Option<MapWorkspaceTarget>,change:Change){
        self.bind(target);self.redo.clear();push(&mut self.undo,change);
    }
}
// Only fragments produced by the partial eraser may carry these endpoint flags.
// A legacy stroke without them keeps its original butt caps and miter joins.
// Unknown data at the same key is unsupported, not silently overwritten.
const CUT_CAPS_KEY:&str="ww_ink_cut_caps_v1";
pub(super) fn cut_caps(record:&Value)->Option<(bool,bool)> {
    let Some(value)=record.get(CUT_CAPS_KEY)else{return Some((false,false));};
    let fields=value.as_object()?;
    if fields.len()!=2{return None;}
    Some((fields.get("start")?.as_bool()?,fields.get("end")?.as_bool()?))
}
fn validated_coords(record:&Value)->Option<Vec<(f64,f64)>> {
    cut_caps(record)?;
    let raw=record.get("points")?.as_array()?;
    if raw.is_empty(){return None;}
    raw.iter().map(|p|{
        let p=p.as_array()?;if p.len()!=2{return None;}
        let (x,y)=(p[0].as_f64()?,p[1].as_f64()?);
        (x.is_finite()&&y.is_finite()&&(x as f32).is_finite()&&(y as f32).is_finite()).then_some((x,y))
    }).collect::<Option<Vec<_>>>()
}
fn rendered_width(record:&Value,points:usize,zoom:f32)->f64 {
    // Matches the dot and path widths at all camera scales, in map units.
    let minimum=if points==1{1.6}else{0.5};
    drawing_width(record).max(minimum/zoom as f64)
}
fn clip_record(i:usize,record:&Value,path:&ink_annotations::EraserPath,zoom:f32)->Result<Option<Replacement>,()> {
    let coords=validated_coords(record).ok_or(())?;
    let raw=record["points"].as_array().expect("validated point array");
    let width=rendered_width(record,coords.len(),zoom);
    let Some(parts)=path.clip(&coords,width)else{return Ok(None);};
    let (old_start,old_end)=cut_caps(record).expect("validated cap flags");
    let fragments=parts.into_iter().map(|part|{
        let mut fragment=record.clone();
        // Round only artificial cut ends: expansion by half the stroke
        // width then matches the visible eraser circle on a straight line.
        // Re-erasing retains true original caps only if that end survived.
        let start=part.first().is_some_and(|p|p.original!=Some(0)||old_start);
        let end=part.last().is_some_and(|p|p.original!=Some(coords.len()-1)||old_end);
        if start || end || record.get(CUT_CAPS_KEY).is_some(){
            fragment[CUT_CAPS_KEY]=serde_json::json!({"start":start,"end":end});
        }
        fragment["points"]=Value::Array(part.into_iter().map(|p|
            p.original.map_or_else(||serde_json::json!([p.xy.0,p.xy.1]),|j|raw[j].clone())
        ).collect());fragment
    }).collect();
    Ok(Some(Replacement{index:i,original:record.clone(),fragments}))
}
fn clipped_records(records:&[Value],points:&[(f64,f64)],zoom:f32)->(Vec<Replacement>,usize){
    if points.is_empty() || !zoom.is_finite() || zoom<=0.{return (Vec::new(),0);}
    let path=ink_annotations::EraserPath::new(points,ERASER_SCREEN_WIDTH as f64/zoom as f64,1.,1.);
    let mut edits=Vec::new();let mut unsupported=0;
    for (i,record) in records.iter().enumerate(){match clip_record(i,record,&path,zoom){
        Ok(Some(edit))=>edits.push(edit),Ok(None)=>{},Err(())=>unsupported+=1,
    }}
    (edits,unsupported)
}

// Press builds a model-space bounding-box index once. Each movement queries
// only the new swept segment and recalculates those candidate records using
// the complete gesture; the draw loop borrows the sparse replacement cache.
// The persistent records remain immutable until the release transaction.
type Hull=(f64,f64,f64,f64);
fn join_hull(a:Hull,b:Hull)->Hull{(a.0.min(b.0),a.1.min(b.1),a.2.max(b.2),a.3.max(b.3))}
fn intersects(a:Hull,b:Hull)->bool{a.0<=b.2&&b.0<=a.2&&a.1<=b.3&&b.1<=a.3}
fn expand_hull(h:Hull,r:f64)->Hull{(h.0-r,h.1-r,h.2+r,h.3+r)}
fn segment_hull(a:(f64,f64),b:(f64,f64))->Hull{(a.0.min(b.0),a.1.min(b.1),a.0.max(b.0),a.1.max(b.1))}
#[derive(Debug)]
struct StrokeIndex {hull:Hull,kind:StrokeIndexKind}
#[derive(Debug)]
enum StrokeIndexKind {Leaf(Vec<(usize,Hull)>),Branch(Box<StrokeIndex>,Box<StrokeIndex>)}
impl StrokeIndex {
    fn build(mut entries:Vec<(usize,Hull)>)->Option<Self>{
        let hull=entries.iter().map(|e|e.1).reduce(join_hull)?;
        let kind=if entries.len()<=8{StrokeIndexKind::Leaf(entries)}else{
            let x=(hull.2-hull.0)>=(hull.3-hull.1);
            let axis=|e:&(usize,Hull)|if x{e.1.0*0.5+e.1.2*0.5}else{e.1.1*0.5+e.1.3*0.5};
            let mid=entries.len()/2;
            entries.select_nth_unstable_by(mid,|a,b|axis(a).total_cmp(&axis(b)));
            let right=entries.split_off(mid);
            StrokeIndexKind::Branch(Box::new(Self::build(entries)?),Box::new(Self::build(right)?))
        };
        Some(Self{hull,kind})
    }
    fn query(&self,hull:Hull,out:&mut Vec<usize>){
        if !intersects(hull,self.hull){return;}
        match &self.kind{
            StrokeIndexKind::Leaf(entries)=>out.extend(entries.iter().filter(|e|intersects(hull,e.1)).map(|e|e.0)),
            StrokeIndexKind::Branch(a,b)=>{a.query(hull,out);b.query(hull,out);}
        }
    }
}
#[derive(Debug)]
pub(super) struct EraserPreview {
    index:Option<StrokeIndex>,
    edits:std::collections::BTreeMap<usize,Replacement>,
    source_len:usize,
    unsupported:usize,
    zoom:f32,
}
impl EraserPreview {
    fn new(records:&[Value],zoom:f32)->Self{
        let entries=records.iter().enumerate().filter_map(|(i,record)|{
            let coords=validated_coords(record)?;
            let hull=coords.iter().map(|&p|segment_hull(p,p)).reduce(join_hull)?;
            Some((i,expand_hull(hull,rendered_width(record,coords.len(),zoom)*0.5)))
        }).collect::<Vec<_>>();
        let unsupported=records.len()-entries.len();
        Self{index:StrokeIndex::build(entries),edits:std::collections::BTreeMap::new(),source_len:records.len(),unsupported,zoom}
    }
    /// Number of candidate records, for dense-drawing regression diagnostics.
    fn update(&mut self,records:&[Value],points:&[(f64,f64)],zoom:f32)->usize{
        let Some(&last)=points.last()else{return 0;};
        let previous=points.iter().rev().nth(1).copied().unwrap_or(last);
        let mut candidates=Vec::new();
        if let Some(index)=&self.index{index.query(expand_hull(segment_hull(previous,last),ERASER_SCREEN_WIDTH as f64/(2.*zoom as f64)),&mut candidates);}
        if candidates.is_empty(){return 0;}
        let path=ink_annotations::EraserPath::new(points,ERASER_SCREEN_WIDTH as f64/zoom as f64,1.,1.);
        for &i in &candidates{
            if let Some(record)=records.get(i){
                // Full path recalculation makes newly exposed ends identical
                // to the final one-shot commit, even at turns and repeat hits.
                match clip_record(i,record,&path,zoom){
                    Ok(Some(edit))=>{self.edits.insert(i,edit);},
                    _=>{self.edits.remove(&i);},
                }
            }
        }
        candidates.len()
    }
    pub(super) fn fragments(&self,index:usize)->Option<&[Value]>{self.edits.get(&index).map(|edit|edit.fragments.as_slice())}
}
impl App {
    pub(super) fn map_eraser_toggle(&mut self){
        // Only the open pencil menu owns this choice now. A delayed click
        // delivered after Escape, mode switching, or closure is inert.
        if !self.map_view || !self.map_drawing_mode || self.map_studio.erasing ||
            !self.color_window || !self.map_studio.brush_palette_open || !self.map_mutation_allowed(){return;}
        self.ctx=None;self.cancel_map_tool();
        self.map_studio.erasing=true;
        self.map_drawing_mode=true;
        self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawMapEraserStatus);
    }
    pub(super) fn map_adjacent_tool(&mut self,eraser:bool){
        // The palette and the exposed strip have distinct routes. The old
        // palette guard stays strict; adjacent actions cannot restart a mode.
        if !self.map_view||!self.map_drawing_mode||self.map_studio.brush_palette_open
            ||self.map_studio.erasing==eraser||!self.map_mutation_allowed(){return;}
        self.ctx=None;
        self.cancel_map_tool();
        self.map_studio.erasing=eraser;
        self.map_drawing_mode=true;
        self.set_notice_label(i18n_notice::Kind::General,if eraser{UiKey::DrawMapEraserStatus}else{UiKey::DrawMapPencilEscape});
    }
    pub(super) fn cancel_map_eraser_on_transform(&mut self){
        if self.map_studio.erasing && !self.map_drawing_points.is_empty() {
            self.cancel_map_drawing_gesture();
            self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawMapEraserTransformed);
        }
    }
    pub(super) fn start_map_eraser_preview(&mut self){
        let mut preview=EraserPreview::new(&self.map.drawings,self.map_zoom);
        preview.update(&self.map.drawings,&self.map_drawing_points,self.map_zoom);
        self.map_studio.eraser_preview=Some(preview);
    }
    pub(super) fn extend_map_eraser_preview(&mut self,point:(f64,f64))->bool{
        if !point.0.is_finite()||!point.1.is_finite(){self.cancel_map_drawing_gesture();return false;}
        if self.map_drawing_points.last()==Some(&point){return true;}
        if self.map_drawing_points.len()>=MAX_POINTS{
            // Never silently stop erasing while the cursor is still moving.
            self.cancel_map_drawing_gesture();
            self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawMapEraserLong);
            return false;
        }
        self.map_drawing_points.push(point);
        if self.map_studio.eraser_preview.as_ref().is_some_and(|p|p.source_len!=self.map.drawings.len()||p.zoom!=self.map_zoom){
            self.cancel_map_drawing_gesture();
            self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawMapEraserMapChanged);return false;
        }
        if let Some(preview)=&mut self.map_studio.eraser_preview{
            preview.update(&self.map.drawings,&self.map_drawing_points,self.map_zoom);
        }
        true
    }
    pub(super) fn cancel_map_drawing_gesture(&mut self){
        self.map_studio.native_ink_gesture=None;
        self.map_studio.eraser_preview=None;
        if self.pending_map_stroke.is_none(){self.map_drawing_points.clear();}
    }
    pub(super) fn map_drawing_added(&mut self,before:usize){
        if before<self.map.drawings.len(){
            let change=Change::Added(self.map.drawings.iter().enumerate().skip(before).map(|(i,v)|(i,v.clone())).collect());
            let target=self.current_map_target();
            self.map_studio.ink_history.normal(target,change);
            self.map_studio.bump_ink_scope();
        }
    }
    fn commit_map_ink_change(&mut self,change:&Change,undo:bool)->bool{
        if !self.map_mutation_allowed(){return false;}
        if self.map_drag.is_some()||self.map_studio.needs_file{return self.map_save_failed(i18n_notice::Arg::catalog(UiKey::DrawMapSourceUnavailable,vec![]));}
        let Some(next)=change.planned(&self.map.drawings,undo)else{return self.map_save_failed(i18n_notice::Arg::catalog(UiKey::DrawMapHistoryStale,vec![]));};
        let Some(project)=&self.project else{return false;};
        let result=self.map.save_drawings_verified_snapshot(&project.db,self.active_map_file,&next);
        match result {
            Ok((previous,committed))=>{
                // Ink operations may merge an external marker/route edit.
                // Only advance the full-model snapshot when the exact old
                // bytes matched; otherwise the local non-ink model is stale.
                let current=self.current_map_target();
                if let Some((epoch,target,expected))=self.map_studio.save_snapshot.as_mut() {
                    if *epoch==self.image_project_epoch && current.as_ref()==Some(target) && *expected==previous {
                        *expected=Some(committed);
                    }
                }
                change.apply_local(&mut self.map.drawings,undo);self.map_studio.save_error=None;self.invalidate_map_removal();true
            }
            Err(error)=>self.map_save_failed(crate::i18n_core_error::core_error_arg(&error))
        }
    }
    pub(super) fn finish_map_eraser(&mut self)->bool{
        if !self.map_view || !self.map_studio.erasing || self.pending_map_stroke.is_some(){return false;}
        let points=std::mem::take(&mut self.map_drawing_points);
        let preview=self.map_studio.eraser_preview.take();
        if points.is_empty(){return true;}
        // Clear/undo/reload always cancel the gesture. Each cached replacement
        // still checks its exact original JSON in Change::planned, and the DB
        // transaction independently verifies the entire old drawing array.
        let (edits,unsupported)=match preview {
            Some(p) if p.source_len==self.map.drawings.len()&&p.zoom==self.map_zoom=>(p.edits.into_values().collect(),p.unsupported),
            Some(_)=>{self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawMapEraserMapChanged);return false;},
            // Legacy reducer-only calls with no preview keep the authoritative
            // one-shot path; normal mouse gestures always build the index.
            None=>clipped_records(&self.map.drawings,&points,self.map_zoom),
        };
        if edits.is_empty(){
            if unsupported>0{self.set_notice(i18n_notice::Kind::General,UiKey::DrawMapUnsupportedStrokes,&[("unsupported",&unsupported.to_string())]);}
            return true;
        }
        let count=edits.len();
        let change=Change::Replaced(edits);
        if !self.commit_map_ink_change(&change,false){self.status.push_str(t(UiKey::DrawMapFailedSuffix));return false;}
        let target=self.current_map_target();
        self.map_studio.ink_history.normal(target,change);
        self.set_notice(i18n_notice::Kind::General,UiKey::DrawMapChangedCount,&[("count",&count.to_string())]);
        if unsupported>0{self.status.push_str(&f(UiKey::DrawMapUnsupportedSuffix,&[("unsupported",&unsupported.to_string())]));}
        true
    }
    /// Clear the entire drawing layer as one verified, reversible operation.
    pub(super) fn clear_map_ink(&mut self)->bool {
        if self.map.drawings.is_empty(){return true;}
        let change=Change::Removed(self.map.drawings.iter().cloned().enumerate().collect());
        if !self.commit_map_ink_change(&change,false){return false;}
        self.cancel_map_drawing_gesture();
        let target=self.current_map_target();
        self.map_studio.ink_history.normal(target,change);
        self.set_notice_label(i18n_notice::Kind::General,UiKey::DrawMapCleared);
        true
    }
    pub(super) fn map_ink_history_step(&mut self,redo:bool,legacy:bool){
        if !self.map_view || !self.map_mutation_allowed(){return;}
        self.cancel_map_drawing_gesture();
        let target=self.current_map_target();
        self.map_studio.ink_history.bind(target);
        let mut fallback=false;
        let change=(if redo{self.map_studio.ink_history.redo.pop()}else{self.map_studio.ink_history.undo.pop()})
            .or_else(|| if !redo&&legacy{
                fallback=true;
                self.map.drawings.last().map(|value|Change::Added(vec![(self.map.drawings.len()-1,value.clone())]))
            }else{None});
        let Some(change)=change else{self.set_notice_label(i18n_notice::Kind::General,if redo{UiKey::DrawMapNothingRedo}else{UiKey::DrawMapNothingUndo});return;};
        let success=self.commit_map_ink_change(&change,!redo);
        if success{
            if redo{push(&mut self.map_studio.ink_history.undo,change);}
            else{push(&mut self.map_studio.ink_history.redo,change);}
            self.set_notice_label(i18n_notice::Kind::General,if redo{UiKey::DrawMapRedone}else{UiKey::DrawMapUndone});
        }else if !fallback{
            if redo{self.map_studio.ink_history.redo.push(change);}
            else{self.map_studio.ink_history.undo.push(change);}
        }
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn partial_eraser_sparse_replacements_preserve_opaque_records_and_exact_inverse(){
        let records=vec![
            serde_json::json!({"points":[[0,0],[100,0]],"color":"#012345","width":2,"meta":{"a":[true,3]}}),
            serde_json::json!({"points":[[50,1]],"width":2}),
            serde_json::json!({"points":[[40,0,"unknown"],[60,0]],"width":2}),
            serde_json::json!({"points":[[0,100],[100,100]],"width":4}),
        ];
        let (edits,unsupported)=clipped_records(&records,&[(50.,-10.),(50.,10.)],1.);
        assert_eq!(unsupported,1);assert_eq!(edits.len(),2);
        assert_eq!(edits[0].fragments.len(),2);assert!(edits[1].fragments.is_empty());
        let change=Change::Replaced(edits);
        let next=change.planned(&records,false).unwrap();
        assert_eq!(next.len(),4);
        assert_eq!(next[0]["points"][0],records[0]["points"][0]);
        assert_eq!(next[1]["points"][1],records[0]["points"][1]);
        assert_eq!(next[0]["meta"],records[0]["meta"]);assert_eq!(next[1]["width"],records[0]["width"]);
        assert_eq!(next[2],&records[2]);assert_eq!(next[3],&records[3]);
        let mut current=records.clone();
        change.apply_local(&mut current,false);
        assert!(next.into_iter().eq(current.iter()));
        let clipped=current.clone();
        let mut stale=current.clone();stale[1]["width"]=serde_json::json!(4);
        assert!(change.planned(&stale,true).is_none());
        change.apply_local(&mut current,true);assert_eq!(current,records);
        change.apply_local(&mut current,false);assert_eq!(current,clipped);
        // Screen-constant eraser diameter at 2x zoom.
        let (edits,_)=clipped_records(&records,&[(50.,-10.),(50.,10.)],2.);
        let first=edits[0].fragments[0]["points"][1][0].as_f64().unwrap();
        assert!((first-44.5).abs()<1e-8);
        let (miss,_)=clipped_records(&records,&[(0.,200.)],1.);assert!(miss.is_empty());
    }
    #[test]
    fn cut_caps_match_screen_gap_and_survive_repeated_erase_without_changing_original_ends(){
        let original=serde_json::json!({"points":[[0,0],[1000,0]],"width":4,"color":"#ce3322","custom":{"kept":true}});
        assert_eq!(cut_caps(&original),Some((false,false)));
        for zoom in [0.3f32,1.,3.] {
            let (edits,_)=clipped_records(&[original.clone()],&[(500.,-100.),(500.,100.)],zoom);
            let f=&edits[0].fragments;assert_eq!(f.len(),2);
            assert_eq!(cut_caps(&f[0]),Some((false,true)));
            assert_eq!(cut_caps(&f[1]),Some((true,false)));
            let left=drawing_points(&f[0]);let right=drawing_points(&f[1]);
            // Round cut cap radius protrudes exactly to the visible eraser
            // border. Original butt ends and their raw coordinates survive.
            let visible_gap=(right[0].0-left.last().unwrap().0)*zoom as f64-rendered_width(&original,2,zoom)*zoom as f64;
            assert!((visible_gap-ERASER_SCREEN_WIDTH as f64).abs()<1e-7,"gap at {zoom}: {visible_gap}");
            assert_eq!(f[0]["points"][0],original["points"][0]);
            assert_eq!(f[1]["points"][1],original["points"][1]);
            assert_eq!(f[0]["custom"],original["custom"]);
            // Erase another place on the existing fragment; a prior cut end
            // survives only on the piece that actually contains the old end.
            let (twice,_)=clipped_records(&[f[0].clone()],&[(200.,-100.),(200.,100.)],zoom);
            let again=&twice[0].fragments;
            assert_eq!(again.len(),2);assert_eq!(cut_caps(&again[0]),Some((false,true)));
            assert_eq!(cut_caps(&again[1]),Some((true,true)));
            assert_eq!(again[1]["points"][1],f[0]["points"][1]);
        }
        let mut opaque=original.clone();opaque[CUT_CAPS_KEY]=serde_json::json!({"legacy":"opaque"});
        let (edits,unsupported)=clipped_records(&[opaque],&[(500.,0.)],1.);
        assert!(edits.is_empty());assert_eq!(unsupported,1);
    }
    #[test]
    fn dense_map_eraser_preview_queries_only_local_candidates_and_matches_final_records(){
        let records=(0..10000).map(|i|serde_json::json!({"width":4.,"color":"#654321","custom":i,
            "points":(0..8).map(|j|serde_json::json!([j as f64*20.-10.,i as f64*30.])).collect::<Vec<_>>()})
        ).collect::<Vec<_>>();
        let started=std::time::Instant::now();let mut preview=EraserPreview::new(&records,1.);
        let build_time=started.elapsed();let started=std::time::Instant::now();
        let mut points=Vec::new();let mut candidate_count=0;let mut max_candidates=0;
        // Small fast input movements and a turn, touching only three nearby
        // strokes. A far move must not invalidate earlier preview fragments.
        for p in [(40.,-8.),(40.2,0.),(39.8,12.),(50.,29.),(70.,60.),(80.,75.),(900.,80.),(900.,100.)] {
            points.push(p);let n=preview.update(&records,&points,1.);candidate_count+=n;max_candidates=max_candidates.max(n);
        }
        let update_time=started.elapsed();
        let (edits,unsupported)=clipped_records(&records,&points,1.);
        assert_eq!(unsupported,0);assert!(!edits.is_empty());
        assert_eq!(preview.edits.len(),edits.len());
        for e in &edits{assert_eq!(preview.fragments(e.index),Some(e.fragments.as_slice()));}
        assert!(max_candidates<=3,"new sweep must not scan 10,000 records: {max_candidates}");
        eprintln!("map eraser 10,000/80,000 index {:?}; 8 samples {:?}, {candidate_count} total records, {max_candidates} max per query",build_time,update_time);
    }
    #[test]
    fn ten_thousand_strokes_partial_eraser_hit_and_inverse_preserve_order(){
        let records=(0..10000).map(|i|{
            serde_json::json!({"width":2.,"color":"#654321","custom":i,"points":(0..8).map(|j|serde_json::json!([j as f64*3.,i as f64*20.])).collect::<Vec<_>>()})
        }).collect::<Vec<_>>();
        let started=std::time::Instant::now();
        let (hits,unsupported)=clipped_records(&records,&[(8.,-3.),(8.,45.)],1.);
        assert_eq!(unsupported,0);
        assert_eq!(hits.iter().map(|e|e.index).collect::<Vec<_>>(),vec![0,1,2]);
        for e in &hits{assert_eq!(e.fragments.len(),1);assert_eq!(e.fragments[0]["custom"],e.original["custom"]);}
        let change=Change::Replaced(hits);
        let next=change.planned(&records,false).unwrap();
        assert_eq!(next.len(),10000);
        let mut current=records.clone();
        change.apply_local(&mut current,false);
        assert!(next.into_iter().eq(current.iter()));
        change.apply_local(&mut current,true);assert_eq!(records,current);
        eprintln!("10,000 strokes / 80,000 points exact erase+inverse in {:?}",started.elapsed());
    }
}

#[cfg(test)]
mod fractional_ink_persistence_regression {
    use super::*;
    use writer_world_core::map_model::SETTING_KEY;

    #[test]
    fn actual_fractional_draw_erase_undo_redo_and_reopen_reject_external_edit() {
        for legacy in [true,false] {
            let dir=tempfile::tempdir().unwrap();
            crate::settings::with_test_file(dir.path().join("settings.json"),||{
                let path=dir.path().join("ink.nw");
                let db=ProjectDatabase::open(&path).unwrap();
                db.create_page("Text",PageKind::Page,None).unwrap();
                let legacy_x=51.248178375505404_f64;
                let initial=json!({"markers":[],"connections":[],"drawings":[{"points":[[legacy_x,1000.],[99.,1000.]],
                    "width":4,"color":"#012345","future_stroke":{"max":u64::MAX,"signed_zero":-0.0}}],
                    "future_root":{"n":u64::MAX,"precise":legacy_x}});
                let suffix=if legacy{
                    db.set_project_setting(SETTING_KEY,&initial).unwrap();String::new()
                }else{db.create_map_file_verified(None,Some(initial.clone())).unwrap().1};
                let key=format!("{SETTING_KEY}{suffix}");
                drop(db);
                let(mut app,_)=App::new();
                app.open_path(path.clone());app.show_tab(TabKind::Map);
                assert!(app.map_view&&!app.map_studio.needs_file);
                assert_eq!(app.map.drawings,initial["drawings"].as_array().unwrap().clone());
                let send=|app:&mut App,m:Message|{let _=app.update(m);};
                // Exact coordinates from MapCanvas's real screen->model f32
                // division at 125% zoom, promoted to f64 by MapDrawStart.
                app.map_zoom=1.25;
                let x=(12_f32/1.25_f32) as f64;
                let y=(120_f32/1.25_f32) as f64;
                let end=(180_f32/1.25_f32) as f64;
                send(&mut app,Message::Tool(Tool::MapDraw));
                assert!(app.map_drawing_mode);
                send(&mut app,Message::MapDrawStart{x,y});
                send(&mut app,Message::MapDrawMove{x:end,y});
                send(&mut app,Message::MapDrawFinish);
                let before=app.map.drawings.clone();
                assert_eq!(before.len(),2,"{}",app.status);
                assert_eq!(drawing_points(&before[1]),vec![(x,y),(end,y)]);
                let persisted=|app:&App|app.project.as_ref().unwrap().db.get_project_setting(&key).unwrap().unwrap();
                assert_eq!(persisted(&app)["drawings"],json!(&before));
                // Actual candidate's eraser action + real gesture reducers.
                send(&mut app,Message::MapAdjacentTool(true));
                assert!(app.map_studio.erasing,"{}",app.status);
                send(&mut app,Message::MapDrawStart{x:80.,y:65.});
                send(&mut app,Message::MapEraseFinishAt{x:80.,y:126.});
                let erased=app.map.drawings.clone();
                assert_eq!(erased.len(),3,"{}",app.status);
                assert_eq!(erased[0],before[0]);
                assert_eq!(persisted(&app)["drawings"],json!(&erased));
                app.map_ink_history_step(false,false);
                assert_eq!(app.map.drawings,before,"{}",app.status);
                assert_eq!(persisted(&app)["drawings"],json!(&before));
                app.map_ink_history_step(true,false);
                assert_eq!(app.map.drawings,erased,"{}",app.status);
                let existing=ProjectDatabase::open(&path).unwrap();
                let disk=existing.get_project_setting(&key).unwrap().unwrap();
                assert_eq!(disk["drawings"],json!(&erased));
                assert_eq!(disk["future_root"],initial["future_root"]);
                assert_eq!(disk["drawings"][0]["future_stroke"],initial["drawings"][0]["future_stroke"]);
                // External edit of exactly 1 ULP in another stroke must still
                // refuse a new local erase, without dropping any records.
                let mut changed=disk;
                changed["drawings"][0]["points"][0][0]=json!(f64::from_bits(legacy_x.to_bits()+1));
                existing.set_project_setting(&key,&changed).unwrap();
                let exact=existing.get_project_setting_raw(&key).unwrap();
                let writes=app.project.as_ref().unwrap().db.connection().total_changes();
                send(&mut app,Message::MapDrawStart{x:35.,y:65.});
                send(&mut app,Message::MapEraseFinishAt{x:35.,y:126.});
                assert_eq!(app.map.drawings,erased);
                assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),writes);
                assert_eq!(existing.get_project_setting_raw(&key).unwrap(),exact);
                assert!(app.status.contains("Рисунок карты изменился"),"{}",app.status);
            });
        }
    }
}
