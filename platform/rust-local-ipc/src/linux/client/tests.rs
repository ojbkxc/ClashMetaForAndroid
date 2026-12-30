use super::*;
use crate::client_contract::tests::{token, value};
use serde_json::json;

fn framed(body: &[u8]) -> Vec<u8> {
    let mut f = (body.len() as u32).to_be_bytes().to_vec();
    f.extend_from_slice(body);
    f
}
fn read_request_exact(peer: &mut UnixStream) {
    peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut request = Vec::new();
    peer.read_to_end(&mut request).unwrap();
    assert!(request.len() >= 4);
    let n = u32::from_be_bytes(request[..4].try_into().unwrap()) as usize;
    assert_eq!(n + 4, request.len());
    assert!(n <= MAX_REQUEST_BYTES);
    assert_eq!(decode_request(&request[4..]), Ok(Request::ReadStatus));
}
fn roundtrip(
    response: Vec<u8>,
    delay_eof: Duration,
    due_ms: u64,
    expiry_ms: u64,
) -> Result<LocalStatusView, ClientError> {
    let (client, mut peer) = UnixStream::pair().unwrap();
    let thread = std::thread::spawn(move || {
        read_request_exact(&mut peer);
        let _ = peer.write_all(&response);
        std::thread::sleep(delay_eof);
    });
    let start = Instant::now();
    let expiry = Counter(monotonic_ms().unwrap().0 + expiry_ms);
    let r = exchange(
        client,
        token(),
        start + Duration::from_millis(due_ms),
        expiry,
        || Ok(()),
    );
    thread.join().unwrap();
    r.map(|reply| reply.view)
}
#[test]
fn actual_kernel_pair_fixed_read_status_request_and_exact_reply_eof() {
    let good = framed(&serde_json::to_vec(&value("starting", false)).unwrap());
    let result = roundtrip(good, Duration::ZERO, 1000, 1000).unwrap();
    assert_eq!(result.state(), OfflineDisplayState::Starting);
    assert_eq!(result.state_version(), Counter(17));
    assert!(!result.stopped_clean());
}
#[test]
fn actual_kernel_pair_rejects_truncated_oversized_malformed_stale_and_trailing() {
    let good = framed(&serde_json::to_vec(&value("unknown", false)).unwrap());
    let mut extra = good.clone();
    extra.push(0);
    for response in [
        vec![],
        good[..2].to_vec(),
        good[..good.len() - 1].to_vec(),
        extra,
        0u32.to_be_bytes().to_vec(),
        framed(b"{malformed]"),
    ] {
        assert_eq!(
            roundtrip(response, Duration::ZERO, 1000, 1000),
            Err(ClientError::Malformed)
        );
    }
    assert_eq!(
        roundtrip(
            ((MAX_REPLY_BYTES + 1) as u32).to_be_bytes().to_vec(),
            Duration::ZERO,
            1000,
            1000
        ),
        Err(ClientError::Capacity)
    );
    let mut stale = value("unknown", false);
    stale["status"]["token"]["state_version"] = json!("18");
    assert_eq!(
        roundtrip(
            framed(&serde_json::to_vec(&stale).unwrap()),
            Duration::ZERO,
            1000,
            1000
        ),
        Err(ClientError::Stale)
    );
    let mut extra = value("unknown", false);
    extra["traffic_ranking"] = serde_json::Value::Null;
    assert_eq!(
        roundtrip(
            framed(&serde_json::to_vec(&extra).unwrap()),
            Duration::ZERO,
            1000,
            1000
        ),
        Err(ClientError::Malformed)
    );
}
#[test]
fn actual_kernel_pair_requires_eof_and_original_deadline_or_expiry() {
    let response = framed(&serde_json::to_vec(&value("starting", false)).unwrap());
    let start = Instant::now();
    assert_eq!(
        roundtrip(response.clone(), Duration::from_millis(220), 80, 1000),
        Err(ClientError::Timeout)
    );
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(
        roundtrip(response, Duration::from_millis(220), 1000, 80),
        Err(ClientError::Unauthorized)
    );
}
#[test]
fn actual_peer_credentials_check_exact_uid_and_pid_without_privilege_change() {
    let (one, _other) = UnixStream::pair().unwrap();
    let peer = peer_credentials(&one).unwrap();
    let mut expected = EndpointIdentity {
        root: PathBuf::from("/unused"),
        dir_dev: 0,
        dir_ino: 0,
        socket_dev: 0,
        socket_ino: 0,
        uid: unsafe { libc::geteuid() },
        pid: unsafe { libc::getpid() },
    };
    assert_eq!(peer.uid, expected.uid);
    assert_eq!(peer.pid, expected.pid);
    assert_eq!(expected.check_peer(&one), Ok(()));
    expected.pid = expected.pid.wrapping_add(1);
    assert_eq!(expected.check_peer(&one), Err(ClientError::Unauthorized));
    expected.pid = peer.pid;
    expected.uid = expected.uid.wrapping_add(1);
    assert_eq!(expected.check_peer(&one), Err(ClientError::Unauthorized));
}

#[test]
fn valid_same_token_but_different_state_or_pending_is_not_reviewed_scope() {
    let view = decode_local_status(
        &serde_json::to_vec(&value("starting", false)).unwrap(),
        token(),
    )
    .unwrap();
    assert_eq!(
        check_expected_view(view, OfflineDisplayState::Starting, false),
        Ok(view)
    );
    assert_eq!(
        check_expected_view(view, OfflineDisplayState::Unknown, false),
        Err(ClientError::Stale)
    );
    assert_eq!(
        check_expected_view(view, OfflineDisplayState::Starting, true),
        Err(ClientError::Stale)
    );
}

#[test]
fn actual_kernel_pair_preserves_exact_web_frame_for_existing_static_model() {
    let body = serde_json::to_vec(&value("starting", false)).unwrap();
    let expected_body = body.clone();
    let (client, mut peer) = UnixStream::pair().unwrap();
    let writer = std::thread::spawn(move || {
        read_request_exact(&mut peer);
        peer.write_all(&framed(&body)).unwrap();
    });
    let due = Instant::now() + Duration::from_secs(3);
    let expiry = Counter(monotonic_ms().unwrap().0 + 3000);
    // Kernel pair verifies the exact shared exchange, not pathname/peer
    // authentication. The separate real broker test covers that boundary.
    let received = exchange(client, token(), due, expiry, || Ok(())).unwrap();
    writer.join().unwrap();
    received.publish(|publication| {
        assert_eq!(publication.json(), expected_body);
        assert_eq!(publication.view().state(), OfflineDisplayState::Starting);
        super::super::web_fixture::assert_web_ui_publication(
            token(),
            OfflineDisplayState::Starting,
            false,
            false,
            publication.json(),
        );
    });
}
