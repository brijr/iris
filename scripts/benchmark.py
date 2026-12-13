"""Time real Iris CLI and MCP calls on local pages and check their PNG output."""

import argparse
import base64
import hashlib
import itertools
import json
import math
import os
from pathlib import Path
import statistics
import struct
import subprocess
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]
PAGE = ROOT / "tests/fixtures/precise-capture.html"
ELEMENT = dict(url=PAGE.as_uri(), selector=".capture-target", padding=24, scale=1)


def measure(name, runs, capture, size, expected=None, *, idle_ms=0):
    times = []
    for _ in range(runs):
        if idle_ms:
            time.sleep(idle_ms / 1000)
        ms, data = capture()
        times.append(ms)
        if data[:8] != b"\x89PNG\r\n\x1a\n":
            raise ValueError(f"{name} did not produce a PNG")
        actual = struct.unpack(">II", data[16:24])
        if actual != size:
            raise ValueError(f"{name} produced {actual}, expected {size}")
        digest = hashlib.sha256(data).hexdigest()
        if expected is not None and expected != digest:
            raise ValueError(f"{name} changed the expected pixels")
        expected = digest
    print(json.dumps(dict(
        workload=name, runs=runs, median_ms=round(statistics.median(times), 1),
        p95_ms=round(sorted(times)[math.ceil(runs * .95) - 1], 1),
        idle_ms=idle_ms, unthrottled=os.environ.get("IRIS_UNTHROTTLED") == "1",
        sha256=expected,
    )), flush=True)
    return expected


def benchmark(args, temp):
    output = temp / "shot.png"
    socket = temp / "iris.sock"
    size = (169, 109)

    def cli(*extra):
        cmd = [args.binary, ELEMENT["url"], "--selector", ELEMENT["selector"],
               "--padding", "24", "--scale", "1", "-o", output, *extra]
        start = time.perf_counter()
        subprocess.run(cmd, check=True, timeout=45, stdout=subprocess.DEVNULL)
        elapsed = time.perf_counter() - start
        return elapsed * 1000, output.read_bytes()

    cli()  # exclude the first launch from the one-shot CLI sample
    digest = measure("cli", args.runs, cli, size)
    measure("cli_fast", args.runs, lambda: cli("--fast"), size, digest)
    if os.name == "posix":
        server = subprocess.Popen([args.binary, "serve", "--socket", socket],
                                  stderr=subprocess.PIPE)
        try:
            ready = server.stderr.readline()
            if b"Iris ready" not in ready:
                raise RuntimeError(ready.decode())
            for fast in (False, True):
                flags = ["--socket", socket] + (["--fast"] if fast else [])
                measure("warm_cli_fast" if fast else "warm_cli", args.runs,
                        lambda: cli(*flags), size, digest)
            # Report interactive latency separately from back-to-back throughput.
            measure("warm_cli_fast_idle", args.runs,
                    lambda: cli("--socket", socket, "--fast"), size, digest,
                    idle_ms=250)
        finally:
            server.terminate()
            server.wait(timeout=15)

    static = temp / "static.html"
    static.write_text(PAGE.read_text().replace(
        "transition: width 180ms linear, opacity 180ms linear;", "transition: none;"))
    proc = subprocess.Popen([args.binary, "mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    ids = itertools.count(1)

    def rpc(method, params, notify=False):
        request = dict(jsonrpc="2.0", method=method, params=params)
        if not notify:
            request["id"] = next(ids)
        payload = json.dumps(request).encode() + b"\n"
        start = time.perf_counter()
        proc.stdin.write(payload)
        proc.stdin.flush()
        if notify:
            return
        for line in proc.stdout:
            elapsed = time.perf_counter() - start
            message = json.loads(line)
            if message.get("id") == request["id"]:
                result = message.get("result")
                if not result or result.get("isError"):
                    raise RuntimeError(message)
                return elapsed * 1000, result
        raise RuntimeError("MCP closed before responding")

    def mcp(options):
        ms, result = rpc("tools/call", dict(name="capture", arguments=options))
        return ms, base64.b64decode(result["content"][0]["data"])

    try:
        rpc("initialize", dict(protocolVersion="2025-11-25", capabilities={},
                               clientInfo=dict(name="iris-benchmark", version="1")))
        rpc("notifications/initialized", {}, notify=True)
        measure("mcp_first", 1, lambda: mcp(ELEMENT), size, digest)
        measure("mcp", args.runs, lambda: mcp(ELEMENT), size, digest)
        measure("mcp_fast", args.runs, lambda: mcp(dict(ELEMENT, fast=True)), size, digest)
        page = dict(url=static.as_uri(), scale=1)
        measure("static_element", args.runs, lambda: mcp(dict(ELEMENT, **page)), size, digest)
        measure("viewport", args.runs, lambda: mcp(page), (1440, 900))
        measure("viewport_2x", args.runs, lambda: mcp(dict(page, scale=2)), (2880, 1800))
        measure("full", args.runs, lambda: mcp(dict(page, full_page=True)), (1440, 2061))
    finally:
        proc.stdin.close()
        proc.wait(timeout=15)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/iris")
    parser.add_argument("--runs", type=int, default=10)
    options = parser.parse_args()
    if options.runs < 1:
        parser.error("--runs must be positive")
    with tempfile.TemporaryDirectory() as directory:
        benchmark(options, Path(directory))
