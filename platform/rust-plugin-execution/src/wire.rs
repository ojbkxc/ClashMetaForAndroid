//! Exact one-shot stdin/stdout framing, separate from the guest's Core1V1
//! memory ABI. Only trusted supervisor↔worker; never a network or UI endpoint.
use lxseek_rust_plugin_contract::{
    Ceilings, PluginManifestV1, RankHintInput, RankHintOutput, MAX_IO_BYTES, MAX_MANIFEST_BYTES,
    MAX_MODULE_BYTES,
};
use std::fmt;
use std::io::{Read, Write};

pub const WORKER_READY: &[u8; 8] = b"LXWREADY";
const REQ_MAGIC: &[u8; 8] = b"LXWKIN01";
const RES_MAGIC: &[u8; 8] = b"LXWKOUT1";
const REQ_HEADER: usize = 42;
const RES_HEADER: usize = 29;
pub const MAX_REQUEST_FRAME: usize =
    REQ_HEADER + MAX_MANIFEST_BYTES + MAX_MODULE_BYTES as usize + MAX_IO_BYTES as usize;
pub const MAX_RESPONSE_FRAME: usize = RES_HEADER + MAX_IO_BYTES as usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireError {
    Invalid,
    Limit,
    Io,
    GuestRejected,
}
impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for WireError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WorkerCode {
    Ok = 0,
    InvalidFrame = 1,
    Unauthorized = 2,
    InvalidModule = 3,
    DigestMismatch = 4,
    ForbiddenImport = 5,
    InvalidExports = 6,
    Limit = 7,
    MemoryLimit = 8,
    FuelExhausted = 9,
    GuestTrap = 10,
    InvalidOutput = 11,
    Deadline = 12,
}
impl WorkerCode {
    fn decode(v: u8) -> Result<Self, WireError> {
        Ok(match v {
            0 => Self::Ok,
            1 => Self::InvalidFrame,
            2 => Self::Unauthorized,
            3 => Self::InvalidModule,
            4 => Self::DigestMismatch,
            5 => Self::ForbiddenImport,
            6 => Self::InvalidExports,
            7 => Self::Limit,
            8 => Self::MemoryLimit,
            9 => Self::FuelExhausted,
            10 => Self::GuestTrap,
            11 => Self::InvalidOutput,
            12 => Self::Deadline,
            _ => return Err(WireError::Invalid),
        })
    }
}

/// Frame values do not grant signature trust or execution authority. This
/// decoder is for the low-privilege isolated worker only.
pub struct WorkerRequest {
    pub manifest: PluginManifestV1,
    pub payload: Vec<u8>,
    pub input: RankHintInput,
    pub ceilings: Ceilings,
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().expect("fixed validated header"))
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("fixed validated header"))
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().expect("fixed validated header"))
}

fn limits(
    manifest_len: usize,
    payload_len: usize,
    input_len: usize,
    cap: Ceilings,
) -> Result<(), WireError> {
    if !cap.valid_wasm()
        || manifest_len == 0
        || manifest_len > MAX_MANIFEST_BYTES
        || payload_len == 0
        || payload_len > MAX_MODULE_BYTES as usize
        || input_len == 0
        || input_len > cap.input_bytes as usize
    {
        return Err(WireError::Limit);
    }
    if REQ_HEADER
        .checked_add(manifest_len)
        .and_then(|n| n.checked_add(payload_len))
        .and_then(|n| n.checked_add(input_len))
        .is_none_or(|n| n > MAX_REQUEST_FRAME)
    {
        return Err(WireError::Limit);
    }
    Ok(())
}

pub fn encode_request(
    manifest: &[u8],
    payload: &[u8],
    input: &RankHintInput,
    cap: Ceilings,
) -> Result<Vec<u8>, WireError> {
    let input = input.encode().map_err(|_| WireError::Invalid)?;
    limits(manifest.len(), payload.len(), input.len(), cap)?;
    let m = PluginManifestV1::decode_canonical(manifest).map_err(|_| WireError::Invalid)?;
    if m.payload_bytes() as usize != payload.len() || m.ceilings().intersect(cap) != cap {
        return Err(WireError::Invalid);
    }
    let mut out = Vec::with_capacity(REQ_HEADER + manifest.len() + payload.len() + input.len());
    out.extend_from_slice(REQ_MAGIC);
    out.extend_from_slice(&cap.input_bytes.to_le_bytes());
    out.extend_from_slice(&cap.output_bytes.to_le_bytes());
    out.extend_from_slice(&cap.memory_pages.to_le_bytes());
    out.extend_from_slice(&cap.fuel.to_le_bytes());
    out.extend_from_slice(&cap.wall_ms.to_le_bytes());
    out.extend_from_slice(&(manifest.len() as u32).to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&(input.len() as u32).to_le_bytes());
    out.extend_from_slice(manifest);
    out.extend_from_slice(payload);
    out.extend_from_slice(&input);
    Ok(out)
}

