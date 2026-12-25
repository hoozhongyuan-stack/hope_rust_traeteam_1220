#!/usr/bin/env node
/**
 * B3 S2 模块 04 项目交付（UI-04-01～11）真实后端隔离库联调脚本。
 *
 * 前置（由运行方启动，脚本不硬编码工作区路径，全部经环境变量/脚本相对路径解析）：
 *  1) 隔离 PostgreSQL 18（默认 /tmp/b3pfpg-sock:55436，库 hope_b3_project_ui，已迁移+bootstrap 管理员）；
 *  2) 真实 hope-api（默认 localhost:18084，连接 hope_runtime）；
 *  3) admin-web preview（默认 localhost:15175，代理至 API）；
 *  4) apps/web Nuxt server（默认 localhost:13002，NUXT_API_BASE_URL 指向 API）。
 *
 * 运行：node apps/admin-web/scripts/e2e-b3-project.mjs
 * 证据：JSON + 截图写入仓库 artifacts/b3-project-frontend 并同步 os.homedir()/b3-project-frontend-evidence（B3P_EVIDENCE_DIR 可覆盖）。
 * 原则：SQL 夹具仅用于未提供 HTTP 写入口的数据（员工/账号/角色绑定、客户与成员、sys_file、跨主体合同、审批凭单 wf_instance、客户项目披露 pm_member、线下验收凭据 signed_file_id/verified_by）；
 *       合同签发生效、立项、里程碑/任务/工时/风险/缺陷/变更/上线/交付/验收/移交/归档、客户门户查看/验收/变更确认全部走真实后端与浏览器 UI。
 */
import fs from 'node:fs'
import path from 'node:path'
import {
  ENV,
  OUT_DIR,
  SHOT_DIR,
  REPO_ROOT,
  api,
  apiOrThrow,
  clickByTest,
  createReportRunner,
  escapeSql,
  fillByTest,
  loadChromium,
  realmContext,
  SHARED_EVIDENCE_DIR,
  resetSharedScreenshots,
  shot,
  sql,
  syncEvidenceToShared,
  uiLogin,
} from './e2e-b3-project-helpers.mjs'

const outJson = path.join(OUT_DIR, 'e2e-results.json')
fs.mkdirSync(SHOT_DIR, { recursive: true })
resetSharedScreenshots()
process.on('exit', () => syncEvidenceToShared())

const { execFileSync } = await import('node:child_process')
let gitHead = ''
let gitDirty = ''
let gitBranch = ''
try {
  gitHead = execFileSync('git', ['rev-parse', 'HEAD'], { cwd: REPO_ROOT, encoding: 'utf8' }).trim()
  gitDirty = execFileSync('git', ['status', '--porcelain'], { cwd: REPO_ROOT, encoding: 'utf8' }).trim()
  gitBranch = execFileSync('git', ['rev-parse', '--abbrev-ref', 'HEAD'], { cwd: REPO_ROOT, encoding: 'utf8' }).trim()
} catch {
  gitHead = ''
  gitDirty = ''
  gitBranch = ''
}

const FORBIDDEN_TERMS = ['已收款', '已到账', '已核销', '已开票', '已逾期', '已结清', '已付款']

const report = {
  gitCommit: gitHead,
  gitDirty: Boolean(gitDirty),
  batch: 'B3 S2 前端（PC 后台 UI-04-01～08 + 客户中心 UI-04-09/10/11）真实后端隔离库联调',
  branch: process.env.GIT_BRANCH || gitBranch || 'b3/project-frontend',
  startedAt: new Date().toISOString(),
  environment: {
    uiBase: ENV.uiBase,
    webBase: ENV.webBase,
    apiBase: ENV.apiBase,
    pgDb: ENV.pgDb,
    pgHost: ENV.pgHost,
    pgPort: ENV.pgPort,
    chromeBin: ENV.chromeBin || 'playwright-default',
    note: '真实 hope-api + 隔离 PostgreSQL 18.7（hope_runtime 运行账号）+ admin-web Vite preview + apps/web Nuxt server + Chromium',
  },
  scenarios: [],
  summary: { total: 0, passed: 0, failed: 0, assertions: { total: 0, passed: 0, failed: 0 } },
  fixtures: [],
  backendDefects: [],
  deferredNotes: [],
}

const runScenario = createReportRunner(report, outJson)
const U = () => crypto.randomUUID()

function fixture(desc) {
  report.fixtures.push({ desc, at: new Date().toISOString() })
}

const one = (q) => sql(q)
const rv = (table, id) => Number(one(`SELECT row_version FROM ${table} WHERE id='${id}'`))
const bool = (v) => v === 't' || v === true || v === 'true'
const settle = (page, ms = 350) => page.waitForTimeout(ms)
const actBody = (reason, approval = null, extra = {}) => ({
  reason,
  evidence_ids: null,
  approval_id: approval,
  ...extra,
})

// ---------------------------------------------------------------------------
// 夹具准备（最小 SQL 夹具）
// ---------------------------------------------------------------------------
const adminAccountId = one(`SELECT id FROM iam_account WHERE login='${escapeSql(ENV.adminLogin)}' LIMIT 1`)
const adminEmployeeId = one(`SELECT employee_id FROM iam_account WHERE id='${adminAccountId}'`)
const pwdHash = one(`SELECT pwd_hash FROM iam_account WHERE id='${adminAccountId}'`)
const entityId = one(`SELECT id FROM sys_entity ORDER BY created_at LIMIT 1`)
const siteId = one(`SELECT id FROM cms_site ORDER BY created_at LIMIT 1`)
const deptId = one(`SELECT dept_id FROM org_assignment WHERE employee_id='${adminEmployeeId}' AND primary_job LIMIT 1`)
const positionId = one(`SELECT position_id FROM org_assignment WHERE employee_id='${adminEmployeeId}' AND primary_job LIMIT 1`)
fixture('bootstrap 管理员主体/站点/部门读取')

// 管理员绑定 sales_manager（审批复核人与合同/项目只读范围）
sql(`INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by)
     SELECT '${adminAccountId}', r.id, now(), '${adminAccountId}' FROM iam_role r WHERE r.code='sales_manager'
     AND NOT EXISTS (SELECT 1 FROM iam_binding b WHERE b.account_id='${adminAccountId}' AND b.role_id=r.id AND b.revoked_at IS NULL)`)
fixture('管理员显式绑定 sales_manager（主管/复核/审批复核人）')

function seedStaff(label, roleCode) {
  const emp = U()
  const acc = U()
  sql(`INSERT INTO org_employee (id, staff_no, name, hired_on, state, accepts_lead, on_duty) VALUES ('${emp}','${label.toUpperCase()}','员工-${label}','2026-01-01','active',true,true)`)
  sql(`INSERT INTO org_assignment (employee_id, dept_id, position_id, primary_job, starts_at, manager_id) VALUES ('${emp}','${deptId}','${positionId}',true,'2026-01-01T00:00:00+08:00','${adminEmployeeId}')`)
  sql(`INSERT INTO iam_account (id, realm, login, employee_id, pwd_hash, state) VALUES ('${acc}','staff','${label}','${emp}','${escapeSql(pwdHash)}','active')`)
  sql(`INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) SELECT '${acc}', r.id, now(), '${adminAccountId}' FROM iam_role r WHERE r.code='${roleCode}'`)
  fixture(`员工夹具 ${label}（${roleCode}）`)
  return { login: label, accountId: acc, employeeId: emp }
}

const pm = seedStaff('pm', 'project_service')
// 项目模板登记/启停属 org_admin（配置管理员），为项目经理叠加 org_admin 以便在 UI-04-01 操作模板
sql(`INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by)
     SELECT '${pm.accountId}', r.id, now(), '${adminAccountId}' FROM iam_role r WHERE r.code='org_admin'
     AND NOT EXISTS (SELECT 1 FROM iam_binding b WHERE b.account_id='${pm.accountId}' AND b.role_id=r.id AND b.revoked_at IS NULL)`)
const pm2 = seedStaff('pm2', 'project_service')
const finance = seedStaff('fin', 'finance')
const sales = seedStaff('sales', 'sales')
const outsider = seedStaff('outsider', 'project_service')
const auditor = seedStaff('auditor', 'auditor')
const noaccess = seedStaff('noaccess', 'product_admin')

function seedRole(realm, code, name) {
  return one(`INSERT INTO iam_role (realm, code, name, builtin, active) VALUES ('${realm}','${code}','${name}',false,true) RETURNING id`).split('\n')[0].trim()
}
function addRule(roleId, resource, action, fieldModes = null) {
  const fm = fieldModes ? `'${escapeSql(JSON.stringify(fieldModes))}'::jsonb` : `'{}'::jsonb`
  sql(`INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES ('${roleId}','${resource}','${action}','allow','all_authorized','{}'::jsonb,${fm},'2020-01-01T00:00:00Z')`)
}
const fieldRoleId = seedRole('staff', 'b3p_field_staff', 'B3P 字段策略测试（项目名称掩码）')
addRule(fieldRoleId, 'pm_project', 'list', { fields: ['name'], modes: ['masked'] })
addRule(fieldRoleId, 'pm_project', 'read', { fields: ['name'], modes: ['masked'] })
addRule(fieldRoleId, 'pm_project', 'update')
const fieldtest = seedStaff('fieldtest', 'b3p_field_staff')
fixture('字段策略夹具：b3p_field_staff（pm_project.name 显式 masked，update 允许但掩码禁回填）')

function seedCustomer(label, name) {
  const cid = U()
  sql(`INSERT INTO crm_customer (id, code, name, kind, first_source, lifecycle, ownership, created_at, updated_at) VALUES ('${cid}','CU-${label}','${name}','enterprise','测试','prospect','private',now(),now())`)
  fixture(`客户夹具 ${label}（${name}）`)
  return cid
}
function seedMember(label, customerId, opts = {}) {
  const acc = U()
  const mem = U()
  sql(`INSERT INTO iam_account (id, realm, login, pwd_hash, state) VALUES ('${acc}','customer','${label}','${escapeSql(pwdHash)}','active')`)
  sql(`INSERT INTO iam_member (id, account_id, customer_id, state, approved_at, created_at, updated_at) VALUES ('${mem}','${acc}','${customerId}','active',now(),now(),now())`)
  sql(`INSERT INTO iam_member_site (member_id, site_id, starts_at) VALUES ('${mem}','${siteId}', now() - interval '1 day')`)
  sql(`INSERT INTO iam_binding (account_id, role_id, member_id, starts_at, granted_by) SELECT '${acc}', r.id, '${mem}', now(), '${adminAccountId}' FROM iam_role r WHERE r.code='customer_member'`)
  fixture(`客户账号/成员夹具 ${label}`)
  return { login: label, accountId: acc, memberId: mem }
}

const C1 = seedCustomer('C1', '合成客户甲有限公司')
const C2 = seedCustomer('C2', '合成客户乙有限公司')
const buyer1 = seedMember('buyer1', C1)
const buyer2 = seedMember('buyer2', C1)
const buyerLimited = seedMember('buyerLimited', C1)
const buyerOther = seedMember('buyerOther', C2)

function seedFile(label) {
  const id = U()
  sql(`INSERT INTO sys_file (id, logical_no, revision, object_key, original_name, byte_size, media_type, digest, security_class, status, owner_id, created_at, updated_at)
       VALUES ('${id}','F-${label}-${id}',1,'db://files/${id}','${label}.pdf',16,'application/pdf','sha256:test','private','ready','${adminAccountId}',now(),now())`)
  return id
}
const files = {
  signSeller: seedFile('sign-seller'),
  signBuyer: seedFile('sign-buyer'),
  check: seedFile('check-evidence'),
  delivery1: seedFile('delivery-1'),
  delivery2: seedFile('delivery-2'),
  package: seedFile('handover-package'),
  offline: seedFile('offline-signed'),
  changeProof: seedFile('change-proof'),
  worklogFix: seedFile('worklog-fix'),
}
fixture('sys_file ready 夹具 9 个（签署件/复核依据/交付物/移交材料/线下验收凭据/变更依据）')

function seedApproval(resource, objectId, action, sourceVersion, applicantAccountId, decidedByAccountId, formSnapshot = null) {
  const number = `WF-${U().slice(0, 12)}`
  const snap = formSnapshot ? `'${escapeSql(JSON.stringify(formSnapshot))}'::jsonb` : `'{}'::jsonb`
  const id = one(`INSERT INTO wf_instance (number, resource, object_id, source_version, action, applicant_id, state, decided_by, decided_at, form_snapshot, created_at, updated_at)
                  VALUES ('${number}','${resource}','${objectId}',${Number(sourceVersion)},'${action}','${applicantAccountId}','approved','${decidedByAccountId}',now(),${snap},now(),now()) RETURNING id`).split('\n')[0].trim()
  fixture(`审批单夹具 ${resource}/${action}/v${sourceVersion}（${number}）`)
  return id
}
function seedPortalMember(projectId, memberId, rights, minutesAgo = 1) {
  sql(`INSERT INTO pm_member (project_id, member_id, role, rights, starts_at, created_at, updated_at) VALUES ('${projectId}','${memberId}','client','${escapeSql(JSON.stringify(rights))}'::jsonb, now() - interval '${Number(minutesAgo)} minutes', now(), now())`)
}
function seedProjectEmployee(projectId, employeeId) {
  sql(`INSERT INTO pm_member (project_id, employee_id, role, rights, starts_at, created_at, updated_at) VALUES ('${projectId}','${employeeId}','member','{"scopes":["all"]}'::jsonb, now() - interval '1 minute', now(), now())`)
}

// ---------------------------------------------------------------------------
// 夹具：真实 API 签发 K1 生效合同（50/30/15/5 分期、qty=2）+ SQL 有效待生效合同 K2（CT-05 提前开工）
// ---------------------------------------------------------------------------
const browser = await loadChromium().then((c) =>
  c.launch({ headless: true, executablePath: ENV.chromeBin || undefined, args: ['--no-sandbox', '--disable-dev-shm-usage'] }),
)

const salesCtx = await realmContext(browser, { realm: 'staff', login: sales.login })
const adminCtx = await realmContext(browser, { realm: 'staff', login: ENV.adminLogin })
const financeCtx = await realmContext(browser, { realm: 'staff', login: finance.login })
const pmApiCtx = await realmContext(browser, { realm: 'staff', login: pm.login })
const buyer1ApiCtx = await realmContext(browser, { realm: 'customer', login: buyer1.login })

const STANDARD_TERMS = [
  { installment: 1, amount: '50000.00', trigger: '生效', term_days: 0 },
  { installment: 2, amount: '30000.00', trigger: '上线', term_days: 0 },
  { installment: 3, amount: '15000.00', trigger: '验收', term_days: 0 },
  { installment: 4, amount: '5000.00', trigger: '质保结束', term_days: 0 },
]

const createdContract = await apiOrThrow(salesCtx, 'POST', '/api/v1/staff/contracts', {
  body: { entity_id: entityId, customer_id: C1, title: 'K1 项目交付合同', kind: '软件销售', source: 'direct', opportunity_id: null, parent_id: null, template_id: null },
})
const K1 = createdContract.contract_id
const v1 = await apiOrThrow(salesCtx, 'POST', `/api/v1/staff/contracts/${K1}/versions`, {
  version: rv('ct_contract', K1),
  body: {
    parties: { seller: '本方签约主体', buyer: '客户签约主体', signers: ['甲方法定代表人', '乙方法定代表人'] },
    lines: [
      {
        stable_key: U(),
        quote_line_id: null,
        title: '标准版软件授权',
        pricing: '固定',
        unit: '套',
        qty: '2',
        unit_price: '50000.00',
        tax_rate: '0.06',
        work_scope: { scope: '标准版授权', delivery: ['安装包', '操作手册'] },
      },
    ],
    effective_rule: { mode: 'all', events: ['signed'], first_amount: null, effective_on: null },
    payment_terms: STANDARD_TERMS,
    service_terms: { start_event: 'acceptance', months: 12, exceptions: [] },
  },
})
const K1V = v1.version_id
const K1_LINE = one(`SELECT id FROM ct_line WHERE version_id='${K1V}' LIMIT 1`)
fixture(`合同 K1 起草并编制第 1 版（含税 100000.00，qty=2，标的 ${K1_LINE}）`)

const submitApproval = seedApproval('ct_version', K1V, 'sm0303-1-a03', 1, sales.accountId, adminAccountId)
await apiOrThrow(salesCtx, 'POST', `/api/v1/staff/actions/ct-version/${K1V}/sm0303-1-a01`, {
  version: rv('ct_version', K1V),
  body: actBody('版本送审并消费审批', submitApproval),
})
for (const [side, signer, evidence] of [
  ['甲方', '甲方法定代表人', files.signSeller],
  ['乙方', '乙方法定代表人', files.signBuyer],
]) {
  const sign = await apiOrThrow(salesCtx, 'POST', `/api/v1/staff/contract-versions/${K1V}/signatures`, {
    version: rv('ct_version', K1V),
    body: { side, signer, channel: 'offline', evidence_id: evidence, signed_at: new Date().toISOString() },
  })
  await apiOrThrow(adminCtx, 'POST', `/api/v1/staff/signatures/${sign.signature_id}/checks`, {
    version: rv('ct_party_sign', sign.signature_id),
    body: { decision: 'approve', evidence_id: files.check, reason: '线下签署件复核一致' },
  })
}
await apiOrThrow(salesCtx, 'POST', `/api/v1/staff/actions/ct-contract/${K1}/sm0302-1-a02`, {
  version: rv('ct_contract', K1),
  body: actBody('双方签齐'),
})
const pendingApproval = seedApproval('ct_contract', K1, 'sm0302-2-a01', rv('ct_contract', K1), sales.accountId, adminAccountId)
await apiOrThrow(salesCtx, 'POST', `/api/v1/staff/actions/ct-contract/${K1}/sm0302-2-a01`, {
  version: rv('ct_contract', K1),
  body: actBody('签齐进入待生效', pendingApproval),
})
const effect = await apiOrThrow(financeCtx, 'POST', `/api/v1/staff/actions/ct-contract/${K1}/sm0302-2-a03`, {
  version: rv('ct_contract', K1),
  body: actBody('生效核验通过'),
})
fixture(`合同 K1 生效（legal_state=${effect.legal_state}），生效即写第 1 期触发事实（50,000.00）与项目类履约待办`)
report.deferredNotes.push('合同 K1 经真实后端完整签发（模板外直接起草→版本→送审消费审批→线下签署+双人复核→齐签→待生效→生效）')

// S2 阻断复验专用独立客户/合同/项目夹具：均与 K1/K2 隔离，合同生效走真实后端 API，最小 SQL 仅用于员工/成员/凭据。
const QA_TERMS = [
  { installment: 1, amount: '50000.00', trigger: '生效', term_days: 0 },
  { installment: 2, amount: '30000.00', trigger: '上线', term_days: 0 },
  { installment: 3, amount: '15000.00', trigger: '验收', term_days: 0 },
  { installment: 4, amount: '5000.00', trigger: '质保结束', term_days: 0 },
]

async function createActiveContractQa(title, customerId) {
  const created = await apiOrThrow(salesCtx, 'POST', '/api/v1/staff/contracts', {
    body: { entity_id: entityId, customer_id: customerId, title, kind: '软件销售', source: 'direct', opportunity_id: null, parent_id: null, template_id: null },
  })
  const contractId = created.contract_id
  const ver = await apiOrThrow(salesCtx, 'POST', `/api/v1/staff/contracts/${contractId}/versions`, {
    version: rv('ct_contract', contractId),
    body: {
      parties: { seller: '本方签约主体', buyer: '客户签约主体', signers: ['甲方法定代表人', '乙方法定代表人'] },
      lines: [
        {
          stable_key: U(),
          quote_line_id: null,
          title: `${title} 软件授权`,
          pricing: '固定',
          unit: '套',
          qty: '2',
          unit_price: '50000.00',
          tax_rate: '0.06',
          work_scope: { scope: '标准版授权', delivery: ['安装包', '操作手册'] },
        },
      ],
      effective_rule: { mode: 'all', events: ['signed'], first_amount: null, effective_on: null },
      payment_terms: QA_TERMS,
      service_terms: { start_event: 'acceptance', months: 12, exceptions: [] },
    },
  })
  const versionId = ver.version_id
  const submitAppr = seedApproval('ct_version', versionId, 'sm0303-1-a03', rv('ct_version', versionId), sales.accountId, adminAccountId)
  await apiOrThrow(salesCtx, 'POST', `/api/v1/staff/actions/ct-version/${versionId}/sm0303-1-a01`, {
    version: rv('ct_version', versionId),
    body: actBody('版本送审并消费审批', submitAppr),
  })
  for (const [side, signer, evidence] of [
    ['甲方', '甲方法定代表人', files.signSeller],
    ['乙方', '乙方法定代表人', files.signBuyer],
  ]) {
    const sign = await apiOrThrow(salesCtx, 'POST', `/api/v1/staff/contract-versions/${versionId}/signatures`, {
      version: rv('ct_version', versionId),
      body: { side, signer, channel: 'offline', evidence_id: evidence, signed_at: new Date().toISOString() },
    })
    await apiOrThrow(adminCtx, 'POST', `/api/v1/staff/signatures/${sign.signature_id}/checks`, {
      version: rv('ct_party_sign', sign.signature_id),
      body: { decision: 'approve', evidence_id: files.check, reason: '线下签署件复核一致' },
    })
  }
  await apiOrThrow(salesCtx, 'POST', `/api/v1/staff/actions/ct-contract/${contractId}/sm0302-1-a02`, {
    version: rv('ct_contract', contractId),
    body: actBody('双方签齐'),
  })
  const pendingAppr = seedApproval('ct_contract', contractId, 'sm0302-2-a01', rv('ct_contract', contractId), sales.accountId, adminAccountId)
  await apiOrThrow(salesCtx, 'POST', `/api/v1/staff/actions/ct-contract/${contractId}/sm0302-2-a01`, {
    version: rv('ct_contract', contractId),
    body: actBody('签齐进入待生效', pendingAppr),
  })
  const effect = await apiOrThrow(financeCtx, 'POST', `/api/v1/staff/actions/ct-contract/${contractId}/sm0302-2-a03`, {
    version: rv('ct_contract', contractId),
    body: actBody('生效核验通过'),
  })
  const lineId = one(`SELECT id FROM ct_line WHERE version_id='${versionId}' LIMIT 1`)
  fixture(`S2阻断复验合同 ${title} 生效（contract=${contractId} v1=${versionId} line=${lineId} legal=${effect.legal_state}）`)
  return { contractId, versionId, lineId }
}

