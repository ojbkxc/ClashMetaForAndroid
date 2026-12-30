use super::{ProbeFailure as F, ProbeReceipt};
use std::{
    ffi::{c_void, OsStr, OsString},
    fs::{self, File},
    io::{Read, Seek, Write},
    mem::{offset_of, size_of},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization as auth, *},
    Storage::FileSystem::*,
    System::{
        SystemServices::{
            ACCESS_ALLOWED_ACE_TYPE, FILE_PERSISTENT_ACLS, FILE_READ_ONLY_VOLUME,
            FILE_SUPPORTS_HARD_LINKS,
        },
        Threading::*,
        WindowsProgramming::DRIVE_FIXED,
        IO::OVERLAPPED,
    },
};
const LOCK: &str = "probe.lock";
const ACTIVE: &str = "active.bin";
const CANDIDATE: &str = "candidate.bin";
const COLLISION: &str = "collision.bin";
const BACKUP: &str = "backup.bin";
const OLD: &[u8] = b"cmfa Windows synthetic old revision 1";
const NEW: &[u8] = b"cmfa Windows synthetic new revision 2";
const OTHER: &[u8] = b"cmfa Windows synthetic collision";
const MAX_BYTES: usize = 4096;
const MAX_PATH_UNITS: usize = 2048;

