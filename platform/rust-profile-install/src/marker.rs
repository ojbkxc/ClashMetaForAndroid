use crate::{Error, TreeFingerprint, Version};
use sha2::{Digest, Sha256};

const MAGIC: &[u8; 8] = b"LXINSL01";
const VERSION_BYTES: usize = 8 + 32 + 32 + 32 + 32 + 16;
pub(crate) const MAX_BYTES: usize = 8 + 16 + 16 + 1 + 2 * VERSION_BYTES + 32;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Checkpoint {
    pub profile: [u8; 16],
    pub operation: [u8; 16],
    pub old: Option<Version>,
    pub new: Version,
}
impl Checkpoint {
    pub(crate) fn valid(&self) -> bool {
        self.profile != [0; 16]
            && self.operation != [0; 16]
            && self.new.valid()
            && self.new.operation == Some(self.operation)
            && self.new.runtime_sha256.is_some()
            && self.old.is_none_or(|old| {
                old.valid()
                    && old.generation < self.new.generation
                    && old.operation != Some(self.operation)
            })
    }
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(MAX_BYTES);
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&self.profile);
        b.extend_from_slice(&self.operation);
        b.push(u8::from(self.old.is_some()));
        if let Some(old) = self.old {
            write_version(&mut b, old);
        }
        write_version(&mut b, self.new);
        let checksum: [u8; 32] = Sha256::digest(&b).into();
        b.extend_from_slice(&checksum);
        b
    }
    pub(crate) fn decode(data: &[u8]) -> Result<Self, Error> {
        if data.len() > MAX_BYTES || data.len() < MAX_BYTES - VERSION_BYTES {
            return Err(Error::Conflict);
        }
        let (body, checksum) = data.split_at(data.len() - 32);
        if <[u8; 32]>::from(Sha256::digest(body)).as_slice() != checksum {
            return Err(Error::Conflict);
        }
        let mut p = body;
        if take::<8>(&mut p)? != *MAGIC {
            return Err(Error::Conflict);
        }
        let profile = take(&mut p)?;
        let operation = take(&mut p)?;
        let old = match take::<1>(&mut p)?[0] {
            0 => None,
            1 => Some(read_version(&mut p)?),
            _ => return Err(Error::Conflict),
        };
        let new = read_version(&mut p)?;
        let c = Self {
            profile,
            operation,
            old,
            new,
        };
        if !p.is_empty() || !c.valid() {
            return Err(Error::Conflict);
        }
        Ok(c)
    }
}
fn take<const N: usize>(p: &mut &[u8]) -> Result<[u8; N], Error> {
    let data = p.get(..N).ok_or(Error::Conflict)?;
    let out = data.try_into().map_err(|_| Error::Conflict)?;
    *p = &p[N..];
    Ok(out)
}
fn write_version(b: &mut Vec<u8>, v: Version) {
    b.extend_from_slice(&v.generation.to_le_bytes());
    b.extend_from_slice(&v.source_binding_sha256);
    b.extend_from_slice(&v.tree.primary_sha256);
    b.extend_from_slice(&v.tree.tree_sha256);
    b.extend_from_slice(&v.runtime_sha256.unwrap_or([0; 32]));
    b.extend_from_slice(&v.operation.unwrap_or([0; 16]));
}
fn read_version(p: &mut &[u8]) -> Result<Version, Error> {
    let generation = u64::from_le_bytes(take(p)?);
    let source_binding_sha256 = take(p)?;
    let primary_sha256 = take(p)?;
    let tree_sha256 = take(p)?;
    let runtime = take(p)?;
    let operation = take(p)?;
    Ok(Version {
        generation,
        source_binding_sha256,
        tree: TreeFingerprint {
            primary_sha256,
            tree_sha256,
        },
        runtime_sha256: (runtime != [0; 32]).then_some(runtime),
        operation: (operation != [0; 16]).then_some(operation),
    })
}
