// Host-only negative/feasibility fixture. No real transport is implemented.
// Execute only through deny_network_linux_x86_64.c. Fixture health events
// and clocks are synthetic and cannot be used as production observations.
use async_trait::async_trait;
use meow_common::{
    AdapterType, DelayHistory, GroupDisplay, MeowError, Metadata, Network, ProcessLookupMode,
    Proxy, ProxyAdapter, ProxyConn, ProxyHealth, ProxyPacketConn, Result as MeowResult, Rule,
    TunnelMode,
};
use meow_config::load_config_from_str;
use meow_dns::Resolver;
use meow_proxy::{FallbackGroup, SelectorGroup};
use meow_rules::domain::DomainRule;
use meow_rules::domain_suffix::DomainSuffixRule;
use meow_rules::final_rule::FinalRule;
use meow_tunnel::tunnel::Tunnel;
use parking_lot::RwLock;
use std::sync::{Arc, Barrier, Mutex};
use std::thread;

const BASE: &str = r#"strict: true
proxies:
  - {name: fixture-jp-a, type: socks5, server: 127.0.0.1, port: 10001, udp: false}
  - {name: fixture-jp-b, type: socks5, server: 127.0.0.1, port: 10002, udp: true}
  - {name: fixture-us-a, type: socks5, server: 127.0.0.1, port: 10003, udp: true}
rules:
  - DOMAIN,author.fixture.test,DIRECT
  - MATCH,DIRECT
