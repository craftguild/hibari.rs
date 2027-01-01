import { ChevronDown, ChevronRight, Folder, FolderOpen, LibraryBig, ListPlus, User } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { useNodes, type BrowseNode } from "../directory";
import { RowMenu, useRowMenu } from "./row-menu";

interface NavigationProps {
  revision: string | null;
  selected?: BrowseNode;
  byArtist: boolean;
  onSwitch(byArtist: boolean): void;
  onSelect(node?: BrowseNode): void;
  onAdd(node?: BrowseNode): void;
  disabled: boolean;
}

function NodeList({ revision, byArtist, parent, render }: {
  revision: string | null;
  byArtist: boolean;
  parent: string | null;
  render(node: BrowseNode): React.ReactNode;
}) {
  const { nodes, more, error } = useNodes(revision, byArtist, parent);
  return (
    <>
      {nodes.map(render)}
      {error && <p role="alert">Could not load the list.</p>}
      {more && <button type="button" className="w-full py-2 text-violet-700" onClick={more}>Load more</button>}
    </>
  );
}

export function LibraryNavigation({ revision, selected, byArtist, onSwitch, onSelect, onAdd, disabled }: NavigationProps) {
  const { bind, target, close } = useRowMenu<BrowseNode | undefined>();
  const [open, setOpen] = useState(false);
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set());
  const [focused, setFocused] = useState("");
  const trigger = useRef<HTMLButtonElement>(null);
  const navigation = useRef<HTMLElement>(null);
  const tree = useRef<HTMLDivElement>(null);
  const Icon = byArtist ? User : Folder;

  useLayoutEffect(() => close(), [byArtist, revision, close]);

  const selectedKey = selected ? (byArtist ? "artist:" + selected.id : selected.id) : "";
  useLayoutEffect(() => {
    tree.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
    setFocused(selectedKey);
  }, [selectedKey, open]);

  useEffect(() => {
    if (!open) return;
    function dismiss(event: PointerEvent) {
      if (!navigation.current?.contains(event.target as Node)) setOpen(false);
    }
    document.addEventListener("pointerdown", dismiss);
    return () => document.removeEventListener("pointerdown", dismiss);
  }, [open]);

  function toggle(id: string) {
    setExpanded(previous => {
      const next = new Set(previous);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  function select(node?: BrowseNode) {
    onSelect(node);
    setOpen(false);
    if (open) trigger.current?.focus();
  }

  function navigate(event: KeyboardEvent<HTMLDivElement>) {
    const row = (event.target as HTMLElement).closest<HTMLElement>('[role="treeitem"]');
    if (!row) return;
    const rows = Array.from(event.currentTarget.querySelectorAll<HTMLElement>('[role="treeitem"]'));
    const index = rows.indexOf(row);
    const id = row.dataset.node ?? "";
    const branch = row.hasAttribute("aria-expanded");
    let target: HTMLElement | undefined | null;
    switch (event.key) {
      case "ArrowDown": target = rows[index + 1]; break;
      case "ArrowUp": target = rows[index - 1]; break;
      case "Home": target = rows[0]; break;
      case "End": target = rows.at(-1); break;
      case "ArrowRight":
        if (branch && !expanded.has(id)) toggle(id);
        else if (branch) target = rows[index + 1];
        break;
      case "ArrowLeft":
        if (branch && expanded.has(id)) toggle(id);
        else target = row.parentElement?.closest<HTMLElement>('[role="treeitem"]');
        break;
      case "Enter":
      case " ": row.querySelector<HTMLElement>(".tree-row")?.click(); break;
      default: return;
    }
    event.preventDefault();
    target?.focus();
  }

  function render(node: BrowseNode, depth: number) {
    const { id, name, hasChildren: branch } = node;
    const key = byArtist ? "artist:" + id : id;
    const unfolded = expanded.has(id);
    const NodeIcon = unfolded ? FolderOpen : Icon;
    const Arrow = unfolded ? ChevronDown : ChevronRight;
    const menu = bind(node);
    return (
      <div
        key={id}
        role="treeitem"
        aria-label={name}
        aria-haspopup="menu"
        aria-keyshortcuts="Shift+F10"
        onKeyDown={menu.onKeyDown}
        aria-selected={selected?.id === id}
        aria-expanded={branch ? unfolded : undefined}
        tabIndex={focused === key ? 0 : -1}
        data-node={key}
        onFocus={event => { if (event.target === event.currentTarget) setFocused(key); }}
        className="tree-item"
      >
        <div
          {...menu}
          className="tree-row select-none [-webkit-touch-callout:none]"
          style={{ paddingLeft: byArtist ? 12 : 4 + depth * 16 }}
          onClick={event => {
            event.currentTarget.parentElement?.focus();
            select(node);
            if (branch && !unfolded) toggle(id);
          }}
        >
          {!byArtist && <span className="flex size-7 shrink-0 items-center justify-center" onClick={branch ? event => {
            event.stopPropagation();
            event.currentTarget.closest<HTMLElement>('[role="treeitem"]')?.focus();
            toggle(id);
          } : undefined}>
            {branch && <Arrow size={15} aria-hidden />}
          </span>}
          <NodeIcon size={18} className="shrink-0" aria-hidden />
          <span className="min-w-0 truncate" title={byArtist ? name : id}>{name}</span>
        </div>
        {branch && unfolded && (
          <div role="group">
            <NodeList revision={revision} byArtist={false} parent={id} render={child => render(child, depth + 1)} />
          </div>
        )}
      </div>
    );
  }

  return (
    <nav
      ref={navigation}
      aria-label={byArtist ? "Artists" : "Folders"}
      className="relative min-h-0 min-w-0"
      onKeyDown={event => {
        if (event.key === "Escape" && open) {
          setOpen(false);
          trigger.current?.focus();
        }
      }}
    >
      <button
        type="button"
        ref={trigger}
        aria-expanded={open}
        aria-controls="library-options"
        className="field flex items-center gap-2.5 px-3 text-left shadow-control md:hidden"
        onClick={() => setOpen(!open)}
      >
        <Icon size={17} aria-hidden className="shrink-0 text-slate-500" />
        <span className="flex-1 truncate">{selected?.name ?? "All Media"}</span>
        <ChevronDown size={16} aria-hidden className={open ? "rotate-180" : ""} />
      </button>
      <div
        id="library-options"
        className={`flex-col text-xs max-md:absolute max-md:inset-x-0 max-md:top-full max-md:z-20 max-md:mt-2 max-md:max-h-[min(30dvh,calc(100cqh-3.25rem))] max-md:rounded-control max-md:bg-white max-md:p-2 max-md:shadow-panel md:flex md:h-full ${open ? "flex" : "hidden"}`}
      >
        <div
          role="radiogroup"
          aria-label="Browse by"
          className="relative grid h-10 shrink-0 grid-cols-2 rounded-full bg-slate-100 p-1 font-medium"
        >
          <span
            aria-hidden
            className={`absolute inset-y-1 left-1 w-[calc(50%-0.25rem)] rounded-full bg-violet-600 shadow-sm transition-transform motion-reduce:transition-none ${byArtist ? "translate-x-full" : ""}`}
          />
          {(["Folders", "Artists"] as const).map(label => (
            <label key={label} className="relative">
              <input
                type="radio"
                name="browse-by"
                className="peer absolute inset-0 size-full cursor-pointer opacity-0"
                checked={byArtist === (label === "Artists")}
                onChange={() => onSwitch(label === "Artists")}
              />
              <span className="flex h-full items-center justify-center rounded-full text-slate-600 peer-checked:text-white peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-violet-600">
                {label}
              </span>
            </label>
          ))}
        </div>
        <div
          ref={tree}
          id={byArtist ? "artists" : "folders"}
          role="tree"
          aria-label={byArtist ? "Artists" : "Media folders"}
          onKeyDown={navigate}
          className="min-h-0 overflow-auto pt-2"
        >
          <div role="treeitem" aria-selected={!selected} tabIndex={focused === "" ? 0 : -1} onFocus={() => setFocused("")}
            aria-haspopup="menu" aria-keyshortcuts="Shift+F10" onKeyDown={bind(undefined).onKeyDown} className="tree-item">
            <div {...bind(undefined)} className="tree-row pl-3 select-none [-webkit-touch-callout:none]" onClick={() => select()}>
              <LibraryBig size={18} aria-hidden />
              <span>All Media</span>
            </div>
          </div>
          <NodeList key={byArtist ? "artists" : "folders"} revision={revision} byArtist={byArtist} parent={null} render={root => render(root, 0)} />
        </div>
      </div>
      {target && <RowMenu target={target} close={close} closeOnScroll commands={[
        { label: "Add to Queue", icon: ListPlus, disabled, run: () => onAdd(target.item) },
      ]} />}
    </nav>
  );
}
