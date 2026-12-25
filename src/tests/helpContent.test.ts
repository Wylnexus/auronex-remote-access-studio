import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  HELP_OFFLINE_NOTE,
  HELP_TOPICS,
  LICENSE_NOTE,
  SHORTCUTS,
  UNINSTALL_GUIDE,
  type HelpTopic,
} from "../pages/help/helpContent";
import {
  OFFICIAL_RELEASE_API_URL,
  OFFICIAL_RELEASE_PAGE,
} from "../services/updateCheck";

// RT-12-10 / RT-12-12 / RT-09-05 / RT-09-06 / RT-11-23：
// 帮助内容为离线纯数据；测试断言关键主题、关键安全语义与快捷键和实际实现一致。

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");

const REQUIRED_TOPIC_IDS = [
  "fingerprint",
  "sftp-conflict",
  "terminal-copy-paste",
  "find",
  "recovery",
  "update",
  "uninstall",
] as const;

function topic(id: string): HelpTopic {
  const found = HELP_TOPICS.find((entry) => entry.id === id);
  if (!found) throw new Error(`missing help topic: ${id}`);
  return found;
}

function topicText(id: string): string {
  const entry = topic(id);
  return [entry.title, ...entry.paragraphs].join("\n");
}

function shortcutText(): string {
  return SHORTCUTS.map((entry) => `${entry.keys} ${entry.action} ${entry.scope}`).join("\n");
}

