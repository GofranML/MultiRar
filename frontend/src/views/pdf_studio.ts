/// <reference types="vite/client" />
import * as pdfjsLib from "pdfjs-dist";
import type { PDFDocumentProxy, PDFPageProxy, PageViewport, RenderTask } from "pdfjs-dist";
import pdfWorkerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import { baseName, escapeHtml, formatBytes, pickFiles, pickSavePath, readFileBytes, safeInvoke } from "../bridge";
import { icon } from "../icons";
import { animatePdfPageScrollReveal } from "../sakuga";
import type { AppRuntimeContext } from "./home";

pdfjsLib.GlobalWorkerOptions.workerSrc = pdfWorkerUrl;

type MarkupTool = "pointer" | "hand" | "highlight" | "underline" | "strikethrough" | "text" | "comment" | "freehand";
type ZoomMode = "fit-width" | "fit-page" | number;
type LeftTab = "thumbs" | "bookmarks" | "info";
type ViewMode = "continuous" | "spread" | "single";

interface PdfSummaryDto {
  page_count: number;
  encrypted: boolean;
  has_digital_signatures: boolean;
  signature_warning: string | null;
  metadata: Record<string, string>;
  form_fields: string[];
  page_texts: string[];
}

interface SearchHit {
  page: number;
  spanIndex: number;
}

interface OcrLineDto {
  text: string;
  bbox: [number, number, number, number];
  confidence: number;
}

interface OcrPageDto {
  page_number: number;
  width: number;
  height: number;
  lines: OcrLineDto[];
  plain_text: string;
  mean_confidence: number;
}

interface EditableBox {
  id: string;
  page: number;
  x: number;
  y: number;
  width: number;
  height: number;
  fontSizePt: number;
  originalText: string;
  currentText: string;
  edited: boolean;
  isNew: boolean;
}

function multiplyTransform(m1: number[], m2: number[]): number[] {
  return [
    m1[0] * m2[0] + m1[2] * m2[1],
    m1[1] * m2[0] + m1[3] * m2[1],
    m1[0] * m2[2] + m1[2] * m2[3],
    m1[1] * m2[2] + m1[3] * m2[3],
    m1[0] * m2[4] + m1[2] * m2[5] + m1[4],
    m1[1] * m2[4] + m1[3] * m2[5] + m1[5],
  ];
}

function parsePageRanges(expr: string, maxPage: number): number[] {
  const result: number[] = [];
  const seen = new Set<number>();
  for (const rawPart of expr.split(",")) {
    const part = rawPart.trim();
    if (!part) continue;
    const dash = part.match(/^(\d+)\s*-\s*(\d+)$/);
    if (dash) {
      const a = Math.max(1, Math.min(maxPage, Number(dash[1])));
      const b = Math.max(1, Math.min(maxPage, Number(dash[2])));
      const step = a <= b ? 1 : -1;
      for (let p = a; step > 0 ? p <= b : p >= b; p += step) {
        if (!seen.has(p)) {
          seen.add(p);
          result.push(p);
        }
      }
    } else if (/^\d+$/.test(part)) {
      const p = Number(part);
      if (p >= 1 && p <= maxPage && !seen.has(p)) {
        seen.add(p);
        result.push(p);
      }
    }
  }
  return result;
}

function sampleRegionColors(
  canvas: HTMLCanvasElement,
  cssX: number,
  cssY: number,
  cssW: number,
  cssH: number
): { bg: [number, number, number]; ink: [number, number, number] } {
  try {
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    if (!ctx || canvas.clientWidth <= 0 || canvas.clientHeight <= 0) {
      return { bg: [1, 1, 1], ink: [0.08, 0.09, 0.12] };
    }
    const sx = canvas.width / canvas.clientWidth;
    const sy = canvas.height / canvas.clientHeight;
    const rx = Math.max(0, Math.floor((cssX - 2) * sx));
    const ry = Math.max(0, Math.floor((cssY - 2) * sy));
    const rw = Math.max(4, Math.min(canvas.width - rx, Math.ceil((cssW + 4) * sx)));
    const rh = Math.max(4, Math.min(canvas.height - ry, Math.ceil((cssH + 4) * sy)));
    const img = ctx.getImageData(rx, ry, rw, rh).data;

    const lumPairs: { lum: number; r: number; g: number; b: number }[] = [];
    const stride = Math.max(1, Math.floor((rw * rh) / 360));
    for (let i = 0; i < rw * rh; i += stride) {
      const off = i * 4;
      const r = img[off];
      const g = img[off + 1];
      const b = img[off + 2];
      lumPairs.push({ lum: 0.299 * r + 0.587 * g + 0.114 * b, r, g, b });
    }
    if (lumPairs.length < 4) {
      return { bg: [1, 1, 1], ink: [0.08, 0.09, 0.12] };
    }
    lumPairs.sort((a, b) => a.lum - b.lum);
    const brightSlice = lumPairs.slice(Math.floor(lumPairs.length * 0.8));
    const darkSlice = lumPairs.slice(0, Math.max(1, Math.floor(lumPairs.length * 0.12)));

    const avg = (arr: typeof lumPairs): [number, number, number] => {
      const n = arr.length || 1;
      const r = arr.reduce((s, v) => s + v.r, 0) / n / 255;
      const g = arr.reduce((s, v) => s + v.g, 0) / n / 255;
      const b = arr.reduce((s, v) => s + v.b, 0) / n / 255;
      return [r, g, b];
    };
    const bg = avg(brightSlice);
    const dark = avg(darkSlice);
    const bgLum = 0.299 * bg[0] + 0.587 * bg[1] + 0.114 * bg[2];
    const darkLum = 0.299 * dark[0] + 0.587 * dark[1] + 0.114 * dark[2];
    const ink: [number, number, number] = Math.abs(bgLum - darkLum) < 0.2 ? (bgLum > 0.5 ? [0.08, 0.09, 0.12] : [0.95, 0.96, 0.98]) : dark;
    return { bg, ink };
  } catch {
    return { bg: [1, 1, 1], ink: [0.08, 0.09, 0.12] };
  }
}

