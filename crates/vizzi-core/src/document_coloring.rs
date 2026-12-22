//! On-demand styling of captured configuration and documentation files.

use crate::{
    coloring::{Coloring, INDEX_BYTES, Style},
    model::{CapturedSource, ContextId, SourceEncoding, SourceReadError},
    policy::DocumentFormat,
};
use jsonc_parser::{Scanner, ScannerOptions, errors::ParseErrorKind, tokens::Token};
use pulldown_cmark::{Event as MarkdownEvent, Options, Parser, Tag};
use std::{ops::Range, sync::OnceLock};
use toml_parser::{
    Source,
    decoder::ScalarKind,
    parser::{Event, EventKind, RecursionGuard, parse_document},
};

const MAX_COLORING_INPUT: usize = 1024 * 1024;
const MAX_TOML_DEPTH: u32 = 80;

#[derive(Debug)]
pub(crate) struct DocumentColoring {
    format: DocumentFormat,
    index: OnceLock<DocumentStyles>,
}

#[derive(Debug)]
pub(crate) struct DocumentStyles {
    pub coloring: Coloring,
    pub reflow: Option<DocumentReflow>,
}

#[derive(Debug)]
pub(crate) enum DocumentReflow {
    Config,
    Markdown(Coloring),
}

impl DocumentColoring {
    pub(crate) fn fingerprint() -> &'static ContextId {
        static FINGERPRINT: OnceLock<ContextId> = OnceLock::new();
        FINGERPRINT.get_or_init(|| {
            ContextId::derive(&[
                b"document-coloring-v1",
                include_bytes!("document_coloring.rs"),
                include_bytes!("coloring.rs"),
                include_bytes!("../../../Cargo.lock"),
            ])
        })
    }

    pub(crate) fn for_path(path: &str) -> Option<Self> {
        Some(Self {
            format: DocumentFormat::from_path(path)?,
            index: OnceLock::new(),
        })
    }

    pub(crate) fn index(&self, source: &CapturedSource) -> Option<&DocumentStyles> {
        if let Some(index) = self.index.get() {
            return Some(index);
        }
        if source.encoding() != SourceEncoding::Utf8 {
            return None;
        }
        match source.read_text(MAX_COLORING_INPUT) {
            Ok(Some(text)) => Some(self.index.get_or_init(|| match self.format {
                DocumentFormat::Yaml => yaml_styles(&text),
                DocumentFormat::Toml => toml_styles(&text),
                DocumentFormat::Markdown => markdown_styles(&text),
                DocumentFormat::Json => json_styles(&text),
            })),
            Err(SourceReadError::Capacity) => Some(self.index.get_or_init(|| DocumentStyles {
                coloring: Coloring::limited(),
                reflow: None,
            })),
            _ => None,
        }
    }
}

fn yaml_styles(text: &str) -> DocumentStyles {
    let mut parser = tree_sitter::Parser::new();
    let Some(tree) = parser
        .set_language(&tree_sitter_yaml::LANGUAGE.into())
        .ok()
        .and_then(|()| parser.parse(text, None))
    else {
        return DocumentStyles {
            coloring: Coloring::limited(),
            reflow: None,
        };
    };
    // Walk iteratively and consume whole scalars. Their contents can look
    // like flow collections or mapping keys, especially in shell scripts.
    let mut cursor = tree.walk();
    let mut done = false;
    let spans = std::iter::from_fn(|| {
        while !done {
            let node = cursor.node();
            let style = match node.kind() {
                "flow_node"
                    if cursor.field_name() == Some("key")
                        && node.named_child(0).is_some_and(|n| {
                            matches!(
                                n.kind(),
                                "plain_scalar" | "single_quote_scalar" | "double_quote_scalar"
                            )
                        }) =>
                {
                    Some(Style::Attribute)
                }
                "string_scalar"
                | "single_quote_scalar"
                | "double_quote_scalar"
                | "block_scalar" => Some(Style::String),
                "integer_scalar" | "float_scalar" => Some(Style::Number),
                "boolean_scalar" | "null_scalar" => Some(Style::Constant),
                "anchor" | "alias" | "tag" => Some(Style::Type),
                "comment" => Some(Style::Comment),
                _ => None,
            };
            if style.is_none() && cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    done = true;
                    break;
                }
            }
            if let Some(kind) = style {
                return Some((node.byte_range(), kind));
            }
        }
        None
    });
    DocumentStyles {
        coloring: Coloring::from_spans(spans, INDEX_BYTES),
        reflow: (!tree.root_node().has_error()).then_some(DocumentReflow::Config),
    }
}

