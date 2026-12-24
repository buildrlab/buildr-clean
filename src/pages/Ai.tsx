import { RotateCcw } from "lucide-react";
import { useEffect, useState } from "react";
import { type AiOverview, call, type Model, type Report, type Tool } from "../api";
import { ago, count, size, sum } from "../format";
import { Bar, Chevron, Command, Empty, Footer, Head, Problem, SafetyTag, Tick, useJob, useShared, Where, Working } from "../ui";

const KINDS: Record<string, string> = { agent: "Coding agent", editor: "AI editor", app: "Desktop app", models: "Runs or stores models" };

function Parts({ tool }: { tool: Tool }) {
  const [parts, setParts] = useState<Tool[] | null>(null);
  const [error, setError] = useState("");
  useEffect(() => { call<Tool[]>("ai_inside", { path: tool.path }).then(setParts, (e) => setError(e.message)); }, [tool.path]);
  if (error) return <Problem>{error}</Problem>;
  if (!parts) return <p className="more-info"><span className="spin" /></p>;
  return <div className="more-info"><Where path={tool.path} /><ul>{parts.map((p) => <li key={p.path}><span className="grow">{p.name}</span><span>{size(p.bytes)}</span></li>)}</ul></div>;
}

export function AiPage() {
  const { scan, go, remove, rescan } = useShared();
  const job = useJob<AiOverview>("ai");
  const [ticks, setTicks] = useState<Set<string>>(new Set());
  const [open, setOpen] = useState("");
  useEffect(() => { scan ? job.setData(scan.ai) : job.run(); }, [scan]);
  const ai = job.data;
  const rules = (scan?.found ?? []).filter((f) => f.group === "ai");
  const picked = (ai?.models ?? []).filter((m) => ticks.has(m.id));
  const bytes = sum(picked, (m) => m.bytes);
  const bothCopies = picked.filter((m) => m.twin && picked.some((o) => m.twin === `${o.name} in ${o.tool}`));
  const advice = (scan?.advice ?? []).filter((a) => a.page === "ai" || a.id === "claude-retention");

  const go2 = () => remove({
    what: count(picked.length, "AI item"),
    bytes,
    warn: bothCopies.length ? [`You ticked every copy of ${bothCopies[0].name}. Untick one to keep the model.`] : [],
    run: (how) => call<Report>("clean_models", { ids: picked.map((m) => m.id), how }),
    done: () => { setTicks(new Set()); rescan(); },
  });
  const row = (m: Model) => (
    <tr key={m.id}>
      <td><Tick label={m.name} on={ticks.has(m.id)} set={(on) => { const n = new Set(ticks); on ? n.add(m.id) : n.delete(m.id); setTicks(n); }} /></td>
      <td>
        <b>{m.name}</b>
        {m.twin && <small className="flag">Same file as {m.twin}</small>}
        {m.too_big && <small className="flag">Probably too big for this computer's memory</small>}
        {m.notes.map((n) => <small key={n}>{n}</small>)}
      </td>
      <td>{m.tool}</td><td>{ago(m.modified)}</td><td className="num"><b>{size(m.bytes)}</b></td>
    </tr>
  );

  return (
    <>
      <Head title="AI storage" actions={<button onClick={rescan} disabled={job.busy}><RotateCcw />Scan again</button>}>
        What AI models, coding agents and AI apps keep on this computer{ai ? <>, <b>{size(sum(ai.tools, (t) => t.bytes))}</b> in all</> : ""}.
      </Head>
      {job.error && <Problem>{job.error}</Problem>}
      {job.busy && <Working label="Looking for AI tools and models" progress={job.progress} stop={job.stop} />}
      {ai && !job.busy && !ai.tools.length && !ai.models.length && <Empty title="No AI tools found"><p>buildr-clean knows Ollama, LM Studio, Hugging Face, Claude Code, Codex, Cursor and more. None of them keep files here.</p></Empty>}
      {ai && ai.tools.length > 0 && (
        <section>
          <h2>By tool</h2>
          <ul className="panel bars">
            {ai.tools.map((t) => (
              <li key={t.name}>
                <button aria-expanded={open === t.name} onClick={() => setOpen(open === t.name ? "" : t.name)}><span>{t.name}<small>{KINDS[t.kind]}</small></span><Bar part={t.bytes} whole={ai.tools[0].bytes} /><b>{size(t.bytes)}</b><Chevron open={open === t.name} /></button>
                {open === t.name && <Parts tool={t} />}
              </li>
            ))}
          </ul>
        </section>
      )}
      {advice.length > 0 && (
        <section><h2>Advice</h2><ul className="tips">{advice.map((a) => <li key={a.id} className="panel"><div><h3>{a.title}</h3><p>{a.why}</p>{a.warn && <p className="dim">{a.warn}</p>}{a.command && <Command text={a.command} />}</div></li>)}</ul></section>
      )}
      {ai && ai.models.length > 0 && (
        <section>
          <h2>Models and datasets<small>This computer has {size(ai.memory)} of memory</small></h2>
          <div className="panel scroll"><table>
            <thead><tr><th><span className="sr">Tick</span></th><th>Name</th><th>Tool</th><th>Downloaded</th><th className="num">Frees</th></tr></thead>
            <tbody>{ai.models.map(row)}</tbody>
          </table></div>
        </section>
      )}
      {rules.length > 0 && (
        <section>
          <h2>Sessions, logs and caches</h2>
          <ul className="panel lines">{rules.map((f) => <li key={f.id}><span>{f.name}<small>{f.what}</small></span><SafetyTag safety={f.safety} /><b>{size(f.bytes)}</b></li>)}</ul>
          <button onClick={() => go("clean")}>Choose what to clear</button>
        </section>
      )}
      {ai && ai.models.length > 0 && <Footer text={picked.length ? <><b>{size(bytes)}</b> in {count(picked.length, "item")}</> : "Tick models to remove them"}><button className="primary" disabled={!picked.length} onClick={go2}>Remove</button></Footer>}
    </>
  );
}
