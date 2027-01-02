//! Versioned portable copy of the Android-common region alias model. The
//! generator/oracle uses the actual RouteRegionPreset/Filter source, not a
//! second inferred country list. Desktop preview only; no physical IP claim.
#![allow(dead_code)]
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

struct Term {
    id: usize,
    raw: Vec<u16>,
    folded: Vec<u16>,
    broad_substring: bool,
    short_upper: Option<Vec<u16>>,
}
struct Model {
    ids: Vec<String>,
    fold: BTreeMap<u16,u16>,
    first: BTreeMap<u16,Vec<usize>>,
    terms: Vec<Term>,
}

fn latin(c:u16)->bool { (b'a' as u16..=b'z' as u16).contains(&c) || (b'A' as u16..=b'Z' as u16).contains(&c) }
fn upper(c:u16)->u16 { if (b'a' as u16..=b'z' as u16).contains(&c) {c-32} else {c} }

impl Model {
    fn parse() -> Option<Self> {
        let model = crate::embedded_assets::region_model_tsv();
        if !model.starts_with("# region-model-v1\t") {return None}
        let mut ids=Vec::new();
        let mut id_index=BTreeMap::new();
        let mut fold=BTreeMap::new();
        let mut raw_terms=Vec::new();
        for line in model.lines().skip(1) {
            let parts:Vec<_>=line.split('\t').collect();
            match parts.as_slice() {
                [kind @ ("C"|"P"),id,term] => {
                    if id.len()!=2 || !id.bytes().all(|b|b.is_ascii_uppercase()) ||
                        term.is_empty() || term.chars().any(char::is_control) {return None}
                    let index=*id_index.entry((*id).to_owned()).or_insert_with(|| {
                        let index=ids.len();ids.push((*id).to_owned());index
                    });
                    raw_terms.push((index,*kind=="P",term.encode_utf16().collect::<Vec<_>>()));
                }
                ["F",from,to] => {
                    let (from,to)=(from.parse::<u16>().ok()?,to.parse::<u16>().ok()?);
                    if from==to || fold.insert(from,to).is_some() {return None}
                }
                ["O",_,_,_] => {}
                _=>return None,
            }
        }
        if ids.len()!=249 || fold.len()!=1196 {return None}
        let mut terms=Vec::with_capacity(raw_terms.len());
        let mut first=BTreeMap::<u16,Vec<usize>>::new();
        for (id,preset,raw) in raw_terms {
            let folded=raw.iter().map(|c|*fold.get(c).unwrap_or(c)).collect::<Vec<_>>();
            let short=(2..=3).contains(&raw.len()) && raw.iter().all(|c|latin(*c));
            let exact_upper=short && raw.iter().all(|c|upper(*c)==*c);
            let broad_substring=preset && !exact_upper;
            let short_upper=short.then(||raw.iter().map(|c|upper(*c)).collect());
            first.entry(folded[0]).or_default().push(terms.len());
            terms.push(Term{id,raw,folded,broad_substring,short_upper});
        }
        Some(Self{ids,fold,first,terms})
    }

    fn classify(&self,name:&str)->(Vec<String>,Option<String>) {
        // Supplementary case-changing text has no proven JVM/Android
        // equivalence here. Only regional indicators are admitted in that
        // range; all other supplementary labels remain unclassified.
        if name.is_empty() || name.len()>512 || name.chars().any(char::is_control) {
            return (vec![],None)
        }
        let automatic_eligible = !name.chars().any(|c| c as u32>0xffff &&
            !(0x1f1e6..=0x1f1ff).contains(&(c as u32)));
        let raw:Vec<u16>=name.encode_utf16().collect();
        let folded:Vec<u16>=raw.iter().map(|c|*self.fold.get(c).unwrap_or(c)).collect();
        let mut candidates=BTreeSet::new();
        for unit in folded.iter().copied().collect::<BTreeSet<_>>() {
            if let Some(rows)=self.first.get(&unit) {candidates.extend(rows.iter().copied());}
        }
        let mut broad=BTreeSet::new();
        let mut automatic=BTreeSet::new();
        for index in candidates {
            let term=&self.terms[index];
            if matches_term(&raw,&folded,&term.raw,&term.folded,!term.broad_substring) {
                broad.insert(term.id);
            }
            let exact=if let Some(short)=&term.short_upper {
                matches_term(&raw,&raw,&term.raw,short,true)
            } else { matches_term(&raw,&folded,&term.raw,&term.folded,true) };
            if exact {automatic.insert(term.id);}
        }
        let unique=if automatic_eligible && broad.len()==1 {
            let index=*broad.iter().next().unwrap();
            automatic.contains(&index).then(||self.ids[index].clone())
        } else {None};
        (broad.into_iter().map(|i|self.ids[i].clone()).collect(),unique)
    }
}

