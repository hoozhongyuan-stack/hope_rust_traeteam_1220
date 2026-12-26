#!/usr/bin/env node
/**
 * B2 官网公开端本地隔离联调数据准备脚本（仅用于隔离 PostgreSQL 库，禁止对生产库执行）。
 * 页面、装修草稿、提审待发布、发布批次、表单定义/启用、域名绑定、站点启停全部调用真实 hope-api。
 * 仅以下无对应后端 HTTP 接口的前置事实使用 SQL 夹具（并在输出中显式登记）：
 *   1) cms_domain.verify_state -> 'verified'（DNS 外部核验动作未在 b2/backend 注册路由，与 b2_integration.rs 一致）；
 *   2) 客户守卫用 crm_customer 基础主体行 + 客户账号密码哈希复用/iam_member（客户注册 TBD-05 顺延；0010 权限收敛后 org_admin 默认无 crm_* 建档权限，改用 SQL 夹具造守卫前置主体，仅用于会话守卫验证）；
 *   3) cms_seo_rule 301/302 重定向规则行（routes.rs 未注册 cms_seo_rule 的员工写入 HTTP 路由，仅插入规则数据，跳转执行走真实 GET /public/redirects）。
 *
 * 运行环境变量：
 *   SEED_API_BASE          默认 http://127.0.0.1:19381
 *   SEED_ADMIN_LOGIN       默认 admin
 *   SEED_ADMIN_PASSWORD    必填（从环境注入，不落盘）
 *   SEED_PSQL              psql 路径（默认 psql，需通过 PGHOST/PGPORT 等标准环境变量连接）
 *   SEED_OUT               输出摘要 JSON 路径（默认 /tmp/b2web-seed.json）
 */
import { execFileSync } from 'node:child_process'
import { writeFileSync } from 'node:fs'
import { randomUUID } from 'node:crypto'

const API = process.env.SEED_API_BASE || 'http://127.0.0.1:19381'
const ADMIN_LOGIN = process.env.SEED_ADMIN_LOGIN || 'admin'
const ADMIN_PASSWORD = process.env.SEED_ADMIN_PASSWORD
const PSQL = process.env.SEED_PSQL || 'psql'
const OUT = process.env.SEED_OUT || '/tmp/b2web-seed.json'
if (!ADMIN_PASSWORD) throw new Error('缺少环境变量 SEED_ADMIN_PASSWORD')

const fixtures = []

function sql(query) {
  return execFileSync(PSQL, ['-X', '-q', '-At', '-v', 'ON_ERROR_STOP=1', '-c', query], { encoding: 'utf8', env: process.env }).trim()
}

async function login(realm, loginName, password) {
  const res = await fetch(`${API}/api/v1/auth/sessions`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ realm, login: loginName, password }),
  })
  const j = await res.json()
  if (res.status !== 200) throw new Error(`登录失败 ${realm}/${loginName}: ${res.status} ${JSON.stringify(j)}`)
  const cookie = String(res.headers.get('set-cookie') || '').split(';')[0]
  return { cookie, csrf: j.data.csrf_token }
}

const admin = await login('staff', ADMIN_LOGIN, ADMIN_PASSWORD)

function rowVersionOf(table, id) {
  if (!/^[a-z][a-z0-9_]*$/.test(table)) throw new Error('非法表名: ' + table)
  return Number(sql(`SELECT row_version FROM ${table} WHERE id = '${id}';`))
}

async function staffReq(method, path, body, opts = {}) {
  const headers = { 'Content-Type': 'application/json', Cookie: admin.cookie, 'X-CSRF-Token': admin.csrf }
  if (method !== 'GET') headers['Idempotency-Key'] = opts.idem || `seed-${randomUUID()}`
  if (opts.ifMatch !== undefined && opts.ifMatch !== null) headers['If-Match'] = `"${opts.ifMatch}"`
  const res = await fetch(`${API}${path}`, {
    method,
    headers,
    body: body !== undefined ? JSON.stringify(body) : undefined,
  })
  const j = await res.json().catch(() => null)
  if (!opts.allowStatus && res.status !== 200) {
    throw new Error(`${method} ${path} -> ${res.status}: ${JSON.stringify(j)}`)
  }
  return { status: res.status, body: j }
}

async function getSite(siteId) {
  return (await staffReq('GET', `/api/v1/staff/records/cms-site/${siteId}`)).body.data
}

async function transitionSite(siteId, action, reason) {
  const s = await getSite(siteId)
  const r = await staffReq('POST', `/api/v1/staff/actions/cms-site/${siteId}/${action}`, { reason, evidence_ids: null, approval_id: null }, { ifMatch: s.row_version })
  return r.body.data
}

async function ensureSiteByCode(code, name, company, portalPolicy) {
  const list = await staffReq('GET', '/api/v1/staff/records/cms-site')
  const existing = (list.body.data.items || []).find((s) => s.code === code)
  if (existing) {
    return existing.id
  }
  const r = await staffReq('POST', '/api/v1/staff/sites', {
    code, name, company,
    contacts: { phone: '400-800-1001', email: 'contact@example.test', address: '北京市海淀区合成路1号' },
    branding: { theme: '深蓝科技' },
    seo: { title: name, description: `${name}官方网站` },
    portal_policy: portalPolicy,
  })
  return r.body.data.site_id
}

async function ensureDomainVerified(siteId, host, primary = true) {
  const list = await staffReq('GET', '/api/v1/staff/records/cms-domain')
  const items = list.body.data.items || []
  const existing = items.find((d) => d.host === host)
  if (!existing) {
    await staffReq('POST', `/api/v1/staff/sites/${siteId}/domains`, { host, primary_flag: primary, redirect_main: true })
  }
  // SQL 夹具（仅外部 DNS 核验状态位，后端未提供核验 HTTP 路由，与 b2_integration.rs 一致）
  sql(`UPDATE cms_domain SET verify_state = 'verified' WHERE host = '${host}';`)
  fixtures.push({ table: 'cms_domain', action: `verify_state -> verified for ${host}`, reason: '域名 DNS 核验动作接口未在 b2/backend 开放（同 b2_integration.rs 夹具口径）' })
}

