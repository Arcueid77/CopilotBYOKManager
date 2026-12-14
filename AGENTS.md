# CopilotBYOKManager implementation handoff

This file is the entry point for a coding agent continuing the repository on `main`.

The public repository is `Arcueid77/CopilotBYOKManager`. Use `CopilotBYOKManager` for the product and configuration directory, `copilot-byok-manager` for packages/binaries, and `COPILOT_BYOK_MANAGER_*` for app-specific environment options. Do not add historical-brand aliases, automatic credential adoption or old-directory migration.

Provider extraction may save a static API key from an allowlisted BYOK configuration after the user opts in on the current preview. Save it in the local system credential store under the selected Connection. Account credentials and arbitrary headers remain outside the import.

## Read first

Read these files before changing code:

1. `docs/mvp-implementation-spec.md` — normative required behavior and acceptance criteria.
2. `docs/architecture.md` — current and target architecture, trust boundaries, persistence, concurrency, and adapter ownership.
3. `docs/adversarial-review.md` — hostile inputs, failure cases, and required mitigations.
4. `SECURITY.md` — disclosure and sensitive-data rules.
5. Existing implementation in `apps/desktop/src-tauri/src/` and `apps/desktop/web/`.

Do not substitute an earlier conversation, mockup, local patch, or stale design note for the checked-in requirements.

Read `docs/implementation-status.md` for the current implementation/evidence baseline and `docs/README.md` for the document index. Dated handoffs retain historical results, not the current backlog.

The maintainer-approved 2026-10-15 v0.1 release scope exposes only Overview / Providers / Apps / About. Preserve hidden Usage/Billing/authorization/Resources implementations and data without mounting or querying them from the core shell. Their live acceptance belongs to a later extended milestone, not v0.1 blockers or PASS results. Keep recovery, publication results and revocation accessible within the four pages. Read `docs/feature-availability.md` before re-exposing staged capabilities; this does not authorize excluded features or complete-MVP claims. Theme is presentation-only. Windows close-to-tray requires a working native tray, explicit restore/Quit and normal-close fallback when unavailable.

Read `docs/release-engineering.md`, `docs/release-criteria.md` and `docs/release-secrets.md` before release work. The maintainer's 2026-10-17 decision permits Windows x64 current-user NSIS and macOS Universal DMG publication without publisher signing or completed manual acceptance. Keep exact source SHA, version and SHA256SUMS. Release notes and download copy should describe features and installation, without signing or acceptance notices; never claim unperformed checks passed. Developer ID signing is optional and explicitly selected. Strict `vX.Y.Z` tags create Drafts; public promotion preserves verified Draft bytes and requires maintainer authorization, which may already be given in the current task. Local engineering alone does not authorize remote publication or settings/secret changes.

CLI publication updates its installation/Connection-scoped provider and all enabled models in the selected provider registry after preview and explicit confirmation, without requiring prior ownership. Preserve other providers, models and the selected default. Keep stale-plan checks, private snapshots, conditional rollback and new ownership recording; revocation requires the durable binding and matching provider identity. Upgrade only the same Connection's durably owned legacy environment route from its active default profile. Public environment overrides and additional roots chosen through a native picker resolve in Rust. See `docs/copilot-cli-support.md` for the pinned registry contract.

## Branch policy

`main` is the active development branch while CopilotBYOKManager is pre-release. Do not create a feature branch or pull request unless the maintainer explicitly requests one. Keep commits reviewable and leave `main` buildable after every completed vertical slice.

## Current repository state

The checked-in implementation is a pre-release desktop application with connected native vertical slices. As of the application changes in `3791283`, it provides:

- client-neutral Connection and Model records;
- operating-system credential-store integration for provider API keys;
- discovery of VS Code Stable/Insiders profiles, GitHub Copilot CLI, the GitHub Copilot app and reviewed JetBrains plugin profiles;
- native-held, expiring, one-shot deployment plans, live fingerprints, durable ownership, prepare-all transactions, private journals, conditional rollback and reviewed revocation;
- VS Code Custom Endpoint projection that preserves non-CopilotBYOKManager groups and creates an original backup;
- Copilot CLI multi-provider/model publication through its public `providers.json` registry, with retained legacy-route revocation and same-Connection upgrade;
- GitHub Copilot App manual guidance plus default-off, risk-confirmed SQLite synchronization for official Windows x64 App builds with a compatible JSON provider/model storage format, with selected saved Connections, owned rows, save coalescing, reviewed model removal, separate revocation and conditional recovery (see `docs/copilot-app-sqlite-sync.md`); real-client acceptance remains open;
- pinned Windows installation plans, fresh PATH/WinGet portable discovery, typed hidden-terminal download progress, scoped cancellation, preserved partial outcomes and post-install rediscovery (see `docs/installer-support.md`);
- official client account flows, safe CLI identity follow-up and separate GitHub personal-usage authorization;
- `state.json` schema v2 and migration-safe `usage.sqlite3` schema v3, explicit recovery, exact monetary arithmetic and metadata-only local usage;
- runtime quota/model observations, personal Billing, opt-in usage import, immutable price catalogs and connected Usage views;
- MCP, Markdown-only Skills and Instructions authoring/publication on reviewed public paths;
- the approved lightweight manager UI, shared dialog focus/draft/error handling, progressive usage filters and persistent per-target publication next steps;
- a browser fallback for reviewing the frontend without native writes.

The maintainer requires automatic JetBrains GitHub Copilot BYOK deployment, not only manual runbooks. The adapter observes public IDE/profile metadata and projects reviewed plugin versions into the official runtime's dedicated `github-copilot/byok.json` namespace through normal native-held plans, ownership, journals and rollback. Shared writes are deduplicated. Only CopilotBYOKManager's own provider keys may be materialized; never read/copy GitHub login credentials, Password Safe, authentication files or conversations. Stable plugin releases from 1.13.0 qualify when their official descriptor and BYOK format pass native checks. See `docs/jetbrains-support.md`; JetBrains is not a mandatory installation dependency of the original three-surface setup.

Core clean-Windows/Mac installation, native desktop behavior and real-client/request acceptance remain open. The 0.4 installation and updates milestone adds the reviewed direct Copilot App download for Windows x64 and an explicit manager release check. Resource-consumption/usage/Billing acceptance belongs to the retained extended milestone. Rider is included in the JetBrains adapter scope and still needs isolated runtime acceptance.

The 2026-10-13 UX changes passed web/Rust and isolated browser checks. NativeIsolated B00–B32 last passed on the earlier 2026-10-12 closeout source; the changed suite was only syntax-checked for `3791283`. See `docs/implementation-status.md` and `docs/local-validation-plan.md`.

The 2026-10-24 core UX update loads dashboard/manual-confirmation/window metadata independently; component and account probes are lazy. Manual App confirmations are per Connection, bound to native revisions and kept in the existing setup preference payload. Ordinary unit/source checks and synthetic-shell tests passed; browser/native UI automation was not rerun. The latest NativeCore 20-case PASS is the previous 2026-10-23 installer source. Keep those evidence layers separate.

## Copilot App SQLite synchronization decision (2026-10-31)

The maintainer permits the experimental App provider/model SQLite adapter in `docs/copilot-app-sqlite-sync.md`. The 2026-11-01 source connects its native consent, worker, transaction resource and bilingual Apps panel. It stays default-off and requires explicit destination-scoped risk confirmation, including plaintext keys in SQLite/WAL/journals/backups. The 2026-11-21 decision admits official stable Windows x64 App builds by the actual provider/model storage format. Verify GitHub publisher, product, PE x64, schema and per-plan build identity. The first public Windows artifact with the JSON provider schema was 1.0.8. 1.0.7 still uses the earlier byok_* tables. Preserve ACL checks, owned-row sync, scope confirmation and conditional recovery. With experimental sync enabled, the user can separately confirm deletion of one manually added BYOK provider and its models in Manage configuration. This gives the worker no ownership or write scope. The new fixture/source evidence does not establish real App picker/request acceptance. No client login credentials, session content or private usage may be read/copied.

