//! 轻量弹出菜单（role=menu）：锚定按钮位置、点击外部/Esc/滚动关闭。
//! 用于主机行“更多”、分组操作、排序、终端工具栏“更多”等。

import { icon } from "./icons";

export interface MenuItem {
  label: string;
  icon?: string;
  danger?: boolean;
  checked?: boolean;
  disabled?: boolean;
  separator?: boolean;
  onSelect: () => void;
}

let activeMenu: { element: HTMLElement; dispose: () => void } | null = null;

export function closeActiveMenu(): void {
  activeMenu?.dispose();
  activeMenu = null;
}

/** 在锚点下方/上方打开菜单；返回关闭函数。 */
export function openMenu(anchor: HTMLElement, items: MenuItem[]): () => void {
  closeActiveMenu();
  const element = document.createElement("div");
  element.className = "ui-menu";
  element.setAttribute("role", "menu");
  const buttons: HTMLButtonElement[] = [];

  for (const item of items) {
    if (item.separator) {
      const separator = document.createElement("div");
      separator.className = "ui-menu-separator";
      separator.setAttribute("role", "separator");
      element.append(separator);
      continue;
    }
    const button = document.createElement("button");
    button.type = "button";
    button.className = `ui-menu-item${item.danger ? " danger" : ""}`;
    button.setAttribute("role", "menuitem");
    button.disabled = Boolean(item.disabled);
    if (item.icon) {
      const iconSpan = document.createElement("span");
      iconSpan.className = "ui-menu-icon";
      iconSpan.innerHTML = icon(item.icon, 14);
      button.append(iconSpan);
    }
    const label = document.createElement("span");
    label.className = "ui-menu-label";
    label.textContent = item.label;
    button.append(label);
    if (item.checked) {
      const check = document.createElement("span");
      check.className = "ui-menu-check";
      check.innerHTML = icon("check", 13);
      button.append(check);
    }
    button.addEventListener("click", (event) => {
      event.stopPropagation();
      close();
      item.onSelect();
    });
    buttons.push(button);
    element.append(button);
  }

  document.body.append(element);
  const rect = anchor.getBoundingClientRect();
  const menuRect = element.getBoundingClientRect();
  let left = rect.left;
  if (left + menuRect.width > window.innerWidth - 8) {
    left = Math.max(8, rect.right - menuRect.width);
  }
  let top = rect.bottom + 4;
  if (top + menuRect.height > window.innerHeight - 8) {
    top = Math.max(8, rect.top - menuRect.height - 4);
  }
  element.style.left = `${Math.round(left)}px`;
  element.style.top = `${Math.round(top)}px`;

  const onPointerDown = (event: MouseEvent): void => {
    if (!element.contains(event.target as Node) && event.target !== anchor) close();
  };
  const onKeyDown = (event: KeyboardEvent): void => {
    if (event.key === "Escape") {
      event.preventDefault();
      close();
      anchor.focus();
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (buttons.length === 0) return;
      const current = buttons.indexOf(document.activeElement as HTMLButtonElement);
      const delta = event.key === "ArrowDown" ? 1 : -1;
      const next = (current + delta + buttons.length) % buttons.length;
      buttons[next]?.focus();
    }
  };
  const onScroll = (): void => close();

  const close = (): void => {
    element.remove();
    document.removeEventListener("mousedown", onPointerDown, true);
    document.removeEventListener("keydown", onKeyDown, true);
    window.removeEventListener("resize", onScroll);
    window.removeEventListener("scroll", onScroll, true);
    if (activeMenu?.element === element) activeMenu = null;
  };
  document.addEventListener("mousedown", onPointerDown, true);
  document.addEventListener("keydown", onKeyDown, true);
  window.addEventListener("resize", onScroll);
  window.addEventListener("scroll", onScroll, true);

  activeMenu = { element, dispose: close };
  const firstEnabled = buttons.find((button) => !button.disabled);
  firstEnabled?.focus();
  return close;
}
