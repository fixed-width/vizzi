//! Reader groupings project already resolved sites. They never participate
//! in name lookup, binding, framework detection or import resolution.
use super::{
    BTreeMap, Group, Item, Map, Member, Result, Root, Snapshot, SnapshotId,
    boundaries::Inventory,
    build::{GROUPS, LIMIT, Links},
    file_item, source_language, target,
};
use crate::model::{EntityId, FileId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const MAX_MEMBERS: usize = 256;
const MAX_GROUPS: usize = 64;
const BAD_MEMBER: &str = "Choose distinct, current files or declarations in this implementation.";

#[derive(Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Responsibility {
    name: String,
    #[serde(default)]
    shared: bool,
    members: Vec<Root>,
}

#[derive(Serialize)]
pub(super) struct Review {
    snapshot: SnapshotId,
    items: Vec<Option<Item>>,
}

// Only index selected declarations. A declaration root does not authorise
// assigning other parts of its enclosing file.
struct Selection<'a> {
    files: BTreeMap<&'a FileId, usize>,
    declarations: BTreeMap<EntityId, Member>,
}
impl<'a> Selection<'a> {
    fn new(snapshot: &'a Snapshot, map: &Map) -> Self {
        let mut files = BTreeMap::new();
        let mut declarations = BTreeMap::new();
        for group in &map.groups {
            for &i in &group.files {
                let doc = &snapshot.documents()[i];
                if super::super::membership(&map.roots, doc).is_some_and(|(whole, _)| whole) {
                    files.insert(doc.id(), i);
                }
            }
            for &m in &group.declarations {
                let doc = &snapshot.documents()[m.doc];
                let a = &doc.analyses()[m.analysis];
                declarations.insert(doc.entity_id(a, &a.facts[m.ordinal]), m);
            }
        }
        Self {
            files,
            declarations,
        }
    }
    fn resolve(
        &self,
        snapshot: &Snapshot,
        root: &Root,
        strict: bool,
    ) -> Option<(usize, Option<Member>)> {
        let Root::File {
            file,
            version,
            entity,
        } = root
        else {
            return None;
        };
        let (i, m) = if let Some(id) = entity {
            let m = *self.declarations.get(id)?;
            (m.doc, Some(m))
        } else {
            (*self.files.get(file)?, None)
        };
        let doc = &snapshot.documents()[i];
        (doc.id() == file && (!strict || version == doc.version())).then_some((i, m))
    }
}

pub(super) fn review(snapshot: &Snapshot, map: &Map, members: &[Root]) -> Result<Review> {
    if members.len() > MAX_MEMBERS {
        return Err(BAD_MEMBER);
    }
    let selection = Selection::new(snapshot, map);
    let items = members
        .iter()
        .map(|r| {
            let (index, member) = selection.resolve(snapshot, r, false)?;
            let doc = &snapshot.documents()[index];
            Some(match member {
                Some(m) => m.item(snapshot),
                None => file_item(doc, source_language(doc)?, target(doc)),
            })
        })
        .collect();
    Ok(Review {
        snapshot: snapshot.id().clone(),
        items,
    })
}

#[derive(Default)]
struct Assignments {
    files: BTreeMap<usize, usize>,
    declarations: BTreeMap<Member, usize>,
}

impl Assignments {
    fn read(snapshot: &Snapshot, map: &Map, groups: &[Responsibility]) -> Result<Self> {
        if map.by_declaration
            || groups.len() > MAX_GROUPS
            || groups.iter().map(|g| g.members.len()).sum::<usize>() > MAX_MEMBERS
        {
            return Err("Choose up to 64 responsibilities and 256 members in the structural map.");
        }
        let selection = Selection::new(snapshot, map);
        let mut names = BTreeSet::new();
        let mut out = Self::default();
        for (i, g) in groups.iter().enumerate() {
            if g.members.is_empty()
                || g.name.trim().is_empty()
                || g.name.len() > 128
                || g.name.chars().any(char::is_control)
                || !names.insert(g.name.trim())
            {
                return Err(
                    "Use a distinct name of up to 128 bytes and select at least one member.",
                );
            }
            for member in &g.members {
                let (doc, m) = selection
                    .resolve(snapshot, member, true)
                    .ok_or(BAD_MEMBER)?;
                let assigned = match m {
                    Some(m) => out.declarations.insert(m, i),
                    None => out.files.insert(doc, i),
                };
                if assigned.is_some() {
                    return Err(BAD_MEMBER);
                }
            }
        }
        Ok(out)
    }

