//! gopls over captured Go modules and workspaces, with local dependency source.
use super::{
    inputs::{InputFiles, Inputs, absolute},
    project::Profile,
};
use crate::{
    dependency_sources::Input,
    lsp::{DocumentSync, Readiness, Setup},
};
use serde_json::json;
use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use vizzi_core::{
    go_module::{directives, module_path, unquote},
    model::{Document, Snapshot},
    policy::{Classification, GO_PROJECT_METADATA},
};

const CONFIG_BYTES: usize = 8 * 1024 * 1024;
const MANIFEST_BYTES: usize = 128 * 1024;

pub(super) struct Gopls;

impl Profile for Gopls {
    fn languages(&self) -> &'static [&'static str] {
        &["go"]
    }

    fn mirror_root(&self, workspace: &Path, temporary: &Path) -> PathBuf {
        go_path()
            .and_then(|path| gopath_relative(workspace, &path))
            .map_or_else(|| temporary.into(), |relative| temporary.join(relative))
    }

    fn checks_mirror_source(&self) -> bool {
        true
    }

    fn inputs<'a>(&'a self, root: &'a Path, snapshot: &'a Snapshot) -> Result<Inputs<'a>, String> {
        let mut files = InputFiles::default();
        let gopath = go_path();
        let mut fingerprint = blake3::Hasher::new();
        let mut captured = Vec::new();
        let mut has_work = false;
        let mut budget = CONFIG_BYTES;
        let mut native_budget: usize = 128 * 1024 * 1024;
        let mut cgo_sources = Vec::new();
        let go_directories: BTreeSet<_> = snapshot
            .documents()
            .iter()
            .filter(|doc| doc.classification().assigned_language() == Some("go"))
            .map(|doc| directory(doc.path()))
            .collect();
        for doc in snapshot.documents().iter().filter(|doc| {
            let dir = directory(doc.path());
            doc.classification().is_c_family()
                && (go_directories.contains(dir)
                    || (cgo_header(doc.path())
                        && std::iter::successors(Some(dir), |dir| {
                            (!dir.is_empty()).then(|| directory(dir))
                        })
                        .any(|dir| go_directories.contains(dir))))
        }) {
            native_budget = native_budget
                .checked_sub(doc.bytes())
                .ok_or("Captured cgo inputs exceed allowance")?;
            fingerprint.update(doc.version().as_str().as_bytes());
            super::hash_bytes(&mut fingerprint, doc.path().as_bytes());
            cgo_sources.push(doc);
        }
        for doc in snapshot.documents().iter().filter(|doc| matches!(doc.classification(),
            Classification::SourceOnly { language: Some(language), .. } if language == GO_PROJECT_METADATA
        )) {
            let name = doc.path();
            budget = budget.checked_sub(doc.bytes()).ok_or("Captured Go configuration exceeds allowance")?;
            let text = doc.captured().read_text(CONFIG_BYTES).map_err(|error| error.to_string())?
                .ok_or("Captured Go configuration is not UTF-8")?;
            fingerprint.update(doc.version().as_str().as_bytes());
            super::hash_bytes(&mut fingerprint, name.as_bytes());
            has_work |= name.rsplit('/').next() == Some("go.work");
            if is_manifest(name) {
                for (_, path) in local_paths(&text, false) {
                    let target = absolute(root.join(name).parent().ok_or("Go configuration parent is unavailable")?, Path::new(path.as_ref()));
                    if !target.starts_with(root) {
                        files.read(&target.join("go.mod"))?;
                        files.read(&target.join("go.sum"))?;
                    }
                }
            }
            captured.push((name, text));
        }
        for name in [
            "PATH",
            "GOOS",
            "GOARCH",
            "GOFLAGS",
            "GOPATH",
            "GOROOT",
            "GOMODCACHE",
            "GOENV",
            "GO111MODULE",
            "CGO_ENABLED",
        ] {
            if let Some(value) = std::env::var_os(name) {
                let value = value.as_encoded_bytes();
                fingerprint.update(name.as_bytes());
                fingerprint.update(&(value.len() as u64).to_le_bytes());
                fingerprint.update(value);
            }
        }
        Ok(files.freeze(
            fingerprint.finalize().to_hex().as_str(),
            &[include_bytes!("go.rs")],
            move |mirror| {
                for doc in cgo_sources {
                    let path = mirror.join(doc.path());
                    fs::create_dir_all(
                        path.parent()
                            .ok_or("Captured cgo source parent is unavailable")?,
                    )
                    .map_err(|error| error.to_string())?;
                    let bytes = doc
                        .captured()
                        .reader()
                        .read(0..doc.bytes(), CONFIG_BYTES)
                        .map_err(|error| error.to_string())?;
                    fs::write(path, bytes.as_ref()).map_err(|error| error.to_string())?;
                }
                for (name, text) in captured {
                    let path = mirror.join(name);
                    fs::create_dir_all(
                        path.parent()
                            .ok_or("Go configuration parent is unavailable")?,
                    )
                    .map_err(|e| e.to_string())?;
                    let source = root.join(name);
                    let parent = source
                        .parent()
                        .ok_or("Go configuration parent is unavailable")?;
                    let text = if is_manifest(name) {
                        std::borrow::Cow::Owned(rewrite(&text, parent, root, mirror, false))
                    } else if name == "vendor/modules.txt" || name.ends_with("/vendor/modules.txt")
                    {
                        let base = parent.parent().ok_or("Go vendor root is unavailable")?;
                        std::borrow::Cow::Owned(rewrite(&text, base, root, mirror, true))
                    } else {
                        text
                    };
                    fs::write(&path, text.as_bytes()).map_err(|e| e.to_string())?;
                }
                let settings = json!({"verboseWorkDoneProgress": false});
                let mut environment: Vec<_> = [
                    ("GOPROXY", "off"),
                    ("GOSUMDB", "off"),
                    ("GONOPROXY", "none"),
                    ("GOTOOLCHAIN", "local"),
                    ("GOPACKAGESDRIVER", "off"),
                    ("GOWORK", if has_work { "" } else { "off" }),
                ]
                .into_iter()
                .map(|(name, value)| (name.into(), Some(value.into())))
                .collect();
                if let Some(gopath) = gopath
                    && let Some(relative) = gopath_relative(root, &gopath)
                    && let Some(private) = mirror.ancestors().nth(relative.components().count())
                {
                    let original = || std::env::split_paths(&gopath);
                    let paths = std::env::join_paths(
                        std::iter::once(private.to_path_buf()).chain(original()),
                    )
                    .map_err(|error| error.to_string())?;
                    environment.push(("GOPATH".into(), Some(paths)));
                    if std::env::var_os("GOMODCACHE").is_none()
                        && let Some(first) = original().next()
                    {
                        environment.push((
                            "GOMODCACHE".into(),
                            Some(first.join("pkg/mod").into_os_string()),
                        ));
                    }
                }
                Ok(Setup {
                    arguments: vec!["serve".into()],
                    initialization: settings.clone(),
                    configuration: json!({"gopls": settings}),
                    readiness: Readiness::Immediate,
                    document_sync: DocumentSync::Ordered,
                    environment,
                })
            },
        ))
    }

    fn dependency_input(
        &self,
        workspace: &Path,
        path: &Path,
        configuration: &str,
        _: &str,
    ) -> Result<Input, String> {
        if path.starts_with(workspace) {
            return Err("Go source is outside the captured mirror".into());
        }
        dependency_input(path, configuration)
    }
}

