<script lang="ts">
  // 框選截圖（Snipaste 式）：背景是剛截的整個螢幕，拖曳框範圍或點一下框游標下的視窗。
  // 框好之後可以拉把手調整、方向鍵微調（⇧ 調大小），用工具列標註（矩形、箭頭、文字、馬賽克）。
  // ↵／⌘C／雙擊 複製並記進 pastes、⌘T 釘到螢幕、⌘S 存檔、Esc 取消、右鍵 清掉框選（沒有框選時取消）、C 複製游標下的色碼。
  import { onMount, tick } from "svelte";
  import { inTauri } from "../lib/api";
  import { clampRect, fromPoints, hex, hitHandle, inside, resize, toPixels, toolbarPos, windowAt, type Handle, type Rect } from "./geom";
  import { COLORS, WIDTHS, drawShape, meaningful, textSize, type Shape, type Tool } from "./shapes";

  type Info = { index: number; x: number; y: number; width: number; height: number; scale: number; windows: number[][] };

  let info = $state<Info | null>(null);
  let err = $state("");
  let message = $state("");
  let W = $state(window.innerWidth);
  let H = $state(window.innerHeight);
  const dpr = window.devicePixelRatio || 1;

  let bgCanvas = $state<HTMLCanvasElement>();
  let annCanvas = $state<HTMLCanvasElement>();
  let loupe = $state<HTMLCanvasElement>();
  let textBox = $state<HTMLTextAreaElement>();
  // 整張截圖（原始像素），標註取色與輸出都從這裡拿
  const src = document.createElement("canvas");
  const srcCtx = src.getContext("2d", { willReadFrequently: true })!;
  let imgScale = $state(1);

  let sel = $state<Rect | null>(null);
  let hoverWin = $state<Rect | null>(null);
  let cursor = $state({ x: -1, y: -1 });
  let cursorColor = $state("#000000");
  let mode = $state<"idle" | "drag" | "move" | "resize" | "draw">("idle");
  let dragging = $state(false);
  let origin = { x: 0, y: 0 };
  let start: Rect | null = null;
  let handle: Handle | null = null;

  let tool = $state<Tool | null>(null);
  let color = $state(COLORS[0]);
  let width = $state(WIDTHS[1]);
  let shapes = $state<Shape[]>([]);
  let undone = $state<Shape[]>([]);
  let draft = $state<Shape | null>(null);
  let textEdit = $state<{ x: number; y: number; value: string } | null>(null);
  let busy = false;

  const locked = $derived(shapes.length > 0 || textEdit !== null);
  const px = $derived(sel ? toPixels(sel, imgScale, src.width || 1, src.height || 1) : null);
  let toolbar = $state<HTMLDivElement>();
  const tbPos = $derived(sel && toolbar ? toolbarPos(sel, W, H, toolbar.offsetWidth, toolbar.offsetHeight) : { x: -9999, y: -9999 });

  async function invoke<T>(cmd: string, args?: unknown, opts?: { headers: Record<string, string> }): Promise<T> {
    const core = await import("@tauri-apps/api/core");
    return core.invoke<T>(cmd, args as Record<string, unknown>, opts);
  }

  onMount(() => {
    const onResize = () => {
      W = window.innerWidth;
      H = window.innerHeight;
      paintBackground();
    };
    window.addEventListener("resize", onResize);
    window.addEventListener("keydown", onKey);
    load();
    // 框選層重複使用：每次開始時重新讀截圖；結束時清掉狀態、放掉畫布
    let unlisten: (() => void)[] = [];
    if (inTauri) {
      import("@tauri-apps/api/event").then(async ({ listen }) => {
        unlisten.push(await listen("capture-begin", () => { reset(); load(); }));
        unlisten.push(await listen("capture-end", () => { reset(); release(); }));
      });
    }
    return () => {
      unlisten.forEach((u) => u());
      window.removeEventListener("resize", onResize);
      window.removeEventListener("keydown", onKey);
    };
  });

  let bmp: ImageBitmap | null = null;

  function reset() {
    sel = null;
    hoverWin = null;
    tool = null;
    shapes = [];
    undone = [];
    draft = null;
    textEdit = null;
    message = "";
    err = "";
    mode = "idle";
    dragging = false;
    cursor = { x: -1, y: -1 };
    busy = false;
  }

  function release() {
    bmp?.close();
    bmp = null;
    src.width = src.height = 0;
    if (bgCanvas) bgCanvas.width = bgCanvas.height = 0;
    if (annCanvas) annCanvas.width = annCanvas.height = 0;
  }
  async function load() {
    W = window.innerWidth;
    H = window.innerHeight;
    try {
      if (inTauri) {
        info = await invoke<Info>("capture_info");
        const buf = await invoke<ArrayBuffer>("capture_image");
        bmp = await createImageBitmap(new Blob([buf], { type: "image/png" }));
      } else {
        // 用瀏覽器開（npm run dev）時畫一張示範背景；?bg=圖片網址 可以換成真的畫面（看操作體驗、拍說明圖用）
        const bg = new URLSearchParams(location.search).get("bg");
        const c = document.createElement("canvas");
        c.width = W * 2;
        c.height = H * 2;
        const g = c.getContext("2d")!;
        const grad = g.createLinearGradient(0, 0, c.width, c.height);
        grad.addColorStop(0, "#1e3a8a");
        grad.addColorStop(1, "#be185d");
        g.fillStyle = grad;
        g.fillRect(0, 0, c.width, c.height);
        g.fillStyle = "#fff";
        g.fillRect(200, 200, 700, 400);
        if (bg) {
          const im = new Image();
          im.src = bg;
          await im.decode();
          g.drawImage(im, 0, 0, c.width, c.height);
        }
        bmp = await createImageBitmap(c);
        info = { index: 0, x: 0, y: 0, width: W, height: H, scale: 2, windows: [[100, 100, 350, 200]] };
      }
      src.width = bmp.width;
      src.height = bmp.height;
      srcCtx.drawImage(bmp, 0, 0);
      imgScale = bmp.width / (info.width || W);
      await tick();
      paintBackground();
      if (inTauri) await invoke("capture_show");
    } catch (e) {
      err = String(e);
      if (inTauri) await invoke("capture_show").catch(() => {});
    }
  }

  function paintBackground() {
    if (!bgCanvas || !bmp) return;
    bgCanvas.width = Math.round(W * dpr);
    bgCanvas.height = Math.round(H * dpr);
    const g = bgCanvas.getContext("2d")!;
    g.imageSmoothingQuality = "high";
    g.drawImage(bmp, 0, 0, bgCanvas.width, bgCanvas.height);
    paintAnnotations();
  }

  // 標註畫在一張蓋滿螢幕的透明畫布上，只畫在框選範圍裡
  function paintAnnotations() {
    if (!annCanvas) return;
    annCanvas.width = Math.round(W * dpr);
    annCanvas.height = Math.round(H * dpr);
    const g = annCanvas.getContext("2d")!;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, W, H);
    if (!sel) return;
    g.save();
    g.beginPath();
    g.rect(sel.x, sel.y, sel.w, sel.h);
    g.clip();
    for (const s of shapes) drawShape(g, s, { ctx: srcCtx, scale: imgScale });
    if (draft) drawShape(g, draft, { ctx: srcCtx, scale: imgScale });
    g.restore();
  }
  $effect(() => {
    // 依賴：框選範圍、標註、草稿
    void [sel, shapes.length, draft, W, H];
    paintAnnotations();
  });

  // 放大鏡：游標附近 15×15 個原始像素放大 8 倍，中間十字線
  $effect(() => {
    void [cursor.x, cursor.y];
    if (!loupe || cursor.x < 0) return;
    const g = loupe.getContext("2d")!;
    const n = 15, z = 8;
    loupe.width = n * z * dpr;
    loupe.height = n * z * dpr;
    g.imageSmoothingEnabled = false;
    const cx = Math.floor(cursor.x * imgScale), cy = Math.floor(cursor.y * imgScale);
    g.fillStyle = "#000";
    g.fillRect(0, 0, loupe.width, loupe.height);
    g.drawImage(src, cx - (n >> 1), cy - (n >> 1), n, n, 0, 0, loupe.width, loupe.height);
    g.strokeStyle = "rgba(59,130,246,0.9)";
    g.lineWidth = dpr;
    const c0 = (n >> 1) * z * dpr;
    g.strokeRect(c0 + 0.5, c0 + 0.5, z * dpr - 1, z * dpr - 1);
    try {
      const d = srcCtx.getImageData(Math.min(src.width - 1, Math.max(0, cx)), Math.min(src.height - 1, Math.max(0, cy)), 1, 1).data;
      cursorColor = hex(d[0], d[1], d[2]);
    } catch {
      /* 還沒載入 */
    }
  });

  const showLoupe = $derived(cursor.x >= 0 && !tool && !textEdit && (!sel || dragging) && !err);
  const loupePos = $derived({
    x: cursor.x + 20 + 140 > W ? cursor.x - 20 - 140 : cursor.x + 20,
    y: cursor.y + 20 + 170 > H ? cursor.y - 20 - 170 : cursor.y + 20,
  });

  function point(e: PointerEvent | MouseEvent) {
    return { x: Math.max(0, Math.min(W, e.clientX)), y: Math.max(0, Math.min(H, e.clientY)) };
  }

  function onDown(e: PointerEvent) {
    if (e.button !== 0 || busy) return;
    const p = point(e);
    if (textEdit) {
      commitText();
      return;
    }
    try {
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    } catch {
      /* 程式送的事件沒有真的指標 */
    }
    origin = p;
    if (sel && tool && inside(sel, p.x, p.y)) {
      mode = "draw";
      if (tool === "text") {
        mode = "idle";
        textEdit = { x: p.x, y: p.y, value: "" };
        tick().then(() => textBox?.focus());
      } else if (tool === "arrow") {
        draft = { kind: "arrow", x1: p.x, y1: p.y, x2: p.x, y2: p.y, color, width };
      } else if (tool === "rect") {
        draft = { kind: "rect", x: p.x, y: p.y, w: 0, h: 0, color, width };
      } else {
        draft = { kind: "mosaic", x: p.x, y: p.y, w: 0, h: 0, block: width * 3 + 4 };
      }
      return;
    }
    if (sel && !locked && (handle = hitHandle(sel, p.x, p.y))) {
      mode = "resize";
      start = sel;
      return;
    }
    if (sel && !locked && inside(sel, p.x, p.y)) {
      mode = "move";
      start = sel;
      return;
    }
    if (locked) return;
    mode = "drag";
    dragging = false;
  }

  function onMove(e: PointerEvent) {
    const p = point(e);
    cursor = p;
    hoverWin = !sel && mode === "idle" && info ? windowAt(info.windows, p.x, p.y) : null;
    const dx = p.x - origin.x, dy = p.y - origin.y;
    if (mode === "drag") {
      if (!dragging && Math.abs(dx) + Math.abs(dy) < 4) return;
      dragging = true;
      sel = clampRect(fromPoints(origin.x, origin.y, p.x, p.y), W, H);
    } else if (mode === "move" && start) {
      sel = clampRect({ ...start, x: start.x + dx, y: start.y + dy }, W, H);
    } else if (mode === "resize" && start && handle) {
      sel = clampRect(resize(start, handle, dx, dy), W, H);
    } else if (mode === "draw" && draft && sel) {
      const q = { x: Math.max(sel.x, Math.min(sel.x + sel.w, p.x)), y: Math.max(sel.y, Math.min(sel.y + sel.h, p.y)) };
      if (draft.kind === "arrow") draft = { ...draft, x2: q.x, y2: q.y };
      else if (draft.kind === "rect" || draft.kind === "mosaic") draft = { ...draft, w: q.x - draft.x, h: q.y - draft.y };
    }
  }

  function onUp(e: PointerEvent) {
    const p = point(e);
    if (mode === "drag" && !dragging) {
      // 沒有拖曳只是點一下：框游標下的視窗
      const win = info ? windowAt(info.windows, p.x, p.y) : null;
      if (win) sel = clampRect(win, W, H);
      hoverWin = null;
    }
    if (mode === "draw" && draft) {
      if (meaningful(draft)) {
        shapes = [...shapes, draft];
        undone = [];
      }
      draft = null;
    }
    mode = "idle";
    dragging = false;
  }

  function onContext(e: MouseEvent) {
    e.preventDefault();
    if (textEdit) textEdit = null;
    else if (tool) tool = null;
    else if (sel) {
      sel = null;
      shapes = [];
      undone = [];
    } else cancel();
  }

  function commitText() {
    if (!textEdit) return;
    const t = textEdit.value;
    if (t.trim()) {
      shapes = [...shapes, { kind: "text", x: textEdit.x, y: textEdit.y, text: t, color, size: textSize(width) }];
      undone = [];
    }
    textEdit = null;
  }

  function undo() {
    if (!shapes.length) return;
    undone = [...undone, shapes[shapes.length - 1]];
    shapes = shapes.slice(0, -1);
  }
  function redo() {
    if (!undone.length) return;
    shapes = [...shapes, undone[undone.length - 1]];
    undone = undone.slice(0, -1);
  }

  async function cancel() {
    if (inTauri) await invoke("capture_cancel").catch(() => {});
    else message = "（示範）已取消";
  }

  /** 把框選範圍（含標註）輸出成截圖原始解析度的 PNG。 */
  async function render(): Promise<Uint8Array | null> {
    if (!sel || !px) return null;
    const c = document.createElement("canvas");
    c.width = px.w;
    c.height = px.h;
    const g = c.getContext("2d")!;
    g.drawImage(src, px.x, px.y, px.w, px.h, 0, 0, px.w, px.h);
    g.setTransform(imgScale, 0, 0, imgScale, -px.x, -px.y);
    for (const s of shapes) drawShape(g, s, { ctx: srcCtx, scale: imgScale });
    const blob = await new Promise<Blob | null>((r) => c.toBlob(r, "image/png"));
    return blob ? new Uint8Array(await blob.arrayBuffer()) : null;
  }

  async function finish(action: "copy" | "pin" | "save") {
    if (!sel || busy) return;
    commitText();
    busy = true;
    try {
      const png = await render();
      if (!png) throw new Error("輸出圖片失敗");
      if (inTauri) message = await invoke<string>("capture_finish", png, { headers: { "x-action": action } });
      else message = `（示範）${action} ${px?.w}×${px?.h}`;
    } catch (e) {
      err = String(e);
    } finally {
      busy = false;
    }
  }

  async function copyColor() {
    if (inTauri) await invoke("capture_copy_text", { text: cursorColor }).catch((e) => (err = String(e)));
    else message = `（示範）已複製 ${cursorColor}`;
  }

  function onKey(e: KeyboardEvent) {
    if (textEdit) return; // 文字框自己處理
    const meta = e.metaKey || e.ctrlKey;
    const k = e.key.toLowerCase();
    if (e.key === "Escape") {
      e.preventDefault();
      cancel();
    } else if ((e.key === "Enter" || (meta && k === "c")) && sel) {
      e.preventDefault();
      finish("copy");
    } else if (meta && k === "t" && sel) {
      e.preventDefault();
      finish("pin");
    } else if (meta && k === "s" && sel) {
      e.preventDefault();
      finish("save");
    } else if (meta && k === "z") {
      e.preventDefault();
      if (e.shiftKey) redo();
      else undo();
    } else if (!meta && k === "c") {
      e.preventDefault();
      copyColor();
    } else if (sel && !locked && e.key.startsWith("Arrow")) {
      e.preventDefault();
      const d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key] ?? [0, 0];
      sel = clampRect(e.shiftKey ? { ...sel, w: sel.w + d[0], h: sel.h + d[1] } : { ...sel, x: sel.x + d[0], y: sel.y + d[1] }, W, H);
    } else if (sel && !meta && "ramt".includes(k) && k.length === 1) {
      tool = ({ r: "rect", a: "arrow", m: "mosaic", t: "text" } as const)[k as "r" | "a" | "m" | "t"];
    }
  }

  function onTextKey(e: KeyboardEvent) {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      commitText();
    } else if (e.key === "Escape") {
      e.preventDefault();
      textEdit = null;
    }
    e.stopPropagation();
  }

  const TOOLS: { id: Tool; name: string; key: string; icon: string }[] = [
    { id: "rect", name: "矩形", key: "R", icon: "▭" },
    { id: "arrow", name: "箭頭", key: "A", icon: "↗" },
    { id: "text", name: "文字", key: "T", icon: "T" },
    { id: "mosaic", name: "馬賽克", key: "M", icon: "▦" },
  ];

  const cursorStyle = $derived(tool && sel ? (tool === "text" ? "text" : "crosshair") : sel && !locked ? "move" : "crosshair");
