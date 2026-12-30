//! Host-only projection of a durable observed-traffic aggregate. It neither
//! samples connections nor stores, clears or synchronizes a ledger.
use super::{Counter, ProfileId, ProjectionError, ReviewedRankLabel, MAX_RANK_ROWS};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = std::result::Result<T, ProjectionError>;
/// Current + previous calendar month, including leap years.
pub const MAX_WINDOW_DAYS: usize = 62;
/// Per dimension, per day. Storage must account for overflow explicitly, not
/// discard bytes from a truncated day. Retention is a separate trusted write.
pub const MAX_NAMED_DAY_ROWS: usize = 32;
pub const MAX_DAY_ROWS: usize = MAX_NAMED_DAY_ROWS + 2;
const MAX_NAMED_RANKS: usize = MAX_RANK_ROWS - 2;
/// Shared Android/JVM durable range; wire counters remain exact decimal strings.
pub const MAX_HISTORY_COUNTER: u64 = i64::MAX as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryEngine {
    Go,
    Rust,
}

/// Independent of the engine owner/generation: preserved across restarts.
/// Mint once for a new ledger, rotate only on authorized clear. Never reuse.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DataEpoch([u8; 16]);
impl DataEpoch {
    pub fn new(bytes: [u8; 16]) -> Result<Self> {
        if bytes == [0; 16] {
            return Err(ProjectionError::InvalidData);
        }
        Ok(Self(bytes))
    }
}

/// Internal CAS stamp; a trusted storage transaction, not a UI/AI authority.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct HistoryStamp {
    pub engine: HistoryEngine,
    pub profile: ProfileId,
    pub epoch: DataEpoch,
    pub revision: Counter,
}
impl HistoryStamp {
    fn valid(self) -> bool {
        (1..=MAX_HISTORY_COUNTER).contains(&self.revision.0)
    }
}

/// Local civil Gregorian date already resolved by the trusted platform clock.
/// No offset arithmetic, timezone database or UTC guesses here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Day {
    year: u16,
    month: u8,
    day: u8,
}
impl Day {
    pub fn new(year: u16, month: u8, day: u8) -> Result<Self> {
        if !(1970..=9999).contains(&year)
            || !(1..=12).contains(&month)
            || day == 0
            || day > month_days(year, month)
        {
            return Err(ProjectionError::InvalidData);
        }
        Ok(Self { year, month, day })
    }

    /// Android Gregorian YYYYMMDD DTO key, not an epoch timestamp.
    pub fn from_key(key: u32) -> Result<Self> {
        let year = u16::try_from(key / 10_000).map_err(|_| ProjectionError::InvalidData)?;
        Self::new(year, (key / 100 % 100) as u8, (key % 100) as u8)
    }

    pub fn key(self) -> u32 {
        u32::from(self.year) * 10_000 + u32::from(self.month) * 100 + u32::from(self.day)
    }
}
fn month_days(year: u16, month: u8) -> u8 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        _ => 31,
    }
}