"#;
const PRIVATE: &str = "__fixture_private_only";
const TTL: u64 = 15_000_000_000;
const A: usize = 0;
const B: usize = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    Block,
    Member(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Scope {
    owner: u64,
    runtime: u64,
    network: u64,
    members: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sample {
    sequence: u64,
    time: u64,
    success: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Change {
    scope: Scope,
    revision: u64,
    request: u64,
    old: Pick,
    next: Pick,
    decision: Sample,
    decision_member: usize,
    target: Option<Sample>,
    deadline: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Receipt {
    scope: Scope,
    revision: u64,
    pick: Pick,
    request: Option<u64>,
    applied_at: Option<u64>,
}
struct State {
    receipt: Receipt,
    healthy: [Option<Sample>; 2],
    retired: bool,
    last_now: u64,
}

// Deliberately test-only. A real implementation must not use the ordinary
// public route.proxies map as its private selector namespace, and must bind
// evidence to actual remote handshake/transport events and real generations.
struct FixturePrivate {
    state: Mutex<State>,
    members: [Arc<dyn Proxy>; 2],
    health: ProxyHealth,
    display: GroupDisplay,
}
impl FixturePrivate {
    fn new(scope: Scope, members: [Arc<dyn Proxy>; 2]) -> Self {
        Self {
            state: Mutex::new(State {
                receipt: Receipt {
                    scope,
                    revision: 1,
                    pick: Pick::Member(A),
                    request: None,
                    applied_at: None,
                },
                healthy: [None, None],
                retired: false,
                last_now: 0,
            }),
            members,
            health: ProxyHealth::new(),
            display: GroupDisplay {
                hidden: true,
                icon: "".into(),
            },
        }
    }
    fn readback(&self) -> Receipt {
        self.state.lock().unwrap().receipt
    }
    fn retire(&self) {
        self.state.lock().unwrap().retired = true;
    }
    fn record_fixture(&self, scope: Scope, member: usize, sample: Sample, now: u64) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.retired
            || state.receipt.scope != scope
            || member >= 2
            || now < state.last_now
            || !fresh(sample, now)
        {
            return false;
        }
        if let Some(old) = state.healthy[member] {
            if sample.sequence <= old.sequence || sample.time < old.time {
                return false;
            }
        }
        state.healthy[member] = Some(sample);
        state.last_now = now;
        true
    }
    fn compare_and_set(&self, change: Change, now: u64) -> Option<Receipt> {
        // One real lock protects evidence, revision, membership and pick;
        // stale/duplicated or contradicted requests cannot win.
        let mut s = self.state.lock().unwrap();
        let old = s.receipt;
        if s.retired
            || change.scope != old.scope
            || old.revision != change.revision
            || old.pick != change.old
            || change.request == 0
            || old.request.is_some_and(|request| change.request <= request)
            || change.old == change.next
            || now < s.last_now
            || now > change.deadline
            || change.decision_member >= 2
            || !fresh(change.decision, now)
            || s.healthy[change.decision_member] != Some(change.decision)
        {
            return None;
        }
        match old.pick {
            Pick::Block if !change.decision.success => return None,
            Pick::Member(member) if member != change.decision_member || change.decision.success => {
                return None;
            }
            _ => (),
        }
        let confirmed = |member: usize| {
            s.healthy
                .get(member)
                .copied()
                .flatten()
                .filter(|sample| sample.success && fresh(*sample, now))
        };
        match change.next {
            Pick::Block => {
                if old.pick == Pick::Block
                    || change.target.is_some()
                    || (0..2).any(|i| confirmed(i).is_some())
                {
                    return None;
                }
            }
            Pick::Member(member) => {
                let target = confirmed(member)?;
                if change.target != Some(target)
                    || (old.pick == Pick::Block
                        && (member != change.decision_member || target != change.decision))
                    || now > target.time.saturating_add(TTL)
                {
                    return None;
                }
            }
        }
        s.receipt = Receipt {
            scope: old.scope,
            revision: old.revision.checked_add(1)?,
            pick: change.next,
            request: Some(change.request),
            applied_at: Some(now),
        };
        s.last_now = now;
        Some(s.receipt)
    }
    fn leaf(&self) -> Option<Arc<dyn Proxy>> {
        let s = self.state.lock().unwrap();
        if s.retired {
            return None;
        }
        match s.receipt.pick {
            Pick::Block => None,
            Pick::Member(member) => self.members.get(member).cloned(),
        }
    }
}
fn fresh(s: Sample, now: u64) -> bool {
    now >= s.time && now - s.time <= TTL
}
#[async_trait]
impl ProxyAdapter for FixturePrivate {
    fn name(&self) -> &str {
        PRIVATE
    }
    // Pinned AdapterType has no private-region variant. This fixture tag is
    // not proof of the dedicated contract capability.
    fn adapter_type(&self) -> AdapterType {
        AdapterType::Selector
    }
    fn addr(&self) -> &str {
        ""
    }
    // A private rule must remain matched in either network family. A real
    // unsupported selected leaf must fail closed instead of rule sliding.
    fn support_udp(&self) -> bool {
        true
    }
    async fn dial_tcp(&self, _: &Metadata) -> MeowResult<Box<dyn ProxyConn>> {
        Err(MeowError::Proxy(
            if self.leaf().is_none() {
                "fixture block"
            } else {
                "fixture I/O disabled"
            }
            .into(),
        ))
    }
    async fn dial_udp(&self, _: &Metadata) -> MeowResult<Box<dyn ProxyPacketConn>> {
        Err(MeowError::Proxy(
            if self.leaf().is_none() {
                "fixture block"
            } else {
                "fixture I/O disabled"
            }
            .into(),
        ))
    }
    fn unwrap_proxy(&self, _: &Metadata, _: bool) -> Option<Arc<dyn Proxy>> {
        self.leaf()
    }
    fn health(&self) -> &ProxyHealth {
        &self.health
    }
}
impl Proxy for FixturePrivate {
    fn alive(&self) -> bool {
        false
    } // Never claim transport readiness.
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
    fn members(&self) -> Option<Vec<String>> {
        Some(self.members.iter().map(|p| p.name().to_owned()).collect())
    }
    fn member_proxies(&self) -> Option<Vec<Arc<dyn Proxy>>> {
        Some(self.members.to_vec())
    }
    fn current(&self) -> Option<String> {
        self.leaf().map(|p| p.name().to_owned())
    }
    fn group_display(&self) -> Option<&GroupDisplay> {
        Some(&self.display)
    }
    // No public ProxySelection, including force_set/ordinary PUT.
}
fn meta(host: &str, network: Network) -> Metadata {
    Metadata {
        host: host.into(),
        dst_port: 443,
        network,
        ..Metadata::default()
    }
}
fn rules(target: &str) -> Vec<Box<dyn Rule>> {
    vec![
        Box::new(DomainRule::new("author.fixture.test", "DIRECT")),
        Box::new(DomainSuffixRule::new("fixture.test", target)),
        Box::new(FinalRule::new("DIRECT")),
    ]
}
fn new_tunnel() -> Tunnel {
    let tunnel = Tunnel::new(Arc::new(Resolver::from_clients(vec![], false)));
    tunnel.set_process_lookup_mode(ProcessLookupMode::Off);
    tunnel
}
async fn resolved(tunnel: &Tunnel, md: &Metadata) -> String {
    tunnel
        .inner()
        .resolve_proxy(md)
        .await
        .unwrap()
        .adapter
        .name()
        .to_owned()
}

fn actual_kernel_route_table_and_block_shape() {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let base = load_config_from_str(BASE).await.unwrap();
            assert!(!base.proxies["fixture-jp-a"].support_udp());
            assert!(base.proxies["fixture-jp-b"].support_udp());
            let members = [
                base.proxies["fixture-jp-a"].clone(),
                base.proxies["fixture-jp-b"].clone(),
            ];
            let global = base.proxies["GLOBAL"].clone();
            let default = global.current().unwrap();
            let global_members = global.members().unwrap();
            let scope = Scope {
                owner: 1,
                runtime: 1,
                network: 1,
                members: 1,
            };
            let private = Arc::new(FixturePrivate::new(scope, members.clone()));
            let tunnel = new_tunnel();
            let tcp = meta("service.fixture.test", Network::Tcp);
            let udp = meta("service.fixture.test", Network::Udp);

            // Missing local target slides to author final MATCH: not acceptable
            // for an approved region rule. Actual Meow match path, not our mock.
            tunnel.update_routing(
                base.proxies.clone(),
                rules(PRIVATE),
                Default::default(),
                base.dialer_registry.clone(),
            );
            assert_eq!(resolved(&tunnel, &tcp).await, "DIRECT");
            assert_eq!(resolved(&tunnel, &udp).await, "DIRECT");

            // Ordinary leaf selected by an ordinary selector can slide UDP to
            // DIRECT. Never use this capability check as private-rule semantics.
            let mut ordinary = base.proxies.clone();
            ordinary.insert(
                PRIVATE.into(),
                Arc::new(SelectorGroup::new(PRIVATE, members.to_vec())),
            );
            tunnel.update_routing(
                ordinary,
                rules(PRIVATE),
                Default::default(),
                base.dialer_registry.clone(),
            );
            assert_eq!(resolved(&tunnel, &tcp).await, PRIVATE);
            assert_eq!(resolved(&tunnel, &udp).await, "DIRECT");

            let mut staged = base.proxies.clone();
            staged.insert(PRIVATE.into(), private.clone());
            tunnel.update_routing(
                staged,
                rules(PRIVATE),
                Default::default(),
                base.dialer_registry.clone(),
            );
            let route = tunnel.route_snapshot();
            assert_eq!(
                route.proxies["GLOBAL"].current().as_deref(),
                Some(default.as_str())
            );
            assert_eq!(route.proxies["GLOBAL"].members().unwrap(), global_members);
            assert!(
                !route.proxies["GLOBAL"]
                    .members()
                    .unwrap()
                    .contains(&PRIVATE.to_owned())
            );
            // Post-construction insertion prevents GLOBAL contamination but
            // still leaks into the very map enumerated by meow-api GET /proxies.
            // Do not claim this fixture is a private registry implementation.
            assert!(route.proxies.contains_key(PRIVATE));
            assert!(route.proxies[PRIVATE].selection().is_none());
            assert_eq!(
                resolved(&tunnel, &meta("author.fixture.test", Network::Tcp)).await,
                "DIRECT"
            );
            assert_eq!(
                resolved(&tunnel, &meta("other.test", Network::Tcp)).await,
                "DIRECT"
            );
            assert_eq!(resolved(&tunnel, &tcp).await, PRIVATE);
            assert_eq!(resolved(&tunnel, &udp).await, PRIVATE);
            // Generic controller's existing rule-disable path can also turn
            // an injected private rule into ordinary subsequent MATCH.
            tunnel.set_rules_disabled([(1, true)]);
            assert_eq!(resolved(&tunnel, &tcp).await, "DIRECT");
            tunnel.set_rules_disabled([(1, false)]);
            assert_eq!(resolved(&tunnel, &tcp).await, PRIVATE);
            let first = route.proxies[PRIVATE].unwrap_proxy(&tcp, false).unwrap();
            assert!(Arc::ptr_eq(&first, &members[A]));
            tunnel.set_mode(TunnelMode::Global);
            assert_eq!(resolved(&tunnel, &tcp).await, "GLOBAL");
            let mut forced = tcp.clone();
            forced.set_special_route(Some(PRIVATE), None);
            assert_eq!(resolved(&tunnel, &forced).await, PRIVATE); // actual public override leak
            tunnel.set_mode(TunnelMode::Rule);

            let failed = Sample {
                sequence: 1,
                time: 1,
                success: false,
            };
            assert!(private.record_fixture(scope, A, failed, 1));
            let change = Change {
                scope,
                revision: 1,
                request: 1,
                old: Pick::Member(A),
                next: Pick::Block,
                decision: failed,
                decision_member: A,
                target: None,
                deadline: 1 + TTL,
            };
            assert!(private.compare_and_set(change, 1).is_some());
            for md in [&tcp, &udp] {
                let blocked = tunnel.inner().resolve_proxy(md).await.unwrap();
                assert_eq!(blocked.adapter.name(), PRIVATE);
                assert!(blocked.adapter.unwrap_proxy(md, false).is_none());
                // Fixture implementation can never touch a real leaf's dial.
                if md.network == Network::Tcp {
                    assert!(blocked.adapter.dial_tcp(md).await.is_err());
                } else {
                    assert!(blocked.adapter.dial_udp(md).await.is_err());
                }
            }
            let recovery = Sample {
                sequence: 1,
                time: 2,
                success: true,
            };
            assert!(private.record_fixture(scope, B, recovery, 2));
            assert!(
                private
                    .compare_and_set(
                        Change {
                            scope,
                            revision: 2,
                            request: 2,
                            old: Pick::Block,
                            next: Pick::Member(B),
                            decision: recovery,
                            decision_member: B,
                            target: Some(recovery),
                            deadline: 2 + TTL
                        },
                        2
                    )
                    .is_some()
            );
            let next = tunnel
                .inner()
                .resolve_proxy(&tcp)
                .await
                .unwrap()
                .adapter
                .unwrap_proxy(&tcp, false)
                .unwrap();
            assert!(Arc::ptr_eq(&next, &members[B]));
            private.retire();
            tunnel.update_routing(
                base.proxies.clone(),
                base.rules,
                Default::default(),
                base.dialer_registry.clone(),
            );
            // Older route snapshots survive publication. The private object's
            // retiring fence is mandatory, not merely removing its map entry.
            assert!(route.proxies[PRIVATE].unwrap_proxy(&tcp, false).is_none());
            assert_eq!(resolved(&tunnel, &tcp).await, "DIRECT");
        });
}

fn provider_membership_and_fallback_are_not_static_authorization() {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let base = load_config_from_str(BASE).await.unwrap();
            let a = base.proxies["fixture-jp-a"].clone();
            let b = base.proxies["fixture-jp-b"].clone();
            let outside = base.proxies["fixture-us-a"].clone();
            let slot = Arc::new(RwLock::new(vec![a.clone(), b.clone()]));
            let p =
                SelectorGroup::new_with_providers("provider-fixture", vec![], vec![slot.clone()]);
            assert!(p.select(a.name()));
            *slot.write() = vec![outside.clone()];
            assert_eq!(p.current().as_deref(), Some(outside.name()));
            a.health().record_delay(0);
            b.health().record_delay(0);
            let fallback = FallbackGroup::new("fallback-fixture", vec![a.clone(), b.clone()]);
            assert_eq!(fallback.current().as_deref(), Some(a.name()));
            b.health().record_delay(25);
            assert_eq!(fallback.current().as_deref(), Some(b.name()));
            a.health().record_delay(50);
            assert_eq!(fallback.current().as_deref(), Some(a.name()));
        });
}

