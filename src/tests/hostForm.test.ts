import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  buildHostInput,
  defaultDuplicateName,
  describeHostSaveError,
  formatTagsForInput,
  makeHostId,
  parseTagsInput,
  tagsFromJson,
  tagsToJson,
  validateDuplicateName,
  valuesFromHost,
  MAX_NAME_LEN,
  type HostFormValues,
} from "../stores/hostForm";
import type { HostView } from "../services/tauri_api/hosts";

function baseValues(overrides: Partial<HostFormValues> = {}): HostFormValues {
  return {
    name: "Prod Web",
    address: "10.0.0.10",
    port: "22",
    username: "deploy",
    groupId: null,
    tags: "prod, web",
    favorite: false,
    ...overrides,
  };
}

function existingHost(overrides: Partial<HostView> = {}): HostView {
  return {
    id: "h-existing",
    name: "Old",
    groupId: "g-1",
    address: "10.0.0.1",
    port: 2222,
    username: "ops",
    tagsJson: '["prod"]',
    hasSavedPassword: false,
    favorite: true,
    lastConnectedAt: 100,
    updatedAt: 500,
    ...overrides,
  };
}

describe("主机表单校验与 HostInput 构造（RT-05-10）", () => {
  it("新建主机生成新 id、groupId=null，并 trim 文本字段", () => {
    const result = buildHostInput(
      null,
      baseValues({ name: "  Prod Web  ", address: " 10.0.0.10 ", username: " deploy " }),
      () => "h-new",
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.input).toEqual({
      id: "h-new",
      name: "Prod Web",
      groupId: null,
      address: "10.0.0.10",
      port: 22,
      username: "deploy",
      tagsJson: '["prod","web"]',
      favorite: false,
    });
  });

  it("编辑保留原 id 与 groupId，并允许修改收藏", () => {
    const host = existingHost();
    const result = buildHostInput(
      host,
      baseValues({ name: "Renamed", favorite: false, groupId: "g-2" }),
      () => "must-not-be-used",
    );
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.input.id).toBe("h-existing");
    expect(result.input.groupId).toBe("g-2");
    expect(result.input.name).toBe("Renamed");
    expect(result.input.favorite).toBe(false);
    // 历史/凭据字段不属于 HostInput，不能由表单注入。
    expect(Object.keys(result.input).sort()).toEqual(
      ["address", "favorite", "groupId", "id", "name", "port", "tagsJson", "username"].sort(),
    );
  });

  it("空名称 / 空地址 / 空用户名分别报错并指向字段", () => {
    const cases: Array<[Partial<HostFormValues>, string]> = [
      [{ name: "   " }, "name"],
      [{ address: "  " }, "address"],
      [{ username: "" }, "username"],
    ];
    for (const [override, field] of cases) {
      const result = buildHostInput(null, baseValues(override), () => "h-x");
      expect(result.ok).toBe(false);
      if (result.ok) continue;
      expect(result.field).toBe(field);
      expect(result.message.length).toBeGreaterThan(0);
    }
  });

  it("端口必须是 1–65535 的整数（拒绝 0、65536、负数、小数、字母、空）", () => {
    for (const port of ["0", "65536", "-1", "22.5", "abc", "", " 22a "]) {
      const result = buildHostInput(null, baseValues({ port }), () => "h-x");
      expect(result.ok).toBe(false);
      if (!result.ok) expect(result.field).toBe("port");
    }
    for (const port of ["1", "22", "65535", " 2222 "]) {
      const result = buildHostInput(null, baseValues({ port }), () => "h-x");
      expect(result.ok).toBe(true);
      if (result.ok) expect(result.input.port).toBe(Number(port.trim()));
    }
  });

  it("字段超长被拒绝（与后端常量一致：255）", () => {
    const long = "x".repeat(MAX_NAME_LEN + 1);
    for (const override of [{ name: long }, { address: long }, { username: long }]) {
      const result = buildHostInput(null, baseValues(override), () => "h-x");
      expect(result.ok).toBe(false);
    }
    const max = "x".repeat(MAX_NAME_LEN);
    expect(buildHostInput(null, baseValues({ name: max }), () => "h-x").ok).toBe(true);
  });

  it("标签支持中英文逗号、去空白、去重并保持顺序；空串得到 []", () => {
    expect(parseTagsInput("prod, web, prod，ops , , web")).toEqual(["prod", "web", "ops"]);
    expect(parseTagsInput("   ")).toEqual([]);
    expect(tagsToJson([])).toBe("[]");
    const result = buildHostInput(null, baseValues({ tags: "a，b, a" }), () => "h-x");
    expect(result.ok).toBe(true);
    if (result.ok) expect(result.input.tagsJson).toBe('["a","b"]');
  });

  it("标签 JSON 超过 4096 字节被拒绝", () => {
    const huge = Array.from({ length: 300 }, (_, i) => `tag-${i}-${"x".repeat(20)}`).join(",");
    const result = buildHostInput(null, baseValues({ tags: huge }), () => "h-x");
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.field).toBe("tags");
  });
});

