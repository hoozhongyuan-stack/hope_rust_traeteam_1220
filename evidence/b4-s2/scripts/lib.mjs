import fs from 'node:fs'
import path from 'node:path'
import http from 'node:http'
import crypto from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { createRequire } from 'node:module'

const require = createRequire(import.meta.url)
export const chromium = require('/home/trae/preview-pw/node_modules/playwright-core').chromium

export const REPO_ROOT = '/workspace/hope_rust_traeteam_1220-z4x9o0fl'
export const OUT = path.join(REPO_ROOT, 'evidence/b4-s2')
export const WORK = '/tmp/b4s2-e2e'
export const ADMIN_BASE = 'http://localhost:15192'
export const PORTAL_BASE = 'http://localhost:13192'
export const API_BASE = 'http://127.0.0.1:18791'
export const PWD = process.env.B4S2_TEST_PWD || 'AdminTest#2026'

fs.mkdirSync(OUT, { recursive: true })
fs.mkdirSync(WORK, { recursive: true })

export const C = {
  ENTITY_ID: '01a2b0e5-e2ab-7b5f-acdf-cf5faaea2f6e',
  SITE_ID: '01a2b0e5-e2ad-760f-b9fa-501c1c73dbe3',
  CUST_A: '01910000-0000-7000-8000-000000000301',
  CUST_B: '01910000-0000-7000-8000-000000000302',
  CUST_A_NAME: '华东云智科技有限公司',
  CUST_B_NAME: '南岭智造服务有限公司',
  CUST_A_TAX: '91310000TEST0001XX',
  LINE_A1: '01910000-0000-7000-8000-000000000801',
  LINE_A2: '01910000-0000-7000-8000-000000000802',
  LINE_A3: '01910000-0000-7000-8000-000000000804',
  LINE_B1: '01910000-0000-7000-8000-000000000803',
  CONTRACT_A1: '01910000-0000-7000-8000-000000000601',
  CONTRACT_B1: '01910000-0000-7000-8000-000000000603',
  BANK_ACTIVE: '01910000-0000-7000-8000-000000000901',
  BANK_STOPPED: '01910000-0000-7000-8000-000000000902',
  PERIOD_DEC: '01910000-0000-7000-8000-000000000a01',
  CLAIM_MAIN: '01910000-0000-7000-8000-000000000c01',
  CLAIM_CANCEL: '01910000-0000-7000-8000-000000000c02',
  CLAIM_FAIL: '01910000-0000-7000-8000-000000000c03',
  ACC: {
    fin_cashier: '01910000-0000-7000-8000-000000000201',
    fin_lead: '01910000-0000-7000-8000-000000000202',
    fin_reviewer: '01910000-0000-7000-8000-000000000203',
    fin_dual: '01910000-0000-7000-8000-000000000204',
    cust_a_admin: '01910000-0000-7000-8000-000000000401',
    cust_a_plain: '01910000-0000-7000-8000-000000000402',
    cust_b_admin: '01910000-0000-7000-8000-000000000403',
  },
  FILE: {
    fin_cashier: '01910000-0000-7000-8000-000000000911',
    fin_lead: '01910000-0000-7000-8000-000000000912',
    fin_reviewer: '01910000-0000-7000-8000-000000000913',
    fin_dual: '01910000-0000-7000-8000-000000000914',
    sales_a: '01910000-0000-7000-8000-000000000915',
  },
  MAIN_REQ: '01a2b100-eed4-7198-9e46-221c85adf776',
  REJECT_REQ: '01a2b101-405a-7004-ac04-19d367e03258',
  WITHDRAW_REQ: '01a2b101-4061-754b-84b5-2e1ed7218598',
  CUST_B_REQ: '01a2b101-4222-70ec-8c42-c360f190062c',
}

export function sql(q) {
  return execFileSync(
    '/home/trae/pg/usr/lib/postgresql/18/bin/psql',
    ['-X', '-q', '-h', '127.0.0.1', '-p', '55461', '-U', 'postgres', '-d', 'hope_b4s2', '-At', '-v', 'ON_ERROR_STOP=1', '-c', q],
    {
      env: { ...process.env, LD_LIBRARY_PATH: '/home/trae/pg/usr/lib/x86_64-linux-gnu', PGPASSWORD: process.env.B4_PG_PWD || 'PgS2Root#2026' },
      encoding: 'utf8',
      maxBuffer: 20 * 1024 * 1024,
    },
  ).trim()
}

