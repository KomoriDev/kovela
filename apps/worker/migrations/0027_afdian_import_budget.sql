-- Per-task counters share a UTC daily cap. Starting a new run never clears usage.
ALTER TABLE afdian_tasks ADD COLUMN budget_day INTEGER NOT NULL DEFAULT 0;
ALTER TABLE afdian_tasks ADD COLUMN budget_used INTEGER NOT NULL DEFAULT 0;

-- Populate only on manual plan imports, in bounded purchase pages. One row per
-- distinct plan rather than an index build over every historical purchase.
CREATE TABLE afdian_purchase_plans (plan_id TEXT PRIMARY KEY, run TEXT NOT NULL);
CREATE INDEX afdian_purchase_plan_run ON afdian_purchase_plans(run,plan_id);
