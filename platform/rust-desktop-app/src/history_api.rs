//! Scoped, explicitly requested desktop history snapshots. No background collection.
use super::{parse_strict_json_obj, req_bool, req_str, AppState};
use crate::core::profile_ledger::{self as ledger, Attribution, Dimension, Period, Projection};
use serde_json::{Map, Value};

pub(super) type WireError = (&'static str, &'static str);
const BAD: WireError = ("400 Bad Request", "历史统计请求无效");
const UNAVAILABLE: WireError = ("409 Conflict", "当前订阅的独立历史统计暂不可用");
const STALE: WireError = ("409 Conflict", "历史统计范围已变化，请重新读取");
const FAILED: WireError = ("502 Bad Gateway", "历史统计操作未能验证，请重新读取");
const MAX_BODY: usize = 1024;

#[derive(Clone, Copy)]
enum WirePeriod { Today, ThisMonth, LastMonth }
impl WirePeriod {
    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "today" => Some(Self::Today),
            "this_month" => Some(Self::ThisMonth),
            "last_month" => Some(Self::LastMonth),
            _ => None,
        }
    }
    fn native(self) -> Period {
        match self {Self::Today=>Period::Today,Self::ThisMonth=>Period::ThisMonth,Self::LastMonth=>Period::LastMonth}
    }
    fn wire(self) -> &'static str {
        match self {Self::Today=>"today",Self::ThisMonth=>"this_month",Self::LastMonth=>"last_month"}
    }
}

#[derive(Clone, Copy)]
enum WireDimension { Website, LeafOutbound }
impl WireDimension {
    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "website" => Some(Self::Website),
            "leaf_outbound" => Some(Self::LeafOutbound),
            _ => None,
        }
    }
    fn native(self) -> Dimension {
        match self {Self::Website=>Dimension::Website,Self::LeafOutbound=>Dimension::LeafOutbound}
    }
    fn wire(self) -> &'static str {
        match self {Self::Website=>"website",Self::LeafOutbound=>"leaf_outbound"}
    }
}

struct ReadBody { id: String, period: WirePeriod, dimension: WireDimension }
impl ReadBody {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let m = parse_strict_json_obj(bytes, &["id", "period", "dimension"])?;
        Some(Self {
            id: req_str(&m, "id")?.to_owned(),
            period: WirePeriod::parse(req_str(&m, "period")?)?,
            dimension: WireDimension::parse(req_str(&m, "dimension")?)?,
        })
    }
}

struct ClearBody { id: String, scope: String, confirmed: bool }
impl ClearBody {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let m = parse_strict_json_obj(bytes, &["id", "scope", "confirmed"])?;
        Some(Self {
            id: req_str(&m, "id")?.to_owned(),
            scope: req_str(&m, "scope")?.to_owned(),
            confirmed: req_bool(&m, "confirmed")?,
        })
    }
}

fn owner(state: &AppState, id: &str) -> Option<ledger::LedgerOwner> {
    if state.profiles.load_settings().active_profile_id.as_deref() != Some(id) { return None; }
    state.core.ledger_owner()
}

fn counts_map(c: crate::core::profile_ledger::Counts) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("upload".into(), Value::String(c.upload.to_string()));
    m.insert("download".into(), Value::String(c.download.to_string()));
    m.insert("requests".into(), Value::String(c.requests.to_string()));
    m
}

