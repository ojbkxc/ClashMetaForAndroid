//! One on-demand, authenticated Meow DNS cache view. No resolver query, no
//! history/persistence, and no source server URL (it may carry credentials).
use crate::meow_api::{encode_query_value, MeowApiClient};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

pub(super) const DEFAULT_LIMIT: usize = 256;
const MAX_LIMIT: usize = 1024;
const MAX_SEARCH_BYTES: usize = 512;
const MAX_NAME_BYTES: usize = 1024;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum DnsCacheError {
    InvalidQuery,
    Unavailable,
    InvalidResponse,
}

impl DnsCacheError {
    pub(super) fn wire(&self) -> (&'static str, &'static str) {
        match self {
            Self::InvalidQuery => ("400 Bad Request", "DNS 缓存查询参数无效"),
            Self::Unavailable => ("409 Conflict", "核心未就绪或已变更"),
            Self::InvalidResponse => ("502 Bad Gateway", "DNS 缓存暂不可用"),
        }
    }
}

pub(super) struct DnsCacheQuery {
    search: Option<String>,
    limit: usize,
}

impl DnsCacheQuery {
    pub(super) fn new(search: Option<String>, limit: Option<String>) -> Result<Self, DnsCacheError> {
        let limit = match limit.as_deref() {
            None => DEFAULT_LIMIT,
            Some(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => {
                s.parse::<usize>().ok().filter(|n| (1..=MAX_LIMIT).contains(n))
                    .ok_or(DnsCacheError::InvalidQuery)?
            }
            _ => return Err(DnsCacheError::InvalidQuery),
        };
        if search.as_ref().is_some_and(|s| {
            s.len() > MAX_SEARCH_BYTES || s.chars().any(char::is_control)
        }) {
            return Err(DnsCacheError::InvalidQuery);
        }
        let search = search.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        Ok(Self { search, limit })
    }

    fn path(&self) -> String {
        let mut path = format!("/dns/results?limit={}", self.limit);
        if let Some(search) = &self.search {
            path.push_str("&search=");
            path.push_str(&encode_query_value(search));
        }
        path
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct DnsCacheEntry {
    name: String,
    ips: Vec<IpAddr>,
    ttl: u64,
}

#[derive(Debug, Serialize)]
pub(super) struct DnsCacheSnapshot {
    entries: Vec<DnsCacheEntry>,
    limit: usize,
    // Upstream has no total count. A full result may have more matches.
    may_have_more: bool,
}

fn parse_response(status: u16, bytes: &[u8], limit: usize) -> Result<DnsCacheSnapshot, DnsCacheError> {
    if status != 200 {
        return Err(DnsCacheError::InvalidResponse);
    }
    // The controller client already bounds the wire response. Ignore unknown
    // fields, notably from_server, rather than returning source URLs.
    let entries: Vec<DnsCacheEntry> =
        serde_json::from_slice(bytes).map_err(|_| DnsCacheError::InvalidResponse)?;
    if entries.len() > limit || entries.iter().any(|row| {
        row.name.is_empty() || row.name.len() > MAX_NAME_BYTES ||
            row.name.chars().any(char::is_control)
    }) {
        return Err(DnsCacheError::InvalidResponse);
    }
    Ok(DnsCacheSnapshot { may_have_more: entries.len() == limit, entries, limit })
}

/// The exact in-memory owner (including its controller identity) must still
/// be current before and after the single authenticated cache snapshot.
/// This observer does not depend on the chosen rule/global/direct mode.
pub(super) fn read_dns_cache<S: Eq>(
    query: &DnsCacheQuery,
    scope: impl Fn() -> Option<S>,
    client: impl FnOnce() -> Result<MeowApiClient, String>,
) -> Result<DnsCacheSnapshot, DnsCacheError> {
    let owner = scope().ok_or(DnsCacheError::Unavailable)?;
    let client = client().map_err(|_| DnsCacheError::Unavailable)?;
    if scope().as_ref() != Some(&owner) {
        return Err(DnsCacheError::Unavailable);
    }
    let response = client.request("GET", &query.path(), None)
        .map_err(|_| DnsCacheError::InvalidResponse);
    let result = response.and_then(|r| parse_response(r.status, &r.body, query.limit));
    if scope().as_ref() != Some(&owner) {
        return Err(DnsCacheError::Unavailable);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn query_is_bounded_and_only_reads_results() {
        let q = DnsCacheQuery::new(Some("a/b ?&".into()), Some("3".into())).unwrap();
        assert_eq!(q.path(), "/dns/results?limit=3&search=a%2Fb+%3F%26");
        assert_eq!(DnsCacheQuery::new(None, None).unwrap().path(), "/dns/results?limit=256");
        for bad in ["0", "1025", "-1", "+2", "", "1.5", " 5", "184467440737095516160"] {
            assert!(matches!(DnsCacheQuery::new(None, Some(bad.into())), Err(DnsCacheError::InvalidQuery)));
        }
        assert!(DnsCacheQuery::new(Some("bad\rquery".into()), None).is_err());
        assert!(DnsCacheQuery::new(Some("x".repeat(MAX_SEARCH_BYTES + 1)), None).is_err());
    }

    #[test]
    fn available_empty_negative_and_expiring_rows_remain_distinct() {
        let empty = parse_response(200, b"[]", 2).unwrap();
        assert!(empty.entries.is_empty());
        assert!(!empty.may_have_more);
        let valid = br#"[{"name":"mixed.invalid","ips":["192.0.2.1","2001:db8::1"],"ttl":7,"from_server":"https://example.invalid/?token=SYNTHETIC_SECRET"},{"name":"negative.invalid","ips":[],"ttl":0}]"#;
        let value = serde_json::to_value(parse_response(200, valid, 2).unwrap()).unwrap();
        assert_eq!(value["entries"][0]["ips"][1], "2001:db8::1");
        assert_eq!(value["entries"][1]["ips"], serde_json::json!([]));
        assert_eq!(value["entries"][1]["ttl"], 0);
        assert_eq!(value["may_have_more"], true);
        assert!(!value.to_string().contains("SYNTHETIC_SECRET"));
        assert!(!value.to_string().contains("from_server"));
        assert!(parse_response(200, valid, 1).is_err());
        for bad in [
            r#"{}"#, r#"null"#, r#"[{"name":"bad","ips":["not-ip"],"ttl":3}]"#,
            r#"[{"name":"bad","ips":[],"ttl":-1}]"#, r#"[{"name":"bad","ips":[]}]"#,
            r#"[{"name":"bad\u000a","ips":[],"ttl":1}]"#,
        ] {
            assert!(parse_response(200, bad.as_bytes(), 2).is_err());
        }
        assert!(parse_response(503, b"[]", 2).is_err());
    }

    #[test]
    fn exact_authenticated_get_and_scope_retirement() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().unwrap();
                sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut req = Vec::new();
                while !req.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    sock.read_exact(&mut byte).unwrap();
                    req.push(byte[0]);
                    assert!(req.len() <= 4096);
                }
                let req = String::from_utf8(req).unwrap();
                assert!(req.starts_with("GET /dns/results?limit=256&search=example.invalid HTTP/1.1"));
                assert!(req.contains("Authorization: Bearer fixture-dns"));
                // True empty is still a valid cache result.
                sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]").unwrap();
            }
        });
        let q = DnsCacheQuery::new(Some("example.invalid".into()), None).unwrap();
        let live = read_dns_cache(&q, || Some(1u8),
            || Ok(MeowApiClient::new(port, "fixture-dns".into()))).unwrap();
        assert!(live.entries.is_empty());
        let checks = Cell::new(0);
        let result = read_dns_cache(
            &q,
            || { let n = checks.get() + 1; checks.set(n); Some(if n < 3 { 1 } else { 2 }) },
            || Ok(MeowApiClient::new(port, "fixture-dns".into())),
        );
        assert!(matches!(result, Err(DnsCacheError::Unavailable)));
        assert_eq!(checks.get(), 3);
        handle.join().unwrap();
        let absent = read_dns_cache(&q, || None::<u8>,
            || panic!("stopped core must not construct a client"));
        assert!(matches!(absent, Err(DnsCacheError::Unavailable)));

        let owner = Cell::new(1);
        let changed = read_dns_cache(&q, || Some(owner.get()), || {
            owner.set(2);
            Ok(MeowApiClient::new(1, "fixture-never-called".into()))
        });
        assert!(matches!(changed, Err(DnsCacheError::Unavailable)));
    }
}
