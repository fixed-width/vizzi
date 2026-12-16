# Dependency matrix architecture

Read the [behavior contract](DEPENDENCY_MATRIX_PRODUCT.md) first. A DSM is a directed
adjacency matrix over a chosen group of elements. Its architectural use is described
by [Sangal et al.](https://groups.csail.mit.edu/sdg/pubs/2005/oopsla05-dsm.pdf).

## Evidence and projection

The portable projector consumes a single immutable `Snapshot`. Each language supplies
syntax recognition and a deliberately restricted rule for mapping the written reference
to paths. The common pipeline links captured workspace references to captured files
or verified external origins. Evidence retains kind, spelling, source path, line,
file ID and version. It builds sparse cells and keeps ordering and
grouping independent of evidence identity. Directory membership comes from captured
paths.

| Source family | Lexical evidence | Configured provider positions |
| --- | --- | --- |
| C and C++ | Quoted includes that match source-relative captured paths. | Written calls, type positions including C tag uses, and quoted or angle-bracket includes, including configured include search paths. |
| JavaScript, TypeScript and TSX | Static imports and re-exports with explicit local paths, including TypeScript import-equals. | Static import and re-export specifiers, written calls and TypeScript type positions. The provider can resolve aliases and inferred extensions. |
| Python | Explicit relative from-import module names in a captured package chain. | Absolute and relative imports, imported names and written calls. |
| Ruby | Written literal `require_relative`. | Literal `require` and `require_relative`, constants and written calls. |
| Go | Imports matched to a captured package through its module, local replacement, `go.work` or vendor metadata. | Import paths, named types and written calls. gopls import results can name multiple files in one package directory. |
| Rust | File-scope external modules, literal `include!` and captured local Cargo path declarations. | Terminal names and grouped `self` in `use` paths, external module declarations in file or inline scopes, written calls and type positions. |
| Java and C# | — | Written type and call positions as well as supported imports. |
| Other languages | Files remain visible as axes. | Outgoing analysis is unavailable. |

The query runs on demand over verified capture bytes with the registered Tree-sitter
grammars and indexed call anchors. Lexical and semantic preparation share a parse
when both admit a file. Per source workspace, a bounded in-memory cache reuses written
lexical references by captured byte identity and grammar across pages and observations.
By default the cache holds up to 4,096 scans and 4 MiB of reference data and evicts the oldest
insertions. Each batch holds its cache hits before parsing any misses. Each projection applies the file size cap
before reading captured text and matches written references using the selected
observation and source path. A second bounded cache reuses selected semantic positions by
document version and the captured set of local Cargo dependency names that influences
priority. It defaults to 4,096 files and 1,048,576 positions, with eviction in insertion order. Cargo declarations
come from normal, development, build and target-specific dependency sections, including
legacy underscore spellings. Paths without a captured target count as unmatched. Cargo
manifest parsing uses the lexical page allowance and a 128 KiB file limit. Malformed
and oversized manifests appear in coverage as skipped. Provider lookups and validation
still run for the selected capture.
A verified cross-file definition replaces a
lexical match at the same written span. Provider misses, conflicts and unavailable
queries keep lexical evidence eligible. Coverage distinguishes lexical misses from
unresolved provider positions. Each rule preserves evidence without changing matrix
grouping or source navigation. Java import names and C# generic names can still
be queried when parser recovery leaves their anchors intact. The file remains partial.

A page has at most 32 repository axes and defaults to 64 additional external columns. The initial
source grid and non-streamed queries admit up to 1,024 files and 8 MiB for
each of lexical and semantic parsing. Page mode streams admit 4,096 files and
32 MiB per pass. The first pass and page mode stop at 128 lexical references
per file. Project streams continue past those limits in batches. Code files
default to 256 KiB each. The grid includes at most 12 source samples
per cell, with a first sample guaranteed for each populated cell and a shared allowance
of 1,024 additional samples. Coverage
reports parsing recovery, truncation, unavailable source, ambiguous targets and
misses. It records which source, reference and lookup budgets excluded evidence.
Per-file position truncation counts affected files. Semantic syntax anchors over
512 bytes are counted separately as size exclusions and leave the file partial.
Deferred lookups count selected positions left unqueried. The HTTP route
queues lexical-only and semantic work separately outside publication locks. The browser
requests the source projection first. It also prepares semantic positions
during the same parse on pages that fit one ordinary batch and in page mode.
Each batch holds its cached positions before parsing other files.
The browser automatically starts the semantic stream for a
current capture when a provider is available. When the initial grid reports
`source_pending`, the browser also starts the stream for source-only pages.
This flag identifies files skipped by the shared lexical budget or a
project scan with more references to extract. A page-only expansion reserves the files admitted under its initial budget before assigning the
remaining files and bytes. The expanded grid reports any remaining omissions.
On a retained capture the browser requests a source-only stream. Provider
lookups still require the current capture.

When the first nonempty live batch selects more than 4,096 positions
beyond the in-memory answer candidates, the stream sends a `preview` grid after the first 2,048 positions.
The same snapshot, configuration and provider checks guard both publications.
The preview counts outstanding lookups as deferred under `preview_pending`.
These locations are independent of the non-streamed page request limit.
The final pass consumes the checked prefix in order, checking the
document version and byte position at each step. Provider sessions, answers and
counts span both passes. Only a completed scan can create a saved page.
Saved replays bypass the preview. The browser keeps the last validated grid on
cancellation and allows another scan. When the reader stops a refresh, the tab
retains the live lookup requirement with the preview so resuming it cannot
replay an older saved scan. The stream ends with a matrix or error.
Dropping a stream cancels its remaining work. Managed definition answers already
verified during that scan can be reused for overlapping pages on the same capture.
The workspace defaults to 64 MiB of retained answers, keyed by document version and byte position.
Reuse checks the managed provider's configuration and session context before and
after the projection. Refresh deliberately starts a fresh semantic scan.
By default the browser retains up to 24 page projections and their own reading positions per
tab within 2,097,152 UTF-16 code units. Keys contain the workspace stream, snapshot,
directory and page offset. An oversized current projection retains its reading
location for rebuilding. Current evidence links to Source browser, and a restored
preview uses the original pinned source-window route.
The host indexes all counted evidence as captured document positions and byte spans.
It defaults to 24 evidence indexes within 32 MiB and checkpoints them with completed
semantic pages. Before admission, large indexes release spare cell capacity. If
the records still exceed the budget, an indexed temporary file stores them in
128-record blocks. The string table, block offsets and filter allowance stay
in memory. The cache charges the larger of this memory cost or one eighth
of the file size, so retained evidence files total at most 256 MiB by default.
The evidence endpoint is pinned to the projection and snapshot. It
returns up to eight results per read using the Source browser matcher across the whole
selected cell. The browser requests more results near the bottom of the list and retries
busy reads. The host admits one evidence worker at a time and limits the filter text to
4 KiB. Source previews have their own worker capacity. The browser reapplies the saved
evidence scroll offset after laying out a restored preview.
Coverage locations and counted occurrences share a capture and use independent keys.
Coverage-only enrichment preserves the identity of counted occurrences so the browser
can restore a paged preview. Coverage counts each reason before admitting a
location. The grid and checkpoint keep full totals. An optional `indexed`
count identifies a partial or empty list of retained locations. Paging and
temporary storage use the retained lengths. The inspector loads
one page on demand from the recorded document indexes and source spans. Files rejected
or truncated before a complete scan carry file-level reasons. Coverage defaults to 24 indexes
and a separate 32 MiB memory budget. Oversized indexes use temporary files with indexed
blocks so each read loads only the requested portion. Completed scan checkpoints that
fit the disk cache retain both indexes.
The embedded matrix attaches through the shared delivery adapter. File, call and review
actions route through the existing view transitions. Evidence links navigate in the
embedded frame so the editor sandbox can keep its existing permissions.

The dependency order uses strongly connected components of the observed axis graph.
Components with no outgoing edge to an unplaced component go first, with original path
order as the tie-breaker. Intra-component edges between distinct axes mark observed
cycles. The browser uses a native table for the bounded projection, with sticky axes
and a separate evidence inspector.

## Disk checkpoints

Cache settings live under `[limits.dependency-matrix.cache]`, with a table per
cache. File, entry count, and size bounds are independent. Keep these retention
settings outside the page and source analysis identities. The projector receives
the written-reference and position budgets. The native host owns the checkpoint and
inspector budgets, and serves the tab budget with the matrix page.

The native host lazily loads a bounded, checksummed JSON file on the first matrix
request. It checkpoints written references by grammar and source content key, and
selected positions by document version and local Cargo name set. Both use the
scanner and grammar build fingerprint. Each write atomically replaces the file.

Completed language-server scans use the same checkpoint for every provider. The
host defaults to 24 completed pages and 24 MiB of page data for one source capture.
If the completed pages and reusable source scans exceed the file limit (32 MiB by default),
the checkpoint gives priority to completed pages and uses the remaining space for
recent references and positions. A page must fit in a checkpoint on its own before
it can evict earlier pages. Loaded source scans are readmitted under the current
scan limits before they can be written again.
The lookup uses the capture, directory, normalized page offset, provider
configuration, matrix analysis build and a fingerprint of which documents
have resident bytes. Keep the existing storage check across launches
even though both forms now support verified matrix reads. Include documents outside the visible page since
their manifests can affect resolution. The provider configuration includes
the active project mode. A page with zero eligible positions is a completed scan.
A restored page shows the completed scan and its original evidence.
It makes no requests to language servers. Source inspection still uses the exact
captured file and version. An explicit refresh performs live lookups. Provider
state outside the capture can change between scans, so the browser identifies restored
results as saved. Position-level reuse within a host still checks the live provider
session. The host stages the checkpoint and rechecks freshness before making a live
result available on disk or to other requests.

### Shared observations and inspector records

Resolved positions are keyed by captured document and byte position. A checkpoint
keeps verified outcomes for the same capture and configured providers. A resume
request can project a saved observation after selecting the current page's positions.
Streams without `resume` use the live provider context. Missing positions can use
live lookups and reuse retained answers that match the active provider session.
Conflicting saved contexts, external origins, or manifest digests force fresh
lookups for that selection.
A saved projection uses a coherent set of saved outcomes. Refresh bypasses semantic reuse.
A live projection pins its available answer cache entries while resolving the page,
so storing later misses cannot evict a hit the projection has yet to use.

Managed providers can verify a project context across captures while the same
session is running. Its identity depends on the mirrored source paths and versions,
checked project configuration, and the provider's existing session and dependency
checks. Each backend verifies its own inputs, including when two languages share
a session. Cross-capture candidates require a matching project context and captured
repository destinations admitted by that backend. External and unresolved answers
require live resolution on the new capture. Clangd uses live lookups on new captures
because its external headers can change without a change to the captured project or
compilation flags. An editor-shared provider has no verified project context across
captures. When a page uses answers from an older capture, C# and imported Java
compare their mirror source bytes once at publication. The check uses the origin
of the answer even when a separate lookup has already synchronized the mirror to
the current capture. Saved page replay still requires the exact capture.
The bounded memory cache uses document versions and byte positions and retains
the observation of each answer. The most recent checkpoint can also supply
candidates for live validation. Its previous-capture answers require the original
managed session, so they miss after a host restart.

The disk checkpoint interns inspector records across completed pages. Each page
keeps ordered record references for its cells and coverage reasons. Canonical
records include the captured location and target, with coverage-specific flags
included when they affect inspection. The checkpoint counts shared records once
and releases records that no retained page references. Keep checkpoint publication
atomic and apply the existing file, page, and source-scan limits.
Pending reply storage uses the smaller disk byte limit as its retained-memory
budget during collection. Lookups continue when that budget is full. The disk
checkpoint prioritizes completed pages and uses the available space for whole
files of position answers. Manifest paths round-trip in their native encoding.

## Project scan

The [project scan contract](DEPENDENCY_MATRIX_PRODUCT.md#project-scan)
extends the [page projection](https://github.com/fixed-width/vizzi/blob/0da18a7b7854807c01896649eff72bf6a143f29c/crates/vizzi-core/src/dependency_matrix.rs#L568-L646)
and the [native stream](https://github.com/fixed-width/vizzi/blob/0da18a7b7854807c01896649eff72bf6a143f29c/crates/vizzi/src/server/dependency_matrix.rs#L422-L690).

- Keep the first response bounded. Split a project stream into ordered slices
  of the original rows with fixed file and input byte allowances. Reduce the
  results into one set of cells, external columns and coverage counts. Release
  each batch of answers before preparing another. Preserve the provider
  session, cancellation and capture checks across the entire page. Poll
  cancellation during aggregation of manifest paths, semantic results, written
  references and coverage gaps. Extract full references from the first available
  tree in a project batch. Retain at most the first 128 in the shared scan cache.
  A truncated cache entry can serve the initial grid only.
- Root pages partition captured documents. After foreground work the tab
  requests one remaining root page at a time. Use the same projector, native
  work permits and caches. Background results contribute summaries without
  replacing the visible inspector indexes. Discard obsolete responses on
  navigation, refresh, pause or capture change.
- Keep the scan policy and explicit limits in saved page identity. Reuse
  compatible source scans and provider answers within configured budgets.
  The disk cache evicts background pages first. A verified foreground
  hit moves the page to the most recently viewed position. A background
  cache hit leaves the eviction order unchanged. Source-only pages use a
  distinct cache key and can reopen with their evidence. Complete
  replay across scopes requires a single verified selection. Multi-batch
  streams check cached answers against live provider context.
- Each project batch holds up to 256 files and 512 KiB of source. One
  larger admitted file runs alone. Derive the file-size suggestion from
  skipped code files across all root pages, rounding up to KiB. The native
  configuration accepts 1–32768 KiB. These limits bound input work. Process memory also includes the index,
  caches, inspector records and parser allocations.
- Charge a shared 64 MiB per-page allowance for inspector records and
  destination and context strings before interning. Keep a first occurrence
  for each populated cell. Beyond the allowance the index stores a prefix
  and the page reports limited details. Totals and cycles continue to use all
  batches. Tab, inspector and checkpoint retention remain independent.

### Verification

Exercise large mixed-language trees beyond both old page allowances, dense
files and explicit limits in core and route tests (28, 31). Verify initial
priority, root pagination, interruption, retry, capture changes and page-only
operation in Chromium (27, 29–31). Check KiB rounding and the searchable
prefix independently of counts (32–33). Measure release workloads separately.

## Validation

### Project coverage on PyTorch

A local Linux release run on PyTorch at `1f4d2d5` opened Dependencies in
Chromium with one worker, default source selection and no language servers.
Both root pages finished without file-count, page-byte or written-reference
truncation. **Scan settings** suggested `max-file-kib = 3202`. A second
launch used that setting in a temporary config and reused the workspace
cache. The same 2,884 unsupported and 586 browse-only files appear in both
summaries.

| Code file limit | Scanned | Partial | Skipped | Peak native RSS |
| --- | ---: | ---: | ---: | ---: |
| 256 KiB | 6,941 | 761 | 64 | 893.7 MiB |
| 3,202 KiB | 7,000 | 766 | 0 | 934.5 MiB |

Peak RSS comes from the host process's Linux `VmHWM`. These single runs
cover capture, indexing and matrix work together. They exclude Chromium
and provider processes. Cache warmth and other activity differed. These
observations establish neither a memory ceiling nor complete resolution.

The native route tests exercise mixed Rust and TypeScript requests over
multiple batches, explicit settings and reopening a background page with its
last source occurrence. Chromium fixtures cover pause, retry, navigation
during a background request, refresh, the project size suggestion and
page-only operation. The provider fixture exercises Java, C# and TypeScript.

Focused serial cargo-mutants runs used passing unmodified baselines.
The first batching run caught 22 mutations and timed out on three
non-advancing iterators. The projector now rejects an empty batch.
A second run caught all 23 batching and position mutations and 12 of 16
detail-budget mutations. Testing the exact 64 MiB boundary caught all four
survivors on rerun, along with one previously caught mutation. The second
run also selected 27 unrelated field deletions outside the dependency matrix.
All survived the project-only test filter and are excluded from the matrix
results. No builds failed. The checks cover selected core behavior only.

### Earlier page-only defaults

A release check on the Vizzi working tree used a fresh cache, the local source
exclusions and the built-in 256-position and 64-column limits. Rust-analyzer
1.100.1 and TypeScript 7.0.2 checked 2,048 positions for the preview and 74,388
in total. The root grid showed 43 external origins. The position limit affected
155 files. Reopening the results under `crates` reused all 70,039 positions
selected there. In `crates/vizzi-core/src/dependency_matrix`, the grid showed
both directions of the cycle between `scan.rs` and `semantic.rs`. The previous
24-position limit missed both directions on a comparable capture.

With default source selection and no providers on a local PyTorch checkout
at `1f4d2d5`, the two root pages reported 6,658 files omitted by the initial
lexical scan budget and 3,142 by the expanded budget. Counted references rose
from 1,149 to 2,756. These observations measure coverage on specific inputs.
Neither run establishes complete dependency discovery.

### Cache and provider checks

Restart fixtures verify that a mixed-language scan reopens without provider requests,
source and configuration changes trigger new analysis, and explicit refresh runs
live lookups. Fixtures also exercise cancellation and capture changes during a write.
Java and C# fixtures compare cross-capture reuse with a fresh scan. A change to a
C# target rechecks callers in that project and keeps Java definitions eligible for
reuse, including when the memory answer cache is disabled. A Rust fixture checks
equivalence after a documentation edit and invalidation after a declaration moves.
The Rust fixture caught all six focused mutations of the live context check.
A release probe on the archived Vizzi checkout at `8730e1a` used rust-analyzer
and the `crates/vizzi/src/language_servers` page. After a README edit, the scan
reused 115 of 240 positions and took 107 ms. An explicit refresh ran all 240
lookups in 183 ms and returned identical cells and coverage. These are single
localhost observations after capture.

A separate release probe against the Vizzi checkout measured the root source
projection after capture. The median of three requests with an empty matrix
cache was 1.41 seconds, and the median across three restarts with that cache was
5 milliseconds. Each cold and warm response matched byte for byte.

In two release probes on the archived Vizzi checkout with Rust and TypeScript providers,
an unvisited `crates` page reused all 80,632 selected positions after restarting
from a saved root scan. It returned in 0.72 and 0.73 seconds. The completed pages and shared
lookups occupied 7.29 MiB, compared with 10.72 MiB for the same projections encoded
with inline inspector records. That comparison excludes the common source scans.

- Exercise mixed-language fixtures through the portable projection. Check direction,
  grouping, exact anchors, ambiguity, syntax recovery and coverage limits (2–5).
- Exercise startup, shared navigation, drill-down, directory changes, order, refresh
  and responsive keyboard use in Chromium against the native host (1–7).
- Run formatting, workspace tests, Clippy and focused mutation tests.

The native workspace suite and Clippy passed. The Chromium fixture exercised a
cross-language cycle, inspected its evidence, edited a source file and opened the
original line from the retained capture. It also checked paging, directory navigation,
keyboard operation and a 375-pixel viewport. In one local optimized run on Vizzi
itself, the root query took 1.25 seconds. The `crates/vizzi-core/src` and
`crates/vizzi/web` queries took 80 and 53 milliseconds respectively. These are
single observations from an already indexed workspace.

With written-reference reuse, an optimized comparison on the same archived Vizzi
source workspace and one analysis worker measured the following matrix response times
after capture:

| Query | Earlier scan | With reuse |
| --- | ---: | ---: |
| Lexical root, first | 1.11 s | 1.15 s |
| Lexical `crates` drill-down after root | 801 ms | 3.8 ms |
| Lexical root, repeat median | 1.18 s | 5.6 ms |
| Lexical root after a saved edit | 1.18 s | 6.6 ms |
| Configured root, repeat median | 3.16 s | 1.84 s |

Repeat medians use five requests. The saved edit added a target of a previously
unmatched Ruby reference. Lexical responses matched byte for byte between binaries,
including a query against the retained capture after the edit. The configured runs
used Rust and TypeScript providers. The first configured request included provider
startup and took 16.48 and 14.99 seconds in one run per binary. These timings exclude
browser rendering.

Reusing fully applied managed mirrors skipped repository reconciliation during
lookups on the same observation. In a follow-up release comparison with Rust and
TypeScript providers, the repeated root median was 1.86 seconds before the change
and 1.79 seconds after it, with five requests per build and overlapping timing ranges.
The two builds returned the same cells, evidence locations and coverage.

On the same archived Vizzi revision with Rust and TypeScript configured, source-first
opening returned the root grid in 864 ms. The first explicit enrichment took 10.7 s,
including provider startup. Repeat enrichment fell from a 1.62 s median in the previous
build to 116 ms with cached semantic positions, with 96 of 11,988 selected lookups
attempted in each run. First-request figures are single observations and repeat medians
use five requests. These optimized localhost measurements start after capture and end
with the HTTP response.

A local release probe closed the HTTP connection for a cold lexical scan of a
100-file directory after the worker began scanning. The replacement request for a
two-file scope took 297–327 ms before cooperative cancellation and 1.5–4.0 ms after
it, in two runs per build.

A focused cargo-mutants run exercised 18 mutations in projection, ordering and the
reference limit. Fourteen were caught initially. A fixture with a cycle after the
first axis caught one more in a targeted rerun. One survivor duplicates an already
computed strongly connected component, which placement skips as soon as its members
are placed. Two mutants timed out after breaking progress in dependency ordering.

Follow-up fixtures cover package-relative imports from the workspace root, TypeScript
import-equals in both dialects, raw Rust path attributes and captured directories with
tab characters. Six focused mutations across those paths were caught. The Chromium
fixture uses the editor iframe sandbox and checks reveal, file and call delivery plus
same-frame source links. A separate fixture retries a failed index-start request.

## Semantic evidence

The portable projector selects bounded written type and call positions. The native
host resolves them using the configured provider's captured-source definition seam.
Native providers verify the snapshot and return repository locations through their
ordinary semantic transport. The matrix requests external origin metadata alongside
repository definitions. Evidence retains the provider context from the lookup. If the
provider context shifts for a backend session during a query, the host rejects the
projection. C and C++ share this check when they use the same clangd session.
Request limits remain per language.

Semantic preparation and lookup take turns across displayed rows. Within each
row, conventional Rust entry files move to the front. Imports and includes get
priority, with periodic turns for type and call evidence across the page. Grouped
imports give each statement a turn before taking another position from the same
statement, including aliased Python imports. Rust imports of declared path
dependencies with captured manifests get an early turn. Cargo metadata informs
ordering, and the provider verifies the destination.

Page mode defaults to 256 semantic positions per file. Project mode selects
every available position unless configured otherwise. The interactive stream attempts
all selected positions, subject to cancellation, captured context checks and each
provider's request timeout. The stream issues requests in selection order, one at a
time. A provider error leaves the remaining positions in that language deferred.
Managed enrichment prepares each project's inputs for its private mirror on the
first live lookup in a scan. Publication rechecks the inputs and managed session
against the configuration and context used for the answers. Live dependency and
mirrored-source checks still apply where the provider requires them. TypeScript
checks package installation roots around each request, including roots that were
absent when the scan began. A detected change invalidates the scan even if the
roots are restored before publication. An ordinary provider error keeps earlier
verified answers eligible for publication. Editor-owned
analysis uses its live connection and verifies saved source for each lookup.
Non-streamed JSON queries retain the preview limits of 48 lookups
per language, 96 per page and four seconds per language after its first lookup.
Semantic position checkpoints require a matching per-file limit. Completed pages
also require a matching external column limit.

In a local optimized run on the Vizzi checkout, interactive enrichment attempted all
12,784 selected positions at the root. The matrix showed 5,927 references. The first
request took 64 seconds and a repeat took 21 seconds. The source projection was available
during both requests. A warm `crates` query attempted 7,814 positions in 9.2 seconds and
showed 469 references between different repository axes. These are single HTTP
observations after capture, with local verification running during the cold request.

With managed answer reuse enabled, a later optimized run on the live checkout reused
all 12,784 root answers in 114 ms. Drilling into `crates` reused all 7,814 answers in
61 ms. The first root scan in that run took 2.56 seconds for source and position
preparation followed by 59.6 seconds for enrichment. These are individual HTTP
observations. Returning to a cached grid in the same tab sends no matrix request.

When a client disconnect drops the matrix request, the worker checks cancellation
during source preparation, Tree-sitter parsing, reference and position extraction,
and projection. It releases its work slot without returning a partial matrix.
Completed written-reference scans can be reused. A provider lookup already in flight
uses its existing startup and request timeouts. A replacement semantic query waits
for that lookup to finish, while lexical-only scopes can load independently.
Managed provider admission uses the same source rules as navigation. Semantic scope
changes require the current capture, and a superseded capture asks the reader to refresh.

The mixed-language Chromium fixture exercised both managed protocols, verified type
and call evidence, and checked external and competing destinations. The editor bridge
fixture verified UTF-16 positions and one provider context across files. An installed
csharp-ls smoke test resolved both a type and a call across files in a temporary .NET
project. Workspace tests and Clippy passed, and the focused mutation run caught all
four mutations.

Installed JDT LS 1.9.0 verified a same-package type, an imported type and a cross-file
call. After a saved edit, the next capture showed the new call and provider context.
The distribution's launcher left the JVM running on shutdown. A temporary launcher
that replaced itself with the JVM exited cleanly. The Java matrix and the managed
overload and reference test both passed with OpenJDK 17 and that launcher. With
OpenJDK 21 the matrix passed and the overload-reference test returned no references.
The same reference failure reproduced at commit `9689358`.

Review regressions cover Java files outside the configured roots, independent lexical
admission, cast and constructor classification, and capture refresh after a saved edit.
The Node-based Chromium fixture holds a provider lookup open while a lexical scope
loads and a replacement semantic request waits. The installed csharp-ls smoke test
verified a cast type, constructor and method call. Four targeted mutations were caught.

The expanded matrix verified grouped Rust imports and calls with installed
rust-analyzer, absolute imports with Pyright, Ruby imports and constants with
Ruby LSP, and search-path includes in both C and C++ with clangd. The Chromium
protocol fixture exercised a TypeScript alias alongside a lexical fallback at
another source position. Portable fixtures cover the admitted anchors across
all supported languages. Five targeted mutations were caught.

Installed `tsc` 7.0.2 resolved a path alias and its calls from JavaScript, TypeScript
and TSX into the same captured TypeScript source. A saved edit retargeted the alias
and call in the next matrix capture.

The route regression rejects a context change between C and C++ lookups through a
shared backend. Clangd verified struct, union and enum uses with a forced include.
Rust-analyzer verified an external module inside an inline module and a grouped
`self` import. Java and C# fixtures checked intact anchors in partial parses.
Native presubmit and the mixed-provider Chromium checks passed. The focused mutation
run caught all four mutations.


### Cargo preparation and backend scheduling experiment

An isolated release build scanned the root of the archived Vizzi checkout at
`b931715` with rust-analyzer 1.100.1, TypeScript 7.0.2, 2,048 positions per file,
and an external column limit of 128. A cold scan with both changes warmed the
servers. The forced rescans switched one optimization at a time in the same host,
with the same capture and server sessions. Each rescan checked all 98,468 positions
through live lookups and returned identical matrix results.

| Configuration | Warm forced rescan | Saved against serial |
| --- | ---: | ---: |
| Serial, project inputs checked per lookup | 79.996 s | |
| Concurrent backend sessions | 69.894 s | 10.102 s |
| Serial, prepared Rust inputs | 35.688 s | 44.308 s |
| Concurrent backend sessions and prepared Rust inputs | 24.586 s, 24.517 s | 55.410 s, 55.479 s |

The warm runs started with prepared Rust inputs, followed by both changes, the
serial baseline, concurrent backend sessions, and both changes again. In separate
cold sessions, enrichment after the source grid took 70.120 seconds with prepared
Rust inputs and 58.800 seconds with both changes, one run each. Earlier exploratory
runs with local verification running measured 102–139 seconds for the cold serial
baseline and 53 seconds with both changes. One exploratory serial run reached its
process limit during the subsequent forced rescan.

Vizzi kept Rust preparation and publication checks with serial scheduling. Preparation
accounted for about 80% of the total warm-scan savings. The extra 11 seconds from
overlap on this mixed workload came with concurrent provider load and additional
scheduling and progress coordination. The experiment measured elapsed time and
compared matrix results.

A follow-up release probe on the same checkout configured only the TypeScript
server and checked all 22,740 positions. A warm forced rescan took 10.730 seconds
before preparation, 7.601 seconds with the initial preparation implementation, and
7.762 seconds with preparation and live installation checks. The corresponding
first enrichment times were 12.199, 7.466, and 9.710 seconds. Each timing is one
local run. Cells, coverage, and evidence samples matched after removing
session-specific identities.
A mixed-language smoke run also resolved captured destinations with installed
Pyright, Ruby LSP, and clangd through the shared preparation path.

## External destination columns

The native providers reuse dependency admission rules to verify a local package
file, attached Java archive member or managed C# metadata document. Matrix lookups
retain a relative target name and an opaque origin descriptor. They leave the
dependency capture catalog and workspace index untouched. Each lookup inspects up
to four external destinations. C# positions in the same decompiled document share
one lookup and one slot. Admitted positions identify exact declarations, and the
mirrored caller and owning project are checked after metadata retrieval. Ruby gem
bodies take precedence over RBS signatures.

The provider retains matrix-reached JavaScript and TypeScript manifest fingerprints
for workspace reuse checks. An edit rebuilds resolution before the next lookup.
Newly reached manifests do not change the active context during a matrix query.
The matrix rechecks them again before publishing.

By default, the projector appends up to 64 verified external origins after the repository columns
and sorts them by label, version, language and identity. Separate installations
retain distinct identities even when labels and versions match. The repository
ordering and cycle detector use only repository edges. Targets without a verified
origin, including generic source origins, and external columns beyond the limit
remain in Coverage. Ambiguous repository or dependency locations keep the existing
ambiguity rule.
Both defaults can be overridden in the [launch configuration](../reference/configuration.md#dependency-matrix-limits).

Chromium checked the destination-only package header, stable order and referring
source preview. Installed tsc, rust-analyzer and csharp-ls verified npm package,
Cargo crate and .NET assembly columns. The archive fixture checked exact member
bytes and source positions. JDT LS 1.9.0 left the attached Java target unplaced
in the live test, and the same attachment failure reproduced on the pre-change
revision. Native presubmit passed and four focused mutations were caught.

Review regressions checked an in-place TypeScript export edit at both changed and
unchanged package versions, Ruby gem bodies reported with signatures, and a C#
metadata document with eight overload positions. The C# fixture also checked an
in-bounds position outside any declaration and caller drift during metadata
retrieval. Matrix-only queries kept the dependency source catalog empty.

With Vizzi's configured providers, the `crates` scope now resolves both names in
the `vizzi_core` import in `vizzi-search/src/lib.rs` to the `vizzi-core` column.
The earlier traversal spent the Rust allowance in the first row. The focused
fixtures exercise a dense first row, grouped imports and a type reference in an
import-heavy file. Four targeted mutations were caught.

The follow-up fixtures exercise an eight-row Rust page, a slow Java lookup
interleaved with Rust, a Rust import with more anchors than the file cap, and
aliased Python imports. With validation jobs running, the configured `crates`
query resolved ten `vizzi-search` references to `vizzi-core`. Both names on
`vizzi-search/src/lib.rs:17` appeared in the evidence. Five targeted mutations
were caught across sampling and Cargo priority.

## Interactive settings and captured inputs

The tab carries its validated matrix limits on page, stream and project
requests. Each request keeps its original settings through publication.
Visible and background results share counters for files, checked positions
and external references omitted by the column cap. Preview uses the same
capture and language eligibility as projection. The matrix document
includes its launch stream. A new stream reloads the document at its
current URL. Only a matching stream can restore tab state.
Changing the limits invalidates tab grids and interrupts pending work.
Saved pages include the full effective policy. Written scans remain reusable
by grammar and content. Position selection also depends on its per-file cap.

Only the native launch code chooses a configuration path. The HTTP host
accepts typed matrix fields and a file revision for explicit saves. Stage a
formatted edit beside the selected file, validate it, acquire an exclusive
sibling lock, check the original and replace it atomically. The lock
serializes Vizzi processes. The file's last contents check cannot exclude
an uncoordinated external write between that check and the rename. A new file uses a no-clobber create.

Budget file admission from captured length and encoding. Read admitted
inputs through the verified capture reader. Keep sampled spellings independently
of batch input storage. A sequential evidence cursor retains the current
document's two verified source blocks across in-memory or spilled records.
Switching documents replaces the reader.

Admit Cargo manifests before reading them. Share one parsed input per
batch between import priority and lexical evidence. If a manifest read
fails, report its captured path once and retain lexical results without
selecting semantic positions from incomplete metadata. Unreadable source
or definition targets prevent page reuse. An unsupported encoding is
stable for the capture and has its own coverage reason.

Test with mixed-language spooled and resident inputs, changed files, cache
reuse across limits, invalid and concurrent saves, and browser apply/revert.
