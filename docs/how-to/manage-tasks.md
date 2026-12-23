# Arrange bubbles, groups and saved tasks

Use these controls to keep a reading task manageable as you follow more calls.
Start with an open bubble in the [call workspace](follow-a-call-trail.md).

## Arrange and resize source

Drag a bubble's header to move it, or its lower-right grip to resize it. You can focus
the header or grip and use arrow keys. Collapse a bubble to keep its place without
showing the source; closing it removes the bubble and its visual connections.

**↕ Fit height** and **↔ Fit width** fit the currently loaded code section. They can grow
or shrink a bubble. Growing moves nearby bubbles down or right to make room; shrinking
leaves neighbours in place. They retain the bubble's position and the workspace zoom.
Scroll inside a bubble to keep reading a long function. The section buttons jump through it.

**Settings → Code layout → Original lines** disables smart reflow. Reflow only changes
display wrapping. Source locations and copied text retain their original meaning.

## Recover offscreen context

Over the map, scroll vertically or pinch to zoom toward the pointer. Drag the background
or hold Alt (Option on macOS) while scrolling to pan. Use **+** and **−** above the minimap
to change zoom. Select the framed rectangle icon, **Zoom to fit**, to show the working set.
Press **Home** while the canvas has focus to do the same with the keyboard. Select a box in the
bottom-right overview to return to that bubble. Hover over a box for its name and location.

Scroll inside source panes or caller/reference stacks to read their contents. To zoom the
canvas from there, pinch on a trackpad or hold **Ctrl** (**Cmd** on macOS) while scrolling.

## Group related views

Choose **Workspace → Groups**, give the group a name and select its members. Source
bubbles and result stacks can share a group. Selecting an item from another group moves
it into this group; an item belongs to at most one task group.

Drag the group header, or focus it and use arrow keys, to move the members together.
Collapse/Expand retains their positions. **Ungroup** leaves the members on the canvas.
**Close** removes the group and its members. Newly opened callees inherit their caller's
group when they are first added.

Language module labels and colours are independent of task groups. Enable **Settings →
Module outlines** for optional contours around shared modules; unknown membership stays
neutral and the overlay does not rearrange source.

## Name and switch tasks

Use **Workspace → Rename task** to name the current arrangement. **New task** saves it
and opens an empty task. **Task shelf** switches tasks and offers Rename/Delete for saved
entries. Open another task before deleting the current one.

Use **Workspace → Clear task** to remove every bubble, caller/reference stack, group and
call link from the current task at once. The task keeps its name, and other tasks on the
shelf are unchanged. Clear still works when the discarded arrangement is too large to
save; if the empty task cannot be written to browser storage, the arrangement stays open.

Source bindings, groups, geometry, zoom and reading positions are saved locally. Reference
stacks save their query and request fresh results when resumed. If storage fails, Vizzi
keeps the working layout and shows an error; free storage or delete an unneeded saved
task before trying again.

Keep using the same browser profile, server address and configured repository to return
to a task. A different port or browser has different storage. Current bounds and data
lifetimes are in [storage and persistence](../reference/storage.md). Visual tasks have no
export/import interface yet; exporting saved locations is a separate operation.

If two tabs edit the same task, check **Workspace → Task shelf** for a
**Recovered** copy. Each version preserves its own layout. Open the one
you want to continue and rename it. If a storage or task limit prevents a
save, keep the tab open. On a full shelf, delete an unneeded task to
make room for the recovered copy. An unchanged tab can switch tasks
without creating a copy.
