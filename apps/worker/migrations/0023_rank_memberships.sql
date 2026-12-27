-- Opt-in only. Keep purchase data and order numbers out of the player profile.
CREATE TABLE rank_memberships (
  player TEXT PRIMARY KEY REFERENCES rank_players(id) ON DELETE CASCADE,
  buyer_id TEXT NOT NULL UNIQUE
);
