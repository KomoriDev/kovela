-- Keep any existing administrator-defined boards and visibility for this package.
INSERT INTO rank_games (id, name, enabled, boards) VALUES
  ('com.komoridev.skyherd', '云野飞骑', 1, '[{"id":"distance","name":"最远骑行","unit":"米","min":1,"max":999999999,"enabled":true}]')
ON CONFLICT(id) DO NOTHING;
