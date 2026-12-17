//! Language-aware semantic routing with one shared dependency-source catalog.
use crate::{
    definitions::{Answer, Provider, RepositoryAnswer},
    dependency_sources::Catalog,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use vizzi_core::{
    analysis::ECMASCRIPT_LANGUAGES,
    model::{Document, Snapshot},
    structure::{CallLookup, Symbol},
};
mod c_family;
mod csharp;
mod csharp_permission;
pub use csharp_permission::CSharpProjectLoading;
pub(crate) mod go;
mod gradle;
mod inputs;
mod java;
mod project;
mod python;
mod ruby;
mod typescript;

/// Explicit native tool configuration; no executable is accepted from browser requests.
#[derive(Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Configuration {
    /// VS Code plugin connection file; mutually exclusive with managed servers.
    pub vscode_connection: Option<PathBuf>,
    /// Optional Rust language-server executable.
    pub rust_analyzer: Option<PathBuf>,
    /// Optional Pyright-compatible stdio language-server executable.
    pub pyright: Option<PathBuf>,
    /// Optional clangd executable shared by C and C++.
    pub clangd: Option<PathBuf>,
    /// Optional Ruby LSP executable from the selected local Ruby environment.
    pub ruby_lsp: Option<PathBuf>,
    /// Optional gopls executable.
    pub gopls: Option<PathBuf>,
    /// Optional TypeScript compiler executable with the native LSP.
    pub typescript_server: Option<PathBuf>,
    /// Optional csharp-ls executable for trusted C# projects.
    pub csharp_ls: Option<PathBuf>,
    /// Captured solution path relative to the source root.
    pub csharp_solution: Option<String>,
    /// Optional Eclipse JDT LS launcher.
    pub jdtls: Option<PathBuf>,
    /// Java source roots relative to the workspace, defaulting to the workspace root.
    #[serde(rename = "java-source-root")]
    pub java_source_roots: Vec<String>,
    /// Local binary JARs on the managed Java classpath.
    #[serde(rename = "java-library")]
    pub java_libraries: Vec<PathBuf>,
    /// Optional interpreter/environment used by the Python server.
    pub python_path: Option<PathBuf>,
    /// Optional compilation database, otherwise root/compile_commands.json.
    #[serde(rename = "compile-commands")]
    pub compilation_database: Option<PathBuf>,
}
impl Configuration {
    /// Resolve the interpreter just as Pyright will see it, preserving PATH names.
    pub fn python_interpreter(&self, root: &Path) -> Option<PathBuf> {
        self.python_path
            .as_deref()
            .map(|path| python::interpreter_path(root, path))
    }

    /// Resolve the explicit compilation database against the original project.
    pub fn compilation_database_path(&self, root: &Path) -> Option<PathBuf> {
        self.compilation_database
            .as_deref()
            .map(|path| inputs::absolute(root, path))
    }

    /// Check JDT LS library names and file metadata without opening archives.
    pub fn unavailable_java_libraries<'a>(
        &'a self,
        root: &'a Path,
    ) -> impl Iterator<Item = &'a Path> {
        self.java_libraries
            .iter()
            .map(PathBuf::as_path)
            .filter(|path| !java::library_available(root, path))
    }

    /// Validates language-server ownership and dependent project options.
    pub fn validate(&self) -> Result<(), String> {
        if self.vscode_connection.is_some()
            && (self.rust_analyzer.is_some()
                || self.pyright.is_some()
                || self.ruby_lsp.is_some()
                || self.gopls.is_some()
                || self.clangd.is_some()
                || self.typescript_server.is_some()
                || self.csharp_ls.is_some()
                || self.csharp_solution.is_some()
                || self.jdtls.is_some()
                || !self.java_source_roots.is_empty()
                || !self.java_libraries.is_empty()
                || self.python_path.is_some()
                || self.compilation_database.is_some())
        {
            return Err("--vscode-connection cannot be combined with Vizzi-managed language servers or their project options".into());
        }
        if self.python_path.is_some() && self.pyright.is_none() {
            return Err("--python-path requires --pyright".into());
        }
        if self.compilation_database.is_some() && self.clangd.is_none() {
            return Err("--compile-commands requires --clangd".into());
        }
        if !self.java_source_roots.is_empty() {
            if self.jdtls.is_none() {
                return Err("--java-source-root requires --jdtls".into());
            }
            java::source_roots(&self.java_source_roots)?;
        }
        if !self.java_libraries.is_empty() && self.jdtls.is_none() {
            return Err("--java-library requires --jdtls".into());
        }
        if let Some(solution) = &self.csharp_solution {
            if self.csharp_ls.is_none() {
                return Err("csharp-solution requires a configured csharp-ls executable".into());
            }
            csharp::validate_solution(solution)?;
        }
        Ok(())
    }
    /// Whether no semantic language server has been selected.
    pub fn is_empty(&self) -> bool {
        self.vscode_connection.is_none()
            && self.rust_analyzer.is_none()
            && self.pyright.is_none()
            && self.clangd.is_none()
            && self.ruby_lsp.is_none()
            && self.gopls.is_none()
            && self.typescript_server.is_none()
            && self.csharp_ls.is_none()
            && self.jdtls.is_none()
    }

    fn matrix_configuration(&self) -> String {
        let mut hash = blake3::Hasher::new();
        let connection = self
            .vscode_connection
            .as_ref()
            .map(|path| std::path::absolute(path).unwrap_or_else(|_| path.clone()));
        hash_path(&mut hash, connection.as_deref());
        for executable in [
            &self.rust_analyzer,
            &self.pyright,
            &self.clangd,
            &self.ruby_lsp,
            &self.gopls,
            &self.typescript_server,
            &self.csharp_ls,
            &self.jdtls,
            &self.python_path,
        ] {
            let configured = executable.as_deref();
            hash_path(&mut hash, configured);
            let resolved =
                configured.and_then(|path| csharp_permission::resolve_launcher(path).ok());
            hash_path(&mut hash, resolved.as_deref());
            if let Some(metadata) = resolved.and_then(|path| path.metadata().ok()) {
                hash.update(&[1]);
                hash.update(&metadata.len().to_le_bytes());
                hash_bytes(
                    &mut hash,
                    format!("{:?}", metadata.modified().ok()).as_bytes(),
                );
            } else {
                hash.update(&[0]);
            }
        }
        hash_path(&mut hash, self.compilation_database.as_deref());
        hash_bytes(
            &mut hash,
            self.csharp_solution
                .as_deref()
                .unwrap_or_default()
                .as_bytes(),
        );
        hash.update(&(self.java_source_roots.len() as u64).to_le_bytes());
        for root in &self.java_source_roots {
            hash_bytes(&mut hash, root.as_bytes());
        }
        hash.update(&(self.java_libraries.len() as u64).to_le_bytes());
        for library in &self.java_libraries {
            hash_path(&mut hash, Some(library));
        }
        hash.finalize().to_hex().to_string()
    }
}

