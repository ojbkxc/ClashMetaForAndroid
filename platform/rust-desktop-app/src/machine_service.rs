//! Offline machine-service authority and read-only receipt contract.
//!
//! NOT a service installer or OS API reader. The native adapter must obtain
//! each observation from the manager and independently verify the dedicated
//! machine identity and ACL/owner. Never synthesize those from UI, login
//! registration, a user profile, descriptor existence, or a running process.
#![allow(dead_code)]

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Platform { WindowsScm, MacLaunchDaemon }

impl Platform {
    pub(crate) fn manager(self) -> &'static str {
        match self { Self::WindowsScm => "windows-scm", Self::MacLaunchDaemon => "macos-launchdaemon" }
    }
    // Dedicated service identities: distinct from HKCU Run, LaunchAgents and upstream meow.
    pub(crate) fn service_name(self) -> &'static str {
        match self {
            Self::WindowsScm => "LanXingNetworkMachineService",
            Self::MacLaunchDaemon => "com.lxseek.machine-service",
        }
    }
}

/// Expected principal for a restricted machine service identity.
/// Windows service SID S-1-5-80-<five subauthorities>; not LocalSystem or
/// an interactive account. Darwin requires a dedicated non-root account and group.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Principal {
    WindowsServiceSid([u32; 5]),
    MacDedicated { uid: u32, gid: u32 },
}

impl Principal {
    fn valid_for(&self, platform: Platform) -> bool {
        match (self, platform) {
            (Self::WindowsServiceSid(parts), Platform::WindowsScm) => parts.iter().any(|p| *p != 0),
            (Self::MacDedicated { uid, gid }, Platform::MacLaunchDaemon) => *uid != 0 && *gid != 0,
            _ => false,
        }
    }
}

/// These identities are internal and must never be serialized to unprivileged
/// management UI. Digests are over independently obtained, canonical native
/// facts; not hashes of a user-supplied assertion:
/// - signed installed image + canonical file identity
/// - dedicated machine data root identity, protected ACL/ownership
/// - admitted machine profile effective-config digest
/// - complete native manager descriptor (including fixed executable entrypoint,
///   exact arguments, startup mode, service identity and privilege restrictions)
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Identity {
    pub(crate) authority_id: [u8; 16],
    pub(crate) image_digest: [u8; 32],
    pub(crate) data_root_digest: [u8; 32],
    pub(crate) profile_digest: [u8; 32],
    pub(crate) descriptor_digest: [u8; 32],
    pub(crate) principal: Principal,
}

impl Identity {
    fn valid_for(&self, platform: Platform) -> bool {
        self.authority_id != [0; 16]
            && self.image_digest != [0; 32]
            && self.data_root_digest != [0; 32]
            && self.profile_digest != [0; 32]
            && self.descriptor_digest != [0; 32]
            && self.principal.valid_for(platform)
    }
}

