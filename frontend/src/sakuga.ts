import { animate, createSpring, createTimeline, stagger, svg } from "animejs";
import { getThemeDef, isDarkTheme, isValidThemeId, type ThemeId, type ThemeVfxConfig } from "./themes";

export type FxMode = "ultra" | "calm";
export type ImpactTone = "cyan" | "gold" | "crimson" | "emerald";

const FX_STORAGE_KEY = "multirar.fxMode";

let fxMode: FxMode = (() => {
  try {
    const saved = localStorage.getItem(FX_STORAGE_KEY);
    return saved === "calm" ? "calm" : "ultra";
  } catch {
    return "ultra";
  }
})();

let pdfCalmMode = false;
let stageInitialized = false;
let canvasEl: HTMLCanvasElement | null = null;
let svgLayer: SVGSVGElement | null = null;
let domLayer: HTMLDivElement | null = null;
let emberRaf: number | null = null;
let scrollPauseUntil = 0;

interface EmberParticle {
  x: number;
  y: number;
  vx: number;
  vy: number;
  size: number;
  alpha: number;
  phase: number;
  color: string;
}

const embers: EmberParticle[] = [];
const spriteCache = new Map<string, HTMLCanvasElement>();
let activeVfx: ThemeVfxConfig = getThemeDef("multirar-light").vfx;

export function setSakugaTheme(themeId: ThemeId): void {
  activeVfx = getThemeDef(themeId).vfx;
  activeVfx.embers.forEach(getEmberSprite);
  for (let i = 0; i < embers.length; i++) {
    embers[i].color = activeVfx.embers[i % activeVfx.embers.length];
  }
}