export function sqlFixture(note, q) {
  const out = sql(q)
  fs.appendFileSync(path.join(OUT, 'sql-fixtures.jsonl'), JSON.stringify({ ts: new Date().toISOString(), note, sql: q, out }) + '\n')
  return out
}

export function seedApproval(resource, objectId, action, sourceVersion, applicantAccountId, decidedByAccountId = C.ACC.fin_reviewer) {
  const num = `AP-B4S2-${crypto.randomUUID().replace(/-/g, '').slice(0, 12)}`
  const q =
    `INSERT INTO wf_instance (number, resource, object_id, source_version, action, applicant_id, state, decided_by, decided_at, submitted_at, created_at, updated_at, consumed_at) ` +
    `VALUES ('${num}', '${resource}', '${objectId}', ${Number(sourceVersion)}, '${action}', '${applicantAccountId}', 'approved', '${decidedByAccountId}', now(), now(), now(), now(), NULL) RETURNING id;`
  const wid = sqlFixture(`审批实例夹具（B5 审批中心顺延批次）：${resource} ${action} 对象 ${objectId}，申请人账号 ${applicantAccountId}，决定人 ${decidedByAccountId}，source_version=${sourceVersion}`, q).split('\n').pop().trim()
  return { id: wid, number: num }
}

export function httpRaw(urlStr, opts = {}) {
  return new Promise((resolve, reject) => {
    const u = new URL(urlStr)
    const headers = { ...(opts.headers || {}) }
    let bodyBuf = null
    if (opts.body !== undefined && opts.body !== null) {
      bodyBuf = Buffer.isBuffer(opts.body) ? opts.body : Buffer.from(typeof opts.body === 'string' ? opts.body : JSON.stringify(opts.body))
      if (!headers['Content-Type'] && !headers['content-type']) headers['Content-Type'] = 'application/json'
      headers['Content-Length'] = String(bodyBuf.length)
    }
    const req = http.request({ hostname: u.hostname, port: u.port || 80, path: u.pathname + u.search, method: opts.method || 'GET', headers, timeout: 20000 }, (res) => {
      const chunks = []
      res.on('data', (c) => chunks.push(c))
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8')
        let json = null
        try { json = JSON.parse(text) } catch {}
        resolve({ status: res.statusCode, headers: res.headers, text, json })
      })
    })
    req.on('timeout', () => req.destroy(new Error('http timeout')))
    req.on('error', reject)
    if (bodyBuf) req.write(bodyBuf)
    req.end()
  })
}

export async function loginToken(login, realm = 'staff') {
  const r = await httpRaw(`${API_BASE}/api/v1/auth/sessions`, { method: 'POST', body: { realm, login, password: PWD } })
  if (r.status !== 200) throw new Error(`login ${login} failed: ${r.status} ${r.text.slice(0, 200)}`)
  const sc = Array.isArray(r.headers['set-cookie']) ? r.headers['set-cookie'] : [r.headers['set-cookie']]
  const line = sc.find((s) => s && s.startsWith('hope_session='))
  if (!line) throw new Error(`no hope_session set-cookie for ${login}: ${JSON.stringify(sc)}`)
  const token = line.split(';')[0].split('=')[1]
  const csrf = r.json?.data?.csrf_token || ''
  return { token, cookie: `hope_session=${token}`, csrf, me: r.json?.data }
}

export function loadJson(file, fallback) {
  return fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')) : fallback
}
export function saveJson(file, val) {
  fs.writeFileSync(file, JSON.stringify(val, null, 2))
}

const STATE_FILE = path.join(WORK, 'state.json')
export function getState() { return loadJson(STATE_FILE, {}) }
export function patchState(patch) {
  const next = { ...getState(), ...patch }
  saveJson(STATE_FILE, next)
  return next
}

export function assert(cond, msg) {
  if (!cond) throw new Error('ASSERT FAILED: ' + msg)
}

export async function waitUntil(fn, { timeout = 15000, interval = 150, desc = 'condition' } = {}) {
  const start = Date.now()
  let lastErr = null
  while (Date.now() - start < timeout) {
    try {
      const v = await fn()
      if (v) return v
    } catch (e) { lastErr = e }
    await new Promise((r) => setTimeout(r, interval))
  }
  throw new Error(`waitUntil timeout (${timeout}ms): ${desc}${lastErr ? ' lastErr=' + lastErr.message : ''}`)
}

