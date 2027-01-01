//! Go parity: only exclude exact information-shaped nodes from explicit
//! automatic groups with a concrete remaining member; never rewrite primary.
use serde_json::{Map, Value};
use std::collections::BTreeSet;
fn space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{000c}')
}
fn fold(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{212a}' => 'k',
            '\u{017f}' => 's',
            _ => c.to_ascii_lowercase(),
        })
        .collect()
}
fn digits(s: &str) -> (&str, &str) {
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    s.split_at(n)
}
fn traffic(s: &str) -> bool {
    let (n, mut rest) = digits(s);
    if n.is_empty() {
        return false;
    }
    if rest.starts_with('.') || rest.starts_with(',') {
        let (d, tail) = digits(&rest[1..]);
        if d.is_empty() {
            return false;
        }
        rest = tail;
    }
    matches!(
        fold(rest.trim_start_matches(space)).as_str(),
        "b" | "kb"
            | "kib"
            | "mb"
            | "mib"
            | "gb"
            | "gib"
            | "tb"
            | "tib"
            | "pb"
            | "pib"
            | "eb"
            | "eib"
    )
}
fn reset(s: &str) -> bool {
    let (n, rest) = digits(s);
    !n.is_empty()
        && matches!(
            fold(rest.trim_start_matches(space)).as_str(),
            "天" | "日" | "day" | "days"
        )
}
fn expiry(s: &str) -> bool {
    let mut p = s.split(['-', '/']);
    let ok =
        |s: &str, lo, hi| (lo..=hi).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_digit());
    match (p.next(), p.next(), p.next(), p.next()) {
        (Some(y), Some(m), Some(d), None) => ok(y, 4, 4) && ok(m, 1, 2) && ok(d, 1, 2),
        _ => false,
    }
}
fn is_hint(name: &str) -> bool {
    let Some((label, value)) = name.trim().split_once([':', '：']) else {
        return false;
    };
    let value = value.trim_start_matches(space);
    match fold(label.trim_end_matches(space)).as_str() {
        "剩余流量" | "剩餘流量" | "剩用流量" | "餘用流量" | "余用流量" | "remaining traffic"
        | "remaining data" => traffic(value),
        "距离下次重置剩余"
        | "距离下次重置剩餘"
        | "距離下次重置剩余"
        | "距離下次重置剩餘"
        | "下次重置"
        | "days until reset" => reset(value),
        "套餐到期" | "订阅到期" | "訂閱到期" | "subscription expires" | "expires on" => {
            expiry(value)
        }
        _ => false,
    }
}
#[derive(Default)]
pub(super) struct HintMembers<'a> {
    hints: BTreeSet<&'a str>,
    ordinary: BTreeSet<&'a str>,
}
impl<'a> HintMembers<'a> {
    pub(super) fn new(rows: &'a [Value]) -> Self {
        let mut out = Self::default();
        let mut seen = BTreeSet::new();
        for row in rows {
            let Some(name) = row
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if !seen.insert(name) {
                return Self::default();
            }
            let Some(kind) = row
                .get("type")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if is_hint(name) {
                out.hints.insert(name);
            } else if !matches!(
                kind.to_ascii_lowercase().as_str(),
                "direct" | "reject" | "reject-drop" | "pass" | "compatibility"
            ) {
                out.ordinary.insert(name);
            }
        }
        out
    }
    pub(super) fn filter(&self, group: &Map<String, Value>) -> Option<Vec<Value>> {
        if self.hints.is_empty()
            || !matches!(
                group.get("type").and_then(Value::as_str),
                Some("url-test" | "fallback")
            )
        {
            return None;
        }
        if group
            .get("use")
            .is_some_and(|v| !v.as_array().is_some_and(Vec::is_empty))
        {
            return None;
        }
        if [
            "include-all",
            "include-all-proxies",
            "include-all-providers",
        ]
        .iter()
        .any(|k| group.get(*k).is_some_and(|v| v.as_bool() != Some(false)))
        {
            return None;
        }
        if ["filter", "exclude-filter", "exclude-type"]
            .iter()
            .any(|k| {
                group
                    .get(*k)
                    .is_some_and(|v| !v.as_str().is_some_and(|s| s.trim().is_empty()))
            })
        {
            return None;
        }
        let members = group.get("proxies")?.as_array()?;
        if !members.iter().all(Value::is_string)
            || !members
                .iter()
                .any(|v| v.as_str().is_some_and(|n| self.ordinary.contains(n)))
            || !members
                .iter()
                .any(|v| v.as_str().is_some_and(|n| self.hints.contains(n)))
        {
            return None;
        }
        Some(
            members
                .iter()
                .filter(|v| !v.as_str().is_some_and(|n| self.hints.contains(n)))
                .cloned()
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn exact_labels() {
        for n in [
            " 剩余流量： 1.25 GB ",
            "剩餘流量：4.77 GiB",
            "Remaining DATA:2 KiB",
            "下次重置：4天",
            "距離下次重置剩餘：4 日",
            "EXPIRES ON: 2030/1-2",
        ] {
            assert!(is_hint(n), "{n}");
        }
        for n in [
            "剩余流量优化-日本",
            "套餐到期优化",
            "US remaining traffic fast",
            "日本-100 GB",
            "剩余流量：3 GB 日本",
            "套餐到期：未知",
            "剩余流量：１２ GB",
            "剩余流量：1. GB",
        ] {
            assert!(!is_hint(n), "{n}");
        }
    }
    #[test]
    fn only_explicit_automatic_groups() {
        let q = "剩余流量：1 GB";
        let rows = vec![
            json!({"name":q,"type":"anytls"}),
            json!({"name":"JP","type":"hysteria2"}),
        ];
        let h = HintMembers::new(&rows);
        let base = json!({"type":"fallback","proxies":[q,"JP"]});
        assert_eq!(h.filter(base.as_object().unwrap()), Some(vec![json!("JP")]));
        for (k, v) in [
            ("type", json!("select")),
            ("proxies", json!([q, "DIRECT"])),
            ("proxies", json!([q, 7, "JP"])),
            ("use", json!(["provider"])),
            ("include-all", json!(true)),
            ("include-all-providers", json!(false)),
            ("filter", json!("剩余")),
            ("exclude-type", json!(["socks5"])),
        ] {
            let mut m = base.as_object().unwrap().clone();
            m.insert(k.into(), v);
            if k == "include-all-providers" {
                assert!(h.filter(&m).is_some());
            } else {
                assert!(h.filter(&m).is_none());
            }
        }
        let mut duplicate = rows.clone();
        duplicate.push(rows[1].clone());
        assert!(HintMembers::new(&duplicate)
            .filter(base.as_object().unwrap())
            .is_none());
    }
}
