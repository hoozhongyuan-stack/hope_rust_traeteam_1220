#!/usr/bin/env node
/**
 * B4-S1 契约对齐真实 API 走查脚本（REQ-06；UI-06-01 / UI-06-06；API-06-024 / API-06-008；决策 D-019）。
 *
 * 覆盖两条路径（基于合并 03 `b4/backend` `e1e6678` 后的真实 hope-api）：
 *  A 计划取消 sm0602-1-a02：无已生效变更 409 06_024_GUARD、locked 版本仍 409、active/replaced 已生效变更后 200 cancelled 并刷新列表/详情/审计、
 *    booked 计划 422 06_024_STATE、普通财务 fin_cashier（无 a02 权限）UI 无按钮且 API 403 FORBIDDEN。
 *  B 客户预收（contract_id=NULL）核销任意合同 approval_id 强制：UI 缺省拦截且已无勾选降级复选框、服务端缺省 422 06_008_APPROVAL、
 *    UI 无效审批 422 FinErrorAlert 提示且草稿保留、有效审批 200 一次性消费与认领/应收/fin_allocation 精确勾稽。
 *
 * 前置（由运行方启动，脚本内业务动作全部走真实 HTTP API 与浏览器 UI，严禁 page.route mock）：
 *  1) PostgreSQL 18 隔离库（已执行 0015 财务迁移与测试账号/角色种子；默认 127.0.0.1:55448/hope_b4_fe，可用 B4_PG_* 覆盖）；
 *     库内需存在客户上海星海（31000000-...0001）已批客户预收（contract_id IS NULL、available>=2000）、至少一笔该客户未收>=1000 应收、
 *     至少一笔 booked 计划，以及 fin_lead / fin_cashier 测试账号（默认口令可用 B4_TEST_PWD 覆盖）。
 *  2) 合并 e1e6678 后的真实 hope-api（默认经 Vite dev http://localhost:15184 的 /api 代理访问，可用 B4_ALIGN_BASE 覆盖）。
 *
 * SQL 夹具边界（逐条记录到 WORK/fixtures.jsonl，报告中披露）：
 *  - 合成合同 ct_contract / ct_version / ct_line 及变更版本 locked->active 状态推进（复用 C1 元数据，不动既有合同）：用于隔离构造取消前置事实；
 *  - wf_instance 已批准 cross_contract 审批实例（B5 审批中心顺延批次，界面已明示受控夹具口径）：服务端 validate_approval 独立强校验与一次性消费。
 *  其余建分期计划、计划取消、核销分配及被拒绝尝试全部由浏览器 UI / 会话内真实 fetch 调用真实 API。
 *
 * 运行：node apps/admin-web/scripts/e2e-b4-s1-align.mjs [逗号分隔步骤过滤，默认全部按顺序执行]
 */
/* B4-S1 契约对齐真实 API 走查（03 e1e6678 合并后）
 * 路径 A：API-06-024 / sm0602-1-a02 计划取消（409 无变更守卫、409 locked 非已生效、200 生效后取消并刷新、422 booked 06_024_STATE、403 普通财务）
 * 路径 B：API-06-008 / D-019 客户预收 contract_id=NULL 跨合同核销 approval_id 强制（UI 拦截无勾选降级、服务端缺省 422 06_008_APPROVAL、UI 无效审批 422 提示、有效审批 200 一次性消费与账务勾稽）
 * 严格不使用 page.route / mock 响应；全部请求打到真实 hope-api（127.0.0.1:18184，经 Vite 15184 同源代理）。
 */
import fs from 'node:fs'
import path from 'node:path'
import crypto from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { createRequire } from 'node:module'
import { fileURLToPath } from 'node:url'

const require = createRequire(import.meta.url)
function loadChromium() {
  for (const p of ['playwright-core', '/home/trae/preview-pw/node_modules/playwright-core']) {
    try { return require(p).chromium } catch {}
  }
  throw new Error('未找到 playwright-core，请通过 NODE_PATH 指向已安装 playwright-core 的 node_modules')
}
const chromium = loadChromium()

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url))
const REPO_ROOT = path.resolve(SCRIPT_DIR, '../../..')
const BASE = process.env.B4_ALIGN_BASE || 'http://localhost:15184'
const OUT = process.env.B4_ALIGN_OUT_DIR || path.join(REPO_ROOT, 'evidence/b4-s1-align')
const WORK = process.env.B4_ALIGN_WORK_DIR || '/tmp/b4-align'
const PWD = process.env.B4_TEST_PWD || 'FinTest2026@'
const PSQL_BIN = process.env.B4_PSQL_BIN || '/home/trae/pg/usr/lib/postgresql/18/bin/psql'
const PG_PORT = process.env.B4_PG_PORT || '55448'
const PG_DB = process.env.B4_PG_DB || 'hope_b4_fe'
const PG_USER = process.env.B4_PG_USER || 'postgres'
const PG_HOST = process.env.B4_PG_HOST || '127.0.0.1'

fs.mkdirSync(OUT, { recursive: true })
fs.mkdirSync(WORK, { recursive: true })

const IDS = {
  entity: '01a2b003-a9dc-7b69-b9bc-afefc6d690c4',
  leadAccount: '20000000-0000-4000-8000-000000000002',
  leadEmp: '10000000-0000-4000-8000-000000000002',
  cashierAccount: '20000000-0000-4000-8000-000000000003',
  cashierEmp: '10000000-0000-4000-8000-000000000003',
  custA: '31000000-0000-4000-8000-000000000001',
  baseContract1: '32000000-0000-4000-8000-000000000001',
  baseVersion1: '34000000-0000-4000-8000-000000000001',
  baseFixedLine1: '35000000-0000-4000-8000-000000000101',
}

function sql(q) {
  return execFileSync(PSQL_BIN, ['-X', '-q', '-h', PG_HOST, '-p', PG_PORT, '-U', PG_USER, '-d', PG_DB, '-At', '-v', 'ON_ERROR_STOP=1', '-c', q], {
    env: { ...process.env, LD_LIBRARY_PATH: '/home/trae/pg/usr/lib/x86_64-linux-gnu' },
    encoding: 'utf8',
    maxBuffer: 20 * 1024 * 1024,
  }).trim()
}

function sqlFixture(note, q) {
  const out = sql(q)
  fs.appendFileSync(path.join(WORK, 'fixtures.jsonl'), JSON.stringify({ ts: new Date().toISOString(), note, sql: q, out }) + '\n')
  return out
}

function loadJson(file, fallback) {
  return fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')) : fallback
}
function saveJson(file, val) {
  fs.writeFileSync(file, JSON.stringify(val, null, 2))
}
const stateFile = path.join(WORK, 'state.json')
const resultsFile = path.join(WORK, 'results.json')
let state = loadJson(stateFile, {})
let results = loadJson(resultsFile, [])
function patchState(obj) {
  state = { ...state, ...obj }
  saveJson(stateFile, state)
}
function upsertResult(r) {
  results = results.filter((x) => x.id !== r.id).concat(r)
  saveJson(resultsFile, results)
}

function assert(cond, msg) {
  if (!cond) throw new Error('ASSERT FAILED: ' + msg)
}

async function launchBrowser() {
  return chromium.launch({
    executablePath: '/opt/google/chrome/chrome',
    headless: true,
    args: ['--no-sandbox', '--disable-dev-shm-usage', '--disable-gpu', '--no-first-run'],
  })
}

