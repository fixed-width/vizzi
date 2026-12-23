# Three ways an application can hide its internal structure

These are source checks for the [research on looking inside a service](../explanation/service-internals.md).
They give contributors concrete questions to try in a prototype. In December
2026 we followed selected declarations and calls by hand at the revisions
linked below. We did not run the applications, collect traces or evaluate a
recovery algorithm. Names used to summarise responsibilities are our interpretation.

## Two routes in one Rust module

**Question.** Does opening the Architecture map search the repository for
HTTP and gRPC operations?

At Vizzi revision `9445c17`, the [router][router] registers two API paths
beside each other. Both enter the same Rust source file. Expanding that file
by operation shows why the distinction matters.

```mermaid
flowchart LR
    subgraph T["server/service_map.rs"]
        L["load"]
        H["code"]
    end
    M["Map request"] -->|GET or POST| L
    C["Find code"] -->|GET| H
    L -->|uses| D["architecture::discover"]
    H -->|uses| F["operations::find"]
    D -->|selects| P["Compose or Kubernetes"]
    F -->|scans| X["Schemas, callers and handlers"]
```

The [map handler][load] for `/api/service-map` submits a closure that calls the
[discovery registry][registry]. The registry invokes the [selected provider][selection]
and validates its result. The [code handler][code] for `/api/service-map/code`
supplies folders, a host and a setting to the [operation search][find]. Both use
[the same worker helper][worker]. In the browser, [loading the map][open]
and [submitting the code search][submit] are separate actions.

The answer is **no** for this path. Collapsing the file gives one box with
two destinations. Expanding the map operation should highlight just its own
branch. The worker belongs in the supporting detail of both branches.
The diagram omits validation and error exits and makes no timing claim.

## Several responsibilities in one Go file

**Question.** How does Checkout handle payment and email failures, and
when does it try to publish an order?

OpenTelemetry Demo `a099e92e` registers a [checkout server][register].
The [PlaceOrder handler][order] and all three helpers below live in
`src/checkout/main.go`. The rows describe separate pieces of source evidence.

| Concern | What the caller does | What the helper does |
| --- | --- | --- |
| Payment | [Returns an error if charging fails][charge-call] | [Invokes the payment RPC][charge] |
| Confirmation | [Logs a warning if email fails][mail-call] | [Builds an HTTP POST for the confirmation endpoint][mail] |
| Publication | [Checks for a configured Kafka broker][event-call] | [Serialises the order, builds a message and attempts to enqueue it][event] |

One file or package box conceals all three differences. A useful close-up
can start at a function and expose the calls and conditions behind each
exit. It must also keep the [health methods][health] out of a trail that
starts at `PlaceOrder` unless there is evidence of a connection.

