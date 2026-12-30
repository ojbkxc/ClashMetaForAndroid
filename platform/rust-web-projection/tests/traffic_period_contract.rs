use lxseek_rust_control::{Counter, ProfileId};
use lxseek_rust_web_projection::{traffic_periods::*, ProjectionError, ReviewedRankLabel};

fn stamp(profile: u8, epoch: u8, revision: u64) -> HistoryStamp {
    HistoryStamp {
        engine: HistoryEngine::Rust,
        profile: ProfileId::new([profile; 16]).unwrap(),
        epoch: DataEpoch::new([epoch; 16]).unwrap(),
        revision: Counter(revision),
    }
}
fn zone() -> CalendarBasis {
    CalendarBasis::from_host_zone("Asia/Shanghai").unwrap()
}
fn day(year: u16, month: u8, date: u8) -> Day {
    Day::new(year, month, date).unwrap()
}
fn label(text: &str) -> ReviewedRankLabel {
    ReviewedRankLabel::from_host_reviewed(text).unwrap()
}
fn row(key: BucketKey, upload: u64, download: u64) -> DayRow {
    DayRow {
        key,
        bytes: Bytes::new(upload, download),
    }
}
fn named(name: &str, upload: u64, download: u64) -> DayRow {
    row(BucketKey::Named(label(name)), upload, download)
}
fn bucket(day: Day, upload: u64, download: u64) -> DayBucket {
    DayBucket {
        day,
        total: Bytes::new(upload, download),
        applications: vec![named("Sample App", upload, download)],
        websites: vec![row(BucketKey::Unknown, upload, download)],
        nodes: vec![named("Sample Node", upload, download)],
    }
}
fn window(days: Vec<DayBucket>) -> DurableWindow {
    DurableWindow {
        stamp: stamp(1, 2, 7),
        basis: zone(),
        as_of: day(2028, 3, 1),
        as_of_millis: Counter(1_835_481_600_000),
        has_ever_recorded: !days.is_empty(),
        days,
    }
}
fn view(w: &DurableWindow) -> PeriodViews {
    project(w.stamp, &w.basis, w.as_of, w).ok().unwrap()
}
fn verify_dimension(rank: &DimensionRanking, total: Bytes) {
    let (mut u, mut d) = (
        rank.unknown.upload.0 + rank.other.upload.0,
        rank.unknown.download.0 + rank.other.download.0,
    );
    for named in &rank.named {
        u += named.bytes.upload.0;
        d += named.bytes.download.0;
    }
    assert_eq!(Bytes::new(u, d), total);
}
fn assert_project_error(w: &DurableWindow, err: ProjectionError) {
    assert_eq!(project(w.stamp, &w.basis, w.as_of, w).err(), Some(err));
}

#[test]
fn gregorian_leap_year_and_year_boundary() {
    assert!(Day::new(2028, 2, 29).is_ok());
    assert!(Day::new(2100, 2, 29).is_err());
    assert!(Day::new(2000, 2, 29).is_ok());
    assert!(Day::new(2028, 4, 31).is_err());
    assert!(Day::new(0, 1, 1).is_err());
    assert!(Day::new(2028, 13, 1).is_err());
    assert_eq!(
        DayRange::for_period(day(2028, 3, 1), Period::LastMonth).unwrap(),
        DayRange {
            start: day(2028, 2, 1),
            end_inclusive: day(2028, 2, 29)
        }
    );
    assert_eq!(
        DayRange::for_period(day(2029, 1, 8), Period::LastMonth).unwrap(),
        DayRange {
            start: day(2028, 12, 1),
            end_inclusive: day(2028, 12, 31)
        }
    );
    assert!(DayRange::for_period(day(1970, 1, 1), Period::LastMonth).is_err());
}

