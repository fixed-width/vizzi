//! Managed C# project discovery and captured definition/reference integration.

use std::{fs, path::Path, sync::Arc};
use vizzi::{
    cache::Cache,
    definitions::{self, Provider},
    engine::Engine,
    language_servers::{Configuration, Servers},
    source::Directory,
};
use vizzi_core::{
    model::Snapshot,
    structure::{CallLookup, Structure},
};

const CALLER: &str = "\u{feff}class Runner { /* 😀 */ static int Run() => Service.Value(); }\n";
const CALLER_PATH: &str = "Caller.cs";

fn capture(root: &Path, cache: &Path) -> Arc<Snapshot> {
    Engine::new(Directory::open(root).unwrap(), Cache::new(cache.into()), 1)
        .unwrap()
        .refresh(None, &|| false)
        .unwrap()
        .unwrap()
        .snapshot
}

fn call(snapshot: &Snapshot) -> CallLookup {
    call_at(snapshot, CALLER_PATH)
}

fn call_at(snapshot: &Snapshot, path: &str) -> CallLookup {
    let index = Structure::new(snapshot);
    let runner = &index.functions(path, "Run", 0).unwrap().items[0].symbol;
    let outgoing = index.outgoing(&runner.id, path, 0).unwrap();
    index.call(&outgoing.items[0].id).unwrap()
}

#[test]
fn managed_csharp_requires_a_captured_solution_when_the_selection_is_ambiguous() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    fs::write(root.path().join(CALLER_PATH), CALLER).unwrap();
    let raw_cache = cache.path().join("raw");
    let no_project = capture(root.path(), &raw_cache);
    fs::write(root.path().join("First.sln"), "").unwrap();
    fs::write(root.path().join("Second.slnx"), "<Solution />").unwrap();
    let captured = capture(root.path(), &raw_cache);
    for (snapshot, selection, expected) in [
        (&no_project, None, "No captured C# project or solution"),
        (&captured, None, "Multiple captured"),
        (&captured, Some("Missing.sln"), "outside the capture"),
    ] {
        let servers = Servers::new(
            root.path().into(),
            cache.path().join("semantic"),
            Configuration {
                csharp_ls: Some(root.path().join("must-not-start")),
                csharp_solution: selection.map(str::to_owned),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            servers
                .resolve(snapshot.clone(), &call(snapshot))
                .unwrap_err()
                .contains(expected)
        );
    }
    assert!(!cache.path().join("semantic").exists());
}

#[test]
fn managed_csharp_declines_imports_it_cannot_map_to_the_capture() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let servers = Servers::new(
        root.path().into(),
        cache.path().join("semantic"),
        Configuration {
            csharp_ls: Some(root.path().join("must-not-start")),
            ..Default::default()
        },
    )
    .unwrap();
    fs::write(root.path().join(CALLER_PATH), CALLER).unwrap();
    fs::create_dir(root.path().join("absolute")).unwrap();
    fs::write(root.path().join("absolute/BuildFlags.props"), "<Project />").unwrap();
    for (import, expected) in [
        ("optional.props", "outside the capture"),
        ("$(FlagsPath)", "cannot be resolved from captured inputs"),
        ("../outside.targets", "outside the capture"),
        ("/absolute/BuildFlags.props", "outside the capture"),
        ("*.props", "cannot be resolved from captured inputs"),
    ] {
        fs::write(
            root.path().join("App.csproj"),
            format!(
                r#"<Project><Import Project="{import}" Condition="Exists('{import}')" /></Project>"#
            ),
        )
        .unwrap();
        let snapshot = capture(root.path(), &cache.path().join("raw"));
        let result = servers
            .resolve(snapshot.clone(), &call(&snapshot))
            .unwrap_err();
        assert!(result.contains(expected), "{result}");
    }
    let large = format!(
        "<Project><PropertyGroup>{}</PropertyGroup></Project>",
        "<Flags />".repeat(131_072)
    );
    fs::write(root.path().join("App.csproj"), large).unwrap();
    let snapshot = capture(root.path(), &cache.path().join("raw"));
    let result = servers
        .resolve(snapshot.clone(), &call(&snapshot))
        .unwrap_err();
    assert!(result.contains("nodes limit reached"), "{result}");
}

