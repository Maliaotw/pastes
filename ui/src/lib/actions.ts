// ⌘K 動作選單的項目。依選取的紀錄決定有哪些動作，全部可以用鍵盤完成：
// 打字篩選、↑↓ 選、↵ 執行、Esc 關閉；每一項也有自己的快捷鍵。
import type { Clip, TidyOption } from "./types";

export type ActionId =
  | "paste"
  | "plain"
  | "copy"
  | "pin"
  | "pinScreen"
  | "note"
  | "copyOcr"
  | "toggleShot"
  | "showInMain"
  | "delete"
  | `tidy:${string}`;

export interface MenuAction {
  id: ActionId;
  label: string;
  key: string;
  /** 不能用時的原因；可以用時為 null */
  disabled: string | null;
  danger?: boolean;
}

/** ⌘K 選單裡的整理動作：只列用得上的；一個都沒有時留一列灰的說明原因。
 *  tidy 是 null 表示還在向後端問（先不列）。 */
export function tidyActions(c: Clip, tidy: TidyOption[] | null): MenuAction[] {
  if (tidy === null) return [];
  if (tidy.length) return tidy.map((o) => ({ id: `tidy:${o.id}` as ActionId, label: o.label, key: "", disabled: null }));
  const why =
    c.kind === "image" ? "圖片不能整理"
    : c.kind === "file" ? "檔案不能整理"
    : c.redacted ? "遮蔽中的機密不整理"
    : "這筆內容沒有可以整理的地方";
  return [{ id: "tidy:none", label: "整理", key: "", disabled: why }];
}

/** ocrOn：設定裡文字辨識有沒有開。關著時還沒辨識的圖不會被辨識，原因要照實說。
 *  tidy：後端回來的整理動作（見 tidyActions）。 */
export function actionsFor(c: Clip | null, ocrOn = true, tidy: TidyOption[] | null = null): MenuAction[] {
  if (!c) return [];
  const img = c.kind === "image";
  const hasOcr = img && !!c.ocr;
  const ocrWhy =
    !img ? "只有圖片有這個動作"
    : c.ocr_status === null ? (ocrOn ? "還在辨識文字" : "文字辨識已在設定裡關閉")
    : c.ocr_status === "empty" ? "圖裡沒有辨識出文字"
    : c.ocr_status === "skipped" ? "這張圖沒有原圖或文字辨識已關閉"
    : c.ocr_status === "failed" ? "文字辨識失敗"
    : null;
  return [
    { id: "paste", label: "貼上", key: "↵", disabled: null },
    { id: "plain", label: "貼成純文字", key: "⇧↵", disabled: img ? "圖片沒有純文字" : null },
    { id: "copy", label: "只複製", key: "⌘↵", disabled: null },
    { id: "pin", label: c.pinned ? "取消釘選" : "釘選", key: "⌘P", disabled: null },
    { id: "pinScreen", label: "釘到螢幕", key: "⌘T", disabled: null },
    { id: "note", label: c.note ? "改備註" : "寫備註", key: "⌘E", disabled: null },
    { id: "copyOcr", label: "複製圖中文字", key: "", disabled: hasOcr ? null : ocrWhy ?? "還沒有辨識出文字" },
    { id: "toggleShot", label: c.shot ? "取消截圖標記" : "標成截圖", key: "", disabled: img ? null : "只有圖片可以標成截圖" },
    { id: "showInMain", label: "在主視窗的時間軸顯示", key: "", disabled: null },
    ...tidyActions(c, tidy),
    { id: "delete", label: "刪除", key: "⌘⌫", disabled: null, danger: true },
  ];
}

/** 用打的字篩選動作（比對名稱，不分大小寫）。 */
export function filterActions(list: MenuAction[], q: string): MenuAction[] {
  const t = q.trim().toLowerCase();
  if (!t) return list;
  return list.filter((a) => a.label.toLowerCase().includes(t));
}

/** 陣列裡把 from 位置的項目移到 to 位置（拖曳排序與 ⌥↑↓ 共用）。 */
export function moveItem<T>(arr: T[], from: number, to: number): T[] {
  const out = arr.slice();
  if (from < 0 || from >= out.length) return out;
  const clamped = Math.max(0, Math.min(out.length - 1, to));
  const [x] = out.splice(from, 1);
  out.splice(clamped, 0, x);
  return out;
}
