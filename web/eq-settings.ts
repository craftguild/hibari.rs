import type { EqExports } from "./eq-worklet";

export interface Preset {
  id: string;
  name: string;
  gains: number[];
}

export interface Definition {
  frequencies: number[];
  maxGain: number;
  step: number;
  presets: Preset[];
}

export interface Preferences {
  enabled: boolean;
  gains: number[];
  selected: string;
  saved: Preset[];
}

const key = "hibari.eq.v1";

export function readDefinition(module: WebAssembly.Module): Definition {
  const wasm = new WebAssembly.Instance(module).exports as EqExports;
  const offset = wasm.metadata();
  const bytes = new Uint8Array(wasm.memory.buffer, offset, wasm.metadata_size());
  return JSON.parse(new TextDecoder().decode(bytes));
}

export function userId(name: string) {
  return "user:" + name.trim().toLowerCase();
}

export function restore(definition: Definition): { preferences: Preferences; storageError: boolean } {
  const flat = definition.presets[0];
  const preferences: Preferences = { enabled: false, gains: flat.gains, selected: flat.id, saved: [] };
  let raw: string | null;
  try {
    raw = localStorage.getItem(key);
  } catch {
    return { preferences, storageError: true };
  }
  if (!raw) return { preferences, storageError: false };

  const valid = (gains: unknown): gains is number[] =>
    Array.isArray(gains) && gains.length === definition.frequencies.length &&
    gains.every(gain => typeof gain === "number" && Math.abs(gain) <= definition.maxGain && gain % definition.step === 0);

  try {
    const data: Partial<Preferences> = JSON.parse(raw);
    if (Array.isArray(data.saved)) {
      for (const preset of data.saved) {
        if (typeof preset?.name !== "string" || !preset.name.trim() || preset.name.length > 40 || !valid(preset.gains)) continue;
        const id = userId(preset.name);
        if (!preferences.saved.some(entry => entry.id === id)) {
          preferences.saved.push({ id, name: preset.name.trim(), gains: preset.gains });
        }
      }
    }
    if (valid(data.gains)) {
      preferences.enabled = data.enabled === true;
      preferences.gains = data.gains;
      const preset = [...definition.presets, ...preferences.saved].find(entry => entry.id === data.selected);
      preferences.selected = preset?.gains.every((gain, i) => gain === preferences.gains[i]) ? preset.id : "custom";
    }
  } catch {
    // A malformed entry can be replaced by the next valid edit.
  }
  return { preferences, storageError: false };
}

export function save(preferences: Preferences) {
  try {
    localStorage.setItem(key, JSON.stringify(preferences));
    return true;
  } catch {
    return false;
  }
}
