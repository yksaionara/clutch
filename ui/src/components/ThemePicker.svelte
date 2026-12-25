<script lang="ts">
  import { store } from "../lib/store.svelte";
  import { THEMES, palette } from "../lib/theme";
  let { small = false }: { small?: boolean } = $props();
  const look = $derived(store.settings!.appearance);
</script>

<div class="themes" class:small>
  {#each THEMES as t}
    {@const p = palette(t.bg, t.accent)}
    <button class:on={look.theme === t.id} aria-pressed={look.theme === t.id} onclick={(e) => store.setLook({ theme: t.id, bg: t.bg, accent: t.accent }, e)}>
      <span class="mini" style="--b:{p.bg};--i:{p.ink};--a:{p.accent}">
        <i class="nav"></i><i class="a"></i><i></i><i></i><i></i><i class="dock"></i>
      </span>
      {t.name}
    </button>
  {/each}
</div>

<style>
  .themes { display: grid; grid-template-columns: repeat(4, 1fr); gap: 14px; }
  button { display: flex; flex-direction: column; align-items: center; gap: 8px; padding: 0; border: 0; background: none; color: var(--text-2); font-size: 13px; font-weight: 600; cursor: pointer; }
  button.on { color: var(--text); }
  .mini { position: relative; display: grid; grid-template-columns: 1fr 1fr; gap: 6%; width: 100%; aspect-ratio: 16 / 10; padding: 17% 8% 0; overflow: hidden; border-radius: 12px; background: var(--b); box-shadow: 0 0 0 1px var(--line-2); transition: box-shadow 260ms var(--ease), transform 500ms var(--spring); }
  button:hover .mini { transform: translateY(-3px); }
  button:active .mini { transform: scale(0.95); }
  button.on .mini { box-shadow: 0 0 0 2px var(--bg), 0 0 0 4px var(--accent-text); }
  i { aspect-ratio: 16 / 9; border-radius: 3px; background: color-mix(in srgb, var(--i) 16%, var(--b)); }
  i.a { background: var(--a); }
  .nav { position: absolute; left: 8%; top: 7%; width: 34%; height: 5%; aspect-ratio: auto; background: color-mix(in srgb, var(--i) 60%, var(--b)); }
  .dock { position: absolute; left: 32%; bottom: 7%; width: 36%; height: 10%; aspect-ratio: auto; border-radius: 9px; background: var(--i); }
  .small { gap: 12px 10px; }
  .small button { font-size: 12px; gap: 6px; }
  .small .mini { border-radius: 9px; }
  @media (max-width: 900px) { .themes:not(.small) { grid-template-columns: repeat(3, 1fr); } }
</style>
