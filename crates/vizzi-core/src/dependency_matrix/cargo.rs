use crate::{
    model::{Document, Snapshot},
    modules::join,
};
use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, Visitor, value::MapAccessDeserializer},
};
use std::{collections::BTreeMap, fmt, ops::Range};
use toml::Spanned;

pub(super) const MAX_BYTES: usize = 128 * 1024;

pub(super) fn is_manifest(document: &Document) -> bool {
    document.path().rsplit('/').next() == Some("Cargo.toml")
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Sections {
    dependencies: BTreeMap<String, Entry>,
    dev_dependencies: Option<BTreeMap<String, Entry>>,
    build_dependencies: Option<BTreeMap<String, Entry>>,
    #[serde(rename = "dev_dependencies")]
    legacy_dev_dependencies: Option<BTreeMap<String, Entry>>,
    #[serde(rename = "build_dependencies")]
    legacy_build_dependencies: Option<BTreeMap<String, Entry>>,
    target: BTreeMap<String, Sections>,
}

impl Sections {
    fn entries(&self) -> impl Iterator<Item = (&String, &Entry)> {
        self.dependencies
            .iter()
            .chain(
                self.dev_dependencies
                    .as_ref()
                    .or(self.legacy_dev_dependencies.as_ref())
                    .into_iter()
                    .flatten(),
            )
            .chain(
                self.build_dependencies
                    .as_ref()
                    .or(self.legacy_build_dependencies.as_ref())
                    .into_iter()
                    .flatten(),
            )
    }
}

#[derive(Default, Deserialize)]
struct Dependency {
    path: Option<Spanned<String>>,
}

impl<'de> Dependency {
    fn parse<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct VersionOrTable;

        impl<'de> Visitor<'de> for VersionOrTable {
            type Value = Dependency;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a Cargo dependency version or table")
            }

            fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(Dependency::default())
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                Dependency::deserialize(MapAccessDeserializer::new(map))
            }
        }

        input.deserialize_any(VersionOrTable)
    }
}

#[derive(Deserialize)]
#[serde(transparent)]
struct Entry(#[serde(deserialize_with = "Dependency::parse")] Dependency);

pub(super) struct DeclaredPath<'a> {
    pub(super) name: String,
    pub(super) span: Range<usize>,
    pub(super) target: Option<&'a str>,
}

pub(super) fn paths<'a>(
    snapshot: &'a Snapshot,
    manifest: &str,
    text: &str,
) -> Result<Vec<DeclaredPath<'a>>, ()> {
    let sections = toml::from_str::<Sections>(text).map_err(|_| ())?;
    let directory = manifest.rsplit_once('/').map_or("", |(dir, _)| dir);
    let mut paths: Vec<_> = sections
        .entries()
        .chain(sections.target.values().flat_map(Sections::entries))
        .filter_map(|(name, dependency)| {
            let path = dependency.0.path.as_ref()?;
            let target = join(directory, &format!("{}/Cargo.toml", path.get_ref()))
                .filter(|target| target != manifest)
                .and_then(|target| snapshot.file_by_path(&target))
                .map(|document| document.path());
            Some(DeclaredPath {
                name: name.clone(),
                span: path.span(),
                target,
            })
        })
        .collect();
    paths.sort_unstable_by_key(|path| path.span.start);
    Ok(paths)
}
