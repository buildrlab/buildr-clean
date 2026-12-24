import { RotateCcw } from "lucide-react";
import type { Manager } from "../api";
import { count } from "../format";
import { Command, Empty, Head, Problem, useJob, useShared, Working } from "../ui";

export function UpdatesPage() {
  const { start } = useShared();
  const job = useJob<Manager[]>("updates");
  const windows = start.os === "windows";
  return (
    <>
      <Head title="App updates" actions={job.data && !job.busy && <button onClick={() => job.run()}><RotateCcw />Check again</button>}>
        Apps and tools with a newer version, from {windows ? "winget, Chocolatey and npm" : "Homebrew and npm"}. Copy a command to update one.
      </Head>
      {job.error && <Problem>{job.error}</Problem>}
      {job.busy && <Working label="Asking your package managers" progress={null} stop={job.stop} />}
      {!job.busy && !job.data && (
        <div className="panel pad ask">
          <p>This asks the package managers on your computer, and they go online to check. buildr-clean itself sends nothing.</p>
          <button className="primary" onClick={() => job.run()}>Check for updates</button>
        </div>
      )}
      {!job.busy && job.data && (job.data.length ? job.data.map((m) => {
        const waiting = m.updates.filter((u) => !u.pinned).length;
        return (
          <section key={m.name}>
            <h2>{m.name}<small>{m.problem ? "Could not check" : waiting ? count(waiting, "update") : "Up to date"}</small></h2>
            {m.problem && <Problem>{m.name} said: {m.problem}</Problem>}
            {m.updates.length > 0 && (
              <>
                {waiting > 0 && <><p className="dim">Update everything at once. {m.note}</p><Command text={m.all} /></>}
                <ul className="panel lines updates">
                  {m.updates.map((u) => (
                    <li key={u.name + u.from}><span><b>{u.name}</b><small>{u.from} to {u.to}{u.pinned && ". You pinned this version"}</small></span>{u.command && <Command text={u.command} />}</li>
                  ))}
                </ul>
              </>
            )}
          </section>
        );
      }) : <Empty title="No package manager found"><p>Apps from the {windows ? "Microsoft Store" : "App Store"}, and apps that update themselves, are not shown here.</p></Empty>)}
    </>
  );
}
