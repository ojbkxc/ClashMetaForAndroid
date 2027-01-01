//! Experimental local website authoring and session preview API.
//! Compiled only with website-policy-preview (default OFF). The server must
//! authenticate the local management token and hold its existing transition
//! guard for every call. No startup replay, OS proxy, or persisted live policy.
use crate::core::{CoreSupervisor, ExitProxyScope};
use crate::profiles::ProfileStore;
use crate::runtime_security::secure_hex;
use crate::website_drafts::{self as drafts, DraftError, DraftSnapshot, DraftStatus, WebsiteDraftRow};
use crate::website_runtime::{PreparedWebsiteRuntime, Verification, CountryMember, COUNTRY_HTTPS_PROBES};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap,BTreeSet};
use std::time::{Duration, Instant};

const TTL: Duration = Duration::from_secs(60);
const MAX_BODY: usize = 64 * 1024;
type ApiResult = Result<Value, (&'static str, &'static str)>;

#[derive(Clone)]
struct Basis {
    nonce: String,
    expires: Instant,
    profile: String,
    source: String,
    revision: Option<String>,
    old_source: Option<String>,
    targets: BTreeMap<String, String>,
    countries:BTreeMap<String,Vec<CountryMember>>,
    reselect_hosts:BTreeSet<String>,
}

#[derive(Clone)]
struct Pending {
    nonce: String,
    expires: Instant,
    profile: String,
    revision: String,
    source: String,
    row: WebsiteDraftRow,
    health_url:Option<String>,
}

struct Session {
    owner: ExitProxyScope,
    accepted: Pending,
}