async function createActiveForm(siteId, form) {
  const r = await staffReq('POST', `/api/v1/staff/sites/${siteId}/forms`, form)
  const formId = r.body.data.form_id
  await staffReq('POST', `/api/v1/staff/actions/cms-form/${formId}/sm0116-1-a01`, { reason: '启用表单版本', approval_id: null }, { ifMatch: rowVersionOf('cms_form', formId) })
  return formId
}

const pageIdCache = new Map()

async function findPageId(siteId, path) {
  const ck = `${siteId}:${path}`
  if (pageIdCache.has(ck)) return pageIdCache.get(ck)
  const list = await staffReq('GET', '/api/v1/staff/records/cms-page')
  const found = (list.body.data.items || []).find((p) => p.site_id === siteId && p.path === path)
  if (found) pageIdCache.set(ck, found.id)
  return found ? found.id : null
}

async function saveReadyVersion(siteId, page) {
  const pid = page.pageId || (await findPageId(siteId, page.path))
  const r = await staffReq('POST', `/api/v1/staff/sites/${siteId}/page-versions`, {
    page_id: pid,
    title: page.title,
    path: page.path,
    kind: page.kind || 'single',
    layout: page.layout,
    seo: page.seo || {},
  })
  const pageId = r.body.data.page_id
  const versionId = r.body.data.version_id
  await staffReq('POST', `/api/v1/staff/actions/cms-page-version/${versionId}/sm0106-1-a01`, { reason: '提交审核', approval_id: null }, { ifMatch: rowVersionOf('cms_page_version', versionId) })
  await staffReq('POST', `/api/v1/staff/actions/cms-page-version/${versionId}/sm0106-1-a04`, { reason: '审核通过进入待发布（关闭内容审核直发）', approval_id: null }, { ifMatch: rowVersionOf('cms_page_version', versionId) })
  return { pageId, versionId }
}

async function publishRelease(siteId, versionIds) {
  const s = await getSite(siteId)
  const r = await staffReq('POST', `/api/v1/staff/sites/${siteId}/releases`, { versions: versionIds, content_ids: [], scheduled_at: null }, { ifMatch: s.row_version })
  return r.body.data.release_id
}

// ---------------- 公共区块构造 ----------------
const NUXT_PUBLIC_URL_A = process.env.SEED_SITE_A_URL || 'http://a.example.test:19382'
const NUXT_PUBLIC_URL_B = process.env.SEED_SITE_B_URL || 'http://b.example.test:19382'

function chromeBlocks(brand, portalPolicy, extraNav = []) {
  const isB = brand.startsWith('Beta')
  const sites = isB
    ? [{ label: 'Alpha云智主站', url: NUXT_PUBLIC_URL_A }, { label: 'Beta数科站（本站）', url: NUXT_PUBLIC_URL_B }]
    : [{ label: 'Alpha云智主站（本站）', url: NUXT_PUBLIC_URL_A }, { label: 'Beta数科站', url: NUXT_PUBLIC_URL_B }]
  return [
    {
      component: 'site_header',
      revision: 1,
      props: {
        brand,
        sites,
        portal_policy: portalPolicy,
        nav: [
          { label: '首页', href: '/' },
          isB
            ? { label: '产品中心', href: '/products', children: [{ label: 'Beta主数据平台', href: '/products' }, { label: '数据资产管理方案', href: '/products' }] }
            : { label: '产品中心', href: '/products', children: [{ label: '协同云 CRM 标准版', href: '/products/crm' }, { label: '数据分析旗舰版', href: '/products/bi' }] },
          { label: '行业案例', href: '/cases' },
          { label: '新闻动态', href: '/news' },
          { label: '关于我们', href: '/about' },
          ...extraNav,
          { label: '联系我们', href: '/contact' },
        ],
      },
    },
  ]
}

function footerBlock(brand, phone, email, icp) {
  return {
    component: 'footer',
    revision: 1,
    props: {
      brandName: brand,
      copyright: `© 2026 ${brand}（合成演示数据）`,
      icp,
      contacts: { phone, email, address: '北京市海淀区合成路 1 号（合成地址）', wechat: 'AlphaServiceDemo' },
    },
  }
}

// ---------------- 站点 A ----------------
const portalA = { enabled: true, registration: true, review: true }
const siteA = await ensureSiteByCode('site-a', '品牌A站 Alpha云智', '合成甲科技有限公司', portalA)
await staffReq('PATCH', `/api/v1/staff/sites/${siteA}/branding`, { branding: { theme: '深蓝科技', theme_name: 'deep-blue' }, portal_policy: portalA }, { ifMatch: (await getSite(siteA)).row_version })
await staffReq('PATCH', `/api/v1/staff/records/cms-site/${siteA}`, {
  name: '品牌A站 Alpha云智',
  company: '合成甲科技有限公司',
  contacts: { phone: '400-800-1001', email: 'contact-a@example.test', address: '北京市海淀区合成路1号' },
  seo: { title: 'Alpha云智科技', description: 'Alpha云智科技品牌A站' },
}, { ifMatch: (await getSite(siteA)).row_version })
const sA0 = await getSite(siteA)
if (sA0.status === 'draft') await transitionSite(siteA, 'sm0101-1-a01', '启用品牌A站')

await ensureDomainVerified(siteA, 'a.example.test', true)
await ensureDomainVerified(siteA, 'www.a.example.test', false)

