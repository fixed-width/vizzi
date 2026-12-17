# Command-line options

For users looking up launch and analysis options. Build instructions are in
[installation](../how-to/install.md); operational examples are in
[run a project](../how-to/run-workspace.md).

```text
vizzi [--root DIR] [--cache DIR] [options]
vizzi init [--root DIR] [--config FILE] [--exclude PATH] [--enable ID]
           [--use-source-spool] [--json] [--write]
```

The HTTP server binds to `127.0.0.1`. It prints the address it actually uses. Browser
assets are embedded in the executable. There is no separate frontend server.
`vizzi --help` (or `vizzi -h`) prints grouped option descriptions, defaults, constraints
and launch examples without starting the server or creating cache data.

See the [CLI and TOML correspondence](configuration.md#cli-and-toml-correspondence)
and [language-server keys](configuration.md#language-server-keys) for the exact
configuration path of each option and the settings available only in files.

## Project setup

`vizzi init` inspects the project without starting the host, indexing source
or launching language servers. With a terminal on both input and output it
prompts for choices and confirmation. With redirected input or output it
prints a preview. Either `--json` or `--write` disables prompts.

| Option | Meaning |
| --- | --- |
| `--exclude PATH` | Append one exact suggested folder to `source.exclude`. Repeatable. |
| `--enable ID` | Select a detected launcher for an unconfigured provider. Repeatable. |
| `--use-source-spool` | Select the calculated temporary disk capacity after exclusions. Refused when disk space cannot be verified, the inventory is incomplete or the spool setting is explicit. |
| `--json` | Print launch diagnostics, inventory, providers, proposed additions, destination, any save restriction and save status as JSON. |
| `--write` | Save the selected additions without prompting. Combine with `--json` to also report the result. |

Provider IDs are `pyright`, `rust-analyzer`, `typescript`, `clangd`, `gopls`,
`ruby-lsp`, `jdtls` and `csharp-ls`. Setup checks for launcher files on PATH.
It leaves relative and project-local matches for manual review.

The `preview.resources` object reports CPU availability, estimated memory
headroom, free cache disk space, the number of files above the analysis
input allowance and the suggested storage capacity. Missing measurements
are `null`. See [resource estimates](configuration.md#resource-estimates).

The inventory shows up to eight top-level folders and 128 exclusion suggestions
ordered by source bytes. Nested matches count once under the outermost suggestion.
Documentation, metadata and other browsing candidates are counted separately
before any capture limits. The source size warning uses the launch matrix file
limit. See [project setup](../how-to/configure-vizzi.md#set-up-a-project).

## Launch and integration

| Option | Default | Meaning |
| --- | --- | --- |
| `--config FILE` | Nearest eligible `vizzi.toml` through the Git checkout root | Select a TOML file for this launch. CLI values override file values. Source-rule lists append. See [configuration files](configuration.md). |
| `--root DIR` | Current directory | Directory to inspect, without searching parent directories for a repository. Git review uses a repository root; Rust semantic navigation uses a Cargo project/workspace. |
| `--cache DIR` | Platform user cache, scoped to the source root | Override the cache directory. Must be outside the inspected root, including through symlinks. See [cache locations](storage.md#cache-location). |
| `--matrix-cache-file FILE` | `dependency-matrix.json` in the workspace cache | Override where Vizzi caches Dependency matrix scans across restarts. The file must be outside the source root. See [matrix cache](storage.md#dependency-matrix-cache). |
| `--state-file FILE` | Session memory | Persist native application state, including saved locations, notes and reader connections. The file must be outside the source root and the analysis cache. See [storage and persistence](storage.md). |
| `--workers N` | Up to 4 available CPUs | Shared analysis worker count, from 1 to 32. Falls back to 4 when detection fails. |
| `--port N` | `7474` | Local HTTP port. `0` requests an available port; its address can change between runs. |
| `--editor-connection FILE` | Plugin-managed | Bind return navigation to the exact launching window; overrides the standalone editor without fallback. Command-line only. |
| `--editor-code EXECUTABLE` | `code` | VS Code launcher path/name. This accepts an executable, not an executable plus shell arguments. |
| `--rust-analyzer EXECUTABLE` | Disabled | Optional Rust definition/reference provider. Dependencies and toolchains must already be available locally. |
| `--vscode-connection FILE` | Disabled | Reuse providers through the Vizzi VS Code plugin. Replaces the file's provider settings. Managed-server and project flags conflict. |
| `--pyright EXECUTABLE` | Disabled | Pyright-compatible Python stdio language server. |
| `--gopls EXECUTABLE` | Disabled | Installed gopls executable for Go definitions and references. Requires `go` on PATH. |
| `--ruby-lsp EXECUTABLE` | Disabled | Installed Ruby LSP executable. Uses a private bundle configuration and local gems; project add-ons are disabled. |
| `--python-path INTERPRETER` | Server default | Python interpreter/environment; requires `--pyright`. |
| `--clangd EXECUTABLE` | Disabled | C/C++ language server. Requires existing compilation context. |
| `--typescript-server EXECUTABLE` | Disabled | Native language server from the installed TypeScript 7 or newer `tsc` executable. |
| `--csharp-ls EXECUTABLE` | Disabled | C# provider. Explicitly opts in to loading projects with MSBuild for this launch. |
| `--csharp-solution PATH` | Automatic selection | Captured `.sln` or `.slnx` relative to the root. Requires `--csharp-ls`. |
| `--jdtls EXECUTABLE` | Disabled | Eclipse JDT LS launcher for Java definitions and references over captured source. |
| `--java-source-root SCOPE` | `.` | Repeatable source directory relative to `--root`. Requires `--jdtls`. |
| `--java-library JAR` | None | Repeatable local binary JAR for JDT LS. Paths must omit glob characters. A sibling `-sources.jar` supplies attached source when available. |
| `--compile-commands FILE` | Root database or flags file | Captured compilation database; requires `--clangd`. |
| `--help`, `-h` | — | Print usage and exit. |
| `--version` | — | Print the build version and exit. |

Relative root, cache, matrix cache file and state file overrides resolve against the
process's current directory.
Paths supplied by a config file resolve against its directory; source scopes still use
the selected root. `--help` and `--version` exit before opening the config file.
`--investigation-file` remains an alias for `--state-file`.

`vizzi --version` prints `vizzi VERSION`. Release builds use the release tag without its
leading `v`. Local builds use Git's description of the source revision and append
`-dirty` when tracked files have changed. Builds without Git metadata use the Cargo
package version.

## Source selection

| Option | Meaning |
| --- | --- |
| `--c-family-root SCOPE` | Limit C/C++ candidate source to the specified relative files or directories. The default is the whole workspace (`.`). |
| `--syntax-language SCOPE=c` or `SCOPE=cpp` | Assign raw C/C++ syntax for a scope, including ambiguous headers. |
| `--exclude-source SCOPE` | Exclude a file/subtree from capture across all languages. |

These options are repeatable. Scopes are relative to `--root`; absolute paths and traversal
are rejected. Language assignments must overlap a selected C/C++ scope. More specific
assignments win, and conflicting assignments at the same scope fail startup. The
[language reference](languages.md) describes the resulting coverage.

If access to a file or subdirectory is denied, Vizzi skips it and continues
indexing readable source. Browse shows **Partial index** and lists up to eight
affected paths. The same count and examples appear in
`measurements.permission_denied` in `--once` output and workspace status.
After access is restored, the next full scan clears the warning. Use
`--exclude-source` for directories you intend to leave out. An inaccessible
workspace root still prevents indexing.

## Resource controls

All three controls below default to `0`, which disables that optional mechanism. They
are independent controls, not a process-memory limit.

| Option | Meaning |
| --- | --- |
| `--syntax-cache-mib N` | Weighted budget for retained syntax trees. This is not a heap/RSS cap. |
| `--analysis-input-mib N` | Budget for active analysis input bytes. Files can become deferred when admission is unavailable; it is not a whole-process memory cap. |
| `--source-spool-mib N` | Capacity of private session backing storage for captured source. It is not durable pinned-version storage. |

Larger repositories and long/generated files can encounter other source, declaration or
view limits. Labels expose unavailable or omitted coverage; zero results are not proof
of complete analysis.

## Diagnostics

`--once` performs one capture, prints a JSON status report and exits. `--stdio` starts a
live diagnostic process accepting one JSON request per stdin line rather than an HTTP
listener. The options are mutually exclusive; both use the normal root and cache defaults.

The diagnostic protocol is a contributor interface. Its request envelopes, pinned views
and streaming limitations are documented in the [host API reference](../prototype/API.md).
