use super::super::{membership, source_language};
use super::{Coverage, Edge, Group, Map, Member, Occurrence, Query, Result, boundaries, imports};
use crate::{
    model::{Analysis, Coverage as Syntax, Document, Fact, Snapshot},
    modules::{Module, ModuleCache, ModuleIndex},
    structure::{NAME_BYTES, call_language, callable_kind},
};
use std::collections::BTreeMap;

const FILES: usize = 1024;
pub(super) const GROUPS: usize = 1024;
const MEMBERS: usize = 16384;
pub(super) const SITES: usize = 131_072;
const EDGES: usize = 4096;
pub(super) const LIMIT: &str =
    "Selection exceeds the component map limit. Choose fewer folders, files or declarations.";

#[derive(Clone, Copy)]
pub(super) struct Destination {
    pub group: usize,
    pub member: Member,
}

#[derive(Default)]
struct Names<'a>(BTreeMap<&'a str, BTreeMap<&'a str, Vec<Destination>>>);

impl<'a> Names<'a> {
    fn insert(&mut self, language: &'a str, fact: &'a Fact, destination: Destination) {
        if !callable_kind(&fact.kind) {
            return;
        }
        let names = self.0.entry(call_language(language)).or_default();
        let mut add = |name: &'a str| {
            if name.len() > NAME_BYTES {
                return;
            }
            names.entry(name).or_default().push(destination);
        };
        add(fact.name.as_str());
        if matches!(language, "c" | "cpp")
            && fact.kind == "function"
            && let Some(start) = fact.unqualified_name_start
            && let Some(name) = fact.name.get(start..)
            && name != fact.name
        {
            add(name);
        }
    }

    fn find(&self, language: &str, name: &str) -> &[Destination] {
        self.0
            .get(call_language(language))
            .and_then(|names| names.get(name))
            .map_or(&[], Vec::as_slice)
    }
}

#[derive(Default)]
pub(super) struct Links {
    counts: BTreeMap<(usize, Option<usize>, &'static str, &'static str), usize>,
    pub(super) edges: Vec<Edge>,
    total: usize,
}

impl Links {
    pub fn add(
        &mut self,
        from: usize,
        to: Option<usize>,
        kind: &'static str,
        explanation: &'static str,
        site: Occurrence,
    ) -> Result<()> {
        if self.total >= SITES {
            return Err(LIMIT);
        }
        let index = *self
            .counts
            .entry((from, to, kind, explanation))
            .or_insert_with(|| {
                self.edges.push(Edge {
                    from,
                    to,
                    kind,
                    explanation,
                    sites: vec![],
                });
                self.edges.len() - 1
            });
        if index >= EDGES {
            return Err(LIMIT);
        }
        self.total += 1;
        self.edges[index].sites.push(site);
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Groups {
    pub entries: Vec<Group>,
    ids: BTreeMap<String, usize>,
}

impl Groups {
    fn ensure(
        &mut self,
        doc: usize,
        id: String,
        label: String,
        root: String,
        basis: &'static str,
        explanation: &'static str,
    ) -> Result<usize> {
        let index = *self.ids.entry(id).or_insert_with(|| {
            self.entries.push(Group {
                label,
                root,
                basis,
                explanation,
                files: vec![],
                declarations: vec![],
                types: vec![],
                entries: vec![],
                exits: vec![],
            });
            self.entries.len() - 1
        });
        if index >= GROUPS {
            return Err(LIMIT);
        }
        let files = &mut self.entries[index].files;
        if files.last() != Some(&doc) {
            files.push(doc);
        }
        Ok(index)
    }

    pub fn file(&mut self, index: usize, doc: &Document) -> Result<usize> {
        self.ensure(
            index,
            format!("file:{}", doc.id().as_str()),
            doc.path().into(),
            doc.path().into(),
            "file",
            "Captured file",
        )
    }

    fn module(&mut self, index: usize, module: Module) -> Result<usize> {
        let explanation = ModuleIndex::description(&module);
        self.ensure(
            index,
            module.id,
            module.label,
            module.root,
            module.basis,
            explanation,
        )
    }

    fn declaration(&mut self, doc: &Document, member: Member) -> Result<usize> {
        let entry = doc.entry(member.index).expect("captured declaration");
        let mut name = entry.name;
        if entry.name_truncated {
            name.push('…');
        }
        let fact = &doc.analyses()[member.analysis].facts[member.ordinal];
        let (site, column) = super::position(doc, fact.name_span.as_ref().unwrap_or(&fact.span));
        let root = format!("{} · line {} · byte {}", doc.path(), site.line, column + 1);
        self.ensure(
            member.doc,
            format!("entity:{}", entry.id.as_str()),
            name,
            root,
            "declaration",
            "Selected declaration",
        )
    }
}

pub(super) struct File<'a> {
    pub index: usize,
    pub doc: &'a Document,
    pub whole: bool,
    pub base: Option<usize>,
    pub declarations: BTreeMap<(usize, usize), Destination>,
}

impl File<'_> {
    /// A single group can represent a referenced file, but does not own its top-level calls.
    pub fn single_group(&self) -> Option<usize> {
        let group = self.declarations.values().next()?.group;
        self.declarations
            .values()
            .all(|d| d.group == group)
            .then_some(group)
    }

