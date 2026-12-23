# Project design and scope

The project supports learning unfamiliar codebases and assisting code reviews through
coordinated views of the same source material. These notes capture the current design
direction and scope; they are not an implementation status report or a delivery plan.
Contributor standards belong in [AGENTS.md](AGENTS.md).

## Product role

Browse opens at the launch URL. The shared header links to Browse, Explore,
Dependencies, Compare and Saved locations. Architecture appears between
Explore and Dependencies when discovery connects distinct participants.
See the [header contract](docs/visual/HEADER_PRODUCT.md).

Vizzi is a visual workspace beside an editor for understanding unfamiliar source and
reviewing changes across files and revisions. The maintainer's closest reference is
Code Bubbles: readable source fragments and other views form a task working set that
stays visible while the reader follows relationships. Walking a call chain should open
the next fragment beside its caller and retain earlier steps and branches in a stable
spatial arrangement. The [visual working-set rationale](docs/explanation/visual-working-sets.md)
records the literature and the intended interaction; [CONTEXT.md](CONTEXT.md) defines terms.

Multiple coordinated views are central: source fragments, focused relationships/overviews,
notes and revision/diff views share source identities and context. Layout/grouping,
collapse/expand and return to earlier reading positions support understanding; large
repositories must remain manageable through a focused task working set. Editing,
refactoring and debugging are outside Vizzi’s scope. Editor plugins remain an integration
path for source navigation and live context.

Search, directory browsing and declaration lookup help introduce a view into that working
set. They are supporting entry points rather than the organising product workflow. The
recent question-ranking and structural-list experiments exposed IDE duplication and do
not qualify the desired visual interaction. Keep their evidence and reusable interfaces;
remove question-search entry points and question-authoring controls from the browser.
Retain legacy saved metadata. Preserve retired question-experiment records and source
history outside the active workspace. Develop additional views
around tasks that benefit from the spatial call trail. Caller/reference stacks, named task
groups and a task shelf support this workflow. See [working sets](docs/visual/WORKING_SETS_PRODUCT.md).

Optional model assistance may help choose or organise source views later. It is not a
prerequisite for the spatial workspace and is not the active experiment. Source identity,
analysis coverage, candidate relationships and reader-authored associations retain their
meaning in every view; placement or an arrow must not manufacture semantic certainty.


## Architecture

Keep source access, language analysis, indexing, investigations, views, and host
integration behind small interfaces. Keep platform facilities outside portable logic.

Visual-workspace state is independent of source/relationship facts. Persist the reader's
views, layout, groups and reading/camera state separately from analysis identities. A
fragment view references a particular source observation/version/range; it is not limited
to the short excerpt stored by the existing investigation model. This seam also permits
several representations of the same source and per-view revision context for reviews.
Working-tree views follow saved changes through explicit declaration tracking and coherent
source/relationship refreshes. Individual views can pin a captured version, choose a local
Git commit or step through function history independently. See [function history](docs/visual/HISTORY_PRODUCT.md).
An explicit [history correspondence](docs/visual/HISTORY_LINEAGE_PRODUCT.md) can continue
the timeline across an adjacent rename or move with exact declaration evidence.
Adjacent function versions can be compared as independently pinned source views with
native declaration-range differences; see [function comparison](docs/visual/FUNCTION_COMPARISON_PRODUCT.md).
Calls from either capture can follow same-file declarations, retaining source-local and
name-candidate evidence. A committed capture can also follow a named call into another
file selected at the same revision. See [captured calls](docs/visual/CAPTURED_CALLS_PRODUCT.md)
and [cross-file calls](docs/visual/CROSS_FILE_CALLS_PRODUCT.md).
Ambiguous or
missing declarations retain earlier context rather than adopting a guessed target; see
the [live view contract](docs/visual/LIVE_PRODUCT.md).

Source snapshots and their comparison are independent of source-control history.
Target Git initially without requiring Git-specific identifiers or operations in the
shared model. Preserve an integration path for other source-control systems.

