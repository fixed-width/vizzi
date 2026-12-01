# Dependency matrix architecture

Read the [behavior contract](DEPENDENCY_MATRIX_PRODUCT.md) first. A DSM is a directed
adjacency matrix over a chosen group of elements. Its architectural use is described
by [Sangal et al.](https://groups.csail.mit.edu/sdg/pubs/2005/oopsla05-dsm.pdf).

## Evidence and projection

The portable projector consumes a single immutable `Snapshot`. Each language supplies
syntax recognition and a deliberately restricted rule for mapping the written reference
to paths. The common pipeline admits only captured targets and retains kind, written
text, path, line, file ID and version. It builds sparse cells and keeps ordering and
grouping independent of evidence identity. Directory membership comes from captured
paths.

| Source family | Evidence admitted |
| --- | --- |
| C and C++ | Quoted includes linked to an exact source-relative captured path. Include search paths, macros and conditional compilation require compiler evidence. |
| JavaScript, TypeScript and TSX | Static imports and re-exports with explicit local paths, including TypeScript import-equals and explicitly written cross-language asset paths if captured. Package resolution, extensions inferred by loaders and aliases require a configured provider. |
| Python | Explicit relative from-import module names within a captured package chain, including a package at the workspace root. Ambiguous module/package pairs and imports whose module name is omitted remain unsettled. |
| Ruby | Unqualified written `require_relative` with a single simple string argument and a unique captured Ruby path. The relation records the call's spelling. |
| Rust | File-scope external module declarations and literal file-scope `include!`. A plain module name checks the two possible file layout origins, yielding evidence only for a unique captured candidate. A literal path attribute narrows the search, including when its name uses a raw identifier. Build-conditioned paths remain unsettled. |
| Java and C# | Written type and call positions resolved by the configured provider to captured files. |
| Other languages | Files remain visible as axes and count as unsupported for outgoing evidence. |

The query runs on demand over resident capture bytes with standalone reuse of the
registered Tree-sitter grammars. Lexical rules run independently of semantic providers.
The Java and C# rules use their configured provider and its existing project context.
Each rule defines its coverage and evidence without changing matrix grouping or
source navigation.

A page has at most 32 axes. Lexical and semantic parsing each admit up to 1,024
source files and 8 MiB per query, with a 256 KiB limit per file. It considers at most 128 recognized references per
file and retains at most 12 source samples per cell, with a first sample guaranteed
for each populated cell and a shared allowance of 1,024 additional samples. Coverage
reports parsing recovery, truncation, unavailable source, ambiguous targets and
misses. The HTTP route queues lexical-only and semantic work separately outside
publication locks. The browser discards superseded responses and uses the existing
pinned source-window route for excerpts. Current evidence also links to Source browser.
The embedded matrix attaches through the shared delivery adapter. File, call and review
actions route through the existing view transitions. Evidence links navigate in the
embedded frame so the editor sandbox can keep its existing permissions.

The dependency order uses strongly connected components of the observed axis graph.
Components with no outgoing edge to an unplaced component go first, with original path
order as the tie-breaker. Intra-component edges between distinct axes mark observed
cycles. The browser uses a native table for the bounded projection, with sticky axes
and a separate evidence inspector.

## Validation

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

## Java and C# semantic evidence

The portable projector selects bounded written type and call positions. The native
host resolves them using the configured provider's captured-source definition seam.
Native providers verify the snapshot and return repository locations through their
ordinary semantic transport. The matrix query uses a repository-only lookup, so a
reported archive, virtual or dependency location contributes to coverage without
admitting source. Evidence retains the provider context from the lookup. If the
provider context shifts for a language during a query, the host rejects the projection.

A query admits at most 24 semantic requests per file and 48 per language per page.
Each language has four seconds to start further lookups after its first lookup.
Client cancellation stops new lookups. A server already handling a request uses its
existing startup and request timeouts. Replacement semantic queries wait for that
work to finish. Lexical-only scopes can load independently. Managed provider admission
uses the same source rules as navigation. Semantic scope changes require the current
capture, and a superseded capture asks the reader to refresh.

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
