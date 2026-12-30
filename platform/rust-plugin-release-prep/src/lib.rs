//! Explicit optional offline release preparation only. No trust root, private
//! key, signing, guest execution, network, installation or publication.
#![forbid(unsafe_code)]
#[cfg(feature = "rank-manifest")]
mod rank;
#[cfg(feature = "rank-manifest")]
pub use rank::*;
