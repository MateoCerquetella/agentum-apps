import { useMemo, useState, type ReactNode } from "react";
import { Link } from "react-router-dom";
import { ListChecks } from "lucide-react";
import { useNotesStore } from "../lib/store";
import {
  collectActionItems,
  setActionDone,
  useActionItemsVersion,
  type ActionItem,
} from "../lib/actionItems";
import { formatDateChip } from "../lib/noteDate";
import { ActionCheckbox } from "../components/ActionCheckbox";
import { cn } from "../lib/cn";

type Filter = "open" | "done" | "all";

// The inbox for a reader who never types. Items come from the live call card
// and from any Action Items section a summary carries; checking one is stored
// locally against the note and text.
export function ActionItems() {
  const notes = useNotesStore((s) => s.notes);
  const loaded = useNotesStore((s) => s.loaded);
  const version = useActionItemsVersion();
  const [filter, setFilter] = useState<Filter>("open");

  // version is the localStorage tick; the callback itself does not read it.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const all = useMemo(() => collectActionItems(notes), [notes, version]);
  const open = all.filter((i) => !i.done).length;
  const done = all.length - open;
  const shown = all.filter((item) =>
    filter === "all" ? true : filter === "open" ? !item.done : item.done,
  );

  return (
    <div className="h-full flex flex-col overflow-hidden">
      <div className="flex-1 overflow-y-auto nd-well">
        <div className="nd-well-bar shrink-0">
          <div className="max-w-[920px] mx-auto w-full px-8 pt-14 pb-3">
            <div className="flex items-center gap-3 px-1">
              <h1 className="nd-heading truncate">Action items</h1>
              <span className="text-[14px] text-[var(--color-text-disabled)] tabular-nums shrink-0">
                {open} open
              </span>
            </div>
            {all.length > 0 && (
              <div className="px-1 pt-3 flex items-center gap-1.5">
                <FilterButton active={filter === "open"} onClick={() => setFilter("open")}>
                  Open {open}
                </FilterButton>
                <FilterButton active={filter === "done"} onClick={() => setFilter("done")}>
                  Done {done}
                </FilterButton>
                <FilterButton active={filter === "all"} onClick={() => setFilter("all")}>
                  All {all.length}
                </FilterButton>
              </div>
            )}
          </div>
        </div>

        <div className="max-w-[920px] mx-auto w-full px-8 pt-6 pb-24">
          {!loaded ? null : all.length === 0 ? (
            <div className="pt-16 text-center">
              <ListChecks size={28} strokeWidth={1.4} className="mx-auto text-[var(--color-text-disabled)]" />
              <p className="mt-3 text-sm text-[var(--color-text-muted)]">
                No action items yet.
              </p>
              <p className="mt-1 text-[12.5px] text-[var(--color-text-disabled)]">
                They come from the live call card and the Action Items section of each summary.
              </p>
            </div>
          ) : shown.length === 0 ? (
            <p className="pt-16 text-center text-sm text-[var(--color-text-muted)]">
              {filter === "open" ? "Nothing open. Nice." : "Nothing here yet."}
            </p>
          ) : (
            <ul className="flex flex-col gap-2">
              {shown.map((item) => (
                <Row key={item.id} item={item} />
              ))}
            </ul>
          )}
        </div>
      </div>
    </div>
  );
}

function FilterButton({
  active,
  onClick,
  children,
}: {
  active: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={cn(
        "rounded-full border px-2.5 py-1 text-[11.5px] tabular-nums transition-colors",
        active
          ? "border-[var(--color-accent-text)] bg-[var(--color-accent-soft)] text-[var(--color-text)]"
          : "border-[var(--color-line-visible)] text-[var(--color-text-muted)] hover:text-[var(--color-text)]",
      )}
    >
      {children}
    </button>
  );
}

function Row({ item }: { item: ActionItem }) {
  return (
    <li className="flex items-start gap-3 rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-3.5">
      <ActionCheckbox
        checked={item.done}
        label={`Mark "${item.text}" ${item.done ? "not done" : "done"}`}
        onChange={(next) => setActionDone(item.id, next)}
      />
      <div className="min-w-0 flex-1">
        <p
          title={item.text}
          className={cn(
            "text-[14px] leading-snug line-clamp-3",
            item.done && "line-through text-[var(--color-text-muted)]",
          )}
        >
          {item.text}
        </p>
        <div className="mt-1.5 flex flex-wrap items-center gap-x-2 gap-y-1 text-[11.5px] text-[var(--color-text-muted)]">
          {item.owner && (
            <span className="inline-flex items-center rounded-full bg-[var(--color-pill-hover)] px-2 py-0.5 text-[10.5px]">
              {item.owner}
            </span>
          )}
          <Link to={`/note/${item.noteId}`} className="truncate max-w-[320px] hover:underline">
            {item.noteTitle}
          </Link>
          <span className="text-[var(--color-text-disabled)]">·</span>
          <span>{formatDateChip(item.noteCreatedAt)}</span>
          {item.source === "live" && (
            <span className="text-[var(--color-success)]">from the call</span>
          )}
        </div>
      </div>
    </li>
  );
}
