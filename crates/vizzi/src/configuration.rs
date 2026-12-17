//! Native launch settings and command-line overrides.
pub(super) mod file;
pub(super) mod scan;
pub(super) mod setup;
use serde::Deserialize;
#[cfg(unix)]
use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
use std::{
    fs::{self, File},
    io::{self, ErrorKind, IsTerminal, Read, Write},
    path::{Path, PathBuf},
};
use vizzi::trust::{Decision, Scope};
use vizzi::{application::MatrixCacheLimits, language_servers::Configuration};
use vizzi_core::dependency_matrix::{MatrixLimits, ScanMode};
use vizzi_core::policy::{Assignment, FamilyLanguage, PolicyConfig};

const FILE_BYTES: u64 = 1024 * 1024;
const GIT_PATH_BYTES: u64 = 1024 * 1024;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Limits {
    workers: Option<usize>,
    syntax_cache_mib: usize,
    analysis_input_mib: usize,
    source_spool_mib: Option<usize>,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    dependency_matrix: DependencyMatrixLimits,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Compare {
    pub base: Option<String>,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub(super) struct DependencyMatrixLimits {
    pub scan: ScanMode,
    #[serde(deserialize_with = "matrix_file_limit")]
    pub max_file_kib: usize,
    pub semantic_positions_per_file: Option<usize>,
    pub external_columns: usize,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    pub cache: MatrixCacheLimits,
}

fn matrix_file_limit<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<usize, D::Error> {
    let value = usize::deserialize(deserializer)?;
    if !(1..=32768).contains(&value) {
        return Err(serde::de::Error::custom(
            "max-file-kib must be between 1 and 32768",
        ));
    }
    Ok(value)
}

impl DependencyMatrixLimits {
    pub fn settings(&self) -> MatrixLimits {
        MatrixLimits {
            scan: self.scan,
            max_file_kib: self.max_file_kib,
            semantic_positions_per_file: self.semantic_positions_per_file,
            external_columns: self.external_columns,
        }
    }
}

impl Default for DependencyMatrixLimits {
    fn default() -> Self {
        let defaults = MatrixLimits::default();
        Self {
            scan: defaults.scan,
            max_file_kib: defaults.max_file_kib,
            semantic_positions_per_file: defaults.semantic_positions_per_file,
            external_columns: defaults.external_columns,
            cache: MatrixCacheLimits::default(),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct FileConfig {
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    workspace: Workspace,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    storage: Storage,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    source: Source,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    server: Server,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    editor: Editor,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    compare: Compare,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    limits: Limits,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    language_servers: Providers,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Workspace {
    root: Option<PathBuf>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Storage {
    cache: Option<PathBuf>,
    matrix_cache_file: Option<PathBuf>,
    state_file: Option<PathBuf>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Source {
    c_family_roots: Vec<String>,
    exclude: Vec<String>,
    syntax_language: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Server {
    port: Option<u16>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Editor {
    code: Option<PathBuf>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Providers {
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    rust_analyzer: Tool,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    ruby_lsp: Tool,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    gopls: Tool,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    typescript: Tool,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    pyright: Pyright,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    clangd: Clangd,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    csharp_ls: CsharpLs,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    jdtls: Jdtls,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    vscode: VsCode,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Tool {
    executable: Option<PathBuf>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Pyright {
    executable: Option<PathBuf>,
    python_path: Option<PathBuf>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Clangd {
    executable: Option<PathBuf>,
    compile_commands: Option<PathBuf>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct CsharpLs {
    executable: Option<PathBuf>,
    solution: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct Jdtls {
    executable: Option<PathBuf>,
    source_roots: Vec<String>,
    libraries: Vec<PathBuf>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct VsCode {
    connection: Option<PathBuf>,
}

const DEFAULT_WORKERS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
enum Origin {
    Automatic,
    Config,
    CommandLine,
}

impl Origin {
    fn from_file(value: Option<usize>) -> Self {
        if value.is_some() {
            Self::Config
        } else {
            Self::Automatic
        }
    }
}

fn automatic_workers(cpus: Option<usize>) -> usize {
    cpus.unwrap_or(DEFAULT_WORKERS).min(DEFAULT_WORKERS)
}

#[derive(Deserialize)]
#[serde(from = "FileConfig")]
pub(super) struct Options {
    configured_root: Option<PathBuf>,
    provider_overrides: ProviderOverrides,
    pub skipped_file: Option<(PathBuf, String)>,
    pub init: Option<setup::Init>,
    pub selected_file: Option<(PathBuf, blake3::Hash)>,
    pub root: Option<PathBuf>,
    pub cache: Option<PathBuf>,
    pub matrix_cache_file: Option<PathBuf>,
    pub matrix: DependencyMatrixLimits,
    pub compare: Compare,
    pub workers: usize,
    workers_origin: Origin,
    spool_origin: Origin,
    pub port: Option<u16>,
    pub syntax_cache_mib: usize,
    pub analysis_input_mib: usize,
    pub source_spool_mib: usize,
    pub state_file: Option<PathBuf>,
    pub editor_code: PathBuf,
    pub editor_connection: Option<PathBuf>,
    pub language_servers: Configuration,
    pub csharp_cli_opt_in: bool,
    c_family_root: Vec<String>,
    exclude_source: Vec<String>,
    syntax_language: Vec<String>,
    pub stdio: bool,
    pub once: bool,
}
impl Default for Options {
    fn default() -> Self {
        FileConfig::default().into()
    }
}

impl From<FileConfig> for Options {
    fn from(file: FileConfig) -> Self {
        let providers = file.language_servers;
        Self {
            configured_root: None,
            provider_overrides: ProviderOverrides::default(),
            skipped_file: None,
            init: None,
            selected_file: None,
            root: file.workspace.root,
            cache: file.storage.cache,
            matrix_cache_file: file.storage.matrix_cache_file,
            state_file: file.storage.state_file,
            matrix: file.limits.dependency_matrix,
            compare: file.compare,
            workers: file.limits.workers.unwrap_or(DEFAULT_WORKERS),
            workers_origin: Origin::from_file(file.limits.workers),
            spool_origin: Origin::from_file(file.limits.source_spool_mib),
            port: file.server.port,
            syntax_cache_mib: file.limits.syntax_cache_mib,
            analysis_input_mib: file.limits.analysis_input_mib,
            source_spool_mib: file.limits.source_spool_mib.unwrap_or_default(),
            editor_code: file.editor.code.unwrap_or_else(|| "code".into()),
            editor_connection: None,
            language_servers: Configuration {
                rust_analyzer: providers.rust_analyzer.executable,
                ruby_lsp: providers.ruby_lsp.executable,
                gopls: providers.gopls.executable,
                typescript_server: providers.typescript.executable,
                pyright: providers.pyright.executable,
                python_path: providers.pyright.python_path,
                clangd: providers.clangd.executable,
                compilation_database: providers.clangd.compile_commands,
                csharp_ls: providers.csharp_ls.executable,
                csharp_solution: providers.csharp_ls.solution,
                jdtls: providers.jdtls.executable,
                java_source_roots: providers.jdtls.source_roots,
                java_libraries: providers.jdtls.libraries,
                vscode_connection: providers.vscode.connection,
            },
            csharp_cli_opt_in: false,
            c_family_root: file.source.c_family_roots,
            exclude_source: file.source.exclude,
            syntax_language: file.source.syntax_language,
            stdio: false,
            once: false,
        }
    }
}

fn config_in(directory: &Path) -> Result<Option<PathBuf>, String> {
    let candidate = directory.join("vizzi.toml");
    match fs::symlink_metadata(&candidate) {
        Ok(_) => Ok(Some(candidate)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!(
            "Cannot find config {}: {error}",
            candidate.display()
        )),
    }
}

fn git_path(file: &Path, prefix: &[u8]) -> Option<PathBuf> {
    if !file.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(file)
        .ok()?
        .take(GIT_PATH_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > GIT_PATH_BYTES {
        return None;
    }
    let target = bytes.strip_prefix(prefix)?;
    let end = target
        .iter()
        .rposition(|byte| !matches!(byte, b'\r' | b'\n'))?
        + 1;
    let target = &target[..end];
    if target.contains(&0) {
        return None;
    }
    #[cfg(unix)]
    let target = OsStr::from_bytes(target);
    #[cfg(not(unix))]
    let target = std::str::from_utf8(target).ok()?;
    Some(file.parent()?.join(target))
}

fn git_common_directory(directory: &Path) -> Option<PathBuf> {
    if !directory.join("HEAD").is_file() {
        return None;
    }
    let common_file = directory.join("commondir");
    let common = match fs::symlink_metadata(&common_file) {
        Ok(_) => git_path(&common_file, b""),
        Err(error) if error.kind() == ErrorKind::NotFound => Some(directory.to_path_buf()),
        Err(_) => None,
    }?;
    if !common.join("objects").is_dir() || !common.join("refs").is_dir() {
        return None;
    }
    fs::canonicalize(common).ok()
}

struct Checkout<'a> {
    root: &'a Path,
    metadata: PathBuf,
    shared: bool,
}

fn checkout(cwd: &Path) -> Option<Checkout<'_>> {
    for directory in cwd.ancestors() {
        let marker = directory.join(".git");
        let metadata = match fs::symlink_metadata(&marker) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(_) => return None,
        };
        let admin = if fs::metadata(&marker).ok()?.is_dir() {
            fs::canonicalize(&marker).ok()?
        } else {
            fs::canonicalize(git_path(&marker, b"gitdir: ")?).ok()?
        };
        let common = git_common_directory(&admin)?;
        let shared = if metadata.is_dir() {
            admin == common
        } else {
            metadata.is_file()
                && admin.parent() == Some(common.join("worktrees").as_path())
                && git_path(&admin.join("gitdir"), b"").is_some_and(|backlink| {
                    fs::canonicalize(backlink).ok().as_ref() == Some(&marker)
                })
        };
        return Some(Checkout {
            root: directory,
            metadata: if shared { common } else { admin },
            shared,
        });
    }
    None
}

struct Discovery {
    file: Option<PathBuf>,
    root: PathBuf,
    checkout_metadata: Option<PathBuf>,
    shared: bool,
}

impl Discovery {
    fn scope(&self) -> Result<Scope, String> {
        match self.checkout_metadata.as_deref() {
            Some(metadata) if self.shared => Scope::for_directory(metadata, None),
            metadata => Scope::for_directory(&self.root, metadata),
        }
    }

    fn local_file(&self) -> Option<PathBuf> {
        let resolved = fs::canonicalize(self.file.as_ref()?).ok()?;
        resolved.starts_with(&self.root).then_some(resolved)
    }

    fn saved_trust(&self) -> Result<(Scope, Decision), String> {
        let scope = self.scope()?;
        let decision = scope.decision()?;
        Ok((scope, decision))
    }
}

fn discover_config() -> Result<Discovery, String> {
    let cwd =
        std::env::current_dir().map_err(|e| format!("Cannot determine current directory: {e}"))?;
    discover_at(&cwd)
}
fn discover_at(cwd: &Path) -> Result<Discovery, String> {
    let cwd = fs::canonicalize(cwd).map_err(|e| format!("Cannot resolve {cwd:?}: {e}"))?;
    let checkout = checkout(&cwd);
    let root = checkout
        .as_ref()
        .map_or(cwd.as_path(), |checkout| checkout.root);
    let mut file = None;
    for directory in cwd.ancestors().take_while(|dir| dir.starts_with(root)) {
        file = config_in(directory)?;
        if file.is_some() {
            break;
        }
    }
    Ok(Discovery {
        file,
        root: root.to_path_buf(),
        shared: checkout.as_ref().is_some_and(|checkout| checkout.shared),
        checkout_metadata: checkout.map(|checkout| checkout.metadata),
    })
}

fn resolve_path(base: Option<&Path>, value: &mut PathBuf) -> Result<(), String> {
    if let Some(suffix) = value
        .to_str()
        .and_then(|path| path.strip_prefix('~'))
        .filter(|suffix| suffix.is_empty() || suffix.starts_with(std::path::is_separator))
    {
        let mut home = std::env::home_dir()
            .filter(|home| home.is_absolute())
            .ok_or_else(|| format!("Cannot determine home directory for {value:?}"))?;
        // Preserve trailing separators, which affect how the OS opens paths.
        home.as_mut_os_string().push(suffix);
        *value = home;
    } else if let Some(base) = base.filter(|_| value.is_relative()) {
        *value = base.join(&*value);
    }
    Ok(())
}

fn resolve_executable(base: &Path, value: &mut PathBuf) -> Result<(), String> {
    resolve_path((value.components().count() > 1).then_some(base), value)
}

impl Options {
    fn from_file(file: &Path) -> Result<Self, String> {
        let file = std::path::absolute(file).map_err(|e| e.to_string())?;
        let read = || -> Result<Self, Box<dyn std::error::Error>> {
            if !fs::metadata(&file)?.is_file() {
                return Err("configuration must be a regular file".into());
            }
            let input = File::open(&file)?;
            let mut text = String::new();
            input.take(FILE_BYTES + 1).read_to_string(&mut text)?;
            if text.len() as u64 > FILE_BYTES {
                return Err("configuration exceeds 1 MiB".into());
            }
            let mut options: Self = toml::from_str(&text)?;
            options.selected_file = Some((file.clone(), blake3::hash(text.as_bytes())));
            Ok(options)
        };
        let mut options = read().map_err(|e| e.to_string())?;
        let base = file.parent().ok_or("Config file has no parent directory")?;
        for value in [
            &mut options.root,
            &mut options.cache,
            &mut options.matrix_cache_file,
            &mut options.state_file,
            &mut options.language_servers.compilation_database,
            &mut options.language_servers.vscode_connection,
        ]
        .into_iter()
        .flatten()
        {
            resolve_path(Some(base), value)?;
        }
        for value in &mut options.language_servers.java_libraries {
            resolve_path(Some(base), value)?;
        }
        for value in [
            &mut options.language_servers.rust_analyzer,
            &mut options.language_servers.pyright,
            &mut options.language_servers.ruby_lsp,
            &mut options.language_servers.gopls,
            &mut options.language_servers.clangd,
            &mut options.language_servers.typescript_server,
            &mut options.language_servers.csharp_ls,
            &mut options.language_servers.jdtls,
            &mut options.language_servers.python_path,
        ]
        .into_iter()
        .flatten()
        {
            resolve_executable(base, value)?;
        }
        resolve_executable(base, &mut options.editor_code)?;
        options.configured_root = options.root.clone();
        Ok(options)
    }

    pub fn policy(&self) -> Result<PolicyConfig, String> {
        let assignments = self
            .syntax_language
            .iter()
            .map(|rule| {
                let (scope, language) = rule
                    .rsplit_once('=')
                    .ok_or("--syntax-language needs SCOPE=c|cpp")?;
                let language = match language {
                    "c" => FamilyLanguage::C,
                    "cpp" => FamilyLanguage::Cpp,
                    _ => return Err("syntax language must be c or cpp".to_owned()),
                };
                Ok(Assignment {
                    scope: scope.into(),
                    language,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(PolicyConfig {
            c_family_roots: self.c_family_root.clone(),
            exclusions: self.exclude_source.clone(),
            assignments,
        })
    }
}

pub(super) enum Invocation {
    Help,
    Version,
    Done,
    Launch(Box<Options>),
}

fn trust_command(command: &str, arguments: &[String]) -> Result<Invocation, String> {
    let discovery = discover_config()?;
    if command == "trust" && arguments == ["--status"] {
        let status = discovery
            .local_file()
            .and_then(|_| discovery.saved_trust().ok());
        println!(
            "{}",
            serde_json::json!({
                "file": discovery.file.as_ref().map(|path| path.to_string_lossy()),
                "decision": status.as_ref().map(|(_, decision)| decision),
                "scope": status.as_ref().map(|(scope, _)| &scope.key),
            })
        );
        return Ok(Invocation::Done);
    }

    let scope = discovery.scope()?;
    let decision = match (command, arguments) {
        ("trust", []) => Decision::Trusted,
        ("untrust", []) => Decision::Undecided,
        ("trust", [choice, key]) if matches!(choice.as_str(), "--accept" | "--defaults") => {
            if *key != scope.key || discovery.local_file().is_none() {
                return Err(
                    "The project changed while choosing config trust. Open it again.".into(),
                );
            }
            if choice == "--accept" {
                Decision::Trusted
            } else {
                Decision::Defaults
            }
        }
        _ => return Err(format!("Usage: vizzi {command}")),
    };
    scope.save(decision)?;
    let action = match decision {
        Decision::Trusted => "Trusted config discovery in",
        Decision::Defaults => "Saved the choice to use defaults in",
        Decision::Undecided => "Cleared config trust in",
    };
    eprintln!("Vizzi: {action} {:?}", discovery.root);
    Ok(Invocation::Done)
}

fn prompt_for_trust(file: &Path, root: &Path) -> Result<Option<Decision>, String> {
    eprint!("Vizzi found {file:?}. Trust the config and its tools in {root:?}? [y/N] ");
    io::stderr().flush().map_err(|error| error.to_string())?;
    let mut response = String::new();
    if io::stdin()
        .read_line(&mut response)
        .map_err(|error| error.to_string())?
        == 0
    {
        return Ok(None);
    }
    Ok(Some(match response.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" => Decision::Trusted,
        _ => Decision::Defaults,
    }))
}

fn select_config(
    explicit: Option<PathBuf>,
    trusted_folder: Option<PathBuf>,
    interactive: bool,
    init_root: Option<&Path>,
) -> Result<Options, String> {
    let discover = || init_root.map_or_else(discover_config, discover_at);
    let skipped = |file: &Path, why: &str| Options {
        skipped_file: Some((file.to_owned(), why.to_string())),
        ..Default::default()
    };
    let file = if let Some(file) = explicit {
        std::path::absolute(file).map_err(|error| error.to_string())?
    } else {
        let discovery = discover()?;
        let Some(file) = discovery.file.as_ref() else {
            return Ok(Options::default());
        };
        let Some(resolved) = discovery.local_file() else {
            eprintln!("Vizzi: skipped config {file:?}. It must resolve within the project.");
            return Ok(skipped(file, "Outside the project"));
        };
        let editor_trusted = trusted_folder
            .map(fs::canonicalize)
            .transpose()
            .map_err(|error| format!("Cannot resolve trusted workspace: {error}"))?
            .is_some_and(|folder| file.starts_with(&folder) && resolved.starts_with(folder));
        if !editor_trusted {
            let (scope, mut decision) = match discovery.saved_trust() {
                Ok(saved) => saved,
                Err(error) => {
                    eprintln!("Vizzi: skipped config {file:?} ({error}).");
                    return Ok(skipped(file, "Trust information unavailable"));
                }
            };
            if decision == Decision::Undecided
                && interactive
                && let Some(choice) = prompt_for_trust(file, &discovery.root)?
            {
                let current = discover()?;
                if current.file.as_ref() != Some(file)
                    || current.local_file().as_ref() != Some(&resolved)
                    || current.scope()?.key != scope.key
                {
                    return Err(
                        "The project changed while choosing config trust. Launch again.".into(),
                    );
                }
                scope.save(choice)?;
                decision = choice;
            }
            if decision != Decision::Trusted {
                let reason = match decision {
                    Decision::Defaults => "saved choice to use defaults",
                    _ => "project has not been trusted",
                };
                eprintln!("Vizzi: skipped config {file:?} ({reason}).");
                return Ok(skipped(file, reason));
            }
        }
        file.clone()
    };
    let options = Options::from_file(&file)
        .map_err(|e| format!("Cannot load config {}: {e}", file.display()))?;
    eprintln!("Vizzi: loaded config {file:?}");
    Ok(options)
}

// Replay the same provider flags when validating a proposed configuration.
// Editor sharing replaces the whole file selection before other flags apply.
#[derive(Clone, Default)]
struct ProviderOverrides(Vec<(String, String)>);

impl ProviderOverrides {
    fn apply(&self, servers: &mut Configuration) {
        if self.0.iter().any(|(key, _)| key == "--vscode-connection") {
            *servers = Configuration::default();
        }
        for (argument, value) in &self.0 {
            let value = value.as_str();
            match argument.as_str() {
                "--rust-analyzer" => servers.rust_analyzer = Some(value.into()),
                "--pyright" => servers.pyright = Some(value.into()),
                "--ruby-lsp" => servers.ruby_lsp = Some(value.into()),
                "--gopls" => servers.gopls = Some(value.into()),
                "--clangd" => servers.clangd = Some(value.into()),
                "--typescript-server" => servers.typescript_server = Some(value.into()),
                "--csharp-ls" => servers.csharp_ls = Some(value.into()),
                "--csharp-solution" => servers.csharp_solution = Some(value.into()),
                "--jdtls" => servers.jdtls = Some(value.into()),
                "--java-source-root" => servers.java_source_roots.push(value.into()),
                "--java-library" => servers.java_libraries.push(value.into()),
                "--python-path" => servers.python_path = Some(value.into()),
                "--compile-commands" => servers.compilation_database = Some(value.into()),
                "--vscode-connection" => servers.vscode_connection = Some(value.into()),
                _ => unreachable!("validated provider option"),
            }
        }
    }
}

pub(super) fn load(arguments: impl Iterator<Item = String>) -> Result<Invocation, String> {
    let arguments: Vec<_> = arguments.collect();
    if arguments
        .iter()
        .any(|arg| matches!(arg.as_str(), "--help" | "-h"))
    {
        return Ok(Invocation::Help);
    }
    if let Some((command, arguments)) = arguments.split_first()
        && matches!(command.as_str(), "trust" | "untrust")
    {
        return trust_command(command, arguments);
    }
    let mut arguments = arguments.into_iter();
    let mut init = if arguments
        .as_slice()
        .first()
        .is_some_and(|arg| arg == "init")
    {
        arguments.next();
        Some(setup::Init::default())
    } else {
        None
    };
    let mut overrides = Vec::new();
    let mut config = None;
    let mut trusted_folder = None;
    while let Some(argument) = arguments.next() {
        if let Some(command) = &mut init
            && command.parse(&argument, &mut arguments)?
        {
            continue;
        }
        if argument == "--version" {
            return Ok(Invocation::Version);
        }
        if matches!(argument.as_str(), "--once" | "--stdio") {
            overrides.push((argument, String::new()));
            continue;
        }
        if !matches!(
            argument.as_str(),
            "--config"
                | "--trusted-workspace"
                | "--root"
                | "--cache"
                | "--matrix-cache-file"
                | "--workers"
                | "--port"
                | "--default-port"
                | "--syntax-cache-mib"
                | "--analysis-input-mib"
                | "--source-spool-mib"
                | "--state-file"
                | "--investigation-file"
                | "--editor-code"
                | "--editor-connection"
                | "--rust-analyzer"
                | "--pyright"
                | "--ruby-lsp"
                | "--gopls"
                | "--clangd"
                | "--typescript-server"
                | "--csharp-ls"
                | "--csharp-solution"
                | "--jdtls"
                | "--java-source-root"
                | "--java-library"
                | "--python-path"
                | "--compile-commands"
                | "--c-family-root"
                | "--exclude-source"
                | "--syntax-language"
                | "--vscode-connection"
        ) {
            return Err(format!("unknown argument: {argument}"));
        }
        let value = arguments
            .next()
            .ok_or_else(|| format!("{argument} needs a value"))?;
        match argument.as_str() {
            "--config" => {
                if config.replace(PathBuf::from(value)).is_some() {
                    return Err("choose one --config file".into());
                }
            }
            "--trusted-workspace" => trusted_folder = Some(PathBuf::from(value)),
            _ => overrides.push((argument, value)),
        }
    }
    let diagnostic = overrides
        .iter()
        .any(|(argument, _)| matches!(argument.as_str(), "--once" | "--stdio"));
    if diagnostic && init.is_some() {
        return Err("init cannot be combined with --once or --stdio".into());
    }
    let prompt_trust =
        !diagnostic && init.is_none() && io::stdin().is_terminal() && io::stderr().is_terminal();
    let init_root = init.as_ref().and_then(|_| {
        overrides
            .iter()
            .rev()
            .find(|(key, _)| key == "--root")
            .map(|(_, value)| Path::new(value))
    });
    let mut options = select_config(config, trusted_folder, prompt_trust, init_root)?;
    options.init = init;

    for (argument, value) in overrides {
        let invalid = |e| format!("Invalid {argument}: {e}");
        match argument.as_str() {
            "--root" => options.root = Some(value.into()),
            "--cache" => options.cache = Some(value.into()),
            "--matrix-cache-file" => options.matrix_cache_file = Some(value.into()),
            "--workers" => {
                options.workers = value.parse().map_err(invalid)?;
                options.workers_origin = Origin::CommandLine;
            }
            "--port" => options.port = Some(value.parse().map_err(invalid)?),
            "--default-port" => {
                options.port.get_or_insert(value.parse().map_err(invalid)?);
            }
            "--syntax-cache-mib" => options.syntax_cache_mib = value.parse().map_err(invalid)?,
            "--analysis-input-mib" => {
                options.analysis_input_mib = value.parse().map_err(invalid)?
            }
            "--source-spool-mib" => {
                options.source_spool_mib = value.parse().map_err(invalid)?;
                options.spool_origin = Origin::CommandLine;
            }
            "--state-file" | "--investigation-file" => options.state_file = Some(value.into()),
            "--editor-code" => options.editor_code = value.into(),
            "--editor-connection" => options.editor_connection = Some(value.into()),
            "--c-family-root" => options.c_family_root.push(value),
            "--exclude-source" => options.exclude_source.push(value),
            "--syntax-language" => options.syntax_language.push(value),
            "--once" => options.once = true,
            "--stdio" => options.stdio = true,
            _ => {
                options.csharp_cli_opt_in |= argument == "--csharp-ls";
                options.provider_overrides.0.push((argument, value));
            }
        }
    }
    options
        .provider_overrides
        .apply(&mut options.language_servers);
    if options.once && options.stdio {
        return Err("choose either --once or --stdio".into());
    }
    if options.workers_origin == Origin::Automatic {
        options.workers =
            automatic_workers(std::thread::available_parallelism().ok().map(usize::from));
    }
    if !(1..=32).contains(&options.workers) {
        return Err("--workers must be between 1 and 32".into());
    }
    for (name, value) in [
        ("syntax-cache-mib", options.syntax_cache_mib),
        ("analysis-input-mib", options.analysis_input_mib),
        ("source-spool-mib", options.source_spool_mib),
    ] {
        if value.checked_mul(1024 * 1024).is_none() {
            return Err(format!("--{name} exceeds byte capacity"));
        }
    }
    options.language_servers.validate()?;
    Ok(Invocation::Launch(Box::new(options)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn config_lookup_reports_an_inaccessible_location() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("project");
        fs::create_dir(&directory).unwrap();
        let file = directory.join("vizzi.toml");
        fs::write(&file, "limits.workers = 1\n").unwrap();

        let permissions = fs::metadata(&directory).unwrap().permissions();
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o600)).unwrap();
        let result = config_in(&directory);
        let metadata = file.symlink_metadata();
        fs::set_permissions(&directory, permissions).unwrap();

        match metadata {
            Ok(_) => assert_eq!(result, Ok(Some(file))),
            Err(error) => {
                assert_eq!(error.kind(), ErrorKind::PermissionDenied);
                assert_eq!(
                    result,
                    Err(format!("Cannot find config {}: {error}", file.display()))
                );
            }
        }
    }

    #[test]
    fn gitfiles_are_read_up_to_the_size_limit() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join(".git");
        let mut contents = b"gitdir: metadata".to_vec();
        contents.resize(1024 * 1024, b'\n');
        fs::write(&file, &contents).unwrap();
        assert_eq!(
            git_path(&file, b"gitdir: "),
            Some(temp.path().join("metadata"))
        );
        contents.push(b'\n');
        fs::write(&file, &contents).unwrap();
        assert_eq!(git_path(&file, b"gitdir: "), None);
    }

    fn load_args(arguments: &[&str]) -> Options {
        let Invocation::Launch(options) =
            load(arguments.iter().map(|arg| (*arg).to_owned())).unwrap()
        else {
            panic!("expected launch options for {arguments:?}");
        };
        *options
    }

    #[test]
    fn managed_typescript_selects_one_executable_and_excludes_editor_sharing() {
        let config = load_args(&["--typescript-server", "tsc"]);
        assert!(!config.language_servers.is_empty());
        let arguments = [
            "--typescript-server",
            "tsc",
            "--vscode-connection",
            "/workspace/editor.json",
        ];
        let error = load(arguments.into_iter().map(str::to_owned))
            .err()
            .expect("conflicting provider configuration");
        assert!(error.contains("cannot be combined"), "{error}");
    }

    #[test]
    fn managed_csharp_selects_a_solution_and_excludes_editor_sharing() {
        let options = load_args(&[
            "--csharp-ls",
            "csharp-ls",
            "--csharp-solution",
            "eng/App.slnx",
        ]);
        assert!(!options.language_servers.is_empty());
        assert_eq!(
            options.language_servers.csharp_solution.as_deref(),
            Some("eng/App.slnx")
        );
        let temp = tempfile::tempdir().unwrap();
        let config = temp.path().join("vizzi.toml");
        std::fs::write(
            &config,
            "[language-servers]\ncsharp-ls.executable = './tools/csharp-ls'\ncsharp-ls.solution = 'App.slnx'",
        )
        .unwrap();
        let options = load_args(&["--config", config.to_str().unwrap()]);
        assert!(!options.csharp_cli_opt_in);
        assert_eq!(
            options.language_servers.csharp_ls,
            Some(temp.path().join("tools/csharp-ls"))
        );
        let options = load_args(&[
            "--config",
            config.to_str().unwrap(),
            "--csharp-ls",
            "csharp-ls",
        ]);
        assert_eq!(
            options.language_servers.csharp_solution.as_deref(),
            Some("App.slnx")
        );
        assert_eq!(options.language_servers.csharp_ls, Some("csharp-ls".into()));
        assert!(options.csharp_cli_opt_in);
        for arguments in [
            vec!["--csharp-solution", "App.slnx"],
            vec![
                "--csharp-ls",
                "csharp-ls",
                "--csharp-solution",
                "../App.slnx",
            ],
            vec![
                "--csharp-ls",
                "csharp-ls",
                "--vscode-connection",
                "/private/editor.json",
            ],
        ] {
            assert!(load(arguments.into_iter().map(str::to_owned)).is_err());
        }
    }

    #[test]
    fn origin_connection_is_a_launch_only_choice() {
        let options = load_args(&[
            "--editor-connection",
            "/private/origin.json",
            "--editor-code",
            "unusable",
        ]);
        assert_eq!(
            options.editor_connection,
            Some("/private/origin.json".into())
        );
        assert_eq!(options.editor_code, PathBuf::from("unusable"));
        assert!(load(["--editor-connection".to_owned()].into_iter()).is_err());
        assert!(toml::from_str::<Options>("editor-connection = '/private/origin.json'").is_err());
    }

    #[test]
    fn documented_sections_require_named_settings() {
        let example = include_str!("../../../vizzi.example.toml");
        toml::from_str::<Options>(example).unwrap();
        for line in example.lines() {
            let Some(section) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
                continue;
            };
            let input = format!("{section} = []");
            let Err(error) = toml::from_str::<Options>(&input) else {
                panic!("accepted {input}");
            };
            assert!(error.message().contains("a TOML table"), "{input}: {error}");
        }
    }

    #[test]
    fn matrix_cache_settings_accept_independent_limits_and_reject_invalid_values() {
        for (settings, valid) in [
            ("[limits.dependency-matrix.cache.disk]\npages = 1", true),
            (
                "[limits.dependency-matrix.cache.references]\nscans = 0\nmib = 8",
                true,
            ),
            (
                "[limits.dependency-matrix.cache.tab]\ncode-units = 500",
                true,
            ),
            ("[limits.dependency-matrix.cache.disk]\npages = -1", false),
            (
                "[limits.dependency-matrix.cache.evidence]\nmib = 9223372036854775807",
                false,
            ),
            (
                "[limits.dependency-matrix.cache.positions]\nbytes = 8",
                false,
            ),
        ] {
            assert_eq!(
                toml::from_str::<Options>(settings).is_ok(),
                valid,
                "{settings}"
            );
        }
    }

    #[test]
    fn file_paths_and_executables_have_distinct_resolution_rules() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("vizzi.toml");
        std::fs::write(
            &file,
            r#"
workspace.root = 'project'
storage.cache = '../cache'
storage.state-file = '../state.json'
editor.code = './bin/code'
limits.workers = 2
server.port = 8000
limits.syntax-cache-mib = 8
limits.analysis-input-mib = 16
limits.source-spool-mib = 32
source.c-family-roots = ['src']
source.exclude = ['vendor']
source.syntax-language = ['src=cpp']
[language-servers]
rust-analyzer.executable = 'rust-analyzer'
pyright.executable = './bin/pyright'
ruby-lsp.executable = '/absolute/ruby-lsp'
gopls.executable = './bin/gopls'
pyright.python-path = './env/python'
clangd.executable = 'clangd'
clangd.compile-commands = 'build/compile_commands.json'
typescript.executable = './bin/tsc'
"#,
        )
        .unwrap();
        let options = load_args(&["--config", file.to_str().unwrap(), "--default-port", "0"]);
        let base = std::path::absolute(temp.path()).unwrap();
        assert_eq!(options.root, Some(base.join("project")));
        assert_eq!(options.cache, Some(base.join("../cache")));
        assert_eq!(options.state_file, Some(base.join("../state.json")));
        assert_eq!(options.editor_code, base.join("./bin/code"));
        assert_eq!(
            options.language_servers.rust_analyzer,
            Some("rust-analyzer".into())
        );
        assert_eq!(
            options.language_servers.pyright,
            Some(base.join("./bin/pyright"))
        );
        assert_eq!(
            options.language_servers.ruby_lsp,
            Some("/absolute/ruby-lsp".into())
        );
        assert_eq!(
            options.language_servers.gopls,
            Some(base.join("./bin/gopls"))
        );
        assert_eq!(
            options.language_servers.python_path,
            Some(base.join("./env/python"))
        );
        assert_eq!(
            options.language_servers.compilation_database,
            Some(base.join("build/compile_commands.json"))
        );
        assert_eq!(
            options.language_servers.typescript_server,
            Some(base.join("./bin/tsc"))
        );
        assert_eq!(options.workers, 2);
        assert_eq!(options.port, Some(8000));
        assert_eq!(
            (
                options.syntax_cache_mib,
                options.analysis_input_mib,
                options.source_spool_mib
            ),
            (8, 16, 32)
        );
        let policy = options.policy().unwrap();
        assert_eq!(policy.c_family_roots, ["src"]);
        assert_eq!(policy.exclusions, ["vendor"]);
        assert_eq!(policy.assignments[0].scope, "src");
        assert_eq!(policy.assignments[0].language, FamilyLanguage::Cpp);
    }

    #[test]
    fn file_paths_expand_only_a_leading_tilde_component() {
        const FIXTURE_HOME: &str = "VIZZI_TEST_TILDE_HOME";
        let temp = tempfile::tempdir().unwrap();
        let Some(home) = std::env::var_os(FIXTURE_HOME).map(PathBuf::from) else {
            let home = temp.path().join("test home");
            fs::create_dir(&home).unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "configuration::tests::file_paths_expand_only_a_leading_tilde_component",
                ])
                .env(FIXTURE_HOME, &home)
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            return;
        };
        let file = temp.path().join("vizzi.toml");
        fs::write(
            &file,
            r#"
workspace.root = '~'
storage.cache = '~someone/cache'
storage.state-file = 'local/~/state.json'
editor.code = '~/bin/code/'
[language-servers]
rust-analyzer.executable = '~/bin/rust-analyzer'
pyright.executable = '~/bin/pyright'
jdtls.executable = 'jdtls'
jdtls.libraries = ['~/lib/example.jar']
"#,
        )
        .unwrap();

        let options = load_args(&["--config", file.to_str().unwrap()]);
        let base = std::path::absolute(temp.path()).unwrap();
        assert_eq!(options.root.as_deref(), Some(home.as_path()));
        assert_eq!(options.cache, Some(base.join("~someone/cache")));
        assert_eq!(options.state_file, Some(base.join("local/~/state.json")));
        let mut editor_code = home.as_os_str().to_owned();
        editor_code.push("/bin/code/");
        assert_eq!(options.editor_code.as_os_str(), editor_code);
        assert_eq!(
            options.language_servers.rust_analyzer,
            Some(home.join("bin/rust-analyzer"))
        );
        assert_eq!(
            options.language_servers.pyright,
            Some(home.join("bin/pyright"))
        );
        assert_eq!(options.language_servers.jdtls, Some("jdtls".into()));
        assert_eq!(
            options.language_servers.java_libraries,
            [home.join("lib/example.jar")]
        );
    }

    #[test]
    fn cli_scalars_replace_file_values_and_paths_keep_cli_interpretation() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("vizzi.toml");
        std::fs::write(
            &file,
            r#"
workspace.root = 'file-root'
storage.state-file = 'file-state.json'
limits.workers = 2
server.port = 8000
limits.syntax-cache-mib = 10
limits.analysis-input-mib = 10
limits.source-spool-mib = 10
"#,
        )
        .unwrap();
        let options = load_args(&[
            "--root",
            "cli-root",
            "--config",
            file.to_str().unwrap(),
            "--cache",
            "~/cli-cache",
            "--port",
            "0",
            "--workers",
            "32",
            "--syntax-cache-mib",
            "0",
            "--analysis-input-mib",
            "1",
            "--source-spool-mib",
            "2",
            "--editor-code",
            "./cli-code",
            "--state-file",
            "cli-state.json",
            "--rust-analyzer",
            "./cli-rust",
            "--pyright",
            "pyright",
            "--python-path",
            "./python",
            "--ruby-lsp",
            "ruby-lsp",
            "--gopls",
            "gopls",
            "--clangd",
            "clangd",
            "--compile-commands",
            "cli-db.json",
            "--c-family-root",
            "c",
            "--exclude-source",
            "ignored",
            "--syntax-language",
            "c=c",
            "--stdio",
        ]);
        assert_eq!(options.root, Some("cli-root".into()));
        assert_eq!(options.cache, Some("~/cli-cache".into()));
        assert_eq!(options.workers, 32);
        assert_eq!(options.port, Some(0));
        assert!(options.stdio);
        assert!(!options.once);
        assert_eq!(
            (
                options.syntax_cache_mib,
                options.analysis_input_mib,
                options.source_spool_mib
            ),
            (0, 1, 2)
        );
        assert_eq!(options.editor_code, PathBuf::from("./cli-code"));
        assert_eq!(options.state_file, Some("cli-state.json".into()));
        assert_eq!(
            options.language_servers.rust_analyzer,
            Some("./cli-rust".into())
        );
        assert_eq!(
            options.language_servers.python_path,
            Some("./python".into())
        );
        assert_eq!(options.language_servers.pyright, Some("pyright".into()));
        assert_eq!(options.language_servers.ruby_lsp, Some("ruby-lsp".into()));
        assert_eq!(options.language_servers.gopls, Some("gopls".into()));
        assert_eq!(options.language_servers.clangd, Some("clangd".into()));
        assert_eq!(
            options.language_servers.compilation_database,
            Some("cli-db.json".into())
        );
        let policy = options.policy().unwrap();
        assert_eq!(policy.c_family_roots, ["c"]);
        assert_eq!(policy.exclusions, ["ignored"]);
        assert_eq!(policy.assignments[0].scope, "c");
        assert_eq!(policy.assignments[0].language, FamilyLanguage::C);
    }

    #[test]
    fn investigation_file_cli_alias_overrides_storage_state_file() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("vizzi.toml");
        std::fs::write(&file, "storage.state-file = '../legacy-state.json'\n").unwrap();
        let options = load_args(&["--config", file.to_str().unwrap()]);
        let base = std::path::absolute(temp.path()).unwrap();
        assert_eq!(options.state_file, Some(base.join("../legacy-state.json")));
        let options = load_args(&[
            "--config",
            file.to_str().unwrap(),
            "--investigation-file",
            "cli-state.json",
        ]);
        assert_eq!(options.state_file, Some("cli-state.json".into()));
    }

    #[test]
    fn editor_paths_can_be_overridden_without_enabling_owned_servers() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("vizzi.toml");
        std::fs::write(
            &file,
            "[language-servers]\nvscode.connection = 'connection.json'",
        )
        .unwrap();
        let options = load_args(&["--config", file.to_str().unwrap()]);
        assert_eq!(
            options.language_servers.vscode_connection,
            Some(
                std::path::absolute(temp.path())
                    .unwrap()
                    .join("connection.json")
            )
        );
        let options = load_args(&[
            "--config",
            file.to_str().unwrap(),
            "--vscode-connection",
            "cli.json",
        ]);
        assert_eq!(
            options.language_servers.vscode_connection,
            Some("cli.json".into())
        );
        assert!(!options.language_servers.is_empty());
    }

    #[test]
    fn invalid_cli_values_and_ownership_combinations_are_rejected() {
        let huge = usize::MAX.to_string();
        for arguments in [
            vec!["--config"],
            vec!["--config", "a", "--config", "b"],
            vec!["--unknown"],
            vec!["--workers", "0"],
            vec!["--workers", "33"],
            vec!["--port", "65536"],
            vec!["--syntax-cache-mib", &huge],
            vec!["--analysis-input-mib", &huge],
            vec!["--source-spool-mib", &huge],
            vec!["--once", "--stdio"],
            vec![
                "--vscode-connection",
                "bridge.json",
                "--rust-analyzer",
                "rust-analyzer",
            ],
            vec!["--vscode-connection", "bridge.json", "--pyright", "pyright"],
            vec![
                "--vscode-connection",
                "bridge.json",
                "--ruby-lsp",
                "ruby-lsp",
            ],
            vec!["--vscode-connection", "bridge.json", "--clangd", "clangd"],
            vec![
                "--vscode-connection",
                "bridge.json",
                "--python-path",
                "python",
            ],
            vec![
                "--vscode-connection",
                "bridge.json",
                "--compile-commands",
                "db.json",
            ],
        ] {
            let error = load(arguments.iter().map(|arg| (*arg).to_owned()))
                .err()
                .unwrap_or_else(|| panic!("accepted {arguments:?}"));
            if arguments.first() == Some(&"--vscode-connection") {
                assert!(error.contains("cannot be combined"), "{error}");
            }
        }
    }

    #[test]
    fn mib_budgets_reject_the_first_value_that_cannot_be_represented_in_bytes() {
        let maximum = usize::MAX >> 20;
        let valid = maximum.to_string();
        let invalid = (maximum + 1).to_string();
        for option in [
            "--syntax-cache-mib",
            "--analysis-input-mib",
            "--source-spool-mib",
        ] {
            load_args(&[option, &valid]);
            let error = load([option.to_owned(), invalid.clone()].into_iter())
                .err()
                .unwrap();
            assert!(error.contains("exceeds byte capacity"), "{error}");
        }
    }
}
