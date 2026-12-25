#!/usr/bin/env node
/**
 * B3 S1 模块 03 合同管理（UI-03-01～07）真实后端隔离库联调脚本。
 *
 * 前置（由运行方启动，脚本不硬编码工作区路径，全部经环境变量/脚本相对路径解析）：
 *  1) 隔离 PostgreSQL 18（默认 /tmp/b3pg-sock:55434，库 hope_b3_ui，已迁移+bootstrap 管理员）；
 *  2) 真实 hope-api（默认 127.0.0.1:18083，连接 hope_runtime）；
 *  3) admin-web preview（默认 127.0.0.1:15174，代理至 API）；
 *  4) apps/web Nuxt server（默认 127.0.0.1:13001，NUXT_API_BASE_URL 指向 API）。
 *
 * 运行：node apps/admin-web/scripts/e2e-b3.mjs
 * 证据：JSON + 截图写入工作区 artifacts/b3-frontend 并同步 /home/trae/b3-frontend-evidence（B3_EVIDENCE_DIR 可覆盖）。
 * 原则：SQL 夹具仅用于未提供 HTTP 写入口的数据（测试员工/账号/角色绑定、客户与成员、sys_file、商机、跨主体隐藏合同、审批凭单 wf_instance、撤权标记）；
 *       业务对象建档、版本、审批消费、签署双人复核、生效、变更、开放、终止/换版/作废、履约待办与客户只读查阅全部走真实后端与浏览器 UI。
 */
import fs from 'node:fs'
import path from 'node:path'
import {
  ENV,
  OUT_DIR,
  SHOT_DIR,
  SHARED_EVIDENCE_DIR,
  REPO_ROOT,
  api,
  apiOrThrow,
  clickByTest,
  createReportRunner,
  escapeSql,
  fillByTest,
  loadChromium,
  realmContext,
  resetSharedScreenshots,
  selectElOption,
  shot,
  sql,
  syncEvidenceToShared,
  uiLogin,
} from './e2e-b3-helpers.mjs'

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

const report = {
  gitCommit: gitHead,
  gitDirty: Boolean(gitDirty),
  batch: 'B3 S1 前端（PC 后台 UI-03-01～06 + 客户中心 UI-03-07）真实后端隔离库联调',
  branch: process.env.GIT_BRANCH || gitBranch || 'b3/frontend',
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
  summary: { total: 0, passed: 0, failed: 0 },
  fixtures: [],
  backendDefects: [],
  deferredNotes: [],
}

const runScenario = createReportRunner(report, outJson)
const U = () => crypto.randomUUID()

function fixture(desc) {
  report.fixtures.push({ desc, at: new Date().toISOString() })
}

// ---------------------------------------------------------------------------
// 夹具准备（最小 SQL 夹具）
// ---------------------------------------------------------------------------
const adminAccountId = sql(`SELECT id FROM iam_account WHERE login='${escapeSql(ENV.adminLogin)}' LIMIT 1`)
const adminEmployeeId = sql(`SELECT employee_id FROM iam_account WHERE id='${adminAccountId}'`)
const pwdHash = sql(`SELECT pwd_hash FROM iam_account WHERE id='${adminAccountId}'`)
const entityId = sql(`SELECT id FROM sys_entity ORDER BY created_at LIMIT 1`)
const entityCode = sql(`SELECT code FROM sys_entity WHERE id='${entityId}'`)
const siteId = sql(`SELECT id FROM cms_site ORDER BY created_at LIMIT 1`)
const deptId = sql(`SELECT dept_id FROM org_assignment WHERE employee_id='${adminEmployeeId}' AND primary_job LIMIT 1`)
const positionId = sql(`SELECT position_id FROM org_assignment WHERE employee_id='${adminEmployeeId}' AND primary_job LIMIT 1`)
fixture('bootstrap 管理员主体/站点/部门读取')

// 管理员绑定销售主管角色 + 配置管理员由 org_admin 自带的模板配置规则覆盖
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

const mgr2 = seedStaff('mgr2', 'sales_manager')
sql(`UPDATE org_assignment SET manager_id='${mgr2.employeeId}' WHERE employee_id='${adminEmployeeId}' AND primary_job`)
const owner = seedStaff('owner', 'sales')
const finance = seedStaff('finance', 'finance')
const project = seedStaff('project', 'project_service')
const project2 = seedStaff('project2', 'project_service')
const outsider = seedStaff('outsider', 'sales')
const auditor = seedStaff('auditor', 'auditor')
const noaccess = seedStaff('noaccess', 'product_admin')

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
  if (opts.expiredSite) {
    sql(`INSERT INTO iam_member_site (member_id, site_id, starts_at, ends_at) VALUES ('${mem}','${siteId}', now() - interval '2 days', now() - interval '1 day')`)
  } else {
    sql(`INSERT INTO iam_member_site (member_id, site_id, starts_at) VALUES ('${mem}','${siteId}', now())`)
  }
  sql(`INSERT INTO iam_binding (account_id, role_id, member_id, starts_at, granted_by) SELECT '${acc}', r.id, '${mem}', now(), '${adminAccountId}' FROM iam_role r WHERE r.code='customer_member'`)
  fixture(`客户账号/成员夹具 ${label}${opts.expiredSite ? '（站点授权已过期）' : ''}`)
  return { login: label, accountId: acc, memberId: mem }
}

const C1 = seedCustomer('C1', '合成客户企业有限公司')
const C2 = seedCustomer('C2', '合成客户丙有限公司')
const c1sign = seedMember('c1sign', C1)
const c1member = seedMember('c1member', C1)
const c2member = seedMember('c2member', C2)
const c1expired = seedMember('c1expired', C1, { expiredSite: true })
const c1mask = seedMember('c1mask', C1)

function seedRole(realm, code, name) {
  return sql(`INSERT INTO iam_role (realm, code, name, builtin, active) VALUES ('${realm}','${code}','${name}',false,true) RETURNING id`).split('\n')[0].trim()
}
function addFieldRule(roleId, resource, action, fieldModes = null) {
  const fm = fieldModes ? `'${escapeSql(JSON.stringify(fieldModes))}'::jsonb` : `'{}'::jsonb`
  sql(`INSERT INTO iam_rule (role_id, resource, action, effect, scope_kind, scope_spec, field_modes, starts_at) VALUES ('${roleId}','${resource}','${action}','allow','all_authorized','{}'::jsonb,${fm},'2020-01-01T00:00:00Z')`)
}
const fieldRoleId = seedRole('staff', 'b3_field_staff', 'B3 字段策略测试（员工）')
addFieldRule(fieldRoleId, 'ct_contract', 'list', { fields: ['title', 'customer_id'], modes: ['masked', 'hidden'] })
addFieldRule(fieldRoleId, 'ct_contract', 'read', { fields: ['title', 'customer_id'], modes: ['masked', 'hidden'] })
addFieldRule(fieldRoleId, 'ct_contract', 'update')
const versionFieldModes = {
  fields: ['fixed_amount', 'estimated_amount', 'net_amount', 'tax', 'discount', 'revision', 'parties.buyer', 'parties.seller', 'parties.signers'],
  modes: ['masked', 'masked', 'masked', 'masked', 'masked', 'hidden', 'hidden', 'full', 'full'],
}
addFieldRule(fieldRoleId, 'ct_version', 'list', versionFieldModes)
addFieldRule(fieldRoleId, 'ct_version', 'read', versionFieldModes)
addFieldRule(fieldRoleId, 'ct_party_sign', 'list')
addFieldRule(fieldRoleId, 'ct_party_sign', 'read')
const fieldtest = seedStaff('fieldtest', 'b3_field_staff')
const custFieldRoleId = seedRole('customer', 'b3_customer_field', 'B3 字段策略测试（客户）')
addFieldRule(custFieldRoleId, 'ct_contract', 'list', { fields: ['contract_no'], modes: ['masked'] })
addFieldRule(custFieldRoleId, 'ct_contract', 'read', { fields: ['amount', 'title'], modes: ['hidden', 'masked'] })
addFieldRule(custFieldRoleId, 'ct_contract', 'documents', { fields: ['file_id'], modes: ['masked'] })
sql(`INSERT INTO iam_binding (account_id, role_id, member_id, starts_at, granted_by) VALUES ('${c1mask.accountId}','${custFieldRoleId}','${c1mask.memberId}',now(),'${adminAccountId}')`)
fixture('字段策略夹具：b3_field_staff（fieldtest，显式 masked/hidden/full）与 b3_customer_field（c1mask，门户 scope 叠加字段策略）')

function seedFile(label) {
  const id = U()
  sql(`INSERT INTO sys_file (id, logical_no, revision, object_key, original_name, byte_size, media_type, digest, security_class, status, owner_id, created_at, updated_at)
       VALUES ('${id}','F-${label}-${id}',1,'db://files/${id}','${label}.pdf',16,'application/pdf','sha256:test','private','ready','${adminAccountId}',now(),now())`)
  return id
}
const files = {
  template: seedFile('template'),
  signSeller: seedFile('sign-seller'),
  signBuyer: seedFile('sign-buyer'),
  checkEvidence: seedFile('check-evidence'),
  proof: seedFile('proof'),
  changeEvidence: seedFile('change-evidence'),
  jobEvidence: seedFile('job-evidence'),
  deliveryEvidence: seedFile('delivery-evidence'),
}
fixture('sys_file ready 夹具 8 个（模板底稿/签署件/复核依据/生效证明/变更依据/待办凭据）')

const pipelineId = U()
sql(`INSERT INTO crm_pipeline (id, code, revision, name, criteria, enabled, created_at, updated_at) VALUES ('${pipelineId}','P-${pipelineId.slice(0, 6)}',1,'B3 管线','{}'::jsonb,true,now(),now())`)
const openStageId = U()
sql(`INSERT INTO crm_stage (id, pipeline_id, name, sort, probability, required_data, skip_allowed, outcome, created_at, updated_at) VALUES ('${openStageId}','${pipelineId}','跟进',1,0.1,'{}'::jsonb,true,'open',now(),now())`)
const wonStageId = U()
sql(`INSERT INTO crm_stage (id, pipeline_id, name, sort, probability, required_data, skip_allowed, outcome, created_at, updated_at) VALUES ('${wonStageId}','${pipelineId}','赢单',2,1,'{}'::jsonb,true,'won',now(),now())`)
const oppId = U()
sql(`INSERT INTO crm_opportunity (id, code, name, customer_id, kind, stage_id, owner_id, source, expected, probability, state, created_at, updated_at) VALUES ('${oppId}','OPP-${oppId.slice(0, 8)}','B3 商机 O1','${C1}','new','${openStageId}','${owner.employeeId}','quote',100000.00,0.5,'open',now(),now())`)
fixture('商机夹具 O1（C1，expected 100000.00，open 阶段）')
const oppFP = U()
sql(`INSERT INTO crm_opportunity (id, code, name, customer_id, kind, stage_id, owner_id, source, expected, probability, state, created_at, updated_at) VALUES ('${oppFP}','OPP-${oppFP.slice(0, 8)}','B3 首款门槛商机 O-FP','${C1}','new','${openStageId}','${owner.employeeId}','quote',50000.00,0.5,'open',now(),now())`)
fixture('商机夹具 O-FP（C1，expected 50000.00，用于首款门槛负向/夹具正向）')

const entity2 = U()
sql(`INSERT INTO sys_entity (id, code, name, billing, active, created_at, updated_at) VALUES ('${entity2}','E002','第二签约主体','{}'::jsonb,true,now(),now())`)
const hiddenContractId = U()
sql(`INSERT INTO ct_contract (id, contract_no, entity_id, customer_id, owner_id, dept_id, title, kind, source, currency, sign_state, legal_state, delivery_state, created_at, updated_at)
     VALUES ('${hiddenContractId}','HT-E002-HIDDEN-1','${entity2}','${C2}','${outsider.employeeId}','${deptId}','跨主体隐藏合同(E002)','软件销售','直接创建','CNY','unsigned','draft','pending',now(),now())`)
fixture('跨主体隐藏合同 K-E2（entity_id=E002，owner=outsider，仅用于负向隔离断言）')

function seedApproval(resource, objectId, action, sourceVersion, applicantAccountId, decidedByAccountId) {
  const number = `WF-${U().slice(0, 12)}`
  const id = sql(`INSERT INTO wf_instance (number, resource, object_id, source_version, action, applicant_id, state, decided_by, decided_at, created_at, updated_at)
                  VALUES ('${number}','${resource}','${objectId}',${Number(sourceVersion)},'${action}','${applicantAccountId}','approved','${decidedByAccountId}',now(),now(),now()) RETURNING id`).split('\n')[0].trim()
  fixture(`审批单夹具 ${resource}/${action}/v${sourceVersion}（${number}）`)
  return id
}

const rv = (table, id) => Number(sql(`SELECT row_version FROM ${table} WHERE id='${id}'`))
const one = (q) => sql(q)

const browser = await loadChromium().then((c) =>
  c.launch({ headless: true, executablePath: ENV.chromeBin || undefined, args: ['--no-sandbox', '--disable-dev-shm-usage'] }),
)

/** 等待所有 Element Plus 对话框关闭。 */
async function waitDialogsClosed(page) {
  await page
    .waitForFunction(() => Array.from(document.querySelectorAll('.el-dialog')).every((el) => el.offsetParent === null), { timeout: 8000 })
    .catch(() => {})
  await page.waitForTimeout(300)
}

async function visibleDialog(page) {
  const dlg = page.locator('.el-dialog:visible').last()
  await dlg.waitFor({ state: 'visible', timeout: 8000 })
  return dlg
}

/** 提交 B3ActionDialog：支持 reason/approval/evidence/conclusion；遇错误抛出并带 UI 文案。 */
async function submitActionDialog(page, { reason, approval, evidence, conclusion } = {}) {
  const dlg = await visibleDialog(page)
  if (reason !== undefined) await fillByTest(dlg, 'b3-reason', reason)
  if (approval !== undefined) await fillByTest(dlg, 'b3-approval', approval)
  if (evidence !== undefined) await fillByTest(dlg, 'b3-evidence', evidence)
  if (conclusion !== undefined) await fillByTest(dlg, 'b3-conclusion', conclusion)
  await page.waitForTimeout(200)
  const btn = dlg.locator('[data-test="b3-confirm-submit"]').first()
  if (await btn.isDisabled()) {
    const reasonTxt = await dlg.locator('[data-test="b3-confirm-disabled-reason"]').first().innerText().catch(() => '')
    throw new Error(`确认按钮禁用：${reasonTxt}`)
  }
  await btn.click()
  await page.waitForTimeout(650)
  const err = dlg.locator('[data-test="b3-dialog-error"]')
  if ((await err.count()) > 0 && (await err.first().isVisible())) {
    throw new Error(`动作失败：${await err.first().innerText()}`)
  }
  await waitDialogsClosed(page)
  await page.waitForTimeout(350)
}

async function gotoAdmin(page, routePath) {
  await page.goto(`${ENV.uiBase}${routePath}`, { waitUntil: 'networkidle' })
  await page.waitForTimeout(300)
}

function harmless(text) {
  return !/已收款|已到账|已核销|已开票|已逾期|已结清|已付款/.test(text)
}

const FORBIDDEN_KEYS = ['bottom_price', 'approval_comment', 'commission', 'internal_note']

function scanInternal(text) {
  return FORBIDDEN_KEYS.filter((k) => text.includes(k))
}

// 上下文变量（后续场景复用）
const state = {
  templateId: '',
  K1: '',
  V1: '',
  V2: '',
  V3: '',
  oppId,
  change3Id: '',
  signIds: [],
}
let adminUi = null

