import { baseName, escapeHtml, formatBytes, pickDirectory, pickFiles, safeInvoke } from "../bridge";
import { icon } from "../icons";
import { animateNumber } from "../motion";
import { animateScrambleText, animateVaultCrest, renderSpeedLinesSvg } from "../sakuga";
import { L } from "../i18n";
import { renderThemeBrandMark, renderThemeGfnEmblem, type ThemeId } from "../themes";
import type { FileInspection, HistoryRecord, NavId, SystemTelemetry } from "../types";

export interface AppRuntimeContext {
  navigate: (id: NavId) => void;
  openFileDirectly: (path: string) => void;
  pushHistory: (rec: Omit<HistoryRecord, "id" | "timestamp">) => void;
  addRecent: (path: string) => void;
  toggleFavorite: (path: string) => void;
  favorites: () => string[];
  recentFiles: () => string[];
  historyList: () => HistoryRecord[];
  activeFiles: string[];
  setActiveFiles: (paths: string[]) => void;
  telemetry: () => SystemTelemetry | null;
  theme: () => ThemeId;
  setTheme: (t: ThemeId) => void;
  language?: () => string;
  setLanguage?: (lang: "id" | "en" | "ms" | "ja" | "zh-CN" | "ko" | "ar") => void;
  showToast: (msg: string, kind?: "info" | "success" | "warning" | "error") => void;
}

function tile(nav: string, tone: string, ic: Parameters<typeof icon>[0], title: string, sub: string): string {
  return `<button class="action-tile dash-go" data-nav="${nav}">
    <span class="tile-badge ${tone}">${icon(ic, 18)}</span>
    <span class="space-y-1"><span class="tile-title block">${title}</span><span class="tile-sub block">${sub}</span></span>
  </button>`;
}

