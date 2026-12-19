// Tooltips for every element with a `title`. The web view's own tooltips
// are unreliable (none while the window is inactive, none in the macOS
// title bar area, lost whenever the element re-renders), so titles are
// moved to `data-tip` and shown by this one tooltip instead.

const DELAY = 500;
/** Moving to the next element shortly after a tooltip was shown shows its tooltip at once. */
const WARM = 400;
const SELECTOR = '[title], [data-tip]';

let tip: HTMLDivElement | null = null;
let anchor: HTMLElement | null = null;
let timer: ReturnType<typeof setTimeout> | undefined;
let hiddenAt = 0;
let shown = false;

/** Moves an element's title to data-tip (keeping it as the accessible name). */
function adopt(el: Element) {
  const title = el.getAttribute('title');
  if (title === null) return;
  el.removeAttribute('title');
  if (title) {
    el.setAttribute('data-tip', title);
    if (!el.hasAttribute('aria-label') && !el.textContent?.trim()) el.setAttribute('aria-label', title);
  } else {
    el.removeAttribute('data-tip');
  }
}

function target(x: number, y: number): HTMLElement | null {
  // elementFromPoint also finds disabled buttons, which get no mouse events.
  const hit = document.elementFromPoint(x, y);
  const el = hit?.closest(SELECTOR) as HTMLElement | null;
  if (el) adopt(el);
  return el?.getAttribute('data-tip') ? el : null;
}

function show() {
  if (!anchor || !anchor.isConnected) return hide();
  const text = anchor.getAttribute('data-tip');
  if (!text) return hide();
  tip ??= Object.assign(document.createElement('div'), { className: 'tooltip', role: 'tooltip' });
  if (!tip.isConnected) document.body.appendChild(tip);
  tip.textContent = text;
  tip.style.left = '0px';
  tip.style.top = '0px';
  tip.classList.add('on');
  const r = anchor.getBoundingClientRect();
  const t = tip.getBoundingClientRect();
  const gap = 6;
  let top = r.bottom + gap;
  if (top + t.height > window.innerHeight - 4) top = r.top - gap - t.height;
  const left = Math.min(Math.max(4, r.left + r.width / 2 - t.width / 2), window.innerWidth - t.width - 4);
  tip.style.left = `${Math.round(left)}px`;
  tip.style.top = `${Math.round(Math.max(4, top))}px`;
  shown = true;
}

function hide() {
  clearTimeout(timer);
  if (shown) hiddenAt = performance.now();
  shown = false;
  anchor = null;
  tip?.classList.remove('on');
}

function over(el: HTMLElement | null) {
  if (el === anchor) return;
  const warm = shown || performance.now() - hiddenAt < WARM;
  hide();
  if (!el) return;
  anchor = el;
  timer = setTimeout(show, warm ? 0 : DELAY);
}

/** Starts handling tooltips; returns a function that stops it. */
export function installTooltips(): () => void {
  const move = (e: PointerEvent) => {
    if (e.pointerType === 'touch') return;
    over(target(e.clientX, e.clientY));
  };
  const leave = (e: PointerEvent) => {
    if (!e.relatedTarget) hide();
  };
  const dismiss = () => {
    hide();
    hiddenAt = 0;
  };
  // A title set again later (a re-render) must not bring the system tooltip back.
  const observer = new MutationObserver((list) => {
    for (const m of list) {
      if (m.type === 'attributes') adopt(m.target as Element);
      if (m.target === anchor && shown) show();
    }
  });
  observer.observe(document.body, { subtree: true, attributes: true, attributeFilter: ['title', 'data-tip'] });
  document.addEventListener('pointermove', move, { passive: true });
  document.addEventListener('pointerout', leave);
  document.addEventListener('pointerdown', dismiss, true);
  document.addEventListener('keydown', dismiss, true);
  document.addEventListener('wheel', dismiss, { capture: true, passive: true });
  window.addEventListener('blur', dismiss);
  return () => {
    observer.disconnect();
    document.removeEventListener('pointermove', move);
    document.removeEventListener('pointerout', leave);
    document.removeEventListener('pointerdown', dismiss, true);
    document.removeEventListener('keydown', dismiss, true);
    document.removeEventListener('wheel', dismiss, true);
    window.removeEventListener('blur', dismiss);
    hide();
    tip?.remove();
  };
}
