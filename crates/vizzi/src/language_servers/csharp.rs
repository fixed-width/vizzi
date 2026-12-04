//! Load captured C# project inputs with an explicitly selected csharp-ls executable.

use super::{
    CSharpProjectLoading,
    inputs::{InputFiles, Inputs},
    project::{Profile, verify_mirror_source, write},
};
use crate::{
    definitions::{self, Position},
    dependency_sources::{Capture, DecompiledDocument, FILE_BYTES},
    lsp::{Client, DocumentSync, Readiness, Setup},
    review_source::DirectoryInput,
};
use percent_encoding::percent_decode_str;
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
    time::Duration,
};
use url::Url;
use vizzi_core::{
    model::{Coverage, Document, Snapshot},
    policy::{CSHARP_PROJECT_METADATA, Classification, SourceOnlyReason},
};

const INPUT_FILES: usize = 64;
const INPUT_BYTES: usize = 16 * 1024 * 1024;

pub(super) struct CSharp {
    pub solution: Option<String>,
    pub permission: Option<Arc<CSharpProjectLoading>>,
}

impl Profile for CSharp {
    fn csharp_project_loading(&self) -> Option<&CSharpProjectLoading> {
        self.permission.as_deref()
    }

    fn languages(&self) -> &'static [&'static str] {
        &["csharp"]
    }

    fn includes_path(&self, path: &str) -> bool {
        captured_input_path(path) && path.ends_with(".cs")
    }

    fn checks_mirror_source(&self) -> bool {
        true
    }

    fn omits_utf8_bom(&self) -> bool {
        true
    }

    fn decompiled_document(
        &self,
        client: &mut Client,
        mirror: &Path,
        snapshot: &Snapshot,
        uri: &Url,
    ) -> Result<Option<DecompiledDocument>, String> {
        let Some((project, filename)) = decompiled_path(uri, mirror) else {
            return Ok(None);
        };
        let Some(doc) = snapshot
            .file_by_path(&project)
            .filter(|doc| is_project_input(doc))
        else {
            return Ok(None);
        };
        let mut source = DirectoryInput::open(mirror).map_err(|error| error.to_string())?;
        verify_mirror_source(&mut source, doc)?;
        let response = client.request(
            "csharp/metadata",
            json!({"textDocument":{"uri":uri.as_str()}}),
            Duration::from_secs(10),
        )?;
        verify_mirror_source(&mut source, doc)?;
        let Some(metadata) = serde_json::from_value::<Option<Metadata>>(response)
            .map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        if filename.strip_suffix(".cs") != Some(metadata.symbol_name.as_str())
            || metadata.source.len() > FILE_BYTES
        {
            return Err("Invalid csharp-ls metadata source".into());
        }
        Ok(Some(DecompiledDocument {
            path: format!("{project}/decompiled/{filename}"),
            project,
            assembly: metadata.assembly_name,
            text: metadata.source,
        }))
    }

    fn decompiled_local_definition(
        &self,
        client: &mut Client,
        capture: &Capture,
        position: Position,
    ) -> Result<Option<Position>, String> {
        let Some(uri) = &capture.decompiled_uri else {
            return Ok(None);
        };
        let doc = capture.doc();
        let Some(text) = doc.resident_source() else {
            return Ok(None);
        };
        let offset = definitions::byte_offset(text, position)?;
        let Some((container, name, target)) = same_type_method(doc, offset) else {
            return Ok(None);
        };
        let target = definitions::position(text, target)?;
        let Some(signature) = hover_signature(client, uri, position)? else {
            return Ok(None);
        };
        let qualified = format!("{container}.{name}");
        if signature
            .split_once('(')
            .and_then(|(method, _)| method.split_whitespace().last())
            != Some(qualified.as_str())
        {
            return Ok(None);
        }
        Ok(
            (hover_signature(client, uri, target)?.as_deref() == Some(signature.as_str()))
                .then_some(target),
        )
    }

    fn inputs<'a>(&'a self, _root: &'a Path, snapshot: &'a Snapshot) -> Result<Inputs<'a>, String> {
        let mut hash = blake3::Hasher::new();
        let mut metadata = Vec::new();
        let mut bytes = 0;
        for doc in snapshot.documents() {
            if is_project_input(doc) && captured_input_path(doc.path()) {
                bytes += doc.bytes();
                if metadata.len() == INPUT_FILES || bytes > INPUT_BYTES {
                    return Err("Captured C# project inputs exceed allowance".into());
                }
                metadata.push(doc.as_ref());
            } else if !self.includes_document(doc) {
                continue;
            }
            hash.update(&(doc.path().len() as u64).to_le_bytes());
            hash.update(doc.path().as_bytes());
            hash.update(doc.content().as_str().as_bytes());
        }
        let solution = select_solution(self.solution.as_deref(), &metadata)?;
        if let Some(solution) = solution {
            hash.update(solution.as_bytes());
        }
        Ok(InputFiles::default().freeze(
            &format!("csharp:{}", hash.finalize().to_hex()),
            &[include_bytes!("csharp.rs")],
            move |mirror| {
                validate_imports(&metadata)?;
                for doc in metadata {
                    let input = doc.captured().read_all(INPUT_BYTES).map_err(|e| e.to_string())?;
                    write(mirror, doc.path(), input.bytes())?;
                }
                Ok(Setup {
                    arguments: solution.map_or_else(Vec::new, |path| vec!["--solution".into(), path.into()]),
                    initialization: json!(null),
                    configuration: json!({"csharp":{"analyzersEnabled":false,"useMetadataUris":true,"razorSupport":false}}),
                    readiness: Readiness::CSharpProject(None),
                    document_sync: DocumentSync::Disk,
                    environment: [
                        ("DOTNET_CLI_TELEMETRY_OPTOUT", "1"),
                        ("DOTNET_CLI_UI_LANGUAGE", "en-US"),
                        ("DOTNET_NOLOGO", "1"),
                        ("MSBUILDDISABLENODEREUSE", "1"),
                    ]
                    .into_iter()
                    .map(|(name, value)| (name.into(), Some(value.into())))
                    .collect(),
                })
            },
        ))
    }
}

