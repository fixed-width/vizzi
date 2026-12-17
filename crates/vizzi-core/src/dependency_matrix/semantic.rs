use super::{
    Coverage, CoverageReason, Kind, SemanticResolver, SemanticTarget, admit_source, language,
    references::Rules, scan::PageScan,
};
use crate::{
    model::{ContentId, Document, Snapshot},
    syntax::Checkpoints,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ops::Range,
    sync::Arc,
};
use tree_sitter::{Language, Node, Tree};

const MAX_SPAN_BYTES: usize = 512;
const DIRECTIVE_BURST: usize = 6;

#[derive(Clone, Copy)]
pub(super) enum LanguageRules {
    Java,
    CSharp,
    Other(Rules),
}

impl LanguageRules {
    pub(super) fn for_document(document: &Document) -> Option<Self> {
        match document.classification().assigned_language()? {
            "java" => Some(Self::Java),
            "csharp" => Some(Self::CSharp),
            language => Rules::for_language(language).map(Self::Other),
        }
    }

    pub(super) fn grammar(self) -> Language {
        match self {
            Self::Java => tree_sitter_java::LANGUAGE.into(),
            Self::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
            Self::Other(rules) => rules.grammar(),
        }
    }

    fn anchor(self, node: Node<'_>, text: &str, local_crates: &BTreeSet<String>) -> Option<Site> {
        match self {
            Self::Java => {
                let mut site = Site::syntax(java_type(node)?, Kind::JavaType)?;
                site.directive =
                    (node.kind() == "import_declaration").then_some((true, node.start_byte()));
                Some(site)
            }
            Self::CSharp => {
                let mut site = Site::syntax(csharp_type(node)?, Kind::CSharpType)?;
                site.directive = node
                    .parent()
                    .filter(|parent| parent.kind() == "using_directive")
                    .map(|parent| (true, parent.start_byte()));
                Some(site)
            }
            Self::Other(rules) if !node.has_error() => {
                other_anchor(rules, node, text, local_crates)
            }
            Self::Other(_) => None,
        }
    }

