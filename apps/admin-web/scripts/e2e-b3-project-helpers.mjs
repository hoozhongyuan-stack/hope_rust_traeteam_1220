/**
 * B3 S2 模块 04 项目交付（UI-04-01～11）真实后端隔离库联调助手。
 * 约束：不硬编码工作区路径（仓库根按脚本相对位置解析或 B3P_REPO_ROOT 覆盖）；证据默认写入
 * 跨沙箱共享目录 /home/trae/b3-project-frontend-evidence（B3P_EVIDENCE_DIR 可覆盖）。
 */
import { execFileSync } from 'node:child_process'
import { mkdirSync, writeFileSync, existsSync, readdirSync, copyFileSync, rmSync } from 'node:fs'
import path from 'node:path'
import os from 'node:os'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { createRequire } from 'node:module'

const require = createRequire(import.meta.url)
const SCRIPTS_DIR = path.dirname(fileURLToPath(import.meta.url))
export const REPO_ROOT = process.env.B3P_REPO_ROOT ? path.resolve(process.env.B3P_REPO_ROOT) : path.resolve(SCRIPTS_DIR, '..', '..', '..')

function firstExisting(paths) {
  for (const p of paths) {
    if (p && existsSync(p)) return p
  }
  return ''
}

export function resolvePlaywrightCoreModule() {
  const explicit = process.env.B3P_PLAYWRIGHT_CORE
  if (explicit) {
    const p = path.resolve(explicit)
    if (existsSync(p)) return p
    const idx = path.join(p, 'index.mjs')
    if (existsSync(idx)) return idx
    throw new Error(`B3P_PLAYWRIGHT_CORE 指向的模块不存在：${explicit}`)
  }
  try {
    return require.resolve('playwright-core')
  } catch {
    // 本地未安装时查 npx 缓存
  }
  const candidates = []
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
  if (!found) throw new Error('未找到 playwright-core：请通过 B3P_PLAYWRIGHT_CORE 指定其 index.mjs 路径')
  return found
}

function resolveChromeBinary() {
  if (process.env.B3P_CHROME_BIN) return process.env.B3P_CHROME_BIN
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
  const explicit = process.env.B3P_PSQL_BIN || process.env.PGBIN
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
  const explicit = process.env.B3P_PG_LIB_DIR
  if (explicit && existsSync(explicit)) return explicit
  const homeLib = path.join(os.homedir(), 'pg', 'usr', 'lib', 'x86_64-linux-gnu')
  if (existsSync(homeLib)) return homeLib
  return ''
}

export const ENV = {
  uiBase: (process.env.B3P_UI_BASE || 'http://localhost:15175').replace(/\/+$/, ''),
  webBase: (process.env.B3P_WEB_BASE || 'http://localhost:13002').replace(/\/+$/, ''),
  apiBase: (process.env.B3P_API_BASE || 'http://localhost:18084').replace(/\/+$/, ''),
  adminLogin: process.env.B3P_ADMIN_LOGIN || 'admin',
  adminPassword: process.env.B3P_ADMIN_PASSWORD || 'Admin#2026B3',
  pgBin: resolvePsqlBinary(),
  pgLibDir: resolvePgLibDir(),
  pgHost: process.env.B3P_PG_HOST || (existsSync('/tmp/b3pfpg-sock') ? '/tmp/b3pfpg-sock' : '127.0.0.1'),
  pgPort: process.env.B3P_PG_PORT || '55436',
  pgDb: process.env.B3P_PG_DB || 'hope_b3_project_ui',
  pgUser: process.env.B3P_PG_USER || 'postgres',
  chromeBin: resolveChromeBinary(),
}

export const OUT_DIR = process.env.B3P_OUT_DIR ? path.resolve(process.env.B3P_OUT_DIR) : path.join(REPO_ROOT, 'artifacts', 'b3-project-frontend')
export const SHOT_DIR = path.join(OUT_DIR, 'screenshots')
export const SHARED_EVIDENCE_DIR = process.env.B3P_EVIDENCE_DIR
  ? path.resolve(process.env.B3P_EVIDENCE_DIR)
  : path.join(os.homedir(), 'b3-project-frontend-evidence')

mkdirSync(SHOT_DIR, { recursive: true })
mkdirSync(SHARED_EVIDENCE_DIR, { recursive: true })

let syncWarned = false
export function syncEvidenceToShared() {
  try {
    const targetShots = path.join(SHARED_EVIDENCE_DIR, 'screenshots')
    mkdirSync(targetShots, { recursive: true })
    const outJson = path.join(OUT_DIR, 'e2e-results.json')
    if (existsSync(outJson)) copyFileSync(outJson, path.join(SHARED_EVIDENCE_DIR, 'e2e-results.json'))
    if (existsSync(SHOT_DIR)) {
      for (const f of readdirSync(SHOT_DIR)) {
        if (f.endsWith('.png')) copyFileSync(path.join(SHOT_DIR, f), path.join(targetShots, f))
      }
    }
  } catch (err) {
    if (!syncWarned) {
      syncWarned = true
      console.warn(`[warn] 同步证据到共享目录失败：${err?.message || err}`)
    }
  }
}

