// Only this allowlist goes to Pages. Leave engineering notes and the desktop project in Git.
import { cpSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const base = 'https://github.com/Arcueid77/CopilotBYOKManager/releases/download/';
export const files = ['windows-x64-setup.exe', 'windows-x64-standalone.zip', 'macos-universal.dmg', 'linux-x64.deb'];

export function selectRelease(releases) {
  const candidates = releases.filter(({ tag_name: tag, draft, prerelease, published_at, assets }) => {
    if (draft !== false || typeof prerelease !== 'boolean' || !Date.parse(published_at) ||
        typeof tag !== 'string' || !/^v\d{1,6}\.\d{1,6}\.\d{1,6}$/.test(tag) || !Array.isArray(assets)) return false;
    const names = [...files.map(file => 'CopilotBYOKManager-' + tag + '-' + file), 'SHA256SUMS.txt'];
    return names.every(name => assets.some(asset => asset.name === name && asset.state === 'uploaded' &&
      asset.size > 0 && asset.browser_download_url === base + tag + '/' + name));
  });
  // Prefer a complete stable distribution. The project currently ships public previews.
  return candidates.sort((a, b) => Number(a.prerelease) - Number(b.prerelease) ||
    b.tag_name.localeCompare(a.tag_name, 'en', { numeric: true }))[0];
}

export function renderPage(source, release) {
  const slot = 'data-tag="" data-channel=""';
  if (!source.includes(slot)) throw new Error('Missing release slot');
  const channel = release.prerelease ? 'preview' : 'stable';
  const tag = release.tag_name;
  let page = source.replace(slot, `data-tag="${tag}" data-channel="${channel}"`);
  // Direct package links work even when scripts are disabled.
  for (const file of files) {
    const marker = `data-package="${file}" href="https://github.com/Arcueid77/CopilotBYOKManager/releases"`;
    if (!page.includes(marker)) throw new Error('Missing download link: ' + file);
    page = page.replace(marker, `data-package="${file}" href="${base}${tag}/CopilotBYOKManager-${tag}-${file}"`);
  }
  return page;
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) {
  const releases = JSON.parse(readFileSync(0, 'utf8').replace(/^\uFEFF/, ''));
  const release = selectRelease(releases);
  if (!release) throw new Error('No complete public release found. Keep the current deployment.');
  const out = resolve('target/pages');
  const source = readFileSync('docs/index.html', 'utf8');
  const page = renderPage(source, release);
  mkdirSync(out, { recursive: true });
  cpSync('docs/site', join(out, 'site'), { recursive: true });
  writeFileSync(join(out, 'index.html'), page);
  console.log('Pages distribution:', release.tag_name, release.prerelease ? 'preview' : 'stable');
}
