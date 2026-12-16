//! Persisted launch settings are tested through the executable's public interface.
use std::{fs, path::Path, process::Command};

fn capture(cwd: &Path, cache: &Path, args: &[&str]) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .current_dir(cwd)
        .args(["--once", "--cache"])
        .arg(cache)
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

fn git(root: &Path, args: &[&str]) {
    let mut git = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            git.env_remove(key);
        }
    }
    let output = git
        .current_dir(root)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn compare_config_overrides_branch_evidence_and_keeps_an_unavailable_revision_editable() {
    use std::{io::Write, process::Stdio};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let config = temp.path().join("compare.toml");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "--initial-branch=main", "--template="]);
    for dir in ["folder^{tree}", "valid-folder^{}"] {
        fs::create_dir(root.join(dir)).unwrap();
        fs::write(root.join(dir).join("fixture.py"), "pass\n").unwrap();
    }
    git(&root, &["add", "."]);
    git(&root, &["commit", "-m", "initial"]);
    git(&root, &["tag", "v1"]);

    for (revision, displayed, source) in [
        ("v1", "v1", "configured"),
        ("missing", "missing", "configured_unavailable"),
        ("HEAD:folder", "HEAD:folder", "configured_unavailable"),
        ("HEAD:valid-folder", "HEAD:valid-folder", "configured"),
        ("main\n", "", "configured_unavailable"),
    ] {
        let literal = serde_json::to_string(revision).unwrap();
        fs::write(&config, format!("[compare]\nbase = {literal}\n")).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_vizzi"))
            .current_dir(&root)
            .arg("--config")
            .arg(&config)
            .args(["--stdio", "--cache"])
            .arg(temp.path().join("cache"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"{\"id\":1,\"uri\":\"/api/comparisons/base-suggestion\"}\n")
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(response["status"], 200, "{}", response["body"]);
        let suggestion: serde_json::Value =
            serde_json::from_str(response["body"].as_str().unwrap()).unwrap();
        assert_eq!(suggestion["revision"], displayed);
        assert_eq!(suggestion["source"], source);
    }
}

#[cfg(unix)]
#[test]
fn discovered_config_is_applied_as_a_unit_after_trust() {
    use std::io::Write;
    use std::process::Stdio;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    let file = root.join("vizzi.toml");
    fs::write(
        &file,
        "workspace.root = '.'\n[language-servers]\nrust-analyzer.executable = './analyzer'\n",
    )
    .unwrap();
    git(&root, &["init"]);

    let command = |cwd: &Path| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vizzi"));
        command
            .current_dir(cwd)
            .env("HOME", temp.path().join("settings"))
            .env("XDG_CONFIG_HOME", temp.path().join("settings"));
        command
    };
    let check = |cwd: &Path, expected| {
        let mut child = command(cwd)
            .args(["--stdio", "--cache"])
            .arg(temp.path().join("cache"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"{\"id\":1,\"uri\":\"/api/structure\"}\n")
            .unwrap();
        let output = child.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let capabilities: serde_json::Value =
            serde_json::from_str(response["body"].as_str().unwrap()).unwrap();
        assert_eq!(capabilities["definition_provider"], expected);
        assert!(stderr.contains(if expected { "loaded" } else { "skipped" }));
        assert!(stderr.contains("vizzi.toml"));
    };

    check(&root.join("src"), false);
    let output = command(&root).arg("trust").output().unwrap();
    assert!(output.status.success(), "{:?}", output);
    check(&root.join("src"), true);
    let output = command(&root).arg("untrust").output().unwrap();
    assert!(output.status.success(), "{:?}", output);
    check(&root.join("src"), false);
}