/// This can only be made by a future native installer/authority reader
/// after checking a trusted machine-scope record, not by the HTTP handler.
pub(crate) struct Descriptor {
    platform: Platform,
    identity: Identity,
    auto_start: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Admission {
    pub(crate) signed_image_verified: bool,
    pub(crate) dedicated_entrypoint_verified: bool,
    pub(crate) machine_profile_admitted: bool,
    pub(crate) protected_machine_storage_verified: bool,
    pub(crate) explicit_authorization: bool,
    pub(crate) interactive_owner_excluded: bool,
}

impl Descriptor {
    /// Offline preparation only. No executable command is returned and no
    /// service is created. Default preference is true, but cannot substitute
    /// for explicit authorization, a valid dedicated profile or native proof.
    pub(crate) fn prepare(platform: Platform, identity: Identity, requested: Option<bool>,
                          admission: Admission) -> Option<Self> {
        if !identity.valid_for(platform)
            || !admission.signed_image_verified
            || !admission.dedicated_entrypoint_verified
            || !admission.machine_profile_admitted
            || !admission.protected_machine_storage_verified
            || !admission.explicit_authorization
            || !admission.interactive_owner_excluded {
            return None;
        }
        Some(Self { platform, identity, auto_start: requested.unwrap_or(true) })
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ManagerProcess {
    Stopped,
    Starting,
    Stopping,
    Running { pid: u32, exact_machine_owner_verified: bool },
    Unknown,
}

pub(crate) enum Observation {
    // Native reader not present, denied, timed out or inconclusive.
    Unavailable,
    // Exact fixed manager name was queried and verified absent under
    // a known installation authority: not just an omitted file or failed call.
    Missing,
    // Read actual native descriptor and actual protected storage/service principal.
    ReadBack {
        platform: Platform,
        name: String,
        identity: Identity,
        auto_start: bool,
        storage_owner_verified: bool,
        entrypoint_verified: bool,
        process: ManagerProcess,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Registration { Unavailable, NotInstalled, Conflict, Confirmed }

impl Registration {
    pub(crate) fn wire(self) -> &'static str {
        match self {
            Self::Unavailable => "unavailable",
            Self::NotInstalled => "not_installed",
            Self::Conflict => "conflict",
            Self::Confirmed => "confirmed",
        }
    }
}

pub(crate) struct Receipt {
    pub(crate) manager: &'static str,
    pub(crate) registration: Registration,
    pub(crate) auto_start: Option<bool>,
    pub(crate) manager_active: Option<bool>,
    // Never a Ready proof; only the dedicated native runtime may publish it.
    pub(crate) core_ready: Option<bool>,
}

impl Receipt {
    fn without_proof(platform: Platform, registration: Registration) -> Self {
        Self { manager: platform.manager(), registration, auto_start: None, manager_active: None,
               core_ready: None }
    }
}

/// No native registry/launchd writes, no process control and no proxy Ready.
/// An exact manager process receipt does not imply the machine profile is
/// loaded, TUN established, or even that the manager's startup policy fired.
pub(crate) fn read_only_receipt(platform: Platform, expected: Option<&Descriptor>, observed: Observation) -> Receipt {
    let Some(expected) = expected else { return Receipt::without_proof(platform, Registration::Unavailable) };
    if expected.platform != platform {
        return Receipt::without_proof(platform, Registration::Conflict);
    }
    match observed {
        Observation::Unavailable => Receipt::without_proof(platform, Registration::Unavailable),
        Observation::Missing => Receipt::without_proof(platform, Registration::NotInstalled),
        Observation::ReadBack { platform: actual_platform, name, identity, auto_start,
            storage_owner_verified, entrypoint_verified, process } => {
            // Bound the manager name before exact comparison; do not return it.
            if actual_platform != platform || name.len() > 128 || name != platform.service_name()
                || !identity.valid_for(platform) || identity != expected.identity
                || auto_start != expected.auto_start || !storage_owner_verified || !entrypoint_verified {
                return Receipt::without_proof(platform, Registration::Conflict);
            }
            let active = match process {
                ManagerProcess::Stopped => Some(false),
                ManagerProcess::Running { pid, exact_machine_owner_verified: true } if pid > 0 => Some(true),
                _ => None,
            };
            Receipt { manager: platform.manager(), registration: Registration::Confirmed,
                auto_start: Some(auto_start), manager_active: active, core_ready: None }
        }
    }
}

/// Current product has no machine-scope installer or service entrypoint
/// authority. The existing state UI may truthfully expose this alongside
/// independent user-login registration; it must not query an arbitrary SCM
/// name or claim absence of a service merely because an installer is missing.
pub(crate) fn current_unavailable(platform: Platform) -> Receipt {
    read_only_receipt(platform, None, Observation::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn identity(platform:Platform)->Identity {
        Identity { authority_id:[1;16], image_digest:[2;32],data_root_digest:[3;32],
            profile_digest:[4;32],descriptor_digest:[5;32],principal:match platform {
                Platform::WindowsScm => Principal::WindowsServiceSid([1,2,3,4,5]),
                Platform::MacLaunchDaemon => Principal::MacDedicated{uid:498,gid:498},
            }}
    }
    fn admission()->Admission { Admission{signed_image_verified:true,dedicated_entrypoint_verified:true,
        machine_profile_admitted:true,protected_machine_storage_verified:true,explicit_authorization:true,
        interactive_owner_excluded:true} }
    fn observe(d:&Descriptor,process:ManagerProcess)->Observation {
        Observation::ReadBack {platform:d.platform,name:d.platform.service_name().into(),identity:d.identity.clone(),
            auto_start:d.auto_start,storage_owner_verified:true,entrypoint_verified:true,process}
    }
    #[test]
    fn default_preference_does_not_grant_registration_authority() {
        for platform in [Platform::WindowsScm,Platform::MacLaunchDaemon] {
            let id=identity(platform);
            assert!(Descriptor::prepare(platform,id.clone(),None,admission()).unwrap().auto_start);
            assert!(!Descriptor::prepare(platform,id.clone(),Some(false),admission()).unwrap().auto_start);
            for missing in 0..6 {
                let mut a=admission();
                match missing {
                    0=>a.signed_image_verified=false,1=>a.dedicated_entrypoint_verified=false,
                    2=>a.machine_profile_admitted=false,3=>a.protected_machine_storage_verified=false,
                    4=>a.explicit_authorization=false,_=>a.interactive_owner_excluded=false,
                }
                assert!(Descriptor::prepare(platform,id.clone(),None,a).is_none());
            }
            let mut incorrect=id;incorrect.profile_digest=[0;32];
            assert!(Descriptor::prepare(platform,incorrect,None,admission()).is_none());
        }
    }
    #[test]
    fn wrong_principal_or_root_is_not_a_dedicated_machine_identity() {
        let p=Platform::MacLaunchDaemon;let mut i=identity(p);
        i.principal=Principal::MacDedicated{uid:0,gid:498};
        assert!(Descriptor::prepare(p,i.clone(),None,admission()).is_none());
        i.principal=Principal::MacDedicated{uid:498,gid:0};
        assert!(Descriptor::prepare(p,i.clone(),None,admission()).is_none());
        i.principal=Principal::WindowsServiceSid([1,2,3,4,5]);
        assert!(Descriptor::prepare(p,i,None,admission()).is_none());
        let p=Platform::WindowsScm;let mut i=identity(p);i.principal=Principal::WindowsServiceSid([0;5]);
        assert!(Descriptor::prepare(p,i,None,admission()).is_none());
    }
    #[test]
    fn no_authority_and_inaccessible_manager_are_unknown_not_absent() {
        for p in [Platform::WindowsScm,Platform::MacLaunchDaemon] {
            let d=Descriptor::prepare(p,identity(p),None,admission()).unwrap();
            let no=current_unavailable(p);
            assert_eq!(no.registration,Registration::Unavailable);assert!(no.auto_start.is_none());
            assert_eq!(read_only_receipt(p,None,Observation::Missing).registration,Registration::Unavailable);
            assert_eq!(read_only_receipt(p,None,observe(&d,ManagerProcess::Stopped)).registration,Registration::Unavailable);
            assert_eq!(read_only_receipt(p,Some(&d),Observation::Unavailable).registration,Registration::Unavailable);
            assert_eq!(read_only_receipt(p,Some(&d),Observation::Missing).registration,Registration::NotInstalled);
        }
    }
    #[test]
    fn conflicts_do_not_publish_registered_or_running() {
        for p in [Platform::WindowsScm,Platform::MacLaunchDaemon] {
            let d=Descriptor::prepare(p,identity(p),None,admission()).unwrap();
            for bad in 0..10 {
                let Observation::ReadBack{platform,name,identity,auto_start,storage_owner_verified,entrypoint_verified,process}
                    = observe(&d,ManagerProcess::Running{pid:99,exact_machine_owner_verified:true}) else {unreachable!()};
                let(mut platform,mut name,mut identity,mut auto_start,mut storage_owner_verified,mut entrypoint_verified)
                    =(platform,name,identity,auto_start,storage_owner_verified,entrypoint_verified);
                match bad {
                    0=>identity.image_digest[0]^=1,1=>identity.profile_digest[0]^=1,
                    2=>identity.data_root_digest[0]^=1,3=>identity.descriptor_digest[0]^=1,
                    4=>identity.authority_id[0]^=1,5=>name.push_str("-foreign"),
                    6=>auto_start=!auto_start,7=>storage_owner_verified=false,
                    8=>entrypoint_verified=false,_=>platform=if p==Platform::WindowsScm{Platform::MacLaunchDaemon}else{Platform::WindowsScm},
                }
                let r=read_only_receipt(p,Some(&d),Observation::ReadBack{platform,name,identity,auto_start,storage_owner_verified,entrypoint_verified,process});
                assert_eq!(r.registration,Registration::Conflict);assert!(r.auto_start.is_none());assert!(r.manager_active.is_none());assert!(r.core_ready.is_none());
            }
        }
    }
    #[test]
    fn exact_registered_manager_state_and_core_readiness_are_distinct() {
        for p in [Platform::WindowsScm,Platform::MacLaunchDaemon] {
            let d=Descriptor::prepare(p,identity(p),Some(false),admission()).unwrap();
            for (state,active) in [
                (ManagerProcess::Stopped,Some(false)),(ManagerProcess::Starting,None),
                (ManagerProcess::Stopping,None),(ManagerProcess::Unknown,None),
                (ManagerProcess::Running{pid:0,exact_machine_owner_verified:true},None),
                (ManagerProcess::Running{pid:99,exact_machine_owner_verified:false},None),
                (ManagerProcess::Running{pid:99,exact_machine_owner_verified:true},Some(true)),
            ] {
                let r=read_only_receipt(p,Some(&d),observe(&d,state));
                assert_eq!(r.registration,Registration::Confirmed);assert_eq!(r.auto_start,Some(false));
                assert_eq!(r.manager_active,active);assert_eq!(r.core_ready,None);
            }
        }
    }
}
