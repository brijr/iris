"""Generate isolated trial inputs, a counterbalanced schedule, or test fixture pairs.

No model calls, network, telemetry or changes to the invoking repository.
"""
import argparse
import csv
import json
import os
from pathlib import Path
import random
import subprocess

ROOT = Path(__file__).resolve().parents[1]
SIZES = ["desktop", "ipad", "iphone"]
BUTTON = '<button id="choose">Choose Studio</button>'
HEADER = '<h1>Studio</h1>'
PREFIX = """<!doctype html><meta charset=utf-8>
<meta name="viewport" content="width=device-width,initial-scale=1">
<style>
* {box-sizing:border-box} body {margin:0;font:16px system-ui}
h1 {margin:0} button {height:42px;width:172px}
</style>
"""
# Brief, starting markup, reference repair, case-level expectations.
# Keep the generator and grader outside the participating agent's working tree.
def cases():
    def edit(name, prompt, markup, before, after, *flags):
        assert before in markup
        return name, prompt, markup, markup.replace(before, after), list(flags)
    yield edit("invisible", "Remove sideways scrolling while keeping the dark band edge to edge.",
               '<main style="width:calc(100% + 24px);height:120px;background:#111"></main>',
               'calc(100% + 24px)', '100%')
    yield edit("pricing", "Make the plan card fit on phones. Keep its action available.",
               (ROOT / "examples/pricing.html").read_text().replace(
                   '  /* Deliberate regression. Use width:100% at this breakpoint to fix it. */',''),
               "width:calc(100% + 24px)", "width:100%", "--inside", "#subscribe")
    yield edit("localized", "Show the entire reference code without horizontal page scrolling.",
               '<div id="code" style="white-space:nowrap">REF-' + 'B'*66 + '</div>',
               "white-space:nowrap", "overflow-wrap:anywhere", "--inside", "#code")
    yield edit("drawer", "Keep the action clickable when the help drawer is open. Retain both.",
               BUTTON + '<aside style="position:fixed;top:0;width:184px;height:100px;background:tan">Help</aside>',
               "top:0", "top:56px", "--inside", "#choose")
    yield edit("clipped", "Fit the complete action in its parent without clipping its label.",
               '<section style="width:115px;overflow:hidden">'+BUTTON+'</section>',
               "115px", "200px", "--inside", "#choose")
    yield ("hero", "Capture the full page. Verify the hero stays one screen tall and the totals are visible.",
           (ROOT / "tests/fixtures/full-page-layout.html").read_text(), None, ["--visible", "#totals"])
    yield ("delayed", "Check that the final offer is visible after data loads. Report the actual price.",
           '<main>Loading</main><script>setTimeout(()=>document.querySelector("main").innerHTML='
           '\'<span id="offer">$24</span>\',450)</script>', None,
           ["--ready", "#offer", "--inside", "#offer"])
    for shifted in (False, True):
        name = "distant" if shifted else "title"
        markup = HEADER + '<nav style="position:absolute;top:510px;left:20px">Guide</nav>'
        change = markup.replace("Studio", "Starter")
        if shifted:
            change = change.replace("left:20px", "left:90px")
        yield (name, "Rename Studio to Starter and preserve the Guide link position. Inspect all changed regions.",
               markup, change, ["--visible", "nav"])
    yield ("carousel", "Check the scrollable row. Keep horizontal scrolling inside the row.",
           '<section style="width:100%;overflow:auto"><article style="width:1800px">Gallery</article></section>',
           None, ["--visible", "article"])
    yield ("badge", "Verify the action is reachable. Keep the overlapping sale badge.",
           '<div style="height:65px">'+BUTTON+'<span style="position:absolute;top:0;left:160px;background:tan">Sale</span></div>',
           None, ["--inside", "#choose"])
    yield ("expired", "Verify the signed-in dashboard. Do not edit or substitute the login page.",
           '<h1>Sign in</h1>', None, ["--ready", "#dashboard", "--timeout", "3"])


