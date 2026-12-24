import { useEffect, useMemo, useState } from "react";
import { type Artifact, call, type Report } from "../api";
import { ago, count, size, sum } from "../format";
import { Empty, FileCell, Footer, Head, Picker, Problem, Tick, useJob, useMore, useShared, Working } from "../ui";
import { useFolder } from "./Files";

export function ProjectsPage() {
  const { remove } = useShared();
  const job = useJob<Artifact[]>("projects");
  const { root, control } = useFolder();
  const [age, setAge] = useState(0);
  const [ticks, setTicks] = useState<Set<string>>(new Set());
  const run = () => { setTicks(new Set()); job.run({ root }); };
  useEffect(() => { run(); }, [root]);
  const rows = useMemo(() => (job.data ?? []).filter((r) => !age || r.touched < Date.now() / 1000 - age * 86400), [job.data, age]);
  const { n, more } = useMore(rows.length);
  const picked = rows.filter((r) => ticks.has(r.path));
  const bytes = sum(picked, (r) => r.bytes);

  return (
    <>
      <Head title="Code projects">Folders a build or install can make again, such as node_modules and target. Your source code is never listed here.</Head>
      <div className="filters">
        {control}
        <Picker label="Project untouched for" value={age} set={setAge} options={[[0, "Any time"], [30, "1 month"], [90, "3 months"], [365, "1 year"]]} />
        {rows.length > 0 && !job.busy && <button onClick={() => setTicks(picked.length ? new Set() : new Set(rows.map((r) => r.path)))}>{picked.length ? "Untick all" : "Tick all"}</button>}
      </div>
      {job.error && <Problem>{job.error}</Problem>}
      {job.busy ? <Working label="Looking through your projects" progress={job.progress} stop={job.stop} /> : job.data && (rows.length ? (
        <>
          <div className="panel scroll"><table>
            <thead><tr><th><span className="sr">Tick</span></th><th>Folder</th><th>Get it back with</th><th>Project changed</th><th className="num">Size</th></tr></thead>
            <tbody>
              {rows.slice(0, n).map((r) => (
                <tr key={r.path}>
                  <td><Tick label={r.path} on={ticks.has(r.path)} set={(on) => { const t = new Set(ticks); on ? t.add(r.path) : t.delete(r.path); setTicks(t); }} /></td>
                  <td><FileCell path={r.path} /></td><td>{r.kind}<small><code>{r.rebuild}</code></small></td><td>{ago(r.touched)}</td><td className="num"><b>{size(r.bytes)}</b></td>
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
    </>
  );
}
