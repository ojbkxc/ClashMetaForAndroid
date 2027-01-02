//! Parser-proven desktop fallback traffic-ledger override. Only the runtime
//! copy changes. No Android/Go configuration or other YAML fields are edited.
use crate::{tree, MAX_BYTES};
use granit_parser::{Event, Marker, Parser, ScalarStyle, StructureStyle};
use std::collections::BTreeSet;
use std::ops::Range;

const OFF: &str = "traffic-ledger: {enable: false, hosts: false, apps: false}\n";
const TUN_OFF: &str = "tun:\n  enable: false\n";
const TUN_ON: &str = "tun:\n  enable: true\n  stack: mixed\n  auto-route: true\n  auto-detect-interface: true\n  dns-hijack:\n    - any:53\n";
const TUN_DNS: &str = "dns:\n  enable: true\n  ipv6: false\n  enhanced-mode: fake-ip\n  fake-ip-range: 198.18.0.1/16\n  nameserver:\n    - 223.5.5.5\n    - 119.29.29.29\n    - https://dns.alidns.com/dns-query\n";

#[derive(Debug)]
struct LedgerEntry {
    bytes: Range<usize>,
    events: Range<usize>,
}

struct Analysis {
    first: usize,
    entry: Option<LedgerEntry>,
    top_keys: BTreeSet<String>,
}

fn offset(input: &str, marker: Marker) -> Option<usize> {
    let n = marker.byte_offset().or_else(|| {
        if marker.index() == input.chars().count() {
            Some(input.len())
        } else {
            input.char_indices().nth(marker.index()).map(|(i, _)| i)
        }
    })?;
    (n <= input.len() && input.is_char_boundary(n)).then_some(n)
}

fn begins_line(input: &str, n: usize) -> bool {
    n == 0 || input.as_bytes().get(n - 1) == Some(&b'\n')
}

fn end_entry(
    pending: &mut Option<(usize, usize)>,
    entry: &mut Option<LedgerEntry>,
    byte_end: usize,
    event_end: usize,
) -> Option<()> {
    if let Some((byte_start, event_start)) = pending.take() {
        if byte_end <= byte_start || event_end <= event_start || entry.is_some() {
            return None;
        }
        *entry = Some(LedgerEntry {
            bytes: byte_start..byte_end,
            events: event_start..event_end,
        });
    }
    Some(())
}