fn hash_bytes(hash: &mut blake3::Hasher, bytes: &[u8]) {
    hash.update(&(bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

fn hash_path(hash: &mut blake3::Hasher, path: Option<&Path>) {
    hash.update(&[u8::from(path.is_some())]);
    if let Some(path) = path {
        hash_bytes(hash, path.as_os_str().as_encoded_bytes());
    }
}

/// Providers selected by source language, including dependency captures.
pub struct Servers {
    providers: BTreeMap<&'static str, Arc<dyn Provider>>,
    sources: Arc<Catalog>,
    csharp_project_loading: Option<Arc<CSharpProjectLoading>>,
    matrix_configuration: String,
}
impl Servers {
    /// Configures lazy server sessions with an explicitly authorized C# launcher.
    pub fn new(
        root: PathBuf,
        cache: PathBuf,
        configuration: Configuration,
    ) -> Result<Self, String> {
        Self::configure(root, cache, configuration, None)
    }

    /// Defers the configured C# launcher until workspace project loading is approved.
    pub fn with_csharp_project_permission(
        root: PathBuf,
        cache: PathBuf,
        mut configuration: Configuration,
    ) -> Result<Self, String> {
        let csharp_project_loading = configuration
            .csharp_ls
            .as_mut()
            .map(|launcher| Arc::new(CSharpProjectLoading::new(&root, launcher)));
        Self::configure(root, cache, configuration, csharp_project_loading)
    }

    fn configure(
        root: PathBuf,
        cache: PathBuf,
        configuration: Configuration,
        csharp_project_loading: Option<Arc<CSharpProjectLoading>>,
    ) -> Result<Self, String> {
        configuration.validate()?;
        let matrix_configuration = configuration.matrix_configuration();
        let mut servers = Self {
            sources: Arc::new(Catalog::new(cache.join("dependency-references.json"))),
            providers: BTreeMap::new(),
            csharp_project_loading,
            matrix_configuration,
        };
        if let Some(connection) = configuration.vscode_connection {
            let provider: Arc<dyn Provider> = Arc::new(crate::editor_bridge::Bridge::new(
                root,
                connection,
                servers.sources.clone(),
            ));
            for language in ["rust", "python", "ruby", "go", "c", "cpp", "java", "csharp"]
                .into_iter()
                .chain(ECMASCRIPT_LANGUAGES.iter().copied())
            {
                servers.providers.insert(language, provider.clone());
            }
            return Ok(servers);
        }
        if let Some(executable) = configuration.rust_analyzer {
            servers.providers.insert(
                "rust",
                Arc::new(crate::rust_definitions::RustAnalyzer::with_sources(
                    root.clone(),
                    cache.join("rust"),
                    executable,
                    servers.sources.clone(),
                )),
            );
        }
        if let Some(executable) = configuration.pyright {
            servers.add_project(
                root.clone(),
                cache.join("python"),
                executable,
                python::Pyright {
                    interpreter: configuration.python_path,
                },
            );
        }
        if let Some(executable) = configuration.ruby_lsp {
            servers.add_project(
                root.clone(),
                cache.join("ruby"),
                executable.clone(),
                ruby::RubyLsp { executable },
            );
        }
        if let Some(executable) = configuration.gopls {
            servers.add_project(root.clone(), cache.join("go"), executable, go::Gopls);
        }
        if let Some(executable) = configuration.clangd {
            servers.add_project(
                root.clone(),
                cache.join("clangd"),
                executable,
                c_family::Clangd {
                    database: configuration.compilation_database,
                },
            );
        }
        if let Some(executable) = configuration.jdtls {
            servers.add_project(
                root.clone(),
                cache.join("java"),
                executable,
                java::JdtLs {
                    roots: java::source_roots(&configuration.java_source_roots)?,
                    libraries: configuration.java_libraries,
                },
            );
        }
        if let Some(executable) = configuration.csharp_ls {
            servers.add_project(
                root.clone(),
                cache.join("csharp"),
                executable,
                csharp::CSharp {
                    solution: configuration.csharp_solution,
                    permission: servers.csharp_project_loading.clone(),
                },
            );
        }
        if let Some(executable) = configuration.typescript_server {
            servers.add_project(
                root,
                cache.join("typescript"),
                executable,
                typescript::TypeScript,
            );
        }
        Ok(servers)
    }
    fn add_project(
        &mut self,
        root: PathBuf,
        cache: PathBuf,
        executable: PathBuf,
        profile: impl project::Profile + 'static,
    ) {
        let languages = profile.languages();
        let provider: Arc<dyn Provider> = Arc::new(project::ProjectServer::new(
            root,
            cache,
            executable,
            profile,
            self.sources.clone(),
        ));
        for language in languages {
            self.providers.insert(language, provider.clone());
        }
    }
    fn provider(&self, language: &str) -> Result<&dyn Provider, String> {
        if language == "csharp"
            && let Some(permission) = &self.csharp_project_loading
        {
            permission.require_allowed()?;
        }
        self.providers
            .get(language)
            .map(Arc::as_ref)
            .ok_or_else(|| format!("No language server configured for {language}"))
    }
}
impl Provider for Servers {
    fn matrix_configuration(&self) -> String {
        let mut hash = blake3::Hasher::new();
        hash_bytes(&mut hash, self.matrix_configuration.as_bytes());
        for language in self.providers.keys() {
            hash_bytes(&mut hash, language.as_bytes());
            if let Ok(provider) = self.provider(language) {
                hash.update(&[1]);
                hash_bytes(&mut hash, provider.matrix_configuration().as_bytes());
            } else {
                hash.update(&[0]);
            }
        }
        hash.finalize().to_hex().to_string()
    }

    fn repository_provider(&self, document: &Document) -> Option<&dyn Provider> {
        let language = document.classification().assigned_language()?;
        self.provider(language).ok()?.repository_provider(document)
    }

    fn repository_definition(
        &self,
        snapshot: Arc<Snapshot>,
        path: &str,
        byte: usize,
    ) -> Result<RepositoryAnswer, String> {
        let language = snapshot
            .file_by_path(path)
            .and_then(|doc| doc.classification().assigned_language())
            .ok_or("Repository definition source is unavailable")?;
        self.provider(language)?
            .repository_definition(snapshot, path, byte)
    }

    fn resolve(&self, snapshot: Arc<Snapshot>, call: &CallLookup) -> Result<Answer, String> {
        self.provider(&call.language)?.resolve(snapshot, call)
    }
    fn references(
        &self,
        snapshot: Arc<Snapshot>,
        symbol: &Symbol,
        identifier: usize,
    ) -> Result<Answer, String> {
        let external = symbol
            .origin
            .as_ref()
            .map(|origin| self.sources.get(&origin.capture))
            .transpose()?
            .flatten();
        let doc = external
            .as_ref()
            .map(|source| source.doc())
            .or_else(|| snapshot.file(&symbol.source.file).map(AsRef::as_ref))
            .ok_or("Reference source is unavailable")?;
        let language = doc
            .analyses()
            .first()
            .ok_or("Reference language is unavailable")?
            .context
            .language
            .as_str();
        self.provider(language)?
            .references(snapshot, symbol, identifier)
    }
    fn dependencies(&self) -> Option<&Catalog> {
        Some(&self.sources)
    }
    fn csharp_project_loading(&self) -> Option<&CSharpProjectLoading> {
        self.csharp_project_loading.as_deref()
    }
    fn supports_java_project_import(&self) -> bool {
        self.provider("java")
            .is_ok_and(Provider::supports_java_project_import)
    }
    fn java_project_kind(&self, snapshot: &Snapshot) -> Option<&'static str> {
        self.provider("java").ok()?.java_project_kind(snapshot)
    }
    fn import_java_project(
        &self,
        snapshot: Arc<Snapshot>,
        current: &dyn Fn() -> Option<Arc<Snapshot>>,
    ) -> Result<(), String> {
        self.provider("java")?
            .import_java_project(snapshot, current)
    }
}
