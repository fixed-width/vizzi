# Local host API reference

The [investigation API](../companion/API.md) adds question/evidence state and explicit
verified editor handoff. `/investigate` opens Saved locations without activating source
indexing. `/` and `/browse` open Browse. `/compare` opens Compare.

The [comparison API](COMPARISON_API.md) adds separate lifecycle/status/SSE and bounded
token/side/version-bound review queries. [Task-driven startup](STARTUP_PRODUCT.md)
keeps the HTTP live index dormant until exploration or explicit activation requests it.

Bulk views and pinned source use schema **2**. Browser summary views use schema **3**,
and pinned document windows use schema **1**; see [WINDOWS.md](WINDOWS.md).
Status and notification envelopes remain
schema **1**. These prototype contracts are independent of Git. Identities are opaque
strings. HTTP responses disable caching. The host serves `/`, `/app.js`, `/controller.js`, `/navigation.js`,
`/presentation.js`, `/camera.js`, `/splitter.js`, `/updates.js`, `/startup.js`, `/source-description.js`, `/outline.js`, `/windows.js`, `/inspector.js`, and `/app.css` without external assets.

| Request | Parameters | Response |
| --- | --- | --- |
| `GET /api/status` | None | Workspace name, generation, snapshot, readiness, foreground pending flag, measurements, recovery metadata, refresh error, observation mode |
| `POST /api/workspace/start` | JSON `{}` | Activate live indexing or retry an initial failure; **202** with current status |
| `GET /api/view` | Optional `snapshot`, `file`, `entity`, `filter`, `limit`, `directory`, `offset` | One snapshot's bounded overview, selection, captured source, and outlines |
| `GET /api/matches` | Required `snapshot`. Optional `filter`, `search_directory`, `types`, `search_regex`, `search_case_sensitive`, and `results_offset` | Schema 1 with `snapshot` and the same ranked `matches` page as the linked view |
| `GET /api/window` | Required `snapshot`, `file`, `version`; optional source/outline ranges | Bounded text fragments, declaration page, and logical cursor from that exact pin |
| `GET /api/source` | Required `snapshot`, `file` | Captured source from the requested retained observation |
| `GET /api/architecture/availability` | Required `snapshot` | Capture ID and whether automatic selection can show a cross-participant connection |
| `GET /api/service-map` | Required `snapshot`, optional `provider`, `scope`, `overlay` and `projection` | Provider metadata, available scopes, selected graph, compact index or diagnostic |
| `POST /api/service-map` | Same query with explicit scope, raw UTF-8 dotenv body up to 256 KiB | Configurable providers only, using request-local bindings |
| `GET /api/service-map/code` | Required `snapshot`, `from_root`, `to_root`, `host` and `setting` | Candidate operations, captured source locations and independent client, server and schema coverage |
| `GET /api/architecture/systems` | Required `snapshot`, optional `filter`, `offset`, `provider` and a `scope` within that provider | Metadata for up to 64 systems or their input documents |
| `POST /api/architecture/page` | JSON with `snapshot`, explicit `provider`, `scope` and `detail`. Optional `overlay` and transient `bindings` | Group counts, directed pairs or source occurrences |
| `POST /api/architecture/relationships` | Same configuration, `detail` and optional `roots` mapping role IDs to source folders | Operation evidence, possible callers or broker-scoped message channels |
| `POST /api/architecture/sources` | JSON with required `snapshot` and `kind`, optional `filter`, `roots` and `offset` | One page of captured implementation choices and syntax coverage |
| `POST /api/architecture/components` | JSON with required `snapshot` and `roots`, optional `peers`, `by_declaration`, `detail` and `offset` | Component groups, evidence pages, operation traces and associated locations |
| `GET /api/events` | None; `Last-Event-ID` does not request replay | Latest-state `workspace` events over SSE, followed by changes |

The [Architecture view](../how-to/inspect-services.md) at `/architecture` uses the
same retained snapshot and source windows as Browse. The previous
`/dependencies/services` path serves the same page. Send `provider=auto` to
look for a connection across the [discovery providers](../development/architecture-discovery.md),
or choose `compose`, `kubernetes`, `backstage` or `source` explicitly.
Automatic selection tries up to four scopes per method and keeps the first
available input if no graph connects distinct participants. Entry files are
available through the sources endpoint. The `programs` provider was removed. The response gives
`providers` with relationship definitions and capabilities, the active
`provider`, its `scopes` and the `selected` and optional `overlay` scopes.
Use their opaque `id` values for subsequent requests. Unknown providers or
scopes return **404**. Unsupported configuration returns **400**. An expired
snapshot returns **409**. A rejected input preserves the inventory and returns
`error` with `map: null`.

