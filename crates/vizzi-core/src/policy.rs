//! Portable source selection, independent of filesystems and analyzer factories.

use crate::model::{CapturePolicyId, ModelError};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Source-only classification for JavaScript and TypeScript project inputs.
pub const ECMASCRIPT_PROJECT_METADATA: &str = "javascript-project";
/// Inert descriptors for an explicitly imported Maven or Gradle project.
pub const JAVA_PROJECT_METADATA: &str = "java-project";
/// Captured inputs for managed C# project discovery and loading.
pub const CSHARP_PROJECT_METADATA: &str = "csharp-project";
/// Captured module and workspace descriptors for Go.
pub const GO_PROJECT_METADATA: &str = "go-project";

/// Compose descriptors are captured as inert text, including named variants.
pub fn is_compose(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    let Some((stem, "yaml" | "yml")) = name.rsplit_once('.') else {
        return false;
    };
    ["compose", "docker-compose"].iter().any(|prefix| {
        stem == *prefix
            || stem
                .strip_prefix(prefix)
                .is_some_and(|suffix| suffix.len() > 1 && suffix.starts_with(['.', '-']))
    })
}

/// Backstage descriptors use a conventional filename or an explicit suffix.
pub(crate) fn is_catalogue(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    matches!(name.rsplit_once('.'), Some((stem, "yaml" | "yml")) if stem=="catalog-info" || stem.ends_with(".catalog-info") || stem.ends_with(".backstage"))
}

/// Match conventional manifest names or Kubernetes directories without
/// admitting arbitrary YAML elsewhere in a workspace.
pub fn is_kubernetes(path: &str) -> bool {
    let mut parts = path.rsplit('/');
    let file = parts.next().unwrap_or_default();
    let Some((stem, "yaml" | "yml")) = file.rsplit_once('.') else {
        return false;
    };
    !is_compose(file)
        && !is_catalogue(file)
        && (matches!(
            stem,
            "deployment"
                | "service"
                | "configmap"
                | "statefulset"
                | "daemonset"
                | "replicaset"
                | "pod"
                | "kubernetes"
                | "k8s"
                | "kubernetes-manifests"
        ) || stem.ends_with(".k8s")
            || stem.ends_with(".kubernetes")
            || parts.any(|s| matches!(s, "k8s" | "kubernetes" | "kubernetes-manifests")))
}

struct DefaultSourceRules {
    language: &'static str,
    suffixes: &'static [&'static str],
    files: &'static [NamedFile],
    metadata_language: Option<&'static str>,
}