function reducedMotion(): boolean {
  return typeof window !== "undefined" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

export function getFxMode(): FxMode {
  return fxMode;
}

export function setFxMode(next: FxMode): void {
  fxMode = next;
  try {
    localStorage.setItem(FX_STORAGE_KEY, next);
  } catch {
    // ignore storage restriction
  }
  syncEmberLoopState();
}

export function isSakugaActive(): boolean {
  return fxMode === "ultra" && !pdfCalmMode && !reducedMotion();
}

export function setPdfCalmMode(active: boolean): void {
  pdfCalmMode = active;
  document.documentElement.dataset.pdfCalm = String(active);
  syncEmberLoopState();
}

/**
 * Call during active user wheel/trackpad scrolling so 100% of GPU frame budget goes to silky scroll.
 */
export function notifyScrollActivity(): void {
  scrollPauseUntil = performance.now() + 180;
}

function getEmberSprite(color: string): HTMLCanvasElement {
  const cached = spriteCache.get(color);
  if (cached) return cached;
  const off = document.createElement("canvas");
  off.width = 24;
  off.height = 24;
  const c = off.getContext("2d");
  if (c) {
    const grad = c.createRadialGradient(12, 12, 0.8, 12, 12, 11);
    grad.addColorStop(0, "#ffffff");
    grad.addColorStop(0.28, color);
    grad.addColorStop(1, "rgba(0,0,0,0)");
    c.fillStyle = grad;
    c.fillRect(0, 0, 24, 24);
  }
  spriteCache.set(color, off);
  return off;
}

function resizeEmberCanvas(): void {
  if (!canvasEl) return;
  // 1x CSS pixel resolution + pre-rendered radial glow sprites: 4x fewer pixels, zero shadowBlur lag!
  canvasEl.width = Math.max(1, window.innerWidth);
  canvasEl.height = Math.max(1, window.innerHeight);
  canvasEl.style.width = `${window.innerWidth}px`;
  canvasEl.style.height = `${window.innerHeight}px`;
}

function seedEmbers(): void {
  embers.length = 0;
  const colors = activeVfx.embers;
  colors.forEach(getEmberSprite);
  const w = window.innerWidth || 1280;
  const h = window.innerHeight || 800;
  for (let i = 0; i < 22; i++) {
    embers.push({
      x: Math.random() * w,
      y: Math.random() * h,
      vx: (Math.random() - 0.35) * 0.36,
      vy: -(0.2 + Math.random() * 0.5),
      size: 7 + Math.random() * 8,
      alpha: 0.22 + Math.random() * 0.42,
      phase: Math.random() * Math.PI * 2,
      color: colors[i % colors.length],
    });
  }
}

function renderEmberFrame(now: number): void {
  if (!canvasEl || !isSakugaActive()) {
    emberRaf = null;
    return;
  }
  // Skip painting embers while user is actively scrolling so scrolling stays locked at 60/120Hz
  if (now < scrollPauseUntil) {
    emberRaf = requestAnimationFrame(renderEmberFrame);
    return;
  }

  const ctx = canvasEl.getContext("2d");
  if (!ctx) return;

  const w = canvasEl.width;
  const h = canvasEl.height;
  ctx.clearRect(0, 0, w, h);

  const attrTheme = document.documentElement.getAttribute("data-theme");
  const isDark = isValidThemeId(attrTheme) ? isDarkTheme(attrTheme) : attrTheme !== "multirar-light";
  ctx.globalCompositeOperation = isDark ? "lighter" : "source-over";
  const themeScale = isDark ? 0.72 : 0.34;

  for (let i = 0; i < embers.length; i++) {
    const p = embers[i];
    p.phase += 0.024;
    p.x += p.vx + Math.sin(p.phase) * 0.24;
    p.y += p.vy;
    if (p.y < -14) {
      p.y = h + 14;
      p.x = Math.random() * w;
    }
    if (p.x < -14) p.x = w + 14;
    if (p.x > w + 14) p.x = -14;

    const flicker = 0.68 + 0.32 * Math.sin(p.phase * 1.7);
    ctx.globalAlpha = p.alpha * flicker * themeScale;
    const half = p.size * 0.5;
    ctx.drawImage(getEmberSprite(p.color), p.x - half, p.y - half, p.size, p.size);
  }
  ctx.globalAlpha = 1;

  emberRaf = requestAnimationFrame(renderEmberFrame);
}

function syncEmberLoopState(): void {
  if (!canvasEl) return;
  if (isSakugaActive()) {
    canvasEl.style.opacity = "1";
    if (emberRaf === null) {
      emberRaf = requestAnimationFrame(renderEmberFrame);
    }
  } else {
    canvasEl.style.opacity = "0";
    if (emberRaf !== null) {
      cancelAnimationFrame(emberRaf);
      emberRaf = null;
    }
    const ctx = canvasEl.getContext("2d");
    if (ctx) ctx.clearRect(0, 0, canvasEl.width, canvasEl.height);
  }
}

export function initSakugaStage(): void {
  if (stageInitialized || typeof document === "undefined") return;
  stageInitialized = true;

  const layer = document.createElement("div");
  layer.id = "sakuga-vfx-layer";
  layer.setAttribute("aria-hidden", "true");
  layer.innerHTML = `
    <canvas id="sakuga-canvas"></canvas>
    <svg id="sakuga-svg" preserveAspectRatio="none"></svg>
    <div id="sakuga-dom"></div>
  `;
  document.body.appendChild(layer);

  canvasEl = layer.querySelector("#sakuga-canvas");
  svgLayer = layer.querySelector("#sakuga-svg");
  domLayer = layer.querySelector("#sakuga-dom");

  resizeEmberCanvas();
  seedEmbers();
  window.addEventListener("resize", resizeEmberCanvas, { passive: true });
  syncEmberLoopState();
}

/**
 * ufotable-inspired diagonal katana / energy breathing slash transition (zero-delay, crisp GPU draw).
 */
export function triggerSlashTransition(accent = activeVfx.defaultSlashAccent): void {
  if (!isSakugaActive() || !svgLayer || !domLayer) return;

  const w = window.innerWidth;
  const h = window.innerHeight;
  svgLayer.setAttribute("viewBox", `0 0 ${w} ${h}`);

  const ns = "http://www.w3.org/2000/svg";
  const g = document.createElementNS(ns, "g");

  const y1 = h * (0.66 + Math.random() * 0.14);
  const y2 = h * (0.16 + Math.random() * 0.14);
  const cx = w * 0.5;
  const cy = (y1 + y2) * 0.5 - 24;
  const d = `M ${-40} ${y1} Q ${cx} ${cy} ${w + 40} ${y2}`;

  const outerGlow = document.createElementNS(ns, "path");
  outerGlow.setAttribute("d", d);
  outerGlow.setAttribute("fill", "none");
  outerGlow.setAttribute("stroke", accent);
  outerGlow.setAttribute("stroke-width", "10");
  outerGlow.setAttribute("stroke-linecap", "round");
  outerGlow.setAttribute("opacity", "0.42");

  const coreSlash = document.createElementNS(ns, "path");
  coreSlash.setAttribute("d", d);
  coreSlash.setAttribute("fill", "none");
  coreSlash.setAttribute("stroke", "#ffffff");
  coreSlash.setAttribute("stroke-width", "3");
  coreSlash.setAttribute("stroke-linecap", "round");

  const echoSlash = document.createElementNS(ns, "path");
  echoSlash.setAttribute("d", `M ${-20} ${y1 + 14} Q ${cx + 10} ${cy + 12} ${w + 20} ${y2 + 10}`);
  echoSlash.setAttribute("fill", "none");
  echoSlash.setAttribute("stroke", activeVfx.tones.crimson.main);
  echoSlash.setAttribute("stroke-width", "2");
  echoSlash.setAttribute("stroke-linecap", "round");
  echoSlash.setAttribute("opacity", "0.72");

  g.append(outerGlow, echoSlash, coreSlash);
  svgLayer.appendChild(g);

  const drawables = svg.createDrawable([outerGlow, coreSlash, echoSlash]);
  const tl = createTimeline({
    onComplete: () => g.remove(),
  });
  tl.add(
    drawables,
    {
      draw: ["0 0", "0 1", "1 1"],
      duration: 300,
      delay: stagger(14),
      ease: "outExpo",
    },
    0
  );
  tl.add(
    g,
    {
      opacity: [1, 0],
      duration: 120,
      ease: "outQuad",
    },
    200
  );

  // Dead-centered cross-flare at slash midpoint
  const flareAnchor = document.createElement("div");
  flareAnchor.className = "sakuga-flare-anchor";
  flareAnchor.style.left = `${cx}px`;
  flareAnchor.style.top = `${cy + 12}px`;
  const flare = document.createElement("div");
  flare.className = "sakuga-flare";
  flare.style.setProperty("--flare-color", accent);
  flareAnchor.appendChild(flare);
  domLayer.appendChild(flareAnchor);

  animate(flare, {
    scale: [0.15, 1.25, 0],
    rotate: [-16, 12],
    opacity: [0, 1, 0],
    duration: 290,
    ease: "outExpo",
    onComplete: () => flareAnchor.remove(),
  });

  const sparks: HTMLElement[] = [];
  for (let i = 0; i < 10; i++) {
    const sp = document.createElement("div");
    sp.className = "sakuga-spark-abs";
    const t = 0.16 + Math.random() * 0.68;
    const sx = w * t;
    const sy = y1 * (1 - t) + y2 * t - 10;
    sp.style.left = `${sx}px`;
    sp.style.top = `${sy}px`;
    sp.style.background = i % 3 === 0 ? activeVfx.gfnSlashAccent : accent;
    domLayer.appendChild(sp);
    sparks.push(sp);
  }

  animate(sparks, {
    translateX: () => (Math.random() - 0.5) * 120,
    translateY: () => (Math.random() - 0.5) * 80 - 16,
    scale: [1, 0],
    opacity: [1, 0],
    duration: 300,
    delay: stagger(8),
    ease: "outCubic",
    onComplete: () => sparks.forEach((s) => s.remove()),
  });
}

/**
 * Dead-centered WIT Studio x ufotable comic/anime impact burst:
 * concentric rings + radial speed spikes + ember spray + dead-centered spring comic stamp.
 */
export function triggerImpactBurst(
  x: number,
  y: number,
  tone: ImpactTone = "cyan",
  stampText?: string
): void {
  if (!isSakugaActive() || !domLayer) return;

  const pal = activeVfx.tones[tone];
  const burstRoot = document.createElement("div");
  burstRoot.className = "sakuga-burst-root";
  burstRoot.style.left = `${x}px`;
  burstRoot.style.top = `${y}px`;
  domLayer.appendChild(burstRoot);

  // Dual concentric shockwave rings centered at (0, 0) inside burstRoot
  const ring1 = document.createElement("div");
  ring1.className = "sakuga-ring";
  ring1.style.borderColor = pal.main;

  const ring2 = document.createElement("div");
  ring2.className = "sakuga-ring";
  ring2.style.borderColor = "#ffffff";
  ring2.style.borderWidth = "1.5px";
  burstRoot.append(ring1, ring2);

  // Radial comic speed spikes radiating evenly from exact center (0, 0)
  const spikeCount = stampText ? 12 : 8;
  const spikes: HTMLElement[] = [];
  for (let i = 0; i < spikeCount; i++) {
    const spike = document.createElement("div");
    spike.className = "sakuga-spike";
    const angle = (360 / spikeCount) * i;
    spike.style.background = i % 2 === 0 ? pal.main : pal.ink;
    spike.style.transform = `rotate(${angle}deg)`;
    burstRoot.appendChild(spike);
    spikes.push(spike);
  }

  // Sparks positioned ABSOLUTE at (0, 0) inside burstRoot so they radiate dead-center from (x, y)
  const sparkCount = stampText ? 14 : 7;
  const sparks: HTMLElement[] = [];
  for (let i = 0; i < sparkCount; i++) {
    const sp = document.createElement("div");
    sp.className = "sakuga-spark";
    sp.style.background = i % 3 === 0 ? "#ffffff" : pal.main;
    burstRoot.appendChild(sp);
    sparks.push(sp);
  }

  const tl = createTimeline({
    onComplete: () => burstRoot.remove(),
  });

  tl.add(
    ring1,
    {
      scale: [0.18, stampText ? 3.1 : 1.9],
      opacity: [0.95, 0],
      duration: stampText ? 380 : 250,
      ease: "outExpo",
    },
    0
  );
  tl.add(
    ring2,
    {
      scale: [0.12, stampText ? 2.1 : 1.35],
      opacity: [0.85, 0],
      duration: stampText ? 320 : 210,
      ease: "outExpo",
    },
    30
  );
  tl.add(
    spikes,
    {
      scaleX: [0.25, 1.25, 0],
      opacity: [1, 0],
      duration: 260,
      delay: stagger(5),
      ease: "outExpo",
    },
    0
  );
  tl.add(
    sparks,
    {
      translateX: () => (Math.random() - 0.5) * (stampText ? 160 : 88),
      translateY: () => (Math.random() - 0.5) * (stampText ? 130 : 76),
      scale: [1.1, 0],
      opacity: [1, 0],
      duration: stampText ? 420 : 270,
      delay: stagger(6),
      ease: "outCubic",
    },
    0
  );

  if (stampText) {
    // Outer anchor holds translate(-50%, -50%) so animejs never overwrites centering!
    const stampAnchor = document.createElement("div");
    stampAnchor.className = "sakuga-stamp-anchor";
    stampAnchor.style.left = `${Math.min(Math.max(x, 150), window.innerWidth - 150)}px`;
    stampAnchor.style.top = `${Math.max(82, y - 34)}px`;

    const stamp = document.createElement("div");
    stamp.className = "sakuga-comic-stamp";
    stamp.textContent = stampText;
    stamp.style.setProperty("--stamp-accent", pal.main);
    stamp.style.setProperty("--stamp-bg", pal.bg);
    stamp.style.setProperty("--stamp-ink", pal.ink);
    stampAnchor.appendChild(stamp);
    domLayer.appendChild(stampAnchor);

    const stampTl = createTimeline({
      onComplete: () => stampAnchor.remove(),
    });
    stampTl.add(stamp, {
      scale: [0.45, 1.08, 1],
      rotate: [-8, -2],
      opacity: [0, 1],
      translateY: [14, -10],
      ease: createSpring({ mass: 0.75, stiffness: 460, damping: 18 }),
    });
    stampTl.add(
      stamp,
      {
        opacity: [1, 0],
        translateY: [-10, -34],
        scale: [1, 0.94],
        duration: 220,
        ease: "inQuad",
      },
      780
    );

    const stage = document.getElementById("main-stage");
    if (stage && !pdfCalmMode) {
      animate(stage, {
        translateX: [0, -2, 2, -1, 0],
        duration: 110,
        ease: "outQuad",
      });
    }
  }
}

/**
 * Generates 36-ray manga concentration lines SVG for dropzones & focal heroes.
 */
export function renderSpeedLinesSvg(): string {
  const rays: string[] = [];
  const cx = 400;
  const cy = 160;
  const count = 36;
  for (let i = 0; i < count; i++) {
    const a = (i / count) * Math.PI * 2;
    const inner = i % 2 === 0 ? 118 : 142;
    const outer = 460;
    const spread = 0.022;
    const x1 = (cx + Math.cos(a) * inner).toFixed(1);
    const y1 = (cy + Math.sin(a) * inner * 0.62).toFixed(1);
    const x2 = (cx + Math.cos(a - spread) * outer).toFixed(1);
    const y2 = (cy + Math.sin(a - spread) * outer * 0.62).toFixed(1);
    const x3 = (cx + Math.cos(a + spread) * outer).toFixed(1);
    const y3 = (cy + Math.sin(a + spread) * outer * 0.62).toFixed(1);
    rays.push(`<polygon points="${x1},${y1} ${x2},${y2} ${x3},${y3}" fill="currentColor" opacity="${i % 3 === 0 ? "0.22" : "0.12"}" />`);
  }
  return `<svg class="manga-speedlines" viewBox="0 0 800 320" preserveAspectRatio="none" aria-hidden="true">${rays.join("")}</svg>`;
}

export function animateDropzoneConcentration(el: HTMLElement | null, active: boolean): void {
  if (!el) return;
  el.dataset.active = String(active);
  if (reducedMotion()) return;
  const lines = el.querySelector<SVGElement>(".manga-speedlines");
  animate(el, {
    scale: active ? 1.012 : 1,
    duration: 150,
    ease: "outCubic",
  });
  if (lines) {
    animate(lines, {
      opacity: active ? 0.92 : 0.24,
      duration: 160,
      ease: "outExpo",
    });
  }
}

/**
 * Multi-ring ufotable arcane geometric NIST PQC Vault crest SVG.
 */
export function renderVaultCrestSvg(size = 64): string {
  return `<svg class="pqc-vault-crest shrink-0" xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 120 120" fill="none" aria-hidden="true">
    <g class="crest-ring-outer" style="transform-origin:60px 60px">
      <circle class="crest-path" cx="60" cy="60" r="54" stroke="currentColor" stroke-width="1.6" stroke-dasharray="6 4" opacity="0.65"/>
      <polygon class="crest-path" points="60,8 105,34 105,86 60,112 15,86 15,34" stroke="currentColor" stroke-width="1.8" opacity="0.85"/>
    </g>
    <g class="crest-ring-mid" style="transform-origin:60px 60px">
      <circle class="crest-path" cx="60" cy="60" r="39" stroke="var(--mr-sakuga-cyan, #00d2ff)" stroke-width="1.4" opacity="0.85"/>
      <polygon class="crest-path" points="60,21 94,60 60,99 26,60" stroke="var(--mr-sakuga-gold, #ffb800)" stroke-width="1.6" opacity="0.9"/>
      <polygon class="crest-path" points="32,32 88,32 88,88 32,88" stroke="var(--mr-sakuga-cyan, #00d2ff)" stroke-width="1.2" opacity="0.55"/>
    </g>
    <g class="crest-core" style="transform-origin:60px 60px">
      <polygon class="crest-path" points="60,41 76,50.5 76,69.5 60,79 44,69.5 44,50.5" fill="color-mix(in oklab, var(--mr-sakuga-cyan, #00d2ff) 16%, transparent)" stroke="var(--mr-sakuga-cyan, #00d2ff)" stroke-width="2"/>
      <path class="crest-path" d="M52 60 L58 66 L70 53" stroke="var(--color-success, #10e58c)" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/>
    </g>
  </svg>`;
}

export function animateVaultCrest(root: ParentNode = document): void {
  if (reducedMotion()) return;
  const crests = root.querySelectorAll<SVGElement>(".pqc-vault-crest");
  if (crests.length === 0) return;

  crests.forEach((crest) => {
    const paths = crest.querySelectorAll<SVGGeometryElement>(".crest-path");
    if (paths.length) {
      const drawables = svg.createDrawable(Array.from(paths));
      animate(drawables, {
        draw: ["0 0", "0 1"],
        duration: 460,
        delay: stagger(24),
        ease: "outExpo",
      });
    }
    if (fxMode === "ultra") {
      const outer = crest.querySelector(".crest-ring-outer");
      const mid = crest.querySelector(".crest-ring-mid");
      if (outer) {
        animate(outer, { rotate: 360, duration: 28000, loop: true, ease: "linear" });
      }
      if (mid) {
        animate(mid, { rotate: -360, duration: 19000, loop: true, ease: "linear" });
      }
    }
  });
}

/**
 * Scramble-decode HUD text animation powered by anime.js.
 */
export function animateScrambleText(el: HTMLElement | null, finalValue: string): void {
  if (!el) return;
  if (reducedMotion() || fxMode === "calm") {
    el.textContent = finalValue;
    return;
  }
  const alphabet = "0123456789ABCDEF#/<>*";
  const prog = { v: 0 };
  const len = finalValue.length;
  animate(prog, {
    v: 1,
    duration: 280,
    ease: "outExpo",
    onUpdate: () => {
      const fixedCount = Math.floor(prog.v * len);
      let out = finalValue.slice(0, fixedCount);
      for (let i = fixedCount; i < len; i++) {
        const ch = finalValue[i];
        out += ch === " " ? " " : alphabet[Math.floor(Math.random() * alphabet.length)];
      }
      el.textContent = out;
    },
    onComplete: () => {
      el.textContent = finalValue;
    },
  });
}

/**
 * Subtle one-time page settle strictly for newly rendered PDF pages (zero scroll blocking).
 */
export function animatePdfPageScrollReveal(sheet: HTMLElement): void {
  if (reducedMotion() || sheet.dataset.pdfRevealed === "1") return;
  sheet.dataset.pdfRevealed = "1";
  animate(sheet, {
    opacity: [0.94, 1],
    duration: 150,
    ease: "outQuad",
  });
}
