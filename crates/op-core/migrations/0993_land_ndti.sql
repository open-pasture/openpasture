-- op-engine (land_data): all that stands, green and dead, as the satellite's
-- shortwave infrared sees it, beside the greenness, and USDA's pasture yields
-- in the soil layer. What an earlier import brought has neither: both sources
-- are asked again, and no image counts as already made.

ALTER TABLE land_scenes ADD COLUMN ndti BLOB;    -- u8 per cell, as ndvi
UPDATE land_scenes SET items = '[]' WHERE ndvi IS NOT NULL;
UPDATE land_sources SET status = 'pending', reason = NULL WHERE source IN ('soil', 'satellite');
