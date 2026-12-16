//! Launch defaults are exercised in isolated child environments, without global mutation.
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

struct Fixture {
    directory: tempfile::TempDir,
    source: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source");
        fs::create_dir(&source).unwrap();
        fs::create_dir(directory.path().join("home")).unwrap();
        fs::write(source.join("example.py"), "def example(): return 1\n").unwrap();
        Self { directory, source }
    }
    fn command(&self, cwd: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vizzi"));
        command
            .current_dir(cwd)
            .args(["--once", "--workers", "1"])
            .env("HOME", self.directory.path().join("home"))
            .env("XDG_CACHE_HOME", self.directory.path().join("system-cache"));
        command
    }
    fn status(&self, command: &mut Command, root: &Path) -> Value {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let status: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            status["name"],
            root.canonicalize().unwrap().to_string_lossy().as_ref()
        );
        assert_eq!(status["measurements"]["files"], 1);
        status
    }
}

#[test]
fn omitted_root_uses_the_process_current_directory() {
    let fixture = Fixture::new();
    let cache = fixture.directory.path().join("manual-cache");
    fixture.status(
        fixture.command(&fixture.source).arg("--cache").arg(&cache),
        &fixture.source,
    );
    assert_eq!(fs::read_dir(&cache).unwrap().count(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn a_relative_launcher_under_a_non_utf8_config_directory_allows_startup() {
    use std::{
        ffi::OsStr,
        os::unix::{ffi::OsStrExt, fs::symlink},
    };
    let fixture = Fixture::new();
    let directory = fixture
        .directory
        .path()
        .join(OsStr::from_bytes(b"config-\xff"));
    fs::create_dir_all(directory.join("bin")).unwrap();
    symlink("/bin/sh", directory.join("bin/tsgo")).unwrap();
    fs::write(
        directory.join("vizzi.toml"),
        "[language-servers]\ntypescript.executable = './bin/tsgo'\n",
    )
    .unwrap();
    fixture.status(
        fixture
            .command(&directory)
            .args(["--config", "vizzi.toml", "--root"])
            .arg(&fixture.source)
            .arg("--cache")
            .arg(fixture.directory.path().join("index")),
        &fixture.source,
    );
}

#[test]
fn explicit_relative_root_and_cache_override_defaults() {
    let fixture = Fixture::new();
    fixture.status(
        fixture.command(fixture.directory.path()).args([
            "--root",
            "source",
            "--cache",
            "manual-cache",
        ]),
        &fixture.source,
    );
    assert_eq!(
        fs::read_dir(fixture.directory.path().join("manual-cache"))
            .unwrap()
            .count(),
        1
    );
    assert!(!fixture.directory.path().join("system-cache").exists());
}

#[test]
fn the_state_file_must_be_outside_the_source_root_and_cache() {
    let fixture = Fixture::new();
    let cache = fixture.directory.path().join("cache");
    fixture.status(
        fixture.command(fixture.directory.path()).args([
            "--root",
            "source",
            "--cache",
            "cache",
            "--state-file",
            "state.json",
        ]),
        &fixture.source,
    );
    for state in [fixture.source.join("state.json"), cache.join("state.json")] {
        let output = fixture
            .command(&fixture.source)
            .arg("--cache")
            .arg(&cache)
            .arg("--state-file")
            .arg(state)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("must be outside"), "{error}");
    }
}

#[test]
fn help_describes_optional_paths_without_creating_cache_data() {
    let fixture = Fixture::new();
    let output = fixture
        .command(&fixture.source)
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("[--root DIR]"));
    assert!(text.contains("[--cache DIR]"));
    assert!(text.contains("--state-file FILE"));
    assert!(text.contains("--matrix-cache-file FILE"));
    assert!(text.contains("--version"));
    assert!(text.contains("current directory"));
    let (_, language_options) = text.split_once("--ruby-lsp EXECUTABLE").unwrap();
    let (ruby, typescript) = language_options
        .split_once("--typescript-server EXECUTABLE")
        .unwrap();
    let (typescript, _) = typescript.split_once("--clangd EXECUTABLE").unwrap();
    assert!(ruby.contains("Uses local gems"));
    assert!(!typescript.contains("gems"));
    assert!(!fixture.directory.path().join("system-cache").exists());
}

#[test]
fn a_matrix_request_writes_the_configured_cache_file() {
    let fixture = Fixture::new();
    let base = fixture.directory.path();
    fs::write(
        fixture.source.join("example.py"),
        "from .target import value\n",
    )
    .unwrap();
    fs::write(fixture.source.join("target.py"), "value = 1\n").unwrap();
    let config = base.join("launch/settings.toml");
    fs::create_dir(config.parent().unwrap()).unwrap();
    fs::write(
        &config,
        "workspace.root = '../source'\nstorage.cache = '../index'\nstorage.matrix-cache-file = 'matrix.json'\n",
    )
    .unwrap();
    let run = |extra: &[&str]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_vizzi"))
            .current_dir(base)
            .args(["--stdio", "--workers", "1", "--config"])
            .arg(&config)
            .args(extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut request = |uri: &str| {
            writeln!(input, "{}", serde_json::json!({"id": 1, "uri": uri})).unwrap();
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            let reply: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(reply["status"], 200, "{reply}");
            serde_json::from_str::<Value>(reply["body"].as_str().unwrap()).unwrap()
        };
        let status = request("/api/status");
        let snapshot = status["snapshot"].as_str().unwrap();
        request(&format!("/api/dependency-matrix?snapshot={snapshot}"));
        drop(input);
        assert!(child.wait().unwrap().success());
    };
    run(&[]);
    assert!(base.join("launch/matrix.json").is_file());
    run(&["--matrix-cache-file", "override.json"]);
    assert!(base.join("override.json").is_file());
    let override_path = base.join("override.json");
    let valid = fs::read_to_string(&override_path).unwrap();
    fs::write(&override_path, &valid[..valid.len() / 2]).unwrap();
    run(&["--matrix-cache-file", "override.json"]);
    assert_eq!(fs::read_to_string(&override_path).unwrap(), valid);

    let other_path = base.join("other.json");
    fs::write(&other_path, "{}").unwrap();
    run(&["--matrix-cache-file", "other.json"]);
    assert_eq!(fs::read_to_string(other_path).unwrap(), "{}");

    fs::write(
        &config,
        "workspace.root = '../source'\nstorage.cache = '../index'\n",
    )
    .unwrap();
    run(&[]);
    assert!(base.join("index/dependency-matrix.json").is_file());
}

#[test]
fn matrix_cache_rejects_source_and_state_paths() {
    let fixture = Fixture::new();
    let base = fixture.directory.path();
    for (file, expected) in [
        (fixture.source.join("matrix.json"), "must be outside"),
        (base.join("state.json"), "must use separate paths"),
    ] {
        let output = fixture
            .command(&fixture.source)
            .arg("--matrix-cache-file")
            .arg(file)
            .arg("--state-file")
            .arg(base.join("state.json"))
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn version_prints_the_embedded_build_version_without_loading_configuration() {
    let fixture = Fixture::new();
    let output = fixture
        .command(&fixture.source)
        .args(["--config", "missing.toml", "--version"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let version = env!("VIZZI_VERSION");
    assert_eq!(output.stdout, format!("vizzi {version}\n").as_bytes());
    assert!(output.stderr.is_empty());
    assert!(!fixture.directory.path().join("system-cache").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn bare_launch_uses_xdg_cache_and_reuses_a_stable_workspace_directory() {
    let fixture = Fixture::new();
    let first = fixture.status(&mut fixture.command(&fixture.source), &fixture.source);
    let second = fixture.status(&mut fixture.command(&fixture.source), &fixture.source);
    assert_eq!(first["measurements"]["parsed"], 1);
    assert_eq!(second["measurements"]["cache_hits"], 1);
    let workspaces = fixture
        .directory
        .path()
        .join("system-cache/vizzi/workspaces");
    let entries = fs::read_dir(workspaces)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 1);
    assert_eq!(fs::read_dir(&entries[0]).unwrap().count(), 1);
    assert_eq!(fs::read_dir(&fixture.source).unwrap().count(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn default_cache_uses_the_selected_root_and_separates_repositories() {
    let fixture = Fixture::new();
    fixture.status(&mut fixture.command(&fixture.source), &fixture.source);
    let other = fixture.directory.path().join("second/source");
    fs::create_dir_all(&other).unwrap();
    fs::copy(fixture.source.join("example.py"), other.join("example.py")).unwrap();
    let selected = fixture.status(
        fixture.command(&fixture.source).arg("--root").arg(&other),
        &other,
    );
    assert_eq!(selected["measurements"]["parsed"], 1);
    assert_eq!(
        fs::read_dir(
            fixture
                .directory
                .path()
                .join("system-cache/vizzi/workspaces")
        )
        .unwrap()
        .count(),
        2
    );
    std::os::unix::fs::symlink(&other, fixture.directory.path().join("alias")).unwrap();
    let alias = fixture.status(
        fixture
            .command(fixture.directory.path())
            .args(["--root", "alias"]),
        &other,
    );
    assert_eq!(alias["measurements"]["cache_hits"], 1);
    assert_eq!(
        fs::read_dir(
            fixture
                .directory
                .path()
                .join("system-cache/vizzi/workspaces")
        )
        .unwrap()
        .count(),
        2
    );
}

#[cfg(target_os = "linux")]
#[test]
fn missing_empty_or_relative_xdg_cache_uses_the_home_cache_directory() {
    let fixture = Fixture::new();
    for xdg in [None, Some(""), Some("relative-cache")] {
        let mut command = fixture.command(&fixture.source);
        match xdg {
            None => {
                command.env_remove("XDG_CACHE_HOME");
            }
            Some(path) => {
                command.env("XDG_CACHE_HOME", path);
            }
        }
        fixture.status(&mut command, &fixture.source);
    }
    assert_eq!(
        fs::read_dir(
            fixture
                .directory
                .path()
                .join("home/.cache/vizzi/workspaces")
        )
        .unwrap()
        .count(),
        1
    );
    assert!(!fixture.source.join("relative-cache").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn a_default_cache_inside_source_requires_an_explicit_external_override() {
    let fixture = Fixture::new();
    let output = fixture
        .command(&fixture.source)
        .env("XDG_CACHE_HOME", fixture.source.join("cache"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("--cache"), "{error}");
    assert!(error.contains("outside"), "{error}");
    assert!(!fixture.source.join("cache").exists());
    fixture.status(
        fixture
            .command(&fixture.source)
            .env("XDG_CACHE_HOME", fixture.source.join("cache"))
            .arg("--cache")
            .arg(fixture.directory.path().join("manual-cache")),
        &fixture.source,
    );
}
