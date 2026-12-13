# Add an architecture discovery provider

Use this guide when a new source of evidence can identify architectural
participants and relationships. A provider runs inside the Rust engine on a
retained snapshot. The [service map](../how-to/inspect-services.md) already owns
navigation, filtering, source previews, pinning and code search.

## Choose an identity and scope

Decide which inputs can describe one system together. A scope is a selectable set
of inputs from one provider. Restrict the join to a scope whose evidence can be
interpreted together. Grouping everything in a monorepo by service name can
accidentally connect a staging caller to a production destination.

| Provider | Scope | Node key within that scope | Relationship evidence |
| --- | --- | --- | --- |
| [Docker Compose](../../crates/vizzi-core/src/architecture/compose.rs) | One file, optionally with one explicit overlay | Service key | Startup prerequisite or configured address |
| [Kubernetes](../../crates/vizzi-core/src/architecture/kubernetes.rs) | Captured manifests in a single directory | Namespace, resource kind and name | Service selector against Pod labels, or configured address |
| [Backstage](../../crates/vizzi-core/src/architecture/backstage.rs) | Captured catalogue descriptors in one workspace | Lowercase kind, namespace and name | Declared owner, system membership and API provision or consumption |
| [HTTP in source](../../crates/vizzi-core/src/architecture/source.rs) | Supported source files in the workspace | Source folder | Literal HTTP request matched to a route in a sibling folder |
| [Test provider](../../crates/vizzi-core/tests/architecture.rs) | A workspace containing source files | Workspace-relative source path | Synthetic import between two files |

The test provider exercises a non-YAML interface. It is deliberately absent from
the production registry. Its import is a fixture, not inferred network traffic.

## Implement the three provider methods

Implement [`architecture::Provider`](../../crates/vizzi-core/src/architecture.rs)
in a new Rust module. Keep format-specific parsing, resolution and resource
limits there.

1. **`info`** supplies a stable ID, display name, scope label, coverage guidance,
   empty-state message, configuration capability and relationship types.
   Give each type its own filter and short arrow label. Reserve `auto` for
   provider selection and `all` and `both` for display filtering and grouping.
   Leave configuration disabled unless the provider accepts an overlay and
   explicit transient bindings. Use `Relation::with_implementations()` when
   destinations are candidates for the source role's implementation. The
   chooser offers every distinct matching destination, even when the diagram
   hides some of them. Kubernetes selectors qualify. Ordinary addresses and
   startup prerequisites do not.
2. **`scopes`** lists the available selections in default order from snapshot
   metadata. Return an empty list when no inputs qualify. Use stable scope
   IDs independent of display names. A scope may group many documents. No
   manifest is required. If the provider needs a previously uncaptured file
   format, add a narrow [source policy](../prototype/SOURCE_POLICY.md) rule
   and test its exclusions. Discovery does not open paths on disk.
3. **`discover`** reads the selected captured documents, applies the provider's
   interpretation and returns a `Graph`. Set explicit input limits before
   reading or parsing. Propagate capture read failures. Use `Error::Data` when
   the selection cannot be interpreted safely. Count skipped inputs and
   unsupported constructs in `omissions`, including unresolved references
   in both `omissions` and `unresolved`.

Start with `input.graph()` to inherit the requested full or indexed
projection budget. Apply the same budget to provider-local collections.
Create each participant with `Node::new` and `Graph::add_node`. Provide
`context` to distinguish repeated names and `root` for an optional captured
source-folder suggestion. Give a static `root_reason` describing the evidence
for the suggestion. A reader can replace it or associate the same code with
several roles. Keys are opaque. Only compare them within the
chosen provider, scope and configuration. Source evidence also depends on
the snapshot. The service map keeps provider projections separate.
When `context` represents an explicit grouping, implement the optional
`grouping` method with its reader-facing name. Kubernetes uses Namespace.
Leave this unset for labels that do not declare boundaries. The
[paging layer](../../crates/vizzi-core/src/architecture/paging.rs)
groups only the direct occurrences supplied by the provider.

