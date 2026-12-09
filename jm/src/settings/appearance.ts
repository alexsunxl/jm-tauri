export type Appearance = "system" | "light" | "dark";

const STORAGE_KEY = "jm_appearance";
const systemTheme = window.matchMedia("(prefers-color-scheme: dark)");
let preference: Appearance = "system";
let lastNativeTheme: string | undefined;
let nativeUpdate: Promise<unknown> = Promise.resolve();

function applyAppearance() {
  const dark = preference === "system" ? systemTheme.matches : preference === "dark";
  document.documentElement.dataset.theme = dark ? "dark" : "light";

  const mode = preference;
  const nativeTheme = `${mode}:${dark}`;
  if (nativeTheme === lastNativeTheme) return;
  lastNativeTheme = nativeTheme;
  nativeUpdate = nativeUpdate
    .then(async () => {
      const { invoke } = await import("@tauri-apps/api/core");
      if (lastNativeTheme === nativeTheme) return invoke("app_set_appearance", { mode, dark });
    })
    .catch(() => {});
}

export function initAppearance() {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (saved === "light" || saved === "dark") preference = saved;
  } catch {}
  applyAppearance();
  systemTheme.addEventListener("change", applyAppearance);
  if (import.meta.hot) {
    import.meta.hot.dispose(() => systemTheme.removeEventListener("change", applyAppearance));
  }
}

export function getAppearance(): Appearance {
  return preference;
}

export function setAppearance(next: Appearance) {
  preference = next;
  try {
    localStorage.setItem(STORAGE_KEY, next);
  } catch {}
  applyAppearance();
}
