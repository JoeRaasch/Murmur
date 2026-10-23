/**
 * Scrolls to an element a search result points at and lights it up briefly (`data-flash`, see
 * app.css). The element may not exist yet (the page is still opening, results are loading), so
 * `find` is tried every frame for up to `waitMs`, after an optional `delayMs` (a section sliding
 * open). Returns a function that stops waiting.
 */
export function reveal(
  find: () => HTMLElement | null,
  { block = "center", waitMs = 1500, delayMs = 0 }: { block?: ScrollLogicalPosition; waitMs?: number; delayMs?: number } = {},
) {
  const until = performance.now() + delayMs + waitMs;
  let frame = 0;
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const tick = () => {
    const el = find();
    if (!el) {
      if (performance.now() < until) frame = requestAnimationFrame(tick);
      return;
    }
    el.scrollIntoView({ behavior: reduced ? "auto" : "smooth", block });
    flash(el);
  };
  const start = window.setTimeout(() => (frame = requestAnimationFrame(tick)), delayMs);
  return () => {
    window.clearTimeout(start);
    cancelAnimationFrame(frame);
  };
}

/** Lights the element up once (restarting the animation if it's already lit). */
export function flash(el: HTMLElement) {
  const token = String(performance.now());
  el.removeAttribute("data-flash");
  void el.offsetWidth;
  el.setAttribute("data-flash", token);
  // The animation (app.css, [data-flash]::after) lasts 1.8 s.
  window.setTimeout(() => el.getAttribute("data-flash") === token && el.removeAttribute("data-flash"), 1900);
}
