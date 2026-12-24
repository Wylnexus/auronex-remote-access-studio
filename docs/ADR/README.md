# 架构决策记录（ADR）索引

## ADR 流程（依据 ARCHITECTURE §19、PROJECT_STRUCTURE §9）

影响安全边界、数据库格式、会话生命周期、包体、协议库或发布流程的变更，必须新增 ADR，记录：

1. 背景（Context）
2. 备选方案（Options）
3. 决定（Decision）
4. 影响（Consequences）
5. 迁移办法（Migration，如适用）
6. 状态：候选 / 已批准 / 已废止（含批准人与日期）

ARCHITECTURE §19 列出的 19 项编码前应形成的 ADR：

| 编号 | 主题 | 状态 |
| --- | --- | --- |
| ADR-001 | SSH/SFTP 库及许可证、算法、平台支持评估 | 已批准（2026-12-22，russh 0.66.2 / russh-sftp 4.0.0；见 DEPENDENCY_REVIEW §3.1/3.2） |
| ADR-002 | 终端模拟器组件及与 Rust PTY/SSH 数据通路的接口 | 候选（证据见 §3.4/3.5） |
| ADR-003 | Tauri 主版本、前端 UI 技术与依赖体积预算 | 部分确定（Tauri 2.13.1；TypeScript + Vite 已实现；体积预算待实测） |
| ADR-004 | 三平台安全凭据存储具体实现 | 已批准（2026-12-22，keyring 4.2.0；真实 Keychain 交互测试仍为 ignored） |
| ADR-005 | SQLite schema、迁移工具与数据库版本策略 | 已批准（2026-12-22，rusqlite 0.44.0；候选 schema 已实现，具体字段仍待确认） |
| ADR-006 | 三平台最低支持 OS 与系统 WebView 版本 | 候选（阶段 9 落候选预检值：macOS 12 / Win10 1809 / Debian 11+·Ubuntu 22.04+·RHEL 9+·Fedora 38+；待 Q-01 确认，见 [ADR-006](ADR-006-platform-preflight.md)） |
| ADR-007 | 终端缓冲区、行长、查找工作预算、缓存与内存上限具体数值 | 待定（默认 scrollback 10,000 行已确认；其余待定） |
| ADR-008 | 官方更新源域名、响应 schema 与发布元数据格式 | 候选（阶段 9 暂以项目 GitHub Releases API/发布页为官方源，WebView 系统 TLS + CSP 单源放行；待 Q-06 确认，见 [ADR-008](ADR-008-update-source.md)） |
| ADR-009 | SBOM 格式、依赖许可证政策与归档位置 | 候选（阶段 10：CycloneDX 1.5 JSON + 候选许可证政策 + `release/0.1.0/` 归档；待 Q-05/Q-15 确认，见 [ADR-009](ADR-009-sbom-license-policy.md)） |
| ADR-010 | 各平台签名、公证、证书保管与 CI 权限管理 | 候选（阶段 10：当前未配置证书，候选包 `unsigned-candidate`、严格校验阻断；目标方案见 [ADR-010](ADR-010-signing-custody.md)，待 Q-16 确认） |
| ADR-011 | 50 MB 单位口径（MB=10^6 还是 MiB=2^20） | 待定（CI 暂用十进制 MB 作为候选，脚本参数化；须经确认后固定） |
| ADR-012 | 需求追溯粒度（PRD 章节 + 已知阶段号） | 已批准（用户 2026-12-17 确认） |
| ADR-013 | 文档位置（统一到 docs/，AGENTS.md 保留根目录） | 已批准（用户 2026-12-17 确认） |

> 未标记"已批准"的 ADR 均为候选/待定，不得在代码中当作已确认选型使用。
