import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("三栏布局与视觉规范（静态契约）", () => {
  const css = read("src/styles.css");

  it("左 232px / 右 268px 弹出浮层；折叠完全隐藏无残留窄栏；中间自适应全宽", () => {
    expect(css).toMatch(/\.sidebar-left\s*\{[^}]*width:\s*232px/s);
    expect(css).toMatch(/\.sidebar-right\s*\{[^}]*width:\s*268px/s);
    expect(css).toMatch(/\.sidebar-left\.collapsed,\s*\.sidebar-right\.collapsed\s*\{[^}]*display:\s*none/s);
    expect(css).toMatch(/\.sidebar-left\.collapsed,\s*\.sidebar-right\.collapsed\s*\{[^}]*width:\s*0/s);
    expect(css).toMatch(/\.workspace-main\s*\{[^}]*flex:\s*1 1 auto/s);
    expect(css).toContain(".metrics-bar-toggles {");
  });

  it("浅色外壳 + 深色终端 #111318；蓝色强调；清晰边界；细滚动条；无巨型渐变", () => {
    expect(css).toContain("--shell-bg: #edf0f4");
    expect(css).toContain("--panel-bg: #f7f8fa");
    expect(css).toContain("--term-bg: #111318");
    expect(css).toContain("--blue: #2f6feb");
    expect(css).toContain(".terminal-viewport");
    expect(css).toContain(".session-row.active");
    expect(css).toContain("background: var(--blue-soft)");
    expect(css).not.toContain("linear-gradient(");
    expect(css).not.toMatch(/#app\s*\{[^}]*background:\s*linear-gradient/s);
  });

  it("保留无障碍：焦点可见、减少动效、深色主题变量", () => {
    expect(css).toContain(":focus-visible");
    expect(css).toContain("prefers-reduced-motion: reduce");
    expect(css).toContain('html[data-theme="dark"]');
    expect(css).toContain(".ui-menu");
    expect(css).toContain(".overlay-panel");
  });
});

describe("左侧主机导航：分组/IP/子会话树与折叠（静态契约）", () => {
  const source = read("src/pages/hosts/hostSidebar.ts");

  it("顶部应用标识/搜索/新建主机/折叠按钮；底部设置与帮助", () => {
    expect(source).toContain("Auronex SSH");
    expect(source).toContain('id="left-collapse"');
    expect(source).not.toContain('id="left-expand"');
    expect(source).toContain('id="host-search"');
    expect(source).toContain('id="new-host"');
    expect(source).toContain("新建 SSH 主机");
    expect(source).toContain('id="open-settings"');
    expect(source).toContain('id="fav-filter"');
    expect(source).toContain('id="sort-toggle"');
    expect(source).toContain('id="batch-toggle"');
  });

  it("导航栏只列 IP 主机节点：打开/编辑/更多，不含子标签/展开/新建会话信息", () => {
    expect(source).toContain('data-action="host-open"');
    expect(source).toContain('data-action="host-edit"');
    expect(source).toContain('data-action="host-more"');
    expect(source).not.toContain('data-action="host-toggle"');
    expect(source).not.toContain('data-action="host-new-session"');
    expect(source).not.toContain('data-action="session-open"');
    expect(source).not.toContain('data-action="session-rename"');
    expect(source).not.toContain('data-action="session-delete"');
    expect(source).not.toContain('class="session-row');
    expect(source).not.toContain('class="session-list"');
    expect(source).toContain('data-action="section-toggle"');
    expect(source).toContain('data-action="section-new-host"');
    expect(source).toContain('data-action="section-more"');
  });

  it("收藏/分组/批量操作与确认：删除先确认、批量只作用于显式勾选", () => {
    expect(source).toContain('label: host.favorite ? "取消收藏" : "收藏主机"');
    expect(source).toContain("删除主机");
    expect(source).toContain("批量删除主机");
    expect(source).toContain("selectionTargets(this.hosts, this.selected)");
    expect(source).toContain("confirmAction(");
    expect(source).toContain("reconcileSelection");
  });
});

describe("中间终端工作区：两层标签 + 工具栏 + 深色终端（静态契约）", () => {
  const source = read("src/pages/terminal/terminalPage.ts");

  it("主机标签栏、会话子标签栏与独立终端实例", () => {
    expect(source).toContain('id="host-tabs"');
    expect(source).toContain('id="session-tabs"');
    expect(source).toContain('id="host-tab-add"');
    expect(source).toContain('id="session-tab-add"');
    expect(source).toContain('data-action="close-host"');
    expect(source).toContain('data-action="close-session"');
    expect(source).toContain("new Terminal({");
    expect(source).toContain('background: "#111318"');
  });

  it("工具栏包含连接状态/重新连接/新建会话/SFTP/广播输入/复制/粘贴/搜索/清屏/更多", () => {
    for (const tool of [
      "reconnect",
      "new-session",
      "sftp",
      "broadcast",
      "copy",
      "paste",
      "find",
      "clear",
      "more",
    ]) {
      expect(source).toContain(`tool: "${tool}"`);
    }
    expect(source).toContain('class="conn-pill');
    expect(source).toContain("广播已开启：按 IP");
    expect(source).toContain("handleBroadcastTool");
    expect(source).toContain("SFTP 文件传输");
    expect(source).toContain("终端搜索");
    expect(source).toContain("清空终端显示");
  });

  it("独立会话互不影响：按会话 key 管理连接/运行时/输出，广播按 IP 节点选择目标", () => {
    expect(source).toContain("sessionKey(hostId, session.id)");
    expect(source).toContain("sessionIdToKey = new Map<string, string>()");
    expect(source).toContain("broadcastTarget: { hostId: string } | null");
    expect(source).toContain("candidateHostId !== target");
    expect(source).toContain("live?.status === \"connected\" && live.sessionId");
    expect(source).toContain("当前 IP：");
    expect(source).toContain("全部 IP 节点");
    expect(source).toContain("sshDisconnect");
    expect(source).toContain("hostKeyTrust");
    expect(source).toContain("hostKeyForget");
  });

  it("终端示例含真实 Linux Shell 提示符与输出；findBar 每会话独立容器", () => {
    expect(source).toContain("[root@server ~]#");
    expect(source).toContain("hostname");
    expect(source).toContain("pwd");
    expect(source).toContain("findHost");
    expect(source).toContain("findBar?.handleTerminalKey");
    expect(source).toContain("resizeObserver = new ResizeObserver");
  });
});

describe("右侧 SFTP 文件导航：单文件列表/上传下载/重命名删除/折叠（静态契约）", () => {
  const source = read("src/pages/sftp/sftpPage.ts");

  it("顶部标题、当前主机、折叠、上传/下载/刷新、路径面包屑、任务与状态区", () => {
    expect(source).toContain("SFTP 文件");
    expect(source).toContain('data-sftp-action="collapse"');
    expect(source).toContain('data-sftp-action="metrics-window"');
    expect(source).toContain('data-sftp-action="upload"');
    expect(source).toContain('data-sftp-action="download"');
    expect(source).toContain('data-sftp-action="refresh"');
    expect(source).toContain('data-sftp-action="connect"');
    expect(source).toContain("sftp-breadcrumb");
    expect(source).toContain("sftp-tasks");
  });

  it("只显示当前路径文件列表（名称/类型/大小/时间）+ 上一级 + 新建文件夹/重命名/删除", () => {
    // C27：不再上下两块（目录树 + 文件列表），只保留当前路径文件列表。
    expect(source).not.toContain('id="sftp-tree"');
    expect(source).not.toContain("renderTree");
    expect(source).toContain("sftp-up");
    expect(source).toContain("上一级");
    expect(source).toContain("sftp-files-head");
    expect(source).toContain("<span>名称</span><span>类型</span><span>大小</span><span>时间</span>");
    expect(source).toContain('data-sftp-action="mkdir"');
    expect(source).toContain('data-sftp-action="rename"');
    expect(source).toContain('data-sftp-action="delete"');
    expect(source).toContain("sftpMkdir");
    expect(source).toContain("sftpRename");
    expect(source).toContain("sftpDelete");
  });

  it("上传/下载/取消/失败语义与密码不落盘说明；折叠不影响左栏", () => {
    expect(source).toContain("不覆盖已有文件");
    expect(source).toContain("传输结果未知");
    expect(source).toContain("密码仅用于本次连接、不写日志");
    expect(source).toContain("sftpCancelTask");
    expect(source).toContain("setRightCollapsed");
  });
});

describe("主控制器：三栏装配、设置浮层与特殊状态", () => {
  const main = read("src/main.ts");

  it("装配 HostSidebar/TerminalPage/SftpSidebar/WorkspaceStore 与设置浮层", () => {
    expect(main).toContain("new HostSidebar");
    expect(main).toContain("new TerminalPage");
    expect(main).toContain("new SftpSidebar");
    expect(main).toContain("new WorkspaceStore");
    expect(main).toContain("new HelpPage");
    expect(main).toContain("openSettings");
    expect(main).toContain('id="theme-select"');
    expect(main).toContain("当前环境不支持核心连接功能");
    expect(main).toContain("本地数据库暂不可用");
  });

  it("不直接 invoke/listen，IPC 仍集中在 services/tauri_api", () => {
    expect(main).not.toContain("invoke(");
    expect(main).not.toContain("listen(");
  });
});
