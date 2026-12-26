-- B4 受控资金账户初始化脚本（TBD-79 A、B4-A-03；非 HTTP 接口）
-- 用途：在没有 fin_bank_account 建档 HTTP 接口前，由运维/迁移账号受控写入资金账户，
--       可选关联一条 fin_account_profile（profile_id 为模块 15 sys_bank_account 版本 UUID，
--       跨批物理外键按 TBD-79 A 顺延）。
-- 用法（示例，psql）：
--   psql "$MIGRATE_DATABASE_URL" \
--     -v entity_id='01900000-0000-7000-8000-000000000101' \
--     -v operator_account_id='<iam_account.id>' \
--     -v code='BASIC01' -v institution='中国工商银行北京分行' -v owner_name='示例科技有限公司' \
--     -v account_ref='6222021001123451234' -v currency='CNY' \
--     -v profile_id='<sys_bank_account.id 版本 UUID>' \
--     -f scripts/db/b4_bank_account_init.sql
-- 幂等/冲突：同主体 code 撞 uq_fin_bank_account_01 或同 (entity_id, account_ref, currency)
--             撞 uq_fin_bank_account_02 时不创建第二行，改为写 sys_audit 拒绝审计并以非零码退出。
-- 回退：按 fin_account_profile、fin_bank_account 主键执行补偿删除须逐次另批，本脚本不删除数据。

\set ON_ERROR_STOP on

BEGIN;

WITH ins AS (
    INSERT INTO fin_bank_account
        (entity_id, code, institution, owner_name, account_ref, currency, active, created_at, updated_at)
    VALUES
        (:'entity_id'::uuid, :'code', :'institution', :'owner_name', :'account_ref', :'currency', true, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
    ON CONFLICT DO NOTHING
    RETURNING id
)
SELECT COALESCE((SELECT id FROM ins), '00000000-0000-0000-0000-000000000000'::uuid) AS account_id,
       ((SELECT id FROM ins) IS NOT NULL) AS created
\gset

\if :created
    INSERT INTO sys_audit
        (trace_key, account_id, actor_ref, action, object_type, object_id, result, changes, reason, origin, happened_at)
    VALUES
        ('b4-bank-init-' || gen_random_uuid()::text, :'operator_account_id'::uuid, :'operator_account_id',
         'fin_bank_account.init', 'fin_bank_account', :'account_id'::uuid, 'allow',
         jsonb_build_object('code', :'code', 'entity_id', :'entity_id'::uuid, 'owner_name', :'owner_name',
                            'institution', :'institution', 'currency', :'currency',
                            'account_ref_masked', repeat('*', GREATEST(length(:'account_ref') - 4, 0)) || right(:'account_ref', 4)),
         '受控初始化建档脚本', 'cli', CURRENT_TIMESTAMP)
    ON CONFLICT DO NOTHING;

    \if :{?profile_id}
        INSERT INTO fin_account_profile (account_id, profile_id, linked_at, created_at, updated_at)
        VALUES (:'account_id'::uuid, :'profile_id'::uuid, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
        ON CONFLICT (account_id, profile_id) DO NOTHING;
    \endif

    COMMIT;
    \echo 'fin_bank_account initialized: ':account_id
\else
    INSERT INTO sys_audit
        (trace_key, account_id, actor_ref, action, object_type, object_id, result, changes, reason, origin, happened_at)
    VALUES
        ('b4-bank-init-' || gen_random_uuid()::text, :'operator_account_id'::uuid, :'operator_account_id',
         'fin_bank_account.init', 'fin_bank_account', NULL, 'deny',
         jsonb_build_object('code', :'code', 'entity_id', :'entity_id'::uuid, 'currency', :'currency'),
         '重复账户代码或 (account_ref, currency) 被约束拒绝，不创建第二行', 'cli', CURRENT_TIMESTAMP);

    COMMIT;
    \echo 'rejected: duplicate fin_bank_account code or (account_ref, currency)'
    DO $$ BEGIN RAISE EXCEPTION 'duplicate fin_bank_account: code or (account_ref, currency) exists'; END $$;
\endif
