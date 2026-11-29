/* The reviewed plan is single-use in the UI as well as in native memory. */
((scope) => {
  "use strict";
  const i18n = typeof module === "object" && module.exports ? require("./i18n.js") : globalThis.CopilotBYOKManagerI18n;
  const tr = i18n.t;

  function createSession(invoke) {
    let plan = null;
    let busy = false;
    let generation = 0;
    function discard(review) {
      if (review?.id) void Promise.resolve().then(() => invoke("discard_deployment_preview", { planId: review.id })).catch(() => {});
    }
    return {
      get plan() { return plan; },
      get busy() { return busy; },
      invalidate() {
        generation += 1;
        discard(plan);
        plan = null;
      },
      async preview(connectionId, targetIds, excludedTargetIds = []) {
        if (busy) throw new Error(tr("A deployment request is already in progress"));
        discard(plan);
        plan = null;
        const request = ++generation;
        busy = true;
        try {
          const result = await invoke("preview_deployment", {
            connectionId, targetIds,
            ...(excludedTargetIds.length ? { excludedTargetIds } : {}),
          });
          if (request === generation) plan = result;
          else discard(result);
          return plan;
        } catch (error) {
          if (request === generation) throw error;
          return null;
        } finally {
          busy = false;
        }
      },
      async apply(options = {}) {
        if (busy) throw new Error(tr("A deployment request is already in progress"));
        if (!plan) throw new Error(tr("Preview the current selection before applying it"));
        const planId = plan.id;
        // Even a failed/uncertain native call consumes the UI preview. Never retry it.
        plan = null;
        generation += 1;
        busy = true;
        try {
          return await invoke("apply_deployment_plan", {
            planId, confirmed: true,
            ...(options.appModelReferencesResolved === true ? { appModelReferencesResolved: true } : {}),
            ...(options.appScopeConfirmed === true ? { appScopeConfirmed: true } : {}),
            ...(options.appStorageProtectionConfirmed === true ? { appStorageProtectionConfirmed: true } : {}),
            ...(options.appRecreationConfirmed === true ? { appRecreationConfirmed: true } : {}),
            ...(options.overwriteLocallyModified === true ? { overwriteLocallyModified: true } : {}),
          });
        } finally {
          busy = false;
        }
      },
    };
  }

  if (typeof module !== "undefined" && module.exports) module.exports = { createSession };
  else scope.CopilotBYOKManagerDeploymentReview = { createSession };
})(globalThis);