    pub fn context(&self, groups: &mut Groups) -> Result<usize> {
        match self.base {
            Some(id) => Ok(id),
            None => groups.file(self.index, self.doc),
        }
    }

    fn calls(
        &self,
        names: &Names,
        groups: &mut Groups,
        links: &mut Links,
        coverage: &mut Coverage,
    ) -> Result<()> {
        for (a, analysis) in self.doc.analyses().iter().enumerate() {
            let Some(calls) = &analysis.calls else {
                coverage.calls_limited += 1;
                continue;
            };
            coverage.calls_limited += usize::from(calls.omitted > 0);
            let language = &analysis.context.language;
            for call in &calls.sites {
                let from = match call.owner {
                    Some(owner) => {
                        let Some(owner) = self.declarations.get(&(a, owner)) else {
                            continue;
                        };
                        owner.group
                    }
                    None if self.whole => self.context(groups)?,
                    None => continue,
                };
                let mut alternatives = Vec::new();
                let mut additional = 0;
                let (destination, kind, reason) = if let Some(binding) = &call.target {
                    (
                        self.declarations.get(&(a, binding.declaration)).copied(),
                        "bound",
                        "Source-local call binding",
                    )
                } else {
                    let hit = call
                        .name
                        .as_deref()
                        .filter(|_| !call.semantic_only(language))
                        .map_or(&[][..], |name| names.find(language, name));
                    let hit = match hit {
                        [single] => Some(*single),
                        others => {
                            alternatives.extend(others.iter().take(8).map(|d| d.member));
                            additional = others.len().saturating_sub(8);
                            None
                        }
                    };
                    (
                        hit,
                        "candidate",
                        "One compatible declaration name in this selection. The call target is unverified.",
                    )
                };
                let (kind, reason) = if destination.is_none() {
                    (
                        "unresolved_call",
                        "No unique supported call target in this selection",
                    )
                } else {
                    (kind, reason)
                };
                links.add(
                    from,
                    destination.map(|d| d.group),
                    kind,
                    reason,
                    Occurrence {
                        target_file: None,
                        caller: call
                            .owner
                            .and_then(|n| self.declarations.get(&(a, n)))
                            .map(|d| d.member),
                        alternatives,
                        additional,
                        classified: false,
                        doc: self.index,
                        span: call.name_span.as_ref().unwrap_or(&call.span).clone(),
                        spelling: if call.spelling.contains(['(', '[', '"', '\'', '`']) {
                            call.name.clone().unwrap_or_else(|| "Call".into())
                        } else {
                            call.spelling.clone()
                        },
                        terminal: call.name.clone(),
                        target: destination.map(|d| d.member),
                    },
                )?;
            }
        }
        Ok(())
    }
}

fn facts(doc: &Document) -> impl Iterator<Item = (usize, usize, &Analysis, &Fact)> {
    doc.analyses().iter().enumerate().flat_map(|(a, analysis)| {
        analysis
            .facts
            .iter()
            .enumerate()
            .map(move |(ordinal, fact)| (a, ordinal, analysis, fact))
    })
}

