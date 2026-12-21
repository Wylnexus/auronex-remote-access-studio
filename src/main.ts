import "./styles.css";
import { HostListPage } from "./pages/hosts/hostListPage";

const app = document.querySelector<HTMLDivElement>("#app");
if (!app) {
  throw new Error("root container #app not found");
}

const title = document.createElement("h1");
title.textContent = "Auronex Remote Access Studio";
const pageRoot = document.createElement("div");
app.append(title, pageRoot);

const page = new HostListPage(pageRoot);
void page.init().catch(() => {
  pageRoot.textContent = "主机列表加载失败。";
});