    fn sites(
        self,
        tree: &Tree,
        doc: &Document,
        text: &str,
        local_crates: &BTreeSet<String>,
        positions_per_file: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<FileSites> {
        if cancelled() {
            return None;
        }
        let mut checkpoints = Checkpoints::new(cancelled);
        let call_kind = match self {
            Self::Java => Kind::JavaCall,
            Self::CSharp => Kind::CSharpCall,
            Self::Other(_) => Kind::ResolvedCall,
        };
        let mut partial = tree.root_node().has_error();
        let mut calls = Vec::new();
        if let Some(facts) = doc
            .analyses()
            .iter()
            .find_map(|analysis| analysis.calls.as_ref())
        {
            for site in &facts.sites {
                if checkpoints.poll() {
                    return None;
                }
                if let Some(span) = site.name_span.clone()
                    && text.get(span.clone()).is_some_and(|name| !name.is_empty())
                {
                    calls.push(Site {
                        byte: span.start,
                        span,
                        kind: call_kind,
                        directive: None,
                    });
                }
            }
            partial |= facts.omitted > 0;
        } else {
            partial = true;
        }
        calls.sort_unstable_by_key(Site::position);
        let mut sites = Vec::new();
        let mut directives: BTreeMap<(bool, usize), Vec<Site>> = BTreeMap::new();
        let mut import_methods = BTreeSet::new();
        let mut cursor = tree.walk();
        let mut complete = false;
        let mut position_limited = false;
        let mut oversized = Vec::new();
        loop {
            if checkpoints.poll() {
                return None;
            }
            let node = cursor.node();
            let site = self.anchor(node, text, local_crates).filter(|site| {
                site.span.start < site.span.end
                    && calls
                        .binary_search_by_key(&site.position(), Site::position)
                        .is_err()
            });
            if let Some(site) = site.filter(|site| {
                if site.span.len() > MAX_SPAN_BYTES {
                    oversized.push(site.span.clone());
                    false
                } else {
                    true
                }
            }) {
                if matches!(self, Self::Other(Rules::Ruby))
                    && site.kind == Kind::ResolvedImport
                    && let Some(method) = node.child_by_field_name("method")
                {
                    import_methods.insert((method.start_byte(), method.end_byte()));
                }
                if let Some(statement) = site.directive
                    && directives.len() > positions_per_file
                    && !directives.contains_key(&statement)
                    && directives
                        .last_key_value()
                        .is_some_and(|(last, _)| &statement < last)
                {
                    directives.pop_last();
                    position_limited = true;
                }
                let candidates = match site.directive {
                    Some(statement)
                        if directives.len() <= positions_per_file
                            || directives.contains_key(&statement) =>
                    {
                        Some(directives.entry(statement).or_default())
                    }
                    Some(_) => None,
                    None => Some(&mut sites),
                };
                if let Some(candidates) =
                    candidates.filter(|group| group.len() <= positions_per_file)
                {
                    candidates.push(site);
                } else {
                    position_limited = true;
                }
                if local_crates.is_empty()
                    && sites.len() > positions_per_file
                    && directives.len() > positions_per_file
                {
                    break;
                }
            }
            if cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    complete = true;
                    break;
                }
            }
            if complete {
                break;
            }
        }
        let directives = round_robin(directives.into_values().map(Vec::into_iter).collect());
        let mut types = sites.into_iter();
        let mut calls = calls
            .into_iter()
            .filter(|site| !import_methods.contains(&site.position()));
        let details = std::iter::from_fn(move || {
            let ty = types.next();
            let call = calls.next();
            (ty.is_some() || call.is_some()).then(|| ty.into_iter().chain(call))
        })
        .flatten();
        let mut selected = Vec::new();
        let mut seen = BTreeSet::new();
        for site in prefer_directives(directives, details) {
            if seen.insert(site.position()) {
                selected.push(site);
            }
            if selected.len() > positions_per_file {
                break;
            }
        }
        position_limited |= !complete || selected.len() > positions_per_file;
        selected.truncate(positions_per_file);
        (!cancelled()).then_some(FileSites {
            sites: selected,
            partial,
            position_limited,
            oversized,
        })
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct FileSites {
    pub(super) sites: Vec<Site>,
    partial: bool,
    position_limited: bool,
    oversized: Vec<Range<usize>>,
}

impl FileSites {
    pub(super) fn retained_positions(&self) -> usize {
        self.sites.len() + self.oversized.len()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Site {
    pub(super) byte: usize,
    pub(super) span: Range<usize>,
    pub(super) kind: Kind,
    directive: Option<(bool, usize)>,
}

impl Site {
    fn syntax(node: Node<'_>, kind: Kind) -> Option<Self> {
        (!node.is_missing() && !node.has_error()).then(|| Self {
            byte: node.start_byte(),
            span: node.byte_range(),
            kind,
            directive: None,
        })
    }

    fn position(&self) -> (usize, usize) {
        (self.span.start, self.span.end)
    }
}

fn other_anchor(
    rules: Rules,
    node: Node<'_>,
    text: &str,
    local_crates: &BTreeSet<String>,
) -> Option<Site> {
    if let Some(reference) = rules.reference(node, text) {
        let kind = match reference.kind {
            Kind::EcmaImport | Kind::EcmaExport | Kind::RubyRelative | Kind::GoImport => {
                Some(Kind::ResolvedImport)
            }
            Kind::QuotedInclude => Some(Kind::ResolvedInclude),
            _ => None,
        };
        let spelling = reference.spelling(text);
        if let Some(kind) = kind
            && spelling.starts_with(['"', '\'', '<', '`'])
            && reference.span.len() > 2
            && (!matches!(rules, Rules::Ruby)
                || !["#{", "#@", "#$"]
                    .iter()
                    .any(|pattern| spelling.contains(pattern)))
        {
            return Some(Site {
                byte: reference.span.start + 1,
                span: reference.span,
                kind,
                directive: Some((true, node.start_byte())),
            });
        }
    }

    match rules {
        Rules::Rust => rust_import(node, text, local_crates).or_else(|| named_type(node)),
        Rules::Python => python_import(node),
        Rules::Ruby => ruby_constant(node).or_else(|| ruby_require(node, text)),
        Rules::C | Rules::Cpp | Rules::TypeScript | Rules::Tsx => named_type(node),
        Rules::Go => {
            if node.kind() == "qualified_type" {
                Site::syntax(node.child_by_field_name("name")?, Kind::ResolvedType)
            } else {
                named_type(node)
            }
        }
        Rules::JavaScript => None,
    }
}

fn rust_import(node: Node<'_>, text: &str, local_crates: &BTreeSet<String>) -> Option<Site> {
    if node.kind() == "mod_item" && node.child_by_field_name("body").is_none() {
        return Site::syntax(node.child_by_field_name("name")?, Kind::ResolvedImport);
    }
    let parent = node.parent()?;
    let import = match parent.kind() {
        "use_declaration" => parent.child_by_field_name("argument") == Some(node),
        "use_as_clause" => parent.child_by_field_name("path") == Some(node),
        "use_wildcard" | "use_list" => true,
        _ => false,
    };
    import.then_some(())?;
    let name = if node.kind() == "self" {
        node
    } else {
        terminal(node)?
    };
    let mut site = Site::syntax(name, Kind::ResolvedImport)?;
    site.directive = std::iter::successors(Some(node), |node| node.parent())
        .find(|node| node.kind() == "use_declaration")
        .map(|declaration| {
            let local = declaration
                .child_by_field_name("argument")
                .and_then(rust_import_prefix)
                .and_then(|prefix| text.get(prefix.byte_range()))
                .is_some_and(|prefix| {
                    local_crates.contains(prefix.strip_prefix("r#").unwrap_or(prefix))
                });
            (!local, declaration.start_byte())
        });
    Some(site)
}

fn rust_import_prefix(mut path: Node<'_>) -> Option<Node<'_>> {
    while matches!(
        path.kind(),
        "scoped_identifier" | "scoped_use_list" | "use_as_clause"
    ) {
        path = path.child_by_field_name("path")?;
    }
    (path.kind() == "identifier").then_some(path)
}

fn python_import(node: Node<'_>) -> Option<Site> {
    let parent = node.parent()?;
    let statement = if parent.kind() == "aliased_import" {
        parent.parent()?
    } else {
        parent
    };
    if !matches!(
        statement.kind(),
        "import_statement" | "import_from_statement"
    ) {
        return None;
    }
    let name = match node.kind() {
        "relative_import" => node
            .named_children(&mut node.walk())
            .find(|child| child.kind() == "dotted_name")?,
        "dotted_name" => node,
        _ => return None,
    };
    let name = name
        .named_children(&mut name.walk())
        .filter(|child| child.kind() == "identifier")
        .last()?;
    Some(Site {
        byte: name.start_byte(),
        span: node.byte_range(),
        kind: Kind::ResolvedImport,
        directive: Some((true, statement.start_byte())),
    })
}

fn ruby_constant(node: Node<'_>) -> Option<Site> {
    if node.kind() != "constant" {
        return None;
    }
    let parent = node.parent()?;
    let owner = if parent.kind() == "scope_resolution" {
        if parent.child_by_field_name("name") != Some(node) {
            return None;
        }
        parent
    } else {
        node
    };
    let parent = owner.parent()?;
    if matches!(parent.kind(), "class" | "module")
        && parent.child_by_field_name("name") == Some(owner)
    {
        return None;
    }
    Site::syntax(node, Kind::ResolvedType)
}

fn ruby_require(node: Node<'_>, text: &str) -> Option<Site> {
    if node.kind() != "call" || node.child_by_field_name("receiver").is_some() {
        return None;
    }
    let method = node.child_by_field_name("method")?;
    if text.get(method.byte_range())? != "require" {
        return None;
    }
    let arguments = node.child_by_field_name("arguments")?;
    let mut cursor = arguments.walk();
    let mut children = arguments
        .named_children(&mut cursor)
        .filter(|child| !child.is_extra());
    let argument = children.next()?;
    let written = text.get(argument.byte_range())?;
    if argument.kind() != "string"
        || children.next().is_some()
        || !written.starts_with(['"', '\''])
        || written.len() <= 2
        || argument
            .named_children(&mut argument.walk())
            .any(|child| child.kind() == "interpolation")
    {
        return None;
    }
    Some(Site {
        byte: argument.start_byte() + 1,
        span: argument.byte_range(),
        kind: Kind::ResolvedImport,
        directive: Some((true, node.start_byte())),
    })
}

fn named_type(node: Node<'_>) -> Option<Site> {
    if node.kind() != "type_identifier" {
        return None;
    }
    let parent = node.parent()?;
    if parent.child_by_field_name("name") == Some(node)
        && !matches!(
            parent.kind(),
            "scoped_type_identifier"
                | "qualified_identifier"
                | "nested_type_identifier"
                | "template_type"
        )
        && !tag_type_use(parent)
    {
        return None;
    }
    Site::syntax(node, Kind::ResolvedType)
}

fn tag_type_use(specifier: Node<'_>) -> bool {
    if !matches!(
        specifier.kind(),
        "struct_specifier" | "union_specifier" | "enum_specifier" | "class_specifier"
    ) || specifier.child_by_field_name("body").is_some()
    {
        return false;
    }
    let Some(owner) = specifier.parent() else {
        return false;
    };
    owner.child_by_field_name("type") == Some(specifier)
        && (!matches!(owner.kind(), "declaration" | "field_declaration")
            || owner.child_by_field_name("declarator").is_some())
}

fn terminal(node: Node<'_>) -> Option<Node<'_>> {
    match node.kind() {
        "identifier" | "type_identifier" => Some(node),
        "scoped_identifier" | "qualified_name" | "alias_qualified_name" => {
            terminal(node.child_by_field_name("name")?)
        }
        "generic_name" => node
            .named_children(&mut node.walk())
            .find(|child| child.kind() == "identifier"),
        _ => None,
    }
}

fn java_type(node: Node<'_>) -> Option<Node<'_>> {
    match node.kind() {
        "type_identifier" => match node.parent()?.kind() {
            "type_parameter" => None,
            "scoped_type_identifier" if node.next_named_sibling().is_some() => None,
            _ => Some(node),
        },
        "annotation" | "marker_annotation" => terminal(node.child_by_field_name("name")?),
        "import_declaration" => {
            let mut walk = node.walk();
            let mut children = node.children(&mut walk);
            let mut target = None;
            let mut is_static = false;
            for child in &mut children {
                match child.kind() {
                    "static" => is_static = true,
                    "identifier" | "scoped_identifier" => target = terminal(child),
                    "asterisk" if !is_static => return None,
                    _ => {}
                }
            }
            target
        }
        _ => None,
    }
}

fn csharp_type(node: Node<'_>) -> Option<Node<'_>> {
    if !matches!(
        node.kind(),
        "identifier" | "qualified_name" | "alias_qualified_name" | "generic_name"
    ) {
        return None;
    }
    let parent = node.parent()?;
    let field = |name| parent.child_by_field_name(name) == Some(node);
    let type_site = match parent.kind() {
        "using_directive" => {
            !field("name")
                && parent
                    .children(&mut parent.walk())
                    .any(|child| matches!(child.kind(), "static" | "="))
        }
        "attribute" => field("name"),
        "as_expression" => field("right"),
        "base_list"
        | "type_argument_list"
        | "type_parameter_constraint"
        | "explicit_interface_specifier" => true,
        _ => field("type") || field("returns"),
    };
    type_site.then(|| terminal(node)).flatten()
}

pub(super) struct FileAnswers {
    pub(super) partial: bool,
    pub(super) position_limited: bool,
    pub(super) oversized: Vec<Range<usize>>,
    pub(super) sites: Vec<(Site, SemanticTarget)>,
}

type Positions<'a> = Vec<(&'a Document, Site)>;
pub(super) type PageAnswers<'a> = BTreeMap<&'a str, Result<FileAnswers, CoverageReason>>;

pub(super) struct PreparedPage<'a> {
    rows: Vec<(Positions<'a>, Positions<'a>)>,
    answers: PageAnswers<'a>,
}

pub(super) fn prepare_page<'a>(
    snapshot: &'a Snapshot,
    groups: &[&'a [Arc<Document>]],
    supports: &dyn Fn(&Document) -> bool,
    coverage: &mut BTreeMap<&'a str, Coverage>,
    scan: &mut PageScan<'a, '_>,
    positions_per_file: usize,
    cancelled: &dyn Fn() -> bool,
) -> Option<PreparedPage<'a>> {
    let mut files_by_row = Vec::with_capacity(groups.len());
    for (row, &group) in groups.iter().enumerate() {
        let mut files = Vec::new();
        for doc in group.iter().map(Arc::as_ref) {
            if cancelled() {
                return None;
            }
            if let Some(rules) = LanguageRules::for_document(doc)
                && doc.bytes() <= scan.max_file_bytes
                && doc.encoding() == crate::model::SourceEncoding::Utf8
                && supports(doc)
            {
                files.push((row, doc, rules));
            }
        }
        files.sort_by_key(|(_, doc, _)| {
            let crate_entry = doc.classification().assigned_language() == Some("rust")
                && matches!(doc.path().rsplit('/').next(), Some("lib.rs" | "main.rs"));
            (!crate_entry, doc.path())
        });
        files_by_row.push(files);
    }

    let mut rows: Vec<_> = groups.iter().map(|_| (Vec::new(), Vec::new())).collect();
    let mut answers = BTreeMap::new();
    let mut budget = scan.semantic_budget;
    let mut cargo_dependencies = BTreeMap::new();
    let mut admitted = Vec::new();
    let empty = (BTreeSet::new(), ContentId::derive(&[]));
    let candidates = || round_robin(files_by_row.iter().map(|row| row.iter().copied()).collect());
    let reserved =
        super::reserve_initial(&mut budget, candidates().map(|(_, doc, _)| doc), cancelled)?;
    for (row, doc, rules) in candidates() {
        if cancelled() {
            return None;
        }
        if !reserved.contains(doc.path()) && !admit_source(&mut budget, doc.bytes()) {
            coverage
                .entry(language(doc))
                .or_default()
                .semantic_scan_limited += 1;
            answers.insert(doc.path(), Err(CoverageReason::SemanticScanLimit));
            continue;
        }
        let manifest = match rules {
            LanguageRules::Other(Rules::Rust) => cargo_manifest(snapshot, doc.path()),
            _ => None,
        };
        if let Some(manifest) = manifest {
            let dependencies = cargo_dependencies
                .entry(manifest.path())
                .or_insert_with(|| {
                    if !scan.admits(manifest)
                        && !groups.iter().any(|files| {
                            files
                                .binary_search_by_key(&manifest.path(), |file| file.path())
                                .is_ok()
                        })
                    {
                        scan.admit_manifest_metadata(manifest);
                    }
                    local_crate_dependencies(snapshot, manifest, scan)
                });
            if dependencies.is_none() {
                // Preserve lexical evidence, but don't select or cache semantic
                // positions using incomplete import priorities.
                continue;
            }
        }
        admitted.push((row, doc, rules, manifest.map(Document::path)));
    }

    let admitted = admitted.iter().map(|&(row, doc, rules, manifest)| {
        let metadata = manifest
            .and_then(|path| cargo_dependencies.get(path)?.as_ref())
            .unwrap_or(&empty);
        (row, doc, rules, metadata)
    });
    scan.retain_semantic_sites(
        admitted.clone().map(|(_, doc, _, (_, id))| (doc, id)),
        positions_per_file,
    );
    for (row, doc, rules, (names, dependency_id)) in admitted {
        if cancelled() {
            return None;
        }
        let Ok(Some(input)) = doc.captured().read_text(scan.max_file_bytes) else {
            answers.insert(doc.path(), Err(CoverageReason::SourceUnavailable));
            continue;
        };
        let text = input.as_ref();
        let Some(prepared) = scan.semantic_sites(doc, dependency_id, positions_per_file, |scan| {
            let tree = scan.semantic_tree(doc, &rules.grammar(), text)?;
            rules.sites(&tree, doc, text, names, positions_per_file, cancelled)
        }) else {
            if cancelled() {
                return None;
            }
            answers.insert(doc.path(), Err(CoverageReason::PartialSemanticAnalysis));
            continue;
        };
        if prepared.position_limited || !prepared.oversized.is_empty() {
            let coverage = coverage.entry(language(doc)).or_default();
            coverage.semantic_position_limited += usize::from(prepared.position_limited);
            coverage.semantic_span_limited += prepared.oversized.len();
        }
        answers.insert(
            doc.path(),
            Ok(FileAnswers {
                partial: prepared.partial,
                position_limited: prepared.position_limited,
                oversized: prepared.oversized.clone(),
                sites: Vec::with_capacity(prepared.sites.len()),
            }),
        );
        for site in prepared.sites.iter().cloned() {
            if site.directive.is_some() {
                rows[row].0.push((doc, site));
            } else {
                rows[row].1.push((doc, site));
            }
        }
    }

    Some(PreparedPage { rows, answers })
}

pub(super) fn resolve_page<'a>(
    snapshot: &'a Snapshot,
    groups: &[&'a [Arc<Document>]],
    resolver: &mut dyn SemanticResolver,
    coverage: &mut BTreeMap<&'a str, Coverage>,
    scan: &mut PageScan<'a, '_>,
    positions_per_file: usize,
    cancelled: &dyn Fn() -> bool,
) -> Option<PageAnswers<'a>> {
    let PreparedPage { rows, mut answers } = prepare_page(
        snapshot,
        groups,
        &|document| resolver.supports(document),
        coverage,
        scan,
        positions_per_file,
        cancelled,
    )?;
    if cancelled() {
        return None;
    }
    resolver.positions_selected(
        rows.iter()
            .map(|(directives, details)| directives.len() + details.len())
            .sum(),
    );
    resolver.prepare(&mut rows.iter().flat_map(|(directives, details)| {
        directives
            .iter()
            .chain(details)
            .map(|(doc, site)| (*doc, site.byte))
    }));
    let (directives, details): (Vec<_>, Vec<_>) = rows
        .into_iter()
        .map(|(mut directives, details)| {
            directives.sort_by_key(|(_, site)| site.directive.map(|(ordinary, _)| ordinary));
            (directives.into_iter(), details.into_iter())
        })
        .unzip();
    for (doc, site) in prefer_directives(round_robin(directives), round_robin(details)) {
        if cancelled() {
            return None;
        }
        if let Some(Ok(file)) = answers.get_mut(doc.path()) {
            let target = resolver.resolve(doc, site.byte);
            file.sites.push((site, target));
        }
    }
    for file in answers
        .values_mut()
        .filter_map(|answer| answer.as_mut().ok())
    {
        if cancelled() {
            return None;
        }
        file.sites.sort_unstable_by_key(|(site, _)| site.span.start);
    }
    Some(answers)
}

fn cargo_manifest<'a>(snapshot: &'a Snapshot, source: &str) -> Option<&'a Document> {
    let mut directory = source.rsplit_once('/').map_or("", |(parent, _)| parent);
    for _ in 0..64 {
        let manifest = if directory.is_empty() {
            "Cargo.toml".into()
        } else {
            format!("{directory}/Cargo.toml")
        };
        if let Some(doc) = snapshot.file_by_path(&manifest) {
            return Some(doc);
        }
        if directory.is_empty() {
            break;
        }
        directory = directory.rsplit_once('/').map_or("", |(parent, _)| parent);
    }
    None
}

fn local_crate_dependencies<'a>(
    snapshot: &'a Snapshot,
    manifest: &'a Document,
    scan: &mut PageScan<'a, '_>,
) -> Option<(BTreeSet<String>, ContentId)> {
    let paths = match scan.manifest(snapshot, manifest) {
        Some(Ok(parsed)) => parsed.paths.as_slice(),
        Some(Err(CoverageReason::SourceUnavailable)) => return None,
        _ => &[],
    };
    let names: BTreeSet<_> = paths
        .iter()
        .filter(|path| path.target.is_some())
        .map(|path| path.name.replace('-', "_"))
        .collect();
    let parts: Vec<_> = names.iter().map(|name| name.as_bytes()).collect();
    let id = ContentId::derive(&parts);
    Some((names, id))
}

fn prefer_directives<T>(
    mut directives: impl Iterator<Item = T>,
    mut details: impl Iterator<Item = T>,
) -> impl Iterator<Item = T> {
    let mut turn = 0;
    std::iter::from_fn(move || {
        let item = if turn == DIRECTIVE_BURST {
            details.next().or_else(|| directives.next())
        } else {
            directives.next().or_else(|| details.next())
        };
        turn = (turn + 1) % (DIRECTIVE_BURST + 1);
        item
    })
}

fn round_robin<T>(rows: Vec<impl Iterator<Item = T>>) -> impl Iterator<Item = T> {
    let mut queue = VecDeque::from(rows);
    std::iter::from_fn(move || {
        while let Some(mut row) = queue.pop_front() {
            if let Some(next) = row.next() {
                queue.push_back(row);
                return Some(next);
            }
        }
        None
    })
}
