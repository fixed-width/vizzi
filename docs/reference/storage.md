# Storage and persistence

For users checking what will remain after navigation, reload or a server restart.

| Data | Stored where | Lifetime and limits |
| --- | --- | --- |
| Visual tasks | Browser local storage | Same browser profile and origin; task/source bindings may become unavailable |
| [Architecture groups](../how-to/inspect-services.md) | Browser local storage | Same browser profile, origin, workspace, map and overlay across restarts |
| [Architecture map position](../how-to/inspect-services.md#leave-the-map-and-return) | Browser session storage | Same tab and running host, up to 524,288 UTF-16 code units. Reloading resets the position. |
| [Service source links](../how-to/inspect-services.md#link-several-services-in-one-pass) | Browser local storage | Same profile, origin, workspace, map and overlay across restarts. Up to 524,288 UTF-16 code units per configuration. |
| Theme and display preferences | Browser local storage | Shared across views at the same origin |
| Saved locations, notes and reader connections | Server memory, or `--state-file` | Session-only without a file; persisted with a configured file |
| Captured source and pinned views | Native retained source/session data | Older captures can expire; pinning is not permanent storage |
| Active review comparison | Running server | Not persisted across server restart |
| Function-history captures | Running server | Up to 24 sessions and 32 MiB of selected source; older sessions expire |
| Function-comparison captures | Running server | Up to 12 pairs and a separate 32 MiB of captured source; older pairs expire |
| Analysis cache and semantic working data | Platform workspace cache, or `--cache` override | Derived data, separate from saved-location state |
| Dependency matrix scans | Workspace cache, or `--matrix-cache-file` override | Bounded and reusable across restarts when inputs still match |
| VS Code bridge connection | VS Code extension global storage | Local session credential and endpoint; sharing republishes it and stopping closes the connection |

An origin includes scheme, hostname and port. `127.0.0.1:7474`, `localhost:7474` and
`127.0.0.1:7475` have different browser storage. Returning to a visual task therefore
requires the same address/profile as well as the intended repository. Clearing site
data removes browser tasks and preferences.

## Architecture navigation

Saving a group stores its name and participant identifiers, up to 524,288
UTF-16 code units per map configuration. Vizzi restores only identifiers
present in the current map. Groups created with temporary variable files
stay in memory. If browser storage is unavailable, Vizzi warns when saving.
A server using a different port has a different browser origin.

When you leave Architecture, Vizzi keeps a bounded record of the map,
source coordinates, searches, groups and recent connections. On return it
reopens the selected map and checks the source locations. If the full
record is too large, Vizzi tries to retain the current navigation alone.
If the browser denies storage, returning opens the default map.

This record excludes source excerpts and temporary variables files. A map
that uses a variables file retains only navigation. Select the file again
to reapply its settings.

An open map keeps up to 24 source departure positions in memory. Each
source tab addresses its own departure. An embedded panel uses a temporary
session record to send a selection back to the map. This route requires
storage and excludes temporary variables.

Saved source links contain the service identity, declaration file identifier
and selected folder paths or versioned file and declaration identifiers.
When a map opens, Vizzi rechecks these against the current capture. A link
is usable only if the service is still declared in the same file and all
selected items are valid. Files and declarations require the saved version.
Folders require at least one eligible source file. A failed check for one
service leaves other services available.

The current tab also remembers up to 64 recent entry points for the same
running host and capture. Source records exclude code excerpts and choices
made with a temporary variables file. If browser storage is unavailable
or full, a change lasts only while the current map is open.

## Cache location

Without `--cache`, Vizzi uses the platform's user cache location:

| Platform | Vizzi cache base |
| --- | --- |
| Linux | `$XDG_CACHE_HOME/vizzi`, or `$HOME/.cache/vizzi` when XDG_CACHE_HOME is unset, empty or relative |
| macOS | `$HOME/Library/Caches/vizzi` |
| Windows | Local AppData known folder, normally `%LOCALAPPDATA%\vizzi\cache` |

These follow the [`directories` platform conventions](https://docs.rs/directories/6.0.0/directories/struct.ProjectDirs.html#method.cache_dir).
Each source root gets `workspaces/<root-hash>` beneath that base. The hash uses the
canonical absolute source path: symlink aliases share a cache, while different roots
have separate directories. No Git repository is required. An explicit `--cache DIR`
uses that directory directly, without adding a workspace subdirectory.

Both automatic and explicit cache paths must remain outside the inspected root after
resolving symlinks. If the platform location cannot be determined or lies inside the
source root, startup reports an error requesting an explicit `--cache DIR` override.
This can happen when inspecting the whole home directory. No source-local cache is
created as a fallback. Linux behaviour is checked locally; macOS and Windows path
selection uses the platform library and has not yet been qualified on those systems.

## Dependency matrix cache

The native host saves written references, selected semantic positions, and completed
matrix pages to `dependency-matrix.json` in the workspace cache. Set `storage.matrix-cache-file`
in TOML or pass `--matrix-cache-file FILE` to place the file outside the source root.
The file can be removed while Vizzi is stopped. Vizzi recomputes missing or
unreadable results the next time it opens the matrix.
Set [the matrix cache budgets](configuration.md#dependency-matrix-cache-capacity)
to control how many completed scans and other entries Vizzi retains.

A completed page reopens as a saved scan when the capture and provider launch
configuration match. This applies to all supported providers.
An unvisited directory can also use a saved scan when the checkpoint covers every
position its page selects. Saved pages share identical evidence and coverage records.
**Refresh** runs fresh language-server lookups, including any changes the server
can see outside the captured workspace.

## Current task bounds

| Item | Bound |
| --- | --- |
| Source bubbles per task | 24 |
| Caller/reference stacks per task | 4 |
| Named groups per task | 8 |
| Saved tasks per shelf | 12 |
| Admitted reference rows per query | 256, displayed eight at a time |

Storage byte limits and browser quotas also apply. A failed task save/switch retains the
working layout and reports an error; the intended persistent write has not succeeded.
Visual tasks currently have no export/import interface and do not synchronise between
devices. [Managing tasks](../how-to/manage-tasks.md) describes the controls.

Function history considers up to 64 file revisions per session, with a 2-MiB file limit.
An accepted rename or move counts toward the same history bounds. A session can hold
up to four [accepted transitions](../visual/HISTORY_LINEAGE_PRODUCT.md).
The selected analysed caller file is retained for each session. Revisiting its earlier
versions can read their immutable Git objects again. These are logical source-byte bounds, excluding analysis
metadata and parser memory. Reload can restore a retained history session; restarting the
server expires it. **Return to live** remains available when a historical capture expires.

Each function comparison owns both captured files, including a saved working-tree side
when selected. Comparison inputs have the same 2-MiB per-file bound. Their lifetime is
independent of history sessions and the active Review changes comparison. Closing one
bubble leaves the other capture usable until its pair expires; it does not create an
archive. Changes to files or Git refs do not retarget retained comparison captures.

Cross-file historical calls admit up to eight additional files and 4 MiB per history
session or comparison pair, within the owner's aggregate source limits. Each lookup
examines one selected file of up to 2 MiB. Extra captures share their owner's expiry.

Following a captured call shares its existing history/comparison file owner. Child bubbles
and captured links persist that exact context and use the same native expiry and source
limits; they do not retain another repository tree or create a separate source archive.

## What a saved layout contains

A visual layout retains source bindings, positions, groups, zoom and reading state.
Reference stacks retain their query rather than saved result text; reopening requests
current results. Loaded source may remain on screen after an edit, but a later reload
or page request can report that an old capture is unavailable. Layout persistence is
not a durable snapshot of all the code shown.

Saved locations are a different record: source anchors, captured excerpts, notes and
reader-authored connections. Export locations downloads that record, not the visual
workspace. The configured state file must be outside both the source root and cache.

The cache can contain captured/derived project data, including private semantic mirrors.
Stop the server before clearing it, and keep the saved-location state file separate.
Deleting derived data does not preserve expired source captures or review comparisons.
