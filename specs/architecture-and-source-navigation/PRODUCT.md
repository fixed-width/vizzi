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
   | No linked or suggested code | **Open declaration** | Show how the role is configured. Offer **Link source** if the reader knows where its code lives. |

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
   **Save this folder** or **Save this file** accepts the detected location.
   **Choose in Browse** opens the picker, as do **Link source** for an unlinked role and **Change source**
   for an existing choice. Browse opens with a
   visible instruction such as “Choose source for worker” and the originating
   configuration. The map remains the place to review or remove the link.
7. Browse provides its usual repository tree, search, landmarks, declaration
   list and source reader. In selection mode, readers can include or remove
   folders, entry files, files and exact declarations, replace the choice with
   one item, and review up to 16 items. Searching and previewing leave the
   draft alone. Overlapping roots count each file once.
8. **Save for worker** applies the draft to the named role and returns to the
   same map with the source indicator updated. **Cancel** preserves the old
   choice. Leaving an edited draft offers save, discard or continued editing.
   A failed save keeps the draft available. **Unlink source** removes only
   the selected role's association and reveals any original suggestion.
9. Saving scopes a choice to this role, workload, map, configuration, tab,
   host and source capture. Several roles can use the same code. A matching
   name on another map or overlay gives no permission to copy a choice.
   Linking roles across maps remains a separate decision.
10. Saved links survive reloads within the current [storage limits](../../docs/reference/storage.md#architecture-navigation).
    If storage is blocked, full or tied to a temporary variables file, explain
    that the choice is temporary. No source text or variables file contents
    accompany a saved link. After a capture change, require a fresh choice
    before reusing the earlier assignment.

### Read and explore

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
    Choosing a result never changes ownership or erases the starting trail.
    If no map is open, offer to open Architecture. If no link exists, allow
    the reader to pick a role and review the current location as a proposed
    source. Use the same explicit save as a selection begun on the map.

### Work across a boundary

16. Architecture distinguishes Compose dependencies, addresses, selectors, ownership,
    matched routes, message channels and possible data access. Show which
    file supplied each reason, including both origins and the effective
    setting for a repeated Compose dependency. Direction and filters keep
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
19. Keep an optional component overview for relationships between service
    responsibilities and external boundaries. Preserve reader groupings,
    shared and unassigned members and their evidence. Open members in Browse
    and calls in Explore. File and directory reference counts and cycles
    remain in Dependencies, independent of deployments and responsibility
    groups.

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