Support mixed-language workspaces and differing analysis capabilities. Preserve
source locations, provenance, configuration, and analysis coverage. Semantic navigation
uses configured language servers. rust-analyzer, Pyright, Ruby LSP, gopls, clangd, JDT LS,
csharp-ls and the native TypeScript server share captured-source result checks and an editor-neutral
definition/reference interface. Name matching remains an explicit fallback. See [language servers](docs/visual/LANGUAGE_SERVERS_TECH.md). Language-specific
findings should retain their meaning when presented through shared views.
Project setup in the terminal and browser shares the native source policy
and walks file metadata before indexing. It offers exclusions, temporary
source storage and known language server launchers for explicit selection,
preview and save. Default indexing concurrency follows the CPU allowance
up to four workers. Resource estimates leave scan scope unchanged.
Native launch settings can come from a trusted project TOML file or an explicitly
selected TOML file. Either selection applies the whole configuration. Semantic
analysis can use Vizzi-managed captured-source servers or editor-owned providers through a local
connection. The first VS Code plugin supplies shared definitions/references; further
editor plugins can extend the same editor-neutral provider seam. Shared editor analysis
requires matching saved source and does not claim a frozen editor environment. See
[configuration and editor sharing](docs/configuration/TECH.md).
Plugin-launched return navigation binds the native editor-neutral `Editor` seam to the
exact originating window. Source verification stays native; each editor adapter checks
its target buffers and presents the verified line. This association is independent of
semantic provider sharing and tab lifetime; see [originating-editor navigation](docs/configuration/ORIGIN_EDITOR.md).
Each editor window has one source-workspace lifetime owner. Semantic sharing, the
native process and visual presentation retain separate lifetimes behind that module's
small interface; other editor hosts follow the same [ownership contract](docs/configuration/WORKSPACE_LIFETIME.md).
Visual-workspace delivery prepares captured destinations before the editor's final
saved-source check, then confirms a bounded UI application. Its shared module owns
routing and cancellation while mode adapters preserve working-set and history semantics;
see [confirmed delivery](docs/configuration/DELIVERY.md).
Local dependency source uses independent, bounded captures admitted by language providers.
Discovery stays language-specific; repository snapshots and watchers retain their scope.
See [dependency source](docs/visual/DEPENDENCIES_TECH.md).
The [dependency matrix](docs/visual/DEPENDENCY_MATRIX_TECH.md) groups captured paths at
directory boundaries and projects typed written references. Opening Dependencies
prioritizes the visible page and starts a [project scan](docs/visual/DEPENDENCY_MATRIX_PRODUCT.md#project-scan)
over the selected capture by default. Batch size, inspection storage and
presentation limits are separate from the scope of analysis.
[Interactive scan settings](docs/visual/DEPENDENCY_MATRIX_PRODUCT.md#try-scan-settings)
belong to a single tab. The launch host owns explicit configuration saves.
Matrix analysis reads verified captures in memory or session backing storage. Language rules define which
relationships the snapshot supports. Counts and cycles remain tied to that coverage.
The [Architecture view](docs/how-to/inspect-services.md) presents a service map using
[architecture discovery providers](docs/development/architecture-discovery.md).
Each provider defines its own selectable scopes and relationship semantics.
One provider, scope and immutable source capture determine a graph. Each node
and written relationship carries its own source location. An identity is local
to its provider and selection. Names alone cannot join projects or environments.
The shared layer checks evidence and endpoints before publication. The browser
uses the same inventory, filters, graph and working set for every provider.

Docker Compose projects a file and optional overlay. Explicit, request-local
variable bindings stay outside repository capture and persistence. Kubernetes
projects manifests together within a selected folder, distinguishing Services,
workloads, namespace, selectors and configured addresses. Explicit inheritance and ConfigMap references
retain their supporting declarations in the same capture. Neither provider
establishes observed traffic. The [research rationale](docs/explanation/service-maps.md)
explores how to extend this model across service boundaries.

Architecture opens on relationships between distinct participants. A
[Backstage catalogue](docs/how-to/inspect-services.md#read-a-catalogue)
supplies declared membership and API use. [Source discovery](docs/how-to/inspect-services.md#follow-http-in-source)
can connect a literal HTTP request to a compatible route in a sibling
service folder. These are distinct forms of evidence. An entry point,
a directory or an import alone cannot establish a service.

The overview starts with no service selected. Service selection offers a
direct route to a verified starting function in Explore or to the selected
files in Browse. Show the active source path as soon as it is available.
Reserve the saved indicator for explicit service links. Connection
selection exposes the supporting declarations and any available code
search. Earlier connections remain accessible separately when the current
filter or neighbourhood excludes them. The map switcher owns discovery and
scope choices. Choosing a discovery method narrows the source list and
keeps the current map intact. Configuration and deployment searches live
in Map tools. A Compose overlay combines service keys only on explicit
application. Keep both declaration sites when names coincide. Service labels
identify the files declaring the service. Show connection origins separately
on the arrows using words, colour and line style. A repeated dependency
counts once and shows both origins. The details show which rule applies.

Direction counts cover distinct arrows at the selected participant.
Choosing Both directions restores the expanded branches. Select a neighbour
independently of expanding or collapsing it. Preserve other branches and
the camera. Use the common map gestures and fit controls. Keep one recent
entry per directed pair across filters.
Tab-local positions survive navigation between views. Restore architecture
coordinates against the current host and recheck source evidence. Temporary
variable files and source excerpts stay outside the position record.

The header and source actions use the same connection check as the
automatic map. Each capture is evaluated outside the publication lock.
Direct links still open the system selector and coverage guidance.
For standalone applications use Browse, Dependencies and Explore.
[Entry files](docs/how-to/inspect-services.md#discover-programs) are
implementation choices on discovered participants.

[Associations](docs/how-to/inspect-services.md#associate-participants-across-systems)
are reader decisions scoped to one tab and capture. Members retain their
provider, scope, configuration and local identity. Navigation between members
does not merge their graphs or assign ownership of shared source.

An [implementation selection](docs/how-to/inspect-services.md#choose-an-implementation)
starts from a role in the selected system. Execution landmarks,
file versions and declaration identities come from the same capture as Browse.
Provider hints and reader choices remain separate. Several roles can share
code, and a role with multiple candidate implementations keeps every choice
available. Scope links by workspace, provider, configuration and role.
Remember the reader's chosen entry point within that source selection,
including its exact location and a way to choose another starting point.
Browsing and temporary previews leave the assignment unchanged. Saving marks
the role on the map. Store the chosen roots and declaring file in browser
local storage and verify each role independently on the current capture.
Folder links follow edits. Exact files and declarations require their saved
versions. Choices tied to a temporary variables file stay in memory.

Architecture owns the picker and lets readers assign multiple services
in one pass, saving each separately. Offer to save or discard pending
changes before closing or switching roles. Browse owns repository navigation
and can continue an exact draft. Explore owns local calls. Keep each
departure addressable when a reader moves on in the original map. A
changed task in another tab must remain recoverable. Retain the scoped
operation tools for exact exits, inline callbacks and service boundaries.
See the [transition plan](docs/plans/architecture-and-source-navigation.md).

**Manage source** opens the picker directly. **Save & close** returns
to the map. Use previews to confirm an assignment, **Browse source** to
read the selected files and **Explore** to follow functions.

**Map tools** offers two ways to examine a service. The [Code structure diagram](docs/how-to/inspect-services.md#inspect-the-component-map)
projects that selection by language module, with a file fallback, or by
declaration. It reuses module identities, written source references and call
facts. Each relationship retains its source occurrences. Candidate matches
stay distinct from source-local call bindings. A selected component shows
its relationships. A selected arrow links to precise sites in Browse and
function targets in Explore. Keep file lists and call traversal in those
views. This projection is independent of the file and directory axes
in Dependencies.

A [responsibility view](docs/how-to/inspect-services.md#group-code-by-responsibility)
is a reader projection over the same resolved component facts. Group membership
can change the endpoints displayed for a site but cannot supply a call target
or an operation step. Files provide defaults, and individual declarations can
override them. Shared code has its own group. The tab isolates plans by role,
configuration and source selection. Earlier assignments require revalidation
against the selected capture before reuse. Automatic grouping remains a
[separate experiment](docs/development/service-internals-evidence.md#responsibility-grouping).

[Entry points and exits](docs/how-to/inspect-services.md#locate-entry-points-and-exits)
stay attached to the selected implementation and its source evidence. A
registration, a declaration and a possible target have distinct roles.
**Requests, messages & data** initially shows network requests, message
publications and data access with the containing declaration where known.
The same tool shows handler, subscription and callback registrations.
Offer a trace from an exact site to possible callers or from a registration
to reachable interactions. Leave general call navigation in Explore.
Network sites can refer back to the selected deployment's address evidence.
Neither a role assignment nor a configured address proves execution.

An address can seed a [search for operations](docs/how-to/inspect-services.md#follow-an-address-into-code).
The reader controls the client and server folders. Build paths suggest where
to look, without assigning ownership. On demand, the native host binds both
scopes and protobuf contracts to one retained capture. Shared syntax rules
produce candidate pairs with file, version, line and byte column. These stay
separate from observed traffic and from provider-verified symbol definitions.

The [relationships search](docs/how-to/inspect-services.md#find-possible-callers)
uses the selected deployment to bound upstream searches. HTTP candidates
keep evidence for routing constraints. RPC candidates keep the receiver,
contract and registration evidence separately. An upstream gateway must
have a matching written rewrite before it can connect a caller to a backend.
Cached results depend on the selected inputs, relevant source folders and
schema versions. Searches with temporary bindings bypass the cache.

A [message channel](docs/how-to/inspect-services.md#follow-a-message)
is local to a broker role and a topic. Publications and subscriptions each
need a written site linked to that transport. A subscriber can be a startup
prerequisite of its producer. The two relationships stay independent.

An [operation](docs/how-to/inspect-services.md#follow-an-operation)
follows calls between individual declarations in the selection. Grouping
controls presentation only. A [trail](docs/how-to/inspect-services.md#build-a-trail-across-services)
keeps the reader's choices and the configuration evidence for each hop.
Joining two hops requires a possible path from the middle handler to the
selected client site in the same capture. A live Architecture tab owns
the trail and answers source location lookups from Browse and Explore.
Opening a matching location focuses its service on the map.

The [systems inventory](docs/how-to/inspect-services.md#switch-between-systems)
uses provider metadata before reading another scope. A group partitions
the visible participants for counting. Save reader groups by workspace,
provider, scope and overlay in browser storage. Keep temporary configurations
in memory. Show group labels on the diagram. Only provider evidence connects
individual participants. Large scopes use a bounded inventory with
on-demand pair and occurrence pages. Each request repeats the capture and
configuration, with temporary bindings confined to the active selection.
Reopening a map checks its source locations again. A pin keeps its original
verified window even when a name is reused.

Native module/package identity uses captured project configuration and language declarations.
Its labels, accents and optional contours are independent of reader-authored groups and
call relationships; unknown membership stays neutral. See [module identity](docs/visual/MODULES_TECH.md).

Source selection policy and language analysis have distinct responsibilities. Preserve
raw syntax for build-free exploration and keep configured compilation results tied to
their actual environments. The [C/C++ policy](docs/prototype/C_FAMILY_POLICY.md) defines
this extension; its [rationale](docs/explanation/c-family-analysis.md) records the evidence.

Initial delivery uses a local Rust engine and browser interface, with offline
operation. Use editor-neutral source-location interfaces. The first companion slice brings a minimal
VS Code handoff forward; richer plugin integration remains a later capability.

Rust with wgpu is the leading rendering candidate. Representative performance
experiments should establish the rendering backend before it is treated as settled.

## Initial scope

Begin with read-only static exploration, disk changes, and comparisons of local
changes or revisions. Basic exploration should work without a successful project build.
Within the product, invoking repository-dependent build tooling requires an explicit
user action; this is a product behavior requirement, not an approval rule for building
or testing this project's own implementation.

Use lpc-rs, the Linux kernel, and PyTorch as reference repositories with staged analysis
depth. Use lpc-rs for Rust analysis and complete learning and review workflows. Use the
kernel for scale and configuration testing, and PyTorch for mixed-language testing.

C/C++ source discovery is enabled by default.

## Incremental indexing

Reuse unchanged inputs, track analysis dependencies, recover from missed filesystem
events, cancel superseded work, and publish consistent results. File metadata alone
is not proof of unchanged contents. Analysis validity depends on source contents,
configuration, dependencies, and analyzer version.

Prioritize correctness checks for invalidation, cache reuse, source identity, revision
comparison, cancellation, and consistent publication. Compare incremental results
with clean rebuilds, alongside independently specified expected results.

## Performance validation

The baseline is a developer laptop with an integrated GPU and 16 GB RAM. Measure
initial indexing, warm opening, change detection, reindexing, memory, and interaction
separately. Rendering experiments should include representative labels, relationships,
updates, and multiple views.

Use small deterministic fixtures for focused correctness checks and reference
repositories for broader integration and performance measurements.

## Open implementation choices

The rendering backend, storage engine, supported compiler version, and concrete host
protocol remain to be selected. Record their rationale here as the design develops;
keep task sequencing and completion evidence in a separate implementation plan when
one is needed.

The first end-to-end slice is specified in [the workspace behaviour contract](docs/prototype/PRODUCT.md)
and [the technical contract](docs/prototype/TECH.md).

The [product milestone plan](docs/plans/product-milestones.md) sets the next delivery
order. Its [research rationale](docs/explanation/task-driven-views.md) connects proposed
views to concrete learning/review tasks and distinguishes hypotheses from evidence.