export async function launchBrowser() {
  return chromium.launch({
    executablePath: '/opt/google/chrome/chrome',
    headless: true,
    args: ['--no-sandbox', '--disable-dev-shm-usage', '--disable-gpu', '--no-first-run'],
  })
}

function attachNetwork(context, actor, apiCalls) {
  context.on('request', (req) => {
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
            if (parsed && typeof parsed === 'object' && 'password' in parsed) parsed.password = '<redacted>'
            postBody = parsed
          } catch { postBody = raw.slice(0, 160) }
        }
      }
      req.__b4s2 = {
        actor,
        method,
        url: u.pathname + u.search,
        postBody,
        ifMatch: req.headers()['if-match'] || null,
        idemKey: req.headers()['idempotency-key'] || null,
      }
    } catch {}
  })
  context.on('response', (res) => {
    try {
      const info = res.request().__b4s2
      if (!info) return
      const ct = res.headers()['content-type'] || ''
      const finish = (jsonBody) => {
        const rec = {
          ts: new Date().toISOString(),
          ...info,
          status: res.status(),
          code: jsonBody && typeof jsonBody === 'object' ? jsonBody.code || null : null,
          message: jsonBody && typeof jsonBody === 'object' ? jsonBody.message || null : null,
          requestId: (jsonBody && jsonBody.request_id) || res.headers()['x-request-id'] || null,
          responseBody: jsonBody && (res.status() >= 400 || info.method !== 'GET') ? jsonBody : undefined,
        }
        apiCalls.push(rec)
        fs.appendFileSync(path.join(OUT, 'network-calls.jsonl'), JSON.stringify(rec) + '\n')
      }
      if (ct.includes('json')) res.json().then((j) => finish(j)).catch(() => finish(null))
      else finish(null)
    } catch {}
  })
}

const personas = new Map()

export async function staffPersona(browser, login) {
  if (personas.has(`staff:${login}`)) {
    const cached = personas.get(`staff:${login}`)
    rememberPage(cached.page)
    return cached
  }
  const context = await browser.newContext({ viewport: { width: 1600, height: 1080 }, locale: 'zh-CN', timezoneId: 'Asia/Shanghai' })
  const apiCalls = []
  attachNetwork(context, login, apiCalls)
  const page = await context.newPage()
  assert(page.listeners('route').length === 0, '禁止注册 page.route mock')
  await page.goto(`${ADMIN_BASE}/login`, { waitUntil: 'domcontentloaded' })
  await page.getByPlaceholder('请输入登录名').fill(login)
  await page.getByPlaceholder('请输入口令').fill(PWD)
  await page.locator('button.el-button--primary:visible').first().click()
  await page.waitForURL((u) => !u.pathname.startsWith('/login'), { timeout: 25000 })
  await page.waitForLoadState('networkidle', { timeout: 15000 }).catch(() => {})
  const p = { context, page, actor: login, apiCalls }
  personas.set(`staff:${login}`, p)
  rememberPage(page)
  return p
}

export async function portalPersona(browser, login) {
  if (personas.has(`portal:${login}`)) {
    const cached = personas.get(`portal:${login}`)
    rememberPage(cached.page)
    return cached
  }
  const sess = await loginToken(login, 'customer')
  const context = await browser.newContext({ viewport: { width: 1440, height: 1000 }, locale: 'zh-CN', timezoneId: 'Asia/Shanghai' })
  await context.addCookies([{ name: 'hope_session', value: sess.token, domain: 'localhost', path: '/', httpOnly: true, secure: false, sameSite: 'Lax' }])
  const apiCalls = []
  attachNetwork(context, login, apiCalls)
  const page = await context.newPage()
  const p = { context, page, actor: login, apiCalls, sess }
  personas.set(`portal:${login}`, p)
  rememberPage(page)
  return p
}

export async function closeAllPersonas() {
  for (const p of personas.values()) await p.context.close().catch(() => {})
  personas.clear()
}

export async function shot(page, name, opts = {}) {
  rememberPage(page)
  await page.screenshot({ path: path.join(OUT, name), fullPage: Boolean(opts.fullPage), timeout: 25000 })
  return name
}

