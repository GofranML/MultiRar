import { escapeHtml, formatBytes, imageMime, pickFiles, pickSavePath, readFileBytes, safeInvoke } from "../bridge";
import { L } from "../i18n";
import type { AppRuntimeContext } from "./home";
import { renderPdfStudio } from "./pdf_studio";

export function renderViewerEditorView(
  root: HTMLElement,
  mode: "view-documents" | "view-images" | "view-videos" | "view-audio" | "view-pdf" | "view-text",
  ctx: AppRuntimeContext
): void {
  switch (mode) {
    case "view-text":
      renderTextEditor(root, ctx);
      break;
    case "view-images":
      renderImageEditor(root, ctx);
      break;
    case "view-videos":
    case "view-audio":
      renderMediaStudio(root, mode === "view-videos" ? "video" : "audio", ctx);
      break;
    case "view-documents":
      renderOfficeStudio(root, ctx);
      break;
    case "view-pdf":
      renderPdfStudio(root, ctx);
      break;
  }
}

function renderTextEditor(root: HTMLElement, ctx: AppRuntimeContext): void {
  root.innerHTML = `
    <div class="bento-card p-5 space-y-3 h-full flex flex-col">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h1 class="text-xl font-semibold">${L("Editor Teks &amp; Kode", "Text &amp; Code Editor")}</h1>
          <p id="txt-meta" class="text-xs text-muted">${L("Buka file sumber UTF-8 atau encoding lama, konfigurasi, CSV, JSON, YAML, atau log.", "Open any UTF-8 or legacy-encoded source, config, CSV, JSON, YAML, or log file.")}</p>
        </div>
        <div class="flex flex-wrap gap-2">
          <button id="txt-open" class="ui-btn ui-btn-sm ui-btn-primary">${L("Buka File", "Open File")}</button>
          <button id="txt-save" class="ui-btn ui-btn-sm ui-btn-teal">${L("Simpan", "Save")}</button>
          <button id="txt-diff-btn" class="ui-btn ui-btn-sm ui-btn-secondary">${L("Bandingkan Diff", "Compare Diff")}</button>
          <label class="flex items-center gap-1 text-xs"><input id="txt-wrap" type="checkbox" checked class="checkbox checkbox-xs" /> ${L("Bungkus Baris", "Word Wrap")}</label>
        </div>
      </div>

      <div class="flex flex-wrap gap-2 items-center">
        <input id="txt-find" type="text" placeholder="Find..." class="input input-bordered input-xs w-44" />
        <input id="txt-replace" type="text" placeholder="Replace..." class="input input-bordered input-xs w-44" />
        <button id="txt-do-replace" class="ui-btn ui-btn-sm ui-btn-secondary">Replace All</button>
        <span id="txt-status" class="text-xs text-muted ml-auto"></span>
      </div>

      <textarea id="txt-area" spellcheck="false" class="textarea textarea-bordered w-full flex-1 min-h-80 font-mono-tech text-xs leading-relaxed" placeholder="Open a text or code file, or type here..."></textarea>
      <div id="txt-diff-panel" class="hidden bg-base-100 border border-base-300 rounded-lg p-3 max-h-48 overflow-y-auto font-mono-tech text-xs"></div>
    </div>
  `;

  let currentPath = ctx.activeFiles[0] ?? "";
  let originalSnapshot = "";

  const load = async (p: string) => {
    try {
      const data = await safeInvoke<any>("editor_load_text", { path: p });
      currentPath = data.path;
      originalSnapshot = data.content;
      (root.querySelector<HTMLTextAreaElement>("#txt-area")!).value = data.content;
      (root.querySelector("#txt-meta")!).textContent = `${data.path} | Encoding: ${data.detected_encoding} | Lines: ${data.line_count}`;
      ctx.addRecent(p);
    } catch (e) {
      (root.querySelector("#txt-status")!).textContent = String(e);
    }
  };

  if (currentPath) void load(currentPath);

  root.querySelector("#txt-open")?.addEventListener("click", async () => {
    const f = await pickFiles(false);
    if (f[0]) await load(f[0]);
  });

  root.querySelector("#txt-save")?.addEventListener("click", async () => {
    const content = (root.querySelector<HTMLTextAreaElement>("#txt-area")!).value;
    const dst = currentPath || (await pickSavePath("untitled.txt"));
    if (!dst) return;
    await safeInvoke("editor_save_text", { path: dst, content });
    currentPath = dst;
    originalSnapshot = content;
    (root.querySelector("#txt-status")!).textContent = "Saved cleanly.";
    ctx.showToast("Text file saved.", "success");
  });

  root.querySelector("#txt-wrap")?.addEventListener("change", (ev) => {
    const area = root.querySelector<HTMLTextAreaElement>("#txt-area")!;
    area.style.whiteSpace = (ev.target as HTMLInputElement).checked ? "pre-wrap" : "pre";
  });

  root.querySelector("#txt-do-replace")?.addEventListener("click", () => {
    const find = (root.querySelector<HTMLInputElement>("#txt-find")!).value;
    const rep = (root.querySelector<HTMLInputElement>("#txt-replace")!).value;
    if (!find) return;
    const area = root.querySelector<HTMLTextAreaElement>("#txt-area")!;
    area.value = area.value.split(find).join(rep);
  });

  root.querySelector("#txt-diff-btn")?.addEventListener("click", async () => {
    const panel = root.querySelector("#txt-diff-panel")!;
    panel.classList.toggle("hidden");
    const cur = (root.querySelector<HTMLTextAreaElement>("#txt-area")!).value;
    const lines = await safeInvoke<any[]>("editor_diff_texts", { left: originalSnapshot, right: cur });
    panel.innerHTML = lines
      .map((l) => {
        const cls = l.tag === "insert" ? "text-success" : l.tag === "delete" ? "text-error" : "text-muted";
        const prefix = l.tag === "insert" ? "+ " : l.tag === "delete" ? "- " : "  ";
        return `<div class="${cls}">${prefix}${escapeHtml(l.text)}</div>`;
      })
      .join("");
  });
}