pub fn read_request(mut r: impl Read) -> Result<WorkerRequest, WireError> {
    let mut header = [0; REQ_HEADER];
    r.read_exact(&mut header).map_err(|_| WireError::Io)?;
    if &header[..8] != REQ_MAGIC {
        return Err(WireError::Invalid);
    }
    let cap = Ceilings {
        input_bytes: u32_at(&header, 8),
        output_bytes: u32_at(&header, 12),
        memory_pages: u16_at(&header, 16),
        fuel: u64_at(&header, 18),
        wall_ms: u32_at(&header, 26),
    };
    let (ml, pl, il) = (
        u32_at(&header, 30) as usize,
        u32_at(&header, 34) as usize,
        u32_at(&header, 38) as usize,
    );
    limits(ml, pl, il, cap)?;
    let mut m = vec![0; ml];
    let mut payload = vec![0; pl];
    let mut input = vec![0; il];
    r.read_exact(&mut m)
        .and_then(|_| r.read_exact(&mut payload))
        .and_then(|_| r.read_exact(&mut input))
        .map_err(|_| WireError::Io)?;
    let mut one = [0];
    if r.read(&mut one).map_err(|_| WireError::Io)? != 0 {
        return Err(WireError::Invalid);
    }
    let manifest = PluginManifestV1::decode_canonical(&m).map_err(|_| WireError::Invalid)?;
    if manifest.payload_bytes() as usize != pl || manifest.ceilings().intersect(cap) != cap {
        return Err(WireError::Invalid);
    }
    let input = RankHintInput::decode(&input).map_err(|_| WireError::Invalid)?;
    Ok(WorkerRequest {
        manifest,
        payload,
        input,
        ceilings: cap,
    })
}

/// Host-side typed receipt; no guest strings/raw payload cross the API.
#[derive(Debug)]
pub struct WorkerReceipt {
    pub output: RankHintOutput,
    pub fuel_used: u64,
    pub elapsed_ms: u64,
}
#[derive(Debug)]
pub enum WorkerReply {
    Completed(WorkerReceipt),
    Failed(WorkerCode),
}

pub fn write_error(mut w: impl Write, code: WorkerCode) -> Result<(), WireError> {
    if code == WorkerCode::Ok {
        return Err(WireError::Invalid);
    }
    write_reply(&mut w, code, 0, 0, &[])
}

pub fn write_success(
    mut w: impl Write,
    receipt: &WorkerReceipt,
    cap: Ceilings,
) -> Result<(), WireError> {
    // RankHintOutput is already checked against exact input by shared contract.
    // Compact canonical v1 numeric order only; no arbitrary JSON from guest.
    let mut payload = String::from("{\"version\":1,\"kind\":\"rank_hint\",\"order\":[");
    for (i, row) in receipt.output.order().iter().enumerate() {
        if i != 0 {
            payload.push(',')
        }
        payload.push_str(&row.to_string());
    }
    payload.push_str("]}");
    if payload.len() > cap.output_bytes as usize || receipt.fuel_used > cap.fuel {
        return Err(WireError::Limit);
    }
    write_reply(
        &mut w,
        WorkerCode::Ok,
        receipt.fuel_used,
        receipt.elapsed_ms,
        payload.as_bytes(),
    )
}
fn write_reply(
    w: &mut impl Write,
    code: WorkerCode,
    fuel: u64,
    ms: u64,
    payload: &[u8],
) -> Result<(), WireError> {
    if payload.len() > MAX_IO_BYTES as usize {
        return Err(WireError::Limit);
    }
    w.write_all(RES_MAGIC)
        .and_then(|_| w.write_all(&[code as u8]))
        .and_then(|_| w.write_all(&fuel.to_le_bytes()))
        .and_then(|_| w.write_all(&ms.to_le_bytes()))
        .and_then(|_| w.write_all(&(payload.len() as u32).to_le_bytes()))
        .and_then(|_| w.write_all(payload))
        .and_then(|_| w.flush())
        .map_err(|_| WireError::Io)
}

