import { useMemo } from "react";
import { Link } from "react-router-dom";
import {
  ArrowRight,
  Check,
  CircleDot,
  RefreshCw,
  Sparkles,
  Users,
} from "lucide-react";
import type { Dashboard, DashboardDay, DashboardLink, Note } from "../lib/ipc";
import type { ActionItem } from "../lib/actionItems";
import { setActionDone } from "../lib/actionItems";
import { noteExcerpt } from "../lib/noteList";
import { toTimeInput } from "../lib/noteDate";
import { ActionCheckbox } from "./ActionCheckbox";
import { cn } from "../lib/cn";

export function HomeDashboard({
  dashboard,
  loading,
  error,
  notes,
  today,
  openActions,
  weekMeetings,
  onRegenerate,
}: {
  dashboard: Dashboard | null;
  loading: boolean;
  error: string | null;
  notes: Note[];
  today: Note[];
  openActions: ActionItem[];
  weekMeetings: number;
  onRegenerate: () => void;
}) {
  const noteById = useMemo(() => {
    const map = new Map<string, Note>();
    for (const note of notes) map.set(note.id, note);
    return map;
  }, [notes]);
  const titleFor = (id: string | null) => {
    if (!id) return null;
    const note = noteById.get(id);
    return note?.title.trim() || "Untitled";
  };
  const days = dashboard?.days ?? fallbackDays(notes);
  const stats = dashboard?.stats;
  const people = dashboard?.people ?? [];
  const actionsByNote = useMemo(() => {
    const map = new Map<string, number>();
    for (const item of openActions) map.set(item.noteId, (map.get(item.noteId) ?? 0) + 1);
    return map;
  }, [openActions]);

  return (
    <div className="grid gap-4 @min-[720px]:grid-cols-[minmax(0,1.55fr)_minmax(280px,0.85fr)]">
      <div className="flex flex-col gap-4 min-w-0">
        <Brief
          dashboard={dashboard}
          loading={loading}
          error={error}
          onRegenerate={onRegenerate}
        />
        <Themes dashboard={dashboard} loading={loading} titleFor={titleFor} />
        <div className="grid md:grid-cols-2 gap-4">
          <Loops dashboard={dashboard} loading={loading} titleFor={titleFor} />
          <Decisions dashboard={dashboard} loading={loading} titleFor={titleFor} />
        </div>
        <Today notes={today} actionsByNote={actionsByNote} />
      </div>

      <aside className="flex flex-col gap-4 min-w-0">
        <Pulse
          stats={stats}
          days={days}
          weekMeetings={weekMeetings}
          openLoops={dashboard?.openLoops.length ?? openActions.length}
        />
        <People people={people} loading={loading} />
        <Actions items={openActions} titleFor={titleFor} />
      </aside>
    </div>
  );
}

function Brief({
  dashboard,
  loading,
  error,
  onRegenerate,
}: {
  dashboard: Dashboard | null;
  loading: boolean;
  error: string | null;
  onRegenerate: () => void;
}) {
  const message = error ?? dashboard?.error ?? null;
  const generated = dashboard ? timeAgo(dashboard.generatedAt) : "";
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-6">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <Sparkles size={15} strokeWidth={1.8} className="text-[var(--color-accent-text)]" />
          <span className="nd-label">Your brief</span>
        </div>
        <div className="flex items-center gap-2 text-[11px] text-[var(--color-text-muted)]">
          {dashboard?.model && (
            <span className="max-w-[220px] truncate" title={dashboard.model}>
              {dashboard.model}
            </span>
          )}
          {dashboard && <span>· {dashboard.stale ? "cached, model unavailable" : generated}</span>}
          <button
            type="button"
            onClick={onRegenerate}
            disabled={loading}
            className="nd-btn-icon-sm ml-1"
            title="Regenerate with the local model"
            aria-label="Regenerate brief"
          >
            <RefreshCw size={13} strokeWidth={2} className={cn(loading && "animate-spin")} />
          </button>
        </div>
      </div>

      {!dashboard && loading ? (
        <div className="mt-4 flex flex-col gap-3" aria-label="Reading the week">
          <Skeleton className="h-8 w-4/5" />
          <Skeleton className="h-4 w-full" />
          <Skeleton className="h-4 w-11/12" />
          <Skeleton className="h-4 w-2/3" />
        </div>
      ) : dashboard ? (
        <>
          <h2 className="mt-3 text-[26px] font-semibold leading-[1.2] tracking-[-0.02em]">
            {dashboard.headline || "Your week at a glance"}
          </h2>
          <p className="mt-2 text-[14.5px] leading-relaxed text-[var(--color-text-muted)]">
            {dashboard.brief || "No brief yet. The local model will write one from your meeting recaps."}
          </p>
          {dashboard.focus && (
            <div className="mt-4 rounded-[var(--radius)] bg-[var(--color-accent-soft)] px-4 py-3">
              <span className="nd-label text-[var(--color-accent-text)]">Do next</span>
              <p className="mt-1 text-[13.5px] leading-snug">{dashboard.focus}</p>
            </div>
          )}
        </>
      ) : (
        <div className="mt-4">
          <p className="text-sm text-[var(--color-text-muted)]">
            The local model hasn't written a brief yet.
          </p>
          <Link
            to="/settings?tab=summary"
            className="mt-2 inline-flex items-center gap-1 text-xs text-[var(--color-interactive)] hover:underline"
          >
            Choose a local model <ArrowRight size={12} />
          </Link>
        </div>
      )}
      {message && (
        <p className="mt-3 text-[11.5px] leading-snug text-[var(--color-warning)]">{message}</p>
      )}
    </section>
  );
}

