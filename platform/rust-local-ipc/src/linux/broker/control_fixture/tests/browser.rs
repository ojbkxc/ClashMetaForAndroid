//! Native test driver only; no production browser bridge.
//! Pass only the authenticated redacted v1 frame through a private bounded
//! stdin pipe once, to the explicitly selected isolated Chromium harness.
use super::*;
use lxseek_rust_control::SnapshotToken;
use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::process::{Child as OsChild, ChildStdin, ChildStdout, Command as OsCommand, Stdio};

fn nonblocking(fd: i32) {
    // SAFETY: fd owned by this child pipe, no borrowed external descriptor.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    assert!(flags >= 0);
    assert_eq!(
        unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) },
        0
    );
}

pub(super) struct NativeBrowser {
    child: OsChild,
    input: ChildStdin,
    output: ChildStdout,
    _scratch: tempfile::TempDir,
    settled: bool,
    marker: PathBuf,
}

impl NativeBrowser {
    pub(super) fn maybe_start() -> Option<Self> {
        match std::env::var("LXSEEK_TEST_CONTROL_BROWSER") {
            Err(std::env::VarError::NotPresent) => return None,
            Ok(value) if value == "1" => {}
            _ => panic!("invalid explicit browser fixture flag"),
        }
        assert_eq!(std::env::consts::ARCH, "x86_64");
        let executable = |name: &str| {
            let path = PathBuf::from(
                std::env::var_os(name).expect("explicit fixture executable required"),
            );
            assert!(path.is_absolute() && path.is_file());
            path
        };
        let python = executable("CONTROL_BROWSER_PYTHON");
        let chromium = executable("CHROMIUM_BINARY");
        let receipt_root = PathBuf::from(
            std::env::var_os("CONTROL_BROWSER_RECEIPT_DIR")
                .expect("explicit private browser receipt directory required"),
        );
        let receipt_metadata = fs::symlink_metadata(&receipt_root).unwrap();
        assert!(receipt_root.is_absolute() && receipt_root.canonicalize().unwrap() == receipt_root);
        assert!(
            receipt_metadata.is_dir()
                && receipt_metadata.uid() == unsafe { libc::geteuid() }
                && receipt_metadata.mode() & 0o777 == 0o700
        );
        let marker = receipt_root.join("browser-verified.txt");
        assert!(!marker.exists(), "browser marker must not preexist");
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../web-ui/tests/control-only-native-browser.py");
        let scratch = tempfile::Builder::new()
            .prefix("mcf-browser-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let mut child = OsCommand::new(python)
            .arg("-B")
            .arg(script)
            .env_clear()
            .env("HOME", scratch.path())
            .env("TMPDIR", scratch.path())
            .env("PATH", std::env::var_os("PATH").expect("test PATH"))
            .env("CHROMIUM_BINARY", chromium)
            .env("CONTROL_BROWSER_EXPECTED_VERSION", "151.0.7922.34")
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("could not start isolated Chromium fixture");
        let input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        // Install guard before configuring either pipe, including unwind.
        let mut runner = Self {
            child,
            input,
            output,
            _scratch: scratch,
            settled: false,
            marker,
        };
        nonblocking(runner.input.as_raw_fd());
        nonblocking(runner.output.as_raw_fd());
        runner.expect_line(b"BROWSER_READY\n", Instant::now() + Duration::from_secs(20));
        Some(runner)
    }

    fn expect_line(&mut self, expected: &[u8], deadline: Instant) {
        let mut bytes = [0u8; 32];
        assert!(expected.len() <= bytes.len());
        let mut offset = 0;
        while offset < expected.len() {
            assert!(
                Instant::now() < deadline,
                "browser fixture response timed out"
            );
            match self.output.read(&mut bytes[offset..expected.len()]) {
                Ok(0) => panic!("browser fixture closed before expected response"),
                Ok(n) => offset += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => panic!("browser fixture response failed"),
            }
        }
        assert!(
            bytes[..offset] == *expected,
            "invalid redacted browser fixture response"
        );
    }

    fn send(&mut self, mut data: &[u8], deadline: Instant) {
        while !data.is_empty() {
            assert!(Instant::now() < deadline, "browser fixture input timed out");
            match self.input.write(data) {
                Ok(0) => panic!("browser fixture pipe closed"),
                Ok(n) => data = &data[n..],
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => panic!("browser fixture pipe failed"),
            }
        }
    }

    pub(super) fn publish(&mut self, expected: SnapshotToken, body: &[u8]) {
        assert!(!body.is_empty() && body.len() <= MAX_REPLY_BYTES);
        let owner = serde_json::to_string(&expected.owner).unwrap();
        let mut data = format!(
            "{{\"owner\":{owner},\"version\":\"{}\",\"body\":",
            expected.state_version.0
        )
        .into_bytes();
        data.extend_from_slice(body);
        data.extend_from_slice(b"}\n");
        assert!(data.len() <= MAX_REPLY_BYTES + 256);
        let deadline = Instant::now() + Duration::from_secs(2);
        self.send(&data, deadline);
        self.expect_line(b"BROWSER_VISIBLE\n", deadline);
    }

    pub(super) fn retire(mut self) {
        let deadline = Instant::now() + Duration::from_secs(3);
        self.send(b"RETIRE\n", deadline);
        self.expect_line(b"BROWSER_RETIRED\n", deadline);
        loop {
            assert!(Instant::now() < deadline, "browser fixture did not exit");
            match self.child.try_wait().expect("browser fixture reap failed") {
                Some(status) => {
                    self.settled = true;
                    assert!(status.success(), "browser fixture exited unsuccessfully");
                    break;
                }
                None => pause(),
            }
        }
        let mut marker = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&self.marker)
            .expect("could not exclusively create redacted browser receipt");
        marker
            .write_all(
                b"real authenticated native projection rendered in Chromium and retired PASS\n",
            )
            .unwrap();
        marker.sync_all().unwrap();
    }
}

impl Drop for NativeBrowser {
    fn drop(&mut self) {
        if !self.settled {
            // SAFETY: this exact unreaped private child was started as process
            // group leader; terminate only that group (including browser
            // descendants) before reaping its owned leader. No PID lookup.
            let pid = i32::try_from(self.child.id()).expect("Linux child PID");
            let _ = unsafe { libc::kill(-pid, libc::SIGKILL) };
            let _ = self.child.kill();
            let due = Instant::now() + Duration::from_secs(2);
            while Instant::now() < due {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                pause();
            }
            // No infinite blocking wait during failure/unwind. The CI test
            // must fail, and cannot report a browser-clean receipt.
            if !std::thread::panicking() {
                panic!("browser child reap unavailable within bound");
            }
            eprintln!("browser child reap unavailable within bound");
        }
    }
}
