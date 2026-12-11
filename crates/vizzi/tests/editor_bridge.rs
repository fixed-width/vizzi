//! Editor-owned providers are exercised through the native language-server interface.
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use vizzi::{
    cache::Cache,
    definitions::Provider,
    engine::Engine,
    language_servers::{Configuration, Servers},
    source::Directory,
};
use vizzi_core::{
    model::Snapshot,
    structure::{CallLookup, Structure},
};

const TEXT: &str = "# 😀\ndef leaf(): pass\ndef run(): leaf()\n";
struct Fixture {
    directory: tempfile::TempDir,
    root: PathBuf,
    connection: PathBuf,
    snapshot: Arc<Snapshot>,
}
impl Fixture {
    fn new() -> Self {
        Self::with_text(TEXT)
    }
    fn with_text(text: &str) -> Self {
        Self::with_source("a.py", text)
    }
    fn with_source(path: &str, text: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap().join("project");
        fs::create_dir(&root).unwrap();
        fs::write(root.join(path), text).unwrap();
        let snapshot = Engine::new(
            Directory::open(&root).unwrap(),
            Cache::new(directory.path().join("cache")),
            1,
        )
        .unwrap()
        .refresh(None, &|| false)
        .unwrap()
        .unwrap()
        .snapshot;
        let connection = directory.path().join("connection.json");
        let fixture = Self {
            directory,
            root,
            connection,
            snapshot,
        };
        fixture.manifest(9);
        fixture
    }
    fn manifest(&self, port: u16) {
        fs::write(
            &self.connection,
            serde_json::to_vec(
                &json!({"version":1,"root":self.root,"port":port,"token":"a".repeat(64)}),
            )
            .unwrap(),
        )
        .unwrap();
    }
    fn recapture(&mut self) {
        self.snapshot = Engine::new(
            Directory::open(&self.root).unwrap(),
            Cache::new(self.directory.path().join("cache")),
            1,
        )
        .unwrap()
        .refresh(None, &|| false)
        .unwrap()
        .unwrap()
        .snapshot;
    }
    fn provider(&self) -> Servers {
        Servers::new(
            self.root.clone(),
            self.directory.path().join("semantic"),
            Configuration {
                vscode_connection: Some(self.connection.clone()),
                ..Default::default()
            },
        )
        .unwrap()
    }
    fn call(&self) -> CallLookup {
        let index = Structure::new(&self.snapshot);
        let run = index
            .functions("a.py", "run", 0)
            .unwrap()
            .items
            .remove(0)
            .symbol;
        let site = index.outgoing(&run.id, "a.py", 0).unwrap().items.remove(0);
        index.call(&site.id).unwrap()
    }
    fn answer(&self) -> Value {
        json!({"version":1,"status":"ok","session":"session-one","epoch":3,"outside":0,
            "locations":[{"path":self.root.join("a.py"),"position":{"line":1,"character":4},"text":self.snapshot.file_by_path("a.py").unwrap().resident_source().unwrap()}]})
    }
}
struct Peer(thread::JoinHandle<Value>);
impl Peer {
    fn start(fixture: &Fixture, response: impl FnOnce(Value) -> Vec<u8> + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        fixture.manifest(listener.local_addr().unwrap().port());
        listener.set_nonblocking(true).unwrap();
        Self(thread::spawn(move || {
            let start = Instant::now();
            let (mut socket, _) = loop {
                match listener.accept() {
                    Ok(value) => break value,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            start.elapsed() < Duration::from_secs(3),
                            "native peer never connected"
                        );
                        thread::sleep(Duration::from_millis(1));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            // The peer uses blocking IO regardless of the listener's mode.
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut line = String::new();
            BufReader::new(socket.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            let request: Value = if line.is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&line).unwrap()
            };
            let bytes = response(request.clone());
            socket.write_all(&bytes).unwrap();
            request
        }))
    }
    fn finish(self) -> Value {
        self.0.join().unwrap()
    }
}
fn frame(response: Value) -> Vec<u8> {
    format!("{response}\n").into_bytes()
}

#[test]
fn editor_definitions_and_references_reuse_the_connection_with_captured_positions() {
    let fixture = Fixture::new();
    let provider = fixture.provider();
    let response = fixture.answer();
    let peer = Peer::start(&fixture, move |request| {
        assert_eq!(request["method"], "definition");
        frame(response)
    });
    let answer = provider
        .resolve(fixture.snapshot.clone(), &fixture.call())
        .unwrap();
    assert_eq!(answer.locations.len(), 1);
    assert_eq!(answer.locations[0].position.line, 1);
    assert_eq!(answer.context.len(), 64);
    assert!(answer.context.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let previous_context = answer.context;
    let request = peer.finish();
    assert_eq!(request["text"], TEXT);
    assert_eq!(request["position"], json!({"line":2,"character":11}));
    assert_eq!(request["token"], "a".repeat(64));
    assert_eq!(request["root"], fixture.root.to_str().unwrap());
    let index = Structure::new(&fixture.snapshot);
    let symbol = index
        .functions("a.py", "leaf", 0)
        .unwrap()
        .items
        .remove(0)
        .symbol;
    let mut response = fixture.answer();
    response["session"] = json!("session-two");
    response["locations"][0]["position"] = json!({"line":2,"character":11});
    let peer = Peer::start(&fixture, move |request| {
        assert_eq!(request["method"], "references");
        frame(response)
    });
    let answer = provider
        .references(
            fixture.snapshot.clone(),
            &symbol,
            TEXT.find("leaf").unwrap(),
        )
        .unwrap();
    assert_eq!(answer.locations[0].position.line, 2);
    assert_ne!(answer.context, previous_context);
    assert_eq!(peer.finish()["position"], json!({"line":1,"character":4}));
    assert!(!fixture.directory.path().join("semantic").exists());
}

#[test]
fn editor_java_queries_preserve_overload_and_utf16_positions() {
    assert_editor_overload(
        "Engine.java",
        r#"class Engine {
    static int speak(int value) { return value; }
    static int speak(String value) { return value.length(); }
    static void run() { /* 😀 */ Engine.speak("hello"); }
}

"#,
        (2, 15),
        (3, 40),
    );
}

