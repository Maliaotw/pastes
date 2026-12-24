<script lang="ts">
  // 釘到螢幕的一張圖或卡片：拖曳移動、滾輪縮放（圖片，以滑鼠位置為中心；文字卡片的滾輪是捲動）、
  // ⌥＋滾輪調透明度、Esc 或雙擊關閉、⌘C 複製、⌘0 回到原本大小。
  import { onMount } from "svelte";
  import { api, fileSrc, inTauri } from "../lib/api";
  import type { Clip } from "../lib/types";

  let clip = $state<Clip | null>(null);
  let err = $state("");
  let zoomText = $state("");
  let zoomTimer: ReturnType<typeof setTimeout> | undefined;
  // 第一次打開時的邏輯大小，縮放百分比以它為 100%
  let base = { w: 0, h: 0 };

  async function win() {
    const m = await import("@tauri-apps/api/window");
    return { w: m.getCurrentWindow(), LogicalSize: (await import("@tauri-apps/api/dpi")).LogicalSize, LogicalPosition: (await import("@tauri-apps/api/dpi")).LogicalPosition };
  }

  function showZoom(pct: number, prefix = "") {
    zoomText = `${prefix}${Math.round(pct)}%`;
    clearTimeout(zoomTimer);
    zoomTimer = setTimeout(() => (zoomText = ""), 900);
  }

  async function close() {
    await api.pinClose().catch(() => {});
    if (!inTauri) clip = null;
  }

  let busy = false;
  async function onWheel(e: WheelEvent) {
    if (e.altKey) {
      e.preventDefault();
      if (busy || !clip) return;
      busy = true;
      try {
        const a = await api.pinAlpha(e.deltaY < 0 ? 0.05 : -0.05);
        showZoom(a * 100, "透明度 ");
      } catch {
        // 視窗剛好關掉
      } finally {
        busy = false;
      }
      return;
    }
    // 文字卡片：滾輪照常捲動內容
    if (clip && clip.kind !== "image") return;
    e.preventDefault();
    if (!inTauri || busy || !clip?.image) return;
    busy = true;
    try {
      const { w, LogicalSize, LogicalPosition } = await win();
      const scale = await w.scaleFactor();
      const size = (await w.innerSize()).toLogical(scale);
      const pos = (await w.outerPosition()).toLogical(scale);
      if (!base.w) base = { w: size.width, h: size.height };
      const k = e.deltaY < 0 ? 1.1 : 1 / 1.1;
      const ratio = clip.image.width / clip.image.height;
      const nw = Math.max(40, Math.min(base.w * 6, size.width * k));
      const nh = nw / ratio;
      // 以滑鼠位置為中心縮放
      const fx = e.clientX / size.width;
      const fy = e.clientY / size.height;
      const nx = pos.x + (size.width - nw) * fx;
      const ny = pos.y + (size.height - nh) * fy;
      await w.setSize(new LogicalSize(Math.round(nw), Math.round(nh)));
      await w.setPosition(new LogicalPosition(Math.round(nx), Math.round(ny)));
      showZoom((nw / base.w) * 100);
    } finally {
      busy = false;
    }
  }

  async function resetZoom() {
    if (!inTauri || !base.w) return;
    const { w, LogicalSize } = await win();
    await w.setSize(new LogicalSize(Math.round(base.w), Math.round(base.h)));
    showZoom(100);
  }

  async function onKey(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      await close();
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "c" && clip) {
      e.preventDefault();
      await api.paste(clip.id, "copy");
      zoomText = "已複製";
      clearTimeout(zoomTimer);
      zoomTimer = setTimeout(() => (zoomText = ""), 900);
    } else if ((e.metaKey || e.ctrlKey) && e.key === "0") {
      e.preventDefault();
      await resetZoom();
    }
  }

  // 按下後真的移動了才開始拖曳；一按下就交給視窗系統拖曳的話，雙擊的第二下會被吃掉，雙擊關閉就失效
  let press: { x: number; y: number } | null = null;
  function onDown(e: MouseEvent) {
    if (e.button !== 0 || e.detail > 1) return;
    // 文字卡片的捲軸要能拖
    if (e.target instanceof HTMLElement && e.target.closest(".scroll") && e.offsetX > (e.target as HTMLElement).clientWidth) return;
    press = { x: e.screenX, y: e.screenY };
  }
  async function onMove(e: MouseEvent) {
    if (!press || !(e.buttons & 1) || !inTauri) return;
    if (Math.abs(e.screenX - press.x) + Math.abs(e.screenY - press.y) < 4) return;
    press = null;
    const { w } = await win();
    await w.startDragging();
  }

  function label(c: Clip | null): string {
    const tail = "。拖曳移動，⌥＋滾輪調透明度，Esc 或雙擊關閉";
    if (!c) return "釘圖";
    if (c.image) return `釘在螢幕上的${c.shot ? "截圖" : "圖片"}，${c.image.width} × ${c.image.height}${tail}`;
    if (c.kind === "color") return `釘在螢幕上的顏色 ${c.body}${tail}`;
    return `釘在螢幕上的文字：${c.title}${tail}`;
  }

  onMount(() => {
    api.pinClip().then(
      async (c) => {
        clip = c;
        if (!c) err = "這筆紀錄已經不在了";
        if (inTauri) {
          const { w } = await win();
          const s = (await w.innerSize()).toLogical(await w.scaleFactor());
          base = { w: s.width, h: s.height };
        }
      },
      (e) => (err = String(e)),
    );
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });
</script>

