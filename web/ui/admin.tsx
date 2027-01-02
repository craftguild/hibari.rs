import { AudioLines, Database, Link2, MonitorPlay, Network, Settings2, type LucideIcon } from "lucide-react";
import { useRef, useState, type ReactNode } from "react";
import type { Status } from "../catalog";
import { itemCount, size } from "../format";
import { api } from "../graphql";
import { Dialog } from "./dialog";
import type { Player } from "../player.js";
import { PlaybackSettings } from "./playback-settings";

function Section({ icon: Icon, title, children }: { icon: LucideIcon; title: string; children: ReactNode }) {
  return (
    <section className="min-w-0">
      <h3 className="mb-2 flex items-center gap-2.5 text-sm font-semibold">
        <Icon size={17} className="text-violet-600" aria-hidden /> {title}
      </h3>
      <div className="pl-[1.7rem]">{children}</div>
    </section>
  );
}

const scanStates: Record<string, string> = { ready: "Ready", scanning: "Scanning", unavailable: "Unavailable" };

export function Admin({ status, player, pending, onAdmin, crossfadeSeconds }: {
  crossfadeSeconds: number;
  status: Status | null;
  player: Player | null;
  pending: boolean;
  onAdmin(open: boolean): void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);

  return (
    <>
      <button
        type="button"
        aria-haspopup="dialog"
        aria-controls="admin"
        className="col-start-2 row-start-1 inline-flex h-10 items-center justify-center gap-2 rounded-control px-3 font-medium text-slate-700 transition-colors hover:bg-violet-50 md:col-start-4"
        onClick={() => {
          dialog.current?.showModal();
          onAdmin(true);
        }}
      >
        <Settings2 size={16} aria-hidden /> Admin
      </button>
      <Dialog id="admin" title="Admin" dialog={dialog} onClose={() => onAdmin(false)}>
        <div className="min-h-0 space-y-6 overflow-y-auto overscroll-contain p-5 text-xs [overflow-wrap:anywhere] sm:p-6">
          {player && (
            <Section icon={AudioLines} title="Playback">
              <PlaybackSettings player={player} pending={pending} crossfadeSeconds={crossfadeSeconds} />
            </Section>
          )}
          {status ? <AdminDetails status={status} /> : <p role="status">Server status unavailable.</p>}
        </div>
      </Dialog>
    </>
  );
}

function AdminDetails({ status }: { status: Status }) {
  return (
    <>
      <Section icon={Database} title="Library">
        <p id="stats" className="text-slate-600">{itemCount(status.count)} · {size(Number(status.bytes))}</p>
        <ul id="sources" className="divide-y divide-slate-100">
          {status.sources.map(source => (
            <li key={source.root} className="py-2">
              <div className="font-medium">{source.root}</div>
              <div className="text-slate-500">{scanStates[source.state]} · {itemCount(source.count)}</div>
            </li>
          ))}
        </ul>
      </Section>
      <Section icon={Link2} title="DLNA device URL">
        <EndpointUrls endpoints={status.dlnaEndpoints} field="device" />
      </Section>
      <Section icon={Link2} title="Playlist">
        <EndpointUrls endpoints={status.dlnaEndpoints} field="playlist" />
        <PlaylistDelivery enabled={status.startImmediately} />
      </Section>
      <Section icon={MonitorPlay} title="Browser sessions">
        <ul id="sessions" className="divide-y divide-slate-100">
          {status.sessions.map(session => (
            <li key={session.session} className="py-2">
              <div className="font-medium">{session.title}</div>
              <div className="text-slate-500 capitalize">{session.state.toLowerCase()} · {size(Number(session.buffered))} / {size(Number(session.limit))}</div>
              <div className="text-slate-500 tabular-nums">
                {session.firstMs !== null && <>Start {session.firstMs} ms · </>}
                {session.skipMs !== null && <>Last skip {session.skipMs} ms · </>}
                Stalls {session.stalls} ({session.stallMs} ms)
              </div>
            </li>
          ))}
          {!status.sessions.length && <li className="text-slate-500">No active sessions</li>}
        </ul>
      </Section>
      <Section icon={Network} title="DLNA clients and renderers">
        {status.traffic.dlnaFirstMs !== null && (
          <p className="text-slate-500">Last DLNA first byte {status.traffic.dlnaFirstMs} ms</p>
        )}
        <ul id="peers" className="divide-y divide-slate-100">
          {status.peers.map(peer => (
            <li key={`${peer.role}/${peer.address}/${peer.name}`} className="py-2">
              <div className="font-medium">{peer.name}</div>
              <div className="text-slate-500">{peer.role === "renderer" ? "Discovered renderer" : peer.active ? "Streaming" : "Recent request"} · {peer.address}</div>
            </li>
          ))}
          {!status.peers.length && <li className="text-slate-500">No recent connections</li>}
        </ul>
      </Section>
    </>
  );
}

function PlaylistDelivery({ enabled }: { enabled: boolean }) {
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");

  async function change(next: boolean) {
    setPending(true);
    setError("");
    try {
      await api.SetStartImmediately({ enabled: next });
    } catch (error) {
      setError(error instanceof Error ? error.message : "Could not save playlist settings.");
    } finally {
      setPending(false);
    }
  }

  return (
    <div className="mt-3 space-y-1">
      <label className="flex items-center gap-2 font-medium">
        <input type="checkbox" className="accent-violet-600" checked={enabled} disabled={pending}
          aria-describedby="playlist-delivery" onChange={event => void change(event.currentTarget.checked)} />
        Start playback immediately
      </label>
      <p id="playlist-delivery" className="text-slate-600">DLNA and playlist clients can start playing while audio converts. Seeking is unavailable for converted audio in this mode.</p>
      {error && <p className="text-amber-900" role="alert">{error}</p>}
    </div>
  );
}

function EndpointUrls({ endpoints, field }: {
  endpoints: Status["dlnaEndpoints"];
  field: "device" | "playlist";
}) {
  const visible = endpoints.filter(endpoint => field === "device" || endpoint.playlist !== null);
  if (!visible.length) return <p className="text-slate-500">Unavailable</p>;
  return (
    <ul id={field === "device" ? "device" : undefined} className="space-y-1">
      {visible.map(endpoint => {
        const url = endpoint[field];
        return (
          <li key={`${endpoint.interface}/${endpoint.address}`}>
            {url
              ? <code className="block break-all text-violet-700 select-all">{url}</code>
              : <span className="text-slate-500">{endpoint.address} · {endpoint.interface} · Link-local</span>}
          </li>
        );
      })}
    </ul>
  );
}
