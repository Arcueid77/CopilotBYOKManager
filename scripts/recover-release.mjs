import assert from 'node:assert/strict';
import { appendFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { TAG_PATTERN } from './check-release-version.mjs';
import { REPOSITORY } from './release-policy.mjs';
import { githubCli, publishRelease } from './publish-release.mjs';

function checkedId(value) {
  assert.match(value, /^[1-9]\d{0,15}$/, 'Expected a numeric GitHub ID');
  const id = Number(value);
  assert.ok(Number.isSafeInteger(id), 'GitHub ID exceeds the safe integer range');
  return id;
}

export function recoverySource({ tag, ciRun, draftRun, draftId }, cli = githubCli) {
  assert.match(tag, TAG_PATTERN);
  const ciId = checkedId(ciRun);
  const runId = checkedId(draftRun);
  const releaseId = checkedId(draftId);
  const api = endpoint => JSON.parse(cli(['api', `repos/${REPOSITORY}/${endpoint}`]));
  let object = api(`git/ref/tags/${tag}`).object;
  for (let depth = 0; object.type === 'tag' && depth < 5; depth++) {
    assert.match(object.sha, /^[a-f0-9]{40}$/);
    object = api(`git/tags/${object.sha}`).object;
  }
  assert.equal(object.type, 'commit', 'Version tag does not resolve to a commit');
  assert.match(object.sha, /^[a-f0-9]{40}$/);
  const sha = object.sha;
  const run = id => {
    const value = api(`actions/runs/${id}`);
    assert.equal(value.id, id);
    assert.equal(value.repository.full_name, REPOSITORY);
    assert.equal(value.head_sha, sha);
    assert.equal(value.status, 'completed');
    return value;
  };
  const ci = run(ciId);
  assert.equal(ci.path, '.github/workflows/ci.yml');
  assert.equal(ci.head_branch, 'main');
  assert.equal(ci.conclusion, 'success', 'Original CI must pass for the exact tag source');
  const ciJobs = api(`actions/runs/${ciId}/jobs`).jobs;
  for (const os of ['ubuntu-latest', 'windows-latest', 'macos-latest']) {
    assert.equal(ciJobs.find(job => job.name === `checks (${os})`)?.conclusion, 'success');
  }
  const draft = run(runId);
  assert.equal(draft.path, '.github/workflows/release.yml');
  assert.equal(draft.event, 'push');
  assert.equal(draft.head_branch, tag);
  assert.equal(draft.conclusion, 'failure');
  const jobs = api(`actions/runs/${runId}/jobs`).jobs;
  for (const name of ['validate', 'test (windows-latest)', 'test (macos-15)', 'test (ubuntu-22.04)', 'build-windows', 'build-linux', 'assemble-release']) {
    assert.equal(jobs.find(job => job.name === name)?.conclusion, 'success');
  }
  assert.ok(jobs.some(job => ['build-macos', 'build-macos-adhoc'].includes(job.name) && job.conclusion === 'success'));
  assert.equal(jobs.find(job => job.name === 'publish-release')?.conclusion, 'failure');

  const artifactName = `release-draft-${sha}`;
  const assets = api(`actions/runs/${runId}/artifacts`).artifacts.filter(artifact => artifact.name === artifactName);
  assert.equal(assets.length, 1, 'Original assembly artifact must have a unique identity');
  assert.equal(assets[0].expired, false, 'Original assembly artifact expired');
  assert.match(assets[0].digest, /^sha256:[a-f0-9]{64}$/);

  // Resolve the pending tag as gh release upload/download do. The release list
  // may omit this Draft even while its numeric REST endpoint is available.
  const query = 'query($owner:String!,$repo:String!,$tag:String!){repository(owner:$owner,name:$repo){release(tagName:$tag){databaseId,isDraft}}}';
  const [owner, repo] = REPOSITORY.split('/');
  const selected = JSON.parse(cli(['api', 'graphql', '-f', `query=${query}`, '-f', `owner=${owner}`, '-f', `repo=${repo}`, '-f', `tag=${tag}`])).data.repository.release;
  assert.equal(selected?.databaseId, releaseId, 'Pending tag resolves to another release');
  assert.equal(selected.isDraft, true, 'The recovery target must still be a Draft');
  const current = api(`releases/${releaseId}`);
  assert.equal(current.id, releaseId);
  assert.equal(current.tag_name, tag);
  assert.equal(current.target_commitish, sha);
  assert.equal(current.draft, true);
  assert.equal(current.prerelease, true);
  return { sha, artifactName, releaseId };
}

function main() {
  assert.equal(process.env.GITHUB_ACTIONS, 'true', 'Recovery runs in the guarded Actions job');
  assert.equal(process.env.GITHUB_REPOSITORY, REPOSITORY);
  assert.equal(process.env.GITHUB_REF, 'refs/heads/main');
  const { RELEASE_TAG: tag, CI_RUN_ID: ciRun, DRAFT_RUN_ID: draftRun, DRAFT_RELEASE_ID: draftId, RELEASE_MODE: mode } = process.env;
  assert.ok(['draft', 'publish'].includes(mode));
  const source = recoverySource({ tag, ciRun, draftRun, draftId });
  if (process.argv[2] === '--resolve') {
    appendFileSync(process.env.GITHUB_OUTPUT, `artifact=${source.artifactName}\n`);
    return;
  }
  publishRelease({
    tag, mode, version: tag.slice(1), sha: source.sha,
    directory: 'target/recovery-assets', draftId: source.releaseId
  });
  console.log(`Verified recovered ${mode} for ${tag} at ${source.sha}.`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try { main(); }
  catch (error) { console.error(error.message); process.exitCode = 1; }
}
