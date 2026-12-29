/**
 * Read-only presentation model, NOT a transport or auth protocol.
 * Production bootstrap has no adapter; only tests exercise the projection.
 * All values must eventually be projected by an authenticated local host
 * from the same current owner/profile/state token. UI cannot verify authority.
 */
export const READ_CAPABILITIES = Object.freeze([
  "proxy_catalog", "profiles", "purpose_routes", "diagnostics",
  "system_proxy_status", "module_status", "traffic_totals", "active_traffic_ranking",
]);
const HOSTS = ["linux_headless", "linux_desktop", "windows_desktop", "macos_desktop", "android_module"];
const STATES = ["stopped", "validating", "starting", "ready", "stopping", "failed", "unknown"];
const ACCESS = ["verified", "unknown", "not_applicable"];
const MAX_ROWS = 4096, MAX_ROUTES = 160, MAX_PROFILES = 256;
// Same owner-lifetime high-water ceiling as rust-control; never evict.
const MAX_PROFILE_REVISIONS = 256;
const MODES = ["rule", "global"];
export const PAGE_SIZE = 60;
export const OFFLINE = Object.freeze({ connected: false, capabilities: Object.freeze([]) });
const valid = (condition) => { if (!condition) throw new TypeError("Invalid read-only projection"); };
const object = (value, required, optional = []) => {
  valid(value !== null && typeof value === "object" && !Array.isArray(value));
  valid(Object.keys(value).every(k => required.includes(k) || optional.includes(k)));
  valid(required.every(k => Object.hasOwn(value, k)));
  return value;
};
const exactList = (value, allowed) => {
  valid(Array.isArray(value) && value.length <= allowed.length);
  valid(new Set(value).size === value.length && value.every(x => allowed.includes(x)));
  return [...value];
};
const enumValue = (value, allowed) => (valid(allowed.includes(value)), value);
const bool = value => (valid(typeof value === "boolean"), value);
const opaqueId = value => {
  valid(typeof value === "string" && /^[0-9a-f]{32}$/.test(value) && /[1-9a-f]/.test(value));
  return value;
};
const counter = value => {
  valid(typeof value === "string" && /^(0|[1-9][0-9]{0,19})$/.test(value));
  valid(BigInt(value) <= 18446744073709551615n);
  return value;
};
const label = value => {
  // A second-line guard only. Host must supply redacted labels, never raw
  // nodes, URLs, headers, account data or arbitrary core responses.
  valid(typeof value === "string" && value.length > 0 && value.length <= 160 &&
    !/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(value) &&
    value.trim() === value && !/:\/\/|(?:token|password|secret|authorization)\s*=|-----BEGIN /i.test(value));
  return value;
};
const list = (value, max, read) => {
  valid(Array.isArray(value) && value.length <= max);
  return value.map(read);
};
const unique = (rows, key) => (valid(new Set(rows.map(x => x[key])).size === rows.length), rows);
const nullable = (value, read) => value === null ? null : read(value);
const freeze = value => { if (value && typeof value === "object") { Object.values(value).forEach(freeze); Object.freeze(value); } return value; };
function readStatus(value) {
  const v = object(value, ["version", "token", "state", "mode", "capabilities", "write_pending"]);
  valid(v.version === 1);
  const token = object(v.token, ["owner", "profile", "generation", "state_version"]);
  const p = nullable(token.profile, raw => {
    const profile = object(raw, ["profile", "revision"]);
    const revision = counter(profile.revision); valid(revision !== "0");
    return { profile: opaqueId(profile.profile), revision };
  });
  const generation = counter(token.generation), stateVersion = counter(token.state_version);
  valid(stateVersion !== "0");
  const state = enumValue(v.state, STATES), mode = nullable(v.mode, x => enumValue(x, MODES));
  // Mirror actual rust-control's v1 constraints. The write capability set
  // is validated only: it never creates web actions/menus.
  const capabilities = exactList(v.capabilities, ["set_mode", "select_target"]);
  valid(state !== "ready" || (p !== null && generation !== "0"));
  valid(state === "ready" || (mode === null && capabilities.length === 0));
  valid(!capabilities.includes("set_mode") || mode !== null);
  return { token: { owner: opaqueId(token.owner), profile: p, generation, state_version: stateVersion },
    state, mode, writePending: bool(v.write_pending) };
}
function measurement(value) {
  if (value === null) return null;
  const v = object(value, ["ms", "kind"]);
  valid(Number.isInteger(v.ms) && v.ms >= 1 && v.ms <= 65534);
  return { ms: v.ms, kind: enumValue(v.kind, ["entrance", "website"]) };
}
function proxyCatalog(raw, status) {
  const v = object(raw, ["regions", "rows", "selected_id"]);
  const regions = unique(list(v.regions, 128, raw => {
    const r = object(raw, ["id", "label"]);
    valid(typeof r.id === "string" && /^[A-Z0-9_.-]{1,48}$/.test(r.id) && r.id !== "ALL");
    return { id: r.id, label: label(r.label) };
  }), "id");
  const regionIds = new Set(regions.map(x => x.id));
  const rows = unique(list(v.rows, MAX_ROWS, raw => {
    const r = object(raw, ["id", "name", "kind", "protocol", "region_ids", "latency"]);
    const kind = enumValue(r.kind, ["leaf", "group"]);
    const protocol = nullable(r.protocol, x => enumValue(x, ["HY2", "VLESS", "AnyTLS", "VMess", "SS", "SSR", "Trojan", "TUIC", "SOCKS5", "HTTP", "WireGuard"]));
    const regionIdsForRow = exactList(r.region_ids, [...regionIds]);
    valid(kind === "leaf" || (protocol === null && regionIdsForRow.length === 0 && r.latency === null));
    return { id: opaqueId(r.id), name: label(r.name), kind, protocol, regionIds: regionIdsForRow,
      latency: measurement(r.latency) };
  }), "id");
  const selected = nullable(v.selected_id, opaqueId);
  valid(status.state === "ready");
  valid(selected === null || rows.some(r => r.id === selected));
  // Region membership is an explicit host projection of the same Android
  // classifier and visible group catalog, never a separate web country list.
  return { rows, regions: regions.map(r => ({ ...r, count: rows.filter(x => x.regionIds.includes(r.id)).length }))
    .filter(r => r.count > 0), selected };
}
function readProfiles(raw, status) {
  const rows = unique(list(raw, MAX_PROFILES, raw => {
    const r = object(raw, ["id", "name", "plan", "validation", "usage"]);
    const usage = nullable(r.usage, raw => {
      const u = object(raw, ["used", "total"]); const total = counter(u.total);
      valid(total !== "0");
      return { used: counter(u.used), total };
    });
    return { id: opaqueId(r.id), name: label(r.name), plan: nullable(r.plan, label),
      validation: enumValue(r.validation, ["valid", "pending", "failed", "unknown"]), usage };
  }), "id");
  const active = status.state === "ready" ? status.token.profile?.profile : null;
  valid(!active || rows.some(r => r.id === active && r.validation === "valid"));
  return { rows, active };
}
function readRoutes(raw, status) {
  valid(status.state === "ready" && status.mode === "rule");
  return unique(list(raw, MAX_ROUTES, raw => {
    const r = object(raw, ["id", "kind", "name", "target", "state"]);
    const target = nullable(r.target, label);
    const state = enumValue(r.state, ["configured", "pending", "applied", "reselect", "unknown"]);
    // Applied is a confirmed explicit loaded target, not implicit inherit.
    // An inherited/default route lacks an independently confirmed target
    // and must use configured/unknown until the typed schema supports it.
    valid(state !== "applied" || target !== null);
    return { id: opaqueId(r.id), kind: enumValue(r.kind, ["website", "application"]),
      name: label(r.name), target, state };
  }), "id");
}
function readDiagnostics(raw, caps, host) {
  const allowed = ["engine", "configuration", "permission", "cleanup"];
  if (caps.includes("system_proxy_status") && host.endsWith("_desktop")) allowed.push("system_proxy");
  if (caps.includes("module_status") && host === "android_module") allowed.push("module");
  return unique(list(raw, allowed.length, raw => {
    const r = object(raw, ["kind", "state"]);
    return { kind: enumValue(r.kind, allowed),
      state: enumValue(r.state, ["verified", "pending", "failed", "unknown", "unavailable"]) };
  }), "kind");
}
/** Redacted local rank names are never raw connection metadata. The
 * authenticated host must grant dedicated disclosure authority; this
 * validator is only a defensive shape/pattern check, not authorization. */