fn display(body: &ReadBody, projection: Projection, scope: &str) -> Value {
    let mut out = Map::new();
    out.insert("id".into(), Value::String(body.id.clone()));
    out.insert("scope".into(), Value::String(scope.to_owned()));
    match projection {
        Projection::Disabled => {
            out.insert("status".into(), Value::String("disabled".into()));
        }
        Projection::Available(report) => {
            let rows: Vec<Value> = report.rows.into_iter().map(|row| {
                let (kind, name) = match row.attribution {
                    Attribution::Named(name) => ("named", Value::String(name)),
                    Attribution::Unknown => ("unknown", Value::Null),
                    Attribution::OtherIpAddresses => ("other_ip_addresses", Value::Null),
                };
                let mut r = counts_map(row.counts);
                r.insert("kind".into(), Value::String(kind.into()));
                r.insert("name".into(), name);
                Value::Object(r)
            }).collect();
            out.insert("status".into(), Value::String("available".into()));
            out.insert("period".into(), Value::String(body.period.wire().into()));
            out.insert("dimension".into(), Value::String(body.dimension.wire().into()));
            out.insert("calendar".into(), Value::String("utc".into()));
            out.insert("from".into(), Value::String(report.from));
            out.insert("to".into(), Value::String(report.to));
            out.insert("rows".into(), Value::Array(rows));
            out.insert("more_rows".into(), Value::from(report.more_rows));
            out.insert("total".into(), Value::Object(counts_map(report.total)));
        }
    }
    Value::Object(out)
}

pub(super) fn read(state: &AppState, bytes: &[u8]) -> Result<Value, WireError> {
    if bytes.len()>MAX_BODY {return Err(BAD);}
    let body=ReadBody::parse(bytes).ok_or(BAD)?;
    let _guard=state.transition().map_err(|_|STALE)?;
    state.mutation_allowed().map_err(|_|STALE)?;
    let initial=owner(state,&body.id).ok_or(UNAVAILABLE)?;
    let current=|| owner(state,&body.id).filter(|v|v==&initial);
    let projection=ledger::read_scoped(&body.id,body.period.native(),body.dimension.native(),current)
        .map_err(|_|FAILED)?;
    if current().is_none() {return Err(STALE);}
    Ok(display(&body,projection,&initial.confirmation_scope()))
}

pub(super) fn clear(state: &AppState, bytes: &[u8]) -> Result<Value, WireError> {
    if bytes.len()>MAX_BODY {return Err(BAD);}
    let body=ClearBody::parse(bytes).ok_or(BAD)?;
    if !body.confirmed || !crate::hex_util::is_lower_hex(&body.scope, 64) {
        return Err(BAD);
    }
    let guard=state.transition().map_err(|_|STALE)?;
    state.mutation_allowed().map_err(|_|STALE)?;
    let initial=owner(state,&body.id).ok_or(UNAVAILABLE)?;
    if initial.confirmation_scope()!=body.scope {return Err(STALE);}
    let current=|| owner(state,&body.id).filter(|v|v==&initial);
    let authorization=ledger::authorize_clear(&body.id,true,current).map_err(|_|STALE)?;
    ledger::clear_scoped(authorization,&guard,current).map_err(|_|FAILED)?;
    let mut out = Map::new();
    out.insert("status".into(), Value::String("cleared".into()));
    out.insert("id".into(), Value::String(body.id));
    out.insert("scope".into(), Value::String(body.scope));
    Ok(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn wire_request_is_bounded_to_three_periods_and_two_dimensions() {
        for invalid in [
            r#"{"id":"a","period":"today","dimension":"application"}"#,
            r#"{"id":"a","period":"week","dimension":"website"}"#,
            r#"{"id":"a","period":"today","dimension":"website","from":"2027-01-01"}"#,
            r#"{"id":"a","period":"today","period":"this_month","dimension":"website"}"#,
        ] { assert!(ReadBody::parse(invalid.as_bytes()).is_none()); }
        for p in ["today","this_month","last_month"] {
            for d in ["website","leaf_outbound"] {
                let raw=serde_json::to_vec(&json!({"id":"a","period":p,"dimension":d})).unwrap();
                let b=ReadBody::parse(&raw).unwrap();
                assert_eq!(b.period.wire(),p);assert_eq!(b.dimension.wire(),d);
            }
        }
        assert!(ClearBody::parse(br#"{"id":"a","scope":"x"}"#).is_none());
    }
    #[test]
    fn disabled_receipt_has_no_fake_totals_or_rows() {
        let b=ReadBody::parse(br#"{"id":"a","period":"today","dimension":"website"}"#).unwrap();
        let v=display(&b,Projection::Disabled,"fixture");
        assert_eq!(v["status"],"disabled");assert!(v.get("total").is_none());assert!(v.get("rows").is_none());
    }
}
