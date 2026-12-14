import assert from 'node:assert/strict';
import { copyFileSync, mkdirSync, readdirSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import path from 'node:path';
import { ROOT, checkReleaseVersion } from './check-release-version.mjs';
import { assetNames } from './release-policy.mjs';
import { assertDebianApplication, assertLinuxExecutable, fileDigest } from './release-artifacts.mjs';

const command = (file, args, options = {}) => (execFileSync(file, args, {
  cwd: ROOT, encoding: 'utf8', ...options
}) ?? '').trim();

function build() {
  assert.equal(process.platform, 'linux');
  assert.equal(process.arch, 'x64');
  const mode = process.env.RELEASE_MODE || 'dry-run';
  assert.ok(['dry-run', 'draft', 'publish'].includes(mode));
  const { version } = checkReleaseVersion(ROOT, process.env.RELEASE_TAG);
  const commit = command('git', ['rev-parse', 'HEAD']);
  if (process.env.RELEASE_SHA) assert.equal(commit, process.env.RELEASE_SHA);
  const status = () => command('git', ['status', '--porcelain', '--untracked-files=normal']);
  const dirty = Boolean(status());
  if (process.env.GITHUB_ACTIONS === 'true') assert.equal(dirty, false, 'CI requires a clean source tree');
  const output = path.resolve(ROOT, process.env.RELEASE_OUTPUT || 'target/platform-assets/linux');
  mkdirSync(output, { recursive: true });
  assert.equal(readdirSync(output).length, 0, 'Select an empty package directory');
  const architecture = 'x86_64-unknown-linux-gnu';
  command('npm', ['run', 'build', '--', '--ci', '--target', architecture, '--bundles', 'deb',
    '--config', 'apps/desktop/src-tauri/tauri.package-linux.conf.json', '--', '--locked'],
    { stdio: 'inherit' });
  const directory = path.join(ROOT, 'target', architecture, 'release');
  assertLinuxExecutable(path.join(directory, 'copilot-byok-manager'));
  const debDirectory = path.join(directory, 'bundle', 'deb');
  const packages = readdirSync(debDirectory).filter(name => name.endsWith(`_${version}_amd64.deb`));
  assert.equal(packages.length, 1, 'Expected exactly one matching Debian package');
  const deb = path.join(debDirectory, packages[0]);
  assert.equal(command('dpkg-deb', ['--field', deb, 'Version']), version);
  assert.equal(command('dpkg-deb', ['--field', deb, 'Architecture']), 'amd64');
  assertDebianApplication(command('dpkg-deb', ['--contents', deb], { env: { ...process.env, LC_ALL: 'C' } }));
  assert.equal(command('git', ['rev-parse', 'HEAD']), commit);
  if (!dirty) assert.equal(status(), '', 'Package build changed tracked source');
  const file = path.join(output, assetNames(version, mode === 'dry-run').linux);
  copyFileSync(deb, file);
  const result = {
    schema: 1, version, commit, mode, sourceDirty: dirty, platform: 'linux',
    architecture: 'x86_64', signature: 'unsigned', notarization: 'not-applicable',
    product: 'CopilotBYOKManager', identifier: 'io.github.avalonero.copilotbyokmanager',
    executable: 'copilot-byok-manager', files: [fileDigest(file)],
    rust: command('rustc', ['--version']), node: process.version
  };
  writeFileSync(path.join(output, 'platform.json'), JSON.stringify(result, null, 2) + '\n');
  console.log(`Linux x64 Debian package verified: ${output}`);
}

try { build(); } catch (error) { console.error(error.message); process.exitCode = 1; }
