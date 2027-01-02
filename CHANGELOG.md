
# Changelog

本文件记录 X Rust Media 的主要版本变更、测试结果、
已知问题及后续开发计划。

版本管理参考：

- Keep a Changelog：https://keepachangelog.com/
- Semantic Versioning：https://semver.org/

## [Unreleased]

### Planned / 计划

- 升级 rusqlite 及相关 SQLite 依赖，修复已知安全问题。
- 评估使用 Jiff 替代 chrono。
- 验证时间格式、时区及历史数据兼容性。
- 完成依赖安全扫描及许可证审查。
- 完成第三方代码来源及接口授权审查。
- 评估官方授权接口及本地凭据安全存储方案。
- 优化构建脚本，评估强制使用 --locked 参数。
- 完善 README 文档。
- 在满足授权及安全条件后验证实际联网功能。

以上内容尚未实现，不属于当前版本的已完成功能。

## [0.6.0] - 2027-01-02

Status: Windows x64 Functional Review Prerelease / 功能评审预发行版

- 新增本人回复媒体补扫、独立分页、统计和合并去重。
- 默认 include_replies: true，可用 --no-replies 关闭。
- 需授权官方 X API Token；缺少 Token 时明确报告回复未补扫。
- 新增离线回归测试、配置与升级指南。
- Windows x64 锁定依赖编译通过；Rust 单元测试 26/26、EXE 离线输入检查 5/5 通过。
- 已发布 [预发行版 EXE、便携 ZIP 及 SHA-256](https://github.com/corey102/x-media-downloader-rust/releases/tag/v0.6.0-review)；[构建记录](https://github.com/corey102/x-media-downloader-rust/actions/runs/53269307712)。
- 实网验收及第三方许可仍待验证；既有依赖安全问题尚未修复。

## [0.5.0] - 2026-12-30

Status: Private Review Candidate

状态：私有审查候选版，非正式公开发行版。

### Added / 新增

- 支持单条 Post 链接输入。
- 支持多个 Post 链接批量输入。
- 支持账号与 Post 链接混合输入。
- 支持指定 Post 自身媒体的范围控制。
- 支持重复 Post ID 的输入去重。
- 支持统一的 --targets 命令行参数。
- 增加相关输入解析及媒体解析测试。

### Documentation / 文档

- 完善中文项目说明及零基础部署指南。
- 增加配置参数说明。
- 增加离线检查操作示例。
- 增加版本历史及 Roadmap。
- 增加隐私保护、安全风险及授权说明。
- 提供脱敏后的示例配置文件。

### Build / 构建

- 完成 Windows 64 位本地构建。
- 使用 Rust 1.101.0 工具链。
- 添加 Cargo.lock，记录已验证的依赖版本。
- 保留 build.bat、check.bat 和 run.bat。

### Verified / 已验证

- Cargo check：通过。
- 自动化单元测试：19/19 通过。
- Release EXE 构建：通过。
- EXE 离线输入测试：8/8 通过。
- 合计 27 项测试通过。
- 配置文件隐私初步检查：通过。
- Cargo.lock 敏感关键词检查：无匹配。

### Security / 安全

依赖安全扫描发现尚未解决的问题：

- SQLite 相关安全公告：RUSTSEC-2026-0459。
- chrono 维护状态公告：RUSTSEC-2026-0543。

计划在 V0.5.1 中进行修复或替代方案评估。

当前版本不应视为已经通过完整安全审查。

### Known Issues / 已知问题

- 实际联网下载功能尚未完成验证。
- V0.4 历史数据兼容性尚未完成验证。
- 第三方代码来源及许可证尚未完成审查。
- 平台接口访问授权尚未确认。
- 本地配置仍包含明文凭据字段。
- 存在未使用方法的 dead_code 编译警告。
- 项目开源许可证尚未确定。

## [0.4]

Status: Historical Baseline

状态：历史运行基线。

- 作者此前实际运行过的版本。
- 作为 V0.5.0 开发及后续兼容性验证的参考。
- 保留原始版本，不覆盖历史基线。

具体发布日期及完整历史变更记录暂未补录。

---

Built with Rust and AI-assisted development.
