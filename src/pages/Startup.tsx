import { useCallback, useEffect, useState } from "react";
import { call, openPlace, type StartupItem } from "../api";
import { Empty, Head, Problem, useShared } from "../ui";

export function StartupPage() {
  const { start } = useShared();
  const [items, setItems] = useState<StartupItem[] | null>(null);
  const [error, setError] = useState("");
  const load = useCallback(() => call<StartupItem[]>("startup").then(setItems, (e) => setError(e.message)), []);
  useEffect(() => { load(); }, [load]);
  const flip = async (i: StartupItem) => {
    setError("");
    try { await call("set_startup", { id: i.id, enabled: !i.enabled }); } catch (e) { setError((e as Error).message); }
    load();
  };
  return (
    <>
      <Head title="Startup items" actions={start.os === "mac" && <button onClick={() => openPlace("login-items")}>Open Login Items</button>}>
        Programs that start by themselves when you sign in. Switching one off does not remove it, and takes effect the next time you sign in.
      </Head>
      {error && <Problem>{error}</Problem>}
      {items && (items.length ? (
        <ul className="panel lines">
          {items.map((i) => (
            <li key={i.id}>
              <span>{i.name}<small className="cut" title={i.command}>{i.command}</small></span><small>{i.place}{!i.changeable && ". Change it in Task Manager"}</small>
              <label className="switch"><input type="checkbox" role="switch" checked={i.enabled} disabled={!i.changeable} onChange={() => flip(i)} aria-label={`Start ${i.name} when I sign in`} /></label>
            </li>
          ))}
        </ul>
      ) : <Empty title="Nothing starts by itself">{start.os === "mac" && <p>Some apps use Login Items in System Settings instead.</p>}</Empty>)}
    </>
  );
}