#[test]
fn dates_select_exactly_and_totals_do_not_double_count_dimensions() {
    let mut w = window(vec![
        bucket(day(2028, 2, 29), 33, 38),
        bucket(day(2028, 3, 1), 11, 13),
        bucket(day(2028, 3, 2), 3, 9),
    ]);
    w.as_of = day(2028, 3, 2);
    let v = view(&w);
    assert_eq!(v.periods()[0].total, Bytes::new(3, 9));
    assert_eq!(v.periods()[1].total, Bytes::new(14, 22));
    assert_eq!(v.periods()[2].total, Bytes::new(33, 38));
    for p in v.periods() {
        assert_eq!(p.coverage, ObservationCoverage::ObservedPartial);
        verify_dimension(&p.applications, p.total);
        verify_dimension(&p.websites, p.total);
        verify_dimension(&p.nodes, p.total);
    }
    assert_eq!(v.periods()[1].applications.named.len(), 1);
    assert_eq!(v.periods()[1].websites.unknown, Bytes::new(14, 22));
}

#[test]
fn empty_first_use_is_not_exact_zero_traffic() {
    let w = window(vec![]);
    let v = view(&w);
    assert!(!v.has_observed_traffic());
    assert!(v
        .periods()
        .iter()
        .all(|p| p.coverage == ObservationCoverage::NoObservedBytes));
}

#[test]
fn stale_cross_profile_epoch_revision_zone_or_clock_never_publishes() {
    let w = window(vec![]);
    let assert_stale = |s, basis, today| {
        assert_eq!(
            project(s, basis, today, &w).err(),
            Some(ProjectionError::Stale)
        );
    };
    assert_stale(stamp(3, 2, 7), &w.basis, w.as_of);
    assert_stale(
        HistoryStamp {
            engine: HistoryEngine::Go,
            ..w.stamp
        },
        &w.basis,
        w.as_of,
    );
    assert_stale(stamp(1, 3, 7), &w.basis, w.as_of);
    assert_stale(stamp(1, 2, 6), &w.basis, w.as_of);
    assert_stale(stamp(1, 2, 8), &w.basis, w.as_of);
    let changed_basis = CalendarBasis::from_host_zone("UTC").unwrap();
    assert_stale(w.stamp, &changed_basis, w.as_of);
    assert_stale(w.stamp, &w.basis, day(2028, 3, 2));
}

#[test]
fn reject_future_duplicate_or_outside_window_days_without_silent_discard() {
    for d in [day(2028, 1, 31), day(2028, 3, 2)] {
        assert_project_error(&window(vec![bucket(d, 3, 5)]), ProjectionError::InvalidData);
    }
    assert_project_error(
        &window(vec![
            bucket(day(2028, 3, 1), 1, 2),
            bucket(day(2028, 3, 1), 3, 4),
        ]),
        ProjectionError::InvalidData,
    );
    let mut w = window((0..=62).map(|_| bucket(day(2028, 3, 1), 1, 2)).collect());
    assert_project_error(&w, ProjectionError::Capacity);
    w.days.clear();
    w.stamp.revision = Counter(0);
    assert_project_error(&w, ProjectionError::Stale);
}

#[test]
fn missing_bytes_or_duplicate_labels_rejected() {
    let mut b = bucket(day(2028, 3, 1), 3, 4);
    b.websites.clear();
    assert_project_error(&window(vec![b]), ProjectionError::InvalidData);
    let mut b = bucket(day(2028, 3, 1), 3, 4);
    b.nodes = vec![named("Node", 1, 2), named("Node", 2, 2)];
    assert_project_error(&window(vec![b]), ProjectionError::InvalidData);
    let mut b = bucket(day(2028, 3, 1), 3, 4);
    b.websites = vec![row(BucketKey::Unknown, 0, 0), row(BucketKey::Unknown, 3, 4)];
    assert_project_error(&window(vec![b]), ProjectionError::InvalidData);
}

