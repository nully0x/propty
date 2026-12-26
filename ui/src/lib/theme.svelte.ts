export type ThemeChoice = 'system' | 'light' | 'dark';

const storageKey = 'propty-theme';

export const theme = $state<{ choice: ThemeChoice }>({ choice: 'system' });

/** Applies the saved choice. Call once before the app mounts. */
export function initTheme(): void {
  let saved: string | null = null;
  try {
    saved = localStorage.getItem(storageKey);
  } catch {
    // Storage is unavailable; the system setting stays in use.
  }
  setTheme(saved === 'light' || saved === 'dark' ? saved : 'system');
}

export function setTheme(choice: ThemeChoice): void {
  theme.choice = choice;
  if (choice === 'system') {
    delete document.documentElement.dataset.theme;
  } else {
    document.documentElement.dataset.theme = choice;
  }
  try {
    localStorage.setItem(storageKey, choice);
  } catch {
    // Storage is unavailable; the choice lasts for this page only.
  }
}
