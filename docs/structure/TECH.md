# Structural exploration implementation

This document describes the existing prototype slice. The active product direction is
[visual working sets](../explanation/visual-working-sets.md); search/list navigation is
supporting infrastructure rather than the primary experience.

Read [the behaviour contract](PRODUCT.md). The implementation follows the source/analysis/
projection/host/editor seams in DESIGN.md. No new external dependency or unsafe code is needed.

## Captured syntax evidence

Extend `Analysis` with an optional bounded call-site record. Missing records mean unsupported
or old analysis, not an empty call set. Rust and Python extract calls during the existing
Tree-sitter traversal. A site records the callee's literal spelling/range, optional terminal
name and nearest emitted enclosing declaration. This is syntactic containment, including
closures/default arguments; it does not identify runtime execution ownership.

At most 4,096 calls and 256 UTF-8 spelling bytes per site are retained per document;
omissions are counted. Dynamic/unnameable callees remain inspectable without candidate
resolution. Validate ranges, literal spelling and enclosing declaration containment when
capturing Documents. Include the collector in analyzer fingerprints so persisted/reused
analysis invalidates correctly. Deferred/unsupported input must not claim call coverage.
Existing source capture and cancellation checks remain in charge; no extra parser pool or
hidden call reparsing is introduced. C-family analysis initially reports no call capability.

## Portable structural projection

A `vizzi-core::structure` module constructs a bounded metadata index from one validated
Snapshot. Its interface returns source areas, paged inventory, written calls and candidate
uses/targets. Opaque symbol identities include native file/version/context/fact identity.
The index owns compact labels/ranges/native bindings, not an Arc to a retired Snapshot or
copies of source text. Queries do not read backing storage.

[Module identity](../visual/MODULES_TECH.md) adds a bounded, cached Rust module-declaration
pass over resident captured text when preparing the index. It reads captured Cargo
configuration and Python package metadata, with no mutable-source IO or build tooling.
Ordinary call queries reuse the prepared projection.

Bound admitted documents/declarations/calls and expose omissions, partial syntax and
unavailable call analysis. Index calls by terminal name, preserving all same-name ambiguity.
Area filters are normalized paths with component boundaries; a similarly prefixed sibling
must not leak into results. Candidate destinations favor the selected area, with finite
outside-area alternatives. Terminal-name matching is a discovery hint, never name resolution.
Every call site is evidence independent of whether a destination is found.

Use independent deterministic fixture names and domains, not Tract/Sketchlayer vocabulary.
Each projection admits 4,096 documents, 65,536 declarations, 131,072 call sites
and 8,192 area records. A response includes up to 24 inventory or area rows
and eight call or target rows. Over-limit metadata produces
explicit counts rather than a false complete inventory. Metadata allowances are not a
process-memory cap. Preserve per-language/context/coverage provenance.

## Native and browser adapters

A native application caches module bindings and one exact-file structural projection by
current SnapshotId. It prepares the repository projection when an operation needs
repository evidence. Snapshot acquisition and publication checks are brief. Construction
and queries run outside the HTTP event loop under bounded blocking work. Unknown fields
and input/body bounds fail clearly.

The Call workspace uses `POST /api/file-functions` for the exact-file chooser. The
request contains `snapshot`, normalized `path`, `search`, and `offset`. It returns
the ranked `Page<Entry>` with the selected file's `coverage`. An unavailable file path
returns 400, and an obsolete observation returns 409. The repository inventory at
`/api/structure` reports repository coverage and includes `scope_coverage` on scoped
inventory pages. The two searches share ranking and captured symbol identity.

The browser trial has one area/name search plus explicit inventory/call-site operations.
It renders source labels as text, a bounded inventory and a short reader-selected trail.
Candidate destination buttons are visually distinguished from the captured call spelling.
Reuse existing source drawer and saved investigation; no generic graph renderer or second
IDE outline is introduced. Responses use sequence/abort guards and source updates invalidate
old actions. The ordinary companion and question-search routes retain their defaults.

## Exact-file chooser measurements

An optimized Chromium run searched for `mutex_lock` in a 66,594-file Linux archive
at `cbbddb6b`. Each build had six timed samples after unrelated edits. Each chooser
started in a fresh browser context. The empty-refresh samples used separate loopback
requests on new observations.

| Step | Previous median | Updated median |
| --- | ---: | ---: |
| Submit search to matching row | 254.9 ms | 65.2 ms |
| Open result to source and calls ready | 17.2 ms | 197.7 ms |
| Submit search to source and calls ready | 272.0 ms | 263.6 ms |
| Empty refresh round trip | 252.37 ms | 0.97 ms |

The chooser shows results earlier. Opening the first bubble incurs repository preparation
when its structural requests need that projection. These samples measure browser DOM
readiness and loopback response time on one host.

## Validation and stopping condition

Use TDD for call extraction/validation, projection queries and native/browser behaviour.
Cover comments/strings versus actual calls, Rust/Python, same names, receivers, dynamic
callees, nested scopes, unsupported/partial/omitted calls, exact source bindings, scope
boundaries, cycles, stale queries and replacement. Run workspace tests/doctests, formatting,
Clippy and affected headless browser checks. Run focused and broader relevant mutation
checks at nice 10, one mutant/compiler/jobserver task and serial tests. Distinguish caught,
equivalent, unviable and timed-out variants.

Freeze the implementation and development outcomes before opening Sketchlayer source or
querying its reserved questions. First outputs precede source-audited answers. Compare
navigation operations/source inspections with ordinary editor/text search; label automated
source-aware replay separately from independent maintainer effort. Do not claim a model,
semantic call graph or generalization from successful synthetic fixtures. Finish correctness
work before optimized-build timing; stop owned hosts and use recording-only editor adapters.
