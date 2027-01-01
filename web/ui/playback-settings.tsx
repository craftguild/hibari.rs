import { useState } from "react";
import { Dropdown } from "./dropdown";
import { Slider } from "./fields";
import { audio, values } from "../audio-settings";
import type { AudioInput } from "../generated/hibari/schema";
import type { Player } from "../player.js";

function Choices<T extends string>({ label, selected, choices, onChange }: {
  label: string;
  selected: T;
  choices: Record<T, string>;
  onChange(value: T): void;
}) {
  return (
    <div role="radiogroup" aria-label={label} className="flex flex-wrap gap-1">
      {(Object.keys(choices) as T[]).map(value => (
        <label key={value} className="relative">
          <input
            type="radio"
            name={label}
            className="peer absolute inset-0 size-full cursor-pointer opacity-0 disabled:cursor-default"
            checked={selected === value}
            onChange={() => onChange(value)}
          />
          <span className="flex h-9 items-center rounded-control px-3 font-medium text-slate-600 peer-checked:bg-violet-50 peer-checked:text-violet-700 peer-focus-visible:outline-2 peer-focus-visible:outline-violet-600">
            {choices[value]}
          </span>
        </label>
      ))}
    </div>
  );
}

function Quality({ settings, apply }: { settings: AudioInput; apply(settings: AudioInput): void }) {
  const { format, mode, value } = settings;
  if (!mode || value === null) return null;
  const quality = format === "MP3" && mode === "VARIABLE";
  const label = quality ? "Quality" : mode === "VARIABLE" ? "Target bitrate" : "Bitrate";
  const options = values(format, mode).map(rate => ({
    id: String(rate),
    name: quality ? "V" + rate : rate + " kbps",
    value: rate,
  }));

  return (
    <div className="space-y-2 pt-1">
      <span className="block text-slate-600">{label}</span>
      <Dropdown
        id="quality-options"
        label={label}
        options={options}
        selected={String(value)}
        onSelect={option => {
          if (option.value !== value) apply({ ...settings, value: option.value });
        }}
      />
    </div>
  );
}

const maxCrossfade = 15;

function CrossfadeSetting({ seconds, onChange }: { seconds: number; onChange(seconds: number): void }) {
  return (
    <div className="grid grid-cols-[1fr_auto] items-center gap-x-3 pt-1 [&>input]:col-span-full [&>input]:h-8 [&>input]:focus-visible:outline-none [&>output]:col-start-2 [&>output]:row-start-1">
      <label htmlFor="crossfade" className="col-start-1 row-start-1 text-slate-600">Crossfade</label>
      <Slider
        id="crossfade"
        label="Crossfade"
        max={maxCrossfade}
        step={1}
        value={seconds}
        formatValue={value => value === 0 ? "Off" : value === 1 ? "1 second" : value + " seconds"}
        onChange={onChange}
      />
      <div aria-hidden className="col-span-full mx-1.5 flex justify-between">
        {Array.from({ length: maxCrossfade + 1 }, (_, index) => (
          <span key={index} className="h-1.5 w-0.5 rounded-full bg-slate-300" />
        ))}
      </div>
      <div aria-hidden className="col-span-full mt-1 flex justify-between text-slate-500">
        <span>Off</span>
        <span>{maxCrossfade} s</span>
      </div>
    </div>
  );
}

export function PlaybackSettings({ player, pending, crossfadeSeconds }: { player: Player; pending: boolean; crossfadeSeconds: number }) {
  const { settings } = player;
  const [error, setError] = useState("");
  function apply(next: AudioInput) {
    setError("");
    player.setAudio(next).catch(error => setError(error.message));
  }
  return (
    <fieldset disabled={pending} className="space-y-2 disabled:opacity-60">
      <Choices
        label="Audio format"
        selected={settings.format}
        choices={{ MP3: "MP3", OPUS: "Opus (Ogg)", ORIGINAL: "Original" }}
        onChange={format => apply(audio(format))}
      />
      {settings.mode && (
        <>
          <Choices
            label="Bitrate mode"
            selected={settings.mode}
            choices={{ FIXED: "CBR", VARIABLE: "VBR" }}
            onChange={mode => apply(audio(settings.format, mode))}
          />
          <Quality key={settings.format + settings.mode} settings={settings} apply={apply} />
        </>
      )}
      <CrossfadeSetting seconds={crossfadeSeconds} onChange={value => player.setCrossfade(value)} />
      {error && <p role="alert" className="text-amber-800">{error}</p>}
    </fieldset>
  );
}
