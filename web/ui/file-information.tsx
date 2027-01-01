import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { api } from "../graphql";
import { duration, size } from "../format";
import type { TrackInformationQuery } from "../generated/hibari/schema";
import type { Item } from "../player.js";
import { Cover } from "./cover";
import { Dialog } from "./dialog";
import { originalFormat } from "./format-badge";

type Detail = TrackInformationQuery["trackInformation"];
type Field = [string, string | null | undefined];

function Section({ heading, fields, empty }: { heading: string; fields: Field[]; empty?: string }) {
  const values = fields.filter(([, value]) => value);
  if (!values.length && !empty) return null;
  return (
    <section>
      <h3 className="mb-2 text-sm font-semibold">{heading}</h3>
      {values.length ? (
        <dl className="grid grid-cols-[7rem_minmax(0,1fr)] gap-x-3 gap-y-2 text-xs">
          {values.map(([key, value]) => (
            <div key={key} className="contents">
              <dt className="text-slate-500">{key}</dt>
              <dd className="wrap-anywhere">{value}</dd>
            </div>
          ))}
        </dl>
      ) : <p className="text-xs text-slate-500">{empty}</p>}
    </section>
  );
}

function Details({ item, info }: { item: Item; info?: Detail | null }) {
  const seconds = Number(item.durationMs) / 1000;
  const bytes = Number(item.bytes);
  const average = seconds > 0 && bytes > 0 ? Math.round(bytes * 8 / seconds / 1000) : null;
  return (
    <div className="min-h-0 space-y-5 overflow-y-auto overscroll-contain p-5 sm:p-6">
      <div className="flex items-center gap-4">
        <Cover item={item} current={false} detail />
        <div className="min-w-0">
          <strong className="block text-sm wrap-anywhere track-title">{item.title}</strong>
          {item.artist && <p className="mt-1 text-slate-600 wrap-anywhere">{item.artist}</p>}
        </div>
      </div>
      {info === undefined && <p role="status" className="text-slate-500">Loading file information…</p>}
      {info !== undefined && !info?.available && <p role="status" className="text-slate-500">Additional details unavailable.</p>}
      <Section heading="Tags" fields={[
        ["Title", item.title], ["Artist", item.artist], ["Album", item.album],
        ["Album artist", info?.albumArtist], ["Year", info?.year], ["Genre", info?.genre],
        ["Track number", info?.trackNumber], ["Disc number", info?.discNumber],
      ]} />
      <Section heading="File" fields={[
        ["Format", originalFormat(item)], ["Size", size(bytes)],
        ["Duration", seconds > 0 ? duration(seconds) : null],
        ["Average bitrate", average ? `≈ ${average} kbps (whole file)` : null],
      ]} />
      <Section heading="Audio" fields={[
        ["Codec", item.audio], ["Sample rate", info?.sampleRate ? `${info.sampleRate.toLocaleString("en-US")} Hz` : null],
        ["Bit depth", info?.bitDepth ? `${info.bitDepth} bit` : null],
        ["Channels", info?.channels?.toString()],
      ]} />
      <Section heading="Video" empty="No video track" fields={[
        ["Codec", item.video], ["Resolution", info?.width && info.height ? `${info.width} × ${info.height}` : null],
      ]} />
    </div>
  );
}

export function FileInformation({ item, close }: { item: Item; close(): void }) {
  const ref = useRef<HTMLDialogElement>(null);
  const [info, setInfo] = useState<Detail | null>();
  useLayoutEffect(() => {
    ref.current?.showModal();
  }, []);
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    api.TrackInformation({ id: item.id, version: item.version }, { signal }).then(result => {
      if (!signal.aborted) setInfo(result.trackInformation);
    }).catch(() => {
      if (!signal.aborted) setInfo(null);
    });
    return () => controller.abort();
  }, [item.id, item.version]);
  return (
    <Dialog id="file-information" title="File Information" dialog={ref} onClose={close}>
      <Details item={item} info={info} />
    </Dialog>
  );
}
