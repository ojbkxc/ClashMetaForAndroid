//! One-origin top-level navigation contract for the standalone optional
//! system WebView only. Not a request firewall, VPN or proxy-routing proof.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use url::Url;

const MAX_URL_BYTES: usize = 4096;
fn safe_url(raw: &str) -> Option<Url> {
    if raw.is_empty()
        || raw.len() > MAX_URL_BYTES
        || raw.bytes().any(|b| b.is_ascii_control() || b.is_ascii_whitespace() || b == b'\\')
        || !raw.starts_with("https://")
    {
        return None;
    }
    // Do not accept userinfo even when empty; avoid parser expansion of
    // ambiguous authority (e.g. escaped delimiters).
    let authority = raw["https://".len()..].split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') || authority.contains('%') {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    if url.scheme() != "https" || url.host().is_none()
        || !url.username().is_empty() || url.password().is_some()
    {
        return None;
    }
    Some(url)
}

/// A canonical origin only. The input cannot choose credentials, query,
/// fragment or initial arbitrary path. Exact canonical ASCII representation
/// prevents confusing Unicode/mixed-case/nondecimal host aliases at review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewedOrigin(Url);
impl ReviewedOrigin {
    pub fn parse(raw: &str) -> Option<Self> {
        let url = safe_url(raw)?;
        if url.path() != "/" || url.query().is_some() || url.fragment().is_some()
            || !(raw == url.as_str() || raw == url.as_str().strip_suffix('/')?)
        {
            return None;
        }
        Some(Self(url))
    }
    pub fn url(&self) -> &str {
        self.0.as_str()
    }
    pub fn permits_navigation(&self, raw: &str) -> bool {
        safe_url(raw).is_some_and(|url| url.origin() == self.0.origin())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JavaScriptChoice {
    Disabled,
    EnabledByUser,
}

/// No default URL or programmatic remote input. Trusted local coordinator
/// should present canonical origin and script choice, then consume review.
pub struct OriginReview {
    origin: ReviewedOrigin,
    script: JavaScriptChoice,
}
impl OriginReview {
    pub fn new(raw: &str, script: JavaScriptChoice) -> Option<Self> {
        Some(Self { origin: ReviewedOrigin::parse(raw)?, script })
    }
    pub fn origin(&self) -> &ReviewedOrigin { &self.origin }
    pub fn script(&self) -> JavaScriptChoice { self.script }
    pub fn confirm_local(self, confirmation: &str) -> Option<OriginSession> {
        if confirmation != "OPEN" { return None; }
        Some(OriginSession {
            origin: self.origin,
            script: self.script,
            live: Arc::new(AtomicBool::new(true)),
        })
    }
}

/// One native window / one selected origin. No reusable permission for
/// another instance; close retires all navigation callbacks immediately.
pub struct OriginSession {
    origin: ReviewedOrigin,
    script: JavaScriptChoice,
    live: Arc<AtomicBool>,
}
impl OriginSession {
    pub fn initial_url(&self) -> &str { self.origin.url() }
    pub fn script(&self) -> JavaScriptChoice { self.script }
    pub fn navigation_gate(&self) -> NavigationGate {
        NavigationGate { origin: self.origin.clone(), live: self.live.clone() }
    }
    pub fn close(&self) { self.live.store(false, Ordering::Release); }
}
impl Drop for OriginSession {
    fn drop(&mut self) { self.close(); }
}

#[derive(Clone)]
pub struct NavigationGate {
    origin: ReviewedOrigin,
    live: Arc<AtomicBool>,
}
impl NavigationGate {
    pub fn allows(&self, raw: &str) -> bool {
        self.live.load(Ordering::Acquire) && self.origin.permits_navigation(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_single_origin_with_explicit_local_review() {
        let origin = ReviewedOrigin::parse("https://localhost:9443").unwrap();
        assert_eq!(origin.url(), "https://localhost:9443/");
        assert!(ReviewedOrigin::parse("https://localhost:9443/").is_some());
        for invalid in ["http://localhost:9443", "https://localhost:9443/path",
                        "https://localhost:9443/?", "https://localhost:9443/#",
                        "https://user@localhost:9443", "https://@localhost:9443",
                        "https://localhost:9443\\", "https://LOCALHOST:9443",
                        "https://localhost:443", "https://127.1:9443",
                        "https://%6cocalhost:9443", " https://localhost:9443"] {
            assert!(ReviewedOrigin::parse(invalid).is_none(), "{invalid}");
        }
        assert!(OriginReview::new("https://localhost:9443", JavaScriptChoice::Disabled)
            .unwrap().confirm_local("yes").is_none());
    }

    #[test]
    fn exact_https_origin_only_including_port_and_host() {
        let session = OriginReview::new("https://localhost:9443", JavaScriptChoice::Disabled)
            .unwrap().confirm_local("OPEN").unwrap();
        let gate = session.navigation_gate();
        assert!(gate.allows(session.initial_url()));
        assert!(gate.allows("https://localhost:9443/next?item=1#anchor"));
        for invalid in ["http://localhost:9443/", "https://localhost:9444/",
                        "https://127.0.0.1:9443/", "https://localhost:9443.evil.invalid/",
                        "https://localhost:9443@localhost:9444/", "https://@localhost:9443/",
                        "about:blank", "data:text/html,test", "file:///tmp/test", "javascript:void(0)",
                        "https://localhost:9443\\@localhost:9444/"] {
            assert!(!gate.allows(invalid), "{invalid}");
        }
    }

    #[test]
    fn script_choice_and_retired_gate_cannot_cross_session() {
        let session = OriginReview::new("https://localhost:9443", JavaScriptChoice::EnabledByUser)
            .unwrap().confirm_local("OPEN").unwrap();
        assert_eq!(session.script(), JavaScriptChoice::EnabledByUser);
        let gate = session.navigation_gate();
        let another = session.navigation_gate();
        session.close();
        assert!(!gate.allows("https://localhost:9443/"));
        assert!(!another.allows("https://localhost:9443/"));
        drop(session);
        let second = OriginReview::new("https://localhost:9444", JavaScriptChoice::Disabled)
            .unwrap().confirm_local("OPEN").unwrap();
        assert!(!gate.allows(second.initial_url()));
        let second_gate = second.navigation_gate();
        assert!(second_gate.allows(second.initial_url()));
        drop(second);
        assert!(!second_gate.allows("https://localhost:9444/"));
    }
}
