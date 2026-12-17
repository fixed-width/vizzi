# Configuration files

For users looking up persisted native launch settings. See the
[annotated TOML example](../../vizzi.example.toml) and the
[launch settings guide](../how-to/configure-vizzi.md).

`--config FILE` selects one TOML file for the current launch. Without it, Vizzi finds the nearest
`vizzi.toml` from the current directory through the Git checkout root, including linked
worktrees and submodules. Outside Git or with invalid checkout metadata, it checks
only the current directory. Ordinary launches use the working directory even
when `--root` points elsewhere. `vizzi init --root DIR` starts discovery at
`DIR` so setup inspects that project's configuration.
The file is applied once at startup and is limited to 1 MiB. Unknown keys, duplicate keys,
incorrect types and invalid effective settings are errors. Help and version requests skip
config loading. A second `--config` is an error.

Project setup writes to the selected file or creates a missing `vizzi.toml`
in the source root with `workspace.root = "."`. It adds only selected
exclusions and server launchers. It refuses to replace an unselected file,
write through a symlink, overwrite a concurrent edit or save against a
different configured root. Scan settings and project setup share the same
file revision. Rescan after another save and relaunch to load saved settings.

## Config trust

The first interactive launch offers to trust the discovered file's repository or use
defaults. Vizzi saves the choice in its user configuration directory. Both choices
apply to the local Git repository and its registered linked worktrees. Outside Git the
decision belongs to the directory containing `vizzi.toml`.

Run `vizzi trust` to grant trust or `vizzi untrust` to clear the saved choice from the
project directory. Noninteractive launches, `--once`, and `--stdio` use the saved
choice and default to skipping an undecided config. An explicitly selected file
applies to a single launch. Even in a terminal, `vizzi init` skips undecided
configs without recording a decision. Config selection status goes to stderr.

## Precedence and paths

Built-in defaults apply first, then the file, then explicit command-line options.
Scalar options on the CLI replace file values. Repeated CLI source-selection options
append to their file arrays; normal scope specificity and conflict checks apply.
Every selected file applies its `[language-servers]` and `editor.code` settings.
Editor-supplied connections and native launch flags can override those settings.

In TOML file and executable paths, use `~` for your home directory or `~/path` for a
path inside it. Config loading fails if Vizzi cannot determine an absolute home directory
for such a path. Shell commands and environment-variable references are literal text.

Relative file paths resolve from the configuration file's directory, including a relative
`workspace.root`. An omitted root uses the process's current directory. Bare executable names use
PATH. Workspace-relative settings such as source scopes, Java source roots, and C# solution
paths use the selected root. Relative CLI paths use the process's current directory.
Shells that support tilde expansion can expand unquoted arguments such as
`vizzi --config ~/settings/vizzi.toml` before launching Vizzi.

## CLI and TOML correspondence

Use the full dotted path at the start of the file or put the final key under
its table. For example, `limits.workers = 4` and `workers = 4` under `[limits]`
set the same value. Use only one spelling per file. Bare top-level options
and the old flat provider keys are rejected.

| TOML path | CLI flag | TOML type | Default |
| --- | --- | --- | --- |
| `workspace.root` | `--root` | String path | current directory |
| `source.c-family-roots` | `--c-family-root` | Array of strings | Whole workspace |
| `source.exclude` | `--exclude-source` | Array of strings | empty |
| `source.syntax-language` | `--syntax-language` | Array of `"SCOPE=c"`/`"SCOPE=cpp"` strings | empty |
| `storage.cache` | `--cache` | String path | platform workspace cache |
| `storage.matrix-cache-file` | `--matrix-cache-file` | String path | `dependency-matrix.json` in the workspace cache |
| `storage.state-file` | `--state-file` | String path | session memory |
| `server.port` | `--port` | Integer, 0–65535 | 7474 |
| `editor.code` | `--editor-code` | String executable | `code` |
| `limits.workers` | `--workers` | Integer, 1–32 | Available CPUs up to 4, or 4 if unknown |
| `limits.syntax-cache-mib` | `--syntax-cache-mib` | Nonnegative integer | 0 |
| `limits.analysis-input-mib` | `--analysis-input-mib` | Nonnegative integer | 0 |
| `limits.source-spool-mib` | `--source-spool-mib` | Nonnegative integer | 0 |

