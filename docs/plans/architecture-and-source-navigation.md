# Architecture and source navigation

**Reviewed direction.** The [product specification](../../specs/architecture-and-source-navigation/PRODUCT.md)
describes the intended experience. The [Architecture guide](../how-to/inspect-services.md)
describes the current controls. This plan revisits the placement of work in
[milestones 2, 3 and 7](architecture-view.md) while retaining their source
evidence and reader outcomes.

## Decision

Keep the service map open while someone decides **where to look**. Let a
reader open the right file or function directly in the view that already
supports their next task. Give them a reliable way back, even after they
follow a different branch.

During the Voting App walkthrough a reader needed instructions to find
`UpdateVote`. Making the next button prominent shortened the path. It also
gave Architecture a file browser, a source reader and a call navigator.
That creates three places to learn overlapping behaviours and several
places to fix the same navigation problems.

Use two questions when proposing a control.

1. Does the answer depend on the chosen system, role, configuration or
   service boundary? If so, Architecture should explain it.
2. Can the reader finish the task using an existing view if we open it
   at the right location? If so, improve that view and the route into it.

A short, pinnable excerpt can explain a claim in any view. Once the reader
wants to search, move around a file or follow a helper, the existing source
tools should take over.

## What each view contributes

| View | Reader's question | Responsibility in this journey |
| --- | --- | --- |
| **Architecture** | Which parts of this system interact, and what supports that claim? | Services, configurations, source links, service entry points, external interactions, cross-service trails and gaps. |
| **Browse** | Where is this code, and what else is here? | Repository navigation, scoped search, files, entry files, declarations, reading and selection for a named role. |
| **Explore** | What calls this function and what might it call? | Functions side by side, references, caller and callee choices, branches, pinned versions and the active task. |
| **Dependencies** | Which files and directories refer to one another? | Written references, counts, cycles and their evidence. A service link can provide a starting directory. |
| **Compare** | What changed between these versions? | Existing review and revision tools. Preserve version identity when continuing from a service. |
| **Saved locations** | What did I want to revisit or explain? | Existing anchors, notes and reader connections. Linking code to a service creates no bookmark. |

Preserve the [working set](../visual/WORKING_SETS_PRODUCT.md) as the place
to keep code visible while investigating it. A service link is context for
a journey. It does not globally filter other tasks, change repository facts
or require a new top-level view.

## Walkthrough with the Voting App

