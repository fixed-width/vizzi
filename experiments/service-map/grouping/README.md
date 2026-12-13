# Evaluate responsibility grouping

Use this contributor experiment to compare proposed partitions and run
reader trials. See the [recorded results](../../../docs/development/service-internals-evidence.md#responsibility-grouping)
and [product decision](../../../docs/plans/architecture-view.md#s6-evaluate-automatic-grouping-before-adopting-it).
Suggestions stay in the experiment. Each new Architecture map starts with
the structural view.

## Repeat the automated comparison

Use the repository root, the release host and a Python 3.12 installation
with the standard library sources. These commands require local sockets.
The experiment reads the installed HTTP modules as text, writes temporary
fixtures and starts a fresh Vizzi capture per run. It never runs the
captured application.

```sh
cargo build --locked --release -p vizzi
study=experiments/service-map/grouping
python3 -B -m unittest discover -s "$study"
python3 -B "$study/evaluate.py" --repeats 3 --output /tmp/grouping.json
python3 -B "$study/trial.py" /tmp/grouping.json --mode review --record /tmp/decisions.json
```

Review lists each proposed member, the path and line of its declaration
and the evidence for each join. Reject a group with Return or accept it
with `y`. This creates a separate record. Nothing writes back to the map.

The [sample](evaluate.py) specifies seven reading tasks over 45 methods
in Python's HTTP server and client. Reference membership is one analyst's
classification. The comparison uses the induced subgraph of these methods.
Classes and other declarations still participate in native resolution.
A release host supplies the structural groups and the calls projected by
declaration. The experiment checks the source coordinates before scoring.

- `original` keeps both files. `layout` moves each class to a separate
  module across three folders and preserves its body. `renamed` replaces
  matching identifier tokens with opaque names throughout both files.
  The variants are syntax inputs. We do not claim equivalent executables.
- `file`, `package` and `module` use the source path, containing Python
  package and Vizzi's structural groups respectively.
- `calls` takes undirected connected components of captured calls, including
  unique-name candidates. It ignores unresolved calls. `text` keeps bound
  calls and requires candidate endpoints to have at least 0.2 cosine
  similarity between binary word vectors from their bodies. `names` also
  accepts a candidate with a shared identifier word. The threshold and
  [token filter](partitions.py) were fixed before the comparison.
- A correct pair shares a group in both the proposal and the reference.
  A false pair shares only the proposed group. A missed pair shares only
  the reference group. These counts describe membership, not call accuracy.
  Changes count pairs switching between together and apart. Each repeated
  run compares against the first run of its variant.
- Corrections are the fewest individual member moves after assigning
  group labels one-to-one for maximum overlap. Unmatched groups require
  moving their members. This lower bound ignores time spent inspecting
  proposals, naming groups and creating empty groups.

## Compare names independently

```sh
python3 -B "$study/trial.py" /tmp/grouping.json --naming word
python3 -B "$study/trial.py" /tmp/grouping.json --naming sample
```

Both commands use the original `names` partition. A frequent identifier
word provides a simple label. The sample substitutes recorded Codex labels
for multi-member groups only, matching exact lists of method names. It
requires the same sample. The audit reports duplicate labels and groups
spanning more than one reference task. No model service or model weights
are needed. Labels cannot change the proposal.

## Run a reader trial

Keep the answer key and audit out of sight. Use a different record path
for each round. Pair an unfamiliar reader with a facilitator who can start
the trial without displaying the report.

```sh
python3 -B "$study/trial.py" /tmp/grouping.json --mode trial \
  --variant original --method names --naming word --seed 41 --record /tmp/round1.json
```

The reader chooses a first group to inspect for each of seven questions.
An empty answer counts as an abstention and is scored as incorrect. The
record contains first-choice hits, elapsed seconds and the input digests.
Repeat with different seeds to vary question and group order. Counterbalance
which method each reader sees first and separate first exposure from
repeated trials. Hold membership fixed when comparing labels.

Report first-choice accuracy alongside group sizes. Selecting the sole
package could trivially score seven hits without locating any method.
Use the review mode separately to record rejected suggestions, then have
readers locate actual declarations in Architecture. Record corrections,
misleading names, wrong turns and time to supporting evidence. Never treat
scripted fixture answers or pair counts as human comprehension results.
