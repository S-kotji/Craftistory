#!/usr/bin/env python3
"""Process-level reproducible smoke/negative tests for Craftistory MCP.
Uses the actual legacy-compatible Craftistory schema as synthetic fixture, no real projects."""
import argparse
import hashlib
import json
import os
import pathlib
import sqlite3
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
def cli_config(argv=None):
    parser = argparse.ArgumentParser(description="Process-level Craftistory MCP test against standalone or integrated EXE")
    parser.add_argument("binary", nargs="?", type=pathlib.Path,
                        help="Path to the executable (standalone by default)")
    parser.add_argument("--integrated", action="store_true", help="Test the editor EXE with its explicit --mcp entry point")
    args = parser.parse_args(argv)
    exe = ".exe" if os.name == "nt" else ""
    default = (ROOT / ("craftistory-app/target/release/craftistory-app" if args.integrated else
                       "craftistory-core/target/release/craftistory-mcp")).with_suffix(exe)
    return (args.binary.resolve() if args.binary else default, ("--mcp",) if args.integrated else ())

BIN = (ROOT / "craftistory-core/target/release/craftistory-mcp").with_suffix(".exe" if os.name == "nt" else "")
MCP_PREFIX = ()
SCHEMA = (ROOT / "craftistory-core/src/storage.rs").read_text(encoding="utf-8").split('const SCHEMA: &str = "', 1)[1].split('";', 1)[0]
INIT = {"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"Craftistory integration smoke","version":"1"}}
CHECKS = 0

def check(condition, message):
    global CHECKS
    assert condition, message
    CHECKS += 1

def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

def req(i, method, params=None):
    value={"jsonrpc":"2.0","id":i,"method":method}
    if params is not None: value["params"]=params
    return json.dumps(value,ensure_ascii=False)

def notification(method):
    return json.dumps({"jsonrpc":"2.0","method":method})

def tool(i, name, args=None):
    return req(i,"tools/call",{"name":name,"arguments":args or {}})

def process_args(args, lines, env=None):
    return subprocess.run([str(BIN),*MCP_PREFIX,*args],
        input=("\n".join(lines)+"\n").encode(),stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=20,env=env)

def process(project, lines, extra=()):
    return process_args(["--project",str(project),*extra],lines)

def replies(project, lines):
    p=process(project,lines)
    check(p.returncode==0, f"server exited: {p.stderr!r}")
    check(not p.stderr, "unexpected stderr")
    return [json.loads(line) for line in p.stdout.splitlines()]

def payload(response):
    check(response["result"]["isError"] is False, response)
    return json.loads(response["result"]["content"][0]["text"])

def tool_error(response):
    check(response["result"]["isError"] is True,response)

def fixture(path, compact=False):
    c=sqlite3.connect(path)
    c.execute("PRAGMA foreign_keys=ON")
    c.executescript(SCHEMA)
    c.execute("INSERT INTO project_meta VALUES('schema_version','2')")
    c.execute("INSERT INTO pages(id,node_type,title) VALUES(1,'folder','Мир')")
    text="<p>Привет 🌙 世界 <a href='world:object:1'>Лира</a></p>"*200
    c.execute("INSERT INTO pages(id,parent_id,node_type,title,content) VALUES(2,1,'page','Глава',?)",(text,))
    c.executemany("INSERT INTO pages(id,node_type,title,content) VALUES(?,'page',?,?)",[
      (3,'Доска','ww:space:1'),(4,'Карта','ww:map:'),(5,'Карта 2','ww:map::5'),(6,'Bad map','ww:map::99'),(7,'Unknown future','ww:future:private'),(8,'Bad board','ww:space:99')])
    c.execute("INSERT INTO world_categories(id,name) VALUES(1,'Персонажи')")
    c.execute("INSERT INTO world_categories(id,name,sort_order) VALUES(2,'Организации',1)")
    c.execute("INSERT INTO world_objects(id,category_id,name,short_description,description,image_path,extra_json) VALUES(1,1,'Лира','Рыцарь',?,'do-not-read.png',?)",(text,json.dumps({"organization":"Гильдия"})))
    c.execute("INSERT INTO world_objects(id,category_id,name) VALUES(2,2,'Гильдия')")
    c.execute("INSERT INTO boards(id,title) VALUES(1,'Сюжет')")
    c.execute("INSERT INTO board_cards(id,board_id,card_type,title,content,linked_object_id) VALUES(1,1,'scene','Начало',?,1)",(text,))
    c.execute("INSERT INTO board_cards(id,board_id,card_type,title) VALUES(2,1,'ending','Конец')")
    c.execute("INSERT INTO board_connections(id,board_id,source_card_id,target_card_id,label) VALUES(1,1,1,2,'Выбор')")
    c.execute("INSERT INTO story_variables(id,board_id,name) VALUES(1,1,'quest')")
    data={"background_asset":"do-not-read.png","markers":[{"id":"a","title":"Город","kind":"location","x":1.5,"y":4,"coordinate_anchor":"tip"},{"id":"b","title":"Лес"}],
          "connections":[{"id":"route","source_id":"a","target_id":"b","title":"Дорога","world_object_id":2}],
          "drawings":[{"points":[1,2,3]}]}
    c.execute("INSERT INTO project_meta VALUES('map_workspace',?)",(json.dumps(data,ensure_ascii=False),))
    c.execute("INSERT INTO project_meta VALUES('map_workspace:5',?)",(json.dumps({"markers":[{"id":"other","title":"Другая карта"}]}),))
    c.execute("INSERT INTO project_meta VALUES('unrelated_private','NOT_FOR_MCP')")
    c.commit()
    return c,text

def main():
    global BIN, MCP_PREFIX
    BIN, MCP_PREFIX = cli_config()
    with tempfile.TemporaryDirectory(prefix="ww-mcp-synthetic-") as d:
        path=pathlib.Path(d)/"Мир.cstory"
        c, text=fixture(path); c.close()
        before=sha(path); files_before=sorted(p.name for p in path.parent.iterdir())
        init=req(1,"initialize",INIT)
        ready=notification("notifications/initialized")
        lines=[req(0,"tools/list"),init,req("pre","tools/list"),ready,req("ping","ping"),req(2,"tools/list"),
               tool(3,"list_pages",{"limit":2}),tool(4,"list_pages",{"offset":2,"limit":10}),
               tool(5,"read_page",{"page_id":2,"offset":0,"limit":35}),tool(6,"read_page",{"page_id":2,"offset":35,"limit":35}),
               tool(7,"list_categories"),tool(8,"list_world_objects",{"category_id":1}),
               tool(9,"read_world_object",{"object_id":1,"offset":35,"limit":35}),tool(10,"list_boards"),
               tool(11,"list_board_cards",{"board_id":1}),tool(12,"read_board_card",{"card_id":1,"offset":35,"limit":35}),
               tool(13,"list_board_connections",{"board_id":1}),tool(14,"list_story_variables",{"board_id":1}),
               tool(15,"list_maps"),tool(16,"read_map",{"map_page_id":4,"limit":1}),tool(17,"read_map",{"map_page_id":4,"offset":1,"limit":1}),
               tool(18,"list_map_routes",{"map_page_id":4}),tool(19,"read_map",{"map_page_id":5}),
               tool(20,"read_map",{"map_page_id":6}),tool(21,"read_page",{"page_id":4}),
               tool(22,"read_page",{"page_id":3}),tool(23,"read_page",{"page_id":1}),
               tool(24,"list_pages",{"limit":1000}),tool(25,"list_pages",{"offset":-1}),
               tool(26,"read_page",{"page_id":"2 OR 1=1"}),tool(27,"read_page",{"page_id":2,"path":"../../other.nw"}),
               tool(28,"read_world_object",{"object_id":999}),tool(35,"read_page",{"page_id":7}),tool(36,"read_page",{"page_id":8}),tool(29,"execute_sql",{"query":"DELETE FROM pages"}),
               req(30,"unknown"),"{invalid",json.dumps([{"jsonrpc":"2.0","method":"ping","id":31}]),
               "x"*65537,req(32,"ping"),req(33,"tools/call",{"name":"list_pages","arguments":[]}),
               notification("notifications/cancelled"),req(34,"initialize",INIT)]
        raw=replies(path,lines)
        result={r["id"]:r for r in raw if r["id"] is not None}
        check(result[0]["error"]["code"]==-32002,"operation before initialize")
        check(result[1]["result"]["protocolVersion"]=="2025-11-25","version")
        check(result["pre"]["error"]["code"]==-32002,"operation before initialized")
        check(result["ping"]["result"]=={},"ping")
        specs=result[2]["result"]["tools"]
        check(len(specs)==13 and len({t["name"] for t in specs})==13,"tools inventory")
        check(all(t["inputSchema"]["additionalProperties"] is False and t["annotations"]["readOnlyHint"] for t in specs),"strict schemas")
        p=payload(result[3]);check(len(p["items"])==2 and p["next_offset"]==2,"page pagination")
        q=payload(result[4]);check(any(i["kind"]=="board" and i["board_id"]==1 for i in p["items"]+q["items"]),"board binding")
        check({i["id"] for i in p["items"]+q["items"] if i["kind"]=="unsupported"}=={6,7,8},"reserved/invalid markers not mislabeled as readable")
        a=payload(result[5]);b=payload(result[6])
        check(a["content"]+b["content"]==text[:70] and b["next_offset"]==70 and b["total_chars"]==len(text),"Unicode character chunking")
        check(len(payload(result[7])["items"])==2,"categories")
        check(payload(result[8])["items"][0]["name"]=="Лира","category scoping")
        obj=payload(result[9]);check(obj["description"]==text[35:70] and "image_path" not in obj,"object chunk")
        check(payload(result[10])["items"][0]["card_count"]==2,"boards count")
        check(len(payload(result[11])["items"])==2,"board cards")
        check(payload(result[12])["content"]==text[35:70],"card chunks")
        check(payload(result[13])["items"][0]["target_card_id"]==2,"board edges")
        check(payload(result[14])["items"][0]["name"]=="quest","variables")
        check(len(payload(result[15])["items"])==2,"maps excludes malformed marker")
        m=payload(result[16]);check(m["marker_count"]==2 and m["route_count"]==1 and m["drawing_count"]==1 and m["next_offset"]==1,"map metadata")
        check(payload(result[17])["items"][0]["id"]=="b","map pagination")
        check(payload(result[18])["items"][0]["world_object_id"]==2,"map route")
        check(payload(result[19])["items"][0]["id"]=="other","map isolation")
        for i in [*range(20,29),35,36]:tool_error(result[i])
        check(result[29]["error"]["code"]==-32602,"no arbitrary SQL")
        check(result[30]["error"]["code"]==-32601,"unknown method")
        check([r["error"]["code"] for r in raw if r["id"] is None]==[-32700,-32600,-32600],"malformed, batch, oversized frame")
        check(result[32]["result"]=={},"oversize drains frame")
        check(result[33]["error"]["code"]==-32602,"invalid arguments")
        check(result[34]["error"]["code"]==-32602,"duplicate initialization")
        check("NOT_FOR_MCP" not in json.dumps(raw) and "do-not-read.png" not in json.dumps(raw),"private metadata/asset path not returned")
        check(sha(path)==before and sorted(p.name for p in path.parent.iterdir())==files_before,"file bytes and directory unchanged")
        for version in ("2024-11-05","2025-03-26","2025-06-18","future"):
            r=replies(path,[req(1,"initialize",{**INIT,"protocolVersion":version}),ready,req(2,"tools/list")])
            check(r[0]["result"]["protocolVersion"]==(version if version!="future" else "2025-11-25"),"version negotiation")
            check(len(r[1]["result"]["tools"])==13,"legacy tool list")
        # Continuation must remain usable above the old 10M offset limit.
        large=path.parent/"large.nw";lc,_=fixture(large)
        lc.execute("UPDATE pages SET content=? WHERE id=2",("X"*10_009_000,));lc.commit();lc.close()
        lb=sha(large)
        rr=replies(large,[init,ready,tool(2,"read_page",{"page_id":2,"offset":10_000_000,"limit":8000}),
                          tool(3,"read_page",{"page_id":2,"offset":10_008_000,"limit":8000})])
        part=payload(rr[1]);check(part["next_offset"] is None and part["truncated_at_limit"] and len(part["content"])==8000,"large terminal cursor explicitly truncated")
        check(rr[2]["result"]["isError"],"above-cap cursor rejected")
        check(sha(large)==lb,"large DB unchanged")
        # Exact argument rejection: the embedded executable must exit through its
        # headless route without launching the GUI or touching GUI settings.
        with tempfile.TemporaryDirectory(prefix="ww-mcp-no-gui-") as profile:
            env = dict(os.environ, APPDATA=profile, HOME=profile,
                       XDG_CONFIG_HOME=profile, USERPROFILE=profile)
            for malformed in ([], ["--project"], ["--network", str(path)],
                              ["--project", str(path), "--project", str(path)]):
                rejected = process_args(malformed, [], env)
                check(rejected.returncode == 2 and not rejected.stdout and bool(rejected.stderr),
                      f"malformed command: {malformed!r}")
            valid = process_args(["--project", str(path)], [init, ready, req(2, "tools/list")], env)
            check(valid.returncode == 0 and not valid.stderr and len(valid.stdout.splitlines()) == 2,
                  "explicit MCP invocation returns JSON over inherited stdio")
            check(not list(pathlib.Path(profile).iterdir()), "MCP never initializes GUI settings/profile")
        # No missing file creation, no symlink, no unsupported/old database, no write mode.
        missing=path.parent/"missing.nw"
        check(process(missing,[]).returncode!=0 and not missing.exists(),"missing not created")
        check(process(path,[],["--allow-write"]).returncode!=0,"write rejected")
        link=path.parent/"symlink.nw"
        try:
            link.symlink_to(path)
        except OSError as e:
            if os.name != "nt" or getattr(e, "winerror", None) != 1314:
                raise
            print("SKIP symlink rejection: Windows account lacks symbolic-link privilege")
        else:
            check(process(link,[]).returncode!=0,"symlink rejected")
        bad=path.parent/"bad.nw";bad.write_bytes(b"not sqlite")
        bsha=sha(bad);check(process(bad,[]).returncode!=0 and sha(bad)==bsha,"invalid file unchanged")
        wrong=path.parent/"wrong.nw";w=sqlite3.connect(wrong);w.execute("CREATE TABLE unrelated(a)");w.commit();w.close()
        wsha=sha(wrong);check(process(wrong,[]).returncode!=0 and sha(wrong)==wsha,"unrelated db unchanged")
        c=sqlite3.connect(path);c.execute("UPDATE project_meta SET value='99' WHERE key='schema_version'");c.commit();c.close()
        h=sha(path);check(process(path,[]).returncode!=0 and sha(path)==h,"unsupported schema unchanged")
        # Saved snapshot with producer WAL active: committed state visible, uncommitted hidden.
        wal=path.parent/"active.nw";c,text=fixture(wal);c.execute("PRAGMA journal_mode=WAL")
        c.execute("UPDATE pages SET title='Committed' WHERE id=2");c.commit()
        c.execute("UPDATE pages SET title='Uncommitted' WHERE id=2")
        before_db=sha(wal);before_wal=sha(pathlib.Path(str(wal)+"-wal"))
        r=replies(wal,[init,ready,tool(2,"read_page",{"page_id":2})])
        check(payload(r[1])["title"]=="Committed","WAL saved state only")
        check(sha(wal)==before_db and sha(pathlib.Path(str(wal)+"-wal"))==before_wal,"no main/WAL writes")
        c.rollback();c.close()
        # Verify closed WAL-mode file does not change contents; SQLite may maintain sidecars.
        before=sha(wal)
        r=replies(wal,[init,ready,tool(2,"read_page",{"page_id":2})])
        check(payload(r[1])["title"]=="Committed","closed WAL data")
        check(sha(wal)==before,"closed checkpointed WAL main DB unchanged")
        c=sqlite3.connect(wal);check(c.execute("PRAGMA integrity_check").fetchone()[0]=="ok","integrity check");c.close()
        print(f"PASS: {CHECKS} assertions across 13 tools, protocol, limits, Unicode, isolation and read-only safety")

if __name__=="__main__": main()

