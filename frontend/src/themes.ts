import { L } from "./i18n";
import { brandMarkSvg } from "./motion";
import sableMarkUrl from "./assets/brand/sable-mark.png";
import sableGfnUrl from "./assets/brand/sable-gfn.png";
import vesperMarkUrl from "./assets/brand/vesper-mark.svg";
import vesperGfnUrl from "./assets/brand/vesper-gfn.svg";

export type ThemeBrand = "classic" | "sable" | "vesper";
export type ThemeMode = "light" | "dark";
export type ThemeId =
  | "multirar-light"
  | "multirar-dark"
  | "sable-light"
  | "sable-dark"
  | "vesper-light"
  | "vesper-dark";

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

const CLASSIC_VFX: ThemeVfxConfig = {
  defaultSlashAccent: "#00d2ff",
  gfnSlashAccent: "#ffb800",
  ocrSlashAccent: "#10e58c",
  embers: ["#00d2ff", "#38bdf8", "#ffb800", "#ff3355", "#14f1c6"],
  tones: {
    cyan: { main: "#00d2ff", glow: "rgba(0, 210, 255, 0.55)", bg: "#06253a", ink: "#7ae9ff" },
    gold: { main: "#ffb800", glow: "rgba(255, 184, 0, 0.55)", bg: "#311e04", ink: "#ffe082" },
    crimson: { main: "#ff3355", glow: "rgba(255, 51, 85, 0.55)", bg: "#380814", ink: "#ff99ab" },
    emerald: { main: "#10e58c", glow: "rgba(16, 229, 140, 0.52)", bg: "#042c1d", ink: "#7ff7c2" },
  },
};

const SABLE_VFX: ThemeVfxConfig = {
  defaultSlashAccent: "#5CE1FF",
  gfnSlashAccent: "#4E5CE6",
  ocrSlashAccent: "#E84A27",
  embers: ["#5CE1FF", "#4E5CE6", "#E84A27", "#C8D1DF", "#F2F4F8"],
  tones: {
    cyan: { main: "#5CE1FF", glow: "rgba(92, 225, 255, 0.52)", bg: "#14161C", ink: "#9EEEFF" },
    gold: { main: "#E84A27", glow: "rgba(232, 74, 39, 0.55)", bg: "#2B130D", ink: "#FFAB96" },
    crimson: { main: "#E84A27", glow: "rgba(232, 74, 39, 0.58)", bg: "#34110B", ink: "#FFB09E" },
    emerald: { main: "#4E5CE6", glow: "rgba(78, 92, 230, 0.52)", bg: "#161B38", ink: "#B5BEFF" },
  },
};

const VESPER_VFX: ThemeVfxConfig = {
  defaultSlashAccent: "#9D00FF",
  gfnSlashAccent: "#FFB800",
  ocrSlashAccent: "#00E5FF",
  embers: ["#9D00FF", "#FF007A", "#00E5FF", "#FFB800", "#C084FC"],
  tones: {
    cyan: { main: "#00E5FF", glow: "rgba(0, 229, 255, 0.55)", bg: "#0A1B26", ink: "#8CF2FF" },
    gold: { main: "#FFB800", glow: "rgba(255, 184, 0, 0.55)", bg: "#2B1D05", ink: "#FFE08A" },
    crimson: { main: "#FF007A", glow: "rgba(255, 0, 122, 0.55)", bg: "#33071E", ink: "#FF8FC4" },
    emerald: { main: "#9D00FF", glow: "rgba(157, 0, 255, 0.55)", bg: "#1E0836", ink: "#DB9EFF" },
  },
};

export const THEME_LIST: ThemeDefinition[] = [
  {
    id: "multirar-light",
    brand: "classic",
    mode: "light",
    nameId: "Multi Rar Klasik (Terang)",
    nameEn: "Multi Rar Classic (Light)",
    badge: "CLASSIC",
    taglineId: "Studio presisi cerah dengan aksen Cobalt & Teal.",
    taglineEn: "Crisp daylight studio with Cobalt & Teal accents.",
    swatches: ["#f4f6fa", "#0066cc", "#0f766e", "#b45309"],
    vfx: CLASSIC_VFX,
  },
  {
    id: "multirar-dark",
    brand: "classic",
    mode: "dark",
    nameId: "Multi Rar Klasik (Gelap)",
    nameEn: "Multi Rar Classic (Dark)",
    badge: "CLASSIC",
    taglineId: "Kanvas slate gelap dengan aksen Sakuga Cyan.",
    taglineEn: "Deep slate studio with Sakuga Cyan accents.",
    swatches: ["#0e121b", "#0a6ee8", "#0e8277", "#00d2ff"],
    vfx: CLASSIC_VFX,
  },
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
    taglineId: "Windows 11 Dark Mica, Titanium Graphite & Optic Cyan.",
    taglineEn: "Windows 11 Dark Mica, Titanium Graphite & Optic Cyan.",
    swatches: ["#181B22", "#4E5CE6", "#5CE1FF", "#E84A27"],
    vfx: SABLE_VFX,
  },
  {
    id: "vesper-light",
    brand: "vesper",
    mode: "light",
    nameId: "VESPER Prism Light",
    nameEn: "VESPER Prism Light",
    badge: "VESPER",
    taglineId: "Kanvas terang bersih dengan energi Ultra Violet & Magenta.",
    taglineEn: "Crisp light canvas with Ultra Violet & Magenta energy.",
    swatches: ["#F4F5F8", "#8500DB", "#D40066", "#FFB800"],
    vfx: VESPER_VFX,
  },
  {
    id: "vesper-dark",
    brand: "vesper",
    mode: "dark",
    nameId: "VESPER Obsidian Dark",
    nameEn: "VESPER Obsidian Dark",
    badge: "VESPER",
    taglineId: "Obsidian Armor, Ultra Violet Rim, Neon Magenta & Solar Amber.",
    taglineEn: "Obsidian Armor, Ultra Violet Rim, Neon Magenta & Solar Amber.",
    swatches: ["#12141A", "#9D00FF", "#FF007A", "#00E5FF"],
    vfx: VESPER_VFX,
  },
];

