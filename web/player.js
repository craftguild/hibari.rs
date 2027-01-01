import { Measurements, progress } from './measurements.js';
import { Prefixes } from './prefixes.js';
import { AudioOutput } from './audio-output';

import { api, GraphError } from './graphql';
import { loadCrossfade, saveAudio, saveCrossfade } from './audio-settings';
import { Crossfade } from './crossfade';
import { QueueActions, configureQueue } from './queue-actions';
import { Stream, waitFor } from './streaming.js';

/** @typedef {import('./generated/hibari/schema').TrackFragment} Item */
/** @typedef {import('./generated/hibari/schema').QueueEntryFragment} Entry */
/** @typedef {import('./generated/hibari/schema').PlaybackWindowFragment} Queue */
/** @typedef {import('./generated/hibari/schema').AudioInput} AudioInput */
/** @typedef {{data:ArrayBuffer, size:number|null}} Prefix */

const unsupported = 'This browser does not support this format.';

/** @param {Item} item */
export function coverUrl(item) {
  return `/cover/${item.id}/${item.version}`;
}

export class Player {
  session = crypto.randomUUID();
  actions = new QueueActions(this);
  sync = Promise.resolve();
  /** @type {Queue | null} */
  queue = null;
  sequence = 0;
  /** @type {import('./generated/hibari/schema').PlaybackState} */
  state = 'STOPPED';
  prefixes = new Prefixes();
  measurements = new Measurements();
  waiting = false;
  lastReport = 0;
  crossfadeSeconds = loadCrossfade();
  retried = false;
  request = 0;
  shuffle = false;
  repeat = 'off';
  pending = false;
  audioOnly = false;

  /** @param {HTMLVideoElement} media @param {HTMLAudioElement} spare @param {() => void} changed @param {(message: string) => void} failed @param {AudioInput} settings */
  constructor(media, spare, changed, failed, settings) {
    this.settings = settings;
    navigator.serviceWorker?.register('/media-worker.js').catch(() => {});
    this.video = media;
    this.stream = new Stream(media);
    this.audio = new AudioOutput(media, changed, failed);
    this.fade = new Crossfade(this.audio, media, spare);
    this.changed = changed;
    this.failed = failed;
    this.listen(media);
    this.heartbeat = setInterval(() => {
      if (this.queue) this.report(this.state);
    }, 10000);
    this.onPageHide = () => this.close();
    addEventListener('pagehide', this.onPageHide);
    if ('mediaSession' in navigator) {
      /** @type {Array<[MediaSessionAction, () => void]>} */
      const actions = [
        ['nexttrack', () => this.move(1)], ['previoustrack', () => this.move(-1)],
        ['play', () => this.play()], ['pause', () => this.pause()], ['stop', () => this.stop()],
      ];
      for (const [action, handler] of actions) {
        try { navigator.mediaSession.setActionHandler(action, handler); } catch { /* Optional action */ }
      }
    }
  }

  get media() { return this.stream.media; }
  get seeking() { return this.stream.target !== null; }