function Pulse({
  stats,
  days,
  weekMeetings,
  openLoops,
}: {
  stats: Dashboard["stats"] | undefined;
  days: DashboardDay[];
  weekMeetings: number;
  openLoops: number;
}) {
  const meetings = stats?.meetings ?? weekMeetings;
  const max = Math.max(1, ...days.map((d) => d.meetings));
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-5">
      <span className="nd-label">This week</span>
      <div className="mt-3 grid grid-cols-2 gap-x-4 gap-y-3">
        <BigNumber value={String(meetings)} label="meetings" />
        <BigNumber value={stats ? formatHours(stats.hours) : "…"} label="recorded" />
        <BigNumber value={stats ? String(stats.people) : "…"} label="people" />
        <BigNumber value={String(openLoops)} label="open loops" />
      </div>
      <div className="mt-4 flex items-end gap-1.5 h-[72px]" aria-label="Meetings per day">
        {days.map((day) => (
          <div key={day.date} className="flex-1 h-full flex flex-col justify-end items-center gap-1">
            <div
              className="w-full rounded-t-[3px] transition-all"
              style={{
                height: `${day.meetings ? Math.max(8, (day.meetings / max) * 100) : 3}%`,
                background: day.meetings
                  ? "var(--color-accent-text)"
                  : "var(--color-line-visible)",
              }}
              title={`${day.date}: ${day.meetings} meeting${day.meetings === 1 ? "" : "s"}`}
            />
            <span className="text-[9px] uppercase tracking-[0.04em] text-[var(--color-text-disabled)]">
              {weekday(day.date)}
            </span>
          </div>
        ))}
      </div>
    </section>
  );
}

function BigNumber({ value, label }: { value: string; label: string }) {
  return (
    <div>
      <div className="text-[26px] font-semibold leading-none tabular-nums">{value}</div>
      <div className="mt-1 text-[10px] uppercase tracking-[0.05em] text-[var(--color-text-disabled)]">
        {label}
      </div>
    </div>
  );
}

function Themes({
  dashboard,
  loading,
  titleFor,
}: {
  dashboard: Dashboard | null;
  loading: boolean;
  titleFor: (id: string | null) => string | null;
}) {
  const themes = dashboard?.themes ?? [];
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-5">
      <div className="flex items-center justify-between gap-2">
        <span className="nd-label">What you worked on</span>
        {themes.length > 0 && (
          <span className="text-[11px] text-[var(--color-text-disabled)] tabular-nums">
            {themes.length} theme{themes.length === 1 ? "" : "s"}
          </span>
        )}
      </div>
      {themes.length === 0 ? (
        loading ? (
          <div className="mt-3 grid md:grid-cols-2 gap-3">
            <Skeleton className="h-28" />
            <Skeleton className="h-28" />
          </div>
        ) : (
          <p className="mt-3 text-[13px] text-[var(--color-text-muted)]">
            No themes yet. They appear once the local model has a few recaps to read.
          </p>
        )
      ) : (
        <div className="mt-3 grid md:grid-cols-2 xl:grid-cols-3 gap-3">
          {themes.map((theme, i) => (
            <article
              key={`${theme.name}-${i}`}
              className="rounded-[var(--radius)] bg-[var(--color-canvas)] p-4 flex flex-col gap-2"
            >
              <div className="flex items-start gap-2">
                <span className="mt-0.5 grid place-items-center w-5 h-5 rounded-full bg-[var(--color-accent-soft)] text-[10px] font-semibold text-[var(--color-accent-text)] tabular-nums">
                  {i + 1}
                </span>
                <h3 className="text-[14px] font-semibold leading-snug">{theme.name}</h3>
              </div>
              <p className="text-[12.5px] leading-relaxed text-[var(--color-text-muted)]">
                {theme.summary}
              </p>
              {theme.noteIds.length > 0 && (
                <div className="mt-auto flex flex-wrap gap-1.5 pt-1">
                  {theme.noteIds.map((id) => {
                    const title = titleFor(id);
                    return title ? (
                      <Link
                        key={id}
                        to={`/note/${id}`}
                        className="max-w-full truncate rounded-full bg-[var(--color-pill-hover)] px-2 py-0.5 text-[10.5px] text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
                      >
                        {title}
                      </Link>
                    ) : null;
                  })}
                </div>
              )}
            </article>
          ))}
        </div>
      )}
    </section>
  );
}