export const THEME_BRANDS: ThemeBrandGroup[] = [
  {
    brand: "classic",
    title: "Multi Rar Classic",
    codename: "PRECISION STUDIO",
    descId: "Palet bawaan bersih dengan aksen Cobalt Blue dan Sakuga Cyan.",
    descEn: "Default precision palette with Cobalt Blue and Sakuga Cyan.",
    lightId: "multirar-light",
    darkId: "multirar-dark",
    swatches: ["#0066cc", "#0f766e", "#00d2ff", "#151a24"],
  },
  {
    brand: "sable",
    title: "SABLE",
    codename: "THE POLYMORPHIC SOVEREIGN",
    descId: "Identitas SABLE: PBT Matte White, Mica Indigo, Forge Vermilion & Optic Ice Cyan.",
    descEn: "SABLE identity: PBT Matte White, Mica Indigo, Forge Vermilion & Optic Ice Cyan.",
    lightId: "sable-light",
    darkId: "sable-dark",
    swatches: ["#4E5CE6", "#E84A27", "#5CE1FF", "#181B22"],
  },
  {
    brand: "vesper",
    title: "GFN-02 VESPER",
    codename: "THE ARCH-WEAVER",
    descId: "Identitas VESPER: Obsidian Black, Ultra Violet, Neon Magenta, Solar Amber & Electric Cyan.",
    descEn: "VESPER identity: Obsidian Black, Ultra Violet, Neon Magenta, Solar Amber & Electric Cyan.",
    lightId: "vesper-light",
    darkId: "vesper-dark",
    swatches: ["#9D00FF", "#FF007A", "#FFB800", "#00E5FF"],
  },
];

const THEME_STORAGE_KEY = "multirar.theme";
const THEME_MAP = new Map<ThemeId, ThemeDefinition>(THEME_LIST.map((t) => [t.id, t]));

export function isValidThemeId(value: unknown): value is ThemeId {
  return typeof value === "string" && THEME_MAP.has(value as ThemeId);
}

export function getThemeDef(id: ThemeId): ThemeDefinition {
  return THEME_MAP.get(id) ?? THEME_LIST[0];
}

export function isDarkTheme(id: ThemeId): boolean {
  return getThemeDef(id).mode === "dark";
}

export function toggleThemeMode(id: ThemeId): ThemeId {
  const current = getThemeDef(id);
  const group = THEME_BRANDS.find((b) => b.brand === current.brand) ?? THEME_BRANDS[0];
  return current.mode === "dark" ? group.lightId : group.darkId;
}

export function switchThemeBrand(currentId: ThemeId, brand: ThemeBrand): ThemeId {
  const mode = getThemeDef(currentId).mode;
  const group = THEME_BRANDS.find((b) => b.brand === brand) ?? THEME_BRANDS[0];
  return mode === "dark" ? group.darkId : group.lightId;
}

export function loadSavedTheme(): ThemeId {
  try {
    const saved = localStorage.getItem(THEME_STORAGE_KEY);
    if (isValidThemeId(saved)) return saved;
  } catch {
    // ignore storage errors
  }
  const prefersDark = typeof window !== "undefined" && window.matchMedia("(prefers-color-scheme: dark)").matches;
  return prefersDark ? "multirar-dark" : "multirar-light";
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

export function renderThemeBrandMark(brand: ThemeBrand, size = 26, extraClass = ""): string {
  if (brand === "sable") {
    return `<img src="${sableMarkUrl}" width="${size}" height="${size}" alt="MultiRar SABLE" class="sable-logo shrink-0 object-contain select-none ${extraClass}" draggable="false" />`;
  }
  if (brand === "vesper") {
    return `<img src="${vesperMarkUrl}" width="${size}" height="${size}" alt="MultiRar VESPER" class="vesper-logo shrink-0 object-contain select-none ${extraClass}" draggable="false" />`;
  }
  return `<span class="inline-flex shrink-0 ${extraClass}">${brandMarkSvg(size)}</span>`;
}

export function renderThemeGfnEmblem(brand: ThemeBrand, size = 44): string {
  if (brand === "sable") {
    return `<img src="${sableGfnUrl}" width="${size}" height="${size}" alt=".gfn SABLE" class="sable-logo shrink-0 object-contain select-none" draggable="false" />`;
  }
  if (brand === "vesper") {
    return `<img src="${vesperGfnUrl}" width="${size}" height="${size}" alt=".gfn VESPER" class="vesper-logo shrink-0 object-contain select-none" draggable="false" />`;
  }
  return brandMarkSvg(size);
}
