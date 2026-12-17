//! The relevant cgroup may be below the mount root, and each ancestor
//! accounts for a different set of processes against its own limits.
use super::{Bound, Constraint};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

pub(super) fn constraint() -> Option<Constraint> {
    let membership = fs::read_to_string("/proc/self/cgroup").ok()?;
    let mounts = fs::read_to_string("/proc/self/mountinfo").ok()?;
    probe(&membership, &mounts)
}

#[derive(Clone, Copy)]
enum Hierarchy {
    Legacy,
    Unified,
}

fn has_memory(controllers: &str) -> bool {
    controllers.split(',').any(|name| name == "memory")
}

fn probe(membership: &str, mounts: &str) -> Option<Constraint> {
    let mut legacy = None;
    let mut unified = None;
    for line in membership.lines() {
        let Some((id, rest)) = line.split_once(':') else {
            continue;
        };
        let Some((controllers, path)) = rest.split_once(':') else {
            continue;
        };
        let path = Path::new(path);
        if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
            continue;
        }
        if id == "0" && controllers.is_empty() {
            unified = Some(path);
        } else if has_memory(controllers) {
            legacy = Some(path);
        }
    }
    mounts
        .lines()
        .filter_map(|line| {
            let (fields, fs_type) = line.split_once(" - ")?;
            let mut fs = fs_type.split_ascii_whitespace();
            let (hierarchy, group) = match fs.next()? {
                "cgroup2" => (Hierarchy::Unified, unified?),
                "cgroup" if has_memory(fs.nth(1)?) => (Hierarchy::Legacy, legacy?),
                _ => return None,
            };
            let mut fields = fields.split_ascii_whitespace().skip(3);
            let root = mount_path(fields.next()?);
            let mount = mount_path(fields.next()?);
            let relative = group.strip_prefix(&root).ok()?;
            let leaf = mount.join(relative);
            leaf.ancestors()
                .take_while(|dir| dir.starts_with(&mount))
                .filter_map(|dir| remaining(dir, hierarchy))
                .min_by_key(|bound| bound.remaining_bytes)
        })
        .min_by_key(|bound| bound.remaining_bytes)
}

fn mount_path(encoded: &str) -> PathBuf {
    encoded
        .replace(r"\040", " ")
        .replace(r"\011", "\t")
        .replace(r"\012", "\n")
        .replace(r"\134", "\\")
        .into()
}

