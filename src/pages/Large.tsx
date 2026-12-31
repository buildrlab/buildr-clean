import { useEffect, useMemo, useState } from "react";
import { call, pickFolder, type FileRow, type Report } from "../api";
import { ago, count, size, sum } from "../format";
import { Empty, FileCell, Finder, Footer, Head, MoveDialog, Picker, Problem, Tick, useJob, useMore, useShared, Working } from "../ui";
import { useFolder } from "./Files";

export function LargePage() {
  const { remove } = useShared();
  const job = useJob<FileRow[]>("large");
  const { root, control } = useFolder();
  const [min, setMin] = useState(100);
  const [age, setAge] = useState(0);
  const [kind, setKind] = useState("all");
  const [words, setWords] = useState("");
  const [ticks, setTicks] = useState<Set<string>>(new Set());
  const [moving, setMoving] = useState<{ paths: string[]; bytes: number; to: string } | null>(null);
  const run = () => { setTicks(new Set()); job.run({ root, at_least: min * 1_000_000 }); };
  useEffect(() => { run(); }, [root, min]);

  const rows = useMemo(() => (job.data ?? []).filter((r) =>
    (kind === "all" || r.kind === kind) && (!age || r.modified < Date.now() / 1000 - age * 86400) && r.path.toLowerCase().includes(words.toLowerCase())), [job.data, kind, age, words]);
  const kinds = [...new Set((job.data ?? []).map((r) => r.kind))].sort();
  const { n, more } = useMore(rows.length);
  const picked = rows.filter((r) => ticks.has(r.path));
  const bytes = sum(picked, (r) => r.bytes);

  return (
    <>
      <Head title="Large files">The biggest files on this computer. Files that belong to an app are shown so you know, but only that app should remove them.</Head>
      <div className="filters">
        {control}
        <Picker label="At least" value={min} set={setMin} options={[[50, "50 MB"], [100, "100 MB"], [500, "500 MB"], [1000, "1 GB"], [5000, "5 GB"]]} />
        <Picker label="Not changed for" value={age} set={setAge} options={[[0, "Any time"], [90, "3 months"], [365, "1 year"], [1095, "3 years"]]} />
        <Picker label="Kind" value={kind} set={setKind} options={[["all", "All kinds"], ...kinds.map((k): [string, string] => [k, k])]} />
        <Finder value={words} set={setWords} label="Search" />
      </div>
      {job.error && <Problem>{job.error}</Problem>}
      {job.busy ? <Working label="Looking for large files" progress={job.progress} stop={job.stop} /> : job.data && (rows.length ? (
        <>
          <div className="panel scroll"><table>
            <thead><tr><th><span className="sr">Tick</span></th><th>File</th><th>Kind</th><th>Changed</th><th className="num">Size</th></tr></thead>
            <tbody>
              {rows.slice(0, n).map((r) => (
                <tr key={r.path}>
                  <td>{!r.app_data && <Tick label={r.path} on={ticks.has(r.path)} set={(on) => { const t = new Set(ticks); on ? t.add(r.path) : t.delete(r.path); setTicks(t); }} />}</td>
                  <td><FileCell path={r.path} />{r.synced && <small className="flag">In a synced folder. Removing it here removes it everywhere</small>}</td>
                  <td>{r.kind}{r.app_data && <small>Belongs to an app</small>}</td><td>{ago(r.modified)}</td><td className="num"><b>{size(r.bytes)}</b></td>
                </tr>
              ))}
            </tbody>
          </table></div>
          {more}
          <Footer text={picked.length ? <><b>{size(bytes)}</b> in {count(picked.length, "file")}</> : `${count(rows.length, "file")}, ${size(sum(rows, (r) => r.bytes))}`}>
            <span className="acts"><button disabled={!picked.length} onClick={() => pickFolder("Choose a folder on another disk").then((to) => to && setMoving({ paths: picked.map((r) => r.path), bytes, to }))}>Move to another disk</button>
            <button className="primary" disabled={!picked.length} onClick={() => remove({
              what: count(picked.length, "file"), bytes,
              warn: picked.some((r) => r.synced) ? ["Some of these are in a synced folder, so they disappear from your other devices too."] : [],
              run: (how) => call<Report>("clean_files", { paths: picked.map((r) => r.path), how }), done: run,
            })}>Remove</button></span>
          </Footer>
        </>
      ) : <Empty title="No files match"><p>Try a smaller size or another folder.</p></Empty>)}
      {moving && <MoveDialog {...moving} close={(moved) => { setMoving(null); if (moved) run(); }} />}
    </>
  );
}
