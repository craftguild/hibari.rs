import { readDefinition, restore, save, type Definition, type Preferences } from "./eq-settings";

const unavailable = "EQ unavailable. Playing without EQ.";

export class AudioOutput {
  definition?: Definition;
  preferences?: Preferences;
  storageError = false;
  error = "";
  volume = 100;
  private lastVolume = 100;
  private readonly lifetime = new AbortController();
  private readonly module: Promise<WebAssembly.Module | null>;
  private context?: AudioContext;
  private node?: AudioWorkletNode;
  private readonly sources = new Map<HTMLMediaElement, MediaElementAudioSourceNode>();
  private readonly channels = new Map<HTMLMediaElement, GainNode>();
  private gain?: GainNode;
  private initializing?: Promise<void>;
  private interrupted = false;

  constructor(
    public media: HTMLMediaElement,
    private readonly changed: () => void,
    private readonly failed: (message: string) => void,
  ) {
    this.module = this.load();
    document.addEventListener("visibilitychange", this.onVisibility, { signal: this.lifetime.signal });
  }

  private async load() {
    try {
      const module = await WebAssembly.compileStreaming(fetch("/eq.wasm", { signal: this.lifetime.signal }));
      this.definition = readDefinition(module);
      const { preferences, storageError } = restore(this.definition);
      this.preferences = preferences;
      this.storageError = storageError;
      this.changed();
      return module;
    } catch {
      this.fallback();
      return null;
    }
  }

  get sampleRate() {
    return this.context?.sampleRate;
  }

  setVolume(percent: number) {
    this.volume = percent;
    if (percent > 0) this.lastVolume = percent;
    if (this.gain) {
      this.gain.gain.setTargetAtTime(percent / 100, this.gain.context.currentTime, 0.005);
    } else if (this.error) {
      this.applyNativeVolume();
    }
    this.changed();
  }

  toggleMute() {
    this.setVolume(this.volume === 0 ? this.lastVolume : 0);
  }

  private applyNativeVolume() {
    this.media.volume = this.volume / 100;
    this.media.muted = this.volume === 0;
  }

  update(preferences: Preferences) {
    this.preferences = preferences;
    this.storageError = !save(preferences);
    this.sendSettings();
    this.changed();
  }

  private sendSettings() {
    if (!this.node || !this.preferences) return;
    const { enabled, gains } = this.preferences;
    this.node.port.postMessage({ enabled, gains });
  }

  // Start the context during the user gesture, before the asynchronous queue request.
  activate() {
    if (this.error || this.lifetime.signal.aborted) return;
    if (!this.context) {
      try {
        const context = new AudioContext({ latencyHint: "interactive" });
        this.context = context;
        context.onstatechange = this.onState;
        this.initializing = this.initialize(context);
      } catch {
        this.fallback();
        return;
      }
    }
    if (this.context.state !== "running") void this.context.resume().catch(() => {});
  }

  private async initialize(context: AudioContext) {
    let timer: number | undefined;
    const timeout = new Promise<void>((_, reject) => {
      timer = window.setTimeout(() => reject(new Error("EQ initialization timed out")), 5000);
    });
    try {
      await Promise.race([this.connect(context), timeout]);
    } catch {
      this.fallback();
    } finally {
      window.clearTimeout(timer);
    }
  }

  private async connect(context: AudioContext) {
    const signal = this.lifetime.signal;
    const [module] = await Promise.all([this.module, context.audioWorklet.addModule("/eq-worklet.js")]);
    if (!module || !this.preferences || this.error || signal.aborted) return;
    const { gains, enabled } = this.preferences;
    const node = new AudioWorkletNode(context, "hibari-eq", {
      channelCountMode: "max",
      processorOptions: { module, gains, enabled },
    });
    this.node = node;
    await new Promise<void>((resolve, reject) => {
      node.addEventListener("processorerror", () => reject(new Error("EQ processor failed")), { once: true });
      node.port.onmessage = () => resolve();
      signal.addEventListener("abort", () => resolve(), { once: true });
    });
    if (this.error || signal.aborted) return;
    node.addEventListener("processorerror", () => this.fallback(), { once: true });
    this.sendSettings();
    const gain = context.createGain();
    gain.gain.value = this.volume / 100;
    gain.connect(context.destination);
    node.connect(gain);
    this.gain = gain;
    this.connectSource(this.media);
    this.changed();
  }

  private connectSource(media: HTMLMediaElement) {
    const source = this.context!.createMediaElementSource(media);
    this.sources.set(media, source);
    source.connect(this.node ?? this.gain!);
    return source;
  }

  // Keep the single-source path until a second track is needed.
  channel(media: HTMLMediaElement) {
    const current = this.channels.get(media);
    if (current) return current;
    if (!this.context || !this.gain || this.context.state !== "running") return;
    const source = this.sources.get(media) ?? this.connectSource(media);
    const channel = this.context.createGain();
    channel.gain.value = media === this.media ? 1 : 0;
    source.disconnect();
    source.connect(channel);
    channel.connect(this.node ?? this.gain);
    this.channels.set(media, channel);
    return channel;
  }

  private fallback() {
    if (this.error || this.lifetime.signal.aborted) return;
    this.error = unavailable;
    this.node?.disconnect();
    this.node?.port.close();
    this.node = undefined;
    if (this.sources.size && this.gain) {
      for (const [media, source] of this.sources) {
        const output = this.channels.get(media) ?? source;
        output.disconnect();
        output.connect(this.gain);
      }
    } else {
      this.closeContext();
      this.applyNativeVolume();
    }
    this.changed();
  }

  async play(signal: AbortSignal) {
    this.interrupted = false;
    this.activate();
    await this.initializing;
    if (signal.aborted) return;
    if (this.context && this.context.state !== "running") {
      await this.context.resume();
      if (signal.aborted) return;
    }
    await this.media.play();
  }

  pause() {
    this.interrupted = false;
    this.media.pause();
  }

  reset() {
    this.interrupted = false;
    this.node?.port.postMessage("reset");
  }

  private readonly onState = () => {
    const state = this.context?.state;
    if (!this.sources.size || !state) return;
    if (state !== "running") {
      if (!this.media.paused && !this.media.ended) {
        this.interrupted = true;
        this.media.pause();
      }
    } else if (this.interrupted) {
      this.interrupted = false;
      void this.media.play().catch(error => {
        if (error.name !== "AbortError") this.failed("Press Play to resume playback.");
      });
    }
  };

  private readonly onVisibility = () => {
    if (!document.hidden && this.interrupted) {
      void this.context?.resume().catch(() => this.failed("Press Play to resume playback."));
    }
  };

  private closeContext() {
    if (!this.context) return;
    this.context.onstatechange = null;
    void this.context.close().catch(() => {});
    this.context = undefined;
  }

  dispose() {
    this.lifetime.abort();
    for (const source of this.sources.values()) source.disconnect();
    for (const channel of this.channels.values()) channel.disconnect();
    this.node?.disconnect();
    this.gain?.disconnect();
    this.node?.port.close();
    this.closeContext();
  }
}
