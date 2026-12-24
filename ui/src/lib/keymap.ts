// 快速面板的按鍵對應。輸入框一直保有焦點，所有按鍵都在這裡轉成動作。
import type { PasteMode } from "./types";

export type Action =
  | { type: "move"; delta: number }
  | { type: "edge"; to: "first" | "last" }
  | { type: "paste"; mode: PasteMode }
  | { type: "slot"; n: number }
  | { type: "filter"; delta: 1 | -1 }
  | { type: "escape" }
  | { type: "pin" }
  | { type: "delete" }
  | { type: "openMain" }
  | { type: "preview" }
  | { type: "menu" }
  | { type: "pinScreen" }
  | { type: "note" };

export interface KeyLike {
  key: string;
  metaKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  ctrlKey: boolean;
  isComposing?: boolean;
  keyCode?: number;
}

/** 輸入法選字中。WKWebView（Safari）按 Enter 確認選字時 isComposing 已經是 false，但 keyCode 是 229。 */
export function composing(e: KeyLike): boolean {
  return !!e.isComposing || e.keyCode === 229;
}

/** 回傳 null 表示交給輸入框（打字）。`queryEmpty`：搜尋框是空的，這時 Space 開關大預覽，有字時 Space 是打字。 */
export function keyToAction(e: KeyLike, queryEmpty = false): Action | null {
  // 中文輸入法選字中：↵、↑↓、Esc 都是給輸入法的
  if (composing(e)) return null;
  const cmd = e.metaKey || e.ctrlKey;
  switch (e.key) {
    case "ArrowDown":
      return cmd ? { type: "edge", to: "last" } : { type: "move", delta: 1 };
    case "ArrowUp":
      return cmd ? { type: "edge", to: "first" } : { type: "move", delta: -1 };
    case "PageDown":
      return { type: "move", delta: 8 };
    case "PageUp":
      return { type: "move", delta: -8 };
    case "Enter":
      return { type: "paste", mode: cmd ? "copy" : e.shiftKey ? "plain" : "paste" };
    case "Tab":
      return { type: "filter", delta: e.shiftKey ? -1 : 1 };
    case "Escape":
      return { type: "escape" };
    case "Backspace":
      return cmd ? { type: "delete" } : null;
  }
  if (e.ctrlKey && !e.metaKey) {
    // Emacs 風格的上下，和 macOS 文字框一致
    if (e.key === "n") return { type: "move", delta: 1 };
    if (e.key === "p") return { type: "move", delta: -1 };
  }
  if (cmd && /^[1-9]$/.test(e.key)) return { type: "slot", n: Number(e.key) };
  if (cmd && e.key.toLowerCase() === "p") return { type: "pin" };
  if (cmd && e.key.toLowerCase() === "o") return { type: "openMain" };
  if (cmd && e.key.toLowerCase() === "k") return { type: "menu" };
  if (cmd && e.key.toLowerCase() === "t") return { type: "pinScreen" };
  if (cmd && e.key.toLowerCase() === "y") return { type: "preview" };
  if (cmd && e.key.toLowerCase() === "e") return { type: "note" };
  if (e.key === " " && queryEmpty && !cmd && !e.altKey && !e.shiftKey) return { type: "preview" };
  return null;
}

export function clampIndex(i: number, len: number): number {
  if (len <= 0) return 0;
  return Math.min(len - 1, Math.max(0, i));
}