#[test]
fn top_named_rows_keep_unknown_other_and_omitted_bytes() {
    let mut b = bucket(day(2028, 3, 1), 47, 71);
    b.applications = (0..32)
        .map(|i| named(&format!("Fixture {i:02}"), 1, 2))
        .collect();
    b.applications.push(row(BucketKey::Unknown, 5, 3));
    b.applications.push(row(BucketKey::Other, 10, 4));
    let v = view(&window(vec![b]));
    let r = &v.periods()[0].applications;
    assert_eq!(r.named.len(), 18);
    assert_eq!(r.unknown, Bytes::new(5, 3));
    assert_eq!(r.other, Bytes::new(24, 32));
    verify_dimension(r, Bytes::new(47, 71));
    assert_eq!(
        serde_json::to_value(&r.named[0]).unwrap()["name"],
        "Fixture 00"
    );
}

#[test]
fn utf8_ties_are_deterministic_not_platform_utf16_order() {
    let mut b = bucket(day(2028, 3, 1), 4, 2);
    // U+E000 precedes U+10000 in UTF-8/scalar order, not UTF-16.
    b.applications = vec![named("𐀀", 2, 1), named("", 2, 1)];
    let v = view(&window(vec![b]));
    assert_eq!(
        serde_json::to_value(&v.periods()[0].applications.named[0]).unwrap()["name"],
        ""
    );
}

#[test]
fn bounded_cardinality_labels_and_counter_overflow_are_rejected() {
    let mut b = bucket(day(2028, 3, 1), 33, 0);
    b.nodes = (0..33)
        .map(|i| named(&format!("Fixture {i:02}"), 1, 0))
        .collect();
    assert_project_error(&window(vec![b]), ProjectionError::Capacity);
    let mut b = bucket(day(2028, 3, 1), 1, 0);
    b.nodes = vec![named(&"界".repeat(90), 1, 0)];
    assert_project_error(&window(vec![b]), ProjectionError::Capacity);
    let mut w = window(vec![
        bucket(day(2028, 3, 1), MAX_HISTORY_COUNTER, 0),
        bucket(day(2028, 3, 2), 1, 0),
    ]);
    w.as_of = day(2028, 3, 2);
    assert_project_error(&w, ProjectionError::Capacity);
}

#[test]
fn exact_decimal_counter_and_private_stamp_not_serialized() {
    let w = window(vec![bucket(day(2028, 3, 1), MAX_HISTORY_COUNTER, 0)]);
    let v = view(&w);
    assert!(v.stamp() == w.stamp);
    let json = serde_json::to_value(&v).unwrap();
    assert_eq!(
        json["periods"][0]["total"]["upload"],
        MAX_HISTORY_COUNTER.to_string()
    );
    assert_eq!(json["periods"][0]["total"]["download"], "0");
    for hidden in ["stamp", "profile", "epoch", "revision"] {
        assert!(json.get(hidden).is_none());
    }
    for not_label in ["https://example.test/key", "192.0.2.1", "password=fixture"] {
        assert!(ReviewedRankLabel::from_host_reviewed(not_label).is_err());
    }
    for not_zone in [
        "",
        "/UTC",
        "Asia//Shanghai",
        "https://example.test",
        "Z?credential",
    ] {
        assert!(CalendarBasis::from_host_zone(not_zone).is_err());
    }
    assert!(DataEpoch::new([0; 16]).is_err());
}

