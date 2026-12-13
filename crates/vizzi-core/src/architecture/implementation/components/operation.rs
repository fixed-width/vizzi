//! Trace individual calls. Component membership is display metadata, never a traversal edge.
use super::{
    Item, Map, Member, Occurrence, Result, Snapshot, SnapshotId,
    boundaries::{Point, Site},
};
use crate::model::{DocumentVersion, EntityId, FileId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

const MAX_STEPS: usize = 128;

#[derive(Deserialize, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Direction {
    Incoming,
    Outgoing,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    start: Anchor,
    direction: Direction,
    limit: Option<usize>,
    candidates: Option<bool>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Anchor {
    Entries {
        group: usize,
        index: usize,
        choice: Option<usize>,
    },
    Exits {
        group: usize,
        index: usize,
    },
    Declaration {
        file: FileId,
        version: DocumentVersion,
        entity: EntityId,
    },
    Server(Position),
    Client(Position),
}

/// A particular occurrence from an HTTP or RPC match.
#[derive(Deserialize)]
struct Position {
    file: FileId,
    version: DocumentVersion,
    line: usize,
    column: usize,
}

#[derive(Serialize)]
pub(super) struct Trace {
    snapshot: SnapshotId,
    by_declaration: bool,
    direction: Direction,
    steps: Vec<Step>,
    limited: bool,
    incomplete: bool,
}

#[derive(Serialize)]
struct Step {
    parent: Option<usize>,
    kind: &'static str,
    from: usize,
    to: Option<usize>,
    source: Item,
    target: Option<Item>,
    alternatives: Vec<Item>,
    additional: usize,
    peers: Vec<usize>,
    cycle: bool,
    joined: bool,
    gap: bool,
}

impl Step {
    fn new(kind: &'static str, from: usize, source: Item) -> Self {
        Self {
            parent: None,
            kind,
            from,
            to: None,
            source,
            target: None,
            alternatives: Vec::new(),
            additional: 0,
            peers: vec![],
            cycle: false,
            joined: false,
            gap: false,
        }
    }
}

#[derive(Clone, Copy)]
enum Link<'a> {
    Call(&'a Occurrence, &'static str),
    Boundary(&'a Point),
}

#[derive(Clone, Copy)]
struct ArcSite<'a> {
    from: usize,
    to: Option<usize>,
    link: Link<'a>,
}

impl ArcSite<'_> {
    fn step(self, snapshot: &Snapshot) -> Step {
        let mut step = match self.link {
            Link::Boundary(point) => {
                let mut step = Step::new(point.kind, self.from, point.site.item(snapshot));
                step.peers = point.peers.clone();
                step
            }
            Link::Call(call, kind) => {
                let site = Site::Written(
                    call.doc,
                    call.span.clone(),
                    call.terminal.clone().unwrap_or_else(|| "Call".into()),
                );
                let mut step = Step::new(kind, self.from, site.item(snapshot));
                step.alternatives = call.alternatives.iter().map(|m| m.item(snapshot)).collect();
                step.additional = call.additional;
                step
            }
        };
        step.to = self.to;
        step
    }

    fn next(self, dir: Direction) -> Option<Member> {
        match self.link {
            Link::Call(call, _) => {
                if dir == Direction::Outgoing {
                    call.target
                } else {
                    call.caller
                }
            }
            Link::Boundary(_) => None,
        }
    }

    fn coordinate(self) -> Option<(usize, usize)> {
        match self.link {
            Link::Call(site, _) => Some((site.doc, site.span.start)),
            Link::Boundary(point) => match &point.site {
                Site::Written(doc, span, _) => Some((*doc, span.start)),
                _ => None,
            },
        }
    }
}

struct Walk<'a> {
    snapshot: &'a Snapshot,
    map: &'a Map,
    trace: Trace,
    groups: BTreeMap<Member, usize>,
    links: BTreeMap<Member, Vec<ArcSite<'a>>>,
    all: Vec<ArcSite<'a>>,
    inline: BTreeMap<(usize, usize), (usize, &'a Point)>,
    reached: BTreeMap<Member, usize>,
    queue: VecDeque<(Member, usize)>,
    candidates: bool,
    limit: usize,
}