describe("标签回填与复制名称（RT-05-04/06）", () => {
  it("tagsFromJson 解析数组、忽略非字符串项；坏 JSON 按逗号兜底", () => {
    expect(tagsFromJson('["prod"," web ","",3,null]')).toEqual(["prod", "web"]);
    expect(tagsFromJson("legacy, tags")).toEqual(["legacy", "tags"]);
    expect(tagsFromJson("")).toEqual([]);
    expect(tagsFromJson("not-json")).toEqual(["not-json"]);
  });

  it("formatTagsForInput 与 valuesFromHost 往返一致", () => {
    const host = existingHost({ tagsJson: '["prod","web"]' });
    expect(formatTagsForInput(host.tagsJson)).toBe("prod, web");
    const values = valuesFromHost(host);
    expect(values).toEqual({
      name: "Old",
      address: "10.0.0.1",
      port: "2222",
      username: "ops",
      groupId: "g-1",
      tags: "prod, web",
      favorite: true,
    });
    expect(valuesFromHost(null)).toEqual({
      name: "",
      address: "",
      port: "22",
      username: "root",
      groupId: null,
      tags: "",
      favorite: false,
    });
    // 新建主机默认使用 root 用户。
    expect(valuesFromHost(null).username).toBe("root");
  });

  it("复制默认名称追加“副本”，超长时截断原名称部分", () => {
    expect(defaultDuplicateName("Prod Web")).toBe("Prod Web 副本");
    expect(defaultDuplicateName("  ")).toBe("主机 副本");
    const longName = "x".repeat(MAX_NAME_LEN);
    const copy = defaultDuplicateName(longName);
    expect(copy.length).toBe(MAX_NAME_LEN);
    expect(copy.endsWith(" 副本")).toBe(true);
  });

  it("复制新名称校验：空/纯空白拒绝，超长拒绝，正常值 trim", () => {
    expect(validateDuplicateName("  ").ok).toBe(false);
    expect(validateDuplicateName("x".repeat(MAX_NAME_LEN + 1)).ok).toBe(false);
    expect(validateDuplicateName("  New Name  ")).toEqual({ ok: true, name: "New Name" });
  });

  it("makeHostId 生成非空、≤64 字符且互不相同的 id", () => {
    const ids = new Set(Array.from({ length: 20 }, () => makeHostId()));
    expect(ids.size).toBe(20);
    for (const id of ids) {
      expect(id.length).toBeGreaterThan(2);
      expect(id.length).toBeLessThanOrEqual(64);
    }
  });
});

describe("保存错误映射（RT-05-09 并发冲突）", () => {
  it("并发冲突给出刷新/重试提示，不静默覆盖", () => {
    const message = describeHostSaveError(
      new Error("concurrent modification detected: the record changed elsewhere; refresh and retry"),
    );
    expect(message).toContain("并发冲突");
    expect(message).toContain("刷新");
  });

  it("数据库不可用与未知错误有可读提示，且不回显敏感内容", () => {
    expect(describeHostSaveError("database_unavailable")).toContain("数据库暂不可用");
    expect(describeHostSaveError({ message: "字段过长" })).toContain("字段过长");
    expect(describeHostSaveError(undefined)).toBe("保存失败，请稍后重试");
    expect(describeHostSaveError("password=hunter2")).not.toContain("保存失败：password");
  });
});

describe("主机列表 UI 接线（新建/编辑/复制/删除，RT-05-04）", () => {
  const here = dirname(fileURLToPath(import.meta.url));
  const source = readFileSync(resolve(here, "../pages/hosts/hostSidebar.ts"), "utf8");
  const formDialog = readFileSync(resolve(here, "../pages/hosts/hostFormDialog.ts"), "utf8");

  it("工具栏提供新建入口，行内提供编辑/复制/删除，表单用受控对话框与错误区", () => {
    expect(source).toContain('id="new-host"');
    expect(source).toContain('id="host-tree"');
    expect(source).toContain("新建 SSH 主机");
    expect(formDialog).toContain('id="host-form-name"');
    expect(formDialog).toContain('id="host-form-address"');
    expect(formDialog).toContain('id="host-form-port"');
    expect(formDialog).toContain('id="host-form-username"');
    expect(formDialog).toContain('id="host-form-group"');
    expect(formDialog).toContain('id="host-form-error"');
    expect(source).toContain('data-action="host-edit"');
    expect(source).toContain('data-action="host-more"');
    expect(source).not.toContain('data-action="host-new-session"');
  });

  it("表单调用既有白名单命令并处理并发冲突/失败；删除/复制先确认", () => {
    expect(formDialog).toContain("await createHost(result.input)");
    expect(formDialog).toContain("await updateHost(result.input, options.host.updatedAt)");
    expect(source).toContain("await duplicateHost(host.id, makeHostId(), checked.name)");
    expect(source).toContain("await deleteHosts([[host.id, host.updatedAt]])");
    expect(source).toContain("describeHostSaveError(error)");
    expect(source).toContain("confirmAction(");
    expect(source).toContain("promptText(");
    // 复制/删除/编辑后刷新数据，不静默覆盖。
    expect(source).toContain("await this.callbacks.onDataChanged()");
  });
});