#[test]
fn editor_csharp_queries_preserve_overload_and_first_line_bom_positions() {
    assert_editor_overload(
        "Engine.cs",
        concat!(
            "\u{feff}class Engine { /* 😀 */ ",
            "static int speak(int value) => value; ",
            "static int speak(string value) => value.Length; ",
            "static void run() { Engine.speak(\"hello\"); } }\n",
        ),
        (0, 74),
        (0, 138),
    );
}

fn assert_editor_overload(
    path: &str,
    text: &str,
    definition: (usize, usize),
    usage: (usize, usize),
) {
    let fixture = Fixture::with_source(path, text);
    let provider = fixture.provider();
    let index = Structure::new(&fixture.snapshot);
    let run = index
        .functions(path, "run", 0)
        .unwrap()
        .items
        .remove(0)
        .symbol;
    let site = index.outgoing(&run.id, path, 0).unwrap().items.remove(0);
    let call = index.call(&site.id).unwrap();
    assert_eq!(call.invocation.candidate_count, 2);

    let definition_line = definition.0 + 1;
    let definition = json!({"line":definition.0,"character":definition.1});
    let usage = json!({"line":usage.0,"character":usage.1});
    let reply = |position: &Value| {
        json!({"version":1,"status":"ok","session":"overload","epoch":0,"outside":0,
            "locations":[{"path":fixture.root.join(path),"position":position,"text":text}]})
    };
    let response = reply(&definition);
    let peer = Peer::start(&fixture, move |_| frame(response));
    let answer = provider.resolve(fixture.snapshot.clone(), &call).unwrap();
    let request = peer.finish();
    assert_eq!(request["method"], "definition");
    assert_eq!(request["path"], path);
    assert_eq!(request["text"], text);
    assert_eq!(request["position"], usage);
    let [target] = answer.locations.as_slice() else {
        panic!("expected one captured definition");
    };
    assert_eq!(serde_json::to_value(target.position).unwrap(), definition);
    let identifier = vizzi::definitions::byte_offset(text, target.position).unwrap();
    let declaration = index.definition(path, identifier).unwrap();
    assert_eq!(declaration.source.line, definition_line);

    let response = reply(&usage);
    let peer = Peer::start(&fixture, move |_| frame(response));
    let answer = provider
        .references(fixture.snapshot, &declaration, identifier)
        .unwrap();
    let request = peer.finish();
    assert_eq!(request["method"], "references");
    assert_eq!(request["position"], definition);
    let [reference] = answer.locations.as_slice() else {
        panic!("expected one captured reference");
    };
    assert_eq!(serde_json::to_value(reference.position).unwrap(), usage);
}

#[tokio::test]
async fn editor_java_archive_targets_require_matching_source_and_support_follow_up_queries() {
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;
    use vizzi::{
        companion::Companion,
        editor::VsCode,
        host::{Host, HostOptions},
        review_application::ReviewApplication,
        review_source::CaptureLimits,
        server::router_with_definitions,
    };

    let caller = "class Caller { int run() { return lib.Helper.answer(); } }\n";
    let fixture = Fixture::with_source("Caller.java", caller);
    let directory = fixture.directory.path().canonicalize().unwrap();
    let archive = directory.join("helper-sources.jar");
    let binary = directory.join("helper.jar");
    fs::write(&binary, b"binary library").unwrap();
    let helper = "package lib;\nclass Helper { static int answer() { return 1; } }\n";
    let write_archive = |path: &std::path::Path, text: &str| {
        let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
        zip.start_file(
            "src/main/java/lib/Helper.java",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
        zip.finish().unwrap();
    };
    write_archive(&archive, helper);
    let uri = "jdt://contents/helper.jar/lib/Helper.class?project";
    let index = Structure::new(&fixture.snapshot);
    let run = &index.functions("Caller.java", "run", 0).unwrap().items[0].symbol;
    let site = &index.outgoing(&run.id, "Caller.java", 0).unwrap().items[0];
    let call = index.call(&site.id).unwrap();
    let provider = fixture.provider();
    let target = |text| {
        json!({"version":1,"status":"ok","session":"java-session","epoch":1,"outside":0,
        "locations":[{"path":archive,"archiveBinary":binary,"providerUri":uri,"text":text,
        "position":{"line":1,"character":26}}]})
    };
    let reply = target("decompiled or changed source");
    let peer = Peer::start(&fixture, move |_| frame(reply));
    let changed = provider.resolve(fixture.snapshot.clone(), &call).unwrap();
    peer.finish();
    assert!(changed.locations.is_empty());
    assert_eq!(changed.outside, 1);

    let reply = target(helper);
    let peer = Peer::start(&fixture, move |_| frame(reply));
    let admitted = provider.resolve(fixture.snapshot.clone(), &call).unwrap();
    peer.finish();
    let location = &admitted.locations[0];
    let capture = provider
        .dependencies()
        .unwrap()
        .get(location.capture.as_deref().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(capture.origin.label, "helper.jar");
    assert_eq!(capture.doc().path(), "src/main/java/lib/Helper.java");
    let byte = vizzi::definitions::byte_offset(helper, location.position).unwrap();
    let symbol = capture.symbol(
        capture
            .index
            .definition(capture.doc().path(), byte)
            .unwrap(),
    );
    drop(provider);
    let restored = fixture.provider();
    let response = json!({"version":1,"status":"ok","session":"java-session","epoch":1,"outside":0,
        "locations":[{"path":fixture.root.join("Caller.java"),"text":caller,"position":{"line":0,"character":44}}]});
    let peer = Peer::start(&fixture, move |_| frame(response));
    let refs = restored
        .references(fixture.snapshot.clone(), &symbol, byte)
        .unwrap();
    let request = peer.finish();
    assert_eq!(request["method"], "dependency-references");
    assert_eq!(request["providerUri"], uri);
    assert_eq!(request["path"], archive.to_str().unwrap());
    assert_eq!(request["archiveBinary"], binary.to_str().unwrap());
    assert_eq!(refs.locations[0].path, "Caller.java");

    let host = Arc::new(
        Host::start_with_options(
            Engine::new(
                Directory::open(&fixture.root).unwrap(),
                Cache::new(directory.join("http-cache")),
                1,
            )
            .unwrap(),
            HostOptions {
                watch: false,
                reconcile_interval: Duration::from_secs(3600),
                idle_maintenance: false,
            },
        )
        .unwrap(),
    );
    let review =
        Arc::new(ReviewApplication::start(host.clone(), CaptureLimits::default()).unwrap());
    let companion = Arc::new(
        Companion::new(host.clone(), None, Arc::new(VsCode::new("unused".into()))).unwrap(),
    );
    let router = router_with_definitions(host, review, companion, Some(Arc::new(restored)));
    let verify = || {
        Request::post("/api/dependency/verify-archive")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"capture": capture.origin.capture}).to_string(),
            ))
            .unwrap()
    };
    assert_eq!(
        router.clone().oneshot(verify()).await.unwrap().status(),
        StatusCode::NO_CONTENT
    );
    let replacement = directory.join("new-sources.jar");
    write_archive(&replacement, &helper.replace("return 1", "return 2"));
    fs::rename(&replacement, &archive).unwrap();
    assert_eq!(
        router.oneshot(verify()).await.unwrap().status(),
        StatusCode::CONFLICT
    );
}

