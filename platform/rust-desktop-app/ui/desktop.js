(() => {
  const token = window.__LXSEEK_TOKEN__ || "";
  let currentState = null;
  let proxiesData = null;
  let connectionsData = null;
  let currentGroup = "";
  let activeTab = "overview";
  let settingsDirty = false;
  let toastTimer = null;
  const nodeDelays = new Map();
  let exitProbeKey = "";
  let exitProbeGeneration = 0;
  let exitProbeBusy = false;
  let exitRouteMutations = 0;
  let telemetryEpoch = 0;
  let stateReadSerial = 0;
  let connectionReadSerial = 0;
  let trafficReadSerial = 0;
  let telemetryMutations = 0;
  const EXIT_ROUTE_MUTATIONS = new Set([
    "/api/core/start", "/api/core/stop", "/api/mode", "/api/proxies/select",
    "/api/profiles/import", "/api/profiles/select", "/api/profiles/delete",
    "/api/profiles/refresh", "/api/settings", "/api/app/quit",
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

  function retireTelemetry() {
    ++telemetryEpoch;
    ++stateReadSerial;
    ++connectionReadSerial;
    ++trafficReadSerial;
    connectionsData = null;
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
      retireTelemetry();
    }
    try {
      const headers = Object.assign({ "Content-Type": "application/json" }, opts.headers || {});
      if (token) headers["X-Lxseek-Token"] = token;
      const res = await fetch(path, Object.assign({}, opts, { headers }));
      const data = await res.json().catch(() => ({}));
      if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
      return data;
    } finally {
      if (mutatesRoute) {
        exitRouteMutations--;
        telemetryMutations--;
      }
    }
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
  }

  function renderState(st, updateTraffic = true) {
    const scopeChanged = connectionScope(currentState) !== connectionScope(st);
    currentState = st;
    if (scopeChanged) retireTelemetry();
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
    $("row-auto-sysproxy").hidden = !sp.supported;

    const auto = st.autostart || {};
    $("row-autostart").hidden = !auto.supported;
    $("set-autostart").checked = Boolean(auto.enabled);
    if (auto.detail) $("autostart-detail").textContent = auto.detail;

    if (!settingsDirty) {
      $("set-mixed-port").value = String(settings.mixed_port ?? 7890);
      $("set-service-port").value = String(settings.service_port ?? 19527);
      $("set-allow-lan").checked = Boolean(settings.allow_lan);
      $("set-close-quits").checked = Boolean(settings.close_quits);
      $("set-auto-start-core").checked = Boolean(settings.auto_start_core);
      $("set-auto-sysproxy").checked = Boolean(settings.auto_sysproxy);
    }
    $("row-close-quits").hidden = !st.has_tray;

    $("info-core-path").textContent = st.core.core_path || "未找到（请将 lxseek 与桌面程序同目录放置）";
    $("info-data-dir").textContent = st.data_dir || "-";
    $("info-service-url").textContent = st.service_url || "-";
    const logs = (st.core && st.core.logs) || [];
    $("core-logs").textContent = logs.length ? logs.join("\n") : "暂无日志";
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
        renderState(st, trafficSerial === trafficReadSerial);
      }
    } catch (e) {
      if (telemetryReadIsCurrent(epoch, serial, stateReadSerial)) {
        invalidateExitProbe();
        currentState = null;
        $("sidebar-dot").classList.toggle("running", false);
        $("hero-orb").classList.toggle("running", false);
        $("sidebar-status-text").textContent = "连接状态暂不可用";
        $("hero-title").textContent = "连接状态暂不可用";
        $("btn-core-toggle").disabled = true;
        $("btn-core-toggle").textContent = "等待核心状态";
        retireTelemetry();
        showToast(`连接本地服务失败: ${e.message}`, 4000);
      }
    }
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
        meta.textContent = `${(p.bytes / 1024).toFixed(1)} KB`
          + (subSummary ? ` · ${subSummary}` : "")
          + (p.source_url ? ` · ${p.source_url}` : " · 本地配置");
        info.append(title, meta);

        const actions = document.createElement("div");
        actions.className = "profile-actions";
        if (p.source_url) {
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

  function renderProxies() {
    const empty = $("proxies-empty");
    const grid = $("proxies-grid");
    const select = $("group-select");
    grid.innerHTML = "";

    const map = (proxiesData && proxiesData.proxies) || {};
    const groups = Object.values(map).filter((p) =>
      p && Array.isArray(p.all) && p.all.length > 0 && p.name !== "GLOBAL"
    );
    if (!groups.length) {
      select.innerHTML = "";
      empty.hidden = false;
      return;
    }
    empty.hidden = true;

    if (!currentGroup || !map[currentGroup]) {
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
    const query = ($("proxy-search").value || "").trim().toLowerCase();
    const sortByDelay = $("proxy-sort-delay").checked;
    let nodes = activeGroup.all.map((name) => map[name] || { name, type: "Node", history: [] });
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

    for (const node of nodes) {
      const card = document.createElement("button");
      card.type = "button";
      card.className = "node-item" + (activeGroup.now === node.name ? " selected" : "");

      const head = document.createElement("div");
      head.className = "node-item-head";
      const nm = document.createElement("span");
      nm.className = "node-item-name";
      nm.textContent = node.name;
      const testBtn = document.createElement("span");
      applyLatencyBadge(testBtn, latencyValue(node));
      testBtn.onclick = async (ev) => {
        ev.stopPropagation();
        testBtn.textContent = "…";
        try {
          const res = await api("/api/proxies/delay", { method: "POST", body: JSON.stringify({ name: node.name }) });
          nodeDelays.set(node.name, res.delay);
          applyLatencyBadge(testBtn, res.delay);
        } catch {
          nodeDelays.set(node.name, "timeout");
          applyLatencyBadge(testBtn, "timeout");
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
      sel.textContent = activeGroup.now === node.name ? "当前选中" : "";
      meta.append(tp, sel);

      card.append(head, meta);
      card.onclick = async () => {
        try {
          await api("/api/proxies/select", { method: "POST", body: JSON.stringify({ group: activeGroup.name, name: node.name }) });
          activeGroup.now = node.name;
          renderProxies();
          showToast(`已切换 ${activeGroup.name} → ${node.name}`);
        } catch (e) {
          showToast(e.message, 4000);
        }
      };
      grid.append(card);
    }
  }

  async function refreshProxies() {
    if (!currentState || !currentState.core || !currentState.core.running) {
      proxiesData = null;
      renderProxies();
      return;
    }
    try {
      proxiesData = await api("/api/proxies");
      renderProxies();
    } catch {
      proxiesData = null;
      renderProxies();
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

  function switchTab(tab) {
    activeTab = tab;
    document.querySelectorAll(".desktop-nav-btn").forEach((b) => {
      if (b.dataset.tab === tab) b.setAttribute("aria-current", "page");
      else b.removeAttribute("aria-current");
    });
    ["overview", "proxies", "connections", "profiles", "settings"].forEach((name) => {
      $(`tab-${name}`).hidden = name !== tab;
    });
    if (tab === "proxies") refreshProxies();
    if (tab === "connections") refreshConnections();
    if (tab === "profiles") refreshProfiles();
  }

  document.querySelectorAll(".desktop-nav-btn").forEach((btn) => {
    btn.onclick = () => switchTab(btn.dataset.tab);
  });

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
  $("proxy-sort-delay").onchange = renderProxies;

  $("btn-test-all-proxies").onclick = async () => {
    const map = (proxiesData && proxiesData.proxies) || {};
    const group = map[currentGroup];
    if (!group || !Array.isArray(group.all) || !group.all.length) {
      return showToast("当前没有可测速节点");
    }
    const btn = $("btn-test-all-proxies");
    btn.disabled = true;
    btn.textContent = "测速中…";
    try {
      const res = await api("/api/proxies/delay-group", {
        method: "POST",
        body: JSON.stringify({ names: group.all, timeout_ms: 5000 }),
      });
      const results = res.results || {};
      for (const [name, ms] of Object.entries(results)) {
        nodeDelays.set(name, typeof ms === "number" && ms > 0 ? ms : "timeout");
      }
      renderProxies();
      showToast(`已完成 ${Object.keys(results).length} 个节点测速`);
    } catch (e) {
      showToast(e.message, 4000);
    } finally {
      btn.disabled = false;
      btn.textContent = "全部测速";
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

  $("btn-import-url").onclick = async () => {
    const name = $("import-url-name").value.trim();
    const url = $("import-url-input").value.trim();
    if (!url) return showToast("请输入订阅链接");
    try {
      await api("/api/profiles/import", { method: "POST", body: JSON.stringify({ name, url }) });
      $("import-url-name").value = "";
      $("import-url-input").value = "";
      await refreshState();
      await refreshProfiles();
      showToast("订阅导入成功");
    } catch (e) {
      showToast(e.message, 4500);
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
      showToast(`已载入 ${file.name}，点击「保存 YAML」完成导入`);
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
    const enabled = target.checked;
    try {
      const st = await api("/api/autostart", { method: "POST", body: JSON.stringify({ enabled }) });
      renderState(st);
      showToast(enabled ? "已开启开机自启" : "已关闭开机自启");
    } catch (e) {
      target.checked = !enabled;
      showToast(e.message, 4000);
    }
  };

  ["set-mixed-port", "set-service-port", "set-allow-lan", "set-close-quits", "set-auto-start-core", "set-auto-sysproxy"].forEach((id) => {
    $(id).oninput = () => { settingsDirty = true; };
    $(id).onchange = () => { settingsDirty = true; };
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
    try {
      const st = await api("/api/settings", { method: "POST", body: JSON.stringify(payload) });
      settingsDirty = false;
      renderState(st);
      showToast("设置已保存");
    } catch (e) {
      showToast(e.message, 4000);
    }
  };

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

  refreshState();
  refreshProfiles();
  setInterval(() => {
    refreshState();
    if (activeTab === "connections" && currentState && currentState.core && currentState.core.running) {
      refreshConnections();
    }
  }, 3000);
})();