const formDemoA = await createActiveForm(siteA, {
  code: 'demo-booking',
  title: '预约演示与方案咨询',
  kind: 'demo',
  fields: [
    { key: 'person', type: 'text', required: true, mapping: 'person' },
    { key: 'phone', type: 'mobile', required: true, mapping: 'mobile' },
    { key: 'company', type: 'text', required: false, mapping: 'company' },
    { key: 'product', type: 'select', required: false, options: ['协同云 CRM 标准版', '数据分析旗舰版', '企业定制私有云方案'] },
    { key: 'region', type: 'select', required: false, options: ['北京', '上海', '广东', '浙江', '四川', '其他'] },
    { key: 'expect_date', type: 'date', required: false },
    { key: 'demand', type: 'textarea', required: false, mapping: 'demand' },
  ],
  guard: { limit: 30, window_seconds: 60, challenge: false },
  success_action: { message: '预约演示申请已受理，顾问将在 1 个工作日内与您联系确认时间', to_crm: true },
})

const formMessageA = await createActiveForm(siteA, {
  code: 'consult-message',
  title: '在线咨询留言（坐席留资）',
  kind: 'consult',
  fields: [
    { key: 'person', type: 'text', required: false, mapping: 'person' },
    { key: 'phone', type: 'mobile', required: true, mapping: 'mobile' },
    { key: 'company', type: 'text', required: false, mapping: 'company' },
    { key: 'wechat', type: 'text', required: false, mapping: 'wechat' },
    { key: 'demand', type: 'textarea', required: true, mapping: 'demand' },
  ],
  guard: { limit: 50, window_seconds: 60, challenge: false },
  success_action: { message: '留言已受理，客服人员将尽快与您联系', to_crm: true },
})

const formTrialChallengeA = await createActiveForm(siteA, {
  code: 'trial-challenge',
  title: '申请试用（安全验证）',
  kind: 'trial',
  fields: [
    { key: 'person', type: 'text', required: true, mapping: 'person' },
    { key: 'phone', type: 'mobile', required: true, mapping: 'mobile' },
    { key: 'company', type: 'text', required: false, mapping: 'company' },
  ],
  guard: { limit: 20, window_seconds: 60, challenge: true },
  success_action: { message: '试用申请已受理（仅受理申请，未开通任何试用权限）', to_crm: true },
})

const formNewsletterA = await createActiveForm(siteA, {
  code: 'newsletter-sub',
  title: '白皮书资料申请与订阅（不进入 CRM）',
  kind: 'subscribe',
  fields: [
    { key: 'email', type: 'email', required: true, mapping: 'email' },
    { key: 'person', type: 'text', required: false, mapping: 'person' },
  ],
  guard: { limit: 50, window_seconds: 60, challenge: false },
  success_action: { message: '资料申请已记录（当前表单配置不进入 CRM 线索池）', to_crm: false },
})

const formLooseContactA = await createActiveForm(siteA, {
  code: 'loose-contact',
  title: '需求预登记（联系方式选填）',
  kind: 'consult',
  fields: [
    { key: 'company', type: 'text', required: true, mapping: 'company' },
    { key: 'person', type: 'text', required: false, mapping: 'person' },
    { key: 'phone', type: 'mobile', required: false, mapping: 'mobile' },
  ],
  guard: { limit: 50, window_seconds: 60, challenge: false },
  success_action: { message: '登记信息已保存，感谢您的关注', to_crm: true },
})

// 附件核验表单（含必填 file 字段，验证 API-01-026~028 三步核验通过后写入 file_id 提交）
const formAttachmentA = await createActiveForm(siteA, {
  code: 'attachment-apply',
  title: '资料附件核验申请',
  kind: 'consult',
  fields: [
    { key: 'person', type: 'text', required: true, mapping: 'person' },
    { key: 'phone', type: 'mobile', required: true, mapping: 'mobile' },
    { key: 'attachment', type: 'file', required: true },
  ],
  guard: { limit: 50, window_seconds: 60, challenge: false },
  success_action: { message: '附件申请已核验受理', to_crm: true },
})

// 301/302 规则 SQL 夹具（cms_seo_rule 无员工写入 HTTP 路由，仅造规则事实，执行走真实 /api/v1/public/redirects）
for (const [key, target, code] of [
  ['/old-products', '/products', 301],
  ['/old-crm', '/old-products', 301],
  ['/promo-temp', '/lp/spring-demo', 302],
]) {
  sql(`INSERT INTO cms_seo_rule (site_id, kind, rule_key, target, http_code, enabled, created_at, updated_at)
       VALUES ('${siteA}', 'redirect', '${key}', '${target}', ${code}, true, now(), now())
       ON CONFLICT (site_id, kind, rule_key) DO UPDATE SET target = EXCLUDED.target, http_code = EXCLUDED.http_code, enabled = true, updated_at = now();`)
  fixtures.push({ table: 'cms_seo_rule', action: `insert redirect rule ${key} -> ${target} (${code})`, reason: 'cms_seo_rule 员工写入路由未在 routes.rs 注册；仅插入规则数据，301/302 执行由后端 GET /api/v1/public/redirects 与 Nuxt 中间件真实完成' })
}

const navA = chromeBlocks('Alpha云智科技', { ...portalA, menus: { hidden_portal_promo: false } }, [{ label: '快照隐藏菜单项', href: '/portal/hidden-promo', portal_key: 'hidden_portal_promo' }])
const footA = footerBlock('Alpha云智科技', '400-800-1001', 'contact-a@example.test', '京ICP备2026000001号-1（合成）')

