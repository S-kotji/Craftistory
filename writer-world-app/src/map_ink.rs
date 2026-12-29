//! Whole-stroke erasing and reversible gestures for the separate map drawing layer.
use super::*;
const MAX_POINTS:usize=8192;
const GESTURES:usize=24;
const HISTORY_POINTS:usize=250_000;
pub(super) const ERASER_SCREEN_WIDTH:f32=18.;

#[derive(Clone, Debug)]
pub(super) enum Change {
    Added(Vec<(usize,Value)>),
    Removed(Vec<(usize,Value)>),
}
impl Change {
    fn entries(&self)->&[(usize,Value)] {match self{Self::Added(v)|Self::Removed(v)=>v}}
    fn inserts(&self,undo:bool)->bool {matches!(self,Self::Added(_))!=undo}
    fn points(&self)->usize {self.entries().iter().map(|(_,v)|v["points"].as_array().map_or(0,Vec::len)).sum()}
    /// Borrow every surviving JSON record in original order. Refuse an index
    /// mismatch before the transaction, rather than deleting an unrelated item.
    fn planned<'a>(&'a self,existing:&'a [Value],undo:bool)->Option<Vec<&'a Value>> {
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
fn hit_records(records:&[Value],points:&[(f64,f64)],zoom:f32)->Vec<(usize,Value)>{
    let p=points.iter().filter_map(|&(x,y)|{let (x,y)=(x as f32,y as f32);(x.is_finite()&&y.is_finite()).then_some((x,y))}).collect::<Vec<_>>();
    if p.is_empty() || !zoom.is_finite() || zoom<=0.{return Vec::new();}
    let path=ink_annotations::EraserPath::new(&p,ERASER_SCREEN_WIDTH/zoom,1.,1.);
    records.iter().enumerate().filter_map(|(i,record)|{
        let points=drawing_points(record).into_iter().filter_map(|(x,y)|{
            let(x,y)=(x as f32,y as f32);
            (x.is_finite()&&y.is_finite()).then_some((x,y))
        }).collect::<Vec<_>>();
        let width=(drawing_width(record) as f32).max(0.5/zoom);
        path.hit_points(&points,width).then(||(i,record.clone()))
    }).collect()
}
impl App {
    pub(super) fn map_eraser_toggle(&mut self){
        if !self.map_view || !self.map_mutation_allowed(){return;}
        let enable=!self.map_studio.erasing;
        self.ctx=None;self.cancel_map_tool();
        self.map_studio.erasing=enable;
        self.map_drawing_mode=enable;
        self.status=if enable{"Ластик: проведите по штрихам. Ctrl+Z — отмена; Ctrl+Y — повтор."}else{"Стирание выключено"}.into();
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
        let removed=hit_records(&self.map.drawings,&points,self.map_zoom);
        if removed.is_empty(){return true;}
        let count=removed.len();
        let change=Change::Removed(removed);
        if !self.commit_map_ink_change(&change,false){self.status.push_str(". Штрихи не изменены; повторите жест.");return false;}
        let target=self.current_map_target();
        self.map_studio.ink_history.normal(target,change);
        self.status=format!("Удалено штрихов: {count}. Ctrl+Z — отмена.");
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
    fn ten_thousand_strokes_whole_eraser_hit_and_inverse_preserve_order(){
        let records=(0..10000).map(|i|{
            serde_json::json!({"width":2.,"color":"#654321","custom":i,"points":(0..8).map(|j|serde_json::json!([j as f64*3.,i as f64*20.])).collect::<Vec<_>>()})
        }).collect::<Vec<_>>();
        let started=std::time::Instant::now();
        let hits=hit_records(&records,&[(8.,-3.),(8.,45.)],1.);
        assert_eq!(hits.iter().map(|(i,_)|*i).collect::<Vec<_>>(),vec![0,1,2]);
        let change=Change::Removed(hits);
        let next=change.planned(&records,false).unwrap();
        assert_eq!(next.len(),9997);
        let mut current=records.clone();
        change.apply_local(&mut current,false);
        assert!(next.into_iter().eq(current.iter()));
        change.apply_local(&mut current,true);assert_eq!(records,current);
        eprintln!("10,000 strokes / 80,000 points exact erase+inverse in {:?}",started.elapsed());
    }
}
