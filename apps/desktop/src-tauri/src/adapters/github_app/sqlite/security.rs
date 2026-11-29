//! Access checks for the existing App database and its SQLite sidecars.
use crate::error::{AppError, AppResult};
#[cfg(unix)]
use std::fs;
use std::{
    fs::{File, OpenOptions},
    path::Path,
};
#[cfg(windows)]
mod protection;

/// Native-held review of the current storage identities and access rules.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Protection {
    #[cfg(windows)]
    fingerprint: String,
    pub(super) scope: crate::domain::AppStorageProtection,
}

pub(super) fn review_protection(path: &Path) -> AppResult<Option<Protection>> {
    #[cfg(windows)]
    return protection::review(path);
    #[cfg(not(windows))]
    open_guard(path).map(|_| None)
}

impl Protection {
    pub(super) fn apply(
        &self,
        path: &Path,
        authorize: impl Fn() -> AppResult<()>,
    ) -> AppResult<()> {
        #[cfg(windows)]
        return protection::apply(self, path, authorize);
        #[cfg(not(windows))]
        {
            let _ = (self, path, authorize);
            Err(unsafe_access())
        }
    }
}

fn unsafe_access() -> AppError {
    AppError::UnsafeAppPermissions
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum StorageAccess {
    Private,
    CatalogOnly,
}

impl StorageAccess {
    pub(super) fn require_private(self) -> AppResult<()> {
        match self {
            Self::Private => Ok(()),
            Self::CatalogOnly => Err(unsafe_access()),
        }
    }
}

pub(super) fn open_guard(path: &Path) -> AppResult<File> {
    let (file, access) = inspect(path, false)?;
    access.require_private()?;
    Ok(file)
}

/// Read for native publication planning. Writes still require a private store.
pub(super) fn review_guard(path: &Path) -> AppResult<File> {
    review_access(path).map(|(file, _)| file)
}

pub(super) fn review_access(path: &Path) -> AppResult<(File, StorageAccess)> {
    #[cfg(windows)]
    return inspect(path, false);
    #[cfg(not(windows))]
    open_guard(path).map(|file| (file, StorageAccess::Private))
}

/// Pin the database against concurrent Windows writes during an immutable
/// catalog read. Additional readers may see it, but additional writers are unsafe.
pub(super) fn catalog_guard(path: &Path) -> AppResult<(File, StorageAccess)> {
    inspect(path, true)
}

fn inspect(path: &Path, _catalog: bool) -> AppResult<(File, StorageAccess)> {
    crate::safe_file::ensure_regular_or_missing(path)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
        let sharing = if _catalog {
            FILE_SHARE_READ
        } else {
            FILE_SHARE_READ | FILE_SHARE_WRITE
        };
        options.custom_flags(0x00200000).share_mode(sharing);
    }
    let file = options
        .open(path)
        .map_err(|_| AppError::Config("Cannot open the existing Copilot App database".into()))?;
    let metadata = file.metadata().map_err(|_| unsafe_access())?;
    if !metadata.is_file() || metadata.len() > 2 * 1024 * 1024 * 1024 {
        return Err(unsafe_access());
    }
    let mut access =
        check_access(&file)?.max(check_directory(path.parent().ok_or_else(unsafe_access)?)?);
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = path.with_file_name(format!(
            "{}{}",
            path.file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(unsafe_access)?,
            suffix
        ));
        crate::safe_file::ensure_regular_or_missing(&sidecar)?;
        if sidecar.exists() {
            let sidecar_file = open_nofollow(&sidecar)?;
            if !sidecar_file
                .metadata()
                .map_err(|_| unsafe_access())?
                .is_file()
            {
                return Err(unsafe_access());
            }
            access = access.max(check_access(&sidecar_file)?);
        }
    }
    crate::safe_file::ensure_regular_or_missing(path)?;
    if identity(&file)? != path_identity(path)? {
        return Err(AppError::PlanChanged);
    }
    Ok((file, access))
}

pub(super) fn path_identity(path: &Path) -> AppResult<String> {
    crate::safe_file::ensure_regular_or_missing(path)?;
    let file = open_nofollow(path)?;
    identity(&file)
}