const productsA = [
  {
    id: 'prod-crm', name: '协同云 CRM 标准版', slug: 'crm', category: '客户与营销',
    summary: '覆盖官网获客、线索分配、客户跟进、商机报价与回款协同的一体化 CRM。',
    price_mode: 'public', public_price: '9800', license: '按年订阅授权',
    features: ['线索自动分配', '公海回收保护', '报价版本管理'],
    versions: [
      { id: 'crm-v-std', name: '标准版', price_mode: 'public', public_price: '9800', license: '50 账号/年', features: ['线索管理', '客户公海', '基础报表'] },
      { id: 'crm-v-pro', name: '专业版', price_mode: 'public', public_price: '19800', license: '200 账号/年', features: ['线索管理', '客户公海', '提成核算', 'AI 摘要预留'] },
      { id: 'crm-v-ent', name: '旗舰版', price_mode: 'negotiate', license: '私有化不限账号', features: ['全部功能', '专属实施顾问', '定制集成'] },
    ],
  },
  {
    id: 'prod-bi', name: '数据分析旗舰版', slug: 'bi', category: '数据与智能',
    summary: '统一经营指标口径、跨主体对账分析与可视化驾驶舱。',
    price_mode: 'from', public_price: '50000', license: '私有化年度授权',
    features: ['经营指标字典', '多维分析', '权限行列级控制'],
    versions: [
      { id: 'bi-v-std', name: '标准分析包', price_mode: 'from', public_price: '50000', license: '10 并发', features: ['经营总览', '销售漏斗'] },
      { id: 'bi-v-flag', name: '旗舰决策包', price_mode: 'negotiate', license: '不限并发', features: ['全部主题', '自定义指标', '定时订阅'] },
    ],
  },
  {
    id: 'prod-private', name: '企业定制私有云方案', slug: 'private-cloud', category: '定制与交付',
    summary: '面向大型软件与技术服务企业的专属部署与流程定制服务。',
    price_mode: 'negotiate', license: '按项目定制',
    features: ['内网离线部署', '专属流程定制', '7×24 专家支持'],
    versions: [],
  },
  {
    id: 'prod-hidden', name: '保密项目联合实验室', slug: 'secret-lab', category: '定制与交付',
    summary: '定向邀请制联合研发服务，价格与方案详情仅线下沟通。',
    price_mode: 'hidden', public_price: '888888', cost: '333333', bottom_price: '222222', license: '定向授权',
    features: ['联合研发', '保密协议'],
    versions: [],
  },
]

const casesA = [
  { id: 'c-mfg', title: '大型装备制造集团营销服一体化', industry: '制造业', scenario: '智能排产', summary: '打通官网询盘、渠道报备与区域公海分配，线索响应时长缩短 42%。', slug: 'mfg-equip', customer_name: '华东精密重工机密客户有限公司', public_authorized: false, anonymized: true },
  { id: 'c-fin', title: '产业金融服务平台客户协同升级', industry: '金融', scenario: '渠道协同', summary: '多主体客户隔离与协作跟单，跨部门撞单率下降 60%。', slug: 'fin-coop', customer_name: '中原产业金融客户授权示范有限公司', public_authorized: true, anonymized: false },
  { id: 'c-ret', title: '连锁零售 SaaS 渠道增长实践', industry: '零售', scenario: '渠道协同', summary: '多级栏目与渠道追踪链接助力活动转化翻倍。', slug: 'retail-growth', customer_name: '星河连锁商业有限公司', public_authorized: true, anonymized: false },
  { id: 'c-med', title: '医疗器械服务商项目管理案例', industry: '医疗', scenario: '数字交付', summary: '客户档案与服务权益联动，服务到期续费提醒自动化。', slug: 'med-service', customer_name: '康宁医疗未授权内部名称', public_authorized: false, anonymized: true },
  { id: 'c-log', title: '跨境物流企业报价协同案例', industry: '物流', scenario: '智能报价', summary: '三版报价差异追溯与投递确认闭环，报价周期由 3 天缩至 4 小时。', slug: 'log-quote', customer_name: '远洋联运客户有限公司', public_authorized: true, anonymized: false },
]

const newsArticles = Array.from({ length: 23 }, (_, i) => ({
  id: `news-${i + 1}`,
  title: i === 0 ? 'Alpha云智正式发布协同云 CRM 标准版 2026' : i === 1 ? '《企业官网获客与 CRM 联动白皮书》开放申请' : `产品动态与企业服务观察第 ${i + 1} 期`,
  category: i === 1 ? '资料下载' : i % 3 === 0 ? '产品资讯' : '企业动态',
  path: i === 0 ? '/news/2026-product-launch' : `/about`,
  summary: '围绕软件与技术服务企业的官网获客、CRM 协同与交付管理，分享产品能力与实践方法。',
  author: i % 2 === 0 ? 'Alpha品牌市场部' : '产品研发中心',
  source: 'Alpha云智官方',
  published_at: `2026-12-${String(20 - (i % 18)).padStart(2, '0')}T02:00:00Z`,
  pinned: i === 0,
  recommended: i === 1,
  kind: i === 1 ? 'download' : 'article',
  form_id: i === 1 ? formNewsletterA : undefined,
}))

