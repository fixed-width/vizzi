//! Source evidence for ways into and out of a selected implementation.
mod declarations;
mod network;
mod registrations;

use super::{
    Coverage, Edge, Group, Item, Lookup, Member, Page, Result, Row, Snapshot,
    build::{Destination, File, Groups},
    file_item, position, source_language, target,
};
use crate::{
    service_map::operations::syntax::{self, Invocation},
    structure::{NAME_BYTES, call_language},
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};
use tree_sitter::{Node, Tree};

const LIMIT: usize = super::build::SITES;
const ALTERNATIVES: usize = 8;

#[derive(Clone)]
pub(super) enum Site {
    Declaration(Member),
    File(usize),
    Written(usize, Range<usize>, String),
}

impl Site {
    pub(super) fn item(&self, snapshot: &Snapshot) -> Item {
        match self {
            Self::Declaration(member) => member.item(snapshot),
            Self::File(index) => {
                let doc = &snapshot.documents()[*index];
                file_item(
                    doc,
                    source_language(doc).expect("selected source"),
                    target(doc),
                )
            }
            Self::Written(index, span, label) => {
                let (site, column) = position(&snapshot.documents()[*index], span);
                Item::Reference {
                    site,
                    column,
                    spelling: label.clone(),
                }
            }
        }
    }
}

pub(super) struct Point {
    operation: Option<usize>,
    pub(super) owner: Option<Member>,
    pub(super) kind: &'static str,
    pub(super) explanation: &'static str,
    pub(super) site: Site,
    pub(super) choices: Vec<(&'static str, Site)>,
    pub(super) additional: usize,
    pub(super) peers: Vec<usize>,
}

impl Point {
    fn new(kind: &'static str, explanation: &'static str, site: Site) -> Self {
        Self {
            operation: None,
            owner: None,
            kind,
            explanation,
            site,
            choices: vec![],
            additional: 0,
            peers: vec![],
        }
    }
    fn owned(mut self, owner: Option<Member>) -> Self {
        self.owner = owner;
        self
    }
    fn row(&self, snapshot: &Snapshot, group: usize, index: usize) -> Row {
        Row {
            source: self.site.item(snapshot),
            // A command may be a top-level region. Only offer its precise
            // function when the analyser associated one with this landmark.
            target: if self.kind == "command" {
                self.owner.map(|member| member.item(snapshot))
            } else {
                None
            },
            boundary: Some(Evidence {
                owner: self.owner.and_then(|member| {
                    let doc = &snapshot.documents()[member.doc];
                    let entry = doc.entry(member.index)?;
                    let mut name = entry.name;
                    if entry.name_truncated {
                        name.push('…');
                    }
                    Some(name)
                }),
                operation: self.operation.and_then(|byte| match self.site {
                    Site::Written(doc, _, _) => Some(crate::service_map::operations::Endpoint::at(
                        &snapshot.documents()[doc],
                        byte,
                    )),
                    _ => None,
                }),
                index,
                group,
                kind: self.kind,
                explanation: self.explanation,
                additional: self.additional,
                peers: self.peers.clone(),
                targets: self
                    .choices
                    .iter()
                    .map(|(kind, site)| Choice {
                        kind,
                        source: site.item(snapshot),
                    })
                    .collect(),
            }),
        }
    }
}

#[derive(Serialize)]
pub(super) struct Evidence {
    // Display context only. Traces still use the exact group and site index.
    #[serde(skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    operation: Option<crate::service_map::operations::Endpoint>,
    index: usize,
    group: usize,
    kind: &'static str,
    explanation: &'static str,
    targets: Vec<Choice>,
    additional: usize,
    peers: Vec<usize>,
}

#[derive(Serialize)]
struct Choice {
    kind: &'static str,
    source: Item,
}

pub(super) fn page(
    snapshot: &Snapshot,
    groups: &[Group],
    index: Option<usize>,
    entries: bool,
    category: Option<&str>,
    offset: usize,
) -> Result<Page> {
    if index.is_some_and(|i| i >= groups.len()) {
        return Err("Unknown component");
    }
    let mut categories = BTreeMap::new();
    let mut rows = Vec::new();
    for (i, group) in groups.iter().enumerate() {
        if index.is_some_and(|g| g != i) {
            continue;
        }
        for (index, point) in (if entries {
            &group.entries
        } else {
            &group.exits
        })
        .iter()
        .enumerate()
        {
            *categories.entry(point.kind).or_default() += 1;
            // Keep the unfiltered coordinates used by reverse traces. Filter
            // before paging so unresolved calls cannot bury service interactions.
            let include = match category {
                None => true,
                Some("interactions") => {
                    matches!(point.kind, "network" | "publication" | "data_access")
                }
                Some(kind) => kind == point.kind,
            };
            if include {
                rows.push((i, index, point));
            }
        }
    }
    let mut page = Page::new(snapshot, &rows, offset, |(i, index, point)| {
        point.row(snapshot, *i, *index)
    });
    page.categories = categories;
    Ok(page)
}

// A contract looks up marked implementations only. A plain callback can have
// several spelling matches and none of them is promoted to a binding.
#[derive(Clone, Copy, Ord, PartialOrd, Eq, PartialEq)]
enum Role {
    Function,
    Contract,
    Implementation,
}
type Key = (Role, String, String);
fn key(role: Role, language: &str, name: &str) -> Key {
    (role, call_language(language).into(), name.into())
}

struct Pending {
    group: usize,
    entry: bool,
    point: Point,
    lookup: Option<Key>,
}

pub(super) struct Inventory<'a> {
    peers: &'a [Lookup],
    names: BTreeMap<Key, Vec<Destination>>,
    pending: Vec<Pending>,
    classified: BTreeSet<(usize, usize, usize)>,
    limited: bool,
}

