use super::{login_registration as receipt, render_macos_plist, AutostartStatus};
use receipt::Registration;
use std::{fs, io::{Read,Write}, path::{Path,PathBuf}};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};

fn effective_uid() -> u32 {
    extern "C" { fn geteuid() -> u32; }
    // SAFETY: no arguments, obtains current process identity only.
    unsafe { geteuid() }
}
fn plist_path() -> Result<PathBuf,String> {
    if effective_uid() == 0 { return Err("不允许以 root 注册用户登录启动".into()); }
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("无法核实用户目录")?);
    if !home.is_absolute() || safe_directory(&home) != Ok(true) { return Err("无法核实用户目录归属".into()); }
    Ok(home.join("Library").join("LaunchAgents").join("com.lxseek.desktop.plist"))
}
fn expected() -> Result<Vec<u8>,String> {
    let exe = std::env::current_exe().map_err(|_|"无法核实程序路径".to_string())?;
    let text = exe.to_str().ok_or("无法核实程序路径")?;
    if !exe.is_absolute() || text.chars().any(char::is_control) { return Err("无法核实程序路径".into()); }
    let value = render_macos_plist(text).into_bytes();
    if value.len() > 16*1024 { return Err("登录注册描述超出限制".into()); }
    Ok(value)
}
fn safe_directory(path:&Path) -> Result<bool,()> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() && m.uid() == effective_uid() && m.permissions().mode() & 0o022 == 0 => Ok(true),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound => Ok(false),
        _ => Err(()),
    }
}
fn parent_dirs(path:&Path, create:bool) -> Result<bool,()> {
    let parent=path.parent().ok_or(())?;
    let library=parent.parent().ok_or(())?;
    let home=library.parent().ok_or(())?;
    if !safe_directory(home)? { return Err(()); }
    if !safe_directory(library)? { return if create {Err(())} else {Ok(false)}; }
    if safe_directory(parent)? { return Ok(true); }
    if !create {return Ok(false);}
    // Never create missing HOME/Library recursively or follow a symlink.
    fs::DirBuilder::new().mode(0o700).create(parent).map_err(|_|())?;
    safe_directory(parent)
}
fn read(path:&Path, expected:&[u8]) -> Registration {
    match parent_dirs(path,false) {
        Ok(false) => return Registration::Absent,
        Err(()) => return Registration::Unknown,
        _ => (),
    }
    let metadata=match fs::symlink_metadata(path) {
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Registration::Absent,
        Ok(m) if m.is_file() && m.uid()==effective_uid() && m.permissions().mode()&0o022==0 && m.nlink()==1 && m.len() <= 16*1024=>m,
        _=>return Registration::Unknown,
    };
    // Darwin O_NOFOLLOW: never read a symlink reached by a racing path change.
    let f=match fs::OpenOptions::new().read(true).custom_flags(0x100).open(path){Ok(f)=>f,Err(_)=>return Registration::Unknown};
    let actual=match f.metadata(){Ok(m) if m.dev()==metadata.dev() && m.ino()==metadata.ino() && m.is_file() && m.uid()==effective_uid() && m.permissions().mode()&0o022==0 && m.nlink()==1 && m.len()<=16*1024=>m,_=>return Registration::Unknown};
    let mut bytes=Vec::new();
    if f.take(16*1024+1).read_to_end(&mut bytes).is_err() || bytes.len() as u64!=actual.len() {return Registration::Unknown;}
    receipt::classify(Ok(Some(bytes.as_slice())),expected)
}
fn status_of(registration:Registration)->AutostartStatus {
    AutostartStatus{supported:true,enabled:registration.enabled(),detail:if registration==Registration::Unknown{
        "当前用户 LaunchAgent 注册无法确认（可能存在其他配置或程序已移动）".into()
    }else{"当前用户 LaunchAgent 注册（不证明系统实际执行；非开机服务）".into()}}
}
pub fn status()->AutostartStatus{
    status_of(match(plist_path(),expected()){(Ok(p),Ok(e))=>read(&p,&e),_=>Registration::Unknown})
}
pub fn set_enabled(enabled:bool)->Result<AutostartStatus,String>{
    let path=plist_path()?;
    let expected=expected()?;
    let r=receipt::apply(enabled,||read(&path,&expected),|enable|{
        if enable {
            if !parent_dirs(&path,true).map_err(|_|"无法核实 LaunchAgents 目录")? {return Err("无法核实 LaunchAgents 目录".into());}
            // Never expose an incomplete plist at the launchd registration name.
            let mut entropy=[0u8;16];
            getrandom::getrandom(&mut entropy).map_err(|_|"无法创建私有注册草稿")?;
            let suffix=crate::hex_util::hex_lower(&entropy);
            let draft=path.with_file_name(format!(".lxseek-login-{suffix}.tmp"));
            let result=(||->Result<(),String>{
                let mut f=fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&draft)
                    .map_err(|_|"无法独占创建注册草稿")?;
                let prepared=f.write_all(&expected).and_then(|_|f.sync_all());
                drop(f);
                let installed=prepared.and_then(|_|fs::hard_link(&draft,&path));
                let cleaned=fs::remove_file(&draft);
                if installed.is_err() || cleaned.is_err() {return Err("登录注册提交未确认，请核对状态".into());}
                Ok(())
            })();
            result?;
        }else{
            if read(&path,&expected)!=Registration::Owned {return Err("注册描述已变化，未删除".into());}
            fs::remove_file(&path).map_err(|_|"移除注册描述失败")?;
        }
        Ok(())
    })?;
    Ok(status_of(r))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn synthetic_plist_readback_never_accepts_foreign_file_or_symlink() {
        let mut entropy=[0u8;16];getrandom::getrandom(&mut entropy).unwrap();
        let suffix=crate::hex_util::hex_lower(&entropy);
        let root=std::env::temp_dir().join(format!("lxseek-login-fixture-{suffix}"));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let library=root.join("Library");fs::DirBuilder::new().mode(0o700).create(&library).unwrap();
        let agents=library.join("LaunchAgents");
        let path=agents.join("com.lxseek.desktop.plist");
        let exact=render_macos_plist("/Applications/A&B/lxseek-desktop").into_bytes();
        assert_eq!(read(&path,&exact),Registration::Absent);
        assert!(parent_dirs(&path,true).unwrap());
        fs::write(&path,b"foreign").unwrap();
        assert_eq!(read(&path,&exact),Registration::Unknown);
        fs::write(&path,&exact).unwrap();
        assert_eq!(read(&path,&exact),Registration::Owned);
        fs::set_permissions(&path,fs::Permissions::from_mode(0o666)).unwrap();
        assert_eq!(read(&path,&exact),Registration::Unknown);
        fs::remove_file(&path).unwrap();
        let unrelated=root.join("unrelated");
        fs::write(&unrelated,&exact).unwrap();
        std::os::unix::fs::symlink(&unrelated,&path).unwrap();
        assert_eq!(read(&path,&exact),Registration::Unknown);
        assert_eq!(fs::read(unrelated).unwrap(),exact);
        fs::remove_file(&path).unwrap();
        fs::write(&path,&exact).unwrap();
        fs::set_permissions(&agents,fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(read(&path,&exact),Registration::Unknown);
        fs::set_permissions(&agents,fs::Permissions::from_mode(0o700)).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }
}