// Same non-overlap indexOf progression and ASCII-letter boundaries as
// RouteRegionFilter.tokenMatches. The frozen UTF-16 simple case-fold map
// comes from JDK Character.uppercaseChar().lowercaseChar().
fn matches_term(original:&[u16],haystack:&[u16],term:&[u16],needle:&[u16],token:bool)->bool {
    if needle.is_empty() || needle.len()>haystack.len(){return false}
    let mut offset=0;
    while offset+needle.len()<=haystack.len() {
        let Some(relative)=haystack[offset..].windows(needle.len()).position(|w|w==needle) else {break};
        let at=offset+relative;
        if !token || ((!latin(term[0]) || at==0 || !latin(original[at-1])) &&
            (!latin(*term.last().unwrap()) || original.get(at+needle.len()).is_none_or(|c|!latin(*c)))) {
            return true;
        }
        offset=at+needle.len();
    }
    false
}

fn model()->Option<&'static Model> {
    static CACHE:OnceLock<Option<Model>>=OnceLock::new();
    CACHE.get_or_init(Model::parse).as_ref()
}

pub(crate) fn automatic_region(name:&str)->Option<String> {
    model()?.classify(name).1
}

pub(crate) fn ordered_region_ids()->Option<&'static [String]> {
    Some(model()?.ids.as_slice())
}

pub(crate) fn known_region(id:&str)->bool {
    model().is_some_and(|m|m.ids.iter().any(|x|x==id))
}

/// Live node-name projection for browsing only. No IP/location assertion or
/// static routing eligibility. The UI consumes the same canonical IDs and
/// broad versus automatic classification; groups/builtins are not leaves.
/// Failure/over-capacity does not hide the ordinary node catalogue.
pub(crate) fn project_live_catalogue(value: &serde_json::Value) -> Option<serde_json::Value> {
    use serde_json::{json, Map, Value};
    const MAX_ENTRIES:usize=8192;
    let model=model()?;
    let rows=value.get("proxies")?.as_object()?;
    if rows.len()>MAX_ENTRIES {return None}
    let mut nodes=Map::new();
    let mut available=BTreeSet::new();
    for (key,row) in rows {
        if row.get("name").and_then(Value::as_str)!=Some(key.as_str()) ||
            row.get("all").is_some() || row.get("now").is_some() ||
            !matches!(row.get("type").and_then(Value::as_str),
                Some("Shadowsocks"|"Socks5"|"Http"|"Vmess"|"Vless"|"Trojan"|
                    "Hysteria2"|"TrustTunnel"|"AnyTLS"|"Snell"|"WireGuard"|"Tailscale"|"Masque"|"Tuic")) {
            continue;
        }
        let (broad,automatic)=model.classify(key);
        if broad.is_empty(){continue}
        available.extend(broad.iter().cloned());
        nodes.insert(key.clone(),json!({"broad":broad,"automatic":automatic}));
    }
    let order=model.ids.iter().filter(|id|available.contains(*id)).collect::<Vec<_>>();
    Some(json!({"version":1,"order":order,"nodes":nodes}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_region_matches_versioned_oracle_fixtures() {
        let m=model().unwrap();
        let mut count=0;
        let tsv=crate::embedded_assets::region_model_tsv();
        for line in tsv.lines().filter(|l|l.starts_with("O\t")) {
            let parts:Vec<_>=line.split('\t').collect();
            let (broad,auto)=m.classify(parts[1]);
            assert_eq!(broad.join(","),parts[2],"broad {}",parts[1]);
            assert_eq!(auto.as_deref().unwrap_or(""),parts[3],"automatic {}",parts[1]);
            count+=1;
        }
        assert!(count>=30);
        assert_eq!(automatic_region("🇯🇵 1"),Some("JP".into()));
        assert!(automatic_region("🇯🇵 🚀1").is_none());
        assert_eq!(m.classify("🇯🇵 🚀1").0, ["JP"]);
        assert!(!known_region("XX"));
    }
    #[test]
    fn live_projection_excludes_groups_builtins_and_keeps_ambiguous_browsing() {
        let v=serde_json::json!({"proxies":{
            "日本1":{"name":"日本1","type":"AnyTLS"},
            "🇯🇵 🚀1":{"name":"🇯🇵 🚀1","type":"Vless"},
            "US 日本1":{"name":"US 日本1","type":"Http"},
            "香港 Group":{"name":"香港 Group","type":"Selector","all":["日本1"],"now":"日本1"},
            "美国 DIRECT":{"name":"美国 DIRECT","type":"Direct"},
            "香港 fake":{"name":"wrong","type":"AnyTLS"}
        }});
        let got=project_live_catalogue(&v).unwrap();
        assert_eq!(got["order"],serde_json::json!(["JP","US"]));
        assert_eq!(got["nodes"]["日本1"]["automatic"],"JP");
        assert_eq!(got["nodes"]["US 日本1"]["broad"],serde_json::json!(["JP","US"]));
        assert!(got["nodes"]["US 日本1"]["automatic"].is_null());
        assert!(got["nodes"]["🇯🇵 🚀1"]["automatic"].is_null());
        assert!(got["nodes"].get("香港 Group").is_none());
        assert!(got["nodes"].get("美国 DIRECT").is_none());
        assert!(got["nodes"].get("香港 fake").is_none());
    }

}
