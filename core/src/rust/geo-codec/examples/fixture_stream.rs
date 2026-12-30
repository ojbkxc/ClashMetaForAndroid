//! Local test-only subprocess bridge to exercise the *unchanged* Kotlin
//! GeoDatabaseFiles installer. Not a JNI entry point or a product binary.
use lxseek_geo_codec::{decode_exact, SeedSpec, MAX_DECODED_BYTES};
use std::{
    io::{self, Read, Write},
    process::ExitCode,
};

fn hex(s: &str) -> Result<[u8; 32], ()> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(());
    }
    let mut out = [0; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| ())?;
    }
    Ok(out)
}
fn run() -> Result<(), ()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("encode") if args.len() == 1 => {
            // Real pinned encoder on synthetic fixture bytes only.
            let mut data = Vec::new();
            io::stdin()
                .take(MAX_DECODED_BYTES + 1)
                .read_to_end(&mut data)
                .map_err(|_| ())?;
            if data.is_empty() || data.len() as u64 > MAX_DECODED_BYTES {
                return Err(());
            }
            let mut e =
                zstd::stream::write::Encoder::new(io::stdout().lock(), 19).map_err(|_| ())?;
            e.include_checksum(true).map_err(|_| ())?;
            e.set_pledged_src_size(Some(data.len() as u64))
                .map_err(|_| ())?;
            e.write_all(&data).map_err(|_| ())?;
            e.finish().map_err(|_| ())?.flush().map_err(|_| ())?;
            Ok(())
        }
        Some("decode") if args.len() == 5 => {
            let spec = SeedSpec {
                compressed_len: args[1].parse().map_err(|_| ())?,
                compressed_sha256: hex(&args[2])?,
                decoded_len: args[3].parse().map_err(|_| ())?,
                decoded_sha256: hex(&args[4])?,
            };
            decode_exact(io::stdin().lock(), &mut io::stdout().lock(), spec).map_err(|_| ())?;
            Ok(())
        }
        _ => Err(()),
    }
}
fn main() -> ExitCode {
    if run().is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}