fn same_type_method(doc: &Document, offset: usize) -> Option<(&str, &str, usize)> {
    let analysis = doc
        .analyses()
        .first()
        .filter(|analysis| analysis.coverage == Coverage::Syntax)?;
    let call = analysis.calls.as_ref()?.sites.iter().find(|call| {
        call.name_span
            .as_ref()
            .is_some_and(|span| span.start == offset)
    })?;
    let name = call.name.as_deref()?;
    if call.spelling != name && call.spelling.strip_prefix("this.") != Some(name) {
        return None;
    }
    let owner = analysis.facts.get(call.owner?)?;
    if owner.kind != "function" {
        return None;
    }
    let parent = owner.parent?;
    let container = analysis.facts.get(parent)?;
    if !matches!(container.kind.as_str(), "class" | "struct" | "record") {
        return None;
    }
    let mut candidates = analysis
        .facts
        .iter()
        .filter(|fact| fact.parent == Some(parent) && fact.name == name);
    let target = candidates.next()?;
    if target.kind != "function" || candidates.next().is_some() {
        return None;
    }
    Some((&container.name, name, target.name_span.as_ref()?.start))
}

fn hover_signature(
    client: &mut Client,
    uri: &Url,
    position: Position,
) -> Result<Option<String>, String> {
    let response = client.request(
        "textDocument/hover",
        json!({"textDocument":{"uri":uri.as_str()},"position":position}),
        Duration::from_secs(10),
    )?;
    let signature = response["contents"]["value"].as_str().and_then(|markdown| {
        let mut lines = markdown.lines();
        if lines.next()? != "```csharp" {
            return None;
        }
        let signature = lines.next()?;
        (lines.next()? == "```").then(|| signature.to_owned())
    });
    Ok(signature)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    assembly_name: String,
    symbol_name: String,
    source: String,
}

fn decompiled_path(uri: &Url, mirror: &Path) -> Option<(String, String)> {
    if uri.scheme() != "csharp"
        || uri.has_authority()
        || uri.query().is_some()
        || uri.fragment().is_some()
        || uri.as_str().len() > 4096
    {
        return None;
    }
    let (project, filename) = uri.path().rsplit_once("/decompiled/")?;
    let filename = percent_decode_str(filename).decode_utf8().ok()?;
    let symbol = filename.strip_suffix(".cs")?;
    if symbol.is_empty()
        || filename.contains(['/', '\\', ':'])
        || filename.chars().any(char::is_control)
    {
        return None;
    }
    let project_path = Url::parse(&format!("file://{project}"))
        .ok()?
        .to_file_path()
        .ok()?;
    let relative = project_path
        .strip_prefix(mirror)
        .ok()?
        .to_str()?
        .replace('\\', "/");
    if !relative.ends_with(".csproj")
        || relative
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
    {
        return None;
    }
    Some((relative, filename.into_owned()))
}

fn captured_input_path(path: &str) -> bool {
    !path.split('/').any(|part| matches!(part, "bin" | "obj"))
}

fn is_project_input(doc: &Document) -> bool {
    matches!(doc.classification(), Classification::SourceOnly {
        language: Some(language),
        reason: SourceOnlyReason::ProjectMetadata,
        ..
    } if language == CSHARP_PROJECT_METADATA)
}

