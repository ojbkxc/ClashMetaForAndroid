//! Explicit user-manager service registration; never start a core, install a
//! system service, change lingering, run sudo, or claim service active = VPN Ready.
//! The API caller must obtain explicit user authorization and validate the
//! current profile under the same transition lock before calling enable.
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const UNIT: &str = "lxseek-desktop.service";
const MAX_READ: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Registration {
    NotInstalled, InstalledUnloaded, Disabled, RuntimeEnabled, Enabled, Unknown, Conflict,
}
impl Registration {
    pub(crate) fn wire(self) -> &'static str {
        match self {
            Self::NotInstalled => "not_installed",
            Self::InstalledUnloaded => "installed_unloaded",
            Self::Disabled => "disabled",
            Self::RuntimeEnabled => "runtime_enabled",
            Self::Enabled => "enabled",
            Self::Unknown => "unknown",
            Self::Conflict => "conflict",
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Status {
    pub registration: Registration,
    pub active: Option<bool>,
}
impl Status {
    pub(crate) fn unknown() -> Self { Self { registration: Registration::Unknown, active: None } }
    pub(crate) fn enabled(&self) -> Option<bool> {
        match self.registration {
            Registration::Enabled => Some(true),
            Registration::Disabled | Registration::RuntimeEnabled | Registration::NotInstalled => Some(false),
            _ => None,
        }
    }
}

pub(crate) struct UnitSpec {
    config_root: PathBuf,
    unit: PathBuf,
    content: String,
}

fn systemd_quote(path: &Path) -> Result<String, &'static str> {
    let text = path.to_str().ok_or("unsupported service path")?;
    if !path.is_absolute() || text.chars().any(char::is_control) {
        return Err("unsupported service path");
    }
    // systemd command quoting, NOT shell quoting: percent specifiers and
    // environment expansion must not alter a literal executable/data path.
    let mut value = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => value.push_str("\\\\"),
            '"' => value.push_str("\\\""),
            '%' => value.push_str("%%"),
            '$' => value.push_str("$$"),
            _ => value.push(c),
        }
    }
    value.push('"');
    Ok(value)
}

impl UnitSpec {
    pub(crate) fn new(config_root: PathBuf, executable: &Path, data_dir: &Path) -> Result<Self, &'static str> {
        if !config_root.is_absolute() || !config_root.to_str().is_some_and(|p| !p.chars().any(char::is_control)) { return Err("unsupported service config path"); }
        let exe = systemd_quote(executable)?;
        let data = systemd_quote(data_dir)?;
        let content = format!("[Unit]\nDescription=LanXing Network user proxy service\nStartLimitIntervalSec=60\nStartLimitBurst=3\n\n[Service]\nType=simple\nExecStart={exe} --service --data-dir {data}\nRestart=on-failure\nRestartSec=3\nKillMode=control-group\nKillSignal=SIGTERM\nTimeoutStopSec=15\n\n[Install]\nWantedBy=default.target\n");
        if content.len() > MAX_READ { return Err("service unit too large"); }
        let unit = config_root.join("systemd/user").join(UNIT);
        Ok(Self { config_root, unit, content })
    }

    pub(crate) fn current(data_dir: &Path) -> Result<Self, &'static str> {
        if effective_uid() == 0 { return Err("user service registration unavailable as root"); }
        let exe = std::env::current_exe().map_err(|_| "service executable unavailable")?
            .canonicalize().map_err(|_| "service executable unavailable")?;
        if !exe.is_file() { return Err("service executable unavailable"); }
        let data = data_dir.canonicalize().map_err(|_| "service data unavailable")?;
        let config = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty())
            .map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .ok_or("service config path unavailable")?;
        Self::new(config, &exe, &data)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LocalUnit { Absent, Exact, Conflict }

fn read_limited(file: fs::File) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    file.take((MAX_READ + 1) as u64).read_to_end(&mut output)?;
    if output.len() > MAX_READ { return Err(io::Error::other("service data too large")); }
    Ok(output)
}