struct LocalAllocation(*mut c_void);
impl Drop for LocalAllocation {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Windows allocated the object with LocalAlloc; own it once.
            unsafe {
                LocalFree(self.0);
            }
        }
    }
}
fn raw(f: &File) -> HANDLE {
    f.as_raw_handle()
}
fn error() -> u32 {
    unsafe { GetLastError() }
}
fn wide(s: &OsStr) -> Result<Vec<u16>, F> {
    let mut v = s.encode_wide().collect::<Vec<_>>();
    if v.is_empty() || v.len() > MAX_PATH_UNITS || v.contains(&0) {
        return Err(F::UnsafePath);
    }
    v.push(0);
    Ok(v)
}
fn get_token() -> Result<OwnedHandle, F> {
    let mut t = null_mut();
    // No impersonated token, credential, privilege adjustment or escalation.
    // SAFETY: pseudo current thread and output handle pointer.
    if unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut t) } != 0 {
        unsafe {
            CloseHandle(t);
        }
        return Err(F::UnsafeOwner);
    }
    if error() != ERROR_NO_TOKEN {
        return Err(F::UnsafeOwner);
    }
    // SAFETY: pseudo current process and valid output pointer, QUERY only.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t) } == 0 {
        return Err(F::UnsafeOwner);
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(t) })
}
// Owning aligned native SID buffer, never log or serialize account identity.
struct Owner {
    sid: [u64; 9],
    len: u32,
}
impl Owner {
    fn pointer(&self) -> PSID {
        self.sid.as_ptr().cast_mut().cast()
    }
    fn current() -> Result<Self, F> {
        let t = get_token()?;
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut n = 0;
        // SAFETY: live token and exact native result buffer.
        if unsafe {
            GetTokenInformation(
                t.as_raw_handle(),
                TokenElevation,
                (&mut elevation as *mut TOKEN_ELEVATION).cast(),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut n,
            )
        } == 0
            || n as usize != size_of::<TOKEN_ELEVATION>()
            || elevation.TokenIsElevated != 0
        {
            return Err(F::UnsafeOwner);
        }
        let mut admin = [0u64; 9];
        let mut len = size_of::<[u64; 9]>() as u32;
        let mut member = 0;
        // SAFETY: public well-known Administrators SID, exact aligned buffer;
        // NULL token checks effective token, previously rejected impersonation.
        if unsafe {
            CreateWellKnownSid(
                WinBuiltinAdministratorsSid,
                null_mut(),
                admin.as_mut_ptr().cast(),
                &mut len,
            )
        } == 0
            || unsafe { CheckTokenMembership(null_mut(), admin.as_mut_ptr().cast(), &mut member) }
                == 0
            || member != 0
        {
            return Err(F::UnsafeOwner);
        }
        let mut needed = 0;
        // SAFETY: size discovery with no result buffer.
        unsafe {
            GetTokenInformation(t.as_raw_handle(), TokenUser, null_mut(), 0, &mut needed);
        }
        if needed < size_of::<TOKEN_USER>() as u32 || needed > 4096 {
            return Err(F::UnsafeOwner);
        }
        let mut b = vec![0usize; (needed as usize).div_ceil(size_of::<usize>())];
        let mut actual = 0;
        if unsafe {
            GetTokenInformation(
                t.as_raw_handle(),
                TokenUser,
                b.as_mut_ptr().cast(),
                needed,
                &mut actual,
            )
        } == 0
            || actual > needed
            || actual < size_of::<TOKEN_USER>() as u32
        {
            return Err(F::UnsafeOwner);
        }
        // SAFETY: successful native TokenUser request in aligned buffer.
        let user = unsafe { &*b.as_ptr().cast::<TOKEN_USER>() };
        let p = user.User.Sid;
        let start = b.as_ptr() as usize;
        let addr = p as usize;
        if p.is_null()
            || addr < start
            || addr
                .checked_add(8)
                .is_none_or(|x| x > start + actual as usize)
        {
            return Err(F::UnsafeOwner);
        }
        // Native SID is bounded by returned TokenUser allocation.
        let sub = unsafe { *(p.cast::<u8>().add(1)) } as usize;
        let size = 8usize.checked_add(4 * sub).ok_or(F::UnsafeOwner)?;
        if size > SECURITY_MAX_SID_SIZE as usize
            || addr
                .checked_add(size)
                .is_none_or(|x| x > start + actual as usize)
            || unsafe { IsValidSid(p) } == 0
            || unsafe { GetLengthSid(p) } as usize != size
            || [WinLocalSystemSid, WinLocalServiceSid, WinNetworkServiceSid]
                .into_iter()
                .any(|k| unsafe { IsWellKnownSid(p, k) } != 0)
        {
            return Err(F::UnsafeOwner);
        }
        let mut out = Self {
            sid: [0; 9],
            len: size as u32,
        };
        // SAFETY: validated length and aligned fixed buffer.
        unsafe {
            std::ptr::copy_nonoverlapping(p.cast::<u8>(), out.sid.as_mut_ptr().cast(), size);
        }
        Ok(out)
    }
    fn sddl(&self, #[cfg(test)] broad_fixture: bool) -> Result<LocalAllocation, F> {
        let mut p = null_mut();
        // SAFETY: verified owned SID and native allocated output.
        if unsafe { auth::ConvertSidToStringSidW(self.pointer(), &mut p) } == 0 || p.is_null() {
            return Err(F::UnsafeDacl);
        }
        let sid_text = LocalAllocation(p.cast());
        let mut n = 0usize;
        // Valid SID string is short and NUL-terminated; hard bound.
        while n < 256 && unsafe { *p.add(n) } != 0 {
            n += 1;
        }
        if n == 256 {
            return Err(F::UnsafeDacl);
        }
        let text = String::from_utf16(unsafe { std::slice::from_raw_parts(p, n) })
            .map_err(|_| F::UnsafeDacl)?;
        if !text.starts_with("S-1-")
            || text
                .bytes()
                .any(|b| !b.is_ascii_digit() && !b"-S".contains(&b))
        {
            return Err(F::UnsafeDacl);
        }
        drop(sid_text);
        // Only exact current user Full Access, explicitly protected DACL,
        // no inherited ACE; broad_fixture used solely by the native test.
        let desc = format!("O:{text}D:P(A;;FA;;;{text})");
        #[cfg(test)]
        let desc = if broad_fixture {
            format!("{desc}(A;;FR;;;WD)")
        } else {
            desc
        };
        let w = wide(OsStr::new(&desc))?;
        let mut sd = null_mut();
        if unsafe {
            auth::ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w.as_ptr(),
                auth::SDDL_REVISION_1,
                &mut sd,
                null_mut(),
            )
        } == 0
            || sd.is_null()
        {
            return Err(F::UnsafeDacl);
        }
        Ok(LocalAllocation(sd))
    }
    fn check(&self, h: HANDLE) -> Result<(), F> {
        let mut owner = null_mut();
        let mut dacl = null_mut();
        let mut sd = null_mut();
        // SAFETY: live file handle, READ_CONTROL, valid outputs. Never request
        // SACL or privileges; memory is released by LocalFree.
        let status = unsafe {
            auth::GetSecurityInfo(
                h,
                auth::SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut sd,
            )
        };
        let _guard = LocalAllocation(sd);
        if status != ERROR_SUCCESS
            || sd.is_null()
            || owner.is_null()
            || dacl.is_null()
            || unsafe { IsValidSid(owner) } == 0
            || unsafe { EqualSid(owner, self.pointer()) } == 0
        {
            return Err(F::UnsafeDacl);
        }
        let mut ctrl = 0;
        let mut revision = 0;
        let mut present = 0;
        let mut defaulted = 0;
        let mut checked = null_mut();
        if unsafe { GetSecurityDescriptorControl(sd, &mut ctrl, &mut revision) } == 0
            || ctrl & SE_DACL_PROTECTED == 0
            || ctrl & SE_DACL_PRESENT == 0
            || unsafe { GetSecurityDescriptorDacl(sd, &mut present, &mut checked, &mut defaulted) }
                == 0
            || present == 0
            || defaulted != 0
            || checked != dacl
            || unsafe { IsValidAcl(dacl) } == 0
        {
            return Err(F::UnsafeDacl);
        }
        let mut info = ACL_SIZE_INFORMATION::default();
        if unsafe {
            GetAclInformation(
                dacl,
                (&mut info as *mut ACL_SIZE_INFORMATION).cast(),
                size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        } == 0
            || info.AceCount != 1
            || info.AclBytesInUse > 4096
        {
            return Err(F::UnsafeDacl);
        }
        let mut ace = null_mut();
        if unsafe { GetAce(dacl, 0, &mut ace) } == 0 || ace.is_null() {
            return Err(F::UnsafeDacl);
        }
        // Validated one simple allow ACE with bounded declared size.
        let header = unsafe { &*ace.cast::<ACE_HEADER>() };
        let required = offset_of!(ACCESS_ALLOWED_ACE, SidStart) + self.len as usize;
        if header.AceType as u32 != ACCESS_ALLOWED_ACE_TYPE
            || header.AceFlags != 0
            || header.AceSize as usize != required
        {
            return Err(F::UnsafeDacl);
        }
        let a = unsafe { &*ace.cast::<ACCESS_ALLOWED_ACE>() };
        let sid: PSID = unsafe {
            ace.cast::<u8>()
                .add(offset_of!(ACCESS_ALLOWED_ACE, SidStart))
                .cast()
        };
        // SID header lies within the checked ACE size; reject malformed
        // subauthority count before passing it back to the native validator.
        let declared = 8 + 4 * unsafe { *sid.cast::<u8>().add(1) } as usize;
        if a.Mask != FILE_ALL_ACCESS
            || declared != self.len as usize
            || unsafe { IsValidSid(sid) } == 0
            || unsafe { GetLengthSid(sid) } != self.len
            || unsafe { EqualSid(sid, self.pointer()) } == 0
        {
            return Err(F::UnsafeDacl);
        }
        Ok(())
    }
}
fn attributes(sd: &LocalAllocation) -> SECURITY_ATTRIBUTES {
    SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: 0,
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Identity {
    volume: u64,
    id: [u8; 16],
    directory: bool,
    len: i64,
    links: u32,
    write: i64,
    change: i64,
}
fn info<T: Default>(h: HANDLE, kind: FILE_INFO_BY_HANDLE_CLASS) -> Result<T, F> {
    let mut value = T::default();
    // SAFETY: caller selects matching native struct; valid buffer/pointer.
    if unsafe {
        GetFileInformationByHandleEx(
            h,
            kind,
            (&mut value as *mut T).cast(),
            size_of::<T>() as u32,
        )
    } == 0
    {
        return Err(F::UnsafePath);
    }
    Ok(value)
}
fn identity(h: HANDLE, directory: bool) -> Result<Identity, F> {
    if unsafe { GetFileType(h) } != FILE_TYPE_DISK {
        return Err(F::UnsafePath);
    }
    let attr: FILE_ATTRIBUTE_TAG_INFO = info(h, FileAttributeTagInfo)?;
    if attr.FileAttributes
        & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE | FILE_ATTRIBUTE_OFFLINE)
        != 0
        || attr.ReparseTag != 0
        || (attr.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
    {
        return Err(F::UnsafePath);
    }
    let id: FILE_ID_INFO = info(h, FileIdInfo)?;
    let std: FILE_STANDARD_INFO = info(h, FileStandardInfo)?;
    let basic: FILE_BASIC_INFO = info(h, FileBasicInfo)?;
    if id.FileId.Identifier == [0; 16]
        || std.DeletePending
        || std.Directory != directory
        || !directory
            && (std.NumberOfLinks != 1 || std.EndOfFile < 0 || std.EndOfFile > MAX_BYTES as i64)
    {
        return Err(F::UnsafePath);
    }
    Ok(Identity {
        volume: id.VolumeSerialNumber,
        id: id.FileId.Identifier,
        directory,
        len: std.EndOfFile,
        links: std.NumberOfLinks,
        write: basic.LastWriteTime,
        change: basic.ChangeTime,
    })
}
fn same_object(a: Identity, b: Identity) -> bool {
    a.volume == b.volume && a.id == b.id && a.directory == b.directory
}
fn final_path(h: HANDLE, path: &Path) -> Result<(), F> {
    let mut b = [0u16; MAX_PATH_UNITS + 1];
    // SAFETY: valid file handle, bounded native writable utf-16 buffer.
    let n = unsafe {
        GetFinalPathNameByHandleW(
            h,
            b.as_mut_ptr(),
            b.len() as u32,
            FILE_NAME_NORMALIZED | VOLUME_NAME_DOS,
        )
    } as usize;
    if n == 0 || n >= b.len() || OsString::from_wide(&b[..n]) != path.as_os_str() {
        return Err(F::UnsafePath);
    }
    Ok(())
}
fn local_ntfs(h: HANDLE, drive: u8) -> Result<(), F> {
    let root = [drive as u16, b':' as u16, b'\\' as u16, 0];
    if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
        return Err(F::UnsafeVolume);
    }
    let mut name = [0u16; 32];
    let mut flags = 0u32;
    // SAFETY: live handle and bounded writable buffers; unneeded outputs null.
    if unsafe {
        GetVolumeInformationByHandleW(
            h,
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut flags,
            name.as_mut_ptr(),
            name.len() as u32,
        )
    } == 0
    {
        return Err(F::UnsafeVolume);
    }
    let n = name.iter().position(|&v| v == 0).ok_or(F::UnsafeVolume)?;
    if String::from_utf16_lossy(&name[..n]) != "NTFS"
        || flags & FILE_PERSISTENT_ACLS == 0
        || flags & FILE_SUPPORTS_HARD_LINKS == 0
        || flags & FILE_READ_ONLY_VOLUME != 0
    {
        return Err(F::UnsafeVolume);
    }
    Ok(())
}
fn open(
    path: &Path,
    access: u32,
    share: u32,
    create: bool,
    directory: bool,
    sd: Option<&SECURITY_ATTRIBUTES>,
) -> Result<File, F> {
    let w = wide(path.as_os_str())?;
    let flags = FILE_FLAG_OPEN_REPARSE_POINT
        | if directory {
            FILE_FLAG_BACKUP_SEMANTICS
        } else {
            FILE_FLAG_WRITE_THROUGH | FILE_ATTRIBUTE_NORMAL
        };
    // SAFETY: canonical local path from checked ancestors, explicit access/share,
    // native OPEN_EXISTING/CREATE_NEW only, no inherited privileges.
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            access,
            share,
            sd.map_or(null(), |v| v),
            if create { CREATE_NEW } else { OPEN_EXISTING },
            flags,
            null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(
            if [ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS].contains(&error()) {
                F::Conflict
            } else {
                F::Io
            },
        );
    }
    Ok(unsafe { File::from_raw_handle(h) })
}
struct Root {
    path: PathBuf,
    // Hold every ancestor including root without share-delete.
    // Prevent pathname substitution through ordinary rename/deletion while
    // using native Win32 path operations in this point-in-time probe.
    chain: Vec<(PathBuf, File, Identity)>,
    owner: Owner,
    drive: u8,
}
impl Root {
    fn open(path: &Path) -> Result<Self, F> {
        let owner = Owner::current()?;
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return Err(F::UnsafePath);
        };
        let Prefix::VerbatimDisk(drive) = prefix.kind() else {
            return Err(F::UnsafePath);
        };
        if !path.is_absolute()
            || path
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
            || path.canonicalize().map_err(|_| F::UnsafePath)? != path
        {
            return Err(F::UnsafePath);
        }
        let mut paths: Vec<_> = path
            .ancestors()
            .filter(|p| p.has_root())
            .map(Path::to_path_buf)
            .collect();
        paths.reverse();
        if paths.len() < 2 || paths.len() > 64 {
            return Err(F::UnsafePath);
        }
        let mut chain = Vec::new();
        for p in paths {
            // No delete sharing, no changes to ancestor permissions.
            let access = if p == path {
                GENERIC_READ | GENERIC_WRITE | FILE_TRAVERSE | READ_CONTROL
            } else {
                FILE_READ_ATTRIBUTES
            };
            let f = open(
                &p,
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                false,
                true,
                None,
            )
            .map_err(|_| F::UnsafePath)?;
            let id = identity(raw(&f), true)?;
            final_path(raw(&f), &p)?;
            if p == path {
                owner.check(raw(&f))?;
                local_ntfs(raw(&f), drive)?;
            }
            chain.push((p, f, id));
        }
        let root = Self {
            path: path.to_owned(),
            chain,
            owner,
            drive,
        };
        root.visible()?;
        Ok(root)
    }
    fn entry(&self) -> &File {
        &self.chain.last().expect("nonempty root chain").1
    }
    fn visible(&self) -> Result<(), F> {
        for (path, handle, id) in &self.chain {
            if !same_object(*id, identity(raw(handle), true).map_err(|_| F::Uncertain)?)
                || final_path(raw(handle), path).is_err()
            {
                return Err(F::Uncertain);
            }
            let witness = open(
                path,
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                false,
                true,
                None,
            )
            .map_err(|_| F::Uncertain)?;
            if !same_object(
                *id,
                identity(raw(&witness), true).map_err(|_| F::Uncertain)?,
            ) || final_path(raw(&witness), path).is_err()
            {
                return Err(F::Uncertain);
            }
        }
        self.owner
            .check(raw(self.entry()))
            .map_err(|_| F::Uncertain)?;
        local_ntfs(raw(self.entry()), self.drive).map_err(|_| F::Uncertain)
    }
    fn name(&self, name: &str) -> Result<PathBuf, F> {
        if ![LOCK, ACTIVE, CANDIDATE, COLLISION, BACKUP].contains(&name) {
            return Err(F::UnsafePath);
        }
        Ok(self.path.join(name))
    }
    fn file(&self, name: &str, create: bool, rename: bool) -> Result<File, F> {
        self.visible()?;
        let p = self.name(name)?;
        let sd = if create {
            Some(self.owner.sddl(
                #[cfg(test)]
                false,
            )?)
        } else {
            None
        };
        let sa = sd.as_ref().map(attributes);
        let access = GENERIC_READ | GENERIC_WRITE | READ_CONTROL | if rename { DELETE } else { 0 };
        let f = open(
            &p,
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            create,
            false,
            sa.as_ref(),
        )?;
        let id = identity(raw(&f), false)?;
        if id.volume != self.chain.last().unwrap().2.volume {
            return Err(F::UnsafeVolume);
        }
        final_path(raw(&f), &p)?;
        self.owner.check(raw(&f))?;
        Ok(f)
    }
    fn flush(file: &File) -> Result<(), F> {
        // SAFETY: opened valid write-capable file handle, ordinary flush only.
        if unsafe { FlushFileBuffers(raw(file)) } == 0 {
            Err(F::Io)
        } else {
            Ok(())
        }
    }
    fn stage(&self, name: &str, bytes: &[u8]) -> Result<(), F> {
        let mut f = self.file(name, true, false)?;
        f.write_all(bytes).map_err(|_| F::Io)?;
        Self::flush(&f)?;
        drop(f);
        self.read_exact(name, bytes)?;
        Ok(())
    }
    fn read_handle(&self, file: &mut File, path: &Path, expected: &[u8]) -> Result<Identity, F> {
        let before = identity(raw(file), false)?;
        let mut b = Vec::with_capacity(MAX_BYTES);
        file.rewind().map_err(|_| F::Io)?;
        file.take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut b)
            .map_err(|_| F::Io)?;
        if b != expected || identity(raw(file), false)? != before {
            return Err(F::Conflict);
        }
        final_path(raw(file), path)?;
        self.owner.check(raw(file))?;
        self.visible()?;
        Ok(before)
    }
    fn read_exact(&self, name: &str, expected: &[u8]) -> Result<Identity, F> {
        let mut f = self.file(name, false, false)?;
        let id = self.read_handle(&mut f, &self.name(name)?, expected)?;
        let check = self.file(name, false, false)?;
        if identity(raw(&check), false)? != id {
            return Err(F::Uncertain);
        }
        Ok(id)
    }
    fn absent(&self, name: &str) -> Result<(), F> {
        match fs::symlink_metadata(self.name(name)?) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Ok(_) => Err(F::Conflict),
            _ => Err(F::Uncertain),
        }
    }
    fn rename(&self, from: &str, to: &str, expected: &[u8], replace: bool) -> Result<Identity, F> {
        self.visible()?;
        let mut f = self.file(from, false, true)?;
        let before = self.read_handle(&mut f, &self.name(from)?, expected)?;
        let name = wide(OsStr::new(to))?;
        if name.len() > 32 || ![ACTIVE].contains(&to) {
            return Err(F::UnsafePath);
        }
        // FILE_RENAME_INFO variable-length inline UTF-16 name with Win64
        // same ABI prefix; no guessed offsets, no cross-volume Copy.
        #[repr(C)]
        struct RenameBuffer {
            flags: u32,
            root: HANDLE,
            length: u32,
            name: [u16; 32],
        }
        const {
            assert!(offset_of!(RenameBuffer, name) == offset_of!(FILE_RENAME_INFO, FileName));
        }
        let mut b = RenameBuffer {
            flags: u32::from(replace),
            root: raw(self.entry()),
            length: ((name.len() - 1) * 2) as u32,
            name: [0; 32],
        };
        b.name[..name.len()].copy_from_slice(&name);
        // SAFETY: live source with DELETE access; matching native ABI,
        // held destination directory and one fixed relative filename.
        let success = unsafe {
            SetFileInformationByHandle(
                raw(&f),
                FileRenameInfo,
                (&b as *const RenameBuffer).cast(),
                (offset_of!(RenameBuffer, name) + name.len() * 2) as u32,
            )
        };
        if success == 0 {
            return Err(
                if !replace && [ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS].contains(&error()) {
                    F::Conflict
                } else {
                    F::Uncertain
                },
            );
        }
        Self::flush(&f).map_err(|_| F::Uncertain)?;
        let after = self
            .read_handle(&mut f, &self.name(to)?, expected)
            .map_err(|_| F::Uncertain)?;
        if !same_object(before, after) {
            return Err(F::Uncertain);
        }
        drop(f);
        let visible = self.read_exact(to, expected).map_err(|_| F::Uncertain)?;
        if !same_object(visible, after) || self.absent(from).is_err() {
            return Err(F::Uncertain);
        }
        Ok(visible)
    }
}
fn try_lock(file: &File) -> Result<(), F> {
    let mut ov = OVERLAPPED::default();
    // SAFETY: synchronous live file handle and valid OVERLAPPED, 1-byte range
    // offset zero; native exclusive nonblocking lock, no wait or retry.
    if unsafe {
        LockFileEx(
            raw(file),
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut ov,
        )
    } != 0
    {
        Ok(())
    } else if error() == ERROR_LOCK_VIOLATION {
        Err(F::LockBusy)
    } else {
        Err(F::Io)
    }
}
struct Lease<'a> {
    root: &'a Root,
    file: File,
    id: Identity,
}
impl<'a> Lease<'a> {
    fn acquire(root: &'a Root, create: bool) -> Result<Self, F> {
        let file = root.file(LOCK, create, false)?;
        try_lock(&file)?;
        let id = identity(raw(&file), false)?;
        Ok(Self { root, file, id })
    }
    fn check(&self) -> Result<(), F> {
        self.root.visible()?;
        let witness = self
            .root
            .file(LOCK, false, false)
            .map_err(|_| F::Uncertain)?;
        if !same_object(
            self.id,
            identity(raw(&self.file), false).map_err(|_| F::Uncertain)?,
        ) || !same_object(
            self.id,
            identity(raw(&witness), false).map_err(|_| F::Uncertain)?,
        ) {
            return Err(F::Uncertain);
        }
        Ok(())
    }
    fn replace(&self, old: &[u8], new: &[u8]) -> Result<(), F> {
        self.check()?;
        let old_id = self.root.read_exact(ACTIVE, old)?;
        let new_id = self.root.read_exact(CANDIDATE, new)?;
        self.root.absent(BACKUP)?;
        self.root.stage(BACKUP, old)?;
        self.check()?;
        // Exact old identity and bytes checked again under single lock.
        if self.root.read_exact(ACTIVE, old)? != old_id
            || self.root.read_exact(CANDIDATE, new)? != new_id
        {
            return Err(F::Conflict);
        }
        // Native same-volume replacement, no MoveFile copy/delete fallback.
        // This is not compare-and-swap against an uncooperative same-UID
        // writer: it is a cooperative exact compare under one held lock.
        let active = self.root.rename(CANDIDATE, ACTIVE, new, true)?;
        if !same_object(active, new_id) {
            return Err(F::Uncertain);
        }
        self.root
            .read_exact(BACKUP, old)
            .map_err(|_| F::Uncertain)?;
        self.check()
    }
}
impl Drop for Lease<'_> {
    fn drop(&mut self) {
        let mut ov = OVERLAPPED::default();
        // SAFETY: unlock only this own live lock handle, exact range; closing
        // the owned handle releases it even if unlock returns error.
        unsafe {
            UnlockFileEx(raw(&self.file), 0, 1, 0, &mut ov);
        }
    }
}
pub(super) fn probe(path: &Path) -> Result<ProbeReceipt, F> {
    let root = Root::open(path)?;
    if fs::read_dir(path)
        .map_err(|_| F::UnsafePath)?
        .next()
        .is_some()
    {
        return Err(F::NotEmpty);
    }
    let lease = Lease::acquire(&root, true)?;
    if try_lock(&root.file(LOCK, false, false)?) != Err(F::LockBusy) {
        return Err(F::Io);
    }
    if !matches!(root.file(LOCK, true, false), Err(F::Conflict)) {
        return Err(F::Uncertain);
    }
    root.stage(CANDIDATE, OLD)?;
    lease.check()?;
    root.rename(CANDIDATE, ACTIVE, OLD, false)?;
    root.stage(COLLISION, OTHER)?;
    lease.check()?;
    if root.rename(COLLISION, ACTIVE, OTHER, false) != Err(F::Conflict) {
        return Err(F::Uncertain);
    }
    root.read_exact(ACTIVE, OLD).map_err(|_| F::Uncertain)?;
    root.read_exact(COLLISION, OTHER)
        .map_err(|_| F::Uncertain)?;
    root.stage(CANDIDATE, NEW)?;
    if lease.replace(b"wrong prior", NEW) != Err(F::Conflict) {
        return Err(F::Uncertain);
    }
    root.absent(BACKUP).map_err(|_| F::Uncertain)?;
    lease.replace(OLD, NEW)?;
    Ok(ProbeReceipt {
        ordinary_owner_and_protected_dacl: true,
        native_lock: true,
        native_exclusive_create_and_rename: true,
        native_locked_replacement: true,
        write_through_and_file_flush: true,
        exact_visible_readback: true,
        directory_durability_verified: false,
        production_store_available: false,
    })
}

