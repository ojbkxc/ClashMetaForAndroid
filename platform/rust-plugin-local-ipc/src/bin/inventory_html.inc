// Read-only offline snapshot. No browser script, host calls, or delegated grants.
use serde_json::Value;
use std::fmt::Write;

fn escaped(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str, ()> {
    v.get(k).and_then(Value::as_str).ok_or(())
}

pub fn render(bytes: &[u8]) -> Result<Vec<u8>, ()> {
    // Called only after the native helper returns a verified read projection;
    // not a JSON file importer or a browser authentication mechanism.
    let v: Value = serde_json::from_slice(bytes).map_err(|_| ())?;
    if v["schema"] != 1 || v["capability"] != "read_only" {
        return Err(());
    }
    let rows = v["rows"].as_array().ok_or(())?;
    let mut html = String::from(concat!(
        "<!doctype html><html lang=\"zh-CN\"><meta charset=\"utf-8\">",
        "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">",
        "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\">",
        "<title>可选扩展 · 本地快照</title><style>",
        include_str!("../../../web-ui/styles.css"), "\n",
        include_str!("../../../web-ui/plugin-view.css"),
        "</style><body><main class=\"plugin-center\"><header class=\"plugin-heading\"><h1>可选扩展</h1>",
        "<p>已授权的本地只读快照 · 非实时状态，无管理权限。</p></header>"
    ));
    write!(
        html,
        "<p class=\"small\">清单版本：{}</p><section class=\"plugin-list\">",
        escaped(field(&v["inventory"], "revision")?)
    )
    .map_err(|_| ())?;
    if rows.is_empty() {
        html.push_str("<p class=\"plugin-empty\">未安装扩展</p>");
    }
    for row in rows {
        if row["management_only"] != true
            || !row["activation"].is_null()
            || !row["catalog"].is_null()
            || row["actions"].as_array().is_none_or(|a| !a.is_empty())
        {
            return Err(());
        }
        let p = &row["installed"]["package"];
        let state = match field(&row["installed"], "state")? {
            "installed" => "已安装 · 未验证运行状态",
            "disabled" => "已停用",
            "needs_recovery" if p.is_null() => {
                write!(html, "<article class=\"plugin-row\"><h2 class=\"plugin-row-name\">{}</h2><p>需要恢复检查</p></article>", escaped(field(row, "id")?)).map_err(|_| ())?;
                continue;
            }
            _ => return Err(()),
        };
        write!(
            html,
            "<article class=\"plugin-row\"><h2 class=\"plugin-row-name\">{}</h2><p class=\"plugin-row-status\">{}</p><p class=\"small\">版本 {} · {}</p><details><summary>验证摘要（SHA-256）</summary><p class=\"plugin-value\">{}</p></details></article>",
            escaped(field(row, "id")?), state, escaped(field(p, "version")?), escaped(field(p, "kind")?), escaped(field(p, "pack_sha")?)
        ).map_err(|_| ())?;
    }
    html.push_str("</section></main></body></html>");
    Ok(html.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escaped_snapshot_and_no_scope_or_management() {
        let raw = br#"{"schema":1,"capability":"read_only","owner":"privateowner","session":"privategrant","inventory":{"revision":"1"},"rows":[{"id":"<script>x</script>","management_only":true,"activation":null,"catalog":null,"actions":[],"installed":{"state":"installed","package":{"version":"1","kind":"data_pack","pack_sha":"abc"}}}]}"#;
        let h = String::from_utf8(render(raw).unwrap()).unwrap();
        assert!(h.contains("&lt;script&gt;x&lt;/script&gt;"));
        assert!(
            !h.contains("<script>") && !h.contains("privateowner") && !h.contains("privategrant")
        );
        let mut v = serde_json::from_slice::<Value>(raw).unwrap();
        v["rows"][0]["actions"] = serde_json::json!(["remove"]);
        assert!(render(&serde_json::to_vec(&v).unwrap()).is_err());
    }
}
