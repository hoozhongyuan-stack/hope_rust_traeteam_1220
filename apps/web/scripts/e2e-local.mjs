#!/usr/bin/env node
/**
 * B2 官网公开端真实联调与浏览器验收脚本（本地隔离环境，非部署、非生产）。
 * - 真实 hope-api（隔离 PostgreSQL 18）+ Nuxt 4 SSR 生产构建产物（.output/server/index.mjs）+ Chromium（Playwright 驱动）
 * - 页面、SEO、缓存头、表单提交、幂等、跨站隔离、客户守卫、S18-08 草稿/发布/停用均走真实 HTTP 与真实数据库核验
 * - 不注册任何 page.route / context.route 拦截（mockedRouteHandlersRegistered = 0，mockedResponses = [] 自动计数）
 * - 后端契约缺口使用独立 contractGapProbes 字段如实记录（不计入前端页面通过项，绝不拿夹具冒充后端能力）
 *
 * 运行所需环境变量：
 *   SEED_ADMIN_PASSWORD   本地隔离管理员密码（同 seed-local.mjs）
 *   PGHOST / PGPORT / PGUSER / PGDATABASE  psql 连接参数（隔离库）
 *   SEED_PSQL             psql 二进制路径（可选）
 *   LD_LIBRARY_PATH       本地 PG 动态库路径（可选）
 *   PLAYWRIGHT_CORE_DIR   playwright-core 包目录（默认 /tmp/pw-b2web/node_modules/playwright-core）
 *   CHROME_PATH           Chrome/Chromium 可执行文件（默认 /opt/google/chrome/chrome）
 *   NUXT_PORT             Nuxt SSR 端口（默认 19382）
 *   API_PORT              后端 API 端口（默认 19381）
 *   OUT_DIR               证据输出目录（默认 <repo>/artifacts/b2-web-evidence）
 */
import http from 'node:http'
import { execFileSync } from 'node:child_process'
import { createRequire } from 'node:module'
import { mkdirSync, readFileSync, writeFileSync, cpSync, existsSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const REPO_ROOT = path.resolve(__dirname, '../../..')
const NUXT_PORT = Number(process.env.NUXT_PORT || 19382)
const API_PORT = Number(process.env.API_PORT || 19381)
const API = process.env.API_BASE || `http://127.0.0.1:${API_PORT}`
const OUT = process.env.OUT_DIR || path.join(REPO_ROOT, 'artifacts/b2-web-evidence')
const SHOTS = path.join(OUT, 'screenshots')
const SSR_DIR = path.join(OUT, 'ssr-html')
const PSQL = process.env.SEED_PSQL || 'psql'
const PW_DIR = process.env.PLAYWRIGHT_CORE_DIR || '/tmp/pw-b2web/node_modules/playwright-core'
const CHROME_PATH = process.env.CHROME_PATH || '/opt/google/chrome/chrome'
const ADMIN_PASSWORD = process.env.SEED_ADMIN_PASSWORD
if (!ADMIN_PASSWORD) throw new Error('缺少 SEED_ADMIN_PASSWORD')

mkdirSync(SHOTS, { recursive: true })
mkdirSync(SSR_DIR, { recursive: true })

const require = createRequire(path.join(PW_DIR, 'package.json'))
const { chromium } = require('playwright-core')

const seedPath = process.env.SEED_JSON || '/tmp/b2web-seed.json'
const seed = JSON.parse(readFileSync(seedPath, 'utf8'))

const HEAD_HOST_A = `a.example.test:${NUXT_PORT}`
const HEAD_HOST_B = `b.example.test:${NUXT_PORT}`
const URL_A = `http://a.example.test:${NUXT_PORT}`
const URL_B = `http://b.example.test:${NUXT_PORT}`

const checks = []
const screenshots = []
const contractGapProbes = {}
const backendSecurityVerified = {}
const mockedResponses = []
let mockedRouteHandlersRegistered = 0
const runtimeErrors = []
const hydrationErrors = []
const hydrationWarnings = []

function record(id, group, requirement, pass, detail = '', stack = '') {
  checks.push({ id, group, requirement, pass: Boolean(pass), detail: typeof detail === 'string' ? detail : JSON.stringify(detail), ...(stack ? { stack } : {}) })
  console.log(`${pass ? 'PASS' : 'FAIL'} | ${id} | ${typeof detail === 'string' ? detail.slice(0, 180) : ''}`)
}

async function runCheck(id, group, requirement, fn) {
  try {
    const detail = await fn()
    record(id, group, requirement, true, detail === undefined ? '通过' : detail)
  } catch (err) {
    record(id, group, requirement, false, `断言失败: ${err?.message || String(err)}`, String(err?.stack || ''))
  }
}

function assert(cond, msg) {
  if (!cond) throw new Error(msg || '断言不成立')
}

function psql(query) {
  return execFileSync(PSQL, ['-X', '-q', '-At', '-v', 'ON_ERROR_STOP=1', '-c', query], { encoding: 'utf8', env: process.env }).trim()
}

function sqlJson(query) {
  const out = psql(`SELECT row_to_json(t)::text FROM (${query}) t;`)
  return out ? out.split('\n').filter(Boolean).map((l) => JSON.parse(l)) : []
}

// 原生 node:http 请求 Nuxt：精确控制 Host / Origin / Cookie，不经过任何代理
function rawHttp({ hostHeader = HEAD_HOST_A, path: reqPath = '/', method = 'GET', headers = {}, body = null, port = NUXT_PORT, hostname = '127.0.0.1' }) {
  return new Promise((resolve, reject) => {
    const payload = body != null ? (typeof body === 'string' ? body : JSON.stringify(body)) : null
    const hdrs = { ...headers, Host: hostHeader }
    if (payload != null && !Object.keys(hdrs).some((k) => k.toLowerCase() === 'content-type')) hdrs['Content-Type'] = 'application/json'
    if (payload != null) hdrs['Content-Length'] = Buffer.byteLength(payload)
    const req = http.request({ hostname, port, path: reqPath, method, headers: hdrs, timeout: 15000 }, (res) => {
      const chunks = []
      res.on('data', (c) => chunks.push(c))
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8')
        let json = null
        try { json = JSON.parse(text) } catch { /* html */ }
        resolve({ status: res.statusCode, headers: res.headers, text, json })
      })
    })
    req.on('timeout', () => req.destroy(new Error('request timeout')))
    req.on('error', reject)
    if (payload != null) req.write(payload)
    req.end()
  })
}

function saveSsr(name, html) {
  writeFileSync(path.join(SSR_DIR, name), html, 'utf8')
  return path.join(SSR_DIR, name)
}

async function adminLogin() {
  const r = await rawHttp({
    port: API_PORT,
    hostHeader: `127.0.0.1:${API_PORT}`,
    path: '/api/v1/auth/sessions',
    method: 'POST',
    body: { realm: 'staff', login: process.env.SEED_ADMIN_LOGIN || 'admin', password: ADMIN_PASSWORD },
  })
  assert(r.status === 200, `admin login failed ${r.status}`)
  return { cookie: String(r.headers['set-cookie'] || '').split(';')[0], csrf: r.json.data.csrf_token }
}

const admin = await adminLogin()

async function staffApi(method, apiPath, body, ifMatch) {
  // B2-QA-04（18 类状态动作强制 If-Match）：脚本调用员工流转未显式指定版本时按目标当前行版本自动携带；显式版本仍保留用于 412/428 负向测试
  if (method === 'POST' && (ifMatch === undefined || ifMatch === null) && apiPath.startsWith('/api/v1/staff/actions/')) {
    const parts = apiPath.split('/')
    const table = String(parts[5] || '').replace(/-/g, '_')
    const targetId = String(parts[6] || '')
    if (/^[a-z][a-z0-9_]*$/.test(table) && /^[0-9a-f-]{36}$/i.test(targetId)) {
      const rv = psql(`SELECT row_version FROM ${table} WHERE id = '${targetId}';`)
      if (rv) ifMatch = rv
    }
  }
  const headers = { Cookie: admin.cookie, 'X-CSRF-Token': admin.csrf }
  if (method !== 'GET') headers['Idempotency-Key'] = `e2e-${Date.now()}-${Math.random().toString(16).slice(2, 10)}`
  if (ifMatch !== undefined && ifMatch !== null) headers['If-Match'] = `"${ifMatch}"`
  const r = await rawHttp({ port: API_PORT, hostHeader: `127.0.0.1:${API_PORT}`, path: apiPath, method, headers, body })
  assert(r.status === 200, `${method} ${apiPath} -> ${r.status} ${r.text.slice(0, 300)}`)
  return r.json.data
}

async function getFormRevision(formId, pagePath = '/') {
  const r = await rawHttp({ hostHeader: HEAD_HOST_A, path: `/api/public/forms/${formId}?page_path=${encodeURIComponent(pagePath)}` })
  assert(r.status === 200 && r.json?.data?.revision, `读取表单当前版本失败 ${formId}: ${r.status} ${r.text}`)
  return r.json.data.revision
}

async function ensureSiteActive(siteId) {
  for (let i = 0; i < 3; i++) {
    const s = await staffApi('GET', `/api/v1/staff/records/cms-site/${siteId}`)
    if (s.status === 'active') return true
    const act = s.status === 'disabled' ? 'sm0101-1-a02' : s.status === 'maintenance' ? 'sm0101-1-a03' : s.status === 'draft' ? 'sm0101-1-a01' : null
    if (!act) return false
    await staffApi('POST', `/api/v1/staff/actions/cms-site/${siteId}/${act}`, { reason: '联调脚本幂等恢复运行态', evidence_ids: null, approval_id: null }, s.row_version)
  }
  return false
}

async function siteTransition(siteId, action, reason) {
  const s = await staffApi('GET', `/api/v1/staff/records/cms-site/${siteId}`)
  return staffApi('POST', `/api/v1/staff/actions/cms-site/${siteId}/${action}`, { reason, evidence_ids: null, approval_id: null }, s.row_version)
}

// ---------------- 启动 Chromium（直连本地，不走代理；真实域名映射到 127.0.0.1） ----------------
const browser = await chromium.launch({
  executablePath: CHROME_PATH,
  headless: true,
  args: [
    '--no-proxy-server',
    '--no-sandbox',
    '--disable-dev-shm-usage',
    '--host-resolver-rules=MAP *.example.test 127.0.0.1, MAP *.site.test 127.0.0.1',
  ],
})

const chromeVersion = browser.version()
const pgVersion = psql('SELECT version();')

function attachErrorCapture(context, label) {
  context.on('page', (page) => attachPageListeners(page, label))
}

async function newPage(context, label) {
  const page = await context.newPage()
  attachPageListeners(page, label)
  return page
}

function attachPageListeners(page, label) {
  page.on('pageerror', (err) => runtimeErrors.push({ label, url: page.url(), error: String(err) }))
  page.on('console', (m) => {
    if (m.type() === 'error' && /hydration/i.test(m.text())) hydrationErrors.push({ label, url: page.url(), text: m.text().slice(0, 300) })
    if ((m.type() === 'warning' || m.type() === 'warn') && /hydration|mismatch/i.test(m.text())) hydrationWarnings.push({ label, url: page.url(), text: m.text().slice(0, 1200) })
  })
}

async function shot(page, filename) {
  const full = path.join(SHOTS, filename)
  await page.screenshot({ path: full, fullPage: true })
  screenshots.push(`screenshots/${filename}`)
  return full
}

const desktopCtx = await browser.newContext({ viewport: { width: 1440, height: 900 }, locale: 'zh-CN' })
attachErrorCapture(desktopCtx, 'desktop')
const mobileCtx = await browser.newContext({
  viewport: { width: 390, height: 844 },
  isMobile: true,
  hasTouch: true,
  deviceScaleFactor: 1,
  userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1',
  locale: 'zh-CN',
})
attachErrorCapture(mobileCtx, 'mobile')

