//! Test-only ordinary-user runner. Never part of the probe library:
//! no account creation, token adjustment, enabling privileges, credential
//! input, desktop changes or fallback to running synthetic fixtures elevated.
use super::*;
use std::{
    mem::{offset_of, size_of, MaybeUninit},
    panic::{catch_unwind, AssertUnwindSafe},
};
use windows_sys::Win32::System::{
    JobObjects::*,
    StationsAndDesktops::*,
    SystemServices::{SE_GROUP_ENABLED, SE_GROUP_USE_FOR_DENY_ONLY},
};
const TOKEN_RIGHTS: u32 = TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY;
const WORKER_OK: u32 = 97;
const WORKER_BAD_BASE: u32 = 160;
const CHECKS: [(&str, fn()); 9] = [
    ("ordinary_owner", ordinary_owner_receipt),
    (
        "native_store_primitives",
        native_private_primitives_and_populated_preservation,
    ),
    (
        "broad_root_dacl",
        native_broad_dacl_rejected_even_with_correct_owner_and_private_name,
    ),
    (
        "broad_file_dacl",
        native_broad_file_dacl_inside_private_directory_rejected,
    ),
    (
        "hard_link_and_no_overwrite",
        native_hard_link_refused_and_no_overwrite,
    ),
    (
        "root_no_delete_share",
        native_root_cannot_be_moved_while_handles_pinned,
    ),
    (
        "noncanonical_path",
        native_noncanonical_path_rejected_without_writes,
    ),
    (
        "actual_junction_rejection",
        native_reparse_junction_rejected_without_admin,
    ),
    (
        "actual_lock_child_busy_and_free",
        actual_native_child_lock_busy_then_reacquire,
    ),
];

#[derive(Clone, Copy, Debug)]
enum Gate {
    UnsafeParent,
    TokenQuery,
    UserOrSessionMismatch,
    ElevatedOrAdmin,
    NotPrimary,
    NewEnabledPrivilege,
    NoLinkedToken,
    RestrictedTokenRejected,
    NoAlreadyEnabledLauncher,
    ExistingDesktopUnavailable,
    ProcessCreate(u32),
    JobUnavailable,
    ChildTokenUnverified,
    ThreadResume,
    ChildTimeout,
    ChildExit(u32),
}
type GResult<T> = Result<T, Gate>;

