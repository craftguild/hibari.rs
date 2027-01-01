import type { Player, Item } from "./player.js";
import type { AudioInput, LibraryInput, PlaybackWindowFragment, QueueRef } from "./generated/hibari/schema";
import { api, GraphError } from "./graphql";

export function queueRef(player: Player): QueueRef | null {
  const queue = player.queue;
  return queue ? { session: player.session, queue: queue.id, current: queue.current.occurrence } : null;
}

export async function configureQueue(player: Player, audio: AudioInput, shuffle: boolean, musicOnly: boolean) {
  if (player.pending) return;
  const current = player.current;
  if (!player.queue || !current) {
    player.settings = audio;
    player.changed();
    return;
  }
  player.fade.cancel();
  const request = ++player.request;
  player.pending = true;
  player.changed();
  try {
    await player.sync;
    if (request !== player.request || !player.queue) return;
    const input = {
      session: player.session, queue: player.queue.id, index: current.index,
      occurrence: current.occurrence, audio, shuffle, musicOnly,
    };
    const { configurePlayback: queue } = await api.ConfigurePlayback({ input });
    if (request !== player.request) {
      player.release(queue);
      return;
    }
    player.settings = audio;
    player.shuffle = shuffle;
    player.audioOnly = musicOnly;
    player.queue = queue;
    player.prefixes.clear();
    if (queue.current.url !== current.url) player.retried = false;
    if (queue.current.url !== current.url && ["PLAYING", "PAUSED", "READY"].includes(player.state)) {
      const resume = { position: player.stream.target ?? player.media.currentTime, paused: player.state === "PAUSED" };
      player.start(queue.current, "RECONFIGURE", performance.now(), resume);
    } else {
      if (player.state === "FAILED" && queue.current.url !== current.url) {
        player.failed("");
        player.state = "STOPPED";
      }
      player.report(player.state);
    }
  } finally {
    player.pending = false;
    if (player.state === "ENDED" && player.media.ended) player.advance();
    player.changed();
  }
}

type Action = { kind: "add"; item: Item | null; selection: LibraryInput; revision: string } |
  { kind: "remove" | "jump"; occurrence: string; input: QueueRef };

export class QueueActions {
  private tail = Promise.resolve();

  constructor(private readonly player: Player) {}

  submit(action: Action) {
    this.tail = this.tail.then(() => this.apply(action)).catch(error => {
      this.player.failed(error instanceof GraphError ? error.message : "Could not update the queue.");
    });
    return this.tail;
  }

  private async apply(action: Action) {
    const player = this.player;
    if (player.pending) return;
    if (action.kind === "add" && (!player.queue || player.state === "ENDED" || player.state === "STOPPED")) {
      await player.open(action.selection, action.item?.id ?? null, action.revision, true);
      return;
    }
    const input = queueRef(player);
    if (!input || (action.kind !== "add" && (input.queue !== action.input.queue || input.current !== action.input.current))) return;
    player.fade.cancel(true);
    const request = ++player.request;
    player.pending = true;
    player.changed();
    try {
      await player.sync;
      if (request !== player.request || !player.queue) return;
      const queue = await this.request(input, action);
      if (request !== player.request) {
        player.release(queue);
        return;
      }
      player.queue = queue;
      player.prefixes.clear();
      if (action.kind === "jump") {
        player.start(queue.current, "SKIP");
      } else {
        if (action.kind === "add" && player.repeat === "one") player.repeat = "off";
        player.report(player.state);
      }
    } finally {
      player.pending = false;
      if (player.state === "ENDED" && player.media.ended) player.advance();
      player.changed();
    }
  }

  private async request(input: QueueRef, action: Action): Promise<PlaybackWindowFragment> {
    if (action.kind === "add") {
      if (!action.item) {
        const { selection, revision } = action;
        return (await api.EnqueueGroup({ input, selection, revision })).enqueueGroup;
      }
      const { id, version } = action.item;
      return (await api.Enqueue({ input, id, version })).enqueue;
    }
    const variables = { input, occurrence: action.occurrence };
    if (action.kind === "jump") return (await api.JumpToQueueEntry(variables)).jumpToQueueEntry;
    return (await api.RemoveFromQueue(variables)).removeFromQueue;
  }
}
