"""Windows x64 prerelease candidate assembly on a standard GitHub-hosted runner.
Native packaged startup and targeted software-renderer checks; no publication,
manual mouse interaction or source edits.
"""
from pathlib import Path
import hashlib
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import zipfile

ROOT = Path(__file__).resolve().parents[2]
MANIFEST_PATH = ROOT / ".github/ci/source.sha256"
OUT = ROOT / "candidate-output"
VERSION = "v0.83-beta.3"

def sha(p):
    with p.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()

def verify_source():
    expected = {}
    for row in MANIFEST_PATH.read_text(encoding="utf-8").splitlines():
        digest, name = row.split("  ", 1)
        assert re.fullmatch(r"[a-f0-9]{64}", digest) and name not in expected
        expected[name] = digest
    tracked = set(subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT).decode("utf-8").split("\0")) - {""}
    assert tracked == set(expected) | {".github/ci/source.sha256"}, tracked ^ (set(expected) | {".github/ci/source.sha256"})
    for name, digest in expected.items():
        p = ROOT / name
        assert p.is_file() and not p.is_symlink() and sha(p) == digest, name
    return len(expected)

def pe_info(exe):
    data = exe.read_bytes()
    u16 = lambda pos: struct.unpack_from("<H", data, pos)[0]
    u32 = lambda pos: struct.unpack_from("<I", data, pos)[0]
    assert data[:2] == b"MZ"
    pe = u32(0x3c)
    assert data[pe:pe+4] == b"PE\0\0"
    machine, opt, sections_n, opt_size = u16(pe+4), pe+24, u16(pe+6), u16(pe+20)
    assert machine == 0x8664 and u16(opt) == 0x20b and u16(opt+68) == 2
    sections = []
    for i in range(sections_n):
        vs, va, rs, rp = struct.unpack_from("<IIII", data, opt+opt_size+i*40+8)
        sections.append((va, max(vs, rs), rp, rs))
    def rva(addr):
        for va, size, rp, rs in sections:
            if va <= addr < va+size:
                assert addr-va < rs
                return rp+addr-va
        raise ValueError(f"Unmapped import RVA: {addr}")
    imports = []
    off = rva(u32(opt+120))
    for i in range(512):
        row = struct.unpack_from("<IIIII", data, off+i*20)
        if not any(row):
            break
        pos = rva(row[3])
        imports.append(data[pos:data.index(b"\0", pos)].decode("ascii"))
    else:
        raise ValueError("No import table terminator")
    return {"architecture":"AMD64", "machine":hex(machine), "subsystem":"Windows GUI (2)", "dll_imports":imports}

def exact_icon_resources(exe):
    import ctypes
    from ctypes import wintypes
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    lib = kernel.LoadLibraryExW
    lib.argtypes = [wintypes.LPCWSTR, wintypes.HANDLE, wintypes.DWORD]
    lib.restype = wintypes.HMODULE
    find = kernel.FindResourceW
    find.argtypes = [wintypes.HMODULE, ctypes.c_void_p, ctypes.c_void_p]
    find.restype = wintypes.HANDLE
    size = kernel.SizeofResource
    size.argtypes = [wintypes.HMODULE, wintypes.HANDLE]
    size.restype = wintypes.DWORD
    load = kernel.LoadResource
    load.argtypes = [wintypes.HMODULE, wintypes.HANDLE]
    load.restype = wintypes.HANDLE
    lock = kernel.LockResource
    lock.argtypes = [wintypes.HANDLE]
    lock.restype = ctypes.c_void_p
    free = kernel.FreeLibrary
    free.argtypes = [wintypes.HMODULE]
    free.restype = wintypes.BOOL
    handle = lib(str(exe.resolve()), None, 0x22)
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())
    def resource(kind, ident):
        ref = find(handle, ident, kind)
        if not ref:
            raise ctypes.WinError(ctypes.get_last_error())
        n = size(handle, ref)
        pointer = lock(load(handle, ref))
        assert n and pointer, (kind, ident)
        return ctypes.string_at(pointer, n)
    result = {}
    try:
        for ident, name in ((1, "Craftistory-Lotus.ico"), (2, "Craftistory-Project.ico")):
            ico = (ROOT / "craftistory-app/assets" / name).read_bytes()
            reserved, typ, count = struct.unpack_from("<HHH", ico)
            assert reserved == 0 and typ == 1 and count > 0
            group = resource(14, ident)  # RT_GROUP_ICON
            assert group[:6] == ico[:6] and len(group) == 6 + 14 * count
            for i in range(count):
                entry = ico[6+16*i:6+16*(i+1)]
                group_entry = group[6+14*i:6+14*(i+1)]
                assert entry[:12] == group_entry[:12]
                n, offset = struct.unpack_from("<II", entry, 8)
                image_id = struct.unpack_from("<H", group_entry, 12)[0]
                assert offset+n <= len(ico)
                assert resource(3, image_id) == ico[offset:offset+n]  # RT_ICON
            result[str(ident)] = {"source":name,"sha256":hashlib.sha256(ico).hexdigest(),"images":count}
        assert result["1"]["sha256"] != result["2"]["sha256"]
    finally:
        assert free(handle)
    return result