fn go_path() -> Option<std::ffi::OsString> {
    std::env::var_os("GOPATH")
        .filter(|path| !path.is_empty())
        .or_else(|| {
            Some(
                directories::BaseDirs::new()?
                    .home_dir()
                    .join("go")
                    .into_os_string(),
            )
        })
}

fn gopath_relative(workspace: &Path, gopath: &std::ffi::OsStr) -> Option<PathBuf> {
    std::env::split_paths(gopath).find_map(|path| {
        let root = path.canonicalize().unwrap_or(path);
        let relative = workspace.strip_prefix(&root).ok()?;
        relative.starts_with("src").then(|| relative.to_path_buf())
    })
}

pub(crate) fn import_position(document: &Document, text: &str, byte: usize) -> bool {
    document.classification().assigned_language() == Some("go")
        && byte
            .checked_sub(1)
            .and_then(|at| text.as_bytes().get(at))
            .is_some_and(|byte| matches!(byte, b'"' | b'`'))
}

pub(super) fn missing_definition(error: &str, import: bool) -> bool {
    // gopls reports inactive files and unresolved imports as JSON-RPC errors.
    error.starts_with("Language server: no package metadata for file ")
        || (import
            && (error.starts_with("Language server: failed to resolve import ")
                || (error.starts_with("Language server: package ")
                    && error.ends_with(" has no readable files"))))
}