enum NamedFile {
    Source(&'static str),
    SourceManifest(&'static str),
    SourceManifestSuffix(&'static str),
    Metadata(&'static str),
    MetadataSuffix(&'static str),
    MetadataManifest(&'static str),
    MetadataManifestSuffix(&'static str),
    EntryModule(&'static str),
}

use NamedFile::*;

const DEFAULT_SOURCE_RULES: &[DefaultSourceRules] = &[
    DefaultSourceRules {
        language: "rust",
        suffixes: &["rs"],
        files: &[MetadataManifest("Cargo.toml"), Metadata("Cargo.lock")],
        metadata_language: Some("cargo"),
    },
    DefaultSourceRules {
        language: "python",
        suffixes: &["py", "pyi"],
        files: &[
            MetadataManifest("pyproject.toml"),
            Metadata("pyrightconfig.json"),
            EntryModule("__main__.py"),
        ],
        metadata_language: Some("python-project"),
    },
    DefaultSourceRules {
        language: "ruby",
        suffixes: &["rb", "rake", "ru"],
        files: &[
            SourceManifest("Gemfile"),
            Source("Rakefile"),
            SourceManifestSuffix("gemspec"),
            Metadata("Gemfile.lock"),
            Metadata(".ruby-version"),
            Metadata(".tool-versions"),
        ],
        metadata_language: Some("ruby-project"),
    },
    DefaultSourceRules {
        language: "go",
        suffixes: &["go"],
        files: &[
            MetadataManifest("go.mod"),
            Metadata("go.sum"),
            MetadataManifest("go.work"),
            Metadata("go.work.sum"),
        ],
        metadata_language: Some(GO_PROJECT_METADATA),
    },
    DefaultSourceRules {
        language: "java",
        suffixes: &["java"],
        files: &[
            MetadataManifest("pom.xml"),
            MetadataManifest("settings.gradle"),
            MetadataManifest("settings.gradle.kts"),
            MetadataManifest("build.gradle"),
            MetadataManifest("build.gradle.kts"),
            Metadata("gradle.properties"),
            Metadata("gradle-wrapper.properties"),
            Metadata("libs.versions.toml"),
        ],
        metadata_language: Some(JAVA_PROJECT_METADATA),
    },
    DefaultSourceRules {
        language: "csharp",
        suffixes: &["cs"],
        files: &[
            MetadataManifestSuffix("csproj"),
            MetadataManifestSuffix("sln"),
            MetadataManifestSuffix("slnx"),
            MetadataSuffix("props"),
            MetadataSuffix("targets"),
            MetadataSuffix("proj"),
            Metadata("global.json"),
            Metadata("NuGet.Config"),
            Metadata("nuget.config"),
            Metadata("packages.lock.json"),
        ],
        metadata_language: Some(CSHARP_PROJECT_METADATA),
    },
    DefaultSourceRules {
        language: "javascript",
        suffixes: &["js", "jsx", "mjs", "cjs"],
        files: &[
            MetadataManifest("package.json"),
            Metadata("tsconfig.json"),
            Metadata("jsconfig.json"),
        ],
        metadata_language: Some(ECMASCRIPT_PROJECT_METADATA),
    },
    DefaultSourceRules {
        language: "typescript",
        suffixes: &["ts", "mts", "cts"],
        files: &[],
        metadata_language: None,
    },
    DefaultSourceRules {
        language: "tsx",
        suffixes: &["tsx"],
        files: &[],
        metadata_language: None,
    },
];

fn named_files() -> impl Iterator<Item = &'static NamedFile> {
    DEFAULT_SOURCE_RULES.iter().flat_map(|rules| rules.files)
}

fn has_suffix(filename: &str, suffix: &str) -> bool {
    filename
        .rsplit_once('.')
        .is_some_and(|(stem, extension)| !stem.is_empty() && extension == suffix)
}

pub(crate) fn is_manifest(filename: &str) -> bool {
    named_files().any(|rule| match rule {
        SourceManifest(name) | MetadataManifest(name) => *name == filename,
        SourceManifestSuffix(suffix) | MetadataManifestSuffix(suffix) => {
            has_suffix(filename, suffix)
        }
        _ => false,
    })
}

pub(crate) fn is_entry_module(filename: &str) -> bool {
    named_files().any(|rule| matches!(rule, EntryModule(name) if *name == filename))
}

pub(crate) fn is_readme(filename: &str) -> bool {
    [
        "README",
        "README.md",
        "README.markdown",
        "README.rst",
        "README.txt",
        "README.adoc",
    ]
    .iter()
    .any(|name| filename.eq_ignore_ascii_case(name))
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum DocumentFormat {
    Yaml,
    Toml,
    Markdown,
    Json,
}

impl DocumentFormat {
    fn from_extension(extension: &str) -> Option<Self> {
        if extension.eq_ignore_ascii_case("toml") {
            Some(Self::Toml)
        } else if extension.eq_ignore_ascii_case("json") {
            Some(Self::Json)
        } else if ["md", "markdown"]
            .iter()
            .any(|suffix| extension.eq_ignore_ascii_case(suffix))
        {
            Some(Self::Markdown)
        } else {
            None
        }
    }

    pub(crate) fn from_path(path: &str) -> Option<Self> {
        let (stem, extension) = path.rsplit('/').next()?.rsplit_once('.')?;
        if stem.is_empty() {
            return None;
        }
        // Style any captured YAML without broadening default discovery.
        if extension.eq_ignore_ascii_case("yaml") || extension.eq_ignore_ascii_case("yml") {
            return Some(Self::Yaml);
        }
        Self::from_extension(extension)
    }

    fn language(self) -> &'static str {
        match self {
            Self::Yaml => "yaml",
            Self::Toml => "toml",
            Self::Markdown => "markdown",
            Self::Json => "json",
        }
    }
}

/// Requested raw C-family language; it does not select a compiler configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FamilyLanguage {
    /// C syntax.
    C,
    /// C++ syntax.
    Cpp,
}
impl FamilyLanguage {
    fn name(self) -> &'static str {
        match self {
            Self::C => "c",
            Self::Cpp => "cpp",
        }
    }
}
/// A language assignment for a relative path and its descendants.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Assignment {
    /// Relative scope; `.` denotes the workspace root.
    pub scope: String,
    /// Requested raw language for supported C-family candidates.
    pub language: FamilyLanguage,
}
/// Frozen source-selection configuration, including default suffixes and optional C-family limits.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PolicyConfig {
    /// C-family file or directory scopes. An empty list selects the whole workspace.
    pub c_family_roots: Vec<String>,
    /// Excluded relative paths/subtrees, taking precedence over assignments.
    pub exclusions: Vec<String>,
    /// Explicit raw-language assignments within enabled family scopes.
    pub assignments: Vec<Assignment>,
}
/// Evidence used to select a language or retain a source-only candidate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Provenance {
    /// A case-sensitive suffix hint.
    Extension {
        /// Exact suffix without its leading dot.
        extension: String,
    },
    /// An explicit path rule.
    ExplicitScope {
        /// Normalized scope; `.` denotes the root.
        scope: String,
    },
}
/// Why captured source has no assigned analysis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceOnlyReason {
    /// Project declarations are captured for language context, without an analyser.
    ProjectMetadata,
    /// A README is available as captured text for repository orientation.
    Documentation,
    /// Review source is retained outside the engine's selected analysis scope.
    OutsideAnalysisScope,
    /// This source capture deliberately runs no language analysis.
    AnalysisNotRequested,
    /// An ambiguous header has no language assignment.
    LanguageUnassigned,
    /// A known dialect, initially CUDA, is not supported.
    DialectUnsupported,
    /// A textual include fragment has no language assignment.
    FragmentUnassigned,
    /// The requested language has no registered analyzer.
    AnalyzerUnavailable,
}
/// Immutable source-selection metadata, separate from grammar recovery and encoding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Classification {
    /// Raw syntax analysis is assigned to a registered language.
    Assigned {
        /// Analyzer language identifier.
        language: String,
        /// Assignment evidence.
        provenance: Provenance,
    },
    /// Source remains available without an invented analysis record.
    SourceOnly {
        /// Known/requested language, absent for ambiguous input.
        language: Option<String>,
        /// Classification evidence.
        provenance: Provenance,
        /// Reason analysis was not assigned.
        reason: SourceOnlyReason,
    },
}
impl Classification {
    /// Whether this is a C-family source candidate, including unassigned headers and CUDA.
    pub fn is_c_family(&self) -> bool {
        match self {
            Self::Assigned { language, .. } => matches!(language.as_str(), "c" | "cpp"),
            Self::SourceOnly {
                language, reason, ..
            } => {
                matches!(language.as_deref(), Some("c" | "cpp" | "cuda"))
                    || matches!(
                        reason,
                        SourceOnlyReason::LanguageUnassigned | SourceOnlyReason::FragmentUnassigned
                    )
            }
        }
    }