const pagesA = [
  {
    path: '/', kind: 'home', title: 'Alpha云智科技 - 软件与技术服务经营数字化官网',
    seo: { title: 'Alpha云智科技官网 - 协同云CRM与经营数字化平台', description: 'Alpha云智科技提供协同云 CRM、经营数据分析与行业数字化方案，支持多站点私有化部署与预约演示。', keywords: 'CRM,官网管理,私有化部署,Alpha云智', share_title: 'Alpha云智科技 - 让获客与经营协同生长', share_image: '/share-alpha-default.png', site_name: 'Alpha云智科技', brand: 'Alpha云智科技', icp: '京ICP备2026000001号-1（合成）', portal_policy: portalA },
    layout: [
      ...navA,
      { component: 'hero', revision: 1, props: { eyebrow: '软件与技术服务企业经营管理平台', title: '版本一宣传语 V1｜让每一次咨询都沉淀为长期客户资产', description: '从多品牌官网获客到 CRM 销售协同，一套私有化平台贯通线索、客户、商机与合同履约。', primary_text: '预约演示', primary_href: '/contact?intent=demo', secondary_text: '了解产品', secondary_href: '/products', animate: true } },
      { component: 'features', revision: 1, props: { title: '核心优势', subtitle: '围绕获客、转化、交付与服务的全链路数字化能力', items: [{ title: '多站点品牌独立运营', description: '按已核验域名解析站点，各站独立装修、SEO 与获客表单，数据严格隔离。' }, { title: '表单与 CRM 自动衔接', description: '原始咨询独立保存、幂等防重、按规则分配负责人并生成首次跟进待办。' }, { title: '私有化安全合规', description: '支持内网离线部署，字段级权限裁剪与客户公开授权保护。' }] } },
      { component: 'product_list', revision: 1, props: { title: '核心产品矩阵', items: productsA.slice(0, 3) } },
      { component: 'case_list', revision: 1, props: { title: '客户成功实践', items: casesA.slice(0, 3) } },
      { component: 'metrics', revision: 1, props: { title: '平台运行成效（合成演示指标）', items: [{ label: '服务企业客户', value: '1,200+' }, { label: '线索响应效率提升', value: '42%' }, { label: '系统可用性目标', value: '99.9%' }, { label: '支持部署形态', value: '私有化' }] } },
      { component: 'news_list', revision: 1, props: { title: '新闻与洞察', items: newsArticles.slice(0, 3) } },
      { component: 'form_block', revision: 1, props: { form_id: formDemoA, title: '预约演示与专属方案咨询', kind: 'demo' } },
      ...footA ? [footA] : [],
    ],
  },
  {
    path: '/products', kind: 'product', title: '产品中心',
    seo: { title: '产品中心 - 软件产品与版本对比', description: '浏览 Alpha云智 公开产品目录、商业版本与功能对比；公开定价、起售价、面议与隐藏模式清晰区分。', share_title: 'Alpha云智 产品中心与版本对比', share_image: '/share-alpha-products.png' },
    layout: [
      ...navA,
      { component: 'product_list', revision: 1, props: { title: '全部公开产品', items: productsA } },
      { component: 'faq', revision: 1, props: { title: '选购常见问题', items: [{ question: '支持本地私有化部署吗？', answer: '支持 Linux 私有化单机与内网离线环境部署。' }, { question: '面议产品如何获取报价？', answer: '点击“预约演示”提交需求后，顾问将结合账号规模与模块范围出具正式方案。' }] } },
      ...[footA],
    ],
  },
  {
    path: '/products/crm', kind: 'product', title: '协同云 CRM 标准版',
    seo: { title: '协同云 CRM 标准版 - 功能与商业版本', description: '面向软件与技术服务企业的线索、客户、商机、演示与报价全流程 CRM。', share_title: '协同云 CRM 标准版', share_image: '/share-crm.png' },
    layout: [
      ...navA,
      { component: 'product_list', revision: 1, props: { title: '协同云 CRM 版本与授权', items: [productsA[0]] } },
      { component: 'rich', revision: 1, props: { title: '全渠道线索统一归集', html: '<p>官网获客表单、在线留言与线下录入统一进入 CRM 查重与分配流程。每条原始咨询独立保存来源站点、UTM 参数与页面路径，重复提交通过幂等凭据拦截。</p>' } },
      { component: 'rich', revision: 1, props: { title: '公海保护与跟进计时', html: '<p>支持公海池领取上限、回收保护期与冷却期控制；首次真实拨号与有效沟通分开记录，7 天有效跟进时限精确按业务时钟核算。</p>' } },
      { component: 'case_list', revision: 1, props: { title: '典型应用案例', items: casesA.slice(0, 2) } },
      ...[footA],
    ],
  },
  {
    path: '/products/bi', kind: 'product', title: '数据分析旗舰版',
    seo: { title: '数据分析旗舰版 - 经营指标与多维分析', description: '统一口径经营驾驶舱与权限行列级数据隔离分析。' },
    layout: [
      ...navA,
      { component: 'product_list', revision: 1, props: { title: '数据分析旗舰版版本', items: [productsA[1]] } },
      { component: 'rich', revision: 1, props: { title: '指标口径一致', html: '<p>统一线索有效率、线索转客户率与商机赢单率统计口径，严格区分签约金额与实际回款。</p>' } },
      ...[footA],
    ],
  },
  {
    path: '/cases', kind: 'case', title: '行业方案与客户案例',
    seo: { title: '行业解决方案与客户案例库', description: '按行业与业务场景浏览 Alpha云智 客户案例；未获公开授权的案例均匿名展示。', share_title: 'Alpha云智 行业方案与案例库' },
    layout: [...navA, { component: 'case_list', revision: 1, props: { title: '精选案例', items: casesA } }, ...[footA]],
  },
  {
    path: '/cases/mfg-equip', kind: 'case', title: '大型装备制造集团营销服一体化',
    seo: { title: '制造业营销服一体化案例详情', description: '背景目标、实施方案与成效指标全解析。' },
    layout: [
      ...navA,
      { component: 'rich', revision: 1, props: { title: '项目背景与需求', html: '<p>客户原有多个区域子站各自收集询盘，重复线索多、分配慢，管理层难以追踪首次响应与商机转化来源。</p>' } },
      { component: 'rich', revision: 1, props: { title: '实施方案', html: '<p>部署多站点统一入口，各区域站点独立域名与装修，表单提交按意向产品与地区规则分配至销售团队，同时保留首次与最近来源归因。</p>' } },
      { component: 'metrics', revision: 1, props: { title: '项目成效（经客户授权公开指标）', items: [{ label: '响应时长缩短', value: '42%' }, { label: '重复建档减少', value: '78%' }, { label: '上线周期', value: '6 周' }] } },
      ...[footA],
    ],
  },
  {
    path: '/news', kind: 'news', title: '新闻动态与资料下载',
    seo: { title: '新闻动态与资料中心', description: 'Alpha云智 企业新闻、产品版本发布与公开白皮书资料。' },
    layout: [...navA, { component: 'news_list', revision: 1, props: { title: '最新发布', categories: ['企业动态', '产品资讯', '资料下载'], items: newsArticles } }, ...[footA]],
  },
  {
    path: '/news/2026-product-launch', kind: 'news', title: 'Alpha云智正式发布协同云 CRM 标准版 2026',
    seo: { title: '协同云 CRM 标准版 2026 正式发布', description: '新一代官网获客与销售协同引擎发布，支持多站点快照渲染与字段级权限。', author: 'Alpha品牌市场部', published_at: '2026-12-20T02:00:00Z', share_title: '协同云 CRM 标准版 2026 正式发布' },
    layout: [
      ...navA,
      { component: 'rich', revision: 1, props: { title: '发布亮点', html: '<p>新版本聚焦多品牌官网域名隔离、装修快照原子发布与公开端获客表单幂等流转。访客在 PC 与 H5 均可获得一致的信息结构。</p>' } },
      { component: 'rich', revision: 1, props: { title: '安全与权限', html: '<p>服务端逐对象鉴权与字段模式裁剪默认生效，公开端仅渲染已发布且处于有效期内的快照内容，草稿版本绝不替换线上展示。</p>' } },
      ...[footA],
    ],
  },
  {
    path: '/about', kind: 'page', title: '关于 Alpha云智',
    seo: { title: '关于我们 - Alpha云智科技', description: '专注软件与技术服务企业经营管理数字化的产品团队。' },
    layout: [
      ...navA,
      { component: 'rich', revision: 1, props: { title: '企业简介', author: 'Alpha云智品牌中心', published_at: '2026-12-01T01:00:00Z', html: '<p>Alpha云智科技（合成演示品牌）是一家面向软件与技术服务企业提供经营管理平台的产品公司。我们围绕 CRM、项目交付、财务对账与组织权限构建可私有化部署的一体化系统。</p><p>坚持数据主权归属客户企业，支持完全内网离线运行。</p>' } },
      { component: 'rich', revision: 1, props: { title: '服务理念', html: '<p>以真实业务事实为依据，所有关键流程留痕可追溯，用工程确定性换取企业长期信任。</p>' } },
      { component: 'contact', revision: 1, props: { title: '联系我们' } },
      ...[footA],
    ],
  },
  {
    path: '/lp/spring-demo', kind: 'page', title: '2026 春季产品体验季 · 专属演示预约',
    seo: { title: '春季产品体验季 - 预约专属顾问演示', description: '限时体验季推广落地页，预约协同云 CRM 一对一产品演示。', share_title: '春季产品体验季预约通道' },
    layout: [
      ...navA,
      { component: 'hero', revision: 1, props: { eyebrow: '推广活动 · SPRING2026', title: '春季数字化体验季，一对一拆解您的获客转化瓶颈', description: '提交预约即可获得行业顾问定制的 CRM 演示方案与官网落地页诊断建议。', primary_text: '立即预约体验', primary_href: '#campaign-apply', secondary_text: '查看常规产品', secondary_href: '/products' } },
      { component: 'features', revision: 1, props: { title: '活动专属权益（预约权益，非自动开通）', items: [{ title: '行业场景诊断', description: '顾问结合您的销售流程梳理线索分配与公海规则。' }, { title: '1 对 1 在线演示', description: '30 分钟远程会议演示核心模块，支持屏幕共享答疑。' }, { title: '专属部署评估', description: '提供私有化部署资源与离线安装评估清单。' }] } },
      { component: 'form_block', revision: 1, props: { form_id: formDemoA, kind: 'demo', campaign_id: '44444444-4444-4444-8444-444444444444', campaign: { campaign_code: 'SPRING2026', status: 'active', starts_at: '2026-01-01T00:00:00Z', ends_at: '2027-12-31T23:59:59Z' }, title: '预约春季专属演示' } },
      ...[footA],
    ],
  },
  {
    path: '/lp/expired-promo', kind: 'page', title: '新春限时体验活动（已结束）',
    seo: { title: '历史活动专题（已结束）', description: '本活动已结束，表单停止收集。' },
    layout: [
      ...navA,
      { component: 'hero', revision: 1, props: { eyebrow: '历史活动回顾', title: '新春限时体验活动圆满收官', description: '感谢您的关注，常规产品咨询与演示预约持续开放。' } },
      { component: 'form_block', revision: 1, props: { form_id: formDemoA, campaign: { status: 'ended', starts_at: '2020-01-01T00:00:00Z', ends_at: '2020-02-01T00:00:00Z' }, title: '活动专属表单（已停止收集）' } },
      ...[footA],
    ],
  },
  {
    path: '/search', kind: 'page', title: '站内搜索',
    seo: { title: '站内搜索', ui_code: 'UI-01-09', robots: 'index,follow' },
    layout: [...navA, ...[footA]],
  },
  {
    path: '/contact', kind: 'page', title: '咨询与演示预约',
    seo: { title: '联系我们 - 预约演示与方案咨询', description: '预约产品演示、申请方案咨询或留下您的业务需求。' },
    layout: [...navA, { component: 'form_block', revision: 1, props: { form_id: formDemoA, kind: 'demo', title: '预约演示与方案咨询' } }, ...[footA]],
  },
  {
    path: '/service', kind: 'page', title: '在线客服与人工咨询',
    seo: { title: '在线客服与人工留言', description: '联系人工坐席或提交离线留言。', ui_code: 'UI-01-11' },
    layout: [...navA, { component: 'form_block', revision: 1, props: { form_id: formMessageA, title: '坐席留言与回访请求' } }, ...[footA]],
  },
  {
    path: '/trial-challenge', kind: 'page', title: '申请试用（安全验证通道）',
    seo: { title: '申请产品试用', description: '提交产品试用申请。' },
    layout: [...navA, { component: 'form_block', revision: 1, props: { form_id: formTrialChallengeA, kind: 'trial', title: '申请产品试用' } }, ...[footA]],
  },
  {
    path: '/loose-register', kind: 'page', title: '合作意向预登记',
    seo: { title: '合作意向预登记', description: '预登记企业合作意向。' },
    layout: [...navA, { component: 'form_block', revision: 1, props: { form_id: formLooseContactA, title: '需求预登记' } }, ...[footA]],
  },
  {
    path: '/partner-only', kind: 'page', title: '合作伙伴内部专刊',
    seo: { title: '合作伙伴内部专刊', description: '合作伙伴专刊（需客户登录）', robots: 'noindex, nofollow' },
    layout: [...navA, { component: 'rich', revision: 1, props: { title: '伙伴专刊正文', audience: 'customer', html: '<p>仅限登录客户可见的内部政策正文 SECRET-PARTNER-BODY-9911。</p>' } }, ...[footA]],
  },
  // 8 篇标题含唯一短语「协同云分页检索样本」的公开资讯页：用于 API-01-002 o:<offset> 游标分页确定性实测（kind=news）
  ...Array.from({ length: 8 }, (_, i) => ({
    path: `/news/search-page-${i + 1}`,
    kind: 'news',
    title: `协同云分页检索样本第 ${i + 1} 期`,
    seo: { title: `协同云分页检索样本第 ${i + 1} 期`, description: `公开检索游标分页样本 ${i + 1}，协同云公开资讯。`, robots: 'index,follow' },
    layout: [...navA, { component: 'rich', revision: 1, props: { title: '样本说明', html: `<p>第 ${i + 1} 期公开资讯样本，介绍官网协同管理实践。</p>` } }, ...[footA]],
  })),
]

