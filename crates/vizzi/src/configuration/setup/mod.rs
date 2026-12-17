//! Pre-index setup shared by the terminal and the local workspace.
mod edit;
mod inventory;
mod providers;
mod resources;
mod terminal;
mod web;

use super::{
    Options, Origin, ProviderOverrides,
    file::{Endpoint, Error},
};
use axum::http::StatusCode;
use inventory::Inventory;
use providers::Provider;
use resources::{Advice, Probe};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
};
use vizzi::cache;
use vizzi::{language_servers::Configuration, source::Directory};
use vizzi_core::{analysis::Languages, dependency_matrix::MatrixLimits, policy::PolicyConfig};

pub(crate) use terminal::Init;
pub(crate) use web::router;

fn display_path<S: serde::Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(&path.display())
}

#[derive(Serialize)]
pub(crate) struct Project {
    #[serde(serialize_with = "display_path")]
    root: PathBuf,
    #[serde(skip)]
    root_conflict: bool,
    selected: Option<String>,
    skipped: Option<(String, String)>,
    policy: PolicyConfig,
    matrix: MatrixLimits,
    workers: usize,
    workers_origin: Origin,
    source_spool_mib: usize,
    spool_origin: Origin,
    #[serde(skip)]
    cache: Option<PathBuf>,
    analysis_input_mib: usize,
    syntax_cache_mib: usize,
    editor_sharing: bool,
    #[serde(skip)]
    servers: Configuration,
    #[serde(skip)]
    overrides: ProviderOverrides,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Choices {
    exclude: BTreeSet<String>,
    enable: BTreeSet<String>,
    use_source_spool: bool,
}

#[derive(Serialize)]
struct Report {
    inventory: Inventory,
    providers: Vec<Provider>,
    saved_exclusions: BTreeSet<String>,
    spool_saved: bool,
    spool_origin: Origin,
    // Free space and available memory vary between tabs. Only the inventory
    // and file revision determine the proposed TOML and its identity.
    #[serde(skip)]
    probe: Probe,
    destination: Option<String>,
    create: bool,
    blocked: Option<String>,
    #[serde(skip)]
    revision: String,
}

#[derive(Serialize)]
struct Preview {
    files: u64,
    bytes: u64,
    toml: String,
    resources: Advice,
    resource_note: &'static str,
    #[serde(skip)]
    selected_spool_mib: Option<u64>,
}

fn invalid(message: impl Into<String>) -> Error {
    (StatusCode::BAD_REQUEST, message.into())
}

impl Project {
    pub(crate) fn new(options: &Options, root: PathBuf, policy: PolicyConfig) -> Self {
        let root_conflict = options
            .configured_root
            .as_ref()
            .is_some_and(|configured| configured.canonicalize().ok().as_ref() != Some(&root));
        Self {
            root_conflict,
            root,
            policy,
            selected: options
                .selected_file
                .as_ref()
                .map(|(file, _)| file.display().to_string()),
            skipped: options
                .skipped_file
                .as_ref()
                .map(|(file, reason)| (file.display().to_string(), reason.clone())),
            workers: options.workers,
            workers_origin: options.workers_origin,
            spool_origin: options.spool_origin,
            cache: options.cache.clone(),
            source_spool_mib: options.source_spool_mib,
            syntax_cache_mib: options.syntax_cache_mib,
            analysis_input_mib: options.analysis_input_mib,
            matrix: options.matrix.settings(),
            editor_sharing: options.language_servers.vscode_connection.is_some(),
            servers: options.language_servers.clone(),
            overrides: options.provider_overrides.clone(),
        }
    }

    fn cache_path(&self) -> Option<PathBuf> {
        match &self.cache {
            Some(path) => cache::external_path(path, &self.root),
            None => cache::default_path(&self.root),
        }
        .ok()
    }

    fn directory(&self, policy: PolicyConfig) -> Result<Directory, Error> {
        let directory = Directory::with_policy(
            &self.root,
            policy,
            Arc::new(Languages::builtin().map_err(|e| invalid(e.to_string()))?),
        )
        .map_err(|e| invalid(e.to_string()))?;
        if directory.root() != self.root {
            return Err(invalid("The workspace root changed. Relaunch Vizzi."));
        }
        Ok(directory)
    }

    fn inspect(
        &self,
        file: &Endpoint,
        saved: Choices,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Report, Error> {
        let mut policy = self.policy.clone();
        policy.exclusions.extend(saved.exclude.iter().cloned());
        let directory = self.directory(policy)?;
        let inventory = inventory::inspect(
            &directory,
            self.matrix.max_file_kib,
            self.analysis_input_mib,
            self.servers.csharp_solution.as_deref(),
            cancelled,
        )
        .map_err(|e| invalid(e.to_string()))?;
        let providers = providers::discover(&self.root, &inventory, &self.servers, &saved.enable);
        let destination = file.access(|target| {
            if self.root_conflict {
                return Err(invalid("The selected configuration sets a different workspace root. Use the configured root to save setup choices."));
            }
            target.read()?;
            Ok((
                target.path.display().to_string(),
                target.expected.is_none(),
                target.revision.clone(),
            ))
        });
        let (destination, create, revision, blocked) = match destination {
            Ok((path, create, revision)) => (Some(path), create, revision, None),
            Err((_, message)) => (None, false, String::new(), Some(message)),
        };
        Ok(Report {
            inventory,
            providers,
            probe: Probe::new(self.cache_path()),
            spool_saved: saved.use_source_spool,
            spool_origin: self.spool_origin,
            saved_exclusions: saved.exclude,
            destination,
            create,
            revision,
            blocked,
        })
    }
}

impl Report {
    fn preview(&self, choices: &Choices) -> Result<Preview, Error> {
        let mut size = self.inventory.size;
        let mut inputs = self.inventory.inputs;
        for path in &choices.exclude {
            let folder = self
                .inventory
                .suggestions
                .iter()
                .find(|s| &s.path == path)
                .ok_or_else(|| invalid(format!("Unknown exclusion suggestion {path:?}")))?;
            size.files -= folder.size.files;
            size.bytes = size.bytes.saturating_sub(folder.size.bytes);
            inputs.exclude(folder.inputs);
        }
        let resources = Advice::for_selection(
            self.probe.machine,
            inputs,
            self.spool_origin,
            self.spool_saved,
            self.inventory.denied.count != 0,
        );
        let spool = resources
            .selected_mib(choices.use_source_spool)
            .map_err(invalid)?;
        let toml = edit::changes(self, choices, spool).map_err(invalid)?;
        Ok(Preview {
            files: size.files,
            bytes: size.bytes,
            toml,
            resource_note: resources.explanation(),
            selected_spool_mib: spool,
            resources,
        })
    }