async function newPersona(browser, login) {
  const context = await browser.newContext({
    viewport: { width: 1600, height: 1050 },
    locale: 'zh-CN',
    timezoneId: 'Asia/Shanghai',
  })
  const page = await context.newPage()
  assert(page.listeners('route').length === 0, 'must not register page.route handlers')
  const apiCalls = []
  page.on('request', (req) => {
    try {
      const u = new URL(req.url())
      if (!u.pathname.startsWith('/api/')) return
      const method = req.method()
      let postBody = null
      if (method !== 'GET' && method !== 'HEAD') {
        const raw = req.postData()
        if (raw) {
          try {
            const parsed = JSON.parse(raw)
            if (parsed.password) parsed.password = '<redacted>'
            postBody = parsed
          } catch { postBody = raw.slice(0, 120) }
        }
      }
      req.__b4 = {
        actor: login,
        method,
        url: u.pathname + u.search,
        postBody,
        ifMatch: req.headers()['if-match'] || null,
        idemKey: req.headers()['idempotency-key'] || null,
      }
    } catch {}
  })
  page.on('response', (res) => {
    try {
      const info = res.request().__b4
      if (!info) return
      const ct = res.headers()['content-type'] || ''
      const finish = (jsonBody) => {
        const requestId = (jsonBody && jsonBody.request_id) || res.headers()['x-request-id'] || null
        const rec = {
          ...info,
          status: res.status(),
          code: jsonBody && typeof jsonBody === 'object' ? jsonBody.code || null : null,
          message: jsonBody && typeof jsonBody === 'object' ? jsonBody.message || null : null,
          requestId,
          responseBody: jsonBody && res.status() >= 400 ? jsonBody : undefined,
        }
        apiCalls.push(rec)
        fs.appendFileSync(path.join(WORK, 'network.jsonl'), JSON.stringify({ ts: new Date().toISOString(), ...rec }) + '\n')
      }
      if (ct.includes('json')) res.json().then((j) => finish(j)).catch(() => finish(null))
      else finish(null)
    } catch {}
  })

  await page.goto(`${BASE}/login`, { waitUntil: 'domcontentloaded' })
  await page.getByPlaceholder('请输入登录名').fill(login)
  await page.getByPlaceholder('请输入口令').fill(PWD)
  await page.locator('button.el-button--primary:visible').first().click()
  await page.waitForURL((u) => !u.pathname.startsWith('/login'), { timeout: 25000 })
  await page.waitForSelector('aside, .el-menu, [class*="sidebar"], header', { timeout: 15000 }).catch(() => {})
  return { context, page, login, apiCalls }
}

async function shot(page, name, fullPage = false) {
  await page.screenshot({ path: path.join(OUT, name), fullPage, timeout: 25000 })
  return name
}

async function fillAny(locator, value) {
  const el = await locator.first().elementHandle()
  const tag = await el.evaluate((e) => (e.tagName || '').toUpperCase())
  if (tag === 'INPUT' || tag === 'TEXTAREA') await locator.first().fill(value)
  else await locator.locator('input, textarea').first().fill(value)
}

async function valueAny(locator) {
  const el = await locator.first().elementHandle()
  const tag = await el.evaluate((e) => (e.tagName || '').toUpperCase())
  if (tag === 'INPUT' || tag === 'TEXTAREA') return locator.first().inputValue()
  return locator.locator('input, textarea').first().inputValue()
}

async function apiFetchInPage(page, { method = 'POST', path: apiPath, body, ifMatch }) {
  return page.evaluate(async ({ method, apiPath, body, ifMatch }) => {
    const csrfRes = await fetch('/api/v1/auth/csrf', { credentials: 'include' })
    const csrfJson = await csrfRes.json().catch(() => null)
    const csrf = csrfJson && csrfJson.data && csrfJson.data.csrf
    const headers = {
      'Content-Type': 'application/json',
      'X-CSRF-Token': csrf || '',
      'Idempotency-Key': crypto.randomUUID(),
    }
    if (ifMatch !== undefined && ifMatch !== null) headers['If-Match'] = `"${ifMatch}"`
    const res = await fetch(apiPath, {
      method,
      credentials: 'include',
      headers,
      body: body ? JSON.stringify(body) : undefined,
    })
    const text = await res.text()
    let json = null
    try { json = JSON.parse(text) } catch {}
    return {
      csrfHttp: csrfRes.status,
      status: res.status,
      body: json || text,
      requestId: (json && json.request_id) || res.headers.get('x-request-id'),
      ifMatch: headers['If-Match'],
      idemKey: headers['Idempotency-Key'],
    }
  }, { method, apiPath, body, ifMatch })
}

function queryPlan(id) {
  const raw = sql(`SELECT row_to_json(t) FROM (SELECT id, version_id, contract_id, installment, amount, status, row_version FROM fin_plan WHERE id='${id}') t`)
  return raw ? JSON.parse(raw) : null
}
function queryClaim(id) {
  const raw = sql(`SELECT row_to_json(t) FROM (SELECT id, contract_id, customer_id, status, amount::float8 AS amount_num, amount, allocated, frozen, refunded, row_version, (amount - allocated - frozen - refunded)::text AS available FROM fin_claim WHERE id='${id}') t`)
  return raw ? JSON.parse(raw) : null
}
function queryAr(id) {
  const raw = sql(`SELECT row_to_json(t) FROM (SELECT id, ar_no, original_amount, allocated, outstanding, status, row_version FROM fin_receivable WHERE id='${id}') t`)
  return raw ? JSON.parse(raw) : null
}

function cloneInsert(table, overrides, whereSql) {
  const cols = sql(`SELECT column_name FROM information_schema.columns WHERE table_schema='public' AND table_name='${table}' ORDER BY ordinal_position`).split('\n').filter(Boolean)
  const expr = cols.map((c) => (Object.prototype.hasOwnProperty.call(overrides, c) ? `${overrides[c]} AS ${c}` : c)).join(', ')
  return `INSERT INTO ${table} (${cols.join(',')}) SELECT ${expr} FROM ${table} WHERE ${whereSql} RETURNING id`
}

// ---------------------------------------------------------------------------
// Steps
// ---------------------------------------------------------------------------
const steps = {}

