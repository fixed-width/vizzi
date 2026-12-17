//! Project setup through the same public executable used by editor launches.
use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn report(root: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .current_dir(root)
        .args(["init", "--json"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn inventory_precedes_indexing_and_previews_only_selected_changes() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    for (path, text) in [
        ("src/main.rs", "fn main() {}"),
        ("src/app.py", "pass"),
        (".venv/lib/site-packages/external.py", "pass"),
        ("pkg/generated/output.ts", "export {}"),
        ("vendor/read.rb", "# docs"),
        ("pkg/node_modules/lib/x.ts", ""),
        ("target/out.rs", ""),
        ("native/header.h", "void task();"),
        ("README.md", "# README"),
    ] {
        let file = dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("src"), dir.join("linked")).unwrap();
    let cache = dir.join("should-not-be-created");
    let setup = report(
        dir,
        &["--cache", cache.to_str().unwrap(), "--exclude", ".venv"],
    );
    assert_eq!(setup["inventory"]["files"], 6);
    assert_eq!(setup["inventory"]["languages"]["python"]["files"], 2);
    assert_eq!(setup["inventory"]["languages"]["python"]["bytes"], 8);
    assert_eq!(setup["inventory"]["languages"]["rust"]["files"], 1);
    assert_eq!(
        setup["inventory"]["suggestions"].as_array().unwrap().len(),
        3
    );
    assert_eq!(setup["preview"]["files"], 5);
    assert!(setup["preview"]["toml"].as_str().unwrap().contains(".venv"));
    assert!(
        !setup["preview"]["toml"]
            .as_str()
            .unwrap()
            .contains("vendor")
    );
    assert!(!dir.join("vizzi.toml").exists());
    assert!(!cache.exists());
}

#[test]
fn setup_preserves_existing_configuration_and_is_repeatable() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    fs::create_dir(dir.join("vendor")).unwrap();
    fs::write(dir.join("vendor/demo.go"), "package demo").unwrap();
    fs::write(dir.join("app.py"), "pass").unwrap();
    let file = dir.join("settings.toml");
    fs::write(&file,"# owner\nsource.exclude = ['old'] # retained\n[limits]\nworkers = 2\n[language-servers.pyright]\nexecutable = './missing-pyright'\n").unwrap();
    let first = report(
        dir,
        &[
            "--config",
            "settings.toml",
            "--exclude",
            "vendor",
            "--write",
        ],
    );
    assert_eq!(first["saved"], true);
    assert_eq!(first["providers"][0]["id"], "pyright");
    assert_eq!(first["providers"][0]["status"], "missing-configured");
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("# owner") && text.contains("# retained"));
    let doc: toml::Table = toml::from_str(&text).unwrap();
    assert_eq!(doc["limits"]["workers"].as_integer(), Some(2));
    assert_eq!(doc["source"]["exclude"].as_array().unwrap().len(), 2);
    let again = report(dir, &["--config", "settings.toml"]);
    assert_eq!(again["inventory"]["files"], 1);
    assert_eq!(again["preview"]["toml"], "");
    assert_eq!(
        again["inventory"]["suggestions"].as_array().unwrap().len(),
        0
    );
    assert_eq!(text, fs::read_to_string(&file).unwrap());
}

