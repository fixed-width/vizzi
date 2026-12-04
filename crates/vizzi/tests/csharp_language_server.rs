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
fn configured_csharp_waits_for_permission_in_foreground_and_background() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    fs::write(root.path().join(CALLER_PATH), CALLER).unwrap();
    fs::write(root.path().join("App.csproj"), "<Project />").unwrap();
    let snapshot = capture(root.path(), &cache.path().join("raw"));
    let servers = Servers::with_csharp_project_permission(
        root.path().into(),
        cache.path().join("semantic"),
        Configuration {
            csharp_ls: Some(std::env::current_exe().unwrap()),
            ..Configuration::default()
        },
    )
    .unwrap();
    let lookup = call(&snapshot);
    assert!(
        matches!(servers.resolve(snapshot.clone(), &lookup), Err(message) if message.contains("project loading is disabled"))
    );
    let document = snapshot.file_by_path(CALLER_PATH).unwrap();
    assert!(servers.repository_provider(document).is_none());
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
        assert message["result"][0]["useMetadataUris"] is True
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
library_caller = root / "LibraryCaller.cs"
library_uri = "csharp:" + root.as_uri().removeprefix("file://") + "/App.csproj/decompiled/Library.Entry.cs"
library_text = "public static class Entry { public static int Read() => Helper(); public static int Mismatch() => Helper(); private static int Helper() => 42; }"
library_at = {"line":0,"character":library_text.index("Read")}
helper_at = {"line":0,"character":library_text.rindex("Helper")}
mismatch_at = library_text.index("Helper", library_text.index("Mismatch"))
overload_caller = root / "OverloadCaller.cs"
overload_uri = library_uri.replace("Library.Entry.cs","Library.Overloads.cs")
overload_lines = ["public static class Overloads {"] + [f"static void Read({ty} value) {{}}" for ty in
    ("int","long","short","float","double","uint","ulong","decimal")] + ["}"]
