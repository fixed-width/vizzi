use crate::trust::{self, Decision};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

/// The reader's permission to load MSBuild projects with a configured launcher.
pub struct CSharpProjectLoading {
    record: Result<PathBuf, String>,
}

impl CSharpProjectLoading {
    pub(super) fn new(root: &Path, launcher: &mut PathBuf) -> Self {
        let record = resolve_launcher(launcher).and_then(|resolved| {
            *launcher = resolved;
            trust::csharp_decision_path(root, launcher)
        });
        Self { record }
    }

    pub(crate) fn decision(&self) -> Option<Decision> {
        let record = self.record.as_deref().ok()?;
        Some(trust::read_decision(record).unwrap_or(Decision::Undecided))
    }

    pub(crate) fn save(&self, allow: bool) -> Result<Decision, String> {
        let record = self.record()?;
        let _lock = lock(record)?;
        let decision = if allow {
            Decision::Trusted
        } else {
            Decision::Defaults
        };
        trust::save_decision(record, decision)?;
        Ok(decision)
    }

    pub(super) fn require_allowed(&self) -> Result<(), String> {
        if trust::read_decision(self.record()?)? == Decision::Trusted {
            Ok(())
        } else {
            Err("C# project loading is disabled for this workspace".into())
        }
    }

    pub(super) fn authorize_launch(&self) -> Result<File, String> {
        let lock = lock(self.record()?)?;
        self.require_allowed()?;
        Ok(lock)
    }

    fn record(&self) -> Result<&Path, String> {
        self.record.as_deref().map_err(Clone::clone)
    }
}

fn lock(record: &Path) -> Result<File, String> {
    // The decision is atomically replaced, so lock a separate, stable file.
    let path = record.with_extension("lock");
    let lock = || -> std::io::Result<File> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        file.lock()?;
        Ok(file)
    };
    lock().map_err(|error| format!("Cannot lock C# project permission {path:?}: {error}"))
}

pub(super) fn resolve_launcher(launcher: &Path) -> Result<PathBuf, String> {
    let resolved = if matches!(
        launcher.components().next(),
        Some(std::path::Component::Normal(_))
    ) && launcher.components().count() == 1
    {
        std::env::var_os("PATH")
            .iter()
            .flat_map(std::env::split_paths)
            .find_map(|directory| executable(&directory.join(launcher)))
    } else {
        executable(launcher)
    };
    resolved.ok_or_else(|| format!("Cannot locate the csharp-ls executable {launcher:?}"))
}

fn executable(candidate: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    let with_extension;
    #[cfg(windows)]
    let candidate = if candidate.extension().is_none() {
        with_extension = candidate.with_extension("exe");
        &with_extension
    } else {
        candidate
    };
    let resolved = candidate.canonicalize().ok()?;
    let metadata = resolved.metadata().ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return None;
        }
    }
    metadata.is_file().then_some(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cache::Cache,
        definitions::{Provider, RepositoryPhase},
        engine::Engine,
        language_servers::{Configuration, Servers},
        source::Directory,
    };
    use std::sync::Arc;

    #[test]
    fn permission_revoked_during_startup_prevents_the_pending_launch() {
        let root = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let permission = Arc::new(CSharpProjectLoading {
            record: Ok(state.path().join("decision")),
        });
        permission.save(true).unwrap();
        let code = "class Caller { static int Run() => Service.Value(); }";
        fs::write(root.path().join("Caller.cs"), code).unwrap();
        fs::write(root.path().join("App.csproj"), "<Project />").unwrap();
        let snapshot = Engine::new(
            Directory::open(root.path()).unwrap(),
            Cache::new(state.path().join("raw")),
            1,
        )
        .unwrap()
        .refresh(None, &|| false)
        .unwrap()
        .unwrap()
        .snapshot;
        let servers = Servers::configure(
            root.path().to_owned(),
            state.path().join("semantic"),
            Configuration {
                csharp_ls: Some(state.path().join("missing-launcher")),
                ..Configuration::default()
            },
            Some(permission.clone()),
        )
        .unwrap();
        let document = snapshot.file_by_path("Caller.cs").unwrap();
        let provider = servers.repository_provider(document).unwrap();
        let answer = provider.repository_definition_with_progress(
            snapshot,
            "Caller.cs",
            code.find("Value").unwrap(),
            &|phase| {
                if matches!(phase, RepositoryPhase::Starting) {
                    permission.save(false).unwrap();
                }
            },
        );
        assert!(
            matches!(answer, Err(message) if message == "C# project loading is disabled for this workspace")
        );
    }
}
