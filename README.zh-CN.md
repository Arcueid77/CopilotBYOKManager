<p align="center">
  <img src="apps/desktop/src-tauri/icons/icon.png" width="80" alt="CopilotBYOKManager 图标">
</p>

<h1 align="center">CopilotBYOKManager</h1>

<p align="center"><strong>Provider 一次配置，安全发布到多个 Copilot 客户端。</strong></p>

<p align="center">集中管理端点、密钥和模型，一键发布到 VS Code、Copilot CLI 与支持的 JetBrains 插件。</p>

<p align="center">
  <a href="https://github.com/Arcueid77/CopilotBYOKManager/actions/workflows/ci.yml"><img src="https://github.com/Arcueid77/CopilotBYOKManager/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <img src="https://img.shields.io/badge/status-v0.3%20candidate-purple" alt="v0.3 候选版">
  <img src="https://img.shields.io/badge/interface-English%20%7C%20简体中文-blue" alt="中英文界面">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="MIT 许可证"></a>
</p>

<p align="center">
  <a href="https://arcueid77.github.io/CopilotBYOKManager/?lang=zh">官网</a> · <a href="#download">下载状态</a> · <a href="#quick-start">快速上手</a> · <a href="#supported-clients">支持客户端</a> · <a href="#security">安全</a> · <a href="docs/README.md">文档</a> · <a href="https://github.com/Arcueid77/CopilotBYOKManager/issues">问题反馈</a> · <a href="README.md">English</a>
</p>

<p align="center">
  社区友链：<a href="https://linux.do">LINUX DO</a>
</p>

