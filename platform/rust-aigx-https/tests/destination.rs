#![cfg(feature = "destination-policy")]
use lxseek_rust_aigx_connector::{
    Connector, ConnectorError, CredentialRef, DisclosureApprovalId, ExecutionClass,
    GatewayAccountId, GatewayId, GatewayProfile, HttpsOrigin, ReviewId, VaultBinding,
};
use lxseek_rust_aigx_https::*;
use lxseek_rust_control::{Counter, OwnerEpoch};
use std::net::{IpAddr, Ipv6Addr, SocketAddr, SocketAddrV6};
// All addresses are parsed synthetic inputs only, not resolved or dialled.
fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}
fn addr(s: &str) -> SocketAddr {
    SocketAddr::new(ip(s), 443)
}
fn vault(account_revision: u64, key_revision: u64) -> VaultBinding {
    VaultBinding::from_host_readback(
        GatewayAccountId::from_host([1; 16]).unwrap(),
        Counter(account_revision),
        CredentialRef::from_host([2; 16]).unwrap(),
        Counter(key_revision),
    )
    .unwrap()
}
fn gateway(host: &str, revision: u64, vault: VaultBinding) -> GatewayProfile {
    GatewayProfile::from_host_config(
        GatewayId::from_host([3; 16]).unwrap(),
        Counter(revision),
        HttpsOrigin::from_host_config(host, 443).unwrap(),
        "synthetic-model",
        vault,
    )
    .unwrap()
}
fn base_gateway() -> GatewayProfile {
    gateway("aigx-policy.synthetic-review.net", 1, vault(1, 1))
}
fn platform(revision: u64) -> PlatformDeny {
    PlatformDeny::from_host_snapshot(Counter(revision), &[]).unwrap()
}
fn public() -> DestinationPolicy {
    DestinationPolicy::public_default(base_gateway(), Counter(1), platform(1)).unwrap()
}
fn approve(policy: &DestinationPolicy, approval: u8, expiry: u64) -> ConfirmedDisclosureShape {
    ConfirmedDisclosureShape::from_host_confirmed_shape(
        policy,
        ReviewId::from_host([4; 16]).unwrap(),
        DisclosureApprovalId::from_host([approval; 16]).unwrap(),
        Counter(expiry),
    )
    .unwrap()
}
fn resolved(answers: &[SocketAddr], epoch: u8) -> ResolvedObservation {
    ResolvedObservation::from_host_resolver(
        base_gateway().origin().clone(),
        ResolverEpoch::from_host([epoch; 16]).unwrap(),
        Counter(10),
        5000,
        &["alias.synthetic-review.net"],
        answers,
    )
    .unwrap()
}
fn pool() -> [SocketAddr; 2] {
    [addr("8.8.8.8"), addr("2606:4700::1111")]
}

