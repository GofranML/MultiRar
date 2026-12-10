import { escapeHtml, imageMime, pickFiles, pickSavePath, safeInvoke } from "../bridge";
import { icon } from "../icons";
import { L } from "../i18n";
import { triggerImpactBurst } from "../sakuga";
import type { AppRuntimeContext } from "./home";

export function renderOcrView(root: HTMLElement, mode: "ocr-workspace" | "batch-ocr" | "ocr-history", ctx: AppRuntimeContext): void {
  if (mode === "ocr-history") {
    const items = ctx.historyList().filter((h) => h.category === "ocr");
    root.innerHTML = `
      <div class="bento-card p-5 space-y-3">
        <h1 class="text-xl font-semibold">${L("Riwayat Konversi OCR", "OCR Conversion History")}</h1>
        ${
          items.length === 0
            ? `<p class="text-sm text-muted">${L("Belum ada konversi OCR yang selesai pada sesi ini.", "No OCR document conversions completed in this session yet.")}</p>`
            : `<ul class="space-y-2">${items
                .map(
                  (i) => `<li class="bg-base-100 border border-base-300 rounded-lg p-3 text-xs flex justify-between">
                    <span>${escapeHtml(i.summary)}</span>
                    <span class="font-mono-tech">${escapeHtml(i.path)}</span>
                  </li>`
                )
                .join("")}</ul>`
        }
      </div>
    `;
    return;
  }

  let lastResult: any = null;
  const isBatch = mode === "batch-ocr";

  root.innerHTML = `
    <div class="grid grid-cols-1 lg:grid-cols-12 gap-4">
      <section class="bento-card p-5 lg:col-span-5 space-y-3">
        <div class="flex flex-wrap justify-between items-start gap-2">
          <div class="min-w-0 flex-1">
            <span class="manga-kicker mb-1.5">${icon("scan-text", 12)}${L("Konverter Dokumen", "Document Converter")}</span>
            <h1 class="text-xl font-semibold">${isBatch ? L("Konverter Dokumen OCR Massal", "Batch OCR Document Converter") : L("Konverter OCR (PDF & Gambar ke Word / Excel)", "OCR Converter (PDF & Image to Word / Excel)")}</h1>
            <p class="text-xs text-muted mt-1 leading-snug">${L("Konverter OCR Neural Rust 11-tahap untuk mengekspor PDF pindaian dan gambar ke Word (.docx), Excel (.xlsx), Markdown (.md), HTML, atau TXT. Ingin membaca atau mengedit teks PDF langsung di halaman? Buka di Baca &amp; Edit PDF.", "Dedicated 11-stage Rust Neural OCR converter for exporting scanned PDFs and images to Word (.docx), Excel (.xlsx), Markdown (.md), HTML, or TXT. Want to read a PDF or edit text directly on a PDF page without converting? Open it in PDF Reader &amp; Edit.")}</p>
          </div>
          <button id="ocr-pick" class="ui-btn ui-btn-primary shrink-0">${icon("folder-open", 14)}${isBatch ? L("Pilih File", "Select Files") : L("Pilih Gambar/PDF", "Select Image/PDF")}</button>
        </div>

        <div class="flex flex-wrap gap-3 text-xs">
          <label class="flex items-center gap-1.5"><input id="ocr-deskew" type="checkbox" checked class="checkbox checkbox-xs" /> ${L("Deskew Otomatis", "Auto Deskew")}</label>
          <label class="flex items-center gap-1.5"><input id="ocr-denoise" type="checkbox" checked class="checkbox checkbox-xs" /> ${L("Denoise Median 3x3", "3x3 Median Denoise")}</label>
          <label class="flex items-center gap-1.5"><input id="ocr-tiling" type="checkbox" checked class="checkbox checkbox-xs" /> ${L("Tiling Resolusi Tinggi", "High-Res Tiling")}</label>
        </div>

        <div id="ocr-source-box" class="bg-base-100 border border-base-300 rounded-lg p-3 min-h-60 flex items-center justify-center overflow-auto text-xs text-muted">
          ${L("Pilih file pindaian PNG, JPG, WebP, TIFF, atau PDF untuk dikonversi ke format Word, Excel, atau teks.", "Select a scanned PNG, JPG, WebP, TIFF, or PDF file to convert into editable Word, Excel, or text formats.")}
        </div>

        <div class="flex flex-wrap gap-2">
          <button id="ocr-run" class="ui-btn ui-btn-teal flex-1">${icon("sparkles", 15)}${L("Ekstrak Teks untuk Konversi", "Extract Text for Conversion")}</button>
          <button id="ocr-open-pdf-direct" class="hidden ui-btn ui-btn-secondary">${icon("file-check", 14)}${L("Buka di PDF Reader", "Open in PDF Reader")}</button>
        </div>
      </section>

      <section class="bento-card p-5 lg:col-span-7 space-y-3 flex flex-col">
        <div class="flex flex-wrap justify-between items-center gap-2">
          <div>
            <h2 class="text-base font-semibold">${L("Konten Dokumen Terekstrak &amp; Ekspor", "Extracted Document Content &amp; Export")}</h2>
            <div id="ocr-stats" class="text-xs text-muted">${L("Jalankan ekstraksi, perbaiki teks di bawah bila perlu, lalu ekspor ke Word, Excel, Markdown, atau TXT.", "Run extraction, optionally refine the text below, then export to Word, Excel, Markdown, or TXT.")}</div>
          </div>
          <div class="flex flex-wrap gap-1.5">
            <button class="ui-btn ui-btn-sm ui-btn-primary ocr-exp" data-fmt="docx">Word (.docx)</button>
            <button class="ui-btn ui-btn-sm ui-btn-teal ocr-exp" data-fmt="xlsx">Excel (.xlsx)</button>
            <button class="ui-btn ui-btn-sm ui-btn-secondary ocr-exp" data-fmt="md">Markdown</button>
            <button class="ui-btn ui-btn-sm ui-btn-secondary ocr-exp" data-fmt="html">HTML</button>
            <button class="ui-btn ui-btn-sm ui-btn-secondary ocr-exp" data-fmt="txt">TXT</button>
            <button class="ui-btn ui-btn-sm ui-btn-secondary ocr-exp" data-fmt="pdf">Searchable PDF</button>
          </div>
        </div>

        <textarea id="ocr-text-out" class="textarea textarea-bordered w-full flex-1 min-h-72 font-mono-tech text-xs" placeholder="Recognized text appears here and can be refined before exporting to Word, Excel, or Markdown..."></textarea>
      </section>
    </div>
  `;

  let selectedPaths: string[] = ctx.activeFiles.slice();
  const directPdfBtn = root.querySelector<HTMLButtonElement>("#ocr-open-pdf-direct")!;

  const showSourcePreview = async (path: string) => {
    const box = root.querySelector("#ocr-source-box")!;
    directPdfBtn.classList.toggle("hidden", !path.toLowerCase().endsWith(".pdf"));
    if (/\.(png|jpg|jpeg|webp|bmp|gif)$/i.test(path)) {
      try {
        const b64 = await safeInvoke<string>("read_file_bytes_base64", { path });
        box.innerHTML = `<img src="data:${imageMime(path)};base64,${b64}" alt="OCR source preview" class="max-h-72 object-contain" />`;
        return;
      } catch {
        // fallback text below
      }
    }
    box.innerHTML = `<div class="font-mono-tech break-all">${escapeHtml(path)}</div>`;
  };

  if (selectedPaths[0]) void showSourcePreview(selectedPaths[0]);

  directPdfBtn.addEventListener("click", () => {
    if (selectedPaths[0]) ctx.openFileDirectly(selectedPaths[0]);
  });

  root.querySelector("#ocr-pick")?.addEventListener("click", async () => {
    const f = await pickFiles(isBatch, [{ name: "Documents & Images", extensions: ["png", "jpg", "jpeg", "webp", "tiff", "bmp", "pdf"] }]);
    if (!f.length) return;
    selectedPaths = f;
    ctx.setActiveFiles(f);
    await showSourcePreview(f[0]);
  });

  root.querySelector("#ocr-run")?.addEventListener("click", async (ev) => {
    if (!selectedPaths.length) {
      ctx.showToast("Select at least one image or PDF first.", "warning");
      return;
    }
    const statsEl = root.querySelector("#ocr-stats")!;
    statsEl.innerHTML = `<span class="loading loading-spinner loading-xs mr-1"></span>Running neural text detection & layout reconstruction...`;
    try {
      const enableDeskew = (root.querySelector<HTMLInputElement>("#ocr-deskew")!).checked;
      const enableDenoise = (root.querySelector<HTMLInputElement>("#ocr-denoise")!).checked;
      const enableTiling = (root.querySelector<HTMLInputElement>("#ocr-tiling")!).checked;

      let combinedText = "";
      let totalMs = 0;
      let totalPages = 0;

      for (const p of isBatch ? selectedPaths : [selectedPaths[0]]) {
        const res = await safeInvoke<any>("ocr_run_file", {
          path: p,
          enableDeskew,
          enableDenoise,
          enableTiling,
        });
        lastResult = res;
        totalMs += res.elapsed_ms;
        totalPages += res.pages.length;
        combinedText += (combinedText ? "\n\n---\n\n" : "") + res.full_text;
        ctx.pushHistory({
          category: "ocr",
          summary: `OCR converted ${res.pages.length} page(s) in ${res.elapsed_ms} ms`,
          path: p,
          status: "ok",
        });
      }

      (root.querySelector<HTMLTextAreaElement>("#ocr-text-out")!).value = combinedText;
      const meanConf = lastResult?.pages?.[0]?.mean_confidence ?? 0;
      statsEl.textContent = `Pages: ${totalPages} | Confidence: ${(meanConf * 100).toFixed(1)}% | Time: ${totalMs} ms | Backend: ${lastResult?.inference_backend ?? "RTen"}`;
      const me = ev as MouseEvent;
      triggerImpactBurst(me.clientX || window.innerWidth * 0.5, me.clientY || window.innerHeight * 0.4, "emerald", "解析完了 · OCR READY!");
    } catch (e) {
      statsEl.innerHTML = `<span class="text-error">${escapeHtml(String(e))}</span>`;
    }
  });

  root.querySelectorAll<HTMLElement>(".ocr-exp").forEach((btn) => {
    btn.addEventListener("click", async (ev) => {
      if (!lastResult) {
        ctx.showToast("Run OCR extraction first before exporting.", "warning");
        return;
      }
      const fmt = btn.dataset.fmt!;
      lastResult.full_text = (root.querySelector<HTMLTextAreaElement>("#ocr-text-out")!).value;
      const dst = await pickSavePath(`ocr_output.${fmt}`, [{ name: fmt.toUpperCase(), extensions: [fmt] }]);
      if (!dst) return;
      await safeInvoke("ocr_export", { result: lastResult, dst, format: fmt });
      const me = ev as MouseEvent;
      triggerImpactBurst(me.clientX || window.innerWidth * 0.6, me.clientY || window.innerHeight * 0.35, "emerald", `変換完了 · ${fmt.toUpperCase()}!`);
      ctx.showToast(`Exported OCR result to ${dst}`, "success");
    });
  });
}