pub(super) fn project(snapshot: &Snapshot, query: &Query) -> Result<Map> {
    if query.peers.len() > 128
        || query.peers.iter().any(|peer| {
            !crate::architecture::identifier(&peer.host)
                || !crate::architecture::identifier(&peer.setting)
        })
    {
        return Err("Choose up to 128 captured address references.");
    }
    if query.roots.is_empty()
        || query.roots.len() > 16
        || !query.roots.iter().all(|root| root.valid(snapshot))
    {
        return Err("Choose 1–16 captured source folders, files or declarations.");
    }
    let modules = if query.by_declaration {
        ModuleIndex::empty(snapshot.workspace())
    } else {
        ModuleIndex::new(snapshot, &mut ModuleCache::default())
    };
    let mut groups = Groups::default();
    let mut files = Vec::new();
    let mut names = Names::default();
    let mut coverage = Coverage::default();
    let mut members = 0;
    for (index, doc) in snapshot.documents().iter().enumerate() {
        if source_language(doc).is_none() {
            continue;
        }
        let Some((whole, selected)) = membership(&query.roots, doc) else {
            continue;
        };
        if files.len() >= FILES {
            return Err(LIMIT);
        }
        let mut file = File {
            index,
            doc,
            whole,
            base: None,
            declarations: BTreeMap::new(),
        };
        if doc.analyses().iter().any(|a| a.coverage == Syntax::Partial) {
            coverage.partial += 1;
        } else if !doc.analyses().iter().any(|a| a.coverage == Syntax::Syntax) {
            coverage.unavailable += 1;
        }
        for (i, (a, ordinal, analysis, fact)) in facts(doc).enumerate() {
            if !whole && !selected.contains(&doc.entity_id(analysis, fact).as_str()) {
                continue;
            }
            if members >= MEMBERS {
                return Err(LIMIT);
            }
            members += 1;
            let member = Member {
                doc: index,
                analysis: a,
                ordinal,
                index: i,
            };
            let group = if query.by_declaration {
                groups.declaration(doc, member)?
            } else if let Some(module) = modules.for_fact(doc, analysis, ordinal) {
                groups.module(index, module)?
            } else {
                groups.file(index, doc)?
            };
            let entry = &mut groups.entries[group];
            entry.declarations.push(member);
            if super::type_kind(&fact.kind) {
                entry.types.push(member);
            }
            let destination = Destination { group, member };
            file.declarations.insert((a, ordinal), destination);
            names.insert(&analysis.context.language, fact, destination);
        }
        if whole {
            file.base = if !query.by_declaration
                && let Some(module) = doc
                    .analyses()
                    .first()
                    .and_then(|a| modules.file_module(doc, a))
            {
                Some(groups.module(index, module)?)
            } else if file.declarations.is_empty() {
                Some(groups.file(index, doc)?)
            } else {
                None
            };
        }
        files.push(file);
    }
    coverage.files = files.len();
    let mut links = Links::default();
    for file in &files {
        file.calls(&names, &mut groups, &mut links, &mut coverage)?;
    }
    let mut inventory = boundaries::Inventory::new(&query.peers, &files);
    imports::collect(
        snapshot,
        &files,
        &mut groups,
        &mut links,
        &mut coverage,
        query.by_declaration,
        &mut inventory,
    )?;
    let file_owners = files
        .iter()
        .filter(|f| f.whole)
        .filter_map(|file| {
            let owner = file
                .base
                .or_else(|| {
                    groups
                        .ids
                        .get(&format!("file:{}", file.doc.id().as_str()))
                        .copied()
                })
                .or_else(|| file.single_group())?;
            Some((file.index, owner))
        })
        .collect();
    let mut map = Map {
        responsibilities: vec![],
        snapshot: snapshot.id().clone(),
        peers: query.peers.clone(),
        roots: query.roots.clone(),
        by_declaration: query.by_declaration,
        file_owners,
        groups: groups.entries,
        edges: links.edges,
        coverage,
    };
    if !query.responsibilities.is_empty() {
        super::responsibilities::apply(snapshot, &mut map, &query.responsibilities, inventory)?;
    } else {
        inventory.finish(snapshot, &mut map.groups, &mut map.edges, &mut map.coverage);
    }
    Ok(map)
}
