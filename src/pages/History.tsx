import { Undo2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { call, type HeldRun, type History } from "../api";
import { count, fileName, size, sum, when } from "../format";
import { Dialog, Empty, Head, Problem, undo, useShared, Where } from "../ui";

export function HistoryPage() {
  const { refresh, toast } = useShared();
  const [history, setHistory] = useState<History | null>(null);
  const [error, setError] = useState("");
  const [purging, setPurging] = useState<HeldRun | null>(null);
  const load = useCallback(() => call<History>("history").then(setHistory, (e) => setError(e.message)), []);
  useEffect(() => { load(); }, [load]);
  const act = async (work: () => Promise<string>) => {
    setError("");
    try { toast(await work()); } catch (e) { setError((e as Error).message); }
    setPurging(null);
    await Promise.all([load(), refresh()]).catch(() => {});
  };
  if (!history) return error ? <Problem>{error}</Problem> : null;
  const title = (id: string) => history.runs.find((r) => r.id === id)?.title ?? "Clean-up";
  return (
    <>
      <Head title="History and undo">{history.runs.length ? <>You have cleared <b>{size(sum(history.runs, (r) => r.freed + r.held))}</b> so far.</> : null}</Head>
      {error && <Problem>{error}</Problem>}
      {history.held.length > 0 && (
        <section>
          <h2>Held, and can be put back</h2>
          {history.held.map((h) => (
            <div key={h.id} className="panel held">
              <div><h3>{title(h.id)}</h3><p>{size(h.bytes)} in {count(h.items.length, "item")}. Deleted for good after {when(h.until)}.</p>
                <details><summary>Show what is held</summary><ul className="paths">{h.items.slice(0, 200).map((i) => <li key={i.path}><Where path={i.path} /><span>{size(i.bytes)}</span><button className="quiet" aria-label={`Put back ${fileName(i.path)}`} onClick={() => act(() => undo(h.id, [i.path]))}>Put back</button></li>)}</ul></details></div>
              <div className="acts"><button onClick={() => setPurging(h)}>Delete now</button><button className="primary" onClick={() => act(() => undo(h.id))}><Undo2 />{h.items.length > 1 ? "Put all back" : "Put back"}</button></div>
            </div>
          ))}
        </section>
      )}
      {history.runs.length ? (
        <section>
          <h2>Past cleanups</h2>
          <ul className="panel lines">
            {history.runs.map((r) => (
              <li key={r.id}>
                <details><summary>{r.title}<small>{when(r.time)}</small></summary>
                  <ul className="paths">{r.items.map((i) => <li key={i.label + i.held}>{i.label}<span>{size(i.bytes)}</span></li>)}{r.problems.map((p) => <li key={p} className="dim">{p}</li>)}</ul>
                </details><b>{size(r.freed + r.held)}</b>
              </li>
            ))}
          </ul>
        </section>
      ) : <Empty title="No cleanups yet"><p>Everything you clear is listed here, with a way to undo it where there is one.</p></Empty>}
      {purging && (
        <Dialog title="Delete these for good?" close={() => setPurging(null)}>
          <p>{size(purging.bytes)} comes back to your disk now, and it can no longer be undone.</p>
          <div className="acts"><button onClick={() => setPurging(null)}>Cancel</button><button className="danger" onClick={() => act(async () => `${size(await call<number>("purge", { id: purging.id }))} is free again`)}>Delete</button></div>
        </Dialog>
      )}
    </>
  );
}
