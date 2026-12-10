import { animate } from "animejs";
import { L } from "./i18n";
import { isSakugaActive, triggerImpactBurst } from "./sakuga";
import { getSableAvatarUrl } from "./themes";

export type SablePetMood = "idle" | "working" | "happy" | "calm";

const PET_ENABLED_KEY = "multirar.sablePet.enabled";
const PET_DOCKED_KEY = "multirar.sablePet.docked";

let hostEl: HTMLDivElement | null = null;
let bubbleEl: HTMLDivElement | null = null;
let bubbleTimer: number | null = null;
let currentMood: SablePetMood = "idle";
let tipIndex = 0;

function getTips(): Array<{ id: string; en: string }> {
  return [
    {
      id: "SABLE siap! Seret file apa saja untuk mengemas brankas .gfn.",
      en: "SABLE ready! Drop any file to pack a Post-Quantum .gfn vault.",
    },
    {
      id: "Multi Rar · SABLE: proteksi ML-KEM-1024 & ML-DSA-87 aktif.",
      en: "Multi Rar · SABLE: ML-KEM-1024 & ML-DSA-87 protection active.",
    },
    {
      id: "Visor Optic Cyan siap menjalankan OCR offline dan hapus latar.",
      en: "Optic Cyan visor ready for offline OCR & background removal.",
    },
    {
      id: "Geser aku ke mana saja di layar, atau klik tombol (−) untuk melipat.",
      en: "Drag me anywhere on screen, or click (−) to dock me neatly.",
    },
  ];
}

export function isSablePetEnabled(): boolean {
  try {
    return localStorage.getItem(PET_ENABLED_KEY) !== "off";
  } catch {
    return true;
  }
}

export function setSablePetEnabled(enabled: boolean): void {
  try {
    localStorage.setItem(PET_ENABLED_KEY, enabled ? "on" : "off");
  } catch {
    // ignore storage errors
  }
  if (!hostEl) {
    if (enabled) initSablePet();
    return;
  }
  hostEl.classList.toggle("hidden", !enabled);
  if (enabled) {
    showSableBubble(L("SABLE kembali bertugas!", "SABLE back on duty!"), 2400);
  }
}

function isDocked(): boolean {
  try {
    return localStorage.getItem(PET_DOCKED_KEY) === "1";
  } catch {
    return false;
  }
}

function setDocked(docked: boolean): void {
  try {
    localStorage.setItem(PET_DOCKED_KEY, docked ? "1" : "0");
  } catch {
    // ignore storage errors
  }
  if (!hostEl) return;
  hostEl.dataset.docked = String(docked);
}

export function showSableBubble(text: string, durationMs = 3400): void {
  if (!hostEl || !bubbleEl || hostEl.classList.contains("hidden") || hostEl.dataset.docked === "true") return;
  bubbleEl.textContent = text;
  bubbleEl.dataset.visible = "true";
  if (bubbleTimer !== null) window.clearTimeout(bubbleTimer);
  bubbleTimer = window.setTimeout(() => {
    if (bubbleEl) bubbleEl.dataset.visible = "false";
    bubbleTimer = null;
  }, durationMs);
}

export function setSablePetMood(mood: SablePetMood, message?: string): void {
  currentMood = mood;
  if (!hostEl) return;
  hostEl.dataset.mood = mood;
  if (mood === "happy" && isSakugaActive()) {
    const body = hostEl.querySelector<HTMLElement>(".sable-pet-body");
    if (body) {
      animate(body, {
        translateY: [0, -14, 0],
        scale: [1, 1.07, 1],
        duration: 460,
        ease: "outBack(1.8)",
      });
    }
  }
  if (message) {
    showSableBubble(message, mood === "working" ? 4200 : 3000);
  }
}

