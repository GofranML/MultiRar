import { baseName, imageMime, pickFiles, pickSavePath, readFileBytes, safeInvoke } from "../bridge";
import { icon } from "../icons";
import type { AppRuntimeContext } from "./home";

type BgMode = "auto_smart" | "document_signature" | "chroma_color";
type ViewTab = "compare" | "result" | "original";
type CanvasTool = "pan" | "erase" | "keep" | "eyedropper";

interface BgBrushStroke {
  kind: "keep" | "erase";
  radius: number;
  points: [number, number][];
}

interface BgRemovePreviewDto {
  png_base64: string;
  width: number;
  height: number;
  foreground_percent: number;
  detected_bg_rgb: [number, number, number];
  elapsed_ms: number;
}

interface BgRemoveSaveDto {
  output_path: string;
  width: number;
  height: number;
  foreground_percent: number;
  detected_bg_rgb: [number, number, number];
  elapsed_ms: number;
  metadata_stripped: boolean;
}

function hexToRgb(hex: string): [number, number, number] {
  const clean = hex.replace("#", "");
  if (clean.length !== 6) return [255, 255, 255];
  return [
    parseInt(clean.slice(0, 2), 16) || 0,
    parseInt(clean.slice(2, 4), 16) || 0,
    parseInt(clean.slice(4, 6), 16) || 0,
  ];
}

function rgbToHex(rgb: [number, number, number]): string {
  return `#${rgb.map((v) => v.toString(16).padStart(2, "0")).join("")}`;
}

