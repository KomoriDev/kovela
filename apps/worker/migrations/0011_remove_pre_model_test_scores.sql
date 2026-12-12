-- One-time cleanup of the two public pre-model test results (all/week/day).
-- Match the original snapshots, not the nickname or every untagged player.
-- Keep receipts so a retry cannot put the deleted results back on the board.
DELETE FROM rank_bests
WHERE device_model = '' AND period IN ('all', 'week', 'day')
  AND (player, game, board, value, achieved_at) IN (VALUES
    ('f8eba5f1-bd9d-48bc-86d0-aa05658abc63', 'com.komoridev.angrybirds', 'stars', 83, 1797080101710),
    ('97a7a4e7-e140-4a48-8fa5-bc91ffbaa9b7', 'com.komoridev.watermelon', 'classic', 11879, 1797076835298)
  );
