-- op-engine (land_data): public land data imported for this farm's ground only:
-- elevation, soil and satellite greenness on one grid that covers the farm
-- boundary and a margin around it. All of it can be fetched again, so a new
-- boundary past the grid replaces the lot.

-- The one grid. Row 0 is the northernmost, column 0 the westernmost; `west`
-- and `north` are the grid's outer edges, `dlon` and `dlat` a cell's size in degrees.
CREATE TABLE land_grid (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    west        REAL NOT NULL,
    north       REAL NOT NULL,
    dlon        REAL NOT NULL,
    dlat        REAL NOT NULL,
    cell_m      REAL NOT NULL,
    nx          INTEGER NOT NULL,
    ny          INTEGER NOT NULL,
    created_at  TEXT NOT NULL
);

-- Where each source's import stands.
CREATE TABLE land_sources (
    source      TEXT PRIMARY KEY,                -- elevation | soil | satellite
    status      TEXT NOT NULL,                   -- pending | importing | ready | unavailable | failed
    reason      TEXT,                            -- why, when unavailable or failed
    done        INTEGER,                         -- progress while importing (satellite passes)
    total       INTEGER,
    checked_at  TEXT,                            -- last try
    updated_at  TEXT                             -- last success
);

-- One value per cell, little-endian, row by row. f32 (NaN: unknown) but for
-- soil: u16 index into meta.units (65535: unknown).
CREATE TABLE land_layers (
    name        TEXT PRIMARY KEY,                -- elevation | slope | aspect | wetness | soil
    data        BLOB NOT NULL,
    meta        TEXT NOT NULL,                   -- JSON
    fetched_at  TEXT NOT NULL
);

-- Satellite greenness (NDVI), one row per UTC day with a pass.
CREATE TABLE land_scenes (
    date        TEXT PRIMARY KEY,                -- YYYY-MM-DD
    items       TEXT NOT NULL,                   -- JSON: ids of the images it was made from
    clear       REAL NOT NULL,                   -- share of cells seen without cloud, shadow, snow or water
    ndvi        BLOB,                            -- u8 per cell: ndvi = v / 200 - 0.2, 255 unknown; NULL when none was clear
    fetched_at  TEXT NOT NULL
);
