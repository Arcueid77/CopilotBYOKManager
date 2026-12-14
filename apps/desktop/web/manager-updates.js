(function (root, factory) {
  const api = factory(typeof module === "object" && module.exports ? require("./core-ui.js") : root.CopilotBYOKManagerCore);
  if (typeof module === "object" && module.exports) module.exports = api;
  else root.CopilotBYOKManagerUpdates = api;
})(globalThis, function (core) {
  "use strict";
  // Rust owns eligibility, cadence, package identity and one-use plan expiry.
  // Only the shell knows whether a draft or review is open.
  function create({ data, invoke, render, idle, apply, saveFailed,
      now = Date.now, later = setTimeout, cancel = clearTimeout }) {
    const busy = () => data.updatePreferencesBusy || ["checking", "updating", "starting"].includes(data.managerUpdate?.status);
    let timer, queued = false, noticeAt = null, retryAfter = 0;

    function clearNotice() {
      noticeAt = null;
      data.updateNotice = false;
    }

    function defer() {
      queued = false;
      clearNotice();
      render();
      tick();
    }

    function eligible() {
      const prefs = data.updatePreferences, update = data.managerUpdate;
      return prefs?.canAutoInstall === true && prefs.autoInstall === true &&
        update?.status === "done" && update.offer?.install === false && update.offer.planId &&
        (!update.scheduled || prefs.autoCheck) && core.managerReleaseUrl(update);
    }

    function expired() {
      const elapsed = now() - data.managerUpdate.checkedAt;
      return elapsed < 0 || elapsed >= 15 * 60000;
    }

    function tick() {
      cancel(timer);
      if (busy()) return;
      const prefs = data.updatePreferences;
      if (queued && eligible()) {
        if (!idle()) {
          if (data.updateNotice) { clearNotice(); render(); }
          timer = later(tick, 5000);
          return;
        }
        if (expired()) {
          // A long edit can outlive a plan. Only refresh in the background
          // when both switches are enabled. A new offer gets its own notice.
          data.managerUpdate.offer = null;
          if (prefs.autoCheck) void check(true);
          else defer();
          return;
        }
        if (noticeAt === null) {
          noticeAt = now();
          data.updateNotice = true;
          render();
        }
        const remaining = noticeAt + 15000 - now();
        if (remaining > 0) {
          timer = later(tick, Math.min(remaining, 1000));
          return;
        }
        install(true);
        return;
      }
      if (prefs?.autoCheck) {
        const wait = Math.max(retryAfter, prefs.nextCheckAt * 1000) - now();
        if (wait <= 0) void check(true);
        else timer = later(tick, Math.min(wait, 60000));
      }
    }

    function activity() {
      if (noticeAt !== null) noticeAt = now();
    }

    async function readPreferences() {
      try { data.updatePreferences = await invoke("get_manager_update_preferences"); }
      catch { data.updatePreferences = null; }
    }

    async function start() {
      data.updatePreferencesBusy = true;
      await readPreferences();
      const last = data.updatePreferences?.last;
      // An observation can restore the notification, never an installation plan.
      if (last) data.managerUpdate = last.failed
        ? { status: "failed", retryAt: last.retryAt }
        : { status: "done", availableVersion: last.availableVersion };
      data.updatePreferencesBusy = false;
      render();
      tick();
    }

    async function toggle(preference) {
      const prefs = data.updatePreferences;
      if (busy() || !prefs || !["autoCheck", "autoInstall"].includes(preference) ||
          (preference === "autoInstall" && !prefs.canAutoInstall)) return;
      data.updatePreferencesBusy = true;
      render();
      try {
        data.updatePreferences = await invoke("set_manager_update_preference", { preference, enabled: !prefs[preference] });
        if (!eligible()) { queued = false; clearNotice(); }
        else if (preference === "autoInstall") queued = true;
      } catch {
        await readPreferences();
        queued = false;
        clearNotice();
        saveFailed();
      } finally {
        data.updatePreferencesBusy = false;
        render();
        tick();
      }
    }

    async function check(scheduled = false) {
      if (busy() || (scheduled && !data.updatePreferences?.autoCheck)) return;
      cancel(timer);
      queued = false;
      clearNotice();
      const previous = data.managerUpdate;
      data.managerUpdate = { status: "checking" };
      render();
      let result, failure;
      try { result = await invoke("check_manager_update", { automatic: scheduled }); }
      catch (error) { failure = error; }
      await readPreferences();
      if (result) {
        data.managerUpdate = { status: "done", availableVersion: result.availableVersion,
          offer: result.offer, scheduled, checkedAt: now() };
        queued = Boolean(eligible());
      } else if (result === null && scheduled) {
        data.managerUpdate = previous;
      } else {
        data.managerUpdate = { status: "failed", error: failure, retryAt: data.updatePreferences?.last?.retryAt };
      }
      // Even a busy or unavailable settings store must not cause a retry loop.
      retryAfter = now() + 60000;
      render();
      tick();
    }

    function install(automatic = false) {
      const update = data.managerUpdate;
      if (busy() || update?.status !== "done" || !update.offer?.planId || !core.managerReleaseUrl(update) ||
          (automatic && (!eligible() || !idle()))) return;
      queued = false;
      cancel(timer);
      clearNotice();
      if (expired()) {
        update.offer = null;
        if (automatic && !data.updatePreferences.autoCheck) defer();
        else void check(automatic);
        return;
      }
      apply(automatic);
    }

    return Object.freeze({ start, toggle, check, install, defer, tick, activity });
  }
  return { create };
});