#[cfg(unix)]
pub(super) fn identity(file: &File) -> AppResult<String> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata().map_err(|_| AppError::PlanChanged)?;
    Ok(format!(
        "{}:{}:{}",
        metadata.uid(),
        metadata.dev(),
        metadata.ino()
    ))
}

#[cfg(windows)]
pub(super) fn identity(file: &File) -> AppResult<String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut value: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut value) } == 0
        || value.dwFileAttributes & 0x400 != 0
    {
        return Err(AppError::PlanChanged);
    }
    Ok(format!(
        "{}:{}:{}:{}",
        owner_identity(file)?,
        value.dwVolumeSerialNumber,
        value.nFileIndexHigh,
        value.nFileIndexLow
    ))
}

fn open_nofollow(path: &Path) -> AppResult<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000).share_mode(3);
    }
    options.open(path).map_err(|_| unsafe_access())
}

#[cfg(windows)]
fn owner_identity(file: &File) -> AppResult<String> {
    use std::{os::windows::io::AsRawHandle, ptr};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::{
            Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
            GetLengthSid, IsValidSid, OWNER_SECURITY_INFORMATION,
        },
    };
    let mut owner = ptr::null_mut();
    let mut descriptor = ptr::null_mut();
    if unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut descriptor,
        )
    } != 0
    {
        return Err(unsafe_access());
    }
    let result = (|| {
        if owner.is_null() || unsafe { IsValidSid(owner) } == 0 {
            return Err(unsafe_access());
        }
        let length = unsafe { GetLengthSid(owner) } as usize;
        if length == 0 || length > 256 {
            return Err(unsafe_access());
        }
        Ok(crate::fingerprint::bytes(
            "app-database-owner-v1",
            Some(unsafe { std::slice::from_raw_parts(owner.cast::<u8>(), length) }),
        ))
    })();
    unsafe {
        LocalFree(descriptor);
    }
    result
}

#[cfg(unix)]
fn check_access(file: &File) -> AppResult<StorageAccess> {
    unix_access(file.metadata().map_err(|_| unsafe_access())?)
}

#[cfg(unix)]
fn check_directory(path: &Path) -> AppResult<StorageAccess> {
    crate::safe_file::ensure_regular_or_missing(&path.join(".copilot-byok-manager-path-check"))?;
    unix_access(fs::metadata(path).map_err(|_| unsafe_access())?)
}

#[cfg(unix)]
fn unix_access(value: fs::Metadata) -> AppResult<StorageAccess> {
    use std::os::unix::fs::MetadataExt;
    if value.uid() != unsafe { libc::geteuid() } || value.mode() & 0o022 != 0 {
        return Err(unsafe_access());
    }
    Ok(if value.mode() & 0o077 == 0 {
        StorageAccess::Private
    } else {
        StorageAccess::CatalogOnly
    })
}

#[cfg(windows)]
fn check_directory(path: &Path) -> AppResult<StorageAccess> {
    use std::os::windows::fs::OpenOptionsExt;
    crate::safe_file::ensure_regular_or_missing(&path.join(".copilot-byok-manager-path-check"))?;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(0x02000000 | 0x00200000)
        .open(path)
        .map_err(|_| unsafe_access())?;
    windows_access(&file, AclObject::ParentDirectory)
}

#[cfg(windows)]
fn check_access(file: &File) -> AppResult<StorageAccess> {
    windows_access(file, AclObject::File)
}

#[cfg(windows)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum AclObject {
    File,
    ParentDirectory,
}

#[cfg(windows)]
fn windows_access(file: &File, object: AclObject) -> AppResult<StorageAccess> {
    windows_acl(file, object).map(|acl| acl.access)
}

#[cfg(windows)]
struct WindowsAcl {
    access: StorageAccess,
    original: Vec<u32>,
    revised: Vec<u32>,
    protected: bool,
    inherited: u16,
    protect_inheritance: bool,
}

