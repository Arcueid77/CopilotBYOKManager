# CopilotBYOKManager v{{VERSION}}

Set up a provider once, then reuse it across Copilot Chat, Copilot CLI and Copilot App.

- **Automatic updates.** In **About → Automatic updates**, opt in to checks every six hours while the manager runs, including pre-releases. On installed Windows x64 copies you can also enable installation and restart when idle. Choose **Update later** to postpone.
- **Provider setup.** Start with one of eight templates, review client request URLs and test a model or probe its capabilities on demand. Inference tests can incur a small charge.
- **Deployment presets.** Save a group of providers, models and app instances, then review their changes together before publishing.
- **Configuration transfer.** Move providers and presets between computers using a passphrase-protected bundle. Include provider API keys only when you choose.
- **Developer environments.** Find CLI targets by environment, register persistent Dev Container folders and follow manual Remote-SSH guidance. Linux x64 now has a DEB package.

### 下载与安装 / Downloads

{{FILES}}

On Windows x64, upgrade from v0.4.2 via **About → Check for updates → Update now**, run Setup or extract the standalone ZIP. On macOS 15 or later, open the Universal DMG and drag the app to Applications. On Linux x64, open the DEB with your package installer. Verify package hashes with `SHA256SUMS.txt`.

### 简体中文

配置一次供应商，在 Copilot Chat、Copilot CLI 和 Copilot App 中复用。

- **自动更新。** 在 **关于 → 自动更新** 开启定时检查，运行期间每 6 小时检查一次，包含预发布版。Windows x64 安装版还可开启空闲时自动安装并重启。点 **稍后再更新** 可推迟安装。
- **供应商配置。** 从 8 种模板开始，核对各客户端的请求地址，按需测试模型或探测能力。推理测试可能产生少量费用。
- **发布方案。** 保存常用的供应商、模型和应用实例组合，发布前一起核对变更。
- **配置迁移。** 用带口令的加密包在多台电脑间迁移供应商和发布方案。可自行勾选需要携带的供应商 API 密钥。
- **开发环境。** 按环境查看 CLI 目标，登记 Dev Container 持久化目录，查看 Remote-SSH 手动配置指引。新增 Linux x64 DEB 安装包。

Windows x64 安装版可从 v0.4.2 的 **关于 → 检查新版 → 一键更新** 升级，也可运行 Setup 或解压独立 ZIP。macOS 15 及以上用户可打开 Universal DMG，将应用拖入 Applications。Linux x64 用户可用系统软件包安装器打开 DEB。可用 `SHA256SUMS.txt` 核对文件。

[English guide](https://github.com/Arcueid77/CopilotBYOKManager/blob/{{COMMIT}}/docs/user-guide.md) · [中文手册](https://github.com/Arcueid77/CopilotBYOKManager/blob/{{COMMIT}}/docs/user-guide.zh-CN.md) · [Roadmap / 路线图](https://github.com/Arcueid77/CopilotBYOKManager/blob/{{COMMIT}}/ROADMAP.md)

Source: `{{COMMIT}}` · Version: `v{{VERSION}}`