def notices(meta):
    docs = {}
    rows = ["# Runtime dependency license notices", "", "Inventory from actual Windows-target Cargo metadata. This lists possible runtime, build and test dependencies; not all are linked. License text bytes are retained unchanged and deduplicated by SHA-256.", "", "| Package | License | Texts |", "|---|---|---|"]
    for p in sorted(meta["packages"], key=lambda p:(p["name"], p["version"])):
        if not str(p.get("source","")).startswith("registry+") and "/vendor/" not in p["manifest_path"].replace("\\","/"):
            continue
        base = Path(p["manifest_path"]).parent
        flags = ("COPYING","LICENSE","LICENCE","NOTICE","COPYRIGHT")
        paths = {q for q in base.iterdir() if q.is_file() and q.name.upper().startswith(flags)}
        if p.get("license_file"):
            q = base / p["license_file"]
            if q.is_file():
                paths.add(q)
        for sub in ("licenses","LICENSES","icc"):
            d = base / sub
            if d.is_dir():
                paths.update(q for q in d.iterdir() if q.is_file() and q.name.upper().startswith(flags))
        link = []
        for q in sorted(paths, key=str):
            digest = sha(q)
            docs["RuntimeNotices/"+digest+".txt"] = q
            link.append(f"[{q.name}]({digest}.txt)")
        rows.append(f"| {p['name']} {p['version']} | {p.get('license') or 'See upstream'} | {', '.join(link) or 'No standalone text shipped in Cargo package; see upstream.'} |")
    return docs, "\n".join(rows)+"\n"

# These tests use real Iced widgets/Canvas paint and Windows font discovery,
# not a native desktop mouse. Run each once against one release test binary.
NATIVE_TESTS = (
    "actual_five_languages_layout_and_glyphs_min_large_both_themes",
    "actual_board_five_locale_types_cjk_glyphs_and_stable_hits",
    "actual_world_five_locale_aliases_photo_action_and_linked_drop_keep_storage_identity",
    "actual_drawing_main_trigger_toggles_both_surfaces_and_ring_is_only_details",
    "actual_tamagotchi_about_toggle_paint_pointer_passthrough_and_persistence",
    "actual_welcome_theme_switch_readable_and_toggles_all_five_locales",
    "actual_story_entry_hover_and_duplicate_multilingual_scene_identity",
    "actual_renpy_multilingual_duplicate_scope_and_exact_script_bytes",
    "actual_dense_warning_rail_glyph_collision_and_last_warning_drag",
    "audit70_actual_separate_world_pages_rehost_keys_and_stale_focus",
    "audit71_actual_mixed_multiline_cell_paste_is_one_history_step",
    "craftistory_new_profile_does_not_read_write_or_migrate_writerworld_settings",
    "craftistory_defaults_and_existing_legacy_file_selection_never_rename_or_overwrite",
    "audit82_actual_orphan_asset_destination_refuses_and_safe_retry",
    "audit82_resource_path_appears_before_publish_never_installs_database",
    "actual_craftistory_and_legacy_welcome_drop_recent_and_unsupported_guards",
    "launch_argument_only_one_exact_craftistory_extension",
    "actual_launch_path_waits_for_main_window_and_opens_exact_existing_project",
    "launch_missing_or_malformed_project_never_creates_or_overwrites_a_file",
    "unclaimed_craftistory_registers_distinct_icon_and_quoted_explorer_open",
    "foreign_user_machine_and_userchoice_defaults_are_preserved",
    "existing_own_choice_is_retained_and_portable_location_can_be_re_registered",
    "registry_read_or_executable_validation_failure_is_fail_closed",
    "rechecks_before_claiming_default_after_competing_registration",
    "actual_auto_layout_keeps_rearranged_mixed_cards_in_view_with_exact_saved_rows",
    "actual_card_composition_fixed_geometry_gallery",
    "actual_pages_search_refining_a_scrolled_duplicate_query_reveals_first_result",
    "actual_world_filter_change_reveals_first_result_without_inheriting_scroll",
    "audit86_actual_category_switch_real_sqlite_busy_retains_correct_catalogue_and_retries",
    "visible_edge_caption_hit_preserves_curve_occlusion_zoom_and_paint_order",
    "actual_visible_map_marker_caption_over_route_selects_and_removes_only_marker",
    "actual_flat_routes_visible_and_native_selection_keeps_exact_routes",
    "audit93_actual_pages_search_new_long_manuscript_view_and_late_unicode_selection",
    "actual_iced_rich_word_wrap_retains_caret_and_link_range",
    "actual_open_moved_project_restores_owned_images_across_separators",
    "actual_export_menu_publication_preview_page_and_pdf_saved_snapshot",
)
def isolated_env(env, profile):
    result = dict(env)
    for key, folder in (("APPDATA","roaming"),("LOCALAPPDATA","local"),("TEMP","temp"),("TMP","temp")):
        path = profile/folder
        path.mkdir(exist_ok=True)
        result[key] = str(path)
    return result

