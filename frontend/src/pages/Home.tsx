import { useMemo } from "react";
import { Link, useNavigate } from "react-router-dom";
import { ArrowRight, ListChecks, Mic, Plus, Sparkles } from "lucide-react";
import { ipc } from "../lib/ipc";
import { useNotesStore, useRecordingStore } from "../lib/store";
import { NemotronOffer } from "../components/NemotronOffer";
import { ReleaseNotes } from "../components/ReleaseNotes";
import {
  collectActionItems,
  collectDecisions,
  setActionDone,
  useActionItemsVersion,
  type ActionItem,
} from "../lib/actionItems";
import { noteExcerpt } from "../lib/noteList";
import { startRecording } from "../lib/startRecording";
import { formatDateChip, toTimeInput } from "../lib/noteDate";
import { ActionCheckbox } from "../components/ActionCheckbox";
import { cn } from "../lib/cn";
import type { Note } from "../lib/ipc";

// Home for a reader who never types notes: the latest call's recap, today's
// meetings, and the week's open actions. The welcome stays at the top because
// every other path into the app still lands here.
export function Home() {
  const navigate = useNavigate();
  const notes = useNotesStore((s) => s.notes);
  const recorded = useNotesStore((s) => s.recordedNoteIds);
  const loaded = useNotesStore((s) => s.loaded);
  const phase = useRecordingStore((s) => s.status.phase);
  const liveNoteId = useRecordingStore((s) => s.status.noteId);
  const live = phase !== "idle";
  useActionItemsVersion();

  const sorted = useMemo(
    () => [...notes].sort((a, b) => b.created_at - a.created_at),
    [notes],
  );
  const today = useMemo(
    () => sorted.filter((n) => isToday(n.created_at)),
    [sorted],
  );
  // A fresh empty note should not hide the last real meeting.
  const hasContent = (n: Note) => !!n.transcript.trim() || !!n.summary.trim();
  const latest = today.find(hasContent) ?? sorted.find(hasContent) ?? today[0] ?? sorted[0];
  const latestActions = latest ? collectActionItems([latest]) : [];
  const latestDecisions = latest ? collectDecisions([latest]) : [];
  const weekStart = Date.now() - 7 * 86_400_000;
  const isMeeting = (n: Note) =>
    !!n.transcript.trim() || !!n.summary.trim() || recorded.has(n.id);
  const week = sorted.filter((n) => n.created_at >= weekStart);
  const weekMeetings = week.filter(isMeeting).length;
  const previousMeetings = sorted.filter(
    (n) => n.created_at >= weekStart - 7 * 86_400_000 && n.created_at < weekStart && isMeeting(n),
  ).length;
  // The parser reads localStorage itself; the hook above is what forces this
  // render when a live look or a checkbox changes it.
  const openActions = collectActionItems(sorted).filter((i) => !i.done);
  // The catch-up card already lists the latest meeting's actions; the side
  // card is for everything else, so one task is not shown twice on one screen.
  const otherOpenActions = openActions.filter((i) => i.noteId !== latest?.id);
  const weekOpenActions = collectActionItems(week).filter((i) => !i.done);
  const weekDecisions = collectDecisions(week);
  const notesLabel = notes.length === 1 ? "1 note" : `${notes.length} notes`;

  async function newNote() {
    const note = await ipc.createNote();
    useNotesStore.getState().upsertLocal(note);
    navigate(`/note/${note.id}`);
  }

  async function record() {
    // A capture already running is the more useful destination, not a second
    // note that would fail to start.
    if (live) {
      if (liveNoteId) navigate(`/note/${liveNoteId}`);
      return;
    }
    try {
      const note = await ipc.createNote();
      useNotesStore.getState().upsertLocal(note);
      navigate(`/note/${note.id}`);
      await startRecording(note.id);
    } catch (e) {
      useRecordingStore.getState().pushError({ noteId: null, message: String(e) });
    }
  }

  return (
    <div className="h-full overflow-y-auto">
      <div className="home-content">
        <div className="home-welcome">
          <div className="flex flex-col items-center gap-3">
            <img
              src="/icon.png"
              alt="Eardrop"
              width={72}
              height={72}
              style={{ filter: "drop-shadow(0 6px 20px rgba(0, 0, 0, 0.16))" }}
            />
            <h1 className="text-4xl font-semibold tracking-tight leading-none">Eardrop</h1>
          </div>
          <p className="text-sm text-[var(--color-text-muted)] tabular-nums">
            {notesLabel}, {notes.filter((n) => n.summary.trim()).length} summarized
          </p>
          <div className="flex items-center gap-2 mt-1">
            <button
              onClick={record}
              disabled={live && !liveNoteId}
              className="nd-btn nd-btn-primary no-drag"
            >
              <Mic size={15} strokeWidth={1.8} />
              {live ? "Open live note" : "Record"}
            </button>
            <button onClick={newNote} className="nd-btn no-drag">
              <Plus size={15} strokeWidth={1.8} />
              New note
            </button>
          </div>
        </div>

        {loaded && (
          <div className="w-full max-w-[1040px] grid gap-4 lg:grid-cols-[minmax(0,1.6fr)_minmax(280px,1fr)] text-left">
            <div className="flex flex-col gap-4 min-w-0">
              {latest && (
                <CatchUp
                  note={latest}
                  actions={latestActions}
                  decisions={latestDecisions}
                />
              )}
              <TodayList notes={today} />
            </div>
            <aside className="flex flex-col gap-4 min-w-0">
              <ThisWeek
                meetings={weekMeetings}
                previousMeetings={previousMeetings}
                openActions={weekOpenActions.length}
                decisions={weekDecisions.length}
              />
              <OpenActions items={otherOpenActions} />
            </aside>
          </div>
        )}

        <NemotronOffer />
        <ReleaseNotes />
      </div>
    </div>
  );
}

