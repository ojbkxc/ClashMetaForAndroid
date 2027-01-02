//! Desktop per-profile software (process name) and website (domain/suffix) routes.
//! Stored privately inside ProfileMeta; injected strictly before terminal MATCH/FINAL
//! into the ephemeral runtime config copy without modifying the original subscription.
use rust_profile_import::{is_valid_custom_host, is_valid_target_name};
use serde_json::Value;

pub const MAX_LOCAL_ROUTES: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalRouteRule {
    pub kind: String,
    pub pattern: String,
    pub target: String,
}

impl LocalRouteRule {
    pub fn to_json(&self) -> Value {
        crate::server::json_obj(&mut [
            ("kind", Value::String(self.kind.clone())),
            ("pattern", Value::String(self.pattern.clone())),
            ("target", Value::String(self.target.clone())),
        ])
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        Some(Self {
            kind: obj.get("kind")?.as_str()?.to_owned(),
            pattern: obj.get("pattern")?.as_str()?.to_owned(),
            target: obj.get("target")?.as_str()?.to_owned(),
        })
    }
    pub fn normalize(kind: &str, pattern: &str, target: &str) -> Result<Self, &'static str> {
        let kind = kind.trim().to_ascii_lowercase();
        let target = target.trim();
        if target != "DIRECT" && target != "REJECT" && !is_valid_target_name(target) {
            return Err("目标代理组或节点名称无效");
        }
        let pattern = match kind.as_str() {
            "app" => {
                let name = pattern.trim();
                if name.is_empty()
                    || name.len() > 128
                    || name
                        .chars()
                        .any(|c| c.is_control() || matches!(c, ',' | '/' | '\\' | '(' | ')'))
                {
                    return Err("软件进程名无效（如 chrome.exe、firefox），请勿包含路径或逗号");
                }
                name.to_string()
            }
            "app_path" => {
                if pattern.chars().any(char::is_control) {
                    return Err("软件程序路径无效（如 /usr/bin/curl 或 C:\\App\\app.exe）");
                }
                let path = pattern.trim();
                if path.is_empty()
                    || path.len() > 260
                    || !path.contains(['/', '\\'])
                    || path.chars().any(|c| matches!(c, ',' | '"' | '\''))
                {
                    return Err("软件程序路径无效（如 /usr/bin/curl 或 C:\\App\\app.exe）");
                }
                path.to_string()
            }
            "domain" | "domain_suffix" => {
                let mut host = pattern.trim().to_ascii_lowercase();
                if kind == "domain_suffix" {
                    host = host
                        .strip_prefix("*.")
                        .or_else(|| host.strip_prefix('.'))
                        .unwrap_or(&host)
                        .to_string();
                }
                if !is_valid_custom_host(&host) {
                    return Err("域名格式无效（如 example.com）");
                }
                host
            }
            _ => return Err("不支持的分流类型"),
        };
        Ok(Self {
            kind,
            pattern,
            target: target.to_string(),
        })
    }

    pub fn to_clash_rule(&self) -> Option<String> {
        let prefix = match self.kind.as_str() {
            "domain" => "DOMAIN",
            "domain_suffix" => "DOMAIN-SUFFIX",
            "app" => "PROCESS-NAME",
            "app_path" => "PROCESS-PATH",
            _ => return None,
        };
        Some(format!("{prefix},{},{}", self.pattern, self.target))
    }

    pub fn same_key(&self, kind: &str, pattern: &str) -> bool {
        self.kind.eq_ignore_ascii_case(kind.trim()) && self.pattern.eq_ignore_ascii_case(pattern.trim())
    }
}

/// Emit website rules (`DOMAIN` / `DOMAIN-SUFFIX`) before software rules
/// (`PROCESS-NAME` / `PROCESS-PATH`), preserving relative insertion order within each class.
pub fn render_clash_rules(routes: &[LocalRouteRule]) -> Vec<String> {
    let mut out = Vec::with_capacity(routes.len());
    for r in routes {
        if !matches!(r.kind.as_str(), "app" | "app_path") {
            if let Some(line) = r.to_clash_rule() {
                out.push(line);
            }
        }
    }
    for r in routes {
        if matches!(r.kind.as_str(), "app" | "app_path") {
            if let Some(line) = r.to_clash_rule() {
                out.push(line);
            }
        }
    }
    out
}