fn cgo_header(path: &str) -> bool {
    matches!(
        Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str()),
        Some("h" | "H" | "hh" | "hpp" | "hxx" | "inc" | "inl" | "ipp" | "tpp")
    )
}

fn directory(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(directory, _)| directory)
}

fn is_manifest(name: &str) -> bool {
    matches!(name.rsplit('/').next(), Some("go.mod" | "go.work"))
}

fn local_paths(
    text: &str,
    vendor: bool,
) -> impl Iterator<Item = (&str, std::borrow::Cow<'_, str>)> {
    directives(text).filter_map(move |(directive, args)| {
        let token = match (vendor, directive, args.as_slice()) {
            (false, "use", [path]) => path,
            (false, "replace", [.., "=>", path]) | (true, "#", [.., "=>", path]) => path,
            _ => return None,
        };
        Some((*token, unquote(token)?))
    })
}

fn rewrite(text: &str, directory: &Path, root: &Path, mirror: &Path, vendor: bool) -> String {
    let mut output = String::with_capacity(text.len());
    let mut copied = 0;
    for (token, value) in local_paths(text, vendor) {
        let value = Path::new(value.as_ref());
        let target = absolute(directory, value);
        let mapped = match target.strip_prefix(root) {
            Ok(local) if value.is_absolute() => mirror.join(local),
            Ok(_) => continue,
            Err(_) => target,
        };
        // Tokens borrow this exact input string.
        let start = token.as_ptr() as usize - text.as_ptr() as usize;
        output.push_str(&text[copied..start]);
        if vendor {
            output.push_str(&mapped.to_string_lossy());
        } else {
            output.push_str(&json!(mapped.to_string_lossy()).to_string());
        }
        copied = start + token.len();
    }
    output.push_str(&text[copied..]);
    output
}

pub(crate) fn vendored(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str() == "vendor")
}

pub(crate) fn dependency_input(path: &Path, configuration: &str) -> Result<Input, String> {
    if path.extension().is_none_or(|ext| ext != "go") {
        return Err("Unsupported external Go source".into());
    }
    let package_dir = path.parent().ok_or("Go package directory is unavailable")?;
    let mut root = package_dir.to_path_buf();
    let mut package = package_dir
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Go package name is unavailable")?
        .to_owned();
    let mut version = None;
    for ancestor in package_dir.ancestors().take(64) {
        if ancestor.file_name().is_some_and(|name| name == "src")
            && ancestor
                .parent()
                .is_some_and(|dir| dir.join("VERSION").is_file() && dir.join("pkg/tool").is_dir())
        {
            package = portable(
                package_dir
                    .strip_prefix(ancestor)
                    .map_err(|e| e.to_string())?,
            )?;
            break;
        }
        if let Ok(contents) = read_manifest(&ancestor.join("go.mod"))
            && let Some(module) = module_path(&contents)
        {
            root = ancestor.to_path_buf();
            package = module.to_string();
            version = root
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.rsplit_once('@'))
                .map(|(_, version)| version.to_owned());
            break;
        }
        if ancestor.file_name().is_some_and(|name| name == "vendor") {
            let relative = package_dir
                .strip_prefix(ancestor)
                .map_err(|e| e.to_string())?;
            package = portable(relative)?;
            if let Ok(contents) = read_manifest(&ancestor.join("modules.txt"))
                && let Some((module, release)) = vendor_module(&contents, &package)
            {
                let candidate = ancestor.join(module);
                if package_dir.starts_with(&candidate) {
                    root = candidate;
                    package = module.to_owned();
                    version = release.map(str::to_owned);
                }
            }
            break;
        }
    }
    Ok(Input {
        path: portable(path.strip_prefix(&root).map_err(|e| e.to_string())?)?,
        root,
        language: "go".into(),
        package,
        version,
        configuration: configuration.into(),
        mirror_path: None,
        installation: None,
        archive: None,
    })
}

