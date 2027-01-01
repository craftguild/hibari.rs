/** @typedef {import('./generated/hibari/schema').QueueEntryFragment} Entry */

/** @param {Entry} entry */
export function supportsStreaming({ bitrate, mime }) {
  return bitrate !== null && globalThis.MediaSource?.isTypeSupported(mime);
}

/** @param {EventTarget} target @param {string} event @param {AbortSignal} signal */
export function waitFor(target, event, signal) {
  signal.throwIfAborted();
  return new Promise((resolve, reject) => {
    const abort = () => reject(signal.reason);
    target.addEventListener(event, () => {
      signal.removeEventListener('abort', abort);
      resolve(undefined);
    }, { once: true, signal });
    signal.addEventListener('abort', abort, { once: true });
  });
}

/** @param {SourceBuffer} buffer @param {BufferSource} data @param {AbortSignal} signal */
async function append(buffer, data, signal) {
  const updated = waitFor(buffer, 'updateend', signal);
  buffer.appendBuffer(data);
  await updated;
}

/** @param {HTMLMediaElement} media @param {MediaSource} source @param {Entry} entry @param {ArrayBuffer|undefined} prefix @param {AbortSignal} signal */
export async function feed(media, source, entry, prefix, signal) {
  await waitFor(source, 'sourceopen', signal);
  const buffer = source.addSourceBuffer(entry.mime);
  if (prefix?.byteLength) await append(buffer, prefix, signal);
  if (signal.aborted) return;
  const offset = prefix?.byteLength ?? 0;
  const response = await fetch(`${entry.url}?start=${offset}`, { signal });
  if (response.status === 416 && offset) {
    source.endOfStream();
    return;
  }
  if (!response.ok || !response.body) throw new Error('stream unavailable');
  const reader = response.body.getReader();
  while (!signal.aborted) {
    const { done, value } = await reader.read();
    if (done) { source.endOfStream(); return; }
    await append(buffer, value, signal);
    while (buffer.buffered.length && buffer.buffered.end(0) > media.currentTime + 60 &&
      !media.seeking && !signal.aborted) {
      await new Promise(resolve => setTimeout(resolve, 250));
    }
  }
}

/** @typedef {import('./player.js').Prefix} Prefix */

// Each element owns its request, object URL and service worker entry.
export class Stream {
  controller = new AbortController();
  sourceUrl = '';
  workerUrl = '';
  streaming = false;
  /** @type {number|null} */
  target = null;

  /** @param {HTMLMediaElement} media */
  constructor(media) {
    this.media = media;
  }

  get signal() { return this.controller.signal; }

  /** @param {Entry} entry @param {number} seconds */
  needsReload(entry, seconds) {
    const { buffered, seekable, duration } = this.media;
    if (this.streaming) {
      for (let i = 0; i < buffered.length; i++) {
        if (buffered.start(i) <= seconds && seconds <= buffered.end(i)) return false;
      }
      return true;
    }
    // Chromium clamps a finite stream with a zero-length seekable range to its start.
    return seconds > 0 && !!entry.bitrate && !this.sourceUrl && Number.isFinite(duration)
      && seekable.length > 0 && seekable.end(seekable.length - 1) === 0;
  }

  /** @param {Entry} entry @param {number} rate */
  async reopen(entry, rate) {
    const { media, signal } = this;
    media.src = entry.url + '?seekable=true';
    media.load();
    await waitFor(media, 'loadedmetadata', signal);
    media.playbackRate = rate;
    while (!Number.isFinite(media.duration) || !media.seekable.length || media.seekable.end(media.seekable.length - 1) === 0) {
      await waitFor(media, 'progress', signal);
    }
    signal.throwIfAborted();
    // A new slider input during the download or seek supersedes the previous target.
    while (this.target !== null) {
      const position = this.target;
      media.currentTime = Math.min(position, media.duration);
      if (media.seeking) await waitFor(media, 'seeked', signal);
      if (position === this.target) this.target = null;
    }
  }

  release() {
    this.controller.abort();
    if (this.workerUrl) navigator.serviceWorker?.controller?.postMessage({ release: this.workerUrl });
    this.media.pause();
    this.media.removeAttribute('src');
    this.media.load();
    if (this.sourceUrl) URL.revokeObjectURL(this.sourceUrl);
  }

  /** @param {Entry} entry @param {Prefix|undefined} prefix @param {() => void} play @param {() => void} failed */
  load(entry, prefix, play, failed) {
    if (supportsStreaming(entry)) {
      const source = new MediaSource();
      this.streaming = true;
      this.sourceUrl = URL.createObjectURL(source);
      this.media.src = this.sourceUrl;
      feed(this.media, source, entry, prefix?.data, this.signal).catch(() => {
        if (this.signal.aborted) return;
        this.streaming = false;
        this.media.src = entry.url;
        play();
      });
    } else if (prefix && prefix.data.byteLength === prefix.size) {
      this.sourceUrl = URL.createObjectURL(new Blob([prefix.data], { type: entry.mime }));
      this.media.src = this.sourceUrl;
    } else if (prefix && navigator.serviceWorker?.controller) {
      const { data, size } = prefix;
      const channel = new MessageChannel();
      this.workerUrl = new URL(entry.url, location.href).href;
      const start = () => {
        channel.port1.close();
        if (this.signal.aborted) return;
        this.media.src = entry.url;
        play();
      };
      const timer = setTimeout(start, 500);
      channel.port1.onmessage = () => {
        clearTimeout(timer);
        start();
      };
      this.signal.addEventListener('abort', () => {
        clearTimeout(timer);
        channel.port1.close();
      }, { once: true });
      try {
        navigator.serviceWorker.controller.postMessage({ url: this.workerUrl, data, size, mime: entry.mime }, [channel.port2]);
      } catch {
        clearTimeout(timer);
        channel.port1.close();
        failed();
      }
      return;
    } else {
      this.media.src = entry.url;
    }
    play();
  }
}
