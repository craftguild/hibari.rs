import { AudioLines, Film, Music2 } from "lucide-react";
import { useState } from "react";
import { coverUrl, type Item } from "../player.js";

export function Cover({ item, current, large = false, detail = false }: { item: Item; current: boolean; large?: boolean; detail?: boolean }) {
  const [failed, setFailed] = useState("");
  const src = coverUrl(item);
  const Icon = current ? AudioLines : item.video ? Film : Music2;

  return (
    <span className={`flex shrink-0 items-center justify-center overflow-hidden rounded-control bg-violet-50 text-violet-600 ${detail ? "size-24" : large ? "size-9 md:size-11" : "size-10"}`}>
      {item.hasCover && src !== failed ? (
        <img src={src} alt="" loading={large || detail ? "eager" : "lazy"} className={detail ? "size-full object-contain" : "size-full object-cover"} onError={() => setFailed(src)} />
      ) : (
        <Icon size={large ? 22 : 19} aria-hidden />
      )}
    </span>
  );
}