    /// Whether this is generic JSON for browsing, with no project metadata role.
    pub fn is_browse_only_json(&self) -> bool {
        matches!(
            self,
            Self::SourceOnly {
                language: Some(language),
                reason: SourceOnlyReason::AnalysisNotRequested,
                ..
            } if language == "json"
        )
    }

    /// Returns the selected analyzer language, excluding source-only requests.
    pub fn assigned_language(&self) -> Option<&str> {
        match self {
            Self::Assigned { language, .. } => Some(language),
            Self::SourceOnly { .. } => None,
        }
    }
}

/// A normalized, immutable source policy and its available analyzer languages.
pub struct SourcePolicy {
    id: CapturePolicyId,
    roots: BTreeSet<String>,
    exclusions: BTreeSet<String>,
    assignments: BTreeMap<String, FamilyLanguage>,
    available: BTreeSet<String>,
}
impl SourcePolicy {
    /// Validates scopes, resolves redundant rules, and fingerprints selection semantics.
    pub fn new(
        config: PolicyConfig,
        available: impl IntoIterator<Item = String>,
    ) -> Result<Self, ModelError> {
        let mut roots = scopes(config.c_family_roots)?;
        if roots.is_empty() {
            roots.insert(String::new());
        }
        let exclusions = scopes(config.exclusions)?;
        let available: BTreeSet<_> = available.into_iter().collect();
        let mut requested = BTreeMap::new();
        for assignment in config.assignments {
            let scope = normalize_scope(&assignment.scope)?;
            if !roots
                .iter()
                .any(|root| within(&scope, root) || within(root, &scope))
            {
                return Err(ModelError(
                    "assignment is outside enabled C-family scopes".into(),
                ));
            }
            if requested
                .insert(scope, assignment.language)
                .is_some_and(|old| old != assignment.language)
            {
                return Err(ModelError(
                    "conflicting language assignments at the same scope".into(),
                ));
            }
        }
        let mut assignments: BTreeMap<String, FamilyLanguage> = BTreeMap::new();
        for (scope, language) in requested {
            if assignments
                .iter()
                .filter(|(parent, _)| within(&scope, parent))
                .max_by_key(|(parent, _)| parent.len())
                .is_none_or(|(_, parent)| *parent != language)
            {
                assignments.insert(scope, language);
            }
        }
        let encoded = serde_json::to_vec(&(&roots, &exclusions, &assignments, &available))
            .map_err(|e| ModelError(e.to_string()))?;
        let id =
            CapturePolicyId::derive(&[b"source-policy-v1", include_bytes!("policy.rs"), &encoded]);
        Ok(Self {
            id,
            roots,
            exclusions,
            assignments,
            available,
        })
    }
    /// Returns the frozen capture-policy identity, including analyzer availability.
    pub fn id(&self) -> &CapturePolicyId {
        &self.id
    }

