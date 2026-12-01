use super::Kind;
use crate::model::Document;
use std::ops::Range;
use tree_sitter::{Language, Node, Parser};

pub(super) const PER_FILE: usize = 24;

#[derive(Clone, Copy)]
pub(super) enum LanguageRules {
    Java,
    CSharp,
}

impl LanguageRules {
    pub(super) fn for_document(document: &Document) -> Option<Self> {
        match document.classification().assigned_language()? {
            "java" => Some(Self::Java),
            "csharp" => Some(Self::CSharp),
            _ => None,
        }
    }

    fn grammar(self) -> Language {
        match self {
            Self::Java => tree_sitter_java::LANGUAGE.into(),
            Self::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
        }
    }

    fn type_anchor(self, node: Node<'_>) -> Option<Node<'_>> {
        match self {
            Self::Java => java_type(node),
            Self::CSharp => csharp_type(node),
        }
    }

    pub(super) fn sites(
        self,
        parser: &mut Parser,
        doc: &Document,
        text: &str,
    ) -> Option<(Vec<Site>, bool)> {
        parser.set_language(&self.grammar()).ok()?;
        let tree = parser.parse(text, None)?;
        let (type_kind, call_kind) = match self {
            Self::Java => (Kind::JavaType, Kind::JavaCall),
            Self::CSharp => (Kind::CSharpType, Kind::CSharpCall),
        };
        let mut partial = tree.root_node().has_error();
        let mut calls = Vec::new();
        if let Some(facts) = doc
            .analyses()
            .iter()
            .find_map(|analysis| analysis.calls.as_ref())
        {
            for site in &facts.sites {
                if let Some(span) = site.name_span.clone()
                    && text.get(span.clone()).is_some_and(|name| !name.is_empty())
                {
                    calls.push(Site {
                        span,
                        kind: call_kind,
                    });
                }
            }
            partial |= facts.omitted > 0;
        } else {
            partial = true;
        }
        calls.sort_unstable_by_key(Site::position);
        let mut sites = Vec::new();
        let mut cursor = tree.walk();
        let mut complete = false;
        loop {
            if let Some(node) = self.type_anchor(cursor.node())
                && !node.is_missing()
                && !node.has_error()
                && node.byte_range().len() <= 512
                && node.start_byte() < node.end_byte()
            {
                let site = Site {
                    span: node.byte_range(),
                    kind: type_kind,
                };
                if calls
                    .binary_search_by_key(&site.position(), Site::position)
                    .is_err()
                {
                    sites.push(site);
                }
                if sites.len() > PER_FILE {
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
        // Interleave type and call queries so a long signature or body cannot consume both allowances.
        let mut selected = Vec::new();
        let mut types = sites.into_iter();
        let mut calls = calls.into_iter();
        loop {
            let type_site = types.next();
            let call = calls.next();
            if type_site.is_none() && call.is_none() {
                break;
            }
            for site in type_site.into_iter().chain(call) {
                if !selected.iter().any(|seen: &Site| seen.span == site.span) {
                    selected.push(site);
                }
            }
            if selected.len() > PER_FILE {
                break;
            }
        }
        partial |= !complete || selected.len() > PER_FILE;
        selected.truncate(PER_FILE);
        selected.sort_unstable_by_key(|site| site.span.start);
        Some((selected, partial))
    }
}

pub(super) struct Site {
    pub(super) span: Range<usize>,
    pub(super) kind: Kind,
}

impl Site {
    fn position(&self) -> (usize, usize) {
        (self.span.start, self.span.end)
    }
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
