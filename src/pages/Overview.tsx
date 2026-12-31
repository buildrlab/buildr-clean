import { ArrowRight, FileDown, RotateCcw, TrendingUp } from "lucide-react";
import { useEffect, useState } from "react";
import { call, openPlace, reveal } from "../api";
import { ago, size, sum } from "../format";
import { Bar, Command, Head, Problem, useProgress, useShared, Working } from "../ui";

export const GROUP_NAMES: Record<string, string> = {
  system: "System", browsers: "Web browsers", apps: "Apps", ai: "AI tools", developer: "Developer tools", privacy: "Privacy", personal: "Your files",
};

export function OverviewPage() {
  const { start, scan, scanning, scanError, rescan, go, toast } = useShared();
  const progress = useProgress("scan", scanning);
  useEffect(() => { if (!scan && !scanning) rescan(); }, []);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState("");
  const saveReport = async () => {
    setSaving(true);
    setSaveError("");
    try { const path = await call<string>("save_report"); reveal(path); toast(/[\\/]Downloads[\\/]/.test(path) ? "Saved in your Downloads folder" : "Saved in your home folder"); } catch (e) { setSaveError((e as Error).message); }
    setSaving(false);
  };
  const groups = Object.entries(GROUP_NAMES)
    .map(([id, name]) => ({ id, name, bytes: sum(scan?.found.filter((f) => f.group === id) ?? [], (f) => f.bytes) }))
    .concat({ id: "models", name: "AI models", bytes: sum(scan?.ai.models ?? [], (m) => m.bytes) })
    .filter((g) => g.bytes > 0).sort((a, b) => b.bytes - a.bytes);
  const most = Math.max(...groups.map((g) => g.bytes), 1);

  return (
    <>
      <Head title="Overview" actions={<><button onClick={saveReport} disabled={saving || scanning}>{saving ? <span className="spin" /> : <FileDown />}Save a report</button><button onClick={rescan} disabled={scanning}><RotateCcw />Scan again</button></>} />
      {saveError && <Problem>{saveError}</Problem>}
      <section className="disks">
        {(scan?.disks ?? start.disks).map((d) => (
          <div key={d.mount} className="panel pad">
            <h2>{d.name && d.name.length < 30 && !d.name.startsWith("/") ? d.name : d.main ? "Main disk" : d.mount}</h2>
            <p className="figure">{size(d.free)}<small>free of {size(d.total)}</small></p>
            <Bar part={d.total - d.free} whole={d.total} />
          </div>
        ))}
      </section>
      {start.full_access === false && <p className="note">Your Mac is hiding some folders, so sizes may be too low. <button className="link" onClick={() => openPlace("full-disk-access")}>Allow Full Disk Access</button>, then open the app again.</p>}
      {start.rule_problems.map((p) => <Problem key={p}>One of your own rule files has a mistake. {p}</Problem>)}
      {scanError && <Problem>{scanError}</Problem>}
      {scanning && <Working label="Scanning" progress={progress} stop={() => call("cancel", { job: "scan" })} />}
      {scan && !scanning && (
        <>
          <section>
            <h2>What you could clear</h2>
            <ul className="panel bars">
              {groups.map((g) => (
                <li key={g.id}><button onClick={() => go(g.id === "models" ? "ai" : "clean")}><span>{g.name}</span><Bar part={g.bytes} whole={most} /><b>{size(g.bytes)}</b></button></li>
              ))}
              {!groups.length && <li className="pad">Nothing to clear right now.</li>}
            </ul>
          </section>
          {scan.growth.length > 0 && (
            <section>
              <h2>What grew since {ago(scan.growth[0].since)}</h2>
              <ul className="panel lines">{scan.growth.map((g) => <li key={g.name}><TrendingUp /><span>{g.name}</span><b>+{size(g.grew)}</b></li>)}</ul>
            </section>
          )}
          {scan.advice.length > 0 && (
            <section>
              <h2>Advice</h2>
              <ul className="tips">
                {scan.advice.map((a) => (
                  <li key={a.id} className="panel">
                    <div><h3>{a.title}</h3><p>{a.why}</p>{a.warn && <p className="dim">{a.warn}</p>}{a.command && <Command text={a.command} />}</div>
                    {a.page && <button onClick={() => go(a.page!)}>Show me<ArrowRight /></button>}
                  </li>
                ))}
              </ul>
            </section>
          )}
        </>
      )}
    </>
  );
}
