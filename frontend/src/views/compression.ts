import { baseName, escapeHtml, formatBytes, pickDirectory, pickFiles, pickSavePath, safeInvoke } from "../bridge";
import { icon } from "../icons";
import { animateVaultCrest, renderVaultCrestSvg, triggerImpactBurst } from "../sakuga";
import { bindModeTabs, modeTabs, type ModeTab } from "../ui";
import type { NavId } from "../types";
import type { AppRuntimeContext } from "./home";

interface PreAnalysis {
  total_files: number;
  total_bytes: number;
  entropy_bpb: number;
  already_compressed_bytes: number;
  compressible_bytes: number;
  recommended_algorithm: string;
  recommended_solid: boolean;
  estimated_output_bytes: number;
  notes: string[];
}

interface CompressionStats {
  original_bytes: number;
  compressed_bytes: number;
  ratio_percent: number;
  space_saved_percent: number;
  elapsed_ms: number;
  peak_ram_bytes: number;
  deduplicated_chunks: number;
  deduplicated_bytes: number;
  dictionary_bytes: number;
  output_paths: string[];
}

interface GfnManifest {
  archive_uuid: string;
  created_utc: string;
  solid: boolean;
  deduplicated: boolean;
  entries: { relative_path: string; is_dir: boolean; size_bytes: number; blake3_hex: string }[];
  chunks: { chunk_index: number; stored_len: number; uncompressed_len: number }[];
}

interface PqcKeyPairExport {
  public_key_pem: string;
  private_key_pem: string;
  fingerprint_blake3: string;
  kem_algorithm: string;
  dsa_algorithm: string;
  nist_security_category: number;
}

interface GfnVerifyReport {
  valid: bool;
  version: number;
  encrypted: boolean;
  cipher: string;
  entry_count: number;
  chunk_count: number;
  total_uncompressed_bytes: number;
  nist_pqc_verified: boolean;
  external_pqc_key_required: boolean;
  pqc_suite: string;
  merkle_root_hex: string | null;
  metadata_verified: boolean;
  diagnostics: string[];
}

type bool = boolean;

const COMPRESSION_TABS: ModeTab[] = [
  { id: "compress", label: "Compress" },
  { id: "gfn-archive", label: "GFN Vault (.gfn)" },
  { id: "extract", label: "Extract & Verify" },
  { id: "archive-manager", label: "Archive Explorer" },
];

export function renderCompressionView(root: HTMLElement, mode: "compress" | "extract" | "gfn-archive" | "archive-manager", ctx: AppRuntimeContext): void {
  renderCompressionBody(root, mode, ctx);
  root.insertAdjacentHTML("afterbegin", modeTabs(COMPRESSION_TABS, mode as NavId));
  bindModeTabs(root, ctx);
  animateVaultCrest(root);
}