    fn group(&self, fallback: usize, doc: usize, member: Option<Member>) -> usize {
        member
            .and_then(|m| self.declarations.get(&m))
            .or_else(|| self.files.get(&doc))
            .copied()
            .unwrap_or(fallback)
    }
}

impl Responsibility {
    fn group(&self) -> Group {
        let (basis, explanation) = if self.shared {
            ("shared", "Shared · Reader group")
        } else {
            ("responsibility", "Responsibility · Reader group")
        };
        Group {
            label: self.name.trim().to_owned(),
            basis,
            explanation,
            root: format!("{} selected", self.members.len()),
            files: vec![],
            declarations: vec![],
            types: vec![],
            entries: vec![],
            exits: vec![],
        }
    }
}

pub(super) fn apply(
    snapshot: &Snapshot,
    map: &mut Map,
    groups: &[Responsibility],
    mut inventory: Inventory<'_>,
) -> Result<()> {
    let assignments = Assignments::read(snapshot, map, groups)?;
    let offset = groups.len();
    let mut result: Vec<_> = groups.iter().map(Responsibility::group).collect();
    result.append(&mut map.groups);
    let mut files = vec![BTreeSet::new(); result.len()];
    let mut links = Links::default();
    for (&doc, &id) in &assignments.files {
        files[id].insert(doc);
    }
    for i in offset..result.len() {
        let declarations = std::mem::take(&mut result[i].declarations);
        let represented: BTreeSet<_> = declarations.iter().map(|m| m.doc).collect();
        for &doc in &result[i].files {
            if !represented.contains(&doc) && !assignments.files.contains_key(&doc) {
                files[i].insert(doc);
            }
        }
        for m in declarations {
            let id = assignments.group(i, m.doc, Some(m));
            files[id].insert(m.doc);
            result[id].declarations.push(m);
        }
        for m in std::mem::take(&mut result[i].types) {
            let id = assignments.group(i, m.doc, Some(m));
            result[id].types.push(m);
        }
    }
    inventory.regroup(|original, doc, member| {
        let id = assignments.group(offset + original, doc, member);
        files[id].insert(doc);
        id
    });

    // Package imports have no single file destination. Keep their structural
    // anchor unless the entire package has the same explicit file assignment.
    let mut packages = BTreeMap::new();
    for edge in std::mem::take(&mut map.edges) {
        for site in edge.sites {
            let from = assignments.group(offset + edge.from, site.doc, site.caller);
            files[from].insert(site.doc);
            let to = edge.to.map(|index| {
                let fallback = offset + index;
                if let Some(doc) = site.target_file.or_else(|| site.target.map(|m| m.doc)) {
                    let id = assignments.group(fallback, doc, site.target);
                    files[id].insert(doc);
                    return id;
                }
                *packages.entry(index).or_insert_with(|| {
                    let docs = &result[fallback].files;
                    let first = assignments.files.get(&docs[0]);
                    if let Some(&id) = first
                        && docs.iter().all(|d| assignments.files.get(d) == first)
                    {
                        return id;
                    }
                    files[fallback].extend(docs);
                    fallback
                })
            });
            links.add(from, to, edge.kind, edge.explanation, site)?;
        }
    }
    inventory.finish(snapshot, &mut result, &mut links.edges, &mut map.coverage);
    map.file_owners.retain(|doc, owner| {
        *owner += offset;
        files[*owner].contains(doc)
    });
    map.file_owners.extend(assignments.files);
    let mut indices = vec![0; result.len()];
    for (i, (mut group, docs)) in result.into_iter().zip(files).enumerate() {
        if docs.is_empty() {
            continue;
        }
        indices[i] = map.groups.len();
        group.files = docs.into_iter().collect();
        map.groups.push(group);
    }
    if map.groups.len() > GROUPS {
        return Err(LIMIT);
    }
    for owner in map.file_owners.values_mut() {
        *owner = indices[*owner];
    }
    map.edges = links.edges;
    for edge in &mut map.edges {
        edge.from = indices[edge.from];
        edge.to = edge.to.map(|i| indices[i]);
    }
    map.responsibilities = groups.to_owned();
    Ok(())
}