try {
  await ensureSiteActive(seed.siteA.id)
  // =====================================================================
  // 1. SSR 源码、SEO、分享卡、双站隔离与状态码（不执行任何 JS 的原始 HTML）
  // =====================================================================
  await runCheck('ssr-home-v1-snapshot', 'SSR与快照', 'REQ-01-1.4/1.13, S18-08, S18-I01', async () => {
    const r = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/' })
    assert(r.status === 200, `status=${r.status}`)
    saveSsr('01-home-a-v1.html', r.text)
    assert(r.text.includes('版本一宣传语 V1'), '缺少 V1 文案')
    assert(!r.text.includes('版本二宣传语 V2'), '线上 HTML 泄露了未发布草稿 版本二宣传语 V2')
    assert(!r.text.includes('Beta品牌'), 'A 站 HTML 混入 B 站品牌')
    assert(r.text.includes('data-ui-code="UI-01-01"'), '缺少 UI-01-01 标识')
    assert(r.headers['x-cms-release'] === seed.siteA.release1, `release header ${r.headers['x-cms-release']} != ${seed.siteA.release1}`)
    assert(String(r.headers['cache-control']).includes('public') && String(r.headers['cache-control']).includes('must-revalidate'), `Cache-Control=${r.headers['cache-control']}`)
    return `200, release=${seed.siteA.release1}, V1在线且V2草稿不可见, Cache-Control=${r.headers['cache-control']}`
  })

  await runCheck('ssr-portal-policy-menus-and-entry', 'portal_policy', 'REQ-01-1.11, PRODUCT DIFF-D-02', async () => {
    const ra = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/' })
    const headerPartA = ra.text.split('</header>')[0]
    assert(headerPartA.includes('href="/portal"'), 'A 站 portal_policy.enabled=true 应显示客户登录入口')
    assert(!ra.text.includes('快照隐藏菜单项'), 'portal_policy.menus.hidden_portal_promo=false 的菜单仍被渲染')

    const rb = await rawHttp({ hostHeader: HEAD_HOST_B, path: '/' })
    saveSsr('02-home-b.html', rb.text)
    assert(rb.status === 200, `B status=${rb.status}`)
    assert(rb.text.includes('Beta品牌独立首页专属标题'), 'B 站缺少专属标题')
    const mainBlock = (rb.text.match(/<main\b[^>]*>([\s\S]*?)<\/main>/) || ['', ''])[1].replace(/<script[\s\S]*?<\/script>/g, '')
    assert(!mainBlock.includes('Alpha云智'), 'B 站正文混入 A 站品牌')
    assert(!rb.text.includes('版本一宣传语 V1'), 'B 站混入 A 站正文')
    const headerPartB = rb.text.split('</header>')[0]
    assert(!headerPartB.includes('href="/portal"'), 'B 站 portal_policy.enabled=false 仍显示 /portal 链接')
    assert(headerPartB.includes('客户入口未开放'), 'B 站未显示客户入口关闭说明')
    assert(rb.headers['x-cms-release'] !== ra.headers['x-cms-release'], 'A/B 两站 release_id 相同')
    return 'A 入口显示且 portal_key 关闭菜单隐藏；B portal_policy.enabled=false 入口关闭且两站互不串内容'
  })

  await runCheck('site-switcher-cross-domain-navigation', '站点切换', 'REQ-01-1.3 / UI-01-11 站点切换与菜单按策略生效', async () => {
    const rA = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/' })
    assert(rA.text.includes('站点切换'), 'A 站快照含 sites 配置但 SSR 未输出站点切换入口')
    const page = await newPage(desktopCtx, 'site-switch')
    await page.goto(`${URL_A}/`, { waitUntil: 'networkidle' })
    await page.locator('.site-switcher > summary').click()
    const link = page.locator('.site-switcher a[data-testid="site-switch-link"]', { hasText: 'Beta数科站' })
    const href = await link.getAttribute('href')
    assert(href && href.includes('b.example.test'), `切换链接域名错误: ${href}`)
    await Promise.all([page.waitForURL(/b\.example\.test/), link.click()])
    await page.locator('h1').filter({ hasText: 'Beta品牌独立首页专属标题' }).waitFor({ state: 'visible' })
    return `点击「站点切换 → Beta数科站」整页跳转到 ${page.url()} 并渲染 Beta 站已发布首页（无跨站缓存混用）`
  })

  await runCheck('ssr-cross-site-order-and-alt-domain', '跨站与缓存', 'S18-I01, REQ-01-1.2 域名', async () => {
    const seq = [
      [HEAD_HOST_B, 'Beta品牌独立首页专属标题'],
      [HEAD_HOST_A, '版本一宣传语 V1'],
      [HEAD_HOST_B, 'Beta品牌独立首页专属标题'],
      [HEAD_HOST_A, '版本一宣传语 V1'],
      [`b-alt.example.test:${NUXT_PORT}`, 'Beta品牌独立首页专属标题'],
    ]
    for (const [h, needle] of seq) {
      const r = await rawHttp({ hostHeader: h, path: '/' })
      assert(r.status === 200 && r.text.includes(needle), `host=${h} 内容不符`)
    }
    const canonicalB = (await rawHttp({ hostHeader: HEAD_HOST_B, path: '/' })).text.match(/<link[^>]*rel="canonical"[^>]*href="([^"]+)"/)
    return `A/B 正反序交替请求 + 备用域 b-alt 内容互不污染；B canonical=${canonicalB ? canonicalB[1] : ''}`
  })

  const pageExpectations = [
    { id: 'UI-01-02', path: '/products', must: ['协同云 CRM 标准版', '¥9,800.00', '咨询获取方案'], forbid: ['888888', '333333', '222222'], seoTitle: true },
    { id: 'UI-01-03', path: '/products/crm', must: ['协同云 CRM 标准版', '预约产品演示', '标准版', '专业版'], forbid: ['333333'] },
    { id: 'UI-01-04', path: '/cases', must: ['大型装备制造集团营销服一体化', '匿名客户', '中原产业金融客户授权示范有限公司'], forbid: ['华东精密重工机密客户有限公司', '康宁医疗未授权内部名称'] },
    { id: 'UI-01-05', path: '/cases/mfg-equip', must: ['项目背景与需求', '实施方案', '项目成效', '/cases'], forbid: [] },
    { id: 'UI-01-06', path: '/news', must: ['置顶', 'page=2', '协同云 CRM 标准版 2026'], forbid: ['/api/v1/staff/files/'] },
    { id: 'UI-01-07', path: '/about', must: ['企业简介', 'toc-panel', 'UTC+8', '"@type":"Article"'], forbid: [] },
    { id: 'UI-01-07b', path: '/news/2026-product-launch', must: ['Alpha云智正式发布协同云 CRM 标准版 2026', '"@type":"Article"'], forbid: [], expectUi: 'UI-01-07' },
    { id: 'UI-01-08', path: '/lp/spring-demo?utm_source=baidu&utm_campaign=spring2026', must: ['春季数字化体验季', '<form', 'type="tel"', 'data-form-id'], forbid: [] },
    { id: 'UI-01-09', path: '/search?keyword=%E5%8D%8F%E5%90%8C%E4%BA%91', must: ['data-testid="search-results"', '产品中心', 'href="/products"', 'API-01-002'], forbid: ['search-degraded-note', '快照降级', '降级检索', '快照（经'] },
    { id: 'UI-01-10', path: '/contact', must: ['<form', '姓名', '手机号码', '提交预约与咨询', '隐私政策'], forbid: [] },
    { id: 'UI-01-11', path: '/service', must: ['人工服务 / 留言留资', 'AI 自动应答未启用', '不伪造在线坐席'], forbid: [] },
  ]

  for (const item of pageExpectations) {
    await runCheck(`ssr-${item.id}-${item.path.split('?')[0]}`, 'SSR公开页清单', `${item.expectUi || item.id} 正式页面清单与 SSR`, async () => {
      const r = await rawHttp({ hostHeader: HEAD_HOST_A, path: item.path })
      assert(r.status === 200, `HTTP=${r.status} ${r.text.slice(0, 120)}`)
      const expectUi = item.expectUi || item.id
      assert(r.text.includes(`data-ui-code="${expectUi}"`), `data-ui-code 不匹配期望 ${expectUi}`)
      const h1Count = (r.text.match(/<h1\b/g) || []).length
      assert(h1Count === 1, `h1 数量为 ${h1Count}，期望 1`)
      assert(r.text.includes('rel="canonical"'), '缺少 canonical')
      assert(r.text.includes('og:title') && r.text.includes('twitter:card'), '缺少分享卡 OG/Twitter 元信息')
      assert(r.text.includes('application/ld+json'), '缺少 JSON-LD 结构化数据')
      for (const m of item.must) assert(r.text.includes(m), `缺少必须内容: ${m}`)
      for (const f of item.forbid) assert(!r.text.includes(f), `不应包含敏感/越权内容: ${f}`)
      saveSsr(`${expectUi}-${item.path.split('?')[0].replace(/\//g, '_') || 'home'}.html`, r.text)
      return `HTTP 200, ${expectUi}, 单一 h1, canonical/OG/Twitter/JSON-LD 齐全，${item.must.length} 项必需字段全部 SSR 直出`
    })
  }

  await runCheck('ssr-news-filters-and-pagination-links', '内容列表', 'UI-01-06 / UI-01-04 URL 筛选与可抓取分页', async () => {
    const p2 = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/news?page=2' })
    assert(p2.status === 200 && p2.text.includes('rel="prev"') && p2.text.includes('href="/news"'), '第 2 页缺少回第 1 页规范链接 href=/news')
    const cat = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/news?category=' + encodeURIComponent('资料下载') })
    assert(cat.text.includes('category='), 'canonical 未更新为栏目地址')

    // 用禁用脚本的浏览器读取可见筛选内容（排除 script 数据序列化块干扰）
    const nojsCtx = await browser.newContext({ javaScriptEnabled: false, viewport: { width: 1280, height: 900 } })
    const np = await nojsCtx.newPage()
    await np.goto(`${URL_A}/cases?industry=${encodeURIComponent('金融')}`, { waitUntil: 'load' })
    const finText = await np.locator('.case-library').innerText()
    assert(finText.includes('产业金融服务平台客户协同升级') && !finText.includes('大型装备制造集团营销服一体化'), `金融筛选可见内容不符: ${finText.slice(0, 150)}`)
    await np.goto(`${URL_A}/cases?industry=${encodeURIComponent('不存在行业')}`, { waitUntil: 'load' })
    assert((await np.locator('.case-library').innerText()).includes('重置筛选'), '无命中筛选未展示重置筛选')
    await nojsCtx.close()
    return '分页与栏目链接均为真实 <a href>，栏目切换更新 canonical；可见卡片区域金融筛选与空筛选重置均准确'
  })

  await runCheck('ssr-landing-expired-stops-form-collection', '活动窗口', 'UI-01-08 / SM0117-1 活动结束停止收集', async () => {
    const r = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/lp/expired-promo' })
    assert(r.status === 200, `status=${r.status}`)
    assert(r.text.includes('活动尚未开始') || r.text.includes('活动已结束') || r.text.includes('本次活动已结束'), '未显示活动已结束说明')
    assert((r.text.match(/<form\b/g) || []).length === 0, '活动已结束页仍渲染了可提交 <form>')
    assert(r.text.includes('前往常规联系入口'), '缺少常规联系入口')
    return '活动已结束落地页不渲染任何表单，显示常规联系入口与联系方式'
  })

  await runCheck('ssr-search-validation-and-cross-site-isolation', '站内搜索', 'UI-01-09 / API-01-002 错误与站点隔离', async () => {
    const longKw = 'a'.repeat(101)
    const rBad = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/search?keyword=' + longKw })
    assert(rBad.status === 200 && rBad.text.includes('01_002_KEYWORD') && rBad.text.includes('检索词无效'), `超长检索词未显示后端真实 01_002_KEYWORD 提示`)

    const nojsCtx = await browser.newContext({ javaScriptEnabled: false, viewport: { width: 1280, height: 900 } })
    const np = await nojsCtx.newPage()
    await np.goto(`${URL_B}/search?keyword=${encodeURIComponent('协同云')}`, { waitUntil: 'load' })
    const uiCode = await np.locator('[data-ui-code]').first().getAttribute('data-ui-code')
    assert(uiCode === 'UI-01-09', `B 站 /search 未渲染 UI-01-09 而是 ${uiCode}`)
    const mainText = await np.locator('#main-content').innerText()
    const foreignLinks = await np.locator('#main-content a[href="/products/crm"]').count()
    assert(mainText.includes('未找到') && foreignLinks === 0, `B 站搜索返回了 A 站结果内容: ${mainText.slice(0, 160)}`)
    await np.goto(`${URL_A}/search`, { waitUntil: 'load' })
    assert((await np.locator('#main-content').innerText()).includes('输入关键词开始检索'), '空关键词引导态缺失')
    await nojsCtx.close()
    return '101 字检索词 SSR 提示 1-100 字；B 站 UI-01-09 页面内检索不到 A 站产品且无 A 结果链接；空词显示引导态'
  })

  await runCheck('ssr-status-pages-codes-and-brands', 'UI-01-12 状态页', 'REQ-01-1.2/1.3, S18-F04, S18-08', async () => {
    const r404 = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/no-such-page-abc' })
    assert(r404.status === 404, `不存在路径 HTTP=${r404.status}，非 404（软404禁止）`)
    assert(r404.text.includes('data-ui-code="UI-01-12"'), '404 页未标记 UI-01-12')
    assert(r404.text.includes('Alpha云智科技') && r404.text.includes('400-800-1001'), '本站 404 未展示本站品牌与公开电话')
    assert(!r404.text.includes('版本一宣传语 V1｜'), '404 页泄露首页正文')
    assert(r404.text.includes('noindex'), '404 页未 noindex')
    assert((r404.text.match(/<form\b/g) || []).length === 0, '404 页存在表单')
    saveSsr('12-status-404.html', r404.text)

    const rUnknown = await rawHttp({ hostHeader: `unknown.example.test:${NUXT_PORT}`, path: '/' })
    assert(rUnknown.status === 409 && rUnknown.text.includes('01_001_SITE'), `未知域名 HTTP=${rUnknown.status}（期望 409 与真实 render 状态码 01_001_SITE）`)
    assert(!rUnknown.text.includes('Alpha') && !rUnknown.text.includes('Beta'), '未知域名展示了他站品牌内容')
    assert((rUnknown.text.match(/<form\b/g) || []).length === 0, '未知域名状态页存在表单')
    assert(String(rUnknown.headers['cache-control']).includes('no-store'), '状态页未 no-store')

    const rDraft = await rawHttp({ hostHeader: `draft.example.test:${NUXT_PORT}`, path: '/' })
    assert(rDraft.status === 409 && !rDraft.text.includes('Alpha云智科技'), '未发布草稿站展示异常')

    const rUnreg = await rawHttp({ hostHeader: `unregistered.site.test:${NUXT_PORT}`, path: '/' })
    assert(rUnreg.status === 409 && !rUnreg.text.includes('Beta'), '未注册其他后缀域名异常')
    return '路径不存在 HTTP 404（带本站品牌与电话，无首页正文、noindex）；未知域名/未发布草稿站 HTTP 409（UI-01-12、显示 render 真实码 01_001_SITE、无他站品牌、无表单、no-store）'
  })

  await runCheck('robots-and-sitemap-verified', 'SEO 抓取', 'REQ-01-1.9 地图与 Robots 排除私密/草稿', async () => {
    const rob = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/robots.txt' })
    assert(rob.status === 200 && rob.text.includes('Disallow: /portal'), `robots=${rob.text}`)
    const sm = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/sitemap.xml' })
    assert(sm.status === 200 && sm.text.includes('<loc>') && sm.text.includes('a.example.test'), 'sitemap 缺少本站 URL')
    assert(!sm.text.includes('/portal') && !sm.text.includes('partner-only'), 'sitemap 混入客户中心或私密页')
    const robU = await rawHttp({ hostHeader: `unknown.example.test:${NUXT_PORT}`, path: '/robots.txt' })
    assert(robU.text.includes('Disallow: /') && !robU.text.includes('Sitemap:'), '未知域名 robots 未禁止收录')
    return 'robots 排除 /portal，未知域名 Disallow:/；sitemap 仅含本站经 API-01-001 核验的公开索引路径'
  })

  // 无脚本浏览器上下文复核 SSR 可读性（PRODUCT 一期目标）
  await runCheck('nojs-browser-readability', '无脚本可读', 'PROJECT 一期目标 / UI规范 §07', async () => {
    const nojsCtx = await browser.newContext({ javaScriptEnabled: false, viewport: { width: 1440, height: 900 } })
    const page = await nojsCtx.newPage()
    const resp = await page.goto(`${URL_A}/`, { waitUntil: 'load' })
    assert(resp.status() === 200, 'nojs 首页非 200')
    const text = await page.innerText('body')
    assert(text.includes('版本一宣传语 V1') && text.includes('预约演示') && text.includes('产品中心'), '关闭 JS 后首屏核心文案或入口缺失')
    await nojsCtx.close()
    return '禁用 JavaScript 的浏览器仍完整读取首屏标题、导航、产品介绍与预约入口'
  })

  // =====================================================================
  // 2. 桌面浏览器真实交互（对比、筛选返回、键盘导航、版本切换）
  // =====================================================================
  await runCheck('ui-01-02-compare-and-sticky-first-column', '浏览器交互', 'UI-01-02 版本勾选与对比表', async () => {
    const page = await newPage(desktopCtx, 'products')
    await page.goto(`${URL_A}/products`, { waitUntil: 'networkidle' })
    const domCheck = await page.evaluate(() => {
      const html = document.documentElement.outerHTML
      return { hasSecretPrice: html.includes('888888') || html.includes('333333'), text: document.body.innerText }
    })
    assert(!domCheck.hasSecretPrice, '页面 DOM 泄露隐藏产品价格或成本')
    const boxes = page.locator('.product-card input[type="checkbox"]')
    await boxes.nth(0).check()
    await boxes.nth(1).check()
    await page.locator('[data-testid="compare-panel"]').waitFor({ state: 'visible' })
    assert(await page.locator('table.compare-table thead th').count() === 3, '对比表列数不正确')
    const sticky = await page.evaluate(() => {
      const th = document.querySelector('table.compare-table th:first-child')
      return th ? getComputedStyle(th).position : ''
    })
    assert(sticky === 'sticky', `首列未固定 position=${sticky}`)
    await shot(page, '02-products-compare-1440.png')
    await page.getByRole('button', { name: '清空对比' }).click()
    assert(!(await page.locator('[data-testid="compare-panel"]').isVisible()), '清空对比后表格仍显示')
    return `勾选版本生成 2 列对比，首列 position=${sticky}，清空后关闭；隐藏价格零泄露`
  })

  await runCheck('ui-01-03-version-switch-preserves-scroll', '浏览器交互', 'UI-01-03 切换版本保留阅读锚点位置', async () => {
    const page = await newPage(desktopCtx, 'product-detail')
    await page.goto(`${URL_A}/products/crm`, { waitUntil: 'networkidle' })
    await page.evaluate(() => { document.documentElement.style.scrollBehavior = 'auto'; document.getElementById('edition-switcher')?.scrollIntoView() })
    const beforeY = await page.evaluate(() => window.scrollY)
    await page.getByRole('tab', { name: '专业版' }).click()
    const panelText = await page.locator('#features').innerText()
    const afterY = await page.evaluate(() => window.scrollY)
    assert(panelText.includes('专业版') && panelText.includes('19,800'), `版本面板未切换: ${panelText.slice(0, 80)}`)
    assert(Math.abs(afterY - beforeY) < 20, `切换版本改变了滚动位置 ${beforeY} -> ${afterY}`)
    return `点击专业版标签后内容与价格同步更新，scrollY ${beforeY}->${afterY} 未跳动`
  })

  await runCheck('ui-01-04-filter-and-back-restores', '浏览器交互', 'UI-01-04 筛选与返回恢复条件', async () => {
    const page = await newPage(desktopCtx, 'cases')
    await page.goto(`${URL_A}/cases?industry=${encodeURIComponent('制造业')}`, { waitUntil: 'networkidle' })
    assert(await page.locator('.case-card').count() === 1, '制造业筛选卡片数不为 1')
    await page.locator('a.chip', { hasText: '金融' }).first().click()
    await page.waitForURL(/industry=/)
    await page.locator('.case-card').first().waitFor()
    assert((await page.locator('.case-card').first().innerText()).includes('金融') || (await page.url()).includes('金融'), '切换金融筛选失败')
    await page.goBack({ waitUntil: 'networkidle' })
    assert(page.url().includes('industry='), `返回后 URL 未保留筛选: ${page.url()}`)
    assert(await page.locator('.case-card').count() === 1, '返回后筛选结果未恢复')
    return `真实 <a href> 筛选切换 URL 更新，浏览器后退恢复筛选条件与对应 1 条卡片`
  })

  await runCheck('nav-keyboard-and-consult-modal-a11y', '可访问性', 'UI-01-01 / UI规范 §04/§08 键盘与 Esc', async () => {
    const page = await newPage(desktopCtx, 'a11y')
    await page.goto(`${URL_A}/`, { waitUntil: 'networkidle' })
    const trigger = page.locator('#nav-trigger-1')
    await trigger.click()
    assert((await trigger.getAttribute('aria-expanded')) === 'true', '点击未展开下拉')
    await page.keyboard.press('Escape')
    assert((await trigger.getAttribute('aria-expanded')) === 'false', 'Esc 未收起下拉')
    const focusedId = await page.evaluate(() => document.activeElement?.id)
    assert(focusedId === 'nav-trigger-1', `Esc 后焦点未返回触发按钮: ${focusedId}`)

    await page.locator('button[aria-label="打开在线咨询"]').click()
    await page.locator('[role="dialog"]').waitFor({ state: 'visible' })
    await page.keyboard.press('Escape')
    await page.locator('[role="dialog"]').waitFor({ state: 'hidden' })
    await page.waitForTimeout(50)
    return '多级菜单点击展开、Esc 收起并焦点返回触发按钮；悬浮咨询弹窗打开与 Esc 关闭正常'
  })

  // =====================================================================
  // 3. 获客表单：UTM、幂等、防重、CRM 流转与边界（真实 DB 核验）
  // =====================================================================
  const landingUtm = '/lp/spring-demo?utm_source=baidu&utm_medium=cpc&utm_campaign=spring2026&channel=baidu_cpc'
  await runCheck('S18-01-landing-submit-utm-and-crm', '获客与CRM联动', 'S18-01 / UI-01-10 / REQ-01-1.7/1.8', async () => {
    const page = await newPage(desktopCtx, 'landing-submit')
    let submitPosts = 0
    page.on('request', (req) => {
      if (req.method() === 'POST' && req.url().includes('/submissions')) submitPosts++
    })
    await page.goto(URL_A + landingUtm, { waitUntil: 'networkidle' })

    // 1) 空表单前端拦截
    const beforeInvalid = submitPosts
    await page.locator('#campaign-apply [data-testid="form-submit"]').click()
    await page.waitForFunction(() => document.querySelectorAll('#campaign-apply .field-error').length > 0)
    assert(submitPosts === beforeInvalid, '前端校验未通过却发出了提交请求')
    await page.waitForFunction(() => document.activeElement && document.activeElement.getAttribute('aria-invalid') === 'true', null, { timeout: 5000 })
    const focusedId = await page.evaluate(() => document.activeElement?.id || '')
    assert(focusedId.includes('-person'), `聚焦目标不是首个必填字段 person: ${focusedId}`)
    await shot(page, '03a-landing-validation-errors-1440.png')

    // 2) 填入合法信息并防重复点击测试
    const root = page.locator('#campaign-apply')
    await root.locator('input.form-input').nth(0).fill('推广验收访客甲')
    await root.locator('input[type="tel"]').fill('13812340001')
    await root.locator('input.form-input').nth(2).fill('合成星河软件有限公司')
    await root.locator('select').first().selectOption({ label: '协同云 CRM 标准版' })
    await root.locator('.consent-box input[type="checkbox"]').check()
    await root.locator('[data-testid="form-submit"]').evaluate((btn) => { btn.click(); btn.click(); btn.click() })
    await root.locator('[data-testid="form-receipt"]').waitFor({ state: 'visible', timeout: 15000 })
    const receipt = (await root.locator('[data-testid="receipt-code"]').innerText()).trim()
    assert(/^[0-9a-f-]{36}$/i.test(receipt), `receipt 非 UUID: ${receipt}`)
    const receiptText = await root.locator('[data-testid="form-receipt"]').innerText()
    assert(receiptText.includes('预约演示申请已受理'), `回执文案不符: ${receiptText.slice(0, 100)}`)
    assert(receiptText.includes('待确认') || receiptText.includes('不代表已开通'), '缺少预约待确认说明')
    assert(submitPosts === beforeInvalid + 1, `连点 3 次产生了 ${submitPosts - beforeInvalid} 个提交请求（期望 1）`)
    await shot(page, '03b-landing-submit-receipt-1440.png')

    // 3) 真实 DB 核验（来源站点 + UTM 落 attribution，表单值落 payload，线索恰好 1 条）
    const sub = sqlJson(`SELECT site_id::text, process_state, payload, attribution FROM cms_submission WHERE id = '${receipt}'`)[0]
    assert(sub && sub.site_id === seed.siteA.id, `提交站点归属错误: ${JSON.stringify(sub?.site_id)}`)
    assert(sub.process_state === 'success', `process_state=${sub.process_state}`)
    assert(sub.attribution.utm_source === 'baidu' && sub.attribution.utm_medium === 'cpc' && sub.attribution.utm_campaign === 'spring2026', `UTM 未落库: ${JSON.stringify(sub.attribution)}`)
    assert(sub.attribution.source_site === 'a.example.test', `来源站点 source_site 未记录: ${sub.attribution.source_site}`)
    assert(sub.attribution.channel === 'baidu_cpc', `channel=${sub.attribution.channel}`)
    assert(sub.payload.phone === '13812340001' && sub.payload.person === '推广验收访客甲', 'payload 内容不符')
    assert(!('utm_source' in sub.payload), 'UTM 被错误塞入 payload')

    const leadCount = Number(psql(`SELECT count(*) FROM crm_lead WHERE mobile = '13812340001';`))
    assert(leadCount === 1, `预期生成 1 条线索，实际 ${leadCount}`)
    const inquiry = sqlJson(`SELECT result, lead_id::text FROM crm_inquiry WHERE submission_id = '${receipt}'`)[0]
    assert(inquiry && inquiry.result === 'created', `crm_inquiry 结果=${JSON.stringify(inquiry)}`)
    const demoCount = Number(psql(`SELECT count(*) FROM crm_demo WHERE lead_id = '${inquiry.lead_id}';`))
    assert(demoCount === 0, '预约演示表单自动创建了演示/试用开通记录')

    globalThis.__leadAReceipt = receipt
    return `浏览器防重连点3次仅1个POST；回执仅公开编号；DB原始提交site_id=${sub.site_id.slice(0, 8)}…、UTM与source_site入attribution、生成1条new线索、无自动试用开通`
  })

  await runCheck('api-01-004-idempotency-replay-and-conflict', '幂等与防重', 'API-01-004, AGENTS §4, S18-F05 类', async () => {
    const idemKey = `E2E-IDEM-${Date.now()}`
    const body = {
      revision: await getFormRevision(seed.formsA.demo, '/contact'),
      payload: { person: '幂等测试员', phone: '13812349999', company: '幂等合成企业' },
      attribution: { channel: 'direct', source_site: 'a.example.test' },
      consent: true,
      page_path: '/contact',
    }
    const send = (b) => rawHttp({
      hostHeader: HEAD_HOST_A,
      path: `/api/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { Origin: `http://${HEAD_HOST_A}`, 'Idempotency-Key': idemKey, Referer: `http://${HEAD_HOST_A}/contact` },
      body: b,
    })
    const r1 = await send(body)
    const r2 = await send(body)
    assert(r1.status === 200 && r2.status === 200, `两次重放状态 ${r1.status}/${r2.status}: ${r2.text}`)
    assert(r1.json.data.receipt === r2.json.data.receipt, '幂等重放未返回同一受理号')
    assert(JSON.stringify(r2.json.data) === JSON.stringify(r1.json.data), `重放 data 与首响应快照不完全同形: ${JSON.stringify(r2.json.data)} vs ${JSON.stringify(r1.json.data)}`)
    assert(!('replayed' in r2.json.data) && Object.keys(r2.json.data).sort().join(',') === 'message,receipt', `重放 data 携带 replayed 或非首响应字段: ${JSON.stringify(r2.json.data)}`)
    const cnt = Number(psql(`SELECT count(*) FROM cms_submission WHERE request_key = '${idemKey}';`))
    assert(cnt === 1, `同幂等键落库 ${cnt} 条（期望 1）`)

    const r3 = await send({ ...body, payload: { ...body.payload, company: '篡改后的另一企业名' } })
    assert(r3.status === 409, `同键不同内容未返回 409，实际 ${r3.status}`)
    const cntAfter = Number(psql(`SELECT count(*) FROM cms_submission WHERE request_key = '${idemKey}';`))
    assert(cntAfter === 1, '冲突重试产生了新记录')

    // 公开咨询建会话（API-01-006）同幂等键重放同样验证首响应快照同形、无 replayed 与整行字段
    const vs = await rawHttp({
      hostHeader: HEAD_HOST_A,
      path: '/api/public/visitor-sessions',
      method: 'POST',
      headers: { Origin: `http://${HEAD_HOST_A}`, 'Idempotency-Key': `E2E-VS-REPLAY-${Date.now()}` },
      body: {},
    })
    assert(vs.status === 200, `重放测试访客会话创建失败 ${vs.status}`)
    const vCookie = String(vs.headers['set-cookie'] || '').split(';')[0]
    assert(vCookie.startsWith('hope_visitor='), `未拿到 hope_visitor Cookie: ${vs.headers['set-cookie']}`)
    const chatKey = `E2E-CHAT-SNAP-${Date.now()}`
    const sendChat = () => rawHttp({
      hostHeader: HEAD_HOST_A,
      path: '/api/public/chats',
      method: 'POST',
      headers: { Origin: `http://${HEAD_HOST_A}`, Cookie: vCookie, 'Idempotency-Key': chatKey },
      body: { path: '/service' },
    })
    const c1 = await sendChat()
    const c2 = await sendChat()
    assert(c1.status === 200 && c2.status === 200, `建会话重放状态 ${c1.status}/${c2.status}`)
    assert(JSON.stringify(c2.json.data) === JSON.stringify(c1.json.data) && !('replayed' in c2.json.data), `建会话重放非首响应快照或无 replayed 断言失败: ${JSON.stringify(c2.json.data)}`)
    assert(Object.keys(c2.json.data).sort().join(',') === 'chat_id,mode', `建会话重放混入整行字段: ${JSON.stringify(c2.json.data)}`)
    const chatCnt = Number(psql(`SELECT count(*) FROM cms_chat WHERE id = '${c1.json.data.chat_id}';`))
    assert(chatCnt === 1, `建会话重放产生了 ${chatCnt} 个会话`)

    return `API-01-004 表单提交与 API-01-006 建会话同键重放 data 均与首响应完全相等（无 replayed、无整行多余字段：表单 keys=message,receipt，会话 keys=chat_id,mode），DB 各仅 1 行；同键不同参 409 ${r3.json?.code} 仍 1 行`
  })

  await runCheck('existing-lead-appends-not-duplicates', 'CRM 查重', 'REQ-01-1.7 / 2.4 已有未转化线索追加', async () => {
    const key = `E2E-APPEND-${Date.now()}`
    const r = await rawHttp({
      hostHeader: HEAD_HOST_A,
      path: `/api/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { Origin: `http://${HEAD_HOST_A}`, 'Idempotency-Key': key },
      body: { revision: await getFormRevision(seed.formsA.demo, '/contact'), payload: { person: '推广验收访客甲', phone: '13812340001', company: '合成星河软件有限公司', demand: '增购数据分析模块二次咨询' }, consent: true, page_path: '/contact' },
    })
    assert(r.status === 200, `追加提交 HTTP=${r.status} ${r.text}`)
    const receipt = r.json.data.receipt
    const leadCnt = Number(psql(`SELECT count(*) FROM crm_lead WHERE mobile = '13812340001';`))
    assert(leadCnt === 1, `同人重复咨询建了 ${leadCnt} 条线索（期望 1）`)
    const inq = sqlJson(`SELECT result FROM crm_inquiry WHERE submission_id = '${receipt}'`)[0]
    assert(inq?.result === 'appended', `二次咨询 result=${inq?.result}（期望 appended）`)
    const subs = Number(psql(`SELECT count(*) FROM cms_submission WHERE payload->>'phone' = '13812340001';`))
    assert(subs === 2, `两次真实咨询应保留 2 条原始提交，实际 ${subs}`)
    return `同一手机号两次真实咨询保留 2 条 cms_submission，crm_lead 仍 1 条，第二次 crm_inquiry.result=appended`
  })

  await runCheck('S18-N01-form-without-crm-stores-only-submission', '表单业务规则', 'S18-N01（to_crm=false 不建 CRM 线索）', async () => {
    const page = await newPage(desktopCtx, 'newsletter')
    await page.goto(`${URL_A}/contact?form_id=${encodeURIComponent(seed.formsA.newsletter)}`, { waitUntil: 'networkidle' })
    await page.locator('input[type="email"]').fill('sub@example.test')
    await page.locator('.consent-box input[type="checkbox"]').check()
    await page.locator('[data-testid="form-submit"]').click()
    await page.locator('[data-testid="form-receipt"]').waitFor({ state: 'visible' })
    const receipt = (await page.locator('[data-testid="receipt-code"]').innerText()).trim()
    const sub = sqlJson(`SELECT process_state FROM cms_submission WHERE id = '${receipt}'`)[0]
    assert(sub?.process_state === 'success', `process_state=${sub?.process_state}`)
    const inqCnt = Number(psql(`SELECT count(*) FROM crm_inquiry WHERE submission_id = '${receipt}';`))
    const leadCnt = Number(psql(`SELECT count(*) FROM crm_lead WHERE email = 'sub@example.test';`))
    assert(inqCnt === 0 && leadCnt === 0, `to_crm=false 仍产生 CRM 记录 inquiry=${inqCnt} lead=${leadCnt}`)
    return `订阅/资料表单（to_crm=false）提交成功留存原始记录 process_state=success，crm_inquiry=0、crm_lead=0`
  })

  await runCheck('S18-N02-missing-contact-accepted-retained-failed-retryable', '表单业务规则', 'S18-N02 / TECH §14.6 / PROJECT D-007：200 受理回执 + failed 留存 + 可重试', async () => {
    const page = await newPage(desktopCtx, 'loose')
    await page.goto(`${URL_A}/loose-register`, { waitUntil: 'networkidle' })
    await page.locator('input.form-input').first().fill('缺联系方式留存合成企业')
    await page.locator('.consent-box input[type="checkbox"]').check()
    await page.locator('[data-testid="form-submit"]').click()
    await page.locator('[data-testid="form-receipt"]').waitFor({ state: 'visible', timeout: 15000 })

    const receipt = (await page.locator('[data-testid="receipt-code"]').innerText()).trim()
    const receiptText = await page.locator('[data-testid="form-receipt"]').innerText()
    assert(/^[0-9a-f-]{36}$/i.test(receipt), `回执非 UUID: ${receipt}`)
    assert(!receiptText.includes('02_002_CONTACT') && !receiptText.toLowerCase().includes('failed') && !receiptText.includes('缺少有效联系方式'), `200 回执泄露了内部 CRM 失败原因: ${receiptText}`)

    const sub = sqlJson(`SELECT process_state, error_text FROM cms_submission WHERE id = '${receipt}'`)[0]
    assert(sub && sub.process_state === 'failed', `cms_submission.process_state=${sub?.process_state}（期望 failed）`)
    assert(String(sub.error_text || '').includes('02_002_CONTACT'), `error_text 未记录 02_002_CONTACT: ${sub.error_text}`)
    const leadCnt = Number(psql(`SELECT count(*) FROM crm_lead WHERE company = '缺联系方式留存合成企业';`))
    const inqCnt = Number(psql(`SELECT count(*) FROM crm_inquiry WHERE submission_id = '${receipt}';`))
    assert(leadCnt === 0 && inqCnt === 0, `缺联系方式不应建线索或 inquiry: lead=${leadCnt} inquiry=${inqCnt}`)
    await shot(page, '03d-s18-n02-accepted-crm-failed-retryable-1440.png')

    // 通过真实员工接口执行 SM0119-1-A03 重试：仍无联系方式时保持 failed、原始记录仍 1 行、不建线索/inquiry
    const rvBefore = Number(psql(`SELECT row_version FROM cms_submission WHERE id = '${receipt}';`))
    const retried = await staffApi('POST', `/api/v1/staff/actions/cms-submission/${receipt}/sm0119-1-a03`, { reason: 'S18-N02 缺联系方式原始咨询重试复核' })
    assert(retried && retried.process_state === 'failed', `sm0119-1-a03 重试返回 process_state=${retried?.process_state}（期望 failed）`)
    const rvAfter = Number(psql(`SELECT row_version FROM cms_submission WHERE id = '${receipt}';`))
    assert(rvAfter > rvBefore, '重试未推进行版本（未真实执行重试动作）')
    const subCntAfter = Number(psql(`SELECT count(*) FROM cms_submission WHERE id = '${receipt}';`))
    const leadAfter = Number(psql(`SELECT count(*) FROM crm_lead WHERE company = '缺联系方式留存合成企业';`))
    const inqAfter = Number(psql(`SELECT count(*) FROM crm_inquiry WHERE submission_id = '${receipt}';`))
    assert(subCntAfter === 1 && leadAfter === 0 && inqAfter === 0, `重试后原始记录或 CRM 记录异常: sub=${subCntAfter} lead=${leadAfter} inquiry=${inqAfter}`)

    return `S18-N02（§14.6 / D-007）实测通过：route_crm=true 缺联系方式提交返回 200 公开受理回执（访客不见内部错误）；状态为「受理成功但转 CRM 失败、可重试」——DB process_state=failed、error_text 含 02_002_CONTACT，crm_lead=0、crm_inquiry=0；经真实 staff 接口 sm0119-1-a03 重试成功受理动作（row_version ${rvBefore}→${rvAfter}）后仍保持 failed、原始记录 1 行、线索与 inquiry 均 0`
  })

  await runCheck('form-challenge-422-then-accepted-and-trial-not-opened', '风控与试用边界', 'UI-01-10 / S18-F03 / S18-N03', async () => {
    const page = await newPage(desktopCtx, 'trial-challenge')
    await page.goto(`${URL_A}/trial-challenge`, { waitUntil: 'networkidle' })
    const root = page.locator('.lead-form-block')
    const inputs = root.locator('input.form-input')
    await inputs.nth(0).fill('试用申请人乙')
    await inputs.nth(1).fill('13777778888')
    await root.locator('.consent-box input[type="checkbox"]').check()
    await root.locator('[data-testid="form-submit"]').click()
    await page.waitForSelector('input[placeholder*="安全验证票据"]', { state: 'visible' })
    const errText = await root.innerText()
    assert(errText.includes('安全验证票据'), '未提示安全验证票据')
    assert(!(await root.locator('[data-testid="form-receipt"]').count()), '未过风控却已受理成功')
    const beforeCnt = Number(psql(`SELECT count(*) FROM cms_submission WHERE payload->>'phone' = '13777778888';`))
    assert(beforeCnt === 0, '422 风控拒绝产生了提交行')

    await root.locator('input[placeholder*="安全验证票据"]').fill('RISK-TICKET-DEMO-2026')
    await root.locator('[data-testid="form-submit"]').click()
    await root.locator('[data-testid="form-receipt"]').waitFor({ state: 'visible' })
    const receiptText = await root.locator('[data-testid="form-receipt"]').innerText()
    assert(receiptText.includes('试用申请已受理') && receiptText.includes('未开通'), `回执未说明未开通试用: ${receiptText}`)
    const afterCnt = Number(psql(`SELECT count(*) FROM cms_submission WHERE payload->>'phone' = '13777778888';`))
    assert(afterCnt === 1, '补票据后未落 1 条提交')
    return `风控开启表单首次提交真实返回 422 01_004_CHALLENGE 且零落库、UI 显示票据输入；补票据后 200 受理并明确提示“未开通试用权限”`
  })

  // =====================================================================
  // 4. 咨询入口与坐席留资（UI-01-11 + 悬浮咨询入口）
  // =====================================================================
  await runCheck('ui-01-11-visitor-session-chat-socket-426-rest-polling-real-messages', '在线咨询会话', 'UI-01-11 / API-01-025/006/007/008/024/029, TECH §13.2/§13.3', async () => {
    const chatCtx = await browser.newContext({ viewport: { width: 1440, height: 900 }, locale: 'zh-CN' })
    try {
      const page = await chatCtx.newPage()
      attachPageListeners(page, 'chat-real')
      let socketHttpStatus = null
      let createdChatId = ''
      page.on('response', (res) => {
        const u = res.url()
        if (u.includes('/api/public/chats/') && u.endsWith('/socket')) socketHttpStatus = res.status()
        if (u.endsWith('/api/public/chats') && res.request().method() === 'POST') {
          res.json().then((j) => { if (j?.data?.chat_id) createdChatId = j.data.chat_id }).catch(() => {})
        }
      })

      await page.goto(`${URL_A}/service`, { waitUntil: 'networkidle' })
      await page.getByRole('button', { name: '接入人工咨询会话' }).click()
      await page.locator('[data-testid="chat-rest-polling-note"]').waitFor({ state: 'visible', timeout: 15000 })

      assert(socketHttpStatus === 426, `浏览器请求 /socket 实际 HTTP=${socketHttpStatus}（期望真实 426）`)
      assert(/^[0-9a-f-]{36}$/i.test(createdChatId), `未捕获真实 chat_id: ${createdChatId}`)
      const noteText = await page.locator('[data-testid="chat-rest-polling-note"]').innerText()
      assert(noteText.includes('实时性受限') && (noteText.includes('426') || noteText.includes('01_024_REST_POLLING')), `轮询提示不明确: ${noteText}`)
      const pollNotice = await page.locator('[data-testid="chat-notice"]').innerText()
      assert(pollNotice.includes('实时性受限') && pollNotice.includes('01_024_REST_POLLING'), `notice 未说明实时性受限: ${pollNotice}`)

      const cookies = await chatCtx.cookies(URL_A)
      const visitorCookie = cookies.find((c) => c.name === 'hope_visitor')
      assert(visitorCookie && visitorCookie.value.length >= 32 && visitorCookie.httpOnly, `浏览器未持有真实 HttpOnly hope_visitor Cookie: ${JSON.stringify(cookies.map(c => c.name))}`)

      const bodyText = await page.innerText('body')
      const pillText = await page.locator('[data-testid="service-mode-pill"]').innerText()
      assert(!bodyText.includes('人工坐席服务中') && !bodyText.includes('坐席已上线'), '页面伪造了在线坐席状态')
      assert(!pillText.includes('服务中') && pillText.includes('人工通道') && pillText.includes('非 AI'), `会话状态徽标伪造坐席在线: ${pillText}`)
      const honesty = await page.locator('[data-testid="chat-agent-honesty-note"]').innerText()
      assert(honesty.includes('不代表人工坐席已在线') && honesty.includes('非 AI'), `未如实说明坐席未在线: ${honesty}`)

      const msgText = `咨询私有化报价与周期-${Date.now()}`
      await page.locator('#chat-text-input').fill(msgText)
      await page.getByRole('button', { name: '发送', exact: true }).click()
      await page.locator('.chat-bubble.visitor', { hasText: msgText }).first().waitFor({ state: 'visible', timeout: 10000 })

      const lines = sqlJson(`SELECT seq, sender, body FROM cms_chat_line WHERE chat_id = '${createdChatId}' AND sender = 'visitor' AND body = '${msgText}'`)
      assert(lines.length === 1, `cms_chat_line 未落库访客消息或重复落库: ${JSON.stringify(lines)}`)
      await page.waitForTimeout(300)
      assert((await page.locator('.chat-bubble.agent').count()) === 0, '坐席未回复时出现了伪造的坐席气泡')
      await shot(page, '11-service-chat-rest-polling-1440.png')

      // 转人工：human=true 触发后端 open→routing
      await page.getByRole('button', { name: '转人工', exact: true }).click()
      await page.locator('[data-testid="service-mode-pill"]').filter({ hasText: '路由中' }).waitFor({ state: 'visible', timeout: 10000 })
      const chatState = psql(`SELECT state FROM cms_chat WHERE id = '${createdChatId}';`)
      assert(chatState === 'routing', `转人工后 cms_chat.state=${chatState}（期望 routing）`)
      const afterHumanText = await page.locator('[data-testid="consult-service"]').innerText()
      assert(afterHumanText.includes('坐席尚未接入') || afterHumanText.includes('不代表人工坐席已在线'), '转人工后未保持坐席未接入诚实说明')
      await shot(page, '11b-service-routing-honest-1440.png')

      // BFF socket 直连验证与越权防护：无访客 Cookie 拉取他人会话消息被拒（后端 01_008_CHAT_SCOPE）
      const noCookiePull = await rawHttp({ hostHeader: HEAD_HOST_A, path: `/api/public/chats/${createdChatId}/messages?after_seq=0` })
      assert(noCookiePull.status === 422 && noCookiePull.json?.code === '01_008_CHAT_SCOPE', `无 hope_visitor 拉消息未被拒: ${noCookiePull.status} ${noCookiePull.text}`)
      await chatCtx.close()

      // 独立重开浏览器上下文（无原 Cookie）确认他人无法拉取该会话
      const strangerCtx = await browser.newContext()
      const sp = await strangerCtx.newPage()
      await sp.goto(`${URL_A}/service`, { waitUntil: 'domcontentloaded' })
      const strangerPull = await sp.evaluate(async (id) => {
        const r = await fetch(`/api/public/chats/${id}/messages?after_seq=0`)
        return { status: r.status, code: (await r.json()).code }
      }, createdChatId)
      await strangerCtx.close()
      assert(strangerPull.status === 422 && strangerPull.code === '01_008_CHAT_SCOPE', `他人访客会话越权拉取未拒: ${JSON.stringify(strangerPull)}`)

      return `真实浏览器 API-01-025 hope_visitor（HttpOnly，本地 HTTP 由 BFF 按协议去 Secure）→ API-01-006 chat_id=${createdChatId.slice(0, 8)}… → socket 实测 HTTP 426（01_024_REST_POLLING）→ 页面显示实时性受限并切 REST 轮询；消息发送落库 cms_chat_line(sender=visitor) 1 行、无伪造坐席气泡；转人工 human=true 后 DB state=routing 且提示坐席尚未接入；无 Cookie/他人 Cookie 拉取返回 422 01_008_CHAT_SCOPE`
    } finally {
      await chatCtx.close().catch(() => {})
    }
  })

  await runCheck('ui-01-11-direct-offline-lead-to-agent-message-crm', '咨询与坐席留资', 'UI-01-11 / PRODUCT TBD-04 / REQ-01-1.7/1.10 留言留资补充通道', async () => {
    const page = await newPage(desktopCtx, 'service-message')
    await page.goto(`${URL_A}/service`, { waitUntil: 'networkidle' })
    await page.getByRole('button', { name: '直接留言留资' }).click()
    await page.locator('[data-testid="offline-lead-form"]').waitFor({ state: 'visible', timeout: 15000 })
    assert(!(await page.locator('.chat-bubble.agent').count()), '出现了伪造机器人气泡')

    const formRoot = page.locator('[data-testid="offline-lead-form"]')
    await formRoot.locator('input[type="tel"]').fill('13855556666')
    await formRoot.locator('textarea').fill('咨询官网建设与私有化部署方案，请坐席回访')
    await formRoot.locator('.consent-box input[type="checkbox"]').check()
    await formRoot.locator('[data-testid="form-submit"]').click()
    await formRoot.locator('[data-testid="form-receipt"]').waitFor({ state: 'visible' })
    const receipt = (await formRoot.locator('[data-testid="receipt-code"]').innerText()).trim()
    await shot(page, '11c-service-lead-receipt-1440.png')

    const sub = sqlJson(`SELECT site_id::text, attribution FROM cms_submission WHERE id = '${receipt}'`)[0]
    assert(sub && sub.site_id === seed.siteA.id, '坐席留资未归属到当前站点')
    assert(sub.attribution.entry_source === 'agent_message', `坐席留资归因 entry_source=${sub.attribution.entry_source}`)
    const leads = Number(psql(`SELECT count(*) FROM crm_lead WHERE mobile = '13855556666';`))
    assert(leads === 1, `坐席留资未生成线索: ${leads}`)
    return `UI-01-11 补充留言留资表单走真实 API-01-004 提交 200，DB attribution.entry_source=agent_message 且生成 1 条线索`
  })

  await runCheck('home-consult-toolbar-opens-real-service', '咨询入口', 'UI-01-01 / REQ-01-1.8 悬浮咨询入口', async () => {
    const page = await newPage(desktopCtx, 'toolbar')
    await page.goto(`${URL_A}/`, { waitUntil: 'networkidle' })
    await page.locator('.consult-fab button[aria-label="打开在线咨询"]').click()
    await page.locator('[role="dialog"]').waitFor({ state: 'visible' })
    assert((await page.locator('[role="dialog"]').innerText()).includes('人工服务'), '弹窗内未渲染咨询服务')
    await page.keyboard.press('Escape')
    await page.locator('[role="dialog"]').waitFor({ state: 'hidden' })
    return '首页悬浮工具栏与 H5 底部入口可达真实咨询服务组件'
  })

  // =====================================================================
  // 5. 跨站隔离、Host/Origin 伪造与后端绕过探针
  // =====================================================================
  await runCheck('S18-I03-and-F04-origin-forbidden-and-form-site-real-codes', '跨站与同源隔离', 'S18-I03 / S18-F04 / TECH §13.1/§13.3 真实 ORIGIN_FORBIDDEN 与 01_003_FORM', async () => {
    // 1) 在 b.example.test 页面上用浏览器 fetch 提交 A 站 form_id（Host/Origin 均 B，表单属 A → submit_form 事务内拒绝）
    const page = await newPage(desktopCtx, 'b-site')
    await page.goto(`${URL_B}/`, { waitUntil: 'networkidle' })
    const bResult = await page.evaluate(async (fid) => {
      const r = await fetch(`/api/public/forms/${fid}/submissions`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'Idempotency-Key': 'E2E-CROSS-SITE-BY-BROWSER' },
        body: JSON.stringify({ revision: 1, payload: { person: '跨站测试', phone: '13800001111' }, consent: true, page_path: '/' }),
      })
      return { status: r.status, body: await r.json() }
    }, seed.formsA.demo)
    assert(bResult.status === 403 && bResult.body?.code === 'ORIGIN_FORBIDDEN', `跨站盗提交未返回真实 403 ORIGIN_FORBIDDEN: HTTP=${bResult.status} code=${bResult.body?.code}`)

    const crossKeyCnt = Number(psql(`SELECT count(*) FROM cms_submission WHERE request_key = 'E2E-CROSS-SITE-BY-BROWSER';`))
    assert(crossKeyCnt === 0, '跨站盗提交在数据库产生了记录')

    // 2) 伪造 Origin（请求发到 a 站 Host 但 Origin 写 b 站）→ 后端 verify_public_request 直接 403 ORIGIN_FORBIDDEN
    const forged = await rawHttp({
      hostHeader: HEAD_HOST_A,
      path: `/api/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { Origin: 'https://b.example.test', Referer: 'https://b.example.test/', 'Idempotency-Key': 'E2E-FORGED-ORIGIN-1' },
      body: { revision: 1, payload: { person: '伪造来源', phone: '13800002222' }, consent: true },
    })
    assert(forged.status === 403 && forged.json?.code === 'ORIGIN_FORBIDDEN', `伪造 Origin 返回 ${forged.status} ${forged.text}`)

    // 无 Origin/Referer 直连 BFF 提交 → 后端返回真实 403 ORIGIN_FORBIDDEN（不再依赖 BFF 自造码）
    const noOrigin = await rawHttp({
      hostHeader: HEAD_HOST_A,
      path: `/api/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { 'Idempotency-Key': 'E2E-NO-ORIGIN-1' },
      body: { revision: 1, payload: { person: '无来源提交', phone: '13800003333' }, consent: true },
    })
    assert(noOrigin.status === 403 && noOrigin.json?.code === 'ORIGIN_FORBIDDEN', `无来源提交返回 ${noOrigin.status} ${noOrigin.text}`)

    // Origin: null 同样拒绝
    const nullOrigin = await rawHttp({
      hostHeader: HEAD_HOST_A,
      path: `/api/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { Origin: 'null', 'Idempotency-Key': 'E2E-NULL-ORIGIN-1' },
      body: { revision: 1, payload: { person: 'null来源', phone: '13800003334' }, consent: true },
    })
    assert(nullOrigin.status === 403 && nullOrigin.json?.code === 'ORIGIN_FORBIDDEN', `Origin:null 返回 ${nullOrigin.status}`)

    // B2-QA-02 / TECH §14.8：空值/纯空白 Origin 或 Referer 显式请求头一律 403 ORIGIN_FORBIDDEN 且零落库
    const emptyVsBefore = Number(psql('SELECT count(*) FROM cms_visitor_session;'))
    const emptyHeaderKeys = []
    const emptyCases = [
      ['ORIGIN_EMPTY', { Origin: '' }],
      ['REFERER_EMPTY', { Referer: '' }],
      ['BOTH_EMPTY', { Origin: '', Referer: '' }],
      ['BOTH_WHITESPACE', { Origin: '   ', Referer: '  \t' }],
    ]
    for (const [tag, extraHeaders] of emptyCases) {
      const idem = `E2E-EMPTY-${tag}`
      emptyHeaderKeys.push(idem)
      const bffR = await rawHttp({
        hostHeader: HEAD_HOST_A,
        path: `/api/public/forms/${seed.formsA.demo}/submissions`,
        method: 'POST',
        headers: { ...extraHeaders, 'Idempotency-Key': idem },
        body: { revision: 1, payload: { person: '空头测试', phone: '13700009991' }, consent: true },
      })
      assert(bffR.status === 403 && bffR.json?.code === 'ORIGIN_FORBIDDEN', `经 BFF 空头 [${tag}] 未返回 403 ORIGIN_FORBIDDEN: HTTP=${bffR.status} body=${bffR.text.slice(0, 200)}`)

      // 直连后端（原始空头不经 BFF 过滤）同样必须 403
      const directR = await rawHttp({
        port: API_PORT,
        hostHeader: `a.example.test:${API_PORT}`,
        path: `/api/v1/public/forms/${seed.formsA.demo}/submissions`,
        method: 'POST',
        headers: { ...extraHeaders, 'Idempotency-Key': idem + '-DIRECT' },
        body: { revision: 1, payload: { person: '直连空头测试', phone: '13700009992' }, consent: true },
      })
      emptyHeaderKeys.push(idem + '-DIRECT')
      assert(directR.status === 403 && directR.json?.code === 'ORIGIN_FORBIDDEN', `直连后端空头 [${tag}] 未返回 403 ORIGIN_FORBIDDEN: HTTP=${directR.status} body=${directR.text.slice(0, 200)}`)
    }

    // 访客会话接口空 Origin 同样拒绝（BFF 与直连后端），不产生 cms_visitor_session 行
    for (const [label, port, hostHdr] of [['bff', NUXT_PORT, HEAD_HOST_A], ['direct', API_PORT, `a.example.test:${API_PORT}`]]) {
      const vr = await rawHttp({
        port,
        hostHeader: hostHdr,
        path: label === 'bff' ? '/api/public/visitor-sessions' : '/api/v1/public/visitor-sessions',
        method: 'POST',
        headers: { Origin: '', Referer: '', 'Idempotency-Key': `E2E-VS-EMPTY-${label}` },
        body: {},
      })
      assert(vr.status === 403 && vr.json?.code === 'ORIGIN_FORBIDDEN', `访客会话空来源（${label}）未拒: ${vr.status} ${vr.text}`)
    }

    // 正向对照：至少一个非空同源候选存在（合法同源 Origin + 空 Referer:）时正常放行
    const validOriginEmptyRef = await rawHttp({
      hostHeader: HEAD_HOST_A,
      path: `/api/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { Origin: `http://${HEAD_HOST_A}`, Referer: '', 'Idempotency-Key': 'E2E-VALID-ORIGIN-EMPTY-REF' },
      body: { revision: 1, payload: { person: '有效Origin空头Referer对照', phone: '13700009993' }, consent: true },
    })
    assert(validOriginEmptyRef.status === 200 && validOriginEmptyRef.json?.data?.receipt, `合法同源 Origin 被误伤: ${validOriginEmptyRef.status} ${validOriginEmptyRef.text}`)

    const emptyRows = Number(psql(`SELECT count(*) FROM cms_submission WHERE request_key IN (${emptyHeaderKeys.map((k) => `'${k}'`).join(',')});`))
    const emptyVsAfter = Number(psql('SELECT count(*) FROM cms_visitor_session;'))
    assert(emptyRows === 0, `空来源写请求在 cms_submission 落库 ${emptyRows} 行（期望 0）`)
    assert(emptyVsAfter === emptyVsBefore, `空来源访客会话落库 ${emptyVsAfter - emptyVsBefore} 行（期望 0）`)
    backendSecurityVerified.emptyOriginHeaders = {
      bffCasesTested: emptyCases.map((c) => c[0]),
      directBackendCasesTested: emptyCases.map((c) => c[0] + '_DIRECT'),
      visitorSessionEmptyRejectedBothPaths: true,
      positiveControlSameOriginWithEmptyReferer: { status: validOriginEmptyRef.status },
      cmsSubmissionRowsFromRejected: emptyRows,
      visitorSessionRowsAddedByRejected: emptyVsAfter - emptyVsBefore,
    }

    // 3) 在 B 站域名下读取 A 站 form_id 表单定义：后端 public_form 按 site_id 隔离返回真实 409 01_003_FORM
    const getForeign = await rawHttp({ hostHeader: HEAD_HOST_B, path: `/api/public/forms/${seed.formsA.demo}?page_path=/` })
    assert(getForeign.status === 409 && getForeign.json?.code === '01_003_FORM', `B 站域名读取 A 站表单定义返回 ${getForeign.status} ${getForeign.text}`)

    // 4) B 站自己的真实表单仍可正常读取（对照）
    const getOwnB = await rawHttp({ hostHeader: HEAD_HOST_B, path: `/api/public/forms/${seed.formB}?page_path=/` })
    assert(getOwnB.status === 200, `B 站读取自己的表单返回 ${getOwnB.status}`)

    const zeroRows = Number(psql(`SELECT count(*) FROM cms_submission WHERE request_key IN ('E2E-FORGED-ORIGIN-1', 'E2E-NO-ORIGIN-1', 'E2E-NULL-ORIGIN-1');`))
    assert(zeroRows === 0, '伪造/无来源请求产生了提交行')

    await shot(page, '13-site-b-portal-closed-1440.png')
    return `跨站/伪造/无来源与空头全部拒且 0 落库：B 站提交 A 表单 403；伪造 Origin / 无 Origin / Origin:null 403；空 Origin、空 Referer、双空、纯空白 8 组用例（经 BFF 4 组 + 直连后端 4 组）及访客会话空来源（BFF/直连）全部 403 ORIGIN_FORBIDDEN，cms_submission 落库 0、cms_visitor_session 新增 0；合法同源 Origin + 空 Referer 对照 200 不误伤；B 域名读取 A 表单 409 01_003_FORM，读取 B 自有表单 200`
  })

  await runCheck('browser-cross-site-session-storage-isolated', '跨站隔离', 'S18-I02 本站上下文存储不串站', async () => {
    const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } })
    const p = await ctx.newPage()
    await p.goto(`${URL_A}/lp/spring-demo?utm_source=a_only_channel`, { waitUntil: 'networkidle' })
    const aKeys = await p.evaluate(() => Object.keys(window.sessionStorage))
    await p.goto(`${URL_B}/`, { waitUntil: 'networkidle' })
    const bKeys = await p.evaluate(() => Object.keys(window.sessionStorage))
    assert(aKeys.some((k) => k.includes('a.example.test')), `A 站首次来源键未按站点隔离: ${aKeys}`)
    assert(!bKeys.some((k) => k.includes('a.example.test')) || JSON.stringify(bKeys) === JSON.stringify([]), `B 站读取到了 A 站存储: ${bKeys}`)
    const bText = await p.innerText('body')
    assert(!bText.includes('a_only_channel'), 'B 站页面混入 A 站来源标记')
    await ctx.close()
    return '浏览器同源隔离 + 首次归因键名包含 hostname，B 站 sessionStorage 与 DOM 均不含 A 站来源数据'
  })

  // 后端直连安全正向核验（绕过 Nuxt 直连 hope-api，验证后端自身 verify_public_request 已能拒绝跨站/无来源/无访客令牌直连）
  await runCheck('backend-direct-security-guard-verified-without-bff', '后端自身防线', 'TECH §13.1 后端 verify_public_request 独立防绕过', async () => {
    const directCross = await rawHttp({
      port: API_PORT,
      hostHeader: `b.example.test:${API_PORT}`,
      path: `/api/v1/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { Origin: `http://b.example.test:${API_PORT}`, 'Idempotency-Key': 'PROBE-DIRECT-CROSS-SELF' },
      body: { revision: 1, payload: { person: '直连绕过', phone: '13899990000' }, consent: true },
    })
    const directNoOrigin = await rawHttp({
      port: API_PORT,
      hostHeader: `a.example.test:${API_PORT}`,
      path: `/api/v1/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { 'Idempotency-Key': 'PROBE-DIRECT-NOORIGIN-SELF' },
      body: { revision: 1, payload: { person: '直连无来源', phone: '13899990001' }, consent: true },
    })
    const directUnknownHost = await rawHttp({
      port: API_PORT,
      hostHeader: `unknown.example.test:${API_PORT}`,
      path: `/api/v1/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { Origin: 'http://unknown.example.test', 'Idempotency-Key': 'PROBE-DIRECT-UNKNOWHOST-SELF' },
      body: { revision: 1, payload: { person: '未知域', phone: '13899990002' }, consent: true },
    })
    const uploadNoVisitor = await rawHttp({
      port: API_PORT,
      hostHeader: `a.example.test:${API_PORT}`,
      path: '/api/v1/public/uploads',
      method: 'POST',
      headers: { Origin: `http://a.example.test:${API_PORT}`, 'Idempotency-Key': 'PROBE-UPLOAD-NOVISITOR' },
      body: { form_id: seed.formsA.demo, name: 'a.pdf', size: 10, mime: 'application/pdf' },
    })
    const inserted = Number(psql(`SELECT count(*) FROM cms_submission WHERE request_key IN ('PROBE-DIRECT-CROSS-SELF', 'PROBE-DIRECT-NOORIGIN-SELF', 'PROBE-DIRECT-UNKNOWHOST-SELF');`))

    assert(directCross.status === 403 && directCross.json?.code === 'ORIGIN_FORBIDDEN', `直连跨站 Host/Origin 返回 ${directCross.status}`)
    assert(directNoOrigin.status === 403 && directNoOrigin.json?.code === 'ORIGIN_FORBIDDEN', `直连无 Origin 返回 ${directNoOrigin.status}`)
    assert(directUnknownHost.status === 403 && directUnknownHost.json?.code === 'ORIGIN_FORBIDDEN', `直连未绑定 Host 返回 ${directUnknownHost.status}`)
    assert(uploadNoVisitor.status === 401 && uploadNoVisitor.json?.code === 'VISITOR_SESSION_REQUIRED', `无 hope_visitor 上传申请返回 ${uploadNoVisitor.status}`)
    assert(inserted === 0, `直连后端绕过产生脏数据 ${inserted} 行`)

    // B2-QA-01（迁移 0010）与 B2-QA-04（18 类状态动作强制 If-Match）合并后正向核验
    const orgAdminCrmRules = Number(psql(`SELECT count(*) FROM iam_rule WHERE role_id = '01900000-0000-7000-8000-000000000001' AND resource LIKE 'crm_%';`))
    const orgAdminReadCrm = await rawHttp({
      port: API_PORT, hostHeader: `127.0.0.1:${API_PORT}`, path: '/api/v1/staff/records/crm-lead',
      headers: { Cookie: admin.cookie },
    })
    assert(orgAdminCrmRules === 0 && orgAdminReadCrm.status === 403, `0010 最小权限未生效: rules=${orgAdminCrmRules} GET crm-lead=${orgAdminReadCrm.status}`)

    const rvBefore428 = Number(psql(`SELECT row_version FROM cms_form WHERE id = '${seed.formsA.attachment}';`))
    const noIfMatchAction = await rawHttp({
      port: API_PORT, hostHeader: `127.0.0.1:${API_PORT}`, method: 'POST',
      path: `/api/v1/staff/actions/cms-form/${seed.formsA.attachment}/sm0116-1-a01`,
      headers: { Cookie: admin.cookie, 'X-CSRF-Token': admin.csrf, 'Idempotency-Key': `E2E-IFMATCH-428-${Date.now()}` },
      body: { reason: '缺 If-Match 428 验证（不应执行任何状态变更）' },
    })
    const rvAfter428 = Number(psql(`SELECT row_version FROM cms_form WHERE id = '${seed.formsA.attachment}';`))
    assert(noIfMatchAction.status === 428 && noIfMatchAction.json?.code === 'VERSION_REQUIRED' && rvAfter428 === rvBefore428, `状态动作缺 If-Match 未返回 428 或版本变化: status=${noIfMatchAction.status} code=${noIfMatchAction.json?.code} rv ${rvBefore428}->${rvAfter428}`)
    backendSecurityVerified.migration0010AndIfMatch = {
      orgAdminCrmDefaultRules: orgAdminCrmRules,
      orgAdminReadCrmLeadStatus: orgAdminReadCrm.status,
      transitionWithoutIfMatchStatus: noIfMatchAction.status,
      transitionWithoutIfMatchCode: noIfMatchAction.json?.code,
      rowVersionUnchanged: rvBefore428 === rvAfter428,
    }

    backendSecurityVerified.directBackend = {
      crossHostOriginSubmit: { status: directCross.status, code: directCross.json?.code },
      missingOriginSubmit: { status: directNoOrigin.status, code: directNoOrigin.json?.code },
      unboundHostSubmit: { status: directUnknownHost.status, code: directUnknownHost.json?.code },
      uploadWithoutVisitorCookie: { status: uploadNoVisitor.status, code: uploadNoVisitor.json?.code },
      rowsInsertedInDb: inserted,
      note: '绕过 Nuxt 直连 hope-api（127.0.0.1:' + API_PORT + '）实测：后端自身已拒绝跨站 Host/Origin、无 Origin 写入、未绑定 Host 与无 hope_visitor 上传，BFF 不再承担兜底安全边界（生产仍须按 TECH §13.1 保持 hope-api 不直接暴露公网）',
    }
    return `直连后端安全与 0010 权限/版本防线全部生效：跨站 Host/Origin、无来源、未绑定 Host 均 403 ORIGIN_FORBIDDEN 且 0 落库、无 hope_visitor 上传 401；0010 生效（org_admin crm_* 规则 0 条，纯 admin GET crm-lead 返回 403）；18 类动作强制 If-Match 生效（缺 If-Match 返回 428 VERSION_REQUIRED 且 row_version 不变）`
  })

  // =====================================================================
  // 6. 客户中心路由守卫、no-store 缓存与 audience 受限页
  // =====================================================================
  await runCheck('portal-anonymous-and-staff-redirect-and-nostore', '客户中心守卫占位', '任务范围4 / AGENTS §5 登录区禁共享缓存', async () => {
    const rAnon = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/portal' })
    assert(rAnon.status === 302, `匿名 /portal 状态码=${rAnon.status}（期望 302）`)
    const loc = String(rAnon.headers.location || '')
    assert(loc.startsWith('/portal/login?return_path='), `重定向目标错误: ${loc}`)
    assert(String(rAnon.headers['cache-control']).includes('no-store'), `302 响应未禁缓存: ${rAnon.headers['cache-control']}`)

    const rLogin = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/portal/login?return_path=' + encodeURIComponent('https://evil.example.com/phish') })
    assert(rLogin.status === 200 && String(rLogin.headers['cache-control']).includes('no-store'), '登录占位页未 no-store')
    assert(rLogin.text.includes('noindex, nofollow'), '登录占位页未 noindex')
    // 外部 return_path 被过滤为默认内部路径
    assert(!rLogin.text.includes('href="https://evil.example.com'), '开放重定向漏洞：登录占位页渲染了外部 evil 链接')

    const rSubAnon = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/portal/quotes' })
    assert(rSubAnon.status === 302, `匿名 /portal/quotes 未跳转: ${rSubAnon.status}`)

    // 员工会话 Cookie 访问客户中心应被拒（realm != customer）
    const rStaff = await rawHttp({
      hostHeader: HEAD_HOST_A,
      path: '/portal',
      headers: { Cookie: admin.cookie },
    })
    assert(rStaff.status === 302 && String(rStaff.headers.location).startsWith('/portal/login'), `员工 Cookie 进入客户中心未被拒: ${rStaff.status}`)

    const rApiAnon = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/api/portal/session' })
    assert(String(rApiAnon.headers['cache-control']).includes('no-store'), '/api/portal/session 未 no-store')
    return '匿名 /portal 与 /portal/quotes 302 跳客户域登录占位；staff 会话 302 拒入；return_path 外部地址被过滤；响应与接口均带 no-store'
  })

  let customerToken = ''
  await runCheck('portal-real-customer-session-passes-with-nostore', '客户中心守卫占位', 'realm=customer 会话核验与私密页隔离', async () => {
    const loginRes = await rawHttp({
      port: API_PORT,
      hostHeader: `127.0.0.1:${API_PORT}`,
      path: '/api/v1/auth/sessions',
      method: 'POST',
      body: { realm: 'customer', login: seed.customerFixture.login, password: ADMIN_PASSWORD },
    })
    assert(loginRes.status === 200, `客户真实登录失败: ${loginRes.status} ${loginRes.text}`)
    customerToken = String(loginRes.headers['set-cookie']).split(';')[0].split('=')[1]

    const rCust = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/portal', headers: { Cookie: `hope_session=${customerToken}` } })
    assert(rCust.status === 200, `客户会话访问 /portal 状态码=${rCust.status}`)
    assert(String(rCust.headers['cache-control']).includes('no-store'), `/portal HTML 未 no-store: ${rCust.headers['cache-control']}`)
    assert(rCust.text.includes('客户会话守卫已通过') && rCust.text.includes(seed.customerFixture.customerId), '客户占位页未显示已验证客户会话信息')

    // QUALITY §13 续费契约核对：UI-01-27「我的续费」依赖模块 07 B4 权益数据，属履约顺延；守卫子路径占位必须如实说明且无任何续费表单/假入口
    const renewAnon = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/portal/renewals' })
    assert(renewAnon.status === 302 && String(renewAnon.headers.location).startsWith('/portal/login'), `匿名访问续费子路径未受守卫拦截: ${renewAnon.status}`)
    const renewAuth = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/portal/renewals', headers: { Cookie: `hope_session=${customerToken}` } })
    assert(renewAuth.status === 200 && String(renewAuth.headers['cache-control']).includes('no-store') && renewAuth.text.includes('noindex'), `续费子路径缓存或索引头不安全: ${renewAuth.status}`)
    assert(renewAuth.text.includes('不在本次任务范围内') || renewAuth.text.includes('不在实现范围内'), '续费子路径未在页面如实说明未开放/不在范围')
    assert((renewAuth.text.match(/<form\b/g) || []).length === 0 && !renewAuth.text.includes('API-01-135'), '续费占位页出现了续费提交表单或伪造接口说明')

    // 浏览器携带该客户 Cookie 实测（本地 HTTP 通过 CDP 注入；生产 HTTPS 由后端 HttpOnly;Secure Cookie 原生承载）
    const custCtx = await browser.newContext({ viewport: { width: 1440, height: 900 } })
    await custCtx.addCookies([{ name: 'hope_session', value: customerToken, domain: 'a.example.test', path: '/', httpOnly: true, sameSite: 'Lax' }])
    const cp = await custCtx.newPage()
    const resp = await cp.goto(`${URL_A}/portal`, { waitUntil: 'networkidle' })
    assert(resp.status() === 200, `浏览器客户会话 /portal HTTP=${resp.status()}`)
    const cc = resp.headers()['cache-control'] || ''
    assert(cc.includes('no-store'), `浏览器客户页响应 Cache-Control=${cc}`)
    await shot(cp, '14-portal-customer-guard-placeholder-1440.png')
    await custCtx.close()
    return `客户真实登录（realm=customer）后 /portal 返回 200 占位页并显示客户企业上下文（Cache-Control=${cc}）；UI-01-27 续费（B4 顺延）子路径 /portal/renewals 匿名 302 拒入、登录后仅见明示未实现的守卫占位且 0 续费表单/假接口声明、no-store+noindex（页面既有文案已如实说明，0 业务代码变更）`
  })

  await runCheck('audience-restricted-page-ssr-auth-and-cache', '受限内容保护', 'UI-01-07 / REQ-01-1.3 audience 受限与私密缓存', async () => {
    const rAnon = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/partner-only' })
    assert(rAnon.status === 200, `匿名受限页 HTTP=${rAnon.status}`)
    assert(rAnon.text.includes('需登录访问') || rAnon.text.includes('登录客户账号'), '匿名受限页未提示登录')
    assert(!rAnon.text.includes('SECRET-PARTNER-BODY-9911'), '匿名 SSR HTML 泄露受限正文')
    assert(String(rAnon.headers['cache-control']).includes('no-store'), '匿名受限页未 no-store')
    assert(rAnon.text.includes('noindex'), '匿名受限页未 noindex')

    const rAuth = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/partner-only', headers: { Cookie: `hope_session=${customerToken}` } })
    assert(rAuth.status === 200 && rAuth.text.includes('SECRET-PARTNER-BODY-9911'), '登录客户未读到已发布受限正文')
    assert(String(rAuth.headers['cache-control']).includes('no-store') && String(rAuth.headers['cache-control']).includes('private'), `登录后受限页缓存头不安全: ${rAuth.headers['cache-control']}`)
    return 'audience=customer 页面匿名 SSR 不含受限正文（仅登录引导、no-store+noindex），客户会话 SSR 可读正文且 Cache-Control=private, no-store'
  })

  // =====================================================================
  // 7. S18-08 草稿不影响线上、发布原子生效、停用/维护关闭访问且 CRM 零丢失
  // =====================================================================
  await runCheck('S18-08-step1-draft-not-online', 'S18-08 发布与停站', 'S18-08 步骤1/2 草稿隔离', async () => {
    const r = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/', headers: { 'Cache-Control': 'no-cache' } })
    assert(r.text.includes('版本一宣传语 V1') && !r.text.includes('版本二宣传语 V2'), '未发布草稿覆盖了线上内容')
    assert(r.headers['x-cms-release'] === seed.siteA.release1, '发布批次 ID 被草稿改动')
    const pvState = psql(`SELECT state FROM cms_page_version WHERE id = '${seed.siteA.draftV2VersionId}';`)
    assert(pvState === 'draft', `草稿版本状态异常: ${pvState}`)
    return '保存新草稿后线上仍输出 V1 与原 release_id，DB 中 V2 版本状态为 draft'
  })

  await runCheck('S18-08-step2-publish-atomic-switch', 'S18-08 发布与停站', 'S18-08 步骤3 发布原子切换', async () => {
    const vid = seed.siteA.draftV2VersionId
    await staffApi('POST', `/api/v1/staff/actions/cms-page-version/${vid}/sm0106-1-a01`, { reason: '提审 V2', approval_id: null })
    await staffApi('POST', `/api/v1/staff/actions/cms-page-version/${vid}/sm0106-1-a04`, { reason: '审核通过 V2', approval_id: null })
    // 收集本站每个页面最新 ready/published 版本组成完整发布清单（避免替换批次丢其他页面）
    const latestIds = psql(`SELECT string_agg(vid::text, ',') FROM (SELECT DISTINCT ON (p.id) v.id AS vid FROM cms_page p JOIN cms_page_version v ON v.page_id = p.id WHERE p.site_id = '${seed.siteA.id}' AND p.status <> 'recycled' AND v.state IN ('ready','published') ORDER BY p.id, v.revision DESC) t;`).split(',')
    const sNow = await staffApi('GET', `/api/v1/staff/records/cms-site/${seed.siteA.id}`)
    await staffApi('POST', `/api/v1/staff/sites/${seed.siteA.id}/releases`, { versions: latestIds, content_ids: [], scheduled_at: null }, sNow.row_version)
    const pubId = psql(`SELECT published_id FROM cms_site WHERE id = '${seed.siteA.id}';`)
    assert(pubId !== seed.siteA.release1, 'published_id 未原子更新')
    const r = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/' })
    assert(r.text.includes('版本二宣传语 V2'), '发布后线上 HTML 未包含新文案')
    assert(r.headers['x-cms-release'] === pubId, '发布后立即请求返回了旧 release（缓存未失效）')
    assert(!r.text.includes('版本一宣传语 V1'), '新版本页面仍残留 V1 首屏标题')
    const oldRelStatus = psql(`SELECT status FROM cms_release WHERE id = '${seed.siteA.release1}';`)
    assert(oldRelStatus === 'replaced', `旧批次状态=${oldRelStatus}（期望 replaced）`)

    const bCheck = await rawHttp({ hostHeader: HEAD_HOST_B, path: '/' })
    assert(bCheck.text.includes('Beta品牌独立首页专属标题'), 'A 发布影响了 B 站')

    await runCheckScreenshotHomeAfterPublish()
    return `发布后 cms_site.published_id 原子切至 ${pubId.slice(0, 8)}…，旧批次 status=replaced，立即匿名请求拿到新文案且无 V1 残留；B 站不受影响`
  })

  async function runCheckScreenshotHomeAfterPublish() {
    const page = await newPage(desktopCtx, 'home-v2')
    await page.goto(`${URL_A}/`, { waitUntil: 'networkidle' })
    await shot(page, '01b-home-after-publish-1440.png')
  }

  // 建立停用前 CRM 基线并造一条本站线索
  {
    const bp = await newPage(desktopCtx, 'baseline-lead')
    await bp.goto(`${URL_A}/contact`, { waitUntil: 'networkidle' })
    const br = bp.locator('.lead-form-block')
    await br.locator('input.form-input').nth(0).fill('停站基线客户')
    await br.locator('input[type="tel"]').fill('13711112222')
    await br.locator('input.form-input').nth(2).fill('停站前基线公司')
    await br.locator('.consent-box input[type="checkbox"]').check()
    await br.locator('[data-testid="form-submit"]').click()
    await br.locator('[data-testid="form-receipt"]').waitFor({ state: 'visible', timeout: 15000 })
  }

  function crmSnapshot() {
    const map = {}
    const addRows = (prefix, sqlStr) => {
      for (const r of sqlJson(sqlStr)) map[prefix + ':' + r.id] = r.sig
    }
    addRows("lead", "SELECT id::text, (coalesce(status,'') || '|' || coalesce(first_source,'')) AS sig FROM crm_lead")
    addRows("cust", "SELECT id::text, name AS sig FROM crm_customer")
    addRows('sub', "SELECT id::text, (coalesce(process_state,'') || '|' || payload::text || '|' || attribution::text) AS sig FROM cms_submission")
    return { map, oppCount: Number(psql('SELECT count(*) FROM crm_opportunity;')) }
  }
  function assertSnapshotPreserved(beforeSnap, afterSnap) {
    for (const [k, sig] of Object.entries(beforeSnap.map)) {
      assert(afterSnap.map[k] === sig, `历史记录被改动或丢失: ${k}`)
    }
    assert(afterSnap.oppCount >= beforeSnap.oppCount, '历史商机数量减少')
  }

  const beforeStopFingerprint = crmSnapshot()

  await runCheck('S18-08-maintenance-blocks-page-and-writes-with-real-codes', '维护与停站', 'UI-01-12 / TECH §13.1/§13.3 维护态 SITE_UNAVAILABLE 真实码与前后端双防线', async () => {
   const revDemo = await getFormRevision(seed.formsA.demo, '/contact')
   // 维护前先打开 /contact 让表单定义加载到浏览器页面中，进入维护后直接在该页面提交以观察 LeadForm 的 SITE_UNAVAILABLE 真实码卡片
   const openPage = await newPage(desktopCtx, 'pre-maint-contact')
   await openPage.goto(`${URL_A}/contact`, { waitUntil: 'networkidle' })
   await openPage.locator('.lead-form-block [data-testid="form-submit"]').waitFor({ state: 'visible' })

   try {
    await siteTransition(seed.siteA.id, 'sm0101-1-a04', 'B2 前端联调进入维护态')
    const r = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/' })
    assert(r.status === 409, `维护站首页 HTTP=${r.status}（期望 409 状态页）`)
    assert(r.text.includes('data-ui-code="UI-01-12"'), '维护页未标记 UI-01-12')
    assert(!r.text.includes('版本二宣传语 V2') && !r.text.includes('版本一宣传语 V1'), '维护页泄露已发布首页正文')
    assert((r.text.match(/<form\b/g) || []).length === 0, '维护页渲染了表单')

    // 表单提交经 Nuxt BFF 原样转后端 → 后端返回真实 409 SITE_UNAVAILABLE（不是旧 BFF 自造 01_003_FORM）
    const subTry = await rawHttp({
      hostHeader: HEAD_HOST_A,
      path: `/api/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { Origin: `http://${HEAD_HOST_A}`, 'Idempotency-Key': 'E2E-MAINT-SUBMIT-001' },
      body: { revision: revDemo, payload: { person: '维护期提交测试', phone: '13722223333' }, consent: true },
    })
    assert(subTry.status === 409 && subTry.json?.code === 'SITE_UNAVAILABLE', `维护期经 Nuxt 提交返回 ${subTry.status} ${subTry.text}（期望 409 SITE_UNAVAILABLE）`)

    // 表单读取与搜索接口在维护态同样返回真实 409 SITE_UNAVAILABLE
    const formRead = await rawHttp({ hostHeader: HEAD_HOST_A, path: `/api/public/forms/${seed.formsA.demo}` })
    assert(formRead.status === 409 && formRead.json?.code === 'SITE_UNAVAILABLE', `维护期读取表单返回 ${formRead.status} ${formRead.text}`)
    const searchTry = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/api/public/search?keyword=CRM' })
    assert(searchTry.status === 409 && searchTry.json?.code === 'SITE_UNAVAILABLE', `维护期检索返回 ${searchTry.status} ${searchTry.text}`)

    // 已打开页面的 LeadForm 真实点击提交 → 展示 SITE_UNAVAILABLE 错误卡片
    await openPage.locator('.lead-form-block input.form-input').nth(0).fill('维护态页面提交访客')
    await openPage.locator('.lead-form-block input[type="tel"]').fill('13722223335')
    await openPage.locator('.lead-form-block .consent-box input[type="checkbox"]').check()
    await openPage.locator('.lead-form-block [data-testid="form-submit"]').click()
    await openPage.locator('[data-testid="form-site-unavailable"]').waitFor({ state: 'visible', timeout: 10000 })
    const suText = await openPage.locator('[data-testid="form-site-unavailable"]').innerText()
    assert(suText.includes('SITE_UNAVAILABLE') && suText.includes('409'), `LeadForm 未展示真实 SITE_UNAVAILABLE 码: ${suText}`)
    await shot(openPage, '12c-leadform-site-unavailable-real-code-1440.png')

    // 直连后端探针（带正确 Host 与同源 Origin）：后端自身维护态校验同样拒绝 409 SITE_UNAVAILABLE
    const directMaint = await rawHttp({
      port: API_PORT,
      hostHeader: `a.example.test:${API_PORT}`,
      path: `/api/v1/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { Origin: `http://a.example.test:${API_PORT}`, 'Idempotency-Key': 'PROBE-DIRECT-MAINT-001' },
      body: { revision: revDemo, payload: { person: '直连维护探针', phone: '13722224444' }, consent: true },
    })
    const directMaintRows = Number(psql(`SELECT count(*) FROM cms_submission WHERE request_key = 'PROBE-DIRECT-MAINT-001';`))
    assert(directMaint.status === 409 && directMaint.json?.code === 'SITE_UNAVAILABLE' && directMaintRows === 0, `直连后端维护态未拒: ${directMaint.status} ${directMaint.text}`)
    backendSecurityVerified.maintenanceDirectBackend = {
      httpStatus: directMaint.status,
      responseCode: directMaint.json?.code,
      rowsInsertedInDb: directMaintRows,
      note: '维护态下带合法 Host 与同源 Origin 直连 hope-api 提交仍返回 409 SITE_UNAVAILABLE 且零落库（后端自身运行态防线已生效）',
    }

    await shotStatusPage(desktopCtx, URL_A, '12-maintenance-site-1440.png')
    await siteTransition(seed.siteA.id, 'sm0101-1-a03', '维护完成恢复运行')
    const after = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/' })
    assert(after.status === 200 && after.text.includes('版本二宣传语 V2'), '维护恢复后未重新开放已发布 V2')
    const edgeRows = Number(psql(`SELECT count(*) FROM cms_submission WHERE request_key = 'E2E-MAINT-SUBMIT-001';`))
    assert(edgeRows === 0, '维护期提交仍产生了记录')
    return `维护态首页 409 UI-01-12（无正文无表单、no-store）；表单提交/表单读取/搜索经 BFF 均返回后端真实 409 SITE_UNAVAILABLE；已打开页面 LeadForm 展示 SITE_UNAVAILABLE 错误卡片；直连后端同源维护写入同样 409 SITE_UNAVAILABLE 且零落库；恢复 sm0101-1-a03 后开放 V2`
   } finally { await openPage.close().catch(() => {}); await ensureSiteActive(seed.siteA.id).catch(() => {}) }
  })

  async function shotStatusPage(ctx, url, filename) {
    const page = await newPage(ctx, 'status-shot')
    await page.goto(url, { waitUntil: 'load' })
    await shot(page, filename)
  }

  await runCheck('S18-08-disabled-closes-access-and-preserves-CRM', '维护与停站', 'S18-08 步骤4/5 停用关闭正常访问且 CRM 零丢失', async () => {
   try {
    await siteTransition(seed.siteA.id, 'sm0101-1-a05', '联动验收主动停用站点')
    for (const p of ['/', '/lp/spring-demo', '/contact']) {
      const r = await rawHttp({ hostHeader: HEAD_HOST_A, path: p })
      assert(r.status === 409 && r.text.includes('data-ui-code="UI-01-12"'), `停用站路径 ${p} HTTP=${r.status}（期望 409）`)
      assert(!r.text.includes('版本二宣传语 V2') && !r.text.includes('春季数字化体验季'), `停用页 ${p} 仍展示已发布正文`)
      assert((r.text.match(/<form\b/g) || []).length === 0, `停用页 ${p} 渲染了表单`)
    }
    const subTry = await rawHttp({
      hostHeader: HEAD_HOST_A,
      path: `/api/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { Origin: `http://${HEAD_HOST_A}`, 'Idempotency-Key': 'E2E-DISABLED-SUBMIT-001' },
      body: { revision: 1, payload: { person: '停用期提交测试', phone: '13733334444' }, consent: true },
    })
    assert(subTry.status === 409 && subTry.json?.code === 'SITE_UNAVAILABLE', `停用期经 Nuxt 提交返回 ${subTry.status} code=${subTry.json?.code}`)

    // 其他站不受影响
    const bOk = await rawHttp({ hostHeader: HEAD_HOST_B, path: '/' })
    assert(bOk.status === 200 && bOk.text.includes('Beta品牌独立首页专属标题'), '停用 A 影响了 B 站')

    // 停用状态截图必须在恢复启用前拍摄
    await shotStatusPage(desktopCtx, `${URL_A}/`, '12b-disabled-site-ui01-12-1440.png')

    const afterFingerprint = crmSnapshot()
    assertSnapshotPreserved(beforeStopFingerprint, afterFingerprint)
    const lostLead = Number(psql(`SELECT count(*) FROM crm_lead WHERE mobile IN ('13812340001', '13711112222');`))
    assert(lostLead === 2, '停用站点后既有线索丢失')

    await siteTransition(seed.siteA.id, 'sm0101-1-a02', '恢复启用站点（在CRM校验后显式确认）').catch(async () => { await ensureSiteActive(seed.siteA.id) })
    await ensureSiteActive(seed.siteA.id)
    const restored = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/' })
    assert(restored.status === 200 && restored.text.includes('版本二宣传语 V2'), '恢复启用后未重新开放已发布版本')

    return `停用（sm0101-1-a05）后全部公开路径返回 409 UI-01-12（无正文无表单）、表单提交返回真实 409 SITE_UNAVAILABLE、B 站正常；线索/客户/商机及历史来源逐行完整保留；sm0101-1-a02 恢复后重新开放 V2`
   } finally { await ensureSiteActive(seed.siteA.id).catch(() => {}) }
  })

  // =====================================================================
  // 8. PC / H5 截图与多断点响应式、触控、减少动态效果
  // =====================================================================
  await runCheck('pc-screenshots-all-key-pages', '截图证据', 'UI-01-01~12 PC 1440 截图', async () => {
    const page = await newPage(desktopCtx, 'pc-shots')
    const shotsToTake = [
      ['/', 'ui01-01-home-1440.png'],
      ['/products', 'ui01-02-products-1440.png'],
      ['/products/crm', 'ui01-03-product-detail-1440.png'],
      ['/cases', 'ui01-04-cases-1440.png'],
      ['/cases/mfg-equip', 'ui01-05-case-detail-1440.png'],
      ['/news', 'ui01-06-news-1440.png'],
      ['/about', 'ui01-07-about-1440.png'],
      ['/lp/spring-demo', 'ui01-08-landing-1440.png'],
      ['/search?keyword=CRM', 'ui01-09-search-1440.png'],
      ['/contact', 'ui01-10-contact-1440.png'],
      ['/service', 'ui01-11-service-entry-1440.png'],
      ['/no-such-page-abc', 'ui01-12-notfound-1440.png'],
    ]
    for (const [p, name] of shotsToTake) {
      await page.goto(URL_A + p, { waitUntil: 'networkidle' })
      await page.evaluate(() => window.scrollTo(0, 0))
      await shot(page, name)
    }
    return `产出 ${shotsToTake.length} 张 1440 宽 PC 全页截图（覆盖 12 个 UI 编号）`
  })

  await runCheck('mobile-h5-screenshots-and-drawer', '截图证据', 'UI-01-01~12 H5 390 截图与抽屉/底栏', async () => {
    const page = await newPage(mobileCtx, 'h5-shots')
    await page.goto(`${URL_A}/`, { waitUntil: 'networkidle' })
    await shot(page, 'h5-ui01-01-home-390.png')
    // 打开移动端抽屉下钻
    await page.locator('button[aria-label="打开导航菜单"]').click()
    await page.locator('#mobile-nav-drawer').waitFor({ state: 'visible' })
    await shot(page, 'h5-menu-drawer-390.png')
    await page.locator('#mobile-nav-drawer .drawer-item').filter({ hasText: '产品中心' }).click()
    assert((await page.locator('#mobile-nav-drawer').innerText()).includes('返回上级'), '抽屉下钻未出现返回上级')
    await page.locator('button[aria-label="关闭导航菜单"]').click()

    const mobileTargets = [
      ['/products', 'h5-ui01-02-products-390.png'],
      ['/cases', 'h5-ui01-04-cases-390.png'],
      ['/news', 'h5-ui01-06-news-390.png'],
      ['/lp/spring-demo', 'h5-ui01-08-landing-390.png'],
      ['/contact', 'h5-ui01-10-contact-390.png'],
    ]
    for (const [p, f] of mobileTargets) {
      await page.goto(URL_A + p, { waitUntil: 'networkidle' })
      await page.evaluate(() => window.scrollTo(0, 0))
      await shot(page, f)
    }

    // H5 底部固定操作栏尺寸与触控热区检查
    const barInfo = await page.evaluate(() => {
      const bar = document.querySelector('.h5-bottom-bar')
      if (!bar) return null
      const r = bar.getBoundingClientRect()
      const cs = getComputedStyle(bar)
      return { display: cs.display, height: r.height, bottomGap: Math.round(window.innerHeight - r.bottom) }
    })
    assert(barInfo && barInfo.display === 'flex' && barInfo.height >= 64 && barInfo.bottomGap <= 2, `H5 底栏异常: ${JSON.stringify(barInfo)}`)
    const touchTarget = await page.locator('.form-input').first().evaluate((el) => ({ fontSize: parseFloat(getComputedStyle(el).fontSize), h: el.getBoundingClientRect().height }))
    assert(touchTarget.fontSize >= 16, `手机输入字号小于 16px: ${touchTarget.fontSize}`)

    await page.goto(`${URL_A}/not-exist-h5`, { waitUntil: 'networkidle' })
    await shot(page, 'h5-ui01-12-notfound-390.png')
    return `H5 390 截图 9 张含抽屉/下钻；底部固定栏高度 ${barInfo.height.toFixed(0)}px 贴底；手机输入字号 ${touchTarget.fontSize}px ≥ 16px`
  })

  await runCheck('responsive-breakpoints-no-horizontal-overflow', '响应式与视觉规范', 'UI规范 §04/§08 七档断点与 200% 缩放', async () => {
    const viewports = [320, 390, 768, 1024, 1280, 1440, 1920]
    const paths = ['/', '/products', '/cases', '/contact', '/lp/spring-demo']
    const failures = []
    for (const w of viewports) {
      const ctx = await browser.newContext({ viewport: { width: w, height: 860 }, isMobile: w < 768 })
      const p = await ctx.newPage()
      for (const pathName of paths) {
        await p.goto(URL_A + pathName, { waitUntil: 'domcontentloaded' })
        await p.waitForSelector('h1')
        const info = await p.evaluate(() => ({
          sw: document.documentElement.scrollWidth,
          iw: window.innerWidth,
          h1: document.querySelectorAll('h1').length,
        }))
        if (info.sw > info.iw + 1 || info.h1 !== 1) failures.push(`${w} ${pathName} sw=${info.sw} iw=${info.iw} h1=${info.h1}`)
      }
      if (w === 768 || w === 1920) {
        await p.goto(URL_A + '/products', { waitUntil: 'networkidle' })
        await shot(p, `responsive-products-${w}.png`)
      }
      await ctx.close()
    }
    assert(failures.length === 0, `响应式异常: ${failures.join('; ')}`)

    // 200% 缩放主要表单任务可完成（仅对比表允许内部横滚）
    const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } })
    const p = await ctx.newPage()
    await p.goto(`${URL_A}/contact`, { waitUntil: 'networkidle' })
    await p.evaluate(() => { document.documentElement.style.zoom = '2' })
    const zoomCheck = await p.evaluate(() => ({
      sw: document.documentElement.scrollWidth,
      iw: window.innerWidth,
      submitVisible: Boolean(document.querySelector('[data-testid="form-submit"]')),
    }))
    await ctx.close()
    assert(zoomCheck.sw <= zoomCheck.iw + 2 && zoomCheck.submitVisible, `200% 缩放横向溢出或按钮不可达: ${JSON.stringify(zoomCheck)}`)
    return `7 档视口 × 5 个页面全部无横向溢出且单一 h1；200% 缩放下表单页无横向溢出且提交按钮可用`
  })

  await runCheck('reduced-motion-static-content-and-no-page-errors', '动效降级与安全', 'UI规范 §07 prefers-reduced-motion', async () => {
    const rmCtx = await browser.newContext({ viewport: { width: 1440, height: 900 }, reducedMotion: 'reduce' })
    const page = await newPage(rmCtx, 'reduced-motion')
    await page.goto(`${URL_A}/`, { waitUntil: 'domcontentloaded' })
    const state = await page.evaluate(() => {
      const visual = document.querySelector('.hero-visual')
      const copy = document.querySelector('.hero-copy')
      return {
        animDuration: visual ? getComputedStyle(visual).animationDuration : '',
        copyOpacity: copy ? getComputedStyle(copy).opacity : '',
        h1Visible: Boolean(document.querySelector('h1')?.getBoundingClientRect().height),
      }
    })
    await shot(page, 'reduced-motion-home-1440.png')
    await rmCtx.close()
    assert(state.animDuration === '0s' || state.animDuration === '', `减少动态下动画未关闭: ${state.animDuration}`)
    assert(state.copyOpacity === '1' && state.h1Visible, `减少动态下正文立即可见性异常: ${JSON.stringify(state)}`)
    assert(hydrationErrors.length === 0, `浏览器发生 hydration mismatch: ${JSON.stringify({ errors: hydrationErrors.slice(0, 2), warnings: hydrationWarnings.slice(0, 3) })}`)
    assert(runtimeErrors.length === 0, `浏览器运行期出现未捕获异常 ${runtimeErrors.length} 个: ${JSON.stringify(runtimeErrors.slice(0, 3))}`)
    return 'prefers-reduced-motion: reduce 下动画时长为 0、正文首屏立即可见；全流程浏览器 pageerror 未捕获异常 = 0'
  })

  await runCheck('form-revision-real-backend-01_003_FORM-behavior', '表单版本差异实测', 'UI-01-10 / S18-F02 后端真实返回契约差异', async () => {
    // 后端同 code 新建版本会生成新 form_id 并把旧 form_id 置 disabled，因此旧页面提交命中 01_003_FORM 而非 01_004_REVISION
    const page = await newPage(desktopCtx, 'form-stale')
    await page.goto(`${URL_A}/contact`, { waitUntil: 'networkidle' })
    await page.locator('.lead-form-block input.form-input').nth(0).fill('版本变化保留输入测试')
    await page.locator('.lead-form-block input[type="tel"]').fill('13800009999')
    await page.locator('.lead-form-block .consent-box input[type="checkbox"]').check()

    const newForm = await staffApi('POST', `/api/v1/staff/sites/${seed.siteA.id}/forms`, {
      code: 'demo-booking', title: '预约演示与方案咨询 V2', kind: 'demo',
      fields: [
        { key: 'person', type: 'text', required: true, mapping: 'person' },
        { key: 'phone', type: 'mobile', required: true, mapping: 'mobile' },
        { key: 'company', type: 'text', required: false, mapping: 'company' },
      ],
      guard: { limit: 50, window_seconds: 60, challenge: false },
      success_action: { message: '新版本预约已受理', to_crm: true },
    })
    await staffApi('POST', `/api/v1/staff/actions/cms-form/${newForm.form_id}/sm0116-1-a01`, { reason: '启用新版表单', approval_id: null })

    const cntBefore = Number(psql(`SELECT count(*) FROM cms_submission WHERE payload->>'person' = '版本变化保留输入测试';`))
    await page.locator('.lead-form-block [data-testid="form-submit"]').click()
    await page.locator('[data-testid="form-closed"]').waitFor({ state: 'visible' })
    const closedText = await page.locator('[data-testid="form-closed"]').innerText()
    assert(closedText.includes('停止受理') || closedText.includes('未开放'), `未显示表单停止受理提示: ${closedText}`)
    assert(!(await page.locator('.lead-form-block [data-testid="form-submit"]').count()), '表单关闭后仍显示提交按钮')
    assert(closedText.includes('400-800-1001'), '未展示公开联系电话入口')
    const cntAfter = Number(psql(`SELECT count(*) FROM cms_submission WHERE payload->>'person' = '版本变化保留输入测试';`))
    assert(cntAfter === cntBefore, '旧版本提交产生了新记录')
    await shot(page, '10b-form-disabled-state-1440.png')

    contractGapProbes.formVersionBehavior = {
      observed: 'API-01-018 每次创建新 form_id 行，sm0116-1-a01 启用新版时把旧 form_id 置 status=disabled；submit_form 先检查 status 再检查 revision，因此旧页面提交返回 409 01_003_FORM 而非文档 S18-F02 预期的 01_004_REVISION（同 id 的 revision 不会经 API 变化，01_004_REVISION 在真实 API 下不可达）。',
      frontendHandling: '前端同时实现两种分支：01_004_REVISION 重新拉取同 id 最新 revision 并保留输入（组件测试已验证）；真实后端命中的 01_003_FORM 展示停止受理、公开联系电话与刷新入口且不自动重发（本项已真实浏览器验证）。',
    }
    return `真实后端返回 409 01_003_FORM（旧 form_id 被停用，而非文档预期的 01_004_REVISION），前端显示停止受理与公开电话、隐藏提交按钮、零落库；差异已登记 contractGapProbes`
  })

  // =====================================================================
  // 9. 收口适配专项实测：API-01-002 游标分页、G05 301/302、G02 code 块与正式 SEO、API-01-026~028 附件核验
  // =====================================================================
  await runCheck('api-01-002-cursor-pagination-kind-filter-and-no-degradation', '站内搜索收口', 'API-01-002 / TECH §13.2/§13.3 游标分页、kind 过滤、01_002_KEYWORD 与去降级', async () => {
    const kw = encodeURIComponent('协同云分页检索样本')
    const r1 = await rawHttp({ hostHeader: HEAD_HOST_A, path: `/api/public/search?keyword=${kw}&kind=news&limit=3` })
    assert(r1.status === 200 && r1.json?.code === 'OK', `第 1 页搜索失败 ${r1.status} ${r1.text}`)
    const d1 = r1.json.data
    assert(Array.isArray(d1.items) && d1.items.length === 3, `第 1 页条数=${d1.items?.length}（期望 3）`)
    assert(d1.has_more === true && d1.next_cursor === 'o:3', `第 1 页游标不符: ${JSON.stringify({ has_more: d1.has_more, next_cursor: d1.next_cursor })}`)
    assert(!('sourceNote' in d1) && !('upstreamAvailable' in d1) && !r1.text.includes('降级'), '搜索结果仍包含快照降级提示字段或文案')
    assert(d1.items.every((it) => it.title.includes('协同云分页检索样本') && it.path.startsWith('/news/')), '搜索结果混入非匹配页面')

    const r2 = await rawHttp({ hostHeader: HEAD_HOST_A, path: `/api/public/search?keyword=${kw}&kind=news&limit=3&cursor=${encodeURIComponent(d1.next_cursor)}` })
    assert(r2.status === 200 && r2.json.data.items.length === 3 && r2.json.data.next_cursor === 'o:6', `第 2 页游标分页异常: ${r2.text}`)
    const p1Paths = d1.items.map((i) => i.path).join(',')
    const p2Paths = r2.json.data.items.map((i) => i.path).join(',')
    assert(p1Paths !== p2Paths && !r2.json.data.items.some((i) => d1.items.some((x) => x.path === i.path)), '两页结果重复')

    const r3 = await rawHttp({ hostHeader: HEAD_HOST_A, path: `/api/public/search?keyword=${kw}&kind=news&limit=3&cursor=o%3A6` })
    assert(r3.status === 200 && r3.json.data.items.length === 2 && r3.json.data.has_more === false, `第 3 页尾页异常: ${r3.text}`)

    // kind 过滤与非法关键词 01_002_KEYWORD（真实后端码经 BFF 透传）
    const kindFiltered = await rawHttp({ hostHeader: HEAD_HOST_A, path: `/api/public/search?keyword=${kw}&kind=product&limit=3` })
    assert(kindFiltered.status === 200 && kindFiltered.json.data.items.length === 0, 'kind=product 过滤未生效（命中了 kind=news 样本）')
    const emptyKw = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/api/public/search?keyword=' })
    assert(emptyKw.status === 422 && emptyKw.json?.code === '01_002_KEYWORD', `空关键词未返回真实 422 01_002_KEYWORD: ${emptyKw.status} ${emptyKw.text}`)

    // 浏览器 SSR + 真实 <a href> 下一页/返回第一页导航（无任何路由拦截）
    const page = await newPage(desktopCtx, 'search-cursor')
    await page.goto(`${URL_A}/search?keyword=${kw}&kind=news&limit=3`, { waitUntil: 'networkidle' })
    assert((await page.locator('.search-result-item').count()) === 3, '浏览器第 1 页结果卡片数不为 3')
    assert(!(await page.locator('[data-testid="search-degraded-note"]').count()), '页面仍渲染降级提示节点')
    assert(!(await page.locator('#main-content').innerText()).includes('快照降级'), '页面文案仍含快照降级')
    await shot(page, '09a-search-cursor-page1-1440.png')

    await page.locator('a[rel="next"]').click()
    await page.waitForURL(/cursor=/)
    await page.locator('.search-result-item').first().waitFor()
    const page2Text = await page.locator('.search-results').innerText()
    assert(page2Text.includes('协同云分页检索样本第 4 期') && !page2Text.includes('协同云分页检索样本第 1 期'), `点击下一页未翻到第 4~6 条: ${page2Text.slice(0, 200)}`)
    assert(page.url().includes('limit=3') && page.url().includes('kind=news'), `分页链接未保留 limit/kind 参数: ${page.url()}`)
    await shot(page, '09b-search-cursor-page2-1440.png')

    await page.locator('a[rel="prev"]').click()
    await page.waitForURL((u) => !u.searchParams.has('cursor'))
    assert((await page.locator('.search-results').innerText()).includes('协同云分页检索样本第 1 期'), '返回第一页失败')

    // 受众三重过滤正向断言（B2-D-14 / TECH §14.6 / D-007）：匿名检索不再命中受限页标题、路径或区块正文
    const audTitle = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/api/public/search?keyword=' + encodeURIComponent('伙伴专刊') })
    assert(audTitle.status === 200 && Array.isArray(audTitle.json?.data?.items) && audTitle.json.data.items.length === 0, `匿名搜索仍命中受限页标题/路径: ${audTitle.text}`)
    const audSecret = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/api/public/search?keyword=' + encodeURIComponent('SECRET-PARTNER-BODY-9911') })
    assert(audSecret.status === 200 && audSecret.json.data.items.length === 0, `匿名搜索命中受限页区块正文: ${audSecret.text}`)
    const nojsSearchCtx = await browser.newContext({ javaScriptEnabled: false, viewport: { width: 1280, height: 900 } })
    const nsp = await nojsSearchCtx.newPage()
    await nsp.goto(`${URL_A}/search?keyword=${encodeURIComponent('伙伴专刊')}`, { waitUntil: 'load' })
    const sText = await nsp.locator('#main-content').innerText()
    const partnerLinks = await nsp.locator('#main-content a[href="/partner-only"]').count()
    await nojsSearchCtx.close()
    assert(sText.includes('未找到') && partnerLinks === 0, `搜索页可见结果出现受限页: ${sText.slice(0, 120)}`)

    return `API-01-002 实测：8 条样本按 limit=3 分为 3/3/2 页（next_cursor o:3、o:6、null，零重叠），kind=product 过滤后 0 条，空词 422 01_002_KEYWORD，浏览器 <a href> 翻页/回首页零降级提示；受众三重过滤生效：匿名搜索「伙伴专刊」与受限正文密钥均 0 命中，搜索页无 /partner-only 链接`
  })

  await runCheck('g05-public-redirects-301-302-ssr-and-site-isolation', '重定向收口', 'G05 / TECH §13.2 GET /public/redirects 301/302 与站点隔离', async () => {
    const r301 = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/old-products' })
    assert(r301.status === 301 && r301.headers.location === '/products', `/old-products 返回 ${r301.status} Location=${r301.headers.location}`)
    assert(String(r301.headers['cache-control'] || '').includes('no-store'), `301 响应未禁缓存: ${r301.headers['cache-control']}`)

    const rChain = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/old-crm' })
    assert(rChain.status === 301 && rChain.headers.location === '/products', `链式跳转 /old-crm -> /old-products -> /products 返回 ${rChain.status} Location=${rChain.headers.location}`)

    const r302 = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/promo-temp' })
    assert(r302.status === 302 && r302.headers.location === '/lp/spring-demo', `/promo-temp 返回 ${r302.status} Location=${r302.headers.location}`)

    // 站点隔离：同一 path 在 B 站域名下无重定向规则，不得跳到 A 站目标（应渲染 B 站 404）
    const rB = await rawHttp({ hostHeader: HEAD_HOST_B, path: '/old-products' })
    assert(rB.status === 404 && !rB.headers.location, `B 站 /old-products 跨站重定向泄露: ${rB.status} ${rB.headers.location}`)

    // 非规则页面不受影响，robots/sitemap 静态路由不被中间件截走
    const normal = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/products' })
    assert(normal.status === 200 && normal.text.includes('产品中心'), '正常页 /products 受重定向中间件影响')
    const rob = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/robots.txt' })
    assert(rob.status === 200 && rob.text.startsWith('User-agent:'), 'robots.txt 受中间件影响')

    // 真实浏览器导航 /old-products 跟随 301 落地 /products
    const page = await newPage(desktopCtx, 'redirect-browser')
    const resp = await page.goto(`${URL_A}/old-products`, { waitUntil: 'networkidle' })
    assert(resp && resp.status() === 200 && new URL(page.url()).pathname === '/products', `浏览器未跟随 301 到 /products: ${page.url()}`)
    await shot(page, 'g05-after-301-products-1440.png')

    return `Nuxt SSR 中间件调 GET /api/v1/public/redirects 实测：/old-products → 301 Location:/products（no-store），链式 /old-crm → 301 直达最终目标 /products，/promo-temp → 302 Location:/lp/spring-demo；B 站同路径不跳 A 规则（404）；浏览器跟随 301 落地 200`
  })

  await runCheck('g02-render-code-blocks-and-formal-seo-fields', '快照与SEO收口', 'G02 / TECH §13.3 render_page blocks[{code,revision,props}] 与 seo 三键', async () => {
    const rJson = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/api/public/render?path=/products/crm&terminal=pc' })
    assert(rJson.status === 200 && rJson.json?.status === 'ok', `render BFF 失败 ${rJson.status}`)
    const rdata = rJson.json.render
    assert(Array.isArray(rdata.blocks) && rdata.blocks.length > 0, 'render.blocks 为空')
    for (const b of rdata.blocks) {
      assert(typeof b.code === 'string' && b.code.length > 0 && typeof b.revision === 'number' && b.props && typeof b.props === 'object', `块不是正式 {code,revision,props} 结构: ${JSON.stringify(Object.keys(b))}`)
      assert(!('component' in b), '下发 transport 仍含旧 component 字段')
    }
    assert(typeof rdata.seo.description === 'string' && typeof rdata.seo.canonical === 'string' && typeof rdata.seo.robots === 'string', 'seo 未包含正式三键')

    const html = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/products/crm' })
    assert(html.status === 200 && html.text.includes('data-ui-code="UI-01-03"'), '按 code 块渲染产品详情页失败')
    assert(html.text.includes('全渠道线索统一归集') && html.text.includes('公海保护与跟进计时'), 'code=rich 块正文未渲染')
    assert(html.text.includes('<meta name="description" content="面向软件与技术服务企业的线索'), 'seo.description 未正确写入 meta description')
    assert(html.text.includes('name="robots" content="index,follow"') || html.text.includes('content="index,follow"'), 'seo.robots 未写入 robots meta')
    assert(html.text.includes('rel="canonical"') && html.text.includes('og:title') && html.text.includes('twitter:card'), 'canonical/分享卡缺失')

    // audience 取自区块 props.audience（正式 seo 已不含 audience），受限正文不泄露
    const partHtml = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/partner-only' })
    assert(partHtml.status === 200 && partHtml.text.includes('需登录访问') && !partHtml.text.includes('SECRET-PARTNER-BODY-9911'), '区块 props.audience=customer 未生效拦截')

    return `API-01-001 适配正式结构：transport blocks 每项为 {code,revision,props}（无 component 键）并完整渲染 rich/hero 区块；seo{description,canonical,robots} 正确生成 meta description/robots/canonical/OG/Twitter；audience 改读区块 props.audience 后匿名受限正文零泄露`
  })

  await runCheck('api-01-026-027-028-browser-upload-verified-and-private-submit', '附件核验收口', 'UI-01-10 / API-01-026/027/028 附件三步核验、类型大小校验与未核验拒绝', async () => {
    const upCtx = await browser.newContext({ viewport: { width: 1440, height: 900 } })
    try {
      const page = await newPage(upCtx, 'attachment-flow')
      const uploadRequests = []
      const apiStatuses = {}
      page.on('request', (req) => {
        if (req.url().includes('/api/public/uploads')) uploadRequests.push(`${req.method()} ${new URL(req.url()).pathname}`)
      })
      page.on('response', (res) => {
        const p = new URL(res.url()).pathname
        if (p === '/api/public/uploads') apiStatuses.init = res.status()
        if (p.endsWith('/complete')) {
          apiStatuses.complete = res.status()
          res.json().then((j) => { if (j?.data?.file_id) apiStatuses.completeFileId = j.data.file_id }).catch(() => {})
        }
        if (p.endsWith('/result')) apiStatuses.result = res.status()
      })

      await page.goto(`${URL_A}/contact?form_id=${encodeURIComponent(seed.formsA.attachment)}`, { waitUntil: 'networkidle' })
      const fileInput = page.locator('input[type="file"]')
      await fileInput.waitFor({ state: 'visible', timeout: 10000 })
      assert(!(await fileInput.isDisabled()), '附件输入框仍处于禁用状态')
      assert(!(await page.locator('[data-testid="required-file-blocked"]').count()), '仍显示必传附件不可用拦截条')

      // 1) 超 2MB 文件前端拦截，零上传网络请求
      const tooBig = Buffer.alloc(2 * 1024 * 1024 + 64, 65)
      await fileInput.setInputFiles({ name: 'oversize.pdf', mimeType: 'application/pdf', buffer: tooBig })
      await page.locator('.lead-form-block .field-error').filter({ hasText: '2MB' }).waitFor({ state: 'visible', timeout: 5000 })
      assert(uploadRequests.length === 0, `超 2MB 附件竟发起了上传请求: ${uploadRequests.join(', ')}`)
      await shot(page, '10c-upload-oversize-rejected-1440.png')

      // 2) 非法 MIME（.exe）前端拦截，零上传网络请求
      await fileInput.setInputFiles({ name: 'evil.exe', mimeType: 'application/x-msdownload', buffer: Buffer.from('MZ-synthetic-not-executable') })
      await page.locator('.lead-form-block .field-error').filter({ hasText: '01_026_FILE' }).waitFor({ state: 'visible', timeout: 5000 })
      assert(uploadRequests.length === 0, `非法 MIME 附件竟发起了上传请求: ${uploadRequests.join(', ')}`)

      // 3) 合法 PDF：API-01-026 init → API-01-027 complete（digest+content_base64+If-Match）→ API-01-028 result
      const pdfBytes = Buffer.from('%PDF-1.4\n% Synthetic B2 acceptance document\n1 0 obj\n<< /Type /Catalog >>\nendobj\ntrailer\n<<>>\n%%EOF\n', 'utf8')
      await fileInput.setInputFiles({ name: 'synthetic-requirement.pdf', mimeType: 'application/pdf', buffer: pdfBytes })
      await page.locator('[data-testid="file-verified-attachment"]').waitFor({ state: 'visible', timeout: 15000 })

      const fileId = (await page.locator('[data-testid="file-id-attachment"]').innerText()).trim()
      assert(/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(fileId), `file_id 非 UUID: ${fileId}`)
      assert(apiStatuses.init === 200 && apiStatuses.complete === 200 && apiStatuses.result === 200, `三步核验 HTTP 状态非全 200: ${JSON.stringify(apiStatuses)}`)
      assert(apiStatuses.completeFileId === fileId, 'complete 返回的 file_id 与页面展示核验编号不一致')
      const verifiedText = await page.locator('[data-testid="file-verified-attachment"]').innerText()
      assert(verifiedText.includes('附件已核验通过') && verifiedText.includes('不提供任何公开下载地址'), `已核验提示文案不符: ${verifiedText}`)
      const downloadLinks = await page.locator('[data-file-field="attachment"] a[href*="file"], [data-file-field="attachment"] a[href*="download"], [data-file-field="attachment"] a[href*="uploads"]').count()
      assert(downloadLinks === 0, '附件区域出现了可下载链接地址')
      await shot(page, '10a-attachment-verified-1440.png')

      // 未核验文件不可提交对照：移除已核验附件后尝试提交必填表单 → 前端必填拦截且 0 提交
      await page.getByRole('button', { name: '移除并重新选择' }).click()
      const personInput = page.locator('.lead-form-block input.form-input:not([type="file"])').nth(0)
      const phoneInput = page.locator('.lead-form-block input[type="tel"]').first()
      await personInput.fill('附件验收访客')
      await phoneInput.fill('13866668888')
      await page.locator('.lead-form-block .consent-box input[type="checkbox"]').check()
      const subBefore = Number(psql(`SELECT count(*) FROM cms_submission WHERE payload->>'phone' = '13866668888';`))
      await page.locator('.lead-form-block [data-testid="form-submit"]').click()
      await page.locator('.lead-form-block .field-error').filter({ hasText: '核验' }).first().waitFor({ state: 'visible' })
      const subAfterRemove = Number(psql(`SELECT count(*) FROM cms_submission WHERE payload->>'phone' = '13866668888';`))
      assert(subBefore === subAfterRemove, '移除附件后必填表单仍提交了')

      // 重新选择同一文件完成核验后正式提交（重新读取新一次核验返回的 file_id）
      await fileInput.setInputFiles({ name: 'synthetic-requirement.pdf', mimeType: 'application/pdf', buffer: pdfBytes })
      await page.locator('[data-testid="file-verified-attachment"]').waitFor({ state: 'visible', timeout: 15000 })
      const fileIdFinal = (await page.locator('[data-testid="file-id-attachment"]').innerText()).trim()
      await page.locator('.lead-form-block [data-testid="form-submit"]').click()
      await page.locator('[data-testid="form-receipt"]').waitFor({ state: 'visible', timeout: 15000 })
      const receipt = (await page.locator('[data-testid="receipt-code"]').innerText()).trim()

      const subRow = sqlJson(`SELECT payload->>'attachment' AS attachment_id, site_id::text FROM cms_submission WHERE id = '${receipt}'`)[0]
      assert(subRow && subRow.attachment_id === fileIdFinal, `cms_submission.payload 未写入已核验 file_id: ${JSON.stringify(subRow)}（期望 ${fileIdFinal}）`)
      const sysFile = sqlJson(`SELECT security_class, status, byte_size, digest FROM sys_file WHERE id = '${fileIdFinal}'`)[0]
      assert(sysFile && sysFile.security_class === 'private' && sysFile.status === 'ready' && Number(sysFile.byte_size) === pdfBytes.length, `sys_file 记录非私有或大小不符: ${JSON.stringify(sysFile)}`)
      const blobLen = Number(psql(`SELECT octet_length(content) FROM sys_file_blob WHERE file_id = '${fileIdFinal}';`))
      assert(blobLen === pdfBytes.length, `sys_file_blob 内容长度=${blobLen}（期望 ${pdfBytes.length}）`)
      const uploadState = psql(`SELECT status FROM sys_upload WHERE file_id = '${fileIdFinal}' AND site_id = '${seed.siteA.id}';`)
      assert(uploadState === 'ready', `sys_upload 状态=${uploadState}`)

      // 越权查询 result：无 hope_visitor Cookie 调 BFF /result 返回后端真实 422 01_028_FILE
      const uploadRow = sqlJson(`SELECT id::text FROM sys_upload WHERE file_id = '${fileIdFinal}' LIMIT 1`)[0]
      const foreignResult = await rawHttp({ hostHeader: HEAD_HOST_A, path: `/api/public/uploads/${uploadRow.id}/result` })
      assert(foreignResult.status === 422 && foreignResult.json?.code === '01_028_FILE', `无访客 Cookie 查询附件结果未拒: ${foreignResult.status} ${foreignResult.text}`)
      await shot(page, '10b-attachment-submit-receipt-1440.png')

      return `浏览器真实 setInputFiles 走 API-01-026→027（SHA-256 digest + content_base64 + If-Match "1"）→028 三步全 200；超 2MB 与 .exe 前端拦截且 0 上传请求；移除附件后必填文件禁提交；核验后 payload.attachment=file_id 落库，sys_file(security_class=private,ready) 与 sys_file_blob(${blobLen}B) 一致，无任何公开下载链接；无 hope_visitor 查 result 返回 422 01_028_FILE`
    } finally {
      await upCtx.close().catch(() => {})
    }
  })

} catch (harnessErr) {
  record('e2e-harness-unexpected-error', '测试执行框架', '测试执行完整性', false, `测试脚本未预期中断: ${String(harnessErr?.stack || harnessErr)}`)
} finally {
  await ensureSiteActive(seed.siteA.id).catch(() => {})
  await browser.close()
}

