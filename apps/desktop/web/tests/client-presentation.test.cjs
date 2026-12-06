const test = require("node:test");
const assert = require("node:assert/strict");
const i18n = require("../i18n.js");
const clients = require("../client-presentation.js");
i18n.setLocale("zh-CN", { persist: false });
const target = (id, extra = {}) => ({ id, name: id, kind: "jetbrains-copilot", detected: true, supportsWrite: true, status: "available", ...extra });

test("supported configured apps precede unconfigured, unsupported, disabled, unknown and missing apps", () => {
  const snapshot = {
    clients: [target("missing", { detected: false, supportsWrite: false, status: "not-installed" }), target("configured"), target("unconfigured"), target("unsupported", { supportsWrite: false }), target("changed"), target("disabled", { detected: false, supportsWrite: false, status: "read-only" }), target("unknown", { detected: false, supportsWrite: false, status: "error" })],
    clientConfigurations: [{ targetId: "configured", state: "available", sources: [{ name: "Current", modelCount: 2 }] }, { targetId: "changed", state: "unavailable", sources: [] }],
  };
  const original = snapshot.clients.slice();
  assert.deepEqual(clients.ordered(snapshot).map(client => client.id), ["configured", "changed", "unconfigured", "unsupported", "disabled", "unknown", "missing"]);
  assert.deepEqual(snapshot.clients, original);
  assert.equal(clients.sources(snapshot.clients[4], snapshot).length, 0);
  snapshot.clientConfigurations[0].sources[0].modelCount = 0;
  assert.equal(clients.sources(snapshot.clients[1], snapshot).length, 1);
  delete snapshot.clientConfigurations;
  assert.equal(clients.sources(snapshot.clients[1], snapshot).length, 0);
});

test("Agents is hidden only when the same edition's Chat actually shares its writable catalog", () => {
  const chat = target("vscode:stable:default", { kind: "vs-code-copilot", name: "Visual Studio Code · Default", path: "same.json" });
  const agents = { ...chat, id: "vscode:stable:profile:builtin/agents", name: "Visual Studio Code · Agents" };
  assert.deepEqual(clients.visible([agents, chat]), [chat]);
  assert.equal(clients.name(chat), "GitHub Copilot · VS Code · 默认配置文件");
  assert.equal(clients.name({ ...chat, id: "vscode:insiders:default" }), "GitHub Copilot · VS Code Insiders · 默认配置文件");
  for (const separate of [{ ...agents, path: "independent.json" }, { ...agents, supportsWrite: false }, { ...agents, detected: false }, { ...agents, id: "vscode:insiders:profile:builtin/agents" }]) assert.equal(clients.visible([chat, separate]).length, 2);
  assert.deepEqual(clients.visible([agents]), [agents]);
  const named = { ...chat, id: "vscode:stable:profile:work", name: "Visual Studio Code · Work <team>" };
  assert.equal(clients.name(named), "GitHub Copilot · VS Code · Work <team>");
  const insiders = { ...chat, id: "vscode:insiders:default" };
  assert.deepEqual(clients.ordered({ clients: [named, insiders, chat] }).map(client => client.id),
    [chat.id, named.id, insiders.id]);
});

test("an unreadable configuration, disabled installation and unsupported format stay distinct", () => {
  const snapshot = { connections: [] };
  assert.equal(clients.configurationState(target("unsupported", { supportsWrite: false }), snapshot).state, "unsupported");
  assert.equal(clients.configurationState(target("disabled", { detected: false, status: "read-only" }), snapshot).state, "disabled");
  assert.equal(clients.configurationState(target("missing", { detected: false, status: "not-installed" }), snapshot).state, "missing");
  assert.equal(clients.configurationState(target("unknown", { detected: false, status: "error" }), snapshot).state, "unavailable");
});

test("all application names share one surface naming policy and preserve instance data", () => {
  for (const locale of ["zh-CN", "en"]) {
    i18n.setLocale(locale, { persist: false });
    for (const [kind, platform] of [["vs-code-copilot", "VS Code"], ["copilot-cli", "CLI"], ["github-copilot-app", "App"], ["jetbrains-copilot", "JetBrains"]]) {
      assert.equal(clients.surfaceName(kind), `GitHub Copilot · ${platform}`);
    }
    assert.equal(clients.name(target("app", { kind: "github-copilot-app", name: "GitHub Copilot app" })), "GitHub Copilot · App");
    assert.equal(clients.name(target("ide", { name: "PyCharm 2026.2 · Copilot" })), "GitHub Copilot · JetBrains · PyCharm 2026.2");
    const named = target("vscode:stable:profile:work", { kind: "vs-code-copilot", name: "Visual Studio Code · My <team>" });
    assert.equal(clients.name(named), "GitHub Copilot · VS Code · My <team>");
    assert.equal(named.name, "Visual Studio Code · My <team>");
  }
});
