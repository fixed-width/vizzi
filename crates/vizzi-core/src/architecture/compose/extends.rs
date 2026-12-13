//! Resolve only named ancestors of selected services. Retain captured trees so
//! inherited fields pass through exactly the same parser as direct fields.
use super::{
    BTreeMap, BTreeSet, Coverage, Document, Error, MAX_BYTES, Node, Parser, Reason, Snapshot,
    identifier, key, mapping, scalar,
};
use crate::architecture::{Evidence, Site, relative_file};
use std::{borrow::Cow, ops::Range};
use tree_sitter::Tree;

const CYCLE: Reason = Reason::new(
    "extends_cycle",
    "Circular Compose inheritance",
    "Check the extends chain for a repeated file and service.",
);
const MISSING: Reason = Reason::new(
    "extends_missing",
    "Missing Compose definition",
    "Check the service name and captured YAML path. Use a captured Compose filename for shared definitions.",
);
const PATH: Reason = Reason::new(
    "extends_path",
    "Unsupported Compose path",
    "Use a literal relative file path inside the capture.",
);
const INVALID: Reason = Reason::new(
    "extends_invalid",
    "Unsupported Compose inheritance",
    "Check for duplicate, invalid or indirect service definitions. Use a literal service and optional file.",
);
const LIMIT: Reason = Reason::new(
    "extends_limit",
    "Compose inheritance limit",
    "Use up to 16 ancestors per role, 32 extra files, 4 MiB of additional YAML and 8 MiB of expanded service definitions.",
);

struct File<'a> {
    doc: &'a Document,
    text: Cow<'a, str>,
    tree: Tree,
    services: BTreeMap<String, Option<Range<usize>>>,
}
impl<'a> File<'a> {
    fn parse(doc: &'a Document, text: Cow<'a, str>) -> Option<Self> {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_yaml::LANGUAGE.into())
            .ok()?;
        let tree = parser.parse(text.as_bytes(), None)?;
        if tree.root_node().has_error() {
            return None;
        }
        let mut services = BTreeMap::new();
        let mut found = false;
        for item in mapping(tree.root_node())? {
            if key(&text, item) != Some("services") {
                continue;
            }
            if found {
                return None;
            }
            found = true;
            for pair in mapping(item.child_by_field_name("value")?)? {
                if let Some(name) = key(&text, pair).filter(|s| identifier(s)) {
                    services
                        .entry(name.into())
                        .and_modify(|v| *v = None)
                        .or_insert(Some(pair.byte_range()));
                }
            }
        }
        Some(Self {
            doc,
            text,
            tree,
            services,
        })
    }
    fn definition(&self, name: &str) -> Result<Node<'_>, Reason> {
        let range = self
            .services
            .get(name)
            .ok_or(MISSING)?
            .as_ref()
            .ok_or(INVALID)?;
        self.tree
            .root_node()
            .named_descendant_for_byte_range(range.start, range.end)
            .ok_or(INVALID)
    }
}

fn parent(text: &str, field: Node<'_>, path: &str) -> Result<(String, String), Reason> {
    let value = field.child_by_field_name("value").ok_or(INVALID)?;
    let mut name = scalar(text, value);
    let mut file = None;
    if let Some(fields) = mapping(value) {
        for pair in fields {
            let raw =
                scalar(text, pair.child_by_field_name("value").ok_or(INVALID)?).ok_or(INVALID)?;
            match key(text, pair) {
                Some("service") if name.is_none() => name = Some(raw),
                Some("file") if file.is_none() => file = Some(raw),
                _ => return Err(INVALID),
            }
        }
    }
    let service = name.filter(|s| identifier(s)).ok_or(INVALID)?;
    let path = match file {
        Some(raw) => relative_file(path, raw).ok_or(PATH)?,
        None => path.into(),
    };
    Ok((path, service.into()))
}

