use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

const IO_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct MeowApiClient {
    addr: SocketAddr,
    secret: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

impl MeowApiClient {
    pub fn new(port: u16, secret: String) -> Self {
        Self {
            addr: SocketAddr::from(([127, 0, 0, 1], port)),
            secret,
        }
    }

    pub fn version(&self) -> Result<String, String> {
        let resp = self.request("GET", "/version", None)?;
        if resp.status != 200 {
            return Err(format!("controller /version returned HTTP {}", resp.status));
        }
        let val: serde_json::Value = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("invalid /version JSON: {e}"))?;
        Ok(val
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string())
    }

    pub fn proxies(&self) -> Result<serde_json::Value, String> {
        let resp = self.request("GET", "/proxies", None)?;
        if resp.status != 200 {
            return Err(format!("controller /proxies returned HTTP {}", resp.status));
        }
        serde_json::from_slice(&resp.body).map_err(|e| format!("invalid /proxies JSON: {e}"))
    }

    pub fn select_proxy(&self, group: &str, name: &str) -> Result<(), String> {
        let path = format!("/proxies/{}", encode_path_segment(group));
        let payload = serde_json::json!({ "name": name }).to_string();
        let resp = self.request("PUT", &path, Some(payload.as_bytes()))?;
        if resp.status == 204 || resp.status == 200 {
            Ok(())
        } else {
            Err(format!("select proxy failed with HTTP {}", resp.status))
        }
    }

    pub fn delay(&self, name: &str, test_url: &str, timeout_ms: u32) -> Result<u64, String> {
        let timeout_ms = timeout_ms.clamp(500, 15_000);
        let path = format!(
            "/proxies/{}/delay?url={}&timeout={}",
            encode_path_segment(name),
            encode_query_value(test_url),
            timeout_ms
        );
        // The controller's website-test budget is not the socket read budget.
        // A valid reply can arrive after the ordinary 5 s control timeout.
        // Allow up to 2 s for controller overhead, never more than 17 s total
        // for receiving the response, and retain ordinary control I/O limits.
        let response_budget = Duration::from_millis(u64::from(timeout_ms) + 2_000);
        let resp = self.request_inner("GET", &path, None, Some(response_budget))?;
        if resp.status != 200 {
            return Err(format!("delay probe returned HTTP {}", resp.status));
        }
        let val: serde_json::Value =
            serde_json::from_slice(&resp.body).map_err(|e| format!("invalid delay JSON: {e}"))?;
        val.get("delay")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "delay field missing".to_string())
    }

    pub fn set_mode(&self, mode: &str) -> Result<(), String> {
        let payload = serde_json::json!({ "mode": mode }).to_string();
        let resp = self.request("PATCH", "/configs", Some(payload.as_bytes()))?;
        if resp.status == 204 || resp.status == 200 {
            Ok(())
        } else {
            Err(format!("set mode failed with HTTP {}", resp.status))
        }
    }

    pub fn connections(&self) -> Result<serde_json::Value, String> {
        let resp = self.request("GET", "/connections", None)?;
        if resp.status != 200 {
            return Err(format!(
                "controller /connections returned HTTP {}",
                resp.status
            ));
        }
        serde_json::from_slice(&resp.body).map_err(|e| format!("invalid /connections JSON: {e}"))
    }

    pub fn close_all_connections(&self) -> Result<(), String> {
        let resp = self.request("DELETE", "/connections", None)?;
        if resp.status == 204 || resp.status == 200 {
            Ok(())
        } else {
            Err(format!(
                "close all connections failed with HTTP {}",
                resp.status
            ))
        }
    }

    pub fn close_connection(&self, id: &str) -> Result<(), String> {
        let trimmed = id.trim();
        if trimmed.is_empty() || trimmed.len() > 128 {
            return Err("invalid connection id".to_string());
        }
        let path = format!("/connections/{}", encode_path_segment(trimmed));
        let resp = self.request("DELETE", &path, None)?;
        if resp.status == 204 || resp.status == 200 {
            Ok(())
        } else {
            Err(format!("close connection failed with HTTP {}", resp.status))
        }
    }

    pub fn request(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&[u8]>,
    ) -> Result<ApiResponse, String> {
        self.request_inner(method, path_and_query, body, None)
    }

    fn request_inner(
        &self,
        method: &str,
        path_and_query: &str,
        body: Option<&[u8]>,
        response_budget: Option<Duration>,
    ) -> Result<ApiResponse, String> {
        if !path_and_query.starts_with('/') {
            return Err("invalid controller path".to_string());
        }
        let mut stream = TcpStream::connect_timeout(&self.addr, IO_TIMEOUT)
            .map_err(|e| format!("controller connect failed: {e}"))?;
        stream
            .set_read_timeout(Some(IO_TIMEOUT))
            .map_err(|e| format!("set read timeout: {e}"))?;
        stream
            .set_write_timeout(Some(IO_TIMEOUT))
            .map_err(|e| format!("set write timeout: {e}"))?;

        let body_bytes = body.unwrap_or(&[]);
        let mut req = format!(
            "{method} {path_and_query} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nConnection: close\r\n",
            self.addr.port(),
            self.secret
        );
        if body.is_some() {
            req.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body_bytes.len()
            ));
        }
        req.push_str("\r\n");

        stream
            .write_all(req.as_bytes())
            .map_err(|e| format!("controller write header failed: {e}"))?;
        if !body_bytes.is_empty() {
            stream
                .write_all(body_bytes)
                .map_err(|e| format!("controller write body failed: {e}"))?;
        }
        stream.flush().ok();

        let raw = if let Some(budget) = response_budget {
            read_bounded_response(&mut stream, budget)?
        } else {
            let mut raw = Vec::new();
            let mut limited = stream.take((MAX_RESPONSE_BYTES + 64 * 1024) as u64);
            limited
                .read_to_end(&mut raw)
                .map_err(|e| format!("controller read failed: {e}"))?;
            raw
        };
        parse_http_response(&raw)
    }
}

