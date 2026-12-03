import { type FormEvent, useState } from "react";
import type { EnvironmentView, SettingsView } from "../bindings";
import { describeError, type SettingsIpc } from "../ipc";

const NAME = { paper: "Paper", live: "Live" } as const;

/** Why live cannot be chosen yet. */
export const LIVE_NEEDS_KEYS = "Save live API keys to choose live.";
/** What choosing an environment does, and does not. */
export const NEXT_START = "Takes effect the next time Vega starts.";
export const LIVE_STILL_OFF =
  "On live, no order is sent until live trading is enabled for the session, each time.";

/**
 * The Settings drawer: API keys for paper and for live, and the
 * environment the next session starts on. Keys go to the shell and are
 * forgotten here the moment they are saved; nothing shows one back.
 */
export function Settings({
  ipc,
  view,
  problem,
  onView,
  onClose,
}: {
  ipc: SettingsIpc;
  /** What the shell last said; null until it answers. */
  view: SettingsView | null;
  /** Why the settings could not be read. */
  problem: string | null;
  /** A change was saved: the settings as they now stand. */
  onView: (view: SettingsView, saved: EnvironmentView | null) => void;
  onClose: () => void;
}) {
  const [error, setError] = useState<string | null>(null);
  const choose = (environment: EnvironmentView) => {
    setError(null);
    ipc.chooseEnvironment(environment).then(
      (next) => onView(next, null),
      (e: unknown) => setError(describeError(e)),
    );
  };
  return (
    <aside className="settings" aria-label="Settings">
      <header>
        <h2>Settings</h2>
        <button type="button" onClick={onClose}>
          Close
        </button>
      </header>
      {problem && (
        <p className="problem" role="alert">
          {problem}
        </p>
      )}
      {view?.needsKeys && (
        <p className="notice" data-settings="needsKeys">
          No API keys are saved for {NAME[view.environment].toLowerCase()}. Enter your Alpaca{" "}
          {NAME[view.environment].toLowerCase()} keys to load chains and the account.
        </p>
      )}
      {view && (
        <>
          <Keys
            ipc={ipc}
            environment="paper"
            saved={view.paperKeys}
            session={view.environment}
            onView={onView}
          />
          <Keys
            ipc={ipc}
            environment="live"
            saved={view.liveKeys}
            session={view.environment}
            onView={onView}
          />
          <fieldset className="environment">
            <legend>Environment</legend>
            <p data-settings="session">
              This session is on <strong>{NAME[view.environment]}</strong>.
            </p>
            {(["paper", "live"] as const).map((environment) => {
              const offered = environment === "paper" || view.liveKeys;
              return (
                <label key={environment} title={offered ? undefined : LIVE_NEEDS_KEYS}>
                  <input
                    type="radio"
                    name="next-environment"
                    value={environment}
                    checked={view.nextEnvironment === environment}
                    disabled={!offered}
                    onChange={() => choose(environment)}
                  />
                  Start on {NAME[environment]}
                </label>
              );
            })}
            {!view.liveKeys && <p className="muted">{LIVE_NEEDS_KEYS}</p>}
            {view.nextEnvironment !== view.environment && (
              <p className="notice" data-settings="restart">
                {NEXT_START}
              </p>
            )}
            <p className="muted">{LIVE_STILL_OFF}</p>
            {error && (
              <p className="problem" role="alert">
                {error}
              </p>
            )}
          </fieldset>
        </>
      )}
    </aside>
  );
}

/** One environment's pair of keys: whether it is saved, and a form to save one. */
function Keys({
  ipc,
  environment,
  saved,
  session,
  onView,
}: {
  ipc: SettingsIpc;
  environment: EnvironmentView;
  saved: boolean;
  session: EnvironmentView;
  onView: (view: SettingsView, saved: EnvironmentView | null) => void;
}) {
  const [keyId, setKeyId] = useState("");
  const [secretKey, setSecretKey] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState(false);
  const name = NAME[environment];
  const submit = (event: FormEvent) => {
    event.preventDefault();
    setSaving(true);
    setError(null);
    setDone(false);
    ipc.saveKeys({ environment, keyId, secretKey }).then(
      (view) => {
        // Saved: the form forgets what was typed.
        setKeyId("");
        setSecretKey("");
        setSaving(false);
        setDone(true);
        onView(view, environment);
      },
      (e: unknown) => {
        setSaving(false);
        setError(describeError(e));
      },
    );
  };
  return (
    <form className="keys" aria-label={`${name} API keys`} onSubmit={submit}>
      <h3>
        {name} API keys{" "}
        <span className={saved ? "saved" : "muted"} data-settings={`${environment}Keys`}>
          {saved ? "Saved in the keychain" : "None saved"}
        </span>
      </h3>
      <label>
        Key ID
        <input
          type="text"
          autoComplete="off"
          spellCheck={false}
          value={keyId}
          onChange={(e) => setKeyId(e.target.value)}
        />
      </label>
      <label>
        Secret key
        <input
          type="password"
          autoComplete="off"
          value={secretKey}
          onChange={(e) => setSecretKey(e.target.value)}
        />
      </label>
      <button type="submit" disabled={saving || keyId.trim() === "" || secretKey.trim() === ""}>
        {saved ? `Replace ${name.toLowerCase()} keys` : `Save ${name.toLowerCase()} keys`}
      </button>
      {done && (
        <span className="saved" role="status">
          {environment === session ? "Saved and connected." : "Saved."}
        </span>
      )}
      {error && (
        <p className="problem" role="alert">
          {error}
        </p>
      )}
    </form>
  );
}
