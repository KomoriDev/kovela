-- One row per package: publish all its boards atomically. Scores keep their original keys.
CREATE TABLE rank_games (
  id TEXT PRIMARY KEY NOT NULL,
  name TEXT NOT NULL,
  enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
  boards TEXT NOT NULL CHECK (json_valid(boards) AND json_type(boards) = 'array'),
  revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0)
);

INSERT INTO rank_games (id, name, enabled, boards) VALUES
  ('com.komoridev.billiard', '口袋台球', 1, '[{"id":"snooker","name":"单人斯诺克清台","unit":"分","min":1,"max":147,"enabled":true}]'),
  ('com.komoridev.angrybirds', '愤怒的小鸟', 1, '[{"id":"stars","name":"总星数","unit":"星","min":1,"max":120,"enabled":true}]'),
  ('com.komoridev.watermelon', '合成大西瓜', 1, '[{"id":"classic","name":"单局最高分","unit":"分","min":1,"max":9999999,"enabled":true}]');
