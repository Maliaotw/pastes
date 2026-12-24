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
  it("重點片段一行：反引號內容與來源編號", () => {
    const html = renderMarkdown("- `kubectl get pods` — 看狀態 [#3]");
    expect(html).toContain("<code>kubectl get pods</code>");
    expect(html).toContain('data-ids="3"');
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
    expect(eventToHotkey({ key: "F3", code: "F3", metaKey: false, shiftKey: false, altKey: false, ctrlKey: false })).toBe("F3");
    expect(eventToHotkey({ key: "a", code: "KeyA", metaKey: false, shiftKey: false, altKey: false, ctrlKey: false })).toBeNull();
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

// ---------- 第二期 ----------
import { actionsFor, filterActions, moveItem } from "./actions";
import { citationRate } from "./markdown";
import { contrast, cssVars } from "./contrast";
import { kindLabel, type Clip } from "./types";
// 不另外裝 @types/node：用 Node 內建的 getBuiltinModule 讀檔（測試在 repo 根目錄執行）
type NodeProc = { cwd(): string; getBuiltinModule(m: string): { readFileSync(p: string, enc: string): string } };
const proc = (globalThis as unknown as { process: NodeProc }).process;
const stylesCss = proc.getBuiltinModule("fs").readFileSync(proc.cwd() + "/ui/src/styles.css", "utf8");

const baseClip = (over: Partial<Clip> = {}): Clip => ({
  id: 1, kind: "text", title: "t", body: "t", body_truncated: false, char_count: 1, redacted: false, redact_label: null,
  source_app: null, source_bundle: null, first_seen: 0, last_seen: 0, copy_count: 1, pinned: false, pin_slot: null,
  image: null, files: [], has_rich: false, shot: false, ocr: null, ocr_redacted: false, ocr_status: null, pin_group: null,
  pin_group_name: null, ...over,
});

describe("第二期按鍵", () => {
  it("⌘K、⌘T、⌘Y、Space", () => {
    expect(keyToAction(k("k", { metaKey: true }))).toEqual({ type: "menu" });
    expect(keyToAction(k("t", { metaKey: true }))).toEqual({ type: "pinScreen" });
    expect(keyToAction(k("e", { metaKey: true }))).toEqual({ type: "note" });
    expect(keyToAction(k("e"))).toBeNull(); // 沒按 ⌘ 是打字
    // 注音／拼音按 Enter 確認選字：WKWebView 送來的 keydown 是 isComposing=false、keyCode=229，不能當成貼上
    expect(keyToAction({ ...k("Enter"), keyCode: 229 })).toBeNull();
    expect(keyToAction(k("Enter", { isComposing: true }))).toBeNull();
    expect(keyToAction(k("y", { metaKey: true }))).toEqual({ type: "preview" });
    // 搜尋框空白時 Space 開大預覽；有字時 Space 是打字
    expect(keyToAction(k(" "), true)).toEqual({ type: "preview" });
    expect(keyToAction(k(" "), false)).toBeNull();
    expect(keyToAction(k(" ", { shiftKey: true }), true)).toBeNull();
  });
});

describe("⌘K 動作選單", () => {
  it("圖片與文字的動作不同", () => {
    const text = actionsFor(baseClip());
    expect(text.find((a) => a.id === "pinScreen")?.disabled).toBeNull(); // 第三期起文字也能釘（卡片）
    expect(text.find((a) => a.id === "copyOcr")?.disabled).toBeTruthy();
    expect(text.find((a) => a.id === "plain")?.disabled).toBeNull();
    const img = actionsFor(baseClip({ kind: "image", ocr: "錯誤訊息", ocr_status: "done", shot: true }));
    expect(img.find((a) => a.id === "pinScreen")?.disabled).toBeNull();
    expect(img.find((a) => a.id === "copyOcr")?.disabled).toBeNull();
    expect(img.find((a) => a.id === "toggleShot")?.label).toBe("取消截圖標記");
    expect(actionsFor(baseClip({ kind: "image", ocr_status: null })).find((a) => a.id === "copyOcr")?.disabled).toBe("還在辨識文字");
    expect(actionsFor(baseClip({ kind: "image", ocr_status: null }), false).find((a) => a.id === "copyOcr")?.disabled).toBe("文字辨識已在設定裡關閉");
    expect(actionsFor(null)).toEqual([]);
    // 規格要的八個動作都在
    const ids = img.map((a) => a.id);
    for (const id of ["paste", "plain", "copy", "pin", "pinScreen", "copyOcr", "showInMain", "delete"]) expect(ids).toContain(id);
  });
  it("整理：只列用得上的，沒有時留一列灰的說原因，還在問時不列", () => {
    const opts = [{ id: "json_pretty", label: "整理：JSON 排版" }, { id: "join", label: "整理：合併成一行" }];
    const list = actionsFor(baseClip(), true, opts);
    expect(filterActions(list, "整理").map((a) => a.id)).toEqual(["tidy:json_pretty", "tidy:join"]);
    expect(list[list.length - 1].id).toBe("delete"); // 刪除仍在最後
    expect(actionsFor(baseClip(), true, null).some((a) => a.id.startsWith("tidy:"))).toBe(false);
    expect(actionsFor(baseClip(), true, []).find((a) => a.id === "tidy:none")?.disabled).toBe("這筆內容沒有可以整理的地方");
    expect(actionsFor(baseClip({ kind: "image" }), true, []).find((a) => a.id === "tidy:none")?.disabled).toBe("圖片不能整理");
    expect(actionsFor(baseClip({ redacted: true }), true, []).find((a) => a.id === "tidy:none")?.disabled).toBe("遮蔽中的機密不整理");
  });
  it("寫備註：有備註時改成「改備註」", () => {
    expect(actionsFor(baseClip()).find((a) => a.id === "note")).toMatchObject({ label: "寫備註", key: "⌘E", disabled: null });
    expect(actionsFor(baseClip({ note: "部署用" })).find((a) => a.id === "note")?.label).toBe("改備註");
    expect(filterActions(actionsFor(baseClip()), "備註").map((a) => a.id)).toEqual(["note"]);
  });
    it("打字篩選", () => {
    const all = actionsFor(baseClip({ kind: "image" }));
    expect(filterActions(all, "釘").map((a) => a.id)).toEqual(["pin", "pinScreen"]);
    expect(filterActions(all, "  ").length).toBe(all.length);
  });
  it("移動排序", () => {
    expect(moveItem([1, 2, 3, 4], 0, 2)).toEqual([2, 3, 1, 4]);
    expect(moveItem([1, 2, 3], 2, 0)).toEqual([3, 1, 2]);
    expect(moveItem([1, 2, 3], 1, 9)).toEqual([1, 3, 2]);
    expect(moveItem([1, 2], 5, 0)).toEqual([1, 2]);
  });
});

describe("日報來源編號命中率", () => {
  it("只算今天做了什麼與重要片段", () => {
    const md = "# x\n\n## 今天做了什麼\n- 重啟服務 [#1]\n- 查訂單 [#5][#7]\n- 開會\n## 重要片段\n- SQL [#5]\n## 待辦或未完成\n- 明天對欄位\n";
    expect(citationRate(md)).toEqual({ cited: 3, total: 4 });
    expect(citationRate("## 重要片段\n- 無\n")).toEqual({ cited: 0, total: 0 });
  });
  it("和每日總結腳本跑同一份例子（rules/citation_cases.json）", () => {
    const file = proc.getBuiltinModule("fs").readFileSync(proc.cwd() + "/rules/citation_cases.json", "utf8");
    const { cases } = JSON.parse(file) as { cases: { name: string; md: string; cited: number; total: number }[] };
    expect(cases.length).toBeGreaterThan(5);
    for (const c of cases) expect([c.name, citationRate(c.md)]).toEqual([c.name, { cited: c.cited, total: c.total }]);
  });
});

describe("可存取性：文字對比", () => {
  it("styles.css 的文字顏色在淺色與深色模式都至少 4.5:1", () => {
    const { light, dark } = cssVars(stylesCss);
    const pairs: [string, string][] = [
      ["--fg", "--bg"], ["--fg-2", "--bg"], ["--fg-3", "--bg"], ["--fg-3", "--bg-soft"], ["--fg-3", "--bg-muted"],
      ["--accent-text", "--bg"], ["--accent-text", "--accent-soft"], ["--accent-fg", "--accent"],
      ["--warn-fg", "--warn-bg"], ["--danger", "--bg"],
      ["--k-text-fg", "--k-text"], ["--k-code-fg", "--k-code"], ["--k-link-fg", "--k-link"], ["--k-image-fg", "--k-image"],
      ["--k-file-fg", "--k-file"], ["--k-color-fg", "--k-color"], ["--k-shot-fg", "--k-shot"],
    ];
    const bad: string[] = [];
    for (const [mode, vars] of [["淺色", light], ["深色", dark]] as const) {
      for (const [fg, bg] of pairs) {
        if (!vars[fg] || !vars[bg]) {
          bad.push(`${mode} 少了 ${fg} 或 ${bg}`);
          continue;
        }
        const r = contrast(vars[fg], vars[bg]);
        if (r < 4.5) bad.push(`${mode} ${fg} on ${bg} = ${r.toFixed(2)}`);
      }
    }
    expect(bad).toEqual([]);
  });
  it("截圖的類型名稱", () => {
    expect(kindLabel({ kind: "image", shot: true })).toBe("截圖");
    expect(kindLabel({ kind: "image", shot: false })).toBe("圖片");
    expect(kindLabel({ kind: "code" })).toBe("程式碼");
  });
});
