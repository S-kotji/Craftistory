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
VERSION = "v0.83-beta.2"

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
    command = ["cargo","+1.100.1","test","--locked","--release","--bin","writer-world-app",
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
        if row.get("reason")=="compiler-artifact" and row.get("profile",{}).get("test") and row.get("target",{}).get("name")=="writer-world-app" and row.get("executable"):
            executables.append(Path(row["executable"]))
    assert len(set(executables))==1, executables
    binary=executables[0]
    assert binary.is_file() and binary.suffix.lower()==".exe"
    results=[]
    for name in NATIVE_TESTS:
        with tempfile.TemporaryDirectory(prefix="ww-native-test-",dir=os.environ["RUNNER_TEMP"]) as folder:
            profile=Path(folder)
            scope=isolated_env(env,profile)
            listed=subprocess.check_output([str(binary),"--list",name],env=scope,cwd=profile,timeout=30).decode("utf-8",errors="strict")
            matches=[row.removesuffix(": test") for row in listed.splitlines()
                     if row.endswith(": test") and row.removesuffix(": test").split("::")[-1]==name]
            assert len(matches)==1, (name,listed)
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
    env = dict(os.environ, CARGO_BUILD_JOBS="2", CARGO_PROFILE_RELEASE_INCREMENTAL="false",
               CARGO_TARGET_DIR=str(Path(os.environ["RUNNER_TEMP"])/"worldwriter-target"), PYTHONUTF8="1", PYTHONDONTWRITEBYTECODE="1")
    app = ROOT/"writer-world-app"
    metadata = subprocess.check_output(["cargo","+1.100.1","metadata","--locked","--format-version","1","--filter-platform","x86_64-pc-windows-msvc"], cwd=app, env=env)
    meta = json.loads(metadata)
    started = time.monotonic()
    subprocess.run(["cargo","+1.100.1","build","--locked","--release","--bin","writer-world-app","--target","x86_64-pc-windows-msvc","-j","2"], cwd=app, env=env, check=True)
    elapsed = time.monotonic()-started
    exe = OUT/"WriterWorld.exe"
    shutil.copyfile(Path(env["CARGO_TARGET_DIR"])/"x86_64-pc-windows-msvc/release/writer-world-app.exe", exe)
    exe_info = pe_info(exe)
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
    portable = OUT/f"WorldWriter-Windows-x64-{VERSION}.zip"
    files = {"WriterWorld.exe":exe, "README-run.txt":ROOT/"README-run.txt", "CHANGELOG-RU.md":ROOT/"CHANGELOG-RU.md", "BUILD_VERSION.txt":ROOT/"BUILD_VERSION.txt"}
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
            "native_gui_startup":startup,"native_targeted_ui":ui_tests,"native_gui_manual":False,"exe":dict(exe_info,name=exe.name,size=exe.stat().st_size,sha256=sha(exe)),
            "portable":{"name":portable.name,"size":portable.stat().st_size,"sha256":sha(portable),"entries":len(files)+1}}
    (OUT/"BUILD-CHECK.json").write_text(json.dumps(report,indent=2)+"\n",encoding="utf-8")
    print("Verified candidate:",json.dumps(report),flush=True)

if __name__ == "__main__":
    main()
