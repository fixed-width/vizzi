use super::Kind;
use crate::{
    model::{Document, Snapshot},
    modules,
    syntax::Checkpoints,
};
use serde::{Deserialize, Serialize};
use std::ops::{ControlFlow, Range};
use tree_sitter::{Language, Node, ParseOptions, ParseState, Parser, Tree};

const MAX_REFERENCE_BYTES: usize = 512;
pub(super) const MAX_REFERENCES: usize = 128;

/// Checks ECMAScript paths, returning false for external inputs or a cancelled check.
pub fn ecmascript_paths_stay_in_capture(
    doc: &Document,
    text: &str,
    cancelled: &dyn Fn() -> bool,
) -> bool {
    if cancelled() {
        return false;
    }
    let Some(rules @ (Rules::JavaScript | Rules::TypeScript | Rules::Tsx)) = doc
        .classification()
        .assigned_language()
        .and_then(Rules::for_language)
    else {
        return false;
    };
    let mut parser = Parser::new();
    if parser.set_language(&rules.grammar()).is_err() {
        return false;
    }
    let mut progress = |_: &ParseState| {
        if cancelled() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let Some(tree) = parser.parse_with_options(
        &mut |offset, _| text.as_bytes().get(offset..).unwrap_or_default(),
        None,
        Some(ParseOptions::new().progress_callback(&mut progress)),
    ) else {
        return false;
    };
    if tree.root_node().has_error() {
        return false;
    }
    let depth = doc.path().bytes().filter(|byte| *byte == b'/').count();
    let mut cursor = tree.walk();
    let mut checkpoints = Checkpoints::new(cancelled);
    loop {
        if checkpoints.poll() {
            return false;
        }
        let node = cursor.node();
        let valid = match node.kind() {
            "string" | "template_string" => text
                .get(node.start_byte() + 1..node.end_byte() - 1)
                .is_some_and(|value| local_ecmascript_path(value, depth)),
            "comment" => text.get(node.byte_range()).is_some_and(|value| {
                !value.starts_with("///")
                    && !value.contains("import")
                    && !value.contains("sourceMappingURL")
            }),
            _ => true,
        };
        if !valid {
            return false;
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return !cancelled();
            }
        }
    }
}