#[test]
fn whole_ledger_clear_requires_exact_cas_readback_and_new_epoch() {
    let mut e = ClearExpectation {
        prior: stamp(1, 2, 7),
        next_epoch: DataEpoch::new([3; 16]).unwrap(),
        basis: zone(),
        prior_has_ever_recorded: true,
    };
    let mut r = WholeLedgerReadback {
        stamp: stamp(1, 3, 8),
        retained_days: 0,
        retained_rows: 0,
        basis: zone(),
        has_ever_recorded: true,
    };
    let receipt = verify_clear(&e, &r).ok().unwrap();
    assert!(receipt.previous() == e.prior && receipt.current() == r.stamp);
    for invalid in [
        stamp(9, 3, 8),
        stamp(1, 2, 8),
        stamp(1, 3, 7),
        stamp(1, 3, 9),
    ] {
        r.stamp = invalid;
        assert_eq!(verify_clear(&e, &r).err(), Some(ProjectionError::Stale));
    }
    r.stamp = HistoryStamp {
        engine: HistoryEngine::Go,
        ..stamp(1, 3, 8)
    };
    assert!(verify_clear(&e, &r).is_err());
    r.stamp = stamp(1, 3, 8);
    r.basis = CalendarBasis::from_host_zone("UTC").unwrap();
    assert!(verify_clear(&e, &r).is_err());
    r.basis = zone();
    // Any leftover rows, including stale out-of-window buckets, prevent a receipt.
    r.retained_days = 1;
    assert!(verify_clear(&e, &r).is_err());
    r.retained_days = 0;
    r.retained_rows = 1;
    assert!(verify_clear(&e, &r).is_err());
    r.retained_rows = 0;
    r.has_ever_recorded = false;
    assert!(verify_clear(&e, &r).is_err());
    r.has_ever_recorded = true;
    e.next_epoch = e.prior.epoch;
    r.stamp.epoch = e.prior.epoch;
    assert!(verify_clear(&e, &r).is_err());
    e.prior.revision = Counter(MAX_HISTORY_COUNTER);
    assert!(verify_clear(&e, &r).is_err());
}

#[test]
fn full_62_day_window_no_silent_pruning_or_per_dimension_sum() {
    let mut days = Vec::new();
    for month in [7, 8] {
        for d in 1..=31 {
            days.push(bucket(day(2028, month, d), 2, 3));
        }
    }
    let w = DurableWindow {
        as_of: day(2028, 8, 31),
        ..window(days)
    };
    let v = view(&w);
    assert_eq!(v.periods()[0].total, Bytes::new(2, 3));
    assert_eq!(v.periods()[1].total, Bytes::new(62, 93));
    assert_eq!(v.periods()[2].total, Bytes::new(62, 93));
}

#[test]
fn history_card_marker_survives_clear_and_rollover_but_first_use_is_hidden() {
    let mut w = window(vec![]);
    assert!(!view(&w).has_ever_recorded());
    w.has_ever_recorded = true;
    assert!(view(&w).has_ever_recorded());
    assert!(!view(&w).has_observed_traffic());
    w.days.push(bucket(w.as_of, 1, 1));
    w.has_ever_recorded = false;
    assert_project_error(&w, ProjectionError::InvalidData);
}

fn read_fixture() -> ReadAll {
    let today = day(2028, 3, 2);
    let make_rank = |u, d| DimensionRanking {
        named: vec![NamedRank {
            name: label("Fixture"),
            bytes: Bytes::new(u, d),
        }],
        unknown: Bytes::default(),
        other: Bytes::default(),
    };
    let make_period = |p, u, d| PeriodView {
        period: p,
        range: DayRange::for_period(today, p).unwrap(),
        total: Bytes::new(u, d),
        coverage: ObservationCoverage::ObservedPartial,
        applications: make_rank(u, d),
        websites: make_rank(u, d),
        nodes: make_rank(u, d),
    };
    ReadAll {
        stamp: stamp(1, 2, MAX_HISTORY_COUNTER),
        basis: zone(),
        as_of: today,
        as_of_millis: Counter(1_835_568_000_000),
        has_ever_recorded: true,
        partial: true,
        periods: [
            make_period(Period::Today, 5, 6),
            make_period(Period::ThisMonth, 11, 12),
            make_period(Period::LastMonth, 7, 8),
        ],
    }
}
fn validate(read: ReadAll) -> Result<PeriodViews, ProjectionError> {
    from_host_read_all(read.stamp, &read.basis.clone(), read.as_of, read)
}