fn effective_uid() -> u32 {
    extern "C" { fn geteuid() -> u32; }
    // SAFETY: pure process identity query, no credential or privilege change.
    unsafe { geteuid() }
}

fn checked_parent(spec: &UnitSpec, create: bool) -> Result<PathBuf, &'static str> {
    if create { fs::create_dir_all(&spec.config_root).map_err(|_| "service config path unavailable")?; }
    let root = spec.config_root.canonicalize().map_err(|_| "service config path unavailable")?;
    let mut parent = root;
    for name in ["systemd", "user"] {
        parent.push(name);
        if create && matches!(fs::symlink_metadata(&parent), Err(e) if e.kind() == io::ErrorKind::NotFound) {
            let mut builder = fs::DirBuilder::new(); builder.mode(0o700);
            builder.create(&parent).map_err(|_| "service directory unavailable")?;
        }
        let meta = fs::symlink_metadata(&parent).map_err(|_| "service directory unavailable")?;
        if !meta.is_dir() || meta.uid() != effective_uid() || meta.permissions().mode() & 0o022 != 0 {
            return Err("service directory ownership unconfirmed");
        }
    }
    Ok(parent)
}

fn local_unit(spec: &UnitSpec) -> Result<LocalUnit, &'static str> {
    let meta = match fs::symlink_metadata(&spec.unit) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(LocalUnit::Absent),
        Err(_) => return Err("service unit unreadable"),
    };
    if checked_parent(spec, false).is_err() || !meta.is_file() || meta.uid() != effective_uid() || meta.permissions().mode() & 0o022 != 0 { return Ok(LocalUnit::Conflict); }
    let bytes = read_limited(fs::File::open(&spec.unit).map_err(|_| "service unit unreadable")?)
        .map_err(|_| "service unit unreadable")?;
    if bytes == spec.content.as_bytes() { Ok(LocalUnit::Exact) }
    else { Ok(LocalUnit::Conflict) }
}

fn install_new(spec: &UnitSpec) -> Result<(), &'static str> {
    let parent = checked_parent(spec, true)?;
    // Exclusive creation: never replace another unit, symlink, or edited unit.
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600)
        .open(&spec.unit).map_err(|_| "service unit already exists or unavailable")?;
    file.write_all(spec.content.as_bytes()).and_then(|_| file.sync_all())
        .map_err(|_| "service unit write unconfirmed")?;
    fs::File::open(&parent).and_then(|dir| dir.sync_all()).map_err(|_| "service unit sync unconfirmed")?;
    if local_unit(spec)? != LocalUnit::Exact { return Err("service unit readback mismatch"); }
    Ok(())
}

struct Reply { ok: bool, text: String }
trait Runner { fn call(&mut self, args: &[&str]) -> Result<Reply, &'static str>; }
struct Systemctl;
impl Runner for Systemctl {
    fn call(&mut self, args: &[&str]) -> Result<Reply, &'static str> {
        // Only local, user-level systemctl; no PATH-selected executable.
        let exe = ["/usr/bin/systemctl", "/bin/systemctl", "/run/current-system/sw/bin/systemctl"]
            .into_iter().find(|p| Path::new(p).is_file()).ok_or("systemd user manager unavailable")?;
        run_bounded(exe, args)
    }
}

fn run_bounded(exe: &str, args: &[&str]) -> Result<Reply, &'static str> {
        let mut child = Command::new(exe).args(args).env("LC_ALL", "C")
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
            .spawn().map_err(|_| "systemd user command unavailable")?;
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let mut text = Vec::new();
                    child.stdout.take().ok_or("systemd user response unavailable")?.take((MAX_READ + 1) as u64)
                        .read_to_end(&mut text).map_err(|_| "systemd user response unreadable")?;
                    if text.len() > MAX_READ { return Err("systemd user response too large"); }
                    let text = String::from_utf8(text).map_err(|_| "systemd user response invalid")?;
                    return Ok(Reply { ok: status.success(), text });
                }
                Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
                _ => {
                    let _ = child.kill();
                    // Exact owned command. Do not block the manager indefinitely.
                    let deadline = Instant::now() + Duration::from_millis(250);
                    while Instant::now() < deadline {
                        if matches!(child.try_wait(), Ok(Some(_))) { break; }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    return Err("systemd user command unconfirmed");
                }
            }
        }
}

