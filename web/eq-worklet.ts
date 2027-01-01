declare const sampleRate: number;
declare class AudioWorkletProcessor {
  readonly port: MessagePort;
}
declare function registerProcessor(name: string, processor: new (options: Options) => AudioWorkletProcessor): void;

export interface EqExports extends WebAssembly.Exports {
  memory: WebAssembly.Memory;
  metadata(): number;
  metadata_size(): number;
  initialize(rate: number): number;
  gains(): number;
  samples(): number;
  block_size(): number;
  channel_limit(): number;
  update(enabled: number): number;
  reset(): void;
  process(channels: number, frames: number): number;
}

interface Options {
  processorOptions: { module: WebAssembly.Module; gains: number[]; enabled: boolean };
}

class EqualizerProcessor extends AudioWorkletProcessor {
  private readonly wasm: EqExports;
  private readonly gains: Float32Array;
  private readonly pcm: Float32Array;
  private readonly size: number;

  constructor({ processorOptions: options }: Options) {
    super();
    this.wasm = new WebAssembly.Instance(options.module).exports as EqExports;
    if (!this.wasm.initialize(sampleRate)) throw new Error("Unsupported sample rate");
    const memory = this.wasm.memory.buffer;
    this.size = this.wasm.block_size();
    this.gains = new Float32Array(memory, this.wasm.gains(), options.gains.length);
    this.pcm = new Float32Array(memory, this.wasm.samples(), this.size * this.wasm.channel_limit());
    this.apply(options);
    this.wasm.reset();
    this.port.onmessage = ({ data }) => {
      if (data === "reset") this.wasm.reset();
      else this.apply(data);
    };
    this.port.postMessage("ready");
  }

  private apply(settings: { gains: number[]; enabled: boolean }) {
    this.gains.set(settings.gains);
    if (!this.wasm.update(Number(settings.enabled))) throw new Error("Invalid EQ settings");
  }

  process(inputs: Float32Array[][], outputs: Float32Array[][]) {
    const input = inputs[0];
    const output = outputs[0];
    if (!input.length) return true;
    const frames = input[0].length;
    for (let offset = 0; offset < frames; offset += this.size) {
      const length = Math.min(frames - offset, this.size);
      for (let channel = 0; channel < input.length; channel++) {
        const start = channel * this.size;
        for (let i = 0; i < length; i++) this.pcm[start + i] = input[channel][offset + i];
      }
      if (!this.wasm.process(input.length, length)) throw new Error("Unsupported audio layout");
      for (let channel = 0; channel < output.length; channel++) {
        const start = channel * this.size;
        for (let i = 0; i < length; i++) output[channel][offset + i] = this.pcm[start + i];
      }
    }
    return true;
  }
}

registerProcessor("hibari-eq", EqualizerProcessor);
