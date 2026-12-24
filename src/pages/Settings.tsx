import { useState } from "react";
import { call, type Every, openPlace, pickFolder, type Settings } from "../api";
import { Head, Picker, Problem, useShared, Where } from "../ui";

export function SettingsPage() {
  const { start, save, refresh, toast } = useShared();
  const s = start.settings;
  const [error, setError] = useState("");
  const schedule = async (every: Every) => {
    setError("");
    try { await call("schedule", { every }); toast(every === "never" ? "Regular cleaning is off" : `Safe items will be cleared every ${every}`); } catch (e) { setError((e as Error).message); }
    refresh();
  };
  const warn = async (gb: number) => {
    setError("");
    try { await call("warn_below", { gb }); toast(gb ? `You will get a message below ${gb} GB` : "Warnings are off"); } catch (e) { setError((e as Error).message); }
    refresh();
  };
  const choice = (value: Settings["removal"], title: string, text: string) => (
    <label className="radio"><input type="radio" name="removal" checked={s.removal === value} onChange={() => save({ removal: value })} /><span><b>{title}</b><small>{text}</small></span></label>
  );
  return (
    <>
      <Head title="Settings" />
      {error && <Problem>{error}</Problem>}
      <section className="panel pad form">
        <Picker label="Appearance" value={s.theme} set={(theme) => save({ theme })} options={[["system", "Same as my computer"], ["light", "Light"], ["dark", "Dark"]]} />
        {start.os !== "linux" && (
          <div><Picker label="Warn me when free space drops below" value={s.warn_below_gb} set={warn} options={[[0, "Never"], [10, "10 GB"], [25, "25 GB"], [50, "50 GB"], [100, "100 GB"]]} /><small>Looks once a day, even when buildr-clean is closed. Also warns when your disk could be full within two weeks.</small></div>
        )}
        {start.os !== "linux" && (
          <div><Picker label="Clean by itself" value={start.schedule} set={schedule} options={[["never", "Never"], ["week", "Every week"], ["month", "Every month"]]} /><small>Clears only the safe items from easy mode, at midday if your computer is on.</small></div>
        )}
      </section>
      <section className="panel pad form">
        <fieldset>
          <legend>When you remove something</legend>
          {choice("auto", "Recommended", "Delete what rebuilds itself, and hold the rest so you can undo.")}
          {choice("hold", "Always hold", "Everything can be undone. The space comes back later.")}
          {choice("delete", "Always delete", "The space comes back at once. Nothing can be undone.")}
        </fieldset>
        <Picker label="Hold things for" value={s.hold_days} set={(hold_days) => save({ hold_days })} options={[[1, "1 day"], [7, "7 days"], [14, "14 days"], [30, "30 days"]]} />
      </section>
      <section className="panel pad form">
        <h2>Never touch these</h2>
        {s.exclusions.length ? <ul className="paths">{s.exclusions.map((p) => <li key={p}><Where path={p} /><button onClick={() => save({ exclusions: s.exclusions.filter((x) => x !== p) })}>Remove from list</button></li>)}</ul> : <p className="dim">Add folders that buildr-clean should always leave alone.</p>}
        <button onClick={() => pickFolder().then((f) => { if (f && !s.exclusions.includes(f)) save({ exclusions: [...s.exclusions, f] }); })}>Add a folder</button>
      </section>
      <section className="panel pad form">
        <h2>Your own rules</h2>
        <p>Teach buildr-clean about an app it does not know by putting a rule file in its rules folder.</p>
        <button onClick={() => openPlace("rules-folder")}>Open the rules folder</button>
      </section>
      <p className="dim">buildr-clean {start.version}. Free and open source. It has no account, no tracking and no ads, and it never sends anything from your computer. <button className="link" onClick={() => openPlace("project")}>See the project</button></p>
    </>
  );
}
