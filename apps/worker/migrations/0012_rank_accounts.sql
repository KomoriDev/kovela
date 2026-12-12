-- Old owner hashes are one-way. Bind old rows only on proof of their old key.
ALTER TABLE rank_players ADD COLUMN account_hash TEXT;
CREATE UNIQUE INDEX rank_players_account ON rank_players(account_hash);

-- Keep the old token column as the last profile update guard for avatar writes.
-- Only these independent sessions authenticate requests after the migration.
CREATE TABLE rank_sessions (
  player TEXT NOT NULL REFERENCES rank_players(id) ON DELETE CASCADE,
  terminal_hash TEXT NOT NULL,
  token_hash TEXT NOT NULL UNIQUE,
  expires_at INTEGER NOT NULL,
  can_manage INTEGER NOT NULL CHECK(can_manage IN (0,1)),
  PRIMARY KEY(player,terminal_hash)
);
CREATE INDEX rank_sessions_expiry ON rank_sessions(expires_at);
INSERT INTO rank_sessions(player,terminal_hash,token_hash,expires_at,can_manage)
  SELECT id,owner_hash,token_hash,expires_at,1 FROM rank_players;