pub fn decode_reply(
    bytes: &[u8],
    input: &RankHintInput,
    cap: Ceilings,
) -> Result<WorkerReply, WireError> {
    if !cap.valid_wasm()
        || bytes.len() < RES_HEADER
        || bytes.len() > MAX_RESPONSE_FRAME
        || &bytes[..8] != RES_MAGIC
    {
        return Err(WireError::Invalid);
    }
    let code = WorkerCode::decode(bytes[8])?;
    let fuel = u64_at(bytes, 9);
    let ms = u64_at(bytes, 17);
    let len = u32_at(bytes, 25) as usize;
    if len > cap.output_bytes as usize || RES_HEADER.checked_add(len) != Some(bytes.len()) {
        return Err(WireError::Limit);
    }
    if code != WorkerCode::Ok {
        if len != 0 || fuel != 0 || ms != 0 {
            return Err(WireError::Invalid);
        }
        return Ok(WorkerReply::Failed(code));
    }
    if len == 0 || fuel > cap.fuel || ms >= u64::from(cap.wall_ms) {
        return Err(WireError::Limit);
    }
    let result =
        RankHintOutput::decode(input, &bytes[RES_HEADER..]).map_err(|_| WireError::Invalid)?;
    Ok(WorkerReply::Completed(WorkerReceipt {
        output: result,
        fuel_used: fuel,
        elapsed_ms: ms,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    const INPUT: &[u8] =
        br#"{"version":1,"kind":"rank_hint","rows":[{"row":1,"upload":"1","download":"2"}]}"#;
    const OUTPUT: &[u8] = br#"{"version":1,"kind":"rank_hint","order":[1]}"#;
    const CAP: Ceilings = Ceilings {
        input_bytes: 65536,
        output_bytes: 65536,
        memory_pages: 8,
        fuel: 100000,
        wall_ms: 5000,
    };
    fn fixture() -> (String, Vec<u8>, RankHintInput) {
        let payload = b"\0asm\x01\0\0\0".to_vec();
        let m = format!(
            r#"{{"schema_version":1,"id":"fixture.rank","version":"1.0.0","kind":"core_wasm","abi":"core1_v1","host_api":{{"major":1,"min_minor":0,"max_minor":0}},"payload_bytes":8,"payload_sha256":"{}","signer_id":"fixture","entrypoints":["rank_hint"],"required_capabilities":["rank_hint"],"optional_capabilities":[],"ceilings":{{"input_bytes":65536,"output_bytes":65536,"memory_pages":8,"fuel":100000,"wall_ms":5000}},"license":"MIT","source_sha256":"{}"}}"#,
            "0".repeat(64),
            "1".repeat(64)
        );
        (m, payload, RankHintInput::decode(INPUT).unwrap())
    }
    #[test]
    fn exact_bounded_one_shot_frame() {
        let (m, p, input) = fixture();
        let bytes = encode_request(m.as_bytes(), &p, &input, CAP).unwrap();
        let decoded = read_request(Cursor::new(&bytes)).unwrap();
        assert_eq!(decoded.payload, p);
        assert_eq!(decoded.input.encode().unwrap(), input.encode().unwrap());
        assert_eq!(decoded.ceilings, CAP);
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert_eq!(
            read_request(Cursor::new(trailing)).err(),
            Some(WireError::Invalid)
        );
        assert_eq!(
            read_request(Cursor::new(&bytes[..REQ_HEADER - 1])).err(),
            Some(WireError::Io)
        );
        // Hostile declared payload size rejected before allocating/reading.
        let mut huge = bytes;
        huge[34..38].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            read_request(Cursor::new(huge)).err(),
            Some(WireError::Limit)
        );
        assert_eq!(
            encode_request(
                m.as_bytes(),
                &p,
                &input,
                Ceilings {
                    input_bytes: 1,
                    ..CAP
                }
            )
            .err(),
            Some(WireError::Limit)
        );
    }
    #[test]
    fn response_revalidates_input_order_and_limits() {
        let input = RankHintInput::decode(INPUT).unwrap();
        let mut frame = Vec::new();
        let receipt = WorkerReceipt {
            output: RankHintOutput::decode(&input, OUTPUT).unwrap(),
            fuel_used: 25,
            elapsed_ms: 3,
        };
        write_success(&mut frame, &receipt, CAP).unwrap();
        let WorkerReply::Completed(result) = decode_reply(&frame, &input, CAP).unwrap() else {
            panic!("not completed")
        };
        assert_eq!(result.output.order(), &[1]);
        assert_eq!(result.fuel_used, 25);
        let mut extra = frame.clone();
        extra.push(0);
        assert_eq!(
            decode_reply(&extra, &input, CAP).err(),
            Some(WireError::Limit)
        );
        let another = RankHintInput::decode(
            br#"{"version":1,"kind":"rank_hint","rows":[{"row":2,"upload":"1","download":"2"}]}"#,
        )
        .unwrap();
        assert_eq!(
            decode_reply(&frame, &another, CAP).err(),
            Some(WireError::Invalid)
        );
        let mut err = Vec::new();
        write_error(&mut err, WorkerCode::FuelExhausted).unwrap();
        assert!(matches!(
            decode_reply(&err, &input, CAP),
            Ok(WorkerReply::Failed(WorkerCode::FuelExhausted))
        ));
        err[8] = 255;
        assert_eq!(
            decode_reply(&err, &input, CAP).err(),
            Some(WireError::Invalid)
        );
    }
}
