//! Portable narrative data, never a project backup or executable asset bundle.
use crate::{document::{Block, Document, Inline}, map_model::{MapData, workspace_readable,marker_world_object_id}, Error, ProjectDatabase, Result};
use rusqlite::{Connection, OptionalExtension, Row};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::collections::{BTreeSet, HashMap, HashSet};
use crate::recipe::{recipe_category, linked_ingredient_ids_typed};

type Assets = BTreeSet<String>;
fn asset(raw: &str, assets: &mut Assets) -> Option<String> {
    if raw.trim().is_empty() { return None; }
    // Opaque ID only. No path resolution, file reads, or network access.
    let id = format!("{:x}", Sha1::digest(raw.as_bytes()));
    assets.insert(id.clone());
    Some(id)
}
fn invalid(reason: impl Into<crate::error::ValidationMessage>) -> Error { Error::Validation(reason.into()) }
// Only user-visible names and stable IDs belong in diagnostics. In
// particular never include arbitrary malformed JSON values or asset paths.
fn diagnostic_label(value:&str,limit:usize)->crate::error::ValidationMessage{
    let value=value.trim();
    if value.is_empty(){return crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDiagnosticUntitled,"Без названия",vec![]);}
    let mut label:String=value.chars().take(limit).map(|c|if c.is_control(){' '}else{c}).collect();
    if value.chars().nth(limit).is_some(){label.push('…');}
    label.into()
}
fn diagnostic_title(value:&str)->crate::error::ValidationMessage{diagnostic_label(value,24)}
fn diagnostic_id(value:&str)->crate::error::ValidationMessage{
    if value.is_empty(){crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDiagnosticWithoutId,"без ID",vec![])}else{diagnostic_label(value,64)}
}
fn json_title(value:&Value)->crate::error::ValidationMessage{diagnostic_title(value["title"].as_str().unwrap_or(""))}
fn map_title_message(title:&str,legacy:bool)->crate::error::ValidationMessage{
    if legacy{crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreDiagnosticMap,"Карта",vec![])}
    else{diagnostic_title(title)}
}
fn json_map_title(map:&Value)->crate::error::ValidationMessage{
    map_title_message(map["title"].as_str().unwrap_or(""),map["page_id"].is_null()&&map["id"]=="legacy")
}
fn missing_endpoint_message(source_exists:bool,target_exists:bool)->crate::error::ValidationMessage{
    use crate::error::{DiagnosticCode as C,ValidationMessage as M};
    match (source_exists,target_exists){
        (false,true)=>M::localized(C::CoreMissingRouteSource,"источник",vec![]),
        (true,false)=>M::localized(C::CoreMissingRouteTarget,"цель",vec![]),
        _=>M::localized(C::CoreMissingRouteBothEnds,"оба конца",vec![]),
    }
}
fn id(row: &Row<'_>, index: usize) -> rusqlite::Result<String> { Ok(row.get::<_, i64>(index)?.to_string()) }
fn ref_id(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<String>> {
    Ok(row.get::<_, Option<i64>>(index)?.map(|v| v.to_string()))
}
fn s(row: &Row<'_>, index: usize) -> rusqlite::Result<String> { row.get(index) }
fn n(row: &Row<'_>, index: usize) -> rusqlite::Result<i64> { row.get(index) }
fn f(row: &Row<'_>, index: usize) -> Result<f64> {
    let v: f64 = row.get(index)?;
    if v.is_finite() { Ok(v) } else { Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidCardGeometry, "Некорректная геометрия карточки", vec![]))) }
}
fn query<P: rusqlite::Params>(db: &Connection, sql: &str, args: P, mut decode: impl FnMut(&Row<'_>) -> Result<Value>) -> Result<Vec<Value>> {
    let mut stmt = db.prepare(sql)?;
    let mut rows = stmt.query(args)?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? { out.push(decode(row)?); }
    Ok(out)
}

#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum LinkTarget { Page(i64), World(i64) }
fn portable_blocks(blocks: &mut [Block], assets: &mut Assets, links: &mut BTreeSet<LinkTarget>) {
    for block in blocks {
        match block {
            Block::Paragraph(p) => for inline in &mut p.inlines {
                match inline {
                    Inline::Image {src, ..} => {
                        *src = asset(src, assets).map(|id| format!("worldwriter-asset://{id}")).unwrap_or_default();
                    }
                    Inline::Text {style, ..} => {
                        // Only the existing internal numeric reference forms, not arbitrary local URLs.
                        if let Some(url) = style.link.as_deref() {
                            let target = url.strip_prefix("writerworld-page://").and_then(|v| v.parse::<i64>().ok()).map(LinkTarget::Page)
                                .or_else(|| url.strip_prefix("writerworld-object://").or_else(|| url.strip_prefix("writerworld-world://"))
                                    .and_then(|v| v.parse::<i64>().ok()).map(LinkTarget::World));
                            if let Some(target) = target { links.insert(target); }
                            else { style.link = None; }
                        }
                    }
                    _ => {}
                }
            },
            Block::Table(table) => {
                // Older documents can retain arbitrary HTML table attributes.
                table.attrs.retain(|(k,_)| matches!(k.to_ascii_lowercase().as_str(), "border"|"cellpadding"|"cellspacing"|"width"|"height"|"align"));
                for row in &mut table.rows { for cell in row {
                    cell.attrs.retain(|(k,_)| matches!(k.to_ascii_lowercase().as_str(), "colspan"|"rowspan"|"width"|"height"|"align"|"valign"));
                    portable_blocks(&mut cell.blocks, assets, links);
                }}
            }
            _ => {}
        }
    }
}

fn portable_extra(raw: &str, assets: &mut Assets) -> Result<String> {
    fn clean(value: &mut Value, assets: &mut Assets) {
        match value {
            Value::Object(o) => {
                let keys: Vec<String> = o.keys().cloned().collect();
                for key in keys {
                    let lower = key.to_ascii_lowercase();
                    if lower == "image_path" || lower == "background_asset" {
                        let replacement = o.remove(&key).and_then(|v| v.as_str().and_then(|s| asset(s, assets)));
                        o.insert(if lower == "image_path" {"image_asset_id"} else {"background_asset_id"}.into(),json!(replacement));
                    } else if lower == "path" || lower.ends_with("_path") || lower.ends_with("_url") {
                        o.remove(&key);
                    } else if let Some(v) = o.get_mut(&key) {
                        if (lower == "id" || lower.ends_with("_id")) && v.is_number() { *v = Value::String(v.to_string()); }
                        else { clean(v, assets); }
                    }
                }
            }
            Value::Array(a) => for v in a { clean(v,assets); },
            _ => {}
        }
    }
    let mut v: Value = if raw.trim().is_empty() { json!({}) } else { serde_json::from_str(raw)? };
    clean(&mut v,assets);
    Ok(serde_json::to_string(&v)?)
}

fn map_record(db: &Connection, map_id: &str, page_id: Option<&str>, title: &str, key: &str, assets: &mut Assets) -> Result<Value> {
    let raw: Option<String> = db.query_row("SELECT value FROM project_meta WHERE key=?1",[key],|r|r.get(0)).optional()?;
    let map_title=map_title_message(title,page_id.is_none());
    let raw: Option<Value> = raw.map(|s|serde_json::from_str(&s)
        .map_err(|_|invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportMapInvalidJson, format!("Карта #{map_id} «{map_title}»: некорректный JSON. Проверьте карту."), vec![("map_id", crate::error::DiagnosticArg::Literal(map_id.to_string())), ("map_title", map_title.as_arg())])))).transpose()?;
    // The existing readability guard also rejects malformed marker world
    // IDs. Surface that specific location without accepting any older or
    // other invalid workspace shape that was previously rejected.
    if !workspace_readable(raw.as_ref()) {
        if let Some(marker)=raw.as_ref().and_then(|v|v.get("markers")).and_then(Value::as_array)
            .into_iter().flatten().find(|m|m.get("world_object_id").is_some_and(|v|!v.is_null()&&marker_world_object_id(v).is_none())){
            let marker_id=diagnostic_id(marker["id"].as_str().unwrap_or(""));
            let marker_title=json_title(marker);
            return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportMarkerInvalidWorldId, format!("Карта #{map_id}, метка «{marker_id}»: некорректный ID объекта мира (world_object_id). «{map_title}» / «{marker_title}». Проверьте связь."), vec![("map_id", crate::error::DiagnosticArg::Literal(map_id.to_string())), ("marker_id", marker_id.as_arg()), ("map_title", map_title.as_arg()), ("marker_title", marker_title.as_arg())])));
        }
        return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportMapUnsupportedData, format!("Карта #{map_id} «{map_title}»: неподдерживаемые данные. Проверьте карту."), vec![("map_id", crate::error::DiagnosticArg::Literal(map_id.to_string())), ("map_title", map_title.as_arg())])));
    }
    let mut seen = HashSet::new();
    for marker in raw.as_ref().and_then(|v|v.get("markers")).and_then(Value::as_array).into_iter().flatten() {
        let i=marker.get("id").and_then(Value::as_str).filter(|s|!s.is_empty()).ok_or_else(||invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportMarkerMissingId, format!("Карта #{map_id} «{map_title}»: метка без ID. Проверьте карту."), vec![("map_id", crate::error::DiagnosticArg::Literal(map_id.to_string())), ("map_title", map_title.as_arg())])))?;
        if !seen.insert(i) { return Err(invalid({ let __diagnostic_p0 = &(diagnostic_id(i)); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportDuplicateMarkerId, format!("Карта #{map_id} «{map_title}»: дублирующийся ID метки «{}». Проверьте карту.", __diagnostic_p0), vec![("map_id", crate::error::DiagnosticArg::Literal(map_id.to_string())), ("map_title", map_title.as_arg()), ("p0", __diagnostic_p0.as_arg())]) })); }
        if marker.get("world_object_id").is_some_and(|v|!v.is_null()&&marker_world_object_id(v).is_none()){
            return Err(invalid({ let __diagnostic_p0 = &(diagnostic_id(i)); let __diagnostic_p1 = &(json_title(marker)); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportAnonymousMarkerInvalidWorldId, format!("Карта #{map_id}, метка «{}»: некорректный ID объекта мира (world_object_id). «{map_title}» / «{}». Проверьте связь.", __diagnostic_p0, __diagnostic_p1), vec![("map_id", crate::error::DiagnosticArg::Literal(map_id.to_string())), ("p0", __diagnostic_p0.as_arg()), ("map_title", map_title.as_arg()), ("p1", __diagnostic_p1.as_arg())]) }));
        }
    }
    let data = MapData::from_value(raw.clone());
    let markers: Vec<Value> = data.markers.iter().map(|m|{
        let mut marker=json!({"id":m.id,"title":m.title,"kind":m.kind,"color":m.color,"image_asset_id":asset(&m.image_path,assets),"x":m.x,"y":m.y,"coordinate_anchor":"tip"});
        // v1 IDs are strings, including >2^53. Historical unlinked markers
        // retain exactly the old field set.
        if let Some(id)=m.world_object_id {marker["world_object_id"]=Value::String(id.to_string());}
        marker
    }).collect();
    let mut route_ids=HashSet::new();
    let mut routes=Vec::new();
    for c in &data.connections {
        let i=c.get("id").and_then(Value::as_str).filter(|s|!s.is_empty())
            .ok_or_else(||invalid({ let __diagnostic_p0 = &(json_title(c)); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportRouteMissingId, format!("Карта #{map_id} «{map_title}»: маршрут «{}» без ID. Проверьте карту.", __diagnostic_p0), vec![("map_id", crate::error::DiagnosticArg::Literal(map_id.to_string())), ("map_title", map_title.as_arg()), ("p0", __diagnostic_p0.as_arg())]) }))?;
        if !route_ids.insert(i) { return Err(invalid({ let __diagnostic_p0 = &(diagnostic_id(i)); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportDuplicateRouteId, format!("Карта #{map_id} «{map_title}»: дублирующийся ID маршрута «{}». Проверьте карту.", __diagnostic_p0), vec![("map_id", crate::error::DiagnosticArg::Literal(map_id.to_string())), ("map_title", map_title.as_arg()), ("p0", __diagnostic_p0.as_arg())]) })); }
        let source=c.get("source_id").and_then(Value::as_str).unwrap_or("");
        let target=c.get("target_id").and_then(Value::as_str).unwrap_or("");
        match (seen.contains(source),seen.contains(target)){
            (true,true)=>{},
            (a,b)=>{
                let missing=missing_endpoint_message(a,b);
                let route_id=diagnostic_id(i);let route_title=json_title(c);
                return Err(invalid({ let __diagnostic_p0 = &(diagnostic_id(source)); let __diagnostic_p1 = &(diagnostic_id(target)); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportRouteMissingMarker, format!("Карта #{map_id}, маршрут «{route_id}»: отсутствует метка ({missing}); #{} → #{}. «{map_title}» / «{route_title}». Проверьте связь.", __diagnostic_p0, __diagnostic_p1), vec![("map_id", crate::error::DiagnosticArg::Literal(map_id.to_string())), ("route_id", route_id.as_arg()), ("missing", missing.as_arg()), ("p0", __diagnostic_p0.as_arg()), ("p1", __diagnostic_p1.as_arg()), ("map_title", map_title.as_arg()), ("route_title", route_title.as_arg())]) }));
            }
        }
        let world = match c.get("world_object_id") {
            None | Some(Value::Null) => None,
            Some(v) => Some(marker_world_object_id(v).ok_or_else(||{
                let route_id=diagnostic_id(i);let route_title=json_title(c);
                invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportRouteInvalidWorldId, format!("Карта #{map_id}, маршрут «{route_id}»: некорректный ID объекта мира (world_object_id). «{map_title}» / «{route_title}». Проверьте связь."), vec![("map_id", crate::error::DiagnosticArg::Literal(map_id.to_string())), ("route_id", route_id.as_arg()), ("map_title", map_title.as_arg()), ("route_title", route_title.as_arg())]))
            })?.to_string()),
        };
        routes.push(json!({"id":i,"title":c.get("title").and_then(Value::as_str).unwrap_or(""),"source_id":source,"target_id":target,"color":c.get("color").and_then(Value::as_str).unwrap_or(""),"world_object_id":world}));
    }
    Ok(json!({"id":map_id,"page_id":page_id,"title":title,"background_asset_id":asset(&data.background_asset,assets),"markers":markers,"routes":routes}))
}

