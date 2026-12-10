import { escapeHtml, formatBytes, pickDirectory, pickFiles, pickSavePath, safeInvoke } from "../bridge";
import { L } from "../i18n";
import type { FileInspection } from "../types";
import type { AppRuntimeContext } from "./home";

interface Capability {
  source_format: string;
  target_format: string;
  lossless: boolean;
  metadata_preserved: boolean;
  limitation_note: string | null;
}

export function renderConverterView(root: HTMLElement, mode: "converter" | "batch-converter" | "conversion-history", ctx: AppRuntimeContext): void {
  if (mode === "conversion-history") {
    const items = ctx.historyList().filter((h) => h.category === "conversion");
    root.innerHTML = `
      <div class="bento-card p-5 space-y-3">
        <h1 class="text-xl font-semibold">${L("Riwayat Konversi", "Conversion History")}</h1>
        ${
          items.length === 0
            ? `<p class="text-sm text-muted">${L("Belum ada konversi file yang selesai pada sesi ini.", "No file conversions completed in this session yet.")}</p>`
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

  const isBatch = mode === "batch-converter";
  const initial = ctx.activeFiles[0] ?? "";

  root.innerHTML = `
    <div class="grid grid-cols-1 lg:grid-cols-12 gap-4">
      <section class="bento-card p-5 lg:col-span-7 space-y-4">
        <div class="flex items-center justify-between">
          <div>
            <h1 class="text-xl font-semibold">${isBatch ? L("Konverter Massal & Folder", "Batch & Folder Converter") : L("Konverter File Universal", "Universal File Converter")}</h1>
            <p class="text-xs text-muted">${L("Deteksi signature otomatis dan serialisasi encoder asli untuk dokumen, spreadsheet, gambar, audio, arsip, data, mesh 3D, font, dan sertifikat.", "Signature-detected input decoding and real encoder serialization across documents, spreadsheets, images, audio, archives, data, 3D meshes, fonts, and certificates.")}</p>
          </div>
          <button id="conv-pick" class="ui-btn ui-btn-primary">${isBatch ? L("Pilih File", "Select Files") : L("Pilih File", "Select File")}</button>
        </div>

        <div id="conv-inputs" class="bg-base-100 border border-base-300 rounded-lg p-3 text-xs font-mono-tech max-h-28 overflow-y-auto">
          ${initial ? escapeHtml(isBatch ? ctx.activeFiles.join("\n") : initial) : L("Belum ada file dipilih.", "No file selected.")}
        </div>

        <div id="conv-detect-banner" class="hidden"></div>

        <div class="grid grid-cols-1 sm:grid-cols-3 gap-3 text-sm">
          <label class="form-control">
            <span class="label-text text-xs font-medium mb-1">${L("Format Tujuan", "Target Format")}</span>
            <select id="conv-target" class="select select-bordered select-sm w-full">
              <option value="png">PNG</option>
              <option value="jpg">JPG</option>
              <option value="webp">WebP</option>
              <option value="pdf">PDF</option>
              <option value="docx">DOCX</option>
              <option value="txt">TXT</option>
              <option value="md">Markdown</option>
              <option value="html">HTML</option>
              <option value="xlsx">XLSX</option>
              <option value="csv">CSV</option>
              <option value="json">JSON</option>
              <option value="yaml">YAML</option>
              <option value="toml">TOML</option>
              <option value="wav">WAV</option>
              <option value="gfn">GFN</option>
              <option value="zip">ZIP</option>
              <option value="stl">STL</option>
              <option value="obj">OBJ</option>
              <option value="woff">WOFF</option>
              <option value="der">DER</option>
              <option value="pem">PEM</option>
            </select>
          </label>
          <label class="form-control">
            <span class="label-text text-xs font-medium mb-1">${L("Kualitas Gambar (10-100)", "Image Quality (10-100)")}</span>
            <input id="conv-quality" type="number" min="10" max="100" value="90" class="input input-bordered input-sm w-full" />
          </label>
          <label class="flex items-center gap-2 pt-5 text-xs">
            <input id="conv-meta" type="checkbox" checked class="checkbox checkbox-xs" /> ${L("Pertahankan Metadata EXIF/ICC", "Preserve EXIF/ICC Metadata")}
          </label>
        </div>

        <div id="conv-cap-note" class="text-xs text-muted"></div>

        <button id="conv-run" class="ui-btn ui-btn-teal">${isBatch ? L("Konversi Semua ke Folder", "Convert All to Folder") : L("Konversi File", "Convert File")}</button>
      </section>

      <section class="bento-card p-5 lg:col-span-5 space-y-3">
        <h2 class="text-base font-semibold">${L("Hasil Konversi &amp; Kompatibilitas", "Conversion Result &amp; Compatibility")}</h2>
        <div id="conv-result" class="bg-base-100 border border-base-300 rounded-lg p-4 text-xs space-y-1.5">
          ${L("Pilih file input untuk melihat format output lossless/lossy yang didukung.", "Select an input file to inspect valid lossless/lossy output formats.")}
        </div>
      </section>
    </div>
  `;

  let currentCaps: Capability[] = [];

  const refreshCaps = async (path: string) => {
    try {
      const insp = await safeInvoke<FileInspection>("detect_file", { path });
      const banner = root.querySelector("#conv-detect-banner")!;
      banner.classList.remove("hidden");
      banner.innerHTML = insp.extension_mismatch
        ? `<div class="alert alert-warning py-2 text-xs"><span>${escapeHtml(insp.mismatch_warning ?? "Extension mismatch")}</span></div>`
        : `<div class="text-xs text-muted">Detected: <strong>${escapeHtml(insp.detected_format_name)}</strong> (${escapeHtml(insp.mime)})</div>`;

      currentCaps = await safeInvoke<Capability[]>("get_conversion_targets", { sourceFormat: insp.detected_format_id });
      if (currentCaps.length) {
        const sel = root.querySelector<HTMLSelectElement>("#conv-target")!;
        sel.innerHTML = currentCaps
          .map((c) => `<option value="${escapeHtml(c.target_format)}">${escapeHtml(c.target_format.toUpperCase())} (${c.lossless ? "Lossless" : "Lossy"})</option>`)
          .join("");
        updateCapNote();
      }
    } catch {
      // Ignore in browser preview
    }
  };

  const updateCapNote = () => {
    const tgt = (root.querySelector<HTMLSelectElement>("#conv-target")!).value;
    const cap = currentCaps.find((c) => c.target_format === tgt);
    const noteEl = root.querySelector("#conv-cap-note")!;
    if (cap) {
      noteEl.textContent = `${cap.lossless ? "Lossless path." : "Lossy encoding."} ${cap.limitation_note ?? ""}`;
    } else {
      noteEl.textContent = "";
    }
  };

  root.querySelector("#conv-target")?.addEventListener("change", updateCapNote);

  if (initial) void refreshCaps(initial);

  root.querySelector("#conv-pick")?.addEventListener("click", async () => {
    const picked = await pickFiles(isBatch);
    if (!picked.length) return;
    ctx.setActiveFiles(picked);
    picked.forEach((p) => ctx.addRecent(p));
    (root.querySelector("#conv-inputs")!).textContent = isBatch ? picked.join("\n") : picked[0];
    await refreshCaps(picked[0]);
  });

  root.querySelector("#conv-run")?.addEventListener("click", async () => {
    const resBox = root.querySelector("#conv-result")!;
    const files = ctx.activeFiles;
    if (!files.length) {
      resBox.innerHTML = `<span class="text-warning">Select at least one source file.</span>`;
      return;
    }
    const tgt = (root.querySelector<HTMLSelectElement>("#conv-target")!).value;
    const options = {
      target_format: tgt,
      quality: Number((root.querySelector<HTMLInputElement>("#conv-quality")!).value || "90"),
      preserve_metadata: (root.querySelector<HTMLInputElement>("#conv-meta")!).checked,
      trim_start_sec: null,
      trim_end_sec: null,
    };

    resBox.innerHTML = `<span class="loading loading-spinner loading-xs mr-2"></span>Converting...`;
    try {
      if (isBatch) {
        const outDir = await pickDirectory();
        if (!outDir) return;
        const results = await safeInvoke<any[]>("convert_batch_files", { sources: files, outputDir: outDir, options });
        ctx.pushHistory({ category: "conversion", summary: `Batch converted ${results.length} files to .${tgt}`, path: outDir, status: "ok" });
        resBox.innerHTML = `<div class="text-success font-semibold">Converted ${results.length} files to .${escapeHtml(tgt)}.</div>`;
      } else {
        const dst = await pickSavePath(`output.${tgt}`, [{ name: tgt.toUpperCase(), extensions: [tgt] }]);
        if (!dst) return;
        const r = await safeInvoke<any>("convert_single_file", { sourcePath: files[0], outputPath: dst, options });
        ctx.addRecent(dst);
        ctx.pushHistory({ category: "conversion", summary: `${r.detected_source_format} -> ${r.target_format} (${r.elapsed_ms} ms)`, path: dst, status: "ok" });
        resBox.innerHTML = `
          <div class="text-success font-semibold">Conversion Complete</div>
          <div>${escapeHtml(r.detected_source_format.toUpperCase())} to ${escapeHtml(r.target_format.toUpperCase())} (${r.lossless ? "Lossless" : "Lossy"})</div>
          <div>Size: ${formatBytes(r.input_bytes)} -> ${formatBytes(r.output_bytes)} in ${r.elapsed_ms} ms</div>
          ${r.limitation_note ? `<div class="text-warning">${escapeHtml(r.limitation_note)}</div>` : ""}
          <div class="font-mono-tech break-all">${escapeHtml(r.output_path)}</div>
        `;
      }
    } catch (e) {
      resBox.innerHTML = `<div class="text-error">${escapeHtml(String(e))}</div>`;
    }
  });
}