#[cfg(unix)]
#[test]
fn unavailable_trust_storage_still_allows_exploration_with_defaults() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let settings = temp.path().join("settings");
    fs::create_dir(&root).unwrap();
    fs::write(&settings, "unusable config directory").unwrap();
    fs::write(root.join("vizzi.toml"), "limits.workers = 0\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .current_dir(&root)
        .env("HOME", &settings)
        .env("XDG_CONFIG_HOME", &settings)
        .args(["--once", "--cache"])
        .arg(temp.path().join("cache"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Cannot read config trust"));
    let _: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
}

#[cfg(unix)]
#[test]
fn trust_is_shared_by_registered_worktrees_and_scoped_to_a_local_repository() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let linked = temp.path().join("linked");
    let other = temp.path().join("other");
    fs::create_dir(&root).unwrap();
    git(&root, &["init"]);
    fs::write(root.join("vizzi.toml"), "limits.workers = 2\n").unwrap();
    git(&root, &["add", "vizzi.toml"]);
    git(&root, &["commit", "-m", "Fixture"]);
    git(&root, &["worktree", "add", "--detach", "../linked"]);
    git(temp.path(), &["clone", "project", "other"]);

    let command = |cwd: &Path, args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
            .current_dir(cwd)
            .env("HOME", temp.path().join("settings"))
            .env("XDG_CONFIG_HOME", temp.path().join("settings"))
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        output.stdout
    };
    let status = |cwd: &Path| -> serde_json::Value {
        serde_json::from_slice(&command(cwd, &["trust", "--status"])).unwrap()
    };

    let scope = status(&root)["scope"].as_str().unwrap().to_owned();
    assert_eq!(status(&linked)["scope"], scope);
    command(&linked, &["trust", "--defaults", &scope]);
    assert_eq!(status(&root)["decision"], "defaults");
    command(&root, &["trust"]);
    assert_eq!(status(&linked)["decision"], "trusted");
    assert_eq!(status(&other)["decision"], "undecided");

    let unrelated = temp.path().join("unregistered");
    fs::create_dir(&unrelated).unwrap();
    fs::copy(linked.join(".git"), unrelated.join(".git")).unwrap();
    fs::copy(root.join("vizzi.toml"), unrelated.join("vizzi.toml")).unwrap();
    assert_eq!(status(&unrelated)["decision"], "undecided");

    fs::rename(&root, temp.path().join("old")).unwrap();
    git(temp.path(), &["clone", "other", "project"]);
    assert_eq!(status(&root)["decision"], "undecided");
}

#[test]
fn editor_trust_applies_only_to_the_selected_workspace_folder() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("checkout");
    let folder = root.join("editor-folder");
    let cache = temp.path().join("cache");
    fs::create_dir_all(&folder).unwrap();
    git(&root, &["init"]);
    fs::write(root.join("vizzi.toml"), "limits.workers = 0\n").unwrap();
    fs::write(folder.join("source.py"), "def src(): pass\n").unwrap();
    let status = capture(&folder, &cache, &["--trusted-workspace", "."]);
    assert_eq!(status["measurements"]["files"], 1);

    fs::write(folder.join("vizzi.toml"), "source.exclude = ['.']\n").unwrap();
    let status = capture(&folder, &cache, &["--trusted-workspace", "."]);
    assert_eq!(status["measurements"]["files"], 0);

    #[cfg(unix)]
    {
        fs::remove_file(folder.join("vizzi.toml")).unwrap();
        std::os::unix::fs::symlink("../vizzi.toml", folder.join("vizzi.toml")).unwrap();
        let status = capture(&folder, &cache, &["--trusted-workspace", "."]);
        assert_eq!(status["measurements"]["files"], 1);
    }
}

#[test]
fn discovers_the_nearest_config_up_to_the_checkout_root() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("checkout");
    let package = root.join("package");
    let cwd = package.join("src");
    let cache = temp.path().join("cache");
    fs::create_dir_all(&cwd).unwrap();
    git(&root, &["init"]);
    fs::write(package.join("package.py"), "def pkg(): pass\n").unwrap();
    fs::write(cwd.join("source.py"), "def src(): pass\n").unwrap();
    let trusted = root.to_str().unwrap();

    for directory in [&root, &package, &cwd] {
        fs::write(directory.join("vizzi.toml"), "workspace.root = '.'\n").unwrap();
        let status = capture(&cwd, &cache, &["--trusted-workspace", trusted]);
        assert_eq!(
            status["name"],
            directory.canonicalize().unwrap().to_str().unwrap()
        );
    }
    let status = capture(
        &cwd,
        &cache,
        &["--trusted-workspace", trusted, "--root", ".."],
    );
    assert_eq!(
        status["name"],
        package.canonicalize().unwrap().to_str().unwrap()
    );
    #[cfg(unix)]
    {
        fs::remove_file(cwd.join("vizzi.toml")).unwrap();
        fs::remove_file(package.join("vizzi.toml")).unwrap();
        let metadata = temp.path().join("metadata");
        fs::rename(root.join(".git"), &metadata).unwrap();
        std::os::unix::fs::symlink(&metadata, root.join(".git")).unwrap();
        let status = capture(&cwd, &cache, &["--trusted-workspace", trusted]);
        assert_eq!(
            status["name"],
            root.canonicalize().unwrap().to_str().unwrap()
        );
    }
}