def capture_check(command, path, *, env, cwd, timeout):
    with path.open("wb") as log:
        proc = subprocess.run(command, env=env, cwd=cwd, stdout=log,
                              stderr=subprocess.STDOUT, timeout=timeout)
    print(path.read_text(encoding="utf-8",errors="replace")[-12000:], flush=True)
    proc.check_returncode()
    return path.read_text(encoding="utf-8",errors="replace")

def verify_external_sqlite_lock_fixture():
    # The A86 selection test launches Python's real SQLite connection in
    # rollback journal mode. Before the expensive build, prove that the
    # installed Windows Python process and OS locking implement this case.
    import sqlite3
    with tempfile.TemporaryDirectory(prefix="cw-native-db-lock-", dir=os.environ["RUNNER_TEMP"]) as folder:
        path = Path(folder) / "SQLite проверка.cstory"
        with sqlite3.connect(path, timeout=0.1) as first:
            assert first.execute("PRAGMA journal_mode=DELETE").fetchone()[0] == "delete"
            first.execute("CREATE TABLE sample (value TEXT NOT NULL)")
            first.execute("INSERT INTO sample VALUES ('exact')")
            first.commit()
            script = ("import sqlite3,sys\nc=sqlite3.connect(sys.argv[1],timeout=1)\n"
                      "assert c.execute('pragma journal_mode').fetchone()[0]=='delete'\n"
                      "c.execute('begin exclusive')\nprint('LOCKED',flush=True)\n"
                      "sys.stdin.readline()\nc.rollback(); c.close()")
            # Verify the exact PATH command used by the Rust fixture.
            child = subprocess.Popen(["python", "-u", "-c", script, str(path)],
                                     stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.PIPE, text=True, encoding="utf-8")
            try:
                # Readiness is bounded even if the Python helper crashes or stalls.
                import concurrent.futures
                with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                    pending = pool.submit(child.stdout.readline)
                    try:
                        assert pending.result(timeout=10).strip() == "LOCKED"
                    except BaseException:
                        child.kill()
                        raise
                try:
                    first.execute("SELECT value FROM sample").fetchall()
                except sqlite3.OperationalError as ex:
                    assert "locked" in str(ex).lower() or "busy" in str(ex).lower(), str(ex)
                else:
                    raise AssertionError("Windows SQLite SELECT unexpectedly succeeded under a real exclusive lock")
                child.stdin.write("release\n")
                child.stdin.flush()
                assert child.wait(timeout=10) == 0
                assert first.execute("SELECT value FROM sample").fetchall() == [("exact",)]
            finally:
                if child.poll() is None:
                    child.kill()
                    child.wait(timeout=10)
        first.close()
    result = "PASS: PATH Python, actual external SQLite rollback-mode exclusive lock, busy SELECT, release and exact retry"
    (OUT / "NATIVE-DB-LOCK.log").write_text(result + "\n", encoding="utf-8")
    print(result, flush=True)
    return result