const SHOW: &[&str] = &["--user", "--no-pager", "--no-ask-password", "show", "--all",
    "--property=LoadState,UnitFileState,ActiveState,SubState,FragmentPath,DropInPaths,NeedDaemonReload,MainPID", UNIT];
fn properties(reply: &Reply) -> Option<BTreeMap<&str,&str>> {
    if reply.text.len() > MAX_READ { return None; }
    let mut fields = BTreeMap::new();
    for line in reply.text.lines() {
        let (key, value) = line.split_once('=')?;
        if !matches!(key, "LoadState" | "UnitFileState" | "ActiveState" | "SubState" | "FragmentPath" |
            "DropInPaths" | "NeedDaemonReload" | "MainPID") || fields.insert(key,value).is_some() { return None; }
    }
    (fields.len() == 8).then_some(fields)
}

fn status(spec: &UnitSpec, runner: &mut impl Runner) -> Status {
    let Ok(local) = local_unit(spec) else { return Status::unknown(); };
    if local == LocalUnit::Conflict { return Status { registration: Registration::Conflict, active: None }; }
    let Ok(reply) = runner.call(SHOW) else { return Status::unknown(); };
    let Some(p) = properties(&reply) else { return Status::unknown(); };
    if p["LoadState"] == "not-found" && p["ActiveState"] == "inactive" && p["FragmentPath"].is_empty() &&
        p["DropInPaths"].is_empty() && p["MainPID"] == "0" && p["SubState"] == "dead" &&
        matches!(p["UnitFileState"], "" | "not-found") {
        return Status { registration: if local == LocalUnit::Absent { Registration::NotInstalled }
            else { Registration::InstalledUnloaded }, active: Some(false) };
    }
    if !reply.ok || p["LoadState"] != "loaded" { return Status::unknown(); }
    let same_fragment = Path::new(p["FragmentPath"]) == spec.unit.as_path()
        || (fs::canonicalize(p["FragmentPath"]).ok().zip(fs::canonicalize(&spec.unit).ok())
            .is_some_and(|(a,b)| a == b));
    if local != LocalUnit::Exact || !same_fragment || !p["DropInPaths"].is_empty() {
        return Status { registration: Registration::Conflict, active: None };
    }
    if p["NeedDaemonReload"] != "no" { return Status::unknown(); }
    let active = match (p["ActiveState"], p["SubState"], p["MainPID"].parse::<u32>().ok()) {
        ("active", "running", Some(pid)) if pid > 0 => Some(true),
        ("inactive" | "failed", _, Some(0)) => Some(false),
        _ => None,
    };
    let registration = match p["UnitFileState"] {
        "enabled" => Registration::Enabled,
        "disabled" => Registration::Disabled,
        "enabled-runtime" => Registration::RuntimeEnabled,
        _ => Registration::Conflict,
    };
    Status { registration, active }
}

fn desktop_entry_present(spec: &UnitSpec) -> Result<bool, &'static str> {
    match fs::symlink_metadata(spec.config_root.join("autostart/lxseek-desktop.desktop")) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err("desktop login startup unknown"),
    }
}

