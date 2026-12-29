//! Synthetic host fixtures only; no network, filesystem credentials, or real users.
#![allow(dead_code)]
use lxseek_rust_control::*;
use lxseek_rust_web_projection::*;
use std::collections::BTreeSet;

pub fn bytes(n: u64) -> [u8; 16] {
    let mut b = [0x25; 16];
    b[8..].copy_from_slice(&n.to_be_bytes());
    b
}
pub fn owner(n: u64) -> OwnerEpoch {
    OwnerEpoch::new(bytes(n)).unwrap()
}
pub fn target(n: u64) -> TargetId {
    TargetId::new(bytes(n)).unwrap()
}
pub fn profile(n: u64) -> ProfileId {
    ProfileId::new(bytes(n)).unwrap()
}
pub fn label(text: &str) -> ReviewedLabel {
    ReviewedLabel::from_host_reviewed(text).unwrap()
}
pub fn region(text: &str) -> RegionId {
    RegionId::new(text).unwrap()
}
pub fn observation(
    state: EngineState,
    mode: Option<Mode>,
    p: u64,
    rev: u64,
    generation: u64,
    version: u64,
) -> Observation {
    let ready = state == EngineState::Ready;
    Observation {
        token: SnapshotToken {
            owner: owner(1),
            profile: (p != 0).then(|| ProfileRevision {
                profile: profile(p),
                revision: Counter(rev),
            }),
            generation: Counter(generation),
            state_version: Counter(version),
        },
        state,
        mode,
        capabilities: if ready && mode.is_some() {
            BTreeSet::from([Capability::SetMode, Capability::SelectTarget])
        } else {
            BTreeSet::new()
        },
        groups: if ready && mode.is_some() {
            vec![GroupSnapshot {
                group: GroupId::new(bytes(4)).unwrap(),
                members: BTreeSet::from([target(100), target(101), target(102)]),
                selected: target(102),
            }]
        } else {
            vec![]
        },
    }
}
pub fn ready() -> Observation {
    observation(EngineState::Ready, Some(Mode::Rule), 2, 9, 3, 5)
}
pub fn ready_with_catalog(count: usize) -> Observation {
    assert!(count >= 3);
    let mut o = ready();
    o.groups[0].members = (0..count).map(|i| target(100 + i as u64)).collect();
    o
}
pub fn grant(o: &Observation) -> Grant {
    Grant {
        actor: ActorId::new(bytes(8)).unwrap(),
        epoch: GrantEpoch::new(bytes(9)).unwrap(),
        owner: o.token.owner,
        profile: o.token.profile.map(|p| p.profile),
        expires_at_ms: Counter(u64::MAX),
        permissions: BTreeSet::from([Permission::StatusRead]),
    }
}
pub fn caps_for(host: HostKind) -> BTreeSet<ReadCapability> {
    use ReadCapability::*;
    let mut caps = BTreeSet::from([
        ProxyCatalog,
        Profiles,
        PurposeRoutes,
        Diagnostics,
        TrafficTotals,
    ]);
    match host {
        HostKind::LinuxDesktop | HostKind::WindowsDesktop | HostKind::MacosDesktop => {
            caps.insert(SystemProxyStatus);
        }
        HostKind::AndroidModule => {
            caps.insert(ModuleStatus);
        }
        HostKind::LinuxHeadless => {}
    }
    caps
}
pub fn capture(control: &mut ControlState, grant: &Grant, now: u64, host: HostKind) -> ReadScope {
    ReadScope::capture(control, grant, Counter(now), host, caps_for(host)).unwrap()
}
pub fn isolated(o: &Observation, at: u64, host: HostKind) -> ReadScope {
    let mut ctl = ControlState::new(o.clone(), Counter(1)).unwrap();
    capture(&mut ctl, &grant(o), at, host)
}
pub fn catalog(count: usize) -> ProxyCatalog {
    let regions = vec![
        Region {
            id: region("HK"),
            label: label("香港"),
        },
        Region {
            id: region("JP"),
            label: label("日本"),
        },
        Region {
            id: region("US"),
            label: label("美国"),
        },
    ];
    let rows = (0..count)
        .map(|i| ProxyRow {
            id: target(100 + i as u64),
            name: label(&format!("合成线路 {} · 测试", i + 1)),
            kind: NodeKind::Leaf,
            protocol: Some([Protocol::Hy2, Protocol::Vless, Protocol::AnyTls][i % 3]),
            region_ids: vec![regions[i % 3].id.clone()],
            latency: match i % 3 {
                0 => None,
                1 => Some(MeasuredLatency::new(1, LatencyKind::Entrance).unwrap()),
                _ => Some(MeasuredLatency::new(65534, LatencyKind::Website).unwrap()),
            },
        })
        .collect();
    ProxyCatalog {
        regions,
        rows,
        selected_id: (count > 2).then(|| target(102)),
    }
}
pub fn profiles(revision: u64) -> Vec<ProfileRow> {
    vec![
        ProfileRow {
            id: profile(2),
            revision: Some(Counter(revision)),
            name: label("合成订阅 A"),
            plan: Some(label("合成套餐")),
            validation: ValidationState::Valid,
            usage: Some(Usage::new(Counter(u64::MAX), Counter(u64::MAX)).unwrap()),
        },
        ProfileRow {
            id: profile(3),
            revision: None,
            name: label("合成订阅 B"),
            plan: None,
            validation: ValidationState::Pending,
            usage: None,
        },
    ]
}
pub fn routes() -> Vec<PurposeRoute> {
    vec![
        PurposeRoute {
            id: target(80),
            kind: RouteKind::Website,
            name: label("合成示例网站"),
            target: Some(label("合成线路 3 · 测试")),
            state: RouteState::Applied,
        },
        PurposeRoute {
            id: target(81),
            kind: RouteKind::Application,
            name: label("合成示例应用"),
            target: None,
            state: RouteState::Unknown,
        },
    ]
}
pub fn complete(scope: &ReadScope, host: HostKind, count: usize) -> ReadData {
    let mut diag = vec![
        Diagnostic {
            kind: DiagnosticKind::Engine,
            state: DiagnosticState::Verified,
        },
        Diagnostic {
            kind: DiagnosticKind::Cleanup,
            state: DiagnosticState::Unknown,
        },
    ];
    match host {
        HostKind::LinuxDesktop | HostKind::WindowsDesktop | HostKind::MacosDesktop => {
            diag.push(Diagnostic {
                kind: DiagnosticKind::SystemProxy,
                state: DiagnosticState::Unavailable,
            });
        }
        HostKind::AndroidModule => diag.push(Diagnostic {
            kind: DiagnosticKind::Module,
            state: DiagnosticState::Unknown,
        }),
        HostKind::LinuxHeadless => {}
    }
    ReadData {
        access: Some(Scoped::from_host_capture(scope, AccessState::Verified)),
        proxies: Some(Scoped::from_host_capture(scope, catalog(count))),
        profiles: Some(Scoped::from_host_capture(scope, profiles(9))),
        routes: Some(Scoped::from_host_capture(scope, routes())),
        diagnostics: Some(Scoped::from_host_capture(scope, diag)),
        traffic: Some(Scoped::from_host_capture(
            scope,
            TrafficTotals {
                upload: Counter(0),
                download: Counter(u64::MAX),
            },
        )),
        ..ReadData::default()
    }
}
pub fn frame(o: &Observation, host: HostKind, f: impl FnOnce(&ReadScope) -> ReadData) -> Vec<u8> {
    let mut ctl = ControlState::new(o.clone(), Counter(1)).unwrap();
    let auth = grant(o);
    let before = capture(&mut ctl, &auth, 10, host);
    let after = capture(&mut ctl, &auth, 11, host);
    ProjectionSession::new(&before)
        .project(&before, f(&before), &after)
        .unwrap()
}

