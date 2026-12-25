-- B2 官网页面必需写接口补充迁移（追加迁移）：
-- 1) cms_seo_scan：SEO 巡检任务（API-01-021 受理与 GET /staff/jobs/{job_id}/progress 查询）；
-- 2) crm_pipeline/crm_stage/crm_route_rule/crm_route_member/crm_demo 等表已由 0004 建立，本次只补巡检任务表。
-- 回退：scripts/db/b2_ops_jobs_rollback.sql（须先于 b2_idem_snapshot_rollback.sql 执行）。

BEGIN;

CREATE TABLE cms_seo_scan (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    site_id uuid NOT NULL REFERENCES cms_site(id),
    operator_id uuid,
    state varchar(16) NOT NULL DEFAULT 'running',
    paths jsonb NOT NULL DEFAULT '[]'::jsonb,
    scanned integer NOT NULL DEFAULT 0,
    issues integer NOT NULL DEFAULT 0,
    created_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamptz(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
    row_version bigint NOT NULL DEFAULT 1,
    CONSTRAINT ck_cms_seo_scan_state CHECK (state IN ('running', 'succeeded', 'failed'))
);
CREATE INDEX ix_cms_seo_scan_01 ON cms_seo_scan (site_id, created_at);
CREATE INDEX ix_cms_seo_scan_02 ON cms_seo_scan (state, created_at);

COMMIT;