function isToday(ts: number): boolean {
  const d = new Date(ts);
  const now = new Date();
  return (
    d.getFullYear() === now.getFullYear() &&
    d.getMonth() === now.getMonth() &&
    d.getDate() === now.getDate()
  );
}

function title(note: Note): string {
  return note.title.trim() || "Untitled";
}

function CatchUp({
  note,
  actions,
  decisions,
}: {
  note: Note;
  actions: ActionItem[];
  decisions: ActionItem[];
}) {
  const excerpt = noteExcerpt(note);
  const open = actions.filter((a) => !a.done);
  const shown = [...actions].sort((a, b) => Number(a.done) - Number(b.done)).slice(0, 3);
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-5">
      <div className="flex items-center gap-2 min-w-0">
        <Sparkles size={14} strokeWidth={1.8} className="shrink-0 text-[var(--color-accent-text)]" />
        <span className="nd-label">Catch me up</span>
        <span className="text-[11.5px] text-[var(--color-text-disabled)] tabular-nums truncate">
          {formatDateChip(note.created_at)} · {toTimeInput(note.created_at)}
        </span>
      </div>
      <h2 className="mt-2 text-[20px] font-semibold leading-[1.25] tracking-[-0.01em]">
        <Link to={`/note/${note.id}`} className="hover:underline">
          {title(note)}
        </Link>
      </h2>
      {excerpt && (
        <p className="mt-2 text-sm leading-relaxed text-[var(--color-text-muted)] line-clamp-4">
          {excerpt}
        </p>
      )}
      {shown.length > 0 && (
        <div className="mt-4">
          <div className="flex items-center justify-between gap-2">
            <span className="nd-label">Action items</span>
            <span className="text-[11.5px] text-[var(--color-text-muted)] tabular-nums">
              {open.length} open
            </span>
          </div>
          <ul className="mt-2 flex flex-col gap-1.5">
            {shown.map((item) => (
              <li key={item.id} className="flex items-start gap-2 text-[13px] leading-snug">
                <ActionCheckbox
                  checked={item.done}
                  label={`Mark "${item.text}" ${item.done ? "not done" : "done"}`}
                  onChange={(next) => setActionDone(item.id, next)}
                />
                <span
                  title={item.text}
                  className={cn("line-clamp-2", item.done && "line-through text-[var(--color-text-muted)]")}
                >
                  {item.text}
                </span>
              </li>
            ))}
          </ul>
          {actions.length > shown.length && (
            <Link
              to="/actions"
              className="mt-2 inline-flex items-center gap-1 text-[11.5px] text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
            >
              {actions.length - shown.length} more <ArrowRight size={11} />
            </Link>
          )}
        </div>
      )}
      {decisions.length > 0 && (
        <p className="mt-3 text-[12.5px] leading-relaxed text-[var(--color-text-muted)]">
          <span className="font-medium text-[var(--color-text)]">Decided:</span>{" "}
          {decisions
            .slice(0, 2)
            .map((d) => d.text)
            .join(" · ")}
        </p>
      )}
      <Link
        to={`/note/${note.id}`}
        className="mt-4 inline-flex items-center gap-1 text-xs font-medium text-[var(--color-interactive)] hover:underline"
      >
        Open recap <ArrowRight size={13} strokeWidth={1.8} />
      </Link>
    </section>
  );
}

