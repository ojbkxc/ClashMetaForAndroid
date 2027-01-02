#![forbid(unsafe_code)]
use std::io::{self, Read, Write};
fn main() -> io::Result<()> {
    let mut token = [0u8; 16];
    let mut input = io::stdin().lock();
    input.read_exact(&mut token)?;
    let mut output = io::stdout().lock();
    output.write_all(&token)?;
    output.flush()?;
    // A single private session; EOF is the only shutdown command.
    let mut extra = [0u8; 1];
    if input.read(&mut extra)? != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected command",
        ));
    }
    Ok(())
}
