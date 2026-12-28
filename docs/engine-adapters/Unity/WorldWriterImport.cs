// Requires the official Unity Newtonsoft Json package (com.unity.nuget.newtonsoft-json).
using System;
using System.IO;
using System.Collections.Generic;
using System.Text;
using Newtonsoft.Json;
using Newtonsoft.Json.Linq;

public static class WorldWriterImport {
    const int MaxBytes = 64 * 1024 * 1024;
    static readonly string[] Collections = { "pages", "categories", "world_objects", "boards", "maps", "assets" };

    public static bool TryLoadFile(string path, out JObject data, out string error) {
        data = null; error = "";
        try {
            using (var stream = File.OpenRead(path)) {
                if (stream.Length > MaxBytes) throw new InvalidDataException("Input exceeds 64 MiB");
                using (var reader = new StreamReader(stream, new UTF8Encoding(false, true), true))
                    return TryParse(reader.ReadToEnd(), out data, out error);
            }
        } catch (Exception e) { error = e.Message; return false; }
    }

    public static bool TryParse(string text, out JObject data, out string error) {
        data = null; error = "";
        try {
            if (Encoding.UTF8.GetByteCount(text) > MaxBytes) throw new InvalidDataException("Input exceeds 64 MiB");
            using (var reader = new JsonTextReader(new StringReader(text))) {
                reader.DateParseHandling = DateParseHandling.None;
                reader.MaxDepth = 128;
                var root = JObject.Load(reader, new JsonLoadSettings {
                    DuplicatePropertyNameHandling = DuplicatePropertyNameHandling.Error
                });
                if (reader.Read()) throw new InvalidDataException("Trailing JSON content");
                if (root["format"]?.Type != JTokenType.String || (string)root["format"] != "worldwriter-game" ||
                    root["schema_version"]?.Type != JTokenType.Integer || (long)root["schema_version"] != 1)
                    throw new InvalidDataException("Unsupported WorldWriter format/version");
                Validate(root);
                data = root;
                return true;
            }
        } catch (Exception e) { error = e.Message; return false; }
    }

    static Dictionary<string, JObject> Index(JObject scope, string key) {
        var list = scope[key] as JArray;
        if (list == null) throw new InvalidDataException(key + ": expected array");
        var index = new Dictionary<string, JObject>(StringComparer.Ordinal);
        foreach (var token in list) {
            var item = token as JObject;
            var id = item?["id"];
            if (id?.Type != JTokenType.String || String.IsNullOrEmpty((string)id) || index.ContainsKey((string)id))
                throw new InvalidDataException(key + ": missing or duplicate string ID");
            index.Add((string)id, item);
        }
        return index;
    }

    static void Ref(JObject record, string key, Dictionary<string, JObject> index, bool nullable = false) {
        var id = record[key];
        if (nullable && id?.Type == JTokenType.Null) return;
        if (id?.Type != JTokenType.String || !index.ContainsKey((string)id))
            throw new InvalidDataException((string)record["id"] + ": invalid " + key);
    }

    static void Validate(JObject root) {
        var idx = new Dictionary<string, Dictionary<string, JObject>>();
        foreach (var key in Collections) idx[key] = Index(root, key);
        foreach (var page in idx["pages"].Values) {
            Ref(page, "parent_id", idx["pages"], true);
            Ref(page, "board_id", idx["boards"], true);
            Ref(page, "map_id", idx["maps"], true);
        }
        foreach (var obj in idx["world_objects"].Values) {
            Ref(obj, "category_id", idx["categories"]);
            Ref(obj, "image_asset_id", idx["assets"], true);
        }
        foreach (var board in idx["boards"].Values) {
            var cards = Index(board, "cards");
            var edges = Index(board, "connections");
            Index(board, "variables");
            foreach (var card in cards.Values) Ref(card, "linked_object_id", idx["world_objects"], true);
            foreach (var edge in edges.Values) {
                Ref(edge, "source_card_id", cards);
                Ref(edge, "target_card_id", cards);
            }
        }
        foreach (var map in idx["maps"].Values) {
            Ref(map, "page_id", idx["pages"], (string)map["id"] == "legacy");
            Ref(map, "background_asset_id", idx["assets"], true);
            var markers = Index(map, "markers");
            var routes = Index(map, "routes");
            foreach (var marker in markers.Values) {
                Ref(marker, "image_asset_id", idx["assets"], true);
                if (marker.Property("world_object_id") != null) Ref(marker, "world_object_id", idx["world_objects"]);
            }
            foreach (var route in routes.Values) {
                Ref(route, "source_id", markers);
                Ref(route, "target_id", markers);
                Ref(route, "world_object_id", idx["world_objects"], true);
            }
        }
    }
}