#[test]
fn immutable_real_read_all_shape_validates_without_reaggregation() {
    let read = read_fixture();
    let expected = read.stamp;
    let value = validate(read).unwrap();
    assert!(value.stamp() == expected);
    assert!(value.calendar() == &zone());
    assert_eq!(value.as_of().key(), 20280302);
    assert_eq!(value.as_of_millis(), Counter(1_835_568_000_000));
    assert_eq!(Day::from_key(20280229).unwrap(), day(2028, 2, 29));
    assert!(Day::from_key(20270229).is_err());
    assert!(Day::from_key(u32::MAX).is_err());
    assert_eq!(value.periods()[1].total, Bytes::new(11, 12));
}

#[test]
fn read_all_rejects_false_complete_missing_duplicate_and_period_mismatch() {
    let mut r = read_fixture();
    r.partial = false;
    assert_eq!(validate(r).err(), Some(ProjectionError::InvalidData));
    let mut r = read_fixture();
    r.periods.swap(0, 1);
    assert_eq!(validate(r).err(), Some(ProjectionError::InvalidData));
    let mut r = read_fixture();
    r.periods[2].range.start = day(2028, 2, 2);
    assert_eq!(validate(r).err(), Some(ProjectionError::InvalidData));
    let mut r = read_fixture();
    r.periods[0].nodes.named.clear();
    assert_eq!(validate(r).err(), Some(ProjectionError::InvalidData));
    let mut r = read_fixture();
    r.periods[0].coverage = ObservationCoverage::NoObservedBytes;
    assert_eq!(validate(r).err(), Some(ProjectionError::InvalidData));
    let mut r = read_fixture();
    r.has_ever_recorded = false;
    assert_eq!(validate(r).err(), Some(ProjectionError::InvalidData));
    let mut r = read_fixture();
    r.periods[0].total = r.periods[1].total;
    r.periods[1].total = Bytes::new(1, 1);
    for p in &mut r.periods[..2] {
        p.applications.named[0].bytes = p.total;
        p.websites.named[0].bytes = p.total;
        p.nodes.named[0].bytes = p.total;
    }
    assert_eq!(validate(r).err(), Some(ProjectionError::InvalidData));
}
#[test]
fn read_all_rank_exact_order_and_conservation_and_range() {
    let mut r = read_fixture();
    r.periods[0].applications.named = vec![
        NamedRank {
            name: label("A"),
            bytes: Bytes::new(1, 1),
        },
        NamedRank {
            name: label("B"),
            bytes: Bytes::new(4, 5),
        },
    ];
    assert_eq!(validate(r).err(), Some(ProjectionError::InvalidData));
    let mut r = read_fixture();
    r.periods[0].applications.named = vec![
        NamedRank {
            name: label("A"),
            bytes: Bytes::new(4, 5),
        },
        NamedRank {
            name: label("A"),
            bytes: Bytes::new(1, 1),
        },
    ];
    assert_eq!(validate(r).err(), Some(ProjectionError::InvalidData));
    let mut r = read_fixture();
    r.periods[0].nodes.other = Bytes::new(MAX_HISTORY_COUNTER, 1);
    assert_eq!(validate(r).err(), Some(ProjectionError::Capacity));
    let mut r = read_fixture();
    r.stamp.revision = Counter(MAX_HISTORY_COUNTER + 1);
    assert_eq!(validate(r).err(), Some(ProjectionError::Stale));
    let mut r = read_fixture();
    r.as_of_millis = Counter(MAX_HISTORY_COUNTER + 1);
    assert_eq!(validate(r).err(), Some(ProjectionError::Stale));
    let w = window(vec![bucket(day(2028, 3, 1), MAX_HISTORY_COUNTER + 1, 0)]);
    assert_project_error(&w, ProjectionError::Capacity);
    let w = window(vec![bucket(day(2028, 3, 1), MAX_HISTORY_COUNTER, 1)]);
    assert_project_error(&w, ProjectionError::Capacity);
}

