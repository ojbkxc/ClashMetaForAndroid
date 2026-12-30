//! Shared Rust-only replacement for the former Go subscription transfer
//! staging and metadata cleanup. No network, URL parser, core activation,
//! final profile commit, Android or OS service logic.
#![forbid(unsafe_code)]

mod metadata;
mod stage;

pub use metadata::{clean_subscription_metadata, SubscriptionMetadata};
pub use stage::{
    check_primary_status, prepare_download, primary_state, DownloadStage, Durability, PrimaryState,
    Published, StageError, MAX_PROFILE_BYTES,
};

/// Headers and decoded stream must come from the same authorized response.
/// No Debug implementation because the raw headers may contain private data.
pub struct PrimaryResponse<'a, R> {
    pub status: u16,
    pub userinfo: &'a [&'a str],
    pub interval: &'a [&'a str],
    pub decoded_len: Option<u64>,
    pub body: R,
}

pub struct ResponseStage {
    download: DownloadStage,
    metadata: SubscriptionMetadata,
}

pub fn prepare_response(
    dir: &std::path::Path,
    previous: PrimaryState,
    operation: [u8; 16],
    response: PrimaryResponse<'_, impl std::io::Read>,
) -> Result<ResponseStage, StageError> {
    check_primary_status(response.status)?;
    let metadata = clean_subscription_metadata(response.userinfo, response.interval)?;
    let download = prepare_download(
        dir,
        previous,
        operation,
        response.decoded_len,
        response.body,
    )?;
    Ok(ResponseStage { download, metadata })
}

/// This receipt describes processing bytes only. The host must retain its
/// exclusive lease and complete validation, installation and database CAS.
pub struct StagedResponse {
    dir: std::path::PathBuf,
    published: Published,
    metadata: SubscriptionMetadata,
}

impl ResponseStage {
    pub fn publish(self) -> Result<StagedResponse, StageError> {
        let dir = self.download.dir.clone();
        Ok(StagedResponse {
            dir,
            published: self.download.publish()?,
            metadata: self.metadata,
        })
    }
}

impl StagedResponse {
    /// Only hand the parser the bounded bytes checked against this response.
    /// The caller retains its exclusive processing lease during the read.
    pub fn project_source<T>(&self, parse: impl FnOnce(&[u8]) -> T) -> Result<T, StageError> {
        if self.published.durability != Durability::FileAndDirectorySynced {
            return Err(StageError::Storage);
        }
        let bytes = stage::source(&self.dir, self.published.state)?;
        Ok(parse(&bytes))
    }

    pub fn published(&self) -> Published {
        self.published
    }

    /// Compare the source before normalization, not the transformed runtime.
    /// Consume once, only after the matching host transaction has committed.
    pub fn into_metadata(self, source: PrimaryState) -> Option<SubscriptionMetadata> {
        (self.published.durability == Durability::FileAndDirectorySynced
            && source == self.published.state)
            .then_some(self.metadata)
    }
}