// An idle timeout alone resets every read and could let a slow response keep
// a website-test worker occupied indefinitely. Bound the full response read.
fn read_bounded_response(stream: &mut TcpStream, budget: Duration) -> Result<Vec<u8>, String> {
    let deadline = Instant::now() + budget;
    let mut raw = Vec::new();
    let mut chunk = [0u8; 8 * 1024];
    let cap = MAX_RESPONSE_BYTES + 64 * 1024;
    while raw.len() < cap {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| "controller response deadline exceeded".to_string())?;
        stream
            .set_read_timeout(Some(remaining))
            .map_err(|e| format!("set read timeout: {e}"))?;
        let size = chunk.len().min(cap - raw.len());
        match stream.read(&mut chunk[..size]) {
            Ok(n) => {
                if Instant::now() >= deadline {
                    return Err("controller response deadline exceeded".to_string());
                }
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&chunk[..n]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                return Err("controller response deadline exceeded".to_string());
            }
            Err(e) => return Err(format!("controller read failed: {e}")),
        }
    }
    Ok(raw)
}

pub fn parse_http_response(raw: &[u8]) -> Result<ApiResponse, String> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "malformed HTTP response: missing header terminator".to_string())?;
    let header_text =
        std::str::from_utf8(&raw[..split]).map_err(|_| "non-UTF8 HTTP headers".to_string())?;
    let mut lines = header_text.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| "empty HTTP response".to_string())?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("invalid HTTP status line: {status_line}"))?;

    let mut is_chunked = false;
    let mut content_length: Option<usize> = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            } else if key == "content-length" {
                content_length = val.parse::<usize>().ok();
            }
        }
    }

    let body_slice = &raw[split + 4..];
    let body = if is_chunked {
        decode_chunked(body_slice)?
    } else if let Some(len) = content_length {
        if len > MAX_RESPONSE_BYTES {
            return Err("controller response exceeds size limit".to_string());
        }
        if body_slice.len() < len {
            return Err("truncated HTTP response body".to_string());
        }
        body_slice[..len].to_vec()
    } else {
        if body_slice.len() > MAX_RESPONSE_BYTES {
            return Err("controller response exceeds size limit".to_string());
        }
        body_slice.to_vec()
    };

    Ok(ApiResponse { status, body })
}

