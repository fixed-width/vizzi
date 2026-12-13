# Inspect services in Architecture

Use Architecture to follow relationships between services. For one program,
[Browse](browse-source.md) shows files and entry points,
[Dependencies](inspect-dependencies.md) shows links between files and folders,
and [Explore](follow-captured-calls.md) follows calls between declarations.

## Open a system map

Choose **Architecture** in the workspace header when it appears.
Vizzi shows the link after it finds a reference
between distinct participants in Docker Compose, Kubernetes, a
[Backstage catalogue](#read-a-catalogue) or [HTTP in source](#follow-http-in-source).
It tries up to four selections per method in order. Choose **Systems** to
see the full inventory, or select a **Discovery method** and scope yourself.
Automatic selection keeps each environment separate.

If the link is absent, the automatic check has not found a connection.
If you expect one, open `/architecture` directly on the local host. You
can choose another system, supply a configuration or inspect **Coverage**
for skipped inputs. A single entry point or a list of unconnected roles
does not enable the link. The header updates when saved changes add or
remove the last connection.

1. Start in **Overview**. Small maps open as a **Diagram**. Busy maps open
   a [searchable summary](#read-a-busy-map). The diagram shows each visible
   participant once, including those with no connections. The blue node marks
   the current focus. Hover over an arrow or tab to its label to see both
   ends below the diagram. **Table** lists outgoing links by node. The
   formats use the same capture and evidence. Select a node or use **Find
   service or workload** to focus on its neighbours.
2. Choose **Incoming only** to find references to the focused service or
   **Outgoing only** to follow its own references. With several branches
   open, the direction applies to each expanded service. The counts above
   the graph describe the visible connections of the blue node.
3. Choose **Addresses** for environment settings such as
   `PAYMENT_URL=http://payment:8080` or `BROKER=kafka:9092` that refer to
   services in the selection. **Startup order** shows Compose `depends_on`
   declarations. **Selectors** shows Kubernetes label matches.
   **All** combines occurrences for each directed pair. For example,
   **Mixed × 2** can mean a startup prerequisite and a configured address
   pointing to the same destination. A reference in the opposite direction
   gets a separate arrow. Filtering keeps the diagram's nodes in place.
4. Select an arrow or a link in Overview. Compare the written reference on
   the left with the destination evidence on the right. When several
   entries refer to the same destination, use the dropdown to change the
   occurrence. Select **Pin** to keep one fragment beside the next pair.
   Pinning reuses the displayed source, even after its capture has expired.
   Previews and pins follow [the workspace code layout](../reference/workspace.md).
   Revisit earlier pairs in **Source evidence** or open a location in Browse.
5. After a saved edit, the map stays on its original capture. **Refresh to
   latest** [rechecks open evidence](#refresh-after-edits). Browse links are
   available for the current capture only.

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
3. Focus a participant and choose **Implementation** to review the
   suggested source folder or change the selection.

This search only shows folders participating in a match. It uses sibling
folders, project and entry locations, and conventional layouts such as
`services/<name>`. Folder names are hints. A static match cannot tell
you what was running. Dynamic hostnames, runtime configuration, gateways,
generated bindings and settings supplied only at deployment can leave
gaps. Use a deployment method for those configuration references.

## Discover programs

1. Focus a participant, choose **Implementation** and select **Targets**.
   Use a folder or path filter to narrow the selection.
2. Check the entry location and any manifest evidence. A nearby manifest
   gives context. A **Declared binary path** comes from an explicit Cargo
   `[[bin]]` path or a `package.json` `bin` entry. Each evidence button
   opens the line containing the path value.
3. **Include tests, examples and tools** brings back files hidden by
   path conventions. These hints can be wrong. The **Files** and
   **Declarations** lists always include the full source selection.
4. Choose **Add** or **Use only**, then **Open implementation**. Add
   supporting folders if needed. **Component map** opens only on request.

Targets include [Browse landmarks](../reference/languages.md#execution-entry-point-landmarks).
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

1. Focus a participant. Choose **Associations**, give the logical service a
   name and choose **Start association**. Close the dialog.
2. Switch systems and focus the corresponding role or workload. Choose
   **Associations** and **Add to** the named service. Repeat for another
   deployment. Identical names in other environments stay separate.
3. Choose **Implementation** on a participant to associate a folder, entry
   file or declaration with that role. Reopen **Associations** to see its
   selected source alongside the role.
4. Open a member to revisit its system and focus it. Use **Implementation**
   to return to its source selection. A configuration using temporary variables
   asks for its file again. Each file selection gets a separate number,
   even if the filename is unchanged. Explicitly add the participant again
   to associate the new configuration. Check the provider, scope, supporting declaration
   and **Reader choice** label before treating roles as related.
5. **Unlink** removes one member. **Remove association** removes the whole
   set. Both operations leave the original graphs and their evidence intact.

Associations belong to this tab and capture. Refreshing to a different
capture clears them so a reused name cannot inherit an old mapping.

## Switch between systems

1. Open **Systems** to see deployment selections, catalogues and the
   workspace HTTP search. Filter by discovery method or path. **Unexplored**
   means you haven't opened this scope in this tab. Select its input count
   to list the captured paths without loading a map.
2. Select a scope. Even if its inputs are invalid, **Systems** stays
   available. A service named `orders` in staging has a separate identity
   from one named `orders` in production.
3. Return through **Systems** to resume the earlier selection. A base
   file, its overlays and configurations using temporary variables are
   separate choices. For **Variables required**, supply the appropriate
   file again. The number distinguishes choices made in this tab.
   Review the new folder suggestions and run **Find code** again. Searches
   made with temporary variables are never replayed from saved folders.

## Group services

Choose **Overview → Groups**. Kubernetes participants start in their
namespaces and catalogue entities in their systems.
**Ungrouped** holds participants without a declared or reader
group. Sharing an image or source folder leaves services separate.

Choose **New group**, enter a name, select members and choose **Save group**.
Use **Find members** to narrow the list. Adding a member to another reader
group moves it there. Expand a group to see its members or edit it.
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
summary display up to 64 participants at a time.

1. Use **Find service or workload** to search all names, including those
   beyond the current page. Select a participant to load its declaration
   and neighbours. **Incoming only** shows who refers to it.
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
candidate changed, run **Find code** again. For gRPC, the saved protobuf
declaration must still match along with the client and server. If several
candidates match the saved locations, choose the contract again.

A pin marked **Earlier capture** still shows the original source, even if
the service was removed or its name reused. Compare it with the current
reference before replacing it. Reloading or closing the Architecture tab
discards its groups, positions and pins.

## Read a busy map

Choose **Summary** in Overview or in an open neighbourhood. **Fit** switches
to Summary if fitting the diagram would shrink node names below 12 pixels.
Choose **Diagram** to go back to individual arrows and zoom or scroll manually.
The first populated map uses the same size check, even if the selection
was previously empty or invalid. Later refreshes keep your chosen format.

In a neighbourhood, the focused service stays highlighted at the top of
Summary even when it has no matching connections. Select its name in the
toolbar to bring it back into view.

1. Find a busy service. Each row groups its incoming and outgoing neighbours
   by relationship. For example, **100 incoming Addresses** on a collector
   means 100 distinct participants have settings pointing to it.
2. Select a count and type a name in **Find a neighbour**. The results show
   the direction of each connection. Select the arrow to inspect the written
   reference of that type, or select a service to open its neighbourhood.
   Services with no matching connections remain available below the rows.
3. To set aside a collector, database or other shared service, select the
   eye beside it in **Inventory**. Its connections disappear from all three
   formats. Use the same control to restore it or select **Restore all**.
   Hidden services stay searchable in the inventory.

Use the directed pair total above the map to count connections. Summary
counts can overlap when both endpoints have a row or the same pair has
several kinds of evidence. Hiding both endpoints removes their pair only
once. **Coverage** separates hidden pairs, additional pairs excluded by
the evidence filter, unresolved references and other omissions.

## Explore a branch and return

1. In **Overview**, select a service in any format. The file and
   line above the graph open a declaration preview. Press **Escape** to close
   it. **Open declaration** takes you to the same location in Browse.
   A suggested folder, when available, gives you a starting point for
   [finding code](#follow-an-address-into-code).
2. Select a neighbour marked **+** to reveal its connections in place.
   The plus appears when there is more to show under the current filters.
   The new focus turns blue. Previously expanded services stay highlighted,
   so you can open another branch from the same starting point.
3. Use **Fit** to see all open branches. Select an arrow to inspect the
   reference. Its **Source evidence** tab lets you revisit the branches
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
   remain available in **Source evidence**.

Use **Tab** to move between controls and **Enter** to select a node,
connection or declaration. Returning to Overview puts keyboard focus back
on the node, inventory entry, toolbar button or evidence tab you used to
open the neighbourhood.

## Choose an implementation

Focus a participant in the inventory or diagram, then choose
**Implementation** below the map. For a Kubernetes Service with selector
matches, choose a matching workload. Use **Change role** to inspect another match. On paged maps,
**Implementation** and **Trace handler** check all selector matches, even
when a workload is hidden or the current filter excludes selectors. Use
**Next** and **Previous** to see more than 32 matches.

1. Review any suggested folder. Compose uses the Dockerfile directory or
   build context when it contains captured code. A build may include shared
   files. Remove an unsuitable suggestion with **×**.
2. Select a folder name to look inside it, or choose **Add** to include the
   entire subtree. **All folders** returns to the workspace. Combine up to
   16 choices. **Use only** replaces the current selection with one choice.
3. To narrow the selection, use **Targets**, **Files** or **Declarations**.
   Filter by path or declaration name. Select a result to preview its source.
   [Targets](#discover-programs) are entry files suggested by source or project metadata.
   Vizzi does not build or run the program. For several commands in one
   file, add the specific declarations you want.
4. Choose **Open implementation**. Switch between files, targets and
   declarations within the selection. Overlapping folders count each file
   once. A declaration alone includes only that declaration in the list.
   Adding its whole file or a containing folder includes the other declarations too.
   For declarations on the same line, compare the byte positions. The first
   byte is 1. An ellipsis marks a shortened label. Filtering still searches
   the complete name.
5. Choose **Open in Browse** to read the surrounding code, or **Edit selection**
   to change what you included. Press **Escape** to return to the map.

Files without a language analyzer remain selectable, though declaration
results can be incomplete. For a file with **Unsupported encoding**, use
a UTF-8 copy to enable previews.

Reopening the same role in this tab and capture restores its selection.
Roles can share source. Each provider, scope, overlay and selected variables
file keeps separate choices.
Changing captures or reloading the page clears them. If newer source arrives,
close the dialog and refresh Architecture before opening the new version in Browse.

## Inspect the component map

After [opening an implementation](#choose-an-implementation), choose
**Component map**. Start with **By module** for a package spread across
files. Try **By declaration** to see the functions of a single-file
application and the calls between them.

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
5. Choose **Back to source** to return to your files. If a selection is too
   large, choose **Edit selection** and narrow it to a folder or a few files.

**Call candidate** means exactly one compatible declaration name matched
within the selection. Other code or a different receiver can change the
answer. Clear **Show call candidates** to hide these links while keeping
the other evidence. **Bound call** has source-local binding evidence. Neither establishes
that a call ran. File-level imports appear **By module** and **By
responsibility** when the referring file is in scope. For a Java import
with one matching type, switch between **Import site** and **Target
declaration**. Selecting one declaration from a file
includes its own calls. A missing match can reflect an ambiguous name,
an external target or incomplete analysis.

## Group code by responsibility

Use this when the folders tell you about technical layers but you want to
see how a task spans them. For example, two HTTP handlers can live in one
file, use different business logic and both call a database helper.

1. [Open an implementation](#choose-an-implementation) covering those
   layers. Choose **Component map → Group manually**.
2. Enter a **Group name**, such as Orders. In **Declarations**, select
   the order handler. Choose **Files** and select the file containing
   the order logic. Select a name to preview source and use its checkbox
   to assign it. A file can be selected as a whole only if the original
   selection includes the whole file.
3. Choose **New responsibility**. Enter Payment and select the payment
   handler and its supporting code. Selecting a member already assigned
   elsewhere moves it. An explicit declaration always takes precedence
   over its file. Removing that declaration's assignment reveals the
   file's default again.
4. Add a Repository group, select **Shared code** and add the database
   helper. This marks a single group as shared. Each caller still needs
   its own supporting reference.
5. Choose **Apply view**. Select an arrow to compare the written sites
   and targets. You can [trace an operation](#follow-an-operation) from
   the same declarations and inspect framework registrations separately.
   A path through a group alone does not establish a call.
6. Switch to **By module** or **By declaration**. **Previous source**
   keeps the last preview available across the switch. Return with
   **By responsibility**. To change or remove a group, choose **Edit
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

The tab remembers groups separately for each role, configuration and
implementation selection. After **Refresh to latest**, select the source
again and open **Component map → Review groups**. If you had to select
different roots, choose **Group manually → Review earlier groups** to
check the last plan for the same role. Reopening with a replacement
variables file starts a separate configuration.

Review changed members against their new source. Choose **Confirm** to
keep a matching declaration or file. When an item is missing, renamed
or outside the selection, remove its old entry with **×** and choose
the replacement yourself. A moved declaration in another file never
inherits an assignment by name. Remove groups left empty, then choose
**Apply view**. Closing or reloading the tab discards these choices.

## Locate entry points and exits

Open the [component map](#inspect-the-component-map). **Entry points** and
**Exits** above the diagram cover the selected implementation. Expand a
group and choose its own entry or exit count to inspect just that group.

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
4. Choose **Exits**. Filter for network requests, possible publications,
   data access or possible outgoing calls. Check the highlighted expression.
   A method named `publish` is a clue. An address for a broker alone provides
   no publication evidence. Unresolved calls may turn out to be local.
5. For a deployed role, **Open peer** returns to the system map and selects
   the specific address setting that matched the request. For a Kubernetes
   Service, the chosen workload supplies the outgoing settings.
   A request can have a known address
   even when its HTTP method depends on runtime options. In that case
   **Open peer** can work while **Find code** has no operation match.

These lists use captured syntax, names and conventions. Visibility rules,
wrappers, dynamic registration and runtime configuration can change what
actually runs. The preview offers up to eight matching declarations per site
and reports additional matches. Narrow the selection to inspect alternatives
outside that set. If scans reached a limit, try a smaller selection.

## Follow an operation

1. In **Component map**, select an [entry point or exit](#locate-entry-points-and-exits)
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
   Use **Find code** there to check a possible [next hop](#build-a-trail-across-services).
   To keep reading in the same component map, choose **← Evidence**.

## Return from Explore or Browse

Choose **Open in Explore** on a function to inspect its calls or **Open in
Browse** on a source fragment to read the surrounding file. Keep Architecture
open. In the new browser tab, choose **Return to Architecture** to continue
at the same step, even after following a call in Explore.
In the VS Code workspace, the links open inside the editor panel. Use
the **Architecture** navigation link when available, or open
`/architecture` directly. The original
tab and trail stay available only in the separate browser tab workflow.

When the workspace has a discovered connection, choose **Find in Architecture** from a function's actions
in Explore or beside the file name in Browse. This checks implementation
selections in open Architecture tabs for the same workspace and capture.
If several roles use the same code, choose the one to open. The other
selections remain available. A suggested build folder alone assigns no role.
An open map from a **Find code** search also offers its temporary folder.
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
3. Choose **All** and select that Service in the graph to keep the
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
   prerequisite alone supplies no client address.
2. Check **Client folder** and **Server folder**. Vizzi suggests captured
   folders from Compose build contexts or the directory containing a named
   Dockerfile. When a build omits its context, Dockerfile paths start at
   the base Compose file's directory. For Kubernetes, enter the folders containing the application
   code. A shared build can cover several services. Narrow either
   folder to the relevant code. Use workspace-relative paths such as
   `services/billing`, or `.` to search the workspace.
3. Select **Find code**. Choose a candidate to compare the client call on
   the left with the possible handler or registration on the right. Check
   the scan counts, especially if no pair appears. Change either folder to
   try a different scope.
4. Use **Setting mention** when available to see the source associated with
   the environment key. For gRPC, **RPC contract** shows the operation in its
   `.proto` file. **Client call** returns to the invocation. You can pin any
   fragment, open it in Browse or return to **Map evidence**.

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

1. In **Find code**, choose **Callers of handler** or **Callers of contract**.
   You can also choose **Find callers** on a handler in a deployed
   implementation's component map. For a broader search, choose
   **Relationships → Callers** and select a destination.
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

For a forwarded request, **Callers of handler** checks the receiving role.
It can find clients that contact the backend directly as well as clients
that reach it through the gateway.

## Follow a message

1. Open **Relationships → Messages**, or choose **Follow channel** on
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

1. [Find code](#follow-an-address-into-code) for a configured address.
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
   **Selector** to check why it appears. Run **Find code** for the new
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
`http://payment:${PORT}`, open **Configuration**.

1. Optionally choose a second captured Compose file in **Overlay**. New
   service keys join the map. For an existing service the overlay takes
   precedence for the same environment key or named prerequisite. If the new
   address cannot be resolved, the previous address disappears.
2. Optionally choose a **Variables file**. Use a sanitised copy with only the
   settings you need. Vizzi sends the entire selected file to its local process
   when you apply, refresh, request a detail page or search relationships.
   The file stays
   with the active configuration in this tab. The host looks
   up values for that request only. It never loads your shell environment or
   automatically opens a nearby `.env`.
3. Choose **Apply configuration**, then **Addresses**. Inspect a connection to
   see the contributing Compose files, line numbers in the variables file and
   whether Vizzi used a default. The file links open the Compose source.
4. Use **Clear configuration** to compare with the base file alone. Switching
   the base file or reloading the page also clears the temporary file. Each
   configuration has its own open pairs and pin.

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
Check the selected inputs and capture, then expand a reason to see what to
try next. Each reason has a count and up to eight distinct example locations.
Several entries can share a line. **Open in Browse** takes you to a line in
the current capture. Older captures retain the path and line as text. A file
skipped before analysis has a path only.

| What you see | What to check |
| --- | --- |
| Hidden or filtered pairs | Restore the hidden service or choose **All** before looking for missing declarations. |
| Missing variable binding | Check the effective Compose entry, including the overlay. Supply the missing value through **Configuration** using a sanitised file. |
| Unsupported pass-through name | A bare name such as `SERVICE-URL` cannot be supplied in a variables file. Give it a value in Compose or reference a supported name, for example `SERVICE-URL=${SERVICE_URL}`. |
| Unsupported Compose declaration | Check for YAML merges or aliases. Use literal service names in `depends_on`. |
| Compose `env_file` or unavailable Kubernetes `envFrom` | Inspect the referenced configuration separately. Check that a ConfigMap is captured in the selected folder and namespace. |
| No destination in this selection | Check the declared name and scope, including the Kubernetes namespace. The destination may be outside the selection or missing from the capture. Its location is unknown. |
| Conflicting declarations | Inspect both declarations and select one environment. A duplicate identity prevents the map from loading. A selector matching several workloads is valid and keeps all matches. |
| Setting has no recognised address | Ordinary settings also appear here. Check the format only if you expect a network address. |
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
