use crate::{ApiError, ApiResult};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{BufReader, ErrorKind, Read},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use uuid::Uuid;

const FILE: &str = "settings.json";
const MAX_FILE_BYTES: u64 = 64 * 1024;
pub(super) const INITIAL_VERSION: &str = "0";

#[derive(Clone)]
pub struct SmtpStore {
    directory: PathBuf,
}

// The profile is serialized only to the owner's private settings file.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct SmtpProfile {
    pub(super) host: String,
    pub(super) port: u16,
    pub(super) username: String,
    pub(super) password: String,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: Uuid,
    profile: SmtpProfile,
}

fn storage_error() -> ApiError {
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Soukromé úložiště nastavení SMTP není dostupné.",
    )
}

impl SmtpStore {
    pub fn open(directory: &Path) -> Result<Self, String> {
        let meta = fs::symlink_metadata(directory)
            .map_err(|_| "Nelze otevřít adresář SMTP_ADMIN_CONFIG_DIR.")?;
        if !directory.is_absolute() || !meta.is_dir() || meta.permissions().mode() & 0o777 != 0o700
        {
            return Err(
                "SMTP_ADMIN_CONFIG_DIR musí být soukromý adresář s oprávněním 0700.".into(),
            );
        }
        let store = Self {
            directory: directory.to_owned(),
        };
        store.read().map_err(|error| error.message)?;
        Ok(store)
    }

    pub(super) fn read(&self) -> ApiResult<Option<(String, SmtpProfile)>> {
        let path = self.directory.join(FILE);
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(storage_error()),
        };
        if !meta.is_file()
            || meta.permissions().mode() & 0o777 != 0o600
            || meta.len() > MAX_FILE_BYTES
        {
            return Err(storage_error());
        }
        let file = File::open(path).map_err(|_| storage_error())?;
        let stored: Stored = serde_json::from_reader(BufReader::new(file.take(MAX_FILE_BYTES)))
            .map_err(|_| storage_error())?;
        Ok(Some((stored.version.to_string(), stored.profile)))
    }

    pub(super) fn save(&self, expected: &str, profile: &SmtpProfile) -> ApiResult<String> {
        // A directory lock survives atomic file replacement and is shared by containers.
        let directory = File::open(&self.directory).map_err(|_| storage_error())?;
        directory.lock().map_err(|_| storage_error())?;
        let current = self.read()?;
        if current
            .as_ref()
            .map_or(INITIAL_VERSION, |(version, _)| version)
            != expected
        {
            return Err(ApiError::conflict(
                "Nastavení SMTP mezitím změnil jiný správce. Načtěte je znovu.",
            ));
        }
        let stored = Stored {
            version: Uuid::new_v4(),
            profile: profile.clone(),
        };
        let mut temp = NamedTempFile::new_in(&self.directory).map_err(|_| storage_error())?;
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|_| storage_error())?;
        serde_json::to_writer(temp.as_file_mut(), &stored).map_err(|_| storage_error())?;
        temp.as_file().sync_all().map_err(|_| storage_error())?;
        temp.persist(self.directory.join(FILE))
            .map_err(|_| storage_error())?;
        directory.sync_all().map_err(|_| storage_error())?;
        Ok(stored.version.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::fs::symlink,
        sync::{Arc, Barrier},
        thread,
    };

    fn directory() -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700)).unwrap();
        directory
    }

    #[test]
    fn concurrent_saves_only_activate_one_verified_revision() {
        let directory = directory();
        let original = SmtpStore::open(directory.path()).unwrap();
        assert!(original.read().unwrap().is_none());
        let profile = SmtpProfile {
            host: "smtp.example.test".to_owned(),
            port: 587,
            username: "sender@example.test".to_owned(),
            password: Uuid::new_v4().to_string(),
        };
        let version = original.save(INITIAL_VERSION, &profile).unwrap();
        let gate = Arc::new(Barrier::new(2));
        let results: Vec<_> = (0..2)
            .map(|index| {
                let store = SmtpStore::open(directory.path()).unwrap();
                let profile = SmtpProfile {
                    username: format!("sender{index}@example.test"),
                    ..profile.clone()
                };
                let version = version.clone();
                let gate = gate.clone();
                thread::spawn(move || {
                    gate.wait();
                    (store.save(&version, &profile), profile.username)
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect();
        assert_eq!(
            results.iter().filter(|(result, _)| result.is_ok()).count(),
            1
        );
        let (after, loaded) = SmtpStore::open(directory.path())
            .unwrap()
            .read()
            .unwrap()
            .unwrap();
        for (result, username) in results {
            match result {
                Ok(version) => {
                    assert_eq!(version, after);
                    assert_eq!(username, loaded.username);
                }
                Err(error) => assert_eq!(error.status, StatusCode::CONFLICT),
            }
        }
        assert!(loaded.password == profile.password);
        assert_eq!(
            fs::metadata(directory.path().join(FILE))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn refuses_unsafe_files_and_omits_contents_from_errors() {
        let directory = directory();
        let target = directory.path().join(FILE);
        let store = SmtpStore::open(directory.path()).unwrap();
        let secret = Uuid::new_v4().to_string();
        fs::write(&target, &secret).unwrap();
        for mode in [0o600, 0o644] {
            fs::set_permissions(&target, fs::Permissions::from_mode(mode)).unwrap();
            assert!(matches!(store.read(), Err(error) if !error.message.contains(&secret)));
        }
        let secret_file = directory.path().join("unrelated-secret");
        fs::rename(&target, &secret_file).unwrap();
        symlink(&secret_file, &target).unwrap();
        assert!(store.read().is_err());
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(SmtpStore::open(directory.path()).is_err());
    }
}
