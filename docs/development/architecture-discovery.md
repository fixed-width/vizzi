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
   explicit transient bindings.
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

Create each participant with `Node::new` and `Graph::add_node`. Provide
`context` to distinguish repeated names and `root` for an optional captured
source-folder suggestion. Keys are opaque. Only compare them within the
chosen provider, scope and configuration. Source evidence also depends on
the snapshot. The service map keeps provider projections separate.

Use `Graph::connect` for each occurrence. The browser groups repeated links
for display and lets readers choose the supporting occurrence. The source
site identifies the declaration of the relationship. Use an explicit target
site when a destination has more specific evidence, such as matching labels.
Otherwise the view opens the target node's declaration. Set `lookup` only when
an observed setting and host can seed [operation matching](../how-to/inspect-services.md#follow-an-address-into-code).
The host can differ from the node key. Never copy variable values into evidence.

## Register and verify

Register the adapter in `architecture::providers()`. Registry order determines
the first provider with a nonempty inventory. The [local host](../prototype/API.md)
and browser read provider metadata, so a provider using the existing controls
does not need a new route, filter implementation or renderer.

Exercise `architecture::discover` with the new provider in isolation and in a
mixed registry. Check duplicate keys, missing scopes, ambiguous targets, partial
input and version mismatches. Shared validation checks site identity, line bounds,
endpoints and declared relationship types before publication. The graph limits
are 512 nodes and 4,096 written relationships.

Add a [browser fixture](../../experiments/browser/service-map.test.mjs) covering
method changes, filter meaning and navigation to both locations. Use more than
one implementation language for address searches. Recheck the existing adapters.

```sh
CARGO_BUILD_JOBS=1 RUST_TEST_THREADS=1 cargo test -p vizzi-core --test architecture
CARGO_BUILD_JOBS=1 RUST_TEST_THREADS=1 cargo test -p vizzi --test service_map
node experiments/browser/service-map.test.mjs
```

See the [validation record](service-map-evidence.md) for the real-repository checks.
