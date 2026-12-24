import { RotateCcw } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { call, type Found, type Plan, type Report } from "../api";
import { ago, count, size, sum } from "../format";
import { Chevron, Empty, Finder, Footer, Goal, Head, Picker, Problem, SafetyTag, Tick, useProgress, useShared, Where, Working } from "../ui";
import { GROUP_NAMES } from "./Overview";

/** For each ticked rule: every path, or only some of them. */
type Ticks = Map<string, Set<string>>;

export function CleanPage() {
  const { scan, scanning, scanError, rescan, remove, start, goal, setGoal } = useShared();
  const [plan, setPlan] = useState<(Plan & { goal: number }) | null>(null);
  const [planError, setPlanError] = useState("");
  const progress = useProgress("scan", scanning);
  const [ticks, setTicks] = useState<Ticks>(new Map());
  const [open, setOpen] = useState<Set<string>>(new Set());
  const [words, setWords] = useState("");
  const [safety, setSafety] = useState("all");
  useEffect(() => { if (!scan && !scanning) rescan(); }, []);
  // Safe things start ticked. Everything else waits for a decision.
  useEffect(() => {
    setTicks(new Map((scan?.found ?? []).filter((f) => f.safety === "safe" && !f.open_app).map((f) => [f.id, new Set(f.items.map((i) => i.path))])));
    setPlan(null);
  }, [scan]);
  useEffect(() => {
    if (!goal || !scan || scanning) return;
    setGoal(0);
    setPlanError("");
    const found = scan.found.map(({ id, safety, group, kind, bytes, open_app }) => ({ id, safety, group, kind, bytes, open_app }));
    call<Plan>("plan", { found, goal }).then((p) => {
      setPlan({ ...p, goal });
      setWords("");
      setSafety("all");
      setTicks(new Map(scan.found.filter((f) => p.ids.includes(f.id)).map((f) => [f.id, new Set(f.items.map((i) => i.path))])));
    }, (e) => setPlanError(e.message));
  }, [goal, scan, scanning]);

  const shown = useMemo(() => (scan?.found ?? []).filter((f) =>
    (safety === "all" || f.safety === safety) && `${f.name} ${f.what} ${f.id}`.toLowerCase().includes(words.toLowerCase())), [scan, safety, words]);
  const put = (f: Found, paths: string[]) => {
    const next = new Map(ticks);
    paths.length ? next.set(f.id, new Set(paths)) : next.delete(f.id);
    setTicks(next);
  };
  const picked = (scan?.found ?? []).filter((f) => ticks.has(f.id));
  const bytes = sum(picked, (f) => sum(f.items.filter((i) => ticks.get(f.id)!.has(i.path)), (i) => i.bytes));

  const later = sum(scan?.found.filter((f) => plan?.ids.includes(f.id) && (f.safety !== "safe" || start.settings.removal === "hold")) ?? [], (f) => f.bytes);

  const go = () => remove({
    what: count(picked.length, "kind of file", "kinds of files"),
    bytes,
    mixed: true,
    warn: [
      ...picked.filter((f) => f.safety === "careful").map((f) => `${f.name}: ${f.after}`),
      ...picked.filter((f) => f.kind === "trash").map(() => "Emptying the Trash or Recycle Bin always deletes. It cannot be undone."),
    ],
    run: (how) => call<Report>("clean", {
      how, title: "Clean",
      picks: picked.map((f) => ({ id: f.id, paths: ticks.get(f.id)!.size === f.items.length ? null : [...ticks.get(f.id)!] })),
    }),
    done: rescan,
  });

  return (
    <>
      <Head title="Clean" actions={<button onClick={rescan} disabled={scanning}><RotateCcw />Scan again</button>}>Open any row to see what it is, what happens when it goes, and the exact files.</Head>
      {scanError && <Problem>{scanError}</Problem>}
      {scanning && <Working label="Scanning" progress={progress} stop={() => call("cancel", { job: "scan" })} />}
      {scan && !scanning && (
        <>
          <section className="panel pad ask">
            <div role="status">
              <h2>{!plan ? "Need a certain amount of space?" : plan.short ? `Only ${size(plan.bytes)} of ${size(plan.goal)} can go` : `A plan for ${size(plan.goal)}`}</h2>
              <p className="dim">
                {!plan ? "This ticks the gentlest things that add up to it. Your own files and the Trash are never part of a plan."
                  : <>{plan.ids.length ? `${count(plan.ids.length, "kind of file", "kinds of files")} ticked below, ${size(plan.bytes)} in total. ` : ""}{later > 0 && start.settings.removal !== "delete" && `${size(later)} of it comes back after ${start.settings.hold_days} days, or straight away if you choose Delete now. `}{plan.short > 0 && "For the rest, look at AI storage, Large files and the Trash."}</>}
              </p>
            </div>
            <Goal label="I need" action="Plan it" set={setGoal} />
          </section>
          {planError && <Problem>{planError}</Problem>}
          <div className="filters">
            <Finder value={words} set={setWords} label="Search" />
            <Picker label="Show" value={safety} set={setSafety} options={[["all", "Everything"], ["safe", "Safe only"], ["check", "Worth a check"], ["careful", "Yours to decide"]]} />
          </div>
          {!shown.length && <Empty title="Nothing here"><p>{scan.found.length ? "Try another search or filter." : "This computer is already tidy."}</p></Empty>}
          {Object.entries(GROUP_NAMES).map(([group, name]) => {
            const list = shown.filter((f) => f.group === group);
            if (!list.length) return null;
            return (
              <section key={group}>
                <h2>{name}<small>{size(sum(list, (f) => f.bytes))}</small></h2>
                <ul className="panel groups">
                  {list.map((f) => {
                    const on = ticks.get(f.id);
                    const isOpen = open.has(f.id);
                    return (
                      <li key={f.id}>
                        <div className="row">
                          <Tick label={f.name} on={on?.size === f.items.length} some={!!on} disabled={!!f.open_app} set={(v) => put(f, v ? f.items.map((i) => i.path) : [])} />
                          <button className="grow" aria-expanded={isOpen} onClick={() => { const n = new Set(open); isOpen ? n.delete(f.id) : n.add(f.id); setOpen(n); }}>
                            <span><b>{f.name}</b>{f.open_app && <small>Close {f.open_app} first, then scan again</small>}</span><SafetyTag safety={f.safety} /><strong>{size(f.bytes)}</strong><Chevron open={isOpen} />
                          </button>
                        </div>
                        {isOpen && (
                          <div className="more-info">
                            <p>{f.what}</p><p><b>If you clear it:</b> {f.after}</p>{f.tip && <p><b>Tip:</b> {f.tip}</p>}
                            <ul>
                              {f.items.slice(0, 200).map((i) => (
                                <li key={i.path}>
                                  <Tick label={i.path} on={!!on?.has(i.path)} disabled={!!f.open_app || f.kind === "trash"} set={(v) => { const n = new Set(on); v ? n.add(i.path) : n.delete(i.path); put(f, [...n]); }} />
                                  <Where path={i.path} /><small>{i.newest ? ago(i.newest) : ""}</small><span>{size(i.bytes)}</span>
                                </li>
                              ))}
                              {f.items.length > 200 && <li><small>and {(f.items.length - 200).toLocaleString()} more</small></li>}
                            </ul>
                          </div>
                        )}
                      </li>
                    );
                  })}
                </ul>
              </section>
            );
          })}
          <Footer text={picked.length ? <><b>{size(bytes)}</b> ticked</> : "Nothing ticked"}><button className="primary" disabled={!picked.length} onClick={go}>Clean {size(bytes)}</button></Footer>
        </>
      )}
    </>
  );
}
