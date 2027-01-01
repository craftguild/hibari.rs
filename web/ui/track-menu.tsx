import { Copy, Info, ListPlus } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { Item } from "../player.js";
import { Dialog } from "./dialog";
import { RowMenu, type MenuTarget } from "./row-menu";
import { FileInformation } from "./file-information";

function ManualCopy({ text, close }: { text: string; close(): void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    dialog.current?.showModal();
    field.current?.select();
  }, []);
  return (
    <Dialog id="copy-text" title="Copy Text" dialog={dialog} onClose={close}>
      <div className="space-y-3 p-5 text-xs">
        <p>Copy the selected text manually.</p>
        <textarea ref={field} readOnly aria-label="Text to copy" value={text}
          className="field h-24 resize-none p-3 shadow-control" onFocus={event => event.target.select()} />
      </div>
    </Dialog>
  );
}

export function TrackMenu({ target, close, add, disabled }: {
  target?: MenuTarget<Item>;
  close(): void;
  add(item: Item): void;
  disabled: boolean;
}) {
  const [details, setDetails] = useState<Item>();
  const [manualCopy, setManualCopy] = useState<string>();
  const item = target?.item;

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      setManualCopy(text);
    }
  }

  return (
    <>
      {target && item && (
        <RowMenu key={item.id} target={target} close={close} closeOnScroll commands={[
          { label: "Add to Queue", icon: ListPlus, disabled, run: () => add(item) },
          { label: "File Information", icon: Info, run: () => setDetails(item) },
          { label: "Copy Title", icon: Copy, separatorBefore: true, run: () => copy(item.title) },
          { label: "Copy Title and Artist", icon: Copy, run: () => copy([item.title, item.artist.trim()].filter(Boolean).join(" ")) },
        ]} />
      )}
      {details && <FileInformation item={details} close={() => setDetails(undefined)} />}
      {manualCopy && <ManualCopy text={manualCopy} close={() => setManualCopy(undefined)} />}
    </>
  );
}
