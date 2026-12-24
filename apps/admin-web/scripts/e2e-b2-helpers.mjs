import { execFileSync } from 'node:child_process'
import { mkdirSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'

const require = createRequire('/home/trae/.npm/_npx/0b9ff77863cb6e9f/node_modules/@playwright/test/package.json')
// 优先从嵌套完整安装路径加载（本机 npx 缓存结构）
export const chromiumPath = '/home/trae/.npm/_npx/0b9ff77863cb6e9f/node_modules/@playwright/test/node_modules/playwright-core/index.mjs'

export const ENV = {
  uiBase: process.env.B2_UI_BASE || 'http://127.0.0.1:15173',
  apiBase: process.env.B2_API_BASE || 'http://127.0.0.1:18082',
  adminLogin: process.env.B2_ADMIN_LOGIN || 'admin',
  adminPassword: process.env.B2_ADMIN_PASSWORD || 'Admin#2026B2',
  pgBin: process.env.PGBIN || '/home/trae/pg/usr/lib/postgresql/18/bin/psql',
  pgHost: process.env.B2_PG_HOST || '/tmp/b2pg-sock',
  pgPort: process.env.B2_PG_PORT || '55433',
  pgDb: process.env.B2_PG_DB || 'hope_b2_ui',
  pgUser: process.env.B2_PG_USER || 'postgres',
  chromeBin: process.env.B2_CHROME_BIN || '/opt/google/chrome/chrome',
}

export const OUT_DIR = process.env.B2_OUT_DIR || '/workspace/hope_rust_traeteam_1220-e22167td/artifacts/b2-admin'
export const SHOT_DIR = `${OUT_DIR}/screenshots`
mkdirSync(SHOT_DIR, { recursive: true })

export function sql(query) {
  return execFileSync(
    ENV.pgBin,
    ['-h', ENV.pgHost, '-p', ENV.pgPort, '-U', ENV.pgUser, '-d', ENV.pgDb, '-At', '-v', 'ON_ERROR_STOP=1', '-c', query],
    {
      env: { ...process.env, LD_LIBRARY_PATH: '/home/trae/pg/usr/lib/x86_64-linux-gnu' },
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
    headers['If-Match'] = `"${options.version ?? 1}"`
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

const PATCH_ONLY_STATIC_SINGLE = new Set(['cms-domain', 'cms-directory', 'crm-contact'])

/** 通用逐对象鉴权记录读取：避开后端仅绑 PATCH 的静态单条路由（GET 返回 405，台账 B2-FE-G25）。 */
export async function getRecordAny(context, resource, id) {
  if (PATCH_ONLY_STATIC_SINGLE.has(resource)) {
    const r = await apiOrThrow(context, 'GET', `/api/v1/staff/records/${resource}`)
    const found = (r.items || []).find((x) => x.id === id)
    if (!found) throw new Error(`列表中未找到 ${resource}/${id}`)
    return found
  }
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