Use `Graph::connect` for each occurrence. The browser groups repeated links
for display and lets readers choose the supporting occurrence. The source
site identifies the declaration of the relationship. Use an explicit target
site when a destination has more specific evidence, such as matching labels.
Otherwise the view opens the target node's declaration. Set `lookup` only when
an observed setting and host can seed [operation matching](../how-to/inspect-services.md#follow-an-address-into-code).
The host can differ from the node key. Never copy variable values into evidence.

Set `suggest_file` for an exact source suggestion. Its node site must be
an eligible implementation file. An optional `evidence` list on a node or
link keeps additional versioned sites with static labels. Shared validation
checks every supporting site. Record the version of each indirectly reached
input in the graph cache dependencies. A changed input can alter the
effective setting even when the selected descriptor has not changed.

When a provider has already paired a request with a handler, supply
`operation` with exact client and server endpoints and both source folders.
The viewer can then trace either side directly. The shared validator checks
the endpoint sites and byte columns against the link. Leave `lookup` absent
when there is no written setting.

Set `transport` independently when a written address can also identify
a broker binding. The channel search checks source expressions against the
binding, then uses the scoped destination ID and literal topic as its key.
It never creates direct calls between publishers and subscribers. The
built-in adapters use `Link::address` for both kinds of lookup and keep port
and base path constraints private to the native projection.

The [relationships search](../../crates/vizzi-core/src/architecture/relationships.rs)
uses the provider's implementation relations to find upstream callers.
A selector can connect a workload to its Service. Startup prerequisites
and ordinary address links cannot supply that association. The per-host
cache holds up to 32 results keyed by configuration inputs, role and
address, source folders, relevant file versions and protobuf schemas.
Searches using supplied bindings bypass the cache.

## Report gaps

Define each [reason](../../crates/vizzi-core/src/architecture/coverage.rs)
with a stable code, a short label and an action. Use static text. Pass
`input.coverage.record(reason, document, Some(line))` for a one-based source
location, or `None` for a whole file. Use `input.coverage.note(reason)` when
there is no captured document, such as a rejected transient configuration.
Keep raw values, expanded addresses and parser excerpts out of every reason.

Count one occurrence per omitted entry, including repeated entries on one
line. Record each Compose `env_file` or unavailable Kubernetes `envFrom`
item at its own source line. Empty lists contribute zero and a scalar `env_file` counts once.
Check that a reference uses supported syntax before reporting a missing
binding or destination.

The shared collector retains up to eight distinct locations per code and
checks them against the selected snapshot. For a successful projection
the sum of reason counts should equal `graph.omissions`. Record a rejected
input before returning `Error::Data` so the reader can investigate it even
when no graph can be published. A missing destination alone provides no
evidence that a peer is external. Preserve all matches for relationships
that allow multiple targets.

## Built-in discovery boundaries

- [Source HTTP discovery](../../crates/vizzi-core/src/service_map/operations/source.rs)
  uses the same request, route, mount, template and listener syntax as the
  configured search. Its workspace search admits 1,024 source files, 256 KiB
  per file and 16 MiB total. It retains at most 512 request sites and 512
  route sites. Each file has room for 512 routing declarations. On overflow
  its routes are skipped because a missing mount or listener can change
  the match. Each registration follows up to 16 nested mounts and visits
  at most 512 mount edges across alternatives. Only complete paths with
  the outer application's listener can match. Coverage records truncated
  searches, unsupported registrations and unresolved mounts.
  For a larger selection the first 256 captured calls per file
  help prioritise likely clients and route registrations. They cannot
  establish a match on their own. Path hints exclude support code. Generated protobuf bindings
  are skipped. The scanner checks for a literal scheme before parsing a
  possible client. If no supported client is found it skips route parsing.
  The parser supplies the evidence, never the text prefilter.
- The source adapter checks sibling roots only. Project manifests and
  conventional service containers such as `apps`, `services`, `packages`,
  `crates` and `cmd` take precedence over nested entry points. Otherwise
  the adapter tries an entry folder or, outside a root application, the
  source directory. A final `src`, `lib` or
  `bin` folder can identify its enclosing project. The receiver folder
  must match the literal short hostname, or its listener must match an
  explicit loopback port. Check the HTTP method, path and known port before
  publishing a pair. Multiple receiving roots leave a gap. A registration
  with several listener ports can compete for a loopback request on any
  of those ports. It cannot establish a link by itself. Keep competing
  route sites within one receiver distinct. Include matched folders only.
- [Implementation targets](../../crates/vizzi-core/src/architecture/programs.rs) reuse
  entry recognition during analysis. The first complete entry takes
  precedence over a recovered body with an intact signature. Only the
  complete case sets the syntax landmark used in Browse. A declared binary
  path must resolve to an eligible source file inside the capture. Inspect
  at most 512 binary manifests, 1 MiB per file and 4 MiB total. Nearby
  manifests are context only.
- The catalogue uses the [field-specific Backstage defaults](https://backstage.io/docs/features/software-catalog/descriptor-format/#kind-component)
  for references. A missing namespace on an entity means `default`.
  An unqualified owner, system or API reference uses the entity's namespace.
  Entity names are case insensitive within a kind and namespace. The
  catalogue accepts `backstage.io/v1alpha1` and `backstage.io/v1beta1`
  descriptors for System, Component, Resource, API, Group and User.
  It shares the manifest reader with Kubernetes. Each selection admits
  128 YAML files, 1 MiB per file and 4 MiB total.
- [Compose inheritance](https://docs.docker.com/compose/how-tos/multiple-compose-files/extends/)
  resolves a named service before applying direct fields and then the
  selected overlay. File paths are literal, relative to the referencing
  file. Limit a chain to 16 ancestors. Read at most 32 additional files
  and 4 MiB combined. Repeated service expansions consume an 8 MiB budget.
  Each effective setting retains up to 16 distinct replaced locations.
  A broken chain contributes no inherited fields. Independent selected
  roles still appear. The text-only Compose helper has no capture to
  resolve external definitions against.
- [Kubernetes ConfigMap settings](https://kubernetes.io/docs/tasks/configure-pod-container/configure-pod-configmap/)
  are resolved per container after collecting the selected folder. Consider
  direct `data` mappings only. Count each imported key against the graph's
  relationship allowance before expanding `envFrom`. A later unknown import
  invalidates preceding imports. Validate [ConfigMap keys](https://github.com/kubernetes/apimachinery/blob/master/pkg/util/validation/validation.go#L373-L388)
  separately from environment names. Explicit entries take precedence. Never
  look up Secret data or serialize address values as supporting evidence.
- A [reader association](../../crates/vizzi/web/service-associations.js)
  records references to system visits and captured source selections.
  A visit identifies provider, scope, overlay and the transient configuration
  token. Associations also require the identity of the selected file.
  Reopening a visit can restore navigation with new input while keeping
  its participants separate. A new snapshot retires those associations. The reader must choose
  again before any newly captured evidence can be associated.

## Register and verify

Register the adapter in `architecture::providers()`. Automatic opening checks
up to four scopes per method in registry order. The first graph with a link
between distinct participants wins. Otherwise keep the initial selection
and its diagnostics. Explicit selections never fall through to other
providers or scopes.

The shared header uses the same automatic check with adaptive limits.
An entry file, an isolated declaration or a self-reference cannot enable
the link. All providers contribute through the same graph predicate.
The host serialises concurrent availability checks and caches a single
capture ID and result. Each page observes the latest workspace status.
A verified active map takes precedence over a pending check. The [local host](../prototype/API.md)
and browser read provider metadata, so a provider using the existing controls
does not need a new route, filter implementation or renderer.

Exercise `architecture::discover` with the new provider in isolation and in a
mixed registry. Check duplicate keys, missing scopes, ambiguous targets, partial
input and version mismatches. Shared validation checks site identity, line bounds,
endpoints and declared relationship types before publication. The graph limits
are 512 nodes and 4,096 written relationships for full responses.
The opt-in compact projection admits up to 4,096 nodes and 32,768
relationships and keeps detailed evidence in separate pages. Reject
an oversized graph as a unit. Preserve per-input read limits and count
any skipped sources separately in coverage.

Add a [browser fixture](../../experiments/browser/service-map.test.mjs) covering
method changes, filter meaning and navigation to both locations. Use more than
one implementation language for address searches. Recheck the existing adapters.

```sh
CARGO_BUILD_JOBS=1 RUST_TEST_THREADS=1 cargo test -p vizzi-core --test architecture
CARGO_BUILD_JOBS=1 RUST_TEST_THREADS=1 cargo test -p vizzi --test service_map
node experiments/browser/service-map.test.mjs
```

See the [validation record](service-map-evidence.md) for the real-repository checks.
