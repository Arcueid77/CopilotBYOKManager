# CopilotBYOKManager v{{VERSION}}

After editing a saved provider, review and update its configuration across Copilot Chat in VS Code and JetBrains, Copilot CLI, and the Windows x64 Copilot App with experimental sync enabled.

- **Review changes together.** Open **Review and update** to see endpoint, protocol, provider name and model changes for each app. The preview indicates when the API key changes and keeps credential and header values private.
- **Publish to selected instances.** Pending updates are preselected. If a client configuration was edited locally, review its changes and explicitly confirm before overwriting it.
- **Retry individual targets.** Deselect a blocked target and publish to the others. After resolving the problem, retry the skipped or failed target from recent configuration actions with a fresh preview.
- **Republish to Copilot App.** If a previously published provider is missing, choose **Republish**. When Windows storage permissions need adjustment, the same preview explains the changes to the database, its journals and file inheritance.

### 下载与安装 / Downloads

{{FILES}}

Run Windows x64 Setup or extract the standalone ZIP. On macOS 15 or later, open the Universal DMG and drag the app to Applications. Verify package hashes with `SHA256SUMS.txt`.

### 简体中文

修改已保存的供应商后，可以一起复核并更新 VS Code 和 JetBrains 的 Copilot Chat、Copilot CLI，以及已开启实验性同步的 Windows x64 Copilot App。

- **一起复核变更。** 点击 **复核并更新**，逐个查看端点、协议、供应商名称和模型的变化。预览仅标记密钥是否变更，密钥和请求头的值均会隐藏。
- **批量更新选中的实例。** 待更新的实例会预先勾选。客户端若有本地修改，需在预览中明确确认覆盖。
- **单独重试。** 取消勾选受阻的目标即可先发布到其余实例。处理阻塞后，可从 **最近配置操作** 为跳过或失败的目标重新生成预览并重试。
- **重新发布到 Copilot App。** App 中缺少以前发布的供应商时，点击 **重新发布**。如果需要调整 Windows 文件权限，同一份预览会说明数据库、日志及目录继承规则的变化。

Windows x64 用户可运行安装器或解压便携 ZIP。macOS 15 及以上用户可打开 Universal DMG，将应用拖入 Applications。可用 `SHA256SUMS.txt` 核对文件。

[English guide](https://github.com/Arcueid77/CopilotBYOKManager/blob/{{COMMIT}}/docs/user-guide.md) · [中文手册](https://github.com/Arcueid77/CopilotBYOKManager/blob/{{COMMIT}}/docs/user-guide.zh-CN.md) · [Roadmap / 路线图](https://github.com/Arcueid77/CopilotBYOKManager/blob/{{COMMIT}}/ROADMAP.md)

Source: `{{COMMIT}}` · Version: `v{{VERSION}}`
