//! Prepare read-sharing ACLs as part of a confirmed App publication. Only
//! handles for the database directory and the four fixed SQLite files are used.
use super::{
    identity, unsafe_access, windows_acl, AclObject, Protection, StorageAccess, WindowsAcl,
};
use crate::domain::AppStorageProtection;
use crate::error::{AppError, AppResult};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::ErrorKind,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
};
use windows_sys::Wdk::Storage::FileSystem::NtSetSecurityObject;
use windows_sys::Win32::{
    Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION},
    Security::{
        MakeSelfRelativeSD, ACL, DACL_SECURITY_INFORMATION, SECURITY_DESCRIPTOR, SE_DACL_PRESENT,
        SE_DACL_PROTECTED,
    },
    Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ,
        FILE_SHARE_WRITE, READ_CONTROL, WRITE_DAC,
    },
};

struct Entry {
    file: File,
    kind: AclObject,
    acl: WindowsAcl,
}

fn inspect(database: &Path, exclusive: bool) -> AppResult<(Option<Protection>, Vec<Entry>)> {
    let parent = database.parent().ok_or_else(unsafe_access)?;
    let name = database
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(unsafe_access)?;
    let mut fingerprint = Sha256::new();
    let mut entries = Vec::new();
    let mut scope = AppStorageProtection::DatabaseFiles;
    // Bind missing sidecars as well as each existing object's identity and DACL.
    for (index, path) in [
        parent.to_owned(),
        database.to_owned(),
        parent.join(format!("{name}-wal")),
        parent.join(format!("{name}-shm")),
        parent.join(format!("{name}-journal")),
    ]
    .into_iter()
    .enumerate()
    {
        crate::safe_file::ensure_regular_or_missing(if index == 0 { database } else { &path })?;
        let kind = if index == 0 {
            AclObject::ParentDirectory
        } else {
            AclObject::File
        };
        let mut options = OpenOptions::new();
        options
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS);
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
        fingerprint.update([index as u8]);
        let file = match options.open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound && index >= 2 => {
                fingerprint.update([0]);
                continue;
            }
            Err(_) => return Err(unsafe_access()),
        };
        fingerprint.update([1]);
        let metadata = file.metadata().map_err(|_| unsafe_access())?;
        if (index == 0 && !metadata.is_dir()) || (index != 0 && !metadata.is_file()) {
            return Err(unsafe_access());
        }
        let acl = windows_acl(&file, kind)?;
        let id = identity(&file)?;
        fingerprint.update(id.as_bytes());
        fingerprint.update([u8::from(acl.protected)]);
        fingerprint.update(acl.inherited.to_le_bytes());
        for word in &acl.original {
            fingerprint.update(word.to_le_bytes());
        }
        if acl.access == StorageAccess::Private {
            continue;
        }
        drop(file);
        // Request WRITE_DAC only for objects that actually need a change.
        // Preview checks the right without changing permissions. Apply also
        // excludes existing data readers before protecting a shared file.
        let access = READ_CONTROL | WRITE_DAC | FILE_READ_ATTRIBUTES;
        options.access_mode(if index == 0 {
            access
        } else {
            access | FILE_READ_DATA
        });
        if exclusive {
            options.share_mode(0);
        }
        let file = options.open(&path).map_err(|error| {
            match error.raw_os_error().map(|code| code as u32) {
                Some(ERROR_LOCK_VIOLATION | ERROR_SHARING_VIOLATION) => AppError::Busy,
                _ => unsafe_access(),
            }
        })?;
        let current = windows_acl(&file, kind)?;
        if identity(&file)? != id
            || current.original != acl.original
            || current.protected != acl.protected
            || current.inherited != acl.inherited
        {
            return Err(AppError::PlanChanged);
        }
        if kind == AclObject::File {
            let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
            if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
                || info.nNumberOfLinks != 1
            {
                return Err(unsafe_access());
            }
        } else {
            scope = if acl.protect_inheritance && !acl.protected {
                AppStorageProtection::ProtectDirectoryInheritance
            } else {
                AppStorageProtection::DatabaseFilesAndInheritance
            };
        }
        entries.push(Entry { file, kind, acl });
    }
    let plan = (!entries.is_empty()).then(|| Protection {
        fingerprint: format!("{:x}", fingerprint.finalize()),
        scope,
    });
    Ok((plan, entries))
}

