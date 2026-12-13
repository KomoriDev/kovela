-- The old validator already normalized all supported whitespace to ASCII spaces.
-- Match the same punctuation and ASCII case variants as normalizeModel.
UPDATE rank_bests SET device_model = ''
WHERE lower(replace(replace(replace(replace(replace(device_model, ' ', ''), '.', ''), '_', ''), '/', ''), '-', '')) = 'devproduct';

DELETE FROM rank_model_bests
WHERE lower(replace(replace(replace(replace(replace(device_model, ' ', ''), '.', ''), '_', ''), '/', ''), '-', '')) = 'devproduct';
