# Language support and analysis limits

For users deciding what Vizzi can show for a project. Source browsing and call resolution
are separate capabilities; recognising a declaration does not imply resolving its calls.

| Capability | Python | Rust | Ruby | C/C++ |
| --- | --- | --- | --- | --- |
| Default source selection | `.py`, `.pyi` | `.rs` | `.rb`, `.rake`, `.gemspec`, `.ru`, Gemfile, Rakefile | [C-family suffixes](#cc) |
| Syntax-coloured source and declaration outlines | Supported within parser/view bounds | Supported within parser/view bounds | Modules, classes, explicit methods and constants | Raw syntax for assigned C/C++; ambiguous headers can be source-only |
| Written-call navigation | Semantic with Pyright; otherwise name candidates | Semantic with rust-analyzer; source-local bindings and candidate fallback | Semantic with Ruby LSP; otherwise name candidates | Semantic with clangd and compilation context; candidate fallback |
| Project-aware definitions and semantic references | Pyright provider | rust-analyzer provider | Ruby LSP; reference destinations cross-checked | clangd provider |
| Caller/reference search without a semantic provider | Written-call name candidates | Written-call name candidates | Written-call name candidates | Written-call name candidates |
| Source outside the configured repository | Locally available Python/stub captures through Pyright | Local captures through rust-analyzer | Local Ruby source reached through Ruby LSP | Local C/C++ captures through clangd |
| Language module/package cues | Recognised Python modules/packages | Captured Cargo target/module structure | Declared Ruby modules, including reopened namespaces | Not available |

## Execution entry-point landmarks

| Language | Recognised source convention |
| --- | --- |
| Go | Package `main` with a top-level `func main()` that has a body and no parameters, results or type parameters |
| Rust | Top-level `fn main` without parameters or generics, including async runtime attributes |
| C and C++ | Global `int main` definitions with the conventional no-argument or `argc`/`argv` signatures |
| Java | Non-private `void main` methods with a body and either no arguments or a single `String[]` or varargs parameter. Instance entry points require a class that needs no enclosing instance. No-argument and instance entry points require a compatible Java runtime. |
| C# | Top-level statements and conventional static `Main` methods with a body, a supported return type, and either no parameters or a single `string[]` parameter |
| Python | `__main__.py` and top-level `if` guards that require `__name__ == "__main__"`, including guards joined with other conditions by `and` |
| Ruby | Top-level guards comparing `__FILE__` with `$PROGRAM_NAME` or `$0` |
| JavaScript and TypeScript | Top-level `if (require.main === module)` and `if (import.meta.main)` guards |

These landmarks describe captured source. The active target, runtime version, and
conditional compilation can affect where a program actually starts.

## Go

Vizzi captures `.go` files and Go project metadata, including `go.mod`, `go.sum`,
`go.work`, `go.work.sum` and `vendor/modules.txt`. Syntax coloring, outlines, smart
reflow and written-call candidates work without a Go installation or a build. Outlines
include packages, types, methods, functions, signatures, constants and variables.
**Add function** opens functions and methods with bodies. Use a receiver-qualified
name such as `Meter::Read` to distinguish methods. Generic and selector calls
supply written names for candidate navigation.

Go bubbles share a package cue based on their directory and package declaration.
The nearest captured `go.mod` qualifies the label with the import path. History and
comparisons use the module declaration from the selected capture. The dependency
matrix can match written imports to captured packages in a module, a `go.work`
workspace, a vendored tree or a local replacement. Workspace replacements apply
across captured main modules, with precedence for `go.work`. Version-specific
replacements use directly required versions when they agree. Build tags and module version
selection come from the configured Go provider.

Managed `gopls` and VS Code sharing resolve definitions and references. They can
also open locally available Go standard-library and dependency source in independent
bubbles. [Configure Go navigation](../how-to/configure-language-servers.md#go-with-gopls)

## JavaScript and TypeScript

Default source capture includes `.js`, `.jsx`, `.mjs`, `.cjs`, `.ts`, `.mts`, `.cts` and
`.tsx`. Vizzi uses separate TypeScript and TSX parsers and supports JSX in JavaScript.
Browsing works without Node.js, a package install or a project build.

Outlines include named functions, named classes, variable-bound objects, and their
identifier-named or unescaped quoted methods. TypeScript also shows interfaces, enums,
type aliases and named signatures. Computed methods and anonymous argument callbacks
appear in the outline. Named function bodies and methods are available in **Add function**.

Direct calls, dotted member calls and constructor expressions provide written-call
candidates. A managed TypeScript language server or VS Code provider sharing can
resolve project-aware definitions and references, including aliases and inferred
types. Results are mapped to captured source. Without a provider, **Find references**
uses written-name candidates. [Configure JavaScript and TypeScript navigation](../how-to/configure-language-servers.md#javascript-and-typescript-with-a-managed-server)

Package labels and accents use the closest captured `package.json` within the
workspace. A missing or invalid name leaves the bubble neutral. Historical labels
use the manifest from the selected Git commit.

Managed TypeScript and VS Code sharing can open installed JavaScript or TypeScript
package declarations in independent dependency bubbles. The selected provider
determines whether a definition points to an implementation or a declaration file.

## Java

Vizzi captures `.java` files by default. Syntax coloring, outlines, and written-call
navigation work without a JDK or project build. Outlines include classes, interfaces,
enums, records, annotation types, methods, and constructors. Use **Add function** to
open methods and constructors with bodies.

Bubbles show their declared Java package and share a cue with other bubbles in
the same package directory. A captured `module-info.java` at the corresponding
source root qualifies the label as `module/package`. The cues also work in
function history and comparisons. [Module cues](../visual/MODULES_PRODUCT.md)

Written method calls and `new` expressions provide name candidates, including
separate candidates for overloaded declarations. An implicit record constructor
can lead to its record declaration. A [managed JDT LS server](../how-to/configure-language-servers.md#java-with-a-managed-server)
can resolve overloads and references across configured source roots. The
Workspace menu can import a Maven or Gradle classpath from captured build
descriptors and local caches. A
[shared VS Code Java provider](../how-to/configure-language-servers.md#java-with-vs-code)
uses the editor's project configuration. Vizzi checks results against captured
workspace files. Managed JDT LS and VS Code sharing can open local JDK and dependency
source archives in independent bubbles. [Configure Java library source](../how-to/configure-language-servers.md#open-java-library-source)

## C#

Vizzi captures `.cs` files by default. Syntax coloring and declaration outlines work
without the .NET SDK or a project build. Outlines include block-scoped and file-scoped
namespaces, named types, members, and local functions. Methods, explicit constructors,
and local functions with block or expression bodies can open in **Add function**.
Bodies inside preprocessor branches are included in these outlines and bubbles.

Bubbles use declared namespaces for shared labels and accents. A sole eligible captured
`.csproj` in the nearest project directory adds a project qualifier. History and
comparison cues use the selected capture's project context. [Module cues](../visual/MODULES_PRODUCT.md)

Written invocations and explicit `new Type(...)` expressions supply name candidates.
Overloads with distinct written signatures can be tracked independently through live
edits, history, and comparisons. The **Top-level statements** bubble groups the
captured entry-point statements and their calls. Target-typed `new()` and overloadable
operator tokens can open definitions when the configured language provider resolves
the operation. These tokens supply no name candidates. Casts and implicit conversions
are outside this call view. A managed csharp-ls server
or a shared VS Code C# provider can resolve definitions and references in captured
workspace source. The configured server's
project evaluation determines conditional symbols and generated dependencies for
semantic lookup. Raw browsing continues to show the captured syntax.
Managed csharp-ls can open decompiled NuGet and .NET assembly definitions in
dependency bubbles. Reference assemblies can yield declarations with stub bodies.
[Configure C# navigation](../how-to/configure-language-servers.md#c-with-a-managed-server)

## Python

Python does not need a runtime, virtual environment or language server for syntax browsing.
Vizzi does not run the program. The configured Pyright provider resolves imports, aliases
and inferred receiver types. Without it, navigation matches captured written call names.
Neither mode establishes dynamic runtime dispatch.
Aliases, decorators, inheritance, generated code and callbacks can limit or mislead a
name-only match. The UI preserves candidate status when opening one.

When no semantic provider is configured, **Find references** falls back to written-call
candidates; it does not enumerate all assignments, imports or callback uses. See
[call destinations and references](../explanation/call-destinations.md).

## Rust

Raw syntax works without a project build. Some unambiguous same-file `self.method()`
calls resolve directly from syntax. Other name matches remain candidates unless the
[configured rust-analyzer provider](../how-to/configure-rust.md) supplies stronger evidence.

The provider uses offline Cargo metadata and captured source. Build scripts, procedural
macros and check-on-save builds are disabled. Dependency and standard-library source must
already exist on disk. Macro-generated declarations, conditional configurations and
unsupported project/syntax forms can remain unavailable. Static resolution is not a
runtime call trace.

With the VS Code extension, editor-resolved Rust dependency and standard-library source
can also open as captured bubbles. A provider-reported function range can admit methods
using newer syntax such as `[const]` bounds when native parsing misses them. The original
text is retained, while raw call analysis inside that function can remain unavailable.
VS Code also supplies workspace-installed JavaScript and TypeScript package source.

## Ruby

Basic browsing does not need Ruby or a project build. The syntax adapter preserves class,
module, ordinary/singleton method and constant declarations. Bare method names are
distinguished from lexical locals, including parameters, block bindings and assignments.
Receiver calls, arguments, punctuation names and endless methods use exact source offsets.
The local-binding allowance is 4,096 names per file; when exceeded, bare-call evidence is
omitted while explicit calls remain available within the shared call limits.

The optional [Ruby LSP provider](../how-to/configure-language-servers.md#ruby-with-ruby-lsp)
uses captured source, existing RubyGems and private startup configuration. Method reference
results retain only unique verified definition matches. Dynamic dispatch, metaprogramming,
generated methods, custom load paths and unavailable libraries can limit coverage. Operators
expressed implicitly, such as `a + b`, are not enumerated as method calls. ERB/RBS parsing
and reproducing the complete Bundler environment are outside this initial support.

Module accents describe captured declared namespaces, not runtime aliases or file-based
packages. A class without an enclosing module remains neutral. Ruby source can be explored
alongside the other supported languages in the same repository.

## C/C++

C/C++ source capture is enabled by default. Vizzi assigns C to `.c` and C++ to
`.cc`, `.cpp`, `.cxx`, `.C`, `.c++`, `.hh`, `.hpp`, `.hxx`, and `.h++`.
Ambiguous headers (`.h`, `.H`) and fragments (`.inc`, `.inl`, `.ipp`, `.tpp`) are
source-only until assigned a language. CUDA (`.cu`, `.cuh`) is source-only.
Raw syntax works without build configuration. The optional clangd provider uses an
existing compilation database or flags file for semantic lookup. Ordinary function
prototypes and method declarations are available for navigation. Implicit constructor
and operator calls and some generated or unsupported syntax fall outside written-call capture.

See [C/C++ source settings](../how-to/browse-source.md#show-cc-source) to narrow capture
or assign header syntax.

[Configure language servers](../how-to/configure-language-servers.md) for setup and
project-context requirements. Returned declarations can be stubs or headers rather than
implementation bodies.

## Shared limits

Vizzi uses its own source policy. Capture excludes root `.git` and `target`, and
`node_modules` at any depth. Other paths ignored by Git are not automatically excluded;
use `--exclude-source` for virtual environments, generated source or vendor trees you
do not want in the reading scope. Cargo lockfiles and Python project settings participate
in change detection. Ruby lockfiles and runtime selection metadata are captured as
project context without execution.

Vizzi also captures Compose text for browsing and the [service map](../how-to/inspect-services.md).
This covers `compose` and `docker-compose` with a lowercase `.yaml` or `.yml`
extension, including variants such as `compose.dev.yaml` and `docker-compose-test.yml`.
Kubernetes discovery includes lowercase `.yaml` and `.yml` files under folders
named `k8s`, `kubernetes` or `kubernetes-manifests`. Elsewhere the filename stem
must end with `.k8s` or `.kubernetes` or be one of `k8s`, `kubernetes`,
`kubernetes-manifests`, `service`, `pod`, `deployment`, `replicaset`, `statefulset`,
`daemonset` or `configmap`. Backstage catalogue descriptors use the stem
`catalog-info` or a stem ending in `.catalog-info` or `.backstage` with
the same lowercase YAML extensions. Compose and catalogue descriptors
keep their own classifications inside Kubernetes folders.

Captured YAML uses the same syntax colours and smart wrapping in Browse,
declarations and pinned excerpts. Wrapping favours collection boundaries,
keeping quoted values and block scalars intact. Invalid YAML retains
its original lines.

These rules apply before opening the service map. Captured YAML is browsable
even when it contains resources that discovery skips, including Secrets.
Use `--exclude-source` to omit sensitive files or directories before capture.
Environment files are not automatically selected.

Vizzi captures `.proto` files as browsable source. The service map reads service
and RPC declarations on demand. [Find code](../how-to/inspect-services.md#follow-an-address-into-code)
uses the built-in syntax grammars across supported source languages, independently
of whether a language server or editor supplies semantic navigation.

Vizzi captures `.json` files by default and colors keys, strings, numbers, booleans, and
`null`. Comments are colored in JSON configuration files that use them. Known project
files such as `package.json` and `tsconfig.json` also supply project context.
The live Source browser admits other JSON files in order of depth, then path, up to
8 MiB per file, 16 MiB total, and 1,024 files. These files use resident storage,
including when source spooling is enabled.
`compile_commands.json` uses these same browsing limits. Managed clangd reads its
selected compilation inputs separately.

Workspace capture does not follow source-file symlinks. Unsupported encodings, parser
recovery, deferred analysis, projection limits and missing dependency source are distinct
availability states. Source may be readable even when analysis is unavailable.

Only configured, captured source participates in a query. Results can omit generated,
unindexed, external or unsupported code. No callers/references, or an empty outline,
does not establish that code is unused or absent from a running program.

Explore's repository index admits up to 4,096 documents, 65,536 declarations
and 131,072 call sites. Individual files can supply up to 4,096 extracted
calls each. If repository coverage is limited, [search a specific file](../how-to/follow-a-call-trail.md#open-a-function)
to use its own projection.

Large-repository interaction and cross-browser support are still being qualified. The
current user documentation is checked on Linux with Chromium, not a performance or
platform guarantee for every repository.

The shared Python, Ruby, C-family, Java, and TypeScript semantic mirror admits up
to 8 MiB per source file and 128 MiB of source per provider workspace. Semantic
lookup is unavailable above those bounds. Ordinary captured-source browsing has
separate limits. Local dependency captures retain at most 2 MiB per file, 32 MiB
total and 32 retained captures.