def native_startup(exe, env):
    with tempfile.TemporaryDirectory(prefix="ww-native-gui-", dir=os.environ["RUNNER_TEMP"]) as folder:
        profile = Path(folder)
        log = capture_check(["pwsh","-NoProfile","-NonInteractive","-File",
                             str(ROOT/".github/ci/native_startup.ps1"),"-Executable",str(exe)],
                            OUT/"NATIVE-STARTUP.log",env=isolated_env(env,profile),cwd=profile,timeout=85)
        assert "PASS: packaged EXE input-idle" in log
    return "responsive_main_window_and_graceful_close"

def native_ui_tests(app, env):
    # This inventory records the actual host's installed family names; glyph
    # coverage is checked by the real renderer tests, not inferred from names.
    capture_check(["pwsh","-NoProfile","-NonInteractive","-Command",
                   "Add-Type -AssemblyName System.Drawing; "
                   "$f=[System.Drawing.Text.InstalledFontCollection]::new(); "
                   "$f.Families.Name | Sort-Object; $f.Dispose()"],
                  OUT/"NATIVE-FONTS.log",env=env,cwd=app,timeout=30)
    build_log = OUT/"NATIVE-UI-TEST-BUILD.log"
    command = ["cargo","+1.100.1","test","--locked","--release","--bin","craftistory-app",
               "--target","x86_64-pc-windows-msvc","-j","2","--no-run","--message-format","json"]
    with build_log.open("wb") as log:
        compiled = subprocess.run(command, env=env,cwd=app,stdout=log,stderr=subprocess.STDOUT,timeout=2400)
    if compiled.returncode:
        print(build_log.read_text(encoding="utf-8",errors="replace")[-12000:],flush=True)
        compiled.check_returncode()
    executables = []
    for line in build_log.read_text(encoding="utf-8",errors="replace").splitlines():
        try:
            row = json.loads(line)
        except ValueError:
            continue
        if row.get("reason")=="compiler-artifact" and row.get("profile",{}).get("test") and row.get("target",{}).get("name")=="craftistory-app" and row.get("executable"):
            executables.append(Path(row["executable"]))
    assert len(set(executables))==1, executables
    binary=executables[0]
    assert binary.is_file() and binary.suffix.lower()==".exe"
    # Fail before any selected checks if the actual platform binary lacks
    # a required test, never silently count an absent or skipped case.
    with tempfile.TemporaryDirectory(prefix="ww-native-list-",dir=os.environ["RUNNER_TEMP"]) as folder:
        profile=Path(folder)
        scope=isolated_env(env,profile)
        listed=subprocess.check_output([str(binary),"--list"],env=scope,cwd=profile,timeout=30).decode("utf-8",errors="strict")
    all_tests=[row.removesuffix(": test") for row in listed.splitlines() if row.endswith(": test")]
    resolved={}
    for name in NATIVE_TESTS:
        matches=[test for test in all_tests if test.split("::")[-1]==name]
        assert len(matches)==1,(name,matches)
        resolved[name]=matches[0]
    results=[]
    for name in NATIVE_TESTS:
        with tempfile.TemporaryDirectory(prefix="ww-native-test-",dir=os.environ["RUNNER_TEMP"]) as folder:
            profile=Path(folder)
            scope=isolated_env(env,profile)
            matches=[resolved[name]]
            # Dense Ren'Py fixtures exercise all five locales and can exceed
            # three minutes on hosted Windows runners. Keep checks identical.
            timeout = 360 if name in {"actual_renpy_multilingual_duplicate_scope_and_exact_script_bytes",
                                      "actual_dense_warning_rail_glyph_collision_and_last_warning_drag"} else 180
            log=capture_check([str(binary),"--exact",matches[0],"--nocapture","--test-threads=1"],
                              OUT/f"NATIVE-UI-{name}.log",env=scope,cwd=profile,timeout=timeout)
            assert "test result: ok. 1 passed; 0 failed; 0 ignored" in log,(name,log)
            results.append(matches[0])
    return {"renderer":"Windows native test executable / Iced TinySkia software renderer",
            "test_binary_sha256":sha(binary),"tests":results,"passed":len(results),
            "physical_mouse":False}

