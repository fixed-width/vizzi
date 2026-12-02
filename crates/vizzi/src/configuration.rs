//! Native launch settings and command-line overrides.
use serde::Deserialize;
#[cfg(unix)]
use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};
use vizzi::language_servers::Configuration;
use vizzi_core::policy::{Assignment, FamilyLanguage, PolicyConfig};

const FILE_BYTES: u64 = 1024 * 1024;
const GIT_PATH_BYTES: u64 = 1024 * 1024;

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub(super) struct Options {
    pub root: Option<PathBuf>,
    pub cache: Option<PathBuf>,
    pub workers: usize,
    pub port: u16,
    pub syntax_cache_mib: usize,
    pub analysis_input_mib: usize,
    pub source_spool_mib: usize,
    #[serde(alias = "investigation-file")]
    pub state_file: Option<PathBuf>,
    pub editor_code: PathBuf,
    #[serde(skip)]
    pub editor_connection: Option<PathBuf>,
    pub language_servers: Configuration,
    c_family_root: Vec<String>,
    exclude_source: Vec<String>,
    syntax_language: Vec<String>,
    #[serde(skip)]
    pub stdio: bool,
    #[serde(skip)]
    pub once: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            root: None,
            cache: None,
            workers: 4,
            port: 7474,
            syntax_cache_mib: 0,
            analysis_input_mib: 0,
            source_spool_mib: 0,
            state_file: None,
            editor_code: "code".into(),
            editor_connection: None,
            language_servers: Configuration::default(),
            c_family_root: vec![],
            exclude_source: vec![],
            syntax_language: vec![],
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

fn git_directory(directory: &Path) -> bool {
    if !directory.join("HEAD").is_file() {
        return false;
    }
    let common_file = directory.join("commondir");
    let common = match fs::symlink_metadata(&common_file) {
        Ok(_) => git_path(&common_file, b""),
        Err(error) if error.kind() == ErrorKind::NotFound => Some(directory.to_path_buf()),
        Err(_) => None,
    };
    common.is_some_and(|path| path.join("objects").is_dir() && path.join("refs").is_dir())
}

fn checkout_root(cwd: &Path) -> Option<&Path> {
    for directory in cwd.ancestors() {
        let marker = directory.join(".git");
        let metadata = match fs::symlink_metadata(&marker) {
            Ok(metadata) if metadata.is_symlink() => fs::metadata(&marker).ok()?,
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(_) => return None,
        };
        if metadata.is_dir() {
            return git_directory(&marker).then_some(directory);
        }
        return git_path(&marker, b"gitdir: ")
            .filter(|target| git_directory(target))
            .map(|_| directory);
    }
    None
}

fn discover_config() -> Result<Option<PathBuf>, String> {
    let cwd =
        std::env::current_dir().map_err(|e| format!("Cannot determine current directory: {e}"))?;
    if let Some(file) = config_in(&cwd)? {
        return Ok(Some(file));
    }
    let Some(root) = checkout_root(&cwd) else {
        return Ok(None);
    };
    for directory in cwd
        .ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(root))
    {
        if let Some(file) = config_in(directory)? {
            return Ok(Some(file));
        }
    }
    Ok(None)
}

fn path(base: &Path, value: &mut PathBuf) {
    if value.is_relative() {
        *value = base.join(&*value);
    }
}
fn executable(base: &Path, value: &mut PathBuf) {
    if value.components().count() > 1 {
        path(base, value);
    }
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
            Ok(toml::from_str(&text)?)
        };
        let mut options =
            read().map_err(|e| format!("Cannot load config {}: {e}", file.display()))?;
        let base = file.parent().ok_or("Config file has no parent directory")?;
        for value in [
            &mut options.root,
            &mut options.cache,
            &mut options.state_file,
            &mut options.language_servers.compilation_database,
            &mut options.language_servers.vscode_connection,
        ]
        .into_iter()
        .flatten()
        {
            path(base, value);
        }
        for value in &mut options.language_servers.java_libraries {
            path(base, value);
        }
        for value in [
            &mut options.language_servers.rust_analyzer,
            &mut options.language_servers.pyright,
            &mut options.language_servers.ruby_lsp,
            &mut options.language_servers.clangd,
            &mut options.language_servers.typescript_server,
            &mut options.language_servers.jdtls,
            &mut options.language_servers.python_path,
        ]
        .into_iter()
        .flatten()
        {
            executable(base, value);
        }
        executable(base, &mut options.editor_code);
        Ok(options)
    }

    fn from_discovered_file(file: &Path, editor_providers: bool) -> Result<Self, String> {
        let mut options = Self::from_file(file)?;
        let defaults = Self::default();
        if options.editor_code != defaults.editor_code
            || (!editor_providers && options.language_servers != defaults.language_servers)
        {
            eprintln!(
                "Vizzi: use --config to enable tool settings from {}",
                file.display()
            );
        }
        options.editor_code = defaults.editor_code;
        options.language_servers = defaults.language_servers;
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
    Launch(Box<Options>),
}

