import { LibrarySortDirection, LibrarySortKey, type LibrarySortInput } from "./generated/hibari/schema";

const storageKey = "hibari.library.sort.v2";

export function loadSort(): LibrarySortInput | null {
  try {
    const saved = JSON.parse(localStorage.getItem(storageKey) ?? "null");
    if (Object.values(LibrarySortKey).includes(saved?.key) &&
        Object.values(LibrarySortDirection).includes(saved?.direction)) {
      return { key: saved.key, direction: saved.direction };
    }
  } catch { /* Storage is optional. */ }
  return null;
}

export function saveSort(sort: LibrarySortInput | null) {
  try {
    if (sort) localStorage.setItem(storageKey, JSON.stringify(sort));
    else localStorage.removeItem(storageKey);
  } catch { /* Keep the tab's settings. */ }
}