/// One ordinary column-zero block mapping, no root merge or alias keys,
/// duplicate decoded keys, tagged root, or multiple documents. Nested
/// providers, ordered mappings, aliases and plain legacy scalar spellings
/// are not interpreted or reserialized. The native loader still validates
/// the exact amended YAML before ordinary startup.
fn analyze(input: &str, managed_key: &str) -> Option<Analysis> {
    if input.is_empty() || input.len() > MAX_BYTES {
        return None;
    }
    let mut depth = 0usize;
    let mut doc = false;
    let mut ended = false;
    let mut stream_end = false;
    let mut root_started = false;
    let mut root_ended = false;
    let mut expects_value = false;
    let mut first = None;
    let mut top_keys = BTreeSet::new();
    let mut pending_ledger = None;
    let mut entry = None;

    for (i, next) in Parser::new_from_str(input).enumerate() {
        if i >= tree::MAX_EVENTS {
            return None;
        }
        let (event, span) = next.ok()?;
        match &event {
            Event::StreamStart => continue,
            Event::DocumentStart(_, version) => {
                if doc || ended || version.is_some() {
                    return None;
                }
                doc = true;
                continue;
            }
            Event::DocumentEnd => {
                if !doc || depth != 0 || !root_ended {
                    return None;
                }
                doc = false;
                ended = true;
                continue;
            }
            Event::StreamEnd => {
                stream_end = true;
                break;
            }
            _ => {}
        }
        if !doc || root_ended {
            return None;
        }
        if depth == 0 {
            match event {
                Event::MappingStart(StructureStyle::Block, 0, None)
                    if !root_started && span.start.col() == 0 =>
                {
                    root_started = true;
                    depth = 1;
                }
                _ => return None,
            }
            continue;
        }
        if depth == 1 && !expects_value {
            match event {
                Event::MappingEnd => {
                    let end = offset(input, span.start)?;
                    end_entry(&mut pending_ledger, &mut entry, end, i)?;
                    root_ended = true;
                    depth = 0;
                }
                Event::Scalar(
                    key,
                    ScalarStyle::Plain | ScalarStyle::SingleQuoted | ScalarStyle::DoubleQuoted,
                    0,
                    None,
                ) => {
                    let is_ledger = key.as_ref() == managed_key;
                    if span.start.col() != 0
                        || span.start.line() != span.end.line()
                        || key.is_empty()
                        || key.len() > 512
                        || key.chars().any(char::is_control)
                        || key == "<<"
                        || !top_keys.insert(key.into_owned())
                    {
                        return None;
                    }
                    let start = offset(input, span.start)?;
                    if !begins_line(input, start) {
                        return None;
                    }
                    first.get_or_insert(start);
                    end_entry(&mut pending_ledger, &mut entry, start, i)?;
                    // The decoded key, not its textual spelling, owns this entry.
                    if is_ledger {
                        pending_ledger = Some((start, i));
                    }
                    expects_value = true;
                }
                _ => return None,
            }
            continue;
        }
        // Removing an anchored/tagged ledger subtree can change consumers
        // elsewhere; refuse rather than alter unrelated behavior.
        if pending_ledger.is_some() {
            match &event {
                Event::Scalar(_, _, anchor, tag)
                | Event::MappingStart(_, anchor, tag)
                | Event::SequenceStart(_, anchor, tag)
                    if *anchor != 0 || tag.is_some() =>
                {
                    return None
                }
                _ => {}
            }
        }
        match event {
            Event::Scalar(..) | Event::Alias(_) => {
                if depth == 1 {
                    if !expects_value {
                        return None;
                    }
                    expects_value = false;
                }
            }
            Event::MappingStart(..) | Event::SequenceStart(..) => {
                if depth == 1 {
                    if !expects_value {
                        return None;
                    }
                    expects_value = false;
                }
                depth = depth.checked_add(1)?;
                if depth > tree::MAX_DEPTH {
                    return None;
                }
            }
            Event::MappingEnd | Event::SequenceEnd if depth > 1 => depth -= 1,
            _ => return None,
        }
    }
    if !stream_end || doc || !ended || !root_ended || depth != 0 || pending_ledger.is_some() {
        return None;
    }
    Some(Analysis {
        first: first?,
        entry,
        top_keys,
    })
}

fn events<'a>(
    input: &'a str,
    range: Option<Range<usize>>,
    keep: bool,
) -> impl Iterator<Item = Option<Event<'a>>> + 'a {
    Parser::new_from_str(input)
        .enumerate()
        .filter(move |(i, _)| range.as_ref().is_some_and(|r| r.contains(i)) == keep)
        .map(|(_, result)| result.ok().map(|(event, _)| event))
}

/// Disable the native ledger only if the exact edited runtime has one
/// explicit off mapping and its entire non-ledger event stream matches the
/// original (including order, styles, nested tags and anchor/alias IDs).
/// Otherwise the caller keeps its previous fallback and cannot attest off.
pub fn explicit_desktop_raw_ledger_off(input: &str) -> Option<String> {
    replace_managed(input, "traffic-ledger", OFF)
}

fn replace_managed(input: &str, key: &str, replacement: &str) -> Option<String> {
    let before = analyze(input, key)?;
    let range = before
        .entry
        .as_ref()
        .map(|e| e.bytes.clone())
        .unwrap_or(before.first..before.first);
    let new_len = input
        .len()
        .checked_sub(range.len())?
        .checked_add(replacement.len())?;
    if new_len > MAX_BYTES {
        return None;
    }
    let mut output = String::with_capacity(new_len);
    output.push_str(input.get(..range.start)?);
    output.push_str(replacement);
    output.push_str(input.get(range.end..)?);
    let after = analyze(&output, key)?;
    let expected = analyze(replacement, key)?.entry?;
    let after_entry = after.entry?;
    if !events(replacement, Some(expected.events), true).eq(events(
        &output,
        Some(after_entry.events.clone()),
        true,
    )) || !events(input, before.entry.map(|e| e.events), false).eq(events(
        &output,
        Some(after_entry.events),
        false,
    )) {
        return None;
    }
    Some(output)
}

