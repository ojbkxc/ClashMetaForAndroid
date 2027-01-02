//! Pure desktop observation: unknown data stays unknown, true zero remains zero.
use serde_json::Value;
use std::sync::Mutex;
use std::time::Instant;

#[derive(Default)]
pub struct TrafficTracker {
    last_up: u64,
    last_down: u64,
    last_at: Option<Instant>,
    upload_total: u64,
    download_total: u64,
    up_bps: Option<u64>,
    down_bps: Option<u64>,
}

impl TrafficTracker {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn update(&mut self, upload_total: u64, download_total: u64) -> serde_json::Value {
        self.update_at(upload_total, download_total, Instant::now())
    }

    fn update_at(&mut self, upload_total: u64, download_total: u64, now: Instant) -> Value {
        if let Some(prev_at) = self.last_at {
            if upload_total < self.last_up || download_total < self.last_down {
                self.up_bps = None;
                self.down_bps = None;
                self.last_up = upload_total;
                self.last_down = download_total;
                self.last_at = Some(now);
            } else {
                let elapsed = now.duration_since(prev_at).as_secs_f64();
                if elapsed >= 0.2 {
                    self.up_bps =
                        Some(((upload_total - self.last_up) as f64 / elapsed).round() as u64);
                    self.down_bps =
                        Some(((download_total - self.last_down) as f64 / elapsed).round() as u64);
                    self.last_up = upload_total;
                    self.last_down = download_total;
                    self.last_at = Some(now);
                }
            }
        } else {
            self.last_up = upload_total;
            self.last_down = download_total;
            self.last_at = Some(now);
            self.up_bps = None;
            self.down_bps = None;
        }
        self.upload_total = upload_total;
        self.download_total = download_total;
        self.snapshot_json()
    }

    pub fn snapshot_json(&self) -> serde_json::Value {
        super::json_obj(&mut [
            ("upload_total", Value::from(self.upload_total)),
            ("download_total", Value::from(self.download_total)),
            ("up_bps", self.up_bps.map_or(Value::Null, Value::from)),
            ("down_bps", self.down_bps.map_or(Value::Null, Value::from)),
        ])
    }
}

// A missing or malformed controller response is unknown; never replace it
// with an empty list or zero totals. Keep the last accepted rate baseline
// internal. It is not evidence for an unsuccessful observation.
pub(super) fn parse_connections(value: &Value) -> Option<(u64, u64, &[Value])> {
    let rows = value.get("connections")?.as_array()?;
    let up = value.get("uploadTotal")?.as_u64()?;
    let down = value.get("downloadTotal")?.as_u64()?;
    if rows.iter().any(|row| {
        row.get("upload").and_then(Value::as_u64).is_none()
            || row.get("download").and_then(Value::as_u64).is_none()
    }) {
        return None;
    }
    Some((up, down, rows.as_slice()))
}

pub(super) fn state_traffic(
    payload: Option<&Value>,
    tracker: &Mutex<TrafficTracker>,
) -> (Option<usize>, Value) {
    let Some((up, down, rows)) = payload.and_then(parse_connections) else {
        return (None, Value::Null);
    };
    let traffic = tracker
        .lock()
        .map(|mut t| t.update(up, down))
        .unwrap_or(Value::Null);
    (Some(rows.len()), traffic)
}

pub(super) fn row_total(row: &Value) -> u128 {
    // Called only after validation. u128 avoids wrapping two u64 counters.
    u128::from(row["upload"].as_u64().expect("validated upload"))
        + u128::from(row["download"].as_u64().expect("validated download"))
}

