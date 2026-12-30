//! Strict bounded HTTP/1.1 fixture grammar. No reusable generic HTTP client.
use crate::fixture::FixtureError;
use lxseek_rust_aigx_connector::{ApprovedRequest, MAX_RESPONSE_BYTES};

const MAX_HEADER: usize = 8192;
const MAX_RECORD: usize = MAX_HEADER + MAX_RESPONSE_BYTES;

pub(crate) fn request_bytes(request: &ApprovedRequest) -> Result<Vec<u8>, FixtureError> {
    // These are fixed by the connector and additionally checked by fixture
    // admission. This function cannot accept a caller-supplied header/URL.
    let header = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/json\r\nAccept: application/json\r\nAuthorization: Bearer synthetic-fixture-only-not-a-real-key\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        request.origin().host(), request.origin().port(), request.body().len()
    );
    let mut result = header.into_bytes();
    result.extend_from_slice(request.body());
    if result.len() > MAX_HEADER {
        return Err(FixtureError::Limit);
    }
    Ok(result)
}

/// Whole response must be exactly bounded body length + clean TLS EOF.
/// Reject redirects, ambiguous framing, pipelining, extra bytes or compression.
///
/// Deliberately a narrow fixture grammar (not every HTTP server response).
pub(crate) struct BoundedResponse {
    bytes: Vec<u8>,
    expected: Option<(usize, usize)>,
}
impl BoundedResponse {
    pub(crate) fn new() -> Self {
        Self {
            bytes: Vec::with_capacity(MAX_RECORD),
            expected: None,
        }
    }
    pub(crate) fn push(&mut self, chunk: &[u8]) -> Result<(), FixtureError> {
        let old_len = self.bytes.len();
        let next = old_len
            .checked_add(chunk.len())
            .ok_or(FixtureError::Limit)?;
        if next > MAX_RECORD {
            return Err(FixtureError::Limit);
        }
        self.bytes.extend_from_slice(chunk);
        if self.expected.is_none() {
            let search = old_len.saturating_sub(3);
            if let Some(relative) = self.bytes[search..]
                .windows(4)
                .position(|p| p == b"\r\n\r\n")
            {
                let index = search + relative;
                let header_end = index + 4;
                if header_end > MAX_HEADER {
                    return Err(FixtureError::Limit);
                }
                let len = parse_header(&self.bytes[..index])?;
                self.expected = Some((header_end, len));
            } else if next >= MAX_HEADER {
                return Err(FixtureError::Limit);
            }
        }
        if let Some((offset, len)) = self.expected {
            if next > offset + len {
                return Err(FixtureError::Response);
            }
        }
        Ok(())
    }
    pub(crate) fn finish(self) -> Result<Vec<u8>, FixtureError> {
        let (offset, len) = self.expected.ok_or(FixtureError::Response)?;
        if self.bytes.len() != offset + len {
            return Err(FixtureError::Response);
        }
        Ok(self.bytes[offset..].to_vec())
    }
}
fn parse_header(bytes: &[u8]) -> Result<usize, FixtureError> {
    if !bytes.is_ascii() {
        return Err(FixtureError::Response);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| FixtureError::Response)?;
    let mut lines = text.split("\r\n");
    let status = lines.next().ok_or(FixtureError::Response)?;
    let reason = status
        .strip_prefix("HTTP/1.1 200 ")
        .ok_or(FixtureError::Response)?;
    if reason.is_empty() || !reason.bytes().all(|c| (b' '..=b'~').contains(&c)) {
        return Err(FixtureError::Response);
    }
    let mut length = None;
    let mut media = false;
    let mut close = false;
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(FixtureError::Response)?;
        if name.is_empty()
            || name.len() > 64
            || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            || !value.bytes().all(|c| (b' '..=b'~').contains(&c))
        {
            return Err(FixtureError::Response);
        }
        let value = value.trim_matches(' ');
        if name.eq_ignore_ascii_case("content-length") {
            if length.is_some()
                || value.is_empty()
                || value.len() > 5
                || value.starts_with('0')
                || !value.bytes().all(|c| c.is_ascii_digit())
            {
                return Err(FixtureError::Response);
            }
            let n: usize = value.parse().map_err(|_| FixtureError::Response)?;
            if !(1..=MAX_RESPONSE_BYTES).contains(&n) {
                return Err(FixtureError::Limit);
            }
            length = Some(n);
        } else if name.eq_ignore_ascii_case("content-type") {
            if media
                || !(value.eq_ignore_ascii_case("application/json")
                    || value.eq_ignore_ascii_case("application/json; charset=utf-8"))
            {
                return Err(FixtureError::Response);
            }
            media = true;
        } else if name.eq_ignore_ascii_case("connection") {
            if close || !value.eq_ignore_ascii_case("close") {
                return Err(FixtureError::Response);
            }
            close = true;
        } else {
            // No response redirection, cookies, compression, transfer coding,
            // trailers, arbitrary metadata or header data passed to guest.
            return Err(FixtureError::Response);
        }
    }
    if !media || !close {
        return Err(FixtureError::Response);
    }
    length.ok_or(FixtureError::Response)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_exact_length_split_reads_and_clean_eof() {
        let input=b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{}";
        let mut r = BoundedResponse::new();
        for byte in input {
            r.push(&[*byte]).unwrap();
        }
        assert_eq!(r.finish().unwrap(), b"{}");
        let mut r = BoundedResponse::new();
        r.push(&input[..input.len() - 1]).unwrap();
        assert_eq!(r.finish().unwrap_err(), FixtureError::Response);
        let mut r = BoundedResponse::new();
        r.push(input).unwrap();
        assert_eq!(r.push(b"x").unwrap_err(), FixtureError::Response);
    }
    #[test]
    fn ambiguous_http_fields_and_limits_never_accepted() {
        let header="HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Type: application/json\r\nConnection: close";
        for h in [
            format!("{header}\r\ncontent-length: 2"),
            format!("{header}\r\nTransfer-Encoding: chunked"),
            format!("{header}\r\nContent-Encoding: gzip"),
            format!("{header}\r\nLocation: https://other.invalid"),
            format!("{header}\r\nSet-Cookie: nope"),
            header.replace("200 OK", "302 Found"),
            header.replace("Content-Length: 2", "Content-Length: 32769"),
            header.replace("Content-Length: 2", "Content-Length: 02"),
            header.replace("Content-Type: application/json", "Content-Type: text/plain"),
            header.replace("Connection: close", "Connection: keep-alive"),
        ] {
            let raw = format!("{h}\r\n\r\n{{}}");
            assert!(
                BoundedResponse::new().push(raw.as_bytes()).is_err(),
                "synthetic malformed response was accepted"
            );
        }
        assert_eq!(
            BoundedResponse::new()
                .push(&vec![b'x'; MAX_HEADER])
                .unwrap_err(),
            FixtureError::Limit
        );
    }
}