  /** @param {HTMLMediaElement} media */
  listen(media) {
    const changed = this.changed;
    media.onplaying = () => {
      if (this.seeking) return;
      this.fade.resume();
      this.waiting = false;
      this.measurements.playing();
      this.report('PLAYING');
    };
    media.onwaiting = () => {
      if (this.state !== 'PLAYING' || media.paused || media.ended || this.waiting) return;
      this.waiting = true;
      this.fade.pause();
      if (media.seeking) this.prefixes.cancel();
      else {
        this.prefixes.clear();
        this.measurements.stall();
      }
      this.report(this.state);
    };
    media.onseeking = () => {
      if (this.seeking) return;
      this.fade.cancel();
      this.audio.reset();
      this.measurements.resume();
      this.waiting = true;
      // A seek suspends downloads but leaves the prepared next track valid.
      this.prefixes.cancel();
      this.report(this.state);
    };
    media.onseeked = () => {
      if (this.seeking) return;
      this.waiting = media.readyState < HTMLMediaElement.HAVE_FUTURE_DATA;
      this.report(this.state);
    };
    media.onpause = () => {
      if (!this.seeking && media.paused && !media.ended && this.state === 'PLAYING') {
        this.fade.pause();
        this.measurements.resume();
        this.waiting = false;
        this.prefixes.clear();
        this.report('PAUSED');
      }
    };
    media.onended = () => {
      if (this.seeking) return;
      this.fade.cancel();
      this.report('ENDED');
      if (!this.pending) this.advance();
    };
    media.onerror = () => {
      const error = media.error;
      if (!error || !media.currentSrc || this.stream.signal.aborted) return;
      const position = media.currentTime;
      const retry = error.code === MediaError.MEDIA_ERR_NETWORK ||
        (error.code === MediaError.MEDIA_ERR_DECODE && this.stream.workerUrl);
      if (retry && this.current && !this.retried && position > 0 && !this.pending) {
        this.retried = true;
        this.start(this.current, 'RECONFIGURE', performance.now(), { position, paused: this.state === 'PAUSED' });
        return;
      }
      console.warn('Playback failed', { code: error.code, reason: error.message, position, mediaId: this.current?.item.id });
      this.fail(error.code === MediaError.MEDIA_ERR_SRC_NOT_SUPPORTED ? unsupported : 'Could not play this track.');
    };
    media.ontimeupdate = () => {
      this.tryCrossfade();
      if (this.state === 'PLAYING' && performance.now() - this.lastReport >= 1000) this.report(this.state);
      else changed();
    };
  }

  /** @param {HTMLMediaElement} media */
  unlisten(media) {
    media.onplaying = media.onpause = media.onended = null;
    media.onwaiting = media.onseeking = media.onseeked = null;
    media.onerror = media.ontimeupdate = null;
  }

  pause() {
    if (this.seeking) return this.report('PAUSED');
    this.fade.pause();
    this.audio.pause();
  }

  /** @param {number} seconds */
  setCrossfade(seconds) {
    if (seconds === this.crossfadeSeconds) return;
    this.crossfadeSeconds = seconds;
    saveCrossfade(seconds);
    if (!seconds) this.fade.cancel(true);
    else this.tryCrossfade();
    this.prefixes.clear();
    this.report(this.state);
    this.changed();
  }

  tryCrossfade() {
    const { current, queue, stream } = this;
    const next = queue?.next;
    if (!this.crossfadeSeconds || this.pending || this.waiting || this.repeat === 'one' ||
        this.state !== 'PLAYING' || !current || !next || next.index === null) return;
    this.fade.start(stream, current, next, this.crossfadeSeconds,
      () => this.prefixes.take(/** @type {number} */ (next.index)),
      incoming => {
        this.unlisten(stream.media);
        this.stream = incoming;
        this.retried = false;
        this.audio.media = incoming.media;
        this.listen(incoming.media);
        this.select(next);
        this.measurements.begin('AUTOMATIC', performance.now());
        this.measurements.playing();
        this.report('PLAYING');
      }, () => this.tryCrossfade());
  }

  advance() {
    if (this.repeat === 'one' && this.current?.index != null) this.start(this.current);
      else this.move(1, 'AUTOMATIC');
  }

  get current() { return this.queue?.current; }

  dispose() {
    clearInterval(this.heartbeat);
    removeEventListener('pagehide', this.onPageHide);
    this.close();
    this.unlisten(this.video);
    this.audio.dispose();
  }

  /** @param {import('./generated/hibari/schema').LibraryInput} selection @param {string|null} selected @param {string} revision */
  async open(selection, selected, revision, fromQueue = false) {
    if (this.pending) return;
    this.fade.cancel();
    this.audio.activate();
    const request = ++this.request;
    const started = performance.now();
    this.pending = true;
    this.changed();
    try {
      const input = { session: this.session, revision, selection, selected, shuffle: selected !== null && this.shuffle, audio: this.settings };
      const { openQueue } = await api.OpenQueue({ input });
      if (request !== this.request) {
        this.release(openQueue);
        return;
      }
      this.queue = openQueue;
      this.shuffle = input.shuffle;
      if (fromQueue && this.repeat === 'one') this.repeat = 'off';
      this.audioOnly = selection.musicOnly;
      this.prefixes.clear();
      this.start(openQueue.current, 'INITIAL', started);
    } finally {
      this.pending = false;
      this.changed();
    }
  }

