# Interface screenshot provenance

Captured 2026-12-06 from the 0.4.0 frontend at `1808b01` with the four-page UX changes in the working tree. The screenshots show the browser fallback at 1440×1024 with simulated data.

| Files | View |
| --- | --- |
| `overview-en.png`, `overview-zh-CN.png` | Overview with the instance review list, light theme |
| `provider-en.png`, `provider-zh-CN.png` | Provider editing drawer, light theme |
| `publication-en.png`, `publication-zh-CN.png` | Shared publication dialog with the model change, local edit and manual App statuses, dark theme |

The fixture uses `Example Provider`, example endpoints and fictional model IDs. VS Code Insiders has a pending model addition, CLI has a local endpoint edit and Copilot App uses manual setup. The API key field is empty. The script opens the simulated preview and stops before applying it.

Reproduce with an already installed Playwright module and browser executable:

```powershell
$env:COPILOT_BYOK_MANAGER_PLAYWRIGHT = '<absolute path to the installed playwright module>'
$env:COPILOT_BYOK_MANAGER_BROWSER = '<absolute path to a supported Chromium browser>'
node scripts/capture-readme.cjs
```

The script serves the frontend on a temporary loopback port, uses fresh browser contexts and blocks non-local requests. It checks the icon and sidebar in 18 combinations of two languages, Light/Dark/System and 960/1180/1440 px widths, then captures three views in each language.

For interaction and layout checks, run `node scripts/check-workspace.cjs` with the same browser settings. `COPILOT_BYOK_MANAGER_CAPTURE_DIR` sets the output prefix. The default `target/workspace-review-*` is ignored by Git. The suite uses a mock native API and checks the four routes, publication dialog and provider drawer in both languages and themes at 960×640, 1180×760, 1280×720 and 1440×900. `--capture-only` captures the four pages.
