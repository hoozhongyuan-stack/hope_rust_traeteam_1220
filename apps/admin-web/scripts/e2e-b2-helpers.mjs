import { execFileSync } from 'node:child_process'
import { mkdirSync, writeFileSync, existsSync, readdirSync, copyFileSync, rmSync } from 'node:fs'
import path from 'node:path'
import os from 'node:os'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { createRequire } from 'node:module'

const require = createRequire(import.meta.url)
const SCRIPTS_DIR = path.dirname(fileURLToPath(import.meta.url))
// 仓库根目录：apps/admin-web/scripts 上溯三级（相对当前脚本，不含任何 /workspace 固定沙箱哈希）
export const REPO_ROOT = process.env.B2_REPO_ROOT
  ? path.resolve(process.env.B2_REPO_ROOT)
  : path.resolve(SCRIPTS_DIR, '..', '..', '..')

function firstExisting(paths) {
  for (const p of paths) {
    if (p && existsSync(p)) return p
  }
  return ''
}

function resolvePsqlBinary() {
  const explicit = process.env.B2_PSQL_BIN || process.env.PGBIN
  if (explicit) {
    // 兼容用户把 PGBIN 设为目录的情况
    if (existsSync(explicit) && explicit.endsWith('psql')) return explicit
    const asDir = path.join(explicit, 'psql')
    if (existsSync(asDir)) return asDir
  }
  try {
    const w = execFileSync('which', ['psql'], { encoding: 'utf8' }).trim()
    if (w) return w
  } catch {
    // PATH 中无 psql 时继续探测常见安装位置
  }
  const homePg = path.join(os.homedir(), 'pg', 'usr', 'lib', 'postgresql', '18', 'bin', 'psql')
  return firstExisting([
    '/usr/lib/postgresql/18/bin/psql',
    '/usr/bin/psql',
    homePg,
    '/usr/lib/postgresql/17/bin/psql',
  ]) || 'psql'
}

function resolvePgLibDir() {
  const explicit = process.env.B2_PG_LIB_DIR
  if (explicit && existsSync(explicit)) return explicit
  const homeLib = path.join(os.homedir(), 'pg', 'usr', 'lib', 'x86_64-linux-gnu')
  if (existsSync(homeLib)) return homeLib
  return ''
}

/** 动态解析 playwright-core（支持 B2_PLAYWRIGHT_CORE 覆盖、本地依赖、$HOME/.npm/_npx 缓存或全局 npm root），不写死哈希目录。 */
export function resolvePlaywrightCoreModule() {
  const explicit = process.env.B2_PLAYWRIGHT_CORE
  if (explicit) {
    const p = path.resolve(explicit)
    if (existsSync(p)) return p
    const idx = path.join(p, 'index.mjs')
    if (existsSync(idx)) return idx
    throw new Error(`B2_PLAYWRIGHT_CORE 指向的模块不存在：${explicit}`)
  }
  try {
    return require.resolve('playwright-core')
  } catch {
    // 本地无 playwright-core 依赖时继续查找 npx 缓存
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
    // 忽略 npm 不可用
  }
  const found = firstExisting(candidates)
  if (!found) {
    throw new Error('未找到 playwright-core：请通过环境变量 B2_PLAYWRIGHT_CORE 指定其 index.mjs 路径（例如 /path/to/node_modules/playwright-core/index.mjs）')
  }
  return found
}

export const playwrightCorePath = resolvePlaywrightCoreModule()
export const chromiumPath = playwrightCorePath // 兼容既有导入名

export async function loadChromium() {
  const mod = await import(pathToFileURL(playwrightCorePath).href)
  return mod.chromium || mod.default?.chromium
}

function resolveChromeBinary() {
  if (process.env.B2_CHROME_BIN) return process.env.B2_CHROME_BIN
  return firstExisting([
    '/opt/google/chrome/chrome',
    '/usr/bin/google-chrome',
    '/usr/bin/google-chrome-stable',
    '/usr/bin/chromium',
    '/usr/bin/chromium-browser',
  ]) || undefined
}

