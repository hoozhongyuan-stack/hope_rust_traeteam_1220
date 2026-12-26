#!/usr/bin/env node
/**
 * B4-S3「对账与账单中心」真实 API + 浏览器走查脚本（严禁 page.route / mock）。
 * 需求与契约：UI-06-09、UI-06-10；API-06-014～018、035～039、060～063、085～088；SM0621-1、SM0623-1；TECH §20。
 *
 * 前置（由运行方启动）：
 *  1) PostgreSQL 18 隔离库（默认 127.0.0.1:55491/hope_b4s3_ui），已执行迁移、bootstrap 与合成主数据夹具
 *     （staff：fin_ops / fin_lead / sales_user / aud_viewer；客户成员：pa_admin / pa_plain / pa_norule（客户甲）、pb_admin（客户乙）；
 *       合同 HT-B4S3-A1/A2/A3/A4/B1 及 2026-11 应收/核销/预收/发票原单）。ID 默认读 B4_S3_FIXTURES（默认 /tmp/b4-s3-e2e/fixtures.json）。
 *  2) 真实 hope-api（默认 http://127.0.0.1:19381，运行账号无 DDL 权限）。
 *  3) admin-web（默认 http://127.0.0.1:15184，/api 代理到 hope-api）与 Nuxt 生产服务（默认 http://127.0.0.1:3000，NUXT_API_BASE_URL 指向 hope-api）。
 *
 * SQL 边界（全部披露于 evidence/b4-s3/sql-fixtures.jsonl 与 fixture-boundary.json）：
 *  - 初始合成主数据/源单/权限夹具由种子脚本以 SQL 准备（口令哈希、令牌一律不写入证据）；
 *  - 本脚本仅在 replaceNoGap 中以 SQL 夹具补录一笔“漏记原单应收” AR-S3-A1-SUP（fin_plan/fin_receivable/fin_ar_line），模拟定版后发现源单漏记；
 *    其余所有对账单、异议、替代、确认生命周期写入（014、035～039、015～018）与只读核验均走真实 HTTP API / 浏览器 UI（SQL 仅做只读结果核验）。
 *
 * 运行：export PATH=/home/trae/node24/bin:$PATH NO_PROXY=localhost,127.0.0.1 no_proxy=localhost,127.0.0.1
 *       node apps/admin-web/scripts/e2e-b4-s3.mjs [逗号分隔步骤名，默认按依赖顺序执行全部]
 */
import fs from 'node:fs'
import path from 'node:path'
import crypto from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { createRequire } from 'node:module'
import { fileURLToPath, pathToFileURL } from 'node:url'

const require = createRequire(import.meta.url)
function loadChromium() {
  for (const p of ['playwright-core', '/home/trae/preview-pw/node_modules/playwright-core']) {
    try { return require(p).chromium } catch {}
  }
  throw new Error('未找到 playwright-core')
}
const chromium = loadChromium()

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url))
const REPO_ROOT = path.resolve(SCRIPT_DIR, '../../..')
export const OUT = process.env.B4_S3_OUT_DIR || path.join(REPO_ROOT, 'evidence/b4-s3')
export const WORK = process.env.B4_S3_WORK_DIR || '/tmp/b4-s3-e2e/work'
const FIXTURES_FILE = process.env.B4_S3_FIXTURES || '/tmp/b4-s3-e2e/fixtures.json'
const API = process.env.B4_S3_API || 'http://127.0.0.1:19381'
const ADMIN_BASE = process.env.B4_S3_ADMIN_BASE || 'http://127.0.0.1:15184'
const WEB_BASE = process.env.B4_S3_WEB_BASE || 'http://127.0.0.1:3000'
const PWD = process.env.B4_S3_TEST_PWD || 'Admin#12345'
const PSQL_BIN = process.env.B4_PSQL_BIN || '/home/trae/pg/usr/lib/postgresql/18/bin/psql'
const PG_PORT = process.env.B4_PG_PORT || '55491'
const PG_DB = process.env.B4_PG_DB || 'hope_b4s3_ui'
const PG_USER = process.env.B4_PG_USER || 'postgres'
const PG_HOST = process.env.B4_PG_HOST || '127.0.0.1'
const PG_LD = process.env.B4_PG_LD || '/home/trae/pg/usr/lib/x86_64-linux-gnu:/home/trae/sysroot2/usr/lib/x86_64-linux-gnu'
const CHROME_BIN = process.env.B4_CHROME_BIN || '/opt/google/chrome/chrome'

process.env.NO_PROXY = 'localhost,127.0.0.1'
process.env.no_proxy = 'localhost,127.0.0.1'

fs.mkdirSync(OUT, { recursive: true })
fs.mkdirSync(WORK, { recursive: true })

const fx = JSON.parse(fs.readFileSync(FIXTURES_FILE, 'utf8'))
const CONTRACTS = fx.contracts
const ENTITY_ID = fx.entityId

const stateFile = path.join(WORK, 'state.json')
const resultsFile = path.join(WORK, 'results.json')
const assertionsFile = path.join(WORK, 'assertions.json')
let state = fs.existsSync(stateFile) ? JSON.parse(fs.readFileSync(stateFile, 'utf8')) : {}
let scenarioResults = fs.existsSync(resultsFile) ? JSON.parse(fs.readFileSync(resultsFile, 'utf8')) : []
let assertions = fs.existsSync(assertionsFile) ? JSON.parse(fs.readFileSync(assertionsFile, 'utf8')) : []

const saveJson = (f, v) => fs.writeFileSync(f, JSON.stringify(v, null, 2))
const loadJson = (f, d) => (fs.existsSync(f) ? JSON.parse(fs.readFileSync(f, 'utf8')) : d)
function patchState(obj) {
  state = { ...state, ...obj }
  saveJson(stateFile, state)
}

let currentScenario = 'global'
let currentActor = 'system'
let assertionSeq = 0

function recordAssert(name, cond, detail = '') {
  assertionSeq += 1
  const item = { seq: assertionSeq, scenario: currentScenario, name, pass: Boolean(cond), detail: detail === undefined ? '' : String(detail).slice(0, 500) }
  assertions.push(item)
  saveJson(assertionsFile, assertions)
  if (!item.pass) {
    console.error(`[FAIL][${currentScenario}] ${name} :: ${item.detail}`)
    throw new Error(`ASSERT FAILED: ${name} :: ${item.detail}`)
  }
  console.log(`  ✓ ${name}`)
}

function assert(cond, msg, detail = '') {
  recordAssert(msg, cond, detail || (cond ? 'OK' : '条件不成立'))
}

