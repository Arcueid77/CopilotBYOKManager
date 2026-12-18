import assert from 'node:assert/strict';
import { readFileSync, existsSync } from 'node:fs';
import { test } from 'node:test';
import { files, renderPage, selectRelease } from '../../scripts/build-site.mjs';

function sample(tag, prerelease = true) {
  const assets = [...files.map(file => 'CopilotBYOKManager-' + tag + '-' + file), 'SHA256SUMS.txt'];
  return {
    tag_name: tag, draft: false, prerelease, published_at: '2026-10-12T00:00:00Z',
    assets: assets.map(name => ({
      name, state: 'uploaded', size: 100,
      browser_download_url: 'https://github.com/Arcueid77/CopilotBYOKManager/releases/download/' + tag + '/' + name,
    })),
  };
}

test('selects the highest complete version and prefers stable distributions when available', () => {
  const current = sample('v0.10.0');
  const stable = sample('v0.8.1', false);
  assert.equal(selectRelease([sample('v0.9.9'), current]), current);
  assert.equal(selectRelease([current, stable]), stable);
  assert.equal(selectRelease([]), undefined);
});

test('never offers drafts, malformed tags, foreign paths, partial or missing assets', () => {
  for (const change of [
    r => { r.draft = true; },
    r => { r.published_at = null; },
    r => { r.assets.pop(); },
    r => { r.assets[0].size = 0; },
    r => { r.assets[1].state = 'new'; },
    r => { r.assets[2].browser_download_url = 'https://example.invalid/build.dmg'; },
  ]) {
    const invalid = sample('v1.0.0');
    change(invalid);
    assert.equal(selectRelease([invalid]), undefined);
  }
  assert.equal(selectRelease([sample('v1.2.3/..'), sample('latest'), sample('v0.2.1"')]), undefined);
});

test('generated links follow the selected release without a browser API dependency', () => {
  const release = sample('v3.12.1');
  const page = renderPage(readFileSync('docs/index.html', 'utf8'), release);
  assert.ok(page.includes('data-tag="v3.12.1" data-channel="preview"'));
  for (const asset of release.assets.slice(0, 4)) assert.ok(page.includes('href="' + asset.browser_download_url + '"'));
});

test('HTML references the expected downloads, project-relative resources and both sets of screenshots', () => {
  const html = readFileSync('docs/index.html', 'utf8');
  assert.deepEqual([...html.matchAll(/data-package="([^"]+)"/g)].map(match => match[1]), files);
  const symbols = readFileSync('docs/site/symbols.svg', 'utf8');
  for (const [, resource] of html.matchAll(/(?:href|src)="(site\/[^"]+)"/g)) {
    const [file, id] = resource.split('#');
    assert.ok(existsSync('docs/' + file), file);
    if (id) assert.ok(symbols.includes('id="' + id + '"'), id);
  }
  for (const [, id] of html.matchAll(/<div class="panel" id="([a-z]+)"/g)) {
    for (const lang of ['en', 'zh']) assert.ok(existsSync('docs/site/' + id + '-' + lang + '.webp'));
  }
  assert.ok(existsSync('docs/site/share.png'));
});