The header checks `/api/architecture/availability` after a workspace
capture is available. The response contains only `snapshot` and the
boolean `available`. The check uses automatic selection with the adaptive
limits and no overlay or temporary bindings. A self-reference or an
inventory of isolated declarations alone gives false. Expired or unknown
captures return **409** even when a result was cached. Concurrent requests
share the per-host check. The cache retains the latest successful capture
ID and boolean only. Compare observes live workspace status independently
of comparison events and does not start indexing for navigation.

Systems inventory searches method and scope labels. A `provider` alone
restricts the search to one method. It returns `snapshot`,
`items`, `total` and `next`. Offsets are zero-based and null `next` ends the
list. Each system gives the `provider` and `scope` IDs, display names
`method` and `label`, and an `inputs` count. Supplying both IDs instead
lists input paths, file IDs and versions. This request reads no manifest
contents and has no bindings parameter.

The `workspace` identifier scopes reader groups to the source root across captures.
With an explicit provider, `projection=adaptive` returns the usual `map`
up to 512 nodes and 4,096 references. Above either threshold it returns
`map: null` and an `index` with a keyed `nodes` inventory, distinct directed
`pairs` count, `references` count, `omissions` and `unresolved`. Each entry
gives its kind, label, context, incoming and outgoing reference counts,
and `connections`, the number of distinct directed pairs involving that
entry. Nodes with implementation candidates carry `has_workloads: true`. A self-reference contributes one pair. Opposite directions count
separately.
`projection=compact` requests this form even for a small map. The optional
`grouping` names the declared basis for grouping node contexts.
When a Compose overlay is active, both projections include a `layer`
on each node (`base`, `overlay` or `both`). A shared node retains the base
source and provides the overlay declaration in its supporting evidence.
An effective link supplied by the overlay carries `overlay: true`.
It also carries `also_in_base: true` when it repeats a base prerequisite
or replaces an address setting that resolved to the same service. The
link retains one effective source and the earlier location in its evidence.
This applies to full maps and paged references.
Both modes reject graphs over 4,096 nodes or 32,768 references. Omitting
`projection` preserves the original full-response limits.

Each page request repeats the exact configuration, including the UTF-8
variables text in `bindings` when used. The host admits at most 256 KiB
of bindings and 5 MiB of JSON. It pins the requested snapshot again,
reprojects the selection and returns `snapshot`, `provider`, `scope`,
`overlay`, `items`, `total` and `next`. The browser cancels superseded
requests and checks these identities before applying the result.
Optional `detail.filter` selects a relationship kind, `hidden` excludes
participant IDs and `offset` selects a page.

| `detail.kind` | Selection and result |
| --- | --- |
| `groups` | Supply `groups`, a map from visible IDs to local group numbers. Up to 64 ordered group pairs give distinct `pairs` and occurrence `count`. |
| `pairs` | Optional `focus` with `direction` of `in`, `out` or `both`, or `groups` with `between` set to two group numbers. Up to 64 directed pairs give `from`, `to` and `count`. The focused `node` includes its declaration. |
| `source_links` | Supply `links` keyed by up to 4,096 participant IDs. Each has a `declaration` file ID and 1–16 `roots` as in the source query. The `items` object contains only complete selections revalidated in this capture. Roles with implementation candidates must be linked on the workload. |
| `implementations` | Required `focus`. Returns up to 32 outgoing links to distinct implementation candidates, with `previous` and `next` offsets. Only provider relations marked `implementation` qualify. Display filters, groups and hidden IDs do not narrow this selection. |
| `references` | Supply `from` and `to` participant IDs. Up to 32 written links include endpoint evidence, with both declarations outside the array. Optional `locate` with `path`, `kind` and `label` selects the page containing a unique match. The actual `offset` and nullable `selected` index are absolute. |

