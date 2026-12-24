import { ArrowUpCircle, Brain, Clock, Copy, FileSearch, FolderCode, GitBranch, LayoutGrid, Map as MapIcon, Package, Power, Settings2, Sparkles } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { call, type Page, type Scan, type Settings, type Start } from "./api";
import { Easy } from "./Easy";
import { Logo } from "./Logo";
import { size } from "./format";
import { AiPage } from "./pages/Ai";
import { AppsPage } from "./pages/Apps";
import { CleanPage } from "./pages/Clean";
import { DuplicatesPage } from "./pages/Duplicates";
import { HistoryPage } from "./pages/History";
import { LargePage } from "./pages/Large";
import { MapPage } from "./pages/Map";
import { OverviewPage } from "./pages/Overview";
import { ProjectsPage } from "./pages/Projects";
import { SettingsPage } from "./pages/Settings";
import { StartupPage } from "./pages/Startup";
import { UpdatesPage } from "./pages/Updates";
import { WorktreesPage } from "./pages/Worktrees";
import { type Ask, Problem, RemoveDialog, type Shared, SharedContext } from "./ui";

const PAGES: [Page, string, typeof Brain, () => React.ReactNode][] = [
  ["overview", "Overview", LayoutGrid, OverviewPage],
  ["clean", "Clean", Sparkles, CleanPage],
  ["ai", "AI storage", Brain, AiPage],
  ["map", "Disk map", MapIcon, MapPage],
  ["large", "Large files", FileSearch, LargePage],
  ["duplicates", "Duplicates", Copy, DuplicatesPage],
  ["projects", "Code and packages", FolderCode, ProjectsPage],
  ["worktrees", "Worktrees", GitBranch, WorktreesPage],
  ["apps", "Uninstall apps", Package, AppsPage],
  ["updates", "App updates", ArrowUpCircle, UpdatesPage],
  ["startup", "Startup items", Power, StartupPage],
  ["history", "History and undo", Clock, HistoryPage],
  ["settings", "Settings", Settings2, SettingsPage],
];

export function App() {
  const [start, setStart] = useState<Start | null>(null);
  const [scan, setScan] = useState<Scan | null>(null);
  const [scanning, setScanning] = useState(false);
  const [error, setError] = useState("");
  const [scanError, setScanError] = useState("");
  const [page, setPage] = useState<Page>("overview");
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [goal, setGoal] = useState(0);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [toast, setToast] = useState("");
  const main = useRef<HTMLElement>(null);

  const refresh = useCallback(() => call<Start>("start").then(setStart), []);
  useEffect(() => { refresh().catch((e) => setError(e.message)); }, [refresh]);

  const theme = start?.settings.theme ?? "system";
  useEffect(() => { document.documentElement.dataset.theme = theme; }, [theme]);
  useEffect(() => { main.current?.scrollTo(0, 0); }, [page]);
  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(""), 5000);
    return () => clearTimeout(t);
  }, [toast]);

  const rescan = useCallback(async () => {
    setScanning(true);
    setScanError("");
    try { setScan(await call<Scan>("scan")); } catch (e) { if ((e as Error).message !== "Stopped") setScanError((e as Error).message); }
    setScanning(false);
  }, []);

  if (error) return <main className="alone"><Problem>buildr-clean could not start: {error}</Problem></main>;
  if (!start) return null;

  const save = async (change: Partial<Settings>) => {
    const before = start.settings;
    const settings = { ...before, ...change };
    setStart({ ...start, settings }); // show it at once
    try { await call("save_settings", { settings }); } catch (e) { setStart({ ...start, settings: before }); setToast((e as Error).message); }
  };
  const advanced = start.settings.mode === "advanced";
  const go = (to: Page) => {
    setPage(to);
    setSettingsOpen(false);
    if (!advanced) save({ mode: "advanced" });
  };
  const shared: Shared = { start, scan, scanning, scanError, rescan, refresh, go, goal, setGoal, save, remove: setAsk, toast: setToast };
  const Current = PAGES.find(([id]) => id === page)![3];

  const mode = (
    <div className="mode" role="group" aria-label="Mode">
      <button aria-pressed={!advanced} onClick={() => { setSettingsOpen(false); save({ mode: "easy" }); }}>Easy</button>
      <button aria-pressed={advanced} onClick={() => { setSettingsOpen(false); save({ mode: "advanced" }); }}>Advanced</button>
    </div>
  );

  return (
    <SharedContext value={shared}>
      {advanced ? (
        <div className="shell">
          <nav className="side" aria-label="Tools">
            <Logo />
            {mode}
            {PAGES.map(([id, name, Icon]) => (
              <button key={id} aria-current={page === id ? "page" : undefined} onClick={() => setPage(id)}>
                <Icon />{name}{id === "history" && start.held > 0 && <small>{size(start.held)}</small>}
              </button>
            ))}
          </nav>
          <main ref={main} key={page}><Current /></main>
        </div>
      ) : (
        <div className="simple">
          <header><Logo />{mode}<button className="quiet" aria-pressed={settingsOpen} onClick={() => setSettingsOpen(!settingsOpen)}><Settings2 />{settingsOpen ? "Close settings" : "Settings"}</button></header>
          <main ref={main}>{settingsOpen ? <SettingsPage /> : <Easy />}</main>
        </div>
      )}
      {ask && <RemoveDialog ask={ask} close={() => setAsk(null)} />}
      {toast && <p className="toast" role="status">{toast}</p>}
    </SharedContext>
  );
}
