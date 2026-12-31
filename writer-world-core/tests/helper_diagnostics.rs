use serde_json::json;
use writer_world_core::{board_fields::BoardFields,recipe,error::{DiagnosticArg,DiagnosticCode}};
#[test]
fn recipe_typed_and_legacy_parser_are_identical_and_nested_link_errors_preserve_ids(){
    for input in [json!(""),json!("作者 {p0}"),json!("Соль: 0"),json!([{"resource_id":"9007199254741103","quantity":0}]),json!({"Яблоко":2})]{
        let plain=recipe::parse(&input);
        let typed=recipe::parse_typed(&input);
        assert_eq!(plain,typed.clone().map_err(String::from));
        if let Err(e)=typed{assert!(e.presentation().is_some());}
    }
    let raw=json!([{"resource_id":"9007199254741103","quantity":0}]);
    let e=recipe::linked_ingredient_ids_typed(&raw).unwrap_err();
    assert_eq!(recipe::linked_ingredient_ids(&raw).unwrap_err(),e.to_string());
    let p=e.presentation().unwrap();
    assert_eq!(p.code,DiagnosticCode::CoreIngredientDiagnostic);
    assert_eq!(p.args[0],("p0",DiagnosticArg::Literal("1".into())));
    let DiagnosticArg::Catalog(inner)=&p.args[1].1 else {panic!("missing nested quantity diagnostic")};
    assert_eq!(inner.code,DiagnosticCode::CoreIngredientQuantityPositiveInteger);
    assert_eq!(recipe::linked_ingredient_ids_typed(&json!([{"resource_id":"9007199254741103","quantity":1}])).unwrap(),vec![9007199254741103]);
}
#[test]
fn corrupt_board_fields_exact_legacy_message_and_typed_code(){
    let e=BoardFields::read("{ bad JSON").unwrap_err();
    assert_eq!(e.to_string(),"Неизвестный формат данных карточки. Исходные данные сохранены.");
    assert_eq!(e.0.presentation().unwrap().code,DiagnosticCode::CoreUnknownCardDataFormat);
    let e=writer_world_core::board_fields::decode_page_text(&[255]).unwrap_err();
    assert_eq!(e.to_string(),"Текстовый файл должен быть в UTF-8");
    assert_eq!(e.0.presentation().unwrap().code,DiagnosticCode::CoreTextFileMustBeUtf8);
}
#[test]
fn nested_game_export_and_delete_diagnostic_preserve_authored_recipe_name_and_original_rows(){
    use writer_world_core::{ProjectDatabase,Error,models::WorldObjectPatch};
    let temp=tempfile::tempdir().unwrap();
    let db=ProjectDatabase::open(temp.path().join("nested.storyproj")).unwrap();
    let recipes=db.create_category("Крафт QA").unwrap();
    let resources=db.create_category("Resources QA").unwrap();
    let target=db.create_world_object(resources,"Автор {target}").unwrap();
    let name="作者 {error} «{}»";
    let recipe=db.create_world_object(recipes,name).unwrap();
    let raw=json!({"ingredients":[{"resource_id":target.to_string(),"quantity":0}]}).to_string();
    db.update_world_object(recipe,&WorldObjectPatch{extra_json:Some(raw),..Default::default()}).unwrap();
    let before=(db.get_world_object(recipe).unwrap(),db.get_world_object(target).unwrap());
    for (e,code,arg_name) in [
        (writer_world_core::game_export::snapshot(&db).unwrap_err(),DiagnosticCode::CoreExportRecipeDiagnostic,"error"),
        (db.delete_world_confirmed(&db.world_delete_scope(target,false).unwrap().unwrap()).unwrap_err(),DiagnosticCode::CoreDependenciesRecipeInvalid,"e")
    ]{
        assert!(e.to_string().contains(name));
        let Error::Validation(msg)=e else{panic!("expected validation error")};
        let p=msg.presentation().unwrap();
        assert_eq!(p.code,code);
        assert!(p.args.contains(&("name",DiagnosticArg::Literal(name.into()))));
        let (_,arg)=p.args.iter().find(|(k,_)|*k==arg_name).unwrap();
        let DiagnosticArg::Catalog(inner)=arg else{panic!("nested recipe problem")};
        assert_eq!(inner.code,DiagnosticCode::CoreIngredientDiagnostic);
        let DiagnosticArg::Catalog(quantity)=&inner.args[1].1 else{panic!("nested quantity problem")};
        assert_eq!(quantity.code,DiagnosticCode::CoreIngredientQuantityPositiveInteger);
    }
    assert_eq!((db.get_world_object(recipe).unwrap(),db.get_world_object(target).unwrap()),before);
}