steps.prep = async () => {
  // 预收认领：优先取既有客户预收 claimA1（contract_id=NULL），不可用则动态选同条件可用额 >= 2000 的已批预收
  let claim = queryClaim('01a2b045-5eac-7ebf-8cb8-531eca9cc383')
  if (!claim || claim.status !== 'approved' || claim.contract_id !== null || Number(claim.available) < 2000) {
    const alt = sql(`SELECT id FROM fin_claim WHERE contract_id IS NULL AND status='approved' AND (amount - allocated - frozen - refunded) >= 2000 ORDER BY created_at DESC LIMIT 1`)
    assert(alt, '需要一条 contract_id=NULL 的已批且可用额≥2000 认领')
    claim = queryClaim(alt.split('\n')[0])
  }
  // 目标应收：同客户、同主体（经资金账户主体）、同币种、未收>=1000 且 contract_id 非空
  const arRows = sql(`
    SELECT ar.id || '|' || ar.ar_no || '|' || p.contract_id || '|' || ar.outstanding::text
    FROM fin_receivable ar
    JOIN fin_plan p ON p.id = ar.plan_id
    JOIN fin_claim c ON c.id = '${claim.id}'
    JOIN fin_receipt r ON r.id = c.receipt_id
    LEFT JOIN fin_bank_account ba ON ba.id = r.account_id
    WHERE p.customer_id = c.customer_id
      AND p.currency = r.currency
      AND (ba.entity_id IS NULL OR p.entity_id = ba.entity_id)
      AND ar.status IN ('unpaid','partial')
      AND ar.outstanding >= 1000
      AND p.contract_id IS NOT NULL
      AND ar.id = '01a2b039-5655-7449-a5fd-eae795a59c49'
  `).split('\n').filter(Boolean)
  let targetArId = '01a2b039-5655-7449-a5fd-eae795a59c49'
  if (!arRows.length) {
    const anyAr = sql(`
      SELECT ar.id FROM fin_receivable ar JOIN fin_plan p ON p.id=ar.plan_id
      JOIN fin_claim c ON c.id='${claim.id}' JOIN fin_receipt r ON r.id=c.receipt_id
      LEFT JOIN fin_bank_account ba ON ba.id=r.account_id
      WHERE p.customer_id=c.customer_id AND p.currency=r.currency AND (ba.entity_id IS NULL OR p.entity_id=ba.entity_id)
        AND ar.status IN ('unpaid','partial') AND ar.outstanding>=1000 AND p.contract_id IS NOT NULL
      ORDER BY ar.due_on LIMIT 1`)
    targetArId = anyAr.split('\n')[0]
  }
  const targetAr = queryAr(targetArId)
  const targetContractId = sql(`SELECT contract_id FROM fin_plan p JOIN fin_receivable ar ON ar.plan_id=p.id WHERE ar.id='${targetArId}'`)
  assert(claim.contract_id === null, '预收认领 contract_id 必须为 NULL')

  // 合成合同 CA / CB（克隆 C1 非空元数据，覆盖 id/no/金额/收款条款），不动既有合同
  const noA = `HT-2026-CXLA-${String(Date.now()).slice(-6)}`
  const noB = `HT-2026-CXLB-${String(Date.now()).slice(-6)}`
  const cxA = crypto.randomUUID()
  const cxB = crypto.randomUUID()
  const v1A = crypto.randomUUID()
  const v1B = crypto.randomUUID()
  const v2A = crypto.randomUUID()

  for (const [tag, cid, vid, lno, no, amt, on] of [
    ['A', cxA, v1A, crypto.randomUUID(), noA, '50000.00', '2027-03-31'],
    ['B', cxB, v1B, crypto.randomUUID(), noB, '30000.00', '2027-04-30'],
  ]) {
    const pt = JSON.stringify({ items: [{ installment: 1, amount: amt, trigger: 'fixed_date', fixed_on: on, term_days: 30 }] })
    const q1 = cloneInsert('ct_contract', {
      id: `'${cid}'`, contract_no: `'${no}'`, title: `'B4-S1契约对齐走查合成合同${tag}'`,
      active_revision: '1', sign_state: `'signed'`, legal_state: `'active'`, currency: `'CNY'`,
      created_at: 'now()', updated_at: 'now()', row_version: '1',
    }, `id='${IDS.baseContract1}'`)
    sqlFixture(`创建合成合同${tag}（克隆 C1 主体/客户/部门/负责人等元数据）`, q1)
    const q2 = cloneInsert('ct_version', {
      id: `'${vid}'`, contract_id: `'${cid}'`, revision: '1', prior_id: 'NULL',
      state: `'active'`, effective_at: 'now()', author_id: `'${IDS.leadEmp}'`,
      payment_terms: `'${pt}'::jsonb`, fixed_amount: amt, estimated_amount: amt, net_amount: amt, tax: '0', discount: '0',
      created_at: 'now()', updated_at: 'now()', row_version: '1',
    }, `id='${IDS.baseVersion1}'`)
    sqlFixture(`创建合同${tag}的 V1 active 版本（含单期 payment_terms）`, q2)
    const q3 = cloneInsert('ct_line', {
      id: `'${lno}'`, version_id: `'${vid}'`, line_no: '1', stable_key: `'${crypto.randomUUID()}'`,
      title: `'软件许可固定费用（对齐走查合成）'`, pricing: `'fixed'`, qty: '1', unit_price: amt,
      tax_rate: '0', tax: '0', discount: '0', amount: amt, gift: 'false',
      created_at: 'now()', updated_at: 'now()', row_version: '1',
    }, `id='${IDS.baseFixedLine1}'`)
    sqlFixture(`创建合同${tag} V1 的非浮动 ct_line 使基数=${amt}`, q3)
  }

  patchState({
    claimAdvId: claim.id,
    targetArId,
    targetArNo: targetAr.ar_no,
    targetContractId,
    cxA, noA, cxAV1: v1A, cxAV2: v2A,
    cxB, noB, cxBV1: v1B,
    claimBeforeAll: claim,
    targetArBeforeAll: targetAr,
  })
  return { claimId: claim.id, targetArId, targetArNo: targetAr.ar_no, targetContractId, noA, noB, cxA, cxB, note: '合成 ct_contract/ct_version/ct_line 为 SQL 夹具（透明披露）；fin_plan 由 UI 真实 API 创建' }
}

async function createPlanUi(page, { versionId, contractId, amountText, tag }) {
  await page.goto(`${BASE}/finance/plans`, { waitUntil: 'domcontentloaded' })
  await page.waitForSelector('[data-testid="btn-create-plan"]', { timeout: 20000 })
  await page.locator('[data-testid="btn-create-plan"]').click()
  const dlg = page.locator('[data-testid="plan-create-dialog"]:visible')
  await dlg.waitFor({ state: 'visible', timeout: 10000 })
  await dlg.locator('input[placeholder="填写 ct_version.id UUID"]').fill(versionId)
  await dlg.locator('button').filter({ hasText: '读取版本' }).first().click()
  const importBtn = dlg.locator('[data-testid="import-terms-btn"]')
  await importBtn.waitFor({ state: 'visible', timeout: 15000 })
  await importBtn.click()
  await page.waitForFunction((exp) => document.querySelector('[data-testid="plan-sum-value"]')?.textContent?.trim() === exp, amountText, { timeout: 8000 })

  const ownerItem = dlg.locator('.el-form-item').filter({ hasText: '负责人（owner_id' })
  const ownerInput = ownerItem.locator('input[placeholder="员工 ID（org_employee.id UUID）"]')
  if (await ownerInput.count()) {
    await ownerInput.first().fill(IDS.leadEmp)
  } else {
    await ownerItem.locator('.el-select').first().click()
    const opt = page.locator('.el-select-dropdown__item:visible').filter({ hasText: '林财务主管' }).first()
    await opt.waitFor({ state: 'visible', timeout: 8000 })
    await opt.click()
  }

  await shot(page, `cancel-00${tag === 'A' ? 'a' : 'b'}-create-plan-${tag}-form.png`)
  const [resp] = await Promise.all([
    page.waitForResponse((r) => r.url().includes('/api/v1/staff/receivable-plans') && r.request().method() === 'POST', { timeout: 20000 }),
    dlg.locator('[data-testid="plan-create-submit"]').click(),
  ])
  const body = await resp.json().catch(() => null)
  assert(resp.status() === 200 || resp.status() === 201, `create plan HTTP ${resp.status()} body=${JSON.stringify(body)?.slice(0, 300)}`)
  await page.locator('[data-testid="plan-create-dialog"]').waitFor({ state: 'hidden', timeout: 10000 })
  const row = sql(`SELECT id || '|' || row_version FROM fin_plan WHERE version_id='${versionId}' AND status='waiting' ORDER BY created_at DESC LIMIT 1`).split('|')
  assert(row[0], 'UI 建计划后库内应有 waiting 计划')
  return { planId: row[0], rowVersion: Number(row[1]), httpStatus: resp.status(), requestId: (body && body.request_id) || resp.headers()['x-request-id'] }
}

async function filterPlansByContract(page, contractId) {
  const item = page.locator('.el-form-item').filter({ hasText: '合同 ID（contract_id）' }).first()
  await item.locator('input').fill(contractId)
  await page.locator('[data-testid="plan-filter-submit"]').click()
  await page.waitForFunction(() => {
    const rows = document.querySelectorAll('[data-testid="plans-table"] .el-table__body tr')
    return rows.length >= 1
  }, null, { timeout: 15000 })
}

// 使用共享 browser 的各步骤封装（每个步骤自开自关 context，失败也留截图）
let sharedBrowser = null
async function getBrowser() {
  if (!sharedBrowser || !sharedBrowser.isConnected()) sharedBrowser = await launchBrowser()
  return sharedBrowser
}