function renderCompressionBody(root: HTMLElement, mode: "compress" | "extract" | "gfn-archive" | "archive-manager", ctx: AppRuntimeContext): void {
  if (mode === "extract") {
    renderExtractPanel(root, ctx);
    return;
  }
  if (mode === "archive-manager") {
    renderArchiveManager(root, ctx);
    return;
  }

  const isGfnFocus = mode === "gfn-archive";
  const inputs = ctx.activeFiles;
  let externalPubPem = "";
  let externalPubLabel = "";

  root.innerHTML = `
    <div class="grid grid-cols-1 lg:grid-cols-12 gap-4">
      <section class="bento-card p-5 lg:col-span-7 space-y-4">
        <div class="flex flex-wrap items-start justify-between gap-3">
          <div class="flex items-start gap-3 min-w-0 flex-1 basis-60">
            ${isGfnFocus ? `<div class="text-primary hidden sm:block">${renderVaultCrestSvg(50)}</div>` : ""}
            <div class="min-w-0">
              <div class="flex flex-wrap items-center gap-1.5 mb-1">
                <span class="manga-kicker">${icon("shield-check", 12)}GFN v2 Quantum Vault</span>
                <span class="comic-badge font-mono-tech">FIPS 203 + 204</span>
              </div>
              <h1 class="text-xl font-semibold">${isGfnFocus ? "GFN Post-Quantum Vault Builder (.gfn)" : "Compact Compression Engine"}</h1>
              <p class="text-xs text-muted mt-0.5">Solid 4 MiB Zstd L9 + x86 BCJ filter + compact binary manifest + zero-corruption NTFS metadata + NIST ML-KEM-1024 &amp; ML-DSA-87.</p>
            </div>
          </div>
          <div class="flex items-center gap-2 shrink-0">
            <button id="cmp-add-files" class="ui-btn ui-btn-secondary">${icon("file-plus", 16)}Select Files</button>
            <button id="cmp-add-dir" class="ui-btn ui-btn-secondary">${icon("folder-open", 16)}Select Folder</button>
          </div>
        </div>

        <div class="bg-base-100 rounded-[10px] border border-base-300/70 p-3 max-h-36 overflow-y-auto text-xs space-y-1">
          ${
            inputs.length === 0
              ? `<p class="text-muted">No inputs selected. Click Select Files or Select Folder.</p>`
              : inputs.map((p) => `<div class="font-mono-tech truncate">${escapeHtml(p)}</div>`).join("")
          }
        </div>

        <div class="grid grid-cols-1 sm:grid-cols-2 gap-3 text-sm">
          <label class="form-control">
            <span class="label-text text-xs font-medium mb-1">Target Format</span>
            <select id="cmp-format" class="select select-bordered select-sm w-full">
              <option value="gfn" ${isGfnFocus ? "selected" : ""}>Multi Rar GFN v2 NIST PQC (.gfn)</option>
              ${
                !isGfnFocus
                  ? `<option value="zip">ZIP (Zstd)</option>
                     <option value="seven_z">7-Zip (.7z)</option>
                     <option value="tar_zst">TAR.ZST (.tar.zst)</option>
                     <option value="tar_xz">TAR.XZ (.tar.xz)</option>
                     <option value="tar_gz">TAR.GZ (.tar.gz)</option>`
                  : ""
              }
            </select>
          </label>

          <label class="form-control">
            <span class="label-text text-xs font-medium mb-1">Compression Profile</span>
            <select id="cmp-profile" class="select select-bordered select-sm w-full">
              <option value="store">1. Store (Uncompressed)</option>
              <option value="fast">2. Fast (Zstd Level 1)</option>
              <option value="balanced" selected>3. Balanced (Zstd L9 Solid + BCJ x86)</option>
              <option value="maximum">4. Maximum (Zstd L19 Solid + LDM)</option>
              <option value="ultra">5. Ultra (LZMA2 L9 Solid)</option>
              <option value="custom">6. Custom</option>
            </select>
          </label>

          <label class="form-control">
            <span class="label-text text-xs font-medium mb-1">Algorithm</span>
            <select id="cmp-alg" class="select select-bordered select-sm w-full">
              <option value="zstd" selected>Zstandard (zstdmt + LDM)</option>
              <option value="lzma2">LZMA2 (XZ)</option>
              <option value="brotli">Brotli</option>
              <option value="deflate">Deflate</option>
              <option value="b_zip2">BZip2</option>
              <option value="store">Store (0x)</option>
            </select>
          </label>

          <label class="form-control">
            <span class="label-text text-xs font-medium mb-1">Multi-Volume Split (MiB, 0 = single file)</span>
            <input id="cmp-split-mb" type="number" min="0" value="0" class="input input-bordered input-sm w-full" />
          </label>
        </div>

        <div class="grid grid-cols-2 sm:grid-cols-3 gap-2 text-xs">
          <label class="flex items-center gap-2"><input id="cmp-solid" type="checkbox" checked class="checkbox checkbox-xs" /> Solid Archive (Compact)</label>
          <label class="flex items-center gap-2"><input id="cmp-dedup" type="checkbox" checked class="checkbox checkbox-xs" /> BLAKE3 Dedup</label>
          <label class="flex items-center gap-2"><input id="cmp-dict" type="checkbox" class="checkbox checkbox-xs" /> Dict Training</label>
          <label class="flex items-center gap-2"><input id="cmp-ads" type="checkbox" checked class="checkbox checkbox-xs" /> Zero-Loss NTFS Meta</label>
          <label class="flex items-center gap-2"><input id="cmp-priv" type="checkbox" class="checkbox checkbox-xs" /> Privacy Strip Meta</label>
          <label class="flex items-center gap-2"><input id="cmp-flow" type="checkbox" class="checkbox checkbox-xs" /> Flow Transform (Exp)</label>
        </div>

        <div class="p-3.5 rounded-xl bg-base-100 border border-base-300 space-y-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="text-xs font-semibold flex items-center gap-1.5">${icon("lock", 14)}GFN v2 NIST Post-Quantum Cryptography</div>
            <span class="text-[10.5px] font-mono-tech text-muted">ML-KEM-1024 + ML-DSA-87 + SHA3-512</span>
          </div>

          <div class="grid grid-cols-1 gap-2">
            <select id="cmp-cipher" class="select select-bordered select-sm w-full">
              <option value="cascade_nist_pqc" ${isGfnFocus ? "selected" : ""}>NIST PQC Hybrid: ML-KEM-1024 + ML-DSA-87 + Dual-AEAD (AES-256-GCM + XChaCha20-Poly1305) + Argon2id</option>
              <option value="x_cha_cha20_poly1305">NIST PQC + XChaCha20-Poly1305 + Argon2id</option>
              <option value="aes256_gcm">NIST PQC + AES-256-GCM + Argon2id</option>
              <option value="none" ${!isGfnFocus ? "selected" : ""}>Unencrypted (BLAKE3 + Zero-Loss Metadata)</option>
            </select>
          </div>

          <div class="flex flex-wrap gap-3 text-xs pt-0.5">
            <label class="flex items-center gap-1.5 cursor-pointer">
              <input type="radio" name="pqc-key-mode" value="embedded" checked class="radio radio-xs radio-primary" />
              <span>Password + Embedded NIST PQC (Default)</span>
            </label>
            <label class="flex items-center gap-1.5 cursor-pointer">
              <input type="radio" name="pqc-key-mode" value="external" class="radio radio-xs radio-primary" />
              <span>2-Factor External NIST PQC Keypair (.pqc.pub / .pqc.key)</span>
            </label>
          </div>

          <input id="cmp-pass" type="password" placeholder="Strong archive password (required for embedded mode; adds 2FA in external key mode)" class="input input-bordered input-sm w-full" />

          <div id="cmp-ext-pqc-box" class="hidden p-2.5 rounded-lg bg-base-200 border border-base-300 space-y-2 text-xs">
            <div class="flex flex-wrap items-center gap-2">
              <button id="cmp-load-pub" class="ui-btn ui-btn-sm ui-btn-secondary">${icon("key", 13)}Browse .pqc.pub</button>
              <button id="cmp-gen-pqc" class="ui-btn ui-btn-sm ui-btn-teal">${icon("sparkles", 13)}Generate NIST PQC Keypair</button>
              <span id="cmp-pub-status" class="text-muted font-mono-tech truncate flex-1">No external .pqc.pub loaded</span>
            </div>
            <p class="text-[11px] text-muted">External mode seals the ML-KEM-1024 shared secret strictly to the recipient public key. Extraction requires the matching .pqc.key file (+ password if set).</p>
          </div>
        </div>

        <div class="flex flex-wrap gap-2">
          <button id="cmp-analyze" class="ui-btn ui-btn-secondary">${icon("activity", 16)}Pre-Analyze Entropy</button>
          <button id="cmp-run" class="ui-btn ui-btn-primary">${icon(isGfnFocus ? "shield-check" : "archive", 16)}${isGfnFocus ? "Seal NIST PQC .gfn Archive" : "Create Archive"}</button>
        </div>
      </section>

      <section class="bento-card p-5 lg:col-span-5 space-y-4">
        <h2 class="text-base font-semibold">Pre-Analysis &amp; Output Telemetry</h2>
        <div id="cmp-output" class="bg-base-100 rounded-[10px] border border-base-300/70 p-4 text-xs space-y-2">
          Run Pre-Analyze to estimate output size and entropy, or click Seal Archive to build your compact NIST PQC .gfn vault.
        </div>

        <div class="border-t border-base-300 pt-3 space-y-2">
          <h3 class="text-sm font-semibold">GFN v2 Security &amp; Compactness Stack</h3>
          <ul class="text-[11.5px] text-muted space-y-1 leading-snug">
            <li>• Key Encapsulation: <strong>NIST FIPS 203 ML-KEM-1024</strong> (Category 5)</li>
            <li>• Digital Signature: <strong>NIST FIPS 204 ML-DSA-87</strong> + <strong>HMAC-SHA3-512</strong></li>
            <li>• Chunk Cascade: <strong>XChaCha20-Poly1305(AES-256-GCM)</strong> + HKDF ratchet</li>
            <li>• Integrity Tree: Per-chunk BLAKE3 + Entry <code>metadata_blake3</code> Binary Merkle Root</li>
            <li>• Compactness: <code>GFM2</code> binary bincode + Zstd L19 manifest, 4 MiB solid + BCJ x86</li>
          </ul>
        </div>

        <div class="border-t border-base-300 pt-3 space-y-2">
          <h3 class="text-sm font-semibold">Experimental Navier-Stokes Flow Lab</h3>
          <p class="text-xs text-muted">Test reversible causal advection-diffusion lifting vs standard Zstd on any file.</p>
          <button id="cmp-flow-test" class="ui-btn ui-btn-sm ui-btn-teal">Run Flow Experiment on First Input</button>
          <div id="cmp-flow-out" class="text-xs text-muted"></div>
        </div>
      </section>
    </div>
  `;

  root.querySelectorAll<HTMLInputElement>('input[name="pqc-key-mode"]').forEach((r) => {
    r.addEventListener("change", () => {
      const box = root.querySelector("#cmp-ext-pqc-box");
      if (box) box.classList.toggle("hidden", r.value !== "external");
    });
  });

  root.querySelector("#cmp-load-pub")?.addEventListener("click", async () => {
    const f = await pickFiles(false, [{ name: "NIST PQC Public Key", extensions: ["pub", "pem", "key", "txt"] }]);
    if (!f[0]) return;
    try {
      externalPubPem = await safeInvoke<string>("read_text_file_raw", { path: f[0] });
      externalPubLabel = baseName(f[0]);
      root.querySelector("#cmp-pub-status")!.textContent = `Loaded: ${externalPubLabel}`;
      ctx.showToast(`Loaded external NIST PQC public key (${externalPubLabel}).`, "success");
    } catch (err) {
      ctx.showToast(String(err), "error");
    }
  });

  root.querySelector("#cmp-gen-pqc")?.addEventListener("click", async (ev) => {
    const st = root.querySelector("#cmp-pub-status")!;
    st.textContent = "Generating NIST FIPS 203/204 Category-5 keypair...";
    try {
      const kp = await safeInvoke<PqcKeyPairExport>("generate_gfn_pqc_keypair");
      const pubPath = await pickSavePath("multirar_vault.pqc.pub", [{ name: "NIST PQC Public Key", extensions: ["pub", "pem"] }]);
      if (!pubPath) {
        st.textContent = "Keypair save cancelled.";
        return;
      }
      const privDefault = pubPath.replace(/\.pqc\.pub$/i, ".pqc.key").replace(/\.pub$/i, ".key");
      const privPath = await pickSavePath(baseName(privDefault === pubPath ? `${pubPath}.key` : privDefault), [
        { name: "NIST PQC Private Key (KEEP SECRET)", extensions: ["key", "pem"] },
      ]);
      if (!privPath) {
        st.textContent = "Private key save cancelled.";
        return;
      }
      await safeInvoke("save_text_file_raw", { path: pubPath, content: kp.public_key_pem });
      await safeInvoke("save_text_file_raw", { path: privPath, content: kp.private_key_pem });
      externalPubPem = kp.public_key_pem;
      externalPubLabel = baseName(pubPath);
      st.textContent = `Active: ${externalPubLabel} (FP ${kp.fingerprint_blake3.slice(0, 14)}...)`;
      const me = ev as MouseEvent;
      triggerImpactBurst(me.clientX, me.clientY, "gold", "鍵生成完了 · PQC KEYPAIR!");
      ctx.showToast("Saved NIST ML-KEM-1024 + ML-DSA-87 public & private keypair!", "success");
    } catch (err) {
      st.textContent = `Keygen error: ${String(err)}`;
      ctx.showToast(String(err), "error");
    }
  });

  root.querySelector("#cmp-add-files")?.addEventListener("click", async () => {
    const f = await pickFiles(true);
    if (f.length) {
      ctx.setActiveFiles([...ctx.activeFiles, ...f]);
      renderCompressionView(root, mode, ctx);
    }
  });

  root.querySelector("#cmp-add-dir")?.addEventListener("click", async () => {
    const d = await pickDirectory();
    if (d) {
      ctx.setActiveFiles([...ctx.activeFiles, d]);
      renderCompressionView(root, mode, ctx);
    }
  });

  root.querySelector("#cmp-profile")?.addEventListener("change", (ev) => {
    const v = (ev.target as HTMLSelectElement).value;
    const algEl = root.querySelector<HTMLSelectElement>("#cmp-alg")!;
    const solidEl = root.querySelector<HTMLInputElement>("#cmp-solid")!;
    if (v === "store") { algEl.value = "store"; solidEl.checked = false; }
    else if (v === "fast") { algEl.value = "zstd"; solidEl.checked = false; }
    else if (v === "balanced" || v === "maximum") { algEl.value = "zstd"; solidEl.checked = true; }
    else if (v === "ultra") { algEl.value = "lzma2"; solidEl.checked = true; }
  });

  root.querySelector("#cmp-analyze")?.addEventListener("click", async () => {
    const out = root.querySelector("#cmp-output")!;
    if (!ctx.activeFiles.length) {
      out.innerHTML = `<span class="text-warning">Select at least one file or folder first.</span>`;
      return;
    }
    out.innerHTML = `<span class="loading loading-spinner loading-xs mr-2"></span>Analyzing entropy &amp; file signatures...`;
    try {
      const a = await safeInvoke<PreAnalysis>("analyze_compression_inputs", { paths: ctx.activeFiles });
      out.innerHTML = `
        <div class="space-y-1.5">
          <div>Files: <strong>${a.total_files}</strong> (${formatBytes(a.total_bytes)})</div>
          <div>Shannon Entropy: <span class="font-mono-tech">${a.entropy_bpb.toFixed(3)} bits/byte</span></div>
          <div>Already Compressed Media: ${formatBytes(a.already_compressed_bytes)}</div>
          <div>Estimated Output: <strong>${formatBytes(a.estimated_output_bytes)}</strong></div>
          <div>Recommended: <span class="badge badge-xs badge-primary">${escapeHtml(a.recommended_algorithm)}</span></div>
          ${a.notes.map((n) => `<div class="text-muted">- ${escapeHtml(n)}</div>`).join("")}
        </div>
      `;
    } catch (e) {
      out.innerHTML = `<div class="text-error">${escapeHtml(String(e))}</div>`;
    }
  });

  root.querySelector("#cmp-run")?.addEventListener("click", async (ev) => {
    const out = root.querySelector("#cmp-output")!;
    if (!ctx.activeFiles.length) {
      out.innerHTML = `<span class="text-warning">Select input files or folders first.</span>`;
      return;
    }
    const fmt = (root.querySelector<HTMLSelectElement>("#cmp-format")!).value;
    const extMap: Record<string, string> = {
      gfn: "gfn",
      zip: "zip",
      seven_z: "7z",
      tar_zst: "tar.zst",
      tar_xz: "tar.xz",
      tar_gz: "tar.gz",
    };
    const ext = extMap[fmt] ?? "gfn";
    const savePath = await pickSavePath(`archive.${ext}`, [{ name: `${ext.toUpperCase()} Archive`, extensions: [ext] }]);
    if (!savePath) return;

    const cipher = (root.querySelector<HTMLSelectElement>("#cmp-cipher")!).value;
    const password = (root.querySelector<HTMLInputElement>("#cmp-pass")!).value;
    const keyMode = root.querySelector<HTMLInputElement>('input[name="pqc-key-mode"]:checked')?.value ?? "embedded";
    const useExternalKey = keyMode === "external";

    if (fmt === "gfn" && cipher !== "none") {
      if (useExternalKey && !externalPubPem) {
        out.innerHTML = `<div class="text-error">Load or generate a NIST PQC public key (.pqc.pub) for 2-Factor external key mode.</div>`;
        return;
      }
      if (!useExternalKey && !password) {
        out.innerHTML = `<div class="text-error">Enter a strong password for encrypted GFN archives or choose Unencrypted.</div>`;
        return;
      }
    }

    out.innerHTML = `<span class="loading loading-spinner loading-xs mr-2"></span>Compressing &amp; sealing with NIST FIPS 203/204 Post-Quantum Cryptography...`;
    try {
      let stats: CompressionStats;
      if (fmt === "gfn") {
        const profile = (root.querySelector<HTMLSelectElement>("#cmp-profile")!).value;
        const level = profile === "fast" ? 1 : profile === "balanced" ? 9 : profile === "maximum" ? 19 : 9;
        const splitMb = Number((root.querySelector<HTMLInputElement>("#cmp-split-mb")!).value || "0");
        const [, res] = await safeInvoke<[string, CompressionStats]>("create_gfn", {
          req: {
            inputs: ctx.activeFiles,
            output_path: savePath,
            profile,
            algorithm: (root.querySelector<HTMLSelectElement>("#cmp-alg")!).value,
            level,
            solid: (root.querySelector<HTMLInputElement>("#cmp-solid")!).checked,
            deduplicate: (root.querySelector<HTMLInputElement>("#cmp-dedup")!).checked,
            train_dictionary: (root.querySelector<HTMLInputElement>("#cmp-dict")!).checked,
            experimental_flow_transform: (root.querySelector<HTMLInputElement>("#cmp-flow")!).checked,
            split_volume_bytes: splitMb > 0 ? splitMb * 1024 * 1024 : null,
            cipher,
            password: password || null,
            pqc_public_key_pem: useExternalKey ? externalPubPem : null,
            include_ntfs_ads: (root.querySelector<HTMLInputElement>("#cmp-ads")!).checked,
            privacy_strip_metadata: (root.querySelector<HTMLInputElement>("#cmp-priv")!).checked,
          },
        });
        stats = res;
      } else {
        const [, res] = await safeInvoke<[string, CompressionStats]>("create_archive_standard", {
          inputs: ctx.activeFiles,
          outputPath: savePath,
          format: fmt,
          level: 6,
        });
        stats = res;
      }

      ctx.addRecent(savePath);
      ctx.pushHistory({
        category: "compression",
        summary: `Created ${ext.toUpperCase()} (${stats.ratio_percent.toFixed(1)}% ratio, ${stats.elapsed_ms} ms)`,
        path: savePath,
        status: "ok",
      });
      const me = ev as MouseEvent;
      triggerImpactBurst(
        me.clientX || window.innerWidth * 0.5,
        me.clientY || window.innerHeight * 0.4,
        "gold",
        fmt === "gfn" && cipher !== "none" ? "封印完了 · PQC SEALED!" : "圧縮完了 · ARCHIVED!"
      );
      out.innerHTML = `
        <div class="alert alert-success py-2 text-xs"><span>${fmt === "gfn" && cipher !== "none" ? "GFN v2 archive sealed with NIST ML-KEM-1024 + ML-DSA-87 + Dual-AEAD." : "Archive created successfully."}</span></div>
        <div class="space-y-1 mt-2">
          <div>Original: <strong>${formatBytes(stats.original_bytes)}</strong></div>
          <div>Compressed: <strong>${formatBytes(stats.compressed_bytes)}</strong> (${stats.ratio_percent.toFixed(2)}%)</div>
          <div>Saved: <strong>${stats.space_saved_percent.toFixed(2)}%</strong> in ${stats.elapsed_ms} ms</div>
          <div>Dedup Hits: ${stats.deduplicated_chunks} (${formatBytes(stats.deduplicated_bytes)})</div>
          <div class="font-mono-tech break-all">${escapeHtml(stats.output_paths.join(", "))}</div>
        </div>
      `;
    } catch (e) {
      out.innerHTML = `<div class="text-error">${escapeHtml(String(e))}</div>`;
    }
  });

  root.querySelector("#cmp-flow-test")?.addEventListener("click", async () => {
    const fout = root.querySelector("#cmp-flow-out")!;
    const p = ctx.activeFiles[0];
    if (!p) {
      fout.textContent = "Queue a file first.";
      return;
    }
    fout.textContent = "Running Navier-Stokes Flow Experiment...";
    try {
      const rep = await safeInvoke<any>("run_navier_stokes_experiment", { path: p });
      fout.innerHTML = `
        <div>Exact 1D/2D Reversible: <strong>${rep.flow_1d_roundtrip_exact && rep.flow_2d_roundtrip_exact ? "100% EXACT" : "NO"}</strong></div>
        <div>Raw+Zstd: ${rep.raw_zstd_bytes} B | Delta+Zstd: ${rep.delta_zstd_bytes} B | Flow1D+Zstd: ${rep.flow_1d_zstd_bytes} B | Flow2D+Zstd: ${rep.flow_2d_zstd_bytes} B</div>
        <div class="text-secondary mt-1">${escapeHtml(rep.recommendation)}</div>
      `;
    } catch (e) {
      fout.textContent = String(e);
    }
  });
}