    fn verify_spool(
        &self,
        project: &Project,
        choices: &Choices,
        persisted: PolicyConfig,
        advice: &Advice,
        capacity: u64,
    ) -> Result<(), Error> {
        let mut policy = project.policy.clone();
        policy
            .exclusions
            .extend(self.saved_exclusions.union(&choices.exclude).cloned());
        let selected = project.directory(policy)?;
        let measure = |directory: &Directory| {
            inventory::spool_bytes(directory).map_err(|error| {
                (StatusCode::CONFLICT, format!("Could not recheck source size ({error}). Rescan before saving disk backing."))
            })
        };
        if measure(&selected)? != advice.inputs.source_bytes {
            return Err((
                StatusCode::CONFLICT,
                "Source size changed. Rescan and review the new disk capacity before saving."
                    .into(),
            ));
        }

        // Launch-only exclusions and C-family roots may disappear on restart.
        let next = project.directory(persisted)?;
        if selected.policy().id() != next.policy().id() {
            let bytes = measure(&next)?;
            if bytes > advice.inputs.source_bytes
                && resources::spool_capacity(bytes) != Some(capacity)
            {
                return Err((
                    StatusCode::CONFLICT,
                    "The saved configuration needs more space without temporary source filters. \
                     Save the necessary source.exclude or source.c-family-roots settings, \
                     or run setup without those flags."
                        .into(),
                ));
            }
        }
        let disk = advice
            .storage_mib
            .expect("a selected spool includes staging");
        if !self.probe.check_disk(project.cache_path().as_deref(), disk) {
            return Err((
                StatusCode::CONFLICT,
                "Cache space changed or is unavailable. Rescan before saving disk backing.".into(),
            ));
        }
        Ok(())
    }

    fn save(&self, file: &Endpoint, choices: &Choices, project: &Project) -> Result<(), Error> {
        if let Some(message) = &self.blocked {
            return Err((StatusCode::CONFLICT, message.clone()));
        }
        let preview = self.preview(choices)?;
        if preview.toml.is_empty() {
            return Err(invalid("No changes selected."));
        }
        let spool = preview.selected_spool_mib;
        // Do not hold the shared settings lock during the metadata walk.
        // update rechecks this revision and the file contents before writing.
        let before = file.access(|target| Ok(target.read_revision(&self.revision)?.0))?;
        let (edited, persisted) =
            edit::merge(&before, self, choices, spool, &project.overrides).map_err(invalid)?;
        if let Some(capacity) = spool {
            self.verify_spool(project, choices, persisted, &preview.resources, capacity)?;
        }
        file.access(|target| target.update(&self.revision, |_| Ok(edited)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn stale_spool_proposal_does_not_change_the_launch_file() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("source");
        fs::create_dir_all(root.join("vendor")).unwrap();
        fs::write(root.join("lib.rs"), "fn demo() {}").unwrap();
        fs::write(root.join("vendor/main.py"), "pass").unwrap();
        let config = root.join("settings.toml");
        let initial = "storage.cache = '../cache' # unchanged\n";
        fs::write(&config, initial).unwrap();
        let options = Options::from_file(&config).unwrap();
        let project = Project::new(&options, root.clone(), options.policy().unwrap());
        let file = Endpoint::new(root.clone(), options.selected_file, 0).unwrap();
        let choices = Choices {
            exclude: BTreeSet::from(["vendor".to_string()]),
            use_source_spool: true,
            ..Default::default()
        };
        let report = project
            .inspect(&file, Choices::default(), &|| false)
            .unwrap();
        assert_eq!(
            report.preview(&choices).unwrap().selected_spool_mib,
            Some(1)
        );
        fs::write(root.join("new.ts"), vec![b' '; 2 * 1024 * 1024]).unwrap();
        let (status, message) = report.save(&file, &choices, &project).unwrap_err();
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(message.contains("Rescan"), "{message}");
        assert_eq!(fs::read_to_string(&config).unwrap(), initial);
        let refreshed = project
            .inspect(&file, Choices::default(), &|| false)
            .unwrap();
        assert_eq!(
            refreshed.preview(&choices).unwrap().selected_spool_mib,
            Some(5)
        );
        fs::write(root.join("vendor/new.go"), vec![b' '; 2 * 1024 * 1024]).unwrap();
        fs::write(root.join("data.json"), vec![b' '; 2 * 1024 * 1024]).unwrap();
        refreshed.save(&file, &choices, &project).unwrap();
        assert_eq!(Options::from_file(&config).unwrap().source_spool_mib, 5);
    }
}