fn set_acl(file: &File, words: &[u32], protected: bool, inherited: u16) -> AppResult<()> {
    let descriptor = SECURITY_DESCRIPTOR {
        Revision: 1,
        Control: SE_DACL_PRESENT | inherited | if protected { SE_DACL_PROTECTED } else { 0 },
        Dacl: words.as_ptr().cast::<ACL>().cast_mut(),
        ..Default::default()
    };
    let mut relative =
        vec![0u32; words.len() + std::mem::size_of::<SECURITY_DESCRIPTOR>().div_ceil(4)];
    let mut length = (relative.len() * 4) as u32;
    if unsafe {
        MakeSelfRelativeSD(
            std::ptr::from_ref(&descriptor).cast_mut().cast(),
            relative.as_mut_ptr().cast(),
            &mut length,
        )
    } == 0
    {
        return Err(unsafe_access());
    }
    // Set only the pinned object. Tree-propagating file ACL APIs also rewrite
    // existing CLI files in this directory, outside the publication scope.
    if unsafe {
        NtSetSecurityObject(
            file.as_raw_handle(),
            DACL_SECURITY_INFORMATION,
            relative.as_mut_ptr().cast(),
        )
    } < 0
    {
        return Err(unsafe_access());
    }
    Ok(())
}

pub(super) fn review(path: &Path) -> AppResult<Option<Protection>> {
    inspect(path, false).map(|(plan, _)| plan)
}

