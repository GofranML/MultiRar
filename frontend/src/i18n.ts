export type AppLang = "id" | "en" | "ms" | "ja" | "zh-CN" | "ko" | "ar";

export const LANGUAGE_OPTIONS: { code: AppLang; label: string }[] = [
  { code: "id", label: "Bahasa Indonesia (Default)" },
  { code: "en", label: "English" },
  { code: "ms", label: "Bahasa Melayu" },
  { code: "ja", label: "日本語 (Japanese)" },
  { code: "zh-CN", label: "简体中文 (Simplified Chinese)" },
  { code: "ko", label: "한국어 (Korean)" },
  { code: "ar", label: "العربية (Arabic)" },
];

const SUPPORTED: Set<string> = new Set(LANGUAGE_OPTIONS.map((o) => o.code));

function resolveInitialLang(): AppLang {
  const injected = (window as unknown as { __MULTIRAR_APP_LANG__?: string }).__MULTIRAR_APP_LANG__;
  if (injected && SUPPORTED.has(injected)) return injected as AppLang;
  const saved = localStorage.getItem("multirar.lang");
  if (saved && SUPPORTED.has(saved)) return saved as AppLang;
  return "id";
}

let currentLang: AppLang = resolveInitialLang();
document.documentElement.lang = currentLang;
document.documentElement.dir = currentLang === "ar" ? "rtl" : "ltr";

export function getLang(): AppLang {
  return currentLang;
}

export function setLang(next: AppLang): void {
  currentLang = SUPPORTED.has(next) ? next : "id";
  localStorage.setItem("multirar.lang", currentLang);
  document.documentElement.lang = currentLang;
  document.documentElement.dir = currentLang === "ar" ? "rtl" : "ltr";
}

export function L(idText: string, enText: string): string {
  if (currentLang === "id" || currentLang === "ms") return idText;
  return enText;
}

const EXACT_ID_MAP: Record<string, string> = {
  // Compression & GFN Vault
  "Create Standard Archive": "Buat Arsip Standar",
  "Create Encrypted .gfn Vault": "Buat Brankas .gfn Terenkripsi",
  "Extract Archive": "Ekstrak Arsip",
  "Archive Explorer": "Penjelajah Arsip",
  "Select Files": "Pilih File",
  "Select Folder": "Pilih Folder",
  "Select Archive": "Pilih Arsip",
  "Output Path": "Lokasi Output",
  "Destination Folder": "Folder Tujuan",
  "Archive Format": "Format Arsip",
  "Compression Level": "Tingkat Kompresi",
  "Compression Profile": "Profil Kompresi",
  "Encryption Cipher": "Sandi Enkripsi",
  "Password": "Kata Sandi",
  "Confirm Password": "Konfirmasi Kata Sandi",
  "Create Archive": "Buat Arsip",
  "Create GFN Vault": "Buat Brankas GFN",
  "Verify Integrity": "Verifikasi Integritas",
  "Extract All": "Ekstrak Semua",
  "Browse Archive": "Buka Arsip",
  "Analyze Inputs": "Analisis Input",
  "No files selected.": "Belum ada file dipilih.",
  "Ready.": "Siap.",
  // PDF Studio
  "Open PDF": "Buka PDF",
  "Save": "Simpan",
  "Save As": "Simpan Sebagai",
  "Continuous": "Berkesinambungan",
  "Two-Page": "Dua Halaman",
  "Single Page": "Satu Halaman",
  "Tools": "Alat",
  "PDF Tools": "Alat PDF",
  "Unsaved": "Belum Disimpan",
  "Comment & Markup": "Komentar & Penanda",
  "Revert Working Edits": "Batalkan Perubahan",
  "Organize Pages": "Kelola Halaman",
  "Delete Current Page": "Hapus Halaman Ini",
  "Merge Multiple PDFs…": "Gabungkan Beberapa PDF…",
  "Protect & Optimize": "Proteksi & Optimasi",
  "True Stream Redact": "Redaksi Permanen",
  "Optimize & Compress PDF": "Optimasi & Kompres PDF",
  "Document Conversion": "Konversi Dokumen",
  "Send to OCR Converter": "Kirim ke Konverter OCR",
  "Open PDF Document": "Buka Dokumen PDF",
  "Merge PDFs": "Gabungkan PDF",
  "Unlock": "Buka Kunci",
  "Fit Width": "Lebar Penuh",
  "Fit Page": "Satu Halaman",
};

/**
 * Translates common static English labels inside a rendered view when Bahasa Indonesia is active.
 */
export function localizeRenderedSubtree(root: HTMLElement): void {
  if (currentLang !== "id" && currentLang !== "ms") return;
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let node: Node | null;
  while ((node = walker.nextNode())) {
    const raw = node.nodeValue;
    if (!raw) continue;
    const trimmed = raw.trim();
    if (!trimmed) continue;
    const translated = EXACT_ID_MAP[trimmed];
    if (translated) {
      node.nodeValue = raw.replace(trimmed, translated);
    }
  }
}
