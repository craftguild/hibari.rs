import { useState, type CSSProperties } from "react";

export function Toggle({
  id,
  label,
  checked,
  onChange,
  disabled = false,
}: {
  id: string;
  label: string;
  checked: boolean;
  onChange?(checked: boolean): void;
  disabled?: boolean;
}) {
  return (
    <label className="flex h-11 cursor-pointer items-center justify-between gap-2.5 whitespace-nowrap text-xs font-medium text-slate-600 sm:h-10">
      <span>{label}</span>
      <span className="relative inline-flex size-5 shrink-0">
        <input
          id={id}
          type="checkbox"
          className="peer size-5 appearance-none rounded-control bg-white shadow-control checked:bg-violet-600 disabled:cursor-default"
          aria-label={label}
          checked={checked}
          disabled={disabled}
          onChange={(event) => onChange?.(event.target.checked)}
        />
        <span
          aria-hidden="true"
          className="pointer-events-none absolute left-[7px] top-[4px] h-[9px] w-[5px] rotate-45 border-r-2 border-b-2 border-white opacity-0 peer-checked:opacity-100"
        />
      </span>
    </label>
  );
}

export function Slider({
  id,
  label,
  value,
  max,
  step = 0.1,
  formatValue,
  onChange,
}: {
  id: string;
  label: string;
  value: number;
  max: number;
  step?: number;
  formatValue?(value: number): string;
  onChange(value: number): void;
}) {
  const [drag, setDrag] = useState<number | null>(null);
  const display = drag ?? value;
  const progress = max > 0 ? Math.min(100, display / max * 100) : 0;
  const text = formatValue?.(display);
  return (
    <>
      <input
        id={id}
        aria-label={label}
        aria-valuetext={text}
        type="range"
        className="playback-slider"
        style={{ "--progress": `${progress}%` } as CSSProperties}
        value={display}
        min={0}
        max={max}
        step={step}
        disabled={!max}
        onPointerDown={event => setDrag(event.currentTarget.valueAsNumber)}
        onChange={event => {
          const next = event.currentTarget.valueAsNumber;
          if (drag === null) onChange(next);
          else setDrag(next);
        }}
        onPointerUp={event => {
          onChange(event.currentTarget.valueAsNumber);
          setDrag(null);
        }}
        onPointerCancel={() => setDrag(null)}
      />
      {text && <output htmlFor={id} className="text-right font-medium text-violet-700 tabular-nums">{text}</output>}
    </>
  );
}
