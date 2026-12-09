import "./styles/app.css";
import { baseName, escapeHtml, formatBytes, pickFiles, safeInvoke, subscribeFileDrop, subscribeProgress } from "./bridge";
import { icon, type IconName } from "./icons";
import {
  animateBentoCards,
  animateBrandDraw,
  animateProgressGlow,
  animateQueueItems,
  animateSidebarIndicator,
  animateToastIn,
  animateToastOut,
  animateViewTransition,
  bindTactileButtons,
  brandMarkSvg,
} from "./motion";
import {
  animateDropzoneConcentration,
  animateVaultCrest,
  getFxMode,
  initSakugaStage,
  notifyScrollActivity,
  setFxMode,
  setPdfCalmMode,
  triggerImpactBurst,
  triggerSlashTransition,
} from "./sakuga";
import { NAV_GROUPS, type HistoryRecord, type NavId, type ProgressEventPayload, type SystemTelemetry } from "./types";
import { renderDashboard, renderRecentOrFavorites, type AppRuntimeContext } from "./views/home";
import { renderCompressionView } from "./views/compression";
import { renderConverterView } from "./views/conversion";
import { renderViewerEditorView } from "./views/viewer";
import { renderOcrView } from "./views/ocr";
import { renderSettingsView } from "./views/settings";

type Theme = "multirar-light" | "multirar-dark";

interface StartupIntent {
  action: string;
  paths: string[];
}

const NAV_ICONS: Record<NavId, IconName> = {
  dashboard: "dashboard",
  recent: "clock",
  favorites: "star",
  history: "activity",
  compress: "archive",
  extract: "download",
  "gfn-archive": "shield-check",
  "archive-manager": "folder-tree",
  converter: "arrow-left-right",
  "batch-converter": "layers",
  "conversion-history": "clock",
  "view-documents": "file-text",
  "view-images": "image",
  "view-videos": "film",
  "view-audio": "headphones",
  "view-pdf": "file-check",
  "view-text": "code",
  "ocr-workspace": "scan-text",
  "batch-ocr": "layers",
  "ocr-history": "clock",
  "settings-general": "settings",
  "settings-appearance": "sun",
  "settings-performance": "sliders",
  "settings-compression": "archive",
  "settings-security": "lock",
  "settings-associations": "file-text",
  "settings-windows": "panel-left",
  "settings-about": "sparkles",
};

const NAV_TITLES: Record<string, string> = {};
NAV_GROUPS.forEach((g) => g.items.forEach((i) => (NAV_TITLES[i.id] = i.label)));
NAV_TITLES["gfn-archive"] = "GFN Secure Vault";

function resolveNavForPath(path: string): NavId {
  const lower = path.trim().toLowerCase();
  if (lower.endsWith(".pdf")) return "view-pdf";
  if (/\.(gfn|zip|7z|rar|tar|gz|zst|xz|bz2)$/.test(lower) || lower.includes(".gfn.part")) return "archive-manager";
  if (/\.(png|jpg|jpeg|webp|bmp|gif|tiff|tif|ico|svg)$/.test(lower)) return "view-images";
  if (/\.(docx|odt|xlsx|xls|ods|pptx|csv|tsv)$/.test(lower)) return "view-documents";
  if (/\.(mp4|mkv|webm|mov|avi)$/.test(lower)) return "view-videos";
  if (/\.(mp3|wav|flac|ogg|m4a|aac)$/.test(lower)) return "view-audio";
  return "view-text";
}

function resolveNavForStartupIntent(intent: StartupIntent | null): NavId {
  if (!intent || !intent.paths || intent.paths.length === 0) return "dashboard";
  if (intent.action === "open") return resolveNavForPath(intent.paths[0]);
  const routeMap: Record<string, NavId> = {
    "compress-dialog": "gfn-archive",
    "quick-gfn": "gfn-archive",
    "encrypt-gfn": "gfn-archive",
    "extract-here": "extract",
    "extract-folder": "extract",
    "test-archive": "extract",
    convert: "converter",
    info: "dashboard",
  };
  return routeMap[intent.action] ?? "dashboard";
}

// Read synchronously injected startup intent from Rust WebviewWindowBuilder::initialization_script (0 ms latency!)
const injectedIntent: StartupIntent | null = (window as unknown as { __MULTIRAR_STARTUP_INTENT__?: StartupIntent | null })
  .__MULTIRAR_STARTUP_INTENT__ ?? null;

