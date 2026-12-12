# Run Vizzi on your project

Use this guide after [building Vizzi](install.md). The project can be a plain source
directory. Git is only required for revision review. Rust, Python, Ruby, Go, Java, JavaScript,
and TypeScript are selected by default, including JSX and TSX. Vizzi analyzes saved files.

## Start the local server

From the Vizzi checkout:

```sh
./target/release/vizzi \
  --root /path/to/project \
  --workers 1
```

Replace the project path. If Vizzi is on your `PATH`, you can instead run
`vizzi --workers 1` from the directory you want to inspect. Omitting `--root` uses the
current directory; it does not search upwards for a repository root.

Vizzi selects a platform cache location and separates projects automatically. Add
`--cache /path/to/cache` to override it. The chosen cache must be outside the source
root, including through symlinks. See [cache locations](../reference/storage.md#cache-location).

For a Python project with a virtual environment inside the root, add
`--exclude-source .venv` (or its actual directory). Repeat that option for other generated
or vendored directories you do not want to explore. Vizzi uses its own source policy;
being ignored by Git does not by itself define the reading scope.

Open the printed address, normally `http://127.0.0.1:7474/`, to browse the repository's
files and declarations. Choose **Explore** in the header to
[follow calls](follow-a-call-trail.md) or [manage a reading task](manage-tasks.md).

The server binds to loopback. If the port is occupied, add `--port 7475` and use the new
printed address. Use a stable address and port when returning to saved browser tasks.
Stop the server with Ctrl-C. The [CLI reference](../reference/cli.md) lists all options.

## Choose a view

Use the shared header:

- **Browse** shows the repository map, files and declaration outlines.
- **Explore** keeps functions, branches and result stacks together on a canvas.
- **Architecture** maps [services and workloads](inspect-services.md) from Docker Compose
  and Kubernetes and helps you follow candidate network calls.
- **Dependencies** shows [which captured paths refer to one another](inspect-dependencies.md).
- **Compare** shows changes against a working tree or between two Git commits.
- **Saved locations** holds source anchors, notes and reader-authored connections.

Opening the call workspace or a browsing view starts live indexing. To begin with a
scoped review before live indexing, open the printed address with `/compare` appended.
Once indexing has started, it continues until the server stops.

**Settings → Theme** uses the system setting by default. Choose Light or Dark for an
override shared by the views at this server address. Dismiss transient banners with
their × button; dismissing a message does not cancel its operation.

## Add optional capabilities

- [Configure language servers](configure-language-servers.md) for project-aware definitions and references
  type-aware calls, references and locally available dependency source.
- [Keep saved locations between server runs](investigate-with-vscode.md) with an external
  `--state-file`.
- [Limit C/C++ capture or assign header syntax](browse-source.md#show-cc-source).

Vizzi does not build the inspected project. Analysis support varies by language and
configuration; see [language coverage](../reference/languages.md). If startup or source
selection is unexpected, use [troubleshooting](troubleshoot.md).
