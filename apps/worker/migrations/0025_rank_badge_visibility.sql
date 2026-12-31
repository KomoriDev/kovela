ALTER TABLE rank_players ADD COLUMN badge_hidden INTEGER NOT NULL DEFAULT 0 CHECK(badge_hidden IN (0,1));
