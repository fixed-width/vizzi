//! Look up known launchers without executing them or inspecting connection contents.
use super::inventory::Inventory;
use serde::Serialize;
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
};
use vizzi::language_servers::Configuration;

#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Status {
    Available,
    Configured,
    Missing,
    MissingConfigured,
    Editor,
    Local,
    Saved,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Available => "Found on PATH",
            Self::Configured => "Configured",
            Self::Missing => "Not on PATH",
            Self::MissingConfigured => "Configured launcher missing",
            Self::Editor => "Editor sharing",
            Self::Local => "Review PATH",
            Self::Saved => "Saved for next launch",
        }
    }
}

#[derive(Serialize)]
pub(super) struct Provider {
    pub id: &'static str,
    pub languages: Vec<&'static str>,
    pub command: String,
    pub status: Status,
    pub note: String,
}

fn executable(candidate: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    let path = if candidate.extension().is_none() {
        candidate.with_extension("exe")
    } else {
        candidate.to_owned()
    };
    #[cfg(windows)]
    let candidate = path.as_path();
    let meta = fs::metadata(candidate).ok()?;
    if !meta.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return None;
        }
    }
    Some(candidate.to_owned())
}

fn find(command: &Path) -> Option<PathBuf> {
    if command.components().count() != 1 || command.is_absolute() {
        return executable(command);
    }
    env::split_paths(&env::var_os("PATH")?).find_map(|dir| executable(&dir.join(command)))
}

fn project_tool(root: &Path, path: &Path) -> bool {
    !path.is_absolute()
        || path.starts_with(root)
        || path.canonicalize().is_ok_and(|p| p.starts_with(root))
}

type Launcher<'a> = (
    &'static str,
    &'static [&'static str],
    &'static str,
    &'a Option<PathBuf>,
);

pub(super) fn discover(
    root: &Path,
    inventory: &Inventory,
    servers: &Configuration,
    saved: &BTreeSet<String>,
) -> Vec<Provider> {
    let tools: [Launcher; 8] = [
        (
            "pyright",
            &["python"],
            "pyright-langserver",
            &servers.pyright,
        ),
        (
            "rust-analyzer",
            &["rust"],
            "rust-analyzer",
            &servers.rust_analyzer,
        ),
        (
            "typescript",
            &["javascript", "typescript", "tsx"],
            "tsc",
            &servers.typescript_server,
        ),
        (
            "clangd",
            &["c", "cpp", "unassigned"],
            "clangd",
            &servers.clangd,
        ),
        ("gopls", &["go"], "gopls", &servers.gopls),
        ("ruby-lsp", &["ruby"], "ruby-lsp", &servers.ruby_lsp),
        ("jdtls", &["java"], "jdtls", &servers.jdtls),
        ("csharp-ls", &["csharp"], "csharp-ls", &servers.csharp_ls),
    ];
    let mut result = Vec::new();
    for (id, names, command, configured) in tools {
        let languages: Vec<_> = names
            .iter()
            .copied()
            .filter(|name| inventory.languages.contains_key(*name))
            .collect();
        if languages.is_empty() && configured.is_none() && !saved.contains(id) {
            continue;
        }
        if let Some(editor) = &servers.vscode_connection {
            result.push(Provider {
                id,
                languages,
                command: "VS Code".into(),
                status: Status::Editor,
                note: if editor.is_file() {
                    "Editor sharing selected. Provider availability is checked on demand."
                } else {
                    "The editor connection file is missing. Restart provider sharing."
                }
                .into(),
            });
            continue;
        }
        let executable = configured.as_deref().unwrap_or_else(|| Path::new(command));
        let mut notes = Vec::<String>::new();
        let status = match (configured, find(executable)) {
            (Some(_), Some(_)) => Status::Configured,
            (Some(_), None) => Status::MissingConfigured,
            (None, _) if saved.contains(id) => Status::Saved,
            (None, None) => Status::Missing,
            (None, Some(path)) if project_tool(root, &path) => {
                notes.push(
                    "The first PATH match is local or relative. Review the launcher manually."
                        .into(),
                );
                Status::Local
            }
            (None, Some(_)) => Status::Available,
        };
        if languages.is_empty() {
            notes.push("No matching code was found in the selected source.".into());
        }
        match id {
            "rust-analyzer" if !inventory.cargo => notes.push("No Cargo.toml found.".into()),
            "pyright"
                if servers
                    .python_interpreter(root)
                    .as_deref()
                    .is_some_and(|p| find(p).is_none()) =>
            {
                notes.push("The selected Python interpreter is missing.".into())
            }
            "typescript" => notes.push("Requires TypeScript 7 or newer.".into()),
            "clangd"
                if servers
                    .compilation_database_path(root)
                    .is_some_and(|p| !p.is_file()) =>
            {
                notes.push("The selected compilation database is missing.".into())
            }
            "clangd" if servers.compilation_database.is_none() && !inventory.compilation => {
                notes.push("No compilation database or flags file at the root.".into())
            }
            "gopls" if !inventory.go_module => notes.push("No go.mod or go.work found.".into()),
            "csharp-ls" => {
                if !inventory.dotnet {
                    notes.push(match &servers.csharp_solution {
                        Some(solution) => format!("The selected solution {solution:?} is missing or excluded from the capture."),
                        None => "No C# project or solution found.".into(),
                    });
                }
                notes.push("Loading projects with MSBuild requires a separate decision.".into());
            }
            "jdtls" => {
                let mut unavailable = servers.unavailable_java_libraries(root);
                for library in unavailable.by_ref().take(8) {
                    notes.push(format!(
                        "Java library {library:?} is missing or unsupported."
                    ));
                }
                if unavailable.next().is_some() {
                    notes.push("More Java libraries are unavailable.".into());
                }
            }
            _ => {}
        }
        let prerequisite = match id {
            "gopls" => Some("go"),
            "rust-analyzer" => Some("cargo"),
            "jdtls" => Some("java"),
            "csharp-ls" => Some("dotnet"),
            "ruby-lsp" => Some("ruby"),
            _ => None,
        };
        if let Some(name) = prerequisite
            && find(Path::new(name)).is_none()
        {
            notes.push(format!("{name} was not found on PATH."));
        }
        result.push(Provider {
            id,
            languages,
            command: executable.to_string_lossy().into_owned(),
            status,
            note: notes.join(" "),
        });
    }
    result
}
