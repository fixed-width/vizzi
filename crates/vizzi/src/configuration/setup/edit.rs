//! Only native recommendations may become launch settings. A preview
//! contains the changes alone, never unrelated values from the user's file.
use super::{Choices, Report, providers::Status};
use crate::configuration::{Options, ProviderOverrides};
use toml_edit::{DocumentMut, Item, Table, Value};
use vizzi_core::policy::PolicyConfig;

fn child<'a>(parent: &'a mut Item, key: &str, implicit: bool) -> Result<&'a mut Item, String> {
    let mut table = Table::new();
    table.set_implicit(implicit);
    let new = if parent.is_inline_table() {
        toml_edit::value(toml_edit::InlineTable::new())
    } else {
        Item::Table(table)
    };
    Ok(parent
        .as_table_like_mut()
        .ok_or("Expected a table")?
        .entry(key)
        .or_insert(new))
}

fn update(
    doc: &mut DocumentMut,
    report: &Report,
    choices: &Choices,
    spool: Option<u64>,
) -> Result<(), String> {
    if report.create {
        doc["workspace"]["root"] = toml_edit::value(".");
    }
    if let Some(mib) = spool {
        let limits = child(doc.as_item_mut(), "limits", false)?
            .as_table_like_mut()
            .ok_or("Expected a limits table")?;
        if limits.contains_key("source-spool-mib") {
            return Err("A source spool setting already exists. Relaunch to load it.".into());
        }
        limits.insert("source-spool-mib", toml_edit::value(mib as i64));
    }
    if !choices.exclude.is_empty() {
        let source = child(doc.as_item_mut(), "source", false)?;
        let entries = source
            .as_table_like_mut()
            .ok_or("Expected a source table")?
            .entry("exclude")
            .or_insert(toml_edit::value(toml_edit::Array::new()))
            .as_array_mut()
            .ok_or("Expected a source.exclude array")?;
        for path in &choices.exclude {
            if !entries.iter().any(|v| v.as_str() == Some(path)) {
                entries.push(path.as_str());
            }
        }
    }
    for id in &choices.enable {
        let tool = report
            .providers
            .iter()
            .find(|p| p.id == id && p.status == Status::Available)
            .ok_or_else(|| {
                format!("Cannot enable {id:?}. Choose a detected, unconfigured provider.")
            })?;
        let parent = child(doc.as_item_mut(), "language-servers", true)?;
        let provider = child(parent, tool.id, false)?
            .as_table_like_mut()
            .ok_or("Expected a provider table")?;
        if provider.contains_key("executable") {
            return Err(format!(
                "{} is already configured. Relaunch to load its settings.",
                tool.id
            ));
        }
        provider.insert(
            "executable",
            Item::Value(Value::from(tool.command.as_str())),
        );
    }
    Ok(())
}

pub(super) fn changes(
    report: &Report,
    choices: &Choices,
    spool: Option<u64>,
) -> Result<String, String> {
    let mut doc = DocumentMut::new();
    update(&mut doc, report, choices, spool)?;
    Ok(doc.to_string())
}

pub(super) fn merge(
    text: &str,
    report: &Report,
    choices: &Choices,
    spool: Option<u64>,
    overrides: &ProviderOverrides,
) -> Result<(String, PolicyConfig), String> {
    let mut doc = text
        .parse::<DocumentMut>()
        .map_err(|_| "Cannot parse the current configuration.")?;
    update(&mut doc, report, choices, spool)?;
    let mut edited = doc.to_string();
    if text.contains("\r\n") {
        edited = edited.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    let mut options = toml::from_str::<Options>(&edited)
        .map_err(|_| "Could not preserve the configuration structure.")?;
    overrides.apply(&mut options.language_servers);
    options.language_servers.validate()?;
    Ok((edited, options.policy()?))
}
