-- op-engine (alexandria, library): every request made to Alexandria, the data
-- library behind the farm's Firecrawl key. It is the record of what was asked,
-- by whom and what it cost, and it keeps the answers, so nothing is paid for
-- twice. The land library (what is on record about the farm's ground) is read
-- from these answers.
CREATE TABLE alexandria_calls (
    id          INTEGER PRIMARY KEY,
    at          TEXT NOT NULL,
    by          TEXT NOT NULL,                   -- JSON Actor; via "system" is the land library's own upkeep
    provider    TEXT NOT NULL,
    capability  TEXT NOT NULL,
    options     TEXT NOT NULL,                   -- JSON, as sent
    key         TEXT NOT NULL,                   -- the same for the same question
    status      TEXT NOT NULL,                   -- running (credits is what it may cost) | ok | error
    credits     INTEGER NOT NULL,
    keep        INTEGER NOT NULL DEFAULT 0,      -- 1: the land library reads this answer, so it isn't cleared with age
    error       TEXT,                            -- JSON { code, message, url? }
    data        TEXT                             -- JSON answer; NULL once a newer one replaced it or it aged out
);
CREATE INDEX alexandria_calls_key ON alexandria_calls(key, id);
CREATE INDEX alexandria_calls_at ON alexandria_calls(at);