let currentNav: NavId = resolveNavForStartupIntent(injectedIntent);
let theme: Theme = window.matchMedia("(prefers-color-scheme: dark)").matches ? "multirar-dark" : "multirar-light";
let activeFiles: string[] = injectedIntent?.paths?.length ? [...injectedIntent.paths] : [];
let recentFiles: string[] = injectedIntent?.paths?.length ? [...injectedIntent.paths] : [];
let favorites: string[] = [];
let historyList: HistoryRecord[] = [];
let latestTelemetry: SystemTelemetry | null = null;
let activeJob: ProgressEventPayload | null = null;
let sidebarHidden = false;

function initShell(): void {
  const app = document.getElementById("app");
  if (!app) return;
  document.documentElement.setAttribute("data-theme", theme);

  app.innerHTML = `
    <header class="h-[52px] shrink-0 border-b glass-toolbar px-3 flex items-center justify-between gap-3">
      <div class="flex items-center gap-2.5 min-w-0">
        <button id="sidebar-toggle" class="ui-btn ui-btn-ghost icon-btn" aria-label="Toggle sidebar (Ctrl+B)" title="Toggle sidebar (Ctrl+B)">${icon("panel-left", 18)}</button>
        ${brandMarkSvg(24)}
        <span class="font-semibold text-sm tracking-tight">Multi Rar</span>
        <span class="text-muted">${icon("chevron-right", 14)}</span>
        <span id="crumb" class="text-sm font-medium truncate">Dashboard</span>
      </div>
      <div class="flex items-center gap-2 shrink-0">
        <span class="toolbar-pill tabular-nums" id="hdr-telem">${icon("cpu", 14)}<span id="hdr-cpu">CPU 0%</span><span aria-hidden="true">·</span>${icon("hard-drive", 14)}<span id="hdr-ram">RAM 0 B</span></span>
        <button id="hdr-fx-toggle" class="ui-btn ui-btn-sm ui-btn-secondary" title="Toggle WIT x ufotable Sakuga VFX mode">${icon("sparkles", 14)}<span id="hdr-fx-lbl">FX: ${getFxMode().toUpperCase()}</span></button>
        <button id="hdr-add" class="ui-btn ui-btn-sm ui-btn-secondary" title="Add files (Ctrl+O)">${icon("plus", 15)}Add Files</button>
        <div class="ui-segmented" role="group" aria-label="Appearance">
          <button id="theme-light" class="ui-seg" data-active="false" aria-label="Light appearance">${icon("sun", 15)}</button>
          <button id="theme-dark" class="ui-seg" data-active="false" aria-label="Dark appearance">${icon("moon", 15)}</button>
        </div>
      </div>
    </header>

    <div class="flex-1 flex min-h-0 overflow-hidden">
      <aside id="sidebar" class="w-60 shrink-0 border-r glass-sidebar overflow-y-auto px-3 py-3">
        <nav aria-label="Primary Navigation" class="relative space-y-4 pl-1.5">
          <div id="sidebar-active-pill"></div>
          ${NAV_GROUPS.map(
            (g) => `<div>
              <div class="px-2.5 pb-1 text-[11px] font-semibold text-muted uppercase tracking-wider">${escapeHtml(g.group)}</div>
              <ul class="space-y-0.5">
                ${g.items
                  .map(
                    (it) => `<li>
                      <button data-nav="${it.id}" data-active="false" class="nav-btn">
                        ${icon(NAV_ICONS[it.id], 16)}
                        <span class="nav-label">${escapeHtml(it.label)}</span>
                        ${it.badge ? `<span class="nav-badge font-mono-tech">${escapeHtml(it.badge)}</span>` : ""}
                      </button>
                    </li>`
                  )
                  .join("")}
              </ul>
            </div>`
          ).join("")}
        </nav>
      </aside>

      <main id="main-stage" class="flex-1 overflow-y-auto p-5 lg:p-6 bg-base-100"></main>
    </div>

    <footer id="progress-footer" class="hidden h-11 shrink-0 border-t glass-toolbar px-4 flex items-center justify-between gap-4 text-xs">
      <div class="flex items-center gap-3 flex-1 min-w-0">
        <span id="prog-label" class="font-medium truncate">Working...</span>
        <progress id="prog-bar" class="progress progress-primary w-48" value="0" max="100"></progress>
        <span id="prog-pct" class="font-mono-tech tabular-nums">0%</span>
      </div>
      <button id="prog-cancel" class="ui-btn ui-btn-sm ui-btn-danger">${icon("x", 14)}Cancel</button>
    </footer>

    <div id="toast-host" class="fixed bottom-4 right-4 z-40 flex flex-col gap-2"></div>
  `;

  app.querySelectorAll<HTMLButtonElement>(".nav-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const target = btn.dataset.nav as NavId;
      if (target) navigate(target);
    });
  });

  document.getElementById("sidebar-toggle")?.addEventListener("click", toggleSidebar);
  document.getElementById("hdr-add")?.addEventListener("click", () => void addFilesViaPicker());
  document.getElementById("hdr-fx-toggle")?.addEventListener("click", (ev) => {
    const next = getFxMode() === "ultra" ? "calm" : "ultra";
    setFxMode(next);
    const lbl = document.getElementById("hdr-fx-lbl");
    if (lbl) lbl.textContent = `FX: ${next.toUpperCase()}`;
    if (next === "ultra") {
      triggerImpactBurst((ev as MouseEvent).clientX, (ev as MouseEvent).clientY, "cyan", "SAKUGA ULTRA");
    }
    showToast(`Visual FX mode set to ${next.toUpperCase()}.`, "info");
  });
  document.getElementById("theme-light")?.addEventListener("click", () => setTheme("multirar-light"));
  document.getElementById("theme-dark")?.addEventListener("click", () => setTheme("multirar-dark"));
  document.getElementById("prog-cancel")?.addEventListener("click", async () => {
    if (activeJob) {
      await safeInvoke("cancel_job", { jobId: activeJob.job_id });
      showToast("Cancellation requested.", "warning");
    }
  });

  initSakugaStage();
  document.getElementById("main-stage")?.addEventListener("scroll", notifyScrollActivity, { passive: true });
  document.getElementById("sidebar")?.addEventListener("scroll", notifyScrollActivity, { passive: true });

  document.addEventListener("click", (ev) => {
    const target = (ev.target as HTMLElement | null)?.closest<HTMLElement>(".ui-btn-primary, .ui-btn-teal, .action-tile");
    if (!target || target.closest("#pdf-viewport") || target.hasAttribute("disabled")) return;
    const tone = target.classList.contains("ui-btn-teal") ? "emerald" : "cyan";
    triggerImpactBurst(ev.clientX, ev.clientY, tone);
  });

  syncThemeButtons();
  bindDesktopBehavior();
  bindTactileButtons(document.querySelector("header") ?? document);
  setPdfCalmMode(currentNav === "view-pdf");
  renderCurrentView(true);

  // Defer initial telemetry slightly so opening PDFs or files gets 100% of startup IPC/CPU bandwidth
  setTimeout(() => {
    void pollTelemetry();
    setInterval(() => void pollTelemetry(), 4000);
  }, 450);

  void subscribeProgress((ev) => {
    activeJob = ev;
    const foot = document.getElementById("progress-footer");
    const lbl = document.getElementById("prog-label");
    const bar = document.getElementById("prog-bar") as HTMLProgressElement | null;
    const pct = document.getElementById("prog-pct");
    if (!foot || !lbl || !bar || !pct) return;
    if (ev.status === "running") {
      foot.classList.remove("hidden");
      lbl.textContent = `${ev.stage}: ${ev.current_item}`;
      bar.value = ev.percent;
      pct.textContent = `${ev.percent.toFixed(0)}%`;
      animateProgressGlow(bar);
    } else {
      setTimeout(() => foot.classList.add("hidden"), 900);
    }
  });

  void subscribeFileDrop({
    onHover: (hovering) => animateDropzoneConcentration(document.getElementById("dash-dropzone"), hovering),
    onDrop: (paths) => {
      if (paths.length === 1 && paths[0].toLowerCase().endsWith(".pdf")) {
        openFileDirectly(paths[0]);
      } else {
        queueFiles(paths, true);
      }
    },
  });

  // Fallback async check ONLY if initialization_script wasn't present (e.g. dev server preview)
  if (!injectedIntent) {
    void safeInvoke<StartupIntent>("get_startup_intent").then((intent) => {
      if (intent && intent.paths && intent.paths.length > 0) {
        activeFiles = intent.paths;
        intent.paths.forEach(addRecent);
        if (intent.action === "open") {
          openFileDirectly(intent.paths[0]);
        } else {
          navigate(resolveNavForStartupIntent(intent));
        }
      }
    });
  }
}

