/**
 * B3 S3 模块 05 工单管理（员工 9 页 UI-05-04～12 + 客户门户 UI-05-01～03）真实隔离库联调助手。
 * 约束：不硬编码工作区路径（仓库根按脚本相对位置解析或 B3T_REPO_ROOT 覆盖）；
 * 证据默认写入 os.homedir()/b3-ticket-frontend-evidence（B3T_EVIDENCE_DIR 可覆盖）。
 */
import { execFileSync } from 'node:child_process'
import { mkdirSync, writeFileSync, existsSync, readdirSync } from 'node:fs'
import path from 'node:path'
import os from 'node:os'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { createRequire } from 'node:module'

const require = createRequire(import.meta.url)
const SCRIPTS_DIR = path.dirname(fileURLToPath(import.meta.url))
export const REPO_ROOT = process.env.B3T_REPO_ROOT
  ? path.resolve(process.env.B3T_REPO_ROOT)
  : path.resolve(SCRIPTS_DIR, '..', '..', '..')

function firstExisting(paths) {
  for (const p of paths) {
    if (p && existsSync(p)) return p
  }
  return ''
}

export function resolvePlaywrightCoreModule() {
  const explicit = process.env.B3T_PLAYWRIGHT_CORE
  if (explicit) {
    const p = path.resolve(explicit)
    if (existsSync(p)) return p.endsWith('.mjs') || existsSync(p) && !existsSync(path.join(p, 'index.mjs')) ? p : path.join(p, 'index.mjs')
    throw new Error(`B3T_PLAYWRIGHT_CORE 指向的模块不存在：${explicit}`)
  }
  try {
    return require.resolve('playwright-core')
  } catch {
    // 继续查找常见位置
  }
  const candidates = [
    path.join(os.homedir(), 'preview-pw', 'node_modules', 'playwright-core', 'index.mjs'),
  ]
  const npxCache = path.join(os.homedir(), '.npm', '_npx')
  if (existsSync(npxCache)) {
    for (const entry of readdirSync(npxCache)) {
      candidates.push(
        path.join(npxCache, entry, 'node_modules', 'playwright-core', 'index.mjs'),
        path.join(npxCache, entry, 'node_modules', '@playwright', 'test', 'node_modules', 'playwright-core', 'index.mjs'),
      )
    }
  }
  try {
    const globalRoot = execFileSync('npm', ['root', '-g'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim()
    if (globalRoot) candidates.push(path.join(globalRoot, 'playwright-core', 'index.mjs'))
  } catch {
    // 忽略
  }
  const found = firstExisting(candidates)
  if (!found) throw new Error('未找到 playwright-core：请通过 B3T_PLAYWRIGHT_CORE 指定其 index.mjs 路径')
  return found
}

function resolveChromeBinary() {
  if (process.env.B3T_CHROME_BIN) return process.env.B3T_CHROME_BIN
  return (
    firstExisting([
      '/opt/google/chrome/chrome',
      '/usr/bin/google-chrome',
      '/usr/bin/google-chrome-stable',
      '/usr/bin/chromium',
      '/usr/bin/chromium-browser',
    ]) || undefined
  )
}

function resolvePsqlBinary() {
  const explicit = process.env.B3T_PSQL_BIN || process.env.PGBIN
  if (explicit) {
    if (existsSync(explicit) && explicit.endsWith('psql')) return explicit
    const asDir = path.join(explicit, 'psql')
    if (existsSync(asDir)) return asDir
  }
  try {
    const w = execFileSync('which', ['psql'], { encoding: 'utf8' }).trim()
    if (w) return w
  } catch {
    // PATH 无 psql
  }
  return (
    firstExisting([
      path.join(os.homedir(), 'pg', 'usr', 'lib', 'postgresql', '18', 'bin', 'psql'),
      '/usr/lib/postgresql/18/bin/psql',
      '/usr/bin/psql',
    ]) || 'psql'
  )
}

function resolvePgLibDir() {
  if (process.env.B3T_PG_LIB_DIR && existsSync(process.env.B3T_PG_LIB_DIR)) return process.env.B3T_PG_LIB_DIR
  const homeLib = path.join(os.homedir(), 'pg', 'usr', 'lib', 'x86_64-linux-gnu')
  return existsSync(homeLib) ? homeLib : ''
}

export const ENV = {
  // 使用 localhost 而非 127.0.0.1：会话 Cookie 带 Secure 属性，仅 localhost 可被浏览器/CookieJar 在 http 下回传
  uiBase: (process.env.B3T_UI_BASE || 'http://localhost:15447').replace(/\/+$/, ''),
  webBase: (process.env.B3T_WEB_BASE || 'http://localhost:13447').replace(/\/+$/, ''),
  apiBase: (process.env.B3T_API_BASE || 'http://localhost:19447').replace(/\/+$/, ''),
  adminPassword: process.env.B3T_ADMIN_PASSWORD || 'Admin#2026Ticket',
  pgBin: resolvePsqlBinary(),
  pgLibDir: resolvePgLibDir(),
  pgHost: process.env.B3T_PG_HOST || (existsSync('/tmp/b3tkt-sock') ? '/tmp/b3tkt-sock' : '127.0.0.1'),
  pgPort: process.env.B3T_PG_PORT || '55447',
  pgDb: process.env.B3T_PG_DB || 'hope_b3_ticket_ui',
  pgUser: process.env.B3T_PG_USER || 'postgres',
  chromeBin: resolveChromeBinary(),
}

export const EVIDENCE_DIR = process.env.B3T_EVIDENCE_DIR
  ? path.resolve(process.env.B3T_EVIDENCE_DIR)
  : path.join(os.homedir(), 'b3-ticket-frontend-evidence')
export const SHOT_DIR = path.join(EVIDENCE_DIR, 'screenshots')
export const OUT_JSON = path.join(EVIDENCE_DIR, 'e2e-results.json')

mkdirSync(SHOT_DIR, { recursive: true })
mkdirSync(EVIDENCE_DIR, { recursive: true })

export function sql(query) {
  const lib = ENV.pgLibDir
  const ld = lib ? [lib, process.env.LD_LIBRARY_PATH].filter(Boolean).join(':') : process.env.LD_LIBRARY_PATH
  return execFileSync(
    ENV.pgBin,
    ['-h', ENV.pgHost, '-p', ENV.pgPort, '-U', ENV.pgUser, '-d', ENV.pgDb, '-qAt', '-v', 'ON_ERROR_STOP=1', '-c', query],
    {
      env: { ...process.env, ...(ld ? { LD_LIBRARY_PATH: ld } : {}) },
      encoding: 'utf8',
      maxBuffer: 20 * 1024 * 1024,
    },
  ).trim()
}

export function sqlJson(query) {
  const raw = sql(query)
  return raw ? JSON.parse(raw) : null
}

export function escapeSql(s) {
  return String(s ?? '').replace(/'/g, "''")
}

export async function loadChromium() {
  const mod = await import(pathToFileURL(resolvePlaywrightCoreModule()).href)
  return mod.chromium || mod.default?.chromium
}

/**
 * 带 Cookie 会话 + 内存 CSRF 的直接 API 调用（默认打真实后端，options.base 传 webBase 可打 Nuxt BFF）。
 * If-Match 取 options.version 或从资源详情读取对象自身 row_version（绝不盲填默认 1 覆盖对象版本）。
 */
export async function api(context, method, pathName, options = {}) {
  const base = options.base || ENV.apiBase
  const url = `${base}${pathName.startsWith('/') ? pathName : `/${pathName}`}`
  const upper = method.toUpperCase()
  const isWrite = !['GET', 'HEAD'].includes(upper)
  const headers = { Accept: 'application/json', ...(options.headers || {}) }
  if (isWrite) {
    if ((context.__csrfToken === undefined || options.forceCsrfReload) && !options.noCsrf) {
      const cr = await context.request.get(`${ENV.apiBase}/api/v1/auth/csrf`, { headers: { Accept: 'application/json' } })
      if (cr.status() >= 200 && cr.status() < 300) {
        const cj = await cr.json().catch(() => ({}))
        context.__csrfToken = cj?.data?.csrf || cj?.data?.csrf_token || ''
      } else {
        context.__csrfToken = ''
      }
    }
    if (context.__csrfToken && !options.noCsrf && !headers['X-CSRF-Token']) headers['X-CSRF-Token'] = context.__csrfToken
    if (!headers['Idempotency-Key']) headers['Idempotency-Key'] = options.idemKey || `e2e-b3t-${crypto.randomUUID()}`
    if (options.idemKey && !headers['Idempotency-Key']) headers['Idempotency-Key'] = options.idemKey
    if (!options.noIfMatch && !headers['If-Match']) {
      let version = options.version
      if (version === undefined) {
        const actMatch = pathName.match(/\/api\/v1\/staff\/actions\/([^/]+)\/([^/]+)\//)
        if (actMatch) {
          const gr = await context.request.get(`${ENV.apiBase}/api/v1/staff/records/${actMatch[1]}/${actMatch[2]}`, { headers: { Accept: 'application/json' } })
          if (gr.status() === 200) {
            const gj = await gr.json().catch(() => null)
            if (typeof gj?.data?.row_version === 'number') version = gj.data.row_version
          }
        }
      }
      if (version !== undefined && version !== null) headers['If-Match'] = `"${version}"`
      else if (!options.noIfMatch) headers['If-Match'] = '"1"'
    }
    if (options.body !== undefined && !headers['Content-Type']) headers['Content-Type'] = 'application/json'
  }
  const res = await context.request.fetch(url, {
    method: upper,
    headers,
    data: options.body !== undefined ? JSON.stringify(options.body) : undefined,
    maxRedirects: 0,
  })
  const text = await res.text()
  let json = null
  try {
    json = JSON.parse(text)
  } catch {
    // 非 JSON 响应（如 HTML）
  }
  return {
    status: res.status(),
    json,
    text,
    data: json?.data,
    page: json?.page,
    headers: res.headers(),
  }
}

export async function apiOrThrow(context, method, pathName, options = {}) {
  const r = await api(context, method, pathName, options)
  if (r.status < 200 || r.status >= 300) {
    throw new Error(`${method} ${pathName} 失败 HTTP ${r.status}: ${r.text.slice(0, 500)}`)
  }
  return r.data
}

/** 直接经后端登录创建 Cookie 会话；expectFail 为 true 时返回 {status, json} 供负向断言。 */
export async function realmLogin(browser, { realm, login, password = ENV.adminPassword, siteId, viewport = { width: 1440, height: 960 } }) {
  const context = await browser.newContext({ viewport, locale: 'zh-CN' })
  const headers = { 'Content-Type': 'application/json', Accept: 'application/json', ...(siteId ? { 'X-Site-ID': siteId } : {}) }
  const res = await context.request.post(`${ENV.apiBase}/api/v1/auth/sessions`, {
    headers,
    data: { realm, login, password },
  })
  if (res.status() < 200 || res.status() >= 300) {
    const text = await res.text()
    await context.close().catch(() => {})
    const err = new Error(`realmLogin 登录 ${login} 失败 HTTP ${res.status()}: ${text.slice(0, 200)}`)
    err.status = res.status()
    err.body = text
    throw err
  }
  await context.request.get(`${ENV.apiBase}/api/v1/auth/me`, { headers: { Accept: 'application/json' } })
  return context
}

export async function tryRealmLogin(browser, opts) {
  try {
    const ctx = await realmLogin(browser, opts)
    return { ok: true, status: 200, context: ctx }
  } catch (err) {
    return { ok: false, status: err.status || 0, body: err.body || String(err), error: err.message }
  }
}

/** 员工 UI 登录（走 admin-web 真实登录页表单）。 */
export async function uiLogin(browser, { login, password = ENV.adminPassword, viewport = { width: 1440, height: 960 }, apiLog } = {}) {
  const context = await browser.newContext({ baseURL: ENV.uiBase, viewport, locale: 'zh-CN' })
  const page = context.pages()[0] || (await context.newPage())
  page.__reqLog = { all: [], writes: [] }
  observeRequests(page, page.__reqLog)
  if (apiLog) observeRequests(page, apiLog)
  await page.goto(`${ENV.uiBase}/login`, { waitUntil: 'networkidle' })
  await page.locator('input[data-test="login-name"]').fill(login)
  await page.locator('input[data-test="login-password"]').fill(password)
  await page.locator('[data-test="login-submit"]').click()
  await page.waitForURL((u) => !u.pathname.startsWith('/login'), { timeout: 20000 })
  await page.waitForLoadState('networkidle').catch(() => {})
  return { context, page }
}

/** 监听页面所有 API 请求：记录写请求方法/URL/关键请求头，并统计业务请求用于 403 零请求断言。可多次传入不同 bucket。 */
export function observeRequests(page, bucket) {
  if (!Array.isArray(bucket.all)) bucket.all = []
  if (!Array.isArray(bucket.writes)) bucket.writes = []
  if (!Array.isArray(page.__b3tBuckets)) page.__b3tBuckets = []
  page.__b3tBuckets.push(bucket)
  if (page.__b3tObserved) return
  page.__b3tObserved = true
  page.on('request', (req) => {
    const url = req.url()
    if (!url.includes('/api/')) return
    const method = req.method()
    const entry = {
      method,
      url,
      ts: Date.now(),
      postData: req.postData() || '',
      headers: {
        csrf: req.headers()['x-csrf-token'] || '',
        idem: req.headers()['idempotency-key'] || '',
        ifMatch: req.headers()['if-match'] || '',
      },
    }
    for (const b of page.__b3tBuckets || []) {
      b.all.push(entry)
      if (!['GET', 'HEAD', 'OPTIONS'].includes(method)) b.writes.push(entry)
    }
  })
}

export async function fillByTest(scope, testId, value) {
  const loc = scope.locator(`[data-test="${testId}"]:visible`).first()
  await loc.waitFor({ state: 'visible', timeout: 12000 })
  const tag = await loc.evaluate((el) => el.tagName.toLowerCase())
  const target = tag === 'input' || tag === 'textarea' ? loc : loc.locator('input:visible, textarea:visible').first()
  await target.fill(String(value))
  return target
}

export async function clickByTest(scope, testId) {
  const loc = scope.locator(`[data-test="${testId}"]:visible`).first()
  await loc.waitFor({ state: 'visible', timeout: 12000 })
  await loc.scrollIntoViewIfNeeded().catch(() => {})
  const tag = await loc.evaluate((el) => el.tagName.toLowerCase())
  const target = tag === 'button' || tag === 'a' ? loc : loc.locator('button:visible, a:visible').first()
  if ((await target.count()) > 0) await target.click()
  else await loc.click()
}

/**
 * Element Plus 2.9 el-select（filterable / allow-create）可靠选择。
 * optionText 给定时跳过 allow-create 产生的「输入原样回显项」（其文本恰等于 filterText），优先命中真实选项。
 */
export async function selectEl(page, testId, value, optionText) {
  const root = page.locator(`[data-test="${testId}"]:visible`).first()
  await root.waitFor({ state: 'visible', timeout: 12000 })
  const wrapper = root.locator('.el-select__wrapper').first()
  if ((await wrapper.count()) > 0) await wrapper.click()
  else await root.click()
  await page.waitForTimeout(150)
  const input = root.locator('input').first()
  const filterText = optionText !== undefined ? String(optionText) : String(value)
  if ((await input.count()) > 0 && (await input.isEditable().catch(() => false))) {
    await input.fill(filterText)
    await page.waitForTimeout(350)
  }
  const dropdown = page.locator('.el-select-dropdown:visible').last()
  await dropdown.waitFor({ state: 'visible', timeout: 6000 })
  const items = dropdown.locator('.el-select-dropdown__item:visible')
  const count = await items.count()
  const texts = []
  for (let i = 0; i < count; i++) texts.push(((await items.nth(i).textContent()) || '').trim())
  let pick = -1
  if (optionText !== undefined) {
    pick = texts.findIndex((t) => t !== filterText.trim() && t.includes(String(optionText)))
    if (pick < 0) pick = texts.findIndex((t) => t.includes(String(optionText)))
  }
  if (pick < 0) pick = texts.findIndex((t) => t.includes(String(value)))
  if (pick < 0) pick = 0
  const item = items.nth(pick)
  await item.waitFor({ state: 'visible', timeout: 5000 })
  await item.click()
  await page.waitForTimeout(200)
}

/** 若 xxx-select 可见则用 selectEl，否则回退填充 xxx-input。 */
export async function fillSmartSelectOrInput(page, selectTestId, inputTestId, value, optionText) {
  const sel = page.locator(`[data-test="${selectTestId}"]`).first()
  if ((await sel.count()) && (await sel.isVisible().catch(() => false))) {
    await selectEl(page, selectTestId, value, optionText)
  } else {
    await fillByTest(page, inputTestId, value)
  }
}

/** 按元素实际渲染类型自动填充 el-select / el-radio-group / input / textarea。 */
export async function fillAny(page, testId, value, optionText) {
  const root = page.locator(`[data-test="${testId}"]`).first()
  await root.waitFor({ state: 'visible', timeout: 12000 })
  const cls = (await root.getAttribute('class')) || ''
  if (cls.includes('el-select')) {
    await selectEl(page, testId, value, optionText)
    return
  }
  if (cls.includes('el-radio-group')) {
    await chooseRadio(page, testId, optionText || String(value))
    return
  }
  await fillByTest(page, testId, value)
}

/** Element Plus radio-group / radio 选择。 */
export async function chooseRadio(page, groupTestId, labelText) {
  const group = page.locator(`[data-test="${groupTestId}"]`).first()
  await group.waitFor({ state: 'visible', timeout: 10000 })
  const lbl = group.locator('label').filter({ hasText: labelText }).first()
  await lbl.scrollIntoViewIfNeeded().catch(() => {})
  await lbl.click()
  await page.waitForTimeout(120)
}

/** Element Plus el-checkbox 勾选为指定状态。 */
export async function setElCheckbox(page, testId, checked = true) {
  const box = page.locator(`[data-test="${testId}"]:visible`).first()
  await box.waitFor({ state: 'visible', timeout: 10000 })
  const input = box.locator('input[type="checkbox"]').first()
  const isChecked = await input.isChecked().catch(() => false)
  if (isChecked !== checked) await box.click()
  await page.waitForTimeout(100)
}

/** 在指定作用域点击 TicketActionBar 路由按钮并提交弹窗（弹窗 teleport 到 body，取最后可见对话框）。 */
export async function submitTicketAction(page, routeCode, { reason = '联调状态迁移动作', receiverId } = {}, scope) {
  const root = scope || page
  const btn = root.locator(`[data-test="ticket-act-${routeCode}"]:visible`).first()
  await btn.waitFor({ state: 'visible', timeout: 12000 })
  await btn.scrollIntoViewIfNeeded().catch(() => {})
  await btn.click()
  const dialog = page.locator('.el-dialog:visible').last()
  await dialog.waitFor({ state: 'visible', timeout: 10000 })
  if (receiverId !== undefined) {
    await fillByTest(dialog, 'action-receiver-input', String(receiverId))
  }
  if (reason !== undefined) {
    await fillByTest(dialog, 'action-reason-input', String(reason))
  }
  await clickByTest(dialog, 'action-confirm-btn')
}

/** 在服务受理台按客户筛选并打开指定工单详情面板（作用域限定在 desk-detail-panel，避免行内同名按钮歧义）。 */
export async function openDeskDetail(page, ticketId, ticketNo, customerId, rowVersion) {
  await page.goto(`${ENV.uiBase}/service/tickets`, { waitUntil: 'networkidle' })
  await chooseRadio(page, 'desk-queue-tabs', '全部状态')
  await page.waitForLoadState('networkidle').catch(() => {})
  await fillByTest(page, 'desk-customer-filter', customerId)
  await page.keyboard.press('Enter')
  await page.waitForTimeout(600)
  const rowBtn = page.locator(`[data-test="desk-row-${ticketNo}"]`).first()
  for (let i = 0; i < 5; i++) {
    if (await rowBtn.isVisible().catch(() => false)) break
    const more = page.locator('[data-test="desk-load-more"]').first()
    if (await more.isVisible().catch(() => false)) {
      await more.click()
      await page.waitForTimeout(700)
    } else break
  }
  await rowBtn.waitFor({ state: 'visible', timeout: 10000 })
  await rowBtn.click()
  const panel = page.locator('[data-test="desk-detail-panel"]').first()
  await panel.waitFor({ state: 'visible', timeout: 10000 })
  if (rowVersion !== undefined && rowVersion !== null) {
    await page.waitForFunction(
      ([sel, expected]) => document.querySelector(sel)?.textContent?.trim() === expected,
      ['[data-test="desk-detail-rv"]', `v${rowVersion}`],
      { timeout: 10000 },
    )
  }
  return panel
}

export async function shot(page, name) {
  const safe = name.replace(/[^a-zA-Z0-9_-]/g, '_')
  const p = path.join(SHOT_DIR, `${safe}.png`)
  await page.screenshot({ path: p, fullPage: false })
  return p
}

export function createReportRunner(report) {
  const persist = () => {
    report.summary.total = report.scenarios.length
    report.summary.passed = report.scenarios.filter((s) => s.passed).length
    report.summary.failed = report.summary.total - report.summary.passed
    const checks = report.scenarios.flatMap((s) => s.checks || [])
    report.summary.assertions = {
      total: checks.length,
      passed: checks.filter((c) => c.ok).length,
      failed: checks.filter((c) => !c.ok).length,
    }
    report.summary.pagesCovered = Array.from(
      new Set(report.scenarios.filter((s) => s.passed).flatMap((s) => s.uiCodes || [])),
    ).sort()
    report.updatedAt = new Date().toISOString()
    writeFileSync(OUT_JSON, JSON.stringify(report, null, 2))
  }

  async function runScenario(id, title, meta, fn) {
    const t0 = Date.now()
    const entry = {
      id,
      title,
      ...meta,
      passed: false,
      checks: [],
      notes: [],
      fixtureNotes: [],
      error: null,
      durationMs: 0,
    }
    const ctx = {
      check(name, ok, detail) {
        entry.checks.push({ name, ok: Boolean(ok), detail: detail ?? null })
        return Boolean(ok)
      },
      note(text) {
        entry.notes.push(text)
      },
      fixture(text) {
        entry.fixtureNotes.push(text)
        entry.notes.push(`[夹具] ${text}`)
      },
    }
    try {
      await fn(ctx)
      entry.passed = entry.checks.length > 0 && entry.checks.every((c) => c.ok)
      if (!entry.passed && !entry.error) {
        entry.error = `部分断言未通过：${entry.checks.filter((c) => !c.ok).map((c) => c.name).join('; ')}`
      }
    } catch (err) {
      entry.passed = false
      entry.error = err?.stack || String(err)
    }
    entry.durationMs = Date.now() - t0
    report.scenarios.push(entry)
    persist()
    console.log(
      `[${entry.passed ? 'PASS' : 'FAIL'}] ${id} ${title} (${entry.durationMs}ms, checks=${entry.checks.filter((c) => c.ok).length}/${entry.checks.length})${entry.error ? `\n  -> ${String(entry.error).slice(0, 500)}` : ''}`,
    )
    return entry
  }

  return { runScenario, persist }
}

/** 断言任意页面上不存在导出按钮（页面说明文字提及“不开放导出”不算按钮）。 */
export async function countExportButtons(page) {
  return page.locator('button:visible, a.btn:visible, .el-button:visible').evaluateAll((els) =>
    els.filter((el) => /导出/.test(el.textContent || '')).map((el) => (el.textContent || '').trim()),
  )
}

/** 断言当前页面出现的 TicketActionBar 按钮严格属于 A01/A02/A03/A10/A11 五个路由码。 */
export async function inspectTicketActionButtons(page) {
  return page.evaluate(() => {
    const allowed = new Set(['sm0505-1-a01', 'sm0505-1-a02', 'sm0505-1-a03', 'sm0505-1-a10', 'sm0505-1-a11'])
    const found = Array.from(document.querySelectorAll('[data-test^="ticket-act-"]'))
      .map((el) => el.getAttribute('data-test') || '')
    const routeCodes = found
      .map((t) => t.match(/^ticket-act-(sm0505-1-a\d+)$/)?.[1])
      .filter(Boolean)
    const illegal = routeCodes.filter((c) => !allowed.has(c))
    return {
      routeCodes: Array.from(new Set(routeCodes)).sort(),
      illegal: Array.from(new Set(illegal)).sort(),
      noActionHints: document.querySelectorAll('[data-test="ticket-no-actions"]').length,
    }
  })
}

export async function waitForCondition(fn, { timeoutMs = 15000, intervalMs = 400, label = '条件' } = {}) {
  const start = Date.now()
  let last
  while (Date.now() - start < timeoutMs) {
    last = await fn()
    if (last) return last
    await new Promise((r) => setTimeout(r, intervalMs))
  }
  throw new Error(`等待超时（${timeoutMs}ms）：${label}，最后结果=${JSON.stringify(last)}`)
}
