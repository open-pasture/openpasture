// The boundary's ack line in words, the same in the herd panel and the status bar.

import type { AckLine } from "../store/boundary";

// "Boundary on 4 of 6 collars": what the collars themselves confirmed. Before any boundary is in
// effect the line is about the next one, already on some of them.
export const ackWords = (l: Pick<AckLine, "n" | "of" | "held">): string =>
  `${l.held ? "Next boundary" : "Boundary"} on ${l.n} of ${l.of} ${l.of === 1 ? "collar" : "collars"}`;
