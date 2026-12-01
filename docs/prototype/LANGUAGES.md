# Language adapter and worker contracts

This reference describes source selection, analyzer ownership, and validity rules for
the native prototype. The core interfaces live in `vizzi_core::analysis`.

## Registered languages

`LanguageAdapter` supplies an immutable analysis context and
a factory for worker-owned `Analyzer` values. `Analyzer::analyze` consumes captured
bytes and returns path-independent analysis. Adapters must not execute project tooling.
`analyze_cancellable` returns complete analysis or abandons the attempt; built-in adapters
support checks during parsing and extraction. Existing adapters default to checks before
and after their complete operation. See [analysis cancellation](ANALYSIS_CANCELLATION.md).
[Optional syntax retention](SYNTAX_RETENTION.md) transfers owned tree/source state
between workers while keeping parsers worker-local.
They report unsupported encoding and syntax recovery through coverage and diagnostics.

`Languages::new` freezes each registered context. Empty/duplicate language names and
repeated context identities fail registration. An empty registry is valid. Registration
does not select source extensions; the [portable source policy](SOURCE_POLICY.md) does.
There is one configured raw context per assigned file in this host; the immutable
document model also permits multiple analyses.

The built-in syntax adapters specify written-call extraction when constructing their
worker-local parser. Simple call expressions are collected during declaration traversal.
An adapter can also analyze the completed tree, as Ruby does for lexical locals and
Rust does for source-local bindings. The shared call recorder owns source ranges and
limits. The structural capabilities response lists the registered analyzers that declare
written-call support. Individual files still report their own analysis coverage.

C# groups captured entry-point statements into a file-local function fragment. The
post-parse pass gives otherwise unowned calls a caller only when their ranges belong
to an actual top-level statement. Declared functions retain their own lexical scopes.
Target-typed construction and overloadable operator tokens retain their exact source
positions for provider lookup. Their token spellings stay outside the name-candidate
and written-reference indexes. Historical captures preserve these sites for reading
with the same provider-free limits as other captured calls.

`Languages::builtin` registers:

| Language | Selected inputs | Extracted declarations | Limits |
| --- | --- | --- | --- |
| Rust | `.rs` | Functions, types, modules, constants, statics, implementations, macro definitions | Raw source; no macro expansion, generated declarations or compiler resolution |
| Python | `.py`, `.pyi` | Classes and functions, including methods, nested and async functions | Raw syntax with written-call candidates |
| Ruby | `.rb`, `.rake`, `.gemspec`, `.ru`, Gemfile, Rakefile | Modules, classes, methods and constants | Raw syntax with lexical local-variable checks for bare calls |
| C | `.c` or explicit assignment inside enabled family scopes | Function/type definitions and every typedef alias | No preprocessing, include/type resolution, or compiler configuration |
| C++ | C++ suffix hints or explicit assignment inside enabled family scopes | C forms plus named classes/namespaces, using aliases, methods/operators with bodies | No template instantiation or overload resolution |
| JavaScript | `.js`, `.mjs`, `.cjs`, `.jsx` | Named functions, function-valued variable declarators, named classes and their methods | Raw syntax, including JSX, with written-call candidates |
| TypeScript and TSX | `.ts`, `.mts`, `.cts`, `.tsx` | JavaScript forms plus interfaces, enums and type aliases | Distinct grammars with shared extraction and candidate behavior. See the [adapter contract](ECMASCRIPT_TECH.md). |
| Java | `.java` | Named classes, interfaces, enums, records, annotation types, methods, and constructors | Raw syntax and written-call candidates. VS Code sharing can resolve calls and references in verified workspace source. |
| C# | `.cs` | Namespaces, named types, methods, explicit constructors, local functions, properties, fields, and events | Raw syntax and written-call candidates. VS Code sharing can resolve calls and references in verified workspace source. |

Java browsing works without a JDK or a project build. Methods and constructors with
bodies open as function bubbles. Bodyless methods appear in the outline and can be
semantic destinations. Raw call evidence covers written method invocations and
constructor expressions. Overloads keep separate source ranges and remain ambiguous
in name-only lookup. Test the raw adapter, call trail, and editor sharing against
captured Java source, including an overloaded method and UTF-16 positions.