#[test]
#[cfg(unix)]
fn editor_package_references_use_the_original_provider_uri() {
    let fixture = Fixture::new();
    let package = fixture
        .root
        .join("node_modules/.pnpm/linked@1/node_modules/linked");
    let alias = fixture.root.join("node_modules/linked");
    fs::create_dir_all(&package).unwrap();
    fs::write(
        package.join("package.json"),
        r#"{"name":"linked","version":"1.0.0"}"#,
    )
    .unwrap();
    let text = "export function work() {}\n";
    let file = package.join("entry.ts");
    fs::write(&file, text).unwrap();
    std::os::unix::fs::symlink(&package, &alias).unwrap();
    let provider_uri = url::Url::from_file_path(alias.join("entry.ts"))
        .unwrap()
        .to_string();
    let response = json!({"version":1,"status":"ok","session":"session","epoch":1,"outside":0,
        "locations":[{"path":file,"providerUri":provider_uri,"position":{"line":0,"character":16},"text":text}]});
    let peer = Peer::start(&fixture, move |_| frame(response));
    let provider = fixture.provider();
    let answer = provider
        .resolve(fixture.snapshot.clone(), &fixture.call())
        .unwrap();
    peer.finish();
    let capture = provider
        .dependencies()
        .unwrap()
        .get(answer.locations[0].capture.as_deref().unwrap())
        .unwrap()
        .unwrap();
    let target = capture
        .index
        .functions("", "work", 0)
        .unwrap()
        .items
        .remove(0)
        .symbol;
    let target = capture.symbol(target);
    let identifier = capture.index.identifier(&target.id).unwrap();
    let response = fixture.answer();
    let peer = Peer::start(&fixture, move |_| frame(response));
    let references = provider
        .references(fixture.snapshot.clone(), &target, identifier)
        .unwrap();
    assert_eq!(references.locations[0].path, "a.py");
    let request = peer.finish();
    assert_eq!(request["method"], "dependency-references");
    assert_eq!(request["path"], json!(file));
    assert_eq!(request["providerUri"], provider_uri);
    fs::remove_file(&alias).unwrap();
    let error = provider
        .references(fixture.snapshot.clone(), &target, identifier)
        .unwrap_err();
    assert!(error.contains("resolution path changed"), "{error}");
}

#[test]
fn live_source_changes_and_other_workspace_inputs_invalidate_editor_analysis() {
    let fixture = Fixture::new();
    fs::write(fixture.root.join("a.py"), "def different(): pass\n").unwrap();
    let error = fixture
        .provider()
        .resolve(fixture.snapshot.clone(), &fixture.call())
        .unwrap_err();
    assert!(error.contains("match saved files"), "{error}");
}

#[test]
fn edits_during_lookup_and_mismatched_target_text_are_rejected() {
    for edit_disk in [false, true] {
        let fixture = Fixture::new();
        let mut response = fixture.answer();
        let path = fixture.root.join("a.py");
        if !edit_disk {
            response["locations"][0]["text"] = json!("different");
        }
        let peer = Peer::start(&fixture, move |_| {
            if edit_disk {
                fs::write(path, "def changed(): pass").unwrap();
            }
            frame(response)
        });
        let error = fixture
            .provider()
            .resolve(fixture.snapshot.clone(), &fixture.call())
            .unwrap_err();
        assert!(
            error.contains(if edit_disk {
                "match saved files"
            } else {
                "target differs"
            }),
            "{error}"
        );
        peer.finish();
    }
}

#[test]
fn invalid_manifests_fail_before_connecting_and_missing_bridges_never_spawn_servers() {
    let fixture = Fixture::new();
    let original: Value = serde_json::from_slice(&fs::read(&fixture.connection).unwrap()).unwrap();
    for (key, value) in [
        ("version", json!(2)),
        ("port", json!(0)),
        ("token", json!("bad")),
        ("root", json!(fixture.directory.path())),
        ("token", json!("z".repeat(64))),
    ] {
        let mut manifest = original.clone();
        manifest[key] = value;
        fs::write(&fixture.connection, manifest.to_string()).unwrap();
        let error = fixture
            .provider()
            .resolve(fixture.snapshot.clone(), &fixture.call())
            .unwrap_err();
        assert!(
            error.contains(if key == "root" {
                "another workspace root"
            } else {
                "Unsupported or invalid"
            }),
            "{error}"
        );
    }
    fs::remove_file(&fixture.connection).unwrap();
    let error = fixture
        .provider()
        .resolve(fixture.snapshot.clone(), &fixture.call())
        .unwrap_err();
    assert!(error.contains("Cannot read"), "{error}");
    fixture.manifest(9);
    assert!(
        fixture
            .provider()
            .resolve(fixture.snapshot.clone(), &fixture.call())
            .is_err()
    );
    assert!(!fixture.directory.path().join("semantic").exists());
}

#[test]
fn mismatched_reference_declarations_are_rejected_before_querying_the_editor() {
    let fixture = Fixture::new();
    let index = Structure::new(&fixture.snapshot);
    let symbol = index
        .functions("a.py", "leaf", 0)
        .unwrap()
        .items
        .remove(0)
        .symbol;
    let error = fixture
        .provider()
        .references(fixture.snapshot.clone(), &symbol, TEXT.find("run").unwrap())
        .unwrap_err();
    assert!(error.contains("declaration name differs"), "{error}");
    for field in ["kind", "context"] {
        let mut symbol = symbol.clone();
        if field == "kind" {
            symbol.kind = "class".into();
        } else {
            symbol.source.context = "other-context".into();
        }
        let error = fixture
            .provider()
            .references(
                fixture.snapshot.clone(),
                &symbol,
                TEXT.find("leaf").unwrap(),
            )
            .unwrap_err();
        assert!(
            error.contains("declaration identifier is unavailable"),
            "{error}"
        );
    }
}

