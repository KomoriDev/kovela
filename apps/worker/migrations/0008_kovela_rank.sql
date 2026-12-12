CREATE TABLE rank_players (
  id TEXT PRIMARY KEY,
  owner_hash TEXT NOT NULL UNIQUE,
  token_hash TEXT NOT NULL UNIQUE,
  expires_at INTEGER NOT NULL,
  name TEXT NOT NULL,
  hidden INTEGER NOT NULL DEFAULT 0
);

-- Keep receipts for the offline retry window, not a permanent game log.
CREATE TABLE rank_receipts (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  player TEXT NOT NULL REFERENCES rank_players(id) ON DELETE CASCADE,
  game TEXT NOT NULL,
  client_id TEXT NOT NULL,
  batch TEXT NOT NULL,
  received_at INTEGER NOT NULL,
  UNIQUE(player, game, client_id)
);
CREATE INDEX rank_receipts_expiry ON rank_receipts(received_at);

-- One personal best per period. New days and weeks reuse the same rows.
CREATE TABLE rank_bests (
  player TEXT NOT NULL REFERENCES rank_players(id) ON DELETE CASCADE,
  game TEXT NOT NULL,
  board TEXT NOT NULL,
  period TEXT NOT NULL,
  bucket INTEGER NOT NULL,
  value INTEGER NOT NULL,
  achieved_at INTEGER NOT NULL,
  seq INTEGER NOT NULL,
  hidden INTEGER NOT NULL,
  PRIMARY KEY(player, game, board, period)
);
CREATE INDEX rank_order ON rank_bests(game, board, period, bucket, hidden, value DESC, seq);

CREATE TABLE rank_progress (
  player TEXT NOT NULL REFERENCES rank_players(id) ON DELETE CASCADE,
  game TEXT NOT NULL,
  rev INTEGER NOT NULL,
  data TEXT NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY(player, game)
);