fn mutate(spec: &UnitSpec, runner: &mut impl Runner, enabled: bool, authorized: bool, valid_profile: bool) -> Result<Status, &'static str> {
    if !authorized { return Err("explicit user service authorization required"); }
    if enabled && !valid_profile { return Err("valid active profile required"); }
    if enabled && desktop_entry_present(spec)? { return Err("disable desktop login startup first"); }
    let before = status(spec, runner);
    if before.registration == Registration::NotInstalled && !enabled { return Ok(before); }
    if !matches!(before.registration, Registration::NotInstalled | Registration::InstalledUnloaded |
        Registration::Enabled | Registration::Disabled | Registration::RuntimeEnabled) {
        return Err("user service ownership or status unconfirmed");
    }
    if enabled && before.registration == Registration::NotInstalled { install_new(spec)?; }
    if local_unit(spec)? != LocalUnit::Exact { return Err("user service unit ownership unconfirmed"); }
    // Only enable/disable activation at the NEXT user manager lifecycle; no
    // --now/start/stop, no lingering, no system service or privilege change.
    let reload = runner.call(&["--user", "--no-pager", "--no-ask-password", "daemon-reload"])?;
    if !reload.ok { return Err("user service daemon reload unconfirmed"); }
    let ready = status(spec, runner);
    if !matches!(ready.registration, Registration::Enabled | Registration::Disabled | Registration::RuntimeEnabled) {
        return Err("user service effective unit unconfirmed");
    }
    let action = if enabled { "enable" } else { "disable" };
    let result = runner.call(&["--user", "--no-pager", "--no-ask-password", action, UNIT])?;
    if !result.ok { return Err("user service registration unconfirmed"); }
    let after = status(spec, runner);
    if (enabled && after.registration == Registration::Enabled) || (!enabled && after.registration == Registration::Disabled) { Ok(after) }
    else { Err("user service registration readback unconfirmed") }
}

fn parse_linger(reply: Reply) -> Option<bool> {
    if !reply.ok { return None; }
    match reply.text.trim() { "yes" => Some(true), "no" => Some(false), _ => None }
}

/// Observation only. Never calls enable-linger; enabled user units start at
/// machine boot only if the user's manager is already configured to linger.
#[cfg(not(test))]
pub(crate) fn linger_enabled(_data_dir: &Path) -> Option<bool> {
    let uid = effective_uid();
    if uid == 0 { return None; }
    let exe = ["/usr/bin/loginctl", "/bin/loginctl", "/run/current-system/sw/bin/loginctl"]
        .into_iter().find(|p| Path::new(p).is_file())?;
    let uid = uid.to_string();
    parse_linger(run_bounded(exe, &["--no-pager", "--no-ask-password", "show-user", &uid,
        "--property=Linger", "--value"]).ok()?)
}

#[cfg(not(test))]
pub(crate) fn query(data_dir: &Path) -> Status {
    UnitSpec::current(data_dir).map(|spec| status(&spec, &mut Systemctl)).unwrap_or_else(|_| Status::unknown())
}

#[cfg(not(test))]
pub(crate) fn set_enabled(data_dir: &Path, enabled: bool, authorized: bool, valid_profile: bool) -> Result<Status, &'static str> {
    if !authorized || (enabled && !valid_profile) { return Err("explicit user authorization and valid active profile required"); }
    let spec = UnitSpec::current(data_dir)?;
    mutate(&spec, &mut Systemctl, enabled, authorized, valid_profile)
}

fn allow_desktop_login_with(spec: &UnitSpec, runner: &mut impl Runner) -> bool {
    // No local owned unit: lack of a user manager must not disable ordinary
    // XDG login registration. But a known divergent/foreign unit is a conflict.
    match local_unit(spec) {
        Ok(LocalUnit::Absent) => matches!(status(spec, runner).registration, Registration::NotInstalled | Registration::Unknown),
        Ok(LocalUnit::Exact) => {
            let live = status(spec, runner);
            live.registration == Registration::Disabled && live.active == Some(false)
        }
        _ => false,
    }
}

#[cfg(not(test))]
pub(crate) fn allow_desktop_login(data_dir: &Path) -> bool {
    UnitSpec::current(data_dir).is_ok_and(|spec| allow_desktop_login_with(&spec, &mut Systemctl))
}

#[cfg(not(test))]
pub(crate) fn desktop_login_conflict(data_dir: &Path) -> Option<bool> {
    UnitSpec::current(data_dir).ok().and_then(|spec| desktop_entry_present(&spec).ok())
}

