const normalBudget = 1_200_000;
const fadeBudget = 8 * 1024 * 1024;

/** @typedef {import('./player.js').Prefix} Prefix */
/** @typedef {import('./generated/hibari/schema').PlaybackWindowFragment['prefixes'][number]} Target */

export class Prefixes {
  /** @type {Map<number, Prefix>} */
  saved = new Map();
  pending = new AbortController();
  key = '';

  cancel() {
    this.pending.abort();
    this.key = '';
  }

  clear() {
    this.cancel();
    this.saved.clear();
  }

  /** @param {number} index */
  take(index) {
    this.cancel();
    const prefix = this.saved.get(index);
    this.saved.delete(index);
    return prefix;
  }

  /** @param {string} queue @param {string} session @param {Target[]} targets */
  update(queue, session, targets, crossfade = false) {
    const budget = crossfade ? fadeBudget : normalBudget;
    const key = JSON.stringify([queue, budget, targets.map(({ index, bytes }) => [index, bytes])]);
    if (this.key === key) return;
    this.cancel();
    this.key = key;
    this.pending = new AbortController();
    const plan = new Map(targets.map(({ index, bytes }) => [index, Number(bytes)]));
    let available = budget;
    for (const index of this.saved.keys()) {
      if (!plan.has(index)) this.saved.delete(index);
    }
    for (const [index, bytes] of plan) {
      const prefix = this.saved.get(index);
      if (!prefix) continue;
      if (prefix.data.byteLength > bytes || prefix.data.byteLength > available) this.saved.delete(index);
      else available -= prefix.data.byteLength;
    }
    this.prepare(queue, session, targets, available, this.pending.signal).catch(() => {
      if (!this.pending.signal.aborted && this.key === key) this.key = '';
    });
  }

  /** @param {string} queue @param {string} session @param {Target[]} targets @param {number} available @param {AbortSignal} signal */
  async prepare(queue, session, targets, available, signal) {
    for (const { index, bytes, entry } of targets) {
      if (signal.aborted || !available) break;
      const size = entry.size === null ? null : Number(entry.size);
      const saved = this.saved.get(index);
      const start = saved?.data.byteLength ?? 0;
      const length = Math.min(start + available, Number(bytes), saved?.size ?? Infinity);
      if (length <= start) continue;
      if (!navigator.serviceWorker?.controller && !(entry.bitrate && globalThis.MediaSource?.isTypeSupported(entry.mime))
        && !(size !== null && size <= length)) continue;
      const query = new URLSearchParams({ session, queue, index: String(index) });
      const url = `${entry.url}?${query}`;
      const response = await fetch(url, { signal, headers: { Range: `bytes=${start}-${length - 1}` } });
      if (response.status !== 206) {
        if (!signal.aborted) this.key = '';
        continue;
      }
      const data = await response.arrayBuffer();
      if (signal.aborted || data.byteLength > length - start) return;
      const total = Number(response.headers.get('Content-Range')?.split('/')[1]);
      const joined = new Uint8Array(start + data.byteLength);
      if (saved) joined.set(new Uint8Array(saved.data));
      joined.set(new Uint8Array(data), start);
      this.saved.set(index, { data: joined.buffer, size: Number.isSafeInteger(total) ? total : size });
      available -= data.byteLength;
    }
  }
}
