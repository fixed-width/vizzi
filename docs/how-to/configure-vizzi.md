# Save Vizzi launch settings

Use a TOML file to keep launch options for a project without repeating them in your
shell. Copy [the annotated example](../../vizzi.example.toml) to `vizzi.toml` in
your project directory and uncomment the settings you want. For a minimal Python
setup, save the following as `vizzi.toml`.

```toml
workspace.root = "."
limits.workers = 1
server.port = 7474
source.exclude = [".venv", "vendor"]

[language-servers.pyright]
executable = "pyright-langserver"
python-path = "./.venv/bin/python"
```

Run `vizzi` from that directory or a subdirectory in the same Git checkout. When
Vizzi finds the file, choose to trust the project. Future launches apply the entire
file automatically. The example's `workspace.root = "."` makes the file's directory the source
root even when you launch from a subdirectory.

Paths in the file are relative to its directory. Source scopes such as `.venv` are
relative to `workspace.root`; bare executable names use PATH. Omit `storage.cache` to use the usual
platform cache. Explicit `storage.cache` and `storage.state-file` paths must be outside the source root.

Select a settings file for one launch with `--config FILE`.
Override individual settings for one run with their normal command-line options.

```sh
vizzi --config /path/to/vizzi.toml --workers 2 --port 8000
```

CLI source-selection rules append to file rules. Changes to the file take effect on
the next launch.
See the [configuration reference](../reference/configuration.md) for all accepted keys.

## Adjust dependency scanning

Open **Dependencies** to scan eligible source throughout the project. No setup
is required. Vizzi starts with the page you open. It then processes the rest of
the project while you stay in Dependencies. Use **Pause project scan** to
suspend background work and **Resume project scan** to continue. While
paused, you can still scan the page you open.

When the project summary offers **Scan settings**, open it to see how to
include larger code files or check more language-server positions. For example,
if the largest skipped code file needs 601 KiB, update the existing table in
`vizzi.toml` or add it once and relaunch.

```toml
[limits.dependency-matrix]
max-file-kib = 601
```

Check **Coverage details** before raising the limit. A large generated file may
be better left out with `source.exclude`. Parsing larger files can use more
memory. Remove an existing `semantic-positions-per-file` setting to allow all
available positions. To see more external dependencies, increase
`external-columns` independently.

For a slower machine or an expensive provider, set `scan = "page"` in that
same table. Vizzi then limits work to the page you open and applies the
[page scan limits](../reference/configuration.md#dependency-matrix-limits).
Omit `scan` to return to the project default.

## Reuse VS Code's language providers

For a first connection, follow [Use Vizzi with VS Code](../../editors/vscode/INSTALL.md).
The bundled extension opens an editor tab with **Vizzi: Open Workspace** and
reads an optional `vizzi.toml` from the selected project directory.
It supplies the current editor connection on every launch, including after VS Code restarts.
That connection replaces the file's `[language-servers]` settings for the launch.
Rust calls can enter locally installed dependency and standard-library source using the
same editor provider. Files are captured only when reached; no second Rust server starts.

To run the native executable independently, use **Vizzi: Share Language Providers (Advanced)**,
then copy the settings shown in the **Vizzi** Output channel into your TOML file:

```toml
workspace.root = "/path/to/my-project"
limits.workers = 1

[language-servers.vscode]
connection = "/path/from/the/vizzi/output/channel.json"
```

Remove managed-server options such as `pyright` or `rust-analyzer` from that file.
Save changed buffers, launch Vizzi with `--config`, and follow calls or find references.
VS Code supplies those results through its existing providers. It may activate a
language extension on the first query; Vizzi does not launch another language server.
Vizzi still applies any configured C/C++ capture limits and header syntax assignments
when sharing the editor's language providers. See [C/C++ source settings](browse-source.md#show-cc-source).

The connection file stays in VS Code's extension storage outside the project. Keep its
credential private. Stop sharing with **Vizzi: Stop Sharing Language Providers**.
Sharing again restores the connection on Vizzi's next query. Vizzi reports unavailable
semantic analysis while disconnected and retains its labelled name candidates.

Shared analysis supports repository source and local Rust dependency source. Save modified
buffers and refresh Vizzi when its capture differs from disk. For older captured source
or external source in other languages, use [Vizzi-managed servers](configure-language-servers.md).
Remote VS Code workspaces and other editor plugins are not available yet.