steps.a0_create_plans = async () => {
  const browser = await getBrowser()
  const p = await newPersona(browser, 'fin_lead')
  try {
    const rA = await createPlanUi(p.page, { versionId: state.cxAV1, contractId: state.cxA, amountText: '50000.00', tag: 'A' })
    const rB = await createPlanUi(p.page, { versionId: state.cxBV1, contractId: state.cxB, amountText: '30000.00', tag: 'B' })
    patchState({ planAId: rA.planId, planAInitialRv: rA.rowVersion, planBId: rB.planId, planBInitialRv: rB.rowVersion })
    return { planACreated: rA, planBCreated: rB }
  } finally { await p.context.close() }
}

async function runCancelAttempt(page, planId, reason, shotName) {
  await page.goto(`${BASE}/finance/plans`, { waitUntil: 'domcontentloaded' })
  await page.waitForSelector('[data-testid="plan-filter-submit"]', { timeout: 20000 })
  await filterPlansByContract(page, state.cxA)
  const cancelBtn = page.locator('[data-testid="plan-cancel-btn"]').first()
  await cancelBtn.waitFor({ state: 'visible', timeout: 10000 })
  await cancelBtn.click()
  const submitBtn = page.locator('[data-testid="action-submit-btn"]:visible')
  await submitBtn.waitFor({ state: 'visible', timeout: 10000 })
  const pageText = await page.locator('body').innerText()
  assert(!pageText.includes('路由缺陷') && !pageText.includes('transition_plan_book'), '页面不得再出现后端路由缺陷专项说明')
  assert(pageText.includes('active/replaced'), '取消弹窗须展示 D-019 取消前提（active/replaced 或终止/作废）')
  const ta = page.locator('.el-dialog:visible textarea:visible').first()
  await ta.fill(reason)
  const [resp] = await Promise.all([
    page.waitForResponse((r) => r.url().includes(`/api/v1/staff/actions/fin-plan/${planId}/sm0602-1-a02`) && r.request().method() === 'POST', { timeout: 20000 }),
    submitBtn.click(),
  ])
  const body = await resp.json().catch(() => null)
  await page.locator('[data-testid="fin-error-alert"]:visible').waitFor({ state: 'visible', timeout: 8000 }).catch(() => {})
  if (shotName) await shot(page, shotName, true)
  return {
    httpStatus: resp.status(),
    body,
    requestId: (body && body.request_id) || resp.headers()['x-request-id'],
    dialogStillOpen: await submitBtn.isVisible(),
    reasonValue: await ta.inputValue().catch(() => null),
    alertCode: await page.locator('[data-testid="fin-error-alert"]').first().getAttribute('data-code').catch(() => null),
    pageHasRouteGapText: (await page.locator('body').innerText()).includes('路由缺陷'),
  }
}

steps.a1_guard_409_no_change = async () => {
  const browser = await getBrowser()
  const p = await newPersona(browser, 'fin_lead')
  try {
    const before = queryPlan(state.planAId)
    const r = await runCancelAttempt(p.page, state.planAId, '客户补充协议尚未签订，验证无已生效变更取消守卫', 'cancel-01-guard-409-no-change.png')
    const after = queryPlan(state.planAId)
    assert(r.httpStatus === 409, `预期 409，实得 ${r.httpStatus} ${JSON.stringify(r.body)}`)
    assert(r.body && r.body.code === '06_024_GUARD', `预期 06_024_GUARD，实得 ${r.body && r.body.code}`)
    assert(r.dialogStillOpen === true, '409 后弹窗应保持打开')
    assert(r.reasonValue === '客户补充协议尚未签订，验证无已生效变更取消守卫', 'reason 草稿应保留')
    assert(r.alertCode === '06_024_GUARD', 'FinErrorAlert data-code 应为 06_024_GUARD')
    assert(r.pageHasRouteGapText === false, '不得再出现路由缺陷文案')
    assert(after.status === 'waiting' && Number(after.row_version) === Number(before.row_version), 'DB 计划状态与版本应保持不变')
    return { requestId: r.requestId, httpStatus: r.httpStatus, code: r.body.code, message: r.body.message, beforeRv: before.row_version, afterRv: after.row_version, afterStatus: after.status, dialogStillOpen: r.dialogStillOpen, reasonPreserved: true, screenshot: 'cancel-01-guard-409-no-change.png' }
  } finally { await p.context.close() }
}

steps.a2_locked_v2_409 = async () => {
  const q = cloneInsert('ct_version', {
    id: `'${state.cxAV2}'`, contract_id: `'${state.cxA}'`, revision: '2', prior_id: `'${state.cxAV1}'`,
    state: `'locked'`, effective_at: 'NULL', author_id: `'${IDS.leadEmp}'`,
    created_at: 'now()', updated_at: 'now()', row_version: '1',
  }, `id='${state.cxAV1}'`)
  const v2id = sqlFixture('插入 revision=2 但 state=locked 的版本（验证 locked 不算已生效变更）', q)
  patchState({ v2InsertReturned: v2id })

  const browser = await getBrowser()
  const p = await newPersona(browser, 'fin_lead')
  try {
    const before = queryPlan(state.planAId)
    const r = await runCancelAttempt(p.page, state.planAId, '补充协议 V2 仅 locked 锁定未生效，验证仍拒绝取消', 'cancel-02-locked-v2-409.png')
    const after = queryPlan(state.planAId)
    assert(r.httpStatus === 409 && r.body && r.body.code === '06_024_GUARD', `locked V2 预期 409 06_024_GUARD，实得 ${r.httpStatus} ${JSON.stringify(r.body)}`)
    assert(after.status === 'waiting' && Number(after.row_version) === Number(before.row_version), 'DB 计划应保持 waiting 且版本不变')
    assert(r.pageHasRouteGapText === false, '不得再出现路由缺陷文案')
    return { v2Id: state.cxAV2, v2State: 'locked', requestId: r.requestId, httpStatus: r.httpStatus, code: r.body.code, message: r.body.message, afterStatus: after.status, afterRv: after.row_version, screenshot: 'cancel-02-locked-v2-409.png' }
  } finally { await p.context.close() }
}