fn validate_imports(inputs: &[&Document]) -> Result<(), String> {
    let by_path: BTreeMap<_, _> = inputs.iter().map(|doc| (doc.path(), *doc)).collect();
    let mut pending: Vec<_> = inputs
        .iter()
        .copied()
        .filter(|doc| {
            doc.path().ends_with(".csproj")
                || matches!(
                    doc.path().rsplit('/').next(),
                    Some(
                        "Directory.Build.props"
                            | "Directory.Build.targets"
                            | "Directory.Packages.props"
                    )
                )
        })
        .collect();
    let mut visited = BTreeSet::new();
    while let Some(doc) = pending.pop() {
        if !visited.insert(doc.path()) {
            continue;
        }
        let xml = doc
            .captured()
            .read_text(INPUT_BYTES)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("MSBuild input is not UTF-8: {}", doc.path()))?;
        let tree = roxmltree::Document::parse_with_options(
            &xml,
            roxmltree::ParsingOptions {
                nodes_limit: 131_072,
                ..Default::default()
            },
        )
        .map_err(|error| format!("Invalid captured MSBuild input {}: {error}", doc.path()))?;
        for import in tree.descendants().filter(|node| {
            node.tag_name().name() == "Import"
                && node.parent().is_some_and(|parent| {
                    matches!(parent.tag_name().name(), "Project" | "ImportGroup")
                })
        }) {
            if import
                .attribute("Sdk")
                .is_some_and(|sdk| !sdk.trim().is_empty())
            {
                continue;
            }
            let value = import.attribute("Project").unwrap_or_default();
            let path = import_path(doc.path(), value)?;
            let target = by_path.get(path.as_str()).ok_or_else(|| {
                format!(
                    "MSBuild import from {} is outside the capture: {value}",
                    doc.path()
                )
            })?;
            pending.push(*target);
        }
    }
    Ok(())
}

fn import_path(document: &str, value: &str) -> Result<String, String> {
    const THIS_DIRECTORY: &str = "$(MSBuildThisFileDirectory)";
    let path = value.trim().replace('\\', "/");
    let local_path = if path
        .get(..THIS_DIRECTORY.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(THIS_DIRECTORY))
    {
        path[THIS_DIRECTORY.len()..].trim_start_matches('/')
    } else {
        path.as_str()
    };
    if local_path.is_empty() || local_path.contains(['$', '@', '%', '*', '?', ';', '\0']) {
        return Err(format!(
            "MSBuild import from {document} cannot be resolved from captured inputs: {value}"
        ));
    }
    let outside = || format!("MSBuild import from {document} is outside the capture: {value}");
    if local_path.starts_with('/') || local_path.contains(':') {
        return Err(outside());
    }
    let (directory, _) = document.rsplit_once('/').unwrap_or(("", document));
    let mut parts: Vec<_> = directory
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    for part in local_path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or_else(outside)?;
            }
            _ => parts.push(part),
        }
    }
    Ok(parts.join("/"))
}

fn is_solution(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext, "sln" | "slnx"))
}

pub(super) fn validate_solution(path: &str) -> Result<(), String> {
    if !is_solution(path)
        || path.contains(['\\', ':', '\0'])
        || path.split('/').any(|part| matches!(part, "" | "." | ".."))
    {
        return Err("--csharp-solution must name a workspace-relative .sln or .slnx file".into());
    }
    Ok(())
}

fn select_solution<'a>(
    requested: Option<&'a str>,
    inputs: &[&'a Document],
) -> Result<Option<&'a str>, String> {
    let mut solutions = inputs
        .iter()
        .map(|doc| doc.path())
        .filter(|path| is_solution(path));
    if let Some(path) = requested {
        return solutions
            .find(|candidate| *candidate == path)
            .map(Some)
            .ok_or_else(|| format!("C# solution is outside the capture: {path}"));
    }
    let mut root = solutions.clone().filter(|path| !path.contains('/'));
    if let (Some(path), None) = (root.next(), root.next()) {
        return Ok(Some(path));
    }
    match (solutions.next(), solutions.next()) {
        (Some(path), None) => Ok(Some(path)),
        (Some(_), Some(_)) => {
            Err("Multiple captured C# solutions. Select one with --csharp-solution".into())
        }
        _ if inputs.iter().any(|doc| doc.path().ends_with(".csproj")) => Ok(None),
        _ => Err("No captured C# project or solution".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_locations_are_decompiled_files_in_the_current_mirror() {
        let temp = tempfile::tempdir().unwrap();
        let mirror = temp.path().join("captured source");
        let project = Url::from_file_path(mirror.join("nested/Some Project.csproj")).unwrap();
        let uri = |suffix| Url::parse(&format!("csharp:{}{suffix}", project.path())).unwrap();
        assert_eq!(
            decompiled_path(&uri("/decompiled/Library.Entry%601.cs"), &mirror),
            Some((
                "nested/Some Project.csproj".into(),
                "Library.Entry`1.cs".into()
            ))
        );
        for suffix in [
            "/generated/Entry.cs",
            "/decompiled/.cs",
            "/decompiled/Library%2FEntry.cs",
            "/decompiled/Entry.cs?ignored=yes",
        ] {
            assert!(decompiled_path(&uri(suffix), &mirror).is_none(), "{suffix}");
        }
        assert!(
            decompiled_path(
                &uri("/decompiled/Entry.cs"),
                temp.path().join("previous").as_path()
            )
            .is_none()
        );
        let remote = Url::parse("csharp://remote/App.csproj/decompiled/Entry.cs").unwrap();
        assert!(decompiled_path(&remote, &mirror).is_none());
    }
}
