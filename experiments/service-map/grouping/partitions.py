"""Offline partition experiment. No labels or proposals enter the product."""
from collections import Counter, defaultdict
from itertools import combinations
from math import sqrt
import re


def corrections(reference, proposed):
    """Minimum member moves after a one-to-one relabelling, empty groups free."""
    bits = {name: 1 << i for i, name in enumerate(sorted(set(reference)))}
    if len(bits) > 12:
        raise ValueError("This exact comparison is for small reference partitions")
    overlap = defaultdict(Counter)
    for expected, group in zip(reference, proposed, strict=True):
        overlap[group][bits[expected]] += 1
    best = {0: 0}
    for counts in overlap.values():
        previous = best.copy()
        for used, kept in previous.items():
            for bit, hits in counts.items():
                if not used & bit:
                    best[used | bit] = max(best.get(used | bit, 0), kept + hits)
    return len(reference) - max(best.values())


def pairs(labels):
    return {(i, j) for i, j in combinations(range(len(labels)), 2) if labels[i] == labels[j]}


def compare(reference, proposed):
    truth, found = pairs(reference), pairs(proposed)
    return dict(groups=len(set(proposed)), moves=corrections(reference, proposed),
                true_pairs=len(found & truth), false_pairs=len(found - truth),
                missed_pairs=len(truth - found))


def instability(original, changed):
    return len(pairs(original) ^ pairs(changed))


def words(text):
    return set(re.findall(r"[a-z]{3,}", text.lower())) - {
        "self", "none", "for", "and", "the", "with", "del", "try", "else", "not",
        "def", "return", "raise", "from", "true", "false", "except", "this", "that",
    }


def cluster(members, links, method):
    """Components of a filtered call graph, retaining the basis of every join."""
    names = [words(name) for name, _ in members]
    bodies = [words(body) for _, body in members]
    parent = list(range(len(members)))
    evidence = []

    def root(i):
        while parent[i] != i:
            i = parent[i]
        return i

    for a, b, kind in links:
        if kind not in ("bound", "candidate") or a == b:
            continue
        common = bodies[a] & bodies[b]
        similarity = len(common) / sqrt(max(1, len(bodies[a]) * len(bodies[b])))
        tokens = names[a] & names[b]
        if kind == "bound" or method == "calls":
            reason = kind + " call"
        elif similarity >= 0.2:
            reason = f"candidate + text {similarity:.2f} ({', '.join(sorted(common)[:4])})"
        elif method == "names" and tokens:
            reason = "candidate + name " + ", ".join(sorted(tokens))
        else:
            continue
        first, second = sorted((root(a), root(b)))
        parent[second] = first
        evidence.append((a, b, reason))
    return [root(i) for i in range(len(members))], evidence
