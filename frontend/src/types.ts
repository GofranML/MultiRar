import { L } from "./i18n";

export type NavId =
  | "dashboard"
  | "recent"
  | "favorites"
  | "history"
  | "compress"
  | "extract"
  | "gfn-archive"
  | "archive-manager"
  | "converter"
  | "batch-converter"
  | "conversion-history"
  | "view-documents"
  | "view-images"
  | "view-videos"
  | "view-audio"
  | "view-pdf"
  | "view-text"
  | "bg-remover"
  | "ocr-workspace"
  | "batch-ocr"
  | "ocr-history"
  | "settings-general"
  | "settings-appearance"
  | "settings-performance"
  | "settings-compression"
  | "settings-security"
  | "settings-associations"
  | "settings-windows"
  | "settings-about";

export interface NavGroup {
  group: string;
  items: { id: NavId; label: string; badge?: string }[];
}

export function getNavGroups(): NavGroup[] {
  return [
    {
      group: L("Beranda", "Home"),
      items: [
        { id: "dashboard", label: L("Dasbor", "Dashboard") },
        { id: "recent", label: L("File Terbaru", "Recent Files") },
        { id: "favorites", label: L("Favorit", "Favorites") },
        { id: "history", label: L("Riwayat Proses", "Processing History") },
      ],
    },
    {
      group: L("Kompresi", "Compression"),
      items: [
        { id: "compress", label: L("Kompres File", "Compress File") },
        { id: "extract", label: L("Ekstrak Arsip", "Extract Archive") },
        { id: "gfn-archive", label: L("Brankas GFN", "GFN Vault"), badge: "PQC" },
        { id: "archive-manager", label: L("Penjelajah Arsip", "Archive Explorer") },
      ],
    },
    {
      group: L("Konversi", "Conversion"),
      items: [
        { id: "converter", label: L("Konverter File", "File Converter") },
        { id: "batch-converter", label: L("Konversi Massal", "Batch Converter") },
        { id: "conversion-history", label: L("Riwayat Konversi", "Conversion History") },
      ],
    },
    {
      group: L("Penampil & Editor", "Viewer & Editor"),
      items: [
        { id: "view-pdf", label: L("Baca & Edit PDF", "PDF Reader & Edit"), badge: "PDF" },
        { id: "view-documents", label: L("Dokumen", "Documents") },
        { id: "view-images", label: L("Gambar", "Images") },
        { id: "bg-remover", label: L("Hapus Latar", "Background Remover"), badge: "OFFLINE" },
        { id: "view-videos", label: L("Video", "Videos") },
        { id: "view-audio", label: L("Audio", "Audio") },
        { id: "view-text", label: L("Editor Teks", "Text Editor") },
      ],
    },
    {
      group: L("Konverter OCR", "OCR Converter"),
      items: [
        { id: "ocr-workspace", label: L("OCR ke Word / Excel", "OCR to Word / Excel") },
        { id: "batch-ocr", label: L("OCR Massal", "Batch OCR Convert") },
        { id: "ocr-history", label: L("Riwayat OCR", "OCR History") },
      ],
    },
    {
      group: L("Pengaturan", "Settings"),
      items: [
        { id: "settings-general", label: L("Umum & Bahasa", "General") },
        { id: "settings-appearance", label: L("Tampilan", "Appearance") },
        { id: "settings-performance", label: L("Performa", "Performance") },
        { id: "settings-compression", label: L("Kompresi", "Compression") },
        { id: "settings-security", label: L("Keamanan", "Security") },
        { id: "settings-associations", label: L("Asosiasi File", "File Associations") },
        { id: "settings-windows", label: L("Integrasi Windows", "Windows Integration") },
        { id: "settings-about", label: L("Tentang", "About") },
      ],
    },
  ];
}

export const NAV_GROUPS: NavGroup[] = getNavGroups();

export interface ProgressEventPayload {
  job_id: string;
  kind: string;
  stage: string;
  current_item: string;
  bytes_processed: number;
  total_bytes: number;
  percent: number;
  eta_ms: number | null;
  cpu_usage_percent: number;
  ram_used_bytes: number;
  status: "queued" | "running" | "completed" | "cancelled" | "failed";
  message: string | null;
}

export interface SystemTelemetry {
  cpu_brand: string;
  logical_cores: number;
  total_ram_bytes: number;
  used_ram_bytes: number;
  process_ram_bytes: number;
  global_cpu_percent: number;
}

export interface FileInspection {
  path: string;
  file_name: string;
  size_bytes: number;
  claimed_extension: string | null;
  detected_format_id: string;
  detected_format_name: string;
  category: string;
  mime: string;
  magic_hex_preview: string;
  container_type: string | null;
  codec_or_subtype: string | null;
  format_version: string | null;
  extension_mismatch: boolean;
  mismatch_warning: string | null;
  header_valid: boolean;
  metadata_summary: [string, string][];
  parser_risk: string;
  viewer_available: boolean;
  editor_available: boolean;
  converter_available: boolean;
}

export interface HistoryRecord {
  id: string;
  timestamp: string;
  category: "compression" | "conversion" | "ocr" | "viewer";
  summary: string;
  path: string;
  status: "ok" | "error";
}