Repeat source flags to append to the corresponding arrays. An empty
`source.c-family-roots` list includes the whole workspace.
See [CLI resource controls](cli.md#resource-controls) for budget behavior.
The CLI alias `--investigation-file` also sets `storage.state-file`.

Only the file can set `compare.base` and the limits under
`limits.dependency-matrix`, including its cache capacities.

The CLI-only flags are `--config`, `--once`, `--stdio`, `--help` (`-h`) and `--version`.
The editor integration also uses `--trusted-workspace`, `--default-port` and
`--editor-connection` only on the command line. A default port applies only
when `server.port` and `--port` are absent.

`--editor-connection FILE` is supplied automatically by editor plugins and binds return
navigation to the launching window, overriding `editor.code` without fallback.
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

## Resource estimates

At launch, an omitted worker count uses the estimated CPU allowance, up to
four shared parser workers. An explicit count overrides this choice. Project
setup also shows how many workers could be useful for the remaining source
files with an assigned analyzer. A smaller selection never rewrites the
worker count. Dependencies schedules its own background scans.

Setup samples available memory and disk space at each inventory. On Linux
it checks the process's visible cgroup v1 or v2 memory limits, including
ancestor groups and v2 throttling thresholds. The
estimate uses the smallest available headroom, accounting for current usage
at each level. Measurements can change and some system limits may be
unavailable. A source size of at least a quarter of available memory triggers
a disk recommendation. This rule of thumb cannot predict peak memory for
parsing, language servers or the browser.

The proposed `limits.source-spool-mib` allows for two copies of the selected
source rounded up to a whole MiB. It includes captured project metadata and
documentation. Browsing-only JSON stays in memory. Staging can use another
spool's worth of space. Setup checks for both on the cache volume without
creating a directory or reserving disk space. Pinned versions, file growth
or fragmentation can still exhaust the spool. Analysis caches need additional
space. An explicit setting, including zero, prevents setup from changing it.

Before saving disk backing, setup rechecks source sizes and free space.
Rescan if the selected source size changed. A temporary `--exclude-source`
or `--c-family-root` can hide files that will return on the next launch.
If those files need a larger spool, setup leaves the file unchanged. Run
setup without those flags or persist the intended selection in `source.exclude`
or `source.c-family-roots` first.

The input allowance warning counts assigned files above three quarters of
`limits.analysis-input-mib` when enabled. Contention can also defer smaller
files. The warning leaves the input limit unchanged.

## Dependency matrix limits

The optional `[limits.dependency-matrix]` table applies to all supported
languages and to both managed and editor-shared providers. Omitted keys use
their defaults.

| Key | Default | Meaning |
| --- | --- | --- |
| `scan` | `"project"` | Start with the visible page and scan the remaining root pages in turn. `"page"` restricts analysis to the requested page with fixed follow-up limits. |
| `max-file-kib` | 256 | Maximum size of an individual code file in KiB, from 1 through 32768. Cargo manifests have a separate 128 KiB limit. |
| `semantic-positions-per-file` | All available in project mode, 256 in page mode | Nonnegative integer. Zero selects no positions and leaves source evidence available. An explicit value overrides either default. |
| `external-columns` | 64 | Maximum external dependency columns per page. Zero hides them and keeps their omitted reference counts in Coverage. |

Each grid shows up to 32 repository entries per page. The initial source
grid admits up to 1,024 files, 8 MiB and 128 written references per file.
Project mode continues in batches of up to 256 files and 512 KiB, processing
a larger admitted file on its own. The follow-up covers all eligible files
and supported written references. Page mode instead expands to 4,096 files
and 32 MiB per pass with 128 written references per file. Source and
language-server passes have independent allowances.

A page can limit searchable evidence and coverage locations while continuing
to count matches and coverage gaps. Coverage reports the number of
locations retained when it cannot show them all. The size suggestion covers
captured UTF-8 code, including files in the session spool. Unsupported
encodings remain unavailable at any size. Changing scan settings
invalidates incompatible saved pages. [Provider and extraction limits](languages.md)
still apply. See [adjust dependency scanning](../how-to/configure-vizzi.md#adjust-dependency-scanning).

### Session overrides

**Scan settings** controls these four keys in one Dependencies tab. The
tab can restore its choices on reload while connected to the same server
session and using the same browser session storage. Other tabs keep their
own settings. **Revert** returns to the previous values in this tab.
Restarting the host reloads the open directory with the new launch settings,
even when the server address stays the same.

**Save** writes only the scan settings to the configuration selected at
launch. If none was selected, Vizzi can create `vizzi.toml` at the workspace
root when the file is absent. It refuses a conflicting edit, a symbolic link
or an unselected existing file. Saving does not change trust, activate other
tools or modify other tabs. The saved settings apply on a later launch that
selects the file.

Vizzi checks the original contents before replacing a file and coordinates
saves across local Vizzi processes. Avoid simultaneous edits from another
program during a save. External editors can write between the final check
and replacement. If a crash leaves a sibling `.vizzi-save.lock` file,
check that no Vizzi process is saving before removing that lock.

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

Each provider has its own table. Values are strings except for the two Java
arrays. Repeat the Java flags to append entries to those arrays.

| TOML path | CLI flag | Meaning |
| --- | --- | --- |
| `language-servers.rust-analyzer.executable` | `--rust-analyzer` | Executable for Vizzi-managed Rust definitions/references |
| `language-servers.pyright.executable` | `--pyright` | Executable for Vizzi-managed Python definitions/references |
| `language-servers.pyright.python-path` | `--python-path` | Python executable/environment; requires `pyright` |
| `language-servers.gopls.executable` | `--gopls` | Executable for Vizzi-managed Go definitions and references |
| `language-servers.ruby-lsp.executable` | `--ruby-lsp` | Executable for Vizzi-managed Ruby definitions/references |
| `language-servers.clangd.executable` | `--clangd` | Executable for Vizzi-managed C/C++ definitions/references |
| `language-servers.clangd.compile-commands` | `--compile-commands` | Compilation database path; requires `clangd` |
| `language-servers.typescript.executable` | `--typescript-server` | Installed TypeScript 7 or newer `tsc` executable for Vizzi-managed definitions/references |
| `language-servers.jdtls.executable` | `--jdtls` | Eclipse JDT LS launcher for Vizzi-managed Java definitions/references |
| `language-servers.jdtls.source-roots` | `--java-source-root` | Array of Java source directories relative to the workspace root. Defaults to `["."]`. Requires `jdtls`. |
| `language-servers.jdtls.libraries` | `--java-library` | Array of local binary JAR paths relative to the config file. Requires `jdtls`. |
| `language-servers.csharp-ls.executable` | `--csharp-ls` | Executable for Vizzi-managed C# definitions/references. The file setting prompts for MSBuild permission on demand. Passing the executable on the CLI opts in for that launch. |
| `language-servers.csharp-ls.solution` | `--csharp-solution` | Optional captured `.sln` or `.slnx` relative to the workspace root. Requires `csharp-ls`. |
| `language-servers.vscode.connection` | `--vscode-connection` | VS Code plugin connection file |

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
