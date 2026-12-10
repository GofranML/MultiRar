import { baseName, escapeHtml, pickFiles, pickSavePath, safeInvoke } from "../bridge";
import { icon } from "../icons";
import { getLang, L, LANGUAGE_OPTIONS, type AppLang } from "../i18n";
import { animateVaultCrest, getFxMode, renderVaultCrestSvg, setFxMode, triggerImpactBurst } from "../sakuga";
import {
  getThemeDef,
  getThemeDisplayName,
  isDarkTheme,
  renderThemeBrandMark,
  renderThemeGfnEmblem,
  THEME_BRANDS,
  type ThemeId,
} from "../themes";
import type { NavId } from "../types";
import type { AppRuntimeContext } from "./home";

export function renderSettingsView(root: HTMLElement, id: NavId, ctx: AppRuntimeContext): void {
  if (id === "settings-appearance") {
    const current = ctx.theme();
    const currentDef = getThemeDef(current);
    const darkActive = isDarkTheme(current);
    const fx = getFxMode();
    root.innerHTML = `
      <div class="space-y-4 max-w-4xl">
        <section class="bento-card p-5 space-y-5">
          <div class="flex flex-wrap items-start justify-between gap-3">
            <div>
              <h1 class="text-xl font-semibold">${L("Tampilan, Tema Brand &amp; Efek Visual", "Appearance, Brand Themes &amp; Sakuga VFX")}</h1>
              <p class="text-sm text-muted">${L("Pilih tema resmi (Classic, SABLE, atau VESPER) dalam mode Terang atau Gelap. Pembaca PDF selalu menjaga mode tenang saat membaca.", "Switch between official themes (Classic, SABLE, or VESPER) in Light or Dark mode. PDF Reader always stays calm while reading.")}</p>
            </div>
            <div class="flex items-center gap-2 bg-base-100 border border-base-300 rounded-xl px-3 py-2">
              ${renderThemeBrandMark(currentDef.brand, 28)}
              <div class="text-xs">
                <div class="font-semibold">${escapeHtml(getThemeDisplayName(current))}</div>
                <div class="text-[11px] text-muted">${escapeHtml(currentDef.badge)} · ${darkActive ? L("Mode Gelap", "Dark Mode") : L("Mode Terang", "Light Mode")}</div>
              </div>
            </div>
          </div>

          <div class="space-y-2">
            <div class="text-xs font-semibold uppercase tracking-wider text-muted">${L("Mode Kecerahan (Tema Aktif)", "Brightness Mode (Active Brand)")}</div>
            <div class="flex flex-wrap gap-3">
              <button id="set-light" class="ui-btn ${!darkActive ? "ui-btn-primary" : "ui-btn-secondary"}">${icon("sun", 15)}${L("Mode Terang", "Light Mode")}</button>
              <button id="set-dark" class="ui-btn ${darkActive ? "ui-btn-primary" : "ui-btn-secondary"}">${icon("moon", 15)}${L("Mode Gelap", "Dark Mode")}</button>
            </div>
          </div>

          <div class="space-y-3 border-t border-base-300 pt-4">
            <div class="text-xs font-semibold uppercase tracking-wider text-muted">${L("Koleksi Tema Identitas Brand", "Brand Identity Theme Kits")}</div>
            <div class="grid grid-cols-1 md:grid-cols-3 gap-3">
              ${THEME_BRANDS.map((group) => {
                const isBrandActive = currentDef.brand === group.brand;
                const isLightSelected = current === group.lightId;
                const isDarkSelected = current === group.darkId;
                return `
                  <div class="rounded-xl border ${isBrandActive ? "border-primary bg-primary/5" : "border-base-300 bg-base-100"} p-4 flex flex-col gap-3 transition-colors">
                    <div class="flex items-start justify-between gap-2">
                      <div class="flex items-center gap-2.5">
                        ${renderThemeBrandMark(group.brand, 40)}
                        ${group.brand !== "classic" ? renderThemeGfnEmblem(group.brand, 24) : ""}
                      </div>
                      <span class="theme-brand-pill">${escapeHtml(group.codename.split(" ")[0])}</span>
                    </div>
                    <div>
                      <div class="flex items-center gap-1.5">
                        <h2 class="text-sm font-semibold">${escapeHtml(group.title)}</h2>
                        ${isBrandActive ? `<span class="badge badge-primary badge-xs">${L("Aktif", "Active")}</span>` : ""}
                      </div>
                      <div class="text-[10.5px] font-mono-tech text-muted tracking-wider uppercase mt-0.5">${escapeHtml(group.codename)}</div>
                      <p class="text-xs text-muted mt-1.5 leading-snug">${escapeHtml(L(group.descId, group.descEn))}</p>
                    </div>
                    <div class="flex items-center gap-1.5 pt-0.5">
                      ${group.swatches.map((hex) => `<span class="theme-swatch-dot" style="background:${hex}" title="${hex}"></span>`).join("")}
                      <span class="text-[10.5px] font-mono-tech text-muted ml-1">${group.swatches[0]}</span>
                    </div>
                    <div class="grid grid-cols-2 gap-2 mt-auto pt-1">
                      <button type="button" data-theme-pick="${group.lightId}" class="ui-btn ui-btn-sm ${isLightSelected ? "ui-btn-primary" : "ui-btn-secondary"}">
                        ${icon("sun", 13)}${L("Terang", "Light")}
                      </button>
                      <button type="button" data-theme-pick="${group.darkId}" class="ui-btn ui-btn-sm ${isDarkSelected ? "ui-btn-primary" : "ui-btn-secondary"}">
                        ${icon("moon", 13)}${L("Gelap", "Dark")}
                      </button>
                    </div>
                  </div>
                `;
              }).join("")}
            </div>
          </div>

          <div class="space-y-2 border-t border-base-300 pt-4">
            <div class="text-xs font-semibold uppercase tracking-wider text-muted">${L("Intensitas Animasi &amp; VFX", "Motion &amp; VFX Intensity")}</div>
            <div class="flex flex-wrap gap-3">
              <button id="set-fx-ultra" class="ui-btn ${fx === "ultra" ? "ui-btn-primary" : "ui-btn-secondary"}">${icon("sparkles", 15)}${L("ULTRA (Efek Penuh)", "ULTRA (Full VFX)")}</button>
              <button id="set-fx-calm" class="ui-btn ${fx === "calm" ? "ui-btn-primary" : "ui-btn-secondary"}">${L("TENANG (Gerakan Minimal)", "CALM (Minimal Motion)")}</button>
            </div>
          </div>
        </section>
      </div>
    `;
    root.querySelector("#set-light")?.addEventListener("click", () => {
      const grp = THEME_BRANDS.find((b) => b.brand === currentDef.brand) ?? THEME_BRANDS[0];
      ctx.setTheme(grp.lightId);
    });
    root.querySelector("#set-dark")?.addEventListener("click", () => {
      const grp = THEME_BRANDS.find((b) => b.brand === currentDef.brand) ?? THEME_BRANDS[0];
      ctx.setTheme(grp.darkId);
    });
    root.querySelectorAll<HTMLButtonElement>("[data-theme-pick]").forEach((btn) => {
      btn.addEventListener("click", (ev) => {
        const next = btn.dataset.themePick as ThemeId;
        if (!next) return;
        ctx.setTheme(next);
        const me = ev as MouseEvent;
        triggerImpactBurst(me.clientX, me.clientY, "cyan", getThemeDef(next).badge);
        ctx.showToast(`${L("Tema aktif:", "Theme applied:")} ${getThemeDisplayName(next)}`, "success");
      });
    });
    const syncHdrFx = () => {
      const lbl = document.getElementById("hdr-fx-lbl");
      if (lbl) lbl.textContent = `FX: ${getFxMode().toUpperCase()}`;
    };
    root.querySelector("#set-fx-ultra")?.addEventListener("click", (ev) => {
      setFxMode("ultra");
      syncHdrFx();
      const me = ev as MouseEvent;
      triggerImpactBurst(me.clientX, me.clientY, "cyan", "SAKUGA ULTRA");
      renderSettingsView(root, id, ctx);
    });
    root.querySelector("#set-fx-calm")?.addEventListener("click", () => {
      setFxMode("calm");
      syncHdrFx();
      renderSettingsView(root, id, ctx);
    });
    return;
  }

  if (id === "settings-performance") {
    root.innerHTML = `
      <div class="bento-card p-5 space-y-4 max-w-2xl">
        <h1 class="text-xl font-semibold">${L("Performa &amp; Batas Sumber Daya", "Performance &amp; Resource Limits")}</h1>
        <p class="text-sm text-muted">${L("Atur kumpulan thread pekerja adaptif dan batas buffer streaming.", "Configure adaptive worker thread pools and streaming buffer ceilings.")}</p>
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-3 text-xs">
          <button class="ui-btn ui-btn-secondary justify-start perf-btn" data-mode="battery_saver">${L("Hemat Baterai (2 thread / 128 MiB)", "Battery Saver (2 threads / 128 MiB)")}</button>
          <button class="ui-btn ui-btn-secondary justify-start perf-btn" data-mode="balanced">${L("Seimbang (50% core / 512 MiB)", "Balanced (50% cores / 512 MiB)")}</button>
          <button class="ui-btn ui-btn-secondary justify-start perf-btn" data-mode="performance">${L("Performa (75% core / 1 GiB)", "Performance (75% cores / 1 GiB)")}</button>
          <button class="ui-btn ui-btn-secondary justify-start perf-btn" data-mode="maximum_performance">${L("Performa Maksimal (Semua core / 2 GiB)", "Maximum Performance (All cores / 2 GiB)")}</button>
        </div>
        <div id="perf-status" class="text-xs text-muted"></div>
      </div>
    `;
    void safeInvoke<string>("get_performance_mode").then((m) => {
      const el = root.querySelector("#perf-status");
      if (el) el.textContent = `Active mode: ${m}`;
    });
    root.querySelectorAll<HTMLElement>(".perf-btn").forEach((b) => {
      b.addEventListener("click", async () => {
        const mode = b.dataset.mode!;
        await safeInvoke("set_performance_mode", { mode });
        (root.querySelector("#perf-status")!).textContent = `Active mode: ${mode}`;
        ctx.showToast(`Performance mode set to ${mode}`, "success");
      });
    });
    return;
  }

  if (id === "settings-windows" || id === "settings-associations") {
    root.innerHTML = `
      <div class="bento-card p-5 space-y-4 max-w-3xl">
        <h1 class="text-xl font-semibold">${L("Integrasi Windows 11 Explorer &amp; Asosiasi File", "Windows 11 Explorer Integration &amp; File Associations")}</h1>
        <p class="text-sm text-muted">${L("Daftarkan atau hapus asosiasi arsip .gfn, handler Buka-Dengan MultiRar.PDF, menu konteks bertingkat File Explorer, dan ekstensi IExplorerCommand Windows 11.", "Register or cleanly remove the .gfn archive association, MultiRar.PDF Open-With handler, cascading File Explorer context menu, and Windows 11 Sparse Package IExplorerCommand extension.")}</p>
        <div id="win-shell-status" class="bg-base-100 border border-base-300 rounded-lg p-4 text-xs space-y-1.5">${L("Memuat status pendaftaran...", "Loading registration status...")}</div>
        <div class="flex flex-wrap gap-2">
          <button id="win-reg" class="ui-btn ui-btn-primary">${L("Daftarkan Menu Konteks Explorer, .gfn &amp; PDF", "Register Explorer Context Menu, .gfn &amp; PDF Open-With")}</button>
          <button id="win-unreg" class="ui-btn ui-btn-danger">${L("Hapus Semua Kunci Shell", "Unregister All Shell Keys")}</button>
        </div>
        <div id="win-reg-msg" class="text-xs"></div>
      </div>
    `;
    const refresh = async () => {
      const st = await safeInvoke<any>("shell_get_status");
      const regText = (ok: boolean) => (ok ? L("Terdaftar", "Registered") : L("Belum Terdaftar", "Not Registered"));
      (root.querySelector("#win-shell-status")!).innerHTML = `
        <div>${L("Asosiasi File .gfn:", ".gfn File Association:")} <strong>${regText(st.gfn_associated)}</strong></div>
        <div>${L("Handler Buka-Dengan PDF (MultiRar.PDF):", "PDF Open-With Handler (MultiRar.PDF):")} <strong>${regText(st.pdf_open_with_registered)}</strong></div>
        <div>${L("Menu Konteks Explorer Bertingkat (HKCU):", "Cascading Explorer Menu (HKCU):")} <strong>${regText(st.classic_context_menu_registered)}</strong></div>
        <div>${L("Paket Sparse Modern Windows 11:", "Windows 11 Modern Sparse Package:")} <strong>${regText(st.sparse_package_registered)}</strong></div>
        ${st.registered_exe_path ? `<div class="font-mono-tech">Handler: ${escapeHtml(st.registered_exe_path)}</div>` : ""}
      `;
    };
    void refresh();
    root.querySelector("#win-reg")?.addEventListener("click", async () => {
      const msg = await safeInvoke<string>("shell_register");
      (root.querySelector("#win-reg-msg")!).textContent = msg;
      await refresh();
    });
    root.querySelector("#win-unreg")?.addEventListener("click", async () => {
      const msg = await safeInvoke<string>("shell_unregister");
      (root.querySelector("#win-reg-msg")!).textContent = msg;
      await refresh();
    });
    return;
  }

  if (id === "settings-about") {
    const activeBrand = getThemeDef(ctx.theme()).brand;
    root.innerHTML = `
      <div class="bento-card p-5 space-y-4 max-w-3xl">
        <div class="flex items-start gap-3">
          <div class="text-primary flex items-center gap-2">
            ${activeBrand === "classic" ? renderVaultCrestSvg(52) : `${renderThemeBrandMark(activeBrand, 52)}${renderThemeGfnEmblem(activeBrand, 32)}`}
          </div>
          <div>
            <h1 class="text-xl font-semibold">${L("Tentang Multi Rar v2.0 (Edisi NIST Post-Quantum)", "About Multi Rar v2.0 (NIST Post-Quantum Edition)")}</h1>
            <p class="text-sm text-muted">${L("Konverter File Universal, Brankas Arsip .gfn Post-Quantum yang Ringkas, Pembaca &amp; Editor Langsung PDF, Penghapus Latar Offline, dan Konverter OCR Neural untuk Windows 11 x64.", "Universal File Converter, Compact Post-Quantum .gfn Archive Vault, PDF Reader &amp; Direct Editor, Offline Background Remover, and Neural OCR Converter for Windows 11 x64.")}</p>
          </div>
        </div>
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-3 text-xs">
          <div class="bg-base-100 border border-base-300 rounded-lg p-3 space-y-1">
            <div class="font-semibold mb-1">${L("Format GFN v2 (Standar NIST PQC)", "GFN Format v2 (NIST PQC Standard)")}</div>
            <div>Magic: <span class="font-mono-tech">47 46 4E 21</span> (${L("+ kompatibel mundur GFN v1", "+ GFN v1 backward compatible")})</div>
            <div>KEM: <strong>NIST FIPS 203 ML-KEM-1024</strong> (Cat 5)</div>
            <div>${L("Tanda Tangan:", "Signature:")} <strong>NIST FIPS 204 ML-DSA-87</strong> (Cat 5)</div>
            <div>${L("MAC / Integritas:", "MAC / Integrity:")} <strong>FIPS 202 HMAC-SHA3-512</strong> + BLAKE3 Merkle</div>
            <div>${L("Kaskade Simetris:", "Symmetric Cascade:")} AES-256-GCM + XChaCha20-Poly1305 + Argon2id</div>
          </div>
          <div class="bg-base-100 border border-base-300 rounded-lg p-3">
            <div class="font-semibold mb-1">${L("Ekstensi &amp; Plugin Terpasang", "Loaded Extensions &amp; Plugins")}</div>
            <div id="about-exts">${L("Memeriksa...", "Checking...")}</div>
          </div>
        </div>
        <div class="text-xs text-muted">${L("Jumlah basis data format:", "Format database count:")} <span id="about-fmt-count">...</span></div>
      </div>
    `;
    animateVaultCrest(root);
    void safeInvoke<any[]>("list_extensions").then((exts) => {
      (root.querySelector("#about-exts")!).innerHTML = exts.length
        ? exts.map((e) => `<div>${escapeHtml(e.name)}</div>`).join("")
        : L("Mesin Rust bawaan aktif.", "Built-in Rust engines active.");
    });
    void safeInvoke<any[]>("list_supported_formats").then((fmts) => {
      (root.querySelector("#about-fmt-count")!).textContent = L(`${fmts.length} format terdaftar`, `${fmts.length} registered formats`);
    });
    return;
  }

  if (id === "settings-security") {
    root.innerHTML = `
      <div class="space-y-4 max-w-4xl">
        <section class="bento-card p-5 space-y-4">
          <div class="flex flex-wrap items-start justify-between gap-3">
            <div class="flex items-start gap-3">
              <div class="text-primary">${renderVaultCrestSvg(54)}</div>
              <div>
                <span class="manga-kicker mb-1">${icon("shield-check", 12)}${L("Kriptografi Post-Quantum NIST", "NIST Post-Quantum Cryptography")}</span>
                <h1 class="text-xl font-semibold">${L("Pusat Keamanan Aplikasi &amp; Brankas", "Application &amp; Vault Security Center")}</h1>
                <p class="text-xs text-muted mt-0.5">${L("Kriptografi tahan-kuantum Kategori-5 (FIPS 203 ML-KEM-1024, FIPS 204 ML-DSA-87, FIPS 202 SHA3-512) aktif untuk runtime aplikasi dan arsip .gfn.", "Category-5 quantum-resistant cryptography (FIPS 203 ML-KEM-1024, FIPS 204 ML-DSA-87, FIPS 202 SHA3-512) active for both the application runtime and .gfn archives.")}</p>
              </div>
            </div>
            <div class="flex flex-wrap gap-2">
              <button id="sec-run-selftest" class="ui-btn ui-btn-primary">${icon("zap", 15)}${L("Jalankan Uji Mandiri NIST PQC", "Run NIST PQC Self-Test")}</button>
              <button id="sec-gen-keys" class="ui-btn ui-btn-teal">${icon("key", 15)}${L("Buat Pasangan Kunci PQC", "Generate PQC Keypair")}</button>
            </div>
          </div>

          <div id="sec-selftest-out" class="bg-base-100 border border-base-300 rounded-lg p-3.5 text-xs space-y-1">
            Click <strong>Run NIST PQC Self-Test</strong> to execute live ML-KEM-1024 encapsulation/decapsulation, ML-DSA-87 signing + tamper rejection, and Dual-AEAD cascade verification.
          </div>
        </section>

        <section class="bento-card p-5 space-y-3">
          <h2 class="text-base font-semibold">Detached File Quantum Signer &amp; Verifier (NIST FIPS 204 ML-DSA-87)</h2>
          <p class="text-xs text-muted">Sign any executable, PDF, archive, or contract with a quantum-resistant ML-DSA-87 + SHA3-512 + BLAKE3 detached signature (.pqc.sig), or verify authenticity offline.</p>
          <div class="flex flex-wrap gap-2">
            <button id="sec-sign-file" class="ui-btn ui-btn-primary">${icon("edit-3", 14)}Sign Any File (.pqc.sig)</button>
            <button id="sec-verify-file" class="ui-btn ui-btn-teal">${icon("circle-check", 14)}Verify File Against .pqc.sig</button>
          </div>
          <div id="sec-sig-out" class="bg-base-100 border border-base-300 rounded-lg p-3.5 text-xs text-muted">
            No file signing or verification run yet in this session.
          </div>
        </section>

        <section class="bento-card p-5 space-y-3">
          <h2 class="text-base font-semibold">Runtime Hardening Guardrails</h2>
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-2 text-xs bg-base-100 border border-base-300 rounded-lg p-4">
            <div>Ephemeral Session Vault: <strong>ML-KEM-1024 (Encrypted Autosave Drafts)</strong></div>
            <div>Path Traversal &amp; Zip-Slip Guard: <strong>Always Active</strong></div>
            <div>Decompression Bomb Ceiling: <strong>32 GiB / Archive, 8 GiB / Entry</strong></div>
            <div>Secret Zeroization &amp; Redaction: <strong>Always Active (zeroize + SecretString)</strong></div>
            <div>Zero-Corruption NTFS Metadata: <strong>Verified via per-entry BLAKE3</strong></div>
            <div>Experimental Flow Transform: <strong>Isolated from Crypto Paths</strong></div>
          </div>
          <h3 class="text-sm font-semibold pt-1">Recent Diagnostic Log (Secrets Redacted)</h3>
          <div id="set-diag-log" class="bg-base-100 border border-base-300 rounded-lg p-3 max-h-48 overflow-y-auto font-mono-tech text-xs">
            Loading diagnostics...
          </div>
        </section>
      </div>
    `;
    animateVaultCrest(root);

    root.querySelector("#sec-run-selftest")?.addEventListener("click", async (ev) => {
      const box = root.querySelector("#sec-selftest-out")!;
      box.innerHTML = `<span class="loading loading-spinner loading-xs mr-1.5"></span>Executing NIST FIPS 203 + FIPS 204 + Dual-AEAD self-test...`;
      try {
        const rep = await safeInvoke<any>("pqc_self_test");
        const me = ev as MouseEvent;
        triggerImpactBurst(me.clientX, me.clientY, "emerald", "PQC SELF-TEST PASS!");
        box.innerHTML = `
          <div class="text-success font-semibold">PASS in ${rep.elapsed_us} µs</div>
          <div>KEM: <strong>${escapeHtml(rep.kem_standard)}</strong> (CT ${rep.kem_ciphertext_bytes} B)</div>
          <div>DSA: <strong>${escapeHtml(rep.dsa_standard)}</strong> (PK ${rep.dsa_public_key_bytes} B, Sig ${rep.dsa_signature_bytes} B)</div>
          <div>Hash/MAC: <strong>${escapeHtml(rep.hash_standard)}</strong></div>
          <div>Symmetric: <strong>${escapeHtml(rep.symmetric_cascade)}</strong></div>
        `;
      } catch (err) {
        box.innerHTML = `<span class="text-error">${escapeHtml(String(err))}</span>`;
      }
    });

    root.querySelector("#sec-gen-keys")?.addEventListener("click", async (ev) => {
      try {
        const kp = await safeInvoke<any>("generate_gfn_pqc_keypair");
        const pubPath = await pickSavePath("multirar_identity.pqc.pub", [{ name: "NIST PQC Public Key", extensions: ["pub", "pem"] }]);
        if (!pubPath) return;
        const privPath = await pickSavePath(baseName(pubPath).replace(/\.pub$/i, ".key"), [
          { name: "NIST PQC Private Key", extensions: ["key", "pem"] },
        ]);
        if (!privPath) return;
        await safeInvoke("save_text_file_raw", { path: pubPath, content: kp.public_key_pem });
        await safeInvoke("save_text_file_raw", { path: privPath, content: kp.private_key_pem });
        const me = ev as MouseEvent;
        triggerImpactBurst(me.clientX, me.clientY, "gold", "鍵生成完了 · PQC KEYS!");
        root.querySelector("#sec-selftest-out")!.innerHTML = `
          <div class="text-success font-semibold">Generated &amp; Saved NIST Category-${kp.nist_security_category} Keypair</div>
          <div class="font-mono-tech">Fingerprint (BLAKE3): ${escapeHtml(kp.fingerprint_blake3)}</div>
          <div class="font-mono-tech truncate">Public: ${escapeHtml(pubPath)}</div>
          <div class="font-mono-tech truncate">Private: ${escapeHtml(privPath)}</div>
        `;
      } catch (err) {
        ctx.showToast(String(err), "error");
      }
    });

    root.querySelector("#sec-sign-file")?.addEventListener("click", async (ev) => {
      const box = root.querySelector("#sec-sig-out")!;
      const files = await pickFiles(false);
      if (!files[0]) return;
      const keyFiles = await pickFiles(false, [{ name: "NIST PQC Private Key", extensions: ["key", "pem"] }]);
      if (!keyFiles[0]) return;
      const sigOut = await pickSavePath(`${baseName(files[0])}.pqc.sig`, [{ name: "ML-DSA-87 Signature", extensions: ["sig"] }]);
      if (!sigOut) return;
      box.innerHTML = `<span class="loading loading-spinner loading-xs mr-1.5"></span>Signing with NIST FIPS 204 ML-DSA-87...`;
      try {
        const privPem = await safeInvoke<string>("read_text_file_raw", { path: keyFiles[0] });
        const res = await safeInvoke<any>("pqc_sign_file", {
          filePath: files[0],
          privateKeyPem: privPem,
          sigOutPath: sigOut,
        });
        const me = ev as MouseEvent;
        triggerImpactBurst(me.clientX, me.clientY, "gold", "署名完了 · ML-DSA-87!");
        box.innerHTML = `
          <div class="text-success font-semibold">Signed with ${escapeHtml(res.algorithm)} (${res.signature_bytes} B)</div>
          <div class="font-mono-tech break-all">Signature File: ${escapeHtml(res.signature_file)}</div>
          <div class="font-mono-tech break-all">Signer FP: ${escapeHtml(res.signer_fingerprint)}</div>
          <div class="font-mono-tech break-all">BLAKE3: ${escapeHtml(res.file_blake3_hex)}</div>
        `;
      } catch (err) {
        box.innerHTML = `<span class="text-error">${escapeHtml(String(err))}</span>`;
      }
    });

    root.querySelector("#sec-verify-file")?.addEventListener("click", async (ev) => {
      const box = root.querySelector("#sec-sig-out")!;
      const files = await pickFiles(false);
      if (!files[0]) return;
      const sigFiles = await pickFiles(false, [{ name: "ML-DSA-87 Detached Signature", extensions: ["sig", "pem"] }]);
      if (!sigFiles[0]) return;
      box.innerHTML = `<span class="loading loading-spinner loading-xs mr-1.5"></span>Verifying NIST FIPS 204 ML-DSA-87 signature &amp; SHA3-512...`;
      try {
        const rep = await safeInvoke<any>("pqc_verify_file", {
          filePath: files[0],
          sigPath: sigFiles[0],
        });
        const me = ev as MouseEvent;
        if (rep.valid) {
          triggerImpactBurst(me.clientX, me.clientY, "emerald", "認証成功 · AUTHENTIC!");
        } else {
          triggerImpactBurst(me.clientX, me.clientY, "crimson", "改ざん検知 · TAMPERED!");
        }
        box.innerHTML = `
          <div class="font-semibold ${rep.valid ? "text-success" : "text-error"}">${escapeHtml(rep.message)}</div>
          <div class="font-mono-tech break-all">Signer FP: ${escapeHtml(rep.signer_fingerprint)}</div>
          <div class="font-mono-tech break-all">BLAKE3: ${escapeHtml(rep.file_blake3_hex)}</div>
        `;
      } catch (err) {
        box.innerHTML = `<span class="text-error">${escapeHtml(String(err))}</span>`;
      }
    });

    void safeInvoke<any[]>("get_diagnostics").then((entries) => {
      const el = root.querySelector("#set-diag-log")!;
      el.innerHTML = entries.length
        ? entries.map((e) => `<div>[${escapeHtml(e.level)}] ${escapeHtml(e.module)}: ${escapeHtml(e.message)}</div>`).join("")
        : "No warnings or errors logged in this session.";
    });
    return;
  }

  // General & Compression Defaults
  const activeLang = getLang();
  root.innerHTML = `
    <div class="bento-card p-5 space-y-4 max-w-3xl">
      <h1 class="text-xl font-semibold">${
        id === "settings-compression"
          ? L("Kebijakan Kompresi Default", "Default Compression Policies")
          : L("Preferensi Umum & Bahasa Aplikasi", "General Application Preferences")
      }</h1>
      ${
        id === "settings-general"
          ? `<div class="bg-base-100 border border-base-300 rounded-lg p-4 space-y-2 text-xs">
               <label class="block font-semibold text-sm">${L("Bahasa Antarmuka Aplikasi", "Application Language")}</label>
               <p class="text-muted">${L("Otomatis mengikuti bahasa pilihan saat instalasi (default: Bahasa Indonesia). Anda dapat mengubahnya kapan saja di sini.", "Automatically follows your installer language selection (default: Indonesian). You can change it anytime here.")}</p>
               <select id="set-app-lang" class="select select-bordered select-sm w-full max-w-xs mt-1">
                 ${LANGUAGE_OPTIONS.map((o) => `<option value="${o.code}" ${o.code === activeLang ? "selected" : ""}>${escapeHtml(o.label)}</option>`).join("")}
               </select>
             </div>`
          : ""
      }
      <div class="space-y-2 text-xs text-base-content/80 bg-base-100 border border-base-300 rounded-lg p-4">
        <div>${L("Mode Arsip Default:", "Default Archive Mode:")} <strong>GFN v2 NIST PQC + 4 MiB Solid Zstd L9 + BCJ x86</strong></div>
        <div>${L("Pelestarian Metadata:", "Metadata Preservation:")} <strong>Zero-Corruption NTFS Timestamps + ADS + Attributes + Per-Entry BLAKE3</strong></div>
        <div>${L("Pembukaan PDF:", "PDF Opening Behavior:")} <strong>${L("PDF Reader Instan Langsung (Terpisah dari Konverter OCR)", "Direct Instant PDF Reader (Decoupled from OCR Converter)")}</strong></div>
        <div>${L("Edit PDF di Tempat:", "In-Place PDF Editing:")} <strong>${L("Mode Edit Teks Native + Neural OCR Per-Halaman", "On-Demand Native + Single-Page Neural OCR Edit Mode")}</strong></div>
      </div>
      <h2 class="text-sm font-semibold">${L("Log Diagnostik Terbaru (Rahasia Disensor)", "Recent Diagnostic Log (Secrets Redacted)")}</h2>
      <div id="set-diag-log" class="bg-base-100 border border-base-300 rounded-lg p-3 max-h-56 overflow-y-auto font-mono-tech text-xs">
        ${L("Memuat diagnostik...", "Loading diagnostics...")}
      </div>
    </div>
  `;
  root.querySelector<HTMLSelectElement>("#set-app-lang")?.addEventListener("change", (ev) => {
    const next = (ev.target as HTMLSelectElement).value as AppLang;
    ctx.setLanguage?.(next);
  });
  void safeInvoke<any[]>("get_diagnostics").then((entries) => {
    const el = root.querySelector("#set-diag-log")!;
    el.innerHTML = entries.length
      ? entries.map((e) => `<div>[${escapeHtml(e.level)}] ${escapeHtml(e.module)}: ${escapeHtml(e.message)}</div>`).join("")
      : L("Tidak ada peringatan atau galat pada sesi ini.", "No warnings or errors logged in this session.");
  });
}
