# Dependency matrix

The Dependency matrix helps a reader see how files and directories refer to one another,
spot cycles in those observations and find the source behind an unexpected connection.

1. **Dependencies** in the shared header first opens the current workspace at its root.
   It first shows evidence from saved, captured source and can start the workspace index
   on demand. Language-server analysis starts automatically when this page has an
   available provider. The grid stays usable during analysis. Progress names the
   provider and shows the percentage of selected positions checked.
   A page that reaches its first source budget expands automatically, including
   when no provider is configured. The reader can stop and restart this scan.
   A dense first batch can show a checked preview with its own coverage
   and inspectable evidence while more lookups run.
   **Stop language-server analysis** keeps the current results and pauses automatic
   analysis for that page. **Resolve with language servers** resumes it. Completed
   pages and their reading positions are retained when the reader changes directories
   or pagination. Returning to a retained page restores the grid and its evidence.
   The same tab also restores recently visited pages after a view change. **Refresh
   to latest** opens the new capture. It uses saved analysis for the displayed
   page when available and starts analysis when needed, even if an earlier visit
   to that capture left a paused page in the tab.
2. Workspace items appear on both axes. Rows reference columns. Each populated cell
   counts written references to its destination. Declared local Cargo path dependencies
   have their own evidence kind and link to the declaring manifest. The diagonal shows references
   within an item, such as two files in the same directory. Opening a directory
   breaks its total down into its immediate children. The reader can go up a level
   or step through pages of siblings. An icon beside each file row opens that file
   in the Source browser while the matrix shows the latest capture.
3. Path order keeps related paths together. Dependency order puts targets first where
   possible and keeps mutually reachable items together. An outline marks cells that
   participate in cycles among the displayed items. A cycle between directory groups
   describes the grouped observations. It may involve different files in each group.
4. Selecting a populated cell shows the direction, count, relationship kinds and the
   source locations for its counted occurrences. The evidence panel is hidden until a cell is
   selected. The × button closes it, gives the matrix the full width and returns
   focus to the cell. The filter covers all evidence in the selected cell and supports
   the same CamelHumps and regex matching as the Source browser. Scrolling the evidence
   list loads further result pages while keeping the filter available.
   Each entry names its source, target and written reference. The reader can preview
   the source around the originating line while its capture is retained, with syntax
   coloring and the shared **Code layout** setting.
   The reader can open the location in Source browser when the matrix is current.
   Both actions bind the file, version and observation. Source browser
   opens inside the editor tab when embedded and in a separate tab otherwise.
5. An **Incomplete coverage** notice above the grid identifies omissions and which
   limits were reached. **Coverage details** opens the side inspector on demand.
   The reader can pick a reason and page through affected paths and known written
   references. Entries show a source line when the scan identified one. Files skipped
   before scanning and files whose scan stopped at a limit show the affected path.
   Entries identify a counted syntax fallback and a verified external destination
   when available. Source previews use the same capture as the grid. The language
   breakdown and provider errors remain available in the inspector. Closing it restores
   the selected cell's evidence and returns keyboard focus to **Coverage details**.
   Documentation and project metadata remain visible as browse-only files.
   Matches outside the displayed rows and columns have a separate count above the
   grid. A visible note explains that blank cells mean zero matches were found in the
   view. Conditional code, compiler options and runtime behavior can change actual
   dependencies.
6. The matrix uses one immutable workspace observation. A new observation is offered
   through Refresh so spatial context remains stable while the reader is inspecting it.
   Source evidence can still open while the old capture is retained. Language-server
   enrichment requires the latest capture and asks the reader to refresh if it changes. If indexing could not start, the reader
   can retry from the header.
7. The table provides named axes, counts and keyboard controls for populated cells
   and directory navigation. Headers stay visible while scrolling. The evidence
   inspector remains reachable on narrow screens. Use Vizzi's shared light and dark
   palettes. No Figma mock was supplied.
