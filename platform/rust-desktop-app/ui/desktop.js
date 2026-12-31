(() => {
  const token = window.__LXSEEK_TOKEN__ || "";
  let currentState = null;
  let proxiesData = null;
  let currentGroup = "";
  let settingsDirty = false;
  let toastTimer = null;

  const $ = (id) => document.getElementById(id);

  function showToast(msg, ms = 2600) {
    const el = $("toast");
    if (!el) return;
    el.textContent = msg;
    el.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { el.hidden = true; }, ms);
  }

  async function api(path, opts = {}) {
    const headers = Object.assign({ "Content-Type": "application/json" }, opts.headers || {});
    if (token) headers["X-Lxseek-Token"] = token;
    const res = await fetch(path, Object.assign({}, opts, { headers }));
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
    return data;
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

  function renderState(st) {
    currentState = st;
    const running = Boolean(st.core && st.core.running);
    const settings = st.settings || {};
    applyTheme(settings.theme || "system");

    $("sidebar-version").textContent = `桌面版 v${st.app_version}`;
    $("overview-platform-badge").textContent = `${st.os} · ${st.arch}`;
    $("sidebar-dot").classList.toggle("running", running);
    $("sidebar-status-text").textContent = running ? "运行中" : "已停止";

    $("hero-orb").classList.toggle("running", running);
    $("hero-title").textContent = running ? "代理运行中" : "代理已停止";
    $("hero-subtitle").textContent = running
      ? `配置：${st.core.active_profile_name || "-"} · 本地端口 ${settings.mixed_port}`
      : (st.active_profile ? `就绪配置：${st.active_profile.name}` : "选择或导入配置后启动本地核心");
    $("btn-core-toggle").textContent = running ? "停止代理" : "启动代理";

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

    $("stat-connections").textContent = String(st.connections_count ?? 0);
    $("stat-port").textContent = String(settings.mixed_port ?? 7890);
    $("stat-profile").textContent = st.active_profile ? st.active_profile.name : "未选择";
    $("stat-core-version").textContent = running
      ? (st.core.core_version || "已连接")
      : (st.core.core_path ? "已就绪" : "未找到核心");

    const sp = st.sysproxy || {};
    $("proxy-http-url").textContent = sp.http_proxy_url || "";
    $("proxy-socks-url").textContent = sp.socks_proxy_url || "";
    $("sysproxy-note").textContent = sp.note || "";
    const spBtn = $("btn-sysproxy-toggle");
    spBtn.disabled = !sp.supported;
    spBtn.textContent = sp.supported
      ? (sp.enabled ? "关闭系统代理" : "开启系统代理")
      : "仅手动配置";

    if (!settingsDirty) {
      $("set-mixed-port").value = String(settings.mixed_port ?? 7890);
      $("set-service-port").value = String(settings.service_port ?? 19527);
      $("set-allow-lan").checked = Boolean(settings.allow_lan);
      $("set-close-quits").checked = Boolean(settings.close_quits);
    }
    $("row-close-quits").hidden = !st.has_tray;

    $("info-core-path").textContent = st.core.core_path || "未找到（请将 lxseek 与桌面程序同目录放置）";
    $("info-data-dir").textContent = st.data_dir || "-";
    $("info-service-url").textContent = st.service_url || "-";
    const logs = (st.core && st.core.logs) || [];
    $("core-logs").textContent = logs.length ? logs.join("\n") : "暂无日志";
  }

  async function refreshState() {
    try {
      const st = await api("/api/state");
      renderState(st);
    } catch (e) {
      showToast(`连接本地服务失败: ${e.message}`, 4000);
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
        container.innerHTML = '<p class="small">暂未导入任何配置。</p>';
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
        meta.textContent = `${(p.bytes / 1024).toFixed(1)} KB` + (p.source_url ? ` · ${p.source_url}` : " · 本地 YAML");
        info.append(title, meta);

        const actions = document.createElement("div");
        actions.className = "profile-actions";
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
    for (const nodeName of activeGroup.all) {
      const node = map[nodeName] || { name: nodeName, type: "Node", history: [] };
      const label = `${node.name} ${node.type || ""}`.toLowerCase();
      if (query && !label.includes(query)) continue;

      const card = document.createElement("button");
      card.type = "button";
      card.className = "node-item" + (activeGroup.now === node.name ? " selected" : "");

      const head = document.createElement("div");
      head.className = "node-item-head";
      const nm = document.createElement("span");
      nm.className = "node-item-name";
      nm.textContent = node.name;
      const testBtn = document.createElement("span");
      testBtn.className = "small";
      const last = Array.isArray(node.history) && node.history.length ? node.history[node.history.length - 1] : null;
      testBtn.textContent = last && last.delay > 0 ? `${last.delay} ms` : "测速";
      testBtn.style.cursor = "pointer";
      testBtn.onclick = async (ev) => {
        ev.stopPropagation();
        testBtn.textContent = "…";
        try {
          const res = await api("/api/proxies/delay", { method: "POST", body: JSON.stringify({ name: node.name }) });
          testBtn.textContent = `${res.delay} ms`;
        } catch {
          testBtn.textContent = "超时";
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

  function switchTab(tab) {
    document.querySelectorAll(".desktop-nav-btn").forEach((b) => {
      if (b.dataset.tab === tab) b.setAttribute("aria-current", "page");
      else b.removeAttribute("aria-current");
    });
    ["overview", "proxies", "profiles", "settings"].forEach((name) => {
      $(`tab-${name}`).hidden = name !== tab;
    });
    if (tab === "proxies") refreshProxies();
    if (tab === "profiles") refreshProfiles();
  }

  document.querySelectorAll(".desktop-nav-btn").forEach((btn) => {
    btn.onclick = () => switchTab(btn.dataset.tab);
  });

  $("btn-core-toggle").onclick = async () => {
    const running = currentState && currentState.core && currentState.core.running;
    try {
      const st = await api(running ? "/api/core/stop" : "/api/core/start", { method: "POST", body: "{}" });
      renderState(st);
      if (!running) showToast("代理核心已启动");
      else showToast("代理核心已停止");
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

  ["set-mixed-port", "set-service-port", "set-allow-lan", "set-close-quits"].forEach((id) => {
    $(id).oninput = () => { settingsDirty = true; };
    $(id).onchange = () => { settingsDirty = true; };
  });

  $("btn-save-settings").onclick = async () => {
    const payload = {
      mixed_port: Number($("set-mixed-port").value),
      service_port: Number($("set-service-port").value),
      allow_lan: $("set-allow-lan").checked,
      close_quits: $("set-close-quits").checked,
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
    } catch {
      /* app exiting */
    }
  };

  refreshState();
  refreshProfiles();
  setInterval(refreshState, 3000);
})();