function Loops({
  dashboard,
  loading,
  titleFor,
}: {
  dashboard: Dashboard | null;
  loading: boolean;
  titleFor: (id: string | null) => string | null;
}) {
  const loops = dashboard?.openLoops ?? [];
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-5">
      <div className="flex items-center gap-2">
        <CircleDot size={13} strokeWidth={2} className="text-[var(--color-warning)]" />
        <span className="nd-label">Open loops</span>
      </div>
      {loops.length === 0 ? (
        <p className="mt-3 text-[13px] text-[var(--color-text-muted)]">
          {loading ? "Reading the week…" : "Nothing waiting."}
        </p>
      ) : (
        <ol className="mt-3 flex flex-col gap-2.5">
          {loops.map((loop, i) => (
            <li key={`${loop.text}-${i}`} className="flex items-start gap-2">
              <span className="mt-[1px] text-[11px] tabular-nums text-[var(--color-text-disabled)]">
                {i + 1}
              </span>
              <div className="min-w-0">
                <p className="text-[12.5px] leading-snug">{loop.text}</p>
                <NoteLink link={loop} titleFor={titleFor} />
              </div>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

function Decisions({
  dashboard,
  loading,
  titleFor,
}: {
  dashboard: Dashboard | null;
  loading: boolean;
  titleFor: (id: string | null) => string | null;
}) {
  const decisions = dashboard?.decisions ?? [];
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-5">
      <div className="flex items-center gap-2">
        <Check size={13} strokeWidth={2.4} className="text-[var(--color-success)]" />
        <span className="nd-label">Decisions</span>
      </div>
      {decisions.length === 0 ? (
        <p className="mt-3 text-[13px] text-[var(--color-text-muted)]">
          {loading ? "Reading the week…" : "No decisions recorded."}
        </p>
      ) : (
        <ul className="mt-3 flex flex-col gap-2.5">
          {decisions.map((decision, i) => (
            <li key={`${decision.text}-${i}`} className="flex items-start gap-2">
              <Check size={12} strokeWidth={2.4} className="mt-0.5 shrink-0 text-[var(--color-success)]" />
              <div className="min-w-0">
                <p className="text-[12.5px] leading-snug">{decision.text}</p>
                <NoteLink link={decision} titleFor={titleFor} />
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function NoteLink({
  link,
  titleFor,
}: {
  link: DashboardLink;
  titleFor: (id: string | null) => string | null;
}) {
  const title = link.noteId ? titleFor(link.noteId) : null;
  if (!link.noteId || !title) return null;
  return (
    <Link
      to={`/note/${link.noteId}`}
      className="mt-0.5 inline-block max-w-full truncate text-[10.5px] text-[var(--color-text-muted)] hover:underline"
    >
      {title}
    </Link>
  );
}

function People({ people, loading }: { people: Dashboard["people"]; loading: boolean }) {
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-5">
      <div className="flex items-center gap-2">
        <Users size={13} strokeWidth={1.8} className="text-[var(--color-text-muted)]" />
        <span className="nd-label">People</span>
      </div>
      {people.length === 0 ? (
        <p className="mt-3 text-[13px] leading-snug text-[var(--color-text-muted)]">
          {loading
            ? "Reading the week…"
            : "No named speakers yet. Name a voice in a note and it shows up here."}
        </p>
      ) : (
        <ul className="mt-3 flex flex-col gap-2.5">
          {people.slice(0, 6).map((person) => (
            <li key={person.name} className="flex items-center gap-2.5">
              <span className="grid place-items-center w-7 h-7 shrink-0 rounded-full bg-[var(--color-pill-hover)] text-[10px] font-semibold text-[var(--color-text-muted)]">
                {initials(person.name)}
              </span>
              <span className="min-w-0 flex-1 truncate text-[12.5px]">{person.name}</span>
              <span className="text-[10.5px] tabular-nums text-[var(--color-text-disabled)]">
                {person.turns} turns
              </span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function Actions({
  items,
  titleFor,
}: {
  items: ActionItem[];
  titleFor: (id: string | null) => string | null;
}) {
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-5">
      <div className="flex items-center justify-between gap-2">
        <span className="nd-label">Action items</span>
        <Link
          to="/actions"
          className="text-[11px] text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
        >
          All
        </Link>
      </div>
      {items.length === 0 ? (
        <p className="mt-3 text-[13px] text-[var(--color-text-muted)]">Nothing open.</p>
      ) : (
        <ul className="mt-3 flex flex-col gap-2.5">
          {items.slice(0, 5).map((item) => (
            <li key={item.id} className="flex items-start gap-2">
              <ActionCheckbox
                checked={false}
                label={`Mark "${item.text}" done`}
                onChange={() => setActionDone(item.id, true)}
              />
              <div className="min-w-0">
                <p className="text-[12.5px] leading-snug line-clamp-2" title={item.text}>
                  {item.text}
                </p>
                <Link
                  to={`/note/${item.noteId}`}
                  className="mt-0.5 block truncate text-[10.5px] text-[var(--color-text-muted)] hover:underline"
                >
                  {titleFor(item.noteId) ?? item.noteTitle}
                </Link>
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function Today({
  notes,
  actionsByNote,
}: {
  notes: Note[];
  actionsByNote: Map<string, number>;
}) {
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-5">
      <div className="flex items-center justify-between gap-2">
        <span className="nd-label">Today</span>
        <Link to="/all-notes" className="text-[11px] text-[var(--color-text-muted)] hover:text-[var(--color-text)]">
          All notes
        </Link>
      </div>
      {notes.length === 0 ? (
        <p className="mt-3 text-[13px] text-[var(--color-text-muted)]">
          No meetings today. Eardrop records automatically when a call starts.
        </p>
      ) : (
        <ul className="mt-2 divide-y divide-[var(--color-line)]">
          {notes.map((note) => {
            const excerpt = noteExcerpt(note);
            const open = actionsByNote.get(note.id) ?? 0;
            return (
              <li key={note.id}>
                <Link
                  to={`/note/${note.id}`}
                  className="flex items-start gap-3 py-2.5 -mx-2 px-2 rounded-[var(--radius)] hover:bg-[var(--color-pill-hover)] transition-colors"
                >
                  <span className="w-10 shrink-0 pt-0.5 text-[11.5px] tabular-nums text-[var(--color-text-disabled)]">
                    {toTimeInput(note.created_at)}
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-[13.5px] font-medium">
                      {note.title.trim() || "Untitled"}
                    </span>
                    {excerpt && (
                      <span className="mt-0.5 block truncate text-[12px] text-[var(--color-text-muted)]">
                        {excerpt}
                      </span>
                    )}
                  </span>
                  {open > 0 && (
                    <span className="shrink-0 pt-0.5 text-[11px] tabular-nums text-[var(--color-warning)]">
                      {open} open
                    </span>
                  )}
                </Link>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

function Skeleton({ className }: { className?: string }) {
  return (
    <div
      className={cn(
        "animate-pulse rounded-[var(--radius)] bg-[var(--color-pill-hover)]",
        className,
      )}
    />
  );
}

function formatHours(hours: number): string {
  if (!hours) return "0 h";
  if (hours < 1) return `${Math.round(hours * 60)} min`;
  return `${hours.toFixed(1)} h`;
}

function timeAgo(ts: number): string {
  const minutes = Math.max(0, Math.round((Date.now() - ts) / 60_000));
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  const days = Math.round(hours / 24);
  return `${days} d ago`;
}

function weekday(date: string): string {
  const d = new Date(`${date}T12:00:00`);
  return Number.isNaN(d.getTime())
    ? date.slice(5)
    : d.toLocaleDateString(undefined, { weekday: "short" });
}

function initials(name: string): string {
  return name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((part) => part[0]?.toUpperCase() ?? "")
    .join("");
}

function fallbackDays(notes: Note[]): DashboardDay[] {
  const today = new Date();
  return Array.from({ length: 7 }, (_, i) => {
    const day = new Date(today);
    day.setDate(today.getDate() - (6 - i));
    const key = `${day.getFullYear()}-${String(day.getMonth() + 1).padStart(2, "0")}-${String(day.getDate()).padStart(2, "0")}`;
    return {
      date: key,
      meetings: notes.filter((note) => {
        const d = new Date(note.created_at);
        return (
          d.getFullYear() === day.getFullYear() &&
          d.getMonth() === day.getMonth() &&
          d.getDate() === day.getDate() &&
          (!!note.transcript.trim() || !!note.summary.trim())
        );
      }).length,
    };
  });
}
