//! Optional low-frequency advice candidate. Not routing authority or a WASM ABI.
//! Only reviewed, invocation-local, comparable summary records from the host.
//! No IO, network probing, allocation, route mutation or auto-select capability.
#![no_std]
use core::cmp::Ordering;
pub const MAX_ROWS: usize = 128;
pub const MIN_ATTEMPTS: u16 = 5;
pub const MIN_SUCCESSES: u16 = 3;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReviewedRow {
    pub id: u16,
    pub cohort: u64,
    pub fresh: bool,
    pub target_available: Option<bool>,
    pub attempts: u16,
    pub failures: u16,
    pub loss_ppm: Option<u32>,
    pub jitter_ms: Option<u32>,
    pub median_latency_ms: Option<u32>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exclusion {
    WrongContext,
    Stale,
    TargetUnknown,
    TargetUnavailable,
    InsufficientSamples,
    IncompleteMetrics,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputError {
    TooMany,
    InvalidContext,
    Malformed,
    Duplicate,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quality {
    pub attempts: u16,
    pub failures: u16,
    pub loss_ppm: u32,
    pub jitter_ms: u32,
    pub median_latency_ms: u32,
}
impl Quality {
    fn compare(self, other: Self) -> Ordering {
        (u32::from(self.failures) * u32::from(other.attempts))
            .cmp(&(u32::from(other.failures) * u32::from(self.attempts)))
            .then_with(|| self.loss_ppm.cmp(&other.loss_ppm))
            .then_with(|| self.jitter_ms.cmp(&other.jitter_ms))
            .then_with(|| self.median_latency_ms.cmp(&other.median_latency_ms))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultRow {
    Excluded { id: u16, reason: Exclusion },
    Candidate { id: u16, quality: Quality },
}
const EMPTY: ResultRow = ResultRow::Excluded {
    id: 0,
    reason: Exclusion::WrongContext,
};
pub struct Advice {
    rows: [ResultRow; MAX_ROWS],
    len: usize,
    leaders: [u16; MAX_ROWS],
    leader_len: usize,
}
impl Advice {
    pub fn rows(&self) -> &[ResultRow] {
        &self.rows[..self.len]
    }
    pub fn leaders(&self) -> &[u16] {
        &self.leaders[..self.leader_len]
    }
}
fn evaluate(row: ReviewedRow, cohort: u64) -> ResultRow {
    let excluded = |reason| ResultRow::Excluded { id: row.id, reason };
    if row.cohort != cohort {
        return excluded(Exclusion::WrongContext);
    }
    if !row.fresh {
        return excluded(Exclusion::Stale);
    }
    match row.target_available {
        None => return excluded(Exclusion::TargetUnknown),
        Some(false) => return excluded(Exclusion::TargetUnavailable),
        Some(true) => {}
    }
    if row.attempts < MIN_ATTEMPTS || row.attempts - row.failures < MIN_SUCCESSES {
        return excluded(Exclusion::InsufficientSamples);
    }
    let (Some(loss_ppm), Some(jitter_ms), Some(median_latency_ms)) =
        (row.loss_ppm, row.jitter_ms, row.median_latency_ms)
    else {
        return excluded(Exclusion::IncompleteMetrics);
    };
    ResultRow::Candidate {
        id: row.id,
        quality: Quality {
            attempts: row.attempts,
            failures: row.failures,
            loss_ppm,
            jitter_ms,
            median_latency_ms,
        },
    }
}
/// Cohort is host-verified same target, owner/profile/generation, observation
/// method and time window. Freshness and anonymized IDs are host facts, not
/// derived from the data by this candidate. Sample count is a quality gate,
/// not statistical confidence. Ties remain equal; ID sort is display only.
pub fn recommend(cohort: u64, rows: &[ReviewedRow]) -> Result<Advice, InputError> {
    if cohort == 0 {
        return Err(InputError::InvalidContext);
    }
    if rows.len() > MAX_ROWS {
        return Err(InputError::TooMany);
    }
    let mut seen = [0u64; 1024];
    let mut out = Advice {
        rows: [EMPTY; MAX_ROWS],
        len: rows.len(),
        leaders: [0; MAX_ROWS],
        leader_len: 0,
    };
    let mut best: Option<Quality> = None;
    for (i, &r) in rows.iter().enumerate() {
        if r.id == 0 || r.failures > r.attempts || r.loss_ppm.is_some_and(|loss| loss > 1_000_000) {
            return Err(InputError::Malformed);
        }
        let slot = &mut seen[usize::from(r.id >> 6)];
        let bit = 1u64 << (r.id & 63);
        if *slot & bit != 0 {
            return Err(InputError::Duplicate);
        }
        *slot |= bit;
        let result = evaluate(r, cohort);
        out.rows[i] = result;
        if let ResultRow::Candidate { id, quality } = result {
            match best.map(|b| quality.compare(b)) {
                None | Some(Ordering::Less) => {
                    best = Some(quality);
                    out.leader_len = 1;
                    out.leaders[0] = id;
                }
                Some(Ordering::Equal) => {
                    out.leaders[out.leader_len] = id;
                    out.leader_len += 1;
                }
                Some(Ordering::Greater) => {}
            }
        }
    }
    out.leaders[..out.leader_len].sort_unstable();
    Ok(out)
}
#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;
    fn row(id: u16) -> ReviewedRow {
        ReviewedRow {
            id,
            cohort: 7,
            fresh: true,
            target_available: Some(true),
            attempts: 10,
            failures: 0,
            loss_ppm: Some(0),
            jitter_ms: Some(8),
            median_latency_ms: Some(90),
        }
    }
    #[test]
    fn reliability_not_fastest() {
        let rows = [
            ReviewedRow {
                failures: 1,
                median_latency_ms: Some(1),
                ..row(1)
            },
            row(2),
            ReviewedRow {
                median_latency_ms: Some(20),
                ..row(3)
            },
        ];
        assert_eq!(recommend(7, &rows).unwrap().leaders(), &[3]);
    }
    #[test]
    fn ties_exact_fraction_and_unknowns() {
        let rows = [
            ReviewedRow {
                attempts: 10,
                failures: 1,
                ..row(2)
            },
            ReviewedRow {
                attempts: 20,
                failures: 2,
                ..row(1)
            },
            ReviewedRow {
                target_available: None,
                ..row(3)
            },
            ReviewedRow {
                fresh: false,
                ..row(4)
            },
            ReviewedRow {
                loss_ppm: None,
                ..row(5)
            },
            ReviewedRow {
                cohort: 8,
                ..row(6)
            },
            ReviewedRow {
                target_available: Some(false),
                ..row(7)
            },
            ReviewedRow {
                attempts: 4,
                ..row(8)
            },
        ];
        let a = recommend(7, &rows).unwrap();
        assert_eq!(a.leaders(), &[1, 2]);
        for (r, want) in a.rows()[2..].iter().zip([
            Exclusion::TargetUnknown,
            Exclusion::Stale,
            Exclusion::IncompleteMetrics,
            Exclusion::WrongContext,
            Exclusion::TargetUnavailable,
            Exclusion::InsufficientSamples,
        ]) {
            assert!(matches!(r,ResultRow::Excluded{reason,..} if *reason==want));
        }
    }
    #[test]
    fn empty_and_bounds() {
        assert!(recommend(7, &[]).unwrap().leaders().is_empty());
        let rows = (1..=128).map(row).collect::<Vec<_>>();
        assert_eq!(recommend(7, &rows).unwrap().leaders().len(), 128);
        assert!(matches!(
            recommend(7, &[row(1), row(1)]),
            Err(InputError::Duplicate)
        ));
        assert!(matches!(
            recommend(
                7,
                &[ReviewedRow {
                    loss_ppm: Some(1_000_001),
                    ..row(1)
                }]
            ),
            Err(InputError::Malformed)
        ));
        assert!(matches!(
            recommend(
                7,
                &[ReviewedRow {
                    attempts: 1,
                    failures: 2,
                    ..row(1)
                }]
            ),
            Err(InputError::Malformed)
        ));
        assert!(matches!(
            recommend(0, &[row(1)]),
            Err(InputError::InvalidContext)
        ));
        assert!(matches!(
            recommend(7, &[row(1); 129]),
            Err(InputError::TooMany)
        ));
    }
    #[test]
    fn loss_jitter_then_latency_and_large_rate_do_not_overflow() {
        let rows = [
            ReviewedRow {
                attempts: u16::MAX,
                failures: u16::MAX - 3,
                ..row(1)
            },
            ReviewedRow {
                attempts: u16::MAX,
                failures: u16::MAX - 4,
                loss_ppm: Some(20),
                ..row(2)
            },
            ReviewedRow {
                attempts: u16::MAX,
                failures: u16::MAX - 4,
                loss_ppm: Some(10),
                jitter_ms: Some(20),
                ..row(3)
            },
            ReviewedRow {
                attempts: u16::MAX,
                failures: u16::MAX - 4,
                loss_ppm: Some(10),
                jitter_ms: Some(10),
                median_latency_ms: Some(200),
                ..row(4)
            },
        ];
        assert_eq!(recommend(7, &rows).unwrap().leaders(), &[4]);
        let mut reverse = rows;
        reverse.reverse();
        assert_eq!(recommend(7, &reverse).unwrap().leaders(), &[4]);
    }
}

pub mod wire;