fn decode_chunked(mut input: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let end = input
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or_else(|| "malformed chunk size line".to_string())?;
        let line = std::str::from_utf8(&input[..end])
            .map_err(|_| "invalid chunk size UTF-8".to_string())?;
        let size_hex = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| format!("invalid chunk size: {size_hex}"))?;
        input = &input[end + 2..];
        if size == 0 {
            break;
        }
        if out.len().saturating_add(size) > MAX_RESPONSE_BYTES {
            return Err("chunked response exceeds size limit".to_string());
        }
        if input.len() < size + 2 {
            return Err("truncated chunk payload".to_string());
        }
        out.extend_from_slice(&input[..size]);
        if &input[size..size + 2] != b"\r\n" {
            return Err("missing chunk CRLF terminator".to_string());
        }
        input = &input[size + 2..];
    }
    Ok(out)
}

pub fn encode_path_segment(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

pub fn encode_query_value(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn parses_content_length_and_bearer_auth() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let n = sock.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            assert!(req.contains("Authorization: Bearer test-secret-123"));
            let body = r#"{"version":"v0.34.1"}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).unwrap();
        });

        let client = MeowApiClient::new(port, "test-secret-123".to_string());
        assert_eq!(client.version().unwrap(), "v0.34.1");
        handle.join().unwrap();
    }

    #[test]
    fn parses_chunked_response() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nA\r\n{\"ok\":true\r\n1\r\n}\r\n0\r\n\r\n";
        let resp = parse_http_response(raw).unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, br#"{"ok":true}"#);
    }

    #[test]
    fn rejects_invalid_chunk_size() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nZZ\r\nhello\r\n0\r\n\r\n";
        assert!(parse_http_response(raw).is_err());
    }

    #[test]
    fn closes_connections_with_delete_and_bearer_auth() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            for expected_path in ["/connections", "/connections/conn-123"] {
                let (mut sock, _) = listener.accept().unwrap();
                let mut buf = [0u8; 1024];
                let n = sock.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                assert!(req.starts_with(&format!("DELETE {expected_path} HTTP/1.1")));
                assert!(req.contains("Authorization: Bearer del-secret"));
                sock.write_all(
                    b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
            }
        });
        let client = MeowApiClient::new(port, "del-secret".to_string());
        client.close_all_connections().unwrap();
        client.close_connection("conn-123").unwrap();
        assert!(client.close_connection("").is_err());
        handle.join().unwrap();
    }

    #[test]
    fn delay_accepts_real_reply_after_ordinary_control_timeout() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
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
            assert!(req.starts_with("GET /proxies/fixture%20node/delay?url=https%3A%2F%2Fexample.invalid%2F204&timeout=6000 HTTP/1.1"));
            assert!(req.contains("Authorization: Bearer delay-secret"));
            // Longer than the old fixed 5 s read timeout; comfortably within
            // the requested 6 s website-test + 2 s response budget.
            thread::sleep(Duration::from_millis(5_300));
            let body = r#"{"delay":5300}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(response.as_bytes()).unwrap();
        });
        let client = MeowApiClient::new(port, "delay-secret".to_string());
        let result = client.delay("fixture node", "https://example.invalid/204", 6_000);
        handle.join().unwrap();
        assert_eq!(result.unwrap(), 5300);
    }

    #[test]
    fn bounded_response_deadline_is_not_renewed_by_partial_reads() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut req = Vec::new();
            while !req.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                sock.read_exact(&mut byte).unwrap();
                req.push(byte[0]);
                assert!(req.len() <= 4096);
            }
            // Each individual pause is short enough for an idle timeout.
            // The complete, valid response arrives well past the total budget.
            let response = b"HTTP/1.1 200 OK\r\nContent-Length: 13\r\n\r\n{\"delay\":123}";
            for piece in response.chunks(8) {
                if sock.write_all(piece).is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(90));
            }
        });
        let client = MeowApiClient::new(port, "delay-secret".to_string());
        let result = client.request_inner(
            "GET",
            "/proxies/fixture/delay?url=https%3A%2F%2Fexample.invalid%2F204&timeout=500",
            None,
            Some(Duration::from_millis(250)),
        );
        assert_eq!(result.unwrap_err(), "controller response deadline exceeded");
        handle.join().unwrap();
    }
}
