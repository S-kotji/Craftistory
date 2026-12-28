extends RefCounted
## WorldWriter game data reader. No script execution, asset resolution or writes.

const MAX_BYTES := 64 * 1024 * 1024
const COLLECTIONS := ["pages", "categories", "world_objects", "boards", "maps", "assets"]

static func load_file(path: String) -> Dictionary:
	var file := FileAccess.open(path, FileAccess.READ)
	if file == null:
		return _fail("Cannot open input: " + error_string(FileAccess.get_open_error()))
	if file.get_length() > MAX_BYTES:
		return _fail("Input exceeds 64 MiB")
	var raw := file.get_as_text()
	file.close()
	return parse_text(raw)

static func parse_text(raw: String) -> Dictionary:
	if raw.to_utf8_buffer().size() > MAX_BYTES:
		return _fail("Input exceeds 64 MiB")
	var parser := JSON.new()
	if parser.parse(raw) != OK:
		return _fail("JSON line %d: %s" % [parser.get_error_line(), parser.get_error_message()])
	var data: Variant = parser.data
	if not data is Dictionary:
		return _fail("Expected JSON object")
	if data.get("format") != "worldwriter-game" or data.get("schema_version") != 1:
		return _fail("Unsupported WorldWriter format/version")
	var error := _validate(data)
	if not error.is_empty():
		return _fail(error)
	return {"ok": true, "data": data, "error": ""}

static func _fail(message: String) -> Dictionary:
	return {"ok": false, "data": {}, "error": message}

static func _index(scope: Dictionary, key: String, where: String) -> Dictionary:
	var list: Variant = scope.get(key)
	if not list is Array:
		return _fail(where + "." + key + ": expected array")
	var index := {}
	for entry in list:
		if not entry is Dictionary:
			return _fail(where + "." + key + ": expected object")
		var id: Variant = entry.get("id")
		if not id is String or id.is_empty() or index.has(id):
			return _fail(where + "." + key + ": missing or duplicate string id")
		index[id] = entry
	return {"ok": true, "data": index, "error": ""}

static func _ref(record: Dictionary, key: String, index: Dictionary, nullable := false) -> bool:
	if not record.has(key):
		return false
	var id: Variant = record[key]
	return (nullable and id == null) or (id is String and index.has(id))

static func _validate(data: Dictionary) -> String:
	var idx := {}
	for name in COLLECTIONS:
		var result := _index(data, name, "root")
		if not result.ok:
			return result.error
		idx[name] = result.data

	for page in data.pages:
		if not _ref(page, "parent_id", idx.pages, true) or not _ref(page, "board_id", idx.boards, true) or not _ref(page, "map_id", idx.maps, true):
			return "Page " + page.id + ": invalid reference"
	for obj in data.world_objects:
		if not _ref(obj, "category_id", idx.categories) or not _ref(obj, "image_asset_id", idx.assets, true):
			return "World object " + obj.id + ": invalid reference"
	for board in data.boards:
		var local_idx := {}
		for key in ["cards", "connections", "variables"]:
			var result := _index(board, key, "board " + board.id)
			if not result.ok:
				return result.error
			local_idx[key] = result.data
		for edge in board.connections:
			if not _ref(edge, "source_card_id", local_idx.cards) or not _ref(edge, "target_card_id", local_idx.cards):
				return "Board " + board.id + ", connection " + edge.id + ": invalid card reference"
		for card in board.cards:
			if not _ref(card, "linked_object_id", idx.world_objects, true):
				return "Board " + board.id + ", card " + card.id + ": invalid world object reference"
	for world_map in data.maps:
		if not _ref(world_map, "page_id", idx.pages, world_map.id == "legacy") or not _ref(world_map, "background_asset_id", idx.assets, true):
			return "Map " + world_map.id + ": invalid reference"
		var markers := _index(world_map, "markers", "map " + world_map.id)
		var routes := _index(world_map, "routes", "map " + world_map.id)
		if not markers.ok:
			return markers.error
		if not routes.ok:
			return routes.error
		for marker in world_map.markers:
			if not _ref(marker, "image_asset_id", idx.assets, true):
				return "Map " + world_map.id + ", marker " + marker.id + ": invalid image reference"
			if marker.has("world_object_id") and not _ref(marker, "world_object_id", idx.world_objects):
				return "Map " + world_map.id + ", marker " + marker.id + ": invalid world object reference"
		for route in world_map.routes:
			if not _ref(route, "source_id", markers.data) or not _ref(route, "target_id", markers.data) or not _ref(route, "world_object_id", idx.world_objects, true):
				return "Map " + world_map.id + ", route " + route.id + ": invalid reference"
	return ""
