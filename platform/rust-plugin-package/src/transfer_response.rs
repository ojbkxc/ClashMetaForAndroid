//! Strict HTTP response admission contract for a future native download adapter.
//! No socket, URL, proxy, filesystem or automatic request authority in this crate.
use crate::MAX_PACK;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResponseBinding {
    pub etag: String,
    pub bytes_remaining: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResponseError {
    Offset,
    Status,
    Header,
    Length,
    Range,
    Identity,
}

fn first<'a>(headers: &[(&'a str, &'a str)], key: &str) -> Result<Option<&'a str>, ResponseError> {
    let mut matches = headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case(key));
    let val = matches.next().map(|(_, value)| *value);
    if matches.next().is_some() {
        return Err(ResponseError::Header);
    }
    Ok(val)
}
fn number(s: &str) -> Option<usize> {
    if s.is_empty()
        || s.len() > 10
        || (s.len() > 1 && s.starts_with('0'))
        || !s.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    s.parse().ok()
}
pub(crate) fn strong_etag(s: &str) -> bool {
    let b = s.as_bytes();
    (3..=256).contains(&b.len())
        && b.first() == Some(&b'"')
        && b.last() == Some(&b'"')
        && b[1..b.len() - 1]
            .iter()
            .all(|v| *v == 0x21 || (0x23..=0x7e).contains(v))
}
/// The native adapter must supply all occurrences from raw HTTP headers before
/// exposing body bytes. Exact strong ETag is required for this resumable path;
/// no fallback to unsafe full/partial concatenation or decompressed data.
pub fn validate_transfer_response(
    status: u16,
    offset: usize,
    total: usize,
    pinned_etag: Option<&str>,
    headers: &[(&str, &str)],
) -> Result<ResponseBinding, ResponseError> {
    if total == 0 || total > MAX_PACK || offset >= total {
        return Err(ResponseError::Offset);
    }
    if headers.len() > 128 || headers.iter().any(|(k, v)| k.len() > 128 || v.len() > 8192) {
        return Err(ResponseError::Header);
    }
    if first(headers, "Transfer-Encoding")?.is_some()
        || first(headers, "Content-Encoding")?.is_some_and(|v| v != "identity")
    {
        return Err(ResponseError::Header);
    }
    let etag = first(headers, "ETag")?
        .filter(|v| strong_etag(v))
        .ok_or(ResponseError::Identity)?;
    let remaining = total - offset;
    if first(headers, "Content-Length")?.and_then(number) != Some(remaining) {
        return Err(ResponseError::Length);
    }
    let range = first(headers, "Content-Range")?;
    if offset == 0 {
        if status != 200 {
            return Err(ResponseError::Status);
        }
        if range.is_some() {
            return Err(ResponseError::Range);
        }
        if pinned_etag.is_some_and(|previous| previous != etag) {
            return Err(ResponseError::Identity);
        }
    } else {
        if status != 206 {
            return Err(ResponseError::Status);
        }
        if pinned_etag != Some(etag) {
            return Err(ResponseError::Identity);
        }
        if range != Some(format!("bytes {}-{}/{}", offset, total - 1, total).as_str()) {
            return Err(ResponseError::Range);
        }
    }
    Ok(ResponseBinding {
        etag: etag.to_owned(),
        bytes_remaining: remaining,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn initial_and_resume_exact() {
        let init = [("Content-Length", "512"), ("ETag", "\"one\"")];
        assert_eq!(
            validate_transfer_response(200, 0, 512, None, &init)
                .unwrap()
                .bytes_remaining,
            512
        );
        let resume = [
            ("Content-Length", "256"),
            ("ETag", "\"one\""),
            ("Content-Range", "bytes 256-511/512"),
        ];
        assert_eq!(
            validate_transfer_response(206, 256, 512, Some("\"one\""), &resume)
                .unwrap()
                .bytes_remaining,
            256
        );
        assert!(validate_transfer_response(200, 256, 512, Some("\"one\""), &resume).is_err());
        assert!(validate_transfer_response(206, 256, 512, None, &resume).is_err());
    }
    #[test]
    fn malformed_headers_and_identity_are_rejected() {
        let base = [
            ("Content-Length", "256"),
            ("ETag", "\"one\""),
            ("Content-Range", "bytes 256-511/512"),
        ];
        for change in [
            ("ETag", "W/\"one\""),
            ("ETag", "\"two\""),
            ("Content-Range", "bytes 255-511/512"),
            ("Content-Range", "bytes 256-511/513"),
            ("Content-Length", "0256"),
            ("Content-Length", "257"),
        ] {
            let items = base.map(|x| if x.0 == change.0 { change } else { x });
            assert!(validate_transfer_response(206, 256, 512, Some("\"one\""), &items).is_err());
        }
        for extra in [
            ("etag", "\"one\""),
            ("Content-Encoding", "gzip"),
            ("Transfer-Encoding", "chunked"),
            ("Content-Length", "256"),
        ] {
            let mut items = base.to_vec();
            items.push(extra);
            assert!(validate_transfer_response(206, 256, 512, Some("\"one\""), &items).is_err());
        }
    }
    #[test]
    fn completed_range_or_unbounded_is_not_network_request() {
        let headers = [("Content-Length", "0"), ("ETag", "\"one\"")];
        assert_eq!(
            validate_transfer_response(416, 512, 512, Some("\"one\""), &headers),
            Err(ResponseError::Offset)
        );
        assert_eq!(
            validate_transfer_response(200, 0, MAX_PACK + 1, None, &headers),
            Err(ResponseError::Offset)
        );
    }
}
