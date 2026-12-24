// 框選層的幾何計算（純函式，有單元測試）。座標都是這個螢幕的邏輯像素（左上角原點）。

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export type Handle = "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";

/** 兩點框出的矩形（往任何方向拖都可以）。 */
export function fromPoints(ax: number, ay: number, bx: number, by: number): Rect {
  return { x: Math.min(ax, bx), y: Math.min(ay, by), w: Math.abs(bx - ax), h: Math.abs(by - ay) };
}

/** 限制在螢幕範圍內，寬高至少 1。 */
export function clampRect(r: Rect, W: number, H: number): Rect {
  const w = Math.max(1, Math.min(r.w, W));
  const h = Math.max(1, Math.min(r.h, H));
  const x = Math.max(0, Math.min(r.x, W - w));
  const y = Math.max(0, Math.min(r.y, H - h));
  return { x, y, w, h };
}

/** 拖曳某個把手 dx、dy 之後的矩形。拉過頭時翻面（和一般繪圖軟體一樣）。 */
export function resize(r: Rect, h: Handle, dx: number, dy: number): Rect {
  let l = r.x, t = r.y, rr = r.x + r.w, b = r.y + r.h;
  if (h.includes("w")) l += dx;
  if (h.includes("e")) rr += dx;
  if (h.includes("n")) t += dy;
  if (h.includes("s")) b += dy;
  return fromPoints(l, t, rr, b);
}

/** 游標在哪個把手上（把手是邊角與四邊中點、邊長 size 的正方形）。 */
export function hitHandle(r: Rect, px: number, py: number, size = 10): Handle | null {
  const xs = { w: r.x, c: r.x + r.w / 2, e: r.x + r.w };
  const ys = { n: r.y, c: r.y + r.h / 2, s: r.y + r.h };
  const cands: [Handle, number, number][] = [
    ["nw", xs.w, ys.n], ["ne", xs.e, ys.n], ["sw", xs.w, ys.s], ["se", xs.e, ys.s],
    ["n", xs.c, ys.n], ["s", xs.c, ys.s], ["w", xs.w, ys.c], ["e", xs.e, ys.c],
  ];
  for (const [name, x, y] of cands) {
    if (Math.abs(px - x) <= size / 2 + 2 && Math.abs(py - y) <= size / 2 + 2) return name;
  }
  return null;
}

export function inside(r: Rect, px: number, py: number): boolean {
  return px >= r.x && px <= r.x + r.w && py >= r.y && py <= r.y + r.h;
}

/** 游標下最前面的視窗（windows 由前到後）。 */
export function windowAt(windows: number[][], px: number, py: number): Rect | null {
  for (const [x, y, w, h] of windows) {
    if (px >= x && px < x + w && py >= y && py < y + h) return { x, y, w, h };
  }
  return null;
}

/** 邏輯像素的矩形換成截圖的像素範圍（四捨五入、不超出圖片）。scale＝圖片寬 ÷ 螢幕邏輯寬。 */
export function toPixels(r: Rect, scale: number, imgW: number, imgH: number): Rect {
  const x = Math.max(0, Math.min(imgW - 1, Math.round(r.x * scale)));
  const y = Math.max(0, Math.min(imgH - 1, Math.round(r.y * scale)));
  const w = Math.max(1, Math.min(imgW - x, Math.round(r.w * scale)));
  const h = Math.max(1, Math.min(imgH - y, Math.round(r.h * scale)));
  return { x, y, w, h };
}

export function hex(r: number, g: number, b: number): string {
  return "#" + [r, g, b].map((v) => v.toString(16).padStart(2, "0")).join("").toUpperCase();
}

/** 工具列放在框選範圍下方；下面放不下就放上面；再放不下就放在範圍裡面的底部。回傳左上角。 */
export function toolbarPos(sel: Rect, W: number, H: number, tw: number, th: number, gap = 8): { x: number; y: number } {
  const x = Math.max(4, Math.min(W - tw - 4, sel.x + sel.w - tw));
  if (sel.y + sel.h + gap + th <= H) return { x, y: sel.y + sel.h + gap };
  if (sel.y - gap - th >= 0) return { x, y: sel.y - gap - th };
  return { x, y: sel.y + sel.h - th - gap };
}