/// Runtime-only TUN authorization fence. An authored key is replaced with
/// exactly the user-selected managed policy, never accepted as permission.
/// A disabled toggle always writes an explicit off mapping. Any ambiguous
/// root or alias/anchor-dependent subtree is rejected before native startup.
/// Add the existing default TUN DNS only when no decoded root dns exists.
pub fn explicit_desktop_raw_tun_policy(input: &str, enabled: bool) -> Option<String> {
    let before = analyze(input, "tun")?;
    let has_dns = before.top_keys.contains("dns");
    let output = replace_managed(input, "tun", if enabled { TUN_ON } else { TUN_OFF })?;
    if enabled && !has_dns {
        replace_managed(&output, "dns", TUN_DNS)
    } else {
        Some(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserts_before_first_real_key_without_interpreting_nested_advanced_yaml() {
        let raw="# head\nmode: rule\nfind-process-mode: off\nproxy-providers:\n  pool: &pool\n    type: inline\n    payload: [{name: 中文线路, type: http, server: 127.0.0.1, port: 9}]\nrule-providers:\n  fixture: *pool\ndns:\n  nameserver-policy:\n    '+.z.invalid': 127.0.0.1\n    a.invalid: 127.0.0.2\nrules: ['MATCH,DIRECT']\n";
        let edited = explicit_desktop_raw_ledger_off(raw).unwrap();
        assert_eq!(
            edited,
            format!("# head\n{OFF}{}", raw.strip_prefix("# head\n").unwrap())
        );
        assert_eq!(explicit_desktop_raw_ledger_off(&edited).unwrap(), edited);
    }

    #[test]
    fn replaces_decoded_explicit_key_with_only_its_subtree() {
        for key in [
            "traffic-ledger",
            "'traffic-ledger'",
            "\"traffic-\\u006cedger\"",
        ] {
            let raw=format!("# 中文注释\nmode: rule\n{key}:\n  enable: true\n  hosts: true\n  apps: true\nproxies: []\nrules: ['MATCH,DIRECT']\n");
            let edited = explicit_desktop_raw_ledger_off(&raw).unwrap();
            assert_eq!(
                edited,
                format!("# 中文注释\nmode: rule\n{OFF}proxies: []\nrules: ['MATCH,DIRECT']\n")
            );
        }
        let raw = "mode: rule\ntraffic-ledger: {enable: true}\n";
        assert_eq!(
            explicit_desktop_raw_ledger_off(raw).unwrap(),
            format!("mode: rule\n{OFF}")
        );
    }

    #[test]
    fn refuses_ambiguous_root_or_ledger_dependent_anchors() {
        for raw in [
            "mode: rule\ntraffic-ledger: {}\n\"traffic-ledger\": {}\n",
            "mode: rule\n<<: {traffic-ledger: {enable: true}}\n",
            "root: &key traffic-ledger\n*key: {enable: true}\n",
            "mode: rule\n? traffic-ledger\n: {enable: true}\n",
            "mode: rule\n---\ntraffic-ledger: {}\n",
            "{mode: rule}",
            "mode: rule\ntraffic-ledger: &shared {enable: true}\nconfig: *shared\n",
            "mode: rule\ntraffic-ledger: !tag {enable: true}\n",
        ] {
            assert!(
                explicit_desktop_raw_ledger_off(raw).is_none(),
                "ambiguous fixture accepted"
            );
        }
    }
}

#[cfg(test)]
mod tun_policy_tests {
    use super::*;
    #[test]
    fn decoded_tun_policy_replaces_only_managed_subtree() {
        let input = "mode: rule\nshared: &shared {enable: true}\n\"\\u0074un\": *shared\ndns: {enable: true, nameserver: [127.0.0.1]}\nrules: ['MATCH,DIRECT']\n";
        for enabled in [false,true] {
            let result=explicit_desktop_raw_tun_policy(input,enabled).unwrap();
            assert!(result.contains(&format!("tun:\n  enable: {enabled}")));
            assert!(result.contains("shared: &shared {enable: true}"));
            assert!(result.contains("dns: {enable: true, nameserver: [127.0.0.1]}"));
            assert!(!result.contains("tun\": *shared"));
        }
    }
    #[test]
    fn ambiguous_tun_policy_is_rejected() {
        for input in [
            "{tun: {enable: true}}\n",
            "tun: {}\n\"tun\": {}\n",
            "<<: {tun: {enable: true}}\n",
            "tun: &shared {enable: true}\nother: *shared\n",
            "tun: !private {enable: true}\n",
            "tun: {}\n---\ntun: {}\n",
        ] {
            assert!(explicit_desktop_raw_tun_policy(input,false).is_none(),"{input}");
            assert!(explicit_desktop_raw_tun_policy(input,true).is_none(),"{input}");
        }
    }
}
