import { Music2, Pause, Play, Repeat, Repeat1, Shuffle, SkipBack, SkipForward, Volume2, VolumeOff, X } from "lucide-react";
import { memo, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type RefObject } from "react";
import { duration } from "../format";
import type { Player } from "../player.js";
import { IconButton } from "./buttons";
import { Cover } from "./cover";
import { Equalizer, type EqualizerProps } from "./equalizer";
import { Slider } from "./fields";
import { QueueButton } from "./queue-panel";
import { FormatBadge } from "./format-badge";

function Controls({ player }: { player: Player | null }) {
  const repeat = player?.repeat ?? "off";
  const paused = !player || (player.seeking ? player.state === "PAUSED" : player.media.paused)
    || ["ENDED", "STOPPED", "FAILED"].includes(player.state);
  const repeatLabel = repeat === "off" ? "Repeat off" : repeat === "all" ? "Repeat all" : "Repeat one";
  const RepeatIcon = repeat === "one" ? Repeat1 : Repeat;

  return (
    <div className="col-span-full row-start-2 flex h-10 items-center justify-center gap-3 sm:gap-4 md:col-span-1 md:col-start-2 md:row-start-1 [&>button]:size-9">
      <IconButton id="shuffle" aria-label="Shuffle" aria-pressed={player?.shuffle ?? false} title="Shuffle" disabled={!player?.queue?.canShuffle} pending={player?.pending} onClick={() => player?.toggleShuffle()}>
        <Shuffle size={19} aria-hidden />
      </IconButton>
      <IconButton id="prev" aria-label="Previous track" disabled={!player?.queue?.previous} pending={player?.pending} onClick={() => player?.move(-1)}>
        <SkipBack size={19} fill="currentColor" aria-hidden />
      </IconButton>
      <IconButton id="play" primary aria-label={paused ? "Play" : "Pause"} disabled={!player} pending={player?.pending} onClick={() => paused ? player?.play() : player?.pause()}>
        {paused ? <Play size={19} fill="currentColor" className="ml-0.5" aria-hidden /> : <Pause size={19} fill="currentColor" aria-hidden />}
      </IconButton>
      <IconButton id="next" aria-label="Next track" disabled={!player?.queue?.next} pending={player?.pending} onClick={() => player?.move(1)}>
        <SkipForward size={19} fill="currentColor" aria-hidden />
      </IconButton>
      <IconButton id="repeat" aria-label={repeatLabel} title={repeatLabel} aria-pressed={repeat !== "off"} disabled={!player} pending={player?.pending} onClick={() => player?.cycleRepeat()}>
        <RepeatIcon size={19} aria-hidden />
      </IconButton>
    </div>
  );
}

const AudioControls = memo(function AudioControls({ volume, ...equalizer }: EqualizerProps & { volume: number }) {
  const { output } = equalizer;
  const muted = volume === 0;
  const VolumeIcon = muted ? VolumeOff : Volume2;
  return (
    <>
      <IconButton
        aria-label="Mute"
        aria-pressed={muted}
        title={muted ? "Unmute" : "Mute"}
        disabled={!output}
        onClick={() => output?.toggleMute()}
      >
        <VolumeIcon size={19} aria-hidden />
      </IconButton>
      <input
        id="volume"
        type="range"
        aria-label="Volume"
        aria-valuetext={volume + "%"}
        className="playback-slider max-w-28"
        style={{ "--progress": volume + "%" } as CSSProperties}
        min={0}
        max={100}
        value={volume}
        disabled={!output}
        onChange={event => output?.setVolume(event.target.valueAsNumber)}
      />
      <Equalizer {...equalizer} />
    </>
  );
});

