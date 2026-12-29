import { useEffect, useState } from "react";
import { call, type Report, type Worktree } from "../api";
import { ago, count, size, sum } from "../format";
import { Command, Empty, FileCell, Footer, Head, Problem, Tick, useJob, useShared, Working } from "../ui";
import { useFolder } from "./Files";

export function WorktreesPage() {
  const { remove } = useShared();
  const job = useJob<Worktree[]>("worktrees");
  const { root, control } = useFolder();
  const [ticks, setTicks] = useState<Set<string>>(new Set());
  const run = () => { setTicks(new Set()); job.run({ root }); };
  useEffect(() => { run(); }, [root]);
  const rows = job.data ?? [];
  const ready = rows.filter((w) => !w.keep);
  const picked = ready.filter((w) => ticks.has(w.path));
  const bytes = sum(picked, (w) => w.bytes);
  const ignored = [...new Set(picked.flatMap((w) => w.ignored))];
  const table = (list: Worktree[]) => (
    <div className="panel scroll"><table>
      <thead><tr><th><span className="sr">Tick</span></th><th>Worktree</th><th>Made by</th><th>Last used</th><th className="num">Size</th></tr></thead>
      <tbody>
        {list.map((w) => (
          <tr key={w.path}>
            <td><Tick label={w.path} on={ticks.has(w.path)} disabled={!!w.keep} set={(on) => { const t = new Set(ticks); on ? t.add(w.path) : t.delete(w.path); setTicks(t); }} /></td>
            <td><FileCell path={w.path} />{w.keep ? <small className="flag">{w.keep}</small> : w.ignored.length > 0 && <small>Also holds {w.ignored.slice(0, 3).join(", ")}{w.ignored.length > 3 && ` and ${w.ignored.length - 3} more`}</small>}</td>
            <td>{w.agent ?? "You or another tool"}<small>for {w.project}</small></td><td>{ago(w.used)}</td><td className="num"><b>{size(w.bytes)}</b></td>
          </tr>
        ))}
      </tbody>
    </table></div>
  );

  return (
    <>
      <Head title="Worktrees">Extra copies of a project that coding agents such as Claude Code, Codex and Cursor work in, and often leave behind. Git is asked about each one, and only those with all their work saved elsewhere can be removed.</Head>
      <div className="filters">{control}</div>
      {job.error && <Problem>{job.error}</Problem>}
      {job.busy ? <Working label="Looking for worktrees" progress={job.progress} stop={job.stop} /> : job.data && (rows.length ? (
        <>
          {ready.length > 0 && <section><h2>Safe to remove<small>{size(sum(ready, (w) => w.bytes))}</small></h2><p className="dim">Nothing uncommitted, and every commit is pushed or merged.</p>{table(ready)}</section>}
          {rows.length > ready.length && <section><h2>Kept for you<small>{size(sum(rows.filter((w) => w.keep), (w) => w.bytes))}</small></h2><p className="dim">These may hold the only copy of some work, or an agent may be using them. They cannot be removed here.</p>{table(rows.filter((w) => w.keep))}</section>}
          <p className="dim">Branches stay in your project. Git forgets a removed worktree by itself after a while. To make it forget now, run this in the project:</p>
          <Command text="git worktree prune" />
          <Footer text={picked.length ? <><b>{size(bytes)}</b> in {count(picked.length, "worktree")}</> : `${count(rows.length, "worktree")}, ${size(sum(rows, (w) => w.bytes))}`}>
            <button className="primary" disabled={!picked.length} onClick={() => remove({
              what: count(picked.length, "worktree"), bytes, done: run,
              warn: ignored.length ? [`Git ignores these, so check that you have them elsewhere: ${ignored.slice(0, 8).join(", ")}${ignored.length > 8 ? ` and ${ignored.length - 8} more` : ""}`] : [],
              run: (how) => call<Report>("clean_worktrees", { paths: picked.map((w) => w.path), how }),
            })}>Remove</button>
          </Footer>
        </>
      ) : <Empty title="No worktrees found"><p>Nothing has been left behind by a coding agent here.</p></Empty>)}
    </>
  );
}