pub(super) fn apply(
    expected: &Protection,
    path: &Path,
    authorize: impl Fn() -> AppResult<()>,
) -> AppResult<()> {
    let (live, entries) = inspect(path, true)?;
    if live.as_ref() != Some(expected) {
        return Err(AppError::PlanChanged);
    }
    let mut changed = 0;
    let applied = entries.iter().try_for_each(|entry| {
        authorize()?;
        let current = windows_acl(&entry.file, entry.kind)?;
        if current.original != entry.acl.original
            || current.protected != entry.acl.protected
            || current.inherited != entry.acl.inherited
        {
            return Err(AppError::PlanChanged);
        }
        set_acl(
            &entry.file,
            &entry.acl.revised,
            entry.acl.protect_inheritance || entry.acl.protected,
            entry.acl.inherited,
        )?;
        changed += 1;
        windows_acl(&entry.file, entry.kind)?
            .access
            .require_private()
    });
    if let Err(error) = applied {
        // No provider data has been written. Restore only ACLs that still
        // match this preparation step, including their inheritance state.
        for entry in entries[..changed].iter().rev() {
            let live = windows_acl(&entry.file, entry.kind)?;
            if live.original == entry.acl.revised
                && live.protected == (entry.acl.protected || entry.acl.protect_inheritance)
                && live.inherited == entry.acl.inherited
            {
                set_acl(
                    &entry.file,
                    &entry.acl.original,
                    entry.acl.protected,
                    entry.acl.inherited,
                )?;
            }
        }
        return Err(error);
    }
    // Tightening access is durable even if a later database write rolls back.
    drop(entries);
    super::open_guard(path).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::github_app::sqlite::tests::{database, private_root, set_test_dacl};

    const SHARED_DIR: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;OW)(A;OICI;FRFX;;;BU)";
    const SHARED_FILE: &str = "D:P(A;;FA;;;SY)(A;;FA;;;OW)(A;;FRFX;;;BU)";

    fn file_acl(path: &Path) -> WindowsAcl {
        windows_acl(&File::open(path).unwrap(), AclObject::File).unwrap()
    }

    #[test]
    fn cancelling_a_partial_preparation_preserves_existing_access() {
        let dir = private_root();
        let path = dir.path().join("data.db");
        database(&path);
        set_test_dacl(dir.path(), SHARED_DIR);
        let file = dir.path().join("cli-public.json");
        std::fs::write(&file, b"cli").unwrap();
        let before = file_acl(&file);
        set_test_dacl(&path, SHARED_FILE);
        let reviewed = review(&path).unwrap().unwrap();
        let approvals = std::cell::Cell::new(0);
        let result = apply(&reviewed, &path, || {
            approvals.set(approvals.get() + 1);
            if approvals.get() == 1 {
                Ok(())
            } else {
                Err(AppError::PlanChanged)
            }
        });
        assert!(matches!(result, Err(AppError::PlanChanged)));
        assert_eq!(approvals.get(), 2);
        assert!(review(&path).unwrap().as_ref() == Some(&reviewed));
        assert_eq!(before.original, file_acl(&file).original);
    }

    #[test]
    fn protection_is_scoped_to_database_files_and_future_inheritance() {
        let dir = private_root();
        let path = dir.path().join("data.db");
        database(&path);
        set_test_dacl(dir.path(), SHARED_DIR);
        set_test_dacl(&path, SHARED_FILE);
        let unrelated = dir.path().join("cli-settings.json");
        let subdir = dir.path().join("cli");
        std::fs::create_dir(&subdir).unwrap();
        let nested = subdir.join("existing.json");
        std::fs::write(&unrelated, b"cli").unwrap();
        std::fs::write(&nested, b"cli").unwrap();
        let before = [file_acl(&unrelated).original, file_acl(&nested).original];
        assert!(file_acl(&unrelated).access == StorageAccess::CatalogOnly);
        for suffix in ["-wal", "-shm", "-journal"] {
            std::fs::write(dir.path().join(format!("data.db{suffix}")), []).unwrap();
        }
        let reviewed = review(&path).unwrap().unwrap();
        assert_eq!(
            reviewed.scope,
            AppStorageProtection::DatabaseFilesAndInheritance
        );
        let checked = inspect(&path, true)
            .expect("exclusive inspection of SQLite files")
            .0;
        assert!(
            checked.as_ref() == Some(&reviewed),
            "exclusive snapshot matches"
        );
        let applied = apply(&reviewed, &path, || Ok(()));
        assert_eq!(
            before,
            [file_acl(&unrelated).original, file_acl(&nested).original]
        );
        applied.unwrap();
        assert!(review(&path).unwrap().is_none());
        for suffix in ["-wal", "-shm", "-journal"] {
            let sidecar = dir.path().join(format!("data.db{suffix}"));
            assert!(file_acl(&sidecar).access == StorageAccess::Private);
            std::fs::remove_file(&sidecar).unwrap();
            std::fs::write(&sidecar, []).unwrap();
            assert!(file_acl(&sidecar).access == StorageAccess::Private);
        }
        let later_nested = subdir.join("another.json");
        std::fs::write(&later_nested, []).unwrap();
        assert!(file_acl(&later_nested).access == StorageAccess::CatalogOnly);
    }

    #[test]
    fn stale_acl_reviews_open_readers_and_hard_links_never_authorize_changes() {
        let dir = private_root();
        let path = dir.path().join("data.db");
        database(&path);
        set_test_dacl(&path, SHARED_FILE);
        let reviewed = review(&path).unwrap().unwrap();
        assert_eq!(reviewed.scope, AppStorageProtection::DatabaseFiles);
        let reader = File::open(&path).unwrap();
        assert!(apply(&reviewed, &path, || Ok(())).is_err());
        drop(reader);
        std::fs::write(dir.path().join("data.db-journal"), []).unwrap();
        assert!(matches!(
            apply(&reviewed, &path, || Ok(())),
            Err(AppError::PlanChanged)
        ));
        assert!(file_acl(&path).access == StorageAccess::CatalogOnly);
        let reviewed = review(&path).unwrap().unwrap();
        assert!(apply(&reviewed, &path, || Err(AppError::PlanChanged)).is_err());
        std::fs::hard_link(&path, dir.path().join("unrelated.db")).unwrap();
        assert!(review(&path).is_err());
        assert!(apply(&reviewed, &path, || Ok(())).is_err());
        assert!(file_acl(&path).access == StorageAccess::CatalogOnly);
    }

    #[test]
    fn inherited_read_sharing_is_corrected_within_the_app_directory() {
        let root = private_root();
        set_test_dacl(
            root.path(),
            "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;OW)(A;OICI;FR;;;AU)",
        );
        let app = root.path().join(".copilot");
        let sibling = root.path().join("sibling");
        std::fs::create_dir(&app).unwrap();
        std::fs::create_dir(&sibling).unwrap();
        let db = app.join("data.db");
        std::fs::write(&db, b"fixture").unwrap();
        let plan = review(&db).unwrap().unwrap();
        assert_ne!(plan.scope, AppStorageProtection::DatabaseFiles);
        apply(&plan, &db, || Ok(())).unwrap();
        let journal = app.join("data.db-journal");
        std::fs::write(&journal, []).unwrap();
        assert!(file_acl(&journal).access == StorageAccess::Private);
        let other = sibling.join("other");
        std::fs::write(&other, []).unwrap();
        assert!(file_acl(&other).access == StorageAccess::CatalogOnly);
    }
}
