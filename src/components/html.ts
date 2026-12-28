//! 共享 HTML/CSS 转义辅助（避免各页面重复实现）。
//! 仅用于静态模板插值；用户输入默认走 textContent/DOM API。

/** HTML 转义：& < > " '。 */
export function escapeHtml(value: string): string {
  return value.replace(/[&<>"']/g, (char) =>
    ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[char] ?? char,
  );
}

/** 属性值转义（与文本转义相同；保留独立名称便于阅读）。 */
export function escapeAttr(value: string): string {
  return escapeHtml(value);
}

/** CSS 属性选择器值转义（仅处理引号与反斜杠）。 */
export function cssEscape(value: string): string {
  return value.replace(/["\\]/g, "\\$&");
}