try {
  // =========================================================================
  // S01 模板登记校验、启用/停用（UI-03-01，SM0301-1）
  // =========================================================================
  adminUi = await uiLogin(browser, { login: ENV.adminLogin })
  {
    const page = adminUi.page
    await runScenario('S01', 'UI-03-01 模板登记变量校验与启用/停用（SM0301-1-A01/A02，C-N02）', { ui: 'UI-03-01' }, async (t) => {
      await gotoAdmin(page, '/contract/templates')
      await t.check('页面标题/编号可见', (await page.locator('h1').innerText()).includes('合同模板库'))
      await clickByTest(page, 'tpl-create')
      const dlg = await visibleDialog(page)
      await fillByTest(dlg, 'tpl-entity', entityId)
      await fillByTest(dlg, 'tpl-code-input', 'TPL-B3-01')
      await fillByTest(dlg, 'tpl-name', '标准软件销售合同模板')
      await fillByTest(dlg, 'tpl-source', files.template)
      await fillByTest(dlg, 'tpl-clause-content-0', '卖方与买方签订本合同')
      await fillByTest(dlg, 'tpl-clause-vars-0', 'bad_var')
      await clickByTest(dlg, 'tpl-submit')
      await page.waitForTimeout(400)
      const formErr = dlg.locator('[data-test="tpl-form-error"]').first()
      await formErr.waitFor({ state: 'visible', timeout: 5000 })
      const errText = await formErr.innerText()
      t.check('非法变量返回 422 03_001_TEMPLATE 并定位变量', errText.includes('变量无效') && errText.includes('bad_var'), errText)

      await fillByTest(dlg, 'tpl-clause-vars-0', 'seller,buyer')
      await clickByTest(dlg, 'tpl-submit')
      await waitDialogsClosed(page)
      await page.locator('[data-test="tpl-table"]').waitFor({ state: 'visible' })
      await page.waitForTimeout(500)
      const rowText = await page.locator('[data-test="tpl-table"]').innerText()
      t.check('登记成功并显示模板行', rowText.includes('TPL-B3-01'))
      const tpl = sql(`SELECT id, active, revision FROM ct_template WHERE code='TPL-B3-01' ORDER BY created_at DESC LIMIT 1`).split('|')
      state.templateId = tpl[0]
      t.check('初始 active=false 停用、revision=1', tpl[1] === 'f' && tpl[2] === '1', tpl.join('|'))

      await clickByTest(page, `tpl-detail-${state.templateId}`)
      await page.locator('[data-test="tpl-detail-card"]').waitFor({ state: 'visible' })
      const detailText = await page.locator('[data-test="tpl-detail-card"]').innerText()
      t.check('详情显示条款与变量', detailText.includes('卖方与买方签订本合同') && detailText.includes('seller'))

      await clickByTest(page, `tpl-action-sm0301-1-a01`)
      await submitActionDialog(page, { reason: '参数及依赖有效，启用模板' })
      await page.waitForTimeout(500)
      t.check('启用后 active=true', sql(`SELECT active FROM ct_template WHERE id='${state.templateId}'`) === 't')
      t.check('详情回读为启用', (await page.locator('[data-test="tpl-detail-card"]').innerText()).includes('启用'))
      await shot(page, '01-templates-enabled.png')

      await clickByTest(page, `tpl-action-sm0301-1-a02`)
      await submitActionDialog(page, { reason: '复核影响范围后停用模板' })
      await page.waitForTimeout(500)
      t.check('停用后 active=false', sql(`SELECT active FROM ct_template WHERE id='${state.templateId}'`) === 'f')
      t.note('停用只禁止新引用，已签合同引用保留；审计/状态凭据由后端写入。')

      await clickByTest(page, `tpl-action-sm0301-1-a01`)
      await submitActionDialog(page, { reason: '恢复启用用于后续合同引用' })
      await page.waitForTimeout(500)
      t.check('重新启用后 active=true', sql(`SELECT active FROM ct_template WHERE id='${state.templateId}'`) === 't')
      const tplEv = sql(`SELECT COUNT(DISTINCT kind) || '|' || COUNT(*) FROM ct_event WHERE template_id='${state.templateId}' AND dimension='template' AND version_id IS NULL AND kind IN ('template_activate','template_deactivate')`).split('|')
      t.check('模板启停落 ct_event（B3-QA-09：template_id 主体、dimension=template、version_id 为空，含 activate/deactivate）', tplEv[0] === '2' && Number(tplEv[1]) >= 3, tplEv.join('|'))
    })
  }

  // =========================================================================
  // S02 权限最小集与越权直访零业务请求（fail-closed，C-F04 / C-I04）
  // =========================================================================
  {
    const noUi = await uiLogin(browser, { login: noaccess.login })
    await runScenario('S02', '权限 fail-closed：无权菜单隐藏、直访 403 零业务请求、只读无写入口、同域范围外不可见、跨主体拒绝', { ui: 'UI-03-02/06/07' }, async (t) => {
      const page = noUi.page
      await page.waitForTimeout(500)
      const menuText = await page.locator('aside').innerText()
      t.check('无合同权限账号菜单不显示「合同管理」', !menuText.includes('合同管理'))
      const reqs = []
      page.on('request', (r) => {
        const u = r.url()
        if (u.includes('/staff/records/ct-') || u.includes('/staff/actions/ct-') || u.includes('/staff/contract')) reqs.push(u)
      })
      await gotoAdmin(page, '/contract/contracts')
      t.check('直访 /contract/contracts 跳转 403', page.url().includes('/403'), page.url())
      await page.waitForTimeout(300)
      t.check('越权直访不发任何合同业务请求', reqs.length === 0, reqs.join(','))
      const titleVisible = await page.locator('body').innerText()
      t.check('403 页面不泄露合同数据', !titleVisible.includes('合同台账及全景'))
      await shot(page, '02-forbidden-zero-request.png')

      // 直接 API 越权
      const noCtx = await realmContext(browser, { realm: 'staff', login: noaccess.login })
      const listResp = await api(noCtx, 'GET', '/api/v1/staff/records/ct-contract')
      t.check('无权限直调合同列表被拒（403）', listResp.status === 403, `HTTP ${listResp.status}`)
      const createResp = await api(noCtx, 'POST', '/api/v1/staff/contracts', { body: { entity_id: entityId, customer_id: C1, title: 'x', kind: '软件销售', source: '直接创建' } })
      t.check('无权限直调起草合同被拒（403）', createResp.status === 403, `HTTP ${createResp.status}`)
      await noCtx.close()
      await noUi.context.close()
    })
  }

  // S03 owner 起草合同 + 主体/商机不一致 + 标题修改（UI-03-02，C-N01/C-I06/C-M05）
  const ownerUi = await uiLogin(browser, { login: owner.login })
  await runScenario('S03', 'UI-03-02 起草合同、商机不一致 409 03_002_PARTY、PATCH 仅提交变更标题（C-N01/C-I06）', { ui: 'UI-03-02' }, async (t) => {
    const page = ownerUi.page
    await gotoAdmin(page, '/contract/contracts')
    await clickByTest(page, 'ct-create')
    let dlg = await visibleDialog(page)
    await fillByTest(dlg, 'ct-entity', entityId)
    await fillByTest(dlg, 'ct-customer', C1)
    await fillByTest(dlg, 'ct-title', 'K1 软件销售合同')
    await fillByTest(dlg, 'ct-kind', '软件销售')
    await fillByTest(dlg, 'ct-source', '直接创建')
    await fillByTest(dlg, 'ct-opp', oppId)
    await clickByTest(dlg, 'ct-submit')
    await waitDialogsClosed(page)
    await page.locator('[data-test="ct-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await page.waitForTimeout(500)
    const detailText = await page.locator('[data-test="ct-detail-card"]').innerText()
    t.check('起草成功并打开全景详情', detailText.includes('K1 软件销售合同'))
    const row = sql(`SELECT id, contract_no, sign_state, legal_state, delivery_state, currency FROM ct_contract WHERE title='K1 软件销售合同' ORDER BY created_at DESC LIMIT 1`).split('|')
    state.K1 = row[0]
    t.check('初始状态 unsigned/draft/pending、币种 CNY、编号非空', row[2] === 'unsigned' && row[3] === 'draft' && row[4] === 'pending' && row[5] === 'CNY' && Boolean(row[1]), row.join('|'))
    t.check('起草不触发商机赢单', sql(`SELECT state FROM crm_opportunity WHERE id='${oppId}'`) === 'open')
    t.check('页面状态带显示未签/草稿/待履约', detailText.includes('未签') && detailText.includes('草稿') && detailText.includes('待履约'))
    await shot(page, '03-contract-draft-detail.png')

    // 主体/商机不一致
    await clickByTest(page, 'ct-create')
    dlg = await visibleDialog(page)
    await fillByTest(dlg, 'ct-entity', entityId)
    await fillByTest(dlg, 'ct-customer', C2)
    await fillByTest(dlg, 'ct-title', '错误主体合同')
    await fillByTest(dlg, 'ct-opp', oppId)
    await clickByTest(dlg, 'ct-submit')
    await page.waitForTimeout(500)
    const formErr = dlg.locator('[data-test="ct-form-error"]').first()
    await formErr.waitFor({ state: 'visible', timeout: 5000 })
    const errTxt = await formErr.innerText()
    t.check('商机与客户不一致 409 03_002_PARTY 保留表单', errTxt.includes('03_002_PARTY'), errTxt)
    t.check('失败未新增合同', sql(`SELECT COUNT(*) FROM ct_contract WHERE title='错误主体合同'`) === '0')
    await dlg.locator('button:has-text("取消编辑")').click()
    await waitDialogsClosed(page)

    // 标题修改（仅 PATCH title）
    let patchBody = ''
    page.on('request', (r) => {
      if (r.method() === 'PATCH' && r.url().includes(`/staff/records/ct-contract/${state.K1}`)) patchBody = r.postData() || ''
    })
    await clickByTest(page, 'ct-title-edit')
    await fillByTest(page, 'ct-title-input', 'K1 软件销售合同（修订标题）')
    await clickByTest(page, 'ct-title-save')
    await page.waitForTimeout(900)
    t.check('标题修改成功并回读', (await page.locator('[data-test="ct-detail-title"]').innerText()) === 'K1 软件销售合同（修订标题）')
    t.check('PATCH 仅提交 title 字段（未回传掩码/其他字段）', JSON.parse(patchBody || '{}').title === 'K1 软件销售合同（修订标题）' && Object.keys(JSON.parse(patchBody || '{}')).length === 1, patchBody)
    t.check('DB 标题已更新', sql(`SELECT title FROM ct_contract WHERE id='${state.K1}'`) === 'K1 软件销售合同（修订标题）')
  })

  // S04 版本编制校验与 412 双栏对照（UI-03-03，C-N03/C-F07）
  await runScenario('S04', 'UI-03-03 版本编制（422 03_003_PLAN 校验→成功）与 412 双栏对照重提', { ui: 'UI-03-03' }, async (t) => {
    const page = ownerUi.page
    await gotoAdmin(page, `/contract/versions?contract_id=${state.K1}`)
    await clickByTest(page, 'ver-create')
    const dlg = await visibleDialog(page)
    await fillByTest(dlg, 'ver-term-amount-0', '90000.00')
    await clickByTest(dlg, 'ver-submit')
    await page.waitForTimeout(400)
    const formErr = dlg.locator('[data-test="ver-form-error"]').first()
    await formErr.waitFor({ state: 'visible', timeout: 5000 })
    const errTxt = await formErr.innerText()
    t.check('分期不平提示 422 03_003_PLAN', errTxt.includes('03_003_PLAN'), errTxt)
    await fillByTest(dlg, 'ver-term-amount-0', '50000.00')
    await clickByTest(dlg, 'ver-submit')
    await waitDialogsClosed(page)
    await page.locator('[data-test="ver-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await page.waitForTimeout(500)
    const txt = await page.locator('[data-test="ver-detail-card"]').innerText()
    t.check('版本详情显示草稿与固定额 100,000.00', txt.includes('草稿') && txt.includes('100,000.00'))
    const vRow = sql(`SELECT id, fixed_amount::text, net_amount::text, tax::text, state FROM ct_version WHERE contract_id='${state.K1}' ORDER BY revision LIMIT 1`).split('|')
    state.V1 = vRow[0]
    t.check('DB 固定额 100000.00 且勾稽 net+tax', vRow[1] === '100000.00' && vRow[4] === 'draft', vRow.join('|'))
    t.check('分期四期合计=100000.00', sql(`SELECT SUM((t->>'amount')::numeric)::text FROM ct_version, jsonb_array_elements(payment_terms) t WHERE id='${state.V1}'`) === '100000.00')
    t.check('标的 1 行', sql(`SELECT COUNT(*) FROM ct_line WHERE version_id='${state.V1}'`) === '1')
    await shot(page, '04-version-detail.png')

    // 412：页面加载后由另一会话改标题抬高 row_version
    await gotoAdmin(page, `/contract/contracts?focus=${state.K1}`)
    await page.locator('[data-test="ct-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await page.waitForTimeout(400)
    const staleRv = rv('ct_contract', state.K1)
    const ownerApi = await realmContext(browser, { realm: 'staff', login: owner.login })
    await apiOrThrow(ownerApi, 'PATCH', `/api/v1/staff/records/ct-contract/${state.K1}`, { body: { title: '服务端最新标题（并发会话）' }, version: staleRv })
    await ownerApi.close()
    t.check('并发会话已抬高 row_version', rv('ct_contract', state.K1) > staleRv)

    await clickByTest(page, 'ct-title-edit')
    await fillByTest(page, 'ct-title-input', 'K1 软件销售合同')
    await clickByTest(page, 'ct-title-save')
    const card = page.locator('[data-test="version-conflict-card"]').first()
    await card.waitFor({ state: 'visible', timeout: 8000 })
    const cardText = await card.innerText()
    t.check('412 展示双栏对照（服务端最新值含并发标题）', cardText.includes('412') && cardText.includes('服务端最新标题（并发会话）'), cardText.slice(0, 300))
    t.check('412 未盲覆盖（DB 仍为服务端最新值）', sql(`SELECT title FROM ct_contract WHERE id='${state.K1}'`) === '服务端最新标题（并发会话）')
    await shot(page, '04b-412-conflict-compare.png')
    await clickByTest(card, 'conflict-confirm-retry')
    await page.waitForTimeout(900)
    t.check('确认后以新 If-Match 重提成功', sql(`SELECT title FROM ct_contract WHERE id='${state.K1}'`) === 'K1 软件销售合同')
    t.check('对照卡片关闭', (await page.locator('[data-test="version-conflict-card"]').count()) === 0)
  })

  // S05 审批挂起（无审批单送审）→ 审批消费连续通过（C-N04 / A3 / B3-D-01）
  await runScenario('S05', '审批口径：版本无审批单送审进入评审挂起；携带已通过审批单消费并连续锁定（A3/B3-D-01）', { ui: 'UI-03-03' }, async (t) => {
    const page = ownerUi.page
    await gotoAdmin(page, `/contract/versions?version_id=${state.V1}`)
    await page.locator('[data-test="ver-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await page.waitForTimeout(400)
    const hint = await page.locator('[data-test="ver-suspend-hint-sm0303-1-a01"]').innerText()
    t.check('送审按钮旁提示未携带审批单进入评审挂起（B5）', hint.includes('挂起') && hint.includes('B5'), hint)
    await clickByTest(page, 'ver-action-sm0303-1-a01')
    const dlg = await visibleDialog(page)
    const dlgHint = await dlg.locator('[data-test="b3-approval-hint"]').innerText()
    t.check('送审弹窗提示评审挂起不伪造通过', dlgHint.includes('挂起') && dlgHint.includes('不会伪造'))
    await submitActionDialog(page, { reason: '送审（未携带审批单）', approval: '' })
    await page.waitForTimeout(700)
    t.check('版本进入 review 评审中（挂起）', sql(`SELECT state FROM ct_version WHERE id='${state.V1}'`) === 'review')
    t.check('页面显示评审挂起提示', await page.locator('[data-test="ver-review-pending"]').isVisible())
    t.check('事件记录 pending=approval_center_b5', sql(`SELECT facts->>'pending' FROM ct_event WHERE event_key='ct_version:${state.V1}:submit:2'`) === 'approval_center_b5')
    await shot(page, '05-version-review-suspend.png')

    // 新版本 V2：携带已通过审批单 → 一次性消费并连续 locked
    await gotoAdmin(page, `/contract/versions?contract_id=${state.K1}`)
    await clickByTest(page, 'ver-create')
    await clickByTest(await visibleDialog(page), 'ver-submit')
    await waitDialogsClosed(page)
    await page.locator('[data-test="ver-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await page.waitForTimeout(500)
    const v2 = one(`SELECT id FROM ct_version WHERE contract_id='${state.K1}' AND revision=2`)
    state.V2 = v2
    t.check('V2 草稿已创建', one(`SELECT state FROM ct_version WHERE id='${v2}'`) === 'draft')
    const appr = seedApproval('ct_version', state.V2, 'sm0303-1-a03', rv('ct_version', state.V2), owner.accountId, adminAccountId)
    await clickByTest(page, 'ver-action-sm0303-1-a01')
    await submitActionDialog(page, { reason: '送审并消费已通过审批单', approval: appr })
    await page.waitForTimeout(700)
    t.check('携带审批单后连续完成送审+通过 → locked', one(`SELECT state FROM ct_version WHERE id='${state.V2}'`) === 'locked')
    t.check('审批单被一次性消费', one(`SELECT consumed_at IS NOT NULL FROM wf_instance WHERE id='${appr}'`) === 't')
    t.check('审批单消费人=提交人', one(`SELECT consumed_by FROM wf_instance WHERE id='${appr}'`) === owner.accountId)
    t.check('页面回读锁定送签', (await page.locator('[data-test="ver-detail-state"]').innerText()).includes('锁定'))
    t.check('ct_event 记录送审+通过两条', one(`SELECT COUNT(*) FROM ct_event WHERE version_id='${v2}' AND kind IN ('version_submit','version_approve')`) === '2')
    await shot(page, '05b-version-locked-approved.png')
  })

  // S06 线下签署登记 + 双人复核同人拦截 + 复核通过 + 齐签（A1，C-A01/C-A03/C-F06）
  await runScenario('S06', 'UI-03-04 双人复核（经办人/登记人自复核 03_011_SIGN_STATE、齐签缺复核 03_015_GUARD）+ 首款门槛（422 03_005_BASIS / B4 未接入阻断 / 夹具正向）', { ui: 'UI-03-04' }, async (t) => {
    const page = ownerUi.page
    await gotoAdmin(page, `/contract/signing?contract_id=${state.K1}`)
    await page.locator('[data-test="sign-version-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await page.waitForTimeout(500)
    t.check('自动加载锁定版本 V2', (await page.locator('[data-test="sign-version-state"]').innerText()).includes('锁定'))
    t.check('电子签约提示禁用说明', (await page.locator('[data-test="sign-esign-hint"]').innerText()).includes('电子签约未启用'))
    t.check('双人复核政策说明含真实错误码 03_011/03_015', (await page.locator('[data-test="sign-dual-policy-note"]').innerText()).includes('03_011_SIGN_STATE') && (await page.locator('[data-test="sign-dual-policy-note"]').innerText()).includes('03_015_GUARD'))
    const ownerApiMask = await realmContext(browser, { realm: 'staff', login: owner.login })
    const v2Masked = await apiOrThrow(ownerApiMask, 'GET', `/api/v1/staff/records/ct-version/${state.V2}`)
    t.check('真实后端默认掩码：parties.signers 为甲**/乙**，seller/buyer 与 fixed_amount 明文', JSON.stringify(v2Masked.parties?.signers) === JSON.stringify(['甲**', '乙**']) && v2Masked.parties?.seller === '本方签约主体' && v2Masked.parties?.buyer === '客户签约主体' && v2Masked.fixed_amount === '100000.00', JSON.stringify(v2Masked.parties))

    // 甲方：由合同经办人 owner 登记
    await clickByTest(page, 'sign-register')
    let dlg = await visibleDialog(page)
    await fillByTest(dlg, 'sign-signer', '甲方法定代表人')
    await fillByTest(dlg, 'sign-signed-at', '2026-01-05T10:00')
    await fillByTest(dlg, 'sign-evidence', files.signSeller)
    await clickByTest(dlg, 'sign-submit')
    await waitDialogsClosed(page)
    await page.waitForTimeout(700)
    const signSeller = one(`SELECT id FROM ct_party_sign WHERE version_id='${state.V2}' AND side='seller' ORDER BY attempt DESC LIMIT 1`)
    state.signIds.push(signSeller)
    t.check('甲方签署记录为已签且首签驱动 sign_state=partial', one(`SELECT status FROM ct_party_sign WHERE id='${signSeller}'`) === 'signed' && one(`SELECT sign_state FROM ct_contract WHERE id='${state.K1}'`) === 'partial')
    t.check('登记人 registered_by=owner 员工', one(`SELECT registered_by FROM ct_party_sign WHERE id='${signSeller}'`) === owner.employeeId)
    const sMasked = await apiOrThrow(ownerApiMask, 'GET', `/api/v1/staff/records/ct-party-sign/${signSeller}`)
    t.check('真实后端默认掩码：ct_party_sign.signer 为甲**（非明文），evidence_id 明文', sMasked.signer === '甲**' && sMasked.evidence_id === files.signSeller && one(`SELECT signer FROM ct_party_sign WHERE id='${signSeller}'`) === '甲方法定代表人', `${sMasked.signer} / ${sMasked.evidence_id}`)
    t.check('签署表 UI 按后端掩码渲染甲**且不显示明文签署人', (await page.locator('[data-test="sign-table"]').innerText()).includes('甲**') && !(await page.locator('[data-test="sign-table"]').innerText()).includes('甲方法定代表人'))

    // 经办人自复核：前端禁用并显示真实错误码 + 服务端 409 03_011_SIGN_STATE
    const approveBtn = page.locator(`[data-test="sign-decision-approve-${signSeller}"]`).first()
    t.check('经办人复核核准按钮禁用', await approveBtn.isDisabled())
    const ownerReason = await page.locator(`[data-test="sign-dual-reason-${signSeller}"]`).first().innerText()
    t.check('经办人自复核禁用原因显示真实错误码 03_011_SIGN_STATE', ownerReason.includes('合同经办人') && ownerReason.includes('03_011_SIGN_STATE'), ownerReason)
    const ownerApi = await realmContext(browser, { realm: 'staff', login: owner.login })
    const selfCheck = await api(ownerApi, 'POST', `/api/v1/staff/signatures/${signSeller}/checks`, {
      body: { decision: 'approve', evidence_id: files.checkEvidence, reason: '同人尝试复核' },
      version: rv('ct_party_sign', signSeller),
    })
    t.check('经办人自复核绕过前端直调被拒 409 03_011_SIGN_STATE', selfCheck.status === 409 && selfCheck.json?.code === '03_011_SIGN_STATE', `HTTP ${selfCheck.status} ${selfCheck.json?.code}`)
    t.check('拒绝后 checked_by 仍为空', one(`SELECT COALESCE(checked_by::text,'') FROM ct_party_sign WHERE id='${signSeller}'`) === '')
    await ownerApi.close()

    // 另一员工（admin）核准甲方
    const reviewerUi = await uiLogin(browser, { login: ENV.adminLogin })
    const rPage = reviewerUi.page
    await gotoAdmin(rPage, `/contract/signing?version_id=${state.V2}`)
    await rPage.locator('[data-test="sign-table"]').waitFor({ state: 'visible', timeout: 10000 })
    await rPage.waitForTimeout(400)
    await clickByTest(rPage, `sign-decision-approve-${signSeller}`)
    await submitActionDialog(rPage, { reason: '线下签署件与审批版本一致，复核通过', evidence: files.checkEvidence })
    await rPage.waitForTimeout(700)
    t.check('另一员工复核通过 checked_by=admin', one(`SELECT COALESCE(checked_by::text,'') FROM ct_party_sign WHERE id='${signSeller}'`) === adminEmployeeId)

    // 乙方：由非经办人 admin 登记（登记人 ≠ 经办人），随后 admin 自复核被拒
    await clickByTest(rPage, 'sign-register')
    dlg = await visibleDialog(rPage)
    await selectElOption(rPage, dlg, 'sign-side', '乙方')
    await fillByTest(dlg, 'sign-signer', '乙方法定代表人')
    await fillByTest(dlg, 'sign-signed-at', '2026-01-05T11:00')
    await fillByTest(dlg, 'sign-evidence', files.signBuyer)
    await clickByTest(dlg, 'sign-submit')
    await waitDialogsClosed(rPage)
    await rPage.waitForTimeout(700)
    const signBuyer = one(`SELECT id FROM ct_party_sign WHERE version_id='${state.V2}' AND side='buyer' ORDER BY attempt DESC LIMIT 1`)
    state.signIds.push(signBuyer)
    t.check('乙方由非经办人 admin 登记：registered_by=admin 且 signer 原文入库', one(`SELECT registered_by FROM ct_party_sign WHERE id='${signBuyer}'`) === adminEmployeeId && one(`SELECT signer FROM ct_party_sign WHERE id='${signBuyer}'`) === '乙方法定代表人')
    const adminSelfBtn = rPage.locator(`[data-test="sign-decision-approve-${signBuyer}"]`).first()
    t.check('登记人（非经办人）自复核按钮禁用', await adminSelfBtn.isDisabled())
    const adminSelfReason = await rPage.locator(`[data-test="sign-dual-reason-${signBuyer}"]`).first().innerText()
    t.check('登记人自复核禁用原因显示真实错误码 03_011_SIGN_STATE', adminSelfReason.includes('签署登记人') && adminSelfReason.includes('03_011_SIGN_STATE'), adminSelfReason)
    const adminCtx = await realmContext(browser, { realm: 'staff', login: ENV.adminLogin })
    const regSelfCheck = await api(adminCtx, 'POST', `/api/v1/staff/signatures/${signBuyer}/checks`, {
      body: { decision: 'approve', evidence_id: files.checkEvidence, reason: '登记人自复核尝试' },
      version: rv('ct_party_sign', signBuyer),
    })
    t.check('登记人（非经办人）自复核绕过前端直调被拒 409 03_011_SIGN_STATE，checked_by 仍为空', regSelfCheck.status === 409 && regSelfCheck.json?.code === '03_011_SIGN_STATE' && one(`SELECT COALESCE(checked_by::text,'') FROM ct_party_sign WHERE id='${signBuyer}'`) === '' && one(`SELECT status FROM ct_party_sign WHERE id='${signBuyer}'`) === 'signed', `HTTP ${regSelfCheck.status} ${regSelfCheck.json?.code}`)

    // 齐签前缺复核：UI 禁用（03_015_GUARD）+ 服务端拒绝
    await clickByTest(page, 'sign-search')
    await page.waitForTimeout(700)
    const qianReason = await page.locator('[data-test="sign-contract-reason-sm0302-1-a02"]').first().innerText()
    t.check('齐签前缺复核：UI 齐签按钮禁用并显示 03_015_GUARD', (await page.locator('[data-test="sign-contract-sm0302-1-a02"]').first().isDisabled()) && qianReason.includes('03_015_GUARD'), qianReason)
    await shot(page, '06b-qianqian-blocked-dual-review.png')
    const qianApi = await api(ownerApiMask, 'POST', `/api/v1/staff/actions/ct-contract/${state.K1}/sm0302-1-a02`, { body: { reason: '缺复核尝试齐签' } })
    t.check('齐签缺复核直调被拒 409 03_015_GUARD，sign_state 仍 partial', qianApi.status === 409 && qianApi.json?.code === '03_015_GUARD' && one(`SELECT sign_state FROM ct_contract WHERE id='${state.K1}'`) === 'partial', `HTTP ${qianApi.status} ${qianApi.json?.code}`)

    // 另一名复核人 mgr2 核准乙方
    const mgr2Ui = await uiLogin(browser, { login: mgr2.login })
    const m2Page = mgr2Ui.page
    await gotoAdmin(m2Page, `/contract/signing?version_id=${state.V2}`)
    await m2Page.locator('[data-test="sign-table"]').waitFor({ state: 'visible', timeout: 10000 })
    await m2Page.waitForTimeout(400)
    await clickByTest(m2Page, `sign-decision-approve-${signBuyer}`)
    await submitActionDialog(m2Page, { reason: '乙方签署件与审批版本一致，另一员工复核通过', evidence: files.checkEvidence })
    await m2Page.waitForTimeout(700)
    t.check('另一员工 mgr2 复核通过 checked_by=mgr2', one(`SELECT COALESCE(checked_by::text,'') FROM ct_party_sign WHERE id='${signBuyer}'`) === mgr2.employeeId)
    t.check('双方签署记录均 signed 且复核人为非经办人（admin/mgr2）', one(`SELECT COUNT(*) FROM ct_party_sign WHERE version_id='${state.V2}' AND status='signed' AND checked_by IN ('${adminEmployeeId}','${mgr2.employeeId}')`) === '2')
    await shot(m2Page, '06-signing-dual-review.png')

    // 齐签（复核齐备后）
    await clickByTest(page, 'sign-search')
    await page.waitForTimeout(700)
    t.check('双方复核齐备后齐签按钮启用', !(await page.locator('[data-test="sign-contract-sm0302-1-a02"]').first().isDisabled()))
    await clickByTest(page, 'sign-contract-sm0302-1-a02')
    await submitActionDialog(page, { reason: '双方线下签署件均已复核一致，确认签齐' })
    await page.waitForTimeout(700)
    t.check('齐签后 sign_state=signed 且 signed_on 非空', one(`SELECT sign_state FROM ct_contract WHERE id='${state.K1}'`) === 'signed' && one(`SELECT signed_on IS NOT NULL FROM ct_contract WHERE id='${state.K1}'`) === 't')
    t.check('签齐后法律状态仍 draft（不自动生效/赢单）', one(`SELECT legal_state FROM ct_contract WHERE id='${state.K1}'`) === 'draft' && one(`SELECT state FROM crm_opportunity WHERE id='${oppId}'`) === 'open')
    t.check('页面状态带回读签齐', (await page.locator('[data-test="sign-band-signed"], [data-test="sign-band-sign"]').first().innerText()).includes('签齐') || (await page.locator('body').innerText()).includes('签齐'))
    await shot(page, '06c-signed-pending-effect.png')

    // ================= B3-QA-02 首款门槛（独立合同 K-FP） =================
    const ownerApi2 = await realmContext(browser, { realm: 'staff', login: owner.login })
    const kfpRes = await apiOrThrow(ownerApi2, 'POST', '/api/v1/staff/contracts', { body: { entity_id: entityId, customer_id: C1, title: 'K-FP 首款门槛测试合同', kind: '软件销售', source: '直接创建', opportunity_id: oppFP } })
    const KFP = kfpRes.contract_id
    const fpBody = {
      parties: { seller: '本方签约主体', buyer: '客户签约主体', signers: ['甲方法定代表人', '乙方法定代表人'] },
      lines: [{ stable_key: U(), title: '标准版授权', pricing: '固定', unit: '套', qty: '1', unit_price: '50000.00', tax_rate: '0.06', work_scope: { scope: '标准版授权' } }],
      effective_rule: { mode: 'all', events: ['first_payment'], first_amount: '50000.00' },
      payment_terms: [{ installment: 1, amount: '50000.00', trigger: '生效', term_days: 0 }],
      service_terms: { start_event: 'acceptance', months: 12 },
    }
    const fpVer = await apiOrThrow(ownerApi2, 'POST', `/api/v1/staff/contracts/${KFP}/versions`, { body: fpBody, version: rv('ct_contract', KFP) })
    const vFP = fpVer.version_id
    const apprFp = seedApproval('ct_version', vFP, 'sm0303-1-a03', 1, owner.accountId, adminAccountId)
    await apiOrThrow(ownerApi2, 'POST', `/api/v1/staff/actions/ct-version/${vFP}/sm0303-1-a01`, { body: { reason: '首款门槛合同送审并消费审批', approval_id: apprFp } })
    const regS = await apiOrThrow(ownerApi2, 'POST', `/api/v1/staff/contract-versions/${vFP}/signatures`, { body: { side: 'seller', signer: '甲方法定代表人', channel: 'offline', evidence_id: files.signSeller, signed_at: '2026-01-05T10:00:00+08:00' }, version: rv('ct_version', vFP) })
    const regB = await apiOrThrow(ownerApi2, 'POST', `/api/v1/staff/contract-versions/${vFP}/signatures`, { body: { side: 'buyer', signer: '乙方法定代表人', channel: 'offline', evidence_id: files.signBuyer, signed_at: '2026-01-05T11:00:00+08:00' }, version: rv('ct_version', vFP) })
    await apiOrThrow(adminCtx, 'POST', `/api/v1/staff/signatures/${regS.signature_id}/checks`, { body: { decision: 'approve', evidence_id: files.checkEvidence, reason: '复核通过' }, version: rv('ct_party_sign', regS.signature_id) })
    await apiOrThrow(adminCtx, 'POST', `/api/v1/staff/signatures/${regB.signature_id}/checks`, { body: { decision: 'approve', evidence_id: files.checkEvidence, reason: '复核通过' }, version: rv('ct_party_sign', regB.signature_id) })
    await apiOrThrow(ownerApi2, 'POST', `/api/v1/staff/actions/ct-contract/${KFP}/sm0302-1-a02`, { body: { reason: '双方复核一致，齐签' } })
    const apprPendFp = seedApproval('ct_contract', KFP, 'sm0302-2-a01', rv('ct_contract', KFP), owner.accountId, adminAccountId)
    await apiOrThrow(ownerApi2, 'POST', `/api/v1/staff/actions/ct-contract/${KFP}/sm0302-2-a01`, { body: { reason: '签齐且版本核准，进入待生效', approval_id: apprPendFp } })
    t.check('K-FP 到待生效且生效条件仅首款 first_payment', one(`SELECT legal_state FROM ct_contract WHERE id='${KFP}'`) === 'pending' && one(`SELECT effective_rule->'events'->>0 FROM ct_version WHERE id='${vFP}'`) === 'first_payment')

    const evNoReceipt = await api(ownerApi2, 'POST', `/api/v1/staff/contract-versions/${vFP}/evidence`, { body: { condition_key: 'first_payment', proof_id: files.proof }, version: rv('ct_version', vFP) })
    t.check('首款缺 receipt_id → 422 03_005_BASIS（不写入依据、不 ready）', evNoReceipt.status === 422 && evNoReceipt.json?.code === '03_005_BASIS' && (evNoReceipt.json?.message || '').includes('receipt_id') && one(`SELECT COUNT(*) FROM ct_effect_basis WHERE version_id='${vFP}'`) === '0', `HTTP ${evNoReceipt.status} ${evNoReceipt.json?.code} ${evNoReceipt.json?.message}`)
    const evNoB4 = await api(ownerApi2, 'POST', `/api/v1/staff/contract-versions/${vFP}/evidence`, { body: { condition_key: 'first_payment', proof_id: files.proof, receipt_id: U() }, version: rv('ct_version', vFP) })
    t.check('B4 fin_claim 未接入 → 422 03_005_BASIS（不伪造正向/不 ready）', evNoB4.status === 422 && evNoB4.json?.code === '03_005_BASIS' && (evNoB4.json?.message || '').includes('fin_claim') && one(`SELECT COUNT(*) FROM ct_effect_basis WHERE version_id='${vFP}'`) === '0', `HTTP ${evNoB4.status} ${evNoB4.json?.message}`)
    const finCtx = await realmContext(browser, { realm: 'staff', login: finance.login })
    const effBlocked = await api(finCtx, 'POST', `/api/v1/staff/actions/ct-contract/${KFP}/sm0302-2-a03`, { body: { reason: '首款未满足尝试生效' } })
    t.check('首款未满足时生效被拒 409 03_019_GUARD，合同仍 pending、商机未成交、未生成待办', effBlocked.status === 409 && effBlocked.json?.code === '03_019_GUARD' && one(`SELECT legal_state FROM ct_contract WHERE id='${KFP}'`) === 'pending' && one(`SELECT state FROM crm_opportunity WHERE id='${oppFP}'`) === 'open' && one(`SELECT COUNT(*) FROM ct_delivery_job j JOIN ct_line l ON l.id=j.line_id JOIN ct_version v ON v.id=l.version_id WHERE v.contract_id='${KFP}'`) === '0', `HTTP ${effBlocked.status} ${effBlocked.json?.code}`)

    const finUi = await uiLogin(browser, { login: finance.login })
    const fPage = finUi.page
    await gotoAdmin(fPage, `/contract/signing?contract_id=${KFP}`)
    await fPage.locator('[data-test="sign-version-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await fPage.waitForTimeout(600)
    const gateText = await fPage.locator('[data-test="sign-first-payment-gate"]').innerText()
    t.check('首款门槛 UI 提示真实码 422 03_005_BASIS、B4 未接入阻断且不可生效', gateText.includes('03_005_BASIS') && gateText.includes('B4 未接入') && gateText.includes('不可生效'), gateText.slice(0, 160))
    t.check('生效按钮禁用并显示首款阻断原因（不显示可生效）', (await fPage.locator('[data-test="sign-contract-sm0302-2-a03"]').first().isDisabled()) && (await fPage.locator('[data-test="sign-contract-reason-sm0302-2-a03"]').innerText()).includes('03_005_BASIS'))
    await clickByTest(fPage, 'sign-verify-evidence')
    const evDlg = await visibleDialog(fPage)
    await fPage.waitForTimeout(200)
    const blockNote = evDlg.locator('[data-test="sign-first-payment-block"]')
    t.check('核验弹窗首款提示 422 03_005_BASIS 且不显示可生效', (await blockNote.isVisible()) && (await blockNote.innerText()).includes('03_005_BASIS'))
    await fillByTest(evDlg, 'sign-evidence-proof', files.proof)
    await clickByTest(evDlg, 'sign-evidence-submit')
    await fPage.waitForTimeout(600)
    const evErr = evDlg.locator('[data-test="sign-evidence-error"]')
    await evErr.waitFor({ state: 'visible', timeout: 5000 })
    const evErrText = await evErr.innerText()
    t.check('UI 核验缺 receipt_id 展示真实 422 03_005_BASIS', evErrText.includes('03_005_BASIS'), evErrText)
    await shot(fPage, '06d-first-payment-blocked.png')
    await evDlg.locator('button:has-text("取消")').first().click()
    await waitDialogsClosed(fPage)

    // B4 夹具（隔离库临时表；B4 真实链路仍标跨批未验）
    sql(`CREATE TABLE fin_claim (id uuid PRIMARY KEY, receipt_id uuid NOT NULL, customer_id uuid NOT NULL, contract_id uuid, amount numeric(20,2) NOT NULL, status varchar(20) NOT NULL); GRANT SELECT, INSERT, UPDATE, DELETE ON fin_claim TO hope_runtime;`)
    fixture('B4 夹具：隔离库临时建 fin_claim 表（仅验证合同侧首款门槛归属/金额/认证；B4 真实链路跨批未验）')
    const claimId = U()
    sql(`INSERT INTO fin_claim (id, receipt_id, customer_id, contract_id, amount, status) VALUES ('${claimId}','${U()}','${C2}','${KFP}',50000.00,'approved')`)
    const claimWrongCust = await api(ownerApi2, 'POST', `/api/v1/staff/contract-versions/${vFP}/evidence`, { body: { condition_key: 'first_payment', proof_id: files.proof, receipt_id: claimId }, version: rv('ct_version', vFP) })
    t.check('首款认领归属客户不符 → 422 03_005_BASIS', claimWrongCust.status === 422 && claimWrongCust.json?.code === '03_005_BASIS' && (claimWrongCust.json?.message || '').includes('归属客户'), `HTTP ${claimWrongCust.status} ${claimWrongCust.json?.message}`)
    sql(`UPDATE fin_claim SET customer_id='${C1}', amount=40000.00 WHERE id='${claimId}'`)
    const claimShort = await api(ownerApi2, 'POST', `/api/v1/staff/contract-versions/${vFP}/evidence`, { body: { condition_key: 'first_payment', proof_id: files.proof, receipt_id: claimId }, version: rv('ct_version', vFP) })
    t.check('首款认领金额不足 → 422 03_005_BASIS', claimShort.status === 422 && claimShort.json?.code === '03_005_BASIS' && (claimShort.json?.message || '').includes('金额不足'), `HTTP ${claimShort.status} ${claimShort.json?.message}`)
    sql(`UPDATE fin_claim SET amount=50000.00 WHERE id='${claimId}'`)
    const evOk = await apiOrThrow(ownerApi2, 'POST', `/api/v1/staff/contract-versions/${vFP}/evidence`, { body: { condition_key: 'first_payment', proof_id: files.proof, receipt_id: claimId }, version: rv('ct_version', vFP) })
    t.check('B4 夹具有效认领（approved/归属/金额满足）→ ready=true 且依据写入 claim_id', evOk.ready === true && one(`SELECT claim_id FROM ct_effect_basis WHERE version_id='${vFP}' AND condition_key='first_payment'`) === claimId, JSON.stringify(evOk))
    await apiOrThrow(finCtx, 'POST', `/api/v1/staff/actions/ct-contract/${KFP}/sm0302-2-a03`, { body: { reason: '首款门槛满足（B4 夹具），确认生效' } })
    t.check('首款门槛满足后生效 active，商机 won 且 won_amount=50000.00，生成履约待办', one(`SELECT legal_state FROM ct_contract WHERE id='${KFP}'`) === 'active' && one(`SELECT state || '|' || won_amount::text FROM crm_opportunity WHERE id='${oppFP}'`) === 'won|50000.00' && Number(one(`SELECT COUNT(*) FROM ct_delivery_job j JOIN ct_line l ON l.id=j.line_id JOIN ct_version v ON v.id=l.version_id WHERE v.contract_id='${KFP}'`)) >= 1)
    sql(`DROP TABLE fin_claim`)
    await finCtx.close()
    await finUi.context.close()
    await ownerApi2.close()
    await ownerApiMask.close()
    await reviewerUi.context.close()
    await mgr2Ui.context.close()
    await adminCtx.close()
  })

  // S07 待生效 A3 禁用与审批消费 → 生效（商机赢单/分期事实/A4）→ 428 刷新重取
  await runScenario('S07', '待生效缺审批凭据禁用（A3）→ 审批消费 → 生效触发赢单/待办/分期事实（A4）→ 428 刷新重取', { ui: 'UI-03-04/02' }, async (t) => {
    const page = ownerUi.page
    await gotoAdmin(page, `/contract/signing?version_id=${state.V2}`)
    await page.locator('[data-test="sign-version-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await page.waitForTimeout(400)
    await clickByTest(page, 'sign-contract-sm0302-2-a01')
    let dlg = await visibleDialog(page)
    const disabledReason = await dlg.locator('[data-test="b3-confirm-disabled-reason"]').first().innerText()
    const confirmDisabled = await dlg.locator('[data-test="b3-confirm-submit"]').first().isDisabled()
    t.check('缺审批凭据时待生效按钮保留禁用并紧邻显示原因', confirmDisabled && disabledReason.includes('缺少已通过审批单'), disabledReason)
    await shot(page, '07-approval-required-disabled.png')
    const apprPending = seedApproval('ct_contract', state.K1, 'sm0302-2-a01', rv('ct_contract', state.K1), owner.accountId, adminAccountId)
    await submitActionDialog(page, { reason: '签齐且版本核准，携带审批单进入待生效', approval: apprPending })
    await page.waitForTimeout(700)
    t.check('待生效成功 legal_state=pending', one(`SELECT legal_state FROM ct_contract WHERE id='${state.K1}'`) === 'pending')
    t.check('页面状态带回读待生效', (await page.locator('[data-test="sign-band-legal"]').innerText()).includes('待生效'))

    // 生效（finance，核验人）
    const financeUi = await uiLogin(browser, { login: finance.login })
    const fPage = financeUi.page
    await gotoAdmin(fPage, `/contract/signing?contract_id=${state.K1}`)
    await fPage.locator('[data-test="sign-version-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await fPage.waitForTimeout(500)
    await clickByTest(fPage, 'sign-contract-sm0302-2-a03')
    await submitActionDialog(fPage, { reason: '签齐且生效条件满足，确认生效' })
    await fPage.waitForTimeout(800)
    t.check('生效后 legal_state=active、active_revision=2、effective_at 非空', one(`SELECT legal_state FROM ct_contract WHERE id='${state.K1}'`) === 'active' && one(`SELECT active_revision FROM ct_contract WHERE id='${state.K1}'`) === '2' && one(`SELECT effective_at IS NOT NULL FROM ct_contract WHERE id='${state.K1}'`) === 't')
    t.check('首次生效触发商机赢单（won）且仅一次', one(`SELECT state FROM crm_opportunity WHERE id='${oppId}'`) === 'won' && one(`SELECT COUNT(*) FROM ct_event WHERE version_id='${state.V2}' AND kind='effect'`) === '1')
    t.check('生效生成履约待办', Number(one(`SELECT COUNT(*) FROM ct_delivery_job j JOIN ct_line l ON l.id=j.line_id WHERE l.version_id='${state.V2}'`)) >= 1)
    t.check('生效期次写入 installment_trigger 事实（不建应收）', Number(one(`SELECT COUNT(*) FROM ct_event WHERE version_id='${state.V2}' AND kind='installment_trigger'`)) >= 1)
    await shot(fPage, '07b-effect-active.png')

    // 幂等重复生效（同键同参）不重复计赢单/待办
    const finCtx = await realmContext(browser, { realm: 'staff', login: finance.login })
    const jobsBefore = one(`SELECT COUNT(*) FROM ct_delivery_job`)
    const idem = `b3-repeat-effect-${state.K1}`
    const verCountBefore = one(`SELECT COUNT(*) FROM ct_version`)
    const rep = await api(finCtx, 'POST', `/api/v1/staff/actions/ct-contract/${state.K1}/sm0302-2-a03`, { body: { reason: '重复确认生效（幂等重放）' }, idemKey: idem })
    t.check('重复生效返回 repeated=true 且状态仍 active', rep.status === 200 && rep.data?.repeated === true && rep.data?.legal_state === 'active', JSON.stringify({ status: rep.status, repeated: rep.data?.repeated, legal_state: rep.data?.legal_state }))
    t.check('重复生效不重复生成事件/待办/版本', one(`SELECT COUNT(*) FROM ct_event WHERE version_id='${state.V2}' AND kind='effect'`) === '1' && one(`SELECT COUNT(*) FROM ct_delivery_job`) === jobsBefore && one(`SELECT COUNT(*) FROM ct_version`) === verCountBefore)

    // 428 / 412 直调服务端语义（project_service 具备交付启动动作权限）
    const projCtx = await realmContext(browser, { realm: 'staff', login: project.login })
    const noMatch = await api(projCtx, 'POST', `/api/v1/staff/actions/ct-contract/${state.K1}/sm0302-3-a01`, { body: { reason: '无 If-Match' }, noIfMatch: true })
    t.check('缺 If-Match 动作返回 428 VERSION_REQUIRED', noMatch.status === 428 && noMatch.json?.code === 'VERSION_REQUIRED', `HTTP ${noMatch.status} ${noMatch.json?.code}`)
    const stale = await api(projCtx, 'POST', `/api/v1/staff/actions/ct-contract/${state.K1}/sm0302-3-a01`, { body: { reason: '旧 If-Match' }, version: 999 })
    t.check('旧 If-Match 动作返回 412 STALE_VERSION', stale.status === 412 && stale.json?.code === 'STALE_VERSION', `HTTP ${stale.status} ${stale.json?.code}`)
    await projCtx.close()
    await finCtx.close()

    // A4 展示口径（合同全景页）
    await gotoAdmin(fPage, `/contract/contracts?focus=${state.K1}`)
    await fPage.locator('[data-test="ct-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await fPage.waitForTimeout(500)
    const pageText = await fPage.locator('body').innerText()
    t.check('A4 展示生效节点已触发（合同侧事实）', pageText.includes('生效节点已触发'))
    t.check('A4 派生状态显示未接入（B4/S2）', pageText.includes('—（财务模块 B4 未接入）') && pageText.includes('—（项目 S2 未接入）'))
    const html = await fPage.content()
    t.check('页面正文与 HTML 均不含已收款/已到账/已核销/已开票等结论', harmless(pageText) && harmless(html))
    t.check('收款/开票区不出现假 0.00 进度', !(await fPage.locator('[data-test="ct-derived-payment"]').innerText()).includes('0.00'))
    await shot(fPage, '07c-a4-contract-panorama.png')
    await financeUi.context.close()

    // 428 UI 刷新重取：项目员工在真实后端上收到 428（浏览器路由注入仅剥离一次 If-Match 头），点击刷新重取后成功启动履约
    const projectUi = await uiLogin(browser, { login: project.login })
    const pPage = projectUi.page
    await gotoAdmin(pPage, `/contract/contracts?focus=${state.K1}`)
    await pPage.locator('[data-test="ct-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await pPage.waitForTimeout(500)
    let stripped = 0
    await pPage.route('**/api/v1/staff/actions/ct-contract/*/sm0302-3-a01', async (route) => {
      if (stripped === 0) {
        stripped += 1
        const headers = { ...route.request().headers() }
        delete headers['if-match']
        await route.continue({ headers })
        return
      }
      await route.continue()
    })
    await clickByTest(pPage, 'ct-action-sm0302-3-a01')
    await submitActionDialog(pPage, { reason: '启动履约（首次缺 If-Match 触发 428）' })
    await pPage.waitForTimeout(700)
    const refreshCard = pPage.locator('[data-test="version-refresh-card"]').first()
    await refreshCard.waitFor({ state: 'visible', timeout: 8000 })
    t.check('UI 对 428 展示刷新重取卡片', (await refreshCard.innerText()).includes('428'))
    t.check('428 未改动合同状态', one(`SELECT delivery_state FROM ct_contract WHERE id='${state.K1}'`) === 'pending')
    await shot(pPage, '08-428-refresh-required.png')
    await clickByTest(refreshCard, 'version-refresh-retry')
    await pPage.waitForTimeout(1000)
    t.check('刷新重取最新版本后重试成功 → delivery_state=running', one(`SELECT delivery_state FROM ct_contract WHERE id='${state.K1}'`) === 'running')
    await pPage.unroute('**/api/v1/staff/actions/ct-contract/*/sm0302-3-a01')
    await projectUi.context.close()
  })

  // S08 履约待办执行人归属（03_032/03_033/03_034_GUARD）、结论必填前置、办理/确认与暂停/恢复/完结
  {
    const projectUi = await uiLogin(browser, { login: project.login })
    const project2Ui = await uiLogin(browser, { login: project2.login })
    await runScenario('S08', 'UI-03-02 履约待办执行人归属（03_032/03_033/03_034_GUARD）、结论必填校验前置、办理/确认与暂停/恢复/完结（SM0311-1 / SM0302-3）', { ui: 'UI-03-02' }, async (t) => {
      const page = projectUi.page
      const p2Page = project2Ui.page
      await gotoAdmin(page, `/contract/contracts?focus=${state.K1}`)
      await page.locator('[data-test="ct-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
      await page.waitForTimeout(500)
      const jobIds = sql(`SELECT j.id FROM ct_delivery_job j JOIN ct_line l ON l.id=j.line_id WHERE l.version_id='${state.V2}' ORDER BY j.created_at`).split('\n').filter(Boolean)
      t.check('生效已生成履约待办（≥1 条）', jobIds.length >= 1, `jobs=${jobIds.length}`)
      const j0 = jobIds[0]
      const pCtx = await realmContext(browser, { realm: 'staff', login: project.login })
      const p2Ctx = await realmContext(browser, { realm: 'staff', login: project2.login })

      // a01 结论必填前置
      await clickByTest(page, `ct-job-sm0311-1-a01-${j0}`)
      let dlg = await visibleDialog(page)
      await fillByTest(dlg, 'b3-reason', '领取并办理该履约待办')
      await page.waitForTimeout(200)
      t.check('办理待办结论必填校验前置：未填结论确认按钮禁用并紧邻显示原因', (await dlg.locator('[data-test="b3-confirm-submit"]').first().isDisabled()) && (await dlg.locator('[data-test="b3-confirm-disabled-reason"]').innerText()).includes('办理结论'))
      await fillByTest(dlg, 'b3-conclusion', '开始办理，核对交付范围')
      await clickByTest(dlg, 'b3-confirm-submit')
      await page.waitForTimeout(650)
      if ((await dlg.locator('[data-test="b3-dialog-error"]').count()) > 0 && (await dlg.locator('[data-test="b3-dialog-error"]').first().isVisible())) {
        throw new Error(`办理待办失败：${await dlg.locator('[data-test="b3-dialog-error"]').first().innerText()}`)
      }
      await waitDialogsClosed(page)
      await page.waitForTimeout(700)
      t.check(`待办 ${j0.slice(0, 8)} 办理后 running 且 owner=project`, one(`SELECT state FROM ct_delivery_job WHERE id='${j0}'`) === 'running' && one(`SELECT owner_id FROM ct_delivery_job WHERE id='${j0}'`) === project.employeeId)

      // 他人已领取 / 非执行人 / 空结论负向（真实后端）
      const claimOtherRunning = await api(p2Ctx, 'POST', `/api/v1/staff/actions/ct-delivery-job/${j0}/sm0311-1-a01`, { body: { reason: '他人领取尝试', conclusion: '尝试代领' } })
      t.check('running 任务他人办理按状态机拒绝（422 03_032_STATE）且归属不变', claimOtherRunning.status === 422 && claimOtherRunning.json?.code === '03_032_STATE' && one(`SELECT state FROM ct_delivery_job WHERE id='${j0}'`) === 'running' && one(`SELECT owner_id FROM ct_delivery_job WHERE id='${j0}'`) === project.employeeId, `HTTP ${claimOtherRunning.status} ${claimOtherRunning.json?.code}`)
      const confirmOther = await api(p2Ctx, 'POST', `/api/v1/staff/actions/ct-delivery-job/${j0}/sm0311-1-a02`, { body: { reason: '非执行人确认尝试', evidence_ids: [files.jobEvidence], conclusion: '代他人完成' }, version: rv('ct_delivery_job', j0) })
      t.check('非执行人确认他人任务被拒 409 03_033_GUARD，任务仍 running', confirmOther.status === 409 && confirmOther.json?.code === '03_033_GUARD' && one(`SELECT state FROM ct_delivery_job WHERE id='${j0}'`) === 'running', `HTTP ${confirmOther.status} ${confirmOther.json?.code}`)
      const emptyConclusion = await api(pCtx, 'POST', `/api/v1/staff/actions/ct-delivery-job/${j0}/sm0311-1-a02`, { body: { reason: '空结论尝试', evidence_ids: [files.jobEvidence], conclusion: '' }, version: rv('ct_delivery_job', j0) })
      t.check('执行人带成功凭据但空结论被拒 409 03_033_GUARD（结论必填）', emptyConclusion.status === 409 && emptyConclusion.json?.code === '03_033_GUARD' && (emptyConclusion.json?.message || '').includes('结论'), `HTTP ${emptyConclusion.status} ${emptyConclusion.json?.code}`)

      // 非执行人 UI：确认按钮禁用并显示真实码 03_033_GUARD
      await gotoAdmin(p2Page, `/contract/contracts?focus=${state.K1}`)
      await p2Page.locator('[data-test="ct-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
      await p2Page.waitForTimeout(600)
      const p2Confirm = p2Page.locator(`[data-test="ct-job-sm0311-1-a02-${j0}"]`).first()
      const p2Reason = await p2Page.locator(`[data-test="ct-job-reason-sm0311-1-a02-${j0}"]`).first().innerText()
      t.check('非执行人 UI 确认按钮禁用并显示 03_033_GUARD', (await p2Confirm.isDisabled()) && p2Reason.includes('03_033_GUARD'), p2Reason)
      await shot(p2Page, '08-non-owner-job-blocked.png')

      // 执行人 UI 确认：先仅填凭据，确认仍禁用（结论必填前置）
      await clickByTest(page, `ct-job-sm0311-1-a02-${j0}`)
      dlg = await visibleDialog(page)
      await fillByTest(dlg, 'b3-reason', '已取得成功凭据，确认完成')
      await fillByTest(dlg, 'b3-evidence', files.jobEvidence)
      await page.waitForTimeout(200)
      t.check('确认待办结论必填校验前置：仅填成功凭据未填结论时确认按钮禁用', (await dlg.locator('[data-test="b3-confirm-submit"]').first().isDisabled()) && (await dlg.locator('[data-test="b3-confirm-disabled-reason"]').innerText()).includes('办理结论'))
      await fillByTest(dlg, 'b3-conclusion', '交付物已登记，证据齐全')
      await clickByTest(dlg, 'b3-confirm-submit')
      await page.waitForTimeout(650)
      if ((await dlg.locator('[data-test="b3-dialog-error"]').count()) > 0 && (await dlg.locator('[data-test="b3-dialog-error"]').first().isVisible())) {
        throw new Error(`确认待办失败：${await dlg.locator('[data-test="b3-dialog-error"]').first().innerText()}`)
      }
      await waitDialogsClosed(page)
      await page.waitForTimeout(700)
      t.check(`待办 ${j0.slice(0, 8)} 确认后 done 且 finished_at 非空`, one(`SELECT state FROM ct_delivery_job WHERE id='${j0}'`) === 'done' && one(`SELECT finished_at IS NOT NULL FROM ct_delivery_job WHERE id='${j0}'`) === 't')

      // failed 重试：非执行人 03_034_GUARD，执行人成功
      sql(`UPDATE ct_delivery_job SET state='failed', updated_at=now(), row_version=row_version+1 WHERE id='${j0}'`)
      fixture('履约待办失败夹具：SQL 置 j0=failed（用于 03_034_GUARD 与重试正向）')
      const retryOther = await api(p2Ctx, 'POST', `/api/v1/staff/actions/ct-delivery-job/${j0}/sm0311-1-a07`, { body: { reason: '非执行人重试尝试' }, version: rv('ct_delivery_job', j0) })
      t.check('非执行人重试被拒 409 03_034_GUARD，任务仍 failed', retryOther.status === 409 && retryOther.json?.code === '03_034_GUARD' && one(`SELECT state FROM ct_delivery_job WHERE id='${j0}'`) === 'failed', `HTTP ${retryOther.status} ${retryOther.json?.code}`)
      await gotoAdmin(p2Page, `/contract/contracts?focus=${state.K1}`)
      await p2Page.locator('[data-test="ct-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
      await p2Page.waitForTimeout(600)
      const p2Retry = p2Page.locator(`[data-test="ct-job-sm0311-1-a07-${j0}"]`).first()
      const p2RetryReason = await p2Page.locator(`[data-test="ct-job-reason-sm0311-1-a07-${j0}"]`).first().innerText()
      t.check('非执行人 UI 重试按钮禁用并显示 03_034_GUARD', (await p2Retry.isDisabled()) && p2RetryReason.includes('03_034_GUARD'), p2RetryReason)
      const retryOk = await api(pCtx, 'POST', `/api/v1/staff/actions/ct-delivery-job/${j0}/sm0311-1-a07`, { body: { reason: '已排除重复，沿用原业务键重试' }, version: rv('ct_delivery_job', j0) })
      t.check('执行人重试成功 → pending（沿用原键，owner 保留）', retryOk.status === 200 && one(`SELECT state FROM ct_delivery_job WHERE id='${j0}'`) === 'pending' && one(`SELECT owner_id FROM ct_delivery_job WHERE id='${j0}'`) === project.employeeId, `HTTP ${retryOk.status} ${retryOk.json?.code || ''}`)
      const claimOtherPending = await api(p2Ctx, 'POST', `/api/v1/staff/actions/ct-delivery-job/${j0}/sm0311-1-a01`, { body: { reason: '他人已领取后争抢', conclusion: '尝试代领' } })
      t.check('他人已领取（pending 保留 owner）后另一执行人办理被拒 409 03_032_GUARD', claimOtherPending.status === 409 && claimOtherPending.json?.code === '03_032_GUARD' && one(`SELECT owner_id FROM ct_delivery_job WHERE id='${j0}'`) === project.employeeId, `HTTP ${claimOtherPending.status} ${claimOtherPending.json?.code}`)

      // 重试后重新领取并完成（UI）
      await gotoAdmin(page, `/contract/contracts?focus=${state.K1}`)
      await page.locator('[data-test="ct-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
      await page.waitForTimeout(600)
      await clickByTest(page, `ct-job-sm0311-1-a01-${j0}`)
      await submitActionDialog(page, { reason: '重试后重新领取办理', conclusion: '重新办理' })
      await page.waitForTimeout(700)
      await clickByTest(page, `ct-job-sm0311-1-a02-${j0}`)
      await submitActionDialog(page, { reason: '重新办理完成', evidence: files.jobEvidence, conclusion: '重试后交付完成' })
      await page.waitForTimeout(700)
      t.check(`待办 ${j0.slice(0, 8)} 重试流程后 done`, one(`SELECT state FROM ct_delivery_job WHERE id='${j0}'`) === 'done')

      for (const jid of jobIds.slice(1)) {
        await clickByTest(page, `ct-job-sm0311-1-a01-${jid}`)
        await submitActionDialog(page, { reason: '领取并办理该履约待办', conclusion: '开始办理，核对交付范围' })
        await page.waitForTimeout(700)
        t.check(`待办 ${jid.slice(0, 8)} 办理后 running`, one(`SELECT state FROM ct_delivery_job WHERE id='${jid}'`) === 'running')
        await clickByTest(page, `ct-job-sm0311-1-a02-${jid}`)
        await submitActionDialog(page, { reason: '已取得成功凭据，确认完成', evidence: files.jobEvidence, conclusion: '交付物已登记，证据齐全' })
        await page.waitForTimeout(700)
        t.check(`待办 ${jid.slice(0, 8)} 确认后 done`, one(`SELECT state FROM ct_delivery_job WHERE id='${jid}'`) === 'done' && one(`SELECT finished_at IS NOT NULL FROM ct_delivery_job WHERE id='${jid}'`) === 't')
      }

      await clickByTest(page, 'ct-action-sm0302-3-a02')
      await submitActionDialog(page, { reason: '客户要求暂停实施，暂停履约并冻结受影响项' })
      await page.waitForTimeout(700)
      t.check('暂停履约 → paused', one(`SELECT delivery_state FROM ct_contract WHERE id='${state.K1}'`) === 'paused')
      await clickByTest(page, 'ct-action-sm0302-3-a03')
      await submitActionDialog(page, { reason: '条件恢复，更新计划恢复履约' })
      await page.waitForTimeout(700)
      t.check('恢复履约 → running', one(`SELECT delivery_state FROM ct_contract WHERE id='${state.K1}'`) === 'running')
      await clickByTest(page, 'ct-action-sm0302-3-a04')
      await submitActionDialog(page, { reason: '全部履约待办已完成，归集凭证完结' })
      await page.waitForTimeout(700)
      t.check('完结履约 → completed', one(`SELECT delivery_state FROM ct_contract WHERE id='${state.K1}'`) === 'completed')
      t.check('页面提示完结不等于归档/验收', (await page.locator('[data-test="ct-detail-card"]').innerText()).includes('未归档'))
      await shot(page, '08b-delivery-completed.png')
      await pCtx.close()
      await p2Ctx.close()
    })
    await projectUi.context.close()
    await project2Ui.context.close()
  }

  // S09 补充协议与变更（SM0308-1）：草稿撤回、送审挂起、审批中撤回、审批消费生效、B4 影响标注
  await runScenario('S09', 'UI-03-05 补充协议：草稿撤回、送审挂起、审批中撤回（需审批单）、审批消费生效与 B4 影响标注（C-N07）', { ui: 'UI-03-05' }, async (t) => {
    const page = ownerUi.page
    await gotoAdmin(page, `/contract/changes?contract_id=${state.K1}`)
    await page.locator('[data-test="ch-active-version"]').waitFor({ state: 'visible', timeout: 10000 })
    const activeText = await page.locator('[data-test="ch-active-version"]').innerText()
    t.check('识别当前有效版本可提交补充协议', activeText.includes('第 2 版') && activeText.includes('生效'))

    // 草稿 → 撤回 a05
    await clickByTest(page, 'ch-create')
    let dlg = await visibleDialog(page)
    await fillByTest(dlg, 'ch-form-delta', '-8000.00')
    await fillByTest(dlg, 'ch-form-reason', '草稿变更：先提交后撤回')
    await clickByTest(dlg, 'ch-submit')
    await waitDialogsClosed(page)
    await page.locator('[data-test="ch-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await page.waitForTimeout(500)
    t.check('变更单草稿创建，差额 -8000.00', (await page.locator('[data-test="ch-detail-delta"]').innerText()).includes('-¥8,000.00'), await page.locator('[data-test="ch-detail-delta"]').innerText())
    await clickByTest(page, 'ch-action-sm0308-1-a05')
    await submitActionDialog(page, { reason: '草稿变更单不再需要，撤回并释放预留' })
    await page.waitForTimeout(700)
    t.check('草稿撤回 → withdrawn', (await page.locator('[data-test="ch-detail-status"]').innerText()).includes('撤回'))

    // 变更 2：送审挂起 → 撤回 a06 需审批凭据
    await clickByTest(page, 'ch-create')
    dlg = await visibleDialog(page)
    await fillByTest(dlg, 'ch-form-delta', '-5000.00')
    await fillByTest(dlg, 'ch-form-reason', '审批中撤回测试')
    await clickByTest(dlg, 'ch-submit')
    await waitDialogsClosed(page)
    await page.waitForTimeout(600)
    const c2 = one(`SELECT id FROM ct_change WHERE old_id='${state.V2}' AND delta=-5000.00 ORDER BY created_at DESC LIMIT 1`)
    await clickByTest(page, 'ch-action-sm0308-1-a01')
    dlg = await visibleDialog(page)
    t.check('变更送审弹窗提示评审挂起', (await dlg.locator('[data-test="b3-approval-hint"]').innerText()).includes('挂起'))
    await submitActionDialog(page, { reason: '送审（无审批单）' })
    await page.waitForTimeout(700)
    t.check('变更单进入 review 挂起并显示提示', one(`SELECT status FROM ct_change WHERE id='${c2}'`) === 'review' && (await page.locator('[data-test="ch-review-pending"]').isVisible()))
    await clickByTest(page, 'ch-action-sm0308-1-a06')
    dlg = await visibleDialog(page)
    t.check('审批中撤回缺审批单时确认禁用并显示原因', (await dlg.locator('[data-test="b3-confirm-submit"]').first().isDisabled()) && (await dlg.locator('[data-test="b3-confirm-disabled-reason"]').innerText()).includes('审批中心 B5'))
    const apprWithdraw = seedApproval('ct_change', c2, 'sm0308-1-a06', rv('ct_change', c2), owner.accountId, adminAccountId)
    await submitActionDialog(page, { reason: '审批允许后撤回变更单', approval: apprWithdraw })
    await page.waitForTimeout(700)
    t.check('审批中撤回成功 → withdrawn 且审批单消费', one(`SELECT status FROM ct_change WHERE id='${c2}'`) === 'withdrawn' && one(`SELECT consumed_at IS NOT NULL FROM wf_instance WHERE id='${apprWithdraw}'`) === 't')

    // 变更 3：送审携带审批单消费 → signing → 生效（凭据）
    await clickByTest(page, 'ch-create')
    dlg = await visibleDialog(page)
    await fillByTest(dlg, 'ch-form-delta', '-8000.00')
    await fillByTest(dlg, 'ch-form-reason', '双方签署减价协议 8000 元')
    await clickByTest(dlg, 'ch-submit')
    await waitDialogsClosed(page)
    await page.waitForTimeout(600)
    const c3 = one(`SELECT id FROM ct_change WHERE old_id='${state.V2}' AND delta=-8000.00 AND status='draft' ORDER BY created_at DESC LIMIT 1`)
    state.change3Id = c3
    const apprChange = seedApproval('ct_change', c3, 'sm0308-1-a03', rv('ct_change', c3), owner.accountId, adminAccountId)
    await clickByTest(page, 'ch-action-sm0308-1-a01')
    await submitActionDialog(page, { reason: '差额及影响齐备，送审并消费已通过审批单', approval: apprChange })
    await page.waitForTimeout(700)
    t.check('变更审批消费后连续进入 signing', one(`SELECT status FROM ct_change WHERE id='${c3}'`) === 'signing')
    // 变更生效由核验人/主管（sales_manager）办理：admin 登录后在同一变更单操作
    const mgrUiS9 = await uiLogin(browser, { login: ENV.adminLogin })
    const mPage = mgrUiS9.page
    await gotoAdmin(mPage, `/contract/changes?change_id=${c3}`)
    await mPage.locator('[data-test="ch-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await mPage.waitForTimeout(500)
    const adminCtxPre = await realmContext(browser, { realm: 'staff', login: ENV.adminLogin })
    const chNoIf = await api(adminCtxPre, 'POST', `/api/v1/staff/actions/ct-change/${c3}/sm0308-1-a04`, { body: { reason: '缺 If-Match', evidence_ids: [files.changeEvidence] }, noIfMatch: true })
    t.check('变更生效缺 If-Match → 428 VERSION_REQUIRED（未生成新版本）', chNoIf.status === 428 && chNoIf.json?.code === 'VERSION_REQUIRED' && one(`SELECT COUNT(*) FROM ct_version WHERE contract_id='${state.K1}' AND revision=3`) === '0', `HTTP ${chNoIf.status} ${chNoIf.json?.code}`)
    const chStale = await api(adminCtxPre, 'POST', `/api/v1/staff/actions/ct-change/${c3}/sm0308-1-a04`, { body: { reason: '旧 If-Match', evidence_ids: [files.changeEvidence] }, version: 999 })
    t.check('变更生效旧 If-Match → 412 STALE_VERSION（未生成新版本）', chStale.status === 412 && chStale.json?.code === 'STALE_VERSION' && one(`SELECT COUNT(*) FROM ct_version WHERE contract_id='${state.K1}' AND revision=3`) === '0', `HTTP ${chStale.status} ${chStale.json?.code}`)
    await adminCtxPre.close()
    await clickByTest(mPage, 'ch-action-sm0308-1-a04')
    const dlgM = await visibleDialog(mPage)
    t.check('变更生效缺凭据时确认禁用', await dlgM.locator('[data-test="b3-confirm-submit"]').first().isDisabled())
    await submitActionDialog(mPage, { reason: '原版未变且签署条件满足，按差额生效', evidence: files.changeEvidence })
    await mPage.waitForTimeout(800)
    t.check('变更生效 active、effective_at 非空、差额 -8000.00', one(`SELECT status FROM ct_change WHERE id='${c3}'`) === 'active' && one(`SELECT effective_at IS NOT NULL FROM ct_change WHERE id='${c3}'`) === 't' && one(`SELECT delta::text FROM ct_change WHERE id='${c3}'`) === '-8000.00')
    t.check('变更生效重算商机成交金额 won_amount=92000.00（B3-QA-04 按全部 active 版本固定额净额）', one(`SELECT won_amount::text FROM crm_opportunity WHERE id='${oppId}'`) === '92000.00', one(`SELECT won_amount::text FROM crm_opportunity WHERE id='${oppId}'`))
    t.check('页面 B4 影响清单标注未接入（不展示财务调减/退款/开票结论）', (await mPage.locator('[data-test="ch-impact-finance"]').innerText()).includes('B4 未接入') && (await mPage.locator('[data-test="ch-impact-invoice"]').innerText()).includes('B4 未接入'))
    // 1) 变更链路真实新版本与 replaced 原版、版次与差额联动（BE-B3-CHANGE-VERSION-01 已修复 1e61734）
    const v3Row = one(`SELECT id || '|' || revision || '|' || prior_id || '|' || state || '|' || fixed_amount::text || '|' || net_amount::text || '|' || tax::text FROM ct_version WHERE contract_id='${state.K1}' AND revision=3`).split('|')
    const V3 = v3Row[0]
    state.V3 = V3
    t.check('同事务生成新版本 revision=3 active 且 prior_id=原版 V2', v3Row[1] === '3' && v3Row[2] === state.V2 && v3Row[3] === 'active', v3Row.join('|'))
    t.check('差额联动：新版本固定含税 92000.00 且 未税 86792.45 + 税额 5207.55 = 92000.00', v3Row[4] === '92000.00' && v3Row[5] === '86792.45' && v3Row[6] === '5207.55' && Number(v3Row[5]) + Number(v3Row[6]) === 92000, v3Row.slice(4).join('|'))
    t.check('原版 V2 转 replaced 且同合同仅唯一 active 版本', one(`SELECT state FROM ct_version WHERE id='${state.V2}'`) === 'replaced' && one(`SELECT COUNT(*) FROM ct_version WHERE contract_id='${state.K1}' AND state='active'`) === '1')
    t.check('合同 active_revision=3、变更单 new_id 指向新版本', one(`SELECT active_revision FROM ct_contract WHERE id='${state.K1}'`) === '3' && one(`SELECT new_id FROM ct_change WHERE id='${c3}'`) === V3)
    const v3Line = one(`SELECT amount::text || '|' || unit_price::text || '|' || qty::text FROM ct_line WHERE version_id='${V3}' AND line_no=1`).split('|')
    t.check('新版本标的按差额重算（amount 92000.00、unit_price 92000、qty 1）', Number(v3Line[0]) === 92000 && Number(v3Line[1]) === 92000 && Number(v3Line[2]) === 1, v3Line.join('|'))
    const v3Terms = one(`SELECT string_agg((t->>'amount'), ',' ORDER BY (t->>'installment')::int) FROM ct_version, jsonb_array_elements(payment_terms) t WHERE id='${V3}'`)
    t.check('负差额自末期依次冲减分期：50000/30000/12000/0', v3Terms === '50000.00,30000.00,12000.00,0.00', v3Terms)
    const evReplace = one(`SELECT COUNT(*) FROM ct_event WHERE event_key='ct_version:${state.V2}:replaced:${V3}' AND kind='version_replaced'`)
    const evChangeActive = one(`SELECT COUNT(*) FROM ct_event WHERE event_key='ct_version:${V3}:change_active' AND kind='version_change_active'`)
    const ceFacts = one(`SELECT (facts->>'old_version_id') || '|' || (facts->>'new_version_id') || '|' || (facts->>'old_revision') || '|' || (facts->>'new_revision') || '|' || (facts->>'fixed_amount_before') || '|' || (facts->>'fixed_amount_after') FROM ct_event WHERE event_key='ct_change:${c3}:effect'`)
    t.check('事件与差额事实联动新旧版本/修订号/金额', evReplace === '1' && evChangeActive === '1' && ceFacts === `${state.V2}|${V3}|2|3|100000.00|92000.00`, `${evReplace}/${evChangeActive}/${ceFacts}`)
    const compareText = await mPage.locator('[data-test="ch-compare"]').innerText()
    t.check('页面真实对照原版（已替代/100,000.00）与变更版（生效/92,000.00），不再出现兜底文案', compareText.includes('已替代') && compareText.includes('生效') && compareText.includes('100,000.00') && compareText.includes('92,000.00') && (await mPage.locator('[data-test="ch-no-diff"]').count()) === 0 && !(await mPage.locator('[data-test="ch-detail-card"]').innerText()).includes('暂无新版版本数据'), compareText.slice(0, 200))
    await shot(mPage, '09-change-active.png')
    await shot(mPage, '09b-change-compare-new-version.png')
    // 重复生效幂等：不再新建版本/事件
    const adminCtxS9 = await realmContext(browser, { realm: 'staff', login: ENV.adminLogin })
    const repCh = await api(adminCtxS9, 'POST', `/api/v1/staff/actions/ct-change/${c3}/sm0308-1-a04`, { body: { reason: '重复确认变更生效', evidence_ids: [files.changeEvidence] } })
    t.check('重复变更生效幂等返回 repeated=true 与原 new_version_id，不重复建版本/事件、won_amount 不重复累加', repCh.status === 200 && repCh.data?.repeated === true && repCh.data?.new_version_id === V3 && repCh.data?.new_revision === 3 && one(`SELECT COUNT(*) FROM ct_version WHERE contract_id='${state.K1}'`) === '3' && one(`SELECT COUNT(*) FROM ct_event WHERE event_key='ct_version:${V3}:change_active'`) === '1' && one(`SELECT won_amount::text FROM crm_opportunity WHERE id='${oppId}'`) === '92000.00', JSON.stringify(repCh.data))
    await adminCtxS9.close()

    // ================= B3-QA-05 锁定版本编制新版本（409 03_003_GUARD，不自动作废） =================
    const ownerCtxS9 = await realmContext(browser, { realm: 'staff', login: owner.login })
    const klkRes = await apiOrThrow(ownerCtxS9, 'POST', '/api/v1/staff/contracts', { body: { entity_id: entityId, customer_id: C1, title: 'K-LK 锁定版本守卫合同', kind: '软件销售', source: '直接创建' } })
    const KLK = klkRes.contract_id
    const lkBody = {
      parties: { seller: '本方签约主体', buyer: '客户签约主体', signers: ['甲方法定代表人'] },
      lines: [{ stable_key: U(), title: '标准版授权', pricing: '固定', unit: '套', qty: '1', unit_price: '100000.00', tax_rate: '0.06', work_scope: { scope: '标准版授权' } }],
      effective_rule: { mode: 'all', events: ['signed'] },
      payment_terms: [{ installment: 1, amount: '100000.00', trigger: '生效', term_days: 0 }],
      service_terms: { start_event: 'acceptance', months: 12 },
    }
    const klkVer = await apiOrThrow(ownerCtxS9, 'POST', `/api/v1/staff/contracts/${KLK}/versions`, { body: lkBody, version: rv('ct_contract', KLK) })
    const vLK = klkVer.version_id
    const apprLk = seedApproval('ct_version', vLK, 'sm0303-1-a03', 1, owner.accountId, adminAccountId)
    await apiOrThrow(ownerCtxS9, 'POST', `/api/v1/staff/actions/ct-version/${vLK}/sm0303-1-a01`, { body: { reason: '锁定测试版本送审并消费审批', approval_id: apprLk } })
    t.check('K-LK 版本已锁定 locked', one(`SELECT state FROM ct_version WHERE id='${vLK}'`) === 'locked')
    const dupVer = await api(ownerCtxS9, 'POST', `/api/v1/staff/contracts/${KLK}/versions`, { body: lkBody, version: rv('ct_contract', KLK) })
    t.check('锁定版本存在时编制新版本被拒 409 03_003_GUARD，旧版仍 locked（不自动作废/不释放占用）', dupVer.status === 409 && dupVer.json?.code === '03_003_GUARD' && (dupVer.json?.message || '').includes('锁定送签版本') && one(`SELECT state FROM ct_version WHERE id='${vLK}'`) === 'locked' && one(`SELECT COUNT(*) FROM ct_version WHERE contract_id='${KLK}'`) === '1', `HTTP ${dupVer.status} ${dupVer.json?.code} ${dupVer.json?.message}`)
    await gotoAdmin(page, `/contract/versions?contract_id=${KLK}`)
    await page.locator('[data-test="ver-locked-guard-reason"]').waitFor({ state: 'visible', timeout: 10000 })
    const lockReason = await page.locator('[data-test="ver-locked-guard-reason"]').innerText()
    t.check('UI 编制按钮禁用并提示走换版/废止审批（03_003_GUARD，不提供自动作废入口）', (await page.locator('[data-test="ver-create"]').isDisabled()) && lockReason.includes('03_003_GUARD') && lockReason.includes('换版') && lockReason.includes('废止') && lockReason.includes('不提供自动作废'), lockReason)
    await clickByTest(page, 'ver-open-1')
    await page.locator('[data-test="ver-locked-note"]').waitFor({ state: 'visible', timeout: 8000 })
    t.check('锁定版本详情提示不提供自动作废入口且不渲染送审按钮', (await page.locator('[data-test="ver-locked-note"]').innerText()).includes('不提供自动作废') && (await page.locator('[data-test="ver-action-sm0303-1-a01"]').count()) === 0)
    await shot(page, '09c-locked-version-guard.png')
    // 主管经审批+处置依据废止锁定版本（SM0303-1-A07）后可编制新版本
    const apprAbolish = seedApproval('ct_version', vLK, 'sm0303-1-a07', rv('ct_version', vLK), adminAccountId, mgr2.accountId)
    const adminCtxA = await realmContext(browser, { realm: 'staff', login: ENV.adminLogin })
    const abolish = await api(adminCtxA, 'POST', `/api/v1/staff/actions/ct-version/${vLK}/sm0303-1-a07`, { body: { reason: '换版处置，废止锁定版本', evidence_ids: [files.deliveryEvidence], approval_id: apprAbolish } })
    t.check('主管经审批+处置依据废止锁定版本成功（SM0303-1-A07）且旧版 void', abolish.status === 200 && one(`SELECT state FROM ct_version WHERE id='${vLK}'`) === 'void', `HTTP ${abolish.status} ${abolish.json?.code} ${abolish.json?.message}`)
    const afterAbolish = await apiOrThrow(ownerCtxS9, 'POST', `/api/v1/staff/contracts/${KLK}/versions`, { body: lkBody, version: rv('ct_contract', KLK) })
    t.check('废止后再编制新版本成功（revision=2 draft，prior=已废止版）', Boolean(afterAbolish.version_id) && one(`SELECT revision || '|' || state || '|' || prior_id FROM ct_version WHERE id='${afterAbolish.version_id}'`) === `2|draft|${vLK}`, String(afterAbolish.version_id))
    await adminCtxA.close()

    // ================= B3-QA-07 受限账号分页不空页（25 条不可见合同排在前面） =================
    const hiddenPageIds = []
    for (let i = 0; i < 25; i += 1) {
      const hid = U()
      hiddenPageIds.push(hid)
      sql(`INSERT INTO ct_contract (id, contract_no, entity_id, customer_id, owner_id, dept_id, title, kind, source, currency, sign_state, legal_state, delivery_state, created_at, updated_at) VALUES ('${hid}','HT-HIDE-${String(i).padStart(2, '0')}-${hid.slice(0, 4)}','${entityId}','${C1}','${outsider.employeeId}','${deptId}','隐藏分页合同 ${i}','软件销售','直接创建','CNY','unsigned','draft','pending', now() + interval '2 hours' + ${i} * interval '1 second', now() + interval '2 hours' + ${i} * interval '1 second')`)
    }
    fixture('分页夹具：25 条 outsider 合同（updated_at 未来 2h，排在 owner 可见项之前但 owner 不可见；验证 B3-QA-07 逐批扫描不空页；断言后清理）')
    const r1 = await api(ownerCtxS9, 'GET', '/api/v1/staff/records/ct-contract?limit=2')
    const p1Items = r1.data?.items || []
    t.check('受限账号分页首批非空（跳过 25 条不可见后补齐 2 条可见项）且不含不可见项', r1.status === 200 && p1Items.length === 2 && p1Items.every((x) => !hiddenPageIds.includes(x.id)) && r1.page?.has_more === true, `status=${r1.status} items=${p1Items.length} has_more=${r1.page?.has_more}`)
    let cursor = r1.page?.next_cursor || null
    let pageCount = 1
    let sawEmpty = false
    const seenIds = new Set(p1Items.map((x) => x.id))
    while (cursor && pageCount < 10) {
      const nxtR = await api(ownerCtxS9, 'GET', `/api/v1/staff/records/ct-contract?limit=2&cursor=${encodeURIComponent(cursor)}`)
      const its = nxtR.data?.items || []
      pageCount += 1
      if (its.length === 0) sawEmpty = true
      for (const it of its) seenIds.add(it.id)
      if (!nxtR.page?.has_more) break
      cursor = nxtR.page?.next_cursor || null
    }
    t.check('受限账号翻页全程无空页、游标链完整、含 K1 且不泄露不可见项', !sawEmpty && pageCount >= 2 && seenIds.has(state.K1) && [...seenIds].every((id) => !hiddenPageIds.includes(id)), `pages=${pageCount} seen=${seenIds.size}`)
    sql(`DELETE FROM ct_contract WHERE id IN (${hiddenPageIds.map((id) => `'${id}'`).join(',')})`)

    // ================= B3-QA-08 金额掩码统一 ***（不显示位数） =================
    const ftCtxS9 = await realmContext(browser, { realm: 'staff', login: fieldtest.login })
    const vMaskedS9 = await apiOrThrow(ftCtxS9, 'GET', `/api/v1/staff/records/ct-version/${V3}`)
    t.check('金额/税额 masked 统一固定 ***（fixed_amount/net_amount/tax 均为 ***，不显示位数）', vMaskedS9.fixed_amount === '***' && vMaskedS9.net_amount === '***' && vMaskedS9.tax === '***', JSON.stringify({ f: vMaskedS9.fixed_amount, n: vMaskedS9.net_amount, t: vMaskedS9.tax }))
    await ftCtxS9.close()
    await ownerCtxS9.close()
    await mgrUiS9.context.close()
  })

  // S10 客户资料开放（UI-03-06，API-03-007）：白名单 scope、禁止项、TBD-49 收回禁用、对客预览无内部字段
  await runScenario('S10', 'UI-03-06 客户资料开放：scope 白名单/禁止项、开放记录、预览无内部字段、收回按 TBD-49 禁用', { ui: 'UI-03-06' }, async (t) => {
    const page = ownerUi.page
    await gotoAdmin(page, `/contract/disclosures?contract_id=${state.K1}`)
    await page.locator('[data-test="disc-grant-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await page.waitForTimeout(600)
    const preselected = await page.locator('[data-test="disc-grant-version"]').innerText()
    t.check('默认选中最新的可披露正式版本（变更生效后的 active V3）', preselected.includes('第 3 版') || preselected.includes('生效'), preselected)
    await fillByTest(page, 'disc-grant-member', c1sign.memberId)
    await clickByTest(page, 'disc-grant')
    await page.waitForTimeout(900)
    const err = page.locator('[data-test="disc-grant-error"]')
    if ((await err.count()) > 0 && (await err.first().isVisible())) throw new Error(`开放失败：${await err.first().innerText()}`)
    await page.locator('[data-test="disc-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await page.waitForTimeout(700)
    const detailText = await page.locator('[data-test="disc-detail-card"]').innerText()
    t.check('开放记录详情显示 granted 与成员', detailText.includes('已授权') && detailText.includes(c1sign.memberId))
    t.check('详情显示无有效期字段（TBD-49）', (await page.locator('[data-test="disc-detail-expiry"]').innerText()).includes('TBD-49'))
    t.check('收回按钮禁用并紧邻说明 TBD-49', (await page.locator('[data-test="disc-revoke-disabled"]').isDisabled()) && (await page.locator('[data-test="disc-tbd49-note"]').innerText()).includes('TBD-49'))
    const previewText = await page.locator('[data-test="disc-preview"]').innerText()
    t.check('对客预览显示可见金额 92,000.00 与签署件且不含内部字段', previewText.includes('92,000.00') && scanInternal(previewText).length === 0 && !previewText.includes('审批意见'))
    t.check('预览 DOM 不含内部成本/提成/审批意见键', scanInternal(await page.locator('[data-test="disc-preview"]').innerHTML()).length === 0)
    await shot(page, '10-disclosure-granted-preview.png')

    // 服务端 422 03_007_DISCLOSURE：禁止项/跨客户成员
    const ownerApi = await realmContext(browser, { realm: 'staff', login: owner.login })
    const badCost = await api(ownerApi, 'POST', `/api/v1/staff/contract-versions/${state.V3}/disclosures`, {
      body: { member_id: c1member.memberId, scope: ['cost'] },
      version: rv('ct_version', state.V3),
    })
    t.check('scope 含 cost 被拒 422 03_007_DISCLOSURE', badCost.status === 422 && badCost.json?.code === '03_007_DISCLOSURE', `HTTP ${badCost.status} ${badCost.json?.code}`)
    const badMember = await api(ownerApi, 'POST', `/api/v1/staff/contract-versions/${state.V3}/disclosures`, {
      body: { member_id: c2member.memberId, scope: ['body'] },
      version: rv('ct_version', state.V3),
    })
    t.check('非签约客户成员被拒 422 03_007_DISCLOSURE', badMember.status === 422 && badMember.json?.code === '03_007_DISCLOSURE', `HTTP ${badMember.status} ${badMember.json?.code}`)
    // 给 C1-MEMBER 开放仅 body 范围（用于 scope 裁剪断言）
    const bodyOnly = await api(ownerApi, 'POST', `/api/v1/staff/contract-versions/${state.V3}/disclosures`, {
      body: { member_id: c1member.memberId, scope: ['body'] },
      version: rv('ct_version', state.V3),
    })
    t.check('C1-MEMBER 仅 body 范围开放成功', bodyOnly.status === 200, `HTTP ${bodyOnly.status} ${bodyOnly.text.slice(0, 200)}`)
    const maskGrant = await api(ownerApi, 'POST', `/api/v1/staff/contract-versions/${state.V3}/disclosures`, {
      body: { member_id: c1mask.memberId, scope: ['body', 'amount', 'signature'] },
      version: rv('ct_version', state.V3),
    })
    t.check('为字段策略测试成员 c1mask 开放 body/amount/signature（scope 允许但规则将叠加裁剪）', maskGrant.status === 200, `HTTP ${maskGrant.status} ${maskGrant.text.slice(0, 200)}`)
    await ownerApi.close()
  })

  // S11 客户中心 UI-03-07：只读、scope 裁剪、no-store、匿名/员工 302、跨企业与撤权移除、无确认按钮
  await runScenario('S11', 'UI-03-07 我的合同：匿名/员工 302 到 /portal/login、no-store、scope 裁剪、跨客户/跨站隔离、撤权即时移除、不提供确认按钮（A2/A4）', { ui: 'UI-03-07' }, async (t) => {
    // 匿名 302
    const anonCtx = await browser.newContext()
    const anonRes = await anonCtx.request.get(`${ENV.webBase}/portal/contracts`, { maxRedirects: 0 })
    t.check('匿名访问 /portal/contracts 返回 302 到 /portal/login', anonRes.status() === 302 && (anonRes.headers()['location'] || '').includes('/portal/login'), `HTTP ${anonRes.status()} loc=${anonRes.headers()['location']}`)
    await anonCtx.close()

    // 员工会话 302
    const staffCtx = await realmContext(browser, { realm: 'staff', login: owner.login })
    const staffRes = await staffCtx.request.get(`${ENV.webBase}/portal/contracts`, { maxRedirects: 0 })
    t.check('员工会话访问客户中心 /portal/contracts 返回 302 到 /portal/login', staffRes.status() === 302 && (staffRes.headers()['location'] || '').includes('/portal/login'), `HTTP ${staffRes.status()} loc=${staffRes.headers()['location']}`)
    const staffBff = await staffCtx.request.get(`${ENV.webBase}/api/portal/contracts`, { maxRedirects: 0 })
    t.check('员工会话调客户 BFF 被拒（403 PORTAL_LOGIN_REQUIRED）', staffBff.status() === 403, `HTTP ${staffBff.status()}`)
    await staffCtx.close()

    // C1-SIGN 正常查阅
    const signCtx = await realmContext(browser, { realm: 'customer', login: c1sign.login })
    const page = await signCtx.newPage()
    const resp = await page.goto(`${ENV.webBase}/portal/contracts`, { waitUntil: 'networkidle' })
    t.check('合同列表响应 Cache-Control 含 no-store', (resp?.headers()['cache-control'] || '').includes('no-store'), resp?.headers()['cache-control'])
    await page.waitForTimeout(600)
    const listText = await page.locator('main').innerText()
    t.check('C1-SIGN 列表看到本企业已开放合同 K1', listText.includes('K1 软件销售合同'))
    t.check('列表页说明不提供在线确认（TBD-40）', listText.includes('TBD-40') && (await page.locator('[data-test="portal-contract-tbd40-note"]').isVisible()))
    const listHtml = await page.content()
    t.check('列表 HTML 不含已收款等结论与内部字段', harmless(listHtml) && scanInternal(listHtml).length === 0)
    await shot(page, '11-portal-contracts-list.png')
    await clickByTest(page, 'portal-contract-item')
    await page.waitForURL((u) => u.pathname.startsWith('/portal/contracts/') && u.pathname !== '/portal/contracts', { timeout: 10000 })
    await page.waitForTimeout(800)
    const detailResp = await signCtx.request.get(`${ENV.webBase}/portal/contracts/${state.K1}`)
    t.check('详情响应 Cache-Control 含 no-store', (detailResp.headers()['cache-control'] || '').includes('no-store'))
    const detailText = await page.locator('main').innerText()
    t.check('详情显示标题/第 3 版（变更新版本）/可见金额 92,000.00', detailText.includes('K1 软件销售合同') && detailText.includes('第 3 版') && (await page.locator('[data-test="portal-detail-amount"]').innerText()).includes('92,000.00'))
    t.check('详情展示授权附件清单', (await page.locator('[data-test="portal-doc-item"]').count()) >= 1)
    t.check('下载按钮禁用并说明 API-15-010 未开放', (await page.locator('[data-test="portal-download-disabled"]').first().isDisabled()) && (await page.locator('main').innerText()).includes('API-15-010'))
    t.check('不提供确认/拒签按钮，仅如实说明 TBD-40', (await page.locator('button').filter({ hasText: '确认合同' }).count()) === 0 && (await page.locator('button').filter({ hasText: '拒签' }).count()) === 0 && (await page.locator('[data-test="portal-online-confirm-note"]').innerText()).includes('TBD-40'))
    const detailHtml = await page.content()
    t.check('详情 HTML 不含已收款等结论与内部字段（cost/commission/approval_comment）', harmless(detailHtml) && scanInternal(detailHtml).length === 0)
    await shot(page, '11b-portal-contract-detail.png')
    await signCtx.close()

    // C1-MEMBER（尚未开放 body? 已在 S10 开放仅 body）：金额与附件不可见
    const memberCtx = await realmContext(browser, { realm: 'customer', login: c1member.login })
    const mPage = await memberCtx.newPage()
    await mPage.goto(`${ENV.webBase}/portal/contracts`, { waitUntil: 'networkidle' })
    await mPage.waitForTimeout(600)
    t.check('C1-MEMBER（仅 body 范围）列表可见 K1', (await mPage.locator('main').innerText()).includes('K1 软件销售合同'))
    await mPage.goto(`${ENV.webBase}/portal/contracts/${state.K1}`, { waitUntil: 'networkidle' })
    await mPage.waitForTimeout(700)
    const mLoc = await mPage.locator('[data-test="portal-detail-amount"]').innerText()
    t.check('scope 未含金额 → 显示占位且不泄露 92,000.00', mLoc.includes('未在开放范围') && !(await mPage.content()).includes('92,000.00'), mLoc)
    t.check('scope 未含附件 → 暂无授权附件', (await mPage.locator('[data-test="portal-docs-empty"]').isVisible()) && (await mPage.locator('[data-test="portal-doc-item"]').count()) === 0)
    await shot(mPage, '11c-portal-scope-body-only.png')

    // 旧游标 400
    const oldCursor = await memberCtx.request.get(`${ENV.webBase}/api/portal/contracts?cursor=bad-cursor`)
    t.check('失效游标 400 03_008_CURSOR', oldCursor.status() === 400 && (await oldCursor.text()).includes('03_008_CURSOR'), `HTTP ${oldCursor.status()}`)

    // 未授权成员 c1new（不开放 body）→ 列表空 + 直访详情隐藏
    const c1new = seedMember('c1new', C1)
    const newCtx = await realmContext(browser, { realm: 'customer', login: c1new.login })
    const nPage = await newCtx.newPage()
    await nPage.goto(`${ENV.webBase}/portal/contracts`, { waitUntil: 'networkidle' })
    await nPage.waitForTimeout(600)
    const nList = await nPage.locator('main').innerText()
    t.check('未获披露成员列表为空且提示暂无已开放合同', nList.includes('暂无已开放的合同') && !nList.includes('K1 软件销售合同'))
    await nPage.goto(`${ENV.webBase}/portal/contracts/${state.K1}`, { waitUntil: 'networkidle' })
    await nPage.waitForTimeout(700)
    const nHtml = await nPage.content()
    t.check('未披露成员直访详情统一移除内容且不泄露标题/金额', (await nPage.locator('[data-test="portal-detail-error"]').isVisible()) && !nHtml.includes('K1 软件销售合同') && !nHtml.includes('92,000.00'))
    await nPage.screenshot({ path: `${SHOT_DIR}/11d-portal-hidden-unauthorized.png` })
    await newCtx.close()

    // 客户门户 scope 叠加字段策略（真实后端 b3_customer_field 角色：contract_no masked、title masked、amount hidden、file_id masked）
    const rawNo = one(`SELECT contract_no FROM ct_contract WHERE id='${state.K1}'`)
    const maskCtx = await realmContext(browser, { realm: 'customer', login: c1mask.login })
    const maskListRes = await maskCtx.request.get(`${ENV.webBase}/api/portal/contracts?limit=20`)
    const maskListJson = await maskListRes.json()
    const maskItem = (maskListJson?.data?.items || [])[0] || {}
    t.check('门户列表叠加字段策略：contract_no 掩码（不返回原编号明文），标题正常', maskListRes.status() === 200 && typeof maskItem.contract_no === 'string' && maskItem.contract_no.includes('*') && maskItem.contract_no !== rawNo && !maskListJson?.data?.items?.some((i) => i.contract_no === rawNo) && maskItem.title === 'K1 软件销售合同', JSON.stringify(maskItem))
    const maskViewRes = await maskCtx.request.get(`${ENV.webBase}/api/portal/contracts/${state.K1}`)
    const maskViewJson = await maskViewRes.json()
    const maskView = maskViewJson?.data || {}
    t.check('门户详情叠加字段策略：scope 允许 amount 但规则 hidden 移除、title 掩码 K**', maskViewRes.status() === 200 && maskView.title === 'K**' && !('amount' in maskView) && !JSON.stringify(maskView).includes('92,000.00'), JSON.stringify(maskView))
    const maskDocsRes = await maskCtx.request.get(`${ENV.webBase}/api/portal/contracts/${state.K1}/documents?limit=20`)
    const maskDocsJson = await maskDocsRes.json()
    const maskDocs = maskDocsJson?.data?.items || []
    const maskDisclosureId = one(`SELECT d.id FROM ct_disclosure d JOIN iam_member m ON m.id=d.member_id JOIN iam_account a ON a.id=m.account_id WHERE a.login='c1mask' AND d.revoked_at IS NULL ORDER BY d.granted_at DESC LIMIT 1`)
    t.check('门户凭据叠加字段策略：file_id 掩码而 binding_id（授权凭据 id）保持明文', maskDocsRes.status() === 200 && maskDocs.length >= 1 && maskDocs.every((d) => typeof d.file_id === 'string' && d.file_id.includes('*')) && maskDocs[0].binding_id === maskDisclosureId && maskDocs[0].revision === 3, JSON.stringify(maskDocs[0] || {}))
    const maskPage = await maskCtx.newPage()
    await maskPage.goto(`${ENV.webBase}/portal/contracts`, { waitUntil: 'networkidle' })
    await maskPage.waitForTimeout(700)
    const maskCardText = await maskPage.locator('[data-test="portal-contract-item"]').first().innerText()
    t.check('门户列表 UI 渲染掩码合同号且不出现原编号明文', maskCardText.includes(maskItem.contract_no || '***') && !maskCardText.includes(rawNo), maskCardText.replace(/\n/g, ' '))
    await clickByTest(maskPage, 'portal-contract-item')
    await maskPage.waitForURL((u) => u.pathname.startsWith('/portal/contracts/') && u.pathname !== '/portal/contracts', { timeout: 10000 })
    await maskPage.waitForTimeout(800)
    t.check('门户详情 UI 渲染掩码标题 K**、金额占位且不泄露 92,000.00', (await maskPage.locator('[data-test="portal-detail-title"]').innerText()) === 'K**' && (await maskPage.locator('[data-test="portal-detail-amount"]').innerText()).includes('未在开放范围') && !(await maskPage.content()).includes('92,000.00'))
    const maskDocsText = await maskPage.locator('[data-test="portal-docs"]').innerText()
    t.check('门户凭据 UI 渲染掩码 file_id（含 * 且不出现完整文件 UUID 明文）', maskDocsText.includes('*') && !maskDocsText.includes(files.changeEvidence) && !maskDocsText.includes(files.signSeller), maskDocsText.slice(0, 160))
    await shot(maskPage, '11c2-portal-scope-plus-field-modes.png')
    await maskCtx.close()

    // C2-MEMBER 跨企业隔离
    const c2Ctx = await realmContext(browser, { realm: 'customer', login: c2member.login })
    const c2Page = await c2Ctx.newPage()
    await c2Page.goto(`${ENV.webBase}/portal/contracts`, { waitUntil: 'networkidle' })
    await c2Page.waitForTimeout(600)
    t.check('C2 成员列表不含 C1 合同', !(await c2Page.locator('main').innerText()).includes('K1 软件销售合同'))
    await c2Page.goto(`${ENV.webBase}/portal/contracts/${state.K1}`, { waitUntil: 'networkidle' })
    await c2Page.waitForTimeout(700)
    const c2Html = await c2Page.content()
    t.check('C2 直访 C1 合同返回隐藏/拒绝且不泄露存在性', (await c2Page.locator('[data-test="portal-detail-error"]').isVisible()) && !c2Html.includes('K1 软件销售合同') && !c2Html.includes('92,000.00'))
    const c2Api = await c2Ctx.request.get(`${ENV.webBase}/api/portal/contracts/${state.K1}`)
    t.check('C2 详情接口拒绝非 200', c2Api.status() !== 200, `HTTP ${c2Api.status()}`)
    await c2Ctx.close()

    // 站点授权过期成员 → 409 03_008_PORTAL_CONTRACT 页面提示未开通
    const expCtx = await realmContext(browser, { realm: 'customer', login: c1expired.login })
    // 将会话绑定到站点以触发 iam_member_site 有效性校验（会话表夹具）
    sql(`UPDATE iam_session SET site_id='${siteId}' WHERE account_id='${c1expired.accountId}' AND revoked_at IS NULL`)
    fixture('会话站点绑定夹具：c1expired 会话绑定站点 S001（其 member_site 授权已过期）')
    const ePage = await expCtx.newPage()
    await ePage.goto(`${ENV.webBase}/portal/contracts`, { waitUntil: 'networkidle' })
    await ePage.waitForTimeout(700)
    const eErr = ePage.locator('[data-test="portal-contract-error"]')
    t.check('站点授权失效 → 显示合同查询未开通（409 03_008_PORTAL_CONTRACT）', (await eErr.isVisible()) && (await eErr.innerText()).includes('合同查询未开通'), await eErr.innerText().catch(() => ''))
    await expCtx.close()
    await memberCtx.close()

    // 撤权（TBD-49 无收回接口，SQL 夹具标记 revoked_at）→ C1-SIGN 即时失效并移除内容
    sql(`UPDATE ct_disclosure SET revoked_at = now(), updated_at = now(), row_version = row_version + 1 WHERE member_id='${c1sign.memberId}' AND revoked_at IS NULL`)
    fixture('撤权夹具：标记 c1sign 的 ct_disclosure.revoked_at（TBD-49 收回接口缺失）')
    const revCtx = await realmContext(browser, { realm: 'customer', login: c1sign.login })
    const revPage = await revCtx.newPage()
    await revPage.goto(`${ENV.webBase}/portal/contracts/${state.K1}`, { waitUntil: 'networkidle' })
    await revPage.waitForTimeout(700)
    const revErr = revPage.locator('[data-test="portal-detail-error"]')
    t.check('撤权后详情显示授权已失效（403 03_009_REVOKED）并移除内容', (await revErr.isVisible()) && (await revErr.innerText()).includes('授权已失效') && (await revPage.locator('[data-test="portal-detail-card"]').count()) === 0)
    const revHtml = await revPage.content()
    t.check('撤权后 HTML 不含原合同标题/金额/附件', !revHtml.includes('K1 软件销售合同') && !revHtml.includes('92,000.00'))
    await revPage.goto(`${ENV.webBase}/portal/contracts`, { waitUntil: 'networkidle' })
    await revPage.waitForTimeout(600)
    t.check('撤权后列表不再显示该合同', !(await revPage.locator('main').innerText()).includes('K1 软件销售合同'))
    const revApi = await revCtx.request.get(`${ENV.webBase}/api/portal/contracts/${state.K1}`)
    t.check('撤权后详情接口返回 403 03_009_REVOKED', revApi.status() === 403 && (await revApi.text()).includes('03_009_REVOKED'), `HTTP ${revApi.status()}`)
    await shot(revPage, '11e-portal-revoked-removed.png')
    await revCtx.close()
  })

  // S12 字段策略（真实后端）：默认掩码、显式 full/masked/hidden、掩码标题禁回填
  await runScenario('S12', '字段策略（真实后端默认+显式 full/masked/hidden）：默认掩码 signer/parties.signers、自定义角色 b3_field_staff 显式裁剪、掩码值禁回填（C-M05）', { ui: 'UI-03-02/03' }, async (t) => {
    const ftCtx = await realmContext(browser, { realm: 'staff', login: fieldtest.login })
    const cDetail = await apiOrThrow(ftCtx, 'GET', `/api/v1/staff/records/ct-contract/${state.K1}`)
    t.check('显式 masked：ct_contract.title 掩码 K** 且响应不含明文标题', cDetail.title === 'K**' && !JSON.stringify(cDetail).includes('K1 软件销售合同'), String(cDetail.title))
    t.check('显式 hidden：ct_contract.customer_id 键被移除', !('customer_id' in cDetail) && cDetail.id === state.K1)
    const cList = await apiOrThrow(ftCtx, 'GET', '/api/v1/staff/records/ct-contract?limit=100')
    const cItem = (cList.items || []).find((x) => x.id === state.K1)
    t.check('合同列表与详情执行同一字段策略（title 掩码、customer_id 移除）', Boolean(cItem) && cItem.title === 'K**' && !('customer_id' in cItem), JSON.stringify(cItem?.title))

    const vDetail = await apiOrThrow(ftCtx, 'GET', `/api/v1/staff/records/ct-version/${state.V3}`)
    t.check('显式 masked：fixed_amount/net_amount/tax 统一掩码 ***（C-M01 不显示位数，非明文/非 0.00）', vDetail.fixed_amount === '***' && vDetail.net_amount === '***' && vDetail.tax === '***', JSON.stringify({ f: vDetail.fixed_amount, n: vDetail.net_amount, t: vDetail.tax }))
    t.check('显式 hidden：revision 与 parties.buyer 移除', !('revision' in vDetail) && !('buyer' in (vDetail.parties || {})) && vDetail.parties?.seller === '本方签约主体', JSON.stringify(vDetail.parties))
    t.check('显式 full：parties.signers 明文返回（覆盖默认掩码）', JSON.stringify(vDetail.parties?.signers) === JSON.stringify(['甲方法定代表人', '乙方法定代表人']), JSON.stringify(vDetail.parties?.signers))
    const vList = await apiOrThrow(ftCtx, 'GET', `/api/v1/staff/records/ct-version?contract_id=${state.K1}&limit=20`)
    const vItem = (vList.items || []).find((x) => x.id === state.V3)
    // 版本列表投影仅含 id/revision/state/contract_id/prior_id/row_version/updated_at：hidden 的 revision 被移除，列表与详情策略一致
    t.check('版本列表执行显式 hidden：revision 被移除且其余列表列正常返回', Boolean(vItem) && !('revision' in vItem) && vItem.state === 'active' && vItem.contract_id === state.K1, JSON.stringify(vItem || {}))
    const sDetail = await apiOrThrow(ftCtx, 'GET', `/api/v1/staff/records/ct-party-sign/${state.signIds[0]}`)
    t.check('默认掩码：ct_party_sign.signer 为甲**（非明文），evidence_id 保持明文', sDetail.signer === '甲**' && sDetail.evidence_id === files.signSeller, String(sDetail.signer))

    const ftUi = await uiLogin(browser, { login: fieldtest.login })
    const page = ftUi.page
    const patches = []
    page.on('request', (r) => {
      if (r.method() === 'PATCH' && r.url().includes(`/staff/records/ct-contract/${state.K1}`)) patches.push(r.postData() || '')
    })
    await gotoAdmin(page, `/contract/contracts?focus=${state.K1}`)
    await page.locator('[data-test="ct-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await page.waitForTimeout(600)
    const cardText = await page.locator('[data-test="ct-detail-card"]').innerText()
    t.check('UI 按真实后端策略渲染掩码标题 K**，不含明文标题', (await page.locator('[data-test="ct-detail-title"]').innerText()) === 'K**' && !cardText.includes('K1 软件销售合同'))
    await clickByTest(page, 'ct-title-edit')
    await fillByTest(page, 'ct-title-input', '尝试用掩码回填覆盖')
    await clickByTest(page, 'ct-title-save')
    await page.waitForTimeout(500)
    const titleErr = await page.locator('[data-test="ct-title-error"]').innerText()
    t.check('掩码值禁止回填提交（本地拦截并提示，0 PATCH 请求发出）', titleErr.includes('掩码') && patches.length === 0, `${titleErr} patches=${patches.length}`)
    t.check('DB 标题未被掩码覆盖', one(`SELECT title FROM ct_contract WHERE id='${state.K1}'`) === 'K1 软件销售合同')
    await shot(page, '12-field-modes-masked-title.png')

    // 版本详情 UI 对显式掩码金额按 *** 渲染（fieldtest 拥有版本读权限）
    await gotoAdmin(page, `/contract/versions?version_id=${state.V3}`)
    await page.locator('[data-test="ver-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
    await page.waitForTimeout(600)
    const fixedUi = await page.locator('[data-test="ver-fixed"]').innerText()
    t.check('版本详情 UI 将 masked fixed_amount 渲染为 ***（不伪造 0.00/明文）', fixedUi.trim() === '***', fixedUi)
    await shot(page, '12b-field-modes-masked-version.png')
    await ftUi.context.close()

    const ownerCtx = await realmContext(browser, { realm: 'staff', login: owner.login })
    const cOwner = await apiOrThrow(ownerCtx, 'GET', `/api/v1/staff/records/ct-contract/${state.K1}`)
    t.check('默认策略对照：owner 读取 title/customer_id 明文完整', cOwner.title === 'K1 软件销售合同' && cOwner.customer_id === C1)
    const sOwner = await apiOrThrow(ownerCtx, 'GET', `/api/v1/staff/records/ct-party-sign/${state.signIds[0]}`)
    t.check('默认策略对照：owner 读取 signer 仍掩码甲**（显式 full 才明文）', sOwner.signer === '甲**')
    await ownerCtx.close()
    await ftCtx.close()
    t.note('全部走真实后端（无响应注入）：默认掩码 signer/signers/parties.signers；显式 masked/hidden/full 经自定义角色 b3_field_staff 的 field_modes 生效；客户门户 scope 叠加字段策略见 S11 c1mask。')
  })

  // S13 终止/换版/作废 + 越权隔离与只读角色
  {
    const mgrUi = await uiLogin(browser, { login: ENV.adminLogin })
    await runScenario('S13', '合同终止（审批+处置依据）、换版（partial→unsigned 需处置依据）、作废（编号不复用）、跨主体/只读越权', { ui: 'UI-03-02/04' }, async (t) => {
      const page = mgrUi.page
      await gotoAdmin(page, `/contract/contracts?focus=${state.K1}`)
      await page.locator('[data-test="ct-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
      await page.waitForTimeout(500)
      await clickByTest(page, 'ct-action-sm0302-2-a04')
      let dlg = await visibleDialog(page)
      t.check('终止缺审批凭据时确认禁用（A3）', (await dlg.locator('[data-test="b3-confirm-submit"]').first().isDisabled()) && (await dlg.locator('[data-test="b3-confirm-disabled-reason"]').innerText()).includes('缺少已通过审批单'))
      const apprTerm = seedApproval('ct_contract', state.K1, 'sm0302-2-a04', rv('ct_contract', state.K1), adminAccountId, mgr2.accountId)
      await submitActionDialog(page, { reason: '双方协商终止，审批与处置依据齐备', approval: apprTerm, evidence: files.deliveryEvidence })
      await page.waitForTimeout(800)
      t.check('终止成功 legal_state=terminated 且 ended_at 非空', one(`SELECT legal_state FROM ct_contract WHERE id='${state.K1}'`) === 'terminated' && one(`SELECT ended_at IS NOT NULL FROM ct_contract WHERE id='${state.K1}'`) === 't')
      t.check('终止不回退商机赢单（TBD-57 保守口径）且历史保留', one(`SELECT state FROM crm_opportunity WHERE id='${oppId}'`) === 'won' && one(`SELECT COUNT(*) FROM ct_version WHERE contract_id='${state.K1}'`) === '3')
      await shot(page, '13-contract-terminated.png')

      // 换版场景：owner 新建 K3 → 版本 → 审批消费锁定 → 登记甲方首签(partial) → 管理员换版
      const pageO = ownerUi.page
      await gotoAdmin(pageO, '/contract/contracts')
      await clickByTest(pageO, 'ct-create')
      dlg = await visibleDialog(pageO)
      await fillByTest(dlg, 'ct-entity', entityId)
      await fillByTest(dlg, 'ct-customer', C1)
      await fillByTest(dlg, 'ct-title', 'K3 换版测试合同')
      await fillByTest(dlg, 'ct-kind', '软件销售')
      await fillByTest(dlg, 'ct-source', '直接创建')
      await clickByTest(dlg, 'ct-submit')
      await waitDialogsClosed(pageO)
      await pageO.waitForTimeout(700)
      const k3 = one(`SELECT id FROM ct_contract WHERE title='K3 换版测试合同' ORDER BY created_at DESC LIMIT 1`)
      await gotoAdmin(pageO, `/contract/versions?contract_id=${k3}`)
      await clickByTest(pageO, 'ver-create')
      dlg = await visibleDialog(pageO)
      await fillByTest(dlg, 'ver-form-contract', k3)
      await clickByTest(dlg, 'ver-submit')
      await waitDialogsClosed(pageO)
      await pageO.waitForTimeout(700)
      const k3v = one(`SELECT id FROM ct_version WHERE contract_id='${k3}' ORDER BY revision LIMIT 1`)
      const apprK3 = seedApproval('ct_version', k3v, 'sm0303-1-a03', 1, owner.accountId, adminAccountId)
      await clickByTest(pageO, 'ver-action-sm0303-1-a01')
      await submitActionDialog(pageO, { reason: 'K3 送审并消费审批单', approval: apprK3 })
      await pageO.waitForTimeout(700)
      t.check('K3 版本锁定', one(`SELECT state FROM ct_version WHERE id='${k3v}'`) === 'locked')
      await gotoAdmin(pageO, `/contract/signing?version_id=${k3v}`)
      await pageO.locator('[data-test="sign-version-card"]').waitFor({ state: 'visible', timeout: 10000 })
      await clickByTest(pageO, 'sign-register')
      dlg = await visibleDialog(pageO)
      await fillByTest(dlg, 'sign-signer', '甲方法定代表人')
      await fillByTest(dlg, 'sign-signed-at', '2026-01-05T10:00')
      await fillByTest(dlg, 'sign-evidence', files.signSeller)
      await clickByTest(dlg, 'sign-submit')
      await waitDialogsClosed(pageO)
      await pageO.waitForTimeout(700)
      t.check('K3 首签后 sign_state=partial', one(`SELECT sign_state FROM ct_contract WHERE id='${k3}'`) === 'partial')
      await gotoAdmin(page, `/contract/contracts?focus=${k3}`)
      await page.locator('[data-test="ct-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
      await page.waitForTimeout(500)
      await clickByTest(page, 'ct-action-sm0302-1-a03')
      dlg = await visibleDialog(page)
      t.check('换版缺处置依据时确认禁用', await dlg.locator('[data-test="b3-confirm-submit"]').first().isDisabled())
      await submitActionDialog(page, { reason: '原签件已依法处置，换版重新签署', evidence: files.deliveryEvidence })
      await page.waitForTimeout(800)
      t.check('换版成功 partial→unsigned 且 signed_on 清空', one(`SELECT sign_state FROM ct_contract WHERE id='${k3}'`) === 'unsigned' && one(`SELECT signed_on IS NULL FROM ct_contract WHERE id='${k3}'`) === 't')

      // 作废场景：K2 draft 未签作废
      await gotoAdmin(pageO, '/contract/contracts')
      await clickByTest(pageO, 'ct-create')
      dlg = await visibleDialog(pageO)
      await fillByTest(dlg, 'ct-entity', entityId)
      await fillByTest(dlg, 'ct-customer', C1)
      await fillByTest(dlg, 'ct-title', 'K2 作废测试合同')
      await fillByTest(dlg, 'ct-kind', '软件销售')
      await fillByTest(dlg, 'ct-source', '直接创建')
      await clickByTest(dlg, 'ct-submit')
      await waitDialogsClosed(pageO)
      await pageO.waitForTimeout(700)
      const k2Row = one(`SELECT id || '|' || contract_no FROM ct_contract WHERE title='K2 作废测试合同' ORDER BY created_at DESC LIMIT 1`).split('|')
      await gotoAdmin(page, `/contract/contracts?focus=${k2Row[0]}`)
      await page.locator('[data-test="ct-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
      await page.waitForTimeout(500)
      await clickByTest(page, 'ct-action-sm0302-2-a05')
      await submitActionDialog(page, { reason: '草稿合同作废，释放占用，编号不复用' })
      await page.waitForTimeout(700)
      t.check('作废成功 legal_state=void 且合同号保留不复用', one(`SELECT legal_state FROM ct_contract WHERE id='${k2Row[0]}'`) === 'void' && one(`SELECT COUNT(*) FROM ct_contract WHERE contract_no='${k2Row[1]}'`) === '1')

      // 只读角色（auditor）：列表可读、写按钮隐藏、写接口 403
      const audUi = await uiLogin(browser, { login: auditor.login })
      await gotoAdmin(audUi.page, `/contract/contracts?focus=${k3}`)
      await audUi.page.locator('[data-test="ct-detail-card"]').waitFor({ state: 'visible', timeout: 10000 })
      await audUi.page.waitForTimeout(500)
      t.check('只读审计角色可见合同全景', (await audUi.page.locator('[data-test="ct-detail-title"]').innerText()).includes('K3'))
      t.check('只读角色不渲染人工写动作按钮', (await audUi.page.locator('[data-test^="ct-action-"]').count()) === 0)
      const audCtx = await realmContext(browser, { realm: 'staff', login: auditor.login })
      const audWrite = await api(audCtx, 'POST', `/api/v1/staff/actions/ct-contract/${k3}/sm0302-1-a03`, { body: { reason: '越权写尝试' } })
      t.check('只读角色直调写接口被拒（403）', audWrite.status === 403, `HTTP ${audWrite.status}`)
      await audCtx.close()
      await audUi.context.close()

      // 同域范围外（outsider）不可见 K1 / 跨主体隐藏合同不可见
      const outUi = await uiLogin(browser, { login: outsider.login })
      const leakReqs = []
      outUi.page.on('request', (r) => {
        if (r.url().includes(`/staff/records/ct-contract/${state.K1}`) || r.url().includes(`/staff/records/ct-contract/${hiddenContractId}`)) leakReqs.push(r.url())
      })
      await gotoAdmin(outUi.page, `/contract/contracts?focus=${state.K1}`)
      await outUi.page.waitForTimeout(600)
      const outList = await outUi.page.locator('body').innerText()
      t.check('范围外销售列表不含 K1 且直访 focus 提示不可见且零详情请求', !outList.includes('K1 软件销售合同') && outList.includes('对象不存在或不可见') && leakReqs.length === 0, leakReqs.join(','))
      const outCtx = await realmContext(browser, { realm: 'staff', login: outsider.login })
      const hiddenDetail = await api(outCtx, 'GET', `/api/v1/staff/records/ct-contract/${hiddenContractId}`)
      const hiddenText = hiddenDetail.text
      t.check('跨主体合同详情被拒（403/404）且不泄露标题', hiddenDetail.status !== 200 && !hiddenText.includes('跨主体隐藏合同'), `HTTP ${hiddenDetail.status}`)
      const outListApi = await api(outCtx, 'GET', '/api/v1/staff/records/ct-contract?limit=100')
      t.check('跨主体/范围外合同不出现在列表 API', !outListApi.text.includes('跨主体隐藏合同') && !outListApi.text.includes(state.K1))
      const outWrite = await api(outCtx, 'POST', `/api/v1/staff/actions/ct-contract/${hiddenContractId}/sm0302-2-a03`, { body: { reason: '越权生效尝试' }, version: 1 })
      t.check('跨主体写动作被拒（403/404）且对象状态不变', outWrite.status !== 200 && one(`SELECT legal_state FROM ct_contract WHERE id='${hiddenContractId}'`) === 'draft', `HTTP ${outWrite.status}`)
      await outCtx.close()
      await outUi.context.close()
    })
    await mgrUi.context.close()
  }

  report.finishedAt = new Date().toISOString()
  fs.writeFileSync(outJson, JSON.stringify(report, null, 2))
  console.log(`\nFINAL SUMMARY: scenarios=${report.summary.total} passed=${report.summary.passed} failed=${report.summary.failed}; backendDefects=${report.backendDefects.length}`)
  syncEvidenceToShared()
  console.log(`RESULT_JSON=${outJson}`)
  console.log(`SHARED_EVIDENCE_DIR=${SHARED_EVIDENCE_DIR}`)
  if (report.summary.failed > 0) process.exitCode = 1
} finally {
  if (adminUi) await adminUi.context.close().catch(() => {})
  await browser.close()
}