function bindDesktopBehavior(): void {
  window.addEventListener("contextmenu", (e) => {
    const t = e.target as HTMLElement | null;
    if (!t?.closest("input, textarea, [contenteditable='true'], pre, code, .selectable-text, .textLayer")) e.preventDefault();
  });
  window.addEventListener("keydown", (e) => {
    const k = e.key.toLowerCase();
    if (k === "f5" || (e.ctrlKey && k === "r")) {
      e.preventDefault();
      return;
    }
    if (!e.ctrlKey) return;
    const routes: Record<string, NavId> = {
      "1": "dashboard",
      "2": "gfn-archive",
      "3": "converter",
      "4": "view-pdf",
      "5": "ocr-workspace",
      ",": "settings-general",
    };
    if (routes[k]) {
      e.preventDefault();
      navigate(routes[k]);
    } else if (k === "o") {
      e.preventDefault();
      void addFilesViaPicker();
    } else if (k === "b") {
      e.preventDefault();
      toggleSidebar();
    }
  });
}

function toggleSidebar(): void {
  sidebarHidden = !sidebarHidden;
  const sb = document.getElementById("sidebar");
  if (sb) sb.style.display = sidebarHidden ? "none" : "";
  if (!sidebarHidden) {
    requestAnimationFrame(() => animateSidebarIndicator(document.getElementById("sidebar-active-pill"), activeNavButton(), true));
  }
}

