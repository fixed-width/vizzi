use serde::Serialize;
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Decision {
    Undecided,
    Trusted,
    Defaults,
}

pub(super) struct Scope {
    pub key: String,
}

impl Scope {
    pub fn for_directory(
        directory: &Path,
        checkout_metadata: Option<&Path>,
    ) -> Result<Self, String> {
        let mut hash = blake3::Hasher::new();
        hash.update(b"vizzi-config-trust-v1\0");
        hash_directory(&mut hash, directory)?;
        if let Some(metadata) = checkout_metadata {
            hash_directory(&mut hash, metadata)?;
        }
        Ok(Self {
            key: hash.finalize().to_hex().to_string(),
        })
    }

    fn storage(&self) -> Result<PathBuf, String> {
        let project = directories::ProjectDirs::from("", "", "vizzi")
            .ok_or("Cannot locate the Vizzi user configuration directory")?;
        Ok(project.config_dir().join("config-trust").join(&self.key))
    }

    pub fn decision(&self) -> Result<Decision, String> {
        let path = self.storage()?;
        let record = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Decision::Undecided),
            Err(error) => return Err(format!("Cannot read config trust {path:?}: {error}")),
        };
        let mut contents = Vec::new();
        record
            .take(16)
            .read_to_end(&mut contents)
            .map_err(|error| format!("Cannot read config trust {path:?}: {error}"))?;
        Ok(match contents.as_slice() {
            b"trusted\n" => Decision::Trusted,
            b"defaults\n" => Decision::Defaults,
            _ => Decision::Undecided,
        })
    }

    pub fn save(&self, decision: Decision) -> Result<(), String> {
        let path = self.storage()?;
        let write = || -> std::io::Result<()> {
            let contents = match decision {
                Decision::Trusted => b"trusted\n" as &[u8],
                Decision::Defaults => b"defaults\n",
                Decision::Undecided => {
                    return match fs::remove_file(&path) {
                        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                        result => result,
                    };
                }
            };
            let parent = path.parent().ok_or(ErrorKind::InvalidInput)?;
            fs::create_dir_all(parent)?;
            let mut record = tempfile::NamedTempFile::new_in(parent)?;
            record.write_all(contents)?;
            record.persist(&path)?;
            Ok(())
        };
        write().map_err(|error| format!("Cannot save config trust {path:?}: {error}"))
    }
}

fn hash_directory(hash: &mut blake3::Hasher, path: &Path) -> Result<(), String> {
    let metadata =
        fs::metadata(path).map_err(|error| format!("Cannot identify {path:?}: {error}"))?;
    hash.update(path.as_os_str().as_encoded_bytes());
    hash.update(b"\0");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        hash.update(&metadata.dev().to_le_bytes());
        hash.update(&metadata.ino().to_le_bytes());
    }
    if let Ok(created) = metadata.created() {
        let (sign, time) = match created.duration_since(UNIX_EPOCH) {
            Ok(time) => (0, time),
            Err(error) => (1, error.duration()),
        };
        hash.update(&[sign]);
        hash.update(&time.as_nanos().to_le_bytes());
    } else if !cfg!(unix) {
        return Err(format!("Cannot determine directory identity for {path:?}"));
    }
    Ok(())
}
