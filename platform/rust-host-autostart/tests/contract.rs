use lxseek_rust_host_autostart::*;
use lxseek_rust_module_lifecycle::{Desired, Digest, Intent, Manager, OpaqueId, Owner};

fn id(n: u8) -> OpaqueId {
    OpaqueId::new([n; 16]).unwrap()
}
fn digest(n: u8) -> Digest {
    Digest::new([n; 32]).unwrap()
}
fn owner(n: u8) -> Owner {
    Owner {
        boot: id(31),
        nonce: id(n),
        serial: 1,
    }
}
fn intent() -> Intent {
    Intent::initial().claim(owner(1), Manager::Enabled).unwrap()
}
const SID: &str = "S-1-5-21-12345-23456-34567-1001";
fn make(platform: Platform) -> Launcher {
    let (path, principal) = match platform {
        Platform::LinuxUser => ("/home/fixture/Blue Star/lxseek-managed-host", None),
        Platform::LinuxSystemHeadless => ("/opt/Blue Star/lxseek-managed-host", None),
        Platform::WindowsLogonTask => (
            r"C:\Users\Fixture\Blue Star\LxseekManagedHost.exe",
            Some(SID),
        ),
        Platform::WindowsService => (r"C:\Program Files\Blue Star\LxseekManagedService.exe", None),
        Platform::MacLaunchAgent => ("/Applications/Blue Star.app", None),
    };
    Launcher::new(
        platform,
        path.into(),
        principal.map(str::to_owned),
        digest(1),
        id(2),
    )
    .unwrap()
}
fn obs(l: &Launcher, p: Preference, i: Intent, reg: Registration) -> Observation {
    Observation {
        scope: Scope::from_current(l, p, i).unwrap(),
        sequence: 1,
        observed_at_ms: 100,
        capability: Capability::Authorized,
        registration: reg,
        settled_operation: None,
    }
}
fn owned(l: &Launcher, enabled: bool) -> Registration {
    Registration::Owned {
        descriptor: l.descriptor(enabled),
        actual_enabled: enabled,
        unique: true,
        complete_effective_policy: true,
    }
}
fn platforms() -> [Platform; 5] {
    [
        Platform::LinuxUser,
        Platform::LinuxSystemHeadless,
        Platform::WindowsLogonTask,
        Platform::WindowsService,
        Platform::MacLaunchAgent,
    ]
}

#[test]
fn default_on_is_not_registration_or_engine_resume_permission() {
    let p = Preference::after_product_authorization();
    assert!(p.enabled());
    let i = intent();
    assert!(!resume_policy_allows_consideration(p, i));
    for platform in platforms() {
        let l = make(platform);
        let mut o = obs(&l, p, i, Registration::Absent);
        o.capability = Capability::Unsupported;
        assert_eq!(status(&l, p, i, &o, 101), Status::Unsupported);
        assert!(matches!(
            plan(&l, p, i, &o, id(3), 101),
            Err(Error::Unsupported)
        ));
        o.capability = Capability::NeedsPermission;
        assert_eq!(status(&l, p, i, &o, 101), Status::PermissionRequired);
        assert!(matches!(
            plan(&l, p, i, &o, id(3), 101),
            Err(Error::PermissionRequired)
        ));
        o.capability = Capability::Authorized;
        assert_eq!(status(&l, p, i, &o, 101), Status::AwaitingRegistration);
        assert!(!resume_policy_allows_consideration(p, i));
    }
    let opted = Intent {
        desired: Desired::Running { config: digest(3) },
        resume_on_boot: true,
        ..i
    };
    assert!(resume_policy_allows_consideration(p, opted));
    let off = p.change(1, false).unwrap();
    assert!(!resume_policy_allows_consideration(off, opted));
    assert_eq!(p.change(2, false), Err(Error::Stale));
    assert_eq!(p.change(1, true), Err(Error::NoChange));
    assert_eq!(Preference::from_persisted(0, true), Err(Error::Invalid));
}

