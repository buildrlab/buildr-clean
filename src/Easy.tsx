import { ArrowRight, Check, RotateCcw, Undo2 } from "lucide-react";
import { useEffect, useState } from "react";
import { call, type Found, openPlace, type Report } from "./api";
import { count, size, sum } from "./format";
import { Bar, Chevron, Goal, Outcome, Problem, Tick, undo, useProgress, useShared, Working } from "./ui";

const GROUPS: Record<string, [string, string]> = {
  system: ["System leftovers", "Temporary files, old logs and crash reports."],
  browsers: ["Web browsers", "Copies of pages and pictures. You stay signed in."],
  apps: ["Your apps", "Things apps can download or make again."],
  ai: ["AI tools", "Old versions, logs and caches. Your chats and models stay."],
};

function DiskLine() {
  const { start, scan } = useShared();
  const disk = (scan?.disks ?? start.disks).find((d) => d.main);
  if (!disk) return null;
  return (
    <section className="disk" aria-label="Disk space">
      <Bar part={disk.total - disk.free} whole={disk.total} />
      <p><b>{size(disk.free)} free</b> of {size(disk.total)}</p>
    </section>
  );
}

export function Easy() {
  const { start, scan, scanning, scanError, rescan, refresh, go, setGoal, toast } = useShared();
  const [off, setOff] = useState<Set<string>>(new Set(["trash"]));
  const [open, setOpen] = useState("");
  const [cleaning, setCleaning] = useState(false);
  const [error, setError] = useState("");
  const [report, setReport] = useState<Report | null>(null);
  const progress = useProgress("scan", scanning);
  const cleared = useProgress("clean", cleaning);
  const [undone, setUndone] = useState(false);
  useEffect(() => { if (scanning) setReport(null); }, [scanning]);

  if (cleaning) return <div className="hero"><Working label="Cleaning up" progress={cleared} verb="cleared" /></div>;

  if (report) {
    return (
      <div className="hero done">
        <span className="badge"><Check /></span>
        <h1>{undone ? "Everything is back" : report.freed > 0 ? <>You got back <em>{size(report.freed)}</em></> : report.held > 0 ? <>Set aside <em>{size(report.held)}</em></> : "Nothing needed cleaning"}</h1>
        {!undone && <Outcome report={report} />}
        <DiskLine />
        {error && <Problem>{error}</Problem>}
        <div className="acts">
          {report.held > 0 && !undone && <button onClick={() => undo(report.id).then((t) => { toast(t); setUndone(true); refresh(); }, (e) => setError(e.message))}><Undo2 />Undo</button>}
          <button className="primary" onClick={() => { setReport(null); setUndone(false); rescan(); }}><RotateCcw />Check again</button>
        </div>
      </div>
    );
  }

  if (scanning) return <div className="hero"><Working label="Looking for things you do not need" progress={progress} stop={() => call("cancel", { job: "scan" })} /></div>;

  if (!scan) {
    return (
      <div className="hero">
        <h1>Let's make some room</h1>
        <p>buildr-clean finds files your computer no longer needs and explains each one in plain words. Nothing is removed until you say so.</p>
        <DiskLine />
        {scanError && <Problem>{scanError}</Problem>}
        {start.full_access === false && (
          <p className="note">Your Mac is hiding some folders from buildr-clean. To check those too, <button className="link" onClick={() => openPlace("full-disk-access")}>allow Full Disk Access</button> and open the app again. You can also carry on without it.</p>
        )}
        <button className="primary big" autoFocus onClick={rescan}>Find what I can clear</button>
      </div>
    );
  }

  const easy = scan.found.filter((f) => f.easy);
  const ready = easy.filter((f) => !f.open_app);
  const waiting = easy.filter((f) => f.open_app);
  const trash = scan.found.find((f) => f.kind === "trash");
  const rows: [string, string, string, Found[]][] = Object.entries(GROUPS)
    .map(([id, [name, text]]): [string, string, string, Found[]] => [id, name, text, ready.filter((f) => f.group === id)])
    .filter(([, , , list]) => list.length);
  if (trash) rows.push(["trash", trash.name, "Files you already deleted. Once emptied they cannot come back.", [trash]]);
  const chosen = rows.filter(([id]) => !off.has(id)).flatMap(([, , , list]) => list);
  const total = sum(chosen, (f) => f.bytes);
  const tips = scan.advice.slice(0, 3);

  const clean = async () => {
    setCleaning(true);
    setError("");
    try {
      setReport(await call<Report>("clean", { picks: chosen.map((f) => ({ id: f.id })), title: "Easy clean" }));
      await refresh();
    } catch (e) { setError((e as Error).message); }
    setCleaning(false);
  };

  return (
    <div className="results">
      <div className="hero">
        <h1>{total > 0 ? <>You can clear <em>{size(total)}</em></> : rows.length ? "Tick what you want to clear" : "Your computer is already tidy"}</h1>
        <p>{rows.length ? "Everything ticked is safe to clear. Your documents, photos and passwords are not touched." : "There is nothing safe to clear right now."}</p>
        {error && <Problem>{error}</Problem>}
        {rows.length > 0 ? <button className="primary big" disabled={!total} onClick={clean}>Clear {size(total)}</button> : <button onClick={rescan}><RotateCcw />Check again</button>}
      </div>

      {rows.length > 0 && (
        <ul className="panel groups">
          {rows.map(([id, name, text, list]) => (
            <li key={id}>
              <div className="row">
                <Tick on={!off.has(id)} label={name} set={(on) => { const next = new Set(off); on ? next.delete(id) : next.add(id); setOff(next); }} />
                <button className="grow" aria-expanded={open === id} onClick={() => setOpen(open === id ? "" : id)}>
                  <span><b>{name}</b><small>{text}</small></span><strong>{size(sum(list, (f) => f.bytes))}</strong><Chevron open={open === id} />
                </button>
              </div>
              {open === id && <dl>{list.map((f) => <div key={f.id}><dt>{f.name}<span>{size(f.bytes)}</span></dt><dd>{f.what} {f.after}</dd></div>)}</dl>}
            </li>
          ))}
        </ul>
      )}

      {waiting.length > 0 && (
        <p className="note">Close {[...new Set(waiting.map((f) => f.open_app))].join(", ")} to clear another {size(sum(waiting, (f) => f.bytes))}, then <button className="link" onClick={rescan}>check again</button>.</p>
      )}

      <section className="panel pad ask">
        <div><h2>Need more room than this?</h2><p className="dim">Say how much. You get a list of what could go, and choose from it yourself.</p></div>
        <Goal label="I need" action="Show me how" set={(bytes) => { setGoal(bytes); go("clean"); }} />
      </section>

      {tips.length > 0 && (
        <section>
          <h2>Bigger things worth a look</h2>
          <p className="dim">These are yours to decide, so they are never cleared for you.</p>
          <ul className="tips">
            {tips.map((t) => (
              <li key={t.id} className="panel">
                <div><h3>{t.title}</h3><p>{t.why}</p></div>
                <button onClick={() => go(t.page ?? "overview")}>Show me<ArrowRight /></button>
              </li>
            ))}
          </ul>
        </section>
      )}
      <p className="dim">Looked through {count(scan.found.length, "kind")} of files on this computer. Nothing left your computer.</p>
    </div>
  );
}
