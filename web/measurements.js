/** @typedef {import('./generated/hibari/schema').StartReason} Reason */

export class Measurements {
  id = 0;
  /** @type {Reason} */
  reason = 'INITIAL';
  started = 0;
  /** @type {number|null} */
  start_ms = null;
  stalls = 0;
  stall_ms = 0;
  /** @type {number|null} */
  waiting = null;

  /** @param {Reason} reason @param {number} started */
  begin(reason, started) {
    this.id++;
    this.reason = reason;
    this.started = started;
    this.start_ms = null;
    this.stalls = this.stall_ms = 0;
    this.waiting = null;
  }

  stall() {
    if (this.waiting !== null || this.start_ms === null) return;
    this.waiting = performance.now();
    this.stalls++;
  }

  resume() {
    if (this.waiting === null) return;
    this.stall_ms += Math.round(performance.now() - this.waiting);
    this.waiting = null;
  }

  playing() {
    this.start_ms ??= Math.round(performance.now() - this.started);
    this.resume();
  }

  sample() {
    const { id, reason, start_ms, stalls, stall_ms } = this;
    return {
      id: String(id), reason, startMs: start_ms === null ? null : String(start_ms),
      stalls: String(stalls), stallMs: String(stall_ms),
    };
  }
}

/** @param {HTMLMediaElement} media @param {number} duration */
export function progress(media, duration) {
  const position = media.currentTime;
  let ahead = 0;
  for (let i = 0; i < media.buffered.length; i++) {
    if (media.buffered.start(i) <= position && position <= media.buffered.end(i)) {
      ahead = media.buffered.end(i) - position;
      break;
    }
  }
  const end = Number.isFinite(media.duration) ? media.duration : duration;
  const complete = end > 0 && position + ahead >= end - 0.05;
  const positionMs = Math.round(position * 1000);
  const durationMs = Math.round(end * 1000);
  return {
    positionMs: String(positionMs),
    durationMs: end > 0 ? String(durationMs) : null,
    aheadMs: String(Math.max(0, complete ? durationMs - positionMs : Math.round(ahead * 1000))),
  };
}
