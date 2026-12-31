-- Pre-migration management sessions belong to the original owner.
ALTER TABLE rank_sessions ADD COLUMN owner_hash TEXT;
ALTER TABLE rank_sessions ADD COLUMN pairing_hash TEXT;
ALTER TABLE rank_sessions ADD COLUMN pairing_until INTEGER;
CREATE UNIQUE INDEX rank_pairing_lookup ON rank_sessions(player,pairing_hash) WHERE pairing_hash IS NOT NULL;

CREATE TABLE rank_managers (
  player TEXT NOT NULL REFERENCES rank_players(id) ON DELETE CASCADE,
  owner_hash TEXT NOT NULL,
  PRIMARY KEY(player,owner_hash)
);
