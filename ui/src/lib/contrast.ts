// 對比度計算（WCAG 2.x 的相對亮度公式），測試用來檢查 styles.css 的顏色組合都在 4.5:1 以上。

export function hexToRgb(hex: string): [number, number, number] {
  let h = hex.trim().replace("#", "");
  if (h.length === 3) h = h.split("").map((c) => c + c).join("");
  return [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)) as [number, number, number];
}

function lum([r, g, b]: [number, number, number]): number {
  const f = (c: number) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
}

export function contrast(a: string, b: string): number {
  const [x, y] = [lum(hexToRgb(a)), lum(hexToRgb(b))];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

/** 從 CSS 文字取出 :root 與深色模式的變數。 */
export function cssVars(css: string): { light: Record<string, string>; dark: Record<string, string> } {
  const grab = (block: string) => {
    const out: Record<string, string> = {};
    for (const m of block.matchAll(/(--[\w-]+)\s*:\s*(#[0-9a-fA-F]{3,6})\b/g)) out[m[1]] = m[2];
    return out;
  };
  const darkStart = css.indexOf("@media (prefers-color-scheme: dark)");
  const light = grab(css.slice(0, darkStart < 0 ? css.length : darkStart));
  const dark = { ...light, ...grab(darkStart < 0 ? "" : css.slice(darkStart, css.indexOf("\n}\n", darkStart) + 2)) };
  return { light, dark };
}
