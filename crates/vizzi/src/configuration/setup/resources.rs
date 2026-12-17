//! One metadata-only observation per inventory. Choices reuse the observation.
use crate::configuration::{Origin, automatic_workers};
use serde::Serialize;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const MIB: u64 = 1024 * 1024;

#[derive(Clone, Copy, Default, Serialize)]
pub(super) struct Inputs {
    pub source_bytes: u64,
    pub assigned: u64,
    pub over_input_limit: u64,
}

impl Inputs {
    pub fn include(&mut self, bytes: u64, assigned: bool, file_limit: Option<u64>) {
        self.source_bytes = self.source_bytes.saturating_add(bytes);
        if assigned {
            self.assigned += 1;
            self.over_input_limit += u64::from(file_limit.is_some_and(|limit| bytes > limit));
        }
    }

    pub fn exclude(&mut self, other: Self) {
        self.source_bytes = self.source_bytes.saturating_sub(other.source_bytes);
        self.assigned -= other.assigned;
        self.over_input_limit -= other.over_input_limit;
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Bound {
    #[cfg(any(target_os = "linux", test))]
    High,
    Maximum,
}

#[derive(Clone, Copy, Serialize)]
pub(super) struct Constraint {
    pub kind: Bound,
    pub limit_bytes: u64,
    pub remaining_bytes: u64,
}

#[derive(Clone, Copy, Default, Serialize)]
pub(super) struct Machine {
    pub cpus: Option<usize>,
    pub memory_bytes: Option<u64>,
    pub constraint: Option<Constraint>,
    pub disk_bytes: Option<u64>,
}

pub(super) struct Probe {
    pub machine: Machine,
    cache: Option<PathBuf>,
}

fn disk_space(cache: &Path) -> Option<u64> {
    // A first launch can be several missing directories away from the volume.
    for path in cache.ancestors() {
        match fs::metadata(path) {
            Ok(meta) if meta.is_dir() && !meta.permissions().readonly() => {
                #[cfg(unix)]
                {
                    use rustix::fs::{Access, access};
                    access(path, Access::WRITE_OK | Access::EXEC_OK).ok()?;
                }
                return fs4::available_space(path).ok();
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            _ => return None,
        }
    }
    None
}

fn fits_disk(available_bytes: u64, required_mib: u64) -> bool {
    required_mib <= available_bytes / MIB
}

// Reserve room to replace the entire capture. Staging has the same
// independent allowance as committed source. Neither quota limits RAM.
pub(super) fn spool_capacity(source_bytes: u64) -> Option<u64> {
    source_bytes
        .checked_mul(2)
        .map(|n| n.div_ceil(MIB))
        .filter(|&n| n > 0 && n <= usize::MAX as u64 / MIB)
}

impl Probe {
    pub fn new(cache: Option<PathBuf>) -> Self {
        let mut machine = Machine {
            cpus: std::thread::available_parallelism().ok().map(usize::from),
            disk_bytes: cache.as_deref().and_then(disk_space),
            ..Default::default()
        };
        if let Ok(mut system) = sysinfo::System::new() {
            system.refresh_memory();
            if system.total_memory() > 0 {
                machine.memory_bytes = Some(system.available_memory());
            }
            if let Some(group) = system.cgroup_limits() {
                machine.constraint = Some(Constraint {
                    kind: Bound::Maximum,
                    limit_bytes: group.total_memory,
                    remaining_bytes: group.free_memory,
                });
            }
        }
        #[cfg(target_os = "linux")]
        if let Some(bound) = linux::constraint()
            && machine
                .constraint
                .is_none_or(|other| bound.remaining_bytes <= other.remaining_bytes)
        {
            machine.constraint = Some(bound);
        }
        Self { machine, cache }
    }

    pub fn check_disk(&self, cache: Option<&Path>, required_mib: u64) -> bool {
        cache == self.cache.as_deref()
            && cache
                .and_then(disk_space)
                .is_some_and(|space| fits_disk(space, required_mib))
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Spool {
    Recommended,
    Optional,
    Empty,
    Configured,
    Saved,
    Incomplete,
    TooLarge,
    UnknownDisk,
    InsufficientDisk,
}

#[derive(Serialize)]
pub(super) struct Advice {
    #[serde(flatten)]
    pub machine: Machine,
    #[serde(flatten)]
    pub inputs: Inputs,
    pub available_bytes: Option<u64>,
    pub recommended_workers: Option<usize>,
    pub spool_mib: Option<u64>,
    pub storage_mib: Option<u64>,
    pub spool: Spool,
}

impl Advice {
    pub fn for_selection(
        machine: Machine,
        inputs: Inputs,
        origin: Origin,
        saved: bool,
        partial: bool,
    ) -> Self {
        let available_bytes = machine
            .memory_bytes
            .into_iter()
            .chain(machine.constraint.map(|bound| bound.remaining_bytes))
            .min();
        let recommended_workers = (inputs.assigned > 0)
            .then(|| (automatic_workers(machine.cpus) as u64).min(inputs.assigned) as usize);
        let spool_mib = spool_capacity(inputs.source_bytes);
        let storage_mib = spool_mib.map(|n| n * 2);
        let spool = match (storage_mib, machine.disk_bytes) {
            _ if saved => Spool::Saved,
            _ if origin != Origin::Automatic => Spool::Configured,
            _ if partial => Spool::Incomplete,
            _ if inputs.source_bytes == 0 => Spool::Empty,
            (None, _) => Spool::TooLarge,
            (_, None) => Spool::UnknownDisk,
            (Some(required), Some(space)) if !fits_disk(space, required) => Spool::InsufficientDisk,
            _ if available_bytes.is_some_and(|free| inputs.source_bytes >= free.div_ceil(4)) => {
                Spool::Recommended
            }
            _ => Spool::Optional,
        };
        Self {
            machine,
            inputs,
            available_bytes,
            recommended_workers,
            spool_mib,
            storage_mib,
            spool,
        }
    }

    pub fn selected_mib(&self, selected: bool) -> Result<Option<u64>, String> {
        if !selected {
            return Ok(None);
        }
        if matches!(self.spool, Spool::Recommended | Spool::Optional) {
            return Ok(self.spool_mib);
        }
        Err(format!(
            "Cannot select disk-backed source. {}",
            self.explanation()
        ))
    }

    pub fn explanation(&self) -> &'static str {
        match self.spool {
            Spool::Recommended => {
                "Disk backing is recommended. Source alone takes at least a quarter of available memory."
            }
            Spool::Optional if self.available_bytes.is_none() => {
                "Memory availability is unknown. Disk backing is optional."
            }
            Spool::Optional => {
                "Source alone would use less than a quarter of available memory. Disk backing is optional."
            }
            Spool::Empty => "No selected source needs disk backing.",
            Spool::Configured => "An explicit source spool setting takes precedence.",
            Spool::Saved => "Disk backing is saved for the next launch.",
            Spool::Incomplete => {
                "Access was denied to part of the project. Check permissions and rescan before sizing disk backing."
            }
            Spool::TooLarge => "The suggested source spool exceeds this platform's capacity.",
            Spool::UnknownDisk => "Cannot verify available space at the cache location.",
            Spool::InsufficientDisk => {
                "The cache volume has insufficient space for the spool and staging."
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod linux;

#[cfg(test)]
mod tests {
    use super::*;

    fn advice(free: Option<u64>, disk: Option<u64>, size: u64) -> Advice {
        Advice::for_selection(
            Machine {
                cpus: Some(2),
                memory_bytes: free,
                constraint: None,
                disk_bytes: disk,
            },
            Inputs {
                source_bytes: size,
                assigned: 8,
                ..Default::default()
            },
            Origin::Automatic,
            false,
            false,
        )
    }

    #[test]
    fn save_requires_space_on_the_same_cache_volume() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("new/cache");
        let probe = Probe::new(Some(cache.clone()));
        let free = probe.machine.disk_bytes.unwrap();
        assert!(free > MIB);
        assert!(probe.check_disk(Some(&cache), 1));
        assert!(!probe.check_disk(Some(&cache), u64::MAX));
        assert!(!probe.check_disk(Some(dir.path()), 1));
        assert!(!cache.exists());
        fs::write(dir.path().join("new"), "not a directory").unwrap();
        assert!(!probe.check_disk(Some(&cache), 1));
    }

    #[test]
    fn spool_threshold_and_staging_capacity_are_checked_in_bytes() {
        let plan = advice(Some(4 * MIB), Some(4 * MIB), MIB);
        assert_eq!(plan.spool, Spool::Recommended);
        assert_eq!(plan.selected_mib(true).unwrap(), Some(2));
        assert_eq!(plan.selected_mib(false).unwrap(), None);
        assert_eq!(plan.recommended_workers, Some(2));
        let extra = advice(Some(4 * MIB + 1), Some(4 * MIB), MIB);
        assert_eq!(extra.spool, Spool::Optional);
        assert!(extra.explanation().contains("less than a quarter"));
        assert_eq!(extra.selected_mib(true).unwrap(), Some(2));
        let full = advice(Some(0), Some(4 * MIB - 1), MIB);
        assert_eq!(full.spool, Spool::InsufficientDisk);
        assert!(full.selected_mib(true).is_err());
        assert_eq!(
            advice(Some(0), Some(4 * MIB), MIB + 1).spool,
            Spool::InsufficientDisk
        );
        assert_eq!(
            advice(Some(0), Some(4 * MIB), MIB).spool,
            Spool::Recommended
        );
    }

    #[test]
    fn constrained_memory_does_not_overrule_tighter_host_memory() {
        for (host, remaining, expected) in [
            (Some(20 * MIB), 3 * MIB, 3 * MIB),
            (Some(MIB), 5 * MIB, MIB),
            (None, 3 * MIB, 3 * MIB),
        ] {
            let machine = Machine {
                cpus: Some(16),
                memory_bytes: host,
                constraint: Some(Constraint {
                    kind: Bound::High,
                    limit_bytes: 8 * MIB,
                    remaining_bytes: remaining,
                }),
                disk_bytes: Some(5 * MIB),
            };
            let inputs = Inputs {
                source_bytes: MIB,
                assigned: 7,
                ..Default::default()
            };
            let plan = Advice::for_selection(machine, inputs, Origin::Automatic, false, false);
            assert_eq!(plan.available_bytes, Some(expected));
            assert_eq!(plan.spool, Spool::Recommended);
            assert_eq!(plan.recommended_workers, Some(4));
            assert_eq!(
                Advice::for_selection(machine, inputs, Origin::Automatic, true, false).spool,
                Spool::Saved
            );
            assert_eq!(
                Advice::for_selection(machine, inputs, Origin::Automatic, false, true).spool,
                Spool::Incomplete
            );
        }
    }

    #[test]
    fn missing_measurements_and_unrepresentable_sizes_remain_visible() {
        assert_eq!(automatic_workers(None), 4);
        assert_eq!(automatic_workers(Some(1)), 1);
        assert_eq!(automatic_workers(Some(32)), 4);
        assert_eq!(advice(None, None, 0).spool_mib, None);
        assert_eq!(advice(None, None, u64::MAX / 2).spool_mib, None);
        if usize::BITS == 64 {
            assert_eq!(advice(None, None, 1 << 40).spool_mib, Some(1 << 21));
        }
        let unknown = advice(None, Some(4 * MIB), MIB);
        assert_eq!(unknown.spool, Spool::Optional);
        assert!(unknown.explanation().contains("unknown"));
        for (size, expected) in [
            (0, Spool::Empty),
            (1, Spool::UnknownDisk),
            (u64::MAX, Spool::TooLarge),
        ] {
            let plan = advice(None, None, size);
            assert_eq!(plan.spool, expected);
            assert!(plan.selected_mib(true).is_err());
            assert_eq!(plan.selected_mib(false).unwrap(), None);
        }
    }
}
