//! Read-only projection of Meow's effective top-level rule table.
//! No local policy, mutation, credential, or rule-match equivalence claim.
use crate::meow_api::MeowApiClient;
use serde_json::{json, Value};

const MAX_RULES: usize = 16384;
const MAX_FIELD_BYTES: usize = 4096;

fn text_field<'a>(row: &'a Value, field: &str, allow_empty: bool) -> Option<&'a str> {
    row.get(field)?.as_str().filter(|value| {
        (allow_empty || !value.is_empty())
            && value.len() <= MAX_FIELD_BYTES
            && !value.chars().any(char::is_control)
    })
}

fn project(value: &Value) -> Option<Value> {
    let rules = value.get("rules")?.as_array()?;
    if rules.len() > MAX_RULES {
        return None;
    }
    let mut result = Vec::with_capacity(rules.len());
    for (index, row) in rules.iter().enumerate() {
        if row.get("index")?.as_u64()? != index as u64 {
            return None;
        }
        let rule_type = text_field(row, "type", false)?;
        let payload = text_field(row, "payload", true)?;
        let proxy = text_field(row, "proxy", false)?;
        let disabled = row.get("extra")?.get("disabled")?.as_bool()?;
        result.push(json!({
            "index": index, "type": rule_type, "payload": payload,
            "proxy": proxy, "disabled": disabled,
        }));
    }
    Some(json!({"ok": true, "read_only": true, "total": result.len(), "rules": result}))
}

pub(crate) fn read(client: &MeowApiClient) -> Result<Value, &'static str> {
    let response = client.request("GET", "/rules", None)
        .map_err(|_| "无法读取当前规则")?;
    if response.status != 200 {
        return Err("内核规则读取不可用");
    }
    let value: Value = serde_json::from_slice(&response.body)
        .map_err(|_| "内核规则响应无效")?;
    project(&value).ok_or("内核规则格式或容量不受支持")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::{Read, Write}, net::TcpListener, thread};

    #[test]
    fn real_loopback_controller_get_projects_order_and_excludes_extra_fields() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let worker = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            let request = String::from_utf8(request).unwrap();
            assert!(request.starts_with("GET /rules HTTP/1.1\r\n"));
            assert!(request.contains("Authorization: Bearer fixture-secret\r\n"));
            let body = json!({"rules": [
                {"index":0,"type":"DomainSuffix","payload":"first.invalid","proxy":"DIRECT","extra":{"disabled":false,"unrelated":"exclude-me"}},
                {"index":1,"type":"Match","payload":"","proxy":"Selected","extra":{"disabled":true}}
            ],"credential":"exclude-me"}).to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        });
        let receipt = read(&MeowApiClient::new(port, "fixture-secret".to_string())).unwrap();
        worker.join().unwrap();
        assert_eq!(receipt["total"], 2);
        assert_eq!(receipt["rules"][0]["payload"], "first.invalid");
        assert_eq!(receipt["rules"][1]["disabled"], true);
        assert!(!receipt.to_string().contains("exclude-me"));
        assert!(!receipt.to_string().contains("fixture-secret"));
    }

    #[test]
    fn invalid_or_incomplete_table_is_never_empty_success() {
        let row = json!({"index":0,"type":"Match","payload":"","proxy":"DIRECT","extra":{"disabled":false}});
        assert!(project(&json!({"rules": []})).is_some());
        assert!(project(&json!({"rules": [row.clone(), row.clone()]})).is_none());
        assert!(project(&json!({"rules": [{"index":0,"type":"Match","payload":"","proxy":"DIRECT"}]})).is_none());
        let mut invalid = row;
        invalid["payload"] = json!("\n");
        assert!(project(&json!({"rules": [invalid]})).is_none());
        assert!(project(&json!({"rules": vec![Value::Null; MAX_RULES + 1]})).is_none());
    }
}
