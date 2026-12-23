import { describe, expect, it } from "vitest";
import { keyToAction, clampIndex } from "./keymap";
import { renderMarkdown, citations, escapeHtml } from "./markdown";
import { highlight, searchTerms } from "./highlight";
import { relTime, hotkeyLabel, eventToHotkey, shiftDate, pauseText, bytes } from "./format";

const k = (key: string, mods: Partial<{ metaKey: boolean; shiftKey: boolean; altKey: boolean; ctrlKey: boolean; isComposing: boolean }> = {}) => ({
  key, metaKey: false, shiftKey: false, altKey: false, ctrlKey: false, ...mods,
});

describe("keymap", () => {
  it("規格裡的快捷鍵", () => {
    expect(keyToAction(k("Enter"))).toEqual({ type: "paste", mode: "paste" });
    expect(keyToAction(k("Enter", { shiftKey: true }))).toEqual({ type: "paste", mode: "plain" });
    expect(keyToAction(k("Enter", { metaKey: true }))).toEqual({ type: "paste", mode: "copy" });
    expect(keyToAction(k("ArrowDown"))).toEqual({ type: "move", delta: 1 });
    expect(keyToAction(k("ArrowUp"))).toEqual({ type: "move", delta: -1 });
    expect(keyToAction(k("Tab"))).toEqual({ type: "filter", delta: 1 });
    expect(keyToAction(k("Tab", { shiftKey: true }))).toEqual({ type: "filter", delta: -1 });
    expect(keyToAction(k("Escape"))).toEqual({ type: "escape" });
    expect(keyToAction(k("3", { metaKey: true }))).toEqual({ type: "slot", n: 3 });
    expect(keyToAction(k("p", { metaKey: true }))).toEqual({ type: "pin" });
    expect(keyToAction(k("Backspace", { metaKey: true }))).toEqual({ type: "delete" });
    expect(keyToAction(k("o", { metaKey: true }))).toEqual({ type: "openMain" });
  });
  it("一般打字交給輸入框", () => {
    expect(keyToAction(k("a"))).toBeNull();
    expect(keyToAction(k("Backspace"))).toBeNull();
    expect(keyToAction(k("1"))).toBeNull();
    expect(keyToAction(k("0", { metaKey: true }))).toBeNull();
  });
  it("輸入法選字中不搶按鍵", () => {
    expect(keyToAction(k("Enter", { isComposing: true }))).toBeNull();
    expect(keyToAction(k("Escape", { isComposing: true }))).toBeNull();
  });
  it("clamp", () => {
    expect(clampIndex(5, 3)).toBe(2);
    expect(clampIndex(-1, 3)).toBe(0);
    expect(clampIndex(2, 0)).toBe(0);
  });
});

describe("markdown", () => {
  it("跳脫 HTML，不執行內容", () => {
    const html = renderMarkdown("- <img src=x onerror=alert(1)> **粗** `code`");
    expect(html).not.toContain("<img");
    expect(html).toContain("&lt;img");
    expect(html).toContain("<strong>粗</strong>");
    expect(html).toContain("<code>code</code>");
  });
  it("來源編號變按鈕", () => {
    expect(citations("查訂單 [#5][#7], 另見 [#2, #9]")).toEqual([5, 7, 2, 9]);
    const html = renderMarkdown("- 查訂單 [#5][#7][#2]");
    expect(html).toContain('data-ids="5,7,2"');
    expect(html).toContain(">3 筆<");
    const one = renderMarkdown("- 重啟服務 [#1]");
    expect(one).toContain('data-ids="1"');
  });
  it("結構", () => {
    const html = renderMarkdown("# 標題\n\n> 引言\n\n## 今天做了什麼\n- a\n- b\n\n1. x\n2. y\n\n```\n<b>\n```\n段落");
    expect(html).toContain("<h2>標題</h2>");
    expect(html).toContain("<blockquote>引言</blockquote>");
    expect(html).toMatch(/<ul>\n<li>a<\/li>\n<li>b<\/li>\n<\/ul>/);
    expect(html).toContain("<ol>");
    expect(html).toContain("<pre><code>&lt;b&gt;</code></pre>");
    expect(html).toContain("<p>段落</p>");
    expect(escapeHtml(`"'`)).toBe("&quot;&#39;");
  });
  it("缺編號的段落照常顯示", () => {
    expect(renderMarkdown("- 沒有編號的一點")).toContain("<li>沒有編號的一點</li>");
  });
});

describe("highlight", () => {
  it("標出搜尋字，不分大小寫", () => {
    expect(searchTerms("app:chrome Kube type:code 錯誤")).toEqual(["kube", "錯誤"]);
    const segs = highlight("kubectl get pods", ["kube"]);
    expect(segs).toEqual([{ text: "kube", hit: true }, { text: "ctl get pods", hit: false }]);
    expect(highlight("匯出報表與報表", ["報表"]).filter((s) => s.hit).length).toBe(2);
    expect(highlight("abc", [])).toEqual([{ text: "abc", hit: false }]);
  });
});

describe("format", () => {
  const now = new Date(2026, 11, 23, 15, 0, 0).getTime();
  it("相對時間", () => {
    expect(relTime(now - 10_000, now)).toBe("剛剛");
    expect(relTime(now - 3 * 60_000, now)).toBe("3 分鐘前");
    expect(relTime(now - 2 * 3_600_000, now)).toBe("2 小時前");
    expect(relTime(new Date(2026, 11, 22, 18, 2).getTime(), now)).toBe("昨天 18:02");
    expect(relTime(new Date(2026, 11, 20, 14, 5).getTime(), now)).toBe("12/20 14:05");
    expect(relTime(new Date(2025, 11, 20, 14, 5).getTime(), now)).toBe("2025/12/20");
  });
  it("快捷鍵", () => {
    expect(hotkeyLabel("Shift+CommandOrControl+V")).toBe("⇧⌘V");
    expect(hotkeyLabel("Alt+Shift+KeyC")).toBe("⌥⇧C");
    expect(eventToHotkey({ key: "V", code: "KeyV", metaKey: true, shiftKey: true, altKey: false, ctrlKey: false })).toBe("Shift+CommandOrControl+V");
    expect(eventToHotkey({ key: "Shift", code: "ShiftLeft", metaKey: false, shiftKey: true, altKey: false, ctrlKey: false })).toBeNull();
    expect(eventToHotkey({ key: "v", code: "KeyV", metaKey: false, shiftKey: false, altKey: false, ctrlKey: false })).toBeNull();
  });
  it("其他", () => {
    expect(shiftDate("2026-12-01", -1)).toBe("2026-11-30");
    expect(shiftDate("2026-12-31", 1)).toBe("2027-01-01");
    expect(pauseText(now + 24 * 60_000, false, now)).toBe("已暫停記錄，剩 24 分鐘");
    expect(pauseText(null, true, now)).toBe("已暫停記錄，直到手動恢復");
    expect(bytes(312_000)).toBe("305 KB");
  });
});
