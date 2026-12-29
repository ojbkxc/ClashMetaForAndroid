// Test-only synthetic binary, not the upstream engine or a shipped executable.
use std::{
    env, fs, io::Write, os::unix::fs::MetadataExt, path::PathBuf, process, thread, time::Duration,
};

unsafe extern "C" {
    fn socket(domain: i32, kind: i32, protocol: i32) -> i32;
    fn close(fd: i32) -> i32;
    fn fork() -> i32;
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
}

fn main() {
    let a: Vec<_> = env::args_os().skip(1).collect();
    assert_eq!(a.len(), 6);
    assert_eq!(a[0], "-d");
    assert_eq!(a[2], "-f");
    assert_eq!(a[3], "config.yaml");
    assert_eq!(a[4], "--no-external-plugins");
    assert_eq!(a[5], "-t");
    let dir = PathBuf::from(&a[1]);
    assert_eq!(env::current_dir().unwrap(), dir);
    assert_eq!(env::var_os("HOME"), Some(dir.clone().into_os_string()));
    assert!(env::var_os("PATH").is_none());
    assert_eq!(
        fs::metadata(dir.join("config.yaml")).unwrap().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::metadata(&dir).unwrap().mode() & 0o777, 0o700);
    // Test creation only, no bind, connect, DNS or outbound packet.
    let fd = unsafe { socket(2, 1, 0) };
    if fd >= 0 {
        unsafe { close(fd) };
        process::exit(31);
    }
    assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(1));
    // The no-fork filter must reject process creation, not just sockets.
    let pid = unsafe { fork() };
    if pid >= 0 {
        process::exit(32);
    }
    assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(1));
    let input = fs::read_to_string(dir.join("config.yaml")).unwrap();
    if let Some(value) = input.strip_prefix("fixture: inherited-fd:") {
        let fd = value.parse::<i32>().unwrap();
        // Linux F_GETFD = 1, EBADF = 9.
        assert_eq!(unsafe { fcntl(fd, 1) }, -1);
        assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(9));
        return;
    }
    match input.as_str() {
        "fixture: valid" => println!("synthetic fixture accepted"),
        "fixture: reject" => {
            eprintln!("sensitive-shaped synthetic demo text");
            process::exit(1)
        }
        "fixture: crash" => process::exit(7),
        "fixture: signal" => process::abort(),
        "fixture: flood" => {
            // Combined bound, neither stream is independently >64KiB.
            let b = [b'x'; 40 * 1024];
            let _ = std::io::stdout().write_all(&b);
            let _ = std::io::stderr().write_all(&b);
        }
        "fixture: timeout" => thread::sleep(Duration::from_secs(60)),
        _ => process::exit(33),
    }
}
