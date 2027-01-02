//! Private optional Linux coordinator candidate. No production authority issuer,
//! guest/UI endpoint, scheduler, or public download function is introduced.
use super::{HttpBody, HttpError};
use lxseek_rust_plugin_package::*;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TransferError {
    Consent,
    Market(MarketError),
    Checkpoint(MarketStoreError),
    Stage(FileStageError),
    Http(HttpError),
}
impl From<MarketError> for TransferError {
    fn from(e: MarketError) -> Self {
        Self::Market(e)
    }
}
impl From<MarketStoreError> for TransferError {
    fn from(e: MarketStoreError) -> Self {
        Self::Checkpoint(e)
    }
}
impl From<FileStageError> for TransferError {
    fn from(e: FileStageError) -> Self {
        Self::Stage(e)
    }
}
impl From<HttpError> for TransferError {
    fn from(e: HttpError) -> Self {
        Self::Http(e)
    }
}

/// Identity a native issuer must bind to its revocable lease. No issuer exists
/// here. The root is a native-owned private job root, not a UI-supplied path.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct ConsentScope {
    root: PathBuf,
    pin: DownloadPin,
    release: String,
    asset: String,
    checkpoint: MarketCheckpoint,
}
impl ConsentScope {
    pub(super) fn new(root: &Path, offer: &ReviewedMarketOffer) -> Self {
        Self {
            root: root.to_owned(),
            pin: offer.pin().clone(),
            release: offer.release().into(),
            asset: offer.asset().into(),
            checkpoint: offer.checkpoint(),
        }
    }
}

/// Native host contract: verify an independently authorized, unexpired,
/// unrevoked exact operation lease under a host-owned serialization guard,
/// supply CURRENT trust/time/checkpoint (not snapshots from the UI), and hold
/// the guard through the operation. Never expose this trait to plugins.
/// Cancellation has separate local owner authority, even if market trust revoked.
pub(super) trait NativeAuthority {
    fn authorized<T>(
        &self,
        scope: &ConsentScope,
        op: impl FnOnce(
            &MarketTrust,
            &TrustStore,
            u64,
            &MarketCheckpointStore,
        ) -> Result<T, TransferError>,
    ) -> Result<T, TransferError>;
    fn authorized_cancel<T>(
        &self,
        scope: &ConsentScope,
        op: impl FnOnce() -> Result<T, TransferError>,
    ) -> Result<T, TransferError>;
}

fn checked<T>(
    authority: &impl NativeAuthority,
    scope: &ConsentScope,
    offer: &ReviewedMarketOffer,
    op: impl FnOnce(&TrustStore, MarketCheckpoint) -> Result<T, TransferError>,
) -> Result<T, TransferError> {
    if &scope.pin != offer.pin()
        || scope.release != offer.release()
        || scope.asset != offer.asset()
        || scope.checkpoint != offer.checkpoint()
    {
        return Err(TransferError::Consent);
    }
    authority.authorized(scope, |market, packages, now, store| {
        let current = store.checkpoint(market)?;
        offer.revalidate(market, Some(now), Some(current))?;
        op(packages, current)
    })
}

pub(super) struct TransferSession<'a> {
    scope: ConsentScope,
    offer: &'a ReviewedMarketOffer,
    stage: DownloadFileStage,
    body: Option<HttpBody>,
}
impl<'a> TransferSession<'a> {
    /// The only non-test transport is the fixed official release client.
    pub(super) fn start_official(
        scope: ConsentScope,
        offer: &'a ReviewedMarketOffer,
        resume: bool,
        authority: &impl NativeAuthority,
    ) -> Result<Self, TransferError> {
        Self::start_with(scope, offer, resume, authority, |offset, etag| {
            super::open_github(offer, offset, etag)
        })
    }
    #[cfg(test)]
    pub(super) fn start(
        scope: ConsentScope,
        offer: &'a ReviewedMarketOffer,
        resume: bool,
        authority: &impl NativeAuthority,
        open: impl FnOnce(usize, Option<&str>) -> Result<HttpBody, HttpError>,
    ) -> Result<Self, TransferError> {
        Self::start_with(scope, offer, resume, authority, open)
    }
    fn start_with(
        scope: ConsentScope,
        offer: &'a ReviewedMarketOffer,
        resume: bool,
        authority: &impl NativeAuthority,
        open: impl FnOnce(usize, Option<&str>) -> Result<HttpBody, HttpError>,
    ) -> Result<Self, TransferError> {
        let (mut stage, body) = checked(authority, &scope, offer, |trust, checkpoint| {
            let stage = if resume {
                DownloadFileStage::open(&scope.root, offer.pin(), checkpoint, trust)?
            } else {
                DownloadFileStage::begin(&scope.root, offer.pin(), checkpoint, trust)?
            };
            let progress = stage.progress();
            if progress.sealed || progress.cancelled || progress.uncertain {
                return Err(TransferError::Consent);
            }
            let body = open(progress.committed, stage.etag())?;
            Ok((stage, body))
        })?;
        checked(authority, &scope, offer, |trust, checkpoint| {
            stage.bind_response(
                body.status(),
                &body.headers(),
                offer.pin(),
                checkpoint,
                trust,
            )?;
            Ok(())
        })?;
        Ok(Self {
            scope,
            offer,
            stage,
            body: Some(body),
        })
    }
    pub(super) fn progress(&self) -> FileStageProgress {
        self.stage.progress()
    }

    /// Recheck before any read and immediately before durable staging. A denied
    /// lease drops the network body; unknowable/uncommitted bytes are recovered
    /// by the existing file stage on an explicitly authorized future reopen.
    pub(super) fn step(
        &mut self,
        buf: &mut [u8],
        authority: &impl NativeAuthority,
    ) -> Result<usize, TransferError> {
        let result = (|| {
            let n = checked(authority, &self.scope, self.offer, |_, _| {
                Ok(self
                    .body
                    .as_mut()
                    .ok_or(TransferError::Consent)?
                    .read_chunk(buf)?)
            })?;
            checked(authority, &self.scope, self.offer, |trust, checkpoint| {
                if n == 0 {
                    self.stage.seal_eof(self.offer.pin(), checkpoint, trust)?;
                } else {
                    self.stage.push(
                        self.stage.progress().received,
                        &buf[..n],
                        self.offer.pin(),
                        checkpoint,
                        trust,
                    )?;
                }
                Ok(())
            })?;
            Ok(n)
        })();
        if !matches!(result, Ok(n) if n > 0) {
            self.body.take();
        }
        result
    }
    pub(super) fn pause(
        mut self,
        authority: &impl NativeAuthority,
    ) -> Result<FileStageProgress, TransferError> {
        self.body.take();
        checked(authority, &self.scope, self.offer, |trust, checkpoint| {
            self.stage.pause(self.offer.pin(), checkpoint, trust)?;
            Ok(self.stage.progress())
        })
    }
    pub(super) fn cancel(
        mut self,
        authority: &impl NativeAuthority,
    ) -> Result<FileStageProgress, TransferError> {
        self.body.take();
        authority.authorized_cancel(&self.scope, || {
            self.stage.cancel()?;
            Ok(self.stage.progress())
        })
    }
    pub(super) fn finish(
        self,
        authority: &impl NativeAuthority,
    ) -> Result<VerifiedDownload, TransferError> {
        checked(authority, &self.scope, self.offer, |trust, checkpoint| {
            Ok(self.stage.finish(self.offer.pin(), checkpoint, trust)?)
        })
    }
}