fn query_scalar<T: Copy>(token: HANDLE, class: TOKEN_INFORMATION_CLASS) -> GResult<T> {
    let mut result = MaybeUninit::<T>::uninit();
    let mut n = 0u32;
    // SAFETY: each call site selects exact Win32 native result type and size.
    if unsafe {
        GetTokenInformation(
            token,
            class,
            result.as_mut_ptr().cast(),
            size_of::<T>() as u32,
            &mut n,
        )
    } == 0
        || n as usize != size_of::<T>()
    {
        return Err(Gate::TokenQuery);
    }
    Ok(unsafe { result.assume_init() })
}
struct Info {
    words: Vec<usize>,
    len: usize,
}
impl Info {
    fn query(token: HANDLE, class: TOKEN_INFORMATION_CLASS) -> GResult<Self> {
        let mut n = 0u32;
        // SAFETY: size probe only.
        unsafe {
            GetTokenInformation(token, class, null_mut(), 0, &mut n);
        }
        if n == 0 || n > 128 * 1024 {
            return Err(Gate::TokenQuery);
        }
        let mut words = vec![0usize; (n as usize).div_ceil(size_of::<usize>())];
        let mut actual = 0;
        if unsafe { GetTokenInformation(token, class, words.as_mut_ptr().cast(), n, &mut actual) }
            == 0
            || actual == 0
            || actual > n
        {
            return Err(Gate::TokenQuery);
        }
        Ok(Self {
            words,
            len: actual as usize,
        })
    }
    fn ptr(&self) -> *const u8 {
        self.words.as_ptr().cast()
    }
    fn value<T: Copy>(&self, offset: usize) -> GResult<T> {
        if offset
            .checked_add(size_of::<T>())
            .is_none_or(|n| n > self.len)
        {
            return Err(Gate::TokenQuery);
        }
        // SAFETY: exact bounded native result field; unaligned reads allowed.
        Ok(unsafe { self.ptr().add(offset).cast::<T>().read_unaligned() })
    }
    fn sid(&self, p: PSID) -> GResult<Vec<u8>> {
        let addr = p as usize;
        let start = self.ptr() as usize;
        let off = addr.checked_sub(start).ok_or(Gate::TokenQuery)?;
        if p.is_null() || off.checked_add(8).is_none_or(|n| n > self.len) {
            return Err(Gate::TokenQuery);
        }
        let sub = self.value::<u8>(off + 1)? as usize;
        let n = 8 + 4 * sub;
        if n > SECURITY_MAX_SID_SIZE as usize || off.checked_add(n).is_none_or(|end| end > self.len)
        {
            return Err(Gate::TokenQuery);
        }
        if unsafe { IsValidSid(p) } == 0 || unsafe { GetLengthSid(p) } as usize != n {
            return Err(Gate::TokenQuery);
        }
        // SAFETY: SID range is inside the validated native allocation.
        Ok(unsafe { std::slice::from_raw_parts(self.ptr().add(off), n) }.to_vec())
    }
}
fn user_sid(token: HANDLE) -> GResult<Vec<u8>> {
    let b = Info::query(token, TokenUser)?;
    let user: TOKEN_USER = b.value(0)?;
    // Reject service identities even for the launch parent; cannot pretend
    // a native service account is a same-user ordinary desktop token.
    let p = user.User.Sid;
    let bytes = b.sid(p)?;
    if [WinLocalSystemSid, WinLocalServiceSid, WinNetworkServiceSid]
        .into_iter()
        .any(|kind| unsafe { IsWellKnownSid(p, kind) } != 0)
    {
        return Err(Gate::UnsafeParent);
    }
    Ok(bytes)
}
fn admin_enabled(token: HANDLE) -> GResult<bool> {
    let b = Info::query(token, TokenGroups)?;
    let count: usize = b.value::<u32>(0)? as usize;
    let offset = offset_of!(TOKEN_GROUPS, Groups);
    if count > 4096
        || offset
            .checked_add(
                count
                    .checked_mul(size_of::<SID_AND_ATTRIBUTES>())
                    .ok_or(Gate::TokenQuery)?,
            )
            .is_none_or(|x| x > b.len)
    {
        return Err(Gate::TokenQuery);
    }
    for i in 0..count {
        let v: SID_AND_ATTRIBUTES = b.value(offset + i * size_of::<SID_AND_ATTRIBUTES>())?;
        b.sid(v.Sid)?;
        if unsafe { IsWellKnownSid(v.Sid, WinBuiltinAdministratorsSid) } != 0
            && v.Attributes & SE_GROUP_ENABLED as u32 != 0
            && v.Attributes & SE_GROUP_USE_FOR_DENY_ONLY as u32 == 0
        {
            return Ok(true);
        }
    }
    Ok(false)
}
// A bounded set of actual already-enabled privileges; never adjust a token.
fn enabled_privileges(token: HANDLE) -> GResult<Vec<(u32, i32)>> {
    let b = Info::query(token, TokenPrivileges)?;
    let count = b.value::<u32>(0)? as usize;
    let start = offset_of!(TOKEN_PRIVILEGES, Privileges);
    if count > 4096
        || start
            .checked_add(
                count
                    .checked_mul(size_of::<LUID_AND_ATTRIBUTES>())
                    .ok_or(Gate::TokenQuery)?,
            )
            .is_none_or(|end| end > b.len)
    {
        return Err(Gate::TokenQuery);
    }
    let mut enabled = Vec::new();
    for i in 0..count {
        let v: LUID_AND_ATTRIBUTES = b.value(start + i * size_of::<LUID_AND_ATTRIBUTES>())?;
        if v.Attributes & SE_PRIVILEGE_ENABLED != 0 {
            enabled.push((v.Luid.LowPart, v.Luid.HighPart));
        }
    }
    Ok(enabled)
}
fn privilege_enabled(enabled: &[(u32, i32)], name: &str) -> bool {
    let w: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut luid = LUID::default();
    // SAFETY: public privilege name and native output; lookup does not enable it.
    (unsafe { LookupPrivilegeValueW(null(), w.as_ptr(), &mut luid) != 0 })
        && enabled.contains(&(luid.LowPart, luid.HighPart))
}
struct Parent {
    token: OwnedHandle,
    user: Vec<u8>,
    session: u32,
    privileges: Vec<(u32, i32)>,
}
impl Parent {
    fn current() -> GResult<Self> {
        // Reuse unchanged no-impersonation process-token read before asking
        // only for rights needed to query/duplicate/restrict this same token.
        let query = get_token().map_err(|_| Gate::UnsafeParent)?;
        let mut raw = null_mut();
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_RIGHTS, &mut raw) } == 0 {
            return Err(Gate::UnsafeParent);
        }
        let token = unsafe { OwnedHandle::from_raw_handle(raw) };
        let user = user_sid(token.as_raw_handle())?;
        if user != user_sid(query.as_raw_handle())? {
            return Err(Gate::UnsafeParent);
        }
        let session = query_scalar(token.as_raw_handle(), TokenSessionId)?;
        let privileges = enabled_privileges(token.as_raw_handle())?;
        Ok(Self {
            token,
            user,
            session,
            privileges,
        })
    }
    fn ordinary(&self, token: HANDLE) -> GResult<()> {
        if user_sid(token)? != self.user
            || query_scalar::<u32>(token, TokenSessionId)? != self.session
        {
            return Err(Gate::UserOrSessionMismatch);
        }
        if query_scalar::<TOKEN_TYPE>(token, TokenType)? != TokenPrimary {
            return Err(Gate::NotPrimary);
        }
        let elevated: TOKEN_ELEVATION = query_scalar(token, TokenElevation)?;
        if elevated.TokenIsElevated != 0 || admin_enabled(token)? {
            return Err(Gate::ElevatedOrAdmin);
        }
        // Defense-in-depth: no enabled privilege absent from ambient parent
        // may appear in the proposed or actual child token.
        if enabled_privileges(token)?
            .iter()
            .any(|v| !self.privileges.contains(v))
        {
            return Err(Gate::NewEnabledPrivilege);
        }
        Ok(())
    }
    fn linked(&self) -> GResult<OwnedHandle> {
        let linked: TOKEN_LINKED_TOKEN = query_scalar(self.token.as_raw_handle(), TokenLinkedToken)
            .map_err(|_| Gate::NoLinkedToken)?;
        if linked.LinkedToken.is_null() {
            return Err(Gate::NoLinkedToken);
        }
        // SAFETY: query returned a newly owned handle.
        let linked = unsafe { OwnedHandle::from_raw_handle(linked.LinkedToken) };
        if query_scalar::<TOKEN_ELEVATION_TYPE>(linked.as_raw_handle(), TokenElevationType)?
            != TokenElevationTypeLimited
        {
            return Err(Gate::NoLinkedToken);
        }
        self.ordinary(linked.as_raw_handle())?;
        let mut token = null_mut();
        // Duplicate actual pre-existing limited token with only launch/query
        // rights, no ADJUST_PRIVILEGES/SET_SESSIONID or identity switch.
        if unsafe {
            DuplicateTokenEx(
                linked.as_raw_handle(),
                TOKEN_RIGHTS,
                null(),
                SecurityIdentification,
                TokenPrimary,
                &mut token,
            )
        } == 0
        {
            return Err(Gate::NoLinkedToken);
        }
        let t = unsafe { OwnedHandle::from_raw_handle(token) };
        self.ordinary(t.as_raw_handle())?;
        Ok(t)
    }
    fn restricted(&self) -> GResult<OwnedHandle> {
        let mut sid = [0u64; 9];
        let mut len = size_of::<[u64; 9]>() as u32;
        if unsafe {
            CreateWellKnownSid(
                WinBuiltinAdministratorsSid,
                null_mut(),
                sid.as_mut_ptr().cast(),
                &mut len,
            )
        } == 0
        {
            return Err(Gate::RestrictedTokenRejected);
        }
        let disabled = SID_AND_ATTRIBUTES {
            Sid: sid.as_mut_ptr().cast(),
            Attributes: 0,
        };
        let mut token = null_mut();
        // Official reduction only. Never SANDBOX_INERT (would weaken app
        // policy), never grant new SID/privilege or alter original token.
        if unsafe {
            CreateRestrictedToken(
                self.token.as_raw_handle(),
                DISABLE_MAX_PRIVILEGE | LUA_TOKEN,
                1,
                &disabled,
                0,
                null(),
                0,
                null(),
                &mut token,
            )
        } == 0
        {
            return Err(Gate::RestrictedTokenRejected);
        }
        let t = unsafe { OwnedHandle::from_raw_handle(token) };
        self.ordinary(t.as_raw_handle())?;
        Ok(t)
    }
}
fn minimal_env() -> GResult<Vec<u16>> {
    // Explicit minimal child environment. No GitHub token, account key,
    // arbitrary caller-specified command, PATH or credentials inherited.
    let temp = std::env::temp_dir()
        .canonicalize()
        .map_err(|_| Gate::UnsafeParent)?;
    let system = std::env::var_os("SystemRoot").ok_or(Gate::UnsafeParent)?;
    let values = [
        ("CMFA_WIN_PROBE_VERIFIED_WORKER", OsString::from("1")),
        ("SystemRoot", system),
        ("TEMP", temp.as_os_str().to_owned()),
        ("TMP", temp.as_os_str().to_owned()),
    ];
    let mut out = Vec::new();
    for (k, v) in values {
        let unit = v.encode_wide().collect::<Vec<_>>();
        if unit.is_empty() || unit.len() > MAX_PATH_UNITS || unit.contains(&0) {
            return Err(Gate::UnsafeParent);
        }
        out.extend(k.encode_utf16());
        out.push('=' as u16);
        out.extend(unit);
        out.push(0);
    }
    out.push(0);
    Ok(out)
}
// Explicit existing station/desktop only. Microsoft documents that leaving
// lpDesktop null in CreateProcessWithTokenW can add access to inherited
// desktop/window-station ACLs. We do not permit that behavior or create or
// modify a desktop/security descriptor. If existing access is insufficient,
// process creation must fail.
fn current_desktop() -> GResult<Vec<u16>> {
    let station = unsafe { GetProcessWindowStation() };
    let desktop = unsafe { GetThreadDesktop(GetCurrentThreadId()) };
    fn name(handle: HANDLE) -> GResult<Vec<u16>> {
        if handle.is_null() {
            return Err(Gate::ExistingDesktopUnavailable);
        }
        let mut result = [0u16; 256];
        let mut bytes = 0u32;
        // SAFETY: borrowed existing object handle, read-only UOI_NAME,
        // exact writable bounded WCHAR buffer. Never close borrowed handle.
        if unsafe {
            GetUserObjectInformationW(
                handle,
                UOI_NAME,
                result.as_mut_ptr().cast(),
                size_of::<[u16; 256]>() as u32,
                &mut bytes,
            )
        } == 0
            || bytes == 0
            || bytes as usize > size_of::<[u16; 256]>()
        {
            return Err(Gate::ExistingDesktopUnavailable);
        }
        let n = result
            .iter()
            .position(|&c| c == 0)
            .ok_or(Gate::ExistingDesktopUnavailable)?;
        if n == 0 || result[..n].contains(&92) {
            return Err(Gate::ExistingDesktopUnavailable);
        }
        Ok(result[..n].to_vec())
    }
    let mut n = name(station)?;
    n.push(92);
    n.extend(name(desktop)?);
    n.push(0);
    Ok(n)
}
fn job() -> GResult<OwnedHandle> {
    // Anonymous bounded lifetime, test-only and affects only our child.
    let raw = unsafe { CreateJobObjectW(null(), null()) };
    if raw.is_null() {
        return Err(Gate::JobUnavailable);
    }
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    } == 0
    {
        return Err(Gate::JobUnavailable);
    }
    Ok(job)
}
struct Suspended {
    process: OwnedHandle,
    thread: OwnedHandle,
    armed: bool,
}
impl Drop for Suspended {
    fn drop(&mut self) {
        if self.armed {
            // Only this specific owned test child's handle. Never terminate
            // by a PID or affect other user processes.
            unsafe {
                TerminateProcess(self.process.as_raw_handle(), 0xBAD);
            }
        }
    }
}
fn spawn(parent: &Parent, token: &OwnedHandle, restricted: bool) -> GResult<Suspended> {
    parent.ordinary(token.as_raw_handle())?;
    // Check current privilege flags again at launch; the earlier snapshot
    // is not an authority to enable or rely on a since-disabled right.
    let launch_enabled = enabled_privileges(parent.token.as_raw_handle())?;
    let exe = std::env::current_exe()
        .and_then(|p| p.canonicalize())
        .map_err(|_| Gate::UnsafeParent)?;
    let application = wide(exe.as_os_str()).map_err(|_| Gate::UnsafeParent)?;
    let environment = minimal_env()?;
    let mut desktop = current_desktop()?;
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: desktop.as_mut_ptr(),
        ..Default::default()
    };
    let flags = CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT;
    let mut pi = PROCESS_INFORMATION::default();
    let make_cmd = || {
        let mut v = vec![34u16];
        v.extend_from_slice(&application[..application.len() - 1]);
        v.extend("\" --ignored --exact native::tests::ordinary_child::verified_ordinary_worker --nocapture".encode_utf16());
        v.push(0);
        v
    };
    let mut last = None;
    // Use only launcher rights already enabled by the host. Do not call any
    // AdjustTokenPrivileges. CreateProcessAsUser can temporarily enable
    // quota/assign-primary rights; only allow it when the applicable rights
    // are already enabled, never rely on automatic privilege enablement.
    if privilege_enabled(&launch_enabled, "SeImpersonatePrivilege") {
        let mut cmd = make_cmd();
        if unsafe {
            CreateProcessWithTokenW(
                token.as_raw_handle(),
                0,
                application.as_ptr(),
                cmd.as_mut_ptr(),
                flags,
                environment.as_ptr().cast(),
                null(),
                &startup,
                &mut pi,
            )
        } != 0
        {
            return own(pi);
        }
        last = Some(error());
    }
    if privilege_enabled(&launch_enabled, "SeIncreaseQuotaPrivilege")
        && (restricted || privilege_enabled(&launch_enabled, "SeAssignPrimaryTokenPrivilege"))
    {
        let mut cmd = make_cmd();
        if unsafe {
            CreateProcessAsUserW(
                token.as_raw_handle(),
                application.as_ptr(),
                cmd.as_mut_ptr(),
                null(),
                null(),
                0,
                flags,
                environment.as_ptr().cast(),
                null(),
                &startup,
                &mut pi,
            )
        } != 0
        {
            return own(pi);
        }
        last = Some(error());
    }
    Err(last.map_or(Gate::NoAlreadyEnabledLauncher, Gate::ProcessCreate))
}
fn own(pi: PROCESS_INFORMATION) -> GResult<Suspended> {
    if pi.hProcess.is_null() || pi.hThread.is_null() {
        if !pi.hProcess.is_null() {
            unsafe {
                TerminateProcess(pi.hProcess, 0xBAD);
                CloseHandle(pi.hProcess);
            }
        }
        if !pi.hThread.is_null() {
            unsafe {
                CloseHandle(pi.hThread);
            }
        }
        return Err(Gate::ChildTokenUnverified);
    }
    Ok(Suspended {
        process: unsafe { OwnedHandle::from_raw_handle(pi.hProcess) },
        thread: unsafe { OwnedHandle::from_raw_handle(pi.hThread) },
        armed: true,
    })
}
fn run_suspended(parent: &Parent, mut child: Suspended) -> GResult<()> {
    // BEFORE first worker instruction, verify actual process token, not only
    // token proposed to process creation. Same account/session, non-elevated,
    // no enabled Administrators membership and no added enabled privilege.
    let mut t = null_mut();
    if unsafe { OpenProcessToken(child.process.as_raw_handle(), TOKEN_QUERY, &mut t) } == 0 {
        return Err(Gate::ChildTokenUnverified);
    }
    let actual = unsafe { OwnedHandle::from_raw_handle(t) };
    // The actual suspended primary thread must not already impersonate
    // any token (including a lower token belonging to a different user).
    let mut thread_token = null_mut();
    if unsafe {
        OpenThreadToken(
            child.thread.as_raw_handle(),
            TOKEN_QUERY,
            1,
            &mut thread_token,
        )
    } != 0
    {
        unsafe {
            CloseHandle(thread_token);
        }
        return Err(Gate::ChildTokenUnverified);
    }
    if error() != ERROR_NO_TOKEN {
        return Err(Gate::ChildTokenUnverified);
    }
    parent
        .ordinary(actual.as_raw_handle())
        .map_err(|_| Gate::ChildTokenUnverified)?;
    // Entire owned child tree bounded to anonymous job; no untracked process
    // launch if hosted nested-job policy denies assignment.
    let job = job()?;
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.process.as_raw_handle()) } == 0
    {
        return Err(Gate::JobUnavailable);
    }
    if unsafe { ResumeThread(child.thread.as_raw_handle()) } != 1 {
        return Err(Gate::ThreadResume);
    }
    if unsafe { WaitForSingleObject(child.process.as_raw_handle(), 240_000) } != WAIT_OBJECT_0 {
        return Err(Gate::ChildTimeout);
    }
    let mut code = 0u32;
    if unsafe { GetExitCodeProcess(child.process.as_raw_handle(), &mut code) } == 0 {
        return Err(Gate::ChildTokenUnverified);
    }
    child.armed = false;
    if code != WORKER_OK {
        return Err(Gate::ChildExit(code));
    }
    println!(
        "verified same-SID non-elevated native ordinary child completed {} exact fixtures",
        CHECKS.len()
    );
    Ok(())
}
fn native_suite() -> Result<(), usize> {
    for (i, (name, check)) in CHECKS.iter().enumerate() {
        if catch_unwind(AssertUnwindSafe(check)).is_err() {
            return Err(i);
        }
        println!("native ordinary check verified: {name}");
    }
    Ok(())
}
#[test]
fn native_fixture_suite() {
    if Owner::current().is_ok() {
        if let Err(i) = native_suite() {
            panic!("ordinary native fixture failed: {}", CHECKS[i].0);
        }
        println!(
            "native ordinary suite verified: path=ambient fixtures={}",
            CHECKS.len()
        );
        return;
    }
    let parent = Parent::current()
        .expect("ordinary child prerequisite: same-user ambient token unavailable");
    // Prefer existing linked limited token. A failed pre-launch attempt may
    // fall back to the explicitly reduced token, not to the original admin.
    for (kind, restricted) in [("linked", false), ("restricted", true)] {
        // Lazily create the fallback token only if linked token failed.
        let candidate = if restricted {
            parent.restricted()
        } else {
            parent.linked()
        };
        let token = match candidate {
            Ok(t) => t,
            Err(e) => {
                println!("ordinary {kind} candidate blocked: {e:?}");
                continue;
            }
        };
        match spawn(&parent, &token, restricted) {
            Ok(child) => match run_suspended(&parent, child) {
                Ok(()) => {
                    println!(
                        "native ordinary suite verified: path={} fixtures={}",
                        if restricted {
                            "restricted"
                        } else {
                            "linked-limited"
                        },
                        CHECKS.len()
                    );
                    return;
                }
                Err(Gate::ChildExit(code)) => {
                    let index = code.checked_sub(WORKER_BAD_BASE).map(|v| v as usize);
                    if let Some((name, _)) = index.and_then(|i| CHECKS.get(i)) {
                        panic!("actual ordinary native child fixture failed: {name}");
                    }
                    panic!("actual ordinary child missing exact completion receipt (exit {code})");
                }
                Err(e) => panic!("ordinary child identity/job/lifetime proof blocked: {e:?}"),
            },
            Err(Gate::ProcessCreate(code)) => {
                println!("ordinary {kind} CreateProcess blocked: Win32 {code}")
            }
            Err(e) => println!("ordinary {kind} child creation blocked: {e:?}"),
        }
    }
    panic!("no verifiable native ordinary Windows child available; elevated results forbidden");
}
#[test]
#[ignore = "invoked explicitly as verified same-SID ordinary child"]
fn verified_ordinary_worker() {
    if std::env::var("CMFA_WIN_PROBE_VERIFIED_WORKER").as_deref() != Ok("1") {
        panic!("worker requires explicit native test launcher");
    }
    // Unchanged actual ordinary-owner gate in this process, including no
    // thread impersonation and CheckTokenMembership of effective identity.
    if Owner::current().is_err() {
        std::process::exit(WORKER_BAD_BASE as i32);
    }
    match native_suite() {
        Ok(()) => std::process::exit(WORKER_OK as i32),
        Err(i) => std::process::exit((WORKER_BAD_BASE + i as u32) as i32),
    }
}
