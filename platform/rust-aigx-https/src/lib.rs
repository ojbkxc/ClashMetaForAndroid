//! Optional loopback-only HTTPS integration fixture. No default dependencies
//! or network execution. This is NOT a production connector or TLS proof grant.
#![forbid(unsafe_code)]
#[cfg(feature = "loopback-fixture")]
mod fixture;
#[cfg(feature = "loopback-fixture")]
mod http;
#[cfg(feature = "loopback-fixture")]
pub use fixture::*;

// Optional dependency is selected exclusively for ephemeral CA/leaf tests;
// no invocation is linked into the fixture transport or default build.
#[cfg(feature = "loopback-tests")]
use rcgen as _;

#[cfg(feature = "destination-policy")]
mod destination;
#[cfg(feature = "destination-policy")]
pub use destination::*;