#[cfg(unix)]
#[test]
fn setup_finds_every_provider_without_executing_a_launcher() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let tools = tempfile::tempdir().unwrap();
    let project = root.path();
    for suffix in [
        "py", "c", "cpp", "go", "cs", "js", "rb", "rs", "ts", "tsx", "java",
    ] {
        fs::write(
            project.join(format!("sample.{suffix}")),
            "ignored by inventory",
        )
        .unwrap();
    }
    let servers = [
        ("pyright", "pyright-langserver"),
        ("clangd", "clangd"),
        ("gopls", "gopls"),
        ("ruby-lsp", "ruby-lsp"),
        ("rust-analyzer", "rust-analyzer"),
        ("typescript", "tsc"),
        ("csharp-ls", "csharp-ls"),
        ("jdtls", "jdtls"),
    ];
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vizzi"));
    cmd.current_dir(project)
        .args(["init", "--json", "--write"])
        .env("PATH", tools.path());
    let mut launch = Command::new(env!("CARGO_BIN_EXE_vizzi"));
    launch
        .current_dir(project)
        .args(["init", "--json", "--java-source-root", "."])
        .env("PATH", tools.path());
    for (key, command) in servers {
        let path = tools.path().join(command);
        fs::write(&path, "#!/bin/sh\necho unexpected > ran-tool\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        cmd.args(["--enable", key]);
        let flag = if key == "typescript" {
            "typescript-server"
        } else {
            key
        };
        launch.arg(format!("--{flag}")).arg(command);
    }
    let output = launch.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let configured: Value = serde_json::from_slice(&output.stdout).unwrap();
    let providers = configured["providers"].as_array().unwrap();
    assert_eq!(providers.len(), servers.len());
    assert!(
        providers
            .iter()
            .all(|provider| provider["status"] == "configured")
    );
    assert!(
        !configured["preview"]["toml"]
            .as_str()
            .unwrap()
            .contains("language-servers")
    );
    let output = cmd.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["providers"].as_array().unwrap().len(), 8);
    assert_eq!(result["inventory"]["files"], 11);
    for (id, hint) in [
        ("gopls", "go was not found"),
        ("ruby-lsp", "ruby was not found"),
        ("rust-analyzer", "cargo was not found"),
        ("csharp-ls", "dotnet was not found"),
        ("jdtls", "java was not found"),
        ("typescript", "TypeScript 7"),
    ] {
        assert!(provider_note(&result, id).contains(hint));
    }
    let text = fs::read_to_string(project.join("vizzi.toml")).unwrap();
    assert_eq!(text, result["preview"]["toml"].as_str().unwrap());
    let doc: toml::Table = toml::from_str(&text).unwrap();
    for (key, command) in servers {
        assert_eq!(
            doc["language-servers"][key]["executable"].as_str(),
            Some(command)
        );
    }
    assert!(!project.join("ran-tool").exists());
}

fn provider_note<'a>(data: &'a Value, id: &str) -> &'a str {
    let provider = data["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == id)
        .unwrap();
    provider["note"].as_str().unwrap()
}

#[test]
fn project_hints_follow_selected_source_and_configured_inputs() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    for suffix in ["go", "cs", "rs", "py", "cpp"] {
        fs::write(dir.join(format!("main.{suffix}")), "").unwrap();
    }
    let bare = report(dir, &[]);
    let checks = [
        ("rust-analyzer", "No Cargo.toml"),
        ("gopls", "No go.mod"),
        ("csharp-ls", "No C# project"),
    ];
    for (id, hint) in checks {
        assert!(provider_note(&bare, id).contains(hint));
    }
    assert!(provider_note(&bare, "pyright").is_empty());
    for file in ["go.mod", "Cargo.toml", "sample.csproj"] {
        fs::write(dir.join(file), "").unwrap();
    }
    let args = [
        "--pyright",
        "pyright-langserver",
        "--python-path",
        "./missing-interpreter",
        "--clangd",
        "clangd",
        "--compile-commands",
        "configured.json",
    ];
    let project = report(dir, &args);
    for (id, hint) in checks {
        assert!(!provider_note(&project, id).contains(hint));
    }
    assert!(provider_note(&project, "pyright").contains("interpreter is missing"));
    assert!(provider_note(&project, "clangd").contains("database is missing"));
    fs::write(dir.join("configured.json"), "[]").unwrap();
    assert!(provider_note(&report(dir, &args), "clangd").is_empty());
    fs::remove_file(dir.join("sample.csproj")).unwrap();
    for name in ["sample.sln", "sample.slnx"] {
        let solution = dir.join(name);
        fs::write(&solution, "").unwrap();
        let selected = report(dir, &[]);
        assert!(!provider_note(&selected, "csharp-ls").contains("No C# project"));
        let excluded = report(dir, &["--exclude-source", name]);
        assert!(provider_note(&excluded, "csharp-ls").contains("No C# project"));
        fs::remove_file(solution).unwrap();
    }
}

