//! Navigation-only children of atlas and story-board files. Their records
//! remain in their original workspaces; no extra pages or persistent copies.
use super::*;
use crate::i18n_catalog::{UiKey,f};

#[derive(Clone,Debug,PartialEq,Eq)]
pub(super) enum ChildId { Marker(String), Card(i64) }
#[derive(Clone,Debug)]
pub(super) struct Child { pub id:ChildId,pub title:String }
#[derive(Default)]
pub(super) struct State {
    map_loaded:Option<i64>, board_loaded:Option<i64>,
    inactive:HashMap<i64,Vec<Child>>,
}
impl App {
    fn map_tree_rows(&self)->Vec<Child>{
        self.map.markers.iter().map(|m|Child{id:ChildId::Marker(m.id.clone()),title:m.title.clone()}).collect()
    }
    fn board_tree_rows(&self)->Vec<Child>{
        self.graph_cards.iter().map(|c|Child{id:ChildId::Card(c.id),title:c.title.clone()}).collect()
    }
    pub(super) fn prune_tree_workspace(&mut self){
        let ids=self.pages.iter().filter(|p|matches!(p.kind,RowKind::Map|RowKind::Space)).map(|p|p.id).collect::<HashSet<_>>();
        self.tree_workspace.inactive.retain(|id,_|ids.contains(id));
    }
    pub(super) fn tree_refresh_world_mirror_titles(&mut self, changed:&[BoardCard]) {
        let names=changed.iter().map(|card|(card.id,&card.title)).collect::<HashMap<_,_>>();
        for rows in self.tree_workspace.inactive.values_mut() {
            for child in rows {
                if let ChildId::Card(id)=&child.id {
                    if let Some(title)=names.get(id) {child.title=(**title).clone();}
                }
            }
        }
    }
    pub(super) fn tree_map_before_load(&mut self){
        if let Some(id)=self.tree_workspace.map_loaded.take(){
            if self.expanded.contains(&id){let rows=self.map_tree_rows();self.tree_workspace.inactive.insert(id,rows);}
            else{self.tree_workspace.inactive.remove(&id);}
        }
    }
    pub(super) fn tree_board_before_load(&mut self){
        if let Some(id)=self.tree_workspace.board_loaded.take(){
            if self.expanded.contains(&id){let rows=self.board_tree_rows();self.tree_workspace.inactive.insert(id,rows);}
            else{self.tree_workspace.inactive.remove(&id);}
        }
    }
    pub(super) fn tree_map_loaded(&mut self){
        self.tree_workspace.map_loaded=self.active_map_file;
        if let Some(id)=self.active_map_file{self.tree_workspace.inactive.remove(&id);}
    }
    pub(super) fn tree_board_loaded(&mut self){
        self.tree_workspace.board_loaded=self.active_space;
        if let Some(id)=self.active_space{self.tree_workspace.inactive.remove(&id);}
    }
    pub(super) fn tree_file_children(&self,id:i64,kind:RowKind)->Vec<Child>{
        match kind{
            RowKind::Map if self.tree_workspace.map_loaded==Some(id)=>self.map_tree_rows(),
            RowKind::Space if self.tree_workspace.board_loaded==Some(id)=>self.board_tree_rows(),
            RowKind::Map|RowKind::Space=>self.tree_workspace.inactive.get(&id).cloned().unwrap_or_default(),
            _=>Vec::new(),
        }
    }
    pub(super) fn tree_open_workspace_child(&mut self,epoch:u64,file:i64,id:ChildId){
        if epoch!=self.image_project_epoch || !self.expanded.contains(&file) {return;}
        let expected=match &id{ChildId::Marker(_)=>RowKind::Map,ChildId::Card(_)=>RowKind::Space};
        if self.row_kind(file)!=Some(expected){return;}
        if !self.save_all_now(){return;}
        if self.active_file()!=Some(file){self.select_page(file);}
        if self.active_file()!=Some(file){return;}
        match id{
            ChildId::Marker(id) if self.map_view && self.tree_workspace.map_loaded==Some(file)=>{
                if self.map.marker(&id).is_some(){
                    self.map_context_select(id);
                    self.recenter_selected_map_marker();
                    self.tree_selected=Some(file);
                }
            }
            ChildId::Card(id) if self.graph_view && self.tree_workspace.board_loaded==Some(file)=>{
                if let Some(card)=self.graph_cards.iter().find(|c|c.id==id){
                    let size=self.board_viewport.get().unwrap_or(Size::new(((self.window_w-self.pages_w-self.world_w).max(400.)),self.window_h*0.7));
                    self.graph_offset=(size.width*0.5-(card.x as f32+card.width as f32*0.5)*self.board_zoom,
                        size.height*0.5-(card.y as f32+card.height as f32*0.5)*self.board_zoom);
                    self.selected=Some(id);self.selected_edge=None;self.board_multi.clear();self.board_multi.insert(id);
                    self.tree_selected=Some(file);
                    let title=card.title.clone();
                    self.set_notice(crate::i18n_notice::Kind::General,UiKey::WorldTreeBoardCardStatus,&[("p0",&title)]);
                }
            }
            _=>{}
        }
    }
}