export const ENV = {
  uiBase: process.env.B2_UI_BASE || 'http://127.0.0.1:15173',
  apiBase: process.env.B2_API_BASE || 'http://127.0.0.1:18082',
  adminLogin: process.env.B2_ADMIN_LOGIN || 'admin',
  adminPassword: process.env.B2_ADMIN_PASSWORD || 'Admin#2026B2',
  pgBin: resolvePsqlBinary(),
  pgLibDir: resolvePgLibDir(),
  pgHost: process.env.B2_PG_HOST || (existsSync('/tmp/b2pg-sock') ? '/tmp/b2pg-sock' : '127.0.0.1'),
  pgPort: process.env.B2_PG_PORT || process.env.PGPORT || '55433',
  pgDb: process.env.B2_PG_DB || 'hope_b2_ui',
  pgUser: process.env.B2_PG_USER || 'postgres',
  chromeBin: resolveChromeBinary(),
}

// 结果默认写入当前仓库相对目录（可由 B2_OUT_DIR 覆盖）；同时同步到跨沙箱共享持久目录（默认 /home/trae/b2-admin-evidence，可由 B2_EVIDENCE_DIR 覆盖）
export const OUT_DIR = process.env.B2_OUT_DIR ? path.resolve(process.env.B2_OUT_DIR) : path.join(REPO_ROOT, 'artifacts', 'b2-admin')
export const SHOT_DIR = path.join(OUT_DIR, 'screenshots')
export const SHARED_EVIDENCE_DIR = process.env.B2_EVIDENCE_DIR
  ? path.resolve(process.env.B2_EVIDENCE_DIR)
  : (existsSync('/home/trae') ? '/home/trae/b2-admin-evidence' : path.join(os.homedir(), 'b2-admin-evidence'))

mkdirSync(SHOT_DIR, { recursive: true })

let syncWarned = false
/** 将当前 e2e-results.json 与截图镜像同步到跨沙箱共享证据目录（默认 /home/trae/b2-admin-evidence/），供 05 跨沙箱核验。 */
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
      console.warn(`[warn] 同步证据到共享目录 ${SHARED_EVIDENCE_DIR} 失败：${err?.message || err}`)
    }
  }
}

/** 新一轮 E2E 启动时清理目标共享截图目录中的旧 PNG，保证共享目录截图数与本轮严格一致。 */
export function resetSharedScreenshots() {
  try {
    const targetShots = path.join(SHARED_EVIDENCE_DIR, 'screenshots')
    mkdirSync(targetShots, { recursive: true })
    for (const f of readdirSync(targetShots)) {
      if (f.endsWith('.png')) rmSync(path.join(targetShots, f), { force: true })
    }
  } catch (err) {
    console.warn(`[warn] 清理共享截图目录失败：${err?.message || err}`)
  }
}

export function sql(query) {
  const lib = ENV.pgLibDir
  const ld = lib ? [lib, process.env.LD_LIBRARY_PATH].filter(Boolean).join(':') : process.env.LD_LIBRARY_PATH
  return execFileSync(
    ENV.pgBin,
    ['-h', ENV.pgHost, '-p', ENV.pgPort, '-U', ENV.pgUser, '-d', ENV.pgDb, '-At', '-v', 'ON_ERROR_STOP=1', '-c', query],
    {
      env: { ...process.env, ...(ld ? { LD_LIBRARY_PATH: ld } : {}) },
      encoding: 'utf8',
      maxBuffer: 10 * 1024 * 1024,
    },
  ).trim()
}