fn real_mutex_cas_only_one_winner_and_rejects_stale_or_foreign_evidence() {
    let private = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let base = load_config_from_str(BASE).await.unwrap();
            Arc::new(FixturePrivate::new(
                Scope {
                    owner: 1,
                    runtime: 2,
                    network: 3,
                    members: 4,
                },
                [
                    base.proxies["fixture-jp-a"].clone(),
                    base.proxies["fixture-jp-b"].clone(),
                ],
            ))
        });
    let scope = private.readback().scope;
    let failed = Sample {
        sequence: 1,
        time: 2,
        success: false,
    };
    let success = Sample {
        sequence: 1,
        time: 1,
        success: true,
    };
    assert!(private.record_fixture(scope, A, failed, 2));
    assert!(private.record_fixture(scope, B, success, 2));
    let change = Change {
        scope,
        revision: 1,
        request: 9,
        old: Pick::Member(A),
        next: Pick::Member(B),
        decision: failed,
        decision_member: A,
        target: Some(success),
        deadline: 1 + TTL,
    };
    assert!(
        private
            .compare_and_set(
                Change {
                    scope: Scope {
                        network: 99,
                        ..scope
                    },
                    ..change
                },
                2
            )
            .is_none()
    );
    assert!(
        private
            .compare_and_set(
                Change {
                    next: Pick::Member(2),
                    ..change
                },
                2
            )
            .is_none()
    );
    assert!(private.compare_and_set(change, 2 + TTL).is_none());
    assert!(!private.record_fixture(
        scope,
        B,
        Sample {
            sequence: 2,
            time: 5,
            success: true
        },
        4
    ));
    let contradiction = Sample {
        sequence: 2,
        time: 3,
        success: false,
    };
    assert!(private.record_fixture(scope, B, contradiction, 3));
    assert!(private.compare_and_set(change, 3).is_none());
    let success = Sample {
        sequence: 3,
        time: 4,
        success: true,
    };
    assert!(private.record_fixture(scope, B, success, 4));
    let change = Change {
        target: Some(success),
        deadline: 2 + TTL,
        ..change
    };
    assert!(!private.record_fixture(
        scope,
        B,
        Sample {
            sequence: 4,
            time: 3,
            success: true
        },
        4
    ));
    assert!(!private.record_fixture(
        scope,
        B,
        Sample {
            sequence: 4,
            time: 4,
            success: true
        },
        3
    ));
    assert!(private.compare_and_set(change, 3).is_none());
    let start = Arc::new(Barrier::new(16));
    let mut threads = vec![];
    for _ in 0..16 {
        let private = private.clone();
        let start = start.clone();
        threads.push(thread::spawn(move || {
            start.wait();
            private.compare_and_set(change, 4)
        }));
    }
    let receipts: Vec<_> = threads
        .into_iter()
        .filter_map(|t| t.join().unwrap())
        .collect();
    assert_eq!(receipts.len(), 1);
    let receipt = receipts[0];
    assert_eq!(receipt.revision, 2);
    assert_eq!(receipt.request, Some(9));
    assert_eq!(receipt.applied_at, Some(4));
    assert_eq!(receipt.pick, Pick::Member(B));
    assert_eq!(private.readback(), receipt);
    assert!(private.compare_and_set(change, 4).is_none());
    private.retire();
    assert!(!private.record_fixture(
        scope,
        B,
        Sample {
            sequence: 4,
            time: 5,
            success: true
        },
        5
    ));
}

fn main() {
    actual_kernel_route_table_and_block_shape();
    println!(
        "PASS actual rule priority, GLOBAL, exposed registry, forced override, public disable, UDP sliding and explicit fixture block"
    );
    provider_membership_and_fallback_are_not_static_authorization();
    println!(
        "PASS actual provider refresh can choose unapproved entry and all-dead fallback is not block"
    );
    real_mutex_cas_only_one_winner_and_rejects_stale_or_foreign_evidence();
    println!(
        "PASS fixture-only mutex CAS: 16 contenders, one exact receipt; stale/contradictory/foreign/retired rejected"
    );
}
