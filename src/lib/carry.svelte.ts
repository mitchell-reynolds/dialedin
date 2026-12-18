// Dragging a saved pomo or schedule onto something that takes it: the Session
// page, the Session item in the sidebar, or a schedule's page. Pointer events,
// like the bar's own dragging, so a press without a move stays a click.

import type { Ref } from "./store.svelte";

export const carrying = $state({ ref: null as Ref | null, x: 0, y: 0 });

type Take = (ref: Ref) => void;

/** Everything that takes a drop, and what it does with it. */
const zones = new Map<Element, Take>();
/** The one the pointer is over. It is marked `data-over` for the styles. */
let over: Element | null = null;

/** `use:dropzone={take}`: dropping a pomo or schedule here calls `take`. With none, nothing drops here. */
export function dropzone(node: HTMLElement, take: Take | null) {
  const update = (take: Take | null) => {
    if (take) zones.set(node, take);
    else zones.delete(node);
    node.toggleAttribute("data-dropzone", !!take);
  };
  update(take);
  return { update, destroy: () => void zones.delete(node) };
}

function hover(el: Element | null) {
  if (el === over) return;
  over?.removeAttribute("data-over");
  el?.setAttribute("data-over", "");
  over = el;
}

function zoneAt(x: number, y: number): Element | null {
  let el = document.elementFromPoint(x, y);
  while (el && !zones.has(el)) el = el.parentElement;
  return el;
}

/** Call on pointerdown. Moving a few pixels picks `ref` up; letting go drops it. */
export function carry(e: PointerEvent, ref: Ref) {
  if (e.button !== 0 || carrying.ref) return;
  const done = new AbortController();
  const on = { signal: done.signal };

  const end = (drop: boolean) => {
    done.abort();
    if (!carrying.ref) return;
    const zone = drop ? over : null;
    hover(null);
    carrying.ref = null;
    delete document.body.dataset.carrying;
    // The click that follows letting go must not open what was carried.
    const swallow = (c: Event) => {
      c.stopPropagation();
      c.preventDefault();
    };
    window.addEventListener("click", swallow, { capture: true, once: true });
    setTimeout(() => window.removeEventListener("click", swallow, { capture: true }));
    if (zone) zones.get(zone)?.(ref);
  };

  window.addEventListener(
    "pointermove",
    (m) => {
      if (!carrying.ref) {
        if (Math.hypot(m.clientX - e.clientX, m.clientY - e.clientY) < 5) return;
        carrying.ref = ref;
        document.body.dataset.carrying = "";
      }
      carrying.x = m.clientX;
      carrying.y = m.clientY;
      hover(zoneAt(m.clientX, m.clientY));
    },
    on,
  );
  window.addEventListener("pointerup", () => end(true), on);
  window.addEventListener("pointercancel", () => end(false), on);
  window.addEventListener("keydown", (k) => k.key === "Escape" && end(false), on);
}