## Required scope boundary

Implement only `docs/mvp-implementation-spec.md`, using section 21.1 for the current v0.1 core release and section 21.2 for the deferred extended milestone. Do not reopen hidden features to satisfy the old full-MVP checklist.

The required milestone does not include:

- organization or enterprise Billing retrieval, administration, or team reporting;
- BYOK-provider invoice APIs or provider-reported actual charges;
- cloud usage synchronization or multi-user cost allocation;
- purchasing, enabling, or changing Copilot overage settings;
- full macOS or Linux one-click installation of external clients;
- uploading local usage logs;
- parsing opaque/private Copilot app stores to manufacture usage or authentication support.

Do not add placeholder controls, roadmap sections, schemas, or speculative abstractions for excluded capabilities.

## Non-negotiable constraints

### Harden deployment before building on it

The target deployment contract is normative even where the prototype does not yet satisfy it:

- frontend input is untrusted;
- preview and apply are separate;
- plans are native-held, expiring, and one-shot;
- live target fingerprints are rechecked before writes;
- every writable target is prepared before the first write;
- journal and rollback data are persisted before mutation;
- rollback refuses to overwrite externally changed state;
- frontend-facing errors pass through central redaction;
- invalid primary and last-known-good state enters explicit read-only recovery.

Implement these invariants before installation or login workflows are allowed to trigger configuration deployment.

### Never copy client authentication material

`Sign in and sync` launches and verifies official client flows. It must never read or replicate:

- VS Code SecretStorage;
- browser cookies or browser databases;
- Copilot CLI OAuth or refresh tokens;
- GitHub Copilot app credential stores or opaque authentication databases;
- passwords, passkeys, device secrets, or session cookies.

CopilotBYOKManager's GitHub API authorization is a separate least-privilege secret stored under its own operating-system credential-store reference.

### No arbitrary installer execution

- The frontend submits only a backend-generated plan ID.
- Installation strategy kinds, package IDs, repositories, asset policies, executable paths, and arguments are backend-owned allowlisted data.
- Never execute remote command strings, `curl | sh`, `Invoke-Expression`, concatenated `cmd /c`, or equivalent shell pipelines.
- Verify architecture, bounded size, SHA-256 when authoritative metadata exists, and expected Windows publisher before launching a downloaded GitHub Copilot app asset.
- Record installation success only after re-detecting the actual component.
- Do not automatically uninstall or downgrade applications as rollback.

### Preserve unknown values

Do not convert missing or inaccessible data into zero or success:

- missing cache-write tokens remain unknown;
- inaccessible or organization-paid personal Billing is not zero usage;
- inferred identity is not verified identity;
- ambiguous route is not GitHub official;
- unavailable pricing produces partial estimate coverage;
- partial installation remains partial.

### Do not retain conversation content

Usage persistence may contain only allowlisted metadata. Do not store raw session/debug-log lines, prompts, responses, source code, tool payloads, environment values, cookies, or authentication headers.

### Money uses decimal arithmetic

Use `rust_decimal` or another exact fixed-point representation for credits, prices, rates, and currency. Do not persist or aggregate money with `f32` or `f64`.

## Implementation order

For future extended implementation, follow section 18 of `docs/mvp-implementation-spec.md`. This retained order does not authorize expanding the current core-release task:

1. deployment hardening and SQLite/domain foundation;
2. environment detection and reviewed installation plans;
3. account orchestration and separate GitHub authorization;
4. official runtime quota/model catalog and personal GitHub Billing snapshots;
5. versioned price catalog and decimal estimate engine;
6. Copilot CLI usage import;
7. VS Code opt-in usage import;
8. GitHub Copilot app safe usage discovery and shared-runtime deduplication;
9. attribution and complete Usage UI;
10. clean Windows end-to-end validation and regression checks.