#[test]
fn linux_templates_non_privileged_and_no_restart_or_linger_mutation() {
    for platform in [Platform::LinuxUser, Platform::LinuxSystemHeadless] {
        let l = make(platform);
        let on = l.descriptor(true);
        let off = l.descriptor(false);
        assert_eq!(on.artifact(), off.artifact()); // manager enablement is separate
        match on.artifact() {
            Artifact::Systemd { unit_name, unit } => {
                assert_eq!(*unit_name, "lxseek-managed-host.service");
                assert!(unit.contains("Type=exec"));
                assert!(unit.contains("Restart=no\nNoNewPrivileges=yes"));
                assert!(
                    unit.contains("ExecStart=\"")
                        && unit.contains("Blue Star/lxseek-managed-host\"")
                );
                assert!(
                    !unit.contains("ExecStop=")
                        && !unit.contains("Environment=")
                        && !unit.contains("Capabilities=")
                        && !unit.contains("linger")
                        && !unit.contains("sudo")
                        && !unit.contains("sh -c")
                );
                if platform == Platform::LinuxUser {
                    assert!(unit.contains("WantedBy=default.target"));
                    assert!(!unit.contains("User="));
                } else {
                    assert!(unit.contains("User=lxseek-host\nGroup=lxseek-host"));
                    assert!(unit.contains("WantedBy=multi-user.target"));
                }
            }
            _ => panic!(),
        }
    }
}

#[test]
fn windows_task_user_token_and_scm_least_privilege_and_manual_off() {
    let l = make(Platform::WindowsLogonTask);
    let on = l.descriptor(true);
    let Artifact::WindowsTask { task_name, xml } = on.artifact() else {
        panic!()
    };
    assert_eq!(*task_name, r"\BlueStarNetwork-ManagedHost");
    assert_eq!(xml.matches(&format!("<UserId>{SID}</UserId>")).count(), 2);
    for expected in [
        "<LogonType>InteractiveToken</LogonType>",
        "<RunLevel>LeastPrivilege</RunLevel>",
        "<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>",
        "<Hidden>false</Hidden>",
    ] {
        assert!(xml.contains(expected));
    }
    for forbidden in [
        "<BootTrigger",
        "HighestAvailable",
        "<Arguments>",
        "<Password>",
        "<RestartOnFailure",
        "<ComHandler",
    ] {
        assert!(!xml.contains(forbidden));
    }
    assert!(
        matches!(l.descriptor(false).artifact(),Artifact::WindowsTask {xml,..} if xml.contains("<Enabled>false</Enabled>"))
    );
    let l = make(Platform::WindowsService);
    for (enabled, expected) in [(true, ScmStartType::Auto), (false, ScmStartType::Demand)] {
        let d = l.descriptor(enabled);
        let Artifact::WindowsScm {
            binary_path_name,
            service_type,
            account,
            start_type,
            ..
        } = d.artifact()
        else {
            panic!()
        };
        assert_eq!(*service_type, ScmServiceType::OwnProcess);
        assert_eq!(*account, ScmAccount::LocalService);
        assert_eq!(*start_type, expected);
        assert_eq!(
            binary_path_name,
            "\"C:\\Program Files\\Blue Star\\LxseekManagedService.exe\""
        );
    }
}

#[test]
fn mac_signed_bundle_agent_no_keepalive_or_root_daemon() {
    let l = make(Platform::MacLaunchAgent);
    let d = l.descriptor(true);
    let Artifact::MacAgent { label, plist } = d.artifact() else {
        panic!()
    };
    assert_eq!(*label, "com.lxseek.network.managed-host");
    assert!(
        plist.contains("<key>BundleProgram</key><string>Contents/MacOS/LxseekManagedHost</string>")
    );
    assert!(
        plist.contains("<key>RunAtLoad</key><true/>")
            && plist.contains("<key>KeepAlive</key><false/>")
    );
    assert!(
        !plist.contains("UserName")
            && !plist.contains("EnvironmentVariables")
            && !plist.contains("ProgramArguments")
            && !plist.contains("LaunchDaemon")
    );
    assert_eq!(d.artifact(), l.descriptor(false).artifact());
}