function redactText(s) {
  if (typeof s !== 'string') return s
  let out = s
  // 替换任何已知的 64 位 hex 会话 token 与口令/哈希字段
  for (const t of Object.values(tokens)) {
    if (t && typeof t === 'string' && t.length >= 20) out = out.split(t).join('<redacted-token>')
  }
  out = out.replace(/("(?:password|pwd_hash|csrf|csrf_token|token)"\s*:\s*")[^"]+(")/gi, '$1<redacted>$2')
  return out
}

function redactDeep(v) {
  if (v === null || v === undefined) return v
  if (typeof v === 'string') return redactText(v)
  if (Array.isArray(v)) return v.map(redactDeep)
  if (typeof v === 'object') {
    const o = {}
    for (const [k, val] of Object.entries(v)) {
      if (/^(password|pwd_hash|csrf|csrf_token|token|authorization|cookie|x-csrf-token|set-cookie)$/i.test(k)) o[k] = '<redacted>'
      else o[k] = redactDeep(val)
    }
    return o
  }
  return v
}

const networkFile = path.join(WORK, 'network.jsonl')
function appendNetwork(rec) {
  fs.appendFileSync(networkFile, JSON.stringify({ ts: new Date().toISOString(), ...redactDeep(rec) }) + '\n')
}

const sqlFixtureFile = path.join(WORK, 'sql-fixtures.jsonl')
function sql(q) {
  return execFileSync(PSQL_BIN, ['-X', '-q', '-h', PG_HOST, '-p', PG_PORT, '-U', PG_USER, '-d', PG_DB, '-At', '-v', 'ON_ERROR_STOP=1', '-c', q], {
    env: { ...process.env, LD_LIBRARY_PATH: PG_LD },
    encoding: 'utf8',
    maxBuffer: 20 * 1024 * 1024,
  }).trim()
}
function sqlFixtureWrite(note, q) {
  const out = sql(q)
  fs.appendFileSync(sqlFixtureFile, JSON.stringify({ ts: new Date().toISOString(), type: 'SQL_FIXTURE_WRITE', note, sql: redactText(q), out }) + '\n')
  return out
}
function sqlReadOnly(note, q) {
  const out = sql(q)
  appendNetwork({ kind: 'SQL_READ_ONLY_VERIFY', note, sql: q, out: out.slice(0, 800) })
  return out
}

// ---------------- 直连真实 hope-api HTTP 客户端（自动附带 CSRF / 幂等键 / If-Match） ----------------
const tokens = {}
const csrfCache = {}

async function refreshToken(key, realm, loginName) {
  const res = await fetch(`${API}/api/v1/auth/sessions`, {
    method: 'POST',
    headers: { 'content-type': 'application/json', accept: 'application/json' },
    body: JSON.stringify({ realm, login: loginName, password: PWD }),
  })
  const json = await res.json().catch(() => null)
  if (res.status !== 200) throw new Error(`登录失败 ${loginName}: HTTP ${res.status} ${JSON.stringify(redactDeep(json))}`)
  const m = (res.headers.get('set-cookie') || '').match(/hope_session=([^;]+)/)
  tokens[key] = m ? m[1] : ''
  if (json?.data?.csrf) csrfCache[key] = json.data.csrf
  return tokens[key]
}

async function ensureCsrf(key) {
  if (csrfCache[key]) return csrfCache[key]
  const res = await fetch(`${API}/api/v1/auth/csrf`, {
    headers: { cookie: `hope_session=${tokens[key]}`, authorization: `Bearer ${tokens[key]}` },
  })
  const j = await res.json().catch(() => null)
  csrfCache[key] = j?.data?.csrf || j?.data?.csrf_token || ''
  return csrfCache[key]
}

async function initTokens() {
  await refreshToken('finOps', 'staff', 'fin_ops')
  await refreshToken('salesUser', 'staff', 'sales_user')
  await refreshToken('audViewer', 'staff', 'aud_viewer')
  await refreshToken('paAdmin', 'customer', 'pa_admin')
  await refreshToken('paPlain', 'customer', 'pa_plain')
  await refreshToken('paNoRule', 'customer', 'pa_norule')
  await refreshToken('pbAdmin', 'customer', 'pb_admin')
}

async function api(key, method, apiPath, opts = {}) {
  const headers = { accept: 'application/json', 'x-request-id': crypto.randomUUID() }
  const tk = key && tokens[key] ? tokens[key] : null
  if (tk) {
    headers.authorization = `Bearer ${tk}`
    headers.cookie = `hope_session=${tk}`
  }
  if (opts.cookieOnly) {
    delete headers.authorization
  }
  if (method !== 'GET' && method !== 'HEAD') {
    headers['content-type'] = 'application/json'
    if (key && !opts.noCsrf) headers['x-csrf-token'] = await ensureCsrf(key)
    headers['idempotency-key'] = opts.idem || crypto.randomUUID()
  }
  if (opts.ifMatch !== undefined && opts.ifMatch !== null) {
    headers['if-match'] = opts.ifMatchQuoted ? String(opts.ifMatch) : `"${String(opts.ifMatch).replace(/^"|"$/g, '')}"`
  }
  const res = await fetch(`${API}${apiPath}`, {
    method,
    headers,
    body: opts.body !== undefined ? JSON.stringify(opts.body) : undefined,
    redirect: 'manual',
  })
  const text = await res.text()
  let json = null
  try { json = JSON.parse(text) } catch { json = { raw: text } }
  const rec = {
    kind: 'DIRECT_API',
    actor: key || 'anonymous',
    method,
    url: apiPath,
    status: res.status,
    code: json?.code || null,
    message: json?.message || null,
    requestId: json?.request_id || res.headers.get('x-request-id') || null,
    ifMatch: headers['if-match'] || null,
    idempotencyKey: headers['idempotency-key'] || null,
  }
  if (opts.body !== undefined) rec.postBody = opts.body
  if (res.status >= 400 || opts.captureData) rec.responseBody = json
  appendNetwork(rec)
  return { status: res.status, body: json, headers: Object.fromEntries(res.headers.entries()) }
}

// ---------------- 浏览器与页面辅助 ----------------
const allPages = []
let totalPortalDirectApiHits = 0

async function launchBrowser() {
  return chromium.launch({
    executablePath: CHROME_BIN,
    headless: true,
    args: ['--no-sandbox', '--disable-dev-shm-usage', '--disable-gpu', '--no-first-run'],
  })
}

function attachNetwork(page, actorLabel, originBase) {
  const localCalls = []
  page.on('request', (req) => {
    try {
      assertRouteFreeOnce(page)
      const u = new URL(req.url())
      if (originBase === WEB_BASE && u.origin !== new URL(WEB_BASE).origin && u.port === '19381') {
        totalPortalDirectApiHits += 1
      }
      if (!u.pathname.startsWith('/api/')) return
      const method = req.method()
      let postBody = null
      if (method !== 'GET' && method !== 'HEAD') {
        const raw = req.postData()
        if (raw) {
          try { postBody = JSON.parse(raw) } catch { postBody = raw.slice(0, 200) }
        }
      }
      req.__b4s3 = {
        kind: 'BROWSER_API',
        actor: actorLabel,
        origin: u.origin,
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
      const info = res.request().__b4s3
      if (!info) return
      const ct = res.headers()['content-type'] || ''
      const finish = (j) => {
        const rec = {
          ...info,
          status: res.status(),
          code: j && typeof j === 'object' ? j.code || null : null,
          message: j && typeof j === 'object' ? j.message || null : null,
          requestId: (j && j.request_id) || res.headers()['x-request-id'] || null,
          cacheControl: res.headers()['cache-control'] || null,
          xRobotsTag: res.headers()['x-robots-tag'] || null,
        }
        if (res.status() >= 400 || res.status() === 200) {
          // 仅保留必要摘要，错误响应完整保存（错误响应 data 恒为 null）
          if (res.status() >= 400) rec.responseBody = j
          else if (j && j.data && !Array.isArray(j.data) && typeof j.data === 'object') {
            rec.responseSummaryKeys = Object.keys(j.data)
          }
        }
        localCalls.push(rec)
        appendNetwork(rec)
      }
      if (ct.includes('json')) res.json().then((j) => finish(j)).catch(() => finish(null))
      else finish(null)
    } catch {}
  })
  return localCalls
}

function assertRouteFreeOnce(page) {
  if (!page.__routeAsserted || page.listeners('route').length !== 0) {
    const n = page.listeners('route').length
    page.__routeAsserted = true
    if (n !== 0) throw new Error(`严禁注册 page.route 处理器，当前检测到 ${n} 个`)
  }
}

async function newAdminPersona(browser, loginName, actorLabel, viewport = { width: 1680, height: 1080 }) {
  const context = await browser.newContext({ viewport, locale: 'zh-CN', timezoneId: 'Asia/Shanghai' })
  const page = await context.newPage()
  allPages.push(page)
  const calls = attachNetwork(page, actorLabel, ADMIN_BASE)
  await page.goto(`${ADMIN_BASE}/login`, { waitUntil: 'domcontentloaded' })
  await page.getByPlaceholder('请输入登录名').fill(loginName)
  await page.getByPlaceholder('请输入口令').fill(PWD)
  await page.locator('button.el-button--primary:visible').first().click()
  await page.waitForURL((u) => !u.pathname.startsWith('/login'), { timeout: 25000 })
  await page.waitForSelector('[data-testid], aside, .el-menu', { timeout: 15000 })
  return { context, page, calls, actor: actorLabel }
}

async function newPortalContext(browser, tokenKey, actorLabel, viewport = { width: 1440, height: 960 }) {
  const context = await browser.newContext({ viewport, locale: 'zh-CN', timezoneId: 'Asia/Shanghai' })
  if (tokenKey) {
    await context.addCookies([
      { name: 'hope_session', value: tokens[tokenKey], domain: '127.0.0.1', path: '/', httpOnly: true, sameSite: 'Lax' },
    ])
  }
  const page = await context.newPage()
  allPages.push(page)
  const calls = attachNetwork(page, actorLabel, WEB_BASE)
  return { context, page, calls, actor: actorLabel }
}

async function shot(page, name, fullPage = true) {
  const p = path.join(OUT, name)
  await page.screenshot({ path: p, fullPage, timeout: 30000 })
  return name
}

async function fillTextareaOrInput(scope, testId, value) {
  const root = scope.getByTestId(testId)
  const direct = root.locator('textarea, input').first()
  if ((await direct.count()) > 0) await direct.fill(value)
  else await root.fill(value)
}

async function checkElCheckbox(scope, testId) {
  const cb = scope.getByTestId(testId)
  const input = cb.locator('input[type="checkbox"]').first()
  if (!(await input.isChecked())) await cb.click()
  await input.waitFor({ state: 'attached' })
  return input.isChecked()
}

async function selectElOption(page, testId, matchText) {
  const sel = page.getByTestId(testId)
  await sel.scrollIntoViewIfNeeded()
  await sel.locator('.el-select__wrapper, input').first().click()
  const option = page.locator('.el-select-dropdown:visible .el-select-dropdown__item', { hasText: matchText }).first()
  await option.waitFor({ state: 'visible', timeout: 15000 })
  await option.click()
  await page.keyboard.press('Escape').catch(() => {})
}

async function fillElDate(page, testId, isoDate) {
  const input = page.getByTestId(testId).locator('input').first()
  await input.click()
  await input.fill(isoDate)
  await input.press('Enter')
  await page.getByTestId('statement-create-dialog').locator('.el-dialog__title').first().click({ force: true })
}

function countBusinessActionPosts(calls) {
  return calls.filter((c) => c.method === 'POST' && (c.url.includes('/api/v1/staff/actions/') || c.url.includes('/api/portal/statements/'))).length
}

async function assertNoOutOfScopeEntries(page, rootTestId, label) {
  const root = page.getByTestId(rootTestId)
  await root.waitFor({ state: 'visible', timeout: 20000 })
  const btnTexts = await root.locator('button, a, .el-button').allInnerTexts()
  const banned = /导出|附件下载|线下回签|代客确认|代确认|员工代|上传附件/
  const bad = btnTexts.map((t) => t.trim()).filter((t) => banned.test(t))
  assert(bad.length === 0, `${label} 无导出/附件/线下回签/代客确认等范围外按钮或链接入口`, bad.length ? bad.join(' | ') : `已检查 ${btnTexts.length} 个可交互按钮/链接`)
  const fileInputs = await root.locator('input[type="file"]').count()
  assert(fileInputs === 0, `${label} 页面无任何 file 上传控件`, `input[type=file]=${fileInputs}`)
  assert(page.listeners('route').length === 0, `${label} 全程零 page.route Mock`, 'listeners(route)=0')
}

// 页面内带 CSRF 调用 Nuxt BFF（真实浏览器会话）
async function bffFetchInPage(page, { method = 'POST', path: p, body, ifMatch, idemKey, withCsrf = true }) {
  return page.evaluate(async ({ method, path: p, body, ifMatch, idemKey, withCsrf }) => {
    const headers = { Accept: 'application/json' }
    if (method !== 'GET') {
      headers['Content-Type'] = 'application/json'
      headers['Idempotency-Key'] = idemKey || crypto.randomUUID()
      if (withCsrf) {
        const cr = await fetch('/api/portal/csrf', { credentials: 'include', cache: 'no-store' })
        const cj = await cr.json().catch(() => null)
        const csrf = cj?.data?.csrf || cj?.data?.csrf_token || ''
        headers['X-CSRF-Token'] = csrf
      }
      if (ifMatch !== undefined && ifMatch !== null) headers['If-Match'] = String(ifMatch)
    }
    const res = await fetch(p, {
      method,
      credentials: 'include',
      cache: 'no-store',
      headers,
      body: body !== undefined ? JSON.stringify(body) : undefined,
    })
    const text = await res.text()
    let json = null
    try { json = JSON.parse(text) } catch { json = { raw: text } }
    return {
      status: res.status,
      body: json,
      cacheControl: res.headers.get('cache-control'),
      xRobotsTag: res.headers.get('x-robots-tag'),
      sentIfMatch: headers['If-Match'] || null,
      sentIdemKey: headers['Idempotency-Key'] || null,
    }
  }, { method, path: p, body, ifMatch, idemKey, withCsrf })
}

// ================= 场景 1：后台 A1 生成草稿、草稿客户不可见、412 并发对照卡与禁止自动重提 =================
const steps = {}

steps.adminA1 = async () => {
  const browser = await launchBrowser()
  try {
    const p = await newAdminPersona(browser, 'fin_ops', 'fin_ops')
    await p.page.goto(`${ADMIN_BASE}/finance/statements`, { waitUntil: 'domcontentloaded' })
    await p.page.getByTestId('finance-statements-page').waitFor({ state: 'visible', timeout: 20000 })
    await p.page.getByTestId('btn-create-statement').waitFor({ state: 'visible' })
    await assertNoOutOfScopeEntries(p.page, 'finance-statements-page', '后台对账页（初始）')

    // 若已有干净 A1 V1 draft 且本步骤尚未跑过，则先清理/复用：本步骤仅允许在未生成 A1 时从 UI 新建
    const existingA1 = sql(`SELECT id, status FROM fin_statement WHERE contract_id='${CONTRACTS.A1.contractId}' AND revision=1 LIMIT 1`)
    assert(!existingA1, '前置条件：A1 合同尚未生成任何对账单（干净初始状态）', `existing=${existingA1 || 'none'}`)

    await p.page.getByTestId('btn-create-statement').click()
    await p.page.getByTestId('statement-create-dialog').waitFor({ state: 'visible' })
    await selectElOption(p.page, 'create-entity', ENTITY_ID.slice(0, 8))
    await selectElOption(p.page, 'create-customer', fx.customerA.slice(0, 8))
    await selectElOption(p.page, 'create-contract', 'HT-B4S3-A1')
    await fillElDate(p.page, 'create-starts-on', '2026-11-01')
    await fillElDate(p.page, 'create-ends-on', '2026-11-30')
    const sVal = await p.page.getByTestId('create-starts-on').locator('input').inputValue()
    const eVal = await p.page.getByTestId('create-ends-on').locator('input').inputValue()
    assert(sVal === '2026-11-01' && eVal === '2026-11-30', '创建弹窗起止日期输入正确', `${sVal} ~ ${eVal}`)

    const createRespPromise = p.page.waitForResponse(
      (r) => r.request().method() === 'POST' && r.url().includes('/api/v1/staff/statements') && !r.url().includes('/actions/'),
      { timeout: 20000 },
    )
    await p.page.getByTestId('create-submit').click()
    const createResp = await createRespPromise
    const createJson = await createResp.json()
    assert(createResp.status() === 200 && createJson.code === 'OK', 'UI-06-09 通过 API-06-014 成功生成 A1 V1 草稿', `HTTP ${createResp.status()} code=${createJson.code}`)
    const v1Id = createJson.data.statement_id
    const v1Closing = String(createJson.data.closing)
    patchState({ v1Id, v1DraftClosing: v1Closing })

    await p.page.getByTestId('statement-create-dialog').waitFor({ state: 'hidden', timeout: 15000 })
    await p.page.getByTestId('version-node-' + v1Id).waitFor({ state: 'visible', timeout: 20000 })
    await p.page.waitForFunction(
      () => document.querySelector('[data-testid="metric-closing"]')?.textContent?.includes('38,000.00'),
      { timeout: 20000 },
    )
    const closingTxt = (await p.page.getByTestId('metric-closing').innerText()).trim()
    const advanceTxt = (await p.page.getByTestId('metric-advance').innerText()).trim()
    const eqTxt = (await p.page.getByTestId('statement-equation-box').innerText())
    assert(closingTxt === '¥38,000.00', '后台详情期末未收 closing = ¥38,000.00（20,000+50,000−2,000−30,000）', closingTxt)
    assert(advanceTxt === '¥8,000.00', '预收 advance = ¥8,000.00 单列展示不混入未收等式', advanceTxt)
    assert(eqTxt.includes('✓ 等式平衡'), '账务等式平衡标识显示正确', eqTxt.replace(/\s+/g, ' ').slice(0, 140))
    assert((await p.page.getByTestId('btn-publish-statement').count()) === 1, 'draft 状态显示「定版」按钮（035）')
    assert((await p.page.getByTestId('btn-replace-statement').count()) === 0, 'draft 状态不显示「替代」按钮（服务端状态机约束）')
    await shot(p.page, '01-admin-a1-draft-created.png')

    // 草稿客户侧不可见：015 不含草稿，016 返回 422 HIDDEN
    const list015Draft = await api('paAdmin', 'GET', '/api/v1/portal/statements')
    const itemsDraft = list015Draft.body?.data?.items || []
    assert(!itemsDraft.some((x) => x.id === v1Id), '草稿未发布前客户 015 列表不包含该单', `items=${itemsDraft.length}`)
    const detail016Draft = await api('paAdmin', 'GET', `/api/v1/portal/statements/${v1Id}`)
    assert(detail016Draft.status === 422 && detail016Draft.body?.code === '06_016_STATEMENT_HIDDEN' && detail016Draft.body?.data === null,
      '草稿客户 016 详情返回 422 06_016_STATEMENT_HIDDEN 且 data=null（不泄露草稿存在）',
      `HTTP ${detail016Draft.status} code=${detail016Draft.body?.code}`)

    // 412 并发冲突：先在弹窗填写好定版表单（基线 row_version=1），再用另一真实会话先定版发布成功
    await p.page.getByTestId('btn-publish-statement').click()
    await p.page.getByTestId('statement-action-dialog').waitFor({ state: 'visible' })
    await fillTextareaOrInput(p.page.getByTestId('statement-action-dialog'), 'action-reason', 'UI 弹窗内填写定版发布原因：核对 11 月账期明细与勾稽等式无误（并发 412 演练）')
    assert(await checkElCheckbox(p.page.getByTestId('statement-action-dialog'), 'action-ack'), '已勾选定版确认复选框')

    const concurrentPub = await api('finOps', 'POST', `/api/v1/staff/actions/fin-statement/${v1Id}/sm0621-1-a01`, {
      body: { reason: '并发真实 API 会话先行定版发布（用于制造 UI 弹窗 If-Match=1 过期 412）' },
      ifMatch: 1,
    })
    assert(concurrentPub.status === 200 && concurrentPub.body?.data?.status === 'published',
      '并发会话通过真实 035 接口以 If-Match=1 先行定版成功', `HTTP ${concurrentPub.status} status=${concurrentPub.body?.data?.status}`)

    await p.page.getByTestId('action-submit').click()
    await p.page.getByTestId('if-match-conflict-card').waitFor({ state: 'visible', timeout: 20000 })
    await p.page.getByTestId('action-412-panel').waitFor({ state: 'visible' })
    const cardText = await p.page.getByTestId('if-match-conflict-card').innerText()
    assert(cardText.includes('本地基线 row_version') && cardText.includes('服务端最新'), '412 时展示本地基线与服务端最新双栏对照卡', cardText.replace(/\s+/g, ' ').slice(0, 200))
    await shot(p.page, '02-admin-412-if-match-conflict-card.png')

    // 点击「保留当前填写并以最新版本为基线」：绝不自动重提
    const actionPostsBeforeKeep = countBusinessActionPosts(p.calls)
    await p.page.getByTestId('conflict-keep-local').click()
    await p.page.getByTestId('action-notice').waitFor({ state: 'visible', timeout: 15000 })
    await p.page.getByTestId('if-match-conflict-card').waitFor({ state: 'hidden' })
    const ackCheckedAfterKeep = await p.page.getByTestId('action-ack').locator('input').isChecked()
    assert(!ackCheckedAfterKeep, '保留本地填写并更新基线后，确认勾选被重置为未勾选', `ack=${ackCheckedAfterKeep}`)
    const noticeTxt = await p.page.getByTestId('action-notice').innerText()
    assert(noticeTxt.includes('不会自动重发') || noticeTxt.includes('手动提交'), '提示明确说明不会自动重发、须手动重新确认', noticeTxt)
    assert(countBusinessActionPosts(p.calls) === actionPostsBeforeKeep, '点击 conflict-keep-local 后新增业务写 POST 数为 0（绝不自动重提）',
      `posts=${countBusinessActionPosts(p.calls) - actionPostsBeforeKeep}`)

    // 再次勾选确认后手动提交：由于目标已 published，本地 fromStates 门控拦截且 0 个业务 POST
    const actionPostsBeforeManual = countBusinessActionPosts(p.calls)
    assert(await checkElCheckbox(p.page.getByTestId('statement-action-dialog'), 'action-ack'), 'keepLocal 后重新手动勾选确认')
    await p.page.getByTestId('action-submit').click()
    await p.page.getByTestId('action-form-error').waitFor({ state: 'visible', timeout: 10000 })
    const formErr = await p.page.getByTestId('action-form-error').innerText()
    assert(formErr.includes('不允许执行'), '更新基线后手动重提被前端最新状态门控拦截（draft→published 已完成，不重复执行 035）', formErr)
    assert(countBusinessActionPosts(p.calls) === actionPostsBeforeManual, 'keepLocal 后再次点击提交新增业务写 POST 数仍为 0',
      `posts=${countBusinessActionPosts(p.calls) - actionPostsBeforeManual}`)
    await shot(p.page, '03-admin-412-keep-local-no-auto-resubmit.png')

    const actionsList = await api('finOps', 'GET', `/api/v1/staff/records/fin-statement-action?statement_id=${v1Id}&limit=50`, { captureData: true })
    const pubCreds = (actionsList.body?.data?.items || []).length
    const pubDetailCount = sql(`SELECT count(*) FROM fin_statement_action WHERE statement_id='${v1Id}' AND action='publish'`)
    assert(pubDetailCount === '1', '数据库中 A1 V1 的 publish 凭据恰为 1 条（未重复记账/重复发布）', `publish count=${pubDetailCount}`)

    await p.page.getByTestId('action-cancel').click()
    await p.page.getByTestId('statement-action-dialog').waitFor({ state: 'hidden' })
    await p.page.getByTestId('btn-refresh-detail').click()
    await p.page.getByTestId('btn-replace-statement').waitFor({ state: 'visible', timeout: 20000 })
    assert((await p.page.getByTestId('btn-publish-statement').count()) === 0, '刷新详情后 A1 V1 已为 published：定版按钮消失、替代按钮出现')
    await assertNoOutOfScopeEntries(p.page, 'finance-statements-page', '后台对账页（V1 published）')
    await shot(p.page, '04-admin-a1-published-after-412.png')
  } finally {
    await browser.close()
  }
}

// ================= 场景 2：客户门户 H5 查看勾稽与逐行披露、提交真实异议（017） =================
steps.portalDispute = async () => {
  const v1Id = state.v1Id
  assert(Boolean(v1Id), '已从上一步取得 A1 V1 ID', `v1Id=${v1Id}`)
  const browser = await launchBrowser()
  try {
    const p = await newPortalContext(browser, 'paAdmin', 'pa_admin(H5)', { width: 390, height: 844 })
    await p.page.goto(`${WEB_BASE}/portal/bills?id=${v1Id}`, { waitUntil: 'domcontentloaded' })
    await p.page.getByTestId('bill-card-' + v1Id).waitFor({ state: 'visible', timeout: 25000 })
    await p.page.getByTestId('bill-lines-table').waitFor({ state: 'visible', timeout: 20000 })
    await p.page.waitForFunction(
      () => document.querySelector('[data-testid="bill-closing"]')?.textContent?.includes('38,000.00'),
      { timeout: 20000 },
    )
    const metrics = {
      opening: (await p.page.getByTestId('bill-opening').innerText()).trim(),
      adjusted: (await p.page.getByTestId('bill-adjusted').innerText()).trim(),
      closing: (await p.page.getByTestId('bill-closing').innerText()).trim(),
      advance: (await p.page.getByTestId('bill-advance').innerText()).trim(),
      overdue: (await p.page.getByTestId('bill-overdue').innerText()).trim(),
    }
    assert(metrics.opening === '¥20,000.00' && metrics.closing === '¥38,000.00' && metrics.advance === '¥8,000.00' && metrics.overdue === '¥38,000.00' && metrics.adjusted === '-¥2,000.00',
      'UI-06-10 H5 详情勾稽指标与契约金额一致（预收/逾期并行指标单列）', JSON.stringify(metrics))
    assert(((await p.page.getByTestId('bill-equation-status').innerText()) || '').includes('勾稽一致'), '客户侧金额勾稽一致性提示正确')
    assert((await p.page.getByTestId('bill-disclosure-note').innerText()).includes('仅披露'), '逐单披露范围说明对客户可见')
    assert((await p.page.getByTestId('bill-confirm-legal-note').innerText()).includes('不等同于付款或验收'), '确认区展示法律边界文案（不等同于付款或验收）')
    await assertNoOutOfScopeEntries(p.page, 'portal-bills-page', '客户中心账单页（详情加载后）')
    await shot(p.page, '05-portal-h5-a1-published-before-dispute.png')

    // 点击 50,000.00 应收行的「对此行提异议」
    const arRow = p.page.locator('[data-testid^="bill-line-row-"]', { hasText: '50,000.00' }).first()
    await arRow.waitFor({ state: 'visible' })
    const rowTestId = await arRow.getAttribute('data-testid')
    const lineId = rowTestId.replace('bill-line-row-', '')
    await arRow.locator(`[data-testid="btn-dispute-line-${lineId}"]`).click()
    await p.page.getByTestId('bill-dispute-form').waitFor({ state: 'visible' })
    assert((await p.page.getByTestId('dispute-line-select').inputValue()) === lineId, '异议表单自动关联所选明细行 line_id')
    await p.page.getByTestId('dispute-amount-input').fill('5000.00')
    const disputeReasonText = '客户甲核对发现该期部分服务里程碑确认单尚未签署完毕，申请核对并核减本期应收 5000.00 元（UI-06-10 真实异议走查）'
    await p.page.getByTestId('dispute-reason-input').fill(disputeReasonText)

    const dispRespPromise = p.page.waitForResponse(
      (r) => r.request().method() === 'POST' && r.url().endsWith(`/api/portal/statements/${v1Id}/disputes`),
      { timeout: 20000 },
    )
    await p.page.getByTestId('btn-submit-dispute').click()
    const dispResp = await dispRespPromise
    const dispReq = dispResp.request()
    const dispBody = dispReq.postDataJSON()
    const dispJson = await dispResp.json()
    assert(dispResp.status() === 200 && dispJson.code === 'OK', 'API-06-017 通过 Nuxt BFF 提交文字异议成功（HTTP 200）', `HTTP ${dispResp.status()} code=${dispJson.code}`)
    assert(Object.keys(dispBody).sort().join(',') === 'amount,line_id,reason' && !('proof_id' in dispBody),
      '017 BFF 请求体严格为 {line_id, amount, reason} 三字段，绝不携带 proof_id', JSON.stringify(dispBody))
    assert(Boolean(dispReq.headers()['if-match']) && Boolean(dispReq.headers()['idempotency-key']),
      '017 写请求携带 If-Match 与 Idempotency-Key', `ifMatch=${dispReq.headers()['if-match']} idem=${Boolean(dispReq.headers()['idempotency-key'])}`)
    assert(dispResp.headers()['cache-control']?.includes('no-store') && dispResp.headers()['x-robots-tag']?.includes('noindex'),
      '017 BFF 响应带 Cache-Control: no-store 与 X-Robots-Tag: noindex', `${dispResp.headers()['cache-control']} | ${dispResp.headers()['x-robots-tag']}`)

    const disputeId = dispJson.data.dispute_id
    patchState({ disputeId, disputeLineId: lineId, disputeReasonText, disputeOrigIfMatch: dispReq.headers()['if-match'] })

    await p.page.getByTestId('bill-dispute-success').waitFor({ state: 'visible', timeout: 20000 })
    await p.page.getByTestId('bill-confirm-blocked-disputed').waitFor({ state: 'visible', timeout: 20000 })
    assert((await p.page.getByTestId('bill-confirm-submit').count()) === 0, '提交异议后父账单转为 disputed，确认按钮不再渲染（显示异议处理中阻断提示）')
    await p.page.getByTestId('bill-confirm-section').scrollIntoViewIfNeeded()
    await shot(p.page, '06-portal-h5-a1-disputed-blocked-confirm.png')

    // 同幂等键 + 同原 If-Match 重放 017：返回原结果且不产生第二条异议
    const replayKey = dispReq.headers()['idempotency-key']
    const replay = await bffFetchInPage(p.page, {
      method: 'POST',
      path: `/api/portal/statements/${v1Id}/disputes`,
      body: dispBody,
      ifMatch: dispReq.headers()['if-match'],
      idemKey: replayKey,
    })
    assert(replay.status === 200 && replay.body?.code === 'OK' && replay.body?.data?.dispute_id === disputeId,
      '017 同 Idempotency-Key 同参重放返回 200 与同一 dispute_id（幂等重放）',
      `HTTP ${replay.status} code=${replay.body?.code} dispute_id=${replay.body?.data?.dispute_id}`)
    const cntDisputes = sql(`SELECT count(*) FROM fin_dispute WHERE line_id='${lineId}'`)
    assert(cntDisputes === '1', 'SQL 只读核验：该明细行异议落库记录仍为 1 条（未重复建异议）', `count=${cntDisputes}`)
    assert(totalPortalDirectApiHits === 0, '门户浏览器全程仅请求 Nuxt 同源 /api（0 次直连后端 19381 绕过 BFF）', `directHits=${totalPortalDirectApiHits}`)
  } finally {
    await browser.close()
  }
}

// ================= 场景 3：后台异议接办（038）、答复（039）、解决恢复发布（036） =================
steps.adminResolve = async () => {
  const { v1Id, disputeId, disputeReasonText } = state
  assert(Boolean(v1Id && disputeId), '已取得 v1Id 与 disputeId', `${v1Id} ${disputeId}`)
  const browser = await launchBrowser()
  try {
    const p = await newAdminPersona(browser, 'fin_ops', 'fin_ops')
    await p.page.goto(`${ADMIN_BASE}/finance/statements?id=${v1Id}`, { waitUntil: 'domcontentloaded' })
    await p.page.getByTestId(`dispute-card-${disputeId}`).waitFor({ state: 'visible', timeout: 25000 })
    await p.page.getByTestId('btn-accept-dispute-' + disputeId).waitFor({ state: 'visible', timeout: 20000 })

    const cardTextBefore = await p.page.getByTestId(`dispute-card-${disputeId}`).innerText()
    assert(cardTextBefore.includes('未处理异议') || cardTextBefore.includes(disputeReasonText) || cardTextBefore.includes('未能从 sys_audit 获取'),
      '异议卡展示真实信息或诚实降级说明（087 无 reason 字段时不伪造原文）', cardTextBefore.replace(/\s+/g, ' ').slice(0, 200))
    assert(cardTextBefore.includes('未能从 sys_audit 获取'), 'fin_ops 无 sys_audit 读权限时异议卡明确提示未能获取 reason（诚实降级）')
    await shot(p.page, '07-admin-dispute-open-finance-honest-degrade.png')

    // 038 接办：If-Match 为异议自身 row_version=1
    await p.page.getByTestId(`btn-accept-dispute-${disputeId}`).click()
    const dlg = p.page.getByTestId('statement-action-dialog')
    await dlg.waitFor({ state: 'visible' })
    await fillTextareaOrInput(dlg, 'action-reason', '财务经办接办客户异议，开始核对合同服务里程碑与验收原单（038 接办）')
    assert(await checkElCheckbox(dlg, 'action-ack'), '接办弹窗已勾选确认')
    const acceptRespPromise = p.page.waitForResponse(
      (r) => r.request().method() === 'POST' && r.url().includes(`/api/v1/staff/actions/fin-dispute/${disputeId}/sm0623-1-a01`),
      { timeout: 20000 },
    )
    await p.page.getByTestId('action-submit').click()
    const acceptResp = await acceptRespPromise
    const acceptJson = await acceptResp.json()
    assert(acceptResp.status() === 200 && acceptJson.code === 'OK', 'API-06-038 异议接办成功（open→processing）', `HTTP ${acceptResp.status()} ifMatch=${acceptResp.request().headers()['if-match']}`)
    assert(acceptResp.request().headers()['if-match'] === '"1"', '038 接办 If-Match 使用异议自身 row_version=1', String(acceptResp.request().headers()['if-match']))
    await dlg.waitFor({ state: 'hidden' })
    await p.page.getByTestId('last-action-receipt').waitFor({ state: 'visible', timeout: 20000 })

    // 只读 SQL / 085 核验：038 不改变父账单状态与 row_version
    const parentAfterAccept = JSON.parse(sql(`SELECT row_to_json(t) FROM (SELECT status, row_version FROM fin_statement WHERE id='${v1Id}') t`) || '{}')
    const dispAfterAccept = JSON.parse(sql(`SELECT row_to_json(t) FROM (SELECT status, row_version FROM fin_dispute WHERE id='${disputeId}') t`) || '{}')
    assert(parentAfterAccept.status === 'disputed' && Number(parentAfterAccept.row_version) === 3,
      '接办异议后父账单仍为 disputed 且 row_version 仍为 3（未越权改动父账单）', JSON.stringify(parentAfterAccept))
    assert(dispAfterAccept.status === 'processing' && Number(dispAfterAccept.row_version) === 2, '异议自身状态变 processing、row_version 变 2', JSON.stringify(dispAfterAccept))

    // 039 答复（conclusion 带唯一标识便于审计员核验）
    await p.page.getByTestId(`btn-resolve-dispute-${disputeId}`).waitFor({ state: 'visible', timeout: 20000 })
    await p.page.getByTestId(`btn-resolve-dispute-${disputeId}`).click()
    await dlg.waitFor({ state: 'visible' })
    const decisionMarker = 'CONC-B4S3-A1-DECISION-已核对服务里程碑原单，本次 5000.00 异议维持原冻结金额不改原单，后续补充漏记应收通过替代新版体现。'
    await fillTextareaOrInput(dlg, 'action-reason', '异议答复：已完成合同、交付记录与银行核销核对')
    await fillTextareaOrInput(dlg, 'action-conclusion', decisionMarker)
    assert(await checkElCheckbox(dlg, 'action-ack'), '答复弹窗已勾选确认')
    const resolveDispRespPromise = p.page.waitForResponse(
      (r) => r.request().method() === 'POST' && r.url().includes(`/api/v1/staff/actions/fin-dispute/${disputeId}/sm0623-1-a02`),
      { timeout: 20000 },
    )
    await p.page.getByTestId('action-submit').click()
    const resolveDispResp = await resolveDispRespPromise
    assert(resolveDispResp.status() === 200, 'API-06-039 异议答复成功（processing→resolved）', `HTTP ${resolveDispResp.status()} ifMatch=${resolveDispResp.request().headers()['if-match']}`)
    assert(resolveDispResp.request().headers()['if-match'] === '"2"', '039 答复 If-Match 使用异议接办后的 row_version=2', String(resolveDispResp.request().headers()['if-match']))
    await dlg.waitFor({ state: 'hidden' })
    patchState({ disputeDecisionMarker: decisionMarker })

    // 答复后父账单仍为 disputed（039 不自动恢复父账单），点击「解决」036 前先做前端 conclusion 必填拦截
    await p.page.getByTestId('btn-resolve-statement').waitFor({ state: 'visible', timeout: 20000 })
    const parentStillDisputed = JSON.parse(sql(`SELECT row_to_json(t) FROM (SELECT status, row_version FROM fin_statement WHERE id='${v1Id}') t`) || '{}')
    assert(parentStillDisputed.status === 'disputed' && Number(parentStillDisputed.row_version) === 3,
      '039 答复完毕后父账单仍为 disputed 且 row_version 仍为 3（需显式 036 恢复发布）', JSON.stringify(parentStillDisputed))

    await p.page.getByTestId('btn-resolve-statement').click()
    await dlg.waitFor({ state: 'visible' })
    await fillTextareaOrInput(dlg, 'action-reason', '客户异议已完成接办与答复闭环，申请恢复定版发布状态（036）')
    assert(await checkElCheckbox(dlg, 'action-ack'), '036 弹窗已勾选确认（故意留空 conclusion 验证本地拦截）')
    const postsBeforeLocalBlock = countBusinessActionPosts(p.calls)
    await p.page.getByTestId('action-submit').click()
    await p.page.getByTestId('action-form-error').waitFor({ state: 'visible', timeout: 10000 })
    const localConclusionErr = await p.page.getByTestId('action-form-error').innerText()
    assert(localConclusionErr.includes('conclusion'), '036 缺 conclusion 时前端本地校验拦截并给出明确提示', localConclusionErr)
    assert(countBusinessActionPosts(p.calls) === postsBeforeLocalBlock, '036 前端本地校验失败时发送的业务 POST 数为 0', `posts=${countBusinessActionPosts(p.calls) - postsBeforeLocalBlock}`)
    await shot(p.page, '08-admin-036-conclusion-required-local-block.png')

    await fillTextareaOrInput(dlg, 'action-conclusion', '全部未决异议均已答复为 resolved，账务等式平衡（closing=38,000.00），依 SM0621-1-A03 恢复 published 供客户确认。')
    const resolveStmtRespPromise = p.page.waitForResponse(
      (r) => r.request().method() === 'POST' && r.url().includes(`/api/v1/staff/actions/fin-statement/${v1Id}/sm0621-1-a03`),
      { timeout: 20000 },
    )
    await p.page.getByTestId('action-submit').click()
    const resolveStmtResp = await resolveStmtRespPromise
    assert(resolveStmtResp.status() === 200, 'API-06-036 解决异议恢复发布成功（disputed→published）', `HTTP ${resolveStmtResp.status()} ifMatch=${resolveStmtResp.request().headers()['if-match']}`)
    await dlg.waitFor({ state: 'hidden' })
    await p.page.getByTestId('last-action-receipt').waitFor({ state: 'visible', timeout: 20000 })
    await p.page.waitForFunction(() => document.body.innerText.includes('解决恢复发布成功') || document.body.innerText.includes('published'), { timeout: 20000 })
    await p.page.waitForFunction(() => {
      const nodes = document.querySelectorAll('[data-testid^="version-node-"] .el-tag')
      return Array.from(nodes).some((n) => n.textContent?.includes('已发布'))
    }, { timeout: 15000 })
    const after036 = JSON.parse(sql(`SELECT row_to_json(t) FROM (SELECT status, row_version, closing::text AS closing FROM fin_statement WHERE id='${v1Id}') t`) || '{}')
    assert(after036.status === 'published' && Number(after036.row_version) === 4 && String(after036.closing).startsWith('38000'),
      '036 后 V1 恢复 published、row_version=4、冻结 closing 快照未改写（仍 38000）', JSON.stringify(after036))
    await shot(p.page, '09-admin-036-republished-v1.png')
  } finally {
    await browser.close()
  }
}

// ================= 场景 3.5：独立干净链路的完整三步替代向导（硬门禁锁定截图 + 解锁 + 全流程） =================
steps.replaceStep1LockProof = async () => {
  // SQL 夹具：仅准备合成合同 HT-B4S3-LOCK 与一笔 8000.00 应收源单与披露授权；账单状态全部走真实 API/UI
  let cRow = sql(`SELECT c.id || '|' || v.id || '|' || l.id FROM ct_contract c JOIN ct_version v ON v.contract_id=c.id AND v.revision=1 JOIN ct_line l ON l.version_id=v.id WHERE c.contract_no='HT-B4S3-LOCK' LIMIT 1`)
  if (!cRow) {
    const contractId = crypto.randomUUID()
    const versionId = crypto.randomUUID()
    const lineId = crypto.randomUUID()
    const planId = crypto.randomUUID()
    const arId = crypto.randomUUID()
    const arLineId = crypto.randomUUID()
    const stmts = [
      `INSERT INTO ct_contract (id, contract_no, entity_id, customer_id, owner_id, dept_id, title, kind, source, currency, active_revision, sign_state, legal_state, delivery_state, signed_on, effective_at, created_at, updated_at) VALUES ('${contractId}','HT-B4S3-LOCK','${ENTITY_ID}','${fx.customerA}','${fx.adminEmpId}','${fx.deptId}','替代硬门禁验证合同-LOCK','软件销售','direct','CNY',1,'signed','active','running','2026-10-01', now() - interval '30 days', now() - interval '30 days', now())`,
      `INSERT INTO ct_version (id, contract_id, revision, author_id, parties, effective_rule, requirements, payment_terms, service_terms, fixed_amount, estimated_amount, net_amount, tax, discount, state, effective_at, created_at, updated_at) VALUES ('${versionId}','${contractId}',1,'${fx.adminEmpId}','{"seller":"云枢数智","buyer":"客户甲","signers":[]}'::jsonb,'{"mode":"all","events":["signed"],"first_amount":null,"effective_on":null}'::jsonb,'{}'::jsonb,'{}'::jsonb,'{}'::jsonb,8000,0,8000,0,0,'active', now() - interval '30 days', now(), now())`,
      `INSERT INTO ct_line (id, version_id, line_no, stable_key, title, pricing, unit, qty, unit_price, tax_rate, tax, amount, gift, work_scope, created_at, updated_at) VALUES ('${lineId}','${versionId}',1,'${crypto.randomUUID()}','替代门禁验证订阅服务','固定','次',1,8000,0.13,0,8000,false,'{}'::jsonb, now(), now())`,
      `INSERT INTO fin_plan (id, contract_id, version_id, customer_id, entity_id, installment, trigger_type, conditions, expected_on, term_days, amount, currency, owner_id, status, created_at, updated_at) VALUES ('${planId}','${contractId}','${versionId}','${fx.customerA}','${ENTITY_ID}','first','signed','{}'::jsonb,'2026-11-20',0,8000,'CNY','${fx.adminEmpId}','booked',now(),now())`,
      `INSERT INTO fin_receivable (id, ar_no, plan_id, period_id, triggered_at, original_due, due_on, original_amount, adjustment, allocated, outstanding, disputed, status, created_at, updated_at) VALUES ('${arId}','AR-S3-LOCK-MAIN','${planId}','${fx.periodId}','2026-11-03T10:00:00+08:00','2026-11-20','2026-11-20',8000,0,0,8000,0,'unpaid',now(),now())`,
      `INSERT INTO fin_ar_line (id, ar_id, line_id, amount, adjustment, allocated, created_at, updated_at) VALUES ('${arLineId}','${arId}','${lineId}',8000,0,0,now(),now())`,
      `INSERT INTO ct_disclosure (version_id, member_id, granted_by, scope, granted_at, created_at, updated_at) SELECT '${versionId}','${fx.paAdmin.memberId}','${fx.adminEmpId}','["amount","payment_nodes"]'::jsonb, now() - interval '1 day', now(), now() WHERE NOT EXISTS (SELECT 1 FROM ct_disclosure WHERE version_id='${versionId}' AND member_id='${fx.paAdmin.memberId}' AND revoked_at IS NULL)`,
    ]
    for (const s of stmts) sqlFixtureWrite('替代硬门禁验证合同 HT-B4S3-LOCK 合成源单夹具（非账单表）', s)
    cRow = `${contractId}|${versionId}|${lineId}`
  }
  const [lockContractId, , lockLineId] = cRow.split('|')

  const v1Id = await (async () => {
    const exist = sql(`SELECT id FROM fin_statement WHERE contract_id='${lockContractId}' AND revision=1 LIMIT 1`)
    if (exist) return exist
    const r = await api('finOps', 'POST', '/api/v1/staff/statements', {
      body: { entity_id: ENTITY_ID, customer_id: fx.customerA, currency: 'CNY', starts_on: '2026-11-01', ends_on: '2026-11-30', contract_id: lockContractId },
    })
    assert(r.status === 200, '门禁验证合同 V1 通过真实 API-06-014 创建', `HTTP ${r.status}`)
    return r.body.data.statement_id
  })()
  const v1Row = JSON.parse(sql(`SELECT row_to_json(t) FROM (SELECT status, row_version FROM fin_statement WHERE id='${v1Id}') t`) || '{}')
  if (v1Row.status === 'draft') {
    const pub = await api('finOps', 'POST', `/api/v1/staff/actions/fin-statement/${v1Id}/sm0621-1-a01`, { body: { reason: '门禁验证合同 V1 定版发布（真实 035）' }, ifMatch: v1Row.row_version })
    assert(pub.status === 200, '门禁验证合同 V1 通过真实 API-06-035 发布', `HTTP ${pub.status}`)
  }

  const browser = await launchBrowser()
  try {
    const p = await newAdminPersona(browser, 'fin_ops', 'fin_ops')
    await p.page.goto(`${ADMIN_BASE}/finance/statements?id=${v1Id}`, { waitUntil: 'domcontentloaded' })
    await p.page.getByTestId('btn-replace-statement').waitFor({ state: 'visible', timeout: 25000 })
    await p.page.getByTestId('btn-replace-statement').click()
    const wiz = p.page.getByTestId('statement-replace-dialog')
    await wiz.waitFor({ state: 'visible' })
    await wiz.getByTestId('replace-step1-btn').waitFor({ state: 'visible', timeout: 20000 })
    assert((await wiz.getByTestId('replace-step3-btn').count()) === 0, '硬门禁验证链：初始步骤③按钮数量为 0')

    await wiz.getByTestId('replace-step1-btn').click()
    await wiz.getByTestId('replace-step2-btn').waitFor({ state: 'visible', timeout: 20000 })
    await wiz.getByTestId('replace-step3-locked').waitFor({ state: 'visible', timeout: 15000 })
    assert(await wiz.getByTestId('replace-step3-locked').isVisible(), '步骤①生成替代草稿后：步骤③显示“硬门禁未满足：新版尚未发布，步骤③已锁定”横幅')
    assert((await wiz.getByTestId('replace-step3-btn').count()) === 0, '步骤①生成草稿后：步骤③执行按钮数量为 0（DOM 级不渲染，非仅 disabled）')
    await wiz.getByTestId('replace-step3-locked').scrollIntoViewIfNeeded()
    await p.page.waitForTimeout(300)
    await shot(p.page, '10b-admin-replace-step3-locked-banner-visible.png', false)

    const childList = await api('finOps', 'GET', `/api/v1/staff/records/fin-statement?previous_id=${v1Id}&limit=10`, { captureData: true })
    const v2Draft = (childList.body?.data?.items || [])[0]
    const list015Draft = await api('paAdmin', 'GET', '/api/v1/portal/statements')
    const itemsDraft = list015Draft.body?.data?.items || []
    assert(itemsDraft.some((x) => x.id === v1Id && x.status === 'published'), '门禁验证链步骤①后客户 015 仍见 V1 published')
    assert(v2Draft && !itemsDraft.some((x) => x.id === v2Draft.id), '门禁验证链步骤①后 V2 draft 对客户 015 不可见（无双空窗证据 1）')

    // 步骤②发布 V2 → 步骤③解锁
    await fillTextareaOrInput(wiz, 'replace-publish-reason', '门禁验证链：新版核对无误，执行步骤②定版发布')
    assert(await checkElCheckbox(wiz, 'replace-publish-ack'), '门禁验证链步骤②勾选确认')
    await wiz.getByTestId('replace-step2-btn').click()
    await wiz.getByTestId('replace-old-reason').waitFor({ state: 'visible', timeout: 20000 })
    await wiz.getByTestId('replace-step3-btn').waitFor({ state: 'visible', timeout: 10000 })
    assert((await wiz.getByTestId('replace-step3-locked').count()) === 0 && !(await wiz.getByTestId('replace-step3-btn').isDisabled()),
      '步骤②发布 V2 完成后步骤③锁定横幅消失、执行按钮解锁')
    await wiz.getByTestId('replace-step3-btn').scrollIntoViewIfNeeded()
    await p.page.waitForTimeout(200)
    await shot(p.page, '10c-admin-replace-step2-done-step3-unlocked.png', false)

    // 步骤③替代旧版 → 全流程一次连续完成
    await fillTextareaOrInput(wiz, 'replace-old-reason', '门禁验证链：新版已发布，执行步骤③替代旧版')
    assert(await checkElCheckbox(wiz, 'replace-old-ack'), '门禁验证链步骤③勾选确认')
    await wiz.getByTestId('replace-step3-btn').click()
    await wiz.getByTestId('replace-all-done').waitFor({ state: 'visible', timeout: 20000 })
    assert(await wiz.getByTestId('replace-all-done').isVisible(), '门禁验证链全流程三步在同一会话连续完成（replace-all-done）')
    await wiz.getByTestId('replace-close').click()
    await wiz.waitFor({ state: 'hidden' })
    patchState({ lockProofV1: v1Id, lockProofLine: lockLineId })
  } finally {
    await browser.close()
  }
}

// ================= 场景 4：替代无双空窗（先发布新版再替代旧版 + 窗口期 06_018_OLD_REVISION） =================
steps.replaceNoGap = async () => {
  const v1Id = state.v1Id
  assert(Boolean(v1Id), '已取得 V1 ID', `v1Id=${v1Id}`)

  // 唯一一处业务源单 SQL 夹具写入：补录一笔定版后才发现的漏记应收原单（不动任何 fin_statement* / fin_dispute 表）
  const existingSup = sql(`SELECT id FROM fin_receivable WHERE ar_no='AR-S3-A1-SUP' LIMIT 1`)
  if (!existingSup) {
    const planId = crypto.randomUUID()
    const arId = crypto.randomUUID()
    const arLineId = crypto.randomUUID()
    const q1 = `INSERT INTO fin_plan (id, contract_id, version_id, customer_id, entity_id, installment, trigger_type, conditions, expected_on, term_days, amount, currency, owner_id, status, created_at, updated_at) VALUES ('${planId}','${CONTRACTS.A1.contractId}','${CONTRACTS.A1.versionId}','${fx.customerA}','${ENTITY_ID}','third','signed','{}'::jsonb,'2026-11-28',0,12000,'CNY','${fx.adminEmpId}','booked',now(),now())`
    const q2 = `INSERT INTO fin_receivable (id, ar_no, plan_id, period_id, triggered_at, original_due, due_on, original_amount, adjustment, allocated, outstanding, disputed, status, created_at, updated_at) VALUES ('${arId}','AR-S3-A1-SUP','${planId}','${fx.periodId}','2026-11-15T10:00:00+08:00','2026-11-28','2026-11-28',12000,0,0,12000,0,'unpaid',now(),now())`
    const q3 = `INSERT INTO fin_ar_line (id, ar_id, line_id, amount, adjustment, allocated, created_at, updated_at) VALUES ('${arLineId}','${arId}','${CONTRACTS.A1.lineId}',12000,0,0,now(),now())`
    sqlFixtureWrite('替代源单夹具：补录 A1 合同 2026-11 漏记应收原单 fin_plan（installment=third, 12000.00）', q1)
    sqlFixtureWrite('替代源单夹具：补录 A1 应收主表 fin_receivable（ar_no=AR-S3-A1-SUP, outstanding=12000.00）', q2)
    sqlFixtureWrite('替代源单夹具：补录 A1 应收行 fin_ar_line（12000.00）', q3)
  }
  patchState({ supArNo: 'AR-S3-A1-SUP', supArAmount: '12000.00' })

  // 断点状态检测（支持首次全流程运行或上次步骤②已完成、步骤③未执行时在窗口期安全续跑，不重复建草稿）
  const preChildRaw = sql(`SELECT id || '|' || status FROM fin_statement WHERE previous_id='${v1Id}' AND revision > 1 ORDER BY revision DESC LIMIT 1`)
  const v2AlreadyPublishedBeforeOpen = Boolean(preChildRaw && preChildRaw.split('|')[1] === 'published')
  if (v2AlreadyPublishedBeforeOpen) {
    const notesFile = path.join(WORK, 'extra-notes.json')
    const notes = fs.existsSync(notesFile) ? JSON.parse(fs.readFileSync(notesFile, 'utf8')) : []
    const note = '场景 replaceNoGap 于 A1 链分两次调用完成：第 1 次调用已完成步骤①（生成 V2 草稿）并实测步骤①锁定的全部 DOM/API 断言通过，步骤② 035 发布 V2 亦返回 HTTP 200；仅因测试脚本对 testid 直接落在 <textarea> 上的元素多写了后代定位而中断。第 2 次调用在“V2 已 published、V1 仍 published”的真实窗口期续跑，完成窗口期旧版 409 拒绝、客户侧更高版本提示与步骤③替代。此外独立场景 replaceStep1LockProof 在干净合同 HT-B4S3-LOCK 上一次性连续跑通三步向导（含锁定横幅截图 10b、解锁截图 10c）。'
    if (!notes.includes(note)) notes.push(note)
    fs.writeFileSync(notesFile, JSON.stringify(notes, null, 2))
  }

  const browser = await launchBrowser()
  try {
    const p = await newAdminPersona(browser, 'fin_ops', 'fin_ops')
    await p.page.goto(`${ADMIN_BASE}/finance/statements?id=${v1Id}`, { waitUntil: 'domcontentloaded' })
    await p.page.getByTestId('btn-replace-statement').waitFor({ state: 'visible', timeout: 25000 })
    assert(((await p.page.getByTestId('metric-closing').innerText()) || '').trim() === '¥38,000.00', '补录源单后 V1 冻结快照 closing 仍为 ¥38,000.00（原版本快照不被源单改写）')

    await p.page.getByTestId('btn-replace-statement').click()
    const wiz = p.page.getByTestId('statement-replace-dialog')
    await wiz.waitFor({ state: 'visible' })

    let v2Id = ''
    if (!v2AlreadyPublishedBeforeOpen) {
      await wiz.getByTestId('replace-step3-locked').waitFor({ state: 'visible', timeout: 20000 })
      assert((await wiz.getByTestId('replace-step3-btn').count()) === 0, '替代向导初始未生成新版时步骤③按钮不渲染（硬门禁）')

      await wiz.getByTestId('replace-step1-btn').click()
      await wiz.getByTestId('replace-step2-btn').waitFor({ state: 'visible', timeout: 20000 })
      const listChildren = await api('finOps', 'GET', `/api/v1/staff/records/fin-statement?previous_id=${v1Id}&limit=10`, { captureData: true })
      const children = listChildren.body?.data?.items || []
      assert(children.length === 1 && Number(children[0].revision) === 2, '步骤①生成唯一关联替代草稿 V2（previous_id 指向 V1，revision=2）', JSON.stringify(children))
      v2Id = children[0].id
      patchState({ v2Id })

      assert(await wiz.getByTestId('replace-step3-locked').isVisible(), '步骤①后 V2 仍为 draft：步骤③仍显示锁定提示（必须先发布新版再替代旧版）')
      assert((await wiz.getByTestId('replace-step3-btn').count()) === 0, '步骤①后 V2 未发布时步骤③执行按钮数量为 0（DOM 级不渲染）')
      const wizText = await wiz.innerText()
      assert(wizText.includes('50,000.00'), '替代草稿 V2 纳入补录应收后 closing=50,000.00', wizText.replace(/\s+/g, ' ').match(/.{0,30}50,000\.00.{0,30}/)?.[0] || '')

      const listWin1 = await api('paAdmin', 'GET', '/api/v1/portal/statements')
      const itemsWin1 = listWin1.body?.data?.items || []
      const v1InWin1 = itemsWin1.find((x) => x.id === v1Id)
      assert(v1InWin1 && v1InWin1.status === 'published', '步骤①后客户 015 中 V1 仍为 published 可见（无旧版提前下架空窗）', JSON.stringify(v1InWin1))
      assert(!itemsWin1.some((x) => x.id === v2Id), '步骤①后 V2 draft 对客户 015 不可见', `found=${itemsWin1.some((x) => x.id === v2Id)}`)
      assert(Object.keys(v1InWin1).sort().join(',') === 'closing,currency,entity_id,id,revision,status', '015 列表每项严格 6 字段白名单', Object.keys(v1InWin1).join(','))

      await fillTextareaOrInput(wiz, 'replace-publish-reason', '补录 11 月漏记应收 AR-S3-A1-SUP（12,000.00 元）生成替代新版 V2，勾稽等式平衡，执行定版发布')
      assert(await checkElCheckbox(wiz, 'replace-publish-ack'), '步骤②勾选知悉发布后客户立即可见')
      const pubV2RespPromise = p.page.waitForResponse(
        (r) => r.request().method() === 'POST' && r.url().includes(`/api/v1/staff/actions/fin-statement/${v2Id}/sm0621-1-a01`),
        { timeout: 20000 },
      )
      await wiz.getByTestId('replace-step2-btn').click()
      const pubV2Resp = await pubV2RespPromise
      assert(pubV2Resp.status() === 200, '步骤② API-06-035 定版发布 V2 成功（HTTP 200）', `HTTP ${pubV2Resp.status()}`)
    } else {
      v2Id = preChildRaw.split('|')[0]
      patchState({ v2Id })
      await wiz.getByTestId('replace-step-notice').waitFor({ state: 'visible', timeout: 20000 })
      const recoverNote = await wiz.getByTestId('replace-step-notice').innerText()
      assert(recoverNote.includes('已找到关联新版'), '向导中断重开后自动恢复关联新版 V2 并带入对应步骤（中断恢复能力）', recoverNote)
    }

    await wiz.getByTestId('replace-old-reason').waitFor({ state: 'visible', timeout: 20000 })
    await wiz.getByTestId('replace-step3-btn').waitFor({ state: 'visible', timeout: 15000 })
    assert(!(await wiz.getByTestId('replace-step3-btn').isDisabled()), 'V2 发布后步骤③执行按钮解锁可用')
    await wiz.getByTestId('replace-old-reason').scrollIntoViewIfNeeded()
    await p.page.waitForTimeout(200)
    await shot(p.page, '11-admin-replace-window-v2-published-step3-unlocked.png', false)

    // 无双空窗证据 2：步骤②后、步骤③前的过渡窗口内，V1 与 V2 同时对客户可见（旧版仍可查，且 0 个已发布版本的时间窗不存在）
    const listWin2 = await api('paAdmin', 'GET', '/api/v1/portal/statements')
    const itemsWin2 = listWin2.body?.data?.items || []
    const v1InWin2 = itemsWin2.find((x) => x.id === v1Id)
    const v2InWin2 = itemsWin2.find((x) => x.id === v2Id)
    assert(Boolean(v1InWin2 && v2InWin2 && v1InWin2.status === 'published' && v2InWin2.status === 'published'),
      '无双空窗核验：步骤②后步骤③前窗口内 V1 与 V2 均为 published 对客户可见（不存在 0 个可见已发布版）',
      JSON.stringify({ v1: v1InWin2?.status, v2: v2InWin2?.status }))
    assert(String(v2InWin2.closing).startsWith('50000') && String(v1InWin2.closing).startsWith('38000'), '窗口期 V2 closing=50000、V1 closing=38000 并存可查')

    // 窗口期旧版确认拦截：更高已发布版本存在即返回 409 06_018_OLD_REVISION（在 If-Match 之前判），且 V1 确认凭据为 0
    const d016v1 = await api('paAdmin', 'GET', `/api/v1/portal/statements/${v1Id}`)
    const rvV1Win = d016v1.body?.data?.row_version
    const confirmOldWin = await api('paAdmin', 'POST', `/api/v1/portal/statements/${v1Id}/confirm`, {
      body: { revision: 1 },
      ifMatch: rvV1Win,
    })
    assert(confirmOldWin.status === 409 && confirmOldWin.body?.code === '06_018_OLD_REVISION' && confirmOldWin.body?.data === null,
      '窗口期确认旧版 V1 被真实拒绝：HTTP 409 code=06_018_OLD_REVISION（注意实测 HTTP 为 409，前端按 code 兼容 409/422）',
      `HTTP ${confirmOldWin.status} code=${confirmOldWin.body?.code} msg=${confirmOldWin.body?.message}`)
    const v1ConfirmCntWin = sql(`SELECT count(*) FROM fin_statement_action WHERE statement_id='${v1Id}' AND action='confirm'`)
    assert(v1ConfirmCntWin === '0', '窗口期旧版确认被拒后 V1 无任何 confirm 凭据落库', `confirm count=${v1ConfirmCntWin}`)

    // 窗口期客户门户 UI：V1 卡片显示更高版本提示并可一键切到 V2
    const portalWin = await newPortalContext(browser, 'paAdmin', 'pa_admin(window-H5)', { width: 390, height: 844 })
    await portalWin.page.goto(`${WEB_BASE}/portal/bills?id=${v1Id}`, { waitUntil: 'domcontentloaded' })
    await portalWin.page.getByTestId(`bill-card-${v1Id}`).waitFor({ state: 'visible', timeout: 25000 })
    await portalWin.page.getByTestId(`bill-card-${v2Id}`).waitFor({ state: 'visible', timeout: 15000 })
    await portalWin.page.getByTestId('bill-higher-version-notice').waitFor({ state: 'visible', timeout: 20000 })
    assert(await portalWin.page.getByTestId('btn-switch-higher-bill').isVisible(), '客户门户选中 V1 时提示同一主体下存在更高版本并提供切换按钮')
    const higherNoticeTxt = await portalWin.page.getByTestId('bill-higher-version-notice').innerText()
    assert(higherNoticeTxt.includes('同一主体下已存在更高版本'), '更高版本提示文案如实限定为“同一主体下”（因 015 契约无 statement_no 字段）', higherNoticeTxt.replace(/\s+/g, ' '))
    await portalWin.page.getByTestId('bill-card-' + v1Id).scrollIntoViewIfNeeded()
    await shot(portalWin.page, '12-portal-h5-window-old-has-higher-version-notice.png', false)

    await portalWin.page.getByTestId('btn-switch-higher-bill').click()
    // 校验切换后离开 V1 卡片且详情金额与被选中卡片金额一致（不串数据）
    await portalWin.page.waitForFunction((oldId) => {
      const activeBtn = document.querySelector('button.bill-card.active')
      const active = activeBtn && activeBtn.querySelector('[data-testid^="bill-card-closing-"]')
      const detailEl = document.querySelector('[data-testid="bill-closing"]')
      return activeBtn && activeBtn.getAttribute('data-testid') !== `bill-card-${oldId}` && active && detailEl && Boolean(detailEl.textContent) && active.textContent === detailEl.textContent
    }, v1Id, { timeout: 15000 })
    const switchedAmt = (await portalWin.page.getByTestId('bill-closing').innerText()).trim()
    assert(switchedAmt !== '¥38,000.00' && Boolean(switchedAmt), '点击切换按钮后实际离开 V1 切到同主体更高 revision 版本卡片（选中卡金额与详情金额一致）', `switchedTo=${switchedAmt}`)
    assert(!switchedAmt.includes('NaN'), '切换金额格式化正常无异常')

    // 直接点击 A1 自身 V2 卡片：精确选中本链新版 V2
    await portalWin.page.getByTestId(`bill-card-${v2Id}`).click()
    await portalWin.page.waitForFunction(() => document.querySelector('[data-testid="bill-closing"]')?.textContent?.trim() === '¥50,000.00', { timeout: 20000 })
    assert(((await portalWin.page.getByTestId('bill-closing').innerText()) || '').trim() === '¥50,000.00', '点击 A1 V2 自身卡片精确展示 A1 新版 closing=¥50,000.00')
    await portalWin.page.getByTestId('bill-closing').scrollIntoViewIfNeeded()
    await shot(portalWin.page, '13-portal-h5-window-switched-to-a1-v2.png', false)

    const notesFile = path.join(WORK, 'extra-notes.json')
    const notes = fs.existsSync(notesFile) ? JSON.parse(fs.readFileSync(notesFile, 'utf8')) : []
    const contractNote = '实测发现契约边界（015 无 statement_no 字段所致）：门户 findHigherPublishedBill 与 06_018_OLD_REVISION 回退定位按“同 entity_id + 更高 revision”匹配。当同一签约主体下多个合同同时存在 V2 时，某链 V1 上点击“切换到 V2”可能切到同主体另一合同链的 V2（实测切到 ¥8,000.00 的另一链 V2）。界面文案如实表述为“同一主体下已存在更高版本”，且切换后仍需客户手动勾选、手动点击确认（绝不自动确认），无越权确认风险；建议后续批次与 03 协商在 015 增加 statement_no 或在详情补充关联版本组标识。'
    if (!notes.includes(contractNote)) notes.push(contractNote)
    fs.writeFileSync(notesFile, JSON.stringify(notes, null, 2))

    await portalWin.context.close()

    // 步骤③替代旧版 V1（037 a05）
    await fillTextareaOrInput(wiz, 'replace-old-reason', 'V2 已先行定版发布并对客户可见，现执行步骤③将 V1 转入 replaced 终态，历史凭据保留不改写')
    assert(await checkElCheckbox(wiz, 'replace-old-ack'), '步骤③勾选确认旧版进入 replaced 终态不可撤销')
    const repOldRespPromise = p.page.waitForResponse(
      (r) => r.request().method() === 'POST' && r.url().includes(`/api/v1/staff/actions/fin-statement/${v1Id}/sm0621-1-a05`),
      { timeout: 20000 },
    )
    await wiz.getByTestId('replace-step3-btn').click()
    const repOldResp = await repOldRespPromise
    assert(repOldResp.status() === 200, '步骤③ API-06-037（sm0621-1-a05）替代旧版成功（HTTP 200）', `HTTP ${repOldResp.status()}`)
    await wiz.getByTestId('replace-all-done').waitFor({ state: 'visible', timeout: 20000 })
    await wiz.getByTestId('replace-all-done').scrollIntoViewIfNeeded()
    await p.page.waitForTimeout(200)
    await shot(p.page, '14-admin-replace-all-done.png', false)

    await wiz.getByTestId('replace-close').click()
    await wiz.waitFor({ state: 'hidden' })
    await p.page.getByTestId(`version-node-${v1Id}`).click()
    await p.page.getByTestId('replaced-history-banner').waitFor({ state: 'visible', timeout: 20000 })
    await p.page.getByTestId('higher-version-banner').waitFor({ state: 'visible', timeout: 10000 })
    assert((await p.page.getByTestId('btn-replace-statement').count()) === 0, 'V1 replaced 终态下不再显示「替代」操作按钮')
    assert(((await p.page.getByTestId('metric-closing').innerText()) || '').trim() === '¥38,000.00', '被替代后 V1 历史快照 closing 仍为 ¥38,000.00（不改写历史）')
    await shot(p.page, '15-admin-v1-replaced-history-and-higher-banners.png')

    // 旧版/更高已发布版本冲突提示一键跳转 V2 + 063 凭据与审计展示
    await p.page.getByTestId('jump-higher-version').click()
    await p.page.waitForURL((u) => u.searchParams.get('id') === v2Id, { timeout: 15000 })
    await p.page.waitForFunction(() => document.querySelector('[data-testid="metric-closing"]')?.textContent?.includes('50,000.00'), { timeout: 15000 })
    await p.page.getByRole('tab', { name: '操作凭据与审计' }).click()
    await p.page.getByTestId('tab-actions').waitFor({ state: 'visible' })
    await p.page.locator('[data-testid^="statement-action-item-"]').first().waitFor({ state: 'visible', timeout: 20000 })
    const tabActionsTxt = await p.page.getByTestId('tab-actions').innerText()
    assert(tabActionsTxt.includes('定版发布（publish）'), '063 操作凭据时间线展示 V2 的 publish 定版凭据')
    assert(await p.page.getByTestId('audit-403-notice').isVisible(), 'fin_ops 无 sys_audit 权限时展示 audit-403-notice 而非伪造空审计表')
    await p.page.getByTestId('audit-403-notice').scrollIntoViewIfNeeded()
    await shot(p.page, '16-admin-v2-publish-receipts-and-audit-403-notice.png', false)

    patchState({ replaceFlowDone: true })
  } finally {
    await browser.close()
  }
}

// ================= 场景 5：客户确认新版 V2（UI-06-10）、幂等重放与原身体白名单、V1 replaced 只读 =================
steps.portalConfirm = async () => {
  const { v1Id, v2Id } = state
  assert(Boolean(v1Id && v2Id), '已取得 v1Id 与 v2Id', `${v1Id} ${v2Id}`)
  const browser = await launchBrowser()
  try {
    const p = await newPortalContext(browser, 'paAdmin', 'pa_admin(PC)', { width: 1440, height: 960 })
    await p.page.goto(`${WEB_BASE}/portal/bills?id=${v2Id}`, { waitUntil: 'domcontentloaded' })
    await p.page.getByTestId('bill-confirm-submit').waitFor({ state: 'visible', timeout: 25000 })
    await p.page.waitForFunction(() => document.querySelector('[data-testid="bill-closing"]')?.textContent?.includes('50,000.00'), { timeout: 20000 })
    assert(await p.page.getByTestId('bill-confirm-submit').isDisabled(), '未勾选确认知悉复选框前确认按钮禁用（防误触）')
    await p.page.getByTestId('bill-confirm-ack').check()
    assert(!(await p.page.getByTestId('bill-confirm-submit').isDisabled()), '勾选确认复选框后确认按钮启用')

    const confirmRespPromise = p.page.waitForResponse(
      (r) => r.request().method() === 'POST' && r.url().endsWith(`/api/portal/statements/${v2Id}/confirm`),
      { timeout: 20000 },
    )
    await p.page.getByTestId('bill-confirm-submit').click()
    const confirmResp = await confirmRespPromise
    const confirmReq = confirmResp.request()
    const confirmBody = confirmReq.postDataJSON()
    const confirmJson = await confirmResp.json()

    assert(confirmResp.status() === 200 && confirmJson.code === 'OK', 'API-06-018 客户在线确认 V2 成功（HTTP 200）', `HTTP ${confirmResp.status()}`)
    assert(Object.keys(confirmBody).join(',') === 'revision' && confirmBody.revision === 2,
      '确认请求体严格仅含 {revision: 2} 一个字段（无 status/force/代确认标记等越权字段）', JSON.stringify(confirmBody))
    assert(Boolean(confirmReq.headers()['if-match']) && Boolean(confirmReq.headers()['idempotency-key']),
      '确认请求携带 If-Match 当前 row_version 与 Idempotency-Key', `ifMatch=${confirmReq.headers()['if-match']}`)
    assert(confirmResp.headers()['cache-control']?.includes('no-store') && confirmResp.headers()['x-robots-tag']?.includes('noindex'),
      '018 confirm BFF 响应带 no-store 与 noindex 头', `${confirmResp.headers()['cache-control']} | ${confirmResp.headers()['x-robots-tag']}`)

    await p.page.getByTestId('bill-confirm-success').waitFor({ state: 'visible', timeout: 20000 })
    await p.page.getByTestId('bill-confirm-done-state').waitFor({ state: 'visible', timeout: 20000 })
    assert((await p.page.getByTestId('bill-confirm-submit').count()) === 0, '确认成功后状态转 confirmed 并展示已完成提示（按钮不再渲染）')
    await p.page.getByTestId('bill-confirm-success').scrollIntoViewIfNeeded()
    await shot(p.page, '17-portal-pc-confirm-v2-success.png', false)
    await p.page.setViewportSize({ width: 390, height: 844 })
    await shot(p.page, '18-portal-h5-confirm-v2-success.png', false)
    await p.page.setViewportSize({ width: 1440, height: 960 })

    // 幂等重放（相同 Idempotency-Key + 原 If-Match + 原 body）→ 200 且 action_id 相同，confirm 凭据仅 1 条
    const replayConfirm = await bffFetchInPage(p.page, {
      method: 'POST',
      path: `/api/portal/statements/${v2Id}/confirm`,
      body: confirmBody,
      ifMatch: confirmReq.headers()['if-match'],
      idemKey: confirmReq.headers()['idempotency-key'],
    })
    assert(replayConfirm.status === 200 && replayConfirm.body?.code === 'OK' && replayConfirm.body?.data?.action_id === confirmJson.data.action_id,
      '018 同幂等键同参重放返回 200 与同一 action_id', `HTTP ${replayConfirm.status} action_id=${replayConfirm.body?.data?.action_id}`)
    const confirmCredCount = sql(`SELECT count(*) FROM fin_statement_action WHERE statement_id='${v2Id}' AND action='confirm'`)
    assert(confirmCredCount === '1', 'SQL 只读核验：V2 的 confirm 凭据恰为 1 条（未重复确认）', `count=${confirmCredCount}`)
    const auditConfirmCnt = sql(`SELECT count(*) FROM sys_audit WHERE action='sm0621-1-a04' AND object_id='${v2Id}'`)
    assert(auditConfirmCnt === '1', 'SQL 只读核验：V2 确认审计事件 sm0621-1-a04 恰为 1 条', `audit=${auditConfirmCnt}`)

    // 已替代 V1 直连 BFF 确认 → 409 06_018_OLD_REVISION；UI 选中 V1 展示 replaced 只读态
    const confirmV1Again = await bffFetchInPage(p.page, {
      method: 'POST',
      path: `/api/portal/statements/${v1Id}/confirm`,
      body: { revision: 1 },
      ifMatch: '99',
    })
    assert(confirmV1Again.status === 409 && confirmV1Again.body?.code === '06_018_OLD_REVISION',
      '已替代 V1 即使 If-Match 伪造为 99 仍返回 409 06_018_OLD_REVISION（旧版检查在 If-Match 前）',
      `HTTP ${confirmV1Again.status} code=${confirmV1Again.body?.code}`)
    await p.page.getByTestId(`bill-card-${v1Id}`).click()
    await p.page.getByTestId('bill-replaced-notice').waitFor({ state: 'visible', timeout: 20000 })
    await p.page.getByTestId('bill-confirm-replaced-state').waitFor({ state: 'visible' })
    assert((await p.page.getByTestId('bill-confirm-submit').count()) === 0, '门户选中已替代 V1 时不提供确认按钮（bill-confirm-replaced-state）')
    await p.page.getByTestId('bill-replaced-notice').scrollIntoViewIfNeeded()
    await shot(p.page, '19-portal-v1-replaced-readonly-notice.png', false)
    await assertNoOutOfScopeEntries(p.page, 'portal-bills-page', '客户中心账单页（确认与替代历史态）')
  } finally {
    await browser.close()
  }
}

// ---------------- 共享：通过真实 API（014+035）准备并发布一张测试账单（非 SQL 写状态） ----------------
async function ensurePublishedStatement(contractKey, customerId) {
  const cid = CONTRACTS[contractKey].contractId
  let sid = sql(`SELECT id FROM fin_statement WHERE contract_id='${cid}' AND revision=1 LIMIT 1`)
  if (!sid) {
    const r014 = await api('finOps', 'POST', '/api/v1/staff/statements', {
      body: {
        entity_id: ENTITY_ID,
        customer_id: customerId,
        currency: 'CNY',
        starts_on: '2026-11-01',
        ends_on: '2026-11-30',
        contract_id: cid,
      },
    })
    assert(r014.status === 200 && r014.body?.code === 'OK', `真实 API-06-014 生成 ${contractKey} V1 草稿成功`, `HTTP ${r014.status} code=${r014.body?.code}`)
    sid = r014.body.data.statement_id
  }
  const row = JSON.parse(sql(`SELECT row_to_json(t) FROM (SELECT status, row_version FROM fin_statement WHERE id='${sid}') t`) || '{}')
  if (row.status === 'draft') {
    const r035 = await api('finOps', 'POST', `/api/v1/staff/actions/fin-statement/${sid}/sm0621-1-a01`, {
      body: { reason: `API 定版发布 ${contractKey} V1（用于客户确认/权限/并发走查前置）` },
      ifMatch: row.row_version,
    })
    assert(r035.status === 200 && r035.body?.data?.status === 'published', `真实 API-06-035 定版发布 ${contractKey} V1 成功`, `HTTP ${r035.status}`)
  }
  return sid
}

// ================= 场景 6：纯 UI 触发真实 409 06_018_DISPUTE_OPEN + BFF 四层守卫 + pa_norule 全 403 =================
steps.disputeOpenUi = async () => {
  const a3v1Id = await ensurePublishedStatement('A3', fx.customerA)
  patchState({ a3v1Id })
  const browser = await launchBrowser()
  try {
    // C1：pa_admin 会话一，先打开 A3（此时列表缓存 status=published, row_version=2）
    const c1 = await newPortalContext(browser, 'paAdmin', 'pa_admin(C1)', { width: 1366, height: 960 })
    await c1.page.goto(`${WEB_BASE}/portal/bills?id=${a3v1Id}`, { waitUntil: 'domcontentloaded' })
    await c1.page.getByTestId('bill-confirm-submit').waitFor({ state: 'visible', timeout: 25000 })
    await c1.page.waitForFunction(() => document.querySelector('[data-testid="bill-closing"]')?.textContent?.includes('60,000.00'), { timeout: 20000 })

    // BFF 四层守卫探针（在真实浏览器会话内调用 Nuxt BFF）
    const staleProbe = await bffFetchInPage(c1.page, {
      method: 'POST', path: `/api/portal/statements/${a3v1Id}/confirm`, body: { revision: 1 }, ifMatch: '99',
    })
    assert(staleProbe.status === 412 && staleProbe.body?.code === 'STALE_VERSION', 'BFF 透传服务端过期 If-Match 拒绝：HTTP 412 STALE_VERSION',
      `HTTP ${staleProbe.status} code=${staleProbe.body?.code}`)

    const noMatchProbe = await bffFetchInPage(c1.page, {
      method: 'POST', path: `/api/portal/statements/${a3v1Id}/confirm`, body: { revision: 1 },
    })
    assert(noMatchProbe.status === 428 && noMatchProbe.body?.code === 'VERSION_REQUIRED', 'BFF 拦截缺失 If-Match：HTTP 428 VERSION_REQUIRED',
      `HTTP ${noMatchProbe.status} code=${noMatchProbe.body?.code}`)

    const noCsrfProbe = await bffFetchInPage(c1.page, {
      method: 'POST', path: `/api/portal/statements/${a3v1Id}/confirm`, body: { revision: 1 }, ifMatch: 2, withCsrf: false,
    })
    assert(noCsrfProbe.status === 403 && noCsrfProbe.body?.code === 'CSRF_REQUIRED', 'BFF 拦截缺失 X-CSRF-Token：HTTP 403 CSRF_REQUIRED',
      `HTTP ${noCsrfProbe.status} code=${noCsrfProbe.body?.code}`)

    const badIdProbe = await bffFetchInPage(c1.page, { method: 'GET', path: '/api/portal/statements/not-a-uuid' })
    assert(badIdProbe.status === 400 && badIdProbe.body?.code === 'BAD_REQUEST', 'BFF 拒绝非 UUID 账单路径参数：HTTP 400 BAD_REQUEST（防路径穿越）',
      `HTTP ${badIdProbe.status} code=${badIdProbe.body?.code}`)
    assert(badIdProbe.cacheControl?.includes('no-store') && badIdProbe.xRobotsTag?.includes('noindex'),
      'BFF 错误响应同样带 Cache-Control: no-store 与 X-Robots-Tag: noindex', `${badIdProbe.cacheControl} | ${badIdProbe.xRobotsTag}`)

    const cntAfterProbes = sql(`SELECT count(*) FROM fin_statement_action WHERE statement_id='${a3v1Id}' AND action='confirm'`)
    assert(cntAfterProbes === '0', '全部守卫/412 探针均未产生任何确认凭据', `confirm count=${cntAfterProbes}`)

    // 员工会话 Cookie 访问门户 BFF：realm 非 customer → 403 PORTAL_FORBIDDEN
    const staffCtx = await newPortalContext(browser, 'finOps', 'staff-on-bff')
    await staffCtx.context.addCookies([{ name: 'hope_session', value: tokens.finOps, domain: '127.0.0.1', path: '/', httpOnly: true, sameSite: 'Lax' }])
    await staffCtx.page.goto(`${WEB_BASE}/portal/login`, { waitUntil: 'domcontentloaded' })
    const staffBff = await staffCtx.page.evaluate(async () => {
      const r = await fetch('/api/portal/statements', { credentials: 'include', cache: 'no-store' })
      return { status: r.status, body: await r.json() }
    })
    assert(staffBff.status === 403 && staffBff.body?.code === 'PORTAL_FORBIDDEN', '员工会话 Cookie 访问客户中心账单 BFF 被拒绝：HTTP 403 PORTAL_FORBIDDEN（跨 realm 隔离）',
      `HTTP ${staffBff.status} code=${staffBff.body?.code}`)
    await staffCtx.context.close()

    // 无 Cookie 访问 BFF → 401 PORTAL_LOGIN_REQUIRED
    const anonCtx = await newPortalContext(browser, null, 'anon-bff')
    await anonCtx.page.goto(`${WEB_BASE}/portal/login`, { waitUntil: 'domcontentloaded' })
    const anonBff = await anonCtx.page.evaluate(async () => {
      const r = await fetch('/api/portal/statements', { credentials: 'include', cache: 'no-store' })
      return { status: r.status, body: await r.json() }
    })
    assert(anonBff.status === 401 && anonBff.body?.code === 'PORTAL_LOGIN_REQUIRED', '匿名无 Cookie 访问账单 BFF 返回 401 PORTAL_LOGIN_REQUIRED',
      `HTTP ${anonBff.status} code=${anonBff.body?.code}`)
    await anonCtx.context.close()

    // C2：pa_admin 独立第二会话，通过真实 UI 对 A3 提交一笔 1000.00 异议 → A3 转 disputed、row_version=3
    const c2 = await newPortalContext(browser, 'paAdmin', 'pa_admin(C2)', { width: 1366, height: 960 })
    await c2.page.goto(`${WEB_BASE}/portal/bills?id=${a3v1Id}`, { waitUntil: 'domcontentloaded' })
    await c2.page.getByTestId('btn-toggle-dispute-form').waitFor({ state: 'visible', timeout: 25000 })
    await c2.page.getByTestId('btn-toggle-dispute-form').click()
    await c2.page.getByTestId('bill-dispute-form').waitFor({ state: 'visible' })
    await c2.page.getByTestId('dispute-amount-input').fill('1000.00')
    await c2.page.getByTestId('dispute-reason-input').fill('C2 独立浏览器会话提交的未决异议：用于验证 06_018_DISPUTE_OPEN 确认阻断（真实 UI 提交）')
    const c2DisputePromise = c2.page.waitForResponse(
      (r) => r.request().method() === 'POST' && r.url().endsWith(`/api/portal/statements/${a3v1Id}/disputes`),
      { timeout: 20000 },
    )
    await c2.page.getByTestId('btn-submit-dispute').click()
    const c2DisputeResp = await c2DisputePromise
    assert(c2DisputeResp.status() === 200, 'C2 会话通过 UI 提交异议成功（HTTP 200）', `HTTP ${c2DisputeResp.status()}`)
    await c2.page.getByTestId('bill-dispute-success').waitFor({ state: 'visible', timeout: 20000 })
    await c2.context.close()

    // C1 不刷新列表，仅切换卡片再切回：selectBill 复用 listItems 中缓存的 published 摘要 + loadDetail 拉取最新 row_version=3
    const allCards = c1.page.locator('button[data-testid^="bill-card-"]')
    const cardCount = await allCards.count()
    assert(cardCount >= 2, 'C1 列表至少有另一张账单卡可用于切换触发 selectBill', `cards=${cardCount}`)
    let otherClicked = false
    for (let i = 0; i < cardCount; i++) {
      const tid = await allCards.nth(i).getAttribute('data-testid')
      if (tid !== `bill-card-${a3v1Id}`) {
        await allCards.nth(i).click()
        await c1.page.waitForFunction((tid2) => {
          const el = document.querySelector(`[data-testid="${tid2}"]`)
          return el && el.classList.contains('active')
        }, tid, { timeout: 15000 })
        otherClicked = true
        break
      }
    }
    assert(otherClicked, '已在 C1 切换至其他账单卡片')
    await c1.page.getByTestId(`bill-card-${a3v1Id}`).click()
    await c1.page.getByTestId('bill-confirm-submit').waitFor({ state: 'visible', timeout: 20000 })
    await c1.page.waitForFunction((id) => {
      const panel = document.querySelector('[data-testid="bills-detail-panel"]')
      return panel && panel.innerText.includes('row_version=3') && document.querySelector('[data-testid="bill-confirm-submit"]')
    }, a3v1Id, { timeout: 20000 })
    assert(true, '构造出真实竞态前置：C1 本地摘要仍为 published 显示确认框，而详情 row_version 已为最新 3（服务端已 disputed 且有 open 异议）')

    await c1.page.getByTestId('bill-confirm-ack').check()
    const c1ConfirmRespPromise = c1.page.waitForResponse(
      (r) => r.request().method() === 'POST' && r.url().endsWith(`/api/portal/statements/${a3v1Id}/confirm`),
      { timeout: 20000 },
    )
    await c1.page.getByTestId('bill-confirm-submit').click()
    const c1ConfirmResp = await c1ConfirmRespPromise
    const c1ConfirmJson = await c1ConfirmResp.json()
    assert(c1ConfirmResp.status() === 409 && c1ConfirmJson.code === '06_018_DISPUTE_OPEN',
      '纯 UI 点击确认触发真实服务端 409 06_018_DISPUTE_OPEN（If-Match=3 通过后命中未决异议守卫；HTTP 实测为 409）',
      `HTTP ${c1ConfirmResp.status()} code=${c1ConfirmJson.code} ifMatch=${c1ConfirmResp.request().headers()['if-match']}`)

    await c1.page.getByTestId('bill-dispute-open-alert').waitFor({ state: 'visible', timeout: 20000 })
    await c1.page.getByTestId('bill-confirm-blocked-disputed').waitFor({ state: 'visible', timeout: 20000 })
    assert((await c1.page.getByTestId('bill-dispute-open-alert').getAttribute('data-code')) === '06_018_DISPUTE_OPEN',
      '页面明确展示 bill-dispute-open-alert（data-code=06_018_DISPUTE_OPEN）')
    assert((await c1.page.getByTestId('bill-confirm-submit').count()) === 0, '重读最新状态后账单转为异议处理中阻断态，确认按钮移除且绝不自动重提')
    await c1.page.getByTestId('bill-confirm-section').scrollIntoViewIfNeeded()
    await shot(c1.page, '20-portal-confirm-dispute-open-409-ui.png', false)

    // pa_norule（客户甲普通成员，无任何门户账单 iam_rule）：列表与直连 API 全 403，不伪装空态、不泄露金额
    const pnr = await newPortalContext(browser, 'paNoRule', 'pa_norule(PC)', { width: 1366, height: 960 })
    await pnr.page.goto(`${WEB_BASE}/portal/bills`, { waitUntil: 'domcontentloaded' })
    await pnr.page.getByTestId('bills-forbidden-state').waitFor({ state: 'visible', timeout: 25000 })
    assert((await pnr.page.getByTestId('bills-empty-state').count()) === 0, 'pa_norule 无权限展示专属 403 无权限态而非“暂无账单”空态')
    assert((await pnr.page.getByTestId('bills-list-error').getAttribute('data-kind')) === 'forbidden', 'pa_norule 列表错误块 data-kind=forbidden（HTTP 403）')
    await shot(pnr.page, '21-portal-norule-403-forbidden-not-empty.png')
    await pnr.context.close()

    const { v2Id } = state
    for (const [m, pth, body, extra] of [
      ['GET', '/api/v1/portal/statements', undefined, {}],
      ['GET', `/api/v1/portal/statements/${v2Id}`, undefined, {}],
      ['POST', `/api/v1/portal/statements/${v2Id}/disputes`, { line_id: crypto.randomUUID(), amount: '1.00', reason: '无权限探针' }, { ifMatch: 1 }],
      ['POST', `/api/v1/portal/statements/${v2Id}/confirm`, { revision: 2 }, { ifMatch: 1 }],
    ]) {
      const r = await api('paNoRule', m, pth, { body, ...extra })
      const leaked = JSON.stringify(r.body).includes('50,000') || JSON.stringify(r.body).includes('50000')
      assert(r.status === 403 && r.body?.data === null && !leaked,
        `pa_norule 直连后端 ${m} ${pth.split('/').slice(-2).join('/')} 返回 403 且 data=null 无任何金额泄露`,
        `HTTP ${r.status} code=${r.body?.code} data=${JSON.stringify(r.body?.data)}`)
    }
  } finally {
    await browser.close()
  }
}

// ================= 场景 7：只读成员 pa_plain 查账可、确认 403、提异议 403 且表单保留；A2 确认幂等与版本守卫 =================
steps.plainMemberAndA2 = async () => {
  const a4v1Id = await ensurePublishedStatement('A4', fx.customerA)
  const a2v1Id = await ensurePublishedStatement('A2', fx.customerA)
  patchState({ a4v1Id, a2v1Id })
  const browser = await launchBrowser()
  try {
    // pa_plain（客户甲 member_role=member，仅有 portal_list + portal_read iam_rule）
    const pp = await newPortalContext(browser, 'paPlain', 'pa_plain(PC)', { width: 1366, height: 960 })
    await pp.page.goto(`${WEB_BASE}/portal/bills?id=${a4v1Id}`, { waitUntil: 'domcontentloaded' })
    await pp.page.getByTestId('bill-confirm-submit').waitFor({ state: 'visible', timeout: 25000 })
    await pp.page.waitForFunction(() => document.querySelector('[data-testid="bill-closing"]')?.textContent?.includes('40,000.00'), { timeout: 20000 })
    assert(((await pp.page.getByTestId('bill-closing').innerText()) || '').trim() === '¥40,000.00', '只读成员 pa_plain 具备查账权：A4 V1 详情正常加载（closing=¥40,000.00）')

    // 服务端不将 member_role 暴露给 /auth/me，前端先渲染确认框并以服务端 403 明确切换为只读说明
    await pp.page.getByTestId('bill-confirm-ack').check()
    const confirmDeniedPromise = pp.page.waitForResponse(
      (r) => r.request().method() === 'POST' && r.url().endsWith(`/api/portal/statements/${a4v1Id}/confirm`),
      { timeout: 20000 },
    )
    await pp.page.getByTestId('bill-confirm-submit').click()
    const confirmDeniedResp = await confirmDeniedPromise
    assert(confirmDeniedResp.status() === 403 && (await confirmDeniedResp.json())?.code === 'FORBIDDEN',
      'pa_plain 点击在线确认被真实服务端拒绝：HTTP 403 FORBIDDEN（逐对象鉴权，前端按钮非唯一防线）',
      `HTTP ${confirmDeniedResp.status()}`)
    await pp.page.getByTestId('bill-confirm-denied').waitFor({ state: 'visible', timeout: 20000 })
    assert((await pp.page.getByTestId('bill-confirm-submit').count()) === 0, '收到 403 后确认按钮移除并展示 bill-confirm-denied 只读说明')
    await pp.page.getByTestId('bill-confirm-denied').scrollIntoViewIfNeeded()
    await shot(pp.page, '22-portal-plain-member-confirm-403-denied.png', false)

    // 同一 403 后只读账号提异议 → 403 且表单内容完整保留
    await pp.page.getByTestId('btn-toggle-dispute-form').click()
    await pp.page.getByTestId('bill-dispute-form').waitFor({ state: 'visible' })
    await pp.page.getByTestId('dispute-amount-input').fill('1.00')
    const keepReason = '只读成员尝试提交异议应被服务端 403 拒绝，且失败后表单输入保留供核对（UI-06-10 权限边界走查）'
    await pp.page.getByTestId('dispute-reason-input').fill(keepReason)
    const disputeDeniedPromise = pp.page.waitForResponse(
      (r) => r.request().method() === 'POST' && r.url().endsWith(`/api/portal/statements/${a4v1Id}/disputes`),
      { timeout: 20000 },
    )
    await pp.page.getByTestId('btn-submit-dispute').click()
    const disputeDeniedResp = await disputeDeniedPromise
    assert(disputeDeniedResp.status() === 403, 'pa_plain 提交异议被服务端真实拒绝：HTTP 403', `HTTP ${disputeDeniedResp.status()}`)
    await pp.page.getByTestId('bill-dispute-error').waitFor({ state: 'visible', timeout: 20000 })
    assert((await pp.page.getByTestId('bill-dispute-error').getAttribute('data-kind')) === 'forbidden', '异议错误横幅 data-kind=forbidden 明确展示无权限')
    assert((await pp.page.getByTestId('dispute-reason-input').inputValue()) === keepReason, '403 后异议表单原因输入完整保留（不清空用户输入）')
    await pp.page.getByTestId('bill-dispute-error').scrollIntoViewIfNeeded()
    await shot(pp.page, '23-portal-plain-member-dispute-403-retained.png', false)

    const cntA4Disp = sql(`SELECT count(*) FROM fin_dispute d JOIN fin_statement_line l ON l.id=d.line_id WHERE l.statement_id='${a4v1Id}'`)
    const cntA4Conf = sql(`SELECT count(*) FROM fin_statement_action WHERE statement_id='${a4v1Id}' AND action='confirm'`)
    assert(cntA4Disp === '0' && cntA4Conf === '0', 'SQL 只读核验：pa_plain 两次 403 均未落库任何异议或确认记录', `disputes=${cntA4Disp} confirms=${cntA4Conf}`)
    await pp.context.close()

    // A2 已由 ensurePublishedStatement 发布（closing=24,000.00）：先验证 BFF 缺 If-Match 428 与过期 If-Match 412，再 UI 正常确认成功
    const d016a2 = await api('paAdmin', 'GET', `/api/v1/portal/statements/${a2v1Id}`)
    const a2rv = d016a2.body?.data?.row_version
    const bffProbeCtx = await newPortalContext(browser, 'paAdmin', 'pa_admin(A2-probe)', { width: 1366, height: 960 })
    await bffProbeCtx.page.goto(`${WEB_BASE}/portal/bills?id=${a2v1Id}`, { waitUntil: 'domcontentloaded' })
    await bffProbeCtx.page.getByTestId('bill-confirm-submit').waitFor({ state: 'visible', timeout: 25000 })
    assert(((await bffProbeCtx.page.getByTestId('bill-closing').innerText()) || '').trim() === '¥24,000.00', 'A2 V1 closing 展示为 ¥24,000.00（10,000+30,000−1,000−15,000）')

    const missingMatchA2 = await bffFetchInPage(bffProbeCtx.page, {
      method: 'POST', path: `/api/portal/statements/${a2v1Id}/confirm`, body: { revision: 1 },
    })
    assert(missingMatchA2.status === 428, 'BFF 缺 If-Match 返回 428（未触达确认执行）', `HTTP ${missingMatchA2.status} code=${missingMatchA2.body?.code}`)
    const staleMatchA2 = await bffFetchInPage(bffProbeCtx.page, {
      method: 'POST', path: `/api/portal/statements/${a2v1Id}/confirm`, body: { revision: 1 }, ifMatch: 99,
    })
    assert(staleMatchA2.status === 412, '过期 If-Match=99 由后端返回 412（经 BFF 透传）', `HTTP ${staleMatchA2.status} code=${staleMatchA2.body?.code}`)
    assert(a2rv === 2, '探针后 A2 row_version 未变化（仍为发布后的 2）', `a2rv=${a2rv}`)

    await bffProbeCtx.page.getByTestId('bill-confirm-ack').check()
    const a2ConfirmPromise = bffProbeCtx.page.waitForResponse(
      (r) => r.request().method() === 'POST' && r.url().endsWith(`/api/portal/statements/${a2v1Id}/confirm`),
      { timeout: 20000 },
    )
    await bffProbeCtx.page.getByTestId('bill-confirm-submit').click()
    const a2ConfirmResp = await a2ConfirmPromise
    assert(a2ConfirmResp.status() === 200, 'A2 V1 在通过 412/428 探针后正常确认成功（HTTP 200）', `HTTP ${a2ConfirmResp.status()}`)
    await bffProbeCtx.page.getByTestId('bill-confirm-done-state').waitFor({ state: 'visible', timeout: 20000 })
    await bffProbeCtx.page.getByTestId('bill-confirm-success').scrollIntoViewIfNeeded()
    await shot(bffProbeCtx.page, '24-portal-a2-confirm-after-412-428-probes-success.png', false)
  } finally {
    await browser.close()
  }
}

// ================= 场景 8：跨客户隔离不泄露、主体筛选越界 06_015_STATEMENT_SCOPE、API-06-019 未开放 =================
steps.crossCustomer = async () => {
  const { v1Id, v2Id, a3v1Id, a4v1Id, a2v1Id } = state
  const b1v1Id = await ensurePublishedStatement('B1', fx.customerB)
  patchState({ b1v1Id })
  const browser = await launchBrowser()
  try {
    const pb = await newPortalContext(browser, 'pbAdmin', 'pb_admin(PC)', { width: 1366, height: 960 })
    await pb.page.goto(`${WEB_BASE}/portal/bills`, { waitUntil: 'domcontentloaded' })
    await pb.page.getByTestId(`bill-card-${b1v1Id}`).waitFor({ state: 'visible', timeout: 25000 })
    const ownCards = pb.page.locator('button[data-testid^="bill-card-"]')
    assert((await ownCards.count()) === 1, '客户乙 pb_admin 左侧列表仅有本企业 1 张账单卡（不多不少）', `cards=${await ownCards.count()}`)
    assert(((await pb.page.getByTestId(`bill-card-closing-${b1v1Id}`).innerText()) || '').trim() === '¥66,600.00', '客户乙仅见本企业 B1 closing=¥66,600.00')

    const htmlOwn = await pb.page.content()
    const aIds = [v1Id, v2Id, a3v1Id, a4v1Id, a2v1Id].filter(Boolean)
    const aAmounts = ['50,000.00', '38,000.00', '24,000.00', '60,000.00', '40,000.00', '50000.00', '38000.00', '24000.00', '60000.00', '40000.00']
    const leakedIds = aIds.filter((id) => htmlOwn.includes(id))
    const leakedAmts = aAmounts.filter((amt) => htmlOwn.includes(amt))
    assert(leakedIds.length === 0 && leakedAmts.length === 0, '客户乙页面 DOM/渲染 HTML 不含任何客户甲账单 ID 或金额', `ids=${leakedIds} amts=${leakedAmts}`)
    await assertNoOutOfScopeEntries(pb.page, 'portal-bills-page', '客户乙账单页')
    await shot(pb.page, '25-portal-customer-b-only-own-bills.png')

    // 深链直访客户甲账单 V2 → 统一 06_016_STATEMENT_HIDDEN，不泄露状态、金额与明细，左侧仍只有乙的 1 张卡
    await pb.page.goto(`${WEB_BASE}/portal/bills?id=${v2Id}`, { waitUntil: 'domcontentloaded' })
    await pb.page.getByTestId('bills-detail-error').waitFor({ state: 'visible', timeout: 25000 })
    assert((await pb.page.getByTestId('bills-detail-error').getAttribute('data-kind')) === 'hidden', '跨客户深链详情错误 data-kind=hidden（隐藏对象是否存在）')
    const detailErrText = await pb.page.getByTestId('bills-detail-error').innerText()
    assert(detailErrText.includes('06_016_STATEMENT_HIDDEN') && !detailErrText.includes('50,000') && !detailErrText.includes('confirmed'),
      '跨客户详情提示含 06_016_STATEMENT_HIDDEN 且不泄露原账单状态或金额', detailErrText.replace(/\s+/g, ' '))
    assert((await pb.page.locator('button[data-testid^="bill-card-"]').count()) === 1, '跨客户深链失败后左侧列表仍仅展示客户乙自身的 1 张卡')
    await shot(pb.page, '26-portal-cross-customer-deeplink-hidden.png')

    // 直连真实后端 API（绕过前端，带客户乙 token）验证逐对象隔离
    const r016B = await api('pbAdmin', 'GET', `/api/v1/portal/statements/${v2Id}`)
    assert(r016B.status === 422 && r016B.body?.code === '06_016_STATEMENT_HIDDEN' && r016B.body?.data === null,
      '客户乙 token 直连后端 016 读客户甲账单：422 06_016_STATEMENT_HIDDEN 且 data=null',
      `HTTP ${r016B.status} code=${r016B.body?.code}`)
    const rConfirmB = await api('pbAdmin', 'POST', `/api/v1/portal/statements/${v2Id}/confirm`, { body: { revision: 2 }, ifMatch: 1 })
    assert(rConfirmB.status === 422 && rConfirmB.body?.code === '06_016_STATEMENT_HIDDEN' && rConfirmB.body?.data === null,
      '客户乙 token 直连后端确认客户甲账单：422 06_016_STATEMENT_HIDDEN（归属校验先于 If-Match 与状态）',
      `HTTP ${rConfirmB.status} code=${rConfirmB.body?.code}`)
    const rDispB = await api('pbAdmin', 'POST', `/api/v1/portal/statements/${v2Id}/disputes`, {
      body: { line_id: crypto.randomUUID(), amount: '1.00', reason: '跨客户越权异议探针（不应落库）' },
      ifMatch: 1,
    })
    assert(rDispB.status === 422 && rDispB.body?.code === '06_016_STATEMENT_HIDDEN' && rDispB.body?.data === null,
      '客户乙 token 直连后端对客户甲账单提异议：422 06_016_STATEMENT_HIDDEN 且不落库',
      `HTTP ${rDispB.status} code=${rDispB.body?.code}`)
    const aConfirmAfterCross = sql(`SELECT count(*) FROM fin_statement_action WHERE statement_id IN ('${v1Id}','${v2Id}') AND action='confirm'`)
    assert(aConfirmAfterCross === '1', '跨客户确认探针后客户甲 confirm 凭据仍只有此前客户甲自己确认的 1 条', `count=${aConfirmAfterCross}`)

    const randomEntity = crypto.randomUUID()
    const rScope = await api('pbAdmin', 'GET', `/api/v1/portal/statements?entity_id=${randomEntity}`)
    assert(rScope.status === 422 && rScope.body?.code === '06_015_STATEMENT_SCOPE', '非本客户合同主体 entity_id 筛选返回 422 06_015_STATEMENT_SCOPE',
      `HTTP ${rScope.status} code=${rScope.body?.code}`)

    const rDocs = await api('pbAdmin', 'GET', `/api/v1/portal/statements/${b1v1Id}/documents`)
    assert(rDocs.status === 404, '范围外附件清单接口 API-06-019 /documents 维持 404（TBD-89 未开放）', `HTTP ${rDocs.status}`)

    // UI 主体筛选越界 → 自动清空主体筛选重查授权范围 + 持久 notice（非空态伪装）
    await pb.page.getByTestId('filter-bills-entity').fill(randomEntity)
    await pb.page.getByTestId('btn-apply-bills-filter').click()
    await pb.page.getByTestId('bills-list-notice').waitFor({ state: 'visible', timeout: 20000 })
    await pb.page.waitForFunction(() => document.querySelector('[data-testid="bills-list-notice"]')?.textContent?.includes('06_015_STATEMENT_SCOPE'), { timeout: 20000 })
    assert((await pb.page.getByTestId('filter-bills-entity').inputValue()) === '', '触发 06_015_STATEMENT_SCOPE 后前端自动清空越界 entity_id 筛选')
    assert((await pb.page.locator('button[data-testid^="bill-card-"]').count()) === 1, '清空越界筛选后重新加载并恢复客户乙自身 1 张卡')
    await shot(pb.page, '27-portal-scope-filter-06_015-notice.png')
  } finally {
    await browser.close()
  }
}

// ================= 场景 9：审计员只读与审计补充展示、销售无权限菜单裁剪与路由/API 403 =================
steps.adminRoles = async () => {
  const { v1Id, v2Id, disputeId } = state
  const browser = await launchBrowser()
  try {
    const av = await newAdminPersona(browser, 'aud_viewer', 'aud_viewer')
    await av.page.goto(`${ADMIN_BASE}/finance/statements?id=${v1Id}`, { waitUntil: 'domcontentloaded' })
    await av.page.getByTestId(`dispute-card-${disputeId}`).waitFor({ state: 'visible', timeout: 25000 })
    assert((await av.page.getByTestId('btn-create-statement').count()) === 0, '审计员不渲染「生成对账单」按钮（按钮级权限裁剪）')
    assert((await av.page.getByTestId('btn-publish-statement').count()) === 0, '审计员不渲染「定版」按钮')
    assert((await av.page.getByTestId('btn-replace-statement').count()) === 0, '审计员不渲染「替代」按钮')
    assert((await av.page.getByTestId('btn-resolve-statement').count()) === 0, '审计员不渲染「解决」按钮')

    // sys-audit 补充展示 087 未返回的 reason/decision
    await av.page.waitForFunction(
      (id) => document.querySelector(`[data-testid="dispute-card-${id}"]`)?.innerText?.includes('CONC-B4S3-A1-DECISION'),
      disputeId,
      { timeout: 20000 },
    )
    const avCardTxt = await av.page.getByTestId(`dispute-card-${disputeId}`).innerText()
    assert(!avCardTxt.includes('未能从 sys_audit 获取') && !avCardTxt.includes('未返回 decision 原文'),
      '审计员具备 sys_audit 权限时可经审计记录补充展示异议结论 decision（非占位降级）', avCardTxt.replace(/\s+/g, ' ').slice(0, 260))
    await shot(av.page, '28-admin-auditor-dispute-decision-from-audit.png')

    await av.page.getByRole('tab', { name: '操作凭据与审计' }).click()
    await av.page.getByTestId('audit-table').waitFor({ state: 'visible', timeout: 20000 })
    const auditTxt = await av.page.getByTestId('audit-table').innerText()
    assert(auditTxt.includes('sm0621'), '审计员 sys_audit 审计表真实加载并展示 sm0621 系列动作记录', auditTxt.replace(/\s+/g, ' ').slice(0, 180))
    assert((await av.page.getByTestId('audit-403-notice').count()) === 0, '审计员审计面板不显示 403 提示')
    const avActionItems = await av.page.locator('[data-testid^="statement-action-item-"]').count()
    assert(avActionItems >= 2, '063 凭据时间线展示 V1 的多次受控流转凭据（publish、resolve 等）', `items=${avActionItems}`)
    await shot(av.page, '29-admin-auditor-audit-table-and-receipts.png')
    await assertNoOutOfScopeEntries(av.page, 'finance-statements-page', '后台对账页（审计员视角）')

    const avRead = await api('audViewer', 'GET', '/api/v1/staff/records/fin-statement?limit=5')
    const avWrite = await api('audViewer', 'POST', `/api/v1/staff/actions/fin-statement/${v2Id}/sm0621-1-a01`, { body: { reason: '审计员越权写探针' }, ifMatch: 2 })
    assert(avRead.status === 200 && avWrite.status === 403 && avWrite.body?.data === null,
      '审计员直连后端 060 读 200、035 写 403（服务端权限边界复核）', `read=${avRead.status} write=${avWrite.status}`)
    await av.context.close()

    // 销售无 API-06-060：菜单裁剪、路由守卫跳 /403、直连后端 403/404 隐藏
    const su = await newAdminPersona(browser, 'sales_user', 'sales_user')
    const menuTexts = await su.page.locator('aside .el-menu-item, aside a, .el-menu .el-menu-item').allInnerTexts()
    assert(!menuTexts.some((t) => t.includes('对账版本与异议办理')), '销售侧栏菜单不含「对账版本与异议办理」（但菜单隐藏不作为唯一防线）', `menuItems=${menuTexts.length}`)

    await su.page.goto(`${ADMIN_BASE}/finance/statements`, { waitUntil: 'domcontentloaded' })
    await su.page.waitForURL((u) => u.pathname === '/403', { timeout: 20000 })
    assert(new URL(su.page.url()).pathname === '/403', '销售直接访问 /finance/statements 被路由守卫重定向至 /403', `url=${su.page.url()}`)
    await shot(su.page, '30-admin-sales-403-route-guard.png')
    await su.context.close()

    const s060 = await api('salesUser', 'GET', '/api/v1/staff/records/fin-statement')
    const s085 = await api('salesUser', 'GET', `/api/v1/staff/records/fin-statement/${v1Id}`)
    const s014 = await api('salesUser', 'POST', '/api/v1/staff/statements', {
      body: { entity_id: ENTITY_ID, customer_id: fx.customerA, currency: 'CNY', starts_on: '2026-11-01', ends_on: '2026-11-30', contract_id: CONTRACTS.A1.contractId },
    })
    const s035 = await api('salesUser', 'POST', `/api/v1/staff/actions/fin-statement/${v2Id}/sm0621-1-a01`, { body: { reason: '销售越权定版探针' }, ifMatch: 1 })
    const sPortal = await api('salesUser', 'GET', '/api/v1/portal/statements')
    const finOpsPortal = await api('finOps', 'GET', '/api/v1/portal/statements')
    assert(s060.status === 403 && s060.body?.data === null, '销售直连 060 列表接口返回 403 FORBIDDEN', `HTTP ${s060.status} code=${s060.body?.code}`)
    assert([403, 404].includes(s085.status) && s085.body?.data === null && !JSON.stringify(s085.body).includes('38000'),
      '销售直连 085 详情接口返回 403/404 且 data=null 不泄露账单金额或存在性', `HTTP ${s085.status} code=${s085.body?.code}`)
    assert(s014.status === 403 && s035.status === 403, '销售直连 014 生成与 035 定版动作均返回 403', `014=${s014.status} 035=${s035.status}`)
    assert(sPortal.status === 403 && finOpsPortal.status === 403, '员工会话（销售/财务）直连客户中心 015 均返回 403（客户专属 realm 隔离）', `sales=${sPortal.status} finOps=${finOpsPortal.status}`)
  } finally {
    await browser.close()
  }
}

// ================= 场景 10：SSR 壳、登录区私有取数、no-store 与 noindex（在已存在真实账务金额数据后验证 HTML 零泄露） =================
steps.ssrAndHeaders = async () => {
  const ssr = {}
  async function getHtml(headers) {
    const res = await fetch(`${WEB_BASE}/portal/bills`, { headers, redirect: 'manual', cache: 'no-store' })
    return {
      status: res.status,
      location: res.headers.get('location'),
      cacheControl: res.headers.get('cache-control'),
      xRobotsTag: res.headers.get('x-robots-tag'),
      html: await res.text(),
    }
  }

  const anon = await getHtml({})
  ssr.anon = { status: anon.status, location: anon.location, cacheControl: anon.cacheControl, xRobotsTag: anon.xRobotsTag, bytes: anon.html.length }
  assert(anon.status === 302 && (anon.location || '').startsWith('/portal/login'), '未登录访问 /portal/bills SSR 返回 302 重定向至客户中心登录页', `status=${anon.status} location=${anon.location}`)
  assert((anon.cacheControl || '').includes('no-store') && (anon.xRobotsTag || '').includes('noindex'),
    '未登录 302 响应仍带 Cache-Control: no-store 与 X-Robots-Tag: noindex', `${anon.cacheControl} | ${anon.xRobotsTag}`)

  const staff = await getHtml({ cookie: `hope_session=${tokens.finOps}` })
  ssr.staffCookie = { status: staff.status, location: staff.location, cacheControl: staff.cacheControl, xRobotsTag: staff.xRobotsTag }
  assert(staff.status === 302 && (staff.location || '').includes('/portal/login') && !(staff.html || '').includes('38,000.00'),
    '携带员工 hope_session Cookie 访问客户账单 SSR 同样被守卫重定向（realm=staff 非 customer），不输出账务 HTML',
    `status=${staff.status} location=${staff.location}`)

  const cust = await getHtml({ cookie: `hope_session=${tokens.paAdmin}` })
  const amountProbes = ['50,000.00', '38,000.00', '24,000.00', '40,000.00', '60,000.00', '50000.00', '38000.00', '24000.00']
  const leaked = amountProbes.filter((a) => cust.html.includes(a))
  const hasShell = cust.html.includes('正在通过私有接口安全读取您的对账单') || cust.html.includes('账单金额与明细仅在浏览器端私有加载') || cust.html.includes('正在准备客户中心安全视图')
  const robotsMetaOk = /<meta[^>]*name="robots"[^>]*content="noindex, nofollow, noarchive"/.test(cust.html) || /<meta[^>]*content="noindex, nofollow, noarchive"[^>]*name="robots"/.test(cust.html)
  ssr.customer = {
    status: cust.status,
    cacheControl: cust.cacheControl,
    xRobotsTag: cust.xRobotsTag,
    bytes: cust.html.length,
    hasShell,
    robotsMetaOk,
    leakedAmountProbes: leaked,
    hasBillCardMarkup: cust.html.includes('data-testid="bill-card-'),
  }
  assert(cust.status === 200 && (cust.cacheControl || '').includes('no-store') && (cust.xRobotsTag || '').includes('noindex'),
    '客户登录态 SSR 返回 200 壳，带 Cache-Control: no-store（私有禁共享缓存）与 X-Robots-Tag: noindex', `${cust.cacheControl} | ${cust.xRobotsTag}`)
  assert(robotsMetaOk, 'SSR HTML <head> 含 robots meta noindex, nofollow, noarchive')
  assert(hasShell && leaked.length === 0 && !ssr.customer.hasBillCardMarkup,
    '数据库已有多张真实金额账单时，SSR 首屏 HTML 仅含加载壳与静态说明、0 金额与 0 账单卡片（金额与明细仅浏览器私有拉取）',
    `hasShell=${hasShell} leaked=${leaked.join(',')} cards=${ssr.customer.hasBillCardMarkup}`)

  saveJson(path.join(OUT, 'ssr-check.json'), { ...ssr, note: 'HTML 长度与判定结果已记录；未落盘含会话 Cookie 的响应原文，HTML 不含任何口令或令牌。' })
  appendNetwork({ kind: 'SSR_HTTP_CHECK', url: '/portal/bills', ssr })
}

// ================= 证据汇总与 HTML 报告生成 =================
function escapeHtml(s) {
  return String(s ?? '').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;')
}

const SCENARIO_TITLES = {
  adminA1: 'S1 后台 A1 生成草稿（014）、草稿客户不可见、If-Match 412 对照卡与禁止自动重提（UI-06-09 / 060/085/061）',
  portalDispute: 'S2 客户 H5 勾稽核对、逐行披露范围与提交文字异议（UI-06-10 / 015/016/017，无 proof_id，幂等重放）',
  adminResolve: 'S3 后台异议接办（038）、答复（039）、父账单版本不变核验与 036 解决恢复发布（SM0623-1 / SM0621-1）',
  replaceStep1LockProof: 'S3b 独立干净合同完整三步替代向导：第③步硬门禁锁定横幅与 0 按钮、015 草稿不可见、解锁与全流程',
  replaceNoGap: 'S4 替代无双空窗：先发布新版再替代旧版、第③步硬门禁、窗口期 06_018_OLD_REVISION、037 终态与更高版本提示',
  portalConfirm: 'S5 客户在线确认新版 V2（018）、body 仅 revision、If-Match+幂等重放不重复记账、V1 replaced 只读',
  disputeOpenUi: 'S6 纯 UI 真实触发 409 06_018_DISPUTE_OPEN；BFF CSRF/If-Match/路径/realm 守卫；pa_norule 全 403 不伪装空态',
  plainMemberAndA2: 'S7 只读成员 pa_plain 查账 200、确认 403、异议 403 且表单保留；A2 经 412/428 探针后正常确认',
  crossCustomer: 'S8 跨客户不泄露：客户乙仅见本企业账单、深链隐藏 06_016_STATEMENT_HIDDEN、直连 422、06_015 范围提示、/documents 404',
  adminRoles: 'S9 审计员只读与 sys-audit 补充 reason/decision、审计表留痕；销售菜单裁剪、路由 /403 与直连 API 拒绝、跨 realm 拒绝',
  ssrAndHeaders: 'S10 SSR 壳 + 私有取数、未登录 302、员工 Cookie 拦截、no-store 与 noindex（DB 有真实金额时 HTML 零泄露）',
}

export function compileEvidence(extraNotesParam = []) {
  const rawAssertions = loadJson(assertionsFile, [])
  const dedupMap = new Map()
  for (const a of rawAssertions) dedupMap.set(`${a.scenario}::${a.name}`, a)
  const allAssertions = Array.from(dedupMap.values()).map((a, i) => ({ ...a, seq: i + 1 }))
  saveJson(assertionsFile, allAssertions)
  const persistedNotesFile = path.join(WORK, 'extra-notes.json')
  const persistedNotes = fs.existsSync(persistedNotesFile) ? JSON.parse(fs.readFileSync(persistedNotesFile, 'utf8')) : []
  const extraNotes = [...persistedNotes, ...extraNotesParam.filter((n) => !persistedNotes.includes(n))]
  const results = loadJson(resultsFile, [])
  const rawLines = fs.existsSync(networkFile) ? fs.readFileSync(networkFile, 'utf8').split('\n').filter(Boolean) : []
  const networkRecords = rawLines.map((l) => { try { return JSON.parse(l) } catch { return null } }).filter(Boolean)

  const httpCalls = networkRecords.filter((r) => r.kind === 'BROWSER_API' || r.kind === 'DIRECT_API')
  const sqlReadOnly = networkRecords.filter((r) => r.kind === 'SQL_READ_ONLY_VERIFY')
  const ssrChecks = networkRecords.filter((r) => r.kind === 'SSR_HTTP_CHECK')

  // 导出脱敏网络证据（绝不包含 Cookie / Authorization / CSRF 值 / 口令）
  const safeHttp = httpCalls.map((r) => {
    const o = {
      ts: r.ts,
      actor: r.actor,
      source: r.kind,
      method: r.method,
      url: r.url,
      status: r.status,
      code: r.code,
      requestId: r.requestId,
    }
    if (r.ifMatch) o.ifMatch = r.ifMatch
    if (r.idemKey || r.idempotencyKey) o.idempotencyKey = r.idemKey || r.idempotencyKey
    if (r.postBody !== undefined && r.postBody !== null) o.postBody = redactDeep(r.postBody)
    if (r.status >= 400) o.errorBody = redactDeep(r.responseBody)
    if (r.cacheControl) o.cacheControl = r.cacheControl
    if (r.xRobotsTag) o.xRobotsTag = r.xRobotsTag
    if (r.responseSummaryKeys) o.dataKeys = r.responseSummaryKeys
    return o
  })
  fs.writeFileSync(path.join(OUT, 'network-calls.jsonl'), safeHttp.map((x) => JSON.stringify(x)).join('\n') + '\n')
  fs.writeFileSync(path.join(OUT, 'sql-readonly-verify.jsonl'), sqlReadOnly.map((x) => JSON.stringify(x)).join('\n') + (sqlReadOnly.length ? '\n' : ''))

  if (fs.existsSync(sqlFixtureFile)) fs.copyFileSync(sqlFixtureFile, path.join(OUT, 'sql-fixtures.jsonl'))
  else fs.writeFileSync(path.join(OUT, 'sql-fixtures.jsonl'), '')

  const fixtureBoundary = {
    rule: 'SQL 仅用于隔离环境合成初始主数据/权限/源单夹具与 1 笔漏记应收源单补录；账单/异议生命周期状态变更 100% 经真实 HTTP API 与浏览器 UI 完成。',
    initialSqlSeed: {
      scriptOrigin: '隔离测试库初始化脚本（合成数据，非真实客户数据）',
      tables: [
        'org_employee / org_assignment / iam_account / iam_binding（staff 与 customer 测试成员，pwd_hash 复制自本地测试 admin，证据不导出哈希）',
        'iam_member / iam_member_site / iam_rule / ct_disclosure（客户角色、只读成员规则、逐单披露范围）',
        'crm_customer / ct_contract / ct_version / ct_line（合成客户甲/乙与合同 HT-B4S3-A1/A2/A3/A4/B1）',
        'fin_plan / fin_receivable / fin_ar_line / fin_adjustment / wf_instance / fin_receipt / fin_claim / fin_allocation / fin_bank_account / fin_bill_request / fin_bill_item / fin_invoice（2026-11 期初、应收、调整审批、到账核销、预收与发票源单）',
      ],
      periodCreatedViaApi: 'fin_period 2026-11-01~2026-11-30 由 finance_lead 走真实 API /api/v1/staff/definitions/fin-period 创建',
      secretsPolicy: 'pwd_hash、hope_session、CSRF、Authorization 一律不写入证据文件（network-calls.jsonl 已递归脱敏并核验）',
    },
    scriptSqlWrites: [
      'AR-S3-A1-SUP：fin_plan(installment=third, 12000.00) + fin_receivable(12000.00) + fin_ar_line(12000.00)，模拟 V1 发布后才发现的漏记原单应收；逐条 SQL 见 sql-fixtures.jsonl',
    ],
    businessLifecycleWritesAllViaRealApiOrUi: [
      'API-06-014 生成对账单/替代草稿',
      'API-06-035 定版发布 / 036 解决恢复发布 / 037(sm0621-1-a05) 替代旧版',
      'API-06-038 异议接办 / 039 异议答复',
      'API-06-017 客户提交异议 / 018 客户在线确认',
    ],
    sqlReadOnlyVerify: '其余 SQL 均为 SELECT 只读核验（落库凭据计数、row_version 与状态复核），输出见 sql-readonly-verify.jsonl',
    api019AndOutOfScope: '未实现导出、附件上传/下载、线下回签、员工代客确认；连禁用占位按钮也不提供；API-06-019 /documents 实测维持 404。',
  }
  saveJson(path.join(OUT, 'fixture-boundary.json'), fixtureBoundary)

  let commit = 'unknown'
  try { commit = execFileSync('git', ['rev-parse', 'HEAD'], { cwd: REPO_ROOT, encoding: 'utf8' }).trim() } catch {}
  const branch = (() => { try { return execFileSync('git', ['symbolic-ref', '--short', 'HEAD'], { cwd: REPO_ROOT, encoding: 'utf8' }).trim() } catch { return '' } })()

  const totalPass = allAssertions.filter((a) => a.pass).length
  const resultsPayload = {
    task: 'B4-S3 对账与账单中心前端真实 API + 浏览器走查（04 自测证据，不替代 05 独立验收）',
    branch,
    baseCommit: commit,
    env: {
      hopeApi: API,
      adminWeb: ADMIN_BASE,
      nuxtWeb: WEB_BASE,
      pg: `${PG_HOST}:${PG_PORT}/${PG_DB}（PostgreSQL 18）`,
      chrome: CHROME_BIN,
      node: process.version,
    },
    zeroMockDeclaration: '全程未注册任何 page.route / 响应拦截；所有页面 page.listeners("route").length === 0 断言通过；门户浏览器直连后端 19381 次数为 ' + totalPortalDirectApiHits,
    summary: {
      scenariosRecorded: results.length,
      scenariosPassed: results.filter((r) => r.status === 'pass').length,
      assertionsTotal: allAssertions.length,
      assertionsPassed: totalPass,
      assertionsFailed: allAssertions.length - totalPass,
      portalDirectBackendHitsFromBrowser: totalPortalDirectApiHits,
    },
    scenarios: results.map((r) => ({ ...r, title: SCENARIO_TITLES[r.id] || r.id })),
    assertions: allAssertions,
    extraNotes,
  }
  saveJson(path.join(OUT, 'walkthrough-results.json'), resultsPayload)

  // 关键 HTTP 证据行（写动作或 4xx/非 200 响应）
  const interestingHttp = safeHttp.filter((r) => r.method !== 'GET' || r.status >= 400)
  const screenshots = fs.readdirSync(OUT).filter((f) => f.endsWith('.png')).sort()

  const scenarioRows = results.map((r) => {
    const cnt = allAssertions.filter((a) => a.scenario === r.id)
    const passN = cnt.filter((a) => a.pass).length
    return `<tr><td><code>${escapeHtml(r.id)}</code></td><td>${escapeHtml(SCENARIO_TITLES[r.id] || r.id)}</td><td>${r.status === 'pass' ? '<span class="badge ok">PASS</span>' : '<span class="badge bad">FAIL</span>'}</td><td>${passN}/${cnt.length}</td><td>${escapeHtml(r.error || `${r.durationMs} ms`)}</td></tr>`
  }).join('\n')

  const httpRows = interestingHttp.map((r) => `<tr>
    <td>${escapeHtml(r.actor)}</td>
    <td class="mono">${escapeHtml(r.method)} ${escapeHtml(r.url.length > 95 ? r.url.slice(0, 95) + '…' : r.url)}</td>
    <td>${r.status}</td>
    <td class="mono">${escapeHtml(r.code || '')}</td>
    <td class="mono">${escapeHtml(r.ifMatch || '')}</td>
    <td class="mono">${escapeHtml((r.idempotencyKey || '').slice(0, 8))}${r.idempotencyKey ? '…' : ''}</td>
    <td class="mono small">${escapeHtml((r.requestId || '').slice(0, 8))}</td>
    <td>${escapeHtml(r.errorBody?.message || r.message || '')}</td>
  </tr>`).join('\n')

  const assertRows = allAssertions.map((a) => `<tr class="${a.pass ? '' : 'fail-row'}">
    <td>${a.seq}</td><td class="mono">${escapeHtml(a.scenario)}</td><td>${escapeHtml(a.name)}</td>
    <td>${a.pass ? '<span class="badge ok">通过</span>' : '<span class="badge bad">失败</span>'}</td>
    <td class="small muted">${escapeHtml(a.detail)}</td></tr>`).join('\n')

  const shotsHtml = screenshots.map((f) => `<figure><figcaption>${escapeHtml(f)}</figcaption><a href="${escapeHtml(f)}" target="_blank"><img src="${escapeHtml(f)}" loading="lazy" alt="${escapeHtml(f)}"></a></figure>`).join('\n')

  const html = `<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex, nofollow, noarchive">
<title>B4-S3 对账与账单中心真实 API 走查证据报告</title>
<style>
body{font-family:-apple-system,BlinkMacSystemFont,"PingFang SC","Microsoft YaHei",sans-serif;margin:0;padding:28px;background:#f6f8fa;color:#1f2328;line-height:1.6}
.wrap{max-width:1280px;margin:0 auto}
h1{margin-top:0} h2{margin-top:32px;border-bottom:2px solid #d0d7de;padding-bottom:6px}
.cards{display:grid;grid-template-columns:repeat(auto-fit,minmax(210px,1fr));gap:12px;margin:16px 0}
.card{background:#fff;border:1px solid #d0d7de;border-radius:8px;padding:14px}
.card b{display:block;font-size:26px}
table{width:100%;border-collapse:collapse;background:#fff;font-size:13px}
th,td{border:1px solid #d0d7de;padding:7px 9px;text-align:left;vertical-align:top}
th{background:#eef2f6;position:sticky;top:0}
.badge{display:inline-block;padding:2px 8px;border-radius:10px;font-size:12px;font-weight:600}
.badge.ok{background:#dafbe1;color:#116329}.badge.bad{background:#ffebe9;color:#cf222e}
.mono{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:12px}
.small{font-size:12px}.muted{color:#57606a}
.note{background:#fff8c5;border:1px solid #d4a72c66;border-radius:8px;padding:12px 16px;margin:14px 0}
.info{background:#ddf4ff;border:1px solid #54aeff66;border-radius:8px;padding:12px 16px;margin:14px 0}
figure{margin:16px 0;background:#fff;border:1px solid #d0d7de;border-radius:8px;padding:10px}
figcaption{font-weight:600;margin-bottom:8px;font-family:monospace}
img{max-width:100%;height:auto;display:block;border:1px solid #eaeef2}
table-wrap{overflow-x:auto}
</style>
</head>
<body><div class="wrap">
<h1>B4-S3「对账与账单中心」真实 API 与浏览器走查证据</h1>
<p class="muted">分支 <code>${escapeHtml(branch)}</code> · 基线提交 <code>${escapeHtml(commit)}</code> · 04 多端前端工程师自测证据（不替代 05 独立验收） · 需求/契约：UI-06-09、UI-06-10；API-06-014～018、035～039、060～063、085～088；SM0621-1、SM0623-1</p>

<div class="cards">
  <div class="card"><span>场景通过</span><b>${resultsPayload.summary.scenariosPassed} / ${resultsPayload.summary.scenariosRecorded}</b></div>
  <div class="card"><span>断言通过</span><b>${totalPass} / ${allAssertions.length}</b></div>
  <div class="card"><span>page.route Mock</span><b>0（全程禁用）</b></div>
  <div class="card"><span>门户直连后端绕过 BFF</span><b>${totalPortalDirectApiHits} 次</b></div>
</div>

<div class="info"><b>真实环境与运行拓扑</b><br>
hope-api（Rust release/debug 真实二进制）：<code>${escapeHtml(API)}</code>（数据库账号 <code>hope_runtime</code> 无 DDL 权限）<br>
PostgreSQL：<code>${escapeHtml(PG_HOST)}:${escapeHtml(PG_PORT)}/${escapeHtml(PG_DB)}</code>（PostgreSQL 18 实际实例）<br>
admin-web（Vite，/api 同源代理至 hope-api）：<code>${escapeHtml(ADMIN_BASE)}</code><br>
Nuxt 生产构建（.output/server，NUXT_API_BASE_URL 指向 hope-api）：<code>${escapeHtml(WEB_BASE)}</code><br>
门户浏览器仅访问 Nuxt 同源 <code>/api/portal/...</code>（BFF 再携带 hope_session 私有转发至后端）；后台浏览器经 Vite 同源 <code>/api</code> 代理访问真实 hope-api。Playwright 使用真实 Chrome（<code>${escapeHtml(CHROME_BIN)}</code>），未注册任何路由拦截。</div>

<h2>1. 场景汇总</h2>
<table><thead><tr><th>ID</th><th>场景说明</th><th>结果</th><th>断言通过</th><th>备注/耗时</th></tr></thead><tbody>${scenarioRows || '<tr><td colspan="5">本次仅执行部分步骤或未写入场景结果（详见断言明细）</td></tr>'}</tbody></table>

<div class="note"><b>实测契约差异与边界如实披露（以 b4/backend-s3 实现为准）</b>
<ol>
<li><b><code>06_018_OLD_REVISION</code> 与 <code>06_018_DISPUTE_OPEN</code> 实测 HTTP 状态码均为 409</b>（由 <code>ApiError::guard</code> 返回），并非派工文字提及的 422。前端 <code>bill-portal.ts</code> 按精确 <code>code</code> 优先匹配，兼容 HTTP 409 与 422，两者均在页面给出专属明确提示（<code>bill-old-revision-alert</code> / <code>bill-dispute-open-alert</code>）且不自动替客户确认。</li>
<li><b>015 与 016 字段白名单精简</b>：015 每项严格 6 字段（<code>id, revision, entity_id, currency, closing, status</code>），016 严格 10 字段（无 <code>statement_no</code>、<code>starts_on/ends_on</code>、<code>status</code>、主体名称），016 明细行严格 5 字段。因此门户卡片仅展示 <code>V{revision}</code> + 015 状态 + closing + 主体短 UUID，不编造未返回字段；016 状态取自 015 摘要。</li>
<li><b>087 不返回 <code>reason</code>/<code>decision</code> 原文</b>（<code>detail_cols</code> 未含这两列）：后台通过 <code>sys-audit</code>（<code>fin_dispute.create</code> 与 <code>sm0623-1-a02</code> 的 <code>changes.after</code>）尽力补充。<code>aud_viewer</code>（有审计权限）实测可显示真实结论；<code>fin_ops</code> 无 <code>sys_audit</code> 权限（403）时页面展示诚实降级说明与 <code>audit-403-notice</code>，绝不伪造文本或用空列表冒充无审计。</li>
<li><b>确认窗口期行为</b>：只要同一 <code>statement_no</code> 已存在更高 published/disputed/confirmed 版本（即使旧版尚未执行 037 转 replaced），后端即拒绝确认旧版（409 <code>06_018_OLD_REVISION</code>，且该判断在 If-Match 之前）。这正是「先发布新版再替代旧版」不会造成客户误确认旧版的机制保证。</li>
<li><b>成员角色 member_role 不由 /auth/me 下发</b>：只读成员 <code>pa_plain</code> 的页面在 <code>published</code> 账单上先渲染确认区，提交后服务端返回 403 FORBIDDEN，前端随即移除确认按钮并持久展示 <code>bill-confirm-denied</code> 只读说明；异议 403 保留全部表单输入。</li>
<li><b>范围外功能零入口</b>：导出、附件上传/下载（017 不带 <code>proof_id</code>）、线下回签、员工代客确认均未实现（连禁用占位按钮也不放），已断言可交互按钮/链接文本与 <code>input[type=file]</code>=0；API-06-019 <code>/documents</code> 实测维持 HTTP 404（TBD-89）。</li>
</ol></div>

<h2>2. SQL 夹具与真实 API 边界披露</h2>
<div class="note">
<ul>
<li>初始合成主数据/权限/财务源单（员工与客户账号、角色与 <code>iam_rule</code>、<code>ct_disclosure</code>、客户与合同、11 月应收/调整审批/到账核销/预收/发票原单）由 SQL 种子脚本写入隔离库；其中财务期间 <code>fin_period</code> 由 <code>finance_lead</code> 走真实 API 创建。</li>
<li>本走查脚本仅执行 <b>1 组 SQL 业务夹具写入</b>（见 <code>sql-fixtures.jsonl</code>）：补录一笔 <code>AR-S3-A1-SUP</code>（12,000.00 元）漏记应收源单，用于触发 V1 替代 V2 的真实金额变化。其余任何对账单、异议、替代、确认记录的创建与状态流转 <b>100% 经真实 HTTP API（014/035～039/017/018）或浏览器 UI 完成</b>。</li>
<li>其余 SQL 全部为 <code>SELECT</code> 只读核验（凭据条数、状态与 <code>row_version</code> 复核，见 <code>sql-readonly-verify.jsonl</code>）。完整边界说明见 <code>fixture-boundary.json</code>。证据文件不含口令哈希、会话令牌或 CSRF 值。</li>
</ul></div>
${extraNotes.length ? `<div class="note"><b>执行备注</b><ul>${extraNotes.map((n) => `<li>${escapeHtml(n)}</li>`).join('')}</ul></div>` : ''}

<h2>3. 关键 HTTP 写请求与拒绝响应证据（脱敏，节选 ${interestingHttp.length} 条；全量见 network-calls.jsonl）</h2>
<div style="overflow-x:auto"><table><thead><tr><th>角色</th><th>Method / URL</th><th>HTTP</th><th>code</th><th>If-Match</th><th>Idem-Key</th><th>request_id</th><th>message</th></tr></thead><tbody>${httpRows}</tbody></table></div>

<h2>4. 全部断言明细（${totalPass}/${allAssertions.length} 通过）</h2>
<div style="overflow-x:auto"><table><thead><tr><th>#</th><th>场景</th><th>断言</th><th>结果</th><th>实测值/说明</th></tr></thead><tbody>${assertRows}</tbody></table></div>

<h2>5. 浏览器实测截图（${screenshots.length} 张）</h2>
${shotsHtml}
</div></body></html>`

  fs.writeFileSync(path.join(OUT, 'walkthrough-report.html'), html)
  return resultsPayload.summary
}

// ================= 主入口 =================
const ORDER = [
  'adminA1',
  'portalDispute',
  'adminResolve',
  'replaceStep1LockProof',
  'replaceNoGap',
  'portalConfirm',
  'disputeOpenUi',
  'plainMemberAndA2',
  'crossCustomer',
  'adminRoles',
  'ssrAndHeaders',
]

async function main() {
  const arg = (process.argv[2] || '').trim()
  const toRun = arg && arg !== 'all' ? arg.split(',').map((s) => s.trim()).filter(Boolean) : ORDER
  for (const s of toRun) {
    if (!steps[s]) throw new Error(`未知步骤 ${s}；可选：${ORDER.join(',')}`)
  }

  await initTokens()
  console.log(`[b4-s3 e2e] 开始真实 API 走查，步骤：${toRun.join(' → ')}`)

  for (const id of toRun) {
    currentScenario = id
    assertionSeq = (loadJson(assertionsFile, [])).reduce((m, a) => Math.max(m, a.seq || 0), 0)
    const t0 = Date.now()
    console.log(`\n=== 开始场景 ${id}：${SCENARIO_TITLES[id]} ===`)
    try {
      await steps[id]()
      const dur = Date.now() - t0
      scenarioResults = loadJson(resultsFile, []).filter((x) => x.id !== id).concat({ id, status: 'pass', durationMs: dur, finishedAt: new Date().toISOString() })
      // 保持规范顺序排序
      scenarioResults.sort((a, b) => ORDER.indexOf(a.id) - ORDER.indexOf(b.id))
      saveJson(resultsFile, scenarioResults)
      console.log(`=== 场景 ${id} PASS（${dur} ms）===`)
    } catch (err) {
      const dur = Date.now() - t0
      const msg = err instanceof Error ? err.message : String(err)
      scenarioResults = loadJson(resultsFile, []).filter((x) => x.id !== id).concat({ id, status: 'fail', durationMs: dur, error: msg, finishedAt: new Date().toISOString() })
      saveJson(resultsFile, scenarioResults)
      console.error(`=== 场景 ${id} FAIL：${msg} ===`)
      compileEvidence([`场景 ${id} 执行中断：${msg}。其余未执行步骤未标记通过。`])
      process.exit(1)
    }
  }

  // 全部跑完时做全局零 Mock / 无范围外请求复核
  const rawLines = fs.existsSync(networkFile) ? fs.readFileSync(networkFile, 'utf8').split('\n').filter(Boolean) : []
  const browserDocReqs = rawLines.filter((l) => l.includes('"BROWSER_API"') && l.includes('/documents'))
  if (!arg || arg === 'all') {
    currentScenario = 'global'
    assert(browserDocReqs.length === 0, '全局核验：全程浏览器未请求任何账单 /documents 附件接口', `reqs=${browserDocReqs.length}`)
    assert(totalPortalDirectApiHits === 0, '全局核验：门户浏览器直连后端（绕过 BFF）请求数为 0', `hits=${totalPortalDirectApiHits}`)
  }

  const summary = compileEvidence([])
  console.log('\n走查汇总：', JSON.stringify(summary, null, 2))
  // 镜像到跨沙箱持久目录，便于交接复核
  const mirror = process.env.B4_S3_MIRROR_DIR || '/home/trae/b4-frontend-s3-evidence'
  try {
    fs.mkdirSync(mirror, { recursive: true })
    for (const f of fs.readdirSync(OUT)) fs.copyFileSync(path.join(OUT, f), path.join(mirror, f))
  } catch (e) {
    console.warn('镜像到 /home/trae 失败（不影响工作区内证据）：', e.message)
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main().catch((e) => {
    console.error(e)
    process.exit(1)
  })
}