metadata_fetches = 0
drift = None
definitions = 0
while True:
    message = first_query or receive()
    first_query = None
    method = message["method"]
    if method == "textDocument/definition" and message["params"]["textDocument"]["uri"] == library_caller.as_uri():
        assert message["params"]["position"] == position(library_caller, "Read")
        send(id=message["id"], result=[{"uri":library_uri,"range":{"start":library_at}}])
    elif method == "textDocument/definition" and message["params"]["textDocument"]["uri"] == (root / "BadMetadataCaller.cs").as_uri():
        send(id=message["id"], result=[{"uri":library_uri,"range":{"start":{"line":0,"character":0}}}])
    elif method == "textDocument/definition" and message["params"]["textDocument"]["uri"] == overload_caller.as_uri():
        send(id=message["id"], result=[{"uri":overload_uri,"range":{"start":{"line":line,"character":code.index("Read")}}}
            for line,code in enumerate(overload_lines) if "Read" in code])
    elif method == "textDocument/definition" and any(message["params"]["textDocument"]["uri"] == (root / name).as_uri() for name in ("CallerDrift.cs","ProjectDrift.cs")):
        drift = "CallerDrift.cs" if message["params"]["textDocument"]["uri"] == (root / "CallerDrift.cs").as_uri() else "App.csproj"
        send(id=message["id"], result=[{"uri":library_uri,"range":{"start":library_at}}])
    elif method == "textDocument/definition" and message["params"]["textDocument"]["uri"] == library_uri:
        send(id=message["id"], result=[])
    elif method == "textDocument/hover":
        assert message["params"]["textDocument"]["uri"] == library_uri
        at = message["params"]["position"]["character"]
        assert at in [library_text.index("Helper"),mismatch_at,helper_at["character"]]
        container = "Other" if at == mismatch_at else "Entry"
        send(id=message["id"], result={"contents":{"kind":"markdown","value":f"```csharp\nint {container}.Helper()\n```"}})
    elif method == "csharp/metadata":
        if message["params"]["textDocument"]["uri"] == overload_uri:
            metadata_fetches += 1
            assert metadata_fetches == 1
            send(id=message["id"], result={"assemblyName":"Fixture.Library","symbolName":"Library.Overloads","source":"\n".join(overload_lines)})
        else:
            assert message["params"]["textDocument"]["uri"] == library_uri
            if drift:
                (root / drift).write_text("changed by the server")
            send(id=message["id"], result={"assemblyName":"Fixture.Library","symbolName":"Library.Entry","source":library_text})
    elif method == "textDocument/definition":
        assert message["params"]["position"] == position(caller, "Value")
        at = position(service, "Value")
        definitions += 1
        if definitions == 2:
            service.write_text("class Changed {}")
        send(id=message["id"], result=[{"uri":service.as_uri(),"range":{"start":at}}])
    elif method == "textDocument/references" and message["params"]["textDocument"]["uri"] == library_caller.as_uri():
        assert message["params"]["position"] == position(library_caller, "Read")
        send(id=message["id"], result=[{"uri":library_caller.as_uri(),"range":{"start":position(library_caller, "Read")}}])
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
            "LibraryCaller.cs",
            "class LibraryCaller { static int Run() => Entry.Read(); }",
        ),
        (
            "OverloadCaller.cs",
            "class OverloadCaller { static void Run() => Overloads.Read(0); }",
        ),
        (
            "BadMetadataCaller.cs",
            "class BadMetadataCaller { static int Run() => Entry.Read(); }",
        ),
        (
            "CallerDrift.cs",
            "class CallerDrift { static int Run() => Entry.Read(); }",
        ),
        (
            "ProjectDrift.cs",
            "class ProjectDrift { static int Run() => Entry.Read(); }",
        ),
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
            csharp_ls: Some(launcher_path.clone()),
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
    assert_definition_and_reference(&servers, project_only.clone(), "Service.cs");
    let answer = servers
        .resolve(
            project_only.clone(),
            &call_at(&project_only, "LibraryCaller.cs"),
        )
        .unwrap();
    let [destination] = answer.locations.as_slice() else {
        panic!("expected one decompiled definition, got {answer:?}");
    };
    let catalog = servers.dependencies().unwrap();
    let source = catalog
        .get(destination.capture.as_deref().unwrap())
        .unwrap()
        .unwrap();
    let text = source.doc().resident_source().unwrap();
    let byte = definitions::byte_offset(text, destination.position).unwrap();
    let symbol = source.symbol(source.index.definition(&destination.path, byte).unwrap());
    let found = servers
        .references(project_only.clone(), &symbol, byte)
        .unwrap();
    assert_eq!(found.locations.len(), 1, "{found:?}");
    assert_eq!(found.locations[0].path, "LibraryCaller.cs");
    let helper_call = source.calls(&symbol.id, 0).unwrap().items.remove(0);
    let helper = source.index.call(&helper_call.id).unwrap();
    let answer = servers.resolve(project_only.clone(), &helper).unwrap();
    let [helper_location] = answer.locations.as_slice() else {
        panic!("expected a same-document helper, got {answer:?}");
    };
    assert_eq!(helper_location.capture, destination.capture);
    let helper_byte = definitions::byte_offset(text, helper_location.position).unwrap();
    assert!(text[helper_byte..].starts_with("Helper()"));
    let mismatch = &source
        .index
        .functions(source.doc().path(), "Mismatch", 0)
        .unwrap()
        .items[0]
        .symbol;
    let mismatched_call = source.calls(&mismatch.id, 0).unwrap().items.remove(0);
    assert!(
        servers
            .resolve(
                project_only.clone(),
                &source.index.call(&mismatched_call.id).unwrap()
            )
            .unwrap()
            .locations
            .is_empty()
    );

    let overloads = servers
        .resolve(
            project_only.clone(),
            &call_at(&project_only, "OverloadCaller.cs"),
        )
        .unwrap();
    assert_eq!(overloads.locations.len(), 8, "{overloads:?}");
    assert!(
        overloads
            .locations
            .iter()
            .all(|loc| loc.capture == overloads.locations[0].capture)
    );
    let overload = &overloads.locations[0];
    let overload_source = catalog
        .get(overload.capture.as_deref().unwrap())
        .unwrap()
        .unwrap();
    let offset = definitions::byte_offset(
        overload_source.doc().resident_source().unwrap(),
        overload.position,
    )
    .unwrap();
    let ambiguous = overload_source.symbol(
        overload_source
            .index
            .definition(&overload.path, offset)
            .unwrap(),
    );
    let error = servers
        .references(project_only.clone(), &ambiguous, offset)
        .unwrap_err();
    assert!(error.contains("verified, unambiguous use"), "{error}");

    fs::write(root.path().join("App.csproj"), "<Project>\n</Project>").unwrap();
    let edited = capture(root.path(), &cache.path().join("raw"));
    assert!(
        servers
            .references(edited, &symbol, byte)
            .unwrap_err()
            .contains("configuration changed")
    );
    assert_eq!(source.doc().resident_source(), Some(text));
    let caller_drift = servers.resolve(
        project_only.clone(),
        &call_at(&project_only, "CallerDrift.cs"),
    );
    assert!(
        caller_drift
            .unwrap_err()
            .contains("differs from the capture")
    );
    let project_drift = servers
        .resolve(
            project_only.clone(),
            &call_at(&project_only, "ProjectDrift.cs"),
        )
        .unwrap();
    assert!(project_drift.locations.is_empty());
    assert_eq!(project_drift.outside, 1);
    let matrix_provider = Servers::new(
        root.path().into(),
        cache.path().join("matrix"),
        Configuration {
            csharp_ls: Some(launcher_path),
            ..Default::default()
        },
    )
    .unwrap();
    let matrix_lookup = |path| {
        let call = call_at(&project_only, path);
        matrix_provider.repository_definition(
            project_only.clone(),
            path,
            call.identifier.unwrap().start,
        )
    };
    let overloads = matrix_lookup("OverloadCaller.cs").unwrap();
    let invalid = matrix_lookup("BadMetadataCaller.cs").unwrap();
    let drift = matrix_lookup("CallerDrift.cs");
    assert_eq!(overloads.definitions.outside, 0, "{overloads:?}");
    assert_eq!(overloads.dependencies.len(), 1, "{overloads:?}");
    assert_eq!(
        overloads.dependencies[0].target.column.label,
        "Fixture.Library"
    );
    assert_eq!(invalid.definitions.outside, 1, "{invalid:?}");
    assert!(invalid.dependencies.is_empty(), "{invalid:?}");
    assert!(drift.unwrap_err().contains("differs from the capture"));
    assert!(
        matrix_provider
            .dependencies()
            .unwrap()
            .sources()
            .unwrap()
            .is_empty()
    );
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

