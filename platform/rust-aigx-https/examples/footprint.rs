//! Link-time footprint probe only: takes no arguments, creates no socket or
//! trust root, and deliberately does not call any connector/transport method.
fn main() {
    #[cfg(feature = "loopback-fixture")]
    {
        use lxseek_rust_aigx_connector::{
            ApprovedRequest, Cancellation, SyntheticTransport, TransportError, TransportReply,
        };
        use lxseek_rust_aigx_https::{FixtureClock, FixtureError, LoopbackFixtureTransport};
        use lxseek_rust_control::Counter;
        type Ctor = fn(
            std::net::SocketAddr,
            &[u8],
            Counter,
            Counter,
            FixtureClock,
        ) -> Result<LoopbackFixtureTransport, FixtureError>;
        type Call = fn(
            &mut LoopbackFixtureTransport,
            &ApprovedRequest,
            &Cancellation<'_>,
        ) -> Result<TransportReply, TransportError>;
        // Explicit function-pointer coercion ensures optional TLS transport is
        // actually linked, without performing a network action on invocation.
        let ctor: Ctor = LoopbackFixtureTransport::new;
        let call: Call = LoopbackFixtureTransport::send_fixture_once;
        std::hint::black_box(ctor);
        std::hint::black_box(call);
    }
    #[cfg(not(feature = "loopback-fixture"))]
    std::hint::black_box(0u8);
}
