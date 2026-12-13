//! Searches are limited to one captured provider scope and its explicit role associations.
use super::{Error, Graph, Link, Query, Site, paging, project, providers};
use crate::{
    model::{DocumentVersion, FileId, Snapshot},
    service_map::operations,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Detail {
    Messages,
    Callers {
        target: String,
        site: Option<Anchor>,
    },
    Code {
        from: String,
        to: String,
        setting: String,
        from_root: String,
        to_root: String,
        site: Option<Anchor>,
    },
}

#[derive(Deserialize)]
struct Anchor {
    file: FileId,
    version: DocumentVersion,
    line: usize,
    column: Option<usize>,
}
impl Anchor {
    fn matches(&self, site: &Site) -> bool {
        site.file == self.file && site.version == self.version && site.line == self.line
    }
    fn selects(&self, candidate: &operations::Candidate) -> bool {
        let at = |site: &operations::Endpoint| {
            self.matches(site) && self.column.is_none_or(|c| c == site.column)
        };
        at(&candidate.server) || candidate.contract.as_ref().is_some_and(at)
    }
}

/// The capture is pinned separately by the transport.
#[derive(Deserialize)]
pub struct Request {
    provider: String,
    scope: String,
    overlay: Option<String>,
    #[serde(default)]
    bindings: String,
    #[serde(default)]
    roots: BTreeMap<String, String>,
    detail: Detail,
}

/// One workspace's relationship queries.
#[derive(Default)]
pub struct Catalog(Mutex<VecDeque<(blake3::Hash, Arc<operations::Results>)>>);

fn folder(path: &str) -> bool {
    path == "."
        || (path.len() <= 4096
            && !path.contains('\\')
            && path.split('/').all(|s| !matches!(s, "" | "." | "..")))
}

impl Catalog {
    /// Reproject the caller's configuration before interpreting any endpoint.
    pub fn read(&self, snapshot: &Snapshot, request: &Request) -> Result<Value, Error> {
        if request.bindings.len() > super::compose::MAX_VARIABLE_BYTES {
            return Err(Error::Invalid("Variables file exceeds 256 KiB."));
        }
        let query = Query {
            provider: Some(&request.provider),
            scope: Some(&request.scope),
            overlay: request.overlay.as_deref(),
            bindings: &request.bindings,
        };
        let view = project(snapshot, providers(), query, paging::INDEX)?;
        let info = view
            .providers
            .iter()
            .find(|i| i.id == view.provider)
            .expect("selected provider");
        let mut inputs = blake3::Hasher::new();
        for doc in view
            .selected
            .iter()
            .chain(view.overlay.iter())
            .flat_map(|s| &s.documents)
        {
            inputs.update(doc.id().as_str().as_bytes());
            inputs.update(doc.version().as_str().as_bytes());
        }
        let graph = view
            .map
            .ok_or(Error::Data(view.error.unwrap_or("No selected system")))?;
        for (file, version) in &graph.inputs {
            inputs.update(file.as_str().as_bytes());
            inputs.update(version.as_str().as_bytes());
        }
        let mut roots = BTreeMap::new();
        for (id, node) in &graph.nodes {
            if let Some(root) = request.roots.get(id).or(node.root.as_ref()) {
                if !folder(root) {
                    return Err(Error::Invalid("Use a workspace-relative source folder"));
                }
                roots.insert(id.clone(), root.clone());
            }
        }
        let scope = Search {
            snapshot,
            graph: &graph,
            info,
            roots: &roots,
            inputs: request.bindings.is_empty().then_some(inputs),
            catalog: self,
        };
        let mut data = match &request.detail {
            Detail::Messages => operations::messages::discover(snapshot, &graph, &roots)?,
            Detail::Callers { target, site } => {
                if !graph.nodes.contains_key(target) {
                    return Err(Error::Missing("Unknown destination"));
                }
                if let Some(anchor) = site
                    && !snapshot.file(anchor.file.as_str()).is_some_and(|doc| {
                        doc.version() == &anchor.version
                            && doc.captured().line_range(anchor.line).is_some()
                    })
                {
                    return Err(Error::Invalid(
                        "The selected source belongs to another capture",
                    ));
                }
                scope.callers(target, site.as_ref())?
            }
            Detail::Code {
                from,
                to,
                setting,
                from_root,
                to_root,
                site,
            } => {
                if !folder(from_root) || !folder(to_root) {
                    return Err(Error::Invalid("Invalid source folder"));
                }
                let mut links = graph.links.iter().filter(|l| {
                    l.from == *from
                        && l.to == *to
                        && site.as_ref().is_none_or(|s| s.matches(&l.source))
                        && l.lookup.as_ref().is_some_and(|a| a.setting == *setting)
                });
                let link = links.next().ok_or(Error::Missing("Unknown address"))?;
                if links.any(|other| other.routing != link.routing || other.lookup != link.lookup) {
                    return Err(Error::Invalid("Ambiguous address in this configuration"));
                }
                serde_json::to_value(operations::configured(
                    snapshot,
                    from_root,
                    to_root,
                    link,
                    &scope.backends(to, to_root),
                )?)
                .expect("operation reply")
            }
        };
        data["snapshot"] = serde_json::json!(snapshot.id());
        data["provider"] = serde_json::json!(view.provider);
        data["scope"] = serde_json::json!(request.scope);
        data["overlay"] = serde_json::json!(request.overlay);
        data["omissions"] = serde_json::json!(graph.omissions);
        Ok(data)
    }
}

struct Search<'a> {
    snapshot: &'a Snapshot,
    graph: &'a Graph,
    info: &'a super::Info,
    roots: &'a BTreeMap<String, String>,
    inputs: Option<blake3::Hasher>,
    catalog: &'a Catalog,
}

