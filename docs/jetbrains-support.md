# JetBrains GitHub Copilot integration

Automatic publication supports stable GitHub Copilot plugins from 1.13.0 with a compatible BYOK format, including Rider profiles. [Implementation status](implementation-status.md) tracks adapter and runtime evidence independently.

### Rider descriptor and shared runtime

Marketplace lists Rider for [1.13.0-251](https://plugins.jetbrains.com/api/updates/1103496) and the 1.21.1-261 distributions for [Windows x64](https://plugins.jetbrains.com/api/updates/1221870), [macOS x64](https://plugins.jetbrains.com/api/updates/1221872) and [Linux x64](https://plugins.jetbrains.com/api/updates/1221874). Bounded ZIP range inspection on 2026-12-08 found each descriptor in `github-copilot-intellij/lib/github-copilot-intellij-1.21.1-261-<platform>.jar`, with the same `com.github.copilot` ID and platform-qualified version. Rider uses those shared plugin distributions and the same dedicated XDG BYOK namespace. Its public config and plugin directories follow the [Rider directory contract](https://www.jetbrains.com/help/rider/Directories_Used_by_the_IDE_to_Store_Settings_Caches_Plugins_and_Logs.html).

The Rider fixture covers all three desktop layouts and the IDE's disabled-plugin flag. IntelliJ IDEA and Rider exercise shared write deduplication, version-change plan invalidation and proof-bound revocation. Model visibility and real requests in Rider require isolated runtime acceptance.

## Automatic BYOK deployment

The maintainer requires automatic configuration, not manual instructions as the completed integration. Home and Clients expose an automatic BYOK review, and bulk deployment includes detected writable JetBrains profiles. Viewing the guide reads no key and allocates no apply-plan slot. Apply receives only the native-held reviewed plan ID and confirmation.

The adapter publishes endpoint, protocol (`chatCompletions`, `responses`, `messages`), enabled model IDs/names, registration, tool calling/vision/reasoning, explicit input/output limits, request headers with native secret substitution, and the Connection's own provider key. It writes the official runtime's **dedicated BYOK namespace**, not per-IDE preference XML, authentication stores or Password Safe. No keys/header values cross the frontend preview. The native BYOK file and private rollback journal may contain materialized provider keys; never publish them.

The publication review checks the selected provider's current credential and endpoint. If the provider has no stored key, the JetBrains target card tells you to save one in **Providers**. An incompatible endpoint has its own reason in the same card.

Each owner/Connection gets a stable provider name with exactly three managed keys: `<provider>-api-key`, `<provider>-provider-config`, `<provider>-models-config`. Provider config contains upstream `groupName`/`apiType` plus CopilotBYOKManager owner/Connection/schema markers, ignored by the upstream reader. Markers alone are not authority: replacement/revocation requires matching persisted owner/Connection/physical-resource binding and current ownership/schema markers. Existing content edits do not invalidate that binding; each new plan uses current bytes. Foreign, partial, conflicting or per-model overriding keys cause conflict. A fully absent provider can be recreated by a new publication. Other providers and unknown values (including precise JSON numbers) survive. Semantic no-ops preserve source bytes. Revoke removes only owned keys and does not require the current Connection's key/endpoint to remain deployable; the current target/schema and ownership checks still apply. Detach leaves client data untouched.

Reviewed runtime root selection:

- Absolute `XDG_CONFIG_HOME`, any platform: `<XDG_CONFIG_HOME>/github-copilot/byok.json`.
- Windows default: `<home>/AppData/Local/github-copilot/byok.json`.
- macOS/Linux default: `<home>/.config/github-copilot/byok.json`.

IDE profiles using the same root share one physical file. Multiple selected IDE targets produce one deduplicated write with per-profile proofs/audit, not a last-writer-wins sequence. All IDEs using that root can observe the shared change, including unselected profiles. IDE-specific environment overrides are not inferred from private process/IDE settings.

Close IDEs before applying and reopen them to refresh cached model pickers. Select a deployed model in Copilot Chat and verify provider compatibility. CopilotBYOKManager never kills/restarts/installs an IDE automatically.

## Version and compatibility boundary

The [1.13.0 Marketplace release notes](https://plugins.jetbrains.com/api/updates/1103496) introduce custom BYOK providers. [GitHub announced custom endpoints on July 14](https://github.blog/changelog/2026-07-14-github-copilot-for-jetbrains-expands-byok-capabilities/). The Windows runtime inside [1.12.1](https://plugins.jetbrains.com/api/updates/1088134) persists keys and models but lacks the custom provider configuration key. The adjacent 1.13.0 runtime adds reading, saving and listing that key. Their extracted Windows runtime SHA-256 values are `941123c8dbd1c5f399c2a5534e077e1a7485e9ecbb63e6dec6e5a854bce3e9c9` and `de517ec83ed9b9ce9409c9a267612d57439a2ad36346e541c72262795338825a`.

The official enabled `com.github.copilot` descriptor must report a stable numeric release of at least **1.13.0**, followed by an IDE build and an optional Windows/macOS/Linux x64/arm64 package classifier. The shared BYOK file must be missing or a compatible bounded JSON object. Provider configuration entries require object-shaped companion catalogs. Unknown user fields retain their original values.

The durable store identity is `jetbrains-byok-1.19-v1`. An upgrade invalidates an open preview. A fresh plan can use the existing provider ownership.

The [1.21.1 Windows x64 distribution](https://plugins.jetbrains.com/api/updates/1221870) contains the official descriptor, modular core and BYOK persistence using the same provider, key and model-catalog fields. ZIP SHA-256: `bef3f5fb2d14ef6df35b9f158534c4485df5cfc5a56373b1bd4be5af29010a2f`. A sanitized [descriptor](../apps/desktop/src-tauri/src/adapters/jetbrains/fixtures/plugin-121-windows.xml) exercises shared ownership after upgrade.

### 2026-11-03 Windows x64 1.20 review

The installed PyCharm profile reported `1.20.0-261-windows-x64`, which the previous exact-version list rejected. The official [Marketplace update 1203734](https://plugins.jetbrains.com/api/updates/1203734) identifies the fixed [Windows x64 ZIP](https://plugins.jetbrains.com/files/17718/1203734/github-copilot-intellij-1.20.0-261-windows-x64.zip). Static inspection established:

- ZIP: 156,531,823 bytes, SHA-256 `d97b808fff89c9a2dcc10593058e15784d99c4cdf9bfdf120d222c9c0710ed9d`.
- Language server: 133,016,192 bytes, SHA-256 `c955e24080c1ee3accd71106ca2d5128ed1a03b7fdedd20a1445bb69f8238886`, valid GitHub, Inc. Authenticode. It matches the installed public binary.
- Descriptor JAR: SHA-256 `958dea60a3c0eb55e2b91ae9f9fe28d0fe91bf99dfa0914fcf315ad59b35c99a`. Modular core JAR: `f6155dfe2633821e94917594590edf42913bd23db017f1739b707bf429c2f5f3`.
- The public pkg filesystem index and compressed JavaScript were decoded as data, without executing the upstream runtime. `BYOKPersistence` retains namespace `byok`, the three provider keys, the model-key override rule and raw provider/model JSON objects. `FilePersistenceManager` and `getXdgConfigPath` retain the roots documented above.
- Save-provider/model RPC schemas retain `groupName`, `apiType` (`chatCompletions` / `responses` / `messages`), `deploymentUrl`, registration/custom-model flags and the existing capability/header fields. The custom endpoint resolver retains suffix stripping and version-base normalization. No private IDE settings, authentication material or conversations were inspected.

`plugin-120-windows-v1.xml` is sanitized metadata for this distribution. Isolated tests cover modular discovery, disabled profiles, rejection of an old plan after an upgrade, and idempotent publication using reopened durable ownership with mixed 1.19/1.20 profiles. Runtime model visibility and requests require separate client acceptance.

For an operator-invoked, read-only diagnosis of public plugin metadata, run `cargo run --release --locked -p copilot-byok-manager --example inspect_jetbrains`. It reports discovery and automatic-publication eligibility without opening BYOK or authentication files.

The upstream custom-provider flow requires a nonempty key. Missing keys refuse writing; local endpoints require an explicitly supplied key accepted by that endpoint, not an invented secret. Query-bearing URLs are unsupported because the reviewed upstream custom endpoint resolver rewrites them. This includes Azure URLs relying on `api-version`; use a query-free compatible endpoint or the IDE's built-in Azure flow pending a separately verified adapter.

Preview shows the effective inference URL. A host root uses `/v1` by default; Chat Completions/Responses accept versioned bases ending in `/vN`, while Messages requires `/v1`. A full terminal URL must match the selected protocol and survive the upstream resolver exactly. Ambiguous unversioned paths (for example `/api` or `/v1beta/openai`), mismatched protocol routes and Messages `/v2` are explicitly unsupported rather than silently changed. The adapter stores the original Connection URL; this check models the reviewed runtime's normalization, not a network probe.

## Discovery and other boundaries

Recognized default JetBrains profiles: IntelliJ IDEA/Community, PyCharm/Community, WebStorm, GoLand, CLion, Rider, PhpStorm, RubyMine, DataGrip, RustRover. Windows/macOS plugin root is `<config>/JetBrains/<product><version>/plugins`; Linux uses separate XDG data `JetBrains/<product><version>`. Custom/portable roots, Android Studio/Google roots, remote backends and renamed plugin roots are not scanned.

Discovery reads public classic JAR `META-INF/plugin.xml` (or loose metadata), exact ID `com.github.copilot`, vendor `GitHub`, version and `disabled_plugins.txt`. Descriptor candidates are public `github-copilot-intellij*.jar` / legacy `copilot.jar`, not every dependency JAR. Metadata may remain after uninstall. Missing, disabled, below-floor or malformed versions and unsafe/error states stay distinct.

Bounds: 128 root/plugin/library entries, 32 profiles, 64 MiB per descriptor JAR / 128 MiB total candidate bytes, 8192 classic ZIP entries / 2 MiB central directory, 256 KiB XML / depth 32 / 32768 events / bounded identities. Dedicated BYOK JSON: 4 MiB, depth 32, 2048 keys/array values, 512-byte keys, 64 KiB strings. Reject duplicate keys, malformed metadata, XML document types/custom entities, ZIP64/multipart layouts, linked/junction/reparse parents and nonregular sensitive files. Discovery never extracts/executes archives. Diagnostics never echo raw values.

Every enabled profile still needs official per-IDE sign-in/account checking; changed observations invalidate manual confirmation. Resource paths and JetBrains OTel import need separately verified contracts/parsers; unsupported coverage stays unknown. JetBrains is not a mandatory installation dependency of the original three-surface setup. No SQLite migration is needed; existing ownership/state and older account histories remain compatible.

## Fixed upstream evidence

### Handoff reconciliation, 2026-10-12

The original handoff section 1.3 confused shared supplier configuration with per-IDE preferences. Its [JetBrains BYOK article](https://blog.jetbrains.com/ai/2025/12/bring-your-own-key-byok-is-now-live-in-jetbrains-ides/) describes **JetBrains AI Assistant**, not GitHub Copilot. The handoff now retains shared BYOK writes and separate IDE preferences; per-IDE XML is not an alternative supplier-write target.

The fixed Windows x64 update 1190136 was downloaded again: 127292229 bytes, SHA-256 `3cbd534f931872fb9ce6f68e9a7441dfd6513a9ebe6e7d4231bd9e6562c54369`. Its language server retains valid GitHub Authenticode. Static inspection (no upstream execution or real client data) established:

- `BYOKPersistence` uses namespace `byok` and the three supplier keys above; `FilePersistenceManager` reads/writes `<directory>/<namespace>.json`. `getXdgConfigPath` selects the shared root, not an IDE options directory.
- `core-1.19.0-261.jar`, SHA-256 `edba3a5c5ffda524908846f1eb4bc42d859a1eaed3e2f432111bda13c198b85c`, declares `CopilotBYOKGroupNames`, `CopilotBYOKProviderLabels`, `CopilotModelEnabledState`, `CopilotContextWindows` and `CopilotReasoningEfforts` with storage `github-copilot.xml`. These hold per-IDE grouping, labels, disablement and model preferences; XML is not unrelated to BYOK or merely an authentication file.
- `BYOKModelService` fetches `listCustomProviderConfigs`, derives server group names and calls `reconcileLocalGroupNames`. This coordinates shared provider metadata with per-IDE preferences.

The [official XML documentation](https://docs.github.com/en/copilot/how-tos/copilot-in-your-ide/set-up-copilot/configure-in-ide?tool=jetbrains) documents language enablement and per-IDE paths; it does not document the complete XML BYOK preference schema or a stable external provider-write API. No real IDE XML, Password Safe, authentication store or conversation was opened or modified. CopilotBYOKManager leaves preferences unchanged and requires separate per-IDE official sign-in and runtime acceptance. Hashes below were computed locally from the inspected downloads. See the [isolated runtime acceptance procedure](local-validation-plan.md#jetbrains-隔离真机验收).

Dashboard source chips verify each owned provider projection independently against persisted proofs and report only its observed model count. Adding another Connection does not remove existing suppliers or select a model in a running IDE. Unsupported versions or formats, inaccessible catalogs and changed ownership remain explicit unavailable/changed states.

Verified 2026-10-10 before automatic implementation:

- [Marketplace metadata](https://plugins.jetbrains.com/api/plugins/17718) and [updates API](https://plugins.jetbrains.com/api/plugins/17718/updates?size=10) establish the GitHub identity and fixed distributions.
- [Windows x64 artifact, update 1190136](https://plugins.jetbrains.com/files/17718/1190136/github-copilot-intellij-1.19.0-261-windows-x64.zip): 127292229 bytes; locally computed SHA-256 `3cbd534f931872fb9ce6f68e9a7441dfd6513a9ebe6e7d4231bd9e6562c54369`. The contained language-server executable passed Windows Authenticode with publisher `GitHub, Inc.`. No plugin/IDE was installed; no live client credentials/configuration were inspected.
- [All-platform 252 artifact, update 1190135](https://plugins.jetbrains.com/files/17718/1190135/github-copilot-intellij-1.19.0-252.zip): fixed 575005627-byte ZIP; bounded range inspection of its central directory, public descriptor/core JARs and Windows x64 language server, not a live-latest test dependency. The descriptor is `1.19.0-252`; inspected core JAR SHA-256 is `ed8f166314b667bb40d65b7c92063dea98ed916e90e226b5fc4ea7a84b666819`. Its Windows language server is byte-identical to 261, SHA-256 `3744f0e4cdce6864b17151f422e49abce76d1fabdb3d8eb336995989ed7b8ee5`, with valid GitHub Authenticode. BYOK capability differences are Kotlin metadata, not fields; provider operations decompile identically and custom-model dispatch fields agree. These hashes were computed locally from the inspected archive. No upstream code was executed.
- Static public artifact inspection of `core-1.19.0-261.jar` BYOK command classes and the signed language server's compressed pkg JavaScript establishes `BYOKPersistence`, `FilePersistenceManager`, `getXdgConfigPath`, the `byok` namespace/key names, save-provider/model fields, protocol values and token/header semantics. The language-server runtime was not executed for this inspection.
- [Custom endpoints](https://github.blog/changelog/2026-07-14-github-copilot-for-jetbrains-expands-byok-capabilities/), [model limits/OTel](https://github.blog/changelog/2026-07-27-github-copilot-for-jetbrains-adds-improvved-opentelemetry-configuration-and-model-management/), [BYOK concepts](https://docs.github.com/en/copilot/concepts/models/bring-your-own-key), and [official sign-in](https://docs.github.com/en/copilot/how-tos/copilot-in-your-ide/set-up-copilot/install-copilot-extension?tool=jetbrains) describe client capabilities.
- [Standard directories](https://www.jetbrains.com/help/idea/directories-used-by-the-ide-to-store-settings-caches-plugins-and-logs.html), [plugin content](https://plugins.jetbrains.com/docs/intellij/plugin-content.html), and [descriptor structure](https://plugins.jetbrains.com/docs/intellij/plugin-configuration-file.html) establish public observation conventions.

## Fixtures and acceptance

`plugin-v1.xml` and `plugin-252-v1.xml` are synthetic sanitized metadata matching the inspected ID/vendor/versions. `byok-v1.json` is a synthetic inspected-namespace fixture with fake keys, model metadata and unknown user values. Tests use temporary roots; no real account, client settings, installation or live-latest dependency. Materialized files/journals reuse protected owner/LocalSystem Windows ACLs and Unix 0600 files; the Windows ACL is regression-tested before and after replacement.

Coverage: three protocols, enabled-model filtering, limits/capabilities/headers/key projection, preview non-disclosure, unmanaged/precision preservation, no-op, ownership/revocation, absent keys, unknown versions, duplicate/deep/oversize JSON, unsafe paths, shared write deduplication, one-shot/stale plans, private interrupted recovery and conditional rollback refusal. UI/browser checks exercise automatic review → single-target preview → confirmed ID-only apply, manual/version/account/usage boundaries.

Still required: an isolated current Windows IDE run to validate visibility after restart, real provider requests, policy and multi-IDE sharing.

The UI retains per-profile publication outcomes and restart/model-selection guidance after the notification disappears.

Dependencies: `quick-xml` parses bounded public XML without entity resolution; `zip` 6 reads classic descriptor JARs with only the required deflate backend. No new dependency is needed for BYOK JSON projection.