<!-- 整張圖都是拖曳區；雙擊關閉。鍵盤操作（Esc、⌘C、⌘0）掛在 window 上 -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="pin"
  role="img"
  aria-label={label(clip)}
  onwheel={onWheel}
  onmousedown={onDown}
  onmousemove={onMove}
  onmouseup={() => (press = null)}
  ondblclick={close}
>
  {#if clip?.image}
    <img src={fileSrc(clip.image.path ?? clip.image.thumb)} alt="" draggable="false" />
  {:else if clip?.kind === "color"}
    <div class="color">
      <span class="swatch" style={`background:${clip.body}`}></span>
      <span class="mono">{clip.body}</span>
    </div>
  {:else if clip}
    <div class="scroll"><pre class={{ card: true, mono: clip.kind === "code" }}>{clip.kind === "file" ? clip.files.join("\n") : clip.body}</pre></div>
  {:else if err}
    <p class="err">{err}</p>
  {/if}
  {#if zoomText}<span class="zoom" role="status">{zoomText}</span>{/if}
  <button type="button" class="x" aria-label="關閉釘圖（Esc）" onmousedown={(e) => e.stopPropagation()} onclick={close}>×</button>
</div>

<style>
  :global(html), :global(body) { background: transparent; overflow: hidden; }
  .pin { position: fixed; inset: 0; cursor: grab; user-select: none; -webkit-user-select: none; background: var(--bg-muted); }
  .pin:active { cursor: grabbing; }
  img { width: 100%; height: 100%; object-fit: contain; display: block; pointer-events: none; }
  .scroll { position: absolute; inset: 0; overflow: auto; background: var(--bg); }
  .card { margin: 0; padding: 12px 14px; font: 13px/20px -apple-system, "PingFang TC", sans-serif; color: var(--fg); white-space: pre-wrap; word-break: break-word; }
  .card.mono { font-family: ui-monospace, Menlo, monospace; font-size: 12px; }
  .color { position: absolute; inset: 0; display: flex; flex-direction: column; background: var(--bg); }
  .swatch { flex: 1; }
  .color .mono { font: 12px/24px ui-monospace, Menlo, monospace; text-align: center; color: var(--fg); }
  .err { margin: 0; padding: 10px; font-size: 12px; color: var(--fg-2); }
  .zoom { position: absolute; left: 50%; top: 50%; transform: translate(-50%, -50%); background: rgba(17, 24, 39, 0.82); color: #fff; padding: 4px 10px; border-radius: 8px; font-size: 13px; }
  .x { position: absolute; top: 4px; right: 4px; width: 22px; height: 22px; border-radius: 11px; border: 0; background: rgba(17, 24, 39, 0.7); color: #fff; font-size: 14px; line-height: 22px; padding: 0; opacity: 0; transition: opacity 0.12s; }
  .pin:hover .x, .x:focus-visible { opacity: 1; }
</style>