  toggleShuffle() {
    this.configure(this.settings, !this.shuffle, this.audioOnly).catch(error => this.failed(error.message));
  }

  /** @param {boolean} enabled */
  async setAudioOnly(enabled) {
    await this.configure(this.settings, this.shuffle, enabled);
  }

  /** @param {AudioInput} settings */
  async setAudio(settings) {
    await this.configure(settings, this.shuffle, this.audioOnly);
    saveAudio(settings);
  }

  /** @param {AudioInput} audio @param {boolean} shuffle @param {boolean} musicOnly */
  async configure(audio, shuffle, musicOnly) {
    await configureQueue(this, audio, shuffle, musicOnly);
  }

  cycleRepeat() {
    this.repeat = this.repeat === 'off' ? 'one' : this.repeat === 'one' ? 'all' : 'off';
    if (this.repeat === 'one') {
      this.fade.cancel();
      this.prefixes.clear();
    }
    this.report(this.state);
  }

  /** @param {import('./generated/hibari/schema').PlaybackState} state */
  report(state) {
    if (!this.queue || !this.current) return;
    this.state = state;
    this.lastReport = performance.now();
    const input = {
      session: this.session, queue: this.queue.id, index: this.current.index, occurrence: this.current.occurrence, sequence: String(++this.sequence), state,
      crossfadeSeconds: this.crossfadeSeconds,
      repeatAll: this.repeat === 'all', repeatOne: this.repeat === 'one',
      seeking: this.seeking || this.media.seeking, waiting: this.waiting,
      ...progress(this.media, Number(this.current.item.durationMs) / 1000),
      attempt: this.measurements.sample(),
    };
    this.sync = api.UpdatePlayback({ input }).then(({ updatePlayback: queue }) => {
      if (this.queue?.id !== input.queue || this.sequence !== Number(input.sequence)) return;
      this.queue = queue;
      if (state === 'PLAYING' && !input.seeking && !input.waiting) {
        if (queue.prefixes.length) this.prefixes.update(queue.id, this.session, queue.prefixes, this.crossfadeSeconds > 0);
        else this.prefixes.cancel();
      }
      this.changed();
    }).catch(error => {
      if (input.queue !== this.queue?.id || this.pending) return;
      if (error instanceof GraphError && error.code === 'STALE_QUEUE') this.close();
      else if (this.state !== 'ENDED') this.failed('Connection to the server lost.');
    });
    this.changed();
  }

  /** @param {number} step @param {import('./measurements.js').Reason} reason */
  move(step, reason = 'SKIP') {
    if (!this.queue || this.pending) return;
    const entry = step > 0 ? this.queue.next : this.queue.previous;
    if (entry) this.start(entry, reason);
  }

  /** @param {number} seconds */
  seek(seconds) {
    const { media, current } = this;
    if (!current) return;
    this.fade.cancel();
    if (this.seeking) {
      this.stream.target = seconds;
      return this.changed();
    }
    if (!this.stream.needsReload(current, seconds)) {
      media.currentTime = seconds;
      return this.changed();
    }
    const { playbackRate } = media;
    this.waiting = true;
    this.prefixes.cancel();
    this.audio.reset();
    this.measurements.resume();
    this.stream.release();
    const stream = new Stream(media);
    this.stream = stream;
    stream.target = seconds;
    this.report(this.state);
    stream.reopen(current, playbackRate).then(() => {
      if (stream.signal.aborted) return;
      this.waiting = false;
      if (this.state === 'PAUSED') this.report(this.state);
      else this.play();
    }).catch(() => {
      if (!stream.signal.aborted) this.fail('Could not resume playback.');
    });
  }

