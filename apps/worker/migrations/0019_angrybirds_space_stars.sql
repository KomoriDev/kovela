-- 40 classic + 24 space levels. Preserve scores, other boards and admin settings.
UPDATE rank_games
SET boards = json_set(boards, '$[' || board.key || '].max', 192),
    revision = revision + 1
FROM json_each((SELECT boards FROM rank_games WHERE id = 'com.komoridev.angrybirds')) AS board
WHERE rank_games.id = 'com.komoridev.angrybirds'
  AND json_extract(board.value, '$.id') = 'stars'
  AND json_extract(board.value, '$.max') = 120;
