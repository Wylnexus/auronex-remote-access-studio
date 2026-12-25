//! 统一线性 SVG 图标（原创、无外部依赖）。所有图标继承 currentColor，尺寸 16px 默认。
//! 使用 `icon("name")` 返回安全的内联 SVG 字符串；图标名集中定义以便审计。

const PATHS: Record<string, string> = {
  logo: `<rect x="3" y="3" width="18" height="18" rx="5" fill="currentColor" opacity=".14"/><path d="M7.5 9.2 10.3 12l-2.8 2.8M12.2 15h4.3" stroke-width="2"/>`,
  search: `<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/>`,
  plus: `<path d="M12 5v14M5 12h14"/>`,
  close: `<path d="m6 6 12 12M18 6 6 18"/>`,
  server: `<rect x="3.5" y="4" width="17" height="6.5" rx="2"/><rect x="3.5" y="13.5" width="17" height="6.5" rx="2"/><path d="M7 7.25h.01M7 16.75h.01M11 7.25h5M11 16.75h5" stroke-width="1.8"/>`,
  chevronRight: `<path d="m9 5 7 7-7 7"/>`,
  chevronDown: `<path d="m5 9 7 7 7-7"/>`,
  chevronLeft: `<path d="m15 5-7 7 7 7"/>`,
  chevronsLeft: `<path d="m11 6-6 6 6 6M18 6l-6 6 6 6"/>`,
  chevronsRight: `<path d="m13 6 6 6-6 6M6 6l6 6-6 6"/>`,
  star: `<path d="m12 3.6 2.6 5.3 5.8.8-4.2 4.1 1 5.8-5.2-2.7-5.2 2.7 1-5.8-4.2-4.1 5.8-.8z"/>`,
  starFilled: `<path d="m12 3.6 2.6 5.3 5.8.8-4.2 4.1 1 5.8-5.2-2.7-5.2 2.7 1-5.8-4.2-4.1 5.8-.8z" fill="currentColor"/>`,
  edit: `<path d="M4 20h4.2L19 9.2a2.1 2.1 0 0 0 0-3L17.8 5a2.1 2.1 0 0 0-3 0L4 15.8z"/><path d="m13.5 6.3 4.2 4.2"/>`,
  more: `<circle cx="5" cy="12" r="1.4" fill="currentColor" stroke="none"/><circle cx="12" cy="12" r="1.4" fill="currentColor" stroke="none"/><circle cx="19" cy="12" r="1.4" fill="currentColor" stroke="none"/>`,
  folder: `<path d="M3.5 7.2c0-1 .8-1.7 1.7-1.7h4l2 2.2h7.6c1 0 1.7.8 1.7 1.7v7.9c0 1-.8 1.7-1.7 1.7H5.2c-1 0-1.7-.8-1.7-1.7z"/>`,
  folderOpen: `<path d="M3.5 7.2c0-1 .8-1.7 1.7-1.7h4l2 2.2h7.6c1 0 1.7.8 1.7 1.7v1.2"/><path d="M4.3 10.5h16.2c.6 0 1 .5.9 1.1l-1.2 6.1c-.1.7-.7 1.1-1.4 1.1H5.2c-.7 0-1.3-.5-1.4-1.2L2.8 11.6c-.1-.6.3-1.1.9-1.1z"/>`,
  file: `<path d="M6.5 3.5h7l4.5 4.6V20a.8.8 0 0 1-.8.8H6.5a.8.8 0 0 1-.8-.8V4.3c0-.5.3-.8.8-.8z"/><path d="M13.5 3.6V8H18"/>`,
  upload: `<path d="M12 16V4M7.5 8.5 12 4l4.5 4.5"/><path d="M4.5 15v4.2c0 .7.5 1.3 1.3 1.3h12.4c.8 0 1.3-.6 1.3-1.3V15"/>`,
  download: `<path d="M12 4v12M7.5 11.5 12 16l4.5-4.5"/><path d="M4.5 15v4.2c0 .7.5 1.3 1.3 1.3h12.4c.8 0 1.3-.6 1.3-1.3V15"/>`,
  refresh: `<path d="M20 11.5a8 8 0 1 0-2.3 6.3"/><path d="M20 4.5v6h-6"/>`,
  terminal: `<rect x="3" y="4.5" width="18" height="15" rx="2.5"/><path d="m7 9.5 3 2.8-3 2.8M12.5 15.2H17"/>`,
  copy: `<rect x="8.5" y="8.5" width="11" height="12" rx="2"/><path d="M15.5 8.5V5.8c0-1-.8-1.8-1.8-1.8H5.3c-1 0-1.8.8-1.8 1.8v9.4c0 1 .8 1.8 1.8 1.8h3.2"/>`,
  paste: `<rect x="5" y="5" width="14" height="16" rx="2"/><path d="M9 5V4.2c0-.7.4-1.2 1.1-1.2h3.8c.7 0 1.1.5 1.1 1.2V5M8.5 11h7M8.5 15h5"/>`,
  find: `<circle cx="10.8" cy="10.8" r="6.3"/><path d="m15.5 15.5 4.5 4.5M8 8h5.5M8 11.5h3.5"/>`,
  clear: `<path d="M4 6.5h16M9 6.5V4.8c0-.5.4-.8.8-.8h4.4c.4 0 .8.3.8.8v1.7M6.5 6.5l.9 13c.1.7.6 1.2 1.3 1.2h6.6c.7 0 1.2-.5 1.3-1.2l.9-13M10 10.5v6M14 10.5v6"/>`,
  broadcast: `<circle cx="12" cy="12" r="2.2"/><path d="M7.8 7.8a6 6 0 0 0 0 8.4M16.2 7.8a6 6 0 0 1 0 8.4M4.9 4.9a10 10 0 0 0 0 14.2M19.1 4.9a10 10 0 0 1 0 14.2"/>`,
  sftp: `<path d="M4 8.5V6.8c0-1 .8-1.8 1.8-1.8h4l2 2.2h6.4c1 0 1.8.8 1.8 1.8v2"/><path d="M4 9.8h15.2c.6 0 1.1.5 1 1.1l-1 7.2c-.1.7-.7 1.2-1.4 1.2H5.4c-.7 0-1.3-.5-1.4-1.2l-1-7.2c-.1-.6.4-1.1 1-1.1z"/><path d="M12 12.5v5M9.8 15.3 12 17.5l2.2-2.2"/>`,
  link: `<path d="M10 14a4 4 0 0 0 5.7 0l2.8-2.8a4 4 0 0 0-5.7-5.7L11.4 6.9"/><path d="M14 10a4 4 0 0 0-5.7 0l-2.8 2.8a4 4 0 0 0 5.7 5.7l1.4-1.4"/>`,
  disconnect: `<path d="M9.5 14.5 5.8 18.2M14.5 9.5l3.7-3.7M8.2 10.6 6 8.4a1.5 1.5 0 0 1 0-2.1l2.3-2.3a1.5 1.5 0 0 1 2.1 0l2.2 2.2M15.8 13.4l2.2 2.2a1.5 1.5 0 0 1 0 2.1l-2.3 2.3a1.5 1.5 0 0 1-2.1 0l-2.2-2.2M4 4l16 16"/>`,
  settings: `<circle cx="12" cy="12" r="3.2"/><path d="M19.2 13.6a7.8 7.8 0 0 0 0-3.2l2-1.5-2-3.4-2.3 1a7.6 7.6 0 0 0-2.8-1.6L13.6 2h-3.2l-.5 2.9a7.6 7.6 0 0 0-2.8 1.6l-2.3-1-2 3.4 2 1.5a7.8 7.8 0 0 0 0 3.2l-2 1.5 2 3.4 2.3-1a7.6 7.6 0 0 0 2.8 1.6l.5 2.9h3.2l.5-2.9a7.6 7.6 0 0 0 2.8-1.6l2.3 1 2-3.4z"/>`,
  help: `<circle cx="12" cy="12" r="9"/><path d="M9.6 9.2a2.5 2.5 0 1 1 3.9 2.1c-.9.6-1.5 1.1-1.5 2.2M12 16.8h.01" stroke-width="1.8"/>`,
  arrowUp: `<path d="M12 19V5M6.5 10.5 12 5l5.5 5.5"/>`,
  sort: `<path d="M7 4v16M4 7l3-3 3 3M17 20V4M14 17l3 3 3-3"/>`,
  batch: `<rect x="4" y="4" width="6" height="6" rx="1.4"/><rect x="14" y="4" width="6" height="6" rx="1.4"/><rect x="4" y="14" width="6" height="6" rx="1.4"/><path d="m14.5 17.2 1.8 1.8 3.2-3.6"/>`,
  check: `<path d="m5 12.5 4.5 4.5L19 6.5"/>`,
  warning: `<path d="M12 3.8 21.2 19.5H2.8z"/><path d="M12 9.5v4.3M12 16.7h.01" stroke-width="1.8"/>`,
  eye: `<path d="M2.8 12S6.2 5.8 12 5.8 21.2 12 21.2 12 17.8 18.2 12 18.2 2.8 12 2.8 12z"/><circle cx="12" cy="12" r="2.6"/>`,
  home: `<path d="M4 10.5 12 4l8 6.5V20a.8.8 0 0 1-.8.8h-4.7v-6.3H9.5v6.3H4.8a.8.8 0 0 1-.8-.8z"/>`,
  history: `<path d="M4 12a8 8 0 1 0 2.4-5.7L4 8.7"/><path d="M4 4.5v4.2h4.2M12 7.8V12l2.8 1.8"/>`,
  lock: `<rect x="5" y="10.5" width="14" height="10" rx="2.2"/><path d="M8.2 10.5V7.6a3.8 3.8 0 0 1 7.6 0v2.9"/>`,
};

export function icon(name: string, size = 16, className = ""): string {
  const body = PATHS[name] ?? "";
  return `<svg class="icon ${className}" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">${body}</svg>`;
}
