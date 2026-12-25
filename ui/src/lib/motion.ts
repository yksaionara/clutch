// Motion helpers. Everything stops when animations are off (body.reduced).
import { tick } from "svelte";

export const moving = () => !document.body.classList.contains("reduced");
/** Duration for a Svelte transition. */
export const ms = (n: number) => (moving() ? n : 0);

export type Morph = "page-next" | "page-back" | "clip" | "theme";
let current: ViewTransition | undefined;

/** Applies a change and animates from the old picture to the new one (see app.css). */
export function morph(kind: Morph, change: () => void, done?: () => void) {
  if (!document.startViewTransition || !moving() || document.hidden) {
    change();
    done?.();
    return;
  }
  current?.skipTransition();
  const root = document.documentElement;
  root.dataset.morph = kind;
  const mine = (current = document.startViewTransition(async () => {
    change();
    await tick();
  }));
  mine.finished.catch(() => {}).finally(() => {
    done?.();
    if (current !== mine) return;
    current = undefined;
    delete root.dataset.morph;
  });
}

/** Slides a highlight under the selected child (the one with class "on"), see .glide in app.css. */
export function glide(node: HTMLElement, _key: unknown) {
  let first = true;
  function place() {
    const on = node.querySelector<HTMLElement>(":scope > .on, :scope > * > .on");
    node.style.setProperty("--glide-o", on ? "1" : "0");
    if (!on || !on.offsetWidth) return;
    node.style.setProperty("--glide-x", on.offsetLeft + "px");
    node.style.setProperty("--glide-y", on.offsetTop + "px");
    node.style.setProperty("--glide-w", on.offsetWidth + "px");
    node.style.setProperty("--glide-h", on.offsetHeight + "px");
    if (first) {
      first = false;
      requestAnimationFrame(() => node.classList.add("glides"));
    }
  }
  const sizes = new ResizeObserver(place);
  sizes.observe(node);
  tick().then(place);
  return { update: () => void tick().then(place), destroy: () => sizes.disconnect() };
}
