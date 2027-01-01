//! Scoped, explicitly requested desktop history snapshots. No background collection.
use super::AppState;
use crate::core::profile_ledger::{self as ledger, Attribution, Dimension, Period, Projection};
use serde::Deserialize;
use serde_json::{json, Value};

pub(super) type WireError = (&'static str, &'static str);
const BAD: WireError = ("400 Bad Request", "历史统计请求无效");
const UNAVAILABLE: WireError = ("409 Conflict", "当前订阅的独立历史统计暂不可用");
const STALE: WireError = ("409 Conflict", "历史统计范围已变化，请重新读取");
const FAILED: WireError = ("502 Bad Gateway", "历史统计操作未能验证，请重新读取");
const MAX_BODY: usize = 1024;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum WirePeriod { Today, ThisMonth, LastMonth }
impl WirePeriod {
    fn native(&self) -> Period {
        match self {Self::Today=>Period::Today,Self::ThisMonth=>Period::ThisMonth,Self::LastMonth=>Period::LastMonth}
    }
    fn wire(&self) -> &'static str {
        match self {Self::Today=>"today",Self::ThisMonth=>"this_month",Self::LastMonth=>"last_month"}
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireDimension { Website, LeafOutbound }
impl WireDimension {
    fn native(&self) -> Dimension {
        match self {Self::Website=>Dimension::Website,Self::LeafOutbound=>Dimension::LeafOutbound}
    }
    fn wire(&self) -> &'static str {
        match self {Self::Website=>"website",Self::LeafOutbound=>"leaf_outbound"}
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadBody { id: String, period: WirePeriod, dimension: WireDimension }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClearBody { id: String, scope: String, confirmed: bool }

fn owner(state: &AppState, id: &str) -> Option<ledger::LedgerOwner> {
    if state.profiles.load_settings().active_profile_id.as_deref() != Some(id) { return None; }
    state.core.ledger_owner()
}

fn display(body: &ReadBody, projection: Projection, scope: &str) -> Value {
    match projection {
        Projection::Disabled => json!({"status":"disabled","id":body.id,"scope":scope}),
        Projection::Available(report) => {
            let rows:Vec<Value> = report.rows.into_iter().map(|row| {
                let (kind,name) = match row.attribution {
                    Attribution::Named(name)=>("named",Some(name)),
                    Attribution::Unknown=>("unknown",None),
                    Attribution::OtherIpAddresses=>("other_ip_addresses",None)
                };
                json!({"kind":kind,"name":name,
                    "upload":row.counts.upload.to_string(),"download":row.counts.download.to_string(),
                    "requests":row.counts.requests.to_string()})
            }).collect();
            json!({"status":"available","id":body.id,"scope":scope,
                "period":body.period.wire(),"dimension":body.dimension.wire(),"calendar":"utc",
                "from":report.from,"to":report.to,"rows":rows,"more_rows":report.more_rows,
                "total":{"upload":report.total.upload.to_string(),"download":report.total.download.to_string(),
                    "requests":report.total.requests.to_string()}})
        }
    }
}

pub(super) fn read(state: &AppState, bytes: &[u8]) -> Result<Value, WireError> {
    if bytes.len()>MAX_BODY {return Err(BAD);}
    let body:ReadBody=serde_json::from_slice(bytes).map_err(|_|BAD)?;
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
    let body:ClearBody=serde_json::from_slice(bytes).map_err(|_|BAD)?;
    if !body.confirmed || body.scope.len()!=64 ||
        !body.scope.bytes().all(|x|x.is_ascii_digit() || (b'a'..=b'f').contains(&x)) {return Err(BAD);}
    let guard=state.transition().map_err(|_|STALE)?;
    state.mutation_allowed().map_err(|_|STALE)?;
    let initial=owner(state,&body.id).ok_or(UNAVAILABLE)?;
    if initial.confirmation_scope()!=body.scope {return Err(STALE);}
    let current=|| owner(state,&body.id).filter(|v|v==&initial);
    let authorization=ledger::authorize_clear(&body.id,true,current).map_err(|_|STALE)?;
    ledger::clear_scoped(authorization,&guard,current).map_err(|_|FAILED)?;
    Ok(json!({"status":"cleared","id":body.id,"scope":body.scope}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wire_request_is_bounded_to_three_periods_and_two_dimensions() {
        for invalid in [
            r#"{"id":"a","period":"today","dimension":"application"}"#,
            r#"{"id":"a","period":"week","dimension":"website"}"#,
            r#"{"id":"a","period":"today","dimension":"website","from":"2027-01-01"}"#,
            r#"{"id":"a","period":"today","period":"this_month","dimension":"website"}"#,
        ] { assert!(serde_json::from_str::<ReadBody>(invalid).is_err()); }
        for p in ["today","this_month","last_month"] {
            for d in ["website","leaf_outbound"] {
                let b:ReadBody=serde_json::from_value(json!({"id":"a","period":p,"dimension":d})).unwrap();
                assert_eq!(b.period.wire(),p);assert_eq!(b.dimension.wire(),d);
            }
        }
        assert!(serde_json::from_str::<ClearBody>(r#"{"id":"a","scope":"x"}"#).is_err());
    }
    #[test]
    fn disabled_receipt_has_no_fake_totals_or_rows() {
        let b:ReadBody=serde_json::from_value(json!({"id":"a","period":"today","dimension":"website"})).unwrap();
        let v=display(&b,Projection::Disabled,"fixture");
        assert_eq!(v["status"],"disabled");assert!(v.get("total").is_none());assert!(v.get("rows").is_none());
    }
}
