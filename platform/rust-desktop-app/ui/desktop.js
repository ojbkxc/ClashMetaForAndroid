(() => {
  const token = window.__LXSEEK_TOKEN__ || "";
  let currentState = null;
  let proxiesData = null;
  let connectionsData = null;
  let currentGroup = "";
  let activeTab = "overview";
  let settingsDirty = false;
  let userService = null;
  let userServiceBusy = false;
  let toastTimer = null;
  const nodeDelays = new Map();
  const nodeDelayReads = new Map();
  let proxyCatalogueScope = "";
  let proxyReadSerial = 0;
  let proxyDelaySerial = 0;
  let proxyBatch = null;
  let exitProbeKey = "";
  let exitProbeGeneration = 0;
  let exitProbeBusy = false;
  let exitRouteMutations = 0;
  let telemetryEpoch = 0;
  let stateReadSerial = 0;
  let connectionReadSerial = 0;
  let trafficReadSerial = 0;
  let telemetryMutations = 0;
  let dnsReadSerial = 0;
  let dnsBusy = false;
  let historySerial = 0, historyBusy = false, historyReceipt = null;
  let globeInstance = null;
  let globeStateVersion = 1;
  let v2boardBusy = false;
  const trafficSamples = [];
  const MAX_TRAFFIC_SAMPLES = 24;
  let importUseProxyTouched = false;
  let importUrlPending = false;
  const EXIT_ROUTE_MUTATIONS = new Set([
    "/api/core/start", "/api/core/stop", "/api/mode", "/api/proxies/select",
    "/api/profiles/import", "/api/profiles/select", "/api/profiles/delete",
    "/api/profiles/refresh", "/api/settings", "/api/app/quit", "/api/website-preview/apply",
  ]);

  const $ = (id) => document.getElementById(id);

  function showToast(msg, ms = 2600) {
    const el = $("toast");
    if (!el) return;
    el.textContent = msg;
    el.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { el.hidden = true; }, ms);
  }

  function formatBytes(n) {
    const v = Number(n) || 0;
    if (v < 1024) return `${v} B`;
    if (v < 1024 * 1024) return `${(v / 1024).toFixed(1)} KB`;
    if (v < 1024 * 1024 * 1024) return `${(v / (1024 * 1024)).toFixed(2)} MB`;
    return `${(v / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  }

  function formatRate(bps) {
    return `${formatBytes(bps)}/s`;
  }

  function invalidateExitProbe() {
    exitProbeKey = "";
    exitProbeGeneration++;
    $("exit-ip-result").textContent = "连接后检测代理出口";
    $("btn-check-exit-ip").disabled = true;
  }

  function updateExitProbeScope(st) {
    const c = st && st.core;
    const v = typeof c?.core_version === "string" ? c.core_version.trim() : "";
    const mode = st?.settings?.mode || "";
    const next = exitRouteMutations === 0 && c?.running && !c.closing &&
      (c.phase == null || c.phase === "control-verified") && c.pid && c.controller_port &&
      v && v.toLowerCase() !== "unknown" && (mode === "rule" || mode === "global")
      ? `${c.pid}:${c.controller_port}:${v}:${mode}:${st.active_profile?.id || ""}` : "";
    if (next !== exitProbeKey) {
      exitProbeKey = next;
      exitProbeGeneration++;
      $("exit-ip-result").textContent = next ? "点击检测代理出口" : "连接后检测代理出口";
    }
    $("btn-check-exit-ip").disabled = !exitProbeKey || exitProbeBusy;
  }

  function connectionScope(st) {
    const c = st?.core;
    if (c?.closing || (c?.phase != null && c.phase !== "control-verified")) return "";
    return c?.running && c.pid && c.controller_port
      ? JSON.stringify([c.pid, c.controller_port, st.active_profile?.id || ""]) : "";
  }

  function proxyScope(st) {
    const key = connectionScope(st);
    const mode = st?.settings?.mode;
    return key && ["rule", "global", "direct"].includes(mode) ? JSON.stringify([key, mode]) : "";
  }

  function proxyCatalogueCurrent(catalogue = proxiesData) {
    return !!catalogue && catalogue === proxiesData && telemetryMutations === 0 &&
      !!proxyCatalogueScope && proxyCatalogueScope === proxyScope(currentState);
  }

  function retireProxyCatalogue(keepDelays = false) {
    ++proxyReadSerial;
    proxiesData = null;
    proxyCatalogueScope = "";
    currentGroup = "";
    if (!keepDelays) {
      nodeDelays.clear();
      nodeDelayReads.clear();
    }
    proxyBatch = null;
    renderProxies();
  }

  function beginProxyDelay(catalogue, names) {
    if (!proxyCatalogueCurrent(catalogue)) return null;
    const serial = ++proxyDelaySerial;
    for (const name of names) nodeDelayReads.set(name, serial);
    return { catalogue, epoch: telemetryEpoch, serial, names: new Set(names) };
  }

  function acceptsProxyDelay(ticket, name) {
    return ticket.epoch === telemetryEpoch && proxyCatalogueCurrent(ticket.catalogue) &&
      ticket.names.has(name) && nodeDelayReads.get(name) === ticket.serial;
  }

  let rulesData = null;
  let ruleReadSerial = 0;
  function ruleScope(st) {
    return st?.settings?.mode === "rule" && st?.core?.phase === "control-verified" ? connectionScope(st) : "";
  }

  function clearRules() {
    ++ruleReadSerial;
    rulesData = null;
    $("rules-list").textContent = "";
    $("rules-summary").textContent = "连接并切换规则模式后可查看";
    $("btn-refresh-rules").disabled = !ruleScope(currentState) || telemetryMutations !== 0;
  }

  function renderRules() {
    const list = $("rules-list");
    list.textContent = "";
    if (!rulesData) return;
    const query = $("rule-search").value.trim().toLowerCase();
    const matches = rulesData.filter(row => !query ||
      [row.type, row.payload, row.proxy].some(text => text.toLowerCase().includes(query)));
    $("rules-summary").textContent = `已读取 ${rulesData.length} 条规则 · 匹配 ${matches.length} 条${matches.length > 200 ? " · 显示前 200 条，请用搜索缩小范围" : ""}`;
    for (const row of matches.slice(0, 200)) {
      const card = document.createElement("div");
      card.className = "card";
      const title = document.createElement("strong");
      title.textContent = `${row.index + 1}. ${row.type}${row.disabled ? " · 已停用" : ""}`;
      const payload = document.createElement("p");
      payload.className = "small";
      payload.style.overflowWrap = "anywhere";
      payload.textContent = row.payload || "（无匹配内容）";
      const target = document.createElement("p");
      target.className = "small";
      target.style.overflowWrap = "anywhere";
      target.textContent = `目标：${row.proxy}`;
      card.append(title, payload, target);
      list.append(card);
    }
  }

  async function refreshRules() {
    const scope = ruleScope(currentState);
    clearRules();
    if (!scope || telemetryMutations !== 0) return;
    const serial = ruleReadSerial, epoch = telemetryEpoch;
    const valid = () => telemetryReadIsCurrent(epoch, serial, ruleReadSerial)
      && ruleScope(currentState) === scope;
    $("rules-summary").textContent = "读取当前规则…";
    try {
      const receipt = await api("/api/rules");
      if (!valid()) return;
      const rows = receipt?.rules;
      if (receipt?.ok !== true || receipt?.read_only !== true || !Array.isArray(rows) ||
        receipt.total !== rows.length || rows.length > 16384 || rows.some((row, i) =>
          row?.index !== i || typeof row.type !== "string" || typeof row.payload !== "string" ||
          typeof row.proxy !== "string" || typeof row.disabled !== "boolean")) {
        throw new Error("规则响应无效");
      }
      rulesData = rows;
      renderRules();
    } catch (_) {
      if (valid()) $("rules-summary").textContent = "当前规则不可用，请刷新重试";
    }
  }

  // Experimental website editor. Hidden unless the authenticated service
  // explicitly advertises the opt-in build capability. No background probe.
  let previewSnapshot=null, previewRows=[], previewConfirmation=null;
  let previewSerial=0, previewBusy=false, previewDirty=false, previewDiscardArmed=false;
  const previewReselected=new Set();
  function previewScope(st) {
    return st?.website_preview_available===true && st?.active_profile?.id
      ? JSON.stringify([st.active_profile.id,st.core?.phase,st.core?.pid,st.settings?.mode]) : "";
  }
  function previewMessage(message) { $("preview-status").textContent=message; }
  function clearWebsitePreview() {
    ++previewSerial;
    previewSnapshot=null;previewRows=[];previewConfirmation=null;
    previewBusy=false;previewDirty=false;previewDiscardArmed=false;previewReselected.clear();
    $("preview-host").value="";
    $("preview-target").value="";
    $("preview-health").value="";
    previewMessage("读取草稿后可编辑。");
    renderWebsitePreview();
  }
  function previewChoice(row) {
    return typeof row?.region==="string" ? {host:row.host,region:row.region}
      : {host:row.host,target:row.target};
  }
  function validPreviewSnapshot(data) {
    return data?.ok===true && data.draftOnly===true &&
      data.profileId===currentState?.active_profile?.id &&
      Array.isArray(data.rows) && data.rows.length<=32 &&
      Array.isArray(data.targets) && data.targets.length<=4096 && Array.isArray(data.countries) && data.countries.length<=249 &&
      Array.isArray(data.healthOptions) &&
      data.rows.every(row=>typeof row?.host==="string" &&
        ((typeof row.target==="string") !== (typeof row.region==="string"))) &&
      data.targets.every(name=>typeof name==="string") &&
      data.countries.every(c=>typeof c?.id==="string" && /^[A-Z]{2}$/.test(c.id) && Array.isArray(c.members) &&
        c.members.length>=2 && c.members.length<=32 && c.members.every(name=>typeof name==="string")) &&
      data.healthOptions.every(url=>["https://www.gstatic.com/generate_204","https://cp.cloudflare.com/generate_204"].includes(url));
  }
  function previewEditable() {
    return !!previewScope(currentState) && !!previewSnapshot?.canEdit &&
      typeof previewSnapshot.editNonce==="string" && !previewBusy && !previewConfirmation;
  }
  function updatePreviewTargets() {
    const input=$("preview-target"),old=input.value;
    input.innerHTML="";
    const placeholder=document.createElement("option");
    placeholder.value="";placeholder.textContent="请选择目标";input.append(placeholder);
    const countries=$("preview-kind").value==="country";
    const items=countries?(previewSnapshot?.countries||[]):(previewSnapshot?.targets||[]);
    const values=[];
    for(const item of items){
      const opt=document.createElement("option");
      opt.value=countries?item.id:item;
      opt.textContent=countries?`${regionName(item.id)} (${item.members.length} 个已核验名称)`:item;
      input.append(opt);values.push(opt.value);
    }
    input.value=values.includes(old)?old:"";
    input.disabled=!previewEditable();
  }
  function renderWebsitePreview() {
    const enabled=currentState?.website_preview_available===true;
    $("website-preview-panel").hidden=!enabled;
    $("rules-capability-note").textContent=enabled
      ? "网站与国家草稿仅供本次会话试用；应用级分流暂不支持。订阅原规则优先。"
      : "支持按软件进程名（PROCESS-NAME）、程序路径（PROCESS-PATH）与网站域名添加本地分流规则，订阅原规则仍优先；软件进程规则需在 TUN 或本机进程可见模式下生效，修改后若核心已连接将自动重载。";
    if (!enabled) return;
    const editable=previewEditable();
    $("btn-preview-inspect").disabled=!previewScope(currentState)||previewBusy||previewDirty;
    $("btn-preview-status").disabled=!previewScope(currentState)||previewBusy;
    $("preview-host").disabled=!editable;
    $("preview-kind").disabled=!editable;
    $("btn-preview-add").disabled=!editable;
    $("btn-preview-save").disabled=!editable||!previewDirty||previewRows.length===0;
    $("btn-preview-reset").disabled=!editable||!previewDirty;
    $("btn-preview-discard").disabled=!editable||!previewSnapshot?.revision;
    $("btn-preview-discard").textContent=previewDiscardArmed?"确认删除全部草稿":"删除全部草稿";
    updatePreviewTargets();
    const list=$("preview-rows");list.textContent="";
    for (const row of previewRows) {
      const item=document.createElement("div");item.className="card";
      const title=document.createElement("strong");title.textContent=row.host;
      const description=document.createElement("p");description.className="small";
      const country=previewSnapshot?.countries.find(c=>c.id===row.region);
      description.textContent=row.region
        ? `${regionName(row.region)} · ${(row.members||country?.members||[]).join("、")||"需重新选择"}`
        : row.target;
      const remove=document.createElement("button");remove.className="btn compact";
      remove.textContent="移除";remove.disabled=!editable;
      remove.onclick=()=>{
        if(!previewEditable())return;
        previewRows=previewRows.filter(r=>r.host!==row.host);previewReselected.delete(row.host);
        previewDirty=true;previewDiscardArmed=false;
        previewMessage("草稿有未保存的修改。");renderWebsitePreview();
      };
      item.append(title,description,remove);list.append(item);
    }
    const countryRow=previewRows.length===1 && previewRows[0].region;
    $("preview-health-row").hidden=!countryRow;
    const health=$("preview-health"),prior=health.value;
    health.innerHTML="";
    const choose=document.createElement("option");choose.value="";
    choose.textContent="请选择并确认健康检查地址";health.append(choose);
    const selectedCountry=previewSnapshot?.countries.find(c=>c.id===countryRow);
    const healths=countryRow?(previewSnapshot?.healthOptions||[]):[];
    for(const url of healths){
      const option=document.createElement("option");option.value=url;
      option.textContent=(selectedCountry?.authoredProbes||[]).includes(url)?`${url}（订阅已有）`:url;
      health.append(option);
    }
    health.value=healths.includes(prior)?prior:"";
    health.disabled=!editable;
    $("btn-preview-prepare").disabled=!editable||previewDirty||!previewSnapshot?.canPrepare||
      previewRows.length!==1||!!countryRow&&!health.value;
    const receipt=previewConfirmation;
    $("preview-confirmation").hidden=!receipt;
    if(receipt){
      const route=receipt.route||{};
      $("preview-confirm-text").textContent=route.region
        ? `${route.host} → ${regionName(route.region)}（${(route.members||[]).join("、")}）。将启动已停止核心，仅本次会话。健康检查：${receipt.healthUrl}（使用期间约每 ${receipt.healthIntervalSeconds} 秒/故障时检查）。不改变系统代理或原订阅。`
        : `${route.host} → ${route.target}。将启动已停止核心，仅本次会话。不改变系统代理或原订阅。`;
      $("btn-preview-apply").disabled=previewBusy;
      $("btn-preview-cancel").disabled=previewBusy;
    }
  }
  function beginPreviewRequest() {
    const scope=previewScope(currentState);
    if(!scope||previewBusy)return null;
    previewBusy=true;renderWebsitePreview();
    return {scope,serial:++previewSerial};
  }
  function previewCurrent(t) {
    return t && t.serial===previewSerial && t.scope===previewScope(currentState);
  }
  async function previewPost(path,body) {
    return api("/api/website-preview/"+path,{method:"POST",body:JSON.stringify(body)});
  }
  function acceptPreviewSnapshot(data) {
    if(!validPreviewSnapshot(data))throw new Error("草稿回执无效");
    previewSnapshot=data;previewRows=data.rows.map(r=>({...r}));previewDirty=false;
    previewConfirmation=null;previewDiscardArmed=false;previewReselected.clear();
    const labels={current_draft:"已保存草稿，尚未应用",source_changed:"订阅已变化，请重新选择每条保留路线。",needs_reselect:"路线已变化，请重新选择每条保留路线。",unsupported_source:"当前订阅暂不支持",none:"暂无草稿"};
    previewMessage(labels[data.status]||"草稿状态未知");
  }
  async function inspectWebsitePreview() {
    const t=beginPreviewRequest();if(!t)return;
    previewConfirmation=null;
    try {const receipt=await previewPost("inspect",{});if(previewCurrent(t))acceptPreviewSnapshot(receipt);}
    catch(_){if(previewCurrent(t)){previewSnapshot=null;previewRows=[];previewMessage("草稿暂不可用，请重新读取。");}}
    finally{if(previewCurrent(t)){previewBusy=false;renderWebsitePreview();}}
  }
  function samePreviewRows(a,b) {
    const key=rows=>JSON.stringify(rows.map(previewChoice).sort((x,y)=>x.host.localeCompare(y.host)));
    return key(a)===key(b);
  }
  async function saveWebsitePreview(discard=false) {
    if(!previewEditable())return;
    const snap=previewSnapshot;
    const wanted=discard?[]:previewRows.map(previewChoice);
    if(!discard&&!wanted.length)return;
    if(!discard&&["source_changed","needs_reselect","unsupported_source"].includes(snap.status)&&
        snap.rows.some(old=>wanted.some(row=>row.host===old.host)&&!previewReselected.has(old.host))){
      previewMessage("订阅或路线已变化，请显式重新选择每条保留的网站路线。");return;
    }
    const t=beginPreviewRequest();if(!t)return;
    const body={nonce:snap.editNonce,expectedRevision:snap.revision??null};
    if(!discard){body.rows=wanted;body.reselectedHosts=[...previewReselected].filter(host=>wanted.some(row=>row.host===host));}
    try{
      const saved=await previewPost(discard?"discard":"save",body);
      if(!previewCurrent(t))return;
      if(saved?.ok!==true||saved.draftOnly!==true)throw new Error("草稿回执无效");
      const receipt=await previewPost("inspect",{});
      if(!previewCurrent(t))return;
      if(!validPreviewSnapshot(receipt)||!samePreviewRows(wanted,receipt.rows)||
          (discard?receipt.revision!=null:receipt.revision!==saved.revision))throw new Error("草稿未能确认");
      acceptPreviewSnapshot(receipt);
      previewMessage(discard?"草稿已删除":"草稿已保存，尚未应用");
    }catch(_){if(previewCurrent(t)){previewSnapshot=null;previewConfirmation=null;previewMessage("未能确认保存结果，请重新读取；不会自动重试。");}}
    finally{if(previewCurrent(t)){previewBusy=false;renderWebsitePreview();}}
  }
  async function prepareWebsitePreview(){
    if(!previewEditable()||previewDirty||!previewSnapshot.canPrepare||previewRows.length!==1)return;
    const row=previewRows[0], snap=previewSnapshot;
    const health=row.region?$("preview-health").value:null;
    if(row.region&&!health)return;
    const t=beginPreviewRequest();if(!t)return;
    try{
      const receipt=await previewPost("prepare",{nonce:snap.editNonce,expectedRevision:snap.revision,healthUrl:health});
      if(!previewCurrent(t))return;
      if(receipt?.ok!==true||receipt.confirmationRequired!==true||typeof receipt.applyNonce!=="string"||
         receipt.profileId!==snap.profileId||receipt.revision!==snap.revision||receipt.scope!=="current_session_only"||
         !samePreviewRows([row],[receipt.route])||
         (row.region&&(receipt.healthUrl!==health||
            JSON.stringify(receipt.route.members)!==JSON.stringify(row.members))))throw new Error("确认回执无效");
      previewConfirmation=receipt;
      previewMessage("请检查路线与健康检查地址，再确认是否试用。");
    }catch(_){if(previewCurrent(t)){previewSnapshot=null;previewConfirmation=null;previewMessage("不能准备试用，请重新读取草稿；不影响现有配置。");}}
    finally{if(previewCurrent(t)){previewBusy=false;renderWebsitePreview();}}
  }
  async function applyWebsitePreview(){
    if(!previewConfirmation||previewBusy)return;
    const receipt=previewConfirmation;
    const t=beginPreviewRequest();if(!t)return;
    previewConfirmation=null;previewSnapshot=null;renderWebsitePreview();
    try{
      const applied=await previewPost("apply",{nonce:receipt.applyNonce,confirm:true});
      if(!previewCurrent(t))return;
      if(applied?.ok!==true||applied.nativeReadback!==true||applied.scope!=="current_session_only"||
         applied.profileId!==receipt.profileId||applied.revision!==receipt.revision)throw new Error("未确认试用");
      const status=await previewPost("status",{});
      if(!previewCurrent(t))return;
      if(status?.session!=="verified"||status.profileId!==receipt.profileId||status.revision!==receipt.revision)
        throw new Error("会话未确认");
      showToast("本次会话已验证；草稿仍保留");
      previewMessage("本次会话已验证；草稿仍保留。");
    }catch(_){if(previewCurrent(t))previewMessage("未能确认试用结果，请查看本次会话；不会自动重试。");}
    finally{if(previewCurrent(t)){previewBusy=false;renderWebsitePreview();}await refreshState();}
  }
  async function queryWebsitePreviewStatus(){
    const t=beginPreviewRequest();if(!t)return;
    try{const status=await previewPost("status",{});if(previewCurrent(t))previewMessage(
      status?.session==="verified"?"本次会话已验证":
      status?.session==="none"?"暂无已验证的试用会话":"本次会话无法确认");}
    catch(_){if(previewCurrent(t))previewMessage("本次会话无法确认");}
    finally{if(previewCurrent(t)){previewBusy=false;renderWebsitePreview();}}
  }

  function coreToggleAction(st) {
    const c = st?.core;
    if (!c || typeof c.running !== "boolean" || telemetryMutations !== 0) return "";
    if (c.phase === "uncertain") {
      return !c.running && Number.isSafeInteger(c.pid) && c.pid > 0 ? "stop" : "";
    }
    if (c.phase == null || c.phase === "control-verified" || c.phase === "stopped") {
      if (c.running && (c.phase == null || c.phase === "control-verified")) return "stop";
      if (!c.running && !c.closing && (c.phase == null || c.phase === "stopped")) return "start";
    }
    return "";
  }

  function coreToggleAllowed(st) {
    return !!coreToggleAction(st);
  }

  function telemetryReadIsCurrent(epoch, serial, latest) {
    return epoch === telemetryEpoch && serial === latest && telemetryMutations === 0;
  }

  function clearTrafficSparkline() {
    trafficSamples.length = 0;
    const downEl = $("spark-down");
    const upEl = $("spark-up");
    if (downEl && typeof downEl.setAttribute === "function") downEl.setAttribute("points", "");
    if (upEl && typeof upEl.setAttribute === "function") upEl.setAttribute("points", "");
  }

  function renderTrafficSparkline() {
    const downEl = $("spark-down");
    const upEl = $("spark-up");
    if (!downEl || !upEl || typeof downEl.setAttribute !== "function") return;
    if (!trafficSamples.length) {
      downEl.setAttribute("points", "");
      upEl.setAttribute("points", "");
      return;
    }
    const maxVal = Math.max(
      1,
      ...trafficSamples.map((s) => Math.max(s.up, s.down)),
    );
    const width = 120;
    const height = 24;
    const padY = 2;
    const count = trafficSamples.length;
    const toPoints = (key) => trafficSamples.map((sample, idx) => {
      const x = count === 1 ? width : (idx / (count - 1)) * width;
      const y = padY + (1 - Math.min(1, sample[key] / maxVal)) * height;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    }).join(" ");
    downEl.setAttribute("points", toPoints("down"));
    upEl.setAttribute("points", toPoints("up"));
  }

  function retireTelemetry(keepDelays = false) {
    ++telemetryEpoch;
    ++stateReadSerial;
    ++connectionReadSerial;
    ++trafficReadSerial;
    connectionsData = null;
    retireProxyCatalogue(keepDelays);
    retireDnsCache();
    retireHistory();
    clearTrafficSparkline();
    $("stat-speed").textContent = "—";
    $("stat-total-traffic").textContent = "—";
    $("stat-connections").textContent = "—";
    renderConnections();
  }

  async function api(path, opts = {}) {
    const mutatesRoute = opts.method === "POST" && EXIT_ROUTE_MUTATIONS.has(path);
    if (mutatesRoute) {
      exitRouteMutations++;
      invalidateExitProbe();
      telemetryMutations++;
      clearRules();
      retireTelemetry(path === "/api/proxies/select");
    }
    try {
      const headers = Object.assign({ "Content-Type": "application/json" }, opts.headers || {});
      if (token) headers["X-Lxseek-Token"] = token;
      const res = await fetch(path, Object.assign({}, opts, { headers }));
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        const err = new Error(data.error || `HTTP ${res.status}`);
        err.status = res.status;
        throw err;
      }
      return data;
    } finally {
      if (mutatesRoute) {
        exitRouteMutations--;
        telemetryMutations--;
      }
    }
  }

  function buildGlobeModel() {
    const st = currentState;
    const core = st?.core || {};
    const running = Boolean(core.running && !core.closing && (core.phase == null || core.phase === "control-verified"));
    const settings = st?.settings || {};
    const cat = proxyCatalogueCurrent(proxiesData) ? proxiesData : null;
    const receipt = cat?.regionModel;
    const validRegion = receipt?.version === 1 && Array.isArray(receipt.order) &&
      receipt.nodes && typeof receipt.nodes === "object" && !Array.isArray(receipt.nodes);
    let regions = [];
    const rows = [];
    let selectedId = "";
    if (cat?.proxies && validRegion) {
      regions = receipt.order.map((id) => ({ id }));
      const map = cat.proxies;
      const activeGroup = (settings.mode === "global" && map.GLOBAL) ||
        (currentGroup && map[currentGroup]) ||
        Object.values(map).find((p) => p && Array.isArray(p.all) && p.all.length > 0 && p.name !== "GLOBAL");
      const nowName = activeGroup?.now || "";
      if (nowName && Object.hasOwn(receipt.nodes, nowName)) selectedId = nowName;
      for (const [name, info] of Object.entries(receipt.nodes)) {
        const single = typeof info?.automatic === "string" && /^[A-Z]{2}$/.test(info.automatic)
          ? [info.automatic]
          : (Array.isArray(info?.broad) && info.broad.length ? info.broad.slice() : null);
        if (!single) continue;
        rows.push({ id: name, kind: "leaf", regionIds: single });
      }
    } else if (running && st?.active_route && typeof st.active_route === "object") {
      const ar = st.active_route;
      const arRegions = Array.isArray(ar.regions)
        ? ar.regions.filter((id) => typeof id === "string" && /^[A-Z]{2}$/.test(id))
        : [];
      const activeRegion = typeof ar.region === "string" && /^[A-Z]{2}$/.test(ar.region)
        ? ar.region
        : "";
      const regionSet = new Set(arRegions);
      if (activeRegion) regionSet.add(activeRegion);
      regions = [...regionSet].map((id) => ({ id }));
      const seenRegions = new Set();
      if (activeRegion) {
        selectedId = ar.leaf_node || ar.node || activeRegion;
        rows.push({ id: selectedId, kind: "leaf", regionIds: [activeRegion] });
        seenRegions.add(activeRegion);
      }
      for (const id of arRegions) {
        if (seenRegions.has(id)) continue;
        rows.push({ id: `region:${id}`, kind: "leaf", regionIds: [id] });
      }
    }
    const traffic = st?.traffic &&
      Number.isFinite(st.traffic.upload_total) &&
      Number.isFinite(st.traffic.download_total)
      ? {
          upload: Math.max(0, Math.floor(st.traffic.upload_total)),
          download: Math.max(0, Math.floor(st.traffic.download_total)),
        }
      : null;
    return {
      connected: running,
      access: running ? "verified" : "unverified",
      capabilities: ["proxy_catalog", "traffic_totals"],
      host: "desktop",
      status: {
        state: running ? "ready" : "idle",
        mode: settings.mode || "rule",
        writePending: telemetryMutations > 0,
        token: {
          owner: "desktop",
          profile: { profile: st?.active_profile?.id || "", revision: "1" },
          generation: String(core.pid || 0),
          state_version: String(++globeStateVersion),
        },
      },
      proxies: { regions, rows, selected: selectedId },
      traffic,
    };
  }

  function syncGlobeFallback() {
    const fallback = $("hero-logo-fallback");
    if (!fallback || !globeInstance?.element) return;
    const ready = globeInstance.element.dataset?.texture === "ready";
    fallback.hidden = ready;
  }

  function updateGlobe() {
    if (!globeInstance) return;
    try {
      globeInstance.update(buildGlobeModel());
      syncGlobeFallback();
    } catch {
      const fallback = $("hero-logo-fallback");
      if (fallback) fallback.hidden = false;
    }
  }

  window.__LXSEEK_ATTACH_GLOBE__ = (createHomeGlobe) => {
    const orb = $("hero-orb");
    if (!orb || typeof createHomeGlobe !== "function" || globeInstance) return;
    try {
      globeInstance = createHomeGlobe(buildGlobeModel());
      if (globeInstance?.element && typeof orb.prepend === "function") {
        orb.prepend(globeInstance.element);
        if (typeof MutationObserver === "function") {
          new MutationObserver(syncGlobeFallback).observe(globeInstance.element, {
            attributes: true,
            attributeFilter: ["data-texture"],
          });
        }
        syncGlobeFallback();
      }
    } catch {
      globeInstance = null;
    }
  };

  function formatExpireDate(epochSec) {
    if (typeof epochSec !== "number" || epochSec <= 0) return "";
    const d = new Date(epochSec * 1000);
    if (Number.isNaN(d.getTime())) return "";
    const y = d.getFullYear();
    const m = String(d.getMonth() + 1).padStart(2, "0");
    const day = String(d.getDate()).padStart(2, "0");
    return `${y}-${m}-${day}`;
  }

  function renderV2Board(st) {
    const v2 = st?.v2board || {};
    const loggedIn = v2.logged_in === true;
    const acctDot = $("v2board-account-dot");
    const acctLabel = $("v2board-account-label");
    const balancePill = $("v2board-balance-pill");
    if (acctDot) acctDot.classList.toggle("online", loggedIn);
    if (acctLabel) {
      acctLabel.textContent = loggedIn ? (v2.email || "已登录") : "登录账户";
    }
    if (balancePill) {
      if (loggedIn && typeof v2.balance_cents === "number") {
        balancePill.textContent = `¥${(v2.balance_cents / 100).toFixed(2)}`;
        balancePill.hidden = false;
      } else {
        balancePill.hidden = true;
      }
    }

    const planEl = $("home-plan-name");
    const summaryEl = $("home-sub-summary");
    const expireEl = $("home-sub-expire");
    const progressEl = $("home-sub-progress");
    const syncBtn = $("btn-v2board-sync");
    const openBtn = $("btn-v2board-open");
    if (!summaryEl) return;

    const subInfo = st?.active_profile?.subscription_info || null;
    const used = loggedIn && typeof v2.used_bytes === "number"
      ? v2.used_bytes
      : (subInfo ? (Number(subInfo.upload) || 0) + (Number(subInfo.download) || 0) : null);
    const total = loggedIn && typeof v2.total_bytes === "number" && v2.total_bytes > 0
      ? v2.total_bytes
      : (subInfo && typeof subInfo.total === "number" && subInfo.total > 0 ? subInfo.total : null);
    const expire = loggedIn && typeof v2.expire_epoch === "number" && v2.expire_epoch > 0
      ? v2.expire_epoch
      : (subInfo && typeof subInfo.expire === "number" && subInfo.expire > 0 ? subInfo.expire : null);

    if (planEl) {
      planEl.textContent = loggedIn
        ? (v2.plan_name || "已登录")
        : (st?.active_profile ? st.active_profile.name : "未登录");
    }
    if (syncBtn) syncBtn.hidden = !loggedIn;
    if (openBtn) openBtn.textContent = loggedIn ? "账户" : "账户登录";

    if (total && used !== null) {
      const pct = Math.min(100, Math.max(0, Math.round((used / total) * 100)));
      summaryEl.textContent = `已用 ${formatBytes(used)} / ${formatBytes(total)} (${pct}%)`;
      if (progressEl) {
        progressEl.value = pct;
        progressEl.hidden = false;
      }
    } else if (used !== null && used > 0) {
      summaryEl.textContent = `已用 ${formatBytes(used)}`;
      if (progressEl) progressEl.hidden = true;
    } else if (loggedIn) {
      summaryEl.textContent = v2.email ? `账户：${v2.email}` : "已登录，点击同步刷新套餐信息。";
      if (progressEl) progressEl.hidden = true;
    } else {
      summaryEl.textContent = st?.active_profile
        ? `当前使用：${st.active_profile.name}（登录账户可自动同步流量与到期时间）`
        : "登录后自动同步套餐与流量进度，也可在「订阅」页导入链接。";
      if (progressEl) progressEl.hidden = true;
    }
    if (expireEl) {
      const dt = formatExpireDate(expire);
      expireEl.textContent = dt ? `到期 ${dt}` : "";
    }

    const originSelect = $("v2board-origin-select");
    if (originSelect) {
      const origins = Array.isArray(v2.origins) ? v2.origins : [];
      const prev = originSelect.value;
      originSelect.innerHTML = "";
      if (origins.length) {
        for (const o of origins) {
          const opt = document.createElement("option");
          opt.value = o;
          opt.textContent = o;
          originSelect.append(opt);
        }
        originSelect.hidden = false;
        originSelect.value = origins.includes(prev) ? prev : (v2.active_origin && origins.includes(v2.active_origin) ? v2.active_origin : origins[0]);
      } else {
        originSelect.hidden = true;
      }
    }
    const logoutBtn = $("btn-v2board-logout");
    const modalSyncBtn = $("btn-v2board-modal-sync");
    const loginBtn = $("btn-v2board-login");
    if (logoutBtn) logoutBtn.hidden = !loggedIn;
    if (modalSyncBtn) modalSyncBtn.hidden = !loggedIn;
    if (loginBtn) loginBtn.textContent = loggedIn ? "切换账户 / 重新登录" : "登录并同步";
  }

  function applyTheme(theme) {
    if (theme === "dark" || theme === "light") {
      document.documentElement.setAttribute("data-theme", theme);
    } else {
      document.documentElement.removeAttribute("data-theme");
    }
  }

  function modeLabel(mode) {
    if (mode === "global") return "所有连接均走代理出口";
    if (mode === "direct") return "所有连接均直接访问";
    return "按分流规则自动选择直连或代理";
  }

  function applyTraffic(traffic) {
    const value = (n, format) => Number.isFinite(n) && n >= 0 ? format(n) : "—";
    const up = value(traffic?.up_bps, formatRate);
    const down = value(traffic?.down_bps, formatRate);
    const totalUp = value(traffic?.upload_total, formatBytes);
    const totalDown = value(traffic?.download_total, formatBytes);
    $("stat-speed").textContent = up === "—" && down === "—" ? "—" : `↑ ${up} · ↓ ${down}`;
    $("stat-total-traffic").textContent = totalUp === "—" && totalDown === "—" ? "—" : `累计 ↑ ${totalUp} · ↓ ${totalDown}`;
    if (traffic && Number.isFinite(traffic.up_bps) && traffic.up_bps >= 0 &&
      Number.isFinite(traffic.down_bps) && traffic.down_bps >= 0) {
      trafficSamples.push({ up: traffic.up_bps, down: traffic.down_bps });
      if (trafficSamples.length > MAX_TRAFFIC_SAMPLES) {
        trafficSamples.splice(0, trafficSamples.length - MAX_TRAFFIC_SAMPLES);
      }
      renderTrafficSparkline();
    } else {
      clearTrafficSparkline();
    }
  }

  function renderActiveNode(st) {
    const groupEl = $("home-active-group");
    const nodeEl = $("home-active-node");
    const metaEl = $("home-active-meta");
    const regionEl = $("home-active-region");
    const delayEl = $("home-active-delay");
    if (!nodeEl || !metaEl) return;

    const core = st?.core || {};
    const running = Boolean(core.running && !core.closing && (core.phase == null || core.phase === "control-verified"));
    const mode = st?.settings?.mode || "rule";
    if (!running) {
      if (groupEl) groupEl.textContent = "当前出口节点";
      nodeEl.textContent = "未连接";
      metaEl.textContent = "启动代理核心后显示当前路由节点";
      if (regionEl) regionEl.hidden = true;
      if (delayEl) delayEl.hidden = true;
      return;
    }
    if (mode === "direct") {
      if (groupEl) groupEl.textContent = "当前出站模式";
      nodeEl.textContent = "直连模式（不经代理节点）";
      metaEl.textContent = "所有流量直接访问目标地址";
      if (regionEl) regionEl.hidden = true;
      if (delayEl) delayEl.hidden = true;
      return;
    }

    let summary = null;
    const cat = proxyCatalogueCurrent(proxiesData) ? proxiesData : null;
    if (cat?.proxies) {
      const map = cat.proxies;
      const g = (mode === "global" && map.GLOBAL) ||
        (currentGroup && map[currentGroup]) ||
        Object.values(map).find((p) => p && Array.isArray(p.all) && p.all.length > 0 && p.name !== "GLOBAL");
      if (g) {
        const selected = g.now || "";
        let leafName = selected;
        const visited = new Set([g.name]);
        for (let i = 0; i < 8 && leafName && !visited.has(leafName); i++) {
          visited.add(leafName);
          const next = map[leafName]?.now;
          if (typeof next === "string" && next) leafName = next;
          else break;
        }
        const leaf = map[leafName] || map[selected] || null;
        const d = leaf ? latencyValue(leaf) : null;
        const rInfo = cat.regionModel?.nodes && Object.hasOwn(cat.regionModel.nodes, leafName)
          ? cat.regionModel.nodes[leafName]
          : null;
        const rCode = (typeof rInfo?.automatic === "string" && /^[A-Z]{2}$/.test(rInfo.automatic))
          ? rInfo.automatic
          : (Array.isArray(rInfo?.broad) && rInfo.broad.length === 1 ? rInfo.broad[0] : "");
        summary = {
          group: g.name,
          node: selected,
          leaf_node: leafName,
          node_type: leaf?.type || "",
          delay: typeof d === "number" && d > 0 ? d : null,
          region: rCode || null,
          nodes_count: st?.active_route?.nodes_count ?? null,
        };
      }
    }
    if (!summary && st?.active_route && typeof st.active_route === "object") {
      summary = st.active_route;
    }
    if (!summary || (!summary.leaf_node && !summary.node)) {
      if (groupEl) groupEl.textContent = mode === "global" ? "GLOBAL" : "当前出口节点";
      nodeEl.textContent = "等待节点信息";
      metaEl.textContent = "打开「节点」页查看完整代理组与测速";
      if (regionEl) regionEl.hidden = true;
      if (delayEl) delayEl.hidden = true;
      return;
    }
    if (groupEl) groupEl.textContent = summary.group || "当前出口节点";
    const displayNode = summary.leaf_node || summary.node;
    nodeEl.textContent = displayNode;
    const metaParts = [];
    if (summary.node && summary.leaf_node && summary.node !== summary.leaf_node) {
      metaParts.push(`经 ${summary.node}`);
    }
    if (summary.node_type) metaParts.push(summary.node_type);
    if (Number.isSafeInteger(summary.nodes_count) && summary.nodes_count > 0) {
      metaParts.push(`共 ${summary.nodes_count} 个节点`);
    }
    metaEl.textContent = metaParts.length ? metaParts.join(" · ") : "已选中";
    if (regionEl) {
      if (summary.region && /^[A-Z]{2}$/.test(summary.region)) {
        regionEl.textContent = regionName(summary.region);
        regionEl.hidden = false;
      } else {
        regionEl.hidden = true;
      }
    }
    if (delayEl) {
      if (typeof summary.delay === "number" && summary.delay > 0) {
        applyLatencyBadge(delayEl, summary.delay);
        delayEl.hidden = false;
      } else {
        delayEl.hidden = true;
      }
    }
  }

  function renderCoreLogs() {
    const el = $("core-logs");
    if (!el) return;
    const logs = (currentState?.core && currentState.core.logs) || [];
    const query = ($("log-search")?.value || "").trim().toLowerCase();
    const filtered = query ? logs.filter((line) => String(line).toLowerCase().includes(query)) : logs;
    if (!logs.length) {
      el.textContent = "暂无日志";
    } else if (!filtered.length) {
      el.textContent = "无匹配日志";
    } else {
      el.textContent = filtered.join("\n");
    }
  }

  function renderState(st, updateTraffic = true) {
    const scopeChanged = connectionScope(currentState) !== connectionScope(st);
    const proxiesChanged = proxyScope(currentState) !== proxyScope(st);
    const ruleScopeChanged = ruleScope(currentState) !== ruleScope(st);
    const historyProfileChanged = currentState?.active_profile?.id !== st?.active_profile?.id;
    const websitePreviewChanged=previewScope(currentState)!==previewScope(st);
    currentState = st;
    if(websitePreviewChanged)clearWebsitePreview();else renderWebsitePreview();
    if (ruleScopeChanged) clearRules();
    if (historyProfileChanged) retireHistory();
    $("btn-refresh-rules").disabled = !ruleScope(st) || telemetryMutations !== 0;
    if (scopeChanged) retireTelemetry();
    else if (proxiesChanged) retireProxyCatalogue();
    syncDnsControls();
    syncHistoryControls();
    updateExitProbeScope(st);
    const core = st.core || {};
    const running = Boolean(core.running && (core.phase == null || core.phase === "control-verified"));
    const action = coreToggleAction(st);
    const toggleAllowed = !!action;
    const lifecycleLabel = core.phase === "starting" ? "正在启动代理"
      : core.phase === "stopping" ? "正在停止代理"
      : core.phase === "uncertain" ? "核心状态暂不可用"
      : core.closing && !running ? "等待退出"
      : !toggleAllowed ? "连接状态暂不可用"
      : running ? "代理运行中" : "代理已停止";
    const settings = st.settings || {};
    applyTheme(settings.theme || "system");

    $("sidebar-version").textContent = `桌面版 v${st.app_version}`;
    $("overview-platform-badge").textContent = `${st.os} · ${st.arch}`;
    $("sidebar-dot").classList.toggle("running", running && !core.closing);
    $("sidebar-status-text").textContent = lifecycleLabel === "代理运行中" ? "运行中"
      : lifecycleLabel === "代理已停止" ? "已停止" : lifecycleLabel;

    $("hero-orb").classList.toggle("running", running && !core.closing);
    $("hero-orb").disabled = !toggleAllowed;
    $("hero-title").textContent = lifecycleLabel;
    $("hero-subtitle").textContent = running
      ? `配置：${st.core.active_profile_name || "-"} · 本地端口 ${settings.mixed_port}`
      : (st.active_profile ? `就绪配置：${st.active_profile.name}` : "选择或导入配置后启动本地核心");
    $("btn-core-toggle").disabled = !toggleAllowed;
    $("btn-core-toggle").textContent = !toggleAllowed ? "等待核心状态"
      : core.phase === "uncertain" ? "重试停止" : action === "stop" ? "停止代理" : "启动代理";

    const errEl = $("hero-error");
    if (st.core && st.core.last_error) {
      errEl.textContent = st.core.last_error;
      errEl.hidden = false;
    } else {
      errEl.hidden = true;
    }

    document.querySelectorAll(".pill-btn[data-mode]").forEach((btn) => {
      btn.setAttribute("aria-pressed", String(btn.dataset.mode === settings.mode));
    });
    $("mode-hint").textContent = modeLabel(settings.mode);

    const telemetryReadable = !!connectionScope(st) && telemetryMutations === 0;
    if (scopeChanged || updateTraffic || !telemetryReadable) applyTraffic(telemetryReadable ? st.traffic : null);
    if (!telemetryReadable && !scopeChanged) renderConnections();
    $("stat-connections").textContent = telemetryReadable && Number.isSafeInteger(st.connections_count) &&
      st.connections_count >= 0 ? String(st.connections_count) : "—";
    $("stat-port").textContent = String(settings.mixed_port ?? 7890);
    $("stat-profile").textContent = st.active_profile ? st.active_profile.name : "未选择";
    $("stat-core-version").textContent = running
      ? (st.core.core_version || "已连接")
      : (st.core.core_path ? "已就绪" : "未找到核心");

    const mmdb = Boolean(st.core && st.core.geo_mmdb_ready);
    const site = Boolean(st.core && st.core.geo_geosite_ready);
    $("stat-geo-status").textContent = mmdb && site ? "已就绪" : (mmdb || site ? "部分就绪" : "缺失");
    $("stat-geo-detail").textContent = `Country.mmdb ${mmdb ? "✓" : "✗"} · geosite.dat ${site ? "✓" : "✗"}`;

    const sp = st.sysproxy || {};
    $("proxy-http-url").textContent = sp.http_proxy_url || "";
    $("proxy-socks-url").textContent = sp.socks_proxy_url || "";
    $("proxy-shell-export").textContent = sp.shell_export || "";
    $("sysproxy-note").textContent = sp.note || "";
    const spBtn = $("btn-sysproxy-toggle");
    spBtn.disabled = !sp.supported;
    spBtn.textContent = sp.supported
      ? (sp.enabled ? "关闭系统代理" : "开启系统代理")
      : "仅手动配置";
    const tunBtn = $("btn-tun-toggle");
    if (tunBtn) {
      tunBtn.textContent = settings.tun_enabled ? "关闭 TUN" : "开启 TUN";
      tunBtn.setAttribute?.("aria-pressed", String(Boolean(settings.tun_enabled)));
    }
    $("row-auto-sysproxy").hidden = !sp.supported;

    const auto = st.autostart || {};
    const autoKnown = auto.supported === true && typeof auto.enabled === "boolean";
    $("row-autostart").hidden = (!auto.supported && !st.service_mode) || (st.os === "linux" && st.service_mode);
    $("autostart-title").textContent = st.service_mode ? "登录启动（桌面专用）" : "桌面登录后启动";
    $("set-autostart").disabled = !autoKnown;
    $("set-autostart").indeterminate = !autoKnown;
    $("set-autostart").checked = autoKnown && auto.enabled;
    $("autostart-detail").textContent = (auto.detail || "注册状态暂不可用") + "；不是机器开机服务。";
    renderUserService();
    renderV2Board(st);
    renderActiveNode(st);
    updateGlobe();

    if (!settingsDirty) {
      $("set-mixed-port").value = String(settings.mixed_port ?? 7890);
      $("set-service-port").value = String(settings.service_port ?? 19527);
      $("set-allow-lan").checked = Boolean(settings.allow_lan);
      $("set-close-quits").checked = Boolean(settings.close_quits);
      $("set-auto-start-core").checked = Boolean(settings.auto_start_core);
      $("set-auto-sysproxy").checked = Boolean(settings.auto_sysproxy);
      if ($("set-tun-enabled")) $("set-tun-enabled").checked = Boolean(settings.tun_enabled);
      if ($("set-use-proxy-for-sub")) $("set-use-proxy-for-sub").checked = Boolean(settings.use_proxy_for_sub);
      if ($("set-sysproxy-bypass")) $("set-sysproxy-bypass").value = String(settings.sysproxy_bypass || "");
    }
    // A draft import is independent of unsaved settings and periodic state.
    if ($("import-url-use-proxy") && !importUseProxyTouched && !importUrlPending) {
      $("import-url-use-proxy").checked = Boolean(settings.use_proxy_for_sub);
    }
    $("row-close-quits").hidden = !st.has_tray;

    $("info-core-path").textContent = st.core.core_path || "未找到（请将 lxseek 与桌面程序同目录放置）";
    $("info-data-dir").textContent = st.data_dir || "-";
    $("info-service-url").textContent = st.service_url || "-";
    renderCoreLogs();
    if (activeTab === "proxies" && proxiesChanged && proxyScope(st) && telemetryMutations === 0) refreshProxies();
  }

  function formatSubscriptionSummary(info) {
    if (!info || typeof info !== "object") return "";
    const parts = [];
    const used = (Number(info.upload) || 0) + (Number(info.download) || 0);
    if (typeof info.total === "number" && info.total > 0) {
      parts.push(`已用 ${formatBytes(used)} / ${formatBytes(info.total)}`);
    } else if (used > 0) {
      parts.push(`已用 ${formatBytes(used)}`);
    }
    if (typeof info.expire === "number" && info.expire > 0) {
      const d = new Date(info.expire * 1000);
      if (!Number.isNaN(d.getTime())) {
        const y = d.getFullYear();
        const m = String(d.getMonth() + 1).padStart(2, "0");
        const day = String(d.getDate()).padStart(2, "0");
        parts.push(`到期 ${y}-${m}-${day}`);
      }
    }
    return parts.join(" · ");
  }

  async function refreshState() {
    if (telemetryMutations !== 0) return;
    const epoch = telemetryEpoch, serial = ++stateReadSerial, trafficSerial = ++trafficReadSerial;
    try {
      const st = await api("/api/state");
      if (telemetryReadIsCurrent(epoch, serial, stateReadSerial)) {
        const gate = $("auth-gate");
        if (gate) gate.hidden = true;
        renderState(st, trafficSerial === trafficReadSerial);
      }
    } catch (e) {
      if (telemetryReadIsCurrent(epoch, serial, stateReadSerial)) {
        invalidateExitProbe();
        currentState = null;
        clearWebsitePreview();
        clearRules();
        $("sidebar-dot").classList.toggle("running", false);
        $("hero-orb").classList.toggle("running", false);
        $("sidebar-status-text").textContent = "连接状态暂不可用";
        $("hero-title").textContent = "连接状态暂不可用";
        $("btn-core-toggle").disabled = true;
        $("btn-core-toggle").textContent = "等待核心状态";
        retireTelemetry();
        updateGlobe();
        if (e?.status === 401 && $("auth-gate")) {
          $("auth-gate").hidden = false;
        } else {
          showToast(`连接本地服务失败: ${e.message}`, 4000);
        }
      }
    }
  }

  function formatUpdatedAt(epochSec) {
    if (typeof epochSec !== "number" || epochSec <= 0) return "";
    const d = new Date(epochSec * 1000);
    if (Number.isNaN(d.getTime())) return "";
    const pad = (n) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  }

  async function refreshProfiles() {
    try {
      const data = await api("/api/profiles");
      const list = data.profiles || [];
      $("profiles-count").textContent = `${list.length} 项`;
      const container = $("profiles-list");
      container.innerHTML = "";
      if (!list.length) {
        const p = document.createElement("p");
        p.className = "small";
        p.textContent = "暂未导入任何配置。";
        container.append(p);
        return;
      }
      for (const p of list) {
        const active = p.id === data.active_profile_id;
        const row = document.createElement("div");
        row.className = "profile-row" + (active ? " active" : "");

        const info = document.createElement("div");
        const title = document.createElement("strong");
        title.textContent = p.name + (active ? "（当前）" : "");
        const meta = document.createElement("div");
        meta.className = "small";
        const subSummary = formatSubscriptionSummary(p.subscription_info);
        const updatedAt = formatUpdatedAt(p.updated_at_epoch);
        meta.textContent = `${(p.bytes / 1024).toFixed(1)} KB`
          + (subSummary ? ` · ${subSummary}` : "")
          + (updatedAt ? ` · 更新于 ${updatedAt}` : "")
          + (p.source_present === true ? " · 订阅链接" : " · 本地配置");
        info.append(title, meta);

        const actions = document.createElement("div");
        actions.className = "profile-actions";
        if (p.source_present === true) {
          const refreshBtn = document.createElement("button");
          refreshBtn.className = "btn compact";
          refreshBtn.textContent = "更新";
          refreshBtn.onclick = async () => {
            refreshBtn.disabled = true;
            refreshBtn.textContent = "更新中…";
            try {
              const res = await api("/api/profiles/refresh", { method: "POST", body: JSON.stringify({ id: p.id }) });
              if (res.state) renderState(res.state);
              await refreshProfiles();
              showToast(`已更新 ${p.name}`);
            } catch (e) {
              showToast(e.message, 4500);
            } finally {
              refreshBtn.disabled = false;
              refreshBtn.textContent = "更新";
            }
          };
          actions.append(refreshBtn);
        }
        if (!active) {
          const useBtn = document.createElement("button");
          useBtn.className = "btn compact strong";
          useBtn.textContent = "使用";
          useBtn.onclick = async () => {
            try {
              const st = await api("/api/profiles/select", { method: "POST", body: JSON.stringify({ id: p.id }) });
              renderState(st);
              await refreshProfiles();
              showToast(`已切换到 ${p.name}`);
            } catch (e) {
              showToast(e.message, 4000);
            }
          };
          actions.append(useBtn);
        }
        const delBtn = document.createElement("button");
        delBtn.className = "btn compact danger-btn";
        delBtn.textContent = "删除";
        delBtn.onclick = async () => {
          try {
            const st = await api("/api/profiles/delete", { method: "POST", body: JSON.stringify({ id: p.id }) });
            renderState(st);
            await refreshProfiles();
            showToast(`已删除 ${p.name}`);
          } catch (e) {
            showToast(e.message, 4000);
          }
        };
        actions.append(delBtn);

        row.append(info, actions);
        container.append(row);
      }
    } catch (e) {
      showToast(`读取配置失败: ${e.message}`, 4000);
    }
  }

  function latencyValue(node) {
    if (nodeDelays.has(node.name)) return nodeDelays.get(node.name);
    const hist = node.history;
    if (Array.isArray(hist) && hist.length) {
      const last = hist[hist.length - 1];
      if (last && typeof last.delay === "number" && last.delay > 0) return last.delay;
    }
    return null;
  }

  function applyLatencyBadge(el, value) {
    el.className = "lat-badge";
    if (value === "timeout") {
      el.textContent = "超时";
      el.classList.add("lat-bad");
    } else if (typeof value === "number" && value > 0) {
      el.textContent = `${value} ms`;
      if (value < 150) el.classList.add("lat-good");
      else if (value <= 400) el.classList.add("lat-mid");
      else el.classList.add("lat-bad");
    } else {
      el.textContent = "测速";
    }
  }

  let selectedProxyRegion = "";
  function regionName(id) {
    try { return new Intl.DisplayNames(["zh-CN"], {type:"region"}).of(id) || id; }
    catch (_) { return id; }
  }

  function renderProxyRegion(catalogue, group) {
    const control = $("proxy-region");
    const receipt = catalogue?.regionModel;
    const nodes = receipt?.nodes;
    const order = receipt?.order;
    const valid = receipt?.version === 1 && Array.isArray(order) &&
      new Set(order).size === order.length && order.every(id => /^[A-Z]{2}$/.test(id)) &&
      nodes && typeof nodes === "object" && !Array.isArray(nodes);
    const counts = new Map();
    const groupMembers = [...new Set(group?.all || [])];
    if (valid) {
      for (const name of groupMembers) {
        const item = Object.hasOwn(nodes,name) ? nodes[name] : null;
        if (!Array.isArray(item?.broad)) continue;
        for (const id of new Set(item.broad)) {
          if (order.includes(id)) counts.set(id,(counts.get(id)||0)+1);
        }
      }
    }
    if (group && (!valid || !counts.has(selectedProxyRegion))) selectedProxyRegion = "";
    control.innerHTML = "";
    const all = document.createElement("option");
    all.value = "";
    all.textContent = group ? `全部地区 (${groupMembers.length})` : "全部地区";
    control.append(all);
    if (valid) {
      for (const id of order) {
        const count = counts.get(id);
        if (!count) continue;
        const opt=document.createElement("option");
        opt.value=id;
        opt.textContent=`${regionName(id)} (${count})`;
        control.append(opt);
      }
    }
    control.value = valid && group ? selectedProxyRegion : "";
    control.disabled = !valid || counts.size === 0;
    const chipsBar = $("proxy-region-chips");
    if (chipsBar) {
      chipsBar.innerHTML = "";
      if (!valid || counts.size === 0) {
        chipsBar.hidden = true;
      } else {
        chipsBar.hidden = false;
        const makeChip = (value, label) => {
          const hit = document.createElement("button");
          hit.type = "button";
          hit.className = "chip-hit";
          hit.setAttribute("aria-pressed", String(selectedProxyRegion === value));
          const chip = document.createElement("span");
          chip.className = "chip";
          chip.textContent = label;
          hit.append(chip);
          hit.onclick = () => {
            selectedProxyRegion = value;
            renderProxies();
          };
          return hit;
        };
        chipsBar.append(makeChip("", `全部 (${groupMembers.length})`));
        for (const id of order) {
          const count = counts.get(id);
          if (!count) continue;
          chipsBar.append(makeChip(id, `${regionName(id)} (${count})`));
        }
      }
    }
    return valid && group && selectedProxyRegion
      ? new Set(groupMembers.filter(name => Object.hasOwn(nodes,name) &&
          Array.isArray(nodes[name]?.broad) && nodes[name].broad.includes(selectedProxyRegion)))
      : null;
  }

  function renderProxies() {
    const empty = $("proxies-empty");
    const grid = $("proxies-grid");
    const select = $("group-select");
    const typeBadge = $("group-type-badge");
    grid.innerHTML = "";

    const catalogue = proxiesData;
    const current = proxyCatalogueCurrent(catalogue);
    const map = (current && catalogue.proxies) || {};
    const isGlobalMode = currentState?.settings?.mode === "global";
    const groups = Object.values(map).filter((p) =>
      p && typeof p.name === "string" && Array.isArray(p.all) && p.all.length > 0 &&
      (isGlobalMode || p.name !== "GLOBAL") && p.name !== catalogue?.previewProtectedGroup && map[p.name] === p
    );
    if (isGlobalMode) {
      groups.sort((a, b) => (a.name === "GLOBAL" ? -1 : b.name === "GLOBAL" ? 1 : 0));
    }
    $("btn-test-all-proxies").disabled = !groups.length || !!proxyBatch;
    $("btn-test-all-proxies").textContent = proxyBatch ? "测速中…" : "全部测速";
    select.disabled = !groups.length;
    if (!groups.length) {
      if (typeBadge) typeBadge.hidden = true;
      renderProxyRegion(null,null);
      select.innerHTML = "";
      empty.hidden = false;
      $("proxies-empty-title").textContent = current ? "暂无可选节点组"
        : proxyScope(currentState) ? "节点数据暂不可用" : "暂无可用节点";
      $("proxies-empty-detail").textContent = current ? "当前配置没有此页面可选的代理组。"
        : proxyScope(currentState) ? "等待已确认的节点列表，请刷新。" : "请先导入订阅并启动代理核心。";
      updateGlobe();
      return;
    }
    empty.hidden = true;

    if (!groups.some((g) => g.name === currentGroup)) {
      currentGroup = groups[0].name;
    }
    select.innerHTML = "";
    for (const g of groups) {
      const opt = document.createElement("option");
      opt.value = g.name;
      opt.textContent = `${g.name} (${g.all.length})`;
      opt.selected = g.name === currentGroup;
      select.append(opt);
    }

    const activeGroup = map[currentGroup];
    const groupType = String(activeGroup.type || "");
    const isSelectable = activeGroup.name === "GLOBAL" || groupType.toLowerCase() === "selector";
    if (typeBadge) {
      typeBadge.hidden = false;
      typeBadge.textContent = isSelectable ? "手动选择" : `${groupType || "自动"} · 自动组（只读）`;
    }
    const query = ($("proxy-search").value || "").trim().toLowerCase();
    const sortByDelay = $("proxy-sort-delay").checked;
    const filteredMembers=renderProxyRegion(catalogue,activeGroup);
    let nodes = activeGroup.all.map((name) => map[name] || { name, type: "Node", history: [] });
    if (filteredMembers) nodes=nodes.filter(n=>filteredMembers.has(n.name));
    if (query) {
      nodes = nodes.filter((n) => `${n.name} ${n.type || ""}`.toLowerCase().includes(query));
    }
    if (sortByDelay) {
      nodes.sort((a, b) => {
        const da = latencyValue(a);
        const db = latencyValue(b);
        const va = typeof da === "number" && da > 0 ? da : Number.MAX_SAFE_INTEGER;
        const vb = typeof db === "number" && db > 0 ? db : Number.MAX_SAFE_INTEGER;
        return va - vb;
      });
    }

    if (!nodes.length) {
      empty.hidden=false;
      $("proxies-empty-title").textContent="暂无匹配节点";
      $("proxies-empty-detail").textContent="试试清空搜索或地区筛选。";
    }
    for (const node of nodes) {
      const card = document.createElement("button");
      card.type = "button";
      card.className = "node-item" + (activeGroup.now === node.name ? " selected" : "") + (isSelectable ? "" : " readonly");

      const head = document.createElement("div");
      head.className = "node-item-head";
      const nm = document.createElement("span");
      nm.className = "node-item-name";
      nm.textContent = node.name;
      const testBtn = document.createElement("span");
      applyLatencyBadge(testBtn, latencyValue(node));
      testBtn.onclick = async (ev) => {
        ev.stopPropagation();
        if (currentGroup !== activeGroup.name) return;
        const ticket = beginProxyDelay(catalogue, [node.name]);
        if (!ticket) return;
        testBtn.textContent = "…";
        try {
          const res = await api("/api/proxies/delay", { method: "POST", body: JSON.stringify({ name: node.name }) });
          if (!acceptsProxyDelay(ticket, node.name)) return;
          const value = Number.isFinite(res.delay) && res.delay > 0 ? res.delay : "timeout";
          nodeDelays.set(node.name, value);
          if (currentGroup === activeGroup.name) renderProxies();
        } catch {
          if (!acceptsProxyDelay(ticket, node.name)) return;
          nodeDelays.set(node.name, "timeout");
          if (currentGroup === activeGroup.name) renderProxies();
        }
      };
      head.append(nm, testBtn);

      const meta = document.createElement("div");
      meta.className = "node-item-meta";
      const tp = document.createElement("span");
      tp.className = "small";
      tp.textContent = node.type || "";
      const sel = document.createElement("span");
      sel.className = "small";
      sel.textContent = activeGroup.now === node.name ? (isSelectable ? "当前选中" : "当前自动") : "";
      meta.append(tp, sel);

      card.append(head, meta);
      card.onclick = async () => {
        if (!isSelectable) {
          showToast("当前代理组为自动选择模式，无需手动切换");
          return;
        }
        if (!proxyCatalogueCurrent(catalogue) || currentGroup !== activeGroup.name ||
            !activeGroup.all.includes(node.name)) return;
        const key = proxyCatalogueScope;
        const group = activeGroup.name;
        // Starting the POST retires the old catalogue synchronously; another
        // route mutation supersedes this one. Never write an optimistic now.
        const write = api("/api/proxies/select", { method: "POST", body: JSON.stringify({ group, name: node.name }) });
        const epoch = telemetryEpoch;
        const currentWrite = () => epoch === telemetryEpoch && telemetryMutations === 0 &&
          key === proxyScope(currentState);
        try {
          await write;
        } catch {
          if (!currentWrite()) return;
          await refreshProxies(group);
          if (currentWrite()) showToast("节点切换结果未能确认，请核对当前选择", 4000);
          return;
        }
        if (!currentWrite()) return;
        const receipt = await refreshProxies(group);
        if (!currentWrite()) return;
        const actual = receipt?.proxies?.[group];
        if (proxyCatalogueCurrent(receipt) && actual?.name === group &&
            Array.isArray(actual.all) && actual.all.includes(node.name) && actual.now === node.name) {
          showToast(`已切换 ${group} → ${node.name}`);
        } else {
          showToast("节点切换结果未能确认，请核对当前选择", 4000);
        }
      };
      grid.append(card);
    }
    updateGlobe();
  }

  async function refreshProxies(preferredGroup) {
    const key = proxyScope(currentState);
    if (!key || telemetryMutations !== 0) {
      retireProxyCatalogue();
      return null;
    }
    const epoch = telemetryEpoch, serial = ++proxyReadSerial;
    const accepts = () => telemetryReadIsCurrent(epoch, serial, proxyReadSerial) &&
      key === proxyScope(currentState);
    try {
      const data = await api("/api/proxies");
      if (!accepts()) return null;
      if (!data?.proxies || typeof data.proxies !== "object" || Array.isArray(data.proxies))
        throw new Error("节点数据暂不可用");
      proxiesData = data;
      proxyCatalogueScope = key;
      proxyBatch = null;
      // Keep delay bookkeeping bounded by the current catalogue even when
      // an external provider changes membership without changing the PID.
      const members = new Set(Object.keys(data.proxies));
      for (const entry of Object.values(data.proxies)) {
        if (Array.isArray(entry?.all)) for (const name of entry.all) members.add(name);
      }
      for (const name of nodeDelays.keys()) if (!members.has(name)) nodeDelays.delete(name);
      for (const name of nodeDelayReads.keys()) if (!members.has(name)) nodeDelayReads.delete(name);
      if (typeof preferredGroup === "string") currentGroup = preferredGroup;
      renderProxies();
      return data;
    } catch {
      if (!accepts()) return null;
      retireProxyCatalogue();
      return null;
    }
  }

  function renderConnections() {
    const empty = $("connections-empty");
    const wrap = $("connections-table-wrap");
    const tbody = $("connections-tbody");
    tbody.innerHTML = "";

    const readable = !!connectionScope(currentState) && telemetryMutations === 0;
    const known = readable && Array.isArray(connectionsData?.connections) &&
      Number.isSafeInteger(connectionsData?.total) && connectionsData.total >= 0;
    const raw = known ? connectionsData.connections : [];
    const total = known ? connectionsData.total : 0;
    const query = ($("conn-search").value || "").trim().toLowerCase();
    const list = query
      ? raw.filter((c) => {
          const md = c.metadata || {};
          const hay = `${md.host || ""} ${md.destinationIP || ""} ${c.rule || ""} ${c.rulePayload || ""} ${(c.chains || []).join(" ")}`.toLowerCase();
          return hay.includes(query);
        })
      : raw;

    const uncertain = !currentState || (currentState.core?.phase != null &&
      currentState.core.phase !== "stopped" && !readable);
    const summary = telemetryMutations > 0 ? "正在更新连接"
      : uncertain ? "连接状态暂不可用"
      : !readable ? "代理核心未运行"
      : !known ? "连接数据暂不可用"
      : `当前共 ${total} 条活跃连接${total > raw.length ? `（显示前 ${raw.length} 条）` : ""}`;
    $("connections-summary").textContent = summary;

    if (!list.length) {
      $("connections-empty-title").textContent = known
        ? (query && raw.length ? "无匹配连接" : "暂无活跃连接") : summary;
      $("connections-empty-detail").textContent = known
        ? (query && raw.length ? "请调整搜索条件。" : "产生网络流量后将在此显示。")
        : "等待已确认的核心状态和连接数据。";
      empty.hidden = false;
      wrap.hidden = true;
      return;
    }
    empty.hidden = true;
    wrap.hidden = false;

    for (const c of list) {
      const md = c.metadata || {};
      const host = md.host || md.destinationIP || "-";
      const port = md.destinationPort ? `:${md.destinationPort}` : "";
      const tr = document.createElement("tr");

      const tdHost = document.createElement("td");
      tdHost.className = "conn-host";
      tdHost.title = `${host}${port}`;
      tdHost.textContent = `${host}${port}`;

      const tdRule = document.createElement("td");
      tdRule.textContent = c.rulePayload ? `${c.rule}(${c.rulePayload})` : (c.rule || "-");

      const tdChain = document.createElement("td");
      tdChain.textContent = Array.isArray(c.chains) && c.chains.length ? c.chains.join(" → ") : "-";

      const tdTraffic = document.createElement("td");
      tdTraffic.className = "num-col";
      tdTraffic.textContent = `↑${formatBytes(c.upload || 0)} ↓${formatBytes(c.download || 0)}`;

      const tdAct = document.createElement("td");
      const btn = document.createElement("button");
      btn.className = "btn compact danger-btn";
      btn.textContent = "断开";
      btn.onclick = async () => {
        try {
          await api("/api/connections/close", { method: "POST", body: JSON.stringify({ id: c.id }) });
          await refreshConnections();
        } catch (e) {
          showToast(e.message, 3500);
        }
      };
      tdAct.append(btn);

      tr.append(tdHost, tdRule, tdChain, tdTraffic, tdAct);
      tbody.append(tr);
    }
  }

  async function refreshConnections() {
    const key = connectionScope(currentState);
    if (!key || telemetryMutations !== 0) {
      connectionsData = null;
      renderConnections();
      return;
    }
    const epoch = telemetryEpoch, serial = ++connectionReadSerial, trafficSerial = ++trafficReadSerial;
    const accepts = () => telemetryReadIsCurrent(epoch, serial, connectionReadSerial) &&
      key === connectionScope(currentState);
    try {
      const data = await api("/api/connections");
      if (!accepts()) return;
      connectionsData = data;
      if (trafficSerial === trafficReadSerial) applyTraffic(data.traffic);
      renderConnections();
    } catch {
      if (!accepts()) return;
      connectionsData = null;
      if (trafficSerial === trafficReadSerial) applyTraffic(null);
      renderConnections();
    }
  }

  function dnsReady() {
    return !!connectionScope(currentState) && telemetryMutations === 0;
  }

  function syncDnsControls() {
    $("btn-read-dns").disabled = activeTab !== "dns" || !dnsReady() || dnsBusy;
    if (dnsReady() && $("dns-status").textContent === "核心就绪后可读取缓存。") {
      $("dns-status").textContent = "点击读取当前缓存。";
    }
  }

  function clearDnsRows() {
    $("dns-tbody").textContent = "";
    $("dns-table-wrap").hidden = true;
  }

  function retireDnsCache() {
    ++dnsReadSerial;
    clearDnsRows();
    $("dns-status").textContent = dnsReady() ? "点击读取当前缓存。" : "核心就绪后可读取缓存。";
    syncDnsControls();
  }

  async function refreshDnsCache() {
    if (activeTab !== "dns" || !dnsReady() || dnsBusy) return;
    const key = connectionScope(currentState);
    const epoch = telemetryEpoch, serial = ++dnsReadSerial;
    const accepts = () => activeTab === "dns" && dnsReady() &&
      epoch === telemetryEpoch && serial === dnsReadSerial && key === connectionScope(currentState);
    const search = $("dns-search").value.trim();
    dnsBusy = true;
    syncDnsControls();
    clearDnsRows();
    $("dns-status").textContent = "读取中…";
    try {
      const data = await api("/api/dns-cache?limit=256" + (search ? "&search=" + encodeURIComponent(search) : ""));
      if (!accepts()) return;
      const rows = data.entries;
      if (!Array.isArray(rows) || rows.length > 256 || data.limit !== 256 ||
          typeof data.may_have_more !== "boolean" || rows.some(r =>
            !r || typeof r.name !== "string" || !Array.isArray(r.ips) ||
            r.ips.some(ip => typeof ip !== "string") || !Number.isSafeInteger(r.ttl) || r.ttl < 0)) {
        throw Error("invalid DNS cache receipt");
      }
      const tbody = $("dns-tbody");
      for (const row of rows) {
        const tr = document.createElement("tr");
        const domain = document.createElement("td");
        const ips = document.createElement("td");
        const ttl = document.createElement("td");
        domain.textContent = row.name;
        ips.textContent = row.ips.length ? row.ips.join(" · ") : "暂无地址";
        ttl.textContent = String(row.ttl);
        ttl.className = "num-col";
        tr.append(domain, ips, ttl);
        tbody.append(tr);
      }
      $("dns-table-wrap").hidden = rows.length === 0;
      $("dns-status").textContent = rows.length
        ? `显示 ${rows.length} 项${data.may_have_more ? "（可能还有更多，请缩小搜索范围）" : ""}`
        : search ? "没有匹配的缓存。" : "当前缓存为空。";
    } catch {
      if (!accepts()) return;
      clearDnsRows();
      $("dns-status").textContent = "DNS 缓存暂不可用，请稍后重试。";
    } finally {
      dnsBusy = false;
      syncDnsControls();
    }
  }

  $("btn-read-dns").onclick = refreshDnsCache;
  $("dns-search").onkeydown = ev => { if (ev.key === "Enter") refreshDnsCache(); };

  function renderUserService() {
    const row = $("row-user-service"), detail = $("user-service-detail");
    const toggle = $("btn-toggle-user-service"), refresh = $("btn-refresh-user-service");
    if (!row || !detail || !toggle || !refresh) return;
    row.hidden = currentState?.os !== "linux";
    if (row.hidden) return;
    const r = userService?.registration;
    const label = ({not_installed:"未注册", installed_unloaded:"已安装，待载入", disabled:"已关闭自启",
      runtime_enabled:"仅本次用户会话启用", enabled:"已开启用户管理器自启", conflict:"单元冲突",
      unknown:"状态未知"})[r] || "尚未读取状态";
    const running = userService?.active === true ? "管理进程在运行" : userService?.active === false ? "管理进程未运行" : "运行状态未知";
    const boot = userService?.machine_boot_configured === true ? "已有开机前启动条件（非启动成功证明）"
      : userService?.linger === false ? "仅在用户管理器启动后生效" : "开机前启动条件未知";
    detail.textContent = label + " · " + running + " · " + boot
      + (userService?.desktop_login_conflict === true ? "；请先关闭桌面登录自启" : "")
      + (userService && userService.valid_profile !== true ? "；当前配置尚未确认可用于自启" : "");
    const enabled = r === "enabled";
    const canEnable = ["not_installed","installed_unloaded","disabled","runtime_enabled"].includes(r)
      && userService?.valid_profile === true && userService?.desktop_login_conflict === false;
    toggle.textContent = enabled ? "关闭用户服务自启" : "启用用户服务自启";
    toggle.disabled = userServiceBusy || (!enabled && !canEnable);
    refresh.disabled = userServiceBusy;
  }

  async function refreshUserService() {
    if (currentState?.os !== "linux" || userServiceBusy) return;
    userServiceBusy = true;
    renderUserService();
    try { userService = await api("/api/user-service"); }
    catch (_) { userService = { registration:"unknown", active:null, linger:null }; }
    finally { userServiceBusy = false; renderUserService(); }
  }

  async function toggleUserService() {
    if (currentState?.os !== "linux" || userServiceBusy) return;
    const enabled = userService?.registration !== "enabled";
    const canEnable = ["not_installed","installed_unloaded","disabled","runtime_enabled"].includes(userService?.registration)
      && userService?.valid_profile === true && userService?.desktop_login_conflict === false;
    if (enabled && !canEnable) return;
    const prompt = enabled
      ? "确认注册当前用户的 systemd 服务自启？不会立即启动代理、不会提权；只有已配置用户 lingering 才具备机器开机前启动条件。"
      : "确认关闭用户服务自启？当前正在运行的服务不会被停止。";
    if (!window.confirm(prompt)) return;
    userServiceBusy = true;
    renderUserService();
    try {
      userService = await api("/api/user-service", {method:"POST", body:JSON.stringify({enabled,confirmed:true})});
      if (userService?.enabled !== enabled) showToast("注册状态未确认，请刷新",4000);
      else showToast(enabled ? "已注册用户服务自启（未立即启动）" : "已关闭用户服务自启");
    } catch (_) {
      userService = { registration:"unknown", active:null, linger:null };
      showToast("用户服务操作未确认，请刷新状态",4000);
    } finally { userServiceBusy = false; renderUserService(); }
  }

  if ($("btn-refresh-user-service")) $("btn-refresh-user-service").onclick = refreshUserService;
  if ($("btn-toggle-user-service")) $("btn-toggle-user-service").onclick = toggleUserService;

  // Explicit local native history snapshots; no polling or browser persistence.
  function historyProfile() { return currentState?.active_profile; }
  function historySupported() { return ["linux", "macos"].includes(currentState?.os); }
  function historyReady() { return activeTab === "history" && historySupported() && !!historyProfile()?.id &&
    !!connectionScope(currentState) && telemetryMutations === 0; }
  function historyPrefReady() {
    const c = currentState?.core;
    return activeTab === "history" && historySupported() && typeof historyProfile()?.traffic_history_requested === "boolean" &&
      c?.phase === "stopped" && !c.closing && telemetryMutations === 0;
  }
  function syncHistoryControls() {
    if (!$("btn-read-history")) return;
    $("btn-read-history").disabled = !historyReady() || historyBusy;
    $("btn-clear-history").disabled = !historyReady() || historyBusy || !historyReceipt;
    const pref = historyProfile()?.traffic_history_requested;
    $("btn-history-opt").textContent = pref === true ? "下次启动不记录" : "下次启动记录";
    $("btn-history-opt").disabled = !historyPrefReady() || historyBusy;
    $("history-preference").textContent = !historySupported() ? "此平台暂不支持独立历史统计。"
      : !historyProfile()?.id ? "请先选择订阅。"
      : pref === true ? "已选择记录网站与实际出口，设置在下次启动生效。"
      : pref === false ? "默认不记录网站历史，停止代理后可以选择启用。"
      : "无法读取历史统计设置。";
  }
  function retireHistory() {
    ++historySerial;
    historyReceipt = null;
    if (!$("history-status")) return;
    $("history-tbody").textContent = "";
    $("history-table-wrap").hidden = true;
    $("history-total").textContent = "";
    $("history-status").textContent = "核心就绪后，点击读取对应订阅的历史。";
    syncHistoryControls();
  }
  function validCounter(x) {
    return typeof x === "string" && /^(0|[1-9][0-9]{0,19})$/.test(x) && BigInt(x) <= 18446744073709551615n;
  }
  function historyBytes(x) {
    const n = BigInt(x);
    let units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"], div = 1n, i = 0;
    while (i + 1 < units.length && n >= div * 1024n) { div *= 1024n; i++; }
    if (!i) return n + " B";
    let hundred = n * 100n / div;
    return (hundred / 100n) + "." + String(hundred % 100n).padStart(2,"0") + " " + units[i];
  }
  function validCounts(r) {
    return r && validCounter(r.upload) && validCounter(r.download) && validCounter(r.requests);
  }
  function validHistory(data, id, period, dimension) {
    if (!data || data.id !== id || typeof data.scope !== "string" || !/^[a-f0-9]{64}$/.test(data.scope)) return false;
    if (data.status === "disabled") return !("total" in data) && !("rows" in data);
    return data.status === "available" && data.period === period && data.dimension === dimension &&
      data.calendar === "utc" && /^\d{4}-\d{2}-\d{2}$/.test(data.from) && /^\d{4}-\d{2}-\d{2}$/.test(data.to) &&
      validCounts(data.total) && Number.isSafeInteger(data.more_rows) && data.more_rows >= 0 &&
      Array.isArray(data.rows) && data.rows.length <= 20 && data.rows.every(r => validCounts(r) &&
        ((r.kind === "named" && typeof r.name === "string" && r.name.length <= 4096) ||
        (["unknown","other_ip_addresses"].includes(r.kind) && r.name === null)));
  }
  async function readHistory() {
    if (!historyReady() || historyBusy) return;
    const id = historyProfile().id, key = connectionScope(currentState);
    const period = $("history-period").value, dimension = $("history-dimension").value;
    retireHistory();
    const serial = historySerial;
    const accepts = () => historyReady() && serial === historySerial && key === connectionScope(currentState) &&
      id === historyProfile()?.id;
    historyBusy = true;
    syncHistoryControls();
    $("history-status").textContent = "读取中…";
    try {
      const result = await api("/api/traffic/history/read",{method:"POST",body:JSON.stringify({id,period,dimension})});
      if (!accepts()) return;
      if (!validHistory(result,id,period,dimension)) throw Error("invalid receipt");
      historyReceipt = {id,scope:result.scope,key};
      if (result.status === "disabled") {
        $("history-status").textContent = "本次运行未启用历史统计。若保留过历史，可手动清除。";
        return;
      }
      const {total,rows,from,to,more_rows} = result;
      const has = BigInt(total.upload) + BigInt(total.download) > 0n;
      $("history-status").textContent = has ? `${from} 至 ${to}（UTC）${more_rows ? " · 另有 "+more_rows+" 项" : ""}` :
        `${from} 至 ${to}（UTC）暂无流量。`;
      if (!has) return;
      $("history-total").textContent = `↑ ${historyBytes(total.upload)} · ↓ ${historyBytes(total.download)}`;
      for (const r of rows) {
        const tr=document.createElement("tr");
        for (const label of [r.kind==="named" ? r.name : r.kind==="unknown" ? "未知归属" : "其他 IP 地址",
                             historyBytes(r.upload), historyBytes(r.download)]) {
          const td=document.createElement("td");td.textContent=label;tr.append(td);
        }
        $("history-tbody").append(tr);
      }
      $("history-table-wrap").hidden = !rows.length;
    } catch {
      if (!accepts()) return;
      retireHistory();$("history-status").textContent = "当前订阅历史统计暂不可用，请稍后重试。";
    } finally { historyBusy = false;syncHistoryControls(); }
  }
  async function clearHistory() {
    const receipt=historyReceipt;
    if (!receipt || historyBusy || !historyReady()) return;
    const {id,scope,key}=receipt;
    if (!window.confirm("确认清除此订阅保留的全部历史排行？不限当前日期范围，不会改变订阅流量余额。正在使用时可能产生新记录。")) return;
    if (!historyReady() || historyReceipt!==receipt || key!==connectionScope(currentState)) return;
    retireHistory();
    const serial=historySerial;
    const accepts=()=>historyReady() && serial===historySerial && key===connectionScope(currentState);
    historyBusy=true;syncHistoryControls();$("history-status").textContent="清除中…";
    try {
      const result=await api("/api/traffic/history/clear",{method:"POST",body:JSON.stringify({id,scope,confirmed:true})});
      if (!accepts()) return;
      if (result.status!=="cleared" || result.id!==id || result.scope!==scope) throw Error("invalid receipt");
      $("history-status").textContent="已清除。后续流量可能产生新记录。";
    } catch {
      if (accepts()) $("history-status").textContent="未能验证清除结果，请重新读取后确认。";
    } finally {historyBusy=false;syncHistoryControls();}
  }
  async function toggleHistoryPreference() {
    if (!historyPrefReady() || historyBusy) return;
    const {id,traffic_history_requested:old}=historyProfile();
    if (!old && !window.confirm("启用后，本地将保存此订阅的网站域名/IP 和实际出口流量历史，按 UTC 日统计；内核保留约 62 天，未采集应用名称。是否启用？")) return;
    if (!historyPrefReady() || historyProfile()?.id!==id) return;
    retireHistory();historyBusy=true;syncHistoryControls();
    try {
      const result=await api("/api/profiles/history-preference",{method:"POST",body:JSON.stringify({id,enabled:!old})});
      if (result.applies_next_start!==true || result.profile?.id!==id ||
          result.profile.traffic_history_requested!==!old) throw Error("invalid receipt");
      await refreshState();
      if (activeTab==="history" && historyProfile()?.id===id)
        $("history-status").textContent="已保存，下次启动生效；未清除旧历史。";
    } catch {
      if (activeTab==="history" && historyProfile()?.id===id)
        $("history-status").textContent="未能验证保存结果，请刷新确认。";
    } finally {historyBusy=false;syncHistoryControls();}
  }
  if ($("btn-read-history")) {
    $("btn-read-history").onclick=readHistory;
    $("btn-clear-history").onclick=clearHistory;
    $("btn-history-opt").onclick=toggleHistoryPreference;
    $("history-period").onchange=retireHistory;
    $("history-dimension").onchange=retireHistory;
  }

  function switchTab(tab) {
    if (activeTab === "dns" && tab !== "dns") retireDnsCache();
    if (activeTab === "history" && tab !== "history") retireHistory();
    activeTab = tab;
    document.querySelectorAll(".desktop-nav-btn").forEach((b) => {
      if (b.dataset.tab === tab) b.setAttribute("aria-current", "page");
      else b.removeAttribute("aria-current");
    });
    ["overview", "proxies", "rules", "connections", "dns", "history", "profiles", "settings"].forEach((name) => {
      const panel = $(`tab-${name}`);
      if (panel) panel.hidden = name !== tab;
    });
    if (tab === "proxies") refreshProxies();
    if (tab === "rules") {
      refreshRules();
      refreshLocalRoutes();
    }
    if (tab === "connections") refreshConnections();
    if (tab === "profiles") refreshProfiles();
    if (tab === "settings") refreshUserService();
    syncDnsControls();
    syncHistoryControls();
  }

  document.querySelectorAll(".desktop-nav-btn").forEach((btn) => {
    btn.onclick = () => switchTab(btn.dataset.tab);
  });

  $("btn-refresh-rules").onclick = refreshRules;
  $("rule-search").oninput = renderRules;

  const localRouteKind = $("local-route-kind");
  const localRoutePattern = $("local-route-pattern");
  const localRouteTarget = $("local-route-target");
  const localRoutesStatus = $("local-routes-status");
  const localRoutesList = $("local-routes-list");
  const btnLocalRouteAdd = $("btn-local-route-add");
  const btnLocalRoutesClear = $("btn-local-routes-clear");
  let localRoutesBusy = false;

  function updateLocalRoutePlaceholder() {
    if (!localRouteKind || !localRoutePattern) return;
    localRoutePattern.placeholder = localRouteKind.value === "app"
      ? "例如 chrome.exe 或 firefox"
      : localRouteKind.value === "app_path"
        ? "例如 /usr/bin/curl 或 C:\\App\\app.exe"
        : localRouteKind.value === "domain_suffix"
          ? "例如 example.com（匹配子域名）"
          : "例如 api.example.com";
  }

  function renderLocalRoutes(payload) {
    if (!localRoutesList || !localRoutesStatus || !localRouteTarget) return;
    const routes = Array.isArray(payload?.routes) ? payload.routes : [];
    const targets = Array.isArray(payload?.targets) ? payload.targets : ["DIRECT", "REJECT"];
    const previousTarget = localRouteTarget.value;
    localRouteTarget.textContent = "";
    for (const name of targets) {
      const opt = document.createElement("option");
      opt.value = name;
      opt.textContent = name;
      localRouteTarget.append(opt);
    }
    if (targets.includes(previousTarget)) localRouteTarget.value = previousTarget;

    btnLocalRoutesClear.disabled = localRoutesBusy || routes.length === 0;
    btnLocalRouteAdd.disabled = localRoutesBusy || !payload?.profile_id;
    localRoutesList.textContent = "";

    if (!payload?.profile_id) {
      localRoutesStatus.textContent = "请先导入并选中一个订阅配置。";
      return;
    }
    localRoutesStatus.textContent = routes.length
      ? `已保存 ${routes.length} 条本地分流规则（网站规则优先于软件规则；订阅原规则最优先）。`
      : "尚未添加本地软件或网站分流规则。";

    const kindLabel = (k) => k === "app" ? "软件" : k === "app_path" ? "软件路径" : k === "domain_suffix" ? "域名后缀" : "精准域名";
    for (const rule of routes) {
      const row = document.createElement("div");
      row.className = "local-route-row";
      const meta = document.createElement("div");
      meta.style.minWidth = "0";
      const title = document.createElement("strong");
      title.textContent = `${kindLabel(rule.kind)} · ${rule.pattern}`;
      const sub = document.createElement("p");
      sub.className = "small";
      sub.textContent = `目标：${rule.target}`;
      meta.append(title, sub);
      const del = document.createElement("button");
      del.className = "btn compact danger-btn";
      del.textContent = "删除";
      del.disabled = localRoutesBusy;
      del.onclick = () => mutateLocalRoute("/api/local-routes/remove", { kind: rule.kind, pattern: rule.pattern });
      row.append(meta, del);
      localRoutesList.append(row);
    }
  }

  async function refreshLocalRoutes() {
    if (!localRoutesStatus) return;
    try {
      const data = await api("/api/local-routes");
      renderLocalRoutes(data);
    } catch (_) {
      localRoutesStatus.textContent = "读取本地分流规则失败，请稍后重试。";
    }
  }

  async function mutateLocalRoute(url, body) {
    if (localRoutesBusy) return;
    localRoutesBusy = true;
    btnLocalRouteAdd.disabled = true;
    btnLocalRoutesClear.disabled = true;
    try {
      const res = await api(url, { method: "POST", body: JSON.stringify(body) });
      if (res?.state) renderState(res.state);
      localRoutePattern.value = "";
      localRoutesBusy = false;
      await refreshLocalRoutes();
      if (ruleScope(currentState)) await refreshRules();
      if (res?.reload_error) {
        showToast(`规则已保存，但核心重载失败：${res.reload_error}`, 5000);
      } else {
        showToast(res?.reloaded ? "分流规则已保存并重载生效" : "分流规则已保存，下次连接生效");
      }
    } catch (err) {
      localRoutesBusy = false;
      showToast(err?.message || "保存分流规则失败", 4000);
      await refreshLocalRoutes();
    }
  }

  if (localRouteKind) localRouteKind.onchange = updateLocalRoutePlaceholder;
  if (btnLocalRouteAdd) {
    btnLocalRouteAdd.onclick = () => mutateLocalRoute("/api/local-routes/add", {
      kind: localRouteKind.value,
      pattern: localRoutePattern.value.trim(),
      target: localRouteTarget.value,
    });
  }
  if (btnLocalRoutesClear) {
    btnLocalRoutesClear.onclick = () => mutateLocalRoute("/api/local-routes/clear", {});
  }
  updateLocalRoutePlaceholder();

  $("btn-preview-inspect").onclick=inspectWebsitePreview;
  $("btn-preview-status").onclick=queryWebsitePreviewStatus;
  $("preview-kind").onchange=()=>{$("preview-target").value="";updatePreviewTargets();};
  $("preview-health").onchange=renderWebsitePreview;
  $("btn-preview-add").onclick=()=>{
    if(!previewEditable())return;
    const host=$("preview-host").value.trim().toLowerCase(),choice=$("preview-target").value;
    if(!host||!choice){previewMessage("请填写完整网站域名并选择目标。");return;}
    const country=$("preview-kind").value==="country";
    const found=country?previewSnapshot.countries.find(c=>c.id===choice):previewSnapshot.targets.includes(choice);
    if(!found){previewMessage("请选择当前可用目标。");return;}
    const row=country?{host,region:choice,members:found.members}:{host,target:choice};
    const rows=previewRows.filter(r=>r.host!==host);
    if(rows.length>=32){previewMessage("最多保存 32 个网站。");return;}
    previewRows=[...rows,row];previewDirty=true;previewDiscardArmed=false;previewReselected.add(host);
    $("preview-host").value="";$("preview-target").value="";
    previewMessage("草稿有未保存的修改。");renderWebsitePreview();
  };
  $("btn-preview-save").onclick=()=>saveWebsitePreview();
  $("btn-preview-reset").onclick=()=>{
    if(!previewEditable())return;
    previewRows=previewSnapshot.rows.map(row=>({...row}));previewDirty=false;previewDiscardArmed=false;previewReselected.clear();
    previewMessage("已放弃未保存的修改。");renderWebsitePreview();
  };
  $("btn-preview-discard").onclick=()=>{
    if(!previewEditable()||!previewSnapshot.revision)return;
    if(!previewDiscardArmed){previewDiscardArmed=true;previewMessage("再次点击确认删除全部草稿。");renderWebsitePreview();return;}
    return saveWebsitePreview(true);
  };
  $("btn-preview-prepare").onclick=prepareWebsitePreview;
  $("btn-preview-apply").onclick=applyWebsitePreview;
  $("btn-preview-cancel").onclick=()=>{
    previewConfirmation=null;previewSnapshot=null;previewMessage("已取消试用；草稿未修改，请重新读取。");
    renderWebsitePreview();
  };

  $("btn-core-toggle").onclick = async () => {
    const action = coreToggleAction(currentState);
    if (!action) return;
    try {
      const st = await api(action === "stop" ? "/api/core/stop" : "/api/core/start", { method: "POST", body: "{}" });
      renderState(st);
      if (action === "start") showToast("代理核心已启动");
      else {
        connectionsData = null;
        renderConnections();
        showToast("代理核心已停止");
      }
    } catch (e) {
      showToast(e.message, 4500);
      await refreshState();
    }
  };

  document.querySelectorAll(".pill-btn[data-mode]").forEach((btn) => {
    btn.onclick = async () => {
      try {
        const st = await api("/api/mode", { method: "POST", body: JSON.stringify({ mode: btn.dataset.mode }) });
        renderState(st);
      } catch (e) {
        showToast(e.message, 4000);
      }
    };
  });

  $("btn-sysproxy-toggle").onclick = async () => {
    const enabled = Boolean(currentState && currentState.sysproxy && currentState.sysproxy.enabled);
    try {
      const st = await api("/api/sysproxy", { method: "POST", body: JSON.stringify({ enabled: !enabled }) });
      renderState(st);
      showToast(!enabled ? "已开启系统代理" : "已关闭并恢复系统代理");
    } catch (e) {
      showToast(e.message, 4000);
    }
  };

  $("btn-check-exit-ip").onclick = async () => {
    if (!exitProbeKey || exitProbeBusy) return;
    const generation = exitProbeGeneration;
    const btn = $("btn-check-exit-ip");
    const out = $("exit-ip-result");
    exitProbeBusy = true;
    btn.disabled = true;
    btn.textContent = "检测中…";
    out.textContent = "正在检测代理出口…";
    try {
      const res = await api("/api/exit-ip", { method: "POST", body: "{}" });
      if (generation !== exitProbeGeneration) return;
      if (res.via_proxy !== true || !res.ip) throw new Error("未能验证代理出口");
      const parts = [res.ip];
      if (res.country_code || res.country) parts.push(res.country || res.country_code);
      if (res.isp) parts.push(res.isp);
      parts.push("经本地代理");
      out.textContent = parts.join(" · ");
    } catch {
      if (generation === exitProbeGeneration) out.textContent = "检测失败，请稍后重试";
    } finally {
      exitProbeBusy = false;
      btn.disabled = !exitProbeKey;
      btn.textContent = "检测出口 IP";
    }
  };

  document.querySelectorAll("[data-copy-target]").forEach((btn) => {
    btn.onclick = async () => {
      const text = $(btn.dataset.copyTarget).textContent;
      try {
        await navigator.clipboard.writeText(text);
        showToast(`已复制 ${text}`);
      } catch {
        showToast(text);
      }
    };
  });

  $("btn-refresh-proxies").onclick = refreshProxies;
  $("group-select").onchange = (ev) => { currentGroup = ev.target.value; renderProxies(); };
  $("proxy-search").oninput = renderProxies;
  $("proxy-region").onchange = (ev) => { selectedProxyRegion=ev.target.value; renderProxies(); };
  $("proxy-sort-delay").onchange = renderProxies;

  $("btn-test-all-proxies").onclick = async () => {
    const catalogue = proxiesData;
    if (!proxyCatalogueCurrent(catalogue) || proxyBatch) return;
    const group = catalogue.proxies[currentGroup];
    if (!group || !Array.isArray(group.all) || !group.all.length) {
      return showToast("当前没有可测速节点");
    }
    const ticket = beginProxyDelay(catalogue, group.all);
    if (!ticket) return;
    proxyBatch = ticket;
    $("btn-test-all-proxies").disabled = true;
    $("btn-test-all-proxies").textContent = "测速中…";
    try {
      const res = await api("/api/proxies/delay-group", {
        method: "POST",
        body: JSON.stringify({ names: group.all, timeout_ms: 5000 }),
      });
      if (proxyBatch !== ticket || !proxyCatalogueCurrent(catalogue) || ticket.epoch !== telemetryEpoch) return;
      const results = res.results || {};
      let accepted = 0;
      for (const [name, ms] of Object.entries(results)) {
        if (!acceptsProxyDelay(ticket, name)) continue;
        nodeDelays.set(name, Number.isFinite(ms) && ms > 0 ? ms : "timeout");
        accepted++;
      }
      if (accepted) showToast(`已完成 ${accepted} 个节点测速`);
    } catch (e) {
      if (proxyBatch === ticket && proxyCatalogueCurrent(catalogue) && ticket.epoch === telemetryEpoch)
        showToast(e.message, 4000);
    } finally {
      if (proxyBatch === ticket) {
        proxyBatch = null;
        renderProxies();
      }
    }
  };

  $("btn-refresh-connections").onclick = refreshConnections;
  $("conn-search").oninput = renderConnections;
  $("btn-close-all-connections").onclick = async () => {
    try {
      await api("/api/connections/close-all", { method: "POST", body: "{}" });
      await refreshConnections();
      showToast("已断开全部连接");
    } catch (e) {
      showToast(e.message, 3500);
    }
  };

  const importProxyChoice = $("import-url-use-proxy");
  if (importProxyChoice) importProxyChoice.onchange = () => { importUseProxyTouched = true; };
  $("btn-import-url").onclick = async () => {
    if (importUrlPending) return;
    const name = $("import-url-name").value.trim();
    const url = $("import-url-input").value.trim();
    if (!url) return showToast("请输入订阅链接");
    const payload = { name, url };
    if (importProxyChoice) payload.use_proxy = importProxyChoice.checked === true;
    const inputs = [$("import-url-name"), $("import-url-input"), importProxyChoice, $("btn-import-url")].filter(Boolean);
    importUrlPending = true;
    for (const input of inputs) input.disabled = true;
    let imported = false;
    try {
      await api("/api/profiles/import", { method: "POST", body: JSON.stringify(payload) });
      imported = true;
      $("import-url-name").value = "";
      $("import-url-input").value = "";
      await refreshState();
      await refreshProfiles();
      showToast("订阅导入成功");
    } catch (e) {
      showToast(e.message, 4500);
    } finally {
      importUrlPending = false;
      for (const input of inputs) input.disabled = false;
      // Keep the selected transport on failure for a deliberate retry.
      // A fresh form after success follows the current saved default.
      if (imported) {
        importUseProxyTouched = false;
        if (importProxyChoice && currentState?.settings) {
          importProxyChoice.checked = Boolean(currentState.settings.use_proxy_for_sub);
        }
      }
    }
  };

  $("btn-import-yaml").onclick = async () => {
    const name = $("import-yaml-name").value.trim();
    const yaml = $("import-yaml-input").value;
    if (!yaml.trim()) return showToast("请粘贴 YAML 内容");
    try {
      await api("/api/profiles/import", { method: "POST", body: JSON.stringify({ name, yaml }) });
      $("import-yaml-name").value = "";
      $("import-yaml-input").value = "";
      await refreshState();
      await refreshProfiles();
      showToast("YAML 配置已保存");
    } catch (e) {
      showToast(e.message, 4500);
    }
  };

  function handleYamlFile(file) {
    if (!file) return;
    if (file.size > 8 * 1024 * 1024) {
      return showToast("文件超过 8 MiB 上限", 4000);
    }
    const reader = new FileReader();
    reader.onload = async () => {
      const content = String(reader.result || "");
      const guessed = file.name.replace(/\.(ya?ml)$/i, "");
      $("import-yaml-name").value = $("import-yaml-name").value.trim() || guessed;
      $("import-yaml-input").value = content;
      showToast(`已载入 ${file.name}，点击「保存配置」完成导入`);
    };
    reader.onerror = () => showToast("读取文件失败", 3500);
    reader.readAsText(file);
  }

  $("import-file-input").onchange = (ev) => {
    const file = ev.target.files && ev.target.files[0];
    handleYamlFile(file);
    ev.target.value = "";
  };

  const dropzone = $("yaml-dropzone");
  dropzone.addEventListener("dragover", (ev) => {
    ev.preventDefault();
    dropzone.classList.add("drag-over");
  });
  dropzone.addEventListener("dragleave", () => {
    dropzone.classList.remove("drag-over");
  });
  dropzone.addEventListener("drop", (ev) => {
    ev.preventDefault();
    dropzone.classList.remove("drag-over");
    const file = ev.dataTransfer && ev.dataTransfer.files && ev.dataTransfer.files[0];
    handleYamlFile(file);
  });

  $("set-autostart").onchange = async (ev) => {
    const target = ev.target;
    const before = currentState?.autostart;
    if (currentState?.service_mode || before?.supported !== true || typeof before.enabled !== "boolean") {
      target.checked = false;
      target.indeterminate = true;
      target.disabled = true;
      return;
    }
    const enabled = target.checked;
    try {
      const st = await api("/api/autostart", { method: "POST", body: JSON.stringify({ enabled }) });
      renderState(st);
      if (st.autostart?.supported !== true || st.autostart.enabled !== enabled) {
        showToast("登录自启状态未确认", 4000);
        return;
      }
      showToast(enabled ? "已开启登录自启" : "已关闭登录自启");
    } catch (e) {
      target.checked = !enabled;
      showToast(e.message, 4000);
    }
  };

  [
    "set-mixed-port", "set-service-port", "set-allow-lan", "set-close-quits",
    "set-auto-start-core", "set-auto-sysproxy", "set-tun-enabled",
    "set-use-proxy-for-sub", "set-sysproxy-bypass",
  ].forEach((id) => {
    const el = $(id);
    if (!el) return;
    el.oninput = () => { settingsDirty = true; };
    el.onchange = () => { settingsDirty = true; };
  });

  $("btn-save-settings").onclick = async () => {
    const payload = {
      mixed_port: Number($("set-mixed-port").value),
      service_port: Number($("set-service-port").value),
      allow_lan: $("set-allow-lan").checked,
      close_quits: $("set-close-quits").checked,
      auto_start_core: $("set-auto-start-core").checked,
      auto_sysproxy: $("set-auto-sysproxy").checked,
    };
    if ($("set-tun-enabled")) payload.tun_enabled = $("set-tun-enabled").checked;
    if ($("set-use-proxy-for-sub")) payload.use_proxy_for_sub = $("set-use-proxy-for-sub").checked;
    if ($("set-sysproxy-bypass")) payload.sysproxy_bypass = $("set-sysproxy-bypass").value.trim();
    try {
      const st = await api("/api/settings", { method: "POST", body: JSON.stringify(payload) });
      settingsDirty = false;
      renderState(st);
      showToast("设置已保存");
    } catch (e) {
      showToast(e.message, 4000);
    }
  };

  $("hero-orb").onclick = () => {
    if (coreToggleAllowed(currentState) && typeof $("btn-core-toggle").onclick === "function") {
      return $("btn-core-toggle").onclick();
    }
  };

  if ($("btn-tun-toggle")) {
    $("btn-tun-toggle").onclick = async () => {
      const enabled = Boolean(currentState?.settings?.tun_enabled);
      const btn = $("btn-tun-toggle");
      btn.disabled = true;
      try {
        const st = await api("/api/settings", { method: "POST", body: JSON.stringify({ tun_enabled: !enabled }) });
        renderState(st);
        showToast(!enabled ? "已开启 TUN 虚拟网卡模式" : "已关闭 TUN 虚拟网卡模式");
      } catch (e) {
        showToast(e.message, 5000);
        await refreshState();
      } finally {
        btn.disabled = false;
      }
    };
  }

  document.querySelectorAll("[data-preset-domain]").forEach((btn) => {
    btn.onclick = () => {
      if (localRouteKind) {
        localRouteKind.value = "domain_suffix";
        updateLocalRoutePlaceholder();
      }
      if (localRoutePattern) {
        localRoutePattern.value = btn.dataset.presetDomain || "";
        localRoutePattern.focus?.();
      }
    };
  });

  function openV2BoardModal() {
    const modal = $("v2board-modal");
    if (!modal) return;
    if ($("v2board-modal-status")) {
      const v2 = currentState?.v2board;
      $("v2board-modal-status").textContent = v2?.logged_in
        ? `当前已登录：${v2.email || ""}${v2.plan_name ? ` · ${v2.plan_name}` : ""}。密码仅用于本次 HTTPS 登录，不会落盘。`
        : "登录后将自动同步套餐、流量余额与订阅配置；密码仅用于本次 HTTPS 登录，不会落盘。";
    }
    if ($("v2board-use-proxy")) {
      $("v2board-use-proxy").checked = Boolean(currentState?.settings?.use_proxy_for_sub);
    }
    modal.hidden = false;
  }

  function closeV2BoardModal() {
    const modal = $("v2board-modal");
    if (modal) modal.hidden = true;
    if ($("v2board-password")) $("v2board-password").value = "";
  }

  async function syncV2Board() {
    if (v2boardBusy) return;
    v2boardBusy = true;
    const btns = [$("btn-v2board-sync"), $("btn-v2board-modal-sync")].filter(Boolean);
    btns.forEach((b) => { b.disabled = true; });
    try {
      const res = await api("/api/v2board/sync", { method: "POST", body: "{}" });
      if (res?.state) renderState(res.state);
      await refreshProfiles();
      if (res?.sync_error) showToast(`账户已同步，但订阅更新失败：${res.sync_error}`, 5000);
      else showToast(res?.reloaded ? "账户与订阅已同步并重载" : "账户与订阅已同步");
    } catch (e) {
      if ($("v2board-modal-status")) $("v2board-modal-status").textContent = e.message;
      showToast(e.message, 4500);
    } finally {
      v2boardBusy = false;
      btns.forEach((b) => { b.disabled = false; });
    }
  }

  if ($("v2board-account-btn")) $("v2board-account-btn").onclick = openV2BoardModal;
  if ($("btn-v2board-open")) $("btn-v2board-open").onclick = openV2BoardModal;
  if ($("btn-v2board-close")) $("btn-v2board-close").onclick = closeV2BoardModal;
  if ($("btn-v2board-sync")) $("btn-v2board-sync").onclick = syncV2Board;
  if ($("btn-v2board-modal-sync")) $("btn-v2board-modal-sync").onclick = syncV2Board;

  if ($("btn-v2board-login")) {
    $("btn-v2board-login").onclick = async () => {
      if (v2boardBusy) return;
      const customOrigin = ($("v2board-origin-custom")?.value || "").trim();
      const selectedOrigin = ($("v2board-origin-select")?.value || "").trim();
      const origin = customOrigin || selectedOrigin || null;
      const email = ($("v2board-email")?.value || "").trim();
      const password = $("v2board-password")?.value || "";
      const use_proxy = Boolean($("v2board-use-proxy")?.checked);
      if (!email || !password) {
        if ($("v2board-modal-status")) $("v2board-modal-status").textContent = "请输入邮箱与密码。";
        return;
      }
      v2boardBusy = true;
      $("btn-v2board-login").disabled = true;
      if ($("v2board-modal-status")) $("v2board-modal-status").textContent = "正在登录并同步订阅…";
      try {
        const res = await api("/api/v2board/login", {
          method: "POST",
          body: JSON.stringify({ origin, email, password, use_proxy }),
        });
        if ($("v2board-password")) $("v2board-password").value = "";
        if (res?.state) renderState(res.state);
        await refreshProfiles();
        closeV2BoardModal();
        if (res?.sync_error) showToast(`已登录，但订阅同步失败：${res.sync_error}`, 5000);
        else showToast(res?.reloaded ? "登录成功，订阅已同步并重载" : "登录成功，订阅已同步");
      } catch (e) {
        if ($("v2board-password")) $("v2board-password").value = "";
        if ($("v2board-modal-status")) $("v2board-modal-status").textContent = e.message;
        showToast(e.message, 4500);
      } finally {
        v2boardBusy = false;
        $("btn-v2board-login").disabled = false;
      }
    };
  }

  if ($("btn-v2board-logout")) {
    $("btn-v2board-logout").onclick = async () => {
      if (v2boardBusy) return;
      v2boardBusy = true;
      try {
        const st = await api("/api/v2board/logout", { method: "POST", body: "{}" });
        renderState(st);
        closeV2BoardModal();
        showToast("已退出蓝星账户（本地订阅已保留）");
      } catch (e) {
        showToast(e.message, 4000);
      } finally {
        v2boardBusy = false;
      }
    };
  }

  async function submitAuthToken() {
    const input = $("auth-token-input");
    const errEl = $("auth-gate-error");
    const btn = $("btn-auth-submit");
    const candidate = (input?.value || "").trim();
    if (!candidate) {
      if (errEl) {
        errEl.textContent = "请输入访问令牌。";
        errEl.hidden = false;
      }
      return;
    }
    if (btn) btn.disabled = true;
    try {
      const res = await fetch("/api/auth/session", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ token: candidate }),
      });
      if (!res.ok) {
        const data = await res.json().catch(() => ({}));
        throw new Error(data.error || "令牌无效或已过期");
      }
      if (input) input.value = "";
      if (errEl) errEl.hidden = true;
      if ($("auth-gate")) $("auth-gate").hidden = true;
      await refreshState();
      await refreshProfiles();
    } catch (e) {
      if (errEl) {
        errEl.textContent = e.message || "解锁失败";
        errEl.hidden = false;
      }
    } finally {
      if (btn) btn.disabled = false;
    }
  }

  if ($("btn-auth-submit")) $("btn-auth-submit").onclick = submitAuthToken;
  if ($("auth-token-input")) {
    $("auth-token-input").onkeydown = (ev) => {
      if (ev.key === "Enter") submitAuthToken();
    };
  }

  $("btn-theme-toggle").onclick = async () => {
    const cur = (currentState && currentState.settings && currentState.settings.theme) || "system";
    const next = cur === "dark" ? "light" : (cur === "light" ? "system" : "dark");
    try {
      const st = await api("/api/settings", { method: "POST", body: JSON.stringify({ theme: next }) });
      renderState(st);
      showToast(`外观：${next === "dark" ? "深色" : (next === "light" ? "浅色" : "跟随系统")}`);
    } catch (e) {
      showToast(e.message, 3000);
    }
  };

  $("btn-open-browser").onclick = async () => {
    try {
      await api("/api/app/open-browser", { method: "POST", body: "{}" });
    } catch (e) {
      showToast(e.message, 3500);
    }
  };

  $("btn-quit-app").onclick = async () => {
    try {
      await api("/api/app/quit", { method: "POST", body: "{}" });
    } catch (e) {
      // A 409 means ownership could not yet be stopped; keep the UI available
      // and show the failure rather than pretending the app exited.
      showToast(e.message, 4500);
      await refreshState();
    }
  };

  if ($("btn-goto-proxies")) {
    $("btn-goto-proxies").onclick = () => switchTab("proxies");
  }
  if ($("log-search")) {
    $("log-search").oninput = renderCoreLogs;
  }
  if ($("btn-copy-diag")) {
    $("btn-copy-diag").onclick = async () => {
      const st = currentState || {};
      const core = st.core || {};
      const settings = st.settings || {};
      const sp = st.sysproxy || {};
      const recentLogs = Array.isArray(core.logs) ? core.logs.slice(-30) : [];
      const lines = [
        `app_version: ${st.app_version || "-"}`,
        `platform: ${st.os || "-"} / ${st.arch || "-"}`,
        `service_mode: ${Boolean(st.service_mode)}`,
        `core_phase: ${core.phase || "-"}`,
        `core_version: ${core.core_version || "-"}`,
        `mode: ${settings.mode || "-"}`,
        `mixed_port: ${settings.mixed_port ?? "-"}`,
        `tun_enabled: ${Boolean(settings.tun_enabled)}`,
        `sysproxy_enabled: ${Boolean(sp.enabled)}`,
        `geo_mmdb_ready: ${Boolean(core.geo_mmdb_ready)}`,
        `geo_geosite_ready: ${Boolean(core.geo_geosite_ready)}`,
        "--- recent redacted logs ---",
        ...(recentLogs.length ? recentLogs : ["(empty)"]),
      ];
      const text = lines.join("\n");
      try {
        await navigator.clipboard.writeText(text);
        showToast("已复制脱敏诊断信息");
      } catch {
        showToast("无法访问剪贴板，请手动复制日志", 3500);
      }
    };
  }
  if ($("v2board-modal")) {
    $("v2board-modal").onclick = (ev) => {
      if (ev.target === $("v2board-modal")) closeV2BoardModal();
    };
  }
  if ($("v2board-password")) {
    $("v2board-password").onkeydown = (ev) => {
      if (ev.key === "Enter" && typeof $("btn-v2board-login")?.onclick === "function") {
        ev.preventDefault?.();
        $("btn-v2board-login").onclick();
      }
    };
  }
  if ($("import-url-input")) {
    $("import-url-input").onkeydown = (ev) => {
      if (ev.key === "Enter" && typeof $("btn-import-url")?.onclick === "function") {
        ev.preventDefault?.();
        $("btn-import-url").onclick();
      }
    };
  }
  if ($("local-route-pattern")) {
    $("local-route-pattern").onkeydown = (ev) => {
      if (ev.key === "Enter" && typeof $("btn-local-route-add")?.onclick === "function") {
        ev.preventDefault?.();
        $("btn-local-route-add").onclick();
      }
    };
  }
  document.addEventListener?.("keydown", (ev) => {
    if (ev.key === "Escape" && $("v2board-modal") && !$("v2board-modal").hidden) {
      closeV2BoardModal();
    }
  });

  // Periodic telemetry is best-effort and single-flight. A slow controller
  // must not create an unbounded chain of queued reads, and a hidden page
  // need not read sensitive connection snapshots. Explicit actions keep
  // their existing independent refresh/invalidation path.
  let telemetryPollPending = false;
  async function pollTelemetry() {
    if (telemetryPollPending || telemetryMutations !== 0 || document.visibilityState === "hidden") return;
    telemetryPollPending = true;
    try {
      const requests = [refreshState()];
      if (activeTab === "connections" && connectionScope(currentState)) {
        requests.push(refreshConnections());
      }
      await Promise.allSettled(requests);
    } finally {
      telemetryPollPending = false;
    }
  }
  pollTelemetry();
  refreshProfiles();
  setInterval(pollTelemetry, 3000);
  document.addEventListener?.("visibilitychange", () => {
    if (document.visibilityState === "visible") pollTelemetry();
  });
})();