fn local_ecmascript_path(value: &str, mut depth: usize) -> bool {
    if value.contains(['\\', ':']) || value.starts_with('/') {
        return false;
    }
    if !value.starts_with("./") && !value.starts_with("../") {
        return !value.split('/').any(|part| part == "..");
    }
    for part in value.split('/') {
        match part {
            ".." if depth == 0 => return false,
            ".." => depth -= 1,
            "." | "" => {}
            _ => depth += 1,
        }
    }
    true
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(super) enum Rules {
    C,
    Cpp,
    JavaScript,
    TypeScript,
    Tsx,
    Python,
    Ruby,
    Rust,
}

impl Rules {
    pub(super) fn for_language(language: &str) -> Option<Self> {
        Some(match language {
            "c" => Self::C,
            "cpp" => Self::Cpp,
            "javascript" => Self::JavaScript,
            "typescript" => Self::TypeScript,
            "tsx" => Self::Tsx,
            "python" => Self::Python,
            "ruby" => Self::Ruby,
            "rust" => Self::Rust,
            _ => return None,
        })
    }

    pub(super) fn grammar(self) -> Language {
        match self {
            Self::C => tree_sitter_c::LANGUAGE,
            Self::Cpp => tree_sitter_cpp::LANGUAGE,
            Self::JavaScript => tree_sitter_javascript::LANGUAGE,
            Self::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
            Self::Tsx => tree_sitter_typescript::LANGUAGE_TSX,
            Self::Python => tree_sitter_python::LANGUAGE,
            Self::Ruby => tree_sitter_ruby::LANGUAGE,
            Self::Rust => tree_sitter_rust::LANGUAGE,
        }
        .into()
    }

    pub(super) fn reference(self, node: Node<'_>, text: &str) -> Option<Reference> {
        let child = |field| node.child_by_field_name(field);
        let (kind, anchor) = match (self, node.kind()) {
            (Self::C | Self::Cpp, "preproc_include") => (Kind::QuotedInclude, child("path")),
            (Self::JavaScript | Self::TypeScript | Self::Tsx, "import_statement") => {
                let source = child("source").or_else(|| {
                    node.named_children(&mut node.walk())
                        .find(|child| child.kind() == "import_require_clause")?
                        .child_by_field_name("source")
                });
                (Kind::EcmaImport, source)
            }
            (Self::JavaScript | Self::TypeScript | Self::Tsx, "export_statement") => {
                (Kind::EcmaExport, Some(child("source")?))
            }
            (Self::Python, "import_from_statement") => (Kind::PythonRelative, child("module_name")),
            (Self::Python, "import_statement" | "future_import_statement") => {
                (Kind::PythonRelative, None)
            }
            (Self::Ruby, "call")
                if child("receiver").is_none()
                    && child("method").and_then(|n| text.get(n.byte_range()))
                        == Some("require_relative") =>
            {
                let anchor = child("arguments").and_then(|n| {
                    let mut cursor = n.walk();
                    let mut args = n.named_children(&mut cursor).filter(|n| !n.is_extra());
                    let arg = args.next()?;
                    (arg.kind() == "string" && args.next().is_none()).then_some(arg)
                });
                (Kind::RubyRelative, anchor)
            }
            (Self::Rust, "mod_item") if child("body").is_none() && at_rust_file_scope(node) => {
                (Kind::RustModule, child("name"))
            }
            (Self::Rust, "macro_invocation")
                if at_rust_file_scope(node)
                    && child("macro").and_then(|n| text.get(n.byte_range())) == Some("include") =>
            {
                let anchor = node
                    .named_children(&mut node.walk())
                    .find(|n| n.kind() == "token_tree");
                (Kind::RustInclude, anchor)
            }
            _ => return None,
        };
        let spelling = anchor
            .filter(|n| !n.is_missing() && !n.has_error() && !node.has_error())
            .and_then(|n| text.get(n.byte_range()))
            .filter(|s| s.len() <= MAX_REFERENCE_BYTES);
        let target = spelling.and_then(|spelling| match kind {
            Kind::QuotedInclude => simple_literal(spelling, &['"']).map(|_| Target::Quoted),
            Kind::EcmaImport | Kind::EcmaExport => simple_literal(spelling, &['"', '\''])
                .filter(|s| {
                    (s.starts_with("./") || s.starts_with("../")) && !s.contains(['?', '#', '%'])
                })
                .map(|_| Target::Quoted),
            Kind::PythonRelative => spelling.starts_with('.').then_some(Target::Python),
            Kind::RubyRelative => simple_literal(spelling, &['"', '\''])
                .filter(|s| !s.contains("#{") && !s.contains("#@") && !s.contains("#$"))
                .map(|_| Target::Ruby),
            Kind::RustInclude => rust_include(spelling).map(|path| Target::Decoded(path.into())),
            Kind::RustModule => match rust_path_attribute(node, text)? {
                Some(path) => Some(Target::Decoded(path.into())),
                None => Some(Target::RustModule),
            },
            Kind::JavaType
            | Kind::JavaCall
            | Kind::CSharpType
            | Kind::CSharpCall
            | Kind::ResolvedCall
            | Kind::ResolvedImport
            | Kind::ResolvedInclude
            | Kind::ResolvedType
            | Kind::CargoPath => None,
        });
        Some(Reference {
            kind,
            span: anchor.unwrap_or(node).byte_range(),
            spelled: spelling.is_some(),
            target,
        })
    }

    pub(super) fn scan(
        self,
        tree: &Tree,
        text: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<WrittenReferences> {
        let mut checkpoints = Checkpoints::new(cancelled);
        let mut cursor = tree.walk();
        let mut references = Vec::new();
        let truncated = 'walk: loop {
            if checkpoints.poll() {
                return None;
            }
            if let Some(reference) = self.reference(cursor.node(), text) {
                if references.len() == MAX_REFERENCES {
                    break true;
                }
                references.push(reference);
            }
            if cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    break 'walk false;
                }
            }
        };
        (!cancelled()).then(|| WrittenReferences {
            items: references.into_boxed_slice(),
            truncated,
            recovered: tree.root_node().has_error(),
        })
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct WrittenReferences {
    pub(super) items: Box<[Reference]>,
    pub(super) truncated: bool,
    pub(super) recovered: bool,
}

impl WrittenReferences {
    pub(super) fn bytes(&self) -> usize {
        size_of::<Self>()
            + size_of_val(&*self.items)
            + self
                .items
                .iter()
                .map(|reference| match &reference.target {
                    Some(Target::Decoded(path)) => path.len(),
                    _ => 0,
                })
                .sum::<usize>()
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct Reference {
    pub(super) kind: Kind,
    pub(super) span: Range<usize>,
    spelled: bool,
    target: Option<Target>,
}

#[derive(Serialize, Deserialize)]
enum Target {
    Quoted,
    Decoded(Box<str>),
    Python,
    Ruby,
    RustModule,
}

pub(super) enum TargetMatch<'a> {
    Matched(&'a str),
    Missing,
    Ambiguous,
}

impl Reference {
    pub(super) fn spelling<'a>(&self, text: &'a str) -> &'a str {
        if self.spelled {
            text.get(self.span.clone()).unwrap_or_default()
        } else {
            ""
        }
    }

    pub(super) fn captured_target<'a>(
        &self,
        snapshot: &'a Snapshot,
        source: &str,
        text: &str,
    ) -> TargetMatch<'a> {
        let Some(candidates) = self.candidate_paths(snapshot, source, text) else {
            return TargetMatch::Missing;
        };
        let mut found = candidates
            .iter()
            .filter_map(|path| snapshot.file_by_path(path));
        match (found.next(), found.next()) {
            (Some(target), None) => TargetMatch::Matched(target.path()),
            (Some(_), Some(_)) => TargetMatch::Ambiguous,
            _ => TargetMatch::Missing,
        }
    }

    fn candidate_paths(
        &self,
        snapshot: &Snapshot,
        source: &str,
        text: &str,
    ) -> Option<Vec<String>> {
        let parent = parent(source);
        Some(match self.target.as_ref()? {
            Target::Quoted => vec![local_path(parent, unquote(self.spelling(text))?)?],
            Target::Decoded(path) => vec![local_path(parent, path)?],
            Target::Ruby => {
                let path = local_path(parent, unquote(self.spelling(text))?)?;
                vec![if path.ends_with(".rb") {
                    path
                } else {
                    format!("{path}.rb")
                }]
            }
            Target::Python => python_paths(snapshot, parent, self.spelling(text))?,
            Target::RustModule => {
                let spelling = self.spelling(text);
                let name = spelling.strip_prefix("r#").unwrap_or(spelling);
                let mut candidates = vec![
                    local_path(parent, &format!("{name}.rs"))?,
                    local_path(parent, &format!("{name}/mod.rs"))?,
                ];
                if !source.ends_with("/mod.rs")
                    && source != "mod.rs"
                    && let Some(stem) = source.strip_suffix(".rs")
                {
                    candidates.push(local_path(stem, &format!("{name}.rs"))?);
                    candidates.push(local_path(stem, &format!("{name}/mod.rs"))?);
                }
                candidates
            }
        })
    }
}