// This fixture was emitted by tests/fixtures/TrafficHistoryInterop.kt compiled
// with the actual Android TrafficHistoryStore and ConnectionScope sources.
// Parse only that synthetic artifact; this is NOT a production transport.
fn android_golden() -> Vec<ReadAll> {
    fn period(v: &str) -> Period {
        match v {
            "TODAY" => Period::Today,
            "THIS_MONTH" => Period::ThisMonth,
            "LAST_MONTH" => Period::LastMonth,
            _ => panic!("unexpected fixture period"),
        }
    }
    fn empty_rank() -> DimensionRanking {
        DimensionRanking {
            named: vec![],
            unknown: Bytes::default(),
            other: Bytes::default(),
        }
    }
    let mut lines = include_str!("fixtures/traffic_history_android_read_all.tsv").lines();
    let mut ledgers = Vec::new();
    let mut profile = [0; 16];
    profile[15] = 1;
    while let Some(header) = lines.next() {
        let h: Vec<_> = header.split('\t').collect();
        assert_eq!(h.len(), 11);
        assert_eq!(h[0], "LEDGER");
        let engine = match h[2] {
            "RUST" => HistoryEngine::Rust,
            "GO" => HistoryEngine::Go,
            _ => panic!("unexpected engine"),
        };
        assert_eq!(h[3], "00000000-0000-0000-0000-000000000001");
        let epoch = match h[1] {
            "before" => {
                assert_eq!(h[4], "E1");
                1
            }
            "cleared" => {
                assert_eq!(h[4], "E2");
                2
            }
            "dst" => {
                assert_eq!(h[4], "E3");
                3
            }
            _ => panic!("unexpected fixture ledger"),
        };
        let stamp = HistoryStamp {
            engine,
            profile: ProfileId::new(profile).unwrap(),
            epoch: DataEpoch::new([epoch; 16]).unwrap(),
            revision: Counter(h[5].parse().unwrap()),
        };
        let basis = CalendarBasis::from_host_zone(h[6]).unwrap();
        let as_of_millis = Counter(h[7].parse().unwrap());
        let as_of = Day::from_key(h[8].parse().unwrap()).unwrap();
        let mut periods: Vec<PeriodView> = Vec::new();
        for line in lines.by_ref() {
            let f: Vec<_> = line.split('\t').collect();
            match f[0] {
                "END" => {
                    assert_eq!(f.len(), 1);
                    break;
                }
                "PERIOD" => {
                    assert_eq!(f.len(), 6);
                    let total = Bytes::new(f[4].parse().unwrap(), f[5].parse().unwrap());
                    periods.push(PeriodView {
                        period: period(f[1]),
                        range: DayRange {
                            start: Day::from_key(f[2].parse().unwrap()).unwrap(),
                            end_inclusive: Day::from_key(f[3].parse().unwrap()).unwrap(),
                        },
                        total,
                        coverage: if total == Bytes::default() {
                            ObservationCoverage::NoObservedBytes
                        } else {
                            ObservationCoverage::ObservedPartial
                        },
                        applications: empty_rank(),
                        websites: empty_rank(),
                        nodes: empty_rank(),
                    });
                }
                "ROW" => {
                    assert_eq!(f.len(), 6);
                    let p = periods.last_mut().unwrap();
                    let rank = match f[1] {
                        "APPLICATION" => &mut p.applications,
                        "WEBSITE" => &mut p.websites,
                        "NODE" => &mut p.nodes,
                        _ => panic!("unexpected fixture dimension"),
                    };
                    let bytes = Bytes::new(f[4].parse().unwrap(), f[5].parse().unwrap());
                    match f[2] {
                        "NAMED" => {
                            // Actual Go producer asserted this exact existing
                            // catalogue ID using PurposeDomainCatalog. Only
                            // the known fixture alias (LocalPurposeKind.OpenAI)
                            // crosses the reviewed display boundary. The raw
                            // ID itself must remain rejected by that type.
                            let display = if engine == HistoryEngine::Go && f[1] == "WEBSITE" {
                                assert_eq!(f[3], "service:openai");
                                assert!(ReviewedRankLabel::from_host_reviewed(f[3]).is_err());
                                "OpenAI"
                            } else {
                                f[3]
                            };
                            rank.named.push(NamedRank {
                                name: label(display),
                                bytes,
                            });
                        }
                        "UNKNOWN" => {
                            assert_eq!(rank.unknown, Bytes::default());
                            assert!(f[3].is_empty());
                            rank.unknown = bytes;
                        }
                        "OTHER" => {
                            assert_eq!(rank.other, Bytes::default());
                            assert!(f[3].is_empty());
                            rank.other = bytes;
                        }
                        _ => panic!("unexpected fixture rank kind"),
                    }
                }
                _ => panic!("unexpected fixture row"),
            }
        }
        assert_eq!(periods.len(), 3);
        ledgers.push(ReadAll {
            stamp,
            basis,
            as_of,
            as_of_millis,
            has_ever_recorded: h[9].parse().unwrap(),
            partial: h[10].parse().unwrap(),
            periods: periods.try_into().ok().unwrap(),
        });
    }
    ledgers
}

