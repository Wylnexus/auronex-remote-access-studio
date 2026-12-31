import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("C34：折叠态必须同步 collapsed class，否则留下空白侧栏", () => {
  const sidebar = read("src/pages/hosts/hostSidebar.ts");
  const main = read("src/main.ts");
  const css = read("src/styles.css");

  it("左栏构造/setData/setLiveStatuses/启动均同步 collapsed class", () => {
    expect(sidebar).toContain('this.root.classList.toggle("collapsed", this.lastCollapsed)');
    expect(sidebar).toContain('this.root.classList.toggle("collapsed", collapsed)');
    expect(sidebar).toContain('this.root.classList.toggle("collapsed", this.store.get().leftCollapsed)');
    expect(main).toContain('leftRoot.classList.add("collapsed")');
    expect(main).toContain('rightRoot.classList.add("collapsed")');
    expect(css).toContain(".sidebar-left.collapsed,\n.sidebar-right.collapsed {\n  display: none;");
  });
});