#[test]
fn managed_csharp_resolves_operation_tokens_to_captured_definitions() {
    let Some(executable) = std::env::var_os("VIZZI_CSHARP_LS") else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let text = r#"Counter one = new(1);
Counter two = one + one;
class Counter {
    public Counter(int n) {}
    public static Counter operator +(Counter a, Counter b) => a;
}"#;
    fs::write(root.path().join("Runner.cs"), text).unwrap();
    fs::write(root.path().join("App.csproj"), r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net11.0</TargetFramework></PropertyGroup></Project>"#).unwrap();
    let snapshot = capture(root.path(), &cache.path().join("raw"));
    let index = Structure::new(&snapshot);
    let runner = &index
        .functions("Runner.cs", "Top-level statements", 0)
        .unwrap()
        .items[0]
        .symbol;
    let calls = index.outgoing(&runner.id, "Runner.cs", 0).unwrap().items;
    let servers = Servers::new(
        root.path().into(),
        cache.path().join("semantic"),
        Configuration {
            csharp_ls: Some(executable.into()),
            ..Default::default()
        },
    )
    .unwrap();
    for (token, name) in [("new", "Counter"), ("+", "+")] {
        let site = calls
            .iter()
            .find(|site| site.name.as_deref() == Some(token))
            .unwrap();
        let resolved = servers
            .resolve(snapshot.clone(), &index.call(&site.id).unwrap())
            .unwrap();
        let [target] = resolved.locations.as_slice() else {
            panic!("expected one definition for {token}: {resolved:?}");
        };
        let offset = definitions::byte_offset(text, target.position).unwrap();
        let declaration = index.definition(&target.path, offset).unwrap();
        assert_eq!(declaration.name, name);
        assert_eq!(declaration.kind, "function");
    }
}

#[test]
fn managed_csharp_opens_decompiled_framework_source_as_a_dependency() {
    let Some(executable) = std::env::var_os("VIZZI_CSHARP_LS") else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join(CALLER_PATH),
        "class Runner { static bool Run() => string.IsNullOrEmpty(\"x\"); }",
    )
    .unwrap();
    fs::write(root.path().join("App.csproj"),
        r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net11.0</TargetFramework></PropertyGroup></Project>"#).unwrap();
    let captured = capture(root.path(), &cache.path().join("raw"));
    let servers = Servers::new(
        root.path().into(),
        cache.path().join("semantic"),
        Configuration {
            csharp_ls: Some(executable.into()),
            ..Default::default()
        },
    )
    .unwrap();
    let answer = servers.resolve(captured.clone(), &call(&captured)).unwrap();
    let [destination] = answer.locations.as_slice() else {
        panic!("expected one decompiled destination, got {answer:?}");
    };
    let catalog = servers.dependencies().unwrap();
    let source = catalog
        .get(destination.capture.as_deref().unwrap())
        .unwrap()
        .unwrap();
    let text = source.doc().resident_source().unwrap();
    let offset = definitions::byte_offset(text, destination.position).unwrap();
    assert_eq!(
        source
            .index
            .definition(&destination.path, offset)
            .unwrap()
            .name,
        "IsNullOrEmpty"
    );
    let symbol = source.symbol(source.index.definition(&destination.path, offset).unwrap());
    let references = servers
        .references(captured.clone(), &symbol, offset)
        .unwrap();
    assert_eq!(references.locations.len(), 1, "{references:?}");
    assert_eq!(references.locations[0].path, CALLER_PATH);
    assert!(source.origin.label.starts_with("System."));
    assert!(source.origin.decompiled);
    assert!(source.path().is_none());
    assert!(
        !captured
            .documents()
            .iter()
            .any(|document| document.path() == destination.path)
    );
}
