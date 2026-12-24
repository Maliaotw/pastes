import { describe, expect, it } from "vitest";
import { clampRect, fromPoints, hex, hitHandle, resize, toPixels, toolbarPos, windowAt } from "./geom";
import { blockAverage, meaningful } from "./shapes";

describe("框選幾何", () => {
  it("往任何方向拖都框得出來", () => {
    expect(fromPoints(100, 80, 20, 10)).toEqual({ x: 20, y: 10, w: 80, h: 70 });
  });
  it("不超出螢幕", () => {
    expect(clampRect({ x: -10, y: 5, w: 50, h: 2000 }, 800, 600)).toEqual({ x: 0, y: 0, w: 50, h: 600 });
    expect(clampRect({ x: 790, y: 590, w: 50, h: 50 }, 800, 600)).toEqual({ x: 750, y: 550, w: 50, h: 50 });
  });
  it("拉把手調整大小，拉過頭會翻面", () => {
    const r = { x: 100, y: 100, w: 200, h: 100 };
    expect(resize(r, "se", 10, 20)).toEqual({ x: 100, y: 100, w: 210, h: 120 });
    expect(resize(r, "w", -30, 0)).toEqual({ x: 70, y: 100, w: 230, h: 100 });
    expect(resize(r, "e", -250, 0)).toEqual({ x: 50, y: 100, w: 50, h: 100 });
  });
  it("找得到游標下的把手", () => {
    const r = { x: 100, y: 100, w: 200, h: 100 };
    expect(hitHandle(r, 100, 100)).toBe("nw");
    expect(hitHandle(r, 200, 200)).toBe("s");
    expect(hitHandle(r, 302, 150)).toBe("e");
    expect(hitHandle(r, 200, 150)).toBeNull();
  });
  it("游標下最前面的視窗", () => {
    const wins = [[50, 50, 100, 100], [0, 0, 400, 300]];
    expect(windowAt(wins, 60, 60)).toEqual({ x: 50, y: 50, w: 100, h: 100 });
    expect(windowAt(wins, 300, 200)).toEqual({ x: 0, y: 0, w: 400, h: 300 });
    expect(windowAt(wins, 500, 500)).toBeNull();
  });
  it("Retina：邏輯像素換成截圖像素", () => {
    expect(toPixels({ x: 10.2, y: 20, w: 100, h: 50.4 }, 2, 2880, 1800)).toEqual({ x: 20, y: 40, w: 200, h: 101 });
    expect(toPixels({ x: 1430, y: 890, w: 100, h: 100 }, 2, 2880, 1800)).toEqual({ x: 2860, y: 1780, w: 20, h: 20 });
  });
  it("色碼", () => {
    expect(hex(37, 99, 235)).toBe("#2563EB");
  });
  it("工具列放在下面、放不下改上面、都放不下放裡面", () => {
    expect(toolbarPos({ x: 100, y: 100, w: 300, h: 100 }, 1000, 800, 200, 40)).toEqual({ x: 200, y: 208 });
    expect(toolbarPos({ x: 100, y: 500, w: 300, h: 280 }, 1000, 800, 200, 40)).toEqual({ x: 200, y: 452 });
    expect(toolbarPos({ x: 0, y: 0, w: 1000, h: 800 }, 1000, 800, 200, 40)).toEqual({ x: 796, y: 752 });
  });
  it("太小的標註當成誤點", () => {
    expect(meaningful({ kind: "rect", x: 0, y: 0, w: 2, h: 40, color: "#000", width: 2 })).toBe(false);
    expect(meaningful({ kind: "arrow", x1: 0, y1: 0, x2: 10, y2: 0, color: "#000", width: 2 })).toBe(true);
    expect(meaningful({ kind: "text", x: 0, y: 0, text: "  ", color: "#000", size: 16 })).toBe(false);
  });
});

describe("馬賽克平均色", () => {
  // 2×2：黑、白、白、黑 → 平均是灰
  const px = [0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255];
  it("整格平均", () => expect(blockAverage(px, 2, 2, 0, 0, 2, 2)).toBe("rgb(128,128,128)"));
  it("超出圖片的部分不算", () => expect(blockAverage(px, 2, 2, 1, 1, 5, 5)).toBe("rgb(0,0,0)"));
  it("一格", () => expect(blockAverage(px, 2, 2, 1, 0, 2, 1)).toBe("rgb(255,255,255)"));
});
