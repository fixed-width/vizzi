//! Written Go package relationships within a captured module or go.work workspace.
use super::references::TargetMatch;
use crate::{
    go_module::{
        captured_module_name, directives, enclosing_files, import_path, nearest_manifest,
        package_name, unquote,
    },
    model::{Snapshot, SourceReadError},
    modules::join,
};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

const MANIFEST_BYTES: usize = 128 * 1024;
const CONTEXT_FILES: usize = 128;
const PACKAGE_FILES: usize = 512;

pub(super) struct Imports<'a> {
    snapshot: &'a Snapshot,
    contexts: BTreeMap<String, Result<Context, SourceReadError>>,
    workspaces: BTreeMap<String, Result<Option<Workspace<'a>>, SourceReadError>>,
    packages: BTreeMap<String, TargetMatch<'a>>,
}

struct Workspace<'a> {
    path: String,
    text: Cow<'a, str>,
    roots: BTreeSet<String>,
}

#[derive(Default)]
struct Context {
    modules: Vec<(String, String)>,
    vendor: BTreeSet<String>,
    vendor_dir: String,
}

impl<'a> Imports<'a> {
    pub(super) fn new(snapshot: &'a Snapshot) -> Self {
        Self {
            snapshot,
            contexts: BTreeMap::new(),
            workspaces: BTreeMap::new(),
            packages: BTreeMap::new(),
        }
    }

    pub(super) fn target(&mut self, source: &str, spelling: &str) -> TargetMatch<'a> {
        let Some(name) = unquote(spelling).filter(|name| import_path(name).is_some()) else {
            return TargetMatch::Missing;
        };
        let Some(manifest) = nearest_manifest(self.snapshot, source) else {
            return TargetMatch::Missing;
        };
        let mut selected = None;
        for path in enclosing_files(manifest.path(), "go.work") {
            match self
                .workspaces
                .entry(path.clone())
                .or_insert_with(|| workspace(self.snapshot, path))
            {
                Ok(Some(work)) => {
                    if work.roots.contains(parent(manifest.path())) {
                        selected = Some(work.path.clone());
                    }
                    break;
                }
                Ok(None) => {}
                Err(_) => return TargetMatch::Unavailable,
            }
        }
        let work = selected
            .as_ref()
            .and_then(|path| self.workspaces.get(path)?.as_ref().ok()?.as_ref());
        let key = work.map_or(manifest.path(), |work| work.path.as_str());
        let context = self
            .contexts
            .entry(key.into())
            .or_insert_with(|| context(self.snapshot, manifest.path(), work));
        let Ok(context) = context else {
            return TargetMatch::Unavailable;
        };
        let mut found = BTreeSet::new();
        if context.vendor.contains(name.as_ref()) {
            let directory = format!("{}/{name}", context.vendor_dir);
            return package(&mut self.packages, self.snapshot, directory);
        }
        for (module, root) in &context.modules {
            let suffix = if name == module.as_str() {
                ""
            } else if let Some(suffix) = name
                .strip_prefix(module)
                .and_then(|path| path.strip_prefix('/'))
            {
                suffix
            } else {
                continue;
            };
            let directory = if suffix.is_empty() {
                root.clone()
            } else {
                at(root, suffix)
            };
            if nearest_manifest(self.snapshot, &at(&directory, "source.go"))
                .is_none_or(|manifest| parent(manifest.path()) != root)
            {
                continue;
            }
            match package(&mut self.packages, self.snapshot, directory) {
                TargetMatch::Matched(path) => {
                    found.insert(path);
                }
                TargetMatch::Ambiguous => return TargetMatch::Ambiguous,
                TargetMatch::Missing => {}
                TargetMatch::Unavailable => return TargetMatch::Unavailable,
            }
        }
        if found.len() > 1 {
            TargetMatch::Ambiguous
        } else {
            found
                .pop_first()
                .map_or(TargetMatch::Missing, TargetMatch::Matched)
        }
    }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn at(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.into()
    } else {
        format!("{directory}/{name}")
    }
}

fn local(directory: &str, path: &str) -> Option<String> {
    let path = unquote(path)?;
    if path == "." {
        return Some(directory.to_owned());
    }
    if !path.starts_with('/') && !path.contains([':', '\\']) {
        // The resolver also needs to represent the repository root as a valid directory.
        let path = format!("{path}/go.mod");
        return join(directory, &path).map(|manifest| parent(&manifest).to_owned());
    }
    None
}

fn source<'a>(snapshot: &'a Snapshot, path: &str) -> Result<Option<Cow<'a, str>>, SourceReadError> {
    let Some(doc) = snapshot
        .file_by_path(path)
        .filter(|doc| doc.bytes() <= MANIFEST_BYTES)
    else {
        return Ok(None);
    };
    doc.captured().read_text(MANIFEST_BYTES)
}

fn workspace(snapshot: &Snapshot, path: String) -> Result<Option<Workspace<'_>>, SourceReadError> {
    let Some(text) = source(snapshot, &path)? else {
        return Ok(None);
    };
    let mut roots = BTreeSet::new();
    for (directive, args) in directives(&text) {
        if let ("use", [dir]) = (directive, args.as_slice())
            && let Some(root) = local(parent(&path), dir)
        {
            roots.insert(root);
            if roots.len() > CONTEXT_FILES {
                roots.clear();
                break;
            }
        }
    }
    Ok(Some(Workspace { path, text, roots }))
}