#[test]
fn setup_respects_untrusted_config_and_editor_ownership() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("vizzi.toml");
    let existing =
        "# user's file\n[language-servers.pyright]\nexecutable='unselected-private-path'\n";
    fs::write(&path, existing).unwrap();
    fs::write(root.path().join("entry.py"), "pass").unwrap();
    let skipped = report(root.path(), &[]);
    assert!(skipped["blocked"].is_string());
    assert!(!skipped.to_string().contains("unselected-private-path"));
    let editor = report(
        root.path(),
        &[
            "--config",
            "vizzi.toml",
            "--vscode-connection",
            "private-connection-file",
        ],
    );
    assert_eq!(editor["providers"][0]["status"], "editor");
    assert!(!editor.to_string().contains("private-connection-file"));
    let failed = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .current_dir(root.path())
        .args([
            "init",
            "--config",
            "vizzi.toml",
            "--vscode-connection",
            "private-connection-file",
            "--enable",
            "pyright",
            "--write",
        ])
        .output()
        .unwrap();
    assert!(!failed.status.success());
    assert_eq!(fs::read_to_string(path).unwrap(), existing);
}

#[test]
fn setup_distinguishes_source_sizes_and_top_level_folders() {
    let root = tempfile::tempdir().unwrap();
    for (name, len) in [
        ("app/dist/file.ts", 256 * 1024),
        ("py/site-packages/n.py", 256 * 1024 + 1),
        ("lib/sub/build/f.cc", 32),
        ("vendor/gen/main.go", 45),
    ] {
        let path = root.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![b'x'; len]).unwrap();
    }
    let data = report(
        root.path(),
        &["--exclude", "app/dist", "--exclude", "lib/sub/build"],
    );
    let inventory = &data["inventory"];
    assert_eq!(inventory["oversized"], 1);
    assert_eq!(inventory["max_kib"], 257);
    assert_eq!(inventory["largest"][0]["path"], "py");
    assert_eq!(inventory["suggestions"][0]["path"], "py/site-packages");
    assert_eq!(inventory["suggestions"][2]["path"], "vendor");
    assert_eq!(inventory["suggestions"].as_array().unwrap().len(), 4);
    assert_eq!(data["preview"]["files"], 2);
    assert_eq!(data["preview"]["bytes"], 256 * 1024 + 1 + 45);
    fs::write(root.path().join("large.rb"), vec![b'x'; 300 * 1024]).unwrap();
    let larger = report(root.path(), &[]);
    assert_eq!(larger["inventory"]["oversized"], 2);
    assert_eq!(larger["inventory"]["max_kib"], 300);
}

