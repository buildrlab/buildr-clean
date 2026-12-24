import { useEffect, useState } from "react";
import { call, type Copies, type Report } from "../api";
import { ago, count, size, sum } from "../format";
import { Empty, FileCell, Footer, Head, Picker, Problem, Tick, useJob, useMore, useShared, Working } from "../ui";
import { useFolder } from "./Files";

export function DuplicatesPage() {
  const { remove } = useShared();
  const job = useJob<Copies[]>("duplicates");
  const { root, control } = useFolder();
  const [min, setMin] = useState(1);
  const [ticks, setTicks] = useState<Set<string>>(new Set());
  const run = () => { setTicks(new Set()); job.run({ root, at_least: min * 1_000_000 }); };
  const groups = job.data ?? [];
  const { n, more } = useMore(groups.length, 40);
  useEffect(() => { job.setData(null); }, [root, min]);

  const picked = groups.flatMap((g) => g.files.filter((f) => ticks.has(f.path)));
  const bytes = sum(picked, (f) => f.bytes);
  const synced = picked.some((f) => f.synced);
  const go = () => remove({
    what: count(picked.length, "copy", "copies"), bytes,
    warn: synced ? ["Some of these are in a synced folder, so they disappear from your other devices too."] : [],
    run: (how) => call<Report>("clean_duplicates", {
      how,
      groups: groups.map((g) => ({ keep: g.files.find((f) => !ticks.has(f.path))!.path, remove: g.files.filter((f) => ticks.has(f.path)).map((f) => f.path) })).filter((g) => g.remove.length),
    }),
    done: run,
  });

  return (
    <>
      <Head title="Duplicates">Files with exactly the same content. One of each is always kept. App files and code projects are left out, because they hold copies on purpose.</Head>
      <div className="filters">
        {control}
        <Picker label="At least" value={min} set={setMin} options={[[0.1, "100 KB"], [1, "1 MB"], [10, "10 MB"], [100, "100 MB"]]} />
        {!job.busy && <button className="primary" onClick={run}>Find duplicates</button>}
        {groups.length > 0 && !job.busy && <button onClick={() => setTicks(picked.length ? new Set() : new Set(groups.flatMap((g) => g.files.slice(1).map((f) => f.path))))}>{picked.length ? "Untick all" : "Tick all but one of each"}</button>}
      </div>
      {job.error && <Problem>{job.error}</Problem>}
      {job.busy ? <Working label="Comparing files" progress={job.progress} stop={job.stop} /> : job.data && !groups.length ? <Empty title="No duplicates found" /> : (
        <>
          {groups.slice(0, n).map((g) => {
            const left = g.files.filter((f) => !ticks.has(f.path)).length;
            return (
              <section key={g.files[0].path} className="panel copies">
                <h3>{count(g.files.length, "copy", "copies")}<small>{size(g.bytes)} could be freed</small></h3>
                <ul>
                  {g.files.map((f) => {
                    const on = ticks.has(f.path);
                    return (
                      <li key={f.path}>
                        <Tick label={f.path} on={on} disabled={!on && left === 1} set={(v) => { const t = new Set(ticks); v ? t.add(f.path) : t.delete(f.path); setTicks(t); }} />
                        <span className="grow"><FileCell path={f.path} /></span><small>{ago(f.modified)}</small><span className={on ? "tag careful" : "tag safe"}>{on ? "Remove" : "Keep"}</span>
                      </li>
                    );
                  })}
                </ul>
              </section>
            );
          })}
          {more}
          {groups.length > 0 && <Footer text={picked.length ? <><b>{size(bytes)}</b> in {count(picked.length, "copy", "copies")}</> : `${size(sum(groups, (g) => g.bytes))} of copies found`}><button className="primary" disabled={!picked.length} onClick={go}>Remove</button></Footer>}
        </>
      )}
    </>
  );
}