impl<'a> Inventory<'a> {
    pub fn new(peers: &'a [Lookup], files: &[File]) -> Self {
        let mut names = BTreeMap::<Key, Vec<Destination>>::new();
        for file in files {
            for (&(a, n), d) in &file.declarations {
                let analysis = &file.doc.analyses()[a];
                let fact = &analysis.facts[n];
                if fact.kind != "function" {
                    continue;
                }
                let name = fact
                    .name
                    .get(fact.unqualified_name_start.unwrap_or(0)..)
                    .unwrap_or_default();
                if !name.is_empty() && name.len() <= NAME_BYTES {
                    names
                        .entry(key(Role::Function, &analysis.context.language, name))
                        .or_default()
                        .push(*d);
                }
            }
        }
        Self {
            peers,
            names,
            pending: vec![],
            classified: BTreeSet::new(),
            limited: false,
        }
    }

    fn record(&mut self, group: usize, entry: bool, point: Point, lookup: Option<Key>) {
        if self.pending.len() >= LIMIT {
            self.limited = true;
            return;
        }
        self.pending.push(Pending {
            group,
            entry,
            point,
            lookup,
        });
    }

    fn classify(&mut self, file: &File, text: &str, call: &Invocation<'_, '_>) {
        for span in [call.name_range(text), call.callee.byte_range()] {
            self.classified.insert((file.index, span.start, span.end));
        }
    }

    pub fn filename_entry(&mut self, file: &File, groups: &mut Groups) -> Result<bool> {
        let module_entry = file.whole
            && crate::policy::is_entry_module(
                file.doc.path().rsplit('/').next().unwrap_or_default(),
            );
        if module_entry {
            self.record(
                file.context(groups)?,
                true,
                Point::new(
                    "command",
                    "Execution module filename",
                    Site::File(file.index),
                ),
                None,
            );
        }
        Ok(module_entry)
    }

