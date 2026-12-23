// The question a notification asked was answered, or gave way to another, before its tap got here:
// said for a while, so what is asked now isn't taken for it.

import { useEffect } from "react";
import { opened } from "../../store/m";

const SAID_MS = 8000;

export function Answered({ herdId }: { herdId: string }) {
  const was = opened.use((o) => (o && !o.decision ? o : undefined));
  useEffect(() => {
    if (!was) return;
    const t = setTimeout(() => opened.set((o) => (o === was ? undefined : o)), SAID_MS);
    return () => clearTimeout(t);
  }, [was]);
  if (was?.herdId !== herdId) return null;
  return <p className="said" role="status">The question in that notification is no longer open.</p>;
}