#[test]
fn malformed_responses_invalid_positions_and_explicit_editor_errors_are_unavailable() {
    let fixture = Fixture::new();
    let original = fixture.answer();
    let mut responses = vec![
        b"invalid\n".to_vec(),
        vec![],
        frame(json!({"version":1,"status":"error","message":"Save buffers"})),
    ];
    for (field, value) in [
        ("version", json!(2)),
        ("session", json!("")),
        ("outside", json!(65537)),
        ("locations", json!([])),
    ] {
        let mut response = original.clone();
        response[field] = value;
        if field == "locations" {
            response["locations"] =
                json!([{"path":"relative.py","position":{"line":0,"character":0},"text":TEXT}]);
        }
        responses.push(frame(response));
    }
    for position in [
        json!({"line":100,"character":0}),
        json!({"line":0,"character":3}),
    ] {
        let mut response = original.clone();
        response["locations"][0]["position"] = position;
        responses.push(frame(response));
    }
    for response in responses {
        let peer = Peer::start(&fixture, move |_| response);
        assert!(
            fixture
                .provider()
                .resolve(fixture.snapshot.clone(), &fixture.call())
                .is_err()
        );
        peer.finish();
    }
}

#[test]
fn uncaptured_targets_stay_outside_instead_of_becoming_local_name_matches() {
    let fixture = Fixture::new();
    let mut response = fixture.answer();
    response["locations"][0]["path"] = json!(fixture.root.join("missing.py"));
    response["locations"].as_array_mut().unwrap().push(json!({"path":fixture.directory.path().join("external.py"),"position":{"line":0,"character":0},"text":"outside"}));
    response["outside"] = json!(2);
    let peer = Peer::start(&fixture, move |_| frame(response));
    let answer = fixture
        .provider()
        .resolve(fixture.snapshot.clone(), &fixture.call())
        .unwrap();
    assert!(answer.locations.is_empty());
    assert_eq!(answer.outside, 4);
    peer.finish();
}

