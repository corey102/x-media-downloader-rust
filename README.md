
# X Rust Media

一个基于 Rust 开发的轻量级 Windows 媒体下载与归档工具。

A lightweight, beginner-friendly Rust tool for downloading and archiving media from X (Twitter), with batch processing and duplicate detection.

![Version](https://img.shields.io/badge/version-0.5.0-blue)
![Platform](https://img.shields.io/badge/platform-Windows-blue)
![Language](https://img.shields.io/badge/language-Rust-orange)
![Tests](https://img.shields.io/badge/offline_tests-27_passed-green)
![Status](https://img.shields.io/badge/status-private_review-yellow)
![Security](https://img.shields.io/badge/security-patch_pending-red)

## V0.6.0 重大功能更新｜回复媒体补扫（评审版）

**2027-01-02：** V0.6.0 Windows x64 功能评审预发行版已发布：26 项 Rust 单元测试、Release 编译及 5 项 EXE 离线输入检查全部通过。

- 新增按 Handle 补扫账号本人回复中直接附带的图片、视频及动图，并独立统计。
- 新增默认配置 `"include_replies": true`、`--no-replies` 关闭选项、独立分页和合并去重。
- 保留原有账号归档路径、命名、单条 Post 输入及本地索引设计。升级前请备份数据和配置。
- 回复补扫需要另行授权的 X 官方 API Token（`X_MEDIA_API_TOKEN`）；仅 Cookie 时不会误报补扫完成。实际覆盖范围取决于平台授权与接口可见范围。

**获取 V0.6.0：** [查看评审分支源码](https://github.com/corey102/x-media-downloader-rust/tree/v0.6.0-review) · [详细使用与升级指南](https://github.com/corey102/x-media-downloader-rust/blob/v0.6.0-review/README.md) · [版本更新日志](https://github.com/corey102/x-media-downloader-rust/blob/v0.6.0-review/CHANGELOG.md)

**Windows x64 直接下载：** [便携版 ZIP（推荐）](https://github.com/corey102/x-media-downloader-rust/releases/download/v0.6.0-review/X_Rust_Media_V0.6.0_windows-x64_review.zip) · [单独 EXE](https://github.com/corey102/x-media-downloader-rust/releases/download/v0.6.0-review/x_rust_media.exe) · [SHA-256 校验](https://github.com/corey102/x-media-downloader-rust/releases/download/v0.6.0-review/SHA256SUMS.txt) · [Release / Assets](https://github.com/corey102/x-media-downloader-rust/releases/tag/v0.6.0-review)。完整解压后先运行 `Start_Offline_Check.bat`，已编译 EXE 无需 Rust；在线使用仍需本地授权配置。单独 EXE 需搭配配置文件。

**发行状态：** Windows 构建及离线测试已通过，详见 [构建记录](https://github.com/corey102/x-media-downloader-rust/actions/runs/53269307712)；真实 X 联网下载、第三方许可及已知依赖安全问题仍待处理。本次为预发行版，不是正式生产发行。默认分支仍为 V0.5.0，已有 [V0.5.0 Release](https://github.com/corey102/x-media-downloader-rust/releases/tag/v0.5.0-private-review) 保留。

---

> **默认分支：V0.5.0 私有审查候选版**
>
> 已完成本地编译、19项自动化单元测试及8项EXE离线测试。
> 实际联网功能、第三方授权及许可证尚未完成验证。
> 当前存在已知依赖安全问题，计划在V0.5.1中处理。
> 本版本不属于正式公开发行版。

---

## 1. 项目介绍

X Rust Media 是一个面向 Windows 用户的本地媒体下载与归档工具。

项目旨在减少手动保存媒体文件、整理目录和识别重复文件所花费的时间，并通过批量处理、增量下载及本地数据库索引，提高媒体归档效率。

本项目采用 AI 辅助开发，希望让没有专业编程背景的用户，也能够理解软件的功能、部署方式及基本工作原理。

仅用于保存自己拥有权利或已获得授权的媒体内容。

### 获取与运行方式

本项目提供两种使用方式，可根据自身情况选择：

- **源码方式（Code）：** 进入 [源码仓库（Code）](https://github.com/corey102/x-media-downloader-rust)，点击 `Code` → `Download ZIP` 下载源码，解压后参照第5节完成环境安装、编译及运行检查。
- **便携 EXE 方式（推荐新手）：** 进入 [V0.5.0 Release / Assets](https://github.com/corey102/x-media-downloader-rust/releases/tag/v0.5.0-private-review)，或直接 [下载 Windows x64 便携版 ZIP](https://github.com/corey102/x-media-downloader-rust/releases/download/v0.5.0-private-review/X_Rust_Media_V0.5.0_windows-x64_review.zip)。完整解压后即可使用其中的 `x_rust_media.exe`，无须自行安装 Rust、Cargo 或编译工具链。首次使用建议双击 `Start_Offline_Check.bat` 进行离线检查。

当前便携版为预发行审查版本，尚未完成联网功能及授权验证。下载后建议按照 Release 页面说明校验 SHA-256。

## 2. 核心功能

| 功能 | 说明 |
|---|---|
| 单账号任务 | 扫描指定账号可访问的历史媒体 |
| 多账号任务 | 批量处理多个账号 |
| 单条 Post 任务 | 仅处理指定 Post 自身的媒体 |
| 多条 Post 任务 | 批量处理多个 Post 链接 |
| 混合任务 | 同时输入账号和 Post 链接 |
| 图片质量选择 | 选择平台提供的最高可用图片版本 |
| 视频质量选择 | 选择平台提供的最高可用 MP4 版本 |
| 增量下载 | 复用已有媒体索引，减少重复处理 |
| 重复检测 | 结合媒体标识、文件名及 SHA-256 |
| SQLite 索引 | 持久化管理本地媒体记录 |
| 并发处理 | 支持账号及媒体下载并发 |
| 运行报告 | 输出 CSV 和 JSON 格式的运行记录 |
| 离线检查 | 无需访问 X 即可检查输入格式 |

以上为程序设计功能。实际联网下载效果尚未完成验证。

最高可用质量不等于上传前的原始文件质量。

## 3. 支持的输入方式

以下均为格式示例，不代表真实可访问内容。

### 单个账号

    @example

也可以指定本地显示名称：

    Example@example

### 多个账号

    @example,@example2,@example3

### 单条 Post

    https://x.com/example/status/123

### 多条 Post

    https://x.com/example/status/123,https://x.com/example/status/456

### 账号与 Post 混合输入

    @example,https://x.com/example2/status/456

多个目标之间使用英文逗号分隔。

同一 Post 的重复链接会进行去重。

## 4. 运行环境

当前主要面向 Windows 64 位环境。

需要：

- Rust及Cargo
- Windows MSVC编译工具链
- Visual Studio C++ Build Tools（如本地环境缺少相关组件）
- 足够的本地磁盘空间

Rust安装地址：

https://rustup.rs/

当前版本已在 Rust 1.101.0 环境下完成本地构建。

其他操作系统尚未进行兼容性验证。

## 5. 快速开始

本章节仅介绍本地构建及离线检查。

### 第一步：获取项目

从 GitHub 仓库下载源码 ZIP 文件。

解压至自己选择的普通目录，例如：

    C:\Tools\x-rust-media

不要解压至 Windows 系统目录。

### 第二步：安装 Rust

访问：

https://rustup.rs/

按照提示完成安装。

安装完成后，重新打开 PowerShell，执行：

    rustc --version
    cargo --version

如果能够显示版本号，说明相关命令已经可用。

### 第三步：创建本地配置

在项目目录中找到：

    settings.example.json

复制该文件，将副本重命名为：

    settings.json

建议在 Windows 文件资源管理器中启用文件扩展名显示，避免误命名为 settings.json.json。

离线测试期间，请保持 Cookie、代理及账号字段为空。

### 第四步：编译程序

双击：

    build.bat

程序将执行自动化测试，并在测试成功后构建 Release 版本。

首次构建需要联网获取 Rust 依赖，但这不等同于访问 X。

也可以在 PowerShell 中执行：

    cargo test --locked
    cargo build --release --locked

构建成功后，EXE 位于：

    target\release\x_rust_media.exe

如构建失败，请先排查问题，不要继续运行。

### 第五步：离线检查

双击：

    check.bat

根据提示输入账号或 Post 链接。

例如：

    @example

也可以在 PowerShell 中执行：

    .\target\release\x_rust_media.exe --targets "@example" --check

离线检查模式用于验证输入格式及配置解析。

它不访问 X、不下载媒体，也不验证登录状态。

## 6. 配置文件说明

本地配置文件：

    settings.json

| 参数 | 作用 |
|---|---|
| cookie | 本地授权凭证字段，离线检查时保持为空 |
| save_dir | 媒体保存目录 |
| accounts | 默认任务目标 |
| account_workers | 账号处理并发数 |
| download_workers | 媒体下载并发数 |
| mode | 运行模式 |
| max_pages | 最大扫描页数 |
| page_delay_ms | 页面请求间隔 |
| download_attempts | 下载尝试次数 |
| max_file_mb | 单文件大小限制 |
| proxy | 本地代理配置 |
| no_progress_pages | 连续无新增媒体的停止条件 |
| show_skip_log | 是否显示跳过记录 |

默认保存目录：

    ./downloads

也可以使用自己选择的目录，例如：

    D:/Media

Windows 路径建议使用正斜杠，避免 JSON 转义问题。

请以项目中的 settings.example.json 为实际配置结构依据。

### 6.1 Cookie配置指南

**第一步：** 使用 Chrome 或 Edge 浏览器打开 https://x.com/，登录自己的 X 账号。

**第二步：** 按 `F12` 打开浏览器开发者工具。`auth_token` 和 `ct0` 属于敏感会话凭证，请勿公开分享或截图泄露。

**第三步：** 打开软件目录中的 `settings.json`，找到 `cookie` 字段。仅在满足第8节联网使用前置条件后，将通过授权方式获得的对应值分别填写在等号后面：

```json
"cookie": "auth_token=; ct0=;",
```

保存配置文件即可。当前 V0.5.0 进行离线测试时请保持原字段为空。

**注意：** 请勿将包含真实 Cookie 的配置文件上传至 GitHub。

## 7. 运行模式

程序提供以下三种模式：

| 模式 | 参数 |
|---|---|
| 完整模式 | full |
| 增量模式 | incremental |
| 快速模式 | fast |

默认采用 incremental 增量模式。

三种模式的实际联网表现及历史覆盖范围仍需进一步验证。

## 8. 联网使用的前置条件

当前代码依赖原 xd 工具提供的网页请求模板，而非已确认授权的公开 API。

在使用联网功能前，必须确认：

- 已获得适当的平台访问授权。
- 已确认第三方代码及请求模板的使用许可。
- 已完成必要的安全审查。
- 对目标媒体拥有保存或使用权利。

项目提供的 api_template.example.json 仅用于结构审查，不包含实际授权头，也不能作为可用的授权配置。

当前本地配置包含明文凭据字段，应保护文件及设备访问权限。

后续计划评估官方授权接口及系统凭据存储方案。

在上述条件未满足之前，仅建议使用本地构建和离线检查功能。

## 9. 媒体归档与文件管理

程序设计为按账号归档媒体，并通过 SQLite 索引管理历史记录。

目录结构示意：

    downloads/
    ├── 账号目录/
    │   ├── 图片文件
    │   ├── 视频文件
    │   └── .xmedia_index.sqlite3
    └── .x_rust_manager/
        ├── report_时间戳.csv
        ├── skip_details_时间戳.csv
        └── performance_时间戳.json

实际目录及文件名以程序运行结果为准。

重复检测涉及：

- Post ID及媒体序号
- 媒体唯一标识
- 本地文件名
- SHA-256文件哈希
- 持久化数据库索引

不要随意删除历史索引数据库。

不要同时运行两个使用相同保存目录的程序实例。

不要打开来源不可信的 SQLite 数据库及其配套 WAL 文件。

## 10. 运行报告

程序设计为生成以下报告：

| 文件 | 用途 |
|---|---|
| report_*.csv | 任务执行结果 |
| skip_details_*.csv | 跳过及重复媒体记录 |
| performance_*.json | 下载性能及运行统计 |

报告可能包含账号、Post ID、文件名、本地目录及使用记录。

请勿直接将真实运行报告上传至 GitHub 或公开分享。

## 11. 测试与验证状态

V0.5.0 已完成以下本地测试：

| 检查项目 | 结果 |
|---|---|
| Cargo check | 通过 |
| 自动化单元测试 | 19/19通过 |
| EXE Release构建 | 通过 |
| EXE离线输入测试 | 8/8通过 |
| 配置隐私初步检查 | 通过 |
| Cargo.lock敏感关键词检查 | 无匹配 |
| Cargo Audit安全扫描 | 未通过 |
| Cargo Deny安全公告检查 | 未通过 |
| 实际联网下载测试 | 待验证 |
| V0.4历史数据兼容性 | 待验证 |
| 第三方许可证审查 | 待完成 |
| 接口来源及授权审查 | 待完成 |

合计27项自动化及EXE离线测试通过。

测试通过不代表程序不存在安全问题，也不代表实际联网功能已经验证。

当前构建存在未使用方法的 dead_code 编译警告，尚未处理。

## 12. 已知安全问题

### SQLite依赖安全漏洞

当前依赖关系：

    rusqlite 0.32.1
    └── libsqlite3-sys 0.30.1

安全公告：

- RUSTSEC-2026-0459
- CVE-2026-119375
- CVSS 6.8

涉及特定 SQLite 数据库及 WAL 文件组合可能导致的内存信息泄露。

计划在 V0.5.1 中升级至包含修复的依赖版本。

参考：

https://rustsec.org/advisories/RUSTSEC-2026-0459

### chrono停止维护

当前版本：

    chrono 0.4.46

安全审查工具报告该依赖已停止维护。

计划在 V0.5.1 中评估使用 Jiff 替代，并进行时间格式、时区及历史数据兼容性测试。

参考：

https://rustsec.org/advisories/RUSTSEC-2026-0543

上述问题目前均未完成修复。

## 13. 隐私与安全

以下文件及信息不得提交至公开仓库：

- settings.json
- api_template.json
- Cookie及授权凭证
- 代理账号及密码
- 实际下载的媒体文件
- SQLite数据库及WAL文件
- 真实运行日志及报告
- 本地私人目录及个人信息

项目提供 .gitignore 作为辅助保护措施。

但 .gitignore 不能替代人工检查，也不会自动删除已经提交到 Git 历史中的敏感信息。

通过 GitHub 网页手动上传文件时，仍需逐一确认上传内容。

## 14. 常见问题

### 找不到cargo命令

确认已经安装 Rust，并重新打开终端。

### 编译失败

检查 Rust、C++ Build Tools 及依赖下载状态。

分享错误信息前，请删除私人路径、账号及凭证。

### JSON配置错误

检查双引号、英文逗号及文件扩展名。

### PowerShell读取中文源码时出现乱码

Windows PowerShell 5.1 可尝试使用：

    Get-Content .\src\main.rs -Encoding UTF8

### 无法访问接口

先确认授权、接口兼容性及平台状态。

不要反复重试或尝试规避访问限制。

### 下载文件不完整

账号权限、接口限制、内容删除及扫描停止条件均可能影响结果。

程序不保证完整历史覆盖。

仅提供 HLS 的视频也不保证支持。

## 15. 版本历史

### V0.4

作者此前实际运行过的版本基线。

### V0.5.0

当前私有审查候选版本。

主要新增：

- 指定 Post 链接输入
- 多个 Post 链接输入
- 账号与 Post 混合输入
- 指定 Post 媒体范围控制
- 对应的输入及媒体解析测试

已完成本地编译及27项测试。

尚未完成安全修复及联网验收。

### V0.5.1（计划）

安全修复候选版本，尚未发布。

## 16. Roadmap

- [x] 基础媒体归档功能
- [x] 多目标任务输入
- [x] 指定Post链接支持
- [x] 混合输入支持
- [x] 本地SQLite索引
- [x] 自动化单元测试
- [x] Windows Release构建
- [x] 依赖版本锁定
- [ ] SQLite依赖安全修复
- [ ] chrono替代方案
- [ ] 历史数据兼容性验证
- [ ] 第三方来源及授权审查
- [ ] 第三方许可证审查
- [ ] 官方授权接口评估
- [ ] 本地凭据安全存储
- [ ] 实际联网功能验证
- [ ] 正式公开发行

## 17. License

项目许可证尚未确定。

当前项目仅供作者私有审查，不应视为已经开源或获得再分发授权。

第三方代码及依赖的许可证需单独审查。

## 18. Disclaimer

本项目与 X Corp. 不存在官方关联。

使用者应遵守适用法律、平台服务条款及相关知识产权规定。

仅处理自己有权访问和保存的媒体内容。

参考：

- https://x.com/en/tos
- https://help.x.com/en/rules-and-policies/x-automation

---

Built with Rust and AI-assisted development.
