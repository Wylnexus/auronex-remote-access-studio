import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  baseNameOfPath,
  looksLikeDirectoryPath,
  planDroppedUploads,
  pointInRect,
  toCssPoint,
} from "../stores/sftpDrop";
import { HELP_TOPICS } from "../pages/help/helpContent";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("SFTP 拖拽上传计划（纯逻辑）", () => {
  it("baseNameOfPath 兼容 / 与 \\ 并忽略尾部分隔符", () => {
    expect(baseNameOfPath("/Users/me/report.pdf")).toBe("report.pdf");
    expect(baseNameOfPath("C:\\Users\\me\\数据.csv")).toBe("数据.csv");
    expect(baseNameOfPath("/tmp/dir/")).toBe("dir");
    expect(baseNameOfPath("file.txt")).toBe("file.txt");
    expect(baseNameOfPath("   ")).toBe("");
    expect(baseNameOfPath("/")).toBe("");
    expect(baseNameOfPath("C:\\")).toBe("");
  });

  it("looksLikeDirectoryPath：尾随分隔符/空路径视为目录或不可上传", () => {
    expect(looksLikeDirectoryPath("/tmp/folder/")).toBe(true);
    expect(looksLikeDirectoryPath("C:\\folder\\")).toBe(true);
    expect(looksLikeDirectoryPath("")).toBe(true);
    expect(looksLikeDirectoryPath("/tmp/file.txt")).toBe(false);
    expect(looksLikeDirectoryPath("C:\\file.txt")).toBe(false);
  });

  it("正常文件进入 accepted，保留原始路径与文件名", () => {
    const plan = planDroppedUploads(
      ["/Users/me/a.txt", "/Users/me/中文 文件名.pdf", "/tmp/b.bin"],
      ["existing.txt"],
    );
    expect(plan.accepted).toEqual([
      { path: "/Users/me/a.txt", name: "a.txt" },
      { path: "/Users/me/中文 文件名.pdf", name: "中文 文件名.pdf" },
      { path: "/tmp/b.bin", name: "b.bin" },
    ]);
    expect(plan.skipped).toEqual([]);
  });

  it("已存在同名项跳过且不覆盖；同批同名仅上传第一个", () => {
    const plan = planDroppedUploads(
      ["/a/report.pdf", "/b/report.pdf", "/c/new.txt", "/d/new.txt", "/e/existing.txt"],
      ["existing.txt", "report.pdf"],
    );
    expect(plan.accepted).toEqual([{ path: "/c/new.txt", name: "new.txt" }]);
    expect(plan.skipped.map((item) => [item.name, item.reason])).toEqual([
      ["report.pdf", "当前目录已存在同名项（不覆盖已有文件）"],
      ["report.pdf", "当前目录已存在同名项（不覆盖已有文件）"],
      ["new.txt", "本次拖拽中有同名文件，仅上传第一个"],
      ["existing.txt", "当前目录已存在同名项（不覆盖已有文件）"],
    ]);
  });

  it("文件夹/空路径/无文件名被跳过并给出原因", () => {
    const plan = planDroppedUploads(["", "   ", "/tmp/folder/", "C:\\dir\\", "/tmp/.", "/tmp/.."], []);
    expect(plan.accepted).toEqual([]);
    expect(plan.skipped).toHaveLength(6);
    expect(plan.skipped[2]!.reason).toContain("文件夹拖拽上传暂不支持");
    expect(plan.skipped[3]!.reason).toContain("文件夹拖拽上传暂不支持");
    expect(plan.skipped[0]!.reason).toBe("路径为空");
    expect(plan.skipped[4]!.reason).toBe("无法识别文件名");
  });

  it("空拖拽列表返回空计划", () => {
    expect(planDroppedUploads([], ["a"])).toEqual({ accepted: [], skipped: [] });
  });

  it("坐标换算与面板命中判断", () => {
    expect(toCssPoint(200, 100, 2)).toEqual({ x: 100, y: 50 });
    expect(toCssPoint(200, 100, 0)).toEqual({ x: 200, y: 100 });
    expect(toCssPoint(200, 100, NaN)).toEqual({ x: 200, y: 100 });
    const rect = { left: 900, top: 40, right: 1180, bottom: 780 };
    expect(pointInRect(950, 100, rect)).toBe(true);
    expect(pointInRect(900, 40, rect)).toBe(true);
    expect(pointInRect(1180, 780, rect)).toBe(true);
    expect(pointInRect(899, 100, rect)).toBe(false);
    expect(pointInRect(950, 800, rect)).toBe(false);
  });
});

describe("SFTP 拖拽上传接线（静态契约）", () => {
  it("原生拖拽封装集中在 services/tauri_api/dnd.ts，使用 Tauri v2 onDragDropEvent", () => {
    const dnd = read("src/services/tauri_api/dnd.ts");
    expect(dnd).toContain('from "@tauri-apps/api/webview"');
    expect(dnd).toContain("getCurrentWebview().onDragDropEvent");
    expect(dnd).toContain("listenFileDrops");
    expect(dnd).toContain("paths");
    // 页面不得直接引用 @tauri-apps/api/webview（IPC 集中）。
    const page = read("src/pages/sftp/sftpPage.ts");
    expect(page).not.toContain("@tauri-apps/api/webview");
  });

  it("SFTP 面板订阅拖拽、显示放置提示并按计划入队 sftpUpload（不覆盖已有目标）", () => {
    const page = read("src/pages/sftp/sftpPage.ts");
    expect(page).toContain("listenFileDrops");
    expect(page).toContain("handleFileDropEvent");
    expect(page).toContain("planDroppedUploads");
    expect(page).toContain("sftp-drop-overlay");
    expect(page).toContain("释放以上传到");
    expect(page).toContain("handleNativeDroppedUploadsAutoConnect");
    expect(page).toContain("await this.requestConnectForHost(hostId)");
    expect(page).toContain("未检测到可上传的本地文件（若从浏览器拖入，请改用 Finder 文件）");
    expect(page).toContain("handleDroppedUploads");
    expect(page).toContain("await sftpUpload(");
    expect(page).toContain("joinRemote(targetDir, item.name)");
    expect(page).toContain("已上传 ${uploaded.length} 个文件到 ${dir}");
    // 折叠状态不接收拖拽（避免落在 46px 边缘条时误上传）。
    expect(page).toContain("rightCollapsed");
  });

  it("放置提示样式存在（虚线蓝框、浅蓝底、隐藏规则）", () => {
    const css = read("src/styles.css");
    expect(css).toContain(".sftp-drop-overlay");
    expect(css).toContain(".sftp-drop-title");
    expect(css).toContain(".sftp-drop-note");
    expect(css).toContain("border: 1.5px dashed var(--blue)");
    expect(css).toContain(".sftp-drop-overlay[hidden]");
  });

  it("帮助包含 SFTP 拖拽上传主题，说明文件/目录/同名/任务语义", () => {
    const topic = HELP_TOPICS.find((entry) => entry.id === "sftp-upload");
    expect(topic).toBeDefined();
    const text = [topic!.title, ...topic!.paragraphs].join("\n");
    expect(text).toContain("拖");
    expect(text).toContain("暂不支持文件夹");
    expect(text).toContain("跳过并提示");
    expect(text).toContain("不会自动重试");
    expect(text).toContain("交互式 shell 当前目录");
    expect(text).toContain("右上角通知显示结果");
    expect(text).toContain("标签/终端区域或右侧 SFTP 面板");
  });
});