“Payment” here names an activity inside Checkout. The separately deployed
Payment service sits on the other side of the RPC. A call to the producer
does not establish that a subscriber received anything. See the
[cross-service evidence](service-map-evidence.md#opentelemetry-demo).

## A Python program with replaceable behaviour

**Question.** Which code runs a collected test item, and can a reader tell
which implementation will handle it from source alone?

In pytest 8.4.2 (`bfae4224`), the [default main routine][main] delegates to
the test loop through a hook. The [default loop][loop] can exit after
collection. Otherwise it asks the plugin manager to handle
`pytest_runtest_protocol` for each item.

The [hook specification][spec] stops dispatch on the first result other
than `None`. The [built-in implementation][runner] calls `runtestprotocol`
and returns `True`. The helper runs setup, conditionally runs the test and
then handles teardown. Other plugins may participate, including
[wrappers around the call](https://docs.pytest.org/en/stable/how-to/writing_hook_functions.html).

Show the hook call, the contract and the built-in implementation separately.
There is a direct call from the built-in implementation to its helper.
Selecting that implementation as the only target of the loop would require
more information about the active plugins. A reader should be able to start
at this hook without defining a network service.

## Implementation selection

For [S1](../plans/architecture-view.md#s1-choose-the-implementation-to-open),
we opened the Checkout role in the same OpenTelemetry Demo revision in
Chromium. The base Compose file alone supplied no folder suggestion.
Filtering **Targets** by `checkout` found `src/checkout/main.go` among 258
captured source files. After opening that file, filtering **Declarations**
by `PlaceOrder` opened the [handler][order]. Its Browse link carried the
capture, file version and line 192. We checked the preview at desktop and
phone widths without building the demo.

The [native fixtures](../../crates/vizzi-core/tests/implementation.rs) exercise
entry files for all 11 built-in analyzers, overlapping folders, declarations
in one file, incomplete syntax and paging. The [browser checks](../../experiments/browser/service-implementation.test.mjs)
also cover a standalone application, three roles sharing a Go command,
two Pods matching a Service, configuration changes, busy reads and capture
refreshes. A rejected deployment still allowed standalone selection.

With an empty analyzer registry, the picker retained Python and Rust files,
counted both as missing syntax and identified `__main__.py` by its filename.
In Chromium, two JavaScript functions with the same name on one line opened
at their respective byte columns after long multibyte comments. A non-UTF-8
entry file remained selectable and the picker explained why no preview
was available. A separate Python fixture used a 500,000-byte identifier.
Filtering by its suffix returned a 675-byte declaration page in the release
build, and selecting the shortened label opened the original source.

Two serial cargo-mutants runs passed their unmodified baselines. The
selection tests caught 64 mutations, and the provider tests caught 10.
Two replacements failed to compile because `Page` and `Relation` lack
`Default`. No mutations timed out. In each run, replacing `<` with `<=`
in a folder prefix search survived. These comparisons are equivalent here.
The prefix is empty or ends with a slash, and [document validation](../../crates/vizzi-core/src/model.rs)
rejects both as file paths. The runs focused on source selection, build
folder suggestions and the implementation relationship marker.

After the picker review, a third serial run passed its unmodified baseline
and caught all 25 selected mutations in source eligibility, filtering,
declaration positions and window handling. None timed out or failed to build.

## Component map

For [S2](../plans/architecture-view.md#s2-map-the-internal-components) we
opened Vizzi's own `crates/vizzi-core/src/architecture` folder in a local
release build. The map found ten Rust modules across ten files. Four files
reported incomplete call evidence. We expanded the Kubernetes module, opened
calls to possible peers and switched to the declaration view. We checked the
map in Chromium at 1,500 and 390 pixels wide.

The folder also demonstrates a limitation of name matching. A collection
call named `push` can match the same name on an unrelated local type.
**Show call candidates** controls these links. A count refers to written
sites, and the source preview lets readers check the receiver. A component
with incoming and outgoing links provides no proof of a path through it.

The [component fixtures](../../crates/vizzi-core/tests/implementation/components.rs)
check written references and candidate calls across all 11 analyzers,
including a Go package split across files. They cover a shared helper, cycles,
an isolate, ambiguous names, source-only files, repeated occurrences, paging
and cache invalidation. A matrix projection made before component selection
matched one made afterwards. The [browser checks](../../experiments/browser/service-implementation.test.mjs)
cover a standalone Python program, a Compose role and a Kubernetes Service
with a choice of workloads. A focused serial cargo-mutants run passed the
unmodified baseline and caught all 33 selected changes to grouping, scope,
call selection and relationship kinds. None timed out or failed to build.

The review fixtures check type counts against their detail pages for C,
C++, C# and Java. C++ candidates use the parsed terminal identifier even
after comments or a long qualifier. A second matching definition leaves the
call unresolved. Chromium followed a C# directive inside a conditional
namespace block, a Java annotation import, a Ruby reference to a file with
several groups and a top-level Ruby call into a module.

The focused review run passed its unmodified baseline. Tests caught 26 of
28 selected mutations. Reversing either the first-child or next-sibling
check in the directive walker caused a 23-second timeout. Neither timeout
counts as a caught mutation. No mutations survived or failed to build.

## Entry points and exits

For [S3](../plans/architecture-view.md#s3-locate-entry-points-and-exits)
we selected `crates/vizzi/src/server.rs` and
`crates/vizzi/src/server/service_map.rs` in Vizzi's own release build.
The **Handler registration** list showed separate locations for chained
routes, including three on a single line. In Chromium we followed
`GET /api/service-map/code` to the possible `code` target in the second
module. Selecting **Possible registered target** there returned to the
same route. The call inventory reported incomplete evidence for both
files. We checked the layout at 1,480 and 390 pixels wide.

The [native fixtures](../../crates/vizzi-core/tests/implementation/boundaries.rs)
exercise commands, function visibility, subscriptions, publication, data
access and address matching across all 11 analyzers. The [browser checks](../../experiments/browser/service-implementation.test.mjs)
include a non-HTTP worker, an unresolved callback, a hook contract with two
marked implementations, and competing same-name targets. A Compose test
distinguishes two settings for the same destination. A Kubernetes test
opens one of two selected workloads and follows its own address back to
the peer. A broker address with no publication produces no publication site.

These are syntax checks. Language conventions provide different evidence
for public functions, from explicit exports to a naming convention.
Registration and exit recognition depends on supported calls and markers.
For plugin hooks, `hookspec` and `hookimpl` markers share a name, optionally
supplied by a literal `specname`. Ordinary functions sharing that name
do not count as marked implementations. Name-based callback candidates
can include unrelated functions. Receivers, active plugins, data flow
through wrappers and deployment state require separate verification.

Two focused serial cargo-mutants runs passed their unmodified baselines.
The first caught all 32 selected mutations. The second caught 18 of 20.
One replacement used an invalid Rust let chain. The survivor introduced
duplicate reverse entries for local callbacks and hook declarations.
The strengthened tests caught it on a separate rerun with a passing
baseline. No mutations timed out.

The [review regressions](../../crates/vizzi-core/tests/implementation/boundaries/regressions.rs)
check declaration ownership through a 180-route chain, transparent callback
scopes, exact callee locations, safe labels and address shadowing. In the
release build, selecting the `router` declaration in `crates/vizzi/src/server.rs`
and selecting the entire file both yielded 110 handler registrations owned
by `router`. Both included `GET /api/service-map/code` on line 118. In
`server/companion.rs`, `GET` and `POST` on line 80 appeared separately.
Including the rest of that file exposed `view` and `edit` as their respective
possible targets.

Two serial review runs passed their unmodified baselines. The first caught
26 mutations in ownership, registration, visibility and address handling.
The second caught five more in parameter binding, nested writes and request
address extraction. Neither run had timeouts or build failures.

### Ruby visibility cost

We timed local component overview requests in the release build after the
source capture was ready. Each fixture contained one Ruby class with the
indicated number of empty public methods. We alternated folders to avoid
reusing the last projection and checked the entry count on each response.
The figures are medians of three requests per size in milliseconds.

| Methods | Scanning preceding siblings per method | Tracking visibility in source order |
| ---: | ---: | ---: |
| 1,000 | 502 | 9.4 |
| 2,000 | 2,037 | 17.4 |
| 4,000 | 8,512 | 36.2 |

These local timings include the HTTP round trip and JSON decoding. They
exclude workspace startup, capture and browser rendering.

## Operation trails

The [operation checks](../../crates/vizzi-core/tests/implementation/traces.rs)
follow a function through a helper to a published message across all 11
analyzers. Two Python handlers share a helper but call different subsystems.
The forward checks exclude the sibling's destination. The reverse checks
exclude callers of the shared helper on other paths. Inline callbacks
have separate bodies even when captured calls share the installer's owner.
The checks also exercise cycles, repeated calls, ambiguous registrations,
hook implementations, command entry, version mismatches and a two-step limit.

For [the mixed-language check](../../experiments/browser/architecture-operations.test.mjs)
a Go HTTP caller reaches one of two possible Rust handlers. Only one calls
the helper with the outbound RPCs. In Chromium we followed the first
operation to a Python handler, selected a sibling RPC from the earlier hop
and revisited the original pair with its pin. Starting at the downstream
end and choosing the unrelated HTTP handler left a gap. A Kubernetes
variant puts two workloads behind one Service. The selected workload
and its selector remain inspectable separately. These are synthetic
examples of static reachability. A matching route or RPC can still
refer to a different receiver in the running system.

We also selected Vizzi's `server.rs`, `server/service_map.rs` and
`vizzi-core/src/service_map/operations.rs` in a release build. The
`GET /api/service-map/code` registration on line 118 led to the
`code` candidate on line 175. Its trace reached the `find` call on line
211 and excluded the sibling `load` handler. Vizzi reported incomplete call
evidence and the trace reached 128 steps. A missing step in that
selection cannot rule out a call. These checks cover the source and
browser workflow. Reader speed and wrong turns still need a trial.

Architecture owns its choices in a live browser tab. A same-origin
channel carries capture coordinates, role labels and navigation requests.
We verified the Explore round trip by opening a helper, following a call,
finding three roles for the same source and returning to the selected
step. A separate check publishes four newer captures, verifies that a
fresh request for the old capture fails, then restores the last verified
excerpt from the earlier branch.

Focused mutation runs on the operation traversal used the implementation
test binary with the `traces` filter. Each unmodified baseline passed.
The initial run caught 23 of 26. We strengthened the distinction between
repeated calls and cycles. We also replaced a redundant guard with a
pattern matching the role and site together. Only inline callbacks could
reach the original guard, so forcing it to true had no effect.

The next run caught 36 of 38, including both cycle mutations. The two
survivors prompted checks that a hidden registration stops at its first
step and that an RPC starts at the exact handler declaration. The final
13 selected mutations, including both survivors, were caught. There were
no mutation timeouts or build failures. These overlapping runs sample
traversal and location behavior and do not cover the whole module.

Review regressions check that a source-local binding survives a matching
boundary heuristic, a C# command spans multiple top-level statements,
and JavaScript and TypeScript gRPC object properties retain their named,
ambiguous or inline targets. A separate run caught all 15 selected
mutations after a passing baseline, with no timeouts or build failures.
The browser checks cover clearing and restarting a trail, declaration
scope, variables-file changes, partial role results and navigation in
a sandboxed iframe with the VS Code webview's popup restrictions.

## Responsibility grouping

For [milestone 7](../plans/architecture-view.md#7-architectural-interpretation)
the product decision is **keep reader-defined groups**. Dependency clustering
alone combined too many unrelated tasks. Text and names helped on some
questions but broke up genuine groups and were sensitive to renaming.

### Manual view

The [native checks](../../crates/vizzi-core/tests/implementation/responsibilities.rs)
split two handlers in one file, combined each with logic in another folder
and put a repository in a shared group. Two written calls into that repository
remained two distinct sites. Tracing one handler reached the repository
without traversing the other handler. A declaration can override a file
default. A package import into a split Go package still points to the package.
The [cross-language cases](../../crates/vizzi-core/tests/implementation/components.rs)
exercised grouping across all eleven analyzers.

[Chromium](../../experiments/browser/architecture-responsibilities.test.mjs)
checked the same Browse link before and after regrouping, a retained
source preview, operation evidence, cancellation, paging, removal and
role isolation across Compose and Kubernetes. A refresh moved one
declaration and removed another. The editor required review of both
and kept the unchanged helper. We inspected the layout at 390 and
1,240 pixels wide.

Two overlapping serial mutation runs passed their unmodified baselines.
Of 46 selected mutations, 42 were caught, one failed to compile and three
survived. Tests for an earlier file version, a mismatched file and entity,
and the 512/513 final group boundary caught the survivors. That follow-up
caught 13 of 14 selected mutations. The same invalid change to a Rust
`let` chain failed to compile in both runs. There were no timeouts.
The initial filter excluded generated `Default::default` replacements.
These counts apply to the native regrouping module only.

The review cases split and merged callers and registrations, verified
file-level locations outside assigned declarations and distinguished a
unique Java type import from an ambiguous package match. Chromium compared
the exact source link before and after returning from a trace. The host
test opened a declarations page with 64 groups, 256 members and 128 peers
and rejected requests over 512 KiB.

### Held-out comparison

The [offline experiment](../../experiments/service-map/grouping/README.md)
used CPython 3.12.3's HTTP server and client, held out of the implementation
fixtures. We fixed one reference partition of 45 methods into seven tasks
before inspecting the scores. Of 990 unordered method pairs, 129 shared
a task. The moves column gives the fewest individual reassignments after
optimal group relabelling. It is a lower bound on correction work.

| Original source | Groups | Moves | Correct pairs | False pairs | Missed pairs |
| --- | ---: | ---: | ---: | ---: | ---: |
| File or native Python module | 2 | 29 | 129 | 411 | 0 |
| Containing package | 1 | 37 | 129 | 861 | 0 |
| Call components | 4 | 34 | 108 | 713 | 21 |
| Calls filtered by body text | 25 | 28 | 29 | 59 | 100 |
| Calls filtered by text or name | 21 | 29 | 40 | 108 | 89 |

All three fresh captures per layout gave the same memberships for each
strategy. Moving classes into separate modules across three folders changed
319 pair decisions for files and native modules, reducing their correction
count to nine. The containing package comparison changed 483 pair decisions
and required 23 moves. The call-based strategies were unchanged by layout.
Replacing method identifiers with opaque tokens changed 56 pair decisions
for the text strategy and 116 for text or name. Both then required 29
moves. File, package, module and unfiltered call membership survived renaming.

The call comparison includes unique-name candidates. Clustering uses
undirected connectivity, so a single uncertain call can merge two large
groups. A false pair counts two methods placed together despite different
reference tasks. It does not mean a new edge was added. This experiment
never writes a proposal into a product map. The reference is a judgement
on one application. It cannot establish performance across projects or
languages.

### Names and reader evidence

With the original 21 text-or-name groups held fixed, a common identifier
word gave three repeated labels, `send`, `head` and `read`. One Codex
naming pass on the six multi-member lists reduced this to one, `head`.
The 17-member group labelled “Server request handling and logging” still
included directory listing and CGI dispatch. Calling it “send” was
especially misleading because the name was also used for client data
transmission. A clearer title cannot repair this membership. These labels
were generated in the same development session with access to the example,
so the comparison is descriptive and unblinded.

Independent reader accuracy, time to evidence and actual correction effort
are **unmeasured**. The [trial controls](../../experiments/service-map/grouping/README.md#run-a-reader-trial)
record first-choice accuracy and elapsed time across repeat rounds. Review
mode exposes the joins and accepts explicit rejections. The scripted tests
of these controls are excluded from reader outcomes.

## Architecture and source navigation

The [navigation plan](../plans/architecture-and-source-navigation.md) uses
Docker’s Voting App at `63e9150` as a development example. In the initial
Chromium check, opening the worker’s `Main` in Explore showed eight of
23 written calls. Finding `UpdateVote`, call 20 in source order, took two
additional pages. In the revised workflow, **Explore Main** opened the
active task with the matching call visible at line 53. The caller stayed
beside the candidate definition at line 133. We returned to `worker` and
opened the existing task again.

A separate replay started with `GetIp` open in a different tab. Previously,
adding `OpenDbConnection` there removed the saved Main and UpdateVote
branch. The revised shelf retained one version with GetIp, Main and
UpdateVote and a recovered version with GetIp and OpenDbConnection.
The root Compose map supplied five startup rules and no address matches.
That example checks the explanation of unavailable trails. The existing
mixed-language operation fixtures check actual candidate hops.

[Browser regressions](../../experiments/browser/architecture-handoffs.test.mjs)
cover separate departures, embedded picker drafts, shared files, workload
identity and denied storage. They also check returning from the wider
repository, opening distinct references on one long line, and retrying a
failed Calls page. The unaided reader comparison remains open.

## Checks to carry into a reader trial

| Start | A useful answer includes | Mistake to record |
| --- | --- | --- |
| Vizzi map route | Both handlers, the shared worker and the separate code search | Reporting that opening the map runs both operations |
| Checkout payment | The local helper, external client call and caller's error path | Inferring identical failure handling for email or delivery to a consumer |
| pytest loop | The dispatch site, contract and a possible implementation | Reporting a guaranteed direct call to the built-in runner |

Use different names and layouts in automated fixtures. Reserve a fresh
application for the trial so that recognising these examples cannot count as
generalisation.

[router]: https://github.com/fixed-width/vizzi/blob/9445c17103495be5c4111ab910cf77412def79b0/crates/vizzi/src/server.rs#L105-L119
[load]: https://github.com/fixed-width/vizzi/blob/9445c17103495be5c4111ab910cf77412def79b0/crates/vizzi/src/server/service_map.rs#L25-L69
[registry]: https://github.com/fixed-width/vizzi/blob/9445c17103495be5c4111ab910cf77412def79b0/crates/vizzi-core/src/architecture.rs#L337-L379
[selection]: https://github.com/fixed-width/vizzi/blob/9445c17103495be5c4111ab910cf77412def79b0/crates/vizzi-core/src/architecture.rs#L419-L433
[code]: https://github.com/fixed-width/vizzi/blob/9445c17103495be5c4111ab910cf77412def79b0/crates/vizzi/src/server/service_map.rs#L132-L178
[find]: https://github.com/fixed-width/vizzi/blob/9445c17103495be5c4111ab910cf77412def79b0/crates/vizzi-core/src/service_map/operations.rs#L381-L421
[worker]: https://github.com/fixed-width/vizzi/blob/9445c17103495be5c4111ab910cf77412def79b0/crates/vizzi/src/server.rs#L264-L284
[open]: https://github.com/fixed-width/vizzi/blob/9445c17103495be5c4111ab910cf77412def79b0/crates/vizzi/web/service-map.js#L62-L87
[submit]: https://github.com/fixed-width/vizzi/blob/9445c17103495be5c4111ab910cf77412def79b0/crates/vizzi/web/service-operations.js#L47-L64
[register]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L150-L158
[order]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L192-L235
[charge-call]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L259-L272
[charge]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L503-L519
[mail-call]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L326-L335
[mail]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L522-L546
[event-call]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L337-L344
[event]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L594-L618
[health]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L184-L191
[main]: https://github.com/pytest-dev/pytest/blob/bfae4224fd554d3d7f2c277a4cc092b6ec6af3ae/src/_pytest/main.py#L339-L349
[loop]: https://github.com/pytest-dev/pytest/blob/bfae4224fd554d3d7f2c277a4cc092b6ec6af3ae/src/_pytest/main.py#L356-L372
[spec]: https://github.com/pytest-dev/pytest/blob/bfae4224fd554d3d7f2c277a4cc092b6ec6af3ae/src/_pytest/hookspec.py#L653-L685
[runner]: https://github.com/pytest-dev/pytest/blob/bfae4224fd554d3d7f2c277a4cc092b6ec6af3ae/src/_pytest/runner.py#L114-L147