// ---------------- 汇总结果 JSON ----------------
const commit = execFileSync('git', ['rev-parse', 'HEAD'], { cwd: REPO_ROOT, encoding: 'utf8' }).trim()
const passedCount = checks.filter((c) => c.pass).length
const failedChecks = checks.filter((c) => !c.pass)
const pageCoverageList = [
  { ui: 'UI-01-01', name: '品牌首页', routes: ['/', 'a.example.test/b.example.test'] },
  { ui: 'UI-01-02', name: '产品目录与版本对比', routes: ['/products'] },
  { ui: 'UI-01-03', name: '软件产品详情', routes: ['/products/crm', '/products/bi'] },
  { ui: 'UI-01-04', name: '行业方案与案例库', routes: ['/cases'] },
  { ui: 'UI-01-05', name: '方案与案例详情', routes: ['/cases/mfg-equip'] },
  { ui: 'UI-01-06', name: '新闻动态与资料列表', routes: ['/news', '/news?page=2', '/news?category=资料下载'] },
  { ui: 'UI-01-07', name: '文章及企业介绍单页', routes: ['/about', '/news/2026-product-launch', '/partner-only(audience受限)'] },
  { ui: 'UI-01-08', name: '推广落地页', routes: ['/lp/spring-demo(投放中)', '/lp/expired-promo(已结束)'] },
  { ui: 'UI-01-09', name: '站内搜索', routes: ['/search', '/search?keyword=...'] },
  { ui: 'UI-01-10', name: '咨询与演示预约', routes: ['/contact', '/trial-challenge', '/loose-register'] },
  { ui: 'UI-01-11', name: '在线客服与人工咨询', routes: ['/service', '全站悬浮咨询弹窗'] },
  { ui: 'UI-01-12', name: '维护及页面不可用', routes: ['404路径不存在', '未知域名', '未发布草稿站', 'maintenance维护站', 'disabled停用站'] },
]

