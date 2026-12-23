# Architecture and source navigation

Target behaviour for Vizzi. The [delivery plan](../../docs/plans/architecture-and-source-navigation.md)
describes the transition from the current implementation dialog.

## Summary

Use Architecture to understand a system and identify the code behind a
service or connection. Continue in Browse to read files or in Explore to
follow functions. Carry enough context to return to the same question.

## Design reference

The reference is the [Voting App walkthrough](../../docs/plans/architecture-and-source-navigation.md#walkthrough-with-the-voting-app)
on revision `63e9150`. No separate Figma mock was supplied. The actions
below are proposed labels.

## Behaviour

### Start on the system map

1. Opening Architecture shows the selected system. Selecting a participant
   keeps its neighbourhood visible. The service details show the role,
   configuration, declaration, linked or suggested source and relevant
   starting points. Selection alone never opens a different view.
2. A service and an arrow answer different questions. A service shows
   what it represents and where work starts. An arrow explains why the
   participants are connected. Both can show a short excerpt at the
   supporting line, its file, origin and a pin. Reading further opens Browse.
3. Offer one prominent action beside the selected service. Keep it in
   the same place as the selection changes. A source suggestion may be
   used immediately. Only an explicit save links it to the service.

   | What the reader has | Prominent action | Result |
   | --- | --- | --- |
   | One identifiable command or handler in the chosen source | **Explore Main** or the actual function name | Open that function in Explore. |
   | Several plausible starts | **Choose entry point** | Show a short list by role, route or command with file and line. The reader chooses the destination. |
   | Source with no confirmed starting function, or an incomplete search | **Browse source** | Open the selected code in Browse. Show any coverage limit. |
   | Several matching workloads | **Choose workload** | Show all matching workloads with namespace, declaration and source choice, including hidden or paged matches. |
   | No linked or suggested code | **Open declaration** | Show how the role is configured. Offer **Manage source** if the reader knows where its code lives. |

4. Resolve the workload before offering its implementation. Prefer the
   reader's saved choice over a suggestion. A single public helper, a
   partial scan or an ambiguous registration cannot justify picking a
   starting function automatically. A script or registration with no
   openable function can still open at its exact line in Browse.
5. Keep source management beside the source label. Make **Browse source**
   available when the prominent action goes to Explore. Keep configuration,
   grouping and coverage in their existing contextual locations. With no
   qualifying system, ordinary Browse and Explore workflows remain available.
   While Vizzi looks for starting points, keep the map and source actions
   usable. A result may enable an action, never trigger it or move focus.
   Use a single filled primary action and matching outlined secondary
   controls. After a choice, offer the chosen location directly and an
   adjacent **Change entry point** button. Recheck the choice against the
   same service, configuration, selection and capture.

### Link a service to code

6. **Source** shows the location used for Browse and Explore. Explain how
   it was detected in **Manage source** and the source tooltip. Show **Saved
   source** with the chosen path or selection count after an explicit save.
   **Manage source** opens the picker directly with that location selected.
   **Save & close** returns to the map. Removing the last linked location
   makes **Unlink source** available.
7. **Map tools → Link service sources** starts setup from Overview.
   Show each service's link state and a running count. **Save & next**
   records one service and advances to an unlinked role. Changing services
   never copies one selection onto another. Keep earlier saves on close.
8. **Open full Browse** passes the active role and draft to the repository.
   Preserve the original draft on cancel. Accept **Save for** the named role
   only if its selection and capture still match. Return to the same picker.
   Offer to save, keep editing or discard unsaved changes. **Unlink source**
   removes only that service's link.
9. Scope saved choices to the workspace, provider, map, overlay and service
   or workload. Different roles can deliberately share code. Keep matching
   roles across maps separate from implementation choices.
10. Revalidate [stored links](../../docs/reference/storage.md#architecture-navigation)
    on reopening. Folders survive edits to their contents. Changed file
    versions, missing source or a different declaring file require review.
    Explain when storage is unavailable, full or temporary. Never save
    excerpts or temporary variables with a link.
11. **Browse source** uses ordinary reading mode. A single folder opens at
    that folder. A file or declaration opens at its exact location. Multiple
    roots show their combined files and declarations, with a visible service
    scope and **Show whole repository**. Widening the search never changes
    the service link. Returning to the scoped selection restores its position.
12. **Explore Main** opens or reveals the precise function in the current
    Explore task. Leave **Calls** closed on arrival and preserve
    the reading position of a function already on the canvas. Keep
    other bubbles, branches, groups, zoom and pinned revisions intact. Do
    not populate an entire trace or silently create a task. A full task
    offers the existing task controls and a route back to the map.
13. Following a call uses Explore's normal destination choices and confidence
    labels. A function outside the selected folder can be a shared helper.
    Crossing a folder boundary alone creates no service connection. A
    historical or pinned function stays at its own revision.
14. An arrival from Architecture shows a compact return action naming the
    service or connection. Browsing other files or opening helper functions
    keeps that route available. Ordinary visits through the header resume
    each view's existing work without imposing a service filter.
15. **Find in Architecture** answers which roles use the current location.
    List all compatible matches by system, role and configuration, including
    a clearly marked temporary selection when available. An unaccepted build
    hint alone establishes no match. Explain missing or incomplete results.
    Choosing a result focuses that service on the map. Preserve ownership and
    the starting trail.
    If no map is open, offer to open Architecture. If no link exists, allow
    the reader to pick a role and review the current location as a proposed
    source. Use the same explicit save as a selection begun on the map.

### Work across a boundary

16. Architecture distinguishes Compose dependencies, addresses, selectors, ownership,
    matched routes, message channels and possible data access. Show which
    file supplied each reason, including both origins and the effective
    setting for a repeated Compose dependency. Label each overlay arrow
    **Added**, **Both** or **Base** using the displayed connection reasons
    independently of the service labels. Direction and filters keep
    their existing meanings.
    Direction counts cover the selected participant. Keep selection and
    branch expansion independent. **Map tools → Same service on other maps**
    lets readers choose a matching service without leaving the current map.
17. A connection can show its precise client, channel or contract, candidate
    handlers and the evidence for each. Selecting code opens the relevant
    side in Browse or Explore. Returning can continue the same branch across
    services. A deployment link alone never draws a function call in Explore.
18. For “Can this handler reach this outgoing call?”, keep the two endpoints,
    alternatives, limits and gaps on the map. Open the supporting function
    path in Explore on demand. A missing middle step stays visible even when
    another call matches. Reader choices and static candidates never prove
    runtime execution, ordering or message delivery.
19. Offer **Code structure** and **Requests, messages & data** under
    **Map tools** for the selected service. Code structure shows relationships
    by module, declaration or custom group. Preserve shared and unassigned
    members. Select an arrow to open a reference in Browse or its target
    function in Explore. Leave general file reading and call traversal to
    those views. Keep file and directory reference counts in Dependencies.
    Requests, messages & data shows outgoing interactions and registrations.
    Trace callers from a specific site or trace interactions from a handler.
    Show a filter only when it can change the results.

### Leave and return safely

20. Returning restores the originating map, service, open branches, selection,
    filters, hidden services, camera, scroll, active reason, pins and operation
    trail, including a deliberately closed details panel. Restore keyboard
    focus to the originating control or the nearest surviving equivalent.
    A round trip through Browse and then Explore obeys the same rule.
21. A separate browser tab targets the exact originating map. In an embedded
    editor the same journey works within the panel. Preserve modified clicks
    and ordinary history. If the original map is gone, offer an explicit fresh
    map and keep current work intact. Never commandeer another open map.
    If the original map has since changed, offer to resume the earlier
    selection without overwriting the newer one.
22. Check that both the source and intended destination still match before
    showing a result or accepting a draft. If the reader changes service,
    configuration or task during loading, ignore late results. A failed or
    cancelled transition leaves the last usable view and a way to retry.
23. If the capture expires or files change, keep already displayed evidence
    labelled with its original version. Explain what requires refresh. Never
    substitute a same-named declaration or silently mix old and current lines.
    Ask for temporary variables again when the original configuration can
    no longer be resumed.
24. Preserve these actions across the diagram, summary, table and paged
    inventory wherever their evidence is available. All actions work by
    keyboard and touch. Keep labels and focus visible on narrow screens.
    Use text or symbols alongside colour to distinguish evidence and state.
25. Two Explore tabs can change the same task independently. Preserve a
    divergent edit as an explicitly identified recovery copy and tell the
    reader. Never overwrite the newer task or silently resurrect a deletion.
    If storage is full, keep the work onscreen and explain the failure.
26. Show likely project calls early in Explore. Keep every written occurrence
    reachable and distinguish a candidate from a verified binding. Reopening
    a function preserves the reading position and makes its calls discoverable.
27. If leaving a single panel would lose a pin, trail, draft or temporary
    configuration, explain that before navigating and offer to stay. A named
    return always refers to the original departure. Returning after another
    visit must leave a way to recover the intervening position.
28. Recheck the assignment before applying a Browse draft. A changed or
    removed link invalidates the pending save. Offer only eligible source.
    A deployment file can explain a service without being its implementation.
29. With only startup evidence, explain why a trail cannot start. Keep the
    rule available for inspection, pinning and revisiting.
30. Preserve reverse tracing from an exact operation within the selected
    implementation. Distinguish inline callbacks in one installer, sibling
    handlers sharing a helper and commands without a standalone function.
    A general caller search cannot replace these scoped results.
