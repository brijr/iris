"""Exercise the real MCP check tool on static local pages. No model or network needed."""
import argparse
import base64
import itertools
import json
import math
from pathlib import Path
import statistics
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]


def main(binary, runs):
    with tempfile.TemporaryDirectory() as directory:
        project = Path(directory)
        pricing = project / "pricing.html"
        pricing.write_text((ROOT / "examples/pricing.html").read_text().replace(
            "width:calc(100% + 24px)", "width:100%"))
        workloads = [
            ("homepage", ROOT / "site/index.html", "h1"),
            ("pricing", pricing, "#subscribe"),
            ("long_page", ROOT / "tests/fixtures/full-page-layout.html", "header"),
        ]
        ids = itertools.count(1)
        proc = subprocess.Popen([binary.resolve(), "mcp"], stdin=subprocess.PIPE,
                                stdout=subprocess.PIPE, cwd=directory)

        def call(method, params, notify=False):
            msg = dict(jsonrpc="2.0", method=method, params=params)
            if not notify:
                msg["id"] = next(ids)
            start = time.perf_counter()
            proc.stdin.write(json.dumps(msg).encode() + b"\n")
            proc.stdin.flush()
            if notify:
                return
            for line in proc.stdout:
                response = json.loads(line)
                if response.get("id") == msg["id"]:
                    return (time.perf_counter() - start) * 1000, response["result"], len(line)
            raise RuntimeError("Iris stopped responding")

        try:
            call("initialize", dict(protocolVersion="2025-11-25", capabilities={},
                                    clientInfo=dict(name="check-benchmark", version="1")))
            call("notifications/initialized", {}, True)
            failures = 0
            for name, path, selector in workloads:
                arguments = dict(url=path.as_uri(), responsive=True, visible=[selector])
                elapsed, sizes, stages = [], [], {}
                bad = 0
                for i in range(runs + 1):
                    ms, result, length = call("tools/call", dict(name="check", arguments=arguments))
                    data = result["structuredContent"]
                    if (data.get("exit") != 0 or len(data.get("views", [])) != 3
                            or any(c["type"] == "image" for c in result["content"])):
                        print(json.dumps(dict(error=data, workload=name, iteration=i)), flush=True)
                        bad += 1
                    if i:
                        elapsed.append(ms)
                        sizes.append(length)
                        for view in data.get("views", []):
                            for label, value in view.get("timings_ms", {}).items():
                                stages.setdefault(label, []).append(value)
                failures += bad
                print(json.dumps(dict(workload=name, runs=runs, failures_including_warmup=bad,
                                      median_ms=round(statistics.median(elapsed), 1),
                                      p95_ms=round(sorted(elapsed)[math.ceil(.95*runs)-1], 1),
                                      max_response_bytes=max(sizes),
                                      stage_median_ms={k: statistics.median(v) for k, v in stages.items()})), flush=True)
            demo = dict(url=(ROOT / "examples/pricing.html").as_uri(), responsive=True)
            _, result, _ = call("tools/call", dict(name="check", arguments=demo))
            images = [base64.b64decode(c["data"]) for c in result["content"] if c["type"] == "image"]
            if (result["structuredContent"].get("exit") != 1 or len(images) != 1
                    or len(images[0]) > 250*1024 or result["structuredContent"]["views"][2]["overflow_px"] != 24):
                raise RuntimeError("planted defect or evidence budget regressed")
            print(json.dumps(dict(negative_control="detected", preview_bytes=len(images[0]))))
            if failures:
                raise SystemExit(1)
        finally:
            proc.stdin.close()
            proc.wait(timeout=20)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/iris")
    parser.add_argument("--runs", type=int, default=30, help="measured runs per three-view workload")
    opts = parser.parse_args()
    if opts.runs < 1:
        parser.error("runs must be positive")
    main(opts.binary, opts.runs)
