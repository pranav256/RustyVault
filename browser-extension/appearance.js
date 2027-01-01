export const themes = [
  "ink-lemon", "candy-cloud", "blueprint", "type-foundry",
];

export function normalizeAppearance(value) {
  return {
    theme: themes.includes(value?.theme) ? value.theme : "ink-lemon",
    dark: typeof value?.dark === "boolean" ? value.dark : true,
  };
}

export async function setupAppearance(document, storage) {
  const design = document.getElementById("design");
  const mode = document.getElementById("mode");
  const status = document.getElementById("appearance-status");
  const apply = value => {
    const appearance = normalizeAppearance(value);
    document.documentElement.dataset.theme = appearance.theme;
    document.documentElement.dataset.mode = appearance.dark ? "dark" : "light";
    design.value = appearance.theme;
    mode.value = appearance.dark ? "dark" : "light";
    return appearance;
  };
  apply(null);
  try { apply((await storage.get("appearance")).appearance); }
  catch { status.textContent = "Appearance could not be loaded. Ink & Lemon is active."; }
  const save = async () => {
    const appearance = apply({ theme: design.value, dark: mode.value === "dark" });
    try {
      await storage.set({ appearance });
      status.textContent = "Saved for this browser.";
    } catch { status.textContent = "Changed for this popup. The preference could not be saved."; }
  };
  design.addEventListener("change", save);
  mode.addEventListener("change", save);
}
