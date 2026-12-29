import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("主机表单：复选框左对齐 + 测试连接按钮（C21）", () => {
  const css = read("src/styles.css");
  const dialog = read("src/pages/hosts/hostFormDialog.ts");
  const sshApi = read("src/services/tauri_api/ssh.ts");
  const sshRs = read("src-tauri/src/commands/ssh_commands.rs");

  it("复选框行强制行方向、左对齐，不受 label 列布局与居中影响", () => {
    expect(css).toContain(".checkbox-row,\n.terminal-dialog label.checkbox-row");
    expect(css).toContain("flex-direction: row;");
    expect(css).toContain("justify-content: flex-start;");
    expect(css).toContain("text-align: left;");
    expect(css).toContain(".host-form-grid .checkbox-row,");
    expect(css).toContain("justify-self: start;");
    expect(css).toContain("margin: 0 !important;");
  });

  it("主机表单提供“测试连接”按钮（位于操作区左侧/收藏下方对齐）", () => {
    expect(dialog).toContain('id="host-form-test"');
    expect(dialog).toContain("测试连接");
    expect(dialog).toContain("host-form-actions-spacer");
    expect(dialog).toContain('id="host-form-test-status"');
    expect(dialog).toContain('testStatus.className = "host-form-test-status ok"');
    expect(dialog).toContain("SSH 连接测试成功（已完成握手与认证）");
  });

  it("测试连接复用 ssh_test_connection（握手认证后立即断开，不新增会话/不泄露密码）", () => {
    expect(sshApi).toContain("export async function sshTestConnection");
    expect(sshApi).toContain('invoke("ssh_test_connection"');
    expect(sshRs).toContain("pub async fn ssh_test_connection");
    expect(sshRs).toContain("state.ssh.test_connection(&host_id, &auth)");
    // 测试连接直接 SSH 探测，不要求先信任主机指纹，不读写 known_hosts；
    // 正常连接的主机密钥门禁仍由 SshClientHandler 严格执行。
    const handler = read("src-tauri/auronex-core/src/adapters/ssh/handler.rs");
    const manager = read("src-tauri/auronex-core/src/adapters/ssh/manager.rs");
    expect(handler).toContain("pub struct SshProbeHandler;");
    expect(manager).toContain("pub async fn test_connection(");
    expect(manager).toContain("client::connect(config, (host.address.clone(), host.port), SshProbeHandler)");
    // 测试连接不访问系统钥匙串，仅使用本次输入或本次运行已记住的会话密码。
    expect(dialog).toContain("sshTestConnection({");
    expect(dialog).toContain("useSessionPassword: useSession");
    expect(dialog).not.toContain("首次连接需要先信任主机指纹");
    expect(dialog).toContain("连接超时，请检查服务 IP、端口与网络连通性");
    // 新建主机的测试用临时主机在测试结束后清理。
    expect(dialog).toContain("await deleteHosts([[tempHost.id, tempHost.updatedAt]])");
  });
});
