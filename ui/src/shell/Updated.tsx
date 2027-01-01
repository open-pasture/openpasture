// Says the server has a newer app than this page, and reloads when asked: never by itself, since a
// drawing or a half-typed form would go with it.

import { updated } from "../store/updated";
import { Button } from "../ui";

export function Updated() {
  if (!updated.use((v) => v)) return null;
  return (
    <div className="updated" role="status">
      <span>Openpasture was updated.</span>
      <Button small kind="primary" onClick={() => location.reload()}>Reload</Button>
    </div>
  );
}
