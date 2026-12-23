<script lang="ts">
  // 首次啟動引導：三步、大約一分鐘。權限 → 快捷鍵 → 不記錄的 App。每一步都可以跳過，之後在設定頁改。
  import { onMount } from "svelte";
  import { api } from "../lib/api";
  import { eventToHotkey, hotkeyLabel } from "../lib/format";
  import type { Settings, Status } from "../lib/types";

  let { status, onchange, ondone }: { status: Status | null; onchange: () => void; ondone: () => void } = $props();

  let step = $state(1);
  let s = $state<Settings | null>(null);
  let recording = $state(false);
  let hkError = $state("");
  let newApp = $state("");
  let saving = $state(false);
  let headEl: HTMLHeadingElement | undefined = $state();

  onMount(async () => {
    s = await api.getSettings();
  });

  $effect(() => {
    // 換步驟時把焦點移到標題，螢幕閱讀器會念出新的一步
    void step;
    headEl?.focus();
  });

  function recordKey(e: KeyboardEvent) {
    if (!recording || !s) return;
    e.preventDefault();
    if (e.key === "Escape") {
      recording = false;
      return;
    }
    const hk = eventToHotkey(e);
    if (hk) {
      s.hotkey = hk;
      recording = false;
    }
  }

  async function saveHotkey() {
    if (!s) return;
    hkError = "";
    try {
      s = await api.saveSettings($state.snapshot(s) as Settings);
      onchange();
      step = 3;
    } catch (e) {
      hkError = String(e);
    }
  }

  function addApp() {
    const v = newApp.trim();
    if (!s || !v || s.excluded_apps.includes(v)) return;
    s.excluded_apps = [...s.excluded_apps, v];
    newApp = "";
  }

  async function finish() {
    saving = true;
    try {
      if (s) await api.saveSettings({ ...($state.snapshot(s) as Settings), onboarded: true });
      await api.finishOnboarding();
      onchange();
      ondone();
    } finally {
      saving = false;
    }
  }
</script>

