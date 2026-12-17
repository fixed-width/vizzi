use super::{
    Choices, Endpoint, Project, Report,
    inventory::Inventory,
    providers::Status,
    resources::{Advice, Spool},
};
use crate::configuration::Origin;
use std::io::{self, IsTerminal, Write};

#[derive(Default)]
pub(crate) struct Init {
    json: bool,
    write: bool,
    choices: Choices,
}

impl Init {
    pub(crate) fn parse(
        &mut self,
        argument: &str,
        args: &mut impl Iterator<Item = String>,
    ) -> Result<bool, String> {
        match argument {
            "--json" => self.json = true,
            "--write" => self.write = true,
            "--use-source-spool" => self.choices.use_source_spool = true,
            "--exclude" | "--enable" => {
                let value = args
                    .next()
                    .ok_or_else(|| format!("{argument} needs a value"))?;
                if argument == "--exclude" {
                    self.choices.exclude.insert(value);
                } else {
                    self.choices.enable.insert(value);
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn interactive(&self) -> bool {
        !self.json && !self.write && io::stdin().is_terminal() && io::stdout().is_terminal()
    }

    pub(crate) fn run(mut self, project: Project, file: &Endpoint) -> Result<(), String> {
        let report = project
            .inspect(file, Choices::default(), &|| false)
            .map_err(|e| e.1)?;
        let interactive = self.interactive();
        if !self.json {
            show_inventory(&project, &report.inventory);
            choose(&report, &mut self.choices, interactive)?;
        }
        let mut preview = report.preview(&self.choices).map_err(|e| e.1)?;
        if !self.json {
            show_resources(&project, &preview.resources);
            if interactive
                && !self.choices.use_source_spool
                && preview.resources.spool == Spool::Recommended
                && report.blocked.is_none()
                && ask("Keep captured source on disk on the next launch?")?
            {
                self.choices.use_source_spool = true;
                preview = report.preview(&self.choices).map_err(|e| e.1)?;
            }
            println!(
                "\nSelected source after exclusions — {}, {} bytes",
                file_count(preview.files),
                preview.bytes
            );
            if let Some(path) = &report.destination {
                println!("Configuration destination {path:?}");
            }
            if let Some(issue) = &report.blocked {
                println!("Saving unavailable. {issue}");
            }
            if preview.toml.is_empty() {
                println!("No configuration changes selected.");
            } else {
                println!("\nProposed additions\n{}", preview.toml);
            }
            if !interactive && !self.write {
                println!("Preview only. Add --write to save the selected settings.");
            }
        }
        let save = self.write
            || (interactive
                && !preview.toml.is_empty()
                && report.blocked.is_none()
                && ask("Save these changes?")?);
        if save {
            report
                .save(file, &self.choices, &project)
                .map_err(|e| e.1)?;
            if !self.json {
                println!("Saved. Relaunch Vizzi to use the configuration.");
            }
        }
        if self.json {
            println!(
                "{}",
                serde_json::json!({
                    "launch":project,"inventory":report.inventory,"providers":report.providers,"preview":preview,
                    "destination":report.destination,"blocked":report.blocked,"saved":save,
                })
            );
        }
        Ok(())
    }
}

fn show_resources(project: &Project, advice: &Advice) {
    let origin = |value| match value {
        Origin::Automatic => "automatic",
        Origin::Config => "configuration file",
        Origin::CommandLine => "command line",
    };
    let mib = |bytes: Option<u64>| {
        bytes.map_or_else(
            || "unknown".into(),
            |v| format!("{} MiB", v / (1024 * 1024)),
        )
    };
    let cpus = advice
        .machine
        .cpus
        .map_or_else(|| "unknown".into(), |v| v.to_string());
    println!("\nProject resources after exclusions");
    println!(
        "Available CPUs {cpus}, workers {} ({})",
        project.workers,
        origin(project.workers_origin)
    );
    if let Some(workers) = advice.recommended_workers {
        println!("Suggested workers for the selected source — {workers}");
    }
    println!(
        "Available memory {}, free cache disk {}",
        mib(advice.available_bytes),
        mib(advice.machine.disk_bytes)
    );
    if let Some(bound) = advice.machine.constraint {
        println!(
            "Process group memory threshold {}, remaining {}",
            mib(Some(bound.limit_bytes)),
            mib(Some(bound.remaining_bytes))
        );
    }
    let limited = advice.inputs.over_input_limit;
    if limited > 0 {
        let verb = if limited == 1 { "exceeds" } else { "exceed" };
        println!(
            "{} {verb} the per-file analysis input allowance. Analysis can be deferred.",
            file_count(limited)
        );
    }
    println!(
        "{} bytes of source including metadata. {}",
        advice.inputs.source_bytes,
        advice.explanation()
    );
    if project.spool_origin != Origin::Automatic {
        println!(
            "Source spool {} MiB ({})",
            project.source_spool_mib,
            origin(project.spool_origin)
        );
    } else if let (Some(spool), Some(storage)) = (advice.spool_mib, advice.storage_mib) {
        println!(
            "Source spool {spool} MiB, up to {storage} MiB including staging. Pinned versions can fill the spool."
        );
        if matches!(advice.spool, Spool::Optional | Spool::Recommended) {
            println!("Select with --use-source-spool. This does not cap memory.");
        }
    }
}

fn show_inventory(project: &Project, data: &Inventory) {
    println!("Project setup for {:?}", project.root);
    if let Some((path, reason)) = &project.skipped {
        println!("Skipped {path:?} ({reason})");
    } else if let Some(path) = &project.selected {
        println!("Loaded {path:?}");
    } else {
        println!("Using launch defaults and command-line options.");
    }

    println!(
        "\nSelected source — {}, {} bytes (other browsing inputs — {})",
        file_count(data.size.files),
        data.size.bytes,
        data.browse_only.files
    );
    for (name, counts) in &data.languages {
        println!(
            "  {name:<18} {:>16}  {:>12} bytes",
            file_count(counts.files),
            counts.bytes
        );
    }
    if data.denied.count > 0 {
        println!(
            "Partial inventory. Access denied {} times, including {:?}",
            data.denied.count, data.denied.paths
        );
    }
    if !data.largest.is_empty() {
        println!("\nLargest top-level folders");
        for dir in &data.largest {
            println!(
                "  {:?}  {}  {} bytes",
                dir.path,
                file_count(dir.size.files),
                dir.size.bytes
            );
        }
    }
    println!(
        "\nWorkers — {}. {:?} dependency scan, {} KiB per file",
        project.workers, project.matrix.scan, project.matrix.max_file_kib
    );
    let positions = project.matrix.semantic_positions_per_file.map_or_else(
        || match project.matrix.scan {
            vizzi_core::dependency_matrix::ScanMode::Project => "all available".into(),
            vizzi_core::dependency_matrix::ScanMode::Page => "256 (page default)".into(),
        },
        |count| count.to_string(),
    );
    println!(
        "Positions per file {positions}, external columns {}",
        project.matrix.external_columns
    );
    println!(
        "Source spool {} MiB, analysis input {} MiB, syntax cache {} MiB",
        project.source_spool_mib, project.analysis_input_mib, project.syntax_cache_mib
    );
    if data.oversized > 0 {
        println!(
            "Files above the size setting — {}. Largest file {} KiB. Review Scan settings in Dependencies.",
            data.oversized, data.max_kib
        );
    }
    if !project.policy.exclusions.is_empty() {
        println!("Current exclusions {:?}", project.policy.exclusions);
    }
    if !project.policy.c_family_roots.is_empty() {
        println!("C/C++ roots {:?}", project.policy.c_family_roots);
    }
    if project.editor_sharing {
        println!("Editor sharing selected.");
    }
    if !project.policy.assignments.is_empty() {
        println!("Syntax assignments {:?}", project.policy.assignments);
    }
}

fn choose(report: &Report, choices: &mut Choices, interactive: bool) -> Result<(), String> {
    let data = &report.inventory;
    if !data.suggestions.is_empty() {
        println!("\nPossible exclusions based on folder names");
        for (index, dir) in data.suggestions.iter().enumerate() {
            println!(
                "  {:>3}. {:?}  {}  {} bytes  {}",
                index + 1,
                dir.path,
                file_count(dir.size.files),
                dir.size.bytes,
                dir.reason
            );
        }
        if interactive {
            loop {
                let answer = prompt(
                    "Enter folder numbers to exclude, separated by spaces, or press Enter to skip. ",
                )?;
                let selected: Option<Vec<_>> = answer
                    .split_whitespace()
                    .map(|word| {
                        let index = word.parse::<usize>().ok()?.checked_sub(1)?;
                        Some(data.suggestions.get(index)?.path.clone())
                    })
                    .collect();
                if let Some(paths) = selected {
                    choices.exclude.extend(paths);
                    break;
                }
                println!("Choose numbers from 1 to {}.", data.suggestions.len());
            }
        }
    }
    if data.omitted > 0 {
        println!("{} additional suggestions omitted.", data.omitted);
    }

    if !report.providers.is_empty() {
        println!("\nLanguage servers (launchers checked without running them)");
    }
    for provider in &report.providers {
        println!(
            "  {}  {:?}  {}  {}",
            provider.id,
            provider.command,
            provider.status.label(),
            provider.note
        );
        if interactive
            && provider.status == Status::Available
            && !choices.enable.contains(provider.id)
            && ask("Enable this server on the next launch?")?
        {
            choices.enable.insert(provider.id.into());
        }
    }
    Ok(())
}

fn file_count(count: u64) -> String {
    if count == 1 {
        "1 file".into()
    } else {
        format!("{count} files")
    }
}

fn ask(label: &str) -> Result<bool, String> {
    let input = prompt(&format!("{label} [y/N] "))?;
    Ok(matches!(input.trim().to_lowercase().as_str(), "y" | "yes"))
}

fn prompt(label: &str) -> Result<String, String> {
    print!("{label}");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let mut input = String::new();
    io::stdin()
        .read_line(&mut input)
        .map_err(|e| e.to_string())?;
    Ok(input)
}
