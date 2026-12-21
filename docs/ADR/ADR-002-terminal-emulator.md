# ADR-002：终端模拟器与 PTY 数据通路

- 状态：候选（需人工批准）
- 日期：2026-12-17
- 关联需求：RT-07-07~25、RT-08-01~26、RT-09-01~03、RT-HARD-01/03

## 背景

需要一个 PTY 后端与一个终端显示组件，支持 Unicode 宽度、ANSI 16/256/TrueColor、鼠标模式、Bracketed Paste、有界 scrollback（默认 10,000 行）、渲染批处理与查找隔离；远端输出按不可信输入处理，过滤危险控制序列、禁止 OSC 52 读剪贴板、超链接需确认。

## 备选方案

1. **portable-pty（Rust PTY）+ xterm.js（前端终端显示）**（候选）
   - 证据：portable-pty 0.9.0，MIT，29 KB，macOS/Linux/Windows ConPTY；xterm.js 5.x MIT（见 DEPENDENCY_REVIEW §3.4/3.5）。
   - 优点：职责清晰，Rust 管理连接/缓冲/查找，前端负责渲染；体积可控，不捆绑字体/浏览器。
2. 纯 Rust 终端模拟器（如 termwiz 系）：可作为后端渲染备选，但前端生态与无障碍集成成本更高，需另行评估（已知 termwiz MIT，来自搜索结果）。

## 决定（候选）

候选决定：PTY 用 portable-pty，前端显示用 @xterm/xterm（配合必需的 fit addon）。安全控制序列过滤、OSC 52 阻断、超链接确认、标题限长过滤在应用层实现，不依赖库默认行为。

## 影响

- 数据通路：SSH 字节流 → 有界接收队列 → 协议解析 → 有界 scrollback → 批量渲染 / 分批查找（ARCHITECTURE §9）。
- 查找引擎在 Rust 侧维护 generation/token，前端只呈现；终端输入/接收/渲染优先（RT-08-17~20）。
- 所有队列/缓存/渲染批次需有上限；具体数值见 ADR-007（待定）。
- 系统 WebView 的 Unicode/字体回退需三平台实测；不捆绑字体（RT-07-10/11）。

## 迁移办法

若 WebView 渲染能力不足，切换到其他终端显示组件需新增 ADR 修订本，并重跑全部查找单测与三平台核心回归（RT-08-24）。

## 待确认

- xterm.js 具体版本与 addon 集合；前端技术栈（ADR-003）。
- 缓冲区/行长/渲染批次/查找预算的具体数值（ADR-007）。
- Windows ConPTY 与 macOS/Linux PTY 的三平台行为差异测试。
