(function (root) {
  "use strict";
  const { t: tr } = root.CopilotBYOKManagerI18n;
  const clients = root.CopilotBYOKManagerClients;
  const { diffEntries } = root.CopilotBYOKManagerInlineDeployment;
  const { escape } = root.CopilotBYOKManagerManager;
  const close = () => `<button type="button" class="button ghost" data-modal-close>${tr("关闭")}</button>`;
  const failure = (error, message) => `<p class="inline-error" role="alert">${message}</p>
    <details><summary>${tr("详细原因")}</summary><p>${escape(error?.message ?? String(error))}</p></details>`;

  function create({ invoke, openModal, closeModal, setBusy, snapshot, reportPublication }) {
    function open() {
      openModal({
        title: tr("发布方案"),
        body: `<section data-preset-list><p role="status">${tr("正在读取发布方案…")}</p></section>`,
        footer: `${close()}<button type="button" class="button primary" data-new-preset>${tr("新建方案")}</button>`,
        onOpen(dialog) {
          dialog.querySelector("[data-new-preset]").disabled = !snapshot().connections.some(c => c.enabled && c.models.some(model => model.enabled));
          dialog.querySelector("[data-new-preset]").onclick = () => edit();
          const list = dialog.querySelector("[data-preset-list]");
          invoke("get_deployment_presets").then(presets => {
            if (!dialog.isConnected) return;
            list.innerHTML = presets.length ? presets.map((preset, index) => `
              <article class="preset-row">
                <div><strong>${escape(preset.name)}</strong><small>${preset.targetIds.length
                  ? tr("{0} 个供应商 · {1} 个实例", preset.connections.length, preset.targetIds.length)
                  : tr("请选择本机应用实例")}</small></div>
                <div class="inline-actions">
                  <button class="button ghost small" data-edit-preset="${index}">${tr("编辑")}</button>
                  <button class="button ghost small" data-delete-preset="${index}">${tr("移除")}</button>
                  <button class="button primary small" data-review-preset="${index}" ${preset.targetIds.length ? "" : "disabled"}>${tr("应用方案")}</button>
                </div>
              </article>`).join("") : `<p class="muted">${tr("保存一组供应商、模型和应用实例，方便下次发布。")}</p>`;
            list.onclick = event => {
              const button = event.target.closest("button");
              if (!button) return;
              const { editPreset, deletePreset, reviewPreset } = button.dataset;
              const preset = presets[Number(editPreset ?? deletePreset ?? reviewPreset)];
              if (editPreset != null) edit(preset);
              else if (deletePreset != null) remove(preset);
              else if (reviewPreset != null) review(preset);
            };
          }).catch(error => {
            if (dialog.isConnected) list.innerHTML = failure(error, tr("无法读取发布方案。"));
          });
        },
      });
    }

    function edit(preset = null) {
      const current = snapshot();
      const providers = current.connections.filter(c => c.enabled && c.models.some(model => model.enabled));
      const targets = current.clients.filter(client => client.detected);
      const members = new Map(preset?.connections.map(member => [member.connectionId, member]));
      const savedTargets = new Set(preset?.targetIds);
      const missing = preset?.connections.some(member => !providers.some(c => c.id === member.connectionId))
        || [...savedTargets].some(id => !targets.some(target => target.id === id));
      openModal({
        title: preset ? tr("编辑方案") : tr("新建方案"),
        wide: true,
        body: `<form id="deployment-preset-form" class="preset-form">
          <label class="form-field"><span>${tr("方案名称")}</span><input name="presetName" maxlength="160" required value="${escape(preset?.name ?? "")}"></label>
          ${missing ? `<p class="inline-error">${tr("部分供应商或应用实例已不可用，请重新选择。")}</p>` : ""}
          <fieldset><legend>${tr("供应商与模型")}</legend>
          ${providers.map((provider, index) => {
            const member = members.get(provider.id), subset = Boolean(member?.modelIds?.length);
            return `<div class="preset-choice" data-preset-provider="${index}">
              <label><input type="checkbox" name="presetProvider" ${member ? "checked" : ""}><span>${escape(provider.name)}</span></label>
              <div class="preset-model-choice" data-preset-model-choice ${member ? "" : "hidden"}>
                <label><input type="checkbox" name="presetSubset" ${subset ? "checked" : ""}><span>${tr("仅发布所选模型")}</span></label>
                <div data-preset-models ${subset ? "" : "hidden"}>${provider.models.filter(model => model.enabled).map(model =>
                  `<label><input type="checkbox" name="presetModel" value="${escape(model.modelId)}" ${member?.modelIds?.includes(model.modelId) ? "checked" : ""}><span>${escape(model.name)} <small>${escape(model.modelId)}</small></span></label>`).join("")}
                </div>
              </div>
            </div>`;
          }).join("")}
          </fieldset>
          <fieldset><legend>${tr("应用实例")}</legend>
            ${!savedTargets.size && preset?.targetKinds?.length ? `<p class="muted">${tr("原方案的应用：{0}", escape(preset.targetKinds.map(clients.surfaceName).join(" · ")))}</p>` : ""}
            ${targets.length ? targets.map(target => `<label class="preset-choice"><input type="checkbox" name="presetTarget" value="${escape(target.id)}" ${savedTargets.has(target.id) ? "checked" : ""}><span>${escape(clients.name(target))}</span></label>`).join("")
            : `<p class="muted">${tr("没有检测到应用实例。")}</p>`}
          </fieldset>
          <div data-preset-form-status></div>
        </form>`,
        footer: `<button type="button" class="button ghost" data-modal-close>${tr("取消")}</button><button type="submit" form="deployment-preset-form" class="button primary" data-save-preset>${tr("保存方案")}</button>`,
        onOpen(dialog) {
          const form = dialog.querySelector("form");
          const status = form.querySelector("[data-preset-form-status]");
          const submit = dialog.querySelector("[data-save-preset]");
          const groups = Array.from(form.querySelectorAll("[data-preset-provider]"));
          for (const group of groups) {
            group.addEventListener("change", () => {
              group.querySelector("[data-preset-model-choice]").hidden = !group.querySelector('[name="presetProvider"]').checked;
              group.querySelector("[data-preset-models]").hidden = !group.querySelector('[name="presetSubset"]').checked;
            });
          }
          form.addEventListener("submit", async event => {
            event.preventDefault();
            const connections = groups.filter(group => group.querySelector('[name="presetProvider"]').checked).map(group => ({
              connectionId: providers[Number(group.dataset.presetProvider)].id,
              modelIds: group.querySelector('[name="presetSubset"]').checked
                ? [...group.querySelectorAll('[name="presetModel"]:checked')].map(input => input.value) : [],
            }));
            const targetIds = [...form.querySelectorAll('[name="presetTarget"]:checked')].map(input => input.value);
            const missingModels = groups.some(group => group.querySelector('[name="presetProvider"]').checked
              && group.querySelector('[name="presetSubset"]').checked && !group.querySelector('[name="presetModel"]:checked'));
            if (!connections.length || !targetIds.length || missingModels) {
              status.textContent = tr("请选择供应商、要发布的模型和应用实例。");
              return;
            }
            const input = { id: preset?.id ?? null, name: form.elements.presetName.value, connections, targetIds };
            submit.disabled = true; setBusy(true);
            try {
              await invoke("save_deployment_preset", { input });
              setBusy(false); closeModal(); open();
            } catch (error) {
              status.innerHTML = failure(error, tr("方案未保存。"));
            } finally {
              if (dialog.isConnected) { setBusy(false); submit.disabled = false; }
            }
          });
        },
      });
    }

    function remove(preset) {
      openModal({
        title: tr("移除方案"),
        body: `<p>${tr("要移除发布方案「{0}」吗？", escape(preset.name))}</p><div data-preset-status></div>`,
        footer: `<button type="button" class="button ghost" data-modal-close>${tr("取消")}</button><button type="button" class="button danger" data-confirm-delete-preset>${tr("移除")}</button>`,
        onOpen(dialog) {
          const button = dialog.querySelector("[data-confirm-delete-preset]");
          button.onclick = async () => {
            button.disabled = true; setBusy(true);
            try {
              await invoke("delete_deployment_preset", { presetId: preset.id, confirmed: true });
              setBusy(false); closeModal(); open();
            } catch (error) {
              dialog.querySelector("[data-preset-status]").innerHTML = failure(error, tr("方案未移除。"));
            } finally {
              if (dialog.isConnected) { setBusy(false); button.disabled = false; }
            }
          };
        },
      });
    }

    function review(preset) {
      let planId;
      const discard = id => { if (id) void invoke("discard_deployment_preset", { planId: id }).catch(() => {}); };
      openModal({
        title: tr("核对发布方案"),
        subtitle: preset.name,
        wide: true,
        body: `<div data-preset-review><p role="status">${tr("正在核对目标和写入计划…")}</p></div>`,
        footer: `${close()}<button type="button" class="button primary" data-apply-preset disabled>${tr("确认发布")}</button>`,
        onClose() { discard(planId); },
        onOpen(dialog) {
          const apply = dialog.querySelector("[data-apply-preset]");
          const body = dialog.querySelector("[data-preset-review]");
          const targets = snapshot().clients;
          const retry = () => `<div class="inline-actions"><button type="button" class="button ghost" data-retry-preset>${tr("重新核对目标")}</button><button type="button" class="button ghost" data-return-preset>${tr("编辑方案")}</button></div>`;
          function showError(error) {
            body.innerHTML = failure(error, tr("无法发布此方案。")) + retry();
          }
          body.addEventListener("click", event => {
            if (event.target.closest("[data-retry-preset]")) review(preset);
            if (event.target.closest("[data-return-preset]")) edit(preset);
          });
          invoke("preview_deployment_preset", { presetId: preset.id }).then(view => {
            if (!dialog.isConnected) { discard(view.id); return; }
            planId = view.id;
            const plans = view.plans;
            const operations = plans.flatMap(plan => plan.operations);
            const removals = [...new Set(plans.flatMap(plan => plan.appModelRemovals ?? []))];
            const hasApp = operations.some(op => op.supported && op.targetKind === "github-copilot-app");
            const protection = plans.find(plan => plan.appStorageProtection)?.appStorageProtection;
            const flags = {
              cli: operations.some(op => op.supported && op.targetKind === "copilot-cli"),
              overwrite: operations.some(op => op.overwriteRequired),
              appScope: plans.some(plan => plan.appScopeConfirmation),
              appModels: removals.length > 0,
              appRecreation: plans.some(plan => plan.appRecreatesProvider),
              appProtection: plans.some(plan => plan.appStorageProtection),
            };
            const ask = (key, text) => flags[key] ? `<label><input type="checkbox" data-preset-confirm="${key}"><span>${text}</span></label>` : "";
            body.innerHTML = plans.map(plan => `<section class="preset-review-provider"><h3>${escape(plan.connectionName)}</h3>
              ${plan.operations.map(op => {
                const name = clients.name(targets.find(item => item.id === op.targetId)) || op.title;
                const entries = diffEntries(op.diff);
                const notes = op.supported ? [...op.changes] : [op.description];
                return `<div class="preset-review-target"><strong>${escape(name)}</strong>
                  <small>${op.supported ? (entries.map(entry => escape(entry.label)).join(" · ") || (op.diff ? tr("配置已是最新") : "")) : escape(clients.blockerText(op.blocker) || tr("本次无法自动发布"))}</small>
                  ${op.overwriteRequired ? `<small class="target-overwrite">${tr("发布前须确认覆盖此实例的本地修改。")}</small>` : ""}
                  ${notes.length ? `<details><summary>${op.supported ? tr("写入明细") : tr("详细原因")}</summary><ul>${notes.map(note => `<li>${escape(note)}</li>`).join("")}</ul></details>` : ""}
                </div>`;
              }).join("")}</section>`).join("") +
              (planId ? `<div class="preset-confirmations">
                ${hasApp ? `<p class="inline-error">${tr("Copilot App 会在本地数据库中以明文保存此供应商的密钥，数据库日志和备份也可能保留该密钥。")}</p>` : ""}
                ${ask("cli", tr("我确认将所选供应商与模型写入 CLI 的 providers.json。"))}
                ${ask("overwrite", tr("我确认用保存的供应商配置覆盖这些本地修改。"))}
                ${ask("appScope", tr("我确认本次将所选供应商和模型写入 Copilot App。"))}
                ${removals.length ? `<p>${tr("将从 App 移除模型：{0}", escape(removals.join(" · ")))}</p>` : ""}
                ${ask("appModels", tr("我已在 App 中切换受影响的当前或默认模型。"))}
                ${ask("appRecreation", tr("我确认在 App 中重新创建已删除的供应商。"))}
                ${protection ? `<p>${protection === "databaseFiles" ? tr("发布时会限制其他用户读取 App 数据库和日志。")
                  : tr("发布时会保护 App 数据库和日志。此目录下新建的文件也将限制共享读取，已有的其他文件保留原权限。")}</p>` : ""}
                ${protection === "protectDirectoryInheritance" ? `<p>${tr("这个目录会单独管理权限，后续上级目录的权限变更需要手动同步。")}</p>` : ""}
                ${ask("appProtection", tr("我确认限制 App 数据库、日志及预览所示目录的共享读取权限。"))}
              </div>` : `<p class="inline-error">${tr("请处理阻塞项，再发布整套方案。")}</p>` + retry());
            const acknowledgements = [...body.querySelectorAll("[data-preset-confirm]")];
            const update = () => { apply.disabled = !planId || acknowledgements.some(input => !input.checked); };
            body.addEventListener("change", update);
            update();
            apply.onclick = async () => {
              if (apply.disabled || !planId) return;
              const confirmations = { confirmed: true, ...Object.fromEntries(Object.keys(flags).map(key => [key, false])) };
              for (const input of acknowledgements) confirmations[input.dataset.presetConfirm] = input.checked;
              const id = planId; planId = null;
              apply.disabled = true; setBusy(true);
              try {
                const result = await invoke("apply_deployment_preset", { planId: id, confirmations });
                setBusy(false);
                await reportPublication(result);
              } catch (error) {
                showError(error);
              } finally {
                if (dialog.isConnected) setBusy(false);
              }
            };
          }).catch(error => { if (dialog.isConnected) showError(error); });
        },
      });
    }
    return { open };
  }
  root.CopilotBYOKManagerDeploymentPresets = { create };
})(globalThis);