describe("HELP_TOPICS 结构与离线纯文本约束", () => {
  it("包含全部契约要求的主题 id，且 id 唯一、字段完整", () => {
    for (const id of REQUIRED_TOPIC_IDS) {
      expect(HELP_TOPICS.some((entry) => entry.id === id)).toBe(true);
    }
    const ids = HELP_TOPICS.map((entry) => entry.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const entry of HELP_TOPICS) {
      expect(typeof entry.id).toBe("string");
      expect(entry.id.length).toBeGreaterThan(0);
      expect(typeof entry.title).toBe("string");
      expect(entry.title.length).toBeGreaterThan(0);
      expect(Array.isArray(entry.paragraphs)).toBe(true);
      expect(entry.paragraphs.length).toBeGreaterThan(0);
      for (const paragraph of entry.paragraphs) {
        expect(typeof paragraph).toBe("string");
        expect(paragraph.trim().length).toBeGreaterThan(0);
      }
    }
  });

  it("所有文案均为不含 HTML 标签的纯文本（供 textContent 安全插入，防 XSS）", () => {
    const allText = [
      ...HELP_TOPICS.flatMap((entry) => [entry.title, ...entry.paragraphs]),
      ...SHORTCUTS.flatMap((entry) => [entry.keys, entry.action, entry.scope]),
      ...UNINSTALL_GUIDE,
      LICENSE_NOTE,
      HELP_OFFLINE_NOTE,
    ].join("\n");
    expect(allText).not.toContain("<");
    expect(allText).not.toContain(">");
  });

  it("出现的所有链接都是官方 HTTPS 地址（无 http、无第三方域）", () => {
    const allText = [
      ...HELP_TOPICS.flatMap((entry) => [entry.title, ...entry.paragraphs]),
      ...SHORTCUTS.flatMap((entry) => [entry.keys, entry.action, entry.scope]),
      ...UNINSTALL_GUIDE,
      LICENSE_NOTE,
      HELP_OFFLINE_NOTE,
    ].join("\n");
    expect(allText).not.toMatch(/http:\/\//i);
    const urls = allText.match(/https?:\/\/[^\s）)，。；、"]+/g) ?? [];
    // 内容至少引用官方 API 与官方发布页，便于用户核对目标。
    expect(urls).toContain(OFFICIAL_RELEASE_API_URL);
    expect(urls).toContain(OFFICIAL_RELEASE_PAGE);
    const officialPrefixes = [
      OFFICIAL_RELEASE_PAGE,
      "https://api.github.com/repos/Wylnexus/auronex-remote-access-studio",
    ];
    for (const url of urls) {
      expect(
        officialPrefixes.some((prefix) => url === prefix || url.startsWith(`${prefix}/`)),
        `unexpected URL in help content: ${url}`,
      ).toBe(true);
    }
  });
});

describe("指纹主题（RT-12-10：指纹上下文提示；RT-06-05）", () => {
  const text = topicText("fingerprint");

  it("说明首次连接需确认指纹并展示 SHA-256", () => {
    expect(text).toContain("首次连接");
    expect(text).toContain("SHA-256");
    expect(text).toContain("确认");
    expect(text).toContain("不会自动信任");
  });

  it("说明指纹变更阻断且绝不静默替换/绕过", () => {
    expect(text).toContain("不一致");
    expect(text).toContain("阻断");
    expect(text).toContain("已保存");
    expect(text).toContain("本次呈现");
    expect(text).toContain("静默");
    expect(text).toContain("绕过");
  });
});

describe("SFTP 冲突主题（RT-12-10；RT-10 冲突/中断/不自动重试）", () => {
  const text = topicText("sftp-conflict");

  it("说明上传拒绝覆盖、下载不弹覆盖确认与目标变化（stale）禁写", () => {
    expect(text).toContain("拒绝覆盖");
    expect(text).toContain("不会覆盖已有远端文件");
    expect(text).toContain("下载前不会弹出覆盖确认");
    expect(text).toContain("目标文件");
    expect(text).toContain("变化");
    expect(text).toContain("stale");
    expect(text).toContain("禁止继续写入");
  });

  it("说明 unknown 不当作成功、不自动重试、.auronex-part 保留且不自动清理/续传", () => {
    expect(text).toContain("unknown");
    expect(text).toContain("结果未知");
    expect(text).toContain("不会被显示为成功");
    expect(text).toContain("不自动重试");
    expect(text).toContain("不自动续传");
    expect(text).toContain(".auronex-part");
    expect(text).toContain("保留");
    expect(text).toContain("不会自动清理");
  });
});

describe("主机管理主题（新建/编辑/复制/删除）", () => {
  const text = topicText("hosts");

  it("说明新建/编辑/并发冲突/复制不带凭据/删除范围与依赖", () => {
    expect(text).toContain("新建 SSH 主机");
    expect(text).toContain("独立");
    expect(text).toContain("并发冲突");
    expect(text).toContain("不继承已保存的密码/凭据引用与连接历史");
    expect(text).toContain("只移除本地配置");
    expect(text).toContain("已打开的会话将断开");
    expect(text).toContain("显式勾选");
    expect(text).toContain("测试连接");
    expect(text).toContain("分组");
  });
});

describe("终端复制粘贴主题（RT-09-01/02/03；RT-12-10）", () => {
  const text = topicText("terminal-copy-paste");

  it("说明仅选中复制、无选择不复制全屏", () => {
    expect(text).toContain("仅选中复制");
    expect(text).toContain("明确选中的文本");
    expect(text).toContain("没有选择");
    expect(text).toContain("不会复制全屏");
    expect(text).toContain("^C");
  });

  it("说明原样保留空白/换行/制表符与不 trim", () => {
    expect(text).toContain("原样");
    expect(text).toContain("不 trim");
    expect(text).toContain("不合并空行");
    expect(text).toContain("制表符");
    expect(text).toContain("换行");
  });

  it("说明大选择确认阈值与粘贴确认、不自动清空/覆盖剪贴板", () => {
    expect(text).toContain("大选择确认");
    expect(text).toContain("10,000 字符");
    expect(text).toContain("200 行");
    expect(text).toContain("确认");
    expect(text).toContain("粘贴");
    expect(text).toContain("粘贴确认");
    expect(text).toContain("不会自动清空或覆盖系统剪贴板");
    expect(text).toContain("不会在后台读取剪贴板");
  });

  it("说明 OSC 52 默认阻断", () => {
    expect(text).toContain("OSC 52");
    expect(text).toContain("阻断");
  });
});

describe("查找主题（RT-12-10；RT-08）", () => {
  const text = topicText("find");

  it("说明快捷键、高亮、导航与不阻塞终端", () => {
    expect(text).toContain("⌘F");
    expect(text).toContain("Ctrl+F");
    expect(text).toContain("高亮");
    expect(text).toContain("当前匹配与其他匹配样式不同");
    expect(text).toContain("Enter");
    expect(text).toContain("Shift+Enter");
    expect(text).toContain("Escape");
    expect(text).toContain("不阻塞终端输入、输出与界面渲染");
    expect(text).toContain("过期结果不会覆盖最新结果");
    expect(text).toContain("每个终端标签拥有独立的查找状态");
  });
});

describe("恢复主题（RT-12-10；RT-11 异常退出/日志/SFTP 中断）", () => {
  const text = topicText("recovery");

  it("说明异常退出提示、SSH 不恢复、SFTP 中断保留 .auronex-part", () => {
    expect(text).toContain("异常退出");
    expect(text).toContain("SSH 会话不恢复");
    expect(text).toContain("不自动重连");
    expect(text).toContain("SFTP");
    expect(text).toContain("已中断");
    expect(text).toContain("unknown");
    expect(text).toContain(".auronex-part");
    expect(text).toContain("不会自动续传");
  });

  it("说明数据库不可用保留原文件、不自动重建/覆盖，可检查/恢复/重试", () => {
    expect(text).toContain("保留原数据库文件");
    expect(text).toContain("不会自动重建或覆盖");
    expect(text).toContain("检查数据库状态");
    expect(text).toContain("从本地备份恢复");
    expect(text).toContain("重试打开");
    expect(text).toContain("pre-restore");
  });

  it("说明日志仅本地、默认 7 天、查看入口仅在错误/异常提示、清除需确认", () => {
    expect(text).toContain("日志仅保存在本机");
    expect(text).toContain("7 天");
    expect(text).toContain("不记录终端输出");
    expect(text).toContain("日志查看入口只在连接/传输错误提示与异常退出/恢复提示中出现");
    expect(text).toContain("不提供独立的通用日志面板");
    expect(text).toContain("清除日志前会二次确认");
    expect(text).toContain("不会删除主机配置、数据库或备份");
  });
});

describe("更新主题（RT-12-01/06/07/08/09）", () => {
  const text = topicText("update");

  it("说明仅手动检查、只查官方稳定版来源、不跟随重定向与大小/超时限制", () => {
    expect(text).toContain("仅手动");
    expect(text).toContain("不会在启动、后台或定时任务中自动检查更新");
    expect(text).toContain("官方源");
    expect(text).toContain("官方稳定版发布");
    expect(text).toContain(OFFICIAL_RELEASE_API_URL);
    expect(text).toContain("不跟随重定向");
    expect(text).toContain("8 秒");
    expect(text).toContain("256 KiB");
    expect(text).toContain("SemVer");
  });

  it("说明不自动下载/安装/回滚、失败简短原因且不自动重试", () => {
    expect(text).toContain("不自动下载");
    expect(text).toContain("不自动安装");
    expect(text).toContain("不自动回滚");
    expect(text).toContain("简短原因");
    expect(text).toContain("不自动重试");
    expect(text).toContain("不影响其它功能");
  });

  it("说明展示版本/平台兼容性/发布说明，确认后系统浏览器打开官方发布页", () => {
    expect(text).toContain("当前版本");
    expect(text).toContain("平台兼容性");
    expect(text).toContain("发布说明");
    expect(text).toContain("确认目标地址");
    expect(text).toContain("系统浏览器");
    expect(text).toContain("不使用内嵌浏览器");
    expect(text).toContain("不提供自动下载或安装按钮");
    expect(text).toContain(OFFICIAL_RELEASE_PAGE);
  });
});

describe("卸载主题与 UNINSTALL_GUIDE（RT-11-23、RT-12-10）", () => {
  const text = topicText("uninstall");
  const guide = UNINSTALL_GUIDE.join("\n");

  it("说明默认保留数据、删数据需明确选择与二次确认", () => {
    for (const source of [text, guide]) {
      expect(source).toContain("默认保留");
      expect(source).toContain("二次确认");
      expect(source).toContain("删除本地数据");
      expect(source).toContain("主机、分组、设置与备份");
    }
  });

  it("说明不触碰私钥、SSH config、远端，OS 凭据默认保留并单独删除", () => {
    for (const source of [text, guide]) {
      expect(source).toContain("私钥");
      expect(source).toContain("SSH config");
      expect(source).toContain("远端");
      expect(source).toContain("OS 凭据");
      expect(source).toContain("默认保留");
      expect(source).toContain("系统凭据管理器");
      expect(source).toContain("单独删除");
    }
  });

  it("UNINSTALL_GUIDE 为逐条步骤（数组、非空、覆盖卸载流程）", () => {
    expect(Array.isArray(UNINSTALL_GUIDE)).toBe(true);
    expect(UNINSTALL_GUIDE.length).toBeGreaterThanOrEqual(4);
    for (const step of UNINSTALL_GUIDE) {
      expect(typeof step).toBe("string");
      expect(step.trim().length).toBeGreaterThan(0);
    }
    expect(guide).toContain("系统标准流程");
    expect(guide).toContain("DEB/RPM");
  });
});

describe("主题与外部链接补充主题（RT-09-05/06、RT-12-11）", () => {
  it("theme 主题说明默认浅色外壳/可切换跟随系统或深色、内置主题、颜色非唯一状态表达", () => {
    const text = topicText("theme");
    expect(text).toContain("默认使用浅色外壳");
    expect(text).toContain("浅色 / 跟随系统 / 深色");
    expect(text).toContain("内置主题");
    expect(text).toContain("不提供自定义颜色编辑器");
    expect(text).toContain("颜色不是唯一的状态表达");
    expect(text).toContain("焦点");
    expect(text).toContain("高对比度");
  });

  it("external-links 主题说明先展示完整目标并确认，再系统浏览器打开，不用内嵌浏览器", () => {
    const text = topicText("external-links");
    expect(text).toContain("完整目标地址");
    expect(text).toContain("确认");
    expect(text).toContain("系统默认浏览器");
    expect(text).toContain("不使用内嵌浏览器");
    expect(text).toContain("不会自动打开链接");
    expect(text).toContain("官方 GitHub 仓库与发布页");
    expect(text).toContain("HTTPS");
  });
});

describe("SHORTCUTS 与 terminalPage / findBar 实际实现一致（RT-12-10）", () => {
  it("覆盖查找、下一项/上一项、关闭查找、复制、粘贴与关闭标签", () => {
    const keys = SHORTCUTS.map((entry) => entry.keys);
    expect(keys.some((k) => k.includes("⌘F") && k.includes("Ctrl+F"))).toBe(true);
    expect(keys).toContain("Enter");
    expect(keys).toContain("Shift+Enter");
    expect(keys).toContain("Escape");
    expect(keys.some((k) => k.includes("⌘C") && k.includes("Ctrl+C"))).toBe(true);
    expect(keys.some((k) => k.includes("⌘V") && k.includes("Ctrl+V"))).toBe(true);
    expect(keys.some((k) => k.includes("×"))).toBe(true);
    for (const entry of SHORTCUTS) {
      expect(entry.action.length).toBeGreaterThan(0);
      expect(entry.scope.length).toBeGreaterThan(0);
    }
  });

  it("复制条目如实说明：仅选中复制、无选择发 ^C、不复制全屏、大选择确认", () => {
    const copy = SHORTCUTS.find((entry) => entry.keys.includes("⌘C"));
    expect(copy).toBeDefined();
    expect(copy!.action).toContain("有选中文本时复制");
    expect(copy!.action).toContain("不做额外 trim/合并");
    expect(copy!.action).toContain("无选择时不复制全屏");
    expect(copy!.action).toContain("^C");
    expect(copy!.action).toContain("大选择先确认");
  });

  it("粘贴条目如实说明多行/超长确认，不自动清空或覆盖剪贴板", () => {
    const paste = SHORTCUTS.find((entry) => entry.keys.includes("⌘V"));
    expect(paste).toBeDefined();
    expect(paste!.action).toContain("粘贴剪贴板文本");
    expect(paste!.action).toContain("多行或超长文本");
    expect(paste!.action).toContain("确认");
    expect(paste!.action).toContain("不自动清空或覆盖剪贴板");
  });

  it("关闭标签当前没有键盘快捷键：如实标注 × 按钮，不虚构 ⌘W/Ctrl+W", () => {
    const all = shortcutText();
    expect(all).not.toMatch(/⌘W|Ctrl\+W|Cmd\+W/i);
    const close = SHORTCUTS.find((entry) => entry.action.includes("关闭终端标签"));
    expect(close).toBeDefined();
    expect(close!.keys).toContain("×");
    expect(close!.keys).toContain("无键盘快捷键");
    expect(close!.action).toContain("连接中的标签会先确认");
    expect(close!.action).toContain("回到主机列表");
    expect(close!.action).toContain("应用不退出");
  });

  it("快捷键声明与 terminalPage.ts / findBar.ts 当前实现核对一致", () => {
    // 关闭标签以 × 按钮为准（terminalPage.ts requestCloseTerminal），无键盘快捷键；
    // 复制/粘贴由 terminalPage.ts 的 attachCustomKeyEventHandler 处理 c/v；
    // 查找快捷键由 findBar.handleTerminalKey + findBar.ts Enter/Shift+Enter/Escape 处理。
    const terminalSource = readFileSync(
      resolve(root, "src/pages/terminal/terminalPage.ts"),
      "utf8",
    );
    const findBarSource = readFileSync(resolve(root, "src/pages/terminal/findBar.ts"), "utf8");

    expect(terminalSource).toContain("attachCustomKeyEventHandler");
    expect(terminalSource).toMatch(/key\.toLowerCase\(\)\s*===\s*"c"/);
    expect(terminalSource).toMatch(/key\.toLowerCase\(\)\s*===\s*"v"/);
    expect(terminalSource).toContain("findBar?.handleTerminalKey");
    // 当前实现没有关闭标签的键盘快捷键；若未来新增，应同步更新 SHORTCUTS。
    expect(terminalSource).not.toMatch(/key\.toLowerCase\(\)\s*===\s*"w"/);

    expect(findBarSource).toContain('event.key === "Enter"');
    expect(findBarSource).toContain("event.shiftKey");
    expect(findBarSource).toContain('event.key === "Escape"');
    // Shift+Enter 映射到“上一项”，Enter 映射到“下一项”。
    expect(findBarSource).toContain("if (event.shiftKey) this.previous();");
    expect(findBarSource).toContain("else this.next();");
  });
});

describe("LICENSE_NOTE 与 HELP_OFFLINE_NOTE（RT-12-12、RT-12-10、Q-18）", () => {
  it("LICENSE_NOTE 标注应用自身免费专有授权（Auronex Proprietary License）、第三方审计与发布通知", () => {
    expect(LICENSE_NOTE).toContain("Auronex Proprietary License");
    expect(LICENSE_NOTE).toContain("免费专有授权");
    expect(LICENSE_NOTE).toContain("Copyright (c) 2026 Wylnexus");
    expect(LICENSE_NOTE).toContain("禁止转售");
    expect(LICENSE_NOTE).toContain("LICENSE");
    expect(LICENSE_NOTE).toContain("docs/LICENSE_AUDIT.md");
    expect(LICENSE_NOTE).toContain("第三方");
    expect(LICENSE_NOTE).toContain("版权通知");
    expect(LICENSE_NOTE).toContain("发布");
    expect(LICENSE_NOTE).toContain("THIRD-PARTY-NOTICES.md");
    expect(LICENSE_NOTE).toContain("查看第三方通知");
  });

  it("HELP_OFFLINE_NOTE 说明离线可用，且仅手动检查更新/确认外部链接才联网", () => {
    expect(HELP_OFFLINE_NOTE).toContain("离线");
    expect(HELP_OFFLINE_NOTE).toContain("内置");
    expect(HELP_OFFLINE_NOTE).toContain("无需联网");
    expect(HELP_OFFLINE_NOTE).toContain("检查更新");
    expect(HELP_OFFLINE_NOTE).toContain("官方 GitHub Releases API");
    expect(HELP_OFFLINE_NOTE).toContain("系统浏览器");
    expect(HELP_OFFLINE_NOTE).toContain("确认");
  });
});
