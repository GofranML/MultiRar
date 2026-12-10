import { L } from "./i18n";
import sableMarkUrl from "./assets/brand/sable-mark.png";
import sableGfnUrl from "./assets/brand/sable-gfn.png";
import sableAvatarUrl from "./assets/brand/sable-avatar.png";

export type ThemeBrand = "sable";
export type ThemeMode = "light" | "dark";
export type ThemeId = "sable-light" | "sable-dark";

export interface ThemeTonePalette {
  cyan: { main: string; glow: string; bg: string; ink: string };
  gold: { main: string; glow: string; bg: string; ink: string };
  crimson: { main: string; glow: string; bg: string; ink: string };
  emerald: { main: string; glow: string; bg: string; ink: string };
}

export interface ThemeVfxConfig {
  defaultSlashAccent: string;
  gfnSlashAccent: string;
  ocrSlashAccent: string;
  embers: string[];
  tones: ThemeTonePalette;
}

export interface ThemeDefinition {
  id: ThemeId;
  brand: ThemeBrand;
  mode: ThemeMode;
  nameId: string;
  nameEn: string;
  badge: string;
  taglineId: string;
  taglineEn: string;
  swatches: [string, string, string, string];
  vfx: ThemeVfxConfig;
}

export interface ThemeBrandGroup {
  brand: ThemeBrand;
  title: string;
  codename: string;
  descId: string;
  descEn: string;
  lightId: ThemeId;
  darkId: ThemeId;
  swatches: [string, string, string, string];
}

export const SABLE_TOKENS = {
  pbtWhite: "#F2F4F8",
  planarShade: "#C8D1DF",
  deepCarbon: "#14161C",
  graphiteFrame: "#2B303D",
  forgeVermilion: "#E84A27",
  micaIndigo: "#4E5CE6",
  opticCyan: "#5CE1FF",
  darkMica: "#181B22",
  lightMica: "#F3F5F8",
} as const;

const SABLE_VFX: ThemeVfxConfig = {
  defaultSlashAccent: "#5CE1FF",
  gfnSlashAccent: "#4E5CE6",
  ocrSlashAccent: "#E84A27",
  embers: ["#5CE1FF", "#4E5CE6", "#E84A27", "#C8D1DF", "#F2F4F8"],
  tones: {
    cyan: { main: "#5CE1FF", glow: "rgba(92, 225, 255, 0.56)", bg: "#14161C", ink: "#9EEEFF" },
    gold: { main: "#E84A27", glow: "rgba(232, 74, 39, 0.55)", bg: "#2B130D", ink: "#FFAB96" },
    crimson: { main: "#E84A27", glow: "rgba(232, 74, 39, 0.58)", bg: "#34110B", ink: "#FFB09E" },
    emerald: { main: "#4E5CE6", glow: "rgba(78, 92, 230, 0.54)", bg: "#161B38", ink: "#B5BEFF" },
  },
};

export const THEME_LIST: ThemeDefinition[] = [
  {
    id: "sable-light",
    brand: "sable",
    mode: "light",
    nameId: "SABLE Mica Light",
    nameEn: "SABLE Mica Light",
    badge: "SABLE",
    taglineId: "PBT Matte White, Mica Indigo & aksen Forge Vermilion.",
    taglineEn: "PBT Matte White, Mica Indigo & Forge Vermilion accents.",
    swatches: ["#F3F5F8", "#4E5CE6", "#E84A27", "#087F9C"],
    vfx: SABLE_VFX,
  },
  {
    id: "sable-dark",
    brand: "sable",
    mode: "dark",
    nameId: "SABLE Dark Mica",
    nameEn: "SABLE Dark Mica",
    badge: "SABLE",
    taglineId: "Windows 11 Dark Mica, Titanium Graphite & Optic Ice Cyan.",
    taglineEn: "Windows 11 Dark Mica, Titanium Graphite & Optic Ice Cyan.",
    swatches: ["#181B22", "#4E5CE6", "#5CE1FF", "#E84A27"],
    vfx: SABLE_VFX,
  },
];

export const THEME_BRANDS: ThemeBrandGroup[] = [
  {
    brand: "sable",
    title: "Multi Rar · SABLE",
    codename: "THE POLYMORPHIC SOVEREIGN",
    descId: "Identitas tunggal SABLE: PBT Matte White, Mica Indigo, Forge Vermilion & Optic Ice Cyan.",
    descEn: "Unified SABLE identity: PBT Matte White, Mica Indigo, Forge Vermilion & Optic Ice Cyan.",
    lightId: "sable-light",
    darkId: "sable-dark",
    swatches: ["#4E5CE6", "#E84A27", "#5CE1FF", "#181B22"],
  },
];

const THEME_STORAGE_KEY = "multirar.theme";
const THEME_MAP = new Map<ThemeId, ThemeDefinition>(THEME_LIST.map((t) => [t.id, t]));

export function isValidThemeId(value: unknown): value is ThemeId {
  return typeof value === "string" && THEME_MAP.has(value as ThemeId);
}

export function getThemeDef(id: ThemeId): ThemeDefinition {
  return THEME_MAP.get(id) ?? THEME_LIST[1];
}

export function isDarkTheme(id: ThemeId): boolean {
  return getThemeDef(id).mode === "dark";
}

export function toggleThemeMode(id: ThemeId): ThemeId {
  return getThemeDef(id).mode === "dark" ? "sable-light" : "sable-dark";
}

export function switchThemeBrand(currentId: ThemeId, _brand: ThemeBrand): ThemeId {
  return getThemeDef(currentId).mode === "dark" ? "sable-dark" : "sable-light";
}

export function loadSavedTheme(): ThemeId {
  try {
    const saved = localStorage.getItem(THEME_STORAGE_KEY);
    if (isValidThemeId(saved)) return saved;
    if (typeof saved === "string") {
      if (saved.endsWith("-light")) return "sable-light";
      if (saved.endsWith("-dark")) return "sable-dark";
    }
  } catch {
    // ignore storage errors
  }
  const prefersDark = typeof window !== "undefined" && window.matchMedia("(prefers-color-scheme: dark)").matches;
  return prefersDark ? "sable-dark" : "sable-light";
}

export function saveTheme(id: ThemeId): void {
  try {
    localStorage.setItem(THEME_STORAGE_KEY, id);
  } catch {
    // ignore storage errors
  }
}

export function getThemeDisplayName(id: ThemeId): string {
  const def = getThemeDef(id);
  return L(def.nameId, def.nameEn);
}

export function getSableAvatarUrl(): string {
  return sableAvatarUrl;
}

export function getSableMarkUrl(): string {
  return sableMarkUrl;
}

export function getSableGfnUrl(): string {
  return sableGfnUrl;
}

export function renderThemeBrandMark(_brand: ThemeBrand = "sable", size = 26, extraClass = ""): string {
  return `<img src="${sableMarkUrl}" width="${size}" height="${size}" alt="Multi Rar SABLE" class="sable-logo shrink-0 object-contain select-none ${extraClass}" draggable="false" />`;
}

export function renderThemeGfnEmblem(_brand: ThemeBrand = "sable", size = 44): string {
  return `<img src="${sableGfnUrl}" width="${size}" height="${size}" alt=".gfn SABLE" class="sable-logo shrink-0 object-contain select-none" draggable="false" />`;
}

export function renderSableAvatar(size = 64, extraClass = ""): string {
  return `<img src="${sableAvatarUrl}" width="${size}" height="${size}" alt="SABLE" class="sable-avatar shrink-0 object-contain select-none ${extraClass}" draggable="false" />`;
}