Do not start with a large static UI mock. Build each vertical slice through domain, persistence, native command, tests, and UI.

## Continuing the current implementation

The deployment/persistence foundation and connected feature slices above already exist. Inspect their code and current tests before selecting work; do not restart from the original prototype or replay a historical handoff as unimplemented requirements.

Use the core and extended remaining-work sections in `docs/implementation-status.md` to choose the next slice. Preserve `state.json` and Usage DB migrations, native plan/ownership/recovery invariants, exact decimals, unknown/partial states and existing regression coverage. Tests must remain isolated. Real client/account/installation acceptance must use the documented dedicated environment and the maintainer's current scope.

## Coding conventions

- Keep interface and repository copy concise: state the result, then give a concrete next action when needed. Put validation progress in the relevant status record. Reserve warnings for meaningful risks such as overwrites, deletion, credential handling and charges; avoid repeated defensive disclaimers.

- User-facing copy belongs in `apps/desktop/web/i18n-messages.js` with both Simplified Chinese and English. Use explicit `tr` calls, preserve parameter escaping, and never translate user data or diagnostic payloads by matching their contents. Run `npm run check:i18n`; use the active UI locale for dates. Language changes must not persist native data, trigger client/account actions or discard an active form or deployment review. The bounded tray-locale command may update fixed native menu labels in memory only.

- Prefer small modules with one responsibility over expanding `commands.rs` or `domain.rs` indefinitely.
- Keep client-specific paths, schemas, commands, login probes, and usage parsing in adapters.
- Keep runtime quota/model-list handling separate from GitHub Billing endpoint handling.
- Keep price retrieval/parsing separate from usage import.
- Keep raw observations separate from derived attribution and estimates.
- Use typed enums instead of stringly typed statuses.
- Bound externally derived strings, arrays, files, lines, event counts, downloads, query ranges, and page sizes.
- Reject symlinks, junctions/reparse points, and non-regular sensitive source files where required.
- Store timestamps in UTC and render local time only in the frontend.
- Hash session/request identifiers before returning them to the frontend when raw IDs may reveal private context.
- Avoid new dependencies unless they materially improve correctness or platform verification; document why.

## Upstream-source discipline

Before implementing an adapter, verify the current official source categories listed in section 19 of the specification and the fixed provenance in the relevant adapter document. Package IDs, API versions, endpoint schemas, release asset names, log paths, and token semantics can change.

A changed upstream schema requires:

- a versioned parser branch;
- a sanitized fixture;
- success and failure tests;
- an explicit unsupported/schema-error state for unknown versions;
- documentation updates when behavior or trust boundaries change.

Do not scrape a web page when an official REST endpoint or release API exists. Do not use undocumented credential data merely because it is locally accessible.

## Testing rules

Tests must use temporary directories, fake process runners, fake signature verifiers, fake credential stores, sanitized local-log fixtures, and local HTTP servers. Tests must not:

- install or uninstall a real application;
- modify real VS Code profiles, registry, environment, shell files, or Copilot sessions;
- read the developer's real home-directory usage data;
- use a real GitHub token;
- depend on the live latest release.

Every bug involving security, idempotence, unit semantics, price selection, or external schema drift needs a regression test.

## Required checks

Run from the repository root before handing off a slice:

```bash
npm run check:web
npm run check:version
npm run test:release
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
git diff --check
```

Verify that generated build output, real logs, database files, tokens, and temporary installers are not committed.

## Completion report format

At the end of a slice, report:

```text
Implemented
- concrete native behavior
- persistence/migration changes
- UI behavior and unavailable/error states

Security properties implemented or preserved
- relevant invariants and validation

Tests
- commands run and result
- new fixture coverage

Known blockers inside required scope
- exact upstream/API/platform blocker
- observed evidence
- next implementation step
```

Do not call a slice complete when only types, TODOs, static HTML, or mock data exist.