</script>

<div
  class="root"
  role="application"
  aria-label="框選截圖：拖曳框選範圍，或點一下框游標下的視窗。Esc 取消"
  style:cursor={cursorStyle}
  onpointerdown={onDown}
  onpointermove={onMove}
  onpointerup={onUp}
  oncontextmenu={onContext}
  ondblclick={(e) => sel && !tool && inside(sel, e.clientX, e.clientY) && finish("copy")}
>
  <canvas class="bg" bind:this={bgCanvas} style:width="{W}px" style:height="{H}px"></canvas>

  {#if sel}
    <div class="sel" style:left="{sel.x}px" style:top="{sel.y}px" style:width="{sel.w}px" style:height="{sel.h}px">
      {#if !locked}
        {#each ["nw", "n", "ne", "e", "se", "s", "sw", "w"] as h (h)}<span class="h {h}"></span>{/each}
      {/if}
    </div>
    {#if px}
      <div class="size" style:left="{sel.x}px" style:top="{Math.max(0, sel.y - 26)}px">{px.w} × {px.h}</div>
    {/if}
  {:else if hoverWin}
    <div class="sel win" style:left="{hoverWin.x}px" style:top="{hoverWin.y}px" style:width="{hoverWin.w}px" style:height="{hoverWin.h}px"></div>
  {:else}
    <div class="dim"></div>
  {/if}

  <canvas class="ann" bind:this={annCanvas} style:width="{W}px" style:height="{H}px"></canvas>

  {#if textEdit}
    <textarea
      class="textedit"
      bind:this={textBox}
      bind:value={textEdit.value}
      aria-label="標註文字，↵ 完成、⇧↵ 換行、Esc 取消"
      style:left="{textEdit.x}px"
      style:top="{textEdit.y}px"
      style:color={color}
      style:font-size="{textSize(width)}px"
      onkeydown={onTextKey}
      onpointerdown={(e) => e.stopPropagation()}
    ></textarea>
  {/if}

  {#if showLoupe}
    <div class="loupe" style:left="{loupePos.x}px" style:top="{loupePos.y}px">
      <canvas bind:this={loupe} style:width="120px" style:height="120px"></canvas>
      <div class="meta">
        <span>{Math.round(cursor.x * imgScale)}, {Math.round(cursor.y * imgScale)}</span>
        <span class="sw" style:background={cursorColor}></span><span>{cursorColor}</span>
      </div>
      <div class="meta hint">C 複製色碼 · Esc 取消</div>
    </div>
  {/if}

  {#if sel && mode !== "drag"}
    <div class="toolbar" bind:this={toolbar} style:left="{tbPos.x}px" style:top="{tbPos.y}px" role="toolbar" aria-label="截圖工具" tabindex="-1" onpointerdown={(e) => e.stopPropagation()}>
      {#each TOOLS as t (t.id)}
        <button type="button" class={{ on: tool === t.id }} aria-pressed={tool === t.id} title="{t.name}（{t.key}）" aria-label={t.name} onclick={() => (tool = tool === t.id ? null : t.id)}>{t.icon}</button>
      {/each}
      <span class="sep"></span>
      <button type="button" title="復原（⌘Z）" aria-label="復原" disabled={!shapes.length} onclick={undo}>↶</button>
      <button type="button" title="重做（⇧⌘Z）" aria-label="重做" disabled={!undone.length} onclick={redo}>↷</button>
      <span class="sep"></span>
      <button type="button" title="釘到螢幕（⌘T）" aria-label="釘到螢幕" onclick={() => finish("pin")}>📌</button>
      <button type="button" title="存檔（⌘S）" aria-label="存檔" onclick={() => finish("save")}>⤓</button>
      <button type="button" title="取消（Esc）" aria-label="取消" onclick={cancel}>✕</button>
      <button type="button" class="primary" title="複製（↵）" aria-label="複製" onclick={() => finish("copy")}>✓ 複製</button>
      {#if tool && tool !== "mosaic"}
        <div class="sub">
          {#each COLORS as c (c)}
            <button type="button" class={["swatch", { on: color === c }]} style:background={c} aria-label="顏色 {c}" aria-pressed={color === c} onclick={() => (color = c)}></button>
          {/each}
        </div>
      {/if}
      {#if tool}
        <div class="sub">
          {#each WIDTHS as w, i (w)}
            <button type="button" class={{ on: width === w }} aria-pressed={width === w} aria-label={["細", "中", "粗"][i]} onclick={() => (width = w)}><span class="dot" style:width="{w + 4}px" style:height="{w + 4}px"></span></button>
          {/each}
        </div>
      {/if}
    </div>
  {/if}

  {#if !sel && !err}
    <div class="tip">拖曳框選範圍，或點一下框游標下的視窗 · 右鍵或 Esc 取消</div>
  {/if}
  {#if err || message}
    <div class="toast" role="status">{err || message}</div>
  {/if}
</div>

<style>
  :global(html), :global(body) { margin: 0; padding: 0; overflow: hidden; background: transparent; user-select: none; -webkit-user-select: none; }
  .root { position: fixed; inset: 0; overflow: hidden; }
  .bg, .ann { position: absolute; left: 0; top: 0; pointer-events: none; }
  .dim { position: absolute; inset: 0; background: rgba(0, 0, 0, 0.42); pointer-events: none; }
  .sel { position: absolute; box-shadow: 0 0 0 100vmax rgba(0, 0, 0, 0.42); outline: 1px solid #3b82f6; pointer-events: none; }
  .sel.win { outline: 3px solid rgba(59, 130, 246, 0.9); outline-offset: -3px; box-shadow: 0 0 0 100vmax rgba(0, 0, 0, 0.32); }
  .h { position: absolute; width: 8px; height: 8px; background: #fff; border: 1px solid #3b82f6; border-radius: 2px; transform: translate(-50%, -50%); }
  .h.nw { left: 0; top: 0; } .h.n { left: 50%; top: 0; } .h.ne { left: 100%; top: 0; } .h.e { left: 100%; top: 50%; }
  .h.se { left: 100%; top: 100%; } .h.s { left: 50%; top: 100%; } .h.sw { left: 0; top: 100%; } .h.w { left: 0; top: 50%; }
  .size { position: absolute; background: rgba(17, 24, 39, 0.85); color: #fff; font: 12px/1 -apple-system, sans-serif; padding: 5px 7px; border-radius: 5px; pointer-events: none; font-variant-numeric: tabular-nums; }
  .loupe { position: absolute; width: 140px; background: rgba(17, 24, 39, 0.92); border-radius: 8px; padding: 10px; box-sizing: border-box; pointer-events: none; color: #fff; font: 11px/1.4 -apple-system, sans-serif; }
  .loupe canvas { display: block; border-radius: 4px; }
  .meta { display: flex; gap: 6px; align-items: center; margin-top: 6px; font-variant-numeric: tabular-nums; }
  .meta.hint { color: #9ca3af; margin-top: 2px; }
  .sw { width: 10px; height: 10px; border-radius: 2px; border: 1px solid rgba(255, 255, 255, 0.5); }
  .toolbar { position: absolute; display: flex; flex-wrap: wrap; gap: 2px; align-items: center; background: rgba(17, 24, 39, 0.94); border-radius: 9px; padding: 4px; box-shadow: 0 6px 20px rgba(0, 0, 0, 0.35); max-width: 420px; }
  .toolbar button { min-width: 32px; height: 32px; border: 0; border-radius: 6px; background: transparent; color: #f9fafb; font: 15px/1 -apple-system, sans-serif; cursor: default; display: inline-flex; align-items: center; justify-content: center; }
  .toolbar button:hover:not(:disabled) { background: rgba(255, 255, 255, 0.12); }
  .toolbar button.on { background: #3b82f6; }
  .toolbar button:disabled { opacity: 0.35; }
  .toolbar button.primary { background: #3b82f6; padding: 0 10px; font-size: 13px; font-weight: 600; }
  .toolbar .sep { width: 1px; height: 20px; background: rgba(255, 255, 255, 0.2); margin: 0 3px; }
  .sub { flex-basis: 100%; display: flex; gap: 4px; padding: 4px 2px 0; border-top: 1px solid rgba(255, 255, 255, 0.12); margin-top: 2px; }
  .swatch { min-width: 22px !important; width: 22px; height: 22px !important; border-radius: 50% !important; border: 2px solid rgba(255, 255, 255, 0.3) !important; }
  .swatch.on { border-color: #fff !important; }
  .dot { display: inline-block; border-radius: 50%; background: #f9fafb; }
  .textedit { position: absolute; min-width: 120px; min-height: 1.4em; background: rgba(255, 255, 255, 0.08); border: 1px dashed rgba(255, 255, 255, 0.8); outline: none; resize: none; font-family: -apple-system, "PingFang TC", sans-serif; font-weight: 600; padding: 0; margin: 0; line-height: 1.25; field-sizing: content; }
  .tip { position: absolute; left: 50%; top: 40px; transform: translateX(-50%); background: rgba(17, 24, 39, 0.85); color: #fff; font: 13px/1 -apple-system, "PingFang TC", sans-serif; padding: 9px 14px; border-radius: 8px; pointer-events: none; }
  .toast { position: absolute; left: 50%; bottom: 40px; transform: translateX(-50%); background: #111827; color: #fff; font: 13px/1.4 -apple-system, sans-serif; padding: 9px 14px; border-radius: 8px; max-width: 70%; }
</style>
