<script lang="ts">
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { api } from "../lib/api";
  import { bytes } from "../lib/format";
  import { parseNotes } from "../lib/notes";
  import { store } from "../lib/store.svelte";
  import Icon from "./Icon.svelte";
  import Modal from "./Modal.svelte";

  const u = $derived(store.status!.update!);
  const notes = $derived(parseNotes(u.notes));
  const blocked = $derived(
    store.status?.state.game ? "Close your game first. Updates never install while you're playing." : store.status?.state.recording_kind ? "Stop the current recording first." : "",
  );
  let starting = $state(false);
  let error = $state("");

  async function start() {
    starting = true;
    error = "";
    try {
      await api.post("/api/update/install");
      // The update window takes over from here and opens Clutch again when it's done.
      setTimeout(() => getCurrentWindow().close(), 700);
    } catch (e) {
      error = String((e as Error).message ?? e);
      starting = false;
    }
  }
</script>

<Modal title="Update Clutch" onclose={() => !starting && (store.updateOpen = false)} width={500}>
  <div class="top">
    <span class="mark"><Icon name="logo" size={30} /></span>
    <div>
      <b>Clutch {u.latest}</b>
      <div class="muted small">You have {u.current}{u.size ? ` · ${bytes(u.size)} download` : ""}</div>
    </div>
  </div>
  {#if notes.length}
    <div class="notes selectable">
      {#each notes as n}
        {#if n.kind === "head"}<h3>{n.text}</h3>{:else if n.kind === "item"}<p class="item">{n.text}</p>{:else}<p>{n.text}</p>{/if}
      {/each}
    </div>
  {/if}
  {#if error || blocked}<div class="why"><Icon name="alert" size={16} />{error || blocked}</div>{/if}
  {#snippet footer()}
    <button class="btn ghost" disabled={starting} onclick={() => (store.updateOpen = false)}>Later</button>
    <button class="btn primary" disabled={starting || !!blocked} onclick={start}><Icon name="download" />{starting ? "Starting…" : "Update now"}</button>
  {/snippet}
</Modal>

<style>
  .top {
    display: flex;
    align-items: center;
    gap: 14px;
    margin-bottom: 14px;
  }
  .top b {
    font-size: 16px;
  }
  .mark {
    width: 52px;
    height: 52px;
    display: grid;
    place-items: center;
    flex: none;
    border-radius: 14px;
    background: var(--accent-soft);
    color: var(--accent-text);
  }
  .small {
    font-size: 13px;
  }
  .notes {
    max-height: 300px;
    overflow: auto;
    padding: 4px 16px 12px;
    border-radius: var(--radius);
    background: var(--bg-2);
    color: var(--text-2);
    font-size: 13px;
  }
  .notes h3 {
    margin: 12px 0 4px;
    color: var(--text);
  }
  .notes p {
    margin: 5px 0;
  }
  .notes .item {
    padding-left: 14px;
    position: relative;
  }
  .notes .item::before {
    content: "";
    position: absolute;
    left: 1px;
    top: 8px;
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: var(--accent);
  }
  .why {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 12px;
    color: var(--warn-text);
    font-size: 13px;
  }
</style>