export function renderPdfStudio(root: HTMLElement, ctx: AppRuntimeContext): void {
  let originalPath = ctx.activeFiles.find((p) => p.toLowerCase().endsWith(".pdf")) ?? "";
  let workingPath = "";
  let hasWorkingCopy = false;
  let dirty = false;
  let pdfDoc: PDFDocumentProxy | null = null;
  let pdfSummary: PdfSummaryDto | null = null;
  let pageTextsCache: string[] = [];
  let pageCount = 0;
  let currentPage = 1;
  let zoomMode: ZoomMode = "fit-width";
  let effectiveScale = 1.0;
  let viewMode: ViewMode = "continuous";
  let leftTab: LeftTab = "thumbs";
  let leftOpen = true;
  let rightOpen = false;
  let preFsLeftOpen = true;
  let preFsRightOpen = false;
  let isFullscreen = false;
  let activeTool: MarkupTool = "pointer";
  let activePassword: string | null = null;
  let editModeActive = false;
  let editBoxes: EditableBox[] = [];
  let selectedBoxId: string | null = null;
  let destroyed = false;

  let pageObserver: IntersectionObserver | null = null;
  let thumbObserver: IntersectionObserver | null = null;
  let resizeObserver: ResizeObserver | null = null;
  const pageRenderTasks = new Map<number, RenderTask>();
  const thumbRenderTasks = new Map<number, RenderTask>();
  const renderedPageScale = new Map<number, number>();
  const renderedThumbDone = new Set<number>();
  const pageViewports = new Map<number, PageViewport>();
  let searchHits: SearchHit[] = [];
  let searchCursor = -1;
  let lastSearchQuery = "";

  // Zero-allocation scroll HUD state
  let scrollRafId: number | null = null;
  let hudHideTimer: number | null = null;
  let lastHudText = "";

  const cleanupDocObservers = () => {
    pageObserver?.disconnect();
    thumbObserver?.disconnect();
    pageObserver = null;
    thumbObserver = null;
    for (const t of pageRenderTasks.values()) {
      try {
        t.cancel();
      } catch {}
    }
    for (const t of thumbRenderTasks.values()) {
      try {
        t.cancel();
      } catch {}
    }
    pageRenderTasks.clear();
    thumbRenderTasks.clear();
    renderedPageScale.clear();
    renderedThumbDone.clear();
    pageViewports.clear();
  };

  let keydownHandler: ((e: KeyboardEvent) => void) | null = null;

  const setPdfFullscreen = async (next: boolean) => {
    if (next === isFullscreen) return;
    isFullscreen = next;
    document.documentElement.dataset.pdfFullscreen = String(next);

    if (next) {
      preFsLeftOpen = leftOpen;
      preFsRightOpen = rightOpen;
      leftOpen = false;
      rightOpen = false;
      leftRail.classList.add("hidden");
      rightRail.classList.add("hidden");
      const toggleLeftBtn = root.querySelector<HTMLElement>("#pdf-toggle-left");
      if (toggleLeftBtn) toggleLeftBtn.dataset.active = "false";
    } else {
      leftOpen = preFsLeftOpen;
      rightOpen = preFsRightOpen;
      leftRail.classList.toggle("hidden", !leftOpen);
      rightRail.classList.toggle("hidden", !rightOpen);
      const toggleLeftBtn = root.querySelector<HTMLElement>("#pdf-toggle-left");
      if (toggleLeftBtn) toggleLeftBtn.dataset.active = String(leftOpen);
    }

    const fsBtn = root.querySelector<HTMLButtonElement>("#pdf-fullscreen");
    if (fsBtn) {
      fsBtn.innerHTML = icon(next ? "minimize-2" : "maximize-2", 15);
      fsBtn.title = next ? "Exit Fullscreen (Esc / F11)" : "Fullscreen PDF Reader (F11)";
      fsBtn.dataset.active = String(next);
    }

    try {
      await safeInvoke("window_set_fullscreen", { fullscreen: next });
    } catch {
      try {
        if (next && !document.fullscreenElement) await document.documentElement.requestFullscreen();
        else if (!next && document.fullscreenElement) await document.exitFullscreen();
      } catch {
        // ignore if unavailable
      }
    }

    if (pdfDoc && typeof zoomMode !== "number") {
      requestAnimationFrame(() => void applyZoom(zoomMode));
    }
  };

  const destroySession = () => {
    if (destroyed) return;
    destroyed = true;
    if (scrollRafId !== null) cancelAnimationFrame(scrollRafId);
    if (hudHideTimer !== null) window.clearTimeout(hudHideTimer);
    if (isFullscreen) {
      document.documentElement.dataset.pdfFullscreen = "false";
      void safeInvoke("window_set_fullscreen", { fullscreen: false }).catch(() => {});
    }
    cleanupDocObservers();
    resizeObserver?.disconnect();
    if (keydownHandler) {
      window.removeEventListener("keydown", keydownHandler);
      keydownHandler = null;
    }
    if (pdfDoc) {
      void pdfDoc.destroy();
      pdfDoc = null;
    }
  };

  const domWatcher = new MutationObserver(() => {
    if (!document.body.contains(root) || !root.querySelector("#pdf-studio-root")) {
      destroySession();
      domWatcher.disconnect();
    }
  });
  domWatcher.observe(root, { childList: true });

  root.innerHTML = `
    <div id="pdf-studio-root" class="bento-card pdf-studio-shell">
      <div class="pdf-acro-toolbar">
        <div class="flex flex-wrap items-center gap-1.5 min-w-0">
          <button id="pdf-open" class="ui-btn ui-btn-sm ui-btn-primary" title="Open PDF document">${icon("folder-open", 14)}Open PDF</button>
          <button id="pdf-edit-mode-btn" class="ui-btn ui-btn-sm ui-btn-teal" disabled title="Edit PDF text directly in-place (auto-uses Neural OCR on scanned pages without converting to Word)">${icon("edit-3", 14)}<span>Edit PDF</span></button>
          <button id="pdf-save" class="ui-btn ui-btn-sm ui-btn-secondary" disabled title="Save changes to original file (Ctrl+S)">${icon("save", 14)}Save</button>
          <button id="pdf-save-as" class="ui-btn ui-btn-sm ui-btn-secondary" disabled title="Save copy as...">${icon("files", 14)}Save As</button>
          <button id="pdf-print" class="ui-btn ui-btn-sm ui-btn-ghost icon-btn" disabled title="Print PDF (Ctrl+P)">${icon("printer", 15)}</button>
          <button id="pdf-fullscreen" class="ui-btn ui-btn-sm ui-btn-ghost icon-btn" title="Fullscreen PDF Reader (F11)">${icon("maximize-2", 15)}</button>
          <span class="pdf-tool-sep"></span>
          <button id="pdf-toggle-left" class="ui-btn ui-btn-sm ui-btn-ghost icon-btn" data-active="true" title="Toggle Pages, Bookmarks & Info">${icon("panel-left", 15)}</button>
          <div class="flex items-center gap-1">
            <button id="pdf-prev-page" class="ui-btn ui-btn-sm ui-btn-ghost icon-btn" disabled title="Previous page (PageUp)">${icon("chevron-up", 15)}</button>
            <input id="pdf-page-input" type="number" min="1" value="1" disabled class="input input-bordered input-xs w-12 text-center tabular-nums font-mono-tech" aria-label="Current page" />
            <span id="pdf-page-total" class="text-xs text-muted tabular-nums font-mono-tech">/ 0</span>
            <button id="pdf-next-page" class="ui-btn ui-btn-sm ui-btn-ghost icon-btn" disabled title="Next page (PageDown)">${icon("chevron-down", 15)}</button>
          </div>
          <span class="pdf-tool-sep"></span>
          <div class="flex items-center gap-1">
            <button id="pdf-zoom-out" class="ui-btn ui-btn-sm ui-btn-ghost icon-btn" disabled title="Zoom out (Ctrl+-)">${icon("zoom-out", 15)}</button>
            <select id="pdf-zoom-select" disabled class="select select-bordered select-xs w-28" aria-label="Zoom level">
              <option value="fit-width" selected>Fit Width</option>
              <option value="fit-page">Fit Page</option>
              <option id="pdf-zoom-custom" value="custom" hidden>100%</option>
              <option value="0.5">50%</option>
              <option value="0.75">75%</option>
              <option value="1">100%</option>
              <option value="1.25">125%</option>
              <option value="1.5">150%</option>
              <option value="2">200%</option>
              <option value="3">300%</option>
            </select>
            <button id="pdf-zoom-in" class="ui-btn ui-btn-sm ui-btn-ghost icon-btn" disabled title="Zoom in (Ctrl+=)">${icon("zoom-in", 15)}</button>
          </div>
          <span class="pdf-tool-sep"></span>
          <button id="pdf-view-mode" class="ui-btn ui-btn-sm ui-btn-ghost" disabled title="Cycle Continuous / Two-Page Spread / Single Page">${icon("book-open", 14)}<span id="pdf-view-mode-lbl">Continuous</span></button>
          <button id="pdf-rot-ccw" class="ui-btn ui-btn-sm ui-btn-ghost icon-btn" disabled title="Rotate current page -90 deg">${icon("rotate-ccw", 15)}</button>
          <button id="pdf-rot-cw" class="ui-btn ui-btn-sm ui-btn-ghost icon-btn" disabled title="Rotate current page +90 deg">${icon("rotate-cw", 15)}</button>
        </div>

        <div class="flex flex-wrap items-center gap-1.5">
          <div class="ui-segmented" role="group" aria-label="PDF Reading & Markup Tools">
            <button class="ui-seg pdf-tool-btn" data-tool="pointer" data-active="true" title="Select Text">${icon("mouse-pointer", 13)}</button>
            <button class="ui-seg pdf-tool-btn" data-tool="hand" data-active="false" title="Hand Pan Tool">${icon("hand", 13)}</button>
            <button class="ui-seg pdf-tool-btn" data-tool="highlight" data-active="false" title="Highlight">${icon("highlighter", 13)}</button>
            <button class="ui-seg pdf-tool-btn" data-tool="underline" data-active="false" title="Underline">${icon("underline", 13)}</button>
            <button class="ui-seg pdf-tool-btn" data-tool="strikethrough" data-active="false" title="Strikethrough">${icon("strikethrough", 13)}</button>
            <button class="ui-seg pdf-tool-btn" data-tool="text" data-active="false" title="Stamp Text">${icon("type", 13)}</button>
            <button class="ui-seg pdf-tool-btn" data-tool="comment" data-active="false" title="Sticky Note">${icon("message-square", 13)}</button>
            <button class="ui-seg pdf-tool-btn" data-tool="freehand" data-active="false" title="Freehand Ink Pen">${icon("pen-tool", 13)}</button>
          </div>
          <span class="pdf-tool-sep"></span>
          <div class="flex items-center gap-1">
            <div class="relative flex items-center">
              <input id="pdf-find-input" type="text" disabled placeholder="Find (Ctrl+F)..." class="input input-bordered input-xs w-36 pr-12" />
              <span id="pdf-find-count" class="absolute right-2 text-[10px] text-muted font-mono-tech tabular-nums pointer-events-none">0/0</span>
            </div>
            <button id="pdf-find-prev" class="ui-btn ui-btn-sm ui-btn-ghost icon-btn" disabled title="Previous match">${icon("chevron-left", 14)}</button>
            <button id="pdf-find-next" class="ui-btn ui-btn-sm ui-btn-ghost icon-btn" disabled title="Next match">${icon("chevron-right", 14)}</button>
          </div>
          <button id="pdf-toggle-right" class="ui-btn ui-btn-sm ui-btn-secondary" title="Toggle PDF Tools Drawer">${icon("sliders", 14)}Tools</button>
        </div>
      </div>

      <div id="pdf-sig-warn" class="hidden px-4 py-2 text-xs border-b border-warning/30 bg-warning/10 flex items-center justify-between gap-2"></div>

      <div class="flex-1 flex min-h-0 overflow-hidden">
        <!-- Left Rail: Pages, Bookmarks, Document Info -->
        <aside id="pdf-left-rail" class="pdf-rail-left shrink-0 flex flex-col">
          <div class="p-2 border-b border-base-300/60 flex items-center justify-center">
            <div class="ui-segmented w-full">
              <button id="pdf-tab-thumbs" class="ui-seg flex-1" data-active="true" title="Page Thumbnails">${icon("files", 13)}</button>
              <button id="pdf-tab-bookmarks" class="ui-seg flex-1" data-active="false" title="Bookmarks / Outline">${icon("bookmark", 13)}</button>
              <button id="pdf-tab-info" class="ui-seg flex-1" data-active="false" title="Document Info & Metadata">${icon("info", 13)}</button>
            </div>
          </div>
          <div id="pdf-thumbs-pane" class="flex-1 overflow-y-auto p-2 space-y-1.5">
            <div class="text-xs text-muted text-center py-8 px-2">Open a PDF to browse page thumbnails.</div>
          </div>
          <div id="pdf-bookmarks-pane" class="hidden flex-1 overflow-y-auto p-2.5 space-y-1 text-xs">
            <div class="text-muted text-center py-8 px-2">No bookmarks found in this document.</div>
          </div>
          <div id="pdf-info-pane" class="hidden flex-1 overflow-y-auto p-3 space-y-3 text-xs"></div>
        </aside>

        <!-- Static Stage Wrapper holds non-scrolling progress hairline & dead-centered HUD -->
        <div class="pdf-stage-wrap">
          <div id="pdf-scroll-progress"></div>
          <div id="pdf-viewport" class="pdf-stage-viewport" data-hand="false" data-spread="false">
            <div id="pdf-empty-state" class="bento-card p-8 max-w-lg w-full my-auto text-center space-y-4">
              <div class="w-12 h-12 rounded-2xl bg-primary/12 text-primary grid place-items-center mx-auto">
                ${icon("file-check", 24)}
              </div>
              <div class="space-y-1">
                <h2 class="text-lg font-semibold">Multi Rar PDF Reader &amp; Direct Editor</h2>
                <p class="text-xs text-muted leading-relaxed">Double-click any PDF to read instantly with crisp rendering, Fullscreen (F11), bookmarks, two-page spread, hand pan, and search. Use Edit PDF anytime to edit native or scanned pages directly in-place without converting to Word.</p>
              </div>
              <div class="flex flex-wrap items-center justify-center gap-2">
                <button id="pdf-empty-open" class="ui-btn ui-btn-primary">${icon("folder-open", 15)}Open PDF Document</button>
                <button id="pdf-empty-merge" class="ui-btn ui-btn-secondary">${icon("files", 15)}Merge PDFs</button>
              </div>
              <div id="pdf-recent-chips" class="flex flex-wrap justify-center gap-1.5 pt-1"></div>
            </div>

            <div id="pdf-password-box" class="hidden bento-card p-6 max-w-md w-full my-auto space-y-3 text-xs">
              <div class="flex items-center gap-2 text-sm font-semibold">${icon("lock", 16)}Password Protected PDF</div>
              <p class="text-muted">Enter the document password to decrypt and render pages offline.</p>
              <div class="flex gap-2">
                <input id="pdf-pw-input" type="password" placeholder="PDF password..." class="input input-bordered input-sm flex-1" />
                <button id="pdf-pw-unlock" class="ui-btn ui-btn-sm ui-btn-primary">Unlock</button>
              </div>
            </div>

            <div id="pdf-pages-host" class="hidden w-full flex flex-col items-center gap-5"></div>
          </div>
          <div id="pdf-floating-hud" class="pdf-floating-hud font-mono-tech tabular-nums" data-visible="false">Page 1 of 1</div>
        </div>

        <!-- Right Collapsible PDF Tools Drawer -->
        <aside id="pdf-right-rail" class="hidden pdf-rail-right shrink-0 p-3 space-y-4 text-xs">
          <div class="flex items-center justify-between border-b border-base-300/60 pb-2">
            <span class="font-semibold text-[13px]">PDF Tools</span>
            <span id="pdf-dirty-badge" class="hidden px-2 py-0.5 rounded-full bg-warning/15 text-warning text-[10px] font-medium">Unsaved</span>
          </div>

          <div id="pdf-edit-panel" class="hidden pdf-edit-panel space-y-2.5">
            <div class="flex items-center justify-between gap-2">
              <span class="text-[11px] font-semibold uppercase tracking-wider text-primary flex items-center gap-1.5">${icon("edit-3", 12)}Editor Teks PDF</span>
              <button id="pdf-edit-cancel" class="ui-btn ui-btn-sm ui-btn-ghost">${icon("circle-check", 13)}Selesai</button>
            </div>
            <p id="pdf-edit-status" class="text-[11px] text-muted leading-snug">Klik teks pada halaman untuk mengedit, atau klik area kosong untuk menambah teks baru.</p>

            <div id="pdf-active-box-editor" class="hidden space-y-2 p-2.5 rounded-lg bg-base-100 border border-base-300">
              <div class="flex items-center justify-between gap-2">
                <span class="text-[11px] font-semibold">Teks Terpilih</span>
                <label class="flex items-center gap-1 text-[11px] text-muted">
                  <span>Ukuran:</span>
                  <input id="pdf-box-fontsize" type="number" min="6" max="72" value="11" class="input input-bordered input-xs w-14 text-center font-mono-tech" />
                  <span>pt</span>
                </label>
              </div>
              <textarea id="pdf-box-textarea" rows="3" class="textarea textarea-bordered w-full text-xs leading-snug" placeholder="Ketik teks pengganti di sini..."></textarea>
              <div class="flex justify-between gap-1.5">
                <button id="pdf-box-clear" class="ui-btn ui-btn-sm ui-btn-ghost text-error">${icon("trash", 12)}Hapus Teks</button>
                <button id="pdf-box-revert" class="ui-btn ui-btn-sm ui-btn-ghost">Reset</button>
              </div>
            </div>

            <div class="flex flex-col gap-1.5">
              <button id="pdf-edit-apply-save" class="ui-btn ui-btn-sm ui-btn-teal w-full" disabled>${icon("save", 13)}Terapkan &amp; Simpan PDF (0)</button>
              <button id="pdf-edit-apply" class="ui-btn ui-btn-sm ui-btn-primary w-full" disabled>${icon("circle-check", 13)}Terapkan ke Pratinjau (0)</button>
              <button id="pdf-edit-run-ocr" class="ui-btn ui-btn-sm ui-btn-secondary w-full" title="Jalankan Neural OCR pada halaman aktif untuk mendeteksi teks hasil pindaian">${icon("scan-text", 13)}Pindai Halaman (OCR)</button>
            </div>
          </div>

          <div class="space-y-2">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-muted">Comment &amp; Markup</div>
            <input id="pdf-annot-text" type="text" value="Review note" placeholder="Text / comment content..." class="input input-bordered input-xs w-full" />
            <p id="pdf-tool-hint" class="text-[11px] text-muted leading-snug">Select a markup tool on the toolbar, then click or drag directly on a page.</p>
            <button id="pdf-reset-work" class="ui-btn ui-btn-sm ui-btn-secondary w-full" disabled>${icon("refresh", 13)}Revert Working Edits</button>
          </div>

          <div class="space-y-2 border-t border-base-300/60 pt-3">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-muted">Organize Pages</div>
            <div class="grid grid-cols-2 gap-1.5">
              <button id="pdf-tool-rot-ccw" class="ui-btn ui-btn-sm ui-btn-secondary" disabled>${icon("rotate-ccw", 13)}-90°</button>
              <button id="pdf-tool-rot-cw" class="ui-btn ui-btn-sm ui-btn-secondary" disabled>${icon("rotate-cw", 13)}+90°</button>
            </div>
            <button id="pdf-del-page-btn" class="ui-btn ui-btn-sm ui-btn-danger w-full" disabled>${icon("trash", 13)}Delete Current Page</button>
            <div class="space-y-1.5 pt-1">
              <label class="block text-[11px] text-muted">Extract Pages (e.g. 1-3, 5)</label>
              <div class="flex gap-1.5">
                <input id="pdf-extract-range" type="text" value="1" placeholder="1-3, 5" class="input input-bordered input-xs flex-1 font-mono-tech" />
                <button id="pdf-split-btn" class="ui-btn ui-btn-sm ui-btn-teal" disabled>${icon("scissors", 13)}Extract</button>
              </div>
            </div>
            <button id="pdf-merge-btn" class="ui-btn ui-btn-sm ui-btn-secondary w-full">${icon("files", 13)}Merge Multiple PDFs…</button>
          </div>

          <div class="space-y-2 border-t border-base-300/60 pt-3">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-muted">Protect &amp; Optimize</div>
            <div class="space-y-1.5">
              <input id="pdf-redact-q" type="text" placeholder="Exact phrase to redact..." class="input input-bordered input-xs w-full" />
              <button id="pdf-redact-btn" class="ui-btn ui-btn-sm ui-btn-danger w-full" disabled>True Stream Redact</button>
            </div>
            <button id="pdf-comp-btn" class="ui-btn ui-btn-sm ui-btn-secondary w-full" disabled>Optimize &amp; Compress PDF</button>
          </div>

          <div class="space-y-2 border-t border-base-300/60 pt-3">
            <div class="text-[11px] font-semibold uppercase tracking-wider text-muted">Document Conversion</div>
            <p class="text-[11px] text-muted leading-snug">Want to convert this PDF to Word (.docx), Excel (.xlsx), or Markdown?</p>
            <button id="pdf-convert-ocr-btn" class="ui-btn ui-btn-sm ui-btn-secondary w-full" disabled>${icon("scan-text", 13)}Send to OCR Converter</button>
          </div>

          <div id="pdf-op-log" class="p-2.5 rounded-lg bg-base-200 border border-base-300 text-[11px] text-muted leading-relaxed min-h-14">Ready.</div>
        </aside>
      </div>
    </div>
  `;

  const viewportEl = root.querySelector<HTMLElement>("#pdf-viewport")!;
  const pagesHost = root.querySelector<HTMLElement>("#pdf-pages-host")!;
  const emptyState = root.querySelector<HTMLElement>("#pdf-empty-state")!;
  const pwBox = root.querySelector<HTMLElement>("#pdf-password-box")!;
  const thumbsPane = root.querySelector<HTMLElement>("#pdf-thumbs-pane")!;
  const bookmarksPane = root.querySelector<HTMLElement>("#pdf-bookmarks-pane")!;
  const infoPane = root.querySelector<HTMLElement>("#pdf-info-pane")!;
  const leftRail = root.querySelector<HTMLElement>("#pdf-left-rail")!;
  const rightRail = root.querySelector<HTMLElement>("#pdf-right-rail")!;
  const pageInput = root.querySelector<HTMLInputElement>("#pdf-page-input")!;
  const pageTotalEl = root.querySelector<HTMLElement>("#pdf-page-total")!;
  const zoomSelect = root.querySelector<HTMLSelectElement>("#pdf-zoom-select")!;
  const findInput = root.querySelector<HTMLInputElement>("#pdf-find-input")!;
  const findCountEl = root.querySelector<HTMLElement>("#pdf-find-count")!;
  const dirtyBadge = root.querySelector<HTMLElement>("#pdf-dirty-badge")!;
  const opLogEl = root.querySelector<HTMLElement>("#pdf-op-log")!;
  const scrollProgressEl = root.querySelector<HTMLElement>("#pdf-scroll-progress")!;
  const floatingHudEl = root.querySelector<HTMLElement>("#pdf-floating-hud")!;
  const editSubbar = root.querySelector<HTMLElement>("#pdf-edit-panel")!;
  const editStatusEl = root.querySelector<HTMLElement>("#pdf-edit-status")!;
  const editApplyBtn = root.querySelector<HTMLButtonElement>("#pdf-edit-apply")!;
  const editApplySaveBtn = root.querySelector<HTMLButtonElement>("#pdf-edit-apply-save")!;
  const activeBoxEditor = root.querySelector<HTMLElement>("#pdf-active-box-editor")!;
  const boxTextarea = root.querySelector<HTMLTextAreaElement>("#pdf-box-textarea")!;
  const boxFontSize = root.querySelector<HTMLInputElement>("#pdf-box-fontsize")!;
  const editModeBtn = root.querySelector<HTMLButtonElement>("#pdf-edit-mode-btn")!;
  const zoomCustomOpt = root.querySelector<HTMLOptionElement>("#pdf-zoom-custom")!;

  const logOp = (msg: string) => {
    opLogEl.textContent = msg;
  };

  // Lazy Copy-on-Write working copy: 0 disk I/O when just reading a PDF!
  const ensureWorkingCopy = async (): Promise<string> => {
    if (!hasWorkingCopy && workingPath) {
      workingPath = await safeInvoke<string>("pdf_create_working_copy", { src: workingPath });
      hasWorkingCopy = true;
    }
    return workingPath;
  };

  // Render clickable recent PDF chips on empty screen
  const recentPdfs = ctx.recentFiles().filter((p) => p.toLowerCase().endsWith(".pdf")).slice(0, 4);
  const recentChipsEl = root.querySelector("#pdf-recent-chips");
  if (recentChipsEl && recentPdfs.length > 0) {
    recentChipsEl.innerHTML = recentPdfs
      .map((p) => `<button class="ui-btn ui-btn-sm ui-btn-secondary pdf-recent-chip" data-path="${escapeHtml(p)}">${escapeHtml(baseName(p))}</button>`)
      .join("");
    recentChipsEl.querySelectorAll<HTMLButtonElement>(".pdf-recent-chip").forEach((b) => {
      b.addEventListener("click", () => {
        const p = b.dataset.path;
        if (p) void openFreshPdf(p);
      });
    });
  }

  const syncToolbarDisabled = () => {
    const hasDoc = pdfDoc !== null;
    [
      "#pdf-edit-mode-btn",
      "#pdf-save-as",
      "#pdf-print",
      "#pdf-prev-page",
      "#pdf-next-page",
      "#pdf-page-input",
      "#pdf-zoom-out",
      "#pdf-zoom-in",
      "#pdf-zoom-select",
      "#pdf-view-mode",
      "#pdf-rot-ccw",
      "#pdf-rot-cw",
      "#pdf-find-input",
      "#pdf-find-prev",
      "#pdf-find-next",
      "#pdf-tool-rot-ccw",
      "#pdf-tool-rot-cw",
      "#pdf-split-btn",
      "#pdf-redact-btn",
      "#pdf-comp-btn",
      "#pdf-convert-ocr-btn",
    ].forEach((sel) => {
      const el = root.querySelector<HTMLButtonElement | HTMLInputElement | HTMLSelectElement>(sel);
      if (el) el.disabled = !hasDoc;
    });
    const delBtn = root.querySelector<HTMLButtonElement>("#pdf-del-page-btn");
    if (delBtn) delBtn.disabled = !hasDoc || pageCount <= 1;
    const saveBtn = root.querySelector<HTMLButtonElement>("#pdf-save");
    if (saveBtn) saveBtn.disabled = !hasDoc || !originalPath;
    const resetBtn = root.querySelector<HTMLButtonElement>("#pdf-reset-work");
    if (resetBtn) resetBtn.disabled = !hasDoc || !dirty;
    dirtyBadge.classList.toggle("hidden", !dirty);
  };

  const syncPageCounter = () => {
    pageInput.value = String(currentPage);
    pageTotalEl.textContent = `/ ${pageCount}`;
    thumbsPane.querySelectorAll<HTMLElement>(".pdf-thumb-item").forEach((el) => {
      const p = Number(el.dataset.page);
      const isCur = p === currentPage;
      el.dataset.active = String(isCur);
      // Adjust thumbnail pane directly without smooth scrollIntoView (which cancels viewport wheel momentum!)
      if (isCur && leftOpen && leftTab === "thumbs") {
        const top = el.offsetTop;
        const bottom = top + el.offsetHeight;
        const viewTop = thumbsPane.scrollTop;
        const viewBottom = viewTop + thumbsPane.clientHeight;
        if (top < viewTop) thumbsPane.scrollTop = Math.max(0, top - 8);
        else if (bottom > viewBottom) thumbsPane.scrollTop = bottom - thumbsPane.clientHeight + 8;
      }
    });
  };

  const syncEditApplyButton = () => {
    const count = editBoxes.filter((b) => b.edited).length;
    editApplyBtn.disabled = count === 0;
    editApplySaveBtn.disabled = count === 0;
    editApplyBtn.innerHTML = `${icon("circle-check", 13)}Terapkan ke Pratinjau (${count})`;
    editApplySaveBtn.innerHTML = `${icon("save", 13)}Terapkan &amp; Simpan PDF (${count})`;
  };

  const selectEditBox = (box: EditableBox | null) => {
    selectedBoxId = box ? box.id : null;
    pagesHost.querySelectorAll<HTMLElement>(".pdf-edit-box").forEach((el) => {
      el.dataset.selected = String(el.dataset.boxId === selectedBoxId);
    });
    if (!box) {
      activeBoxEditor.classList.add("hidden");
      return;
    }
    activeBoxEditor.classList.remove("hidden");
    boxTextarea.value = box.currentText;
    boxFontSize.value = String(Math.max(6, Math.round(box.fontSizePt)));
    boxTextarea.focus();
  };

  const clearEditLayers = () => {
    pagesHost.querySelectorAll(".pdf-edit-layer").forEach((el) => el.remove());
    editBoxes = [];
    selectEditBox(null);
    syncEditApplyButton();
  };

  const setEditMode = async (active: boolean) => {
    editModeActive = active;
    editSubbar.classList.toggle("hidden", !active);
    editModeBtn.classList.toggle("ui-btn-primary", active);
    editModeBtn.classList.toggle("ui-btn-teal", !active);
    editModeBtn.innerHTML = active
      ? `${icon("edit-3", 14)}<span>Editing PDF</span>`
      : `${icon("edit-3", 14)}<span>Edit PDF</span>`;
    if (active && !rightOpen) {
      rightOpen = true;
      rightRail.classList.remove("hidden");
    }
    if (!active) {
      clearEditLayers();
      return;
    }
    setActiveTool("pointer");
    await populateEditBoxesForPage(currentPage, false);
    if (pdfDoc) {
      const toPrep: number[] = [];
      for (let p = 1; p <= pageCount; p++) {
        if (p !== currentPage && (pageCount <= 15 || renderedPageScale.has(p))) {
          toPrep.push(p);
        }
      }
      for (const p of toPrep) {
        if (!editModeActive || destroyed) break;
        await populateEditBoxesForPage(p, false);
      }
    }
  };

  const setActiveTool = (tool: MarkupTool) => {
    activeTool = tool;
    root.querySelectorAll<HTMLButtonElement>(".pdf-tool-btn").forEach((b) => {
      b.dataset.active = String(b.dataset.tool === tool);
    });
    viewportEl.dataset.hand = String(tool === "hand");

    const hints: Record<MarkupTool, string> = {
      pointer: "Select text mode: drag over PDF text to select and copy.",
      hand: "Hand pan mode: click and drag anywhere on the document to pan smoothly.",
      highlight: "Highlight mode: drag a box over any text or scanned region on a page.",
      underline: "Underline mode: drag horizontally beneath any text on a page.",
      strikethrough: "Strikethrough mode: drag across text to strike through.",
      text: "Text mode: click where you want to stamp text on a page.",
      comment: "Sticky Note mode: click on a page to place a comment marker and label.",
      freehand: "Freehand Ink mode: draw strokes directly onto the PDF page.",
    };
    const hintEl = root.querySelector("#pdf-tool-hint");
    if (hintEl) hintEl.textContent = hints[tool];

    const hideOverlay = tool === "pointer" || tool === "hand" || editModeActive;
    pagesHost.querySelectorAll<HTMLElement>(".pdf-annot-overlay").forEach((ov) => {
      ov.classList.toggle("hidden", hideOverlay);
    });
  };

  const computeEffectiveScale = async (doc: PDFDocumentProxy): Promise<number> => {
    if (typeof zoomMode === "number") return zoomMode;
    const refPage = await doc.getPage(Math.min(currentPage, doc.numPages));
    const baseVp = refPage.getViewport({ scale: 1 });
    const spreadDivisor = viewMode === "spread" ? 2 : 1;
    const availW = Math.max((viewportEl.clientWidth - 72) / spreadDivisor, 280);
    const availH = Math.max(viewportEl.clientHeight - 48, 320);
    if (zoomMode === "fit-width") {
      return Math.min(Math.max(availW / baseVp.width, 0.35), 2.5);
    }
    return Math.min(Math.max(Math.min(availW / baseVp.width, availH / baseVp.height), 0.3), 2.5);
  };

  const renderPageCanvas = async (pageNum: number, force = false): Promise<void> => {
    if (!pdfDoc || destroyed) return;
    if (viewMode === "single" && pageNum !== currentPage) return;
    if (!force && renderedPageScale.get(pageNum) === effectiveScale) return;

    const sheet = pagesHost.querySelector<HTMLElement>(`.pdf-page-sheet[data-page="${pageNum}"]`);
    if (!sheet) return;
    const canvas = sheet.querySelector<HTMLCanvasElement>(".pdf-page-canvas");
    const textDiv = sheet.querySelector<HTMLDivElement>(".textLayer");
    if (!canvas || !textDiv) return;

    const prevTask = pageRenderTasks.get(pageNum);
    if (prevTask) {
      try {
        prevTask.cancel();
      } catch {}
      pageRenderTasks.delete(pageNum);
    }

    const page: PDFPageProxy = await pdfDoc.getPage(pageNum);
    if (destroyed || !pdfDoc) return;
    const vp = page.getViewport({ scale: effectiveScale });
    pageViewports.set(pageNum, vp);

    const w = Math.floor(vp.width);
    const h = Math.floor(vp.height);
    sheet.style.width = `${w}px`;
    sheet.style.height = `${h}px`;

    // Cap DPR at 2.0: crisp retina glyphs with 36% less GPU pixel fill cost during rapid scrolling
    const dpr = Math.min(window.devicePixelRatio || 1, 2.0);
    canvas.width = Math.floor(vp.width * dpr);
    canvas.height = Math.floor(vp.height * dpr);
    canvas.style.width = `${w}px`;
    canvas.style.height = `${h}px`;

    const ctx2d = canvas.getContext("2d", { alpha: false });
    if (!ctx2d) return;
    ctx2d.fillStyle = "#ffffff";
    ctx2d.fillRect(0, 0, canvas.width, canvas.height);

    const renderTask = page.render({
      canvasContext: ctx2d,
      viewport: vp,
      transform: dpr !== 1 ? [dpr, 0, 0, dpr, 0, 0] : undefined,
    });
    pageRenderTasks.set(pageNum, renderTask);

    try {
      await renderTask.promise;
    } catch (err: any) {
      if (err?.name === "RenderingCancelledException") return;
      throw err;
    } finally {
      if (pageRenderTasks.get(pageNum) === renderTask) {
        pageRenderTasks.delete(pageNum);
      }
    }

    renderedPageScale.set(pageNum, effectiveScale);
    animatePdfPageScrollReveal(sheet);
    if (editModeActive && !editBoxes.some((b) => b.page === pageNum)) {
      void populateEditBoxesForPage(pageNum, false);
    }

    // Defer TextLayer span DOM creation by one frame so rapid scrolling never stalls on DOM layout!
    const expectedScale = effectiveScale;
    requestAnimationFrame(() => {
      if (destroyed || !pdfDoc || renderedPageScale.get(pageNum) !== expectedScale) return;
      void (async () => {
        try {
          textDiv.innerHTML = "";
          pdfjsLib.setLayerDimensions(textDiv, vp);
          const textContent = await page.getTextContent();
          if (destroyed || renderedPageScale.get(pageNum) !== expectedScale) return;
          const tl = new pdfjsLib.TextLayer({
            textContentSource: textContent,
            container: textDiv,
            viewport: vp,
          });
          await tl.render();
          const joined = textContent.items.map((it: any) => it.str ?? "").join(" ").trim();
          if (joined) pageTextsCache[pageNum - 1] = joined;
          if (lastSearchQuery) applyHighlightsToPage(pageNum);
        } catch {
          // ignore cancelled/stale text layer
        }
      })();
    });
  };

  const renderThumbCanvas = async (pageNum: number): Promise<void> => {
    if (!pdfDoc || destroyed || renderedThumbDone.has(pageNum)) return;
    const item = thumbsPane.querySelector<HTMLElement>(`.pdf-thumb-item[data-page="${pageNum}"]`);
    const canvas = item?.querySelector<HTMLCanvasElement>(".pdf-thumb-canvas");
    if (!canvas) return;

    const page = await pdfDoc.getPage(pageNum);
    if (destroyed || !pdfDoc) return;
    const baseVp = page.getViewport({ scale: 1 });
    const thumbScale = Math.min(144 / baseVp.width, 0.35);
    const vp = page.getViewport({ scale: thumbScale });
    const dpr = Math.min(window.devicePixelRatio || 1, 1.5);
    canvas.width = Math.floor(vp.width * dpr);
    canvas.height = Math.floor(vp.height * dpr);
    canvas.style.width = `${Math.floor(vp.width)}px`;
    canvas.style.height = `${Math.floor(vp.height)}px`;

    const c2d = canvas.getContext("2d", { alpha: false });
    if (!c2d) return;
    c2d.fillStyle = "#ffffff";
    c2d.fillRect(0, 0, canvas.width, canvas.height);
    const task = page.render({
      canvasContext: c2d,
      viewport: vp,
      transform: dpr !== 1 ? [dpr, 0, 0, dpr, 0, 0] : undefined,
    });
    thumbRenderTasks.set(pageNum, task);
    try {
      await task.promise;
      renderedThumbDone.add(pageNum);
    } catch {
      // ignore cancellation
    } finally {
      thumbRenderTasks.delete(pageNum);
    }
  };

  const renderEditLayerOnSheet = (pageNum: number) => {
    const sheet = pagesHost.querySelector<HTMLElement>(`.pdf-page-sheet[data-page="${pageNum}"]`);
    if (!sheet) return;
    sheet.querySelector(".pdf-edit-layer")?.remove();

    const layer = document.createElement("div");
    layer.className = "pdf-edit-layer";
    const pageBoxes = editBoxes.filter((b) => b.page === pageNum);

    const mountBoxNode = (box: EditableBox) => {
      const boxEl = document.createElement("div");
      boxEl.className = "pdf-edit-box";
      boxEl.dataset.boxId = box.id;
      boxEl.dataset.edited = String(box.edited);
      boxEl.dataset.selected = String(box.id === selectedBoxId);
      boxEl.style.left = `${box.x}px`;
      boxEl.style.top = `${box.y}px`;
      boxEl.style.width = `${Math.max(28, box.width)}px`;
      boxEl.style.height = `${Math.max(16, box.height)}px`;
      boxEl.title = "Klik untuk mengedit teks ini";
      if (box.edited) {
        boxEl.style.fontSize = `${Math.max(8, Math.round(box.fontSizePt * effectiveScale))}px`;
        boxEl.textContent = box.currentText;
      }
      boxEl.addEventListener("click", (ev) => {
        ev.stopPropagation();
        selectEditBox(box);
      });
      layer.appendChild(boxEl);
    };

    pageBoxes.forEach(mountBoxNode);

    layer.addEventListener("click", (ev) => {
      if (ev.target !== layer) return;
      const rect = layer.getBoundingClientRect();
      const x = Math.max(4, ev.clientX - rect.left);
      const y = Math.max(4, ev.clientY - rect.top - 10);
      const newBox: EditableBox = {
        id: `new_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`,
        page: pageNum,
        x,
        y,
        width: Math.min(220, Math.max(120, rect.width - x - 12)),
        height: Math.max(22, Math.round(16 * effectiveScale)),
        fontSizePt: 11,
        originalText: "",
        currentText: "",
        edited: false,
        isNew: true,
      };
      editBoxes.push(newBox);
      mountBoxNode(newBox);
      selectEditBox(newBox);
    });

    sheet.appendChild(layer);
  };

  const populateEditBoxesForPage = async (pageNum: number, forceOcr: boolean) => {
    if (!pdfDoc || destroyed) return;
    await renderPageCanvas(pageNum);
    const sheet = pagesHost.querySelector<HTMLElement>(`.pdf-page-sheet[data-page="${pageNum}"]`);
    const canvas = sheet?.querySelector<HTMLCanvasElement>(".pdf-page-canvas");
    const vp = pageViewports.get(pageNum);
    if (!sheet || !canvas || !vp) return;

    editBoxes = editBoxes.filter((b) => b.page !== pageNum);
    let detected: EditableBox[] = [];

    if (!forceOcr) {
      editStatusEl.textContent = `Inspecting Page ${pageNum} text layer for in-place editing...`;
      const page = await pdfDoc.getPage(pageNum);
      const tc = await page.getTextContent();

      interface SpanItem {
        x: number;
        y: number;
        w: number;
        h: number;
        text: string;
        fontPt: number;
      }
      const rawItems: SpanItem[] = [];
      for (const raw of tc.items as any[]) {
        const str = (raw.str ?? "").trim();
        if (!str || !Array.isArray(raw.transform)) continue;
        const m = multiplyTransform(vp.transform as unknown as number[], raw.transform);
        const hPx = Math.max(10, Math.hypot(m[2], m[3]));
        const fontPt = Math.max(7, Math.min(48, Math.hypot(raw.transform[2], raw.transform[3]) || hPx / effectiveScale));
        const wPx = Math.max(14, (raw.width || str.length * fontPt * 0.5) * effectiveScale);
        const xPx = m[4];
        const yPx = m[5] - hPx * 0.85;
        rawItems.push({ x: xPx, y: yPx, w: wPx, h: hPx * 1.15, text: raw.str, fontPt });
      }

      rawItems.sort((a, b) => (Math.abs(a.y - b.y) < Math.min(a.h, b.h) * 0.45 ? a.x - b.x : a.y - b.y));
      const lines: SpanItem[][] = [];
      for (const it of rawItems) {
        const last = lines[lines.length - 1];
        if (last && Math.abs(last[0].y - it.y) < Math.max(last[0].h, it.h) * 0.45) {
          last.push(it);
        } else {
          lines.push([it]);
        }
      }

      lines.forEach((group, idx) => {
        group.sort((a, b) => a.x - b.x);
        const x0 = Math.min(...group.map((g) => g.x));
        const y0 = Math.min(...group.map((g) => g.y));
        const x1 = Math.max(...group.map((g) => g.x + g.w));
        const y1 = Math.max(...group.map((g) => g.y + g.h));
        const text = group.map((g) => g.text).join(" ").replace(/\s+/g, " ").trim();
        if (!text) return;
        const avgPt = group.reduce((s, g) => s + g.fontPt, 0) / group.length;
        detected.push({
          id: `nat_${pageNum}_${idx}`,
          page: pageNum,
          x: Math.max(0, x0 - 2),
          y: Math.max(0, y0 - 1),
          width: Math.max(24, x1 - x0 + 6),
          height: Math.max(16, y1 - y0 + 2),
          fontSizePt: avgPt,
          originalText: text,
          currentText: text,
          edited: false,
          isNew: false,
        });
      });
    }

    if (detected.length === 0 || forceOcr) {
      editStatusEl.innerHTML = `<span class="loading loading-spinner loading-xs mr-1.5"></span>Scanning Page ${pageNum} with offline Rust Neural OCR for in-place editing...`;
      try {
        const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
        if (blob) {
          const pngBytes = Array.from(new Uint8Array(await blob.arrayBuffer()));
          const ocrRes = await safeInvoke<OcrPageDto>("ocr_recognize_page_png", {
            pngBytes,
            pageNumber: pageNum,
            enableDeskew: false,
            enableDenoise: true,
          });
          const sheetW = sheet.clientWidth || vp.width;
          const sheetH = sheet.clientHeight || vp.height;
          const imgW = Math.max(1, ocrRes.width);
          const imgH = Math.max(1, ocrRes.height);

          ocrRes.lines.forEach((line, idx) => {
            const [bx0, by0, bx1, by1] = line.bbox;
            const sx0 = (bx0 / imgW) * sheetW;
            const sy0 = (by0 / imgH) * sheetH;
            const sx1 = (bx1 / imgW) * sheetW;
            const sy1 = (by1 / imgH) * sheetH;
            const boxH = Math.max(15, sy1 - sy0);
            const fontPt = Math.max(7, Math.min(48, (boxH / effectiveScale) * 0.78));
            detected.push({
              id: `ocr_${pageNum}_${idx}`,
              page: pageNum,
              x: Math.max(0, sx0 - 2),
              y: Math.max(0, sy0 - 1),
              width: Math.max(28, sx1 - sx0 + 6),
              height: boxH + 2,
              fontSizePt: fontPt,
              originalText: line.text,
              currentText: line.text,
              edited: false,
              isNew: false,
            });
          });
          editStatusEl.textContent = `Neural OCR detected ${detected.length} editable text block(s) on Page ${pageNum}. Click any box to edit directly without converting to Word.`;
        }
      } catch (err) {
        editStatusEl.textContent = `OCR scan unavailable (${String(err)}). You can still click anywhere on Page ${pageNum} to add or overlay text.`;
      }
    } else {
      editStatusEl.textContent = `Detected ${detected.length} native text block(s) on Page ${pageNum}. Click any box to edit directly, or click Scan Page with Neural OCR for scanned regions.`;
    }

    editBoxes.push(...detected);
    renderEditLayerOnSheet(pageNum);
    syncEditApplyButton();
  };

  const applyHighlightsToPage = (pageNum: number) => {
    const sheet = pagesHost.querySelector<HTMLElement>(`.pdf-page-sheet[data-page="${pageNum}"]`);
    const textDiv = sheet?.querySelector<HTMLElement>(".textLayer");
    if (!textDiv) return;
    const q = lastSearchQuery.trim().toLowerCase();
    const activeHit = searchCursor >= 0 ? searchHits[searchCursor] : null;
    const spans = Array.from(textDiv.querySelectorAll("span"));
    spans.forEach((sp, idx) => {
      sp.classList.remove("pdf-search-hit", "pdf-search-hit-active");
      if (!q) return;
      if ((sp.textContent ?? "").toLowerCase().includes(q)) {
        sp.classList.add("pdf-search-hit");
        if (activeHit && activeHit.page === pageNum && activeHit.spanIndex === idx) {
          sp.classList.add("pdf-search-hit-active");
        }
      }
    });
  };

  const jumpToPage = async (target: number) => {
    if (!pdfDoc || pageCount === 0) return;
    const clamped = Math.max(1, Math.min(pageCount, target));
    currentPage = clamped;
    syncPageCounter();

    if (viewMode === "single") {
      pagesHost.querySelectorAll<HTMLElement>(".pdf-page-sheet").forEach((s) => {
        s.classList.toggle("hidden", Number(s.dataset.page) !== clamped);
      });
      await renderPageCanvas(clamped, true);
      viewportEl.scrollTop = 0;
    } else {
      const sheet = pagesHost.querySelector<HTMLElement>(`.pdf-page-sheet[data-page="${clamped}"]`);
      if (sheet) {
        viewportEl.scrollTop = Math.max(0, sheet.offsetTop - 16);
        await renderPageCanvas(clamped);
      }
    }
    if (editModeActive) {
      await populateEditBoxesForPage(clamped, false);
    }
  };

  const applyAnnotationAtBox = async (
    pageNum: number,
    x1: number,
    y1: number,
    x2: number,
    y2: number,
    freehandCssPts?: [number, number][]
  ) => {
    const srcWork = await ensureWorkingCopy();
    if (!srcWork) return;
    const vp = pageViewports.get(pageNum);
    if (!vp) return;
    const [px1, py1] = vp.convertToPdfPoint(x1, y1);
    const [px2, py2] = vp.convertToPdfPoint(x2, y2);
    const pdfX = Math.min(px1, px2);
    const pdfY = Math.min(py1, py2);
    const pdfW = Math.max(Math.abs(px2 - px1), 24);
    const pdfH = Math.max(Math.abs(py2 - py1), 16);

    const noteInput = root.querySelector<HTMLInputElement>("#pdf-annot-text");
    let textVal: string | null = null;
    if (activeTool === "text" || activeTool === "comment") {
      textVal = (noteInput?.value || "Review note").trim() || "Review note";
    }

    const pdfPoints = freehandCssPts
      ? freehandCssPts.map(([cx, cy]) => {
          const [px, py] = vp.convertToPdfPoint(cx, cy);
          return [px, py];
        })
      : null;

    const nextTmp = await safeInvoke<string>("pdf_create_working_copy", { src: srcWork });
    await safeInvoke("pdf_annotate", {
      src: srcWork,
      dst: nextTmp,
      req: {
        page: pageNum,
        kind: activeTool,
        x: pdfX,
        y: pdfY,
        width: pdfW,
        height: pdfH,
        text: textVal,
        points: pdfPoints,
      },
    });
    workingPath = nextTmp;
    hasWorkingCopy = true;
    dirty = true;
    syncToolbarDisabled();
    logOp(`Applied ${activeTool} on Page ${pageNum}. Click Save or Save As to write permanently.`);
    ctx.showToast(`Added ${activeTool} to Page ${pageNum}`, "success");
    await reloadDocumentFromPath(workingPath, pageNum);
  };

  const loadBookmarksOutline = async (doc: PDFDocumentProxy) => {
    try {
      const outline = await doc.getOutline();
      if (destroyed) return;
      if (!outline || outline.length === 0) {
        bookmarksPane.innerHTML = `<div class="text-muted text-center py-8 px-2">No bookmarks found in this PDF.</div>`;
        return;
      }
      bookmarksPane.innerHTML = "";
      const renderItems = (items: any[], depth: number) => {
        for (const item of items) {
          const btn = document.createElement("button");
          btn.className = "pdf-bookmark-item truncate block";
          btn.style.paddingLeft = `${8 + depth * 12}px`;
          btn.textContent = item.title || "Untitled section";
          btn.addEventListener("click", async () => {
            try {
              let dest = item.dest;
              if (typeof dest === "string") dest = await doc.getDestination(dest);
              if (Array.isArray(dest) && dest[0]) {
                const idx = await doc.getPageIndex(dest[0]);
                await jumpToPage(idx + 1);
              }
            } catch {
              // ignore unresolvable outline destination
            }
          });
          bookmarksPane.appendChild(btn);
          if (item.items && item.items.length > 0) {
            renderItems(item.items, depth + 1);
          }
        }
      };
      renderItems(outline, 0);
    } catch {
      bookmarksPane.innerHTML = `<div class="text-muted text-center py-8 px-2">Bookmarks unavailable.</div>`;
    }
  };

  const buildPagePlaceholders = async (doc: PDFDocumentProxy) => {
    cleanupDocObservers();
    pagesHost.innerHTML = "";
    thumbsPane.innerHTML = "";

    effectiveScale = await computeEffectiveScale(doc);
    const firstPage = await doc.getPage(1);
    const firstVp = firstPage.getViewport({ scale: effectiveScale });
    const estW = Math.floor(firstVp.width);
    const estH = Math.floor(firstVp.height);

    const pagesFrag = document.createDocumentFragment();

    for (let p = 1; p <= doc.numPages; p++) {
      const sheet = document.createElement("div");
      sheet.className = "pdf-page-sheet";
      if (viewMode === "single" && p !== currentPage) sheet.classList.add("hidden");
      sheet.dataset.page = String(p);
      sheet.style.width = `${estW}px`;
      sheet.style.height = `${estH}px`;

      const canvas = document.createElement("canvas");
      canvas.className = "pdf-page-canvas";
      const textDiv = document.createElement("div");
      textDiv.className = "textLayer";
      const overlay = document.createElement("div");
      const hideOverlay = activeTool === "pointer" || activeTool === "hand" || editModeActive;
      overlay.className = `pdf-annot-overlay${hideOverlay ? " hidden" : ""}`;
      const badge = document.createElement("div");
      badge.className = "pdf-page-badge font-mono-tech";
      badge.textContent = `Page ${p} / ${doc.numPages}`;

      overlay.addEventListener("mousedown", (ev) => {
        if (ev.button !== 0 || activeTool === "pointer" || activeTool === "hand" || editModeActive) return;
        const rect = overlay.getBoundingClientRect();
        const sx = ev.clientX - rect.left;
        const sy = ev.clientY - rect.top;

        if (activeTool === "freehand") {
          const pts: [number, number][] = [[sx, sy]];
          const ns = "http://www.w3.org/2000/svg";
          const svgEl = document.createElementNS(ns, "svg");
          svgEl.setAttribute("class", "pdf-freehand-svg");
          const poly = document.createElementNS(ns, "polyline");
          poly.setAttribute("fill", "none");
          poly.setAttribute("stroke", "#0a6ee8");
          poly.setAttribute("stroke-width", "2.4");
          poly.setAttribute("stroke-linecap", "round");
          poly.setAttribute("stroke-linejoin", "round");
          poly.setAttribute("points", `${sx},${sy}`);
          svgEl.appendChild(poly);
          overlay.appendChild(svgEl);

          const onMove = (mv: MouseEvent) => {
            const cx = Math.max(0, Math.min(rect.width, mv.clientX - rect.left));
            const cy = Math.max(0, Math.min(rect.height, mv.clientY - rect.top));
            const prev = pts[pts.length - 1];
            if (Math.hypot(cx - prev[0], cy - prev[1]) >= 3) {
              pts.push([cx, cy]);
              poly.setAttribute("points", pts.map(([a, b]) => `${a.toFixed(1)},${b.toFixed(1)}`).join(" "));
            }
          };
          const onUp = () => {
            window.removeEventListener("mousemove", onMove);
            window.removeEventListener("mouseup", onUp);
            svgEl.remove();
            if (pts.length >= 2) {
              const xs = pts.map((pt) => pt[0]);
              const ys = pts.map((pt) => pt[1]);
              void applyAnnotationAtBox(p, Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys), pts);
            }
          };
          window.addEventListener("mousemove", onMove);
          window.addEventListener("mouseup", onUp);
          return;
        }

        const marquee = document.createElement("div");
        marquee.className = "pdf-annot-marquee";
        marquee.style.left = `${sx}px`;
        marquee.style.top = `${sy}px`;
        marquee.style.width = "2px";
        marquee.style.height = "2px";
        overlay.appendChild(marquee);

        const onMove = (mv: MouseEvent) => {
          const cx = Math.max(0, Math.min(rect.width, mv.clientX - rect.left));
          const cy = Math.max(0, Math.min(rect.height, mv.clientY - rect.top));
          marquee.style.left = `${Math.min(sx, cx)}px`;
          marquee.style.top = `${Math.min(sy, cy)}px`;
          marquee.style.width = `${Math.max(4, Math.abs(cx - sx))}px`;
          marquee.style.height = `${Math.max(4, Math.abs(cy - sy))}px`;
        };
        const onUp = (up: MouseEvent) => {
          window.removeEventListener("mousemove", onMove);
          window.removeEventListener("mouseup", onUp);
          const ex = Math.max(0, Math.min(rect.width, up.clientX - rect.left));
          const ey = Math.max(0, Math.min(rect.height, up.clientY - rect.top));
          marquee.remove();
          const finalX2 = Math.abs(ex - sx) < 6 ? sx + 110 : ex;
          const finalY2 = Math.abs(ey - sy) < 6 ? sy + 20 : ey;
          void applyAnnotationAtBox(p, sx, sy, finalX2, finalY2);
        };
        window.addEventListener("mousemove", onMove);
        window.addEventListener("mouseup", onUp);
      });

      sheet.append(canvas, textDiv, overlay, badge);
      pagesFrag.appendChild(sheet);
    }

    pagesHost.appendChild(pagesFrag);

    pageObserver = new IntersectionObserver(
      (entries) => {
        for (const ent of entries) {
          if (ent.isIntersecting) {
            const p = Number((ent.target as HTMLElement).dataset.page);
            void renderPageCanvas(p);
            if (viewMode !== "single" && ent.intersectionRatio >= 0.35 && currentPage !== p) {
              currentPage = p;
              syncPageCounter();
            }
          }
        }
      },
      { root: viewportEl, rootMargin: "520px 0px", threshold: [0.01, 0.35] }
    );
    pagesHost.querySelectorAll(".pdf-page-sheet").forEach((s) => pageObserver?.observe(s));

    // Render Page 1 IMMEDIATELY before building hundreds of sidebar thumbnails!
    await renderPageCanvas(currentPage, true);
    if (viewMode !== "single" && currentPage + 1 <= pageCount) {
      void renderPageCanvas(currentPage + 1);
    }

    // Build thumbnail DOM on next animation frame so initial PDF open feels instant
    requestAnimationFrame(() => {
      if (destroyed || pdfDoc !== doc) return;
      const thumbsFrag = document.createDocumentFragment();
      const tH = Math.max(80, Math.round((120 * estH) / Math.max(estW, 1)));
      for (let p = 1; p <= doc.numPages; p++) {
        const tBtn = document.createElement("button");
        tBtn.className = "pdf-thumb-item";
        tBtn.dataset.page = String(p);
        tBtn.dataset.active = String(p === currentPage);
        const tCan = document.createElement("canvas");
        tCan.className = "pdf-thumb-canvas";
        tCan.width = 120;
        tCan.height = tH;
        const tLbl = document.createElement("span");
        tLbl.className = "text-[11px] font-mono-tech text-muted";
        tLbl.textContent = String(p);
        tBtn.append(tCan, tLbl);
        tBtn.addEventListener("click", () => void jumpToPage(p));
        thumbsFrag.appendChild(tBtn);
      }
      thumbsPane.appendChild(thumbsFrag);

      thumbObserver = new IntersectionObserver(
        (entries) => {
          for (const ent of entries) {
            if (ent.isIntersecting) {
              const p = Number((ent.target as HTMLElement).dataset.page);
              void renderThumbCanvas(p);
            }
          }
        },
        { root: thumbsPane, rootMargin: "200px 0px", threshold: 0.01 }
      );
      thumbsPane.querySelectorAll(".pdf-thumb-item").forEach((t) => thumbObserver?.observe(t));
    });
  };

  const renderInfoPanel = () => {
    if (!pdfSummary) return;
    const meta = pdfSummary.metadata ?? {};
    infoPane.innerHTML = `
      <div class="space-y-2">
        <div class="font-semibold text-[11px] uppercase tracking-wider text-muted">Document Summary</div>
        <div class="p-2.5 rounded-lg bg-base-200 border border-base-300 space-y-1">
          <div><span class="text-muted">File:</span> ${escapeHtml(baseName(originalPath || workingPath))}</div>
          <div><span class="text-muted">Pages:</span> ${pdfSummary.page_count}</div>
          <div><span class="text-muted">Encrypted:</span> ${pdfSummary.encrypted ? "Yes" : "No"}</div>
          <div><span class="text-muted">Form Fields:</span> ${pdfSummary.form_fields.length}</div>
          <div><span class="text-muted">Signed:</span> ${pdfSummary.has_digital_signatures ? "Yes" : "No"}</div>
        </div>
      </div>
      <div class="space-y-2 border-t border-base-300/60 pt-3">
        <div class="font-semibold text-[11px] uppercase tracking-wider text-muted">Edit PDF Metadata</div>
        <input id="pdf-meta-title" type="text" placeholder="Title" value="${escapeHtml(meta.Title ?? "")}" class="input input-bordered input-xs w-full" />
        <input id="pdf-meta-author" type="text" placeholder="Author" value="${escapeHtml(meta.Author ?? "")}" class="input input-bordered input-xs w-full" />
        <input id="pdf-meta-subject" type="text" placeholder="Subject" value="${escapeHtml(meta.Subject ?? "")}" class="input input-bordered input-xs w-full" />
        <input id="pdf-meta-keywords" type="text" placeholder="Keywords" value="${escapeHtml(meta.Keywords ?? "")}" class="input input-bordered input-xs w-full" />
        <button id="pdf-meta-save" class="ui-btn ui-btn-sm ui-btn-teal w-full">Apply Metadata</button>
      </div>
    `;

    infoPane.querySelector("#pdf-meta-save")?.addEventListener("click", async () => {
      const srcWork = await ensureWorkingCopy();
      if (!srcWork) return;
      const nextTmp = await safeInvoke<string>("pdf_create_working_copy", { src: srcWork });
      await safeInvoke("pdf_set_metadata", {
        src: srcWork,
        dst: nextTmp,
        title: infoPane.querySelector<HTMLInputElement>("#pdf-meta-title")?.value || null,
        author: infoPane.querySelector<HTMLInputElement>("#pdf-meta-author")?.value || null,
        subject: infoPane.querySelector<HTMLInputElement>("#pdf-meta-subject")?.value || null,
        keywords: infoPane.querySelector<HTMLInputElement>("#pdf-meta-keywords")?.value || null,
      });
      workingPath = nextTmp;
      hasWorkingCopy = true;
      dirty = true;
      syncToolbarDisabled();
      ctx.showToast("PDF metadata updated.", "success");
      await reloadDocumentFromPath(workingPath, currentPage);
    });
  };

  const reloadDocumentFromPath = async (filePath: string, keepPage = 1) => {
    try {
      const rawBytes = await readFileBytes(filePath);
      if (destroyed) return;
      if (rawBytes.length === 0) {
        ctx.showToast("Could not read PDF bytes (empty file or preview mode).", "warning");
        return;
      }

      emptyState.classList.add("hidden");
      pwBox.classList.add("hidden");

      const loadTask = pdfjsLib.getDocument({
        data: rawBytes.slice(),
        password: activePassword ?? undefined,
        isEvalSupported: false,
      });

      const newDoc = await loadTask.promise;
      if (destroyed) {
        void newDoc.destroy();
        return;
      }

      if (pdfDoc) void pdfDoc.destroy();
      pdfDoc = newDoc;
      pageCount = newDoc.numPages;
      currentPage = Math.max(1, Math.min(pageCount, keepPage));
      pageTextsCache = Array(pageCount).fill("");
      pagesHost.classList.remove("hidden");

      syncPageCounter();
      syncToolbarDisabled();

      // Render PDF pages IMMEDIATELY with zero backend blocking
      await buildPagePlaceholders(newDoc);
      logOp(`Loaded ${baseName(originalPath || filePath)} (${pageCount} pages, ${formatBytes(rawBytes.length)})`);

      if (editModeActive) {
        await populateEditBoxesForPage(currentPage, false);
      }

      // Load structural metadata & bookmarks lazily in background
      void loadBookmarksOutline(newDoc);
      void safeInvoke<PdfSummaryDto>("pdf_get_summary", { path: filePath, password: activePassword })
        .then((summary) => {
          if (destroyed) return;
          pdfSummary = summary;
          if (summary.page_texts?.length) {
            summary.page_texts.forEach((txt, i) => {
              if (txt && !pageTextsCache[i]) pageTextsCache[i] = txt;
            });
          }
          const warnEl = root.querySelector<HTMLElement>("#pdf-sig-warn")!;
          if (summary.signature_warning) {
            warnEl.textContent = summary.signature_warning;
            warnEl.classList.remove("hidden");
          } else {
            warnEl.classList.add("hidden");
          }
          renderInfoPanel();
        })
        .catch(() => {
          pdfSummary = {
            page_count: pageCount,
            encrypted: activePassword !== null,
            has_digital_signatures: false,
            signature_warning: null,
            metadata: {},
            form_fields: [],
            page_texts: [],
          };
          renderInfoPanel();
        });
    } catch (err: any) {
      if (err?.name === "PasswordException") {
        pagesHost.classList.add("hidden");
        emptyState.classList.add("hidden");
        pwBox.classList.remove("hidden");
        ctx.showToast(
          err.code === pdfjsLib.PasswordResponses.INCORRECT_PASSWORD
            ? "Incorrect PDF password."
            : "This PDF requires a password.",
          "warning"
        );
        return;
      }
      logOp(`Failed to open PDF: ${String(err)}`);
      ctx.showToast(`Failed to open PDF: ${String(err)}`, "error");
    }
  };

  const openFreshPdf = async (p: string) => {
    originalPath = p;
    workingPath = p;
    hasWorkingCopy = false; // Copy-on-Write: 0 upfront disk copy!
    activePassword = null;
    dirty = false;
    editModeActive = false;
    editSubbar.classList.add("hidden");
    editModeBtn.classList.remove("ui-btn-primary");
    editModeBtn.classList.add("ui-btn-teal");
    editModeBtn.innerHTML = `${icon("edit-3", 14)}<span>Edit PDF</span>`;
    clearEditLayers();

    ctx.addRecent(p);
    ctx.setActiveFiles([p, ...ctx.activeFiles.filter((x) => x !== p)]);
    await reloadDocumentFromPath(p, 1);
  };

  const runSearch = async (query: string) => {
    lastSearchQuery = query;
    searchHits = [];
    searchCursor = -1;
    const q = query.trim().toLowerCase();
    if (!q || !pdfDoc) {
      findCountEl.textContent = "0/0";
      for (const p of renderedPageScale.keys()) applyHighlightsToPage(p);
      return;
    }
    for (let p = 1; p <= pageCount; p++) {
      const sheet = pagesHost.querySelector<HTMLElement>(`.pdf-page-sheet[data-page="${p}"]`);
      if (renderedPageScale.has(p) && sheet) {
        const spans = Array.from(sheet.querySelectorAll(".textLayer span"));
        spans.forEach((sp, idx) => {
          if ((sp.textContent ?? "").toLowerCase().includes(q)) {
            searchHits.push({ page: p, spanIndex: idx });
          }
        });
      } else if ((pageTextsCache[p - 1] ?? "").toLowerCase().includes(q)) {
        searchHits.push({ page: p, spanIndex: -1 });
      }
    }
    if (searchHits.length > 0) {
      searchCursor = 0;
      await focusSearchHit();
    } else {
      findCountEl.textContent = "0/0";
      for (const p of renderedPageScale.keys()) applyHighlightsToPage(p);
    }
  };

  const focusSearchHit = async () => {
    if (searchCursor < 0 || searchCursor >= searchHits.length) return;
    const hit = searchHits[searchCursor];
    findCountEl.textContent = `${searchCursor + 1}/${searchHits.length}`;
    await jumpToPage(hit.page);
    if (hit.spanIndex === -1 && pdfDoc) {
      const sheet = pagesHost.querySelector<HTMLElement>(`.pdf-page-sheet[data-page="${hit.page}"]`);
      const q = lastSearchQuery.trim().toLowerCase();
      const idx = Array.from(sheet?.querySelectorAll(".textLayer span") ?? []).findIndex((sp) =>
        (sp.textContent ?? "").toLowerCase().includes(q)
      );
      if (idx >= 0) hit.spanIndex = idx;
    }
    for (const p of renderedPageScale.keys()) applyHighlightsToPage(p);
    const activeEl = pagesHost.querySelector<HTMLElement>(`.pdf-page-sheet[data-page="${hit.page}"] .pdf-search-hit-active`);
    activeEl?.scrollIntoView({ behavior: "auto", block: "center" });
  };

  const applyZoom = async (next: ZoomMode) => {
    zoomMode = next;
    if (typeof next === "number") {
      const presets = [0.5, 0.75, 1, 1.25, 1.5, 2, 3];
      const matched = presets.find((p) => Math.abs(p - next) < 0.015);
      if (matched !== undefined) {
        zoomCustomOpt.hidden = true;
        zoomSelect.value = String(matched);
      } else {
        zoomCustomOpt.textContent = `${Math.round(next * 100)}%`;
        zoomCustomOpt.hidden = false;
        zoomSelect.value = "custom";
      }
    } else {
      zoomCustomOpt.hidden = true;
      zoomSelect.value = next;
    }
    if (!pdfDoc) return;
    effectiveScale = await computeEffectiveScale(pdfDoc);
    renderedPageScale.clear();
    if (viewMode === "single") {
      await renderPageCanvas(currentPage, true);
    } else {
      const vpRect = viewportEl.getBoundingClientRect();
      const sheets = Array.from(pagesHost.querySelectorAll<HTMLElement>(".pdf-page-sheet"));
      for (const s of sheets) {
        const p = Number(s.dataset.page);
        const page = await pdfDoc.getPage(p);
        const vp = page.getViewport({ scale: effectiveScale });
        s.style.width = `${Math.floor(vp.width)}px`;
        s.style.height = `${Math.floor(vp.height)}px`;
        const r = s.getBoundingClientRect();
        if (r.bottom >= vpRect.top - 500 && r.top <= vpRect.bottom + 500) {
          void renderPageCanvas(p, true);
        }
      }
    }
    if (editModeActive) {
      await populateEditBoxesForPage(currentPage, false);
    }
  };

  const rotateCurrentPage = async (deltaDeg: number) => {
    const srcWork = await ensureWorkingCopy();
    if (!srcWork) return;
    const nextTmp = await safeInvoke<string>("pdf_create_working_copy", { src: srcWork });
    await safeInvoke("pdf_rotate", { src: srcWork, dst: nextTmp, page: currentPage, deltaDeg });
    workingPath = nextTmp;
    hasWorkingCopy = true;
    dirty = true;
    syncToolbarDisabled();
    logOp(`Rotated Page ${currentPage} by ${deltaDeg > 0 ? "+90" : "-90"} deg.`);
    await reloadDocumentFromPath(workingPath, currentPage);
  };

  const applyPendingEdits = async (): Promise<boolean> => {
    const pending = editBoxes.filter((b) => b.edited);
    if (pending.length === 0) return false;
    const srcWork = await ensureWorkingCopy();
    if (!srcWork) return false;

    const payload: any[] = [];
    for (const box of pending) {
      const vp = pageViewports.get(box.page);
      const sheet = pagesHost.querySelector<HTMLElement>(`.pdf-page-sheet[data-page="${box.page}"]`);
      const canvas = sheet?.querySelector<HTMLCanvasElement>(".pdf-page-canvas");
      if (!vp || !canvas) continue;

      const [px1, py1] = vp.convertToPdfPoint(box.x, box.y);
      const [px2, py2] = vp.convertToPdfPoint(box.x + box.width, box.y + box.height);
      const sampled = box.isNew
        ? { bg: [1, 1, 1] as [number, number, number], ink: [0.08, 0.09, 0.12] as [number, number, number] }
        : sampleRegionColors(canvas, box.x, box.y, box.width, box.height);

      payload.push({
        page: box.page,
        x: Math.min(px1, px2),
        y: Math.min(py1, py2),
        width: Math.max(12, Math.abs(px2 - px1)),
        height: Math.max(10, Math.abs(py2 - py1)),
        font_size: box.fontSizePt,
        text: box.currentText,
        bg_rgb: sampled.bg,
        text_rgb: sampled.ink,
      });
    }

    if (payload.length === 0) return false;
    editStatusEl.innerHTML = `<span class="loading loading-spinner loading-xs mr-1.5"></span>Menerapkan ${payload.length} perubahan teks ke PDF...`;
    try {
      const nextTmp = await safeInvoke<string>("pdf_create_working_copy", { src: srcWork });
      const applied = await safeInvoke<number>("pdf_apply_edits", {
        src: srcWork,
        dst: nextTmp,
        edits: payload,
      });
      workingPath = nextTmp;
      hasWorkingCopy = true;
      dirty = true;
      syncToolbarDisabled();
      clearEditLayers();
      logOp(`Berhasil menerapkan ${applied} perubahan teks ke PDF.`);
      await reloadDocumentFromPath(workingPath, currentPage);
      return true;
    } catch (err) {
      editStatusEl.textContent = `Gagal menerapkan edit: ${String(err)}`;
      ctx.showToast(String(err), "error");
      return false;
    }
  };

  const saveWorkingToOriginal = async () => {
    if (!workingPath || !originalPath) return;
    if (editBoxes.some((b) => b.edited)) {
      const ok = await applyPendingEdits();
      if (!ok) return;
    }
    if (workingPath !== originalPath) {
      await safeInvoke("pdf_copy_file", { src: workingPath, dst: originalPath });
    }
    dirty = false;
    syncToolbarDisabled();
    ctx.showToast(`Tersimpan ke ${baseName(originalPath)}`, "success");
    logOp(`Perubahan disimpan ke ${originalPath}`);
  };

  // Zero-allocation RAF scroll progress & HUD handler (locked 60/120Hz smooth scrolling!)
  viewportEl.addEventListener(
    "scroll",
    () => {
      if (!pdfDoc || pageCount === 0 || scrollRafId !== null) return;
      scrollRafId = requestAnimationFrame(() => {
        scrollRafId = null;
        const maxScroll = Math.max(1, viewportEl.scrollHeight - viewportEl.clientHeight);
        const ratio = Math.max(0, Math.min(1, viewportEl.scrollTop / maxScroll));
        scrollProgressEl.style.transform = `scaleX(${ratio})`;

        const nextHud = `Page ${currentPage} of ${pageCount} · ${Math.round(effectiveScale * 100)}%`;
        if (nextHud !== lastHudText) {
          lastHudText = nextHud;
          floatingHudEl.textContent = nextHud;
        }
        floatingHudEl.dataset.visible = "true";
        if (hudHideTimer !== null) window.clearTimeout(hudHideTimer);
        hudHideTimer = window.setTimeout(() => {
          floatingHudEl.dataset.visible = "false";
        }, 950);
      });
    },
    { passive: true }
  );

  // Hand Pan smooth dragging
  viewportEl.addEventListener("mousedown", (ev) => {
    if (activeTool !== "hand" || ev.button !== 0) return;
    viewportEl.dataset.panning = "true";
    const startX = ev.clientX;
    const startY = ev.clientY;
    const origLeft = viewportEl.scrollLeft;
    const origTop = viewportEl.scrollTop;
    const onMove = (mv: MouseEvent) => {
      viewportEl.scrollLeft = origLeft - (mv.clientX - startX);
      viewportEl.scrollTop = origTop - (mv.clientY - startY);
    };
    const onUp = () => {
      viewportEl.dataset.panning = "false";
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  });

  // Ctrl+Wheel (mouse) & Touchpad Pinch-to-Zoom smooth zoom
  let pendingWheelZoom: number | null = null;
  let wheelZoomTimer: number | null = null;
  viewportEl.addEventListener(
    "wheel",
    (ev) => {
      if (!ev.ctrlKey || !pdfDoc) return;
      ev.preventDefault();
      const base = pendingWheelZoom ?? effectiveScale;
      const isPinch = Math.abs(ev.deltaY) < 45;
      const nextRaw = isPinch
        ? base * Math.exp(-ev.deltaY * 0.014)
        : base + (ev.deltaY < 0 ? 0.12 : -0.12);
      const next = Math.max(0.25, Math.min(4.0, nextRaw));
      pendingWheelZoom = next;

      zoomCustomOpt.textContent = `${Math.round(next * 100)}%`;
      zoomCustomOpt.hidden = false;
      zoomSelect.value = "custom";
      floatingHudEl.textContent = `${Math.round(next * 100)}%`;
      floatingHudEl.dataset.visible = "true";
      if (hudHideTimer !== null) window.clearTimeout(hudHideTimer);
      hudHideTimer = window.setTimeout(() => {
        floatingHudEl.dataset.visible = "false";
      }, 900);

      if (wheelZoomTimer !== null) window.clearTimeout(wheelZoomTimer);
      wheelZoomTimer = window.setTimeout(() => {
        const target = pendingWheelZoom;
        pendingWheelZoom = null;
        if (target !== null) void applyZoom(Number(target.toFixed(2)));
      }, isPinch ? 60 : 16);
    },
    { passive: false }
  );

  // Acrobat & Fullscreen keyboard shortcuts
  keydownHandler = (e: KeyboardEvent) => {
    if (destroyed) return;
    if (e.key === "F11") {
      e.preventDefault();
      void setPdfFullscreen(!isFullscreen);
      return;
    }
    if (e.key === "Escape") {
      if (isFullscreen) {
        e.preventDefault();
        void setPdfFullscreen(false);
        return;
      }
      if (editModeActive) {
        e.preventDefault();
        void setEditMode(false);
        return;
      }
    }
    if (!pdfDoc) return;
    const tag = (e.target as HTMLElement | null)?.tagName;
    const inTextField = tag === "INPUT" || tag === "TEXTAREA";
    if (e.ctrlKey && e.key.toLowerCase() === "f") {
      e.preventDefault();
      findInput.focus();
      findInput.select();
    } else if (e.ctrlKey && e.key.toLowerCase() === "s") {
      e.preventDefault();
      void saveWorkingToOriginal();
    } else if (e.ctrlKey && e.key.toLowerCase() === "p") {
      e.preventDefault();
      root.querySelector<HTMLButtonElement>("#pdf-print")?.click();
    } else if (e.ctrlKey && (e.key === "=" || e.key === "+" || e.code === "Equal" || e.code === "NumpadAdd")) {
      e.preventDefault();
      void applyZoom(Math.min(4.0, Number((effectiveScale + 0.15).toFixed(2))));
    } else if (e.ctrlKey && (e.key === "-" || e.key === "_" || e.code === "Minus" || e.code === "NumpadSubtract")) {
      e.preventDefault();
      void applyZoom(Math.max(0.25, Number((effectiveScale - 0.15).toFixed(2))));
    } else if (e.ctrlKey && (e.key === "0" || e.code === "Digit0" || e.code === "Numpad0")) {
      e.preventDefault();
      void applyZoom("fit-width");
    } else if (!inTextField && e.key === "PageDown") {
      e.preventDefault();
      void jumpToPage(currentPage + 1);
    } else if (!inTextField && e.key === "PageUp") {
      e.preventDefault();
      void jumpToPage(currentPage - 1);
    }
  };
  window.addEventListener("keydown", keydownHandler);

  // Wire Fullscreen & Edit PDF Mode actions
  root.querySelector("#pdf-fullscreen")?.addEventListener("click", () => void setPdfFullscreen(!isFullscreen));
  editModeBtn.addEventListener("click", () => void setEditMode(!editModeActive));
  root.querySelector("#pdf-edit-cancel")?.addEventListener("click", () => void setEditMode(false));
  root.querySelector("#pdf-edit-run-ocr")?.addEventListener("click", () => {
    if (pdfDoc) void populateEditBoxesForPage(currentPage, true);
  });

  const syncSelectedBoxPreview = (box: EditableBox) => {
    box.edited = box.isNew ? box.currentText.trim().length > 0 : box.currentText !== box.originalText;
    const boxEl = pagesHost.querySelector<HTMLElement>(`.pdf-edit-box[data-box-id="${box.id}"]`);
    if (boxEl) {
      boxEl.dataset.edited = String(box.edited);
      if (box.edited) {
        boxEl.style.fontSize = `${Math.max(8, Math.round(box.fontSizePt * effectiveScale))}px`;
        boxEl.textContent = box.currentText;
      } else {
        boxEl.textContent = "";
      }
    }
    syncEditApplyButton();
  };

  boxTextarea.addEventListener("input", () => {
    const box = editBoxes.find((b) => b.id === selectedBoxId);
    if (!box) return;
    box.currentText = boxTextarea.value;
    syncSelectedBoxPreview(box);
  });

  boxFontSize.addEventListener("input", () => {
    const box = editBoxes.find((b) => b.id === selectedBoxId);
    if (!box) return;
    box.fontSizePt = Math.max(6, Math.min(72, Number(boxFontSize.value) || 11));
    syncSelectedBoxPreview(box);
  });

  root.querySelector("#pdf-box-clear")?.addEventListener("click", () => {
    const box = editBoxes.find((b) => b.id === selectedBoxId);
    if (!box) return;
    box.currentText = "";
    boxTextarea.value = "";
    box.edited = true;
    syncSelectedBoxPreview(box);
  });

  root.querySelector("#pdf-box-revert")?.addEventListener("click", () => {
    const box = editBoxes.find((b) => b.id === selectedBoxId);
    if (!box) return;
    box.currentText = box.originalText;
    boxTextarea.value = box.originalText;
    syncSelectedBoxPreview(box);
  });

  editApplyBtn.addEventListener("click", async () => {
    const ok = await applyPendingEdits();
    if (ok) ctx.showToast("Perubahan diterapkan ke pratinjau. Klik Simpan untuk menulis permanen.", "success");
  });

  editApplySaveBtn.addEventListener("click", () => void saveWorkingToOriginal());

  // Wire Standard Toolbar & Drawer Events
  const pickAndOpenPdf = async () => {
    const f = await pickFiles(false, [{ name: "PDF Documents", extensions: ["pdf"] }]);
    if (f[0]) await openFreshPdf(f[0]);
  };
  root.querySelector("#pdf-open")?.addEventListener("click", () => void pickAndOpenPdf());
  root.querySelector("#pdf-empty-open")?.addEventListener("click", () => void pickAndOpenPdf());

  root.querySelector("#pdf-pw-unlock")?.addEventListener("click", () => {
    activePassword = root.querySelector<HTMLInputElement>("#pdf-pw-input")?.value ?? "";
    void reloadDocumentFromPath(workingPath || originalPath, 1);
  });

  root.querySelector("#pdf-save")?.addEventListener("click", () => void saveWorkingToOriginal());

  root.querySelector("#pdf-save-as")?.addEventListener("click", async () => {
    if (!workingPath) return;
    const dst = await pickSavePath(baseName(originalPath || "document.pdf"), [{ name: "PDF", extensions: ["pdf"] }]);
    if (!dst) return;
    await safeInvoke("pdf_copy_file", { src: workingPath, dst });
    originalPath = dst;
    dirty = false;
    syncToolbarDisabled();
    ctx.addRecent(dst);
    ctx.showToast(`Saved copy to ${baseName(dst)}`, "success");
    logOp(`Exported PDF to ${dst}`);
  });

  root.querySelector("#pdf-print")?.addEventListener("click", async () => {
    if (!pdfDoc) return;
    for (let p = 1; p <= Math.min(pageCount, 30); p++) {
      await renderPageCanvas(p);
    }
    window.print();
  });

  root.querySelector("#pdf-toggle-left")?.addEventListener("click", (ev) => {
    leftOpen = !leftOpen;
    leftRail.classList.toggle("hidden", !leftOpen);
    (ev.currentTarget as HTMLElement).dataset.active = String(leftOpen);
  });

  root.querySelector("#pdf-toggle-right")?.addEventListener("click", () => {
    rightOpen = !rightOpen;
    rightRail.classList.toggle("hidden", !rightOpen);
  });

  const switchLeftTab = (tab: LeftTab) => {
    leftTab = tab;
    root.querySelector<HTMLElement>("#pdf-tab-thumbs")!.dataset.active = String(tab === "thumbs");
    root.querySelector<HTMLElement>("#pdf-tab-bookmarks")!.dataset.active = String(tab === "bookmarks");
    root.querySelector<HTMLElement>("#pdf-tab-info")!.dataset.active = String(tab === "info");
    thumbsPane.classList.toggle("hidden", tab !== "thumbs");
    bookmarksPane.classList.toggle("hidden", tab !== "bookmarks");
    infoPane.classList.toggle("hidden", tab !== "info");
  };
  root.querySelector("#pdf-tab-thumbs")?.addEventListener("click", () => switchLeftTab("thumbs"));
  root.querySelector("#pdf-tab-bookmarks")?.addEventListener("click", () => switchLeftTab("bookmarks"));
  root.querySelector("#pdf-tab-info")?.addEventListener("click", () => switchLeftTab("info"));

  root.querySelector("#pdf-prev-page")?.addEventListener("click", () => void jumpToPage(currentPage - 1));
  root.querySelector("#pdf-next-page")?.addEventListener("click", () => void jumpToPage(currentPage + 1));
  pageInput.addEventListener("change", () => void jumpToPage(Number(pageInput.value) || 1));

  zoomSelect.addEventListener("change", () => {
    const v = zoomSelect.value;
    if (v === "custom") return;
    void applyZoom(v === "fit-width" || v === "fit-page" ? v : Number(v));
  });
  root.querySelector("#pdf-zoom-out")?.addEventListener("click", () => {
    void applyZoom(Math.max(0.25, Number((effectiveScale - 0.15).toFixed(2))));
  });
  root.querySelector("#pdf-zoom-in")?.addEventListener("click", () => {
    void applyZoom(Math.min(4.0, Number((effectiveScale + 0.15).toFixed(2))));
  });

  root.querySelector("#pdf-view-mode")?.addEventListener("click", async () => {
    viewMode = viewMode === "continuous" ? "spread" : viewMode === "spread" ? "single" : "continuous";
    const labels: Record<ViewMode, string> = {
      continuous: "Continuous",
      spread: "2-Page Spread",
      single: "Single Page",
    };
    root.querySelector("#pdf-view-mode-lbl")!.textContent = labels[viewMode];
    viewportEl.dataset.spread = String(viewMode === "spread");
    pagesHost.querySelectorAll<HTMLElement>(".pdf-page-sheet").forEach((s) => {
      const p = Number(s.dataset.page);
      s.classList.toggle("hidden", viewMode === "single" && p !== currentPage);
    });
    await applyZoom(zoomMode);
  });

  root.querySelector("#pdf-rot-ccw")?.addEventListener("click", () => void rotateCurrentPage(-90));
  root.querySelector("#pdf-rot-cw")?.addEventListener("click", () => void rotateCurrentPage(90));
  root.querySelector("#pdf-tool-rot-ccw")?.addEventListener("click", () => void rotateCurrentPage(-90));
  root.querySelector("#pdf-tool-rot-cw")?.addEventListener("click", () => void rotateCurrentPage(90));

  root.querySelector("#pdf-del-page-btn")?.addEventListener("click", async () => {
    if (!workingPath || pageCount <= 1) return;
    const srcWork = await ensureWorkingCopy();
    const nextTmp = await safeInvoke<string>("pdf_create_working_copy", { src: srcWork });
    const remaining = await safeInvoke<number>("pdf_delete_pages", {
      src: srcWork,
      dst: nextTmp,
      pages: [currentPage],
    });
    workingPath = nextTmp;
    hasWorkingCopy = true;
    dirty = true;
    syncToolbarDisabled();
    ctx.showToast(`Deleted Page ${currentPage} (${remaining} remaining).`, "success");
    logOp(`Deleted Page ${currentPage}. Remaining pages: ${remaining}.`);
    await reloadDocumentFromPath(workingPath, Math.min(currentPage, remaining));
  });

  root.querySelectorAll<HTMLButtonElement>(".pdf-tool-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const t = (btn.dataset.tool as MarkupTool) || "pointer";
      if (editModeActive && t !== "pointer") {
        void setEditMode(false);
      }
      setActiveTool(t);
    });
  });

  findInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      if (findInput.value !== lastSearchQuery) void runSearch(findInput.value);
      else if (searchHits.length) {
        searchCursor = (searchCursor + 1) % searchHits.length;
        void focusSearchHit();
      }
    }
  });
  findInput.addEventListener("input", () => void runSearch(findInput.value));
  root.querySelector("#pdf-find-prev")?.addEventListener("click", () => {
    if (!searchHits.length) return;
    searchCursor = (searchCursor - 1 + searchHits.length) % searchHits.length;
    void focusSearchHit();
  });
  root.querySelector("#pdf-find-next")?.addEventListener("click", () => {
    if (!searchHits.length) return;
    searchCursor = (searchCursor + 1) % searchHits.length;
    void focusSearchHit();
  });

  root.querySelector("#pdf-reset-work")?.addEventListener("click", () => {
    if (originalPath) void openFreshPdf(originalPath);
  });

  root.querySelector("#pdf-redact-btn")?.addEventListener("click", async () => {
    const target = root.querySelector<HTMLInputElement>("#pdf-redact-q")?.value.trim() ?? "";
    if (!workingPath || !target) return;
    const dst = await pickSavePath("redacted.pdf", [{ name: "PDF", extensions: ["pdf"] }]);
    if (!dst) return;
    const hits = await safeInvoke<number>("pdf_redact", { src: workingPath, dst, targetText: target });
    logOp(`True stream redaction replaced ${hits} operator(s) -> ${dst}`);
    ctx.showToast(`Redacted ${hits} occurrence(s).`, "success");
    await openFreshPdf(dst);
  });

  root.querySelector("#pdf-comp-btn")?.addEventListener("click", async () => {
    if (!workingPath) return;
    const dst = await pickSavePath("compressed.pdf", [{ name: "PDF", extensions: ["pdf"] }]);
    if (!dst) return;
    const [before, after] = await safeInvoke<[number, number]>("pdf_compress", { src: workingPath, dst });
    const pct = before > 0 ? (((before - after) / before) * 100).toFixed(1) : "0.0";
    logOp(`Compressed PDF: ${formatBytes(before)} -> ${formatBytes(after)} (${pct}% saved)`);
    ctx.showToast(`Compressed PDF (${formatBytes(after)})`, "success");
  });

  const doMerge = async () => {
    const files = await pickFiles(true, [{ name: "PDF Documents", extensions: ["pdf"] }]);
    if (files.length < 2) {
      ctx.showToast("Select at least 2 PDF files to merge.", "info");
      return;
    }
    const dst = await pickSavePath("merged.pdf", [{ name: "PDF", extensions: ["pdf"] }]);
    if (!dst) return;
    const total = await safeInvoke<number>("pdf_merge_files", { inputs: files, dst });
    logOp(`Merged ${files.length} PDFs (${total} pages) -> ${dst}`);
    ctx.showToast(`Merged ${total} pages.`, "success");
    await openFreshPdf(dst);
  };
  root.querySelector("#pdf-merge-btn")?.addEventListener("click", () => void doMerge());
  root.querySelector("#pdf-empty-merge")?.addEventListener("click", () => void doMerge());

  root.querySelector("#pdf-split-btn")?.addEventListener("click", async () => {
    if (!workingPath || pageCount === 0) return;
    const expr = root.querySelector<HTMLInputElement>("#pdf-extract-range")?.value ?? "1";
    const pages = parsePageRanges(expr, pageCount);
    if (pages.length === 0) {
      ctx.showToast(`Enter valid pages between 1 and ${pageCount} (e.g. 1-3, 5).`, "warning");
      return;
    }
    const dst = await pickSavePath("extracted_pages.pdf", [{ name: "PDF", extensions: ["pdf"] }]);
    if (!dst) return;
    const kept = await safeInvoke<number>("pdf_extract_pages", { src: workingPath, dst, pages });
    logOp(`Extracted ${kept} page(s) [${pages.join(", ")}] -> ${dst}`);
    ctx.showToast(`Extracted ${kept} page(s).`, "success");
  });

  root.querySelector("#pdf-convert-ocr-btn")?.addEventListener("click", () => {
    if (originalPath) {
      ctx.setActiveFiles([originalPath]);
      ctx.navigate("ocr-workspace");
    }
  });

  let resizeTimer: number | undefined;
  resizeObserver = new ResizeObserver(() => {
    if (typeof zoomMode !== "number" && pdfDoc) {
      window.clearTimeout(resizeTimer);
      resizeTimer = window.setTimeout(() => void applyZoom(zoomMode), 120);
    }
  });
  resizeObserver.observe(viewportEl);

  syncToolbarDisabled();
  if (originalPath) {
    void openFreshPdf(originalPath);
  }
}
