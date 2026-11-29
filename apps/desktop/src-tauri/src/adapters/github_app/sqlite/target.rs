use super::{
    build,
    schema::{Format, Inspected},
};
use crate::error::{AppCompatibilityIssue as Issue, AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Seek, SeekFrom},
    path::{Path, PathBuf},
};

pub use super::build::supported as supported_version;
// v0.2.3 journals predate the per-plan executable digest.
const LEGACY_EXE_SHA: &str = "1c741981f9b450a17401ab4a8f44bcc556d42bb6a43561c4c9305c39a997e97f";
#[cfg(test)]
thread_local! {pub(crate) static TEST_RUNNING:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Target {
    pub database: PathBuf,
    pub binary: PathBuf,
    pub version: String,
    pub identity: String,
    pub schema: String,
    #[serde(default, skip_serializing_if = "Format::is_v1")]
    pub format: Format,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_sha256: Option<String>,
}

pub(crate) struct TargetGuard {
    _database: File,
    _executable: Option<File>,
}

pub(super) struct CatalogSnapshot {
    pub target: Target,
    pub db: rusqlite::Connection,
    pub access: super::security::StorageAccess,
    _guard: TargetGuard,
}

#[derive(Clone, Copy)]
enum Inspection {
    Publication,
    Catalog { deletion_selectors: bool },
}

fn digest(file: &mut File) -> AppResult<String> {
    use sha2::{Digest, Sha256};
    file.seek(SeekFrom::Start(0)).map_err(|_| Issue::Identity)?;
    let mut hash = Sha256::new();
    std::io::copy(file, &mut hash).map_err(|_| Issue::Identity)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn installation() -> AppResult<PathBuf> {
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return Err(Issue::Platform.into());
    }
    super::super::installation_path().ok_or_else(|| Issue::NotInstalled.into())
}

pub(crate) fn installation_version() -> AppResult<String> {
    super::super::verified_sync_build(&installation()?)
}

pub fn database_path() -> AppResult<PathBuf> {
    #[cfg(feature = "local-e2e")]
    if let Some(root) = crate::test_support::root() {
        return Ok(root.join("work/.copilot/data.db"));
    }
    if std::env::var_os("COPILOT_HOME").is_some_and(|v| !v.is_empty()) || fresh_override()? {
        return Err(AppError::Unsupported(
            "Custom COPILOT_HOME is not reviewed for this App SQLite contract".into(),
        ));
    }
    Ok(crate::platform::home_dir()
        .ok_or_else(|| {
            AppError::Unsupported("Cannot resolve the App configuration directory".into())
        })?
        .join(".copilot/data.db"))
}

#[cfg(windows)]
fn fresh_override() -> AppResult<bool> {
    use winreg::{
        enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ},
        RegKey,
    };
    for (root, path) in [
        (HKEY_CURRENT_USER, "Environment"),
        (
            HKEY_LOCAL_MACHINE,
            "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment",
        ),
    ] {
        match RegKey::predef(root).open_subkey_with_flags(path, KEY_READ) {
            Ok(key) => match key.get_raw_value("COPILOT_HOME") {
                Ok(value) if value.bytes.len() > 128 * 1024 => {
                    return Err(AppError::Unsupported(
                        "Cannot inspect App configuration-root override".into(),
                    ))
                }
                Ok(_) => return Ok(true),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => {
                    return Err(AppError::Unsupported(
                        "Cannot inspect App configuration-root override".into(),
                    ))
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {
                return Err(AppError::Unsupported(
                    "Cannot inspect App configuration-root override".into(),
                ))
            }
        }
    }
    Ok(false)
}
#[cfg(not(windows))]
fn fresh_override() -> AppResult<bool> {
    Ok(false)
}

pub fn review() -> AppResult<Target> {
    Ok(inspect_installation(Inspection::Publication)?.target)
}

pub(super) fn open_catalog(
    _fixture: Option<&Target>,
    deletion_selectors: bool,
) -> AppResult<CatalogSnapshot> {
    #[cfg(test)]
    {
        // Unit tests may only discover a fixture in their temporary user directory.
        let target = _fixture
            .filter(|t| {
                t.binary.as_os_str().is_empty()
                    && std::fs::canonicalize(std::env::temp_dir())
                        .is_ok_and(|root| t.database.starts_with(root))
            })
            .ok_or(Issue::NotInstalled)?;
        ensure_closed(&target.binary)?;
        inspect_database(
            target.database.clone(),
            target.binary.clone(),
            target.version.clone(),
            None,
            Inspection::Catalog { deletion_selectors },
        )
    }
    #[cfg(not(test))]
    inspect_installation(Inspection::Catalog { deletion_selectors })
}

fn inspect_installation(purpose: Inspection) -> AppResult<CatalogSnapshot> {
    let binary = installation()?;
    ensure_closed(&binary)?;
    let (version, executable) = build::verify(&binary)?;
    let database = crate::safe_io::resource_path(&database_path()?)?;
    inspect_database(database, binary, version, Some(executable), purpose)
}

fn inspect_database(
    database: PathBuf,
    binary: PathBuf,
    version: String,
    mut executable: Option<File>,
    purpose: Inspection,
) -> AppResult<CatalogSnapshot> {
    // A metadata-only inventory needs the verified publisher/product and schema.
    // Only plans or actionable deletion selectors need the exact executable hash.
    // Hash before pinning the database against writers for a catalog read.
    let build_sha256 = match purpose {
        Inspection::Publication
        | Inspection::Catalog {
            deletion_selectors: true,
        } => executable.as_mut().map(digest).transpose()?,
        Inspection::Catalog {
            deletion_selectors: false,
        } => None,
    };
    let (guard, access) = match purpose {
        Inspection::Publication => super::security::review_access(&database)?,
        Inspection::Catalog { .. } => super::security::catalog_guard(&database)?,
    };
    let db = super::open_readonly(&database)?;
    let schema = super::schema::inspect(&db)?;
    let target = Target {
        database,
        binary,
        version,
        build_sha256,
        identity: super::security::identity(&guard)?,
        schema: schema.fingerprint,
        format: schema.format,
    };
    Ok(CatalogSnapshot {
        target,
        db,
        access,
        _guard: TargetGuard {
            _database: guard,
            _executable: executable,
        },
    })
}

impl Target {
    pub fn same_scope(&self, other: &Self) -> bool {
        self.same_store(other) && self.format == other.format
    }

    pub fn same_store(&self, other: &Self) -> bool {
        self.database == other.database
            && self.binary == other.binary
            && self.identity == other.identity
            && self.schema == other.schema
    }

    pub(super) fn check_schema(&self, db: &rusqlite::Connection) -> AppResult<Inspected> {
        let inspected = super::schema::inspect(db)?;
        if inspected.fingerprint != self.schema || inspected.format != self.format {
            return Err(AppError::PlanChanged);
        }
        Ok(inspected)
    }

    pub(crate) fn refreshed(&self) -> AppResult<Self> {
        #[cfg(test)]
        if self.binary.as_os_str().is_empty() {
            self.verify_for_review()?;
            let fresh = fixture(&self.database)?;
            return self.accept_refresh(fresh);
        }
        self.accept_refresh(review()?)
    }

    fn accept_refresh(&self, fresh: Self) -> AppResult<Self> {
        if !self.same_scope(&fresh) {
            return Err(AppError::AppScopeChanged);
        }
        Ok(fresh)
    }

    pub(crate) fn verify(&self) -> AppResult<TargetGuard> {
        self.verify_with(super::security::open_guard)
    }

    pub(crate) fn check_background_storage(&self) -> AppResult<()> {
        match super::security::open_guard(&self.database) {
            Err(AppError::UnsafeAppPermissions)
                if super::security::review_protection(&self.database)
                    .is_ok_and(|plan| plan.is_some()) =>
            {
                Err(AppError::AppStorageReview)
            }
            other => other.map(drop),
        }
    }

    pub(super) fn verify_for_review(&self) -> AppResult<TargetGuard> {
        self.verify_with(super::security::review_guard)
    }

    fn verify_with(&self, guard: fn(&Path) -> AppResult<File>) -> AppResult<TargetGuard> {
        if !supported_version(&self.version) {
            return Err(Issue::Version.into());
        }
        #[cfg(test)]
        if self.binary.as_os_str().is_empty()
            && std::fs::canonicalize(std::env::temp_dir())
                .is_ok_and(|root| self.database.starts_with(root))
        {
            ensure_closed(&self.binary)?;
            let file = guard(&self.database)?;
            if super::security::identity(&file)? != self.identity {
                return Err(AppError::PlanChanged);
            }
            return Ok(TargetGuard {
                _database: file,
                _executable: None,
            });
        }
        if self.database != crate::safe_io::resource_path(&database_path()?)?
            || super::super::installation_path().as_ref() != Some(&self.binary)
        {
            return Err(AppError::PlanChanged);
        }
        let (version, mut executable) = build::verify(&self.binary)?;
        if version != self.version
            || digest(&mut executable)? != self.build_sha256.as_deref().unwrap_or(LEGACY_EXE_SHA)
        {
            return Err(AppError::PlanChanged);
        }
        ensure_closed(&self.binary)?;
        let file = guard(&self.database)?;
        if super::security::identity(&file)? != self.identity {
            return Err(AppError::PlanChanged);
        }
        Ok(TargetGuard {
            _database: file,
            _executable: Some(executable),
        })
    }
}

#[cfg(test)]
pub(crate) fn fixture(database: &Path) -> AppResult<Target> {
    let database = crate::safe_io::resource_path(database)?;
    let guard = super::security::review_guard(&database)?;
    let db = super::open_readonly(&database)?;
    let schema = super::schema::inspect(&db)?;
    Ok(Target {
        database,
        binary: PathBuf::new(),
        version: "1.1.25".into(),
        build_sha256: None,
        identity: super::security::identity(&guard)?,
        schema: schema.fingerprint,
        format: schema.format,
    })
}

pub fn ensure_closed(binary: &Path) -> AppResult<()> {
    #[cfg(test)]
    if TEST_RUNNING.with(|flag| flag.get()) {
        return Err(running());
    }
    #[cfg(test)]
    if binary.as_os_str().is_empty() {
        return Ok(());
    }
    #[cfg(feature = "local-e2e")]
    if let Some(root) = crate::test_support::root() {
        if root.join("private/copilot-app-running").exists() {
            return Err(running());
        }
        return Ok(());
    }
    #[cfg(windows)]
    {
        use std::{mem, os::windows::ffi::OsStringExt};
        use windows_sys::Win32::{
            Foundation::{CloseHandle, GetLastError, ERROR_NO_MORE_FILES, INVALID_HANDLE_VALUE},
            System::{
                Diagnostics::ToolHelp::{
                    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                    TH32CS_SNAPPROCESS,
                },
                Threading::{
                    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
                },
            },
        };
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(AppError::AppExitUnverified);
        }
        let mut entry: PROCESSENTRY32W = unsafe { mem::zeroed() };
        entry.dwSize = mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = unsafe { Process32FirstW(snapshot, &mut entry) };
        let mut blocked = false;
        let mut unverified = false;
        let mut inspected = 0usize;
        while more != 0 {
            inspected += 1;
            if inspected > 65536 {
                unverified = true;
                break;
            }
            let length = entry
                .szExeFile
                .iter()
                .position(|v| *v == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..length]).to_ascii_lowercase();
            if [
                "github.exe",
                "github copilot.exe",
                "github-copilot.exe",
                "copilotd.exe",
            ]
            .contains(&name.as_str())
            {
                let process = unsafe {
                    OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID)
                };
                if process.is_null() {
                    unverified = true;
                } else {
                    let mut path = vec![0u16; 32768];
                    let mut len = path.len() as u32;
                    if unsafe {
                        QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len)
                    } == 0
                    {
                        unverified = true;
                    } else {
                        let path =
                            PathBuf::from(std::ffi::OsString::from_wide(&path[..len as usize]));
                        blocked |= path == binary
                            || binary
                                .parent()
                                .is_some_and(|parent| path.starts_with(parent));
                    }
                    unsafe {
                        CloseHandle(process);
                    }
                }
            }
            if blocked || unverified {
                break;
            }
            more = unsafe { Process32NextW(snapshot, &mut entry) };
        }
        if more == 0 && unsafe { GetLastError() } != ERROR_NO_MORE_FILES {
            unverified = true;
        }
        unsafe {
            CloseHandle(snapshot);
        }
        if unverified {
            return Err(AppError::AppExitUnverified);
        }
        if blocked {
            return Err(running());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = binary;
        Err(AppError::Unsupported(
            "Copilot App process verification is unsupported on this platform".into(),
        ))
    }
}
#[cfg(any(windows, test, feature = "local-e2e"))]
fn running() -> AppError {
    AppError::AppRunning
}

pub(super) fn no_pending_wal(path: &Path) -> AppResult<()> {
    let wal = path.with_file_name(format!(
        "{}-wal",
        path.file_name()
            .and_then(|v| v.to_str())
            .ok_or(AppError::PlanChanged)?
    ));
    crate::safe_file::ensure_regular_or_missing(&wal)?;
    if fs::metadata(&wal).is_ok_and(|m| m.len() != 0) {
        return Err(AppError::Config("Copilot App has an uncheckpointed WAL; open and normally close the App before reviewing sync".into()));
    }
    Ok(())
}