    pub fn scan(
        &mut self,
        file: &File,
        groups: &mut Groups,
        tree: &Tree,
        text: &str,
        language: &str,
        module_entry: bool,
    ) -> Result<()> {
        let root = tree.root_node();
        let mut locations = BTreeMap::new();
        let mut call_owners = BTreeMap::new();
        let mut top_level = None;
        for (a, analysis) in file.doc.analyses().iter().enumerate() {
            if let Some(calls) = &analysis.calls {
                for call in &calls.sites {
                    if let Some(owner) = call.owner {
                        let span = call.name_span.as_ref().unwrap_or(&call.span);
                        call_owners.insert(
                            (span.start, span.end),
                            file.declarations.get(&(a, owner)).copied(),
                        );
                    }
                }
            }
            for (n, fact) in analysis.facts.iter().enumerate() {
                // C# groups multiple global statements under one synthetic owner.
                if language == "csharp"
                    && fact.name_span.is_none()
                    && fact.name == crate::csharp::TOP_LEVEL_STATEMENTS
                {
                    top_level = Some(file.declarations.get(&(a, n)).copied());
                    continue;
                }
                // Some calls (notably long chains) exceed the captured spelling budget.
                // Use the same ownership rules for their enclosing syntax.
                let owns = match language {
                    "go" => crate::go::owns_calls(&fact.kind),
                    "javascript" | "typescript" | "tsx" => {
                        crate::ecmascript::owns_calls(&fact.kind)
                    }
                    _ => true,
                };
                if owns
                    && let Some(node) =
                        root.descendant_for_byte_range(fact.span.start, fact.span.end)
                    && node.byte_range() == fact.span
                {
                    locations.insert(
                        node.id(),
                        (
                            fact.kind == "function",
                            file.declarations.get(&(a, n)).copied(),
                        ),
                    );
                }
            }
        }
        let mut command = module_entry || !file.doc.analyses().iter().any(|a| a.has_entry_point);
        let mut addresses = network::Addresses::default();
        let mut visibility = declarations::RubyVisibility::default();
        let mut enclosing: Vec<(usize, Option<Destination>)> = Vec::new();
        let mut status = Ok(());
        syntax::visit(root, |node| {
            if status.is_err() || self.limited {
                return;
            }
            while enclosing
                .last()
                .is_some_and(|(end, _)| *end <= node.start_byte())
            {
                enclosing.pop();
            }
            if language == "ruby" {
                visibility.observe(node, text);
                if syntax::part(text, node) == "__FILE__" {
                    self.classified
                        .insert((file.index, node.start_byte(), node.end_byte()));
                }
            }
            if let Some(dest) = top_level
                && crate::csharp::is_top_level_statement(node)
            {
                enclosing.push((node.end_byte(), dest));
            }
            if let Some(&(function, dest)) = locations.get(&node.id()) {
                enclosing.push((node.end_byte(), dest));
                if function && let Some(dest) = dest {
                    self.declaration(file, language, text, node, dest, &visibility);
                }
            }
            addresses.observe(text, node);
            let is_command =
                !command && !node.has_error() && declarations::command(language, node, text);
            let call = Invocation::new(text, node);
            let rpc = registrations::rpc(text, node);
            if !is_command && call.is_none() && rpc.is_none() {
                return;
            }
            let action = call
                .as_ref()
                .and_then(|call| registrations::recognise(text, call, &addresses, self.peers));
            if !is_command && action.is_none() && rpc.is_none() {
                return;
            }
            let owner = call
                .as_ref()
                .and_then(|call| {
                    let span = call.name_range(text);
                    call_owners.get(&(span.start, span.end)).copied()
                })
                .or_else(|| enclosing.last().map(|(_, dest)| *dest));
            let group = match owner {
                Some(Some(d)) => d.group,
                Some(None) => return,
                None if file.whole => match file.context(groups) {
                    Ok(id) => id,
                    Err(err) => {
                        status = Err(err);
                        return;
                    }
                },
                None => return,
            };
            let member = owner.flatten().map(|d| d.member);
            if let Some((span, action)) = rpc {
                self.record_action(file, language, group, member, span, action);
                return;
            }
            if is_command {
                if language == "csharp" && node.kind() != "method_declaration" {
                    command = true;
                }
                self.record(
                    group,
                    true,
                    Point::new(
                        "command",
                        "Execution entry recognised by the language analyzer",
                        Site::Written(file.index, node.byte_range(), "Command".into()),
                    )
                    .owned(member),
                    None,
                );
            }
            if let (Some(action), Some(call)) = (action, call) {
                self.classify(file, text, &call);
                let methods = syntax::method_routes(text, &call);
                if methods.is_empty() {
                    self.record_action(
                        file,
                        language,
                        group,
                        member,
                        call.name_range(text),
                        action,
                    );
                } else {
                    for method in methods {
                        self.classify(file, text, &method.call);
                        let action = registrations::method(text, &method);
                        self.record_action(file, language, group, member, method.span, action);
                    }
                }
            }
        });
        status
    }

