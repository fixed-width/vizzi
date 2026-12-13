"""Compare groupings against a frozen task partition of CPython's HTTP tools."""
from collections import Counter, defaultdict
from contextlib import contextmanager
from pathlib import Path
import argparse
import ast
import hashlib
import io
import json
import platform
import re
import signal
import subprocess
import sysconfig
import tempfile
import time
import tokenize
from urllib.request import Request, build_opener, ProxyHandler

from partitions import cluster, compare, instability, words

# Independent labels, fixed before measuring. Neither names nor reference
# assignments are supplied to the native resolver or the dependency baseline.
SAMPLE = [
    ("Read server requests", "BaseHTTPRequestHandler", "handle handle_one_request parse_request handle_expect_100"),
    ("Write responses", "BaseHTTPRequestHandler", "send_error send_response send_response_only send_header end_headers flush_headers version_string date_time_string"),
    ("Log requests", "BaseHTTPRequestHandler", "log_request log_error log_message log_date_time_string address_string"),
    ("Serve files", "SimpleHTTPRequestHandler", "do_GET do_HEAD send_head list_directory translate_path copyfile guess_type"),
    ("Dispatch CGI", "CGIHTTPRequestHandler", "do_POST send_head is_cgi is_executable is_python run_cgi"),
    ("Issue client requests", "HTTPConnection", "send _send_output putrequest putheader endheaders request _send_request"),
    ("Read client responses", "HTTPResponse", "_read_status begin read readinto _safe_read _read_chunked _get_chunk_left readline"),
]
METHODS = ["file", "package", "module", "calls", "text", "names"]
VARIANTS = ["original", "layout", "renamed"]
HOST = Path(__file__).resolve().parents[3] / "target/release/vizzi"


def renamed(source, names):
    tokens = tokenize.generate_tokens(io.StringIO(source).readline)
    return tokenize.untokenize(
        t._replace(string=names[t.string]) if t.type == tokenize.NAME and t.string in names else t
        for t in tokens
    )


def sample(source, variant):
    requested = [(role, cls, method) for role, cls, methods in SAMPLE for method in methods.split()]
    names = sorted({method for _, _, method in requested})
    aliases = {name: f"m{i:03}" for i, name in enumerate(names)} if variant == "renamed" else {}
    files = {}
    for path, text in source.items():
        if variant == "layout":
            for n, node in enumerate(ast.parse(text).body):
                if isinstance(node, ast.ClassDef):
                    # Move whole classes, preserving body text and indentation.
                    rows = text.splitlines(keepends=True)
                    files[f"part{n % 3}/{Path(path).stem}_{n}.py"] = "".join(rows[node.lineno-1:node.end_lineno])
        else:
            files[path] = renamed(text, aliases) if aliases else text
    for folder in {Path(path).parent for path in files}:
        files[str(folder / "__init__.py")] = ""
    definitions = {}
    for path, text in files.items():
        for cls in ast.parse(text).body:
            if not isinstance(cls, ast.ClassDef):
                continue
            for method in cls.body:
                if isinstance(method, ast.FunctionDef):
                    body = "\n".join(text.splitlines()[method.body[0].lineno-1:method.end_lineno])
                    definitions[cls.name, method.name] = dict(path=path, line=method.lineno, name=method.name, body=body)
    return files, [definitions[c, aliases.get(m, m)] for _, c, m in requested], [r for r, _, _ in requested]


