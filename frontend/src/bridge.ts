import { invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type { FileInspection, ProgressEventPayload, SystemTelemetry } from "./types";

export const isTauriRuntime = (): boolean =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export async function safeInvoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauriRuntime()) {
    // Browser-only preview fallback for UI verification without Tauri native runtime
    return previewFallback<T>(cmd, args);
  }
  return invoke<T>(cmd, args);
}

export async function readFileBytes(path: string): Promise<Uint8Array> {
  if (!isTauriRuntime()) return new Uint8Array(0);
  try {
    const raw = await invoke<ArrayBuffer | Uint8Array | number[]>("read_file_bytes_raw", { path });
    if (raw instanceof Uint8Array) return raw;
    if (raw instanceof ArrayBuffer) return new Uint8Array(raw);
    if (Array.isArray(raw)) return Uint8Array.from(raw);
  } catch {
    // Fall back to base64 command for smaller files if raw IPC is unavailable
  }
  const b64 = await invoke<string>("read_file_bytes_base64", { path });
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export async function pickFiles(multiple = true, filters?: { name: string; extensions: string[] }[]): Promise<string[]> {
  if (!isTauriRuntime()) return [];
  const res = await open({ multiple, filters });
  if (!res) return [];
  return Array.isArray(res) ? res : [res];
}

export async function pickDirectory(): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const res = await open({ directory: true, multiple: false });
  return typeof res === "string" ? res : null;
}

export async function pickSavePath(defaultPath?: string, filters?: { name: string; extensions: string[] }[]): Promise<string | null> {
  if (!isTauriRuntime()) return defaultPath ?? null;
  return save({ defaultPath, filters });
}

export async function subscribeProgress(cb: (ev: ProgressEventPayload) => void): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<ProgressEventPayload>("multirar://progress", (e) => cb(e.payload));
}

export function formatBytes(bytes: number): string {
  if (bytes === 0) return "0 B";
  const k = 1024;
  const sizes = ["B", "KiB", "MiB", "GiB", "TiB"];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return `${(bytes / Math.pow(k, i)).toFixed(i === 0 ? 0 : 2)} ${sizes[i]}`;
}

export function escapeHtml(s: string): string {
  return s
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

export function imageMime(path: string): string {
  const ext = path.split(".").pop()?.toLowerCase() ?? "";
  const map: Record<string, string> = {
    svg: "image/svg+xml",
    jpg: "image/jpeg",
    jpeg: "image/jpeg",
    ico: "image/x-icon",
    tif: "image/tiff",
    tiff: "image/tiff",
    webp: "image/webp",
    gif: "image/gif",
    bmp: "image/bmp",
    png: "image/png",
  };
  return map[ext] ?? "image/png";
}

export function baseName(p: string): string {
  const parts = p.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? p;
}

export async function subscribeFileDrop(h: {
  onHover: (hovering: boolean) => void;
  onDrop: (paths: string[]) => void;
}): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === "enter" || p.type === "over") h.onHover(true);
      else if (p.type === "drop") {
        h.onHover(false);
        if (p.paths.length) h.onDrop(p.paths);
      } else h.onHover(false);
    });
  }
  const over = (ev: DragEvent) => {
    ev.preventDefault();
    h.onHover(true);
  };
  const leave = () => h.onHover(false);
  const drop = (ev: DragEvent) => {
    ev.preventDefault();
    h.onHover(false);
  };
  window.addEventListener("dragover", over);
  window.addEventListener("dragleave", leave);
  window.addEventListener("drop", drop);
  return () => {
    window.removeEventListener("dragover", over);
    window.removeEventListener("dragleave", leave);
    window.removeEventListener("drop", drop);
  };
}

function previewFallback<T>(cmd: string, _args?: Record<string, unknown>): T {
  if (cmd === "get_startup_intent") {
    return { action: "dashboard", paths: [] } as unknown as T;
  }
  if (cmd === "get_telemetry") {
    const t: SystemTelemetry = {
      cpu_brand: "Web Preview (No Tauri Host)",
      logical_cores: navigator.hardwareConcurrency || 4,
      total_ram_bytes: 0,
      used_ram_bytes: 0,
      process_ram_bytes: 0,
      global_cpu_percent: 0,
    };
    return t as unknown as T;
  }
  if (cmd === "get_performance_mode") return "balanced" as unknown as T;
  if (cmd === "list_supported_formats") return [] as unknown as T;
  if (cmd === "list_extensions") return [] as unknown as T;
  if (cmd === "list_job_history") return [] as unknown as T;
  if (cmd === "get_diagnostics") return [] as unknown as T;
  if (cmd === "shell_get_status") {
    return {
      gfn_associated: false,
      classic_context_menu_registered: false,
      sparse_package_registered: false,
      registered_exe_path: null,
    } as unknown as T;
  }
  if (cmd === "detect_file") {
    return {
      path: "",
      file_name: "preview.bin",
      size_bytes: 0,
      claimed_extension: null,
      detected_format_id: "bin",
      detected_format_name: "Preview Unavailable Outside Desktop Host",
      category: "executable_lib",
      mime: "application/octet-stream",
      magic_hex_preview: "00",
      container_type: null,
      codec_or_subtype: null,
      format_version: null,
      extension_mismatch: false,
      mismatch_warning: null,
      header_valid: true,
      metadata_summary: [],
      parser_risk: "medium",
      viewer_available: false,
      editor_available: false,
      converter_available: false,
    } as unknown as FileInspection as unknown as T;
  }
  return {} as T;
}
