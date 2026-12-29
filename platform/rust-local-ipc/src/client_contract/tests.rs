use super::*;
use serde_json::{json, Value};

pub(crate) fn token() -> SnapshotToken {
    SnapshotToken {
        owner: OwnerEpoch::new([11; 16]).unwrap(),
        profile: None,
        generation: Counter(0),
        state_version: Counter(17),
    }
}
pub(crate) fn value(state: &str, clean: bool) -> Value {
    let t = token();
    json!({
        "version":PROJECTION_VERSION,"host":"linux_headless",
        "status":{
            "version":CONTRACT_VERSION,
            "token":t,"state":state,"mode":null,"capabilities":[],"write_pending":false
        },"access":"unknown","stopped_clean":clean,"read_capabilities":[]
    })
}
fn decode(v: &Value) -> Result<LocalStatusView, ClientError> {
    decode_local_status(&serde_json::to_vec(v).unwrap(), token())
}
#[test]
fn exact_offline_display_view_and_all_u64_values_remain_canonical() {
    for (name, state) in [
        ("stopped", OfflineDisplayState::Stopped),
        ("validating", OfflineDisplayState::Validating),
        ("starting", OfflineDisplayState::Starting),
        ("stopping", OfflineDisplayState::Stopping),
        ("failed", OfflineDisplayState::Failed),
        ("unknown", OfflineDisplayState::Unknown),
    ] {
        let v = decode(&value(name, name == "stopped")).unwrap();
        assert_eq!(v.state(), state);
        assert_eq!(v.owner(), token().owner);
        assert_eq!(v.state_version(), token().state_version);
        assert_eq!(v.stopped_clean(), name == "stopped");
        assert!(!v.write_pending());
    }
    let mut v = value("unknown", false);
    let max = SnapshotToken {
        state_version: Counter(u64::MAX),
        ..token()
    };
    v["status"]["token"]["state_version"] = json!(u64::MAX.to_string());
    v["status"]["write_pending"] = json!(true);
    let result = decode_local_status(&serde_json::to_vec(&v).unwrap(), max).unwrap();
    assert_eq!(result.state_version(), Counter(u64::MAX));
    assert!(result.write_pending());
}
#[test]
fn every_unknown_runtime_field_even_null_and_missing_required_fields_rejected() {
    for field in [
        "proxies",
        "profiles",
        "routes",
        "diagnostics",
        "traffic",
        "traffic_ranking",
        "grant",
        "secret",
    ] {
        let mut v = value("unknown", false);
        v[field] = Value::Null;
        assert_eq!(decode(&v), Err(ClientError::Malformed));
    }
    for field in [
        "version",
        "host",
        "status",
        "access",
        "stopped_clean",
        "read_capabilities",
    ] {
        let mut v = value("unknown", false);
        v.as_object_mut().unwrap().remove(field);
        assert_eq!(decode(&v), Err(ClientError::Malformed));
    }
    for field in [
        "version",
        "token",
        "state",
        "mode",
        "capabilities",
        "write_pending",
    ] {
        let mut v = value("unknown", false);
        v["status"].as_object_mut().unwrap().remove(field);
        assert_eq!(decode(&v), Err(ClientError::Malformed));
    }
    for field in ["owner", "profile", "generation", "state_version"] {
        let mut v = value("unknown", false);
        v["status"]["token"].as_object_mut().unwrap().remove(field);
        assert_eq!(decode(&v), Err(ClientError::Malformed));
    }
    let mut extra = value("unknown", false);
    extra["status"]["actor"] = json!("forbidden");
    assert_eq!(decode(&extra), Err(ClientError::Malformed));
    let mut extra = value("unknown", false);
    extra["status"]["token"]["epoch"] = Value::Null;
    assert_eq!(decode(&extra), Err(ClientError::Malformed));
}
#[test]
fn bad_state_versions_host_mode_caps_access_and_cleanup_inconsistent_rejected() {
    for (path, bad) in [
        ("/version", json!(99)),
        ("/host", json!("android_module")),
        ("/access", json!("verified")),
        ("/read_capabilities", json!(["traffic_totals"])),
        ("/status/version", json!(99)),
        ("/status/state", json!("ready")),
        ("/status/mode", json!("global")),
        ("/status/capabilities", json!(["set_mode"])),
        ("/status/token/profile", json!({})),
        ("/status/token/generation", json!(0)),
        ("/status/token/state_version", json!("017")),
        ("/status/token/state_version", json!(17)),
        ("/status/write_pending", json!(1)),
        ("/stopped_clean", json!(true)),
    ] {
        let mut v = value("unknown", false);
        *v.pointer_mut(path).unwrap() = bad;
        assert_eq!(decode(&v), Err(ClientError::Malformed), "{path}");
    }
    assert_eq!(
        decode(&value("stopped", false)),
        Err(ClientError::Malformed)
    );
    let mut pending = value("stopped", true);
    pending["status"]["write_pending"] = json!(true);
    assert_eq!(decode(&pending), Err(ClientError::Malformed));
}
#[test]
fn exact_expected_owner_generation_and_revision_not_just_monotonic() {
    let mut v = value("unknown", false);
    v["status"]["token"]["owner"] =
        serde_json::to_value(OwnerEpoch::new([13; 16]).unwrap()).unwrap();
    assert_eq!(decode(&v), Err(ClientError::Stale));
    for revision in ["0", "16", "18", "18446744073709551615"] {
        let mut v = value("unknown", false);
        v["status"]["token"]["state_version"] = json!(revision);
        assert_eq!(decode(&v), Err(ClientError::Stale));
    }
    let mut v = value("unknown", false);
    v["status"]["token"]["generation"] = json!("1");
    assert_eq!(decode(&v), Err(ClientError::Stale));
    let raw = serde_json::to_vec(&value("unknown", false)).unwrap();
    assert_eq!(
        decode_local_status(
            &raw,
            SnapshotToken {
                state_version: Counter(0),
                ..token()
            }
        ),
        Err(ClientError::Stale)
    );
    assert_eq!(
        decode_local_status(
            &raw,
            SnapshotToken {
                generation: Counter(1),
                ..token()
            }
        ),
        Err(ClientError::Stale)
    );
    assert_eq!(
        decode_local_status(
            &raw,
            SnapshotToken {
                profile: Some(lxseek_rust_control::ProfileRevision {
                    profile: lxseek_rust_control::ProfileId::new([4; 16]).unwrap(),
                    revision: Counter(1)
                }),
                ..token()
            }
        ),
        Err(ClientError::Stale)
    );
}
#[test]
fn exact_json_duplicate_fields_truncation_and_size_limit() {
    let raw = serde_json::to_vec(&value("unknown", false)).unwrap();
    for n in 0..raw.len() {
        assert_eq!(
            decode_local_status(&raw[..n], token()),
            Err(ClientError::Malformed)
        );
    }
    let mut duplicate = br#"{"version":1,"#.to_vec();
    duplicate.extend_from_slice(&raw[1..]);
    assert_eq!(
        decode_local_status(&duplicate, token()),
        Err(ClientError::Malformed)
    );
    let mut extra = raw.clone();
    extra.extend_from_slice(b"{}");
    assert_eq!(
        decode_local_status(&extra, token()),
        Err(ClientError::Malformed)
    );
    assert_eq!(
        decode_local_status(&vec![b' '; MAX_REPLY_BYTES + 1], token()),
        Err(ClientError::Capacity)
    );
}
