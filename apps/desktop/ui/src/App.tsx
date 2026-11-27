import { useEffect, useState } from "react";
import type { FixtureView } from "./bindings";
import type { Ipc } from "./ipc";

/** The shell's first screen: which offline market is loaded. */
export function App({ ipc }: { ipc: Ipc }) {
  const [fixture, setFixture] = useState<FixtureView | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    ipc.loadFixture("test").then(setFixture, (e: unknown) => setError(JSON.stringify(e)));
  }, [ipc]);

  if (error) return <p role="alert">{error}</p>;
  if (!fixture) return <p>Loading…</p>;
  return (
    <main>
      <h1>
        {fixture.underlying} {fixture.spot.toFixed(2)}
      </h1>
    </main>
  );
}
