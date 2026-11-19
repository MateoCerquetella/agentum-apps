import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { Mic, Plus } from "lucide-react";
import { ipc, type Dashboard } from "../lib/ipc";
import { useNotesStore, useRecordingStore } from "../lib/store";
import { NemotronOffer } from "../components/NemotronOffer";
import { ReleaseNotes } from "../components/ReleaseNotes";
import { HomeDashboard } from "../components/HomeDashboard";
import { collectActionItems, useActionItemsVersion } from "../lib/actionItems";
import { startRecording } from "../lib/startRecording";

// The dashboard a reader who never types notes lands on: the local model's
// brief over the week, the themes and loops behind it, and today's calls.
export function Home() {
  const navigate = useNavigate();
  const notes = useNotesStore((s) => s.notes);
  const loaded = useNotesStore((s) => s.loaded);
  const phase = useRecordingStore((s) => s.status.phase);
  const liveNoteId = useRecordingStore((s) => s.status.noteId);
  const live = phase !== "idle";
  useActionItemsVersion();

  const [dashboard, setDashboard] = useState<Dashboard | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const request = useRef(0);

  const load = useCallback(async (force: boolean) => {
    const seq = ++request.current;
    setLoading(true);
    setError(null);
    if (!force) {
      try {
        const cached = await ipc.dashboardCached();
        if (seq === request.current && cached) setDashboard(cached);
      } catch {
        // A missing cache is the normal first-run case; the digest below is
        // the real answer.
      }
    }
    try {
      const next = await ipc.dashboardDigest(force);
      if (seq === request.current) {
        setDashboard(next);
        setError(null);
      }
    } catch (e) {
      if (seq === request.current) setError(String(e));
    } finally {
      if (seq === request.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load(false);
  }, [load]);

  const today = useMemo(() => {
    const sorted = [...notes].sort((a, b) => b.created_at - a.created_at);
    return sorted.filter((n) => isToday(n.created_at));
  }, [notes]);
  const weekMeetings = useMemo(() => {
    const cutoff = Date.now() - 7 * 86_400_000;
    return notes.filter(
      (n) => n.created_at >= cutoff && (!!n.transcript.trim() || !!n.summary.trim()),
    ).length;
  }, [notes]);
  // The parser reads the checked state from local storage; the version hook
  // above is what makes a checkbox change re-render this page.
  const openActions = collectActionItems(notes).filter((item) => !item.done);

  const stats = dashboard?.stats;
  const meetings = stats?.meetings ?? weekMeetings;
  const headerLine = [
    `${meetings} meeting${meetings === 1 ? "" : "s"}`,
    stats ? formatHours(stats.hours) : null,
    stats ? `${stats.people} people` : null,
  ]
    .filter(Boolean)
    .join(" · ");

  async function newNote() {
    const note = await ipc.createNote();
    useNotesStore.getState().upsertLocal(note);
    navigate(`/note/${note.id}`);
  }

  async function record() {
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
      <div className="mx-auto w-full max-w-[1180px] px-8 py-10 flex flex-col gap-5 @container">
        <header className="flex flex-wrap items-end justify-between gap-4">
          <div>
            <p className="nd-label">{longDate()}</p>
            <h1 className="mt-1 text-[34px] font-semibold leading-none tracking-[-0.02em]">
              Catch up
            </h1>
            <p className="mt-2 text-[13px] text-[var(--color-text-muted)] tabular-nums">
              {loaded ? headerLine : "Reading your library…"}
            </p>
          </div>
          <div className="flex items-center gap-2">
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
        </header>

        <HomeDashboard
          dashboard={dashboard}
          loading={loading}
          error={error}
          notes={notes}
          today={today}
          openActions={openActions}
          weekMeetings={weekMeetings}
          onRegenerate={() => void load(true)}
        />

        {notes.length > 0 && (
          <p className="text-[11px] text-[var(--color-text-disabled)]">
            The brief is written by your local model from the last seven days of recaps.{" "}
            <Link to="/all-notes" className="hover:text-[var(--color-text-muted)] hover:underline">
              Browse every note
            </Link>
            .
          </p>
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

function longDate(): string {
  return new Date().toLocaleDateString(undefined, {
    weekday: "long",
    day: "numeric",
    month: "long",
  });
}

function formatHours(hours: number): string {
  if (!hours) return "0 h";
  if (hours < 1) return `${Math.round(hours * 60)} min`;
  return `${hours.toFixed(1)} h`;
}
