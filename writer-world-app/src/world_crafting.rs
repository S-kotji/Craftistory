//! Recipe calculator uses the existing JSON ingredients field; no schema
//! migration, no inventory mutation, no recursive production-chain assumptions.
use super::*;
use crate::i18n_catalog::{UiKey,t,f,localized_text,current_locale};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use writer_world_core::recipe::{amount, amount_typed, parse_typed, Resource};
#[derive(Clone,Debug,PartialEq,Eq)]
struct Calculation{batches:u64,produced:u64,extra:u64,ingredients:Vec<(String,u64)>}

pub(super) fn split_categories(categories:&[Category])->[Vec<&Category>;2]{
    let (production,world):(Vec<_>,Vec<_>)=categories.iter().partition(|c|production_category(&c.name));
    [world,production]
}
pub(super) fn production_category(name:&str)->bool{
    let name=name.trim().to_lowercase();
    ["предмет","ресурс","материал","крафт","рецепт","item","resource","material","craft","recipe"].iter().any(|needle|name.contains(needle))
}
fn calculate(raw:&str,wanted:&str,yield_count:&str,mut resolve:impl FnMut(i64)->Option<String>)->Result<Calculation,String>{
    let render_error=|e|crate::i18n_core_error::validation_arg(&e).render(current_locale());
    let wanted=amount_typed(wanted).map_err(render_error)?;let per=amount_typed(yield_count).map_err(render_error)?;
    let v:Value=serde_json::from_str(raw).map_err(|_|t(UiKey::WorldTreeCraftExtraInvalidJson))?;
    let ingredients=parse_typed(v.get("ingredients").ok_or(t(UiKey::WorldTreeCraftAddIngredientsHint))?).map_err(render_error)?;
    let batches=(wanted-1)/per+1;
    let produced=batches.checked_mul(per).ok_or(t(UiKey::WorldTreeCraftUnitsTooMany))?;
    let mut totals:BTreeMap<Resource,u64>=BTreeMap::new();
    for i in ingredients{
        let total=totals.entry(i.resource).or_default();
        *total=total.checked_add(i.quantity).ok_or(t(UiKey::WorldTreeCraftResourceQuantityTooLarge))?;
    }
    let mut rows=Vec::new();
    let mut counts=BTreeMap::<String,usize>::new();
    for (resource,qty) in totals{
        let name=match &resource{Resource::Linked(id)=>resolve(*id).ok_or_else(||f(UiKey::WorldTreeResourceNotInProject,&[("p0",&id.to_string())]))?,Resource::Named(name)=>name.clone()};
        *counts.entry(name.clone()).or_default()+=1;
        rows.push((resource,name,qty.checked_mul(batches).ok_or(t(UiKey::WorldTreeCraftResourceQuantityTooLarge))?));
    }
    // A linked ID and a legacy free-form name are separate ingredients even
    // when their display names coincide. Keep the compact label for unique
    // names, disambiguate duplicates, and reserve every original display name
    // so a user-supplied name cannot collide with a generated label.
    let mut used:BTreeSet<String>=counts.keys().cloned().collect();
    let ingredients=rows.into_iter().map(|(resource,name,quantity)|{
        if counts[&name]==1{return (name,quantity);}
        let base=match resource{
            Resource::Linked(id)=>f(UiKey::WorldTreeResourceDisambiguationObject,&[("name",name.as_str()),("id",&id.to_string())]),
            Resource::Named(_)=>f(UiKey::WorldTreeResourceDisambiguationName,&[("name",name.as_str())]),
        };
        let mut label=base.clone();
        let mut n=2;
        while !used.insert(label.clone()){
            label=format!("{base} ({n})");n+=1;
        }
        (label,quantity)
    }).collect();
    Ok(Calculation{batches,produced,extra:produced-wanted,ingredients})
}

#[derive(Clone,Debug,PartialEq,Eq)]
struct CacheKey {
    epoch:u64,
    id:i64,
    locale:crate::i18n::Locale,
    raw:String,
    wanted:String,
    per_batch:String,
    version:PageRowsVersion,
}

