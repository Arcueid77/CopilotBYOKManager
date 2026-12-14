# Developer runtime environments

Apps groups client instances by Local, WSL2, Dev Container and Remote-SSH. Configuration targets use native IDs tied to the registered or discovered resource. Selections and recoveries resolve those IDs again before preparing writes.

## VS Code profile authority

The desktop Workbench supplies its active user data profile to the language model configuration service. The service opens that profile's `languageModelsResource`, which points to `chatLanguageModels.json`. Remote-SSH, Remote-WSL and container windows use the same local profile service. The agent or extension may run remotely while the catalog still belongs to the desktop profile. A detected VS Code Server is a guidance target. Publish the catalog to the corresponding local desktop profile.

Source: [desktop profile initialization](https://github.com/microsoft/vscode/blob/23b94fbe23629aac2378d692c7e7d6f698ac19fb/src/vs/workbench/electron-browser/desktop.main.ts#L285-L298), [model configuration service](https://github.com/microsoft/vscode/blob/23b94fbe23629aac2378d692c7e7d6f698ac19fb/src/vs/workbench/contrib/chat/browser/languageModelsConfigurationService.ts#L57-L61), and [profile resources](https://github.com/microsoft/vscode/blob/23b94fbe23629aac2378d692c7e7d6f698ac19fb/src/vs/platform/userDataProfile/common/userDataProfile.ts#L204).

## WSL2 file authority

The Windows adapter gets `wsl.exe` from the system installation root. Fixed listing arguments enumerate WSL2 distributions. A bounded probe inspects running distributions only. Where its public package metadata qualifies CLI or the JetBrains plugin, the adapter projects to the CLI effective registry or the shared XDG BYOK file. The broker requires Python 3.9+ at `/usr/bin/python3` and a non-root default Linux user. Installations with unknown executable/plugin versions need manual review.

WSL1 and stopped, inaccessible or incompatible distributions remain read-only. Microsoft documents that the Windows UNC path uses the distribution's default Linux user over 9P. That does not establish equivalence to NTFS reparse-point checks or verify Unix permission changes. Windows local file checks keep `FILE_FLAG_OPEN_REPARSE_POINT` and the reparse attribute check. WSL credentials travel through the fixed Linux-side helper's bounded stdin, without a shell. The helper walks parent directories with directory file descriptors and `O_NOFOLLOW`, checks ownership, uses exact before bytes for conditional writes, and replaces the file in the same directory with mode 0600. Rollback uses the same protocol and refuses changed bytes. Set an existing configuration file to mode 0600 before automatic publication.

Source: [WSL filesystem interop](https://learn.microsoft.com/en-us/windows/dev-environment/wsl-interop#file-system-interop), [Linux permissions in WSL](https://learn.microsoft.com/en-us/windows/wsl/file-permissions), and [Windows WSL command reference](https://learn.microsoft.com/en-us/windows/wsl/basic-commands).

## Explicit mappings

- **Dev Container**. Choose a persistent Copilot CLI configuration folder in the native picker. Local filesystem mounts use the existing safe file adapter. On Windows a WSL namespace picker result is translated into a Linux broker target under the known running distribution and user home. Choose the folder consumed by the container's CLI. A local container runtime and its CLI version are outside this observation.
- **Remote-SSH**. Register a host alias for a manual Copilot CLI target. Review the server configuration using your existing SSH client. Registration runs no SSH command and does not inspect SSH configuration, private keys, agents or client credentials.

Fixture checks cover WSL2 listing and distro identity, UNC mapping, SSH alias validation and the existing native plan and conditional rollback. The development host has no installed WSL distribution. WSL9P interop, Python broker I/O and remote client consumption still require validation in a dedicated environment.
