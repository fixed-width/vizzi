# Launch configuration and shared editor analysis

For contributors implementing persistent launch settings and editor integration.
This contract covers the first VS Code plugin slice; other editors can implement the
same connection later.

## Summary

Users can save Vizzi launch settings in a TOML file and override them on the command
line. A VS Code plugin can serve definition/reference queries through VS Code's existing
providers so Vizzi does not need a second language-server process.

## Behaviour

1. `vizzi --config FILE` selects one TOML file for the launch. Otherwise, Vizzi
   looks for the nearest `vizzi.toml` from the current directory through the Git
   checkout root. Outside Git or with invalid checkout metadata, only the current
   directory is checked. With no matching file, Vizzi uses its defaults. Files are
   applied once at startup. External edits require a restart. A reader can
   [try matrix limits](../visual/DEPENDENCY_MATRIX_PRODUCT.md#try-scan-settings)
   in a single Dependencies tab and explicitly save them. This never
   reloads tools, source rules, trust or other launch settings.
2. Group TOML keys by responsibility. Put shared budgets under `[limits]`, feature
   budgets under `[limits.<feature>]` and provider options under
   `[language-servers.<provider>]`. Keep CLI names independent and maintain the
   [flag mapping](../reference/configuration.md#cli-and-toml-correspondence). Diagnostic modes remain command-line-only. Unknown keys,
   wrong types, unreadable/oversized files and invalid effective settings fail startup
   with actionable errors before analysis or server processes start.
3. Explicit command-line values override file values. Repeating a source-selection
   option appends command-line rules to the corresponding file rules. Existing policy
   specificity and conflicts still apply; ordering never changes language precedence.
4. A leading `~` component in a TOML file or executable path resolves to the user's
   home directory. Relative file and executable paths resolve from the config file's
   directory. Bare executable names use PATH. Source-selection scopes use the selected
   source root. Discovery uses the current directory even when `--root` is supplied.
   With no root configured or passed, Vizzi inspects the current directory. Relative
   CLI paths use the current directory.
5. Help remains available without reading the configuration or creating storage.
6. Selecting a file applies all its settings, including `[language-servers]` and
   `editor.code`. Trust controls selection of an automatically discovered file.
   The `--vscode-connection` flag replaces the file's provider settings. Combining
   editor and managed modes in the effective configuration is an error. No connection
   attempt or server process is needed for `--once` capture.
7. The VS Code plugin offers an explicit **Vizzi: Share Language Providers (Advanced)** command,
   selects one local workspace folder, and displays its connection file and launch
   command. It requires a trusted local workspace. Different roots get independent
   connection files. Sharing the same root from another window selects the most recent
   window; stopping the earlier connection does not disrupt the selected one.
8. The connection is local, authenticated, versioned and bound to the canonical source
   root. Vizzi reads the connection file afresh for each query, allowing a restarted
   bridge to reconnect. Unsupported versions, wrong roots, missing connections,
   timeouts and disconnects produce unavailable semantic analysis. They never start a
   duplicate server. Existing labelled name fallback remains available.
9. The plugin invokes VS Code's definition/reference providers. VS Code retains
   ownership of its servers and configuration. Vizzi never sends initialization,
   document edits, shutdown or exit to those servers. Provider invocation may activate
   the normal VS Code language extension; this is not a guarantee that VS Code already
   had that provider running.
10. Editor analysis is available only while the captured workspace matches saved disk
    source, the query text matches the editor document, and the selected workspace has
    no dirty file documents. Query-time editor/configuration changes invalidate the
    response. Returned source positions must match captured target text. Pinned or
    older source that differs from disk receives unavailable analysis, never a result
    from substituted live bytes. The plugin never saves, reloads or edits user buffers.
11. The bridge admits captured repository results, Rust dependency source, and
    JavaScript and TypeScript source from workspace-installed packages reached
    through editor definitions. Dependency files use independent bounded
    captures and retain package provenance. Other external languages and non-file
    targets remain outside capture. Shared results do
    not claim frozen whole-project editor analysis.
12. The connection file contains a session credential and stays outside the inspected
    source. Stopping sharing or deactivating the extension closes the bridge without
    stopping the editor's language servers. The last endpoint file remains for stable
    configuration paths; its credential cannot authenticate to a stopped bridge. No browser
    request may choose an executable, connection address or connection file.

## Trust and config selection

- On the first interactive launch with a discovered file, Vizzi asks whether to trust
  the repository and load the file or use defaults. The choice applies on the same
  launch and is saved locally. `vizzi trust` grants trust and `vizzi untrust` clears
  the saved choice. Selecting `--config FILE` applies that file for one launch.
- One local Git repository shares a decision with its registered linked worktrees.
  Branch switches and edits keep the decision. Separate clones have separate
  decisions. Outside Git, the directory containing the config owns the decision.
- Noninteractive launches, `--once`, and `--stdio` use defaults for discovered files
  that have yet to be trusted or have a saved decision to use defaults.
- When a config is selected or discovered, Vizzi reports its path and whether it
  was loaded or skipped on stderr. Diagnostic stdout stays machine-readable.

## Installed VS Code workflow

The VSIX includes the matching native executable for its operating system and processor.
After installation, **Vizzi: Open Workspace** selects the open project, shares its editor
providers, starts that executable and opens the visual workspace in an editor tab. A
status-bar entry makes this command discoverable. No TOML file or separate terminal is
required for the default launch.

- With one workspace folder, use it directly. With several, ask which folder to open.
  With none, show an actionable error. Starting, cancellation and errors are recorded
  in the Vizzi Output channel, which opens as soon as a command starts.
- Automatic launches configure the editor connection internally on every run and never
  prompt the user to copy connection paths into TOML. Optional external-launch settings
  are shown only by **Share Language Providers (Advanced)**, which points to Open Workspace
  as the automatic setup path. A project's connection path stays stable within a profile;
  its session credentials are refreshed when sharing restarts.
- An optional `vizzi.toml` supplies launch settings when the user invokes Open Workspace.
  The launcher starts in the selected project root and uses VS Code's trust for config
  discovery within the trusted workspace folder. The selected root and shared editor
  connection take precedence.
- Reopening the same project reuses the extension-owned native process. Changing projects,
  stopping the workspace or deactivating the extension closes the owned process.
  Stopping sharing alone retains the existing native process and its source views.
- Startup errors include the native diagnostic. Browser-opening errors retain the
  running workspace and display its address. Existing manual provider-sharing commands
  remain available for independently launched Vizzi processes.
- Project-local TOML files are supported. Only the generated session credential and
  runtime storage require locations outside the inspected source.

**Open Workspace** presents the local UI in a Vizzi editor tab by default. Reopening
reveals the existing tab without reloading its reading state, and hiding it retains
the live workspace. Closing the tab leaves the native process available until Stop
Workspace or window shutdown; reopening creates a new tab at the same local address.
Stopping the workspace or changing projects disposes the old tab. The separate
**Vizzi: Open Workspace in Browser** command opens the same running server externally.
Saved tasks in an external browser and the VS Code tab belong to their respective
browser storage profiles.

## Neovim companion

`:VizziOpen` starts Vizzi for Neovim's current working directory or an explicitly
selected directory, then opens the browser workspace. An explicit user configuration
can select the Vizzi executable and a native TOML file. For discovered files, Neovim
offers the same trust choice as the CLI and shares its saved decisions. The plugin
requests an available port when native discovery yields no configured port.

Each Neovim instance owns one native workspace. Reopening the same project reuses
its process and browser address. The **Editor** action returns to the Neovim split
that started the workspace, including when another split or instance has focus.
A changed saved file, modified target buffer or divergent target buffer refuses the
jump. The action leaves unrelated buffers alone.

`:VizziStop`, closing the originating split, quitting Neovim or opening a different
project releases the workspace. Closing the browser leaves it running. An unexpected
process exit releases the connection and the next explicit Open can start again.
If the browser cannot open, Neovim reports the address of the running workspace.
Semantic navigation uses the optional native language-server configuration.

## Concurrent workspace commands

**Stop Workspace** cancels all earlier pending opens, comparisons and source actions,
including unresolved selections. None may restart Vizzi or present an obsolete result
after Stop. A fresh action invoked after Stop waits for cleanup and starts normally.
If another project is selected while a launch is pending, the latest selected project
wins. Same-project commands share startup and the running process while retaining their
own presentation modes. Old failures and process exits cannot affect the replacement.

**Stop Sharing** is independent of native startup: it stops semantic sharing without
stopping the native process or its originating-editor connection. An earlier pending
Open cannot restore sharing after it is stopped; a later explicit Open can. Unexpected
native exit closes its tab and origin, retaining sharing; the next explicit command
can start a fresh process. See [source-workspace lifetime](WORKSPACE_LIFETIME.md).

## Confirmed view delivery

Editor call/file actions finish only after the requested captured source is readable
or the normal call destination chooser is displayed. The browser prepares data first;
the editor then rechecks its original buffer and saved bytes before final application.
Current refusals return to the editor command; successful and cancelled actions stay silent.

A newer editor request or manual file/function/history/task/mode navigation cancels
pending delivery. Scrolling, panning and resizing remain reading/layout actions.
Already applied effects are retained. A browser-stage 60-second deadline is separate
from capture's 30 seconds; unconfirmed application is never automatically replayed.
Call-trail geometry and source-browser history remain with their existing adapters.
See [confirmed delivery](DELIVERY.md).

## Return to the originating editor

Plugin-launched **Editor** actions target the exact VS Code window that launched the
native workspace. Sharing the same root in another window does not change this return
target. An unavailable origin reports an actionable error without choosing another
window or falling back to a CLI launcher. Standalone sessions retain their configured
editor adapter.

The native source host verifies the captured identity, saved bytes and line before
handoff. The target window then refuses dirty or divergent target buffers, including
aliases, while unrelated dirty files do not block navigation. It checks again after
asynchronous document presentation and selects the captured line only while the request
remains current and unexpired. No buffer is saved, reloaded or edited automatically.

Return navigation remains available after Stop Sharing, closing the Vizzi tab and
opening the same native workspace in an external browser. It has a separate per-launch
connection from semantic provider sharing and captured-source handoff ordering. Native
exit, Stop Workspace and extension shutdown dispose that connection. Editor names come
from the selected adapter throughout the source views and saved locations. See the
[originating-editor contract](ORIGIN_EDITOR.md).

## Open a file in the source browser

**Vizzi: Open in Source Browser** appears in the file editor and editor-tab context
menus, and in the Command Palette. It starts or reuses Vizzi and opens the selected
saved project file with its declaration outline. An editor invocation reveals the
cursor line; an inactive tab opens its own file, using a visible editor's cursor when
available and otherwise the start of the file. No call or enclosing declaration is
required, and source-only files remain browsable.

Capture the URI and reading position before changing focus. Unsaved buffers, non-file
resources, files outside the open workspace, source-file aliases and files absent from
the native capture produce actionable errors. Never save buffers automatically. Verify
the saved bytes against the captured file before sending opaque source identities and a
line to the tab. Changes during handoff refuse navigation rather than substituting source.
Repeated actions reuse the tab and its source-browser document, retaining normal
Back/Forward navigation. Successful handoffs are silent.

Both source-browser and call-trail entry use the native
[captured-source handoff module](HANDOFF.md). They wait up to 30 seconds for the original
saved text to match capture. A newer request in the same editor window silently replaces
its predecessor; other windows remain independent. Buffer changes stop the handoff,
and cancellation leaves shared capture running. Presentation starts after a verified
destination is available.

## Compare revisions from VS Code

**Vizzi: Compare Revisions…** is available in the Command Palette and Git Source
Control's overflow menu. Choose a repository when needed, then choose the base (left)
and target (right) in successive VS Code Quick Picks. Offer local branches, tags,
recent commits, further history pages and an explicit revision input. Resolve each
selection to a commit before launching Vizzi; cancelling either step leaves the current
workspace untouched. This compares the two selected trees directly, without a merge base.

**Vizzi: Compare Working Changes with HEAD** lives beside it in Source Control's
overflow menu and the Command Palette. It captures the repository's saved working tree
against HEAD, including staged, unstaged and non-ignored untracked paths. Unsaved editor
buffers are excluded and are never saved automatically. Refresh working retains the
pinned HEAD baseline.

Both commands start or reuse Vizzi and open **Compare** in its editor tab.
Review covers the selected Git repository, including when VS Code opened a subfolder.
Existing capture/status/error behaviour applies; no Git checkout, fetch, index or
working-file modification is performed. Missing Git, an unborn HEAD and invalid
revisions produce actionable errors. Commit graph context menus require VS Code's
proposed extension APIs, so this slice uses stable Source Control menus and Quick Picks.

## Shared Rust dependency source

Following an editor-resolved Rust call can open a locally installed dependency or standard
library method beside its caller. No additional language server, download or build is
started. Captured dependency source remains immutable; saved bytes must still match for
another semantic query. Existing dependency limits, persistence and editor handoff apply.

When native syntax recovery misses the returned function, the editor may supply its
function range and exact identifier. Both are checked against saved source and retained
with that capture. This supports standard-library methods using newer syntax such as
`[const]` bounds without guessing a same-name declaration or rewriting source. Such
function ranges do not manufacture raw call analysis; missing syntax analysis remains
explicit. Dependency queries use paths from retained native captures, never browser paths.

## Explore a call from the editor

**Vizzi: Explore Call** appears in the source editor's right-click menu and Command
Palette. From a saved local project file, it captures the call-name position before
changing focus, starts or reuses Vizzi, and opens its Call workspace tab. The current
task gains the enclosing declaration and follows the selected call beside it. Existing
bubbles, groups and reading positions are retained; repeating the action reveals the
existing views. Ambiguous or unavailable targets use the ordinary destination chooser.

The editor text must match saved disk source and Vizzi's current capture. Dirty files,
source-file symlinks, excluded/unsupported source, non-call positions and calls without
a captured enclosing declaration produce actionable errors. The command does not save
buffers or guess a same-name target. It starts from captured project source; following
the resulting call can enter an admitted Rust dependency as usual.

The handoff uses a source-checked native call identity. Only opaque snapshot/call IDs
cross the tab's URL fragment; source text, credentials and native paths do not. Changing
from another Vizzi mode returns to Call workspace. The fragment is consumed, so the
same call can be requested again without reloading an existing Call workspace.

## Project setup

1. `vizzi init` and **Settings → Project setup** offer the same local
   inventory. Open `/setup` directly to review a project before live indexing.
   Discovery never launches a provider or build, installs packages, or changes
   trust. A terminal can select changes interactively. Noninteractive use
   previews by default.
2. Report the effective root, configuration selection, current launch limits,
   exclusions and language assignments. Count candidate source files and
   bytes by language, show the largest folders and flag files beyond the
   matrix size setting. Distinguish browsing inputs and ambiguous headers
   from analyzable code. Report inaccessible paths.
3. Offer explained exclusions for likely environments, generated output and
   vendored trees. Show the file and byte impact. No directory is excluded
   without a choice. Keep existing source policy and skip symlinks.
4. For each detected or configured language, report configured providers,
   PATH candidates, editor ownership and known missing prerequisites.
   Finding a launcher cannot verify compatibility. Enabling a provider
   requires an explicit choice. Keep existing managed and editor settings.
5. Preview only the proposed configuration changes. Save to the launch
   configuration or create a missing workspace vizzi.toml. Preserve comments
   and unrelated values. Refuse stale edits and unselected existing files.
   Relaunch to apply saved settings. Repeat setup after project changes to
   see fresh candidates without duplicating saved choices.
6. With no worker override, use the detected CPU allowance up to four
   workers. Fall back to four if detection fails. Show the allowance, the
   worker setting and its origin in setup. A file setting or command-line
   flag always wins, even when it equals the old default.
7. Show a point-in-time estimate of available memory and free space on
   the cache filesystem. Recalculate the proposed disk-backed source
   capacity after exclusions. Explain the reason for the suggestion, the
   potential storage cost and any missing measurements. Preserve explicit
   spool settings, including zero. Never silently enable disk storage or
   change analysis coverage, provider choices or input admission limits.
8. In both setup interfaces, offer the calculated disk setting for explicit
   selection, preview and save when it fits. A rescan refreshes the measurements
   and distinguishes pending settings from the running workspace. Refuse a
   stale or infeasible choice without changing the file.