impl<'a> Walk<'a> {
    fn new(snapshot: &'a Snapshot, map: &'a Map, request: &Request) -> Self {
        let dir = request.direction;
        let mut links = BTreeMap::<Member, Vec<_>>::new();
        let mut all = Vec::new();
        let mut groups = BTreeMap::new();
        let mut bodies = Vec::new();
        for (id, group) in map.groups.iter().enumerate() {
            groups.extend(group.declarations.iter().map(|&m| (m, id)));
            for point in &group.entries {
                for (role, site) in &point.choices {
                    if *role == "inline"
                        && let Site::Written(doc, range, _) = site
                    {
                        bodies.push(((*doc, range.start), range.end, id, point));
                    }
                }
                if point.kind == "command" && point.owner.is_none() {
                    match &point.site {
                        Site::File(doc) => bodies.push(((*doc, 0), usize::MAX, id, point)),
                        Site::Written(doc, span, _) => {
                            bodies.push(((*doc, span.start), span.end, id, point))
                        }
                        _ => {}
                    }
                }
            }
        }
        for edge in &map.edges {
            if !matches!(edge.kind, "bound" | "candidate" | "unresolved_call") {
                continue;
            }
            // A spelling-based boundary can coexist with a source-local binding.
            for call in edge
                .sites
                .iter()
                .filter(|site| !site.classified || edge.kind == "bound")
            {
                let arc = ArcSite {
                    from: edge.from,
                    to: edge.to,
                    link: Link::Call(call, edge.kind),
                };
                let key = if dir == Direction::Outgoing {
                    call.caller
                } else {
                    call.target
                };
                if let Some(m) = key {
                    links.entry(m).or_default().push(arc);
                }
                all.push(arc);
            }
        }
        for (id, group) in map.groups.iter().enumerate() {
            for point in group.exits.iter().filter(|p| p.kind != "call") {
                let arc = ArcSite {
                    from: id,
                    to: None,
                    link: Link::Boundary(point),
                };
                if dir == Direction::Outgoing
                    && let Some(m) = point.owner
                {
                    links.entry(m).or_default().push(arc);
                }
                all.push(arc);
            }
            if dir == Direction::Incoming {
                for point in &group.entries {
                    if point.kind == "registered_target" {
                        continue;
                    }
                    for (role, site) in &point.choices {
                        if (*role == "implementation"
                            || (*role == "candidate" && request.candidates.unwrap_or(true)))
                            && let Site::Declaration(m) = site
                        {
                            links.entry(*m).or_default().push(ArcSite {
                                from: id,
                                to: groups.get(m).copied(),
                                link: Link::Boundary(point),
                            });
                        }
                    }
                }
            }
        }
        // Callback facts can share the installer's lexical call owner. Route calls
        // inside each inline body to that registration, never to a sibling body.
        bodies.sort_by_key(|b| b.0);
        let mut bodies = bodies.into_iter().peekable();
        let mut inline = BTreeMap::new();
        let mut scopes = Vec::new();
        all.sort_by_key(|arc| arc.coordinate());
        for arc in &all {
            let Some(position) = arc.coordinate() else {
                continue;
            };
            while bodies.peek().is_some_and(|b| b.0 <= position) {
                scopes.push(bodies.next().unwrap());
            }
            while scopes
                .last()
                .is_some_and(|b| b.0.0 != position.0 || b.1 <= position.1)
            {
                scopes.pop();
            }
            let owner = match arc.link {
                Link::Call(c, _) => c.caller,
                Link::Boundary(p) => p.owner,
            };
            if let Some((_, _, id, point)) = scopes.last()
                && point.owner == owner
            {
                inline.insert(position, (*id, *point));
            }
        }
        for sites in links.values_mut() {
            if dir == Direction::Outgoing {
                sites.retain(|arc| {
                    !arc.coordinate()
                        .is_some_and(|pos| inline.contains_key(&pos))
                });
            }
            // A long run of unresolved library calls should not crowd the
            // selected implementation's own calls out of a bounded trace.
            sites.sort_by_key(|arc| {
                (
                    matches!(arc.link, Link::Call(_, "unresolved_call")),
                    arc.coordinate(),
                )
            });
        }
        let c = &map.coverage;
        Self {
            snapshot,
            map,
            groups,
            links,
            all,
            inline,
            reached: BTreeMap::new(),
            queue: VecDeque::new(),
            limit: request.limit.unwrap_or(MAX_STEPS).clamp(1, MAX_STEPS),
            candidates: request.candidates.unwrap_or(true),
            trace: Trace {
                snapshot: snapshot.id().clone(),
                by_declaration: map.by_declaration,
                direction: dir,
                steps: vec![],
                limited: false,
                incomplete: c.calls_limited + c.boundaries_limited + c.unavailable + c.partial > 0,
            },
        }
    }