struct Step {
    path: String,
    service: String,
    via: Site,
}
#[derive(Default)]
pub(super) struct Library<'a> {
    files: BTreeMap<String, Option<File<'a>>>,
    chains: BTreeMap<(bool, String), Vec<Step>>,
    extra: usize,
    bytes: usize,
    expanded: usize,
    pub omissions: usize,
}
impl<'a> Library<'a> {
    pub fn prepare(
        snapshot: &'a Snapshot,
        base: (&'a Document, &'a str),
        overlay: Option<(&'a Document, &'a str)>,
        coverage: &mut Coverage,
    ) -> Result<Self, Error> {
        let mut library = Self::default();
        for (i, (doc, text)) in std::iter::once(base).chain(overlay).enumerate() {
            if !text.contains("extends") {
                continue;
            }
            let Some(file) = File::parse(doc, Cow::Borrowed(text)) else {
                continue;
            };
            let names = file.services.keys().cloned().collect::<Vec<_>>();
            library.files.insert(doc.path().into(), Some(file));
            for name in names {
                match library.trace(snapshot, doc, &name)? {
                    Ok(chain) if !chain.is_empty() => {
                        library.chains.insert((i != 0, name), chain);
                    }
                    Err((reason, site)) => {
                        coverage.record_site(reason, &site);
                        library.omissions += 1;
                    }
                    _ => {}
                }
            }
        }
        Ok(library)
    }

    fn load(&mut self, snapshot: &'a Snapshot, path: &str) -> Result<Option<Reason>, Error> {
        if self.files.contains_key(path) {
            return Ok(None);
        }
        let Some(doc) = snapshot
            .file_by_path(path)
            .filter(|d| matches!(d.path().rsplit_once('.'), Some((_, "yaml" | "yml"))))
        else {
            return Ok(Some(MISSING));
        };
        let len = doc.captured().len();
        if self.extra >= 32 || len > MAX_BYTES || self.bytes + len > 4 * MAX_BYTES {
            return Ok(Some(LIMIT));
        }
        self.extra += 1;
        self.bytes += len;
        let file = doc
            .captured()
            .read_text(MAX_BYTES)?
            .and_then(|text| File::parse(doc, text));
        self.files.insert(path.into(), file);
        Ok(None)
    }
    fn trace(
        &mut self,
        snapshot: &'a Snapshot,
        doc: &Document,
        role: &str,
    ) -> Result<Result<Vec<Step>, (Reason, Site)>, Error> {
        let mut path = doc.path().to_owned();
        let mut name = role.to_owned();
        let mut seen = BTreeSet::new();
        let mut via = Site::at(doc, 1);
        let mut chain = vec![];
        loop {
            if !seen.insert((path.clone(), name.clone())) {
                return Ok(Err((CYCLE, via)));
            }
            if let Some(reason) = self.load(snapshot, &path)? {
                return Ok(Err((reason, via)));
            }
            let Some(file) = &self.files[&path] else {
                return Ok(Err((INVALID, via)));
            };
            let pair = match file.definition(&name) {
                Ok(pair) => pair,
                Err(reason) => return Ok(Err((reason, via))),
            };
            if !chain.is_empty() {
                self.expanded += pair.byte_range().len();
                if self.expanded > 8 * MAX_BYTES {
                    return Ok(Err((LIMIT, via)));
                }
            }
            let Some(fields) = pair.child_by_field_name("value").and_then(mapping) else {
                return if chain.is_empty() {
                    Ok(Ok(chain))
                } else {
                    Ok(Err((INVALID, via)))
                };
            };
            let mut parents = fields
                .into_iter()
                .filter(|&f| key(&file.text, f) == Some("extends"));
            let Some(field) = parents.next() else {
                return Ok(Ok(chain));
            };
            via = Site::at(file.doc, field.start_position().row + 1);
            if parents.next().is_some() {
                return Ok(Err((INVALID, via)));
            }
            if chain.len() >= 16 {
                return Ok(Err((LIMIT, via)));
            }
            (path, name) = match parent(&file.text, field, &path) {
                Ok(target) => target,
                Err(reason) => return Ok(Err((reason, via))),
            };
            chain.push(Step {
                path: path.clone(),
                service: name.clone(),
                via: via.clone(),
            });
        }
    }
    pub fn apply<'b>(
        &'b self,
        overlay: bool,
        role: &str,
        mut apply: impl FnMut(
            &'b Document,
            &'b str,
            Node<'b>,
            Vec<Evidence>,
        ) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        if let Some(chain) = self.chains.get(&(overlay, role.into())) {
            for (i, step) in chain.iter().enumerate().rev() {
                let file = self.files[&step.path].as_ref().expect("resolved file");
                let pair = file.definition(&step.service).expect("resolved service");
                let via = chain[..=i]
                    .iter()
                    .map(|s| Evidence {
                        label: "Extends",
                        site: s.via.clone(),
                    })
                    .collect();
                apply(file.doc, &file.text, pair, via)?;
            }
        }
        Ok(())
    }
    pub fn documents(&self) -> impl Iterator<Item = &Document> {
        self.files.values().flatten().map(|f| f.doc)
    }
}
