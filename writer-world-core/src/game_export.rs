//! Portable narrative data, never a project backup or executable asset bundle.
use crate::{document::{Block, Document, Inline}, map_model::{MapData, workspace_readable,marker_world_object_id}, Error, ProjectDatabase, Result};
use rusqlite::{Connection, OptionalExtension, Row};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::collections::{BTreeSet, HashMap, HashSet};
use crate::recipe::{recipe_category, linked_ingredient_ids};

type Assets = BTreeSet<String>;
fn asset(raw: &str, assets: &mut Assets) -> Option<String> {
    if raw.trim().is_empty() { return None; }
    // Opaque ID only. No path resolution, file reads, or network access.
    let id = format!("{:x}", Sha1::digest(raw.as_bytes()));
    assets.insert(id.clone());
    Some(id)
}
fn invalid(reason: impl Into<String>) -> Error { Error::Validation(reason.into()) }
// Only user-visible names and stable IDs belong in diagnostics. In
// particular never include arbitrary malformed JSON values or asset paths.
fn diagnostic_label(value:&str,limit:usize)->String{
    let value=value.trim();
    if value.is_empty(){return "Без названия".into();}
    let mut label:String=value.chars().take(limit).map(|c|if c.is_control(){' '}else{c}).collect();
    if value.chars().nth(limit).is_some(){label.push('…');}
    label
}
fn diagnostic_title(value:&str)->String{diagnostic_label(value,24)}
fn diagnostic_id(value:&str)->String{
    if value.is_empty(){"без ID".into()}else{diagnostic_label(value,64)}
}
fn json_title(value:&Value)->String{diagnostic_title(value["title"].as_str().unwrap_or(""))}
fn id(row: &Row<'_>, index: usize) -> rusqlite::Result<String> { Ok(row.get::<_, i64>(index)?.to_string()) }
fn ref_id(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<String>> {
    Ok(row.get::<_, Option<i64>>(index)?.map(|v| v.to_string()))
}
fn s(row: &Row<'_>, index: usize) -> rusqlite::Result<String> { row.get(index) }
fn n(row: &Row<'_>, index: usize) -> rusqlite::Result<i64> { row.get(index) }
fn f(row: &Row<'_>, index: usize) -> Result<f64> {
    let v: f64 = row.get(index)?;
    if v.is_finite() { Ok(v) } else { Err(invalid("Некорректная геометрия карточки")) }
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
    let map_title=diagnostic_title(title);
    let raw: Option<Value> = raw.map(|s|serde_json::from_str(&s)
        .map_err(|_|invalid(format!("Карта #{map_id} «{map_title}»: некорректный JSON. Проверьте карту.")))).transpose()?;
    // The existing readability guard also rejects malformed marker world
    // IDs. Surface that specific location without accepting any older or
    // other invalid workspace shape that was previously rejected.
    if !workspace_readable(raw.as_ref()) {
        if let Some(marker)=raw.as_ref().and_then(|v|v.get("markers")).and_then(Value::as_array)
            .into_iter().flatten().find(|m|m.get("world_object_id").is_some_and(|v|!v.is_null()&&marker_world_object_id(v).is_none())){
            let marker_id=diagnostic_id(marker["id"].as_str().unwrap_or(""));
            let marker_title=json_title(marker);
            return Err(invalid(format!("Карта #{map_id}, метка «{marker_id}»: некорректный ID объекта мира (world_object_id). «{map_title}» / «{marker_title}». Проверьте связь.")));
        }
        return Err(invalid(format!("Карта #{map_id} «{map_title}»: неподдерживаемые данные. Проверьте карту.")));
    }
    let mut seen = HashSet::new();
    for marker in raw.as_ref().and_then(|v|v.get("markers")).and_then(Value::as_array).into_iter().flatten() {
        let i=marker.get("id").and_then(Value::as_str).filter(|s|!s.is_empty()).ok_or_else(||invalid(format!("Карта #{map_id} «{map_title}»: метка без ID. Проверьте карту.")))?;
        if !seen.insert(i) { return Err(invalid(format!("Карта #{map_id} «{map_title}»: дублирующийся ID метки «{}». Проверьте карту.",diagnostic_id(i)))); }
        if marker.get("world_object_id").is_some_and(|v|!v.is_null()&&marker_world_object_id(v).is_none()){
            return Err(invalid(format!("Карта #{map_id}, метка «{}»: некорректный ID объекта мира (world_object_id). «{map_title}» / «{}». Проверьте связь.",diagnostic_id(i),json_title(marker))));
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
            .ok_or_else(||invalid(format!("Карта #{map_id} «{map_title}»: маршрут «{}» без ID. Проверьте карту.",json_title(c))))?;
        if !route_ids.insert(i) { return Err(invalid(format!("Карта #{map_id} «{map_title}»: дублирующийся ID маршрута «{}». Проверьте карту.",diagnostic_id(i)))); }
        let source=c.get("source_id").and_then(Value::as_str).unwrap_or("");
        let target=c.get("target_id").and_then(Value::as_str).unwrap_or("");
        match (seen.contains(source),seen.contains(target)){
            (true,true)=>{},
            (a,b)=>{
                let missing=match(a,b){(false,true)=>"источник",(true,false)=>"цель",_=>"оба конца"};
                let route_id=diagnostic_id(i);let route_title=json_title(c);
                return Err(invalid(format!("Карта #{map_id}, маршрут «{route_id}»: отсутствует метка ({missing}); #{} → #{}. «{map_title}» / «{route_title}». Проверьте связь.",diagnostic_id(source),diagnostic_id(target))));
            }
        }
        let world = match c.get("world_object_id") {
            None | Some(Value::Null) => None,
            Some(v) => Some(marker_world_object_id(v).ok_or_else(||{
                let route_id=diagnostic_id(i);let route_title=json_title(c);
                invalid(format!("Карта #{map_id}, маршрут «{route_id}»: некорректный ID объекта мира (world_object_id). «{map_title}» / «{route_title}». Проверьте связь."))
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
            let b=b.parse::<i64>().map_err(|_|invalid("Некорректная ссылка на доску"))?;
            board=Some(b.to_string()); "board"
        } else if let Some(suffix)=content.strip_prefix("ww:map:") {
            let key=format!("map_workspace{suffix}");
            if !map_keys.insert(key.clone()){return Err(invalid("Две страницы ссылаются на одну карту"));}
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
                let links=linked_ingredient_ids(ingredients).map_err(|error|invalid(format!("Рецепт «{name}» (объект #{object_id}): {error}")))?;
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
            let linked=ref_id(c,10).map_err(|_|invalid(format!("Доска #{b}, карточка #{card_id}: некорректный ID объекта мира (linked_object_id). «{display_board}» / «{}». Проверьте связь.",diagnostic_title(&card_title))))?;
            let mut item=json!({"id":card_id,"card_type":s(c,1)?,"title":card_title,"content":s(c,3)?,"x":f(c,4)?,"y":f(c,5)?,"width":f(c,6)?,"height":f(c,7)?,"color":s(c,8)?,"linked_object_type":s(c,9)?,"linked_object_id":linked,"extra_json":portable});
            let value:Value=serde_json::from_str(&portable)?;
            if let Some(fields)=value.get(crate::board_fields::KEY){
                // Validate new authoritative structured data. Leave old raw
                // extra unchanged in its established portable string shape.
                crate::board_fields::BoardFields::read(&raw).map_err(|e|invalid(format!("Карточка {}: {e}",item["id"])))?;
                item["board_fields"]=fields.clone();
            }
            Ok(item)
        })?;
        let connections=query(db,"SELECT id,source_card_id,target_card_id,connection_type,label,source_anchor,target_anchor FROM board_connections WHERE board_id=?1 ORDER BY id",[b],|c|
            Ok(json!({"id":id(c,0)?,"source_card_id":id(c,1)?,"target_card_id":id(c,2)?,"connection_type":s(c,3)?,"label":s(c,4)?,"source_anchor":s(c,5)?,"target_anchor":s(c,6)?})))?;
        let card_ids:HashSet<_>=cards.iter().filter_map(|v|v["id"].as_str()).collect();
        for e in &connections {
            let source=e["source_card_id"].as_str().unwrap_or("");
            let target=e["target_card_id"].as_str().unwrap_or("");
            let missing=match (card_ids.contains(source),card_ids.contains(target)){
                (true,true)=>continue,(false,true)=>"источник",(true,false)=>"цель",_=>"оба конца",
            };
            let edge_id=e["id"].as_str().unwrap_or("");
            let label=diagnostic_title(e["label"].as_str().unwrap_or(""));
            let existing=cards.iter().find(|c|c["id"].as_str().is_some_and(|i|i==source||i==target)).map(json_title).unwrap_or_default();
            return Err(invalid(format!("Доска #{b}, связь #{edge_id}: отсутствует карточка ({missing}); #{source} → #{target}. «{display_board}» / «{label}» / «{existing}». Проверьте связь.")));
        }
        let variables=query(db,"SELECT id,name,value_type,initial_value,description FROM story_variables WHERE board_id=?1 ORDER BY id",[b],|v|
            Ok(json!({"id":id(v,0)?,"name":s(v,1)?,"value_type":s(v,2)?,"initial_value":s(v,3)?,"description":s(v,4)?})))?;
        Ok(json!({"id":b.to_string(),"title":board_title,"cards":cards,"connections":connections,"variables":variables}))
    })?;
    let board_ids:HashSet<_>=boards.iter().filter_map(|v|v["id"].as_str()).collect();
    if pages.iter().any(|p|p["board_id"].as_str().is_some_and(|i|!board_ids.contains(i))) {return Err(invalid("Страница ссылается на отсутствующую доску"));}
    let page_by_id:HashMap<_,_>=pages.iter().filter_map(|v|Some((v["id"].as_str()?,v))).collect();
    let category_ids:HashSet<_>=categories.iter().filter_map(|v|v["id"].as_str()).collect();
    let world_ids:HashSet<_>=world_objects.iter().filter_map(|v|v["id"].as_str()).collect();
    // Validate the folder graph without recursion: a long chain should take
    // linear time, not one full walk from each descendant.
    for p in &pages {
        if let Some(parent)=p["parent_id"].as_str() {
            let source=p["id"].as_str().unwrap_or("");
            match page_by_id.get(parent) {
                None=>return Err(invalid(format!("Страница #{source} ссылается на отсутствующую папку #{parent}"))),
                Some(row) if row["kind"]!="folder"=>return Err(invalid(format!("Страница #{source}: родитель #{parent} не является папкой"))),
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
            if !path.insert(current) { return Err(invalid(format!("Цикл вложенности папок: папка #{current} ссылается сама на себя через родителей"))); }
            let Some(parent)=page_by_id[current]["parent_id"].as_str() else {break;};
            current=parent;
        }
        finished.extend(path);
    }
    for (page_id,title,links) in manuscript_links {
        for link in links {
            match link {
                LinkTarget::Page(id) if !page_by_id.get(id.to_string().as_str()).is_some_and(|row|row["kind"]=="page")=>{
                    return Err(invalid(format!("Страница «{title}» (#{page_id}): ссылка на отсутствующую или не текстовую страницу #{id}")));
                }
                LinkTarget::World(id) if !world_ids.contains(id.to_string().as_str())=>{
                    return Err(invalid(format!("Страница «{title}» (#{page_id}): ссылка на отсутствующий объект мира #{id}")));
                }
                _=>{}
            }
        }
    }
    for (object_id,name,links) in recipe_links {
        for resource_id in links {
            if !world_ids.contains(resource_id.to_string().as_str()) {
                return Err(invalid(format!("Рецепт «{name}» (объект #{object_id}): ресурс #{resource_id} не найден в этом проекте")));
            }
        }
    }
    if world_objects.iter().any(|o|!category_ids.contains(o["category_id"].as_str().unwrap_or(""))) {
        return Err(invalid("Объект ссылается на отсутствующую категорию"));
    }
    for board in &boards {
        for card in board["cards"].as_array().into_iter().flatten(){
            if let Some(target)=card["linked_object_id"].as_str().filter(|i|!world_ids.contains(i)){
                let board_id=board["id"].as_str().unwrap_or("");let card_id=card["id"].as_str().unwrap_or("");
                return Err(invalid(format!("Доска #{board_id}, карточка #{card_id}: отсутствует объект мира #{target}. «{}» / «{}». Проверьте связь.",json_title(board),json_title(card))));
            }
        }
    }
    for map in &maps {
        for route in map["routes"].as_array().into_iter().flatten() {
            if let Some(target)=route["world_object_id"].as_str().filter(|i|!world_ids.contains(i)) {
                let map_id=map["id"].as_str().unwrap_or(""); let route_id=diagnostic_id(route["id"].as_str().unwrap_or(""));
                return Err(invalid(format!("Карта #{map_id}, маршрут «{route_id}»: отсутствует объект мира #{target}. «{}» / «{}». Проверьте связь.",json_title(map),json_title(route))));
            }
        }
    }
    for map in &maps {
        for marker in map["markers"].as_array().into_iter().flatten(){
            if let Some(target)=marker["world_object_id"].as_str().filter(|i|!world_ids.contains(i)){
                let map_id=map["id"].as_str().unwrap_or("");let marker_id=diagnostic_id(marker["id"].as_str().unwrap_or(""));
                return Err(invalid(format!("Карта #{map_id}, метка «{marker_id}»: отсутствует объект мира #{target}. «{}» / «{}». Проверьте связь.",json_title(map),json_title(marker))));
            }
        }
    }
    tx.commit()?;
    Ok(json!({"format":"worldwriter-game","schema_version":1,"pages":pages,"categories":categories,"world_objects":world_objects,"boards":boards,"maps":maps,"assets":assets.into_iter().map(|id|json!({"id":id,"kind":"image"})).collect::<Vec<_>>()}))
}
