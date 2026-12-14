(function (root) {
  "use strict";
  const { t: tr } = root.CopilotBYOKManagerI18n;
  const { escape } = root.CopilotBYOKManagerManager;
  const close = () => `<button type="button" class="button ghost" data-modal-close>${tr("关闭")}</button>`;

  function errorMessage(error) {
    switch (error?.kind) {
      case "badPassphrase": return tr("请使用至少 12 个字符的口令，最长 1024 字节。");
      case "tooLarge": return tr("配置包超过 8 MB。请分批导出。");
      case "invalidBundle": return tr("配置包格式无效或版本不受支持。");
      case "authentication": return tr("口令错误，或配置包已损坏。");
      case "encryption": return tr("无法加密配置包。");
      case "invalidSelection": return tr("请核对选择、密钥与本机配置。");
      case "duplicateNames": return tr("所选供应商存在同名项。请分开导出或先修改名称。");
      case "unavailableKey": return tr("选中的密钥不可用。请核对系统凭据库。");
      case "reviewChanged": return tr("本机配置已变更或预览已过期。请重新核对。");
      case "destinationExists": return tr("该文件已存在。请选择新文件名。");
      case "busy": return tr("有配置迁移任务正在运行。");
      default: return tr("配置迁移未完成。");
    }
  }

  function showError(panel, error) {
    const detail = error?.detail ?? error?.message ?? (typeof error === "string" ? error : "");
    panel.innerHTML = `<p class="inline-error" role="alert">${errorMessage(error)}</p>
      ${detail ? `<details><summary>${tr("详细原因")}</summary><p>${escape(detail)}</p></details>` : ""}`;
  }

  function create({ invoke, openModal, closeModal, setBusy, snapshot, refresh }) {
    const field = (name, label) => `<label class="form-field"><span>${label}</span>
      <input type="password" name="${name}" autocomplete="new-password" minlength="12" maxlength="1024" required></label>`;

    function result(title, lines) {
      closeModal();
      openModal({ title, body: `<div class="transfer-result">${lines.map(line => `<p>${line}</p>`).join("")}</div>`, footer: close() });
    }

    function writeBundle() {
      const providers = snapshot().connections;
      openModal({
        title: tr("导出加密配置包"),
        wide: true,
        body: `<form id="configuration-transfer-form" class="preset-form">
          <fieldset><legend>${tr("选择供应商")}</legend>
            ${providers.map((provider, index) => `<div class="preset-choice" data-export-provider="${index}">
              <label><input name="exportProvider" type="checkbox" checked><span>${escape(provider.name)}</span></label>
              ${provider.hasSecret ? `<label class="transfer-key-choice"><input name="exportKey" type="checkbox"><span>${tr("包含此供应商的 API 密钥")}</span></label>` : ""}
            </div>`).join("")}
          </fieldset>
          <label><input type="checkbox" name="exportPresets"><span>${tr("包含所选供应商的发布方案")}</span></label>
          ${field("passphrase", tr("配置包口令"))}
          ${field("confirmPassphrase", tr("再次输入口令"))}
          <small>${tr("至少 12 个字符。请保管口令，导入时需要使用。")}</small>
          <div data-transfer-status></div>
        </form>`,
        footer: `${close()}<button class="button primary" type="submit" form="configuration-transfer-form" data-transfer-submit>${tr("选择保存位置")}</button>`,
        onOpen(dialog) {
          const form = dialog.querySelector("form");
          const status = form.querySelector("[data-transfer-status]");
          const submit = dialog.querySelector("[data-transfer-submit]");
          const rows = [...form.querySelectorAll("[data-export-provider]")];
          for (const row of rows) {
            const selection = row.querySelector('[name="exportProvider"]');
            const key = row.querySelector('[name="exportKey"]');
            selection.addEventListener("change", () => {
              if (!key) return;
              if (!selection.checked) key.checked = false;
              key.disabled = !selection.checked;
            });
          }
          form.onsubmit = async event => {
            event.preventDefault();
            const selected = rows.filter(row => row.querySelector('[name="exportProvider"]').checked);
            if (!selected.length) { status.textContent = tr("请至少选择一个供应商。"); return; }
            if (form.elements.passphrase.value !== form.elements.confirmPassphrase.value) {
              status.textContent = tr("两次输入的口令不同。");
              form.elements.confirmPassphrase.focus(); return;
            }
            const id = row => providers[Number(row.dataset.exportProvider)].id;
            const selection = {
              connectionIds: selected.map(id),
              keyConnectionIds: selected.filter(row => row.querySelector('[name="exportKey"]')?.checked).map(id),
              includePresets: form.elements.exportPresets.checked,
            };
            const passphrase = form.elements.passphrase.value;
            form.elements.passphrase.value = ""; form.elements.confirmPassphrase.value = "";
            submit.disabled = true; setBusy(true);
            status.textContent = tr("正在生成加密配置包…");
            try {
              const exported = await invoke("export_config_bundle", { selection, passphrase });
              status.textContent = "";
              if (!exported) return;
              const lines = [tr("已导出 {0} 个供应商、{1} 个 API 密钥和 {2} 个方案。", exported.providers, exported.keys, exported.presets)];
              if (exported.omittedHeaders || exported.omittedQueries) {
                lines.push(tr("已省略 {0} 个自定义请求头和 {1} 处查询参数。请在目标电脑核对端点设置。", exported.omittedHeaders, exported.omittedQueries));
              }
              if (exported.omittedPresets) lines.push(tr("有 {0} 个方案缺少关联供应商或模型，已跳过。", exported.omittedPresets));
              setBusy(false);
              result(tr("配置包已保存"), lines);
            } catch (error) { showError(status, error); }
            finally { if (dialog.isConnected) { setBusy(false); submit.disabled = false; } }
          };
        },
      });
    }

    function readBundle() {
      openModal({
        title: tr("导入加密配置包"),
        body: `<form id="configuration-transfer-form" class="preset-form">
          ${field("passphrase", tr("配置包口令"))}<div data-transfer-status></div>
        </form>`,
        footer: `${close()}<button class="button primary" type="submit" form="configuration-transfer-form" data-transfer-submit>${tr("选择配置包")}</button>`,
        onOpen(dialog) {
          const form = dialog.querySelector("form");
          const status = form.querySelector("[data-transfer-status]");
          const submit = dialog.querySelector("[data-transfer-submit]");
          form.onsubmit = async event => {
            event.preventDefault();
            const passphrase = form.elements.passphrase.value;
            form.elements.passphrase.value = "";
            submit.disabled = true; setBusy(true);
            status.textContent = tr("正在解密配置包…");
            try {
              const review = await invoke("preview_config_bundle", { passphrase });
              status.textContent = "";
              if (!review) return;
              setBusy(false); closeModal(); reviewImport(review);
            } catch (error) { showError(status, error); }
            finally { if (dialog.isConnected) { setBusy(false); submit.disabled = false; } }
          };
        },
      });
    }

    function reviewImport(view) {
      let reviewId = view.id;
      const reviewLabel = provider => {
        if (provider.conflict === "multipleMatches") return tr("本机有多个同名供应商，已跳过。");
        if (provider.conflict === "sameName") return provider.localCredential === "stored"
          ? tr("本机有同名供应商和 API 密钥。") : tr("本机有同名供应商。");
        return provider.includesKey ? tr("配置包内含 API 密钥。") : "";
      };
      openModal({
        title: tr("核对导入内容"),
        wide: true,
        body: `<div data-transfer-preview class="preset-form">
          ${view.providers.map((provider, index) => `<article class="preset-choice transfer-provider" data-import-provider="${index}">
            <div><strong>${escape(provider.name)}</strong><small>${tr("{0} 个模型", provider.models)} · ${escape(provider.protocol)}</small>
              <code>${escape(provider.endpoint)}</code><small>${reviewLabel(provider)}</small></div>
            <div class="preset-form">
              <select data-import-action aria-label="${tr("处理供应商 {0}", escape(provider.name))}" ${provider.conflict === "multipleMatches" ? "disabled" : ""}>
                ${provider.conflict === "none" ? `<option value="add">${tr("添加供应商")}</option><option value="">${tr("跳过")}</option>` :
                  `<option value="">${tr("保留本机配置")}</option><option value="replace" ${provider.keepKeyAllowed || provider.includesKey ? "" : "disabled"}>${tr("覆盖本机配置")}</option>`}
              </select>
              ${provider.includesKey ? `<label class="transfer-key-choice" data-import-key-choice><input type="checkbox" data-import-key><span>${tr("导入包中的 API 密钥")}</span></label>` : ""}
              ${provider.keepKeyAllowed ? "" : `<small class="target-overwrite">${tr("端点或鉴权设置不同。覆盖时须导入包中的密钥。")}</small>`}
              <small data-import-key-policy></small>
            </div></article>`).join("")}
          ${view.presets.length ? `<fieldset class="preset-form"><legend>${tr("发布方案")}</legend>
            <label><input type="checkbox" data-import-presets checked><span>${tr("导入可用方案")}</span></label>
            <small>${tr("导入后，在方案中选择本机应用实例。")}</small>
            ${view.presets.map((preset, index) => `<div><strong>${escape(preset.name)}</strong> <small data-import-preset-state="${index}"></small></div>`).join("")}
          </fieldset>` : ""}
          <p data-import-summary role="status"></p><div data-transfer-status></div>
        </div>`,
        footer: `${close()}<button class="button primary" type="button" data-transfer-apply disabled>${tr("确认导入")}</button>`,
        onClose() { if (reviewId) void invoke("discard_config_bundle", { reviewId }).catch(() => {}); },
        onOpen(dialog) {
          const panel = dialog.querySelector("[data-transfer-preview]");
          const summary = panel.querySelector("[data-import-summary]");
          const status = panel.querySelector("[data-transfer-status]");
          const apply = dialog.querySelector("[data-transfer-apply]");
          const rows = [...panel.querySelectorAll("[data-import-provider]")];
          const presets = panel.querySelector("[data-import-presets]");
          const actions = () => rows.map((row, index) => ({
            index, action: row.querySelector("[data-import-action]").value,
            importKey: Boolean(row.querySelector("[data-import-key]")?.checked),
          })).filter(choice => choice.action);
          function update() {
            for (const [index, row] of rows.entries()) {
              const action = row.querySelector("[data-import-action]").value;
              const optionalKey = row.querySelector("[data-import-key-choice]");
              if (optionalKey) {
                optionalKey.hidden = !action;
                if (optionalKey.hidden) row.querySelector("[data-import-key]").checked = false;
              }
              const provider = view.providers[index];
              const keyPolicy = row.querySelector("[data-import-key-policy]");
              keyPolicy.textContent = action === "replace" && provider.localCredential === "stored"
                ? (row.querySelector("[data-import-key]")?.checked ? tr("将在系统凭据库中替换本机 API 密钥")
                  : (provider.keepKeyAllowed ? tr("沿用本机 API 密钥") : "")) : "";
            }
            const selected = actions();
            const chosen = new Set(selected.map(choice => choice.index));
            for (const [index, preset] of view.presets.entries()) {
              const note = panel.querySelector(`[data-import-preset-state="${index}"]`);
              note.textContent = preset.nameConflict ? tr("保留本机同名方案")
                : (presets.checked && preset.providers.every(provider => chosen.has(provider)) ? tr("可导入") : tr("跳过"));
            }
            const replaces = selected.filter(choice => choice.action === "replace");
            summary.textContent = tr("新增 {0} · 覆盖 {1} · 跳过 {2} · 导入 {3} 个密钥",
              selected.length - replaces.length, replaces.length, rows.length - selected.length,
              selected.filter(choice => choice.importKey).length);
            apply.disabled = !reviewId || !selected.length
              || replaces.some(choice => !view.providers[choice.index].keepKeyAllowed && !choice.importKey);
          }
          panel.addEventListener("change", update);
          update();
          apply.onclick = async () => {
            if (apply.disabled || !reviewId) return;
            const confirmation = { confirmed: true, choices: actions(), includePresets: Boolean(presets?.checked) };
            const id = reviewId; reviewId = null;
            apply.disabled = true; setBusy(true);
            for (const input of panel.querySelectorAll("select, input")) input.disabled = true;
            try {
              const imported = await invoke("apply_config_bundle", { reviewId: id, confirmation });
              const lines = [tr("新增 {0} · 覆盖 {1} · 跳过 {2} · 导入 {3} 个密钥", imported.added, imported.replaced, imported.skipped, imported.keys)];
              if (imported.presets || imported.skippedPresets) lines.push(tr("已导入 {0} 个方案，跳过 {1} 个。导入的方案需要选择本机应用实例。", imported.presets, imported.skippedPresets));
              if (imported.previousKeysRetained) lines.push(tr("系统凭据库保留了 {0} 个未能清理的旧密钥。", imported.previousKeysRetained));
              setBusy(false);
              result(tr("配置已导入"), lines);
              await refresh();
            } catch (error) {
              showError(status, error);
              const retry = document.createElement("button");
              retry.type = "button"; retry.className = "button ghost"; retry.textContent = tr("重新打开配置包");
              retry.onclick = () => { setBusy(false); closeModal(); readBundle(); };
              status.append(retry);
            } finally { if (dialog.isConnected) setBusy(false); }
          };
        },
      });
    }
    return { writeBundle, readBundle };
  }
  root.CopilotBYOKManagerConfigTransfer = { create };
})(globalThis);