function renderExtractPanel(root: HTMLElement, ctx: AppRuntimeContext): void {
  let privKeyPem = "";

  root.innerHTML = `
    <div class="grid grid-cols-1 lg:grid-cols-12 gap-4">
      <section class="bento-card p-5 lg:col-span-7 space-y-4">
        <div class="flex items-start gap-3">
          <div class="text-primary hidden sm:block">${renderVaultCrestSvg(46)}</div>
          <div>
            <h1 class="text-xl font-semibold">Extract &amp; NIST PQC Integrity Verifier</h1>
            <p class="text-xs text-muted">Verifies NIST FIPS 204 ML-DSA-87 signature, HMAC-SHA3-512, Merkle root, and zero-corruption metadata before extracting .gfn v2/v1, .zip, .7z, .tar, or .rar.</p>
          </div>
        </div>

        <div class="flex gap-2">
          <input id="ext-arc" type="text" placeholder="Path to archive (.gfn, .zip, .7z, .rar...)" value="${escapeHtml(ctx.activeFiles[0] ?? "")}" class="input input-bordered input-sm flex-1 font-mono-tech" />
          <button id="ext-pick-arc" class="ui-btn ui-btn-secondary">Browse</button>
        </div>

        <div class="flex gap-2">
          <input id="ext-dst" type="text" placeholder="Destination folder" class="input input-bordered input-sm flex-1 font-mono-tech" />
          <button id="ext-pick-dst" class="ui-btn ui-btn-secondary">Folder</button>
        </div>

        <input id="ext-pass" type="password" placeholder="Archive password (for encrypted .gfn)" class="input input-bordered input-sm w-full" />

        <div class="flex flex-wrap items-center gap-2 text-xs bg-base-100 border border-base-300 rounded-lg p-2.5">
          <button id="ext-pick-key" class="ui-btn ui-btn-sm ui-btn-secondary">${icon("key", 13)}Load .pqc.key (Optional 2FA)</button>
          <button id="ext-clear-key" class="hidden ui-btn ui-btn-sm ui-btn-ghost">${icon("x", 13)}Clear</button>
          <span id="ext-key-lbl" class="font-mono-tech text-muted truncate flex-1">Not required for password-only embedded PQC archives</span>
        </div>

        <div class="flex flex-wrap gap-2">
          <button id="ext-run" class="ui-btn ui-btn-primary">${icon("download", 15)}Extract All</button>
          <button id="ext-verify" class="ui-btn ui-btn-teal">${icon("shield-check", 15)}Verify NIST PQC &amp; Integrity</button>
          <button id="ext-diag" class="ui-btn ui-btn-secondary">Diagnose Damaged .gfn</button>
        </div>
      </section>

      <section class="bento-card p-5 lg:col-span-5 space-y-3">
        <h2 class="text-base font-semibold">Extraction &amp; Quantum Verification Log</h2>
        <div id="ext-out" class="bg-base-100 border border-base-300 rounded-lg p-4 text-xs space-y-1.5">
          Select an archive and destination folder to extract or run full NIST PQC + Merkle verification.
        </div>
      </section>
    </div>
  `;

  root.querySelector("#ext-pick-arc")?.addEventListener("click", async () => {
    const f = await pickFiles(false);
    if (f[0]) (root.querySelector<HTMLInputElement>("#ext-arc")!).value = f[0];
  });
  root.querySelector("#ext-pick-dst")?.addEventListener("click", async () => {
    const d = await pickDirectory();
    if (d) (root.querySelector<HTMLInputElement>("#ext-dst")!).value = d;
  });
  root.querySelector("#ext-pick-key")?.addEventListener("click", async () => {
    const f = await pickFiles(false, [{ name: "NIST PQC Private Key", extensions: ["key", "pem"] }]);
    if (!f[0]) return;
    try {
      privKeyPem = await safeInvoke<string>("read_text_file_raw", { path: f[0] });
      root.querySelector("#ext-key-lbl")!.textContent = `Loaded key: ${baseName(f[0])}`;
      root.querySelector("#ext-clear-key")?.classList.remove("hidden");
    } catch (err) {
      ctx.showToast(String(err), "error");
    }
  });
  root.querySelector("#ext-clear-key")?.addEventListener("click", () => {
    privKeyPem = "";
    root.querySelector("#ext-key-lbl")!.textContent = "Not required for password-only embedded PQC archives";
    root.querySelector("#ext-clear-key")?.classList.add("hidden");
  });

  root.querySelector("#ext-run")?.addEventListener("click", async (ev) => {
    const arc = (root.querySelector<HTMLInputElement>("#ext-arc")!).value.trim();
    const dst = (root.querySelector<HTMLInputElement>("#ext-dst")!).value.trim();
    const pw = (root.querySelector<HTMLInputElement>("#ext-pass")!).value;
    const out = root.querySelector("#ext-out")!;
    if (!arc || !dst) {
      out.innerHTML = `<span class="text-warning">Archive path and destination folder are required.</span>`;
      return;
    }
    out.innerHTML = `<span class="loading loading-spinner loading-xs mr-2"></span>Verifying quantum signatures &amp; extracting with zero-loss metadata...`;
    try {
      if (arc.toLowerCase().includes(".gfn")) {
        const res = await safeInvoke<any>("extract_gfn", {
          archivePath: arc,
          destDir: dst,
          password: pw || null,
          pqcPrivateKeyPem: privKeyPem || null,
          selectedPaths: null,
        });
        out.innerHTML = `<div class="text-success font-semibold">Extracted ${res.files_extracted} files &amp; ${res.dirs_created} folders (${formatBytes(res.bytes_written)}) in ${res.elapsed_ms} ms with verified metadata.</div>`;
      } else {
        const count = await safeInvoke<number>("extract_archive_standard", { archivePath: arc, destDir: dst });
        out.innerHTML = `<div class="text-success font-semibold">Extracted ${count} files successfully.</div>`;
      }
      const me = ev as MouseEvent;
      triggerImpactBurst(me.clientX, me.clientY, "emerald", "展開完了 · EXTRACTED!");
      ctx.pushHistory({ category: "compression", summary: `Extracted archive to ${dst}`, path: arc, status: "ok" });
    } catch (e) {
      out.innerHTML = `<div class="text-error">${escapeHtml(String(e))}</div>`;
    }
  });

  root.querySelector("#ext-verify")?.addEventListener("click", async (ev) => {
    const arc = (root.querySelector<HTMLInputElement>("#ext-arc")!).value.trim();
    const pw = (root.querySelector<HTMLInputElement>("#ext-pass")!).value;
    const out = root.querySelector("#ext-out")!;
    if (!arc) return;
    out.innerHTML = `<span class="loading loading-spinner loading-xs mr-2"></span>Verifying ML-DSA-87 signature, HMAC-SHA3-512, Dual-AEAD tags &amp; Merkle root...`;
    try {
      const rep = await safeInvoke<GfnVerifyReport>("verify_gfn", {
        archivePath: arc,
        password: pw || null,
        pqcPrivateKeyPem: privKeyPem || null,
      });
      const me = ev as MouseEvent;
      triggerImpactBurst(me.clientX, me.clientY, "emerald", rep.nist_pqc_verified ? "検証完了 · PQC PASS!" : "検証完了 · PASS!");
      out.innerHTML = `
        <div class="flex flex-wrap items-center gap-2">
          <span class="text-success font-semibold">Integrity PASS (GFN v${rep.version})</span>
          ${rep.nist_pqc_verified ? `<span class="comic-badge">NIST PQC VERIFIED</span>` : ""}
          ${rep.metadata_verified ? `<span class="badge badge-xs badge-success">ZERO-LOSS META</span>` : ""}
        </div>
        <div>Suite: <strong>${escapeHtml(rep.pqc_suite)}</strong></div>
        <div>Entries: ${rep.entry_count} | Chunks: ${rep.chunk_count} | Uncompressed: ${formatBytes(rep.total_uncompressed_bytes)}</div>
        <div>2-Factor External Key Required: <strong>${rep.external_pqc_key_required ? "Yes" : "No (Self-Contained Embedded PQC)"}</strong></div>
        ${rep.merkle_root_hex ? `<div class="font-mono-tech break-all text-[11px]">Merkle Root: ${escapeHtml(rep.merkle_root_hex)}</div>` : ""}
        ${rep.diagnostics.map((d: string) => `<div class="text-muted">- ${escapeHtml(d)}</div>`).join("")}
      `;
    } catch (e) {
      out.innerHTML = `<div class="text-error">${escapeHtml(String(e))}</div>`;
    }
  });

  root.querySelector("#ext-diag")?.addEventListener("click", async () => {
    const arc = (root.querySelector<HTMLInputElement>("#ext-arc")!).value.trim();
    const out = root.querySelector("#ext-out")!;
    if (!arc) return;
    const diags = await safeInvoke<string[]>("diagnose_gfn", { archivePath: arc });
    out.innerHTML = diags.map((d) => `<div class="font-mono-tech">${escapeHtml(d)}</div>`).join("");
  });
}