#[derive(Default)]
pub(super) struct State{
    pub wanted:String,
    pub per_batch:String,
    cache:RefCell<Option<(CacheKey,Result<Calculation,String>)>>,
}
impl State {
    pub(super) fn new()->Self{Self{wanted:"1".into(),per_batch:"1".into(),cache:RefCell::new(None)}}
}

fn calculation(app:&App,epoch:u64,id:i64,raw:String)->Result<Calculation,String>{
    let state=&app.world_crafting;
    // data_version detects other connections; total_changes detects writes on
    // this connection. The project epoch also prevents reuse after reopening.
    let version=||app.project.as_ref().and_then(|p|PageRowsVersion::read(&p.db));
    let before=version();
    let key=before.as_ref().map(|version|CacheKey{
        epoch,id,locale:current_locale(),raw:raw.clone(),wanted:state.wanted.clone(),per_batch:state.per_batch.clone(),version:version.clone(),
    });
    if let Some(key)=&key{
        if let Some((cached,result))=state.cache.borrow().as_ref(){
            if cached==key{return result.clone();}
        }
    }
    let result=calculate(&raw,&state.wanted,&state.per_batch,|id|app.project.as_ref()?.db.get_world_object(id).ok().flatten().map(|o|o.name));
    let after=version();
    if before!=after {
        // Never bless a result assembled across two concurrent revisions.
        // Leave the cache empty for the next render.
        *state.cache.borrow_mut()=None;
        return Err(t(UiKey::WorldTreeCraftResourcesChanged).into());
    }
    // Failed version read must not persist a stale result.
    *state.cache.borrow_mut()=key.map(|key|(key,result.clone()));
    result
}
/// The structured ingredient editor may contain incomplete JSON between
/// keystrokes. Keep its draft separate from the last valid recipe JSON and
/// prevent a stale calculation/save until the same field is repaired.
pub(super) fn structured_ingredients_pending(app:&App)->bool{
    let Some(shown)=app.object_typed_values.get("ingredients")else{return false;};
    if shown.trim().is_empty(){return false;}
    let raw=app.object_extra_json.text();
    let Ok(value)=serde_json::from_str::<Value>(&raw)else{return false;};
    match value.get("ingredients"){
        Some(Value::Array(_))=>!serde_json::from_str::<Value>(shown.trim()).ok().is_some_and(|v|v.is_array()),
        Some(Value::Object(_))=>!serde_json::from_str::<Value>(shown.trim()).ok().is_some_and(|v|v.is_object()),
        _=>false,
    }
}
pub(super) fn can_keep_structured_ingredient_draft(raw:&str,key:&str,value:&str)->bool{
    key=="ingredients" && !value.trim().is_empty()
        && serde_json::from_str::<Value>(raw).ok().is_some_and(|v|matches!(v.get("ingredients"),Some(Value::Array(_)|Value::Object(_))))
}
pub(super) const INGREDIENTS_DRAFT_NOTICE:&str="Закончите редактирование поля «Ингредиенты»: нужен корректный JSON прежнего типа.";
pub(super) fn body(app:&App)->Element<'_,Message>{
    let epoch=app.image_project_epoch;let id=app.selected_object.unwrap_or_default();
    let raw=app.object_extra_json.text();
    let wanted=&app.world_crafting.wanted;let per=&app.world_crafting.per_batch;
    let incomplete=structured_ingredients_pending(app);
    let result=if incomplete{Err(INGREDIENTS_DRAFT_NOTICE.into())}else{calculation(app,epoch,id,raw)};
    let mut form=iced::widget::column![
        localized_text(t(UiKey::WorldTreeMaterialsForRequiredUnits)).size(FONT_UI).color(pal_text()),
        row![
            iced::widget::column![localized_text(t(UiKey::WorldTreeCraftUnitsNeeded)).size(FONT_SMALL).color(pal_muted()),world_form::keyboard_field(text_input("1",wanted).on_input(move|value|Message::CraftWanted{epoch,id,value}).style(input_style).padding([6.,8.]).width(Length::Fill).into(),world_form::EditTarget::CraftWanted)].spacing(4).width(Length::Fill),
            iced::widget::column![localized_text(t(UiKey::WorldTreeCraftOutputPerBatch)).size(FONT_SMALL).color(pal_muted()),world_form::keyboard_field(text_input("1",per).on_input(move|value|Message::CraftBatch{epoch,id,value}).style(input_style).padding([6.,8.]).width(Length::Fill).into(),world_form::EditTarget::CraftBatch)].spacing(4).width(Length::Fill),
        ].spacing(10),
    ].spacing(8);
    // The recipe can be perfectly valid while a temporary quantity is
    // empty or mistyped. Identify the actual input(s) to correct, rather
    // than steering the user toward editing their saved ingredients.
    let wanted_invalid=amount(wanted).is_err();
    let batch_invalid=amount(per).is_err();
    if incomplete {
        form=form.push(localized_text(t(UiKey::WorldTreeCraftIngredientsJsonRequired)).size(FONT_SMALL).color(pal_muted()).wrapping(iced::widget::text::Wrapping::WordOrGlyph));
    }else if wanted_invalid || batch_invalid {
        if wanted_invalid {form=form.push(localized_text(t(UiKey::WorldTreeCraftRequiredPositiveInteger)).size(FONT_SMALL).color(pal_muted()).wrapping(iced::widget::text::Wrapping::WordOrGlyph));}
        if batch_invalid {form=form.push(localized_text(t(UiKey::WorldTreeCraftOutputPositiveInteger)).size(FONT_SMALL).color(pal_muted()).wrapping(iced::widget::text::Wrapping::WordOrGlyph));}
    }else{match result {
        Ok(calc)=>{
            form=form.push(localized_text(f(UiKey::WorldTreeCraftCalculationSummary,&[("p0",&calc.batches.to_string()),("p1",&calc.produced.to_string()),("p2",&calc.extra.to_string())])).size(FONT_UI).wrapping(iced::widget::text::Wrapping::WordOrGlyph));
            for (name,qty) in calc.ingredients{
                form=form.push(row![localized_text(name).size(FONT_UI).wrapping(iced::widget::text::Wrapping::WordOrGlyph).width(Length::Fill),text(qty.to_string()).size(FONT_UI).color(pal_text())].spacing(8));
            }
        },
        Err(message)=>form=form.push(localized_text(message).size(FONT_SMALL).color(pal_muted()).wrapping(iced::widget::text::Wrapping::WordOrGlyph))
            .push(localized_text(t(UiKey::WorldTreeRecipeIngredientsExample)).size(FONT_SMALL).color(pal_muted()).wrapping(iced::widget::text::Wrapping::WordOrGlyph)),
    }}
    form.push(localized_text(t(UiKey::WorldTreeCraftCalculationReadOnly)).size(FONT_SMALL).color(pal_muted())).into()
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn exact_batches_duplicates_rounding_and_no_schema_change(){
        let raw=r#"{"ingredients":[{"resource_id":"9007199254740993","quantity":3},{"resource_id":9007199254740993,"amount":2},{"name":"Дерево","count":4}],"unknown":{"keep":true}}"#;
        let c=calculate(raw,"7","3",|id|(id==9007199254740993).then(||"Руда".into())).unwrap();
        assert_eq!((c.batches,c.produced,c.extra),(3,9,2));assert_eq!(c.ingredients,vec![("Руда".into(),15),("Дерево".into(),12)]);
        assert!(raw.contains("unknown"));
    }
    #[test]
    fn compatible_text_and_json_and_clear_errors(){
        let c=calculate(r#"{"ingredients":"Дерево: 3\n2 × Камень;Дерево × 1"}"#,"2","1",|_|None).unwrap();
        assert_eq!(c.ingredients,vec![("Дерево".into(),8),("Камень".into(),4)]);
        assert_eq!(calculate(r#"{"ingredients":{"Дерево":2}}"#,"4","2",|_|None).unwrap().ingredients,vec![("Дерево".into(),4)]);
        for raw in [r#"{"ingredients":"Дерево"}"#,r#"{"ingredients":{"Дерево":0}}"#,r#"{"ingredients":[{"resource_id":7,"quantity":1}]}"#,r#"{"ingredients":{"Дерево":1.5}}"#,"{invalid"]{
            assert!(calculate(raw,"1","1",|_|None).is_err());
        }
        assert!(calculate(r#"{"ingredients":{"Дерево":3}}"#,"18446744073709551615","1",|_|None).is_err());
        assert!(calculate(r#"{"ingredients":{"Дерево":3}}"#,"0","1",|_|None).is_err());
        assert!(production_category("Крафты")&&production_category("Ресурсы")&&!production_category("Локации"));
    }
    #[test]
    fn stable_category_groups_keep_all_ids_including_custom() {
        let categories=vec![(1,"Персонажи"),(2,"Крафты"),(3,"Свой раздел"),(4,"Предметы"),(5,"Ресурсы"),(6,"Организации")]
            .into_iter().map(|(id,name)|Category{id,name:name.into(),..Default::default()}).collect::<Vec<_>>();
        let grouped=split_categories(&categories);
        assert_eq!(grouped[0].iter().map(|c|c.id).collect::<Vec<_>>(),vec![1,3,6]);
        assert_eq!(grouped[1].iter().map(|c|c.id).collect::<Vec<_>>(),vec![2,4,5]);
        assert_eq!(grouped.iter().map(Vec::len).sum::<usize>(),categories.len());
    }
    #[test]
    fn actual_recipe_project_calculator_resolves_linked_items_without_writing() {
        let temp=tempfile::tempdir().unwrap();let path=temp.path().join("recipe.nw");
        let db=ProjectDatabase::open(&path).unwrap();db.create_page("Глава",PageKind::Page,None).unwrap();
        let cats=db.list_categories().unwrap();
        let items=cats.iter().find(|c|c.name=="Предметы").unwrap().id;
        let crafts=cats.iter().find(|c|c.name=="Крафты").unwrap().id;
        let wood=db.create_world_object(items,"Дерево").unwrap();let recipe=db.create_world_object(crafts,"Доски").unwrap();
        let raw=json!({"ingredients":[{"resource_id":wood,"quantity":3},{"name":"Гвозди","quantity":2}],"result_name":"Доски","custom":{"keep":true}}).to_string();
        db.update_world_object(recipe,&WorldObjectPatch{extra_json:Some(raw.clone()),..Default::default()}).unwrap();
        let before=db.get_world_object(recipe).unwrap().unwrap();
        crate::settings::with_test_file(temp.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let send=|app:&mut App,m|{let _=app.update(m);};
            send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());send(&mut app,Message::CategorySelect(crafts));send(&mut app,Message::ObjectSelect(recipe));
            let epoch=app.image_project_epoch;
            send(&mut app,Message::CraftWanted{epoch,id:recipe,value:"7".into()});
            send(&mut app,Message::CraftBatch{epoch,id:recipe,value:"3".into()});
            let count=app.project.as_ref().unwrap().db.connection().total_changes();
            let form=body(&app);
            assert!(app.world_crafting.cache.borrow().as_ref().unwrap().1.as_ref().is_ok());
            let c=app.world_crafting.cache.borrow().as_ref().unwrap().1.as_ref().unwrap().clone();
            assert_eq!((c.batches,c.produced,c.extra),(3,9,2));assert_eq!(c.ingredients,vec![("Дерево".into(),9),("Гвозди".into(),6)]);
            assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
            drop(form);
            assert!(app.object_dirty_since.is_none());
            assert_eq!(db.get_world_object(recipe).unwrap().unwrap(),before);
        });
    }

    #[test]
    fn same_display_names_keep_link_identity_and_freeform_totals_separate(){
        let raw=r#"{"ingredients":[{"resource_id":7,"quantity":2},{"resource_id":"7","amount":3},{"resource_id":9,"quantity":4},{"name":"Руда","quantity":6},{"name":"Руда · объект #7","quantity":1},{"name":"Руда · по названию","quantity":2}]}"#;
        let c=calculate(raw,"2","1",|id|matches!(id,7|9).then(||"Руда".into())).unwrap();
        assert_eq!(c.ingredients,vec![
            ("Руда · объект #7 (2)".into(),10),
            ("Руда · объект #9".into(),8),
            ("Руда · по названию (2)".into(),12),
            ("Руда · объект #7".into(),2),
            ("Руда · по названию".into(),4),
        ]);
        assert_eq!(c.ingredients.iter().map(|(name,_)|name).collect::<BTreeSet<_>>().len(),5);
    }

    #[test]
    fn actual_recipe_cache_observes_external_and_local_resource_changes(){
        let temp=tempfile::tempdir().unwrap();
        let path=temp.path().join("recipe-cache.nw");
        let external=ProjectDatabase::open(&path).unwrap();
        external.create_page("Глава",PageKind::Page,None).unwrap();
        let cats=external.list_categories().unwrap();
        let items=cats.iter().find(|c|c.name=="Предметы").unwrap().id;
        let crafts=cats.iter().find(|c|c.name=="Крафты").unwrap().id;
        let ore=external.create_world_object(items,"Руда").unwrap();
        let other=external.create_world_object(items,"Руда").unwrap();
        let recipe=external.create_world_object(crafts,"Слитки").unwrap();
        let raw=json!({"ingredients":[{"resource_id":ore,"quantity":3},{"resource_id":other,"quantity":2},{"name":"Руда","quantity":1}]}).to_string();
        external.update_world_object(recipe,&WorldObjectPatch{extra_json:Some(raw),..Default::default()}).unwrap();
        let before=external.get_world_object(recipe).unwrap().unwrap();
        crate::settings::with_test_file(temp.path().join("settings.json"),||{
            let(mut app,_)=App::new();let win=app.main_window_opening.unwrap();let send=|app:&mut App,m|{let _=app.update(m);};
            send(&mut app,Message::MainWindowOpened(win));app.open_path(path.clone());send(&mut app,Message::CategorySelect(crafts));send(&mut app,Message::ObjectSelect(recipe));
            let epoch=app.image_project_epoch;
            send(&mut app,Message::CraftWanted{epoch,id:recipe,value:"2".into()});
            let count=app.project.as_ref().unwrap().db.connection().total_changes();
            let render=|app:&App|{
                drop(body(app));
                app.world_crafting.cache.borrow().as_ref().unwrap().1.clone()
            };
            let first=render(&app).unwrap();
            assert_eq!(first.ingredients,vec![(format!("Руда · объект #{ore}"),6),(format!("Руда · объект #{other}"),4),("Руда · по названию".into(),2)]);
            let first_key=app.world_crafting.cache.borrow().as_ref().unwrap().0.clone();
            assert_eq!(render(&app).unwrap(),first);
            assert_eq!(app.world_crafting.cache.borrow().as_ref().unwrap().0,first_key);
            external.update_world_object(ore,&WorldObjectPatch{name:Some("Железо".into()),..Default::default()}).unwrap();
            assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
            // Neither recipe contents nor quantity inputs changed: repaint
            // must still notice the external resource rename.
            assert_eq!(render(&app).unwrap().ingredients,vec![("Железо".into(),6),(format!("Руда · объект #{other}"),4),("Руда · по названию".into(),2)]);
            let external_key=app.world_crafting.cache.borrow().as_ref().unwrap().0.clone();
            assert_ne!(external_key.version.data_version,first_key.version.data_version);
            assert_eq!(external_key.version.total_changes,first_key.version.total_changes);
            let local=&app.project.as_ref().unwrap().db;
            local.update_world_object(other,&WorldObjectPatch{name:Some("Медь".into()),..Default::default()}).unwrap();
            let new_count=local.connection().total_changes();
            assert_eq!(render(&app).unwrap().ingredients,vec![("Железо".into(),6),("Медь".into(),4),("Руда".into(),2)]);
            assert_eq!(local.connection().total_changes(),new_count);
            assert_eq!(app.world_crafting.cache.borrow().as_ref().unwrap().0.version.data_version,external_key.version.data_version);
            assert_ne!(app.world_crafting.cache.borrow().as_ref().unwrap().0.version.total_changes,external_key.version.total_changes);
            external.delete_world_object(ore).unwrap();
            assert_eq!(render(&app).unwrap_err(),format!("Ресурс #{ore} не найден в этом проекте"));
            assert_eq!(local.connection().total_changes(),new_count);
            assert!(app.object_dirty_since.is_none());
            assert_eq!(external.get_world_object(recipe).unwrap().unwrap(),before);
        });
    }

}
