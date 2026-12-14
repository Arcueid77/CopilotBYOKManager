(() => {
  "use strict";
  const i18n = typeof module === "object" && module.exports ? require("./i18n.js") : globalThis.CopilotBYOKManagerI18n;
  const tr = i18n.t;
  const workspace = window.CopilotBYOKManagerWorkspace;
  const clients = window.CopilotBYOKManagerClients;
  i18n.localizeStatic();

  const invokeNative = window.__TAURI__?.core?.invoke ?? null;
  const isDesktop = typeof invokeNative === "function";
  const content = document.querySelector("#content");
  const modalRoot = document.querySelector("#modal-root");
  const toastRoot = document.querySelector("#toast-root");
  const pageTitle = document.querySelector("#page-title");
  const pageSubtitle = document.querySelector("#page-subtitle");
  const addConnectionButton = document.querySelector("#add-connection-button");
  const refreshButton = document.querySelector("#refresh-button");
  const importProvidersButton = document.querySelector("#import-providers-button");
  const deploymentPresetsButton = document.querySelector("#deployment-presets-button");
  const overviewPublishButton = document.querySelector("#overview-publish-button");
  const runtimeLabel = document.querySelector("#runtime-label");
  const runtimeDetail = document.querySelector("#runtime-detail");
  const runtimeDot = document.querySelector(".runtime-dot");
  const languageSelect = document.querySelector("#interface-language");
  languageSelect.value = i18n.locale();
  const helpUrls = Object.freeze({
    manual: "https://github.com/Arcueid77/CopilotBYOKManager/blob/main/README.md",
    "manual-zh": "https://github.com/Arcueid77/CopilotBYOKManager/blob/main/README.zh-CN.md",
    issues: "https://github.com/Arcueid77/CopilotBYOKManager/issues",
  });

  const routes = {
    overview: {
      get title() { return tr("总览"); },
      get subtitle() { return tr("查看各应用的供应商配置与最近操作。"); },
      add: false,
    },
    connections: {
      get title() { return tr("供应商"); },
      get subtitle() { return tr("端点、密钥与模型。停用连接不会删除客户端配置。"); },
      add: true,
    },
    clients: {
      get title() { return tr("应用"); },
      get subtitle() { return tr("安装、官方登录与发布能力，按客户端逐个核对。"); },
      add: false,
    },
    about: { get title() { return tr("关于"); }, subtitle: "", add: false },
  };

  let route = "overview";
  let snapshot = null;
  let loading = false;
  let refreshQueued = false;
  let deploymentCleanup = null;
  // Presentation-only selections, keyed by native IDs; never keys or form data.
  const appProviderChoices = new Map();
  const providerView = { selectedId: null, query: "" };
  const expandedAppGroups = new Set();
  let publicationDialog = false;
  function closeDeployment() {
    if (deploymentCleanup?.busy || deploymentCleanup?.() === false) return false;
    deploymentCleanup = null; return true;
  }
  function setDeploymentBusy(value) {
    if (publicationDialog) {
      dialogs.setBusy(value);
      const picker = modalRoot.querySelector("[data-publication-provider]");
      if (picker) picker.disabled = value;
    }
    document.querySelector("#primary-nav").inert = value;
    document.querySelectorAll("#primary-nav .nav-item").forEach(button => { button.disabled = value; });
    refreshButton.disabled = value || loading;
    addConnectionButton.disabled = value || Boolean(snapshot?.stateRecovery || snapshot?.deploymentRecovery);
    languageSelect.disabled = value;
    content.querySelectorAll(":scope > :not(#inline-deployment)").forEach(element => { element.inert = value; });
  }
  const data = { errors: {} };
  let windowSettingsBusy = false;
  let desiredTrayLocale = i18n.locale(), appliedTrayLocale = null, syncingTrayLocale = false;
  async function syncTrayLocale() {
    if (!isDesktop) return;
    desiredTrayLocale = i18n.locale();
    if (syncingTrayLocale) return;
    syncingTrayLocale = true;
    try {
      // Coalesce rapid language changes; this command changes menu text only.
      while (appliedTrayLocale !== desiredTrayLocale) {
        const locale = desiredTrayLocale;
        await invokeNative("set_tray_locale", { locale });
        appliedTrayLocale = locale;
      }
    } catch {
      showToast(tr("托盘菜单语言未更新，窗口中的语言选择不受影响。"), "warning");
    } finally { syncingTrayLocale = false; }
  }
  function updateWindowSettingsUI() {
    const select = content.querySelector("[data-close-action]");
    if (!select) return;
    select.value = data.windowBehavior?.closeAction === "exit" ? "exit" : "tray";
    select.disabled = windowSettingsBusy || data.windowBehavior?.preferencesAvailable !== true || data.windowBehavior?.trayAvailable !== true;
    content.querySelector("[data-window-explanation]").textContent = window.CopilotBYOKManagerCore.windowBehaviorDescription(data, isDesktop);
  }
  function updateManagerNotice() {
    const badge = document.querySelector("#manager-update-badge");
    const notice = document.querySelector("#manager-update-notice");
    const version = window.CopilotBYOKManagerCore.managerReleaseUrl(data.managerUpdate) && data.managerUpdate.availableVersion;
    badge.hidden = !version;
    badge.title = version ? tr("发现新版 v{0}", version) : "";
    notice.hidden = !version || !data.updateNotice;
    document.querySelector("#manager-update-announcement").textContent = notice.hidden ? "" : tr("即将安装 v{0} 并重新启动", version);
  }
  function updateManagerPanel() {
    updateManagerNotice();
    const panel = content.querySelector("[data-manager-update]");
    const preferences = content.querySelector("[data-update-preferences]");
    if (!panel || !preferences) return;
    const focus = window.CopilotBYOKManagerUI.capture(content);
    panel.innerHTML = window.CopilotBYOKManagerCore.managerUpdate(data.managerUpdate, isDesktop, data.updatePreferencesBusy);
    preferences.innerHTML = window.CopilotBYOKManagerCore.updatePreferences(data);
    if (!dialogs.active) window.CopilotBYOKManagerUI.restore(content, focus);
  }
  function applyManagerUpdate(automatic) {
    const update = data.managerUpdate;
    if (!isDesktop || dialogs.active || update?.status !== "done" || !update.offer ||
        !window.CopilotBYOKManagerCore.managerReleaseUrl(update)) return;
    openModal({
      title: automatic ? tr("自动更新") : update.offer.install ? tr("安装新版") : tr("一键更新"), subtitle: `CopilotBYOKManager v${update.availableVersion}`, compact: true,
      body: `<p data-manager-update-progress role="status">${tr("正在准备下载新版…")}</p>
        <progress class="manager-update-progress" max="100" aria-label="${tr("新版下载进度")}" hidden></progress>`,
      footer: `<button class="button ghost" data-modal-close>${tr("关闭")}</button>`,
      async onOpen(root) {
        data.managerUpdate = { ...update, offer: null, status: "updating" };
        updateManagerPanel();
        dialogs.setBusy(true);
        const status = root.querySelector("[data-manager-update-progress]");
        const bar = root.querySelector("progress");
        let unlisten;
        try {
          if (window.__TAURI__.event?.listen) {
            unlisten = await window.__TAURI__.event.listen("copilot-byok-manager:manager-update-progress", ({ payload }) => {
              if (!root.isConnected || payload?.planId !== update.offer.planId) return;
              if (payload?.phase === "downloading" && Number.isSafeInteger(payload.bytes) && Number.isSafeInteger(payload.total)
                  && payload.total > 0 && payload.bytes >= 0 && payload.bytes <= payload.total) {
                bar.value = Math.floor(payload.bytes / payload.total * 100);
                bar.hidden = false;
                status.textContent = tr("正在下载新版（{0}%）", bar.value);
              } else if (payload?.phase === "verifying" || payload?.phase === "installing") {
                bar.hidden = true;
                status.textContent = payload.phase === "verifying" ? tr("正在校验安装包…") : tr("正在启动安装程序…");
              }
            });
          }
          await invokeNative(automatic ? "apply_automatic_manager_update" : "apply_manager_update", { planId: update.offer.planId });
          data.managerUpdate.status = "starting";
          status.textContent = tr("安装程序已启动，完成后将重新打开。");
          bar.hidden = true;
        } catch (error) {
          data.managerUpdate = { ...data.managerUpdate, status: "installFailed", error };
          if (route !== "about") showToast(window.CopilotBYOKManagerCore.updateError(error), "error");
        } finally {
          unlisten?.();
          updateManagerPanel();
          if (root.isConnected) {
            dialogs.setBusy(false);
            if (data.managerUpdate.status === "installFailed") closeModal();
          }
          managerUpdates.tick();
        }
      },
    });
  }
  let installationExpanded = false, accountsExpanded = false;
  let environmentLoading = false, accountsLoading = false;
  const sectionLoader = window.CopilotBYOKManagerLoader.create({ invoke, data, onSettled(key) {
    if (key === "windowBehavior") updateWindowSettingsUI();
    if (key === "manualProviders" && snapshot) updateCurrentSources();
    if (key === "appSync" && snapshot) updateAppSyncSettings();
    if (key === "providerImport") updateImportActions();
    if (["components", "installRuns"].includes(key) && !window.CopilotBYOKManagerInstaller.busy) {
      window.CopilotBYOKManagerInstaller.hydrate(data.components, data.installRuns, data.errors.components);
      window.CopilotBYOKManagerInstaller.mount();
    }
    if (key === "setup") {
      window.CopilotBYOKManagerAccount.hydrate(data.setup?.accounts);
      window.CopilotBYOKManagerAccount.mount();
      updateAccountSummary();
    }
  } });
  async function loadSections(sections) {
    return sectionLoader.load(sections);
  }
  function updateImportHeader() {
    const visible = workspace.canExtract(snapshot, data, isDesktop) && route !== "about" &&
      (route !== "overview" || snapshot.connections.length > 0);
    importProvidersButton.hidden = !visible;
    importProvidersButton.disabled = !visible;
  }
  function updateImportActions() {
    updateImportHeader();
    const focus = window.CopilotBYOKManagerUI.capture(content);
    const start = content.querySelector("[data-import-start]");
    if (start) start.outerHTML = workspace.overviewStart(snapshot, data, isDesktop);
    const groups = workspace.groups(snapshot);
    for (const button of content.querySelectorAll('[data-action="import-family"], [data-action="import-instance"]')) {
      const members = button.dataset.action === "import-family"
        ? groups.find(group => group.id === button.dataset.id)?.members ?? []
        : snapshot.clients.filter(client => client.id === button.dataset.id);
      const available = workspace.canExtract(snapshot, data, isDesktop, members);
      button.hidden = !available;
      button.disabled = !available;
    }
    if (!dialogs.active) window.CopilotBYOKManagerUI.restore(content, focus);
  }
  function updateCurrentSources() {
    const focus = window.CopilotBYOKManagerUI.capture(content);
    const home = content.querySelector("[data-home-sources]");
    if (home) home.innerHTML = workspace.overviewRows(snapshot, data, isDesktop);
    for (const group of workspace.groups(snapshot)) {
      const element = [...content.querySelectorAll("[data-app-group]")].find(node => node.dataset.appGroup === group.id);
      if (element && group.members.length > 1) element.querySelector(".app-config-main").innerHTML = workspace.groupHeader(group, snapshot, data, isDesktop, expandedAppGroups.has(group.id));
    }
    for (const card of content.querySelectorAll(".client-card[data-client-id]")) {
      const client = snapshot.clients.find(value => value.id === card.dataset.clientId);
      if (!client) continue;
      const expanded = [".app-details", ".manager-extra-sources"].filter(selector => card.querySelector(selector)?.open);
      const template = document.createElement("template");
      template.innerHTML = clientCard(client, card.classList.contains("client-card-single"));
      const next = template.content.firstElementChild;
      for (const selector of expanded) {
        const details = next.querySelector(selector);
        if (details) details.open = true;
      }
      card.replaceWith(next);
    }
    if (!dialogs.active) window.CopilotBYOKManagerUI.restore(content, focus);
  }
  function updateAppSyncSettings() {
    for (const container of [content, modalRoot]) for (const panel of container.querySelectorAll("[data-app-sync-settings]")) {
      if (snapshot && !deploymentCleanup?.busy) panel.outerHTML = window.CopilotBYOKManagerAppSync.settings(data.appSync, snapshot, isDesktop);
    }
    if (snapshot) updateCurrentSources();
  }
  function updateAccountSummary() {
    const button = content.querySelector('[data-action="setup-accounts"]');
    if (button) button.disabled = !isDesktop || !data.setup || accountsLoading;
    const status = content.querySelector("[data-account-load-status]");
    if (status) status.textContent = accountsLoading ? tr("读取账号状态中…") : data.errors.setup ? tr("账号状态读取失败，请重试。") : "";
  }
  async function loadEnvironment() {
    if (environmentLoading || window.CopilotBYOKManagerInstaller.busy || window.CopilotBYOKManagerInstaller.checking) return;
    environmentLoading = true;
    window.CopilotBYOKManagerInstaller.setLoading(true);
    try { await loadSections(window.CopilotBYOKManagerCore.environmentSections); }
    finally { environmentLoading = false; window.CopilotBYOKManagerInstaller.setLoading(false); }
  }
  async function loadAccounts() {
    if (accountsLoading) return;
    accountsLoading = true; updateAccountSummary();
    try { await loadSections(window.CopilotBYOKManagerCore.accountSections); }
    finally { accountsLoading = false; updateAccountSummary(); }
  }


  function nowIso() {
    return new Date().toISOString();
  }

  function model(id, name) {
    return {
      id: crypto.randomUUID(),
      modelId: id,
      name,
      enabled: true,
      capabilities: {
        toolCalling: true,
        vision: null,
        reasoning: null,
        contextWindow: null,
        maxOutputTokens: null,
      },
    };
  }

  function createDemoSnapshot() {
    const createdAt = nowIso();
    const demo = {
      version: 2,
      statePath: tr("浏览器试用 — no filesystem access"),
      stateRecovery: null,
      usageDb: {
        state: "unavailable",
        detail: tr("浏览器试用 has no native usage database"),
        path: null,
        schemaVersion: null,
      },
      connections: [
        {
          id: "demo-openrouter",
          name: "OpenRouter",
          enabled: true,
          baseUrl: "https://openrouter.ai/api/v1",
          providerKind: "openai",
          protocol: "chat-completions",
          headers: { "HTTP-Referer": "https://github.com/Arcueid77/CopilotBYOKManager" },
          models: [
            model("anthropic/claude-sonnet-4", "Claude Sonnet 4"),
            model("openai/gpt-5", "GPT-5"),
          ],
          secretRef: "connection:demo-openrouter",
          hasSecret: true,
          secretRevision: 1,
          headerRevision: 0,
          createdAt,
          updatedAt: createdAt,
        },
      ],
      clients: [
        {
          id: "vscode:stable:default",
          kind: "vs-code-copilot",
          name: "Visual Studio Code · Default",
          detail: tr("默认配置的模型目录（模拟）"),
          path: "~/Library/Application Support/Code/User/chatLanguageModels.json",
          detected: true,
          supportsWrite: true,
          status: "available",
          diagnostic: null,
        },
        {
          id: "vscode:insiders:default",
          kind: "vs-code-copilot",
          name: "Visual Studio Code Insiders · Default",
          detail: tr("默认配置的模型目录（模拟）"),
          path: "~/Library/Application Support/Code - Insiders/User/chatLanguageModels.json",
          detected: true,
          supportsWrite: true,
          status: "available",
        },
        {
          id: "copilot-cli:user-environment",
          kind: "copilot-cli",
          name: "GitHub Copilot CLI",
          detail: "~/.copilot/providers.json · multiple providers and models",
          path: "/usr/local/bin/copilot",
          detected: true,
          supportsWrite: true,
          status: "available",
          diagnostic: null,
        },
        {
          id: "github-copilot-app:local",
          kind: "github-copilot-app",
          name: "GitHub Copilot app",
          detail: tr("模拟检测结果；App 供应商需手动配置"),
          path: "/Applications/GitHub Copilot.app",
          detected: true,
          supportsWrite: false,
          status: "read-only",
          diagnostic:
            tr("没有已审核的外部接口，不改写 App 私有状态或凭据存储"),
        },
      ],
      deployments: [],
      clientConfigurations: [],
    };
    const connection = demo.connections[0];
    const saved = demoProjection(connection);
    const previous = { ...saved, models: saved.models.slice(0, 1) };
    demo.clientConfigurations = [[saved, saved], [previous, previous], [{ ...saved, endpoint: "https://custom.example.invalid/v1" }, saved]].map(([demoLive, demoBaseline], index) => ({
      targetId: demo.clients[index].id, state: "available",
      sources: [{ connectionId: connection.id, name: demoLive.name, modelCount: demoLive.models.length, demoLive, demoBaseline }],
    }));
    return demo;
  }

  function demoProjection(connection) {
    return {
      name: connection.name, endpoint: connection.baseUrl, protocol: connection.protocol,
      providerKind: connection.providerKind, headerRevision: connection.headerRevision ?? 0,
      hasSecret: Boolean(connection.hasSecret), secretRevision: connection.secretRevision ?? 0,
      models: connection.models.filter(model => model.enabled).map(({ modelId, name, capabilities }) => ({ modelId, name, capabilities })),
    };
  }

  function demoSyncState(source, connection) {
    if (!source?.demoBaseline || !connection) return source?.syncState ?? "unknown";
    if (JSON.stringify(source.demoLive) === JSON.stringify(demoProjection(connection))) return "current";
    return JSON.stringify(source.demoLive) === JSON.stringify(source.demoBaseline) ? "needsUpdate" : "locallyModified";
  }

  function demoDiff(source, connection) {
    const before = source?.demoLive;
    const after = demoProjection(connection);
    const previousModels = new Map((before?.models ?? []).map(model => [model.modelId, model]));
    const nextModels = new Map(after.models.map(model => [model.modelId, model]));
    return {
      providerAdded: !before && nextModels.size > 0,
      providerRemoved: Boolean(before && !nextModels.size),
      endpointChanged: Boolean(before && before.endpoint !== after.endpoint),
      protocolChanged: Boolean(before && before.protocol !== after.protocol),
      nameChanged: Boolean(before && before.name !== after.name),
      settingsChanged: Boolean(before && (before.headerRevision !== after.headerRevision || before.providerKind !== after.providerKind)),
      credentialChanged: Boolean(before?.hasSecret) !== after.hasSecret || Boolean(before && before.secretRevision !== after.secretRevision),
      modelsAdded: [...nextModels.keys()].filter(id => !previousModels.has(id)).length,
      modelsRemoved: [...previousModels.keys()].filter(id => !nextModels.has(id)).length,
      modelsChanged: [...nextModels].filter(([id, model]) => previousModels.has(id) && JSON.stringify(model) !== JSON.stringify(previousModels.get(id))).length,
    };
  }

  function loadDemoState() {
    const raw = sessionStorage.getItem("copilot-byok-manager-demo");
    if (!raw) return createDemoSnapshot();
    try {
      return JSON.parse(raw);
    } catch {
      return createDemoSnapshot();
    }
  }

  let demoState = loadDemoState();
  const demoPlans = new Map();

  function saveDemoState() {
    sessionStorage.setItem("copilot-byok-manager-demo", JSON.stringify(demoState));
  }

  async function invoke(command, args = {}) {
    if (isDesktop) return invokeNative(command, args);
    await new Promise((resolve) => setTimeout(resolve, 90));
    return invokeMock(command, args);
  }

  function invokeMock(command, args) {
    switch (command) {
      case "get_dashboard":
        demoState.clientConfigurations ??= [];
        for (const client of demoState.clients) {
          if (!demoState.clientConfigurations.some(item => item.targetId === client.id)) {
            demoState.clientConfigurations.push({ targetId: client.id, state: client.detected && client.supportsWrite ? "available" : "unsupported", sources: [] });
          }
        }
        return structuredClone({ ...demoState, clientConfigurations: demoState.clientConfigurations.map(configuration => ({
          ...configuration, sources: configuration.sources.map(source => {
            const { demoLive, demoBaseline, ...publicSource } = source;
            const connection = demoState.connections.find(connection => connection.id === source.connectionId);
            if (connection && demoLive && !demoBaseline) {
              const structure = ({ secretRevision, headerRevision, ...fields }) => JSON.stringify(fields);
              publicSource.legacyComparison = structure(demoLive) === structure(demoProjection(connection)) ? "matchesSaved" : "differsFromSaved";
            }
            return { ...publicSource, syncState: demoSyncState(source, connection) };
          }),
        })) });
      case "get_install_runs":
        return [];
      case "get_manual_provider_status":
        return [];
      case "get_app_sync_status":
        return { enabled: false, phase: "disabled", selectedConnectionIds: [], ownedConnectionIds: [], results: [] };
      case "get_installation_status":
        return window.CopilotBYOKManagerInstaller.previewStatus();
      case "get_setup_status":
        return { accounts: window.CopilotBYOKManagerAccount.previewStatus(), preferences: {}, targets: [] };
      case "get_window_behavior":
        return { trayAvailable: false, preferencesAvailable: false };
      case "get_resources":
        return { resources: [], bindings: [], detail: tr("浏览器试用 has no native resource catalog") };
      case "upsert_connection": {
        const input = args.input;
        const existing = input.id
          ? demoState.connections.find((item) => item.id === input.id)
          : null;
        const id = existing?.id ?? crypto.randomUUID();
        const timestamp = nowIso();
        const connection = {
          id,
          name: input.name.trim(),
          enabled: existing?.enabled !== false,
          baseUrl: input.baseUrl.trim().replace(/\/$/, ""),
          providerKind: input.providerKind,
          protocol: input.protocol,
          headers: input.headers,
          models: input.models,
          secretRef: existing?.secretRef ?? `connection:${id}`,
          hasSecret: input.clearSecret
            ? false
            : Boolean(input.apiKey?.trim()) || Boolean(existing?.hasSecret),
          secretRevision: (existing?.secretRevision ?? 0) + Number(Boolean(input.apiKey?.trim() || (input.clearSecret && existing?.hasSecret))),
          headerRevision: (existing?.headerRevision ?? 0) + Number(Boolean(existing && JSON.stringify(existing.headers) !== JSON.stringify(input.headers))),
          createdAt: existing?.createdAt ?? timestamp,
          updatedAt: timestamp,
        };
        const index = demoState.connections.findIndex((item) => item.id === id);
        if (index >= 0) demoState.connections[index] = connection;
        else demoState.connections.push(connection);
        demoState.connections.sort((a, b) => a.name.localeCompare(b.name));
        demoPlans.clear();
        saveDemoState();
        return structuredClone(connection);
      }
      case "set_connection_enabled": {
        const connection = demoState.connections.find(item => item.id === args.connectionId);
        if (!connection) throw new Error(tr("连接不存在"));
        if (connection.enabled !== args.enabled) {
          connection.enabled = args.enabled; connection.updatedAt = nowIso(); demoPlans.clear(); saveDemoState();
        }
        return structuredClone(connection);
      }
      case "delete_connection": {
        demoState.connections = demoState.connections.filter(
          (item) => item.id !== args.connectionId,
        );
        demoState.deployments = demoState.deployments.filter(
          (item) => item.connectionId !== args.connectionId,
        );
        for (const configuration of demoState.clientConfigurations ?? []) configuration.sources = configuration.sources.filter(item => item.connectionId !== args.connectionId);
        demoPlans.clear();
        saveDemoState();
        return true;
      }
      case "preview_deployment": {
        const connection = demoState.connections.find(
          (item) => item.id === args.connectionId,
        );
        if (!connection) throw new Error(tr("连接不存在"));
        if (connection.enabled === false) throw new Error(tr("请先启用连接再发布"));
        const excluded = args.excludedTargetIds ?? [];
        const targets = [...new Set([...args.targetIds, ...excluded])].map((id) =>
          demoState.clients.find((item) => item.id === id),
        );
        if (!args.targetIds.length || targets.some((target) => !target) || args.targetIds.some(id => excluded.includes(id))) throw new Error(tr("发布目标不存在"));
        for (const [id, stored] of demoPlans) {
          if (Date.now() >= stored.expiresAt) demoPlans.delete(id);
        }
        if (demoPlans.size >= 32) throw new Error(tr("待处理预览过多，请关闭旧预览"));
        const plan = createMockPlan(connection, targets, excluded);
        demoPlans.set(plan.id, {
          plan: structuredClone(plan),
          connectionRevision: JSON.stringify(connection),
          targetRevision: JSON.stringify(targets),
          expiresAt: Date.now() + 15 * 60 * 1000,
        });
        return plan;
      }
      case "discard_deployment_preview":
        demoPlans.delete(args.planId);
        return;
      case "apply_deployment_plan": {
        const stored = demoPlans.get(args.planId);
        demoPlans.delete(args.planId);
        if (!stored || Date.now() >= stored.expiresAt || args.confirmed !== true) {
          throw new Error(tr("预览已过期或已使用，请重新预览"));
        }
        const { plan } = stored;
        if (plan.operations.some(operation => operation.overwriteRequired) && args.overwriteLocallyModified !== true) {
          throw new Error(tr("我确认用保存的供应商配置覆盖这些本地修改。"));
        }
        const connection = demoState.connections.find(
          (item) => item.id === plan.connectionId,
        );
        if (!connection) throw new Error(tr("连接不存在"));
        const targets = plan.targetIds
          .map((id) => demoState.clients.find((item) => item.id === id))
          .filter(Boolean);
        if (stored.connectionRevision !== JSON.stringify(connection) || stored.targetRevision !== JSON.stringify(targets)) {
          throw new Error(tr("模拟计划已变化，请重新预览"));
        }
        const records = plan.operations.map((operation) => ({
          id: crypto.randomUUID(),
          planId: plan.id,
          connectionId: connection.id,
          targetId: operation.targetId,
          targetKind: operation.targetKind,
          blocker: operation.blocker,
          status: operation.supported ? "applied" : "skipped",
          detail: operation.supported
            ? tr("浏览器试用仅模拟此次发布，未写入客户端配置")
            : operation.description,
          createdAt: nowIso(),
        }));
        demoState.deployments.unshift(...records);
        demoState.deployments = demoState.deployments.slice(0, 200);
        demoState.clientConfigurations ??= [];
        for (const record of records.filter(record => record.status === "applied")) {
          let current = demoState.clientConfigurations.find(item => item.targetId === record.targetId);
          if (!current) { current = { targetId: record.targetId, state: "available", sources: [] }; demoState.clientConfigurations.push(current); }
          current.sources = current.sources.filter(source => source.connectionId !== connection.id);
          const count = connection.models.filter(model => model.enabled).length;
          if (count) {
            const demoLive = demoProjection(connection);
            current.sources.push({ connectionId: connection.id, name: connection.name, modelCount: count, demoLive, demoBaseline: demoLive });
          }
        }
        saveDemoState();
        return { planId: plan.id, records };
      }
      default:
        throw new Error(tr("此操作需要桌面软件"));
    }
  }

  function createMockPlan(connection, targets, excluded) {
    return {
      id: crypto.randomUUID(),
      connectionId: connection.id,
      connectionName: connection.name,
      targetIds: targets.map((target) => target.id),
      createdAt: nowIso(),
      operations: targets.map(target => {
        const source = clients.syncSource(target, demoState, connection.id);
        const supported = target.detected && target.supportsWrite && !excluded.includes(target.id);
        return {
        id: crypto.randomUUID(),
        targetId: target.id,
        targetKind: target.kind,
        title: tr("发布 {0} 到 {1}", connection.name, target.name),
        description: excluded.includes(target.id) ? tr("此次跳过") : target.supportsWrite
          ? tr("模拟更新 {0}", target.path ?? target.name)
          : tr("请在客户端供应商设置中手动配置"),
        changes: [
          tr("发布 {0} 个启用模型", connection.models.filter((item) => item.enabled).length),
          tr("保留其他来源的配置"),
          target.supportsWrite
            ? tr("模拟创建支持回滚的受管配置")
            : tr("不改写未支持的客户端私有状态"),
        ],
        supported,
        blocker: excluded.includes(target.id) ? "notSelected" : undefined,
        diff: supported ? demoDiff(source, connection) : undefined,
        overwriteRequired: supported && demoSyncState(source, connection) === "locallyModified",
        requiresRestart: target.kind === "copilot-cli",
        };
      }),
    };
  }

  function escapeHtml(value) {
    return String(value ?? "")
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;")
      .replaceAll("'", "&#039;");
  }

  function formatDate(value) {
    if (!value) return "—";
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) return "—";
    return new Intl.DateTimeFormat(i18n.locale(), {
      month: "short",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
    }).format(date);
  }

  function initials(name) {
    return String(name)
      .split(/\s+/)
      .filter(Boolean)
      .slice(0, 2)
      .map((part) => part[0]?.toUpperCase())
      .join("");
  }

  function showToast(message, type = "success") {
    const toast = document.createElement("div");
    toast.className = `toast ${type}`;
    toast.innerHTML = workspace.icon(type === "error" ? "about" : "check") + `<span>${escapeHtml(message)}</span>`;
    toastRoot.append(toast);
    setTimeout(() => toast.remove(), 4200);
  }

  function setRuntimeState() {
    runtimeDot.classList.toggle("online", true);
    runtimeLabel.textContent = isDesktop ? tr("本地运行") : tr("浏览器试用");
    runtimeDetail.textContent = isDesktop
      ? tr("配置保存在此电脑")
      : tr("不修改电脑");
  }

  async function refresh() {
    if (window.CopilotBYOKManagerInstaller.busy) { refreshQueued = true; return; }
    if (windowSettingsBusy) { refreshQueued = true; return; }
    if (!closeDeployment()) return;
    if (loading) { refreshQueued = true; return; }
    loading = true;
    sectionLoader.invalidate("providerImport");
    data.providerImport = null;
    updateImportHeader();
    const focus = window.CopilotBYOKManagerUI.capture(content);
    refreshButton.disabled = true;
    content.innerHTML = `<div class="loading"><div><div class="spinner"></div>${tr("读取本地状态…")}</div></div>`;
    try {
      void loadSections(window.CopilotBYOKManagerCore.sections.filter(([key]) => key !== "dashboard"));
      await loadSections(window.CopilotBYOKManagerCore.sections.filter(([key]) => key === "dashboard"));
      if (!data.dashboard) throw new Error(data.errors.dashboard);
      snapshot = data.dashboard;
      for (const id of appProviderChoices.keys()) if (!snapshot.clients.some(client => client.id === id)) appProviderChoices.delete(id);
      setRuntimeState();
      render();
      window.CopilotBYOKManagerUI.restore(content, focus);
      if (isDesktop && !snapshot.stateRecovery && !snapshot.deploymentRecovery && snapshot.clients.some(client => client.detected)) {
        void loadSections([["providerImport", "get_provider_import_availability"]]);
      }
      if (route === "clients" && installationExpanded) void loadEnvironment();
      if (route === "clients" && accountsExpanded) void loadAccounts();
    } catch (error) {
      content.innerHTML = `
        <div class="empty-state">
          <div class="empty-icon">!</div>
          <h2>${tr("无法读取本地状态")}</h2>
          <p>${escapeHtml(error?.message ?? error)}</p>
          <button class="button" data-action="refresh">${tr("重试")}</button>
        </div>`;
      showToast(error?.message ?? String(error), "error");
    } finally {
      loading = false;
      refreshButton.disabled = false;
      if (refreshQueued) { refreshQueued = false; void refresh(); }
    }
  }

  function setRoute(nextRoute) {
    if (!window.CopilotBYOKManagerCore.routeIds.includes(nextRoute) || deploymentCleanup?.busy || dialogs.active || window.CopilotBYOKManagerInstaller.busy) return false;
    const changed = route !== nextRoute;
    route = nextRoute;
    document.querySelectorAll(".nav-item").forEach((button) => {
      button.classList.toggle("active", button.dataset.route === route);
      if (button.dataset.route === route) button.setAttribute("aria-current", "page");
      else button.removeAttribute("aria-current");
    });
    render();
    if (changed) window.scrollTo({ top: 0, behavior: "instant" });
    return true;
  }

  function render() {
    if (!snapshot) return;
    if (!closeDeployment()) return;
    const focus = window.CopilotBYOKManagerUI.capture(content);
    const meta = routes[route];
    pageTitle.textContent = meta.title;
    pageSubtitle.textContent = meta.subtitle;
    pageSubtitle.hidden = !meta.subtitle;
    updateImportHeader();
    addConnectionButton.hidden = !meta.add;
    addConnectionButton.disabled = Boolean(snapshot.stateRecovery || snapshot.deploymentRecovery);
    deploymentPresetsButton.hidden = !isDesktop || route !== "connections";
    deploymentPresetsButton.disabled = Boolean(snapshot.stateRecovery || snapshot.deploymentRecovery);
    overviewPublishButton.hidden = route !== "overview" || !snapshot.connections.some(connection => connection.enabled !== false);
    overviewPublishButton.disabled = Boolean(snapshot.stateRecovery || snapshot.deploymentRecovery);
    const renderers = {
      overview: renderOverview,
      connections: renderConnections,
      clients: renderClients,
      about: () => window.CopilotBYOKManagerCore.about(snapshot, data, isDesktop, helpUrls, window.CopilotBYOKManagerAppearance.preference?.() ?? "system"),
    };
    content.innerHTML = (!isDesktop && route !== "overview" ? `<div class="preview-banner">${tr("浏览器试用 · 示例数据 · 不修改电脑")}</div>` : "") + window.CopilotBYOKManagerCore.recovery(snapshot, isDesktop) + renderers[route]();
    content.dataset.route = route;
    window.CopilotBYOKManagerInstaller.mount();
    window.CopilotBYOKManagerAccount.mount();
    window.CopilotBYOKManagerAppearance.apply();
    updateWindowSettingsUI();
    updateAccountSummary();
    window.CopilotBYOKManagerUI.restore(content, focus);
  }

  function renderOverview() {
    return workspace.overview(snapshot, data, isDesktop);
  }

  function renderConnections() {
    return `
      ${snapshot.connections.length ? workspace.providers(snapshot, data, isDesktop, providerView) : emptyConnections()}
      <section class="manager-section manager-publication"><h2 id="publication-result-title">${tr("最近配置操作")}</h2>${window.CopilotBYOKManagerManager.lastResult(snapshot, isDesktop)}</section>
      ${window.CopilotBYOKManagerCore.history(snapshot)}
    `;
  }

  function renderClients() {
    const disabled = snapshot.stateRecovery || snapshot.deploymentRecovery ? "disabled" : "";
    return `${isDesktop ? `<div class="environment-actions">
      <button class="button small" data-action="register-cli-directory" ${disabled}>${tr("添加 CLI 配置目录")}</button>
      <button class="button small" data-action="register-dev-container" ${disabled}>${tr("添加容器配置目录")}</button>
      <button class="button small" data-action="register-ssh-target" ${disabled}>${tr("登记 SSH 目标")}</button>
      </div>` : ""}
      ${workspace.appRows(snapshot, data, isDesktop, expandedAppGroups, clientCard)}
      <details class="manager-section" id="installation-details" ${installationExpanded ? "open" : ""}><summary>${tr("安装与更新")}</summary><section id="installation-panel" class="install-panel"></section></details>
      <details class="manager-section" id="account-details" ${accountsExpanded ? "open" : ""}><summary>${tr("登录与账号检查（可选）")}</summary><p class="manager-meta" data-account-load-status></p><section id="account-panel" class="account-panel"></section><button class="button ghost small" data-action="setup-accounts" ${!isDesktop || !data.setup || accountsLoading ? "disabled" : ""}>${tr("记录已核对的账号")}</button><button class="button ghost small" data-action="reload-accounts">${tr("重新检测")}</button></details>
      <section class="manager-section"><h2 id="publication-result-title">${tr("最近配置操作")}</h2>${window.CopilotBYOKManagerManager.lastResult(snapshot, isDesktop)}</section>
      ${window.CopilotBYOKManagerCore.history(snapshot)}
    `;
  }

  function renderActivity() {
    const entries = [
      ...snapshot.deployments.map((r) => ({ time: r.createdAt, kind: tr("发布 / 回滚"), source: r.targetId, status: r.status, detail: r.detail, route: "connections" })),
      ...(data.installRuns ?? []).map((r) => ({ time: r.finishedAt ?? r.startedAt, kind: tr("安装"), source: r.componentIds.join(", "), status: r.status, detail: r.detail, route: "clients" })),
      ...(data.setup?.accounts?.loginRuns ?? []).map((r) => ({ time: r.finishedAt ?? r.startedAt, kind: tr("官方登录"), source: r.requestedSurfaces.join(", "), status: r.status, detail: r.summary, route: "clients" })),
      ...(data.runs ?? []).map((r) => ({ time: r.finishedAt ?? r.startedAt, kind: tr("导入 / 刷新"), source: r.sourceId, status: r.status, detail: r.detail, route: "usage" })),
    ].sort((a, b) => Date.parse(b.time) - Date.parse(a.time));
    return `<section class="usage-panel"><div class="step-heading"><h2>${tr("最近活动")}</h2><span>${tr("本地脱敏记录")}</span></div>${[data.errors.runs, data.errors.installRuns].filter(Boolean).map((error) => `<p class="inline-error">${escapeHtml(error)}</p>`).join("")}
      ${entries.length ? `<div class="usage-table-wrap"><table class="usage-table"><thead><tr><th>${tr("时间")}</th><th>${tr("操作")}</th><th>${tr("目标 / 来源")}</th><th>${tr("状态")}</th><th>${tr("详情")}</th><th>${tr("下一步")}</th></tr></thead><tbody>${entries.slice(0, 200).map((r) => `<tr><td>${escapeHtml(formatDate(r.time))}</td><td>${escapeHtml(r.kind)}</td><td>${escapeHtml(r.source)}</td><td>${escapeHtml(window.CopilotBYOKManagerUsage.label(r.status))}</td><td>${escapeHtml(r.detail)}</td><td><button class="button ghost small" data-action="route" data-route="${r.route}">${tr("核对")}</button></td></tr>`).join("")}</tbody></table></div>` : `<p class="usage-empty">${tr("尚无活动记录。")}</p>`}</section>`;
  }

  function renderSettings() {
    return `<section id="github-authorization-panel"></section>
      <div class="settings-list">
        ${settingRow(tr("运行时"), isDesktop ? tr("本地原生后端") : tr("浏览器试用"), isDesktop ? tr("配置写入须先预览并确认。") : tr("发布仅模拟，数据保留在当前标签页。"))}
        ${settingRow(tr("状态文件"), snapshot.statePath, tr("只保存非敏感连接、发布记录和版本。"))}
        ${settingRow(tr("状态版本"), `v${snapshot.version}`, tr("状态版本高于当前程序时拒绝迁移。"))}
        ${settingRow(tr("状态恢复"), snapshot.stateRecovery ? tr("只读恢复") : tr("正常"), snapshot.stateRecovery ?? tr("状态文件已正常读取，可修改。"))}
        ${settingRow(tr("用量数据库"), usageDbLabel(), snapshot.usageDb?.detail ?? tr("未提供用量存储状态。"))}
        ${settingRow(tr("凭据存储"), isDesktop ? tr("系统凭据库") : tr("模拟密钥保存标记"), tr("状态查询不会返回密钥。"))}
        ${settingRow("GitHub Copilot app", tr("供应商仅手动配置"), tr("可检测客户端，不读写私有供应商存储。"))}
      </div>`;
  }

  function usageDbLabel() {
    const db = snapshot.usageDb;
    if (!db) return tr("未知");
    return db.state === "available"
      ? tr("可用（格式 v{0}）", db.schemaVersion)
      : tr("不可用");
  }

  function storageWarningBanner() {
    const warnings = [];
    if (snapshot.deploymentRecovery) warnings.push(snapshot.deploymentRecovery);
    if (snapshot.stateRecovery) {
      warnings.push(
        tr("连接存储处于只读恢复： {0}", snapshot.stateRecovery),
      );
    }
    if (snapshot.usageDb && snapshot.usageDb.state !== "available") {
      warnings.push(tr("用量数据库不可用： {0}", snapshot.usageDb.detail));
    }
    if (!warnings.length) return "";
    return `<div class="security-note">
      <div class="note-icon">⚠</div>
      <div>
        <strong>${tr("存储需要核对")}</strong>
        ${warnings.map((warning) => `<p>${escapeHtml(warning)}</p>`).join("")}
        ${snapshot.deploymentRecovery ? `<button class="button" data-action="preview-recovery">${tr("核对安全恢复")}</button>` : ""}
      </div>
    </div>`;
  }

  function statCard(label, value) {
    return `<div class="stat-card"><span>${escapeHtml(label)}</span><strong>${escapeHtml(value)}</strong></div>`;
  }

  function settingRow(title, value, copy) {
    return `<div class="setting-row"><div><h3>${escapeHtml(title)}</h3><p>${escapeHtml(copy)}</p></div><div class="setting-value" title="${escapeHtml(value)}">${escapeHtml(value)}</div></div>`;
  }

  function clientCard(client, single = false) {
    return workspace.instanceCard(client, snapshot, data, isDesktop, appProviderChoices.get(client.id), single);
  }

  function connectionCard(connection) {
    return window.CopilotBYOKManagerManager.connectionCard(connection, snapshot, isDesktop);
  }

  function emptyConnections() {
    return `
      <div class="empty-state">
        <div class="empty-icon">◇</div>
        <h2>${tr("尚无连接")}</h2>
        <p>${tr("添加供应商端点和模型，发布到支持的客户端。")}</p>
        <button class="button primary" data-action="add-connection">${tr("添加连接")}</button>
      </div>`;
  }

  let modalCleanup = null;
  const dialogs = window.CopilotBYOKManagerUI.modal({ root: modalRoot, background: document.querySelector(".app-shell"), cleanup() {
    modalCleanup?.(); modalCleanup = null; modalRoot.replaceChildren();
  } });
  const providerImport = window.CopilotBYOKManagerProviderImport.create({
    invoke, snapshot: () => snapshot, openModal, closeModal, setBusy: value => dialogs.setBusy(value), refresh,
    done(result) {
      providerView.query = "";
      providerView.selectedId = result.connectionIds?.[0] ?? null;
      setRoute("connections");
      const messages = [];
      if (result.created || result.updated) messages.push(tr("已新增 {0} 个供应商，已补充 {1} 个供应商的模型。", result.created, result.updated));
      if (result.keysImported) messages.push(tr("已在本机保存 {0} 个 API Key。", result.keysImported));
      showToast(messages.join(" "));
    },
  });
  const appSync = window.CopilotBYOKManagerAppSync.create({ invoke,
    setStatus(status) { sectionLoader.invalidate("appSync"); data.appSync = status; delete data.errors.appSync; updateAppSyncSettings(); },
    openModal, closeModal, setBusy: value => dialogs.setBusy(value), refresh,
    onError: error => showToast(error?.message ?? String(error), "error") });
  const providerManagement = window.CopilotBYOKManagerProviderManagement.create({
    invoke, openModal, closeModal, setBusy: value => dialogs.setBusy(value), refresh,
    done: kind => showToast(kind === "edit" ? tr("已更新应用配置。") : tr("已删除应用配置。")),
    editSaved(id) {
      const connection = snapshot.connections.find(item => item.id === id);
      if (connection) openConnectionForm(connection);
    },
    revokeApp: id => appSync.handle("app-sync-revoke", id),
  });
  function openModal({ title, subtitle = "", body, footer = "", wide = false, compact = false, drawer = false, onOpen, onClose }) {
    if (deploymentCleanup?.busy) return;
    if (!dialogs.prepare()) return;
    closeDeployment();
    modalCleanup?.();
    modalCleanup = onClose ?? null;
    modalRoot.innerHTML = `
      <div class="modal-backdrop ${drawer ? "drawer-backdrop" : ""}" role="presentation">
        <section class="modal ${wide ? "wide" : ""} ${compact ? "compact" : ""} ${drawer ? "drawer" : ""}" role="dialog" aria-modal="true" aria-label="${escapeHtml(title)}"${subtitle ? ' aria-describedby="modal-context"' : ""}>
          <header class="modal-header"><div><h2>${escapeHtml(title)}</h2>${subtitle ? `<p id="modal-context">${escapeHtml(subtitle)}</p>` : ""}</div><button class="icon-button" data-modal-close aria-label="${tr("关闭")}">×</button></header>
          <div class="modal-body">${body}</div>
          ${footer ? `<footer class="modal-footer">${footer}</footer>` : ""}
        </section>
      </div>`;
    dialogs.mount();
    // Async handlers belong to this dialog instance, not the permanent root.
    onOpen?.(modalRoot.querySelector('[role="dialog"]'));
  }

  function closeModal(event) {
    return event?.type ? dialogs.requestClose() : dialogs.close();
  }

  async function reportPublication(result) {
    const applied = result.records.filter(item => item.status === "applied").length;
    const skipped = result.records.filter(item => item.status === "skipped").length;
    const failed = result.records.filter(item => item.status === "failed").length;
    closeModal();
    showToast(tr("{0}{1} 个目标配置已写入{2}{3}。", isDesktop ? "" : tr("模拟 · "), applied, skipped ? tr("，{0} 个未自动处理", skipped) : "", failed ? tr("，{0} 个失败", failed) : ""), failed ? "error" : skipped ? "warning" : "success");
    await refresh();
    const heading = content.querySelector("#publication-result-title");
    if (heading) { heading.tabIndex = -1; heading.focus({ preventScroll: true }); heading.scrollIntoView({ block: "nearest" }); }
  }

  function openConnectionForm(connection = null) {
    if (snapshot.stateRecovery || snapshot.deploymentRecovery) {
      showToast(tr("只读恢复期间不能修改连接"), "error");
      return;
    }
    const modelsText = connection?.models
      ?.map((item) => `${item.modelId} | ${item.name}`)
      .join("\n") ?? "";
    const headersText = connection
      ? Object.entries(connection.headers)
          .map(([name, value]) => `${name}: ${value}`)
          .join("\n")
      : "";
    const advanced = connection && (connection.providerKind !== "openai" || connection.protocol !== "chat-completions" || headersText);
    openModal({
      title: connection ? tr("编辑供应商") : tr("添加连接"),
      drawer: true,
      body: `
        <form id="connection-form" class="form-grid" novalidate>
          <input type="hidden" name="id" value="${escapeHtml(connection?.id ?? "")}" />
          <p id="connection-error" class="inline-error full" role="alert" tabindex="-1" hidden></p>
          ${connection ? "" : `<div class="form-field full provider-template">
            <label for="provider-template">${tr("供应商模板")}</label>
            <div class="provider-template-controls"><select id="provider-template" name="providerTemplate" disabled><option value="">${tr("选择模板（可选）")}</option></select><button type="button" class="button ghost small" data-apply-provider-template disabled>${tr("填入模板")}</button></div>
            <small data-provider-template-status role="status"></small>
          </div>`}
          <div class="form-field">
            <label for="connection-name">${tr("名称")}</label>
            <input id="connection-name" name="name" required maxlength="160" value="${escapeHtml(connection?.name ?? "")}" placeholder="${tr("例如：我的供应商")}" />
          </div>
          <div class="form-field protocol-summary">
            <span class="field-label">${tr("接口协议")}</span>
            <div class="protocol-controls"><strong data-current-protocol></strong><button type="button" class="button ghost small" data-edit-protocol>${tr("更改协议")}</button></div>
          </div>
          <div class="form-field full">
            <label for="base-url">${tr("端点地址")}</label>
            <input id="base-url" name="baseUrl" type="url" required aria-describedby="base-url-hint" value="${escapeHtml(connection?.baseUrl ?? "")}" placeholder="https://api.example.com/v1" />
            <small>${tr("使用供应商提供的 API 基址。")}</small>
          </div>
          <div class="form-field full">
            <div class="credential-field-heading"><label for="api-key">${tr("API 密钥")}</label>
            ${connection ? `<label class="checkbox-row"><input name="clearSecret" type="checkbox" /><span>${tr("移除已保存的密钥")}</span></label>` : ""}</div>
            <input id="api-key" name="apiKey" type="password" autocomplete="new-password" placeholder="${connection?.hasSecret ? tr("留空保留已存密钥") : tr("允许匿名的端点可留空")}" />
            <small>${tr("密钥保存在系统凭据库。")}</small>
          </div>
          <div class="form-field full editor-model-section">
            <div class="model-discovery" id="model-discovery">
              <div class="model-discovery-actions"><strong>${tr("模型")}</strong><small data-model-status role="status" aria-live="polite"></small><button type="button" class="button ghost small" data-model-fetch>${tr("获取模型")}</button></div>
              <div data-model-results hidden>
                <input type="search" data-model-search aria-label="${tr("筛选模型")}" placeholder="${tr("按模型名称或 ID 筛选")}" />
                <div class="discovered-models" data-model-list></div>
                <small data-model-selection role="status" aria-live="polite"></small>
              </div>
            </div>
            <div class="manual-model"><input name="manualModelId" data-manual-model-id aria-label="${tr("模型 ID")}" placeholder="${tr("模型 ID")}"><input name="manualModelName" data-manual-model-name aria-label="${tr("显示名称（可选）")}" placeholder="${tr("显示名称（可选）")}"><button class="icon-button bordered" type="button" data-add-manual-model aria-label="${tr("手动添加模型")}">${workspace.icon("plus")}</button></div>
            <p class="inline-error" data-manual-model-error role="alert"></p>
            <div class="editor-models" data-draft-model-list></div>
            <section class="model-capability-panel" data-capability-panel hidden></section>
          </div>
          <details class="provider-routes full" data-provider-routes hidden><summary>${tr("各应用的请求地址")} <small data-provider-route-status role="status"></small></summary><dl data-provider-route-list></dl></details>
          <details class="full model-lines-editor"><summary>${tr("批量编辑模型")}</summary><div class="form-field"><label for="models">${tr("模型")}</label><textarea id="models" name="models" required placeholder="model-id | Display Name">${escapeHtml(modelsText)}</textarea><small>${tr("每行一个模型：")}<code>${tr("上游模型 ID | 显示名称")}</code>${tr("，名称可省略。")}</small></div></details>
          <div class="form-field full"><label for="preferred-model">${tr("首选模型")}</label><select id="preferred-model" name="preferredModel"></select><small>${tr("首选模型仅作推荐，发布后请在客户端选择。")}</small></div>
          <details class="connection-advanced full" ${advanced ? "open" : ""}><summary>${tr("高级选项：供应商类型、接口协议与请求头")}</summary><div class="form-grid">
            <div class="form-field"><label for="provider-kind">${tr("供应商类型")}</label><select id="provider-kind" name="providerKind">${selectOptions(["openai", "azure", "anthropic", "local", "custom"], connection?.providerKind ?? "openai", { openai: tr("OpenAI 兼容"), azure: "Azure OpenAI", anthropic: "Anthropic", local: tr("本地端点"), custom: tr("自定义") })}</select></div>
            <div class="form-field"><label for="protocol">${tr("接口协议")}</label><select id="protocol" name="protocol">${selectOptions(["chat-completions", "responses", "messages"], connection?.protocol ?? "chat-completions", { "chat-completions": "Chat Completions", responses: "Responses", messages: "Messages" })}</select><small>${tr("按供应商文档选择；更改类型不会自动改写协议或端点。")}</small></div>
            <div class="form-field full"><label for="headers">${tr("请求头（可选）")}</label><textarea id="headers" name="headers" placeholder="X-Custom-Header: value&#10;Authorization: Bearer \${apiKey}">${escapeHtml(headersText)}</textarea><small>${tr("每行一个请求头；用")} <code>\${apiKey}</code> ${tr("引用密钥，不填写真实密钥值。")}</small></div>
          </div></details>
        </form>`,
      footer: `<button class="button ghost" data-modal-close>${tr("取消")}</button><button class="button primary" id="save-connection" type="submit" form="connection-form">${tr("保存连接")}</button>`,
      onOpen(root) {
        const protocol = root.querySelector("#protocol");
        const updateProtocol = () => { root.querySelector("[data-current-protocol]").textContent = protocol.selectedOptions[0]?.textContent ?? protocol.value; };
        protocol.addEventListener("change", updateProtocol); updateProtocol();
        root.querySelector("[data-edit-protocol]").addEventListener("click", () => { protocol.closest("details").open = true; protocol.focus(); });
        const preferred = root.querySelector("#preferred-model");
        const modelsField = root.querySelector("#models");
        let modelDraft = null;
        function syncPreferred() {
          const chosen = preferred.value || connection?.models.find(model => model.enabled)?.modelId;
          const lines = modelsField.value.split(/\r?\n/).map(line => line.trim()).filter(Boolean);
          const options = lines.map(line => line.split("|")[0].trim()).filter(id => id && (modelDraft ? modelDraft.isEnabled(id) : connection?.models.find(model => model.modelId === id)?.enabled !== false));
          preferred.replaceChildren();
          for (const id of options) { const option = document.createElement("option"); option.value = id; option.textContent = id; preferred.append(option); }
          if (options.includes(chosen)) preferred.value = chosen;
        }
        modelsField.addEventListener("input", syncPreferred); syncPreferred();
        modelDraft = window.CopilotBYOKManagerProviderEditor.mount(root.querySelector("#connection-form"), connection, syncPreferred, { invoke, native: isDesktop });
        modelDraft.render();
        const discovery = window.ModelDiscovery.mount(root.querySelector("#connection-form"), { invoke, native: Boolean(window.__TAURI__?.core?.invoke), connection });
        const form = root.querySelector("#connection-form"), errorPanel = root.querySelector("#connection-error");
        const templates = window.CopilotBYOKManagerProviderTemplates.mount(form, {
          invoke, native: isDesktop, surfaceName: clients.surfaceName,
          onApplied() { discovery.reset(); modelDraft.resetProbe(); updateProtocol(); },
        });
        modalCleanup = () => { discovery.dispose(); modelDraft.dispose(); templates.dispose(); };
        for (const field of form.querySelectorAll("input, select, textarea")) {
          const hint = field.parentElement.querySelector(":scope > small");
          if (hint && field.id) { hint.id = `${field.id}-hint`; field.setAttribute("aria-describedby", hint.id); }
        }
        function formError(message, field) {
          errorPanel.textContent = tr("连接未保存。{0}", message); errorPanel.hidden = false;
          if (field) {
            field.setAttribute("aria-invalid", "true");
            field.setAttribute("aria-describedby", `${field.getAttribute("aria-describedby") ?? ""} connection-error`.trim());
            const details = field.closest("details"); if (details) details.open = true;
            field.focus();
          } else errorPanel.focus();
        }
        form.addEventListener("input", event => { event.target.removeAttribute("aria-invalid"); });
        let saving = false;
        const saveButton = root.querySelector("#save-connection");
        form.addEventListener("submit", async (event) => {
          event.preventDefault();
          if (saving) return;
          try { modelDraft.commitManual(); } catch (error) { formError(error.message, form.querySelector("[data-manual-model-id]")); return; }
          if (!form.checkValidity()) { formError(tr("请填写必填项，并检查端点地址格式。"), form.querySelector(":invalid")); return; }
          const data = new FormData(form);
          saving = true;
          saveButton.disabled = true;
          saveButton.textContent = tr("保存中…");
          dialogs.setBusy(true);
          errorPanel.hidden = true;
          try {
            const recommended = String(data.get("preferredModel") ?? ""); data.set("preferredModel", "");
            const input = parseConnectionForm(data, connection);
            input.models = window.ModelDiscovery.preferModels(modelDraft.apply(input.models), recommended);
            const saved = await invoke("upsert_connection", { input });
            providerView.selectedId = saved.id; providerView.query = "";
            if (form.isConnected) closeModal();
            await refresh();
            const affected = snapshot ? clients.affectedTargets(saved.id, snapshot) : [];
            showToast(affected.length ? tr("供应商已保存。{0} 个应用实例待复核。", affected.length) : tr("供应商已保存。"));
          } catch (error) {
            if (form.isConnected) dialogs.setBusy(false);
            const field = ["name", "baseUrl", "models", "headers", "preferredModel"].includes(error?.field) ? form.elements.namedItem(error.field) : null;
            if (form.isConnected) formError(error?.message ?? String(error), field);
          } finally {
            saving = false;
            if (saveButton.isConnected) { dialogs.setBusy(false); saveButton.disabled = false; saveButton.textContent = tr("保存连接"); }
          }
        });
      },
    });
  }

  function selectOptions(values, selected, labels = {}) {
    return values
      .map(
        (value) => `<option value="${escapeHtml(value)}" ${value === selected ? "selected" : ""}>${escapeHtml(labels[value] ?? value)}</option>`,
      )
      .join("");
  }

  function parseConnectionForm(data, existing) {
    function invalid(message, field) { const error = new Error(message); error.field = field; throw error; }
    if (!String(data.get("name") ?? "").trim()) invalid(tr("请填写连接名称。"), "name");
    if (new TextEncoder().encode(String(data.get("name") ?? "")).length > 160) invalid(tr("名称过长，请缩短后重试。"), "name");
    const modelLines = String(data.get("models") ?? "")
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter(Boolean);
    if (!modelLines.length) invalid(tr("请至少添加一个模型。"), "models");
    const existingByModelId = Object.fromEntries(
      (existing?.models ?? []).map((item) => [item.modelId, item]),
    );
    let models = modelLines.map((line) => {
      const [rawId, ...nameParts] = line.split("|");
      const modelId = rawId.trim();
      if (!modelId) invalid(tr("模型行须包含模型 ID。"), "models");
      const name = nameParts.join("|").trim() || modelId;
      return {
        id: existingByModelId[modelId]?.id ?? crypto.randomUUID(),
        modelId,
        name,
        enabled: existingByModelId[modelId]?.enabled ?? true,
        capabilities: existingByModelId[modelId]?.capabilities ?? {
          toolCalling: null,
          vision: null,
          reasoning: null,
          contextWindow: null,
          maxOutputTokens: null,
        },
      };
    });
    try { models = window.ModelDiscovery.preferModels(models, String(data.get("preferredModel") ?? "")); }
    catch (error) { invalid(error.message, "preferredModel"); }
    let headers;
    try { headers = window.ModelDiscovery.parseHeaders(String(data.get("headers") ?? "")); }
    catch (error) { invalid(error.message, "headers"); }
    const id = String(data.get("id") ?? "").trim();
    return {
      id: id || null,
      name: String(data.get("name") ?? ""),
      baseUrl: String(data.get("baseUrl") ?? ""),
      providerKind: String(data.get("providerKind") ?? "openai"),
      protocol: String(data.get("protocol") ?? "chat-completions"),
      headers,
      models,
      apiKey: String(data.get("apiKey") ?? "") || null,
      clearSecret: data.get("clearSecret") === "on",
    };
  }

  function openDeleteConfirmation(connection) {
    if (snapshot.stateRecovery || snapshot.deploymentRecovery) {
      showToast(tr("只读恢复期间不能修改连接"), "error");
      return;
    }
    openModal({
      title: tr("移除连接"),
      body: `<p class="muted" style="line-height:1.7">${tr("移除")} <strong style="color:var(--text)">${escapeHtml(connection.name)}</strong>${tr("？撤销并删除仅移除有本软件受管证明的配置；仅停止管理会保留客户端配置及其中的密钥。")}</p><div id="delete-preview" role="status"></div>`,
      footer: `<button class="button ghost" data-modal-close>${tr("取消")}</button><button class="button ghost" id="confirm-delete">${tr("仅停止管理…")}</button><button class="button danger" id="revoke-delete">${tr("预览撤销并删除")}</button>`,
      onOpen(root) {
        root.querySelectorAll("[data-modal-close]").forEach((button) =>
          button.addEventListener("click", closeModal),
        );
        let plan = null;
        let busy = false;
        const detach = root.querySelector("#confirm-delete");
        const revoke = root.querySelector("#revoke-delete");
        const preview = root.querySelector("#delete-preview");
        detach.addEventListener("click", async () => {
          if (busy) return;
          if (detach.textContent !== tr("确认停止管理")) {
            plan = null;
            preview.textContent = tr("客户端配置及其中已写入的密钥将保留。本软件删除受管证明、发布记录和专用凭据；确认后需自行管理。");
            detach.textContent = tr("确认停止管理");
            revoke.textContent = tr("预览撤销并删除");
            return;
          }
          busy = true; detach.disabled = true; revoke.disabled = true;
          dialogs.setBusy(true);
          try {
            const result = await invoke("delete_connection", { connectionId: connection.id });
            if (root.isConnected) closeModal();
            showToast(result?.credentialCleanupWarning ?? tr("已停止管理，客户端配置保留"), result?.credentialCleanupWarning ? "warning" : "success");
            await refresh();
          } catch (error) {
            showToast(error?.message ?? String(error), "error");
          } finally { busy = false; if (root.isConnected) { dialogs.setBusy(false); detach.disabled = false; revoke.disabled = false; } }
        });
        revoke.addEventListener("click", async () => {
          if (busy) return;
          busy = true; detach.disabled = true; revoke.disabled = true;
          dialogs.setBusy(true);
          detach.textContent = tr("仅停止管理…");
          try {
            if (!plan) {
              plan = await invoke("preview_revoke_and_delete", { connectionId: connection.id });
              preview.innerHTML = `<p>${plan.operations.length ? tr("已核验的受管目标：") : tr("没有受管目标记录，不删除客户端文件。")}</p><ul>${plan.operations.map((op) => `<li>${escapeHtml(op.title)} · ${escapeHtml(op.targetId)}</li>`).join("")}</ul>${window.CopilotBYOKManagerAppSync.removalReview(plan)}<p>${tr("受管配置与连接一并删除。外部修改会使预览失效；凭据清理失败单独报告。")}</p>`;
              revoke.textContent = tr("确认撤销并删除");
              root.querySelector("[data-app-models-resolved]")?.addEventListener("change", event => { revoke.disabled = !event.target.checked; });
            } else {
              const resolved = root.querySelector("[data-app-models-resolved]")?.checked === true;
              if (plan.appModelRemovals?.length && !resolved) return;
              const planId = plan.id;
              plan = null; // An uncertain or failed apply must never be replayed.
              const result = await invoke("apply_deployment_plan", { planId, confirmed: true, appModelReferencesResolved: resolved });
              if (!result.connectionDeleted) throw new Error(tr("撤销未完成，连接已保留。请查看活动记录或恢复状态。"));
              if (root.isConnected) closeModal();
              showToast(result.credentialCleanupWarning ?? tr("受管配置已撤销，连接已删除"), result.credentialCleanupWarning ? "warning" : "success");
              await refresh();
            }
          } catch (error) {
            plan = null;
            revoke.textContent = tr("预览撤销并删除");
            preview.textContent = error?.message ?? String(error);
            showToast(error?.message ?? String(error), "error");
          } finally { busy = false; if (root.isConnected) { dialogs.setBusy(false); detach.disabled = false; revoke.disabled = Boolean(plan?.appModelRemovals?.length && !root.querySelector("[data-app-models-resolved]")?.checked); } }
        });
      },
    });
  }

  function openDeployment(connection, selectedIds = null, autoPublish = false, mode = "publish") {
    if (deploymentCleanup?.busy || dialogs.busy) return;
    if (snapshot.stateRecovery || snapshot.deploymentRecovery) {
      showToast(tr("只读恢复期间不能发布。"), "error");
      return;
    }
    if (connection?.enabled === false) { showToast(tr("请先启用连接再发布。"), "error"); return; }
    const providers = snapshot.connections.filter(c => c.enabled !== false);
    connection ??= providers.find(c => c.id === providerView.selectedId) ?? providers[0];
    if (!connection) { openConnectionForm(); return; }
    const initialId = connection.id;
    let subtitle = "";
    if (mode !== "publish") {
      const reviewCount = mode === "retry" ? selectedIds.length : clients.affectedTargets(connection.id, snapshot).length;
      subtitle = reviewCount === 1 ? tr("{0} · 1 个实例待复核", connection.name) : tr("{0} · {1} 个实例待复核", connection.name, reviewCount);
    }
    openModal({ title: mode === "publish" ? tr("发布配置") : tr("复核并更新"), subtitle, body: `${mode === "publish" ? `<div class="form-field publication-provider"><label for="publication-provider">${tr("供应商")}</label><select id="publication-provider" data-publication-provider>${providers.map(c => `<option value="${escapeHtml(c.id)}" ${c.id === initialId ? "selected" : ""}>${escapeHtml(c.name)} · ${tr("{0} 个模型", c.models.filter(m => m.enabled).length)}</option>`).join("")}</select></div>` : ""}<div data-deployment-host></div>`, onOpen(root) {
      publicationDialog = true;
      const picker = root.querySelector("[data-publication-provider]"), host = root.querySelector("[data-deployment-host]");
      function mountProvider(provider, targetIds = selectedIds, publishImmediately = false) {
        closeDeployment();
        const targets = mode === "retry" ? snapshot.clients.filter(client => targetIds.includes(client.id)) : workspace.groups(snapshot).flatMap(group => group.members);
        deploymentCleanup = window.CopilotBYOKManagerInlineDeployment.mount({
          container: host, connection: provider,
          targets: targets.map(client => ({
            ...clients.publicationTarget(client, snapshot, data),
            syncSource: clients.syncSource(client, snapshot, provider.id),
            configurationState: clients.configurationState(client, snapshot, data),
            manualApp: client.kind === "github-copilot-app" && !(data.appSync?.enabled ?? client.supportsWrite),
          })),
          selectedIds: targetIds, invoke, native: isDesktop, autoPublish: publishImmediately, mode,
          onClose: () => closeModal(), onError: () => {}, onBusyChange: setDeploymentBusy,
          onApplied: reportPublication,
        });
      }
      modalCleanup = () => { closeDeployment(); publicationDialog = false; };
      picker?.addEventListener("change", () => {
        const selected = providers.find(c => c.id === picker.value);
        if (selected && !deploymentCleanup?.busy) {
          const targetIds = Array.from(host.querySelectorAll('[name="deployment-target"]:checked'), input => input.value);
          mountProvider(selected, targetIds);
        }
      });
      mountProvider(connection, selectedIds, autoPublish);
    },
    });
  }


  function openAccountConfirmation() {
    if (!isDesktop || !data.setup) return;
    const evidenceFingerprint = data.setup.evidenceFingerprint;
    openModal({ title: tr("记录已核对的账号"), body: `
      <p>${tr("这会保存你的人工核对记录，不会登录或切换任何应用的账号。未核对时可以关闭，供应商发布不受影响。")}</p>
      <label class="setup-select">${tr("GitHub 用户名")}<input id="confirmed-login" maxlength="39" value="${escapeHtml(data.setup.target?.login ?? "")}" placeholder="${tr("github.com 用户名")}" /></label>
      <p class="muted">${tr("通过 GitHub 公开用户接口解析账号 ID，不需要账单授权。")}</p>
      <label class="account-confirmation"><input type="checkbox" id="confirm-all-accounts" /><span>${tr("我已逐个核对所有列出的客户端，包括每个检测到的 JetBrains IDE 配置，均显示同一个 github.com 账号。")}</span></label>`,
      footer: `<button class="button ghost" data-modal-close>${tr("取消")}</button><button class="button primary" id="save-account-confirmation" disabled>${tr("保存我的确认")}</button>`,
      onOpen(root) {
        const button = root.querySelector("#save-account-confirmation");
        root.querySelector("#confirm-all-accounts").addEventListener("change", (e) => { button.disabled = !e.target.checked; });
        button.addEventListener("click", async () => {
          button.disabled = true;
          dialogs.setBusy(true);
          try { await invoke("confirm_account_alignment", { login: root.querySelector("#confirmed-login").value.trim(), evidenceFingerprint, confirmed: true }); if (root.isConnected) closeModal(); await refresh(); }
          catch (error) { showToast(error?.message ?? String(error), "error"); button.disabled = false; }
          finally { if (root.isConnected) dialogs.setBusy(false); }
        });
      },
    });
  }
  function openManualSetup(connectionId = null) {
    const connection = connectionId ? snapshot.connections.find(item => item.id === connectionId) : window.CopilotBYOKManagerSetup.derive(snapshot, data, isDesktop).selected;
    if (connectionId && !connection) { showToast(tr("该连接已移除，请重新选择连接。"), "warning"); return; }
    if (!connection) { openConnectionForm(); return; }
    openModal({ title: tr("{0} · 配置指引", clients.surfaceName("github-copilot-app")), body: `
      <p class="manager-meta">${escapeHtml(window.CopilotBYOKManagerManager.policy("github-copilot-app"))}</p>
      <ol class="manual-steps"><li>${tr("在 Copilot App 中打开")} <strong>Model providers</strong> ${tr("设置。")}</li>
      <li>${tr("添加")} <strong>${escapeHtml(connection.name)}</strong>${tr("，端点")} <code>${escapeHtml(connection.baseUrl)}</code>${tr("，推荐模型")} <code>${escapeHtml(connection.models.find((m) => m.enabled)?.modelId ?? tr("未配置"))}</code>${tr("。如需密钥，请在 App 内输入。")}</li>
      <li>${tr("在 App 内选择供应商和模型，并验证请求。")}</li></ol><p>${tr("完成 App 内配置后，保存你的确认。")}</p><p data-manual-status role="status">${isDesktop ? tr("读取确认记录…") : tr("浏览器试用，不保存手动确认。")}</p>`,
      footer: `<button class="button ghost" data-modal-close>${tr("关闭")}</button><button class="button primary" id="confirm-manual" disabled>${tr("我已完成手动配置")}</button>`,
      onOpen(root) {
        const button = root.querySelector("#confirm-manual"), status = root.querySelector("[data-manual-status]");
        let expectedRevision = null;
        if (isDesktop && !snapshot.stateRecovery && !snapshot.deploymentRecovery) void invoke("get_manual_provider_status").then(records => {
          if (!root.isConnected) return;
          const record = records.find(value => value.connectionId === connection.id);
          if (!record || record.providerUpdatedAt !== connection.updatedAt) throw new Error(tr("供应商已变化，请关闭后刷新。"));
          expectedRevision = record.revision;
          status.textContent = record.state === "userConfirmed" ? tr("已记录你的确认，可在应用页查看。") : record.state === "configurationChanged" ? tr("供应商已修改，请在 App 中更新后重新确认。") : tr("确认将关联到当前供应商配置。");
          button.disabled = false;
        }).catch(() => { if (root.isConnected) status.textContent = tr("确认记录无法读取，请关闭后刷新重试。"); });
        button.addEventListener("click", async () => {
          if (!expectedRevision || button.disabled) return;
          button.disabled = true; dialogs.setBusy(true);
          try {
            await invoke("confirm_manual_provider", { connectionId: connection.id, expectedRevision, confirmed: true });
            if (root.isConnected) closeModal();
            showToast(tr("已记录 {0} 的手动配置确认。", connection.name));
            await refresh();
          } catch (error) {
            if (root.isConnected) { status.textContent = tr("确认未保存，请关闭后刷新重试。"); status.setAttribute("role", "alert"); }
            showToast(error?.message ?? String(error), "error");
          } finally { if (root.isConnected) dialogs.setBusy(false); }
        });
      },
    });
  }
  async function openJetBrainsGuide(targetId, providerId) {
    const target = snapshot.clients.find(c => c.id === targetId && c.kind === "jetbrains-copilot");
    if (!target) return;
    const connection = providerId ? snapshot.connections.find(item => item.id === providerId) : window.CopilotBYOKManagerSetup.derive(snapshot, data, isDesktop).selected;
    let operation = null;
    if (isDesktop && connection && !snapshot.stateRecovery && !snapshot.deploymentRecovery) {
      try {
        const guide = await invoke("get_jetbrains_setup_guide", { connectionId: connection.id, targetId: target.id });
        if (guide.targetId === target.id) operation = guide;
      } catch (error) { showToast(error?.message ?? String(error), "error"); }
    }
    if (dialogs.active) return;
    openModal({ title: tr("{0} · 配置指引", clients.name(target)), wide: true,
      body: window.CopilotBYOKManagerJetBrains.guide(connection, target, operation),
      footer: `<button class="button ghost" data-modal-close>${tr("关闭")}</button>${operation?.supported ? `<button class="button primary" id="jetbrains-preview-deployment">${tr("预览自动 BYOK")}</button>` : ""}`,
      onOpen(root) { root.querySelector("#jetbrains-preview-deployment")?.addEventListener("click", () => openDeployment(connection, [target.id])); }
    });
  }
  function openClientGuide(targetId, providerId) {
    const target = snapshot.clients.find(client => client.id === targetId);
    if (!target) return;
    if (target.environment) {
      const guidance = target.environment.kind === "remoteSsh" ? tr("在远端客户端中核对配置并手动发布。VS Code 远程窗口的自定义模型使用本机配置文件。")
        : target.kind === "vs-code-copilot" ? tr("在 VS Code 桌面端选择对应的本机配置文件发布。")
        : tr("请确认发行版已运行、工具版本可识别，并核对配置文件的访问权限。");
      openModal({ title: clients.name(target), compact: true, body: `<p>${guidance}</p>`, footer: `<button class="button ghost" data-modal-close>${tr("关闭")}</button>` });
      return;
    }
    if (target.kind === "jetbrains-copilot") {
      void openJetBrainsGuide(targetId, providerId).catch(error => showToast(error?.message ?? String(error), "error"));
      return;
    }
    if (target.kind === "github-copilot-app" && (providerId || snapshot.connections.some(connection => connection.enabled !== false))) {
      openManualSetup(providerId || null);
      return;
    }
    const title = tr("{0} · 配置指引", clients.name(target));
    const detail = target.kind === "github-copilot-app"
      ? tr("在 Copilot App 中手动添加供应商")
      : target.diagnostic ?? target.detail;
    openModal({ title, compact: true, body: `<p>${escapeHtml(detail)}</p>`, footer: `<button class="button ghost" data-modal-close>${tr("关闭")}</button>` });
  }
  async function openRecovery(action = "restore") {
    if (!isDesktop) return;
    try {
      const plan = await invoke("preview_deployment_recovery", { action });
      const keepCurrent = plan.action === "keepCurrent";
      const blocked = !keepCurrent && !plan.view.committed && (plan.view.conflictCount > 0 || plan.view.unknownResourceCount > 0 || plan.view.unreadableResourceCount > 0);
      openModal({
        title: keepCurrent ? tr("核对保留现有文件") : tr("核对中断后的恢复"),
        body: keepCurrent
          ? `<p>${tr("保留全部 {0} 个记录中的资源，移除待恢复日志并解除发布写入阻塞。", plan.view.resourceCount)}</p><p><strong>${tr("此操作后，本软件将无法回滚尚未完成的变更。")}</strong> ${tr("再次发布前请核对客户端配置。")}</p><label><input id="confirm-recovery" type="checkbox" style="width:auto" />${tr("我确认保留现有文件，并丢弃待恢复的回滚数据。")}</label>`
          : `<p>${tr("记录了 {0} 个物理资源：{1} 个被外部修改，{2} 个无法定位，{3} 个无法安全读取。", plan.view.resourceCount, plan.view.conflictCount, plan.view.unknownResourceCount ?? 0, plan.view.unreadableResourceCount ?? 0)}</p><p>${plan.view.committed ? tr("审计已提交，仅清理完成的日志。") : blocked ? tr("自动恢复已阻塞。处理受影响目标后重新预览，或另行核对保留现有文件。") : tr("仅恢复没有外部改动的受管写入；再次发生外部改动时保留日志并停止恢复。")}</p><label><input id="confirm-recovery" type="checkbox" style="width:auto" ${blocked ? "disabled" : ""} />${tr("我已核对并同意执行此恢复操作。")}</label>`,
        footer: `<button class="button ghost" data-modal-close>${tr("取消")}</button>${!keepCurrent && !plan.view.committed ? `<button class="button ghost" id="review-keep-current">${tr("核对保留现有文件…")}</button>` : ""}<button class="button primary" id="apply-recovery" disabled>${keepCurrent ? tr("保留文件并结束恢复") : tr("恢复")}</button>`,
        onOpen(root) {
          const button = root.querySelector("#apply-recovery");
          root.querySelector("#confirm-recovery").addEventListener("change", (event) => { button.disabled = blocked || !event.target.checked; });
          root.querySelector("#review-keep-current")?.addEventListener("click", async (event) => {
            event.target.disabled = true;
            await openRecovery("keepCurrent");
          });
          button.addEventListener("click", async () => {
            button.disabled = true;
            dialogs.setBusy(true);
            try {
              await invoke("apply_deployment_recovery", { planId: plan.id, confirmed: true });
              closeModal();
              showToast(keepCurrent ? tr("现有文件已保留，再次发布前请核对客户端") : tr("恢复已完成，请核对原审计记录"));
              await refresh();
            } catch (error) {
              closeModal();
              showToast(tr("{0} 重试前请重新预览。", error?.message ?? error), "error");
              await refresh();
            }
            finally { if (root.isConnected) dialogs.setBusy(false); }
          });
        },
      });
    } catch (error) { showToast(error?.message ?? String(error), "error"); }
  }


  async function toggleConnection(connection, button) {
    if (snapshot.stateRecovery || snapshot.deploymentRecovery || deploymentCleanup?.busy) return;
    closeDeployment(); button.disabled = true;
    try {
      await invoke("set_connection_enabled", { connectionId: connection.id, enabled: connection.enabled === false });
      showToast(connection.enabled === false ? tr("连接已启用，尚未重新发布。") : tr("连接已停用，客户端配置仍保留。"));
      await refresh();
    } catch (error) { showToast(error?.message ?? String(error), "error"); }
    finally { if (button.isConnected) button.disabled = false; }
  }

  async function testConnection(connection, button) {
    if (!isDesktop || snapshot.stateRecovery || snapshot.deploymentRecovery) return;
    const status = button.closest("[data-connection-id]").querySelector("[data-probe-id]");
    button.disabled = true; status.textContent = tr("测试模型目录接口…");
    try {
      const result = await window.ModelDiscovery.testConnection(invoke, connection);
      if (status.isConnected) { status.textContent = result.detail; status.dataset.status = result.status; }
    } finally { if (button.isConnected) button.disabled = false; }
  }

  document.querySelector("#primary-nav").addEventListener("click", (event) => {
    const button = event.target.closest("[data-route]");
    if (button) setRoute(button.dataset.route);
  });

  content.addEventListener("click", (event) => {
    const help = event.target.closest("[data-help-link]");
    if (help && isDesktop) {
      event.preventDefault();
      const url = Object.hasOwn(helpUrls, help.dataset.helpLink) ? helpUrls[help.dataset.helpLink] : null;
      if (url) void invokeNative("plugin:opener|open_url", { url, with: null }).catch(error => showToast(error?.message ?? String(error), "error"));
      return;
    }
    const action = event.target.closest("[data-action]");
    if (!action || action.disabled || deploymentCleanup?.busy) return;
    if (action.dataset.action === "import-providers" || action.dataset.action === "import-family" || action.dataset.action === "import-instance") {
      if (dialogs.active) return;
      if (action.dataset.action === "import-providers") {
        if (workspace.canExtract(snapshot, data, isDesktop)) providerImport.open();
      } else if (action.dataset.action === "import-family") {
        const group = workspace.groups(snapshot).find(g => g.id === action.dataset.id);
        if (group && workspace.canExtract(snapshot, data, isDesktop, group.members)) {
          providerImport.open(group.members.filter(c => c.detected).map(c => c.id), tr("从 {0} 提取供应商", group.name));
        }
      } else {
        const client = snapshot.clients.find(c => c.id === action.dataset.id);
        if (client && workspace.canExtract(snapshot, data, isDesktop, [client])) {
          providerImport.open([client.id], tr("从 {0} 提取供应商", window.CopilotBYOKManagerClients.name(client)));
        }
      }
      return;
    }
    if (appSync.handle(action.dataset.action, action.dataset.id)) return;
    const connection = snapshot?.connections.find((item) => item.id === action.dataset.id);
    switch (action.dataset.action) {
      case "check-manager-update":
        void managerUpdates?.check();
        break;
      case "toggle-manager-update":
        void managerUpdates?.toggle(action.dataset.preference);
        break;
      case "apply-manager-update":
        managerUpdates?.install();
        break;
      case "open-manager-release": {
        const url = window.CopilotBYOKManagerCore.managerReleaseUrl(data.managerUpdate);
        if (isDesktop && url) void invokeNative("plugin:opener|open_url", { url, with: null }).catch(error => showToast(error?.message ?? String(error), "error"));
        break;
      }
      case "publish-family": {
        const group = workspace.groups(snapshot).find(group => group.id === action.dataset.id);
        if (group) {
          const missing = group.members.flatMap(client => clients.configurationState(client, snapshot, data).state === "recordOnly"
            ? clients.configuration(client, snapshot).sources.filter(source => source.notObserved).map(source => source.connectionId) : []);
          const previous = snapshot.connections.find(provider => provider.enabled !== false && missing.includes(provider.id));
          openDeployment(previous, group.members.map(client => client.id));
        }
        break;
      }
      case "toggle-app-group": {
        const id = action.dataset.id, element = action.closest("[data-app-group]");
        const open = !expandedAppGroups.has(id);
        if (open) expandedAppGroups.add(id); else expandedAppGroups.delete(id);
        element.classList.toggle("expanded", open); element.querySelector(".app-group-instances").hidden = !open;
        action.setAttribute("aria-expanded", String(open));
        break;
      }
      case "open-app-group": {
        expandedAppGroups.add(action.dataset.id);
        if (setRoute("clients")) [...content.querySelectorAll("[data-app-group]")].find(element => element.dataset.appGroup === action.dataset.id)?.scrollIntoView({ block: "nearest" });
        break;
      }
      case "open-provider": providerView.query = ""; providerView.selectedId = action.dataset.id; setRoute("connections"); break;
      case "select-provider": providerView.selectedId = action.dataset.id; updateProviderView(); break;
      case "manage-app-sync":
        openModal({ title: tr("实验性自动同步"), compact: true, body: window.CopilotBYOKManagerAppSync.settings(data.appSync, snapshot, isDesktop), footer: `<button class="button ghost" data-modal-close>${tr("关闭")}</button>` });
        break;
      case "set-theme": {
        const result = window.CopilotBYOKManagerAppearance.set(action.dataset.value);
        content.querySelectorAll("[data-theme-value]").forEach(button => { const active = button.dataset.value === action.dataset.value; button.classList.toggle("active", active); button.setAttribute("aria-pressed", String(active)); });
        if (!result.persisted) showToast(tr("外观偏好无法保存，本次选择仍然有效。"), "warning");
        break;
      }
      case "show-installation": {
        const details = content.querySelector("#installation-details");
        installationExpanded = true; details.open = true;
        details.scrollIntoView({ block: "start" });
        void loadEnvironment();
        break;
      }
      case "register-cli-directory":
      case "register-dev-container":
        if (!isDesktop || dialogs.active) break;
        action.disabled = true;
        void invokeNative(action.dataset.action === "register-cli-directory" ? "register_cli_directory" : "register_dev_container").then(async added => {
          if (added) await refresh();
        }).catch(() => showToast(tr("无法登记该配置目录，请核对访问权限后重试。"), "error"))
          .finally(() => { if (action.isConnected) action.disabled = false; });
        break;
      case "register-ssh-target":
        if (!isDesktop || dialogs.active) break;
        openModal({
          title: tr("登记 SSH 目标"), compact: true,
          body: `<form id="ssh-target-form"><label for="ssh-alias">${tr("SSH 主机别名")}</label><input id="ssh-alias" name="alias" required maxlength="80" pattern="[A-Za-z0-9][A-Za-z0-9._\\-]*"></form>`,
          footer: `<button class="button primary" form="ssh-target-form" type="submit">${tr("保存")}</button>`,
          onOpen(root) {
            root.querySelector("form").addEventListener("submit", async event => {
              event.preventDefault();
              if (dialogs.busy) return;
              dialogs.setBusy(true);
              try {
                await invokeNative("register_remote_ssh", { alias: event.target.elements.alias.value });
                closeModal();
                await refresh();
              } catch {
                showToast(tr("无法登记 SSH 目标，请核对主机别名。"), "error");
              } finally {
                dialogs.setBusy(false);
              }
            });
          },
        });
        break;
      case "reload-accounts": void loadAccounts(); break;
      case "export-config-bundle": configTransfer.writeBundle(); break;
      case "import-config-bundle": configTransfer.readBundle(); break;
      case "view-planned-features":
        openModal({ title: tr("未推出功能记录"), body: window.CopilotBYOKManagerCore.planned(), footer: `<button class="button ghost" data-modal-close>${tr("关闭")}</button>` });
        break;
      case "setup-install":
        window.CopilotBYOKManagerInstaller.preview((data.components ?? []).filter((c) => ["missing", "broken"].includes(c.status)).map((c) => c.id)); break;
      case "setup-signin": window.CopilotBYOKManagerAccount.preview(action.dataset.surface ? [action.dataset.surface] : undefined); break;
      case "setup-accounts": openAccountConfirmation(); break;
      case "setup-deploy": {
        const selected = window.CopilotBYOKManagerSetup.derive(snapshot, data, isDesktop).selected;
        if (selected) openDeployment(selected); else openConnectionForm(); break;
      }
      case "setup-manual": openManualSetup(action.dataset.id); break;
      case "jump-connections": {
        if (!setRoute("connections")) break;
        const target = content.querySelector('[data-action="deploy-connection"]') ?? addConnectionButton;
        if (target) { target.focus({ preventScroll: true }); target.scrollIntoView({ block: "center" }); } break;
      }
      case "view-publication-history": {
        if (!setRoute("clients")) break;
        const history = content.querySelector("#publication-history");
        history.open = true;
        history.querySelector("summary").focus({ preventScroll: true });
        history.scrollIntoView({ block: "start" });
        break;
      }
      case "deploy-client": {
        const client = snapshot.clients.find(client => client.id === action.dataset.clientId);
        const selected = snapshot.connections.find(connection => connection.id === action.closest(".client-card").querySelector(".app-provider-select").value);
        if (!selected || !client) break;
        appProviderChoices.set(client.id, selected.id);
        const target = clients.publicationTarget(client, snapshot, data);
        if (target.supportsWrite) openDeployment(selected, [client.id], true);
        else if (target.kind === "github-copilot-app") openManualSetup(selected.id);
        break;
      }
      case "manage-existing-providers": {
        const client = snapshot.clients.find(item => item.id === action.dataset.id);
        if (dialogs.active || !workspace.canManageExisting(client, snapshot, data, isDesktop)) break;
        const names = window.CopilotBYOKManagerClients;
        if (client.kind === "github-copilot-app") {
          const sources = names.sources(client, snapshot);
          const owned = new Set(data.appSync?.ownedConnectionIds ?? []);
          const selected = new Set(data.appSync?.selectedConnectionIds ?? []);
          const catalog = names.configuration(client, snapshot);
          const canChangeRows = !catalog?.writeBlocker && catalog?.issue !== "unsafePermissions";
          const canSync = canChangeRows && names.publicationTarget(client, snapshot, data).supportsWrite;
          const catalogAvailable = catalog?.state === "available";
          const entries = sources.map(source => {
            const id = source.connectionId;
            const bound = id != null && (owned.has(id) || snapshot.connections.some(connection => connection.id === id));
            const manualDeletionId = !bound && data.appSync?.enabled && canSync ? source.manualDeletionId : null;
            return { id, name: names.sourceName(source, snapshot), modelCount: source.modelCount, editable: bound && canSync && selected.has(id), deletable: (bound && canChangeRows) || Boolean(manualDeletionId), manualDeletionId };
          });
          for (const id of owned) {
            const connection = snapshot.connections.find(item => item.id === id);
            if (connection && !entries.some(entry => entry.id === id)) {
              entries.push({ id, name: connection.name, syncRecordOnly: catalogAvailable, editable: !catalogAvailable && canSync && selected.has(id), deletable: canChangeRows });
            }
          }
          providerManagement.openApp(names.name(client), entries);
        } else providerManagement.open(client.id, names.name(client));
        break;
      }
      case "client-guide": openClientGuide(action.dataset.id, action.dataset.providerId); break;
      case "jetbrains-guide": openJetBrainsGuide(action.dataset.id).catch(error => showToast(error?.message ?? String(error), "error")); break;
      case "preview-recovery": openRecovery(); break;
      case "add-connection":
        openConnectionForm();
        break;
      case "edit-connection":
        if (connection) openConnectionForm(connection);
        break;
      case "deploy-connection":
        if (connection) openDeployment(connection);
        break;
      case "review-provider-updates":
        if (connection) openDeployment(connection, null, false, "update");
        break;
      case "retry-publication": {
        if (!connection || dialogs.active) break;
        const currentRetryIds = () => window.CopilotBYOKManagerManager.retryTargets(snapshot, action.dataset.planId, connection.id)
          .filter(id => !action.dataset.clientId || action.dataset.clientId === id);
        if (currentRetryIds().length) void refresh().then(() => {
          const ids = currentRetryIds();
          const saved = snapshot.connections.find(item => item.id === connection.id);
          if (dialogs.active || !saved) return;
          if (snapshot.clients.some(client => client.detected && ids.includes(client.id))) openDeployment(saved, ids, false, "retry");
          else showToast(tr("尚未检测到要重试的目标。"), "warning");
        });
        break;
      }
      case "toggle-connection":
        if (connection) void toggleConnection(connection, action);
        break;
      case "test-connection":
        if (connection) void testConnection(connection, action);
        break;
      case "delete-connection":
        if (connection) openDeleteConfirmation(connection);
        break;
      case "route":
        if (action.dataset.clientId) {
          const client = snapshot.clients.find(client => client.id === action.dataset.clientId);
          if (client) expandedAppGroups.add(workspace.family(client));
        }
        if (setRoute(action.dataset.route) && action.dataset.clientId) {
          const target = [...content.querySelectorAll(".client-card[data-client-id]")].find(card => card.dataset.clientId === action.dataset.clientId);
          if (target) { target.focus({ preventScroll: true }); target.scrollIntoView({ block: "start" }); }
        }
        break;
      case "refresh":
        refresh();
        break;
    }
  });

  importProvidersButton.addEventListener("click", () => {
    if (!importProvidersButton.disabled && !dialogs.active && !deploymentCleanup?.busy && workspace.canExtract(snapshot, data, isDesktop)) providerImport.open();
  });
  addConnectionButton.addEventListener("click", () => openConnectionForm());
  const deploymentPresets = window.CopilotBYOKManagerDeploymentPresets.create({
    invoke, openModal, closeModal, setBusy: value => dialogs.setBusy(value),
    snapshot: () => snapshot, reportPublication,
  });
  deploymentPresetsButton.addEventListener("click", deploymentPresets.open);
  const configTransfer = window.CopilotBYOKManagerConfigTransfer.create({
    invoke, openModal, closeModal, setBusy: value => dialogs.setBusy(value),
    snapshot: () => snapshot, refresh,
  });
  overviewPublishButton.addEventListener("click", () => {
    openDeployment();
  });
  function updateProviderView() {
    const focus = window.CopilotBYOKManagerUI.capture(content);
    const matches = workspace.filtered(snapshot, providerView.query);
    if (!matches.some(c => c.id === providerView.selectedId)) providerView.selectedId = matches[0]?.id ?? null;
    content.querySelector("[data-provider-list]").innerHTML = workspace.providerList(snapshot, providerView.query, providerView.selectedId);
    content.querySelector("[data-provider-detail]").innerHTML = workspace.providerDetail(matches.find(c => c.id === providerView.selectedId), snapshot, data, isDesktop);
    window.CopilotBYOKManagerUI.restore(content, focus);
  }
  content.addEventListener("input", event => {
    if (event.target.id === "provider-search") { providerView.query = event.target.value; updateProviderView(); }
  });
  modalRoot.addEventListener("click", event => {
    const action = event.target.closest("[data-action]");
    if (action && !action.disabled && !dialogs.busy) appSync.handle(action.dataset.action, action.dataset.id);
  });
  refreshButton.addEventListener("click", refresh);
  content.addEventListener("toggle", event => {
    if (!event.target.isConnected) return;
    if (event.target.id === "installation-details") {
      const wasExpanded = installationExpanded;
      installationExpanded = event.target.open;
      if (installationExpanded && !wasExpanded) void loadEnvironment();
    }
    if (event.target.id === "account-details") {
      const wasExpanded = accountsExpanded;
      accountsExpanded = event.target.open;
      if (accountsExpanded && !wasExpanded) void loadAccounts();
    }
  }, true);

  languageSelect.addEventListener("change", () => {
    // Never discard a form or a reviewed/in-flight deployment to change copy.
    // Modal backgrounds are inert; this guard also protects synthetic events.
    if (modalRoot.querySelector('[role="dialog"]') || content.querySelector("#inline-deployment")) {
      languageSelect.value = i18n.locale();
      showToast(tr("请先完成当前操作或关闭表单、发布预览，再切换语言。"), "warning");
      return;
    }
    const result = i18n.setLocale(languageSelect.value);
    languageSelect.value = i18n.locale();
    if (result.changed) toastRoot.replaceChildren();
    setRuntimeState();
    updateManagerNotice();
    render();
    void syncTrayLocale();
    if (!result.persisted) showToast(tr("语言偏好无法保存，下次启动将按系统语言选择。"), "warning");
  });
  document.addEventListener("change", event => {
    if (!event.target.matches("[data-appearance-select]")) return;
    const result = window.CopilotBYOKManagerAppearance.set(event.target.value);
    if (!result.persisted) showToast(tr("外观偏好无法保存，本次选择仍然有效。"), "warning");
  });

  content.addEventListener("change", async (event) => {
    if (event.target.matches("[data-interface-language]")) {
      languageSelect.value = event.target.value; languageSelect.dispatchEvent(new Event("change")); return;
    }
    if (event.target.matches("[data-close-action]")) {
      if (!isDesktop || windowSettingsBusy || !["tray", "exit"].includes(event.target.value) || data.windowBehavior?.preferencesAvailable !== true || data.windowBehavior?.trayAvailable !== true) {
        updateWindowSettingsUI(); return;
      }
      windowSettingsBusy = true;
      sectionLoader.invalidate("windowBehavior");
      event.target.disabled = true;
      try { data.windowBehavior = await invokeNative("set_close_action", { action: event.target.value }); }
      catch { showToast(tr("关闭选项未保存，仍使用原选择。请刷新或重启后核对。"), "error"); }
      finally {
        windowSettingsBusy = false; updateWindowSettingsUI();
        if (refreshQueued) { refreshQueued = false; void refresh(); }
      }
      return;
    }
    if (event.target.matches(".app-provider-select")) {
      const card = event.target.closest(".client-card");
      if (deploymentCleanup?.busy) {
        event.target.value = appProviderChoices.get(card.dataset.clientId) ?? "";
        return;
      }
      closeDeployment();
      const chosen = snapshot.connections.find(connection => connection.id === event.target.value && connection.enabled !== false);
      appProviderChoices.set(card.dataset.clientId, chosen?.id ?? "");
      card.querySelector('[data-action="deploy-client"]').disabled = !chosen || Boolean(snapshot.stateRecovery || snapshot.deploymentRecovery);
      return;
    }
    if (event.target.id !== "setup-connection") return;
    const select = event.target;
    select.disabled = true;
    try { await invoke("select_setup_connection", { connectionId: select.value }); await refresh(); }
    catch (error) { select.value = window.CopilotBYOKManagerSetup.derive(snapshot, data, isDesktop).selected?.id ?? ""; showToast(error?.message ?? String(error), "error"); }
    finally { if (select.isConnected) select.disabled = false; }
  });
  document.addEventListener("copilot-byok-manager:refresh-setup", () => refresh());
  if (isDesktop && window.__TAURI__?.event?.listen) void window.__TAURI__.event.listen("copilot-byok-manager:app-sync-status", event => {
    const previous = JSON.stringify([data.appSync?.phase, data.appSync?.results]);
    sectionLoader.invalidate("appSync"); data.appSync = event.payload; delete data.errors.appSync;
    updateAppSyncSettings();
    if (previous !== JSON.stringify([event.payload.phase, event.payload.results]) && !dialogs.active) void refresh();
  }).catch(() => {});
  void syncTrayLocale();
  refresh();
  const managerUpdates = isDesktop ? window.CopilotBYOKManagerUpdates.create({
    data, invoke: invokeNative, render: updateManagerPanel, apply: applyManagerUpdate,
    saveFailed: () => showToast(tr("更新设置未保存，请稍后重试。"), "error"),
    idle: () => snapshot && !snapshot.stateRecovery && !snapshot.deploymentRecovery && !data.errors.dashboard &&
      !loading && !windowSettingsBusy && !dialogs.active && !dialogs.busy && !deploymentCleanup &&
      !environmentLoading && !accountsLoading && !window.CopilotBYOKManagerInstaller.busy &&
      !window.CopilotBYOKManagerInstaller.checking && !content.querySelector("#inline-deployment"),
  }) : null;
  if (managerUpdates) {
    document.querySelector("#manager-update-later").addEventListener("click", managerUpdates.defer);
    document.addEventListener("visibilitychange", () => { if (!document.hidden) managerUpdates.tick(); });
    for (const event of ["pointerdown", "keydown", "wheel"]) {
      document.addEventListener(event, managerUpdates.activity, { capture: true, passive: true });
    }
    void managerUpdates.start();
  }
})();