let LAST_PAGE = null
function rememberPage(page) { if (page) LAST_PAGE = page }

export async function shotLoc(locator, name) {
  rememberPage(locator.page())
  await locator.first().scrollIntoViewIfNeeded().catch(() => {})
  await locator.first().screenshot({ path: path.join(OUT, name), timeout: 25000 })
  return name
}

export async function fillAny(locator, value) {
  rememberPage(locator.page())
  const first = locator.first()
  await first.waitFor({ state: 'visible', timeout: 10000 })
  const tag = await first.evaluate((e) => (e.tagName || '').toUpperCase())
  if (tag === 'INPUT' || tag === 'TEXTAREA') await first.fill(value)
  else await first.locator('input, textarea').first().fill(value)
}

export async function inputValue(locator) {
  const first = locator.first()
  return first.evaluate((el) => ('value' in el ? String(el.value) : String(el.querySelector('input, textarea')?.value ?? '')))
}

export async function inputReadonly(locator) {
  return locator.first().evaluate((el) => ('readOnly' in el ? Boolean(el.readOnly) : Boolean(el.querySelector('input')?.readOnly)))
}

export async function selectDropdownOption(page, testId, textMatcher) {
  const root = page.getByTestId(testId).first()
  await root.scrollIntoViewIfNeeded().catch(() => {})
  const wrap = root.locator('.el-select__wrapper, .el-select__caret, input').first()
  await wrap.click()
  const items = page.locator('.el-select-dropdown:visible .el-select-dropdown__item')
  await items.first().waitFor({ state: 'visible', timeout: 8000 })
  if (textMatcher) {
    await items.filter({ hasText: textMatcher }).first().click()
  } else {
    await items.first().click()
  }
  await page.waitForTimeout(120)
}

export async function fillActionDialog(page, { reason, approvalId, evidenceIds, confirm = true }) {
  const dlg = page.locator('[data-testid="s2-action-dialog"]:visible').first()
  await dlg.waitFor({ state: 'visible', timeout: 10000 })
  if (reason !== undefined) await fillAny(dlg.getByTestId('action-reason-input'), reason)
  if (approvalId !== undefined) {
    const inp = dlg.locator('[data-testid="action-approval-field"] input, [data-testid="fin-approval-field"] input').first()
    await inp.fill(approvalId)
  }
  if (evidenceIds !== undefined) await fillAny(dlg.getByTestId('action-evidence-input'), evidenceIds)
  if (confirm) {
    const cb = dlg.getByTestId('action-confirm-checkbox').first()
    const checked = await cb.locator('input').isChecked().catch(() => false)
    if (!checked) await cb.locator('.el-checkbox__inner, label').first().click()
    await waitUntil(async () => cb.locator('input').isChecked(), { timeout: 3000, desc: 'confirm checkbox checked' })
  }
  return dlg
}

export async function closeDrawer(page) {
  const btn = page.locator('.el-drawer:visible .el-drawer__close-btn').first()
  if (await btn.count()) {
    await btn.click().catch(() => {})
    await page.locator('.el-drawer:visible').first().waitFor({ state: 'hidden', timeout: 5000 }).catch(() => {})
  }
}

export async function closeDialog(dlg) {
  const closeBtn = dlg.locator('.el-dialog__headerbtn').first()
  if (await closeBtn.count()) {
    await closeBtn.click().catch(() => {})
    await dlg.waitFor({ state: 'hidden', timeout: 5000 }).catch(() => {})
  }
}

export async function openRefundDetail(page, refundId, claimId) {
  rememberPage(page)
  await page.goto(`${ADMIN_BASE}/finance/refunds`, { waitUntil: 'domcontentloaded' })
  await page.getByTestId('refund-claim-filter').waitFor({ state: 'visible', timeout: 15000 })
  if (claimId) {
    await fillAny(page.getByTestId('refund-claim-filter'), claimId)
    await page.getByTestId('refund-apply-filter-btn').click()
  }
  await page.getByTestId(`open-refund-${refundId}`).first().waitFor({ state: 'visible', timeout: 15000 })
  await page.getByTestId(`open-refund-${refundId}`).first().click()
  await page.locator('[data-testid="refund-detail-drawer"]:visible').first().waitFor({ state: 'visible', timeout: 10000 })
  await waitUntil(async () => {
    const t = await page.locator('[data-testid="refund-detail-head"]').innerText().catch(() => '')
    return t.includes('row_version=')
  }, { desc: `refund detail loaded ${refundId}` })
}

