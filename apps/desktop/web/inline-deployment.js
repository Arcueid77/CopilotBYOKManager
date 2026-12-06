(function (root, factory) {
  const api = factory();
  if (typeof module === "object" && module.exports) module.exports = api;
  else root.CopilotBYOKManagerInlineDeployment = api;
})(globalThis, function () {
  "use strict";
  const i18n = typeof module === "object" && module.exports ? require("./i18n.js") : globalThis.CopilotBYOKManagerI18n;
  const tr = i18n.t;
  const modelCount = value => Number.isInteger(value) && value > 0 && value <= 256;
  const selectable = target => target.detected && target.supportsWrite && !target.manualApp;

  function diffEntries(diff) {
    if (!diff) return [];
    const entries = [];
    if (diff.providerAdded === true) entries.push({ count: 1, label: tr("添加供应商") });
    if (diff.providerRemoved === true) entries.push({ count: 1, label: tr("移除供应商") });
    if (diff.endpointChanged === true) entries.push({ count: 1, label: tr("端点地址变更") });
    if (diff.protocolChanged === true) entries.push({ count: 1, label: tr("API 协议变更") });
    if (diff.nameChanged === true) entries.push({ count: 1, label: tr("供应商名称变更") });
    if (diff.settingsChanged === true) entries.push({ count: 1, label: tr("其他配置项变更") });
    if (modelCount(diff.modelsAdded)) entries.push({ count: diff.modelsAdded, label: tr("新增 {0} 个模型", diff.modelsAdded) });
    if (modelCount(diff.modelsRemoved)) entries.push({ count: diff.modelsRemoved, label: tr("移除 {0} 个模型", diff.modelsRemoved) });
    if (modelCount(diff.modelsChanged)) entries.push({ count: diff.modelsChanged, label: tr("修改 {0} 个模型", diff.modelsChanged) });
    if (diff.credentialChanged === true) entries.push({ count: 1, label: tr("API 密钥变更") });
    return entries;
  }

  function targetSelected(target, selectedIds, mode) {
    if (!selectable(target) || target.syncSource?.syncState === "locallyModified") return false;
    if (selectedIds) return selectedIds.includes(target.id);
    const source = target.syncSource;
    const pending = source?.syncState === "needsUpdate" || source?.legacyComparison === "savedSettingsChanged"
      || (source?.notObserved === true && source.appSyncPhase === "reviewRequired");
    return !target.writeBlocker && (mode !== "update" || pending);
  }

  function mount({ container, connection, targets, selectedIds, invoke, onApplied, onError, onBusyChange, native, autoPublish = false, mode = "publish", onClose }) {
    const opener = container.ownerDocument.activeElement;
    const manager = globalThis.CopilotBYOKManagerManager;
    const clients = globalThis.CopilotBYOKManagerClients;
    const escape = manager.escape;
    const review = globalThis.CopilotBYOKManagerDeploymentReview.createSession(invoke);
    const excluded = new Set();
    const root = document.createElement("section");
    root.className = "manager-inline-preview";
    root.id = "inline-deployment";
    root.setAttribute("aria-label", tr("发布配置"));
    root.innerHTML = `<header class="manager-section-head"><h2>${tr("发布 {0}", escape(connection.name))}</h2><button class="button ghost small" data-deployment-close>${tr("收起")}</button></header>
      ${native ? "" : `<p class="preview-banner">${tr("模拟发布，不修改客户端")}</p>`}
      ${mode === "publish" ? `<p class="manager-meta">${tr("选择要发布到的应用。")}</p>` : ""}
      <div class="manager-targets">${targets.map((target, index) => `<label class="manager-target">
        <input type="checkbox" name="deployment-target" id="target-${escape(target.id)}" value="${escape(target.id)}" data-target-index="${index}" aria-labelledby="target-name-${index}" ${targetSelected(target, selectedIds, mode) ? "checked" : ""} ${!selectable(target) ? "disabled" : ""} />
        <span><strong id="target-name-${index}">${escape(clients.name(target))}</strong><span id="target-sync-${index}">${manager.syncBadge(target.syncSource, { includeCurrent: true })}</span><small id="target-status-${index}" data-target-status></small><small id="target-overwrite-${index}" class="target-overwrite" data-target-overwrite hidden>${tr("发布前须确认覆盖此实例的本地修改。")}</small></span>
      </label>`).join("")}</div>
      <div id="deployment-preview" role="status"></div>
      <footer class="manager-preview-actions"><button class="button ghost" id="preview-deployment">${tr("查看变更")}</button><button class="button primary" id="apply-deployment">${tr("发布配置")}</button></footer>`;
    container.append(root);
    const preview = root.querySelector("#preview-deployment");
    const apply = root.querySelector("#apply-deployment");
    const body = root.querySelector("#deployment-preview");
    const close = root.querySelector("[data-deployment-close]");
    const inputs = Array.from(root.querySelectorAll('[name="deployment-target"]'));
    const statuses = Array.from(root.querySelectorAll("[data-target-status]"));
    const overwriteHints = Array.from(root.querySelectorAll("[data-target-overwrite]"));
    let disposed = false, applying = false, refreshReview = false, retryPending = false;
    function checkedTargets() {
      return inputs.filter(input => input.checked).map(input => targets[Number(input.dataset.targetIndex)]);
    }
    function reviewBeforePublish() {
      const selected = checkedTargets();
      return mode !== "publish" ? selected.length > 0 : selected.some(target => target.supportsWrite &&
        (target.kind === "copilot-cli" || target.kind === "github-copilot-app" || target.syncSource?.syncState === "locallyModified" || !connection.models.some(model => model.enabled)));
    }
    function setApplying(value) { applying = value; root.setAttribute("aria-busy", String(value)); onBusyChange?.(value); }
    function targetStatus(target, operation, selected) {
      const state = target.configurationState;
      if (!target.detected) return state?.detail ?? tr("未检测到");
      if (target.manualApp) return tr("手动配置 · 不参与本次自动发布");
      if (!selectable(target)) return state?.state === "unsupported" ? state.detail : tr("不支持自动发布");
      if (operation?.supported && operation.targetKind === "github-copilot-app" && review.plan?.appRecreatesProvider) {
        return tr("此供应商已在 App 内删除，确认发布后将重新创建。");
      }
      if (operation?.overwriteRequired && target.syncSource?.syncState !== "locallyModified") return tr("客户端有本地修改");
      if (operation?.overwriteRequired) return "";
      if (operation?.supported) return tr("可自动发布");
      if (operation) return clients.blockerText(operation.blocker) || tr("本次无法自动发布");
      if (target.writeBlocker) return clients.blockerText(target.writeBlocker);
      if (state?.state === "unavailable") return state.detail;
      if (!selected && clients.syncLabel(target.syncSource, { includeCurrent: true })) return "";
      return selected && review.busy ? tr("正在核对…") : tr("待核对");
    }
    function buttons() {
      if (disposed) return;
      const operations = new Map(review.plan?.operations.map(operation => [operation.targetId, operation]));
      for (const [index, target] of targets.entries()) {
        const operation = operations.get(target.id);
        statuses[index].textContent = targetStatus(target, operation, inputs[index].checked);
        statuses[index].classList.toggle("target-blocked", operation
          ? !operation.supported && operation.blocker !== "notSelected"
          : Boolean(target.writeBlocker || target.configurationState?.state === "unavailable"));
        const hint = overwriteHints[index];
        hint.hidden = !inputs[index].checked ||
          !(operation?.overwriteRequired || target.syncSource?.syncState === "locallyModified");
        inputs[index].setAttribute("aria-describedby", `target-sync-${index} ${statuses[index].id}${hint.hidden ? "" : ` ${hint.id}`}`);
      }
      const hasBlocked = review.plan?.operations.some(operation => !operation.supported && operation.blocker !== "notSelected");
      preview.hidden = Boolean(review.plan && !hasBlocked && !retryPending);
      preview.textContent = retryPending || hasBlocked ? tr("重新核对目标") : tr("查看变更");
      preview.disabled = review.busy || applying;
      apply.disabled = review.busy || applying || (review.plan
        ? !review.plan.operations.some(operation => operation.supported) || (review.plan.appModelRemovals?.length > 0 && !root.querySelector("[data-app-models-resolved]")?.checked)
          || (review.plan.operations.some(operation => operation.overwriteRequired) && !root.querySelector("[data-overwrite-local]")?.checked)
        : !inputs.some(input => input.checked));
      apply.textContent = review.plan ? (mode === "publish" ? tr("确认发布") : tr("确认更新")) : (mode === "publish" ? tr("发布配置") : tr("查看变更"));
      close.disabled = review.busy || applying;
    }
    function dispose(restoreFocus = false) {
      if (applying) return false;
      if (disposed) return true;
      disposed = true; review.invalidate(); root.remove();
      if (restoreFocus) {
        const fallback = [...container.querySelectorAll('[data-action="deploy-connection"]')].find(button => button.dataset.id === connection.id) ?? container.ownerDocument.querySelector("#page-title");
        const target = opener?.isConnected && !opener.disabled ? opener : fallback;
        if (target) { if (!target.matches("button")) target.tabIndex = -1; target.focus({ preventScroll: true }); target.scrollIntoView({ block: "nearest" }); }
      }
      return true;
    }
    Object.defineProperty(dispose, "busy", { get: () => applying });
    close.addEventListener("click", () => { if (dispose(true) !== false) onClose?.(); });
    inputs.forEach(input => input.addEventListener("change", () => {
      const id = targets[Number(input.dataset.targetIndex)].id;
      if (input.checked) excluded.delete(id);
      else excluded.add(id);
      const hadPreview = Boolean(review.plan);
      review.invalidate(); body.textContent = hadPreview ? tr("目标已改变，发布时会重新检查。") : ""; buttons();
      void prepareReview(hadPreview || review.busy);
    }));
    async function generatePreview() {
      const targetIds = checkedTargets().map(target => target.id);
      if (!targetIds.length) { body.textContent = tr("请至少选择一个目标。"); return null; }
      body.textContent = tr("正在核对目标和写入计划…");
      const request = review.preview(connection.id, targetIds, [...excluded]);
      buttons();
      const plan = await request;
      if (disposed || !plan) return null;
      retryPending = false;
      const targetName = operation => clients.name(targets.find(target => target.id === operation.targetId)) || operation.title;
      const diffs = plan.operations.filter(operation => operation.supported && operation.diff)
        .map(operation => ({ operation, entries: diffEntries(operation.diff) })).filter(({ entries }) => entries.length);
      const changeCount = diffs.reduce((count, { entries }) => count + entries.reduce((sum, entry) => sum + entry.count, 0), 0);
      const compactDiffs = changeCount > 0 && changeCount < 3;
      const diffMarkup = diffs.length ? `<div class="deployment-diffs"><h3>${tr("配置差异")}</h3><ul>${diffs.map(({ operation, entries }) => {
        const diff = operation.diff;
        const modelField = [diff.modelsAdded, diff.modelsRemoved, diff.modelsChanged].some(modelCount);
        return `<li><strong>${escape(targetName(operation))}</strong>${modelField ? `<span class="diff-field">${tr("模型目录")}</span>` : ""}${entries.map(entry => `<span>${escape(entry.label)}</span>`).join("")}</li>`;
      }).join("")}</ul></div>` : "";
      const overwrites = plan.operations.filter(operation => operation.supported && operation.overwriteRequired);
      const blocked = plan.operations.some(operation => !operation.supported && operation.blocker !== "notSelected");
      body.innerHTML = `${!connection.models.some(model => model.enabled) && plan.operations.some(operation => operation.supported && operation.targetKind !== "github-copilot-app") ? `<p class="inline-error">${tr("空模型目录：将移除本连接的供应商分组。")}</p>` : ""}
      ${blocked ? `<p class="manager-meta">${tr("可取消勾选有阻塞的目标，先更新其余目标。")}</p>` : ""}
      ${overwrites.length ? `<div class="app-sync-removal"><p>${tr("这些目标有本地修改：{0}", escape(overwrites.map(targetName).join(", ")))}</p><label class="checkbox-row"><input type="checkbox" data-overwrite-local><span>${tr("我确认用保存的供应商配置覆盖这些本地修改。")}</span></label></div>` : ""}
      ${compactDiffs ? diffMarkup : ""}
      <details class="deployment-write-details"><summary>${tr("写入明细")}</summary>
      ${compactDiffs ? "" : diffMarkup}
      <div class="manager-operations">${plan.operations.map(operation => {
        const target = targets.find(target => target.id === operation.targetId);
        return `<article class="manager-operation"><h3>${escape(target ? globalThis.CopilotBYOKManagerClients.name(target) : operation.title)}</h3><p>${escape(operation.description)}</p>${operation.supported ? `<ul>${operation.changes.map(change => `<li>${escape(change)}</li>`).join("")}</ul><p>${escape(manager.policy(operation.targetKind, true))}</p>` : ""}</article>`;
      }).join("")}</div></details>${plan.appScopeConfirmation ? `<p class="manager-meta">${tr("发布后，保存此供应商的变更会自动同步到 Copilot App。")}</p>${connection.hasSecret ? `<p class="inline-error">${tr("Copilot App 会在本地数据库中以明文保存此供应商的密钥，数据库日志和备份也可能保留该密钥。")}</p>` : ""}` : ""}
      ${plan.appStorageProtection ? `<p class="manager-meta" data-app-storage-protection>${plan.appStorageProtection === "databaseFiles" ? tr("发布时会限制其他用户读取 App 数据库和日志。") : tr("发布时会保护 App 数据库和日志。此目录下新建的文件也将限制共享读取，已有的其他文件保留原权限。")}${plan.appStorageProtection === "protectDirectoryInheritance" ? ` ${tr("这个目录会单独管理权限，后续上级目录的权限变更需要手动同步。")}` : ""}</p>` : ""}${globalThis.CopilotBYOKManagerAppSync.removalReview(plan)}`;
      root.querySelector("[data-app-models-resolved]")?.addEventListener("change", buttons);
      root.querySelector("[data-overwrite-local]")?.addEventListener("change", buttons);
      return plan;
    }
    function showFailure(message, error) {
      if (disposed) return;
      body.innerHTML = `<p>${escape(message)}</p><details><summary>${tr("详细原因")}</summary><p>${escape(error?.message ?? String(error))}</p></details>`;
      body.tabIndex = -1; body.focus({ preventScroll: true });
    }
    async function prepareReview(explicit = false) {
      if (!explicit && !reviewBeforePublish()) return;
      if (review.busy && !applying) { refreshReview = true; return; }
      if (review.busy || applying || disposed) return;
      try {
        await generatePreview();
      } catch (error) {
        review.invalidate();
        if (!disposed) { showFailure(tr("无法生成预览，请核对后重试。"), error); onError(error); }
      } finally {
        buttons();
        if (refreshReview) { refreshReview = false; void prepareReview(true); }
      }
    }
    preview.addEventListener("click", () => prepareReview(true));
    apply.addEventListener("click", async () => {
      if (review.busy || applying || disposed) return;
      setApplying(true);
      inputs.forEach(input => { input.disabled = true; });
      let writeStarted = false;
      try {
        const alreadyReviewed = Boolean(review.plan);
        const plan = review.plan ?? await generatePreview();
        if (disposed || !plan || !plan.operations.some(operation => operation.supported)) return;
        // A new destination scope or credential-file write requires a visible review.
        if (!alreadyReviewed && (mode !== "publish" || !connection.models.some(model => model.enabled)
          || plan.appModelRemovals?.length
          || plan.appScopeConfirmation
          || plan.appStorageProtection
          || plan.appRecreatesProvider
          || plan.operations.some(operation => !operation.supported || operation.overwriteRequired || operation.targetKind === "copilot-cli"))) return;
        const resolved = root.querySelector("[data-app-models-resolved]")?.checked === true;
        if (plan.appModelRemovals?.length && !resolved) return;
        const overwrite = root.querySelector("[data-overwrite-local]")?.checked === true;
        if (plan.operations.some(operation => operation.overwriteRequired) && !overwrite) return;
        writeStarted = true;
        const request = review.apply({
          appModelReferencesResolved: resolved,
          appScopeConfirmed: plan.appScopeConfirmation === true && alreadyReviewed,
          appStorageProtectionConfirmed: Boolean(plan.appStorageProtection) && alreadyReviewed,
          appRecreationConfirmed: plan.appRecreatesProvider === true && alreadyReviewed,
          overwriteLocallyModified: overwrite,
        });
        body.textContent = tr("正在发布配置…");
        buttons();
        const result = await request;
        setApplying(false);
        await onApplied(result);
        dispose();
      } catch (error) {
        review.invalidate();
        retryPending = writeStarted;
        showFailure(writeStarted ? tr("发布失败或结果不确定。请核对结果与恢复状态后重试。") : tr("无法生成预览，请核对后重试。"), error);
        if (!disposed) { body.tabIndex = -1; body.focus({ preventScroll: true }); }
        onError(error);
      } finally {
        setApplying(false);
        inputs.forEach(input => { input.disabled = !selectable(targets[Number(input.dataset.targetIndex)]); });
        buttons();
      }
    });
    root.scrollIntoView({ block: "nearest", behavior: "smooth" });
    buttons();
    if (autoPublish && !apply.disabled && !reviewBeforePublish()) apply.click();
    else {
      apply.focus({ preventScroll: true });
      void prepareReview();
    }
    return dispose;
  }
  return { mount, diffEntries, targetSelected };
});
