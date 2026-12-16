# Configuration files

For users looking up persisted native launch settings. See the
[annotated TOML example](../../vizzi.example.toml) and the
[launch settings guide](../how-to/configure-vizzi.md).

`--config FILE` selects one TOML file for the current launch. Without it, Vizzi finds the nearest
`vizzi.toml` from the current directory through the Git checkout root, including linked
worktrees and submodules. Outside Git or with invalid checkout metadata, it checks
only the current directory. Discovery uses the working directory even when `--root`
points elsewhere.
The file is read once at startup and is limited to 1 MiB. Unknown keys, duplicate keys,
incorrect types and invalid effective settings are errors. Help and version requests skip
config loading. A second `--config` is an error.

## Config trust

The first interactive launch offers to trust the discovered file's repository or use
defaults. Vizzi saves the choice in its user configuration directory. Both choices
apply to the local Git repository and its registered linked worktrees. Outside Git the
decision belongs to the directory containing `vizzi.toml`.

Run `vizzi trust` to grant trust or `vizzi untrust` to clear the saved choice from the
project directory. Noninteractive launches, `--once`, and `--stdio` use the saved
choice and default to skipping an undecided config. An explicitly selected file
applies to a single launch. Config selection status goes to stderr.

## Precedence and paths

Built-in defaults apply first, then the file, then explicit command-line options.
Scalar options on the CLI replace file values. Repeated CLI source-selection options
append to their file arrays; normal scope specificity and conflict checks apply.
Every selected file applies its `[language-servers]` and `editor-code` settings.
Editor-supplied connections and native launch flags can override those settings.

In TOML file and executable paths, use `~` for your home directory or `~/path` for a
path inside it. Config loading fails if Vizzi cannot determine an absolute home directory
for such a path. Shell commands and environment-variable references are literal text.

Relative file paths resolve from the configuration file's directory, including a relative
`root`. An omitted root uses the process's current directory. Bare executable names use
PATH. Workspace-relative settings such as source scopes, Java source roots, and C# solution
paths use the selected root. Relative CLI paths use the process's current directory.
Shells that support tilde expansion can expand unquoted arguments such as
`vizzi --config ~/settings/vizzi.toml` before launching Vizzi.

## Top-level keys

| Key | TOML type | Corresponding option/default |
| --- | --- | --- |
| `root` | String path | `--root`; current directory |
| `cache` | String path | `--cache`; platform workspace cache |
| `matrix-cache-file` | String path | `--matrix-cache-file`; `dependency-matrix.json` in the workspace cache |
| `state-file` | String path | `--state-file`; session memory |
| `workers` | Integer, 1–32 | `--workers`; 4 |
| `port` | Integer, 0–65535 | `--port`; 7474 |
| `editor-code` | String executable | `--editor-code`; `code` |
| `syntax-cache-mib` | Nonnegative integer | `--syntax-cache-mib`; 0 |
| `analysis-input-mib` | Nonnegative integer | `--analysis-input-mib`; 0 |
| `source-spool-mib` | Nonnegative integer | `--source-spool-mib`; 0 |
| `c-family-root` | Array of strings | Repeated `--c-family-root`. An omitted or empty list selects the whole workspace. |
| `exclude-source` | Array of strings | Repeated `--exclude-source`; empty |
| `syntax-language` | Array of `"SCOPE=c"`/`"SCOPE=cpp"` strings | Repeated `--syntax-language`; empty |