@contextmanager
def captured(files):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / "app"
        for path, text in files.items():
            file = root / path
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(text, encoding="utf-8")
        args = [HOST, "--root", root, "--cache", Path(tmp) / "cache", "--port", "0", "--workers", "2"]
        with subprocess.Popen(args, cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True) as child:
            try:
                for line in child.stderr:
                    match = re.search(r"Vizzi: (http://127\.0\.0\.1:\d+)", line)
                    if match:
                        break
                else:
                    raise RuntimeError("Release host did not start")
                origin = match[1]
                local = build_opener(ProxyHandler({}))
                start = Request(origin + "/api/workspace/start", b"{}", {"Content-Type":"application/json"})
                with local.open(start,timeout=10) as response:
                    response.read()
                for _ in range(300):
                    with local.open(origin + "/api/status", timeout=10) as response:
                        snapshot = json.load(response)["snapshot"]
                    if snapshot:
                        break
                    time.sleep(.05)
                if not snapshot:
                    raise RuntimeError("No completed capture")

                def read(by_declaration, detail=None, offset=0):
                    payload = dict(snapshot=snapshot, roots=[{"folder":"."}], by_declaration=by_declaration,
                                   detail=detail, offset=offset)
                    request = Request(origin + "/api/architecture/components", json.dumps(payload).encode(),
                                      {"Content-Type":"application/json"})
                    with local.open(request, timeout=10) as response:
                        return json.load(response)
                yield read
            finally:
                if child.poll() is None:
                    child.send_signal(signal.SIGINT)
                    try:
                        child.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        child.kill()


def facts(files, methods):
    locations = {(m["path"], m["line"], m["name"]): i for i, m in enumerate(methods)}
    with captured(files) as read:
        for expanded in (False, True):
            graph = read(expanded)
            ids = {}
            for index, group in enumerate(graph["groups"]):
                if not group["declarations"]:
                    continue
                offset = 0
                while offset is not None:
                    page = read(expanded, dict(kind="declarations", index=index), offset)
                    for row in page["items"]:
                        item = row["source"]
                        n = locations.get((item["path"], item["line"], item["name"]))
                        if n is None:
                            continue
                        if expanded:
                            ids[index] = n
                        else:
                            methods[n]["module"] = index
                    offset = page["next"]
        if len(ids) != len(methods) or not all("module" in m for m in methods):
            missing = [m["name"] for i, m in enumerate(methods) if i not in ids.values()]
            raise ValueError(f"Native declarations differ from sample: {missing}")
        return [(ids[e["from"]], ids[e["to"]], e["kind"]) for e in graph["edges"]
                if e["from"] in ids and e["to"] in ids]


def evaluate(source, variant):
    files, methods, reference = sample(source, variant)
    links = facts(files, methods)
    partitions = {
        "file": [m["path"] for m in methods],
        "package": [str(Path(m["path"]).parent) for m in methods],
        "module": [m["module"] for m in methods],
    }
    evidence = {}
    for strategy in ("calls","text","names"):
        partitions[strategy], evidence[strategy] = cluster(
            [(m["name"], m["body"]) for m in methods], links, strategy)
    for m in methods:
        del m["body"]
    return dict(source=methods, reference=reference, proposals=partitions, evidence=evidence)


def report(source, repeats):
    results = {}
    for variant in VARIANTS:
        runs = [evaluate(source, variant) for _ in range(repeats)]
        first = runs[0]
        results[variant] = first
        first["scores"] = {}
        for method, groups in first["proposals"].items():
            baseline = results["original"]["proposals"][method]
            first["scores"][method] = {
                **compare(first["reference"], groups),
                "changed_pairs": instability(baseline, groups),
                "repeat_changes": max(instability(groups,r["proposals"][method]) for r in runs),
            }
    return results


def describe(result, method):
    groups = defaultdict(list)
    for i, key in enumerate(result["proposals"][method]):
        groups[key].append(i)
    for n, (key, ids) in enumerate(groups.items(), start=1):
        labels = Counter(word for i in ids for word in sorted(words(result["source"][i]["name"])))
        label = labels.most_common(1)[0][0] if labels else "Unnamed"
        yield n, label, ids


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--repeats", type=int, default=3)
    args = parser.parse_args()
    if not 1 <= args.repeats <= 10:
        parser.error("Choose 1–10 runs")
    lib = Path(sysconfig.get_path("stdlib")) / "http"
    source = {f"http/{name}":(lib / name).read_text(encoding="utf-8") for name in ("server.py","client.py")}
    result = report(source,args.repeats)
    hashes = {k:hashlib.sha256(v.encode()).hexdigest() for k,v in source.items()}
    args.output.write_text(json.dumps(dict(python=platform.python_version(), files=hashes, repeats=args.repeats, results=result), indent=2))
    print("variant method groups moves correct false missed changed repeat")
    for variant, run in result.items():
        for name, row in run["scores"].items():
            print(variant,name,*row.values())
