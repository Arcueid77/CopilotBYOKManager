<p align="center">
  <img src="apps/desktop/src-tauri/icons/icon.png" width="80" alt="CopilotBYOKManager logo">
</p>

<h1 align="center">CopilotBYOKManager</h1>

<p align="center"><strong>Configure one provider. Publish it safely across your Copilot clients.</strong></p>

<p align="center">Manage your endpoint, API key and models once, then publish to VS Code, Copilot CLI and supported JetBrains plugins.</p>

<p align="center">
  <a href="https://github.com/Arcueid77/CopilotBYOKManager/actions/workflows/ci.yml"><img src="https://github.com/Arcueid77/CopilotBYOKManager/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <img src="https://img.shields.io/badge/status-v0.3%20candidate-purple" alt="v0.3 candidate">
  <img src="https://img.shields.io/badge/interface-English%20%7C%20简体中文-blue" alt="English and Simplified Chinese">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="MIT license"></a>
</p>

<p align="center">
  <a href="https://arcueid77.github.io/CopilotBYOKManager/">Website</a> · <a href="#download">Download status</a> · <a href="#quick-start">Quick Start</a> · <a href="#supported-clients">Supported Clients</a> · <a href="#security">Security</a> · <a href="docs/README.md">Documentation</a> · <a href="https://github.com/Arcueid77/CopilotBYOKManager/issues">Issues</a> · <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  Community: <a href="https://linux.do">LINUX DO</a>
</p>