fn vendor_module<'a>(text: &'a str, package: &str) -> Option<(&'a str, Option<&'a str>)> {
    let mut module = None;
    for line in text.lines() {
        if let Some(header) = line.strip_prefix("# ") {
            let mut words = header.split_ascii_whitespace();
            module = words
                .next()
                .map(|name| (name, words.next().filter(|word| word.starts_with('v'))));
        } else if line == package {
            return module;
        }
    }
    None
}

fn portable(path: &Path) -> Result<String, String> {
    Ok(path
        .to_str()
        .ok_or("Go source filename is not UTF-8")?
        .replace('\\', "/"))
}

fn read_manifest(path: &Path) -> Result<String, String> {
    if !fs::metadata(path)
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err("Go metadata must be a regular file".into());
    }
    let file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut text = String::new();
    file.take(MANIFEST_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|error| error.to_string())?;
    (text.len() <= MANIFEST_BYTES)
        .then_some(text)
        .ok_or_else(|| "Go metadata exceeds allowance".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_and_vendor_metadata_keep_the_same_local_replacements() {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("project");
        let mirror = directory.path().join("mirror");
        let target = project.join("local");
        let dependency = directory.path().join("dependency");
        let manifest = format!(
            "replace (\n example.test/local => {}\n example.test/dependency => ../dependency\n example.test/remote => example.test/fork v1.2.3\n)\n",
            json!(target)
        );
        let vendor = format!(
            "# example.test/local v0.0.0 => {}\n## explicit\nexample.test/local\n# example.test/dependency => ../dependency\n# example.test/remote => example.test/fork v1.2.3\n",
            target.display()
        );
        let from_manifest = rewrite(&manifest, &project, &project, &mirror, false);
        let from_vendor = rewrite(&vendor, &project, &project, &mirror, true);
        let targets = |text: &str, vendor| {
            local_paths(text, vendor)
                .map(|(_, path)| PathBuf::from(path.as_ref()))
                .collect::<Vec<_>>()
        };
        let expected = [mirror.join("local"), dependency];
        assert_eq!(targets(&from_manifest, false), expected);
        assert_eq!(targets(&from_vendor, true), expected);
        assert!(from_vendor.contains("example.test/fork v1.2.3"));
    }

    #[test]
    fn cgo_companion_files_come_from_the_same_capture_as_go_source() {
        use crate::{cache::Cache, engine::Engine, source::Directory};
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("project");
        let mirror = directory.path().join("mirror");
        fs::create_dir_all(root.join("audio/include")).unwrap();
        fs::create_dir_all(root.join("other")).unwrap();
        let header = root.join("audio/include/gain.h");
        fs::write(&header, "int gain(void);\n").unwrap();
        fs::write(root.join("other/gain.h"), "int unrelated(void);\n").unwrap();
        fs::write(
            root.join("audio/gain.go"),
            "package audio\n/* #include \"include/gain.h\" */\nimport \"C\"\n",
        )
        .unwrap();
        let snapshot = Engine::new(
            Directory::open(&root).unwrap(),
            Cache::new(directory.path().join("cache")),
            1,
        )
        .unwrap()
        .refresh(None, &|| false)
        .unwrap()
        .unwrap()
        .snapshot;
        fs::write(header, "int changed(void);\n").unwrap();
        Gopls
            .inputs(&root, &snapshot)
            .unwrap()
            .prepare(&mirror)
            .unwrap();
        assert_eq!(
            fs::read_to_string(mirror.join("audio/include/gain.h")).unwrap(),
            "int gain(void);\n"
        );
        assert!(!mirror.join("other/gain.h").exists());
    }
}
