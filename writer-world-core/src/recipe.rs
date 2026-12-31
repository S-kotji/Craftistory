//! Recipe grammar shared by the calculator and export reference validation.
use serde_json::Value;
use crate::error::{ValidationMessage as M,DiagnosticCode as C,DiagnosticArg as A};
type R<T>=Result<T,M>;
fn message(code:C,text:&str)->M{M::localized(code,text,vec![])}

const MAX_INGREDIENTS:usize=200;
#[derive(Clone,Debug,PartialEq,Eq,PartialOrd,Ord)]
pub enum Resource { Linked(i64), Named(String) }
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Ingredient{pub resource:Resource,pub quantity:u64}

pub fn amount(raw:&str)->Result<u64,String>{amount_typed(raw).map_err(String::from)}
pub fn amount_typed(raw:&str)->R<u64>{
    raw.trim().parse::<u64>().ok().filter(|n|*n>0).ok_or_else(||message(C::CoreIngredientQuantityPositiveInteger,"Количество должно быть положительным целым числом"))
}
fn quantity(value:&Value)->R<u64>{
    match value{
        Value::Number(n)=>n.as_u64().filter(|n|*n>0).ok_or_else(||message(C::CoreIngredientQuantityPositiveInteger,"Количество должно быть положительным целым числом")),
        Value::String(s)=>amount_typed(s),
        _=>Err(message(C::CoreIngredientQuantityPositiveInteger,"Количество должно быть положительным целым числом")),
    }
}
fn named(name:&str)->R<Resource>{
    let name=name.trim();
    if name.is_empty()||name.chars().count()>256{return Err(message(C::CoreIngredientNameLimit,"Укажите название ингредиента (до 256 символов)"));}
    Ok(Resource::Named(name.to_owned()))
}
fn linked(value:&Value)->R<Resource>{
    let id=match value{Value::String(s)=>s.parse::<i64>().ok(),Value::Number(n)=>n.as_i64(),_=>None};
    id.filter(|n|*n>0).map(Resource::Linked).ok_or_else(||message(C::CoreInvalidResourceId,"Некорректный ID ресурса"))
}
fn record(value:&Value)->R<Ingredient>{
    let o=value.as_object().ok_or_else(||message(C::CoreRecipeIngredientNameAndQuantity,"Каждый ингредиент должен содержать название/ID и количество"))?;
    let count=o.get("quantity").or_else(||o.get("amount")).or_else(||o.get("count")).ok_or_else(||message(C::CoreIngredientAmountMissing,"Не указано количество ингредиента"))?;
    let resource=if let Some(id)=o.get("resource_id").or_else(||o.get("object_id")){linked(id)?}
    else{named(o.get("name").or_else(||o.get("resource_name")).and_then(Value::as_str).ok_or_else(||message(C::CoreResourceNameMissing,"Не указано название ресурса"))?)?};
    Ok(Ingredient{resource,quantity:quantity(count)?})
}
fn line(raw:&str)->R<Ingredient>{
    let raw=raw.trim();
    let (left,right)=raw.rsplit_once(':').or_else(||raw.rsplit_once('×')).ok_or_else(||{let sample=raw.chars().take(80).collect::<String>();M::localized(C::CoreIngredientQuantityExample,format!("Укажите количество: «{}: 2»",sample),vec![("p0",A::Literal(sample))])})?;
    if let Ok(q)=amount_typed(right){Ok(Ingredient{resource:named(left)?,quantity:q})}
    else if raw.contains('×'){Ok(Ingredient{resource:named(right)?,quantity:amount_typed(left)?})}
    else{Err(M::localized(C::CoreInvalidIngredientAmount,format!("Некорректное количество для «{}»",left.trim()),vec![("p0",A::Literal(left.trim().to_owned()))]))}
}
pub fn parse(value:&Value)->Result<Vec<Ingredient>,String>{parse_typed(value).map_err(String::from)}
pub fn parse_typed(value:&Value)->R<Vec<Ingredient>>{
    let mut result=Vec::new();
    match value{
        Value::String(raw)=>{
            if raw.trim().is_empty(){return Err(message(C::CoreRecipeAddIngredients,"Добавьте ингредиенты с количеством на одно изготовление"));}
            if raw.trim_start().starts_with(['[','{']){
                let parsed:Value=serde_json::from_str(raw).map_err(|_|message(C::CoreIngredientListReadFailed,"Не удалось прочитать список ингредиентов"))?;
                if !parsed.is_array()&&!parsed.is_object(){return Err(message(C::CoreRecipeListExpected,"Ожидается список ингредиентов"));}
                return parse_typed(&parsed);
            }
            for text in raw.split(['\n',';']).filter(|s|!s.trim().is_empty()){
                if result.len()>=MAX_INGREDIENTS{return Err(message(C::CoreTooManyIngredients,"Слишком много ингредиентов (до 200)"));}
                result.push(line(text)?);
            }
        },
        Value::Array(values)=>{
            if values.len()>MAX_INGREDIENTS{return Err(message(C::CoreTooManyIngredients,"Слишком много ингредиентов (до 200)"));}
            for v in values{result.push(if let Some(s)=v.as_str(){line(s)?}else{record(v)?});}
        },
        Value::Object(map)=>{
            if map.len()>MAX_INGREDIENTS{return Err(message(C::CoreTooManyIngredients,"Слишком много ингредиентов (до 200)"));}
            for (name,value) in map{result.push(Ingredient{resource:named(name)?,quantity:quantity(value)?});}
        },
        _=>return Err(message(C::CoreRecipeIngredientListRequired,"Добавьте список ингредиентов с количеством")),
    }
    if result.is_empty(){return Err(message(C::CoreRecipeAddIngredients,"Добавьте ингредиенты с количеством на одно изготовление"));}
    Ok(result)
}