const versionIdsA = []
let homeV1 = null
for (const p of pagesA) {
  const saved = await saveReadyVersion(siteA, p)
  versionIdsA.push(saved.versionId)
  if (p.path === '/') homeV1 = saved
}
const releaseA1 = await publishRelease(siteA, versionIdsA)
const sAAfterRelease = await getSite(siteA)
if (sAAfterRelease.status !== 'active') await transitionSite(siteA, 'sm0101-1-a01', '发布批次上线并启用品牌A站')

// S18-08 前置：保存一个未发布的新草稿 V2（state=draft），线上不得受影响
const draftV2 = await staffReq('POST', `/api/v1/staff/sites/${siteA}/page-versions`, {
  page_id: homeV1.pageId,
  title: 'Alpha云智科技 - 软件与技术服务经营数字化官网',
  path: '/',
  kind: 'home',
  layout: [
    ...navA,
    { component: 'hero', revision: 1, props: { eyebrow: '软件与技术服务企业经营管理平台', title: '版本二宣传语 V2｜让每一次咨询都沉淀为长期客户资产（新发布）', description: '第二版线上发布正文说明。', primary_text: '预约演示', primary_href: '/contact?intent=demo', secondary_text: '了解产品', secondary_href: '/products' } },
    ...pagesA[0].layout.slice(2),
  ],
  seo: pagesA[0].seo,
}, { ifMatch: sAAfterRelease.row_version })

