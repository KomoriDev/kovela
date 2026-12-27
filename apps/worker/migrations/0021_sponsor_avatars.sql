ALTER TABLE afdian_sponsors ADD COLUMN avatar_key TEXT;
UPDATE afdian_sponsors SET avatar_key=lower(hex(randomblob(16))) WHERE avatar<>'';
CREATE UNIQUE INDEX afdian_avatar_key ON afdian_sponsors(avatar_key) WHERE avatar_key IS NOT NULL;

ALTER TABLE afdian_plans ADD COLUMN product_type INTEGER;