With an explicit provider (including `auto`), `coverage` is a top-level object
keyed by stable reason code. Each group contains a fixed `label`, a suggested
`action`, a total `count` and up to eight distinct `locations`. Locations
carry `file`, `version`, `path` and a one-based `line` or `null` for a whole
file. For `non_address` the location also gives the environment variable name
in `setting`. A reason concerning only transient bindings has no source location.
Groups never include submitted binding values or raw source text.

The Architecture badge excludes `non_address` from its skipped count.
The response retains those entries for troubleshooting.

On success the counts explain `map.omissions`, including the subset
`map.unresolved`. Compose counts failed setting expansion in that subset.
Kubernetes includes unavailable environment references and unmatched
selectors and addresses. Catalogue discovery counts missing entity
references. Source discovery counts unmatched or ambiguous HTTP destinations. Rejected selections can return reasons alongside `error` without
a graph. An empty inventory has no reason groups. Hiding nodes and filtering
relationships in the browser do not change discovery coverage.

Implementation queries accept `folders`, `targets`, `files` or `declarations`
as `kind`. Omitted or empty `roots` search all captured implementation source.
Supply up to 16 choices as `{"folder":"src"}` (use `.` for the workspace)
or `{"file":"…","version":"…"}` with an optional declaration `entity` ID.
The union counts each file once. A declaration root selects just that
declaration, with the containing file available for context. Targets include
Browse landmarks, signatures with partially parsed bodies and explicit
Cargo and npm binary paths. Set `include_support` to true to include
test, example and tool paths. `hidden_support` counts those excluded by the
path hint. `target_omissions` reports skipped manifest inputs and paths. The case-insensitive
substring filter matches paths and declaration names and accepts up to 256
UTF-8 bytes. An invalid selection gives **400**, an expired capture **409**.

Each page returns `snapshot`, `files`, `partial` and `unavailable` file counts
before filtering, the filtered `matching` count, up to 32 `items` and offsets
`previous` (zero at the start) and `next` (null at the end). Captured source
with no registered analyzer contributes to `files` and `unavailable`.
Files and targets include `encoding` and a starting `line`, null for
unsupported text. Targets use the entry location where known and otherwise
start at line 1. An optional `purpose` identifies a path hint. Target
`evidence` lists up to 16 manifest sites for a file.