/// Return at most `limit` largest validated connection rows without cloning
/// the full native payload. The original position breaks byte-count ties,
/// preserving the prior stable sort even when selection crosses the limit.
pub(super) fn top_connections(rows: &[Value], limit: usize) -> Vec<&Value> {
    if limit == 0 { return Vec::new(); }
    let mut ranked: Vec<_> = rows.iter().enumerate()
        .map(|(index,row)| (std::cmp::Reverse(row_total(row)), index, row)).collect();
    let key = |item: &(std::cmp::Reverse<u128>,usize,&Value)| (item.0,item.1);
    if ranked.len() > limit {
        ranked.select_nth_unstable_by_key(limit,key);
        ranked.truncate(limit);
    }
    ranked.sort_unstable_by_key(key);
    ranked.into_iter().map(|(_,_,row)|row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn absent_or_malformed_telemetry_never_claims_zero_or_cached_values() {
        let tracker = Mutex::new(TrafficTracker::default());
        let valid = serde_json::json!({"uploadTotal":91,"downloadTotal":45,"connections":[]});
        let (count, traffic) = state_traffic(Some(&valid), &tracker);
        assert_eq!(count, Some(0));
        assert_eq!(traffic["upload_total"], 91);
        assert!(traffic["up_bps"].is_null());
        for invalid in [
            None,
            Some(serde_json::json!({"connections":[]})),
            Some(serde_json::json!({"uploadTotal":0,"downloadTotal":0,"connections":null})),
            Some(serde_json::json!({"uploadTotal":-1,"downloadTotal":0,"connections":[]})),
            Some(serde_json::json!({"uploadTotal":0,"downloadTotal":0,"connections":[null]})),
            Some(
                serde_json::json!({"uploadTotal":0,"downloadTotal":0,"connections":[{"upload":0}]}),
            ),
        ] {
            let (count, traffic) = state_traffic(invalid.as_ref(), &tracker);
            assert_eq!(count, None);
            assert!(traffic.is_null());
        }
        assert_eq!(tracker.lock().unwrap().snapshot_json()["upload_total"], 91);
        let zero = serde_json::json!({"uploadTotal":0,"downloadTotal":0,"connections":[]});
        let (count, traffic) = state_traffic(Some(&zero), &tracker);
        assert_eq!(count, Some(0));
        assert_eq!(traffic["upload_total"], 0);
        assert!(traffic["up_bps"].is_null());
    }

    #[test]
    fn rate_requires_two_samples_and_rebaseline_does_not_fake_zero() {
        let mut t = TrafficTracker::default();
        let now = Instant::now();
        assert!(t.update_at(100, 20, now)["up_bps"].is_null());
        assert_eq!(
            t.update_at(100, 20, now + Duration::from_secs(1))["up_bps"],
            0
        );
        assert_eq!(
            t.update_at(200, 70, now + Duration::from_secs(2))["up_bps"],
            100
        );
        assert!(t.update_at(0, 0, now + Duration::from_secs(3))["up_bps"].is_null());
    }

    #[test]
    fn top_connections_matches_stable_full_sort_without_cloning() {
        let rows: Vec<_>=(0..4096).map(|i| {
            let bytes=if i%17==0 {u64::MAX} else {((i*19)%71) as u64};
            serde_json::json!({"id":i,"upload":bytes,"download":bytes})
        }).collect();
        let mut reference:Vec<_>=rows.iter().collect();
        reference.sort_by_key(|row|std::cmp::Reverse(row_total(row)));
        for limit in [0,1,20,200,4096,8192] {
            let actual=top_connections(&rows,limit);
            assert_eq!(actual,reference[..limit.min(rows.len())]);
            for row in actual {
                let idx=row["id"].as_u64().unwrap() as usize;
                assert!(std::ptr::eq(row,&rows[idx]));
            }
        }
        assert!(top_connections(&[],200).is_empty());
    }

    #[test]
    fn connection_counter_sort_does_not_wrap() {
        let good = serde_json::json!({"uploadTotal":u64::MAX,"downloadTotal":u64::MAX,
            "connections":[{"upload":1,"download":1},{"upload":u64::MAX,"download":u64::MAX}]});
        let (_, _, rows) = parse_connections(&good).unwrap();
        assert!(row_total(&rows[1]) > row_total(&rows[0]));
        assert_eq!(row_total(&rows[1]), 2 * u128::from(u64::MAX));
    }
}
