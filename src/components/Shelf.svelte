<script lang="ts">
  // Every saved schedule, or every saved pomo. The two lists are this one page
  // with different things on it: open one to change it, add it to the session,
  // or start a schedule from here.
  import { MAX_SAVED, addToSession, app, editPomo, go, openSchedule, pomosOf, refOf, type Ref } from "../lib/store.svelte";
  import { span } from "../lib/time";
  import type { Pomo, Schedule } from "../lib/types";
  import Icon from "./Icon.svelte";
  import Row from "./Row.svelte";
  import Shape from "./Shape.svelte";
  import Signature from "./Signature.svelte";
  import StartSchedule from "./StartSchedule.svelte";

  let { kind }: { kind: "schedules" | "pomos" } = $props();

  interface Shelved {
    id: string;
    name: string;
    sub: string;
    ref: Ref;
    open: () => void;
    pomo?: Pomo;
    schedule?: Schedule;
  }

  function aboutSchedule(s: Schedule): string {
    const ps = pomosOf(s);
    const secs = ps.reduce((sum, p) => sum + p.focus.secs + p.recharge.secs, 0);
    return ps.length ? `${ps.length} ${ps.length === 1 ? "pomo" : "pomos"}, ${span(secs)}` : "No pomos";
  }

  const aboutPomo = (p: Pomo) => p.description || [p.focus.source?.name, p.recharge.source?.name].filter(Boolean).join(" / ");

  const shelf = $derived(
    kind === "schedules"
      ? {
          title: "Schedules",
          make: "New schedule",
          empty: "Put pomos together on the Session page, then save them as a schedule.",
          items: app.schedules.map(
            (s): Shelved => ({ id: s.id, name: s.name, sub: aboutSchedule(s), ref: refOf.schedule(s), open: () => openSchedule(s), schedule: s }),
          ),
          onmake: () => go({ name: "session" }),
        }
      : {
          title: "Pomos",
          make: "New pomo",
          empty: "Saved pomos appear here.",
          items: app.pomos.map((p): Shelved => ({ id: p.id, name: p.name, sub: aboutPomo(p), ref: refOf.pomo(p), open: () => editPomo(p), pomo: p })),
          onmake: () => editPomo(),
        },
  );
</script>

<div class="page">
  <header>
    <h1 class="page-title">{shelf.title}</h1>
    <span class="count num">{shelf.items.length} of {MAX_SAVED}</span>
    <button class="btn" onclick={shelf.onmake}><Icon name="plus" size={15} />{shelf.make}</button>
  </header>

  <div class="items" aria-label={shelf.title}>
    {#each shelf.items as item (item.id)}
      <Row name={item.name} sub={item.sub} title={item.pomo ? `Edit ${item.name}` : `Open ${item.name}`} onclick={item.open} carried={item.ref}>
        {#snippet lead()}
          {#if item.pomo}<Signature pomo={item.pomo} size={19} />{:else if item.schedule}<Shape pomos={pomosOf(item.schedule)} width={44} />{/if}
        {/snippet}
        {#snippet actions()}
          <button class="btn quiet" onclick={() => addToSession(item.ref)}>Add to session</button>
          {#if item.schedule}<StartSchedule setup={{ kind: "schedule", schedule: item.schedule, endsAt: "" }} />{/if}
        {/snippet}
      </Row>
    {:else}
      <p class="muted">{shelf.empty}</p>
    {/each}
  </div>
</div>

<style>
  .page {
    max-width: 980px;
  }
  header {
    display: flex;
    align-items: baseline;
    gap: 14px;
  }
  .count {
    color: var(--ash);
  }
  header .btn {
    margin-left: auto;
    align-self: center;
  }
  .items {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin-top: 26px;
  }
</style>
