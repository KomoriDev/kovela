-- Preserve cursors so an interrupted import cannot silently spend the next day's quota.
UPDATE afdian_tasks SET state='paused', updated_at=unixepoch() WHERE state='running';