fn is_terminal_rule(rule: &str) -> bool {
    let s = rule.trim_start();
    let starts_ci = |prefix: &str| {
        s.len() >= prefix.len()
            && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    };
    starts_ci("MATCH,") || starts_ci("FINAL,")
}

/// Inject Clash rule lines immediately before a terminal `MATCH`/`FINAL` entry inside
/// a JSON `rules` array value slice (preserving every authored rule ahead of them).
pub fn inject_into_json_rules(raw_rules_json: &str, extra_lines: &[String]) -> Option<String> {
    if extra_lines.is_empty() {
        return Some(raw_rules_json.to_string());
    }
    let mut rules: Vec<Value> = serde_json::from_slice(raw_rules_json.as_bytes()).ok()?;
    let insert_at = rules
        .last()
        .and_then(Value::as_str)
        .filter(|s| is_terminal_rule(s))
        .map(|_| rules.len().saturating_sub(1))
        .unwrap_or(rules.len());
    for (offset, line) in extra_lines.iter().enumerate() {
        rules.insert(insert_at + offset, Value::String(line.clone()));
    }
    serde_json::to_string(&rules).ok()
}

/// Inject Clash rule lines immediately before the terminal `MATCH`/`FINAL` line in a
/// top-level block YAML `rules:` section (fallback path for desktop-only YAML).
pub fn inject_into_yaml_rules(yaml: &str, extra_lines: &[String]) -> String {
    if extra_lines.is_empty() {
        return yaml.to_string();
    }
    let lines: Vec<&str> = yaml.split('\n').collect();
    let Some(rules_idx) = lines.iter().position(|line| {
        let t = line.trim_end();
        t == "rules:" || (t.starts_with("rules:") && !line.starts_with(' ') && !line.starts_with('\t'))
    }) else {
        let mut out = yaml.trim_end().to_string();
        out.push_str("\nrules:\n");
        for line in extra_lines {
            out.push_str("  - ");
            out.push_str(&serde_json::to_string(line).unwrap_or_else(|_| format!("\"{line}\"")));
            out.push('\n');
        }
        return out;
    };
    let mut section_end = lines.len();
    let mut match_idx = None;
    let mut item_indent = "  ";
    for (idx, line) in lines.iter().enumerate().skip(rules_idx + 1) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let is_top_level = !line.starts_with(' ') && !line.starts_with('\t');
        if is_top_level && !trimmed.starts_with('-') {
            section_end = idx;
            break;
        }
        if let Some(pos) = line.find('-') {
            item_indent = &line[..pos];
            let after_dash = line[pos + 1..].trim().trim_matches(|c| c == '\'' || c == '"');
            if is_terminal_rule(after_dash) {
                match_idx = Some(idx);
            }
        }
    }
    let insert_at = match_idx.unwrap_or(section_end);
    let mut result = Vec::with_capacity(lines.len() + extra_lines.len());
    for (idx, line) in lines.iter().enumerate() {
        if idx == insert_at {
            for extra in extra_lines {
                let encoded = serde_json::to_string(extra).unwrap_or_else(|_| format!("\"{extra}\""));
                result.push(format!("{item_indent}- {encoded}"));
            }
        }
        result.push((*line).to_string());
    }
    if insert_at == lines.len() {
        for extra in extra_lines {
            let encoded = serde_json::to_string(extra).unwrap_or_else(|_| format!("\"{extra}\""));
            result.push(format!("{item_indent}- {encoded}"));
        }
    }
    result.join("\n")
}