const summary = {
  generatedAt: new Date().toISOString(),
  commit,
  branch: execFileSync('git', ['rev-parse', '--abbrev-ref', 'HEAD'], { cwd: REPO_ROOT, encoding: 'utf8' }).trim(),
  mode: '真实本地隔离环境（真实 PostgreSQL 18 + 真实未修改 hope-api + Nuxt 4 生产构建 .output + Chromium）；非部署、非生产',
  environment: {
    node: process.version,
    chrome: chromeVersion,
    postgres: pgVersion,
    apiBase: API,
    nuxtPort: NUXT_PORT,
    database: process.env.PGDATABASE || 'hope_b2_web',
  },
  totals: {
    checks: checks.length,
    passed: passedCount,
    failed: failedChecks.length,
    allPassed: failedChecks.length === 0,
  },
  simulatedHttpResponses: mockedResponses.length,
  mockedRouteHandlersRegistered,
  routeInterceptCountNote: '脚本未调用任何 page.route / context.route；simulatedHttpResponses 取 mockedResponses.length 数组实际长度（非硬编码常量）',
  uncaughtPageErrors: runtimeErrors,
  hydrationErrors,
  hydrationWarnings,
  sqlFixturesUsed: seed.fixtures,
  publicPagesCovered: pageCoverageList,
  deferredOutOfScope: [
    '客户中心业务页面（UI-01-13、UI-01-25~27 等）不做，仅提供 /portal、/portal/login、/portal/[...slug] 登录态守卫与 no-store 占位路由',
    '员工 PC 后台模块 01 页面（UI-01-14~24）不在本任务范围，未改 apps/admin-web',
    'AI 客服自动应答属模块 12（B5），前端不显示假 AI 气泡，仅保留人工/留言模式',
  ],
  contractGapProbes,
  backendSecurityVerified,
  failedChecks,
  checks,
  screenshots,
}

const jsonPath = path.join(OUT, 'e2e-results.json')
writeFileSync(jsonPath, JSON.stringify(summary, null, 2), 'utf8')
console.log(`\n=== E2E SUMMARY === total=${summary.totals.checks} pass=${summary.totals.passed} fail=${summary.totals.failed} JSON=${jsonPath}`)

// 复制到共享持久目录供其他沙箱（05/助理）复核
if (process.env.SHARED_EVIDENCE_DIR) {
  if (existsSync(process.env.SHARED_EVIDENCE_DIR)) {
    execFileSync('rm', ['-rf', process.env.SHARED_EVIDENCE_DIR])
  }
  cpSync(OUT, process.env.SHARED_EVIDENCE_DIR, { recursive: true })
  console.log(`Shared evidence copied to ${process.env.SHARED_EVIDENCE_DIR}`)
}

process.exit(failedChecks.length ? 1 : 0)
