const { test } = require("node:test");
const assert = require("node:assert/strict");
const i18n = require("../i18n.js");
const clients = require("../client-presentation.js");
const manager = require("../manager-ui.js");
const workspace = require("../workspace-ui.js");
const { diffEntries, targetSelected } = require("../inline-deployment.js");

const connection = { id: "provider", name: "Provider <one>", baseUrl: "https://example.invalid/v1", protocol: "responses", enabled: true, models: [{ enabled: true }] };
const target = (id, kind = "vs-code-copilot") => ({ id, name: id, kind, detected: true, supportsWrite: true, status: "available" });
const app = target("app", "github-copilot-app");
const local = target("local", "copilot-cli");
const current = target("current", "jetbrains-copilot");
const pending = target("pending");
const source = (syncState, extra) => ({ connectionId: "provider", modelCount: 1, syncState, ...extra });
const configuration = (target, source, state = "available") => ({ targetId: target.id, state, sources: [source] });
const snapshot = {
  connections: [connection], clients: [pending, local, current, app], deployments: [],
  clientConfigurations: [
    configuration(pending, source("needsUpdate")), configuration(local, source("locallyModified")),
    configuration(current, source("current")), configuration(app, source("unknown", { notObserved: true, appSyncPhase: "pendingAppExit" }), "unavailable"),
  ],
};

test("provider, overview and Apps highlight changes and show the same update entry", () => {
  for (const locale of ["en", "zh-CN"]) {
    i18n.setLocale(locale, { persist: false });
    const expected = locale === "en"
      ? [/Update available/, /Locally modified/, /Waiting for Copilot App to close/]
      : [/有待发布的变更/, /客户端有本地修改/, /等待关闭 Copilot App/];
    const views = [
      workspace.providerDetail(connection, snapshot, {}, true),
      workspace.overview(snapshot, {}, true),
      workspace.appRows(snapshot, {}, true, new Set(), client => workspace.instanceCard(client, snapshot, {}, true)),
    ];
    for (const view of views) {
      assert.match(view, /data-action="review-provider-updates" data-id="provider"/);
      assert.doesNotMatch(view, /Provider <one>/);
      assert.doesNotMatch(view, /Up to date|配置已是最新/);
      for (const label of expected) assert.match(view, label);
    }
  }
  assert.deepEqual(new Set(clients.affectedTargets("provider", snapshot).map(client => client.id)), new Set([pending.id, local.id, app.id]));
  assert.equal(clients.configurationState(app, snapshot).sources.length, 0);
  assert.equal(manager.pendingUpdates({ ...snapshot, deploymentRecovery: "recovery" }).length, 0);
});

test("publication, update and retry defaults require an explicit selection to overwrite local changes", () => {
  const decorated = snapshot.clients.map(client => ({ ...client, syncSource: clients.syncSource(client, snapshot, connection.id) }));
  assert.deepEqual(decorated.filter(client => targetSelected(client, null, "update")).map(client => client.id), [pending.id]);
  assert.deepEqual(decorated.filter(client => targetSelected(client, null, "publish")).map(client => client.id), [pending.id, current.id, app.id]);
  assert.deepEqual(decorated.filter(client => targetSelected(client, [local.id, pending.id], "retry")).map(client => client.id), [pending.id]);
  assert.equal(targetSelected({ ...app, manualApp: true }, [app.id], "publish"), false);
  assert.equal(targetSelected({ ...pending, detected: false }, [pending.id], "retry"), false);
});

test("a read-only App catalog stays configured on every page, independently of write scope", () => {
  const configured = configuration(app, source("current", { name: "Observed provider", appSyncPhase: "unsafePermissions" }));
  configured.writeBlocker = "unsafeClientPermissions";
  configured.sources.push({ name: "Manual <provider>", modelCount: 2 });
  const state = { ...snapshot, clients: [app], clientConfigurations: [configured] };
  const enabled = { appSync: { enabled: true, reviewSupported: true } };
  for (const locale of ["en", "zh-CN"]) {
    i18n.setLocale(locale, { persist: false });
    assert.equal(clients.configurationState(app, state, enabled).state, "configured");
    for (const view of [workspace.overviewRows(state, enabled, true), workspace.instanceCard(app, state, enabled, true)]) {
      assert.match(view, /Observed provider/);
      assert.match(view, /Manual &lt;provider&gt;/);
      assert.match(view, locale === "en" ? /File permissions block sync/ : /同步受文件权限限制/);
      assert.doesNotMatch(view, /Sync pending|配置读取失败|检测不可用/);
    }
    const target = clients.publicationTarget(app, state, enabled);
    assert.equal(target.writeBlocker, "unsafeClientPermissions");
    assert.equal(targetSelected(target, null, "publish"), false);
    assert.equal(targetSelected(target, [app.id], "retry"), true);
    const off = { appSync: { enabled: false } };
    assert.equal(clients.publicationTarget(app, state, off).supportsWrite, false);
    assert.equal(clients.configurationState(app, state, off).state, "configured");
  }
  const unreadable = { ...state, clientConfigurations: [{ targetId: app.id, state: "unavailable", issue: "unsafePermissions", sources: [] }] };
  const failed = clients.configurationState(app, unreadable, enabled);
  assert.equal(failed.state, "unavailable");
  assert.match(failed.detail, /权限/);
  assert.equal(clients.configurationState(app, { ...state, clientConfigurations: [{ targetId: app.id, state: "available", sources: [] }] }).state, "empty");
  const historyOnly = configuration(app, source("unknown", { notObserved: true }));
  const history = { ...state, clientConfigurations: [historyOnly] };
  assert.equal(clients.configurationState(app, history).state, "recordOnly");
  assert.match(workspace.overviewRows(history, {}, true), /待重新发布/);
  assert.match(workspace.appRows(history, enabled, true, new Set(), (client, single) =>
    workspace.instanceCard(client, history, enabled, true, undefined, single)), /data-action="deploy-client"[^>]*>重新发布到此实例/);
  historyOnly.state = "unavailable";
  assert.equal(clients.configurationState(app, history).state, "unavailable");
});