#[cfg(unix)]
#[test]
fn managed_csharp_waits_for_project_load_and_checks_captured_source_and_utf16() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let launcher_path = cache.path().join("csharp-ls");
    fs::write(
        &launcher_path,
        r#"#!/usr/bin/env python3
from pathlib import Path
import json, os, sys, time

root = Path.cwd()
solution = next((p for p in ["App.slnx", "samples/Other.slnx"] if (root / p).exists()), None)
if solution:
    assert sys.argv[1:] == ["--solution", solution]
    assert (root / solution).read_text() == "<Solution />"
else:
    assert sys.argv[1:] == []
    assert (root / "App.csproj").read_text() == "<Project />"
assert "BuildFlags.props" in (root / "Directory.Build.props").read_text()
assert "Common.targets" in (root / "build/BuildFlags.props").read_text()
assert (root / "Common.targets").read_text() == "<Project />"
assert (root / "Service.cs").read_text().startswith("\ufeff")
assert not (root / "obj").exists()

def receive():
    size = int(sys.stdin.buffer.readline().split(b":")[1])
    assert sys.stdin.buffer.readline() == b"\r\n"
    return json.loads(sys.stdin.buffer.read(size))

def send(**value):
    body = json.dumps({"jsonrpc":"2.0",**value}).encode()
    sys.stdout.buffer.write(b"Content-Length: " + str(len(body)).encode() + b"\r\n\r\n" + body)
    sys.stdout.buffer.flush()

def progress(token, **value):
    send(method="$/progress", params={"token":token,"value":value})

message = receive()
assert message["method"] == "initialize"
assert message["params"]["rootUri"] == root.as_uri()
assert message["params"]["capabilities"]["window"]["workDoneProgress"]
send(id=message["id"], result={"capabilities":{"definitionProvider":True,"referencesProvider":True}})
assert receive()["method"] == "initialized"
progress("project", kind="begin", title="Loading App.slnx")
progress("unrelated", kind="end", message="Loaded another task")
send(id="settings", method="workspace/configuration", params={"items":[{"section":"csharp"}]})
first_query = None
configured = False
while not (first_query and configured):
    message = receive()
    if message.get("id") == "settings":
        assert message["result"][0]["useMetadataUris"] is False
        configured = True
    else:
        assert message["method"] == "textDocument/definition"
        first_query = message
if solution == "App.slnx":
    time.sleep(float(os.getenv("VIZZI_TEST_CSHARP_LOAD_DELAY", "0")))
progress("project", kind="end", message="Loaded App.slnx")

def position(path, word):
    line = path.read_text(encoding="utf-8-sig").splitlines()[0]
    return {"line":0,"character":len(line.split(word)[0].encode("utf-16-le")) // 2}

caller, service = root / "Caller.cs", root / "Service.cs"
definitions = 0
while True:
    message = first_query or receive()
    first_query = None
    method = message["method"]
    if method == "textDocument/definition":
        assert message["params"]["position"] == position(caller, "Value")
        at = position(service, "Value")
        definitions += 1
        if definitions == 2:
            service.write_text("class Changed {}")
        send(id=message["id"], result=[{"uri":service.as_uri(),"range":{"start":at}}])
    elif method == "textDocument/references":
        assert message["params"]["position"] == position(service, "Value")
        send(id=message["id"], result=[{"uri":caller.as_uri(),"range":{"start":position(caller, "Value")}}])
    else:
        assert method == "shutdown"
        send(id=message["id"], result=None)
        break
"#,
    )
    .unwrap();
    fs::set_permissions(&launcher_path, fs::Permissions::from_mode(0o700)).unwrap();
    fs::create_dir(root.path().join("build")).unwrap();
    let props = r#"<Project><Import Project="$(MSBuildThisFileDirectory)build/BuildFlags.props" /></Project>"#;
    for (path, text) in [
        (CALLER_PATH, CALLER),
        (
            "Service.cs",
            "\u{feff}class Service { static int Value() => 42; }",
        ),
        ("App.slnx", "<Solution />"),
        ("Directory.Build.props", props),
        (
            "build/BuildFlags.props",
            r#"<Project><Import Project="../Common.targets" /></Project>"#,
        ),
        ("Common.targets", "<Project />"),
    ] {
        fs::write(root.path().join(path), text).unwrap();
    }
    fs::create_dir(root.path().join("obj")).unwrap();
    fs::create_dir(root.path().join("samples")).unwrap();
    fs::write(root.path().join("samples/Other.slnx"), "<Solution />").unwrap();
    fs::write(root.path().join("obj/Excluded.cs"), "class Hidden {}").unwrap();
    let captured = capture(root.path(), &cache.path().join("raw"));
    // The server receives the capture taken before this edit.
    fs::write(
        root.path().join("Directory.Build.props"),
        "edited since capture",
    )
    .unwrap();
    let servers = Servers::new(
        root.path().into(),
        cache.path().join("semantic"),
        Configuration {
            csharp_ls: Some(launcher_path),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!cache.path().join("semantic").exists());
    assert_definition_and_reference(&servers, captured.clone(), "Service.cs");
    let error = servers
        .resolve(captured.clone(), &call(&captured))
        .unwrap_err();
    assert!(error.contains("differs from the capture"), "{error}");
    fs::remove_file(root.path().join("App.slnx")).unwrap();
    fs::write(root.path().join("Directory.Build.props"), props).unwrap();
    let nested_solution = capture(root.path(), &cache.path().join("raw"));
    assert_definition_and_reference(&servers, nested_solution, "Service.cs");
    fs::remove_file(root.path().join("samples/Other.slnx")).unwrap();
    fs::write(root.path().join("App.csproj"), "<Project />").unwrap();
    let project_only = capture(root.path(), &cache.path().join("raw"));
    assert_definition_and_reference(&servers, project_only, "Service.cs");
}

#[test]
fn managed_csharp_uses_project_conditions_and_refreshes_from_captured_inputs() {
    let Some(executable) = std::env::var_os("VIZZI_CSHARP_LS") else {
        eprintln!("Set VIZZI_CSHARP_LS to exercise the installed C# server");
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    for (path, text) in [
        (CALLER_PATH, CALLER),
        (
            "App.csproj",
            r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net11.0</TargetFramework></PropertyGroup><Import Project="BuildFlags.props" Condition="Exists('BuildFlags.props')" /><ItemGroup><Compile Remove="Excluded.cs" /></ItemGroup></Project>"#,
        ),
        (
            "Enabled.cs",
            "#if FEATURE\nclass Service { public static int Value() => 42; }\n#endif",
        ),
        (
            "Disabled.cs",
            "#if !FEATURE\nclass Service { public static int Value() => 11; }\n#endif",
        ),
        (
            "Excluded.cs",
            "class Excluded { static int Run() => Service.Value(); }",
        ),
    ] {
        fs::write(root.path().join(path), text).unwrap();
    }
    let props = root.path().join("BuildFlags.props");
    fs::write(&props, "<Project><PropertyGroup><DefineConstants>FEATURE</DefineConstants></PropertyGroup></Project>").unwrap();
    let original = capture(root.path(), &cache.path().join("raw"));
    fs::write(props, "<Project />").unwrap();
    let servers = Servers::new(
        root.path().into(),
        cache.path().join("semantic"),
        Configuration {
            csharp_ls: Some(executable.into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        servers
            .resolve(original.clone(), &call_at(&original, "Excluded.cs"))
            .unwrap()
            .locations
            .is_empty()
    );
    let original_context = assert_definition_and_reference(&servers, original, "Enabled.cs");
    fs::write(
        root.path().join("App.slnx"),
        "<Solution><Project Path=\"App.csproj\" /></Solution>",
    )
    .unwrap();
    let edited = capture(root.path(), &cache.path().join("raw"));
    let edited_context = assert_definition_and_reference(&servers, edited, "Disabled.cs");
    assert_ne!(original_context, edited_context);
}

fn assert_definition_and_reference(
    servers: &Servers,
    captured: Arc<Snapshot>,
    target: &str,
) -> String {
    let answer = servers.resolve(captured.clone(), &call(&captured)).unwrap();
    let [location] = answer.locations.as_slice() else {
        panic!("expected one C# definition, got {answer:?}");
    };
    assert_eq!(location.path, target);
    let text = captured
        .file_by_path(target)
        .unwrap()
        .resident_source()
        .unwrap();
    let at = definitions::byte_offset(text, location.position).unwrap();
    assert!(text[at..].starts_with("Value("));
    let index = Structure::new(&captured);
    let symbol = index.definition(target, at).unwrap();
    let references = servers.references(captured.clone(), &symbol, at).unwrap();
    let [usage] = references.locations.as_slice() else {
        panic!("expected one C# reference, got {references:?}");
    };
    assert_eq!(usage.path, CALLER_PATH);
    assert!(
        CALLER[definitions::byte_offset(CALLER, usage.position).unwrap()..].starts_with("Value(")
    );
    answer.context
}
