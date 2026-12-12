# Inspect services in Docker Compose and Kubernetes

Open **Architecture** in the workspace header. Under **Discovery method** choose
**Docker Compose** and a **Compose file**, or **Kubernetes** and a
**Manifest folder**. Vizzi opens the first method with eligible inputs,
preferring Compose if both are available. You can explore saved files without
a build, language servers, Docker or cluster access. Changing methods clears
the previous configuration, open pairs and pin.

1. Open **Overview**. **Diagram** shows each service or workload in the
   selection once, including those with no connections. The blue node marks
   the service you were inspecting. Hover over an arrow or tab to its label
   to see both ends below the diagram. Choose **Table** for a list of
   outgoing links by node. Both views use the same capture and evidence.
   Select a node or use **Find service or workload** to focus on its neighbours.
   **Open declaration** takes you to the focused service in Browse.
2. Choose **Incoming only** to find services referencing this one, or
   **Outgoing only** to follow its own references. Use **Fit** to see the
   whole neighbourhood or the overview diagram. Zoom in and scroll for
   crowded services.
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
   latest** loads the new capture. Changing file or refreshing clears open
   pairs and the pin. Browse links are available for the current capture only.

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
3. Focus that Service and choose **Selectors**. Inspect a connection to
   compare its selector with the labels on a Pod or a workload's Pod template.
   Every selector entry must match in the same namespace. A Service may match
   several workloads. An empty or absent selector creates no links.

Vizzi recognises v1 Services and Pods and apps/v1 Deployments, StatefulSets,
DaemonSets and ReplicaSets. It reads literal container environment values.
Service names can also use `name.namespace.svc` or
`name.namespace.svc.cluster.local`. The map does not render templates,
follow ConfigMaps or Secrets, or inspect running Pods. A selector match
does not establish that a workload is serving traffic.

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

HTTP matches use the verb and literal path. Vizzi combines literal path
segments after the base address and skips paths with dynamic segments.
For example, a client that adds
`"/active"` to a configured address in a GET request can match a Python
`@router.get("/active")` route. A literal URL can also match by service hostname.
The search does not verify ports, proxy rewrites, path prefixes or dynamic paths.

For gRPC, Vizzi looks for a protobuf operation, a compatible client name and
invocation, and a matching service and method name on the server side. The
environment key must occur in the client file. A file can contain many clients,
so check the receiver before concluding which service handles a call.

These are syntax matches. The search can miss indirect configuration, wrappers
and unfamiliar framework conventions. Each of the two folders and the separate
workspace-wide schema scan gets a budget of 128 files and 4 MiB, with at most
256 KiB per file. Recognised generated filenames are skipped before reading.
Files identified by a generated header still consume the read budget. Vizzi shows up to
64 candidate pairs and reports when a result limit is reached.

## Resolve Compose addresses and compare configurations

If a service passes through `PAYMENT_ADDR` or uses a placeholder such as
`http://payment:${PORT}`, open **Configuration**.

1. Optionally choose a second captured Compose file in **Overlay**. New
   service keys join the map. For an existing service the overlay takes
   precedence for the same environment key or named prerequisite. If the new
   address cannot be resolved, the previous address disappears.
2. Optionally choose a **Variables file**. Use a sanitised copy with only the
   settings you need. Vizzi sends the entire selected file to its local process
   when you apply or refresh. The selection stays in this tab. The host looks
   up values for that request only. It never loads your shell environment or
   automatically opens a nearby `.env`.
3. Choose **Apply configuration**, then **Addresses**. Inspect a connection to
   see the contributing Compose files, line numbers in the variables file and
   whether Vizzi used a default. The file links open the Compose source.
4. Use **Clear configuration** to compare with the base file alone. Switching
   the base file or reloading the page also clears the selection. Applying a
   configuration resets the open evidence pairs and pin.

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

Open **Coverage** to check unresolved values and other omissions. An empty
selection shows these counts beside the discovery guidance. The Compose map
reads direct declarations. It does not follow includes, `extends`, `env_file`,
network aliases or YAML aliases. Nested defaults, multiline assignments and
escaped quotes are unsupported. An unsupported override can prevent the map
from loading. Unmapped entries include ordinary environment settings unrelated
to networking.

A startup prerequisite can exist without a network request. An address may
never be used. Neither establishes a call to a particular handler. To inspect
written code references, return to the [dependency matrix](inspect-dependencies.md).

If the file selector is empty, check the [capture rules and exclusions](../reference/languages.md#shared-limits).
Manifests can contain credentials. Exclude sensitive files before capture.
Each input file can contain up to 1 MiB of UTF-8 text. Kubernetes discovery
checks up to 128 files and 4 MiB in a folder. A map accepts up to 512 nodes
and 4,096 relationships.
The variables file can contain up to 256 KiB of UTF-8 text. Expansion is bounded
to 4,096 bytes and 64 contributing lines per value and 1 MiB of expanded
bindings in total.
