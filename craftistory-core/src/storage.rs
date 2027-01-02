//! Локальное хранилище одного проекта Craftistory (SQLite).
//!
//! Схема таблиц и версия схемы совпадают с Python-версией, поэтому проекты
//! открываются и там, и там.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OpenFlags, OptionalExtension, Row};
use sha1::{Digest, Sha1};

use crate::error::{Error, Result};
use crate::models::*;
use crate::story_graph::Utterance;

/// New projects use .cstory; both older suffixes remain valid for open/MCP.
pub const DEFAULT_PROJECT_EXTENSION: &str = "cstory";
pub const PROJECT_OPEN_EXTENSIONS: [&str; 3] = [DEFAULT_PROJECT_EXTENSION, "nw", "storyproj"];

pub fn has_project_extension(path: &Path) -> bool {
    path.extension().is_some_and(|ext| PROJECT_OPEN_EXTENSIONS.iter().any(|suffix| ext.eq_ignore_ascii_case(*suffix)))
}

/// Existing projects store image references with the authoring OS's separator.
/// On a non-Windows host, recognize just an exact same-stem Windows resource
/// relative path, not arbitrary foreign paths. Do not rewrite the stored value,
/// and keep all existing native/absolute/legacy resolution otherwise.
pub fn resolve_project_asset_path(project: &Path, stored: &str) -> PathBuf {
    let path=Path::new(stored);
    if path.is_absolute(){return path.to_path_buf();}
    let parent=project.parent().unwrap_or_else(||Path::new("."));
    #[cfg(not(windows))]
    if let Some((folder,file))=stored.split_once('\\') {
        if crate::board_fields::local_asset_shape(stored)
            && project.file_stem().and_then(|s|s.to_str()).is_some_and(|s|folder==format!("{s}_assets"))
        {
            // Only recognize a copied ordinary owned resource. In particular,
            // do not extend the legacy resolver to foreign, redirected, or
            // missing assets by interpreting their backslashes differently.
            let folder=parent.join(folder);
            let candidate=folder.join(file);
            if fs::symlink_metadata(&folder).is_ok_and(|m|m.is_dir()&&!m.file_type().is_symlink())
                && fs::symlink_metadata(&candidate).is_ok_and(|m|m.is_file()&&!m.file_type().is_symlink())
            {return candidate;}
        }
    }
    parent.join(path)
}

/// A narrow, authored-name-only result for the map route World search.
pub const WORLD_SEARCH_PAGE_SIZE:usize=8;
#[derive(Debug,Clone)]
pub struct WorldSearchRow{pub id:i64,pub category:String,pub name:String}
pub struct WorldSearchPage{pub rows:Vec<WorldSearchRow>,pub total:usize,pub page:usize}
fn world_search_row(row:&Row<'_>)->rusqlite::Result<WorldSearchRow>{
    Ok(WorldSearchRow{id:row.get(0)?,category:row.get(1)?,name:row.get(2)?})
}
fn world_search_matches(row:&WorldSearchRow,query:&str,exact_id:Option<i64>)->bool{
    if let Some(id)=exact_id{return row.id==id;}
    query.is_empty() || row.id.to_string()==query || row.name.to_lowercase().contains(query)
        ||row.category.to_lowercase().contains(query)
}
fn world_search_exact_id(query:&str)->Option<i64>{
    query.strip_prefix("[#").and_then(|v|v.strip_suffix(']')).or_else(||query.strip_prefix('#')).and_then(|v|v.parse().ok())
}

pub const DEFAULT_CATEGORIES: [&str; 5] = ["Персонажи", "Локации", "Предметы", "Организации", "Крафты"];
/// The painted card set is no longer the set that would receive this drop.
pub const BOARD_DROP_CHANGED: &str = "Доска изменилась. Повторите перетаскивание.";
const SPACE_FILE_PREFIX: &str = "ww:space:";
const OWNED_SPACE_BOARD_PREFIX: &str = "ww_owned_space_board:";

fn owned_space_board_key(board_id: i64) -> String {
    format!("{OWNED_SPACE_BOARD_PREFIX}{board_id}")
}

fn owned_space_board_record(board: &Board, origin_page: i64) -> serde_json::Value {
    serde_json::json!({"page_id": origin_page, "board_id": board.id,
        "title": board.title, "created_at": board.created_at})
}

fn space_file_board(content: &str) -> Option<i64> {
    content.strip_prefix(SPACE_FILE_PREFIX)?.parse::<i64>().ok().filter(|id| *id > 0)
}


/// Exact confirmed deletion scope. Full snapshots also detect external edits.
#[derive(Debug, Clone, PartialEq)]
pub struct BoardDeleteScope {
    pub space: i64,
    pub board: Board,
    pub space_title: String,
    pub cards: Vec<BoardCard>,
    pub connections: Vec<BoardConnection>,
}

fn board_delete_scope(conn: &Connection, space: i64, board_id: i64, ids: &[i64]) -> Result<BoardDeleteScope> {
    let binding = conn.query_row("SELECT node_type,content,title FROM pages WHERE id=?1", [space],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).optional()?;
    let (_, _, space_title) = binding.filter(|(kind, content, _)| kind == "page" && space_file_board(content) == Some(board_id))
        .ok_or_else(|| Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreWorkspaceChanged, "Пространство изменилось. Откройте его заново.", vec![])))?;
    let board = conn.query_row("SELECT * FROM boards WHERE id=?1", [board_id], board_from_row).optional()?
        .ok_or_else(|| Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreBoardMissing, "Доска больше не существует", vec![])))?;
    let mut ids = ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() { return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreNoCardsSelected, "Не выбраны карточки", vec![]))); }
    let selected: HashSet<_> = ids.iter().copied().collect();
    let mut cards = Vec::with_capacity(ids.len());
    let mut card_query = conn.prepare("SELECT * FROM board_cards WHERE id=?1 AND board_id=?2")?;
    for id in ids {
        cards.push(card_query.query_row(params![id, board_id], card_from_row).optional()?
            .ok_or_else(|| Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardNotOnBoard, "Карточка больше не находится на этой доске", vec![])))?);
    }
    let mut edge_query = conn.prepare("SELECT * FROM board_connections ORDER BY id")?;
    let mut connections = Vec::new();
    for row in edge_query.query_map([], connection_from_row)? {
        let edge = row?;
        if selected.contains(&edge.source_card_id) || selected.contains(&edge.target_card_id) {
            if edge.board_id != board_id {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDeleteConnectionWrongBoard, "Связь принадлежит другой доске; удаление отменено", vec![])));
            }
            connections.push(edge);
        }
    }
    Ok(BoardDeleteScope { space, board, space_title, cards, connections })
}

/// Exact ordinary page, including its out-of-line manuscript metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct PageKindSnapshot {
    pub page: Page,
    pub ink: Option<String>,
    pub format: Option<i64>,
}

fn page_kind_snapshot(conn: &Connection, id: i64) -> Result<Option<PageKindSnapshot>> {
    let Some(page)=conn.query_row("SELECT * FROM pages WHERE id=?1",[id],page_from_row).optional()? else{return Ok(None);};
    let ink=conn.query_row("SELECT layer FROM manuscript_ink WHERE page_id=?1",[id],|r|r.get(0)).optional()?;
    let format=conn.query_row("SELECT format_index FROM page_formats WHERE page_id=?1",[id],|r|r.get(0)).optional()?;
    Ok(Some(PageKindSnapshot{page,ink,format}))
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct PageNameIdentity{
    pub id:i64,pub parent_id:Option<i64>,pub node_type:String,pub title:String,
    pub marker:Option<String>,pub created_at:String,
}
fn page_name_identity(conn:&Connection,id:i64)->Result<Option<PageNameIdentity>>{
    Ok(conn.query_row("SELECT id,parent_id,node_type,title,CASE WHEN substr(content,1,3)='ww:' THEN content END,created_at FROM pages WHERE id=?1",[id],|r|
        Ok(PageNameIdentity{id:r.get(0)?,parent_id:r.get(1)?,node_type:r.get(2)?,title:r.get(3)?,marker:r.get(4)?,created_at:r.get(5)?})).optional()?)
}

/// The name editor is tied to the exact visible World object's identity
/// and position, not merely a reused ID and name. Other authored fields
/// may be edited externally; name-only saves must preserve them.
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct WorldObjectNameIdentity {
    pub id:i64,pub category_id:i64,pub name:String,pub sort_order:i64,pub created_at:String,
}
impl WorldObjectNameIdentity {
    pub fn from_object(object:&WorldObject)->Self {
        Self{id:object.id,category_id:object.category_id,name:object.name.clone(),sort_order:object.sort_order,created_at:object.created_at.clone()}
    }
}

/// Exact saved subtree and its dependent payloads offered for deletion.
/// Only an actually collectable owned board is included; shared/legacy
/// graphs remain independent records, as in the deletion transaction.
#[derive(Debug, Clone, PartialEq)]
pub struct PageDeleteEntry {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub node_type: String,
    pub title: String,
    pub marker: Option<String>,
    pub created_at: String,
    pub content: String,
    pub sort_order: i64,
    pub updated_at: String,
    pub ink: Option<String>,
    pub format: Option<i64>,
    pub map_raw: Option<String>,
    pub owned_board: Option<OwnedSpaceDeleteSnapshot>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OwnedSpaceDeleteSnapshot {
    pub board: Board,
    pub owner_raw: String,
    pub cards: Vec<BoardCard>,
    pub connections: Vec<BoardConnection>,
    pub variables: Vec<StoryVariable>,
}

// The same ownership/cross-board guard is used before and during deletion.
// Before deleting pages, origins in the confirmed subtree count as removed.
fn owned_space_board_candidate(conn:&Connection,board_id:i64,removed:&HashSet<i64>,earlier_boards:&HashSet<i64>)
    ->Result<Option<(Board,String,String)>> {
    let default: Option<i64> = conn.query_row("SELECT MIN(id) FROM boards", [], |r| r.get(0))?;
    if default == Some(board_id) { return Ok(None); }
    let key=owned_space_board_key(board_id);
    let raw:Option<String>=conn.query_row("SELECT value FROM project_meta WHERE key = ?1",[&key],|r|r.get(0)).optional()?;
    let Some(raw)=raw else{return Ok(None);};
    let Some(board)=conn.query_row("SELECT * FROM boards WHERE id = ?1",[board_id],board_from_row).optional()? else{return Ok(None);};
    let Ok(owner)=serde_json::from_str::<serde_json::Value>(&raw) else{return Ok(None);};
    let Some(origin)=owner.get("page_id").and_then(|v|v.as_i64()).filter(|id|*id>0) else{return Ok(None);};
    if owner!=owned_space_board_record(&board,origin){return Ok(None);}
    let origin_remains:bool=conn.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1)",[origin],|r|r.get(0))?;
    if origin_remains&&!removed.contains(&origin){return Ok(None);}
    // Actual deletion runs in ascending board-id order. During planning
    // ignore only records belonging to boards already proven collectable
    // earlier in that same order, exactly as if their rows had been removed.
    // A surviving cross-board edge remains a blocker (including legacy
    // dangling endpoints); likewise a non-World legacy link on any board
    // not in the earlier deletion plan. No writes or simulated DB mutation.
    let cross_edges={
        let mut stmt=conn.prepare(
            "SELECT DISTINCT e.board_id FROM board_connections e
             LEFT JOIN board_cards s ON s.id=e.source_card_id
             LEFT JOIN board_cards t ON t.id=e.target_card_id
             WHERE (e.board_id=?1 AND (s.board_id IS NOT ?1 OR t.board_id IS NOT ?1))
                OR (e.board_id<>?1 AND (s.board_id=?1 OR t.board_id=?1))")?;
        let rows=stmt.query_map([board_id],|r|r.get::<_,i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter().any(|id|!earlier_boards.contains(&id))
    };
    if cross_edges{return Ok(None);}
    let cross_links={
        let mut stmt=conn.prepare(
            "SELECT DISTINCT c.board_id FROM board_cards c WHERE c.board_id<>?1
             AND c.linked_object_type NOT IN ('','world')
             AND (c.linked_object_id=?1 OR c.linked_object_id IN
                 (SELECT id FROM board_cards WHERE board_id=?1))")?;
        let rows=stmt.query_map([board_id],|r|r.get::<_,i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter().any(|id|!earlier_boards.contains(&id))
    };
    if cross_links{return Ok(None);}
    Ok(Some((board,key,raw)))
}

fn owned_space_delete_snapshot(conn:&Connection,board:Board,owner_raw:String)->Result<OwnedSpaceDeleteSnapshot>{
    let id=board.id;
    let cards={let mut stmt=conn.prepare("SELECT * FROM board_cards WHERE board_id=?1 ORDER BY id")?;
        let rows=stmt.query_map([id],card_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;rows};
    let connections={let mut stmt=conn.prepare("SELECT * FROM board_connections WHERE board_id=?1 ORDER BY id")?;
        let rows=stmt.query_map([id],connection_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;rows};
    let variables={let mut stmt=conn.prepare("SELECT * FROM story_variables WHERE board_id=?1 ORDER BY id")?;
        let rows=stmt.query_map([id],variable_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;rows};
    Ok(OwnedSpaceDeleteSnapshot{board,owner_raw,cards,connections,variables})
}

fn page_delete_scope(conn: &Connection, page_id: i64) -> Result<Vec<PageDeleteEntry>> {
    let mut rows = {
        let mut stmt=conn.prepare(
        "WITH RECURSIVE removed(id) AS (
            SELECT id FROM pages WHERE id = ?1
            UNION SELECT p.id FROM pages p JOIN removed r ON p.parent_id = r.id
         ) SELECT p.id,p.parent_id,p.node_type,p.title,p.content,p.created_at,
                  p.sort_order,p.updated_at,i.layer,f.format_index
           FROM pages p JOIN removed r ON p.id = r.id
           LEFT JOIN manuscript_ink i ON i.page_id=p.id
           LEFT JOIN page_formats f ON f.page_id=p.id ORDER BY p.id")?;
        let rows=stmt.query_map([page_id],|r|{
            let content:String=r.get(4)?;
            Ok(PageDeleteEntry{id:r.get(0)?,parent_id:r.get(1)?,node_type:r.get(2)?,title:r.get(3)?,
                marker:content.starts_with("ww:").then(||content.clone()),created_at:r.get(5)?,
                content,sort_order:r.get(6)?,updated_at:r.get(7)?,ink:r.get(8)?,format:r.get(9)?,
                map_raw:None,owned_board:None})
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        rows
    };
    let removed:HashSet<_>=rows.iter().map(|r|r.id).collect();
    // A map's actual raw JSON may live outside its page; losing the
    // accessible file after a concurrent atlas edit is also data loss.
    for entry in &mut rows{
        if let Some(suffix)=entry.marker.as_deref().and_then(|s|s.strip_prefix("ww:map:")){
            let key=format!("{}{}",crate::map_model::SETTING_KEY,suffix);
            entry.map_raw=conn.query_row("SELECT value FROM project_meta WHERE key=?1",[key],|r|r.get(0)).optional()?;
        }
    }
    // Only the same last-owned-alias candidates can be collected by the
    // cascade. If an external alias/ownership/dependency edit changes
    // eligibility, Some/None changes and invalidates confirmation too.
    if rows.iter().any(|r|r.marker.as_deref().and_then(space_file_board).is_some()){
        let surviving={
            let mut stmt=conn.prepare("SELECT id,content FROM pages WHERE substr(content,1,9)='ww:space:'")?;
            let aliases=stmt.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            aliases.into_iter().filter(|(id,_)|!removed.contains(id)).map(|(_,raw)|raw).collect::<Vec<_>>()
        };
        if surviving.iter().all(|raw|space_file_board(raw).is_some()){
            let referenced:HashSet<_>=surviving.iter().filter_map(|raw|space_file_board(raw)).collect();
            let mut candidates=rows.iter().enumerate().filter_map(|(i,r)|r.marker.as_deref().and_then(space_file_board).map(|id|(id,i))).collect::<Vec<_>>();
            candidates.sort_unstable();candidates.dedup_by_key(|(id,_)|*id);
            let mut earlier_boards=HashSet::new();
            for (id,index) in candidates{
                if referenced.contains(&id){continue;}
                if let Some((board,_,raw))=owned_space_board_candidate(conn,id,&removed,&earlier_boards)?{
                    rows[index].owned_board=Some(owned_space_delete_snapshot(conn,board,raw)?);
                    earlier_boards.insert(id);
                }
            }
        }
    }
    Ok(rows)
}

/// Exact raw row snapshot of a World object offered for deletion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldDeleteObject {
    pub id: i64,
    pub category_id: i64,
    pub name: String,
    pub short_description: String,
    pub description: String,
    pub image_path: String,
    pub extra_json: String,
    pub sort_order: i64,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&WorldObject> for WorldDeleteObject {
    fn from(row: &WorldObject) -> Self {
        Self { id: row.id, category_id: row.category_id, name: row.name.clone(),
            short_description: row.short_description.clone(), description: row.description.clone(),
            image_path: row.image_path.clone(), extra_json: row.extra_json.clone(), sort_order: row.sort_order,
            created_at: row.created_at.clone(), updated_at: row.updated_at.clone() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorldDeleteScope {
    Category { id: i64, name: String, is_default: bool, objects: Vec<WorldDeleteObject> },
    Object { entry: WorldDeleteObject, category_name: String },
}

impl WorldDeleteScope {
    fn object_ids(&self) -> HashSet<i64> {
        match self {
            Self::Category{objects,..} => objects.iter().map(|o|o.id).collect(),
            Self::Object{entry,..} => [entry.id].into_iter().collect(),
        }
    }

    pub fn contains_object(&self,id:i64)->bool {
        match self {
            Self::Category{objects,..}=>objects.iter().any(|o|o.id==id),
            Self::Object{entry,..}=>entry.id==id,
        }
    }

    /// Check the live unsaved manuscript using the same numeric link grammar
    /// as the persisted dependency scan, including recursively nested cells.
    pub fn manuscript_dependencies(&self,doc:&crate::document::Document)->Vec<i64> {
        manuscript_world_targets(doc,&self.object_ids()).into_iter().collect()
    }

    /// Check a typed recipe draft without saving it. Free-form named
    /// ingredients have no stable object relation and are not interpreted.
    pub fn recipe_dependencies(&self,raw:&str)->Result<Vec<i64>> {
        let ids=self.object_ids();
        Ok(recipe_world_targets(raw)?.into_iter().filter(|id|ids.contains(id)).collect())
    }
}

fn manuscript_world_targets(doc:&crate::document::Document,ids:&HashSet<i64>)->BTreeSet<i64> {
    use crate::document::{Block,Inline};
    fn scan(blocks:&[Block],ids:&HashSet<i64>,found:&mut BTreeSet<i64>) {
        for block in blocks {
            match block {
                Block::Paragraph(p)=>for inline in &p.inlines {
                    if let Inline::Text{style,..}=inline {
                        if let Some(id)=style.link.as_deref().and_then(|url|url.strip_prefix("writerworld-world://")
                            .or_else(||url.strip_prefix("writerworld-object://"))).and_then(|v|v.parse::<i64>().ok()) {
                            if ids.contains(&id) { found.insert(id); }
                        }
                    }
                },
                Block::Table(table)=>for row in &table.rows {for cell in row {scan(&cell.blocks,ids,found);}},
                _=>{},
            }
        }
    }
    let mut found=BTreeSet::new();scan(&doc.blocks,ids,&mut found);found
}

fn recipe_world_targets(raw:&str)->Result<BTreeSet<i64>> {
    if raw.trim().is_empty(){return Ok(BTreeSet::new());}
    let value:serde_json::Value=serde_json::from_str(raw)?;
    let Some(ingredients)=value.get("ingredients") else{return Ok(BTreeSet::new());};
    // A broken structured string cannot safely be treated as a named list.
    if let Some(text)=ingredients.as_str().filter(|s|s.trim_start().starts_with(['[','{'])) {
        let _:serde_json::Value=serde_json::from_str(text)?;
    }
    Ok(crate::recipe::linked_ingredient_ids_typed(ingredients).map_err(Error::validation)?.into_iter().collect())
}

/// Count dependent source/target pairs (one per card, marker, route, or
/// page/recipe and target), not style runs or duplicate recipe entries.
/// Keep a bounded, actionable sample rather than allocating an unbounded modal.
#[derive(Default)]
struct WorldDeleteDependencies { count:usize, sample:Vec<crate::error::ValidationMessage> }
impl WorldDeleteDependencies {
    fn add(&mut self,location:impl FnOnce()->crate::error::ValidationMessage) {
        self.count+=1;
        if self.sample.len()<12 {self.sample.push(location());}
    }
    fn check(self)->Result<()> {
        if self.count==0{return Ok(());}
        use crate::error::{DiagnosticArg as Arg,DiagnosticCode as Code,ValidationMessage as Message};
        let sample=self.sample.iter().map(|m|m.as_str()).collect::<Vec<_>>().join("\n");
        let mut legacy=format!("Удаление невозможно: мест использования — {}. Сначала удалите или замените ссылки на объекты мира.\n{}",self.count,sample);
        let mut rendered=vec![Arg::Join(self.sample.iter().map(Message::as_arg).collect(),"\n")];
        if self.count>self.sample.len(){
            let remaining=self.count-self.sample.len();
            let more=Message::localized(Code::CoreDependencyMoreCount,format!("\n… и ещё {}",remaining),vec![("p0",Arg::Literal(remaining.to_string()))]);
            legacy.push_str(more.as_str());rendered.push(more.as_arg());
        }
        Err(Error::validation(Message::localized(Code::CoreDeletionBlockedByReferences,legacy,
            vec![("p0",Arg::Literal(self.count.to_string())),("p1",Arg::Join(rendered,""))])))
    }
}

fn scan_map_world_dependencies(conn:&Connection,key:&str,location:&crate::error::ValidationMessage,ids:&HashSet<i64>,out:&mut WorldDeleteDependencies)->Result<()> {
    use crate::map_model::{marker_world_object_id,workspace_readable};
    let raw:Option<String>=conn.query_row("SELECT value FROM project_meta WHERE key=?1",[key],|r|r.get(0)).optional()?;
    let Some(raw)=raw else{return Ok(());};
    let invalid=||Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDependenciesUnsupportedMapData, format!("Не удалось проверить ссылки: {location} содержит неподдерживаемые данные. Проверьте карту перед удалением."), vec![("location", location.as_arg())]));
    let value:serde_json::Value=serde_json::from_str(&raw).map_err(|_|invalid())?;
    if !workspace_readable(Some(&value)){return Err(invalid());}
    for (field,label) in [("markers","метка"),("connections","маршрут")] {
        for record in value.get(field).and_then(serde_json::Value::as_array).into_iter().flatten() {
            let target=match record.get("world_object_id") {
                None | Some(serde_json::Value::Null)=>continue,
                Some(v)=>marker_world_object_id(v).ok_or_else(invalid)?,
            };
            if ids.contains(&target) {
                let record_id=record.get("id").and_then(serde_json::Value::as_str).filter(|s|!s.is_empty()).ok_or_else(invalid)?;
                let title=record.get("title").and_then(serde_json::Value::as_str).unwrap_or("");
                out.add(||{
                    use crate::error::{DiagnosticArg as A,DiagnosticCode as C,ValidationMessage as M};
                    let kind=M::localized(if field=="markers"{C::CoreDependencyMarkerLabel}else{C::CoreDependencyRouteLabel},label,vec![]);
                    M::localized(C::CoreMapDependencyReference,format!("{location}: {label} «{title}» (ID {record_id}) → объект #{target}"),
                        vec![("location",location.as_arg()),("label",kind.as_arg()),("title",A::Literal(title.to_owned())),("record_id",A::Literal(record_id.to_owned())),("target",A::Literal(target.to_string()))])
                });
            }
        }
    }
    Ok(())
}

fn require_no_world_dependencies(conn:&Connection,scope:&WorldDeleteScope)->Result<()> {
    let ids=scope.object_ids();
    if ids.is_empty(){return Ok(());}
    let mut deps=WorldDeleteDependencies::default();
    let mut query=conn.prepare("SELECT c.id,c.board_id,c.title,c.linked_object_id,b.title FROM board_cards c LEFT JOIN boards b ON b.id=c.board_id WHERE c.linked_object_id IS NOT NULL ORDER BY c.board_id,c.id")?;
    let mut rows=query.query([])?;
    while let Some(row)=rows.next()? {
        let target:i64=row.get(3)?;
        if ids.contains(&target) {
            let card:i64=row.get(0)?;let board:i64=row.get(1)?;let name:String=row.get(2)?;let title:Option<String>=row.get(4)?;
            deps.add(||{
                use crate::error::{DiagnosticArg as A,DiagnosticCode as C,ValidationMessage as M};
                let title=title.unwrap_or_default();
                M::localized(C::CoreDeleteDependencyBoardCard,format!("Доска «{}» (#{board}), карточка «{name}» (#{card}) → объект #{target}",title),
                    vec![("p0",A::Literal(title)),("board",A::Literal(board.to_string())),("name",A::Literal(name)),("card",A::Literal(card.to_string())),("target",A::Literal(target.to_string()))])
            });
        }
    }
    drop(rows);drop(query);
    // Adaptive fields are live references, unlike independent board snapshots.
    // Count each source-card/target pair once (including any primary link).
    // Legacy malformed extras without our namespace retain the prior delete
    // behavior. A malformed adaptive record must not authorize deletion.
    let mut query=conn.prepare("SELECT c.id,c.board_id,c.title,c.linked_object_id,b.title,c.extra_json FROM board_cards c LEFT JOIN boards b ON b.id=c.board_id ORDER BY c.board_id,c.id")?;
    let mut rows=query.query([])?;
    while let Some(row)=rows.next()? {
        let raw:String=row.get(5)?;
        let card:i64=row.get(0)?;let board:i64=row.get(1)?;let name:String=row.get(2)?;let title:Option<String>=row.get(4)?;
        let primary:Option<i64>=row.get(3)?;
        let invalid=||Error::validation({ let __diagnostic_p0 = &(title.as_deref().unwrap_or("")); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreAdaptiveDependencyInvalid, format!("Не удалось проверить ссылки: доска «{}» (#{board}), карточка «{name}» (#{card}) содержит неподдерживаемые пользовательские поля.", __diagnostic_p0), vec![("p0", crate::error::DiagnosticArg::Literal(__diagnostic_p0.to_string())), ("board", crate::error::DiagnosticArg::Literal(board.to_string())), ("name", crate::error::DiagnosticArg::Literal(name.to_string())), ("card", crate::error::DiagnosticArg::Literal(card.to_string()))]) });
        let value:serde_json::Value=match serde_json::from_str(&raw){
            Ok(value)=>value,
            Err(_)=>{if raw.contains(crate::board_adaptive::KEY){return Err(invalid());}continue;}
        };
        let Some(value)=value.get(crate::board_adaptive::KEY) else{continue;};
        if raw.len()>crate::board_fields::MAX_FIELDS_BYTES{return Err(invalid());}
        let fields=crate::board_adaptive::AdaptiveFields::from_value(value).map_err(|_|invalid())?;
        let mut seen=HashSet::new();
        for (slot,target) in fields.world_references(){
            if ids.contains(&target)&&primary!=Some(target)&&seen.insert(target){
                deps.add(||{ let __diagnostic_p0 = &(title.as_deref().unwrap_or("")); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreAdaptiveDependencyReference, format!("Доска «{}» (#{board}), карточка «{name}» (#{card}), пользовательское поле #{slot} → объект #{target}", __diagnostic_p0), vec![("p0", crate::error::DiagnosticArg::Literal(__diagnostic_p0.to_string())), ("board", crate::error::DiagnosticArg::Literal(board.to_string())), ("name", crate::error::DiagnosticArg::Literal(name.to_string())), ("card", crate::error::DiagnosticArg::Literal(card.to_string())), ("slot", crate::error::DiagnosticArg::Literal(slot.to_string())), ("target", crate::error::DiagnosticArg::Literal(target.to_string()))]) });
            }
        }
    }
    drop(rows);drop(query);
    // Match the visible workspace binding: map pages own their suffix; a
    // retired pre-file atlas is recovery data, never an active reference.
    let mut map_keys=HashSet::new();
    let mut query=conn.prepare("SELECT id,title,content FROM pages WHERE node_type='page' ORDER BY id")?;
    let mut rows=query.query([])?;
    while let Some(row)=rows.next()? {
        let page:i64=row.get(0)?;let title:String=row.get(1)?;let content:String=row.get(2)?;
        if let Some(suffix)=content.strip_prefix("ww:map:") {
            let key=format!("map_workspace{suffix}");
            if !map_keys.insert(key.clone()){return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDependenciesDuplicateMapKey, format!("Не удалось проверить ссылки: две страницы используют один ключ карты ({key})."), vec![("key", crate::error::DiagnosticArg::Literal(key.to_string()))])));}
            let location=crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDeleteMapDependency,format!("Карта «{title}» (#{page})"),
                vec![("title",crate::error::DiagnosticArg::Literal(title.clone())),("page",crate::error::DiagnosticArg::Literal(page.to_string()))]);
            scan_map_world_dependencies(conn,&key,&location,&ids,&mut deps)?;
        } else if !content.starts_with("ww:space:") && content.as_bytes().windows(4).any(|word|word.eq_ignore_ascii_case(b"href")) {
            let doc=crate::document::Document::from_html(&content);
            for target in manuscript_world_targets(&doc,&ids) {
                deps.add(||crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDeletePageObjectDependency,
                    format!("Страница «{title}» (#{page}) → объект #{target}"),
                    vec![("title",crate::error::DiagnosticArg::Literal(title.clone())),("page",crate::error::DiagnosticArg::Literal(page.to_string())),("target",crate::error::DiagnosticArg::Literal(target.to_string()))]));
            }
        }
    }
    drop(rows);drop(query);
    if map_keys.is_empty(){
        let flag:Option<String>=conn.query_row("SELECT value FROM project_meta WHERE key='ww_first_map'",[],|r|r.get(0)).optional()?;
        if flag.as_deref().and_then(|v|serde_json::from_str::<bool>(v).ok())!=Some(true) {
            let location=crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreLegacyMapDiagnostic,"Старая карта (без отдельной страницы)",vec![]);
            scan_map_world_dependencies(conn,"map_workspace",&location,&ids,&mut deps)?;
        }
    }
    let mut query=conn.prepare("SELECT o.id,o.name,o.extra_json,c.name FROM world_objects o JOIN world_categories c ON c.id=o.category_id ORDER BY o.id")?;
    let mut rows=query.query([])?;
    while let Some(row)=rows.next()? {
        let recipe:i64=row.get(0)?;let category:String=row.get(3)?;
        if ids.contains(&recipe) || !crate::recipe::recipe_category(&category){continue;}
        let name:String=row.get(1)?;let raw:String=row.get(2)?;
        let targets=recipe_world_targets(&raw).map_err(|e|Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDependenciesRecipeInvalid, format!("Не удалось проверить ссылки: рецепт «{name}» (объект #{recipe}): {e}. Проверьте ингредиенты перед удалением."), vec![("name", crate::error::DiagnosticArg::Literal(name.to_string())), ("recipe", crate::error::DiagnosticArg::Literal(recipe.to_string())), ("e", e.as_arg())])))?;
        for target in targets.into_iter().filter(|id|ids.contains(id)) {
            deps.add(||crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRecipeDependencyReference,
                format!("Рецепт «{name}» (объект #{recipe}) → ресурс #{target}"),
                vec![("name",crate::error::DiagnosticArg::Literal(name.clone())),("recipe",crate::error::DiagnosticArg::Literal(recipe.to_string())),("target",crate::error::DiagnosticArg::Literal(target.to_string()))]));
        }
    }
    deps.check()
}