    fn add(&mut self, mut step: Step, parent: Option<usize>, next: Option<Member>) {
        let index = self.trace.steps.len();
        if index >= self.limit {
            self.trace.limited = true;
            return;
        }
        step.parent = parent;
        if let Some(member) = next {
            step.target = Some(member.item(self.snapshot));
            if let Some(&prior) = self.reached.get(&member) {
                let mut path = parent;
                while let Some(i) = path {
                    if i == prior {
                        step.cycle = true;
                        break;
                    }
                    path = self.trace.steps[i].parent;
                }
                step.joined = !step.cycle;
            } else {
                self.reached.insert(member, index);
                self.queue.push_back((member, index));
            }
        }
        self.trace.steps.push(step);
    }

    fn visit(&mut self, arc: ArcSite<'a>, parent: Option<usize>) {
        let mut step = arc.step(self.snapshot);
        if !self.candidates && step.kind == "candidate" {
            step.kind = "hidden_candidate";
            step.gap = true;
            step.to = None;
            self.add(step, parent, None);
            return;
        }
        if self.trace.direction == Direction::Incoming
            && let Some(&(group, point)) = arc.coordinate().and_then(|pos| self.inline.get(&pos))
        {
            self.add(step, parent, None);
            if !self.trace.limited {
                self.add(
                    Step::new(point.kind, group, point.site.item(self.snapshot)),
                    Some(self.trace.steps.len() - 1),
                    None,
                );
            }
            return;
        }
        let next = arc.next(self.trace.direction);
        if next.is_none() && matches!(arc.link, Link::Call(..)) {
            step.gap = true;
        }
        self.add(step, parent, next);
    }

    fn start_member(&mut self, m: Member) {
        self.add(
            Step::new("declaration", self.groups[&m], m.item(self.snapshot)),
            None,
            Some(m),
        );
    }

