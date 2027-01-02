#[cfg(target_os = "linux")]
fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match lxseek_rust_market_http::run_native_cli(&args) {
        Ok(result) => println!("{result}"),
        Err(code) => {
            eprintln!("{code}");
            std::process::exit(4);
        }
    }
}
#[cfg(not(target_os = "linux"))]
fn main() {
    std::process::exit(4);
}