> **v0.5.0** 新增供应商模板、模型测试、发布方案、加密配置迁移和自动更新。[下载 Windows、macOS 或 Linux 安装包](https://github.com/Arcueid77/CopilotBYOKManager/releases/tag/v0.5.0)。

![总览：四页界面示例，使用模拟数据](docs/images/overview-zh-CN.png)

*四页界面示例，使用模拟数据。[截图说明](docs/images/README.md)。*

## 为什么使用 CopilotBYOKManager

- **Provider 在一处维护。** 地址、密钥和模型放在一起，再选择要发布的应用。
- **一键发布到多个客户端。** 选择应用后发布，也可按需查看具体改动。
- **尊重已有配置。** 保留其他供应商；每次写入前重新检查当前配置。

## 工作方式

**添加供应商 → 选择应用并发布 → 在客户端选用模型。**

在各客户端完成登录，选用发布的模型即可开始使用。

<a id="supported-clients"></a>

## 支持客户端

支持以下客户端的供应商配置：

| 客户端 | 方式 | 当前边界与下一步 |
| --- | --- | --- |
| VS Code 稳定版 1.122 起 / Insiders 1.121 起 / 配置档案 | 自动 | 受管供应商分组。在对应档案选用模型并测试。[检测细节](docs/vscode-detection.md) |
| GitHub Copilot CLI 1.0.83 起 | 自动 | 通过 `providers.json` 同时配置多个供应商和模型。重启 CLI 会话后用 `/model` 选择。[客户端手册](docs/user-guide.zh-CN.md#5-到客户端里选用并验证) |
| JetBrains GitHub Copilot 插件 | 稳定版 1.13.0 起，BYOK 格式兼容即可自动发布 | 重启 IDE，登录后选择模型。[兼容范围](docs/jetbrains-support.md#version-and-compatibility-boundary) |
| GitHub Copilot App | 手动配置或启用实验性自动同步 | 官方 Windows x64 App 需通过供应商 JSON 数据库格式检查（首见于 1.0.8）。[操作步骤与密钥存储](docs/user-guide.zh-CN.md#copilot-app) |

共用 JetBrains 运行时目录的 IDE 可以看到同一份配置。后续版本计划见[路线图](ROADMAP.md#中文路线图)。

<a id="download"></a>

## 下载与安装

在 [Releases](https://github.com/Arcueid77/CopilotBYOKManager/releases) 选择所需安装包：

| 平台 | 安装包 | 安装方式 |
| --- | --- | --- |
| Windows 11 x64 | `CopilotBYOKManager-vX.Y.Z-windows-x64-setup.exe` | 运行安装器，安装到当前用户 |
| Windows 11 x64 | `CopilotBYOKManager-vX.Y.Z-windows-x64-standalone.zip` | 解压后运行，需要 WebView2 |
| macOS 15+，Intel / Apple Silicon | `CopilotBYOKManager-vX.Y.Z-macos-universal.dmg` | 将应用拖入 Applications |
| Linux x64，Ubuntu 22.04 构建基线 | `CopilotBYOKManager-vX.Y.Z-linux-x64.deb` | 用系统软件包安装器打开下载的 DEB 文件 |

Windows 安装器会在需要时下载 WebView2。

安装前核对 `SHA256SUMS.txt` 与源码 SHA。Standalone 为免安装版；状态、系统凭据和客户端配置使用用户存储。[安装包说明（英文）](docs/release-engineering.md)。

现在即可从本地源码打开[当前浏览器前端](apps/desktop/web/index.html)。它使用示例数据，不执行原生写入；请填写虚构数据，不要输入真实密钥。

<a id="quick-start"></a>
<a id="getting-started"></a>
<a id="first-connection"></a>

## 快速上手

1. 在 **供应商**添加端点和 API Key，或在 **应用**中提取已有配置。提取时可确认将可用密钥保存到本机系统凭据库。
2. 获取模型目录或手动填写模型 ID，再保存供应商。
3. 核对默认勾选的应用和档案，需要时调整选择。
4. 点 **发布配置**，查看各目标的结果。发布到 CLI、首次同步到 App 或移除模型时，界面会要求确认。
5. 在客户端选用模型，发送一条不含敏感内容的最小测试请求。

真实请求可能产生费用。字段、客户端步骤、更新、撤销和恢复见[中文手册](docs/user-guide.zh-CN.md)与[English guide](docs/user-guide.md)。

## 核心功能

| 功能 | 提供什么 |
| --- | --- |
| 集中管理供应商 | 端点、协议、密钥引用、模型目录和推荐模型 |
| 复用已有配置 | 提取供应商、模型和可用密钥，在应用页管理原有配置 |
| 多客户端发布 | 明确选择目标，保留逐目标结果 |
| 写入前审核 | 原生持有、到期失效、单次消费的计划与目标重检 |
| 按归属撤销 | 仅清理受管配置，保留其他供应商 |
| 中断后安全恢复 | 私有写前日志、条件回滚与明确恢复入口 |
| 本地凭据与双语界面 | 系统凭据库保存主密钥；中英文；浅色 / 深色 / 跟随系统 |

**总览 · 供应商 · 应用 · 关于。**[窗口与外观说明](docs/user-guide.zh-CN.md#当前四个页面)包含 Windows 托盘选项。

通过供应商模板填写配置，核对请求地址、测试模型，再保存发布方案。到 **关于 → 配置迁移** 可用带口令的加密包迁移供应商，并按需携带 API 密钥和发布方案。[多机迁移步骤](docs/user-guide.zh-CN.md#保存发布方案和迁移配置)

在 **关于 → 自动更新** 可开启运行期间每 6 小时检查一次新版。Windows x64 安装版还可开启空闲时自动安装并重启。

<a id="security"></a>

## 安全与隐私

- 不复制客户端 OAuth Token、Cookie、SecretStorage 或 Password Safe。
- Provider 主密钥保存在系统凭据库。
- 部分客户端格式要求将 Provider Key 写入磁盘配置。
- 写入前生成原生预览，并再次核对目标。
- 计划生成后配置再次变化时拒绝写入，回滚时不覆盖后续改动。
- 恢复数据可能含敏感配置，不得上传。
- 不添加默认遥测或对话上传。

分享诊断前阅读 [SECURITY.md](SECURITY.md)。漏洞通过[安全页面](https://github.com/Arcueid77/CopilotBYOKManager/security)反馈；开启私密报告时，请使用私密渠道。

<a id="usage"></a>

## 已知限制

- CLI 使用默认的 `~/.copilot/providers.json`，暂不支持自定义配置根目录。[注册表说明](docs/copilot-cli-support.md)
- Copilot App SQLite 同步默认关闭，兼容范围由供应商数据库格式决定。JetBrains 需要 1.13.0 起的稳定版插件与兼容的 BYOK 配置。
- Usage、Billing、Resources/MCP/Skills/Instructions 不属于本核心版。已有数据保留。[功能记录](docs/feature-availability.md)。

## 界面截图

四页界面示例，使用**模拟数据**。总览见首屏。

| 供应商编辑 · 浅色 | 发布预览 · 深色 |
| --- | --- |
| ![示例端点与空密钥](docs/images/provider-zh-CN.png) | ![模拟发布审核，不写入客户端](docs/images/publication-zh-CN.png) |

## 赞助

目前未列出赞助商或付款链接。赞助不会影响兼容性测试结论，也不会让供应商自动成为默认项。

<a id="everyday-use"></a>
<a id="faq"></a>

## 文档与支持

[用户手册](docs/user-guide.zh-CN.md) · [English guide](docs/user-guide.md) · [文档索引](docs/README.md) · [模型目录](docs/provider-model-discovery.md) · [实现证据](docs/implementation-status.md) · [发行工程（英文）](docs/release-engineering.md)

使用问题提交 [Issues](https://github.com/Arcueid77/CopilotBYOKManager/issues)，附版本、步骤和脱敏状态。[发布标准](docs/release-criteria.md)、[本机验证计划](docs/local-validation-plan.md)和[推广计划](docs/promotion-plan.md)保留详细中文说明。

<details>
<summary>开发 / 从源码构建</summary>

CI 使用 Node 22、Rust 1.88.0 与 [Tauri 系统依赖](https://v2.tauri.app/start/prerequisites/)。Windows 需要 MSVC/WebView2；macOS 需要 Xcode 命令行工具。修改前阅读 [AGENTS.md](AGENTS.md)、[规范](docs/mvp-implementation-spec.md)和[架构](docs/architecture.md)。

```bash
git clone https://github.com/Arcueid77/CopilotBYOKManager.git
cd CopilotBYOKManager
npm ci
npm run dev
npm run check
git diff --check
```

开发分支为 `main`。`npm run build -- --no-bundle -- --locked` 只构建应用。NSIS / Universal DMG 和 dry-run 步骤见[发行工程（英文）](docs/release-engineering.md)。

</details>

## 许可证与声明

[MIT](LICENSE)。独立社区项目，与 GitHub、JetBrains 无隶属、赞助或背书关系；相关名称和商标属于各自权利人。本软件不托管模型、不提供订阅或免费额度。
