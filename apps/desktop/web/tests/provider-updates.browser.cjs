const assert = require("node:assert/strict");

async function checkProviderUpdates(browser, url, errors) {
  const page = await browser.newPage({ locale: "en-US", viewport: { width: 1180, height: 760 } });
  await page.route("**/*", route => route.request().url().startsWith(url + "/") ? route.continue() : route.abort());
  page.on("pageerror", error => errors.push(String(error)));
  const records = () => page.evaluate(() => JSON.parse(sessionStorage.getItem("copilot-byok-manager-demo")).deployments);
  const cli = "copilot-cli:user-environment";
  const needsUpdate = "vscode:insiders:default";
  try {
    await page.goto(url);
    const reminder = page.locator(".pending-provider");
    await reminder.getByRole("heading", { name: "OpenRouter", exact: true }).waitFor();
    assert.match(await reminder.innerText(), /VS Code Insiders · Default profile\s+Update available/);
    assert.match(await reminder.innerText(), /CLI\s+Locally modified/);
    assert.equal(await page.locator('[data-action="publish-config"]:visible').count(), 1);
    const cliCheckbox = page.locator(`#inline-deployment input[value="${cli}"]`);
    const localCard = page.locator(`.manager-target:has(input[value="${cli}"])`);
    const reviewTargets = checked => page.locator(`#inline-deployment input[name="deployment-target"]${checked ? ":checked" : ""}`)
      .evaluateAll(inputs => inputs.map(input => input.value));
    const close = () => page.locator(".modal-header [data-modal-close]").click();

    await page.locator("#overview-publish-button").click();
    assert.equal(await cliCheckbox.isChecked(), false);
    assert.equal(await page.locator(`#inline-deployment input[value="${needsUpdate}"]`).isChecked(), true);
    await localCard.getByText("Locally modified", { exact: true }).waitFor();
    const manualCard = page.locator('.manager-target:has([value="github-copilot-app:local"])');
    assert.equal(await manualCard.locator("input").isDisabled(), true);
    await manualCard.getByText("Manual setup · Excluded from automatic publishing", { exact: true }).waitFor();
    await close();

    await page.locator('#primary-nav [data-route="connections"]').click();
    await page.locator('#content[data-route="connections"]').waitFor();
    const detail = page.locator("[data-provider-detail]");
    for (const state of ["needsUpdate", "locallyModified"]) await detail.locator(`[data-sync-state="${state}"]`).waitFor();
    assert.equal(await detail.locator('[data-sync-state="current"]').count(), 0);
    await page.locator('#primary-nav [data-route="overview"]').click();
    await reminder.locator('[data-action="review-provider-updates"]').click();
    assert.equal(await page.locator("#modal-context").innerText(), "OpenRouter · 2 instances to review");
    const shortDiff = page.locator("#deployment-preview > .deployment-diffs");
    await shortDiff.getByText("Models added: 1", { exact: true }).waitFor();
    await shortDiff.getByText("Model catalog", { exact: true }).waitFor();
    assert.match(await shortDiff.innerText(), /VS Code Insiders/);
    assert.equal(await page.locator('#inline-deployment [data-sync-state="current"]').innerText(), "Up to date");
    assert.deepEqual(await reviewTargets(true), [needsUpdate]);
    const overwriteHint = localCard.locator("[data-target-overwrite]");
    assert.equal(await overwriteHint.isVisible(), false);
    await page.emulateMedia({ colorScheme: "dark" });
    assert.equal(await shortDiff.isVisible(), true);
    assert.deepEqual(await reviewTargets(true), [needsUpdate]);
    const language = await page.locator("#interface-language").evaluate(select => {
      select.value = "zh-CN";
      select.dispatchEvent(new Event("change"));
      return select.value;
    });
    assert.equal(language, "en");
    assert.equal(await shortDiff.isVisible(), true);
    assert.deepEqual(await reviewTargets(true), [needsUpdate]);
    await cliCheckbox.check();
    assert.equal(await overwriteHint.isVisible(), true);
    assert.match(await overwriteHint.innerText(), /requires confirmation to overwrite local edits/);
    await page.locator("[data-overwrite-local]").waitFor();
    assert.equal(await page.locator("#apply-deployment").isDisabled(), true);

    await cliCheckbox.uncheck();
    assert.equal(await overwriteHint.isVisible(), false);
    await page.locator("[data-overwrite-local]").waitFor({ state: "hidden" });
    await page.locator("#apply-deployment").click();
    await page.locator(".modal").waitFor({ state: "detached" });
    await page.locator('#primary-nav [data-route="connections"]').click();
    const retry = page.locator(`[data-action="retry-publication"][data-client-id="${cli}"]`);
    await retry.waitFor();
    const batch = await records();
    assert.deepEqual(batch.map(record => [record.targetId, record.status]), [[needsUpdate, "applied"], [cli, "skipped"]]);
    await retry.click();
    await cliCheckbox.waitFor();
    assert.equal(await page.locator("#modal-context").innerText(), "OpenRouter · 1 instance to review");
    assert.deepEqual(await reviewTargets(false), [cli]);
    assert.deepEqual(await reviewTargets(true), []);
    await cliCheckbox.check();
    await page.locator("[data-overwrite-local]").waitFor();
    await page.locator("[data-overwrite-local]").check();
    await page.locator("#apply-deployment").click();
    await retry.waitFor({ state: "hidden" });
    const [result] = await records();
    assert.notEqual(result.planId, batch[0].planId);
    assert.equal(result.targetId, cli);
    assert.equal(result.status, "applied");

    await page.evaluate(targetId => {
      const key = "copilot-byok-manager-demo";
      const saved = JSON.parse(sessionStorage.getItem(key));
      const { demoLive } = saved.clientConfigurations.find(item => item.targetId === targetId).sources[0];
      Object.assign(demoLive, { name: "Local name", endpoint: "https://changed.example.invalid/v1", protocol: "responses" });
      sessionStorage.setItem(key, JSON.stringify(saved));
    }, cli);
    await page.reload();
    await reminder.locator('[data-action="review-provider-updates"]').click();
    await cliCheckbox.check();
    await page.locator("[data-overwrite-local]").waitFor();
    const longDiff = page.locator(".deployment-write-details .deployment-diffs");
    assert.equal(await longDiff.isVisible(), false);
    await page.locator(".deployment-write-details > summary").click();
    const fields = await longDiff.innerText();
    for (const field of [/endpoint/i, /protocol/i, /name/i]) assert.match(fields, field);
    assert.equal(await page.locator("#apply-deployment").isDisabled(), true);
  } finally {
    await page.close();
  }
}

module.exports = { checkProviderUpdates };
