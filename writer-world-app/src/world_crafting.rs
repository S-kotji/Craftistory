//! Recipe calculator uses the existing JSON ingredients field; no schema
//! migration, no inventory mutation, no recursive production-chain assumptions.
use super::*;
use std::cell::RefCell;
use std::collections::BTreeMap;

const MAX_INGREDIENTS:usize=200;
#[derive(Clone,Debug,PartialEq,Eq,PartialOrd,Ord)]
enum Resource { Linked(i64), Named(String) }
#[derive(Clone,Debug,PartialEq,Eq)]
struct Ingredient{resource:Resource,quantity:u64}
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
fn amount(raw:&str)->Result<u64,String>{
    raw.trim().parse::<u64>().ok().filter(|n|*n>0).ok_or_else(||"Количество должно быть положительным целым числом".into())
}
fn quantity(value:&Value)->Result<u64,String>{
    match value{
        Value::Number(n)=>n.as_u64().filter(|n|*n>0).ok_or_else(||"Количество должно быть положительным целым числом".into()),
        Value::String(s)=>amount(s),
        _=>Err("Количество должно быть положительным целым числом".into()),
    }
}
fn named(name:&str)->Result<Resource,String>{
    let name=name.trim();
    if name.is_empty()||name.chars().count()>256{return Err("Укажите название ингредиента (до 256 символов)".into());}
    Ok(Resource::Named(name.to_owned()))
}
fn linked(value:&Value)->Result<Resource,String>{
    let id=match value{Value::String(s)=>s.parse::<i64>().ok(),Value::Number(n)=>n.as_i64(),_=>None};
    id.filter(|n|*n>0).map(Resource::Linked).ok_or_else(||"Некорректный ID ресурса".into())
}
fn record(value:&Value)->Result<Ingredient,String>{
    let o=value.as_object().ok_or("Каждый ингредиент должен содержать название/ID и количество")?;
    let count=o.get("quantity").or_else(||o.get("amount")).or_else(||o.get("count")).ok_or("Не указано количество ингредиента")?;
    let resource=if let Some(id)=o.get("resource_id").or_else(||o.get("object_id")){linked(id)?}
    else{named(o.get("name").or_else(||o.get("resource_name")).and_then(Value::as_str).ok_or("Не указано название ресурса")?)?};
    Ok(Ingredient{resource,quantity:quantity(count)?})
}
fn line(raw:&str)->Result<Ingredient,String>{
    let raw=raw.trim();
    let (left,right)=raw.rsplit_once(':').or_else(||raw.rsplit_once('×')).ok_or_else(||format!("Укажите количество: «{}: 2»",raw.chars().take(80).collect::<String>()))?;
    if let Ok(q)=amount(right){Ok(Ingredient{resource:named(left)?,quantity:q})}
    else if raw.contains('×'){Ok(Ingredient{resource:named(right)?,quantity:amount(left)?})}
    else{Err(format!("Некорректное количество для «{}»",left.trim()))}
}
fn parse(value:&Value)->Result<Vec<Ingredient>,String>{
    let mut result=Vec::new();
    match value{
        Value::String(raw)=>{
            if raw.trim().is_empty(){return Err("Добавьте ингредиенты с количеством на одно изготовление".into());}
            if raw.trim_start().starts_with(['[','{']){
                let parsed:Value=serde_json::from_str(raw).map_err(|_|"Не удалось прочитать список ингредиентов")?;
                if !parsed.is_array()&&!parsed.is_object(){return Err("Ожидается список ингредиентов".into());}
                return parse(&parsed);
            }
            for text in raw.split(['\n',';']).filter(|s|!s.trim().is_empty()){
                if result.len()>=MAX_INGREDIENTS{return Err("Слишком много ингредиентов (до 200)".into());}
                result.push(line(text)?);
            }
        },
        Value::Array(values)=>{
            if values.len()>MAX_INGREDIENTS{return Err("Слишком много ингредиентов (до 200)".into());}
            for v in values{result.push(if let Some(s)=v.as_str(){line(s)?}else{record(v)?});}
        },
        Value::Object(map)=>{
            if map.len()>MAX_INGREDIENTS{return Err("Слишком много ингредиентов (до 200)".into());}
            for (name,value) in map{result.push(Ingredient{resource:named(name)?,quantity:quantity(value)?});}
        },
        _=>return Err("Добавьте список ингредиентов с количеством".into()),
    }
    if result.is_empty(){return Err("Добавьте ингредиенты с количеством на одно изготовление".into());}
    Ok(result)
}
fn calculate(raw:&str,wanted:&str,yield_count:&str,mut resolve:impl FnMut(i64)->Option<String>)->Result<Calculation,String>{
    let wanted=amount(wanted)?;let per=amount(yield_count)?;
    let v:Value=serde_json::from_str(raw).map_err(|_|"Исправьте дополнительные данные рецепта: некорректный JSON")?;
    let ingredients=parse(v.get("ingredients").ok_or("Добавьте ингредиенты с количеством на одно изготовление")?)?;
    let batches=(wanted-1)/per+1;
    let produced=batches.checked_mul(per).ok_or("Слишком большое количество изделий")?;
    let mut totals:BTreeMap<Resource,u64>=BTreeMap::new();
    for i in ingredients{
        let total=totals.entry(i.resource).or_default();
        *total=total.checked_add(i.quantity).ok_or("Слишком большое количество ресурса")?;
    }
    let mut result=Vec::new();
    for (resource,qty) in totals{
        let name=match resource{Resource::Linked(id)=>resolve(id).ok_or_else(||format!("Ресурс #{} не найден в этом проекте",id))?,Resource::Named(name)=>name};
        result.push((name,qty.checked_mul(batches).ok_or("Слишком большое количество ресурса")?));
    }
    Ok(Calculation{batches,produced,extra:produced-wanted,ingredients:result})
}
#[derive(Default)]
pub(super) struct State{
    pub wanted:String,
    pub per_batch:String,
    cache:RefCell<Option<(u64,i64,String,String,String,Result<Calculation,String>)>>,
}
impl State {
    pub(super) fn new()->Self{Self{wanted:"1".into(),per_batch:"1".into(),cache:RefCell::new(None)}}
}
pub(super) fn body(app:&App)->Element<'_,Message>{
    let epoch=app.image_project_epoch;let id=app.selected_object.unwrap_or_default();
    let raw=app.object_extra_json.text();
    let wanted=&app.world_crafting.wanted;let per=&app.world_crafting.per_batch;
    let stale=app.world_crafting.cache.borrow().as_ref().is_none_or(|(e,i,r,w,p,_)|*e!=epoch||*i!=id||r!=&raw||w!=wanted||p!=per);
    if stale {
        let result=calculate(&raw,wanted,per,|id|app.project.as_ref()?.db.get_world_object(id).ok().flatten().map(|o|o.name));
        *app.world_crafting.cache.borrow_mut()=Some((epoch,id,raw,wanted.clone(),per.clone(),result));
    }
    let result=app.world_crafting.cache.borrow().as_ref().unwrap().5.clone();
    let mut form=iced::widget::column![
        text("Материалы на нужное число изделий").size(FONT_UI).color(pal_text()),
        row![
            iced::widget::column![text("Нужно изделий").size(FONT_SMALL).color(pal_muted()),text_input("1",wanted).on_input(move|value|Message::CraftWanted{epoch,id,value}).style(input_style).padding([6.,8.]).width(Length::Fill)].spacing(4).width(Length::Fill),
            iced::widget::column![text("Выход за изготовление").size(FONT_SMALL).color(pal_muted()),text_input("1",per).on_input(move|value|Message::CraftBatch{epoch,id,value}).style(input_style).padding([6.,8.]).width(Length::Fill)].spacing(4).width(Length::Fill),
        ].spacing(10),
    ].spacing(8);
    match result {
        Ok(calc)=>{
            form=form.push(text(format!("Изготовлений: {} · Получится: {} · Остаток: {}",calc.batches,calc.produced,calc.extra)).size(FONT_UI).wrapping(iced::widget::text::Wrapping::WordOrGlyph));
            for (name,qty) in calc.ingredients{
                form=form.push(row![text(name).size(FONT_UI).wrapping(iced::widget::text::Wrapping::WordOrGlyph).width(Length::Fill),text(qty.to_string()).size(FONT_UI).color(pal_text())].spacing(8));
            }
        },
        Err(message)=>form=form.push(text(message).size(FONT_SMALL).color(pal_muted()).wrapping(iced::widget::text::Wrapping::WordOrGlyph))
            .push(text("В поле «Ингредиенты»: Дерево: 3 (каждый ресурс с новой строки). Количество — на одно изготовление.").size(FONT_SMALL).color(pal_muted()).wrapping(iced::widget::text::Wrapping::WordOrGlyph)),
    }
    form.push(text("Расчёт справочный, рецепт и запасы не изменяются.").size(FONT_SMALL).color(pal_muted())).into()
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
            assert!(app.world_crafting.cache.borrow().as_ref().unwrap().5.as_ref().is_ok());
            let c=app.world_crafting.cache.borrow().as_ref().unwrap().5.as_ref().unwrap().clone();
            assert_eq!((c.batches,c.produced,c.extra),(3,9,2));assert_eq!(c.ingredients,vec![("Дерево".into(),9),("Гвозди".into(),6)]);
            assert_eq!(app.project.as_ref().unwrap().db.connection().total_changes(),count);
            drop(form);
            assert!(app.object_dirty_since.is_none());
            assert_eq!(db.get_world_object(recipe).unwrap().unwrap(),before);
        });
    }

}