#[derive(Default)]
pub(crate) struct WebsitePreview {
    basis: Option<Basis>,
    pending: Option<Pending>,
    session: Option<Session>,
    #[cfg(test)]
    pub(crate) fixture_binary: Option<std::path::PathBuf>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RevisionRequest {
    nonce: String,
    expected_revision: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestedRow {
    host: String,
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    region: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
struct PrepareRequest {
    nonce:String,
    expected_revision:Option<String>,
    #[serde(default)]
    health_url:Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SaveRequest {
    nonce: String,
    expected_revision: Option<String>,
    rows: Vec<RequestedRow>,
    #[serde(default)]
    reselected_hosts:Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyRequest {
    nonce: String,
    confirm: bool,
}

fn conflict(code: &'static str) -> (&'static str, &'static str) { ("409 Conflict", code) }
fn invalid() -> (&'static str, &'static str) { ("400 Bad Request", "invalid_website_request") }
fn nonce() -> Result<String, (&'static str, &'static str)> {
    secure_hex::<24>(|b| getrandom::getrandom(b).map_err(|_| ()))
        .map_err(|_| conflict("website_entropy_unavailable"))
}

fn parse<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, (&'static str, &'static str)> {
    if body.is_empty() || body.len() > MAX_BODY { return Err(invalid()); }
    serde_json::from_slice(body).map_err(|_| invalid())
}

fn draft_error(value: DraftError) -> (&'static str, &'static str) {
    conflict(match value {
        DraftError::ProfileChanged => "website_profile_changed",
        DraftError::SourceUnavailable => "website_source_unavailable",
        DraftError::SourceChanged => "website_source_changed",
        DraftError::UnsupportedSource => "website_source_unsupported",
        DraftError::InvalidDraft => "website_draft_invalid",
        DraftError::TargetChanged => "website_target_changed",
        DraftError::RevisionConflict => "website_revision_conflict",
        DraftError::Busy => "website_draft_busy",
        DraftError::StorageUnavailable => "website_storage_unavailable",
        DraftError::StorageUncertain => "website_storage_uncertain",
    })
}

fn stopped(core: &CoreSupervisor) -> bool {
    let snap = core.snapshot();
    snap.phase == "stopped" && !snap.running && snap.pid.is_none() && !snap.closing
}
fn admissible(profiles: &ProfileStore, core: &CoreSupervisor) -> bool {
    let settings = profiles.load_settings();
    stopped(core) && settings.mode == "rule" && !settings.allow_lan &&
        !settings.auto_sysproxy && !crate::sysproxy::is_managed_by_us() &&
        !crate::sysproxy::status(settings.mixed_port).enabled
}

fn current(profiles: &ProfileStore) -> Result<(String, DraftSnapshot), (&'static str, &'static str)> {
    let id = profiles.load_settings().active_profile_id.ok_or(conflict("website_profile_unavailable"))?;
    let snapshot = drafts::inspect(profiles, &id).map_err(draft_error)?;
    Ok((id, snapshot))
}

fn supported_targets(s: &DraftSnapshot) -> BTreeMap<String, String> {
    s.basis.targets.as_ref().into_iter().flatten()
        .filter(|(_, row)| matches!(row.kind.as_str(), "anytls" | "http") && row.members.is_empty())
        .map(|(name,row)| (name.clone(), row.fingerprint.clone())).collect()
}

fn status(s: &DraftSnapshot) -> &'static str {
    match s.status {
        Some(DraftStatus::CurrentDraft) => "current_draft",
        Some(DraftStatus::SourceChanged) => "source_changed",
        Some(DraftStatus::UnsupportedSource) => "unsupported_source",
        Some(DraftStatus::NeedsReselect) => "needs_reselect",
        None => "none",
    }
}

fn row_supported(s:&DraftSnapshot,row:&WebsiteDraftRow)->bool {
    match (&row.target,&row.fingerprint,&row.country) {
        (Some(target),Some(fp),None)=>supported_targets(s).get(target)==Some(fp),
        (None,None,Some(country))=>s.basis.countries.get(&country.region)==Some(&country.members),
        _=>false,
    }
}
fn row_receipt(row:&WebsiteDraftRow)->Value {
    if let Some(country)=&row.country {
        json!({"host":row.host,"region":country.region,
            "members":country.members.iter().map(|m|m.name.as_str()).collect::<Vec<_>>()})
    }else{
        json!({"host":row.host,"target":row.target})
    }
}

fn exact_pending(profiles: &ProfileStore, p: &Pending) -> bool {
    let Ok((profile,s)) = current(profiles) else { return false };
    profile == p.profile && s.basis.source_digest == p.source &&
        s.status == Some(DraftStatus::CurrentDraft) &&
        s.draft.as_ref().is_some_and(|d| d.revision == p.revision &&
            d.rows.len() == 1 && d.rows.first() == Some(&p.row)) &&
        row_supported(&s,&p.row)
}

fn compile_current(profiles: &ProfileStore, p: &Pending)
    -> Result<(String, PreparedWebsiteRuntime), (&'static str, &'static str)> {
    if !exact_pending(profiles, p) { return Err(conflict("website_draft_changed")); }
    let (meta, source) = profiles.read_active_yaml().map_err(|_| conflict("website_source_unavailable"))?;
    if meta.id != p.profile { return Err(conflict("website_profile_changed")); }
    let candidate=match (&p.row.target,&p.row.fingerprint,&p.row.country,&p.health_url) {
        (Some(target),Some(fp),None,None)=>PreparedWebsiteRuntime::prepare(source.as_bytes(),
            &p.source,&p.row.host,target,fp),
        (None,None,Some(country),Some(probe))=>PreparedWebsiteRuntime::prepare_country_https(
            source.as_bytes(),&p.source,&p.row.host,&country.region,&country.members,probe,&p.nonce[..24]),
        _=>return Err(conflict("website_runtime_unsupported")),
    }.map_err(|_| conflict("website_runtime_unsupported"))?;
    Ok((meta.name, candidate))
}

impl WebsitePreview {
    pub(crate) fn protected_group(&self,core:&CoreSupervisor)->Option<String> {
        let session=self.session.as_ref()?;
        if core.exit_proxy_scope().as_ref()!=Some(&session.owner){return None}
        let country=session.accepted.row.country.as_ref()?;
        Some(format!("LXSEEK-COUNTRY-{}-{}",country.region,&session.accepted.nonce[..24]))
    }

    pub(crate) fn handle(&mut self, path: &str, body: &[u8], profiles: &ProfileStore,
        core: &CoreSupervisor) -> ApiResult {
        match path {
            "/api/website-preview/inspect" => {
                let _: Empty = parse(body)?;
                self.inspect(profiles, core)
            }
            "/api/website-preview/save" => self.save(parse(body)?, profiles, core),
            "/api/website-preview/discard" => self.discard(parse(body)?, profiles, core),
            "/api/website-preview/prepare" => self.prepare(parse(body)?, profiles, core),
            "/api/website-preview/apply" => self.apply(parse(body)?, profiles, core),
            "/api/website-preview/status" => {
                let _: Empty = parse(body)?;
                self.session_status(profiles, core)
            }
            _ => Err(("404 Not Found", "website_preview_unavailable")),
        }
    }

    fn inspect(&mut self, profiles: &ProfileStore, core: &CoreSupervisor) -> ApiResult {
        // Explicit edit-basis issuance, never a background poll. An older
        // edit nonce is retired on each newly requested basis.
        self.basis = None;
        let (profile,s) = current(profiles)?;
        let targets = supported_targets(&s);
        let editable = stopped(core);
        let revision = s.draft.as_ref().map(|d| d.revision.clone());
        let rows=s.draft.as_ref().map(|d|d.rows.iter().map(row_receipt).collect::<Vec<_>>()).unwrap_or_default();
        let countries=crate::portable_region::ordered_region_ids().unwrap_or(&[]).iter()
            .filter_map(|id|s.basis.countries.get(id).map(|members|json!({
                "id":id,"members":members.iter().map(|m|m.name.as_str()).collect::<Vec<_>>(),
                "authoredProbes":s.basis.authored_probes.get(id).cloned().unwrap_or_default()
            }))).collect::<Vec<_>>();
        let edit = if editable {
            let value = nonce()?;
            self.basis = Some(Basis {
                nonce: value.clone(), expires: Instant::now()+TTL, profile: profile.clone(),
                source: s.basis.source_digest.clone(), revision: revision.clone(),
                old_source: s.draft.as_ref().map(|d|d.source_digest.clone()), targets: targets.clone(),
                countries:s.basis.countries.clone(),
                reselect_hosts:if matches!(s.status,Some(DraftStatus::SourceChanged|DraftStatus::NeedsReselect|DraftStatus::UnsupportedSource)) {
                    s.draft.as_ref().into_iter().flat_map(|d|d.rows.iter()).map(|r|r.host.clone()).collect()
                }else{BTreeSet::new()},
            });
            Some(value)
        } else { None };
        Ok(json!({"ok":true,"draftOnly":true,"profileId":profile,"revision":revision,
            "status":status(&s),"rows":rows,"targets":targets.keys().collect::<Vec<_>>(),
            "countries":countries,"healthOptions":COUNTRY_HTTPS_PROBES,
            "canEdit":editable,"canPrepare":admissible(profiles,core) && s.status == Some(DraftStatus::CurrentDraft)
                && s.draft.as_ref().is_some_and(|d| d.rows.len()==1 && row_supported(&s,&d.rows[0])),
            "editNonce":edit,"expiresSeconds":60,"runtimeLimit":1}))
    }

    fn consume_basis(&mut self, token: &str, revision: Option<&str>, profiles: &ProfileStore,
        core: &CoreSupervisor) -> Result<Basis, (&'static str, &'static str)> {
        if !self.basis.as_ref().is_some_and(|b| b.nonce == token) {
            return Err(conflict("website_nonce_invalid"));
        }
        let b = self.basis.take().expect("matching edit receipt");
        if Instant::now() >= b.expires || b.revision.as_deref() != revision {
            return Err(conflict("website_nonce_expired_or_revision_changed"));
        }
        if !stopped(core) { return Err(conflict("website_core_not_stopped")); }
        let (profile,s) = current(profiles)?;
        if profile != b.profile || s.basis.source_digest != b.source ||
            s.draft.as_ref().map(|d|d.revision.as_str()) != b.revision.as_deref() {
            return Err(conflict("website_draft_changed"));
        }
        Ok(b)
    }

    fn save(&mut self, req: SaveRequest, profiles: &ProfileStore, core: &CoreSupervisor) -> ApiResult {
        let b = self.consume_basis(&req.nonce, req.expected_revision.as_deref(), profiles, core)?;
        self.pending = None;
        let submitted:BTreeSet<_>=req.rows.iter().map(|r|r.host.as_str()).collect();
        let reviewed:BTreeSet<_>=req.reselected_hosts.iter().map(String::as_str).collect();
        if req.reselected_hosts.len()>32 || reviewed.len()!=req.reselected_hosts.len() ||
            reviewed.iter().any(|host|!submitted.contains(host)) {
            return Err(invalid());
        }
        if b.reselect_hosts.iter().any(|host| submitted.contains(host.as_str()) && !reviewed.contains(host.as_str())) {
            return Err(conflict("website_explicit_reselection_required"));
        }
        let rows=req.rows.into_iter().map(|r|->Result<WebsiteDraftRow,(&'static str,&'static str)>{
            match (r.target,r.region) {
                (Some(target),None)=>{
                    let fp=b.targets.get(&target).ok_or(conflict("website_target_changed"))?.clone();
                    Ok(WebsiteDraftRow::leaf(r.host,target,fp))
                }
                (None,Some(region))=>{
                    let members=b.countries.get(&region).ok_or(conflict("website_country_changed"))?.clone();
                    Ok(WebsiteDraftRow::country(r.host,region,members))
                }
                _=>Err(invalid()),
            }
        }).collect::<Result<Vec<_>,_>>()?;
        let d = drafts::save(profiles,&b.profile,&b.source,b.revision.as_deref(),rows).map_err(draft_error)?;
        Ok(json!({"ok":true,"draftOnly":true,"profileId":d.profile_id,"revision":d.revision}))
    }

    fn discard(&mut self, req: RevisionRequest, profiles: &ProfileStore, core: &CoreSupervisor) -> ApiResult {
        let b = self.consume_basis(&req.nonce, req.expected_revision.as_deref(), profiles, core)?;
        self.pending = None;
        drafts::discard(profiles, &b.profile, b.revision.as_deref().ok_or(conflict("website_draft_missing"))?,
            b.old_source.as_deref().ok_or(conflict("website_draft_missing"))?).map_err(draft_error)?;
        Ok(json!({"ok":true,"draftOnly":true,"discarded":true}))
    }

    fn prepare(&mut self, req: PrepareRequest, profiles: &ProfileStore, core: &CoreSupervisor) -> ApiResult {
        let b = self.consume_basis(&req.nonce, req.expected_revision.as_deref(), profiles, core)?;
        self.pending = None;
        if !admissible(profiles,core) { return Err(conflict("website_preview_requires_stopped_rule_no_lan_or_sysproxy")); }
        let (profile,s) = current(profiles)?;
        if profile != b.profile || s.basis.source_digest != b.source ||
            s.draft.as_ref().map(|d|d.revision.as_str()) != b.revision.as_deref() {
            return Err(conflict("website_draft_changed"));
        }
        let d = s.draft.ok_or(conflict("website_draft_missing"))?;
        if s.status != Some(DraftStatus::CurrentDraft) || d.rows.len()!=1 {
            return Err(conflict("website_runtime_limit"));
        }
        let row=d.rows.into_iter().next().unwrap();
        let health_url=match (&row.country,req.health_url) {
            (Some(_),Some(url)) if COUNTRY_HTTPS_PROBES.contains(&url.as_str())=>Some(url),
            (Some(_),_)=>return Err(conflict("website_country_health_choice_required")),
            (None,None)=>None,
            _=>return Err(invalid()),
        };
        let value = nonce()?;
        let p = Pending {nonce:value.clone(),expires:Instant::now()+TTL,profile:b.profile,
            revision:d.revision,source:b.source,row,health_url};
        // Validate exact runtime eligibility now, but never retain compiled credential-bearing bytes.
        compile_current(profiles,&p)?;
        self.pending=Some(p.clone());
        Ok(json!({"ok":true,"confirmationRequired":true,"applyNonce":value,
            "profileId":p.profile,"revision":p.revision,"route":row_receipt(&p.row),
            "healthUrl":p.health_url,"healthExpectedStatus":p.health_url.as_ref().map(|_|204),
            "healthIntervalSeconds":p.health_url.as_ref().map(|_|300),
            "expiresSeconds":60,"scope":"current_session_only",
            "effect":"start_stopped_core_without_os_proxy_or_saved_configuration_change"}))
    }

    fn apply(&mut self, req: ApplyRequest, profiles: &ProfileStore, core: &CoreSupervisor) -> ApiResult {
        if !self.pending.as_ref().is_some_and(|p|p.nonce==req.nonce) {
            return Err(conflict("website_nonce_invalid"));
        }
        let p=self.pending.take().expect("matching apply receipt");
        if !req.confirm || Instant::now()>=p.expires { return Err(conflict("website_confirmation_required")); }
        if !admissible(profiles,core) { return Err(conflict("website_core_not_stopped_or_mode_changed")); }
        let (profile_name,candidate)=compile_current(profiles,&p)?;
        let settings=profiles.load_settings();
        let authority=|| exact_pending(profiles,&p) && {
            let now=profiles.load_settings();
            now.mode=="rule" && !now.allow_lan && !now.auto_sysproxy &&
                now.mixed_port==settings.mixed_port && !crate::sysproxy::is_managed_by_us() &&
                !crate::sysproxy::status(now.mixed_port).enabled
        };
        self.session=None;
        #[cfg(test)]
        let result=if let Some(bin)=self.fixture_binary.as_deref() {
            core.start_website_fixture(&profile_name,settings.mixed_port,&candidate,&authority,bin)
        } else {
            core.start_website_candidate(&profile_name,settings.mixed_port,&candidate,&authority)
        };
        #[cfg(not(test))]
        let result=core.start_website_candidate(&profile_name,settings.mixed_port,&candidate,&authority);
        let started=result.map_err(|_| conflict("website_native_start_not_verified"))?;
        let snapshot=core.snapshot();
        let scope=core.exit_proxy_scope().filter(|_| snapshot.running && snapshot.pid==started.pid &&
            snapshot.controller_port==started.controller_port && snapshot.phase=="control-verified")
            .ok_or(conflict("website_session_unverified"))?;
        if !authority() {
            // No automatic stop of a different or unknown owner. The same
            // service transition lock still fences all local owner changes.
            if core.exit_proxy_scope().as_ref()==Some(&scope) {
                let _=core.stop();
            }
            return Err(conflict("website_authority_changed_after_start"));
        }
        self.session=Some(Session{owner:scope,accepted:p.clone()});
        Ok(json!({"ok":true,"scope":"current_session_only","nativeReadback":true,
            "profileId":p.profile,"revision":p.revision,"draftRetained":true}))
    }

    fn session_status(&mut self, profiles: &ProfileStore, core: &CoreSupervisor) -> ApiResult {
        let Some(session)=self.session.as_ref() else {
            return Ok(json!({"ok":true,"session":"none"}));
        };
        if stopped(core) {
            self.session=None;
            return Ok(json!({"ok":true,"session":"none"}));
        }
        let unverified=|| Ok(json!({"ok":true,"session":"unverified"}));
        if core.exit_proxy_scope().as_ref()!=Some(&session.owner) ||
            session.owner.verify_control()!=Some("rule") {
            return unverified();
        }
        let Ok((_,candidate))=compile_current(profiles,&session.accepted) else {return unverified()};
        let Ok(client)=core.api_client() else {return unverified()};
        if candidate.verify(&client)!=Verification::Ready ||
            session.owner.verify_control()!=Some("rule") ||
            core.exit_proxy_scope().as_ref()!=Some(&session.owner) {
            return unverified();
        }
        Ok(json!({"ok":true,"session":"verified","scope":"current_session_only",
            "profileId":session.accepted.profile,"revision":session.accepted.revision}))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}
