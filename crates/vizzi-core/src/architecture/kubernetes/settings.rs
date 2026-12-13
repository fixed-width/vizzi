//! Resolve environment references after all the selected manifests are known.
use super::{
    BTreeMap, Coverage, Document, ENV_FROM, ENVIRONMENT, Error, Graph, INDIRECT, Node, Reason,
    Reference, Site, address, coverage, field, identifier, key, mapping, scalar, sequence,
};
use crate::architecture::Routing;

const KEY: Reason = Reason::new(
    "config_key",
    "ConfigMap or key unavailable",
    "Check data in the same namespace and folder. Use a unique, literal ConfigMap name and key.",
);
// ConfigMap keys and the environment variables they supply have different grammars.
fn config_key(key: &str) -> bool {
    (1..=253).contains(&key.len())
        && key != "."
        && !key.starts_with("..")
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

struct Config {
    complete: bool,
    source: Site,
    data: BTreeMap<String, (usize, Option<Endpoint>)>,
}

struct Endpoint {
    host: String,
    routing: Routing,
}
fn endpoint(raw: &str) -> Option<Endpoint> {
    let host = address(raw).filter(|s| identifier(s))?;
    Some(Endpoint {
        host: host.into(),
        routing: Routing::parse(raw),
    })
}
enum Binding {
    Literal(Option<Endpoint>),
    Key(String, String),
    Unavailable,
}
struct Container<'a> {
    doc: &'a Document,
    id: String,
    imports: Vec<(usize, Option<(String, String)>)>,
    explicit: Vec<(usize, String, Binding)>,
}
#[derive(Default)]
pub(super) struct Settings<'a> {
    configs: BTreeMap<String, Config>,
    containers: Vec<Container<'a>>,
}

fn name(text: &str, n: Node<'_>, attr: &str) -> Option<String> {
    scalar(text, field(text, n, attr)?)
        .filter(|s| identifier(s))
        .map(str::to_owned)
}
impl<'a> Settings<'a> {
    pub(super) fn config(
        &mut self,
        doc: &Document,
        text: &str,
        node: Node<'_>,
        id: String,
        line: usize,
        coverage: &mut Coverage,
    ) -> Result<(), Error> {
        if let Some(previous) = self.configs.get(&id) {
            coverage.record_site(coverage::CONFLICT, &previous.source);
            coverage.record(coverage::CONFLICT, doc, Some(line));
            return Err(Error::Data("Duplicate ConfigMap identity"));
        }
        let mut data = BTreeMap::new();
        let mut complete = true;
        if let Some(entries) = field(text, node, "data").and_then(mapping) {
            for item in entries {
                let line = item.start_position().row + 1;
                let Some(key) = key(text, item).filter(|s| config_key(s)) else {
                    complete = false;
                    coverage.record(KEY, doc, Some(line));
                    continue;
                };
                let parsed = item
                    .child_by_field_name("value")
                    .and_then(|n| scalar(text, n))
                    .and_then(endpoint);
                if data.insert(key.into(), (line, parsed)).is_some() {
                    coverage.record(coverage::CONFLICT, doc, Some(line));
                    return Err(Error::Data("Duplicate ConfigMap key"));
                }
            }
        } else {
            complete = false;
            coverage.record(KEY, doc, Some(line))
        }
        self.configs.insert(
            id,
            Config {
                source: Site::at(doc, line),
                complete,
                data,
            },
        );
        Ok(())
    }