fn partial(c: &operations::Coverage) -> bool {
    c.skipped > 0 || c.partial > 0 || c.scanned == 0
}

impl Search<'_> {
    fn backends(&self, role: &str, folder: &str) -> Vec<operations::Backend> {
        let mut implementations = BTreeMap::<_, Vec<_>>::new();
        for link in &self.graph.links {
            if self
                .info
                .relations
                .iter()
                .any(|r| r.implementation && r.id == link.kind)
            {
                implementations
                    .entry(link.from.as_str())
                    .or_default()
                    .push(link.to.as_str());
            }
        }
        // A Service can have multiple implementations. A rewrite in one
        // implementation must never borrow another one's settings.
        let workload = implementations.get(role).and_then(|peers| {
            if let [only] = peers.as_slice() {
                return Some(*only);
            }
            let mut matching = peers
                .iter()
                .copied()
                .filter(|id| self.roots.get(*id).is_some_and(|root| root == folder));
            let first = matching.next()?;
            matching.next().is_none().then_some(first)
        });
        let mut found = BTreeMap::new();
        for link in &self.graph.links {
            if link.from != role && Some(link.from.as_str()) != workload {
                continue;
            }
            let Some(lookup) = &link.lookup else {
                continue;
            };
            let target = link.to.as_str();
            for id in std::iter::once(target)
                .chain(implementations.get(target).into_iter().flatten().copied())
            {
                if let Some(root) = self.roots.get(id) {
                    found
                        .entry((id, &lookup.host, link.routing.port))
                        .or_insert_with(|| operations::Backend {
                            role: id.into(),
                            host: lookup.host.clone(),
                            port: link.routing.port,
                            folder: root.clone(),
                            site: link.source.clone(),
                        });
                    if found.len() > 32 {
                        return found.into_values().collect();
                    }
                }
            }
        }
        found.into_values().collect()
    }

    fn key(
        &self,
        from: &str,
        to: &str,
        destination: &str,
        link: &Link,
        backends: &[operations::Backend],
    ) -> Option<blake3::Hash> {
        let mut hash = self.inputs.clone()?;
        let lookup = link.lookup.as_ref()?;
        for s in [
            self.info.id,
            from,
            to,
            destination,
            &link.from,
            &link.to,
            &lookup.host,
            &lookup.setting,
            &link.routing.base,
        ] {
            hash.update(&(s.len() as u64).to_le_bytes());
            hash.update(s.as_bytes());
        }
        hash.update(&link.source.line.to_le_bytes());
        hash.update(link.source.file.as_str().as_bytes());
        hash.update(&link.routing.port.unwrap_or_default().to_le_bytes());
        hash.update(&[link.routing.path_ended as u8, link.routing.invalid as u8]);
        for b in backends {
            hash.update(&b.port.unwrap_or_default().to_le_bytes());
            hash.update(b.site.file.as_str().as_bytes());
            hash.update(&b.site.line.to_le_bytes());
            for s in [&b.role, &b.folder, &b.host] {
                hash.update(&(s.len() as u64).to_le_bytes());
                hash.update(s.as_bytes());
            }
        }
        for doc in self.snapshot.documents() {
            if doc.path().ends_with(".proto")
                || operations::contains(from, doc.path())
                || operations::contains(to, doc.path())
                || backends
                    .iter()
                    .any(|b| operations::contains(&b.folder, doc.path()))
            {
                hash.update(doc.id().as_str().as_bytes());
                hash.update(doc.version().as_str().as_bytes());
            }
        }
        Some(hash.finalize())
    }

    fn resolve(
        &self,
        from: &str,
        to: &str,
        destination: &str,
        link: &Link,
    ) -> Result<(Arc<operations::Results>, bool), Error> {
        let backends = self.backends(destination, to);
        let key = self.key(from, to, destination, link, &backends);
        if let Some(key) = key
            && let Ok(cache) = self.catalog.0.lock()
            && let Some((_, value)) = cache.iter().find(|(k, _)| *k == key)
        {
            return Ok((Arc::clone(value), true));
        }
        let result = Arc::new(operations::configured(
            self.snapshot,
            from,
            to,
            link,
            &backends,
        )?);
        if let Some(key) = key
            && let Ok(mut cache) = self.catalog.0.lock()
        {
            if cache.len() >= 32 {
                cache.pop_front();
            }
            cache.push_back((key, Arc::clone(&result)));
        }
        Ok((result, false))
    }

    fn callers(&self, target: &str, site: Option<&Anchor>) -> Result<Value, Error> {
        let mut destinations = BTreeMap::from([(target, None)]);
        for edge in &self.graph.links {
            if edge.to == target
                && self
                    .info
                    .relations
                    .iter()
                    .any(|r| r.implementation && r.id == edge.kind)
            {
                destinations.insert(&edge.from, Some(&edge.source));
            }
        }
        // An upstream address is only a place to look for a gateway. It
        // becomes evidence only if a parsed rule reaches this exact backend.
        let intermediates: std::collections::BTreeSet<_> = self
            .graph
            .links
            .iter()
            .filter(|l| l.lookup.is_some() && destinations.contains_key(l.to.as_str()))
            .map(|l| l.from.as_str())
            .collect();
        let mut gateways = BTreeMap::<&str, Vec<&str>>::new();
        for id in &intermediates {
            gateways.entry(id).or_default().push(id);
        }
        for edge in &self.graph.links {
            if intermediates.contains(edge.to.as_str())
                && self
                    .info
                    .relations
                    .iter()
                    .any(|r| r.implementation && r.id == edge.kind)
            {
                gateways.entry(&edge.from).or_default().push(&edge.to);
            }
        }
        let direct = self.graph.links.iter().filter_map(|link| {
            Some((
                link,
                link.lookup.as_ref()?,
                target,
                *destinations.get(link.to.as_str())?,
                false,
            ))
        });
        let upstream = self
            .graph
            .links
            .iter()
            .filter(|l| l.lookup.is_some() && !destinations.contains_key(l.to.as_str()))
            .flat_map(|link| {
                gateways
                    .get(link.to.as_str())
                    .into_iter()
                    .flatten()
                    .map(move |middle| {
                        (
                            link,
                            link.lookup.as_ref().expect("address"),
                            *middle,
                            None,
                            true,
                        )
                    })
            });
        let mut searched = vec![];
        let mut probes = vec![];
        let mut matches = vec![];
        let mut limited = false;
        let mut incomplete = self.graph.omissions > 0;
        let mut unmapped = 0usize;
        let mut reused = 0usize;
        for (link, lookup, destination, via, indirect) in direct.chain(upstream) {
            let (Some(from), Some(to)) = (self.roots.get(&link.from), self.roots.get(destination))
            else {
                unmapped += 1;
                continue;
            };
            if searched.len() + probes.len() >= 16 || matches.len() >= 64 {
                limited = true;
                break;
            }
            let (results, hit) = self.resolve(from, to, destination, link)?;
            reused += usize::from(hit);
            incomplete |= partial(&results.client)
                || partial(&results.server)
                || results.schemas.skipped > 0
                || results.schemas.partial > 0
                || !results.gaps.is_empty();
            limited |= results.limited;
            let report = if indirect { &mut probes } else { &mut searched };
            report.push(json!({"role":link.from,"folder":from,"destination":to,"setting":lookup.setting,"client":results.client,
                "server":results.server,"schemas":results.schemas,"reused":hit,"gaps":results.gaps.len(),"limited":results.limited}));
            for candidate in &results.matches {
                if indirect && candidate.receiver.as_deref() != Some(target) {
                    continue;
                }
                if site.is_some_and(|a| !a.selects(candidate)) {
                    continue;
                }
                if matches.len() >= 64 {
                    limited = true;
                    break;
                }
                matches.push(json!({"from":link.from,"to":link.to,"target":target,"address":link.source,"via":via,
                    "setting":lookup.setting,"client":from,"server":to,"candidate":candidate}));
            }
        }
        Ok(
            json!({"target":target,"searched":searched,"probes":probes,"matches":matches,"limited":limited,"reused":reused,
            "partial":incomplete || limited || unmapped>0,"unmapped":unmapped}),
        )
    }
}