#[test]
fn clangd_diagnostics_recognize_both_project_inputs_without_parsing_them() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("main.c"), "").unwrap();
    fs::write(root.path().join("lib.cpp"), "").unwrap();
    let missing = || {
        let data = report(root.path(), &[]);
        let provider = &data["providers"][0];
        assert_eq!(provider["id"], "clangd");
        provider["note"]
            .as_str()
            .unwrap()
            .contains("No compilation")
    };
    assert!(missing());
    for file in ["compile_flags.txt", "compile_commands.json"] {
        let path = root.path().join(file);
        fs::write(&path, [0xff]).unwrap();
        assert!(!missing());
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn setup_does_not_write_project_relative_choices_to_a_different_configured_root() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vizzi.toml");
    let source = "workspace.root='.'\n";
    fs::write(&path, source).unwrap();
    fs::create_dir_all(dir.path().join("nested/vendor")).unwrap();
    fs::write(dir.path().join("nested/vendor/test.py"), "pass").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .current_dir(dir.path())
        .args([
            "init",
            "--config",
            "vizzi.toml",
            "--root",
            "nested",
            "--exclude",
            "vendor",
            "--write",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[test]
fn init_uses_the_explicit_directory_for_discovery_before_any_write() {
    let launch = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    fs::write(launch.path().join("vizzi.toml"), "bad launch config").unwrap();
    fs::write(project.path().join("one.py"), "pass").unwrap();
    fs::write(project.path().join("vizzi.toml"), "limits.workers = 2").unwrap();
    let data = report(launch.path(), &["--root", project.path().to_str().unwrap()]);
    assert_eq!(data["inventory"]["files"], 1);
    let skipped = data["launch"]["skipped"][0].as_str().unwrap();
    assert_eq!(
        Path::new(skipped),
        project.path().canonicalize().unwrap().join("vizzi.toml")
    );
    assert!(data["blocked"].is_string());
}

#[cfg(unix)]
#[test]
fn setup_declines_local_launchers_and_unknown_suggestions() {
    use std::os::unix::fs::PermissionsExt;
    let project = tempfile::tempdir().unwrap();
    let path = project.path();
    fs::write(path.join("main.py"), "pass").unwrap();
    let launcher = path.join("pyright-langserver");
    fs::write(&launcher, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_vizzi"));
    command
        .current_dir(path)
        .env("PATH", path)
        .args(["init", "--json"]);
    let result: Value = serde_json::from_slice(&command.output().unwrap().stdout).unwrap();
    assert_eq!(result["providers"][0]["status"], "local");
    for args in [["--enable", "pyright"], ["--exclude", "main.py"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
            .current_dir(path)
            .env("PATH", path)
            .args(["init", "--write"])
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(!path.join("vizzi.toml").exists());
    }
}

#[cfg(unix)]
#[test]
fn setup_reports_denied_subtrees_without_losing_accessible_files() {
    use std::os::unix::fs::PermissionsExt;
    let project = tempfile::tempdir().unwrap();
    let path = project.path();
    fs::write(path.join("main.rb"), "").unwrap();
    let private = path.join("private");
    fs::create_dir(&private).unwrap();
    fs::write(private.join("hidden.py"), "").unwrap();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o000)).unwrap();
    let denied = fs::read_dir(&private).is_err();
    let result = report(path, &[]);
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
    if denied {
        assert_eq!(result["inventory"]["denied"]["count"], 1);
        assert_eq!(result["inventory"]["files"], 1);
    }
    assert_eq!(report(path, &[])["inventory"]["files"], 2);
}

#[cfg(target_os = "linux")]
#[test]
fn interactive_init_does_not_choose_config_trust() {
    use std::{io::Write, process::Stdio};
    let project = tempfile::tempdir().unwrap();
    let settings = tempfile::tempdir().unwrap();
    let dir = project.path();
    fs::write(dir.join("vizzi.toml"), "limits.workers = 2\n").unwrap();
    let decision = || {
        let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
            .current_dir(dir)
            .env("XDG_CONFIG_HOME", settings.path())
            .args(["trust", "--status"])
            .output()
            .unwrap();
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["decision"].clone()
    };
    assert_eq!(decision(), "undecided");
    // util-linux script supplies a terminal on all three streams.
    let mut child = Command::new("script")
        .current_dir(dir)
        .env("XDG_CONFIG_HOME", settings.path())
        .env("VIZZI_TEST_BIN", env!("CARGO_BIN_EXE_vizzi"))
        .env("SHELL", "/bin/sh")
        .args(["-qec", r#"exec "$VIZZI_TEST_BIN" init"#, "/dev/null"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"\n").unwrap();
    let result = child.wait_with_output().unwrap();
    let output = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success(), "{output}");
    assert_eq!(decision(), "undecided", "{output}");
    assert!(
        output.contains("Skipped") && !output.contains("Trust the config"),
        "{output}"
    );
}

#[test]
fn saving_exclusions_validates_with_launch_overrides_without_persisting_them() {
    let project = tempfile::tempdir().unwrap();
    let dir = project.path();
    fs::create_dir(dir.join("vendor")).unwrap();
    fs::write(dir.join("vendor/main.py"), "pass").unwrap();
    let path = dir.join("settings.toml");
    let config = "language-servers.pyright.python-path = 'python'\nlanguage-servers.clangd.compile-commands = 'commands.json'\n";
    for overrides in [
        &["--pyright", "pyright-langserver", "--clangd", "clangd"][..],
        &["--vscode-connection", "editor.json"][..],
    ] {
        fs::write(&path, config).unwrap();
        let args = [
            &[
                "--config",
                "settings.toml",
                "--exclude",
                "vendor",
                "--write",
            ][..],
            overrides,
        ]
        .concat();
        let data = report(dir, &args);
        assert_eq!(data["saved"], true);
        let edited: toml::Table = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(edited["source"]["exclude"][0].as_str(), Some("vendor"));
        let original: toml::Table = toml::from_str(config).unwrap();
        assert_eq!(edited["language-servers"], original["language-servers"]);
    }
}

// APFS rejects the directory name required for this regression.
#[cfg(target_os = "linux")]
#[test]
fn setup_json_displays_non_utf8_paths_and_saves_to_the_native_destination() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let parent = tempfile::tempdir().unwrap();
    let dir = parent.path().join(OsStr::from_bytes(b"folder-\xff"));
    fs::create_dir(&dir).unwrap();
    let data = report(&dir, &["--write"]);
    let root = dir.canonicalize().unwrap();
    assert_eq!(data["launch"]["root"], root.to_string_lossy().as_ref());
    assert_eq!(
        data["destination"],
        root.join("vizzi.toml").to_string_lossy().as_ref()
    );
    assert!(dir.join("vizzi.toml").is_file());
    assert_eq!(
        report(&dir, &[])["launch"]["skipped"][0],
        data["destination"]
    );
    assert_eq!(
        report(&dir, &["--config", "vizzi.toml"])["launch"]["selected"],
        data["destination"]
    );
}

#[cfg(unix)]
#[test]
fn provider_inputs_use_the_project_root_even_when_launched_from_elsewhere() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(project.join(".venv/bin")).unwrap();
    fs::create_dir_all(project.join("build")).unwrap();
    fs::write(project.join("main.py"), "pass").unwrap();
    fs::write(project.join("main.cpp"), "").unwrap();
    let interpreter = project.join(".venv/bin/python");
    fs::write(&interpreter, "").unwrap();
    fs::set_permissions(&interpreter, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(project.join("build/commands.json"), "[]").unwrap();
    let args = [
        "--root",
        "project",
        "--pyright",
        "pyright-langserver",
        "--python-path",
        ".venv/bin/python",
        "--clangd",
        "clangd",
        "--compile-commands",
        "build/commands.json",
    ];
    let data = report(dir.path(), &args);
    assert_eq!(provider_note(&data, "pyright"), "");
    assert_eq!(provider_note(&data, "clangd"), "");
    for folder in [".venv", "build"] {
        fs::rename(project.join(folder), dir.path().join(folder)).unwrap();
    }
    let missing = report(dir.path(), &args);
    assert!(provider_note(&missing, "pyright").contains("interpreter is missing"));
    assert!(provider_note(&missing, "clangd").contains("database is missing"));
    let bare = report(
        dir.path(),
        &[
            "--root",
            "project",
            "--pyright",
            "pyright-langserver",
            "--python-path",
            "sh",
        ],
    );
    assert_eq!(provider_note(&bare, "pyright"), "");
}

#[test]
fn selected_solution_must_be_in_the_inventory_even_when_other_projects_exist() {
    let project = tempfile::tempdir().unwrap();
    let dir = project.path();
    fs::write(dir.join("other.csproj"), "").unwrap();
    fs::write(dir.join("main.cs"), "").unwrap();
    let args = [
        "--csharp-ls",
        "csharp-ls",
        "--csharp-solution",
        "chosen.slnx",
    ];
    let missing = |data: &Value| provider_note(data, "csharp-ls").contains("chosen.slnx");
    assert!(missing(&report(dir, &args)));
    fs::write(dir.join("chosen.slnx"), "").unwrap();
    assert!(!missing(&report(dir, &args)));
    let excluded = [&args[..], &["--exclude-source", "chosen.slnx"]].concat();
    assert!(missing(&report(dir, &excluded)));
}

#[test]
fn java_reports_unavailable_configured_libraries_relative_to_the_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("Main.java"), "").unwrap();
    fs::write(project.join("first.jar"), "unparsed").unwrap();
    fs::write(dir.path().join("second.jar"), "elsewhere").unwrap();
    let args = [
        "--root",
        "project",
        "--jdtls",
        "jdtls",
        "--java-library",
        "first.jar",
        "--java-library",
        "second.jar",
    ];
    let missing = report(dir.path(), &args);
    let note = provider_note(&missing, "jdtls");
    assert!(
        note.contains("second.jar") && !note.contains("first.jar"),
        "{note}"
    );
    fs::write(project.join("second.jar"), "unparsed").unwrap();
    let ready = report(dir.path(), &args);
    assert!(!provider_note(&ready, "jdtls").contains(".jar"));
    fs::create_dir(project.join("folder.jar")).unwrap();
    fs::write(project.join("wrong.zip"), "unparsed").unwrap();
    let invalid = [
        &args[..],
        &[
            "--java-library",
            "folder.jar",
            "--java-library",
            "wrong.zip",
        ],
    ]
    .concat();
    let data = report(dir.path(), &invalid);
    let note = provider_note(&data, "jdtls");
    assert!(
        note.contains("folder.jar") && note.contains("wrong.zip"),
        "{note}"
    );
}

#[test]
fn resource_advice_tracks_selected_source_and_keeps_browse_json_resident() {
    let project = tempfile::tempdir().unwrap();
    let dir = project.path();
    fs::create_dir(dir.join("vendor")).unwrap();
    fs::write(dir.join("main.py"), vec![b' '; 524288]).unwrap();
    fs::write(dir.join("Cargo.toml"), "x").unwrap();
    fs::write(dir.join("data.json"), vec![b' '; 1_048_576]).unwrap();
    fs::write(dir.join("vendor/lib.rs"), vec![b' '; 524288]).unwrap();
    fs::write(dir.join("vendor/README.md"), "hello").unwrap();
    let cache = tempfile::tempdir().unwrap();
    let path = cache.path().join("not-created/cache");
    let inspect = |args: &[&str]| {
        report(
            dir,
            &[&["--cache", path.to_str().unwrap()][..], args].concat(),
        )
    };
    let initial = inspect(&[]);
    assert_eq!(initial["launch"]["workers_origin"], "automatic");
    assert_eq!(
        initial["launch"]["workers"],
        std::thread::available_parallelism().map_or(4, |n| n.get().min(4))
    );
    assert_eq!(initial["preview"]["resources"]["source_bytes"], 1_048_582);
    assert_eq!(initial["preview"]["resources"]["spool_mib"], 3);
    assert_eq!(initial["preview"]["resources"]["storage_mib"], 6);
    assert!(
        !initial["preview"]["toml"]
            .as_str()
            .unwrap()
            .contains("limits")
    );
    let reduced = inspect(&["--exclude", "vendor", "--use-source-spool"]);
    assert_eq!(reduced["preview"]["resources"]["source_bytes"], 524289);
    assert_eq!(reduced["preview"]["resources"]["spool_mib"], 2);
    assert_eq!(reduced["preview"]["resources"]["storage_mib"], 4);
    let toml: toml::Table = toml::from_str(reduced["preview"]["toml"].as_str().unwrap()).unwrap();
    assert_eq!(toml["limits"]["source-spool-mib"].as_integer(), Some(2));
    assert!(!dir.join("vizzi.toml").exists());
    assert!(!path.exists());
}

#[test]
fn setup_keeps_explicit_limits_including_zero_and_shows_their_origin() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let file = dir.join("settings.toml");
    let original = "limits = { workers = 4, source-spool-mib = 0 } # mine\n";
    fs::write(&file, original).unwrap();
    fs::write(dir.join("lib.rs"), "fn example() {}").unwrap();
    let flags = ["--config", "settings.toml"];
    let configured = report(dir, &flags);
    assert_eq!(configured["launch"]["workers_origin"], "config");
    assert_eq!(configured["launch"]["workers"], 4);
    assert_eq!(configured["launch"]["spool_origin"], "config");
    assert_eq!(configured["preview"]["resources"]["spool"], "configured");
    let explicit = report(
        dir,
        &[
            "--config",
            "settings.toml",
            "--workers",
            "6",
            "--source-spool-mib",
            "33",
        ],
    );
    assert_eq!(explicit["launch"]["workers_origin"], "command-line");
    assert_eq!(explicit["launch"]["workers"], 6);
    assert_eq!(explicit["launch"]["spool_origin"], "command-line");
    assert_eq!(explicit["launch"]["source_spool_mib"], 33);
    for args in [flags, ["--source-spool-mib", "0"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
            .current_dir(dir)
            .arg("init")
            .args(args)
            .args(["--use-source-spool", "--write"])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("explicit source spool"));
    }
    assert_eq!(fs::read_to_string(file).unwrap(), original);
    assert!(!dir.join("vizzi.toml").exists());
}

