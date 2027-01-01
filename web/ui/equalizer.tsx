import { AudioLines } from "lucide-react";
import { useRef } from "react";
import type { AudioOutput } from "../audio-output";
import type { Definition, Preferences } from "../eq-settings";
import { Dialog } from "./dialog";
import { EqPresets } from "./eq-presets";
import { Toggle } from "./fields";

function frequencyLabel(hz: number) {
  return hz >= 1000 ? hz / 1000 + "k" : String(Math.round(hz));
}

function BandControls({ output, definition, settings, sampleRate }: {
  output: AudioOutput;
  definition: Definition;
  settings: Preferences;
  sampleRate?: number;
}) {
  const { frequencies, step, maxGain } = definition;
  const rate = sampleRate ?? Infinity;
  const ticks = [maxGain, maxGain / 2, 0, -maxGain / 2, -maxGain];

  function change(index: number, gain: number) {
    const gains = settings.gains.slice();
    gains[index] = gain;
    output.update({ ...settings, gains, selected: "custom" });
  }

  return (
    <div className="relative -mx-1 grid grid-cols-10 pl-7 min-[360px]:mx-0 min-[360px]:pl-12">
      {/* Align the scale with the thumb centers, leaving space for the frequency labels below. */}
      <div aria-hidden className="pointer-events-none absolute inset-x-0 top-2 bottom-8 flex flex-col justify-between tabular-nums">
        {ticks.map(db => (
          <div key={db} className="flex h-0 items-center gap-2 text-slate-500">
            <span className="w-5 text-right min-[360px]:w-10">
              {db > 0 ? "+" : ""}{db}<span className="hidden min-[360px]:inline"> dB</span>
            </span>
            <span className={db === 0 ? "h-px flex-1 bg-slate-300" : "h-px flex-1 bg-slate-200"} />
          </div>
        ))}
      </div>
      <span aria-hidden className="absolute bottom-0 left-0 w-5 text-right text-slate-500 min-[360px]:hidden">dB</span>
      {frequencies.map((hz, index) => (
        <label key={hz} className="relative flex min-w-0 flex-col items-center gap-2 text-slate-500 focus-within:text-violet-700 has-disabled:opacity-40">
          <input
            type="range"
            className="h-[11.5rem] w-full min-w-0 accent-violet-600 [writing-mode:vertical-lr] [direction:rtl]"
            aria-label={hz + " Hz"}
            aria-valuetext={settings.gains[index] + " dB"}
            title={settings.gains[index] + " dB"}
            min={-maxGain}
            max={maxGain}
            step={step}
            value={settings.gains[index]}
            disabled={hz >= rate / 2}
            onChange={event => change(index, event.target.valueAsNumber)}
          />
          <span>{frequencyLabel(hz)}</span>
        </label>
      ))}
    </div>
  );
}

export interface EqualizerProps {
  output?: AudioOutput;
  definition?: Definition;
  preferences?: Preferences;
  sampleRate?: number;
  error?: string;
  storageError?: boolean;
}

export function Equalizer({ output, definition, preferences, sampleRate, error, storageError }: EqualizerProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  const enabled = Boolean(preferences?.enabled && !error);
  return (
    <>
      <button
        type="button"
        aria-label="EQ"
        aria-haspopup="dialog"
        aria-controls="equalizer"
        title={error || (enabled ? "EQ on" : "EQ off")}
        className={`inline-flex size-9 shrink-0 items-center justify-center rounded-control hover:bg-violet-50 ${enabled ? "bg-violet-100 text-violet-700" : "text-slate-600"}`}
        onClick={() => {
          output?.activate();
          dialog.current?.showModal();
        }}
      >
        <AudioLines size={19} aria-hidden />
      </button>
      <Dialog id="equalizer" title="Equalizer" dialog={dialog}>
        <div className="min-h-0 space-y-4 overflow-y-auto overscroll-contain p-4 sm:p-6">
          {error ? <p role="alert">{error}</p> : output && definition && preferences ? (
            <>
              <div className="flex items-center justify-between">
                <Toggle
                  id="eq-enabled"
                  label="Enabled"
                  checked={preferences.enabled}
                  onChange={enabled => output.update({ ...preferences, enabled })}
                />
                <button
                  type="button"
                  className="h-10 rounded-control px-3 font-medium text-violet-700 hover:bg-violet-50"
                  onClick={() => output.update({ ...preferences, gains: definition.presets[0].gains, selected: "flat" })}
                >
                  Reset
                </button>
              </div>
              <BandControls output={output} definition={definition} settings={preferences} sampleRate={sampleRate} />
              <EqPresets builtins={definition.presets} settings={preferences} update={settings => output.update(settings)} />
              {storageError && <p role="status" className="text-amber-800">EQ settings are available only in this tab.</p>}
            </>
          ) : <p role="status">Loading equalizer…</p>}
        </div>
      </Dialog>
    </>
  );
}