function renderArchiveManager(root: HTMLElement, ctx: AppRuntimeContext): void {
  let explorerPrivKeyPem = "";

  root.innerHTML = `
    <div class="bento-card p-5 space-y-4">
      <div class="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 class="text-xl font-semibold">Archive Explorer &amp; PQC Credential Rotation</h1>
          <p class="text-xs text-muted">Double-click any PDF, document, or image inside a .gfn, .zip, .7z, .tar, or .rar archive to open it directly in its native viewer.</p>
        </div>
        <button id="am-pick" class="ui-btn ui-btn-primary">${icon("folder-open", 16)}Open Archive</button>
      </div>

      <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
        <input id="am-path" type="text" placeholder="Archive path" value="${escapeHtml(ctx.activeFiles[0] ?? "")}" class="input input-bordered input-sm font-mono-tech sm:col-span-2" />
        <input id="am-pass" type="password" placeholder="Password (if encrypted)" class="input input-bordered input-sm" />
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <button id="am-list" class="ui-btn ui-btn-teal">${icon("folder-tree", 15)}Load Archive Tree</button>
        <button id="am-pick-key" class="ui-btn ui-btn-secondary">${icon("key", 14)}Load .pqc.key</button>
        <button id="am-rekey-open" class="ui-btn ui-btn-secondary">${icon("lock", 14)}Rotate GFN Credentials</button>
        <span id="am-key-status" class="text-xs font-mono-tech text-muted"></span>
      </div>

      <div id="am-rekey-box" class="hidden p-3 bg-base-100 border border-base-300 rounded-lg flex flex-wrap gap-2 items-center">
        <input id="am-new-pass" type="password" placeholder="New strong password" class="input input-bordered input-sm flex-1 min-w-44" />
        <select id="am-new-cipher" class="select select-bordered select-sm">
          <option value="cascade_nist_pqc" selected>NIST PQC Hybrid Cascade (ML-KEM-1024 + Dual-AEAD)</option>
          <option value="x_cha_cha20_poly1305">NIST PQC + XChaCha20-Poly1305</option>
          <option value="aes256_gcm">NIST PQC + AES-256-GCM</option>
        </select>
        <button id="am-rekey-apply" class="ui-btn ui-btn-sm ui-btn-primary">Re-Encrypt Archive</button>
      </div>

      <div id="am-tree" class="bg-base-100 border border-base-300 rounded-lg p-3 max-h-96 overflow-y-auto text-xs">
        Open a .gfn, .zip, .7z, .tar, or .rar archive to browse and double-click files directly.
      </div>
    </div>
  `;

  root.querySelector("#am-pick")?.addEventListener("click", async () => {
    const f = await pickFiles(false);
    if (f[0]) (root.querySelector<HTMLInputElement>("#am-path")!).value = f[0];
  });

  root.querySelector("#am-pick-key")?.addEventListener("click", async () => {
    const f = await pickFiles(false, [{ name: "NIST PQC Private Key", extensions: ["key", "pem"] }]);
    if (!f[0]) return;
    try {
      explorerPrivKeyPem = await safeInvoke<string>("read_text_file_raw", { path: f[0] });
      root.querySelector("#am-key-status")!.textContent = `Key: ${baseName(f[0])}`;
    } catch (err) {
      ctx.showToast(String(err), "error");
    }
  });

  root.querySelector("#am-rekey-open")?.addEventListener("click", () => {
    root.querySelector("#am-rekey-box")?.classList.toggle("hidden");
  });

  root.querySelector("#am-rekey-apply")?.addEventListener("click", async (ev) => {
    const p = (root.querySelector<HTMLInputElement>("#am-path")!).value.trim();
    const oldPw = (root.querySelector<HTMLInputElement>("#am-pass")!).value;
    const newPw = (root.querySelector<HTMLInputElement>("#am-new-pass")!).value;
    const cipher = (root.querySelector<HTMLSelectElement>("#am-new-cipher")!).value;
    if (!p || !newPw) return;
    try {
      await safeInvoke("reencrypt_gfn", {
        archivePath: p,
        oldPassword: oldPw || null,
        oldPqcPrivateKeyPem: explorerPrivKeyPem || null,
        newPassword: newPw,
        newPqcPublicKeyPem: null,
        newCipher: cipher,
      });
      const me = ev as MouseEvent;
      triggerImpactBurst(me.clientX, me.clientY, "gold", "再封印完了 · RE-KEYED!");
      ctx.showToast("GFN archive re-encrypted with fresh NIST PQC credentials.", "success");
    } catch (e) {
      ctx.showToast(String(e), "error");
    }
  });

  const openEntryDirect = async (archivePath: string, entryPath: string, pw: string) => {
    try {
      ctx.showToast(`Opening ${baseName(entryPath)}...`, "info");
      const tempPath = await safeInvoke<string>("extract_entry_for_preview", {
        archivePath,
        entryPath,
        password: pw || null,
        pqcPrivateKeyPem: explorerPrivKeyPem || null,
      });
      ctx.openFileDirectly(tempPath);
    } catch (err) {
      ctx.showToast(`Could not open ${entryPath}: ${String(err)}`, "error");
    }
  };

  const loadTree = async () => {
    const p = (root.querySelector<HTMLInputElement>("#am-path")!).value.trim();
    const pw = (root.querySelector<HTMLInputElement>("#am-pass")!).value;
    const tree = root.querySelector("#am-tree")!;
    if (!p) return;
    tree.innerHTML = `<span class="loading loading-spinner loading-xs mr-2"></span>Reading archive index...`;
    try {
      if (p.toLowerCase().includes(".gfn")) {
        const man = await safeInvoke<GfnManifest>("open_gfn_tree", {
          archivePath: p,
          password: pw || null,
          pqcPrivateKeyPem: explorerPrivKeyPem || null,
        });
        tree.innerHTML = `
          <div class="mb-2 text-muted">UUID: <span class="font-mono-tech">${escapeHtml(man.archive_uuid)}</span> | Solid: ${man.solid} | Entries: ${man.entries.length} (double-click any file to open directly)</div>
          <table class="table table-xs">
            <thead><tr><th>Path</th><th>Size</th><th>BLAKE3</th><th>Action</th></tr></thead>
            <tbody>
              ${man.entries
                .map(
                  (e) => `<tr class="${!e.is_dir ? "cursor-pointer hover am-entry-row" : ""}" data-entry="${escapeHtml(e.relative_path)}" title="${!e.is_dir ? "Double-click to open directly" : ""}">
                    <td class="font-mono-tech">${escapeHtml(e.relative_path)}</td>
                    <td>${e.is_dir ? "DIR" : formatBytes(e.size_bytes)}</td>
                    <td class="font-mono-tech">${escapeHtml(e.blake3_hex.slice(0, 14))}</td>
                    <td class="flex gap-1">
                      ${
                        !e.is_dir
                          ? `<button class="ui-btn ui-btn-sm ui-btn-primary am-open-one" data-entry="${escapeHtml(e.relative_path)}">${icon("external-link", 12)}Open</button>
                             <button class="ui-btn ui-btn-sm ui-btn-ghost am-ext-one" data-entry="${escapeHtml(e.relative_path)}">Extract</button>`
                          : ""
                      }
                    </td>
                  </tr>`
                )
                .join("")}
            </tbody>
          </table>
        `;
        tree.querySelectorAll<HTMLElement>(".am-entry-row").forEach((row) => {
          row.addEventListener("dblclick", () => {
            if (row.dataset.entry) void openEntryDirect(p, row.dataset.entry, pw);
          });
        });
        tree.querySelectorAll<HTMLElement>(".am-open-one").forEach((btn) => {
          btn.addEventListener("click", (ev) => {
            ev.stopPropagation();
            if (btn.dataset.entry) void openEntryDirect(p, btn.dataset.entry, pw);
          });
        });
        tree.querySelectorAll<HTMLElement>(".am-ext-one").forEach((btn) => {
          btn.addEventListener("click", async (ev) => {
            ev.stopPropagation();
            const dst = await pickDirectory();
            if (!dst) return;
            await safeInvoke("extract_gfn", {
              archivePath: p,
              destDir: dst,
              password: pw || null,
              pqcPrivateKeyPem: explorerPrivKeyPem || null,
              selectedPaths: [btn.dataset.entry!],
            });
            ctx.showToast(`Extracted ${btn.dataset.entry}`, "success");
          });
        });
      } else {
        const items = await safeInvoke<any[]>("list_archive_entries_standard", { archivePath: p });
        tree.innerHTML = `
          <div class="mb-2 text-muted">Double-click any file row below to open it directly in Multi Rar.</div>
          <table class="table table-xs">
            <thead><tr><th>Path</th><th>Original</th><th>Compressed</th><th>Action</th></tr></thead>
            <tbody>
              ${items
                .map(
                  (i) => `<tr class="${!i.is_dir ? "cursor-pointer hover am-std-row" : ""}" data-entry="${escapeHtml(i.path)}" title="${!i.is_dir ? "Double-click to open directly" : ""}">
                    <td class="font-mono-tech">${escapeHtml(i.path)}</td>
                    <td>${i.is_dir ? "DIR" : formatBytes(i.size_bytes)}</td>
                    <td>${formatBytes(i.compressed_bytes)}</td>
                    <td>${!i.is_dir ? `<button class="ui-btn ui-btn-sm ui-btn-primary am-open-std" data-entry="${escapeHtml(i.path)}">${icon("external-link", 12)}Open</button>` : ""}</td>
                  </tr>`
                )
                .join("")}
            </tbody>
          </table>
        `;
        tree.querySelectorAll<HTMLElement>(".am-std-row").forEach((row) => {
          row.addEventListener("dblclick", () => {
            if (row.dataset.entry) void openEntryDirect(p, row.dataset.entry, "");
          });
        });
        tree.querySelectorAll<HTMLElement>(".am-open-std").forEach((btn) => {
          btn.addEventListener("click", (ev) => {
            ev.stopPropagation();
            if (btn.dataset.entry) void openEntryDirect(p, btn.dataset.entry, "");
          });
        });
      }
    } catch (e) {
      const msg = String(e);
      if (msg.toLowerCase().includes("password") || msg.toLowerCase().includes("pqc private key")) {
        tree.innerHTML = `<div class="text-warning">Encrypted .gfn vault detected: enter password (and/or load .pqc.key for 2FA archives) above, then click <strong>Load Archive Tree</strong>.</div>`;
        root.querySelector<HTMLInputElement>("#am-pass")?.focus();
      } else {
        tree.innerHTML = `<div class="text-error">${escapeHtml(msg)}</div>`;
      }
    }
  };

  root.querySelector("#am-list")?.addEventListener("click", () => void loadTree());
  root.querySelector("#am-pass")?.addEventListener("keydown", (ev) => {
    if ((ev as KeyboardEvent).key === "Enter") void loadTree();
  });

  const initialArc = ctx.activeFiles[0] ?? "";
  if (initialArc && (/\.(gfn|zip|7z|rar|tar|gz|zst|xz|bz2)$/i.test(initialArc) || initialArc.toLowerCase().includes(".gfn.part"))) {
    void loadTree();
  }
}