8. In the editor tab, a reveal action keeps the matrix open. Editor actions that
   open a file, call or review switch the tab to the corresponding view.

## Java and C# evidence

9. Enriching a page with a configured Java or C# language server asks it about written
   type references and calls in the displayed scope. Ordinary Java
   type imports and C# aliases or static imports can also contribute evidence. The
   matrix identifies each resolved occurrence by language and relationship kind.
10. Managed Java analysis follows the configured source roots. Other Java files
    remain visible with unsupported outgoing analysis.
11. A semantic cell requires a unique verified destination. Workspace definitions
    use captured files. External destinations follow the rules below. Competing
    files, unresolved references, unavailable lookups and work deferred by the
    query budget appear in coverage. Java and C# files remain visible without
    providers. Requests use the same provider and project context as source
    navigation, including an explicitly imported Java project when active.

## Other configured providers

12. A configured Rust, Python, Ruby, C/C++, or JavaScript and TypeScript provider
    contributes verified written calls and supported import, module, include or type
    positions. Opening the matrix uses the same project configuration as navigation.
13. When a provider verifies a unique cross-file destination for a position already
    covered by a source rule, the matrix shows one occurrence with provider evidence.
    The source rule still contributes when the provider cannot verify a captured
    destination. Lexical admission has its own budget.

## External destinations

14. Verified external packages and libraries appear as destination columns to the
    right of the workspace columns. Workspace files and directories supply every row.
    External columns show the known version and distinguish separate installations.
15. Counts and source excerpts link back to the workspace occurrence. The evidence
    names the reported dependency file or member. External columns do not enter
    repository cycle detection, directory drill-down, or source indexing.
16. A unique external destination takes precedence over lexical evidence at the same
    position. Unknown origins, competing destinations and destinations outside the
    external column allowance remain visible in Coverage.

## Restarting Vizzi

17. Vizzi saves completed written-reference scans in the workspace cache. On restart,
    it reuses scans for unchanged files and builds the grid from the new capture.
18. Vizzi reopens a completed scan for the same capture, configured providers,
    directory and page. This works with every provider. The grid identifies the
    results as a saved scan. Changes to the capture or provider configuration start
    analysis as usual. Use **Refresh** to check changes to external inputs that the
    language server manages outside Vizzi's capture.
19. The default file is `dependency-matrix.json` in the workspace cache. Use
    `--matrix-cache-file FILE` or `storage.matrix-cache-file` in TOML to select a path outside
    the source root.

## Cache capacity

20. Launch configuration can set capacity for each matrix cache independently.
    For caches with a count and a size limit, each setting has its own key and
    unchanged keys keep their defaults. Either limit can trigger eviction.
21. A zero limit disables retention for that cache. The matrix can still compute
    its grid. Inspector reads require a retained index. The browser still keeps
    the current directory and page in the URL when tab caching is disabled.
22. Changing cache capacity can evict an entry. Entries that still fit can be reused
    without repeating analysis. Cache capacity does not change which evidence a
    projection counts. Check these behaviors with mixed-language restart and tab
    navigation fixtures.

## Sharing analysis across directories

23. Overlapping pages reuse verified outcomes for the same captured file and
    lookup position. A completed scan can supply a new directory view after a
    restart when it covers every position selected for that view. The matrix
    labels these results as saved. Refresh runs live lookups.
24. The requested page still determines grouping, source and lookup admission,
    external columns, and the order of evidence and coverage details. A saved
    position outcome never grants analysis coverage to a file that the page
    excluded. Saved outcomes must agree on the context of each provider and on
    any external origins and manifests they share.
25. Completed pages share identical source-evidence and coverage records in the
    checkpoint, including when different directory boundaries put an occurrence
    in different cells. Page membership and order remain independent. Verify
    paging, filtering, mixed-language reuse, eviction, and restart behavior.