#[test]
fn setup_saves_the_previewed_capacity_and_keeps_analysis_limits_and_comments() {
    let parent = tempfile::tempdir().unwrap();
    let dir = parent.path().join("source");
    fs::create_dir_all(dir.join("vendor")).unwrap();
    fs::write(dir.join("vendor/file.java"), vec![b' '; 768 * 1024 + 1]).unwrap();
    fs::write(dir.join("main.ts"), vec![b' '; 768 * 1024]).unwrap();
    fs::write(dir.join("run.rb"), vec![b' '; 768 * 1024 + 1]).unwrap();
    let file = dir.join("settings.toml");
    let args = ["--config", "settings.toml"];
    for settings in [
        "limits = { workers = 3, analysis-input-mib = 1, } # keep",
        "limits.workers = 3 # keep\nlimits.analysis-input-mib = 1",
        "[limits]\nworkers = 3 # keep\nanalysis-input-mib = 1",
    ] {
        fs::write(&file, format!("storage.cache = '../cache'\n{settings}\n")).unwrap();
        let before = report(&dir, &args);
        assert_eq!(before["preview"]["resources"]["over_input_limit"], 2);
        let options = [
            "--config",
            "settings.toml",
            "--use-source-spool",
            "--exclude",
            "vendor",
        ];
        let preview = report(&dir, &options);
        assert_eq!(preview["preview"]["resources"]["assigned"], 2);
        assert_eq!(preview["preview"]["resources"]["over_input_limit"], 1);
        assert_eq!(preview["preview"]["resources"]["spool_mib"], 4);
        let saved = report(&dir, &[&options[..], &["--write"]].concat());
        assert_eq!(saved["preview"]["toml"], preview["preview"]["toml"]);
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("# keep"));
        let parsed: toml::Table = toml::from_str(&text).unwrap();
        assert_eq!(parsed["limits"]["workers"].as_integer(), Some(3));
        assert_eq!(parsed["limits"]["source-spool-mib"].as_integer(), Some(4));
        assert_eq!(parsed["limits"]["analysis-input-mib"].as_integer(), Some(1));
        assert_eq!(parsed["source"]["exclude"][0].as_str(), Some("vendor"));
        let again = report(&dir, &args);
        assert_eq!(again["preview"]["resources"]["spool"], "configured");
        assert_eq!(again["preview"]["toml"], "");
        assert!(!parent.path().join("cache").exists());
    }
}

