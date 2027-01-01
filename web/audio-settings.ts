import type { AudioInput, AudioFormat, BitrateMode } from "./generated/hibari/schema";

const key = "hibari.playback";
const mp3 = [64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
const opus = Array.from({ length: 15 }, (_, index) => 32 + index * 16);
const quality = [6, 5, 4, 3, 2, 1, 0];

export function values(format: AudioFormat, mode: BitrateMode) {
  return format === "OPUS" ? opus : mode === "FIXED" ? mp3 : quality;
}

export function audio(format: AudioFormat, mode?: BitrateMode): AudioInput {
  if (format === "ORIGINAL") return { format, mode: null, value: null };
  const selected = mode ?? (format === "MP3" ? "FIXED" : "VARIABLE");
  const value = format === "OPUS" ? 128 : selected === "FIXED" ? 192 : 2;
  return { format, mode: selected, value };
}

export function loadAudio(profile: string): AudioInput {
  try {
    const saved: AudioInput = JSON.parse(localStorage.getItem(key) ?? "null");
    if (saved?.format === "ORIGINAL") return audio("ORIGINAL");
    if ((saved?.format === "MP3" || saved?.format === "OPUS") &&
        (saved.mode === "FIXED" || saved.mode === "VARIABLE") &&
        saved.value !== null && values(saved.format, saved.mode).includes(saved.value)) {
      return saved;
    }
  } catch { /* Storage is optional. */ }
  return audio(profile === "original" ? "ORIGINAL" : profile === "opus" ? "OPUS" : "MP3");
}

export function saveAudio(settings: AudioInput) {
  try { localStorage.setItem(key, JSON.stringify(settings)); } catch { /* Keep the tab's settings. */ }
}

const crossfadeKey = "hibari.crossfade";

export function loadCrossfade() {
  try {
    const seconds = Number(localStorage.getItem(crossfadeKey));
    if (Number.isInteger(seconds) && seconds >= 1 && seconds <= 15) return seconds;
  } catch { /* Storage is optional. */ }
  return 0;
}

export function saveCrossfade(seconds: number) {
  try { localStorage.setItem(crossfadeKey, String(seconds)); } catch { /* Keep the tab's setting. */ }
}