/// Extract static selectable targets (`DIRECT`, `REJECT`, groups, and leaves) from a
/// profile YAML so the desktop UI can populate the target dropdown even while stopped.
pub fn static_targets_from_yaml(raw_yaml: &str) -> Vec<String> {
    let mut out = vec!["DIRECT".to_string(), "REJECT".to_string()];
    let mut seen = std::collections::BTreeSet::from(["DIRECT".to_string(), "REJECT".to_string()]);
    if let Ok(prepared) = rust_profile_import::normalize(raw_yaml.as_bytes(), rust_profile_import::Origin::LocalFile) {
        if let Ok(targets) = prepared.checked_static_targets() {
            for name in targets.keys() {
                if seen.insert(name.clone()) {
                    out.push(name.clone());
                }
            }
        }
        if let Some(groups) = prepared.checked_tree().get("proxy-groups").and_then(Value::as_array) {
            for g in groups {
                if let Some(name) = g.get("name").and_then(Value::as_str) {
                    if is_valid_target_name(name) && seen.insert(name.to_string()) {
                        out.push(name.to_string());
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_orders_website_before_software_rules() {
        let app = LocalRouteRule::normalize("app", " chrome.exe ", "DIRECT").unwrap();
        let app_win =
            LocalRouteRule::normalize("app_path", r" C:\Program Files\App\app.exe ", "DIRECT")
                .unwrap();
        let app_unix = LocalRouteRule::normalize("app_path", "/usr/bin/curl", "REJECT").unwrap();
        let site = LocalRouteRule::normalize("domain", " Example.COM ", "REJECT").unwrap();
        let suffix =
            LocalRouteRule::normalize("domain_suffix", "*.Sub.Example.org", "NodeGroup").unwrap();
        assert_eq!(site.pattern, "example.com");
        assert_eq!(suffix.pattern, "sub.example.org");
        let lines = render_clash_rules(&[app, app_win, app_unix, site, suffix]);
        assert_eq!(
            lines,
            vec![
                "DOMAIN,example.com,REJECT",
                "DOMAIN-SUFFIX,sub.example.org,NodeGroup",
                "PROCESS-NAME,chrome.exe,DIRECT",
                r"PROCESS-PATH,C:\Program Files\App\app.exe,DIRECT",
                "PROCESS-PATH,/usr/bin/curl,REJECT",
            ]
        );
        assert!(LocalRouteRule::normalize("app", "C:\\bad.exe", "DIRECT").is_err());
        assert!(LocalRouteRule::normalize("app", "a,b", "DIRECT").is_err());
        assert!(LocalRouteRule::normalize("app_path", "bare.exe", "DIRECT").is_err());
        assert!(LocalRouteRule::normalize("app_path", "/usr/bin/a,b", "DIRECT").is_err());
        assert!(LocalRouteRule::normalize("app_path", "/usr/bin/\"bad\"", "DIRECT").is_err());
        assert!(LocalRouteRule::normalize("app_path", "/usr/bin/bad\n", "DIRECT").is_err());
        assert!(LocalRouteRule::normalize("domain", "not-a-domain", "DIRECT").is_err());
        assert!(LocalRouteRule::normalize("domain", "site.example", "bad,target").is_err());
    }

    #[test]
    fn json_routes_keep_unicode_and_reject_malformed_rules() {
        let extra = ["DOMAIN,example.org,节点".to_owned()];
        let rules = inject_into_json_rules(r#"["\u0046INAL,兜底"]"#, &extra).unwrap();
        assert_eq!(rules, r#"["DOMAIN,example.org,节点","FINAL,兜底"]"#);
        assert!(inject_into_json_rules(r#"["FINAL,兜底",]"#, &extra).is_none());
    }

    #[test]
    fn injects_before_terminal_match_in_json_and_yaml() {
        let extra = vec![
            "DOMAIN,example.com,DIRECT".to_string(),
            "PROCESS-NAME,curl,REJECT".to_string(),
        ];
        let json_out =
            inject_into_json_rules(r#"["DOMAIN-SUFFIX,authored.test,Proxy","MATCH,Proxy"]"#, &extra)
                .unwrap();
        let parsed: Vec<String> = serde_json::from_str(&json_out).unwrap();
        assert_eq!(
            parsed,
            vec![
                "DOMAIN-SUFFIX,authored.test,Proxy",
                "DOMAIN,example.com,DIRECT",
                "PROCESS-NAME,curl,REJECT",
                "MATCH,Proxy",
            ]
        );

        let yaml = "rules:\n  - DOMAIN-SUFFIX,authored.test,Proxy\n  - MATCH,Proxy\ndns:\n  enable: true\n";
        let yaml_out = inject_into_yaml_rules(yaml, &extra);
        let d_pos = yaml_out.find("DOMAIN-SUFFIX,authored.test,Proxy").unwrap();
        let e_pos = yaml_out.find("DOMAIN,example.com,DIRECT").unwrap();
        let p_pos = yaml_out.find("PROCESS-NAME,curl,REJECT").unwrap();
        let m_pos = yaml_out.find("MATCH,Proxy").unwrap();
        assert!(d_pos < e_pos && e_pos < p_pos && p_pos < m_pos);
        assert!(yaml_out.contains("dns:\n  enable: true"));
    }
}
