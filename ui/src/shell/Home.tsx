// The map is the home screen: the farm fills it, and this card over it says what openpasture is
// doing and asks what it needs. It is the top of the herd panel (Desk.tsx), so it shows while that
// panel is put away; the panel has the collars and the rest. It steps aside while something is
// being drawn.

import { useStore } from "../store";
import { Icon } from "../ui";
import { mapState } from "./bus";
import { Desk } from "./Desk";
import { HerdSwitch } from "./Farm";
import { openPane } from "./panes";
import "./home.css";

export function HomeCard({ onChange, onFocusCollar, onFocusCollars }: {
  onChange: () => void; onFocusCollar: (id: string) => void; onFocusCollars: (ids: string[]) => void;
}) {
  const herdId = useStore((s) => s.herdId);
  const many = useStore((s) => (s.state?.herds.length ?? 0) > 1);
  const changing = mapState.use((v) => v.changing);
  const drawing = mapState.use((v) => v.drawing);
  if (!herdId || drawing) return null;
  return (
    <section className="hcard" aria-label="Herd">
      {many && <HerdSwitch />}
      <Desk herdId={herdId} changing={changing} onChange={onChange} onFocusCollar={onFocusCollar} onFocusCollars={onFocusCollars} />
      <button type="button" className="hmore" onClick={() => openPane("side")} title="Open the herd panel (])">
        Collars and more<Icon name="chev" size={6} accent="currentColor" />
      </button>
    </section>
  );
}