fn synthetic_android_sources() -> Vec<DayBucket> {
    let make_rows = |items: &[(usize, u64, u64, Option<&str>)], dim: usize| {
        items
            .iter()
            .map(|(id, u, d, node)| {
                let name = match dim {
                    0 => format!("com.example.fixture{id:02}"),
                    1 => format!("fixture{id:02}.invalid"),
                    2 => node
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("Fixture {id:02}")),
                    _ => unreachable!(),
                };
                named(&name, *u, *d)
            })
            .collect::<Vec<_>>()
    };
    let before_items = [(0, 11, 12, None)];
    let march1_items = [
        (0, 7, 8, None),
        (40, 2, 1, Some("")),
        (41, 2, 1, Some("𐀀")),
    ];
    let march2_named: Vec<_> = (0..32).map(|i| (i, 1, 2, None)).collect();
    let march2_rows = |dim| {
        let mut rows = make_rows(&march2_named, dim);
        rows.push(row(BucketKey::Unknown, 5, 6));
        rows.push(row(BucketKey::Other, 3, 6));
        rows
    };
    vec![
        DayBucket {
            day: day(2028, 2, 29),
            total: Bytes::new(11, 12),
            applications: make_rows(&before_items, 0),
            websites: make_rows(&before_items, 1),
            nodes: make_rows(&before_items, 2),
        },
        DayBucket {
            day: day(2028, 3, 1),
            total: Bytes::new(11, 10),
            applications: make_rows(&march1_items, 0),
            websites: make_rows(&march1_items, 1),
            nodes: make_rows(&march1_items, 2),
        },
        DayBucket {
            day: day(2028, 3, 2),
            total: Bytes::new(40, 76),
            applications: march2_rows(0),
            websites: march2_rows(1),
            nodes: march2_rows(2),
        },
    ]
}

