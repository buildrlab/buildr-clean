import { useEffect, useMemo, useState } from "react";
import { type App, call, type Orphan, type Report } from "../api";
import { ago, count, size, sum } from "../format";
import { Dialog, Empty, Finder, Footer, Head, Outcome, Problem, Tick, undo, useJob, useShared, Where, Working } from "../ui";

export function AppsPage() {
  const { start, refresh, toast } = useShared();
  const job = useJob<App[]>("apps");
  const [words, setWords] = useState("");
  const [app, setApp] = useState<App | null>(null);
  const [rest, setRest] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [report, setReport] = useState<Report | null>(null);
  const windows = start.os === "windows";
  useEffect(() => { job.run(); }, []);
  const rows = useMemo(() => (job.data ?? []).filter((a) => `${a.name} ${a.publisher}`.toLowerCase().includes(words.toLowerCase())), [job.data, words]);
  const extra = (a: App) => sum(a.leftovers, (l) => l.bytes);
  const close = () => { if (report) job.run(); setApp(null); setReport(null); setError(""); };
  const go = async () => {
    setBusy(true);
    setError("");
    try { setReport(await call<Report>("uninstall", { id: app!.id, leftovers: rest })); await refresh(); } catch (e) { setError((e as Error).message); }
    setBusy(false);
  };

  return (
    <>
      <Head title="Uninstall apps">{windows ? "Opens each app's own uninstaller, the same one Windows Settings uses." : "Removes the app together with the settings and caches it would leave behind."}</Head>
      <div className="filters"><Finder value={words} set={setWords} label="Search apps" /></div>
      {job.error && <Problem>{job.error}</Problem>}
      {job.busy ? <Working label="Measuring your apps" progress={job.progress} stop={job.stop} /> : job.data && (rows.length ? (
        <div className="panel scroll"><table>
          <thead><tr><th>App</th><th>{windows ? "Made by" : "Files it would leave behind"}</th><th className="num">Size</th><th><span className="sr">Uninstall</span></th></tr></thead>
          <tbody>
            {rows.map((a) => (
              <tr key={a.id}>
                <td><b>{a.name}</b><small>{a.version}</small></td><td>{windows ? a.publisher : a.leftovers.length ? size(extra(a)) : "None"}</td><td className="num"><b>{a.bytes ? size(a.bytes) : "Not given"}</b></td>
                <td className="num"><button disabled={!a.removable} onClick={() => { setRest(true); setApp(a); }}>Uninstall</button></td>
              </tr>
            ))}
          </tbody>
        </table></div>
      ) : <Empty title="No apps found" />)}
      {start.os === "mac" && <Orphans />}
      {app && (report ? (
        <Dialog title={windows ? "Follow the uninstaller" : report.held ? `${app.name} is uninstalled` : `${app.name} is still here`} close={close}>
          {windows ? <p>{app.name} opened its own uninstaller. Finish the steps there.</p> : <Outcome report={report} />}
          {error && <Problem>{error}</Problem>}
          <div className="acts">{report.held > 0 && <button onClick={() => undo(report.id).then((t) => { toast(t); refresh(); close(); }, (e) => setError(e.message))}>Undo</button>}<button className="primary" onClick={close}>Close</button></div>
        </Dialog>
      ) : (
        <Dialog title={`Uninstall ${app.name}?`} close={close}>
          {!windows && <p>The app is held for {start.settings.hold_days} days, so you can put it back.</p>}
          {app.leftovers.length > 0 && (
            <>
              <label className="radio"><Tick label="Also remove its files" on={rest} set={setRest} /><span><b>Also remove its settings and caches</b><small>{count(app.leftovers.length, "item")}, {size(extra(app))}</small></span></label>
              <ul className="paths">{app.leftovers.map((l) => <li key={l.path}><Where path={l.path} /></li>)}</ul>
            </>
          )}
          {error && <Problem>{error}</Problem>}
          <div className="acts"><button onClick={close}>Cancel</button><button className="primary" disabled={busy} onClick={go}>{busy && <span className="spin" />}Uninstall</button></div>
        </Dialog>
      ))}
    </>
  );
}

/** Files whose app is no longer on this Mac. */
function Orphans() {
  const { remove } = useShared();
  const job = useJob<Orphan[]>("orphans");
  const [ticks, setTicks] = useState<Set<string>>(new Set());
  const picked = (job.data ?? []).filter((o) => ticks.has(o.id));
  const bytes = sum(picked, (o) => o.bytes);
  const look = () => { setTicks(new Set()); job.run(); };
  return (
    <>
      <section>
        <h2>Files from apps you already removed</h2>
        <p className="dim">Caches and logs named after an app that is not on this Mac any more, and not touched for three months. An app kept on another disk can show up here, so check the name first.</p>
        {job.error && <Problem>{job.error}</Problem>}
        {job.busy ? <Working label="Looking for leftovers" progress={job.progress} stop={job.stop} /> : <button onClick={look}>{job.data ? "Look again" : "Find leftovers"}</button>}
      </section>
      {!job.busy && job.data && (job.data.length ? (
        <ul className="panel lines">
          {job.data.map((o) => (
            <li key={o.id}>
              <Tick label={o.id} on={ticks.has(o.id)} set={(on) => { const n = new Set(ticks); on ? n.add(o.id) : n.delete(o.id); setTicks(n); }} />
              <details><summary>{o.id}<small>last used {ago(o.newest)}</small></summary><ul className="paths">{o.paths.map((p) => <li key={p}><Where path={p} /></li>)}</ul></details>
              <b>{size(o.bytes)}</b>
            </li>
          ))}
        </ul>
      ) : <Empty title="No leftovers found" />)}
      {picked.length > 0 && (
        <Footer text={<><b>{size(bytes)}</b> ticked</>}>
          <button className="primary" onClick={() => remove({ what: `files from ${count(picked.length, "removed app")}`, bytes, run: (how) => call<Report>("clean_orphans", { ids: picked.map((o) => o.id), how }), done: look })}>Remove {size(bytes)}</button>
        </Footer>
      )}
    </>
  );
}
