"""Compare release shape algorithm against accepted reference; no writes to input projects.
Run only after building --release --features benchmark-reference in an isolated target.
"""
from pathlib import Path
import argparse, hashlib, json, os, subprocess, time, zipfile, tempfile, statistics
parser=argparse.ArgumentParser()
parser.add_argument("binary",type=Path)
parser.add_argument("fixtures_root",type=Path,help="workspace folder with ww082-pdf-fix-results, ww082-independent-print-qa and ww082-pdf-sqlite-fixtures")
parser.add_argument("output",type=Path)
parser.add_argument("--repeat",type=int,default=2)
args=parser.parse_args()
binary=args.binary.resolve()
root=args.fixtures_root.resolve()
out=args.output.resolve()
out.mkdir(parents=True,exist_ok=False)
cases=[
    ("small-a4",root/"ww082-pdf-sqlite-fixtures/good/fixture.nw","A4","system"),
    ("small-a5",root/"ww082-pdf-sqlite-fixtures/good/fixture.nw","A5","system"),
    ("mixed-font",root/"ww082-independent-print-qa/fixtures/own-mixed-author-font/fixture.nw","A5","system"),
    ("list1000",root/"ww082-pdf-fix-results/list1000/fixture.nw","A5","system"),
]
sha=lambda p: hashlib.sha256(p.read_bytes()).hexdigest()
raw_binary=binary.stat().st_size
with tempfile.TemporaryFile() as tmp:
    with zipfile.ZipFile(tmp,"w",compression=zipfile.ZIP_DEFLATED,compresslevel=9) as z:
        z.write(binary,"craftistory-pdf")
    compressed=tmp.tell()
report={"binary_sha":sha(binary),"binary_bytes":raw_binary,"zip_bytes":compressed,"cases":[],"repeat":args.repeat}
for name,fixture,paper,fonts in cases:
    before=sha(fixture)
    record={"case":name,"input_sha":before,"paper":paper,"runs":{}}
    expected=None
    for i in range(args.repeat):
        for mode in ("reference","fast") if i%2==0 else ("fast","reference"):
            env=os.environ.copy()
            env["CRAFTISTORY_PDF_METRICS"]="1"
            env.pop("CRAFTISTORY_PDF_REFERENCE",None)
            env.pop("WORLDWRITER_PDF_REFERENCE",None)
            if mode=="reference":env["CRAFTISTORY_PDF_REFERENCE"]="1"
            target=out/f"{name}-{mode}-{i}.pdf"
            t=time.perf_counter()
            p=subprocess.run([str(binary),str(fixture),fonts,str(target),paper,"Noto Serif"],env=env,capture_output=True,text=True,check=True)
            wall=time.perf_counter()-t
            data=target.read_bytes()
            if expected is None: expected=data
            assert data==expected,(name,mode,i,"PDF output differs")
            assert sha(fixture)==before,(name,"SQLite file modified")
            result={"elapsed_wall_s":wall,"pdf_size":len(data),"pdf_sha":hashlib.sha256(data).hexdigest(),"metrics":p.stderr.strip()}
            record["runs"].setdefault(mode,[]).append(result)
            print(name,mode,i,round(wall,4),len(data),flush=True)
    for mode in ("reference","fast"):
        record[f"{mode}_median_s"]=statistics.median(r["elapsed_wall_s"] for r in record["runs"][mode])
    record["speedup"]=record["reference_median_s"]/record["fast_median_s"]
    report["cases"].append(record)
    (out/"report.json").write_text(json.dumps(report,indent=2,ensure_ascii=False)+"\n")
print("All repeated PDF bytes exact and source SQLite hashes unchanged.")
