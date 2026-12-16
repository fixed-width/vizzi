//! Fresh disk verification may share immutable source, independently of facts.

use std::{collections::BTreeSet, sync::Arc};
use vizzi::{
    cache::Cache,
    engine::Engine,
    source::{CaptureScope, Directory},
};

#[test]
fn capture_verifies_changed_bytes_and_shares_unchanged_sources() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("a.rs"), "fn alpha() {}").unwrap();
    std::fs::write(root.path().join("b.rs"), "fn bravo() {}").unwrap();
    let engine = Engine::new(
        Directory::open(root.path()).unwrap(),
        Cache::new(cache.path().into()),
        2,
    )
    .unwrap();
    let first = engine.refresh(None, &|| false).unwrap().unwrap().snapshot;
    let same = engine.refresh(Some(&first), &|| false).unwrap().unwrap();
    assert_eq!(same.measurements.read_files, 2);
    assert_eq!(same.measurements.shared_sources, 2);
    for path in ["a.rs", "b.rs"] {
        assert!(Arc::ptr_eq(
            first.file_by_path(path).unwrap().captured(),
            same.snapshot.file_by_path(path).unwrap().captured()
        ));
    }
    std::fs::write(root.path().join("a.rs"), "fn delta() {}").unwrap();
    let changed = engine.refresh(Some(&first), &|| false).unwrap().unwrap();
    assert_eq!(changed.measurements.shared_sources, 1);
    assert_eq!(
        changed
            .snapshot
            .file_by_path("a.rs")
            .unwrap()
            .resident_source(),
        Some("fn delta() {}")
    );
    assert_eq!(
        first.file_by_path("a.rs").unwrap().resident_source(),
        Some("fn alpha() {}")
    );
    assert_eq!(
        changed.snapshot.id(),
        engine
            .refresh(None, &|| false)
            .unwrap()
            .unwrap()
            .snapshot
            .id()
    );
    let directory = Directory::open(root.path()).unwrap();
    let capture = directory
        .capture_reusing(
            Some(&changed.snapshot),
            &CaptureScope::Paths(BTreeSet::from(["a.rs".into()])),
            &|| false,
        )
        .unwrap()
        .unwrap();
    assert_eq!(capture.files.len(), 1);
    assert!(Arc::ptr_eq(
        &capture.files[0].source,
        changed.snapshot.file_by_path("a.rs").unwrap().captured()
    ));
    assert!(
        directory
            .capture_reusing(Some(&first), &CaptureScope::Reconcile, &|| true)
            .unwrap()
            .is_none()
    );
}

#[test]
fn cancellation_during_capture_discards_partial_work_and_allows_a_clean_retry() {
    use std::cell::Cell;
    let root = tempfile::tempdir().unwrap();
    for index in 0..200 {
        std::fs::write(root.path().join(format!("{index}.rs")), "fn example() {}\n").unwrap();
    }
    let directory = Directory::open(root.path()).unwrap();
    for scope in [
        CaptureScope::Reconcile,
        CaptureScope::Paths((0..200).map(|index| format!("{index}.rs").into()).collect()),
    ] {
        let checks = Cell::new(0);
        let cancelled = directory
            .capture_reusing(None, &scope, &|| {
                checks.set(checks.get() + 1);
                checks.get() >= 70
            })
            .unwrap();
        assert!(cancelled.is_none());
        assert!(
            checks.get() <= 71,
            "capture continued polling after observing cancellation"
        );
        let completed = directory
            .capture_reusing(None, &scope, &|| false)
            .unwrap()
            .unwrap();
        assert_eq!(completed.files.len(), 200);
    }
}

#[cfg(unix)]
#[test]
fn denied_inputs_leave_readable_source_available_until_access_returns() {
    use std::{fs, os::unix::fs::PermissionsExt};
    use vizzi::application::Application;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let path = root.path();
    fs::create_dir(path.join("private")).unwrap();
    for name in [
        "ok.rs",
        "ok.py",
        "private/data.rs",
        "secret.py",
        "data.json",
    ] {
        fs::write(path.join(name), "").unwrap();
    }
    let engine = Engine::new(
        Directory::open(path).unwrap(),
        Cache::new(cache.path().into()),
        1,
    )
    .unwrap();
    let app = Application::new("test".into()).unwrap();
    let denied = ["private", "secret.py", "data.json"];
    for name in denied {
        fs::set_permissions(path.join(name), fs::Permissions::from_mode(0o0)).unwrap();
    }
    let restricted = fs::read_dir(path.join("private")).is_err();
    let first = engine.refresh(None, &|| false);
    fs::set_permissions(path.join("private"), fs::Permissions::from_mode(0o700)).unwrap();
    if !restricted {
        return;
    }
    let first = first.unwrap().unwrap();
    assert_eq!(first.measurements.files, 2);
    assert!(first.snapshot.file_by_path("ok.rs").is_some());
    assert!(first.snapshot.file_by_path("ok.py").is_some());
    app.publish(app.request(), first);
    let status = || serde_json::to_value(app.status()).unwrap();
    let skipped = serde_json::json!(["data.json", "private", "secret.py"]);
    assert_eq!(
        status()["measurements"]["permission_denied"]["paths"],
        skipped
    );
    let hint = CaptureScope::Paths(["ok.py".into()].into());
    let update = engine
        .refresh_scoped(app.snapshot().as_deref(), &hint, &|| false)
        .unwrap()
        .unwrap();
    assert!(!update.measurements.reconciled);
    app.publish(app.request(), update);
    assert_eq!(
        status()["measurements"]["permission_denied"]["paths"],
        skipped
    );
    for name in ["secret.py", "data.json"] {
        fs::set_permissions(path.join(name), fs::Permissions::from_mode(0o600)).unwrap();
    }
    let restored = engine
        .refresh(app.snapshot().as_deref(), &|| false)
        .unwrap()
        .unwrap();
    assert_eq!(restored.measurements.files, 5);
    app.publish(app.request(), restored);
    assert!(status()["measurements"]["permission_denied"].is_null());
    fs::set_permissions(path.join("secret.py"), fs::Permissions::from_mode(0o0)).unwrap();
    let hint = CaptureScope::Paths(["secret.py".into()].into());
    let changed = engine
        .refresh_scoped(app.snapshot().as_deref(), &hint, &|| false)
        .unwrap()
        .unwrap();
    assert!(changed.snapshot.file_by_path("secret.py").is_none());
    assert_eq!(
        serde_json::to_value(changed.measurements).unwrap()["permission_denied"]["count"],
        1
    );
}

