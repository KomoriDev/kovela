-- Keep binary payloads out of the player rows read by every leaderboard.
ALTER TABLE rank_players ADD COLUMN avatar_hash TEXT;
CREATE INDEX rank_public_avatar ON rank_players(avatar_hash)
  WHERE hidden=0 AND avatar_hash IS NOT NULL;

CREATE TABLE rank_avatars (
  player TEXT PRIMARY KEY REFERENCES rank_players(id) ON DELETE CASCADE,
  jpeg BLOB NOT NULL CHECK(typeof(jpeg)='blob' AND length(jpeg) BETWEEN 1 AND 10240)
);