function rankName(value) {
  if (value === null) return null;
  const v=label(value);
  valid(v.length <= 128 && !/[@/\\=?#:]|bearer\s|-----BEGIN /i.test(v) &&
    !/^\d+\.\d+\.\d+\.\d+$/.test(v));
  return v;
}
export function rankTotal(row) { return BigInt(row.upload)+BigInt(row.download); }
function readTrafficRanking(raw,status,access) {
  valid(status.state === "ready" && !status.writePending && access !== "unknown");
  const v=object(raw,["scope","complete","applications","websites","nodes"]);
  valid(v.scope === "active");
  const rank=rows=>{
    const parsed=unique(list(rows,20,raw=>{
      const r=object(raw,["name","upload","download"]);
      return {name:rankName(r.name),upload:counter(r.upload),download:counter(r.download)};
    }),"name").filter(r=>rankTotal(r)>0n);
    // The actual serializer sorts exact 65-bit sums; do not accept a
    // differently ranked projection or round to Number before comparison.
    valid(parsed.every((r,i)=>i===0||rankTotal(parsed[i-1])>=rankTotal(r)));
    return parsed;
  };
  const observed={complete:bool(v.complete),applications:rank(v.applications),
    websites:rank(v.websites),nodes:rank(v.nodes)};
  return Object.values(observed).some(x=>Array.isArray(x)&&x.length) ? observed : null;
}
/** Relative to the largest row only, never a percent of all usage. */
export function rankingProgress(row,top) {
  const total=rankTotal(row),largest=rankTotal(top);
  if(largest<=0n)return 0;
  return Number(total>=largest?1000n:(total*1000n+largest/2n)/largest);
}
export function normalizeProjection(raw) {
  try {
    const v = object(raw, ["version","host","status","access","stopped_clean","read_capabilities"],
      ["proxies","profiles","routes","diagnostics","traffic","traffic_ranking"]);
    valid(v.version === 1);
    const host = enumValue(v.host, HOSTS), status = readStatus(v.status);
    const access = enumValue(v.access, ACCESS), stoppedClean = bool(v.stopped_clean);
    valid(access !== "verified" || status.state === "ready");
    valid(!stoppedClean || status.state === "stopped");
    const caps = exactList(v.read_capabilities, READ_CAPABILITIES);
    valid(!caps.includes("system_proxy_status") || (caps.includes("diagnostics") && host.endsWith("_desktop")));
    valid(!caps.includes("module_status") || (caps.includes("diagnostics") && host === "android_module"));
    const present = (key, cap) => {
      valid(!Object.hasOwn(v,key) || caps.includes(cap));
      return Object.hasOwn(v,key) && v[key] !== null;
    };
    const proxies = present("proxies","proxy_catalog") ? proxyCatalog(v.proxies,status) : null;
    const profiles = present("profiles","profiles") ? readProfiles(v.profiles,status) : null;
    const routes = present("routes","purpose_routes") ? readRoutes(v.routes,status) : null;
    const diagnostics = present("diagnostics","diagnostics") ? readDiagnostics(v.diagnostics,caps,host) : null;
    const traffic = present("traffic","traffic_totals") ? (() => {
      valid(status.state === "ready");
      const t = object(v.traffic,["upload","download"]);
      return {upload: counter(t.upload), download: counter(t.download)};
    })() : null;
    const ranking=present("traffic_ranking","active_traffic_ranking")
      ? readTrafficRanking(v.traffic_ranking,status,access) : null;
    // A stopped core is not proof of cleanup. Contradictory explicit
    // cleanup diagnostics cannot coexist with a stopped-clean receipt.
    const cleanup = diagnostics?.find(r => r.kind === "cleanup");
    valid(!stoppedClean || cleanup === undefined || cleanup.state === "verified");
    valid(status.state !== "stopped" || cleanup?.state !== "verified" || stoppedClean);
    // Read capability availability may be reported as a host-level ceiling.
    // The effective UI set must not show live-only pages while the run/mode
    // cannot support them. Actual non-null invalid data is still rejected above.
    const effectiveCaps = caps.filter(cap => {
      if (["proxy_catalog", "traffic_totals", "purpose_routes"].includes(cap) && status.state !== "ready") return false;
      if (cap === "purpose_routes" && status.mode !== "rule") return false;
      if (cap === "active_traffic_ranking" &&
          (status.state !== "ready" || status.writePending || access === "unknown")) return false;
      return true;
    });
    return freeze({ connected:true, host, status, access, stoppedClean,
      capabilities:effectiveCaps, proxies, profiles, routes, diagnostics, traffic, ranking });
  } catch {
    // Reject the entire inconsistent/stale/unknown shape, without reflecting
    // values or validating partial data as real observations.
    return OFFLINE;
  }
}
/** Only compares already-normalized snapshots in the same active session.
 * OFFLINE may clear the view but does not authenticate a subsequent owner.
 * A real adapter must use a per-session fence, not this comparison alone. */
export function isNewerSnapshot(previous, next) {
  if (!next.connected) return true;
  if (!previous.connected) return false;
  const a=previous.status.token,b=next.status.token;
  if (previous.host!==next.host || a.owner!==b.owner) return false;
  if (BigInt(b.state_version)<=BigInt(a.state_version) ||
      BigInt(b.generation)<BigInt(a.generation)) return false;
  if (previous.status.state==="stopped" && next.status.state==="ready" &&
      BigInt(b.generation)<=BigInt(a.generation)) return false;
  const ap=a.profile,bp=b.profile;
  if (ap?.profile===bp?.profile && ap && BigInt(bp.revision)<BigInt(ap.revision)) return false;
  if ((ap?.profile!==bp?.profile || ap?.revision!==bp?.revision) &&
      BigInt(b.generation)<=BigInt(a.generation)) return false;
  return true;
}

/**
 * Pure future host-session projection guard; no transport or authority.
 *
 * Only an authenticated adapter may construct one for a proven current
 * owner/host and bind callbacks to that exact instance. A disconnect or
 * malformed projection closes it: old callbacks cannot re-open OFFLINE.
 * A subsequent authenticated session needs its own newly scoped instance
 * after dropping old callbacks; browser content cannot authorize that.
 *
 * Keep the highest known revision per profile and the retired stopped
 * generation across every accepted snapshot, including nonready states.
 * Never evict a revision to admit a stale one.
 */
export class ProjectionSessionFence {
  #owner; #host; #closed = false; #last = null;
  #profileHigh = new Map(); #retiredGeneration = null;

  constructor(owner, host) {
    this.#owner = opaqueId(owner);
    this.#host = enumValue(host, HOSTS);
  }

  /** Return the admitted normalized projection, OFFLINE when closing, or
   * null for a rejected stale/foreign result. Null does not mutate history. */
  project(raw) {
    if (this.#closed) return null;
    const next = normalizeProjection(raw);
    if (!next.connected) {
      this.#closed = true;
      return OFFLINE;
    }
    const { token, state } = next.status;
    if (token.owner !== this.#owner || next.host !== this.#host ||
        (this.#last !== null && !isNewerSnapshot(this.#last, next))) return null;
    const generation = BigInt(token.generation);
    if (state === "ready" && this.#retiredGeneration !== null &&
        generation <= this.#retiredGeneration) return null;
    const profile = token.profile;
    if (profile) {
      const revision = BigInt(profile.revision);
      const prior = this.#profileHigh.get(profile.profile);
      if ((prior !== undefined && revision < prior) ||
          (prior === undefined && this.#profileHigh.size >= MAX_PROFILE_REVISIONS)) return null;
      this.#profileHigh.set(profile.profile, revision);
    }
    if (state === "stopped") this.#retiredGeneration = generation;
    this.#last = { connected: true, host: next.host, status: { token, state } };
    return next;
  }

  /** A transport disconnect must retire this instance, not reset counters. */
  close() {
    this.#closed = true;
    return OFFLINE;
  }
}
export function availablePages(model) {
  const caps=model.capabilities, pages=["home"];
  if(caps.includes("proxy_catalog")) pages.push("proxies");
  if(caps.includes("profiles")) pages.push("profiles");
  if(caps.includes("diagnostics")) pages.push("tools");
  return pages; // purpose routes are a contextual Rule-only secondary page
}
export function canReadRoutes(m) {
  return m.connected && m.status.state==="ready" && m.status.mode==="rule" &&
    m.capabilities.includes("purpose_routes") && m.capabilities.includes("proxy_catalog");
}
export function filterProxies(model, region, query) {
  const items=model.proxies?.rows??[], text=String(query??"").slice(0,160).trim().toLocaleLowerCase();
  return items.filter(x=>(region==="all" || x.regionIds.includes(region)) &&
    (!text || (x.name+" "+(x.protocol??"")).toLocaleLowerCase().includes(text)));
}
export function formatBytes(decimal) {
  if (decimal==null) return "—";
  const value=BigInt(decimal), units=["B","KiB","MiB","GiB","TiB","PiB","EiB"];
  let scale=1n,i=0;
  while(i<units.length-1 && value>=scale*1024n) {scale*=1024n;i++;}
  if(i===0) return value.toString()+" B";
  const tenths=(value*10n+scale/2n)/scale;
  return `${tenths/10n}.${tenths%10n} ${units[i]}`;
}
export function usagePercent(usage) {
  const fraction=(BigInt(usage.used)*100n)/BigInt(usage.total);
  return {label:fraction.toString()+"%", bar:Number(fraction>100n?100n:fraction)};
}
export function statusText(m) {
  if(!m.connected) return {label:"无法确认状态",description:"尚未接入管理服务。",tone:"neutral"};
  const state=m.status.state;
  if(state==="ready") return {label:m.access==="verified"?"核心与接入已验证":"核心就绪",
    description:m.access==="verified"?"本次接入由宿主验证。":m.access==="not_applicable"?"当前由本机代理服务提供。":"接入状态尚未确认。",
    tone:m.access==="verified"?"positive":"neutral"};
  if(state==="stopped") return {label:m.stoppedClean?"已停止":"核心已停止",
    description:m.stoppedClean?"本次宿主资源清理已确认。":"接入清理尚未确认。",tone:"neutral"};
  const labels={validating:"验证配置中",starting:"启动中",stopping:"停止中",failed:"服务异常",unknown:"无法确认状态"};
  return {label:labels[state],description:"以宿主实际回执为准。",tone:state==="failed"?"error":"neutral"};
}
