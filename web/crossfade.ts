import type { AudioOutput } from "./audio-output";
import type { QueueEntryFragment } from "./generated/hibari/schema";
import { Stream } from "./streaming.js";
import type { Prefix } from "./player.js";

type Entry = QueueEntryFragment;

function duration(entry: Entry, media?: HTMLMediaElement) {
  if (media && Number.isFinite(media.duration) && media.duration > 0) return media.duration;
  return Number(entry.item.durationMs) / 1000;
}

export class Crossfade {
  private incoming?: Stream;
  private outgoing?: Stream;
  private timer?: number;
  private wakeup?: number;
  private started = 0;
  private elapsed = 0;
  private length = 0;
  private fadeIn = 0;
  private from?: GainNode;
  private to?: GainNode;

  constructor(private readonly audio: AudioOutput, private readonly video: HTMLVideoElement, private readonly spare: HTMLAudioElement) {}

  get busy() { return Boolean(this.incoming || this.outgoing); }

  // Both neighboring overlaps count against the current track's half-duration limit.
  window(seconds: number, current: Entry, next: Entry, media: HTMLMediaElement) {
    if (!seconds || current.video || next.video || current.item.id === next.item.id) return 0;
    const available = duration(current, media) / 2 - this.fadeIn;
    return Math.max(0, Math.min(seconds, available, duration(next) / 2));
  }

  start(stream: Stream, current: Entry, next: Entry, seconds: number, takePrefix: () => Prefix | undefined,
    promote: (stream: Stream) => void, recheck: () => void) {
    const media = stream.media;
    const length = this.window(seconds, current, next, media);
    if (this.busy || !length || media.paused || media.seeking || media.ended) return;
    const remaining = duration(current, media) - media.currentTime;
    window.clearTimeout(this.wakeup);
    if (remaining > length) {
      const delay = (remaining - length) / media.playbackRate;
      this.wakeup = window.setTimeout(recheck, Math.max(10, delay * 1000));
      return;
    }
    if (remaining <= 0.05) return;

    const other = media === this.video ? this.spare : this.video;
    if (next.profile === "original" && !other.canPlayType(next.mime)) return;
    const from = this.audio.channel(media);
    const to = this.audio.channel(other);
    if (!from || !to) return;
    const incoming = new Stream(other);
    this.incoming = incoming;
    this.from = from;
    this.to = to;
    this.setGain(to, 0);
    const abort = () => {
      if (this.incoming === incoming) this.cancel();
    };
    const play = async () => {
      try {
        await other.play();
        if (incoming.signal.aborted) return;
        const left = duration(current, media) - media.currentTime;
        if (stream.signal.aborted || media.paused || media.ended || media.seeking || left <= 0) {
          abort();
          return;
        }
        this.length = Math.min(length, left, duration(next, other) / 2);
        if (this.length <= 0) {
          abort();
          return;
        }
        this.incoming = undefined;
        this.outgoing = stream;
        this.elapsed = 0;
        this.fadeIn = this.length;
        this.resume();
        promote(incoming);
      } catch {
        abort();
      }
    };
    incoming.load(next, takePrefix(), play, abort);
  }

  private setGain(channel: GainNode, value: number, target = value, seconds = 0) {
    const now = channel.context.currentTime;
    const gain = channel.gain;
    gain.cancelScheduledValues(now);
    gain.setValueAtTime(value, now);
    if (seconds) gain.linearRampToValueAtTime(target, now + seconds);
  }

  pause() {
    window.clearTimeout(this.wakeup);
    if (this.incoming) this.cancel();
    if (!this.outgoing || !this.from || !this.to || this.timer === undefined) return;
    this.elapsed = Math.min(this.length, this.elapsed + this.from.context.currentTime - this.started);
    window.clearTimeout(this.timer);
    this.timer = undefined;
    this.outgoing.media.pause();
    const progress = this.elapsed / this.length;
    this.setGain(this.from, 1 - progress);
    this.setGain(this.to, progress);
  }

  resume() {
    if (!this.outgoing || !this.from || !this.to || this.timer !== undefined) return;
    const left = this.length - this.elapsed;
    if (left <= 0 || this.outgoing.media.ended) return this.cancel();
    if (this.outgoing.media.paused) {
      const previous = this.outgoing;
      void previous.media.play().catch(() => {
        if (this.outgoing === previous) this.cancel();
      });
    }
    const progress = this.elapsed / this.length;
    this.started = this.from.context.currentTime;
    this.setGain(this.from, 1 - progress, 0, left);
    this.setGain(this.to, progress, 1, left);
    this.timer = window.setTimeout(() => this.cancel(), left * 1000);
  }

  cancel(soft = false) {
    window.clearTimeout(this.wakeup);
    if (soft && this.outgoing && !this.outgoing.media.paused && this.from && this.to && this.timer !== undefined) {
      const progress = Math.min(1, (this.elapsed + this.from.context.currentTime - this.started) / this.length);
      this.setGain(this.from, 1 - progress, 0, 0.06);
      this.setGain(this.to, progress, 1, 0.06);
      window.clearTimeout(this.timer);
      this.timer = window.setTimeout(() => this.cancel(), 60);
      return;
    }
    window.clearTimeout(this.timer);
    this.timer = undefined;
    this.incoming?.release();
    this.incoming = undefined;
    if (this.outgoing && this.from && this.to) {
      this.outgoing.release();
      this.setGain(this.from, 0);
      this.setGain(this.to, 1);
    }
    this.outgoing = undefined;
  }

  reset() {
    this.cancel();
    this.fadeIn = 0;
    if (this.from && this.to) {
      const primary = this.audio.channel(this.video);
      this.setGain(this.from, this.from === primary ? 1 : 0);
      this.setGain(this.to, this.to === primary ? 1 : 0);
    }
  }
}
