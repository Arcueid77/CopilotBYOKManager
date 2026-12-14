const test = require('node:test');
const assert = require('node:assert/strict');
const updates = require('../manager-updates.js');
const core = require('../core-ui.js');
const i18n = require('../i18n.js');
const flush = () => new Promise(resolve => setImmediate(resolve));

function fixture(settings = {}) {
  let time = 1_800_000_000_000;
  const prefs = { autoCheck: false, autoInstall: false, canAutoInstall: true, windowsSetup: true, nextCheckAt: 0, ...settings };
  const run = { data: {}, calls: [], installs: [], idle: true, savesFailed: 0,
    result: { availableVersion: '0.6.1', offer: { install: false, planId: 'local-plan' } } };
  const controller = updates.create({
    data: run.data, now: () => time, render() {}, idle: () => run.idle,
    later(callback, ms) { run.timer = { callback, ms }; }, cancel() { run.timer = null; },
    saveFailed() { run.savesFailed++; },
    apply(automatic) {
      run.installs.push({ automatic, planId: run.data.managerUpdate.offer.planId });
      run.data.managerUpdate.status = 'updating';
    },
    async invoke(command, args) {
      if (command === 'get_manager_update_preferences') return structuredClone(prefs);
      if (command === 'set_manager_update_preference') {
        if (run.saveError) throw Error('not writable');
        prefs[args.preference] = args.enabled;
        return structuredClone(prefs);
      }
      assert.equal(command, 'check_manager_update');
      run.calls.push(args);
      prefs.nextCheckAt = time / 1000 + 21600;
      if (run.fail) {
        prefs.nextCheckAt = time / 1000 + 90;
        prefs.last = { failed: true, retryAt: prefs.nextCheckAt };
        throw 'rateLimited';
      }
      return structuredClone(run.result);
    },
  });
  return Object.assign(run, { controller, advance: async ms => { time += ms; run.timer?.callback(); await flush(); } });
}

test('no network by default, one scheduled check after opt-in, no duplicate checks across wakeups', async () => {
  const run = fixture();
  await run.controller.start();
  assert.equal(run.timer, null);
  assert.equal(run.calls.length, 0);
  await run.controller.toggle('autoCheck');
  run.controller.tick();
  await flush();
  assert.deepEqual(run.calls, [{ automatic: true }]);
  await run.advance(21600000 - 1);
  assert.equal(run.calls.length, 1);
  await run.advance(1);
  assert.equal(run.calls.length, 2);
  assert.equal(run.installs.length, 0);
  await run.controller.toggle('autoCheck');
  assert.equal(run.timer, null);
});

test('automatic install waits for an idle shell and restarts the notice after a draft interrupts it', async () => {
  const run = fixture({ autoInstall: true, autoCheck: true });
  run.idle = false;
  await run.controller.start(); await flush();
  assert.equal(run.data.updateNotice, false);
  run.idle = true;
  await run.advance(5000);
  assert.equal(run.data.updateNotice, true);
  run.idle = false;
  await run.advance(14999);
  assert.equal(run.data.updateNotice, false);
  run.idle = true;
  await run.advance(5000);
  await run.advance(14999);
  assert.deepEqual(run.installs, []);
  await run.advance(1);
  run.controller.tick();
  assert.deepEqual(run.installs, [{ automatic: true, planId: 'local-plan' }]);
});

test('manual discovery can auto-install independently, defer preserves the explicit update button', async () => {
  const run = fixture({ autoInstall: true });
  await run.controller.start();
  assert.equal(run.calls.length, 0);
  await run.controller.check();
  assert.deepEqual(run.calls, [{ automatic: false }]);
  assert.equal(run.data.updateNotice, true);
  run.controller.defer();
  await run.advance(16000);
  assert.equal(run.installs.length, 0);
  run.controller.install();
  assert.deepEqual(run.installs, [{ automatic: false, planId: 'local-plan' }]);
});

test('after a long review the old plan is discarded, a new offer waits for inactivity', async () => {
  const run = fixture({ autoInstall: true, autoCheck: true });
  run.idle = false;
  await run.controller.start(); await flush();
  run.result.offer.planId = 'new-plan';
  run.idle = true;
  await run.advance(901000);
  assert.deepEqual(run.calls, [{ automatic: true }, { automatic: true }]);
  assert.equal(run.data.updateNotice, true);
  await run.advance(14000);
  run.controller.activity();
  await run.advance(2000);
  assert.deepEqual(run.installs, []);
  await run.advance(13000);
  assert.deepEqual(run.installs, [{ automatic: true, planId: 'new-plan' }]);
});

test('opting out or failing to save during the grace period cancels the handoff', async () => {
  for (const field of ['autoInstall', 'autoCheck', 'failure']) {
    const run = fixture({ autoCheck: true, autoInstall: true });
    await run.controller.start(); await flush();
    run.saveError = field === 'failure';
    await run.controller.toggle(run.saveError ? 'autoInstall' : field);
    await run.advance(20000);
    assert.equal(run.data.updateNotice, false);
    assert.deepEqual(run.installs, []);
    assert.equal(run.savesFailed, Number(run.saveError));
  }
});

test('a fresh install, cached result, expired plan or unsupported edition never auto-installs', async () => {
  for (const kind of ['fresh', 'cached', 'expired', 'portable', 'invalid-version']) {
    const run = fixture({ autoInstall: true, canAutoInstall: kind !== 'portable',
      last: { at: 123, availableVersion: '0.6.1', failed: false } });
    await run.controller.start();
    if (kind === 'fresh') run.result.offer.install = true;
    if (kind === 'invalid-version') run.result.availableVersion = '<fake>';
    if (kind !== 'cached') await run.controller.check();
    await run.advance(kind === 'expired' ? 901000 : 20000);
    assert.equal(run.installs.length, 0, kind);
    assert.equal(run.data.updateNotice ?? false, false);
  }
});

test('rate limit pauses checks, and a successful retry clears the error', async () => {
  const run = fixture({ autoCheck: true });
  run.fail = true;
  await run.controller.start(); await flush();
  assert.equal(run.data.managerUpdate.status, 'failed');
  assert.equal(run.data.managerUpdate.retryAt, 1800000090);
  await run.advance(89999);
  assert.equal(run.calls.length, 1);
  run.fail = false;
  await run.advance(1);
  assert.equal(run.calls.length, 2);
  assert.equal(run.data.managerUpdate.status, 'done');
});

test('About localizes both switches and explains the installed-edition requirement', () => {
  for (const locale of ['zh-CN', 'en']) {
    i18n.setLocale(locale, { persist: false });
    const data = { updatePreferences: { autoCheck: true, autoInstall: false, windowsSetup: true, canAutoInstall: false } };
    const html = core.updatePreferences(data);
    assert.match(html, /role="switch"[^>]*aria-checked="true"[^>]*data-preference="autoCheck"/);
    assert.match(html, /data-preference="autoInstall" disabled/);
    assert.match(html, locale === 'en' ? /installed Windows x64/ : /Windows x64 安装版/);
    data.updatePreferences.windowsSetup = false;
    assert.doesNotMatch(core.updatePreferences(data), /autoInstall/);
    assert.doesNotMatch(core.about({}, data, false, {}), /data-update-preferences/);
  }
});
