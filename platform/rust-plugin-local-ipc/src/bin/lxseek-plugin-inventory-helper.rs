#[cfg(target_os = "linux")]
fn main() {
    use std::io::Write;
    let args = std::env::args_os()
        .skip(1)
        .map(|x| x.into_string())
        .collect::<Result<Vec<_>, _>>();
    let result = args
        .map_err(|_| ())
        .and_then(|a| lxseek_rust_plugin_local_ipc::run_native_inventory(&a).map_err(|_| ()));
    match result {
        Ok(Some(bytes)) => {
            let mut out = std::io::stdout().lock();
            if out
                .write_all(&bytes)
                .and_then(|_| out.write_all(b"\n"))
                .and_then(|_| out.flush())
                .is_err()
            {
                std::process::exit(4)
            }
        }
        Ok(None) => {}
        Err(()) => {
            eprintln!("plugin_inventory_unavailable");
            std::process::exit(4)
        }
    }
}
#[cfg(not(target_os = "linux"))]
fn main() {
    std::process::exit(4)
}