#[test]
fn paths_and_principals_cannot_inject_commands_or_redirect_launcher_role() {
    for path in [
        "relative/lxseek-managed-host",
        "/a/../lxseek-managed-host",
        "/a//lxseek-managed-host",
        "/tmp/%n/lxseek-managed-host",
        "/tmp/${HOME}/lxseek-managed-host",
        "/tmp/abc\nExecStart=x/lxseek-managed-host",
        "/a/a;sh/lxseek-managed-host",
        "/bin/sh",
        "/tmp/\"quote/lxseek-managed-host",
        "/tmp/ trailing /lxseek-managed-host",
    ] {
        assert!(
            Launcher::new(Platform::LinuxUser, path.into(), None, digest(1), id(2)).is_err(),
            "{path:?}"
        );
    }
    for path in [
        r"\server\share\LxseekManagedService.exe",
        r"C:LxseekManagedService.exe",
        r"C:\..\LxseekManagedService.exe",
        r"C:\x:stream\LxseekManagedService.exe",
        r"C:\NUL.txt\LxseekManagedService.exe",
        r"C:\COM¹\LxseekManagedService.exe",
        r"C:\dir.\LxseekManagedService.exe",
        r"C:\dir \LxseekManagedService.exe",
        r"C:\dir\LxseekManagedHost.exe",
        r"C:\dir\cmd.exe",
        r"C:\x%PATH%\LxseekManagedService.exe",
    ] {
        assert!(
            Launcher::new(
                Platform::WindowsService,
                path.into(),
                None,
                digest(1),
                id(2)
            )
            .is_err(),
            "{path:?}"
        );
    }
    for sid in [
        "S-1-5-18",
        "S-1-5-32-544",
        "S-1-5-21-1-2-3-500",
        "S-1-5-21-1-2-3-1001&<x",
        "S-1-5-21-1-2-3-4294967296",
        "S-1-5-21-1-2-3-01001",
    ] {
        assert!(Launcher::new(
            Platform::WindowsLogonTask,
            r"C:\Program Files\LxseekManagedHost.exe".into(),
            Some(sid.into()),
            digest(1),
            id(2)
        )
        .is_err());
    }
    assert!(Launcher::new(
        Platform::MacLaunchAgent,
        "/Applications/../Fake.app".into(),
        None,
        digest(1),
        id(2)
    )
    .is_err());
    assert!(Launcher::new(
        Platform::WindowsService,
        r"C:\LxseekManagedService.exe".into(),
        Some(SID.into()),
        digest(1),
        id(2)
    )
    .is_err());
    let safe = Launcher::new(
        Platform::LinuxUser,
        "/home/用户/Blue+Star/lxseek-managed-host".into(),
        None,
        digest(1),
        id(2),
    )
    .unwrap();
    let rendered = format!("{:?}", safe.descriptor(true));
    assert!(!rendered.contains("用户") && !rendered.contains("/home/"));
}

#[test]
fn enabled_only_after_exact_owned_effective_readback_and_no_duplicates() {
    let l = make(Platform::LinuxUser);
    let p = Preference::after_product_authorization();
    let i = intent();
    let mut o = obs(&l, p, i, owned(&l, true));
    assert_eq!(status(&l, p, i, &o, 100), Status::Enabled);
    o.registration = Registration::Owned {
        descriptor: l.descriptor(true),
        actual_enabled: true,
        unique: false,
        complete_effective_policy: true,
    };
    assert_eq!(status(&l, p, i, &o, 100), Status::Conflict);
    o.registration = Registration::Owned {
        descriptor: l.descriptor(true),
        actual_enabled: true,
        unique: true,
        complete_effective_policy: false,
    };
    assert_eq!(status(&l, p, i, &o, 100), Status::Conflict);
    let Artifact::Systemd { unit_name, unit } = l.descriptor(true).artifact().clone() else {
        panic!()
    };
    let unexpected = Descriptor::from_inspected(
        l.platform(),
        l.installation(),
        digest(1),
        l.descriptor(true).provisioning_path().into(),
        true,
        Artifact::Systemd {
            unit_name,
            unit: unit.replace("Restart=no", "Restart=always"),
        },
    )
    .unwrap();
    o.registration = Registration::Owned {
        descriptor: unexpected,
        actual_enabled: true,
        unique: true,
        complete_effective_policy: true,
    };
    assert_eq!(status(&l, p, i, &o, 100), Status::Conflict);
    o.registration = Registration::Foreign;
    assert_eq!(status(&l, p, i, &o, 100), Status::Conflict);
    o.registration = owned(&l, true);
    o.capability = Capability::NeedsPermission;
    assert_eq!(status(&l, p, i, &o, 100), Status::PermissionRequired);
    o.capability = Capability::Authorized;
    o.scope.owner = owner(2);
    assert_eq!(status(&l, p, i, &o, 100), Status::Unknown);
}

