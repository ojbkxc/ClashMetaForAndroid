//! Existing typed lifecycle/journal calls shared by native tests and CLI.
//! This helper cannot obtain authorization; caller owns explicit consent.
use super::*;
use lxseek_rust_module_lifecycle::{IntentChange, Manager};
use std::path::Path;
pub(super) fn claim_empty(
    root: &Path,
    host: &mut ControlFixtureHost,
    owner: Owner,
) -> Result<(HostJournal, Lifecycle), FixtureError> {
    let mut j = HostJournal::open(root).map_err(journal_error)?;
    let old = j.snapshot().map_err(journal_error)?;
    let committed = j
        .claim(old.transaction, owner, Manager::Enabled)
        .map_err(journal_error)?;
    let (mut lc, recover) = Lifecycle::from_claim(
        old.intent,
        committed,
        owner,
        Manager::Enabled,
        host.now_ms(),
    )
    .map_err(|_| FixtureError::Stale)?;
    host.recover_empty(&mut lc, &mut j, recover)?;
    if lc.phase() != Phase::Stopped
        || lc
            .boot_ready(owner, host.now_ms())
            .map_err(|_| FixtureError::Stale)?
            .is_some()
    {
        return Err(FixtureError::RecoveryRequired);
    }
    Ok((j, lc))
}
pub(super) fn change(
    host: &ControlFixtureHost,
    j: &mut HostJournal,
    lc: &mut Lifecycle,
    change: IntentChange,
) -> Result<Option<Command>, FixtureError> {
    let old = lc.intent();
    let next = j
        .persist_intent(j.snapshot().map_err(journal_error)?.transaction, lc, change)
        .map_err(journal_error)?;
    lc.commit_intent(old, next, change, host.now_ms())
        .map_err(|_| FixtureError::Stale)
}
