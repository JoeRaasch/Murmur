import { useEffect, useState } from "react";
import { api, events, type LocalModels } from "./api";

const STOPPED: LocalModels = {
  translator: { state: "stopped", message: null },
  notes: { state: "stopped", message: null },
  command: { state: "stopped", message: null },
};

/** The translator and notes models' load state, kept at the app level so every page reads the same one. */
export function useLocalModels() {
  const [models, setModels] = useState<LocalModels>(STOPPED);

  useEffect(() => {
    let live = false;
    const unsub = events.localModel(({ role, state, message }) => {
      live = true;
      setModels((prev) => ({ ...prev, [role]: { state, message } }));
    });
    // An event that lands before the snapshot returns is newer, so the snapshot only fills in.
    api
      .getLocalModels()
      .then((m) => !live && setModels(m))
      .catch(() => {});
    return () => void unsub.then((off) => off());
  }, []);

  return models;
}
