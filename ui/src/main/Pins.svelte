<script lang="ts">
  // 釘選分組：建立「RMS」「常用回覆」這類分組，拖曳排序；⌘1–⌘9 依這裡由上到下的順序。
  // 鍵盤也能排：焦點在某一筆時 ⌥↑ ⌥↓ 移動，⌥← ⌥→ 換到上一組、下一組。
  import { onMount } from "svelte";
  import { api, fileSrc, on } from "../lib/api";
  import { moveItem } from "../lib/actions";
  import { KIND_INFO, kindLabel, type Clip, type PinGroup } from "../lib/types";

  let pins = $state<Clip[]>([]);
  let groups = $state<PinGroup[]>([]);
  let newName = $state("");
  let error = $state("");
  let toast = $state("");
  let editing = $state<number | null>(null);
  let editName = $state("");
  let drag = $state<{ id: number } | null>(null);
  let over = $state<string | null>(null);

  type Section = { key: string; group: number | null; name: string; items: Clip[] };
  const sections = $derived<Section[]>([
    { key: "none", group: null, name: "未分組", items: pins.filter((p) => p.pin_group === null) },
    ...groups.map((g) => ({ key: `g${g.id}`, group: g.id, name: g.name, items: pins.filter((p) => p.pin_group === g.id) })),
  ]);

  function say(m: string) {
    toast = m;
    setTimeout(() => (toast = ""), 2400);
  }

  async function load() {
    try {
      [pins, groups] = await Promise.all([api.pinnedAll(), api.groups()]);
      error = "";
    } catch (e) {
      error = String(e);
    }
  }

  async function create() {
    try {
      await api.createGroup(newName);
      newName = "";
      await load();
    } catch (e) {
      say(String(e));
    }
  }

  async function rename(g: Section) {
    if (g.group === null) return;
    try {
      await api.renameGroup(g.group, editName);
      editing = null;
      await load();
    } catch (e) {
      say(String(e));
    }
  }

  async function remove(g: Section) {
    if (g.group === null) return;
    await api.deleteGroup(g.group);
    say(`已刪除分組「${g.name}」，裡面的 ${g.items.length} 筆移到未分組`);
    await load();
  }

  async function moveGroup(g: Section, delta: number) {
    const ids = groups.map((x) => x.id);
    const i = ids.indexOf(g.group!);
    await api.reorderGroups(moveItem(ids, i, i + delta));
    await load();
  }

  /** 把 id 放到某一組的第 index 個位置。 */
  async function place(id: number, group: number | null, index: number) {
    const target = sections.find((s) => s.group === group);
    if (!target) return;
    const ids = target.items.map((c) => c.id).filter((x) => x !== id);
    ids.splice(Math.max(0, Math.min(ids.length, index)), 0, id);
    await api.reorderPins(group, ids);
    await load();
    await focusItem(id);
  }

  async function focusItem(id: number) {
    await Promise.resolve();
    (document.getElementById(`pin-${id}`) as HTMLElement | null)?.focus();
  }

  async function unpin(c: Clip) {
    await api.setPinned(c.id, false);
    say("已取消釘選");
    await load();
  }

  function onItemKey(e: KeyboardEvent, c: Clip, sec: Section, i: number) {
    if (!e.altKey) return;
    const si = sections.findIndex((s) => s.key === sec.key);
    if (e.key === "ArrowUp" && i > 0) void place(c.id, sec.group, i - 1);
    else if (e.key === "ArrowDown" && i < sec.items.length - 1) void place(c.id, sec.group, i + 1);
    else if (e.key === "ArrowLeft" && si > 0) void place(c.id, sections[si - 1].group, sections[si - 1].items.length);
    else if (e.key === "ArrowRight" && si < sections.length - 1) void place(c.id, sections[si + 1].group, sections[si + 1].items.length);
    else return;
    e.preventDefault();
  }

  function onDrop(e: DragEvent, sec: Section, index: number) {
    e.preventDefault();
    e.stopPropagation();
    over = null;
    const id = drag?.id ?? Number(e.dataTransfer?.getData("text/plain"));
    drag = null;
    if (!id) return;
    // 同一組往下拖時，自己原本的位置會被拿掉，插入位置要減一
    const from = sec.items.findIndex((c) => c.id === id);
    void place(id, sec.group, from >= 0 && from < index ? index - 1 : index);
  }

  function title(c: Clip): string {
    if (c.kind === "image") return `${kindLabel(c)} ${c.image?.width ?? ""} × ${c.image?.height ?? ""}`;
    return c.title || "（空白）";
  }

  onMount(() => {
    void load();
    const off = on("clips-changed", () => void load());
    return () => void off.then((f) => f());
  });