fn context(
    snapshot: &Snapshot,
    manifest: &str,
    work: Option<&Workspace<'_>>,
) -> Result<Context, SourceReadError> {
    let root = parent(manifest);
    let mut context = Context::default();
    let mut requirements = BTreeMap::new();
    let mut module_replacements = Replacements::new();
    let roots = work.map_or_else(
        || vec![root],
        |work| work.roots.iter().map(String::as_str).collect(),
    );
    for dir in roots {
        let path = at(dir, "go.mod");
        let Some(text) = source(snapshot, &path)? else {
            continue;
        };
        if let Some(name) = snapshot
            .file_by_path(&path)
            .and_then(|doc| captured_module_name(doc, &text))
        {
            context.modules.push((name.into_owned(), dir.into()));
        }
        for (directive, args) in directives(&text) {
            if let ("require", [name, version]) = (directive, args.as_slice())
                && let Some(name) = module_name(name)
                && let Some(version) = unquote(version)
            {
                requirements
                    .entry(name)
                    .or_insert_with(BTreeSet::new)
                    .insert(version.into_owned());
            }
        }
        add_replacements(&mut module_replacements, &text, dir);
    }

    let mut work_replacements = Replacements::new();
    if let Some(work) = work {
        add_replacements(&mut work_replacements, &work.text, parent(&work.path));
    }
    for name in module_replacements
        .keys()
        .chain(work_replacements.keys())
        .collect::<BTreeSet<_>>()
    {
        if context.modules.iter().any(|(module, _)| module == name) {
            continue;
        }
        let versions = requirements.get(name);
        let target = select_replacement(work_replacements.get(name), versions)
            .or_else(|| select_replacement(module_replacements.get(name), versions));
        if let Some(Some(dir)) = target {
            context.modules.push((name.clone(), dir.clone()));
        }
    }
    let vendor_dir = at(work.map_or(root, |work| parent(&work.path)), "vendor");
    if let Some(text) = source(snapshot, &at(&vendor_dir, "modules.txt"))? {
        context.vendor = text
            .lines()
            .filter_map(import_path)
            .map(str::to_owned)
            .collect();
        context.vendor_dir = vendor_dir;
    }
    Ok(context)
}

// A replacement without a captured local path still shadows a lower-priority
// replacement. Conflicting paths for the same exact selector supply no match.
type Versions = BTreeMap<Option<String>, Option<String>>;
type Replacements = BTreeMap<String, Versions>;

fn module_name(token: &str) -> Option<String> {
    let name = unquote(token)?;
    import_path(&name)?;
    Some(name.into_owned())
}

fn add_replacements(replacements: &mut Replacements, text: &str, directory: &str) {
    for (name, version, target) in directives(text)
        .filter_map(|(directive, args)| {
            if directive != "replace" {
                return None;
            }
            let arrow = args.iter().position(|token| *token == "=>")?;
            let (name, version) = match &args[..arrow] {
                [name] => (module_name(name)?, None),
                [name, version] => (module_name(name)?, Some(unquote(version)?.into_owned())),
                _ => return None,
            };
            let target = match &args[arrow + 1..] {
                [path] => local(directory, path),
                [_, _] => None,
                _ => return None,
            };
            Some((name, version, target))
        })
        .take(CONTEXT_FILES)
    {
        match replacements.entry(name).or_default().entry(version) {
            Entry::Vacant(entry) => {
                entry.insert(target);
            }
            Entry::Occupied(mut entry) if entry.get() != &target => {
                entry.insert(None);
            }
            Entry::Occupied(_) => {}
        }
    }
}

fn select_replacement<'a>(
    rules: Option<&'a Versions>,
    required: Option<&BTreeSet<String>>,
) -> Option<&'a Option<String>> {
    let rules = rules?;
    if let Some(versions) = required {
        if versions.len() == 1 {
            let version = versions.first()?.clone();
            return rules.get(&Some(version)).or_else(|| rules.get(&None));
        }
        if versions
            .iter()
            .any(|version| rules.contains_key(&Some(version.clone())))
        {
            // Differing direct requirements leave version selection to the Go tool.
            return Some(&None);
        }
    }
    rules.get(&None)
}

fn package<'a>(
    cache: &mut BTreeMap<String, TargetMatch<'a>>,
    snapshot: &'a Snapshot,
    directory: String,
) -> TargetMatch<'a> {
    *cache.entry(directory).or_insert_with_key(|directory| {
        let prefix = at(directory, "");
        let docs = snapshot.documents();
        let start = docs.partition_point(|doc| doc.path() < prefix.as_str());
        let mut docs = &docs[start..];
        let mut first = None;
        let mut candidates = 0;
        while let Some((doc, rest)) = docs.split_first() {
            let Some(tail) = doc.path().strip_prefix(&prefix) else {
                break;
            };
            if let Some(slash) = tail.find('/') {
                let child = &doc.path()[..prefix.len() + slash + 1];
                docs = &docs[docs.partition_point(|doc| doc.path().starts_with(child))..];
                continue;
            }
            docs = rest;
            if doc.classification().assigned_language() != Some("go") || tail.ends_with("_test.go")
            {
                continue;
            }
            candidates += 1;
            if candidates > PACKAGE_FILES {
                return TargetMatch::Ambiguous;
            }
            let Some(name) = package_name(doc) else {
                continue;
            };
            match first {
                None => first = Some((name, doc.path())),
                Some((other, _)) if other != name => return TargetMatch::Ambiguous,
                _ => {}
            }
        }
        first.map_or(TargetMatch::Missing, |(_, path)| TargetMatch::Matched(path))
    })
}