#[test]
fn discovery_does_not_inherit_settings_across_a_worktree_boundary() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().join("parent");
    let worktree = parent.join("worktree");
    let cwd = worktree.join("src");
    let cache = temp.path().join("cache");
    fs::create_dir(&parent).unwrap();
    git(&parent, &["init"]);
    git(&parent, &["commit", "--allow-empty", "-m", "Fixture"]);
    git(&parent, &["worktree", "add", "--detach", "worktree"]);
    fs::create_dir_all(&cwd).unwrap();
    fs::write(parent.join("vizzi.toml"), "limits.workers = 0\n").unwrap();
    fs::write(
        worktree.join(".git"),
        "gitdir: ../.git/worktrees/worktree\r\n",
    )
    .unwrap();
    fs::write(cwd.join("source.py"), "def src(): pass\n").unwrap();

    let trusted = ["--trusted-workspace", worktree.to_str().unwrap()];
    let status = capture(&cwd, &cache, &trusted);
    assert_eq!(
        status["name"],
        cwd.canonicalize().unwrap().to_str().unwrap()
    );
    fs::write(worktree.join("vizzi.toml"), "workspace.root = '.'\n").unwrap();
    let status = capture(&cwd, &cache, &trusted);
    assert_eq!(
        status["name"],
        worktree.canonicalize().unwrap().to_str().unwrap()
    );
}

