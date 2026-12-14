(function (root) {
  "use strict";
  const { tr } = root.CopilotBYOKManagerI18n;

  function routeNote(note) {
    switch (note) {
      case "invalidEndpoint": return tr("请填写可用的 HTTPS 地址，或本机 HTTP 地址，并核对协议。");
      case "protocolMismatch": return tr("此推理路径与所选协议不匹配。");
      case "cliUseBase": return tr("请填写 API 基址。CLI 会追加推理路径；Messages 基址应省去末尾的 /v1。");
      case "jetBrainsQuery": return tr("JetBrains 需要不带查询参数的地址。Azure 可使用 /openai/v1 基址。");
      case "jetBrainsRewrite": return tr("JetBrains 会改写此路径。请选择兼容的版本化地址，或填写与协议匹配的完整推理路径。");
      case "queryHidden": return tr("地址包含查询参数，请按供应商文档检查。");
      case "azureDeployment": return tr("此 Azure 地址取决于部署方式。请核对部署名称与 API 版本。");
      case "replaceAzureResource": return tr("请把示例地址中的 your-resource 换成资源名称。");
      default: return "";
    }
  }

  function mount(form, { invoke, native, surfaceName, onApplied }) {
    const { providerTemplate, name, baseUrl, protocol, providerKind, headers, apiKey } = form.elements;
    const apply = form.querySelector("[data-apply-provider-template]");
    const templateStatus = form.querySelector("[data-provider-template-status]");
    const routes = form.querySelector("[data-provider-routes]");
    const routeStatus = form.querySelector("[data-provider-route-status]");
    const routeList = form.querySelector("[data-provider-route-list]");
    const surfaces = { vscode: "vs-code-copilot", cli: "copilot-cli", jetbrains: "jetbrains-copilot" };
    let disposed = false, revision = 0, timer;
    let templates = [];

    function showRoutes(result) {
      routeStatus.textContent = Object.values(result).some(route => route.note)
        ? tr("请查看应用地址提示。") : "";
      routeList.replaceChildren();
      for (const [target, kind] of Object.entries(surfaces)) {
        const route = result[target];
        const row = document.createElement("div");
        const label = document.createElement("dt");
        const details = document.createElement("dd");
        label.textContent = surfaceName(kind);
        if (route.url) {
          const code = document.createElement("code");
          code.textContent = route.url;
          details.append(code);
        }
        if (route.note) {
          const note = document.createElement("small");
          note.textContent = routeNote(route.note);
          details.append(note);
        }
        row.append(label, details);
        routeList.append(row);
      }
    }

    function updateRoutes() {
      clearTimeout(timer);
      const current = ++revision;
      const endpoint = baseUrl.value.trim();
      routes.hidden = !endpoint;
      routeList.replaceChildren();
      routeStatus.textContent = "";
      if (!endpoint) return;
      if (!native) {
        routeStatus.textContent = tr("在桌面版查看各应用的实际请求地址。");
        return;
      }
      timer = setTimeout(async () => {
        try {
          const result = await invoke("describe_provider_routes", {
            baseUrl: endpoint, protocol: protocol.value, providerKind: providerKind.value,
          });
          if (!disposed && current === revision) showRoutes(result);
        } catch {
          if (!disposed && current === revision) routeStatus.textContent = tr("暂时无法计算应用地址。");
        }
      }, 160);
    }

    if (providerTemplate) {
      function updateTemplate() {
        apply.disabled = !providerTemplate.value || Boolean(apiKey.value);
        templateStatus.textContent = providerTemplate.value && apiKey.value
          ? tr("清空当前密钥后再使用模板。") : "";
      }
      const catalog = native ? invoke("get_provider_templates")
        : fetch("./provider-presets.json").then(response => response.json());
      catalog.then(entries => {
        if (disposed) return;
        templates = entries;
        for (const entry of templates) {
          const option = document.createElement("option");
          option.value = entry.id;
          option.textContent = entry.name;
          providerTemplate.append(option);
        }
        providerTemplate.disabled = false;
      }).catch(() => {
        if (!disposed) templateStatus.textContent = tr("暂时无法加载供应商模板。");
      });
      providerTemplate.addEventListener("change", updateTemplate);
      apiKey.addEventListener("input", updateTemplate);
      apply.addEventListener("click", () => {
        const entry = templates.find(item => item.id === providerTemplate.value);
        if (!entry || apiKey.value) return;
        // Change the draft without triggering discovery on the preset hostname.
        name.value = entry.name;
        baseUrl.value = entry.baseUrl;
        protocol.value = entry.protocol;
        providerKind.value = entry.providerKind;
        headers.value = Object.entries(entry.headers).map(([key, value]) => `${key}: ${value}`).join("\n");
        onApplied();
        name.dispatchEvent(new Event("input", { bubbles: true }));
        updateRoutes();
      });
    }
    for (const field of [baseUrl, protocol, providerKind]) {
      field.addEventListener("input", updateRoutes);
      field.addEventListener("change", updateRoutes);
    }
    updateRoutes();
    return { dispose() { disposed = true; clearTimeout(timer); } };
  }
  root.CopilotBYOKManagerProviderTemplates = { mount };
})(globalThis);
