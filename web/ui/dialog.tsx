import { X } from "lucide-react";
import type { ReactNode, RefObject } from "react";
import { IconButton } from "./buttons";

interface Props {
  id: string;
  title: string;
  dialog: RefObject<HTMLDialogElement | null>;
  children: ReactNode;
  onClose?(): void;
}

export function Dialog({ id, title, dialog, children, onClose }: Props) {
  return (
    <dialog
      id={id}
      ref={dialog}
      onClose={onClose}
      aria-labelledby={id + "-heading"}
      className="fixed inset-0 m-auto w-[calc(100%-2rem)] max-w-lg overflow-hidden rounded-control bg-white p-0 text-ink shadow-island backdrop:bg-white/65 backdrop:backdrop-blur-sm"
      onClick={event => {
        if (event.target !== event.currentTarget) return;
        const box = event.currentTarget.getBoundingClientRect();
        if (event.clientX < box.left || event.clientX > box.right || event.clientY < box.top || event.clientY > box.bottom) {
          event.currentTarget.close();
        }
      }}
    >
      <div className="flex max-h-[calc(100dvh-2rem)] flex-col">
        <header className="flex shrink-0 items-center justify-between border-b border-slate-100 py-2 pr-3 pl-5 sm:pl-6">
          <h2 id={id + "-heading"} className="text-xl font-semibold tracking-tight">{title}</h2>
          <IconButton aria-label={"Close " + title.toLowerCase()} onClick={() => dialog.current?.close()}>
            <X size={19} aria-hidden />
          </IconButton>
        </header>
        {children}
      </div>
    </dialog>
  );
}
