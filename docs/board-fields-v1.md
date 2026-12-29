# Typed board fields (compatible extension, 0.82 redesign)

The project stays SQLite schema 2; no migration is needed. The existing card
type, title, content, position, dimensions, linked object fields and legacy
condition/action keys remain unchanged. The additional versioned JSON object
lives at `extra_json.ww_board_fields_v1`. Legacy cards are accepted without
this key; malformed/unknown typed data is not overwritten.

* `dialogue_left`, `dialogue_right`, `scene_participants`: arrays of
  `{id, object}` where id is local to the containing card, not a World ID.
* `dialogue_lines`: ordered `{speaker_id,text}`, linked to local participant IDs.
  Duplicate text lines are retained. The story rehearsal displays the lines
  in authored order with participant names.
* `scene_image`, `condition_context`, `transition_from`, `transition_to`,
  `hub_context`, `portrait`, `location_image`: optional copied objects.
* Each copied object stores kind/name/short_description/description/image_path
  (project-relative, no additional binary copy), and extra (JSON or original
  literal malformed string). These are not live links and do not depend on
  the original World object surviving. They do not execute actions or alter
  condition logic. The old linked-card mode for empty board drops is separate.
* `page_text`: imported plain UTF-8 text with optional BOM removed once.
  A new document card also stores its plain text in legacy content for old readers.

MCP `read_board_card` adds a complete `board_fields` object when it fits the
requested chunk, independently of unchanged legacy fields. For larger typed
data `board_fields_status: read_extra_json_chunks` means reassemble the
unchanged `extra_json` pages by offset; unsupported typed data is not guessed.
MCP remains read-only. The game export keeps schema_version=1 and additionally
emits optional `board_fields` as a parsed object; existing extra_json remains
a string. Portable IDs use strings, and image_path becomes image_asset_id.
No files or URLs are dereferenced by export; snapshots' asset files are not
bundled. Old adapters can ignore the optional object and use their prior fields.

Limits: 128 participants per dialogue/scene, 4096 lines per dialogue, 256 KiB
individual text fields/document, 1 MiB maximum encoded extra JSON. Stale
card/source or incompatible field drops fail without a write. Filled singular
slots require explicit replacement, exact same snapshots are no-ops.
