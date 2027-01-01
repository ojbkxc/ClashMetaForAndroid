//! DNS policy maps are ordered programs, unlike other configuration maps.
//! Keep the regular canonical Value tree (including saved target identities)
//! and recover only these two maps' authored order from the validated primary.
use granit_parser::{Event, Parser};
use serde::ser::{Error, SerializeMap};
use serde::{Serialize, Serializer};
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::BTreeSet;

const NORMAL: &str = "nameserver-policy";
const PROXY: &str = "proxy-server-nameserver-policy";

#[derive(Clone, Copy, Default)]
enum Scope {
    Root,
    Dns,
    NormalPolicy,
    ProxyPolicy,
    #[default]
    Other,
}
struct Frame {
    scope: Scope,
    mapping: bool,
    pending: bool,
    child: Scope,
}
#[derive(Default)]
pub(super) struct Order {
    normal: Vec<String>,
    proxy: Vec<String>,
}

fn policy<'a>(tree: &'a Value, name: &str) -> Option<&'a Map<String, Value>> {
    tree.get("dns")?.get(name)?.as_object()
}

impl Order {
    pub(super) fn capture(primary: &[u8], tree: &Value) -> Option<Self> {
        let mut order = Self::default();
        // No second scan or allocations for profiles with no ordered policy.
        if [NORMAL, PROXY]
            .iter()
            .all(|name| policy(tree, name).is_none_or(|m| m.len() <= 1))
        {
            return Some(order);
        }
        let mut stack: Vec<Frame> = Vec::new();
        let mut completed = false;
        // The primary has already passed the bounded strict tree parser. This
        // second streaming pass retains only policy keys, not another tree.
        for (i, event) in Parser::new_from_str(std::str::from_utf8(primary).ok()?).enumerate() {
            if i >= crate::tree::MAX_EVENTS {
                return None;
            }
            let event = event.ok()?.0;
            match event {
                Event::MappingStart(_, 0, None) | Event::SequenceStart(_, 0, None) => {
                    let mapping = matches!(event, Event::MappingStart(..));
                    let scope = if let Some(parent) = stack.last_mut() {
                        if parent.mapping {
                            if !parent.pending {
                                return None;
                            }
                            parent.pending = false;
                            std::mem::take(&mut parent.child)
                        } else {
                            Scope::Other
                        }
                    } else {
                        Scope::Root
                    };
                    if stack.len() >= crate::tree::MAX_DEPTH {
                        return None;
                    }
                    stack.push(Frame {
                        scope: if mapping { scope } else { Scope::Other },
                        mapping,
                        pending: false,
                        child: Scope::Other,
                    });
                }
                Event::Scalar(key, _, 0, None) => {
                    if let Some(frame) = stack.last_mut() {
                        if !frame.mapping {
                            continue;
                        }
                        if frame.pending {
                            frame.pending = false;
                            frame.child = Scope::Other;
                            continue;
                        }
                        frame.pending = true;
                        let key = key.as_ref();
                        frame.child = match frame.scope {
                            Scope::Root if key == "dns" => Scope::Dns,
                            Scope::Dns if key == NORMAL => Scope::NormalPolicy,
                            Scope::Dns if key == PROXY => Scope::ProxyPolicy,
                            Scope::NormalPolicy => {
                                order.normal.push(key.to_owned());
                                Scope::Other
                            }
                            Scope::ProxyPolicy => {
                                order.proxy.push(key.to_owned());
                                Scope::Other
                            }
                            _ => Scope::Other,
                        };
                    }
                }
                Event::MappingEnd | Event::SequenceEnd => {
                    if stack.pop()?.pending {
                        return None;
                    }
                }
                Event::DocumentEnd => {
                    if !stack.is_empty() {
                        return None;
                    }
                    completed = true;
                }
                Event::StreamEnd => break,
                Event::DocumentStart(..) | Event::StreamStart => {}
                _ => return None,
            }
        }
        if !completed || !stack.is_empty() {
            return None;
        }
        for (name, keys) in [(NORMAL, &order.normal), (PROXY, &order.proxy)] {
            if let Some(map) = policy(tree, name) {
                let mut unique = BTreeSet::new();
                if keys.len() != map.len()
                    || keys
                        .iter()
                        .any(|k| !unique.insert(k.as_str()) || !map.contains_key(k))
                {
                    return None;
                }
            } else if !keys.is_empty() {
                return None;
            }
        }
        Some(order)
    }
}

struct Policy<'a> {
    value: &'a Value,
    keys: &'a [String],
}
impl Serialize for Policy<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let fields = self
            .value
            .as_object()
            .ok_or_else(|| S::Error::custom("DNS policy mapping"))?;
        if fields.len() <= 1 {
            return fields.serialize(s);
        }
        if self.keys.len() != fields.len() {
            return Err(S::Error::custom("DNS order mismatch"));
        }
        let mut out = s.serialize_map(Some(fields.len()))?;
        for k in self.keys {
            out.serialize_entry(
                k,
                fields
                    .get(k)
                    .ok_or_else(|| S::Error::custom("DNS order key"))?,
            )?;
        }
        out.end()
    }
}
struct Dns<'a> {
    value: &'a Value,
    order: &'a Order,
}
impl Serialize for Dns<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let fields = self
            .value
            .as_object()
            .ok_or_else(|| S::Error::custom("DNS mapping"))?;
        let mut out = s.serialize_map(Some(fields.len()))?;
        for (k, v) in fields {
            match k.as_str() {
                NORMAL => out.serialize_entry(
                    k,
                    &Policy {
                        value: v,
                        keys: &self.order.normal,
                    },
                )?,
                PROXY => out.serialize_entry(
                    k,
                    &Policy {
                        value: v,
                        keys: &self.order.proxy,
                    },
                )?,
                _ => out.serialize_entry(k, v)?,
            }
        }
        out.end()
    }
}
// Borrow unchanged rows even when another entry in the same array
// needs rewriting, so credentials and rule strings need no extra copy.
pub(super) enum Field<'a> {
    Value(Cow<'a, Value>),
    Rows(Vec<Cow<'a, Value>>),
}

pub(super) struct Runtime<'a> {
    pub fields: &'a [(&'a str, Field<'a>)],
    pub order: &'a Order,
}
impl Serialize for Runtime<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut out = s.serialize_map(Some(self.fields.len()))?;
        for (k, v) in self.fields {
            match v {
                Field::Value(value) if *k == "dns" => out.serialize_entry(
                    k,
                    &Dns {
                        value,
                        order: self.order,
                    },
                )?,
                Field::Value(value) => out.serialize_entry(k, value.as_ref())?,
                Field::Rows(rows) => out.serialize_entry(k, rows)?,
            }
        }
        out.end()
    }
}
