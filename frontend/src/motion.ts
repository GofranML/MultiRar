import { animate, createTimeline, stagger, svg } from "animejs";

function reducedMotion(): boolean {
  return typeof window !== "undefined" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

export function animateViewTransition(container: HTMLElement | null): void {
  if (!container || reducedMotion()) return;
  animate(container, { opacity: [0.88, 1], translateY: [4, 0], duration: 120, ease: "outCubic" });
}

export function animateBentoCards(selector = ".bento-card"): void {
  if (reducedMotion()) return;
  const cards = document.querySelectorAll(selector);
  const tiles = document.querySelectorAll(".action-tile");
  if (cards.length === 0) return;
  const tl = createTimeline({ defaults: { ease: "outQuint" } });
  tl.add(cards, { opacity: [0, 1], translateY: [6, 0], duration: 165, delay: stagger(12) }, 0);
  if (tiles.length) tl.add(tiles, { opacity: [0, 1], translateY: [5, 0], duration: 150, delay: stagger(10) }, 0);
}

export function animateBrandDraw(root: ParentNode = document): void {
  if (reducedMotion()) return;
  const paths = root.querySelectorAll(".drop-reticle path");
  if (paths.length === 0) return;
  const drawables = svg.createDrawable(Array.from(paths) as unknown as SVGGeometryElement[]);
  animate(drawables, { draw: ["0 0", "0 1"], delay: stagger(25), duration: 420, ease: "outExpo" });
}

export function animateSidebarIndicator(pill: HTMLElement | null, target: HTMLElement | null, instant = false): void {
  if (!pill || !target) return;
  const pillH = pill.offsetHeight || 18;
  const top = target.offsetTop + (target.offsetHeight - pillH) / 2;
  if (instant || reducedMotion()) {
    pill.style.transform = `translateY(${top}px)`;
    pill.style.opacity = "1";
    return;
  }
  animate(pill, { translateY: top, opacity: 1, duration: 140, ease: "outQuint" });
}

export function animateDropzoneState(el: HTMLElement | null, active: boolean): void {
  if (!el) return;
  el.dataset.active = String(active);
  if (reducedMotion()) return;
  animate(el, { scale: active ? 1.012 : 1, duration: 130, ease: "outCubic" });
}

export function animateQueueItems(selector = ".file-row"): void {
  if (reducedMotion()) return;
  const rows = document.querySelectorAll(selector);
  if (rows.length === 0) return;
  animate(rows, { opacity: [0, 1], translateX: [-5, 0], duration: 140, delay: stagger(10), ease: "outCubic" });
}

export function animateNumber(el: HTMLElement | null, to: number, fmt: (n: number) => string, from = 0): void {
  if (!el) return;
  if (reducedMotion()) {
    el.textContent = fmt(to);
    return;
  }
  const state = { v: from };
  animate(state, {
    v: to,
    duration: 280,
    ease: "outExpo",
    onUpdate: () => {
      el.textContent = fmt(state.v);
    },
  });
}

export function bindTactileButtons(root: ParentNode = document): void {
  if (reducedMotion()) return;
  root.querySelectorAll<HTMLElement>(".action-tile, .ui-btn").forEach((el) => {
    if (el.dataset.tactile || el.closest("#pdf-viewport")) return;
    el.dataset.tactile = "1";
    el.addEventListener("pointerdown", () => {
      if (el.hasAttribute("disabled")) return;
      animate(el, { scale: 0.96, duration: 55, ease: "outQuad" });
    });
    const release = () => animate(el, { scale: 1, duration: 120, ease: "outCubic" });
    el.addEventListener("pointerup", release);
    el.addEventListener("pointerleave", release);
    el.addEventListener("pointercancel", release);
  });
}

export function animateToastIn(node: HTMLElement): void {
  if (reducedMotion()) return;
  animate(node, { opacity: [0, 1], translateX: [16, 0], duration: 150, ease: "outCubic" });
}

export function animateToastOut(node: HTMLElement, onDone: () => void): void {
  if (reducedMotion()) {
    onDone();
    return;
  }
  animate(node, { opacity: [1, 0], translateX: [0, 14], duration: 120, ease: "outQuad", onComplete: onDone });
}

export function animateSplashOut(el: HTMLElement, onDone: () => void): void {
  if (reducedMotion()) {
    onDone();
    return;
  }
  animate(el, { opacity: [1, 0], duration: 120, ease: "outQuad", onComplete: onDone });
}

export function animateProgressGlow(el: HTMLElement | null): void {
  if (!el || reducedMotion()) return;
  animate(el, { scaleX: [0.99, 1], duration: 120, ease: "outQuad" });
}

export function brandMarkSvg(size = 28): string {
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="${size}" height="${size}" aria-hidden="true">
    <defs>
      <linearGradient id="mr-blade" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0%" stop-color="#00D2FF"/>
        <stop offset="100%" stop-color="#1E5AE8"/>
      </linearGradient>
    </defs>
    <rect x="14" y="14" width="228" height="228" rx="44" fill="#0B1120" stroke="#00D2FF" stroke-width="6"/>
    <path d="M54 188V68L92 48V188H54Z" fill="url(#mr-blade)"/>
    <path d="M92 48L128 112L164 48V104L128 164L92 104V48Z" fill="#10E58C"/>
    <path d="M164 48L202 68V188H164V48Z" fill="url(#mr-blade)"/>
    <path d="M106 174H150L128 204L106 174Z" fill="#FFB800"/>
    <path d="M40 202L216 54" stroke="#FF3355" stroke-width="5" stroke-linecap="round" opacity="0.65"/>
  </svg>`;
}
