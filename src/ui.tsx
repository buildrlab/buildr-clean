import { Check, ChevronRight, Copy, FolderOpen, Search, TriangleAlert, X } from "lucide-react";
import { createContext, type ReactNode, useCallback, useContext, useEffect, useRef, useState } from "react";
import { call, type How, type Page, type Report, reveal, type Scan, type Settings, type Start } from "./api";
import { count, fileName, folderOf, short, size } from "./format";

// ---- Shared state --------------------------------------------------------------------------

export interface Shared {
  start: Start;
  scan: Scan | null;
  scanning: boolean;
  scanError: string;
  rescan: () => Promise<void>;
  refresh: () => Promise<void>;
  go: (page: Page) => void;
  /** Bytes the person asked for in easy mode. The Clean page plans for it, then clears it. */
  goal: number;
  setGoal: (bytes: number) => void;
  save: (change: Partial<Settings>) => Promise<void>;
  remove: (ask: Ask) => void;
  toast: (text: string) => void;
}
export const SharedContext = createContext<Shared>(null!);
export const useShared = () => useContext(SharedContext);

// ---- Long jobs -----------------------------------------------------------------------------

export interface Counter { files: number; bytes: number }

/** Shows how far a running job is. */
export function useProgress(job: string, busy: boolean): Counter | null {
  const [progress, set] = useState<Counter | null>(null);
  useEffect(() => {
    if (!busy) return set(null);
    const t = setInterval(() => call<Counter | null>("progress", { job }).then((p) => p && set(p), () => {}), 500);
    return () => clearInterval(t);
  }, [busy, job]);
  return progress;
}

/** Runs a long command, with progress and a way to stop it. Leaving the page stops it too. */
export function useJob<T>(name: string) {
  const [data, setData] = useState<T | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const job = useRef(`${name}-${Math.random()}`).current;
  const running = useRef(false);
  const progress = useProgress(job, busy);
  const stop = useCallback(() => { if (running.current) call("cancel", { job }).catch(() => {}); }, [job]);
  const run = useCallback(async (args: object = {}) => {
    running.current = true;
    setBusy(true);
    setError("");
    try {
      setData(await call<T>(name, { ...args, job }));
    } catch (e) {
      if ((e as Error).message !== "Stopped") setError((e as Error).message);
    }
    running.current = false;
    setBusy(false);
  }, [name, job]);
  useEffect(() => stop, [stop]);
  return { data, setData, busy, error, run, stop, progress };
}

export function Working({ label, progress, stop, verb = "read" }: { label: string; progress: Counter | null; stop?: () => void; verb?: string }) {
  return (
    <div className="working" role="status">
      <span className="spin" />
      <div>
        <b>{label}</b>
        <small>{progress?.files ? `${count(progress.files, "file")} ${verb}, ${size(progress.bytes)}` : "This can take a minute on a full disk."}</small>
      </div>
      {stop && <button onClick={stop}>Stop</button>}
    </div>
  );
}

// ---- Small parts ---------------------------------------------------------------------------

export function Head({ title, children, actions }: { title: string; children?: ReactNode; actions?: ReactNode }) {
  return (
    <header className="head">
      <div><h1>{title}</h1>{children && <p>{children}</p>}</div>
      {actions && <div className="acts">{actions}</div>}
    </header>
  );
}

export function Problem({ children }: { children: ReactNode }) {
  return <p className="problem" role="alert"><TriangleAlert />{children}</p>;
}

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return <div className="empty"><h2>{title}</h2>{children}</div>;
}

const SAFETY = { safe: "Safe", check: "Worth a check", careful: "Yours to decide" };
export const SafetyTag = ({ safety }: { safety: keyof typeof SAFETY }) => <span className={`tag ${safety}`}>{SAFETY[safety]}</span>;

export function Where({ path }: { path: string }) {
  const { start } = useShared();
  return (
    <span className="where">
      <bdi title={path}>{short(path, start.home)}</bdi>
      <button className="icon" onClick={() => reveal(path)} aria-label={`Show ${fileName(path)} in ${start.os === "windows" ? "Explorer" : "Finder"}`} title="Show in folder"><FolderOpen /></button>
    </span>
  );
}

export function FileCell({ path }: { path: string }) {
  return <><b className="cut" title={path}>{fileName(path)}</b><Where path={folderOf(path)} /></>;
}

