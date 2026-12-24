// The paddock sheet's main action: move the selected herd here, or fence it where it is. The
// paddock's shape goes out the way a drawn boundary does (map/tools/boundary.tsx): the same
// checks, warn distance and time, and the same safety gate. One question first.

import { useEffect, useRef, useState } from "react";
import { api, type Paddock } from "../../api";
import { Sections, toolFooter, type ToolFooterProps } from "../../registry";
import { ActionError } from "../../shell/ActionError";
import { store, useStore } from "../../store";
import { useAction } from "../../store/action";
import { useDefaultWarn } from "../../store/h";
import { Button } from "../../ui";
import { useNow } from "../../util";
import { mayGo, presend, presendKey } from "../f/state";
import { WayBlocked } from "../f/Way";
import { useGate } from "../rules";
import { moveOffer } from "./move";
import { DEFAULT_WARN_M, SendOptions } from "./sendopts";
import { atLabel } from "./when";
import "./move.css";

// `start`: with the question already open (the desk's "Fence it in Sim 1").
export function MoveHere({ paddock, herdId, onSent, start }: { paddock: Paddock; herdId?: string; onSent: () => void; start?: boolean }) {
  const state = useStore((s) => s.state)!;
  const collars = useStore((s) => s.collars);
  const collarsRead = useStore((s) => !!s.collarsRead);
  const boundary = useStore((s) => (herdId ? s.boundary[herdId] : undefined));
  const up = useStore((s) => s.up);
  const now = useNow(15_000);
  const tz = state.farm?.timezone ?? "UTC";
  const [asking, setAsking] = useState(!!start);
  // Back from the question: the keyboard is on the button again.
  const [back, setBack] = useState(false);
  // The herd changed under the question: ask again for the one now selected.
  const askedFor = useRef(herdId);
  useEffect(() => {
    if (askedFor.current !== herdId) setAsking(false);
    askedFor.current = herdId;
  }, [herdId]);

  const offer = moveOffer({
    paddock, paddocks: state.paddocks, herd: state.herds.find((h) => h.id === herdId), many: state.herds.length > 1,
    collars, collarsRead, boundary, up, now, at: (ms) => atLabel(ms, tz, now),
  });
  if (!herdId || !offer) return null;
  if (offer.k === "why") return <p className="mvwhy">{offer.text}</p>;
  if (!asking) return <Button kind="primary" className="mvgo" autoFocus={back} onClick={() => setAsking(true)}>{offer.button}</Button>;
  return <Confirm paddock={paddock} herdId={herdId} question={offer.question} yes={offer.yes} onSent={onSent} onBack={() => { setBack(true); setAsking(false); }} />;
}

function Confirm({ paddock, herdId, question, yes, onSent, onBack }: {
  paddock: Paddock; herdId: string; question: string; yes: string; onSent: () => void; onBack: () => void;
}) {
  const [opts, setOpts] = useState<ToolFooterProps["opts"]>({});
  // A herd in training mode gets its training warn when the send names none (H).
  const defaultWarn = useDefaultWarn(herdId) ?? DEFAULT_WARN_M;
  const geometry = paddock.geometry;
  // The safety gate may hold it: its findings show here, to send anyway by name.
  const gate = useGate(JSON.stringify([herdId, geometry, opts]));
  const asked = presendKey(herdId, geometry, opts);
  const send = useAction(() => gate.run(async (confirm, confirm_token) => {
    if (!mayGo(presend.get(), asked)) throw new Error("This is still being checked. Try again in a moment.");
    await api.sendBoundary(herdId, { geometry, ...opts, confirm, confirm_token });
    onSent();
    await store.refresh();
  }));
  // Nothing goes before the check has had its say (or couldn't be had: the server's gate still stands).
  // Its answer counts only for the shape, distance and time on screen.
  const checked = presend.use((p) => p.key === asked && (!!p.result || !!p.error));
  const never = presend.use((p) => p.key === asked && !!p.result?.gate?.never.length);
  const busy = send.busy || gate.busy;
  // Something on the way would stop the move, so it isn't offered.
  const refused = presend.use((p) => (p.key === asked ? p.result?.sweep?.refused : undefined));

  // What went wrong was about the send as it was.
  useEffect(() => send.clear(), [asked]); // eslint-disable-line react-hooks/exhaustive-deps

  // The keyboard goes to the question, not to Move: pressing Enter twice sends nothing.
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => box.current?.focus(), []);

  return (
    <div className="mvask" role="group" aria-label={question} tabIndex={-1} ref={box}>
      <p className="mvq">{question}</p>
      <fieldset className="mvopts" disabled={busy}><SendOptions opts={opts} onChange={setOpts} defaultWarn={defaultWarn} /></fieldset>
      <Sections of={toolFooter} props={{ tool: "boundary" as const, geometry, herdId, opts }} />
      {refused?.length ? (
        <>
          <WayBlocked refused={refused} to={paddock.name} />
          <div className="acts mvacts"><Button kind="plain" disabled={busy} onClick={onBack}>Back</Button></div>
        </>
      ) : gate.held ? gate.panel : (
        <div className="acts mvacts">
          <Button kind="primary" disabled={busy || !checked || never} onClick={() => void send.run()}>{checked ? yes : "Checking"}</Button>
          <Button kind="plain" disabled={busy} onClick={onBack}>Not now</Button>
        </div>
      )}
      <ActionError action={send} />
    </div>
  );
}
