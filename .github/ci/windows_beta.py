"""Windows x64 candidate assembly on a standard GitHub-hosted runner.
No GUI startup, release publication or source edits.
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
import time
import zipfile

ROOT = Path(__file__).resolve().parents[2]
MANIFEST_PATH = ROOT / ".github/ci/source.sha256"
OUT = ROOT / "candidate-output"
VERSION = "v0.82-beta.2"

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
    assert smoke.returncode == 0 and m and int(m[1]) >= 102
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
            "native_gui_manual":False,"exe":dict(exe_info,name=exe.name,size=exe.stat().st_size,sha256=sha(exe)),
            "portable":{"name":portable.name,"size":portable.stat().st_size,"sha256":sha(portable),"entries":len(files)+1}}
    (OUT/"BUILD-CHECK.json").write_text(json.dumps(report,indent=2)+"\n",encoding="utf-8")
    print("Verified candidate:",json.dumps(report),flush=True)

if __name__ == "__main__":
    main()
