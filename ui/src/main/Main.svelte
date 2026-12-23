<script lang="ts">
  import { onMount } from "svelte";
  import { api, on } from "../lib/api";
  import { pauseText } from "../lib/format";
  import type { Status } from "../lib/types";
  import Summary from "./Summary.svelte";
  import SettingsPage from "./Settings.svelte";

  type Page = "summary" | "settings";
  let page = $state<Page>("summary");
  let status = $state<Status | null>(null);

  async function loadStatus() {
    status = await api.status().catch(() => null);
  }

  async function syncPage() {
    const p = await api.takePage().catch(() => null);
    if (p === "summary" || p === "settings") page = p;
  }

  function onKey(e: KeyboardEvent) {
    if (!(e.metaKey || e.ctrlKey)) return;
    if (e.key === "1") page = "summary";
    else if (e.key === ",") page = "settings";
    else return;
    e.preventDefault();
  }

  onMount(() => {
    void loadStatus();
    void syncPage();
    const offs = [
      on<string>("navigate", () => {
        void syncPage();
        void loadStatus();
      }),
      on("status-changed", () => void loadStatus()),
      on("clips-changed", () => void loadStatus()),
    ];
    const onFocus = () => {
      void loadStatus();
      void syncPage();
    };
    window.addEventListener("focus", onFocus);
    window.addEventListener("keydown", onKey);
    return () => {
      offs.forEach((p) => p.then((off) => off()));
      window.removeEventListener("focus", onFocus);
      window.removeEventListener("keydown", onKey);
    };
  });

  const nav: { id: Page; label: string; key: string }[] = [
    { id: "summary", label: "每日總結", key: "⌘1" },
    { id: "settings", label: "設定與隱私", key: "⌘," },
  ];
</script>

<div class="shell">
  <nav aria-label="主視窗">
    <p class="brand">pastes</p>
    {#each nav as n (n.id)}
      <button class={{ "on": page === n.id }} type="button" aria-current={page === n.id ? "page" : undefined} onclick={() => (page = n.id)}>
        <span>{n.label}</span><span class="key">{n.key}</span>
      </button>
    {/each}
    <p class="later">時間軸、釘選分組在第二期加入。現在請用 ⇧⌘V 快速面板瀏覽與搜尋。</p>
    <div class="foot">
      {#if status}
        <span>{status.recording ? "記錄中" : pauseText(status.paused_until, status.paused_forever)}</span>
        <span>今天 {status.today} 筆 · 共 {status.total} 筆</span>
      {/if}
    </div>
  </nav>
  <main>
    {#if page === "summary"}
      <Summary />
    {:else}
      <SettingsPage {status} onchange={loadStatus} />
    {/if}
  </main>
</div>

<style>
  .shell { height: 100vh; display: flex; }
  nav { width: 220px; flex: none; background: var(--bg-soft); border-right: 1px solid var(--border); padding: 16px 10px; display: flex; flex-direction: column; gap: 4px; }
  .brand { margin: 0 8px 12px; font-weight: 700; font-size: 16px; }
  nav button { display: flex; justify-content: space-between; align-items: center; border: 0; border-radius: 8px; padding: 8px 10px; min-height: 36px; text-align: left; background: transparent; }
  nav button.on { background: var(--accent-soft); color: var(--accent-text); font-weight: 600; }
  nav button:hover:not(.on) { background: var(--bg-muted); }
  .key { font-size: 11px; color: var(--fg-3); font-family: var(--mono); }
  .later { margin: 12px 8px; font-size: 12px; color: var(--fg-3); line-height: 1.5; }
  .foot { margin-top: auto; padding: 10px 8px 0; border-top: 1px solid var(--border); display: flex; flex-direction: column; gap: 4px; font-size: 12px; color: var(--fg-2); }
  main { flex: 1; min-width: 0; overflow-y: auto; padding: 22px 28px 40px; }
</style>
