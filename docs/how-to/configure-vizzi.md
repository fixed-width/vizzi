# Save Vizzi launch settings

## Set up a project

Run `vizzi init` in the project directory. In a running workspace, open
**Settings → Project setup**. To inspect a large project before indexing,
start `vizzi` and go straight to `/setup` at the printed address, for example
`http://127.0.0.1:7474/setup`.

`vizzi init` uses your existing trust decision. It never asks you to
grant or decline trust. To inspect an untrusted project's settings after
reviewing the file, select it for this run with `vizzi init --config vizzi.toml`.

1. Check the root, loaded or skipped configuration and file counts. Expand
   **Largest top-level folders** to see where the source bytes are.
   Counts come from file names and sizes. A file may still be unreadable or
   unsupported when Vizzi opens it.
2. Select any folders to leave out. A directory called `build` or `vendor`
   can contain code you maintain, so check the paths. In the terminal,
   enter several folder numbers separated by spaces or press Enter to skip.
3. Check **Project resources** after choosing exclusions. If memory is tight
   and the cache disk has room, select **Use disk-backed source**. Review the
   maximum temporary storage cost. Changing exclusions clears this choice
   so you can check the new size. See [resource estimates](../reference/configuration.md#resource-estimates).
4. Choose any [language servers](configure-language-servers.md) you want
   Vizzi to use. Setup looks for launchers without running or installing
   them. If you use VS Code provider sharing, keep managing those tools in
   the editor.
5. Check the remaining file count, proposed TOML additions and destination.
   Confirm in the terminal or choose **Save configuration**. Vizzi keeps
   existing settings and comments. Command-line overrides apply to the
   check and stay out of the saved file.
6. Relaunch Vizzi with the saved file. Saving does not grant trust. If a
   project still has gaps, [adjust dependency scanning](#adjust-dependency-scanning).

For example, in a Python project with a `.venv` folder and
`pyright-langserver` on PATH, preview both choices and then save them.

```sh
vizzi init --exclude .venv --enable pyright --json
vizzi init --exclude .venv --enable pyright --write
vizzi --config vizzi.toml
```

Excluding the environment keeps its source out of the inventory. To tell
Pyright which environment to use, set `python-path` as shown below.
Run setup again when the project changes to find new suggestions.

For a terminal preview with temporary disk backing, run
`vizzi init --use-source-spool --json`. Include the same `--exclude`
options you intend to save. Replace `--json` with `--write` to save.
If an explicit spool size is already set, edit it in the launch file
or change the corresponding launch flag.
If files changed during setup, rescan before saving. Use `--exclude` for
suggested folders you want to exclude on future launches. Temporary
`--exclude-source` rules only apply to this run.

## Edit the launch file by hand

Copy [the annotated example](../../vizzi.example.toml) to `vizzi.toml` in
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

1. Open **Scan settings** next to **Order**. Choose **Whole project** or
   **Current page**. The latter can reduce background work on a busy machine.
2. Adjust **Maximum file size (KiB)** or use the suggested value. Review the
   affected paths and sizes before applying it. Large generated files can use
   more memory. Existing source exclusions still apply.
3. Leave **Positions per file** blank for the selected scope's default. Set
   it to zero for source evidence alone. Increase **External columns** if
   verified external destinations do not fit.
4. Select **Apply for this session** to rescan without restarting Vizzi.
   Compare the coverage counts on the same capture. Choose **Revert** to
   return to the previous values. These actions leave the file unchanged.
5. To keep the settings, check the path shown below the controls and
   select **Save**. This also applies your choices in this tab. If the file
   is part of the capture, choose **Refresh to latest** when offered.

The file preview covers the size threshold. Parsing errors or missing
providers can still limit analysis. Use **Coverage details** to investigate.
For an external edit or a file skipped at launch, check the file and
[configuration selection](../reference/configuration.md#config-trust)
before relaunching. See [matrix limits](../reference/configuration.md#dependency-matrix-limits)
for the equivalent TOML settings.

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
