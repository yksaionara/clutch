<script lang="ts">
  // VALORANT match details next to the clip: score, your kills in this clip, both teams.
  import type { MatchReply } from "../lib/match";
  import { eventText, resultText } from "../lib/match";
  import { timecode } from "../lib/format";
  import { store } from "../lib/store.svelte";
  import Icon from "./Icon.svelte";

  let { reply, current, onseek, onclose }: { reply: MatchReply; current: number; onseek: (sec: number) => void; onclose: () => void } = $props();
  const match = $derived(reply.data?.matches[current]);
  const events = $derived(reply.data?.events ?? []);
  const you = $derived(match?.players.find((p) => p.you));
  const teams = $derived(match ? [
    { title: match.score ? "Enemy team" : "Enemies", list: match.players.filter((p) => !p.ally) },
    { title: match.score ? "Your team" : "You", list: match.players.filter((p) => p.ally) },
  ] : []);
  const acs = $derived(!!match?.players.some((p) => p.acs !== null));
</script>

<aside>
  <div class="head"><h2>Match</h2><div class="spacer"></div><button class="btn ghost icon sm" onclick={onclose} aria-label="Hide match"><Icon name="x" /></button></div>
  {#if match}
    <div>
      <div class="result {match.result ?? ''}">{resultText(match) || match.mode}</div>
      <div class="muted small">{[match.map, resultText(match) && match.mode].filter(Boolean).join(" · ")}</div>
    </div>
    {#if you}
      <div class="you">
        <div><b class="tabular">{you.kills} / {you.deaths} / {you.assists}</b><span>K / D / A{you.agent && ` as ${you.agent}`}</span></div>
        {#if you.acs !== null}<div><b class="tabular">{you.acs}</b><span>Combat score</span></div>{/if}
      </div>
    {/if}

    <div class="section-title">In this clip</div>
    {#if events.length}
      <div class="events">
        {#each events as e}
          <button class={e.kind} onclick={() => onseek(e.t / 1000 - 2)} title="Watch it">
            <Icon name={e.kind === "assist" ? "users" : "skull"} size={15} /><span class="text">{eventText(e)}</span><span class="tabular at">{timecode(e.t / 1000)}</span>
          </button>
        {/each}
      </div>
      {#if !match.exact}<p class="muted small">Times can be off by a second or two in this match.</p>{/if}
    {:else}
      <p class="muted small">You had no kills or deaths in this clip.</p>
    {/if}

    {#each teams as team}
      <table>
        <thead><tr><th>{team.title}</th>{#if acs}<th title="Average combat score">ACS</th>{/if}<th>K</th><th>D</th><th>A</th></tr></thead>
        <tbody>
          {#each team.list as p}
            <tr class:me={p.you}><td>{p.agent || "Unknown agent"}{#if p.you}<em>You</em>{/if}</td>{#if acs}<td>{p.acs}</td>{/if}<td>{p.kills}</td><td>{p.deaths}</td><td>{p.assists}</td></tr>
          {/each}
        </tbody>
      </table>
    {/each}
  {:else if reply.state === "off"}
    <p>See your kills on the timeline, your K/D/A, the score and who you played against.</p>
    <p class="muted small">After a match, Clutch uses the Riot Client signed in on this PC to read your match history from Riot. This isn't an official Riot feature. Nothing touches the game, and your login is never saved.</p>
    <button class="btn primary" onclick={() => store.saveSettings({ valorant_matches: true }, true)}>Turn on</button>
  {:else}
    <p>{reply.state === "looking" ? "Looking up this match…" : reply.problem ? `${reply.problem} to see this match.` : "Match details show up here a few minutes after the match ends."}</p>
  {/if}
</aside>

<style>
  aside { animation: side 460ms var(--ease) both; width: 320px; flex: none; display: flex; flex-direction: column; gap: 14px; padding: 14px 18px 18px; overflow-y: auto; background: var(--bg-2); border-left: 1px solid var(--line); }
  .head { display: flex; align-items: center; }
  p { margin: 0; line-height: 1.5; }
  .result { font-size: 22px; font-weight: 700; line-height: 1.25; }
  .won { color: var(--ok-text); }
  .lost { color: var(--danger-text); }
  .you { display: flex; gap: 28px; }
  .you div { display: flex; flex-direction: column; }
  .you b { font-size: 17px; }
  .you span { font-size: 12px; color: var(--dim); }
  .section-title { margin: 2px 0 -8px; }
  .events { display: flex; flex-direction: column; margin: 0 -8px; }
  .events button { display: flex; align-items: center; gap: 9px; padding: 6px 8px; border: 0; border-radius: 7px; background: transparent; color: var(--text); font: inherit; font-size: 13px; text-align: left; cursor: pointer; }
  .events button:hover { background: var(--raise); }
  .events .text { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .at { color: var(--dim); font-size: 12px; }
  .kill :global(.icon) { color: var(--accent-text); }
  .death :global(.icon) { color: var(--danger-text); }
  .assist :global(.icon) { color: var(--dim); }
  table { border-collapse: collapse; width: 100%; font-size: 13px; font-variant-numeric: tabular-nums; }
  th { font-size: 12px; font-weight: 560; color: var(--dim); }
  th, td { padding: 5px 0 5px 10px; text-align: right; border-bottom: 1px solid var(--line); }
  th:first-child, td:first-child { padding-left: 0; text-align: left; }
  .me td { color: var(--accent-text); font-weight: 600; }
  em { margin-left: 7px; font-style: normal; font-weight: 500; font-size: 11.5px; color: var(--dim); }
  @keyframes side { from { opacity: 0; transform: translateX(40px); } }
</style>
