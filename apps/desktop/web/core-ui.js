(function (root, factory) {
  const api = factory(typeof module === "object" && module.exports ? require("./i18n.js") : root.CopilotBYOKManagerI18n,
    typeof module === "object" && module.exports ? require("./client-presentation.js") : root.CopilotBYOKManagerClients);
  if (typeof module === "object" && module.exports) module.exports = api;
  else root.CopilotBYOKManagerCore = api;
})(globalThis, function (i18n, clients) {
  "use strict";
  const tr = i18n.t;
  const escape = value => String(value ?? "").replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll('"', "&quot;").replaceAll("'", "&#039;");
  const routeIds = Object.freeze(["overview", "connections", "clients", "about"]);
  const sections = Object.freeze([
    ["dashboard", "get_dashboard"], ["manualProviders", "get_manual_provider_status"],
    ["windowBehavior", "get_window_behavior"],
    ["appSync", "get_app_sync_status"],
  ].map(section => Object.freeze(section)));
  const environmentSections = Object.freeze([["components", "get_installation_status"], ["installRuns", "get_install_runs"]].map(Object.freeze));
  const accountSections = Object.freeze([["setup", "get_setup_status"]].map(Object.freeze));
  function recovery(snapshot, native) {
    if (!snapshot.stateRecovery && !snapshot.deploymentRecovery) return "";
    return '<section class="security-note core-recovery" role="alert"><div><h2>' + tr("安全恢复") + '</h2>' +
      (snapshot.stateRecovery ? '<p>' + escape(tr("连接存储处于只读恢复： {0}", snapshot.stateRecovery)) + '</p><p>' + tr("保留原文件，不自动重建。请按使用手册核对状态文件后重新启动。") + '</p>' : '') +
      (snapshot.deploymentRecovery ? '<p>' + escape(snapshot.deploymentRecovery) + '</p><button class="button" data-action="preview-recovery" ' + (native ? '' : 'disabled') + '>' + tr("核对安全恢复") + '</button>' : '') + '</div></section>';
  }
  function history(snapshot) {
    const records = snapshot.deployments.slice().sort((a, b) => Date.parse(b.createdAt) - Date.parse(a.createdAt)).slice(0, 100);
    return '<details class="manager-section core-history" id="publication-history"><summary>' + tr("发布与撤销记录") + '</summary>' +
      (records.length ? '<ul class="manager-result-targets">' + records.map(record => {
        const provider = snapshot.connections.find(connection => connection.id === record.connectionId);
        const date = Number.isNaN(Date.parse(record.createdAt)) ? tr("时间未知") : new Date(record.createdAt).toLocaleString(i18n.locale());
        const blocker = clients.blockerText(record.blocker);
        return '<li><strong>' + escape(provider?.name ?? tr("供应商已移除")) + ' → ' + escape(clients.publicationName(record, snapshot)) + '</strong><span>' + escape(clients.publicationStatus(record.status)) + '</span><p>' + escape(date) + '</p>' + (blocker ? '<p>' + escape(blocker) + '</p>' : '') + (record.detail ? '<details><summary>' + tr("操作明细") + '</summary><p>' + escape(record.detail) + '</p></details>' : '') + '</li>';
      }).join('') + '</ul>' : '<p class="manager-meta">' + tr("尚无发布记录") + '</p>') + '</details>';
  }
  function windowBehaviorDescription(data, native) {
    const behavior = data.windowBehavior;
    if (!native) return tr("浏览器试用不提供系统托盘。");
    if (!behavior) return tr("无法读取窗口设置，请刷新后重试。");
    if (behavior.preferencesAvailable === false) return tr("窗口偏好无法读取，原文件保留；本次关闭窗口将正常退出。请核对偏好文件后重新启动。");
    if (behavior.trayAvailable === false) return tr("系统托盘不可用，关闭窗口将正常退出。");
    if (behavior.closeAction === "exit") return tr("关闭窗口将退出程序。也可从托盘菜单退出；普通最小化仍留在任务栏。");
    return behavior.closeToTray === true ? tr("关闭窗口收起到系统托盘；点击托盘图标恢复，右键菜单可退出。普通最小化仍留在任务栏。") : behavior.closeToTray === false ? tr("系统托盘不可用，关闭窗口将正常退出。") : tr("无法读取窗口设置，请刷新后重试。");
  }
  function managerReleaseUrl(update) {
    const version = update?.availableVersion;
    const numericVersion = /^(?:0|[1-9]\d{0,9})\.(?:0|[1-9]\d{0,9})\.(?:0|[1-9]\d{0,9})$(?![\s\S])/;
    return typeof version === "string" && numericVersion.test(version)
      ? `https://github.com/Arcueid77/CopilotBYOKManager/releases/tag/v${version}`
      : null;
  }

  function updateTime(seconds) {
    return escape(new Date(seconds * 1000).toLocaleString(i18n.locale(), { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }));
  }

  function updatePreferences(data) {
    const prefs = data.updatePreferences;
    if (!prefs) return data.updatePreferencesBusy ? "" : `<p class="manager-meta" role="status">${tr("无法读取更新设置，仍可手动检查新版。")}</p>`;
    const busy = data.updatePreferencesBusy || ["checking", "updating", "starting"].includes(data.managerUpdate?.status);
    const row = (key, label, detail, supported = true) => `<div class="update-option">
      <div><label for="manager-${key}">${label}</label><p id="manager-${key}-detail" class="manager-meta">${detail}</p></div>
      <button id="manager-${key}" class="switch" role="switch" aria-label="${label}" aria-checked="${Boolean(supported && prefs[key])}" aria-describedby="manager-${key}-detail" data-action="toggle-manager-update" data-preference="${key}" ${busy || !supported ? "disabled" : ""}></button>
    </div>`;
    const install = prefs.windowsSetup ? row("autoInstall", tr("发现后自动安装"),
      prefs.canAutoInstall ? tr("手动或自动检查发现新版后，空闲时安装并重启。") : tr("仅 Windows x64 安装版可用。"), prefs.canAutoInstall) : "";
    return `<div class="update-options-heading"><h2>${tr("自动更新")}</h2>
      ${prefs.last?.at ? `<span class="manager-meta">${tr("上次检查 {0}", updateTime(prefs.last.at))}</span>` : ""}</div>
      <div class="update-options">${row("autoCheck", tr("自动检查更新"), tr("运行期间每 6 小时检查一次，包含预发布版。"))}${install}</div>`;
  }

  function managerUpdate(update, native, saving = false) {
    if (!native) return "";
    const status = update?.status;
    const available = managerReleaseUrl(update);
    const ready = available && status === "done" && update.offer;
    const message = status === "checking" ? tr("检查中…") : status === "installFailed" ? updateError(update.error)
      : status === "starting" ? tr("安装程序已启动，完成后将重新打开。")
      : status === "failed" && update.retryAt * 1000 > Date.now() ? tr("GitHub 请求受限，{0} 后可重试。", updateTime(update.retryAt))
      : available ? tr("发现新版 v{0}", escape(update.availableVersion))
      : status === "done" ? tr("没有可用更新") : status === "failed" ? tr("无法检查新版，请稍后重试。") : "";
    const checkDisabled = saving || ["checking", "updating", "starting"].includes(status);
    return `<div class="manager-update-actions"><button class="button ghost small" data-action="check-manager-update" ${checkDisabled ? "disabled" : ""}>${tr("检查新版")}</button>
      ${available ? `<button class="button small" data-action="open-manager-release">${tr("查看发布包")}</button>` : ""}
      ${ready ? `<button class="button primary small" data-action="apply-manager-update"${saving ? " disabled" : ""}>${update.offer.install ? tr("安装新版") : tr("一键更新")}</button>` : ""}</div>
      <span class="manager-meta manager-update-status" role="status">${message}</span>
      ${ready?.install ? `<p class="manager-meta manager-update-status">${tr("将安装 Windows 版并自动重新打开。")}</p>` : ""}`;
  }

  function updateError(error) {
    switch (error) {
      case "busy": return tr("有操作正在进行，完成后请重新检查新版。");
      case "changed": return tr("版本或安装状态已变化，请重新检查新版。");
      case "downloadFailed": return tr("新版下载失败，请重试或查看发布包。");
      case "verificationFailed": return tr("安装包校验失败，请重新检查新版。");
      case "launchFailed": return tr("无法启动安装程序，请查看发布包。");
      default: return tr("无法更新，请重新检查新版。");
    }
  }

  function about(snapshot, data, native, urls, theme = "system") {
    const behavior = windowBehaviorDescription(data, native);
    const recovery = snapshot.stateRecovery || snapshot.deploymentRecovery;
    const transfer = native ? `<section class="manager-section core-about core-about-transfer"><h2>${tr("配置迁移")}</h2>
      <p class="manager-meta">${tr("用加密配置包在另一台电脑恢复供应商与发布方案。")}</p>
      <div class="inline-actions"><button class="button ghost" data-action="export-config-bundle" ${recovery || !snapshot.connections?.length ? "disabled" : ""}>${tr("导出配置包")}</button>
      <button class="button ghost" data-action="import-config-bundle" ${recovery ? "disabled" : ""}>${tr("导入配置包")}</button></div></section>` : "";
    const closeAction = data.windowBehavior?.closeAction === "exit" ? "exit" : "tray";
    const closeControl = native ? '<label class="appearance-picker"><span>' + tr("关闭窗口时") + '</span><select data-close-action aria-label="' + tr("关闭窗口时") + '" ' + (data.windowBehavior?.preferencesAvailable === true && data.windowBehavior?.trayAvailable === true ? '' : 'disabled') + '><option value="tray" ' + (closeAction === "tray" ? 'selected' : '') + '>' + tr("收起到系统托盘") + '</option><option value="exit" ' + (closeAction === "exit" ? 'selected' : '') + '>' + tr("退出程序") + '</option></select></label>' : '';
    return '<div class="core-about-grid"><section class="manager-section core-about core-about-intro"><img src="assets/app-icon.png" alt="" width="54" height="54" /><div><h2>CopilotBYOKManager</h2><p class="manager-meta">' + tr("一次配置供应商，用于多个 Copilot 应用。") + '</p></div><div class="core-release"><span class="version">' + tr("核心配置版 · 预发布 · 0.5.0") + '</span><div data-manager-update>' + managerUpdate(data.managerUpdate, native, data.updatePreferencesBusy) + '</div></div></section>' +
      (native ? '<section class="manager-section core-about core-auto-update" data-update-preferences>' + updatePreferences(data) + '</section>' : '') +
      '<section class="manager-section core-about"><h2>' + tr("偏好") + '</h2><div class="preference-row"><span>' + tr("外观") + '</span><div class="segmented" role="group" aria-label="' + tr("外观") + '">' + [["system", tr("跟随系统")], ["light", tr("浅色")], ["dark", tr("深色")]].map(([value, label]) => '<button data-action="set-theme" data-theme-value data-value="' + value + '" aria-pressed="' + (theme === value) + '" class="' + (theme === value ? 'active' : '') + '">' + label + '</button>').join('') + '</div></div><div class="preference-row"><label for="workspace-language">' + tr("界面语言") + '</label><select id="workspace-language" class="select-control" data-interface-language><option value="en" lang="en" ' + (i18n.locale() === 'en' ? 'selected' : '') + '>English</option><option value="zh-CN" lang="zh-CN" ' + (i18n.locale() === 'zh-CN' ? 'selected' : '') + '>' + tr("简体中文") + '</option></select></div><div class="core-window-settings">' + closeControl + '</div><p class="manager-meta" data-window-explanation>' + behavior + '</p></section>' +
      '<section class="manager-section core-about"><h2>' + tr("帮助与反馈") + '</h2><nav class="manager-help-links" aria-label="' + tr("帮助与反馈") + '">' + [["manual", tr("英文使用手册")], ["manual-zh", tr("中文使用手册")], ["issues", tr("反馈问题")]].map(([key, label]) => '<a data-help-link="' + key + '" href="' + escape(urls[key]) + '" target="_blank" rel="noopener noreferrer">' + label + '</a>').join('') + '</nav><button class="button ghost small" data-action="view-planned-features">' + tr("未推出功能记录") + '</button><p class="manager-boundary">' + tr("反馈前请删除密钥、账号认证与对话内容。") + '</p></section>' +
      transfer + '<details class="manager-section core-about core-about-storage"><summary>' + tr("本地存储与安全") + '</summary><p class="manager-meta">' + tr("配置保存在本地，登录凭据留在各官方客户端。") + '</p><p class="manager-meta">' + tr("状态文件") + ': ' + escape(snapshot.statePath) + '</p><p class="manager-meta">' + tr("状态版本") + ': v' + escape(snapshot.version) + '</p><p class="manager-meta">' + tr("状态恢复") + ': ' + (snapshot.stateRecovery ? tr("只读恢复") : tr("正常")) + '</p></details></div>';
  }
  function planned() {
    const rows = [
      [tr("官方配额、模型目录和个人账单"), tr("已有实现，入口暂未开放")],
      [tr("本地用量、会话统计、归属和费用估算"), tr("已有实现，入口暂未开放")],
      [tr("MCP、Markdown Skills 和 Instructions"), tr("已有实现，待真实应用消费验收")],
      [tr("独立统一活动页"), tr("页面暂未开放，发布记录本版保留")],
    ];
    return '<p class="manager-meta">' + tr("仅记录现有规划，不承诺上线日期；隐藏能力的数据和后端测试保留。") + '</p><ul class="manager-result-targets">' + rows.map(([name, state]) => '<li><strong>' + name + '</strong><p>' + state + '</p></li>').join('') + '</ul>';
  }
  return Object.freeze({ routeIds, sections, environmentSections, accountSections, recovery, history, about, planned, windowBehaviorDescription, managerUpdate, managerReleaseUrl, updatePreferences, updateError });
});
