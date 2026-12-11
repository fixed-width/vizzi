# Native language-server integration

Contributor reference for [the behaviour contract](LANGUAGE_SERVERS_PRODUCT.md).

`definitions::Provider` remains the definition/reference seam. `language_servers::Servers`
routes by native captured language and owns the shared dependency catalog. Rust retains
its Cargo-specific adapter. Python, Ruby, Go, C-family, Java, C# and TypeScript profiles use a shared captured-project
mirror and lookup implementation. Executables are chosen by native launch configuration,
never browser input.

Each managed profile declares its source languages and owns project inputs, startup
settings, external source admission, and result rules. The shared project module owns
the private mirror, document synchronization, and captured-source verification.

An optional native connection file selects `editor_bridge::Bridge` behind the same
Provider interface for all supported languages, including Java, JavaScript, TypeScript
and TSX. Managed options are then rejected before
startup. The [configuration contract](../configuration/TECH.md) defines transport,
ownership, source checks and the VS Code plugin. The remainder of this document covers
Vizzi-managed servers and their captured mirrors.

The stdio client separates initialization options, configuration-section values, process
arguments and readiness. Rust uses its quiescence notification; standard servers do not
wait for a Rust-specific event. Framing, response correlation, UTF-16 conversion, deadlines,
result bounds and refusal of edit/execute requests stay shared.

Project mirrors are bounded and reuse unchanged documents. didOpen carries the actual
language ID; changed/deleted captures use change/close and filesystem notifications.
Rust and the ordinary managed text sessions reuse a fully applied observation for
subsequent lookups. Their mirror records a new observation after its source
synchronization succeeds. Ordinary lookups check project inputs and dependencies
per request. Streamed Dependency matrix enrichment prepares project inputs on the
first live lookup per managed session and rechecks the inputs before publication.
Lookups still check live dependencies and verify mirrored bytes when required by
the provider. The TypeScript adapter tracks installation roots in the mirror's
configuration and checks them around prepared requests.
Python/C-family versioned diagnostic acknowledgements gate changed-document lookups.
Go uses ordered document synchronization and checks mirrored bytes before accepting
definitions and references. The Go profile fingerprints captured module and workspace
files, relocates local module paths for the mirror, and admits verified Go source
from locally resolved dependencies. It starts gopls with a local toolchain and
offline module settings.
Ruby LSP uses its indexing progress, full-capture reopen and an ordered document-symbol
request; this avoids sending unsupported un-ranged changes to its incremental-only API.
Ruby reference locations are checked against unique definitions and declarations are
excluded. Ruby bodies take precedence over accompanying RBS signatures. Project-input
digests include the shared input implementation, the provider profile, and frozen metadata.
An input digest change can require reopening a dependency from its caller for semantic lookup.
Python JSONC/TOML settings and inherited configuration preserve project/source and
environment paths through translation. Clangd
receives a translated database/flags file; compilation commands are data, not shell execution.
The TypeScript profile supplies language IDs for JSX and TSX, consumes captured
project settings and reopens the project when relevant source or settings
change. [Managed TypeScript profile](../prototype/ECMASCRIPT_TECH.md#managed-typescript-server)

JDT LS waits for `language/status` with `ServiceReady`. Its Eclipse configuration
and workspace state are temporary siblings of the source mirror. Source-root
mode disables project import and automatic builds. Its input identity includes
Java source bytes, so source edits restart that server and refresh results for
unopened files.

The Workspace menu's Java import action sends a same-origin request for the
current snapshot. Only that request can prepare an import-enabled mirror.
The mirror admits the captured Maven or Gradle descriptors and JDT LS uses the
local build caches in offline mode. Vizzi checks that the server loaded a Java
project of the selected build type, rejects Maven resolution errors, and verifies
mirrored source bytes before activating it. Gradle resolves the captured
`gradle-wrapper.properties` against its completed distribution cache, including
custom cache bases and paths. It supplies the installed distribution and any
configured Gradle JVM to JDT LS with Wrapper downloads disabled. For projects
without a Wrapper, Gradle uses `GRADLE_HOME` or `PATH`. The classpath context uses the current
build-descriptor digest at activation. Java edits synchronize inside that
session and build edits require another explicit import. Recoverable errors keep
the active import. An exited server requires another import. Ordinary requests
never restart an import-enabled server.

Virtual Java destinations can enter the dependency catalog through a verified
local source archive. LSP positions recognize LF, CRLF, and CR line endings in
captured bytes.

The C# profile uses csharp-ls 0.29 project-loading progress over stdio. It copies
captured solutions, C# projects, MSBuild imports, and .NET configuration into the shared
private mirror. It validates explicit imports transitively before launching csharp-ls.
The captured C# paths, contents, and project input digests identify a session.
The configured executable can run a design-time build and restore on the mirror.
The mirror is a source snapshot and the executable runs with the user's privileges.
For a TOML-selected launcher, the native provider router waits for an independent
project-loading decision. It admits managed C# to foreground and background lookups
only after approval. A same-origin workspace action saves the decision in the user
configuration directory, scoped to the workspace directory and resolved launcher
path. Vizzi pins that path for the lifetime of the host. Hosts read the shared
decision before admitting new work. Saving a decision and spawning the server use
the same lock, so revocation takes effect even while a lookup prepares its mirror.
The CLI launcher selection authorizes the current process without saving a decision.
Use disk-backed requests so opening a loose C# buffer cannot change MSBuild project
membership. Wait up to two minutes for project-load progress. Verify caller and returned
source bytes against the capture before admitting results.
Virtual and external C# results count as outside. Exercise project selection, load
readiness, project conditions, and cross-file definitions and references with a
protocol fixture and a real csharp-ls installation.

Semantic locations map to exact captured identifiers. Returned external local files enter
the bounded catalog, are synchronized and verified, and lookup repeats before trusting a
new capture. Captures evicted by the catalog become outside results rather than unrelated
local choices. Retired external documents close in the server; semantic context includes
known external versions. No analysis claims runtime dispatch.

Native Python project metadata and Cargo lockfiles are captured for change detection.
Clangd fingerprints its compilation database or flags independently of source capture.
Python stubs participate in source capture. C/C++ call
facts and declaration identifiers use the shared source-position model; raw declarations
do not become semantic bindings by name. Compilation coverage remains separate from raw
syntax classification.

The deterministic client peer checks configuration namespaces and a server without Rust
status messages. Real Pyright/clangd fixtures cover conflicting receiver names, imports,
function-value references, captured/live byte divergence, local dependencies, header
declarations and C/C++ definitions. The browser integration checks the same navigation
and incremental reference behaviour through the public interface.
Set `VIZZI_JDTLS` to a JDT LS launcher to include real Java checks in the native
language-server tests and the Chromium suite.
For the Maven import fixture, set `VIZZI_TEST_MAVEN_IMPORT=1` and give JDT LS a
local Maven repository with the lifecycle plugins for a default Java project.
A successful `mvn package` in a disposable default Java project with the same
Maven version can populate that cache. The test creates its own dependency JAR.
Set `GRADLE_HOME` to a compatible local distribution to exercise the real
Gradle fixture and browser action.
For the cached-Wrapper case in either suite, set `VIZZI_TEST_GRADLE_WRAPPER_URL`
to the distribution URL already provisioned under `GRADLE_USER_HOME`. Set
`VIZZI_TEST_GRADLE_JAVA_HOME` to exercise a separate Gradle JVM.