#[test]
fn disable_is_not_claimed_when_os_refuses_and_absent_is_definite() {
    let l = make(Platform::WindowsService);
    let p = Preference::after_product_authorization()
        .change(1, false)
        .unwrap();
    let i = intent();
    let mut o = obs(&l, p, i, owned(&l, true));
    assert_eq!(status(&l, p, i, &o, 100), Status::AwaitingDisable);
    o.capability = Capability::NeedsPermission;
    assert_eq!(status(&l, p, i, &o, 100), Status::PermissionRequired);
    assert!(matches!(
        plan(&l, p, i, &o, id(3), 100),
        Err(Error::PermissionRequired)
    ));
    o.capability = Capability::Authorized;
    o.registration = owned(&l, false);
    assert_eq!(status(&l, p, i, &o, 100), Status::Disabled);
    o.registration = Registration::Absent;
    assert_eq!(status(&l, p, i, &o, 100), Status::Disabled);
    o.registration = Registration::Unknown;
    assert_eq!(status(&l, p, i, &o, 100), Status::Unknown);
}

#[test]
fn admission_is_one_use_and_requires_same_durable_owner_revision_then_actual_settlement() {
    for platform in platforms() {
        let l = make(platform);
        let p = Preference::after_product_authorization();
        let i = intent();
        let before = obs(&l, p, i, Registration::Absent);
        let prepare = || plan(&l, p, i, &before, id(3), 101).unwrap();
        let mut stale = before.clone();
        stale.sequence += 1;
        assert!(matches!(
            prepare().admit(&l, p, i, &stale, 101),
            Err(Error::Stale)
        ));
        let current = prepare().admit(&l, p, i, &before, 101).unwrap();
        assert_eq!(current.action(), Action::Enable);
        assert_eq!(current.operation(), id(3));
        let mut after = obs(&l, p, i, owned(&l, true));
        after.sequence = 2;
        after.observed_at_ms = 102;
        after.settled_operation = Some(id(3));
        assert_eq!(
            current.settle(&l, p, i, &after, true, 102),
            Ok(Status::Enabled)
        );

        let off = p.change(1, false).unwrap();
        let before = obs(&l, off, i, owned(&l, true));
        let disable = plan(&l, off, i, &before, id(4), 101)
            .unwrap()
            .admit(&l, off, i, &before, 101)
            .unwrap();
        assert_eq!(disable.action(), Action::Disable);
        let mut after = obs(&l, off, i, Registration::Absent);
        after.sequence = 2;
        after.observed_at_ms = 102;
        after.settled_operation = Some(id(4));
        assert_eq!(
            disable.settle(&l, off, i, &after, true, 102),
            Ok(Status::Disabled)
        );
    }
}

