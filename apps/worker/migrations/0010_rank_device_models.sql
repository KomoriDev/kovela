-- The winning submission's model, not the player's most recently used device.
-- SQLite supplies this constant for pre-migration rows without a backfill.
ALTER TABLE rank_bests ADD COLUMN device_model TEXT NOT NULL DEFAULT '';

-- SQLite NOCASE folds ASCII only, retaining the spelling of the actual record.
CREATE TABLE rank_model_bests (
  player TEXT NOT NULL REFERENCES rank_players(id) ON DELETE CASCADE,
  game TEXT NOT NULL,
  board TEXT NOT NULL,
  period TEXT NOT NULL,
  device_model TEXT COLLATE NOCASE NOT NULL CHECK(length(device_model) BETWEEN 1 AND 64),
  bucket INTEGER NOT NULL,
  value INTEGER NOT NULL,
  achieved_at INTEGER NOT NULL,
  seq INTEGER NOT NULL,
  hidden INTEGER NOT NULL,
  PRIMARY KEY(player, game, board, period, device_model)
);

-- Supports both one model's ordered page and seeking to the next visible model.
CREATE INDEX rank_model_order ON rank_model_bests(
  game, board, period, bucket, hidden, device_model, value DESC, seq
);
