# Visual call-trail prototype

For a maintainer validating the Code Bubbles-style interaction. The primary surface is
readable, concurrently visible source fragments on a spatial canvas. This is a read-only
editor companion; source search introduces a fragment rather than taking over the page.
Reuse the existing light/dark palette and fonts; Code Bubbles is the supplied interaction
reference, with no separate design mock.

Workspace controls use **bubble** for a canvas view and **saved location** for a retained
source anchor. Workspace actions (tasks, task shelf and groups) have their own menu.
The [shared header](HEADER_PRODUCT.md) connects Browse, Explore, Architecture,
Dependencies, Compare and Saved locations. Settings contains Theme, Code layout and optional Module
outlines. The example button is absent from the header.
Call arrows have a continuous 20-screen-pixel inspection target across dash gaps and zoom
levels, with an information cursor. Arrow inspection does not start canvas dragging;
background dragging and wheel navigation remain available. Visible strokes retain their
thin evidence styles. Call arrows have no inline evidence/status labels. Hover/focus details retain provenance
and stale-call meaning; old or uncertain links remain visually distinct. Minimap items
name the qualified function and source path/line through a tooltip and accessible label.

Opening or returning to a bubble pans only as needed, preserving the reader's zoom.
Zoom to fit and zoom controls are explicit scale changes. When caller and destination
cannot both fit at the current scale, reveal the destination without changing scale.

Separate **Fit height** and **Fit width** actions grow or shrink a bubble to fit its currently
loaded section, including current reflow for height and original line widths for width.
Fitting never fetches more source, changes camera scale or rearranges
unrelated bubbles. Shrinking leaves neighbours where they are. Selected bubbles keep their controls above
overlapping neighbours. Directly obstructing bubbles, and any bubbles they obstruct in turn,
move down for height growth or right for width growth with a fixed gap. The selected
bubble stays anchored. Compute the complete bounded change before applying it; failure
leaves the layout intact. Width caps at 1,600 and height at 2,400 canvas pixels; code that
still exceeds these bounds remains scrollable. Manual resizing and section paging remain.