// Only synthetic tests use capture time as publication time. A real host
// must pass current trusted monotonic time, not this convenience helper.
pub trait ProjectSynthetic {
    fn project(
        &mut self,
        before: &ReadScope,
        data: ReadData,
        after: &ReadScope,
    ) -> std::result::Result<Vec<u8>, ProjectionError>;
}
impl ProjectSynthetic for ProjectionSession {
    fn project(
        &mut self,
        before: &ReadScope,
        data: ReadData,
        after: &ReadScope,
    ) -> std::result::Result<Vec<u8>, ProjectionError> {
        self.project_at(before, data, after, after.observed_at())
    }
}

/// Synthetic authorization only. The production host has no rank broker yet.
pub fn rank_authority(o: &Observation) -> Grant {
    let mut g = grant(o);
    g.permissions.insert(Permission::ActiveTrafficRankRead);
    g
}
pub fn rank_capabilities(host: HostKind) -> BTreeSet<ReadCapability> {
    let mut caps = caps_for(host);
    caps.insert(ReadCapability::ActiveTrafficRanking);
    caps
}
pub fn rank_row(name: Option<&str>, upload: u64, download: u64) -> TrafficRankRow {
    TrafficRankRow::new(
        name.map(|s| ReviewedRankLabel::from_host_reviewed(s).unwrap()),
        Counter(upload),
        Counter(download),
    )
}
pub fn sample_rank(token: SnapshotToken) -> ActiveTrafficRanking {
    ActiveTrafficRanking::from_host_sample(
        token,
        false,
        vec![
            rank_row(Some("合成应用 A"), u64::MAX, 0),
            rank_row(Some("合成应用 B"), u64::MAX, 1),
            rank_row(None, 22, 11),
            rank_row(Some("合成应用 C"), 0, 0),
            rank_row(Some("合成应用 D"), 1, 0),
        ],
        vec![rank_row(Some("合成网站 A"), 99, 1)],
        vec![rank_row(None, 0, 10)],
    )
    .unwrap()
}
pub fn rank_frame() -> Vec<u8> {
    let o = ready();
    let mut ctl = ControlState::new(o.clone(), Counter(1)).unwrap();
    let auth = rank_authority(&o);
    let before = ReadScope::capture(
        &mut ctl,
        &auth,
        Counter(10),
        HostKind::LinuxDesktop,
        rank_capabilities(HostKind::LinuxDesktop),
    )
    .unwrap();
    let after = ReadScope::capture(
        &mut ctl,
        &auth,
        Counter(11),
        HostKind::LinuxDesktop,
        rank_capabilities(HostKind::LinuxDesktop),
    )
    .unwrap();
    let mut data = complete(&before, HostKind::LinuxDesktop, 3);
    data.traffic_ranking = Some(Scoped::from_host_capture(
        &before,
        sample_rank(before.token()),
    ));
    ProjectionSession::new(&before)
        .project(&before, data, &after)
        .unwrap()
}
