import { useEffect, useReducer, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { loadAudio } from './audio-settings';
import { useCatalog } from "./catalog";
import { Player } from "./player.js";
import { Library } from "./ui/library";
import { PlayBar } from "./ui/play-bar";

function App() {
  const [player, setPlayer] = useState<Player | null>(null);
  const [playbackError, setPlaybackError] = useState("");
  const [adminOpen, setAdminOpen] = useState(false);
  const { revision, status, error } = useCatalog(adminOpen);
  const profile = status?.defaultProfile;
  const mediaRef = useRef<HTMLVideoElement>(null);
  const spareRef = useRef<HTMLAudioElement>(null);
  const [, changed] = useReducer((version: number) => version + 1, 0);

  useEffect(() => {
    const media = mediaRef.current;
    const spare = spareRef.current;
    if (!media || !spare || !profile) return;
    const instance = new Player(media, spare, changed, setPlaybackError, loadAudio(profile));
    setPlayer(instance);
    return () => instance.dispose();
  }, [profile]);

  const entry = player?.current;
  return (
    <div className="mx-auto flex h-dvh w-full max-w-[1168px] flex-col px-3 pt-[max(0.75rem,env(safe-area-inset-top))] pb-[var(--player-height)] sm:px-6 sm:pt-5">
      <main className="-mx-2 -mt-2 flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-2 pt-2 pb-4 md:pb-5">
        {(error || playbackError || player?.audio.error) && (
          <p id="error" role="alert" className="rounded-control border border-amber-200 bg-amber-50 px-4 py-3 text-xs text-amber-900">
            {error || playbackError || player?.audio.error}
          </p>
        )}
        <Library crossfadeSeconds={player?.crossfadeSeconds ?? 0} revision={revision} status={status} onAdmin={setAdminOpen} settings={player?.settings} player={player} pending={player?.pending ?? false} currentId={entry?.item.id} onError={setPlaybackError} />
      </main>
      <audio ref={spareRef} hidden preload="none" id={player?.media === spareRef.current ? "media" : undefined} />
      <PlayBar player={player} mediaRef={mediaRef} />
    </div>
  );
}

const root = document.getElementById("root");
if (root) createRoot(root).render(<App />);
