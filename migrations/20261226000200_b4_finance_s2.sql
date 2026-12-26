-- B4 财务批次 S2：退款与开票权限种子（06.15～06.20 / API-06-010/011/012/013/020/031～034）
-- 依据 PRODUCT §11.5.2、TBD-82/88/91；表结构已在 20261226000100 落地，本迁移仅追加权限。
-- 回退：scripts/db/b4_finance_s2_rollback.sql

-- 1. finance（0007，出纳及财务经办）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000007', 'fin_refund', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_refund', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_refund', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_refund', 'sm0615-1-a04', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_refund', 'sm0615-1-a06', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_refund', 'sm0615-1-a07', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_refund', 'sm0615-1-a08', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_refund_payment', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_refund_payment', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_refund_payment', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_bill_request', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_bill_request', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_bill_request', 'sm0617-1-a02', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_bill_request', 'sm0617-1-a03', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_bill_request', 'sm0617-1-a05', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_bill_request', 'sm0617-1-a06', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_bill_item', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_bill_item', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_invoice', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_invoice', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_invoice', 'create', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_invoice_line', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000007', 'fin_invoice_line', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 2. finance_lead（0010，财务主管/复核审批人）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000010', 'fin_refund', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_refund', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_refund', 'sm0615-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_refund', 'sm0615-1-a06', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_refund', 'sm0615-1-a07', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_refund', 'sm0615-1-a08', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_refund', 'update', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_refund_payment', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_refund_payment', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_bill_request', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_bill_request', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_bill_request', 'sm0617-1-a01', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_bill_request', 'sm0617-1-a04', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_bill_request', 'sm0617-1-a05', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_bill_request', 'sm0617-1-a06', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_bill_request', 'update', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_bill_item', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_bill_item', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_invoice', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_invoice', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_invoice', 'sm0619-1-a08', 'allow', 'all_authorized', '{}'::jsonb, '{"tax_no":"full"}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_invoice_line', 'list', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000010', 'fin_invoice_line', 'read', 'allow', 'all_authorized', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);

-- 3. sales（0003）/ sales_manager（0004）：TBD-82 退款自助申请（范围隔离）
INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES
('01900000-0000-7000-8000-000000000003', 'fin_refund', 'create', 'allow', 'self_and_collab', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz),
('01900000-0000-7000-8000-000000000004', 'fin_refund', 'create', 'allow', 'self_and_subordinates', '{}'::jsonb, '{}'::jsonb, '2020-01-01T00:00:00Z'::timestamptz);