function activeNavButton(): HTMLElement | null {
  return document.querySelector<HTMLElement>(`.nav-btn[data-nav="${currentNav}"]`);
}

async function addFilesViaPicker(): Promise<void> {
  const picked = await pickFiles(true);
  if (picked.length) queueFiles(picked, false);
}

function queueFiles(paths: string[], fromDrop: boolean): void {
  paths.forEach(addRecent);
  activeFiles = [...activeFiles, ...paths.filter((p) => !activeFiles.includes(p))];
  showToast(
    fromDrop ? `Dropped ${paths.length} item${paths.length > 1 ? "s" : ""} into the workspace.` : `Added ${paths.length} item${paths.length > 1 ? "s" : ""}.`,
    "success"
  );
  renderCurrentView(false);
  animateQueueItems();
}

async function pollTelemetry(): Promise<void> {
  try {
    latestTelemetry = await safeInvoke<SystemTelemetry>("get_telemetry");
    if (latestTelemetry) {
      const cpu = document.getElementById("hdr-cpu");
      const ram = document.getElementById("hdr-ram");
      if (cpu) cpu.textContent = `CPU ${latestTelemetry.global_cpu_percent.toFixed(0)}%`;
      if (ram) ram.textContent = `RAM ${formatBytes(latestTelemetry.process_ram_bytes)}`;
    }
  } catch {
    // Ignore outside desktop runtime
  }
}

function syncThemeButtons(): void {
  document.getElementById("theme-light")?.setAttribute("data-active", String(theme === "multirar-light"));
  document.getElementById("theme-dark")?.setAttribute("data-active", String(theme === "multirar-dark"));
}

function setTheme(next: Theme): void {
  if (next === theme) return;
  theme = next;
  const root = document.documentElement;
  root.classList.add("no-transitions");
  root.setAttribute("data-theme", next);
  syncThemeButtons();
  void getComputedStyle(root).opacity;
  requestAnimationFrame(() => requestAnimationFrame(() => root.classList.remove("no-transitions")));
}

function addRecent(p: string): void {
  recentFiles = [p, ...recentFiles.filter((x) => x !== p)].slice(0, 30);
}

function toggleFavorite(p: string): void {
  favorites = favorites.includes(p) ? favorites.filter((x) => x !== p) : [p, ...favorites];
}

function pushHistory(rec: Omit<HistoryRecord, "id" | "timestamp">): void {
  historyList.unshift({
    ...rec,
    id: Math.random().toString(36).slice(2, 9),
    timestamp: new Date().toLocaleTimeString(),
  });
  historyList = historyList.slice(0, 100);
}