#[test]
fn editor_rust_dependencies_are_captured_and_can_query_the_next_call() {
    let fixture = Fixture::new();
    let package = fixture
        .directory
        .path()
        .canonicalize()
        .unwrap()
        .join("helper");
    fs::create_dir_all(package.join("src")).unwrap();
    fs::write(
        package.join("Cargo.toml"),
        "[package]\nname='helper'\nversion='1.2.3'\n",
    )
    .unwrap();
    let target = package.join("src/lib.rs");
    let text = "pub fn leaf() { inner(); }\npub fn inner() {}\n";
    fs::write(&target, text).unwrap();
    let provider = fixture.provider();
    let mut response = fixture.answer();
    response["locations"] =
        json!([{"path":target,"position":{"line":0,"character":7},"text":text}]);
    let reply = response.clone();
    let peer = Peer::start(&fixture, move |_| frame(reply));
    let answer = provider
        .resolve(fixture.snapshot.clone(), &fixture.call())
        .unwrap();
    peer.finish();
    assert_eq!(answer.locations.len(), 1);
    let capture = provider
        .dependencies()
        .unwrap()
        .get(answer.locations[0].capture.as_deref().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(capture.origin.label, "helper");
    assert_eq!(capture.origin.version.as_deref(), Some("1.2.3"));
    assert_eq!(capture.doc().resident_source(), Some(text));
    assert_eq!(fixture.snapshot.documents().len(), 1);
    let leaf = capture.index.definition(capture.doc().path(), 7).unwrap();
    let references = fixture.answer();
    let expected = target.clone();
    let peer = Peer::start(&fixture, move |request| {
        assert_eq!(request["method"], "dependency-references");
        assert_eq!(request["path"], expected.to_str().unwrap());
        frame(references)
    });
    let references = provider
        .references(fixture.snapshot.clone(), &capture.symbol(leaf.clone()), 7)
        .unwrap();
    peer.finish();
    assert_eq!(references.locations[0].path, "a.py");
    let site = capture
        .index
        .outgoing(&leaf.id, capture.doc().path(), 0)
        .unwrap()
        .items
        .remove(0);
    let call = capture.index.call(&site.id).unwrap();
    response["locations"][0]["position"] = json!({"line":1,"character":7});
    let expected = target.clone();
    let peer = Peer::start(&fixture, move |request| {
        assert_eq!(request["method"], "dependency-definition");
        assert_eq!(request["path"], expected.to_str().unwrap());
        assert_eq!(request["text"], text);
        frame(response)
    });
    let answer = provider.resolve(fixture.snapshot.clone(), &call).unwrap();
    peer.finish();
    assert_eq!(answer.locations[0].position.line, 1);
    assert_eq!(
        answer.locations[0].capture.as_deref(),
        Some(capture.origin.capture.as_str())
    );
    fs::write(target, "pub fn changed() {}\n").unwrap();
    assert!(
        provider
            .resolve(fixture.snapshot.clone(), &call)
            .unwrap_err()
            .contains("changed")
    );
}

#[test]
fn editor_standard_library_ranges_are_captured_without_parsing_const_bounds() {
    for damage in ["valid", "name", "selection", "range"] {
        let fixture = Fixture::new();
        let directory = fixture
            .directory
            .path()
            .canonicalize()
            .unwrap()
            .join("core");
        fs::create_dir(&directory).unwrap();
        fs::write(
            directory.join("Cargo.toml"),
            "[package]\nname='core'\nversion='0.0.0'\n",
        )
        .unwrap();
        let text = "impl<T> Option<T> { pub const fn ok_or_else<E, F>(self, err: F) -> Result<T, E> where F: [const] FnOnce() -> E + [const] Destruct { match self { Some(v) => Ok(v), None => Err(err()), } } }";
        let target = directory.join("option.rs");
        fs::write(&target, text).unwrap();
        let start = text.find("ok_or_else").unwrap();
        let position = vizzi::definitions::position(text, start).unwrap();
        let mut declaration = json!({"name":"ok_or_else", "range":{"start":vizzi::definitions::position(text,text.find("pub const").unwrap()).unwrap(),"end":vizzi::definitions::position(text,text.len()-2).unwrap()},
            "selection":{"start":position,"end":vizzi::definitions::position(text,start+10).unwrap()}});
        match damage {
            "name" => declaration["name"] = json!("unrelated"),
            "selection" => declaration["selection"]["end"]["character"] = json!(99999),
            "range" => declaration["range"]["end"] = declaration["range"]["start"].clone(),
            _ => {}
        }
        let mut response = fixture.answer();
        response["locations"] =
            json!([{"path":target,"position":position,"text":text,"declaration":declaration}]);
        let peer = Peer::start(&fixture, move |_| frame(response));
        let provider = fixture.provider();
        let answer = provider.resolve(fixture.snapshot.clone(), &fixture.call());
        peer.finish();
        if damage != "valid" {
            assert!(answer.is_err(), "{damage}");
            continue;
        }
        let answer = answer.unwrap();
        let captured = provider
            .dependencies()
            .unwrap()
            .get(answer.locations[0].capture.as_deref().unwrap())
            .unwrap()
            .unwrap();
        let method = captured
            .index
            .definition(captured.doc().path(), start)
            .unwrap();
        assert_eq!(method.name, "ok_or_else");
        assert_eq!(captured.origin.label, "core");
        assert_eq!(captured.doc().resident_source(), Some(text));
        assert!(
            fixture
                .provider()
                .dependencies()
                .unwrap()
                .get(&captured.origin.capture)
                .unwrap()
                .is_some()
        );
    }
}

#[test]
fn editor_dependency_witnesses_and_excluded_repository_source_remain_checked() {
    for excluded in [false, true] {
        let fixture = Fixture::new();
        let text = "pub fn missing() {}\n";
        let path = if excluded {
            fixture.root.join("excluded.rs")
        } else {
            fixture
                .directory
                .path()
                .canonicalize()
                .unwrap()
                .join("outside.rs")
        };
        fs::write(&path, text).unwrap();
        let mut response = fixture.answer();
        response["locations"] = json!([{"path":path,"position":{"line":0,"character":7},"text":if excluded {text} else {"different"}}]);
        let peer = Peer::start(&fixture, move |_| frame(response));
        let answer = fixture
            .provider()
            .resolve(fixture.snapshot.clone(), &fixture.call());
        peer.finish();
        if excluded {
            let answer = answer.unwrap();
            assert!(answer.locations.is_empty());
            assert_eq!(answer.outside, 1);
        } else {
            assert!(answer.unwrap_err().contains("differs"));
        }
    }
}

#[test]
fn editor_external_rust_capture_accepts_its_exact_byte_limit_and_rejects_other_languages() {
    let fixture = Fixture::new();
    let header = "pub fn leaf() {}\n/*";
    let text = format!(
        "{header}{}*/",
        " ".repeat(2 * 1024 * 1024 - header.len() - 2)
    );
    let target = fixture
        .directory
        .path()
        .canonicalize()
        .unwrap()
        .join("large.rs");
    fs::write(&target, &text).unwrap();
    let mut response = fixture.answer();
    response["locations"] =
        json!([{"path":target,"position":{"line":0,"character":7},"text":text}]);
    let peer = Peer::start(&fixture, move |_| frame(response));
    let provider = fixture.provider();
    let answer = provider
        .resolve(fixture.snapshot.clone(), &fixture.call())
        .unwrap();
    peer.finish();
    assert_eq!(answer.locations.len(), 1);
    let captured = provider
        .dependencies()
        .unwrap()
        .get(answer.locations[0].capture.as_deref().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(captured.doc().captured().len(), 2 * 1024 * 1024);
    let target = fixture
        .directory
        .path()
        .canonicalize()
        .unwrap()
        .join("not-rust.py");
    fs::write(&target, "pub fn leaf() {}\n").unwrap();
    let mut response = fixture.answer();
    response["locations"] =
        json!([{"path":target,"position":{"line":0,"character":7},"text":"pub fn leaf() {}\n"}]);
    let peer = Peer::start(&fixture, move |_| frame(response));
    let answer = provider
        .resolve(fixture.snapshot.clone(), &fixture.call())
        .unwrap();
    peer.finish();
    assert!(answer.locations.is_empty());
    assert_eq!(answer.outside, 1);
}

#[test]
fn replacing_the_editor_session_during_lookup_rejects_the_old_reply() {
    let fixture = Fixture::new();
    let response = fixture.answer();
    let connection = fixture.connection.clone();
    let peer = Peer::start(&fixture, move |_| {
        let mut manifest: Value = serde_json::from_slice(&fs::read(&connection).unwrap()).unwrap();
        manifest["token"] = json!("b".repeat(64));
        fs::write(connection, manifest.to_string()).unwrap();
        frame(response)
    });
    let error = fixture
        .provider()
        .resolve(fixture.snapshot.clone(), &fixture.call())
        .unwrap_err();
    assert!(error.contains("connection changed"), "{error}");
    peer.finish();
}

#[test]
fn ordinary_large_source_fits_the_bridge_without_reducing_protocol_allowances() {
    let text = format!("# {}\n{TEXT}", "x".repeat(300 * 1024));
    let fixture = Fixture::with_text(&text);
    let mut response = fixture.answer();
    response["locations"][0]["position"]["line"] = json!(2);
    let peer = Peer::start(&fixture, move |_| frame(response));
    assert_eq!(
        fixture
            .provider()
            .resolve(fixture.snapshot.clone(), &fixture.call())
            .unwrap()
            .locations[0]
            .position
            .line,
        2
    );
    peer.finish();
}

#[test]
fn exact_response_frame_and_result_allowances_are_inclusive() {
    let fixture = Fixture::new();
    let mut response = fixture.answer();
    response["session"] = json!("s".repeat(128));
    response["outside"] = json!(65536);
    response["locations"] = Value::Array(vec![response["locations"][0].clone(); 256]);
    let peer = Peer::start(&fixture, move |_| frame(response));
    let answer = fixture
        .provider()
        .resolve(fixture.snapshot.clone(), &fixture.call())
        .unwrap();
    assert_eq!(answer.locations.len(), 256);
    assert_eq!(answer.outside, 65536);
    peer.finish();
    for length in [16 * 1024 * 1024, 16 * 1024 * 1024 + 1] {
        let mut response = fixture.answer();
        response["padding"] = json!("");
        let padding = length - frame(response.clone()).len();
        response["padding"] = json!("x".repeat(padding));
        let peer = Peer::start(&fixture, move |_| frame(response));
        let result = fixture
            .provider()
            .resolve(fixture.snapshot.clone(), &fixture.call());
        if length == 16 * 1024 * 1024 {
            assert!(result.is_ok(), "{result:?}");
        } else {
            assert!(result.unwrap_err().contains("response exceeds allowance"));
        }
        peer.finish();
    }
    for field in ["session", "locations"] {
        let mut response = fixture.answer();
        response[field] = if field == "session" {
            json!("s".repeat(129))
        } else {
            Value::Array(vec![response["locations"][0].clone(); 257])
        };
        let peer = Peer::start(&fixture, move |_| frame(response));
        assert!(
            fixture
                .provider()
                .resolve(fixture.snapshot.clone(), &fixture.call())
                .unwrap_err()
                .contains("oversized editor result")
        );
        peer.finish();
    }
}

#[test]
fn exact_request_frame_allowance_is_inclusive_and_excess_is_not_written() {
    for excess in [false, true] {
        let mut fixture = Fixture::new();
        let base = "# \ndef leaf(): pass\ndef run(): leaf()\n";
        let overhead=frame(json!({"version":1,"token":"a".repeat(64),"root":fixture.root,"method":"definition","path":"a.py","text":base,"position":{"line":2,"character":11}})).len();
        let encoded = 16 * 1024 * 1024 - overhead + usize::from(excess);
        let text = format!(
            "# {}{}\ndef leaf(): pass\ndef run(): leaf()\n",
            "\u{1}".repeat(encoded / 6),
            "x".repeat(encoded % 6)
        );
        fs::write(fixture.root.join("a.py"), &text).unwrap();
        fixture.snapshot = Engine::new(
            Directory::open(&fixture.root).unwrap(),
            Cache::new(fixture.directory.path().join("recapture")),
            1,
        )
        .unwrap()
        .refresh(None, &|| false)
        .unwrap()
        .unwrap()
        .snapshot;
        let peer = Peer::start(&fixture, move |request| {
            if excess {
                assert_eq!(request, Value::Null);
                vec![]
            } else {
                frame(
                    json!({"version":1,"status":"ok","session":"request-limit","epoch":0,"outside":0,"locations":[]}),
                )
            }
        });
        let result = fixture
            .provider()
            .resolve(fixture.snapshot.clone(), &fixture.call());
        peer.finish();
        if excess {
            assert!(result.unwrap_err().contains("request exceeds allowance"));
        } else {
            assert!(result.is_ok(), "{result:?}");
        }
    }
}

fn metadata(
    fixture: &Fixture,
    path: String,
    source: Arc<vizzi_core::model::CapturedSource>,
) -> Arc<vizzi_core::model::Document> {
    use vizzi_core::policy::{Classification, Provenance, SourceOnlyReason};
    Arc::new(
        vizzi_core::model::Document::capture_source(
            fixture.snapshot.workspace().clone(),
            path,
            source,
            vec![],
            Classification::SourceOnly {
                language: None,
                provenance: Provenance::Extension {
                    extension: "toml".into(),
                },
                reason: SourceOnlyReason::ProjectMetadata,
            },
        )
        .unwrap(),
    )
}

#[test]
fn editor_verifies_an_unused_compilation_database_before_and_after_a_lookup() {
    let mut fixture = Fixture::new();
    let path = fixture.root.join("compile_commands.json");
    let mut bytes = vec![b' '; 4 * 1024 * 1024 + 1];
    fs::write(&path, &bytes).unwrap();
    fixture.recapture();
    assert!(
        fixture
            .snapshot
            .file_by_path("compile_commands.json")
            .is_some()
    );
    let call = fixture.call();
    let provider = fixture.provider();
    let response = fixture.answer();
    let peer = Peer::start(&fixture, move |_| frame(response));
    assert!(provider.resolve(fixture.snapshot.clone(), &call).is_ok());
    peer.finish();

    let response = fixture.answer();
    bytes[0] = b'0';
    let peer = Peer::start(&fixture, move |_| {
        fs::write(path, bytes).unwrap();
        frame(response)
    });
    assert!(
        provider
            .resolve(fixture.snapshot.clone(), &call)
            .unwrap_err()
            .contains("match saved files")
    );
    peer.finish();
}

#[test]
fn editor_verifies_a_large_c_family_inventory_during_other_language_lookups() {
    let mut fixture = Fixture::new();
    let headers = fixture.root.join("include");
    fs::create_dir(&headers).unwrap();
    let header = headers.join("0000.h");
    fs::write(&header, b"").unwrap();
    for index in 1..8192 {
        fs::hard_link(&header, headers.join(format!("{index:04}.h"))).unwrap();
    }
    let large_header = headers.join("large.h");
    let mut bytes = vec![b' '; 4 * 1024 * 1024 + 1];
    fs::write(&large_header, &bytes).unwrap();
    fs::write(fixture.root.join("worker.cpp"), "void worker() {}").unwrap();
    fixture.recapture();
    assert_eq!(fixture.snapshot.documents().len(), 8195);

    let call = fixture.call();
    let provider = fixture.provider();
    let response = fixture.answer();
    let peer = Peer::start(&fixture, move |_| frame(response));
    assert!(provider.resolve(fixture.snapshot.clone(), &call).is_ok());
    peer.finish();

    let response = fixture.answer();
    bytes[0] = b'/';
    let peer = Peer::start(&fixture, move |_| {
        fs::write(large_header, bytes).unwrap();
        frame(response)
    });
    assert!(
        provider
            .resolve(fixture.snapshot.clone(), &call)
            .unwrap_err()
            .contains("match saved files")
    );
    peer.finish();
    assert!(
        provider
            .resolve(fixture.snapshot.clone(), &call)
            .unwrap_err()
            .contains("match saved files")
    );
}

#[test]
fn exact_file_and_workspace_byte_allowances_are_accepted_and_excess_bytes_are_rejected() {
    use vizzi_core::model::CapturedSource;
    let mut fixture = Fixture::new();
    let bytes = vec![b' '; 4 * 1024 * 1024];
    let source = CapturedSource::capture(bytes.clone(), None);
    let mut docs = fixture.snapshot.documents().to_vec();
    for index in 0..32 {
        let path = format!("metadata-{index:02}.toml");
        let target = fixture.root.join(&path);
        let captured = if index == 31 {
            let tail = &bytes[..bytes.len() - TEXT.len()];
            fs::write(&target, tail).unwrap();
            CapturedSource::capture(tail.to_vec(), None)
        } else {
            if index == 0 {
                fs::write(&target, &bytes).unwrap();
            } else {
                fs::hard_link(fixture.root.join("metadata-00.toml"), &target).unwrap();
            }
            source.clone()
        };
        docs.push(metadata(&fixture, path, captured));
    }
    fixture.snapshot = Arc::new(
        Snapshot::new(
            fixture.snapshot.workspace().clone(),
            docs.clone(),
            fixture.snapshot.policy().clone(),
        )
        .unwrap(),
    );
    let response = fixture.answer();
    let peer = Peer::start(&fixture, move |_| frame(response));
    assert!(
        fixture
            .provider()
            .resolve(fixture.snapshot.clone(), &fixture.call())
            .is_ok()
    );
    peer.finish();
    let extra = "extra.toml";
    fs::write(fixture.root.join(extra), b" ").unwrap();
    docs.push(metadata(
        &fixture,
        extra.into(),
        CapturedSource::capture(vec![b' '], None),
    ));
    let excessive = Arc::new(
        Snapshot::new(
            fixture.snapshot.workspace().clone(),
            docs,
            fixture.snapshot.policy().clone(),
        )
        .unwrap(),
    );
    assert!(
        fixture
            .provider()
            .resolve(excessive, &fixture.call())
            .unwrap_err()
            .contains("workspace exceeds byte allowance")
    );
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(fixture.root.join("metadata-00.toml"))
        .unwrap();
    file.write_all(b" ").unwrap();
    assert!(
        fixture
            .provider()
            .resolve(fixture.snapshot.clone(), &fixture.call())
            .unwrap_err()
            .contains("source exceeds allowance")
    );
}

#[test]
fn exact_workspace_file_allowance_is_accepted_and_an_extra_file_is_rejected() {
    use vizzi_core::model::CapturedSource;
    let mut fixture = Fixture::new();
    let mut docs = fixture.snapshot.documents().to_vec();
    let source = CapturedSource::capture(vec![], None);
    for index in 0..8191 {
        let path = format!("empty-{index:04}.toml");
        if index == 0 {
            fs::write(fixture.root.join(&path), b"").unwrap();
        } else {
            fs::hard_link(
                fixture.root.join("empty-0000.toml"),
                fixture.root.join(&path),
            )
            .unwrap();
        }
        docs.push(metadata(&fixture, path, source.clone()));
    }
    fixture.snapshot = Arc::new(
        Snapshot::new(
            fixture.snapshot.workspace().clone(),
            docs.clone(),
            fixture.snapshot.policy().clone(),
        )
        .unwrap(),
    );
    let response = fixture.answer();
    let peer = Peer::start(&fixture, move |_| frame(response));
    assert!(
        fixture
            .provider()
            .resolve(fixture.snapshot.clone(), &fixture.call())
            .is_ok()
    );
    peer.finish();
    docs.push(metadata(&fixture, "extra.toml".into(), source));
    let excessive = Arc::new(
        Snapshot::new(
            fixture.snapshot.workspace().clone(),
            docs,
            fixture.snapshot.policy().clone(),
        )
        .unwrap(),
    );
    assert!(
        fixture
            .provider()
            .resolve(excessive, &fixture.call())
            .unwrap_err()
            .contains("workspace exceeds file allowance")
    );
}

#[test]
fn cpp_references_query_the_method_identifier_in_qualified_definitions() {
    use vizzi_core::{
        analysis::Languages,
        model::Document,
        policy::{Classification, Provenance},
    };
    for (text, name, character) in [
        (
            "struct Meter { int leaf(); };\nint Meter::leaf(){ return 1; }\n",
            "Meter::leaf",
            11,
        ),
        (
            "struct Meter { operator bool() const; };\nMeter::operator bool() const { return true; }\n",
            "Meter::operator bool",
            7,
        ),
        (
            "namespace std { struct string {}; }\nstruct Meter { operator std::string() const { return {}; } };\n",
            "operator std::string",
            15,
        ),
    ] {
        let mut fixture = Fixture::new();
        fs::remove_file(fixture.root.join("a.py")).unwrap();
        fs::write(fixture.root.join("a.cpp"), text).unwrap();
        let languages = Languages::builtin().unwrap();
        let mut parser = languages.select("cpp").unwrap().create().unwrap();
        let doc = Arc::new(
            Document::capture(
                fixture.snapshot.workspace().clone(),
                "a.cpp".into(),
                text.as_bytes(),
                vec![parser.analyze(text.as_bytes()).unwrap()],
                Classification::Assigned {
                    language: "cpp".into(),
                    provenance: Provenance::ExplicitScope { scope: ".".into() },
                },
            )
            .unwrap(),
        );
        fixture.snapshot = Arc::new(
            Snapshot::new(
                fixture.snapshot.workspace().clone(),
                vec![doc],
                fixture.snapshot.policy().clone(),
            )
            .unwrap(),
        );
        let index = Structure::new(&fixture.snapshot);
        let symbol = index
            .functions("a.cpp", "", 0)
            .unwrap()
            .items
            .into_iter()
            .find(|entry| entry.symbol.source.line == 2)
            .unwrap()
            .symbol;
        let peer = Peer::start(&fixture, move |request| {
            assert_eq!(request["method"], "references");
            assert_eq!(request["position"], json!({"line":1,"character":character}));
            frame(
                json!({"version":1,"status":"ok","session":"cpp-editor","epoch":0,"outside":0,"locations":[]}),
            )
        });
        let result = fixture.provider().references(
            fixture.snapshot.clone(),
            &symbol,
            text.find(name).unwrap(),
        );
        let request = peer.finish();
        assert!(result.is_ok(), "{result:?}; request: {request}");
    }
}

#[cfg(unix)]
#[test]
fn editor_and_native_root_spellings_can_share_one_physical_workspace() {
    let fixture = Fixture::new();
    let alias = fixture.directory.path().join("alias");
    std::os::unix::fs::symlink(&fixture.root, &alias).unwrap();
    let mut response = fixture.answer();
    response["locations"][0]["path"] = json!(alias.join("a.py"));
    let expected = alias.clone();
    let peer = Peer::start(&fixture, move |request| {
        assert_eq!(request["root"], json!(expected));
        frame(response)
    });
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(&fixture.connection).unwrap()).unwrap();
    manifest["root"] = json!(alias);
    fs::write(&fixture.connection, manifest.to_string()).unwrap();
    let result = fixture
        .provider()
        .resolve(fixture.snapshot.clone(), &fixture.call());
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(result.unwrap().locations[0].path, "a.py");
    peer.finish();
}

#[test]
fn repository_definitions_keep_one_editor_context_across_files_and_count_external_targets() {
    let mut fixture = Fixture::with_source("One.java", "class One { /* 😀 */ Target value; }");
    fs::write(fixture.root.join("Two.java"), "class Two { Target value; }").unwrap();
    let target = "class Target {}";
    fs::write(fixture.root.join("Target.java"), target).unwrap();
    fixture.recapture();
    let provider = fixture.provider();
    let mut contexts = Vec::new();
    for path in ["One.java", "Two.java"] {
        let response = json!({"version":1,"status":"ok","session":"semantic-matrix","epoch":9,"outside":0,
        "locations":[
            {"path":fixture.root.join("Target.java"),"position":{"line":0,"character":6},"text":target},
            {"path":fixture.directory.path().join("External.java"),"position":{"line":0,"character":0},"text":"class External {}"}
        ]});
        let peer = Peer::start(&fixture, move |_| frame(response));
        let source = fixture
            .snapshot
            .file_by_path(path)
            .unwrap()
            .resident_source()
            .unwrap();
        let byte = source.find("Target").unwrap();
        let answer = provider
            .repository_definition(fixture.snapshot.clone(), path, byte)
            .unwrap()
            .definitions;
        assert_eq!(answer.outside, 1);
        assert_eq!(answer.locations.len(), 1);
        assert_eq!(answer.locations[0].path, "Target.java");
        contexts.push(answer.context);
        let request = peer.finish();
        assert_eq!(request["method"], "definition");
        assert_eq!(request["path"], path);
        assert_eq!(
            request["position"],
            serde_json::to_value(vizzi::definitions::position(source, byte).unwrap()).unwrap(),
        );
    }
    assert_eq!(contexts[0], contexts[1]);
}

#[test]
fn repository_definition_reports_installed_package_origin_without_creating_a_capture() {
    let mut fixture = Fixture::with_source("caller.ts", "import { run } from 'widget'; run();");
    let package = fixture.root.join("node_modules/widget");
    fs::create_dir_all(&package).unwrap();
    fs::write(
        package.join("package.json"),
        r#"{"name":"widget","version":"1.2.3","types":"index.d.ts"}"#,
    )
    .unwrap();
    let text = "export function run(): void;";
    let path = package.join("index.d.ts");
    fs::write(&path, text).unwrap();
    fixture.recapture();
    let provider = fixture.provider();
    let response = json!({"version":1,"status":"ok","session":"matrix","epoch":0,"outside":0,
        "locations":[{"path":path,"position":{"line":0,"character":16},"text":text}]});
    let peer = Peer::start(&fixture, move |_| frame(response));
    let answer = provider
        .repository_definition(fixture.snapshot.clone(), "caller.ts", 21)
        .unwrap();
    peer.finish();
    assert!(answer.definitions.locations.is_empty());
    assert_eq!(answer.definitions.outside, 0);
    let [dependency] = answer.dependencies.as_slice() else {
        panic!("expected installed package metadata");
    };
    assert_eq!(dependency.target.column.label, "widget");
    assert_eq!(dependency.target.column.version.as_deref(), Some("1.2.3"));
    assert_eq!(dependency.target.path, "index.d.ts");
    assert!(
        provider
            .dependencies()
            .unwrap()
            .sources()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn editor_go_provider_opens_a_dependency_and_finds_its_captured_references() {
    let source = "package main\nimport \"example.test/lib\"\nfunc main() { lib.Read() }\n";
    let fixture = Fixture::with_source("main.go", source);
    let module = fixture.root.parent().unwrap().join("lib");
    fs::create_dir(&module).unwrap();
    fs::write(module.join("go.mod"), "module example.test/lib\n").unwrap();
    let target = module.join("lib.go");
    let text = "package lib\nfunc Read() {}\n";
    fs::write(&target, text).unwrap();
    let provider = fixture.provider();
    let root = fixture.root.clone();
    let index = Structure::new(&fixture.snapshot);
    let main = index
        .functions("main.go", "main", 0)
        .unwrap()
        .items
        .remove(0)
        .symbol;
    let call = index
        .outgoing(&main.id, "main.go", 0)
        .unwrap()
        .items
        .remove(0);
    let lookup = index.call(&call.id).unwrap();
    let reply = json!({"version":1,"status":"ok","session":"go-editor","epoch":1,"outside":0,
        "locations":[{"path":target,"position":{"line":1,"character":5},"text":text}]});
    let peer = Peer::start(&fixture, move |request| {
        assert_eq!(request["method"], "definition");
        assert_eq!(request["path"], "main.go");
        frame(reply)
    });
    let answer = provider.resolve(fixture.snapshot.clone(), &lookup).unwrap();
    peer.finish();
    let capture = provider
        .dependencies()
        .unwrap()
        .get(answer.locations[0].capture.as_deref().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(capture.origin.label, "example.test/lib");
    let read = capture
        .index
        .definition("lib.go", text.find("Read").unwrap())
        .unwrap();
    let peer = Peer::start(&fixture, move |request| {
        assert_eq!(request["method"], "dependency-references");
        assert_eq!(request["path"], target.to_str().unwrap());
        frame(
            json!({"version":1,"status":"ok","session":"go-editor","epoch":1,"outside":0,
            "locations":[{"path":root.join("main.go"),"position":{"line":2,"character":18},"text":source}]}),
        )
    });
    let answer = provider
        .references(
            fixture.snapshot.clone(),
            &capture.symbol(read),
            text.find("Read").unwrap(),
        )
        .unwrap();
    peer.finish();
    assert_eq!(answer.locations[0].path, "main.go");
    assert!(answer.locations[0].capture.is_none());
}