fn remaining(directory: &Path, hierarchy: Hierarchy) -> Option<Constraint> {
    let value = |name| {
        fs::read_to_string(directory.join(name))
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()
    };
    let (kind, limit_bytes, usage) = match hierarchy {
        Hierarchy::Legacy => {
            // v1 exposes unlimited memory as a page-rounded LONG_MAX.
            let limit = value("memory.limit_in_bytes")?;
            const UNLIMITED: u64 = 0x7fff_ffff_ffff_0000;
            if limit >= UNLIMITED {
                return None;
            }
            (Bound::Maximum, limit, "memory.usage_in_bytes")
        }
        Hierarchy::Unified => {
            let (kind, limit) = [(Bound::High, "memory.high"), (Bound::Maximum, "memory.max")]
                .into_iter()
                .filter_map(|(kind, name)| Some((kind, value(name)?)))
                .min_by_key(|(_, limit)| *limit)?;
            (kind, limit, "memory.current")
        }
    };
    Some(Constraint {
        kind,
        limit_bytes,
        remaining_bytes: limit_bytes.saturating_sub(value(usage)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_accounts_for_each_visible_ancestor_and_its_own_usage() {
        let base = tempfile::tempdir().unwrap();
        let parent = base.path().join("memory controls");
        let child = parent.join("job");
        fs::create_dir_all(&child).unwrap();
        let mounts = format!(
            "15 12 0:3 /team {} rw - cgroup2 cgroup2 rw",
            parent.display().to_string().replace(' ', r"\040")
        );
        let measure = || probe("2:cpu:/other\n0::/team/job\n", &mounts);
        assert!(measure().is_none());
        fs::write(parent.join("memory.max"), "3000\n").unwrap();
        fs::write(parent.join("memory.high"), "max\n").unwrap();
        fs::write(parent.join("memory.current"), "2700\n").unwrap();
        fs::write(child.join("memory.high"), "800\n").unwrap();
        fs::write(child.join("memory.max"), "1200\n").unwrap();
        fs::write(child.join("memory.current"), "450\n").unwrap();
        let bound = measure().unwrap();
        assert_eq!((bound.limit_bytes, bound.remaining_bytes), (3000, 300));
        assert!(matches!(bound.kind, Bound::Maximum));
        fs::write(child.join("memory.current"), "600").unwrap();
        let bound = measure().unwrap();
        assert!(matches!(bound.kind, Bound::High));
        assert_eq!((bound.limit_bytes, bound.remaining_bytes), (800, 200));
        fs::write(child.join("memory.current"), "950").unwrap();
        assert_eq!(measure().unwrap().remaining_bytes, 0);
        fs::write(child.join("memory.high"), "max").unwrap();
        assert_eq!(measure().unwrap().remaining_bytes, 250);
        assert!(probe("0::/team/../job", &mounts).is_none());
        assert!(probe("0::/team/job/..", &mounts).is_none());
        assert!(probe("0::/team/job", &mounts.replace("cgroup2", "tmpfs")).is_none());
        assert!(probe("1::/team/job", &mounts).is_none());
    }

    #[test]
    fn v1_memory_membership_selects_the_matching_mount_and_ancestor() {
        let temp = tempfile::tempdir().unwrap();
        let mount = temp.path().join("memory");
        let job = mount.join("job:1");
        fs::create_dir_all(&job).unwrap();
        let other = temp.path().join("cpu");
        fs::create_dir_all(other.join("job:1")).unwrap();
        fs::write(other.join("memory.limit_in_bytes"), "5").unwrap();
        fs::write(other.join("memory.usage_in_bytes"), "4").unwrap();
        let mounts = format!(
            "51 1 0:40 /team {} rw - cgroup cgroup rw,cpu,cpuacct\n52 1 0:41 /team {} rw - cgroup cgroup rw,cpuacct,memory\n53 1 0:42 / {} rw - cgroup2 cgroup rw",
            other.display(),
            mount.display(),
            other.display()
        );
        let v1 = "9:cpu:/team/job:1\n4:cpuacct,memory:/team/job:1\n";
        let hybrid = format!("{v1}0::/other\n");
        fs::write(mount.join("memory.limit_in_bytes"), "4000\n").unwrap();
        fs::write(mount.join("memory.usage_in_bytes"), "3900\n").unwrap();
        fs::write(job.join("memory.limit_in_bytes"), "500").unwrap();
        fs::write(job.join("memory.usage_in_bytes"), "200").unwrap();
        let bound = probe(v1, &mounts).unwrap();
        assert!(matches!(bound.kind, Bound::Maximum));
        assert_eq!((bound.limit_bytes, bound.remaining_bytes), (4000, 100));
        fs::write(job.join("memory.usage_in_bytes"), "550").unwrap();
        let bound = probe(&hybrid, &mounts).unwrap();
        assert_eq!((bound.limit_bytes, bound.remaining_bytes), (500, 0));
        fs::write(job.join("memory.limit_in_bytes"), "9223372036854771712").unwrap();
        fs::write(mount.join("memory.limit_in_bytes"), "-1").unwrap();
        assert!(probe(&hybrid, &mounts).is_none());
        fs::write(mount.join("memory.limit_in_bytes"), "5000").unwrap();
        assert!(probe("2:name=memory:/team/job:1", &mounts).is_none());
        assert!(probe("2:memory:/team/../job:1", &mounts).is_none());
    }
}
