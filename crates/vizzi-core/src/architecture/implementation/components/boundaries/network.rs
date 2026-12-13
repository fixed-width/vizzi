//! Match the address expression only. Neither URLs nor setting values leave the scan.
use super::{
    Lookup,
    syntax::{self, Invocation, part},
};
use crate::{
    service_map::operations::flow::{Address as Endpoint, Locals, direct, ruby_env_fetch},
    syntax::unparenthesized,
};
use tree_sitter::Node;
#[derive(Default)]
pub(super) struct Addresses<'s>(Locals<'s, Endpoint<'s>>);

impl<'s> Addresses<'s> {
    pub fn observe(&mut self, text: &'s str, node: Node<'_>) {
        self.0.observe(text, node, |_, n| direct(text, n), |_| None);
    }

    pub fn matches(
        &self,
        text: &str,
        call: &Invocation<'_, '_>,
        peers: &[Lookup],
    ) -> Option<Vec<usize>> {
        if ruby_env_fetch(text, call) {
            return None;
        }
        let channel = matches!(
            call.name,
            "Dial"
                | "DialContext"
                | "CreateChannel"
                | "insecure_channel"
                | "secure_channel"
                | "connect"
        );
        let mut url = if channel {
            *call.args.get(usize::from(call.name == "DialContext"))?
        } else if call.name == "fetch" {
            // Unlike operation pairing, address evidence needs no HTTP method.
            *call.args.first()?
        } else {
            syntax::request_url(text, call)?.1
        };
        if url.byte_range().len() > 2048 {
            return None;
        }
        if url.kind() == "argument" {
            url = url.named_child(0)?;
        }
        let (base, suffix) = syntax::url_parts(text, url)?;
        let base = unparenthesized(base);
        let mut endpoint = direct(text, base);
        if syntax::identifier(base) {
            let name = part(text, base);
            endpoint = self.0.get(name).copied().flatten();
        }
        if !suffix.is_empty() && !suffix.starts_with('/') {
            endpoint = None;
        }
        if matches!(endpoint, Some(Endpoint::Host(_, false))) && !channel {
            endpoint = None;
        }
        if endpoint.is_none()
            && !matches!(call.name, "fetch" | "NewRequest" | "NewRequestWithContext")
            && !syntax::literal(text, base)
                .is_some_and(|s| s.starts_with("http://") || s.starts_with("https://"))
        {
            return None;
        }
        Some(
            peers
                .iter()
                .enumerate()
                .filter_map(|(i, p)| match endpoint {
                    Some(Endpoint::Host(host, _)) if p.host == host => Some(i),
                    Some(Endpoint::Setting(key)) if p.setting == key => Some(i),
                    _ => None,
                })
                .collect(),
        )
    }
}
