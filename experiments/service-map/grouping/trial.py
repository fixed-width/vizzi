"""Run a local, opt-in reader trial. Scoring never changes a Vizzi workspace."""
import argparse
from collections import Counter
import json
from pathlib import Path
import random
from time import monotonic

from evaluate import describe, METHODS, SAMPLE, VARIANTS

# One Codex naming pass on the six non-singleton proposals for the original
# input. Use only for these exact method lists, independently of partitioning.
SAMPLE_NAMES = {
    "handle handle_one_request parse_request handle_expect_100 send_error send_response send_response_only send_header version_string date_time_string log_request log_error log_message log_date_time_string send_head list_directory run_cgi": "Server request handling and logging",
    "end_headers flush_headers": "Finish response headers",
    "send _send_output": "Transmit client data",
    "putrequest request _send_request": "Build client requests",
    "_read_status begin": "Parse response status",
    "read _safe_read _read_chunked _get_chunk_left": "Read response bodies",
}

TASKS = {
    "parse_request": "Where is the incoming request line decoded?",
    "send_error": "Where does the server construct an error reply?",
    "log_message": "Which group writes server log messages?",
    "list_directory": "Where does the file server create a directory listing?",
    "run_cgi": "Where can the server run a CGI program?",
    "putrequest": "Where does the client construct the start of a request?",
    "_read_chunked": "Where does the client handle chunked body data?",
}


def candidates(result, method, naming):
    groups = []
    for number, word, ids in describe(result, method):
        names = " ".join(result["source"][i]["name"] for i in ids)
        if method in ("file", "package", "module"):
            path = result["source"][ids[0]]["path"]
            word = path.rsplit("/", 1)[0] if method == "package" else path
        if naming == "sample" and len(ids) > 1:
            word = SAMPLE_NAMES[names]
        groups.append((number, word, ids))
    return groups


def inspect(result, method, groups):
    decisions = []
    for number, label, ids in groups:
        print(f"\n{number}. {label}")
        for i in ids:
            item = result["source"][i]
            print(f"  {i+1}. {item['name']}  {item['path']}  line {item['line']}")
        for a, b, reason in result["evidence"].get(method, []):
            if a in ids:
                print(f"  {a+1} → {b+1}  {reason}")
        if method in ("file", "package", "module"):
            print(f"  Same {method}")
        elif len(ids) == 1:
            print("  No qualifying link in this sample")
        accept = input("Keep this proposal? [y/N] ").strip().lower() == "y"
        decisions.append({"group":number, "accepted":accept})
    return decisions


def trial(groups, seed):
    # Do not expose the expected answers, declaration lists or scores mid-trial.
    numbered = list(groups)
    rng = random.Random(seed)
    rng.shuffle(numbered)
    tasks = list(TASKS.items())
    rng.shuffle(tasks)
    answers = []
    methods = [name for _, _, block in SAMPLE for name in block.split()]
    for method, question in tasks:
        for i, (_, label, _) in enumerate(numbered, 1):
            print(f"{i:2}. {label}")
        print(question)
        start = monotonic()
        choice = input("First group to inspect, or Return to abstain: ").strip()
        elapsed = round(monotonic() - start, 2)
        selected = int(choice) if choice.isdecimal() else 0
        group, _, ids = numbered[selected-1] if 1 <= selected <= len(groups) else (None, "", [])
        answers.append(dict(task=method, seconds=elapsed, choice=group, correct=methods.index(method) in ids))
    return answers


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("report", type=Path)
    parser.add_argument("--variant", choices=VARIANTS, default="original")
    parser.add_argument("--method", choices=METHODS, default="names")
    parser.add_argument("--naming", choices=("word", "sample"), default="word")
    parser.add_argument("--seed", type=int, default=0)
    parser.add_argument("--mode", choices=("audit", "review", "trial"), default="audit")
    parser.add_argument("--record", type=Path)
    args = parser.parse_args()
    if args.naming == "sample" and (args.method != "names" or args.variant != "original"):
        parser.error("Sample names are only available for the original names partition")
    data = json.loads(args.report.read_text())
    result = data["results"][args.variant]
    groups = candidates(result,args.method,args.naming)
    if args.mode == "audit":
        counts = Counter(label for _,label,_ in groups)
        for n, label, ids in groups:
            roles = set(result["reference"][i] for i in ids)
            print(n, label, len(ids), "mixed" if len(roles)>1 else "", "duplicate" if counts[label]>1 else "")
    else:
        if not args.record or args.record.exists():
            parser.error("Provide a new --record filename")
        entries = inspect(result,args.method,groups) if args.mode == "review" else trial(groups,args.seed)
        with args.record.open("x") as output:
            json.dump(dict(mode=args.mode,variant=args.variant,method=args.method,seed=args.seed,
                           naming=args.naming,files=data["files"],entries=entries),output,indent=2)
        if args.mode == "trial":
            print(sum(item["correct"] for item in entries), "of", len(entries), "first choices correct")
