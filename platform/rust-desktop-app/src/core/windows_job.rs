use std::os::windows::io::AsRawHandle;

pub(super) struct ChildJobGuard(windows_sys::Win32::Foundation::HANDLE);

// SAFETY: Win32 job handles are kernel object handles safe to move between threads.
unsafe impl Send for ChildJobGuard {}

impl ChildJobGuard {
    pub(super) fn attach(child: &std::process::Child) -> Option<Self> {
        use std::ptr;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
            JobObjectExtendedLimitInformation, QueryInformationJobObject,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        // SAFETY: creating an anonymous job object with KILL_ON_JOB_CLOSE and assigning our owned child.
        unsafe {
            let job = CreateJobObjectW(ptr::null(), ptr::null());
            if job.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok_info = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok_info == 0 {
                CloseHandle(job);
                return None;
            }
            let ok_assign = AssignProcessToJobObject(job, child.as_raw_handle());
            if ok_assign == 0 {
                CloseHandle(job);
                return None;
            }
            // Confirm containment of this exact process handle and the job's
            // actual kill-on-close flag; an assignment call alone is not proof.
            let mut in_job = 0;
            let mut actual: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            let member = IsProcessInJob(child.as_raw_handle(), job, &mut in_job);
            let limits = QueryInformationJobObject(
                job, JobObjectExtendedLimitInformation, &mut actual as *mut _ as *mut _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ptr::null_mut(),
            );
            if member == 0 || in_job == 0 || limits == 0 ||
                actual.BasicLimitInformation.LimitFlags & JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE == 0
            {
                // May terminate the child after assignment. Its exact Child
                // remains with the startup owner for confirmed settlement.
                CloseHandle(job);
                return None;
            }
            Some(Self(job))
        }
    }
}

impl Drop for ChildJobGuard {
    fn drop(&mut self) {
        // SAFETY: handle was created by CreateJobObjectW and owned exclusively by this guard.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}