  reset() {
    this.prefixes.cancel();
    this.waiting = false;
    this.fade.reset();
    this.unlisten(this.media);
    this.audio.pause();
    this.audio.reset();
    this.stream.release();
    this.stream = new Stream(this.video);
    this.audio.media = this.video;
    this.listen(this.video);
  }

  stop() {
    this.reset();
    this.prefixes.clear();
    this.report('STOPPED');
  }

  close() {
    this.request++;
    if (!this.queue) return;
    this.reset();
    this.release(this.queue);
    this.queue = null;
    this.state = 'STOPPED';
    if ('mediaSession' in navigator) navigator.mediaSession.metadata = null;
    this.prefixes.clear();
    this.changed();
  }

  /** @param {Queue} queue */
  release(queue) {
    api.CloseSession({ session: this.session, queue: queue.id }, { keepalive: true }).catch(() => {});
  }

  /** @param {string} message */
  fail(message) {
    this.reset();
    this.prefixes.clear();
    this.report('FAILED');
    this.failed(message);
  }

  play() {
    if (!this.current) return;
    if (this.seeking) return this.report('PLAYING');
    if (['STOPPED', 'ENDED', 'FAILED'].includes(this.state)) {
      this.start(this.current);
      return;
    }
    const signal = this.stream.signal;
    this.audio.play(signal).catch(error => {
      if (signal.aborted || error.name === 'AbortError') return;
      if (error.name === 'NotSupportedError') return this.fail(unsupported);
      this.report('PAUSED');
      this.failed('Press Play to start playback.');
    });
  }

  /** @param {Entry} entry */
  select(entry) {
    if (!this.queue) return;
    const { current, next, prefixes } = this.queue;
    if (entry.occurrence !== current.occurrence) {
      const forward = next?.occurrence === entry.occurrence;
      const following = prefixes.find(p => p.entry.occurrence !== entry.occurrence)?.entry;
      this.queue = {
        ...this.queue, current: entry, index: entry.index,
        previous: forward ? current : null, next: forward ? following ?? null : current,
      };
    }
    if ('mediaSession' in navigator) {
      const { title, artist, album } = entry.item;
      const artwork = entry.item.hasCover ? [{ src: coverUrl(entry.item) }] : [];
      navigator.mediaSession.metadata = new MediaMetadata({ title, artist, album, artwork });
    }
  }

  /** @param {Entry} entry @param {import('./measurements.js').Reason} reason @param {number} started @param {{position:number,paused:boolean}} [resume] */
  start(entry, reason = 'AUTOMATIC', started = performance.now(), resume) {
    if (!this.queue) return;
    this.reset();
    if (!resume) this.retried = false;
    this.failed('');
    this.select(entry);
    this.measurements.begin(reason, started);
    this.report('READY');
    if (entry.profile === 'original' && !this.media.canPlayType(entry.mime)) return this.fail(unsupported);
    const prefix = entry.index === null ? undefined : this.prefixes.take(entry.index);
    if (resume) {
      const signal = this.stream.signal;
      this.restore(entry, resume, signal).catch(() => {
        if (!signal.aborted) this.fail('Could not resume playback.');
      });
      return;
    }
    this.stream.load(entry, prefix, () => this.play(), () => this.fail('Could not play this track.'));
  }

  /** @param {Entry} entry @param {{position:number,paused:boolean}} resume @param {AbortSignal} signal */
  async restore(entry, { position, paused }, signal) {
    const { media } = this;
    // A retry needs a fresh URL so the browser cannot reuse a failed partial response.
    media.src = position > 0 && (entry.bitrate || this.retried) ? entry.url + '?seekable=true' : entry.url;
    media.load();
    await waitFor(media, 'loadedmetadata', signal);
    if (position > 0) {
      media.currentTime = position;
      if (media.seeking) await waitFor(media, 'seeked', signal);
    }
    if (signal.aborted) return;
    if (paused) this.report('PAUSED');
    else this.play();
  }

}