Only UTF-8 source supports declarations. Python encoding cookies do not enable other
decoders. Grammar recovery sets `partial`; undecodable source sets `unavailable` and
remains a captured file. `syntax` describes grammar acceptance, not runtime validity.
Shared traversal generates lexical qualification, byte spans, and duplicate ambiguity.
Unique declaration identities survive position changes in either language.

The default host omits other extensions. Explicit C-family scopes capture C/C++
candidates, ambiguous headers, fragments, and CUDA source without inventing analysis.
Assigned C/C++ inputs now receive raw declaration analysis; ambiguous headers and CUDA
retain source-only coverage. Notebooks and LPC remain outside scope.
Counts describe selected capture scope, not every repository file. The
[C/C++ extraction reference](C_FAMILY_SYNTAX.md) defines exact forms, spans, and limits.

The [C/C++ policy](C_FAMILY_POLICY.md) distinguishes implemented source selection from
raw adapters and future configured analysis. Its [delivery plan](../plans/c-family.md)
records the remaining stages.

## Native source policy

`Directory::open` uses default source policy and the built-in registry.
`with_languages` accepts a shared `Arc<Languages>` with default capture rules;
`with_policy` also accepts explicit policy configuration. The CLI accepts source
scopes, exclusions, and raw C/C++ assignments. Browser configuration is not implemented.

Full discovery, targeted capture, event classification, and job dispatch use that same
directory policy. Root exclusions and symlink rules remain as specified by
[incremental capture](INCREMENTAL_CAPTURE.md). A baseline document whose extension is
no longer supported or whose context differs forces full reconciliation before unread
documents can be retained. Explicit extension changes through rename remove the old
document and select the new adapter.

A host's policy/registry is immutable for its lifetime, and startup always reconciles.
Snapshots retain capture-policy identity; a mismatch enforces complete discovery even
with an empty baseline. Native callers no longer need to manually request a full pass
after changing policy. Dynamic configuration reload and persisted snapshots remain
outside this host's current contract.

## Shared worker budget

`Engine::new` accepts 1–32 workers, defaulting to four in the CLI.
[Private periodic recovery](RECOVERY.md) reserves one of these workers while foreground
work uses the remainder; a single-worker host stays serial. Every refresh uses
one largest-file-first queue across all selected languages and at most that many
workers. A worker creates each needed analyzer lazily and owns it exclusively; there
are no independent per-language thread pools. Warm cache hits create no analyzers.
Each worker may retain a parser for each grammar it encounters during the attempt.

The host serializes foreground attempts and allows one private periodic verification
within the shared budget. Direct concurrent `Engine::refresh` callers each receive
their own per-attempt limit. This is a concurrency budget, not a hard RAM
limit. Capture still retains all selected bytes, and a single parser may need a large
tree. Per-file size limits, admission by memory estimate, and process-wide scheduling
remain open. Built-in parsing and extraction support cooperative cancellation; this
is not a hard deadline. Opt-in syntax retention uses a separate shared admission quota;
normal parser/capture allocations remain outside it.

## Analysis validity and failure

Cache keys combine captured content and context identities. Context fingerprints
include the adapter implementation, shared traversal/registration/model sources, and
the dependency lockfile. This conservatively invalidates old contexts when those
inputs change. Selection changes belong to capture policy; analyzer configuration and
implementation changes belong to context. Timestamps and suffixes alone do not establish
analysis validity.

Both cached and newly computed analysis must match the complete registered context.
`Document::capture` validates content identity, ranges, and fact keys before publication;
new output is validated before persistence. Invalid cache records are misses. Factory,
analysis, and validation errors fail the attempt; the host retains its previous
snapshot. Cache write errors remain nonfatal warnings. Valid content-addressed cache
entries produced during cancelled attempts can be reused later.

View and pinned-source responses use schema 2 for classification, policy identity,
encoding, and capture/analysis counts. Status/notifications remain schema 1. The browser
shows source-only reasons separately from encoding and grammar recovery; raw outlines
state that build-configuration coverage is unknown. See [API.md](API.md).