Resource controls retain their [CLI meanings and limits](cli.md#resource-controls).
`investigation-file` remains an alias for `state-file`. Use one spelling per file.
`once`, `stdio`, `help`, `config` and `editor-connection` are command-line-only and are rejected as file keys.
`--editor-connection FILE` is supplied automatically by editor plugins and binds return
navigation to the launching window, overriding `editor-code` without fallback.
The config file holds launch settings; [browser preferences and saved state](storage.md)
have separate storage.

## Compare base

The optional `[compare]` table accepts one string key, `base`. This pre-fills
**Base revision** in Compare. Use a local Git revision, such as `main`, `v1.0`,
`HEAD`, or a full tracking ref.

```toml
[compare]
base = "refs/remotes/upstream/main"
```

The browser reports an unavailable configured revision beside the field. Enter
another local revision there for an individual comparison. Omit `base` to use
[automatic suggestions](../how-to/review-local-changes.md#choose-a-base-revision).

## Dependency matrix limits

The optional `[limits.dependency-matrix]` table accepts nonnegative integers.
Omitted keys use their defaults. The limits apply to all languages, including
analysis from Vizzi-managed servers and editor-shared providers.

| Key | Default | Meaning |
| --- | --- | --- |
| `semantic-positions-per-file` | 256 | Maximum number of source positions selected for language-server lookups in each file. Zero selects no positions and leaves source-based evidence available. |
| `external-columns` | 64 | Maximum number of external dependency columns shown per page. Zero hides those columns and keeps their omitted reference counts in Coverage. |

Changing either setting makes saved matrix pages produced with different limits
ineligible for reuse. Coverage reports when either limit omits evidence.

The initial grid scans up to 1,024 files and 8 MiB. When more source is
eligible, the [follow-up scan](../how-to/inspect-dependencies.md) can cover up
to 4,096 files and 32 MiB on the same page. Source and language-server
passes have independent budgets. Both skip code files over 256 KiB. The
grid still shows up to 32 repository entries per page.

### Dependency matrix cache capacity

Put each cache's settings in its own table. Omit any key to keep its default.
When a cache has both a count cap and a size cap, tightening either can evict entries.
For example, this raises all three disk limits while keeping the other defaults.

```toml
[limits.dependency-matrix.cache.disk]
file-mib = 64
pages-mib = 48
pages = 40
```

| Table under `limits.dependency-matrix.cache` | Keys and defaults | What it retains |
| --- | --- | --- |
| `disk` | `file-mib = 32`, `pages-mib = 24`, `pages = 24` | The full checkpoint file, with a separate budget for completed pages and their shared data. |
| `references` | `scans = 4096`, `mib = 4` | Written-reference scans and their reference data. |
| `positions` | `files = 4096`, `positions = 1048576` | Files with prepared language-server positions, including recorded oversized spans. |
| `answers` | `mib = 64` | Verified language-server answers for the current capture. |
| `evidence` | `pages = 24`, `mib = 32` | Indexes for counted source evidence. Oversized indexes can use temporary storage. |
| `coverage` | `pages = 24`, `mib = 32` | Coverage indexes. Oversized indexes can use temporary storage. |
| `tab` | `pages = 24`, `code-units = 2097152` | Pages retained in the browser tab, measured in UTF-16 code units of serialized data. Browser storage quotas also apply. |

All keys accept nonnegative integers. Zero disables the corresponding cache.
For `disk`, zero `file-mib` disables disk persistence. Zero `pages` or `pages-mib`
disables completed-page storage while allowing source scans to be saved. An inspector
can report an expired index if its cache is disabled or the index exceeds its budget.
If an evidence index needs more space, Vizzi can keep its records in temporary
files. The retained files share an allowance of eight times the evidence memory
budget (256 MiB by default). This is separate from the persistent disk cache.
The grid and counts remain available if temporary storage fails.
A checkpoint file larger than `file-mib` is skipped on launch. Cache capacity changes
preserve the analysis identity for entries that still fit the new limits. Reusing a
completed page still requires the same source capture. Editing a captured `vizzi.toml`
changes that capture.

## Language-server keys

These keys appear under `[language-servers]` and accept strings unless otherwise noted.

| Key | Meaning |
| --- | --- |
| `rust-analyzer` | Executable for Vizzi-managed Rust definitions/references |
| `pyright` | Executable for Vizzi-managed Python definitions/references |
| `gopls` | Executable for Vizzi-managed Go definitions and references |
| `ruby-lsp` | Executable for Vizzi-managed Ruby definitions/references |
| `clangd` | Executable for Vizzi-managed C/C++ definitions/references |
| `typescript-server` | Installed TypeScript 7 or newer `tsc` executable for Vizzi-managed definitions/references |
| `jdtls` | Eclipse JDT LS launcher for Vizzi-managed Java definitions/references |
| `java-source-root` | Array of Java source directories relative to the workspace root. Defaults to `["."]`. Requires `jdtls`. |
| `java-library` | Array of local binary JAR paths relative to the config file. Requires `jdtls`. |
| `csharp-ls` | Executable for Vizzi-managed C# definitions/references. The Call workspace asks for permission to run MSBuild. |
| `csharp-solution` | Optional captured `.sln` or `.slnx` relative to the workspace root. Requires `csharp-ls`. |
| `python-path` | Python executable/environment; requires `pyright` |
| `compile-commands` | Compilation database path; requires `clangd` |
| `vscode-connection` | VS Code plugin connection file; equivalent to `--vscode-connection FILE` |

All providers default to disabled. Multiple managed servers can coexist. A CLI
`--vscode-connection` replaces the file's entire provider configuration, so the same
file can serve standalone managed launches and VS Code's **Open Workspace** command.
Combining a connection with managed-server or project options in the effective
configuration is an error. Each query rereads the connection file. A disconnected
editor leaves editor-owned analysis unavailable.

The bridge uses VS Code's saved project context. Dirty or changed buffers and mismatched
captured source make results unavailable. Returned Rust dependency files and
installed JavaScript and TypeScript package files can enter bounded dependency captures.
Other external languages and non-file targets remain outside capture.
It does not freeze the editor's full dependency/configuration environment or supply
semantic results for older captured bytes that differ from disk. Managed servers retain
their private captured-source mirrors and dependency-source support.
VS Code's provider commands cannot distinguish every missing-provider case from an
empty result; an empty shared result does not establish complete analysis coverage.
