//! 应用入口：主机列表页与终端页之间切换（简单路由状态）。
//! 页面组件不直接使用 invoke/listen（PROJECT_STRUCTURE §4）。

import "./styles.css";
import { HostListPage } from "./pages/hosts/hostListPage";
import { SftpPage } from "./pages/sftp/sftpPage";
import { TerminalPage } from "./pages/terminal/terminalPage";
import { listHosts, type HostView } from "./services/tauri_api/hosts";

const app = document.querySelector<HTMLDivElement>("#app");
if (!app) {
  throw new Error("root container #app not found");
}

const title = document.createElement("h1");
title.textContent = "Auronex Remote Access Studio";
const pageRoot = document.createElement("div");
app.append(title, pageRoot);

let hostView: HostView[] = [];
let hostListPage: HostListPage | null = null;
let terminalPage: TerminalPage | null = null;

async function refreshHosts(): Promise<HostView[]> {
  try {
    hostView = await listHosts();
  } catch {
    hostView = [];
  }
  terminalPage?.setHosts(hostView);
  return hostView;
}

function showHostList(): void {
  terminalPage?.dispose();
  terminalPage = null;
  pageRoot.innerHTML = "";
  hostListPage = new HostListPage(pageRoot, {
    onConnect: (host) => showTerminal(host),
    onSftp: (host) => showSftp(host, window.prompt("输入主机密码（SFTP）") ?? ""),
    onHostsChanged: (view) => {
      hostView = view;
      terminalPage?.setHosts(view);
    },
  });
  void hostListPage.init();
}

function showSftp(host: HostView, password: string): void {
  hostListPage = null;
  pageRoot.innerHTML = "";
  terminalPage = null;
  const sftpPage = new SftpPage(pageRoot, host, () => {
    void refreshHosts().then(() => showHostList());
  });
  void sftpPage.init(password);
}

function showTerminal(host: HostView): void {
  hostListPage = null;
  pageRoot.innerHTML = "";
  terminalPage = new TerminalPage(pageRoot, hostView, () => {
    // 关闭最后一个终端标签回到主机列表，应用不退出（RT-07-03）。
    void refreshHosts().then(() => showHostList());
  });
  void terminalPage.init().then(() => terminalPage?.openConnectDialog(host));
}

void refreshHosts().then(() => showHostList());
