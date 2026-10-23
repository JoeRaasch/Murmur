import { AnimatePresence, motion } from "motion/react";
import { FolderOpen, HardDrive } from "lucide-react";
import { useEffect, useState } from "react";
import { api, type Component, type LocalModelCandidate, type LocalModelCheck, type ModelComponentId } from "../lib/api";
import { isActive, progressOf } from "../lib/components";
import { ProgressBar } from "./downloads";

export const LOCAL_MODEL_ROLES: readonly ModelComponentId[] = ["notes-model", "command-model", "translator-model"];

export const isModelComponentId = (id: string): id is ModelComponentId => (LOCAL_MODEL_ROLES as readonly string[]).includes(id);

/** The settings field each role's model path lives in. */
export const LOCAL_MODEL_FIELD = {
  "notes-model": "notesModel",
  "command-model": "commandModel",
  "translator-model": "translationModel",
} as const satisfies Record<ModelComponentId, string>;

let search: Promise<LocalModelCandidate[]> | null = null;

/** Models found on this PC (LM Studio, Hugging Face, Ollama…). Looked for once per run: it reads a few folders. */
export function useLocalModelCandidates() {
  const [found, setFound] = useState<LocalModelCandidate[]>([]);
  useEffect(() => {
    let live = true;
    search ??= api
      .findLocalModels()
      .then((f) => f ?? [])
      .catch(() => []);
    search.then((f) => live && setFound(f));
    return () => {
      live = false;
    };
  }, []);
  return found;
}

/** Choosing and checking a model file for one role: what's being checked, and how it went. */
export function useLocalModelUse(role: ModelComponentId, onUsed: (checked: LocalModelCheck) => void) {
  const [checking, setChecking] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [warning, setWarning] = useState<string | null>(null);

  const use = async (path: string, display: string) => {
    setError(null);
    setWarning(null);
    setChecking(display);
    try {
      const checked = await api.useLocalModel(role, path);
      setWarning(checked.warning);
      onUsed(checked);
    } catch (e) {
      setError(String(e));
    } finally {
      setChecking(null);
    }
  };

  const pick = async () => {
    setError(null);
    try {
      const checked = await api.pickLocalModel(role);
      if (checked) await use(checked.path, checked.display);
    } catch (e) {
      setError(String(e));
    }
  };

  return { checking, error, warning, use, pick };
}

const reveal = {
  initial: { opacity: 0, height: 0 },
  animate: { opacity: 1, height: "auto" },
  exit: { opacity: 0, height: 0 },
  transition: { type: "spring", stiffness: 420, damping: 40 },
} as const;

/**
 * Under a notes, command or translation model row: a model found on this PC with "Use it", a quiet "Use a file you
 * already have…", the check while it runs, then any warning. Nothing once the model is installed.
 */
export function LocalModelOffer({
  component: c,
  candidates,
  onUsed,
  bar = true,
}: {
  component: Component;
  candidates: LocalModelCandidate[];
  onUsed: (checked: LocalModelCheck) => void;
  /** Its own progress bar while checking; off where the row already shows one. */
  bar?: boolean;
}) {
  const role = c.id as ModelComponentId;
  const { checking, error, warning, use, pick } = useLocalModelUse(role, onUsed);
  const found = candidates.find((x) => x.role === role);
  const offer = !c.installed && !isActive(c.state) && !checking;
  const percent = c.state === "verifying" ? Math.floor(progressOf(c) * 100) : 0;

  return (
    <div className="local-model">
      <AnimatePresence initial={false} mode="popLayout">
        {checking ? (
          <motion.div key="checking" className="local-model-checking" {...reveal}>
            <div className="local-model-line">
              <span>
                Checking <b>{checking}</b>…
              </span>
              <span className="tabular local-model-percent">{percent}%</span>
            </div>
            {bar && <ProgressBar component={c} />}
          </motion.div>
        ) : offer ? (
          <motion.div key="offer" className="local-model-offer" {...reveal}>
            {found && (
              <div className="local-model-found">
                <HardDrive size={14} className="local-model-icon" />
                <span className="local-model-text">
                  Found in {found.source}: <b>{found.display}</b>
                </span>
                <button className="btn local-model-use" onClick={() => use(found.path, found.display)}>
                  Use it
                </button>
              </div>
            )}
            <button className="link-btn local-model-pick" onClick={pick}>
              {found ? "Choose another file…" : "Use a file you already have…"}
            </button>
          </motion.div>
        ) : null}
      </AnimatePresence>
      <AnimatePresence initial={false}>
        {(warning || error) && !checking && (
          <motion.div key="note" {...reveal}>
            <div className="local-model-note" data-tone={error ? "error" : "warn"}>
              {error ?? warning}
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

/**
 * "Change file…" beside an installed model in Settings → Components: picks another model file,
 * checks it like setup does, and uses it where it is. Progress shows on the row's own bar.
 */
export function ChangeModelFile({
  component: c,
  onUsed,
  disabled,
}: {
  component: Component;
  onUsed: (checked: LocalModelCheck) => void;
  disabled: boolean;
}) {
  const { checking, error, warning, pick } = useLocalModelUse(c.id as ModelComponentId, onUsed);
  return (
    <div className="change-file">
      <button
        className="btn"
        disabled={disabled || !!checking || isActive(c.state)}
        title={disabled ? "Wait for the current download to finish" : "Use another model file on this PC"}
        onClick={pick}
      >
        <FolderOpen size={14} />
        {checking ? "Checking…" : "Change file…"}
      </button>
      {(error || warning) && !checking && (
        <div className={error ? "inline-error" : "local-model-note"} data-tone={error ? "error" : "warn"}>
          {error ?? warning}
        </div>
      )}
    </div>
  );
}
