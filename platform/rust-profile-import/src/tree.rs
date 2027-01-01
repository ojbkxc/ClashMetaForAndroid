use crate::{ImportError, MAX_BYTES};
use granit_parser::{Event, Parser, ScalarStyle};
use serde_json::{Map, Number, Value};
pub(super) const MAX_EVENTS: usize = 262_144;
pub(super) const MAX_DEPTH: usize = 30;
enum Frame {
    Seq(Vec<Value>),
    Map(Map<String, Value>, Option<String>),
}
fn push(stack: &mut [Frame], root: &mut Option<Value>, v: Value) -> Result<(), ImportError> {
    match stack.last_mut() {
        Some(Frame::Seq(a)) => a.push(v),
        Some(Frame::Map(m, key)) => {
            if let Some(k) = key.take() {
                if m.insert(k, v).is_some() {
                    return Err(ImportError::Format);
                }
            } else {
                let k = v.as_str().ok_or(ImportError::Format)?;
                if k.is_empty() || k == "<<" || m.contains_key(k) {
                    return Err(ImportError::Format);
                }
                *key = Some(k.to_owned());
            }
        }
        None => {
            if root.replace(v).is_some() {
                return Err(ImportError::Format);
            }
        }
    }
    Ok(())
}
fn add_frame(
    stack: &mut Vec<Frame>,
    root: &Option<Value>,
    frame: Frame,
) -> Result<(), ImportError> {
    if stack.len() >= MAX_DEPTH {
        return Err(ImportError::Size);
    }
    if root.is_some() && stack.is_empty() {
        return Err(ImportError::Format);
    }
    if matches!(stack.last(), Some(Frame::Map(_, None))) {
        return Err(ImportError::Format);
    }
    stack.push(frame);
    Ok(())
}
// Only canonical scalar types with equivalent Go/pinned Meow/JSON meaning.
fn scalar(s: &str, plain: bool) -> Result<Value, ImportError> {
    if s.chars().any(char::is_control) {
        return Err(ImportError::Format);
    }
    if !plain {
        return Ok(Value::String(s.to_owned()));
    }
    match s {
        "true" => return Ok(Value::Bool(true)),
        "false" => return Ok(Value::Bool(false)),
        _ => {}
    }
    if s.is_empty()
        || s == "~"
        || s == "<<"
        || [
            "null", "true", "false", "yes", "no", "on", "off", "y", "n", ".nan", ".inf", "+.inf",
            "-.inf",
        ]
        .iter()
        .any(|x| s.eq_ignore_ascii_case(x))
    {
        return Err(ImportError::Format);
    }
    let unsigned = s.strip_prefix('-').unwrap_or(s);
    if !unsigned.is_empty() && unsigned.bytes().all(|b| b.is_ascii_digit()) {
        if (unsigned.len() > 1 && unsigned.starts_with('0')) || s == "-0" {
            return Err(ImportError::Format);
        }
        let n = if s.starts_with('-') {
            Number::from(s.parse::<i64>().map_err(|_| ImportError::Format)?)
        } else {
            Number::from(s.parse::<u64>().map_err(|_| ImportError::Format)?)
        };
        return Ok(Value::Number(n));
    }
    let num = s.replace('_', "");
    let un = num
        .strip_prefix('-')
        .or_else(|| num.strip_prefix('+'))
        .unwrap_or(&num);
    if num.parse::<f64>().is_ok()
        || ["0x", "0o", "0b"]
            .iter()
            .any(|p| un.to_ascii_lowercase().starts_with(p))
    {
        return Err(ImportError::Format);
    }
    let b = s.as_bytes();
    // Pinned Go YAML accepts short month/day timestamp spellings too.
    if b.len() >= 5 && b[0..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' {
        return Err(ImportError::Format);
    }
    Ok(Value::String(s.to_owned()))
}
pub(super) fn parse(bytes: &[u8]) -> Result<Value, ImportError> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err(ImportError::Size);
    }
    let input = std::str::from_utf8(bytes).map_err(|_| ImportError::Format)?;
    let mut stack = Vec::new();
    let mut root = None;
    let (mut docs, mut total, mut events) = (0usize, 0usize, 0usize);
    let (mut in_doc, mut complete, mut stream_end) = (false, false, false);
    for next in Parser::new_from_str(input) {
        events += 1;
        if events > MAX_EVENTS {
            return Err(ImportError::Size);
        }
        let (event, _span) = next.map_err(|_| ImportError::Format)?;
        match event {
            Event::StreamStart => {}
            Event::StreamEnd => {
                stream_end = true;
                break;
            }
            Event::DocumentStart(_, version) => {
                if in_doc || complete || docs != 0 || version.is_some() {
                    return Err(ImportError::Format);
                }
                docs += 1;
                in_doc = true;
            }
            Event::DocumentEnd => {
                if !in_doc || !stack.is_empty() || root.is_none() {
                    return Err(ImportError::Format);
                };
                in_doc = false;
                complete = true
            }
            Event::Scalar(s, style, anchor, tag) => {
                if !in_doc || anchor != 0 || tag.is_some() {
                    return Err(ImportError::Format);
                }
                total = total.checked_add(s.len()).ok_or(ImportError::Size)?;
                if total > MAX_BYTES || s.len() > 65_536 {
                    return Err(ImportError::Size);
                }
                let v = scalar(s.as_ref(), matches!(style, ScalarStyle::Plain))?;
                push(&mut stack, &mut root, v)?;
            }
            Event::SequenceStart(_, anchor, tag) => {
                if !in_doc || anchor != 0 || tag.is_some() {
                    return Err(ImportError::Format);
                }
                add_frame(&mut stack, &root, Frame::Seq(Vec::new()))?;
            }
            Event::MappingStart(_, anchor, tag) => {
                if !in_doc || anchor != 0 || tag.is_some() {
                    return Err(ImportError::Format);
                }
                add_frame(&mut stack, &root, Frame::Map(Map::new(), None))?;
            }
            Event::SequenceEnd => {
                let Some(Frame::Seq(seq)) = stack.pop() else {
                    return Err(ImportError::Format);
                };
                push(&mut stack, &mut root, Value::Array(seq))?;
            }
            Event::MappingEnd => {
                let Some(Frame::Map(map, None)) = stack.pop() else {
                    return Err(ImportError::Format);
                };
                push(&mut stack, &mut root, Value::Object(map))?;
            }
            _ => return Err(ImportError::Format),
        }
    }
    if docs != 1 || in_doc || !complete || !stream_end || !stack.is_empty() {
        return Err(ImportError::Format);
    }
    root.ok_or(ImportError::Format)
}