async function createProjectQa({ contractId, lineId, name, qty = '2' }) {
  const created = await apiOrThrow(pmApiCtx, 'POST', '/api/v1/staff/projects', {
    noIfMatch: true,
    body: {
      contract_id: contractId,
      name,
      manager_id: pm.employeeId,
      target: `${name} 交付目标`,
      plan_start: '2026-01-05',
      plan_end: '2026-03-31',
      scopes: [{ line_id: lineId, quantity: qty, scope: `${name} 范围` }],
      early_approval_id: null,
    },
  })
  fixture(`按合同 API 立项 ${name}（project_id=${created.project_id}）`)
  return created.project_id
}

async function driveProjectQa(projectId, { toReview = false } = {}) {
  await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/projects/${projectId}/milestones`, {
    version: rv('pm_project', projectId),
    body: { code: 'M1', title: '整体验收节点', owner_id: pm.employeeId, due_on: '2026-02-01', criteria: ['验收标准达成'], weight: '1' },
  })
  await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/actions/pm-project/${projectId}/sm0401-1-a01`, { version: rv('pm_project', projectId), body: actBody('编制计划') })
  await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/actions/pm-project/${projectId}/sm0401-1-a02`, { version: rv('pm_project', projectId), body: actBody('开工') })
  const del = await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/projects/${projectId}/deliveries`, {
    version: rv('pm_project', projectId),
    body: { code: 'D1', file_id: seedFile('qa-deliver') },
  })
  if (toReview) {
    await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/actions/pm-project/${projectId}/sm0401-1-a03`, { version: rv('pm_project', projectId), body: actBody('提交验收') })
  }
  return del.delivery_id
}

// K2：有效待生效合同（SQL 夹具），用于 CT-05 未生效合同提前开工审批一次性消费与首款事实
const K2 = U()
const K2V = U()
const K2_LINE = U()
sql(`INSERT INTO ct_contract (id, contract_no, entity_id, customer_id, owner_id, dept_id, title, kind, source, currency, active_revision, sign_state, legal_state, delivery_state, signed_on, created_at, updated_at)
     VALUES ('${K2}','HT-PEND-${K2.slice(0, 8)}','${entityId}','${C1}','${sales.employeeId}','${deptId}','K2 待生效合同','软件销售','direct','CNY',NULL,'signed','pending','pending','2026-01-05',now(),now())`)
sql(`INSERT INTO ct_version (id, contract_id, revision, author_id, parties, effective_rule, requirements, payment_terms, service_terms, fixed_amount, estimated_amount, net_amount, tax, discount, state, created_at, updated_at)
     VALUES ('${K2V}','${K2}',1,'${sales.employeeId}','{}'::jsonb,'${escapeSql(JSON.stringify({ mode: 'all', events: ['first_payment'], first_amount: '30000.00', effective_on: null }))}'::jsonb,'{}'::jsonb,'${escapeSql(JSON.stringify(STANDARD_TERMS))}'::jsonb,'${escapeSql(JSON.stringify({ start_event: 'acceptance' }))}'::jsonb,100000,0,100000,0,0,'locked',now(),now())`)
sql(`INSERT INTO ct_line (id, version_id, line_no, stable_key, title, pricing, unit, qty, unit_price, tax_rate, tax, amount, gift, work_scope, created_at, updated_at)
     VALUES ('${K2_LINE}','${K2V}',1,'${U()}','标准版软件授权','固定','套',1,100000,0.06,0,100000,false,'{}'::jsonb,now(),now())`)
const earlyApproval = seedApproval('ct_contract', K2, 'sm0302-3-a01', 1, pm.accountId, adminAccountId, { risk: '客户急需上线', hours_limit: 40, until: '2026-02-10' })
fixture(`待生效合同 K2（legal_state=pending）与提前开工批准 ${earlyApproval}（申请人 pm，复核人 admin，hours_limit=40）`)

// ---------------------------------------------------------------------------
// UI 辅助
// ---------------------------------------------------------------------------
async function goto(page, urlPath) {
  await page.goto(`${ENV.uiBase}${urlPath}`, { waitUntil: 'networkidle' })
  await page.waitForTimeout(250)
}

async function gotoProject(page, viewPath, projectId) {
  await page.goto(`${ENV.uiBase}${viewPath}?project_id=${projectId}`, { waitUntil: 'networkidle' })
  await page.waitForSelector('[data-test="p4-project-summary"]', { timeout: 12000 })
  await page.waitForTimeout(300)
}

async function visibleDialog(page) {
  const dlg = page.locator('.el-dialog:visible').last()
  await dlg.waitFor({ state: 'visible', timeout: 8000 })
  return dlg
}

async function closeDialog(page) {
  const dlg = await visibleDialog(page)
  const cancel = dlg.locator('button', { hasText: '取消' }).first()
  if (await cancel.count()) await cancel.click()
  else await page.keyboard.press('Escape')
  await page.waitForFunction(() => Array.from(document.querySelectorAll('.el-dialog')).every((el) => el.offsetParent === null), { timeout: 6000 }).catch(() => {})
  await page.waitForTimeout(200)
}

async function waitDialogsClosed(page) {
  await page
    .waitForFunction(() => Array.from(document.querySelectorAll('.el-dialog')).every((el) => el.offsetParent === null), { timeout: 10000 })
    .catch(() => {})
  await page.waitForTimeout(300)
}

async function p4Dialog(page, fields = {}, opts = {}) {
  const dlg = await visibleDialog(page)
  if (fields.reason !== undefined) await fillByTest(dlg, 'p4-reason', fields.reason)
  if (fields.approval !== undefined) await fillByTest(dlg, 'p4-approval', fields.approval)
  if (fields.evidence !== undefined) await fillByTest(dlg, 'p4-evidence', fields.evidence)
  if (fields.conclusion !== undefined) await fillByTest(dlg, 'p4-conclusion', fields.conclusion)
  if (fields.owner !== undefined) await fillByTest(dlg, 'p4-owner', fields.owner)
  if (fields.dueOn !== undefined) await fillByTest(dlg, 'p4-due-on', fields.dueOn)
  if (opts.expectError) {
    await clickByTest(dlg, 'p4-confirm-submit')
    const err = dlg.locator('[data-test="p4-dialog-error"]')
    await err.waitFor({ state: 'visible', timeout: 10000 })
    return (await err.innerText()).trim()
  }
  await clickByTest(dlg, 'p4-confirm-submit')
  await waitDialogsClosed(page)
  await settle(page)
  return ''
}

async function setInput(scope, testId, value) {
  await fillByTest(scope, testId, value)
}

async function createProjectViaUI(page, { contractId, name, managerId, target, start, end, scopes, early = '' }) {
  await clickByTest(page, 'p4-open-create')
  const dlg = await visibleDialog(page)
  await fillByTest(dlg, 'p4-new-contract', contractId)
  await fillByTest(dlg, 'p4-new-name', name)
  await fillByTest(dlg, 'p4-new-manager', managerId)
  await fillByTest(dlg, 'p4-new-target', target)
  await fillByTest(dlg, 'p4-new-start', start)
  await fillByTest(dlg, 'p4-new-end', end)
  for (let i = 0; i < scopes.length; i += 1) {
    if (i > 0) await clickByTest(dlg, 'p4-new-scope-add')
    await fillByTest(dlg, `p4-new-scope-line-${i}`, scopes[i].lineId)
    await fillByTest(dlg, `p4-new-scope-qty-${i}`, scopes[i].quantity)
    await fillByTest(dlg, `p4-new-scope-text-${i}`, scopes[i].scope)
  }
  if (early) await fillByTest(dlg, 'p4-new-early', early)
  await clickByTest(dlg, 'p4-new-submit')
}

async function scanForbidden(page, where, t) {
  const html = await page.content()
  const hits = FORBIDDEN_TERMS.filter((term) => html.includes(term))
  t.check(`${where} 不出现财务结论禁用词（${FORBIDDEN_TERMS.join('/')}）`, hits.length === 0, hits.join(','))
}

let K1_P1 = ''
let K1_P2 = ''
let K1_P2_DEL = ''
let K1_P2_ACC = ''
let K1_D2 = ''
let K1_ACC1 = ''
let K1_ACC2 = ''
let K1_ACC3 = ''
let CH1 = ''
let K1_DEP1 = ''

// ---------------------------------------------------------------------------
// S01 权限 fail-closed：无权菜单隐藏、直访 /403 零业务请求、只读无写入口、客户域拒绝
// ---------------------------------------------------------------------------
await runScenario('S01', '权限 fail-closed：noaccess 直访 /project/* 跳 403 零业务请求；客户域拒绝；审计只读无写入口', { ui: 'UI-04-01/02' }, async (t) => {
  const no = await realmContext(browser, { realm: 'staff', login: noaccess.login })
  const noPage = await no.newPage()
  const staffApiCalls = []
  noPage.on('request', (req) => {
    if (req.url().includes('/api/v1/staff/')) staffApiCalls.push(`${req.method()} ${req.url()}`)
  })
  await goto(noPage, '/project/projects')
  t.check('无 pm_* 权限账号直访 /project/projects 被路由守卫拦截到 /403', new URL(noPage.url()).pathname === '/403', noPage.url())
  t.check('被拦截期间零 /api/v1/staff 业务请求', staffApiCalls.length === 0, staffApiCalls.join('; '))
  t.check('无权菜单不渲染「项目交付」分组', !(await noPage.content()).includes('项目交付'))
  await no.close()

  const cust = await realmContext(browser, { realm: 'customer', login: buyer1.login })
  const custPage = await cust.newPage()
  await goto(custPage, '/project/projects')
  t.check('客户身份域访问员工后台 /project/projects 跳 /403', new URL(custPage.url()).pathname === '/403', custPage.url())
  await cust.close()

  // 审计只读：可读页面但无任何写入口
  const aud = await realmContext(browser, { realm: 'staff', login: auditor.login })
  const audPage = await aud.newPage()
  const writes = []
  audPage.on('request', (req) => {
    if (!['GET', 'HEAD', 'OPTIONS'].includes(req.method()) && req.url().includes('/api/v1/staff/')) writes.push(`${req.method()} ${req.url()}`)
  })
  await goto(audPage, '/project/projects')
  t.check('审计账号可进入项目交付列表（具备 API-04-059/077 三位只读权限点）', new URL(audPage.url()).pathname === '/project/projects')
  t.check('审计账号「按合同立项」按钮禁用并紧邻展示原因', (await audPage.locator('[data-test="p4-open-create"]').isDisabled()) && (await audPage.locator('[data-test="p4-create-disabled-reason"]').innerText()).includes('API-04-001'))
  t.check('只读期间零写请求', writes.length === 0, writes.join('; '))

  const audMe = await api(aud, 'GET', '/api/v1/auth/me')
  const mePerms = Array.isArray(audMe.data?.permissions) ? audMe.data.permissions : []
  const meIds = new Set(mePerms.map((p) => String(p.api_id || '')))
  const meCodes = new Set(mePerms.map((p) => String(p.code || '')))
  const missThreeId = []
  const missThreeCode = []
  const missAlias = []
  for (let n = 77; n <= 94; n += 1) {
    if (!meIds.has(`API-04-0${n}`)) missThreeId.push(`API-04-0${n}`)
    if (!meCodes.has(`api.04.0${n}`)) missThreeCode.push(`api.04.0${n}`)
    if (!meIds.has(`API-04-${n}`)) missAlias.push(`API-04-${n}`)
  }
  t.check('后端 /auth/me 已下发三位 API-04-077..094 与 api.04.077..094 权限码', audMe.status === 200 && missThreeId.length === 0 && missThreeCode.length === 0, `missId=${missThreeId.join(',')} missCode=${missThreeCode.join(',')}`)
  t.check('后端过渡兼容两位别名（含 77..94）与三位编号同源下发且均配对三位主键', missAlias.length === 0 && !meIds.has('API-04-999'), `aliasMissing=${missAlias.length}`)
  const nonThreeIds = mePerms
    .map((p) => String(p.api_id || ''))
    .filter((v) => v.startsWith('API-04-') && !/^API-04-\d{3}$/.test(v))
  const unpairedOrMalformed = nonThreeIds.filter((v) => {
    const m = /^API-04-(\d{1,2})$/.exec(v)
    return !m || !meIds.has(`API-04-${m[1].padStart(3, '0')}`)
  })
  t.check('/auth/me 所有三位主键齐备，非三位项仅为已配对三位主键的过渡两位别名（无畸形/孤立编码）', unpairedOrMalformed.length === 0, `nonThree=${nonThreeIds.length} bad=${unpairedOrMalformed.join(',')}`)
  const audHtml = await audPage.content()
  const legacyShown = audHtml.match(/API-04-(?:7[7-9]|8\d|9[0-4])(?!\d)/g) || []
  t.check('前端页面渲染权限提示统一三位，不残留 API-04-77..94 文案', legacyShown.length === 0, legacyShown.join(','))
  await aud.close()
})

// ---------------------------------------------------------------------------
// S02 UI-04-01 立项链路、模板启停、资料修改、412 双栏对照/428 刷新重取
// ---------------------------------------------------------------------------
await runScenario('S02', 'UI-04-01 立项链路（按合同立项领取待办/超额阻止）、模板 SM0404-1 启停、脏字段 PATCH、412 双栏对照与 428 刷新', { ui: 'UI-04-01' }, async (t) => {
  const { context: pmUiCtx, page } = await uiLogin(browser, { login: pm.login, password: ENV.adminPassword })
  await goto(page, '/project/projects')
  t.check('菜单出现「项目交付」分组与 8 个页面入口', (await page.locator('aside').innerText()).includes('项目交付') && (await page.locator('aside').innerText()).includes('项目验收与售后移交'))
  t.check('默认已加载项目列表（当前尚无项目）', (await page.locator('[data-test="p4-projects-table"]').count()) === 1)
  await shot(page, '01-ui04-01-projects-empty.png')

  // 模板登记 + 启用/停用
  const tplCode = `TPL-PM-${U().slice(0, 6)}`
  await clickByTest(page, 'p4-open-template')
  const tdlg = await visibleDialog(page)
  await fillByTest(tdlg, 'p4-template-code', tplCode)
  await fillByTest(tdlg, 'p4-template-name', '标准项目交付模板')
  await fillByTest(tdlg, 'p4-template-phases', '启动,实施,验收')
  await fillByTest(tdlg, 'p4-template-duration', '60')
  await fillByTest(tdlg, 'p4-template-tasks', '部署实施\n{"title":"培训交付"}')
  await fillByTest(tdlg, 'p4-template-acceptance', '上线验证通过,客户验收通过')
  await clickByTest(tdlg, 'p4-template-submit')
  await waitDialogsClosed(page)
  await settle(page, 500)
  const tplId = one(`SELECT id FROM pm_template WHERE code='${tplCode}' ORDER BY revision DESC LIMIT 1`)
  t.check('模板已真实落库（初态停用 revision=1）', Boolean(tplId) && one(`SELECT active FROM pm_template WHERE id='${tplId}'`) === 'f')
  await clickByTest(page, `p4-template-action-sm0404-1-a01-${tplId}`)
  await p4Dialog(page, { reason: '模板参数与阶段依赖有效，启用模板' })
  await settle(page, 400)
  t.check('模板启用成功（SM0404-1-A01 active=true）', one(`SELECT active FROM pm_template WHERE id='${tplId}'`) === 't')
  await clickByTest(page, `p4-template-action-sm0404-1-a02-${tplId}`)
  await p4Dialog(page, { reason: '复核影响范围后停用模板' })
  await settle(page, 400)
  t.check('模板停用成功（SM0404-1-A02 active=false）', one(`SELECT active FROM pm_template WHERE id='${tplId}'`) === 'f')

  // 按合同立项 P1
  await createProjectViaUI(page, {
    contractId: K1,
    name: 'P1 官网交付项目',
    managerId: pm.employeeId,
    target: '交付标准版并完成上线验收',
    start: '2026-01-05',
    end: '2026-03-31',
    scopes: [{ lineId: K1_LINE, quantity: '1', scope: '一期交付范围（1 套）' }],
  })
  await waitDialogsClosed(page)
  await page.waitForTimeout(1200)
  K1_P1 = one(`SELECT id FROM pm_project WHERE contract_id='${K1}' AND name='P1 官网交付项目' LIMIT 1`)
  t.check('按合同立项成功并生成项目号（draft）', Boolean(K1_P1) && one(`SELECT status FROM pm_project WHERE id='${K1_P1}'`) === 'draft' && one(`SELECT project_no FROM pm_project WHERE id='${K1_P1}'`) !== '')
  t.check('立项领取项目类履约待办（ct_delivery_job pending→running，owner=项目经理）', one(`SELECT state||'|'||COALESCE(owner_id::text,'') FROM ct_delivery_job WHERE line_id='${K1_LINE}' AND action='project' LIMIT 1`) === `running|${pm.employeeId}`)
  t.check('立项自动创建项目经理成员与范围分配', one(`SELECT COUNT(*) FROM pm_scope WHERE project_id='${K1_P1}'`) === '1' && one(`SELECT COUNT(*) FROM pm_member WHERE project_id='${K1_P1}' AND employee_id='${pm.employeeId}'`) === '1')
  // pm2 项目成员（供后续任务/缺陷复核分离与 UI-04-03/05 访问）
  seedProjectEmployee(K1_P1, pm2.employeeId)
  await page.waitForSelector('[data-test="p4-project-summary"]', { timeout: 8000 })
  t.check('页面项目栏展示项目号/名称/状态/row_version', (await page.locator('[data-test="p4-project-no"]').innerText()).length > 3 && (await page.locator('[data-test="p4-project-status"]').innerText()).includes('立项'))
  await scanForbidden(page, 'UI-04-01 立项后页面', t)
  await shot(page, '02-ui04-01-project-created.png')

  // 超额分配阻止
  await createProjectViaUI(page, {
    contractId: K1,
    name: '超额项目',
    managerId: pm.employeeId,
    target: '超额分配负向',
    start: '2026-01-05',
    end: '2026-02-28',
    scopes: [{ lineId: K1_LINE, quantity: '2', scope: '超出剩余数量' }],
  })
  const overErr = page.locator('[data-test="p4-new-error"]')
  await overErr.waitFor({ state: 'visible', timeout: 8000 })
  t.check('超额分配被真实后端拒绝 409 04_001_SCOPE_BALANCE 并在弹窗展示', (await overErr.innerText()).includes('04_001_SCOPE_BALANCE'))
  await shot(page, '03-ui04-01-over-balance.png')
  await closeDialog(page)
  t.check('超额项目未落库', one(`SELECT COUNT(*) FROM pm_project WHERE name='超额项目'`) === '0')

  // 脏字段 PATCH：仅改名称
  await gotoProject(page, '/project/projects', K1_P1)
  const rvBefore = rv('pm_project', K1_P1)
  await setInput(page, 'p4-patch-name', 'P1 官网交付项目（改名）')
  await clickByTest(page, 'p4-patch-save')
  await settle(page, 700)
  t.check('PATCH 项目基础资料成功（仅脏字段，行版本递增）', one(`SELECT name FROM pm_project WHERE id='${K1_P1}'`) === 'P1 官网交付项目（改名）' && rv('pm_project', K1_P1) === rvBefore + 1)

  // 412 双栏对照：服务端版本已变化（人为递增 row_version，模拟并发修改）
  await setInput(page, 'p4-patch-name', 'P1 412 重提后名称')
  sql(`UPDATE pm_project SET row_version = row_version + 3 WHERE id='${K1_P1}'`)
  await clickByTest(page, 'p4-patch-save')
  await page.locator('[data-test="version-conflict-card"]').waitFor({ state: 'visible', timeout: 10000 })
  const conflictText = await page.locator('[data-test="version-conflict-card"]').innerText()
  t.check('412 展示双栏对照卡（本次基准 vs 服务端最新 v）', conflictText.includes('412') && conflictText.includes('版本号 row_version'))
  await shot(page, '04-ui04-01-412-conflict.png')
  await clickByTest(page, 'conflict-confirm-retry')
  await page.locator('[data-test="version-conflict-card"]').waitFor({ state: 'hidden', timeout: 10000 }).catch(() => {})
  await settle(page, 800)
  t.check('确认后按服务端最新版本重新提交成功（412 不盲覆盖）', one(`SELECT name FROM pm_project WHERE id='${K1_P1}'`) === 'P1 412 重提后名称')
  await page.locator('[data-test="version-conflict-card"]').waitFor({ state: 'hidden', timeout: 8000 }).catch(() => {})

  // 428 刷新重取：路由层仅剥离一次 If-Match（触发真实后端 428）
  let stripped = false
  await page.route('**/api/v1/staff/records/pm-project/*', async (route) => {
    const req = route.request()
    if (!stripped && req.method() === 'PATCH') {
      stripped = true
      const h = { ...req.headers() }
      delete h['if-match']
      await route.continue({ headers: h })
    } else {
      await route.continue()
    }
  })
  await setInput(page, 'p4-patch-name', 'P1 428 刷新重取后名称')
  await clickByTest(page, 'p4-patch-save')
  await page.locator('[data-test="version-refresh-card"]').waitFor({ state: 'visible', timeout: 10000 })
  t.check('428 展示刷新重取卡片且未执行变更', (await page.locator('[data-test="version-refresh-card"]').innerText()).includes('428') && one(`SELECT name FROM pm_project WHERE id='${K1_P1}'`) === 'P1 412 重提后名称')
  await shot(page, '05-ui04-01-428-refresh.png')
  await clickByTest(page, 'version-refresh-retry')
  await settle(page, 1200)
  await page.unroute('**/api/v1/staff/records/pm-project/*')
  t.check('428 点击刷新重取后重新提交成功', one(`SELECT name FROM pm_project WHERE id='${K1_P1}'`) === 'P1 428 刷新重取后名称')

  // 服务端 428/412 直调语义
  const noIf = await api(pmApiCtx, 'PATCH', `/api/v1/staff/records/pm-project/${K1_P1}`, { body: { name: '无 If-Match' }, noIfMatch: true })
  t.check('直调 PATCH 缺 If-Match → 428 VERSION_REQUIRED', noIf.status === 428 && noIf.json?.code === 'VERSION_REQUIRED', `HTTP ${noIf.status}`)
  const stale = await api(pmApiCtx, 'PATCH', `/api/v1/staff/records/pm-project/${K1_P1}`, { body: { name: '旧版' }, version: 999 })
  t.check('直调 PATCH 旧 If-Match → 412 STALE_VERSION', stale.status === 412 && stale.json?.code === 'STALE_VERSION', `HTTP ${stale.status}`)

  // 创建 P2（同合同剩余标的 1 套），供 CT-06 多项目共用节点验证
  const p2Created = await apiOrThrow(pmApiCtx, 'POST', '/api/v1/staff/projects', {
    body: { contract_id: K1, name: 'P2 二期交付项目', manager_id: pm.employeeId, target: '二期交付', plan_start: '2026-01-05', plan_end: '2026-03-31', scopes: [{ line_id: K1_LINE, quantity: '1', scope: '二期范围' }], early_approval_id: null },
  })
  K1_P2 = p2Created.project_id
  t.check('P2 按合同剩余数量立项成功（累计分配=2 不超合同数量）', Boolean(K1_P2) && one(`SELECT COALESCE(SUM(quantity),0)::text FROM pm_scope WHERE project_id IN ('${K1_P1}','${K1_P2}') AND released_at IS NULL`) === '2.000000')

  await pmUiCtx.close()
})

// ---------------------------------------------------------------------------
// S03 隔离与字段策略：范围外隐藏、审计只读、掩码禁回填、客户未披露无权查看/跨企业
// ---------------------------------------------------------------------------
await runScenario('S03', '隔离与字段策略：范围外项目 404 不泄露、掩码禁回填 0 PATCH、客户未披露/跨企业如实说明无权查看', { ui: 'UI-04-01' }, async (t) => {
  const p1Name = one(`SELECT name FROM pm_project WHERE id='${K1_P1}'`)

  // 范围外项目服务人员（project_service，但非项目经理/成员/合同协作人）
  const outCtx = await realmContext(browser, { realm: 'staff', login: outsider.login })
  const outPage = await outCtx.newPage()
  await outPage.goto(`${ENV.uiBase}/project/projects?project_id=${K1_P1}`, { waitUntil: 'networkidle' })
  await outPage.waitForTimeout(900)
  const outHtml = await outPage.content()
  t.check('范围外项目详情 404 隐藏（列表无 P1，不泄露项目名称）', !outHtml.includes(p1Name) && (await outPage.locator(`[data-test="p4-open-${K1_P1}"]`).count()) === 0)
  const outDetail = await api(outCtx, 'GET', `/api/v1/staff/records/pm-project/${K1_P1}`)
  t.check('直调详情返回 404 04_077_HIDDEN', outDetail.status === 404 && String(outDetail.json?.code || '').includes('HIDDEN'), `HTTP ${outDetail.status} ${outDetail.json?.code}`)
  const outList = await api(outCtx, 'GET', '/api/v1/staff/records/pm-project?limit=50')
  t.check('范围外列表不含 P1/P2', !JSON.stringify(outList.json?.data?.items || []).includes(K1_P1))
  await outCtx.close()

  // 字段策略：项目名称 masked → UI 渲染掩码、禁回填、0 PATCH
  const fCtx = await realmContext(browser, { realm: 'staff', login: fieldtest.login })
  const fPage = await fCtx.newPage()
  const patchCalls = []
  fPage.on('request', (req) => {
    if (req.method() === 'PATCH' && req.url().includes('/api/v1/staff/records/pm-project/')) patchCalls.push(req.url())
  })
  await gotoProject(fPage, '/project/projects', K1_P1)
  const maskedName = await fPage.locator('[data-test="p4-project-name"]').innerText()
  const patchDisabled = await fPage.locator('[data-test="p4-patch-save"]').isDisabled()
  const patchReason = await fPage.locator('[data-test="p4-patch-locked"]').innerText()
  t.check('字段策略 masked：页面项目名称按后端掩码渲染（含 * 且不泄露明文）', maskedName.includes('*') && !maskedName.includes('P1 428'), maskedName)
  t.check('掩码字段禁止回填：输入框为掩码值且保存禁用并说明原因', patchDisabled && patchReason.includes('掩码') && (await fPage.locator('[data-test="p4-patch-name"]').inputValue()).includes('*'))
  t.check('掩码场景 0 次 PATCH 请求且 DB 明文未变', patchCalls.length === 0 && one(`SELECT name FROM pm_project WHERE id='${K1_P1}'`) === p1Name)
  await fCtx.close()

  // 客户未披露：buyer2（同企业非项目成员）与 buyerOther（另一企业）→ 如实说明无权查看
  for (const [label, m] of [
    ['同企业非项目成员 buyer2', buyer2],
    ['另一企业成员 buyerOther', buyerOther],
  ]) {
    const c = await realmContext(browser, { realm: 'customer', login: m.login })
    const cp = await c.newPage()
    await cp.goto(`${ENV.webBase}/portal/projects/${K1_P1}`, { waitUntil: 'networkidle' })
    await cp.waitForTimeout(400)
    const errLoc = cp.locator('[data-test="portal-project-detail-error"]')
    const errVisible = await errLoc.isVisible().catch(() => false)
    const errText = errVisible ? await errLoc.innerText() : ''
    const html = await cp.content()
    t.check(`${label} 未披露项目详情如实提示无权查看且不泄露项目名/交付物`, errVisible && errText.includes('项目不可查') && !html.includes(p1Name), errText.slice(0, 120))
    const listRes = await c.request.get(`${ENV.webBase}/api/portal/projects?limit=20`)
    const listText = await listRes.text()
    t.check(`${label} 项目列表不含 P1（按企业/成员披露隔离）`, listRes.status() === 200 && !listText.includes(p1Name))
    const detailRes = await c.request.get(`${ENV.webBase}/api/portal/projects/${K1_P1}`)
    t.check(`${label} BFF 详情透传 422 04_013_PROJECT`, detailRes.status() === 422 && (await detailRes.text()).includes('04_013_PROJECT'), `HTTP ${detailRes.status()}`)
    await c.close()
  }

  // 三位权限点目录下的菜单裁剪、路由守卫与详情读取门禁：仅列表权限（059）不得误放详情（077），有三位 077 不得误禁。
  const listOnlyRoleId = seedRole('staff', 'b3p_list_only_s2', 'S2复验仅项目列表权限')
  addRule(listOnlyRoleId, 'pm_project', 'list')
  const listOnly = seedStaff('listonly_s2', 'b3p_unassigned_role')
  sql(`INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by) VALUES ('${listOnly.accountId}', '${listOnlyRoleId}', now(), '${adminAccountId}')`)
  fixture('listonly_s2 仅绑定自定义角色（仅 pm_project list 即 API-04-059），不含 API-04-077 或两位别名')

  const loUi = await uiLogin(browser, { login: listOnly.login, password: ENV.adminPassword })
  const loDetailReqs = []
  loUi.page.on('request', (req) => {
    if (req.method() === 'GET' && req.url().includes(`/api/v1/staff/records/pm-project/${K1_P1}`)) loDetailReqs.push(req.url())
  })
  await loUi.page.goto(`${ENV.uiBase}/project/projects?project_id=${K1_P1}`, { waitUntil: 'networkidle' })
  await loUi.page.waitForSelector('[data-test="p4-project-summary"]', { timeout: 12000 })
  await settle(loUi.page, 600)
  const loMe = await api(loUi.context, 'GET', '/api/v1/auth/me')
  const loIds = (loMe.data?.permissions || []).map((p) => String(p.api_id || ''))
  t.check('仅列表权限账号 /auth/me 含三位 059 且不含 077 或两位别名 77', loIds.includes('API-04-059') && !loIds.includes('API-04-077') && !loIds.includes('API-04-77'), loIds.filter((x) => x.startsWith('API-04-0')).slice(0, 8).join(','))
  t.check('菜单裁剪：保留 UI-04-01 入口、隐藏需 073 的 UI-04-08 入口', (await loUi.page.locator('a.menu-item[title*="UI-04-01"]').count()) === 1 && (await loUi.page.locator('a.menu-item[title*="UI-04-08"]').count()) === 0)
  const loBarText = await loUi.page.locator('[data-test="p4-project-summary"]').innerText()
  t.check('详情按钮/数据门禁不误禁列表：展示列表投影且明确提示需三位 API-04-077', loBarText.includes('仅列表投影，详情读取需 API-04-077') && !/API-04-(?:7[7-9]|8\d|9[0-4])(?!\d)/.test(loBarText), loBarText.slice(0, 160))
  t.check('无 077 时零项目详情 GET 请求（不误放详情读取）', loDetailReqs.length === 0, loDetailReqs.join(','))
  await shot(loUi.page, '90-s2-list-only-menu-projection.png')
  await loUi.page.goto(`${ENV.uiBase}/project/acceptances`, { waitUntil: 'networkidle' })
  await settle(loUi.page, 500)
  t.check('路由守卫：缺三位 073 权限直访 /project/acceptances 被重定向 /403', new URL(loUi.page.url()).pathname === '/403', loUi.page.url())
  await shot(loUi.page, '91-s2-list-only-route-403.png')
  await loUi.context.close()

  const ctrlUi = await uiLogin(browser, { login: pm.login, password: ENV.adminPassword })
  const ctrlDetailReqs = []
  ctrlUi.page.on('request', (req) => {
    if (req.method() === 'GET' && req.url().includes(`/api/v1/staff/records/pm-project/${K1_P1}`)) ctrlDetailReqs.push(req.url())
  })
  await ctrlUi.page.goto(`${ENV.uiBase}/project/projects?project_id=${K1_P1}`, { waitUntil: 'networkidle' })
  await ctrlUi.page.waitForSelector('[data-test="p4-project-summary"]', { timeout: 12000 })
  await settle(ctrlUi.page, 500)
  const ctrlBarText = await ctrlUi.page.locator('[data-test="p4-project-summary"]').innerText()
  t.check('三位 077 权限账号菜单与详情不误禁：UI-04-08 可见、详情真实读取且不提示仅列表投影', (await ctrlUi.page.locator('a.menu-item[title*="UI-04-08"]').count()) === 1 && ctrlDetailReqs.length >= 1 && !ctrlBarText.includes('仅列表投影'), `detailReqs=${ctrlDetailReqs.length}`)
  await ctrlUi.context.close()

  // 受限客户成员门户分页：前 23 条无 progress 披露不得提前截断后续可见项；游标失效与站点准入撤销按真实错误码展示。
  const pgCustomer1 = seedCustomer('PG1', '合成受限分页客户一有限公司')
  const pager1 = seedMember('pgpager1', pgCustomer1)
  const pgVisNames = ['受限分页可见甲', '受限分页可见乙']
  const pgHidNames = []
  for (let i = 0; i < 25; i += 1) {
    const hidden = i < 23
    const pid = U()
    const pname = hidden ? `受限分页隐藏-${String(i + 1).padStart(2, '0')}` : pgVisNames[i - 23]
    if (hidden) pgHidNames.push(pname)
    const tsExpr = `('2026-03-01T12:00:00Z'::timestamptz - interval '${i} minutes')`
    const scopes = hidden ? '["acceptance"]' : '["progress"]'
    sql(`INSERT INTO pm_project (id, project_no, name, contract_id, customer_id, manager_id, target, plan_start, plan_end, status, created_at, updated_at)
         VALUES ('${pid}','PM-PG1-${String(i + 1).padStart(3, '0')}','${pname}','${K1}','${pgCustomer1}','${pm.employeeId}','分页目标','2026-01-05','2026-03-31','running',${tsExpr},${tsExpr})`)
    sql(`INSERT INTO pm_member (project_id, member_id, role, rights, starts_at, created_at, updated_at)
         VALUES ('${pid}','${pager1.memberId}','client','{"scopes":${scopes}}'::jsonb,now(),now(),now())`)
  }
  fixture('受限分页 SQL 夹具：客户 PG1 下 23 条仅 acceptance 披露（较新）+ 2 条 progress 披露（较旧），成员仅披露 2 条')

  const pg1Ctx = await realmContext(browser, { realm: 'customer', login: pager1.login })
  const pgP1 = await api(pg1Ctx, 'GET', '/api/v1/portal/projects?limit=1')
  const pgItems1 = Array.isArray(pgP1.data?.items) ? pgP1.data.items : []
  t.check('受限账号 API 分页第 1 页跳过 23 条不可见项返回第 1 个可见项且 has_more=true', pgP1.status === 200 && pgItems1.length === 1 && pgItems1[0].name === pgVisNames[0] && pgP1.page?.has_more === true && Boolean(pgP1.page?.next_cursor), `HTTP ${pgP1.status} items=${pgItems1.length} ${JSON.stringify(pgP1.page || {})}`)
  const pgCursor = encodeURIComponent(String(pgP1.page?.next_cursor || ''))
  const pgP2 = await api(pg1Ctx, 'GET', `/api/v1/portal/projects?limit=1&cursor=${pgCursor}`)
  const pgItems2 = Array.isArray(pgP2.data?.items) ? pgP2.data.items : []
  t.check('受限账号 API 分页第 2 页沿真实游标返回第 2 个可见项且 has_more=false', pgP2.status === 200 && pgItems2.length === 1 && pgItems2[0].name === pgVisNames[1] && pgP2.page?.has_more === false, `HTTP ${pgP2.status} items=${pgItems2.length} ${JSON.stringify(pgP2.page || {})}`)

  const pgPage1 = await pg1Ctx.newPage()
  await pgPage1.goto(`${ENV.webBase}/portal/projects`, { waitUntil: 'networkidle' })
  await pgPage1.locator('[data-test="portal-project-item"]').first().waitFor({ state: 'visible', timeout: 10000 })
  await settle(pgPage1, 500)
  const pgCardTexts = await pgPage1.locator('[data-test="portal-project-item"]').allInnerTexts()
  const pgJoined = pgCardTexts.join('\n')
  t.check('受限账号门户 UI 分页展示全部 2 条可见项、不含 23 条隐藏项且无需再点加载更多', pgCardTexts.length === 2 && pgVisNames.every((n) => pgJoined.includes(n)) && pgHidNames.every((n) => !pgJoined.includes(n)) && (await pgPage1.locator('[data-test="portal-project-more"]').count()) === 0 && !(await pgPage1.locator('[data-test="portal-project-error"]').isVisible().catch(() => false)), `cards=${pgCardTexts.length}`)
  await shot(pgPage1, '92-s2-restricted-portal-pagination.png')
  await pg1Ctx.close()

  const pgCustomer2 = seedCustomer('PG2', '合成受限分页客户二有限公司')
  const pager2 = seedMember('pgpager2', pgCustomer2)
  for (let i = 0; i < 25; i += 1) {
    const pid = U()
    const tsExpr = `('2026-03-02T12:00:00Z'::timestamptz - interval '${i} minutes')`
    sql(`INSERT INTO pm_project (id, project_no, name, contract_id, customer_id, manager_id, target, plan_start, plan_end, status, created_at, updated_at)
         VALUES ('${pid}','PM-PG2-${String(i + 1).padStart(3, '0')}','分页游标可见-${String(i + 1).padStart(2, '0')}','${K1}','${pgCustomer2}','${pm.employeeId}','分页目标','2026-01-05','2026-03-31','running',${tsExpr},${tsExpr})`)
    sql(`INSERT INTO pm_member (project_id, member_id, role, rights, starts_at, created_at, updated_at)
         VALUES ('${pid}','${pager2.memberId}','client','{"scopes":["progress"]}'::jsonb,now(),now(),now())`)
  }
  fixture('受限游标 UI 夹具：客户 PG2 下 25 条 progress 可见项目（分页游标可见-01..25）')
  const pg2Ctx = await realmContext(browser, { realm: 'customer', login: pager2.login })
  const pgPage2 = await pg2Ctx.newPage()
  await pgPage2.goto(`${ENV.webBase}/portal/projects`, { waitUntil: 'networkidle' })
  await pgPage2.waitForFunction(() => document.querySelectorAll('[data-test="portal-project-item"]').length === 20, null, { timeout: 10000 })
  t.check('25 条可见项目首页返回 20 条且展示「加载更多」', (await pgPage2.locator('[data-test="portal-project-item"]').count()) === 20 && (await pgPage2.locator('[data-test="portal-project-more"]').isVisible()))

  // 不模拟响应：仅将「加载更多」请求的 cursor 参数替换为非法值，请求真实 Nuxt BFF 与真实 hope-api 返回 400 04_012_CURSOR。
  let corruptCursorOnce = true
  await pgPage2.route('**/api/portal/projects*', async (route) => {
    const u = new URL(route.request().url())
    if (corruptCursorOnce && u.searchParams.get('cursor')) {
      corruptCursorOnce = false
      u.searchParams.set('cursor', 'invalid-cursor-for-s2-code-check')
      await route.continue({ url: u.toString() })
      return
    }
    await route.continue()
  })
  await clickByTest(pgPage2, 'portal-project-more')
  const pgErr = pgPage2.locator('[data-test="portal-project-error"]')
  await pgErr.waitFor({ state: 'visible', timeout: 10000 })
  const pgErrText = await pgErr.innerText()
  t.check('门户「加载更多」游标失效界面展示真实 400 04_012_CURSOR（非模拟响应）', !corruptCursorOnce && pgErrText.includes('400') && pgErrText.includes('04_012_CURSOR'), pgErrText)
  t.check('游标失效按分页追加语义保留已加载 20 条并重置游标状态（不整页清空）', (await pgPage2.locator('[data-test="portal-project-item"]').count()) === 20 && (await pgPage2.locator('[data-test="portal-project-more"]').count()) === 0)
  await shot(pgPage2, '93-s2-portal-cursor-real-code.png')
  await pgPage2.unroute('**/api/portal/projects*')

  sql(`UPDATE iam_binding b SET starts_at = now() - interval '2 minutes', ends_at = now() - interval '1 minute' FROM iam_member m WHERE b.member_id = m.id AND b.ends_at IS NULL AND m.id = '${pager2.memberId}'`)
  fixture('受限门户权限 SQL 夹具：将 pager2 的 customer_member 角色绑定有效期窗口整体移至过去（满足 starts_at<ends_at）以触发真实 403 FORBIDDEN')
  await pgPage2.reload({ waitUntil: 'networkidle' })
  await pgPage2.locator('[data-test="portal-project-error"]').first().waitFor({ state: 'visible', timeout: 10000 })
  const pgAccessText = await pgPage2.locator('[data-test="portal-project-error"]').first().innerText()
  t.check('门户权限绑定失效后受限账号界面展示真实 403 FORBIDDEN 且不展示项目数据', pgAccessText.includes('403') && pgAccessText.includes('FORBIDDEN') && (await pgPage2.locator('[data-test="portal-project-item"]').count()) === 0, pgAccessText)
  await shot(pgPage2, '94-s2-portal-forbidden-real-code.png')
  await pg2Ctx.close()
})

// ---------------------------------------------------------------------------
// S04 UI-04-02 里程碑/权重/计划/开工与 CT-05 提前开工事实
// ---------------------------------------------------------------------------
await runScenario('S04', 'UI-04-02 里程碑权重校验、确认凭据；SM0401-1 编制计划/开工；CT-05 提前开工审批一次性消费与首款事实', { ui: 'UI-04-02/01' }, async (t) => {
  const { context: pmUiCtx, page } = await uiLogin(browser, { login: pm.login, password: ENV.adminPassword })
  await gotoProject(page, '/project/milestones', K1_P1)

  // 设定里程碑 M1（0.6）与 M2（0.4），权重超限 M3（0.1）负向
  async function addMilestone(code, title, weight) {
    await clickByTest(page, 'p4-open-milestone')
    const dlg = await visibleDialog(page)
    await fillByTest(dlg, 'p4-ms-code', code)
    await fillByTest(dlg, 'p4-ms-title', title)
    await fillByTest(dlg, 'p4-ms-owner', pm.employeeId)
    await fillByTest(dlg, 'p4-ms-due', '2026-02-01')
    await fillByTest(dlg, 'p4-ms-weight', weight)
    await fillByTest(dlg, 'p4-ms-criteria', '上线验证通过')
    await clickByTest(dlg, 'p4-ms-submit')
    return dlg
  }
  await addMilestone('M1', '上线准备', '0.6')
  await waitDialogsClosed(page)
  await settle(page, 500)
  await addMilestone('M2', '最终验收', '0.4')
  await waitDialogsClosed(page)
  await settle(page, 500)
  t.check('M1/M2 里程碑已落库（权重合计 1）', one(`SELECT COUNT(*) FROM pm_milestone WHERE project_id='${K1_P1}'`) === '2' && one(`SELECT SUM(weight)::text FROM pm_milestone WHERE project_id='${K1_P1}'`) === '1.00000000')

  await addMilestone('M3', '超额节点', '0.1')
  const overweight = page.locator('[data-test="p4-milestone-create-error"]')
  await overweight.waitFor({ state: 'visible', timeout: 8000 })
  t.check('权重超限被真实后端拒绝 422 04_002_WEIGHT 并展示', (await overweight.innerText()).includes('04_002_WEIGHT'))
  await closeDialog(page)
  t.check('超限节点未落库', one(`SELECT COUNT(*) FROM pm_milestone WHERE project_id='${K1_P1}'`) === '2')

  // 确认 M1：缺凭据禁用 → 填凭据+结论 → 达成（写 delivery_node 事实）
  const m1 = one(`SELECT id FROM pm_milestone WHERE project_id='${K1_P1}' AND code='M1'`)
  await clickByTest(page, `p4-milestone-action-sm0405-1-a01-${m1}`)
  const m1dlg = await visibleDialog(page)
  t.check('里程碑确认缺凭据时提交禁用并紧邻说明原因', (await m1dlg.locator('[data-test="p4-confirm-submit"]').isDisabled()) && (await m1dlg.locator('[data-test="p4-confirm-disabled-reason"]').innerText()).includes('凭据'))
  const m1err = await p4Dialog(page, { reason: '核验凭据后确认节点达成', evidence: files.check, conclusion: '上线准备完成，凭据核对一致' })
  t.check('里程碑确认成功（SM0405-1-A01 reached，写入 proof_id/confirmed_at）', m1err === '' && one(`SELECT result FROM pm_milestone WHERE id='${m1}'`) === 'reached' && one(`SELECT proof_id FROM pm_milestone WHERE id='${m1}'`) === files.check)
  await settle(page, 500)
  t.check('页面加权进度更新为 60%', (await page.locator('[data-test="p4-milestone-progress"]').innerText()).includes('60%'))
  t.check('里程碑确认写入交付节点事实（delivery_node pm_node:milestone:*:reached）', one(`SELECT COUNT(*) FROM ct_event WHERE event_key='pm_node:milestone:${m1}:reached' AND kind='delivery_node'`) === '1')
  await shot(page, '06-ui04-02-milestones.png')

  // 编制计划 → 开工（CT-05 事实）
  await gotoProject(page, '/project/projects', K1_P1)
  await clickByTest(page, 'p4-project-action-sm0401-1-a01')
  await p4Dialog(page, { reason: '范围不重复，编制项目计划生成节点' })
  await settle(page, 500)
  t.check('编制计划成功（SM0401-1-A01 draft→planned）', one(`SELECT status FROM pm_project WHERE id='${K1_P1}'`) === 'planned')
  await clickByTest(page, 'p4-project-action-sm0401-1-a02')
  await p4Dialog(page, { reason: '权重合计 100% 且合同已生效，开工并锁定基线' })
  await settle(page, 700)
  t.check('开工成功（SM0401-1-A02 planned→running，started_at 落库）', one(`SELECT status FROM pm_project WHERE id='${K1_P1}'`) === 'running' && one(`SELECT started_at IS NOT NULL FROM pm_project WHERE id='${K1_P1}'`) === 't')
  const ct05 = JSON.parse(one(`SELECT changes::text FROM pm_event WHERE project_id='${K1_P1}' AND kind='project_status_changed' AND changes->>'action_code'='SM0401-1-A02' ORDER BY created_at DESC LIMIT 1`))
  t.check('CT-05 开工事实落库（合同已生效/权重合计=1/首款口径仅写事实，不建 fin_*）', ct05.facts.contract_legal_state === 'active' && ['1', '1.00000000'].includes(String(ct05.facts.weight_sum)) && ct05.facts.first_payment_required === false && one(`SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name LIKE 'fin\\_%'`) === '0')

  // CT-05 提前开工：未生效合同 K2 无批准 → 拒绝；带批准 → 立项成功并一次性消费
  await clickByTest(page, 'p4-open-create')
  const dlg0 = await visibleDialog(page)
  await fillByTest(dlg0, 'p4-new-contract', K2)
  await fillByTest(dlg0, 'p4-new-name', 'K2 无批准项目')
  await fillByTest(dlg0, 'p4-new-manager', pm.employeeId)
  await fillByTest(dlg0, 'p4-new-target', '无提前开工批准负向')
  await fillByTest(dlg0, 'p4-new-start', '2026-01-05')
  await fillByTest(dlg0, 'p4-new-end', '2026-02-10')
  await fillByTest(dlg0, 'p4-new-scope-line-0', K2_LINE)
  await fillByTest(dlg0, 'p4-new-scope-qty-0', '1')
  await fillByTest(dlg0, 'p4-new-scope-text-0', '提前实施范围')
  await clickByTest(dlg0, 'p4-new-submit')
  const noEarlyErr = page.locator('[data-test="p4-new-error"]')
  await noEarlyErr.waitFor({ state: 'visible', timeout: 8000 })
  t.check('未生效合同无提前开工批准立项被拒 409 04_001_START', (await noEarlyErr.innerText()).includes('04_001_START'))
  await closeDialog(page)
  await settle(page, 300)

  await createProjectViaUI(page, {
    contractId: K2,
    name: 'K2 提前开工项目',
    managerId: pm.employeeId,
    target: '按已批准例外提前实施',
    start: '2026-01-05',
    end: '2026-02-10',
    scopes: [{ lineId: K2_LINE, quantity: '1', scope: '提前实施范围' }],
    early: earlyApproval,
  })
  await waitDialogsClosed(page)
  await page.waitForTimeout(1200)
  const k2p = one(`SELECT id FROM pm_project WHERE contract_id='${K2}' AND name='K2 提前开工项目' LIMIT 1`)
  t.check('提前开工批准一次性消费并立项成功（early_limit 落库）', Boolean(k2p) && one(`SELECT early_approval_id FROM pm_project WHERE id='${k2p}'`) === earlyApproval && JSON.parse(one(`SELECT early_limit::text FROM pm_project WHERE id='${k2p}'`)).hours_limit === 40 && one(`SELECT consumed_by FROM wf_instance WHERE id='${earlyApproval}'`) === pm.accountId)
  await page.waitForSelector('[data-test="p4-project-summary"]', { timeout: 8000 })
  t.check('页面项目栏展示提前开工批准编号', (await page.locator('[data-test="p4-project-early"]').innerText()).includes(earlyApproval))
  // 审批复用拒绝
  const reuse = await api(pmApiCtx, 'POST', '/api/v1/staff/projects', {
    body: { contract_id: K2, name: 'K2 复用批准项目', manager_id: pm.employeeId, target: 'x', plan_start: '2026-01-05', plan_end: '2026-02-10', scopes: [{ line_id: K2_LINE, quantity: '1', scope: 'x' }], early_approval_id: earlyApproval },
  })
  t.check('复用已消费提前开工批准被拒 422 04_001_START', reuse.status === 422 && reuse.json?.code === '04_001_START', `HTTP ${reuse.status} ${reuse.json?.code}`)

  // K2 提前开工：里程碑权重 1 → 计划 → 开工；CT-05 事实（合同 pending、首款要求 true、不确认成交）
  await gotoProject(page, '/project/milestones', k2p)
  await addMilestone('ME1', '提前实施节点', '1')
  await waitDialogsClosed(page)
  await settle(page, 500)
  await gotoProject(page, '/project/projects', k2p)
  await clickByTest(page, 'p4-project-action-sm0401-1-a01')
  await p4Dialog(page, { reason: '范围不重复，编制计划' })
  await settle(page, 500)
  await clickByTest(page, 'p4-project-action-sm0401-1-a02')
  await p4Dialog(page, { reason: '按已批准例外提前开工，记录 CT-05 事实' })
  await settle(page, 700)
  const earlyFact = JSON.parse(one(`SELECT changes::text FROM pm_event WHERE project_id='${k2p}' AND kind='project_status_changed' AND changes->>'action_code'='SM0401-1-A02' ORDER BY created_at DESC LIMIT 1`))
  t.check('CT-05 提前开工事实：合同 pending + 例外批准 + 首款要求 true（不建应收/不确认成交）', one(`SELECT status FROM pm_project WHERE id='${k2p}'`) === 'running' && earlyFact.facts.contract_legal_state === 'pending' && earlyFact.facts.early_approval_id === earlyApproval && earlyFact.facts.first_payment_required === true && one(`SELECT legal_state FROM ct_contract WHERE id='${K2}'`) === 'pending')
  await scanForbidden(page, 'UI-04-01 CT-05 页面', t)
  await shot(page, '07-ui04-01-ct05-early-start.png')
  await pmUiCtx.close()
})

// ---------------------------------------------------------------------------
// S05 UI-04-03/04/05 需求任务、工时、风险缺陷
// ---------------------------------------------------------------------------
await runScenario('S05', 'UI-04-03 需求核准审批/转变更/拒绝、任务依赖与自验拦截；UI-04-04 工时登记与错误；UI-04-05 风险派生与缺陷证据/复测分离', { ui: 'UI-04-03/04/05' }, async (t) => {
  const { context: pmUiCtx, page } = await uiLogin(browser, { login: pm.login, password: ENV.adminPassword })
  await gotoProject(page, '/project/tasks', K1_P1)

  // 登记需求 R1 并走审批核准（缺审批禁用 → 补审批 → 自动拆任务）
  await clickByTest(page, 'p4-open-requirement')
  let dlg = await visibleDialog(page)
  await fillByTest(dlg, 'p4-req-title', '支持多语言')
  await fillByTest(dlg, 'p4-req-detail', '门户支持中英文切换并保存偏好')
  await fillByTest(dlg, 'p4-req-criteria', '界面可切换,偏好持久化')
  await fillByTest(dlg, 'p4-req-priority', '1')
  await clickByTest(dlg, 'p4-req-submit')
  await waitDialogsClosed(page)
  await settle(page, 500)
  const r1 = one(`SELECT id FROM pm_requirement WHERE project_id='${K1_P1}' AND title='支持多语言'`)
  t.check('登记需求成功（state=pending，code 递增）', Boolean(r1) && one(`SELECT state FROM pm_requirement WHERE id='${r1}'`) === 'pending')
  await clickByTest(page, `p4-req-action-sm0406-1-a01-${r1}`)
  const rdlg = await visibleDialog(page)
  t.check('需求核准缺审批单时提交禁用并说明（不伪造审批）', (await rdlg.locator('[data-test="p4-confirm-submit"]').isDisabled()) && (await rdlg.locator('[data-test="p4-confirm-disabled-reason"]').innerText()).includes('审批'))
  const rAppr = seedApproval('pm_requirement', r1, 'sm0406-1-a01', rv('pm_requirement', r1), pm.accountId, adminAccountId)
  await p4Dialog(page, { reason: '需求在合同范围内，核准并自动拆解初始任务', approval: rAppr })
  await settle(page, 600)
  t.check('需求核准成功（SM0406-1-A01 included）并自动拆解初始任务', one(`SELECT state FROM pm_requirement WHERE id='${r1}'`) === 'included' && one(`SELECT COUNT(*) FROM pm_task WHERE requirement_id='${r1}'`) === '1')

  // 需求 R2 转变更 → 生成变更草稿（后续 UI-04-06 驳回）
  await clickByTest(page, 'p4-open-requirement')
  dlg = await visibleDialog(page)
  await fillByTest(dlg, 'p4-req-title', '新增报表导出')
  await fillByTest(dlg, 'p4-req-detail', '超出当前合同范围')
  await fillByTest(dlg, 'p4-req-criteria', '导出可用')
  await fillByTest(dlg, 'p4-req-priority', '2')
  await clickByTest(dlg, 'p4-req-submit')
  await waitDialogsClosed(page)
  await settle(page, 500)
  const r2 = one(`SELECT id FROM pm_requirement WHERE project_id='${K1_P1}' AND title='新增报表导出'`)
  await clickByTest(page, `p4-req-action-sm0406-1-a02-${r2}`)
  await p4Dialog(page, { reason: '超出当前合同范围，转为项目变更草稿' })
  await settle(page, 600)
  t.check('需求转变更成功（SM0406-1-A02 change）并自动创建项目变更草稿', one(`SELECT state FROM pm_requirement WHERE id='${r2}'`) === 'change' && one(`SELECT COUNT(*) FROM pm_change WHERE requirement_id='${r2}' AND status='draft'`) === '1')
  const chDraft = one(`SELECT id FROM pm_change WHERE requirement_id='${r2}' ORDER BY created_at DESC LIMIT 1`)
  // R3 拒绝
  await clickByTest(page, 'p4-open-requirement')
  dlg = await visibleDialog(page)
  await fillByTest(dlg, 'p4-req-title', '索赔与法务上门')
  await fillByTest(dlg, 'p4-req-detail', '不属本项目范围')
  await fillByTest(dlg, 'p4-req-criteria', '无')
  await fillByTest(dlg, 'p4-req-priority', '3')
  await clickByTest(dlg, 'p4-req-submit')
  await waitDialogsClosed(page)
  await settle(page, 500)
  const r3 = one(`SELECT id FROM pm_requirement WHERE project_id='${K1_P1}' AND title='索赔与法务上门'`)
  await clickByTest(page, `p4-req-action-sm0406-1-a03-${r3}`)
  await p4Dialog(page, { reason: '需求依据不足且不属本项目范围，拒绝并记录理由' })
  await settle(page, 500)
  t.check('需求拒绝成功（SM0406-1-A03 rejected，记录理由）', one(`SELECT state FROM pm_requirement WHERE id='${r3}'`) === 'rejected')

  // 拆分任务 T1（改名）、T2（前置）、T3（依赖 T2）
  async function addTask(title, duration, depends = '') {
    await clickByTest(page, 'p4-open-task')
    const d = await visibleDialog(page)
    await fillByTest(d, 'p4-task-title', title)
    await fillByTest(d, 'p4-task-owner', pm.employeeId)
    await fillByTest(d, 'p4-task-hours', '8')
    await fillByTest(d, 'p4-task-start', '2026-01-05')
    await fillByTest(d, 'p4-task-due', '2026-03-20')
    if (depends) await fillByTest(d, 'p4-task-depends', depends)
    await clickByTest(d, 'p4-task-submit')
    await waitDialogsClosed(page)
    await settle(page, 500)
  }
  await addTask('部署实施', '8')
  const t1 = one(`SELECT id FROM pm_task WHERE project_id='${K1_P1}' AND title='部署实施' LIMIT 1`)
  await addTask('前置任务T2', '8')
  const t2 = one(`SELECT id FROM pm_task WHERE project_id='${K1_P1}' AND title='前置任务T2' LIMIT 1`)
  await addTask('后续任务T3', '8', t2)
  const t3 = one(`SELECT id FROM pm_task WHERE project_id='${K1_P1}' AND title='后续任务T3' LIMIT 1`)
  t.check('拆分任务成功（T1/T2/T3，依赖 T3→T2 落库）', Boolean(t1 && t2 && t3) && one(`SELECT COUNT(*) FROM pm_dependency WHERE task_id='${t3}' AND depends_id='${t2}'`) === '1')
  t.check('依赖表在页面展示', (await page.locator('[data-test="p4-deps-table"]').innerText()).includes(t2))
  // 依赖未完成阻止开始
  await clickByTest(page, `p4-task-action-sm0407-1-a01-${t3}`)
  const depErr = await p4Dialog(page, { reason: '越级开始负向' }, { expectError: true })
  t.check('前置依赖未完成阻止开始（409 04_038_GUARD）', depErr.includes('04_038_GUARD') && one(`SELECT state FROM pm_task WHERE id='${t3}'`) === 'todo', depErr.slice(0, 120))
  await closeDialog(page)
  // T2 开始 → 提交 → 自验拦截 → pm2 验证完成
  await clickByTest(page, `p4-task-action-sm0407-1-a01-${t2}`)
  await p4Dialog(page, { reason: '前置依赖为空，开始执行 T2' })
  await settle(page, 400)
  await clickByTest(page, `p4-task-action-sm0407-1-a04-${t2}`)
  await p4Dialog(page, { reason: '产物齐备提交验证' })
  await settle(page, 400)
  t.check('T2 进入待验证（running→verifying）', one(`SELECT state FROM pm_task WHERE id='${t2}'`) === 'verifying')
  await clickByTest(page, `p4-task-action-sm0407-1-a05-${t2}`)
  const selfVerify = await p4Dialog(page, { reason: '责任人自验负向', conclusion: '自验通过' }, { expectError: true })
  t.check('责任人自验被拒（409 04_042_GUARD，验签人须分离）', selfVerify.includes('04_042_GUARD') && one(`SELECT state FROM pm_task WHERE id='${t2}'`) === 'verifying', selfVerify.slice(0, 120))
  await closeDialog(page)
  // pm2（项目成员）验证通过
  const { context: pm2UiCtx, page: pm2Page } = await uiLogin(browser, { login: pm2.login, password: ENV.adminPassword })
  await gotoProject(pm2Page, '/project/tasks', K1_P1)
  await clickByTest(pm2Page, `p4-task-action-sm0407-1-a05-${t2}`)
  await p4Dialog(pm2Page, { reason: '验证通过', conclusion: '交付物与验收标准核对一致' })
  await settle(pm2Page, 500)
  t.check('另一名项目成员验证通过（SM0407-1-A05 verifying→done，progress=1）', one(`SELECT state||'|'||progress::text FROM pm_task WHERE id='${t2}'`).startsWith('done|1.'))
  await pm2UiCtx.close()
  // T3 开始成功；任务改名（PATCH）
  await clickByTest(page, `p4-task-action-sm0407-1-a01-${t3}`)
  await p4Dialog(page, { reason: '前置任务已完成，开始执行 T3' })
  await settle(page, 400)
  t.check('依赖满足后 T3 可开始（todo→running）', one(`SELECT state FROM pm_task WHERE id='${t3}'`) === 'running')
  await clickByTest(page, `p4-task-patch-open-${t1}`)
  const pdlg = await visibleDialog(page)
  await fillByTest(pdlg, 'p4-task-patch-input', '部署实施（改名）')
  await clickByTest(pdlg, 'p4-task-patch-save')
  await waitDialogsClosed(page)
  await settle(page, 500)
  t.check('任务改名 PATCH 成功（仅提交 title，If-Match 取任务版本）', one(`SELECT title FROM pm_task WHERE id='${t1}'`) === '部署实施（改名）')
  await scanForbidden(page, 'UI-04-03 页面', t)
  await shot(page, '08-ui04-03-tasks.png')

  // UI-04-04 工时填报
  await gotoProject(page, '/project/worklogs', K1_P1)
  const wlTask = await page.locator('[data-test="p4-wl-task"]').inputValue().catch(() => '')
  await page.waitForTimeout(400)
  await setInput(page, 'p4-wl-date', '2026-01-06')
  await setInput(page, 'p4-wl-hours', '4')
  await setInput(page, 'p4-wl-content', '现场部署与联调')
  await clickByTest(page, 'p4-wl-submit')
  await settle(page, 800)
  const wlId = one(`SELECT id FROM pm_worklog WHERE task_id IN (SELECT id FROM pm_task WHERE project_id='${K1_P1}') ORDER BY created_at DESC LIMIT 1`)
  t.check('登记工时成功（pm_worklog 落库，派生待确认不计可结算量）', Boolean(wlId) && one(`SELECT hours::text FROM pm_worklog WHERE id='${wlId}'`) === '4.000000' && (await page.locator('[data-test="p4-wl-pending"]').innerText()).trim() !== '0')
  // 越界日期 → 真实后端 422 04_005_HOURS
  await setInput(page, 'p4-wl-date', '2026-06-01')
  await setInput(page, 'p4-wl-hours', '2')
  await setInput(page, 'p4-wl-content', '超期填报负向')
  await clickByTest(page, 'p4-wl-submit')
  const wlErr = page.locator('[data-test="p4-wl-error"]')
  await wlErr.waitFor({ state: 'visible', timeout: 8000 })
  t.check('工时日期超出项目计划期间被拒 422 04_005_HOURS', (await wlErr.innerText()).includes('04_005_HOURS'))
  t.check('工时审核/计费禁用并注明归属 B4（不伪造确认）', (await page.locator('[data-test="p4-wl-audit-disabled"]').isDisabled()) && (await page.locator('[data-test="p4-wl-audit-note"]').innerText()).includes('B4'))
  await scanForbidden(page, 'UI-04-04 页面', t)
  await shot(page, '09-ui04-04-worklogs.png')

  // UI-04-05 风险与缺陷
  await gotoProject(page, '/project/risks', K1_P1)
  await clickByTest(page, 'p4-open-risk')
  dlg = await visibleDialog(page)
  await fillByTest(dlg, 'p4-risk-owner', pm.employeeId)
  await fillByTest(dlg, 'p4-risk-severity', '中')
  await fillByTest(dlg, 'p4-risk-due', '2026-02-01')
  await fillByTest(dlg, 'p4-risk-desc', '第三方接口联调可能延期')
  await fillByTest(dlg, 'p4-risk-mitigation', '提前预约联调并准备降级方案')
  await clickByTest(dlg, 'p4-risk-submit')
  await waitDialogsClosed(page)
  await settle(page, 700)
  const riskId = one(`SELECT id FROM pm_risk WHERE project_id='${K1_P1}' ORDER BY created_at DESC LIMIT 1`)
  t.check('登记风险成功（责任人有效，派生处理状态未自动解除）', Boolean(riskId) && one(`SELECT closed_at IS NULL FROM pm_risk WHERE id='${riskId}'`) === 't')
  const riskText = await page.locator(`[data-test="p4-risk-resolution-${riskId}"]`).innerText()
  t.check('风险按 closed_at/due_on 派生为超过处理期限且不自动解除', riskText.includes('未自动解除'), riskText)
  t.check('风险解除按钮禁用并注明归属 B4/B6', (await page.locator('[data-test="p4-risk-resolve-disabled"]').isDisabled()) && (await page.locator('[data-test="p4-risk-resolve-note"]').innerText()).includes('B4'))

  await clickByTest(page, 'p4-open-defect')
  dlg = await visibleDialog(page)
  await fillByTest(dlg, 'p4-defect-version', 'v1.0.0')
  await fillByTest(dlg, 'p4-defect-env', 'UAT')
  await fillByTest(dlg, 'p4-defect-severity', '阻断')
  await fillByTest(dlg, 'p4-defect-detail', '登录后进入项目详情偶发空白')
  await fillByTest(dlg, 'p4-defect-owner', pm.employeeId)
  await clickByTest(dlg, 'p4-defect-submit')
  await waitDialogsClosed(page)
  await settle(page, 700)
  const d1 = one(`SELECT id FROM pm_defect WHERE project_id='${K1_P1}' ORDER BY created_at DESC LIMIT 1`)
  t.check('登记缺陷成功（open，owner=pm）', Boolean(d1) && one(`SELECT status FROM pm_defect WHERE id='${d1}'`) === 'open')
  await clickByTest(page, `p4-defect-action-sm0412-1-a01-${d1}`)
  const fdlg = await visibleDialog(page)
  t.check('缺陷修复缺证据时提交禁用并说明', (await fdlg.locator('[data-test="p4-confirm-submit"]').isDisabled()) && (await fdlg.locator('[data-test="p4-confirm-disabled-reason"]').innerText()).includes('证据'))
  await p4Dialog(page, { reason: '缺陷已修复并提交验证证据', evidence: files.check })
  await settle(page, 600)
  t.check('缺陷修复提交证据成功（open→retest，proof_id 落库）', one(`SELECT status||'|'||COALESCE(proof_id::text,'') FROM pm_defect WHERE id='${d1}'`) === `retest|${files.check}`)
  await clickByTest(page, `p4-defect-action-sm0412-1-a03-${d1}`)
  const dSelf = await p4Dialog(page, { reason: '责任人自测负向', conclusion: '自测通过' }, { expectError: true })
  t.check('缺陷责任人自测通过被拒（409 04_052_GUARD，复测人须分离）', dSelf.includes('04_052_GUARD') && one(`SELECT status FROM pm_defect WHERE id='${d1}'`) === 'retest', dSelf.slice(0, 120))
  await closeDialog(page)
  const { context: pm2UiCtx2, page: pm2Page2 } = await uiLogin(browser, { login: pm2.login, password: ENV.adminPassword })
  await gotoProject(pm2Page2, '/project/risks', K1_P1)
  await clickByTest(pm2Page2, `p4-defect-action-sm0412-1-a03-${d1}`)
  await p4Dialog(pm2Page2, { reason: '复测通过，关闭缺陷并解除阻断', conclusion: '复测通过，问题不再复现' })
  await settle(pm2Page2, 600)
  t.check('另一名项目成员复测通过（retest→closed）', one(`SELECT status FROM pm_defect WHERE id='${d1}'`) === 'closed')
  await pm2UiCtx2.close()
  await scanForbidden(page, 'UI-04-05 页面', t)
  await shot(page, '10-ui04-05-risks-defects.png')
  await pmUiCtx.close()
  report.deferredNotes.push(`需求 R2 生成的变更草稿 ${chDraft} 留待 UI-04-06 驳回/关闭；变更 ch1 留待客户中心 UI-04-11`)
})

// ---------------------------------------------------------------------------
// S06 UI-04-06 变更申请/请求确认；UI-04-07 上线部署验证；多项目共用节点 CT-06 仅一次 + 回退调整事实
// ---------------------------------------------------------------------------
await runScenario('S06', 'UI-04-06 变更审批凭据与驳回；UI-04-07 交付版本/上线部署验证（审批+证据）；CT-06 多项目共用节点仅触发一次、回退写调整事实', { ui: 'UI-04-06/07/02' }, async (t) => {
  const { context: pmUiCtx, page } = await uiLogin(browser, { login: pm.login, password: ENV.adminPassword })
  await gotoProject(page, '/project/changes', K1_P1)

  // 拟定变更 ch1（delta 12000.00，延期至 2026-04-15）
  await clickByTest(page, 'p4-open-change')
  let dlg = await visibleDialog(page)
  await fillByTest(dlg, 'p4-chg-scope', '新增经营报表需求并延长上线窗口')
  await fillByTest(dlg, 'p4-chg-ends', '2026-04-15')
  await fillByTest(dlg, 'p4-chg-delta', '12000.00')
  await clickByTest(dlg, 'p4-chg-submit')
  await waitDialogsClosed(page)
  await settle(page, 700)
  CH1 = one(`SELECT id FROM pm_change WHERE project_id='${K1_P1}' AND delta=12000.00 ORDER BY created_at DESC LIMIT 1`)
  t.check('拟定范围变更成功（草稿；服务端冻结原基线，delta=12000.00）', Boolean(CH1) && one(`SELECT status FROM pm_change WHERE id='${CH1}'`) === 'draft')
  await clickByTest(page, `p4-change-action-sm0411-1-a01-${CH1}`)
  await p4Dialog(page, { reason: '影响已评估，申请变更进入审批（未携带审批单挂起待 B5）' })
  await settle(page, 500)
  t.check('变更申请成功进入 review 挂起（approval_id 为空，不伪造审批通过）', one(`SELECT status||'|'||COALESCE(approval_id::text,'') FROM pm_change WHERE id='${CH1}'`) === 'review|')
  await clickByTest(page, `p4-change-action-sm0411-1-a03-${CH1}`)
  const a03Err = await p4Dialog(page, { reason: '无内审依据请求确认负向' }, { expectError: true })
  t.check('请求客户确认缺审批/内审依据被拒 422 04_047_EVIDENCE', a03Err.includes('04_047_EVIDENCE') && one(`SELECT status FROM pm_change WHERE id='${CH1}'`) === 'review', a03Err.slice(0, 140))
  await closeDialog(page)
  const a03Appr = seedApproval('pm_change', CH1, 'sm0411-1-a03', rv('pm_change', CH1), pm.accountId, adminAccountId)
  await clickByTest(page, `p4-change-action-sm0411-1-a03-${CH1}`)
  await p4Dialog(page, { reason: '内审通过并携带审批单，送客户确认', approval: a03Appr })
  await settle(page, 600)
  t.check('携带审批单请求确认成功（review→customer，审批单一次性消费）', one(`SELECT status FROM pm_change WHERE id='${CH1}'`) === 'customer' && one(`SELECT consumed_by FROM wf_instance WHERE id='${a03Appr}'`) === pm.accountId)

  // 草稿变更（需求转变更产生）→ 申请 → 驳回
  const ch2 = one(`SELECT id FROM pm_change WHERE project_id='${K1_P1}' AND id<>'${CH1}' AND status='draft' ORDER BY created_at DESC LIMIT 1`)
  await clickByTest(page, `p4-change-action-sm0411-1-a01-${ch2}`)
  await p4Dialog(page, { reason: '草稿变更送审' })
  await settle(page, 400)
  await clickByTest(page, `p4-change-action-sm0411-1-a02-${ch2}`)
  await p4Dialog(page, { reason: '变更范围待澄清，驳回退回草稿' })
  await settle(page, 500)
  t.check('变更驳回成功（review→draft，记录理由）', one(`SELECT status FROM pm_change WHERE id='${ch2}'`) === 'draft')
  await scanForbidden(page, 'UI-04-06 页面', t)
  await shot(page, '11-ui04-06-changes.png')

  // UI-04-07 交付版本与上线
  await gotoProject(page, '/project/deliveries', K1_P1)
  async function addDelivery(fileId) {
    await clickByTest(page, 'p4-open-delivery')
    const d = await visibleDialog(page)
    await fillByTest(d, 'p4-del-code', 'FINAL')
    await fillByTest(d, 'p4-del-file', fileId)
    await clickByTest(d, 'p4-del-submit')
    await waitDialogsClosed(page)
    await settle(page, 600)
  }
  await addDelivery(files.delivery1)
  await addDelivery(files.delivery2)
  K1_D2 = one(`SELECT id FROM pm_delivery WHERE project_id='${K1_P1}' AND code='FINAL' AND revision=2`)
  t.check('登记交付版本同编码递增 revision（保留旧版，共 2 条）', one(`SELECT COUNT(*) FROM pm_delivery WHERE project_id='${K1_P1}' AND code='FINAL'`) === '2' && Boolean(K1_D2))
  const d1Row = one(`SELECT id FROM pm_delivery WHERE project_id='${K1_P1}' AND code='FINAL' AND revision=1`)
  t.check('交付签收未挂载（禁用并注明 B3-D-22），签收与验收分离', (await page.locator('[data-test="p4-del-sign-disabled"]').isDisabled()) && (await page.locator('[data-test="p4-del-sign-note"]').innerText()).includes('B3-D-22') && (await page.locator(`[data-test="p4-del-sign-${d1Row}"]`).innerText()).includes('未签收'))

  // 申请上线窗口
  await clickByTest(page, 'p4-open-deployment')
  dlg = await visibleDialog(page)
  await fillByTest(dlg, 'p4-dep-window', '2026-01-10T10:00')
  await fillByTest(dlg, 'p4-dep-check-item-0', '备份完成')
  await clickByTest(dlg, 'p4-dep-add-check')
  await fillByTest(dlg, 'p4-dep-check-item-1', '回滚演练')
  await fillByTest(dlg, 'p4-dep-rollback', '停止新版本进程，恢复上一版本镜像与数据库备份')
  await clickByTest(dlg, 'p4-dep-submit')
  await waitDialogsClosed(page)
  await settle(page, 700)
  K1_DEP1 = one(`SELECT id FROM pm_deployment WHERE project_id='${K1_P1}' ORDER BY created_at DESC LIMIT 1`)
  t.check('申请上线窗口成功（planned，检查清单全部通过）', Boolean(K1_DEP1) && one(`SELECT result FROM pm_deployment WHERE id='${K1_DEP1}'`) === 'planned')
  await clickByTest(page, `p4-dep-action-sm0413-1-a01-${K1_DEP1}`)
  const depDlg = await visibleDialog(page)
  t.check('部署动作缺审批单时提交禁用并说明（不伪造审批）', (await depDlg.locator('[data-test="p4-confirm-submit"]').isDisabled()) && (await depDlg.locator('[data-test="p4-confirm-disabled-reason"]').innerText()).includes('审批'))
  const depAppr = seedApproval('pm_deployment', K1_DEP1, 'sm0413-1-a01', rv('pm_deployment', K1_DEP1), pm.accountId, adminAccountId)
  await p4Dialog(page, { reason: '审批与备份齐备、检查清单全通过，开始部署', approval: depAppr })
  await settle(page, 600)
  t.check('部署成功（planned→running，actual_at 落库，审批单消费）', one(`SELECT result FROM pm_deployment WHERE id='${K1_DEP1}'`) === 'running' && one(`SELECT actual_at IS NOT NULL FROM pm_deployment WHERE id='${K1_DEP1}'`) === 't')
  await clickByTest(page, `p4-dep-action-sm0413-1-a02-${K1_DEP1}`)
  await p4Dialog(page, { reason: '上线验证成功，登记上线节点事实', evidence: files.check, conclusion: '上线验证成功，监控指标正常' })
  await settle(page, 700)
  t.check('上线验证成功（running→success，proof_id 落库，写入 delivery_node 事实）', one(`SELECT result||'|'||COALESCE(proof_id::text,'') FROM pm_deployment WHERE id='${K1_DEP1}'`) === `success|${files.check}` && one(`SELECT COUNT(*) FROM ct_event WHERE event_key='pm_node:deployment:${K1_DEP1}:success'`) === '1')
  const trig2Before = one(`SELECT COUNT(*) FROM ct_event WHERE event_key LIKE 'ct_installment_trigger:${K1}:%:2'`)
  t.check('多项目共用节点：P2 未上线成功前第 2 期上线款不触发（仅写节点事实）', trig2Before === '0')
  await scanForbidden(page, 'UI-04-07 页面', t)
  await shot(page, '12-ui04-07-deliveries.png')

  // P2 真实后端完成上线 → 触发第 2 期（仅一次）
  const p2Rv = rv('pm_project', K1_P2)
  await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/projects/${K1_P2}/milestones`, { version: p2Rv, body: { code: 'M1', title: '上线确认', owner_id: pm.employeeId, due_on: '2026-02-01', criteria: ['上线'], weight: '1' } })
  await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/actions/pm-project/${K1_P2}/sm0401-1-a01`, { version: rv('pm_project', K1_P2), body: actBody('计划') })
  await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/actions/pm-project/${K1_P2}/sm0401-1-a02`, { version: rv('pm_project', K1_P2), body: actBody('开工') })
  const p2Del = await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/projects/${K1_P2}/deliveries`, { version: rv('pm_project', K1_P2), body: { code: 'P2-FINAL', file_id: files.delivery1 } })
  const p2Dep = await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/projects/${K1_P2}/deployments`, { version: rv('pm_project', K1_P2), body: { window_at: '2026-01-11T02:00:00Z', checklist: [{ item: '备份完成', passed: true }], rollback_plan: '恢复备份' } })
  const p2DepAppr = seedApproval('pm_deployment', p2Dep.deployment_id, 'sm0413-1-a01', rv('pm_deployment', p2Dep.deployment_id), pm.accountId, adminAccountId)
  await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/actions/pm-deployment/${p2Dep.deployment_id}/sm0413-1-a01`, { version: rv('pm_deployment', p2Dep.deployment_id), body: actBody('P2部署', p2DepAppr) })
  await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/actions/pm-deployment/${p2Dep.deployment_id}/sm0413-1-a02`, { version: rv('pm_deployment', p2Dep.deployment_id), body: actBody('P2上线验证成功', null, { evidence_ids: [files.check], conclusion: 'P2 上线成功' }) })
  K1_P2_DEL = p2Del.delivery_id
  const trig2After = one(`SELECT COUNT(*) FROM ct_event WHERE event_key LIKE 'ct_installment_trigger:${K1}:%:2'`)
  const trig2Facts = one(`SELECT facts::text FROM ct_event WHERE event_key LIKE 'ct_installment_trigger:${K1}:%:2' LIMIT 1`)
  t.check('两项目均上线成功后第 2 期上线款仅触发一次（30,000.00，来源 pm_deployment）', trig2After === '1' && trig2Facts.includes('30000.00') && trig2Facts.includes('pm_deployment'), trig2Facts.slice(0, 160))
  // 重复验证/重试不新增（对 P2 成功批次二次动作被状态机拒绝）
  const repeatDep = await api(pmApiCtx, 'POST', `/api/v1/staff/actions/pm-deployment/${p2Dep.deployment_id}/sm0413-1-a03`, { version: rv('pm_deployment', p2Dep.deployment_id), body: actBody('重复负向') })
  t.check('已成功上线批次不可再失败（422 04_056_STATE，状态机精确选码）', repeatDep.status === 422 && repeatDep.json?.code === '04_056_STATE', `HTTP ${repeatDep.status} ${repeatDep.json?.code}`)

  // P1 回退已成功批次 → 写调整事实（保留原触发事实）
  await clickByTest(page, `p4-dep-action-sm0413-1-a04-${K1_DEP1}`)
  await p4Dialog(page, { reason: '上线发现数据异常，回退已成功批次并记录恢复版本' })
  await settle(page, 700)
  t.check('P1 成功批次回退（API-04-057/SM0413-1-A05 success→rolled_back）', one(`SELECT result FROM pm_deployment WHERE id='${K1_DEP1}'`) === 'rolled_back')
  const adj2 = one(`SELECT COUNT(*) FROM ct_event WHERE kind='installment_adjust' AND event_key LIKE 'ct_ia:${K1}:%:2:%'`)
  t.check('回退写第 2 期收款节点调整事实且保留原触发事实（不删除）', adj2 === '1' && one(`SELECT COUNT(*) FROM ct_event WHERE event_key LIKE 'ct_installment_trigger:${K1}:%:2'`) === '1' && one(`SELECT COUNT(*) FROM ct_event WHERE event_key LIKE 'ct_na:${K1}:%:2:%'`) === '1')

  // UI-04-02 事实卡展示触发与调整事实（CT-06）
  await gotoProject(page, '/project/milestones', K1_P1)
  await clickByTest(page, 'p4-facts-reload')
  await settle(page, 900)
  const factsText = await page.locator('[data-test="p4-facts-card"]').innerText()
  t.check('UI 事实卡展示收款节点触发事实与调整事实（含 ¥30,000.00，不显示财务结论）', factsText.includes('收款节点触发事实') && factsText.includes('收款节点调整事实') && factsText.includes('¥30,000.00'), factsText.slice(0, 200))
  t.check('事实卡注明只写事实不建应收、财务归属 B4', factsText.includes('CT-06') && factsText.includes('B4'))
  await scanForbidden(page, 'UI-04-02 CT-06 事实卡', t)
  await shot(page, '13-ui04-02-ct06-facts.png')
  await pmUiCtx.close()
})

