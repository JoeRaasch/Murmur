import { RefreshCw, Volume2 } from "lucide-react";
import { useEffect, useState } from "react";
import { isBrowserKey, listenToKey } from "../../lib/audioApps";
import { api, type AudioApp, type Settings } from "../../lib/api";

/**
 * The "Listen to" picker: which sound is recorded as the other people. `onChange`
 * gets the key to start with: an App's key, an empty string for All computer audio,
 * or undefined while the picker is untouched (the backend then applies the
 * remembered App the same way). Renders nothing on a Windows that can't record one App.
 */
export function ListenTo({
  settings,
  onSettings,
  onChange,
}: {
  settings: Settings;
  onSettings: (next: Settings) => void;
  onChange: (themSource: string | undefined) => void;
}) {
  const [apps, setApps] = useState<AudioApp[]>([]);
  // The pick made this visit: undefined = untouched (the remembered app shows if it is playing).
  const [picked, setPicked] = useState<AudioApp | null | undefined>(undefined);
  const [supported, setSupported] = useState(true);
  const [loading, setLoading] = useState(false);

  // Apps playing sound right now: read on arrival, on opening the picker and on Refresh.
  const refresh = () => {
    setLoading(true);
    api
      .listAudioApps()
      .then((list) => {
        setApps(list.apps);
        setSupported(list.supported);
      })
      .catch(() => setApps([]))
      .finally(() => setLoading(false));
  };
  useEffect(refresh, []);

  const key = listenToKey(picked, settings.meetingThemApp, apps);
  const app = apps.find((a) => a.key === key) ?? (picked?.key === key ? picked : null);
  const themSource = picked === undefined ? undefined : key;
  useEffect(() => {
    onChange(themSource);
  }, [themSource]);

  if (!supported) return null;
  return (
    <>
      <div className="listen-row">
        <Volume2 size={15} className="listen-icon" aria-hidden />
        <label htmlFor="listen-to">Listen to</label>
        <select
          id="listen-to"
          className="input"
          value={key}
          title="Which sound is recorded as the other people. An app is heard whichever speakers or headset it plays to."
          onFocus={refresh}
          onChange={(e) => {
            const next = apps.find((a) => a.key === e.target.value) ?? null;
            setPicked(next);
            // Remembered for next time; unchanged when the app merely isn't playing.
            onSettings({ ...settings, meetingThemApp: next?.key ?? "" });
          }}
        >
          <option value="">All computer audio</option>
          {/* An app that stopped playing stays chosen until the user picks something else. */}
          {picked && !apps.some((a) => a.key === picked.key) && <option value={picked.key}>{picked.name}</option>}
          {apps.map((a) => (
            <option key={a.key} value={a.key}>
              {a.name}
            </option>
          ))}
        </select>
        <button
          className="icon-btn"
          type="button"
          aria-label="Refresh the list of apps"
          title="Refresh the list of apps playing sound"
          onClick={refresh}
          disabled={loading}
        >
          <RefreshCw size={15} />
        </button>
      </div>
      {app && isBrowserKey(app.key) && <p className="listen-hint">Records all of {app.name}'s sound, from every tab.</p>}
    </>
  );
}