    /// Tests exclusions for a normalized relative file or directory path.
    pub fn excludes(&self, path: &str) -> Result<bool, ModelError> {
        validate_path(path)?;
        Ok([".git", "target"].iter().any(|scope| within(path, scope))
            || path.split('/').any(|component| component == "node_modules")
            || self.exclusions.iter().any(|scope| within(path, scope)))
    }
    /// Returns capture metadata or exclusion from this scope; performs no I/O.
    pub fn classify(&self, path: &str) -> Result<Option<Classification>, ModelError> {
        if self.excludes(path)? {
            return Ok(None);
        }
        let filename = path.rsplit('/').next().unwrap_or(path);
        let filename_provenance = || Provenance::ExplicitScope { scope: path.into() };
        let schema = has_suffix(filename, "proto");
        if schema || is_catalogue(filename) || is_compose(filename) || is_kubernetes(path) {
            return Ok(Some(Classification::SourceOnly {
                language: Some(if schema { "protobuf" } else { "yaml" }.into()),
                provenance: filename_provenance(),
                reason: SourceOnlyReason::AnalysisNotRequested,
            }));
        }
        if is_readme(filename) {
            return Ok(Some(Classification::SourceOnly {
                language: None,
                provenance: filename_provenance(),
                reason: SourceOnlyReason::Documentation,
            }));
        }
        let metadata = DEFAULT_SOURCE_RULES
            .iter()
            .find_map(|rules| {
                let label = rules.metadata_language?;
                rules
                    .files
                    .iter()
                    .any(|rule| match rule {
                        Metadata(name) | MetadataManifest(name) => *name == filename,
                        MetadataSuffix(suffix) | MetadataManifestSuffix(suffix) => {
                            has_suffix(filename, suffix)
                        }
                        _ => false,
                    })
                    .then_some(label)
            })
            .or_else(|| {
                let stem = filename.strip_suffix(".json")?;
                ["tsconfig.", "jsconfig."]
                    .iter()
                    .any(|prefix| {
                        stem.strip_prefix(prefix)
                            .is_some_and(|suffix| !suffix.is_empty())
                    })
                    .then_some(ECMASCRIPT_PROJECT_METADATA)
            });
        let metadata = metadata.or_else(|| {
            (path == "vendor/modules.txt" || path.ends_with("/vendor/modules.txt"))
                .then_some(GO_PROJECT_METADATA)
        });
        if let Some(language) = metadata {
            return Ok(Some(Classification::SourceOnly {
                language: Some(language.into()),
                provenance: filename_provenance(),
                reason: SourceOnlyReason::ProjectMetadata,
            }));
        }
        if let Some(rules) = DEFAULT_SOURCE_RULES.iter().find(|rules| {
            rules.files.iter().any(
                |rule| matches!(rule, Source(name) | SourceManifest(name) if *name == filename),
            )
        }) {
            return Ok(Some(self.assignment(rules.language, filename_provenance())));
        }
        let Some((stem, extension)) = filename.rsplit_once('.') else {
            return Ok(None);
        };
        if stem.is_empty() {
            return Ok(None);
        }
        let provenance = Provenance::Extension {
            extension: extension.into(),
        };
        if let Some(format) = DocumentFormat::from_extension(extension) {
            return Ok(Some(Classification::SourceOnly {
                language: Some(format.language().into()),
                provenance,
                reason: SourceOnlyReason::AnalysisNotRequested,
            }));
        }
        let language = if let Some(rules) = DEFAULT_SOURCE_RULES.iter().find(|rules| {
            rules.suffixes.contains(&extension)
                || rules.files.iter().any(
                    |rule| matches!(rule, SourceManifestSuffix(suffix) if *suffix == extension),
                )
        }) {
            Some(rules.language)
        } else {
            if !self.roots.iter().any(|scope| within(path, scope)) {
                return Ok(None);
            }
            if matches!(extension, "cu" | "cuh") {
                return Ok(Some(Classification::SourceOnly {
                    language: Some("cuda".into()),
                    provenance,
                    reason: SourceOnlyReason::DialectUnsupported,
                }));
            }
            let hint = match extension {
                "c" => Some("c"),
                "cc" | "cpp" | "cxx" | "C" | "c++" | "hh" | "hpp" | "hxx" | "h++" => Some("cpp"),
                "h" | "H" | "inc" | "inl" | "ipp" | "tpp" => None,
                _ => return Ok(None),
            };
            if let Some((scope, language)) = self
                .assignments
                .iter()
                .filter(|(scope, _)| within(path, scope))
                .max_by_key(|(scope, _)| scope.len())
            {
                return Ok(Some(self.assignment(
                    language.name(),
                    Provenance::ExplicitScope {
                        scope: if scope.is_empty() {
                            ".".into()
                        } else {
                            scope.clone()
                        },
                    },
                )));
            }
            if hint.is_none() {
                let reason = if matches!(extension, "h" | "H") {
                    SourceOnlyReason::LanguageUnassigned
                } else {
                    SourceOnlyReason::FragmentUnassigned
                };
                return Ok(Some(Classification::SourceOnly {
                    language: None,
                    provenance,
                    reason,
                }));
            }
            hint
        };
        Ok(language.map(|language| self.assignment(language, provenance)))
    }
    fn assignment(&self, language: &str, provenance: Provenance) -> Classification {
        if self.available.contains(language) {
            Classification::Assigned {
                language: language.into(),
                provenance,
            }
        } else {
            Classification::SourceOnly {
                language: Some(language.into()),
                provenance,
                reason: SourceOnlyReason::AnalyzerUnavailable,
            }
        }
    }
}