// ---------------------------------------------------------------------------
// S07 UI-04-08 + 客户中心 UI-04-09/10：验收正负向、逾期不自动通过、scope 裁剪、412 重提、双人复核缺失/独立复核、通过/移交
// ---------------------------------------------------------------------------
await runScenario('S07', '客户验收正负向（退回必填→整改任务；逾期不自动通过；412 重提）；线下凭据缺复核/自复核拒绝与独立复核通过；整体验收、项目通过、移交与多项目验收触发', { ui: 'UI-04-08/09/10' }, async (t) => {
  // 客户披露 fixture：buyer1 全范围；buyerLimited 仅 progress
  seedPortalMember(K1_P1, buyer1.memberId, { scopes: ['progress', 'deliveries', 'acceptance', 'change'] }, 5)
  seedPortalMember(K1_P1, buyerLimited.memberId, { scopes: ['progress'] }, 1)
  fixture('pm_member：buyer1 全范围披露、buyerLimited 仅 progress（scope 裁剪）')

  const { context: pmUiCtx, page } = await uiLogin(browser, { login: pm.login, password: ENV.adminPassword })
  await gotoProject(page, '/project/acceptances', K1_P1)

  // 发起第 1 轮验收（due_on 已过期 2026-01-01）
  await clickByTest(page, 'p4-open-acceptance')
  let dlg = await visibleDialog(page)
  await fillByTest(dlg, 'p4-acc-delivery-ids', K1_D2)
  await fillByTest(dlg, 'p4-acc-due', '2026-01-01')
  await clickByTest(dlg, 'p4-acc-submit')
  await waitDialogsClosed(page)
  await settle(page, 800)
  K1_ACC1 = one(`SELECT id FROM pm_acceptance WHERE project_id='${K1_P1}' ORDER BY round_no DESC LIMIT 1`)
  t.check('发起验收第 1 轮成功：冻结交付清单与授权验收人（buyer1），交付版本对客可见', Boolean(K1_ACC1) && one(`SELECT round_no||'|'||conclusion||'|'||reviewer_id FROM pm_acceptance WHERE id='${K1_ACC1}'`) === `1|pending|${buyer1.memberId}` && one(`SELECT visible FROM pm_delivery WHERE id='${K1_D2}'`) === 't')
  t.check('验收明细逐项生成（pending 未判断）', one(`SELECT COUNT(*) FROM pm_accept_item WHERE acceptance_id='${K1_ACC1}'`) === '1')
  // 未决轮次再次发起被拒 409
  await clickByTest(page, 'p4-open-acceptance')
  dlg = await visibleDialog(page)
  await fillByTest(dlg, 'p4-acc-delivery-ids', K1_D2)
  await fillByTest(dlg, 'p4-acc-due', '2026-02-01')
  await clickByTest(dlg, 'p4-acc-submit')
  const accDupErr = page.locator('[data-test="p4-acc-create-error"]')
  await accDupErr.waitFor({ state: 'visible', timeout: 8000 })
  t.check('存在未决轮次时再次发起验收被拒 409 04_011_ACCEPTANCE', (await accDupErr.innerText()).includes('04_011_ACCEPTANCE'))
  await closeDialog(page)
  t.check('页面明示逾期不自动通过且存在逾期待确认提示', (await page.locator('[data-test="p4-no-auto-pass-note"]').innerText()).includes('不会自动通过') && (await page.locator('[data-test="p4-acc-overdue-tag"]').isVisible()))
  t.check('线下凭据双人复核说明可见', (await page.locator('[data-test="p4-offline-note"]').innerText()).includes('双人复核'))
  t.check('逾期后轮次仍保持 pending（不按时间自动通过）', one(`SELECT conclusion FROM pm_acceptance WHERE id='${K1_ACC1}'`) === 'pending')
  await shot(page, '14-ui04-08-acceptance-round1.png')

  // 客户中心 UI-04-09：buyer1 列表→详情
  const buyerUi = await realmContext(browser, { realm: 'customer', login: buyer1.login })
  const bPage = await buyerUi.newPage()
  const listResp = await buyerUi.request.get(`${ENV.webBase}/portal/projects`)
  t.check('客户中心 /portal/projects 响应 Cache-Control no-store', String(listResp.headers()['cache-control'] || '').includes('no-store'), listResp.headers()['cache-control'])
  await bPage.goto(`${ENV.webBase}/portal/projects`, { waitUntil: 'networkidle' })
  await bPage.waitForTimeout(300)
  await bPage.locator('[data-test="portal-project-item"]').first().waitFor({ state: 'visible', timeout: 8000 })
  t.check('UI-04-09 我的项目列表展示已披露项目（P1）', (await bPage.locator('[data-test="portal-project-item"]').first().innerText()).includes('P1 428'))
  await shot(bPage, '15-ui04-09-portal-projects.png')
  await bPage.locator('[data-test="portal-project-item"]').first().click()
  await bPage.waitForURL((u) => /\/portal\/projects\/[0-9a-f-]{36}$/.test(u.pathname), { timeout: 10000 })
  await bPage.locator('[data-test="portal-milestone-item"]').first().waitFor({ state: 'visible', timeout: 10000 })
  await bPage.waitForTimeout(300)
  t.check('UI-04-09 项目进度详情展示里程碑时间线与开放交付版本', (await bPage.locator('[data-test="portal-milestone-item"]').count()) >= 2 && (await bPage.locator('[data-test="portal-delivery-item"]').first().innerText()).includes('第 2 版'))
  t.check('待确认验收入口出现（点待办进入当轮验收）', (await bPage.locator('[data-test="portal-acceptance-item"]').count()) === 1)
  await scanForbidden(bPage, 'UI-04-09 进度详情页', t)
  await shot(bPage, '16-ui04-09-portal-project-detail.png')
  // 变更入口（无列表接口，按 uuid 打开）
  t.check('变更确认入口存在并说明无变更列表接口', (await bPage.locator('[data-test="portal-change-entry"]').innerText()).includes('未提供变更列表接口'))

  // scope 裁剪：buyerLimited 仅 progress → 里程碑可见、交付版本与验收为空
  const limUi = await realmContext(browser, { realm: 'customer', login: buyerLimited.login })
  const lPage = await limUi.newPage()
  await lPage.goto(`${ENV.webBase}/portal/projects/${K1_P1}`, { waitUntil: 'networkidle' })
  await lPage.waitForTimeout(400)
  t.check('scope 仅 progress：里程碑可见但交付版本/待确认验收被裁剪', (await lPage.locator('[data-test="portal-milestone-item"]').count()) >= 2 && (await lPage.locator('[data-test="portal-deliveries-empty"]').isVisible()) && (await lPage.locator('[data-test="portal-delivery-item"]').count()) === 0 && (await lPage.locator('[data-test="portal-acceptance-item"]').count()) === 0)
  const limDetail = await limUi.request.get(`${ENV.webBase}/api/portal/projects/${K1_P1}`)
  const limBody = await limDetail.json()
  t.check('scope 裁剪由后端执行（响应无 deliveries/acceptance_ids）', Array.isArray(limBody?.data?.deliveries) && limBody.data.deliveries.length === 0 && Array.isArray(limBody?.data?.acceptance_ids) && limBody.data.acceptance_ids.length === 0)
  await shot(lPage, '17-ui04-09-portal-scope-limited.png')
  await limUi.close()

  // UI-04-10 验收确认：负向（未逐项/退回无原因/合法退回）
  await bPage.locator('[data-test="portal-acceptance-item"]').first().click()
  await bPage.waitForURL((u) => /\/portal\/acceptances\/[0-9a-f-]{36}$/.test(u.pathname), { timeout: 10000 })
  await bPage.locator('[data-test="portal-accept-round"]').waitFor({ state: 'visible', timeout: 10000 })
  await bPage.waitForTimeout(300)
  t.check('UI-04-10 读取待验收版本（轮次/截止/交付项/待确认）并明示逾期不自动通过', (await bPage.locator('[data-test="portal-accept-round"]').innerText()).includes('第 1 轮') && (await bPage.locator('[data-test="portal-accept-overdue"]').isVisible()) && (await bPage.locator('[data-test="portal-accept-no-auto-pass"]').innerText()).includes('不会自动通过'))
  // 未逐项直接提交 → 本地校验阻止
  await clickByTest(bPage, 'portal-accept-submit')
  const localErr = bPage.locator('[data-test="portal-accept-local-error"]')
  await localErr.waitFor({ state: 'visible', timeout: 5000 })
  t.check('未逐项决定时阻止提交并提示定位未确认项（零请求）', (await localErr.innerText()).includes('未确认') && one(`SELECT conclusion FROM pm_acceptance WHERE id='${K1_ACC1}'`) === 'pending')
  // 折线退回但无原因 → 本地校验
  await clickByTest(bPage, `portal-item-return-${K1_D2}`)
  await clickByTest(bPage, 'portal-accept-submit')
  await settle(bPage, 300)
  t.check('存在退回项但未填退回原因时阻止提交', (await localErr.innerText()).includes('退回原因'))
  // 填原因合法退回 → 生成整改任务
  await setInput(bPage, 'portal-accept-comment', '缺少部署文档与回退演练记录')
  await clickByTest(bPage, 'portal-accept-submit')
  await bPage.locator('[data-test="portal-accept-result"]').waitFor({ state: 'visible', timeout: 10000 })
  t.check('客户退回成功（pending→returned，记录退回原因）', (await bPage.locator('[data-test="portal-accept-result"]').innerText()).includes('退回') && one(`SELECT conclusion FROM pm_acceptance WHERE id='${K1_ACC1}'`) === 'returned')
  const fixTask = one(`SELECT id FROM pm_task WHERE project_id='${K1_P1}' AND title LIKE '整改：%' ORDER BY created_at DESC LIMIT 1`)
  t.check('退回为不通过项生成整改任务并关联 fix_task_id（P1 原为实施中不回退）', Boolean(fixTask) && one(`SELECT passed||'|'||COALESCE(fix_task_id::text,'') FROM pm_accept_item WHERE acceptance_id='${K1_ACC1}' LIMIT 1`) === `false|${fixTask}` && one(`SELECT status FROM pm_project WHERE id='${K1_P1}'`) === 'running')
  await scanForbidden(bPage, 'UI-04-10 验收退回后页面', t)
  await shot(bPage, '18-ui04-10-portal-acceptance-returned.png')

  // 员工端查看退回结果与整改任务
  await gotoProject(page, '/project/acceptances', K1_P1)
  await clickByTest(page, `p4-acc-items-${K1_ACC1}`)
  await settle(page, 500)
  t.check('员工端逐项明细显示不通过与整改任务 fix_task_id', (await page.locator('[data-test="p4-accept-items-table"]').innerText()).includes(fixTask) && (await page.locator('[data-test="p4-accept-items-table"]').innerText()).includes('不通过'))

  // 第 2 轮验收：重新提验 + 412 双栏对照重提通过
  await clickByTest(page, 'p4-open-acceptance')
  dlg = await visibleDialog(page)
  await fillByTest(dlg, 'p4-acc-delivery-ids', K1_D2)
  await fillByTest(dlg, 'p4-acc-due', '2026-02-01')
  await clickByTest(dlg, 'p4-acc-submit')
  await waitDialogsClosed(page)
  await settle(page, 800)
  K1_ACC2 = one(`SELECT id FROM pm_acceptance WHERE project_id='${K1_P1}' AND round_no=2`)
  t.check('第 2 轮验收发起成功（保留第 1 轮结论，轮次递增）', Boolean(K1_ACC2) && one(`SELECT conclusion FROM pm_acceptance WHERE id='${K1_ACC1}'`) === 'returned')
  await bPage.goto(`${ENV.webBase}/portal/acceptances/${K1_ACC2}`, { waitUntil: 'networkidle' })
  await bPage.waitForTimeout(300)
  await clickByTest(bPage, `portal-item-pass-${K1_D2}`)
  // 模拟并发：服务端版本变化（人工递增 row_version），客户端仍持旧版本
  sql(`UPDATE pm_acceptance SET row_version = row_version + 1 WHERE id='${K1_ACC2}'`)
  await clickByTest(bPage, 'portal-accept-submit')
  await bPage.locator('[data-test="portal-accept-conflict"]').waitFor({ state: 'visible', timeout: 10000 })
  const conflictTxt = await bPage.locator('[data-test="portal-accept-conflict"]').innerText()
  t.check('客户验收 412 展示本次基准与服务端最新版本对照', conflictTxt.includes('412') && conflictTxt.includes('版本号 row_version') && one(`SELECT conclusion FROM pm_acceptance WHERE id='${K1_ACC2}'`) === 'pending')
  await shot(bPage, '19-ui04-10-acceptance-412-conflict.png')
  await clickByTest(bPage, 'portal-accept-conflict-retry')
  await bPage.locator('[data-test="portal-accept-result"]').waitFor({ state: 'visible', timeout: 10000 })
  t.check('确认按最新版本重提后客户验收通过（passed，记录确认人与时间）', (await bPage.locator('[data-test="portal-accept-result"]').innerText()).includes('通过') && one(`SELECT conclusion||'|'||COALESCE(reviewer_id::text,'') FROM pm_acceptance WHERE id='${K1_ACC2}'`) === `passed|${buyer1.memberId}` && one(`SELECT decided_at IS NOT NULL FROM pm_acceptance WHERE id='${K1_ACC2}'`) === 't')
  // 412/428 直调服务端语义（客户 API）
  const accStale = await api(buyer1ApiCtx, 'POST', `/api/v1/portal/acceptances/${K1_ACC2}/decide`, { version: 999, body: { round_no: 2, items: [{ delivery_id: K1_D2, passed: true }] } })
  t.check('直调验收意见旧 If-Match → 412 STALE_VERSION', accStale.status === 412 && accStale.json?.code === 'STALE_VERSION', `HTTP ${accStale.status}`)
  const accNoIf = await api(buyer1ApiCtx, 'POST', `/api/v1/portal/acceptances/${K1_ACC2}/decide`, { noIfMatch: true, body: { round_no: 2, items: [{ delivery_id: K1_D2, passed: true }] } })
  t.check('直调验收意见缺 If-Match → 428 VERSION_REQUIRED', accNoIf.status === 428 && accNoIf.json?.code === 'VERSION_REQUIRED', `HTTP ${accNoIf.status}`)
  const accRepeat = await api(buyer1ApiCtx, 'POST', `/api/v1/portal/acceptances/${K1_ACC2}/decide`, { version: rv('pm_acceptance', K1_ACC2), body: { round_no: 2, items: [{ delivery_id: K1_D2, passed: true }] } })
  t.check('非 pending 轮次再次提交 → 422 04_014_ROUND', accRepeat.status === 422 && accRepeat.json?.code === '04_014_ROUND', `HTTP ${accRepeat.status} ${accRepeat.json?.code}`)

  // CT-06：P2 尚未验收通过 → 第 3 期验收款不触发
  t.check('多项目共用节点：P2 未验收通过前第 3 期验收款不触发', one(`SELECT COUNT(*) FROM ct_event WHERE event_key LIKE 'ct_installment_trigger:${K1}:%:3'`) === '0')

  // P2 客户验收通过（真实后端）→ 触发第 3 期一次
  seedPortalMember(K1_P2, buyer1.memberId, { scopes: ['progress', 'deliveries', 'acceptance', 'change'] })
  fixture('pm_member：buyer1 同时披露 P2（多项目共用节点）')
  const p2Acc = await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/projects/${K1_P2}/acceptances`, { version: rv('pm_project', K1_P2), body: { milestone_id: null, delivery_ids: [K1_P2_DEL], due_on: '2026-02-01' } })
  await apiOrThrow(buyer1ApiCtx, 'POST', `/api/v1/portal/acceptances/${p2Acc.acceptance_id}/decide`, { version: rv('pm_acceptance', p2Acc.acceptance_id), body: { round_no: 1, items: [{ delivery_id: K1_P2_DEL, passed: true }], comment: 'P2 验收通过' } })
  const trig3 = JSON.parse(one(`SELECT COALESCE(json_agg(facts)::text,'[]') FROM ct_event WHERE event_key LIKE 'ct_installment_trigger:${K1}:%:3'`))
  t.check('两项目均验收通过后第 3 期验收款仅触发一次（15,000.00，触发条件=验收）', trig3.length === 1 && String(trig3[0].amount || '').includes('15000') && trig3[0].trigger === '验收', JSON.stringify(trig3[0] || {}).slice(0, 160))
  K1_P2_ACC = p2Acc.acceptance_id

  // 整体验收 → 第 3 轮（线下凭据双人复核联动：缺复核人/项目经理自复核拒绝 → 独立复核人通过）
  await gotoProject(page, '/project/projects', K1_P1)
  await clickByTest(page, 'p4-project-action-sm0401-1-a03')
  await p4Dialog(page, { reason: '必交交付物齐备且无阻断项，提交整体验收并冻结清单' })
  await settle(page, 600)
  t.check('整体验收成功（running→review）', one(`SELECT status FROM pm_project WHERE id='${K1_P1}'`) === 'review')
  await gotoProject(page, '/project/acceptances', K1_P1)
  await clickByTest(page, 'p4-open-acceptance')
  dlg = await visibleDialog(page)
  await fillByTest(dlg, 'p4-acc-delivery-ids', K1_D2)
  await fillByTest(dlg, 'p4-acc-due', '2026-02-10')
  await clickByTest(dlg, 'p4-acc-submit')
  await waitDialogsClosed(page)
  await settle(page, 800)
  K1_ACC3 = one(`SELECT id FROM pm_acceptance WHERE project_id='${K1_P1}' AND round_no=3`)
  sql(`UPDATE pm_acceptance SET signed_file_id='${files.offline}' WHERE id='${K1_ACC3}'`)
  fixture('线下验收凭据 signed_file_id 夹具（B3-D-19 无上传/复核端点；先缺 verified_by）')
  await bPage.goto(`${ENV.webBase}/portal/acceptances/${K1_ACC3}`, { waitUntil: 'networkidle' })
  await bPage.waitForTimeout(300)
  await clickByTest(bPage, `portal-item-pass-${K1_D2}`)
  await clickByTest(bPage, 'portal-accept-submit')
  const roundErr = bPage.locator('[data-test="portal-accept-error"]')
  await roundErr.waitFor({ state: 'visible', timeout: 10000 })
  t.check('线下凭据缺复核人：客户在线确认被拒 422 04_014_ROUND（不伪造通过）', (await roundErr.innerText()).includes('缺少复核人') && one(`SELECT conclusion FROM pm_acceptance WHERE id='${K1_ACC3}'`) === 'pending', (await roundErr.innerText()).slice(0, 120))
  sql(`UPDATE pm_acceptance SET verified_by='${pm.employeeId}' WHERE id='${K1_ACC3}'`)
  await clickByTest(bPage, 'portal-accept-submit')
  await settle(bPage, 800)
  t.check('复核人为项目经理本人：再次被拒且仍 pending', (await roundErr.innerText()).includes('不得为项目经理本人') && one(`SELECT conclusion FROM pm_acceptance WHERE id='${K1_ACC3}'`) === 'pending' && one(`SELECT verified_by FROM pm_acceptance WHERE id='${K1_ACC3}'`) === pm.employeeId, (await roundErr.innerText()).slice(0, 120))
  sql(`UPDATE pm_acceptance SET verified_by='${adminEmployeeId}' WHERE id='${K1_ACC3}'`)
  await clickByTest(bPage, 'portal-accept-submit')
  await bPage.locator('[data-test="portal-accept-result"]').waitFor({ state: 'visible', timeout: 10000 })
  t.check('独立复核人（非项目经理）且凭据有效：客户确认通过（passed）', one(`SELECT conclusion||'|'||verified_by FROM pm_acceptance WHERE id='${K1_ACC3}'`) === `passed|${adminEmployeeId}`)
  await bPage.close()
  await buyerUi.close()

  // 项目通过（025）：缺审批禁用 → 审批 + 结论 → accepted
  await gotoProject(page, '/project/projects', K1_P1)
  await clickByTest(page, 'p4-project-action-sm0401-1-a05')
  const passDlg = await visibleDialog(page)
  t.check('项目通过缺审批单禁用并说明（不伪造通过；客户在线通过不自动 accepted）', (await passDlg.locator('[data-test="p4-confirm-submit"]').isDisabled()) && (await passDlg.locator('[data-test="p4-confirm-disabled-reason"]').innerText()).includes('审批') && one(`SELECT status FROM pm_project WHERE id='${K1_P1}'`) === 'review')
  const passAppr = seedApproval('pm_project', K1_P1, 'sm0401-1-a05', rv('pm_project', K1_P1), pm.accountId, adminAccountId)
  await p4Dialog(page, { reason: '整体验收核准并校验审批依据，项目通过', approval: passAppr, conclusion: '整体验收最新轮次通过且线下凭据双人复核一致' })
  await settle(page, 700)
  t.check('项目通过成功（review→accepted，completed_at 落库，审批一次性消费）', one(`SELECT status FROM pm_project WHERE id='${K1_P1}'`) === 'accepted' && one(`SELECT completed_at IS NOT NULL FROM pm_project WHERE id='${K1_P1}'`) === 't' && one(`SELECT consumed_by FROM wf_instance WHERE id='${passAppr}'`) === pm.accountId)

  // P2 整体提验 → 通过 → 合同项目类履约待办置 done
  await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/actions/pm-project/${K1_P2}/sm0401-1-a03`, { version: rv('pm_project', K1_P2), body: actBody('P2 交付物齐备，提交整体验收') })
  const p2PassAppr = seedApproval('pm_project', K1_P2, 'sm0401-1-a05', rv('pm_project', K1_P2), pm.accountId, adminAccountId)
  await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/actions/pm-project/${K1_P2}/sm0401-1-a05`, { version: rv('pm_project', K1_P2), body: actBody('P2整体验收通过', p2PassAppr, { conclusion: 'P2全部验收通过' }) })
  t.check('全部相关项目 accepted/archived 累计交付量达标 → 合同项目类履约待办置 done', one(`SELECT state||'|'||COALESCE(outcome::text,'') FROM ct_delivery_job WHERE line_id='${K1_LINE}' AND action='project' LIMIT 1`).startsWith('done|'), one(`SELECT state FROM ct_delivery_job WHERE line_id='${K1_LINE}' AND action='project' LIMIT 1`))

  // 登记售后移交（accepted 阶段；同事务记录接收）
  await gotoProject(page, '/project/acceptances', K1_P1)
  await clickByTest(page, 'p4-open-handover')
  dlg = await visibleDialog(page)
  await fillByTest(dlg, 'p4-ho-group', U())
  await fillByTest(dlg, 'p4-ho-package', files.package)
  await clickByTest(dlg, 'p4-ho-submit')
  await waitDialogsClosed(page)
  await settle(page, 800)
  const hoId = one(`SELECT id FROM pm_handover WHERE project_id='${K1_P1}' ORDER BY created_at DESC LIMIT 1`)
  t.check('登记售后移交成功并同事务记录接收人=经办人/接收时间（B3-D-20）', Boolean(hoId) && one(`SELECT receiver_id||'|'||(accepted_at IS NOT NULL) FROM pm_handover WHERE id='${hoId}'`) === `${pm.employeeId}|true` && (await page.locator('[data-test="p4-handovers-table"]').innerText()).includes('已接收'))
  t.check('独立售后接收动作未挂载（禁用并注明 B3-D-20）', (await page.locator('[data-test="p4-handover-receipt-disabled"]').isDisabled()) && (await page.locator('[data-test="p4-handover-receipt-note"]').innerText()).includes('B3-D-20'))
  await scanForbidden(page, 'UI-04-08 移交后页面', t)
  await shot(page, '20-ui04-08-acceptance-handover.png')

  // ==================== S2 阻断复验 QA-01 / QA-02（独立客户与合同，不影响上方 K1 事实计数） ====================
  const qaCust = seedCustomer('QAOFF', '合成阻断复验客户（线下补签）有限公司')
  const progOnly = seedMember('progonly_s2', qaCust)
  const offBuyer = seedMember('offbuyer_s2', qaCust)
  const noPermVerifier = seedStaff('noverify', 'site_operator')
  const goneVerifier = seedStaff('goneverify', 'project_service')
  sql(`UPDATE org_employee SET state='departed' WHERE id='${goneVerifier.employeeId}'`)
  fixture('复核人资格 SQL 夹具：noverify 为在职 site_operator（无项目验收权限），goneverify 为已离职 departed 员工')

  const kOff = await createActiveContractQa('K-OFF S2验收阻断复验合同', qaCust)
  const pOff = await createProjectQa({ contractId: kOff.contractId, lineId: kOff.lineId, name: 'P-OFF 线下补签复验项目', qty: '2' })
  const delOff = await driveProjectQa(pOff, { toReview: true })
  seedPortalMember(pOff, progOnly.memberId, { scopes: ['progress'] })
  fixture('pm_member：验收发起时项目上仅有 progOnly（仅 progress 范围）的客户成员披露记录')
  const accOffRes = await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/projects/${pOff}/acceptances`, {
    version: rv('pm_project', pOff),
    body: { milestone_id: null, delivery_ids: [delOff], due_on: '2026-02-01' },
  })
  const accOff = accOffRes.acceptance_id
  const freezeCounts = () => ({
    node: Number(one(`SELECT COUNT(*) FROM ct_event WHERE event_key='pm_node:acceptance:${accOff}:passed'`)),
    trigger: Number(one(`SELECT COUNT(*) FROM ct_event WHERE event_key='ct_installment_trigger:${kOff.contractId}:${kOff.versionId}:3'`)),
    notify: Number(one(`SELECT COUNT(*) FROM ct_event WHERE event_key='ct_notify:installment:${kOff.contractId}:${kOff.versionId}:3'`)),
    todo: Number(one(`SELECT COUNT(*) FROM desk_todo WHERE object_type='ct_contract' AND object_id='${kOff.contractId}' AND node_key='installment:3'`)),
  })
  const zeroFreeze = (c) => c.node === 0 && c.trigger === 0 && c.notify === 0 && c.todo === 0

  t.check('QA-01 仅 progress 客户成员参与披露后发起验收，reviewer_id 保持 NULL（未冻结为验收人）', one(`SELECT COALESCE(reviewer_id::text,'NULL') FROM pm_acceptance WHERE id='${accOff}'`) === 'NULL' && one(`SELECT rights->>'scopes' FROM pm_member WHERE project_id='${pOff}' AND member_id='${progOnly.memberId}'`) === '["progress"]', `reviewer=${one(`SELECT COALESCE(reviewer_id::text,'NULL') FROM pm_acceptance WHERE id='${accOff}'`)}`)
  seedPortalMember(pOff, offBuyer.memberId, { scopes: ['progress', 'deliveries', 'acceptance'] })
  fixture('pm_member：验收发起后另配 offBuyer（progress/deliveries/acceptance）供后续门户 014 复核资格负向用例使用')

  sql(`UPDATE pm_acceptance SET reviewer_id='${progOnly.memberId}' WHERE id='${accOff}'`)
  fixture('QA-01 SQL 夹具：模拟历史脏数据把仅 progress 成员写入 reviewer_id，验证查看/确认仍被真实后端拒绝')
  const progApi = await realmContext(browser, { realm: 'customer', login: progOnly.login })
  const progView = await api(progApi, 'GET', `/api/v1/portal/acceptances/${accOff}`)
  t.check('QA-01 reviewer_id 即使被错误写为该 progress 成员，详情 API 仍拒绝 422 04_017_ROUND', progView.status === 422 && progView.json?.code === '04_017_ROUND', `HTTP ${progView.status} ${progView.json?.code}`)
  const progDecide = await api(progApi, 'POST', `/api/v1/portal/acceptances/${accOff}/decide`, {
    version: rv('pm_acceptance', accOff),
    body: { round_no: 1, items: [{ delivery_id: delOff, passed: true }], comment: '仅 progress 越权确认尝试' },
  })
  t.check('QA-01 仅 progress 成员强制确认被真实后端拒绝 422 04_014_ROUND', progDecide.status === 422 && progDecide.json?.code === '04_014_ROUND', `HTTP ${progDecide.status} ${progDecide.json?.code}`)
  const progBff = await progApi.request.get(`${ENV.webBase}/api/portal/acceptances/${accOff}`)
  t.check('QA-01 Nuxt BFF 透传真实 422 04_017_ROUND', progBff.status() === 422 && (await progBff.text()).includes('04_017_ROUND'), `HTTP ${progBff.status()}`)

  const progPage = await progApi.newPage()
  await progPage.goto(`${ENV.webBase}/portal/acceptances/${accOff}`, { waitUntil: 'networkidle' })
  await progPage.locator('[data-test="portal-accept-error"]').first().waitFor({ state: 'visible', timeout: 10000 })
  const progUiText = await progPage.locator('[data-test="portal-accept-error"]').first().innerText()
  t.check('QA-01 门户验收界面展示真实 422 04_017_ROUND 且不渲染验收项/不泄露内容', progUiText.includes('04_017_ROUND') && progUiText.includes('422') && (await progPage.locator('[data-test="portal-accept-item"]').count()) === 0, progUiText)
  await shot(progPage, '95-s2-prog-only-round-code.png')
  const afterProgDeny = freezeCounts()
  t.check('QA-01 越权查看/确认后节点、CT-06 触发、通知、待办均为 0 且轮次仍 pending', zeroFreeze(afterProgDeny) && one(`SELECT conclusion FROM pm_acceptance WHERE id='${accOff}'`) === 'pending', JSON.stringify(afterProgDeny))

  sql(`UPDATE pm_acceptance SET reviewer_id=NULL, signed_file_id='${seedFile('offline-qa-025')}', verified_by='${noPermVerifier.employeeId}' WHERE id='${accOff}'`)
  fixture('QA-02 SQL 夹具：线下补签凭据 signed_file_id 置 ready 文件，清理临时 reviewer_id，设置无验收权限复核人 noverify')

  // 员工后台真实 UI 025（A05）线下复核人无权限/离职被拒提示真实错误码
  await gotoProject(page, '/project/projects', pOff)
  const a05Btn = page.locator('[data-test="p4-project-action-sm0401-1-a05"]')
  await a05Btn.waitFor({ state: 'visible', timeout: 10000 })
  t.check('项目经理（三位权限已加载）025 通过按钮可用（未因权限编号升级误禁）', !(await a05Btn.isDisabled()))

  await clickByTest(page, 'p4-project-action-sm0401-1-a05')
  const a05Appr1 = seedApproval('pm_project', pOff, 'sm0401-1-a05', rv('pm_project', pOff), pm.accountId, adminAccountId)
  const a05Err1 = await p4Dialog(page, { reason: '线下补签整体核准（复核人无权限负向）', approval: a05Appr1, conclusion: '申请整体验收通过' }, { expectError: true })
  t.check('UI 025 复核人无权限被拒：弹窗按真实 422 04_025_EVIDENCE 与原因提示展示', a05Err1.includes('422') && a05Err1.includes('04_025_EVIDENCE') && a05Err1.includes('在职') && a05Err1.includes('权限'), a05Err1)
  t.check('UI 025 复核人无权限被拒后零写入：项目仍 review、验收仍 pending、四类事实均 0', one(`SELECT status FROM pm_project WHERE id='${pOff}'`) === 'review' && one(`SELECT conclusion FROM pm_acceptance WHERE id='${accOff}'`) === 'pending' && zeroFreeze(freezeCounts()))
  await shot(page, '96-s2-offline-no-perm-reviewer-ui.png')
  await closeDialog(page)

  sql(`UPDATE pm_acceptance SET verified_by='${goneVerifier.employeeId}' WHERE id='${accOff}'`)
  fixture('QA-02 SQL 夹具：将 025 复核人切换为离职员工 goneverify')
  await gotoProject(page, '/project/projects', pOff)
  await clickByTest(page, 'p4-project-action-sm0401-1-a05')
  const a05Appr2 = seedApproval('pm_project', pOff, 'sm0401-1-a05', rv('pm_project', pOff), pm.accountId, adminAccountId)
  const a05Err2 = await p4Dialog(page, { reason: '线下补签整体核准（离职复核人负向）', approval: a05Appr2, conclusion: '申请整体验收通过' }, { expectError: true })
  t.check('UI 025 复核人离职被拒：弹窗按真实 422 04_025_EVIDENCE 与在职要求提示展示', a05Err2.includes('422') && a05Err2.includes('04_025_EVIDENCE') && a05Err2.includes('在职'), a05Err2)
  t.check('UI 025 离职复核人被拒后零写入：项目仍 review、验收仍 pending、四类事实均 0', one(`SELECT status FROM pm_project WHERE id='${pOff}'`) === 'review' && one(`SELECT conclusion FROM pm_acceptance WHERE id='${accOff}'`) === 'pending' && zeroFreeze(freezeCounts()))
  await shot(page, '97-s2-offline-departed-reviewer-ui.png')
  await closeDialog(page)

  // 门户在线确认 014 遇无权限复核人也须展示真实 04_014_ROUND（非串码 04_017_ROUND）
  sql(`UPDATE pm_acceptance SET verified_by='${noPermVerifier.employeeId}' WHERE id='${accOff}'`)
  fixture('QA-02 SQL 夹具：门户确认前将复核人恢复为无验收权限在职员工 noverify')
  const offBuyerCtx = await realmContext(browser, { realm: 'customer', login: offBuyer.login })
  const offPage = await offBuyerCtx.newPage()
  await offPage.goto(`${ENV.webBase}/portal/acceptances/${accOff}`, { waitUntil: 'networkidle' })
  await offPage.locator(`[data-test="portal-item-pass-${delOff}"]`).waitFor({ state: 'visible', timeout: 10000 })
  await clickByTest(offPage, `portal-item-pass-${delOff}`)
  await clickByTest(offPage, 'portal-accept-submit')
  await offPage.locator('[data-test="portal-accept-error"]').first().waitFor({ state: 'visible', timeout: 10000 })
  const offUiErr = await offPage.locator('[data-test="portal-accept-error"]').first().innerText()
  t.check('门户在线确认遇复核人无权限：界面展示真实 422 04_014_ROUND 且不串 04_017 码', offUiErr.includes('422 04_014_ROUND') && offUiErr.includes('在职且有项目验收权限'), offUiErr)
  t.check('门户复核人负向后零业务效果：轮次 pending、项目 review、节点/触发/通知/待办均 0', one(`SELECT conclusion FROM pm_acceptance WHERE id='${accOff}'`) === 'pending' && one(`SELECT status FROM pm_project WHERE id='${pOff}'`) === 'review' && zeroFreeze(freezeCounts()))
  await shot(offPage, '98-s2-portal-offline-verifier-real-code.png')
  await offBuyerCtx.close()
  await progApi.close()

  // 025 线下补签正向（复核人 admin 在职且具权限、非项目经理非确认人 pm）：走真实员工 UI
  sql(`UPDATE pm_acceptance SET verified_by='${adminEmployeeId}' WHERE id='${accOff}'`)
  fixture('QA-02 SQL 夹具：独立复核人置为在职且具权限的管理员（非项目经理、非本次确认人 pm）')
  await gotoProject(page, '/project/projects', pOff)
  await clickByTest(page, 'p4-project-action-sm0401-1-a05')
  const a05ApprOk = seedApproval('pm_project', pOff, 'sm0401-1-a05', rv('pm_project', pOff), pm.accountId, adminAccountId)
  await p4Dialog(page, { reason: '025 线下补签双人复核通过', approval: a05ApprOk, conclusion: '独立复核通过并整体核准' })
  const openDlgCount = await page.locator('.el-dialog:visible').count()
  let openDlgErr = ''
  if (openDlgCount > 0) {
    openDlgErr = await page.locator('.el-dialog:visible [data-test="p4-dialog-error"]').innerText().catch(() => '')
    await closeDialog(page)
  }
  t.check('025 线下补签真实 UI 通过：项目 accepted 且验收轮次 passed', openDlgCount === 0 && one(`SELECT status FROM pm_project WHERE id='${pOff}'`) === 'accepted' && one(`SELECT conclusion FROM pm_acceptance WHERE id='${accOff}'`) === 'passed', openDlgErr)
  const onceCounts = freezeCounts()
  const trigRow = JSON.parse(one(`SELECT COALESCE(json_agg(facts)::text,'[]') FROM ct_event WHERE event_key='ct_installment_trigger:${kOff.contractId}:${kOff.versionId}:3'`))
  t.check('025 通过后节点、CT-06 触发、通知、待办各恰好 1 次（15,000.00 / 触发=验收 / trigger_source=pm_acceptance）', onceCounts.node === 1 && onceCounts.trigger === 1 && onceCounts.notify === 1 && onceCounts.todo === 1 && trigRow.length === 1 && Number(trigRow[0].amount) === 15000 && trigRow[0].trigger === '验收' && trigRow[0].trigger_source === 'pm_acceptance', JSON.stringify({ onceCounts, trig: trigRow[0] }))

  const repeatAppr = seedApproval('pm_project', pOff, 'sm0401-1-a05', rv('pm_project', pOff), pm.accountId, adminAccountId)
  const repeatRes = await api(pmApiCtx, 'POST', `/api/v1/staff/actions/pm-project/${pOff}/sm0401-1-a05`, {
    version: rv('pm_project', pOff),
    body: actBody('重复线下补签防重放校验', repeatAppr, { conclusion: '重复通过' }),
  })
  const afterRepeat = freezeCounts()
  t.check('重复执行 A05 被状态守卫拒绝（非 2xx）且节点/触发/通知/待办仍各 1 次', repeatRes.status >= 400 && afterRepeat.node === 1 && afterRepeat.trigger === 1 && afterRepeat.notify === 1 && afterRepeat.todo === 1, `HTTP ${repeatRes.status} ${JSON.stringify(afterRepeat)}`)

  const offRevokeAppr = seedApproval('pm_acceptance', accOff, 'sm0415-1-a03', rv('pm_acceptance', accOff), pm.accountId, adminAccountId)
  const offRevoked = await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/actions/pm-acceptance/${accOff}/sm0415-1-a03`, {
    version: rv('pm_acceptance', accOff),
    body: actBody('复核纠正撤销验收并写调整事实', offRevokeAppr),
  })
  const adjOffCount = one(`SELECT COUNT(*) FROM ct_event WHERE kind='installment_adjust' AND event_key LIKE 'ct_ia:${kOff.contractId}:${kOff.versionId}:3:%'`)
  const adjNotifyOff = one(`SELECT COUNT(*) FROM ct_event WHERE kind='notify' AND event_key LIKE 'ct_na:${kOff.contractId}:${kOff.versionId}:3:%'`)
  t.check('025 撤销（SM0415-1-A03）写 installment_adjust=1 与调整通知 ct_na=1，原触发与节点事实保留各 1', offRevoked.conclusion === 'revoked' && adjOffCount === '1' && adjNotifyOff === '1' && freezeCounts().trigger === 1 && freezeCounts().node === 1, `adj=${adjOffCount} notify=${adjNotifyOff}`)

  await gotoProject(page, '/project/milestones', pOff)
  await clickByTest(page, 'p4-facts-reload')
  await settle(page, 800)
  await shot(page, '99-s2-offline-025-facts-adjust.png')
  await pmUiCtx.close()
})

// ---------------------------------------------------------------------------
// S08 客户中心 UI-04-11 变更确认：428 刷新、退回必填/退回草稿、再送审、412 双栏重提、确认 running/plan_end、关闭
// ---------------------------------------------------------------------------
await runScenario('S08', '客户中心 UI-04-11 变更确认：428 刷新重取、退回必填原因→草稿、再送审、412 双栏对照重提→running 并更新 plan_end、员工关闭', { ui: 'UI-04-11/06' }, async (t) => {
  const buyerUi = await realmContext(browser, { realm: 'customer', login: buyer1.login })
  const page = await buyerUi.newPage()
  await page.goto(`${ENV.webBase}/portal/project-changes/${CH1}`, { waitUntil: 'networkidle' })
  await page.waitForTimeout(400)
  t.check('UI-04-11 展示对客价差、摘要与状态（仅已送达客户的变更可读）', (await page.locator('[data-test="portal-change-delta"]').innerText()).includes('12,000.00') && (await page.locator('[data-test="portal-change-summary"]').innerText()).includes('新增经营报表需求') && (await page.locator('[data-test="portal-change-status"]').innerText()).includes('待客户确认'))
  t.check('变更页说明金额以生效合同变更为准、不直接改合同/账款', (await page.locator('[data-test="portal-change-note"]').innerText()).includes('生效合同变更'))
  await scanForbidden(page, 'UI-04-11 变更确认页', t)
  await shot(page, '21-ui04-11-change-confirm.png')

  // 428 刷新重取：剥离一次 If-Match 触发 BFF/后端 428 语义（BFF 缺 If-Match 返回 428）
  let stripped = false
  await page.route('**/api/portal/project-changes/*/decision', async (route) => {
    const req = route.request()
    if (!stripped) {
      stripped = true
      const h = { ...req.headers() }
      delete h['if-match']
      await route.continue({ headers: h })
    } else {
      await route.continue()
    }
  })
  await clickByTest(page, 'portal-change-confirm')
  await page.locator('[data-test="portal-change-error"]').waitFor({ state: 'visible', timeout: 8000 })
  t.check('缺 If-Match 触发 428 VERSION_REQUIRED 并提示刷新重取（未改动状态）', (await page.locator('[data-test="portal-change-error"]').innerText()).includes('428') && one(`SELECT status FROM pm_change WHERE id='${CH1}'`) === 'customer')
  await shot(page, '22-ui04-11-change-428-refresh.png')
  await clickByTest(page, 'portal-change-refresh')
  await settle(page, 800)
  await page.unroute('**/api/portal/project-changes/*/decision')

  // 退回缺原因 → 本地拦截；合法退回 → draft，门户立即不可见（409 04_018_DISCLOSURE）
  await clickByTest(page, 'portal-change-return')
  const localErr = page.locator('[data-test="portal-change-local-error"]')
  await localErr.waitFor({ state: 'visible', timeout: 5000 })
  t.check('退回未填写原因时本地阻止提交', (await localErr.innerText()).includes('退回必须填写原因') && one(`SELECT status FROM pm_change WHERE id='${CH1}'`) === 'customer')
  await setInput(page, 'portal-change-reason', '范围与预算需再评估，请补充报价依据')
  await clickByTest(page, 'portal-change-return')
  await page.locator('[data-test="portal-change-result"]').waitFor({ state: 'visible', timeout: 10000 })
  t.check('客户退回变更成功（customer→draft，记录原因）', (await page.locator('[data-test="portal-change-result"]').innerText()).includes('退回') && one(`SELECT status FROM pm_change WHERE id='${CH1}'`) === 'draft')
  const afterReturn = await buyerUi.request.get(`${ENV.webBase}/api/portal/project-changes/${CH1}`)
  t.check('退回草稿后门户读取被拒 409 04_018_DISCLOSURE（未开放不展示）', afterReturn.status() === 409 && (await afterReturn.text()).includes('04_018_DISCLOSURE'), `HTTP ${afterReturn.status()}`)

  // 员工端再次申请 + 携带审批单请求确认
  const { context: pmUiCtx, page: pmPage } = await uiLogin(browser, { login: pm.login, password: ENV.adminPassword })
  await gotoProject(pmPage, '/project/changes', K1_P1)
  await clickByTest(pmPage, `p4-change-action-sm0411-1-a01-${CH1}`)
  await p4Dialog(pmPage, { reason: '按客户意见补充依据后重新送审' })
  await settle(pmPage, 400)
  const a03b = seedApproval('pm_change', CH1, 'sm0411-1-a03', rv('pm_change', CH1), pm.accountId, adminAccountId)
  await clickByTest(pmPage, `p4-change-action-sm0411-1-a03-${CH1}`)
  await p4Dialog(pmPage, { reason: '补充依据并携带审批单重新送客户确认', approval: a03b })
  await settle(pmPage, 600)
  t.check('再次送客户确认成功（status=customer，新审批单一次性消费）', one(`SELECT status FROM pm_change WHERE id='${CH1}'`) === 'customer')

  // 客户再次打开：412 双栏对照 → 确认 → running 且更新项目 plan_end=2026-04-15
  await page.goto(`${ENV.webBase}/portal/project-changes/${CH1}`, { waitUntil: 'networkidle' })
  await page.waitForTimeout(300)
  sql(`UPDATE pm_change SET row_version = row_version + 1 WHERE id='${CH1}'`)
  await clickByTest(page, 'portal-change-confirm')
  await page.locator('[data-test="portal-change-conflict"]').waitFor({ state: 'visible', timeout: 10000 })
  const cTxt = await page.locator('[data-test="portal-change-conflict"]').innerText()
  t.check('客户变更确认 412 展示本次基准与服务端最新值对照', cTxt.includes('412') && cTxt.includes('版本号 row_version') && one(`SELECT status FROM pm_change WHERE id='${CH1}'`) === 'customer')
  await shot(page, '23-ui04-11-change-412-conflict.png')
  await clickByTest(page, 'portal-change-conflict-retry')
  await page.locator('[data-test="portal-change-result"]').waitFor({ state: 'visible', timeout: 10000 })
  t.check('确认按最新版本重提后客户确认成功（customer→running，plan_end 更新为 2026-04-15）', (await page.locator('[data-test="portal-change-result"]').innerText()).includes('确认') && one(`SELECT status FROM pm_change WHERE id='${CH1}'`) === 'running' && one(`SELECT plan_end::text FROM pm_project WHERE id='${K1_P1}'`) === '2026-04-15')
  const confirmAgain = await api(buyer1ApiCtx, 'POST', `/api/v1/portal/project-changes/${CH1}/decision`, { version: rv('pm_change', CH1), body: { decision: 'confirm', reason: null, evidence_id: null } })
  t.check('已确认变更再次确认被拒 422 04_016_SCOPE（仅待客户确认可操作）', confirmAgain.status === 422 && confirmAgain.json?.code === '04_016_SCOPE', `HTTP ${confirmAgain.status} ${confirmAgain.json?.code}`)

  // 员工端关闭变更（审批）
  await gotoProject(pmPage, '/project/changes', K1_P1)
  await clickByTest(pmPage, `p4-change-action-sm0411-1-a07-${CH1}`)
  const cdlg = await visibleDialog(pmPage)
  t.check('变更关闭缺审批单禁用并说明', (await cdlg.locator('[data-test="p4-confirm-submit"]').isDisabled()) && (await cdlg.locator('[data-test="p4-confirm-disabled-reason"]').innerText()).includes('审批'))
  const closeAppr = seedApproval('pm_change', CH1, 'sm0411-1-a07', rv('pm_change', CH1), pm.accountId, adminAccountId)
  await p4Dialog(pmPage, { reason: '调整已验证，关闭归档变更', approval: closeAppr })
  await settle(pmPage, 600)
  t.check('变更关闭成功（running→closed，审批单一次性消费）', one(`SELECT status FROM pm_change WHERE id='${CH1}'`) === 'closed' && one(`SELECT consumed_by FROM wf_instance WHERE id='${closeAppr}'`) === pm.accountId)
  await pmUiCtx.close()
  await buyerUi.close()
})

// ---------------------------------------------------------------------------
// S09 收口：归档、验收撤销调整事实、CT-05/CT-06 事实与禁用能力/财务禁词扫描
// ---------------------------------------------------------------------------
await runScenario('S09', '收口：归档、验收撤销写调整事实并保留原触发事实、事实卡三节点展示、禁用能力与全页财务禁词扫描', { ui: 'UI-04-01/02/08' }, async (t) => {
  const { context: pmUiCtx, page } = await uiLogin(browser, { login: pm.login, password: ENV.adminPassword })

  // P1 归档
  await gotoProject(page, '/project/projects', K1_P1)
  await clickByTest(page, 'p4-project-action-sm0401-1-a06')
  await p4Dialog(page, { reason: '售后移交完成且无阻断缺陷遗留，归档项目' })
  await settle(page, 700)
  t.check('项目归档成功（accepted→archived，archived_at 落库）', one(`SELECT status FROM pm_project WHERE id='${K1_P1}'`) === 'archived' && one(`SELECT archived_at IS NOT NULL FROM pm_project WHERE id='${K1_P1}'`) === 't')
  t.check('归档后项目无可用人工动作', (await page.locator('[data-test="p4-project-no-actions"]').isVisible()))
  await scanForbidden(page, 'UI-04-01 归档后页面', t)
  await shot(page, '24-ui04-01-archived.png')

  // 验收撤销（P2 passed 轮次）→ 调整事实（保留原触发事实）
  const revokeAppr = seedApproval('pm_acceptance', K1_P2_ACC, 'sm0415-1-a03', rv('pm_acceptance', K1_P2_ACC), pm.accountId, adminAccountId)
  const revoked = await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/actions/pm-acceptance/${K1_P2_ACC}/sm0415-1-a03`, { version: rv('pm_acceptance', K1_P2_ACC), body: actBody('纠正审批通过，撤销 P2 已通过轮次', revokeAppr) })
  t.check('验收撤销成功（SM0415-1-A03 passed→revoked）且原结论事件保留', revoked.conclusion === 'revoked' && one(`SELECT COUNT(*) FROM pm_event WHERE project_id='${K1_P2}' AND kind='acceptance_revoked'`) === '1')
  const adj3 = one(`SELECT COUNT(*) FROM ct_event WHERE kind='installment_adjust' AND event_key LIKE 'ct_ia:${K1}:%:3:%'`)
  t.check('验收撤销写第 3 期调整事实且保留原验收触发事实（不删除原事实）', adj3 === '1' && one(`SELECT COUNT(*) FROM ct_event WHERE event_key LIKE 'ct_installment_trigger:${K1}:%:3'`) === '1')

  // UI-04-02 事实卡最终展示三节点触发+调整、交付节点
  await gotoProject(page, '/project/milestones', K1_P1)
  await clickByTest(page, 'p4-facts-reload')
  await settle(page, 900)
  const factsText = await page.locator('[data-test="p4-facts-card"]').innerText()
  t.check('事实卡展示 CT-06 三节点触发事实（¥50,000.00 / ¥30,000.00 / ¥15,000.00）', factsText.includes('¥50,000.00') && factsText.includes('¥30,000.00') && factsText.includes('¥15,000.00') && factsText.includes('收款节点触发事实'))
  t.check('事实卡展示调整事实与交付节点事实（不删除原触发事实）', factsText.includes('收款节点调整事实') && factsText.includes('交付节点达成事实'))
  t.check('财务事实卡与页面无财务结论禁用词', !FORBIDDEN_TERMS.some((w) => factsText.includes(w)))
  await scanForbidden(page, 'UI-04-02 最终事实页', t)
  await shot(page, '25-ui04-02-final-facts.png')

  // 禁用能力与归属批次标注（遍历 8 页）
  const pages = [
    ['/project/projects', 'p4-deferred-finance-receivable', 'B4'],
    ['/project/milestones', 'p4-deferred-worklog-audit', 'B4'],
    ['/project/tasks', 'p4-deferred-member-write', 'B3-D-18'],
    ['/project/worklogs', 'p4-wl-audit-disabled', 'B4'],
    ['/project/risks', 'p4-risk-resolve-disabled', 'B4'],
    ['/project/changes', 'p4-deferred-event-publish', 'B3-D-30'],
    ['/project/deliveries', 'p4-del-sign-disabled', 'B3-D-22'],
    ['/project/acceptances', 'p4-handover-receipt-disabled', 'B3-D-20'],
  ]
  let deferredOk = 0
  for (const [p, sel, batch] of pages) {
    await gotoProject(page, p, K1_P1)
    const loc = page.locator(`[data-test="${sel}"]`).first()
    const visible = await loc.isVisible().catch(() => false)
    const disabled = visible ? await loc.isDisabled().catch(() => false) : false
    const html = await page.locator('main, .p4-page').first().innerText().catch(() => '')
    if (visible && disabled && html.includes(batch)) deferredOk += 1
    await scanForbidden(page, `页面 ${p}`, t)
  }
  t.check('8 个后台页面未挂载能力均禁用并注明归属批次（B4/B6/B3-D-xx）', deferredOk === 8, `ok=${deferredOk}/8`)

  // 口径汇总：pm_* 禁止物理外键页、CT-05/CT-06 事实与不建 fin_*
  const finTables = one(`SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name LIKE 'fin\\_%'`)
  const pmTables = one(`SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name LIKE 'pm\\_%'`)
  t.check('18 张 pm_* 表齐备且未建 fin_* 财务表（S2 只写事实）', pmTables === '18' && finTables === '0', `pm=${pmTables} fin=${finTables}`)
  t.check('CT-06 触发事实按节点归类：上线 30,000 / 验收 15,000 / 质保仅待触发', one(`SELECT COUNT(*) FROM ct_event WHERE kind='installment_trigger' AND event_key LIKE 'ct_installment_trigger:${K1}:%:2'`) === '1' && one(`SELECT COUNT(*) FROM ct_event WHERE kind='installment_trigger' AND event_key LIKE 'ct_installment_trigger:${K1}:%:3'`) === '1' && one(`SELECT COUNT(*) FROM ct_event WHERE kind='installment_trigger' AND event_key LIKE 'ct_installment_trigger:${K1}:%:4'`) === '0')

  // ==================== S2 阻断复验 QA-03：非项目成员 project_service A05/A07/A08/A09 全 403 且零业务效果 ====================
  const authCust = seedCustomer('QAAUTH', '合成越权阻断复验客户有限公司')
  const kAuth = await createActiveContractQa('K-AUTH 非成员越权复验合同', authCust)
  const pAuth = await createProjectQa({ contractId: kAuth.contractId, lineId: kAuth.lineId, name: 'P-AUTH 非成员越权复验项目', qty: '2' })
  await driveProjectQa(pAuth, { toReview: false })
  const outPs = seedStaff('outps_s2', 'project_service')
  sql(`UPDATE org_assignment SET manager_id=NULL WHERE employee_id='${outPs.employeeId}'`)
  fixture('QA-03 夹具：outps_s2 角色为 project_service，非 pAuth 经理/成员/管理链上级/部门负责人（org_assignment.manager_id 置 NULL）')
  t.check('QA-03 前置核实 outps_s2 非项目成员且非项目经理', one(`SELECT COUNT(*) FROM pm_member WHERE project_id='${pAuth}' AND employee_id='${outPs.employeeId}'`) === '0' && one(`SELECT manager_id FROM pm_project WHERE id='${pAuth}'`) !== outPs.employeeId)

  const outPsCtx = await realmContext(browser, { realm: 'staff', login: outPs.login })
  const qa03Cases = [
    { edge: 'sm0401-1-a09', label: 'A09 终止', fromStatus: 'running' },
    { edge: 'sm0401-1-a07', label: 'A07 暂停', fromStatus: 'running' },
    { edge: 'sm0401-1-a08', label: 'A08 复工', fromStatus: 'paused' },
    { edge: 'sm0401-1-a05', label: 'A05 验收通过', fromStatus: 'review' },
  ]
  for (const c of qa03Cases) {
    sql(`UPDATE pm_project SET status='${c.fromStatus}' WHERE id='${pAuth}'`)
    const beforeRv = rv('pm_project', pAuth)
    const beforePmEv = one(`SELECT COUNT(*) FROM pm_event WHERE project_id='${pAuth}'`)
    const beforeCtEv = one(`SELECT COUNT(*) FROM ct_event WHERE version_id='${kAuth.versionId}'`)
    const beforeWfConsumed = one(`SELECT COUNT(*) FROM wf_instance WHERE object_id='${pAuth}' AND consumed_by IS NOT NULL`)
    const r = await api(outPsCtx, 'POST', `/api/v1/staff/actions/pm-project/${pAuth}/${c.edge}`, {
      version: beforeRv,
      body: actBody(`非成员 project_service 越权${c.label}尝试`, null, {
        ...(c.edge === 'sm0401-1-a05' ? { conclusion: '越权验收通过' } : {}),
        ...(c.edge === 'sm0401-1-a07' || c.edge === 'sm0401-1-a08' ? { until: '2026-04-30T00:00:00Z' } : {}),
      }),
    })
    fixture(`QA-03 状态夹具：越权尝试 ${c.edge} 前以 SQL 置项目状态为 ${c.fromStatus}（确保若未拦截也处于可执行源状态）`)
    const afterRv = rv('pm_project', pAuth)
    const afterStatus = one(`SELECT status FROM pm_project WHERE id='${pAuth}'`)
    const afterPmEv = one(`SELECT COUNT(*) FROM pm_event WHERE project_id='${pAuth}'`)
    const afterCtEv = one(`SELECT COUNT(*) FROM ct_event WHERE version_id='${kAuth.versionId}'`)
    const afterWfConsumed = one(`SELECT COUNT(*) FROM wf_instance WHERE object_id='${pAuth}' AND consumed_by IS NOT NULL`)
    t.check(`QA-03 非成员 project_service 执行 ${c.label}（${c.edge}）返回 403`, r.status === 403, `HTTP ${r.status} ${r.json?.code || ''}`)
    t.check(`QA-03 ${c.label} 被拒后零业务效果：row_version/status/pm_event/ct_event/审批消费全部不变`, afterRv === beforeRv && afterStatus === c.fromStatus && afterPmEv === beforePmEv && afterCtEv === beforeCtEv && afterWfConsumed === beforeWfConsumed, `rv ${beforeRv}->${afterRv} st=${afterStatus} pmEv ${beforePmEv}->${afterPmEv} ctEv ${beforeCtEv}->${afterCtEv}`)
  }
  t.check('QA-03 四次越权后项目无通过验收轮次、未触发验收分期、无新增分期通知', one(`SELECT COUNT(*) FROM pm_acceptance WHERE project_id='${pAuth}' AND conclusion='passed'`) === '0' && one(`SELECT COUNT(*) FROM ct_event WHERE event_key LIKE 'ct_installment_trigger:${kAuth.contractId}:%:3'`) === '0' && one(`SELECT COUNT(*) FROM ct_event WHERE event_key LIKE 'ct_notify:installment:${kAuth.contractId}:%:3'`) === '0')
  await outPsCtx.close()

  // ==================== S2 阻断复验 QA-04：合同变更 v2 后验收仍触发分期（CT-06）并收口履约待办 ====================
  const chgCust = seedCustomer('QACHG', '合成变更后验收收口客户有限公司')
  const kChg = await createActiveContractQa('K-CHG 合同变更稳定键复验合同', chgCust)
  const l1 = kChg.lineId
  const v1Chg = kChg.versionId
  const pChg = await createProjectQa({ contractId: kChg.contractId, lineId: l1, name: 'P-CHG 变更后验收复验项目', qty: '2' })
  const jobBefore = one(`SELECT state||'|'||line_id FROM ct_delivery_job WHERE action='project' AND business_key='${kChg.contractId}:${v1Chg}' LIMIT 1`)
  t.check('QA-04 变更前已立项：项目类履约待办为 running 且绑定 v1 标的 UUID', jobBefore === `running|${l1}`, jobBefore)

  const chgCreated = await apiOrThrow(salesCtx, 'POST', `/api/v1/staff/contract-versions/${v1Chg}/changes`, {
    version: rv('ct_version', v1Chg),
    body: { kind: 'reduce', delta: '-1000.00', impact: { line_ids: [l1] }, reason: '补充协议减价 1000 元（S2变更后验收回归）' },
  })
  const changeId = chgCreated.change_id
  const chgWf = seedApproval('ct_change', changeId, 'sm0308-1-a03', rv('ct_change', changeId), sales.accountId, adminAccountId)
  const chgSubmit = await apiOrThrow(salesCtx, 'POST', `/api/v1/staff/actions/ct-change/${changeId}/sm0308-1-a01`, {
    version: rv('ct_change', changeId),
    body: actBody('变更送审并核准', chgWf),
  })
  const signEv = seedFile('change-sign-qa04')
  const chgEffect = await apiOrThrow(financeCtx, 'POST', `/api/v1/staff/actions/ct-change/${changeId}/sm0308-1-a04`, {
    version: rv('ct_change', changeId),
    body: { reason: '补充协议生效', evidence_ids: [signEv], approval_id: null },
  })
  const v2Chg = chgEffect.new_version_id
  const l2 = one(`SELECT id FROM ct_line WHERE version_id='${v2Chg}' LIMIT 1`)
  const sk1 = one(`SELECT stable_key FROM ct_line WHERE id='${l1}'`)
  const sk2 = one(`SELECT stable_key FROM ct_line WHERE id='${l2}'`)
  const scopeLineChg = one(`SELECT line_id FROM pm_scope WHERE project_id='${pChg}' AND released_at IS NULL LIMIT 1`)
  t.check('QA-04 合同变更真实生效生成 active v2 新标的 UUID 且 stable_key 不变，项目 pm_scope 仍持旧 v1 UUID（未经 SQL 改写/重跑迁移）', chgSubmit.status === 'signing' && chgEffect.status === 'active' && Boolean(v2Chg) && l2 !== l1 && sk2 === sk1 && scopeLineChg === l1, `v2=${v2Chg} l2=${l2} scopeLine=${scopeLineChg}`)
  t.check('QA-04 变更生效后项目类履约待办仍为 running（未误关闭或丢失）', one(`SELECT state FROM ct_delivery_job WHERE action='project' AND business_key='${kChg.contractId}:${v1Chg}' LIMIT 1`) === 'running')

  const delChg = await driveProjectQa(pChg, { toReview: true })
  const accChgRes = await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/projects/${pChg}/acceptances`, {
    version: rv('pm_project', pChg),
    body: { milestone_id: null, delivery_ids: [delChg], due_on: '2026-02-01' },
  })
  const accChg = accChgRes.acceptance_id
  const chgOfflineFile = seedFile('change-offline-qa04')
  sql(`UPDATE pm_acceptance SET signed_file_id='${chgOfflineFile}', verified_by='${adminEmployeeId}' WHERE id='${accChg}'`)
  fixture('QA-04 SQL 夹具：线下验收凭据 ready 且独立复核人为在职具权限管理员（与集成测试 it_04_08 同构）')
  const chgA05Appr = seedApproval('pm_project', pChg, 'sm0401-1-a05', rv('pm_project', pChg), pm.accountId, adminAccountId)
  const chgPassed = await apiOrThrow(pmApiCtx, 'POST', `/api/v1/staff/actions/pm-project/${pChg}/sm0401-1-a05`, {
    version: rv('pm_project', pChg),
    body: actBody('变更后整体核准通过', chgA05Appr, { conclusion: '变更后核准通过' }),
  })
  t.check('QA-04 变更后项目 025 验收通过成功（status=accepted、轮次 passed）', chgPassed.status === 'accepted' && one(`SELECT conclusion FROM pm_acceptance WHERE id='${accChg}'`) === 'passed')

  const nodeV2 = one(`SELECT COUNT(*) FROM ct_event WHERE version_id='${v2Chg}' AND event_key='pm_node:acceptance:${accChg}:passed'`)
  const nodeAll = one(`SELECT COUNT(*) FROM ct_event WHERE event_key='pm_node:acceptance:${accChg}:passed'`)
  const trigV2Row = JSON.parse(one(`SELECT COALESCE(json_agg(facts)::text,'[]') FROM ct_event WHERE version_id='${v2Chg}' AND kind='installment_trigger' AND (facts->>'installment')='3'`))
  const trigV1Count = one(`SELECT COUNT(*) FROM ct_event WHERE event_key='ct_installment_trigger:${kChg.contractId}:${v1Chg}:3'`)
  t.check('QA-04 验收节点事实与 CT-06 验收分期触发仅落在 active v2 各一次（15,000.00，pm_acceptance），旧 v1 零新增', nodeV2 === '1' && nodeAll === '1' && trigV2Row.length === 1 && Number(trigV2Row[0].amount) === 15000 && trigV2Row[0].trigger_source === 'pm_acceptance' && trigV1Count === '0', JSON.stringify(trigV2Row[0] || {}))

  const notifyV2 = one(`SELECT COUNT(*) FROM ct_event WHERE kind='notify' AND event_key='ct_notify:installment:${kChg.contractId}:${v2Chg}:3'`)
  const todoInst3 = one(`SELECT COUNT(*) FROM desk_todo WHERE object_type='ct_contract' AND object_id='${kChg.contractId}' AND node_key='installment:3'`)
  t.check('QA-04 v2 验收分期通知 ct_notify=1 且第 3 期待办 desk_todo 恰好 1 条', notifyV2 === '1' && todoInst3 === '1', `notify=${notifyV2} todo=${todoInst3}`)
  const jobAfterChg = one(`SELECT state||'|'||(finished_at IS NOT NULL)||'|'||COALESCE(outcome,'') FROM ct_delivery_job WHERE action='project' AND business_key='${kChg.contractId}:${v1Chg}' LIMIT 1`)
  t.check('QA-04 变更后项目通过仍收口合同项目类履约待办（ct_delivery_job.state=done，finished_at 落库）', jobAfterChg.startsWith('done|true|'), jobAfterChg)

  await gotoProject(page, '/project/milestones', pChg)
  await clickByTest(page, 'p4-facts-reload')
  await settle(page, 800)
  await shot(page, '100-s2-contract-change-v2-facts.png')
  await pmUiCtx.close()
})

// ---------------------------------------------------------------------------
// 收尾
// ---------------------------------------------------------------------------
await browser.close()
report.finishedAt = new Date().toISOString()
report.summary.total = report.scenarios.length
report.summary.passed = report.scenarios.filter((s) => s.passed).length
report.summary.failed = report.summary.total - report.summary.passed
const allChecks = report.scenarios.flatMap((s) => s.checks || [])
report.summary.assertions = {
  total: allChecks.length,
  passed: allChecks.filter((c) => c.ok).length,
  failed: allChecks.filter((c) => !c.ok).length,
}
fs.writeFileSync(outJson, JSON.stringify(report, null, 2))
syncEvidenceToShared()
console.log(`\nFINAL SUMMARY: scenarios=${report.summary.total} passed=${report.summary.passed} failed=${report.summary.failed}; assertions=${report.summary.assertions.passed}/${report.summary.assertions.total}; backendDefects=${report.backendDefects.length}`)
console.log(`RESULT_JSON=${outJson}`)
console.log(`SHARED_EVIDENCE_DIR=${SHARED_EVIDENCE_DIR}`)
if (report.summary.failed > 0) process.exitCode = 1