/// Immutable ledger calendar basis, independently validated by the platform
/// against its installed timezone database. Syntax check alone is not proof
/// of a valid timezone/offset. DST is handled by that platform, not here.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct CalendarBasis(String);
impl CalendarBasis {
    pub fn from_host_zone(zone: &str) -> Result<Self> {
        if zone.is_empty()
            || zone.len() > 128
            || !zone
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'/'))
            || (zone != "UTC" && !zone.contains('/'))
            || zone.split('/').any(|piece| piece.is_empty())
        {
            return Err(ProjectionError::InvalidData);
        }
        Ok(Self(zone.to_owned()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Period {
    Today,
    ThisMonth,
    LastMonth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct DayRange {
    pub start: Day,
    pub end_inclusive: Day,
}
impl DayRange {
    pub fn for_period(today: Day, period: Period) -> Result<Self> {
        let (start, end_inclusive) = match period {
            Period::Today => (today, today),
            Period::ThisMonth => (Day::new(today.year, today.month, 1)?, today),
            Period::LastMonth => {
                let (year, month) = if today.month == 1 {
                    (
                        today
                            .year
                            .checked_sub(1)
                            .ok_or(ProjectionError::InvalidData)?,
                        12,
                    )
                } else {
                    (today.year, today.month - 1)
                };
                (
                    Day::new(year, month, 1)?,
                    Day::new(year, month, month_days(year, month))?,
                )
            }
        };
        Ok(Self {
            start,
            end_inclusive,
        })
    }
    fn contains(self, day: Day) -> bool {
        self.start <= day && day <= self.end_inclusive
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Bytes {
    pub upload: Counter,
    pub download: Counter,
}
impl Default for Bytes {
    fn default() -> Self {
        Self::new(0, 0)
    }
}
impl Bytes {
    pub fn new(upload: u64, download: u64) -> Self {
        Self {
            upload: Counter(upload),
            download: Counter(download),
        }
    }
    fn checked_add(self, rhs: Self) -> Result<Self> {
        let result = Self::new(
            self.upload
                .0
                .checked_add(rhs.upload.0)
                .ok_or(ProjectionError::Capacity)?,
            self.download
                .0
                .checked_add(rhs.download.0)
                .ok_or(ProjectionError::Capacity)?,
        );
        if result.total() > u128::from(MAX_HISTORY_COUNTER) {
            return Err(ProjectionError::Capacity);
        }
        Ok(result)
    }
    fn total(self) -> u128 {
        u128::from(self.upload.0) + u128::from(self.download.0)
    }
}

#[derive(Clone)]
pub enum BucketKey {
    /// Authorized/redacted local display label. Merge colliding aliases first.
    Named(ReviewedRankLabel),
    Unknown,
    /// Measured bytes already aggregated due to storage cardinality caps.
    Other,
}
pub struct DayRow {
    pub key: BucketKey,
    pub bytes: Bytes,
}

/// Each dimension is one independent attribution of exactly the same observed
/// bytes. Unknown/Other retain unassignable counts rather than guessing names.
pub struct DayBucket {
    pub day: Day,
    pub total: Bytes,
    pub applications: Vec<DayRow>,
    pub websites: Vec<DayRow>,
    pub nodes: Vec<DayRow>,
}

/// The input is an independently verified, complete *storage query* for the
/// requested window. Missing rows mean no bytes recorded there, not no
/// traffic occurred. On storage read failure, do not construct this value.
/// The query must not filter measured rows by top-N before projection.
pub struct DurableWindow {
    pub stamp: HistoryStamp,
    pub basis: CalendarBasis,
    pub as_of: Day,
    /// Platform UTC wall-clock capture time, whose civil day was resolved in basis.
    pub as_of_millis: Counter,
    /// Preserved after retention rollover and explicit clear.
    pub has_ever_recorded: bool,
    pub days: Vec<DayBucket>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationCoverage {
    NoObservedBytes,
    /// Live observations can miss short-lived connections, unknown IDs,
    /// clock transitions, ambiguous attribution or collector downtime.
    ObservedPartial,
}
#[derive(Serialize)]
pub struct NamedRank {
    pub name: ReviewedRankLabel,
    pub bytes: Bytes,
}
#[derive(Serialize)]
pub struct DimensionRanking {
    pub named: Vec<NamedRank>,
    pub unknown: Bytes,
    /// Includes only explicitly aggregated and omitted measured bytes.
    pub other: Bytes,
}
#[derive(Serialize)]
pub struct PeriodView {
    pub period: Period,
    pub range: DayRange,
    pub total: Bytes,
    pub coverage: ObservationCoverage,
    pub applications: DimensionRanking,
    pub websites: DimensionRanking,
    pub nodes: DimensionRanking,
}
/// Only private, viewer-authorized display data. Not part of the current
/// production Web/UI wire schema and must not bypass its authorization fence.
#[derive(Serialize)]
pub struct PeriodViews {
    #[serde(skip)]
    stamp: HistoryStamp,
    calendar: CalendarBasis,
    as_of: Day,
    as_of_millis: Counter,
    has_ever_recorded: bool,
    periods: [PeriodView; 3],
}
impl PeriodViews {
    pub fn stamp(&self) -> HistoryStamp {
        self.stamp
    }
    pub fn calendar(&self) -> &CalendarBasis {
        &self.calendar
    }
    pub fn as_of(&self) -> Day {
        self.as_of
    }
    pub fn as_of_millis(&self) -> Counter {
        self.as_of_millis
    }
    pub fn has_ever_recorded(&self) -> bool {
        self.has_ever_recorded
    }
    pub fn periods(&self) -> &[PeriodView; 3] {
        &self.periods
    }
    pub fn has_observed_traffic(&self) -> bool {
        self.periods.iter().any(|p| p.total.total() != 0)
    }
}

#[derive(Default)]
struct Rank {
    // ReviewedRankLabel is a redacted presentation type; use the inner string
    // only as the dimension-local in-memory grouping key, never as authority.
    named: BTreeMap<String, (ReviewedRankLabel, Bytes)>,
    unknown: Bytes,
    other: Bytes,
}
impl Rank {
    fn add_day(&mut self, rows: &[DayRow], total: Bytes) -> Result<()> {
        if rows.len() > MAX_DAY_ROWS {
            return Err(ProjectionError::Capacity);
        }
        let mut sum = Bytes::default();
        let mut keys = BTreeSet::new();
        let mut named = 0;
        for row in rows {
            let key = match &row.key {
                BucketKey::Named(name) => {
                    named += 1;
                    let label = name.0 .0.as_str();
                    if named > MAX_NAMED_DAY_ROWS || label.len() > 256 {
                        return Err(ProjectionError::Capacity);
                    }
                    (0, label)
                }
                BucketKey::Unknown => (1, ""),
                BucketKey::Other => (2, ""),
            };
            if !keys.insert(key) {
                return Err(ProjectionError::InvalidData);
            }
            sum = sum.checked_add(row.bytes)?;
            match &row.key {
                BucketKey::Named(name) if row.bytes.total() > 0 => {
                    let entry = self
                        .named
                        .entry(key.1.to_owned())
                        .or_insert_with(|| (name.clone(), Bytes::default()));
                    entry.1 = entry.1.checked_add(row.bytes)?;
                }
                BucketKey::Named(_) => {}
                BucketKey::Unknown => self.unknown = self.unknown.checked_add(row.bytes)?,
                BucketKey::Other => self.other = self.other.checked_add(row.bytes)?,
            }
        }
        if sum != total {
            return Err(ProjectionError::InvalidData);
        }
        Ok(())
    }
    fn finish(self) -> Result<DimensionRanking> {
        let mut rows: Vec<_> = self.named.into_iter().collect();
        rows.sort_by(|(ak, (_, a)), (bk, (_, b))| {
            b.total().cmp(&a.total()).then_with(|| ak.cmp(bk))
        });
        let mut named = Vec::new();
        let mut other = self.other;
        for (i, (_, (name, bytes))) in rows.into_iter().enumerate() {
            if i < MAX_NAMED_RANKS {
                named.push(NamedRank { name, bytes });
            } else {
                other = other.checked_add(bytes)?;
            }
        }
        Ok(DimensionRanking {
            named,
            unknown: self.unknown,
            other,
        })
    }
}

fn period(window: &DurableWindow, period: Period) -> Result<PeriodView> {
    let range = DayRange::for_period(window.as_of, period)?;
    let mut total = Bytes::default();
    let (mut apps, mut sites, mut nodes) = (Rank::default(), Rank::default(), Rank::default());
    for bucket in window.days.iter().filter(|b| range.contains(b.day)) {
        total = total.checked_add(bucket.total)?;
        apps.add_day(&bucket.applications, bucket.total)?;
        sites.add_day(&bucket.websites, bucket.total)?;
        nodes.add_day(&bucket.nodes, bucket.total)?;
    }
    Ok(PeriodView {
        period,
        range,
        total,
        coverage: if total.total() > 0 {
            ObservationCoverage::ObservedPartial
        } else {
            ObservationCoverage::NoObservedBytes
        },
        applications: apps.finish()?,
        websites: sites.finish()?,
        nodes: nodes.finish()?,
    })
}

/// Recheck the current authoritative profile/epoch/revision, calendar basis
/// and current civil day immediately before publishing. Retire an old-view
/// cache if any changes. The trusted host owns the lock/fencing of readback
/// and publication, and must independently authorize disclosure.
pub fn project(
    current: HistoryStamp,
    basis: &CalendarBasis,
    today: Day,
    window: &DurableWindow,
) -> Result<PeriodViews> {
    if !current.valid()
        || current != window.stamp
        || basis != &window.basis
        || today != window.as_of
        || window.as_of_millis.0 > MAX_HISTORY_COUNTER
    {
        return Err(ProjectionError::Stale);
    }
    if window.days.len() > MAX_WINDOW_DAYS {
        return Err(ProjectionError::Capacity);
    }
    let earliest = DayRange::for_period(today, Period::LastMonth)?.start;
    let allowed = DayRange {
        start: earliest,
        end_inclusive: today,
    };
    let mut seen = BTreeSet::new();
    for bucket in &window.days {
        if !allowed.contains(bucket.day)
            || !seen.insert(bucket.day)
            || (!window.has_ever_recorded && bucket.total.total() > 0)
        {
            return Err(ProjectionError::InvalidData);
        }
    }
    from_host_read_all(
        current,
        basis,
        today,
        ReadAll {
            stamp: window.stamp,
            basis: window.basis.clone(),
            as_of: window.as_of,
            as_of_millis: window.as_of_millis,
            has_ever_recorded: window.has_ever_recorded,
            partial: true,
            periods: [
                period(window, Period::Today)?,
                period(window, Period::ThisMonth)?,
                period(window, Period::LastMonth)?,
            ],
        },
    )
}

fn validate_dimension(rank: &DimensionRanking, total: Bytes) -> Result<()> {
    if rank.named.len() > MAX_NAMED_RANKS {
        return Err(ProjectionError::Capacity);
    }
    let mut sum = rank.unknown.checked_add(rank.other)?;
    let mut seen = BTreeSet::new();
    let mut previous: Option<(u128, &str)> = None;
    for row in &rank.named {
        let key = row.name.0 .0.as_str();
        let size = row.bytes.total();
        if key.len() > 256
            || size == 0
            || !seen.insert(key)
            || previous
                .is_some_and(|(p_size, p_key)| p_size < size || (p_size == size && p_key >= key))
        {
            return Err(ProjectionError::InvalidData);
        }
        previous = Some((size, key));
        sum = sum.checked_add(row.bytes)?;
    }
    if sum != total {
        return Err(ProjectionError::InvalidData);
    }
    Ok(())
}

/// Existing store's one-transaction, immutable prepared aggregate. An Android
/// adapter with an already-authoritative readAll result uses this entry point,
/// never treats month ranks as new observations or builds another ledger.
/// Values and calendar/day are host-verified; this is not wire authentication.
/// Android private package/service IDs need independent display disclosure and
/// alias resolution; do not send raw IDs into reviewed Web labels. Go's
/// separate Android storage authority only admits verified catalog service
/// IDs for named websites, plus explicit unknown/other; the Rust store can retain its
/// independently proven PSL roots. This is a display projection, not a
/// second catalog/PSL authority or raw ledger parser. No reviewed alias
/// authorizes admission of a raw site to durable storage. A rejected
/// alias should move its bytes to unknown, conserving totals and reordering
/// display rows if necessary, before constructing this view.
pub struct ReadAll {
    pub stamp: HistoryStamp,
    pub basis: CalendarBasis,
    pub as_of: Day,
    pub as_of_millis: Counter,
    pub has_ever_recorded: bool,
    pub partial: bool,
    pub periods: [PeriodView; 3],
}

pub fn from_host_read_all(
    current: HistoryStamp,
    basis: &CalendarBasis,
    today: Day,
    read: ReadAll,
) -> Result<PeriodViews> {
    if !current.valid()
        || current != read.stamp
        || *basis != read.basis
        || today != read.as_of
        || read.as_of_millis.0 > MAX_HISTORY_COUNTER
    {
        return Err(ProjectionError::Stale);
    }
    if !read.partial {
        return Err(ProjectionError::InvalidData);
    }
    for (view, expected) in
        read.periods
            .iter()
            .zip([Period::Today, Period::ThisMonth, Period::LastMonth])
    {
        let coverage = if view.total.total() > 0 {
            ObservationCoverage::ObservedPartial
        } else {
            ObservationCoverage::NoObservedBytes
        };
        if view.period != expected
            || view.range != DayRange::for_period(today, expected)?
            || view.coverage != coverage
            || (!read.has_ever_recorded && view.total.total() != 0)
        {
            return Err(ProjectionError::InvalidData);
        }
        validate_dimension(&view.applications, view.total)?;
        validate_dimension(&view.websites, view.total)?;
        validate_dimension(&view.nodes, view.total)?;
    }
    let today_total = read.periods[0].total;
    let month_total = read.periods[1].total;
    if today_total.upload.0 > month_total.upload.0
        || today_total.download.0 > month_total.download.0
    {
        return Err(ProjectionError::InvalidData);
    }
    Ok(PeriodViews {
        stamp: current,
        calendar: read.basis,
        as_of: read.as_of,
        as_of_millis: read.as_of_millis,
        has_ever_recorded: read.has_ever_recorded,
        periods: read.periods,
    })
}

/// A clear receipt is neither authorization nor a command. Its expected epoch
/// is minted by the trusted operation owner after explicit user confirmation;
/// never reuse an epoch, even after restart. Actual store CAS must revoke
/// old sample windows, clear *all* retained days, and commit metadata together.
pub struct ClearExpectation {
    pub prior: HistoryStamp,
    pub next_epoch: DataEpoch,
    pub basis: CalendarBasis,
    pub prior_has_ever_recorded: bool,
}
/// Independently durable readback of the whole profile, including all
/// retained buckets (not merely the visible date query). No inferred zero counts.
pub struct WholeLedgerReadback {
    pub stamp: HistoryStamp,
    pub retained_days: u64,
    pub retained_rows: u64,
    pub basis: CalendarBasis,
    pub has_ever_recorded: bool,
}
pub struct ClearReceipt {
    previous: HistoryStamp,
    current: HistoryStamp,
}
impl ClearReceipt {
    pub fn previous(&self) -> HistoryStamp {
        self.previous
    }
    pub fn current(&self) -> HistoryStamp {
        self.current
    }
}
/// Only call under the same authorized readback transaction scope; unknown
/// outcomes remain unknown. A newer collection write is not an empty receipt.
pub fn verify_clear(
    expected: &ClearExpectation,
    readback: &WholeLedgerReadback,
) -> Result<ClearReceipt> {
    if !expected.prior.valid()
        || expected.next_epoch == expected.prior.epoch
        || !readback.stamp.valid()
        || readback.stamp.engine != expected.prior.engine
        || readback.stamp.profile != expected.prior.profile
        || readback.stamp.epoch != expected.next_epoch
        || expected.prior.revision.next() != Some(readback.stamp.revision)
        || readback.retained_days != 0
        || readback.retained_rows != 0
        || readback.basis != expected.basis
        || readback.has_ever_recorded != expected.prior_has_ever_recorded
    {
        return Err(ProjectionError::Stale);
    }
    Ok(ClearReceipt {
        previous: expected.prior,
        current: readback.stamp,
    })
}