#[cfg(windows)]
fn windows_acl(file: &File, object: AclObject) -> AppResult<WindowsAcl> {
    use std::{os::windows::io::AsRawHandle, ptr};
    use windows_sys::Wdk::Storage::FileSystem::NtQuerySecurityObject;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, STATUS_BUFFER_TOO_SMALL},
        Security::{
            EqualSid, GetAce, GetSecurityDescriptorControl, GetSecurityDescriptorDacl,
            GetSecurityDescriptorOwner, GetTokenInformation, IsValidAcl, IsValidSid,
            IsWellKnownSid, MapGenericMask, TokenUser, WinBuiltinAdministratorsSid,
            WinCreatorOwnerRightsSid, WinCreatorOwnerSid, WinLocalSystemSid, ACCESS_ALLOWED_ACE,
            ACE_HEADER, ACL, CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, GENERIC_MAPPING,
            INHERITED_ACE, INHERIT_ONLY_ACE, NO_PROPAGATE_INHERIT_ACE, OBJECT_INHERIT_ACE,
            OWNER_SECURITY_INFORMATION, PSID, SE_DACL_PROTECTED, TOKEN_QUERY, TOKEN_USER,
        },
        Storage::FileSystem::{
            FILE_ALL_ACCESS, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
            FILE_READ_ATTRIBUTES, READ_CONTROL, SYNCHRONIZE,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    let mut token = ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(unsafe_access());
    }
    let mut bytes = vec![0u64; 512];
    let mut length = 0;
    let success = unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            bytes.as_mut_ptr().cast(),
            (bytes.len() * 8) as u32,
            &mut length,
        )
    };
    unsafe {
        CloseHandle(token);
    }
    if success == 0 || length as usize > bytes.len() * 8 {
        return Err(unsafe_access());
    }
    let user = unsafe { &*bytes.as_ptr().cast::<TOKEN_USER>() }.User.Sid;
    let mut owner: PSID = ptr::null_mut();
    let mut acl: *mut ACL = ptr::null_mut();
    // Read the stored descriptor of this object. The high-level file security
    // API reconstructs inherited ACEs using the parent's *current* descriptor.
    let information = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let mut required = 0;
    if unsafe {
        NtQuerySecurityObject(
            file.as_raw_handle(),
            information,
            ptr::null_mut(),
            0,
            &mut required,
        )
    } != STATUS_BUFFER_TOO_SMALL
        || !(20..=131072).contains(&required)
    {
        return Err(unsafe_access());
    }
    let mut buffer = vec![0u64; (required as usize).div_ceil(8)];
    let descriptor = buffer.as_mut_ptr().cast();
    let mut present = 0;
    let mut defaulted = 0;
    if unsafe {
        NtQuerySecurityObject(
            file.as_raw_handle(),
            information,
            descriptor,
            (buffer.len() * 8) as u32,
            &mut required,
        )
    } != 0
        || unsafe { GetSecurityDescriptorOwner(descriptor, &mut owner, &mut defaulted) } == 0
        || unsafe { GetSecurityDescriptorDacl(descriptor, &mut present, &mut acl, &mut defaulted) }
            == 0
        || present == 0
    {
        return Err(unsafe_access());
    }
    if owner.is_null()
        || acl.is_null()
        || unsafe { IsValidAcl(acl) == 0 || IsValidSid(owner) == 0 || EqualSid(owner, user) == 0 }
    {
        return Err(unsafe_access());
    }
    let count = unsafe { (*acl).AceCount };
    if count == 0 || count > 128 {
        return Err(unsafe_access());
    }
    // ACLs are DWORD-aligned. Change the private copy used for the review.
    use windows_sys::Win32::Security::{
        AclSizeInformation, GetAclInformation, ACL_SIZE_INFORMATION,
    };
    let mut size: ACL_SIZE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe {
        GetAclInformation(
            acl,
            (&mut size as *mut ACL_SIZE_INFORMATION).cast(),
            std::mem::size_of_val(&size) as u32,
            AclSizeInformation,
        )
    } == 0
    {
        return Err(unsafe_access());
    }
    let acl_len = size.AclBytesInUse as usize;
    if !(std::mem::size_of::<ACL>()..=u16::MAX as usize).contains(&acl_len)
        || !acl_len.is_multiple_of(4)
    {
        return Err(unsafe_access());
    }
    let mut control = 0;
    let mut revision = 0;
    if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0 {
        return Err(unsafe_access());
    }
    let copy_acl = || {
        let mut copy =
            unsafe { std::slice::from_raw_parts(acl.cast::<u32>(), acl_len / 4).to_vec() };
        unsafe { (*copy.as_mut_ptr().cast::<ACL>()).AclSize = acl_len as u16 };
        copy
    };
    let original = copy_acl();
    let protected = control & SE_DACL_PROTECTED != 0;
    let mut protect_inheritance = false;
    let mut has_owner = false;
    let mut access = StorageAccess::Private;
    let file_rights = GENERIC_MAPPING {
        GenericRead: FILE_GENERIC_READ,
        GenericWrite: FILE_GENERIC_WRITE,
        GenericExecute: FILE_GENERIC_EXECUTE,
        GenericAll: FILE_ALL_ACCESS,
    };
    for index in 0..count {
        let mut ace = ptr::null_mut();
        if unsafe { GetAce(acl, index as u32, &mut ace) } == 0 || ace.is_null() {
            return Err(unsafe_access());
        }
        let header = unsafe { &*ace.cast::<ACE_HEADER>() };
        let flags = u32::from(header.AceFlags);
        let effective = flags & INHERIT_ONLY_ACE == 0;
        // OI also applies to the next journal when combined with IO or NP.
        // CI alone applies to subdirectories, not to sibling SQLite files.
        let future_file = object == AclObject::ParentDirectory && flags & OBJECT_INHERIT_ACE != 0;
        if header.AceType == 1 || (!effective && !future_file) {
            continue;
        }
        if header.AceType != 0
            || usize::from(header.AceSize) < std::mem::size_of::<ACCESS_ALLOWED_ACE>()
        {
            return Err(unsafe_access());
        }
        let value = unsafe { &*ace.cast::<ACCESS_ALLOWED_ACE>() };
        let sid = ptr::addr_of!(value.SidStart).cast_mut().cast();
        if unsafe { IsValidSid(sid) } == 0 {
            return Err(unsafe_access());
        }
        let owns = unsafe {
            EqualSid(sid, user) != 0 || IsWellKnownSid(sid, WinCreatorOwnerRightsSid) != 0
        };
        let trusted = owns
            || unsafe {
                IsWellKnownSid(sid, WinLocalSystemSid) != 0
                    || IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0
            };
        has_owner |= effective && owns;
        if trusted {
            continue;
        }
        // CREATOR OWNER is substituted when a child is created. The parent
        // check independently excludes additional principals creating files.
        let inherited_by_other =
            future_file && unsafe { IsWellKnownSid(sid, WinCreatorOwnerSid) == 0 };
        if !effective && !inherited_by_other {
            continue;
        }
        let mut mask = value.Mask;
        unsafe { MapGenericMask(&mut mask, &file_rights) };
        if mask & !(FILE_GENERIC_READ | FILE_GENERIC_EXECUTE) != 0 {
            return Err(unsafe_access());
        }
        if (object == AclObject::File || inherited_by_other)
            && mask & !(FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE) != 0
        {
            access = StorageAccess::CatalogOnly;
            let value = unsafe { &mut *ace.cast::<ACCESS_ALLOWED_ACE>() };
            protect_inheritance |= object == AclObject::File || flags & INHERITED_ACE != 0;
            if object == AclObject::File || (!effective && flags & CONTAINER_INHERIT_ACE == 0) {
                value.Mask = mask & (FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE);
            } else {
                value.Header.AceFlags &= !(OBJECT_INHERIT_ACE as u8);
                if flags & CONTAINER_INHERIT_ACE == 0 {
                    value.Header.AceFlags &= !(NO_PROPAGATE_INHERIT_ACE as u8);
                }
            }
        }
    }
    if !has_owner {
        return Err(unsafe_access());
    }
    Ok(WindowsAcl {
        access,
        original,
        revised: copy_acl(),
        protected,
        inherited: control & windows_sys::Win32::Security::SE_DACL_AUTO_INHERITED,
        protect_inheritance,
    })
}
