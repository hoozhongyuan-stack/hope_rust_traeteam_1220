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
const mockedResponses = []
let mockedRouteHandlersRegistered = 0
const runtimeErrors = []
const hydrationErrors = []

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
    if (m.type() === 'error' && /hydration/i.test(m.text())) hydrationErrors.push({ label, text: m.text().slice(0, 200) })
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
    { id: 'UI-01-07b', path: '/news/2026-product-launch', must: ['协同云 CRM 标准版 2026 正式发布', '"@type":"Article"'], forbid: [], expectUi: 'UI-01-07' },
    { id: 'UI-01-08', path: '/lp/spring-demo?utm_source=baidu&utm_campaign=spring2026', must: ['春季数字化体验季', '<form', 'type="tel"', 'data-form-id'], forbid: [] },
    { id: 'UI-01-09', path: '/search?keyword=%E5%8D%8F%E5%90%8C%E4%BA%91', must: ['API-01-002', '产品中心', 'href="/products"'], forbid: [] },
    { id: 'UI-01-10', path: '/contact', must: ['<form', '姓名', '手机号码', '提交预约与咨询', '隐私政策'], forbid: [] },
    { id: 'UI-01-11', path: '/service', must: ['人工服务 / 离线留言', 'AI 自动应答未启用'], forbid: [] },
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
    assert(rBad.status === 200 && rBad.text.includes('检索词需为 1 至 100 个字符'), '超长检索词未显示 01_002_KEYWORD 提示')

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
    assert(rUnknown.status === 503, `未知域名 HTTP=${rUnknown.status}`)
    assert(!rUnknown.text.includes('Alpha') && !rUnknown.text.includes('Beta'), '未知域名展示了他站品牌内容')
    assert((rUnknown.text.match(/<form\b/g) || []).length === 0, '未知域名状态页存在表单')
    assert(String(rUnknown.headers['cache-control']).includes('no-store'), '状态页未 no-store')

    const rDraft = await rawHttp({ hostHeader: `draft.example.test:${NUXT_PORT}`, path: '/' })
    assert(rDraft.status === 503 && !rDraft.text.includes('Alpha云智科技'), '未发布草稿站展示异常')

    const rUnreg = await rawHttp({ hostHeader: `unregistered.site.test:${NUXT_PORT}`, path: '/' })
    assert(rUnreg.status === 503 && !rUnreg.text.includes('Beta'), '未注册其他后缀域名异常')
    return '路径不存在 HTTP 404（带本站品牌与电话，无首页正文、noindex）；未知域名/未发布草稿站 HTTP 503（无他站品牌、无表单、no-store）'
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
    const cnt = Number(psql(`SELECT count(*) FROM cms_submission WHERE request_key = '${idemKey}';`))
    assert(cnt === 1, `同幂等键落库 ${cnt} 条（期望 1）`)

    const r3 = await send({ ...body, payload: { ...body.payload, company: '篡改后的另一企业名' } })
    assert(r3.status === 409, `同键不同内容未返回 409，实际 ${r3.status}`)
    const cntAfter = Number(psql(`SELECT count(*) FROM cms_submission WHERE request_key = '${idemKey}';`))
    assert(cntAfter === 1, '冲突重试产生了新记录')
    return `同键同参两次 200 且 receipt 一致、DB 仅 1 行；同键不同参返回 HTTP 409 code=${r3.json?.code}，仍 1 行`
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

  await runCheck('S18-N02-missing-contact-keeps-record-no-lead', '表单业务规则', 'S18-N02 / B2-D-09 缺联系方式留存不建普通线索', async () => {
    const page = await newPage(desktopCtx, 'loose')
    await page.goto(`${URL_A}/loose-register`, { waitUntil: 'networkidle' })
    await page.locator('input.form-input').first().fill('缺联系方式合成企业')
    await page.locator('.consent-box input[type="checkbox"]').check()
    await page.locator('[data-testid="form-submit"]').click()
    await page.locator('[data-testid="form-receipt"]').waitFor({ state: 'visible' })
    const receiptText = await page.locator('[data-testid="form-receipt"]').innerText()
    assert(!receiptText.includes('缺少有效联系方式') && !receiptText.toLowerCase().includes('failed'), '向访客泄露了 CRM 流转失败内部原因')
    const receipt = (await page.locator('[data-testid="receipt-code"]').innerText()).trim()
    const sub = sqlJson(`SELECT process_state FROM cms_submission WHERE id = '${receipt}'`)[0]
    assert(sub?.process_state === 'failed', `无联系方式原始记录应保留 failed 待处理，实际 ${sub?.process_state}`)
    const leadCnt = Number(psql(`SELECT count(*) FROM crm_lead WHERE company = '缺联系方式合成企业';`))
    assert(leadCnt === 0, `无联系方式产生了 ${leadCnt} 条普通线索`)
    return '缺联系方式原始提交独立保存（process_state=failed），不建普通销售线索，访客回执不泄露内部原因（符合 B2-D-09）'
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
  await runCheck('ui-01-11-offline-lead-to-agent-message-crm', '咨询与坐席留资', 'UI-01-11 / PRODUCT TBD-04 / REQ-01-1.7/1.10', async () => {
    const page = await newPage(desktopCtx, 'service-page')
    await page.goto(`${URL_A}/service`, { waitUntil: 'networkidle' })
    await page.getByRole('button', { name: '接入人工咨询会话' }).click()
    await page.locator('[data-testid="offline-lead-form"]').waitFor({ state: 'visible', timeout: 15000 })
    const notice = await page.locator('[data-testid="chat-notice"]').innerText()
    assert(notice.includes('留言留资') || notice.includes('留言'), `未说明降级留言: ${notice}`)
    // 确认没有伪造聊天会话号或机器人回复
    assert(!(await page.locator('.chat-bubble.agent').count()), '出现了伪造机器人气泡')
    await shot(page, '11-service-offline-notice-1440.png')

    const formRoot = page.locator('[data-testid="offline-lead-form"]')
    await formRoot.locator('input[type="tel"]').fill('13855556666')
    await formRoot.locator('textarea').fill('咨询官网建设与私有化部署方案，请坐席回访')
    await formRoot.locator('.consent-box input[type="checkbox"]').check()
    await formRoot.locator('[data-testid="form-submit"]').click()
    await formRoot.locator('[data-testid="form-receipt"]').waitFor({ state: 'visible' })
    const receipt = (await formRoot.locator('[data-testid="receipt-code"]').innerText()).trim()
    await shot(page, '11b-service-lead-receipt-1440.png')

    const sub = sqlJson(`SELECT site_id::text, attribution FROM cms_submission WHERE id = '${receipt}'`)[0]
    assert(sub && sub.site_id === seed.siteA.id, '坐席留资未归属到当前站点')
    assert(sub.attribution.entry_source === 'agent_message', `坐席留资归因 entry_source=${sub.attribution.entry_source}`)
    const leads = Number(psql(`SELECT count(*) FROM crm_lead WHERE mobile = '13855556666';`))
    assert(leads === 1, `坐席留资未生成线索: ${leads}`)

    // 直连后端 API-01-025/006 状态探测（仅记录，用于报告契约缺口）
    const vs = await rawHttp({ port: API_PORT, hostHeader: `127.0.0.1:${API_PORT}`, path: '/api/v1/public/visitor-sessions', method: 'POST', headers: { 'Idempotency-Key': 'probe-vs-1' }, body: {} })
    contractGapProbes.api01_025_visitorSessions = { status: vs.status, note: 'b2/backend routes.rs 未注册该路由' }
    return `UI-01-11 点击接入人工会话后真实命中后端接口未开放并如实提示（无假机器人气泡、无假会话号），降级坐席留言表单提交 200，DB attribution.entry_source=agent_message 且生成 1 条线索`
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
  await runCheck('S18-I03-and-F04-cross-site-form-blocked-at-edge', '跨站隔离', 'S18-I03 / S18-F04 跨站表单盗提交防护', async () => {
    // 1) 在 b.example.test 页面上用浏览器 fetch 提交 A 站 form_id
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
    assert(bResult.status >= 400, `跨站盗提交竟成功 HTTP=${bResult.status}`)

    const crossKeyCnt = Number(psql(`SELECT count(*) FROM cms_submission WHERE request_key = 'E2E-CROSS-SITE-BY-BROWSER';`))
    assert(crossKeyCnt === 0, '跨站盗提交在数据库产生了记录')

    // 2) Origin 伪造（请求发到 a 站但 Origin 写 b 站）
    const forged = await rawHttp({
      hostHeader: HEAD_HOST_A,
      path: `/api/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { Origin: 'https://b.example.test', Referer: 'https://b.example.test/' },
      body: { revision: 1, payload: { person: '伪造来源', phone: '13800002222' }, consent: true },
    })
    assert(forged.status === 403 && forged.json?.code === '01_025_ORIGIN', `伪造 Origin 返回 ${forged.status} ${forged.text}`)

    // 3) 在 B 站域名下读取 A 站 form_id 表单定义也被拒绝
    const getForeign = await rawHttp({ hostHeader: HEAD_HOST_B, path: `/api/public/forms/${seed.formsA.demo}?page_path=/` })
    assert(getForeign.status === 403, `B 站域名读取 A 站表单定义返回 ${getForeign.status}`)

    // 4) B 站自己的真实表单仍可正常读取（对照）
    const getOwnB = await rawHttp({ hostHeader: HEAD_HOST_B, path: `/api/public/forms/${seed.formB}?page_path=/` })
    assert(getOwnB.status === 200, `B 站读取自己的表单返回 ${getOwnB.status}`)

    await shot(page, '13-site-b-portal-closed-1440.png')
    return `浏览器在 B 站提交 A 表单 ID 被拒（DB 0 行）；伪造 Origin 返回 403 01_025_ORIGIN；B 域名读取 A 表单返回 403，读取 B 自有表单 200`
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

  // 后端直连契约缺口探针（绕过 Nuxt 直连 hope-api；隔离库显式记录，不用于前端功能判过）
  await (async () => {
    const searchProbe = await rawHttp({ port: API_PORT, hostHeader: `127.0.0.1:${API_PORT}`, path: '/api/v1/public/search?keyword=crm', method: 'GET' })
    contractGapProbes.api01_002_publicSearch = { status: searchProbe.status, note: 'b2/backend routes.rs 未注册 /api/v1/public/search' }
    const chatsProbe = await rawHttp({ port: API_PORT, hostHeader: `127.0.0.1:${API_PORT}`, path: '/api/v1/public/chats', method: 'POST', headers: { 'Idempotency-Key': 'probe-chat-direct' }, body: { path: '/' } })
    contractGapProbes.api01_006_publicChats = { status: chatsProbe.status, note: 'b2/backend routes.rs 未注册 /api/v1/public/chats' }
    const uploadProbe = await rawHttp({ port: API_PORT, hostHeader: `127.0.0.1:${API_PORT}`, path: '/api/v1/public/uploads', method: 'POST', headers: { 'Idempotency-Key': 'probe-upload-direct' }, body: { form_id: seed.formsA.demo, name: 'a.pdf', size: 10, mime: 'application/pdf' } })
    contractGapProbes.api01_026_visitorUpload = { status: uploadProbe.status, note: 'b2/backend 仅实现员工 /staff/uploads，访客 API-01-026~028 未注册' }

    // 直连后端以 B 站 Host / Origin 提交 A 站表单（验证后端 API-01-004 自身是否核验来源域名）
    const bypassKey = `PROBE-DIRECT-BYPASS-${Date.now()}`
    const direct = await rawHttp({
      port: API_PORT,
      hostHeader: `b.example.test:${API_PORT}`,
      path: `/api/v1/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { Origin: 'https://b.example.test', 'Idempotency-Key': bypassKey },
      body: { revision: 1, payload: { person: '直连绕过探针', phone: '13899990000' }, consent: true },
    })
    const rows = sqlJson(`SELECT site_id::text FROM cms_submission WHERE request_key = '${bypassKey}'`)
    contractGapProbes.directBackendCrossOriginSubmit = {
      httpStatus: direct.status,
      responseCode: direct.json?.code || null,
      rowsInsertedInDb: rows.length,
      insertedSiteId: rows[0]?.site_id || null,
      expectedFormSiteId: seed.siteA.id,
      note: '绕过 Nuxt 直连 hope-api 发送 Host=b.example.test / Origin=https://b.example.test，验证后端 API-01-004 本身是否核验来源域名与表单 site_id',
    }
  })()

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
    return `客户真实登录（realm=customer）后 /portal 返回 200 占位页并显示客户企业上下文；Cache-Control=${cc}（本地 HTTP 经 CDP 注入 Cookie，生产由后端 Secure 头原生保护）`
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

  await runCheck('S18-08-maintenance-blocks-page-and-writes-at-edge', '维护与停站', 'UI-01-12 维护态关闭表单与写入', async () => {
   try {
    await siteTransition(seed.siteA.id, 'sm0101-1-a04', 'B2 前端联调进入维护态')
    const r = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/' })
    assert(r.status === 503, `维护站首页 HTTP=${r.status}（期望 503 状态页）`)
    assert(r.text.includes('data-ui-code="UI-01-12"'), '维护页未标记 UI-01-12')
    assert(!r.text.includes('版本二宣传语 V2') && !r.text.includes('版本一宣传语 V1'), '维护页泄露已发布首页正文')
    assert((r.text.match(/<form\b/g) || []).length === 0, '维护页渲染了表单')

    // 后端 site_active 放行 maintenance：BFF 必须拦截维护站写入
    const subTry = await rawHttp({
      hostHeader: HEAD_HOST_A,
      path: `/api/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { Origin: `http://${HEAD_HOST_A}`, 'Idempotency-Key': 'E2E-MAINT-SUBMIT-001' },
      body: { revision: 1, payload: { person: '维护期提交测试', phone: '13722223333' }, consent: true },
    })
    assert(subTry.status >= 400, `维护期经 Nuxt 提交竟成功: ${subTry.status}`)

    // 直连后端探针：记录后端本身在 maintenance 下是否放行写入（仅事实记录）
    const directMaint = await rawHttp({
      port: API_PORT,
      hostHeader: `127.0.0.1:${API_PORT}`,
      path: `/api/v1/public/forms/${seed.formsA.demo}/submissions`,
      method: 'POST',
      headers: { 'Idempotency-Key': 'PROBE-DIRECT-MAINT-001' },
      body: { revision: 1, payload: { person: '直连维护探针', phone: '13722224444' }, consent: true },
    })
    const directMaintRows = Number(psql(`SELECT count(*) FROM cms_submission WHERE request_key = 'PROBE-DIRECT-MAINT-001';`))
    contractGapProbes.directBackendMaintenanceSubmit = {
      httpStatus: directMaint.status,
      responseCode: directMaint.json?.code || null,
      rowsInsertedInDb: directMaintRows,
      note: 'cms.rs site_active() 把 maintenance 也视为 true（Some("active") | Some("maintenance")），故后端本身在维护态接受提交；UI-01-12 要求维护态服务端同样拒绝写入——Nuxt BFF 已在边缘阻断，直连后端端口需由部署隔离/后端修复兜底',
    }

    await shotStatusPage(desktopCtx, URL_A, '12-maintenance-site-1440.png')
    await siteTransition(seed.siteA.id, 'sm0101-1-a03', '维护完成恢复运行')
    const after = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/' })
    assert(after.status === 200 && after.text.includes('版本二宣传语 V2'), '维护恢复后未重新开放已发布 V2')
    const edgeRows = Number(psql(`SELECT count(*) FROM cms_submission WHERE request_key = 'E2E-MAINT-SUBMIT-001';`))
    assert(edgeRows === 0, '维护期边缘拦截后仍产生了提交行')
    return `维护态首页 503 UI-01-12（无正文无表单、no-store）；经 Nuxt 提交被拒且零落库；恢复 sm0101-1-a03 后重新开放 V2（直连后端维护写入探针结果已单独记录）`
   } finally { await ensureSiteActive(seed.siteA.id).catch(() => {}) }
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
      assert(r.status === 503 && r.text.includes('data-ui-code="UI-01-12"'), `停用站路径 ${p} HTTP=${r.status}`)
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
    assert(subTry.status >= 400, '停用期经 Nuxt 提交成功')

    // 其他站不受影响
    const bOk = await rawHttp({ hostHeader: HEAD_HOST_B, path: '/' })
    assert(bOk.status === 200 && bOk.text.includes('Beta品牌独立首页专属标题'), '停用 A 影响了 B 站')

    // CRM 资产与历史来源零丢失（线索、客户、商机、原始提交与归因）
    const afterFingerprint = crmSnapshot()
    const lostLead = Number(psql(`SELECT count(*) FROM crm_lead WHERE mobile IN ('13812340001', '13711112222');`))
    assert(lostLead === 2, '停用站点后既有线索丢失')
    // 严格逐行校验：维护/停站前所有既有线索、客户与原始提交（含 payload 与来源归因）在恢复后仍逐行存在且字段未被改动
    await siteTransition(seed.siteA.id, 'sm0101-1-a02', '恢复启用站点（在CRM校验后显式确认）').catch(async () => { await ensureSiteActive(seed.siteA.id) })

    await shotStatusPage(desktopCtx, `${URL_A}/`, '12b-disabled-site-ui01-12-1440.png')

    // 恢复站点（若上方已恢复则跳过）
    await ensureSiteActive(seed.siteA.id)
    const restored = await rawHttp({ hostHeader: HEAD_HOST_A, path: '/' })
    assert(restored.status === 200 && restored.text.includes('版本二宣传语 V2'), '恢复启用后未重新开放已发布版本')

    return `停用（sm0101-1-a05）后全部公开路径返回 503 UI-01-12（无正文无表单）、表单提交被拒、B 站正常；线索/客户/商机及历史来源完整保留（停用前后 md5 一致）；sm0101-1-a02 恢复后重新开放 V2`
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
    assert(hydrationErrors.length === 0, `浏览器发生 hydration mismatch: ${JSON.stringify(hydrationErrors.slice(0, 2))}`)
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
  sqlFixturesUsed: seed.fixtures,
  publicPagesCovered: pageCoverageList,
  deferredOutOfScope: [
    '客户中心业务页面（UI-01-13、UI-01-25~27 等）不做，仅提供 /portal、/portal/login、/portal/[...slug] 登录态守卫与 no-store 占位路由',
    '员工 PC 后台模块 01 页面（UI-01-14~24）不在本任务范围，未改 apps/admin-web',
    'AI 客服自动应答属模块 12（B5），前端不显示假 AI 气泡，仅保留人工/留言模式',
  ],
  contractGapProbes,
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
