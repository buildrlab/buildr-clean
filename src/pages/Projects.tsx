import { useEffect, useMemo, useState } from "react";
import { type Artifact, call, type Found, type GitHistory, type Report } from "../api";
import { ago, count, size, sum } from "../format";
import { Command, Empty, FileCell, Footer, Head, Picker, Problem, SafetyTag, Tick, useJob, useMore, useShared, Where, Working } from "../ui";
import { useFolder } from "./Files";

export function ProjectsPage() {
  const { remove } = useShared();
  const job = useJob<Artifact[]>("projects");
  const { root, control } = useFolder();
  const [age, setAge] = useState(0);
  const [ticks, setTicks] = useState<Set<string>>(new Set());
  const shared = useJob<Found[]>("packages");
  useEffect(() => { shared.run(); }, []);
  const git = useJob<GitHistory[]>("histories");
  const run = () => { setTicks(new Set()); job.run({ root }); git.run({ root }); };
  useEffect(() => { run(); }, [root]);
  const rows = useMemo(() => (job.data ?? []).filter((r) => !age || r.touched < Date.now() / 1000 - age * 86400), [job.data, age]);
  const { n, more } = useMore(rows.length);
  const picked = rows.filter((r) => ticks.has(r.path));
  const bytes = sum(picked, (r) => r.bytes);

  return (
    <>
      <Head title="Code and packages">Libraries and build results that your tools can download or make again. Your source code is never listed here.</Head>
      <section>
        <h2>Shared by all your projects<small>{shared.data && size(sum(shared.data, (f) => f.bytes))}</small></h2>
        {shared.error && <Problem>{shared.error}</Problem>}
        {shared.busy ? <Working label="Measuring package folders" progress={shared.progress} stop={shared.stop} /> : shared.data && (shared.data.length ? (
          <ul className="panel lines">
            {shared.data.map((f) => (
              <li key={f.id}>
                <details><summary><b>{f.manager}</b><small>{f.name}</small></summary><p className="dim">{f.what} {f.after} {f.tip}</p><ul className="paths">{f.items.slice(0, 20).map((i) => <li key={i.path}><Where path={i.path} /><span>{size(i.bytes)}</span></li>)}</ul></details>
                <SafetyTag safety={f.safety} /><b>{size(f.bytes)}</b>
                <button disabled={!!f.open_app} title={f.open_app ? `Close ${f.open_app} first` : undefined} onClick={() => remove({ what: f.name, bytes: f.bytes, mixed: f.safety === "safe", warn: f.safety === "careful" ? [f.after] : [], run: (how) => call<Report>("clean", { how, title: f.name, picks: [{ id: f.id }] }), done: () => shared.run() })}>Clear</button>
              </li>
            ))}
          </ul>
        ) : <p className="dim">No package manager has left anything here.</p>)}
      </section>
      <h2>Inside each project</h2>
      <div className="filters">
        {control}
        <Picker label="Project untouched for" value={age} set={setAge} options={[[0, "Any time"], [30, "1 month"], [90, "3 months"], [365, "1 year"]]} />
        {rows.length > 0 && !job.busy && <button onClick={() => setTicks(picked.length ? new Set() : new Set(rows.filter((r) => !r.keep && !r.caution).map((r) => r.path)))}>{picked.length ? "Untick all" : "Tick all"}</button>}
      </div>
      {job.error && <Problem>{job.error}</Problem>}
      {job.busy ? <Working label="Looking through your projects" progress={job.progress} stop={job.stop} /> : job.data && (rows.length ? (
        <>
          <div className="panel scroll"><table>
            <thead><tr><th><span className="sr">Tick</span></th><th>Folder</th><th>Get it back with</th><th>Project changed</th><th className="num">Size</th></tr></thead>
            <tbody>
              {rows.slice(0, n).map((r) => (
                <tr key={r.path}>
                  <td><Tick label={r.path} disabled={!!r.keep} on={ticks.has(r.path)} set={(on) => { const t = new Set(ticks); on ? t.add(r.path) : t.delete(r.path); setTicks(t); }} /></td>
                  <td><FileCell path={r.path} />{(r.keep || r.caution) && <small className="flag">{r.keep ?? r.caution}</small>}</td><td>{r.kind}<small><code>{r.rebuild}</code></small></td><td>{ago(r.touched)}</td><td className="num"><b>{size(r.bytes)}</b></td>
                </tr>
              ))}
            </tbody>
          </table></div>
          {more}
          <Footer text={picked.length ? <><b>{size(bytes)}</b> in {count(picked.length, "folder")}</> : `${count(rows.length, "folder")}, ${size(sum(rows, (r) => r.bytes))}`}>
            <button className="primary" disabled={!picked.length} onClick={() => remove({ what: count(picked.length, "folder"), bytes, run: (how) => call<Report>("clean_projects", { paths: picked.map((r) => r.path), how }), done: run })}>Remove</button>
          </Footer>
        </>
      ) : <Empty title="No project folders found"><p>Choose the folder where you keep your code, or a shorter time.</p></Empty>)}
      {git.data && git.data.length > 0 && (
        <section>
          <h2>Git histories to tidy<small>{size(sum(git.data, (h) => h.loose))}</small></h2>
          <p className="dim">Git keeps loose pieces until it tidies up. buildr-clean never changes a Git history, so run the command yourself. It keeps every branch and tag, and drops abandoned commits older than two weeks.</p>
          <ul className="panel lines updates">
            {git.data.map((h) => <li key={h.path}><span><FileCell path={h.path} /><small>{size(h.loose)} loose, of {size(h.bytes)}</small></span>{h.command && <Command text={h.command} />}</li>)}
          </ul>
        </section>
      )}
    </>
  );
}