- `/explore` opens the canvas. **Add function** reveals a function chooser supporting
  captured qualified names with `::` or `.`. Rust method searches can omit the impl
  target's generic arguments while results display the captured name. Search after a
  short typing pause when the function name, file path or Regex option changes; submitting
  the form runs the search immediately. While a search is pending, keep the previous
  results selectable and pause paging. The response to the latest search replaces those
  results, including when it returns zero matches or an error. A source refresh invalidates
  previous results. Selecting an outdated row leaves any pending search running. Clearing
  both fields clears the results immediately. Before paging, rank exact function-name
  and qualified-name matches first, then exact qualified suffixes, function-name prefixes,
  CamelHumps matches on unqualified names, function-name substrings, namespace prefixes and
  substrings, and path matches. Use the [Source browser's CamelHumps ordering](../prototype/SOURCE_SEARCH_PRODUCT.md#behaviour)
  on the unqualified function name. **Regex** searches unqualified names, displayed qualified
  names, and captured paths with a case-insensitive pattern, in the repository
  or in the selected file. Rank simple-name matches before qualified-name and path
  matches. Invalid patterns show an error in the chooser. Break ties alphabetically
  and by source location. A guided Minitosis
  URL remains available for reproducible demonstrations, outside the workspace header.
- Selecting a written call opens its destination beside the caller. Earlier views
  retain position, dimensions and reading state. A language-supported unique destination opens directly;
  unresolved multiple candidates require a choice. Source-local Rust `self` bindings are
  distinct from name candidates, as described in [call destination selection](../explanation/call-destinations.md).
  The [type-aware follow-up](SEMANTIC_PRODUCT.md) resolves ordinary receivers through a
  configured language provider. Links identify their call site and evidence rather than claiming runtime execution.
- Captured call identifiers are underlined directly in the source, with hover and keyboard
  focus feedback. Click opens a small action menu; **Open definition** follows the call.
  Ctrl-click (Cmd-click on macOS) follows directly using the same destination rules.
  Enter/Space/Down opens the menu on a focused identifier, Ctrl/Cmd+Enter follows directly,
  and Escape dismisses the menu and returns focus. Source remains selectable; dragging
  a selection does not navigate. Comments, strings and declaration names are not call links.
  The menu admits future actions without presenting unimplemented controls. **Calls** remains
  available when an identifier is outside the visible section or cannot be decorated safely.
- Following another step retains the chain. A branch opens into free space without globally
  rearranging existing views. Recursion/revisiting an open fragment reveals that existing
  view and link instead of recursively creating an unbounded graph.
- Fragment headers support moving, resizing, collapsing and closing. Closing removes that
  view's presentation links, not source facts. Code remains syntax-coloured and readable;
  scroll through long functions in either direction, including across an internal source
  boundary. Adjacent sections keep their original line numbers, indentation and call
  actions. Previous/Next section remain shortcuts for moving by a section.
- **Workspace → Clear task** removes every bubble, result stack, group and presentation
  link from the active task at once. It retains the task's name, does not create another
  task and does not change other tasks on the shelf.
- Loading an adjacent section keeps the visible source line in place. The pane keeps a
  bounded run of neighbouring sections and can reuse space after the reader scrolls away
  from it. Text selection and copying work across loaded sections. At the retention limit,
  clear an active selection to load further source. A failed adjacent read keeps the
  loaded text available for reading and retry. Live and frozen bubbles keep their own
  source binding, including each side of a comparison.
- Smart reflow fits long code lines to their pane using ranked, language-aware break hints
  and bounded hanging indentation. It is enabled by default; **Settings → Code layout** can
  restore original lines. Resizing recomputes display breaks locally, without source reads
  or moving neighbouring fragments. Each physical source line keeps its original number;
  continuation marks distinguish display rows from source lines. Copying returns the
  selected original text from fully captured rows, with original whitespace and line endings.
  Clipped selections retain browser copying and their visible omission marks.
  Syntax colours, call actions and the visible source location survive reflow. Strings,
  identifiers and other indivisible tokens may still require horizontal scrolling; clipped
  source remains explicitly clipped. Missing language/style support falls back to original
  lines. Language rules must not be hard-coded into the browser layout.
- Source fragments remove the function's file-level leading indentation from display in
  both layout modes. The first captured declaration line establishes a fixed baseline;
  later sections and reloads use that same baseline. Relative body/continuation indentation,
  including tabs and mixed whitespace, is retained. Lines indented less than the baseline
  stop at the gutter. Copying retains original source indentation and original byte/line
  identities continue to drive navigation and editor handoff.
- Explore and Browse share map gestures. Vertical scroll and trackpad pinch zoom at the
  pointer. Two fingers on the map background zoom around their midpoint on a touchscreen.
  Background drag and Alt/Option + scroll pan. The scroll modifier uses both axes when
  the device supplies them. A purely horizontal scroll without the modifier leaves the
  camera steady. Code and reference panes handle ordinary scrolling. In Explore,
  trackpad pinch and Ctrl/Cmd + scroll over those panes zoom the canvas at the pointer.
  The overview provides direct navigation. Opening a destination reveals it with its parent where
  viewport size allows. Both views place the same zoom control above the lower-right
  overview, with the framed rectangle icon for Zoom to fit, a zoom percentage, and
  zoom buttons that multiply or divide by 1.2 around the canvas center. Home runs
  Zoom to fit when the canvas has keyboard focus. Fit frames the current map page or
  task, including offscreen items, group frames and collapsed summaries, within the
  unobstructed viewport. Fit and manual zoom share a 0.1%–400% range. Content that
  overflows at 0.1% is centred at that scale. An empty canvas disables Fit.
  A fitted map or task refits after a viewport resize, including when restored at a
  different size. Pan, zoom, or navigation that moves the camera ends the fitted state.
  Layout edits preserve the camera position and take effect on the next fit or resize.
  Avoid non-user-triggered animation and global force layouts.
- A local visual-workspace document preserves geometry, camera, reading state and source
  bindings separately from source facts and the existing investigation. Refresh restores
  those views; storage failure is visible. This prototype's persistence is browser-local,
  not a portable/multi-device source archive.
- Working-tree views follow saved changes through native declaration tracking, preserving
  their visual arrangement. **Pin version** retains one view; **Follow live** resumes it.
  Missing/ambiguous functions and unverified links retain explicit earlier-version context.
  The [live behaviour contract](LIVE_PRODUCT.md) defines refresh, selection deferral and
  capture-expiry limits. Current-only Keep/editor safeguards remain in effect per view.
- Controls are keyboard accessible, source/names render as text, themes follow system/override
  settings, and small viewports can pan/zoom without overflowing the page. No desktop editor
  opens automatically. Automated verification uses recording-only adapters.
- **Editor** opens a current fragment at its original declaration line without requiring
  **Save**. The host verifies its snapshot/file/version and current working bytes first.
  Opening does not create evidence or change the investigation, including when saving is
  unavailable. **Save** remains independent. Stale fragments cannot request a handoff.

The acceptance question is whether the maintainer can walk and branch through a real
call trail while retaining previous-step context. [Working-set controls](WORKING_SETS_PRODUCT.md)
add caller/reference stacks, named task groups and task shelving. Alternative representations
and revision/diff views remain part of the design direction. No new model, parser or GPU backend is introduced. Source-local Rust bindings extend the
existing captured call metadata without requiring a repository build.


The **Calls** list and selection highlight use the line of the callee name when
available. Hovering a bubble highlights its originating call lines
and connecting arrows. Hovering an original physical call line highlights all
opened destinations for captured callee spellings spanning that line and their arrows.
Wrapped rows retain the original line association. Multiple
callers, repeated calls and branches remain distinct. Arrow hover identifies both ends.
Keyboard-visible focus provides the same connection cues. This transient feedback changes
no selection, layout, camera, source capture or stored state, and performs no source IO.
Only a call witness matching the caller's displayed file/version/context/range can colour
code lines. Historical arrows can still be emphasised as retained context, with their
historical styling, without colouring unrelated lines in newer source. Reflow, paging,
refresh and closure recompute/clear these cues without fetching or auto-scrolling.