def main():
    assert os.name == "nt"
    assert (ROOT/"BUILD_VERSION.txt").read_text().strip() == VERSION
    source_files = verify_source()
    source_digest = sha(MANIFEST_PATH)
    commit = subprocess.check_output(["git","rev-parse","HEAD"], cwd=ROOT, text=True).strip()
    assert commit == os.environ["GITHUB_SHA"]
    OUT.mkdir(exist_ok=False)
    native_db_lock = verify_external_sqlite_lock_fixture()
    env = dict(os.environ, CARGO_BUILD_JOBS="2", CARGO_PROFILE_RELEASE_INCREMENTAL="false",
               CARGO_TARGET_DIR=str(Path(os.environ["RUNNER_TEMP"])/"craftistory-target"), PYTHONUTF8="1", PYTHONDONTWRITEBYTECODE="1")
    app = ROOT/"craftistory-app"
    metadata = subprocess.check_output(["cargo","+1.100.1","metadata","--locked","--format-version","1","--filter-platform","x86_64-pc-windows-msvc"], cwd=app, env=env)
    meta = json.loads(metadata)
    started = time.monotonic()
    subprocess.run(["cargo","+1.100.1","build","--locked","--release","--bin","craftistory-app","--target","x86_64-pc-windows-msvc","-j","2"], cwd=app, env=env, check=True)
    elapsed = time.monotonic()-started
    exe = OUT/"Craftistory.exe"
    shutil.copyfile(Path(env["CARGO_TARGET_DIR"])/"x86_64-pc-windows-msvc/release/craftistory-app.exe", exe)
    exe_info = pe_info(exe)
    exe_info["icon_resources"] = exact_icon_resources(exe)
    print("PE:", json.dumps(exe_info), flush=True)
    smoke = subprocess.run([sys.executable,str(ROOT/"docs/test_mcp.py"),"--integrated",str(exe)],cwd=ROOT,env=env,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,timeout=180)
    smoke_log = smoke.stdout.decode("utf-8", errors="replace")
    (OUT/"MCP-NATIVE-SMOKE.log").write_bytes(smoke.stdout)
    print(smoke_log, flush=True)
    m = re.search(r"PASS: (\d+) assertions across 13 tools",smoke_log)
    assert smoke.returncode == 0 and m and int(m[1]) >= 106
    startup = native_startup(exe, env)
    ui_tests = native_ui_tests(app, env)
    assert verify_source() == source_files and sha(MANIFEST_PATH) == source_digest
    license_files, index = notices(meta)
    portable = OUT/f"Craftistory-Windows-x64-{VERSION}.zip"
    files = {"Craftistory.exe":exe, "README-run.txt":ROOT/"README-run.txt", "CHANGELOG-RU.md":ROOT/"CHANGELOG-RU.md", "BUILD_VERSION.txt":ROOT/"BUILD_VERSION.txt"}
    for doc in (ROOT/"docs").rglob("*"):
        if doc.is_file() and "showcase" not in doc.relative_to(ROOT/"docs").parts and doc.suffix != ".py":
            files[doc.relative_to(ROOT).as_posix()] = doc
    files.update(license_files)
    with zipfile.ZipFile(portable,"w",compression=zipfile.ZIP_DEFLATED,compresslevel=9,strict_timestamps=False) as z:
        for name,path in sorted(files.items()):
            z.write(path,name)
        z.writestr("RuntimeNotices/README.md",index)
    with zipfile.ZipFile(portable) as z:
        assert z.testzip() is None
        assert len(z.namelist()) == len(set(z.namelist())) == len(files)+1
        for name,p in files.items():
            assert hashlib.sha256(z.read(name)).hexdigest() == sha(p),name
    assert verify_source() == source_files and sha(MANIFEST_PATH)==source_digest
    report={"version":VERSION,"commit":commit,"source_files":source_files,"source_manifest_sha256":source_digest,
            "locked":True,"native_build_seconds":round(elapsed,2),"native_mcp_assertions":int(m[1]),
            "native_gui_startup":startup,"native_external_sqlite_lock":native_db_lock,"native_targeted_ui":ui_tests,"native_gui_manual":False,"exe":dict(exe_info,name=exe.name,size=exe.stat().st_size,sha256=sha(exe)),
            "portable":{"name":portable.name,"size":portable.stat().st_size,"sha256":sha(portable),"entries":len(files)+1}}
    (OUT/"SHA256SUMS").write_bytes(f"{sha(exe)}  {exe.name}\n{sha(portable)}  {portable.name}\n".encode("ascii"))
    (OUT/"BUILD-CHECK.json").write_text(json.dumps(report,indent=2)+"\n",encoding="utf-8")
    print("Verified candidate:",json.dumps(report),flush=True)

if __name__ == "__main__":
    main()
