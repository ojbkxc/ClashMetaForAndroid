//! Local ownership and nonblocking admission for the desktop supervisor.
//! ControlVerified is not a VPN or data-plane readiness attestation.
use std::{
    process::Child,
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        Mutex, MutexGuard, TryLockError,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Starting,
    Stopping,
    ControlVerified,
    Uncertain,
    Stopped,
}
impl Phase {
    pub(crate) fn wire(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Stopping => "stopping",
            Self::ControlVerified => "control-verified",
            Self::Uncertain => "uncertain",
            Self::Stopped => "stopped",
        }
    }
}
pub(crate) struct LifecycleGate {
    operation: Mutex<()>,
    closing: AtomicBool,
    kind: AtomicU8,
}
pub(crate) struct OperationGuard<'a> {
    gate: &'a LifecycleGate,
    _guard: MutexGuard<'a, ()>,
}
impl Drop for OperationGuard<'_> {
    fn drop(&mut self) {
        self.gate.kind.store(0, Ordering::Release);
    }
}
impl LifecycleGate {
    pub(crate) fn new() -> Self {
        Self {
            operation: Mutex::new(()),
            closing: AtomicBool::new(false),
            kind: AtomicU8::new(0),
        }
    }
    pub(crate) fn open(&self) -> bool {
        !self.closing.load(Ordering::Acquire)
    }
    pub(crate) fn close(&self) {
        self.closing.store(true, Ordering::Release);
    }
    pub(crate) fn operation_phase(&self) -> Option<Phase> {
        match self.kind.load(Ordering::Acquire) {
            1 => Some(Phase::Starting),
            2 => Some(Phase::Stopping),
            _ => None,
        }
    }
    fn acquire(&self, kind: u8) -> Result<OperationGuard<'_>, &'static str> {
        let guard = match self.operation.try_lock() {
            Ok(g) => g,
            Err(TryLockError::WouldBlock) => return Err("核心操作正在进行，请稍后重试"),
            Err(TryLockError::Poisoned(_)) => return Err("核心操作状态未能核实"),
        };
        if kind == 1 && !self.open() {
            return Err("应用正在关闭");
        }
        self.kind.store(kind, Ordering::Release);
        Ok(OperationGuard {
            gate: self,
            _guard: guard,
        })
    }
    pub(crate) fn begin_start(&self) -> Result<OperationGuard<'_>, &'static str> {
        self.acquire(1)
    }
    pub(crate) fn begin_stop(&self) -> Result<OperationGuard<'_>, &'static str> {
        self.acquire(2)
    }
}
pub(crate) trait ProcessHandle {
    fn exited(&mut self) -> Result<bool, ()>;
    fn kill_owned(&mut self) -> Result<(), ()>;
}
impl ProcessHandle for Child {
    fn exited(&mut self) -> Result<bool, ()> {
        self.try_wait().map(|v| v.is_some()).map_err(|_| ())
    }
    fn kill_owned(&mut self) -> Result<(), ()> {
        self.kill().map_err(|_| ())
    }
}
pub(crate) fn settle<P: ProcessHandle>(p: &mut P, timeout: Duration) -> Result<(), &'static str> {
    if matches!(p.exited(), Ok(true)) {
        return Ok(());
    }
    let _ = p.kill_owned();
    let due = Instant::now() + timeout;
    loop {
        match p.exited() {
            Ok(true) => return Ok(()),
            Err(()) => return Err("无法核实核心进程停止"),
            Ok(false) => {}
        }
        if Instant::now() >= due {
            return Err("核心停止超时，仍保留进程所有权");
        }
        thread::sleep(Duration::from_millis(20).min(due.saturating_duration_since(Instant::now())));
    }
}
pub(crate) struct ProcessOwner<P: ProcessHandle> {
    child: Option<P>,
    phase: Phase,
}
impl<P: ProcessHandle> ProcessOwner<P> {
    pub(crate) fn new(child: P) -> Self {
        Self {
            child: Some(child),
            phase: Phase::Starting,
        }
    }
    pub(crate) fn phase(&self) -> Phase {
        self.phase
    }
    pub(crate) fn observe(&mut self) -> bool {
        let Some(p) = self.child.as_mut() else {
            return false;
        };
        match p.exited() {
            Ok(false) => self.phase != Phase::Uncertain,
            Ok(true) => {
                self.child.take();
                self.phase = Phase::Stopped;
                false
            }
            Err(()) => {
                self.phase = Phase::Uncertain;
                false
            }
        }
    }
    pub(crate) fn confirm_control(&mut self, now: Instant, due: Instant) -> bool {
        if now >= due || self.phase != Phase::Starting || !self.observe() {
            return false;
        }
        self.phase = Phase::ControlVerified;
        true
    }
    pub(crate) fn take_for_stop(&mut self) -> Option<P> {
        if self.phase == Phase::Stopped {
            return None;
        }
        self.phase = Phase::Stopping;
        self.child.take()
    }
    pub(crate) fn finish_stop(
        &mut self,
        child: P,
        result: Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        match result {
            Ok(()) => {
                self.phase = Phase::Stopped;
                drop(child);
                Ok(())
            }
            Err(e) => {
                debug_assert!(self.child.is_none());
                self.child = Some(child);
                self.phase = Phase::Uncertain;
                Err(e)
            }
        }
    }
}
impl<P: ProcessHandle> Drop for ProcessOwner<P> {
    fn drop(&mut self) {
        if let Some(mut p) = self.child.take() {
            let _ = settle(&mut p, Duration::from_secs(3));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::VecDeque,
        sync::{
            atomic::{AtomicUsize, Ordering as A},
            Arc,
        },
    };
    struct Fake {
        id: u32,
        script: VecDeque<Result<bool, ()>>,
        kills: Arc<AtomicUsize>,
        exits_on_kill: bool,
    }
    impl Fake {
        fn new(
            id: u32,
            script: Vec<Result<bool, ()>>,
            exits_on_kill: bool,
        ) -> (Self, Arc<AtomicUsize>) {
            let kills = Arc::new(AtomicUsize::new(0));
            (
                Self {
                    id,
                    script: script.into(),
                    kills: kills.clone(),
                    exits_on_kill,
                },
                kills,
            )
        }
    }
    impl ProcessHandle for Fake {
        fn exited(&mut self) -> Result<bool, ()> {
            self.script
                .pop_front()
                .unwrap_or_else(|| Ok(self.exits_on_kill && self.kills.load(A::SeqCst) > 0))
        }
        fn kill_owned(&mut self) -> Result<(), ()> {
            self.kills.fetch_add(1, A::SeqCst);
            Ok(())
        }
    }
    #[test]
    fn concurrent_start_stop_fail_busy_and_close_is_permanent() {
        let gate = Arc::new(LifecycleGate::new());
        let first = gate.begin_start().unwrap();
        assert_eq!(gate.operation_phase(), Some(Phase::Starting));
        let g = gate.clone();
        let other = thread::spawn(move || {
            assert!(g.begin_start().is_err());
            assert!(g.begin_stop().is_err());
        });
        other.join().unwrap();
        drop(first);
        assert_eq!(gate.operation_phase(), None);
        let pending = gate.begin_start().unwrap();
        gate.close();
        assert!(!gate.open());
        assert!(gate.begin_start().is_err());
        drop(pending);
        assert!(gate.begin_start().is_err());
        let stop = gate.begin_stop().unwrap();
        assert_eq!(gate.operation_phase(), Some(Phase::Stopping));
        drop(stop);
        assert_eq!(gate.operation_phase(), None);
    }
    #[test]
    fn timeout_never_confirms_and_exact_owner_can_stop() {
        let (fake, kills) = Fake::new(11, vec![], true);
        let mut owner = ProcessOwner::new(fake);
        let now = Instant::now();
        assert!(!owner.confirm_control(now, now));
        assert_eq!(owner.phase(), Phase::Starting);
        let mut p = owner.take_for_stop().unwrap();
        assert_eq!(p.id, 11);
        assert_eq!(owner.phase(), Phase::Stopping);
        assert!(!owner.observe());
        let result = settle(&mut p, Duration::ZERO);
        assert!(owner.finish_stop(p, result).is_ok());
        assert_eq!(owner.phase(), Phase::Stopped);
        assert_eq!(kills.load(A::SeqCst), 1);
    }
    #[test]
    fn poll_failure_never_drops_or_revives_uncertain() {
        let (fake, kills) = Fake::new(22, vec![Err(()), Ok(false), Ok(true)], true);
        let mut owner = ProcessOwner::new(fake);
        assert!(!owner.observe());
        assert_eq!(owner.phase(), Phase::Uncertain);
        let now = Instant::now();
        assert!(!owner.confirm_control(now, now + Duration::from_secs(1)));
        let mut p = owner.take_for_stop().unwrap();
        assert_eq!(p.id, 22);
        let result = settle(&mut p, Duration::ZERO);
        assert!(owner.finish_stop(p, result).is_ok());
        assert_eq!(owner.phase(), Phase::Stopped);
        assert_eq!(kills.load(A::SeqCst), 1);
    }
    #[test]
    fn failed_stop_retains_exact_owner_and_retry_confirms_exit() {
        let (fake, kills) = Fake::new(33, vec![Ok(false), Err(())], true);
        let mut owner = ProcessOwner::new(fake);
        let mut p = owner.take_for_stop().unwrap();
        let result = settle(&mut p, Duration::ZERO);
        assert!(result.is_err());
        assert!(owner.finish_stop(p, result).is_err());
        assert_eq!(owner.phase(), Phase::Uncertain);
        let mut p = owner.take_for_stop().unwrap();
        assert_eq!(p.id, 33);
        let result = settle(&mut p, Duration::ZERO);
        assert!(owner.finish_stop(p, result).is_ok());
        assert_eq!(owner.phase(), Phase::Stopped);
        assert_eq!(kills.load(A::SeqCst), 1);
    }
    #[test]
    fn successful_control_is_retired_on_actual_exit() {
        let (fake, _) = Fake::new(35, vec![Ok(false), Ok(true)], false);
        let mut owner = ProcessOwner::new(fake);
        let now = Instant::now();
        assert!(owner.confirm_control(now, now + Duration::from_secs(1)));
        assert_eq!(owner.phase(), Phase::ControlVerified);
        assert!(!owner.observe());
        assert_eq!(owner.phase(), Phase::Stopped);
        assert!(owner.take_for_stop().is_none());
    }
    #[test]
    fn kill_without_observed_exit_is_timeout() {
        let (mut fake, kills) = Fake::new(44, vec![], false);
        assert!(settle(&mut fake, Duration::ZERO).is_err());
        assert_eq!(kills.load(A::SeqCst), 1);
    }
    #[test]
    fn final_drop_best_effort_stops_owned_child() {
        let (fake, kills) = Fake::new(55, vec![], true);
        let owner = ProcessOwner::new(fake);
        drop(owner);
        assert_eq!(kills.load(A::SeqCst), 1);
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn real_owned_synthetic_child_stops_exactly() {
        let child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let mut owner = ProcessOwner::new(child);
        let mut p = owner.take_for_stop().unwrap();
        let result = settle(&mut p, Duration::from_secs(3));
        assert!(result.is_ok());
        assert!(p.try_wait().unwrap().is_some());
        assert!(owner.finish_stop(p, result).is_ok());
    }
}