    fn record_action(
        &mut self,
        file: &File,
        language: &str,
        group: usize,
        member: Option<Member>,
        span: Range<usize>,
        action: registrations::Action<'_>,
    ) {
        let mut point = Point::new(
            action.kind,
            action.explanation,
            Site::Written(file.index, span, action.label),
        );
        point.owner = member;
        point.peers = action.peers;
        let mut lookup = None;
        match action.callback {
            Some(registrations::Callback::Name(name)) => {
                lookup = Some(key(Role::Function, language, name))
            }
            Some(registrations::Callback::Inline(span)) => point.choices.push((
                "inline",
                Site::Written(file.index, span, "Inline callback".into()),
            )),
            None => {}
        }
        self.record(group, action.entry, point, lookup);
    }

    // Keep the captured lookup keys and candidates. Only their group IDs
    // change, before we decide which calls and registrations cross groups.
    pub(super) fn regroup(
        &mut self,
        mut project: impl FnMut(usize, usize, Option<Member>) -> usize,
    ) {
        for pending in &mut self.pending {
            let (doc, member) = match pending.point.site {
                Site::Declaration(m) => (m.doc, Some(m)),
                Site::File(doc) | Site::Written(doc, ..) => (doc, pending.point.owner),
            };
            pending.group = project(pending.group, doc, member);
        }
        for target in self.names.values_mut().flatten() {
            target.group = project(target.group, target.member.doc, Some(target.member));
        }
    }

    pub fn finish(
        mut self,
        snapshot: &Snapshot,
        groups: &mut [Group],
        edges: &mut [Edge],
        coverage: &mut Coverage,
    ) {
        for edge in edges {
            if !matches!(edge.kind, "bound" | "candidate" | "unresolved_call") {
                continue;
            }
            for call in &mut edge.sites {
                call.classified =
                    self.classified
                        .contains(&(call.doc, call.span.start, call.span.end));
                if call.classified || edge.to == Some(edge.from) {
                    continue;
                }
                let mut point = Point::new(
                    "call",
                    edge.explanation,
                    Site::Written(
                        call.doc,
                        call.span.clone(),
                        call.terminal.clone().unwrap_or_else(|| "Call".into()),
                    ),
                );
                if let Some(m) = call.target {
                    point.choices.push((edge.kind, Site::Declaration(m)));
                }
                self.record(edge.from, false, point.owned(call.caller), None);
            }
        }
        self.link_targets();
        coverage.boundaries_limited += usize::from(self.limited);
        // Nested router chains are visited from the outermost (last) registration.
        self.pending
            .sort_by_key(|pending| match &pending.point.site {
                Site::Declaration(m) => (
                    m.doc,
                    snapshot.documents()[m.doc].analyses()[m.analysis].facts[m.ordinal]
                        .span
                        .start,
                ),
                Site::File(doc) => (*doc, 0),
                Site::Written(doc, span, _) => (*doc, span.start),
            });
        for Pending {
            group,
            entry,
            point,
            ..
        } in self.pending
        {
            let g = &mut groups[group];
            (if entry { &mut g.entries } else { &mut g.exits }).push(point);
        }
    }

    fn link_targets(&mut self) {
        let mut incoming = Vec::new();
        let remaining = LIMIT - self.pending.len();
        for pending in &mut self.pending {
            if let Some(key) = pending.lookup.take()
                && let Some(targets) = self.names.get(&key)
            {
                let point = &mut pending.point;
                let kind = match key.0 {
                    Role::Function => "candidate",
                    Role::Implementation => "implementation",
                    Role::Contract => "contract",
                };
                point.additional = targets.len().saturating_sub(ALTERNATIVES);
                for target in targets.iter().take(ALTERNATIVES) {
                    point.choices.push((kind, Site::Declaration(target.member)));
                    if key.0 != Role::Function || target.group == pending.group {
                        continue;
                    }
                    if incoming.len() >= remaining {
                        self.limited = true;
                        continue;
                    }
                    let mut possible = Point::new(
                        "registered_target",
                        "A registration in another component names a possible implementation here.",
                        Site::Declaration(target.member),
                    );
                    possible.choices.push(("registration", point.site.clone()));
                    incoming.push(Pending {
                        group: target.group,
                        entry: true,
                        point: possible,
                        lookup: None,
                    });
                }
            }
        }
        self.pending.extend(incoming);
    }
}