/// Match the typed form category (including its precedence for mixed names).
/// Custom metadata outside an actual recipe form is not interpreted as a recipe.
pub fn recipe_category(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    !["персонаж", "character", "локац", "location", "событ", "event", "предмет", "item", "организац", "фракц", "organization", "faction"]
        .iter().any(|needle| name.contains(needle))
        && ["крафт", "рецепт", "craft"].iter().any(|needle| name.contains(needle))
}

/// Resolve links only in explicitly structured ingredient records. Incomplete
/// free-form or name-only legacy recipes remain exportable: the calculator is
/// stricter about quantities, but a game export must not reinterpret custom text.
/// JSON array strings are a supported typed-form representation too.
pub fn linked_ingredient_ids(value:&Value)->Result<Vec<i64>,String>{linked_ingredient_ids_typed(value).map_err(String::from)}
pub fn linked_ingredient_ids_typed(value:&Value)->R<Vec<i64>>{
    let parsed_string;
    let v = if let Some(raw) = value.as_str().filter(|s| s.trim_start().starts_with('[')) {
        parsed_string = match serde_json::from_str::<Value>(raw) {
            Ok(v) => v,
            Err(_) => return Ok(Vec::new()),
        };
        &parsed_string
    } else { value };
    let Some(records) = v.as_array() else { return Ok(Vec::new()); };
    let mut ids = Vec::new();
    for (index, ingredient) in records.iter().enumerate() {
        if ingredient.get("resource_id").is_none() && ingredient.get("object_id").is_none() { continue; }
        // Same ID precedence, validation, and quantity grammar as the calculator.
        let item = record(ingredient).map_err(|error| M::localized(C::CoreIngredientDiagnostic,format!("Ингредиент #{}: {error}",index+1),vec![("p0",A::Literal((index+1).to_string())),("error",error.as_arg())]))?;
        if let Resource::Linked(id) = item.resource { ids.push(id); }
    }
    Ok(ids)
}