#[test]
fn stale_permission_mismatch_echo_and_unsettled_cannot_be_success() {
    let l = make(Platform::MacLaunchAgent);
    let p = Preference::after_product_authorization();
    let i = intent();
    let before = obs(&l, p, i, Registration::Absent);
    let admit = || {
        plan(&l, p, i, &before, id(3), 101)
            .unwrap()
            .admit(&l, p, i, &before, 101)
            .unwrap()
    };
    let off = p.change(1, false).unwrap();
    assert!(matches!(
        plan(&l, p, i, &before, id(3), 101)
            .unwrap()
            .admit(&l, off, i, &before, 101),
        Err(Error::Stale)
    ));
    assert!(matches!(
        plan(&l, p, i, &before, id(3), 99),
        Err(Error::Stale)
    ));
    assert!(matches!(
        plan(&l, p, i, &before, id(3), 100 + MAX_OBSERVATION_AGE_MS + 1),
        Err(Error::Stale)
    ));
    let mut after = obs(&l, p, i, owned(&l, true));
    after.sequence = 2;
    after.observed_at_ms = 102;
    assert_eq!(
        admit().settle(&l, p, i, &after, true, 102),
        Err(Error::Stale)
    ); // echo/no operation
    after.settled_operation = Some(id(3));
    assert_eq!(
        admit().settle(&l, p, i, &after, false, 102),
        Err(Error::Uncertain)
    );
    after.capability = Capability::NeedsPermission;
    assert_eq!(
        admit().settle(&l, p, i, &after, true, 102),
        Err(Error::Uncertain)
    );
    after.capability = Capability::Authorized;
    after.sequence = 1;
    assert_eq!(
        admit().settle(&l, p, i, &after, true, 102),
        Err(Error::Stale)
    );
    let removed = Intent {
        manager: Manager::Removed,
        desired: Desired::Stopped,
        ..i
    };
    assert_eq!(status(&l, p, removed, &before, 100), Status::Conflict);
}

#[test]
fn monotonic_admission_and_post_mutation_readback_cannot_regress() {
    let l = make(Platform::LinuxUser);
    let preference = Preference::after_product_authorization();
    let i = intent();
    let before = obs(&l, preference, i, Registration::Absent);
    assert!(matches!(
        plan(&l, preference, i, &before, id(3), 105)
            .unwrap()
            .admit(&l, preference, i, &before, 104),
        Err(Error::Stale)
    ));
    let admitted = || {
        plan(&l, preference, i, &before, id(3), 105)
            .unwrap()
            .admit(&l, preference, i, &before, 106)
            .unwrap()
    };
    let mut after = obs(&l, preference, i, owned(&l, true));
    after.sequence = 2;
    after.observed_at_ms = 105;
    after.settled_operation = Some(id(3));
    assert_eq!(
        admitted().settle(&l, preference, i, &after, true, 107),
        Err(Error::Stale)
    );
    after.observed_at_ms = 106;
    assert_eq!(
        admitted().settle(&l, preference, i, &after, true, 107),
        Ok(Status::Enabled)
    );
    let invalid = Intent {
        resume_on_boot: true,
        desired: Desired::Stopped,
        ..i
    };
    assert!(Scope::from_current(&l, preference, invalid).is_err());
}

#[test]
fn mac_off_requires_unregister_not_only_revoked_os_approval() {
    let l = make(Platform::MacLaunchAgent);
    let off = Preference::after_product_authorization()
        .change(1, false)
        .unwrap();
    let i = intent();
    let mut o = obs(&l, off, i, owned(&l, false));
    o.capability = Capability::NeedsPermission;
    assert_eq!(status(&l, off, i, &o, 100), Status::PermissionRequired);
    o.capability = Capability::Authorized;
    assert_eq!(status(&l, off, i, &o, 100), Status::AwaitingDisable);
    let a = plan(&l, off, i, &o, id(3), 101)
        .unwrap()
        .admit(&l, off, i, &o, 101)
        .unwrap();
    let mut after = o.clone();
    after.sequence = 2;
    after.observed_at_ms = 102;
    after.settled_operation = Some(id(3));
    assert_eq!(
        a.settle(&l, off, i, &after, true, 102),
        Err(Error::Uncertain)
    );
    after.registration = Registration::Absent;
    let a = plan(&l, off, i, &o, id(3), 101)
        .unwrap()
        .admit(&l, off, i, &o, 101)
        .unwrap();
    assert_eq!(
        a.settle(&l, off, i, &after, true, 102),
        Ok(Status::Disabled)
    );
}
