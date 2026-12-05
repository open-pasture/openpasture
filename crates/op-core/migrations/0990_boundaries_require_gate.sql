-- Every boundary stored from now on must come through the safety gate
-- (`op_ingest::gate::insert`): it carries the `gate_log` row that allowed it,
-- the policy revision it was judged at, and a unique allowed `gate_log` entry
-- for the same herd. Rows written before 0978 keep `gate_id IS NULL`.

CREATE UNIQUE INDEX boundaries_gate_id ON boundaries(gate_id) WHERE gate_id IS NOT NULL;

CREATE TRIGGER boundaries_require_gate BEFORE INSERT ON boundaries
WHEN NEW.gate_id IS NULL
  OR NEW.policy_revision IS NULL
  OR NOT EXISTS (
      SELECT 1 FROM gate_log
      WHERE id = NEW.gate_id
        AND allowed = 1
        AND herd_id = NEW.herd_id
  )
BEGIN
    SELECT RAISE(ABORT, 'boundaries must be stored through op_ingest::gate::insert with an allowed gate_log row');
END;