fn toml_styles(text: &str) -> DocumentStyles {
    let source = Source::new(text);
    let tokens = source.lex().into_vec();
    let mut spans = Vec::new();
    let mut in_table_header = false;
    let mut depth = 0;
    let mut depth_exhausted = false;
    let mut scalar_error = None;
    let mut receive = |event: Event| {
        use EventKind::*;
        let style = match event.kind() {
            StdTableOpen | ArrayTableOpen => {
                in_table_header = true;
                Style::Type
            }
            StdTableClose | ArrayTableClose => {
                in_table_header = false;
                Style::Type
            }
            SimpleKey | KeySep if in_table_header => Style::Type,
            SimpleKey | KeySep => Style::Attribute,
            ArrayOpen | InlineTableOpen => {
                depth += 1;
                // The guard forwards each open before deciding whether to enter it.
                depth_exhausted |= depth > i64::from(MAX_TOML_DEPTH) && !event.span().is_empty();
                return;
            }
            ArrayClose | InlineTableClose => {
                depth -= 1;
                return;
            }
            Comment => Style::Comment,
            Scalar if event.encoding().is_some() => Style::String,
            Scalar => {
                let Some(raw) = source.get(event) else { return };
                match raw.decode_scalar(&mut (), &mut scalar_error) {
                    ScalarKind::Boolean(_) | ScalarKind::DateTime => Style::Constant,
                    ScalarKind::Float | ScalarKind::Integer(_) => Style::Number,
                    ScalarKind::String => return,
                }
            }
            Newline => {
                in_table_header = false;
                return;
            }
            _ => return,
        };
        let span = event.span();
        spans.push((span.start()..span.end(), style));
    };
    let mut guard = RecursionGuard::new(&mut receive, MAX_TOML_DEPTH);
    let mut parse_error = None;
    parse_document(&tokens, &mut guard, &mut parse_error);
    let coloring = if depth_exhausted {
        Coloring::limited()
    } else {
        Coloring::from_spans(spans, INDEX_BYTES)
    };
    DocumentStyles {
        coloring,
        reflow: (parse_error.is_none() && scalar_error.is_none()).then_some(DocumentReflow::Config),
    }
}