// ---------------- 站点 B（跨站隔离与 portal_policy.enabled=false 对照） ----------------
const portalB = { enabled: false, registration: false, review: true }
const siteB = await ensureSiteByCode('site-b-web', '品牌B站 Beta数科', '合成甲科技有限公司', portalB)
await staffReq('PATCH', `/api/v1/staff/records/cms-site/${siteB}`, {
  company: '合成甲科技有限公司',
  contacts: { phone: '400-800-2002', email: 'service-b@beta.example.test', address: '上海市浦东新区数科路 88 号（合成）' },
}, { ifMatch: (await getSite(siteB)).row_version })
await ensureDomainVerified(siteB, 'b.example.test', true)
await ensureDomainVerified(siteB, 'b-alt.example.test', false)

const formB = await createActiveForm(siteB, {
  code: 'demo-booking',
  title: 'Beta站专属预约表单',
  kind: 'demo',
  fields: [
    { key: 'person', type: 'text', required: true, mapping: 'person' },
    { key: 'mobile', type: 'mobile', required: true, mapping: 'mobile' },
  ],
  guard: { limit: 50, window_seconds: 60, challenge: false },
  success_action: { message: 'Beta站预约已受理', to_crm: true },
})

const pagesB = [
  {
    path: '/', kind: 'home', title: 'Beta数科品牌B站首页',
    seo: { title: 'Beta品牌独立首页专属标题', description: 'Beta品牌独立首页，专注数据资产管理服务。', site_name: 'Beta数科', brand: 'Beta数科', portal_policy: portalB },
    layout: [
      ...chromeBlocks('Beta数科', portalB),
      { component: 'hero', revision: 1, props: { eyebrow: 'BETA DIGITAL', title: 'Beta品牌独立首页专属标题', description: 'Beta品牌专注于企业主数据与资产数字化服务。', primary_text: '了解Beta方案', primary_href: '/products', secondary_text: '预约咨询', secondary_href: '/contact' } },
      { component: 'form_block', revision: 1, props: { form_id: formB, title: 'Beta站专属预约' } },
      { component: 'footer', revision: 1, props: { brandName: 'Beta数科', icp: '沪ICP备2026999999号（合成）', contacts: { phone: '400-800-2002', email: 'service-b@beta.example.test' } } },
    ],
  },
  {
    path: '/search', kind: 'search', title: 'Beta站内搜索',
    seo: { title: 'Beta站内搜索', ui_code: 'UI-01-09' },
    layout: [
      ...chromeBlocks('Beta数科', portalB),
      { component: 'footer', revision: 1, props: { brandName: 'Beta数科', contacts: { phone: '400-800-2002' } } },
    ],
  },
  {
    path: '/products', kind: 'product', title: 'Beta主数据产品',
    seo: { title: 'Beta主数据管理产品' },
    layout: [
      ...chromeBlocks('Beta数科', portalB),
      { component: 'product_list', revision: 1, props: { title: 'Beta产品线', items: [{ id: 'b-md', name: 'Beta主数据平台', category: '主数据', summary: '企业主数据治理与分发平台', price_mode: 'negotiate' }] } },
      { component: 'footer', revision: 1, props: { brandName: 'Beta数科', contacts: { phone: '400-800-2002' } } },
    ],
  },
]
const versionIdsB = []
for (const p of pagesB) versionIdsB.push((await saveReadyVersion(siteB, p)).versionId)
const releaseB1 = await publishRelease(siteB, versionIdsB)
const sBAfter = await getSite(siteB)
if (sBAfter.status !== 'active') await transitionSite(siteB, 'sm0101-1-a01', '启用品牌B站')