fn world_delete_entry(row: &Row<'_>) -> rusqlite::Result<WorldDeleteObject> {
    Ok(WorldDeleteObject::from(&world_object_from_row(row)?))
}

fn world_delete_scope(conn: &Connection, id: i64, category: bool) -> Result<Option<WorldDeleteScope>> {
    if category {
        let row: Option<(String, i64)> = conn.query_row("SELECT name,is_default FROM world_categories WHERE id=?1",[id],
            |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
        let Some((name,is_default)) = row else { return Ok(None); };
        let mut stmt=conn.prepare("SELECT * FROM world_objects WHERE category_id=?1 ORDER BY id")?;
        let objects=stmt.query_map([id],world_delete_entry)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Some(WorldDeleteScope::Category { id,name,is_default:is_default!=0,objects }))
    } else {
        Ok(conn.query_row(
            "SELECT o.*,c.name AS category_name FROM world_objects o JOIN world_categories c ON c.id=o.category_id WHERE o.id=?1",
            [id],|r|Ok(WorldDeleteScope::Object { entry:world_delete_entry(r)?,category_name:r.get("category_name")? })
        ).optional()?)
    }
}

/// Result of comparing the exact loaded manuscript source inside SQLite.
/// `Current` means the source matched (and, for a checked write, was committed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextPageSource {
    Current,
    Changed,
    Missing,
    Repurposed,
}

/// Ошибка имени категории должна быть понятна пользователю; прочие ошибки SQLite не скрываем.
fn category_write_error(error: rusqlite::Error) -> Error {
    match &error {
        rusqlite::Error::SqliteFailure(code, _) if code.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE => {
            Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCategoryNameDuplicate, "Категория с таким названием уже существует", vec![]))
        }
        _ => Error::Sqlite(error),
    }
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS project_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS pages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    parent_id INTEGER NULL REFERENCES pages(id) ON DELETE CASCADE,
    node_type TEXT NOT NULL CHECK(node_type IN ('page', 'folder')),
    title TEXT NOT NULL,
    content TEXT NOT NULL DEFAULT '',
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- Separate compatible extension: older readers keep the original pages columns.
CREATE TABLE IF NOT EXISTS page_formats (
    page_id INTEGER PRIMARY KEY REFERENCES pages(id) ON DELETE CASCADE,
    format_index INTEGER NOT NULL CHECK(format_index BETWEEN 0 AND 6)
);

-- Separate vector layer; page deletion cascades without touching manuscript HTML.
CREATE TABLE IF NOT EXISTS manuscript_ink (
    page_id INTEGER PRIMARY KEY REFERENCES pages(id) ON DELETE CASCADE,
    layer TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS world_categories (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    is_default INTEGER NOT NULL DEFAULT 0,
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS world_objects (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    category_id INTEGER NOT NULL REFERENCES world_categories(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    short_description TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    image_path TEXT NOT NULL DEFAULT '',
    extra_json TEXT NOT NULL DEFAULT '{}',
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS boards (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS board_cards (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    board_id INTEGER NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
    card_type TEXT NOT NULL DEFAULT 'note',
    title TEXT NOT NULL DEFAULT 'Новая карточка',
    content TEXT NOT NULL DEFAULT '',
    x REAL NOT NULL DEFAULT 0,
    y REAL NOT NULL DEFAULT 0,
    width REAL NOT NULL DEFAULT 240,
    height REAL NOT NULL DEFAULT 150,
    color TEXT NOT NULL DEFAULT '#E8EDF3',
    linked_object_type TEXT NOT NULL DEFAULT '',
    linked_object_id INTEGER NULL,
    extra_json TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE IF NOT EXISTS board_connections (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    board_id INTEGER NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
    source_card_id INTEGER NOT NULL REFERENCES board_cards(id) ON DELETE CASCADE,
    target_card_id INTEGER NOT NULL REFERENCES board_cards(id) ON DELETE CASCADE,
    connection_type TEXT NOT NULL DEFAULT 'arrow',
    label TEXT NOT NULL DEFAULT '',
    source_anchor TEXT NOT NULL DEFAULT 'right',
    target_anchor TEXT NOT NULL DEFAULT 'left'
);

CREATE TABLE IF NOT EXISTS story_variables (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    board_id INTEGER NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    value_type TEXT NOT NULL DEFAULT 'boolean',
    initial_value TEXT NOT NULL DEFAULT 'false',
    description TEXT NOT NULL DEFAULT '',
    UNIQUE(board_id, name)
);
";

/// Накопитель `SET col = ?` для динамических UPDATE.
#[derive(Default)]
struct SetClause {
    sets: Vec<String>,
    vals: Vec<Value>,
}

impl SetClause {
    fn push(&mut self, column: &str, value: Value) {
        self.sets.push(format!("{column} = ?"));
        self.vals.push(value);
    }

    fn text(&mut self, column: &str, value: &Option<String>) {
        if let Some(v) = value {
            self.push(column, Value::Text(v.clone()));
        }
    }

    fn real(&mut self, column: &str, value: Option<f64>) {
        if let Some(v) = value {
            self.push(column, Value::Real(v));
        }
    }

    fn run(self, conn: &Connection, table: &str, id: i64, touch_updated_at: bool) -> Result<()> {
        if self.sets.is_empty() {
            return Ok(());
        }
        self.run_affected(conn, table, id, touch_updated_at).map(|_| ())
    }

    fn run_affected(mut self, conn: &Connection, table: &str, id: i64, touch_updated_at: bool) -> Result<usize> {
        if touch_updated_at {
            self.sets.push("updated_at = CURRENT_TIMESTAMP".to_string());
        }
        self.vals.push(Value::Integer(id));
        let sql = format!("UPDATE {table} SET {} WHERE id = ?", self.sets.join(", "));
        Ok(conn.execute(&sql, params_from_iter(self.vals.iter()))?)
    }
}

fn opt_int(value: Option<i64>) -> Value {
    value.map_or(Value::Null, Value::Integer)
}

fn absolute_path(path: &Path) -> Result<PathBuf> {
    Ok(std::path::absolute(path)?)
}

fn table_columns(conn: &Connection, table: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let names = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(names)
}

/// Check the application's existing-project entry point before any schema change.
/// Version 1 (old anchors) and version 2 are supported; unversioned early
/// projects need the recognizable manuscript, World and board schema together.
fn validate_existing_manuscript(conn: &Connection) -> Result<()> {
    let is_table = |name: &str| -> Result<bool> {
        Ok(conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name=?1 AND type='table'
               AND upper(substr(ltrim(sql),1,12))='CREATE TABLE')", [name], |r| r.get(0))?)
    };
    let not_project = || Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreUnsupportedWriterWorldFile, "Файл не является поддерживаемым проектом Craftistory.", vec![]));
    let version: Option<String> = if is_table("project_meta")? {
        conn.query_row("SELECT value FROM project_meta WHERE key='schema_version'", [], |r| r.get(0)).optional()?
    } else { None };
    if let Some(version) = &version {
        if version != "1" && version != "2" {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreUnsupportedProjectVersion, format!("Версия схемы проекта «{version}» не поддерживается. Откройте его в совместимой версии Craftistory."), vec![("version", crate::error::DiagnosticArg::Literal(version.to_string()))])));
        }
    }
    // These are the fields read and written by this schema. Only the two
    // legacy anchor columns may be absent from an existing connections table.
    let required = [
        ("pages", &["id", "parent_id", "node_type", "title", "content", "sort_order", "created_at", "updated_at"][..]),
        ("world_categories", &["id", "name", "is_default", "sort_order"][..]),
        ("world_objects", &["id", "category_id", "name", "short_description", "description", "image_path", "extra_json", "sort_order", "created_at", "updated_at"][..]),
        ("boards", &["id", "title", "created_at"][..]),
        ("board_cards", &["id", "board_id", "card_type", "title", "content", "x", "y", "width", "height", "color", "linked_object_type", "linked_object_id", "extra_json"][..]),
        ("board_connections", &["id", "board_id", "source_card_id", "target_card_id", "connection_type", "label"][..]),
        ("story_variables", &["id", "board_id", "name", "value_type", "initial_value", "description"][..]),
        ("page_formats", &["page_id", "format_index"][..]),
        ("manuscript_ink", &["page_id", "layer"][..]),
    ];
    // A generic pages table and a coincidentally named version setting are not
    // sufficient identity. Require a distinctive, coherent World or board pair;
    // unversioned projects still need both of those older core subsystems.
    let world_identity = is_table("world_categories")? && is_table("world_objects")?;
    let board_identity = is_table("boards")? && is_table("board_cards")? && is_table("board_connections")?;
    if !(world_identity || board_identity) { return Err(not_project()); }
    for (name, columns) in required {
        if !is_table(name)? {
            // Old identifiable projects may omit a lazily created table. A
            // versionless generic database, however, must match the old core.
            if name == "pages" || (version.is_none() && matches!(name,
                "world_categories" | "world_objects" | "boards" | "board_cards" | "board_connections")) {
                return Err(not_project());
            }
        } else {
            let actual = table_columns(conn, name)?;
            if columns.iter().any(|column| !actual.iter().any(|name| name.as_str() == *column)) {
                return Err(not_project());
            }
        }
    }
    // Decode rows through the same parser as the application's subsequent
    // list_pages call, without collecting another full manuscript into memory.
    let mut stmt = conn.prepare("SELECT * FROM pages")?;
    let mut has_page = false;
    for row in stmt.query_map([], page_from_row)? {
        let page = row?;
        has_page |= page.node_type == "page" && !page.content.starts_with("ww:");
    }
    if !has_page { return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreProjectNoPages, "В проекте нет страниц", vec![]))); }
    Ok(())
}

/// No WAL/shm file is created by the clean-file preflight. If SQLite already
/// has an active journal, a normal read-only connection observes committed WAL
/// pages instead of pretending that the main file is immutable.
fn existing_manuscript_preflight(path: &Path) -> Result<()> {
    let mut has_sidecar = false;
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar = path.as_os_str().to_os_string();
        sidecar.push(suffix);
        match fs::symlink_metadata(PathBuf::from(sidecar)) {
            Ok(_) => has_sidecar = true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {},
            Err(e) => return Err(e.into()),
        }
    }
    let conn = if has_sidecar {
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?
    } else {
        // Percent-encode the entire absolute filename, including '?' and '#'.
        // After URI decoding SQLite receives the native absolute path unchanged.
        let mut uri = String::from("file:");
        use std::fmt::Write as _;
        for byte in path.as_os_str().as_encoded_bytes() {
            let _ = write!(&mut uri, "%{byte:02X}");
        }
        uri.push_str("?mode=ro&immutable=1");
        Connection::open_with_flags(uri, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)?
    };
    conn.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
    validate_existing_manuscript(&conn)
}

