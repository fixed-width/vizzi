//! Source counts from the same discovery policy as a full capture.
use serde::Serialize;
use std::{collections::BTreeMap, io};
use vizzi::source::{Directory, PermissionDenied};
use vizzi_core::policy::{Classification, SourceOnlyReason};

#[derive(Default, Clone, Copy, Serialize)]
pub(super) struct Size {
    pub files: u64,
    pub bytes: u64,
}

impl Size {
    fn include(&mut self, bytes: u64) {
        self.files += 1;
        self.bytes = self.bytes.saturating_add(bytes);
    }
}

#[derive(Serialize)]
pub(super) struct Folder {
    pub path: String,
    pub reason: &'static str,
    #[serde(flatten)]
    pub size: Size,
}

#[derive(Default, Serialize)]
pub(super) struct Inventory {
    #[serde(flatten)]
    pub size: Size,
    pub languages: BTreeMap<String, Size>,
    pub browse_only: Size,
    pub largest: Vec<Folder>,
    pub suggestions: Vec<Folder>,
    pub omitted: usize,
    pub oversized: usize,
    pub max_kib: u64,
    pub denied: PermissionDenied,
    #[serde(skip)]
    pub cargo: bool,
    #[serde(skip)]
    pub go_module: bool,
    #[serde(skip)]
    pub compilation: bool,
    #[serde(skip)]
    pub dotnet: bool,
}

fn suggestion(path: &str) -> Option<(&str, &'static str)> {
    // The outermost match owns the subtree, so choices have disjoint totals.
    let (directory, _) = path.rsplit_once('/')?;
    let mut end = 0;
    for part in directory.split('/') {
        end += part.len();
        let reason = match part {
            ".venv" | "venv" => "Likely Python virtual environment",
            "site-packages" => "Installed Python packages",
            "vendor" | "vendored" | "third_party" | "third-party" => "Likely vendored dependencies",
            "generated" | "__generated__" | "gen" => "Likely generated source",
            "dist" | "build" | "out" | "obj" => "Possible build output",
            _ => {
                end += 1;
                continue;
            }
        };
        return Some((&directory[..end], reason));
    }
    None
}

fn largest(folders: BTreeMap<String, Folder>) -> Vec<Folder> {
    let mut folders: Vec<_> = folders.into_values().collect();
    folders.sort_by(|a, b| b.size.bytes.cmp(&a.size.bytes).then(a.path.cmp(&b.path)));
    folders
}

fn add(folders: &mut BTreeMap<String, Folder>, path: &str, reason: &'static str, bytes: u64) {
    folders
        .entry(path.to_owned())
        .or_insert_with(|| Folder {
            path: path.into(),
            reason,
            size: Size::default(),
        })
        .size
        .include(bytes);
}

pub(super) fn inspect(
    directory: &Directory,
    max_kib: usize,
    csharp_solution: Option<&str>,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<Inventory> {
    let mut inventory = Inventory {
        compilation: ["compile_commands.json", "compile_flags.txt"]
            .iter()
            .any(|name| {
                std::fs::symlink_metadata(directory.root().join(name))
                    .is_ok_and(|metadata| metadata.is_file())
            }),
        ..Default::default()
    };
    let mut top = BTreeMap::new();
    let mut suggested = BTreeMap::new();
    let denied = directory
        .visit_sizes(cancelled, |path, classification, bytes| {
            let name = path.rsplit('/').next().unwrap_or(path);
            inventory.cargo |= name == "Cargo.toml";
            inventory.go_module |= matches!(name, "go.mod" | "go.work");
            inventory.dotnet |= match csharp_solution {
                Some(solution) => path == solution,
                None => {
                    name.ends_with(".csproj") || name.ends_with(".sln") || name.ends_with(".slnx")
                }
            };
            let language = match classification {
                Classification::Assigned { language, .. } => language.as_str(),
                Classification::SourceOnly {
                    reason:
                        SourceOnlyReason::Documentation
                        | SourceOnlyReason::AnalysisNotRequested
                        | SourceOnlyReason::ProjectMetadata,
                    ..
                } => {
                    inventory.browse_only.include(bytes);
                    return;
                }
                Classification::SourceOnly { language, .. } => {
                    language.as_deref().unwrap_or("unassigned")
                }
            };
            inventory.size.include(bytes);
            inventory
                .languages
                .entry(language.to_owned())
                .or_default()
                .include(bytes);
            if let Some((first, _)) = path.split_once('/') {
                add(&mut top, first, "", bytes);
            }
            if let Some((folder, reason)) = suggestion(path) {
                add(&mut suggested, folder, reason, bytes);
            }
            if classification.assigned_language().is_some() {
                let kib = bytes.div_ceil(1024);
                inventory.max_kib = inventory.max_kib.max(kib);
                inventory.oversized += usize::from(kib > max_kib as u64);
            }
        })?
        .ok_or_else(|| io::Error::new(io::ErrorKind::Interrupted, "Setup cancelled"))?;
    inventory.denied = denied;
    inventory.largest = largest(top);
    inventory.largest.truncate(8);
    inventory.suggestions = largest(suggested);
    inventory.omitted = inventory.suggestions.len().saturating_sub(128);
    inventory.suggestions.truncate(128);
    Ok(inventory)
}