export function Command({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <span className="command">
      <code>{text}</code>
      <button onClick={() => navigator.clipboard.writeText(text).then(() => { setCopied(true); setTimeout(() => setCopied(false), 1500); })}>
        {copied ? <Check /> : <Copy />}{copied ? "Copied" : "Copy"}
      </button>
    </span>
  );
}

export function Finder({ value, set, label }: { value: string; set: (v: string) => void; label: string }) {
  return <label className="search"><Search /><input type="search" placeholder={label} aria-label={label} value={value} onChange={(e) => set(e.target.value)} /></label>;
}

export function Picker<T extends string | number>({ label, value, set, options }: { label: string; value: T; set: (v: T) => void; options: [T, string][] }) {
  return (
    <label className="picker">{label}
      <select value={value} onChange={(e) => set(options.find(([v]) => String(v) === e.target.value)![0])}>
        {options.map(([v, text]) => <option key={v} value={v}>{text}</option>)}
      </select>
    </label>
  );
}

/** A tick box that can also show "some of these". */
export function Tick({ on, some, set, label, disabled }: { on: boolean; some?: boolean; set: (on: boolean) => void; label: string; disabled?: boolean }) {
  return <input type="checkbox" aria-label={label} checked={on} disabled={disabled} ref={(e) => { if (e) e.indeterminate = !on && !!some; }} onChange={() => set(!on)} />;
}

export function Bar({ part, whole }: { part: number; whole: number }) {
  return <span className="bar" aria-hidden><i style={{ width: `${Math.max(whole ? (part / whole) * 100 : 0, 0.5)}%` }} /></span>;
}

export const Chevron = ({ open }: { open: boolean }) => <ChevronRight className={open ? "chev open" : "chev"} />;

/** "I need 20 GB". */
export function Goal({ label, action, set }: { label: string; action: string; set: (bytes: number) => void }) {
  const [gb, setGb] = useState("20");
  const ok = Number(gb) > 0 && Number(gb) < 1e6;
  return (
    <form className="goal" onSubmit={(e) => { e.preventDefault(); if (ok) set(Math.round(Number(gb) * 1e9)); }}>
      <label>{label}<input type="number" min="0.1" step="any" value={gb} onChange={(e) => setGb(e.target.value)} />GB</label>
      <button disabled={!ok}>{action}</button>
    </form>
  );
}

/** Long lists stay quick by showing the first part. */
export function useMore(total: number, step = 100) {
  const [n, set] = useState(step);
  return { n, more: total > n ? <button className="more" onClick={() => set(n + step * 4)}>Show more ({(total - n).toLocaleString()} left)</button> : null };
}

export function Footer({ text, children }: { text: ReactNode; children: ReactNode }) {
  return <footer className="tray"><span>{text}</span>{children}</footer>;
}

// ---- Dialogs -------------------------------------------------------------------------------

export function Dialog({ title, close, children }: { title: string; close: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => { ref.current?.showModal(); }, []);
  return (
    <dialog ref={ref} onCancel={(e) => { e.preventDefault(); close(); }} aria-label={title}>
      <header><h2>{title}</h2><button className="icon" onClick={close} aria-label="Close"><X /></button></header>
      {children}
    </dialog>
  );
}

export interface Ask {
  /** "3 files" */
  what: string;
  bytes: number;
  /** Extra warnings, in the order they matter. */
  warn?: string[];
  /** Offer "delete safe things, hold the rest". */
  mixed?: boolean;
  /** Undefined lets the engine choose for each item. */
  run: (how: How | undefined) => Promise<Report>;
  done?: () => void;
}

