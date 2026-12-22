# Architecture and source navigation

## Context

The [product contract](PRODUCT.md) builds on the [working set](../../docs/visual/WORKING_SETS_TECH.md)
and [shared header](../../docs/visual/HEADER_PRODUCT.md). At
[`3fa6c9f`](https://github.com/fixed-width/vizzi/tree/3fa6c9f1e4497f97150d6d924263c5333278fb52),
[Explore](../../crates/vizzi/web/visual-workspace.js) could open a captured
declaration but [each tab saved a whole task shelf](../../crates/vizzi/web/workspace-tasks.js).
The Architecture return address identified an open document. A single
document can host several systems and many successive selections.

## Implementation

- Before saving, compare the local layout with the last accepted layout.
  Reapply edits to the latest shelf and preserve a divergent layout under
  a recovery name. Keep existing capacity checks, including for recovery.
- Use one bounded set of departure records in the live Architecture page.
  Address both the tab and the departure. Capture selection, map coordinates,
  pins and trail at activation. Keep earlier and newer positions recoverable.
  Treat a different capture or a replacement variables file as a different
  context. Preflight the restore record before single-panel navigation.
- Query service entry evidence only for the focused role. Use the verified
  declaration delivery path for functions and maintain ordinary Explore
  resolution rules. Rank possible project calls for discovery without
  changing their source identities or treating matches as bindings.
- Keep setup in the [Architecture picker](../../crates/vizzi/web/service-implementation.js).
  It owns the selected service and draft. [Browse](../../crates/vizzi/web/service-source.js)
  can continue a draft using the repository map, search and outline.
  Recheck the originating service, configuration, capture and draft before
  applying a choice. In a single panel, restore the original draft on cancel.
- The [link store](../../crates/vizzi/web/service-link-store.js) saves
  identifiers separately from tab-local navigation and entry preferences.
  Read the latest records before updating one service. On reopening, the
  native `source_links` projection rebuilds each valid selection independently.
  Keep the original declaration file and check all selected roots, including
  exact versions for file or declaration choices. Exclude roles that delegate
  implementation to workloads, even when those workloads are hidden.

## Testing and validation

The [cross-view browser tests](../../experiments/browser/architecture-handoffs.test.mjs)
exercise the handoffs. The [task shelf tests](../../crates/vizzi/web/task-shelf.test.js)
cover concurrent edits and deleted tasks. The [walkthrough record](../../docs/development/service-internals-evidence.md#architecture-and-source-navigation)
separates the scripted comparison from pending reader evaluation.

| Product behaviours | Checks |
| --- | --- |
| 1–5, 12–13, 26 | One command, multiple handlers, incomplete or missing source. Open a late project call beside the caller. Repeat with an existing task and a pinned version. |
| 6–11, 15, 28 | Change or cancel folder, file and declaration choices. Check shared and overlapping roots, metadata, stale saves, reload and temporary configuration. |
| 14, 20–25, 27 | Two source tabs, concurrent task saves, changed map and return in either order. Repeat through Browse, a single embedded panel, denied storage and a changed capture. |
| 16–19, 29–30 | Startup-only map, HTTP candidates, an unmatched exit, inline callbacks, sibling handlers and shared helpers. Keep the fallback available for the unassisted trials in the [plan](../../docs/plans/architecture-and-source-navigation.md). |
