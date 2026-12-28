import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("SFTP 文件右键菜单（C20）", () => {
  const sftp = read("src/pages/sftp/sftpPage.ts");
  const menu = read("src/components/menu.ts");

  it("文件行绑定 contextmenu：选中文件并在光标处打开菜单", () => {
    expect(sftp).toContain('addEventListener("contextmenu"');
    expect(sftp).toContain("openFileContextMenu(event.clientX, event.clientY, name, kind)");
    expect(sftp).toContain("if (!fileRow) return;");
    expect(sftp).toContain("event.preventDefault();");
    expect(sftp).toContain("state.selectedName = name;");
  });

  it("菜单包含下载/上传/重命名/删除/刷新，下载复用 downloadEntry 且文件夹禁用", () => {
    expect(sftp).toContain('label: isDir ? "下载（文件夹暂不支持）" : "下载文件"');
    expect(sftp).toContain("disabled: isDir");
    expect(sftp).toContain("onSelect: () => void this.downloadEntry(name)");
    expect(sftp).toContain('label: "上传文件到此目录"');
    expect(sftp).toContain('label: "重命名"');
    expect(sftp).toContain('label: "删除"');
    expect(sftp).toContain('label: "刷新目录"');
    expect(sftp).toContain("void this.handleAction(\"delete\")");
  });

  it("openMenu 支持视口坐标点定位（贴边自动收敛）", () => {
    expect(menu).toContain("point?: { x: number; y: number }");
    expect(menu).toContain("options.point");
    expect(menu).toContain("window.innerWidth - menuRect.width - 8");
    expect(menu).toContain("window.innerHeight - menuRect.height - 8");
  });
});