    pub(super) fn container(
        &mut self,
        doc: &'a Document,
        text: &str,
        node: Node<'_>,
        id: &str,
        coverage: &mut Coverage,
    ) {
        let mut imports = vec![];
        let mut explicit = vec![];
        for entry in sequence(text, node, "envFrom", doc, coverage) {
            let source = || {
                if field(text, entry, "secretRef").is_some() {
                    return None;
                }
                let config = field(text, entry, "configMapRef")?;
                let prefix = match field(text, entry, "prefix") {
                    Some(n) => scalar(text, n).filter(|p| p.is_empty() || identifier(p))?,
                    None => "",
                };
                Some((name(text, config, "name")?, prefix.into()))
            };
            imports.push((entry.start_position().row + 1, source()));
        }
        for env in sequence(text, node, "env", doc, coverage) {
            let mut line = env.start_position().row + 1;
            let Some(setting) = name(text, env, "name") else {
                coverage.record(ENVIRONMENT, doc, Some(line));
                continue;
            };
            let value = field(text, env, "value");
            let indirect = field(text, env, "valueFrom");
            let binding = match (value, indirect) {
                (Some(raw), None) => {
                    line = raw.start_position().row + 1;
                    Binding::Literal(scalar(text, raw).and_then(endpoint))
                }
                (None, Some(source))
                    if field(text, source, "secretKeyRef").is_none()
                        && let Some(config) = field(text, source, "configMapKeyRef") =>
                {
                    line = config.start_position().row + 1;
                    let key = field(text, config, "key")
                        .and_then(|node| scalar(text, node))
                        .filter(|s| config_key(s))
                        .map(str::to_owned);
                    match (name(text, config, "name"), key) {
                        (Some(map), Some(key)) => Binding::Key(map, key),
                        _ => Binding::Unavailable,
                    }
                }
                _ => Binding::Unavailable,
            };
            explicit.push((line, setting, binding));
        }
        if !imports.is_empty() || !explicit.is_empty() {
            self.containers.push(Container {
                doc,
                id: id.into(),
                imports,
                explicit,
            });
        }
    }

    pub(super) fn resolve(
        self,
        graph: &mut Graph,
        coverage: &mut Coverage,
    ) -> Result<Vec<Reference<'a>>, Error> {
        let mut references = vec![];
        let mut expanded = 0;
        for container in self.containers {
            let Container {
                doc,
                id,
                imports,
                explicit,
            } = container;
            let namespace = id.split('/').next().unwrap();
            let config = |name: &str| self.configs.get(&format!("{namespace}/ConfigMap/{name}"));
            let mut entries = BTreeMap::new();
            for (line, source) in imports {
                let Some((name, prefix, data)) = source.and_then(|(name, prefix)| {
                    let data = &config(&name).filter(|map| map.complete)?.data;
                    Some((name, prefix, data))
                }) else {
                    coverage.record(ENV_FROM, doc, Some(line));
                    graph.unresolved += 1;
                    // An opaque later source may replace any earlier import.
                    entries.clear();
                    continue;
                };
                expanded += data.len();
                if expanded > graph.limits.links {
                    coverage.record(coverage::GRAPH_LIMIT, doc, Some(line));
                    return Err(Error::Data("Too many imported ConfigMap settings"));
                }
                for key in data.keys() {
                    let setting = format!("{prefix}{key}");
                    if identifier(&setting) {
                        entries.insert(setting, (line, Binding::Key(name.clone(), key.clone())));
                    } else {
                        coverage.record(ENVIRONMENT, doc, Some(line))
                    }
                }
            }
            for (line, name, value) in explicit {
                entries.insert(name, (line, value));
            }
            let mut entries: Vec<_> = entries.into_iter().collect();
            entries.sort_by_key(|(_, (line, _))| *line);
            for (setting, (line, value)) in entries {
                let (endpoint, origin) = match &value {
                    Binding::Literal(address) => (address, None),
                    Binding::Key(name, key) => {
                        let Some(map) = config(name) else {
                            graph.unresolved += 1;
                            coverage.record(KEY, doc, Some(line));
                            continue;
                        };
                        let Some((row, address)) = map.data.get(key) else {
                            graph.unresolved += 1;
                            coverage.record(KEY, doc, Some(line));
                            continue;
                        };
                        (
                            address,
                            Some(Site {
                                line: *row,
                                ..map.source.clone()
                            }),
                        )
                    }
                    Binding::Unavailable => {
                        graph.unresolved += 1;
                        coverage.record(INDIRECT, doc, Some(line));
                        continue;
                    }
                };
                let Some(endpoint) = endpoint else {
                    coverage.record(coverage::NON_ADDRESS, doc, Some(line));
                    continue;
                };
                if references.len() >= graph.limits.links {
                    coverage.record(coverage::GRAPH_LIMIT, doc, Some(line));
                    return Err(Error::Data("Too many configured addresses"));
                }
                references.push(Reference {
                    origin,
                    doc,
                    line,
                    setting,
                    from: id.clone(),
                    namespace: namespace.into(),
                    host: endpoint.host.clone(),
                    routing: endpoint.routing.clone(),
                });
            }
        }
        Ok(references)
    }
}