export function escapeSql(s) {
  return String(s ?? '').replace(/'/g, "''")
}

/**
 * 带 Cookie 会话 + 内存恢复 CSRF 的上下文 HTTP 调用助手。
 * 自动带 X-CSRF-Token、Idempotency-Key 与 If-Match 版本头（与浏览器前端规则一致）。
 */
export async function api(context, method, path, options = {}) {
  const url = `${ENV.uiBase}${path.startsWith('/') ? path : `/${path}`}`
  const isWrite = !['GET', 'HEAD'].includes(method.toUpperCase())
  const headers = { Accept: 'application/json' }
  if (isWrite) {
    if (context.__csrfToken === undefined || options.forceCsrfReload) {
      try {
        const cr = await context.request.get(`${ENV.uiBase}/api/v1/auth/csrf`, { headers: { Accept: 'application/json' } })
        if (cr.status() >= 200 && cr.status() < 300) {
          const cj = await cr.json().catch(() => ({}))
          context.__csrfToken = cj?.data?.csrf || cj?.data?.csrf_token || cj?.csrf || cj?.csrf_token || ''
        } else {
          // 匿名访客上下文无 hope_session Cookie，服务端 CSRF 中间件仅对带会话 Cookie 的请求强制校验
          context.__csrfToken = ''
        }
      } catch {
        context.__csrfToken = ''
      }
    }
    if (context.__csrfToken) headers['X-CSRF-Token'] = context.__csrfToken
    headers['Idempotency-Key'] = options.idemKey || `e2e-${crypto.randomUUID()}`
    let ifMatchVersion = options.version
    if (ifMatchVersion === undefined && !options.headers?.['If-Match']) {
      let targetResource = null
      let targetId = null
      const actMatch = path.match(/\/api\/v1\/staff\/actions\/([^/]+)\/([^/]+)\//)
      if (actMatch) {
        targetResource = actMatch[1]
        targetId = actMatch[2]
      } else {
        const stageMatch = path.match(/\/api\/v1\/staff\/opportunities\/([^/]+)\/stage$/)
        if (stageMatch) {
          targetResource = 'crm-opportunity'
          targetId = stageMatch[1]
        }
        const transferMatch = path.match(/\/api\/v1\/staff\/customers\/([^/]+)\/transfer$/)
        if (transferMatch) {
          targetResource = 'crm-customer'
          targetId = transferMatch[1]
        }
      }
      if (targetResource && targetId) {
        try {
          const gr = await context.request.get(`${ENV.uiBase}/api/v1/staff/records/${encodeURIComponent(targetResource)}/${encodeURIComponent(targetId)}`, { headers: { Accept: 'application/json' } })
          if (gr.status() === 200) {
            const gj = await gr.json().catch(() => null)
            if (typeof gj?.data?.row_version === 'number') ifMatchVersion = gj.data.row_version
          }
          if (ifMatchVersion === undefined) {
            const lr = await context.request.get(`${ENV.uiBase}/api/v1/staff/records/${encodeURIComponent(targetResource)}`, { headers: { Accept: 'application/json' } })
            if (lr.status() === 200) {
              const lj = await lr.json().catch(() => null)
              const found = (lj?.data?.items || []).find((x) => x.id === targetId)
              if (found && typeof found.row_version === 'number') ifMatchVersion = found.row_version
            }
          }
        } catch {
          // 回退默认 1
        }
      }
    }
    headers['If-Match'] = `"${ifMatchVersion ?? 1}"`
    if (options.body !== undefined) headers['Content-Type'] = 'application/json'
  }
  if (options.publicHost) {
    headers.Host = options.publicHost
    if (isWrite) headers.Origin = options.publicOriginUrl || `http://${options.publicHost}`
  }
  Object.assign(headers, options.headers || {})
  const res = await context.request.fetch(url, {
    method: options.methodOverride || method,
    headers,
    data: options.body !== undefined ? JSON.stringify(options.body) : undefined,
    maxRedirects: 0,
  })
  const text = await res.text()
  let json = null
  try {
    json = JSON.parse(text)
  } catch {
    // 非 JSON（文件流等）
  }
  return { status: res.status(), json, text, data: json?.data, headers: res.headers() }
}

/** 通用逐对象鉴权单条记录读取：后端 484013b 已补齐三类资源的单条 GET，直接读单条接口。 */
export async function getRecordAny(context, resource, id) {
  return apiOrThrow(context, 'GET', `/api/v1/staff/records/${resource}/${id}`)
}

export async function listRecordsAny(context, resource) {
  const r = await apiOrThrow(context, 'GET', `/api/v1/staff/records/${resource}`)
  return r.items || []
}

export async function apiOrThrow(context, method, path, options = {}) {
  const r = await api(context, method, path, options)
  if (r.status < 200 || r.status >= 300) {
    throw new Error(`${method} ${path} 失败 HTTP ${r.status}: ${r.text.slice(0, 400)}`)
  }
  return r.data
}

export async function uiLogin(browser, { realm = 'staff', login, password = ENV.adminPassword, viewport = { width: 1440, height: 960 } }) {
  const context = await browser.newContext({ baseURL: ENV.uiBase, viewport, locale: 'zh-CN' })
  const page = await context.newPage()
  await page.goto(`${ENV.uiBase}/login`, { waitUntil: 'networkidle' })
  if (realm === 'customer') {
    await page.locator('.el-radio-button').filter({ hasText: '客户登录' }).first().click()
    await page.waitForTimeout(150)
  }
  await page.locator('input[data-test="login-name"]').fill(login)
  await page.locator('input[data-test="login-password"]').fill(password)
  await page.locator('[data-test="login-submit"]').click()
  await page.waitForURL((u) => !u.pathname.startsWith('/login'), { timeout: 15000 })
  await page.waitForLoadState('networkidle').catch(() => {})
  return { context, page }
}

/** Element Plus el-input / el-textarea 填充：兼容 data-test 落在外层 div 或原生 input 上。 */
/** 通过 HTTP 登录时携带 X-Site-ID 绑定会话站点（用于 site_operator require_site 范围测试），随后由浏览器真实恢复会话拉取 /auth/me。 */
export async function loginWithSite(browser, { login, password = ENV.adminPassword, siteId, realm = 'staff' }) {
  const context = await browser.newContext({ baseURL: ENV.uiBase, viewport: { width: 1440, height: 960 }, locale: 'zh-CN' })
  const res = await context.request.post(`${ENV.uiBase}/api/v1/auth/sessions`, {
    headers: { 'Content-Type': 'application/json', Accept: 'application/json', ...(siteId ? { 'X-Site-ID': siteId } : {}) },
    data: { realm, login, password },
  })
  if (res.status() < 200 || res.status() >= 300) {
    const t = await res.text()
    throw new Error(`loginWithSite 登录失败 HTTP ${res.status()}: ${t.slice(0, 200)}`)
  }
  const cr = await context.request.get(`${ENV.uiBase}/api/v1/auth/csrf`, { headers: { Accept: 'application/json' } })
  if (cr.status() === 200) {
    const cj = await cr.json().catch(() => ({}))
    context.__csrfToken = cj?.data?.csrf || cj?.data?.csrf_token || ''
  }
  const page = await context.newPage()
  await page.goto(`${ENV.uiBase}/`, { waitUntil: 'networkidle' })
  return { context, page }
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

/** Element Plus 下拉选择：支持普通下拉和 allow-create 输入。 */
export async function selectOption(page, scope, selector, optionText, fallbackType = false) {
  const root = scope.locator(selector).first()
  await root.waitFor({ state: 'visible', timeout: 10000 })
  const isWrapperSelf = await root.evaluate((el) => el.classList.contains('el-select__wrapper'))
  const wrapper = isWrapperSelf ? root : root.locator('.el-select__wrapper').first()
  await wrapper.click({ timeout: 10000 })
  await page.waitForTimeout(300)
  const dropdown = page.locator('.el-select-dropdown:visible').last()
  const item = dropdown.locator('.el-select-dropdown__item').filter({ hasText: optionText })
  if ((await item.count()) > 0) {
    await item.first().click()
    await page.waitForTimeout(150)
    return true
  }
  if (fallbackType) {
    const input = root.locator('input').first()
    await input.fill(optionText)
    await input.press('Enter')
    await page.waitForTimeout(200)
    return true
  }
  await page.keyboard.press('Escape')
  throw new Error(`下拉选项未找到：${optionText}（当前可见选项：${(await dropdown.innerText().catch(() => '')).slice(0, 200)}）`)
}

export async function checkCheckbox(scope, labelOrTest) {
  const byTest = labelOrTest.startsWith('test:') ? scope.locator(`[data-test="${labelOrTest.slice(5)}"]`).first() : scope.locator('.el-checkbox').filter({ hasText: labelOrTest }).first()
  await byTest.click()
  await scope.page?.().waitForTimeout?.(100).catch?.(() => {})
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
        entry.notes.push(`[后端缺陷记录 ${defect.code}] ${defect.title}（详见 report.backendDefects，由 03 修复）`)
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
    report.summary.backendDefectsFound = report.backendDefects.length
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