#[test]
fn categories_cover_special_ipv4_ipv6_metadata_and_private_narrow_scope() {
    use AddressCategory::*;
    for s in [
        "0.0.0.0",
        "0.9.1.1",
        "100.100.100.200",
        "100.64.0.1",
        "127.0.0.1",
        "127.100.0.1",
        "169.254.169.254",
        "169.254.170.2",
        "168.63.129.16",
        "192.0.0.9",
        "192.0.2.1",
        "192.31.196.1",
        "192.52.193.12",
        "192.88.99.2",
        "192.175.48.1",
        "198.18.0.1",
        "198.51.100.1",
        "203.0.113.1",
        "224.0.0.1",
        "239.255.0.1",
        "240.0.0.1",
        "255.255.255.255",
        "::",
        "::1",
        "::ffff:8.8.8.8",
        "::ffff:10.0.0.1",
        "64:ff9b::808:808",
        "64:ff9b:1::1",
        "100::1",
        "100:0:0:1::1",
        "2001::1",
        "2001:1::1",
        "2001:2::1",
        "2001:db8::1",
        "2002:0808:0808::1",
        "2620:4f:8000::1",
        "3fff::1",
        "5f00::1",
        "fc00::1",
        "fd00:ec2::254",
        "fe80::1",
        "fec0::1",
        "ff02::1",
    ] {
        assert_eq!(address_category(ip(s)), BlockedSpecial, "{s}");
    }
    for s in [
        "10.1.2.3",
        "172.16.0.1",
        "172.31.0.1",
        "192.168.1.2",
        "fd12:3456::1",
    ] {
        assert_eq!(address_category(ip(s)), PrivateSelfHostedCandidate, "{s}");
    }
    for s in [
        "8.8.8.8",
        "1.1.1.1",
        "172.15.0.1",
        "172.32.0.1",
        "2606:4700::1111",
        "2a01::1",
    ] {
        assert_eq!(address_category(ip(s)), PublicCandidate, "{s}");
    }
}
#[test]
fn public_default_rejects_entire_mixed_answer_set_and_platform_denies() {
    let p = public();
    let a = approve(&p, 5, 1000);
    for mixed in [
        vec![addr("8.8.8.8"), addr("10.1.2.3")],
        vec![addr("8.8.8.8"), addr("127.0.0.1")],
        vec![addr("8.8.8.8"), addr("::ffff:8.8.8.8")],
        vec![addr("2606:4700::1111"), addr("fd00:ec2::254")],
    ] {
        assert_eq!(
            prepare_peer_plan(&p, &resolved(&mixed, 6), &a, Counter(11)).unwrap_err(),
            PolicyError::Blocked
        );
    }
    let deny = BlockedPrefix::from_host_cidr(ip("8.8.8.0"), 24).unwrap();
    let platform = PlatformDeny::from_host_snapshot(Counter(2), &[deny]).unwrap();
    let p = DestinationPolicy::public_default(base_gateway(), Counter(1), platform).unwrap();
    let a = approve(&p, 5, 1000);
    assert_eq!(
        prepare_peer_plan(&p, &resolved(&pool(), 6), &a, Counter(11)).unwrap_err(),
        PolicyError::Blocked
    );
    assert!(BlockedPrefix::from_host_cidr(ip("8.8.8.8"), 24).is_err());
    assert!(BlockedPrefix::from_host_cidr(ip("::"), 129).is_err());
    let all = PlatformDeny::from_host_snapshot(
        Counter(1),
        &[BlockedPrefix::from_host_cidr(ip("0.0.0.0"), 0).unwrap()],
    )
    .unwrap();
    let p = DestinationPolicy::public_default(base_gateway(), Counter(1), all).unwrap();
    assert_eq!(
        prepare_peer_plan(
            &p,
            &resolved(&[addr("1.1.1.1")], 6),
            &approve(&p, 5, 1000),
            Counter(11)
        )
        .unwrap_err(),
        PolicyError::Blocked
    );
}
#[test]
fn dedicated_private_policy_requires_exact_reviewed_ips_and_never_metadata() {
    let g = base_gateway();
    let id = PrivateReviewId::from_host([7; 16]).unwrap();
    let pins = [ip("10.1.2.3"), ip("fd12::1")];
    for s in [
        "127.0.0.1",
        "169.254.169.254",
        "100.100.100.200",
        "fd00:ec2::254",
        "168.63.129.16",
        "fc00::1",
        "8.8.8.8",
    ] {
        assert_eq!(
            PrivateReviewShape::from_host_review(
                g.clone(),
                Counter(1),
                &platform(1),
                id,
                Counter(400),
                &[ip(s)]
            )
            .unwrap_err(),
            PolicyError::Blocked
        );
    }
    let r = PrivateReviewShape::from_host_review(
        g.clone(),
        Counter(1),
        &platform(1),
        id,
        Counter(400),
        &pins,
    )
    .unwrap();
    let p =
        DestinationPolicy::explicit_private(g.clone(), Counter(1), platform(1), r.clone()).unwrap();
    let a = approve(&p, 5, 1000);
    let approved = [addr("10.1.2.3"), addr("fd12::1")];
    let d = resolved(&approved, 6);
    let plan = prepare_peer_plan(&p, &d, &a, Counter(11)).unwrap();
    let attempt = plan
        .choose_once(&p, &d, &a, approved[1], Counter(12))
        .unwrap();
    assert_eq!(attempt.numeric_peer(), approved[1]);
    let checked = attempt
        .consume_peer_continuity(&p, &d, &a, approved[1], &vault(1, 1), Counter(13))
        .unwrap();
    assert_eq!(checked.expiry(), Counter(400));
    for s in ["10.1.2.4", "fd12::2", "8.8.8.8", "169.254.169.254"] {
        assert_eq!(
            prepare_peer_plan(&p, &resolved(&[addr(s)], 6), &a, Counter(11)).unwrap_err(),
            PolicyError::Blocked
        );
    }
    assert_eq!(
        prepare_peer_plan(&p, &d, &a, Counter(400)).unwrap_err(),
        PolicyError::Expired
    );
    assert_eq!(
        DestinationPolicy::explicit_private(
            gateway("aigx-policy.synthetic-review.net", 1, vault(1, 2)),
            Counter(1),
            platform(1),
            r.clone()
        )
        .unwrap_err(),
        PolicyError::Stale
    );
    let deny = PlatformDeny::from_host_snapshot(
        Counter(1),
        &[BlockedPrefix::from_host_cidr(ip("10.1.2.0"), 24).unwrap()],
    )
    .unwrap();
    assert_eq!(
        PrivateReviewShape::from_host_review(g.clone(), Counter(1), &deny, id, Counter(400), &pins)
            .unwrap_err(),
        PolicyError::Blocked
    );
    // Same revision but different platform rules cannot quietly inherit review.
    assert_eq!(
        DestinationPolicy::explicit_private(g.clone(), Counter(1), deny, r.clone()).unwrap_err(),
        PolicyError::Stale
    );
    let nonmatching = PlatformDeny::from_host_snapshot(
        Counter(1),
        &[BlockedPrefix::from_host_cidr(ip("10.99.0.0"), 16).unwrap()],
    )
    .unwrap();
    assert_eq!(
        DestinationPolicy::explicit_private(g, Counter(1), nonmatching, r).unwrap_err(),
        PolicyError::Stale
    );
}
#[test]
fn resolver_exact_query_chain_complete_answer_bounds_and_ttl() {
    let origin = base_gateway().origin().clone();
    let e = ResolverEpoch::from_host([6; 16]).unwrap();
    let good = pool();
    for alias in [
        "localhost",
        "aigx-policy.synthetic-review.net",
        "other.fixture.invalid",
        "router.local",
        "metadata.google.internal",
        "hidden.onion",
        "example.com",
        "upstream.synthetic-review.net.",
    ] {
        assert!(ResolvedObservation::from_host_resolver(
            origin.clone(),
            e,
            Counter(10),
            100,
            &[alias],
            &good
        )
        .is_err());
    }
    assert!(ResolvedObservation::from_host_resolver(
        origin.clone(),
        e,
        Counter(10),
        100,
        &["alias.synthetic-review.net", "alias.synthetic-review.net"],
        &good
    )
    .is_err());
    assert!(ResolvedObservation::from_host_resolver(
        origin.clone(),
        e,
        Counter(10),
        100,
        &["alias.synthetic-review.net"; MAX_DNS_ALIASES + 1],
        &good
    )
    .is_err());
    assert!(ResolvedObservation::from_host_resolver(
        origin.clone(),
        e,
        Counter(10),
        100,
        &[],
        &[good[0]; MAX_DNS_ANSWERS + 1]
    )
    .is_err());
    assert!(ResolvedObservation::from_host_resolver(
        origin.clone(),
        e,
        Counter(10),
        100,
        &[],
        &[good[0], good[0]]
    )
    .is_err());
    assert!(ResolvedObservation::from_host_resolver(
        origin.clone(),
        e,
        Counter(10),
        100,
        &[],
        &[SocketAddr::new(ip("8.8.8.8"), 8443)]
    )
    .is_err());
    let scoped = SocketAddr::V6(SocketAddrV6::new(
        Ipv6Addr::new(0x2606, 0x4700, 0, 0, 0, 0, 0, 1),
        443,
        0,
        1,
    ));
    assert!(ResolvedObservation::from_host_resolver(
        origin.clone(),
        e,
        Counter(10),
        100,
        &[],
        &[scoped]
    )
    .is_err());
    assert!(
        ResolvedObservation::from_host_resolver(origin.clone(), e, Counter(10), 0, &[], &good)
            .is_err()
    );
    assert!(ResolvedObservation::from_host_resolver(
        origin.clone(),
        e,
        Counter(u64::MAX),
        1,
        &[],
        &good
    )
    .is_err());
    for host in [
        "aigx.fixture.invalid",
        "api.example.net",
        "other.test",
        "hidden.onion",
    ] {
        assert!(DestinationPolicy::public_default(
            gateway(host, 1, vault(1, 1)),
            Counter(1),
            platform(1)
        )
        .is_err());
    }
    let d = ResolvedObservation::from_host_resolver(origin, e, Counter(10), u64::MAX, &[], &good)
        .unwrap();
    let p = public();
    let a = approve(&p, 5, 100000);
    assert!(prepare_peer_plan(&p, &d, &a, Counter(10 + MAX_DNS_FRESHNESS_MS)).is_err());
    let wrong = ResolvedObservation::from_host_resolver(
        HttpsOrigin::from_host_config("other.synthetic-review.net", 443).unwrap(),
        e,
        Counter(10),
        100,
        &[],
        &good,
    )
    .unwrap();
    assert_eq!(
        prepare_peer_plan(&p, &wrong, &a, Counter(11)).unwrap_err(),
        PolicyError::Stale
    );
}
#[test]
fn one_exact_numeric_peer_requires_same_review_resolution_policy_and_actual_peer() {
    let p = public();
    let a = approve(&p, 5, 1000);
    let good = pool();
    let r = resolved(&good, 6);
    let plan = prepare_peer_plan(&p, &r, &a, Counter(11)).unwrap();
    assert_eq!(
        plan.choose_once(&p, &r, &a, addr("1.1.1.1"), Counter(12))
            .unwrap_err(),
        PolicyError::PeerMismatch
    );
    let plan = prepare_peer_plan(&p, &r, &a, Counter(11)).unwrap();
    let changed = resolved(&good, 7);
    assert_eq!(
        plan.choose_once(&p, &changed, &a, good[0], Counter(12))
            .unwrap_err(),
        PolicyError::Stale
    );
    let plan = prepare_peer_plan(&p, &r, &a, Counter(11)).unwrap();
    let other = approve(&p, 8, 1000);
    assert_eq!(
        plan.choose_once(&p, &r, &other, good[0], Counter(12))
            .unwrap_err(),
        PolicyError::Stale
    );
    let plan = prepare_peer_plan(&p, &r, &a, Counter(11)).unwrap();
    let attempt = plan.choose_once(&p, &r, &a, good[0], Counter(12)).unwrap();
    assert_eq!(
        attempt
            .consume_peer_continuity(&p, &r, &a, good[1], &vault(1, 1), Counter(13))
            .unwrap_err(),
        PolicyError::PeerMismatch
    );
    let plan = prepare_peer_plan(&p, &r, &a, Counter(11)).unwrap();
    let attempt = plan.choose_once(&p, &r, &a, good[0], Counter(12)).unwrap();
    let new = resolved(&[good[0], addr("1.1.1.1")], 6);
    assert_eq!(
        attempt
            .consume_peer_continuity(&p, &new, &a, good[0], &vault(1, 1), Counter(13))
            .unwrap_err(),
        PolicyError::Stale
    );
    let plan = prepare_peer_plan(&p, &r, &a, Counter(11)).unwrap();
    let attempt = plan.choose_once(&p, &r, &a, good[0], Counter(12)).unwrap();
    assert_eq!(attempt.original_origin(), base_gateway().origin());
    assert_eq!(attempt.numeric_peer(), good[0]);
    let check = attempt
        .consume_peer_continuity(&p, &r, &a, good[0], &vault(1, 1), Counter(13))
        .unwrap();
    assert_eq!(check.numeric_peer(), good[0]);
    assert_eq!(check.expiry(), Counter(1000));
    assert!(matches!(
        Connector::new(
            OwnerEpoch::new([1; 16]).unwrap(),
            ExecutionClass::VerifiedHttps
        ),
        Err(ConnectorError::Unavailable)
    ));
}
#[test]
fn pre_secret_rejects_gateway_platform_approval_expiry_and_actual_vault_rotation() {
    let p = public();
    let a = approve(&p, 5, 99);
    let good = pool();
    let r = resolved(&good, 6);
    let plan = || {
        prepare_peer_plan(&p, &r, &a, Counter(11))
            .unwrap()
            .choose_once(&p, &r, &a, good[0], Counter(12))
            .unwrap()
    };
    for v in [vault(2, 1), vault(1, 2)] {
        assert_eq!(
            plan()
                .consume_peer_continuity(&p, &r, &a, good[0], &v, Counter(13))
                .unwrap_err(),
            PolicyError::VaultMismatch
        );
    }
    for policy in [
        DestinationPolicy::public_default(base_gateway(), Counter(2), platform(1)).unwrap(),
        DestinationPolicy::public_default(base_gateway(), Counter(1), platform(2)).unwrap(),
        DestinationPolicy::public_default(
            gateway("aigx-policy.synthetic-review.net", 1, vault(2, 1)),
            Counter(1),
            platform(1),
        )
        .unwrap(),
    ] {
        assert_eq!(
            plan()
                .consume_peer_continuity(&policy, &r, &a, good[0], &vault(1, 1), Counter(13))
                .unwrap_err(),
            PolicyError::Stale
        );
    }
    let shortened = approve(&p, 5, 98);
    assert_eq!(
        plan()
            .consume_peer_continuity(&p, &r, &shortened, good[0], &vault(1, 1), Counter(13))
            .unwrap_err(),
        PolicyError::Stale
    );
    assert_eq!(
        plan()
            .consume_peer_continuity(&p, &r, &a, good[0], &vault(1, 1), Counter(99))
            .unwrap_err(),
        PolicyError::Expired
    );
    assert_eq!(
        plan()
            .consume_peer_continuity(&p, &r, &a, good[0], &vault(1, 1), Counter(11))
            .unwrap_err(),
        PolicyError::Expired
    );
    let changed_alias = ResolvedObservation::from_host_resolver(
        base_gateway().origin().clone(),
        ResolverEpoch::from_host([6; 16]).unwrap(),
        Counter(10),
        5000,
        &["other.synthetic-review.net"],
        &good,
    )
    .unwrap();
    assert_eq!(
        plan()
            .consume_peer_continuity(&p, &changed_alias, &a, good[0], &vault(1, 1), Counter(13))
            .unwrap_err(),
        PolicyError::Stale
    );
}