export function initSablePet(): void {
  if (hostEl) return;

  const host = document.createElement("div");
  host.id = "sable-pet-host";
  host.dataset.mood = currentMood;
  host.dataset.docked = String(isDocked());
  if (!isSablePetEnabled()) host.classList.add("hidden");

  const avatarUrl = getSableAvatarUrl();
  host.innerHTML = `
    <div id="sable-pet-bubble" class="sable-pet-bubble" data-visible="false" role="status" aria-live="polite"></div>
    <div class="sable-pet-stage">
      <button type="button" id="sable-pet-dock-btn" class="sable-pet-ctrl" title="${L("Lipat ke dock", "Dock SABLE")}" aria-label="${L("Lipat SABLE", "Dock SABLE")}">−</button>
      <div class="sable-pet-body" title="${L("SABLE · Klik untuk menyapa, seret untuk memindahkan", "SABLE · Click to interact, drag to move")}">
        <span class="sable-pet-aura" aria-hidden="true"></span>
        <img src="${avatarUrl}" alt="SABLE Pet" class="sable-pet-img" draggable="false" />
        <span class="sable-pet-tag font-mono-tech">SABLE</span>
      </div>
    </div>
    <button type="button" id="sable-pet-restore-btn" class="sable-pet-pill" title="${L("Tampilkan avatar SABLE", "Restore SABLE pet")}">
      <img src="${avatarUrl}" alt="SABLE" class="w-5 h-5 object-contain" draggable="false" />
      <span class="font-mono-tech text-[10.5px] font-semibold tracking-wider">SABLE</span>
    </button>
  `;

  document.body.appendChild(host);
  hostEl = host;
  bubbleEl = host.querySelector<HTMLDivElement>("#sable-pet-bubble");

  const dockBtn = host.querySelector<HTMLButtonElement>("#sable-pet-dock-btn");
  const restoreBtn = host.querySelector<HTMLButtonElement>("#sable-pet-restore-btn");
  const bodyEl = host.querySelector<HTMLDivElement>(".sable-pet-body");

  dockBtn?.addEventListener("click", (ev) => {
    ev.stopPropagation();
    setDocked(true);
  });

  restoreBtn?.addEventListener("click", () => {
    setDocked(false);
    showSableBubble(L("SABLE aktif di layar!", "SABLE active on screen!"), 2200);
  });

  if (bodyEl) {
    let dragging = false;
    let moved = false;
    let startX = 0;
    let startY = 0;
    let startLeft = 0;
    let startTop = 0;

    bodyEl.addEventListener("pointerdown", (ev) => {
      if (ev.button !== 0) return;
      dragging = true;
      moved = false;
      startX = ev.clientX;
      startY = ev.clientY;
      const rect = host.getBoundingClientRect();
      startLeft = rect.left;
      startTop = rect.top;
      bodyEl.setPointerCapture(ev.pointerId);
    });

    bodyEl.addEventListener("pointermove", (ev) => {
      if (!dragging) return;
      const dx = ev.clientX - startX;
      const dy = ev.clientY - startY;
      if (!moved && Math.hypot(dx, dy) < 5) return;
      moved = true;
      const maxX = Math.max(8, window.innerWidth - host.offsetWidth - 8);
      const maxY = Math.max(8, window.innerHeight - host.offsetHeight - 8);
      const nextLeft = Math.min(maxX, Math.max(8, startLeft + dx));
      const nextTop = Math.min(maxY, Math.max(8, startTop + dy));
      host.style.left = `${nextLeft}px`;
      host.style.top = `${nextTop}px`;
      host.style.right = "auto";
      host.style.bottom = "auto";
    });

    bodyEl.addEventListener("pointerup", (ev) => {
      if (!dragging) return;
      dragging = false;
      if (bodyEl.hasPointerCapture(ev.pointerId)) {
        bodyEl.releasePointerCapture(ev.pointerId);
      }
      if (!moved) {
        const tips = getTips();
        const tip = tips[tipIndex % tips.length];
        tipIndex += 1;
        setSablePetMood("happy", L(tip.id, tip.en));
        triggerImpactBurst(ev.clientX, ev.clientY, "cyan", "SABLE");
        window.setTimeout(() => {
          if (currentMood === "happy") setSablePetMood("idle");
        }, 700);
      }
    });
  }

  window.setTimeout(() => {
    if (isSablePetEnabled() && !isDocked()) {
      showSableBubble(L("SABLE siap membantu di Multi Rar!", "SABLE ready to assist in Multi Rar!"), 3200);
    }
  }, 900);
}