steps.a3_active_v2_200_refresh = async () => {
  sqlFixture('同一事务将原 V1 active->replaced、V2 locked->active（满足单 active 版本唯一约束）并同步合同 active_revision=2 后执行真实 UI 取消', `
    BEGIN;
    UPDATE ct_version SET state='replaced', updated_at=now(), row_version=row_version+1 WHERE id='${state.cxAV1}';
    UPDATE ct_version SET state='active', effective_at=now(), updated_at=now(), row_version=row_version+1 WHERE id='${state.cxAV2}';
    UPDATE ct_contract SET active_revision=2, updated_at=now(), row_version=row_version+1 WHERE id='${state.cxA}';
    COMMIT;
  `)

  const browser = await getBrowser()
  const p = await newPersona(browser, 'fin_lead')
  try {
    await p.page.goto(`${BASE}/finance/plans`, { waitUntil: 'domcontentloaded' })
    await p.page.waitForSelector('[data-testid="plan-filter-submit"]', { timeout: 20000 })
    await filterPlansByContract(p.page, state.cxA)
    const before = queryPlan(state.planAId)
    const [detailResp] = await Promise.all([
      p.page.waitForResponse((r) => r.url().includes(`/records/fin-plan/${state.planAId}`) && r.request().method() === 'GET', { timeout: 15000 }),
      p.page.locator('[data-testid="plans-table"] .el-table__body tr').first().locator('button').filter({ hasText: '详情' }).click(),
    ])
    await p.page.waitForFunction(() => document.querySelector('[data-testid="plan-detail-drawer"]')?.textContent?.includes('waiting'), null, { timeout: 10000 })
    await p.page.locator('[data-testid="plan-detail-drawer"]').waitFor({ state: 'visible' })
    await shot(p.page, 'cancel-03a-detail-before-cancel-waiting.png')
    assert(detailResp.status() === 200, '详情 API-06-066 读取 200')

    // 直接通过详情行（抽屉打开时表格被遮罩，先关抽屉再用行按钮打开取消弹窗；取消后重新打开抽屉验证刷新）
    await p.page.keyboard.press('Escape')
    await p.page.locator('[data-testid="plan-detail-drawer"]').waitFor({ state: 'hidden', timeout: 8000 })

    await p.page.locator('[data-testid="plan-cancel-btn"]').first().click()
    const submitBtn = p.page.locator('[data-testid="action-submit-btn"]:visible')
    await submitBtn.waitFor({ state: 'visible', timeout: 10000 })
    const reason = '合同补充协议 V2 已生效，按 API-06-024 取消原未触发预测计划'
    await p.page.locator('.el-dialog:visible textarea:visible').first().fill(reason)
    const [resp] = await Promise.all([
      p.page.waitForResponse((r) => r.url().includes(`/api/v1/staff/actions/fin-plan/${state.planAId}/sm0602-1-a02`) && r.request().method() === 'POST', { timeout: 20000 }),
      submitBtn.click(),
    ])
    const body = await resp.json().catch(() => null)
    assert(resp.status() === 200, `预期 200，实得 ${resp.status()} ${JSON.stringify(body)}`)
    assert(body && body.data && body.data.status === 'cancelled', `data.status 应为 cancelled：${JSON.stringify(body && body.data)}`)
    assert(body.data.action_code === 'sm0602-1-a02', `action_code 应为 sm0602-1-a02，实得 ${body.data.action_code}`)
    assert(Number(body.data.row_version) === Number(before.row_version) + 1, '响应 row_version 应 +1')
    await submitBtn.waitFor({ state: 'hidden', timeout: 10000 })

    // 计划列表自动刷新为已取消，取消按钮消失
    await p.page.waitForFunction(() => {
      const table = document.querySelector('[data-testid="plans-table"]')
      if (!table) return false
      return table.textContent.includes('已取消') && table.querySelectorAll('[data-testid="plan-cancel-btn"]').length === 0
    }, null, { timeout: 10000 })
    await shot(p.page, 'cancel-03-200-cancelled-list-refreshed.png', true)

    // 打开详情抽屉（API-06-066）核对已取消状态与 row_version
    await p.page.locator('[data-testid="plans-table"] .el-table__body tr').first().locator('button').filter({ hasText: '详情' }).click()
    await p.page.waitForFunction(() => document.querySelector('[data-testid="plan-detail-drawer"]')?.textContent?.includes('cancelled'), null, { timeout: 10000 })
    await shot(p.page, 'cancel-04-detail-drawer-cancelled.png')

    const after = queryPlan(state.planAId)
    assert(after.status === 'cancelled' && Number(after.row_version) === Number(before.row_version) + 1, 'DB 计划应为 cancelled 且版本 +1')
    const arCount = Number(sql(`SELECT count(*) FROM fin_receivable WHERE plan_id='${state.planAId}'`))
    assert(arCount === 0, '取消不得生成应收')
    const auditRaw = sql(`SELECT row_to_json(t) FROM (SELECT id, action, object_type, object_id, result, account_id, changes FROM sys_audit WHERE object_type='fin_plan' AND object_id='${state.planAId}' AND result='allow' AND changes->'after'->>'status'='cancelled' ORDER BY created_at DESC LIMIT 1) t`)
    const audit = auditRaw ? JSON.parse(auditRaw) : null
    assert(audit, 'sys_audit 须存在取消审计事件（changes.after.status=cancelled）')

    return {
      requestId: (body && body.request_id) || resp.headers()['x-request-id'],
      httpStatus: resp.status(),
      actionCode: body.data.action_code,
      beforeStatus: before.status, beforeRv: before.row_version,
      afterStatus: after.status, afterRv: after.row_version,
      responseData: body.data,
      receivableCount: arCount,
      auditRow: audit,
      listRefreshedToCancelled: true,
      cancelButtonGone: true,
      screenshots: ['cancel-03a-detail-before-cancel-waiting.png', 'cancel-03-200-cancelled-list-refreshed.png', 'cancel-04-detail-drawer-cancelled.png'],
    }
  } finally { await p.context.close() }
}

steps.a4_booked_422_state = async () => {
  const bookedRaw = sql(`SELECT id || '|' || row_version FROM fin_plan WHERE status='booked' ORDER BY created_at DESC LIMIT 1`).split('|')
  const bookedId = bookedRaw[0]
  const bookedRv = Number(bookedRaw[1])
  assert(bookedId, '库内需存在 booked 计划')

  const browser = await getBrowser()
  const p = await newPersona(browser, 'fin_lead')
  try {
    await p.page.goto(`${BASE}/finance/plans`, { waitUntil: 'domcontentloaded' })
    await p.page.waitForSelector('[data-testid="plan-filter-submit"]', { timeout: 20000 })
    // 清空合同筛选并筛状态 booked（已入账）
    const contractItem = p.page.locator('.el-form-item').filter({ hasText: '合同 ID（contract_id）' }).first()
    await contractItem.locator('input').fill('')
    const statusItem = p.page.locator('.el-form-item').filter({ has: p.page.locator('label', { hasText: '状态' }) }).first()
    await statusItem.locator('.el-select').click()
    await p.page.locator('.el-select-dropdown__item:visible').filter({ hasText: '已入账' }).first().click()
    await Promise.all([
      p.page.waitForResponse((r) => r.url().includes('fin-plan') && r.url().includes('status=booked') && r.request().method() === 'GET', { timeout: 15000 }),
      p.page.locator('[data-testid="plan-filter-submit"]').click(),
    ])
    await p.page.waitForFunction(() => {
      const rows = Array.from(document.querySelectorAll('[data-testid="plans-table"] .el-table__body tr'))
      return rows.length >= 1 && rows.every((r) => r.textContent.includes('已入账') && !r.textContent.includes('待触发'))
    }, null, { timeout: 10000 })
    const cancelBtnCount = await p.page.locator('[data-testid="plans-table"] [data-testid="plan-cancel-btn"]').count()
    assert(cancelBtnCount === 0, 'booked 列表行不得显示取消按钮')
    await shot(p.page, 'cancel-05-booked-rows-no-cancel-btn.png', true)

    const res = await apiFetchInPage(p.page, {
      method: 'POST',
      path: `/api/v1/staff/actions/fin-plan/${bookedId}/sm0602-1-a02`,
      body: { reason: '对已入账 booked 计划发起取消以验证 422 06_024_STATE（页面无入口，按 API 契约直接复核）' },
      ifMatch: bookedRv,
    })
    const after = queryPlan(bookedId)
    assert(res.status === 422, `booked 取消预期 HTTP 422，实得 ${res.status} ${JSON.stringify(res.body)}`)
    assert(res.body && res.body.code === '06_024_STATE', `预期 code 06_024_STATE，实得 ${res.body && res.body.code}`)
    assert(after.status === 'booked' && Number(after.row_version) === bookedRv, 'booked 计划状态与版本不得变化')
    return {
      bookedPlanId: bookedId,
      httpStatus: res.status,
      code: res.body.code,
      message: res.body.message,
      requestId: res.requestId,
      ifMatch: res.ifMatch,
      idemKey: res.idemKey,
      afterStatus: after.status,
      afterRv: after.row_version,
      uiCancelButtonCountOnBookedFilter: cancelBtnCount,
      screenshot: 'cancel-05-booked-rows-no-cancel-btn.png',
    }
  } finally { await p.context.close() }
}