26. Across captures, a running Vizzi instance can reuse definitions within a
    managed project when the provider verifies the same source and project inputs.
    The new grid and its source evidence use the latest capture. Changed projects,
    external and unresolved destinations, clangd, and editor-shared sessions use
    live lookups on a new capture. The analysis summary counts reused positions.

## Project scan

The reader can open Dependencies on an unfamiliar project without sizing its
analysis budgets. This uses the existing progress and coverage controls. No
separate Figma mock was supplied.

27. Opening Dependencies starts with the displayed page. By default Vizzi
    continues through the remaining root pages, including when the reader
    starts in a subdirectory. Each root entry includes its descendants. Browse
    and Compare alone never start this work.
28. The initial grid remains usable. Large pages continue in batches across all
    eligible files and written references. Configured providers check all
    supported positions unless an explicit per-file limit applies, including
    zero. Existing source rules, file-size safeguards and provider permissions
    still apply. A page shows its own matches and out-of-view count.
29. The project status distinguishes pages processed from files scanned,
    partial, skipped or unsupported. A finished pass can have gaps. The reader
    can inspect individual pages for reasons. Progress never promises that
    every dependency has been resolved.
30. Opening another page gives it priority. A reader can pause and resume
    background work without losing the current grid. Stopping the displayed
    scan prevents it from being restarted in the background. Resuming that
    page preserves a separate pause chosen for the project. Leaving
    Dependencies cancels outstanding work. Reopening can reuse valid caches.
    Changed source requires refreshing before new background work begins.
31. A failed background request leaves the visible page usable and offers a
    retry. A reader can choose `scan = "page"` in `[limits.dependency-matrix]`
    to keep the previous page-only limits and avoid automatic project work.
32. **Scan settings** offers the smallest whole KiB value for the largest
    skipped UTF-8 code file, including captured files kept in session backing
    storage. Unsupported encodings do not raise the suggested size. A file
    beyond 32 MiB receives an explicit warning. Cargo manifests retain a
    separate limit. A position limit explains how to restore the default.
    Recommendations alone never edit a file.
33. When the detail allowance fills, scanning continues. The page warns that
    only some locations can be inspected. Affected cells identify how much of
    the evidence is searchable. Coverage lists every reason with its full
    count even if no locations for that reason can be inspected.

## Try scan settings

34. Open **Scan settings** in either scan mode, even when the current project
    has no omissions. Edit scan scope, code-file size, positions per file and
    external columns. Use the project recommendation or enter a different
    value. A blank position limit follows the selected mode. Zero disables
    position selection.
35. Before applying, review the count and paths of supported code files
    crossing the size threshold in the current capture. Size eligibility
    does not predict parser or provider results. Project exclusions and
    provider choices stay in effect.
36. **Apply for this session** rescans the open page and applies the same
    settings to subsequent work in this tab. Preserve the directory, page
    and explicit project pause. Show the previous and resulting coverage for
    the same capture. **Revert** restores the previous settings. Another
    tab starts with the launch settings. Neither action writes a file.
    Applying settings to a stopped live refresh still requires live lookup.
    On server restart the tab reloads its directory with the new launch
    settings, discarding overrides and the old configuration revision.
37. **Save** identifies the selected configuration file or offers to create
    vizzi.toml in the workspace root. Saving preserves comments and unrelated
    settings. Refuse an unselected existing file, a symlink or a conflicting
    edit detected before replacement. Concurrent Vizzi saves coordinate
    through an exclusive lock. Other editors may ignore that lock. Explain
    the failure and keep session controls usable. Creating a file does not
    grant trust. The saved choices apply on the next launch.
38. A captured file in session backing storage supports the same scan,
    preview, evidence search and coverage inspection as in-memory text.
    Read failures and unsupported encodings remain visible. A saved edit
    cannot substitute new source in an older matrix. A failed read of
    required metadata or a definition target keeps the page eligible for
    retry. An unsupported encoding alone does not prevent a saved scan.
