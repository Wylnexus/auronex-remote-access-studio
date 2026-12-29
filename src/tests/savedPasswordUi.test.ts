import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { HELP_TOPICS } from "../pages/help/helpContent";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("保存密码（本机加密，不使用系统钥匙串）与自动连接（C26）", () => {
  const hosts = read("src/services/tauri_api/hosts.ts");
  const terminal = read("src/pages/terminal/terminalPage.ts");
  const sftp = read("src/pages/sftp/sftpPage.ts");
  const formDialog = read("src/pages/hosts/hostFormDialog.ts");
  const main = read("src/main.ts");
  const state = read("src-tauri/src/app/state.rs");
  const credentials = read("src-tauri/src/app/credentials.rs");
  const sshRs = read("src-tauri/src/commands/ssh_commands.rs");
  const sftpRs = read("src-tauri/src/commands/sftp_commands.rs");
  const hostRs = read("src-tauri/src/commands/host_commands.rs");
  const appRs = read("src-tauri/src/commands/app_commands.rs");

  it("前端 API 提供保存/清除密码命令；hasSavedPassword 表示本机已保存或本次运行已记住", () => {
    expect(hosts).toContain("hasSavedPassword: boolean");
    expect(hosts).toContain('invoke<HostView>("save_host_password"');
    expect(hosts).toContain('invoke<HostView>("delete_host_password"');
    expect(hosts).toContain("export function saveHostPassword(hostId: string, password: string)");
    expect(hosts).toContain("export function deleteHostPassword(hostId: string)");
    expect(hosts).toContain("本机加密文件");
    expect(hosts).not.toContain("savedPassword:");
    expect(hosts).not.toContain("passwordHash");
  });

  it("SSH/SFTP API 使用 useSavedPassword 复用本机已保存或本次运行记住的密码", () => {
    const ssh = read("src/services/tauri_api/ssh.ts");
    const sftpApi = read("src/services/tauri_api/sftp.ts");
    expect(ssh).toContain("useSavedPassword?: boolean");
    expect(ssh).toContain("useSavedPassword: args.useSavedPassword ?? false");
    expect(sftpApi).toContain("useSavedPassword = false");
    expect(sftp).toContain('sftpConnect(hostId, "", true)');
  });

  it("后端使用本机 AES-256-GCM 加密文件；完全不使用系统钥匙串/keyring", () => {
    expect(credentials).toContain("Aes256Gcm");
    expect(credentials).toContain("CREDENTIALS_AAD");
    expect(credentials).toContain('CREDENTIALS_FILE_NAME: &str = "credentials.enc"');
    expect(credentials).toContain('CREDENTIALS_KEY_FILE_NAME: &str = "credentials.key"');
    expect(credentials).toContain("不使用系统钥匙串");
    expect(credentials).toContain("不能防御能读取同一系统账户文件的攻击者");
    expect(credentials).toContain("MAX_SAVED_PASSWORD_LEN");
    expect(credentials).toContain("write_private_file");
    // 状态层：本机保存 + 本次运行内存双层解析。
    expect(state).toContain("saved_passwords: SavedCredentialStore");
    expect(state).toContain("session_passwords: Mutex<HashMap<String, String>>");
    expect(state).toContain("pub fn resolved_password(&self, host_id: &str)");
    expect(state).toContain("pub fn remember_saved_password(");
    expect(state).toContain("pub fn forget_saved_password(&self, host_id: &str)");
    expect(state).toContain("pub fn has_saved_password(&self, host_id: &str)");
    expect(state).not.toContain("KeychainCredentialStore");
    expect(state).not.toContain("keyring");
    const coreCargo = read("src-tauri/auronex-core/Cargo.toml");
    expect(coreCargo).not.toContain("keyring");
    // SSH/SFTP 连接解析已保存/会话密码；认证失败清除过期密码。
    expect(sshRs).toContain("state.resolved_password(&host_id)");
    expect(sshRs).toContain("let _ = state.forget_saved_password(&host_id);");
    expect(sftpRs).toContain("state.resolved_password(&host_id)");
    expect(sftpRs).toContain("let _ = state.forget_saved_password(&host_id);");
    expect(hostRs).toContain("state.forget_saved_password(host_id)");
    // 删除本地数据时一并删除本机加密保存的密码。
    expect(appRs).toContain("DELETE_LABEL_CREDENTIALS");
    expect(appRs).toContain("state.clear_saved_passwords()");
    expect(appRs).not.toContain("OS 凭据默认保留");
  });

  it("连接对话框有“使用已保存的密码”和“保存密码到本机”复选框；连接成功后保存/清除并刷新主机状态", () => {
    expect(terminal).toContain('id="auth-use-saved"');
    expect(terminal).toContain("使用已保存的密码（本机加密）");
    expect(terminal).toContain('id="auth-save-password"');
    expect(terminal).toContain("保存密码到本机（加密存储，不使用系统钥匙串；下次自动连接）");
    expect(terminal).toContain("saveHostPassword(host.id, attempt.auth.password)");
    expect(terminal).toContain("deleteHostPassword(host.id)");
    expect(terminal).toContain("this.callbacks.onHostsChanged()");
    expect(terminal).toContain("host.hasSavedPassword = true");
    expect(terminal).toContain("savePassword: initial.savePassword");
    expect(terminal).not.toContain("useSessionPassword");
    expect(terminal).not.toContain("系统钥匙串保存");
  });

  it("主机创建后自动连接（标签1），创建子标签/复制子标签后自动连接或弹连接框", () => {
    expect(main).toContain("onHostCreated: (hostId, credentials) => {");
    expect(terminal).toContain("beginSavedPasswordConnect");
    expect(terminal).toContain("connectSession(hostId: string, sessionId: string)");
    expect(terminal).toContain("已保存密码则自动连接");
  });

  it("SFTP 自动复用已保存密码，失败提示重新输入", () => {
    expect(sftp).toContain("host.hasSavedPassword");
    expect(sftp).toContain("正在使用已保存的密码连接 SFTP");
    expect(sftp).toContain("已保存密码连接失败，请重新输入主机密码");
    expect(sftp).toContain("SSH 连接中保存的密码会优先使用");
  });

  it("新建/编辑主机表单：密码可选、保存密码到本机、可清除已保存密码", () => {
    expect(read("src/stores/hostForm.ts")).toContain('username: "root"');
    expect(formDialog).toContain('id="host-form-password"');
    expect(formDialog).toContain('id="host-form-save-password"');
    expect(formDialog).toContain("保存密码到本机（加密存储，不使用系统钥匙串；下次自动连接）");
    expect(formDialog).toContain('id="host-form-clear-password"');
    expect(formDialog).toContain("清除已保存的密码（本机加密；不会保存新密码）");
    expect(formDialog).toContain("deleteHostPassword(saved.id)");
    expect(formDialog).toContain("credentials = { password, savePassword }");
    expect(formDialog).toContain("onSaved(finalHost, !editing, credentials)");
  });

  it("帮助说明不引导用户操作 OS 凭据管理器，并说明本机加密保存", () => {
    const allHelp = JSON.stringify(HELP_TOPICS.map((t) => [t.title, ...t.paragraphs]));
    for (const forbidden of [
      "保存密码到系统钥匙串",
      "系统凭据管理器",
      "OS 凭据",
      "存入系统钥匙串",
    ]) {
      expect(allHelp).not.toContain(forbidden);
    }
    const hostsTopic = HELP_TOPICS.find((topic) => topic.id === "hosts");
    const hostsText = [hostsTopic?.title, ...(hostsTopic?.paragraphs ?? [])].join("\n");
    expect(hostsText).toContain("本机加密");
    expect(hostsText).toContain("应用重启后仍可自动连接");
    expect(hostsText).toContain("不使用系统钥匙串");
    expect(hostsText).toContain("⌘D");
    expect(hostsText).toContain("Ctrl+Shift+D");
    const sftpTopic = HELP_TOPICS.find((topic) => topic.id === "sftp-upload");
    const sftpText = [sftpTopic?.title, ...(sftpTopic?.paragraphs ?? [])].join("\n");
    expect(sftpText).toContain("自动复用该密码");
  });
});