export async function openBillDetail(page, requestId, customerId) {
  rememberPage(page)
  await page.goto(`${ADMIN_BASE}/finance/invoices`, { waitUntil: 'domcontentloaded' })
  await page.getByTestId('bill-customer-filter').waitFor({ state: 'visible', timeout: 15000 })
  if (customerId !== undefined) {
    await fillAny(page.getByTestId('bill-customer-filter'), customerId)
    await page.getByTestId('bill-apply-filter-btn').click()
  }
  await page.getByTestId(`open-bill-${requestId}`).first().waitFor({ state: 'visible', timeout: 15000 })
  await page.getByTestId(`open-bill-${requestId}`).first().click()
  await page.locator('[data-testid="bill-detail-drawer"]:visible').first().waitFor({ state: 'visible', timeout: 10000 })
  await waitUntil(async () => {
    const t = await page.locator('[data-testid="bill-detail-head"]').innerText().catch(() => '')
    return t.includes('row_version=')
  }, { desc: `bill detail loaded ${requestId}` })
}

export async function apiFetchInPage(page, { method = 'POST', apiPath, body, ifMatch }) {
  return page.evaluate(async ({ method, apiPath, body, ifMatch }) => {
    let csrf = ''
    if (method !== 'GET') {
      const csrfRes = await fetch('/api/v1/auth/csrf', { credentials: 'include', cache: 'no-store' })
      const csrfJson = await csrfRes.json().catch(() => null)
      csrf = (csrfJson && csrfJson.data && csrfJson.data.csrf) || ''
    }
    const headers = { Accept: 'application/json' }
    if (method !== 'GET') {
      headers['Content-Type'] = 'application/json'
      headers['X-CSRF-Token'] = csrf
      headers['Idempotency-Key'] = crypto.randomUUID()
    }
    if (ifMatch !== undefined && ifMatch !== null) headers['If-Match'] = `"${ifMatch}"`
    const res = await fetch(apiPath, {
      method,
      credentials: 'include',
      cache: 'no-store',
      headers,
      body: body ? JSON.stringify(body) : undefined,
    })
    const text = await res.text()
    let json = null
    try { json = JSON.parse(text) } catch {}
    return {
      status: res.status,
      code: (json && json.code) || null,
      message: (json && json.message) || null,
      data: (json && json.data) || null,
      errors: (json && json.errors) || null,
      body: json,
      cacheControl: res.headers.get('cache-control'),
      requestId: (json && json.request_id) || res.headers.get('x-request-id'),
    }
  }, { method, apiPath, body, ifMatch })
}

const RESULTS_FILE = path.join(WORK, 'results.json')
export async function runStep(id, meta, fn) {
  const all = loadJson(RESULTS_FILE, [])
  const start = Date.now()
  process.stdout.write(`\n>>> STEP ${id} ${meta.title || ''}\n`)
  let record
  try {
    const out = await fn()
    record = { id, ...meta, status: 'passed', startedAt: new Date(start).toISOString(), durationMs: Date.now() - start, ...(out || {}) }
    process.stdout.write(`<<< PASS ${id} (${record.durationMs}ms)\n`)
  } catch (err) {
    record = {
      id,
      ...meta,
      status: 'failed',
      startedAt: new Date(start).toISOString(),
      durationMs: Date.now() - start,
      error: err && err.message ? err.message : String(err),
      stack: err && err.stack ? String(err.stack).split('\n').slice(0, 10).join('\n') : '',
    }
    process.stderr.write(`<<< FAIL ${id}: ${record.error}\n`)
    if (LAST_PAGE) {
      const fname = `FAIL-${id}.png`
      await LAST_PAGE.screenshot({ path: path.join(OUT, fname), fullPage: true }).catch(() => {})
      record.shots = [...(record.shots || []), fname]
    }
  }
  const next = all.filter((x) => x.id !== id).concat(record)
  saveJson(RESULTS_FILE, next)
  if (record.status !== 'passed') {
    const e = new Error(`Step ${id} failed: ${record.error}`)
    e.stepRecord = record
    throw e
  }
  return record
}