#[cfg(unix)]
#[test]
fn denied_root_fails_with_path_and_denied_children_have_bounded_examples() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let root = tempfile::tempdir().unwrap();
    let directory = Directory::open(root.path()).unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o0)).unwrap();
    let restricted = fs::read_dir(root.path()).is_err();
    let result = directory.capture();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    if !restricted {
        return;
    }
    let error = result.err().unwrap();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(
        error
            .to_string()
            .contains(directory.root().to_str().unwrap())
    );
    // Listing names alone is insufficient to access the workspace.
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o400)).unwrap();
    let result = directory.capture();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(
        result.err().unwrap().kind(),
        std::io::ErrorKind::PermissionDenied
    );
    for i in 0..10 {
        let file = root.path().join(format!("{i}.rs"));
        fs::write(&file, "").unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o0)).unwrap();
    }
    let denied = directory.capture().unwrap().permission_denied;
    assert_eq!(denied.count, 10);
    assert_eq!(denied.paths, (0..8).map(|i| format!("{i}.rs")).collect());
}

#[cfg(unix)]
#[test]
fn denied_directory_lookup_counts_the_subtree_once_and_keeps_other_examples() {
    use std::{fs, os::unix::fs::PermissionsExt};

    let root = tempfile::tempdir().unwrap();
    let locked = root.path().join("blocked");
    fs::create_dir(&locked).unwrap();
    for i in 0..10 {
        fs::write(locked.join(format!("{i}.rs")), "").unwrap();
    }
    let other = root.path().join("secret.py");
    fs::write(&other, "").unwrap();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o0)).unwrap();
    let directory = Directory::open(root.path()).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o400)).unwrap();
    let restricted = fs::metadata(locked.join("0.rs")).is_err();
    let result = directory.capture();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    if !restricted {
        return;
    }

    let capture = result.unwrap();
    assert_eq!(capture.permission_denied.count, 2);
    assert_eq!(
        capture.permission_denied.paths,
        BTreeSet::from(["blocked".into(), "secret.py".into()])
    );
    assert_eq!(capture.directories.unwrap(), [directory.root()]);
    assert_eq!(directory.capture().unwrap().files.len(), 10);
}

#[cfg(unix)]
#[test]
fn denied_hint_releases_spool_space_before_reconciling_changed_source() {
    use std::{fs, os::unix::fs::PermissionsExt};
    use vizzi::source_spool::SourceSpool;

    let root = tempfile::tempdir().unwrap();
    let external = tempfile::tempdir().unwrap();
    let a = root.path().join("a.rs");
    let z = root.path().join("z.py");
    fs::write(&a, "// old").unwrap();
    fs::write(&z, "# old").unwrap();
    let replacement = "// a longer replacement";
    let capacity = "// old".len() + "# old".len() + replacement.len();
    let spool = Arc::new(SourceSpool::new(external.path(), capacity).unwrap());
    let directory = Directory::open(root.path())
        .unwrap()
        .with_spool(spool)
        .unwrap();
    let engine = Engine::new(directory, Cache::new(external.path().into()), 1).unwrap();
    let old = engine.refresh(None, &|| false).unwrap().unwrap().snapshot;
    fs::write(&a, replacement).unwrap();
    fs::set_permissions(&z, fs::Permissions::from_mode(0o0)).unwrap();
    if fs::File::open(&z).is_ok() {
        return;
    }
    let hints = CaptureScope::Paths(["a.rs".into(), "z.py".into()].into());
    let refresh = engine
        .refresh_scoped(Some(&old), &hints, &|| false)
        .unwrap()
        .unwrap();

    assert!(refresh.measurements.reconciled);
    assert_eq!(
        refresh.measurements.permission_denied.paths,
        BTreeSet::from(["z.py".into()])
    );
    assert!(refresh.snapshot.file_by_path("z.py").is_none());
    for (snapshot, expected) in [(&old, "// old"), (&refresh.snapshot, replacement)] {
        let source = snapshot.file_by_path("a.rs").unwrap().captured();
        assert_eq!(
            source.read_text(capacity).unwrap().as_deref(),
            Some(expected)
        );
    }
}

#[test]
fn hinted_spool_capacity_failure_does_not_rescan_unrelated_source() {
    use vizzi::source_spool::SourceSpool;

    let root = tempfile::tempdir().unwrap();
    let external = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("src")).unwrap();
    std::fs::write(root.path().join("src/large.rs"), "// oversized").unwrap();
    std::fs::write(root.path().join("other.py"), "# small").unwrap();
    let spool = Arc::new(SourceSpool::new(external.path(), 8).unwrap());
    let directory = Directory::open(root.path())
        .unwrap()
        .with_spool(spool.clone())
        .unwrap();

    let error = directory
        .capture_paths(&["src/large.rs".into()].into())
        .err()
        .unwrap();
    assert!(error.to_string().contains("large.rs"));
    assert!(error.to_string().contains("capacity"));
    assert_eq!(spool.stats().written_bytes, 0);
}