function renderImageEditor(root: HTMLElement, ctx: AppRuntimeContext): void {
  root.innerHTML = `
    <div id="img-editor-root" class="grid grid-cols-1 lg:grid-cols-12 gap-4">
      <section class="bento-card p-5 lg:col-span-8 space-y-3">
        <div class="flex flex-wrap justify-between items-center gap-2">
          <h1 class="text-xl font-semibold">${L("Penampil &amp; Editor Gambar", "Image Viewer &amp; Editor")}</h1>
          <div class="flex flex-wrap items-center gap-1.5">
            <button id="img-zoom-out" class="ui-btn ui-btn-sm ui-btn-ghost" title="Perkecil (Ctrl+-)">-</button>
            <span id="img-zoom-lbl" class="font-mono-tech tabular-nums text-xs w-12 text-center">100%</span>
            <button id="img-zoom-in" class="ui-btn ui-btn-sm ui-btn-ghost" title="Perbesar (Ctrl++)">+</button>
            <button id="img-zoom-fit" class="ui-btn ui-btn-sm ui-btn-secondary">${L("Pas", "Fit")}</button>
            <button id="img-bg-remove" class="ui-btn ui-btn-sm ui-btn-secondary" disabled>${L("Hapus Latar (Offline)", "Remove Background")}</button>
            <button id="img-open" class="ui-btn ui-btn-sm ui-btn-primary">${L("Buka Gambar", "Open Image")}</button>
          </div>
        </div>
        <div id="img-stage" data-zoom-surface="true" class="img-zoom-stage bg-base-100 p-3">
          <img id="img-preview" alt="Pratinjau gambar" class="max-h-96 object-contain hidden select-none pointer-events-none" style="transform-origin: center center; will-change: transform;" />
          <span id="img-empty" class="text-xs text-muted">${L("Buka file PNG, JPG, WebP, BMP, TIFF, GIF, atau ICO untuk memeriksa dan mengedit.", "Open PNG, JPG, WebP, BMP, TIFF, GIF, or ICO to inspect and edit.")}</span>
        </div>
        <div id="img-info" class="text-xs text-muted"></div>
      </section>

      <section class="bento-card p-5 lg:col-span-4 space-y-3 text-xs">
        <h2 class="text-base font-semibold">${L("Penyesuaian &amp; Ekspor", "Adjustments &amp; Export")}</h2>
        <label class="block">${L("Putar", "Rotate")}
          <select id="img-rot" class="select select-bordered select-xs w-full mt-1">
            <option value="0">0 deg</option><option value="90">90 deg</option><option value="180">180 deg</option><option value="270">270 deg</option>
          </select>
        </label>
        <div class="flex gap-3">
          <label class="flex items-center gap-1"><input id="img-fliph" type="checkbox" class="checkbox checkbox-xs" /> ${L("Balik H", "Flip H")}</label>
          <label class="flex items-center gap-1"><input id="img-flipv" type="checkbox" class="checkbox checkbox-xs" /> ${L("Balik V", "Flip V")}</label>
        </div>
        <label class="block">${L("Kecerahan (-100..100)", "Brightness (-100..100)")} <input id="img-bright" type="range" min="-80" max="80" value="0" class="range range-xs" /></label>
        <label class="block">${L("Kontras (-50..50)", "Contrast (-50..50)")} <input id="img-contrast" type="range" min="-50" max="50" value="0" class="range range-xs" /></label>
        <div class="flex flex-wrap gap-3">
          <label class="flex items-center gap-1"><input id="img-gray" type="checkbox" class="checkbox checkbox-xs" /> Grayscale</label>
          <label class="flex items-center gap-1"><input id="img-sepia" type="checkbox" class="checkbox checkbox-xs" /> Sepia</label>
          <label class="flex items-center gap-1"><input id="img-inv" type="checkbox" class="checkbox checkbox-xs" /> ${L("Inversi", "Invert")}</label>
          <label class="flex items-center gap-1"><input id="img-meta" type="checkbox" checked class="checkbox checkbox-xs" /> ${L("Simpan EXIF/ICC", "Keep EXIF/ICC")}</label>
        </div>
        <button id="img-save" class="ui-btn ui-btn-teal w-full">${L("Terapkan &amp; Ekspor", "Apply Edits &amp; Export")}</button>
      </section>
    </div>
  `;

  let srcPath = ctx.activeFiles[0] ?? "";
  let currentBlobUrl: string | null = null;
  let zoom = 1.0;
  let panX = 0;
  let panY = 0;
  let destroyed = false;

  const stageEl = root.querySelector<HTMLElement>("#img-stage")!;
  const imgEl = root.querySelector<HTMLImageElement>("#img-preview")!;
  const zoomLbl = root.querySelector<HTMLElement>("#img-zoom-lbl")!;
  const bgRemBtn = root.querySelector<HTMLButtonElement>("#img-bg-remove")!;

  const applyTransform = () => {
    imgEl.style.transform = `translate(${panX}px, ${panY}px) scale(${zoom})`;
    zoomLbl.textContent = `${Math.round(zoom * 100)}%`;
  };
  const resetZoom = () => {
    zoom = 1.0;
    panX = 0;
    panY = 0;
    applyTransform();
  };

  const load = async (p: string) => {
    srcPath = p;
    try {
      const [bytes, info] = await Promise.all([
        readFileBytes(p),
        safeInvoke<any>("editor_inspect_image", { path: p }).catch(() => null),
      ]);
      if (info) {
        (root.querySelector("#img-info")!).textContent = `${info.width}x${info.height} | ${info.color_type} | EXIF: ${info.has_exif} | ICC: ${info.has_icc}`;
      }
      if (currentBlobUrl) URL.revokeObjectURL(currentBlobUrl);
      const blob = new Blob([bytes.buffer as ArrayBuffer], { type: imageMime(p) });
      currentBlobUrl = URL.createObjectURL(blob);
      imgEl.src = currentBlobUrl;
      imgEl.classList.remove("hidden");
      root.querySelector("#img-empty")?.classList.add("hidden");
      bgRemBtn.disabled = false;
      resetZoom();
      ctx.addRecent(p);
    } catch (err) {
      ctx.showToast(`Failed to open image: ${String(err)}`, "error");
    }
  };

  if (srcPath && /\.(png|jpg|jpeg|webp|bmp|gif|ico|svg|tif|tiff)$/i.test(srcPath)) void load(srcPath);

  root.querySelector("#img-open")?.addEventListener("click", async () => {
    const f = await pickFiles(false, [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp", "bmp", "tiff", "gif", "ico"] }]);
    if (f[0]) await load(f[0]);
  });

  bgRemBtn.addEventListener("click", () => {
    if (!srcPath) return;
    ctx.setActiveFiles([srcPath, ...ctx.activeFiles.filter((p) => p !== srcPath)]);
    ctx.navigate("bg-remover");
  });

  root.querySelector("#img-zoom-in")?.addEventListener("click", () => {
    zoom = Math.min(5.0, Number((zoom + 0.2).toFixed(2)));
    applyTransform();
  });
  root.querySelector("#img-zoom-out")?.addEventListener("click", () => {
    zoom = Math.max(0.25, Number((zoom - 0.2).toFixed(2)));
    applyTransform();
  });
  root.querySelector("#img-zoom-fit")?.addEventListener("click", resetZoom);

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

  stageEl.addEventListener("mousedown", (ev) => {
    if (!srcPath) return;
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

  const observer = new MutationObserver(() => {
    if (!document.body.contains(root) || !root.querySelector("#img-editor-root")) {
      destroyed = true;
      if (currentBlobUrl) URL.revokeObjectURL(currentBlobUrl);
      window.removeEventListener("keydown", onKeyDown);
      observer.disconnect();
    }
  });
  observer.observe(root, { childList: true });

  root.querySelector("#img-save")?.addEventListener("click", async () => {
    if (!srcPath) return;
    const dst = await pickSavePath("edited.png", [{ name: "Images", extensions: ["png", "jpg", "webp", "bmp", "tiff"] }]);
    if (!dst) return;
    await safeInvoke("editor_save_image", {
      src: srcPath,
      dst,
      params: {
        crop: null,
        rotate_deg: Number((root.querySelector<HTMLSelectElement>("#img-rot")!).value),
        flip_horizontal: (root.querySelector<HTMLInputElement>("#img-fliph")!).checked,
        flip_vertical: (root.querySelector<HTMLInputElement>("#img-flipv")!).checked,
        resize: null,
        brightness: Number((root.querySelector<HTMLInputElement>("#img-bright")!).value),
        contrast: Number((root.querySelector<HTMLInputElement>("#img-contrast")!).value),
        grayscale: (root.querySelector<HTMLInputElement>("#img-gray")!).checked,
        sepia: (root.querySelector<HTMLInputElement>("#img-sepia")!).checked,
        invert: (root.querySelector<HTMLInputElement>("#img-inv")!).checked,
        blur_sigma: 0,
        preserve_metadata: (root.querySelector<HTMLInputElement>("#img-meta")!).checked,
        quality: 92,
      },
    });
    ctx.showToast("Edited image exported.", "success");
    await load(dst);
  });
}

function renderMediaStudio(root: HTMLElement, kind: "video" | "audio", ctx: AppRuntimeContext): void {
  root.innerHTML = `
    <div class="bento-card p-5 space-y-4">
      <div class="flex justify-between items-center">
        <div>
          <h1 class="text-xl font-semibold">${kind === "video" ? "Video Player & Inspector" : "Audio Player & Trimmer"}</h1>
          <p class="text-xs text-muted">Playback speed, seek timeline, container/codec detection, and WAV/AIFF decoding via Symphonia.</p>
        </div>
        <button id="med-open" class="ui-btn ui-btn-primary">Open ${kind === "video" ? "Video" : "Audio"}</button>
      </div>
      <div id="med-stage" class="bg-base-100 border border-base-300 rounded-lg p-4 flex flex-col items-center justify-center min-h-56">
        <span class="text-xs text-muted">Open a media file to load playback controls and inspect codec signature.</span>
      </div>
      <div class="flex flex-wrap gap-3 items-center text-xs">
        <label>Playback Speed:
          <select id="med-speed" class="select select-bordered select-xs ml-1">
            <option value="0.5">0.5x</option><option value="1" selected>1.0x</option><option value="1.5">1.5x</option><option value="2">2.0x</option>
          </select>
        </label>
        <div id="med-codec" class="font-mono-tech text-muted"></div>
      </div>
    </div>
  `;

  let mediaBlobUrl: string | null = null;
  const loadMedia = async (p: string) => {
    try {
      const [bytes, insp] = await Promise.all([
        readFileBytes(p),
        safeInvoke<any>("detect_file", { path: p }),
      ]);
      (root.querySelector("#med-codec")!).textContent = `${insp.detected_format_name} | ${insp.mime} | ${formatBytes(insp.size_bytes)}`;
      if (mediaBlobUrl) URL.revokeObjectURL(mediaBlobUrl);
      mediaBlobUrl = URL.createObjectURL(new Blob([bytes.buffer as ArrayBuffer], { type: insp.mime || (kind === "video" ? "video/mp4" : "audio/mpeg") }));
      const stage = root.querySelector("#med-stage")!;
      if (kind === "video") {
        stage.innerHTML = `<video id="med-el" controls class="max-h-96 w-full" src="${mediaBlobUrl}"></video>`;
      } else {
        stage.innerHTML = `<audio id="med-el" controls class="w-full" src="${mediaBlobUrl}"></audio>`;
      }
      ctx.addRecent(p);
    } catch (err) {
      ctx.showToast(`Failed to open media: ${String(err)}`, "error");
    }
  };

  root.querySelector("#med-speed")?.addEventListener("change", (ev) => {
    const el = root.querySelector<HTMLMediaElement>("#med-el");
    if (el) el.playbackRate = Number((ev.target as HTMLSelectElement).value);
  });

  root.querySelector("#med-open")?.addEventListener("click", async () => {
    const exts = kind === "video" ? ["mp4", "webm", "mkv", "mov", "avi"] : ["mp3", "wav", "flac", "ogg", "m4a", "aac"];
    const f = await pickFiles(false, [{ name: "Media", extensions: exts }]);
    if (f[0]) await loadMedia(f[0]);
  });

  const initialMedia = ctx.activeFiles[0] ?? "";
  const mediaRe = kind === "video" ? /\.(mp4|webm|mkv|mov|avi)$/i : /\.(mp3|wav|flac|ogg|m4a|aac)$/i;
  if (initialMedia && mediaRe.test(initialMedia)) void loadMedia(initialMedia);
}

function renderOfficeStudio(root: HTMLElement, ctx: AppRuntimeContext): void {
  root.innerHTML = `
    <div class="bento-card p-5 space-y-4">
      <div class="flex flex-wrap justify-between items-center gap-2">
        <div>
          <h1 class="text-xl font-semibold">Office Document, Spreadsheet & Slide Editor</h1>
          <p class="text-xs text-muted">Open and edit DOCX, ODT, XLSX, XLS, ODS, CSV, and PPTX natively in Rust.</p>
        </div>
        <div class="flex gap-2">
          <button id="off-open" class="ui-btn ui-btn-primary">Open Office File</button>
          <button id="off-save" class="ui-btn ui-btn-teal">Save Changes</button>
        </div>
      </div>
      <div id="off-body" class="bg-base-100 border border-base-300 rounded-lg p-4 min-h-80 text-xs">
        Select a .docx, .odt, .xlsx, .csv, or .pptx file to read and edit.
      </div>
    </div>
  `;

  let activePath = "";
  let activeKind: "doc" | "sheet" | "slide" | "" = "";

  const loadOfficeFile = async (filePath: string) => {
    activePath = filePath;
    const ext = activePath.split(".").pop()?.toLowerCase() ?? "";
    const body = root.querySelector("#off-body")!;
    body.innerHTML = `<span class="loading loading-spinner loading-xs mr-1.5"></span>Opening ${escapeHtml(filePath)}...`;
    try {
      if (ext === "xlsx" || ext === "xls" || ext === "ods" || ext === "csv" || ext === "tsv") {
        activeKind = "sheet";
        const sheets = await safeInvoke<any[]>("editor_load_sheets", { path: activePath });
        const rows: string[][] = sheets[0]?.rows ?? [];
        body.innerHTML = `
          <div class="font-semibold mb-2">Sheet: ${escapeHtml(sheets[0]?.name ?? "Sheet1")}</div>
          <div class="overflow-auto max-h-80">
            <table id="off-grid" class="table table-xs">
              <tbody>
                ${rows
                  .slice(0, 60)
                  .map(
                    (r, ri) => `<tr>${r
                      .map((c, ci) => `<td><input data-r="${ri}" data-c="${ci}" class="input input-bordered input-xs w-28" value="${escapeHtml(c)}" /></td>`)
                      .join("")}</tr>`
                  )
                  .join("")}
              </tbody>
            </table>
          </div>
        `;
      } else if (ext === "pptx") {
        activeKind = "slide";
        const slides = await safeInvoke<any[]>("editor_load_slides", { path: activePath });
        body.innerHTML = slides
          .map(
            (s, i) => `<div class="mb-3 p-3 bg-base-200 rounded-lg space-y-1">
              <div class="font-semibold">Slide ${s.index}</div>
              <input data-si="${i}" data-field="title" class="input input-bordered input-xs w-full" value="${escapeHtml(s.title)}" />
              <textarea data-si="${i}" data-field="body" class="textarea textarea-bordered textarea-xs w-full">${escapeHtml(s.body)}</textarea>
            </div>`
          )
          .join("");
      } else {
        activeKind = "doc";
        const doc = await safeInvoke<any>("editor_load_office_doc", { path: activePath });
        const combined = doc.blocks.map((b: any) => b.text).join("\n\n");
        body.innerHTML = `<textarea id="off-doc-text" class="textarea textarea-bordered w-full min-h-72 text-sm">${escapeHtml(combined)}</textarea>`;
      }
      ctx.addRecent(filePath);
    } catch (err) {
      body.innerHTML = `<div class="text-error">${escapeHtml(String(err))}</div>`;
    }
  };

  root.querySelector("#off-open")?.addEventListener("click", async () => {
    const f = await pickFiles(false, [{ name: "Office", extensions: ["docx", "odt", "xlsx", "xls", "ods", "csv", "tsv", "pptx"] }]);
    if (f[0]) await loadOfficeFile(f[0]);
  });

  const initialDoc = ctx.activeFiles[0] ?? "";
  if (initialDoc && /\.(docx|odt|xlsx|xls|ods|csv|tsv|pptx)$/i.test(initialDoc)) {
    void loadOfficeFile(initialDoc);
  }

  root.querySelector("#off-save")?.addEventListener("click", async () => {
    if (!activePath) return;
    if (activeKind === "doc") {
      const dst = await pickSavePath("edited.docx", [{ name: "Word", extensions: ["docx"] }]);
      if (!dst) return;
      const lines = (root.querySelector<HTMLTextAreaElement>("#off-doc-text")!).value.split("\n\n");
      const blocks = lines.map((t) => ({ kind: "paragraph", text: t, rows: [] }));
      await safeInvoke("editor_save_docx", { src: activePath, dst, blocks });
    } else if (activeKind === "sheet") {
      const dst = await pickSavePath("edited.xlsx", [{ name: "Excel", extensions: ["xlsx"] }]);
      if (!dst) return;
      const grid: string[][] = [];
      root.querySelectorAll("#off-grid tr").forEach((tr) => {
        const row: string[] = [];
        tr.querySelectorAll("input").forEach((inp) => row.push((inp as HTMLInputElement).value));
        grid.push(row);
      });
      await safeInvoke("editor_save_sheets", { dst, sheets: [{ name: "Sheet1", rows: grid }] });
    } else if (activeKind === "slide") {
      const dst = await pickSavePath("edited.pptx", [{ name: "PowerPoint", extensions: ["pptx"] }]);
      if (!dst) return;
      const titles = root.querySelectorAll<HTMLInputElement>("[data-field='title']");
      const bodies = root.querySelectorAll<HTMLTextAreaElement>("[data-field='body']");
      const slides = Array.from(titles).map((t, i) => ({
        index: i + 1,
        title: t.value,
        body: bodies[i]?.value ?? "",
        notes: "",
      }));
      await safeInvoke("editor_save_slides", { dst, slides });
    }
  });
}