#[cfg(test)]
mod tests {
    mod ordinary_child;
    use super::*;
    use std::{
        process::Command,
        sync::{
            atomic::{AtomicUsize, Ordering},
            Mutex,
        },
    };
    static SERIAL: Mutex<()> = Mutex::new(());
    struct Fixture(PathBuf);
    impl Fixture {
        fn new(broad: bool) -> Self {
            let owner =
                Owner::current().expect("ordinary non-elevated native Windows owner required");
            let descriptor = owner.sddl(broad).expect("explicit protected DACL");
            let attrs = attributes(&descriptor);
            let parent = std::env::temp_dir()
                .canonicalize()
                .expect("canonical Windows temp");
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = loop {
                let p = parent.join(format!(
                    "cmfa-windows-probe-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                let w = wide(p.as_os_str()).unwrap();
                // SAFETY: fresh fixed synthetic path; explicit owner-only
                // DACL AT CREATION, except positive synthetic broad-DACL
                // rejection fixture. No admin, no changes to ancestors.
                if unsafe { CreateDirectoryW(w.as_ptr(), &attrs) } != 0 {
                    break p;
                }
                assert_eq!(error(), ERROR_ALREADY_EXISTS, "synthetic mkdir failed");
            };
            Self(path.canonicalize().unwrap())
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    #[test]
    fn ordinary_owner_receipt() {
        // Explicit gate for native hosted CI. If its ambient token is
        // elevated/admin or a service identity, do not run the probe with
        // that token or weaken the gate. No storage is touched in this test.
        assert!(
            Owner::current().is_ok(),
            "non-elevated ordinary Windows owner not available on this runner"
        );
        println!("ordinary non-elevated Windows token confirmed");
    }
    #[test]
    fn native_private_primitives_and_populated_preservation() {
        let _serial = SERIAL.lock().unwrap();
        let f = Fixture::new(false);
        let r = probe(&f.0).expect("actual Windows primitive probe failed");
        assert!(
            r.ordinary_owner_and_protected_dacl
                && r.native_lock
                && r.native_exclusive_create_and_rename
                && r.native_locked_replacement
                && r.write_through_and_file_flush
                && r.exact_visible_readback
        );
        assert!(!r.directory_durability_verified && !r.production_store_available);
        println!("native Windows persistence probe receipt: {r:?}");
        assert_eq!(fs::read(f.0.join(ACTIVE)).unwrap(), NEW);
        assert_eq!(fs::read(f.0.join(BACKUP)).unwrap(), OLD);
        assert_eq!(fs::read(f.0.join(COLLISION)).unwrap(), OTHER);
        assert!(!f.0.join(CANDIDATE).exists());
        assert_eq!(probe(&f.0), Err(F::NotEmpty));
        assert_eq!(fs::read(f.0.join(ACTIVE)).unwrap(), NEW);
    }
    #[test]
    fn native_broad_dacl_rejected_even_with_correct_owner_and_private_name() {
        let _serial = SERIAL.lock().unwrap();
        let f = Fixture::new(true);
        assert_eq!(probe(&f.0), Err(F::UnsafeDacl));
        assert!(fs::read_dir(&f.0).unwrap().next().is_none());
    }
    #[test]
    fn native_broad_file_dacl_inside_private_directory_rejected() {
        let _serial = SERIAL.lock().unwrap();
        let f = Fixture::new(false);
        let root = Root::open(&f.0).unwrap();
        let sd = root.owner.sddl(true).unwrap();
        let sa = attributes(&sd);
        let file = open(
            &f.0.join(ACTIVE),
            GENERIC_READ | GENERIC_WRITE | READ_CONTROL,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            true,
            false,
            Some(&sa),
        )
        .unwrap();
        // Broad grant does not become acceptable merely because the parent
        // directory is otherwise private. Fixed synthetic bytes only.
        let mut file = file;
        file.write_all(OLD).unwrap();
        Root::flush(&file).unwrap();
        drop(file);
        assert!(matches!(
            root.file(ACTIVE, false, false),
            Err(F::UnsafeDacl)
        ));
        assert_eq!(fs::read(f.0.join(ACTIVE)).unwrap(), OLD);
    }
    #[test]
    fn native_hard_link_refused_and_no_overwrite() {
        let _serial = SERIAL.lock().unwrap();
        let f = Fixture::new(false);
        let root = Root::open(&f.0).unwrap();
        root.stage(ACTIVE, OLD).unwrap();
        fs::hard_link(f.0.join(ACTIVE), f.0.join(CANDIDATE))
            .expect("actual NTFS hard-link fixture");
        assert!(matches!(
            root.file(ACTIVE, false, false),
            Err(F::UnsafePath)
        ));
        assert!(matches!(
            root.file(CANDIDATE, false, false),
            Err(F::UnsafePath)
        ));
        fs::remove_file(f.0.join(CANDIDATE)).unwrap();
        assert!(matches!(root.file(ACTIVE, true, false), Err(F::Conflict)));
        assert_eq!(fs::read(f.0.join(ACTIVE)).unwrap(), OLD);
    }
    #[test]
    fn native_root_cannot_be_moved_while_handles_pinned() {
        let _serial = SERIAL.lock().unwrap();
        let f = Fixture::new(false);
        let root = Root::open(&f.0).unwrap();
        // The held root HANDLE has no delete share. A second exact open
        // requesting DELETE must fail with sharing violation.
        let p = wide(f.0.as_os_str()).unwrap();
        let h = unsafe {
            CreateFileW(
                p.as_ptr(),
                DELETE,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                null_mut(),
            )
        };
        assert_eq!(h, INVALID_HANDLE_VALUE);
        assert_eq!(error(), ERROR_SHARING_VIOLATION);
        root.visible().unwrap();
    }
    #[test]
    fn native_noncanonical_path_rejected_without_writes() {
        let _serial = SERIAL.lock().unwrap();
        let f = Fixture::new(false);
        let noncanonical = f.0.join("..").join(f.0.file_name().unwrap());
        assert!(matches!(probe(&noncanonical), Err(F::UnsafePath)));
        assert!(fs::read_dir(&f.0).unwrap().next().is_none());
    }

    #[test]
    fn native_reparse_junction_rejected_without_admin() {
        use windows_sys::Win32::System::{
            Ioctl::FSCTL_SET_REPARSE_POINT, SystemServices::IO_REPARSE_TAG_MOUNT_POINT,
            IO::DeviceIoControl,
        };
        let _serial = SERIAL.lock().unwrap();
        let target = Fixture::new(false);
        // Never recurse through an alias even if any fixture check panics.
        // Only explicit RemoveDirectoryW removes our junction name.
        let alias = std::mem::ManuallyDrop::new(Fixture::new(false));
        let p = target.0.as_os_str().encode_wide().collect::<Vec<_>>();
        let prefix: Vec<u16> = r"\\?\".encode_utf16().collect();
        assert!(p.starts_with(&prefix));
        let print = &p[4..];
        // Native NT substitute prefix + canonical DOS target, both bounded
        // fixed synthetic directories. The junction is never traversed.
        let substitute: Vec<u16> = [92u16, 63, 63, 92]
            .into_iter()
            .chain(print.iter().copied())
            .collect();
        let sub_len = (substitute.len() * 2) as u16;
        let print_len = (print.len() * 2) as u16;
        let data_len = 8usize + sub_len as usize + 2 + print_len as usize + 2;
        let mut b = Vec::with_capacity(8 + data_len);
        b.extend_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
        b.extend_from_slice(&(data_len as u16).to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
        for v in [0u16, sub_len, sub_len + 2, print_len] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        for word in substitute
            .into_iter()
            .chain([0u16])
            .chain(print.iter().copied())
            .chain([0u16])
        {
            b.extend_from_slice(&word.to_le_bytes());
        }
        assert_eq!(b.len(), 8 + data_len);
        let handle = open(
            &alias.0,
            GENERIC_WRITE | FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            false,
            true,
            None,
        )
        .unwrap();
        let mut n = 0;
        // SAFETY: native junction data buffer and live empty fixture dir handle.
        let ok = unsafe {
            DeviceIoControl(
                raw(&handle),
                FSCTL_SET_REPARSE_POINT,
                b.as_ptr().cast(),
                b.len() as u32,
                null_mut(),
                0,
                &mut n,
                null_mut(),
            )
        };
        assert_ne!(
            ok, 0,
            "native NTFS junction fixture unsupported under ordinary owner"
        );
        let tag: FILE_ATTRIBUTE_TAG_INFO = info(raw(&handle), FileAttributeTagInfo).unwrap();
        assert_ne!(tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT, 0);
        assert!(matches!(identity(raw(&handle), true), Err(F::UnsafePath)));
        // Remove only junction name explicitly (never recursive traversal).
        drop(handle);
        let alias_path = alias.0.clone();
        let result = probe(&alias_path);
        let w = wide(alias_path.as_os_str()).unwrap();
        assert_ne!(
            unsafe { RemoveDirectoryW(w.as_ptr()) },
            0,
            "remove own junction"
        );
        // Avoid Fixture Drop trying to recursively remove a junction. The
        // explicit native removal already removed exactly this owned alias.
        assert_eq!(result, Err(F::UnsafePath));
        assert!(fs::read_dir(&target.0).unwrap().next().is_none());
    }
    #[test]
    fn child_lock_receipt() {
        let Some(path) = std::env::var_os("CMFA_WIN_PROBE_CHILD_ROOT") else {
            return;
        };
        let expected = std::env::var("CMFA_WIN_PROBE_CHILD_EXPECT").unwrap();
        let root = Root::open(Path::new(&path)).expect("actual ordinary native child");
        match (expected.as_str(), Lease::acquire(&root, false)) {
            ("busy", Err(F::LockBusy)) => println!("actual-windows-lock-busy"),
            ("free", Ok(_lease)) => println!("actual-windows-lock-acquired"),
            _ => panic!("unexpected real lock outcome"),
        };
    }
    #[test]
    fn actual_native_child_lock_busy_then_reacquire() {
        let _serial = SERIAL.lock().unwrap();
        let f = Fixture::new(false);
        let root = Root::open(&f.0).unwrap();
        let lease = Lease::acquire(&root, true).unwrap();
        let run = |expected: &str, receipt: &str| {
            let out = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "native::tests::child_lock_receipt",
                    "--nocapture",
                ])
                .env("CMFA_WIN_PROBE_CHILD_ROOT", &f.0)
                .env("CMFA_WIN_PROBE_CHILD_EXPECT", expected)
                .output()
                .unwrap();
            assert!(out.status.success(), "actual child lock failure");
            assert!(String::from_utf8_lossy(&out.stdout).contains(receipt));
        };
        run("busy", "actual-windows-lock-busy");
        drop(lease);
        run("free", "actual-windows-lock-acquired");
    }
}