export function renderBgRemoverView(root: HTMLElement, ctx: AppRuntimeContext): void {
  root.innerHTML = `
    <div id="bgr-root" class="grid grid-cols-1 lg:grid-cols-12 gap-4">
      <section class="bento-card p-4 lg:p-5 lg:col-span-8 space-y-3 flex flex-col">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h1 class="text-xl font-semibold">Penghapus Latar Gambar Offline</h1>
            <p class="text-xs text-muted">Diproses lokal di perangkat Anda menggunakan mesin Rust tanpa unggah ke server.</p>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <span class="toolbar-pill text-[11px]">${icon("shield-check", 13)}100% Lokal &amp; Privat</span>
            <button id="bgr-open" class="ui-btn ui-btn-sm ui-btn-primary">${icon("folder-open", 14)}Buka Gambar</button>
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-2 border-y border-base-300/70 py-2 text-xs">
          <div class="ui-segmented" role="group" aria-label="Mode tampilan">
            <button class="ui-seg bgr-view-tab" data-tab="compare" data-active="false">Bandingkan</button>
            <button class="ui-seg bgr-view-tab" data-tab="result" data-active="true">Hasil</button>
            <button class="ui-seg bgr-view-tab" data-tab="original" data-active="false">Asli</button>
          </div>

          <div class="ui-segmented" role="group" aria-label="Alat kanvas">
            <button class="ui-seg bgr-tool-btn" data-tool="pan" data-active="true" title="Geser kanvas">${icon("hand", 13)} Geser</button>
            <button class="ui-seg bgr-tool-btn" data-tool="erase" data-active="false" title="Kuas Hapus: tandai bagian latar yang harus dihapus">${icon("eraser", 13)} Hapus</button>
            <button class="ui-seg bgr-tool-btn" data-tool="keep" data-active="false" title="Kuas Pulihkan: tandai objek yang harus dipertahankan">${icon("pen-tool", 13)} Pulihkan</button>
          </div>

          <div class="flex flex-wrap items-center gap-1.5">
            <button id="bgr-zoom-out" class="ui-btn ui-btn-sm ui-btn-ghost icon-btn" title="Perkecil (Ctrl+-)">${icon("zoom-out", 14)}</button>
            <span id="bgr-zoom-lbl" class="font-mono-tech tabular-nums text-xs w-12 text-center">100%</span>
            <button id="bgr-zoom-in" class="ui-btn ui-btn-sm ui-btn-ghost icon-btn" title="Perbesar (Ctrl++)">${icon("zoom-in", 14)}</button>
            <button id="bgr-zoom-fit" class="ui-btn ui-btn-sm ui-btn-secondary">Pas</button>
            <span class="pdf-tool-sep"></span>
            <button id="bgr-checker-toggle" class="ui-btn ui-btn-sm ui-btn-secondary" title="Ganti pola latar transparan">Latar: Gelap</button>
          </div>
        </div>

        <div id="bgr-brush-bar" class="hidden flex flex-wrap items-center justify-between gap-2 px-3 py-1.5 rounded-lg bg-base-100 border border-base-300 text-xs">
          <div class="flex items-center gap-2.5">
            <span class="font-medium">Ukuran Kuas:</span>
            <input id="bgr-brush-size" type="range" min="6" max="72" value="22" class="range range-xs range-primary w-28" />
            <span id="bgr-brush-sz-lbl" class="font-mono-tech tabular-nums w-10">22 px</span>
          </div>
          <div class="flex items-center gap-1.5">
            <button id="bgr-undo-stroke" class="ui-btn ui-btn-sm ui-btn-secondary" disabled>Urungkan</button>
            <button id="bgr-clear-strokes" class="ui-btn ui-btn-sm ui-btn-ghost" disabled>Reset Kuas</button>
          </div>
        </div>

        <div id="bgr-stage" data-zoom-surface="true" class="img-zoom-stage bg-checker-dark flex-1">
          <div id="bgr-empty" class="text-center space-y-2 p-6 max-w-md">
            <div class="w-11 h-11 rounded-xl bg-primary/12 text-primary grid place-items-center mx-auto">
              ${icon("eraser", 22)}
            </div>
            <div class="text-sm font-semibold">Pilih gambar berkredensial tinggi</div>
            <p class="text-xs text-muted">Cocok untuk pas foto, tanda tangan, KTP/dokumen, atau aset produk tanpa mengirim file ke layanan online.</p>
          </div>

          <div id="bgr-canvas-wrap" class="bg-compare-wrap hidden">
            <img id="bgr-img-orig" alt="" class="block max-h-[460px] max-w-full w-auto h-auto pointer-events-none select-none" />
            <img id="bgr-img-res" alt="" class="hidden absolute inset-0 w-full h-full pointer-events-none select-none" />
            <canvas id="bgr-brush-overlay" class="absolute inset-0 w-full h-full pointer-events-none"></canvas>
            <div id="bgr-handle" class="bg-compare-handle hidden" style="left: 50%;" title="Geser untuk membandingkan"></div>
          </div>

          <div id="bgr-brush-cursor" class="hidden pointer-events-none absolute z-30 rounded-full border-2" style="transform: translate(-50%, -50%);"></div>

          <div id="bgr-busy" class="absolute top-3 right-3 toolbar-pill text-xs" style="display: none;">
            <span class="loading loading-spinner loading-xs"></span>
            <span>Memproses...</span>
          </div>
        </div>

        <div id="bgr-stats" class="flex flex-wrap items-center justify-between gap-2 text-xs text-muted">
          <span id="bgr-meta">Belum ada gambar dimuat.</span>
          <span id="bgr-hint" class="text-muted">Scroll / Cubit touchpad untuk zoom, atau pilih Kuas Hapus / Pulihkan untuk merapikan tepi.</span>
        </div>
      </section>

      <section class="bento-card p-4 lg:p-5 lg:col-span-4 space-y-4 text-xs">
        <div class="flex items-center justify-between border-b border-base-300/70 pb-2">
          <h2 class="text-base font-semibold">Pengaturan Pemisahan</h2>
          <div class="flex items-center gap-2">
            <span id="bgr-detected-chip" class="hidden flex items-center gap-1.5 text-[11px] text-muted">
              <span>Latar:</span>
              <span id="bgr-detected-dot" class="w-3.5 h-3.5 rounded border border-base-300 inline-block"></span>
            </span>
            <button id="bgr-reset-opts" class="ui-btn ui-btn-xs ui-btn-ghost text-[11px]" title="Kembalikan pengaturan ke nilai bawaan">Reset</button>
          </div>
        </div>

        <div class="space-y-1.5">
          <div class="font-medium">Mode Deteksi</div>
          <div class="ui-segmented w-full" role="group" aria-label="Mode deteksi latar">
            <button class="ui-seg flex-1 bgr-mode-btn" data-mode="auto_smart" data-active="true">Otomatis</button>
            <button class="ui-seg flex-1 bgr-mode-btn" data-mode="document_signature" data-active="false">Dokumen / TTD</button>
            <button class="ui-seg flex-1 bgr-mode-btn" data-mode="chroma_color" data-active="false">Pilih Warna</button>
          </div>
        </div>

        <div id="bgr-chroma-box" class="hidden p-2.5 rounded-lg bg-base-100 border border-base-300 space-y-2">
          <div class="flex items-center justify-between gap-2">
            <span class="font-medium flex items-center gap-1.5">${icon("pipette", 13)}Warna Target</span>
            <input id="bgr-sample-color" type="color" value="#ffffff" class="w-8 h-6 rounded border border-base-300 cursor-pointer" />
          </div>
          <p class="text-[11px] text-muted">Klik langsung pada gambar di sebelah kiri atau pilih warna di atas.</p>
        </div>

        <label class="block space-y-1">
          <div class="flex justify-between">
            <span class="font-medium">Sensitivitas</span>
            <span id="bgr-sens-val" class="font-mono-tech tabular-nums">32</span>
          </div>
          <input id="bgr-sens" type="range" min="1" max="100" value="32" class="range range-xs range-primary w-full" />
        </label>

        <label class="block space-y-1">
          <div class="flex justify-between">
            <span class="font-medium">Kehalusan Tepi</span>
            <span id="bgr-soft-val" class="font-mono-tech tabular-nums">1.0 px</span>
          </div>
          <input id="bgr-soft" type="range" min="0" max="5" step="0.5" value="1.0" class="range range-xs range-primary w-full" />
        </label>

        <div class="space-y-2 pt-1">
          <label class="flex items-center gap-2 cursor-pointer" title="Pertahankan area putih di dalam objek (kemeja, mata). Matikan jika ingin menghapus celah latar yang tertutup rapat di antara helai rambut atau lengan.">
            <input id="bgr-connected" type="checkbox" checked class="checkbox checkbox-xs checkbox-primary" />
            <span>Lindungi area dalam subjek</span>
          </label>
          <label class="flex items-center gap-2 cursor-pointer">
            <input id="bgr-decontam" type="checkbox" checked class="checkbox checkbox-xs checkbox-primary" />
            <span>Hapus halo / garis tepi latar</span>
          </label>
          <label class="flex items-center gap-2 cursor-pointer">
            <input id="bgr-strip-meta" type="checkbox" checked class="checkbox checkbox-xs checkbox-primary" />
            <span>Hapus metadata EXIF/GPS saat simpan</span>
          </label>
        </div>

        <div class="space-y-2 border-t border-base-300/70 pt-3">
          <div class="font-medium">Latar Pengganti</div>
          <div class="flex flex-wrap items-center gap-2">
            <button class="bg-swatch-btn bg-checker-light" data-bg="transparent" data-active="true" title="Transparan (PNG)"></button>
            <button class="bg-swatch-btn" style="background:#ffffff" data-bg="#ffffff" data-active="false" title="Putih Bersih"></button>
            <button class="bg-swatch-btn" style="background:#db1514" data-bg="#db1514" data-active="false" title="Merah Pas Foto"></button>
            <button class="bg-swatch-btn" style="background:#0b5ed7" data-bg="#0b5ed7" data-active="false" title="Biru Pas Foto"></button>
            <label class="flex items-center gap-1.5 ml-1 cursor-pointer" title="Warna kustom">
              <input id="bgr-custom-bg" type="color" value="#f1f5f9" class="w-7 h-7 rounded border border-base-300 cursor-pointer" />
              <span class="text-[11px] text-muted">Kustom</span>
            </label>
          </div>
        </div>

        <div class="space-y-2 border-t border-base-300/70 pt-3">
          <button id="bgr-refresh" class="ui-btn ui-btn-secondary w-full" disabled>${icon("refresh", 14)}Perbarui Pratinjau</button>
          <button id="bgr-save" class="ui-btn ui-btn-teal w-full" disabled>${icon("save", 14)}Simpan Hasil</button>
        </div>
      </section>
    </div>
  `;

  let srcPath = ctx.activeFiles.find((p) => /\.(png|jpg|jpeg|webp|bmp|gif|ico|tif|tiff)$/i.test(p)) ?? "";
  let origBlobUrl: string | null = null;
  let mode: BgMode = "auto_smart";
  let viewTab: ViewTab = "result";
  let tool: CanvasTool = "pan";
  let splitPct = 50;
  let zoom = 1.0;
  let panX = 0;
  let panY = 0;
  let checkerDark = true;
  let brushSizePx = 22;
  let strokes: BgBrushStroke[] = [];
  let sampleRgb: [number, number, number] | null = null;
  let outputBgRgb: [number, number, number] | null = null;
  let previewTimer: number | null = null;
  let destroyed = false;
  let isProcessing = false;
  let pendingRerun = false;

  const stageEl = root.querySelector<HTMLElement>("#bgr-stage")!;
  const emptyEl = root.querySelector<HTMLElement>("#bgr-empty")!;
  const wrapEl = root.querySelector<HTMLElement>("#bgr-canvas-wrap")!;
  const origImg = root.querySelector<HTMLImageElement>("#bgr-img-orig")!;
  const resImg = root.querySelector<HTMLImageElement>("#bgr-img-res")!;
  const overlayCanvas = root.querySelector<HTMLCanvasElement>("#bgr-brush-overlay")!;
  const handleEl = root.querySelector<HTMLElement>("#bgr-handle")!;
  const brushBar = root.querySelector<HTMLElement>("#bgr-brush-bar")!;
  const brushCursor = root.querySelector<HTMLElement>("#bgr-brush-cursor")!;
  const busyEl = root.querySelector<HTMLElement>("#bgr-busy")!;
  const metaEl = root.querySelector<HTMLElement>("#bgr-meta")!;
  const hintEl = root.querySelector<HTMLElement>("#bgr-hint")!;
  const zoomLbl = root.querySelector<HTMLElement>("#bgr-zoom-lbl")!;
  const sensInput = root.querySelector<HTMLInputElement>("#bgr-sens")!;
  const softInput = root.querySelector<HTMLInputElement>("#bgr-soft")!;
  const connInput = root.querySelector<HTMLInputElement>("#bgr-connected")!;
  const decontamInput = root.querySelector<HTMLInputElement>("#bgr-decontam")!;
  const stripInput = root.querySelector<HTMLInputElement>("#bgr-strip-meta")!;
  const chromaBox = root.querySelector<HTMLElement>("#bgr-chroma-box")!;
  const sampleColorInput = root.querySelector<HTMLInputElement>("#bgr-sample-color")!;
  const undoBtn = root.querySelector<HTMLButtonElement>("#bgr-undo-stroke")!;
  const clearStrokesBtn = root.querySelector<HTMLButtonElement>("#bgr-clear-strokes")!;
  const refreshBtn = root.querySelector<HTMLButtonElement>("#bgr-refresh")!;
  const saveBtn = root.querySelector<HTMLButtonElement>("#bgr-save")!;

  const syncStrokeButtons = () => {
    undoBtn.disabled = strokes.length === 0;
    clearStrokesBtn.disabled = strokes.length === 0;
  };

  const drawTempOverlayStroke = (stroke: BgBrushStroke) => {
    const rect = origImg.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    if (overlayCanvas.width !== origImg.clientWidth || overlayCanvas.height !== origImg.clientHeight) {
      overlayCanvas.width = Math.max(1, origImg.clientWidth);
      overlayCanvas.height = Math.max(1, origImg.clientHeight);
    }
    const g = overlayCanvas.getContext("2d");
    if (!g || stroke.points.length === 0) return;
    const w = overlayCanvas.width;
    const h = overlayCanvas.height;
    g.strokeStyle = stroke.kind === "keep" ? "rgba(16, 185, 129, 0.55)" : "rgba(239, 68, 68, 0.55)";
    g.fillStyle = g.strokeStyle;
    g.lineCap = "round";
    g.lineJoin = "round";
    g.lineWidth = Math.max(2, stroke.radius * Math.max(w, h) * 2);
    if (stroke.points.length === 1) {
      g.beginPath();
      g.arc(stroke.points[0][0] * w, stroke.points[0][1] * h, g.lineWidth / 2, 0, Math.PI * 2);
      g.fill();
    } else {
      g.beginPath();
      g.moveTo(stroke.points[0][0] * w, stroke.points[0][1] * h);
      for (let i = 1; i < stroke.points.length; i++) {
        g.lineTo(stroke.points[i][0] * w, stroke.points[i][1] * h);
      }
      g.stroke();
    }
  };

  const clearOverlay = () => {
    const g = overlayCanvas.getContext("2d");
    if (g) g.clearRect(0, 0, overlayCanvas.width, overlayCanvas.height);
  };

  const applyTransform = () => {
    wrapEl.style.transform = `translate(${panX}px, ${panY}px) scale(${zoom})`;
    zoomLbl.textContent = `${Math.round(zoom * 100)}%`;
  };

  const resetZoom = () => {
    zoom = 1.0;
    panX = 0;
    panY = 0;
    applyTransform();
  };

  const applyViewMode = () => {
    if (viewTab === "compare") {
      origImg.style.opacity = "1";
      resImg.style.opacity = "1";
      resImg.style.clipPath = `inset(0 0 0 ${splitPct}%)`;
      handleEl.style.left = `${splitPct}%`;
      handleEl.classList.remove("hidden");
    } else if (viewTab === "result") {
      origImg.style.opacity = "0";
      resImg.style.opacity = "1";
      resImg.style.clipPath = "inset(0 0 0 0)";
      handleEl.classList.add("hidden");
    } else {
      origImg.style.opacity = "1";
      resImg.style.opacity = "0";
      handleEl.classList.add("hidden");
    }
  };

  const setTool = (next: CanvasTool) => {
    tool = next;
    root.querySelectorAll<HTMLButtonElement>(".bgr-tool-btn").forEach((b) => {
      b.dataset.active = String(b.dataset.tool === next);
    });
    const isBrush = next === "erase" || next === "keep";
    brushBar.classList.toggle("hidden", !isBrush);
    if (!isBrush) brushCursor.classList.add("hidden");
    stageEl.style.cursor = isBrush ? "none" : next === "eyedropper" ? "crosshair" : "grab";
    if (next === "erase") {
      hintEl.textContent = "Kuas Hapus: usapkan pada sisa latar atau celah dalam yang ingin dihapus.";
    } else if (next === "keep") {
      hintEl.textContent = "Kuas Pulihkan: usapkan pada bagian objek yang ingin dipertahankan.";
    } else if (next === "eyedropper") {
      hintEl.textContent = "Klik pada area gambar untuk mengambil sampel warna latar.";
    } else {
      hintEl.textContent = "Scroll / Cubit touchpad untuk zoom, atau pilih Kuas Hapus / Pulihkan untuk merapikan tepi.";
    }
  };

  const buildParams = (forPreview: boolean) => ({
    mode,
    sensitivity: Number(sensInput.value),
    edge_softness: Number(softInput.value),
    connected_only: connInput.checked,
    decontaminate: decontamInput.checked,
    sample_rgb: mode === "chroma_color" ? sampleRgb : null,
    output_bg_rgb: outputBgRgb,
    strip_metadata: stripInput.checked,
    max_preview_dim: forPreview ? 960 : null,
    strokes,
  });

  const runPreview = async () => {
    if (!srcPath || destroyed) return;
    if (isProcessing) {
      pendingRerun = true;
      return;
    }
    isProcessing = true;
    busyEl.style.display = "inline-flex";
    try {
      const rep = await safeInvoke<BgRemovePreviewDto>("editor_remove_bg_preview", {
        src: srcPath,
        params: buildParams(true),
      });
      if (destroyed) return;
      resImg.src = `data:image/png;base64,${rep.png_base64}`;
      resImg.classList.remove("hidden");
      clearOverlay();
      metaEl.textContent = `${baseName(srcPath)} | ${rep.width}x${rep.height} | Subjek: ${rep.foreground_percent.toFixed(1)}% | ${rep.elapsed_ms} ms`;
      const chip = root.querySelector<HTMLElement>("#bgr-detected-chip");
      const dot = root.querySelector<HTMLElement>("#bgr-detected-dot");
      if (chip && dot) {
        chip.classList.remove("hidden");
        dot.style.backgroundColor = rgbToHex(rep.detected_bg_rgb);
      }
      applyViewMode();
    } catch (err) {
      if (!destroyed) ctx.showToast(`Gagal memproses gambar: ${String(err)}`, "error");
    } finally {
      isProcessing = false;
      busyEl.style.display = "none";
      if (pendingRerun && !destroyed) {
        pendingRerun = false;
        void runPreview();
      }
    }
  };

  const schedulePreview = () => {
    if (!srcPath) return;
    if (previewTimer !== null) window.clearTimeout(previewTimer);
    previewTimer = window.setTimeout(() => void runPreview(), 120);
  };

  const loadImage = async (p: string) => {
    srcPath = p;
    strokes = [];
    syncStrokeButtons();
    clearOverlay();
    try {
      const bytes = await readFileBytes(p);
      if (origBlobUrl) URL.revokeObjectURL(origBlobUrl);
      origBlobUrl = URL.createObjectURL(new Blob([bytes.buffer as ArrayBuffer], { type: imageMime(p) }));
      origImg.src = origBlobUrl;
      resImg.classList.add("hidden");
      resImg.removeAttribute("src");
      emptyEl.classList.add("hidden");
      wrapEl.classList.remove("hidden");
      refreshBtn.disabled = false;
      saveBtn.disabled = false;
      resetZoom();
      ctx.addRecent(p);
      await runPreview();
    } catch (err) {
      ctx.showToast(`Gagal membuka gambar: ${String(err)}`, "error");
    }
  };

  if (srcPath) void loadImage(srcPath);

  root.querySelector("#bgr-open")?.addEventListener("click", async () => {
    const f = await pickFiles(false, [{ name: "Gambar", extensions: ["png", "jpg", "jpeg", "webp", "bmp", "tiff", "gif", "ico"] }]);
    if (f[0]) await loadImage(f[0]);
  });

  root.querySelectorAll<HTMLButtonElement>(".bgr-view-tab").forEach((b) => {
    b.addEventListener("click", () => {
      viewTab = b.dataset.tab as ViewTab;
      root.querySelectorAll<HTMLButtonElement>(".bgr-view-tab").forEach((x) => {
        x.dataset.active = String(x === b);
      });
      applyViewMode();
    });
  });

  root.querySelectorAll<HTMLButtonElement>(".bgr-tool-btn").forEach((b) => {
    b.addEventListener("click", () => setTool(b.dataset.tool as CanvasTool));
  });

  root.querySelector<HTMLInputElement>("#bgr-brush-size")?.addEventListener("input", (ev) => {
    brushSizePx = Number((ev.target as HTMLInputElement).value);
    root.querySelector("#bgr-brush-sz-lbl")!.textContent = `${brushSizePx} px`;
  });

  undoBtn.addEventListener("click", () => {
    if (!strokes.length) return;
    strokes.pop();
    syncStrokeButtons();
    void runPreview();
  });

  clearStrokesBtn.addEventListener("click", () => {
    if (!strokes.length) return;
    strokes = [];
    syncStrokeButtons();
    clearOverlay();
    void runPreview();
  });

  root.querySelectorAll<HTMLButtonElement>(".bgr-mode-btn").forEach((b) => {
    b.addEventListener("click", () => {
      mode = b.dataset.mode as BgMode;
      root.querySelectorAll<HTMLButtonElement>(".bgr-mode-btn").forEach((x) => {
        x.dataset.active = String(x === b);
      });
      chromaBox.classList.toggle("hidden", mode !== "chroma_color");
      if (mode === "chroma_color") setTool("eyedropper");
      else if (tool === "eyedropper") setTool("pan");
      schedulePreview();
    });
  });

  sampleColorInput.addEventListener("input", () => {
    sampleRgb = hexToRgb(sampleColorInput.value);
    schedulePreview();
  });

  sensInput.addEventListener("input", () => {
    root.querySelector("#bgr-sens-val")!.textContent = sensInput.value;
    schedulePreview();
  });
  softInput.addEventListener("input", () => {
    root.querySelector("#bgr-soft-val")!.textContent = `${softInput.value} px`;
    schedulePreview();
  });
  connInput.addEventListener("change", schedulePreview);
  decontamInput.addEventListener("change", schedulePreview);
  root.querySelector("#bgr-reset-opts")?.addEventListener("click", () => {
    sensInput.value = "32";
    root.querySelector("#bgr-sens-val")!.textContent = "32";
    softInput.value = "1.0";
    root.querySelector("#bgr-soft-val")!.textContent = "1.0 px";
    connInput.checked = true;
    decontamInput.checked = true;
    schedulePreview();
  });

  root.querySelectorAll<HTMLButtonElement>(".bg-swatch-btn").forEach((b) => {
    b.addEventListener("click", () => {
      root.querySelectorAll<HTMLButtonElement>(".bg-swatch-btn").forEach((x) => {
        x.dataset.active = String(x === b);
      });
      const val = b.dataset.bg!;
      outputBgRgb = val === "transparent" ? null : hexToRgb(val);
      schedulePreview();
    });
  });

  root.querySelector<HTMLInputElement>("#bgr-custom-bg")?.addEventListener("input", (ev) => {
    root.querySelectorAll<HTMLButtonElement>(".bg-swatch-btn").forEach((x) => {
      x.dataset.active = "false";
    });
    outputBgRgb = hexToRgb((ev.target as HTMLInputElement).value);
    schedulePreview();
  });

  root.querySelector("#bgr-checker-toggle")?.addEventListener("click", (ev) => {
    checkerDark = !checkerDark;
    stageEl.classList.toggle("bg-checker-dark", checkerDark);
    stageEl.classList.toggle("bg-checker-light", !checkerDark);
    (ev.currentTarget as HTMLButtonElement).textContent = checkerDark ? "Latar: Gelap" : "Latar: Terang";
  });

  root.querySelector("#bgr-zoom-in")?.addEventListener("click", () => {
    zoom = Math.min(5.0, Number((zoom + 0.2).toFixed(2)));
    applyTransform();
  });
  root.querySelector("#bgr-zoom-out")?.addEventListener("click", () => {
    zoom = Math.max(0.25, Number((zoom - 0.2).toFixed(2)));
    applyTransform();
  });
  root.querySelector("#bgr-zoom-fit")?.addEventListener("click", resetZoom);

  handleEl.addEventListener("mousedown", (ev) => {
    ev.preventDefault();
    ev.stopPropagation();
    const onMove = (m: MouseEvent) => {
      const rect = wrapEl.getBoundingClientRect();
      if (rect.width <= 0) return;
      splitPct = Math.max(0, Math.min(100, ((m.clientX - rect.left) / rect.width) * 100));
      applyViewMode();
    };
    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  });

  stageEl.addEventListener(
    "wheel",
    (ev) => {
      if (!srcPath) return;
      if (!ev.ctrlKey && Math.abs(ev.deltaY) < 4) return;
      ev.preventDefault();
      const isPinch = ev.ctrlKey && Math.abs(ev.deltaY) < 45;
      const next = isPinch ? zoom * Math.exp(-ev.deltaY * 0.014) : zoom + (ev.deltaY < 0 ? 0.14 : -0.14);
      zoom = Math.max(0.25, Math.min(5.0, next));
      applyTransform();
    },
    { passive: false }
  );

  stageEl.addEventListener("mousemove", (ev) => {
    if (!srcPath || (tool !== "erase" && tool !== "keep")) {
      brushCursor.classList.add("hidden");
      return;
    }
    const stageRect = stageEl.getBoundingClientRect();
    brushCursor.classList.remove("hidden");
    brushCursor.style.left = `${ev.clientX - stageRect.left}px`;
    brushCursor.style.top = `${ev.clientY - stageRect.top}px`;
    brushCursor.style.width = `${brushSizePx}px`;
    brushCursor.style.height = `${brushSizePx}px`;
    brushCursor.style.borderColor = tool === "keep" ? "#10b981" : "#ef4444";
    brushCursor.style.backgroundColor = tool === "keep" ? "rgba(16, 185, 129, 0.16)" : "rgba(239, 68, 68, 0.16)";
  });
  stageEl.addEventListener("mouseleave", () => brushCursor.classList.add("hidden"));

  stageEl.addEventListener("mousedown", (ev) => {
    if (!srcPath || (ev.target as HTMLElement).closest("#bgr-handle")) return;
    const rect = origImg.getBoundingClientRect();

    if (tool === "eyedropper" && ev.button === 0 && !ev.shiftKey) {
      if (
        origImg.naturalWidth > 0 &&
        ev.clientX >= rect.left &&
        ev.clientX <= rect.right &&
        ev.clientY >= rect.top &&
        ev.clientY <= rect.bottom
      ) {
        const px = Math.floor(((ev.clientX - rect.left) / rect.width) * origImg.naturalWidth);
        const py = Math.floor(((ev.clientY - rect.top) / rect.height) * origImg.naturalHeight);
        const c = document.createElement("canvas");
        c.width = origImg.naturalWidth;
        c.height = origImg.naturalHeight;
        const g = c.getContext("2d");
        if (g) {
          g.drawImage(origImg, 0, 0);
          const d = g.getImageData(Math.max(0, Math.min(c.width - 1, px)), Math.max(0, Math.min(c.height - 1, py)), 1, 1).data;
          sampleRgb = [d[0], d[1], d[2]];
          sampleColorInput.value = rgbToHex(sampleRgb);
          void runPreview();
          return;
        }
      }
    }

    if ((tool === "erase" || tool === "keep") && ev.button === 0 && !ev.shiftKey && rect.width > 0 && rect.height > 0) {
      const toNorm = (cx: number, cy: number): [number, number] => [
        Math.max(0, Math.min(1, (cx - rect.left) / rect.width)),
        Math.max(0, Math.min(1, (cy - rect.top) / rect.height)),
      ];
      const normRadius = (brushSizePx * 0.5) / Math.max(rect.width, rect.height);
      const activeStroke: BgBrushStroke = {
        kind: tool,
        radius: normRadius,
        points: [toNorm(ev.clientX, ev.clientY)],
      };
      drawTempOverlayStroke(activeStroke);

      const onMove = (m: MouseEvent) => {
        const pt = toNorm(m.clientX, m.clientY);
        const last = activeStroke.points[activeStroke.points.length - 1];
        if (Math.hypot(pt[0] - last[0], pt[1] - last[1]) >= 0.004) {
          activeStroke.points.push(pt);
          drawTempOverlayStroke(activeStroke);
        }
      };
      const onUp = () => {
        window.removeEventListener("mousemove", onMove);
        window.removeEventListener("mouseup", onUp);
        strokes.push(activeStroke);
        syncStrokeButtons();
        void runPreview();
      };
      window.addEventListener("mousemove", onMove);
      window.addEventListener("mouseup", onUp);
      return;
    }

    const startX = ev.clientX - panX;
    const startY = ev.clientY - panY;
    const onMove = (m: MouseEvent) => {
      panX = m.clientX - startX;
      panY = m.clientY - startY;
      applyTransform();
    };
    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  });

  const onKeyDown = (e: KeyboardEvent) => {
    if (destroyed || !srcPath || !e.ctrlKey) return;
    if (e.key === "=" || e.key === "+" || e.code === "Equal" || e.code === "NumpadAdd") {
      e.preventDefault();
      zoom = Math.min(5.0, Number((zoom + 0.15).toFixed(2)));
      applyTransform();
    } else if (e.key === "-" || e.key === "_" || e.code === "Minus" || e.code === "NumpadSubtract") {
      e.preventDefault();
      zoom = Math.max(0.25, Number((zoom - 0.15).toFixed(2)));
      applyTransform();
    } else if (e.key === "0" || e.code === "Digit0" || e.code === "Numpad0") {
      e.preventDefault();
      resetZoom();
    }
  };
  window.addEventListener("keydown", onKeyDown);

  refreshBtn.addEventListener("click", () => void runPreview());

  saveBtn.addEventListener("click", async () => {
    if (!srcPath) return;
    const stem = baseName(srcPath).replace(/\.[^.]+$/, "");
    const dst = await pickSavePath(`${stem}_nobg.png`, [
      { name: "PNG (Transparan)", extensions: ["png"] },
      { name: "WebP", extensions: ["webp"] },
      { name: "JPEG", extensions: ["jpg", "jpeg"] },
    ]);
    if (!dst) return;
    busyEl.style.display = "inline-flex";
    try {
      const rep = await safeInvoke<BgRemoveSaveDto>("editor_remove_bg_save", {
        src: srcPath,
        dst,
        params: buildParams(false),
      });
      ctx.addRecent(dst);
      ctx.pushHistory({
        category: "viewer",
        summary: `Hapus latar (${rep.width}x${rep.height}, ${rep.elapsed_ms} ms)`,
        path: dst,
        status: "ok",
      });
      ctx.showToast(`Tersimpan ke ${baseName(dst)}`, "success");
    } catch (err) {
      ctx.showToast(`Gagal menyimpan: ${String(err)}`, "error");
    } finally {
      busyEl.style.display = "none";
    }
  });

  const observer = new MutationObserver(() => {
    if (!document.body.contains(root) || !root.querySelector("#bgr-root")) {
      destroyed = true;
      if (previewTimer !== null) window.clearTimeout(previewTimer);
      if (origBlobUrl) URL.revokeObjectURL(origBlobUrl);
      window.removeEventListener("keydown", onKeyDown);
      observer.disconnect();
    }
  });
  observer.observe(root, { childList: true });
}
