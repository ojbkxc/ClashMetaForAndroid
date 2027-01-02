#![cfg_attr(windows, windows_subsystem = "windows")]

use flate2::read::ZlibDecoder;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

struct Asset {
    name: &'static str,
    size: u64,
    digest: [u8; 32],
    compressed: &'static [u8],
}
include!(concat!(env!("OUT_DIR"), "/assets.rs"));

fn verify(dir: &Path) -> io::Result<()> {
    if !dir.symlink_metadata()?.is_dir() || fs::read_dir(dir)?.count() != FILES.len() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    for asset in FILES {
        let path = dir.join(asset.name);
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || meta.len() != asset.size {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut hash = Sha256::new();
        io::copy(&mut fs::File::open(path)?, &mut hash)?;
        if hash.finalize().as_slice() != asset.digest {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    Ok(())
}

// Publish complete, immutable bundles only. Never put user data in this folder.
fn prepare(root: &Path) -> io::Result<PathBuf> {
    let dir = root.join(ID);
    if !dir.try_exists()? {
        fs::create_dir_all(root)?;
        let stage = root.join(format!("{ID}-{}.tmp", std::process::id()));
        fs::create_dir(&stage)?;
        let result = (|| -> io::Result<()> {
            for asset in FILES {
                let mut file = fs::File::create_new(stage.join(asset.name))?;
                let mut decoder = ZlibDecoder::new(asset.compressed).take(asset.size + 1);
                if io::copy(&mut decoder, &mut file)? != asset.size {
                    return Err(io::ErrorKind::InvalidData.into());
                }
            }
            verify(&stage)?;
            fs::rename(&stage, &dir)
        })();
        if let Err(err) = result {
            let _ = fs::remove_dir_all(&stage);
            if !dir.try_exists()? {
                return Err(err);
            }
        }
    }
    verify(&dir)?;
    Ok(dir)
}

#[cfg(windows)]
fn run() -> Result<(), &'static str> {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or("无法访问当前用户的应用数据目录。")?;
    let dir = prepare(&local.join("LanXingNetwork").join("bundles")).map_err(|_| {
        "无法解压或校验桌面程序。请检查磁盘空间和当前账户写入权限，或重新下载完整桌面包。"
    })?;
    let mut child = std::process::Command::new(dir.join("lxseek-desktop.exe"))
        .current_dir(&dir)
        .spawn()
        .map_err(|_| "无法运行桌面程序，请确认已下载对应处理器架构的版本。")?;
    // Catch loader failures before Rust can display its own startup diagnostics.
    for _ in 0..50 {
        if let Some(status) = child.try_wait().map_err(|_| "无法确认桌面程序的启动状态。")? {
            if status.code().is_some_and(|code| code < 0) {
                return Err(
                    "桌面组件加载失败，请检查 Microsoft Visual C++ 运行库和 WebView2 Runtime。",
                );
            }
            if !status.success() {
                return Err("桌面程序启动失败，请检查应用数据目录或重新启动。");
            }
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Ok(())
}

#[cfg(windows)]
fn main() {
    if let Err(message) = run() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let text: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
        let title: Vec<u16> = "蓝星网络".encode_utf16().chain(Some(0)).collect();
        // SAFETY: null parent, both buffers are NUL-terminated and live throughout.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    panic!("Windows launcher requires Windows");
}

#[test]
fn extracts_once_and_rejects_tampering() {
    let root = std::env::temp_dir().join(format!("lxseek-test-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let dir = prepare(&root).unwrap();
    assert_eq!(prepare(&root).unwrap(), dir);
    fs::write(dir.join("lxseek.exe"), b"tampered").unwrap();
    assert!(prepare(&root).is_err());
    fs::remove_dir_all(root).unwrap();
}
