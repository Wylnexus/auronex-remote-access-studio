import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const read = (relative: string): string => readFileSync(resolve(root, relative), "utf8");

describe("DOM 拖放直传通道（C19：不依赖原生拖拽事件）", () => {
  const sftp = read("src/pages/sftp/sftpPage.ts");
  const api = read("src/services/tauri_api/sftp.ts");
  const cmd = read("src-tauri/src/commands/sftp_commands.rs");

  it("窗口级 DOM 拖放：绑定 dragover/dragenter/dragleave/drop 并读取 DataTransfer.files", () => {
    expect(sftp).toContain('addEventListener("dragover"');
    expect(sftp).toContain('addEventListener("dragenter"');
    expect(sftp).toContain('addEventListener("dragleave"');
    expect(sftp).toContain('addEventListener("drop"');
    expect(sftp).toContain("bindDocumentDrop");
    expect(sftp).toContain("event.dataTransfer?.files");
    expect(sftp).toContain("handleDomDrop");
    expect(sftp).toContain("fileToBase64");
  });

  it("拖拽即自动连接 SFTP 并上传（不要求提前连接或展开右栏）", () => {
    expect(sftp).toContain("handleDroppedFilesAutoConnect(hostId, files, this.dropOverPanel)");
    expect(sftp).toContain("await this.requestConnectForHost(hostId)");
    expect(sftp).toContain("SFTP 未连接，拖拽上传已取消");
    expect(sftp).toContain("释放后自动连接 SFTP 并上传到当前目录");
    expect(sftp).toContain('this.store.get().rightCollapsed) this.store.setRightCollapsed(false)');
    expect(sftp).toContain("正在上传 ${files.length} 个文件到 ${this.displayDir(targetDir)}…");
    expect(sftp).toContain("请先选择一台 SSH 主机，再拖拽文件上传");
    expect(sftp).toContain('removeEventListener("drop", this.boundDrop)');
  });

  it("drop 内容走 sftp_upload_bytes 直传当前目录（不等待本地路径）", () => {
    expect(api).toContain('invoke<number>("sftp_upload_bytes"');
    expect(sftp).toContain("sftpUploadBytes(");
    expect(sftp).toContain("joinRemote(targetDir, file.name)");
    expect(sftp).toContain("await this.reloadDir(hostId, state.currentPath, true)");
  });

  it("后端 sftp_upload_bytes：临时文件 + 长度校验 + 不覆盖已有目标", () => {
    expect(cmd).toContain("pub async fn sftp_upload_bytes");
    expect(cmd).toContain("partial_path(remote_path)");
    expect(cmd).toContain("OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE");
    expect(cmd).toContain("if sftp_guard.try_exists(remote_path).await.unwrap_or(true)");
    expect(cmd).toContain("partial_size != content.len() as u64");
    expect(cmd).toContain("sftp_guard\n        .rename(remote_partial.as_str(), remote_path)");
    expect(cmd).toContain("MAX_INLINE_UPLOAD_BYTES");
  });
});
