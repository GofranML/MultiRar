import type { NavId } from "./types";
import type { AppRuntimeContext } from "./views/home";

export interface ModeTab {
  id: NavId;
  label: string;
}

export function modeTabs(items: ModeTab[], active: NavId): string {
  return `<div class="ui-segmented mb-4" role="tablist">${items
    .map(
      (t) =>
        `<button role="tab" class="ui-seg" data-mode-tab="${t.id}" data-active="${t.id === active}" aria-selected="${t.id === active}">${t.label}</button>`
    )
    .join("")}</div>`;
}

export function bindModeTabs(root: HTMLElement, ctx: AppRuntimeContext): void {
  root.querySelectorAll<HTMLElement>("[data-mode-tab]").forEach((b) => {
    b.addEventListener("click", () => ctx.navigate(b.dataset.modeTab as NavId));
  });
}