fn markdown_styles(text: &str) -> DocumentStyles {
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    let parser = Parser::new_ext(text, options);
    let mut ranges = Vec::<Range<usize>>::new();
    let mut protection_limited = false;
    let mut protect = |range| {
        if ranges.len() < INDEX_BYTES / size_of::<Range<usize>>() {
            ranges.push(range);
        } else {
            protection_limited = true;
        }
    };
    for (_, definition) in parser.reference_definitions().iter() {
        protect(definition.span.clone());
    }
    let spans = parser.into_offset_iter().filter_map(|(event, mut range)| {
        use MarkdownEvent::*;
        let style = match event {
            Start(Tag::Heading { .. }) | Rule => Style::Keyword,
            Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough) | TaskListMarker(_) => {
                Style::Attribute
            }
            Start(Tag::Link { .. } | Tag::Image { .. }) => {
                protect(range.clone());
                Style::Function
            }
            Start(Tag::CodeBlock(_)) => {
                protect(physical_rows(text, &range));
                Style::String
            }
            Code(_) => {
                protect(range.clone());
                Style::String
            }
            Start(Tag::Table(_)) => {
                protect(physical_rows(text, &range));
                return None;
            }
            Html(_) => {
                protect(range);
                return None;
            }
            Start(Tag::HtmlBlock) | InlineHtml(_) => {
                protect(range.clone());
                let body = text.get(range.clone())?.strip_prefix("<!--")?;
                if let Some(end) = body.find("-->") {
                    range.end = range.start + "<!--".len() + end + "-->".len();
                }
                Style::Comment
            }
            _ => return None,
        };
        Some((range, style))
    });
    let coloring = Coloring::from_spans(spans, INDEX_BYTES);
    let reflow = (coloring.available() && !protection_limited).then(|| {
        ranges.sort_unstable_by_key(|range| range.start);
        ranges.dedup_by(|next, current| {
            if next.start <= current.end {
                current.end = current.end.max(next.end);
                true
            } else {
                false
            }
        });
        let spans = ranges.into_iter().map(|range| (range, Style::String));
        DocumentReflow::Markdown(Coloring::from_spans(spans, INDEX_BYTES))
    });
    DocumentStyles { coloring, reflow }
}

fn physical_rows(text: &str, range: &Range<usize>) -> Range<usize> {
    let start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let end = if text[..range.end].ends_with('\n') {
        range.end
    } else {
        text[range.end..]
            .find('\n')
            .map_or(text.len(), |i| range.end + i)
    };
    start..end
}

fn json_styles(text: &str) -> DocumentStyles {
    let content = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut offset = text.len() - content.len();
    let options = ScannerOptions::default();
    let mut scanner = Scanner::new(content, &options);
    let mut complete = false;
    let mut recovered = false;
    let tokens = std::iter::from_fn(|| match scanner.scan() {
        Ok(Some(token)) => {
            let range = offset + scanner.token_start()..offset + scanner.token_end();
            Some((range, token))
        }
        Ok(None) => {
            complete = true;
            None
        }
        Err(error) if matches!(error.kind(), ParseErrorKind::String(_)) => {
            recovered = true;
            let start = offset + scanner.token_start();
            let end = start + json_string_len(&text[start..])?;
            scanner = Scanner::new(&text[end..], &options);
            offset = end;
            Some((start..end, Token::String(text[start + 1..end - 1].into())))
        }
        Err(_) => None,
    });
    let spans = tokens.filter_map(|(range, token)| {
        let style = match token {
            Token::String(_) if json_colon_follows(&text[range.end..], &options) => {
                Style::Attribute
            }
            Token::String(_) => Style::String,
            Token::Number(_) => Style::Number,
            Token::Boolean(_) | Token::Null => Style::Constant,
            Token::CommentLine(_) | Token::CommentBlock(_) => Style::Comment,
            _ => return None,
        };
        Some((range, style))
    });
    let coloring = Coloring::from_spans(spans, INDEX_BYTES);
    DocumentStyles {
        coloring,
        reflow: (complete && !recovered).then_some(DocumentReflow::Config),
    }
}

fn json_string_len(text: &str) -> Option<usize> {
    let mut bytes = text.bytes().enumerate();
    let (_, quote) = bytes.next()?;
    while let Some((index, byte)) = bytes.next() {
        match byte {
            b'\\' => {
                bytes.next();
            }
            b'\r' | b'\n' => return None,
            _ if byte == quote => return Some(index + 1),
            _ => {}
        }
    }
    None
}

fn json_colon_follows(text: &str, options: &ScannerOptions) -> bool {
    let mut scanner = Scanner::new(text, options);
    while let Ok(Some(token)) = scanner.scan() {
        match token {
            Token::CommentLine(_) | Token::CommentBlock(_) => continue,
            _ => return matches!(token, Token::Colon),
        }
    }
    false
}