#[test]
fn an_unusable_cache_does_not_prevent_setup_or_offer_backing() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("file.go"), "package main").unwrap();
    let data = report(dir.path(), &["--cache", "internal"]);
    assert_eq!(data["inventory"]["files"], 1);
    assert_eq!(data["preview"]["resources"]["spool"], "unknown-disk");
    assert!(data["preview"]["resources"]["disk_bytes"].is_null());
    assert!(!dir.path().join("internal").exists());
}

#[test]
fn suggested_workers_follow_assigned_files_and_never_suggest_zero() {
    let project = tempfile::tempdir().unwrap();
    let dir = project.path();
    fs::create_dir(dir.join("generated")).unwrap();
    fs::write(dir.join("generated/server.cs"), "class Server {}").unwrap();
    fs::write(dir.join("unassigned.h"), "int run();").unwrap();
    fs::write(dir.join("README.md"), "Example").unwrap();
    let data = report(dir, &["--workers", "5"]);
    let advice = &data["preview"]["resources"];
    assert_eq!(advice["recommended_workers"], 1);
    assert_eq!(data["launch"]["workers"], 5);
    let reduced = report(dir, &["--workers", "5", "--exclude", "generated"]);
    let advice = &reduced["preview"]["resources"];
    assert_eq!(advice["assigned"], 0);
    assert!(advice["recommended_workers"].is_null());
    assert_eq!(reduced["launch"]["workers"], 5);
    assert!(
        !reduced["preview"]["toml"]
            .as_str()
            .unwrap()
            .contains("workers")
    );
}