</script>

<div class="head">
  <h1>釘選分組</h1>
  <form class="add" onsubmit={(e) => { e.preventDefault(); void create(); }}>
    <label for="gname" class="sr-only">新分組名稱</label>
    <input id="gname" placeholder="新分組，例如 RMS、常用回覆" bind:value={newName} maxlength="40" />
    <button type="submit" class="btn primary" disabled={!newName.trim()}>新增分組</button>
  </form>
</div>
<p class="hint">⌘1 到 ⌘9 依這頁由上到下的順序。拖曳可以排序或換組；用鍵盤時，焦點在某一筆按 ⌥↑ ⌥↓ 移動、⌥← ⌥→ 換組。在快速面板按 ⌘P 釘選的會先放進「未分組」。</p>
{#if error}<div class="note danger" role="alert">{error}</div>{/if}

{#if !pins.length && groups.length === 0}
  <div class="empty">還沒有釘選。在快速面板選一筆按 ⌘P 就會出現在這裡。</div>
{/if}

{#each sections as sec, si (sec.key)}
  <section
    class={["sec", { over: over === sec.key }]}
    aria-label={sec.group === null ? "未分組的釘選" : `分組 ${sec.name}`}
    ondragover={(e) => { if (drag) { e.preventDefault(); over = sec.key; } }}
    ondragleave={() => (over = over === sec.key ? null : over)}
    ondrop={(e) => onDrop(e, sec, sec.items.length)}
  >
    <div class="shead">
      {#if editing === sec.group && sec.group !== null}
        <form class="add" onsubmit={(e) => { e.preventDefault(); void rename(sec); }}>
          <label for={`rn-${sec.key}`} class="sr-only">分組新名稱</label>
          <!-- svelte-ignore a11y_autofocus -->
          <input id={`rn-${sec.key}`} bind:value={editName} maxlength="40" autofocus onkeydown={(e) => e.key === "Escape" && (editing = null)} />
          <button type="submit" class="btn sm">儲存</button>
          <button type="button" class="btn sm" onclick={() => (editing = null)}>取消</button>
        </form>
      {:else}
        <h2>{sec.name}<span class="cnt">{sec.items.length} 筆</span></h2>
        {#if sec.group !== null}
          <div class="gtools">
            <button type="button" class="btn sm" disabled={si <= 1} onclick={() => moveGroup(sec, -1)} aria-label={`把分組 ${sec.name} 往上移`}>上移</button>
            <button type="button" class="btn sm" disabled={si >= sections.length - 1} onclick={() => moveGroup(sec, 1)} aria-label={`把分組 ${sec.name} 往下移`}>下移</button>
            <button type="button" class="btn sm" onclick={() => { editing = sec.group; editName = sec.name; }}>改名</button>
            <button type="button" class="btn sm danger" onclick={() => remove(sec)} aria-label={`刪除分組 ${sec.name}（裡面的釘選移到未分組）`}>刪除分組</button>
          </div>
        {/if}
      {/if}
    </div>
    <ul class="items">
      {#each sec.items as c, i (c.id)}
        <!-- 可拖曳、可用鍵盤（⌥ 加方向鍵）排序的項目，所以要能取得焦點 -->
        <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
        <li
          id={`pin-${c.id}`}
          class={{ dragging: drag?.id === c.id }}
          draggable="true"
          tabindex="0"
          aria-label={`${title(c)}，${c.pin_slot ? `⌘${c.pin_slot}，` : ""}第 ${i + 1} 筆。⌥ 加方向鍵移動`}
          ondragstart={(e) => { drag = { id: c.id }; e.dataTransfer?.setData("text/plain", String(c.id)); if (e.dataTransfer) e.dataTransfer.effectAllowed = "move"; }}
          ondragend={() => { drag = null; over = null; }}
          ondragover={(e) => { if (drag) e.preventDefault(); }}
          ondrop={(e) => onDrop(e, sec, i)}
          onkeydown={(e) => onItemKey(e, c, sec, i)}
        >
          <span class="grip" aria-hidden="true">⋮⋮</span>
          <span class="slot">{c.pin_slot ? `⌘${c.pin_slot}` : ""}</span>
          {#if c.kind === "image" && c.image}
            <img class="thumb" src={fileSrc(c.image.thumb)} alt="" />
          {:else}
            <span class={`badge ${c.kind}`} aria-hidden="true">{c.redacted ? "密" : KIND_INFO[c.kind].badge}</span>
          {/if}
          <span class={["t", { mono: c.kind === "code" }]}>{title(c)}</span>
          <label class="sr-only" for={`mv-${c.id}`}>移到分組</label>
          <select id={`mv-${c.id}`} value={String(c.pin_group ?? "")} onchange={(e) => place(c.id, (e.currentTarget as HTMLSelectElement).value ? Number((e.currentTarget as HTMLSelectElement).value) : null, 999)}>
            <option value="">未分組</option>
            {#each groups as g (g.id)}<option value={String(g.id)}>{g.name}</option>{/each}
          </select>
          <button type="button" class="btn sm" onclick={() => unpin(c)} aria-label={`取消釘選：${title(c)}`}>取消釘選</button>
        </li>
      {:else}
        <li class="drop-hint">{drag ? "放在這裡" : "把釘選拖到這裡，或用每一筆右邊的選單移過來"}</li>
      {/each}
    </ul>
  </section>
{/each}
{#if toast}<div class="toast" role="status">{toast}</div>{/if}

<style>
  .head { display: flex; justify-content: space-between; align-items: center; gap: 12px; flex-wrap: wrap; margin-bottom: 6px; }
  h1 { margin: 0; font-size: 20px; }
  h2 { margin: 0; font-size: 14px; display: flex; gap: 8px; align-items: baseline; }
  .cnt { font-size: 12px; font-weight: 400; color: var(--fg-3); }
  .add { display: flex; gap: 6px; align-items: center; }
  input, select { font: inherit; font-size: 13px; padding: 5px 8px; border-radius: 8px; border: 1px solid var(--border-strong); background: var(--bg); color: var(--fg); min-height: 30px; }
  .add input { width: 240px; }
  .hint { margin: 0 0 12px; font-size: 12px; color: var(--fg-3); line-height: 1.5; }
  .sec { border: 1px solid var(--border); border-radius: 10px; padding: 10px 12px; margin-bottom: 12px; background: var(--bg); }
  .sec.over { border-color: var(--accent); box-shadow: 0 0 0 2px var(--accent-soft); }
  .shead { display: flex; justify-content: space-between; align-items: center; gap: 8px; margin-bottom: 6px; min-height: 30px; }
  .gtools { display: flex; gap: 4px; }
  .items { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 2px; }
  .items li { display: flex; align-items: center; gap: 8px; padding: 5px 6px; border-radius: 8px; min-height: 40px; cursor: grab; }
  .items li:hover { background: var(--bg-muted); }
  .items li:focus-visible { outline: 2px solid var(--focus); outline-offset: 0; }
  .items li.dragging { opacity: 0.45; }
  .grip { color: var(--fg-3); font-size: 11px; letter-spacing: -2px; }
  .slot { font-family: var(--mono); font-size: 11px; color: var(--fg-3); width: 24px; }
  .thumb { width: 26px; height: 26px; object-fit: cover; border-radius: 6px; }
  .t { flex: 1; min-width: 0; font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .mono { font-family: var(--mono); }
  .drop-hint { color: var(--fg-3); font-size: 12px; justify-content: center; border: 1px dashed var(--border-strong); cursor: default !important; }
  .btn.sm { min-height: 26px; padding: 2px 8px; font-size: 12px; }
  .empty { padding: 30px; text-align: center; color: var(--fg-3); }
  .note.danger { border: 1px solid var(--danger-border); background: var(--danger-bg); color: var(--danger); border-radius: 8px; padding: 10px 12px; font-size: 13px; margin-bottom: 8px; }
  .toast { position: fixed; left: 50%; bottom: 24px; transform: translateX(-50%); background: #111827; color: #fff; padding: 9px 16px; border-radius: 10px; font-size: 13px; max-width: 80%; text-align: center; z-index: 20; }
</style>