fn unquote(text: &str) -> Option<&str> {
    text.get(1..text.len().checked_sub(1)?)
}

fn simple_literal<'a>(text: &'a str, delimiters: &[char]) -> Option<&'a str> {
    let quote = text.chars().next().filter(|q| delimiters.contains(q))?;
    let body = text.strip_prefix(quote)?.strip_suffix(quote)?;
    (!body.is_empty() && !body.contains(['\\', quote]) && !body.chars().any(char::is_control))
        .then_some(body)
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(p, _)| p)
}

fn local_path(directory: &str, written: &str) -> Option<String> {
    if written.is_empty() || written.ends_with('/') || written.chars().any(char::is_control) {
        return None;
    }
    modules::join(directory, written)
}

fn python_paths(snapshot: &Snapshot, mut directory: &str, name: &str) -> Option<Vec<String>> {
    let levels = name.bytes().take_while(|&b| b == b'.').count();
    let mut names = name.get(levels..)?.split('.').peekable();
    for level in 0..levels {
        snapshot.file_by_path(&local_path(directory, "__init__.py")?)?;
        if level + 1 < levels {
            if directory.is_empty() {
                return None;
            }
            directory = parent(directory);
        }
    }
    let mut path = directory.to_owned();
    while let Some(name) = names.next() {
        if name.is_empty() || name.contains(['/', '\\']) {
            return None;
        }
        path = local_path(&path, name)?;
        if names.peek().is_some() {
            snapshot.file_by_path(&local_path(&path, "__init__.py")?)?;
        }
    }
    Some(vec![
        format!("{path}.py"),
        local_path(&path, "__init__.py")?,
    ])
}

fn at_rust_file_scope(node: Node<'_>) -> bool {
    let parent = node.parent().filter(|n| n.kind() == "expression_statement");
    parent
        .unwrap_or(node)
        .parent()
        .is_some_and(|n| n.kind() == "source_file")
}

fn rust_path_attribute(node: Node<'_>, text: &str) -> Option<Option<String>> {
    let owner = node
        .parent()
        .filter(|n| n.kind() == "expression_statement")
        .unwrap_or(node);
    let mut attrs = Vec::new();
    let mut prior = owner.prev_named_sibling();
    while let Some(n) = prior {
        match n.kind() {
            "attribute_item" => {
                if attrs.len() == 32 || n.byte_range().len() > MAX_REFERENCE_BYTES {
                    return None;
                }
                attrs.push(n);
            }
            "line_comment" | "block_comment" => {}
            _ => break,
        }
        prior = n.prev_named_sibling();
    }
    modules::attribute_path(&attrs, text)
}

fn rust_include(text: &str) -> Option<String> {
    let end = match text.as_bytes().first()? {
        b'(' => ')',
        b'[' => ']',
        b'{' => '}',
        _ => return None,
    };
    let inner = text.get(1..)?.strip_suffix(end)?.trim();
    modules::literal(inner.strip_suffix(',').unwrap_or(inner).trim_end())
}
