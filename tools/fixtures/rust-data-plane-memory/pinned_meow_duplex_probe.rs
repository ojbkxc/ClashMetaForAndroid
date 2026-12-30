//! Host-only fixed synthetic memory transport conformance for pinned Meow.
//! Execute via the existing deny_network_linux_x86_64.c wrapper ONLY.
//! No socket, listener, DNS, user profile, real peer, live VPN or benchmark.
//! Real upstream rule selection, route_inbound_tcp, relay and counters.
use async_trait::async_trait;
use meow_common::{
    AdapterType, ConnType, DelayHistory, MeowError, Metadata, Network, ProcessLookupMode, Proxy,
    ProxyAdapter, ProxyConn, ProxyHealth, ProxyPacketConn, Result as MeowResult, Rule, TunnelMode,
};
use meow_dns::Resolver;
use meow_rules::{final_rule::FinalRule, port::PortRule};
use meow_tunnel::{Tunnel, tcp::route_inbound_tcp};
use std::{
    collections::HashMap,
    io,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::io::{
    AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf, duplex,
};

const NAME: &str = "__fixture_memory_only";
const PORT: u16 = 25_004;
const PREFIX: &[u8] = b"fixed-prefix:";
const REQUEST: &[u8] = b"fixed-request";
const RESPONSE: &[u8] = b"fixed-independent-response";
const CAP: usize = 8; // Real backpressure on both in-memory directions.

struct MemoryConn(DuplexStream);
impl AsyncRead for MemoryConn {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}
impl AsyncWrite for MemoryConn {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}
impl ProxyConn for MemoryConn {} // Never produces a kernel TCP handle.

// Only one preallocated, fixed memory stream, never a dial to metadata.
struct MemoryAdapter {
    endpoint: Mutex<Option<DuplexStream>>,
    calls: AtomicUsize,
    health: ProxyHealth,
}
#[async_trait]
impl ProxyAdapter for MemoryAdapter {
    fn name(&self) -> &str {
        NAME
    }
    // Neutral leaf classification for this synthetic transport. No real
    // protocol is implemented; the never-exported test name identifies it.
    fn adapter_type(&self) -> AdapterType {
        AdapterType::Unavailable
    }
    fn addr(&self) -> &str {
        ""
    }
    fn support_udp(&self) -> bool {
        false
    }
    async fn dial_tcp(&self, meta: &Metadata) -> MeowResult<Box<dyn ProxyConn>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if meta.network != Network::Tcp
            || meta.dst_port != PORT
            || meta.dst_ip != Some("127.0.0.1".parse().unwrap())
        {
            return Err(MeowError::Proxy(
                "synthetic fixture metadata mismatch".into(),
            ));
        }
        self.endpoint
            .lock()
            .unwrap()
            .take()
            .map(|conn| Box::new(MemoryConn(conn)) as Box<dyn ProxyConn>)
            .ok_or_else(|| MeowError::Proxy("synthetic fixture exhausted".into()))
    }
    async fn dial_udp(&self, _: &Metadata) -> MeowResult<Box<dyn ProxyPacketConn>> {
        Err(MeowError::Proxy("fixture UDP unsupported".into()))
    }
    fn health(&self) -> &ProxyHealth {
        &self.health
    }
}
impl Proxy for MemoryAdapter {
    fn alive(&self) -> bool {
        true
    } // Only test-local route admission.
    fn alive_for_url(&self, _: &str) -> bool {
        false
    }
    fn last_delay(&self) -> u16 {
        0
    }
    fn last_delay_for_url(&self, _: &str) -> u16 {
        0
    }
    fn delay_history(&self) -> Vec<DelayHistory> {
        vec![]
    }
}
// The actual upstream reject adapter is a ProxyAdapter rather than a
// registry Proxy. Thin test-only delegation supplies the registry's health
// presentation methods, without copying or changing rejection behavior.
struct RejectForRegistry(meow_proxy::RejectAdapter);
#[async_trait]
impl ProxyAdapter for RejectForRegistry {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn adapter_type(&self) -> AdapterType {
        self.0.adapter_type()
    }
    fn addr(&self) -> &str {
        self.0.addr()
    }
    fn support_udp(&self) -> bool {
        self.0.support_udp()
    }
    async fn dial_tcp(&self, meta: &Metadata) -> MeowResult<Box<dyn ProxyConn>> {
        self.0.dial_tcp(meta).await
    }
    async fn dial_udp(&self, meta: &Metadata) -> MeowResult<Box<dyn ProxyPacketConn>> {
        self.0.dial_udp(meta).await
    }
    fn health(&self) -> &ProxyHealth {
        self.0.health()
    }
}
impl Proxy for RejectForRegistry {
    fn alive(&self) -> bool {
        true
    }
    fn alive_for_url(&self, _: &str) -> bool {
        false
    }
    fn last_delay(&self) -> u16 {
        0
    }
    fn last_delay_for_url(&self, _: &str) -> u16 {
        0
    }
    fn delay_history(&self) -> Vec<DelayHistory> {
        vec![]
    }
}