steps.a5_cashier_403_forbidden = async () => {
  const before = queryPlan(state.planBId)
  assert(before && before.status === 'waiting', 'CANCEL-C2 上须存在 waiting 计划用于 403 测试')
  const browser = await getBrowser()
  const p = await newPersona(browser, 'fin_cashier')
  try {
    await p.page.goto(`${BASE}/finance/plans`, { waitUntil: 'domcontentloaded' })
    await p.page.waitForSelector('[data-testid="plan-filter-submit"]', { timeout: 20000 })
    await filterPlansByContract(p.page, state.cxB)
    await p.page.waitForFunction((cid) => {
      const t = document.querySelector('[data-testid="plans-table"]')
      return t && t.querySelectorAll('.el-table__body tr').length >= 1
    }, state.cxB, { timeout: 10000 })
    const cancelBtnCount = await p.page.locator('[data-testid="plans-table"] [data-testid="plan-cancel-btn"]').count()
    assert(cancelBtnCount === 0, '普通财务页面不得显示取消按钮')
    await shot(p.page, 'cancel-06-cashier-no-cancel-permission.png', true)

    const res = await apiFetchInPage(p.page, {
      method: 'POST',
      path: `/api/v1/staff/actions/fin-plan/${state.planBId}/sm0602-1-a02`,
      body: { reason: '普通财务对 waiting 计划直接调用取消 API 验证 IAM 403 拦截' },
      ifMatch: before.row_version,
    })
    const after = queryPlan(state.planBId)
    assert(res.status === 403, `普通财务取消预期 HTTP 403，实得 ${res.status} ${JSON.stringify(res.body)}`)
    assert(after.status === 'waiting' && Number(after.row_version) === Number(before.row_version), '403 后计划仍 waiting 且版本不变（证明拦截在 IAM 而非守卫）')
    return {
      actor: 'fin_cashier（角色仅 finance：fin_plan:sm0602-1-a01 allow、无 sm0602-1-a02）',
      planId: state.planBId,
      planStatusBefore: before.status,
      httpStatus: res.status,
      code: res.body && res.body.code,
      message: res.body && res.body.message,
      requestId: res.requestId,
      ifMatch: res.ifMatch,
      idemKey: res.idemKey,
      afterStatus: after.status,
      afterRv: after.row_version,
      uiCancelButtonCount: cancelBtnCount,
      screenshot: 'cancel-06-cashier-no-cancel-permission.png',
    }
  } finally { await p.context.close() }
}

async function prepareManualAdvanceAllocation(page, claimId, arNo, amountText) {
  await page.goto(`${BASE}/finance/allocations`, { waitUntil: 'domcontentloaded' })
  await page.waitForSelector('[data-testid="direct-claim-input"]', { timeout: 20000 })
  await fillAny(page.locator('[data-testid="direct-claim-input"]'), claimId)
  await page.locator('[data-testid="direct-claim-load"]').click()
  await page.waitForSelector('[data-testid="claim-balance-bar"]', { timeout: 20000 })
  await page.waitForFunction(() => document.querySelectorAll('[data-testid="alloc-ar-table"] .el-table__body tr').length >= 1, null, { timeout: 20000 })
  // 切换手工模式，指定目标应收
  await page.locator('.el-radio-button').filter({ hasText: '手工指定分摊明细' }).first().click()
  await page.locator('button').filter({ hasText: '清空手工金额' }).first().click()
  const row = page.locator('[data-testid="alloc-ar-table"] .el-table__body tr').filter({ hasText: arNo }).first()
  await row.locator('.el-checkbox').first().click()
  await page.waitForFunction((no) => {
    const tr = Array.from(document.querySelectorAll('[data-testid="alloc-ar-table"] .el-table__body tr')).find((el) => el.textContent.includes(no))
    return tr && tr.querySelector('.el-checkbox')?.classList.contains('is-checked')
  }, arNo, { timeout: 5000 })
  await row.locator('input[placeholder="0.00"]').first().fill(amountText)
  await fillAny(page.locator('[data-testid="alloc-total-input"]'), amountText)
  // 显式选择开放期间（如已自动默认选中则核对）
  const periodSel = page.locator('.el-form-item').filter({ hasText: '入账开放期间 period_id' }).locator('.el-select').first()
  const periodText = await periodSel.innerText()
  if (!/\d{4}-\d{2}-\d{2}/.test(periodText)) {
    await periodSel.click()
    await page.locator('.el-select-dropdown__item:visible').first().click()
  }
  await page.locator('[data-testid="alloc-cross-approval-alert"]').waitFor({ state: 'visible', timeout: 8000 })
}

steps.b1_advance_ui_block_and_server_missing_422 = async () => {
  const browser = await getBrowser()
  const p = await newPersona(browser, 'fin_cashier')
  try {
    await prepareManualAdvanceAllocation(p.page, state.claimAdvId, state.targetArNo, '500.00')
    const crossAlertText = await p.page.locator('[data-testid="alloc-cross-approval-alert"]').innerText()
    assert(crossAlertText.includes('cross_contract') && crossAlertText.includes('06_008_APPROVAL'), '跨合同警示卡须说明强制 cross_contract 审批与 06_008_APPROVAL')
    const approvalField = p.page.locator('[data-testid="fin-approval-field"]')
    await approvalField.waitFor({ state: 'visible' })
    const approvalRequired = (await approvalField.getAttribute('class') || '').includes('is-required')
    assert(approvalRequired, 'approval_id 表单项须带必填标识（is-required）')

    const bodyTextBefore = await p.page.locator('body').innerText()
    assert(!bodyTextBefore.includes('客户预收跨合同场景') && !bodyTextBefore.includes('线下/受控授权依据'), '不得再出现仅前端勾选授权的降级复选框')

    let postCount = 0
    const onReq = (req) => {
      if (req.method() === 'POST' && req.url().includes(`/claims/${state.claimAdvId}/allocations`)) postCount += 1
    }
    p.page.on('request', onReq)
    await p.page.locator('[data-testid="alloc-open-confirm"]').click()
    await p.page.waitForSelector('[data-testid="alloc-form-error"]', { state: 'visible', timeout: 8000 })
    p.page.off('request', onReq)

    const formErr = await p.page.locator('[data-testid="alloc-form-error"]').innerText()
    assert(formErr.includes('cross_contract') && formErr.includes('approval_id'), `前端拦截提示须指明 approval_id/cross_contract：${formErr}`)
    assert(postCount === 0, '前端拦截时不得发出 POST /allocations 请求')
    assert(!(await p.page.locator('[data-testid="alloc-confirm-card"]').isVisible()), '确认卡不得打开')

    await p.page.locator('[data-testid="alloc-form-error"]').scrollIntoViewIfNeeded()
    await shot(p.page, 'advance-01-missing-approval-ui-block-no-checkbox.png', true)
    await shot(p.page, 'advance-01b-approval-field-and-alert.png', false)

    // 服务端缺失 approval_id 的真实 422 06_008_APPROVAL（绕开前端直接打真实 API）
    const liveClaim = queryClaim(state.claimAdvId)
    const periodId = sql(`SELECT id FROM fin_period WHERE status='open' ORDER BY starts_on DESC LIMIT 1`)
    const beforeAlloc = sql(`SELECT allocated || '|' || row_version FROM fin_claim WHERE id='${state.claimAdvId}'`)
    const apiRes = await apiFetchInPage(p.page, {
      method: 'POST',
      path: `/api/v1/staff/claims/${state.claimAdvId}/allocations`,
      body: { period_id: periodId, amount: '500.00' },
      ifMatch: liveClaim.row_version,
    })
    const afterAlloc = sql(`SELECT allocated || '|' || row_version FROM fin_claim WHERE id='${state.claimAdvId}'`)
    assert(apiRes.status === 422 && apiRes.body && apiRes.body.code === '06_008_APPROVAL', `服务端缺省 approval_id 预期 422 06_008_APPROVAL，实得 ${apiRes.status} ${JSON.stringify(apiRes.body)}`)
    assert(beforeAlloc === afterAlloc, '422 拒绝后认领已核销额与版本不得变化')

    return {
      claimId: state.claimAdvId,
      targetAr: { id: state.targetArId, arNo: state.targetArNo, contractId: state.targetContractId },
      ui: {
        crossApprovalAlertVisible: true,
        crossAlertTitle: crossAlertText.split('\n')[0],
        approvalRequiredClass: approvalRequired,
        fallbackCheckboxPresent: false,
        fallbackCheckboxCount: 0,
        formError: formErr,
        postRequestsSentOnBlockedClick: postCount,
        confirmCardOpened: false,
        screenshots: ['advance-01-missing-approval-ui-block-no-checkbox.png', 'advance-01b-approval-field-and-alert.png'],
      },
      serverMissingApproval: {
        httpStatus: apiRes.status,
        code: apiRes.body.code,
        message: apiRes.body.message,
        requestId: apiRes.requestId,
        ifMatch: apiRes.ifMatch,
        idemKey: apiRes.idemKey,
        requestBodySent: { period_id: periodId, amount: '500.00' },
        claimAllocatedUnchanged: beforeAlloc === afterAlloc,
      },
    }
  } finally { await p.context.close() }
}