export function PlayBar({ player, mediaRef }: { player: Player | null; mediaRef: RefObject<HTMLVideoElement | null> }) {
  const [showClose, setShowClose] = useState(false);
  const bar = useRef<HTMLElement>(null);
  const entry = player?.current;
  const media = player?.media;
  const output = player?.audio;
  const video = entry?.video ?? false;
  const length = media && Number.isFinite(media.duration) ? media.duration : Number(entry?.item.durationMs ?? 0) / 1000;
  const time = player?.stream.target ?? media?.currentTime ?? 0;

  useEffect(() => setShowClose(false), [entry?.item.id]);

  useLayoutEffect(() => {
    const footer = bar.current;
    const layout = footer?.parentElement;
    if (!footer || !layout) return;
    const update = () => layout.style.setProperty("--player-height", `${footer.getBoundingClientRect().height}px`);
    const observer = new ResizeObserver(update);
    observer.observe(footer);
    update();
    return () => observer.disconnect();
  }, []);

  return (
    <footer
      ref={bar}
      id="player"
      aria-label="Playback"
      className="fixed inset-x-0 bottom-0 z-30 flex max-h-[min(66.667dvh,calc(100dvh-11rem))] flex-col overflow-hidden bg-white shadow-island ring-1 ring-slate-100 md:max-h-[min(66.667dvh,calc(100dvh-14rem))]"
    >
      <div className={video ? "relative aspect-video min-h-0 w-full bg-black" : "hidden"}>
        <button
          type="button"
          aria-label={showClose ? "Hide close button" : "Show close button"}
          aria-expanded={showClose}
          className="absolute inset-0 focus-visible:-outline-offset-2"
          onClick={() => setShowClose(visible => !visible)}
        >
          <video ref={mediaRef} id={media === mediaRef.current || !media ? "media" : undefined} playsInline preload="none" className="h-full w-full object-contain" />
        </button>
        {video && showClose && (
          <button
            type="button"
            aria-label="Close video"
            className="absolute top-1 right-1 flex size-11 items-center justify-center text-white/85 hover:text-white focus-visible:-outline-offset-2"
            onClick={() => player?.close()}
          >
            <X size={21} strokeWidth={1.75} className="drop-shadow-[0_1px_2px_#000]" aria-hidden />
          </button>
        )}
      </div>
      <div className={`mx-auto grid w-full max-w-[1168px] shrink-0 grid-cols-[minmax(0,1fr)_auto] items-center gap-x-2 gap-y-1 px-3 pb-[calc(0.625rem+env(safe-area-inset-bottom))] sm:gap-x-3 sm:px-6 md:grid-cols-[minmax(0,1fr)_minmax(0,1.4fr)_minmax(14rem,1fr)] md:gap-x-6 ${video ? "pt-4" : "pt-2.5"}`}>
        <div className="flex min-w-0 items-center gap-2 sm:gap-3 md:row-span-2">
          {entry ? <Cover item={entry.item} current large /> : (
            <span className="flex size-9 shrink-0 items-center justify-center rounded-control bg-slate-100 text-slate-400 md:size-11">
              <Music2 size={18} aria-hidden />
            </span>
          )}
          <div className="min-w-0 flex-1">
            {entry ? (
              <>
                <strong id="title" className="block truncate text-xs track-title">{entry.item.title}</strong>
                <span id="subtitle" className="block truncate text-xs text-slate-600">
                  {[entry.item.artist, entry.item.album].filter(Boolean).join(" · ")}
                </span>
              </>
            ) : <span className="text-xs text-slate-500">No track selected</span>}
          </div>
          {entry && <FormatBadge item={entry.item} entry={entry} />}
        </div>
        <Controls player={entry ? player : null} />
        <div className="col-span-full row-start-3 flex min-w-0 items-center gap-3 text-xs text-slate-600 tabular-nums md:col-span-1 md:col-start-2 md:row-start-2">
          <time id="elapsed">{duration(time)}</time>
          <Slider key={entry?.item.id} id="seek" label="Playback position" value={time} max={length} onChange={value => player?.seek(value)} />
          <time id="duration">{duration(length || NaN)}</time>
        </div>
        <div className="col-start-2 row-start-1 flex w-40 items-center gap-1 sm:w-48 md:col-start-3 md:row-span-2 md:w-auto md:min-w-0 md:justify-end [&>button]:size-9">
          <AudioControls
            output={output}
            volume={output?.volume ?? 100}
            definition={output?.definition}
            preferences={output?.preferences}
            sampleRate={output?.sampleRate}
            error={output?.error}
            storageError={output?.storageError}
          />
          <QueueButton player={player} />
        </div>
      </div>
    </footer>
  );
}
