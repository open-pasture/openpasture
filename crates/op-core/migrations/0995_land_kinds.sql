-- op-engine (library): the kinds of record Alexandria has had at a place, and
-- who each comes from. Its free list says only what there is now; this says
-- what is new in it, so a kind is looked up again when a source is added.
CREATE TABLE land_kinds (
    place    TEXT NOT NULL,                      -- the key of the question that lists them (alexandria_calls.key)
    name     TEXT NOT NULL,
    sources  TEXT NOT NULL,                      -- JSON string[]: every one it has had here; [] when there was none
    since    TEXT,                               -- when the last one was added; NULL: there when the place was first looked up
    PRIMARY KEY (place, name)
);
