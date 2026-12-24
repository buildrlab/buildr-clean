import { FolderSearch } from "lucide-react";
import { useState } from "react";
import { pickFolder } from "../api";
import { short } from "../format";
import { useShared } from "../ui";

/** The "look in" control shared by the pages that search a folder. */
export function useFolder() {
  const { start } = useShared();
  const [root, setRoot] = useState<string | null>(null);
  const control = (
    <span className="picker">Look in
      <button onClick={() => pickFolder().then((f) => f && setRoot(f))}><FolderSearch />{root ? short(root, start.home) : "Your home folder"}</button>
      {root && <button className="quiet" onClick={() => setRoot(null)}>Reset</button>}
    </span>
  );
  return { root, control };
}
