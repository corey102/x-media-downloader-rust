# Security Policy / 安全政策

## 1. Project Status / 项目状态

X Rust Media is a personal, AI-assisted Rust project for media
downloading and archiving on Windows.

The current version is V0.5.0, a review candidate.
It is not a production-ready release.

本项目是一个采用 AI 辅助开发的个人 Rust 媒体下载与归档工具，
当前主要面向 Windows 平台。

V0.5.0 为审查候选版本，尚未达到正式发行条件。

## 2. Supported Versions / 版本安全支持状态

| Version | Status | Security Support |
|---|---|---|
| V0.4 and earlier | Historical versions / 历史版本 | Not maintained / 不再维护 |
| V0.5.0 | Review candidate / 审查候选版 | Known issues pending / 存在待修复问题 |
| V0.5.1 | Planned / 计划版本 | Not released / 尚未发布 |

There is currently no production-ready version with guaranteed
security support.

目前尚无提供持续安全维护保证的正式发行版本。

## 3. Known Security and Maintenance Issues / 已知安全及维护问题

### SQLite dependency vulnerability

- rusqlite: 0.32.1
- libsqlite3-sys: 0.30.1
- Advisory: RUSTSEC-2026-0459
- CVE: CVE-2026-119375

Reported by local Rust dependency security audits.

A dependency upgrade and regression testing are planned for V0.5.1.

Do not open untrusted SQLite databases or their associated WAL files.

本地依赖安全审查已报告 SQLite 相关安全漏洞。
计划在 V0.5.1 中升级相关依赖并执行回归测试。

请勿打开来源不可信的 SQLite 数据库及其配套 WAL 文件。

Tracking issue:
https://github.com/corey102/x-media-downloader-rust/issues/1

### chrono maintenance status

- chrono: 0.4.46
- Advisory: RUSTSEC-2026-0543

Local dependency audits reported that chrono is unmaintained.

The project plans to evaluate Jiff as a replacement in V0.5.1.

本地依赖审查工具报告 chrono 已停止维护。
计划在 V0.5.1 中评估使用 Jiff 替代，并验证时间处理兼容性。

Tracking issue:
https://github.com/corey102/x-media-downloader-rust/issues/2

## 4. Reporting a Vulnerability / 报告安全漏洞

Please report potential security vulnerabilities privately through
GitHub's private vulnerability reporting feature.

Repository:
https://github.com/corey102/x-media-downloader-rust

Navigate to:

Security and quality > Advisories > Report a vulnerability

请通过 GitHub 的私有漏洞报告功能提交安全问题。

不要在公开 Issue、Pull Request、评论或讨论中发布
尚未修复的漏洞利用细节及敏感凭证。

Please include, where available:

- Affected project version
- Operating system and environment
- Description of the vulnerability
- Sanitized reproduction steps
- Potential security impact
- Suggested mitigation

建议提供以下信息：

- 受影响的软件版本
- 操作系统及运行环境
- 漏洞描述
- 已脱敏的问题复现步骤
- 可能造成的安全影响
- 建议的缓解措施

Reports will be reviewed on a best-effort basis.

As this is a personal project, no fixed response or remediation
timeline is guaranteed.

本项目由个人维护，安全报告将在可行范围内进行处理，
不承诺固定的响应时间或漏洞修复时限。

## 5. Sensitive Information / 敏感信息保护

Never publish, upload or share the following information:

- Cookie and session credentials
- Authorization headers
- API keys and access tokens
- Proxy usernames and passwords
- Personal account information
- Actual settings.json
- Actual api_template.json
- Private local file paths
- Downloaded media files
- SQLite databases and WAL files
- Unredacted logs and reports

请勿公开、上传或分享以下信息：

- Cookie 及会话凭证
- Authorization 授权头
- API Key 及访问令牌
- 代理账号及密码
- 个人账号信息
- 实际使用的 settings.json
- 实际使用的 api_template.json
- 私人本地文件路径
- 实际下载的媒体文件
- SQLite 数据库及 WAL 文件
- 未脱敏的运行日志及报告

The example configuration files are provided for structural reference
and must not contain real credentials.

示例配置文件仅供结构参考，不应包含任何真实授权凭证。

## 6. Credential Storage / 本地凭据存储

The current version may store credentials in plaintext configuration
files on the user's local device.

Users should protect their local configuration files and restrict
unauthorized access.

Do not distribute configured application folders to other users.

If credentials are suspected of being exposed, revoke or invalidate
them and obtain new credentials through authorized channels.

当前版本可能以明文形式在本地配置文件中保存授权凭证。

使用者应妥善保护配置文件及设备访问权限，
不得直接分发包含真实配置的程序目录。

如果怀疑凭据已经泄露，应及时撤销或使其失效，
并通过授权渠道获取新的凭据。

## 7. Security Monitoring / 安全监测

The project uses or evaluates the following security mechanisms:

- GitHub Secret Scanning
- GitHub Dependabot Alerts
- Dependabot Malware Alerts
- Private Vulnerability Reporting
- Cargo Audit
- Cargo Deny
- Manual source code and privacy reviews

Security monitoring results do not guarantee that the software
is free from vulnerabilities.

安全检测结果不能保证软件不存在未知漏洞。
项目仍需要持续进行依赖审查、安全修复及回归测试。

## 8. Authorized Use / 授权使用

The current release is intended for local building and offline review.

Network functionality has not completed authorization,
compatibility and security verification.

Users must comply with applicable laws, platform terms, access
permissions and intellectual property requirements.

Only download or archive media that you are authorized to access
and retain.

Do not bypass authentication, access restrictions or rate limits.

当前版本主要用于本地构建及离线审查。

联网功能尚未完成授权、兼容性及安全验证。

使用者应遵守适用法律、平台服务条款、访问权限及知识产权要求。

仅下载或归档自己有权访问和保存的媒体内容。

不得绕过身份验证、访问限制及平台限流机制。

## 9. Security Maintenance / 安全维护

Security improvements are expected to be tracked through GitHub
Issues, CHANGELOG.md and version-specific release notes.

Users should review known issues and release status before using
a new version.

后续安全改进计划通过 GitHub Issues、CHANGELOG.md
及各版本发行说明进行记录。

使用新版本前，请检查已知问题和发行状态。

---

This project is not affiliated with or endorsed by X Corp.

本项目与 X Corp. 不存在官方关联。
