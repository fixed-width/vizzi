use super::{Kind, references::Rules};
use crate::model::Document;
use std::{collections::BTreeSet, ops::Range};
use tree_sitter::{Language, Node, Parser};

pub(super) const PER_FILE: usize = 24;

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

    fn grammar(self) -> Language {
        match self {
            Self::Java => tree_sitter_java::LANGUAGE.into(),
            Self::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
            Self::Other(rules) => rules.grammar(),
        }
    }

    fn anchor(self, node: Node<'_>, text: &str) -> Option<Site> {
        match self {
            Self::Java => Site::syntax(java_type(node)?, Kind::JavaType),
            Self::CSharp => Site::syntax(csharp_type(node)?, Kind::CSharpType),
            Self::Other(rules) if !node.has_error() => other_anchor(rules, node, text),
            Self::Other(_) => None,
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
                if let Some(span) = site.name_span.clone()
                    && text.get(span.clone()).is_some_and(|name| !name.is_empty())
                {
                    calls.push(Site {
                        byte: span.start,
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
        let mut import_methods = BTreeSet::new();
        let mut cursor = tree.walk();
        let mut complete = false;
        loop {
            let node = cursor.node();
            if let Some(site) = self.anchor(node, text)
                && site.span.len() <= 512
                && site.span.start < site.span.end
                && calls
                    .binary_search_by_key(&site.position(), Site::position)
                    .is_err()
            {
                if matches!(self, Self::Other(Rules::Ruby))
                    && site.kind == Kind::ResolvedImport
                    && let Some(method) = node.child_by_field_name("method")
                {
                    import_methods.insert((method.start_byte(), method.end_byte()));
                }
                sites.push(site);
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
        // Interleave declaration and call queries so a long import list or body cannot consume both allowances.
        let mut selected = Vec::new();
        let mut types = sites.into_iter();
        let mut calls = calls
            .into_iter()
            .filter(|site| !import_methods.contains(&site.position()));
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
    pub(super) byte: usize,
    pub(super) span: Range<usize>,
    pub(super) kind: Kind,
}

impl Site {
    fn syntax(node: Node<'_>, kind: Kind) -> Option<Self> {
        (!node.is_missing() && !node.has_error()).then(|| Self {
            byte: node.start_byte(),
            span: node.byte_range(),
            kind,
        })
    }

    fn position(&self) -> (usize, usize) {
        (self.span.start, self.span.end)
    }
}

fn other_anchor(rules: Rules, node: Node<'_>, text: &str) -> Option<Site> {
    if let Some(reference) = rules.reference(node, text) {
        let kind = match reference.kind {
            Kind::EcmaImport | Kind::EcmaExport | Kind::RubyRelative => Some(Kind::ResolvedImport),
            Kind::QuotedInclude => Some(Kind::ResolvedInclude),
            _ => None,
        };
        if let Some(kind) = kind
            && reference.spelling.starts_with(['"', '\'', '<'])
            && reference.span.len() > 2
            && (!matches!(rules, Rules::Ruby)
                || !["#{", "#@", "#$"]
                    .iter()
                    .any(|pattern| reference.spelling.contains(pattern)))
        {
            return Some(Site {
                byte: reference.span.start + 1,
                span: reference.span,
                kind,
            });
        }
    }

    match rules {
        Rules::Rust => rust_import(node).or_else(|| named_type(node)),
        Rules::Python => python_import(node),
        Rules::Ruby => ruby_constant(node).or_else(|| ruby_require(node, text)),
        Rules::C | Rules::Cpp | Rules::TypeScript | Rules::Tsx => named_type(node),
        Rules::JavaScript => None,
    }
}

fn rust_import(node: Node<'_>) -> Option<Site> {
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
    Site::syntax(name, Kind::ResolvedImport)
}

fn python_import(node: Node<'_>) -> Option<Site> {
    let parent = node.parent()?;
    if !matches!(
        parent.kind(),
        "import_statement" | "import_from_statement" | "aliased_import"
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