test("missing publication baselines leave matching configurations quiet and surface real differences", () => {
  for (const locale of ["zh-CN", "en"]) {
    i18n.setLocale(locale, { persist: false });
    const legacy = source("unknown", { legacyComparison: "matchesSaved" });
    const state = { ...snapshot, clientConfigurations: snapshot.clients.map(target => configuration(target,
      target === app ? source("current", { appSyncPhase: "syncedConfiguration" }) : legacy)) };
    assert.equal(manager.syncBadge(legacy), "");
    assert.equal(manager.syncBadge(legacy, { includeCurrent: true }), "");
    assert.equal(manager.pendingUpdates(state).length, 0);
    for (const client of state.clients) assert.equal(clients.configurationState(client, state).state, "configured");
    for (const html of [workspace.overviewRows(state, {}), workspace.appRows(state, {}, true, new Set(), client => workspace.instanceCard(client, state, {}, true)), workspace.providerDetail(connection, state, {}, true)]) {
      assert.doesNotMatch(html, /同步状态待核对|Sync status unknown|data-sync-state=|review-provider-updates/);
      assert.match(html, /Provider &lt;one&gt;|GitHub Copilot/);
    }
    assert.match(manager.syncBadge(clients.syncSource(app, state, connection.id), { includeCurrent: true }), locale === "en" ? /Up to date/ : /配置已是最新/);
    const conflict = source("current", { appSyncPhase: "conflict" });
    assert.match(manager.syncBadge(conflict), locale === "en" ? /Configuration conflict/ : /配置有冲突/);
    for (const comparison of ["differsFromSaved", "savedSettingsChanged"]) {
      const changed = { ...legacy, legacyComparison: comparison };
      assert.equal(clients.needsReview(changed), true);
      assert.ok(clients.syncLabel(changed));
    }
  }
});

test("shared provider rows merge matching profiles and keep a differing legacy profile visible", () => {
  i18n.setLocale("en", { persist: false });
  const profiles = ["stable", "insiders"].map(edition => target(`vscode:${edition}:default`));
  const old = source("unknown", { legacyComparison: "matchesSaved" });
  const state = { ...snapshot, clients: profiles, clientConfigurations: [configuration(profiles[0], source("current")), configuration(profiles[1], old)] };
  const rowCount = () => workspace.overviewRows(state, {}).match(/class="roster-provider"/g)?.length;
  assert.equal(rowCount(), 1);
  old.legacyComparison = "differsFromSaved";
  assert.equal(rowCount(), 2);
  assert.match(workspace.overviewRows(state, {}), /Differs from saved settings/);
});

test("semantic review renders only allowlisted booleans and bounded counts in both languages", () => {
  const diff = { endpointChanged: true, protocolChanged: true, nameChanged: true, modelsAdded: 2, modelsRemoved: 1, modelsChanged: 3, credentialChanged: true, headers: "SECRET-FIXTURE", providerAdded: "SECRET-FIXTURE" };
  for (const locale of ["en", "zh-CN"]) {
    i18n.setLocale(locale, { persist: false });
    const entries = diffEntries(diff), lines = entries.map(entry => entry.label);
    assert.equal(lines.length, 7);
    assert.equal(entries.reduce((n, entry) => n + entry.count, 0), 10);
    assert.doesNotMatch(lines.join(" "), /SECRET-FIXTURE/);
    assert.match(lines.join(" "), locale === "en" ? /API key changed/ : /API 密钥变更/);
  }
  assert.deepEqual(diffEntries({ modelsAdded: 999, modelsRemoved: "2", modelsChanged: -1 }), []);
});

test("recent results retry unresolved targets individually and preserve remaining failures across retries", () => {
  i18n.setLocale("en", { persist: false });
  const record = (target, status, extra) => ({ planId: "batch", connectionId: "provider", targetId: target.id, status, targetKind: target.kind, createdAt: "2026-11-28T01:00:00Z", ...extra });
  const records = [record(pending, "applied"), record(local, "skipped", { blocker: "notSelected" }), record(app, "failed"), record(current, "failed", { purpose: "revokeApp" })];
  const before = { ...snapshot, deployments: records };
  assert.deepEqual(manager.retryTargets(before, "batch", "provider"), [local.id, app.id]);
  const markup = manager.lastResult(before, true);
  assert.match(markup, /Retry pending or failed targets/);
  assert.match(markup, /data-client-id="local"/);
  assert.match(markup, /Skipped this time/);
  assert.doesNotMatch(markup, /data-client-id="pending"/);
  const after = { ...before, deployments: [record(local, "applied", { planId: "retry", createdAt: "2026-11-28T01:01:00Z" }), ...records] };
  assert.deepEqual(manager.retryTargets(after, "retry", "provider"), [app.id]);
  assert.deepEqual(manager.retryTargets({ ...after, deploymentRecovery: "reconcile first" }, "retry", "provider"), []);
});
