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

export const NAV_GROUPS: NavGroup[] = [
  {
    group: "Home",
    items: [
      { id: "dashboard", label: "Dashboard" },
      { id: "recent", label: "Recent Files" },
      { id: "favorites", label: "Favorites" },
      { id: "history", label: "Processing History" },
    ],
  },
  {
    group: "Compression",
    items: [
      { id: "compress", label: "Compress File" },
      { id: "extract", label: "Extract Archive" },
      { id: "gfn-archive", label: "GFN Vault", badge: "PQC" },
      { id: "archive-manager", label: "Archive Explorer" },
    ],
  },
  {
    group: "Conversion",
    items: [
      { id: "converter", label: "File Converter" },
      { id: "batch-converter", label: "Batch Converter" },
      { id: "conversion-history", label: "Conversion History" },
    ],
  },
  {
    group: "Viewer & Editor",
    items: [
      { id: "view-pdf", label: "PDF Reader & Edit", badge: "PDF" },
      { id: "view-documents", label: "Documents" },
      { id: "view-images", label: "Images" },
      { id: "view-videos", label: "Videos" },
      { id: "view-audio", label: "Audio" },
      { id: "view-text", label: "Text Editor" },
    ],
  },
  {
    group: "OCR Converter",
    items: [
      { id: "ocr-workspace", label: "OCR to Word / Excel" },
      { id: "batch-ocr", label: "Batch OCR Convert" },
      { id: "ocr-history", label: "OCR History" },
    ],
  },
  {
    group: "Settings",
    items: [
      { id: "settings-general", label: "General" },
      { id: "settings-appearance", label: "Appearance" },
      { id: "settings-performance", label: "Performance" },
      { id: "settings-compression", label: "Compression" },
      { id: "settings-security", label: "Security" },
      { id: "settings-associations", label: "File Associations" },
      { id: "settings-windows", label: "Windows Integration" },
      { id: "settings-about", label: "About" },
    ],
  },
];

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