/** Every removal in advanced mode is confirmed here, and its result is shown here. */
export function RemoveDialog({ ask, close }: { ask: Ask; close: () => void }) {
  const { start, refresh, toast } = useShared();
  const days = start.settings.hold_days;
  const [how, setHow] = useState<How | "auto">(start.settings.removal === "auto" ? (ask.mixed ? "auto" : "hold") : start.settings.removal);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [report, setReport] = useState<Report | null>(null);
  const progress = useProgress("clean", busy);

  if (report) {
    const finish = () => { close(); ask.done?.(); };
    return (
      <Dialog title={report.files ? "Done" : "Nothing was removed"} close={finish}>
        <Outcome report={report} />
        <div className="acts">
          {report.held > 0 && <button onClick={() => undo(report.id).then((t) => { toast(t); refresh(); finish(); }, (e) => setError(e.message))}>Undo</button>}
          <button className="primary" autoFocus onClick={finish}>Close</button>
        </div>
        {error && <Problem>{error}</Problem>}
      </Dialog>
    );
  }
  const go = async () => {
    setBusy(true);
    setError("");
    try { setReport(await ask.run(how === "auto" ? undefined : how)); await refresh(); } catch (e) { setError((e as Error).message); }
    setBusy(false);
  };
  const option = (value: How | "auto", title: string, text: string) => (
    <label className="radio"><input type="radio" name="how" checked={how === value} onChange={() => setHow(value)} /><span><b>{title}</b><small>{text}</small></span></label>
  );
  return (
    <Dialog title={`Remove ${ask.what}?`} close={close}>
      <p>This is {size(ask.bytes)} in total.</p>
      {ask.warn?.map((w) => <Problem key={w}>{w}</Problem>)}
      <fieldset>
        <legend>What should happen to them?</legend>
        {ask.mixed && option("auto", "Recommended", `Delete what rebuilds itself. Hold everything else for ${days} days so you can undo.`)}
        {option("hold", `Hold for ${days} days`, "You can put everything back until then. The space comes back when the time is up.")}
        {option("delete", "Delete now", "The space comes back straight away. This cannot be undone.")}
      </fieldset>
      {error && <Problem>{error}</Problem>}
      {busy && progress && <p role="status">{count(progress.files, "file")} done, {size(progress.bytes)}</p>}
      <div className="acts"><button onClick={close} disabled={busy}>Cancel</button><button className={how === "delete" ? "danger" : "primary"} disabled={busy} onClick={go}>{busy && <span className="spin" />}{how === "delete" ? "Delete" : "Remove"} {size(ask.bytes)}</button></div>
    </Dialog>
  );
}

/** Copies files to another disk, checks each copy, then removes the originals. */
export function MoveDialog({ paths, bytes, to, close }: { paths: string[]; bytes: number; to: string; close: (moved: boolean) => void }) {
  const { start } = useShared();
  const job = useJob<Report>("move_files");
  const began = useRef(false);
  useEffect(() => { if (!began.current) { began.current = true; job.run({ paths, to }); } }, []);
  return (
    <Dialog title={job.data ? (job.data.files ? `Moved ${count(job.data.files, "file")}` : "Nothing was moved") : `Moving ${count(paths.length, "file")}`} close={() => !job.busy && close(!!job.data?.files)}>
      <p>To {short(to, start.home)}</p>
      {job.busy && <>
        <Bar part={job.progress?.bytes ?? 0} whole={bytes} />
        <p role="status">{size(job.progress?.bytes ?? 0)} of {size(bytes)} copied. Each original is removed only after its copy has been read back and matches.</p>
        <div className="acts"><button onClick={job.stop}>Stop</button></div>
      </>}
      {job.error && <Problem>{job.error}</Problem>}
      {job.data && <Outcome report={job.data} />}
      {!job.busy && <div className="acts"><button className="primary" autoFocus onClick={() => close(!!job.data?.files)}>Close</button></div>}
    </Dialog>
  );
}

/** Puts back a whole cleanup, or only some of its paths. */
export async function undo(id: string, paths?: string[]): Promise<string> {
  const r = await call<{ restored: number; problems: string[] }>("restore", { id, paths });
  if (r.problems.length) throw new Error(`Put back ${count(r.restored, "item")}. ${r.problems[0]}`);
  return `Put back ${count(r.restored, "item")}`;
}

export function Outcome({ report }: { report: Report }) {
  const { start } = useShared();
  return (
    <div className="outcome">
      {report.freed > 0 && <p><b>{size(report.freed)}</b> is free again.</p>}
      {report.held > 0 && <p><b>{size(report.held)}</b> is held for {start.settings.hold_days} days in case you want it back.</p>}
      {start.os === "mac" && report.freed > 1e9 && report.free_after - report.free_before < report.freed / 2 && (
        <p className="dim">Finder may not show all of it yet. Time Machine can hold on to deleted files for about a day, then your Mac lets them go by itself.</p>
      )}
      {report.problem_count > 0 && (
        <details>
          <summary>{count(report.problem_count, "item")} left alone</summary>
          <ul>{report.problems.map((p) => <li key={p}>{p}</li>)}</ul>
        </details>
      )}
    </div>
  );
}
