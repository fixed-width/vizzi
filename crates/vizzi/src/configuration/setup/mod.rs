//! Pre-index setup shared by the terminal and the local workspace.
mod edit;
mod inventory;
mod providers;
mod terminal;
mod web;

use super::{
    Options, ProviderOverrides,
    file::{Endpoint, Error},
};
use axum::http::StatusCode;
use inventory::Inventory;
use providers::Provider;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
};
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
    source_spool_mib: usize,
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
}

#[derive(Serialize)]
struct Report {
    inventory: Inventory,
    providers: Vec<Provider>,
    saved_exclusions: BTreeSet<String>,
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
            source_spool_mib: options.source_spool_mib,
            syntax_cache_mib: options.syntax_cache_mib,
            analysis_input_mib: options.analysis_input_mib,
            matrix: options.matrix.settings(),
            editor_sharing: options.language_servers.vscode_connection.is_some(),
            servers: options.language_servers.clone(),
            overrides: options.provider_overrides.clone(),
        }
    }

    fn inspect(
        &self,
        file: &Endpoint,
        saved: Choices,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Report, Error> {
        let mut policy = self.policy.clone();
        policy.exclusions.extend(saved.exclude.iter().cloned());
        let directory = Directory::with_policy(
            &self.root,
            policy,
            Arc::new(Languages::builtin().map_err(|e| invalid(e.to_string()))?),
        )
        .map_err(|e| invalid(e.to_string()))?;
        if directory.root() != self.root {
            return Err(invalid("The workspace root changed. Relaunch Vizzi."));
        }
        let inventory = inventory::inspect(
            &directory,
            self.matrix.max_file_kib,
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
        for path in &choices.exclude {
            let folder = self
                .inventory
                .suggestions
                .iter()
                .find(|s| &s.path == path)
                .ok_or_else(|| invalid(format!("Unknown exclusion suggestion {path:?}")))?;
            size.files -= folder.size.files;
            size.bytes = size.bytes.saturating_sub(folder.size.bytes);
        }
        let toml = edit::changes(self, choices).map_err(invalid)?;
        Ok(Preview {
            files: size.files,
            bytes: size.bytes,
            toml,
        })
    }

    fn save(
        &self,
        file: &Endpoint,
        choices: &Choices,
        overrides: &ProviderOverrides,
    ) -> Result<(), Error> {
        if let Some(message) = &self.blocked {
            return Err((StatusCode::CONFLICT, message.clone()));
        }
        let preview = self.preview(choices)?;
        if preview.toml.is_empty() {
            return Err(invalid("No changes selected."));
        }
        file.access(|target| {
            target.update(&self.revision, |text| {
                edit::merge(text, self, choices, overrides)
            })
        })
    }
}
