import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { HELP_TOPICS } from "../pages/help/helpContent";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("保存密码与自动连接（静态契约）", () => {
  const hosts = read("src/services/tauri_api/hosts.ts");
  const terminal = read("src/pages/terminal/terminalPage.ts");
  const sftp = read("src/pages/sftp/sftpPage.ts");
  const formDialog = read("src/pages/hosts/hostFormDialog.ts");
  const sidebar = read("src/pages/hosts/hostSidebar.ts");
  const main = read("src/main.ts");

  it("主机 API 暴露保存/清除密码命令与 hasSavedPassword（不返回密码明文）", () => {
    expect(hosts).toContain("hasSavedPassword: boolean");
    expect(hosts).toContain('"save_host_password"');
    expect(hosts).toContain('"delete_host_password"');
    expect(hosts).toContain("export function saveHostPassword(hostId: string, password: string)");
    expect(hosts).toContain("export function deleteHostPassword(hostId: string)");
    expect(hosts).not.toContain("savedPassword:");
    expect(hosts).not.toContain("passwordHash");
  });

  it("SSH/SFTP API 支持 useSavedPassword，后端从系统钥匙串读取", () => {
    const ssh = read("src/services/tauri_api/ssh.ts");
    const sftpApi = read("src/services/tauri_api/sftp.ts");
    expect(ssh).toContain("useSavedPassword?: boolean");
    expect(ssh).toContain("useSavedPassword: args.useSavedPassword ?? false");
    expect(sftpApi).toContain("useSavedPassword = false");
    expect(sftp).toContain("sftpConnect(hostId, \"\", true)");
  });

  it("新建主机表单：默认 root、可选密码+保存到钥匙串、编辑可清除已保存密码", () => {
    expect(read("src/stores/hostForm.ts")).toContain('username: "root"');
    expect(formDialog).toContain('id="host-form-password"');
    expect(formDialog).toContain('id="host-form-save-password"');
    expect(formDialog).toContain('id="host-form-clear-password"');
    expect(formDialog).toContain("保存密码到系统钥匙串");
    expect(formDialog).toContain("deleteHostPassword");
    expect(formDialog).toContain("onSaved(finalHost, !editing, credentials)");
  });

  it("主机创建后自动连接（标签1），创建子标签/复制子标签后自动连接或弹连接框", () => {
    expect(sidebar).toContain("onHostCreated");
    expect(sidebar).toContain('data-action="session-duplicate"');
    expect(sidebar).toContain("duplicateSession");
    expect(sidebar).toContain("nextSessionName(sessions)");
    expect(main).toContain("terminal?.autoConnectHost(hostId, credentials)");
    expect(main).toContain("onHostsChanged");
    expect(terminal).toContain("autoConnectHost(");
    expect(terminal).toContain("beginSavedPasswordConnect");
    expect(terminal).toContain("this.beginConnect(");
    expect(terminal).toContain("useSavedPassword: attempt.useSavedPassword");
    expect(terminal).toContain("host?.hasSavedPassword");
    expect(terminal).toContain("nextSessionName(sessions)");
  });

  it("连接对话框：使用已保存密码 / 保存密码到钥匙串；成功后才保存；清除旧密码逻辑", () => {
    expect(terminal).toContain('id="auth-use-saved"');
    expect(terminal).toContain('id="auth-save-password"');
    expect(terminal).toContain("使用已保存的密码（系统钥匙串）");
    expect(terminal).toContain("保存密码到系统钥匙串（下次自动连接；仅本机）");
    expect(terminal).toContain("readConnectAttempt");
    expect(terminal).toContain("useSavedPassword: true");
    // 保存发生在连接成功之后。
    const successIndex = terminal.indexOf("live.status = \"connected\"");
    const saveIndex = terminal.indexOf("await saveHostPassword(host.id, attempt.auth.password)");
    expect(successIndex).toBeGreaterThan(0);
    expect(saveIndex).toBeGreaterThan(successIndex);
    // 未勾选保存但输入新密码时清除旧保存密码（避免过期密码）。
    expect(terminal).toContain("await deleteHostPassword(host.id)");
    // 保存密码不可用时不循环重试，打开连接对话框让用户输入。
    expect(terminal).toContain("no_saved_password");
    expect(terminal).toContain("credential_unavailable");
    expect(terminal).toContain("可取消勾选“使用已保存的密码”后输入");
    // 连接返回前的事件（首屏输出/认证提示）归属到唯一在途连接，避免丢失。
    expect(terminal).toContain("inflightKeys");
    expect(terminal).toContain("pendingEvents");
    expect(terminal).toContain("this.sessionIdToKey.set(event.sessionId");
  });

  it("复制子标签：按钮/菜单/左侧树 + 快捷键（macOS ⌘D，Win/Linux Ctrl+Shift+D），自动连接", () => {
    expect(terminal).toContain('id="session-duplicate"');
    expect(terminal).toContain("duplicateActiveSession");
    expect(terminal).toContain("isDuplicateSessionShortcut");
    expect(terminal).toContain("duplicateSessionShortcutLabel()");
    expect(terminal).toContain("复制当前子标签");
    expect(terminal).toContain("已复制为");
    expect(terminal).toContain("正在使用已保存密码连接");
    const shortcuts = read("src/stores/sessionShortcuts.ts");
    expect(shortcuts).toContain("⌘D");
    expect(shortcuts).toContain("Ctrl+Shift+D");
    // 不覆盖 Ctrl+D（终端 EOF）。
    expect(shortcuts).not.toContain('event.key.toLowerCase() !== "d" || event.ctrlKey');
  });

  it("SFTP 优先使用已保存密码，失败才提示重新输入", () => {
    expect(sftp).toContain("host.hasSavedPassword");
    expect(sftp).toContain("正在使用已保存的密码连接 SFTP");
    expect(sftp).toContain("已保存密码连接失败，请重新输入主机密码");
    expect(sftp).toContain("SFTP 连接失败");
  });

  it("后端钥匙串实现：命令、非秘密引用、hasSavedPassword、无明文回退", () => {
    const cred = read("src-tauri/src/commands/credential_commands.rs");
    expect(cred).toContain("KeychainCredentialStore");
    expect(cred).toContain("save_host_password");
    expect(cred).toContain("delete_host_password");
    expect(cred).toContain("CredentialRef::new");
    expect(cred).toContain("resolve_saved_connect_auth");
    expect(cred).toContain("delete_saved_password_for_deleted_host");
    expect(cred).toContain("不存在明文回退");
    const hostCommands = read("src-tauri/src/commands/host_commands.rs");
    expect(hostCommands).toContain("has_saved_password");
    expect(hostCommands).toContain("delete_saved_password_for_host_id");
    const ssh = read("src-tauri/src/commands/ssh_commands.rs");
    expect(ssh).toContain("use_saved_password");
    expect(ssh).toContain("resolve_saved_connect_auth");
    const sftpRs = read("src-tauri/src/commands/sftp_commands.rs");
    expect(sftpRs).toContain("use_saved_password");
    expect(sftpRs).toContain("resolve_saved_connect_auth");
    const build = read("src-tauri/build.rs");
    expect(build).toContain('"save_host_password"');
    expect(build).toContain('"delete_host_password"');
  });

  it("帮助说明 root 默认、保存密码、自动连接与复制子标签快捷键", () => {
    const hostsTopic = HELP_TOPICS.find((topic) => topic.id === "hosts");
    const hostsText = [hostsTopic?.title, ...(hostsTopic?.paragraphs ?? [])].join("\n");
    expect(hostsText).toContain("默认 root");
    expect(hostsText).toContain("保存密码到系统钥匙串");
    expect(hostsText).toContain("系统钥匙串");
    expect(hostsText).toContain("不写入数据库、日志或 localStorage");
    expect(hostsText).toContain("⌘D");
    expect(hostsText).toContain("Ctrl+Shift+D");
    expect(hostsText).toContain("复制为下一个默认名称");
    const sftpTopic = HELP_TOPICS.find((topic) => topic.id === "sftp-upload");
    const sftpText = [sftpTopic?.title, ...(sftpTopic?.paragraphs ?? [])].join("\n");
    expect(sftpText).toContain("自动使用系统钥匙串中的密码");
  });
});
