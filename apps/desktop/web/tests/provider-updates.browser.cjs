const assert = require("node:assert/strict");

async function checkProviderUpdates(browser, url, errors) {
  const page = await browser.newPage({ locale: "en-US", viewport: { width: 1180, height: 760 } });
  page.on("pageerror", error => errors.push(String(error)));
  const records = () => page.evaluate(() => JSON.parse(sessionStorage.getItem("copilot-byok-manager-demo")).deployments);
  const cli = "copilot-cli:user-environment";
  const needsUpdate = "vscode:insiders:default";
  try {
    await page.goto(url);
    await page.locator('[data-action="review-provider-updates"]').waitFor();
    await page.locator('#primary-nav [data-route="connections"]').click();
    await page.locator('#content[data-route="connections"]').waitFor();
    const detail = page.locator("[data-provider-detail]");
    for (const state of ["needsUpdate", "locallyModified"]) await detail.locator(`[data-sync-state="${state}"]`).waitFor();
    assert.equal(await detail.locator('[data-sync-state="current"]').count(), 0);
    await detail.locator('[data-action="review-provider-updates"]').click();
    await page.getByText("Models added: 1", { exact: true }).waitFor();
    assert.equal(await page.locator('#inline-deployment [data-sync-state="current"]').innerText(), "Up to date");
    assert.deepEqual(await page.locator('#inline-deployment input[name="deployment-target"]:checked').evaluateAll(inputs => inputs.map(input => input.value)), [needsUpdate]);
    const cliCheckbox = page.locator(`#inline-deployment input[value="${cli}"]`);
    await cliCheckbox.check();
    await page.locator("[data-overwrite-local]").waitFor();
    assert.equal(await page.locator("#apply-deployment").isDisabled(), true);

    await cliCheckbox.uncheck();
    await page.locator("[data-overwrite-local]").waitFor({ state: "hidden" });
    await page.locator("#apply-deployment").click();
    const retry = page.locator(`[data-action="retry-publication"][data-client-id="${cli}"]`);
    await retry.waitFor();
    const batch = await records();
    assert.deepEqual(batch.map(record => [record.targetId, record.status]), [[needsUpdate, "applied"], [cli, "skipped"]]);
    await retry.click();
    await page.locator("[data-overwrite-local]").waitFor();
    assert.deepEqual(await page.locator('#inline-deployment input[name="deployment-target"]').evaluateAll(inputs => inputs.map(input => input.value)), [cli]);
    await page.locator("[data-overwrite-local]").check();
    await page.locator("#apply-deployment").click();
    await retry.waitFor({ state: "hidden" });
    const [result] = await records();
    assert.notEqual(result.planId, batch[0].planId);
    assert.equal(result.targetId, cli);
    assert.equal(result.status, "applied");
  } finally {
    await page.close();
  }
}

module.exports = { checkProviderUpdates };
