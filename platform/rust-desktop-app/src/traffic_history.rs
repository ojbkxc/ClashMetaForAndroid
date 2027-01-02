//! Pure projection for future per-profile native Meow traffic history.
//!
//! No production route or recording is enabled here. The pinned Meow ledger
//! lives under its home and does not carry a profile ID; legacy shared-home
//! rows cannot be attributed to whichever profile is currently selected.
//! Wire and storage scope must first be independently verified by the host.
use std::collections::BTreeSet;

const MAX_RECEIPT_BYTES: usize = 4 * 1024 * 1024;
const MAX_NAME_BYTES: usize = 4096;
const TOP_ROWS: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HistoryError {
    InvalidDate,
    UnverifiedScope,
    InvalidReceipt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Period {
    Today,
    ThisMonth,
    LastMonth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Day {
    year: u16,
    month: u8,
    day: u8,
}

#[path = "../../rust-shared/calendar_util.rs"]
mod calendar_util;

impl Day {
    pub(crate) fn parse(raw: &str) -> Result<Self, HistoryError> {
        let bytes = raw.as_bytes();
        if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' ||
            !bytes.iter().enumerate().all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit()) {
            return Err(HistoryError::InvalidDate);
        }
        // ASCII and exact length checked before slicing.
        let year = raw[..4].parse::<u16>().map_err(|_| HistoryError::InvalidDate)?;
        let month = raw[5..7].parse::<u8>().map_err(|_| HistoryError::InvalidDate)?;
        let day = raw[8..].parse::<u8>().map_err(|_| HistoryError::InvalidDate)?;
        let max = calendar_util::month_days(year, month).ok_or(HistoryError::InvalidDate)?;
        if !(1..=max).contains(&day) {
            return Err(HistoryError::InvalidDate);
        }
        Ok(Self { year, month, day })
    }

    pub(crate) fn wire(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// Calendar date supplied by the same ledger's day boundary, never the
/// browser's unrelated local clock. The pinned desktop CLI uses UTC unless
/// an embedder actually supplies a timezone; a future local adapter must
/// attest that boundary and retire its generation at a timezone change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CalendarBasis {
    CoreUtc,
    VerifiedLocal { zone_generation: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CalendarAnchor {
    pub today: Day,
    pub basis: CalendarBasis,
}

/// The pinned standalone core counts UTC days until its embedder supplies an
/// actual timezone. Use the same machine epoch, not the browser calendar.
pub(crate) fn utc_anchor(seconds: u64) -> Result<CalendarAnchor, HistoryError> {
    let mut days = seconds / 86_400;
    for year in 1970..=9999u16 {
        let year_days = if calendar_util::is_leap_year(year) { 366 } else { 365 };
        if days >= year_days { days -= year_days; continue; }
        for month in 1..=12 {
            let span = u64::from(calendar_util::month_days(year, month).ok_or(HistoryError::InvalidDate)?);
            if days < span {
                return Ok(CalendarAnchor {
                    today: Day { year, month, day: (days + 1) as u8 },
                    basis: CalendarBasis::CoreUtc,
                });
            }
            days -= span;
        }
    }
    Err(HistoryError::InvalidDate)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Window {
    from: Day,
    to: Day,
}

impl Period {
    fn window(self, anchor: CalendarAnchor) -> Result<Window, HistoryError> {
        let today = anchor.today;
        let kind = match self {
            Self::Today => calendar_util::CalendarPeriod::Today,
            Self::ThisMonth => calendar_util::CalendarPeriod::ThisMonth,
            Self::LastMonth => calendar_util::CalendarPeriod::LastMonth,
        };
        let ((sy, sm, sd), (ey, em, ed)) =
            calendar_util::period_bounds(today.year, today.month, today.day, kind)
                .ok_or(HistoryError::InvalidDate)?;
        Ok(Window {
            from: Day {
                year: sy,
                month: sm,
                day: sd,
            },
            to: Day {
                year: ey,
                month: em,
                day: ed,
            },
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WireGroup {
    Host,
    App,
    Policy,
    Interface,
}

impl WireGroup {
    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "host" => Some(Self::Host),
            "app" => Some(Self::App),
            "policy" => Some(Self::Policy),
            "interface" => Some(Self::Interface),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dimension {
    Website,
    // Native app attribution can be absent. This module never enables app
    // lookups (which may scan OS socket/process tables).
    Application,
    // Leaf outbound labels, not a caller's current node catalog or app names.
    // DIRECT/REJECT and historically reused names stay outbound labels.
    LeafOutbound,
}

impl Dimension {
    fn wire(self) -> (&'static str, WireGroup) {
        match self {
            Self::Website => ("host", WireGroup::Host),
            Self::Application => ("app", WireGroup::App),
            Self::LeafOutbound => ("policy", WireGroup::Policy),
        }
    }
}

/// The production host must derive this from an actual independently owned
/// per-profile ledger home, not merely the current profile selection. No
/// serialized wire input can construct a scope or grant access.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LedgerStorage {
    LegacyShared,
    Isolated { assigned_profile: String, storage_identity: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LedgerScope {
    pub profile: String,
    pub owner_generation: u64,
    pub storage: LedgerStorage,
    pub basis: CalendarBasis,
}

fn scope_is_verified(request_profile: &str, scope: &LedgerScope, anchor: CalendarAnchor) -> bool {
    if request_profile.is_empty() || scope.profile != request_profile || scope.basis != anchor.basis {
        return false;
    }
    match &scope.storage {
        LedgerStorage::LegacyShared => false,
        LedgerStorage::Isolated { assigned_profile, storage_identity } =>
            assigned_profile == request_profile && !storage_identity.is_empty(),
    }
}

pub(crate) struct HistoryRequest {
    period: Period,
    dimension: Dimension,
    anchor: CalendarAnchor,
    window: Window,
    owner: LedgerScope,
}

impl HistoryRequest {
    // This is validation of a host-owned proof; it cannot prove a string path
    // is isolated. No existing desktop shared-home path may supply Isolated.
    pub(crate) fn new(
        profile: &str, owner: LedgerScope, anchor: CalendarAnchor,
        period: Period, dimension: Dimension,
    ) -> Result<Self, HistoryError> {
        if !scope_is_verified(profile, &owner, anchor) {
            return Err(HistoryError::UnverifiedScope);
        }
        let window = period.window(anchor)?;
        Ok(Self { period, dimension, anchor, window, owner })
    }

    /// Only the fixed native GET endpoint and one of the three periods;
    /// no caller-supplied filters/SQL/paths and no unbounded date range.
    pub(crate) fn get_path(&self) -> String {
        format!("/traffic/ledger?from={}&to={}&by={}",
            self.window.from.wire(), self.window.to.wire(), self.dimension.wire().0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub upload: u64,
    pub download: u64,
    pub requests: u64,
}

impl Counts {
    fn checked_sub(self, rhs: Self) -> Option<Self> {
        Some(Self {
            upload: self.upload.checked_sub(rhs.upload)?,
            download: self.download.checked_sub(rhs.download)?,
            requests: self.requests.checked_sub(rhs.requests)?,
        })
    }
    fn checked_add(self, rhs: Self) -> Option<Self> {
        Some(Self {
            upload: self.upload.checked_add(rhs.upload)?,
            download: self.download.checked_add(rhs.download)?,
            requests: self.requests.checked_add(rhs.requests)?,
        })
    }
    pub(crate) fn bytes(self) -> u128 {
        u128::from(self.upload) + u128::from(self.download)
    }
}

struct WireRow {
    name: String,
    upload: u64,
    download: u64,
    requests: u64,
    via_upload: u64,
    via_download: u64,
    via_requests: u64,
}

impl WireRow {
    fn parse(v: &serde_json::Value) -> Option<Self> {
        let m = v.as_object()?;
        let opt_u64 = |k: &str| match m.get(k) {
            None => Some(0),
            Some(x) => x.as_u64(),
        };
        Some(Self {
            name: m.get("name")?.as_str()?.to_owned(),
            upload: m.get("upload")?.as_u64()?,
            download: m.get("download")?.as_u64()?,
            requests: m.get("requests")?.as_u64()?,
            via_upload: opt_u64("via_upload")?,
            via_download: opt_u64("via_download")?,
            via_requests: opt_u64("via_requests")?,
        })
    }
    fn counts(&self) -> Counts {
        Counts { upload: self.upload, download: self.download, requests: self.requests }
    }
    fn via(&self) -> Counts {
        Counts { upload: self.via_upload, download: self.via_download, requests: self.via_requests }
    }
}

struct WireReport {
    enabled: bool,
    from: String,
    to: String,
    by: WireGroup,
    upload: u64,
    download: u64,
    requests: u64,
    rows: Vec<WireRow>,
}

impl WireReport {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        let m = v.as_object()?;
        let rows = m
            .get("rows")?
            .as_array()?
            .iter()
            .map(WireRow::parse)
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            enabled: m.get("enabled")?.as_bool()?,
            from: m.get("from")?.as_str()?.to_owned(),
            to: m.get("to")?.as_str()?.to_owned(),
            by: WireGroup::parse(m.get("by")?.as_str()?)?,
            upload: m.get("upload")?.as_u64()?,
            download: m.get("download")?.as_u64()?,
            requests: m.get("requests")?.as_u64()?,
            rows,
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Attribution {
    Named(String),
    Unknown,
    // Meow folds bare-address hosts past its per-day cap into "*".
    OtherIpAddresses,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RankedRow {
    pub attribution: Attribution,
    pub counts: Counts,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct HistoryView {
    pub period: Period,
    pub basis: CalendarBasis,
    pub dimension: Dimension,
    pub from: String,
    pub to: String,
    pub total: Counts,
    pub rows: Vec<RankedRow>,
    pub more_rows: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Projection {
    // Off or feature absent is NOT a report of zero traffic.
    Disabled,
    Available(HistoryView),
}

/// Accept only a successful exact receipt and an unchanged independently
/// attested owner/calendar. Never infer prior-day deltas from session totals.
pub(crate) fn project(
    request: &HistoryRequest,
    completion: &LedgerScope,
    completion_anchor: CalendarAnchor,
    status: u16,
    bytes: &[u8],
) -> Result<Projection, HistoryError> {
    if completion != &request.owner || completion_anchor != request.anchor {
        return Err(HistoryError::UnverifiedScope);
    }
    if status != 200 || bytes.len() > MAX_RECEIPT_BYTES {
        return Err(HistoryError::InvalidReceipt);
    }
    let report = WireReport::parse(bytes).ok_or(HistoryError::InvalidReceipt)?;
    if report.from != request.window.from.wire() || report.to != request.window.to.wire() ||
        report.by != request.dimension.wire().1 {
        return Err(HistoryError::InvalidReceipt);
    }
    let total = Counts { upload: report.upload, download: report.download, requests: report.requests };
    if !report.enabled {
        return if total == Counts::default() && report.rows.is_empty() {
            Ok(Projection::Disabled)
        } else { Err(HistoryError::InvalidReceipt) };
    }
    let mut seen = BTreeSet::new();
    let mut sum = Counts::default();
    let mut rows = Vec::new();
    for row in report.rows {
        if row.name.len() > MAX_NAME_BYTES || row.name.chars().any(char::is_control)
            || !seen.insert(row.name.clone()) {
            return Err(HistoryError::InvalidReceipt);
        }
        let via = row.via();
        if request.dimension != Dimension::LeafOutbound && via != Counts::default() {
            return Err(HistoryError::InvalidReceipt);
        }
        // Meow's Policy UNION ALL includes the dialer hop in the carrier
        // row. Its Report totals subtract via_* so every flow is counted
        // once. We show the same leaf-only bytes, not the sum of both hops.
        let counted = row.counts().checked_sub(via).ok_or(HistoryError::InvalidReceipt)?;
        sum = sum.checked_add(counted).ok_or(HistoryError::InvalidReceipt)?;
        // A request with no bytes is not a traffic-ranking item.
        if counted.bytes() == 0 { continue; }
        let attribution = if row.name.is_empty() {
            Attribution::Unknown
        } else if request.dimension == Dimension::Website && row.name == "*" {
            Attribution::OtherIpAddresses
        } else {
            Attribution::Named(row.name)
        };
        rows.push(RankedRow { attribution, counts: counted });
    }
    if sum != total { return Err(HistoryError::InvalidReceipt); }
    // Tie-break on original index to retain the authoritative receipt order
    // while avoiding stable drift::sort codegen.
    let mut ranked: Vec<(usize, RankedRow)> = rows.into_iter().enumerate().collect();
    ranked.sort_unstable_by_key(|(idx, row)| (std::cmp::Reverse(row.counts.bytes()), *idx));
    let more_rows = ranked.len().saturating_sub(TOP_ROWS);
    ranked.truncate(TOP_ROWS);
    let rows = ranked.into_iter().map(|(_, row)| row).collect();
    Ok(Projection::Available(HistoryView {
        period: request.period, basis: request.anchor.basis,
        dimension: request.dimension, from: report.from, to: report.to,
        total, rows, more_rows,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn anchor(day: &str) -> CalendarAnchor {
        CalendarAnchor { today: Day::parse(day).unwrap(), basis: CalendarBasis::CoreUtc }
    }
    fn scope(profile: &str, generation: u64) -> LedgerScope {
        LedgerScope {
            profile: profile.into(), owner_generation: generation,
            storage: LedgerStorage::Isolated {
                assigned_profile: profile.into(), storage_identity: format!("fixture-ledger-{profile}"),
            },
            basis: CalendarBasis::CoreUtc,
        }
    }
    fn request(period: Period, dimension: Dimension) -> HistoryRequest {
        HistoryRequest::new("a", scope("a", 1), anchor("2028-03-01"), period, dimension).unwrap()
    }
    fn receipt(req: &HistoryRequest, enabled: bool, total: Counts, rows: Value) -> Value {
        json!({
            "enabled":enabled, "from":req.window.from.wire(), "to": req.window.to.wire(),
            "by":req.dimension.wire().0, "upload":total.upload, "download":total.download,
            "requests":total.requests, "rows":rows
        })
    }
    fn result(req: &HistoryRequest, wire: Value) -> Result<Projection, HistoryError> {
        project(req, &req.owner, req.anchor, 200, &serde_json::to_vec(&wire).unwrap())
    }
    fn data(req: &HistoryRequest, wire: Value) -> HistoryView {
        match result(req, wire).unwrap() {
            Projection::Available(view) => view,
            _ => panic!("expected available report"),
        }
    }

    #[test]
    fn utc_anchor_tracks_core_midnight_not_local_browser() {
        assert_eq!(utc_anchor(0).unwrap(), anchor("1970-01-01"));
        assert_eq!(utc_anchor(1_835_481_599).unwrap(), anchor("2028-02-29"));
        assert_eq!(utc_anchor(1_835_481_600).unwrap(), anchor("2028-03-01"));
        assert!(utc_anchor(u64::MAX).is_err());
    }

    #[test]
    fn month_ranges_are_ledger_calendar_days_including_leap_and_year_boundary() {
        for (date, previous) in [
            ("2027-01-01", ("2026-12-01", "2026-12-31")),
            ("2028-03-01", ("2028-02-01", "2028-02-29")),
            ("2027-03-31", ("2027-02-01", "2027-02-28")),
            ("2100-03-01", ("2100-02-01", "2100-02-28")),
        ] {
            let a = anchor(date);
            let last = Period::LastMonth.window(a).unwrap();
            assert_eq!((last.from.wire().as_str(), last.to.wire().as_str()), previous);
            let this = Period::ThisMonth.window(a).unwrap();
            assert_eq!(this.from.wire(), format!("{}01", &date[..8]));
            assert_eq!(this.to.wire(), date);
            assert_eq!(Period::Today.window(a).unwrap().from.wire(), date);
        }
        for invalid in ["2027-02-29", "2028-2-01", "2028-02-00", "0000-01-01", "2028-13-01", "２０２８-01-01"] {
            assert!(Day::parse(invalid).is_err());
        }
        let req = request(Period::LastMonth, Dimension::Website);
        assert_eq!(req.get_path(), "/traffic/ledger?from=2028-02-01&to=2028-02-29&by=host");
    }

    #[test]
    fn legacy_shared_home_and_retired_profile_owner_or_calendar_cannot_project_history() {
        let mut legacy = scope("a", 1);
        legacy.storage = LedgerStorage::LegacyShared;
        assert!(matches!(HistoryRequest::new("a", legacy, anchor("2028-03-01"), Period::Today,
            Dimension::Website), Err(HistoryError::UnverifiedScope)));
        assert!(matches!(HistoryRequest::new("b", scope("a", 1), anchor("2028-03-01"), Period::Today,
            Dimension::Website), Err(HistoryError::UnverifiedScope)));
        let mut wrong = scope("a", 1);
        wrong.storage = LedgerStorage::Isolated { assigned_profile:"b".into(), storage_identity:"fixture-b".into() };
        assert!(HistoryRequest::new("a", wrong, anchor("2028-03-01"), Period::Today, Dimension::Website).is_err());
        let req = request(Period::Today, Dimension::Website);
        let wire = serde_json::to_vec(&receipt(&req, true, Counts::default(), json!([]))).unwrap();
        for stale in [scope("a", 2), scope("b", 1)] {
            assert_eq!(project(&req, &stale, req.anchor, 200, &wire), Err(HistoryError::UnverifiedScope));
        }
        let mut changed = req.owner.clone();
        changed.basis = CalendarBasis::VerifiedLocal { zone_generation: 2 };
        assert_eq!(project(&req, &changed, req.anchor, 200, &wire), Err(HistoryError::UnverifiedScope));
        assert_eq!(project(&req, &req.owner, anchor("2028-03-02"), 200, &wire), Err(HistoryError::UnverifiedScope));
        assert!(matches!(project(&req,&req.owner,req.anchor,503,&wire),Err(HistoryError::InvalidReceipt)));
    }

    #[test]
    fn disabled_and_true_zero_or_empty_are_not_conflated() {
        let req = request(Period::ThisMonth, Dimension::Website);
        let zero = Counts::default();
        assert_eq!(result(&req, receipt(&req,false,zero,json!([]))).unwrap(), Projection::Disabled);
        let view = data(&req, receipt(&req,true,zero,json!([])));
        assert_eq!(view.total,zero);
        assert!(view.rows.is_empty());
        let mut wrong = receipt(&req, true, zero, json!([]));
        wrong["by"] = json!("app");
        assert_eq!(result(&req, wrong), Err(HistoryError::InvalidReceipt));
        let mut wrong = receipt(&req, true, zero, json!([]));
        wrong["to"] = json!("2028-03-02");
        assert_eq!(result(&req, wrong), Err(HistoryError::InvalidReceipt));
        assert!(result(&req, receipt(&req,false,Counts{upload:1,..zero},json!([]))).is_err());
    }

    #[test]
    fn pinned_policy_receipt_subtracts_dialer_hops_without_double_counting() {
        let req = request(Period::LastMonth, Dimension::LeafOutbound);
        let total = Counts {upload:160,download:290,requests:4};
        let view = data(&req, receipt(&req,true,total,json!([
            {"name":"carrier","upload":150,"download":270,"requests":3,"via_upload":100,"via_download":200,"via_requests":2},
            {"name":"leaf","upload":100,"download":200,"requests":2,"via_upload":0,"via_download":0,"via_requests":0},
            {"name":"DIRECT","upload":10,"download":20,"requests":1}
        ])));
        assert_eq!(view.dimension,Dimension::LeafOutbound);
        assert_eq!(view.total,total);
        assert_eq!(view.rows[0].attribution,Attribution::Named("leaf".into()));
        assert_eq!(view.rows[1].attribution,Attribution::Named("carrier".into()));
        assert_eq!(view.rows[1].counts,Counts{upload:50,download:70,requests:1});
        assert_eq!(view.rows[2].attribution,Attribution::Named("DIRECT".into()));
        let bad = receipt(&req,true,total,json!([
            {"name":"carrier","upload":3,"download":0,"requests":1,"via_upload":4}
        ]));
        assert_eq!(result(&req,bad),Err(HistoryError::InvalidReceipt));
    }

    #[test]
    fn absent_app_and_folded_ip_are_named_separately_without_inventing_owners() {
        let total = Counts{upload:9,download:2,requests:2};
        let host = request(Period::Today, Dimension::Website);
        let view = data(&host,receipt(&host,true,total,json!([
            {"name":"*","upload":6,"download":1,"requests":1},
            {"name":"","upload":3,"download":1,"requests":1}
        ])));
        assert_eq!(view.rows[0].attribution,Attribution::OtherIpAddresses);
        assert_eq!(view.rows[1].attribution,Attribution::Unknown);
        let app = request(Period::Today, Dimension::Application);
        let view = data(&app,receipt(&app,true,total,json!([
            {"name":"","upload":9,"download":2,"requests":2}
        ])));
        assert_eq!(view.dimension,Dimension::Application);
        assert_eq!(view.rows[0].attribution,Attribution::Unknown);
        let bad = receipt(&app,true,total,json!([
            {"name":"fixture","upload":9,"download":2,"requests":2,"via_requests":1}
        ]));
        assert_eq!(result(&app,bad),Err(HistoryError::InvalidReceipt));
    }

    #[test]
    fn top_twenty_preserves_real_total_and_rejects_inconsistent_or_overflowed_sums() {
        let req = request(Period::Today, Dimension::Website);
        let rows: Vec<Value> = (1..=21u64).map(|i| json!({
            "name":format!("fixture-{i}.invalid"),"upload":i,"download":0,"requests":1
        })).collect();
        let total = Counts{upload:231,download:0,requests:21};
        let view = data(&req,receipt(&req,true,total,json!(rows)));
        assert_eq!(view.rows.len(),20);
        assert_eq!(view.more_rows,1);
        assert_eq!(view.total,total);
        assert_eq!(view.rows[0].counts.upload,21);
        let wide = Counts{upload:u64::MAX,download:u64::MAX,requests:1};
        let view = data(&req,receipt(&req,true,wide,json!([
            {"name":"fixture","upload":u64::MAX,"download":u64::MAX,"requests":1}
        ])));
        assert_eq!(view.rows[0].counts.bytes(),2*u128::from(u64::MAX));
        for bad in [
            json!([{"name":"a","upload":u64::MAX,"download":0,"requests":1},
                {"name":"b","upload":1,"download":0,"requests":0}]),
            json!([{"name":"same","upload":1,"download":0,"requests":0},
                {"name":"same","upload":2,"download":0,"requests":0}]),
            json!([{"name":"a","upload":0,"download":0,"requests":1}]),
        ] {
            assert_eq!(result(&req,receipt(&req,true,wide,bad)),Err(HistoryError::InvalidReceipt));
        }
    }
}