function TodayList({ notes }: { notes: Note[] }) {
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-5">
      <div className="flex items-center justify-between gap-2">
        <h2 className="text-sm font-semibold">Today</h2>
        <Link to="/all-notes" className="text-[11.5px] text-[var(--color-text-muted)] hover:text-[var(--color-text)]">
          All notes
        </Link>
      </div>
      {notes.length === 0 ? (
        <p className="mt-3 text-[13px] leading-relaxed text-[var(--color-text-muted)]">
          No meetings today. Eardrop records automatically when a call starts.
        </p>
      ) : (
        <ul className="mt-2 divide-y divide-[var(--color-line)]">
          {notes.map((n) => (
            <TodayRow key={n.id} note={n} />
          ))}
        </ul>
      )}
    </section>
  );
}

function TodayRow({ note }: { note: Note }) {
  const open = collectActionItems([note]).filter((a) => !a.done).length;
  const excerpt = noteExcerpt(note);
  return (
    <li>
      <Link
        to={`/note/${note.id}`}
        className="flex items-start gap-3 py-2.5 -mx-2 px-2 rounded-[var(--radius)] hover:bg-[var(--color-pill-hover)] transition-colors"
      >
        <span className="w-10 shrink-0 pt-0.5 text-[11.5px] text-[var(--color-text-disabled)] tabular-nums">
          {toTimeInput(note.created_at)}
        </span>
        <span className="min-w-0 flex-1">
          <span className="block truncate text-[13.5px] font-medium">{title(note)}</span>
          {excerpt && (
            <span className="mt-0.5 block truncate text-[12px] text-[var(--color-text-muted)]">
              {excerpt}
            </span>
          )}
        </span>
        {open > 0 && (
          <span className="shrink-0 pt-0.5 text-[11px] text-[var(--color-warning)] tabular-nums">
            {open} open
          </span>
        )}
      </Link>
    </li>
  );
}

function ThisWeek({
  meetings,
  previousMeetings,
  openActions,
  decisions,
}: {
  meetings: number;
  previousMeetings: number;
  openActions: number;
  decisions: number;
}) {
  const delta = meetings - previousMeetings;
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-5">
      <div className="flex items-center gap-2">
        <Sparkles size={14} strokeWidth={1.8} className="text-[var(--color-text-muted)]" />
        <span className="nd-label">This week</span>
      </div>
      <div className="mt-3 grid grid-cols-3 gap-2">
        <WeekNumber label="Meetings" value={meetings} />
        <WeekNumber label="Open" value={openActions} />
        <WeekNumber label="Decisions" value={decisions} />
      </div>
      <p className="mt-2.5 text-[11px] text-[var(--color-text-muted)]">
        {delta === 0
          ? "Same meeting load as last week."
          : `${Math.abs(delta)} ${delta > 0 ? "more" : "fewer"} meeting${Math.abs(delta) === 1 ? "" : "s"} than last week.`}
      </p>
      <Link
        to="/actions"
        className="mt-3 inline-flex items-center gap-1 text-[11.5px] text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
      >
        Open action items <ArrowRight size={11} />
      </Link>
    </section>
  );
}

function WeekNumber({ label, value }: { label: string; value: number }) {
  return (
    <div>
      <div className="text-[24px] font-semibold leading-none tabular-nums">{value}</div>
      <div className="mt-1 text-[10.5px] uppercase tracking-[0.05em] text-[var(--color-text-disabled)]">
        {label}
      </div>
    </div>
  );
}

function OpenActions({ items }: { items: ActionItem[] }) {
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-5">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <ListChecks size={14} strokeWidth={1.8} className="text-[var(--color-text-muted)]" />
          <h2 className="text-sm font-semibold">Open actions</h2>
        </div>
        <Link to="/actions" className="text-[11.5px] text-[var(--color-text-muted)] hover:text-[var(--color-text)]">
          All
        </Link>
      </div>
      {items.length === 0 ? (
        <p className="mt-3 text-[13px] text-[var(--color-text-muted)]">Nothing open.</p>
      ) : (
        <ul className="mt-3 flex flex-col gap-2.5">
          {items.slice(0, 4).map((item) => (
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
                  className="mt-0.5 block truncate text-[11px] text-[var(--color-text-muted)] hover:underline"
                >
                  {item.noteTitle}
                </Link>
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
