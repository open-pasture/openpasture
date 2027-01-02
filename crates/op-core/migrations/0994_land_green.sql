-- How much of each day's standing grass is green, beside how much stands.
ALTER TABLE land_grass ADD COLUMN green BLOB; -- u8 per cell: share = v / 200, 255 unknown; NULL until the day is modelled again
-- Model the kept days again now rather than at the next full hour.
UPDATE land_layers SET meta = json_remove(meta, '$.made_from') WHERE name = 'grass';