/// Read exactly one already-saved project in a consistent SQLite snapshot.
pub fn snapshot(project: &ProjectDatabase) -> Result<Value> {
    let tx=project.connection().unchecked_transaction()?;
    let db=&*tx;
    let mut assets=Assets::new();
    let mut maps=Vec::new();
    let mut map_keys=HashSet::new();
    let mut manuscript_links=Vec::new();
    let pages=query(db,"SELECT id,parent_id,node_type,title,content,sort_order FROM pages ORDER BY parent_id,sort_order,id",[],|r|{
        let i=id(r,0)?; let node=s(r,2)?; let title=s(r,3)?; let content=s(r,4)?;
        let mut board=None;let mut map=None;let mut html=String::new();let mut text=String::new();
        let kind=if node=="folder" {"folder"} else if let Some(b)=content.strip_prefix("ww:space:") {
            let b=b.parse::<i64>().map_err(|_|invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreInvalidBoardReference, "Некорректная ссылка на доску", vec![])))?;
            board=Some(b.to_string()); "board"
        } else if let Some(suffix)=content.strip_prefix("ww:map:") {
            let key=format!("map_workspace{suffix}");
            if !map_keys.insert(key.clone()){return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreTwoPagesSameMap, "Две страницы ссылаются на одну карту", vec![])));}
            maps.push(map_record(db,&i,Some(&i),&title,&key,&mut assets)?);
            map=Some(i.clone()); "map"
        } else {
            let mut doc=Document::from_html(&content);
            text=doc.plain_text();
            let mut links=BTreeSet::new();
            portable_blocks(&mut doc.blocks,&mut assets,&mut links);
            if !links.is_empty() { manuscript_links.push((i.clone(), title.clone(), links)); }
            html=doc.to_html(); "page"
        };
        Ok(json!({"id":i,"parent_id":ref_id(r,1)?,"kind":kind,"title":title,"sort_order":n(r,5)?,"html":html,"text":text,"board_id":board,"map_id":map}))
    })?;
    if map_keys.is_empty() {
        // With no map page, only a pre-file atlas is visible in the editor.
        // Creation of the first map file retires that fallback permanently;
        // the unbound workspace is kept for recovery, not for publication.
        // Match load_map: only JSON boolean true is the retirement marker.
        let flag: Option<String> = db.query_row(
            "SELECT value FROM project_meta WHERE key='ww_first_map'", [], |r|r.get(0)).optional()?;
        let retired = flag.as_deref().and_then(|raw|serde_json::from_str::<bool>(raw).ok()) == Some(true);
        if !retired {
            let exists: bool=db.query_row("SELECT EXISTS(SELECT 1 FROM project_meta WHERE key='map_workspace')",[],|r|r.get(0))?;
            if exists {maps.push(map_record(db,"legacy",None,"Карта","map_workspace",&mut assets)?);}
        }
    }
    let categories=query(db,"SELECT id,name,sort_order,is_default FROM world_categories ORDER BY sort_order,id",[],|r|
        Ok(json!({"id":id(r,0)?,"name":s(r,1)?,"sort_order":n(r,2)?,"is_default":n(r,3)?!=0})))?;
    let recipe_categories: HashSet<_> = categories.iter().filter(|c|recipe_category(c["name"].as_str().unwrap_or("")))
        .filter_map(|c|c["id"].as_str()).collect();
    let mut recipe_links=Vec::new();
    let world_objects=query(db,"SELECT id,category_id,name,short_description,description,image_path,extra_json,sort_order FROM world_objects ORDER BY category_id,sort_order,id",[],|r|{
        let object_id=id(r,0)?; let category_id=id(r,1)?; let name=s(r,2)?; let extra=s(r,6)?;
        if recipe_categories.contains(category_id.as_str()) && !extra.trim().is_empty() {
            let raw:Value=serde_json::from_str(&extra)?;
            if let Some(ingredients)=raw.get("ingredients") {
                let links=linked_ingredient_ids_typed(ingredients).map_err(|error|invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportRecipeDiagnostic, format!("Рецепт «{name}» (объект #{object_id}): {error}"), vec![("name", crate::error::DiagnosticArg::Literal(name.to_string())), ("object_id", crate::error::DiagnosticArg::Literal(object_id.to_string())), ("error", error.as_arg())])))?;
                if !links.is_empty() {recipe_links.push((object_id.clone(),name.clone(),links));}
            }
        }
        Ok(json!({"id":object_id,"category_id":category_id,"name":name,"short_description":s(r,3)?,"description":s(r,4)?,"image_asset_id":asset(&s(r,5)?,&mut assets),"extra_json":portable_extra(&extra,&mut assets)?,"sort_order":n(r,7)?}))
    })?;
    let boards=query(db,"SELECT id,title FROM boards ORDER BY id",[],|r|{
        let b=n(r,0)?;let board_title=s(r,1)?;let display_board=diagnostic_title(&board_title);
        let cards=query(db,"SELECT id,card_type,title,content,x,y,width,height,color,linked_object_type,linked_object_id,extra_json FROM board_cards WHERE board_id=?1 ORDER BY id",[b],|c|{
            let raw=s(c,11)?;
            let portable=portable_extra(&raw,&mut assets)?;
            let card_id=id(c,0)?;let card_title=s(c,2)?;
            let linked=ref_id(c,10).map_err(|_|invalid({ let __diagnostic_p0 = &(diagnostic_title(&card_title)); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportBoardInvalidWorldId, format!("Доска #{b}, карточка #{card_id}: некорректный ID объекта мира (linked_object_id). «{display_board}» / «{}». Проверьте связь.", __diagnostic_p0), vec![("b", crate::error::DiagnosticArg::Literal(b.to_string())), ("card_id", crate::error::DiagnosticArg::Literal(card_id.to_string())), ("display_board", display_board.as_arg()), ("p0", __diagnostic_p0.as_arg())]) }))?;
            let mut item=json!({"id":card_id,"card_type":s(c,1)?,"title":card_title,"content":s(c,3)?,"x":f(c,4)?,"y":f(c,5)?,"width":f(c,6)?,"height":f(c,7)?,"color":s(c,8)?,"linked_object_type":s(c,9)?,"linked_object_id":linked,"extra_json":portable});
            let value:Value=serde_json::from_str(&portable)?;
            if let Some(fields)=value.get(crate::board_fields::KEY){
                // Validate new authoritative structured data. Leave old raw
                // extra unchanged in its established portable string shape.
                crate::board_fields::BoardFields::read(&raw).map_err(|e|invalid({ let __diagnostic_p0 = &(item["id"]); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreCardDiagnostic, format!("Карточка {}: {e}", __diagnostic_p0), vec![("p0", crate::error::DiagnosticArg::Literal(__diagnostic_p0.to_string())), ("e", e.0.as_arg())]) }))?;
                item["board_fields"]=fields.clone();
            }
            if value.get(crate::board_adaptive::KEY).is_some(){
                let fields=crate::board_adaptive::AdaptiveFields::read(&raw).map_err(|e|invalid({ let __diagnostic_p0 = &(item["id"].as_str().unwrap_or("")); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreAdaptiveExportInvalid, format!("Доска #{b}, карточка #{}: {e}", __diagnostic_p0), vec![("b", crate::error::DiagnosticArg::Literal(b.to_string())), ("p0", crate::error::DiagnosticArg::Literal(__diagnostic_p0.to_string())), ("e", crate::error::DiagnosticArg::Adaptive(e.code()))]) }))?;
                item["adaptive_fields"]=fields.portable_value();
            }
            Ok(item)
        })?;
        let connections=query(db,"SELECT id,source_card_id,target_card_id,connection_type,label,source_anchor,target_anchor FROM board_connections WHERE board_id=?1 ORDER BY id",[b],|c|
            Ok(json!({"id":id(c,0)?,"source_card_id":id(c,1)?,"target_card_id":id(c,2)?,"connection_type":s(c,3)?,"label":s(c,4)?,"source_anchor":s(c,5)?,"target_anchor":s(c,6)?})))?;
        let card_ids:HashSet<_>=cards.iter().filter_map(|v|v["id"].as_str()).collect();
        for e in &connections {
            let source=e["source_card_id"].as_str().unwrap_or("");
            let target=e["target_card_id"].as_str().unwrap_or("");
            let (source_exists,target_exists)=(card_ids.contains(source),card_ids.contains(target));
            if source_exists&&target_exists{continue;}
            let missing=missing_endpoint_message(source_exists,target_exists);
            let edge_id=e["id"].as_str().unwrap_or("");
            let label=diagnostic_title(e["label"].as_str().unwrap_or(""));
            let existing=cards.iter().find(|c|c["id"].as_str().is_some_and(|i|i==source||i==target)).map(json_title).unwrap_or_else(||"".into());
            return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportBoardEdgeMissingCard, format!("Доска #{b}, связь #{edge_id}: отсутствует карточка ({missing}); #{source} → #{target}. «{display_board}» / «{label}» / «{existing}». Проверьте связь."), vec![("b", crate::error::DiagnosticArg::Literal(b.to_string())), ("edge_id", crate::error::DiagnosticArg::Literal(edge_id.to_string())), ("missing", missing.as_arg()), ("source", crate::error::DiagnosticArg::Literal(source.to_string())), ("target", crate::error::DiagnosticArg::Literal(target.to_string())), ("display_board", display_board.as_arg()), ("label", label.as_arg()), ("existing", existing.as_arg())])));
        }
        let variables=query(db,"SELECT id,name,value_type,initial_value,description FROM story_variables WHERE board_id=?1 ORDER BY id",[b],|v|
            Ok(json!({"id":id(v,0)?,"name":s(v,1)?,"value_type":s(v,2)?,"initial_value":s(v,3)?,"description":s(v,4)?})))?;
        Ok(json!({"id":b.to_string(),"title":board_title,"cards":cards,"connections":connections,"variables":variables}))
    })?;
    let board_ids:HashSet<_>=boards.iter().filter_map(|v|v["id"].as_str()).collect();
    if pages.iter().any(|p|p["board_id"].as_str().is_some_and(|i|!board_ids.contains(i))) {return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CorePageMissingBoard, "Страница ссылается на отсутствующую доску", vec![])));}
    let page_by_id:HashMap<_,_>=pages.iter().filter_map(|v|Some((v["id"].as_str()?,v))).collect();
    let category_ids:HashSet<_>=categories.iter().filter_map(|v|v["id"].as_str()).collect();
    let world_ids:HashSet<_>=world_objects.iter().filter_map(|v|v["id"].as_str()).collect();
    // Validate the folder graph without recursion: a long chain should take
    // linear time, not one full walk from each descendant.
    for p in &pages {
        if let Some(parent)=p["parent_id"].as_str() {
            let source=p["id"].as_str().unwrap_or("");
            match page_by_id.get(parent) {
                None=>return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportPageMissingFolder, format!("Страница #{source} ссылается на отсутствующую папку #{parent}"), vec![("source", crate::error::DiagnosticArg::Literal(source.to_string())), ("parent", crate::error::DiagnosticArg::Literal(parent.to_string()))]))),
                Some(row) if row["kind"]!="folder"=>return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportPageParentNotFolder, format!("Страница #{source}: родитель #{parent} не является папкой"), vec![("source", crate::error::DiagnosticArg::Literal(source.to_string())), ("parent", crate::error::DiagnosticArg::Literal(parent.to_string()))]))),
                _=>{}
            }
        }
    }
    let mut finished=HashSet::new();
    for p in &pages {
        let Some(mut current)=p["id"].as_str() else {continue;};
        let mut path=HashSet::new();
        loop {
            if finished.contains(current) { break; }
            if !path.insert(current) { return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportFolderCycle, format!("Цикл вложенности папок: папка #{current} ссылается сама на себя через родителей"), vec![("current", crate::error::DiagnosticArg::Literal(current.to_string()))]))); }
            let Some(parent)=page_by_id[current]["parent_id"].as_str() else {break;};
            current=parent;
        }
        finished.extend(path);
    }
    for (page_id,title,links) in manuscript_links {
        for link in links {
            match link {
                LinkTarget::Page(id) if !page_by_id.get(id.to_string().as_str()).is_some_and(|row|row["kind"]=="page")=>{
                    return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportPageMissingTextPage, format!("Страница «{title}» (#{page_id}): ссылка на отсутствующую или не текстовую страницу #{id}"), vec![("title", crate::error::DiagnosticArg::Literal(title.to_string())), ("page_id", crate::error::DiagnosticArg::Literal(page_id.to_string())), ("id", crate::error::DiagnosticArg::Literal(id.to_string()))])));
                }
                LinkTarget::World(id) if !world_ids.contains(id.to_string().as_str())=>{
                    return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportPageMissingWorldObject, format!("Страница «{title}» (#{page_id}): ссылка на отсутствующий объект мира #{id}"), vec![("title", crate::error::DiagnosticArg::Literal(title.to_string())), ("page_id", crate::error::DiagnosticArg::Literal(page_id.to_string())), ("id", crate::error::DiagnosticArg::Literal(id.to_string()))])));
                }
                _=>{}
            }
        }
    }
    for (object_id,name,links) in recipe_links {
        for resource_id in links {
            if !world_ids.contains(resource_id.to_string().as_str()) {
                return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportRecipeResourceMissing, format!("Рецепт «{name}» (объект #{object_id}): ресурс #{resource_id} не найден в этом проекте"), vec![("name", crate::error::DiagnosticArg::Literal(name.to_string())), ("object_id", crate::error::DiagnosticArg::Literal(object_id.to_string())), ("resource_id", crate::error::DiagnosticArg::Literal(resource_id.to_string()))])));
            }
        }
    }
    if world_objects.iter().any(|o|!category_ids.contains(o["category_id"].as_str().unwrap_or(""))) {
        return Err(invalid(crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreObjectMissingCategory, "Объект ссылается на отсутствующую категорию", vec![])));
    }
    for board in &boards {
        for card in board["cards"].as_array().into_iter().flatten(){
            if let Some(target)=card["linked_object_id"].as_str().filter(|i|!world_ids.contains(i)){
                let board_id=board["id"].as_str().unwrap_or("");let card_id=card["id"].as_str().unwrap_or("");
                return Err(invalid({ let __diagnostic_p0 = &(json_title(board)); let __diagnostic_p1 = &(json_title(card)); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportBoardMissingWorldObject, format!("Доска #{board_id}, карточка #{card_id}: отсутствует объект мира #{target}. «{}» / «{}». Проверьте связь.", __diagnostic_p0, __diagnostic_p1), vec![("board_id", crate::error::DiagnosticArg::Literal(board_id.to_string())), ("card_id", crate::error::DiagnosticArg::Literal(card_id.to_string())), ("target", crate::error::DiagnosticArg::Literal(target.to_string())), ("p0", __diagnostic_p0.as_arg()), ("p1", __diagnostic_p1.as_arg())]) }));
            }
            for field in card["adaptive_fields"]["slots"].as_array().into_iter().flatten(){
                if let Some(target)=field["value"]["world_object_id"].as_str().filter(|i|!world_ids.contains(i)){
                    let board_id=board["id"].as_str().unwrap_or("");let card_id=card["id"].as_str().unwrap_or("");
                    let slot_id=field["slot_id"].as_str().unwrap_or("");
                    return Err(invalid({ let __diagnostic_p0 = &(json_title(board)); let __diagnostic_p1 = &(json_title(card)); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreAdaptiveExportMissingWorld, format!("Доска #{board_id}, карточка #{card_id}, пользовательское поле #{slot_id}: отсутствует объект мира #{target}. «{}» / «{}». Проверьте связь.", __diagnostic_p0, __diagnostic_p1), vec![("board_id", crate::error::DiagnosticArg::Literal(board_id.to_string())), ("card_id", crate::error::DiagnosticArg::Literal(card_id.to_string())), ("slot_id", crate::error::DiagnosticArg::Literal(slot_id.to_string())), ("target", crate::error::DiagnosticArg::Literal(target.to_string())), ("p0", __diagnostic_p0.as_arg()), ("p1", __diagnostic_p1.as_arg())]) }));
                }
            }
        }
    }
    for map in &maps {
        for route in map["routes"].as_array().into_iter().flatten() {
            if let Some(target)=route["world_object_id"].as_str().filter(|i|!world_ids.contains(i)) {
                let map_id=map["id"].as_str().unwrap_or(""); let route_id=diagnostic_id(route["id"].as_str().unwrap_or(""));
                return Err(invalid({ let __diagnostic_p0 = &(json_map_title(map)); let __diagnostic_p1 = &(json_title(route)); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportRouteMissingWorld, format!("Карта #{map_id}, маршрут «{route_id}»: отсутствует объект мира #{target}. «{}» / «{}». Проверьте связь.", __diagnostic_p0, __diagnostic_p1), vec![("map_id", crate::error::DiagnosticArg::Literal(map_id.to_string())), ("route_id", route_id.as_arg()), ("target", crate::error::DiagnosticArg::Literal(target.to_string())), ("p0", __diagnostic_p0.as_arg()), ("p1", __diagnostic_p1.as_arg())]) }));
            }
        }
    }
    for map in &maps {
        for marker in map["markers"].as_array().into_iter().flatten(){
            if let Some(target)=marker["world_object_id"].as_str().filter(|i|!world_ids.contains(i)){
                let map_id=map["id"].as_str().unwrap_or("");let marker_id=diagnostic_id(marker["id"].as_str().unwrap_or(""));
                return Err(invalid({ let __diagnostic_p0 = &(json_map_title(map)); let __diagnostic_p1 = &(json_title(marker)); crate::error::ValidationMessage::localized(crate::error::DiagnosticCode::CoreExportMarkerMissingWorld, format!("Карта #{map_id}, метка «{marker_id}»: отсутствует объект мира #{target}. «{}» / «{}». Проверьте связь.", __diagnostic_p0, __diagnostic_p1), vec![("map_id", crate::error::DiagnosticArg::Literal(map_id.to_string())), ("marker_id", marker_id.as_arg()), ("target", crate::error::DiagnosticArg::Literal(target.to_string())), ("p0", __diagnostic_p0.as_arg()), ("p1", __diagnostic_p1.as_arg())]) }));
            }
        }
    }
    tx.commit()?;
    Ok(json!({"format":"worldwriter-game","schema_version":1,"pages":pages,"categories":categories,"world_objects":world_objects,"boards":boards,"maps":maps,"assets":assets.into_iter().map(|id|json!({"id":id,"kind":"image"})).collect::<Vec<_>>()}))
}