#[test]
fn actual_android_store_read_all_goldens_match_shared_rust_projection_and_clear() {
    let mut items = android_golden();
    assert_eq!(items.len(), 3);
    let dst = items.pop().unwrap();
    assert!(dst.stamp.engine == HistoryEngine::Go);
    let cleared = items.pop().unwrap();
    let before = items.pop().unwrap();
    // Same profile UUID, separate engine and timezone. Actual Kotlin JVM
    // calendar assigned both sides of the spring transition to March 12.
    assert!(dst.stamp.profile == before.stamp.profile && dst.stamp != before.stamp);
    assert_eq!(dst.as_of, day(2028, 3, 12));
    assert_eq!(dst.periods[0].total, Bytes::new(12, 14));
    assert_eq!(dst.periods[1].total, Bytes::new(15, 18));
    assert_eq!(dst.periods[2].total, Bytes::default());
    assert_eq!(dst.periods[0].websites.named[0].bytes, Bytes::new(5, 6));
    assert_eq!(dst.periods[0].websites.unknown, Bytes::new(7, 8));
    assert_eq!(dst.periods[1].websites.unknown, Bytes::new(7, 8));
    assert_eq!(
        serde_json::to_value(&dst.periods[0].websites.named[0].name).unwrap(),
        "OpenAI"
    );
    let dst_bucket = |day, up, down, site_up, site_down| {
        let mut websites = vec![named("OpenAI", site_up, site_down)];
        if up > site_up || down > site_down {
            websites.push(row(BucketKey::Unknown, up - site_up, down - site_down));
        }
        DayBucket {
            day,
            total: Bytes::new(up, down),
            applications: vec![named("com.example.fixture00", up, down)],
            websites,
            nodes: vec![named("Fixture 00", up, down)],
        }
    };
    let dst_source = DurableWindow {
        stamp: dst.stamp,
        basis: dst.basis.clone(),
        as_of: dst.as_of,
        as_of_millis: dst.as_of_millis,
        has_ever_recorded: dst.has_ever_recorded,
        days: vec![
            dst_bucket(day(2028, 3, 11), 3, 4, 3, 4),
            dst_bucket(day(2028, 3, 12), 12, 14, 5, 6),
        ],
    };
    let dst_view = from_host_read_all(dst.stamp, &dst.basis.clone(), dst.as_of, dst).unwrap();
    let display_json = serde_json::to_string(&dst_view).unwrap();
    assert!(!display_json.contains("service:openai"));
    assert!(display_json.contains("OpenAI"));
    assert_eq!(
        serde_json::to_value(dst_view).unwrap(),
        serde_json::to_value(view(&dst_source)).unwrap()
    );

    assert_eq!(before.periods[0].total, Bytes::new(40, 76));
    assert_eq!(before.periods[1].total, Bytes::new(51, 86));
    assert_eq!(before.periods[2].total, Bytes::new(11, 12));
    assert_eq!(before.stamp.revision, Counter(3));
    assert_eq!(cleared.stamp.revision, Counter(4));
    let expected = ClearExpectation {
        prior: before.stamp,
        next_epoch: cleared.stamp.epoch,
        basis: before.basis.clone(),
        prior_has_ever_recorded: before.has_ever_recorded,
    };
    // The actual Kotlin producer only emits "cleared" after the authority's
    // whole-ledger readback guard. The test does not infer that from a UI zero.
    let confirmed = WholeLedgerReadback {
        stamp: cleared.stamp,
        retained_days: 0,
        retained_rows: 0,
        basis: cleared.basis.clone(),
        has_ever_recorded: cleared.has_ever_recorded,
    };
    assert!(verify_clear(&expected, &confirmed).is_ok());
    let source = DurableWindow {
        stamp: before.stamp,
        basis: before.basis.clone(),
        as_of: before.as_of,
        as_of_millis: before.as_of_millis,
        has_ever_recorded: before.has_ever_recorded,
        days: synthetic_android_sources(),
    };
    let actual =
        from_host_read_all(before.stamp, &before.basis.clone(), before.as_of, before).unwrap();
    let computed = view(&source);
    assert_eq!(
        serde_json::to_value(&actual).unwrap(),
        serde_json::to_value(&computed).unwrap()
    );

    let zero = from_host_read_all(
        cleared.stamp,
        &cleared.basis.clone(),
        cleared.as_of,
        cleared,
    )
    .unwrap();
    assert!(zero.has_ever_recorded() && !zero.has_observed_traffic());
    let empty = DurableWindow {
        stamp: zero.stamp(),
        basis: zero.calendar().clone(),
        as_of: zero.as_of(),
        as_of_millis: zero.as_of_millis(),
        has_ever_recorded: true,
        days: vec![],
    };
    assert_eq!(
        serde_json::to_value(zero).unwrap(),
        serde_json::to_value(view(&empty)).unwrap()
    );
}