function showToast(msg: string, kind: "info" | "success" | "warning" | "error" = "info"): void {
  const host = document.getElementById("toast-host");
  if (!host) return;
  const ic: IconName = kind === "success" ? "circle-check" : kind === "info" ? "sparkles" : "triangle-alert";
  const tone = kind === "success" ? "var(--color-success)" : kind === "warning" ? "var(--color-warning)" : kind === "error" ? "var(--color-error)" : "var(--mr-accent)";
  const node = document.createElement("div");
  node.className = "bento-card flex items-center gap-2.5 px-3.5 py-2.5 text-[13px] max-w-sm";
  node.style.borderRadius = "12px";
  node.innerHTML = `<span style="color:${tone}">${icon(ic, 16)}</span><span>${escapeHtml(msg)}</span>`;
  host.appendChild(node);
  animateToastIn(node);
  setTimeout(() => animateToastOut(node, () => node.remove()), 2800);
}

function openFileDirectly(path: string): void {
  const clean = path.trim();
  if (!clean) return;
  addRecent(clean);
  activeFiles = [clean, ...activeFiles.filter((p) => p !== clean)];
  navigate(resolveNavForPath(clean));
}

function navigate(id: NavId): void {
  const prev = currentNav;
  currentNav = id;
  setPdfCalmMode(id === "view-pdf");
  if (prev !== id && id !== "view-pdf") {
    const accent =
      id === "gfn-archive" || id === "settings-security"
        ? "#ffb800"
        : id === "ocr-workspace" || id === "batch-ocr"
          ? "#10e58c"
          : "#00d2ff";
    triggerSlashTransition(accent);
  }
  renderCurrentView(false);
}

function renderCurrentView(initial: boolean): void {
  document.querySelectorAll<HTMLButtonElement>(".nav-btn").forEach((b) => {
    b.dataset.active = String(b.dataset.nav === currentNav);
  });
  const crumb = document.getElementById("crumb");
  if (crumb) crumb.textContent = NAV_TITLES[currentNav] ?? "Multi Rar";
  const btn = activeNavButton();
  btn?.scrollIntoView({ block: "nearest" });
  animateSidebarIndicator(document.getElementById("sidebar-active-pill"), btn, initial);

  const stage = document.getElementById("main-stage");
  if (!stage) return;
  stage.className =
    currentNav === "view-pdf"
      ? "flex-1 overflow-hidden p-3 bg-base-100 flex flex-col min-h-0"
      : "flex-1 overflow-y-auto p-5 lg:p-6 bg-base-100";

  const ctx: AppRuntimeContext = {
    navigate,
    openFileDirectly,
    pushHistory,
    addRecent,
    toggleFavorite,
    favorites: () => favorites,
    recentFiles: () => recentFiles,
    historyList: () => historyList,
    activeFiles,
    setActiveFiles: (paths) => {
      activeFiles = paths;
    },
    telemetry: () => latestTelemetry,
    theme: () => theme,
    setTheme,
    showToast,
  };

  if (currentNav === "dashboard") renderDashboard(stage, ctx);
  else if (currentNav === "recent" || currentNav === "favorites" || currentNav === "history") {
    renderRecentOrFavorites(stage, currentNav, ctx);
  } else if (currentNav === "compress" || currentNav === "extract" || currentNav === "gfn-archive" || currentNav === "archive-manager") {
    renderCompressionView(stage, currentNav, ctx);
  } else if (currentNav === "converter" || currentNav === "batch-converter" || currentNav === "conversion-history") {
    renderConverterView(stage, currentNav, ctx);
  } else if (
    currentNav === "view-documents" ||
    currentNav === "view-images" ||
    currentNav === "view-videos" ||
    currentNav === "view-audio" ||
    currentNav === "view-pdf" ||
    currentNav === "view-text"
  ) {
    renderViewerEditorView(stage, currentNav, ctx);
  } else if (currentNav === "ocr-workspace" || currentNav === "batch-ocr" || currentNav === "ocr-history") {
    renderOcrView(stage, currentNav, ctx);
  } else {
    renderSettingsView(stage, currentNav, ctx);
  }

  void baseName;
  stage.scrollTop = 0;
  if (currentNav !== "view-pdf") {
    animateViewTransition(stage);
    animateBentoCards(".bento-card");
    animateBrandDraw(stage);
    animateVaultCrest(stage);
    bindTactileButtons(stage);
  }
}

initShell();