steps.b2_advance_ui_422_and_valid_200 = async () => {
  const browser = await getBrowser()
  const p = await newPersona(browser, 'fin_cashier')
  try {
    await prepareManualAdvanceAllocation(p.page, state.claimAdvId, state.targetArNo, '500.00')
    const periodId = await sql(`SELECT id FROM fin_period WHERE status='open' ORDER BY starts_on DESC LIMIT 1`)
    const fakeApprovalId = crypto.randomUUID()
    const bogusBefore = queryClaim(state.claimAdvId)

    await fillAny(p.page.locator('[data-testid="fin-approval-field"] input'), fakeApprovalId)
    await p.page.locator('[data-testid="alloc-open-confirm"]').click()
    await p.page.waitForSelector('[data-testid="alloc-confirm-card"]', { state: 'visible', timeout: 8000 })

    const [errResp] = await Promise.all([
      p.page.waitForResponse((r) => r.url().includes(`/api/v1/staff/claims/${state.claimAdvId}/allocations`) && r.request().method() === 'POST', { timeout: 20000 }),
      p.page.locator('[data-testid="alloc-confirm-submit"]').click(),
    ])
    const errBody = await errResp.json().catch(() => null)
    assert(errResp.status() === 422 && errBody && errBody.code === '06_008_APPROVAL', `UI 提交不存在审批单预期 422 06_008_APPROVAL，实得 ${errResp.status()} ${JSON.stringify(errBody)}`)

    await p.page.waitForSelector('[data-testid="fin-error-alert"][data-code="06_008_APPROVAL"]', { state: 'visible', timeout: 8000 })
    const alertText = await p.page.locator('[data-testid="fin-error-alert"][data-code="06_008_APPROVAL"]').innerText()
    assert(alertText.includes('cross_contract') && alertText.includes('客户预收'), 'FinErrorAlert 提示须包含 cross_contract 与客户预收强制审批说明')
    const totalValAfterErr = await valueAny(p.page.locator('[data-testid="alloc-total-input"]'))
    assert(totalValAfterErr === '500.00', `金额草稿应保留 500.00，实得 ${totalValAfterErr}`)
    assert(!(await p.page.locator('[data-testid="alloc-confirm-card"]').isVisible()), '422 后确认卡关闭以露出表单与上方错误提示')
    await p.page.locator('[data-testid="fin-error-alert"][data-code="06_008_APPROVAL"]').evaluate((el) => el.scrollIntoView({ block: 'center' }))
    await shot(p.page, 'advance-02-ui-422-approval-error.png', false)
    const bogusAfter = queryClaim(state.claimAdvId)
    assert(String(bogusAfter.allocated) === String(bogusBefore.allocated), '422 后认领已核销额不变')

    // 有效审批：绑定 resource=fin_allocation, action=cross_contract, object_id=claim_id, source_version=最新 row_version
    const pre = queryClaim(state.claimAdvId)
    const arPre = queryAr(state.targetArId)
    const freshRv = Number(sql(`SELECT row_version FROM fin_claim WHERE id='${state.claimAdvId}'`))
    const approvalId = sqlFixture('生成已批准 cross_contract 审批实例（审批中心 B5 顺延，按既有受控 SQL 夹具提供 wf_instance）', `
      INSERT INTO wf_instance (number, resource, object_id, action, source_version, applicant_id, decided_by, decided_at, state, submitted_at)
      VALUES ('WF-ADV-D19-' || upper(substr(md5(random()::text), 1, 8)), 'fin_allocation', '${state.claimAdvId}', 'cross_contract', ${freshRv}, '${IDS.cashierAccount}', '${IDS.leadAccount}', now(), 'approved', now())
      RETURNING id
    `).split('\n')[0]
    assert(/^[0-9a-f-]{36}$/i.test(approvalId), `approvalId 须为 UUID：${approvalId}`)

    await fillAny(p.page.locator('[data-testid="fin-approval-field"] input'), approvalId)
    // 同步确认输入框可见最新 row_version 绑定要素
    const bindingText = await p.page.locator('[data-testid="fin-approval-field"] pre.binding').innerText()
    assert(bindingText.includes('"source_version": ' + freshRv) || bindingText.includes('"source_version":' + freshRv), `绑定 source_version 须为 ${freshRv}：${bindingText}`)

    await p.page.locator('[data-testid="alloc-open-confirm"]').click()
    await p.page.waitForSelector('[data-testid="alloc-confirm-card"]', { state: 'visible', timeout: 8000 })
    const confirmText = await p.page.locator('[data-testid="alloc-confirm-card"]').innerText()
    assert(confirmText.includes('跨合同抵扣') && confirmText.includes('500.00'), `确认卡须展示跨合同与金额：${confirmText}`)
    await p.page.locator('[data-testid="alloc-confirm-card"]').scrollIntoViewIfNeeded()
    await shot(p.page, 'advance-03-confirm-card-with-approval.png', true)

    const [okResp] = await Promise.all([
      p.page.waitForResponse((r) => r.url().includes(`/api/v1/staff/claims/${state.claimAdvId}/allocations`) && r.request().method() === 'POST', { timeout: 20000 }),
      p.page.locator('[data-testid="alloc-confirm-submit"]').click(),
    ])
    const okBody = await okResp.json().catch(() => null)
    assert(okResp.status() === 200, `有效审批核销预期 HTTP 200，实得 ${okResp.status()} ${JSON.stringify(okBody)}`)
    const allocIds = Array.isArray(okBody?.data?.allocation_ids) ? okBody.data.allocation_ids : []
    assert(allocIds.length >= 1, `响应须含 allocation_ids：${JSON.stringify(okBody)}`)

    await p.page.waitForSelector('[data-testid="allocation-success-box"]', { state: 'visible', timeout: 10000 })
    await p.page.waitForFunction((id) => document.querySelector('[data-testid="allocation-success-box"]')?.textContent?.includes(id), allocIds[0], { timeout: 10000 })
    // 等待认领余额重载彻底完成（el-loading-mask 隐藏/移除，避免截图带遮罩）
    await p.page.waitForFunction(() => {
      const panel = document.querySelector('[data-testid="allocation-panel"]')
      if (!panel) return false
      const masks = Array.from(panel.querySelectorAll('.el-loading-mask'))
      return masks.every((m) => m.style.display === 'none' || m.offsetParent === null)
    }, null, { timeout: 15000 })
    await p.page.locator('[data-testid="allocation-success-box"]').evaluate((el) => el.scrollIntoView({ block: 'center' }))
    await shot(p.page, 'advance-04-advance-200-success.png', false)

    // 台账页签（submitted 事件已驱动父页面切到资金核销单台账并按 claim_id 过滤）
    await p.page.locator('[data-testid="allocations-ledger-table"]').waitFor({ state: 'visible', timeout: 10000 }).catch(() => {})
    const ledgerTable = p.page.locator('[data-testid="allocations-ledger-table"]')
    if (await ledgerTable.count()) {
      await ledgerTable.scrollIntoViewIfNeeded()
      await p.page.waitForFunction((id) => document.querySelector('[data-testid="allocations-ledger-table"]')?.textContent?.includes('500'), allocIds[0], { timeout: 10000 }).catch(() => {})
      await shot(p.page, 'advance-05-ledger-row-with-allocation.png', false)
    }

    // 服务端精确勾稽：认领 allocated +500.00、可用 -500.00；目标 AR outstanding -500.00；fin_allocation 落账；审批一次性消费
    const post = queryClaim(state.claimAdvId)
    const arPost = queryAr(state.targetArId)
    const toCents = (v) => BigInt(Math.round(Number(v) * 100))
    const claimDeltaCents = toCents(post.allocated) - toCents(pre.allocated)
    const arDeltaCents = toCents(arPre.outstanding) - toCents(arPost.outstanding)
    assert(claimDeltaCents === 50000n, `认领 allocated 应增加 500.00（50000 分），实增 ${claimDeltaCents} 分`)
    assert(arDeltaCents === 50000n, `目标应收未收应减少 500.00（50000 分），实减 ${arDeltaCents} 分`)
    const wfRowRaw = sql(`SELECT row_to_json(t) FROM (SELECT id, resource, action, object_id, source_version, applicant_id, decided_by, state, consumed_at, consumed_by FROM wf_instance WHERE id='${approvalId}') t`)
    const wfRow = JSON.parse(wfRowRaw)
    assert(wfRow.consumed_at !== null, '审批实例 consumed_at 必须非空（已被一次性消费）')
    const finAllocRaw = sql(`SELECT row_to_json(t) FROM (SELECT id, allocation_no, claim_id, ar_id, amount::text, approval_id, reviewer_id, period_id FROM fin_allocation WHERE id='${allocIds[0]}') t`)
    const finAlloc = JSON.parse(finAllocRaw)
    assert(finAlloc && finAlloc.claim_id === state.claimAdvId && finAlloc.ar_id === state.targetArId, 'fin_allocation 台账落账须对应本预收认领与目标 AR')
    assert(Math.abs(Number(finAlloc.amount) - 500) < 0.001, `fin_allocation.amount 应为 500.00，实得 ${finAlloc.amount}`)
    assert(finAlloc.approval_id === approvalId, 'fin_allocation.approval_id 须记录本次消费的审批单号')

    // 复用同一审批单应被 422 06_008_APPROVAL 拒绝（一次性消费校验）
    const reuseRes = await apiFetchInPage(p.page, {
      method: 'POST',
      path: `/api/v1/staff/claims/${state.claimAdvId}/allocations`,
      body: { period_id: periodId, amount: '100.00' },
      ifMatch: post.row_version,
    })
    // 注意 reuseRes 未传 approval_id，为单独验证“复用已消费审批单”被拒，下面再带 approval_id 测一次
    const reuseWithId = await apiFetchInPage(p.page, {
      method: 'POST',
      path: `/api/v1/staff/claims/${state.claimAdvId}/allocations`,
      body: { period_id: periodId, amount: '100.00', approval_id: approvalId },
      ifMatch: post.row_version,
    })
    assert(reuseWithId.status === 422 && reuseWithId.body?.code === '06_008_APPROVAL', `复用已消费审批单应返回 422 06_008_APPROVAL，实得 ${reuseWithId.status} ${JSON.stringify(reuseWithId.body)}`)
    assert(reuseRes.status === 422 && reuseRes.body?.code === '06_008_APPROVAL', '再次不传 approval_id 同样 422 06_008_APPROVAL')

    return {
      claimId: state.claimAdvId,
      claimContractId: pre.contract_id,
      ui422OnInvalidApproval: {
        httpStatus: errResp.status(),
        code: errBody.code,
        message: errBody.message,
        requestId: errBody.request_id || errResp.headers()['x-request-id'],
        submittedApprovalId: fakeApprovalId,
        alertTextFirstLines: alertText.split('\n').slice(0, 4),
        amountDraftPreserved: totalValAfterErr,
        confirmCardClosed: true,
        screenshot: 'advance-02-ui-422-approval-error.png',
      },
      approvalFixture: { id: approvalId, resource: 'fin_allocation', action: 'cross_contract', object_id: state.claimAdvId, source_version: freshRv, applicantAccount: IDS.cashierAccount, decidedBy: IDS.leadAccount, via: 'SQL 受控夹具（B5 审批中心页面顺延，界面已明示）' },
      ui200Success: {
        httpStatus: okResp.status(),
        requestId: okBody.request_id || okResp.headers()['x-request-id'],
        responseData: okBody.data,
        successBoxVisible: true,
        screenshots: ['advance-03-confirm-card-with-approval.png', 'advance-04-advance-200-success.png'].concat(await ledgerTable.count() ? ['advance-05-ledger-row-with-allocation.png'] : []),
      },
      reconciliation: {
        claimBefore: { amount: pre.amount, allocated: pre.allocated, available: pre.available, rowVersion: pre.row_version, status: pre.status },
        claimAfter: { amount: post.amount, allocated: post.allocated, available: post.available, rowVersion: post.row_version, status: post.status },
        targetArBefore: { id: arPre.id, arNo: arPre.ar_no, allocated: arPre.allocated, outstanding: arPre.outstanding, rowVersion: arPre.row_version, status: arPre.status },
        targetArAfter: { id: arPost.id, arNo: arPost.ar_no, allocated: arPost.allocated, outstanding: arPost.outstanding, rowVersion: arPost.row_version, status: arPost.status },
        claimAllocatedDelta: '500.00',
        targetArOutstandingDelta: '-500.00',
        finAllocationRow: finAlloc,
        wfInstanceConsumed: wfRow,
      },
      negativeReuse: {
        missingApprovalAgain: { httpStatus: reuseRes.status, code: reuseRes.body?.code, requestId: reuseRes.request_id || reuseRes.body?.request_id },
        consumedApprovalReuse: { httpStatus: reuseWithId.status, code: reuseWithId.body?.code, message: reuseWithId.body?.message, requestId: reuseWithId.body?.request_id },
      },
    }
  } finally { await p.context.close() }
}

async function main() {
  const filter = process.argv[2]
  const only = filter ? filter.split(',') : Object.keys(steps)
  const order = Object.keys(steps).filter((k) => only.includes(k))
  for (const id of order) {
    const t0 = Date.now()
    console.log(`\n>>> [START] ${id}`)
    try {
      const detail = await steps[id]()
      const r = { id, status: 'pass', durationMs: Date.now() - t0, detail }
      upsertResult(r)
      console.log(`<<< [PASS] ${id} (${r.durationMs}ms)`)
    } catch (err) {
      const r = { id, status: 'fail', durationMs: Date.now() - t0, error: String(err && err.stack ? err.stack : err).slice(0, 3000) }
      upsertResult(r)
      console.log(`<<< [FAIL] ${id}: ${r.error}`)
    }
  }
  if (sharedBrowser) await sharedBrowser.close().catch(() => {})
  const failed = results.filter((r) => only.includes(r.id) && r.status !== 'pass')
  console.log(`\nSUMMARY: requested=${order.length}, failed=${failed.length}`)
  if (failed.length) process.exitCode = 1
}

main().catch((e) => {
  console.error(e)
  process.exit(1)
})
