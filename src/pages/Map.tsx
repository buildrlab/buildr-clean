import { File, Folder } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { call, type Node, type Report } from "../api";
import { count, size } from "../format";
import { treemap } from "../treemap";
import { Bar, Head, Problem, useJob, useShared, Where, Working } from "../ui";
import { useFolder } from "./Files";

export function MapPage() {
  const { start, remove } = useShared();
  const job = useJob<Node>("map");
  const { root, control } = useFolder();
  const [trail, setTrail] = useState<Node[]>([]);
  const [hover, setHover] = useState<Node | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  const height = 420;
  const run = () => job.run({ root });
  useEffect(() => { run(); }, [root]);
  useEffect(() => { if (job.data) setTrail([job.data]); }, [job.data]);
  useLayoutEffect(() => {
    if (!box.current) return;
    const watch = new ResizeObserver(([e]) => setWidth(e.contentRect.width));
    watch.observe(box.current);
    return () => watch.disconnect();
  }, [job.busy, trail.length > 0]);

  const at = trail.at(-1);
  const enter = async (n: Node) => {
    if (!n.dir) return;
    if (n.children.length) return setTrail([...trail, n]);
    // Deeper than the first look went, so look again from here.
    const here = trail;
    try {
      const more = await call<Node>("map", { root: n.path, job: "map-deeper" });
      setTrail([...here, more]);
    } catch { /* the folder went away; stay where we are */ }
  };
  const shown = hover ?? at;

  return (
    <>
      <Head title="Disk map">Every box is a folder or file, and bigger boxes take more space. Click a folder to look inside.</Head>
      <div className="filters">{control}</div>
      {job.error && <Problem>{job.error}</Problem>}
      {job.busy && <Working label="Measuring folders" progress={job.progress} stop={job.stop} />}
      {at && !job.busy && (
        <>
          <nav className="crumbs" aria-label="Folder">{trail.map((n, i) => <button key={n.path} aria-current={i === trail.length - 1 ? "location" : undefined} onClick={() => setTrail(trail.slice(0, i + 1))}>{n.path === start.home ? "Home" : n.name}</button>)}</nav>
          <div className="map" ref={box} style={{ height }} onMouseLeave={() => setHover(null)}>
            {treemap(at.children, width, height).map(({ item: n, x, y, w, h }) => (
              <button key={n.path || n.name} className={n.dir ? "cell dir" : "cell"} style={{ left: x, top: y, width: Math.max(w - 2, 0), height: Math.max(h - 2, 0) }}
                tabIndex={-1} aria-hidden onMouseEnter={() => setHover(n)} onClick={() => enter(n)}>
                {w > 70 && h > 34 && <><b>{n.name}</b><span>{size(n.bytes)}</span></>}
                {n.dir && w > 90 && h > 80 && treemap(n.children, w - 14, h - 56).map((c) => <i key={c.item.path || c.item.name} style={{ left: c.x + 6, top: c.y + 46, width: Math.max(c.w - 2, 0), height: Math.max(c.h - 2, 0) }} />)}
              </button>
            ))}
          </div>
          {shown && <p className="map-note"><b>{shown.name}</b> {size(shown.bytes)}, {count(shown.files, "file")}{at.bytes > 0 && hover && `, ${Math.round((hover.bytes / at.bytes) * 100)}% of this folder`}</p>}
          <ul className="panel bars">
            {at.children.map((n) => (
              <li key={n.path || n.name}>
                <button onClick={() => enter(n)} disabled={!n.dir}><span className="with-icon">{n.dir ? <Folder /> : <File />}<span className="cut">{n.name}</span></span><Bar part={n.bytes} whole={at.children[0].bytes} /><b>{size(n.bytes)}</b></button>
                {!n.dir && n.path && (
                  <div className="under"><Where path={n.path} /><button className="quiet" onClick={() => remove({ what: n.name, bytes: n.bytes, run: (how) => call<Report>("clean_files", { paths: [n.path], how }), done: run })}>Remove</button></div>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
    </>
  );
}
