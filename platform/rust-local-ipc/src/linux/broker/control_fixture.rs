//! Explicit native control-only source for the existing status-only broker.
//! No browser/guest input, second control authority or new wire fields.
use super::*;
use lxseek_rust_host::control_fixture::{ControlFixtureHost, FixtureError, LiveControlObservation};
use lxseek_rust_module_lifecycle::OpaqueId;
use std::cell::{Cell, RefCell};

/// The actual host must retain the same journal/lifecycle/fixture/control
/// objects at stable addresses under its owner/effect lock. This short-lived
/// borrow prevents the caller from replacing the fixture while serving.
/// Capture refreshes the real authenticated private controller once; every
/// later publication check verifies that exact evidence via the native owner.
/// No caller-provided receipt, process identity, timestamp or state accepted.
pub struct ControlFixtureReadSources<'a> {
    journal: &'a HostJournal,
    lifecycle: &'a Lifecycle,
    host: RefCell<&'a mut ControlFixtureHost>,
    host_id: ObjectId,
    observation: LiveControlObservation,
    issued: Cell<bool>,
}
impl<'a> ControlFixtureReadSources<'a> {
    pub fn capture(
        journal: &'a HostJournal,
        lifecycle: &'a Lifecycle,
        host: &'a mut ControlFixtureHost,
    ) -> Result<Self, IpcError> {
        let owner = journal.claimed_owner().map_err(|_| IpcError::Unavailable)?;
        let before = journal_fence(journal, lifecycle, owner)?;
        if lifecycle.phase() != Phase::AwaitingReady {
            return Err(IpcError::Unsupported);
        }
        let host_id = ObjectId::of(&*host);
        let observation = host
            .capture_control_observation(lifecycle, journal)
            .map_err(map_fixture)?;
        let source = Self {
            journal,
            lifecycle,
            host: RefCell::new(host),
            host_id,
            observation,
            issued: Cell::new(false),
        };
        source.recheck(owner, &before)?;
        Ok(source)
    }

    // One native capture, at most one successfully issued broker grant.
    // This stays consumed even if the authorization is dropped or bind fails.
    pub(super) fn issued(&self) -> bool {
        self.issued.get()
    }

    pub(super) fn mark_issued(&self) {
        self.issued.set(true);
    }

    /// Trusted owner startup only: derive the original ControlState's
    /// initial *non-Ready* observation, from actual same-scope evidence.
    /// If that owner already has a ControlState, reuse it via the broker's
    /// explicit refresh/authorization entry instead of creating a new one.
    pub fn control_only_observation(&self) -> Result<Observation, IpcError> {
        let owner = self
            .journal
            .claimed_owner()
            .map_err(|_| IpcError::Unavailable)?;
        let source = ReadSource::ControlFixture(self);
        let before = SourceStamp::capture(source, owner)?;
        let next = before.offline_candidate(self.lifecycle, owner)?;
        before.recheck(source, owner)?;
        Ok(next)
    }
}

// Sealed here so no downstream source/renderer can implement its own
// allegedly verified host observation. Interior mutability is single-threaded
// and checked; it lets the exact native owner recheck via the existing Fn
// fence without moving or cloning the fixture, creating a worker or doing a
// second HTTP refresh.
pub(super) trait FixtureSource {
    fn journal(&self) -> &HostJournal;
    fn lifecycle(&self) -> &Lifecycle;
    fn host_id(&self) -> ObjectId;
    fn capture_id(&self) -> OpaqueId;
    fn recheck(&self, owner: Owner, stamp: &JournalSnapshot) -> Result<(), IpcError>;
}
impl FixtureSource for ControlFixtureReadSources<'_> {
    fn journal(&self) -> &HostJournal {
        self.journal
    }

    fn lifecycle(&self) -> &Lifecycle {
        self.lifecycle
    }

    fn host_id(&self) -> ObjectId {
        self.host_id
    }

    fn capture_id(&self) -> OpaqueId {
        self.observation.capture_id()
    }

    fn recheck(&self, owner: Owner, stamp: &JournalSnapshot) -> Result<(), IpcError> {
        if self.observation.owner() != owner
            || self.observation.journal_transaction() != stamp.transaction
            || self.observation.intent_revision() != stamp.intent.revision
        {
            return Err(IpcError::Stale);
        }
        let mut host = self
            .host
            .try_borrow_mut()
            .map_err(|_| IpcError::Unavailable)?;
        if ObjectId::of(&**host) != self.host_id {
            return Err(IpcError::Stale);
        }
        host.recheck_control_observation(self.lifecycle, self.journal, &self.observation)
            .map_err(map_fixture)?;
        if journal_fence(self.journal, self.lifecycle, owner)? != *stamp {
            return Err(IpcError::Stale);
        }
        Ok(())
    }
}

fn map_fixture(error: FixtureError) -> IpcError {
    match error {
        FixtureError::Deadline => IpcError::Timeout,
        FixtureError::InvalidOwner => IpcError::Unauthorized,
        FixtureError::UnsupportedPlatform => IpcError::Unsupported,
        FixtureError::Stale | FixtureError::NotLive | FixtureError::Integrity => IpcError::Stale,
        _ => IpcError::Unavailable,
    }
}

#[cfg(test)]
mod tests;