export function renderDashboard(root: HTMLElement, ctx: AppRuntimeContext): void {
  const telem = ctx.telemetry();
  const recent = ctx.recentFiles();
  const hist = ctx.historyList();
  const active = ctx.activeFiles;
  const cpu = telem ? telem.global_cpu_percent : 0;

  root.innerHTML = `
    <div class="grid grid-cols-1 lg:grid-cols-12 gap-4">
      <section class="bento-card p-5 lg:col-span-8 flex flex-col gap-4">
        <div class="flex flex-wrap items-start justify-between gap-3">
          <div class="flex items-start gap-3.5 min-w-0 flex-1 basis-64">
            <div class="hidden sm:flex items-center gap-1.5 shrink-0">${renderThemeBrandMark("sable", 52)}${renderThemeGfnEmblem("sable", 26)}</div>
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-2 mb-1">
                <span class="manga-kicker">${icon("sparkles", 12)}SABLE Studio UI</span>
                <span class="comic-badge font-mono-tech" id="dash-pqc-badge">NIST FIPS 203/204</span>
              </div>
              <h1 class="text-xl font-semibold">${L("Ruang Kerja Utama", "Command Workspace")}</h1>
              <p class="text-[13px] text-muted mt-0.5 leading-snug">${L("Klik ganda file PDF, arsip, atau dokumen untuk langsung membukanya. Kemas brankas .gfn terenkripsi Post-Quantum, edit PDF langsung, atau jalankan OCR secara offline.", "Double-click any PDF, archive, or document to open directly. Pack compact Post-Quantum .gfn vaults, edit PDFs in-place, or convert scans offline.")}</p>
            </div>
          </div>
          <div class="flex items-center gap-2 shrink-0">
            <button id="dash-pick-files" class="ui-btn ui-btn-primary">${icon("file-plus", 16)}${L("Tambah File", "Add Files")}</button>
            <button id="dash-pick-dir" class="ui-btn ui-btn-secondary">${icon("folder-open", 16)}${L("Tambah Folder", "Add Folder")}</button>
            ${active.length ? `<button id="dash-clear-files" class="ui-btn ui-btn-ghost">${icon("trash", 16)}${L("Bersihkan", "Clear")}</button>` : ""}
          </div>
        </div>

        <div id="dash-dropzone" class="dropzone relative overflow-hidden p-5" data-active="false">
          ${renderSpeedLinesSvg()}
          <div class="relative z-10">
            ${
              active.length === 0
                ? `<div class="flex flex-col items-center gap-2 py-3 text-center">
                     ${icon("cloud-upload", 40, "drop-reticle")}
                     <p class="font-medium text-[15px]">${L("Seret & lepas file atau folder ke sini", "Drop files or folders here")}</p>
                     <p class="text-xs text-muted">${L("Lepaskan 1 file .pdf untuk membuka PDF Reader langsung, atau tambah file (Ctrl+O).", "Drop a single .pdf to open PDF Reader immediately, or add files (Ctrl+O).")}</p>
                   </div>`
                : `<div class="space-y-1.5 max-h-48 overflow-y-auto studio-scroll">
                     ${active
                       .map(
                         (p) => `<div class="file-row cursor-pointer" data-open-path="${escapeHtml(p)}" title="Double-click to open directly">
                           <span class="text-muted">${icon(p.toLowerCase().endsWith(".pdf") ? "file-check" : "file-text", 16)}</span>
                           <span class="min-w-0 flex-1">
                             <span class="block text-[13px] font-medium truncate">${escapeHtml(baseName(p))}</span>
                             <span class="block text-[11px] text-muted font-mono-tech truncate">${escapeHtml(p)}</span>
                           </span>
                           <button class="ui-btn ui-btn-sm ui-btn-primary dash-open-one" data-path="${escapeHtml(p)}">${icon("external-link", 13)}Open</button>
                           <button class="ui-btn ui-btn-sm ui-btn-ghost dash-inspect-one" data-path="${escapeHtml(p)}">${icon("search", 14)}Inspect</button>
                           <button class="ui-btn ui-btn-sm ui-btn-ghost icon-btn dash-remove-one" data-path="${escapeHtml(p)}" aria-label="Remove ${escapeHtml(baseName(p))}">${icon("x", 14)}</button>
                         </div>`
                       )
                       .join("")}
                   </div>`
            }
          </div>
        </div>

        <div class="grid grid-cols-2 sm:grid-cols-3 xl:grid-cols-5 gap-2.5">
          ${tile("gfn-archive", "tile-teal", "shield-check", L("Brankas GFN", "GFN Vault"), "NIST PQC + Dual-AEAD")}
          ${tile("view-pdf", "tile-rose", "file-check", "PDF Studio", L("Baca &amp; Edit Instan", "Instant Read &amp; Edit"))}
          ${tile("compress", "tile-blue", "archive", L("Kompres", "Compress"), "ZIP · 7Z · Zstd")}
          ${tile("converter", "tile-indigo", "arrow-left-right", L("Konversi", "Convert"), L("45+ format", "45+ formats"))}
          ${tile("ocr-workspace", "tile-amber", "scan-text", L("Konverter OCR", "OCR Converter"), L("PDF/Gbr ke Word/XLSX", "PDF/Img to Word/XLSX"))}
        </div>
      </section>

      <section class="bento-card p-5 lg:col-span-4 flex flex-col gap-4">
        <div class="flex items-start gap-3">
          <span class="tile-badge tile-blue w-9 h-9 rounded-[10px] grid place-items-center text-white shrink-0">${icon("cpu", 18)}</span>
          <div class="min-w-0">
            <h2 class="text-[15px] font-semibold">${L("Sistem &amp; Inti Kuantum", "Runtime &amp; Quantum Core")}</h2>
            <p class="text-xs text-muted truncate">${telem ? escapeHtml(telem.cpu_brand) : L("Menunggu telemetri perangkat...", "Waiting for host telemetry...")}</p>
          </div>
        </div>
        <div class="grid grid-cols-2 gap-2.5">
          <div class="bg-base-100 p-3 rounded-[10px] border border-base-300/70">
            <div class="text-[11.5px] text-muted">${L("Beban CPU", "CPU load")}</div>
            <div id="m-cpu" class="font-semibold text-lg tabular-nums">${cpu.toFixed(1)}%</div>
            <div class="meter mt-2"><span style="width:${Math.min(100, cpu)}%"></span></div>
          </div>
          <div class="bg-base-100 p-3 rounded-[10px] border border-base-300/70">
            <div class="text-[11.5px] text-muted">${L("Memori Aplikasi", "App memory")}</div>
            <div class="font-semibold text-lg tabular-nums">${telem ? formatBytes(telem.process_ram_bytes) : "0 B"}</div>
          </div>
          <div class="bg-base-100 p-3 rounded-[10px] border border-base-300/70">
            <div class="text-[11.5px] text-muted">${L("Thread CPU", "Threads")}</div>
            <div class="font-semibold text-lg tabular-nums">${telem ? telem.logical_cores : "-"}</div>
          </div>
          <div class="bg-base-100 p-3 rounded-[10px] border border-base-300/70">
            <div class="text-[11.5px] text-muted">${L("Operasi Sesi", "Session ops")}</div>
            <div class="font-semibold text-lg tabular-nums">${hist.length}</div>
          </div>
        </div>
        <div class="grid grid-cols-2 gap-2 mt-auto">
          <button class="ui-btn ui-btn-secondary dash-go" data-nav="settings-security">${icon("lock", 15)}${L("Pusat PQC", "PQC Center")}</button>
          <button class="ui-btn ui-btn-secondary dash-go" data-nav="settings-performance">${icon("sliders", 15)}${L("Performa", "Performance")}</button>
        </div>
      </section>

      <section class="bento-card p-5 lg:col-span-6 flex flex-col gap-3">
        <div class="flex items-center justify-between gap-2">
          <h2 class="text-[15px] font-semibold">${L("Inspektor Signature &amp; Kontainer", "Signature &amp; Container Inspector")}</h2>
          <button id="dash-pick-inspect" class="ui-btn ui-btn-sm ui-btn-secondary">${icon("search", 14)}${L("Periksa File…", "Inspect File…")}</button>
        </div>
        <div id="dash-inspect-result" class="text-[13px] text-muted bg-base-100 p-4 rounded-[10px] border border-base-300/70 leading-snug">
          ${L("Pilih file untuk memverifikasi magic bytes asli, tipe MIME, subtipe kontainer, dan kecocokan ekstensi file.", "Select a file to verify its true magic bytes, MIME type, container subtype, and whether the extension matches.")}
        </div>
      </section>

      <section class="bento-card p-5 lg:col-span-6 flex flex-col gap-3">
        <div class="flex items-center justify-between gap-2">
          <h2 class="text-[15px] font-semibold">${L("File Terbaru", "Recent Files")} <span class="text-muted font-normal">(${recent.length})</span></h2>
          <button class="ui-btn ui-btn-sm ui-btn-ghost dash-go" data-nav="history">${icon("activity", 14)}${L("Lihat Riwayat", "View History")}</button>
        </div>
        ${
          recent.length === 0
            ? `<div class="text-[13px] text-muted bg-base-100 p-4 rounded-[10px] border border-base-300/70 leading-snug">
                 ${L("Belum ada file yang dibuka pada sesi ini. Klik ganda item di sini untuk membukanya langsung.", "No files opened in this session yet. Double-click any item here to open directly in its native viewer.")}
               </div>`
            : `<ul class="space-y-1.5 max-h-48 overflow-y-auto studio-scroll">
                 ${recent
                   .slice(0, 6)
                   .map(
                     (r) => `<li class="file-row cursor-pointer" data-open-path="${escapeHtml(r)}" title="Double-click to open directly">
                       <span class="min-w-0 flex-1">
                         <span class="block text-[13px] font-medium truncate">${escapeHtml(baseName(r))}</span>
                         <span class="block text-[11px] text-muted font-mono-tech truncate">${escapeHtml(r)}</span>
                       </span>
                       <button class="ui-btn ui-btn-sm ui-btn-primary dash-open-one" data-path="${escapeHtml(r)}">${icon("external-link", 13)}Open</button>
                       <button class="ui-btn ui-btn-sm ui-btn-ghost dash-fav" data-path="${escapeHtml(r)}">${icon("star", 14)}</button>
                       <button class="ui-btn ui-btn-sm ui-btn-ghost dash-inspect-one" data-path="${escapeHtml(r)}">${icon("search", 14)}</button>
                     </li>`
                   )
                   .join("")}
               </ul>`
        }
      </section>
    </div>
  `;

  const cpuEl = root.querySelector<HTMLElement>("#m-cpu");
  if (cpuEl) animateNumber(cpuEl, cpu, (n) => `${n.toFixed(1)}%`);
  animateScrambleText(root.querySelector<HTMLElement>("#dash-pqc-badge"), "NIST FIPS 203/204");
  animateVaultCrest(root);

  root.querySelectorAll<HTMLElement>("[data-open-path]").forEach((row) => {
    row.addEventListener("dblclick", () => {
      const p = row.dataset.openPath;
      if (p) ctx.openFileDirectly(p);
    });
  });

  root.querySelectorAll<HTMLElement>(".dash-open-one").forEach((el) => {
    el.addEventListener("click", (ev) => {
      ev.stopPropagation();
      if (el.dataset.path) ctx.openFileDirectly(el.dataset.path);
    });
  });

  root.querySelector("#dash-pick-files")?.addEventListener("click", async () => {
    const picked = await pickFiles(true);
    if (picked.length) {
      picked.forEach((p) => ctx.addRecent(p));
      ctx.setActiveFiles([...ctx.activeFiles, ...picked]);
      renderDashboard(root, ctx);
    }
  });

  root.querySelector("#dash-pick-dir")?.addEventListener("click", async () => {
    const dir = await pickDirectory();
    if (dir) {
      ctx.addRecent(dir);
      ctx.setActiveFiles([...ctx.activeFiles, dir]);
      renderDashboard(root, ctx);
    }
  });

  root.querySelector("#dash-clear-files")?.addEventListener("click", () => {
    ctx.setActiveFiles([]);
    renderDashboard(root, ctx);
  });

  root.querySelectorAll<HTMLElement>(".dash-remove-one").forEach((el) => {
    el.addEventListener("click", (ev) => {
      ev.stopPropagation();
      ctx.setActiveFiles(ctx.activeFiles.filter((p) => p !== el.dataset.path));
      renderDashboard(root, ctx);
    });
  });

  root.querySelectorAll<HTMLElement>(".dash-go").forEach((el) => {
    el.addEventListener("click", () => {
      const target = el.dataset.nav as NavId;
      if (target) ctx.navigate(target);
    });
  });

  root.querySelectorAll<HTMLElement>(".dash-fav").forEach((el) => {
    el.addEventListener("click", (ev) => {
      ev.stopPropagation();
      const p = el.dataset.path;
      if (p) {
        ctx.toggleFavorite(p);
        ctx.showToast("Updated Favorites list.", "success");
      }
    });
  });

  const runInspect = async (path: string) => {
    const box = root.querySelector("#dash-inspect-result");
    if (!box) return;
    box.innerHTML = `<span class="loading loading-spinner loading-xs mr-2"></span>Inspecting magic bytes...`;
    try {
      const insp = await safeInvoke<FileInspection>("detect_file", { path });
      box.innerHTML = `
        <div class="space-y-2 text-base-content">
          ${
            insp.extension_mismatch
              ? `<div class="alert alert-warning text-xs py-2"><span>${escapeHtml(insp.mismatch_warning ?? "Extension mismatch detected")}</span></div>`
              : ""
          }
          <div class="flex flex-wrap justify-between gap-2">
            <span class="font-semibold">${escapeHtml(insp.detected_format_name)} (${escapeHtml(insp.detected_format_id.toUpperCase())})</span>
            <span class="badge badge-sm">${escapeHtml(insp.mime)}</span>
          </div>
          <div class="text-xs font-mono-tech text-muted">Magic: ${escapeHtml(insp.magic_hex_preview)}</div>
          <div class="text-xs flex flex-wrap gap-3 text-muted">
            <span>Size: ${formatBytes(insp.size_bytes)}</span>
            <span>Risk: ${escapeHtml(insp.parser_risk)}</span>
            ${insp.container_type ? `<span>Container: ${escapeHtml(insp.container_type)}</span>` : ""}
            ${insp.codec_or_subtype ? `<span>Subtype: ${escapeHtml(insp.codec_or_subtype)}</span>` : ""}
          </div>
        </div>
      `;
    } catch (err) {
      box.innerHTML = `<div class="text-error text-xs">${escapeHtml(String(err))}</div>`;
    }
  };

  root.querySelector("#dash-pick-inspect")?.addEventListener("click", async () => {
    const picked = await pickFiles(false);
    if (picked[0]) {
      ctx.addRecent(picked[0]);
      await runInspect(picked[0]);
    }
  });

  root.querySelectorAll<HTMLElement>(".dash-inspect-one").forEach((el) => {
    el.addEventListener("click", (ev) => {
      ev.stopPropagation();
      if (el.dataset.path) void runInspect(el.dataset.path);
    });
  });
}