// ---------------- 站点 Draft（已绑定已核验域名但站点处于 draft 且未发布） ----------------
const siteDraft = await ensureSiteByCode('site-draft-web', '未发布草稿站', '合成甲科技有限公司', portalA)
await ensureDomainVerified(siteDraft, 'draft.example.test', true)

// ---------------- 客户账号夹具（仅用于客户域会话守卫验证；真实登录走 /auth/sessions） ----------------
// 0010 最小权限收敛后 org_admin 不再默认拥有 crm_customer 建档权限（B2-QA-01 修复生效）：
// 客户守卫测试仅需一个 iam_member 归属主体，改用 SQL 夹具插入该客户基础行并登记，不改角色规则、不借后台员工接口越权。
let customerId = sql(`SELECT id FROM crm_customer WHERE credit_code = '91110000MA01SYNTH1X' LIMIT 1;`)
if (!customerId) {
  customerId = sql(`INSERT INTO crm_customer (code, name, kind, first_source, lifecycle, ownership, credit_code, created_at, updated_at)
    VALUES ('CU-GUARD-FIXTURE', '合成客户企业甲有限公司', 'enterprise', '测试夹具', 'prospect', 'private', '91110000MA01SYNTH1X', now(), now()) RETURNING id;`)
  fixtures.push({ table: 'crm_customer', action: `insert guard-only customer base row id=${customerId} code=CU-GUARD-FIXTURE`, reason: '0010 权限收敛后 org_admin 默认无 crm_* 权限；该客户仅作客户会话守卫 iam_member 归属前置事实，不参与公开表单线索/转化统计' })
}
if (!customerId) throw new Error('未能创建或找到客户前置记录，请确认 API 数据库与 psql PGDATABASE 为同一隔离库')
const orgAdminCrmRuleCnt = Number(sql(`SELECT count(*) FROM iam_rule WHERE role_id = '01900000-0000-7000-8000-000000000001' AND resource LIKE 'crm_%';`))
if (orgAdminCrmRuleCnt !== 0) throw new Error(`0010 未生效：org_admin 仍有 ${orgAdminCrmRuleCnt} 条 crm_* 默认规则`)
const adminHash = sql(`SELECT pwd_hash FROM iam_account WHERE login = '${ADMIN_LOGIN}' AND realm = 'staff' ORDER BY created_at ASC LIMIT 1;`)
let custAccId = sql(`SELECT id FROM iam_account WHERE login = 'cust_guard_demo' AND realm = 'customer' LIMIT 1;`)
if (custAccId) {
  sql(`UPDATE iam_account SET pwd_hash = '${adminHash}', state = 'active' WHERE id = '${custAccId}';`)
} else {
  custAccId = sql(`INSERT INTO iam_account (realm, login, pwd_hash, state, created_at, updated_at) VALUES ('customer', 'cust_guard_demo', '${adminHash}', 'active', now(), now()) RETURNING id;`)
}
sql(`DELETE FROM iam_binding WHERE account_id = '${custAccId}';`)
sql(`DELETE FROM iam_member_site WHERE member_id IN (SELECT id FROM iam_member WHERE account_id = '${custAccId}');`)
sql(`DELETE FROM iam_member WHERE account_id = '${custAccId}';`)
const custMemberId = sql(`INSERT INTO iam_member (account_id, customer_id, state, approved_at, created_at, updated_at) VALUES ('${custAccId}', '${customerId}', 'active', now(), now(), now()) RETURNING id;`)
sql(`INSERT INTO iam_binding (account_id, role_id, member_id, starts_at, granted_by, created_at, updated_at) VALUES ('${custAccId}', '01900000-0000-7000-8000-000000000009', '${custMemberId}', now(), '${custAccId}', now(), now());`)
sql(`INSERT INTO iam_member_site (member_id, site_id, starts_at) VALUES ('${custMemberId}', '${siteA}', now()), ('${custMemberId}', '${siteB}', now());`)
fixtures.push(
  { table: 'iam_account', action: `created customer realm account cust_guard_demo (id=${custAccId}) reusing admin argon2 hash`, reason: '客户注册接口未在 B2 范围（TBD-05），仅用于验证客户域会话守卫与客户中心合同/开票联调' },
  { table: 'iam_member', action: `linked account to customer ${customerId} state=active (member=${custMemberId})`, reason: '客户成员关系前置夹具（PRODUCT §1.3 允许并须标注）' },
  { table: 'iam_binding', action: `bound member ${custMemberId} to customer_member(0009)`, reason: '补齐客户成员基线门户读取规则（合同列表/详情）；D-023' },
  { table: 'iam_member_site', action: `bound member ${custMemberId} to siteA=${siteA} siteB=${siteB}`, reason: '客户中心门户按站点准入前置（D-023）' },
)

const summary = {
  generatedAt: new Date().toISOString(),
  apiBase: API,
  siteA: { id: siteA, host: 'a.example.test', release1: releaseA1, homePageId: homeV1.pageId, homeV1VersionId: homeV1.versionId, draftV2VersionId: draftV2.body.data.version_id },
  siteB: { id: siteB, host: 'b.example.test', altHost: 'b-alt.example.test', release1: releaseB1 },
  siteDraft: { id: siteDraft, host: 'draft.example.test' },
  formsA: { demo: formDemoA, message: formMessageA, trialChallenge: formTrialChallengeA, newsletter: formNewsletterA, looseContact: formLooseContactA, attachment: formAttachmentA },
  formB,
  customerFixture: { login: 'cust_guard_demo', password: ADMIN_PASSWORD, customerId, accountId: custAccId, orgAdminCrmRuleCount: orgAdminCrmRuleCnt },
  fixtures,
}
writeFileSync(OUT, JSON.stringify(summary, null, 2), 'utf8')
console.log(JSON.stringify(summary, null, 2))