fn page_from_row(row: &Row<'_>) -> rusqlite::Result<Page> {
    Ok(Page {
        id: row.get("id")?,
        parent_id: row.get("parent_id")?,
        node_type: row.get("node_type")?,
        title: row.get("title")?,
        content: row.get("content")?,
        sort_order: row.get("sort_order")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn category_from_row(row: &Row<'_>) -> rusqlite::Result<Category> {
    Ok(Category {
        id: row.get("id")?,
        name: row.get("name")?,
        is_default: row.get::<_, i64>("is_default")? != 0,
        sort_order: row.get("sort_order")?,
    })
}

fn world_object_from_row(row: &Row<'_>) -> rusqlite::Result<WorldObject> {
    Ok(WorldObject {
        id: row.get("id")?,
        category_id: row.get("category_id")?,
        name: row.get("name")?,
        short_description: row.get("short_description")?,
        description: row.get("description")?,
        image_path: row.get("image_path")?,
        extra_json: row.get("extra_json")?,
        sort_order: row.get("sort_order")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn board_from_row(row: &Row<'_>) -> rusqlite::Result<Board> {
    Ok(Board {
        id: row.get("id")?,
        title: row.get("title")?,
        created_at: row.get("created_at")?,
    })
}

fn card_from_row(row: &Row<'_>) -> rusqlite::Result<BoardCard> {
    Ok(BoardCard {
        id: row.get("id")?,
        board_id: row.get("board_id")?,
        card_type: row.get("card_type")?,
        title: row.get("title")?,
        content: row.get("content")?,
        x: row.get("x")?,
        y: row.get("y")?,
        width: row.get("width")?,
        height: row.get("height")?,
        color: row.get("color")?,
        linked_object_type: row.get("linked_object_type")?,
        linked_object_id: row.get("linked_object_id")?,
        extra_json: row.get("extra_json")?,
    })
}

fn connection_from_row(row: &Row<'_>) -> rusqlite::Result<BoardConnection> {
    Ok(BoardConnection {
        id: row.get("id")?,
        board_id: row.get("board_id")?,
        source_card_id: row.get("source_card_id")?,
        target_card_id: row.get("target_card_id")?,
        connection_type: row.get("connection_type")?,
        label: row.get("label")?,
        source_anchor: row.get("source_anchor")?,
        target_anchor: row.get("target_anchor")?,
    })
}

fn variable_from_row(row: &Row<'_>) -> rusqlite::Result<StoryVariable> {
    Ok(StoryVariable {
        id: row.get("id")?,
        board_id: row.get("board_id")?,
        name: row.get("name")?,
        value_type: row.get("value_type")?,
        initial_value: row.get("initial_value")?,
        description: row.get("description")?,
    })
}

fn is_valid_value_type(value: &str) -> bool {
    matches!(value, "boolean" | "number" | "text")
}

#[derive(Debug)]
pub struct ProjectDatabase {
    path: PathBuf,
    conn: Connection,
    /// Открытое «Пространство» (доска); `None` — первая доска проекта.
    active_board: std::cell::Cell<Option<i64>>,
    /// Ключ настроек открытой карты; пусто — исходная карта проекта.
    active_map: std::cell::RefCell<String>,
}

impl ProjectDatabase {
    pub fn set_active_board(&self, id: i64) {
        self.active_board.set(Some(id));
    }

    pub fn set_active_map(&self, suffix: &str) {
        *self.active_map.borrow_mut() = suffix.to_string();
    }

    pub fn map_suffix(&self) -> String {
        self.active_map.borrow().clone()
    }

    pub fn create_board(&self, title: &str) -> Result<i64> {
        self.conn.execute("INSERT INTO boards(title) VALUES(?1)", params![title])?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Открывает проект (создаёт, если файла нет) и при необходимости мигрирует схему.
    /// Повреждённый файл не изменяется: при ошибке соединение просто закрывается.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_initial_board_title(path,"Основная доска")
    }

    /// The caller creating a fresh project can name the initial empty board.
    /// No existing board is ever renamed; migrated projects keep their data.
    pub fn open_with_initial_board_title(path:impl AsRef<Path>,initial_board_title:&str)->Result<Self>{
        let path = absolute_path(path.as_ref())?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&path)?;
        let db = ProjectDatabase { path, conn, active_board: Default::default(), active_map: Default::default() };
        db.conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;")?;
        db.initialize(false,initial_board_title)?;
        Ok(db)
    }

    /// Existing project selected by the user, never a create-if-missing path.
    pub fn open_existing_manuscript(path: impl AsRef<Path>) -> Result<Self> {
        let path = absolute_path(path.as_ref())?;
        existing_manuscript_preflight(&path)?;
        Self::open_preflighted_manuscript(path)
    }

    /// Validate the candidate read-only before asking the caller to flush the
    /// currently open project. Cancellation leaves the candidate unmigrated.
    /// The actual open repeats validation inside its migration transaction.
    pub fn open_existing_manuscript_if(path: impl AsRef<Path>, proceed: impl FnOnce() -> bool) -> Result<Option<Self>> {
        let path = absolute_path(path.as_ref())?;
        existing_manuscript_preflight(&path)?;
        if !proceed() { return Ok(None); }
        Self::open_preflighted_manuscript(path).map(Some)
    }

    fn open_preflighted_manuscript(path: PathBuf) -> Result<Self> {
        let conn = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let db = ProjectDatabase { path, conn, active_board: Default::default(), active_map: Default::default() };
        db.conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        // The first read and migration share one transaction. If a different
        // connection changed the schema between the preflight and this opening,
        // reject it; if it changes after the read, SQLite will reject the write.
        db.initialize(true,"Основная доска")?;
        db.conn.execute_batch("PRAGMA journal_mode = WAL;")?;
        Ok(db)
    }

    /// Open an existing project without creation, migration, or schema writes.
    /// Used by the isolated publication integration harness.
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        let path = absolute_path(path.as_ref())?;
        let conn = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(ProjectDatabase { path, conn, active_board: Default::default(), active_map: Default::default() })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Прямой доступ к соединению (для диагностики и тестов).
    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    fn initialize(&self, validate_existing: bool, initial_board_title:&str) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        if validate_existing { validate_existing_manuscript(&tx)?; }
        tx.execute_batch(SCHEMA)?;
        // Миграция проектов ранних прототипов: старые стрелки получают точки привязки.
        let columns = table_columns(&tx, "board_connections")?;
        if !columns.iter().any(|c| c == "source_anchor") {
            tx.execute_batch("ALTER TABLE board_connections ADD COLUMN source_anchor TEXT NOT NULL DEFAULT 'right'")?;
        }
        if !columns.iter().any(|c| c == "target_anchor") {
            tx.execute_batch("ALTER TABLE board_connections ADD COLUMN target_anchor TEXT NOT NULL DEFAULT 'left'")?;
        }
        tx.execute("INSERT OR REPLACE INTO project_meta(key, value) VALUES('schema_version', '2')", [])?;
        let categories: i64 = tx.query_row("SELECT COUNT(*) FROM world_categories", [], |r| r.get(0))?;
        if categories == 0 {
            for (index, name) in DEFAULT_CATEGORIES.iter().enumerate() {
                tx.execute(
                    "INSERT INTO world_categories(name, is_default, sort_order) VALUES(?1, 1, ?2)",
                    params![*name, index as i64],
                )?;
            }
        }
        let boards: i64 = tx.query_row("SELECT COUNT(*) FROM boards", [], |r| r.get(0))?;
        if boards == 0 {
            tx.execute("INSERT INTO boards(title) VALUES(?1)",params![initial_board_title])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Закрывает проект, сообщая об ошибке закрытия.
    pub fn close(self) -> Result<()> {
        self.conn.close().map_err(|(_, e)| Error::Sqlite(e))
    }

    // ---- Страницы ----------------------------------------------------------------

    pub fn list_pages(&self) -> Result<Vec<Page>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM pages ORDER BY COALESCE(parent_id, 0), sort_order, title COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], page_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn get_page(&self, page_id: i64) -> Result<Option<Page>> {
        Ok(self
            .conn
            .query_row("SELECT * FROM pages WHERE id = ?1", params![page_id], page_from_row)
            .optional()?)
    }

    pub fn create_page(&self, title: &str, kind: PageKind, parent_id: Option<i64>) -> Result<i64> {
        let next: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM pages WHERE parent_id IS ?1",
            params![parent_id],
            |r| r.get(0),
        )?;
        let title = title.trim();
        let title = if title.is_empty() { "Без названия" } else { title };
        self.conn.execute(
            "INSERT INTO pages(parent_id, node_type, title, sort_order) VALUES(?1, ?2, ?3, ?4)",
            params![parent_id, kind.as_str(), title, next],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// New ordinary page with an optional individual paper format. The parent's
    /// identity and both writes are checked in the same transaction.
    pub fn create_page_with_format(&self, title: &str, kind: PageKind, parent_id: Option<i64>, format: Option<usize>) -> Result<i64> {
        let title = title.trim();
        if title.is_empty() || format.is_some_and(|f| f > 6) || (kind == PageKind::Folder && format.is_some()) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreValidTitleFormatRequired, "Укажите допустимое название и формат листа", vec![])));
        }
        let tx = self.conn.unchecked_transaction()?;
        if let Some(parent) = parent_id {
            let folder: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE id=?1 AND node_type='folder')", [parent], |r| r.get(0))?;
            if !folder { return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreChosenFolderUnavailable, "Выбранная папка больше недоступна", vec![]))); }
        }
        let next: i64 = tx.query_row("SELECT COALESCE(MAX(sort_order), -1) + 1 FROM pages WHERE parent_id IS ?1", [parent_id], |r| r.get(0))?;
        let before = tx.total_changes();
        if tx.execute("INSERT INTO pages(parent_id,node_type,title,sort_order) VALUES(?1,?2,?3,?4)", params![parent_id,kind.as_str(),title,next])? != 1 {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageCreationRejected, "Создание страницы отклонено", vec![])));
        }
        let id = tx.last_insert_rowid();
        if let Some(format) = format {
            if tx.execute("INSERT INTO page_formats(page_id,format_index) VALUES(?1,?2)", params![id,format as i64])? != 1 {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePaperFormatUnsaved, "Формат листа не сохранён", vec![])));
            }
        }
        let actual: Option<Page> = tx.query_row("SELECT * FROM pages WHERE id=?1", [id], page_from_row).optional()?;
        let stored: Option<i64> = tx.query_row("SELECT format_index FROM page_formats WHERE page_id=?1", [id], |r| r.get(0)).optional()?;
        if !actual.is_some_and(|p| p.title == title && p.node_type == kind.as_str() && p.parent_id == parent_id && p.content.is_empty() && p.sort_order == next)
            || stored != format.map(|f| f as i64) || tx.total_changes().checked_sub(before) != Some(1 + u64::from(format.is_some())) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageCreationNotConfirmed, "Создание страницы не подтверждено", vec![])));
        }
        tx.commit()?;
        Ok(id)
    }

    pub fn page_format_raw(&self,page_id:i64)->Result<Option<i64>>{
        Ok(self.conn.query_row("SELECT format_index FROM page_formats WHERE page_id=?1",[page_id],|r|r.get(0)).optional()?)
    }

    pub fn page_format_override(&self, page_id: i64) -> Result<Option<usize>> {
        Ok(self.page_format_raw(page_id)?.filter(|v| (0..=6).contains(v)).map(|v| v as usize))
    }

    /// Inserts the copy and its content atomically. Folders are copied without children.
    pub fn duplicate_page(&self, source_id: i64, title: &str) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        let inserted = tx.execute(
            "INSERT INTO pages(parent_id, node_type, title, content, sort_order)
             SELECT source.parent_id, source.node_type, ?2,
                    CASE WHEN source.node_type = 'folder' THEN '' ELSE source.content END,
                    (SELECT COALESCE(MAX(sibling.sort_order), -1) + 1
                     FROM pages AS sibling WHERE sibling.parent_id IS source.parent_id)
             FROM pages AS source WHERE source.id = ?1",
            params![source_id, title],
        )?;
        if inserted == 0 {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageToDuplicateMissing, "Страница для копирования больше не существует.", vec![])));
        }
        let id = tx.last_insert_rowid();
        let original: Option<i64> = tx.query_row(
            "SELECT f.format_index FROM page_formats f JOIN pages p ON p.id=f.page_id WHERE f.page_id=?1 AND p.node_type='page' AND substr(p.content,1,3)<>'ww:'",
            [source_id], |r| r.get(0)).optional()?;
        if let Some(format) = original {
            if tx.execute("INSERT INTO page_formats(page_id,format_index) VALUES(?1,?2)", params![id, format])? != 1
                || tx.query_row("SELECT format_index FROM page_formats WHERE page_id=?1", [id], |r| r.get::<_,i64>(0)).optional()? != original {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageCopyFormatUnsaved, "Формат копии страницы не сохранён", vec![])));
            }
        }
        let original_ink:Option<String>=tx.query_row(
            "SELECT i.layer FROM manuscript_ink i JOIN pages p ON p.id=i.page_id WHERE i.page_id=?1 AND p.node_type='page' AND substr(p.content,1,3)<>'ww:'",
            [source_id],|r|r.get(0)).optional()?;
        if let Some(layer)=original_ink.as_ref(){
            let before=tx.total_changes();
            if tx.execute("INSERT INTO manuscript_ink(page_id,layer) VALUES(?1,?2)",params![id,layer])?!=1
                || tx.query_row("SELECT layer FROM manuscript_ink WHERE page_id=?1",[id],|r|r.get::<_,String>(0)).optional()?.as_ref()!=Some(layer)
                || tx.total_changes().checked_sub(before)!=Some(1) {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCopiedPageInkUnsaved, "Рукописные пометки копии страницы не сохранены", vec![])));
            }
        }
        tx.commit()?;
        Ok(id)
    }

    pub fn update_page(&self, page_id: i64, patch: &PagePatch) -> Result<()> {
        let mut set = SetClause::default();
        set.text("title", &patch.title);
        set.text("content", &patch.content);
        if let Some(parent) = patch.parent_id {
            set.push("parent_id", opt_int(parent));
        }
        if let Some(order) = patch.sort_order {
            set.push("sort_order", Value::Integer(order));
        }
        if let Some(kind) = patch.node_type {
            set.push("node_type", Value::Text(kind.as_str().to_string()));
        }
        if set.sets.is_empty() {
            return Ok(());
        }
        if set.run_affected(&self.conn, "pages", page_id, true)? == 0 {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageUpdateRejectedOrMissing, "Страница не обновлена: запись отсутствует или изменение отклонено", vec![])));
        }
        Ok(())
    }

    /// Read the exact name/identity of a row without loading manuscript bodies.
    pub fn page_name_identity(&self,id:i64)->Result<Option<PageNameIdentity>>{
        page_name_identity(&self.conn,id)
    }

    /// Rename only the exact row from the painted draft. Concurrent body
    /// edits are preserved; an external move/rename/repurpose is not consent.
    pub fn rename_page_verified(&self,expected:&PageNameIdentity,proposed:&str)->Result<(Page,bool)>{
        let title=proposed.trim();
        if title.is_empty(){return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreNewNameRequired, "Введите новое название", vec![])));}
        let tx=rusqlite::Transaction::new_unchecked(&self.conn,rusqlite::TransactionBehavior::Immediate)?;
        if page_name_identity(&tx,expected.id)?.as_ref()!=Some(expected){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageNameOrPositionChanged, "Название или положение страницы изменилось. Откройте форму заново.", vec![])));
        }
        let mut row=tx.query_row("SELECT * FROM pages WHERE id=?1",[expected.id],page_from_row)?;
        if row.title==title{tx.commit()?;return Ok((row,false));}
        let now:String=tx.query_row("SELECT CURRENT_TIMESTAMP",[],|r|r.get(0))?;
        let before=tx.total_changes();
        if tx.execute("UPDATE pages SET title=?1,updated_at=?2 WHERE id=?3",params![title,&now,row.id])?!=1
            ||tx.total_changes().checked_sub(before)!=Some(1){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRowRenameOnlySelectedVerifyFailed, "Не удалось подтвердить переименование только выбранной строки.", vec![])));
        }
        row.title=title.into();row.updated_at=now;
        if tx.query_row("SELECT * FROM pages WHERE id=?1",[row.id],page_from_row)?!=row{
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExactPageRenameVerifyFailed, "Не удалось подтвердить точное переименование страницы.", vec![])));
        }
        tx.commit()?;Ok((row,true))
    }

    pub fn page_kind_snapshot(&self,id:i64)->Result<Option<PageKindSnapshot>> {
        let tx=self.conn.unchecked_transaction()?;
        let source=page_kind_snapshot(&tx,id)?;
        tx.commit()?;
        Ok(source)
    }

    /// Convert only the exact approved ordinary row, preserving hidden content,
    /// formatting, ink and unrelated records. A dirty editor's approved text
    /// can be committed atomically with the type, rather than saved beforehand.
    /// Return the exact replacement manuscript if the active one became a folder.
    pub fn convert_page_kind_verified(&self,expected:&PageKindSnapshot,active_id:i64,
        new_content:Option<&str>)->Result<Option<Page>> {
        let tx=self.conn.unchecked_transaction()?;
        let id=expected.page.id;
        let err=||Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageOrDataChangedRetryType, "Страница или её данные изменились. Повторите смену типа.", vec![]));
        if page_kind_snapshot(&tx,id)?.as_ref()!=Some(expected) {return Err(err());}
        let to_folder=expected.page.node_type=="page";
        if (!to_folder&&expected.page.node_type!="folder")||expected.page.content.starts_with("ww:")
            ||new_content.is_some_and(|text| !to_folder||id!=active_id||text.starts_with("ww:")) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreOnlyPageFolderConvert, "Можно менять тип только обычной страницы или папки", vec![])));
        }
        let replacement=if to_folder {
            let other:Option<Page>=tx.query_row(
                "SELECT * FROM pages WHERE id<>?1 AND node_type='page' AND substr(content,1,3)<>'ww:' ORDER BY COALESCE(parent_id,0),sort_order,title COLLATE NOCASE LIMIT 1",
                [id],page_from_row).optional()?;
            if other.is_none(){return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreProjectMustRetainOnePage, "В проекте должна остаться хотя бы одна текстовая страница.", vec![])));}
            if active_id==id{other}else{None}
        }else{
            let children:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE parent_id=?1)",[id],|r|r.get(0))?;
            if children{return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreNonemptyFolderCannotBecomePage, "Папка с содержимым не может стать страницей", vec![])));}
            None
        };
        let kind=if to_folder{"folder"}else{"page"};
        let content=new_content.unwrap_or(&expected.page.content);
        let before=tx.total_changes();
        let affected=if new_content.is_some(){
            tx.execute("UPDATE pages SET node_type=?2,content=?3,updated_at=CURRENT_TIMESTAMP WHERE id=?1",params![id,kind,content])?
        }else{
            tx.execute("UPDATE pages SET node_type=?2,updated_at=CURRENT_TIMESTAMP WHERE id=?1",params![id,kind])?
        };
        let Some(actual)=page_kind_snapshot(&tx,id)? else{return Err(err());};
        let mut wanted=expected.clone();
        wanted.page.node_type=kind.into();
        wanted.page.content=content.into();
        wanted.page.updated_at=actual.page.updated_at.clone();
        if affected!=1||tx.total_changes().checked_sub(before)!=Some(1)||actual!=wanted{return Err(err());}
        tx.commit()?;
        Ok(replacement)
    }

    /// Persist the manuscript buffer only after the exact text row is verified.
    /// A successful UPDATE count alone does not prove a trigger retained the
    /// submitted bytes. Reject retargeted files and roll back all side effects.
    /// General page metadata updates keep their existing API and semantics.
    pub fn save_text_page_verified(&self, page_id: i64, content: &str) -> Result<()> {
        match self.write_text_page_checked(page_id, None, content)? {
            TextPageSource::Current => Ok(()),
            TextPageSource::Missing => Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreSourcePageMissing, "Исходная страница отсутствует", vec![]))),
            TextPageSource::Repurposed => Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreSourceNoLongerTextPage, "Исходная страница больше не является текстовой. Текст остался в редакторе.", vec![]))),
            TextPageSource::Changed => Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreSourcePageChanged, "Исходная страница изменилась", vec![]))),
        }
    }

    /// Compare the exact bytes loaded by the editor and commit only if its source
    /// still matches. Neither timestamps nor a canonicalized HTML reconstruction
    /// can distinguish independent same-second edits to the same textual row.
    pub fn save_text_page_if_unchanged(&self, page_id: i64, expected: &str, content: &str) -> Result<TextPageSource> {
        self.write_text_page_checked(page_id, Some(expected), content)
    }

    /// Non-writing source check for clean saves and same-page reselects.
    pub fn text_page_source(&self, page_id: i64, expected: &str) -> Result<TextPageSource> {
        Self::text_page_source_on(&self.conn, page_id, expected)
    }

    fn text_page_source_on(conn: &Connection, page_id: i64, expected: &str) -> Result<TextPageSource> {
        let actual: Option<(bool,bool)> = conn.query_row(
            "SELECT node_type='page' AND typeof(content)='text' AND substr(content,1,3)<>'ww:', CAST(content AS BLOB)=CAST(?2 AS BLOB) FROM pages WHERE id=?1",
            params![page_id,expected], |r| Ok((r.get(0)?,r.get(1)?)),
        ).optional()?;
        Ok(match actual {
            None => TextPageSource::Missing,
            Some((false,_)) => TextPageSource::Repurposed,
            Some((true,false)) => TextPageSource::Changed,
            Some((true,true)) => TextPageSource::Current,
        })
    }

    fn write_text_page_checked(&self, page_id: i64, expected: Option<&str>, content: &str) -> Result<TextPageSource> {
        let tx = self.conn.unchecked_transaction()?;
        let target: Option<(String, Option<i64>, String, i64, String, bool, bool)> = tx.query_row(
            "SELECT node_type,parent_id,title,sort_order,created_at,typeof(content)='text' AND substr(content,1,3)<>'ww:', ?2 IS NULL OR CAST(content AS BLOB)=CAST(?2 AS BLOB) FROM pages WHERE id=?1",
            params![page_id,expected], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?)),
        ).optional()?;
        let Some((kind,parent,title,order,created,is_text,matches)) = target else { return Ok(TextPageSource::Missing); };
        if kind != "page" || !is_text { return Ok(TextPageSource::Repurposed); }
        if !matches { return Ok(TextPageSource::Changed); }
        let target = (kind,parent,title,order,created,true);
        // Match the existing PagePatch timestamp semantics; the schema defines
        // no production triggers which need additional writes on manuscript saves.
        let before = tx.total_changes();
        let affected = tx.execute("UPDATE pages SET content=?2, updated_at=CURRENT_TIMESTAMP WHERE id=?1",
            params![page_id,content])?;
        let actual: Option<(String, Option<i64>, String, i64, String, bool)> = tx.query_row(
            "SELECT node_type,parent_id,title,sort_order,created_at,typeof(content)='text' AND substr(content,1,3)<>'ww:' AND CAST(content AS BLOB)=CAST(?2 AS BLOB) FROM pages WHERE id=?1",
            params![page_id,content], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?)),
        ).optional()?;
        if affected != 1 || actual.as_ref() != Some(&target) || tx.total_changes().checked_sub(before) != Some(1) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageTextSaveRejected, "Текст страницы не сохранён: запись изменена или отклонена. Текст остался в редакторе.", vec![])));
        }
        tx.commit()?;
        Ok(TextPageSource::Current)
    }

    pub fn page_exists(&self, page_id: i64) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1)", [page_id], |r| r.get(0))?)
    }

    /// Explicit recovery of the editor buffer after its original row disappeared.
    /// The missing-row check and exact-content insert share one transaction.
    pub fn recover_deleted_page(&self, missing_id: i64, title: &str, content: &str) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1)", [missing_id], |r| r.get(0))?;
        if exists { return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreSourcePageExistsSaveNormally, "Исходная страница существует. Сохраните её обычным способом.", vec![]))); }
        let title = title.trim();
        let title = if title.is_empty() { "Восстановленная страница" } else { title };
        let id = Self::insert_recovered_text(&tx, missing_id, title, content)?;
        tx.commit()?;
        Ok(id)
    }

    /// Explicit local draft copy after a text-source conflict; same root-level
    /// recovery policy as a deleted page. Never update the original source row.
    pub fn recover_conflicted_page(&self, source_id: i64, expected: &str, content: &str) -> Result<i64> {
        self.recover_conflicted_page_named(source_id,expected,content,"Копия черновика")
    }

    pub fn recover_conflicted_page_named(&self,source_id:i64,expected:&str,content:&str,title:&str)->Result<i64>{
        let tx = self.conn.unchecked_transaction()?;
        if Self::text_page_source_on(&tx,source_id,expected)? == TextPageSource::Current {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRecoveredOriginalSaveNormally, "Исходная версия восстановлена. Сохраните черновик обычным способом.", vec![])));
        }
        let id = Self::insert_recovered_text(&tx,source_id,title,content)?;
        tx.commit()?;
        Ok(id)
    }

    fn insert_recovered_text(conn: &Connection, source_id: i64, title: &str, content: &str) -> Result<i64> {
        let next: i64 = conn.query_row("SELECT COALESCE(MAX(sort_order), -1) + 1 FROM pages WHERE parent_id IS NULL", [], |r| r.get(0))?;
        let before=conn.total_changes();
        let affected = conn.execute("INSERT INTO pages(parent_id, node_type, title, content, sort_order) VALUES(NULL, 'page', ?1, ?2, ?3)",
            params![title, content, next])?;
        if affected != 1 { return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRecoveredPageCreateFailed, "Не удалось создать восстановленную страницу", vec![]))); }
        let id = conn.last_insert_rowid();
        let actual: Option<Page> = conn.query_row("SELECT * FROM pages WHERE id = ?1", [id], page_from_row).optional()?;
        if id == source_id || conn.total_changes().checked_sub(before) != Some(1) || !actual.is_some_and(|p| p.content == content && p.node_type == "page" && p.title == title
            && p.parent_id.is_none() && p.sort_order == next) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRecoveredPageContentVerifyFailed, "Не удалось проверить содержимое восстановленной страницы", vec![])));
        }
        Ok(id)
    }

    /// User-requested tree deletion. Never delete the last ordinary text page,
    /// and never mistake an externally missing active row for a local deletion.
    /// Return the exact replacement only if this deletion removes the active page.
    pub fn delete_page_preserving_editor(&self, page_id: i64, active_id: i64) -> Result<Option<Page>> {
        self.delete_page_preserving_editor_impl(page_id, active_id, None)
    }

    /// Read exact saved payloads in one consistent, non-writing snapshot.
    pub fn page_delete_scope(&self, page_id: i64) -> Result<Vec<PageDeleteEntry>> {
        let tx=self.conn.unchecked_transaction()?;
        let scope=page_delete_scope(&tx,page_id)?;
        tx.commit()?;Ok(scope)
    }

    /// Check the exact confirmed subtree inside the same transaction as the
    /// cascade, so a concurrent rename/move/new child cannot widen consent.
    pub fn delete_page_confirmed(&self, page_id: i64, active_id: i64, expected: &[PageDeleteEntry]) -> Result<Option<Page>> {
        self.delete_page_preserving_editor_impl(page_id, active_id, Some(expected))
    }

    fn delete_page_preserving_editor_impl(&self, page_id: i64, active_id: i64, expected: Option<&[PageDeleteEntry]>) -> Result<Option<Page>> {
        let tx = self.conn.unchecked_transaction()?;
        if let Some(expected) = expected {
            if expected.is_empty() || page_delete_scope(&tx, page_id)? != expected {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDeleteItemScopeChanged, "Элемент или его содержимое изменились. Подтвердите удаление заново.", vec![])));
            }
        }
        let active_exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1)", [active_id], |r| r.get(0))?;
        if !active_exists {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCurrentPageMissing, "Текущая страница отсутствует", vec![])));
        }
        // Capture the exact user-requested subtree before removing anything.
        // Leave manuscript bodies in SQLite; only space markers are needed.
        let removed = {
            let mut stmt = tx.prepare(
                "WITH RECURSIVE removed(id) AS (
                    SELECT id FROM pages WHERE id = ?1
                    UNION SELECT p.id FROM pages p JOIN removed r ON p.parent_id = r.id
                 )
                 SELECT p.id, CASE WHEN substr(p.content, 1, 9) = 'ww:space:' THEN p.content END
                 FROM pages p JOIN removed r ON p.id = r.id ORDER BY p.id")?;
            let rows = stmt.query_map([page_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        };
        if removed.is_empty() {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDeleteItemMissingOrRejected, "Элемент не найден или удаление отклонено", vec![])));
        }
        let (active_removed, replacement): (bool, Option<i64>) = tx.query_row(
            "WITH RECURSIVE removed(id) AS (
                SELECT id FROM pages WHERE id = ?1
                UNION SELECT p.id FROM pages p JOIN removed r ON p.parent_id = r.id
             )
             SELECT EXISTS(SELECT 1 FROM removed WHERE id = ?2),
                (SELECT id FROM pages WHERE node_type = 'page' AND substr(content, 1, 3) <> 'ww:'
                 AND id NOT IN (SELECT id FROM removed)
                 ORDER BY COALESCE(parent_id, 0), sort_order, title COLLATE NOCASE LIMIT 1)",
            params![page_id, active_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let Some(replacement_id) = replacement else {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCannotDeleteLastTextPage, "Нельзя удалить последнюю текстовую страницу проекта", vec![])));
        };
        let (format_count, ink_count): (u64, u64) = tx.query_row(
            "WITH RECURSIVE removed(id) AS (
                SELECT id FROM pages WHERE id=?1 UNION SELECT p.id FROM pages p JOIN removed r ON p.parent_id=r.id
             ) SELECT (SELECT COUNT(*) FROM page_formats WHERE page_id IN (SELECT id FROM removed)),
                      (SELECT COUNT(*) FROM manuscript_ink WHERE page_id IN (SELECT id FROM removed))",
            [page_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let before = tx.total_changes();
        // Delete both dependent layers explicitly so imported databases with
        // foreign key enforcement disabled are cleaned up as well. Validate
        // each count, then the total including triggers and page cascades.
        for (table, count) in [("page_formats", format_count), ("manuscript_ink", ink_count)] {
            let sql = format!("WITH RECURSIVE removed(id) AS (SELECT id FROM pages WHERE id=?1 UNION SELECT p.id FROM pages p JOIN removed r ON p.parent_id=r.id) DELETE FROM {table} WHERE page_id IN (SELECT id FROM removed)");
            if tx.execute(&sql, [page_id])? as u64 != count {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageExtraDataDeleteFailed, "Не удалось удалить дополнительные данные страницы", vec![])));
            }
        }
        // Explicitly address the whole subtree, including imported databases
        // without working cascades. The CTE and deltas are checked together.
        let affected = tx.execute(
            "WITH RECURSIVE removed(id) AS (
                SELECT id FROM pages WHERE id = ?1
                UNION SELECT p.id FROM pages p JOIN removed r ON p.parent_id = r.id
             ) DELETE FROM pages WHERE id IN (SELECT id FROM removed)",
            [page_id])?;
        if affected == 0 || tx.total_changes().checked_sub(before) != Some(removed.len() as u64 + format_count + ink_count) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDeleteItemMissingOrRejected, "Элемент не найден или удаление отклонено", vec![])));
        }
        {
            let mut check = tx.prepare("SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1 UNION ALL SELECT 1 FROM page_formats WHERE page_id=?1 UNION ALL SELECT 1 FROM manuscript_ink WHERE page_id=?1)")?;
            for (id, _) in &removed {
                if check.query_row([id], |r| r.get::<_, bool>(0))? {
                    return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreNestedPageDeletionVerifyFailed, "Не удалось проверить удаление вложенных страниц", vec![])));
                }
            }
        }
        let (target_exists, active_exists): (bool, bool) = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1), EXISTS(SELECT 1 FROM pages WHERE id = ?2)",
            params![page_id, active_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        if target_exists || active_exists == active_removed {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageDeletionVerifyFailed, "Не удалось проверить удаление страницы", vec![])));
        }
        let replacement = if active_removed {
            Some(tx.query_row("SELECT * FROM pages WHERE id = ?1 AND node_type = 'page' AND substr(content, 1, 3) <> 'ww:'",
                [replacement_id], page_from_row).optional()?
                .ok_or_else(|| Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRemainingTextPageVerifyFailed, "Не удалось проверить оставшуюся текстовую страницу", vec![])))?)
        } else {
            // Deleting another file must not load a potentially huge chapter body.
            let remains: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1 AND node_type = 'page' AND substr(content, 1, 3) <> 'ww:')",
                [replacement_id], |r| r.get(0))?;
            if !remains { return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreRemainingTextPageVerifyFailed, "Не удалось проверить оставшуюся текстовую страницу", vec![]))); }
            None
        };
        // Only boards explicitly registered when newly created are eligible.
        // Legacy/default/ambiguous/shared boards are never collected globally.
        let mut candidates: Vec<_> = removed.iter().filter_map(|(_, marker)|
            marker.as_deref().and_then(space_file_board)).collect();
        candidates.sort_unstable();
        candidates.dedup();
        let mut deleted_boards = Vec::new();
        let confirmed_boards=expected.map(|scope|scope.iter().filter_map(|entry|entry.owned_board.as_ref().map(|s|s.board.id)).collect::<HashSet<_>>());
        if !candidates.is_empty() {
            let surviving = {
                let mut stmt = tx.prepare("SELECT content FROM pages WHERE substr(content, 1, 9) = 'ww:space:'")?;
                let rows = stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                rows
            };
            // A malformed alias cannot safely be assigned to any board.
            // Retain every uncertain candidate rather than guess ownership.
            if surviving.iter().all(|raw| space_file_board(raw).is_some()) {
                let referenced: HashSet<_> = surviving.iter().filter_map(|raw| space_file_board(raw)).collect();
                for board_id in candidates {
                    if !referenced.contains(&board_id) && Self::delete_owned_space_board(&tx, board_id)? {
                        if confirmed_boards.as_ref().is_some_and(|ids|!ids.contains(&board_id)){
                            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDeletedWorkspaceSetChanged, "Состав удаляемых пространств изменился. Подтвердите удаление заново.", vec![])));
                        }
                        deleted_boards.push(board_id);
                    }
                }
            }
        }
        if confirmed_boards.as_ref().is_some_and(|ids|deleted_boards.iter().copied().collect::<HashSet<_>>()!=*ids){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDeletedWorkspaceSetChanged, "Состав удаляемых пространств изменился. Подтвердите удаление заново.", vec![])));
        }
        tx.commit()?;
        if self.active_board.get().is_some_and(|id| deleted_boards.contains(&id)) {
            self.active_board.set(None);
        }
        Ok(replacement)
    }

    /// The caller holds the tree-deletion transaction and has checked surviving
    /// page aliases. Never guess which pre-existing board belongs to a page.
    fn delete_owned_space_board(tx: &Connection, board_id: i64) -> Result<bool> {
        let Some((_board,key,raw))=owned_space_board_candidate(tx,board_id,&HashSet::new(),&HashSet::new())? else{return Ok(false);};

        let before = tx.total_changes();
        let mut expected = 0u64;
        // Explicitly delete owned graph rows for old schemas with FK cascades
        // disabled or missing. All external/world assets are left untouched.
        for table in ["board_connections", "story_variables", "board_cards"] {
            let count: u64 = tx.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE board_id = ?1"),
                [board_id], |r| r.get(0))?;
            if tx.execute(&format!("DELETE FROM {table} WHERE board_id = ?1"), [board_id])? as u64 != count {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreWorkspaceDataDeletionRejected, "Удаление данных пространства отклонено", vec![])));
            }
            expected += count;
        }
        if tx.execute("DELETE FROM boards WHERE id = ?1", [board_id])? != 1
            || tx.execute("DELETE FROM project_meta WHERE key = ?1 AND value = ?2", params![key, raw])? != 1
        {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreWorkspaceDeletionRejected, "Удаление пространства отклонено", vec![])));
        }
        expected += 2;
        let remains: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM boards WHERE id = ?1)
                OR EXISTS(SELECT 1 FROM board_connections WHERE board_id = ?1)
                OR EXISTS(SELECT 1 FROM board_cards WHERE board_id = ?1)
                OR EXISTS(SELECT 1 FROM story_variables WHERE board_id = ?1)
                OR EXISTS(SELECT 1 FROM project_meta WHERE key = ?2)",
            params![board_id, key], |r| r.get(0))?;
        if remains || tx.total_changes().checked_sub(before) != Some(expected) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreWorkspaceDeletionVerifyFailed, "Не удалось проверить удаление пространства", vec![])));
        }
        Ok(true)
    }

    fn tree_siblings(conn:&Connection,parent:Option<i64>)->Result<Vec<Page>>{
        let mut stmt=conn.prepare("SELECT * FROM pages WHERE parent_id IS ?1 ORDER BY sort_order,title COLLATE NOCASE,id")?;
        let rows=stmt.query_map([parent],page_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The original move/reorder API retains its final-index semantics.
    pub fn move_page(&self,page_id:i64,parent_id:Option<i64>,index:Option<usize>)->Result<()> {
        let tx=rusqlite::Transaction::new_unchecked(&self.conn,rusqlite::TransactionBehavior::Immediate)?;
        Self::move_page_in_transaction(&tx,page_id,parent_id,index)?;
        tx.commit()?;Ok(())
    }

    /// Resolve the actual painted drop target and its parent inside the
    /// same locked transaction as validation/ordering. The version belongs
    /// to this exact app connection when the pointer gesture started.
    pub fn move_page_drop_verified(&self,page_id:i64,target:Option<i64>,data_version:i64,total_changes:u64)->Result<bool>{
        let tx=rusqlite::Transaction::new_unchecked(&self.conn,rusqlite::TransactionBehavior::Immediate)?;
        let version:i64=tx.query_row("PRAGMA data_version",[],|row|row.get(0))?;
        if version!=data_version||tx.total_changes()!=total_changes{
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageListChangedDragAgain, "Список страниц изменился. Повторите перетаскивание.", vec![])));
        }
        let parent=match target{
            Some(id)=>{
                if id==page_id{return Ok(false);}
                let row=tx.query_row("SELECT * FROM pages WHERE id=?1",[id],page_from_row).optional()?
                    .ok_or_else(||Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreTargetItemMissing, "Целевой элемент больше не существует.", vec![])))?;
                if row.node_type=="folder"{Some(id)}else{row.parent_id}
            }
            None=>None,
        };
        let changed=Self::move_page_in_transaction(&tx,page_id,parent,None)?;
        tx.commit()?;Ok(changed)
    }

    fn move_page_in_transaction(tx:&Connection,page_id:i64,parent_id:Option<i64>,index:Option<usize>)->Result<bool>{
        let source=tx.query_row("SELECT * FROM pages WHERE id=?1",[page_id],page_from_row).optional()?
            .ok_or_else(||Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreMoveItemMissing, "Элемент для перемещения не найден.", vec![])))?;
        if let Some(destination)=parent_id{
            let folder=tx.query_row("SELECT * FROM pages WHERE id=?1",[destination],page_from_row).optional()?;
            if !folder.is_some_and(|p|p.node_type=="folder"){
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreMoveIntoExistingFolderOnly, "Перемещать элементы можно только внутрь существующей папки.", vec![])));
            }
            let mut seen=HashSet::new();let mut ancestor=Some(destination);
            while let Some(id)=ancestor{
                if id==page_id{return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreFolderCannotMoveIntoSelf, "Нельзя переместить папку внутрь самой себя или её потомка.", vec![])));}
                if !seen.insert(id){return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreParentFolderCycle, "Цепочка родительских папок содержит цикл.", vec![])));}
                ancestor=tx.query_row("SELECT parent_id FROM pages WHERE id=?1",[id],|r|r.get::<_,Option<i64>>(0)).optional()?.flatten();
            }
        }
        let old_parent=source.parent_id;
        let old=Self::tree_siblings(tx,old_parent)?;
        let mut destination=if old_parent==parent_id{old.clone()}else{Self::tree_siblings(tx,parent_id)?};
        destination.retain(|p|p.id!=page_id);
        let at=index.map_or(destination.len(),|i|i.min(destination.len()));destination.insert(at,source.clone());
        // A genuine unchanged ordering should not touch timestamps or
        // normalize legacy gaps as a side effect of dropping the same row.
        if old_parent==parent_id&&old.iter().map(|p|p.id).eq(destination.iter().map(|p|p.id)){return Ok(false);}
        let now:String=tx.query_row("SELECT CURRENT_TIMESTAMP",[],|r|r.get(0))?;
        let before=tx.total_changes();let mut writes=0u64;let mut expected=Vec::new();
        if old_parent!=parent_id{
            for (order,mut row) in old.into_iter().filter(|p|p.id!=page_id).enumerate(){
                if row.sort_order!=order as i64{
                    if tx.execute("UPDATE pages SET sort_order=?1 WHERE id=?2",params![order as i64,row.id])?!=1{
                        return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreSourceFolderOrderUnsaved, "Порядок исходной папки не сохранён.", vec![])));
                    }
                    row.sort_order=order as i64;writes+=1;
                }
                expected.push(row);
            }
        }
        for (order,mut row) in destination.into_iter().enumerate(){
            let moved=row.id==page_id&&row.parent_id!=parent_id;
            if moved||row.sort_order!=order as i64{
                let affected=if moved{
                    tx.execute("UPDATE pages SET parent_id=?1,sort_order=?2,updated_at=?3 WHERE id=?4",params![parent_id,order as i64,&now,row.id])?
                }else{
                    tx.execute("UPDATE pages SET sort_order=?1,updated_at=?2 WHERE id=?3",params![order as i64,&now,row.id])?
                };
                if affected!=1{return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageMoveRejected, "Перемещение страницы отклонено.", vec![])));}
                row.parent_id=parent_id;row.sort_order=order as i64;row.updated_at=now.clone();writes+=1;
            }
            expected.push(row);
        }
        if tx.total_changes().checked_sub(before)!=Some(writes){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreMoveModifiedUnexpectedRecords, "Перемещение изменило непредусмотренные записи.", vec![])));
        }
        // Check complete intended sibling rows and exact ordering, not only
        // UPDATE's return value; opaque manuscript and other fields untouched.
        let mut actual=Self::tree_siblings(tx,parent_id)?;
        if old_parent!=parent_id{actual.extend(Self::tree_siblings(tx,old_parent)?);}
        actual.sort_by_key(|r|r.id);expected.sort_by_key(|r|r.id);
        if actual!=expected{return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExactPageMoveVerifyFailed, "Не удалось подтвердить точное перемещение страницы.", vec![])));}
        Ok(writes!=0)
    }

    pub fn delete_page(&self, page_id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM pages WHERE id = ?1", params![page_id])?;
        Ok(())
    }

    pub fn page_has_children(&self, page_id: i64) -> Result<bool> {
        let found: Option<i64> = self
            .conn
            .query_row("SELECT 1 FROM pages WHERE parent_id = ?1 LIMIT 1", params![page_id], |r| r.get(0))
            .optional()?;
        Ok(found.is_some())
    }

    // ---- Категории мира ----------------------------------------------------------

    pub fn list_categories(&self) -> Result<Vec<Category>> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM world_categories ORDER BY sort_order, name COLLATE NOCASE")?;
        let rows = stmt.query_map([], category_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn create_category(&self, name: &str) -> Result<i64> {
        let clean = name.trim();
        if clean.is_empty() {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCategoryNameEmpty, "Название категории не может быть пустым", vec![])));
        }
        let next: i64 = self
            .conn
            .query_row("SELECT COALESCE(MAX(sort_order), -1) + 1 FROM world_categories", [], |r| r.get(0))?;
        self.conn.execute(
            "INSERT INTO world_categories(name, is_default, sort_order) VALUES(?1, 0, ?2)",
            params![clean, next],
        ).map_err(category_write_error)?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Переименовывает только пользовательские (не встроенные) категории.
    pub fn rename_category(&self, category_id: i64, name: &str) -> Result<()> {
        let clean = name.trim();
        if clean.is_empty() {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCategoryNameEmpty, "Название категории не может быть пустым", vec![])));
        }
        self.conn.execute(
            "UPDATE world_categories SET name = ?1 WHERE id = ?2 AND is_default = 0",
            params![clean, category_id],
        ).map_err(category_write_error)?;
        Ok(())
    }

    /// Rename only an exact user category and publish the application's
    /// verified atlas-mirror writes inside the same transaction. The
    /// callback must validate its own precise write scope.
    pub fn rename_category_verified_with<T,F>(&self,expected:&Category,proposed:&str,sync:F)->Result<(Category,bool,T)>
    where F:FnOnce(&Category,bool)->Result<T>{
        let tx=rusqlite::Transaction::new_unchecked(&self.conn,rusqlite::TransactionBehavior::Immediate)?;
        let mut row=tx.query_row("SELECT * FROM world_categories WHERE id=?1",[expected.id],category_from_row).optional()?
            .ok_or_else(||Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCategoryMissing, "Категория больше не существует.", vec![])))?;
        if &row!=expected||row.is_default{return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCategoryChangedRenameAgain, "Категория изменилась. Откройте переименование заново.", vec![])));}
        let clean=proposed.trim();
        if clean.is_empty()&&proposed!=row.name{return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCategoryNameEmpty, "Название категории не может быть пустым", vec![])));}
        let changed=proposed!=row.name&&clean!=row.name;
        if changed{
            let before=tx.total_changes();
            if tx.execute("UPDATE world_categories SET name=?1 WHERE id=?2 AND is_default=0",params![clean,row.id]).map_err(category_write_error)?!=1
                ||tx.total_changes().checked_sub(before)!=Some(1){
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCategoryRenameOnlySelectedVerifyFailed, "Не удалось подтвердить переименование только выбранной категории.", vec![])));
            }
            row.name=clean.into();
            if tx.query_row("SELECT * FROM world_categories WHERE id=?1",[row.id],category_from_row)?!=row{
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExactCategoryRenameVerifyFailed, "Не удалось подтвердить точное переименование категории.", vec![])));
            }
        }
        let mirrors=sync(&row,changed)?;
        tx.commit()?;Ok((row,changed,mirrors))
    }

    /// Возвращает `false`, если категории нет или она встроенная.
    pub fn delete_category(&self, category_id: i64) -> Result<bool> {
        let is_default: Option<i64> = self
            .conn
            .query_row("SELECT is_default FROM world_categories WHERE id = ?1", params![category_id], |r| r.get(0))
            .optional()?;
        match is_default {
            None | Some(1) => Ok(false),
            Some(v) if v != 0 => Ok(false),
            Some(_) => {
                self.conn.execute("DELETE FROM world_categories WHERE id = ?1", params![category_id])?;
                Ok(true)
            }
        }
    }

    /// Read exact object payloads and membership of the proposed World deletion.
    pub fn world_delete_scope(&self, id: i64, category: bool) -> Result<Option<WorldDeleteScope>> {
        world_delete_scope(&self.conn,id,category)
    }

    /// Read a consistent dependency preflight without writing anything.
    pub fn check_world_delete(&self, expected:&WorldDeleteScope)->Result<()> {
        let (id,category)=match expected {
            WorldDeleteScope::Category{id,..}=>(*id,true),
            WorldDeleteScope::Object{entry,..}=>(entry.id,false),
        };
        let tx=self.conn.unchecked_transaction()?;
        if world_delete_scope(&tx,id,category)?.as_ref()!=Some(expected) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDeleteObjectCategoryScopeChanged, "Объект, категория или её состав изменились. Подтвердите удаление заново.", vec![])));
        }
        require_no_world_dependencies(&tx,expected)?;
        tx.commit()?;
        Ok(())
    }

    /// The confirmed World scope is compared inside the deletion transaction.
    /// No trigger can silently delete or edit additional records.
    pub fn delete_world_confirmed(&self, expected: &WorldDeleteScope) -> Result<()> {
        let (id,category)=match expected {
            WorldDeleteScope::Category{id,is_default,..} => {
                if *is_default { return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreBuiltInCategoryDeleteForbidden, "Встроенные категории нельзя удалять", vec![]))); }
                (*id,true)
            }
            WorldDeleteScope::Object{entry,..} => (entry.id,false),
        };
        let tx=self.conn.unchecked_transaction()?;
        if world_delete_scope(&tx,id,category)?.as_ref()!=Some(expected) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDeleteObjectCategoryScopeChanged, "Объект, категория или её состав изменились. Подтвердите удаление заново.", vec![])));
        }
        // A new reference may have appeared after confirmation was opened.
        // Scan in this very transaction so no stale result can authorize removal.
        require_no_world_dependencies(&tx,expected)?;
        let before=tx.total_changes();
        let wanted=if let WorldDeleteScope::Category{objects,..}=expected {
            // Explicitly remove the exact confirmed member set even when a
            // legacy/imported connection has disabled foreign keys.
            if tx.execute("DELETE FROM world_objects WHERE category_id=?1",[id])?!=objects.len()
                || tx.execute("DELETE FROM world_categories WHERE id=?1 AND is_default=0",[id])?!=1
            { return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCategoryDeletionRejected, "Удаление категории отклонено", vec![]))); }
            let remains:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM world_categories WHERE id=?1 UNION ALL SELECT 1 FROM world_objects WHERE category_id=?1)",[id],|r|r.get(0))?;
            if remains { return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCategoryDeletionVerifyFailed, "Не удалось проверить удаление категории", vec![]))); }
            for object in objects {
                let remains:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM world_objects WHERE id=?1)",[object.id],|r|r.get(0))?;
                if remains { return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCategoryObjectDeletionVerifyFailed, "Не удалось проверить удаление объекта категории", vec![]))); }
            }
            objects.len() as u64+1
        } else {
            if tx.execute("DELETE FROM world_objects WHERE id=?1",[id])?!=1 {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectDeletionRejected, "Удаление объекта отклонено", vec![])));
            }
            let remains:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM world_objects WHERE id=?1)",[id],|r|r.get(0))?;
            if remains { return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectDeletionVerifyFailed, "Не удалось проверить удаление объекта", vec![]))); }
            1
        };
        if tx.total_changes().checked_sub(before)!=Some(wanted) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDeletionModifiedUnexpectedRecords, "Удаление изменило непредусмотренные записи", vec![])));
        }
        tx.commit()?;
        Ok(())
    }

    // ---- Объекты мира ------------------------------------------------------------

    /// Threshold-only query; it does not enumerate every object or load rich data.
    pub fn world_search_large(&self,threshold:usize)->Result<bool>{
        let limit=i64::try_from(threshold.saturating_add(1)).unwrap_or(i64::MAX);
        let n=self.conn.query_row("SELECT count(*) FROM (SELECT o.id FROM world_objects o JOIN world_categories c ON c.id=o.category_id LIMIT ?1)",[limit],|row|row.get::<_,i64>(0))?;
        Ok(n as usize>threshold)
    }
    pub fn world_search_row(&self,id:i64)->Result<Option<WorldSearchRow>>{
        Ok(self.conn.query_row("SELECT o.id,c.name,o.name FROM world_objects o JOIN world_categories c ON c.id=o.category_id WHERE o.id=?1",[id],world_search_row).optional()?)
    }
    /// Preserve full authored search semantics and stable order, with only
    /// eight result rows retained. No description/image/JSON loading; no
    /// external index or schema change. Every matching row is reachable.
    pub fn world_search_page(&self,query:&str,requested:usize)->Result<WorldSearchPage>{
        let query=query.trim().to_lowercase();
        let exact=world_search_exact_id(&query);
        let mut stmt=self.conn.prepare("SELECT o.id,c.name,o.name FROM world_objects o JOIN world_categories c ON c.id=o.category_id ORDER BY c.sort_order,c.name COLLATE NOCASE,c.id,o.sort_order,o.name COLLATE NOCASE,o.id")?;
        let scan=|stmt:&mut rusqlite::Statement<'_>,page:usize|->Result<WorldSearchPage>{
            let start=page.saturating_mul(WORLD_SEARCH_PAGE_SIZE);
            let mut rows=Vec::with_capacity(WORLD_SEARCH_PAGE_SIZE);let mut total=0usize;
            let mut cursor=stmt.query([])?;
            while let Some(row)=cursor.next()?{
                let row=world_search_row(row)?;
                if !world_search_matches(&row,&query,exact){continue;}
                if total>=start&&rows.len()<WORLD_SEARCH_PAGE_SIZE{rows.push(row);}
                total=total.saturating_add(1);
            }
            Ok(WorldSearchPage{rows,total,page})
        };
        let result=scan(&mut stmt,requested)?;
        let last=result.total.saturating_sub(1)/WORLD_SEARCH_PAGE_SIZE;
        if requested>last{scan(&mut stmt,last)}else{Ok(result)}
    }
    pub fn list_world_objects(&self, category_id: i64) -> Result<Vec<WorldObject>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM world_objects WHERE category_id = ?1 ORDER BY sort_order, name COLLATE NOCASE",
        )?;
        let rows = stmt
            .query_map(params![category_id], world_object_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn get_world_object(&self, object_id: i64) -> Result<Option<WorldObject>> {
        Ok(self
            .conn
            .query_row("SELECT * FROM world_objects WHERE id = ?1", params![object_id], world_object_from_row)
            .optional()?)
    }

    /// Only return an ID after the exact new row and absence of side effects
    /// are verified. An INSERT ignored by SQLite leaves last_insert_rowid
    /// pointing at a previous object, so it is not evidence of creation.
    pub fn create_world_object(&self, category_id: i64, name: &str) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        let next: i64 = tx.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM world_objects WHERE category_id = ?1",
            params![category_id],
            |r| r.get(0),
        )?;
        let name = name.trim();
        let name = if name.is_empty() { "Без названия" } else { name };
        let before = tx.total_changes();
        if tx.execute(
            "INSERT INTO world_objects(category_id, name, sort_order) VALUES(?1, ?2, ?3)",
            params![category_id, name, next],
        )? != 1 {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectCreationRejected, "Создание объекта отклонено", vec![])));
        }
        let id = tx.last_insert_rowid();
        let actual = tx.query_row("SELECT * FROM world_objects WHERE id=?1", [id], world_object_from_row)
            .optional()?.ok_or_else(|| Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectDisappearedCreation, "Объект исчез во время создания", vec![])))?;
        if actual.category_id != category_id || actual.name != name || actual.sort_order != next
            || !actual.short_description.is_empty() || !actual.description.is_empty()
            || !actual.image_path.is_empty() || actual.extra_json != "{}"
            || tx.total_changes().checked_sub(before) != Some(1) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExactCreatedObjectVerifyFailed, "Не удалось проверить точность создаваемого объекта", vec![])));
        }
        tx.commit()?;
        Ok(id)
    }

    pub fn update_world_object(&self, object_id: i64, patch: &WorldObjectPatch) -> Result<()> {
        let mut set = SetClause::default();
        set.text("name", &patch.name);
        set.text("short_description", &patch.short_description);
        set.text("description", &patch.description);
        set.text("image_path", &patch.image_path);
        set.text("extra_json", &patch.extra_json);
        set.run(&self.conn, "world_objects", object_id, true)
    }

    /// Atomically duplicate the exact persisted source without an intermediate
    /// empty object. A delayed or concurrent edit invalidates the snapshot.
    pub fn duplicate_world_object_verified(&self, source: &WorldObject) -> Result<WorldObject> {
        self.duplicate_world_object_named_verified(source,&format!("{} — копия",source.name))
    }

    pub fn duplicate_world_object_named_verified(&self,source:&WorldObject,name:&str)->Result<WorldObject>{
        let tx = self.conn.unchecked_transaction()?;
        let original = tx.query_row("SELECT * FROM world_objects WHERE id=?1", [source.id], world_object_from_row).optional()?;
        if original.as_ref() != Some(source) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreSourceObjectChanged, "Исходный объект изменился. Откройте его заново.", vec![])));
        }
        let next: i64 = tx.query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM world_objects WHERE category_id = ?1",
            [source.category_id], |r| r.get(0))?;
        let before = tx.total_changes();
        if tx.execute("INSERT INTO world_objects(category_id,name,short_description,description,image_path,extra_json,sort_order) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![source.category_id, name, source.short_description, source.description,
                source.image_path, source.extra_json, next])? != 1 {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectCopyCreationRejected, "Создание копии объекта отклонено", vec![])));
        }
        let id = tx.last_insert_rowid();
        let actual = tx.query_row("SELECT * FROM world_objects WHERE id=?1", [id], world_object_from_row)
            .optional()?.ok_or_else(|| Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectCopyDisappeared, "Копия объекта исчезла во время создания", vec![])))?;
        let mut expected = source.clone();
        expected.id = id;
        expected.name = name.to_owned();
        expected.sort_order = next;
        expected.created_at = actual.created_at.clone();
        expected.updated_at = actual.updated_at.clone();
        if id == source.id || actual != expected || tx.total_changes().checked_sub(before) != Some(1) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExactObjectCopyVerifyFailed, "Не удалось проверить точную копию объекта", vec![])));
        }
        tx.commit()?;
        Ok(actual)
    }

    /// Check the exact row the form was opened from, write only the changed
    /// fields, then verify the committed payload and number of affected rows.
    pub fn update_world_object_verified(&self, source: &WorldObject, patch: &WorldObjectPatch) -> Result<(WorldObject, bool)> {
        let tx = self.conn.unchecked_transaction()?;
        let original = tx.query_row("SELECT * FROM world_objects WHERE id=?1", [source.id], world_object_from_row).optional()?;
        if original.as_ref() != Some(source) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreWorldObjectChangedDraftPreserved, "Объект изменился или удалён. Черновик не перезаписан.", vec![])));
        }
        let mut expected = source.clone();
        let mut set = SetClause::default();
        for (column, field, proposed) in [
            ("name", &mut expected.name, &patch.name),
            ("short_description", &mut expected.short_description, &patch.short_description),
            ("description", &mut expected.description, &patch.description),
            ("image_path", &mut expected.image_path, &patch.image_path),
            ("extra_json", &mut expected.extra_json, &patch.extra_json),
        ] {
            if let Some(value) = proposed {
                if field.as_str() != value.as_str() {
                    *field = value.clone();
                    set.push(column, Value::Text(value.clone()));
                }
            }
        }
        if set.sets.is_empty() {
            tx.commit()?;
            return Ok((expected, false));
        }
        let before = tx.total_changes();
        if set.run_affected(&tx, "world_objects", source.id, true)? != 1 {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectSaveRejected, "Сохранение объекта отклонено", vec![])));
        }
        let updated = tx.query_row("SELECT * FROM world_objects WHERE id=?1", [source.id], world_object_from_row)
            .optional()?.ok_or_else(|| Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectDisappearedSaving, "Объект исчез во время сохранения", vec![])))?;
        expected.updated_at = updated.updated_at.clone();
        if updated != expected || tx.total_changes().checked_sub(before) != Some(1) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectSaveVerifyFailed, "Не удалось проверить сохранение объекта", vec![])));
        }
        tx.commit()?;
        Ok((updated, true))
    }

    /// Commit only the deliberately edited name. A stale rename prompt must
    /// never overwrite a newer name or report success for a deleted object.
    /// The remaining world-object fields, including raw JSON, stay untouched.
    pub fn rename_world_object_verified(&self, object_id: i64, expected_name: &str, proposed_name: &str) -> Result<(WorldObject, bool)> {
        let tx=rusqlite::Transaction::new_unchecked(&self.conn,rusqlite::TransactionBehavior::Immediate)?;
        let original=tx.query_row("SELECT * FROM world_objects WHERE id=?1",[object_id],world_object_from_row).optional()?
            .ok_or_else(||Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreWorldObjectMissing, "Объект больше не существует", vec![])))?;
        if original.name!=expected_name{return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectNameAlreadyChanged, "Название объекта уже изменилось. Откройте переименование заново.", vec![])));}
        let result=Self::rename_world_object_name_tx(&tx,original,proposed_name)?;
        tx.commit()?;Ok(result)
    }

    /// The GUI's name-only draft additionally guards category membership,
    /// ordering, source identity and exact category. The verified linked
    /// atlas updates must succeed in this transaction or the name is not
    /// committed. A callback which returns an error rolls everything back.
    pub fn rename_world_object_verified_with<T,F>(&self,expected:&WorldObjectNameIdentity,category:&Category,proposed_name:&str,sync:F)->Result<(WorldObject,bool,T)>
    where F:FnOnce(&WorldObject,bool)->Result<T>{
        let tx=rusqlite::Transaction::new_unchecked(&self.conn,rusqlite::TransactionBehavior::Immediate)?;
        let original=tx.query_row("SELECT * FROM world_objects WHERE id=?1",[expected.id],world_object_from_row).optional()?
            .ok_or_else(||Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreWorldObjectMissing, "Объект больше не существует", vec![])))?;
        if original.name!=expected.name{return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectNameAlreadyChanged, "Название объекта уже изменилось. Откройте переименование заново.", vec![])));}
        let current_category=tx.query_row("SELECT * FROM world_categories WHERE id=?1",[category.id],category_from_row).optional()?;
        if &WorldObjectNameIdentity::from_object(&original)!=expected || category.id!=expected.category_id || current_category.as_ref()!=Some(category){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectCategoryChangedRenameAgain, "Объект или категория изменились. Откройте переименование заново.", vec![])));
        }
        let (updated,changed)=Self::rename_world_object_name_tx(&tx,original,proposed_name)?;
        let mirrors=sync(&updated,changed)?;
        tx.commit()?;Ok((updated,changed,mirrors))
    }

    fn rename_world_object_name_tx(tx:&Connection,original:WorldObject,proposed_name:&str)->Result<(WorldObject,bool)>{
        // The untouched imported spelling is not rewritten just by pressing Save.
        if proposed_name==original.name{return Ok((original,false));}
        let name=proposed_name.trim();
        if name.is_empty(){return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectNameRequired, "Введите название объекта", vec![])));}
        if name==original.name{return Ok((original,false));}
        let now:String=tx.query_row("SELECT CURRENT_TIMESTAMP",[],|r|r.get(0))?;
        let before=tx.total_changes();
        if tx.execute("UPDATE world_objects SET name=?2,updated_at=?3 WHERE id=?1",params![original.id,name,&now])?!=1{
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectRenameRejected, "Переименование объекта отклонено", vec![])));
        }
        let updated=tx.query_row("SELECT * FROM world_objects WHERE id=?1",[original.id],world_object_from_row).optional()?
            .ok_or_else(||Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectDisappearedRename, "Объект исчез во время переименования", vec![])))?;
        let mut expected=original;expected.name=name.into();expected.updated_at=now;
        if updated!=expected||tx.total_changes().checked_sub(before)!=Some(1){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectNameSaveVerifyFailed, "Не удалось проверить сохранение названия объекта", vec![])));
        }
        Ok((updated,true))
    }

    pub fn delete_world_object(&self, object_id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM world_objects WHERE id = ?1", params![object_id])?;
        Ok(())
    }

    // ---- Файлы -------------------------------------------------------------------

    /// Копирует изображение рядом с проектом и возвращает путь относительно проекта.
    /// Имя строится из SHA-1 содержимого (считается кусками, без чтения файла целиком в память).
    pub fn add_asset(&self, source_path: impl AsRef<Path>) -> Result<String> {
        let source = absolute_path(source_path.as_ref())?;
        if !source.is_file() {
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                source.display().to_string(),
            )));
        }
        let project_stem = self
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let asset_dir_name = format!("{project_stem}_assets");
        let parent = self.path.parent().unwrap_or_else(|| Path::new("."));
        let asset_dir = parent.join(&asset_dir_name);
        fs::create_dir_all(&asset_dir)?;

        let mut hasher = Sha1::new();
        let mut file = fs::File::open(&source)?;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        let digest: String = hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        let short = &digest[..10];

        let stem = source
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let extension = source
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
            .unwrap_or_default();
        let file_name = format!("{stem}_{short}{extension}");
        let destination = asset_dir.join(&file_name);
        if !destination.exists() {
            fs::copy(&source, &destination)?;
        }
        Ok(Path::new(&asset_dir_name).join(&file_name).to_string_lossy().into_owned())
    }

    pub fn resolve_asset_path(&self, stored_path: &str) -> PathBuf {
        resolve_project_asset_path(&self.path,stored_path)
    }

    /// Optional vector layer, never part of manuscript HTML.
    pub fn get_page_ink_raw(&self, page_id: i64) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT layer FROM manuscript_ink WHERE page_id=?1", [page_id], |r| r.get(0)).optional()?)
    }

    /// Compare exact raw bytes and verify only the intended layer changes.
    /// A concurrent editor, repurposed/deleted page or rewriting trigger cannot
    /// overwrite someone else's notes or claim a false successful save.
    pub fn save_page_ink_verified(&self, page_id: i64, expected: Option<&str>, layer: &str) -> Result<()> {
        let tx=self.conn.unchecked_transaction()?;
        let source:Option<Page>=tx.query_row("SELECT * FROM pages WHERE id=?1",[page_id],page_from_row).optional()?;
        let Some(source)=source else {return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreSourcePageMissing, "Исходная страница отсутствует", vec![])));};
        if source.node_type!="page" || source.content.starts_with("ww:") {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreSourceFileNotTextPage, "Исходный файл больше не является текстовой страницей", vec![])));
        }
        let old:Option<String>=tx.query_row("SELECT layer FROM manuscript_ink WHERE page_id=?1",[page_id],|r|r.get(0)).optional()?;
        if old.as_deref()!=expected {return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInkChangedOtherEditor, "Пометки уже изменены в другой копии редактора", vec![])));}
        let before=tx.total_changes();
        let affected=tx.execute("INSERT INTO manuscript_ink(page_id,layer) VALUES(?1,?2) ON CONFLICT(page_id) DO UPDATE SET layer=excluded.layer",params![page_id,layer])?;
        let actual:Option<String>=tx.query_row("SELECT layer FROM manuscript_ink WHERE page_id=?1",[page_id],|r|r.get(0)).optional()?;
        let now:Option<Page>=tx.query_row("SELECT * FROM pages WHERE id=?1",[page_id],page_from_row).optional()?;
        if affected!=1 || actual.as_deref()!=Some(layer) || now.as_ref()!=Some(&source) || tx.total_changes().checked_sub(before)!=Some(1) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInkSaveVerifyFailed, "Не удалось проверить сохранение пометок. Черновик остался в редакторе.", vec![])));
        }
        tx.commit()?;Ok(())
    }

    // ---- Настройки проекта (JSON в project_meta) ----------------------------------

    pub fn get_project_setting(&self, key: &str) -> Result<Option<serde_json::Value>> {
        let raw = self.get_project_setting_raw(key)?;
        Ok(raw.map(|raw| match serde_json::from_str::<serde_json::Value>(&raw) {
            Ok(value) => value,
            Err(_) => serde_json::Value::String(raw),
        }))
    }

    /// Exact database bytes for an optimistic editor snapshot, including
    /// absent records and legacy JSON whitespace/unknown extensions.
    pub fn get_project_setting_raw(&self, key: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT value FROM project_meta WHERE key = ?1", [key],
            |r| r.get(0)).optional()?)
    }

    /// Commit the map workspace and optional exact file binding atomically.
    /// The merge hook sees the previous raw JSON in the same transaction, so the
    /// Beta.8 editor can preserve unknown legacy fields without an external read
    /// race. Other project settings keep their existing API and semantics.
    pub fn write_map_workspace_verified(
        &self, file_id: Option<i64>, value: serde_json::Value,
        merge: impl FnOnce(serde_json::Value, Option<&serde_json::Value>) -> Result<serde_json::Value>,
    ) -> Result<()> {
        self.write_bound_map_workspace(file_id, false, value, merge)
    }

    /// The pre-file atlas is a real legacy workspace, not a blank lazy map.
    /// Refuse to overwrite a newly created map file or resurrect a removed atlas.
    pub fn write_legacy_map_workspace_verified(
        &self, value: serde_json::Value,
        merge: impl FnOnce(serde_json::Value, Option<&serde_json::Value>) -> Result<serde_json::Value>,
    ) -> Result<()> {
        self.write_bound_map_workspace(None, true, value, merge)
    }

    fn write_bound_map_workspace(
        &self, file_id: Option<i64>, legacy: bool, value: serde_json::Value,
        merge: impl FnOnce(serde_json::Value, Option<&serde_json::Value>) -> Result<serde_json::Value>,
    ) -> Result<()> {
        self.write_bound_map_workspace_encoded(file_id, legacy, |previous, _| {
            Ok(serde_json::to_string(&merge(value, previous)?)?)
        }).map(|_| ())
    }

    /// Internal encoder boundary: both map representations use the same verified
    /// transaction, previous-value parser, file identity, and exact SQL check.
    pub(crate) fn write_bound_map_workspace_encoded(
        &self, file_id: Option<i64>, legacy: bool,
        encode: impl FnOnce(Option<&serde_json::Value>, Option<&str>) -> Result<String>,
    ) -> Result<(Option<String>, String)> {
        let suffix = self.map_suffix();
        let key = format!("{}{}", crate::map_model::SETTING_KEY, suffix);
        let tx = self.conn.unchecked_transaction()?;
        if legacy {
            let competing_file: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pages WHERE node_type = 'page' AND substr(content, 1, 7) = 'ww:map:')",
                [], |r| r.get(0))?;
            let flag: Option<String> = tx.query_row("SELECT value FROM project_meta WHERE key = 'ww_first_map'", [], |r| r.get(0)).optional()?;
            let legacy_retired = match flag.as_deref() {
                None => false,
                Some(raw) => serde_json::from_str::<bool>(raw).map_err(|_| Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreUnknownFirstMapMarkerFormat, "Неизвестный формат признака первой карты", vec![])))?,
            };
            if !suffix.is_empty() || competing_file || legacy_retired {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreAtlasChangedReopen, "Атлас изменился. Откройте карту снова.", vec![])));
            }
        }
        if let Some(id) = file_id {
            let marker = format!("ww:map:{suffix}");
            let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE id = ?1 AND node_type = 'page' AND content = ?2)",
                params![id, marker], |r| r.get(0))?;
            if !exists {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreSourceMapRemovedOrReassigned, "Исходная карта удалена или переназначена", vec![])));
            }
        }
        let previous_raw: Option<String> = tx.query_row(
            "SELECT value FROM project_meta WHERE key = ?1", [&key], |r| r.get(0)).optional()?;
        if legacy && previous_raw.is_none() {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreSourceAtlasDeleted, "Исходный атлас удалён. Откройте карту снова.", vec![])));
        }
        let previous = previous_raw.as_ref().map(|raw| serde_json::from_str(raw)
            .unwrap_or_else(|_| serde_json::Value::String(raw.clone())));
        let encoded = encode(previous.as_ref(), previous_raw.as_deref())?;
        let before = tx.total_changes();
        let affected = tx.execute(
            "INSERT INTO project_meta(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![&key, &encoded],
        )?;
        let exact: Option<bool> = tx.query_row("SELECT value = ?2 FROM project_meta WHERE key = ?1",
            params![&key, &encoded], |r| r.get(0)).optional()?;
        if affected != 1 || exact != Some(true) || tx.total_changes().checked_sub(before) != Some(1) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreMapChangeRejected, "Запись карты не сохранена: изменение отклонено", vec![])));
        }
        tx.commit()?;
        Ok((previous_raw, encoded))
    }

    /// Atomically create a tree space, its standalone board (if needed) and
    /// ownership metadata. The first legacy/default board is borrowed, never
    /// registered as owned; existing project boards are not retroactively marked.
    pub fn create_space_file_verified(&self, parent_id: Option<i64>) -> Result<i64> {
        self.create_space_file_named_verified(parent_id,"Пространство")
    }

    /// The app supplies its current localized generated display title.
    /// The transaction still verifies exact IDs, binding, title and ownership.
    pub fn create_space_file_named_verified(&self, parent_id: Option<i64>, title:&str) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        let (id, _) = Self::create_space_file_in_transaction(&tx, parent_id,title)?;
        tx.commit()?;
        Ok(id)
    }

    fn create_space_file_in_transaction(tx: &Connection, parent_id: Option<i64>, title:&str) -> Result<(i64, i64)> {
        if title.trim().is_empty()||title.contains('\0')||title.len()>1024{
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidPageData, "Некорректные данные страницы.", vec![])));
        }
        let flag: Option<String> = tx.query_row("SELECT value FROM project_meta WHERE key = 'ww_first_space'", [], |r| r.get(0)).optional()?;
        let retired = match flag.as_deref() {
            None => false,
            Some(raw) => serde_json::from_str::<bool>(raw).map_err(|_| Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreUnknownFirstSpaceMarkerFormat, "Неизвестный формат признака первого пространства", vec![])))?,
        };
        let existing: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pages WHERE substr(content, 1, 9) = 'ww:space:')",
            [], |r| r.get(0))?;
        let sort_order: i64 = tx.query_row("SELECT COALESCE(MAX(sort_order), -1) + 1 FROM pages WHERE parent_id IS ?1",
            [parent_id], |r| r.get(0))?;
        let legacy = if !retired && !existing {
            tx.query_row("SELECT * FROM boards ORDER BY id LIMIT 1", [], board_from_row).optional()?
        } else { None };
        let before = tx.total_changes();
        let (board, owned) = if let Some(board) = legacy {
            (board, false)
        } else {
            if tx.execute("INSERT INTO boards(title) VALUES(?1)", [title])? != 1 {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreSpaceBoardNotCreated, "Доска пространства не создана", vec![])));
            }
            let board_id = tx.last_insert_rowid();
            let board = tx.query_row("SELECT * FROM boards WHERE id = ?1", [board_id], board_from_row).optional()?
                .filter(|b| b.title == title)
                .ok_or_else(|| Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreNewBoardVerifyFailed, "Не удалось проверить новую доску", vec![])))?;
            (board, true)
        };
        let marker = format!("{SPACE_FILE_PREFIX}{}", board.id);
        if tx.execute("INSERT INTO pages(parent_id, node_type, title, content, sort_order) VALUES(?1, 'page', ?2, ?3, ?4)",
            params![parent_id,title,marker,sort_order])? != 1
        {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreWorkspaceFileNotCreated, "Файл пространства не создан", vec![])));
        }
        let id = tx.last_insert_rowid();
        if tx.execute("INSERT INTO project_meta(key, value) VALUES('ww_first_space', 'true') ON CONFLICT(key) DO UPDATE SET value = excluded.value", [])? != 1 {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreWorkspaceFileNotSaved, "Файл пространства не сохранён", vec![])));
        }
        let mut expected = 2;
        let mut owner = None;
        if owned {
            let key = owned_space_board_key(board.id);
            let value = owned_space_board_record(&board, id).to_string();
            if tx.execute("INSERT INTO project_meta(key, value) VALUES(?1, ?2)", params![key, value])? != 1 {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreNewBoardRegistrationFailed, "Не удалось зарегистрировать новую доску", vec![])));
            }
            expected += 2; // board row and ownership entry
            owner = Some((key, value));
        }
        let page = tx.query_row("SELECT * FROM pages WHERE id = ?1", [id], page_from_row).optional()?;
        let board_id = board.id;
        let exact_board = tx.query_row("SELECT * FROM boards WHERE id = ?1", [board_id], board_from_row).optional()? == Some(board);
        let flag: Option<String> = tx.query_row("SELECT value FROM project_meta WHERE key = 'ww_first_space'", [], |r| r.get(0)).optional()?;
        let exact_owner = match owner {
            Some((key, value)) => tx.query_row("SELECT value FROM project_meta WHERE key = ?1", [&key],
                |r| r.get::<_, String>(0)).optional()? == Some(value),
            None => true,
        };
        if !page.is_some_and(|p| p.node_type == "page" && p.title == title
            && p.parent_id == parent_id && p.sort_order == sort_order && p.content == marker)
            || !exact_board || flag.as_deref() != Some("true") || !exact_owner
            || tx.total_changes().checked_sub(before) != Some(expected)
        {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreWorkspaceCreationVerifyFailed, "Не удалось проверить создание пространства", vec![])));
        }
        Ok((id, board_id))
    }

    /// Create a map file and retirement flag atomically. An optional initial
    /// workspace is the first actual mutation of a blank atlas; its file,
    /// flag and content must either all be committed or all be rolled back.
    pub fn create_map_file_verified(&self, parent_id: Option<i64>, initial: Option<serde_json::Value>) -> Result<(i64, String)> {
        self.create_map_file_named_verified(parent_id,initial,"Карта")
    }

    pub fn create_map_file_named_verified(&self, parent_id:Option<i64>, initial:Option<serde_json::Value>, title:&str) -> Result<(i64,String)> {
        if title.trim().is_empty()||title.contains('\0')||title.len()>1024{
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidPageData, "Некорректные данные страницы.", vec![])));
        }
        let tx = self.conn.unchecked_transaction()?;
        let existing: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pages WHERE node_type = 'page' AND substr(content, 1, 7) = 'ww:map:')",
            [], |r| r.get(0))?;
        let flag: Option<String> = tx.query_row("SELECT value FROM project_meta WHERE key = 'ww_first_map'", [], |r| r.get(0)).optional()?;
        let retired = match flag.as_deref() {
            None => false,
            Some(raw) => serde_json::from_str::<bool>(raw).map_err(|_| Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreUnknownFirstMapMarkerFormat, "Неизвестный формат признака первой карты", vec![])))?,
        };
        if initial.is_some() && existing {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreMapFileAlreadyExists, "Файл карты уже появился. Откройте карту снова.", vec![])));
        }
        let first = !retired && !existing;
        if initial.is_some() && first {
            let legacy_exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM project_meta WHERE key = ?1)",
                [crate::map_model::SETTING_KEY], |r| r.get(0))?;
            if legacy_exists {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreAtlasAlreadyPopulated, "Атлас уже содержит данные. Откройте карту снова.", vec![])));
            }
        }
        let sort_order: i64 = tx.query_row("SELECT COALESCE(MAX(sort_order), -1) + 1 FROM pages WHERE parent_id IS ?1",
            [parent_id], |r| r.get(0))?;
        let before = tx.total_changes();
        if tx.execute("INSERT INTO pages(parent_id, node_type, title, sort_order) VALUES(?1, 'page', ?2, ?3)",
            params![parent_id,title,sort_order])? != 1 {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreMapFileNotCreated, "Файл карты не создан", vec![])));
        }
        let id = tx.last_insert_rowid();
        let suffix = if first { String::new() } else { format!(":{id}") };
        let marker = format!("ww:map:{suffix}");
        if tx.execute("UPDATE pages SET content = ?2 WHERE id = ?1", params![id, marker])? != 1
            || tx.execute("INSERT INTO project_meta(key, value) VALUES('ww_first_map', 'true') ON CONFLICT(key) DO UPDATE SET value = excluded.value", [])? != 1
        {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreMapFileNotSaved, "Файл карты не сохранён", vec![])));
        }
        let mut expected_writes = 3;
        let mut expected_workspace = None;
        if let Some(value) = initial {
            let key = format!("{}{}", crate::map_model::SETTING_KEY, suffix);
            let encoded = serde_json::to_string(&value)?;
            // This must be a new workspace, not an upsert of somebody else's data.
            if tx.execute("INSERT INTO project_meta(key, value) VALUES(?1, ?2)", params![key, encoded])? != 1 {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreNewMapDataNotSaved, "Данные новой карты не сохранены", vec![])));
            }
            expected_writes += 1;
            expected_workspace = Some((key, encoded));
        }
        let page = tx.query_row("SELECT * FROM pages WHERE id = ?1", [id], page_from_row).optional()?;
        let flag: Option<String> = tx.query_row("SELECT value FROM project_meta WHERE key = 'ww_first_map'", [], |r| r.get(0)).optional()?;
        let exact_workspace = match expected_workspace {
            Some((key, encoded)) => tx.query_row("SELECT value = ?2 FROM project_meta WHERE key = ?1", params![key, encoded], |r| r.get::<_, bool>(0)).optional()? == Some(true),
            None => true,
        };
        if !page.is_some_and(|p| p.node_type == "page" && p.title == title && p.parent_id == parent_id && p.sort_order == sort_order && p.content == marker)
            || flag.as_deref() != Some("true") || !exact_workspace
            || tx.total_changes().checked_sub(before) != Some(expected_writes)
        {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreMapFileCreationVerifyFailed, "Не удалось проверить создание файла карты", vec![])));
        }
        tx.commit()?;
        Ok((id, suffix))
    }

    pub fn set_project_setting(&self, key: &str, value: &serde_json::Value) -> Result<()> {
        let encoded = serde_json::to_string(value)?;
        self.conn.execute(
            "INSERT INTO project_meta(key, value) VALUES(?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, encoded],
        )?;
        Ok(())
    }

    // ---- Доски -------------------------------------------------------------------

    pub fn get_default_board(&self) -> Result<Option<Board>> {
        Ok(self
            .conn
            .query_row("SELECT * FROM boards ORDER BY (id = ?1) DESC, id LIMIT 1", params![self.active_board.get().unwrap_or(0)], board_from_row)
            .optional()?)
    }

    pub fn list_board_cards(&self, board_id: i64) -> Result<Vec<BoardCard>> {
        let mut stmt = self.conn.prepare("SELECT * FROM board_cards WHERE board_id = ?1 ORDER BY id")?;
        let rows = stmt.query_map(params![board_id], card_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn list_world_linked_cards(&self, object_id: i64) -> Result<Vec<BoardCard>> {
        let mut stmt = self.conn.prepare("SELECT * FROM board_cards WHERE linked_object_type='world' AND linked_object_id=?1 AND EXISTS(SELECT 1 FROM boards WHERE boards.id=board_cards.board_id) ORDER BY board_id,id")?;
        let rows = stmt.query_map([object_id], card_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn create_board_card(&self, board_id: i64, title: &str, card_type: &str, x: f64, y: f64) -> Result<i64> {
        self.create_board_card_with_dimensions(board_id,title,card_type,x,y,(360.,230.))
    }

    /// The caller already owns the transaction (e.g. automatic branches).
    /// The generic legacy constructor above retains its original dimensions.
    pub fn create_board_card_with_dimensions(&self, board_id: i64, title: &str, card_type: &str, x: f64, y: f64, dimensions:(f64,f64)) -> Result<i64> {
        let (width,height)=dimensions;
        if !width.is_finite()||!height.is_finite()||width<=0.||height<=0.{
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidCardSizePosition, "Некорректный размер или положение карточки.", vec![])));
        }
        if self.conn.execute(
            "INSERT INTO board_cards(board_id, card_type, title, x, y, width, height) \
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![board_id, card_type, title, x, y, width, height],
        )? != 1 {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardNotCreated, "Карточка не создана.", vec![])));
        }
        Ok(self.conn.last_insert_rowid())
    }

    /// Create a standalone card directly in its final design. A rejected or
    /// rewritten row must not resize an old card or leave a partial insertion.
    pub fn create_board_card_verified(&self,space_id:i64,board_id:i64,title:&str,card_type:&str,
        position:(f64,f64),dimensions:(f64,f64),color:&str)->Result<i64>{
        let (x,y)=position;let (width,height)=dimensions;
        if ![x,y,width,height].iter().all(|v|v.is_finite())||width<=0.||height<=0. {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidCardSizePosition, "Некорректный размер или положение карточки.", vec![])));
        }
        let tx=self.conn.unchecked_transaction()?;
        Self::verify_board_scope(&tx,space_id,board_id)?;
        let before=tx.total_changes();
        let count=tx.execute("INSERT INTO board_cards(board_id,card_type,title,x,y,width,height,color) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![board_id,card_type,title,x,y,width,height,color])?;
        if count!=1||tx.total_changes().checked_sub(before)!=Some(1) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardCreationVerifyFailed, "Не удалось проверить создание карточки.", vec![])));
        }
        let id=tx.last_insert_rowid();
        let expected=BoardCard{id,board_id,card_type:card_type.to_owned(),title:title.to_owned(),content:String::new(),
            x,y,width,height,color:color.to_owned(),linked_object_type:String::new(),linked_object_id:None,extra_json:"{}".into()};
        Self::verify_board_card_exact(&tx,&expected)?;
        tx.commit()?;
        Ok(id)
    }

    /// Field copies are independent from World records, while blank-space
    /// drops continue using the distinct linked-card API below.
    pub fn copy_world_to_board_field_verified(&self, space_id:i64, expected:&BoardCard,
        object:&WorldObject, category:&str, kind:&str, target:crate::board_fields::BoardFieldTarget,
        replace:bool)->Result<BoardCard>{
        use crate::board_fields::{BoardFields,WorldSnapshot};
        let tx=self.conn.unchecked_transaction()?;
        Self::verify_board_scope(&tx,space_id,expected.board_id)?;
        Self::verify_board_card_exact(&tx,expected)?;
        let current=tx.query_row("SELECT * FROM world_objects WHERE id=?1",[object.id],world_object_from_row).optional()?;
        let current_category:Option<String>=tx.query_row("SELECT name FROM world_categories WHERE id=?1",[object.category_id],|r|r.get(0)).optional()?;
        if current.as_ref()!=Some(object)||current_category.as_deref()!=Some(category){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectChangedDragAgain, "Объект изменился. Повторите перетаскивание.", vec![])));
        }
        // Keep category classification consistent with the existing UI.
        let actual_kind=match category.trim().to_lowercase().as_str(){
            "персонажи"|"персонаж"=>"character","локации"|"локация"=>"location",
            "события"|"событие"=>"event","предметы"|"предмет"=>"item",
            "организации"|"организация"=>"organization","крафты"|"крафт"=>"craft",_=>"note",
        };
        if actual_kind!=kind{return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectTypeChanged, "Тип объекта изменился.", vec![])));}
        let snapshot=WorldSnapshot::from_world(kind,object).map_err(Error::validation)?;
        // Preserve the exact existing spelling: portable asset IDs are hashed
        // from the stored path, and both separators resolve safely below.
        self.resolve_board_snapshot_asset(&snapshot.image_path)?;
        let mut fields=BoardFields::read(&expected.extra_json).map_err(Error::validation)?;
        fields.apply_snapshot(&expected.card_type,target,snapshot,replace).map_err(Error::validation)?;
        let prefer_local=expected.linked_object_type=="world"&&expected.linked_object_id.is_some()&&matches!(target,crate::board_fields::BoardFieldTarget::Portrait|crate::board_fields::BoardFieldTarget::LocationImage|crate::board_fields::BoardFieldTarget::ItemImage|crate::board_fields::BoardFieldTarget::OrganizationEmblem);
        let updated=Self::save_board_fields_in_transaction(&tx,expected,&fields,prefer_local)?;
        tx.commit()?;
        Ok(updated)
    }

    /// Live adaptive references are board-local metadata, not copies of
    /// World records. The same exact source and category must still be
    /// present when a confirmed drop/selection reaches this transaction.
    /// A target of None appends a new field; Some(id) fills that stable slot.
    pub fn attach_world_to_board_adaptive_verified(&self, space_id:i64, expected:&BoardCard,
        object:&WorldObject, category:&Category, target:Option<u64>, replace:bool)->Result<BoardCard>{
        use crate::board_adaptive::{AdaptiveFields,AdaptiveValue};
        let tx=self.conn.unchecked_transaction()?;
        Self::verify_board_scope(&tx,space_id,expected.board_id)?;
        Self::verify_board_card_exact(&tx,expected)?;
        let current=tx.query_row("SELECT * FROM world_objects WHERE id=?1",[object.id],world_object_from_row).optional()?;
        let current_category=tx.query_row("SELECT * FROM world_categories WHERE id=?1",[category.id],category_from_row).optional()?;
        if object.category_id!=category.id || current.as_ref()!=Some(object) || current_category.as_ref()!=Some(category){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreAdaptiveSourceChanged, "Объект или категория изменились. Повторите перетаскивание.", vec![])));
        }
        let prior=AdaptiveFields::read(&expected.extra_json).map_err(Error::validation)?;
        let mut fields=prior.clone();
        let value=AdaptiveValue::World{world_object_id:object.id};
        let slot_id=if let Some(id)=target {
            fields.set(id,value,replace).map_err(Error::validation)?;
            id
        }else{
            fields.add(String::new(),value).map_err(Error::validation)?
        };
        fields.verify_transition(&prior,Some((slot_id,object.id))).map_err(Error::validation)?;
        let updated=Self::save_adaptive_fields_in_transaction(&tx,expected,&fields)?;
        tx.commit()?;
        Ok(updated)
    }

    /// Verified adaptive text/empty field draft save. A new World reference
    /// must go through attach_world_to_board_adaptive_verified instead.
    /// Existing unresolved imported refs may be retained or removed safely.
    pub fn save_board_adaptive_verified(&self,space_id:i64,expected:&BoardCard,
        fields:&crate::board_adaptive::AdaptiveFields)->Result<BoardCard>{
        let tx=self.conn.unchecked_transaction()?;
        Self::verify_board_scope(&tx,space_id,expected.board_id)?;
        Self::verify_board_card_exact(&tx,expected)?;
        let previous=crate::board_adaptive::AdaptiveFields::read(&expected.extra_json).map_err(Error::validation)?;
        fields.verify_transition(&previous,None).map_err(Error::validation)?;
        let updated=Self::save_adaptive_fields_in_transaction(&tx,expected,fields)?;
        tx.commit()?;
        Ok(updated)
    }

    fn save_adaptive_fields_in_transaction(tx:&Connection,expected:&BoardCard,
        fields:&crate::board_adaptive::AdaptiveFields)->Result<BoardCard>{
        let raw=fields.write(&expected.extra_json).map_err(Error::validation)?;
        if raw==expected.extra_json{return Ok(expected.clone());}
        let mut desired=expected.clone();
        desired.extra_json=raw;
        let before=tx.total_changes();
        let affected=tx.execute("UPDATE board_cards SET extra_json=?1 WHERE id=?2 AND board_id=?3 AND extra_json=?4",
            params![desired.extra_json,expected.id,expected.board_id,expected.extra_json])?;
        if affected!=1 || tx.total_changes().checked_sub(before)!=Some(1){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreAdaptiveSaveUnconfirmed, "Не удалось подтвердить сохранение пользовательских полей карточки.", vec![])));
        }
        Self::verify_board_card_exact(tx,&desired)?;
        Ok(desired)
    }

    /// Resolve once per distinct ID from the authoritative World table for
    /// painting or presenting a custom field. Missing IDs are not silently
    /// replaced by same-name objects. A caller can display unavailable state
    /// for missing entries; only paths validated by asset resolution are read.
    pub fn resolve_board_adaptive_objects(&self,fields:&crate::board_adaptive::AdaptiveFields)
        ->Result<std::collections::BTreeMap<i64,(WorldObject,Category)>>{
        fields.validate().map_err(Error::validation)?;
        let mut objects=std::collections::BTreeMap::new();
        let mut seen=HashSet::new();
        for (_,id) in fields.world_references(){
            if !seen.insert(id){continue;}
            if let Some(object)=self.get_world_object(id)?{
                let category=self.conn.query_row("SELECT * FROM world_categories WHERE id=?1",[object.category_id],category_from_row).optional()?;
                if let Some(category)=category{objects.insert(id,(object,category));}
            }
        }
        Ok(objects)
    }

    /// Direct image selection is a separate operation from World object copy.
    /// The selected file is bounded and fully decoded before any write. Its
    /// validated bytes are reused (no second read of mutable source).
    pub fn set_board_field_image_verified(&self,space_id:i64,expected:&BoardCard,
        target:crate::board_fields::BoardFieldTarget,source_path:&Path,replace:bool)->Result<BoardCard>{
        use crate::board_fields::BoardFields;
        use std::io::Write;
        const MAX_FILE:usize=16*1024*1024;
        const MAX_SIDE:u32=8192;
        const MAX_PIXELS:u64=16*1024*1024;
        let tx=self.conn.unchecked_transaction()?;
        Self::verify_board_scope(&tx,space_id,expected.board_id)?;
        Self::verify_board_card_exact(&tx,expected)?;
        if !target.accepts_image(&expected.card_type)||!source_path.is_absolute(){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreChooseFieldImage, "Выберите изображение для этого поля.", vec![])));
        }
        let mut fields=BoardFields::read(&expected.extra_json).map_err(Error::validation)?;
        let source_meta=fs::symlink_metadata(source_path)?;
        if !source_meta.is_file()||source_meta.file_type().is_symlink()||source_meta.len()>MAX_FILE as u64{
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreImageRegularFileLimit, "Выберите обычный файл изображения размером не более 16 МиБ.", vec![])));
        }
        #[cfg(windows)] {
            use std::os::windows::fs::MetadataExt;
            if source_meta.file_attributes()&0x400!=0{
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreChooseRegularImageFile, "Выберите обычный файл изображения.", vec![])));
            }
        }
        let mut bytes=Vec::new();
        fs::File::open(source_path)?.take(MAX_FILE as u64+1).read_to_end(&mut bytes)?;
        if bytes.len()>MAX_FILE{return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreImageTooLarge, "Изображение слишком большое.", vec![])));}
        let format=image::guess_format(&bytes).map_err(|_|Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreUnsupportedImageFile, "Файл не является поддерживаемым изображением.", vec![])))?;
        let extension=match format {
            image::ImageFormat::Png=>"png",image::ImageFormat::Jpeg=>"jpg",image::ImageFormat::Gif=>"gif",
            image::ImageFormat::Bmp=>"bmp",image::ImageFormat::WebP=>"webp",
            _=>return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreImageSupportedFormats, "Поддерживаются PNG, JPEG, GIF, BMP и WebP.", vec![]))),
        };
        let (w,h)=image::io::Reader::with_format(std::io::Cursor::new(&bytes),format).into_dimensions()
            .map_err(|_|Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreImageDimensionsReadFailed, "Не удалось прочитать размеры изображения.", vec![])))?;
        if w==0||h==0||w>MAX_SIDE||h>MAX_SIDE||u64::from(w)*u64::from(h)>MAX_PIXELS{
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreImageSizeSafetyLimit, "Изображение превышает безопасные размеры (8192 по стороне, 16 Мп).", vec![])));
        }
        let mut reader=image::io::Reader::with_format(std::io::Cursor::new(&bytes),format);
        let mut limits=image::io::Limits::default();
        limits.max_image_width=Some(MAX_SIDE);
        limits.max_image_height=Some(MAX_SIDE);
        limits.max_alloc=Some(128*1024*1024);
        reader.limits(limits);
        let decoded=reader.decode().map_err(|_|Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreImageCorruptOrDecodeLimit, "Изображение повреждено или превышает предел декодирования.", vec![])))?;
        if decoded.width()!=w||decoded.height()!=h{return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidImageDimensions, "Некорректные размеры изображения.", vec![])));}
        drop(decoded);
        let project_stem=self.path.file_stem().and_then(|s|s.to_str()).unwrap_or_default();
        let asset_dir_name=format!("{project_stem}_assets");
        // Content-addressed sibling of existing add_asset() resources, with
        // full digest and actual format rather than untrusted filename.
        let digest=format!("{:x}",Sha1::digest(&bytes));
        let file_name=format!("board_{digest}.{extension}");
        let stored=Path::new(&asset_dir_name).join(&file_name).to_string_lossy().into_owned();
        fields.apply_image(&expected.card_type,target,&stored,replace).map_err(Error::validation)?;
        // SQL writes and trigger verification happen before touching assets;
        // the transaction cannot commit until the asset exists and is complete.
        let prefer_local=expected.linked_object_type=="world"&&expected.linked_object_id.is_some()&&matches!(target,crate::board_fields::BoardFieldTarget::Portrait|crate::board_fields::BoardFieldTarget::LocationImage|crate::board_fields::BoardFieldTarget::ItemImage|crate::board_fields::BoardFieldTarget::OrganizationEmblem);
        let updated=Self::save_board_fields_in_transaction(&tx,expected,&fields,prefer_local)?;
        let folder=self.path.parent().unwrap_or_else(||Path::new(".")).join(&asset_dir_name);
        match fs::create_dir(&folder){
            Ok(())=>{},
            Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{},
            Err(e)=>return Err(e.into()),
        }
        let folder_meta=fs::symlink_metadata(&folder)?;
        if !folder_meta.is_dir()||folder_meta.file_type().is_symlink(){return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreProjectResourceFolderUnavailable, "Папка ресурсов проекта недоступна.", vec![])));}
        #[cfg(windows)] {
            use std::os::windows::fs::MetadataExt;
            if folder_meta.file_attributes()&0x400!=0{return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreProjectResourceFolderUnavailable, "Папка ресурсов проекта недоступна.", vec![])));}
        }
        let destination=folder.join(&file_name);
        match fs::OpenOptions::new().write(true).create_new(true).open(&destination){
            Ok(mut output)=>{
                // Never overwrite shared assets. A failed write is our own
                // newly created file; remove that incomplete entry only.
                let saved=output.write_all(&bytes).and_then(|_|output.sync_all());
                drop(output);
                if let Err(e)=saved{
                    let _=fs::remove_file(&destination);
                    return Err(e.into());
                }
            },
            Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{
                let existing=self.resolve_board_snapshot_asset(&stored)?.ok_or_else(||Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreProjectResourceMissing, "Ресурс проекта отсутствует.", vec![])))?;
                let mut existing_bytes=Vec::new();
                fs::File::open(existing)?.take(MAX_FILE as u64+1).read_to_end(&mut existing_bytes)?;
                if existing_bytes!=bytes{return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreResourceImageMismatch, "Существующий ресурс не совпадает с изображением.", vec![])));}
            },
            Err(e)=>return Err(e.into()),
        }
        // On commit failure keep only the completed immutable resource:
        // deleting it could break another reference to the same content.
        tx.commit()?;
        Ok(updated)
    }

    /// Resolve only an owned, ordinary project asset for a typed board
    /// snapshot. Do not send unvalidated copied/imported paths to a renderer.
    /// No binary is read/copied by this function.
    pub fn resolve_board_snapshot_asset(&self,stored:&str)->Result<Option<PathBuf>>{
        use crate::board_fields::local_asset_shape;
        if stored.is_empty(){return Ok(None);}
        if !local_asset_shape(stored){return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidImagePath, "Некорректный путь изображения.", vec![])));}
        let parts:Vec<_>=stored.split(|c|c=='/'||c==char::from(92)).collect();
        let stem=self.path.file_stem().and_then(|s|s.to_str()).unwrap_or_default();
        let expected=format!("{stem}_assets");
        if parts.first().copied()!=Some(expected.as_str()){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreImageWrongProject, "Изображение не принадлежит этому проекту.", vec![])));
        }
        let folder=self.path.parent().unwrap_or_else(||Path::new(".")).join(parts[0]);
        let folder_meta=fs::symlink_metadata(&folder)?;
        if !folder_meta.is_dir()||folder_meta.file_type().is_symlink(){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreImageNotRegularResource, "Изображение не является обычным ресурсом проекта.", vec![])));
        }
        #[cfg(windows)] {
            use std::os::windows::fs::MetadataExt;
            if folder_meta.file_attributes()&0x400!=0{
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreImageNotRegularResource, "Изображение не является обычным ресурсом проекта.", vec![])));
            }
        }
        // Verify the parent before even inspecting child metadata.
        let file=folder.join(parts[1]);
        let file_meta=fs::symlink_metadata(&file)?;
        if !file_meta.is_file()||file_meta.file_type().is_symlink(){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreImageNotRegularResource, "Изображение не является обычным ресурсом проекта.", vec![])));
        }
        #[cfg(windows)] {
            use std::os::windows::fs::MetadataExt;
            if file_meta.file_attributes()&0x400!=0{
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreImageNotRegularResource, "Изображение не является обычным ресурсом проекта.", vec![])));
            }
        }
        Ok(Some(file))
    }

    fn verify_board_scope(tx:&Connection,space_id:i64,board_id:i64)->Result<()> {
        let binding=tx.query_row("SELECT node_type,content FROM pages WHERE id=?1",[space_id],
            |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional()?;
        let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM boards WHERE id=?1)",[board_id],|r|r.get(0))?;
        if !exists||!binding.is_some_and(|(k,c)|k=="page"&&space_file_board(&c)==Some(board_id)){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreWorkspaceChanged, "Пространство изменилось. Откройте его заново.", vec![])));
        }
        Ok(())
    }
    fn verify_board_card_exact(tx:&Connection,expected:&BoardCard)->Result<()> {
        let card=tx.query_row("SELECT * FROM board_cards WHERE id=?1",[expected.id],card_from_row).optional()?;
        if card.as_ref()!=Some(expected){return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardChangedReopen, "Карточка изменилась. Откройте её заново.", vec![])));}
        Ok(())
    }
    fn save_board_fields_in_transaction(tx:&Connection,expected:&BoardCard,fields:&crate::board_fields::BoardFields,prefer_local:bool)->Result<BoardCard>{
        let mut raw=fields.write(&expected.extra_json).map_err(Error::validation)?;
        if prefer_local {
            let mut value:serde_json::Value=serde_json::from_str(&raw)?;
            if value[crate::board_fields::LINKED_IMAGE_PREVIEW_KEY].as_str()!=Some("local"){
                value[crate::board_fields::LINKED_IMAGE_PREVIEW_KEY]=serde_json::json!("local");
                raw=serde_json::to_string(&value)?;
                if raw.len()>crate::board_fields::MAX_FIELDS_BYTES{return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardDataTooLarge, "Слишком большой объём данных карточки", vec![])));}
            }
        }
        if raw==expected.extra_json{return Ok(expected.clone());}
        let mut desired=expected.clone();
        desired.extra_json=raw;
        // A page is plain text; keep the existing content string as legacy
        // display/export fallback when a typed text value is edited.
        if desired.card_type=="page" {
            if let Some(text)=&fields.page_text {desired.content=text.clone();}
        }
        let before=tx.total_changes();
        let affected=tx.execute("UPDATE board_cards SET extra_json=?1,content=?2 WHERE id=?3 AND board_id=?4 AND extra_json=?5",
            params![desired.extra_json,desired.content,expected.id,expected.board_id,expected.extra_json])?;
        if affected!=1||tx.total_changes().checked_sub(before)!=Some(1){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardFieldsSaveFailed, "Не удалось сохранить поля карточки.", vec![])));
        }
        Self::verify_board_card_exact(tx,&desired)?;
        Ok(desired)
    }
    /// Used for structured text, participant/line edits and verified undo.
    /// Expected is the exact current card, not a mutable global selection.
    pub fn save_board_fields_verified(&self,space_id:i64,expected:&BoardCard,fields:&crate::board_fields::BoardFields)->Result<BoardCard>{
        let tx=self.conn.unchecked_transaction()?;
        Self::verify_board_scope(&tx,space_id,expected.board_id)?;
        Self::verify_board_card_exact(&tx,expected)?;
        // Existing missing assets may be retained when an unrelated field is
        // edited. New or restored paths must belong to this exact project.
        fields.validate().map_err(Error::validation)?;
        let previous=crate::board_fields::BoardFields::read(&expected.extra_json).map_err(Error::validation)?;
        let existing:HashSet<_>=previous.image_paths().collect();
        for path in fields.image_paths(){
            if !existing.contains(path){self.resolve_board_snapshot_asset(path)?;}
        }
        let updated=Self::save_board_fields_in_transaction(&tx,expected,fields,false)?;
        tx.commit()?;
        Ok(updated)
    }

    /// Verify the actual painted card set inside the insertion transaction.
    /// A newly committed row can occupy what looked like blank canvas.
    fn verify_board_drop_cards(tx:&Connection,board_id:i64,expected:&[BoardCard])->Result<()>{
        let mut stmt=tx.prepare("SELECT * FROM board_cards WHERE board_id=?1 ORDER BY id")?;
        let actual=stmt.query_map([board_id],card_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        if actual!=expected{return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreBoardChangedDragRetry, BOARD_DROP_CHANGED, vec![])));}
        Ok(())
    }

    /// Create an in-world plain text page with its content in one transaction.
    pub fn create_page_card_from_text_verified(&self,space_id:i64,board_id:i64,title:&str,text:&str,x:f64,y:f64)->Result<i64>{
        self.create_page_card_from_text_inner(space_id,board_id,title,text,x,y,None)
    }

    /// A visible blank-canvas drop additionally binds the actual card rows.
    pub fn create_page_card_from_text_snapshot_verified(&self,space_id:i64,board_id:i64,title:&str,text:&str,x:f64,y:f64,expected:&[BoardCard])->Result<i64>{
        self.create_page_card_from_text_inner(space_id,board_id,title,text,x,y,Some(expected))
    }

    fn create_page_card_from_text_inner(&self,space_id:i64,board_id:i64,title:&str,text:&str,x:f64,y:f64,expected:Option<&[BoardCard]>)->Result<i64>{
        use crate::board_fields::{BoardFields,MAX_TEXT_BYTES};
        if !x.is_finite()||!y.is_finite()||title.trim().is_empty()||title.len()>1024||title.contains('\0'){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidPageData, "Некорректные данные страницы.", vec![])));
        }
        if text.len()>MAX_TEXT_BYTES||text.contains('\0'){return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidTextDocumentPeriod, "Некорректный текстовый документ.", vec![])));}
        let text=text.to_owned();
        let fields=BoardFields{page_text:Some(text.clone()),..BoardFields::default()};
        let raw=fields.write("{}").map_err(Error::validation)?;
        let tx=self.conn.unchecked_transaction()?;
        Self::verify_board_scope(&tx,space_id,board_id)?;
        if let Some(expected)=expected{Self::verify_board_drop_cards(&tx,board_id,expected)?;}
        let (width,height)=crate::story_graph::new_board_card_dimensions("page").expect("page layout");
        let before=tx.total_changes();
        let count=tx.execute("INSERT INTO board_cards(board_id,card_type,title,content,x,y,width,height,extra_json) VALUES(?1,'page',?2,?3,?4,?5,?6,?7,?8)",
            params![board_id,title,text,x,y,width,height,raw])?;
        let id=tx.last_insert_rowid();
        let actual=tx.query_row("SELECT * FROM board_cards WHERE id=?1",[id],card_from_row).optional()?;
        if count!=1||tx.total_changes().checked_sub(before)!=Some(1)||!actual.is_some_and(|c|
            c.board_id==board_id&&c.card_type=="page"&&c.title==title&&c.content==text&&c.x==x&&c.y==y&&c.width==width&&c.height==height
                &&c.extra_json==raw&&c.linked_object_id.is_none()&&c.linked_object_type.is_empty()){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageCreationVerifyFailed, "Не удалось проверить создание страницы.", vec![])));
        }
        tx.commit()?;
        Ok(id)
    }

    /// Insert a World-linked card in the exact open space. A failed
    /// verification/trigger rolls back the whole insertion, not just its link.
    pub fn create_world_linked_card_verified(&self, space: i64, board: i64,
        object: &WorldObject, category: &str, kind: &str, x: f64, y: f64,
        content: &str, extra_json: &str) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        let id = Self::create_world_linked_card_in_transaction(&tx, space, board, object, category, kind, x, y, content, extra_json)?;
        tx.commit()?;
        Ok(id)
    }

    /// A World drag to blank canvas uses the same painted-row guard as a
    /// document drop; other explicit insertion paths retain their semantics.
    pub fn create_world_linked_card_snapshot_verified(&self,space:i64,board:i64,object:&WorldObject,category:&str,kind:&str,x:f64,y:f64,content:&str,extra_json:&str,expected:&[BoardCard])->Result<i64>{
        let tx=self.conn.unchecked_transaction()?;
        Self::verify_board_scope(&tx,space,board)?;
        Self::verify_board_drop_cards(&tx,board,expected)?;
        let id=Self::create_world_linked_card_in_transaction(&tx,space,board,object,category,kind,x,y,content,extra_json)?;
        tx.commit()?;Ok(id)
    }

    /// Context-menu insertion shares the drag/drop transaction. If no space
    /// has yet been opened, create the initial space and its card together;
    /// if a space appeared elsewhere, never silently choose another board.
    pub fn create_world_linked_card_at_end_verified(&self, target: Option<(i64, i64)>,
        object: &WorldObject, category: &str, kind: &str, content: &str,
        extra_json: &str) -> Result<(i64, i64, i64)> {
        self.create_world_linked_card_at_end_named_space_verified(target,object,category,kind,content,extra_json,"Пространство")
    }

    pub fn create_world_linked_card_at_end_named_space_verified(&self,target:Option<(i64,i64)>,
        object:&WorldObject,category:&str,kind:&str,content:&str,extra_json:&str,space_title:&str)->Result<(i64,i64,i64)>{
        let tx = self.conn.unchecked_transaction()?;
        let (space, board) = match target {
            Some(target) => target,
            None => {
                let existing: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pages WHERE substr(content, 1, 9) = 'ww:space:')", [], |r|r.get(0))?;
                if existing { return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreWorkspaceChanged, "Пространство изменилось. Откройте его заново.", vec![]))); }
                Self::create_space_file_in_transaction(&tx,None,space_title)?
            }
        };
        let cards = self.list_board_cards(board)?;
        let mut x = 80.0_f64;
        for card in &cards {
            let end = card.x + if card.width > 80.0 { card.width } else { 360.0 } + 110.0;
            if !end.is_finite() { return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidBoardCardPosition, "Некорректное положение карточки доски", vec![]))); }
            x = x.max(end);
        }
        let y = if cards.is_empty() { 80.0 } else { 100.0 };
        let id = Self::create_world_linked_card_in_transaction(&tx, space, board, object, category, kind, x, y, content, extra_json)?;
        tx.commit()?;
        Ok((space, board, id))
    }

    fn create_world_linked_card_in_transaction(tx: &Connection, space: i64, board: i64,
        object: &WorldObject, category: &str, kind: &str, x: f64, y: f64,
        content: &str, extra_json: &str) -> Result<i64> {
        if !x.is_finite() || !y.is_finite() || object.id <= 0 {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidCardPosition, "Некорректное положение карточки", vec![])));
        }
        let binding = tx.query_row("SELECT node_type,content FROM pages WHERE id=?1", [space],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).optional()?;
        let board_exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM boards WHERE id=?1)", [board], |r| r.get(0))?;
        if !board_exists || !binding.is_some_and(|(k,c)| k == "page" && space_file_board(&c) == Some(board)) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreWorkspaceChanged, "Пространство изменилось. Откройте его заново.", vec![])));
        }
        let current = tx.query_row("SELECT * FROM world_objects WHERE id=?1", [object.id], world_object_from_row).optional()?;
        let current_category: Option<String> = tx.query_row("SELECT name FROM world_categories WHERE id=?1", [object.category_id], |r| r.get(0)).optional()?;
        if current.as_ref() != Some(object) || current_category.as_deref() != Some(category) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectChangedDragAgain, "Объект изменился. Повторите перетаскивание.", vec![])));
        }
        // A fresh World mirror cannot inherit a board-local live reference
        // namespace from arbitrary source extra JSON. The app strips it;
        // reject a caller that bypasses that projection.
        if serde_json::from_str::<serde_json::Value>(extra_json).ok().is_some_and(|v|v.get(crate::board_adaptive::KEY).is_some()){
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreAdaptiveFreshCardSeparate, "Пользовательские поля должны добавляться в созданную карточку отдельно.", vec![])));
        }
        let (width,height)=crate::story_graph::new_board_card_dimensions(kind).unwrap_or((360.,230.));
        let before = tx.total_changes();
        if tx.execute("INSERT INTO board_cards(board_id,card_type,title,content,x,y,width,height,linked_object_type,linked_object_id,extra_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'world',?9,?10)",
            params![board,kind,object.name,content,x,y,width,height,object.id,extra_json])? != 1 {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardCreationRejected, "Создание карточки отклонено", vec![])));
        }
        let id = tx.last_insert_rowid();
        let actual = tx.query_row("SELECT * FROM board_cards WHERE id=?1", [id], card_from_row).optional()?;
        if !actual.is_some_and(|c| c.board_id==board && c.card_type==kind && c.title==object.name
            && c.content==content && c.x==x && c.y==y && c.width==width && c.height==height
            && c.linked_object_type=="world" && c.linked_object_id==Some(object.id) && c.extra_json==extra_json)
            || tx.total_changes().checked_sub(before) != Some(1) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreLinkedCardCreationVerifyFailed, "Не удалось проверить создание связанной карточки", vec![])));
        }
        Ok(id)
    }

    /// Создаёт карточку диалога, карточки реплик и связи `next` одной транзакцией.
    /// Если любая вставка завершится ошибкой, SQLite откатит всю цепочку.
    pub fn create_dialogue_sequence(
        &self,
        board_id: i64,
        title: &str,
        purpose: &str,
        utterances: &[Utterance],
        start_x: f64,
        start_y: f64,
    ) -> Result<(i64, Vec<i64>)> {
        let line_titles:Vec<_>=(1..=utterances.len()).map(|i|format!("Реплика {i}")).collect();
        let summary=format!("Реплик в цепочке: {}",utterances.len());
        self.create_dialogue_sequence_named(board_id,title,purpose,utterances,start_x,start_y,&line_titles,&summary)
    }

    pub fn create_dialogue_sequence_named(&self,board_id:i64,title:&str,purpose:&str,utterances:&[Utterance],
        start_x:f64,start_y:f64,line_titles:&[String],summary:&str)->Result<(i64,Vec<i64>)>{
        let title = title.trim();
        if title.is_empty() || line_titles.len()!=utterances.len() || line_titles.iter().any(|name|name.trim().is_empty()||name.contains('\0')) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDialogueNameRequired, "Введите название диалога.", vec![])));
        }
        if utterances.is_empty() {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDialogueAtLeastOneLine, "Добавьте хотя бы одну реплику.", vec![])));
        }
        if !start_x.is_finite() || !start_y.is_finite() {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidChainPosition, "Некорректное положение цепочки на доске.", vec![])));
        }

        let dialogue_color = crate::story_graph::story_node_type("dialogue")
            .map(|info| info.color)
            .unwrap_or("#E2EAF4");
        let line_color = crate::story_graph::story_node_type("line")
            .map(|info| info.color)
            .unwrap_or("#E5EDF2");
        let dialogue_extra = serde_json::json!({
            "dialogue_purpose": purpose.trim(),
            "short_description": summary,
        });
        let dialogue_extra = serde_json::to_string(&dialogue_extra)?;

        let (dialogue_w,dialogue_h)=crate::story_graph::new_board_card_dimensions("dialogue").expect("dialogue layout");
        let (line_w,line_h)=crate::story_graph::new_board_card_dimensions("line").expect("line layout");
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO board_cards(
                board_id, card_type, title, content, x, y, width, height, color,
                linked_object_type, linked_object_id, extra_json
             ) VALUES(?1, 'dialogue', ?2, '', ?3, ?4, ?5, ?6, ?7, '', NULL, ?8)",
            params![board_id, title, start_x, start_y,dialogue_w,dialogue_h,dialogue_color,dialogue_extra],
        )?;
        let dialogue_id = tx.last_insert_rowid();

        let mut line_ids = Vec::with_capacity(utterances.len());
        let mut previous_id = dialogue_id;
        // Retain the established imported chain positions.
        let spacing_x = 470.0_f64;
        for (index, utterance) in utterances.iter().enumerate() {
            let line_title = &line_titles[index];
            let extra = serde_json::json!({
                "speaker": utterance.speaker,
                "dialogue_text": utterance.dialogue_text,
                "stage_direction": utterance.stage_direction,
                "menu_text": "",
            });
            let extra = serde_json::to_string(&extra)?;
            let x = start_x + spacing_x * (index + 1) as f64;
            tx.execute(
                "INSERT INTO board_cards(
                    board_id, card_type, title, content, x, y, width, height, color,
                    linked_object_type, linked_object_id, extra_json
                 ) VALUES(?1, 'line', ?2, '', ?3, ?4, ?5, ?6, ?7, '', NULL, ?8)",
                params![board_id,line_title,x,start_y,line_w,line_h,line_color,extra],
            )?;
            let line_id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO board_connections(
                    board_id, source_card_id, target_card_id, connection_type, label,
                    source_anchor, target_anchor
                 ) VALUES(?1, ?2, ?3, 'next', '', 'right', 'left')",
                params![board_id, previous_id, line_id],
            )?;
            line_ids.push(line_id);
            previous_id = line_id;
        }

        tx.commit()?;
        Ok((dialogue_id, line_ids))
    }

    pub fn update_board_card(&self, card_id: i64, patch: &BoardCardPatch) -> Result<()> {
        let mut set = SetClause::default();
        set.text("card_type", &patch.card_type);
        set.text("title", &patch.title);
        set.text("content", &patch.content);
        set.real("x", patch.x);
        set.real("y", patch.y);
        set.real("width", patch.width);
        set.real("height", patch.height);
        set.text("color", &patch.color);
        set.text("linked_object_type", &patch.linked_object_type);
        if let Some(linked) = patch.linked_object_id {
            set.push("linked_object_id", opt_int(linked));
        }
        set.text("extra_json", &patch.extra_json);
        set.run(&self.conn, "board_cards", card_id, false)
    }

    /// Re-read only the requested cards' positions in a consistent snapshot,
    /// used after rollback; absent IDs were removed or reassigned.
    pub fn board_card_positions(&self, board_id: i64, ids: impl IntoIterator<Item = i64>) -> Result<Vec<(i64, f64, f64)>> {
        let tx = self.conn.unchecked_transaction()?;
        let mut positions = Vec::new();
        {
            let mut select = tx.prepare("SELECT id,x,y FROM board_cards WHERE board_id=?1 AND id=?2")?;
            for id in ids {
                if let Some(position) = select.query_row(params![board_id, id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?
                {
                    positions.push(position);
                }
            }
        }
        tx.commit()?;
        Ok(positions)
    }

    /// Persist the complete drag in one transaction. The original space must
    /// still name this board and every participating card still have the same
    /// starting position. A rejected or altered update rolls back the group.
    pub fn move_board_cards_verified(&self, space_id: i64, board_id: i64, changes: &[BoardPositionChange]) -> Result<()> {
        if changes.is_empty() { return Ok(()); }
        let mut ids = HashSet::new();
        if changes.iter().any(|change| !ids.insert(change.id)
            || ![change.original.0, change.original.1, change.proposed.0, change.proposed.1].iter().all(|v| v.is_finite()))
        {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidCardCoordinates, "Некорректные координаты карточек", vec![])));
        }
        let tx = self.conn.unchecked_transaction()?;
        let binding = tx.query_row("SELECT node_type,content FROM pages WHERE id=?1", [space_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).optional()?;
        let board_exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM boards WHERE id=?1)", [board_id], |r| r.get(0))?;
        if !board_exists || !binding.is_some_and(|(kind, content)| kind == "page" && space_file_board(&content) == Some(board_id)) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreWorkspaceChangedOrMissing, "Пространство изменилось или больше не существует. Откройте его заново.", vec![])));
        }
        let mut expected = Vec::with_capacity(changes.len());
        {
            let mut select = tx.prepare("SELECT * FROM board_cards WHERE id=?1 AND board_id=?2")?;
            for change in changes {
                let mut row = select.query_row(params![change.id, board_id], card_from_row).optional()?
                    .ok_or_else(|| Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardNotOnBoard, "Карточка больше не находится на этой доске", vec![])))?;
                if (row.x, row.y) != change.original {
                    return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardPositionChangedRetry, "Положение карточки уже изменилось. Повторите перемещение.", vec![])));
                }
                (row.x, row.y) = change.proposed;
                expected.push(row);
            }
        }
        let before = tx.total_changes();
        let mut writes = 0u64;
        for change in changes.iter().filter(|change| change.original != change.proposed) {
            if tx.execute("UPDATE board_cards SET x=?3,y=?4 WHERE id=?1 AND board_id=?2",
                params![change.id, board_id, change.proposed.0, change.proposed.1])? != 1
            {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardMoveRejected, "Перемещение карточки отклонено", vec![])));
            }
            writes += 1;
        }
        {
            let mut select = tx.prepare("SELECT * FROM board_cards WHERE id=?1 AND board_id=?2")?;
            for row in &expected {
                let actual = select.query_row(params![row.id, board_id], card_from_row).optional()?;
                if actual.as_ref() != Some(row) {
                    return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardPositionsVerifyFailed, "Не удалось проверить сохранённые позиции карточек", vec![])));
                }
            }
        }
        // The project schema has no production triggers that require extra
        // changes for position updates; fail closed if an external trigger
        // modifies any row/metadata/relationship during this drag.
        if tx.total_changes().checked_sub(before) != Some(writes) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardMoveModifiedOtherData, "Перемещение изменило посторонние данные", vec![])));
        }
        tx.commit()?;
        Ok(())
    }

    /// Atomically arrange only narrative cards from the exact visible board.
    /// A size, edge, atlas position or space change invalidates this plan.
    pub fn layout_board_cards_verified(&self, space: &Page, board: &Board,
        cards: &[BoardCard], edges: &[BoardConnection],
        positions: &std::collections::HashMap<i64, (f64, f64)>) -> Result<usize>
    {
        self.layout_board_cards_verified_scope(space,board,cards,edges,positions,false)
    }

    /// The explicit whole-board command can arrange atlas and story cards.
    /// The same verified transaction protects every row and all connections.
    pub fn layout_all_board_cards_verified(&self,space:&Page,board:&Board,cards:&[BoardCard],edges:&[BoardConnection],
        positions:&std::collections::HashMap<i64,(f64,f64)>)->Result<usize>{
        self.layout_board_cards_verified_scope(space,board,cards,edges,positions,true)
    }

    fn layout_board_cards_verified_scope(&self,space:&Page,board:&Board,cards:&[BoardCard],edges:&[BoardConnection],
        positions:&std::collections::HashMap<i64,(f64,f64)>,all:bool)->Result<usize>{
        let tx = self.conn.unchecked_transaction()?;
        let actual_space = || tx.query_row("SELECT * FROM pages WHERE id=?1", [space.id], page_from_row).optional();
        let actual_board = || tx.query_row("SELECT * FROM boards WHERE id=?1", [board.id], board_from_row).optional();
        if space.node_type != "page" || space_file_board(&space.content) != Some(board.id)
            || actual_space()?.as_ref() != Some(space) || actual_board()?.as_ref() != Some(board)
            || self.list_board_cards(board.id)? != cards || self.list_board_connections(board.id)? != edges
        {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreBoardChangedLayoutRetry, "Доска изменилась. Откройте пространство заново и повторите расстановку.", vec![])));
        }
        let mut expected = cards.to_vec();
        let mut writes = 0usize;
        let story_count = expected.iter().filter(|card| all||crate::story_graph::is_story_node_type(&card.card_type)).count();
        if positions.len() != story_count {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardSetChanged, "Состав карточек изменился", vec![])));
        }
        let before = tx.total_changes();
        for card in &mut expected {
            if !all&&!crate::story_graph::is_story_node_type(&card.card_type) { continue; }
            let &(x,y) = positions.get(&card.id).ok_or_else(|| Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardNotFound, "Карточка не найдена", vec![])))?;
            if !x.is_finite() || !y.is_finite() { return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidCardCoordinates, "Некорректные координаты карточек", vec![]))); }
            if (card.x, card.y) == (x,y) { continue; }
            if tx.execute("UPDATE board_cards SET x=?3,y=?4 WHERE id=?1 AND board_id=?2",
                params![card.id, board.id, x, y])? != 1
            {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardArrangeRejected, "Расстановка карточки отклонена", vec![])));
            }
            (card.x,card.y) = (x,y);
            writes += 1;
        }
        if self.list_board_cards(board.id)? != expected || self.list_board_connections(board.id)? != edges
            || actual_space()?.as_ref() != Some(space) || actual_board()?.as_ref() != Some(board)
            || tx.total_changes().checked_sub(before) != Some(writes as u64)
        {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreBoardLayoutConfirmFailed, "Не удалось подтвердить расстановку. Изменения отменены.", vec![])));
        }
        tx.commit()?;
        Ok(writes)
    }

    /// Capture the precise cards and incident connections bound to this space.
    pub fn board_delete_scope(&self, space: i64, board: i64, ids: &[i64]) -> Result<BoardDeleteScope> {
        board_delete_scope(&self.conn, space, board, ids)
    }

    /// Validate the same scope inside one transaction, including legacy schemas
    /// without foreign key cascades. Any failure rolls back the entire batch.
    pub fn delete_board_confirmed(&self, expected: &BoardDeleteScope) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let ids: Vec<_> = expected.cards.iter().map(|card| card.id).collect();
        if board_delete_scope(&tx, expected.space, expected.board.id, &ids)? != *expected {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardLinksChangedDeleteAgain, "Карточки или связи изменились. Подтвердите удаление заново.", vec![])));
        }
        let before = tx.total_changes();
        for edge in &expected.connections {
            if tx.execute("DELETE FROM board_connections WHERE id=?1 AND board_id=?2", params![edge.id, expected.board.id])? != 1 {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreConnectionDeletionRejected, "Удаление связи отклонено", vec![])));
            }
        }
        for card in &expected.cards {
            if tx.execute("DELETE FROM board_cards WHERE id=?1 AND board_id=?2", params![card.id, expected.board.id])? != 1 {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardDeletionRejected, "Удаление карточки отклонено", vec![])));
            }
        }
        if tx.total_changes().checked_sub(before) != Some((expected.cards.len() + expected.connections.len()) as u64) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDeletionModifiedUnexpectedRecords, "Удаление изменило непредусмотренные записи", vec![])));
        }
        tx.commit()?;
        Ok(())
    }

    /// Сначала явно удаляет входящие и исходящие стрелки (это же чинит проекты ранних схем без каскадов).
    pub fn delete_board_card(&self, card_id: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM board_connections WHERE source_card_id = ?1 OR target_card_id = ?1",
            params![card_id],
        )?;
        tx.execute("DELETE FROM board_cards WHERE id = ?1", params![card_id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_board_connections(&self, board_id: i64) -> Result<Vec<BoardConnection>> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM board_connections WHERE board_id = ?1 ORDER BY id")?;
        let rows = stmt
            .query_map(params![board_id], connection_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn create_board_connection(
        &self,
        board_id: i64,
        source_card_id: i64,
        target_card_id: i64,
        spec: &ConnectionSpec,
    ) -> Result<i64> {
        if source_card_id == target_card_id {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardCannotConnectToSelf, "Нельзя соединить карточку саму с собой", vec![])));
        }
        self.conn.execute(
            "INSERT INTO board_connections(\
             board_id, source_card_id, target_card_id, connection_type, label, source_anchor, target_anchor\
             ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                board_id,
                source_card_id,
                target_card_id,
                spec.connection_type,
                spec.label,
                spec.source_anchor,
                spec.target_anchor
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_board_connection(&self, connection_id: i64, patch: &ConnectionPatch) -> Result<()> {
        let mut set = SetClause::default();
        set.text("connection_type", &patch.connection_type);
        set.text("label", &patch.label);
        set.text("source_anchor", &patch.source_anchor);
        set.text("target_anchor", &patch.target_anchor);
        set.run(&self.conn, "board_connections", connection_id, false)
    }

    pub fn delete_board_connection(&self, connection_id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM board_connections WHERE id = ?1", params![connection_id])?;
        Ok(())
    }

    // ---- Переменные сюжета ---------------------------------------------------------

    pub fn list_story_variables(&self, board_id: i64) -> Result<Vec<StoryVariable>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM story_variables WHERE board_id = ?1 ORDER BY name COLLATE NOCASE, id",
        )?;
        let rows = stmt
            .query_map(params![board_id], variable_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn create_story_variable(
        &self,
        board_id: i64,
        name: &str,
        value_type: &str,
        initial_value: &str,
        description: &str,
    ) -> Result<i64> {
        let clean_name = name.trim();
        let clean_type = value_type.trim().to_lowercase();
        if clean_name.is_empty() {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreVariableNameEmpty, "Имя переменной не может быть пустым.", vec![])));
        }
        if !is_valid_value_type(&clean_type) {
            return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreUnknownVariableType, "Неизвестный тип переменной.", vec![])));
        }
        self.conn.execute(
            "INSERT INTO story_variables(board_id, name, value_type, initial_value, description) \
             VALUES(?1, ?2, ?3, ?4, ?5)",
            params![board_id, clean_name, clean_type, initial_value, description],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_story_variable(&self, variable_id: i64, patch: &StoryVariablePatch) -> Result<()> {
        if let Some(name) = &patch.name {
            if name.trim().is_empty() {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreVariableNameEmpty, "Имя переменной не может быть пустым.", vec![])));
            }
        }
        if let Some(value_type) = &patch.value_type {
            if !is_valid_value_type(&value_type.to_lowercase()) {
                return Err(Error::validation(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreUnknownVariableType, "Неизвестный тип переменной.", vec![])));
            }
        }
        let mut set = SetClause::default();
        set.text("name", &patch.name);
        set.text("value_type", &patch.value_type);
        set.text("initial_value", &patch.initial_value);
        set.text("description", &patch.description);
        set.run(&self.conn, "story_variables", variable_id, false)
    }

    pub fn delete_story_variable(&self, variable_id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM story_variables WHERE id = ?1", params![variable_id])?;
        Ok(())
    }
}
