import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { randomUUID } from 'node:crypto';
import { execFileSync, spawn } from 'node:child_process';
import { freePort, NativeDriver, until } from './driver.mjs';
import { fixtures } from './fixture-server.mjs';

const [baseline, candidate, edgeDriver, evidenceDirectory] = process.argv.slice(2).map(value => path.resolve(value));
assert.ok(baseline && candidate && edgeDriver && evidenceDirectory, 'Supply the isolated 0.3.0 EXE, isolated 0.4.0 EXE, matching Edge driver, and evidence directory.');
const repo = fileURLToPath(new URL('../..', import.meta.url));
const runId = randomUUID();
const root = path.join(evidenceDirectory, 'sandbox-' + runId);
fs.mkdirSync(root, { recursive: true });
const server = await fixtures(repo);
fs.writeFileSync(path.join(root, 'context.json'), JSON.stringify({ version: 1, runId, httpPort: server.port }));

const checks = [];
const appId = 'github-copilot-app';
const marker = name => path.join(root, 'private', 'installed-' + name);
let driver;
let app;

async function open(binary, version) {
  const port = await freePort();
  const debuggerAddress = '127.0.0.1:' + port;
  // Attach to a normal launch. Driver-managed launches use a temporary profile.
  app = spawn(binary, ['--local-e2e-root=' + root], {
    windowsHide: true,
    stdio: 'ignore',
    env: {
      ...process.env,
      WEBVIEW2_USER_DATA_FOLDER: path.join(root, 'webview'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-address=127.0.0.1 --remote-debugging-port=${port}`,
    },
  });
  let launchError;
  app.on('error', error => { launchError = error; });
  await until(async () => {
    if (launchError) throw launchError;
    if (app.exitCode !== null) throw new Error(`Isolated ${version} exited before opening its WebView`);
    try {
      const result = await fetch(`http://${debuggerAddress}/json/version`, { signal: AbortSignal.timeout(500) });
      return result.ok;
    } catch { return false; }
  }, 'The isolated WebView debugging port did not open', 30000);
  driver = new NativeDriver({ application: binary, edgeDriver, root, debuggerAddress });
  await driver.start();
  await driver.click('#primary-nav [data-route="about"]');
  assert.match(await driver.browser.$('.core-about-intro .version').getText(), new RegExp(version.replaceAll('.', '\\.')));
}

async function closeApp() {
  if (driver) await driver.stop();
  driver = undefined;
  if (!app) return;
  if (app.exitCode === null && app.pid) {
    // This PID belongs to the isolated app started by this test. Close its window normally.
    execFileSync('pwsh.exe', ['-NoProfile', '-NonInteractive', '-Command',
      `$app = Get-Process -Id ${app.pid} -ErrorAction Stop; if (-not $app.CloseMainWindow()) { throw 'Could not close the isolated app window' }`],
    { windowsHide: true, timeout: 10000, stdio: 'pipe' });
    await until(() => app.exitCode !== null, 'The isolated app did not exit after its window closed');
  }
  assert.equal(app.exitCode, 0);
  app = undefined;
}

async function appStatus() {
  return (await driver.ipc('get_installation_status')).find(component => component.id === appId);
}

try {
  await open(baseline, '0.3.0');
  await driver.click('[data-theme-value][data-value="dark"]');
  await driver.browser.$('[data-interface-language]').selectByAttribute('value', 'en');
  await until(async () => (await driver.browser.$('html').getAttribute('lang')) === 'en', 'The baseline language did not change');
  await driver.browser.$('[data-interface-language]').selectByAttribute('value', 'zh-CN');
  const close = await driver.ipc('get_window_behavior');
  if (close.trayAvailable && close.preferencesAvailable) {
    await driver.browser.$('[data-close-action]').selectByAttribute('value', 'exit');
    await until(async () => (await driver.ipc('get_window_behavior')).closeAction === 'exit', 'The baseline close preference did not persist');
  }
  const expectedWindow = (await driver.ipc('get_window_behavior')).closeAction;
  const provider = await driver.ipc('upsert_connection', { input: {
    name: 'Upgrade fixture provider', baseUrl: 'https://example.invalid/v1',
    providerKind: 'openai', protocol: 'chat-completions', headers: {},
    models: [{ id: 'model', modelId: 'fixture-model', name: 'Fixture model', enabled: true, capabilities: {} }],
    apiKey: 'SK-ISOLATED-UPGRADE-FIXTURE-0000',
  } });
  const before = await driver.ipc('get_dashboard');
  assert.equal(before.credentialStatuses[provider.id].state, 'stored');
  assert.deepEqual(await driver.browser.execute(() => ({
    theme: localStorage.getItem('copilot-byok-manager.appearance'),
    language: localStorage.getItem('copilot-byok-manager.locale'),
  })), { theme: 'dark', language: 'zh-CN' });
  await closeApp();

  await open(candidate, '0.4.0');
  const after = await driver.ipc('get_dashboard');
  assert.deepEqual(after.connections, before.connections);
  assert.deepEqual(after.credentialStatuses, before.credentialStatuses);
  assert.equal(after.statePath, before.statePath);
  assert.equal((await driver.ipc('get_window_behavior')).closeAction, expectedWindow);
  assert.equal(await driver.browser.$('[data-theme-value][data-value="dark"]').getAttribute('aria-pressed'), 'true');
  assert.equal(await driver.browser.$('html').getAttribute('lang'), 'zh-CN');
  checks.push('Isolated 0.3.0 to 0.4.0 upgrade preserved supplier, credential, language, theme and close-action state');

  const releasesPath = '/github/repos/Arcueid77/CopilotBYOKManager/releases';
  assert.ok(!server.methods.includes(releasesPath));
  await driver.click('[data-action="check-manager-update"]');
  await until(async () => (await driver.browser.$('[data-manager-update] [role="status"]').getText()).includes('0.5.0'), 'The newer release was not shown');
  assert.ok(await driver.browser.$('[data-action="open-manager-release"]').isExisting());
  assert.equal(server.methods.filter(value => value === releasesPath).length, 1);
  checks.push('About loads release metadata when requested and offers the newer public pre-release');

  assert.equal((await appStatus()).status, 'missing');
  fs.writeFileSync(marker('winget-unavailable'), '1');
  await assert.rejects(driver.ipc('preview_install', { componentIds: [appId] }));
  const preview = () => driver.ipc('preview_official_app_install');
  const apply = plan => driver.ipc('apply_install_plan', { planId: plan.id });
  const stale = await preview();
  assert.equal(stale.operations[0].strategy, 'officialAppDownload');
  assert.equal(stale.operations[0].downloadBytes, 264655088);
  assert.equal((await appStatus()).status, 'missing');
  server.scenario.appAssetId += 1;
  await assert.rejects(apply(stale));
  await assert.rejects(apply(stale));
  server.scenario.appAssetId -= 1;
  assert.equal((await appStatus()).status, 'missing');
  checks.push('Official plan works without WinGet and rejects replay or asset changes after preview');

  fs.writeFileSync(marker('false-success'), '1');
  const falseSuccess = await apply(await preview());
  assert.equal(falseSuccess.results[0].status, 'processSucceededVerificationFailed');
  fs.unlinkSync(marker('false-success'));
  assert.equal((await appStatus()).status, 'missing');

  await driver.click('#primary-nav [data-route="clients"]');
  await driver.click('#installation-details > summary');
  const fallback = '[data-component-id="github-copilot-app"] [data-install-action="official-app"]';
  fs.unlinkSync(marker('winget-unavailable'));
  fs.writeFileSync(path.join(root, 'fault.json'), JSON.stringify('fail:installer'));
  const installButton = '[data-component-id="github-copilot-app"] [data-install-action="install-one"]';
  const appInstall = await driver.browser.$(installButton);
  await appInstall.waitForDisplayed({ timeout: 15000 });
  await appInstall.scrollIntoView({ block: 'center' });
  await driver.click(installButton);
  await driver.click('[data-install-confirm]');
  await driver.browser.$('.install-result-list').waitForExist({ timeout: 30000 });
  assert.match(await driver.browser.$('.install-result-list').getText(), /失败/);
  assert.equal((await appStatus()).status, 'missing');
  checks.push('A failed WinGet attempt exposes the separate official fallback');

  fs.writeFileSync(marker('delayed-copilot-app'), '1');
  await driver.click('.install-result-list [data-install-action="official-app"]');
  assert.match(await driver.browser.$('.install-plan-meta').getText(), /github\/app/);
  assert.equal((await appStatus()).status, 'missing');
  await driver.click('[data-install-confirm]');
  await driver.click('[data-install-cancel-run]');
  await driver.browser.$('.install-result-list').waitForExist({ timeout: 30000 });
  assert.match(await driver.browser.$('.install-result-list').getText(), /已取消/);
  assert.equal((await appStatus()).status, 'missing');
  fs.unlinkSync(marker('delayed-copilot-app'));
  await driver.click('.install-modal .modal-footer [data-install-modal-close]');
  checks.push('Cancellation from the normal installer dialog left the App uninstalled');

  await driver.click(fallback);
  await driver.click('[data-install-confirm]');
  await driver.browser.$('.install-result-list').waitForExist({ timeout: 30000 });
  assert.match(await driver.browser.$('.install-result-list').getText(), /安装后已核验/);
  assert.equal((await appStatus()).version, '1.1.25');
  const appTarget = (await driver.ipc('get_dashboard')).clients.find(client => client.kind === appId);
  assert.equal(appTarget.version, '1.1.25');
  assert.ok(!(await preview()).operations.length);
  checks.push('Installer exit alone failed verification; the reviewed fallback rediscovered App 1.1.25 through the normal UI');
  await closeApp();
  console.log(JSON.stringify({ passed: true, checks, evidenceDirectory }));
} catch (error) {
  console.error(JSON.stringify({ passed: false, checks, evidenceDirectory, error: error.message }));
  if (driver?.browser) {
    try { await driver.browser.saveScreenshot(path.join(evidenceDirectory, 'installer-upgrade-failure.png')); } catch {}
  }
  throw error;
} finally {
  try {
    if (driver) await driver.stop();
  } finally {
    if (app?.pid && app.exitCode === null) {
      // Failure cleanup is limited to the test process and its descendants.
      try { execFileSync('taskkill.exe', ['/PID', String(app.pid), '/T', '/F'], { windowsHide: true, timeout: 10000, stdio: 'pipe' }); } catch {}
    }
    await server.close();
  }
}