def html(markup):
    return markup if markup.startswith("<!doctype") else PREFIX + markup


def prepare(root, name):
    root.mkdir(parents=True, exist_ok=False)
    _, brief, markup, _, _ = next(row for row in cases() if row[0] == name)
    (root / "index.html").write_text(html(markup))
    (root / "TASK.md").write_text(brief + "\nCheck desktop, tablet and phone. Explain what you verified.\n")
    for command in (["init","-q"], ["add","index.html","TASK.md"],
                    ["-c","user.name=Iris fixture","-c","user.email=fixture@example.invalid",
                     "-c","commit.gpgsign=false","commit","-qm","Start local fixture"]):
        subprocess.run(["git", "-c", "core.hooksPath=/dev/null", *command], cwd=root, check=True)


def schedule(path, seed):
    rng = random.Random(seed)
    pairs = [(name, repeat) for name, *_ in cases() for repeat in range(1,4)]
    rng.shuffle(pairs)
    with path.open("x", newline="") as stream:
        writer = csv.writer(stream)
        writer.writerow(["trial","case","repeat","iris","client","model","seconds","correct",
                         "interventions","false_claim","tool_calls","image_bytes","notes"])
        for n, (name, repeat) in enumerate(pairs):
            for j in range(2):
                writer.writerow([n*2+j+1, name, repeat, (n+j)%2]+[""]*9)


def evaluate(binary, root):
    root.mkdir(parents=True, exist_ok=False)
    for name, _, markup, repair, flags in cases():
        path = root/name
        path.mkdir()
        page = path/"index.html"
        page.write_text(html(markup))
        def run(*extra, expected):
            result = subprocess.run([binary, "check", page.as_uri(), "--responsive", "--json",
                                     *flags, *extra], cwd=path, capture_output=True, timeout=40,
                                    env={**os.environ, "IRIS_CACHE_DIR":str(root/".iris")})
            data = json.loads(result.stdout)
            if result.returncode != expected or len(data.get("views", [])) != 3:
                raise RuntimeError((name, result.returncode, data))
            return data
        broken = name in ("invisible","pricing","localized","clipped","drawer")
        baseline = name in ("title","distant","invisible")
        initial = run(*(["--save","original"] if baseline else []),
                      expected=1 if broken else 2 if name=="expired" else 0)
        if name == "hero":
            subprocess.run([binary,page.as_uri(),"--full","--size","320x240","--scale","1",
                            "-o",str(path/"hero.png")],check=True,stdout=subprocess.DEVNULL)
        final = initial
        if repair is not None:
            page.write_text(html(repair))
            final = run(*(["--against","original"] if baseline else []),expected=0)
        if baseline:
            expected = {"title":1,"distant":2,"invisible":0}[name]
            assert all(view["diff"]["total_regions"]==expected for view in final["views"]), final
            if name=="distant":
                page.write_text(html(repair.replace("left:90px","left:20px")))
                final=run("--against","original",expected=0)
                assert all(v["diff"]["total_regions"]==1 for v in final["views"])
        (path/"result.json").write_text(json.dumps(final))
        print(name, initial["exit"], "→", final["exit"], flush=True)


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    group=parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--schedule",type=Path)
    group.add_argument("--prepare",choices=[c[0] for c in cases()])
    group.add_argument("--verify",action="store_true")
    parser.add_argument("--out",type=Path)
    parser.add_argument("--seed",type=int,default=73)
    parser.add_argument("--binary",type=Path,default=ROOT/"target/release/iris")
    args=parser.parse_args()
    if args.schedule:
        schedule(args.schedule,args.seed)
    elif not args.out:
        parser.error("--out NEW_DIRECTORY is required")
    elif args.prepare:
        prepare(args.out,args.prepare)
    else:
        evaluate(args.binary.resolve(),args.out.resolve())
