//! Only allowlisted numeric fields from a complete primary response.
//! No raw headers, paths, tokens, account identity or unknown keys retained.

use crate::stage::StageError;
const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_HEADER_VALUES: usize = 128;
const KEYS: [&str; 4] = ["upload", "download", "total", "expire"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SubscriptionMetadata {
    pub present: bool,
    pub upload: Option<u64>,
    pub download: Option<u64>,
    pub total: Option<u64>,
    pub expire_seconds: Option<u64>,
    pub update_interval_hours: Option<u64>,
}
impl SubscriptionMetadata {
    /// Exact existing Android bridge normalized key/order. Missing/conflicts
    /// omitted; no interpretation of unknown values as zero usage.
    pub fn user_info(self) -> String {
        KEYS.into_iter()
            .zip([self.upload, self.download, self.total, self.expire_seconds])
            .filter_map(|(key, v)| v.map(|n| format!("{key}={n}")))
            .collect::<Vec<_>>()
            .join(";")
    }
    pub fn interval(self) -> String {
        self.update_interval_hours
            .map(|v| v.to_string())
            .unwrap_or_default()
    }
}
#[derive(Clone, Copy, Default)]
struct Field {
    value: Option<u64>,
    conflict: bool,
}
impl Field {
    fn record(&mut self, n: u64) {
        if self.value.is_some_and(|old| old != n) {
            self.conflict = true;
        }
        self.value = Some(n);
    }
    fn confirmed(self) -> Option<u64> {
        if self.conflict {
            None
        } else {
            self.value
        }
    }
}
fn number(raw: &str, fractional: bool) -> Option<u64> {
    let raw = raw.trim();
    let whole = match raw.split_once('.') {
        Some((whole, fraction))
            if fractional
                && !fraction.is_empty()
                && fraction.bytes().all(|b| b.is_ascii_digit()) =>
        {
            whole
        }
        Some(_) => return None,
        None => raw,
    };
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // The Go bridge parsed signed 64-bit integers then transmitted nonnegative
    // decimal. Preserve that upper bound even though fields are Rust u64.
    whole.parse::<i64>().ok().map(|v| v as u64)
}

/// Pass values for these exact case-insensitive HTTP headers from the *same*
/// accepted complete primary response; never issue another request. Caller
/// must not consume metadata until the staged payload validates and final
/// install succeeds. Out-of-bound raw headers fail explicitly, no partial
/// metadata or attacker-provided errors. Invalid individual fields are
/// ignored, and conflicting valid duplicates stay unknown just as in Go.
pub fn clean_subscription_metadata(
    userinfo: &[&str],
    interval: &[&str],
) -> Result<SubscriptionMetadata, StageError> {
    if userinfo.len().saturating_add(interval.len()) > MAX_HEADER_VALUES {
        return Err(StageError::Invalid);
    }
    let mut sum = 0usize;
    for s in userinfo.iter().chain(interval.iter()) {
        sum = sum.checked_add(s.len()).ok_or(StageError::Invalid)?;
        if sum > MAX_HEADER_BYTES {
            return Err(StageError::Invalid);
        }
    }
    let mut fields = [Field::default(); 4];
    for value in userinfo {
        for entry in value.split(';') {
            let Some((key, raw)) = entry.split_once('=') else {
                continue;
            };
            let Some(i) = KEYS.iter().position(|k| key.trim().eq_ignore_ascii_case(k)) else {
                continue;
            };
            let Some(n) = number(raw, true) else { continue };
            if i == 3 && n > (i64::MAX / 1000) as u64 {
                continue;
            }
            fields[i].record(n);
        }
    }
    let mut hours = Field::default();
    for value in interval {
        if let Some(n) = number(value, false) {
            hours.record(n);
        }
    }
    Ok(SubscriptionMetadata {
        present: !userinfo.is_empty() || !interval.is_empty(),
        upload: fields[0].confirmed(),
        download: fields[1].confirmed(),
        total: fields[2].confirmed(),
        expire_seconds: fields[3].confirmed(),
        update_interval_hours: hours.confirmed(),
    })
}
