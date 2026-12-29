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
