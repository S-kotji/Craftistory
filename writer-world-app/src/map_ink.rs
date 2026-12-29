//! Partial-stroke erasing and reversible gestures for the separate map drawing layer.
use super::*;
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
pub(super) fn capped_point(points:&mut Vec<(f64,f64)>,point:(f64,f64)){
    if points.len()<MAX_POINTS&&point.0.is_finite()&&point.1.is_finite(){
        if points.last().is_none_or(|(x,y)|(x-point.0).powi(2)+(y-point.1).powi(2)>=1.0){points.push(point);}
    }
}
fn clipped_records(records:&[Value],points:&[(f64,f64)],zoom:f32)->(Vec<Replacement>,usize){
    if points.is_empty() || !zoom.is_finite() || zoom<=0.{return (Vec::new(),0);}
    let path=ink_annotations::EraserPath::new(points,ERASER_SCREEN_WIDTH as f64/zoom as f64,1.,1.);
    let mut edits=Vec::new();let mut unsupported=0;
    for (i,record) in records.iter().enumerate() {
        // Do not silently normalize unsupported/malformed legacy point data.
        let Some(raw)=record.get("points").and_then(Value::as_array)else{unsupported+=1;continue;};
        let Some(coords)=raw.iter().map(|p|{
            let p=p.as_array()?;if p.len()!=2{return None;}
            let (x,y)=(p[0].as_f64()?,p[1].as_f64()?);
            (x.is_finite()&&y.is_finite()&&(x as f32).is_finite()&&(y as f32).is_finite()).then_some((x,y))
        }).collect::<Option<Vec<_>>>() else{unsupported+=1;continue;};
        if coords.is_empty(){unsupported+=1;continue;}
        // The map's single-dot radius also has a minimum at small zoom.
        let minimum=if coords.len()==1 {1.6}else{0.5};
        let width=drawing_width(record).max(minimum/zoom as f64);
        let Some(parts)=path.clip(&coords,width)else{continue;};
        let fragments=parts.into_iter().map(|part|{
            let mut fragment=record.clone();
            fragment["points"]=Value::Array(part.into_iter().map(|p|
                p.original.map_or_else(||serde_json::json!([p.xy.0,p.xy.1]),|j|raw[j].clone())
            ).collect());fragment
        }).collect();
        edits.push(Replacement{index:i,original:record.clone(),fragments});
    }
    (edits,unsupported)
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
        self.status="Ластик: проведите по участку штриха и отпустите кнопку. Ctrl+Z — отмена; Ctrl+Y — повтор.".into();
    }
    pub(super) fn cancel_map_eraser_on_transform(&mut self){
        if self.map_studio.erasing && !self.map_drawing_points.is_empty() {
            self.cancel_map_drawing_gesture();
            self.status="Масштаб или положение карты изменились. Жест ластика отменён.".into();
        }
    }
    pub(super) fn cancel_map_drawing_gesture(&mut self){
        if self.pending_map_stroke.is_none(){self.map_drawing_points.clear();}
    }
    pub(super) fn map_drawing_added(&mut self,before:usize){
        if before<self.map.drawings.len(){
            let change=Change::Added(self.map.drawings.iter().enumerate().skip(before).map(|(i,v)|(i,v.clone())).collect());
            let target=self.current_map_target();
            self.map_studio.ink_history.normal(target,change);
        }
    }
    fn commit_map_ink_change(&mut self,change:&Change,undo:bool)->bool{
        if !self.map_mutation_allowed(){return false;}
        if self.map_drag.is_some()||self.map_studio.needs_file{return self.map_save_failed("Исходная карта недоступна");}
        let Some(next)=change.planned(&self.map.drawings,undo)else{return self.map_save_failed("История рисунка устарела. Откройте карту снова.");};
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
            Err(error)=>self.map_save_failed(error)
        }
    }
    pub(super) fn finish_map_eraser(&mut self)->bool{
        if !self.map_view || !self.map_studio.erasing || self.pending_map_stroke.is_some(){return false;}
        let points=std::mem::take(&mut self.map_drawing_points);
        if points.is_empty(){return true;}
        let (edits,unsupported)=clipped_records(&self.map.drawings,&points,self.map_zoom);
        if edits.is_empty(){
            if unsupported>0{self.status=format!("Неподдерживаемые старые штрихи не изменены: {unsupported}.");}
            return true;
        }
        let count=edits.len();
        let change=Change::Replaced(edits);
        if !self.commit_map_ink_change(&change,false){self.status.push_str(". Штрихи не изменены; повторите жест.");return false;}
        let target=self.current_map_target();
        self.map_studio.ink_history.normal(target,change);
        self.status=format!("Изменено штрихов: {count}. Ctrl+Z — отмена.");
        if unsupported>0{self.status.push_str(&format!(" Неподдерживаемые старые штрихи не изменены: {unsupported}."));}
        true
    }
    /// Clear the entire drawing layer as one verified, reversible operation.
    pub(super) fn clear_map_ink(&mut self)->bool {
        if self.map.drawings.is_empty(){return true;}
        let change=Change::Removed(self.map.drawings.iter().cloned().enumerate().collect());
        if !self.commit_map_ink_change(&change,false){return false;}
        self.map_drawing_points.clear();
        let target=self.current_map_target();
        self.map_studio.ink_history.normal(target,change);
        self.status="Штрихи удалены. Ctrl+Z — отмена; Ctrl+Y — повтор.".into();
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
        let Some(change)=change else{self.status=if redo{"Нет изменений рисунка для повтора"}else{"Нет изменений рисунка для отмены"}.into();return;};
        let success=self.commit_map_ink_change(&change,!redo);
        if success{
            if redo{push(&mut self.map_studio.ink_history.undo,change);}
            else{push(&mut self.map_studio.ink_history.redo,change);}
            self.status=if redo{"Изменение рисунка повторено"}else{"Изменение рисунка отменено"}.into();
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
