use serde::Deserialize;
use vizzi_core::dependency_matrix::ScanCacheLimits;

const MIB: usize = 1024 * 1024;

#[derive(Clone, Copy, Deserialize)]
#[serde(try_from = "usize")]
pub(crate) struct CacheBytes(pub(crate) usize);

impl TryFrom<usize> for CacheBytes {
    type Error = &'static str;

    fn try_from(value: usize) -> Result<Self, Self::Error> {
        value
            .checked_mul(MIB)
            .map(Self)
            .ok_or("MiB limit is too large")
    }
}

/// Launch-time capacity limits for the Dependency matrix caches.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct MatrixCacheLimits {
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    pub(crate) disk: DiskLimits,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    references: ReferenceLimits,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    positions: PositionLimits,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    answers: AnswerLimits,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    pub(crate) evidence: InspectorLimits,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    pub(crate) coverage: InspectorLimits,
    #[serde(deserialize_with = "crate::config_table::deserialize")]
    pub(crate) tab: TabLimits,
}

impl MatrixCacheLimits {
    pub(crate) fn scans(&self) -> ScanCacheLimits {
        ScanCacheLimits {
            reference_scans: self.references.scans,
            reference_bytes: self.references.mib.0,
            position_files: self.positions.files,
            positions: self.positions.positions,
        }
    }

    pub(crate) fn answer_bytes(&self) -> usize {
        self.answers.mib.0
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct DiskLimits {
    pub(crate) file_mib: CacheBytes,
    pub(crate) pages_mib: CacheBytes,
    pub(crate) pages: usize,
}

impl Default for DiskLimits {
    fn default() -> Self {
        Self {
            file_mib: CacheBytes(32 * MIB),
            pages_mib: CacheBytes(24 * MIB),
            pages: 24,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ReferenceLimits {
    scans: usize,
    mib: CacheBytes,
}

impl Default for ReferenceLimits {
    fn default() -> Self {
        let defaults = ScanCacheLimits::default();
        Self {
            scans: defaults.reference_scans,
            mib: CacheBytes(defaults.reference_bytes),
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PositionLimits {
    files: usize,
    positions: usize,
}

impl Default for PositionLimits {
    fn default() -> Self {
        let defaults = ScanCacheLimits::default();
        Self {
            files: defaults.position_files,
            positions: defaults.positions,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct AnswerLimits {
    mib: CacheBytes,
}

impl Default for AnswerLimits {
    fn default() -> Self {
        Self {
            mib: CacheBytes(64 * MIB),
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct InspectorLimits {
    pub(crate) pages: usize,
    pub(crate) mib: CacheBytes,
}

impl Default for InspectorLimits {
    fn default() -> Self {
        Self {
            pages: 24,
            mib: CacheBytes(32 * MIB),
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub(crate) struct TabLimits {
    pub(crate) pages: u32,
    pub(crate) code_units: u32,
}

impl Default for TabLimits {
    fn default() -> Self {
        Self {
            pages: 24,
            code_units: 2 * 1024 * 1024,
        }
    }
}