export function renderRecentOrFavorites(root: HTMLElement, mode: "recent" | "favorites" | "history", ctx: AppRuntimeContext): void {
  if (mode === "history") {
    const items = ctx.historyList();
    root.innerHTML = `
      <div class="bento-card p-5 space-y-4">
        <div class="flex items-center justify-between gap-2">
          <h1 class="text-xl font-semibold">Processing History</h1>
          <span class="text-xs text-muted">Double-click any row to open target directly</span>
        </div>
        ${
          items.length === 0
            ? `<p class="text-[13px] text-muted">No operations recorded in this session yet. Compress, extract, convert, or OCR a file to log real results here.</p>`
            : `<div class="overflow-x-auto studio-scroll">
                 <table class="table table-sm">
                   <thead><tr><th>Time</th><th>Category</th><th>Operation</th><th>Target</th><th>Status</th><th></th></tr></thead>
                   <tbody>
                     ${items
                       .map(
                         (i) => `<tr class="cursor-pointer hover" data-open-path="${escapeHtml(i.path)}" title="Double-click to open">
                           <td class="font-mono-tech text-xs tabular-nums">${escapeHtml(i.timestamp)}</td>
                           <td><span class="badge badge-sm">${escapeHtml(i.category)}</span></td>
                           <td class="text-xs">${escapeHtml(i.summary)}</td>
                           <td class="font-mono-tech text-xs truncate max-w-xs">${escapeHtml(i.path)}</td>
                           <td><span class="badge badge-xs ${i.status === "ok" ? "badge-success" : "badge-error"}">${i.status}</span></td>
                           <td><button class="ui-btn ui-btn-sm ui-btn-ghost hist-open" data-path="${escapeHtml(i.path)}">${icon("external-link", 13)}Open</button></td>
                         </tr>`
                       )
                       .join("")}
                   </tbody>
                 </table>
               </div>`
        }
      </div>
    `;
    root.querySelectorAll<HTMLElement>("[data-open-path]").forEach((row) => {
      row.addEventListener("dblclick", () => {
        if (row.dataset.openPath) ctx.openFileDirectly(row.dataset.openPath);
      });
    });
    root.querySelectorAll<HTMLElement>(".hist-open").forEach((b) => {
      b.addEventListener("click", (ev) => {
        ev.stopPropagation();
        if (b.dataset.path) ctx.openFileDirectly(b.dataset.path);
      });
    });
    return;
  }

  const list = mode === "recent" ? ctx.recentFiles() : ctx.favorites();
  root.innerHTML = `
    <div class="bento-card p-5 space-y-4">
      <div class="flex items-center justify-between gap-2">
        <h1 class="text-xl font-semibold">${mode === "recent" ? "Recent Files" : "Favorite Files"}</h1>
        <span class="text-xs text-muted">Double-click any file to open directly</span>
      </div>
      ${
        list.length === 0
          ? `<p class="text-[13px] text-muted">${mode === "recent" ? "No recent files yet. Add or open a file from the Dashboard or any workspace." : "No favorites pinned yet. Click Star beside any recent file."}</p>`
          : `<ul class="space-y-2">
               ${list
                 .map(
                   (p) => `<li class="file-row cursor-pointer" data-open-path="${escapeHtml(p)}" title="Double-click to open directly">
                     <span class="min-w-0 flex-1">
                       <span class="block text-[13px] font-medium truncate">${escapeHtml(baseName(p))}</span>
                       <span class="block text-[11px] text-muted font-mono-tech truncate">${escapeHtml(p)}</span>
                     </span>
                     <button class="ui-btn ui-btn-sm ui-btn-primary rf-open" data-path="${escapeHtml(p)}">${icon("external-link", 14)}Open</button>
                     <button class="ui-btn ui-btn-sm ui-btn-secondary rf-queue" data-path="${escapeHtml(p)}">${icon("plus", 14)}Queue</button>
                     <button class="ui-btn ui-btn-sm ui-btn-ghost rf-star" data-path="${escapeHtml(p)}">${icon("star", 14)}</button>
                   </li>`
                 )
                 .join("")}
             </ul>`
      }
    </div>
  `;

  root.querySelectorAll<HTMLElement>("[data-open-path]").forEach((row) => {
    row.addEventListener("dblclick", () => {
      if (row.dataset.openPath) ctx.openFileDirectly(row.dataset.openPath);
    });
  });
  root.querySelectorAll<HTMLElement>(".rf-open").forEach((b) => {
    b.addEventListener("click", (ev) => {
      ev.stopPropagation();
      if (b.dataset.path) ctx.openFileDirectly(b.dataset.path);
    });
  });
  root.querySelectorAll<HTMLElement>(".rf-queue").forEach((b) => {
    b.addEventListener("click", (ev) => {
      ev.stopPropagation();
      const p = b.dataset.path!;
      ctx.setActiveFiles([...ctx.activeFiles.filter((x) => x !== p), p]);
      ctx.showToast(`Queued ${baseName(p)}.`, "success");
    });
  });
  root.querySelectorAll<HTMLElement>(".rf-star").forEach((b) => {
    b.addEventListener("click", (ev) => {
      ev.stopPropagation();
      ctx.toggleFavorite(b.dataset.path!);
      renderRecentOrFavorites(root, mode, ctx);
    });
  });
}