export function resetSharedScreenshots() {
  try {
    const targetShots = path.join(SHARED_EVIDENCE_DIR, 'screenshots')
    mkdirSync(targetShots, { recursive: true })
    for (const f of readdirSync(targetShots)) {
      if (f.endsWith('.png')) rmSync(path.join(targetShots, f), { force: true })
    }
  } catch {
    // 忽略
  }
}

export function sql(query) {
  const lib = ENV.pgLibDir
  const ld = lib ? [lib, process.env.LD_LIBRARY_PATH].filter(Boolean).join(':') : process.env.LD_LIBRARY_PATH
  return execFileSync(
    ENV.pgBin,
    ['-h', ENV.pgHost, '-p', ENV.pgPort, '-U', ENV.pgUser, '-d', ENV.pgDb, '-qAt', '-v', 'ON_ERROR_STOP=1', '-c', query],
    {
      env: { ...process.env, ...(ld ? { LD_LIBRARY_PATH: ld } : {}) },
      encoding: 'utf8',
      maxBuffer: 10 * 1024 * 1024,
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

/** 带 Cookie 会话 + 内存 CSRF 的直接 API 调用；If-Match 可在缺省时从对象详情读取 row_version。 */
export async function api(context, method, pathName, options = {}) {
  const url = `${options.base || ENV.apiBase}${pathName.startsWith('/') ? pathName : `/${pathName}`}`
  const upper = method.toUpperCase()
  const isWrite = !['GET', 'HEAD'].includes(upper)
  const headers = { Accept: 'application/json', ...(options.headers || {}) }
  if (isWrite) {
    if (context.__csrfToken === undefined || options.forceCsrfReload) {
      try {
        const cr = await context.request.get(`${options.base || ENV.apiBase}/api/v1/auth/csrf`, { headers: { Accept: 'application/json' } })
        if (cr.status() >= 200 && cr.status() < 300) {
          const cj = await cr.json().catch(() => ({}))
          context.__csrfToken = cj?.data?.csrf || cj?.data?.csrf_token || cj?.csrf || ''
        } else {
          context.__csrfToken = ''
        }
      } catch {
        context.__csrfToken = ''
      }
    }
    if (context.__csrfToken && !headers['X-CSRF-Token']) headers['X-CSRF-Token'] = context.__csrfToken
    if (!headers['Idempotency-Key']) headers['Idempotency-Key'] = options.idemKey || `e2e-b3pf-${crypto.randomUUID()}`
    if (!options.noIfMatch && !headers['If-Match']) {
      let version = options.version
      if (version === undefined) {
        const actMatch = pathName.match(/\/api\/v1\/staff\/actions\/([^/]+)\/([^/]+)\//)
        if (actMatch) {
          try {
            const gr = await context.request.get(`${options.base || ENV.apiBase}/api/v1/staff/records/${actMatch[1]}/${actMatch[2]}`, { headers: { Accept: 'application/json' } })
            if (gr.status() === 200) {
              const gj = await gr.json().catch(() => null)
              if (typeof gj?.data?.row_version === 'number') version = gj.data.row_version
            }
          } catch {
            // 回退默认 1
          }
        }
      }
      headers['If-Match'] = `"${version ?? 1}"`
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
    // 非 JSON
  }
  return { status: res.status(), json, text, data: json?.data, page: json?.page, headers: res.headers() }
}

export async function apiOrThrow(context, method, pathName, options = {}) {
  const r = await api(context, method, pathName, options)
  if (r.status < 200 || r.status >= 300) throw new Error(`${method} ${pathName} 失败 HTTP ${r.status}: ${r.text.slice(0, 400)}`)
  return r.data
}

/** 员工 UI 登录（走 admin-web 真实登录页）。 */
export async function uiLogin(browser, { login, password = ENV.adminPassword, viewport = { width: 1440, height: 960 } }) {
  const context = await browser.newContext({ baseURL: ENV.uiBase, viewport, locale: 'zh-CN' })
  const page = await context.newPage()
  await page.goto(`${ENV.uiBase}/login`, { waitUntil: 'networkidle' })
  await page.locator('input[data-test="login-name"]').fill(login)
  await page.locator('input[data-test="login-password"]').fill(password)
  await page.locator('[data-test="login-submit"]').click()
  await page.waitForURL((u) => !u.pathname.startsWith('/login'), { timeout: 15000 })
  await page.waitForLoadState('networkidle').catch(() => {})
  return { context, page }
}

/** 直接经后端登录创建 Cookie 会话（员工或客户），供 API 夹具备用/客户中心页面使用。 */
export async function realmContext(browser, { realm, login, password = ENV.adminPassword, siteId, viewport = { width: 1440, height: 960 } }) {
  const context = await browser.newContext({ viewport, locale: 'zh-CN' })
  const headers = { 'Content-Type': 'application/json', Accept: 'application/json', ...(siteId ? { 'X-Site-ID': siteId } : {}) }
  const res = await context.request.post(`${ENV.apiBase}/api/v1/auth/sessions`, { headers, data: { realm, login, password } })
  if (res.status() < 200 || res.status() >= 300) {
    throw new Error(`realmContext 登录 ${login} 失败 HTTP ${res.status()}: ${(await res.text()).slice(0, 200)}`)
  }
  // 预取 CSRF 供写请求使用
  await api(context, 'GET', '/api/v1/auth/me')
  return context
}

export async function fillByTest(scope, testId, value) {
  const loc = scope.locator(`[data-test="${testId}"]`).first()
  await loc.waitFor({ state: 'visible', timeout: 10000 })
  const tag = await loc.evaluate((el) => el.tagName.toLowerCase())
  const target = tag === 'input' || tag === 'textarea' ? loc : loc.locator('input, textarea').first()
  await target.fill(String(value))
}

export async function clickByTest(scope, testId) {
  const loc = scope.locator(`[data-test="${testId}"]`).first()
  await loc.waitFor({ state: 'visible', timeout: 10000 })
  const tag = await loc.evaluate((el) => el.tagName.toLowerCase())
  const target = tag === 'button' ? loc : loc.locator('button').first()
  if ((await target.count()) > 0) await target.click()
  else await loc.click()
}

export async function selectElOption(page, scope, testId, optionText) {
  const root = scope.locator(`[data-test="${testId}"]`).first()
  await root.waitFor({ state: 'visible', timeout: 10000 })
  const wrapper = root.locator('.el-select__wrapper').first()
  if ((await wrapper.count()) > 0) await wrapper.click()
  else await root.click()
  await page.waitForTimeout(250)
  const dropdown = page.locator('.el-select-dropdown:visible').last()
  const item = dropdown.locator('.el-select-dropdown__item').filter({ hasText: optionText }).first()
  await item.waitFor({ state: 'visible', timeout: 5000 })
  await item.click()
  await page.waitForTimeout(150)
}

export async function fillActionDialog(page, scope, { reason, approval, evidence, conclusion } = {}) {
  if (reason !== undefined) await fillByTest(scope, 'b3-reason', reason)
  if (approval !== undefined) await fillByTest(scope, 'b3-approval', approval)
  if (evidence !== undefined) await fillByTest(scope, 'b3-evidence', evidence)
  if (conclusion !== undefined) await fillByTest(scope, 'b3-conclusion', conclusion)
}

export function createReportRunner(report, outJsonPath) {
  async function runScenario(id, title, meta, fn) {
    const t0 = Date.now()
    const entry = { id, title, ...meta, passed: false, checks: [], notes: [], error: null, durationMs: 0 }
    if (!Array.isArray(report.backendDefects)) report.backendDefects = []
    const ctx = {
      check(name, ok, detail) {
        entry.checks.push({ name, ok: Boolean(ok), detail: detail ?? null })
        return Boolean(ok)
      },
      note(text) {
        entry.notes.push(text)
      },
      backendDefect(defect) {
        const item = { scenarioId: id, ...defect }
        report.backendDefects.push(item)
        entry.notes.push(`[缺陷记录 ${defect.code}] ${defect.title}`)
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
    report.summary.total = report.scenarios.length
    report.summary.passed = report.scenarios.filter((s) => s.passed).length
    report.summary.failed = report.summary.total - report.summary.passed
    const checks = report.scenarios.flatMap((s) => s.checks || [])
    report.summary.assertions = {
      total: checks.length,
      passed: checks.filter((c) => c.ok).length,
      failed: checks.filter((c) => !c.ok).length,
    }
    report.updatedAt = new Date().toISOString()
    writeFileSync(outJsonPath, JSON.stringify(report, null, 2))
    syncEvidenceToShared()
    console.log(`[${entry.passed ? 'PASS' : 'FAIL'}] ${id} ${title} (${entry.durationMs}ms)${entry.error ? ` :: ${String(entry.error).slice(0, 220)}` : ''}`)
    return entry
  }
  return runScenario
}

export async function shot(page, name) {
  const p = `${SHOT_DIR}/${name}`
  await page.screenshot({ path: p, fullPage: false })
  return p
}