// Test builds never reach a real systemctl or loginctl through API entry
// points. A scope-keyed fake owns only synthetic data directories.
#[cfg(test)]
struct TestRunner { unit: PathBuf, enabled: bool, active: bool, calls: Vec<Vec<String>> }
#[cfg(test)]
impl Runner for TestRunner {
    fn call(&mut self, args: &[&str]) -> Result<Reply, &'static str> {
        self.calls.push(args.iter().map(|s| s.to_string()).collect());
        match args.get(3).copied() {
            Some("show") => {
                let installed = self.unit.is_file();
                Ok(Reply {ok:installed,text:format!(
                    "LoadState={}\nUnitFileState={}\nActiveState={}\nSubState={}\nFragmentPath={}\nDropInPaths=\nNeedDaemonReload=no\nMainPID={}\n",
                    if installed {"loaded"} else {"not-found"},
                    if !installed {""} else if self.enabled {"enabled"} else {"disabled"},
                    if self.active {"active"} else {"inactive"},
                    if self.active {"running"} else {"dead"},
                    if installed {self.unit.to_str().unwrap_or("")} else {""},
                    if self.active {42} else {0})})
            }
            Some("daemon-reload") => Ok(Reply {ok:true,text:String::new()}),
            Some("enable") | Some("disable") => {
                if !self.unit.is_file() { return Err("fixture unit missing"); }
                self.enabled = args[3] == "enable";
                Ok(Reply {ok:true,text:String::new()})
            }
            _ => panic!("unexpected fixture command"),
        }
    }
}
#[cfg(test)]
struct TestBackend { spec: UnitSpec, runner: TestRunner }
#[cfg(test)]
static BACKENDS: std::sync::Mutex<BTreeMap<PathBuf, TestBackend>> = std::sync::Mutex::new(BTreeMap::new());
#[cfg(test)]
pub(crate) struct ApiFixture(PathBuf);
#[cfg(test)]
impl ApiFixture {
    pub(crate) fn new(data_dir: &Path) -> Self {
        let config = data_dir.join("synthetic-user-config");
        let spec = UnitSpec::new(config, Path::new("/opt/fixture/lxseek"), data_dir).unwrap();
        let runner = TestRunner {unit:spec.unit.clone(),enabled:false,active:false,calls:Vec::new()};
        assert!(BACKENDS.lock().unwrap().insert(data_dir.to_path_buf(),TestBackend{spec,runner}).is_none());
        Self(data_dir.to_path_buf())
    }
    pub(crate) fn calls(&self) -> Vec<Vec<String>> {
        BACKENDS.lock().unwrap()[&self.0].runner.calls.clone()
    }
    pub(crate) fn simulate_active(&self) { BACKENDS.lock().unwrap().get_mut(&self.0).unwrap().runner.active = true; }
}
#[cfg(test)]
impl Drop for ApiFixture { fn drop(&mut self) { BACKENDS.lock().unwrap().remove(&self.0); } }
#[cfg(test)]
pub(crate) fn query(data_dir:&Path)->Status {
    BACKENDS.lock().unwrap().get_mut(data_dir).map(|b|status(&b.spec,&mut b.runner)).unwrap_or_else(Status::unknown)
}
#[cfg(test)]
pub(crate) fn linger_enabled(data_dir:&Path)->Option<bool> {
    BACKENDS.lock().unwrap().contains_key(data_dir).then_some(false)
}
#[cfg(test)]
pub(crate) fn desktop_login_conflict(data_dir:&Path)->Option<bool> {
    BACKENDS.lock().unwrap().get(data_dir).and_then(|b|desktop_entry_present(&b.spec).ok())
}
#[cfg(test)]
pub(crate) fn allow_desktop_login(data_dir:&Path)->bool {
    BACKENDS.lock().unwrap().get_mut(data_dir).is_some_and(|b|allow_desktop_login_with(&b.spec,&mut b.runner))
}
#[cfg(test)]
pub(crate) fn set_enabled(data_dir:&Path,enabled:bool,authorized:bool,valid_profile:bool)->Result<Status,&'static str> {
    let mut map=BACKENDS.lock().map_err(|_|"fixture unavailable")?;
    let b=map.get_mut(data_dir).ok_or("fixture unavailable")?;
    mutate(&b.spec,&mut b.runner,enabled,authorized,valid_profile)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Fixture { directory: PathBuf, spec: UnitSpec }
    impl Fixture {
        fn new() -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let directory = std::env::temp_dir().join(format!("lxseek-systemd-fixture-{}-{}",std::process::id(),SEQ.fetch_add(1,Ordering::Relaxed)));
            fs::create_dir(&directory).unwrap();
            let spec = UnitSpec::new(directory.clone(), Path::new("/opt/fixture %$ \"app\"/lxseek"), Path::new("/home/test/data %$")).unwrap();
            Self { directory, spec }
        }
    }
    impl Drop for Fixture { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.directory); } }

    #[derive(Default)]
    struct Fake { replies: VecDeque<Result<Reply,&'static str>>, calls: Vec<Vec<String>> }
    impl Runner for Fake {
        fn call(&mut self,args:&[&str])->Result<Reply,&'static str>{
            self.calls.push(args.iter().map(|s|s.to_string()).collect());
            self.replies.pop_front().expect("unexpected command")
        }
    }
    fn ok() -> Result<Reply, &'static str> { Ok(Reply { ok:true,text:String::new() }) }
    fn show(load:&str, unit:&str, active:&str, sub:&str, fragment:&str, dropins:&str, reload:&str, pid:u32)->Result<Reply,&'static str> {
        Ok(Reply { ok:load!="not-found",text:format!("LoadState={load}\nUnitFileState={unit}\nActiveState={active}\nSubState={sub}\nFragmentPath={fragment}\nDropInPaths={dropins}\nNeedDaemonReload={reload}\nMainPID={pid}\n") })
    }
    fn absent()->Result<Reply,&'static str>{show("not-found","","inactive","dead","","","no",0)}
    fn loaded(spec:&UnitSpec,enabled:bool,active:bool)->Result<Reply,&'static str>{
        show("loaded",if enabled{"enabled"}else{"disabled"},if active{"active"}else{"inactive"},
            if active{"running"}else{"dead"},spec.unit.to_str().unwrap(),"","no",if active{42}else{0})
    }
    fn fake(v:Vec<Result<Reply,&'static str>>)->Fake{Fake{replies:v.into(),calls:Vec::new()}}

    #[test]
    fn authorization_and_profile_gate_precede_all_commands_and_writes(){
        let fixture=Fixture::new();let mut runner=Fake::default();
        assert!(mutate(&fixture.spec,&mut runner,true,false,true).is_err());
        assert!(mutate(&fixture.spec,&mut runner,true,true,false).is_err());
        assert!(mutate(&fixture.spec,&mut runner,false,false,true).is_err());
        assert!(runner.calls.is_empty());
        assert!(!fixture.spec.unit.exists());
    }
    #[test]
    fn not_installed_is_distinct_from_no_user_manager(){
        let f=Fixture::new();
        let status_absent=status(&f.spec,&mut fake(vec![absent()]));
        assert_eq!(status_absent.registration,Registration::NotInstalled);
        assert_eq!(status_absent.active,Some(false));
        assert_eq!(status(&f.spec,&mut fake(vec![Err("bus unavailable")])),Status::unknown());
        assert!(!f.spec.unit.exists());
    }
    #[test]
    fn enable_installs_exact_unit_and_confirms_persistent_registration_without_start(){
        let f=Fixture::new();
        let mut r=fake(vec![absent(),ok(),loaded(&f.spec,false,false),ok(),loaded(&f.spec,true,false)]);
        let after=mutate(&f.spec,&mut r,true,true,true).unwrap();
        assert_eq!(after.registration,Registration::Enabled); assert_eq!(after.active,Some(false));
        assert_eq!(fs::read_to_string(&f.spec.unit).unwrap(),f.spec.content);
        assert_eq!(fs::metadata(&f.spec.unit).unwrap().permissions().mode()&0o777,0o600);
        assert_eq!(r.calls.iter().map(|v|v[3].as_str()).collect::<Vec<_>>(),["show","daemon-reload","show","enable","show"]);
        assert!(r.calls.iter().all(|items|items[0]=="--user" && !items.iter().any(|v|v=="--now"||v=="start"||v=="sudo")));
        assert!(r.replies.is_empty());
    }
    #[test]
    fn disable_keeps_active_process_and_exact_unit_no_stop(){
        let f=Fixture::new();install_new(&f.spec).unwrap();
        let mut r=fake(vec![loaded(&f.spec,true,true),ok(),loaded(&f.spec,true,true),ok(),loaded(&f.spec,false,true)]);
        let after=mutate(&f.spec,&mut r,false,true,false).unwrap();
        assert_eq!(after.registration,Registration::Disabled); assert_eq!(after.active,Some(true));
        assert!(f.spec.unit.is_file()); assert!(r.calls.iter().all(|args|!args.iter().any(|a|a=="stop"||a=="--now")));
    }
    #[test]
    fn alien_unit_or_drop_in_never_overwritten(){
        let f=Fixture::new();fs::create_dir_all(f.spec.unit.parent().unwrap()).unwrap();
        fs::write(&f.spec.unit,"external").unwrap();
        let mut r=Fake::default();assert!(mutate(&f.spec,&mut r,true,true,true).is_err());
        assert_eq!(fs::read_to_string(&f.spec.unit).unwrap(),"external");assert!(r.calls.is_empty());
        fs::remove_file(&f.spec.unit).unwrap();install_new(&f.spec).unwrap();
        let foreign=show("loaded","enabled","inactive","dead",f.spec.unit.to_str().unwrap(),"/foreign/dropin.conf","no",0);
        let mut r=fake(vec![foreign]);assert!(mutate(&f.spec,&mut r,false,true,true).is_err());
        assert_eq!(r.calls.len(),1);
    }
    #[test]
    fn no_false_registration_when_command_succeeds_but_readback_disagrees(){
        let f=Fixture::new();let mut r=fake(vec![absent(),ok(),loaded(&f.spec,false,false),ok(),loaded(&f.spec,false,false)]);
        assert!(mutate(&f.spec,&mut r,true,true,true).is_err());
        assert!(f.spec.unit.is_file());
        // Do not auto-rollback or start a second manager after an unconfirmed receipt.
        assert_eq!(r.calls.len(),5);
    }
    #[test]
    fn actual_bounded_command_receipt_and_linger_parser(){
        let exe = ["/usr/bin/printf","/bin/printf"].into_iter().find(|p|Path::new(p).is_file()).expect("printf fixture");
        let yes=run_bounded(exe,&["%s","yes"]).unwrap();
        assert_eq!(parse_linger(yes),Some(true));
        let no=run_bounded(exe,&["%s","no"]).unwrap();
        assert_eq!(parse_linger(no),Some(false));
        let ambiguous=run_bounded(exe,&["%s","invalid"]).unwrap();
        assert_eq!(parse_linger(ambiguous),None);
    }

    #[test]
    fn literal_paths_are_not_shell_or_systemd_expansion(){
        let f=Fixture::new();
        assert!(f.spec.content.contains("%%$$"));
        assert!(f.spec.content.contains("\\\"app\\\""));
        assert!(f.spec.content.contains("--service --data-dir"));
        assert!(!f.spec.content.contains("sudo")&&!f.spec.content.contains("--now"));
        assert!(systemd_quote(Path::new("relative")).is_err());
        assert!(systemd_quote(Path::new("/tmp/a\nb")).is_err());
        assert!(properties(&Reply {ok:true,text:"LoadState=loaded\nLoadState=not-found\n".into()}).is_none());
    }
}
