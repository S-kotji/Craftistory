extends SceneTree

const Importer = preload("res://WorldWriterImport.gd")
var failures := 0

func check(condition: bool, message: String) -> void:
	if not condition:
		failures += 1
		push_error(message)

func _initialize() -> void:
	var result := Importer.load_file(ProjectSettings.globalize_path("res://../Example/story.json"))
	check(result.ok, result.error)
	if result.ok:
		var data: Dictionary = result.data
		check(data.pages[0].id == "9007199254740993", "string ID precision")
		check(data.world_objects[0].name == "Мира", "UTF-8")
		check(data.boards[0].cards.size() == 4, "four narrative stages")
		check(data.maps[0].routes.size() == 1, "map route")
		var linked: Dictionary = data.duplicate(true)
		linked.maps[0].markers[0].world_object_id = data.world_objects[0].id
		var linked_result := Importer.parse_text(JSON.stringify(linked))
		check(linked_result.ok and linked_result.data.maps[0].markers[0].world_object_id == data.world_objects[0].id, "optional linked marker")
		check(not data.maps[0].markers[1].has("world_object_id"), "legacy unlinked marker")

		for mutation in ["version", "duplicate", "page_ref", "edge_ref", "route_ref", "numeric_id", "missing", "asset_ref", "linked_ref", "marker_ref", "marker_numeric_ref"]:
			var changed: Dictionary = data.duplicate(true)
			match mutation:
				"version": changed.schema_version = 999
				"duplicate": changed.pages.append(changed.pages[0])
				"page_ref": changed.pages[0].parent_id = "missing"
				"edge_ref": changed.boards[0].connections[0].target_card_id = "missing"
				"route_ref": changed.maps[0].routes[0].target_id = "missing"
				"numeric_id": changed.pages[0].id = 42
				"missing": changed.erase("assets")
				"asset_ref": changed.world_objects[0].image_asset_id = "missing"
				"linked_ref": changed.boards[0].cards[0].linked_object_id = "missing"
				"marker_ref": changed.maps[0].markers[0].world_object_id = "missing"
				"marker_numeric_ref": changed.maps[0].markers[0].world_object_id = 42
			check(not Importer.parse_text(JSON.stringify(changed)).ok, "rejected " + mutation)
	check(not Importer.parse_text("{ invalid").ok, "malformed JSON")
	check(not Importer.parse_text("[]").ok, "array root")
	check(not Importer.load_file("res://missing.json").ok, "missing file")
	print("Craftistory Godot smoke: ", failures, " failures")
	quit(0 if failures == 0 else 1)