    fn start_entry(&mut self, group: usize, point: &Point, choice: Option<usize>) -> Result<()> {
        let mut step = Step::new(point.kind, group, point.site.item(self.snapshot));
        let mut next = None;
        let mut region = None;
        match (&point.site, point.kind) {
            (Site::Declaration(m), _) => next = Some(*m),
            (Site::File(doc), _) => region = Some((*doc, 0..usize::MAX)),
            (Site::Written(doc, span, _), "command") => {
                next = point.owner;
                if next.is_none() {
                    region = Some((*doc, span.clone()));
                }
            }
            (_, "hook_implementation") => next = point.owner,
            _ => {
                let selected = match choice {
                    Some(i) => Some(point.choices.get(i).ok_or("Unknown operation target")?),
                    None if point.choices.len() == 1 => point.choices.first(),
                    None => None,
                };
                if let Some((kind, site)) = selected {
                    match (*kind, site) {
                        ("candidate", _) if !self.candidates => step.gap = true,
                        (_, Site::Declaration(m)) => next = Some(*m),
                        ("inline", Site::Written(doc, span, _)) => {
                            region = Some((*doc, span.clone()))
                        }
                        _ => step.gap = true,
                    }
                } else {
                    step.alternatives = point
                        .choices
                        .iter()
                        .map(|(_, site)| site.item(self.snapshot))
                        .collect();
                    step.additional = point.additional;
                    step.gap = true;
                }
            }
        }
        step.to = next.map(|m| self.groups[&m]);
        if self.trace.direction == Direction::Incoming
            && let Some(links) = next.and_then(|member| self.links.get_mut(&member))
        {
            links.retain(|arc| !matches!(arc.link, Link::Boundary(p) if std::ptr::eq(p, point)));
        }
        if region.is_some() && self.trace.direction == Direction::Incoming {
            step.gap = true;
        }
        self.add(step, None, next);
        if let Some((doc, range)) = region
            && self.trace.direction == Direction::Outgoing
        {
            for i in 0..self.all.len() {
                let arc = self.all[i];
                let owner = match arc.link {
                    Link::Call(c, _) => c.caller,
                    Link::Boundary(p) => p.owner,
                };
                if owner == point.owner
                    && arc.coordinate().is_some_and(|(file, pos)| {
                        file == doc
                            && range.contains(&pos)
                            && self
                                .inline
                                .get(&(file, pos))
                                .is_some_and(|(_, p)| std::ptr::eq(*p, point))
                    })
                {
                    self.visit(arc, Some(0));
                    if self.trace.limited {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    fn start_exit(&mut self, group: usize, point: &Point) {
        let mut step = Step::new(point.kind, group, point.site.item(self.snapshot));
        step.peers = point.peers.clone();
        if let Site::Written(doc, span, _) = &point.site
            && let Some(&arc) = self.all.iter().find(
                |arc| matches!(arc.link, Link::Call(c, _) if c.doc == *doc && c.span == *span),
            )
        {
            if point.kind == "call" {
                self.visit(arc, None);
                return;
            }
            if self.trace.direction == Direction::Outgoing {
                self.add(step, None, None);
                self.visit(arc, Some(0));
                return;
            }
        }
        if self.trace.direction == Direction::Incoming
            && let Site::Written(doc, span, _) = &point.site
            && let Some(&(g, p)) = self.inline.get(&(*doc, span.start))
        {
            self.add(step, None, None);
            self.add(
                Step::new(p.kind, g, p.site.item(self.snapshot)),
                Some(0),
                None,
            );
            return;
        }
        let next = point
            .owner
            .filter(|_| self.trace.direction == Direction::Incoming);
        step.gap =
            next.is_none() && (self.trace.direction == Direction::Incoming || point.kind == "call");
        step.to = next.map(|m| self.groups[&m]);
        self.add(step, None, next);
    }
}

pub(super) fn follow(snapshot: &Snapshot, map: &Map, request: &Request) -> Result<Trace> {
    let mut walk = Walk::new(snapshot, map, request);
    let group = |id| map.groups.get(id).ok_or("Unknown component");
    match &request.start {
        Anchor::Entries {
            group: id,
            index,
            choice,
        } => walk.start_entry(
            *id,
            group(*id)?.entries.get(*index).ok_or("Unknown entry")?,
            *choice,
        )?,
        Anchor::Exits { group: id, index } => {
            walk.start_exit(*id, group(*id)?.exits.get(*index).ok_or("Unknown exit")?)
        }
        Anchor::Declaration {
            file,
            version,
            entity,
        } => {
            let member = walk
                .groups
                .keys()
                .find(|m| {
                    let doc = &snapshot.documents()[m.doc];
                    doc.id() == file
                        && doc.version() == version
                        && doc.entity_id(
                            &doc.analyses()[m.analysis],
                            &doc.analyses()[m.analysis].facts[m.ordinal],
                        ) == *entity
                })
                .copied()
                .ok_or("Choose a declaration in the current selection")?;
            walk.start_member(member);
        }
        Anchor::Client(pos) | Anchor::Server(pos) => {
            walk.start_position(pos, matches!(request.start, Anchor::Server(_)))?
        }
    }
    while let Some((m, parent)) = walk.queue.pop_front() {
        if let Some(links) = walk.links.remove(&m) {
            for link in links {
                walk.visit(link, Some(parent));
                if walk.trace.limited {
                    return Ok(walk.trace);
                }
            }
        }
    }
    Ok(walk.trace)
}

impl Walk<'_> {
    fn start_position(&mut self, pos: &Position, server: bool) -> Result<()> {
        let doc = self
            .snapshot
            .file(pos.file.as_str())
            .filter(|d| d.version() == &pos.version)
            .ok_or("Operation file is outside this capture")?;
        let range = doc
            .captured()
            .line_range(pos.line)
            .filter(|r| pos.column < r.len())
            .ok_or("Invalid operation location")?;
        let byte = range.start + pos.column;
        let matches = |site: &Site| matches!(site,Site::Written(i,span,_) if self.snapshot.documents()[*i].id()==doc.id()&&span.contains(&byte));
        if server {
            let mut hits = self.map.groups.iter().enumerate().flat_map(|(g, group)| {
                group
                    .entries
                    .iter()
                    .filter(|p| {
                        matches!(p.kind, "handler" | "subscriber" | "callback") && matches(&p.site)
                    })
                    .map(move |p| (g, p))
            });
            if let Some((g, p)) = hits.next()
                && hits.next().is_none()
            {
                return self.start_entry(g, p, None);
            }
            if let Some(m) = self
                .groups
                .keys()
                .find(|m| {
                    let fact = &doc.analyses();
                    self.snapshot.documents()[m.doc].id() == doc.id()
                        && fact[m.analysis].facts[m.ordinal].kind == "function"
                        && fact[m.analysis].facts[m.ordinal].span.start == byte
                })
                .copied()
            {
                self.start_member(m);
                return Ok(());
            }
        } else {
            for (g, group) in self.map.groups.iter().enumerate() {
                if let Some(p) = group.exits.iter().find(|p| matches(&p.site)) {
                    self.start_exit(g, p);
                    return Ok(());
                }
            }
            if let Some(arc) = self
                .all
                .iter()
                .find(|a| {
                    a.coordinate().is_some_and(|(d, b)| {
                        self.snapshot.documents()[d].id() == doc.id() && b == byte
                    })
                })
                .copied()
            {
                self.visit(arc, None);
                return Ok(());
            }
        }
        Err("No matching operation in the selected implementation")
    }
}

#[derive(Deserialize)]
pub(super) struct Location {
    file: FileId,
    version: DocumentVersion,
    entity: Option<EntityId>,
    line: Option<usize>,
    column: Option<usize>,
}

#[derive(Serialize)]
pub(super) struct Locations {
    snapshot: SnapshotId,
    items: Vec<Association>,
}
#[derive(Serialize)]
struct Association {
    group: usize,
    label: String,
    root: String,
    source: Item,
}

pub(super) fn locate(snapshot: &Snapshot, map: &Map, location: &Location) -> Result<Locations> {
    let (doc_index, doc) = snapshot
        .documents()
        .iter()
        .enumerate()
        .find(|(_, doc)| doc.id() == &location.file && doc.version() == &location.version)
        .ok_or("Location is outside the capture")?;
    let line = location
        .line
        .map(|n| doc.captured().line_range(n).ok_or("Invalid source line"))
        .transpose()?;
    let byte = location
        .column
        .map(|column| {
            line.as_ref()
                .filter(|r| column < r.len())
                .map(|r| r.start + column)
                .ok_or("Invalid source column")
        })
        .transpose()?;
    let mut items = vec![];
    for (index, group) in map
        .groups
        .iter()
        .enumerate()
        .filter(|(_, group)| group.files.contains(&doc_index))
    {
        let member = group
            .declarations
            .iter()
            .filter(|m| m.doc == doc_index)
            .filter_map(|m| {
                if location.entity.is_none() && line.is_none() {
                    return None;
                }
                let analysis = &doc.analyses()[m.analysis];
                let fact = &analysis.facts[m.ordinal];
                let span = fact.declaration_span.as_ref().unwrap_or(&fact.span);
                if location
                    .entity
                    .as_ref()
                    .is_some_and(|entity| doc.entity_id(analysis, fact) != *entity)
                    || byte.is_some_and(|pos| !span.contains(&pos))
                    || line
                        .as_ref()
                        .is_some_and(|r| span.start > r.end || span.end <= r.start)
                {
                    return None;
                }
                Some((span.len(), *m))
            })
            .min()
            .map(|(_, m)| m);
        let source = if let Some(m) = member {
            m.item(snapshot)
        } else if location.entity.is_none() && line.is_none() {
            super::file_item(
                doc,
                super::source_language(doc).expect("selected file"),
                super::target(doc),
            )
        } else {
            continue;
        };
        items.push(Association {
            group: index,
            label: group.label.clone(),
            root: group.root.clone(),
            source,
        });
    }
    if items.is_empty()
        && location.entity.is_none()
        && let Some(&index) = map.file_owners.get(&doc_index)
    {
        let group = &map.groups[index];
        items.push(Association {
            group: index,
            label: group.label.clone(),
            root: group.root.clone(),
            source: super::file_item(
                doc,
                super::source_language(doc).expect("selected file"),
                super::target(doc),
            ),
        });
    }
    Ok(Locations {
        snapshot: snapshot.id().clone(),
        items,
    })
}