pub(super) fn load(arguments: impl Iterator<Item = String>) -> Result<Invocation, String> {
    let arguments: Vec<_> = arguments.collect();
    if arguments
        .iter()
        .any(|arg| matches!(arg.as_str(), "--help" | "-h"))
    {
        return Ok(Invocation::Help);
    }
    let mut arguments = arguments.into_iter();
    let mut overrides = Vec::new();
    let mut config = None;
    while let Some(argument) = arguments.next() {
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
                | "--root"
                | "--cache"
                | "--workers"
                | "--port"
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
        if argument == "--config" {
            if config.replace(PathBuf::from(value)).is_some() {
                return Err("choose one --config file".into());
            }
        } else {
            overrides.push((argument, value));
        }
    }
    let editor_providers = overrides
        .iter()
        .any(|(argument, _)| argument == "--vscode-connection");
    let mut options = if let Some(file) = config {
        Options::from_file(&file)?
    } else if let Some(file) = discover_config()? {
        Options::from_discovered_file(&file, editor_providers)?
    } else {
        Options::default()
    };
    if editor_providers {
        options.language_servers = Configuration::default();
    }
    for (argument, value) in overrides {
        let invalid = |e| format!("Invalid {argument}: {e}");
        match argument.as_str() {
            "--root" => options.root = Some(value.into()),
            "--cache" => options.cache = Some(value.into()),
            "--workers" => options.workers = value.parse().map_err(invalid)?,
            "--port" => options.port = value.parse().map_err(invalid)?,
            "--syntax-cache-mib" => options.syntax_cache_mib = value.parse().map_err(invalid)?,
            "--analysis-input-mib" => {
                options.analysis_input_mib = value.parse().map_err(invalid)?
            }
            "--source-spool-mib" => options.source_spool_mib = value.parse().map_err(invalid)?,
            "--state-file" | "--investigation-file" => options.state_file = Some(value.into()),
            "--editor-code" => options.editor_code = value.into(),
            "--editor-connection" => options.editor_connection = Some(value.into()),
            "--rust-analyzer" => options.language_servers.rust_analyzer = Some(value.into()),
            "--pyright" => options.language_servers.pyright = Some(value.into()),
            "--ruby-lsp" => options.language_servers.ruby_lsp = Some(value.into()),
            "--clangd" => options.language_servers.clangd = Some(value.into()),
            "--typescript-server" => {
                options.language_servers.typescript_server = Some(value.into())
            }
            "--csharp-ls" => options.language_servers.csharp_ls = Some(value.into()),
            "--csharp-solution" => options.language_servers.csharp_solution = Some(value),
            "--jdtls" => options.language_servers.jdtls = Some(value.into()),
            "--java-source-root" => options.language_servers.java_source_roots.push(value),
            "--java-library" => options.language_servers.java_libraries.push(value.into()),
            "--python-path" => options.language_servers.python_path = Some(value.into()),
            "--compile-commands" => {
                options.language_servers.compilation_database = Some(value.into())
            }
            "--vscode-connection" => {
                options.language_servers.vscode_connection = Some(value.into())
            }
            "--c-family-root" => options.c_family_root.push(value),
            "--exclude-source" => options.exclude_source.push(value),
            "--syntax-language" => options.syntax_language.push(value),
            "--once" => options.once = true,
            "--stdio" => options.stdio = true,
            _ => unreachable!("validated command-line option"),
        }
    }
    if options.once && options.stdio {
        return Err("choose either --once or --stdio".into());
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
        fs::write(&file, "workers = 1\n").unwrap();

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

    #[test]
    fn discovery_keeps_the_default_editor_executable() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("vizzi.toml");
        fs::write(&file, "editor-code = './custom-editor'\nworkers = 2\n").unwrap();
        let discovered = Options::from_discovered_file(&file, false).unwrap();
        assert_eq!(discovered.editor_code, Path::new("code"));
        assert_eq!(discovered.workers, 2);
        let explicit = Options::from_file(&file).unwrap();
        assert_eq!(explicit.editor_code, temp.path().join("custom-editor"));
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
        assert!(toml::from_str::<Options>("[language-servers]\ncsharp-ls = 'csharp-ls'").is_err());
        let temp = tempfile::tempdir().unwrap();
        let config = temp.path().join("vizzi.toml");
        std::fs::write(&config, "[language-servers]\ncsharp-solution = 'App.slnx'").unwrap();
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
    fn file_paths_and_executables_have_distinct_resolution_rules() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("vizzi.toml");
        std::fs::write(
            &file,
            r#"
root = 'project'
cache = '../cache'
state-file = '../state.json'
editor-code = './bin/code'
workers = 2
port = 8000
syntax-cache-mib = 8
analysis-input-mib = 16
source-spool-mib = 32
c-family-root = ['src']
exclude-source = ['vendor']
syntax-language = ['src=cpp']
[language-servers]
rust-analyzer = 'rust-analyzer'
pyright = './bin/pyright'
ruby-lsp = '/absolute/ruby-lsp'
python-path = './env/python'
clangd = 'clangd'
compile-commands = 'build/compile_commands.json'
typescript-server = './bin/tsc'
"#,
        )
        .unwrap();
        let options = load_args(&["--config", file.to_str().unwrap()]);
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
        assert_eq!(options.port, 8000);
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
    fn cli_scalars_replace_file_values_and_paths_keep_cli_interpretation() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("vizzi.toml");
        std::fs::write(
            &file,
            r#"
root = 'file-root'
state-file = 'file-state.json'
workers = 2
port = 8000
syntax-cache-mib = 10
analysis-input-mib = 10
source-spool-mib = 10
"#,
        )
        .unwrap();
        let options = load_args(&[
            "--root",
            "cli-root",
            "--config",
            file.to_str().unwrap(),
            "--cache",
            "cli-cache",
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
        assert_eq!(options.cache, Some("cli-cache".into()));
        assert_eq!(options.workers, 32);
        assert_eq!(options.port, 0);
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
    fn investigation_file_remains_an_alias_for_the_state_file() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("vizzi.toml");
        std::fs::write(&file, "investigation-file = '../legacy-state.json'\n").unwrap();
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
            "[language-servers]\nvscode-connection = 'connection.json'",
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
