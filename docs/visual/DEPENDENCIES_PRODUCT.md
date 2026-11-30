# Dependency source in the working set

For readers following a call beyond the selected repository. A definition supplied by a
supported language provider can open local dependency source beside its caller. Capture
only reached files; do not scan or add dependency trees to the repository map/search.
Multiple genuine targets still use the chooser. Missing source stays unavailable.

Show a dependency/package label and version when known. Source, line numbers, styling,
reflow, copying, paging, call actions, layout and minimap navigation work as for repository
bubbles. Keep source identities separate even when relative filenames coincide.

Dependency bubbles retain captured bytes. Opening a definition again may capture a newer
version. Rebinding the repository observation must not silently substitute new dependency
bytes. The initial slice does not watch dependency directories. Explain this through the
captured dependency status; keep the existing editor handoff when its bytes still match.
Saved-location support remains repository-only in this slice; the visual layout retains
dependency references. Reload restores retained captures/references where still available;
expired or changed source remains explicit.

Configured [Pyright/clangd providers](LANGUAGE_SERVERS_PRODUCT.md) also admit locally
reached Python/stub and C/C++ source through the shared catalog. Rust uses the opt-in
rust-analyzer provider: cached registry/Git sources,
local path dependencies and installed standard-library source when the server can resolve
them. Keep local Cargo path dependencies valid in the private mirror. No fetches, downloads,
repository builds, build scripts or procedural macros. Other languages need their own
definition/discovery support; do not infer dependencies from arbitrary directories.

Managed TypeScript and VS Code sharing can open source and declaration files from
installed JavaScript and TypeScript packages when their provider supplies a definition.
A reached file must resolve to a regular file in an installed package under the
workspace's `node_modules` layout. The dependency bubble identifies the package and
its version from local metadata. Calls and references can continue from that capture.
An absent package or a link whose target leaves the installation scope appears as
outside source. Dependency capture uses the shared catalog bounds.

Managed JDT LS and VS Code Java sharing can open attached JDK and library archive entries.
Vizzi checks the returned source against the local archive before opening a bubble.
The capture can reopen from the archive. After a restart, it can resume semantic
navigation by replaying its unchanged caller trail against the available
classpath and checking each resulting archive member. Archive entries use the
captured source view for reading and copying. VS Code sharing can follow calls and
references from a verified archive document and reopen it at the captured line
in the originating VS Code window. If the provider's document or attachment changes,
follow the original call again.

Validate exact source/location binding, dependency-to-dependency call steps, same-named
files, stale replies/configuration, unavailable sources, bounded retention, reload and
verified editor handoff with small fixtures and a real installed provider.

Managed csharp-ls can open a definition in a locally resolved NuGet or .NET assembly
as a dependency bubble. The bubble shows the assembly name and identifies the text
as decompiled code. The definition must identify a declaration in the returned text.
The bubble stays readable while the capture is retained. Calls in decompiled code can
use the active server session while its project and text match. For a same-type helper,
matching server signatures can confirm a unique declaration in the same document.
Semantic references require a repository use that resolves unambiguously to the assembly
declaration. Follow the original call again after a server restart or project change.
These bubbles have no physical source file for editor navigation.

Declaration extraction remains a capability limit. In particular, some recent Rust
`[const]` trait-bound syntax is not recognized by the pinned Tree-sitter grammar even
when rust-analyzer resolves its location. Without a checked editor range, such a target stays outside admitted declarations;
it must not open an unrelated same-name function. Shared editor analysis can instead
supply an exact, source-checked function range for that target. Native call highlighting
inside such a function may remain unavailable. Dependency module labels can also be
unavailable; package provenance is shown independently of module membership.
