import { AnimatePresence, motion } from "motion/react";
import { useEffect, useState } from "react";
import { api, type ApiKeys, type CloudProvider, type Settings } from "../lib/api";
import { PROVIDERS, providerInfo } from "../lib/cloud";
import { ProviderMark } from "./brands";
import { Segmented } from "./controls";

const NO_KEYS: ApiKeys = { claude: null, openai: null, gemini: null };

/** Which providers have a saved key, as "…abcd" hints, and a way to update that after saving. */
export function useApiKeys() {
  const [keys, setKeys] = useState<ApiKeys>(NO_KEYS);
  useEffect(() => {
    api.getApiKeys().then(setKeys).catch(() => {});
  }, []);
  const saved = (provider: CloudProvider, hint: string | null) => setKeys((k) => ({ ...k, [provider]: hint }));
  return { keys, saved };
}

export function ProviderPicker({ value, onChange }: { value: CloudProvider; onChange: (p: CloudProvider) => void }) {
  return (
    <Segmented<CloudProvider>
      value={value}
      onChange={onChange}
      options={PROVIDERS.map((p) => ({ value: p.id, label: p.name, icon: <ProviderMark provider={p.id} /> }))}
    />
  );
}

/** What a provider does with what Murmur sends, where it's worth knowing. */
export function providerNote(provider: CloudProvider): string | null {
  return provider === "gemini"
    ? "With a free Gemini key, Google may use what you send to improve its products, and people may review it. A key on a paid (billing) plan doesn't."
    : null;
}

/**
 * A provider's API key. Once saved it's only shown as "…abcd": the key is stored encrypted
 * for this Windows account and never comes back to the UI.
 */
export function ApiKeyField({
  provider,
  hint,
  onSaved,
  width = 260,
}: {
  provider: CloudProvider;
  hint: string | null;
  onSaved: (hint: string | null) => void;
  width?: number;
}) {
  const info = providerInfo(provider);
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // A different provider starts fresh.
  useEffect(() => {
    setEditing(false);
    setDraft("");
    setError(null);
  }, [provider]);

  const save = (key: string) => {
    setBusy(true);
    setError(null);
    api
      .setApiKey(provider, key)
      .then((h) => {
        onSaved(h);
        setEditing(false);
        setDraft("");
      })
      .catch((e) => setError(String(e)))
      .finally(() => setBusy(false));
  };

  const showInput = editing || !hint;
  return (
    <div className="key-field" style={{ width }}>
      <AnimatePresence mode="popLayout" initial={false}>
        {showInput ? (
          <motion.form
            key="input"
            className="key-line"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onSubmit={(e) => {
              e.preventDefault();
              if (draft.trim()) save(draft);
            }}
          >
            <input
              className="input"
              type="password"
              autoComplete="off"
              spellCheck={false}
              placeholder={info.keyPlaceholder}
              aria-label={`${info.company} API key`}
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
            />
            <button className="btn" type="submit" disabled={busy || !draft.trim()}>
              Save
            </button>
            {hint && (
              <button className="btn" type="button" onClick={() => setEditing(false)}>
                Cancel
              </button>
            )}
          </motion.form>
        ) : (
          <motion.div key="saved" className="key-line" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }}>
            <span className="chip key-chip tabular">
              <span className="dot" data-state="ready" /> Saved · {hint}
            </span>
            <button className="btn" onClick={() => setEditing(true)}>
              Replace
            </button>
            <button className="btn" disabled={busy} onClick={() => save("")}>
              Remove
            </button>
          </motion.div>
        )}
      </AnimatePresence>
      {error && <div className="inline-error key-error">{error}</div>}
    </div>
  );
}

/** The provider's model: a short built-in list, plus whatever the saved key can use. */
export function ModelSelect({
  settings,
  hasKey,
  onChange,
  width = 260,
}: {
  settings: Settings;
  hasKey: boolean;
  onChange: (s: Settings) => void;
  width?: number;
}) {
  const info = providerInfo(settings.cloudProvider);
  const value = settings[info.modelField];
  const [listed, setListed] = useState<string[]>([]);
  useEffect(() => {
    setListed([]);
    if (!hasKey) return;
    let live = true;
    api
      .listCloudModels(info.id)
      .then((models) => live && setListed(models))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [info.id, hasKey]);

  const known = new Set(info.suggested.map(([id]) => id));
  const options: [string, string][] = [
    ...info.suggested,
    ...[value, ...listed].filter((id, i, all) => id && !known.has(id) && all.indexOf(id) === i).map((id): [string, string] => [id, id]),
  ];
  return (
    <select className="input" style={{ width }} value={value} onChange={(e) => onChange({ ...settings, [info.modelField]: e.target.value })}>
      {options.map(([id, label]) => (
        <option key={id} value={id}>
          {label}
        </option>
      ))}
    </select>
  );
}
