//! Optional native HTTP transport candidate; foreground Linux consent is opt-in.
//! Owner must review offer/time/current checkpoint and grant one exact transfer.
use lxseek_rust_plugin_package::{
    validate_transfer_response, ResponseError, ReviewedMarketOffer, MAX_DOWNLOAD_CHUNK, MAX_PACK,
};
use std::{io::Read, time::Duration};
#[cfg(all(target_os = "linux", any(test, feature = "linux-transfer")))]
#[allow(dead_code)]
mod coordinator;
#[cfg(all(target_os = "linux", feature = "linux-native-consent"))]
#[allow(dead_code)]
mod native_authority;
#[cfg(all(target_os = "linux", feature = "linux-native-consent"))]
pub use native_authority::run_native_cli;
use url::Url;
const RELEASE_PREFIX: &str = "https://github.com/ojbkxc/ClashMetaForAndroid/releases/download/";
const CDN_PREFIX: &str =
    "https://release-assets.githubusercontent.com/github-production-release-asset/1258010764/";
const HEADERS: [&str; 5] = [
    "Content-Length",
    "Content-Range",
    "ETag",
    "Content-Encoding",
    "Transfer-Encoding",
];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpError {
    Identity,
    Request,
    Redirect,
    Header,
    Body,
    Response(ResponseError),
}
impl From<ResponseError> for HttpError {
    fn from(e: ResponseError) -> Self {
        Self::Response(e)
    }
}
fn canonical(offer: &ReviewedMarketOffer) -> Result<String, HttpError> {
    let tag = offer.release();
    let asset = offer.asset();
    if !tag.starts_with('v')
        || !tag[1..].bytes().all(|b| b.is_ascii_digit() || b == b'.')
        || asset.is_empty()
        || asset.len() > 160
        || !asset
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
        || !asset.ends_with(".lxwp")
    {
        return Err(HttpError::Identity);
    }
    Ok(format!("{RELEASE_PREFIX}{tag}/{asset}"))
}
fn cdn_redirect(location: &str) -> Result<&str, HttpError> {
    if location.len() > 8192
        || !location.starts_with(CDN_PREFIX)
        || location
            .bytes()
            .any(|b| b <= 0x20 || b >= 0x7f || b == b'\\')
    {
        return Err(HttpError::Redirect);
    }
    let u = Url::parse(location).map_err(|_| HttpError::Redirect)?;
    let path = u
        .path()
        .strip_prefix("/github-production-release-asset/1258010764/")
        .ok_or(HttpError::Redirect)?;
    if u.scheme() != "https"
        || u.host_str() != Some("release-assets.githubusercontent.com")
        || !u.username().is_empty()
        || u.password().is_some()
        || u.port_or_known_default() != Some(443)
        || u.fragment().is_some()
        || u.query().is_none_or(str::is_empty)
        || u.as_str() != location
        || path.is_empty()
        || path.len() > 128
        || !path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(HttpError::Redirect);
    }
    Ok(location)
}
fn agent(https_only: bool) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .redirects(0)
        .https_only(https_only)
        .max_idle_connections(0)
        .max_idle_connections_per_host(0)
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(10))
        .timeout_write(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .build()
}
fn outbound(offset: usize, total: usize, etag: Option<&str>) -> Result<(), HttpError> {
    if total == 0 || total > MAX_PACK || offset >= total {
        return Err(HttpError::Identity);
    }
    if offset > 0 || etag.is_some() {
        let etag = etag.ok_or(HttpError::Identity)?;
        let len = (total - offset).to_string();
        let range = format!("bytes {}-{}/{}", offset, total - 1, total);
        if offset == 0 {
            validate_transfer_response(
                200,
                offset,
                total,
                Some(etag),
                &[("ETag", etag), ("Content-Length", &len)],
            )?;
        } else {
            validate_transfer_response(
                206,
                offset,
                total,
                Some(etag),
                &[
                    ("ETag", etag),
                    ("Content-Length", &len),
                    ("Content-Range", &range),
                ],
            )?;
        }
    }
    Ok(())
}
fn request(
    a: &ureq::Agent,
    url: &str,
    offset: usize,
    total: usize,
    etag: Option<&str>,
) -> Result<ureq::Response, HttpError> {
    outbound(offset, total, etag)?;
    let mut r = a
        .get(url)
        .set("Accept-Encoding", "identity")
        .set("Connection", "close")
        .set("Cache-Control", "no-cache")
        .set("User-Agent", "lxseek-optional-market/1");
    if offset > 0 {
        r = r
            .set("Range", &format!("bytes={offset}-"))
            .set("If-Range", etag.ok_or(HttpError::Identity)?);
    } else if let Some(etag) = etag {
        r = r.set("If-Match", etag);
    }
    r.call().map_err(|_| HttpError::Request)
}
fn unique_location(resp: &ureq::Response) -> Result<&str, HttpError> {
    let names = resp.headers_names();
    let values = resp.all("Location");
    if names.len() > 128
        || names
            .iter()
            .filter(|n| n.eq_ignore_ascii_case("Location"))
            .count()
            != 1
        || values.len() != 1
    {
        return Err(HttpError::Redirect);
    }
    cdn_redirect(values[0])
}
/// Keep private until separately reviewed native user consent/lease issuer is
/// integrated. No externally callable production download or default traffic.
#[allow(dead_code)]
fn open_github(
    offer: &ReviewedMarketOffer,
    offset: usize,
    etag: Option<&str>,
) -> Result<HttpBody, HttpError> {
    let start = canonical(offer)?;
    let a = agent(true);
    let first = request(&a, &start, offset, offer.size(), etag)?;
    let resp = if matches!(first.status(), 301 | 302 | 303 | 307 | 308) {
        let next = unique_location(&first)?.to_owned();
        drop(first);
        request(&a, &next, offset, offer.size(), etag)?
    } else {
        first
    };
    admit_response(resp, offset, offer.size(), etag)
}
pub struct HttpBody {
    status: u16,
    headers: Vec<(String, String)>,
    remaining: usize,
    reader: Box<dyn Read + Send + Sync>,
    eof: bool,
    failed: bool,
}
impl HttpBody {
    pub fn status(&self) -> u16 {
        self.status
    }
    pub fn headers(&self) -> Vec<(&str, &str)> {
        self.headers
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect()
    }
    /// Return 0 only after complete admitted framed HTTP body reaches EOF.
    /// Caller validates exact stage binding and final package SHA/signature.
    pub fn read_chunk(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        if self.failed || buf.is_empty() || buf.len() > MAX_DOWNLOAD_CHUNK {
            return Err(HttpError::Body);
        }
        if self.eof {
            return Ok(0);
        }
        let mut probe = [0u8; 1];
        let count = self.remaining.min(buf.len());
        let res = if count == 0 {
            self.reader.read(&mut probe)
        } else {
            self.reader.read(&mut buf[..count])
        };
        match res {
            Ok(0) if self.remaining == 0 => {
                self.eof = true;
                Ok(0)
            }
            Ok(n) if n > 0 && count > 0 && n <= count => {
                self.remaining -= n;
                Ok(n)
            }
            _ => {
                self.failed = true;
                Err(HttpError::Body)
            }
        }
    }
}
fn admit_response(
    resp: ureq::Response,
    offset: usize,
    total: usize,
    etag: Option<&str>,
) -> Result<HttpBody, HttpError> {
    let names = resp.headers_names();
    if names.len() > 128 {
        return Err(HttpError::Header);
    }
    let mut headers = Vec::new();
    for name in HEADERS {
        let values = resp.all(name);
        if values.len()
            != names
                .iter()
                .filter(|n| n.eq_ignore_ascii_case(name))
                .count()
        {
            return Err(HttpError::Header);
        }
        for value in values {
            if value.len() > 8192 {
                return Err(HttpError::Header);
            }
            headers.push((name.to_owned(), value.to_owned()));
        }
    }
    let refs: Vec<_> = headers
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let status = resp.status();
    let binding = validate_transfer_response(status, offset, total, etag, &refs)?;
    Ok(HttpBody {
        status,
        headers,
        remaining: binding.bytes_remaining,
        reader: resp.into_reader(),
        eof: false,
        failed: false,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };
    fn fixture(response: impl AsRef<[u8]>) -> (String, thread::JoinHandle<String>) {
        let response = response.as_ref().to_vec();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let h = thread::spawn(move || {
            let mut conn = None;
            for _ in 0..200 {
                match listener.accept() {
                    Ok((s, _)) => {
                        conn = Some(s);
                        break;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10))
                    }
                    Err(e) => panic!("fixture accept: {e}"),
                }
            }
            let mut conn = conn.expect("no fixture request");
            conn.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            conn.set_write_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut data = Vec::new();
            let mut b = [0u8; 256];
            while !data.ends_with(b"\r\n\r\n") {
                let n = conn.read(&mut b).unwrap();
                assert!(n > 0 && data.len() + n <= 8192);
                data.extend_from_slice(&b[..n]);
            }
            let _ = conn.write_all(&response);
            String::from_utf8(data).unwrap().to_ascii_lowercase()
        });
        (format!("http://{addr}/fixture"), h)
    }
    #[test]
    fn real_loopback_initial_body_and_exact_eof() {
        let (url,h)=fixture(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nETag: \"one\"\r\nConnection: close\r\n\r\nabcdef");
        let mut body = admit_response(
            request(&agent(false), &url, 0, 6, None).unwrap(),
            0,
            6,
            None,
        )
        .unwrap();
        assert_eq!(body.status(), 200);
        assert!(body.headers().contains(&("ETag", "\"one\"")));
        let mut out = Vec::new();
        let mut b = [0u8; 2];
        loop {
            let n = body.read_chunk(&mut b).unwrap();
            if n == 0 {
                break;
            }
            out.extend_from_slice(&b[..n]);
        }
        assert_eq!(out, b"abcdef");
        let req = h.join().unwrap();
        assert!(req.contains("accept-encoding: identity\r\n"));
        assert!(
            !req.contains("authorization:") && !req.contains("cookie:") && !req.contains("range:")
        );
    }
    #[test]
    fn real_loopback_strong_etag_range_resume() {
        let (url,h)=fixture(b"HTTP/1.1 206 Partial Content\r\nContent-Length: 3\r\nContent-Range: bytes 3-5/6\r\nETag: \"one\"\r\nConnection: close\r\n\r\ndef");
        let mut body = admit_response(
            request(&agent(false), &url, 3, 6, Some("\"one\"")).unwrap(),
            3,
            6,
            Some("\"one\""),
        )
        .unwrap();
        let mut out = Vec::new();
        let mut b = [0u8; 2];
        loop {
            let n = body.read_chunk(&mut b).unwrap();
            if n == 0 {
                break;
            }
            out.extend_from_slice(&b[..n]);
        }
        assert_eq!(out, b"def");
        let req = h.join().unwrap();
        assert!(req.contains("range: bytes=3-\r\n") && req.contains("if-range: \"one\"\r\n"));
    }
    #[test]
    fn real_loopback_rejects_duplicate_missing_weak_and_wrong_range_before_body() {
        let responses:[&'static [u8];4]=[
            b"HTTP/1.1 206 Partial Content\r\nContent-Length: 3\r\nContent-Range: bytes 3-5/6\r\nETag: \"one\"\r\nETag: \"one\"\r\n\r\ndef",
            b"HTTP/1.1 206 Partial Content\r\nContent-Length: 3\r\nContent-Range: bytes 3-5/6\r\n\r\ndef",
            b"HTTP/1.1 206 Partial Content\r\nContent-Length: 3\r\nContent-Range: bytes 3-5/6\r\nETag: W/\"one\"\r\n\r\ndef",
            b"HTTP/1.1 206 Partial Content\r\nContent-Length: 3\r\nContent-Range: bytes 3-5/7\r\nETag: \"one\"\r\n\r\ndef"];
        for response in responses {
            let (url, h) = fixture(response);
            assert!(request(&agent(false), &url, 3, 6, Some("\"one\""))
                .and_then(|r| admit_response(r, 3, 6, Some("\"one\"")))
                .is_err());
            h.join().unwrap();
        }
    }
    #[test]
    fn real_loopback_short_body_never_yields_eof_success() {
        let (url,h)=fixture(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nETag: \"one\"\r\nConnection: close\r\n\r\nabc");
        let mut body = admit_response(
            request(&agent(false), &url, 0, 6, None).unwrap(),
            0,
            6,
            None,
        )
        .unwrap();
        let mut b = [0u8; 6];
        loop {
            match body.read_chunk(&mut b) {
                Ok(0) => panic!("false complete"),
                Ok(_) => {}
                Err(HttpError::Body) => break,
                Err(_) => panic!("unexpected error"),
            }
        }
        h.join().unwrap();
    }
    #[test]
    fn redirect_strict_and_outbound_no_header_injection() {
        let ok="https://release-assets.githubusercontent.com/github-production-release-asset/1258010764/aaaa-bbbb?sig=synthetic";
        assert!(cdn_redirect(ok).is_ok());
        for bad in ["https://evil.example/path", "http://release-assets.githubusercontent.com/github-production-release-asset/1258010764/id?q=1", "//release-assets.githubusercontent.com/path", "https://release-assets.githubusercontent.com/github-production-release-asset/999/id?q=1", "https://release-assets.githubusercontent.com/github-production-release-asset/1258010764/../id?q=1", "https://release-assets.githubusercontent.com/github-production-release-asset/1258010764/id?q=1#x", "https://release-assets.githubusercontent.com.evil.example/github-production-release-asset/1258010764/id?q=1"]{assert!(cdn_redirect(bad).is_err());}
        assert!(outbound(1, 6, Some("\"one\"\r\nAuthorization: bad")).is_err());
        assert!(outbound(1, 6, None).is_err());
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn real_http_and_durable_signed_stage_resume_end_to_end() {
        use ed25519_dalek::{Signer, SigningKey};
        use lxseek_rust_plugin_package::*;
        use std::fs;
        use std::os::unix::fs::DirBuilderExt;
        let key = SigningKey::from_bytes(&[7; 32]);
        let market_key = SigningKey::from_bytes(&[19; 32]);
        let source = SourceId::new("fixture-http").unwrap();
        let trust = TrustStore::new([(
            source.clone(),
            TrustedSource::new(
                "fixture_signer",
                key.verifying_key().to_bytes(),
                ["blueplanet.rank".to_owned()],
            )
            .unwrap(),
        )])
        .unwrap();
        let payload = vec![11u8; 140111];
        let manifest=format!(concat!("{{\"schema_version\":1,\"id\":\"blueplanet.rank\",\"version\":\"1.0.0\",\"kind\":\"core_wasm\",\"abi\":\"core1_v1\",",
            "\"host_api\":{{\"major\":1,\"min_minor\":0,\"max_minor\":2}},\"payload_bytes\":{},\"payload_sha256\":\"{}\",\"signer_id\":\"fixture_signer\",",
            "\"entrypoints\":[\"rank_hint\"],\"required_capabilities\":[\"rank_hint\"],\"optional_capabilities\":[],",
            "\"ceilings\":{{\"input_bytes\":64000,\"output_bytes\":32000,\"memory_pages\":128,\"fuel\":5000000,\"wall_ms\":1200}},\"license\":\"MIT\",\"source_sha256\":\"{}\"}}"),payload.len(),Digest::of(&payload).hex(),Digest::of(b"public fixture").hex());
        let sig = key
            .sign(&manifest_signing_message(manifest.as_bytes()).unwrap())
            .to_bytes();
        let pack = assemble_verified(&trust, &source, manifest.as_bytes(), &payload, sig).unwrap();
        let proof = trust.verify(&source, &pack).unwrap();
        let market = MarketTrust::new(
            source.clone(),
            "v2.0.4",
            market_key.verifying_key().to_bytes(),
        )
        .unwrap();
        let raw=format!(concat!("{{\"schema\":1,\"source\":\"fixture-http\",\"release\":\"v2.0.4\",\"revision\":1,\"issued_at\":100,\"expires_at\":1000,\"offers\":[",
        "{{\"id\":\"blueplanet.rank\",\"version\":\"1.0.0\",\"kind\":\"core_wasm\",\"abi\":\"core1_v1\",\"targets\":[\"linux_amd64\"],\"asset\":\"rank-v1.0.0.lxwp\",",
        "\"pack_bytes\":{},\"pack_sha256\":\"{}\",\"manifest_sha256\":\"{}\",\"signer_key_sha256\":\"{}\"}}]}}"),pack.len(),proof.pack_digest().hex(),proof.manifest_digest().hex(),proof.signer_key_digest().hex());
        let mut message = MARKET_SIGNATURE_DOMAIN.to_vec();
        message.extend_from_slice(raw.as_bytes());
        let signature = market_key.sign(&message).to_bytes();
        let zero = MarketCheckpoint {
            revision: 0,
            index_digest: Digest::parse(&"0".repeat(64)).unwrap(),
        };
        let index = verify_market_index(&market, raw.as_bytes(), &signature, Some(200), Some(zero))
            .unwrap();
        let root = std::env::temp_dir().join(format!("cmfa-http-stage-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        let checkpoint_root = root.join("checkpoint");
        let stage_root = root.join("stage");
        for p in [&checkpoint_root, &stage_root] {
            fs::DirBuilder::new().mode(0o700).create(p).unwrap();
        }
        let cp = MarketCheckpointStore::bootstrap_new(&checkpoint_root, &market).unwrap();
        let committed = cp.commit(&market, Some(200), zero, &index).unwrap();
        let offer = index
            .review_offer(
                &market,
                Some(200),
                Some(committed),
                "blueplanet.rank",
                MarketTarget::LinuxAmd64,
            )
            .unwrap();
        use super::coordinator::*;
        use std::cell::Cell;
        struct FixtureAuthority<'a> {
            scope: ConsentScope,
            market: &'a MarketTrust,
            trust: &'a TrustStore,
            cp: &'a MarketCheckpointStore,
            now: Cell<u64>,
            active: Cell<bool>,
            calls: Cell<u32>,
            revoke_after: Cell<Option<u32>>,
        }
        impl NativeAuthority for FixtureAuthority<'_> {
            fn authorized<T>(
                &self,
                scope: &ConsentScope,
                op: impl FnOnce(
                    &MarketTrust,
                    &TrustStore,
                    u64,
                    &MarketCheckpointStore,
                ) -> Result<T, TransferError>,
            ) -> Result<T, TransferError> {
                if scope != &self.scope || !self.active.get() {
                    return Err(TransferError::Consent);
                }
                let count = self.calls.get() + 1;
                self.calls.set(count);
                if self.revoke_after.get() == Some(count) {
                    self.active.set(false);
                }
                op(self.market, self.trust, self.now.get(), self.cp)
            }
            fn authorized_cancel<T>(
                &self,
                scope: &ConsentScope,
                op: impl FnOnce() -> Result<T, TransferError>,
            ) -> Result<T, TransferError> {
                if scope != &self.scope {
                    return Err(TransferError::Consent);
                }
                op()
            }
        }
        let total = pack.len();
        let scope = ConsentScope::new(&stage_root, &offer);
        let authority = FixtureAuthority {
            scope: scope.clone(),
            market: &market,
            trust: &trust,
            cp: &cp,
            now: Cell::new(200),
            active: Cell::new(false),
            calls: Cell::new(0),
            revoke_after: Cell::new(None),
        };
        assert!(matches!(
            TransferSession::start(scope.clone(), &offer, false, &authority, |_, _| panic!(
                "unauthorized request"
            )),
            Err(TransferError::Consent)
        ));
        authority.active.set(true);
        authority.now.set(1000);
        assert!(matches!(
            TransferSession::start(scope.clone(), &offer, false, &authority, |_, _| panic!(
                "expired request"
            )),
            Err(TransferError::Market(MarketError::Time))
        ));
        authority.now.set(200);
        let make_initial = || {
            let mut initial=format!("HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nETag: \"one\"\r\nConnection: close\r\n\r\n").into_bytes();
            initial.extend_from_slice(&pack);
            fixture(initial)
        };
        let (url, h) = make_initial();
        let mut session =
            TransferSession::start(scope.clone(), &offer, false, &authority, |offset, etag| {
                admit_response(
                    request(&agent(false), &url, offset, total, etag)?,
                    offset,
                    total,
                    etag,
                )
            })
            .unwrap();
        let mut b = [0u8; 65536];
        let mut off = 0;
        while off < 65536 {
            let n = session.step(&mut b[..65536 - off], &authority).unwrap();
            assert!(n > 0);
            off += n;
        }
        assert_eq!(session.pause(&authority).unwrap().committed, off);
        h.join().unwrap();
        drop(authority);
        drop(cp);
        let cp = MarketCheckpointStore::open(&checkpoint_root).unwrap();
        let authority = FixtureAuthority {
            scope: scope.clone(),
            market: &market,
            trust: &trust,
            cp: &cp,
            now: Cell::new(201),
            active: Cell::new(true),
            calls: Cell::new(0),
            revoke_after: Cell::new(None),
        };
        let mut resume=format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nETag: \"one\"\r\nConnection: close\r\n\r\n",total-off,off,total-1,total).into_bytes();
        resume.extend_from_slice(&pack[off..]);
        let (url, h) = fixture(resume.clone());
        let mut session =
            TransferSession::start(scope.clone(), &offer, true, &authority, |offset, etag| {
                assert_eq!(offset, off);
                assert_eq!(etag, Some("\"one\""));
                admit_response(
                    request(&agent(false), &url, offset, total, etag)?,
                    offset,
                    total,
                    etag,
                )
            })
            .unwrap();
        // Revocation between actual network read and stage admission commits no bytes.
        authority.revoke_after.set(Some(authority.calls.get() + 1));
        assert!(matches!(
            session.step(&mut b, &authority),
            Err(TransferError::Consent)
        ));
        assert_eq!(session.progress().received, off);
        drop(session);
        h.join().unwrap();
        authority.active.set(true);
        authority.revoke_after.set(None);
        let (url, h) = fixture(resume);
        let mut session =
            TransferSession::start(scope.clone(), &offer, true, &authority, |offset, etag| {
                admit_response(
                    request(&agent(false), &url, offset, total, etag)?,
                    offset,
                    total,
                    etag,
                )
            })
            .unwrap();
        while session.step(&mut b, &authority).unwrap() != 0 {}
        assert!(h.join().unwrap().contains("range: bytes=65536-\r\n"));
        let (_, got) = session
            .finish(&authority)
            .unwrap()
            .into_offer_bytes(&trust)
            .unwrap();
        assert_eq!(got, pack);
        let cancel_root = root.join("cancel-stage");
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&cancel_root)
            .unwrap();
        let cancel_scope = ConsentScope::new(&cancel_root, &offer);
        let authority = FixtureAuthority {
            scope: cancel_scope.clone(),
            market: &market,
            trust: &trust,
            cp: &cp,
            now: Cell::new(201),
            active: Cell::new(true),
            calls: Cell::new(0),
            revoke_after: Cell::new(None),
        };
        let (url, h) = make_initial();
        let mut session = TransferSession::start(
            cancel_scope.clone(),
            &offer,
            false,
            &authority,
            |offset, etag| {
                admit_response(
                    request(&agent(false), &url, offset, total, etag)?,
                    offset,
                    total,
                    etag,
                )
            },
        )
        .unwrap();
        session.step(&mut b, &authority).unwrap();
        authority.active.set(false);
        let cancelled = session.cancel(&authority).unwrap();
        assert!(cancelled.cancelled);
        assert_eq!(cancelled.committed, 0);
        h.join().unwrap();
        authority.active.set(true);
        assert!(matches!(
            TransferSession::start(cancel_scope, &offer, true, &authority, |_, _| panic!(
                "cancelled request"
            )),
            Err(TransferError::Stage(_))
        ));
    }
}