fn within(path: &str, scope: &str) -> bool {
    scope.is_empty()
        || path == scope
        || path
            .strip_prefix(scope)
            .is_some_and(|tail| tail.starts_with('/'))
}
fn scopes(input: Vec<String>) -> Result<BTreeSet<String>, ModelError> {
    let normalized = input
        .iter()
        .map(|scope| normalize_scope(scope))
        .collect::<Result<BTreeSet<_>, _>>()?;
    let mut result = BTreeSet::<String>::new();
    for scope in normalized {
        if !result.iter().any(|parent| within(&scope, parent)) {
            result.insert(scope);
        }
    }
    Ok(result)
}
fn normalize_scope(scope: &str) -> Result<String, ModelError> {
    if scope.is_empty() || scope.starts_with('/') {
        return Err(ModelError("expected a relative source scope".into()));
    }
    let scope = scope
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>()
        .join("/");
    if !scope.is_empty() {
        validate_path(&scope)?;
    }
    Ok(scope)
}
fn validate_path(path: &str) -> Result<(), ModelError> {
    if path.is_empty()
        || path.contains('\\')
        || path.as_bytes().get(1) == Some(&b':')
        || path.split('/').any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(ModelError(
            "expected a normalized relative source path".into(),
        ));
    }
    Ok(())
}