> **v0.5.0** adds provider templates, model tests, deployment presets, encrypted configuration transfer and automatic updates. [Download for Windows, macOS or Linux](https://github.com/Arcueid77/CopilotBYOKManager/releases/tag/v0.5.0).

![Overview — interface example with simulated data](docs/images/overview-en.png)

*Four-page interface example, captured with simulated data. [Capture details](docs/images/README.md).*

## Why CopilotBYOKManager

- **One place for providers.** Maintain endpoint, key and models together, then choose where to publish them.
- **Publish across clients.** Choose apps and publish in one step, with optional change details.
- **Respect existing configuration.** Keep unrelated providers intact and recheck current configuration before each write.

## How it works

**Add a provider → Choose apps and publish → Select the model in each client.**

Sign in to each client, then select the published model and start using it.

<a id="supported-clients"></a>

## Supported clients

Configure providers in these clients:

| Client | Mode | Current boundary and next step |
| --- | --- | --- |
| VS Code Stable 1.122+ / Insiders 1.121+ / profiles | Automatic | Owned provider groups. Select the model in the correct profile, then test. [Detection details](docs/vscode-detection.md) |
| GitHub Copilot CLI 1.0.83+ | Automatic | Multiple providers and models in `providers.json`. Restart the CLI session and select with `/model`. [Client guide](docs/user-guide.md#5-select-and-verify-the-model-in-each-client) |
| GitHub Copilot for JetBrains | Automatic on stable plugin 1.13.0+ with compatible BYOK configuration | Reopen the IDE, sign in and select the model. [Compatibility](docs/jetbrains-support.md#version-and-compatibility-boundary) |
| GitHub Copilot App | Manual or opt-in automatic sync | Official Windows x64 App with a supported provider JSON database format (first observed in 1.0.8). [Setup and key storage](docs/user-guide.md#copilot-app) |

IDEs sharing the same JetBrains runtime directory can see the same configuration. See the [version roadmap](ROADMAP.md) for upcoming work.

<a id="download"></a>

## Download and install

Choose a package from [Releases](https://github.com/Arcueid77/CopilotBYOKManager/releases):

| Platform | Package | Installation |
| --- | --- | --- |
| Windows 11 x64 | `CopilotBYOKManager-vX.Y.Z-windows-x64-setup.exe` | Run Setup; installs for the current user |
| Windows 11 x64 | `CopilotBYOKManager-vX.Y.Z-windows-x64-standalone.zip` | Extract and run; WebView2 required |
| macOS 15+, Intel / Apple Silicon | `CopilotBYOKManager-vX.Y.Z-macos-universal.dmg` | Drag the app to Applications |
| Linux x64, Ubuntu 22.04 build baseline | `CopilotBYOKManager-vX.Y.Z-linux-x64.deb` | Open the downloaded DEB with your package installer |

Windows Setup downloads WebView2 when needed.

Check `SHA256SUMS.txt` and the source SHA before installing. The standalone package runs without installation; state, OS credentials and client configuration use user storage. [Package guide](docs/release-engineering.md).

To explore now, open [the current browser frontend](apps/desktop/web/index.html) from a local source checkout. It uses sample data and performs no native writes. Use fictitious values, not real keys.

<a id="quick-start"></a>
<a id="getting-started"></a>
<a id="first-connection"></a>

## Quick start

1. Add an endpoint and API key in **Providers**, or choose **Extract providers** in **Apps** to reuse an existing configuration. The extraction review lets you save available keys in the local system credential store.
2. Fetch models or enter model IDs manually, then save the provider.
3. Review the preselected apps and profiles. You can change the selection before publishing.
4. Click **Publish configuration** and check each target's result. CLI writes, first App sync and model removal show a confirmation.
5. Select the model in the client and send a minimal, non-sensitive test request.

Requests may incur charges. See the [English user guide](docs/user-guide.md) or [中文手册](docs/user-guide.zh-CN.md) for fields, client steps, updates, revocation and recovery.

## Core features

| Feature | What it gives you |
| --- | --- |
| Central provider profiles | Endpoint, protocol, key reference, catalog and recommended model |
| Configuration reuse | Extract providers, models and available API keys. Manage existing configurations from Apps |
| Multi-client publication | Explicit targets and persistent per-target results |
| Review before write | Native-held, expiring, one-use plans and live target checks |
| Ownership-aware revoke | Remove owned configuration, preserve other providers |
| Crash-safe recovery | Private write-ahead records, conditional rollback and explicit recovery |
| Local credentials and bilingual UI | OS-held master keys; English / 简体中文; Light / Dark / System |

**Overview · Providers · Apps · About.** [Window and appearance behavior](docs/user-guide.md#current-pages) includes the Windows tray preference.

Use a provider template, check the request URL and test a model before saving a deployment preset. **About → Configuration transfer** migrates providers and optional API keys and presets with a passphrase-protected local bundle. [Migration guide](docs/configuration-transfer.md)

**About → Automatic updates** lets you check for new versions every six hours while the manager runs. On Windows x64, the installed edition can also update and restart when idle.

<a id="security"></a>

## Safety and privacy

- Never copies client OAuth tokens, cookies, SecretStorage or Password Safe.
- Stores provider master keys in the OS credential store.
- Some client formats require provider keys in on-disk configuration.
- Previews natively and rechecks targets before writing.
- Refuses changes made after plan creation and conflicts during rollback.
- Recovery data may contain sensitive configuration: do not upload it.
- No default telemetry or conversation upload.

Read [SECURITY.md](SECURITY.md) before sharing diagnostics. Use the [security page](https://github.com/Arcueid77/CopilotBYOKManager/security) for vulnerabilities, privately when that channel is enabled.

<a id="usage"></a>

## Known limits

- CLI uses the default `~/.copilot/providers.json`; custom configuration-root overrides are not supported yet. [Registry details](docs/copilot-cli-support.md)
- Copilot App SQLite sync is off by default and version-gated; JetBrains requires a compatible BYOK store and a stable plugin from 1.13.0.
- Usage, Billing and Resources/MCP/Skills/Instructions are outside this edition. Existing data remains intact. [Feature availability](docs/feature-availability.md).

## Screenshots

Images show the four-page interface with **simulated data**. Overview appears above.

| Provider editor · Light | Publication preview · Dark |
| --- | --- |
| ![Example endpoint and empty API key](docs/images/provider-en.png) | ![Simulated publication review; no native writes](docs/images/publication-en.png) |

## Sponsors

No sponsors or payment links are currently listed. Sponsorship will not determine compatibility results or make a provider the default.

<a id="everyday-use"></a>
<a id="faq"></a>

## Documentation and support

[User guide](docs/user-guide.md) · [中文手册](docs/user-guide.zh-CN.md) · [Documentation index](docs/README.md) · [Model catalogs](docs/provider-model-discovery.md) · [Implementation evidence](docs/implementation-status.md) · [Release engineering](docs/release-engineering.md)

Use [Issues](https://github.com/Arcueid77/CopilotBYOKManager/issues) with versions, steps and redacted statuses. The [release criteria](docs/release-criteria.md), [local validation plan](docs/local-validation-plan.md) and [promotion plan](docs/promotion-plan.md) are in Chinese; the [release guide](docs/release-engineering.md) covers maintainer steps in English.

<details>
<summary>Development / Build from source</summary>

CI uses Node 22, Rust 1.88.0 and [Tauri system dependencies](https://v2.tauri.app/start/prerequisites/). Windows needs MSVC/WebView2; macOS needs Xcode command-line tools. Read [AGENTS.md](AGENTS.md), [the specification](docs/mvp-implementation-spec.md) and [architecture](docs/architecture.md).

```bash
git clone https://github.com/Arcueid77/CopilotBYOKManager.git
cd CopilotBYOKManager
npm ci
npm run dev
npm run check
git diff --check
```

`main` is the development branch. `npm run build -- --no-bundle -- --locked` builds only the app. NSIS / Universal DMG and dry-run instructions: [release engineering](docs/release-engineering.md).

</details>

## License and disclaimer

[MIT](LICENSE). Independent community project; not affiliated with, sponsored by or endorsed by GitHub or JetBrains. Their names and marks belong to their respective owners. The manager does not host models, supply subscriptions or provide free credits.