<div class="wrap">
  <p class="steps" aria-label={`第 ${step} 步，共 3 步`}>
    {#each [1, 2, 3] as n}<span class={{ on: n === step, done: n < step }} aria-hidden="true">{n}</span>{/each}
    <span class="time">大約 1 分鐘</span>
  </p>

  {#if step === 1}
    <h1 tabindex="-1" bind:this={headEl}>歡迎使用 pastes</h1>
    <p>pastes 會記下你複製過的東西。在任何 App 按 {s ? hotkeyLabel(s.hotkey) : "⇧⌘V"} 叫出面板，打字找到以前複製的，按 ↵ 貼回去。所有資料只存在這台電腦。</p>
    <h2>允許直接貼上</h2>
    {#if status?.platform === "macos"}
      {#if status.accessibility}
        <p class="ok" role="status">已有輔助使用權限，↵ 會直接貼到原本的 App。</p>
      {:else}
        <p>按 ↵ 直接貼上需要 macOS 的「輔助使用」權限，pastes 只用它送出 ⌘V。不給也能用，↵ 會改成複製，再自己按 ⌘V。</p>
        <div class="row">
          <button type="button" class="btn primary" onclick={async () => { await api.requestAccessibility(); onchange(); }}>打開系統設定</button>
          <span class="hint">在「隱私權與安全性 → 輔助使用」把 pastes 打開，回到這裡會自動更新。</span>
        </div>
      {/if}
    {:else}
      <p class="hint">自動貼上目前只支援 macOS；這台電腦上 ↵ 會複製，再自己貼上。</p>
    {/if}
    <div class="nav">
      <button type="button" class="btn" onclick={finish} disabled={saving}>跳過引導</button>
      <button type="button" class="btn primary" onclick={() => (step = 2)}>下一步</button>
    </div>
  {:else if step === 2}
    <h1 tabindex="-1" bind:this={headEl}>叫出面板的快捷鍵</h1>
    <p>預設是 ⇧⌘V。跟別的 App 衝突時換一組；之後也可以在設定頁改。</p>
    {#if s}
      <div class="row">
        <button type="button" class={["btn keycap", { rec: recording }]} onclick={() => (recording = !recording)} onkeydown={recordKey} aria-label={recording ? "請按下新的快捷鍵，Esc 取消" : `目前是 ${hotkeyLabel(s.hotkey)}，按這裡重新設定`}>
          {recording ? "請按下新的快捷鍵…" : hotkeyLabel(s.hotkey)}
        </button>
        <span class="hint">需要至少一個 ⌘、⌥ 或 ⌃。</span>
      </div>
    {/if}
    {#if hkError}<p class="bad" role="alert">{hkError}</p>{/if}
    <div class="nav">
      <button type="button" class="btn" onclick={() => (step = 1)}>上一步</button>
      <button type="button" class="btn primary" onclick={saveHotkey}>下一步</button>
    </div>
  {:else}
    <h1 tabindex="-1" bind:this={headEl}>不記錄的 App</h1>
    <p>從這些 App 複製的內容完全不記錄。密碼管理器標成機密的內容也一律不記。API key、token、password= 這類字串會自動遮蔽。</p>
    {#if s}
      <ul class="apps" aria-label="不記錄的 App">
        {#each s.excluded_apps as a (a)}
          <li>
            <span>{a}</span>
            <button type="button" class="btn sm" aria-label={`改成要記錄 ${a}`} onclick={() => (s!.excluded_apps = s!.excluded_apps.filter((x) => x !== a))}>移除</button>
          </li>
        {/each}
      </ul>
      <div class="row">
        <label class="sr-only" for="ob-app">加入不記錄的 App</label>
        <input id="ob-app" placeholder="App 名稱或 bundle id，例如 Teams" bind:value={newApp} onkeydown={(e) => e.key === "Enter" && addApp()} />
        <button type="button" class="btn" onclick={addApp} disabled={!newApp.trim()}>加入</button>
      </div>
    {/if}
    <div class="nav">
      <button type="button" class="btn" onclick={() => (step = 2)}>上一步</button>
      <button type="button" class="btn primary" onclick={finish} disabled={saving}>完成，開始使用</button>
    </div>
  {/if}
</div>

<style>
  .wrap { max-width: 560px; margin: 10px auto; display: flex; flex-direction: column; gap: 10px; }
  .steps { display: flex; gap: 8px; align-items: center; margin: 0 0 6px; }
  .steps span[aria-hidden] { width: 26px; height: 26px; border-radius: 13px; display: inline-flex; align-items: center; justify-content: center; font-size: 12px; font-weight: 700; border: 1px solid var(--border-strong); color: var(--fg-3); }
  .steps span.on { border-color: var(--accent); background: var(--accent); color: var(--accent-fg); }
  .steps span.done { border-color: var(--accent); color: var(--accent-text); }
  .time { margin-left: auto; font-size: 12px; color: var(--fg-3); }
  h1 { margin: 0; font-size: 22px; outline: none; }
  h2 { margin: 10px 0 0; font-size: 15px; }
  p { margin: 0; line-height: 1.6; color: var(--fg-2); }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .hint { font-size: 12px; color: var(--fg-3); }
  .nav { display: flex; justify-content: space-between; margin-top: 14px; padding-top: 12px; border-top: 1px solid var(--border); }
  .keycap { font-family: var(--mono); font-size: 16px; min-width: 140px; min-height: 40px; }
  .keycap.rec { border-color: var(--accent); color: var(--accent-text); }
  .apps { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 2px; max-height: 220px; overflow-y: auto; border: 1px solid var(--border); border-radius: 8px; }
  .apps li { display: flex; justify-content: space-between; align-items: center; padding: 4px 10px; font-size: 13px; }
  .apps li + li { border-top: 1px solid var(--border); }
  input { font: inherit; font-size: 13px; padding: 6px 8px; border-radius: 8px; border: 1px solid var(--border-strong); background: var(--bg); color: var(--fg); min-height: 32px; flex: 1; max-width: 320px; }
  .btn.sm { min-height: 26px; padding: 2px 8px; font-size: 12px; }
  .ok { color: #15803d; }
  .bad { color: var(--danger); }
  @media (prefers-color-scheme: dark) { .ok { color: #86efac; } }
</style>