Use [Docker's Voting App at `63e9150`][voting] with the root Compose file
and no overlay. The earlier workflow was **worker → Preview worker/ →
Follow calls → UpdateVote**. The direct workflow is **worker → Explore
Main → UpdateVote**.

### Where does the worker save a vote?

1. Select **worker**. Its map stays visible. The service details could read
   as follows, with the most likely next action first.

   ```text
   worker                                      [ Explore Main ]
   Source              worker/                 [ Browse source ]
   Build context       docker-compose.yml · 45
   Starts after        redis   db
   ```

   **Manage source** opens a picker with `worker/` selected. **Save & close**
   links that folder. You can start reading without saving. Select a
   dependency arrow to inspect its declaration.
2. **Explore Main** opens [the worker entry point][main]. Select
   **Calls** to inspect possible destinations. In the earlier build [UpdateVote at line 53][call]
   was call 20 of 23, behind two pages of unrelated results. Expose likely
   project calls early and retain the complete written list. Explore
   opens the matching function beside its caller and labels a name-only
   match as a candidate. Read the [insert and update statements][sql].
   Keep both functions available to compare with another branch.
3. **Return to worker** restores the map. **Browse source** is the alternate
   route for reading the whole file or finding something else in the folder.
   Browse and Explore retain their own positions.

### What if I found the code first?

Start in Browse at `worker/Program.cs`, or in Explore at `UpdateVote`.
**Find in Architecture** offers the roles already linked to that location.
With no saved link, choose the system and role before offering the file or
function for review. Saving a link should never be a prerequisite for
returning to the map that sent the reader here.

The difference matters when a library serves both a web process and a
worker. **Return to worker** has one destination. **Find in Architecture**
can have two. Following a helper out of the worker's folder preserves the
return route without assigning the helper to the worker.

### How does a submitted vote reach the result screen?

This is the question Architecture should help answer. The source locations
below are a manual answer key for the walkthrough. Automatic recognition of
every step remains unverified.

| Evidence to check | What it supports | What remains uncertain |
| --- | --- | --- |
| [Compose declarations][compose] | Startup requirements involving Redis and the database. | Which requests, messages or SQL statements occur. |
| [Python pushes to `votes`][push] and [C# pops from `votes`][pop] | Compatible producer and consumer sites to check against the configured Redis peer. | Whether a particular value was delivered or processed. |
| [C# writes votes][sql] and [JavaScript counts them][result] | Two operations against the votes table. Check their database bindings separately. | Whether the read includes any particular write. |

Keep the trail and its gaps in Architecture. Inspect a specific invocation
in Explore or a binding in Browse, then come back to the same hop. A Redis
list and a SQL table happen to share a name here. The name supplies no
connection between them. The worker code is the evidence to investigate.

All five links on this root map are startup rules. When no candidate can
start a trail, explain what the rule establishes and keep its evidence
pinnable and revisitable. Exercise actual hops separately with a supported
HTTP or gRPC example.

## Where each service task belongs

| Capability | Destination | What the reader needs |
| --- | --- | --- |
| Source suggestion, linked path and saved indicator | Service details on the map | Provenance, explicit acceptance, changes, removal and per-workload choices. |
| Folder, file, entry-file and declaration picker | Architecture setup with optional full Browse | Multiple roots, one declaration in a shared file, support-file filters, cancellation and previous selections. |
| General preview and file reader | Scoped Browse | Exact file version, line and column, search and a route back. Keep short evidence excerpts on the map. |
| Local calls, callers and function definitions | Explore | Start at the correct function or call site, retain candidates and ambiguity, preserve task layout and return. |
| **Requests, messages & data**, **Find matching calls**, channel and peer actions | Service or connection details | Keep outgoing operations, handler registrations and subscriptions together. Distinguish callers across services from callers of a function. |
| Multi-hop operations | Architecture with individual steps in Explore | Branches, exact matching exits, alternate targets, unsupported steps, pins and return to a particular hop. |
| Module and responsibility overview | **Map tools → Code structure** | Group boundaries, shared helpers, unassigned members and the ability to compare incoming and outgoing references. Keep manual groups editable. |
| Declaration graph and module imports | Code structure | Select connections to see the exact references. Open the source in Browse or the target function in Explore. File and folder counts belong in Dependencies. |

The existing [component research](../explanation/service-internals.md) shows
why a single file can contain several responsibilities. Moving everything
into a directory matrix would lose that distinction. Keep the ability to ask
which component accepts a request and which external service it reaches.
Move general source inspection out of that overview.

## Architecture button review

Use the same icon for an action wherever it appears. Give each icon button
a tooltip and an accessible name that includes its target when needed.

| Controls | Decision |
| --- | --- |
| Zoom, percentage and fit | Reuse the shared map widget. Keep the diagram visible when fitting. |
| Service name and centring | Show the name as text. Put a crosshair next to the zoom controls. |
| Expand and collapse | Use separate **+** and **−** controls on each branch. Keep the label **Collapse branches** for the wider action. |
| Refresh | Use the refresh icon. Show **Refresh to latest** when there is a new capture to review. |
| Evidence | Use pin, unpin, back, disclosure arrows and close icons. Keep **Open in Browse** to identify the destination. |
| Lists and dialogs | Use chevrons for paging and the existing **×** to close. Keep labels on save, cancel and delete actions. |
| Cross-map links | Use the unlink icon on individual entries. Name each **Open** destination and distinguish **Delete link** for the whole set. |
| Service list | The server icon changes to `</>` for a saved source link. Automatic detection keeps the server icon. Show a colour and name for each reader group. |
| Source and map actions | Keep **Explore**, **Browse source**, **Open declaration**, **Manage source** and **Map tools** as text. The targets differ even when the same file is involved. |

## Delivery order

Each increment should leave a usable workflow. Keep the current dialog as
an explicit fallback during migration. Remove an old route only after its
replacement works in the browser and embedded workspace.

1. **Protect the working set and return position.** Prevent a second Explore
   tab from silently overwriting a newer shelf. Retain conflicting work,
   including after closing in either order. Capture the map position for
   each departure. If the map has moved, offer both positions. In a single
   panel, keep temporary state live or warn before leaving and allow staying.
   Cover denied storage, oversized records, stale drafts and expired origins.
2. **Prove the round trip on a real service.** Start with **Explore Main**
   from the existing worker selection. Use the existing Explore task and
   make the written calls discoverable, including when Main is already open.
   Pin a connection, follow a helper and return to that exact pin. Exercise
   a second language, several possible handlers and a service with no local
   code in the same increment. Leave the current source picker intact.
3. **Make service source a Browse scope.** Open one folder, file, declaration
   or a union of roots. Keep the reader's prior repository search recoverable.
   Carry the return route through Browse → Explore. Once those journeys
   work, retire the dialog's general file reader.
4. **Set up service links on the map.** Keep the picker open across services.
   Let Browse continue a selection and return it to the same service.
   Preselect detected folders in the picker. Allow the reverse journey from an existing file or function.
   Reopen existing saved choices, verify cancel, unlink, shared code,
   switches and stale captures. Offer eligible implementation source only.
   Check deployment metadata and eligible files without an analyser separately.
5. **Separate local calls from system trails.** Route local navigation to
   Explore. Keep the existing analysis that checks whether a specific
   handler might reach a specific exit. Let readers open the evidence
   behind a hop and return to the branch. Retire the standalone local call
   reader once alternatives, gaps and cross-service continuations survive.
   Retain scoped reverse tracing from an exact exit even without a known
   handler. Check sibling callbacks, shared helpers and top-level commands
   in both directions before removing a route.
6. **Evaluate the remaining component tools.** Compare the responsibility
   overview with scoped Browse, Explore and Dependencies on the [existing
   reader questions](../development/service-internals-evidence.md#checks-to-carry-into-a-reader-trial).
   Keep the overview focused on relationships and custom groups.
   Update user guidance and the changelog with each shipped behaviour change.

The first reader trial covers increments 1 and 2. Ask an unfamiliar reader
to locate the write and return with the pin intact, without naming the
controls. Repeat with Main already open.

## Migration status

The direct routes, Browse selection and return controls are available for
the [first trial](../development/service-internals-evidence.md#architecture-and-source-navigation).
Architecture owns source setup. **Manage source** on a selected service and
**Map tools → Link service sources** use the same picker. **Save & next**
saves each service independently. **Open full Browse** continues the
selection in the full repository when more context is needed. **Save & close**
returns to the map.

The standalone source reader and local call dialog have been retired.
Use **Browse source** for reading and **Explore** for following functions.
The component diagram links to those views from individual references.
Service traces start from a request, message, data operation, registration
or a selected hop. **Find in Architecture** focuses the matching service.

For a setup trial, open `docker-compose.images.yml` in the Voting App.
This file has no build paths. Link `result`, `vote` and `worker` to their
respective folders. Leave the external database and cache unlinked.
Reopen Vizzi at the same address and check that the three links still
work, then open the base map to check that it has its own choices.

## What the Voting App revealed

The worker has one module. Its six possible internal calls originally
appeared as a single loop. **Code structure** now starts with individual
declarations when a single module has internal calls and 2–18 declarations.
This uses the existing small-diagram limit. For larger modules the reader
can switch to **By declaration**. **Group code** is optional. It becomes
useful when grouping database or queue functions reveals relationships
that the package layout hides.

For this version of the worker, four possible database operations were
mixed with 38 other calls, including operators. **Requests, messages & data**
now starts with the four operations. The containing method and the previous
three lines help distinguish the write in `UpdateVote` from setup and
keepalive code. A reverse trace starts at the exact call site. Explore
remains the place to follow individual functions.

The database username and password settings originally counted as skipped
connections. The coverage badge now excludes ordinary variables. A reader
checking why an expected address is missing can inspect setting names
under **How Vizzi builds this map**.

## Decisions to revisit after the first trial

- **Where should a function open?** Start in the active Explore task. If
  readers find that visiting a service disrupts unrelated work, evaluate an
  explicit choice of task. Avoid creating one task per service automatically.
- **How much source belongs beside a connection?** Start with the supporting
  occurrence and a pin. Record cases where the reader needs more context to
  judge a relationship and repeatedly switches views to get it.
- **Which internal diagrams earn their place?** Test whether a reader can
  explain which part of Checkout can charge a card using the responsibility
  overview. Compare with the same task in Explore. Treat a faster route to a
  file and a more accurate account of responsibilities as separate outcomes.

## Where to build on existing work

| Existing surface | Reuse | Gap to address |
| --- | --- | --- |
| [Map](../../crates/vizzi/web/service-map.js) and [source choices](../../crates/vizzi/web/service-implementation.js) | Role, suggested roots, saved choices, pins and map position | Offer destinations directly from a service and keep associations independent of the dialog. |
| [Navigation](../../crates/vizzi/web/architecture-links.js) and [shared header](../visual/HEADER_PRODUCT.md) | Targeted return, source lookup and same-tab restoration | Retain the origin over a second transition and detect unavailable or superseded destinations. |
| [Browse](../../crates/vizzi/web/app.js) | Source tree, search, landmarks, declarations and exact file opening | Support several roots and a reversible, role-specific selection without duplicating the reader. |
| [Explore](../../crates/vizzi/web/visual-workspace.js) and [call destinations](../explanation/call-destinations.md) | Verified function opening, call choices, evidence and task history | Start directly from a service entry or an exact site without replacing an unrelated task. |
| [Service analysis](../../crates/vizzi-core/src/architecture/implementation/components) and [trail](../../crates/vizzi/web/operation-trail.js) | Entry and exit analysis, scoped reachability and cross-service evidence | Preserve distinctions between possible paths, resolved source relationships and reader decisions. |

## How to judge the change

Give a reader a question before showing any walkthrough. Compare the current
and proposed routes on equivalent tasks. Record their first action, wrong
turns, switches, time to the supporting lines, ability to explain the evidence
and whether they recover the starting context unaided. Use a fresh application
for transfer. The Voting App is now a development example. Scripted checks
can establish correctness and cannot establish discoverability.

| Check | What must remain true |
| --- | --- |
| Reader starts in Architecture, Browse or Explore | They can reach the same role, source and function. A file shared by several roles offers a choice. |
| Two maps, an overlay, a pin and an in-progress Explore task | Return targets the right map. The other map and existing task layout stay intact. Repeat with one embedded panel, keyboard navigation and a narrow viewport. |
| Two writers and two departures from one map | Edit both tabs, close in each order and reopen. Preserve both versions. Resume either departure without destroying the newer selection. |
| Temporary configuration and an edited draft | A failed or outdated save leaves the draft available. Changing or unlinking the original assignment invalidates a pending edit. |
| Compose, Kubernetes, Backstage and HTTP in source | Preserve provider identity and provenance. Include same-named deployments, a Service matching two workloads, a catalogue entry with no code, and a source-only route. |
| Cross-language fixtures | Exercise every supported analyser and provider for shared behaviour. Include missing syntax, ambiguity, expired captures, late responses and a file that changes while selecting it. |
| Paged or incomplete maps | Keep hidden alternatives discoverable and coverage visible. Opening a service must not require scanning the entire repository. Measure latency separately on an optimised build. |
| A request with a missing middle step | The reader can identify the gap, inspect alternatives and return without accidentally attributing the request to an unrelated call. |

If readers repeatedly lose context during a switch, fix the destination or
return journey before retiring the fallback. If a component task gets worse,
keep that capability available and document the specific question it answers.

[voting]: https://github.com/dockersamples/example-voting-app/tree/63e9150ca17af4ed05880d4245e486481f73fcb4
[compose]: https://github.com/dockersamples/example-voting-app/blob/63e9150ca17af4ed05880d4245e486481f73fcb4/docker-compose.yml#L6-L65
[main]: https://github.com/dockersamples/example-voting-app/blob/63e9150ca17af4ed05880d4245e486481f73fcb4/worker/Program.cs#L15-L21
[call]: https://github.com/dockersamples/example-voting-app/blob/63e9150ca17af4ed05880d4245e486481f73fcb4/worker/Program.cs#L53
[sql]: https://github.com/dockersamples/example-voting-app/blob/63e9150ca17af4ed05880d4245e486481f73fcb4/worker/Program.cs#L133-L151
[push]: https://github.com/dockersamples/example-voting-app/blob/63e9150ca17af4ed05880d4245e486481f73fcb4/vote/app.py#L25-L37
[pop]: https://github.com/dockersamples/example-voting-app/blob/63e9150ca17af4ed05880d4245e486481f73fcb4/worker/Program.cs#L40-L53
[result]: https://github.com/dockersamples/example-voting-app/blob/63e9150ca17af4ed05880d4245e486481f73fcb4/result/server.js#L41-L49
