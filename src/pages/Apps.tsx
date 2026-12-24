import { useEffect, useMemo, useState } from "react";
import { type App, call, type Report } from "../api";
import { count, size, sum } from "../format";
import { Dialog, Empty, Finder, Head, Outcome, Problem, Tick, undo, useJob, useShared, Where, Working } from "../ui";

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
