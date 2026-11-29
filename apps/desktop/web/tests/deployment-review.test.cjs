const { test } = require("node:test");
const assert = require("node:assert/strict");
require("../i18n.js").setLocale("en", { persist: false });
const { createSession } = require("../deployment-review.js");

test("apply submits only the exact reviewed ID and confirmation, then discards it", async () => {
  const calls = [];
  const session = createSession(async (command, args) => {
    calls.push({ command, args });
    return command === "preview_deployment" ? { id: "reviewed-id", operations: [] } : {};
  });
  await session.preview("connection", ["target"]);
  await session.apply();
  assert.deepEqual(calls[1], {
    command: "apply_deployment_plan",
    args: { planId: "reviewed-id", confirmed: true },
  });
  await assert.rejects(session.apply(), /Preview/);
  assert.equal(calls.length, 2);
});

test("a failed apply cannot replay its preview", async () => {
  const session = createSession(async (command) => {
    if (command === "preview_deployment") return { id: "one" };
    throw new Error("PlanChanged");
  });
  await session.preview("c", ["t"]);
  await assert.rejects(session.apply(), /PlanChanged/);
  assert.equal(session.plan, null);
  assert.equal(session.busy, false);
  await assert.rejects(session.apply(), /Preview/);
});

test("selection changes invalidate both a ready preview and a late response", async () => {
  let resolve;
  const discarded = [];
  const session = createSession((command, args) => {
    if (command === "discard_deployment_preview") { discarded.push(args.planId); return; }
    return new Promise(done => { resolve = done; });
  });
  const pending = session.preview("c", ["old-target"]);
  session.invalidate();
  resolve({ id: "stale" });
  assert.equal(await pending, null);
  await assert.rejects(session.apply(), /Preview/);
  const ready = session.preview("c", ["new-target"]);
  resolve({ id: "ready" });
  await ready;
  session.invalidate();
  await assert.rejects(session.apply(), /Preview/);
  assert.deepEqual(discarded, ["stale", "ready"]);
});

test("duplicate preview and apply clicks cannot start concurrent requests", async () => {
  let resolve;
  let calls = 0;
  const session = createSession(() => {
    calls += 1;
    return new Promise((done) => { resolve = done; });
  });
  const preview = session.preview("c", ["t"]);
  await assert.rejects(session.preview("c", ["t"]), /in progress/);
  resolve({ id: "one" });
  await preview;
  const apply = session.apply();
  await assert.rejects(session.apply(), /in progress/);
  resolve({});
  await apply;
  assert.equal(calls, 2);
});

test("unchecking a target discards its plan and retry obtains a new scoped plan with fresh confirmation", async () => {
  const calls = [];
  let generated = 0;
  const session = createSession(async (command, args) => {
    calls.push({ command, args });
    if (command === "preview_deployment") return { id: `plan-${++generated}` };
    if (args.planId === "plan-2") return { records: [{ status: "applied" }, { status: "skipped" }] };
    if (command === "apply_deployment_plan") throw new Error("PlanChanged");
  });
  await session.preview("connection", ["good", "blocked"]);
  session.invalidate();
  await Promise.resolve();
  await session.preview("connection", ["good"], ["blocked"]);
  await session.apply();
  await assert.rejects(session.apply(), /Preview/);
  await session.preview("connection", ["blocked"]);
  await assert.rejects(session.apply({ overwriteLocallyModified: true, appScopeConfirmed: true, appModelReferencesResolved: true }), /PlanChanged/);
  assert.deepEqual(calls, [
    { command: "preview_deployment", args: { connectionId: "connection", targetIds: ["good", "blocked"] } },
    { command: "discard_deployment_preview", args: { planId: "plan-1" } },
    { command: "preview_deployment", args: { connectionId: "connection", targetIds: ["good"], excludedTargetIds: ["blocked"] } },
    { command: "apply_deployment_plan", args: { planId: "plan-2", confirmed: true } },
    { command: "preview_deployment", args: { connectionId: "connection", targetIds: ["blocked"] } },
    { command: "apply_deployment_plan", args: { planId: "plan-3", confirmed: true, overwriteLocallyModified: true, appScopeConfirmed: true, appModelReferencesResolved: true } },
  ]);
  assert.equal(session.plan, null);
});
