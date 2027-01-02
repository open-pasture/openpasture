-- op-engine (land_data::grass): the daily weather over the farm and the grass
-- modelled from it. Both are made again when missing; a new land grid clears them.

-- One row a UTC day: three years back to a week ahead (the days after today are the forecast).
CREATE TABLE land_weather (
    date        TEXT PRIMARY KEY,                -- YYYY-MM-DD
    temp_min_c  REAL NOT NULL,
    temp_max_c  REAL NOT NULL,
    rain_mm     REAL NOT NULL,                   -- all precipitation
    sun_mj_m2   REAL NOT NULL,                   -- shortwave radiation over the day
    et0_mm      REAL NOT NULL                    -- reference evapotranspiration
);

-- Standing grass at the end of a day, on the land grid.
CREATE TABLE land_grass (
    date        TEXT PRIMARY KEY,                -- YYYY-MM-DD, UTC
    data        BLOB NOT NULL                    -- u8 per cell: kg DM/ha = v * 50, 255 unknown
);