#[test]
fn spool_save_checks_the_source_policy_that_will_survive_relaunch() {
    let parent = tempfile::tempdir().unwrap();
    let dir = parent.path().join("source");
    fs::create_dir_all(dir.join("vendor")).unwrap();
    fs::write(dir.join("main.rs"), "fn main() {}").unwrap();
    fs::write(dir.join("vendor/out.go"), vec![b' '; 4 * 1024 * 1024]).unwrap();
    fs::write(dir.join("vendor/input.cpp"), vec![b' '; 2 * 1024 * 1024]).unwrap();
    let file = dir.join("vizzi.toml");
    for filter in ["--exclude-source", "--c-family-root"] {
        let existing = if filter == "--c-family-root" {
            "source.exclude = ['vendor/out.go'] # retained\n"
        } else {
            ""
        };
        let mut init = Command::new(env!("CARGO_BIN_EXE_vizzi"));
        init.current_dir(&dir).args([
            "init",
            "--cache",
            "../cache",
            "--use-source-spool",
            "--write",
        ]);
        if existing.is_empty() {
            init.args([filter, "vendor"]);
        } else {
            fs::write(&file, existing).unwrap();
            init.args(["--config", "vizzi.toml", filter, "src"]);
        }
        let result = init.output().unwrap();
        assert!(
            !result.status.success(),
            "{filter} left a larger source tree on relaunch"
        );
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(
            error.contains("temporary") && error.contains("source.exclude"),
            "{error}"
        );
        if existing.is_empty() {
            assert!(!file.exists());
        } else {
            assert_eq!(fs::read_to_string(&file).unwrap(), existing);
        }
    }
    // Excluding the whole folder in the file makes both policies fit.
    fs::write(dir.join("vendor/keep.py"), "pass").unwrap();
    let data = report(
        &dir,
        &[
            "--config",
            "vizzi.toml",
            "--cache",
            "../cache",
            "--exclude-source",
            "vendor/input.cpp",
            "--exclude",
            "vendor",
            "--use-source-spool",
            "--write",
        ],
    );
    assert_eq!(data["saved"], true);
    let run = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .current_dir(&dir)
        .args(["--config", "vizzi.toml", "--cache", "../cache", "--once"])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
fn a_temporary_filter_can_save_if_the_same_capacity_still_fits() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    fs::write(root.path().join("entry.py"), "pass").unwrap();
    fs::write(root.path().join("extra.rb"), "puts 1").unwrap();
    let result = report(
        root.path(),
        &[
            "--cache",
            cache.path().to_str().unwrap(),
            "--exclude-source",
            "extra.rb",
            "--use-source-spool",
            "--write",
        ],
    );
    assert_eq!(result["saved"], true);
    let config = fs::read_to_string(root.path().join("vizzi.toml")).unwrap();
    assert!(!config.contains("extra.rb"));
    assert_eq!(result["preview"]["resources"]["spool_mib"], 1);
}