fn metadata(port: u16) -> Metadata {
    Metadata {
        network: Network::Tcp,
        conn_type: ConnType::Inner,
        dst_ip: Some("127.0.0.1".parse().unwrap()),
        dst_port: port,
        ..Default::default()
    }
}
async fn conformance() {
    let (remote_endpoint, mut remote_peer) = duplex(CAP);
    let adapter = Arc::new(MemoryAdapter {
        endpoint: Mutex::new(Some(remote_endpoint)),
        calls: AtomicUsize::new(0),
        health: ProxyHealth::new(),
    });
    let tunnel = Tunnel::new(Arc::new(Resolver::from_clients(vec![], false)));
    tunnel.set_process_lookup_mode(ProcessLookupMode::Off);
    tunnel.set_mode(TunnelMode::Rule);
    let rules: Vec<Box<dyn Rule>> = vec![
        Box::new(PortRule::new(&PORT.to_string(), NAME, false).unwrap()),
        Box::new(FinalRule::new("REJECT")),
    ];
    tunnel.update_routing(
        HashMap::from([
            (NAME.into(), adapter.clone() as Arc<dyn Proxy>),
            (
                "REJECT".into(),
                Arc::new(RejectForRegistry(meow_proxy::RejectAdapter::new(false)))
                    as Arc<dyn Proxy>,
            ),
        ]),
        rules,
        HashMap::new(),
        meow_proxy::dialer::ProxyRegistry::default(),
    );
    assert_eq!(tunnel.statistics().active_connection_count(), 0);

    let (mut inbound, mut client) = duplex(CAP);
    let inner = Arc::clone(tunnel.inner());
    let route = tokio::spawn(async move {
        route_inbound_tcp(&inner, &mut inbound, metadata(PORT), PREFIX).await;
    });

    // Neither half can complete with a trivial same-buffer fake echo: the
    // real route must emit the prefix before request, forward EOF to the
    // remote, and continue relaying the independently authored response.
    let ((), counters) = tokio::join!(
        async {
            client.write_all(REQUEST).await.unwrap();
            client.shutdown().await.unwrap();
            let mut response = [0u8; RESPONSE.len()];
            client.read_exact(&mut response).await.unwrap();
            assert_eq!(&response, RESPONSE);
            assert_eq!(client.read(&mut [0]).await.unwrap(), 0);
        },
        async {
            let mut prefix = [0u8; PREFIX.len()];
            let mut body = [0u8; REQUEST.len()];
            remote_peer.read_exact(&mut prefix).await.unwrap();
            remote_peer.read_exact(&mut body).await.unwrap();
            assert_eq!(&prefix, PREFIX);
            assert_eq!(&body, REQUEST);
            assert_eq!(remote_peer.read(&mut [0]).await.unwrap(), 0);
            let mut active = tunnel.statistics().active_connections();
            assert_eq!(active.len(), 1);
            let entry = active.pop().unwrap();
            assert_eq!(entry.rule.as_str(), "DstPort");
            assert_eq!(entry.rule_payload.as_str(), PORT.to_string());
            assert_eq!(entry.chains.len(), 1);
            assert_eq!(entry.chains[0].as_ref(), NAME);
            assert_eq!(entry.metadata.dst_port, PORT);
            let counters = entry.counters;
            remote_peer.write_all(RESPONSE).await.unwrap();
            remote_peer.shutdown().await.unwrap();
            counters
        },
    );
    route.await.unwrap();
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        counters.upload_bytes() as usize,
        PREFIX.len() + REQUEST.len()
    );
    assert_eq!(counters.download_bytes() as usize, RESPONSE.len());
    assert_eq!(tunnel.statistics().active_connection_count(), 0);
    let totals = tunnel.statistics().snapshot();
    assert_eq!(totals.0 as usize, PREFIX.len() + REQUEST.len());
    assert_eq!(totals.1 as usize, RESPONSE.len());

    // Same actual rule pipeline with the mismatching destination port.
    // The real REJECT adapter terminates; no second synthetic transport
    // invocation, no extra bytes or accounting and no DIRECT fallback.
    let (mut blocked_inbound, mut blocked_client) = duplex(CAP);
    let inner = Arc::clone(tunnel.inner());
    let reject = tokio::spawn(async move {
        route_inbound_tcp(&inner, &mut blocked_inbound, metadata(PORT + 1), &[]).await;
    });
    blocked_client.shutdown().await.unwrap();
    assert_eq!(blocked_client.read(&mut [0]).await.unwrap(), 0);
    reject.await.unwrap();
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 1);
    assert_eq!(tunnel.statistics().active_connection_count(), 0);
    assert_eq!(
        counters.upload_bytes() as usize,
        PREFIX.len() + REQUEST.len()
    );
    assert_eq!(counters.download_bytes() as usize, RESPONSE.len());
    assert_eq!(tunnel.statistics().snapshot(), totals);
    let hits: HashMap<_, _> = tunnel
        .statistics()
        .rule_match
        .snapshot()
        .into_iter()
        .collect();
    assert_eq!(
        hits,
        HashMap::from([(("DST-PORT", "PROXY"), 1), (("MATCH", "REJECT"), 1)])
    );
    drop(tunnel);
}
fn main() {
    // No I/O reactor, no network runtime; only bounded in-memory streams
    // and a timer on the current thread. Kernel seccomp is inherited.
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(5), conformance())
                .await
                .expect("bounded pinned memory conformance failed");
        });
    println!(
        "pinned_memory_rule_relay_verified: prefix=true bidirectional=true half_close=true counters=true reject=true cleanup=true sockets=false"
    );
}
