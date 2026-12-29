import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { HELP_TOPICS } from "../pages/help/helpContent";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("会话密码与自动连接（静态契约，C24：不使用系统钥匙串）", () => {
  const hosts = read("src/services/tauri_api/hosts.ts");
  const terminal = read("src/pages/terminal/terminalPage.ts");
  const sftp = read("src/pages/sftp/sftpPage.ts");
  const formDialog = read("src/pages/hosts/hostFormDialog.ts");
  const sidebar = read("src/pages/hosts/hostSidebar.ts");
  const main = read("src/main.ts");
  const state = read("src-tauri/src/app/state.rs");
  const sshRs = read("src-tauri/src/commands/ssh_commands.rs");
  const sftpRs = read("src-tauri/src/commands/sftp_commands.rs");
  const hostRs = read("src-tauri/src/commands/host_commands.rs");

  it("前端 API 不再提供保存/清除密码命令；hasSavedPassword 语义为本次运行已记住", () => {
    expect(hosts).toContain("hasSavedPassword: boolean");
    expect(hosts).not.toContain("save_host_password");
    expect(hosts).not.toContain("delete_host_password");
    expect(hosts).not.toContain("saveHostPassword");
    expect(hosts).not.toContain("deleteHostPassword");
    expect(hosts).toContain("本次运行记住密码");
    expect(hosts).not.toContain("savedPassword:");
    expect(hosts).not.toContain("passwordHash");
  });

  it("SSH/SFTP API 复用会话密码（不读取系统钥匙串）", () => {
    const ssh = read("src/services/tauri_api/ssh.ts");
    const sftpApi = read("src/services/tauri_api/sftp.ts");
    expect(ssh).toContain("useSessionPassword?: boolean");
    expect(ssh).toContain("useSessionPassword: args.useSessionPassword ?? false");
    expect(sftpApi).toContain("useSessionPassword = false");
    expect(sftp).toContain("sftpConnect(hostId, \"\", true)");
  });

  it("后端只保留进程内会话密码表；无钥匙串/凭据库代码与依赖", () => {
    expect(state).toContain("session_passwords: Mutex<HashMap<String, String>>");
    expect(state).toContain("pub fn session_password(&self, host_id: &str)");
    expect(state).toContain("pub fn remember_session_password(&self, host_id: &str, password: &str)");
    expect(state).toContain("pub fn forget_session_password(&self, host_id: &str)");
    expect(state).toContain("不使用系统钥匙串");
    // 钥匙串代码与依赖彻底移除。
    expect(state).not.toContain("keychain");
    expect(sshRs).not.toContain("keychain");
    expect(sftpRs).not.toContain("keychain");
    const coreCargo = read("src-tauri/auronex-core/Cargo.toml");
    expect(coreCargo).not.toContain("keyring");
    // 认证失败立即清除会话密码。
    expect(sshRs).toContain("state.forget_session_password(&host_id);");
    expect(sftpRs).toContain("state.forget_session_password(&host_id);");
    // 删除主机/编辑主机同样清除会话密码。
    expect(hostRs).toContain("state.forget_session_password(host_id);");
    expect(hostRs).toContain("state.forget_session_password(&host.id);");
  });

  it("主机创建后自动连接（标签1），创建子标签/复制子标签后自动连接或弹连接框", () => {
    expect(sidebar).toContain("onHostCreated");
    expect(sidebar).not.toContain('data-action="session-duplicate"');
    expect(sidebar).not.toContain("class=\"session-row");
    expect(main).toContain("onHostCreated: (hostId, credentials) => {");
    expect(terminal).toContain("beginSessionPasswordConnect");
    expect(terminal).toContain("connectSession(hostId: string, sessionId: string)");
    // 连接成功后不再有任何“保存密码到系统钥匙串”逻辑。
    expect(terminal).not.toContain("saveHostPassword");
    expect(terminal).not.toContain("deleteHostPassword");
    expect(terminal).toContain("密码仅在应用进程内存中复用");
  });

  it("连接对话框不再有“保存/使用已保存密码到系统钥匙串”复选框", () => {
    expect(terminal).toContain('id="auth-password"');
    expect(terminal).not.toContain('id="auth-use-saved"');
    expect(terminal).not.toContain('id="auth-save-password"');
    expect(terminal).not.toContain("系统钥匙串");
    // 成功连接后的状态提示改为会话密码语义。
    expect(terminal).toContain("密码仅在应用进程内存中复用");
  });

  it("SFTP 自动连接复用会话密码，失败提示重新输入", () => {
    expect(sftp).toContain("host.hasSavedPassword");
    expect(sftp).toContain("正在复用本次运行记住的密码连接 SFTP");
    expect(sftp).toContain("会话密码连接失败，请重新输入主机密码");
    expect(sftp).not.toContain("系统钥匙串");
    expect(sftp).not.toContain("“保存密码”");
  });

  it("新建主机表单：默认 root、可选密码；不再有保存/清除钥匙串复选框", () => {
    expect(read("src/stores/hostForm.ts")).toContain('username: "root"');
    expect(formDialog).toContain('id="host-form-password"');
    expect(formDialog).not.toContain('id="host-form-save-password"');
    expect(formDialog).not.toContain('id="host-form-clear-password"');
    expect(formDialog).not.toContain("系统钥匙串");
    expect(formDialog).not.toContain("deleteHostPassword");
    expect(formDialog).toContain("onSaved(finalHost, !editing, credentials)");
  });

  it("帮助说明与卸载文案不再引导用户操作系统钥匙串", () => {
    const allHelp = JSON.stringify(HELP_TOPICS.map((t) => [t.title, ...t.paragraphs]));
    // 不再出现任何“保存到/清除/使用系统钥匙串”的引导（解释性“不访问”允许）。
    for (const forbidden of [
      "保存密码到系统钥匙串",
      "清除已保存的密码",
      "存入系统钥匙串",
      "使用系统钥匙串密码",
      "系统凭据管理器",
    ]) {
      expect(allHelp).not.toContain(forbidden);
    }
    const hostsTopic = HELP_TOPICS.find((topic) => topic.id === "hosts");
    const hostsText = [hostsTopic?.title, ...(hostsTopic?.paragraphs ?? [])].join("\n");
    expect(hostsText).toContain("进程内存");
    expect(hostsText).toContain("应用退出即消失");
    expect(hostsText).toContain("⌘D");
    expect(hostsText).toContain("Ctrl+Shift+D");
    const sftpTopic = HELP_TOPICS.find((topic) => topic.id === "sftp-upload");
    const sftpText = [sftpTopic?.title, ...(sftpTopic?.paragraphs ?? [])].join("\n");
    expect(sftpText).toContain("自动复用该密码");
  });
});
