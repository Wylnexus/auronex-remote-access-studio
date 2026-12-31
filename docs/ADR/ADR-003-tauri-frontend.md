# ADR-003：Tauri 主版本、前端 UI 技术与依赖体积预算

- 状态：已定版（2026-12-25，Q-08：Tauri 2 + 原生 TypeScript + Vite；体积预算随发布门禁）
- 日期：2026-12-17
- 关联需求：RT-HARD-01/02/03/05~08、RT-06-11、RT-11-18、RT-HARD-12

## 背景

技术栈固定为 Rust + Tauri + 系统 WebView；需要控制前端依赖体积以满足四种安装包 ≤50 MB。生产构建必须关闭调试、设置严格 CSP、命令白名单与最小权限（SECURITY §4）。

## 候选方向

1. **Tauri 2 + TypeScript 前端**（方向候选）
   - 证据：Tauri 2.0 使用系统 WebView，MIT/MIT-Apache，供应商页面说明包体可低于 600 KB（见 DEPENDENCY_REVIEW §2）。
   - 优点：符合固定技术栈，体积优势明显，安全配置成熟。
2. 前端框架：React + TypeScript（生态成熟、体积较大）或原生 TypeScript（体积最小、开发成本高）。**未定**，需用户/项目负责人确认。

## 决定（候选）

候选决定：Tauri 2；前端采用 TypeScript。具体框架、锁文件与体积预算在阶段 1 生成前端工程后，以实际包体基线测量固定，不在阶段 0 臆造。

## 影响

- 生产构建关闭 devtools/调试功能；CSP 限制远程脚本与不必要的导航。
- 命令白名单：仅暴露明确允许的命令；无任意 shell/文件/URL 能力（RT-06-11）。
- 前端仅维护展示状态；连接/任务/持久化由 Rust 后端权威管理（PROJECT_STRUCTURE §4）。
- 体积预算数值待阶段 1 包体基线；超限禁止发布，不删减必需功能。

## 迁移办法

前端框架变更影响测试工具与无障碍测试，需同步更新 TEST_PLAN 与 UI 测试；新增 ADR 修订本。

## 待确认

- 前端框架（React vs 原生 TS）、构建工具（Vite 等）、包体预算数值。
- `tauri.conf.json` 的 CSP 具体策略与 capabilities/permissions 清单（阶段 1 定稿）。
- 最低 WebView 版本（ADR-006）。