#[test]
fn stale_gitfiles_do_not_enable_parent_config_discovery() {
    let temp = tempfile::tempdir().unwrap();
    git(temp.path(), &["init"]);
    let worktree = temp.path().join("broken");
    let cwd = worktree.join("src");
    fs::create_dir_all(&cwd).unwrap();
    fs::write(worktree.join("vizzi.toml"), "limits.workers = 0\n").unwrap();
    fs::write(temp.path().join("vizzi.toml"), "limits.workers = 0\n").unwrap();
    fs::write(cwd.join("source.py"), "def src(): pass\n").unwrap();
    let metadata = temp.path().join("metadata");
    fs::create_dir_all(metadata.join("objects")).unwrap();
    fs::write(metadata.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let cache = temp.path().join("cache");
    let marker = worktree.join(".git");
    let assert_current_only = || {
        let status = capture(&cwd, &cache, &[]);
        assert_eq!(
            status["name"],
            cwd.canonicalize().unwrap().to_str().unwrap()
        );
    };
    fs::write(&marker, "gitdir: ../removed\n").unwrap();
    assert_current_only();
    fs::write(&marker, "gitdir: ../metadata\n").unwrap();
    assert_current_only();
    fs::rename(metadata.join("objects"), metadata.join("refs")).unwrap();
    assert_current_only();
    #[cfg(unix)]
    {
        fs::remove_file(&marker).unwrap();
        std::os::unix::fs::symlink(metadata.join("missing"), &marker).unwrap();
        assert_current_only();
    }
}

#[test]
fn outside_git_discovery_checks_only_the_current_directory() {
    let temp = tempfile::tempdir().unwrap();
    let cwd = temp.path().join("source");
    let cache = temp.path().join("cache");
    fs::create_dir(&cwd).unwrap();
    fs::create_dir(temp.path().join(".git")).unwrap();
    fs::write(temp.path().join("vizzi.toml"), "limits.workers = 0\n").unwrap();
    fs::write(cwd.join("source.py"), "def src(): pass\n").unwrap();
    assert_eq!(capture(&cwd, &cache, &[])["measurements"]["files"], 1);
    fs::remove_dir(temp.path().join(".git")).unwrap();
    fs::write(temp.path().join(".git"), "not a gitfile\n").unwrap();
    assert_eq!(capture(&cwd, &cache, &[])["measurements"]["files"], 1);

    fs::write(
        cwd.join("vizzi.toml"),
        "source.exclude = ['source.py', 'vizzi.toml']\n",
    )
    .unwrap();
    assert_eq!(
        capture(&cwd, &cache, &["--trusted-workspace", "."])["measurements"]["files"],
        0
    );
}

#[test]
fn config_paths_and_cli_overrides_control_capture() {
    let temp = tempfile::tempdir().unwrap();
    let settings = temp.path().join("settings");
    let root = settings.join("project");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("keep.py"), "def keep(): pass\n").unwrap();
    fs::write(root.join("skip.py"), "def skip(): pass\n").unwrap();
    fs::write(
        settings.join("vizzi.toml"),
        "workspace.root = 'project'\nstorage.cache = '../cache'\nlimits.workers = 0\nsource.exclude = ['skip.py']\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .current_dir(temp.path())
        .args([
            "--config",
            "settings/vizzi.toml",
            "--once",
            "--workers",
            "1",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let status: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(status["measurements"]["files"], 1);
    assert_eq!(
        status["name"],
        root.canonicalize().unwrap().to_str().unwrap()
    );
    assert!(temp.path().join("cache").exists());
}

#[test]
fn configured_paths_can_start_in_the_home_directory() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("test home");
    let root = home.join("project");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("main.py"), "def main(): pass\n").unwrap();
    let config = temp.path().join("vizzi.toml");
    fs::write(
        &config,
        "workspace.root = '~/project'\nstorage.cache = '~/cache'\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .current_dir(temp.path())
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .arg("--config")
        .arg(config)
        .arg("--once")
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    let status: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(status["measurements"]["files"], 1);
    assert_eq!(
        status["name"],
        root.canonicalize().unwrap().to_str().unwrap()
    );
    assert!(home.join("cache").is_dir());
}

#[test]
fn config_tilde_requires_an_absolute_home_directory() {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("vizzi.toml");
    fs::write(&config, "storage.cache = '~/cache'\n").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .current_dir(temp.path())
        .env("HOME", "relative-home")
        .env("USERPROFILE", "relative-home")
        .arg("--config")
        .arg(&config)
        .arg("--once")
        .output()
        .unwrap();

    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("vizzi.toml"), "{stderr}");
    assert!(
        stderr.contains("Cannot determine home directory for"),
        "{stderr}"
    );
    assert!(stderr.contains("~/cache"), "{stderr}");
}

#[test]
fn help_does_not_open_the_selected_config() {
    let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .args(["--config", "/missing/vizzi.toml", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("--config FILE"));
    assert!(help.contains("--vscode-connection FILE"));
}

#[test]
fn managed_java_configuration_loads_without_launching_the_server() {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("vizzi.toml");
    let root = temp.path().join("project");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("Example.java"), "class Example {}\n").unwrap();
    fs::write(
        &config,
        "[language-servers]\njdtls.executable = './missing-jdtls'\njdtls.source-roots = ['.']\njdtls.libraries = ['lib/config.jar']\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .arg("--root")
        .arg(&root)
        .arg("--cache")
        .arg(temp.path().join("cache"))
        .arg("--config")
        .arg(config)
        .args([
            "--once",
            "--jdtls",
            "missing-override",
            "--java-source-root",
            ".",
            "--java-library",
            "lib/cli.jar",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let status: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(status["measurements"]["files"], 1);
}

#[test]
fn explicit_matrix_limits_are_valid_launch_settings() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let config = root.path().join("vizzi.toml");
    let source = root.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("app.ts"), "export const value = 1;").unwrap();
    fs::write(
        &config,
        "workspace.root = 'source'\n[limits.dependency-matrix]\nscan = 'page'\nsemantic-positions-per-file = 64\nexternal-columns = 0\n",
    )
    .unwrap();
    let status = capture(
        root.path(),
        cache.path(),
        &["--config", config.to_str().unwrap()],
    );
    assert_eq!(status["measurements"]["files"], 1);
}

#[test]
fn invalid_configurations_fail_before_creating_analysis_storage() {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("vizzi.toml");
    let cache = temp.path().join("cache");
    let root = temp.path().join("project");
    fs::create_dir(&root).unwrap();
    for invalid in [
        "unknown = 1",
        "workers = 1",
        "root = '.'",
        "investigation-file = 'old.json'",
        "[storage]\ninvestigation-file = 'old.json'",
        "[language-servers]\npyright = 'tool'",
        "[language-servers.pyright]\nunknown = 'tool'",
        "[server]\nworkers = 1",
        "limits.workers = 'one'",
        "limits.workers = 0",
        "limits.workers = 33",
        "server.port = 65536",
        "server = [8080]",
        "language-servers.rust-analyzer = ['tool']",
        "language-servers.pyright = ['tool', 'python']",
        "limits = []",
        "limits.dependency-matrix.cache.disk = [32, 24, 24]",
        "once = true",
        "stdio = true",
        "source.syntax-language = ['.=rust']",
        "[limits]\nunknown = 1",
        "[limits.dependency-matrix]\nscan = 'unknown'",
        "[limits.dependency-matrix]\nmax-file-kib = 0",
        "[limits.dependency-matrix]\nmax-file-kib = 32769",
        "[limits.dependency-matrix]\nexternal-column = 16",
        "[limits.dependency-matrix]\nexternal-columns = -1",
        "[limits.dependency-matrix]\nsemantic-positions-per-file = '24'",
        "[language-servers]\nunknown = 'tool'",
        "[language-servers]\npyright.python-path = 'python'",
        "[language-servers]\nclangd.compile-commands = 'commands.json'",
        "[language-servers]\njdtls.source-roots = ['src']",
        "[language-servers]\njdtls.libraries = ['helper.jar']",
        "[language-servers]\njdtls.executable = 'jdtls'\njdtls.source-roots = ['../outside']",
        "[language-servers]\njdtls.executable = 'jdtls'\nvscode.connection = 'bridge.json'",
        "[language-servers]\nvscode.connection = 'bridge.json'\nrust-analyzer.executable = 'rust-analyzer'",
        "workspace.root = [",
    ] {
        fs::write(&config, invalid).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
            .arg("--root")
            .arg(&root)
            .arg("--config")
            .arg(&config)
            .arg("--cache")
            .arg(&cache)
            .arg("--once")
            .output()
            .unwrap();
        assert!(!output.status.success(), "accepted {invalid}");
        assert!(!cache.exists());
    }
    fs::write(&config, " ".repeat(1024 * 1024 + 1)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .arg("--root")
        .arg(&root)
        .arg("--cache")
        .arg(&cache)
        .arg("--config")
        .arg(&config)
        .arg("--once")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("1 MiB"));
    fs::write(&config, "#".repeat(1024 * 1024)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .arg("--root")
        .arg(&root)
        .arg("--cache")
        .arg(&cache)
        .arg("--config")
        .arg(&config)
        .arg("--once")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn file_and_cli_source_selection_rules_are_combined() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    fs::create_dir(&root).unwrap();
    for name in ["keep.py", "file-skip.py", "cli-skip.py"] {
        fs::write(root.join(name), "def item(): pass").unwrap();
    }
    let config = temp.path().join("vizzi.toml");
    fs::write(
        &config,
        "workspace.root = 'project'\nstorage.cache = 'cache'\nsource.exclude = ['file-skip.py']\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .arg("--config")
        .arg(&config)
        .args(["--once", "--exclude-source", "cli-skip.py"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let status: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(status["measurements"]["files"], 1);
}

#[test]
fn explicit_editor_config_skips_discovery_and_connects_lazily() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("a.py"), "def item(): pass").unwrap();
    fs::write(root.join("vizzi.toml"), "this is invalid").unwrap();
    let config = temp.path().join("vizzi.toml");
    fs::write(
        &config,
        "workspace.root = 'project'\nstorage.cache = 'cache'\nsource.exclude = ['vizzi.toml']\n[language-servers]\nvscode.connection = 'missing.json'",
    )
    .unwrap();
    let cache = temp.path().join("cache");
    let status = capture(&root, &cache, &["--config", config.to_str().unwrap()]);
    assert_eq!(status["measurements"]["files"], 1);

    let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .current_dir(&root)
        .args(["--trusted-workspace", "."])
        .args(["--once", "--cache"])
        .arg(cache)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("vizzi.toml"));
}

#[test]
fn cli_editor_connection_overrides_the_files_provider_settings() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("source.py"), "def src(): pass\n").unwrap();
    fs::write(
        root.join("vizzi.toml"),
        "editor.code = './editor'\nsource.exclude = ['vizzi.toml']\n[language-servers]\npyright.executable = './pyright'\npyright.python-path = './python'\n",
    )
    .unwrap();
    for selection in [["--trusted-workspace", "."], ["--config", "vizzi.toml"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
            .current_dir(&root)
            .args(selection)
            .args(["--once", "--vscode-connection", "missing.json", "--cache"])
            .arg(temp.path().join("cache"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("loaded config"),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let status: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(status["measurements"]["files"], 1);
    }
}

#[test]
fn discovery_rejects_non_regular_config_entries() {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("vizzi.toml")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vizzi"))
        .current_dir(temp.path())
        .args(["--trusted-workspace", ".", "--once"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("configuration must be a regular file")
    );
}

#[test]
fn discovered_language_servers_require_a_trusted_selection() {
    use std::{io::Write, process::Stdio};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("vizzi.toml"),
        "[language-servers]\ntypescript.executable = './tools/tsc'\n",
    )
    .unwrap();

    for (args, enabled) in [
        (&[][..], false),
        (&["--config", "vizzi.toml"][..], true),
        (&["--typescript-server", "tsc"][..], true),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_vizzi"))
            .current_dir(&root)
            .args(args)
            .args(["--stdio", "--cache"])
            .arg(temp.path().join("cache"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"{\"id\":1,\"uri\":\"/api/structure\"}\n")
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let capabilities: serde_json::Value =
            serde_json::from_str(response["body"].as_str().unwrap()).unwrap();
        assert_eq!(capabilities["definition_provider"], enabled, "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(if args.contains(&"--config") {
                "loaded config"
            } else {
                "skipped config"
            }),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[cfg(unix)]
#[test]
fn discovered_editor_executable_requires_a_trusted_selection() {
    use serde_json::{Value, json};
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::fs::PermissionsExt,
        process::Stdio,
    };

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let cwd = root.join("subdirectory");
    fs::create_dir_all(&cwd).unwrap();
    git(&root, &["init"]);
    fs::write(root.join("source.py"), "def item(): pass\n").unwrap();
    fs::write(
        root.join("vizzi.toml"),
        "workspace.root = '.'\neditor.code = './editor'\n",
    )
    .unwrap();
    let editor = root.join("editor");
    fs::write(&editor, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&editor, fs::Permissions::from_mode(0o700)).unwrap();

    for (args, status) in [
        (&[][..], 502),
        (&["--config", "../vizzi.toml"][..], 200),
        (&["--editor-code", "../editor"][..], 200),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_vizzi"))
            .current_dir(&cwd)
            .args(args)
            .args(["--stdio", "--root", "..", "--cache"])
            .arg(temp.path().join("cache"))
            .env("PATH", "")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut responses = BufReader::new(child.stdout.take().unwrap()).lines();
        let lookup = json!({"id": 1, "uri": "/api/investigation/lookup?path=source.py"});
        writeln!(input, "{lookup}").unwrap();
        let response: Value = serde_json::from_str(&responses.next().unwrap().unwrap()).unwrap();
        assert_eq!(response["status"], 200, "{response}");
        let source: Value = serde_json::from_str(response["body"].as_str().unwrap()).unwrap();
        let open = json!({"id": 2, "uri": "/api/editor/open", "method": "POST", "body": {
            "snapshot": source["snapshot"], "file": source["file"], "version": source["version"], "line": 1
        }});
        writeln!(input, "{open}").unwrap();
        drop(input);
        let response: Value = serde_json::from_str(&responses.next().unwrap().unwrap()).unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(response["status"], status, "{args:?}: {response}");
        assert!(output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(if args.contains(&"--config") {
                "loaded config"
            } else {
                "skipped config"
            }),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
