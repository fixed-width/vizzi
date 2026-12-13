# Views, controls and shortcuts

Each view has a shared navigation and Settings row above its own controls.
**Architecture** appears when the current workspace has a discovered connection
between distinct participants. **Find in Architecture** uses the same check
in Browse and Explore. For a single application start with Browse, Explore
or Dependencies.

| View | Direct route | Purpose |
| --- | --- | --- |
| Browse | `/browse` or `/` | Repository map, file and declaration search, captured source |
| Explore | `/explore` | Source bubbles, call trails, result stacks and tasks |
| Architecture | `/architecture` | [Service map](../how-to/inspect-services.md), deployment evidence and candidate HTTP and gRPC calls |
| Dependencies | `/dependencies` | File and directory relationships with source evidence |
| Compare | `/compare` | A scoped Git comparison and paired source |
| Saved locations | `/investigate#saved` | Source anchors, notes and reader connections |

`/dependencies/services` still opens Architecture. `/investigate` also opens Saved locations.
The contributor structural trial is available
at `/investigate?trial=structure`.

## Settings

**Theme** is available in every view. **Code layout** is shared by Browse, Explore,
Architecture and Dependencies source previews, both Compare source panes and the Saved source section
of the Saved locations inspector.
**Smart reflow** wraps at syntax-aware break points where available and at spaces and tabs
in plain text, including saved excerpts with a matching capture. **Original lines** displays
each captured line on a single row. When a matching capture is unavailable, the inspector
displays the exact saved excerpt. **Module outlines** is available in Explore.

Both layouts preserve source line numbers where shown. Copying from a captured source window
preserves the original whitespace and line endings of fully captured rows. Saved locations
copies the excerpt as stored. Long indivisible tokens and bounded source fragments can
still require scrolling or paging.

## Explore

| Control or gesture | Result |
| --- | --- |
| Add function | Find a function and open its captured declaration |
| Workspace → Clear task | Remove all bubbles, result stacks, groups and call links from the current task |
| Click a highlighted call | Open its action menu |
| Ctrl-click / Cmd-click | Follow a highlighted call directly |
| Enter, Space or Down on a focused call | Open its action menu |
| Ctrl/Cmd+Enter on a focused call | Follow directly |
| Escape in a menu | Close it and return focus to its trigger |
| Calls | Show the bubble's recorded written calls |
| Bubble **⋯** | Find callers, find references or edit task-group membership |
| Drag header / lower-right grip | Move / resize a bubble |
| Arrow keys on a focused header / grip | Move / resize with the keyboard |
| ↔ Fit width / ↕ Fit height | Grow or shrink to fit the loaded section |
| Background drag or Alt/Option + scroll over the map | Pan the call workspace |
| Vertical scroll or pinch over the map | Zoom toward the pointer |
| Trackpad pinch or Ctrl/Cmd + scroll over a bubble | Zoom toward the pointer |
| + / − above the minimap | Zoom around the canvas center |
| Zoom to fit icon / Home on the focused canvas | Frame the current working set |
| Overview box | Return to a bubble; hover for its name/location |
| Pin version / Follow live | Hold captured source / resume saved-file updates |
| Previous change / Next change | Step through changes to this function in local first-parent Git history |
| Return to live | Leave a historical, comparison or captured-call view and resume saved-source updates |
| Compare | Open pinned Before/After views of adjacent function versions at the first changed block |
| Previous changed block / Next changed block | Reveal corresponding changes in visible comparison bubbles |
| Older revision (exit diff) | Step back through function history and exit the comparison in that bubble |
| Find earlier declaration… | Inspect and confirm a rename or file move from a history bubble at the changing commit |
| Open live source | Open the current caller from a result row with its supported call connection |
| Show comparison | Reveal an existing comparison of the caller at its retained reading position |
| Open in captured file | Follow a call using only the historical/comparison file's declarations |
| Look in another file… | Choose a repository file and confirm a name candidate at the caller's Git commit |
| Save | Keep a repository source location separately from the visual layout |
| Editor | Verify and hand off a current source location to VS Code |

Function lookup accepts names and supported qualified forms, including `Type::method`,
`Type.method`, `Type#method`, `Type method` and `Type/method`. It ignores case.
The chooser refreshes after a short pause while the name, file path or Regex option changes;
submitting it searches immediately.
An unqualified abbreviation such as `rf` matches word prefixes in `read_file` or
`ReadFile`. Exact names and function-name prefixes rank first, followed by CamelHumps
and other partial matches. **Regex** searches unqualified function names, displayed
qualified names such as `Type::method`, and workspace-relative paths. It ignores case by
default. Use `(?-i)` to require matching case. **Source file path (optional)** limits
either search to one captured file, including files and declarations omitted by the
bounded repository search. Use the exact workspace-relative path with forward slashes.

Function history freezes local HEAD when first opened and considers up to 64 file revisions.
**Choose revision…** starts a timeline at an exact local commit, branch or tag.
It skips unchanged declarations, stops at missing or ambiguous matches, and does not infer
renames or moves. Historical bubbles disable current-source actions. See
[reading function history](../how-to/read-function-history.md).

## Other views

The Source browser's map uses the same zoom and pan gestures as Explore. The
**Repository** tree shows captured files and folders in pages of up to 100 children
per folder. Search and map file-type filters leave the full tree available. Back/Forward
returns through the accepted browsing trail, which is separate from saved visual tasks.
Repositories with up to 2,000 captured files use a nested map. Larger repositories show
immediate directory contents in pages of 100 entries, with directory cards reporting
counts for their full subtrees. Repository-wide path search in large repositories is
also paged. The current directory's README and recognized manifests, including Ruby
gemspecs, appear as landmarks. The **Entry points** picker lists matching files in the
current directory and its descendants by workspace-relative path. Entry points follow
the language's source conventions and may depend on how the project is built or launched.

Source/review dividers resize their panes. Left/Right adjusts a focused divider, Shift
makes a larger step, and Home/End selects a width limit. Declaration outlines support
arrows, Home/End and Page Up/Down; Enter reveals the selected declaration.

Review controls select Working tree or Two commits, resolve revisions and scope the
capture. Refresh working updates only a working-tree comparison; Close comparison
retires it. [Review instructions](../how-to/review-local-changes.md) cover reading positions
and expiry. Saved locations has its own Locations menu for adding/exporting anchors.
