# Inspect services in Architecture

Use Architecture to follow relationships between services. For one program,
[Browse](browse-source.md) shows files and entry points,
[Dependencies](inspect-dependencies.md) shows links between files and folders,
and [Explore](follow-captured-calls.md) follows calls between declarations.

## Open a system map

Choose **Architecture** in the workspace header. Start with one question.

- **What does this service do?** Select its name on the map or in the
  list. **Explore** opens the starting function. Choose **Calls** there to see what it calls. **Browse
  source** opens the service’s files. Both work as soon as Vizzi finds source.
  [Manage source](#choose-an-implementation) changes the link.
- **Why are these services connected?** Select the arrow. For example,
  **Dependency + address** means one service lists the other in
  `depends_on` and also has a setting pointing to it. Choose either reason to
  see its line and the destination side by side. For an address, use
  [Find matching calls](#follow-an-address-into-code) to look for a
  request and a possible handler.
- **Is this the right environment?** Select the current map name at
  the top left to [switch maps](#switch-between-systems). The map
  keeps each environment separate.

Small maps open as a diagram. Busy maps open as a
[searchable summary](#read-a-busy-map). Use the **Map format** selector
to change views. **Table** lists outgoing connections. **Groups**
shows connections between groups. A focused service turns blue.
The server icon changes to `</>` when you save a source link.
An automatically detected folder keeps the server icon. A coloured dot and label
identify a group you created.
Choose **← Overview** to return.

### Read the arrows

Select **?** beside the connection filter for the rules that apply to
the current map. There are two independent choices.

- **Connection type** chooses what the arrow means. **All connections**
  shows every reason, counting each direction once. **Dependencies**
  shows Compose `depends_on` entries. **Addresses** shows settings that
  point to another service. **Selectors** shows Kubernetes label matches.
  A connection can appear in more than one category.
- **Direction** counts direct connections to the selected item. **Incoming
  only** shows arrows ending there. **Outgoing only** shows arrows starting
  there. **Both directions** counts each direct arrow once. A self-reference
  appears in both one-way counts.

For example, suppose `worker` lists `db` under `depends_on`. The arrow
`worker → db` means Compose starts `db` first. It’s outgoing for `worker`
and incoming for `db`. If every arrow points at `db`, choosing **Incoming
only** there leaves the picture unchanged. If there are no matching
address settings, **Addresses** shows zero connections even if the
application uses the database.

**Both directions** restores earlier branches. For example, select `db`
in the Voting App, then select `worker` on the diagram and press its **+**. Two arrows leave `worker`, one to `db` and
one to `redis`. The third arrow, `result → db`, belongs to the open
`db` branch. Choose **Collapse branches** to see only `worker`’s neighbours.
The connection-type menu counts the entire visible neighbourhood.
Paged maps load counts for the selected view on demand.

Choose **Pin** to keep a snippet visible while inspecting another
connection. Select the highlighted arrow again or use the back arrow
to collapse the details. **Recent** keeps one entry for each direction
between two services. Use the up arrow beside it to show a pin or operation
trail again. After a saved edit,
[refresh the map](#refresh-after-edits) to check for changes. Browse
links are available for the current version only.

### Leave the map and return

If a declaration or code preview opened a [separate source tab](#return-from-explore-or-browse),
choose **Architecture** there to return to the original map and its pins.

Use the header to visit another view in the same browser tab. Return to
**Architecture** to resume the map, search, filters, zoom and open branches.
Vizzi [remembers your position](../reference/storage.md#architecture-navigation),
rechecks open connections and reads pinned lines again. An earlier
version may no longer be available. Temporary variables files must be
selected again. Reloading resets the map and rechecks [saved source links](#save-or-change-a-link).

### If Architecture is missing

Vizzi shows the tab when it finds a connection in Docker Compose,
Kubernetes, a [Backstage catalogue](#read-a-catalogue) or
[HTTP in source](#follow-http-in-source). It checks up to four selections
per method. A single entry point or a list of unconnected services
doesn’t enable the tab. Open `/architecture` directly on the local host
to select a different map, supply a configuration or inspect
[Coverage](#when-a-connection-is-missing).

## Follow HTTP in source

1. Choose **HTTP in source**. For example, a call to
   `http://catalog/items/42` in `services/web` can match a
   `GET /items/{id}` registration in `services/catalog`.
   The HTTP method and complete path must agree. A loopback address needs an
   explicit port and a matching listener. If different service folders
   could receive the same request, check **Coverage**.
2. Select a connection. The left card shows the request and the right
   card shows the route. Inspect **Client address**, **Route prefix**
   or **Listener port** when available. Choose **Trace client** or
   **Trace handler** to follow calls in the corresponding implementation.
   For other requests to this service, focus it and select **Incoming only**.
   **Find callers** requires a deployment with configured addresses.
3. Select a service folder and choose **Browse source** to read it or
   **Manage source** to select different files.

This search only shows folders participating in a match. It uses sibling
folders, project and entry locations, and conventional layouts such as
`services/<name>`. Folder names are hints. A static match cannot tell
you what was running. Dynamic hostnames, runtime configuration, gateways,
generated bindings and settings supplied only at deployment can leave
gaps. Use a deployment method for those configuration references.

## Discover programs

1. Select a service and open **Browse source**. Set **Show** to **Entry
   files**. To change the selection, open the picker from **Manage source**.
   Use a folder or path filter to narrow the selection.
2. Open a file to check its startup code. Some programs come from project
   metadata such as a Cargo `[[bin]]` path or a `package.json` `bin` entry.
   For detailed manifest evidence open **Manage source**, then **Preview** or **View code**.
3. **Include tests, examples and tools** brings back files hidden by
   path conventions. These hints can be wrong. The **Files** and
   **Declarations** lists always include the full source selection.
4. In the picker, choose **+** or **Use only**, then **Save for** the
   named service. Add supporting folders first if needed.

Entry files include [Browse landmarks](../reference/languages.md#execution-entry-point-landmarks).
An entry signature with a partially parsed body carries a separate warning.
An executable file alone creates no participant or network connection.

## Read a catalogue

Choose **Backstage catalogue** to open the captured
[catalogue descriptors](../reference/languages.md#shared-limits).
Names include the namespace. Choose **Groups** for the declared systems.
Filter by **Ownership** or **Membership** to see who owns a component
or where it belongs. Select its source location and **Declared owner**
to inspect an owner even if the corresponding group is absent.

Compare **Provides API** and **Consumes API**. Each arrow leads to a
declared API. To investigate an actual call site, switch to the deployment
and [follow a configured address](#follow-an-address-into-code). Vizzi
reads local descriptors only. Locations and remote substitutions stay
outside this selection.

## Associate participants across systems

Use **Map tools → Same service on other maps** to jump between different
descriptions of one service. For example, a Compose service called `worker`
and a Kubernetes workload called `vote-processor` may run the same code.
You decide which entries belong together. A link leaves each map's
connections and source choices independent.

1. Select `worker` and choose **Map tools → Same service on other maps**.
2. Choose the Kubernetes map. Find `vote-processor` and select **Link**.
   The Compose map stays in view.
3. Select **Open vote-processor** to visit its map. The current service
   is labelled **Current**. **Link another service** adds a third entry.
4. Use the unlink icon to remove one entry or **Delete link** to remove
   the set.

To include a configuration with temporary variables, open it on the map,
select the service and choose **Link with** followed by the link name.
**Create a named link** lets you start with just the current service.
Reopening a temporary configuration requires selecting the file and
confirming the link again.

Use **Map tools → Same service on other maps** to revisit links from the overview.
Associations belong to this tab and capture. Refreshing to a different
capture clears them so a reused name cannot inherit an old mapping.

## Switch between systems

1. Select the map name above the diagram. **Discovery method** narrows
   the list. You can also search by path. **Unexplored** means you
   haven’t opened this map in the tab.
2. Select a source to open its map, or choose the file count to inspect
   the files first. **Preview** shows the first lines, and a file path
   opens Browse. **Open map** confirms the switch. Close the dialog
   with **×** or **Escape** to stay on the current map.
3. Select the map name again to resume the earlier selection. A base
   file, its overlays and configurations using temporary variables are
   separate choices. For **Variables required**, supply the appropriate
   file again. The number distinguishes choices made in this tab.
   Review the new folder suggestions and run **Find matching calls** again. Searches
   made with temporary variables are never replayed from saved folders.

## Group services

Choose **Groups** in the map format selector. Kubernetes participants start in their
namespaces and catalogue entities in their systems.
**Ungrouped** holds participants without a declared or reader
group. Sharing an image or source folder leaves services separate.

Choose **New group**, enter a name, select members and choose **Save group**.
Use **Find members** to narrow the list. Adding a member to another reader
group moves it there. Expand a group to see its members or edit it.
The diagram and inventory show each custom group’s name and colour.
Vizzi [saves groups in this browser](../reference/storage.md#architecture-navigation)
for this workspace, map and overlay, including across restarts.
Groups made with a temporary variables file stay on the open map.
Large groups show 32 members at a time. Returning to Overview restores
the member page and keyboard focus on the participant you opened.
Removing a reader group reveals each member's original group or returns it to
**Ungrouped**.

Choose a group connection to see its directed pairs. Select one pair for
the written references. For example, if a group contains `x` and `y`,
`a → x` and `y → b` contribute to separate counts. Neither implies
`a → b`. Hiding participants or filtering evidence changes the counts.
Editing a group leaves open source evidence intact.

## Explore a paged map

Above 512 participants or 4,096 references the map opens a compact
**Summary**. The total includes the whole selection. The inventory and
summary display up to 64 items at a time. The summary ranks items by
distinct connections. Several settings pointing to the same destination
from one service count once. The row also shows how many individual
references point in and out.

1. Use the search box above the list to search all names, including those
   beyond the current page. Select a participant to load its declaration
   and neighbours. **Incoming only** shows who refers to it. When a filter
   hides a connection, you can reopen it in **Recent** with its original
   direction and filters.
2. Select a directed pair. The source panel shows up to 32 written
   references at once. Use **Next** or **Last** to reach later occurrences.
3. Use **Overview** to return, or switch to **Groups** for a different
   breakdown. For a diagram, full table, configured peer suggestions or
   multi-hop operation trails, select a smaller system.

## Refresh after edits

Choose **Refresh to latest** to load saved changes. Vizzi keeps the
selection's groups, filters, hidden participants and view position when
they still apply. It checks open references against the new declarations
and flags moved, changed, ambiguous or missing evidence. If a code
candidate changed, run **Find matching calls** again. For gRPC, the saved protobuf
declaration must still match along with the client and server. If several
candidates match the saved locations, choose the contract again.

A pin marked **Earlier capture** still shows the original source, even if
the service was removed or its name reused. Compare it with the current
reference before replacing it. Reloading or closing the Architecture tab
discards its position and pins. Saved groups remain available.

## Read a busy map

Choose **Summary** in Overview or in an open neighbourhood. Busy maps
open in Summary if the names would be too small to read. Choose
**Diagram** to inspect individual arrows. Drag the background or use
Alt + scroll to pan. Scroll or pinch to zoom around the pointer. Use the
**Zoom to fit** icon or press **Home** with the diagram focused to see
the entire diagram. Zooming keeps the current format.

In a neighbourhood, the focused service stays highlighted at the top of
Summary even when it has no matching connections. Use the crosshair beside the zoom
controls to bring the selection back into view.

1. Find a busy service. Each row groups its incoming and outgoing neighbours
   by relationship. For example, **100 incoming Addresses** on a collector
   means 100 distinct participants have settings pointing to it.
2. Select a count and type a name in **Find a neighbour**. The results show
   the direction of each connection. Select the arrow to inspect the written
   reference of that type, or select a service to open its neighbourhood.
   Services with no matching connections remain available below the rows.
3. To set aside a collector, database or other shared service, select the
   eye beside its name in the list. Its connections disappear from all three
   formats. Use the same control to restore it or select **Restore all**.
   Hidden services stay searchable in the inventory. Hiding a service
   outside the current branch leaves the diagram in place.

Use the connection total above the map. Summary
counts can overlap when both endpoints have a row or the same pair has
several kinds of evidence. Hiding both endpoints removes their pair only
once. **Coverage** separates hidden pairs, additional pairs excluded by
the evidence filter, unresolved references and other omissions.

## Explore a branch and return

1. In **Overview**, select a service in any format. The file and
   line above the graph open a declaration preview. Press **Escape** to close
   it. **Open declaration** takes you to the same location in Browse.
   A detected folder, when available, gives you a starting point for
   [finding code](#follow-an-address-into-code).
2. Select a neighbour to see its declaration and source actions. Press
   **+** on the node to reveal more connections. Press **−** to collapse
   just that branch. Other expanded services keep their positions.
3. Use **Zoom to fit** to see all open branches. Select an arrow to inspect the
   reference. Its tab below the map lets you revisit the branches
   that were open when you first inspected the pair. **Collapse branches**
   keeps just the current service and its immediate neighbours under the
   selected direction and evidence filters. Selecting a service in the
   inventory starts a fresh neighbourhood with both directions visible.
4. Select **← Overview** or press **Escape** with focus in the diagram.
   Vizzi restores the format, visibility choices, filters, zoom, scroll
   position, selected reference and original pin. In Summary, the open
   group and its search are restored too. If you
   changed the written reference on a branch, the original preview and
   code search settings return with the overview. Other pairs you inspected
   remain available below the map.

Press **Tab** from the start of the page and activate **Skip to map**
to bypass the header and list. In the search box, press **↓** to enter
the results. Use **↑** and **↓** to move between rows and **Tab** for
the visibility control. Press **Enter** on an arrow to inspect it.
**Escape** in the details returns focus to the map.

## Choose an implementation

**Source** shows the location Vizzi uses for Browse and Explore. In the
Voting App, Compose sets the build context to `worker/`. Vizzi finds
`Main` there, so **Explore Main** is ready to use. Hover over the source
label or open **Manage source** to see how Vizzi found the folder.

**Saved source** marks a location you explicitly chose for the service.
Saving is optional. You can open code and choose an entry point without
saving a link.

| Question | Starting point |
| --- | --- |
| Where does work start? | **Explore** opens a named function. **Choose entry point** lists possible starts with their files and lines. |
| Which files belong to the service? | **Browse source** shows the selected files, entry files and declarations in Browse. |
| What can lead to a request, message or database write? | Open **Map tools → Requests, messages & data**. Choose the site, then **Trace callers**. |
| Which parts of this service call each other? | Open **Map tools → Code structure**. Choose **Group code** to organise files and functions by what they do. |
| Why does this service depend on another one? | Select the arrow and check the supporting declarations. |

For a Kubernetes Service, use **Choose workload** to focus a matching
workload. Each workload has its own source. Hidden workloads remain
available in the chooser. Use **Next** and **Previous** for large lists.

If Vizzi finds no source, check **Open declaration**. A service
such as a database may come from an external image. Leave the role
unlinked unless the repository actually contains its code. If analysis
is incomplete, use **Browse source** to inspect the files directly.

### Link several services in one pass

Open **Map tools → Link service sources** from Overview. The list on the
left shows which services have links and which folders Vizzi detected.
Use the search box or page through the list to find a service. A
Kubernetes Service with matching workloads lists those workloads as
the places to link code.

1. Select a service. For a practice run, open `docker-compose.images.yml`
   in Docker’s Voting App. Select `result` and use **+** beside `result/`.
   This configuration uses prebuilt images, so you supply the source paths.
2. If the folder is correct, choose **Save & next**. Otherwise, use **+**
   to add a folder, **×** to remove one, or **Use only** to replace the
   selection. The selection belongs to the service named in the heading.
3. Choose **Save & next** to save immediately and advance to another
   unlinked service. Link `vote` to `vote/` and `worker` to `worker/`.
   You can also select any service in the list. If you have unsaved changes,
   choose whether to save them, discard them or keep editing.
4. Choose **Save & close** for the last service. You can leave external
   services such as `db` unlinked. Closing the dialog keeps previous saves
   and leaves the original map position, connections and pins in place.

### Save or change a link

For one service, open **Manage source → Choose source** or **Change source**.
This opens the same picker on the map. The **Save** action beside a detected
path, for example **Save `worker/`**, accepts that folder immediately.

- Set **Show** to **Folders**, **Files**, **Entry files** or **Declarations**.
  Switching lists keeps the selection. Select a folder name to look inside.
  Combine up to 16 items, then use **Save & view code** or **Save & next**.
- For the whole repository, choose **Open full Browse**. The current draft
  stays visible. Use repository search and **Add current location** or
  **Choose from list**. **Save for** the named service returns to the
  picker with its new selection. **Cancel** leaves the map draft intact.
  A newer assignment or a different service invalidates an older draft.
- **Manage source → Unlink source** removes just that service’s link.
  An automatically detected folder remains available.
- Use **Preview** or **View code** to inspect code on the map. **Browse
  source** opens the service’s files in Browse for reading.

Saved links [survive restarts](../reference/storage.md#architecture-navigation)
in the same browser and at the same address. A folder stays linked as you
edit the code inside it. If a folder disappears or a selected file changes,
look for **Review link** in the picker and select the source again. Temporary
variable configurations keep links only in the live map.

## Inspect the component map

Choose **Map tools → Code structure** after selecting a service. Use this
diagram to compare the parts of the service, including branches you
haven’t visited in Explore. It shows imports and possible calls in your
current source selection. Opening it leaves your saved source and the
deployment map unchanged.

In the Voting App, select `worker`. The diagram shows how `Main` can reach
`UpdateVote` and the two connection helpers. A small service with a single
module and internal calls opens **By declaration**. Choose **By module**
to see the package or file boundaries instead.

1. Select a node or expand its name in the list. Each group explains its
   boundary and shows the source root or declaration location. **Captured
   file** groups code without a known module and references to an entire
   file that spans several groups. For example, a top-level Ruby call can
   belong to the file while its possible target belongs to a module.
2. Select a file, declaration or type count to inspect its members. **Types
   & interfaces** includes classes, traits, type aliases, C# delegates and
   Java annotation interfaces.
   Use **Next** and **Previous** to see the members beyond the current page.
   Select a row to preview its source or **Open in Browse** for more context.
3. Follow an arrow from the referring group to its destination. A loop stays
   inside one group. The list below the diagram breaks down **Mixed**
   connections by evidence kind. Select a count, then an occurrence. For a
   matched call, switch between **Call site** and **Target declaration**.
   Choose **Connections** to return to the list.
4. Use **Find component** to locate a shared helper or an isolated file.
   Busy diagrams focus on one group and up to twelve connections. The
   list includes every group and its incoming, outgoing and unmatched
   references. Select another group to bring it into view.
5. Close the diagram to return to the service. If you opened the diagram
   from a source preview, **Back to source** reopens that preview.

**Call candidate** means exactly one compatible declaration name matched
within the selection. Other code or a different receiver can change the
answer. Clear **Show call candidates** to hide these links while keeping
the other evidence. **Bound call** has source-local binding evidence. Neither establishes
that a call ran. File-level imports appear **By module** and in **My groups** when the referring file is in scope. For a Java import
with one matching type, switch between **Import site** and **Target
declaration**. Selecting one declaration from a file
includes its own calls. A missing match can reflect an ambiguous name,
an external target or incomplete analysis.

## Group code by responsibility

A code group is a name you give to files or declarations that do a job
together. In the Voting App you can group `OpenDbConnection` and
`UpdateVote` as **Database** to see which other code uses that group.
This changes only the service’s code diagram in this tab. It leaves the
repository, service links and deployment groups alone.

For a larger service, try grouping two HTTP handlers and their shared helper.

1. [Open an implementation](#choose-an-implementation) covering those
   layers. Choose **Map tools → Code structure → Group code**.
2. Enter a **Group name**, such as Orders. In **Declarations**, select
   the order handler. Choose **Files** and select the file containing
   the order logic. Select a name to preview source and use its checkbox
   to assign it. A file can be selected as a whole only if the original
   selection includes the whole file.
3. Choose **New group**. Enter Payment and select the payment
   handler and its supporting code. Selecting a member already assigned
   elsewhere moves it. An explicit declaration always takes precedence
   over its file. Removing that declaration's assignment reveals the
   file's default again.
4. Add a Repository group, select **Shared code** and add the database
   helper. This marks a single group as shared. Each caller still needs
   its own supporting reference.
5. Choose **Apply to diagram**. Select an arrow to compare the written sites
   and targets. You can [trace an operation](#follow-an-operation) from
   the same declarations and inspect framework registrations separately.
   A path through a group alone does not establish a call.
6. Switch to **By module** or **By declaration**. **Previous source**
   keeps the last preview available across the switch. Return with
   **My groups**. To change or remove a group, choose **Edit
   groups**, select it and apply the changes. Removing the final group
   returns to the structural map. **Cancel** discards the draft.

Regrouping updates which calls leave a group and which callbacks are
registered from another group. The calls and registrations themselves
keep their original source sites.

A structural group can remain for unassigned declarations, top-level
statements, imports or a package split between responsibilities. A file
can contribute declarations to several groups. File counts can therefore
overlap. You can create up to 64 groups with 256 explicit members in total.
A name can contain up to 128 UTF-8 bytes.

### Review memberships after edits

The tab remembers code groups separately for each role, configuration and
implementation selection. After **Refresh to latest**, check that the source
link is still valid and open **Code structure → Review groups**. If you had to select
different roots, choose **Group code → Review earlier groups** to
check the last plan for the same role. Reopening with a replacement
variables file starts a separate configuration.

Review changed members against their new source. Choose **Confirm** to
keep a matching declaration or file. When an item is missing, renamed
or outside the selection, remove its old entry with **×** and choose
the replacement yourself. A moved declaration in another file never
inherits an assignment by name. Remove groups left empty, then choose
**Apply to diagram**. Closing or reloading the tab discards these choices.

## Locate entry points and exits

Open [Code structure](#inspect-the-component-map). **Entry points** and
**Interactions** above the diagram cover the selected implementation.
Expand a group to inspect its own entry or interaction count.

1. Choose **Entry points** and filter by kind. For a command, look for an
   execution landmark. For a worker without an HTTP listener, try
   **Subscription** or **Callback registration**. The preview shows the
   written registration and the reason it was included. When several HTTP
   methods share a route, select each method to inspect its own handler.
2. Use **Related source** to switch between the registration and an inline
   callback, a marked implementation or a possible target. Compare all the
   alternatives before attributing behaviour to a plugin. For example, a
   Python **Hook contract** can have several marked implementations. Which
   plugins are active depends on the running application.
3. If a registration refers to code in another group by name, look for
   **Possible registered target** in that group to return to the registration.
   **Unresolved callback** means the registration is visible but Vizzi
   couldn't identify its implementation in the selection.
4. Choose **Interactions**. The initial list shows network requests,
   possible message publications and data access. Choose **Other calls**
   to see calls across groups or calls without a known destination. A call can cross a component boundary within one
   service. **Unresolved call** means Vizzi couldn't match the expression
   to one declaration in the selected code. These results can include local
   calls and operators. Check the highlighted expression before following it.
   A method named `publish` is a clue. An address for a broker alone provides
   no publication evidence.
5. For a deployed role, **Open peer** returns to the system map and selects
   the specific address setting that matched the request. For a Kubernetes
   Service, the chosen workload supplies the outgoing settings.
   A request can have a known address
   even when its HTTP method depends on runtime options. In that case
   **Open peer** can work while **Find matching calls** has no operation match.
   If you see **No match for the selected exit**, the results come from
   other calls in the search folders. Check the client line before adding
   a step to your trail.

These lists use captured syntax, names and conventions. Visibility rules,
wrappers, dynamic registration and runtime configuration can change what
actually runs. The preview offers up to eight matching declarations per site
and reports additional matches. Narrow the selection to inspect alternatives
outside that set. If scans reached a limit, try a smaller selection.

## Follow an operation

For local calls, open a starting function directly in Explore. In Docker’s
Voting App, open the root Compose map, select `worker`, then choose
**Explore Main**. Select **UpdateVote** in the Calls list. Its definition
opens beside the caller. **Return to worker** takes you back to the map.

For several starting points, use **Choose entry point** to pick one.
When you return, the primary action reopens that exact location. Use
the arrow beside it to **Change entry point**. A check mark identifies
your choice. It belongs to this service, configuration, source selection
and capture. Choosing an entry point leaves the source link unchanged.
An inline registration can open at its source line in Browse. A name-only
match is a possibility. Inspect the call and definition before drawing
conclusions about runtime behaviour.

To work backwards from a database write, select `worker` and choose
**Map tools → Requests, messages & data**. Find `UpdateVote → ExecuteNonQuery`
at line 146 of `worker/Program.cs` in the example version. Check the
`UPDATE` statement above the call. Choose **Trace callers**, then select
`Main` to see the possible caller. This preserves
the exact site, including a callback within a larger function. To inspect
the path alongside the diagram, use the [component map](#inspect-the-component-map).

1. In **Code structure**, select an [entry point or exit](#locate-entry-points-and-exits)
   and choose **Follow operation**. You can also start on a function in
   **Declarations**. An entry starts **Outgoing**. An exit starts **Incoming**.
   Switch direction to explore the other side.
2. Choose a step to see its source beside the map. **From** identifies
   the preceding step on that branch. Use **Show declaration** to check
   the other end of a call. **Centre step** brings a group outside a busy
   diagram into view. The highlights show possible calls within the selection.
   Step numbers help you follow branches and do not give execution order.
3. At a gap, check the source and choose a possible target if one is
   available. **Previous branch** returns to the earlier choice. A **Cycle**
   leads back to an ancestor. **Rejoins** points to a function already
   reached on another branch. Vizzi expands each function once and stops
   after 128 steps. Narrow the selection if you reach the limit.
4. **Open peer** takes a matched request to its configured address.
   Use **Find matching calls** there to check a possible [next hop](#build-a-trail-across-services).
   To keep reading in the same component map, choose **← Evidence**.

## Return from Explore or Browse

Choose **Open in Explore** on a function to inspect its calls or **Open in
Browse** on a source fragment to read the surrounding file. Keep Architecture
open. In a browser tab opened by **Open declaration**, **Open in Browse**
or **Open in Explore**, select **Architecture** in the header or choose
the return button. A service visit names its origin, such as **Return to
worker**. If you moved on in the original map, choose **Resume** to revisit
the earlier position. A second **Resume** restores the newer position.
If the original tab was closed, the return button offers a fresh map.
The Architecture header link opens a fresh map directly.

In the VS Code workspace, the links open inside the editor panel. Use
the **Architecture** navigation link when available, or open
`/architecture` directly. The panel uses the [same-tab return](#leave-the-map-and-return).

When the workspace has a discovered connection, choose **Find in Architecture** from a function's actions
in Explore or beside the file name in Browse. This checks implementation
selections in open Architecture tabs for the same workspace and capture.
If several roles use the same code, choose the one to open. The other
selections remain available. A suggested build folder alone assigns no role. For an eligible location
without a match, use **Choose a service** to propose a link. Select a role
and review the file or declaration before saving.
An open map from a **Find matching calls** search also offers its temporary folder.
Closing that map leaves the saved implementation unchanged.
If one selection exceeds the map limits, the lookup flags incomplete
coverage and still shows matches from the other selections.

When the workspace changes, the original tab keeps the current step and
its loaded source. Links into the live workspace disappear. Older captures
can expire, preventing further reads. Close the implementation and choose
**Refresh to latest** when ready to start from the new source.

## Follow a Kubernetes address to a workload

1. Choose the folder with the manifests for one environment. Vizzi reads
   matching files directly in that folder, including multi-document YAML.
   Each nested folder is a separate selection. Avoid mixing clusters or
   environments in the same folder. Duplicate resources with the same
   namespace, kind and name prevent the map from loading.
2. Focus a Deployment and choose **Addresses**. For example, a container
   setting of `http://items.sales:8080` points to the Service named `items`
   in namespace `sales`. A short name like `items` uses the workload's
   namespace. A missing namespace is treated as `default`. If a YAML merge
   could supply the namespace, Vizzi skips the resource unless it declares
   its namespace directly.
3. Choose **All connections** and select that Service in the graph to keep the
   configured address visible alongside the matching workloads. Choose
   **Selectors** to narrow the view to label matches. Inspect a connection to
   compare its selector with the labels on a Pod or a workload's Pod template.
   Every selector entry must match in the same namespace. A Service may match
   several workloads. An empty or absent selector creates no links.

Vizzi recognises v1 Services and Pods and apps/v1 Deployments, StatefulSets,
DaemonSets and ReplicaSets. Service names can also use `name.namespace.svc`
or `name.namespace.svc.cluster.local`. A selector match does not establish
that a workload is serving traffic.

### Trace a ConfigMap setting

Select an address. The left source card shows the container setting.
Choose **ConfigMap data** above the card to inspect the originating key.
Vizzi follows `env.valueFrom.configMapKeyRef` and `envFrom.configMapRef`
to v1 ConfigMap `data` in the same namespace and folder. An import can
supply a prefix. Later imports replace earlier entries. Explicit `env`
settings take precedence within each container. A missing or opaque later
import can hide earlier settings. An empty mapping leaves them intact.
Check **Coverage** for unresolved
references. Secret values, templates and live cluster state are never
resolved. Source previews still show captured text.

## Follow an address into code

1. Select **Addresses** and choose a connection. If it has several written
   references, select the environment key you want to follow. A startup
   prerequisite alone supplies no client address. Pin the rule and use
   **Recent** to revisit it. A matching operation is required to start a trail.
2. Expand **Search folders** to check **Client folder** and **Server folder**. Vizzi suggests captured
   folders from Compose build contexts or the directory containing a named
   Dockerfile. When a build omits its context, Dockerfile paths start at
   the base Compose file's directory. For Kubernetes, enter the folders containing the application
   code. A shared build can cover several services. Narrow either
   folder to the relevant code. Use workspace-relative paths such as
   `services/billing`, or `.` to search the workspace.
3. Select **Find matching calls**. Choose a candidate to compare the client call on
   the left with the possible handler or registration on the right. Check
   the scan counts under **Search folders**. Change either folder to
   try another search.
4. Expand **Why this match?** for supporting lines. Use **Setting mention**
   when available to see the source associated with
   the environment key. For gRPC, **RPC contract** shows the operation in its
   `.proto` file. **Client call** returns to the invocation. You can pin any
   fragment, open it in Browse or return to **Back to configuration**.

These are syntax matches. The search can miss indirect configuration, wrappers
and unfamiliar framework conventions. Each of the two folders and the separate
workspace-wide schema scan gets a budget of 128 files and 4 MiB, with at most
256 KiB per file. Recognised generated filenames are skipped before reading.
Files identified by a generated header still consume the read budget. Vizzi shows up to
64 candidate pairs and reports when a result limit is reached.

### Check HTTP routing

Check the complete request path and HTTP method first. A query string does
not select a different handler. Choose **Base path** or **Configured port**
to inspect the deployment entry. **Request port** and **Listener port**
show explicit values written in source. A known port mismatch rules out
that candidate.

For a GET request to `/api/orders/42`, a router mounted at `/api` can
match `/orders/:id`. Inspect **Route prefix** and **Route template** to
check both pieces. A placeholder such as `:id`, `{id}` or `<id>` matches one
nonempty segment. A dynamic segment can leave a gap. Choosing the gap
shows where to check the expression.

**Prefix rewrite** shows a literal rewrite such as
`rewritePrefix('/public', '/internal')`. A proxy can also specify a
literal target and a leading `pathRewrite` rule in `createProxyMiddleware`.
Use **Forwarding address** to check a configured backend. When several
destinations remain possible, inspect each candidate before following it.
If a Kubernetes Service selects several gateway workloads, assign each
workload its own source folder. A rewrite needs forwarding evidence from
the same workload. Check **Search coverage** when a rewrite table has
more than 32 entries.

### Check a gRPC receiver

Compare **Setting mention**, **Client channel**, **Client construction**
and **Client call** when available. Follow the receiver of the invocation,
especially if two stubs offer the same method. **RPC contract** shows the
package, service and method. **Server registration** shows a supported
registration separately from the implementation. Check the uncertainty
notes for a field matched by name, a conditional override, an unresolved
target or missing registration. A static match cannot establish which
instance received the request.

## Find possible callers

1. In **Find matching calls**, choose **Find callers of handler** or **Callers of contract**.
   You can also choose **Find callers** on a handler in a deployed
   implementation's component map. For a broader search, choose
   **Map tools → Find callers** and select a destination.
2. Open **Source folders**. Vizzi starts with a single saved selection
   or a build suggestion for each role, including roles you haven't opened.
   Choose a role, enter a workspace-relative folder and select **Use folder**
   to correct or supply a scope. For Kubernetes, include the caller and the
   receiving workload. Avoid broad folders containing several environments.
3. Select a caller to compare its address, invocation, route or contract
   and possible handler. Use **Open address evidence** on a full map to
   continue in the operation trail. **All handlers** removes the selected
   location constraint.
4. Check **Search coverage** for the folders and limits. Each search examines
   up to 16 configured address pairs including gateway checks and returns
   up to 64 matches. Partial results can omit callers. **Search again** can
   reuse unchanged evidence when no variables file is active.

For a forwarded request, **Find callers of handler** checks the receiving role.
It can find clients that contact the backend directly as well as clients
that reach it through the gateway.

## Follow a message

1. Open **Map tools → Find messages**, or choose **Follow channel** on
   a publication or subscription in a deployed implementation. Check
   **Source folders** for the participating roles.
2. Select the topic **on the intended broker**. Two brokers can have the
   same topic. Inspect a **Publication**, its binding and the configured
   address. **Message contract** opens a uniquely matched protobuf message
   declaration when the payload constructor identifies one.
3. Inspect each **Subscription** and its **Consumer group** when written.
   A subscription is evidence of possible consumption. The source cannot
   tell which member of a group processed a particular message.
4. On a full map, choose **Follow to** for one subscriber. Use **Trace
   publisher** or **Trace subscriber** to inspect the code. Choose **Other
   subscribers** to branch and revisit the original numbered hop.

The search recognises literal topics in supported publish and subscribe
calls when the receiver or an explicit broker argument leads to a configured
setting or host. Wrappers, runtime topic lookups and generated code can
leave gaps. A broker address by itself adds no message path.

## Build a trail across services

1. [Find matching calls](#follow-an-address-into-code) for a configured address.
   Compare the candidate's two source sites. **Trace client** works back
   from the invocation. **Trace handler** follows the possible destination.
   These use your implementation selection when it covers the site and
   otherwise use the search folder for this inspection.
   A single saved function covers only its own operation sites. For a
   Kubernetes Service with several matching workloads, choose the one
   to trace. A single match opens directly with that workload's settings.
2. Choose the candidate and source tab you want to keep. Pin a fragment
   if useful, then select **Start trail**. The trail records your choice.
3. Choose **Next hop** to continue downstream or **Previous hop** to add
   an upstream caller. In Kubernetes, choose the workload and use
   **Selector** to check why it appears. Run **Find matching calls** for the new
   address, select a candidate and choose **Add hop**.
4. Choose **Trace middle service** to inspect the possible path from the
   first handler to the second client call. A gap means Vizzi could not
   connect those sites. Check the search limits and whether the implementation
   includes both. Two configured addresses alone cannot show which code ran.
5. Revisit an earlier numbered hop to restore its folders, candidate, source
   tab and pin. Add another hop from there to keep both branches. **Cancel
   branch** returns to the saved hop without adding the new candidate.

The trail holds up to 24 choices in this Architecture tab. **Clear trail**
removes them. You can return to a trail for the same capture and configuration
without temporary bindings. A new capture or reselecting a variables file
starts a fresh trail.

## Check a split Compose project

Choose the Compose file that declares the roles you want to inspect.
A literal `extends` service name can refer to another definition in that
file. A mapping with `service` and `file` can reference another
[captured YAML file](../reference/languages.md#shared-limits). A referenced
file contributes only the named service and its ancestors.

Select an address. The left source card shows the effective setting.
Use **Extends** to step through the references or **Overridden setting**
to compare a replaced declaration. Vizzi shows the 16 most recent distinct
override locations per setting. Check **Coverage** for older omissions.
An unsupported replacement value hides the inherited address.
Focus a service and select its
declaration to inspect inherited definitions even without a matching
address. A local or overlay setting replaces an inherited one even if
the new value cannot be resolved. **Coverage** lists missing definitions,
paths outside the capture, cycles and limits.

## Resolve Compose addresses and compare configurations

If a service passes through `PAYMENT_ADDR` or uses a placeholder such as
`http://payment:${PORT}`, open **Map tools → Configuration**.

1. To combine two files, choose a second Compose file in **Overlay**. Check the shared service
   names before applying. If the files describe separate deployments, use
   **Open separately** to switch to the other file. Otherwise, applying
   the overlay combines services with the same key. New keys join the map.
   An overlay setting or startup rule takes precedence over a matching
   base entry. If a replacement address can’t be resolved, the original
   address disappears.
2. Optionally choose a **Variables file**. Use a sanitised copy with only the
   settings you need. Vizzi sends the entire selected file to its local process
   when you apply, refresh, request a detail page or search relationships.
   The file stays
   with the active configuration in this tab. The host looks
   up values for that request only. It never loads your shell environment or
   automatically opens a nearby `.env`.
3. Choose **Apply configuration**. The header shows the active overlay.
   **Base**, **Overlay** and **Both files** show where each service is
   declared. Select a shared service, then its file and line, to compare
   both declarations. Inspect a connection to see which file supplied the
   setting, the contributing variables file lines and any defaults. The file links open the Compose source.
4. Use **Map tools → Clear configuration** to compare with the base file alone. Switching
   the base file or reloading the page also clears the temporary file. Each
   configuration has its own open pairs and pin.

A service’s label tells you which files define it. The **Connections**
legend and the badge on each arrow tell you where the displayed relationship
comes from. In Summary, **Mixed** means the group contains connections with
different origins. Expand it to check individual arrows.

| Badge | Line | Meaning |
| --- | --- | --- |
| **Added** | Dashed teal | The overlay supplies this connection. |
| **Both** | Dotted purple | Both files contribute to the connection. Their settings can differ. |
| **Base** | Solid orange | Only the base file supplies the connection. |

In the Voting App, apply `result/docker-compose.test.yml` over
`docker-compose.yml`. Both files define `vote` and `result` and repeat
`vote → redis` and `result → db`. The overlay adds `vote → db` and
`result → redis`. A filter such as **Addresses** narrows each badge to
the displayed reasons.

If both files say `worker` depends on `db`, the arrow is
purple even if the overlay changes the startup condition. Select it to
see the overlay rule and open **Overridden setting** to compare the base
rule. A repeated address setting also counts as shared if it still points
to the same service. If the overlay redirects it to another service, the
new address appears in teal and the old setting no longer adds an arrow.

For example, given a service named `payment`, the following two lines resolve a
bare `PAYMENT_ADDR` entry under another service's `environment` to that service.

```dotenv
PORT=8080
PAYMENT_ADDR=payment:${PORT}
```

Use one `NAME=value` assignment per line with unique names. Unquoted and
double-quoted values can refer to earlier assignments. Single-quoted values
are literal. Supported references include `$NAME` and `${NAME}`. A literal
fallback in `${NAME:-fallback}` applies when the variable is absent or empty.
`${NAME-fallback}` applies only when it is absent.

## When a connection is missing

Open **Coverage** below the graph or beside the empty selection message.
The skipped count includes unresolved references and other omissions.
Ordinary environment variables such as log levels do not count as skipped.
If you expected a value to identify a service, open **How Vizzi builds this
map → Other environment variables** to check the setting name and location.
Check the selected inputs and capture, then expand a reason to see what to
try next. Each reason has a count and up to eight distinct example locations.
Several entries can share a line. **Open in Browse** takes you to a line in
the current capture. Older captures retain the path and line as text. A file
skipped before analysis has a path only.

| What you see | What to check |
| --- | --- |
| Hidden or filtered pairs | Restore the hidden service or choose **All connections** before looking for missing declarations. |
| Missing variable binding | Check the effective Compose entry, including the overlay. Supply the missing value through **Map tools → Configuration** using a sanitised file. |
| Unsupported pass-through name | A bare name such as `SERVICE-URL` cannot be supplied in a variables file. Give it a value in Compose or reference a supported name, for example `SERVICE-URL=${SERVICE_URL}`. |
| Unsupported Compose declaration | Check for YAML merges or aliases. Use literal service names in `depends_on`. |
| Compose `env_file` or unavailable Kubernetes `envFrom` | Inspect the referenced configuration separately. Check that a ConfigMap is captured in the selected folder and namespace. |
| No destination in this selection | Check the declared name and scope, including the Kubernetes namespace. The destination may be outside the selection or missing from the capture. Its location is unknown. |
| Conflicting declarations | Inspect both declarations and select one environment. A duplicate identity prevents the map from loading. A selector matching several workloads is valid and keeps all matches. |
| Input limit reached | Check which file, folder or expansion reached its allowance. Narrow the selection or split large inputs before refreshing. |

Compose counts unavailable expansions as unresolved. A resolved address that
doesn't match a declared service counts as another omission. Kubernetes
counts unresolved environment references, unmatched addresses and selectors
with no matches as unresolved. An empty provider inventory shows the file selection
rules. If the selection was rejected, the reasons cover only what discovery
reached before it stopped.

The Compose map follows direct declarations and named inheritance.
Includes, `env_file`, network aliases and YAML aliases remain unsupported. Nested defaults,
multiline assignments and escaped quotes are unsupported. An unsupported
override can prevent the map from loading. Coverage never displays supplied
variable values. Opening a captured manifest in Browse shows its original
text, which may itself contain sensitive settings.

A startup prerequisite can exist without a network request. An address may
never be used. Neither establishes a call to a particular handler. To inspect
written code references, return to the [dependency matrix](inspect-dependencies.md).

If the file selector is empty, check the [capture rules and exclusions](../reference/languages.md#shared-limits).
Manifests can contain credentials. Exclude sensitive files before capture.
Each input file can contain up to 1 MiB of UTF-8 text. Kubernetes discovery
checks up to 128 files and 4 MiB in a folder. A [paged map](#explore-a-paged-map)
accepts up to 4,096 participants and 32,768 written references. Larger
graphs are rejected with a diagnostic. Check **Coverage** for omitted inputs.
The variables file can contain up to 256 KiB of UTF-8 text. Expansion is bounded
to 4,096 bytes and 64 contributing lines per value and 1 MiB of expanded
bindings in total.
