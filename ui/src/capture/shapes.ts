// 標註：矩形、箭頭、文字、馬賽克。座標是螢幕的邏輯像素；畫面預覽與輸出圖片用同一套畫法，
// 輸出時把畫布縮放成截圖的像素大小即可。

export type Tool = "rect" | "arrow" | "text" | "mosaic";

export type Shape =
  | { kind: "rect"; x: number; y: number; w: number; h: number; color: string; width: number }
  | { kind: "arrow"; x1: number; y1: number; x2: number; y2: number; color: string; width: number }
  | { kind: "text"; x: number; y: number; text: string; color: string; size: number }
  | { kind: "mosaic"; x: number; y: number; w: number; h: number; block: number };

export const COLORS = ["#EF4444", "#F59E0B", "#22C55E", "#3B82F6", "#111827", "#FFFFFF"];
export const WIDTHS = [2, 4, 6];
/** 文字大小跟著粗細走：細、中、粗。 */
export const textSize = (width: number) => (width <= 2 ? 16 : width <= 4 ? 22 : 30);

/** 從原始截圖取色用：screen 是整張截圖的畫布，scale＝截圖像素 ÷ 邏輯像素。 */
export interface Source {
  ctx: CanvasRenderingContext2D;
  scale: number;
}

export function normRect<T extends { x: number; y: number; w: number; h: number }>(s: T): T {
  return { ...s, x: Math.min(s.x, s.x + s.w), y: Math.min(s.y, s.y + s.h), w: Math.abs(s.w), h: Math.abs(s.h) };
}

/** 馬賽克：每格塗成原圖那一格的平均色（只取一點的話，規律的圖案或細字可能還看得出來）。 */
function drawMosaic(ctx: CanvasRenderingContext2D, m: Extract<Shape, { kind: "mosaic" }>, src: Source) {
  const r = normRect(m);
  if (r.w < 1 || r.h < 1) return;
  const k = src.scale;
  const px = { x: Math.round(r.x * k), y: Math.round(r.y * k), w: Math.max(1, Math.round(r.w * k)), h: Math.max(1, Math.round(r.h * k)) };
  let data: ImageData;
  try {
    data = src.ctx.getImageData(px.x, px.y, px.w, px.h);
  } catch {
    return;
  }
  const b = m.block;
  for (let y = 0; y < r.h; y += b) {
    for (let x = 0; x < r.w; x += b) {
      const cw = Math.min(b, r.w - x), ch = Math.min(b, r.h - y);
      ctx.fillStyle = blockAverage(data.data, px.w, px.h, Math.floor(x * k), Math.floor(y * k), Math.ceil((x + cw) * k), Math.ceil((y + ch) * k));
      // 多畫一點點，避免縮放後格子之間有細縫
      ctx.fillRect(r.x + x, r.y + y, cw + 0.5, ch + 0.5);
    }
  }
}

/** RGBA 像素陣列裡 [x0,x1)×[y0,y1) 的平均色（超出範圍的部分不算）。 */
export function blockAverage(d: Uint8ClampedArray | number[], w: number, h: number, x0: number, y0: number, x1: number, y1: number): string {
  let r = 0, g = 0, bl = 0, n = 0;
  for (let y = Math.max(0, y0); y < Math.min(h, y1); y++) {
    for (let x = Math.max(0, x0); x < Math.min(w, x1); x++) {
      const i = (y * w + x) * 4;
      r += d[i]; g += d[i + 1]; bl += d[i + 2]; n++;
    }
  }
  if (!n) return "rgb(0,0,0)";
  return `rgb(${Math.round(r / n)},${Math.round(g / n)},${Math.round(bl / n)})`;
}

export function drawShape(ctx: CanvasRenderingContext2D, s: Shape, src: Source) {
  ctx.save();
  if (s.kind === "mosaic") {
    drawMosaic(ctx, s, src);
  } else if (s.kind === "rect") {
    const r = normRect(s);
    ctx.strokeStyle = s.color;
    ctx.lineWidth = s.width;
    ctx.lineJoin = "round";
    ctx.strokeRect(r.x, r.y, r.w, r.h);
  } else if (s.kind === "arrow") {
    const { x1, y1, x2, y2 } = s;
    const len = Math.hypot(x2 - x1, y2 - y1);
    if (len >= 2) {
      const head = Math.min(len * 0.6, 8 + s.width * 3);
      const ang = Math.atan2(y2 - y1, x2 - x1);
      const bx = x2 - Math.cos(ang) * head * 0.8, by = y2 - Math.sin(ang) * head * 0.8;
      ctx.strokeStyle = ctx.fillStyle = s.color;
      ctx.lineWidth = s.width;
      ctx.lineCap = "round";
      ctx.beginPath();
      ctx.moveTo(x1, y1);
      ctx.lineTo(bx, by);
      ctx.stroke();
      ctx.beginPath();
      ctx.moveTo(x2, y2);
      ctx.lineTo(x2 - Math.cos(ang - 0.45) * head, y2 - Math.sin(ang - 0.45) * head);
      ctx.lineTo(x2 - Math.cos(ang + 0.45) * head, y2 - Math.sin(ang + 0.45) * head);
      ctx.closePath();
      ctx.fill();
    }
  } else {
    ctx.fillStyle = s.color;
    ctx.font = `600 ${s.size}px -apple-system, "PingFang TC", sans-serif`;
    ctx.textBaseline = "top";
    // 淺色字加深色外框、深色字加淺色外框，放在任何背景上都看得清楚
    const light = s.color === "#FFFFFF" || s.color === "#F59E0B";
    ctx.strokeStyle = light ? "rgba(0,0,0,0.55)" : "rgba(255,255,255,0.7)";
    ctx.lineWidth = Math.max(2, s.size / 8);
    ctx.lineJoin = "round";
    s.text.split("\n").forEach((line, i) => {
      ctx.strokeText(line, s.x, s.y + i * s.size * 1.25);
      ctx.fillText(line, s.x, s.y + i * s.size * 1.25);
    });
  }
  ctx.restore();
}

/** 這個標註有沒有大小（太小的當成誤點，不留）。 */
export function meaningful(s: Shape): boolean {
  if (s.kind === "text") return s.text.trim().length > 0;
  if (s.kind === "arrow") return Math.hypot(s.x2 - s.x1, s.y2 - s.y1) >= 4;
  return Math.abs(s.w) >= 3 && Math.abs(s.h) >= 3;
}
