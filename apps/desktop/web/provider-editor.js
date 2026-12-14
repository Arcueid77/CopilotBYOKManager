(function (root, factory) {
  const api = factory(typeof module === "object" && module.exports ? require("./i18n.js") : root.CopilotBYOKManagerI18n,
    typeof module === "object" && module.exports ? require("./model-discovery.js") : root.ModelDiscovery);
  if (typeof module === "object" && module.exports) module.exports = api;
  else root.CopilotBYOKManagerProviderEditor = api;
})(globalThis, function (i18n, discovery) {
  "use strict";
  const tr = i18n.t;
  const capabilityFields = ["toolCalling", "vision", "reasoning"];
  const capabilityLabel = field => ({
    toolCalling: tr("工具调用"), vision: tr("视觉"), reasoning: tr("推理"),
  })[field];
  const capabilityValue = value => value === true ? tr("支持") : value === false ? tr("不支持") : tr("未知");
  const escape = value => String(value).replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll('"', "&quot;").replaceAll("'", "&#039;");
  function rows(text) { return text.split(/\r?\n/).map(line => line.trim()).filter(Boolean).map(line => { const [id, ...name] = line.split("|"); return { modelId: id.trim(), name: name.join("|").trim() || id.trim() }; }); }
  function applyEnabled(models, enabled) { return models.map(model => ({ ...model, enabled: enabled.has(model.modelId) ? enabled.get(model.modelId) : model.enabled })); }
  function mount(form, connection, onChanged, { invoke, native } = {}) {
    const field = form.querySelector("#models"), preferred = form.querySelector("#preferred-model"), list = form.querySelector("[data-draft-model-list]");
    const panel = form.querySelector("[data-capability-panel]");
    const enabled = new Map((connection?.models ?? []).map(model => [model.modelId, model.enabled]));
    const capabilities = new Map((connection?.models ?? []).map(model => [model.modelId, { ...model.capabilities }]));
    let disposed = false, active = null, revision = 0, observation = null;
    function isEnabled(id) { return enabled.get(id) !== false; }
    function badges(model) {
      const values = capabilities.get(model.modelId);
      return capabilityFields.filter(field => typeof values?.[field] === "boolean").map(field =>
        `<span class="badge">${capabilityLabel(field)} · ${capabilityValue(values[field])}</span>`).join("");
    }
    function render() {
      if (disposed) return;
      const current = rows(field.value);
      list.innerHTML = current.map((model, index) => `<div class="editor-model-row"><input type="checkbox" name="draftModelEnabled" data-draft-model="${index}" aria-label="${tr("启用模型 {0}", escape(model.name))}" ${isEnabled(model.modelId) ? "checked" : ""}><div><strong>${escape(model.name)}</strong><span class="mono">${escape(model.modelId)}</span><div class="capability-badges">${badges(model)}</div></div><button class="button small" type="button" data-capability-model="${index}">${tr("模型能力")}</button><button type="button" class="icon-button ${preferred.value === model.modelId ? "preferred" : ""}" data-prefer-draft="${index}" aria-label="${tr("推荐模型：{0}", escape(model.name))}"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="m12 3 2.8 5.7 6.2.9-4.5 4.4 1.1 6.2-5.6-2.9-5.6 2.9 1.1-6.2L3 9.6l6.2-.9z"/></svg></button></div>`).join("") || `<p class="editor-empty">${tr("获取模型目录，或手动添加模型。")}</p>`;
      if (active && !current.some(model => model.modelId === active)) {
        active = null;
        panel.hidden = true;
      }
    }
    function commitManual() {
      const id = form.querySelector("[data-manual-model-id]"), name = form.querySelector("[data-manual-model-name]");
      if (!id.value.trim()) return;
      field.value = discovery.mergeModels(field.value, [{ modelId: id.value.trim(), name: name.value.trim() || id.value.trim() }]);
      id.value = ""; name.value = "";
      field.dispatchEvent(new Event("input", { bubbles: true }));
    }
    list.addEventListener("change", event => {
      if (!event.target.matches("[data-draft-model]")) return;
      const model = rows(field.value)[Number(event.target.dataset.draftModel)];
      if (model) enabled.set(model.modelId, event.target.checked);
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    list.addEventListener("click", event => {
      const capabilitiesButton = event.target.closest("[data-capability-model]");
      if (capabilitiesButton) {
        const model = rows(field.value)[Number(capabilitiesButton.dataset.capabilityModel)];
        if (model) openCapabilities(model);
        return;
      }
      const button = event.target.closest("[data-prefer-draft]");
      if (!button) return;
      const model = rows(field.value)[Number(button.dataset.preferDraft)];
      if (!model) return;
      enabled.set(model.modelId, true); onChanged(); preferred.value = model.modelId;
      preferred.dispatchEvent(new Event("change", { bubbles: true })); render();
      list.querySelector(`[data-prefer-draft="${button.dataset.preferDraft}"]`)?.focus();
    });
    function openCapabilities(model) {
      active = model.modelId;
      panel.hidden = false;
      observation = null;
      const values = capabilities.get(active) ?? {};
      panel.innerHTML = `<h3>${tr("模型能力")} · ${escape(model.name)}</h3>
        <div class="capability-inputs">${capabilityFields.map(key =>
          `<label>${capabilityLabel(key)}<select data-capability-field="${key}">${[null, true, false].map(value =>
            `<option value="${value}" ${(values[key] ?? null) === value ? "selected" : ""}>${capabilityValue(value)}</option>`).join("")}</select></label>`).join("")}</div>
        <label class="capability-cost"><input type="checkbox" data-probe-consent> ${tr("我同意发送最小推理测试，可能产生少量费用。")}</label>
        <div class="environment-actions"><select data-probe-kind aria-label="${tr("测试项目")}">
          <option value="inference">${tr("最小推理")}</option>${capabilityFields.map(key => `<option value="${key}">${capabilityLabel(key)}</option>`).join("")}</select>
          <button class="button small" type="button" data-run-model-probe disabled>${tr("测试模型")}</button>
          <button class="button small" type="button" data-use-model-probe hidden>${tr("采用探测结果")}</button>
        </div><p role="status" data-model-probe-result></p>`;
      const consent = panel.querySelector("[data-probe-consent]");
      const button = panel.querySelector("[data-run-model-probe]");
      const useButton = panel.querySelector("[data-use-model-probe]");
      const status = panel.querySelector("[data-model-probe-result]");
      const kindSelect = panel.querySelector("[data-probe-kind]");
      const modelId = active;
      let busy = false;
      consent.addEventListener("change", () => { button.disabled = !native || !consent.checked || busy; });
      kindSelect.addEventListener("change", () => {
        observation = null;
        revision++;
        useButton.hidden = true;
        status.textContent = "";
      });
      if (!native) status.textContent = tr("桌面版支持模型探测。");
      panel.querySelectorAll("[data-capability-field]").forEach(select => {
        select.addEventListener("change", () => setCapability(modelId, select.dataset.capabilityField, JSON.parse(select.value)));
      });
      useButton.addEventListener("click", () => {
        if (observation?.modelId !== modelId || observation.revision !== revision) return;
        setCapability(modelId, observation.kind, observation.value);
        const select = panel.querySelector(`[data-capability-field="${observation.kind}"]`);
        if (select) select.value = String(observation.value);
        useButton.hidden = true;
      });
      button.addEventListener("click", async () => {
        if (!native || !consent.checked || busy || active !== modelId) return;
        const before = revision, kind = kindSelect.value;
        const elements = form.elements;
        busy = true; button.disabled = true; useButton.hidden = true; observation = null;
        status.textContent = tr("正在发送最小推理测试…");
        try {
          const result = await invoke("probe_connection_model", { input: {
            connection: {
              connectionId: connection?.id ?? null, baseUrl: elements.baseUrl.value.trim(),
              providerKind: elements.providerKind.value, protocol: elements.protocol.value,
              headers: discovery.parseHeaders(elements.headers.value), apiKey: elements.apiKey.value || null,
              clearSecret: elements.clearSecret?.checked ?? false,
            },
            modelId, test: kind, confirmed: true,
          } });
          if (disposed || !status.isConnected || before !== revision || active !== modelId) return;
          if (typeof result.observed === "boolean") {
            status.textContent = kind === "inference" ? tr("最小推理测试成功。") : capabilityValue(result.observed);
            if (capabilityFields.includes(kind)) {
              observation = { modelId, kind, value: result.observed, revision };
              useButton.hidden = false;
            }
          } else {
            status.textContent = result.status === "available" ? tr("已收到响应，能力仍未知。") : tr("测试未完成，请核对端点、协议与模型。");
          }
        } catch {
          if (!disposed && status.isConnected && before === revision) status.textContent = tr("测试未完成，请核对端点、协议与模型。");
        } finally {
          busy = false;
          if (!disposed && button.isConnected) button.disabled = !consent.checked;
        }
      });
      panel.querySelector("select")?.focus();
    }
    function setCapability(id, key, value) {
      capabilities.set(id, { ...capabilities.get(id), [key]: value });
      field.dispatchEvent(new Event("input", { bubbles: true }));
    }
    const fingerprintFields = new Set(["baseUrl", "apiKey", "protocol", "providerKind", "headers", "clearSecret", "models"]);
    function resetProbe() {
      revision++;
      const result = panel.querySelector("[data-use-model-probe]");
      if (result) {
        result.hidden = true;
        panel.querySelector("[data-model-probe-result]").textContent = "";
      }
    }
    form.addEventListener("input", event => {
      if (fingerprintFields.has(event.target.name)) resetProbe();
    });
    form.querySelector("[data-add-manual-model]").addEventListener("click", () => {
      try { commitManual(); form.querySelector("[data-manual-model-error]").textContent = ""; }
      catch (error) { form.querySelector("[data-manual-model-error]").textContent = error.message; }
    });
    field.addEventListener("input", render);
    preferred.addEventListener("change", render);
    render();
    return { isEnabled, render, commitManual, resetProbe, apply: models => applyEnabled(models, enabled).map(model =>
      ({ ...model, capabilities: { ...model.capabilities, ...capabilities.get(model.modelId) } })), dispose() { disposed = true; } };
  }
  return { rows, applyEnabled, mount };
});