Declarations carry the one-based `line` and zero-based UTF-8 byte `column`
of the name, falling back to the declaration span start. The picker uses
[`prefer_full_line`](WINDOWS.md#pinned-windows) to preserve short lines and
start long fragments at that column. Display names and kinds use the outline
limits of 128 and 32 UTF-8 bytes with `name_truncated` and `kind_truncated`
flags. Filtering uses the complete name. Selection uses `entity`.
The one-based `declaration_line` is the start of the declaration used
to open a function in Explore. Its name can start on a later line.

Component queries require 1–16 explicit source roots in the same format.
The default grouping uses captured module identities with a file fallback.
`by_declaration: true` separates declarations and omits file-level imports.
Both return `snapshot`, `by_declaration`, `groups`, `edges` and `coverage`.
Group counts cover files, declarations and the subset of declared types
and interfaces. Each edge has a kind, explanation, count, source group
index `from` and destination group index `to`. A null destination keeps
unmatched evidence accessible.

For reader-defined grouping, omit `by_declaration` and pass
`responsibilities`, an array of up to 64 objects. Each contains a distinct
`name` (up to 128 UTF-8 bytes), optional `shared` boolean and nonempty
`members`. Members are versioned file roots with an optional declaration
`entity`. Across the array, supply up to 256 unique members. The enclosing
implementation must include each member. Declaration-only roots cannot
assign an entire file. An explicit declaration overrides a file selection.
Unknown, stale or duplicate assignments return **400**. Omission or an
empty array requests the original grouping. The component route accepts a
JSON body up to 512 KiB so a detail query can repeat the full membership
plan, selected roots and peer settings. Larger requests return **413**.

The returned groups use `basis` values `responsibility` and `shared` for
reader groups. Unassigned sites retain their structural context. Group
file counts include contributing files and can overlap. Regrouping retains
the resolved sites, call bindings and alternatives. Cross-group exits and
reverse registration entries use the projected endpoints. A line lookup
outside declarations uses the default owner of the file. A unique Java
type import retains its target declaration. Reader groups are included in the projection cache
key and must be repeated for all detail and operation requests.

To check an earlier selection against the current roots, request
`detail.kind = "review"` with `detail.members` in the same format. The reply
contains the current `snapshot` and one `items` entry per input in order.
Each is a current file or declaration item for the exact file and entity
identity, or null for a missing or out-of-scope member. This lookup alone
never applies an assignment. Compare the returned versions before reuse.

Repeat the same capture, roots and grouping with
`"detail":{"kind":"declarations","index":0}` to inspect the first group.
`files`, `declarations` and `types` use zero-based group indices.
`occurrences` uses a zero-based edge index. These indices apply only to
that projection. Each page returns up to 32 `items` with a `source` and an
optional call `target`, plus `matching`, `previous`, `next` and `snapshot`.
Source coordinates work with the same pinned windows as the picker.

Each group also reports `entries` and `exits`. Use `"detail":{"kind":"entries"}`
or `"detail":{"kind":"exits"}` for the entire selection. Set `detail.index`
to a group index to narrow the list. Optional `detail.category` filters the
page by evidence kind. For exits, `"category":"interactions"` combines
`network`, `publication` and `data_access` before paging. Use `call` for
the remaining call sites. The `categories` object gives counts before category
filtering and is absent when there are no results. An entry page includes
the selection’s `coverage` so a caller can detect a partial scan without
requesting the diagram. A command with an owning declaration supplies that
declaration in `item.target`. A file-level command can have a null target.

For these pages, `item.boundary` gives `group` and the zero-based `index`
within that group's unfiltered entries or exits, plus kind, explanation,
`targets`, the number of `additional` matches and `peers`. Each target
includes its own source and role. The maximum is eight targets per site.
Optional `boundary.owner` is the containing declaration’s display name.
Use the original group and index to trace a site even when names repeat.
The projection admits up to 131,072 entry and exit records in total.
`coverage.boundaries_limited` counts unavailable scans and a reached record
limit. Syntax scans share the byte allowances below with import discovery.

The optional top-level `peers` array accepts up to 128 ordered
`{"host":"…","setting":"…"}` pairs from the selected role's outgoing
`lookup` records. Repeat the same list on every detail request. The cache
key includes these pairs. Network evidence returns only matching array
indices in `boundary.peers`. The browser retains the original link, provider
identity and configuration, including which occurrence supplied the address.
No variables file is sent to the component endpoint.

Use `detail.kind = "operation"` to follow calls in one projection. Set
`direction` to `outgoing` or `incoming`. Optional `candidates` defaults to
true and `limit` defaults to 128 steps, clamped to 1–128. The `start`
object accepts these coordinates.

| `start.kind` | Fields |
| --- | --- |
| `entries` | `group`, `index` and optional zero-based `choice` in the boundary's targets |
| `exits` | `group` and `index` from the boundary |
| `declaration` | `file`, `version`, `entity` from the selected implementation |
| `server`, `client` | `file`, `version`, `line`, `column` from the corresponding code candidate |

The reply includes `snapshot`, `by_declaration`, `direction`, `steps`,
`limited` for a truncated trace and `incomplete` for missing or partial
input evidence. Each step has a zero-based `parent` (null at the start),
`kind`, group indices `from` and optional `to`, a written `source`,
optional declaration `target` in the traversal direction, up to eight
`alternatives`, an `additional` count and `peers` indices. The flags
`cycle`, `joined` and `gap` distinguish a return to an ancestor, an
already expanded branch and an unsupported continuation. A trace follows
individual calls even when both ends belong to one group. The order is
for display and does not describe runtime execution.

Use `detail.kind = "locations"` with `file`, `version` and an optional
`entity` or one-based `line` with optional zero-based UTF-8 byte `column`.
The reply has `snapshot` and matching `items` with `group`, `label`, `root`
and `source`. The browser queries the selected roots and associates each
result with all roles using that selection in the current configuration.

The map accepts up to 1,024 files, 1,024 groups, 16,384 declarations,
4,096 typed edges and 131,072 occurrences. Invalid or oversized selections
and unknown indices return **400**. Expired captures return **409**.
Import scans use resident source up to 256 KiB per file, 8 MiB in total
and 128 references per file. C# directives inside namespaces and conditional
branches share that file limit. The map shows written occurrences without
evaluating preprocessor conditions. Coverage reports missing or incomplete
syntax, limited call evidence and limited import scans separately.

`map.nodes` associates local IDs with a kind, display label, optional context,
source site, optional source folder and `root_reason` describing its basis.
A node with `suggest_file: true` suggests its exact captured file for
implementation selection. Nodes and links can include `evidence`, a list
of additional declarations with a static `label` and versioned `site`.
For a Compose setting, `source` identifies the effective entry. Other sites
include inheritance references and superseded settings. For Kubernetes,
`source` identifies the environment reference and a ConfigMap data key
can supply additional evidence. Associations between selections are
tab-local reader state and never enter this projection.

Relationship definitions with `implementation: true` identify possible
implementation roles at the destination. `map.links` contains individual
relationships with `from`, `to`, `kind`, `label`, `source` and an optional
`target` site. Only links with `lookup` provide a host and setting for code
search. The browser never derives either from a graph ID. A source-matched
link can instead supply `operation.client` and `operation.server` with
versioned source sites and byte columns. The matched route supplies the
label. An adaptive index includes `connected` and `searchable` flags for
cross-participant references and configured address lookups, respectively.

Omitting `provider` retains the original Compose response and accepts `file`
as an alias for `scope`. Without a file ID, the host
prefers a conventional root Compose file, then path order. An overlay requires
an explicit, distinct base file from the same capture. A missing capture gives
**409** and a file outside the Compose inventory gives **404**. An empty inventory
has no selection. Parse and size errors leave the inventory available with
`map: null`. In a map, `services` associates names with one-based declaration lines.
Each link gives `from`, `to`, `line` and `setting`. A null setting denotes
`depends_on`. A link's `overlay` flag selects the descriptor that supplied its
reference. The legacy format counts links originating outside those two
files as omissions because it has no field for a third input. The original
declaration stays bound to the base file except for
names in `overlay_services`. Address references carry the environment key,
`variable_lines` and `used_default`. No variable values are returned. The
browser requests Compose text separately when the reader selects evidence.
`unresolved` counts settings with unavailable values within `omissions`.

`source_roots` suggests directories containing captured implementation files.
Local build paths use the primary descriptor directory or the inherited
definition’s directory. Dockerfile paths are relative to the build context. The original `GET /api/service-map/code` accepts workspace-relative
folders or `.`, a service key and an environment key. It does not receive the
variables file. Results include one `snapshot`, `matches`, a `limited` flag and
`client`, `server` and `schemas` counts. Each candidate supplies `operation`,
`client`, `server`, optional `binding` and optional `contract` sites. Sites
bind a file ID, path, version and one-based line for the window reader.
Client, server and RPC contract sites also carry the zero-based UTF-8 byte `column`
to distinguish operations on the same line.

The Architecture browser uses `POST /api/architecture/relationships`. It
accepts up to 5 MiB of JSON with the same configuration as the page endpoint,
including the optional overlay and up to 256 KiB of transient variables. It
reprojects the selection before searching. Each reply repeats `snapshot`,
`provider`, `scope`, `overlay` and the graph's `omissions` count. A missing
participant or address returns **404**, an invalid folder **400** and an
expired capture **409**.

| `detail.kind` | Selection and result |
| --- | --- |
| `code` | Supply `from`, `to`, `setting`, `from_root`, `to_root` and an optional written `site`. Returns candidate operations with configuration and routing evidence. |
| `callers` | Supply the role ID `target`. Optional `site` selects a handler or contract by `file`, `version`, `line` and optional `column`. Each match has an address, participant IDs, optional selector, search folders and candidate. `searched` and `probes` give direct and gateway coverage. `reused`, `unmapped`, `limited` and `partial` describe the search. |
| `messages` | Each item in `channels` gives the `broker`, `topic`, broker `declaration`, `publishers` and `subscribers`. Each participant has a role, call site, topic site, binding, address and optional message contract or consumer group evidence. `coverage`, `schemas`, `gaps`, `unmapped` and `limited` describe omissions. |

Candidates have `evidence` entries with a `kind` and `site`, per-candidate
`gaps` and an `ambiguous` flag. A forwarded candidate includes the backend
role ID in `receiver` and the actual folder searched in `receiver_root`.
Keep the original gateway folder for reverse searches and use the backend
folder when tracing the handler.
Search-level `gaps` carry locations for unresolved expressions. Each client,
server and schema scan admits up to 128 files, 4 MiB total and 256 KiB per
file. Each `pathRewrite` object supplies up to 32 entries. Further entries
set `limited`. A search considers up to 32 configured backends within
the same server scan budget. A reverse lookup checks up to 16 addresses
and returns up to 64 candidates. Message discovery shares one scan across
the selected role folders and retains up to 512 publication and subscription sites.

With `find=true`, a nonempty `filter` searches file paths and lexical declaration
names. The response includes a ranked `matches` page and map files from the same
observation. `search_directory` narrows both projections to a subtree. The map
uses `offset`, the ranked list uses `results_offset`, and `reveal_match=true`
selects the map page containing the requested file. A match-only request returns **409**
when its snapshot has expired.

`readiness` is an additive status-schema-1 field, derived in this order:

| Value | Condition |
| --- | --- |
| `ready` | A completed snapshot exists, including an empty observation. |
| `initializing` | No snapshot exists and an initial attempt is pending. |
| `failed` | No snapshot exists and the completed initial attempt failed. |
| `not_started` | No snapshot, pending attempt or error exists. |

Refreshes and failures retain `ready` when a previous snapshot is available. The
pending/error fields describe those attempts independently. Before initial publication,
snapshot and measurements are null. GETs and subscriptions never activate live indexing.
Review has its own lifecycle and does not require a live publication.

The host-aware activation endpoint requires a JSON content type, denies unknown fields
and limits the body to 1 KiB (**415**, **422** and **413** respectively). Repeated
activation while pending or ready does not restart work. The response disables caching
and content sniffing; completion is reported through status/SSE. Application-only router
constructors omit activation. Native `Host::prepare`/`activate` expose the same lifecycle;
existing eager constructors, `--once` and `--stdio` retain initial capture on startup.

By default, `filter` is a case-insensitive path substring. `limit` defaults to 2,000 and is clamped
to 1–2,000. `total` counts all discovered supported source files; `matching` counts matches before
limiting. The view includes world-space tile rectangles, directory cards (`path`, `x`, `y`, `width`, `height`), and overall height. Cards are
packed deterministically across shelves sized from total tile/card area.

`directory` opts into paged browsing when the snapshot exceeds 2,000 files. Use `.`
for the root. The optional `browse` object identifies the resolved directory, full
file count, total entries, actual offset, page size, directory cards with subtree
counts, and captured landmarks. READMEs and manifests belong to the current directory.
Entry-point landmarks cover its full subtree. A landmark has a file ID,
path and kind (`readme`, `manifest`, or `entry_point`). File tiles can carry the same
kind in the optional `landmark` field. Each 100-entry page puts directories before
files and sorts paths within each group. A path filter selects
repository-wide matches and uses the same paging. `matching` counts all scoped files
or search matches in this mode. An unavailable directory resolves to the nearest
available ancestor, and an offset past the end resolves to the last page. The
selected file and its captured source may be outside the current page.

`workspace` is the stable opaque workspace identity, independent of snapshots, for
scoping local presentation preferences. `policy` identifies capture policy, including empty snapshots. `analyzed` counts all
captured files with analysis records; `source_only` counts those without records.
These counts describe the entire snapshot, independently of filtering/overview bounds.
Tile coverage combines all configured analysis contexts. Source outlines retain each
context's identity, coverage, diagnostics, and declarations separately.

Every tile and selected source includes `classification`: `kind` is `assigned` or
`source_only`, `language` names the assigned/requested language (nullable for source-only),
and `provenance` is an `extension` or `explicit_scope` record. Source-only records also
contain a structured `reason`; see [SOURCE_POLICY.md](SOURCE_POLICY.md).
Selected source includes `encoding` (`utf8` or `unsupported`). Grammar recovery,
assignment, and encoding are separate facts. Current outlines carry `mode: "raw_syntax"`
and `configuration_coverage: "unknown"`; a clean grammar parse is not compiler coverage.
Selected and pinned source also include `version`, the immutable document version.
It changes with source, classification, or analysis; unchanged file/version keys allow
clients to reuse projection indexes across selection/filter requests.
Pinned `/api/source` replies include `policy`, `classification`, and `encoding` from
the retained snapshot along with the existing file/path/text fields.

An existing selected file remains selected even if it is outside the overview filter.
An absent selected file falls back to the first filtered file; an empty result has null
selection and source. A declaration absent from the selected file falls back to file
selection. Each declaration contains inclusive, one-based start/end lines derived from
the captured source's UTF-8 byte ranges. Source text is null for unsupported encoding.

`snapshot` identifies captured contents and facts. `generation` counts distinct published
observations and stays unchanged after a no-op reconciliation. A source request for an
unknown or expired snapshot returns **409**. A missing file within a retained snapshot
returns **404**. The host retains three previous observations alongside the current one;
outstanding queries may hold their own immutable handles. A view before initial capture
returns **503**, and malformed typed query parameters return **400**.
The optional `snapshot` view parameter has the same retention and 409 rules; omitted,
the handler uses the current observation. A pinned view never substitutes another
snapshot for an expired version.

Change notifications have `schema`, `stream`, decimal-string `revision`, and the full
`status` record. SSE uses event type `workspace` and id `<stream>:<revision>`. The first
event is current state; slow consumers may skip intermediate states. Every reconnect
resynchronises from current state, including after a server restart. See the
[notification contract](CHANGES.md) for ordering, closure, and client rules.

Coverage values also include `deferred`: analysis was postponed by input admission,
with no facts and an explicit diagnostic. Captured source remains available.
`View.deferred` and `Measurements.deferred` count these files over the whole snapshot.
See [admission](ADMISSION.md) for retry, persistence and priority rules.

Other coverage values are `syntax` (parsed without grammar recovery), `partial` (recovery
occurred), and `unavailable`. None claims compiler-level resolution or complete build
configuration coverage.

Schema-1 view/source consumers need to upgrade and reload when connecting to this
host version. No downgrade endpoint is provided; browser validation explicitly rejects
the old view schema. Status/SSE consumers retain their existing envelope contract.

Measurements count total indexed `files`, actual read `bytes`, parsed files, in-memory
reuse, persisted cache hits, and cache write warnings. `tree_reuses` counts parsed files
supplied with retained syntax trees; it is distinct from document/persisted reuse. See
[syntax retention](SYNTAX_RETENTION.md). `read_files` counts reopened
source files; `retained` counts unread baseline documents carried by hints. Retained
documents also count as `reused` analysis. `shared_sources` counts reopened inputs
sharing verified byte/index storage with the baseline; their bytes are still read and
hashed. See [captured source](CAPTURED_SOURCE.md). `reconciled` distinguishes a complete pass
from targeted verification, including conservative fallbacks. None treats unchanged
metadata as content proof. `capture_ms` includes input validation, discovery/candidate
inspection, reads, content hashing, and new source/index construction;
`total_ms` includes capture, verification, analysis/cache activity, and snapshot creation.
Transport, debounce, notification delivery, and painting are outside those timings.

`pending` excludes private periodic verification. Additive `recovery` metadata contains
`running`, `completed`, `discarded`, `verification`, `overlay`, and `error`. Verification
and overlay measurements remain separate; normal `measurements` records the final
accepted operation, so an accepted recovery overlay can have `reconciled: false`.
Use `recovery.completed` to track private periodic completion. One-worker serial passes
use normal measurements. See [recovery scheduling](RECOVERY.md) for exact semantics.

In stdio mode, requests are JSON lines `{"id":1,"uri":"/api/view"}`. Responses are
`{"id":1,"status":200,"content_type":"application/json","body":"..."}`. The body
is the HTTP response body as text, including JSON encoding where applicable. Stdio
uses the same router and live application, with no listener required. The unbounded
`/api/events` endpoint returns **400** through diagnostics; use HTTP or the native
subscription interface for streaming.

Source access is fallible over either resident or private-backed data. Bulk view/source
loading is limited to 32 MiB of source; excess returns **413**, while pinned windows
retain complete logical access. Source-work concurrency saturation returns **429**;
backing IO, short reads, integrity/internal range failures return **503**. Typed malformed
HTTP queries remain **400**. Summaries do not load whole source. See
[source reads](SOURCE_READS.md) for bounds and native error types. Source IO/projection
runs in a bounded blocking pool outside the publication lock/async executor.

The browser's current [directory scene](ORIENTATION_TECH.md) derives nested, personally
ordered geometry from the bounded file projection. Native rectangles remain a diagnostic
projection; source/file identities are shared, rather than inferred from positions.
