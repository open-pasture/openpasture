-- op-core: a herd's grazing order, the paddocks it goes to next, in turn.
-- The farmer sets it in the app (Field screen, grazing-order editor); every
-- device signed in to the farm reads the same list. It only orders the
-- rotation: a fence move still goes through a decision (Approve) or
-- POST /api/herds/:id/boundary.
--
-- `grazing_orders`: one row per herd once the order has been saved, even as
-- an empty list, so "never set" (no row) and "set to nothing" differ.
-- `grazing_order_paddocks`: the list itself. A paddock deleted later drops
-- out of every order; a deleted herd takes its order with it.
CREATE TABLE grazing_orders (
    herd_id    TEXT PRIMARY KEY REFERENCES herds(id) ON DELETE CASCADE,
    updated_at TEXT NOT NULL
);

CREATE TABLE grazing_order_paddocks (
    herd_id    TEXT NOT NULL REFERENCES grazing_orders(herd_id) ON DELETE CASCADE,
    position   INTEGER NOT NULL,
    paddock_id TEXT NOT NULL REFERENCES paddocks(id) ON DELETE CASCADE,
    PRIMARY KEY (herd_id, paddock_id)
);
CREATE INDEX grazing_order_paddocks_paddock ON grazing_order_paddocks(paddock_id);
