# Changelog

Notable user-visible changes to Vizzi. The initial entries summarize the current
development prototype as of 2026-11-11; earlier implementation and experiment history
remains in Git and the project documentation.

## Unreleased

## 0.6.0 - 2026-12-23

**Breaking change to `vizzi.toml`**. Before upgrading, move launch settings
into named sections and give each language server its own table. For example,
move `workers` under `[limits]`. CLI flags are unchanged. See the
[flag and key mapping](docs/reference/configuration.md#cli-and-toml-correspondence).

### Added

- Captured YAML uses syntax colours and smart wrapping in Browse and
  source previews. Architecture coverage keeps ordinary environment variables
  out of the skipped count.
- Architecture groups survive restarts in the same browser and workspace.
  Group names and colours appear on the diagram and in the service list.

- Project setup now estimates available CPUs, memory and cache disk space.
  Review a disk-backed source suggestion that updates with your exclusions.
  With no worker setting, Vizzi uses up to four available CPUs.

- Run `vizzi init` or open **Settings → Project setup** to see source
  counts and sizes, review possible exclusions and choose installed language
  servers. Preview the changes before saving them to your launch file.

- In **Dependencies → Scan settings**, preview which files a size change
  affects, try settings in the current tab, compare coverage and revert or
  save the settings. Scans and evidence inspection now work with source
  kept on disk by `--source-spool-mib`.

- **HTTP in source** finds possible service connections from literal client
  addresses and matching routes. Inspect both ends and trace either side
  without a deployment manifest.

- In **Architecture → Map tools → Code structure**, group files and declarations by
  responsibility, mark shared code and switch back to the structural view.
  After a refresh, review changed and missing members before reusing groups.

- Discover Backstage catalogue entities in
  **Architecture**. Associate a component with deployments, workloads and
  source selections across systems in the same tab.
- Inspect inherited and overridden Compose settings and follow Kubernetes
  addresses through ConfigMaps to their captured declarations.

- In **Architecture → Map tools → Find messages**, follow a publication through its
  broker and topic to possible subscribers, compare consumer groups and
  revisit each branch in the operation trail.
- Inspect HTTP routing and gRPC receiver evidence in **Find matching calls**. Search
  upstream from a handler or protobuf contract across the selected system,
  with source locations, competing candidates and scan coverage.
- Select the map name in **Architecture** to browse deployment inputs across the
  repository and return to a previous configuration. **Groups** shows
  namespace or reader-defined boundaries and the exact pairs behind each count.
- Explore larger systems through a searchable inventory and pages of
  neighbours and references. Refresh after edits to recheck open evidence,
  keep your place and read pins from their original capture.
- Inspect a step of a service trace in Explore, find the roles sharing
  its source and return to the same branch in Architecture.
- Build a branching trail from HTTP and gRPC candidates. Revisit a hop
  with its selected source and pin, and check where the middle service
  connects two hops or leaves a gap.
- In **Architecture → Map tools → Requests, messages & data**, inspect
  handler and subscription registrations, compare possible targets and
  follow a matched request to its configured service address.
- **Code structure** maps modules, declarations and custom groups across a
  service. Select an arrow to open its references in Browse or its target
  function in Explore.
- In **Architecture**, select a service and choose **Manage source**.
  Combine captured folders, entry files and
  declarations, preview the source and reuse separate choices for each role.
- Open **Architecture → Coverage** to see why declarations or connections
  are missing, where to look in the captured files and what to check next.
  Coverage stays available on empty maps and rejected selections.
- Architecture starts in **Overview**. Busy maps open a searchable
  **Summary** of incoming and outgoing neighbours. Hide shared services
  with the inventory eye controls and see how many connections were hidden.
- Expand neighbouring services in place in **Architecture**, preview their
  declarations and return to the same Overview with filters, position,
  selected reference and pinned source restored.
- Switch between **Diagram** and **Table** in Architecture’s **Overview**.
  Inspect directed connections across the selected system, including repeated
  references, and keep services in place while filtering.
- Open **Architecture** in the main header to explore services at `/architecture`.
  Existing `/dependencies/services` links still work. **Dependencies** opens the
  file and directory matrix.
- Choose **Kubernetes** in Architecture to inspect manifest folders, follow
  configured addresses to Services and see which Pods or workload templates
  match their selectors. No cluster access is needed.
- Choose **Docker Compose** in Architecture to explore startup prerequisites and
  configured service addresses in a Docker Compose file. Inspect both declarations
  side by side with smart reflow and pin a loaded fragment while following another connection.
- Choose a Compose overlay and a variables file to resolve service addresses.
  See which file, variable lines or defaults contributed to a link.
- Select an address and use **Find matching calls** to compare possible HTTP and gRPC
  callers and handlers. Browse captured `.proto` contracts alongside the code.

### Changed

- Remove a saved location directly from its card. Confirm which note and
  connections will be removed before saving the change.
- Pan and zoom Architecture diagrams with the same controls as Browse.
  Select a service to inspect it and use **+** or **−** to change a branch.
  **Dependencies** shows Compose `depends_on` connections.
- Link matching services in one dialog. Opening a service in Explore
  leaves its code visible until you choose **Calls**.

- Architecture remembers the chosen entry point and lets you change it
  beside the primary action. Secondary actions share one style. Use
  **Map tools → Same service on other maps** to link matching entries.
- Compose overlay arrows show **Added**, **Both** or **Base** alongside
  the connection type. Service labels still show where each service is defined.
  Select a highlighted arrow again to collapse its details without losing
  the pin or trail.
- Open a service’s starting function directly in **Explore**. Its **Calls**
  list puts possible project matches first. **Browse source** opens the
  service’s files in Browse, where you can also choose code for the service.
- In **Architecture**, **Source** shows the location Browse and Explore use.
  **Manage source** opens one picker on the map. **Open full Browse**
  continues the current selection in the repository.
- Use **Map tools → Link service sources** and **Save & next** to assign
  different folders in one pass. Links survive restarts in the same browser
  and are checked against the current source when the map opens.
- **Save & close** returns to the map after linking source. Use **Browse
  source** to read files and **Explore** to follow calls. **Requests,
  messages & data** traces an interaction to possible callers or a handler
  to the requests, messages and data operations it may trigger.
- **Architecture** remembers your map when switching views in the same tab.
  Filter arrows relative to the selected service and use **?** for examples.
  **Switch map** lets you narrow the list by method and preview files before
  opening a map.
- Compose overlays now show shared names before applying, label services by
  file and let you inspect both declarations or open the second map separately.
- Close buttons use **×** with accessible names across views.

- **Architecture** now opens on the map with a single map switcher.
  Select a service to preview its code or an arrow to see why it connects
  two services. **Find matching calls** is available directly on configured
  addresses. Keyboard users can skip to the map and navigate the list with
  arrow keys.
- Large Architecture maps rank services by distinct connections. Repeated
  references to the same destination count once in that ranking.

- **Dependencies** now scans the visible page first and continues across the
  project by default. Pause background work, see coverage totals and check
  **Scan settings** for the size needed to include larger files. Use
  [page mode](docs/how-to/configure-vizzi.md#adjust-dependency-scanning)
  for lighter analysis. Explicit position limits still apply. The grid shows
  up to 64 external columns by default.
- **Explore** keeps up to 131,072 call sites in the repository index.
  **Architecture** component maps admit up to 1,024 groups and 131,072
  relationship occurrences. Group controls load when you open a group.

- **Architecture** and **Find in Architecture** appear when discovery
  connects distinct participants. For standalone applications use Browse,
  Dependencies and Explore. Entry files are available through a service’s
  **Browse source → Entry files**, with tests, examples and tools opt-in.

### Fixed

- Direction counts cover only the selected service. Inspecting an arrow
  through several filters keeps a single entry in **Recent**.
- When two Explore tabs change the same task, a recovered copy protects
  the second edit. Switching tasks in an unchanged tab preserves newer
  work and deletions. Deleting a task can free space for recovery.
- **Calls** lists each written occurrence once while loading more pages.
  After a failed read, retry from the last successful page.
- **Browse source** works in a new tab and restores your reading position
  after widening to the whole repository. Component links reveal the
  selected reference even on very long lines.
- An embedded source draft survives a visit to Explore. Returning from
  source checks the original variables file selection. **Find in
  Architecture** identifies the map and configuration for each match.
- Kubernetes Services with matching workloads link code through those
  workloads. Services without matches keep their source actions on large
  maps too.
- Returning from a service after moving to another neighbourhood offers
  the earlier position and a way back to the newer one. A slow preview
  no longer replaces a newer return from another source tab.
- **Architecture** in a source tab now returns to the map that opened it,
  keeping the selected service and pins in place.

- Hiding a service outside the focused branch keeps the diagram in place.

- Architecture warns when a code search only finds calls at other exits.
  Changing filters or closing details keeps unrelated connections in Recent.

- Indexing skips files and subdirectories with denied access. Browse lists
  skipped paths and keeps readable source available. If the project root
  itself is inaccessible, the error includes its path.

- **Find matching calls** follows nested router prefixes and checks the outer
  application's listener. It skips HTTP clients that resemble handlers
  and addresses changed by compound assignments.

## 0.5.0 - 2026-12-11

### Added

- Browse, search, explore and compare Go source with package cues, function history
  and a dependency matrix. Configure `gopls` or share the VS Code Go provider for
  definitions, references and local dependency source.
- Wrap long lines in both Compare source panes using the shared **Code layout** setting.
- Smart reflow covers Java, C#, JavaScript and TypeScript (including JSX and TSX),
  Markdown, TOML, and JSON. Plain text wraps at spaces and tabs.
- Clear every bubble, result stack, group and call link from the current Explore task
  with **Workspace → Clear task**, without creating or changing other saved tasks.
- Show which call Explore is opening while it finds a definition and loads source
  after following a call from Browse.

### Fixed

- **Refresh to latest** in the Dependency matrix reuses saved analysis for the new capture when available.
- Compare explains how to shorten a file filter that exceeds its length limit.
- Apply **Smart reflow** to plain-text excerpts in Saved locations when the source capture matches.
- Compare retries temporary inspection failures and reconnects to updates automatically.
  When a retry is needed, it repeats the failed inspection. History expiry offers to
  open the current comparison only when it differs from the displayed comparison.
- Keep Explore's **Add function** results visible while an updated search is pending.
- Keep call choices and zoom controls reachable after fitting in Explore, and keep
  Browse tiles selectable when a compact map pane first opens.
- Rank compact CamelHumps matches ahead of scattered matches in Source browser search
  and the Add function chooser. Matching typed capitals can improve the rank in either case mode.
- Keep mixed-case CamelHumps pieces contiguous so a query like `modCon` skips scattered names.

### Changed

- Speed up Dependency matrix enrichment by preparing managed language-server project inputs once per scan.
- After a source update, the Dependency matrix reuses verified definitions from
  managed projects whose inputs still match.
- Use the same reason labels and affected-location counts in the Dependency matrix's
  **Incomplete coverage** warning and **Coverage details** selector.
- Simplify Compare’s setup, file labels, and refresh messages. Explain unavailable Back
  and Forward locations when you try to open them.
- Give Compare more source space with collapsible setup, files and declaration outlines.
  Jump between changes from one toolbar, and switch versions in place on narrow screens.
  Captured source stays readable during setup errors and reconnects.
- Compare suggests an editable base from local Git branch evidence. Set `[compare].base`
  in Vizzi's TOML configuration to override the suggestion.
- Update the Explore introduction and label its function chooser buttons **Add function**.
- Search for functions in Explore's **Add function** chooser while the user types, without
  requiring **Find functions**.
- Use the × icon to close Explore's **Add function** chooser and remove its inline CamelHumps hint.
- Zoom Explore around the pointer with trackpad pinch or Ctrl/Cmd + scroll over a bubble.
- Share zoom controls and the Zoom to fit icon above the minimap in Browse and Explore.
  Fitted views reframe when resized, and both views use the same zoom limits.
- Use the same map gestures in Browse and Explore. Scroll or pinch to zoom, and hold
  Alt/Option while scrolling to pan. Touchscreens support two-finger zoom on the map.
- Rename the header views to **Browse**, **Explore**, **Dependencies**, and **Compare**,
  with matching paths `/browse`, `/explore`, `/dependencies`, and `/compare`.
- Show just the parse status and language assignment for analyzed files in the Source browser.
- Remove the empty-outline label and map selection hint from the Source browser.
- Clarify Source browser file-count labels for focused directories and collapsed groups.
- Browse files and folders in one **Repository** tree. Open folders on demand and
  reveal files in the tree by selecting search matches.
- Show search **Matches** above the repository map in Browse.
- Use **Ready** for source availability in Source browser, Call workspace, and Saved locations.
- Start Source browser analysis and source-only labels with the proper language or format name.
- Rename the Source browser search field to **Search**.
- Click a directory name on the repository map to focus it. Use its arrow to collapse or expand the group.

## 0.4.0 - 2026-12-06

### Added

- Follow written Rust, C, and C++ macro invocations to captured definitions in the
  Call workspace using a configured language provider.
- Enable **Regex** in the Call workspace's **Add bubble** chooser for repository-wide
  and single-file function searches. The chooser also shows a CamelHumps example.
- Use `~` or `~/…` for home-directory paths in TOML launch settings.
- Reuse Dependency matrix scans across Vizzi restarts. Set `--matrix-cache-file`
  or the TOML key `matrix-cache-file` to override the workspace cache path.
- Configure the Dependency matrix's per-file language-server position cap and
  external column cap under `[limits.dependency-matrix]` in `vizzi.toml`.
- Configure Dependency matrix cache capacity on disk, in memory, and in the
  browser tab under `[limits.dependency-matrix.cache]`.
- Copy [the annotated `vizzi.example.toml`](vizzi.example.toml) to configure a project.
- Discover `vizzi.toml` from the current directory up to the Git checkout root.
  Trust a local repository once to apply its whole config on future launches, including
  from linked worktrees. Use `--config` to select a file for a single launch.
- Inspect captured dependencies in a matrix with directory drill-down, cycle highlighting,
  language coverage and links to the source behind each populated cell.
- Open an individual file in the Source browser from the icon beside its matrix row label.
- Filter Dependency matrix source evidence with CamelHumps or Regex, and scroll through every counted occurrence in a cell.
- Inspect which files and written references were affected by Dependency matrix coverage gaps.
- Resolve Java and C# type and call dependencies in the matrix through a configured
  language server or an editor-shared provider.
- Show verified external packages and libraries as destination columns in the
  dependency matrix, with evidence linked to the referring workspace line.
- Use configured providers for Rust, Python, Ruby, C/C++, and JavaScript/TypeScript
  matrix evidence, including TypeScript aliases and compiler-resolved includes.
- Browse C# source with syntax coloring, declaration outlines, and entry-point landmarks.
  Follow written calls between method and constructor bubbles or use a shared VS Code
  provider for project-aware definitions and references.
- Use a managed csharp-ls server for C# definitions and references. Vizzi discovers
  captured projects and solutions and supports selecting a specific solution.
- Open decompiled C# definitions from assemblies resolved by managed csharp-ls in
  dependency bubbles labeled with the assembly name.
- Show namespace and enclosing project cues on C# bubbles, including captured
  calls, function history, and comparisons.
- Track C# overloads by written signature and open a caller bubble for top-level
  statements. Follow target-typed constructors and operator tokens through the
  configured language provider.

### Changed

- Share completed Dependency matrix lookups and inspector records across directory
  pages. Unvisited directories can open from saved lookups when their selection is covered.
- Close the Dependency matrix source evidence pane with an × icon.
- Configure `csharp-ls` in `vizzi.toml` and choose whether to allow MSBuild project
  loading on your first C# lookup. Vizzi remembers the choice for your workspace.
- Open the Dependency matrix with source evidence first and start available language
  servers automatically. Show progress and the percentage of selected positions checked.
- Keep completed matrix pages and their reading positions when navigating. Reuse
  verified managed definitions when scopes overlap on the same capture.
- Show declared local Cargo path dependencies with links to their manifest lines.
- Reuse semantic positions from unchanged files across Dependency matrix requests.
- Report the selected or skipped config on startup. Neovim shares the CLI's trust
  decision and VS Code uses its workspace trust automatically.
- Use `--state-file` or the TOML key `state-file` to set where Vizzi saves native
  application state. The previous `investigation-file` spelling remains an alias.
- Color and smart-wrap Dependency matrix source previews using the shared **Code layout** setting.
- Give the Dependency matrix the full width until a count is selected. Close source
  evidence to reclaim that space.
- Flag incomplete Dependency matrix coverage above the grid and show which scan or lookup limits were reached.
- Reuse written dependency references from unchanged files when drilling down or refreshing the matrix.
- Stop dependency matrix scans sooner when the reader moves to another directory or page.
- Browse C/C++ source by default. Use `--c-family-root` to narrow capture and
  `--syntax-language` to add outlines for ambiguous headers.

### Fixed

- Run live Dependency matrix lookups when saved package observations disagree.
- Keep Dependency matrix grids available when coverage details cannot be written
  to temporary storage.
- Keep more completed Dependency matrix pages on disk so opening a large directory
  is less likely to evict the workspace root scan before a restart.
- Reopen completed Dependency matrix scans across launches for every supported
  language-server provider when the capture and configuration match.
- Return to the same directory, page and evidence in the Dependency matrix without
  rescanning when switching views in the same tab.
- Open VS Code workspaces with editor-owned language providers even when the project
  configuration also lists Vizzi-managed servers.
- Keep name-based call and caller searches in compatible languages so a JavaScript
  `path.join()` call no longer opens an unrelated Rust `join` function.
- Share the semantic dependency lookup allowance across displayed matrix rows so
  later files and directories can contribute evidence.

## 0.3.0 - 2026-11-28

### Added

- Search file paths and declaration names from **Find source**. The repository map
  narrows to matching files, and the Matches list opens functions, modules and other
  declarations at their source lines.
- Enable **Regex** and **Match case** independently when searching in the Source browser.
  **Clear filters** keeps both settings.
- Use CamelHumps abbreviations such as `rf` for `read_file` or `ReadFile` in
  **Find source** and the Call workspace’s **Add bubble** chooser.
- Reopen a saved location at its line in the Source browser or its bubble in the
  Call workspace, based on where it was saved.
- Report the installed build with `vizzi --version`.
- Open highlighted function definitions and written calls in the Call workspace from
  the Source browser.
- Browse every captured file in large repositories through directory cards and pages.
  Open captured READMEs and project manifests from the map's landmarks.
- Open Ruby gem specifications from the Source browser's landmarks. Find files with
  recognized execution entry points from the repository root or any parent directory.
- Color file tiles by language or type in the Source browser repository map
  and overview navigator.
- Select multiple file types in the Source browser map legend to show files matching
  any selected type. Use **Clear filters** beside the legend to reset type and path filters.
- Browse TOML and Markdown files with syntax coloring, including project manifests and READMEs.
- Browse JSON files, including test fixtures, with syntax coloring in the Source browser.
- Browse Java files with syntax colors, outlines, and written-call candidates. Use a
  shared VS Code Java provider to resolve definitions and references in workspace source.
- Run Eclipse JDT LS directly from Vizzi with `--jdtls` for Java definitions and references
  across configured source roots.
- Open JDK and local Java library source from attached archives in dependency bubbles.
- Import Maven and Gradle Java classpaths from the Workspace menu without listing individual JARs.
- Reuse cached Gradle Wrapper distributions and resume Java archive navigation after JDT LS restarts.
- Show Java package and named module cues in live, historical, and comparison bubbles.
- Follow Java dependency and JDK source through VS Code sharing and reopen archive bubbles in VS Code.
- Open Vizzi from Neovim and jump back to verified saved source in the launching split.
- Find and confirm an earlier declaration across a simple rename or file move in Git
  function history, with exact before and after source evidence.
- Follow named calls across repository files at the caller's Git revision. The same
  file chooser and name-candidate flow work across the supported written-call languages.
- Choose an exact local Git commit, branch or tag for a function bubble, including
  commits where the function was unchanged.
- Browse JavaScript, JSX, TypeScript, and TSX with syntax colors, declaration
  outlines, and written-call candidates. Capture skips nested `node_modules` trees.
- Use VS Code's shared JavaScript and TypeScript service for project-aware definitions
  and references. Bubbles show captured package names, including in function history.
- Enable standalone JavaScript and TypeScript definitions and references with
  `--typescript-server` and the native language server in TypeScript 7 or newer.
- Follow definitions into installed JavaScript and TypeScript packages with managed
  TypeScript or VS Code sharing. Dependency bubbles retain package names and versions.
- JavaScript and TypeScript outlines show variable-bound object methods, anonymous
  argument callbacks, and named TypeScript signatures.

### Changed

- Load more **Find source** matches as you scroll and keep long result lists responsive.
- Search an exact file from **Add bubble** without preparing the repository-wide call projection.
- Reuse the existing source snapshot after verifying file notifications that leave it unchanged.
- Reuse **Find source** rankings when scrolling results, opening a match, or paging
  the filtered map.
- Place **Fit width** before **Fit height** on code bubbles.
- Color and smart-wrap captured excerpts in the Saved locations inspector. Excerpts
  use the shared **Code layout** setting.
- Wrap long lines in the Source browser using the same syntax-aware layout as
  code bubbles. Both views share the **Code layout** setting.
- Sort the Source browser’s file type legend by descending file count, with ties
  ordered alphabetically.
- Hide the Source browser’s **Directories** section when there are no directory entries.
  Collapse the list from its heading to give the repository map more room.
- Use the full inspector width for source code when the file has no extracted declarations.
- Open Saved locations directly and use the Source browser to find new locations.
- Resize the Saved locations inspector on wider screens and close it with the standard X.
- Open Settings from the cog in the shared header.
- Choose **Add notes** on a saved location to open its inspector and focus the **Notes** field.
- Open Vizzi in the Source browser by default. The header lists Source browser, Call
  workspace, Review changes, and Saved locations in that order.

### Fixed

- Color attributes and constants in the Call workspace using the shared syntax palette.
- Apply **Original lines** and **Smart reflow** to reference previews in the Call workspace.
- Restore the Source browser's selection, reading position, search and map when returning
  from another view.
- Use the full code bubble title, including namespaces, when saving or re-saving a
  location from the Call workspace.
- Keep the Source browser’s Declarations pane at its current scroll position when
  selecting a declaration.
- Keep Source browser error banners visible above both pane separators.
- Keep the repository map cursor steady during a press to avoid delayed file clicks in Brave.
- Open files from the repository map without fetching the same map again.
- Resolve language-server locations in files with LF, CRLF, and bare CR line endings.
- Use the callee name's line in the Calls list and selection highlight for multiline calls.
- Refresh installed JavaScript and TypeScript resolutions after package manifest edits.
  Restore package references after restart and preserve VS Code package aliases.
- Managed TypeScript preserves alias precedence, scopes config errors to affected
  projects, and handles BOM-marked configs and lookups in large source files.
- Structural capabilities report written-call support from the host's registered analyzers.
- Follow VS Code definitions to quoted JavaScript and TypeScript methods. Past package
  labels in nested projects use the nearest manifest from the selected commit.
- Bound long computed method labels and lexical keys during JavaScript and TypeScript indexing.

## 0.2.0 - 2026-11-19

### Changed

- Caller results distinguish opening live source from showing an existing comparison
  at its retained revisions and reading position.

- Function comparisons identify the jump to the first changed block and label the
  controls for moving between blocks or exiting the diff to read an older revision.

- Scroll through long functions inside a bubble. Adjacent source loads as you read,
  with line numbers, call actions and selection across loaded sections.

- Editor navigation waits for confirmed browser application. Newer editor requests or
  manual navigation cancel waiting actions silently, with source rechecked before UI
  application. Unconfirmed results report an error without automatic replay.

- Stop Workspace cancels older pending commands; fresh actions wait for cleanup and
  start normally. The latest selected project wins during concurrent startup, while
  Stop Sharing leaves native startup and return navigation available.
  Same-project concurrent opens wait for shared startup and preserve its original failure.

- Plugin-launched Editor actions return to the exact originating VS Code window,
  including from external browsers. Dirty or changed target files are refused without
  saving buffers; unavailable origins report an error without opening another window.

- Editor call and source-browser actions share native captured-source handoff logic.
  Both wait for matching saved source for up to 30 seconds; newer requests in the same
  editor window silently replace waiting requests without stopping shared capture.
- Successful editor handoffs are silent in the call workspace and saved locations;
  failures still show an error.
- VS Code setup starts from the status bar or **Vizzi: Open Workspace**, with optional
  project-local `vizzi.toml` settings and no manual connection-file setup.
- Plugin activation opens Vizzi in a reusable editor tab. **Vizzi: Open Workspace in
  Browser** remains available for an external browser.

### Added

- Follow calls from historical and comparison bubbles within their exact captured file,
  with revision-labelled destinations, explicit name choices and retained call trails.

- Compare adjacent function versions in pinned Before/After bubbles, with full-declaration
  change highlights, coordinated edit navigation and original source line numbers/copying.

- Function bubbles can step backward and forward through local Git changes while
  retaining their layout, then return to live source. Unchanged function versions are
  skipped; historical code is labelled and keeps current-source actions disabled.

- **Vizzi: Open in Source Browser** in VS Code's editor and file-tab context menus
  opens saved project files and reveals the editor's cursor line when available.
- VS Code Source Control and Command Palette actions compare two selected local Git
  revisions, or saved working changes with HEAD, in the embedded review workspace.
- **Vizzi: Explore Call** in the VS Code editor context menu opens the saved call's
  caller and definition in the current visual task, with ordinary ambiguity handling.
- Shared VS Code analysis can open local Rust dependency and standard-library functions,
  including `ok_or_else`. Checked editor function ranges support newer Rust syntax without
  rewriting captured source or launching another language server.
- Platform-specific VSIX packages include the native Vizzi executable. **Open Workspace**
  starts it and opens an editor tab; **Stop Workspace** closes the process it owns.
- TOML launch settings through `--config FILE`, with command-line overrides, explicit
  path rules and strict validation.
- A VS Code plugin and `--vscode-connection` option to share editor definition
  and reference providers without launching duplicate Vizzi-managed language servers.
  Shared analysis checks saved/captured source and reports unavailable analysis on
  dirty buffers or disconnect; managed-server fallback is never automatic.

### Fixed

- Rust and Python function history and comparisons retain verified module labels and outlines,
  including when following calls within the captured file.

- **Add bubble** can search an exact source file even when repository-wide function
  search omits that file or its declarations.

- At the newest function-history revision, **Return to live** appears in the history
  controls. The bubble shows progress during a lookup and keeps the captured revision
  readable. Readers can step through history or retry if the live refresh fails.

- **Add bubble** finds Rust methods by qualified names such as `Task::run_entry`
  with the impl's generic arguments omitted. Results retain their full names.

- Superseded function comparisons and edit navigation stay silent after newer editor
  navigation, Return to live or closing a bubble; delayed responses cannot replace newer
  source, change focus or display obsolete errors.

- Historical bubbles recover from temporary busy source reads when restoring later
  sections, keeping their captured revision and reading position.

- Newer editor requests survive an ongoing workspace-mode switch. Manual navigation
  cancels routed requests before they resume, and Review waits for comparison status
  to catch up before rejecting a requested capture.

- Editor handoffs revalidate saved source after the Vizzi tab becomes ready, preventing
  navigation after edits made while the tab loads.
- Superseded source actions no longer display startup errors. Queued newer actions
  can retry startup; current failures remain visible.
- Automatic VS Code launches no longer print obsolete instructions to copy connection
  paths into TOML. Optional external-launch settings appear only in advanced sharing.
- VS Code sharing opens Output before folder selection, uses a sole open folder directly,
  and reports missing folders, cancellation and startup errors instead of returning silently.

## 0.1.1 - 2026-11-11

### Fixed

- Include the project's `LICENSE-APACHE` and other `LICENSE*` files in binary archives.
  Packaging requires a project license, and the publication gate checks each archive's
  license contents against the tagged source before publishing.

## 0.1.0 - 2026-11-11

### Added

- CI workflows for native/browser checks and immutable Linux/macOS release archives
  on x86-64 and ARM64, with checksums and locked GitHub Actions dependencies.

- A Ruby call-trail tutorial with an included greeting example, module cues and
  saved-task walkthrough.
- Ruby source browsing, colouring, reflow, module cues and call navigation, including
  bare calls and punctuation method names. Optional `--ruby-lsp` integration supplies
  captured-source definitions, checked references and local dependency source without
  installing project dependencies or loading project add-ons.
- A C/C++ call-trail tutorial with a mixed-language example. The Rust tutorial and its
  example now have explicit Rust names alongside the Python lesson.
- Language-aware LSP navigation for Python/Pyright and C/C++/clangd alongside Rust.
  Typed receivers, imports and references resolve before name fallback; local dependency
  source uses bounded captures. C/C++ written calls and header declarations are navigable.
- A [visual call workspace](docs/how-to/follow-a-call-trail.md) with source bubbles,
  retained caller context, branches and direct navigation from highlighted call names.
  Function lookup accepts qualified names and ranks exact matches first.
- Caller and reference result stacks with source previews. Configured rust-analyzer
  supplies semantic Rust results; configured Pyright/clangd supply Python/C-family results.
  Unconfigured analysis retains labelled written-call name candidates.
- Named task groups that move and collapse related bubbles together, plus a browser-local
  task shelf that retains layouts, zoom and reading positions between tasks.
- Syntax colouring, smart source reflow, content-fit controls and resizable bubbles.
  Hovering call lines, bubbles or connecting arrows highlights the related context.
- Live updates from saved files, with per-bubble Pin version and Follow live controls.
  Language module labels, shared accents and optional module outlines identify related
  bubbles independently of task groups.
- Rust navigation into locally available dependency source, with package provenance and
  independent captured versions. Dependency source is not downloaded automatically.
- Source browsing for Rust and Python, with raw C/C++ analysis available through explicit
  source scopes. [Git reviews](docs/how-to/review-local-changes.md) compare two commits or
  a baseline with staged, unstaged and non-ignored untracked working files.
- Saved source locations and an explicit VS Code handoff that works without first saving
  a location. Source exploration remains read-only.

### Changed

- Expanded `--help` with grouped option descriptions, defaults, requirements and
  launch examples for Python, Rust and C/C++.
- `--root` now defaults to the current directory. `--cache` defaults to the platform
  user cache with a separate directory for each canonical source root; both options
  remain available as overrides.
- Refreshed user documentation with Python and Rust tutorials, focused task guides,
  command/language/storage references and troubleshooting. The README is a first-run
  introduction; development history and experiment links have a separate contributor index.
- The call workspace opens at the launch URL. A shared header connects Call workspace,
  Review changes, Source browser and Saved locations, with consistent Settings and
  separate mode-specific controls. Theme selection follows the system by default and
  persists across modes.
- Reduced first-navigation delays by preparing Rust type analysis while source fragments
  are read. Proven unique destinations open directly; ambiguous candidates retain a
  chooser.
- Reference-result warnings say “Repository updated” because changes elsewhere in the
  repository can add or remove callers without changing the displayed function.

### Fixed

- Fixed a reload failure with module outlines enabled when a task contains reference
  stacks or collapsed groups alongside source bubbles.

### Removed

- Retired the question-driven browser workflow and archived its native experiment tool.
  Experiment records and historical source remain available.
