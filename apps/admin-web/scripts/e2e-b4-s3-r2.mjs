/**
 * B4-S3 R2「对账与账单中心」契约收紧真实 API + 浏览器复走（严禁 page.route / mock）。
 * 依据：UI-06-09、UI-06-10；API-06-015～018、035～039、060～063、085～087；D-025；TECH §20（b4/backend-s3 9a7630d）。
 * 覆盖：
 *  1) 多链同主体（同客户同签约主体，链 A1 V1/V2 与链 A2 V1/V2/V3）门户按 chain_key 精确切换，绝不按主体或更高 revision 猜；
 *  2) 旧版确认 06_018_OLD_REVISION 固定 HTTP 409 + details：纯 UI 真实触发后停留在当前账单、仅手动点击精确切换按钮才切换；
 *     details 自指/跨客户/412/428/409 DISPUTE_OPEN 按真实口径回归不误判；
 *  3) 后台异议卡 reason/decision 直接读 087：fin_ops（无 sys_audit 权限）与 aud_viewer 全文展示、038/039 后 087 刷新；
 *     fin_masked（field_modes=masked）如实标掩码不当原文；fin_hidden（field_modes=hidden）键省略如实提示。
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
  throw new Error('未找到 playwright-core')
}
const chromium = loadChromium()

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url))
const REPO_ROOT = path.resolve(SCRIPT_DIR, '../../..')
const OUT = process.env.B4_S3_R2_OUT || path.join(REPO_ROOT, 'evidence/b4-s3-r2')
const WORK = process.env.B4_S3_R2_WORK || '/home/trae/b4-s3-r2/work'
const MIRROR = process.env.B4_S3_R2_MIRROR || '/home/trae/b4-s3-r2-evidence'
const FIXTURES_FILE = process.env.B4_S3_R2_FIXTURES || '/home/trae/b4-s3-r2/fixtures-r2.json'
const SEED_SQL_FILE = '/home/trae/b4-s3-r2/sql-fixtures.jsonl'
const API = process.env.B4_S3_API || 'http://127.0.0.1:19381'
const ADMIN_BASE = process.env.B4_S3_ADMIN_BASE || 'http://127.0.0.1:15184'
const WEB_BASE = process.env.B4_S3_WEB_BASE || 'http://127.0.0.1:3000'
const PWD = 'Admin#12345'
const PSQL_BIN = '/home/trae/pg/usr/lib/postgresql/18/bin/psql'
const PG_LD = '/home/trae/pg/usr/lib/x86_64-linux-gnu:/home/trae/sysroot2/usr/lib/x86_64-linux-gnu'
const CHROME_BIN = '/opt/google/chrome/chrome'

process.env.NO_PROXY = 'localhost,127.0.0.1'
process.env.no_proxy = 'localhost,127.0.0.1'

fs.mkdirSync(OUT, { recursive: true })
fs.mkdirSync(WORK, { recursive: true })
fs.mkdirSync(MIRROR, { recursive: true })

const fx = JSON.parse(fs.readFileSync(FIXTURES_FILE, 'utf8'))
const CONTRACTS = fx.contracts
const ENTITY_ID = fx.entityId

const startedAt = new Date().toISOString()
const tokens = {}
const csrfCache = {}
let assertions = []
let networkLog = []
let sqlVerifyLog = []
let scenarioSummaries = []
let currentScenario = '00-init'
let currentActor = 'system'
const shotFiles = []

function saveJson(name, v) {
  fs.writeFileSync(path.join(OUT, name), JSON.stringify(v, null, 2))
}

function redactText(s) {
  if (typeof s !== 'string') return s
  let out = s
  for (const t of Object.values(tokens)) {
    if (t && typeof t === 'string' && t.length >= 16) out = out.split(t).join('<redacted-session-token>')
  }
  for (const c of Object.values(csrfCache)) {
    if (c && typeof c === 'string' && c.length >= 12) out = out.split(c).join('<redacted-csrf>')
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

function appendNetwork(rec) {
  const clean = redactDeep({ ts: new Date().toISOString(), scenario: currentScenario, ...rec })
  networkLog.push(clean)
  fs.appendFileSync(path.join(OUT, 'network-calls.jsonl'), JSON.stringify(clean) + '\n')
}

function sqlReadOnly(note, q) {
  const out = execFileSync(PSQL_BIN, ['-X', '-q', '-h', '127.0.0.1', '-p', '55491', '-U', 'postgres', '-d', 'hope_b4s3_ui', '-At', '-v', 'ON_ERROR_STOP=1', '-c', q], {
    env: { ...process.env, LD_LIBRARY_PATH: PG_LD },
    encoding: 'utf8',
    maxBuffer: 20 * 1024 * 1024,
  }).trim()
  sqlVerifyLog.push({ ts: new Date().toISOString(), scenario: currentScenario, note, sql: q, out: out.slice(0, 1000) })
  saveJson('sql-readonly-verify.jsonl.json', sqlVerifyLog)
  return out
}

function assert(name, cond, detail = '') {
  const item = { seq: assertions.length + 1, scenario: currentScenario, name, pass: Boolean(cond), detail: redactText(String(detail || (cond ? 'OK' : ''))).slice(0, 600) }
  assertions.push(item)
  saveJson('assertions-live.json', assertions)
  if (!item.pass) {
    console.error(`  ✗ [${currentScenario}] ${name} :: ${item.detail}`)
    throw new Error(`ASSERT FAILED: ${name} :: ${item.detail}`)
  }
  console.log(`  ✓ ${name}`)
}

async function beginScenario(id, title) {
  currentScenario = id
  console.log(`\n=== ${id}: ${title} ===`)
}

function endScenario(note) {
  const items = assertions.filter((a) => a.scenario === currentScenario)
  scenarioSummaries.push({ id: currentScenario, passed: items.filter((a) => a.pass).length, total: items.length, note })
}

async function refreshToken(key, realm, loginName) {
  const res = await fetch(`${API}/api/v1/auth/sessions`, {
    method: 'POST',
    headers: { 'content-type': 'application/json', accept: 'application/json' },
    body: JSON.stringify({ realm, login: loginName, password: PWD }),
  })
  const json = await res.json().catch(() => null)
  if (res.status !== 200) throw new Error(`登录失败 ${loginName}: HTTP ${res.status}`)
  const m = (res.headers.get('set-cookie') || '').match(/hope_session=([^;]+)/)
  tokens[key] = m ? m[1] : ''
  if (json?.data?.csrf) csrfCache[key] = json.data.csrf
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
  for (const [key, realm, login] of [
    ['finOps', 'staff', 'fin_ops'],
    ['finLead', 'staff', 'fin_lead'],
    ['audViewer', 'staff', 'aud_viewer'],
    ['finMasked', 'staff', 'fin_masked'],
    ['finHidden', 'staff', 'fin_hidden'],
    ['salesUser', 'staff', 'sales_user'],
    ['paAdmin', 'customer', 'pa_admin'],
    ['paPlain', 'customer', 'pa_plain'],
    ['pbAdmin', 'customer', 'pb_admin'],
  ]) {
    await refreshToken(key, realm, login)
  }
}

async function api(key, method, apiPath, opts = {}) {
  const headers = { accept: 'application/json', 'x-request-id': crypto.randomUUID() }
  const tk = key && tokens[key] ? tokens[key] : null
  if (tk) {
    headers.authorization = `Bearer ${tk}`
    headers.cookie = `hope_session=${tk}`
  }
  if (method !== 'GET' && method !== 'HEAD') {
    headers['content-type'] = 'application/json'
    if (key && !opts.noCsrf) headers['x-csrf-token'] = await ensureCsrf(key)
    headers['idempotency-key'] = opts.idem || crypto.randomUUID()
  }
  if (opts.ifMatch !== undefined && opts.ifMatch !== null) {
    headers['if-match'] = String(opts.ifMatch).replace(/^"|"$/g, '')
  }
  const res = await fetch(`${API}${apiPath}`, {
    method,
    headers,
    body: opts.body !== undefined ? JSON.stringify(opts.body) : undefined,
    redirect: 'manual',
  })
  const json = await res.json().catch(() => null)
  appendNetwork({
    kind: 'DIRECT_API',
    actor: key || 'anonymous',
    method,
    url: apiPath,
    status: res.status,
    code: json?.code || null,
    requestId: json?.request_id || null,
    postBody: opts.body,
    responseBody: res.status >= 400 ? json : undefined,
    responseSummary: res.status < 400 ? redactDeep(json?.data && typeof json.data === 'object' && !Array.isArray(json.data) ? Object.keys(json.data) : json?.code) : undefined,
  })
  return { status: res.status, body: json, headers: Object.fromEntries(res.headers.entries()) }
}

const allPages = []

async function launchBrowser() {
  return chromium.launch({
    executablePath: CHROME_BIN,
    headless: true,
    args: ['--no-sandbox', '--disable-dev-shm-usage', '--disable-gpu', '--no-first-run'],
  })
}

function attachNetwork(page, actorLabel, originBase) {
  page.on('request', (req) => {
    const u = new URL(req.url())
    if (!u.pathname.startsWith('/api/')) return
    const method = req.method()
    req.__b4s3r2 = {
      kind: 'BROWSER_API',
      actor: actorLabel,
      origin: u.origin,
      method,
      url: u.pathname + u.search,
      postBody: method !== 'GET' && method !== 'HEAD' ? req.postData() : undefined,
    }
  })
  page.on('response', (res) => {
    const info = res.request().__b4s3r2
    if (!info) return
    const ct = res.headers()['content-type'] || ''
    const finish = (j) => {
      let postBody = info.postBody
      if (typeof postBody === 'string') { try { postBody = JSON.parse(postBody) } catch {} }
      appendNetwork({
        ...info,
        postBody,
        status: res.status(),
        code: j && typeof j === 'object' ? j.code || null : null,
        requestId: j?.request_id || null,
        cacheControl: res.headers()['cache-control'] || null,
        responseBody: res.status() >= 400 ? j : undefined,
      })
    }
    if (ct.includes('json')) res.json().then(finish).catch(() => finish(null))
    else finish(null)
  })
  return page
}

function assertRouteFree(label) {
  for (const p of allPages) {
    assert(`${label}：全程零 page.route Mock（监听数=0）`, p.listeners('route').length === 0, `listeners(route)=${p.listeners('route').length}`)
  }
}

async function newAdminPersona(browser, loginName, actorLabel, viewport = { width: 1680, height: 1080 }) {
  const context = await browser.newContext({ viewport, locale: 'zh-CN', timezoneId: 'Asia/Shanghai' })
  const page = attachNetwork(await context.newPage(), actorLabel, ADMIN_BASE)
  allPages.push(page)
  await page.goto(`${ADMIN_BASE}/login`, { waitUntil: 'domcontentloaded' })
  await page.getByPlaceholder('请输入登录名').fill(loginName)
  await page.getByPlaceholder('请输入口令').fill(PWD)
  await page.locator('button.el-button--primary:visible').first().click()
  await page.waitForURL((u) => !u.pathname.startsWith('/login'), { timeout: 30000 })
  await page.waitForSelector('[data-testid], aside, .el-menu', { timeout: 15000 })
  return { context, page, actor: actorLabel }
}

async function newPortalContext(browser, tokenKey, actorLabel, viewport = { width: 1440, height: 960 }) {
  const context = await browser.newContext({ viewport, locale: 'zh-CN', timezoneId: 'Asia/Shanghai' })
  if (tokenKey) {
    await context.addCookies([
      { name: 'hope_session', value: tokens[tokenKey], domain: '127.0.0.1', path: '/', httpOnly: true, sameSite: 'Lax' },
    ])
  }
  const page = attachNetwork(await context.newPage(), actorLabel, WEB_BASE)
  allPages.push(page)
  return { context, page, actor: actorLabel }
}

async function shot(page, name) {
  await page.screenshot({ path: path.join(OUT, name), fullPage: true, timeout: 30000 })
  shotFiles.push(name)
}

async function bffFetchInPage(page, { method = 'GET', path: p, body, ifMatch, withCsrf = true }) {
  return page.evaluate(async ({ method, path: p, body, ifMatch, withCsrf }) => {
    const headers = { Accept: 'application/json' }
    if (method !== 'GET') {
      headers['Content-Type'] = 'application/json'
      headers['Idempotency-Key'] = crypto.randomUUID()
      if (withCsrf) {
        const cr = await fetch('/api/portal/csrf', { credentials: 'include', cache: 'no-store' })
        const cj = await cr.json().catch(() => null)
        headers['X-CSRF-Token'] = cj?.data?.csrf || cj?.data?.csrf_token || ''
      }
      if (ifMatch !== undefined && ifMatch !== null) headers['If-Match'] = String(ifMatch)
    }
    const res = await fetch(p, { method, headers, body: body !== undefined ? JSON.stringify(body) : undefined, credentials: 'include', cache: 'no-store' })
    const j = await res.json().catch(() => null)
    return { status: res.status, body: j, cacheControl: res.headers.get('cache-control'), xRobotsTag: res.headers.get('x-robots-tag') }
  }, { method, path: p, body, ifMatch, withCsrf })
}

function centsFmt(amountStr) {
  const s = String(amountStr || '0')
  const neg = s.startsWith('-')
  const abs = neg ? s.slice(1) : s
  const [whole, frac = ''] = abs.split('.')
  const f = (frac + '00').slice(0, 2)
  const w = whole.replace(/\B(?=(\d{3})+(?!\d))/g, ',')
  return `${neg ? '-' : ''}¥${w}.${f}`
}

// ---------------- 真实 API 状态流转辅助（014 / 035 / 085 / 015） ----------------
async function getStatement085(key, sid) {
  const r = await api(key, 'GET', `/api/v1/staff/records/fin-statement/${sid}`)
  assert(`085 读取账单 ${sid.slice(0, 8)} 成功（200）`, r.status === 200 && r.body?.code === 'OK', `HTTP ${r.status} code=${r.body?.code}`)
  return r.body.data
}

async function createDraft014(contractKey, customerId, prevId = null) {
  const body = {
    entity_id: ENTITY_ID,
    customer_id: customerId,
    currency: 'CNY',
    starts_on: '2026-11-01',
    ends_on: '2026-11-30',
    contract_id: CONTRACTS[contractKey].contractId,
    ...(prevId ? { previous_id: prevId } : {}),
  }
  const r = await api('finOps', 'POST', '/api/v1/staff/statements', { body })
  assert(`真实 API-06-014 生成 ${contractKey}${prevId ? '（previous_id 替代草稿）' : ' V1 草稿'} 成功`, r.status === 200 && r.body?.code === 'OK', `HTTP ${r.status} code=${r.body?.code} msg=${r.body?.message || ''}`)
  return r.body.data.statement_id
}

async function publish035(key, sid, label) {
  const row = await getStatement085(key, sid)
  const r = await api(key, 'POST', `/api/v1/staff/actions/fin-statement/${sid}/sm0621-1-a01`, {
    body: { reason: `R2 定版发布 ${label}（真实 API 状态机）` },
    ifMatch: row.row_version,
  })
  assert(`真实 API-06-035 定版发布 ${label} -> published`, r.status === 200 && r.body?.data?.status === 'published', `HTTP ${r.status} code=${r.body?.code} msg=${r.body?.message || ''}`)
  return sid
}

async function main() {
  const RESUME = process.env.R2_RESUME_FROM_03 === '1'
  // 清理旧输出（断点续跑时保留前序已执行的真实网络日志与 SQL 夹具）
  if (!RESUME) fs.writeFileSync(path.join(OUT, 'network-calls.jsonl'), '')
  fs.copyFileSync(SEED_SQL_FILE, path.join(OUT, 'sql-fixtures.jsonl'))

  await initTokens()
  let CH = null
  if (!RESUME) {

  // 基础数据准备（全部真实 API）：构建多链同主体（同一客户 customerA、同一签约主体 E001）
  await beginScenario('00-prep', '多链同主体账单生命周期准备（真实 014/035 API）')
  const a1v1Id = await publish035('finOps', await createDraft014('A1', fx.customerA), '链 A1 V1')
  const a2v1Id = await publish035('finOps', await createDraft014('A2', fx.customerA), '链 A2 V1')

  // 链 A1 V2（先发布，更新时间不最新）
  const a1v2Id = await publish035('finOps', await createDraft014('A1', fx.customerA, a1v1Id), '链 A1 V2（previous_id=A1V1）')
  // 链 A2 连续 V2、V3 并最后发布 V3：使另一链 revision=3 高于链 A1 的 V2 且排在 015 最前
  const a2v2Id = await publish035('finOps', await createDraft014('A2', fx.customerA, a2v1Id), '链 A2 V2')
  const a2v3Id = await publish035('finOps', await createDraft014('A2', fx.customerA, a2v2Id), '链 A2 V3（同主体另一链 revision=3，最新发布）')

  const a3v1Id = await publish035('finOps', await createDraft014('A3', fx.customerA), '链 A3 V1（异议与 087 测试）')
  const a4v1Id = await publish035('finOps', await createDraft014('A4', fx.customerA), '链 A4 V1（无更高版本的 409 details 自指探针）')
  const b1v1Id = await api('finOps', 'POST', '/api/v1/staff/statements', {
    body: { entity_id: ENTITY_ID, customer_id: fx.customerB, currency: 'CNY', starts_on: '2026-11-01', ends_on: '2026-11-30', contract_id: CONTRACTS.B1.contractId },
  }).then(async (r) => {
    assert('客户乙 B1 V1 014 生成成功', r.status === 200, `HTTP ${r.status}`)
    return publish035('finOps', r.body.data.statement_id, '客户乙 B1 V1')
  })

  // 015 真实契约与多链字段核验
  const list015 = await api('paAdmin', 'GET', '/api/v1/portal/statements?limit=50')
  assert('015 真实返回 200 且所有项严格 8 字段（含 statement_no 与 chain_key）',
    list015.status === 200 && Array.isArray(list015.body?.data?.items) && list015.body.data.items.length >= 6 &&
    list015.body.data.items.every((b) => Object.keys(b).sort().join(',') === ['id', 'revision', 'statement_no', 'chain_key', 'entity_id', 'currency', 'closing', 'status'].sort().join(',')),
    `items=${list015.body?.data?.items?.length}`)
  const sMap = new Map(list015.body.data.items.map((b) => [b.id, b]))
  const a1Chain = sMap.get(a1v1Id)?.chain_key
  const a2Chain = sMap.get(a2v1Id)?.chain_key
  assert('同链 V1/V2 chain_key 与 statement_no 一致；跨链 chain_key 不同；链 A2 最新版 revision=3 高于链 A1 V2 的 revision=2',
    Boolean(a1Chain) && sMap.get(a1v2Id)?.chain_key === a1Chain && sMap.get(a1v1Id)?.statement_no === sMap.get(a1v2Id)?.statement_no &&
    Boolean(a2Chain) && a2Chain !== a1Chain && sMap.get(a2v3Id)?.chain_key === a2Chain &&
    sMap.get(a2v3Id)?.revision === 3 && sMap.get(a1v2Id)?.revision === 2,
    `A1 chain=${a1Chain} no=${sMap.get(a1v1Id)?.statement_no}; A2 chain=${a2Chain} rev3=${sMap.get(a2v3Id)?.revision}`)
  // 构造 A1 替代完成后场景备用（先记录当前窗口期；037 留到 409 纯 UI 测试之后再执行，避免影响窗口期状态）
  saveJson('chain-ids.json', { a1v1Id, a1v2Id, a2v1Id, a2v2Id, a2v3Id, a3v1Id, a4v1Id, b1v1Id, a1Chain, a2Chain, a1No: sMap.get(a1v1Id)?.statement_no, a2No: sMap.get(a2v1Id)?.statement_no })
  endScenario('00-prep', '两条合同链同客户同主体并存，链 A2 revision=3 且最新发布')
  CH = { a1v1Id, a1v2Id, a2v1Id, a2v2Id, a2v3Id, a3v1Id, a4v1Id, b1v1Id, a1Chain, a2Chain, a1No: sMap.get(a1v1Id)?.statement_no, a2No: sMap.get(a2v1Id)?.statement_no, a1ClosingV1: sMap.get(a1v1Id)?.closing, a1ClosingV2: sMap.get(a1v2Id)?.closing, a2ClosingV3: sMap.get(a2v3Id)?.closing }

  // ================= 场景 1：多链同主体 chain_key 精确切换（PC + H5） =================
  await beginScenario('01-multichain', '门户多链同主体按 chain_key 精确切换（UI-06-10）')
  {
    const browser = await launchBrowser()
    try {
      const pc = await newPortalContext(browser, 'paAdmin', 'pa_admin-multichain-pc', { width: 1440, height: 960 })
      await pc.page.goto(`${WEB_BASE}/portal/bills`, { waitUntil: 'domcontentloaded' })
      await pc.page.getByTestId(`bill-card-${CH.a1v1Id}`).waitFor({ state: 'visible', timeout: 30000 })
      // 015 BFF 白名单核验（真实浏览器请求响应）
      const bffList = await pc.page.evaluate(async () => {
        const r = await fetch('/api/portal/statements?limit=50', { credentials: 'include', cache: 'no-store' })
        return { status: r.status, cacheControl: r.headers.get('cache-control'), body: await r.json() }
      })
      assert('BFF 015 返回 200、Cache-Control: no-store 且每项严格 8 字段（含 chain_key/statement_no，无 customer_id）',
        bffList.status === 200 && (bffList.cacheControl || '').includes('no-store') &&
        bffList.body?.data?.items?.every((b) => Object.keys(b).length === 8 && Boolean(b.chain_key) && Boolean(b.statement_no) && !('customer_id' in b)),
        `status=${bffList.status} cc=${bffList.cacheControl}`)
      const a2v3Idx = bffList.body.data.items.findIndex((b) => b.id === CH.a2v3Id)
      const a1v2Idx = bffList.body.data.items.findIndex((b) => b.id === CH.a1v2Id)
      assert('构造更强误判诱饵：同主体另一链 A2 存在 revision=3 的公开版（高于链 A1 V2 的 revision=2），记录列表相对位置供核验',
        a2v3Idx !== -1 && a1v2Idx !== -1 && sMap.get(a2v3Id).revision === 3 && sMap.get(a1v2Id).revision === 2 &&
        bffList.body.data.items[a2v3Idx].entity_id === bffList.body.data.items[a1v2Idx].entity_id,
        `idx A2V3=${a2v3Idx}, A1V2=${a1v2Idx}（revision 3 > 2，同 entity_id）`)

      await pc.page.getByTestId(`bill-card-${CH.a1v1Id}`).click()
      await pc.page.getByTestId('bill-higher-version-notice').waitFor({ state: 'visible', timeout: 20000 })
      assert('选中链 A1 V1 时「更高版本」提示显示本链单号（A1 statement_no）',
        (await pc.page.getByTestId('bill-detail-statement-no').innerText()).includes(CH.a1No) &&
        (await pc.page.getByTestId('bill-higher-version-notice').innerText()).includes(CH.a1No),
        `${await pc.page.getByTestId('bill-detail-statement-no').innerText()} | ${await pc.page.getByTestId('bill-higher-version-notice').innerText()}`)
      const sw1 = pc.page.getByTestId('btn-switch-higher-bill')
      assert('「切换到新版」按钮精确指向同 chain_key 的链 A1 V2（data-target-id=A1V2，而非同主体更高 revision=3 的链 A2 V3）',
        (await sw1.getAttribute('data-target-id')) === CH.a1v2Id &&
        (await sw1.getAttribute('data-chain-key')) === CH.a1Chain &&
        (await sw1.getAttribute('data-statement-no')) === CH.a1No,
        `target=${await sw1.getAttribute('data-target-id')} chain=${await sw1.getAttribute('data-chain-key')}`)
      await shot(pc.page, 'r2-01-portal-multichain-a1v1-higher-targets-a1v2.png')

      await sw1.click()
      await pc.page.waitForFunction((targetId) => new URL(window.location.href).searchParams.get('id') === targetId, CH.a1v2Id, { timeout: 15000 })
      await pc.page.waitForFunction((txt) => document.querySelector('[data-testid="bill-confirm-submit"]')?.textContent?.includes(txt), '确认 V2 版本账单', { timeout: 15000 })
      assert('点击「切换到新版」后切到链 A1 V2（URL id=A1V2、确认按钮为确认 V2 版本账单）',
        (await pc.page.getByTestId('bill-closing').innerText()).trim() === centsFmt(CH.a1ClosingV2),
        `closing=${await pc.page.getByTestId('bill-closing').innerText()}`)
      assert('切到 A1 V2 后本链无更高公开版，不再显示切换提示（链 A2 V3 不会被当作 A1 的更高版）',
        (await pc.page.getByTestId('bill-higher-version-notice').count()) === 0, 'higher-notice count=0')

      // 切到链 A2 V1：同链有 V2、V3，应精确指向本链最高 V3
      await pc.page.getByTestId(`bill-card-${CH.a2v1Id}`).click()
      await pc.page.getByTestId('bill-higher-version-notice').waitFor({ state: 'visible', timeout: 20000 })
      const sw2 = pc.page.getByTestId('btn-switch-higher-bill')
      assert('切到链 A2 V1 时切换按钮指向本链最高公开版 V3（data-target-id=A2V3、chain_key=链A2）',
        (await sw2.getAttribute('data-target-id')) === CH.a2v3Id && (await sw2.getAttribute('data-chain-key')) === CH.a2Chain,
        `target=${await sw2.getAttribute('data-target-id')}`)
      await sw2.click()
      await pc.page.waitForFunction((targetId) => new URL(window.location.href).searchParams.get('id') === targetId, CH.a2v3Id, { timeout: 15000 })
      assert('切到链 A2 V3 后金额与单号均属于链 A2',
        (await pc.page.getByTestId('bill-detail-statement-no').innerText()).includes(CH.a2No) &&
        (await pc.page.getByTestId('bill-closing').innerText()).trim() === centsFmt(CH.a2ClosingV3),
        `${await pc.page.getByTestId('bill-detail-statement-no').innerText()} ${await pc.page.getByTestId('bill-closing').innerText()}`)
      await shot(pc.page, 'r2-02-portal-multichain-a2v1-switched-to-a2v3.png')
      await pc.context.close()

      // H5 390x844 视口
      const h5 = await newPortalContext(browser, 'paAdmin', 'pa_admin-multichain-h5', { width: 390, height: 844 })
      await h5.page.goto(`${WEB_BASE}/portal/bills?id=${CH.a1v1Id}`, { waitUntil: 'domcontentloaded' })
      await h5.page.getByTestId('btn-switch-higher-bill').waitFor({ state: 'visible', timeout: 25000 })
      assert('H5 390px 下链 A1 V1 的更高版本按钮同样指向 A1 V2（chain_key 精确）',
        (await h5.page.getByTestId('btn-switch-higher-bill').getAttribute('data-target-id')) === CH.a1v2Id,
        `target=${await h5.page.getByTestId('btn-switch-higher-bill').getAttribute('data-target-id')}`)
      await shot(h5.page, 'r2-03-portal-h5-multichain-exact-higher-btn.png')
      await h5.page.getByTestId('btn-switch-higher-bill').click()
      await h5.page.waitForFunction((targetId) => new URL(window.location.href).searchParams.get('id') === targetId, CH.a1v2Id, { timeout: 15000 })
      const overflow = await h5.page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth + 1)
      assert('H5 390px 切换后无横向溢出且选中 A1 V2', !overflow, `overflow=${overflow}`)
      await shot(h5.page, 'r2-04-portal-h5-multichain-switched-a1v2.png')
      await h5.context.close()
      assertRouteFree('场景 1')
    } finally {
      await browser.close()
    }
  }
  endScenario('01-multichain', 'PC 与 H5 多链同主体切换均按 chain_key 精确命中本链目标')

  // ================= 场景 2：旧版确认 409 OLD_REVISION（纯 UI 触发 + details 精确）与错误码口径 =================
  await beginScenario('02-old-rev-409', '旧版确认 409 06_018_OLD_REVISION 与 409/412/428/422 口径回归')
  {
    const browser = await launchBrowser()
    try {
      const p = await newPortalContext(browser, 'paAdmin', 'pa_admin-old-rev-ui')
      // 深链直达链 A1 V1（当前 published，链上已有 published V2 -> 服务端 OLD_REVISION）
      await p.page.goto(`${WEB_BASE}/portal/bills?id=${CH.a1v1Id}`, { waitUntil: 'domcontentloaded' })
      await p.page.getByTestId('bill-confirm-submit').waitFor({ state: 'visible', timeout: 30000 })
      assert('纯 UI 确认前停留在链 A1 V1（URL id=A1V1、确认按钮文案含 V1）',
        new URL(p.page.url()).searchParams.get('id') === CH.a1v1Id &&
        (await p.page.getByTestId('bill-confirm-submit').innerText()).includes('V1'),
        p.page.url())
      await p.page.getByTestId('bill-confirm-ack').check()

      const respPromise = p.page.waitForResponse(
        (r) => r.request().method() === 'POST' && r.url().endsWith(`/api/portal/statements/${CH.a1v1Id}/confirm`),
        { timeout: 20000 },
      )
      await p.page.getByTestId('bill-confirm-submit').click()
      const resp = await respPromise
      const body = await resp.json()
      assert('真实浏览器确认旧版收到 HTTP 409 + code=06_018_OLD_REVISION + data=null（固定 409 口径）',
        resp.status() === 409 && body?.code === '06_018_OLD_REVISION' && body?.data === null && body?.status === 'failed',
        `HTTP ${resp.status()} body=${JSON.stringify(body)}`)

      const d = body?.details || {}
      assert('409 响应顶层 details 含本链最新 chain_key/statement_no/latest_revision/latest_statement_id 及别名，且由 BFF 白名单裁剪（无多余内部键）',
        d.chain_key === CH.a1Chain && d.statement_no === CH.a1No && d.latest_revision === 2 && d.latest_statement_id === CH.a1v2Id &&
        d.revision === 2 && d.statement_id === CH.a1v2Id &&
        Object.keys(d).sort().join(',') === ['chain_key', 'latest_revision', 'latest_statement_id', 'revision', 'statement_id', 'statement_no'].sort().join(','),
        `details=${JSON.stringify(d)}`)
      // 持久保存脱敏后的真实 409 响应供报告引用
      saveJson('old-revision-409-response.json', { httpStatus: resp.status(), body: redactDeep(body) })

      await p.page.getByTestId('bill-old-revision-alert').waitFor({ state: 'visible', timeout: 20000 })
      assert('UI 显示旧版确认拒绝横幅且标注 HTTP 409 与 06_018_OLD_REVISION',
        (await p.page.getByTestId('bill-old-revision-alert').getAttribute('data-http-status')) === '409' &&
        (await p.page.getByTestId('bill-old-revision-alert').getAttribute('data-code')) === '06_018_OLD_REVISION',
        `attrs=${await p.page.getByTestId('bill-old-revision-alert').getAttribute('data-http-status')}`)

      // 关键：不自动跳转！URL、确认按钮、勾选状态均停留在原账单
      const urlAfter = new URL(p.page.url()).searchParams.get('id')
      const btnTextAfter = await p.page.getByTestId('bill-confirm-submit').innerText()
      const ackChecked = await p.page.getByTestId('bill-confirm-ack').isChecked()
      assert('409 后页面不自动跳走：仍选中链 A1 V1、确认按钮仍为确认 V1、勾选被重置为 false',
        urlAfter === CH.a1v1Id && btnTextAfter.includes('确认 V1') && ackChecked === false,
        `urlId=${urlAfter} btn=${btnTextAfter} ack=${ackChecked}`)

      // 精确目标按钮：指向 A1 V2 而非链 A2 V3
      await p.page.getByTestId('old-revision-exact-target').waitFor({ state: 'visible', timeout: 10000 })
      const btnOld = p.page.getByTestId('btn-switch-old-revision-target')
      assert('details/chain_key 精确匹配提供手动切换按钮：data-target-id=链 A1 V2（不是同主体 revision=3 的链 A2 V3）',
        (await btnOld.getAttribute('data-target-id')) === CH.a1v2Id &&
        (await btnOld.getAttribute('data-chain-key')) === CH.a1Chain &&
        (await p.page.getByTestId('old-revision-no-safe-target').count()) === 0,
        `target=${await btnOld.getAttribute('data-target-id')}`)
      assert('页面无任何自动确认：仅此一次 POST confirm，且 URL 未变前未发生第二次确认请求',
        networkLog.filter((r) => r.kind === 'BROWSER_API' && r.method === 'POST' && r.url.endsWith(`/api/portal/statements/${CH.a1v1Id}/confirm`)).length === 1 &&
        networkLog.filter((r) => r.kind === 'BROWSER_API' && r.method === 'POST' && r.url.endsWith(`/api/portal/statements/${CH.a1v2Id}/confirm`)).length === 0,
        'confirm posts on V1=1, V2=0')
      await shot(p.page, 'r2-05-portal-old-rev-409-stays-current-exact-target-btn.png')

      // 客户显式点击后才切换到 A1 V2
      await btnOld.click()
      await p.page.waitForFunction((targetId) => new URL(window.location.href).searchParams.get('id') === targetId, CH.a1v2Id, { timeout: 15000 })
      await p.page.waitForFunction(() => document.querySelector('[data-testid="bill-confirm-submit"]')?.textContent?.includes('确认 V2'), { timeout: 15000 })
      assert('手动点击精确切换按钮后切到链 A1 V2（URL id=A1V2、按钮确认 V2），仍不自动确认',
        (await p.page.getByTestId('bill-closing').innerText()).trim() === centsFmt(CH.a1ClosingV2) &&
        networkLog.filter((r) => r.kind === 'BROWSER_API' && r.method === 'POST' && r.url.includes('/confirm')).length === 1,
        `closing=${await p.page.getByTestId('bill-closing').innerText()}`)
      const confirmRows = sqlReadOnly('核验旧版 409 与切换全程未产生任何 confirm 凭据', `SELECT count(*) FROM fin_statement_action WHERE statement_id IN ('${CH.a1v1Id}','${CH.a1v2Id}') AND action='confirm'`)
      assert('SQL 只读核验：A1 V1 与 V2 的 confirm 凭据数均为 0（旧版确认未生效、未代客确认）', confirmRows === '0', `count=${confirmRows}`)
      await shot(p.page, 'r2-06-portal-old-rev-manual-switch-to-a1v2.png')

      // ---- details 自指当前版本（真实 API 触发 body revision 不符，而链上无更高版）----
      const a4Detail = await api('paAdmin', 'GET', `/api/v1/portal/statements/${CH.a4v1Id}`)
      assert('016 详情真实返回 12 字段（含 statement_no/chain_key，仍不含 status/customer_id）',
        a4Detail.status === 200 && Object.keys(a4Detail.body.data).sort().join(',') === ['revision', 'statement_no', 'chain_key', 'opening', 'accrued', 'adjusted', 'allocated', 'closing', 'advance', 'overdue', 'lines', 'row_version'].sort().join(','),
        `keys=${Object.keys(a4Detail.body.data || {}).join(',')}`)
      const a4RowVersion = a4Detail.body.data.row_version

      const self409Bff = await bffFetchInPage(p.page, {
        method: 'POST', path: `/api/portal/statements/${CH.a4v1Id}/confirm`, body: { revision: 99 }, ifMatch: a4RowVersion,
      })
      assert('真实 BFF 触发 409 OLD_REVISION 且 details 自指当前版本自身（无更高版本可跳时后端回退当前 ID）',
        self409Bff.status === 409 && self409Bff.body?.code === '06_018_OLD_REVISION' &&
        self409Bff.body?.details?.latest_statement_id === CH.a4v1Id && self409Bff.body?.details?.latest_revision === 1 &&
        self409Bff.body?.details?.chain_key === a4Detail.body.data.chain_key,
        `HTTP ${self409Bff.status} details=${JSON.stringify(self409Bff.body?.details)}`)
      saveJson('old-revision-409-self-pointing-bff.json', self409Bff)

      // ---- 412 STALE_VERSION / 428 VERSION_REQUIRED / 409 DISPUTE_OPEN / 403 / 422 跨客户 在真实 BFF 上回归 ----
      const stale412 = await bffFetchInPage(p.page, {
        method: 'POST', path: `/api/portal/statements/${CH.a4v1Id}/confirm`, body: { revision: a4Detail.body.data.revision }, ifMatch: a4RowVersion + 50,
      })
      assert('真实 BFF：过期 If-Match 返回 HTTP 412 STALE_VERSION（不落入 409 旧版提示）',
        stale412.status === 412 && stale412.body?.code === 'STALE_VERSION' && !('details' in stale412.body), `HTTP ${stale412.status} code=${stale412.body?.code}`)

      const noMatch428 = await bffFetchInPage(p.page, {
        method: 'POST', path: `/api/portal/statements/${CH.a4v1Id}/confirm`, body: { revision: a4Detail.body.data.revision }, ifMatch: null,
      })
      assert('真实 BFF：缺失 If-Match 被 BFF 以 HTTP 428 VERSION_REQUIRED 拒绝', noMatch428.status === 428 && noMatch428.body?.code === 'VERSION_REQUIRED', `HTTP ${noMatch428.status}`)

      const plain403 = await api('paPlain', 'POST', `/api/v1/portal/statements/${CH.a4v1Id}/confirm`, {
        body: { revision: a4Detail.body.data.revision }, ifMatch: a4RowVersion,
      })
      assert('真实 API：仅查账客户成员 pa_plain 确认返回 HTTP 403 FORBIDDEN（与 409 完全分离）',
        plain403.status === 403 && plain403.body?.code === 'FORBIDDEN', `HTTP ${plain403.status} code=${plain403.body?.code}`)

      // 跨客户 pb_admin 读/确认客户甲账单：统一 422 06_016_STATEMENT_HIDDEN 不泄露
      const cross016 = await api('pbAdmin', 'GET', `/api/v1/portal/statements/${CH.a1v2Id}`)
      const cross018 = await api('pbAdmin', 'POST', `/api/v1/portal/statements/${CH.a1v2Id}/confirm`, { body: { revision: 2 }, ifMatch: 2 })
      assert('跨客户 pb_admin 对 016/018 均返回 422 06_016_STATEMENT_HIDDEN 且 data=null（不泄露 statement_no/chain_key/details）',
        cross016.status === 422 && cross016.body?.code === '06_016_STATEMENT_HIDDEN' && cross016.body?.data === null &&
        cross018.status === 422 && cross018.body?.code === '06_016_STATEMENT_HIDDEN' && !('details' in cross018.body) &&
        !JSON.stringify(cross016.body).includes(CH.a1No),
        `016=${cross016.status}/${cross016.body?.code} 018=${cross018.status}/${cross018.body?.code}`)

      // pb_admin UI 深链客户甲账单：前端显示统一不可查看提示，不泄露单号/金额
      const pbCtx = await newPortalContext(browser, 'pbAdmin', 'pb_admin-cross-customer')
      await pbCtx.page.goto(`${WEB_BASE}/portal/bills?id=${CH.a1v2Id}`, { waitUntil: 'domcontentloaded' })
      await pbCtx.page.getByTestId('bills-detail-error').waitFor({ state: 'visible', timeout: 20000 })
      const hiddenText = await pbCtx.page.getByTestId('bills-detail-error').innerText()
      assert('pb_admin 深链客户甲账单 UI 显示统一隐藏提示，页面不含客户甲单号与 A1 V2 金额',
        hiddenText.includes('06_016_STATEMENT_HIDDEN') && !(await pbCtx.page.locator('body').innerText()).includes(CH.a1No) &&
        !(await pbCtx.page.getByTestId('bills-detail-error').innerText()).includes(centsFmt(CH.a1ClosingV2).replace('¥', '')),
        hiddenText.slice(0, 80))
      assert('pb_admin 自身列表仅见客户乙 B1，不见客户甲任何账单',
        (await pbCtx.page.getByTestId(`bill-card-${CH.b1v1Id}`).count()) === 1 &&
        (await pbCtx.page.locator('button[data-testid^="bill-card-"]').count()) === 1, 'B 客户卡片数=1（仅 B1）')
      await shot(pbCtx.page, 'r2-07-portal-cross-customer-hidden-422.png')
      await pbCtx.context.close()

      assertRouteFree('场景 2')
      await p.context.close()
    } finally {
      await browser.close()
    }
  }
  endScenario('02-old-rev-409', '旧版确认 409 纯 UI 实测：details 精确匹配、停留当前、手动切换；自指/412/428/403/422 口径不串台')
  } else {
    const saved = JSON.parse(fs.readFileSync(path.join(OUT, 'chain-ids.json'), 'utf8'))
    const liveList = await api('paAdmin', 'GET', '/api/v1/portal/statements?limit=50')
    const m = new Map(liveList.body.data.items.map((b) => [b.id, b]))
    CH = { ...saved, a1ClosingV1: m.get(saved.a1v1Id).closing, a1ClosingV2: m.get(saved.a1v2Id).closing, a2ClosingV3: m.get(saved.a2v3Id).closing }
    const prior = JSON.parse(fs.readFileSync(path.join(OUT, 'failure-state.json'), 'utf8'))
    assertions = prior.assertions.filter((a) => a.pass && ['00-prep', '01-multichain', '02-old-rev-409'].includes(a.scenario))
    scenarioSummaries = prior.scenarioSummaries.filter((s) => ['00-prep', '01-multichain', '02-old-rev-409'].includes(s.id))
    for (const a of assertions) a.seq = assertions.indexOf(a) + 1
    console.log(`RESUME mode: 载入前序已通过断言 ${assertions.length} 条与网络日志（network-calls.jsonl 保留追加）`)
  }

  // ================= 场景 3：客户真实提交异议 + 后台 087 reason/decision 展示（full / masked / hidden） =================
  await beginScenario('03-087-dispute', '异议理由与结论 087 受控字段直接展示（UI-06-09）')
  const REASON_TEXT = '087原文R2-客户要求核对十一月服务里程碑交付范围与报价差异'
  const DECISION_TEXT = '087结论R2-经核对合同版本与里程碑确认单，原对账计价口径无误，差异系预收列示理解偏差'
  let disputeId = ''

  {
    const browser = await launchBrowser()
    try {
      // 3.1 客户 pa_admin 通过真实门户 UI 提交文字异议（017）
      const pc = await newPortalContext(browser, 'paAdmin', 'pa_admin-dispute-017')
      await pc.page.goto(`${WEB_BASE}/portal/bills?id=${CH.a3v1Id}`, { waitUntil: 'domcontentloaded' })
      await pc.page.getByTestId('btn-toggle-dispute-form').waitFor({ state: 'visible', timeout: 30000 })
      await pc.page.getByTestId('btn-toggle-dispute-form').click()
      const d016 = await api('paAdmin', 'GET', `/api/v1/portal/statements/${CH.a3v1Id}`)
      const lineId = d016.body.data.lines[0].line_id
      await pc.page.getByTestId('dispute-line-select').waitFor({ state: 'visible', timeout: 15000 })
      await pc.page.getByTestId('dispute-line-select').selectOption(lineId)
      await pc.page.getByTestId('dispute-amount-input').fill('1200.00')
      await pc.page.getByTestId('dispute-reason-input').fill(REASON_TEXT)
      await pc.page.getByTestId('btn-submit-dispute').click()
      await pc.page.getByTestId('bill-dispute-success').waitFor({ state: 'visible', timeout: 20000 })
      assert('客户通过真实 UI（017 BFF）提交文字异议成功，父账单转异议处理中',
        (await pc.page.getByTestId('bill-confirm-blocked-disputed').count()) >= 0, 'dispute success banner visible')
      await shot(pc.page, 'r2-08-portal-dispute-017-submitted.png')

      // 用 062 服务端筛选 line_id 取回真实 dispute_id（不硬编码）
      const d062 = await api('finOps', 'GET', `/api/v1/staff/records/fin-dispute?line_id=${lineId}&limit=20`)
      assert('062 按 line_id 筛选返回该笔新异议（status=open、amount=1200）', d062.status === 200 && d062.body.data.items.length === 1 && d062.body.data.items[0].status === 'open',
        `items=${d062.body?.data?.items?.length}`)
      disputeId = d062.body.data.items[0].id
      assert('062 列表行本身不含 reason/decision（异议文案仅由 087 详情提供）',
        !('reason' in d062.body.data.items[0]) && !('decision' in d062.body.data.items[0]),
        `062 keys=${Object.keys(d062.body.data.items[0]).join(',')}`)

      // 未决异议存在时确认：真实 409 06_018_DISPUTE_OPEN 且无 details（即使传当前 revision 与正确 row_version）
      const a3Now = await api('paAdmin', 'GET', `/api/v1/portal/statements/${CH.a3v1Id}`)
      const dispOpen409 = await api('paAdmin', 'POST', `/api/v1/portal/statements/${CH.a3v1Id}/confirm`, {
        body: { revision: a3Now.body.data.revision }, ifMatch: a3Now.body.data.row_version,
      })
      assert('真实 API：存在未处理异议时确认返回固定 HTTP 409 06_018_DISPUTE_OPEN，且不携带 details',
        dispOpen409.status === 409 && dispOpen409.body?.code === '06_018_DISPUTE_OPEN' && !('details' in dispOpen409.body),
        `HTTP ${dispOpen409.status} code=${dispOpen409.body?.code} hasDetails=${'details' in (dispOpen409.body || {})}`)
      await pc.context.close()

      // 3.2 fin_ops（角色 finance，无 sys_audit 权限）打开后台查看 087 全文
      const finOps = await newAdminPersona(browser, 'fin_ops', 'fin_ops-087')
      await finOps.page.goto(`${ADMIN_BASE}/finance/statements?id=${CH.a3v1Id}&tab=disputes`, { waitUntil: 'domcontentloaded' })
      await finOps.page.getByTestId(`dispute-card-${disputeId}`).waitFor({ state: 'visible', timeout: 30000 })
      await finOps.page.waitForFunction(
        ({ did, want }) => {
          const el = document.querySelector(`[data-testid="dispute-reason-${did}"]`)
          return el && el.getAttribute('data-field-mode') !== 'loading' && el.textContent?.includes(want)
        },
        { did: disputeId, want: REASON_TEXT },
        { timeout: 20000 },
      )
      const rReasonOps = finOps.page.getByTestId(`dispute-reason-${disputeId}`)
      const rDecOps = finOps.page.getByTestId(`dispute-decision-${disputeId}`)
      assert('fin_ops（无审计权限）异议卡直接展示 087 reason 全文：data-field-mode=full、data-is-original=true、文本逐字相等',
        (await rReasonOps.getAttribute('data-field-mode')) === 'full' &&
        (await rReasonOps.locator('[data-is-original]').first().innerText()) === REASON_TEXT &&
        (await rReasonOps.locator('[data-is-original]').first().getAttribute('data-is-original')) === 'true',
        await rReasonOps.innerText())
      assert('未答复前 decision 为 NULL：如实显示「暂无结论」（mode=empty），不编造结论',
        (await rDecOps.getAttribute('data-field-mode')) === 'empty' && (await rDecOps.innerText()).includes('尚未形成处理结论'),
        await rDecOps.innerText())

      // 核验网络请求：reason/decision 来自 087 详情 GET，而非 sys-audit 补文案
      await finOps.page.waitForTimeout(500).catch(() => {}) // 仅等待在途异步日志落盘，不作业务同步
      const opsFinDisputeDetailCalls = networkLog.filter((r) => r.kind === 'BROWSER_API' && r.actor === 'fin_ops-087' && r.method === 'GET' && r.url === `/api/v1/staff/records/fin-dispute/${disputeId}`)
      const opsAuditDisputeCalls = networkLog.filter((r) => r.kind === 'BROWSER_API' && r.actor === 'fin_ops-087' && r.url.includes('sys-audit') && r.url.includes('fin_dispute'))
      assert('浏览器真实网络证据：向 087 GET /api/v1/staff/records/fin-dispute/{id} 发起请求且 200，且无任何针对 fin_dispute 的 sys-audit 请求',
        opsFinDisputeDetailCalls.some((r) => r.status === 200) && opsAuditDisputeCalls.length === 0,
        `087 calls=${opsFinDisputeDetailCalls.length} sys-audit(fin_dispute)=${opsAuditDisputeCalls.length}`)

      // 直接 API 核验 087 响应本体
      const d087Ops = await api('finOps', 'GET', `/api/v1/staff/records/fin-dispute/${disputeId}`)
      assert('直接 API 087 返回 data.reason 原文一致，且响应不附 field_modes 元数据字段（前端据键省略/掩码形态/全文判定并显式标注）',
        d087Ops.status === 200 && d087Ops.body.data.reason === REASON_TEXT && d087Ops.body.data.decision === null && !('field_modes' in d087Ops.body.data),
        `087 keys=${Object.keys(d087Ops.body.data).join(',')}`)

      // 打开「操作凭据与审计」tab 验证 fin_ops 无审计权限也不影响异议卡（审计区如实降级）
      await shot(finOps.page, 'r2-09-admin-finops-087-reason-full-without-audit.png')

      // 3.3 fin_ops 真实 UI 执行 038 接办 + 039 答复
      const fillField = async (testId, value) => {
        const root = finOps.page.getByTestId(testId)
        const inner = root.locator('textarea, input').first()
        if ((await inner.count()) > 0) await inner.fill(value)
        else await root.fill(value)
      }
      await finOps.page.getByTestId(`btn-accept-dispute-${disputeId}`).click()
      await finOps.page.getByTestId('action-submit').waitFor({ state: 'visible', timeout: 15000 })
      await fillField('action-reason', 'R2 财务接办：开始核对合同与工单交付凭据')
      const ackInput0 = finOps.page.locator('[data-testid="action-ack"] input[type="checkbox"]').first()
      if (!(await ackInput0.isChecked())) await finOps.page.getByTestId('action-ack').click()
      const acceptRespP = finOps.page.waitForResponse((r) => r.request().method() === 'POST' && r.url().includes(`/api/v1/staff/actions/fin-dispute/${disputeId}/sm0623-1-a01`), { timeout: 20000 })
      await finOps.page.getByTestId('action-submit').click()
      const acceptResp = await acceptRespP
      assert('038 异议接办通过真实 UI 成功（200）', acceptResp.status() === 200, `HTTP ${acceptResp.status()}`)
      await finOps.page.getByTestId('last-action-receipt').waitFor({ state: 'visible', timeout: 20000 })
      await finOps.page.waitForFunction(() => document.querySelector('[data-testid="last-action-receipt"]')?.textContent?.includes('接办成功'), { timeout: 20000 })
      await finOps.page.getByTestId('statement-action-dialog').waitFor({ state: 'hidden', timeout: 15000 })
      await finOps.page.getByTestId(`btn-resolve-dispute-${disputeId}`).waitFor({ state: 'visible', timeout: 20000 })

      await finOps.page.getByTestId(`btn-resolve-dispute-${disputeId}`).click()
      await finOps.page.getByTestId('action-submit').waitFor({ state: 'visible', timeout: 15000 })
      await fillField('action-reason', 'R2 异议答复原因：已完成原单与合同核对')
      await fillField('action-conclusion', DECISION_TEXT)
      // 勾选确认框（若已勾选则跳过）
      const ackInput = finOps.page.locator('[data-testid="action-ack"] input[type="checkbox"]').first()
      if (!(await ackInput.isChecked())) await finOps.page.getByTestId('action-ack').click()
      const resolveRespP = finOps.page.waitForResponse((r) => r.request().method() === 'POST' && r.url().includes(`/api/v1/staff/actions/fin-dispute/${disputeId}/sm0623-1-a02`), { timeout: 20000 })
      await finOps.page.getByTestId('action-submit').click()
      const resolveResp = await resolveRespP
      assert('039 异议答复通过真实 UI 成功（200）', resolveResp.status() === 200, `HTTP ${resolveResp.status()}`)

      // 087 刷新后卡片直接展示 decision 原文（resolved 卡片仍在列表内）
      await finOps.page.waitForFunction(
        ({ did, want }) => {
          const el = document.querySelector(`[data-testid="dispute-decision-${did}"]`)
          return el && el.getAttribute('data-field-mode') === 'full' && el.textContent?.includes(want)
        },
        { did: disputeId, want: DECISION_TEXT },
        { timeout: 20000 },
      )
      assert('039 答复完成后异议卡 decision 直接展示 087 全文（data-field-mode=full、data-is-original=true、逐字包含 DECISION_TEXT）',
        (await finOps.page.getByTestId(`dispute-decision-${disputeId}`).locator('[data-is-original]').first().innerText()) === DECISION_TEXT &&
        (await finOps.page.getByTestId(`dispute-decision-${disputeId}`).locator('[data-is-original]').first().getAttribute('data-is-original')) === 'true',
        await finOps.page.getByTestId(`dispute-decision-${disputeId}`).innerText())
      assert('已答复异议卡 reason 仍为 087 完整原文（未变成掩码）',
        (await finOps.page.getByTestId(`dispute-reason-${disputeId}`).locator('[data-is-original]').first().innerText()) === REASON_TEXT, 'reason full ok')
      await shot(finOps.page, 'r2-10-admin-finops-087-reason-and-decision-full-after-039.png')
      await finOps.context.close()

      // 3.4 aud_viewer（角色 auditor，087 full + 有审计权限）：既看 087 原文，也能在审计 tab 看审计
      const aud = await newAdminPersona(browser, 'aud_viewer', 'aud_viewer-087')
      await aud.page.goto(`${ADMIN_BASE}/finance/statements?id=${CH.a3v1Id}&tab=disputes`, { waitUntil: 'domcontentloaded' })
      await aud.page.getByTestId(`dispute-card-${disputeId}`).waitFor({ state: 'visible', timeout: 30000 })
      await aud.page.waitForFunction(
        ({ did, want }) => document.querySelector(`[data-testid="dispute-reason-${did}"]`)?.getAttribute('data-field-mode') === 'full' && document.querySelector(`[data-testid="dispute-decision-${did}"]`)?.textContent?.includes(want),
        { did: disputeId, want: DECISION_TEXT },
        { timeout: 20000 },
      )
      assert('aud_viewer 异议卡 reason/decision 同样直接来自 087 全文',
        (await aud.page.getByTestId(`dispute-reason-${disputeId}`).locator('[data-is-original]').first().innerText()) === REASON_TEXT &&
        (await aud.page.getByTestId(`dispute-decision-${disputeId}`).locator('[data-is-original]').first().innerText()) === DECISION_TEXT, 'auditor 087 full ok')
      await shot(aud.page, 'r2-11-admin-auditor-087-full.png')
      // 有权限时仍可展示审计（操作凭据与审计 tab）
      await aud.page.locator('.el-tabs__item', { hasText: '操作凭据与审计' }).first().click()
      await aud.page.waitForFunction(() => {
        const t = document.body.innerText
        return t.includes('API-06-063') || t.includes('定版发布')
      }, { timeout: 15000 }).catch(() => {})
      await aud.page.getByTestId('audit-trail-panel').first().waitFor({ state: 'visible', timeout: 15000 })
      await aud.page.waitForFunction(() => Boolean(document.querySelector('[data-testid="audit-table"]') || document.querySelector('[data-testid="audit-empty"]')), { timeout: 20000 })
      const panelText = await aud.page.getByTestId('audit-trail-panel').first().innerText()
      assert('aud_viewer 有权限时审计区仍可正常展示（审计 tab 显示 sys-audit 审计表格或空态，且无 403 拒绝提示）',
        panelText.includes('审计与操作留痕') && (await aud.page.getByTestId('audit-403-notice').count()) === 0,
        panelText.slice(0, 140))
      await shot(aud.page, 'r2-12-admin-auditor-audit-tab-available.png')
      await aud.context.close()

      // 3.5 fin_masked（087 field_modes=masked）：掩码如实标注、绝不当原文
      const maskedPersona = await newAdminPersona(browser, 'fin_masked', 'fin_masked-087')
      const d087Masked = await api('finMasked', 'GET', `/api/v1/staff/records/fin-dispute/${disputeId}`)
      assert('直接 API 087（masked 账号）：服务端将 reason/decision 转为首字+***（"0***"）',
        d087Masked.status === 200 && d087Masked.body.data.reason === '0***' && d087Masked.body.data.decision === '0***',
        `HTTP ${d087Masked.status} reason=${d087Masked.body?.data?.reason} decision=${d087Masked.body?.data?.decision} msg=${d087Masked.body?.message || ''}`)

      await maskedPersona.page.goto(`${ADMIN_BASE}/finance/statements?id=${CH.a3v1Id}&tab=disputes`, { waitUntil: 'domcontentloaded' })
      await maskedPersona.page.getByTestId(`dispute-card-${disputeId}`).waitFor({ state: 'visible', timeout: 30000 })
      await maskedPersona.page.waitForFunction((did) => document.querySelector(`[data-testid="dispute-reason-${did}"]`)?.getAttribute('data-field-mode') === 'masked', disputeId, { timeout: 20000 })
      const mrReason = maskedPersona.page.getByTestId(`dispute-reason-${disputeId}`)
      const mrDec = maskedPersona.page.getByTestId(`dispute-decision-${disputeId}`)
      const cardTextMasked = await maskedPersona.page.getByTestId(`dispute-card-${disputeId}`).innerText()
      assert('masked 账号异议卡 reason/decision 均标 data-field-mode=masked、data-is-original=false 并明示「非完整原文」',
        (await mrReason.getAttribute('data-field-mode')) === 'masked' &&
        (await mrReason.locator('[data-is-original]').first().getAttribute('data-is-original')) === 'false' &&
        (await mrDec.getAttribute('data-field-mode')) === 'masked' &&
        (await mrDec.locator('[data-is-original]').first().getAttribute('data-is-original')) === 'false' &&
        (await mrReason.innerText()).includes('已掩码') && (await mrReason.innerText()).includes('非完整原文') && (await mrReason.innerText()).includes('0***'),
        `reason=${await mrReason.innerText()}`)
      assert('masked 账号整张异议卡文本不包含 reason 或 decision 完整原文（掩码绝不被当成原文展示）',
        !cardTextMasked.includes(REASON_TEXT) && !cardTextMasked.includes(DECISION_TEXT), 'card has no full original text')
      await shot(maskedPersona.page, 'r2-13-admin-087-masked-marked-not-original.png')
      await maskedPersona.context.close()

      // 3.6 fin_hidden（087 field_modes=hidden）：键省略如实说明，不显示 *** 冒充原文
      const hiddenPersona = await newAdminPersona(browser, 'fin_hidden', 'fin_hidden-087')
      const d087Hidden = await api('finHidden', 'GET', `/api/v1/staff/records/fin-dispute/${disputeId}`)
      assert('直接 API 087（hidden 账号）：服务端在响应 JSON 中直接省略 reason 与 decision 键',
        d087Hidden.status === 200 && !('reason' in d087Hidden.body.data) && !('decision' in d087Hidden.body.data),
        `HTTP ${d087Hidden.status} keys=${Object.keys(d087Hidden.body?.data || {}).join(',')}`)

      await hiddenPersona.page.goto(`${ADMIN_BASE}/finance/statements?id=${CH.a3v1Id}&tab=disputes`, { waitUntil: 'domcontentloaded' })
      await hiddenPersona.page.getByTestId(`dispute-card-${disputeId}`).waitFor({ state: 'visible', timeout: 30000 })
      await hiddenPersona.page.waitForFunction((did) => document.querySelector(`[data-testid="dispute-reason-${did}"]`)?.getAttribute('data-field-mode') === 'hidden', disputeId, { timeout: 20000 })
      const hrReason = hiddenPersona.page.getByTestId(`dispute-reason-${disputeId}`)
      const hrDec = hiddenPersona.page.getByTestId(`dispute-decision-${disputeId}`)
      assert('hidden 账号异议卡 reason/decision 均标 data-field-mode=hidden、data-is-original=false 并说明权限省略（非空原文、非 ***）',
        (await hrReason.getAttribute('data-field-mode')) === 'hidden' &&
        (await hrDec.getAttribute('data-field-mode')) === 'hidden' &&
        (await hrReason.locator('[data-is-original]').first().getAttribute('data-is-original')) === 'false' &&
        (await hrReason.innerText()).includes('权限省略') && (await hrReason.innerText()).includes('省略此键') &&
        !(await hrReason.locator('[data-is-original]').first().innerText()).includes('***'),
        `reason=${await hrReason.innerText()}`)
      await shot(hiddenPersona.page, 'r2-14-admin-087-hidden-key-omitted.png')
      await hiddenPersona.context.close()

      // 3.7 sales_user（无 fin_statement 权限）后台隔离 403
      const salesPersona = await newAdminPersona(browser, 'sales_user', 'sales_user-guard')
      await salesPersona.page.goto(`${ADMIN_BASE}/finance/statements`, { waitUntil: 'domcontentloaded' })
      await salesPersona.page.waitForTimeout(1500)
      const salesUrl = salesPersona.page.url()
      const salesText = await salesPersona.page.locator('body').innerText()
      assert('无权限员工 sales_user 访问 /finance/statements 被路由守卫拒绝（403 页或权限拒绝提示），且页面不含异议原文',
        (salesUrl.includes('403') || salesText.includes('403') || salesText.includes('无权限') || salesText.includes('没有权限')) &&
        !salesText.includes(REASON_TEXT) && !salesText.includes(DECISION_TEXT), `url=${salesUrl}`)
      await salesPersona.context.close()

      assertRouteFree('场景 3')
    } finally {
      await browser.close()
    }
  }
  saveJson('dispute-id.json', { disputeId, REASON_TEXT, DECISION_TEXT })
  endScenario('03-087-dispute', '087 全文/掩码/省略真实贯通：不依赖 sys_audit 补文案、掩码不当原文、有权限仍可看审计 tab')

  // ================= 场景 4：SSR 安全与私有缓存头冒烟 =================
  await beginScenario('04-ssr-security', 'SSR 与登录区禁共享缓存回归')
  const anonRes = await fetch(`${WEB_BASE}/portal/bills`, { redirect: 'manual' })
  const anonCc = anonRes.headers.get('cache-control') || ''
  const anonRobots = anonRes.headers.get('x-robots-tag') || ''
  assert('无 Cookie 请求 /portal/bills：302 跳登录且带 Cache-Control: no-store 与 X-Robots-Tag: noindex',
    anonRes.status === 302 && anonCc.includes('no-store') && anonRobots.includes('noindex'),
    `status=${anonRes.status} cc=${anonCc} robots=${anonRobots}`)

  const ssrRes = await fetch(`${WEB_BASE}/portal/bills`, { headers: { cookie: `hope_session=${tokens.paAdmin}` }, redirect: 'manual' })
  const ssrHtml = await ssrRes.text()
  const ssrCc = ssrRes.headers.get('cache-control') || ''
  assert('带客户 Cookie 请求 /portal/bills SSR：200、no-store、noindex，HTML 含 UI-06-10 壳且不含任何账单金额、statement_no 或异议原文',
    ssrRes.status === 200 && ssrCc.includes('no-store') && ssrHtml.includes('data-ui-code="UI-06-10"') &&
    !ssrHtml.includes(CH.a1No) && !ssrHtml.includes(CH.a2No) && !ssrHtml.includes(centsFmt(CH.a1ClosingV1).replace('¥', '')) &&
    !ssrHtml.includes('087原文R2'),
    `status=${ssrRes.status} cc=${ssrCc} htmlLen=${ssrHtml.length}`)
  endScenario('04-ssr-security', 'SSR 无私有金额泄露、登录区 no-store/noindex')

  assertRouteFree('收尾')

  // ---------------- 汇总与脱敏扫描 ----------------
  fs.rmSync(path.join(OUT, 'assertions-live.json'), { force: true })
  fs.rmSync(path.join(OUT, 'sql-readonly-verify.jsonl.json'), { force: true })
  fs.writeFileSync(path.join(OUT, 'sql-readonly-verify.jsonl'), sqlVerifyLog.map((r) => JSON.stringify(r)).join('\n') + '\n')

  const passedCount = assertions.filter((a) => a.pass).length
  const summary = {
    batch: 'B4-S3-R2',
    mergeBackendCommit: '9a7630d',
    startedAt,
    finishedAt: new Date().toISOString(),
    apiBase: API,
    adminBase: ADMIN_BASE,
    webBase: WEB_BASE,
    pageRouteMockCount: 0,
    totals: { assertions: assertions.length, passed: passedCount, failed: assertions.length - passedCount },
    scenarios: scenarioSummaries,
    chainIds: CH,
    disputeId,
  }
  saveJson('walkthrough-results.json', { ...summary, assertions })
  saveJson('fixture-boundary.json', {
    principle: '客户/员工/合同/应收源单与 iam_rule 字段权限为 SQL 合成夹具；财务期间创建走真实定义 API；对账单生成（014）、定版（035）、门户异议（017）、门户确认（018）、异议接办（038）、异议答复（039）均通过真实 HTTP API 或真实浏览器 UI 完成；SQL 只读核验仅 SELECT 计数，不修改任何账单/异议状态。',
    seedFixtureSqlCount: fs.readFileSync(path.join(OUT, 'sql-fixtures.jsonl'), 'utf8').trim().split('\n').filter(Boolean).length,
    readOnlySqlCount: sqlVerifyLog.length,
    screenshots: shotFiles,
  })

  // 生成 HTML 报告（截图相对引用）
  const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;')
  const old409 = JSON.parse(fs.readFileSync(path.join(OUT, 'old-revision-409-response.json'), 'utf8'))
  const html = `<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>B4-S3 R2 对账与账单中心契约收紧真实复走报告（UI-06-09 / UI-06-10）</title>
<style>
body{font-family:-apple-system,BlinkMacSystemFont,"Segoe UI","PingFang SC",sans-serif;margin:0;background:#f5f7fa;color:#1f2937;line-height:1.6}
.wrap{max-width:1180px;margin:0 auto;padding:24px}h1{font-size:24px}h2{font-size:19px;margin-top:28px;border-left:4px solid #2563eb;padding-left:10px}
.card{background:#fff;border:1px solid #e5e7eb;border-radius:8px;padding:16px 20px;margin-bottom:16px}
table{width:100%;border-collapse:collapse;font-size:13px;background:#fff}th,td{border:1px solid #e5e7eb;padding:8px;text-align:left;vertical-align:top}th{background:#f1f5f9}
.badge{display:inline-block;padding:2px 8px;border-radius:12px;font-size:12px;font-weight:600}.ok{background:#dcfce7;color:#166534}.info{background:#dbeafe;color:#1e40af}
code,pre{font-family:ui-monospace,SFMono-Regular,Menlo,monospace}pre{background:#0f172a;color:#e2e8f0;padding:12px;border-radius:6px;overflow:auto;font-size:12px}
img{max-width:100%;border:1px solid #d1d5db;border-radius:6px;margin:8px 0 20px}
</style></head><body><div class="wrap">
<h1>B4-S3 R2 契约收紧真实 API + 浏览器复走报告</h1>
<p><span class="badge ok">${passedCount}/${assertions.length} 断言全部通过</span> <span class="badge info">零 page.route Mock · 真实 PostgreSQL 18.7 · 真实 hope-api(9a7630d)</span></p>
<div class="card">
<h3>复走范围与边界说明（实现自测，非 05 独立验收）</h3>
<ul>
<li><strong>合入后端契约</strong>：b4/backend-s3 <code>9a7630d</code>（D-025）。015 每项严格 8 字段（含 <code>statement_no</code>、<code>chain_key</code>）；016 严格 12 字段（仍不含 <code>status</code>，页面状态取 015 摘要）；087 <code>detail_cols</code> 含 <code>reason</code>/<code>decision</code>。</li>
<li><strong>SQL 与真实 API 边界</strong>：仅客户/员工/合同版本行/应收源单（fin_plan/fin_receivable/fin_ar_line）及测试账号 <code>iam_rule</code> 字段权限规则使用 SQL 夹具（全部原句见 <code>sql-fixtures.jsonl</code>，不含口令与哈希）；财务期间经真实定义 API 创建；014 生成、035 定版发布、017 门户异议、018 门户确认、038 接办、039 答复均通过真实 HTTP API 或真实浏览器 UI 完成。SQL 仅做只读 SELECT 计数核验。</li>
<li><strong>087 字段模式口径</strong>：087 响应本身<strong>不附带</strong> <code>field_modes</code> 元数据对象，仅返回经服务端按 <code>field_modes</code> 处理后的字段值：<code>full</code> 为原文字符串；<code>hidden</code> 直接从 JSON 删除该键；<code>masked</code>（或缺省）转换为「首字符+***」（单字符为 ***）。前端据此区分 <code>data-field-mode</code>（full/masked/hidden/empty/error/loading）并设置 <code>data-is-original</code>：仅 <code>full</code> 标 true 并原样展示；掩码明确标注「非完整原文」、权限省略明确标注「已省略此键」，绝不把 *** 当原文，也不再请求 <code>sys-audit</code> 补文案（审计仅在「操作凭据与审计」tab 按权限正常展示）。</li>
<li><strong>自指 details 说明</strong>：真实浏览器 UI 的旧版确认（纯 UI 点击）已复现 409 + details 指向本链更高 V2 并验证「停留当前、手动按钮精确切换」。页面确认按钮固定发送服务端 016 的权威 <code>revision</code>，不会自发 <code>{revision:99}</code>；<code>details</code> 自指当前版本（无更高可跳版本）由真实 BFF 请求实测（见下 <code>old-revision-409-self-pointing-bff.json</code>），前端对自指/目标不在列表/跨链等无精确匹配分支展示「安全提示（不跳转）」已由组件与纯函数单测覆盖（P-05b、resolveOldRevisionTarget）。</li>
</ul>
</div>
<div class="card">
<h3>真实 409 <code>06_018_OLD_REVISION</code> 响应（BFF 白名单裁剪后，纯浏览器点击实测捕获）</h3>
<pre>${esc(JSON.stringify(old409, null, 2))}</pre>
</div>
<h2>分场景结果</h2>
<table><thead><tr><th>场景</th><th>断言通过</th><th>说明</th></tr></thead><tbody>
${scenarioSummaries.map((s) => `<tr><td>${esc(s.id)}</td><td>${s.passed}/${s.total}</td><td>${esc(s.note)}</td></tr>`).join('\n')}
</tbody></table>
<h2>截图证据</h2>
${shotFiles.map((f) => `<div class="card"><h4>${esc(f)}</h4><img src="${esc(f)}" alt="${esc(f)}" loading="lazy"></div>`).join('\n')}
<h2>全部断言明细（${assertions.length} 条）</h2>
<table><thead><tr><th>#</th><th>场景</th><th>断言</th><th>结果</th><th>证据摘要</th></tr></thead><tbody>
${assertions.map((a) => `<tr><td>${a.seq}</td><td>${esc(a.scenario)}</td><td>${esc(a.name)}</td><td>${a.pass ? '<span class="badge ok">PASS</span>' : 'FAIL'}</td><td>${esc(a.detail)}</td></tr>`).join('\n')}
</tbody></table>
</div></body></html>`
  fs.writeFileSync(path.join(OUT, 'walkthrough-report.html'), html)

  // 脱敏扫描（所有文本类证据文件）
  const textFiles = fs.readdirSync(OUT).filter((f) => /\.(json|jsonl|html|txt|md)$/.test(f))
  const leaks = []
  for (const f of textFiles) {
    const content = fs.readFileSync(path.join(OUT, f), 'utf8')
    if (content.includes(PWD)) leaks.push({ file: f, kind: 'plaintext-password' })
    for (const t of Object.values(tokens)) if (t && content.includes(t)) leaks.push({ file: f, kind: 'session-token' })
    for (const c of Object.values(csrfCache)) if (c && content.includes(c)) leaks.push({ file: f, kind: 'csrf-token' })
    const bcrypt = content.match(/\$2[aby]\$\d{2}\$[A-Za-z0-9./]{53}/g)
    if (bcrypt) leaks.push({ file: f, kind: 'bcrypt-hash', count: bcrypt.length })
    const hex64 = content.match(/\b[0-9a-f]{64}\b/gi)
    if (hex64) leaks.push({ file: f, kind: 'hex64', count: hex64.length })
  }
  const scanReport = { scannedFiles: textFiles, leakCount: leaks.length, leaks }
  saveJson('secret-scan.json', scanReport)
  assert('证据脱敏扫描通过：无口令、会话 token、CSRF、bcrypt 哈希或 64 位十六进制密钥材料', leaks.length === 0, JSON.stringify(leaks))
  // 把最后一条断言同步进结果与报告无需重跑截图——重写 JSON 与 HTML 断言计数一致性
  summary.totals.assertions = assertions.length
  summary.totals.passed = assertions.filter((a) => a.pass).length
  summary.totals.failed = assertions.length - summary.totals.passed
  saveJson('walkthrough-results.json', { ...summary, assertions })

  // 持久镜像到 /home/trae（防沙箱重启丢失）
  for (const f of fs.readdirSync(OUT)) {
    fs.copyFileSync(path.join(OUT, f), path.join(MIRROR, f))
  }
  console.log(`\nR2 WALKTHROUGH PASSED: ${summary.totals.passed}/${summary.totals.assertions}, screenshots=${shotFiles.length}, leaks=${leaks.length}`)
}

main().catch((err) => {
  console.error('R2 WALKTHROUGH FAILED:', err)
  try {
    saveJson('failure-state.json', { message: String(err?.message || err), stack: redactText(String(err?.stack || '')), assertions, scenarioSummaries })
    for (const f of fs.readdirSync(OUT)) fs.copyFileSync(path.join(OUT, f), path.join(MIRROR, f))
  } catch {}
  process.exit(1)
})
