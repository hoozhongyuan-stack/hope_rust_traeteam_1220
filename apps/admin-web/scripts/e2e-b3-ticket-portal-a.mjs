/**
 * B3 S3 客户门户工单 E2E 场景（第一批：UI-05-01 我的工单/披露与站点准入/SSR与H5，UI-05-02 提交报障/幂等与CSRF）。
 */
import {
  ENV,
  api,
  uiLogin,
  realmLogin,
  tryRealmLogin,
  observeRequests,
  countExportButtons,
  shot,
  sql,
  escapeSql,
  waitForCondition,
} from './e2e-b3-ticket-helpers.mjs'
import { makeStaffTicket, coverScope } from './e2e-b3-ticket-fixtures.mjs'
import { grantDisclosure } from './e2e-b3-ticket-fixtures.mjs'

async function portalContextWithPage(browser, memberKey, F, { siteId, viewport = { width: 1440, height: 960 } } = {}) {
  const m = F.members[memberKey]
  const sid = siteId !== undefined ? siteId : m.siteIds[0]
  const context = await realmLogin(browser, { realm: 'customer', login: m.login, siteId: sid, viewport })
  const page = context.pages()[0] || (await context.newPage())
  page.__reqLog = { all: [], writes: [] }
  observeRequests(page, page.__reqLog)
  return { context, page }
}

export async function registerPortalScenariosA(runScenario, F, D) {
  const catBug = F.defs.catBug
  const custA = F.customers.custA
  const custB = F.customers.custB

  await runScenario('S-POR-UI01-SCOPE', 'UI-05-01 我的工单：披露范围准入（05_003/05_004）、仅披露合同可见、跨客户隔离、内部成员角色与无导出、SSR/no-store/H5', {
    uiCodes: ['UI-05-01', 'UI-05-03'],
    kind: '门户披露与权限隔离',
  }, async (ctx) => {
    // 造两张仅由员工代录（submitter 非客户成员）的工单：T_DISC 覆盖在 cDisc，T_PRIV 覆盖在 cPrivate
    const tDisc = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `披露合同内工单-${F.runTag}` })
    const tPriv = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `未披露合同工单-${F.runTag}` })
    await coverScope(F.ctx.svc, tDisc.id, { contractId: F.contracts.cDisc.contractId, rightId: F.contracts.cDisc.lineId })
    await coverScope(F.ctx.svc, tPriv.id, { contractId: F.contracts.cPrivate.contractId, rightId: F.contracts.cPrivate.lineId })

    // 1. custmember（普通成员、无披露、非提交人）初始：列表 422 05_003_TICKET_SCOPE、详情 422 05_004_TICKET_HIDDEN
    const pm0 = await portalContextWithPage(F.browser, 'custmember', F)
    try {
      await pm0.page.goto(`${ENV.webBase}/portal/tickets`, { waitUntil: 'networkidle' })
      await pm0.page.locator('[data-test="portal-tickets-error"]').waitFor({ state: 'visible' })
      const kind = await pm0.page.locator('[data-test="portal-tickets-error"]').getAttribute('data-error-kind')
      const listTableVisible = await pm0.page.locator('[data-test="portal-ticket-table"]').isVisible().catch(() => false)
      ctx.check('无披露非本人成员访问 UI-05-01 展示隐藏态提示（data-error-kind=hidden）且不展示任何工单表', kind === 'hidden' && !listTableVisible, { kind, errorText: await pm0.page.locator('[data-test="portal-tickets-error"]').innerText().then((t) => t.slice(0, 150)) })

      await pm0.page.goto(`${ENV.webBase}/portal/tickets/${tDisc.id}`, { waitUntil: 'networkidle' })
      await pm0.page.locator('[data-test="portal-detail-hidden"]:visible').waitFor({ state: 'visible', timeout: 10000 })
      const hiddenBody0 = await pm0.page.locator('body').innerText()
      ctx.check('无披露非本人成员直访详情 UI-05-03 显示 portal-detail-hidden 且不渲染任何详情字段/单号', (await pm0.page.locator('[data-test="portal-detail-status"]').count()) === 0 && (await pm0.page.locator('[data-test="portal-messages-card"]').count()) === 0 && !hiddenBody0.includes(tDisc.ticket_no), { hasStatus: (await pm0.page.locator('[data-test="portal-detail-status"]').count()) > 0 })
      await shot(pm0.page, '22-portal-hidden-no-disclosure')

      // 直连后端 API 核实错误码确为 05_003 / 05_004
      const rList = await api(F.ctx.custMember, 'GET', '/api/v1/portal/tickets')
      const rDet = await api(F.ctx.custMember, 'GET', `/api/v1/portal/tickets/${tDisc.id}`)
      ctx.check('后端未披露返回 05_003_TICKET_SCOPE / 05_004_TICKET_HIDDEN', rList.status === 422 && rList.json?.code === '05_003_TICKET_SCOPE' && rDet.status === 422 && rDet.json?.code === '05_004_TICKET_HIDDEN', { list: rList.json?.code, det: rDet.json?.code })
    } finally {
      await pm0.context.close()
    }

    // 2. 授予 cDisc 合同披露 scope=["tickets"] → 只见 cDisc 覆盖工单，不见 cPrivate 工单
    grantDisclosure(F.contracts.cDisc.versionId, F.members.custmember.memberId, ['tickets'])
    const pm1 = await portalContextWithPage(F.browser, 'custmember', F)
    try {
      await pm1.page.goto(`${ENV.webBase}/portal/tickets`, { waitUntil: 'networkidle' })
      await pm1.page.locator(`[data-test="portal-ticket-row-${tDisc.ticket_no}"]`).waitFor({ state: 'visible', timeout: 10000 })
      const hasPrivRow = (await pm1.page.locator(`[data-test="portal-ticket-row-${tPriv.ticket_no}"]`).count()) > 0
      ctx.check('授予披露后：cDisc 合同覆盖工单在列表可见，未披露的 cPrivate 合同工单仍严格不可见', !hasPrivRow, { hasPrivRow })

      // 状态筛选与跳转详情入口（在含 T_DISC 的列表页测试入口）
      await pm1.page.locator('[data-test="portal-status-filter"]').selectOption('new')
      await pm1.page.waitForTimeout(300)
      const visibleRows = await pm1.page.locator('[data-test="portal-ticket-table"] tbody tr').count()
      ctx.check('UI-05-01 状态下拉本地筛选生效（new 状态下 T_DISC 仍在列表）', visibleRows >= 1 && (await pm1.page.locator(`[data-test="portal-ticket-row-${tDisc.ticket_no}"]`).count()) === 1, { visibleRows })
      await pm1.page.locator('[data-test="portal-status-filter"]').selectOption('')

      await pm1.page.locator(`[data-test="portal-view-${tDisc.ticket_no}"]`).first().click()
      await pm1.page.waitForURL((u) => u.pathname === `/portal/tickets/${tDisc.id}`, { timeout: 10000 })
      await pm1.page.locator('[data-test="portal-ticket-detail-page"]').waitFor({ state: 'visible' })
      ctx.check('点击「查看进度」从 UI-05-01 进入对应工单 UI-05-03 详情', true, pm1.page.url())

      await pm1.page.goto(`${ENV.webBase}/portal/tickets/${tPriv.id}`, { waitUntil: 'networkidle' })
      await pm1.page.locator('[data-test="portal-detail-hidden"]:visible').waitFor({ state: 'visible' })
      const hiddenBody1 = await pm1.page.locator('body').innerText()
      ctx.check('授予部分披露后直访未披露 cPrivate 工单详情仍返回 hidden（05_004）且不泄露单号与详情', (await pm1.page.locator('[data-test="portal-detail-status"]').count()) === 0 && (await pm1.page.locator('[data-test="portal-messages-card"]').count()) === 0 && !hiddenBody1.includes(tPriv.ticket_no), { hasStatus: (await pm1.page.locator('[data-test="portal-detail-status"]').count()) > 0 })
      ctx.check('UI-05-01 / UI-05-03 无导出按钮', (await countExportButtons(pm1.page)).length === 0)

      // CSRF 内存令牌不落 localStorage
      const csrfInStorage = await pm1.page.evaluate(() => Object.keys(localStorage).filter((k) => /csrf/i.test(k)).length)
      ctx.check('门户 CSRF 令牌仅内存保存（localStorage 无任何 csrf 键）', csrfInStorage === 0, { csrfInStorage })

      // H5 移动端 390px 适配与 SSR HTML/no-store/noindex
      await pm1.page.setViewportSize({ width: 390, height: 844 })
      await pm1.page.goto(`${ENV.webBase}/portal/tickets`, { waitUntil: 'networkidle' })
      const mInfo = await pm1.page.evaluate(() => ({ sw: document.documentElement.scrollWidth, iw: window.innerWidth }))
      ctx.check('H5（390×844）我的工单页面无横向溢出且表格/入口可用', mInfo.sw <= mInfo.iw + 2, mInfo)
      const htmlResp = await pm1.context.request.get(`${ENV.webBase}/portal/tickets`)
      const html = await htmlResp.text()
      ctx.check('登录门户页响应 Cache-Control=no-store 且 X-Robots-Tag=noindex（禁共享缓存与收录）', (htmlResp.headers()['cache-control'] || '').includes('no-store') && (htmlResp.headers()['x-robots-tag'] || '').includes('noindex'), { cc: htmlResp.headers()['cache-control'], xr: htmlResp.headers()['x-robots-tag'] })
      ctx.check('SSR 直出 HTML 源码包含页面结构与当前可见工单编号（非纯客户端空壳）', html.includes('data-ui-code="UI-05-01"') && html.includes(tDisc.ticket_no), { htmlLen: html.length })
      await pm1.page.setViewportSize({ width: 1440, height: 960 })
      await shot(pm1.page, '23-portal-list-with-disclosure')
    } finally {
      await pm1.context.close()
    }

    // 3. 跨客户隔离：custBadmin（custB 管理员）列表不见 custA 工单、直访 custA 工单详情隐藏
    const pb = await portalContextWithPage(F.browser, 'custBadmin', F)
    try {
      await pb.page.goto(`${ENV.webBase}/portal/tickets`, { waitUntil: 'networkidle' })
      await pb.page.waitForTimeout(800)
      const pageText = await pb.page.locator('body').innerText()
      ctx.check('跨客户管理员列表完全不包含 custA 工单号', !pageText.includes(tDisc.ticket_no) && !pageText.includes(tPriv.ticket_no))
      await pb.page.goto(`${ENV.webBase}/portal/tickets/${tDisc.id}`, { waitUntil: 'networkidle' })
      await pb.page.locator('[data-test="portal-detail-hidden"]').waitFor({ state: 'visible' })
      ctx.check('跨客户成员直访 custA 工单详情显示 portal-detail-hidden（跨客户隔离）', true)
    } finally {
      await pb.context.close()
    }

    // 4. 门户身份边界：员工 Cookie 调门户 BFF 被 BFF 拒绝；未登录访问 /portal/tickets 重定向登录页
    const staffPortal = await api(F.ctx.svc, 'GET', '/api/portal/tickets', { base: ENV.webBase })
    ctx.check('员工会话调用客户门户工单列表被 BFF 拒绝（401/403）且绝不泄露客户工单', (staffPortal.status === 401 || staffPortal.status === 403), { status: staffPortal.status })
    const anon = await F.browser.newContext()
    const anonPage = await anon.newPage()
    await anonPage.goto(`${ENV.webBase}/portal/tickets`, { waitUntil: 'networkidle' })
    ctx.check('未登录访问 /portal/tickets 跳转客户登录页（带 return_path）', new URL(anonPage.url()).pathname === '/portal/login', anonPage.url())
    await anon.close()
  })

  await runScenario('S-POR-SITE-ADMISSION', '站点准入与跨站隔离：未授权站点登录 403；siteB 提交工单 site_id=siteB；siteA 会话不可见 siteB 工单，切换 siteB 会话可见', {
    uiCodes: ['UI-05-01', 'UI-05-02', 'UI-05-03'],
    kind: '门户站点准入',
  }, async (ctx) => {
    // 1. custsiteB 仅绑定 siteB：用 siteA 登录被 403 站点未授权拒绝
    const badSiteLogin = await tryRealmLogin(F.browser, { realm: 'customer', login: F.members.custsiteB.login, siteId: F.sites.siteA })
    ctx.check('成员尝试以未绑定站点 siteA 登录返回 403 站点未授权（登录准入拦截）', badSiteLogin.status === 403 && badSiteLogin.body.includes('站点未授权'), { status: badSiteLogin.status, body: badSiteLogin.body.slice(0, 160) })

    // 2. custsiteB 使用合法 siteB 登录并在门户提交工单 → t.site_id = siteB
    const ctxB = await portalContextWithPage(F.browser, 'custsiteB', F, { siteId: F.sites.siteB })
    let tSiteB
    try {
      await ctxB.page.goto(`${ENV.webBase}/portal/tickets/new`, { waitUntil: 'networkidle' })
      await ctxB.page.locator('[data-test="portal-new-category"]').fill(catBug.id)
      await ctxB.page.locator('[data-test="portal-new-title"]').fill(`站点B门户提交工单-${F.runTag}`)
      await ctxB.page.locator('[data-test="portal-new-details"]').fill('此工单由仅在站点B有成员资格的门户成员在站点B会话下提交。')
      await ctxB.page.locator('[data-test="portal-new-urgency"]').selectOption('普通')
      await ctxB.page.locator('[data-test="portal-new-submit"]').click()
      await ctxB.page.locator('[data-test="portal-create-success"]').waitFor({ state: 'visible', timeout: 12000 })
      const no = (await ctxB.page.locator('[data-test="portal-created-no"]').innerText()).trim()
      const row = JSON.parse(sql(`SELECT jsonb_build_object('id', id, 'ticket_no', ticket_no, 'site_id', site_id, 'status', status) FROM svc_ticket WHERE ticket_no='${escapeSql(no)}'`))
      tSiteB = row
      ctx.check('UI-05-02 在 siteB 会话下提交成功，服务端写入工单 site_id=siteB', row.site_id === F.sites.siteB && row.status === 'new', row)

      await ctxB.page.goto(`${ENV.webBase}/portal/tickets/${row.id}`, { waitUntil: 'networkidle' })
      await ctxB.page.locator('[data-test="portal-ticket-detail-page"]').waitFor({ state: 'visible', timeout: 10000 })
      ctx.check('提交人本人在 siteB 会话可查看该工单详情', true)

      // 同一 siteB 会话访问 siteA 专属工单 → 站点不可见（先造一张 siteA 专属门户工单）
      const ctxAdminA = await portalContextWithPage(F.browser, 'custadmin', F, { siteId: F.sites.siteA })
      try {
        const tA = await makeStaffTicket(F.ctx.svc, { customerId: custA.id, contactId: custA.contactId, categoryId: catBug.id, title: `仅siteA可见工单-${F.runTag}` })
        sql(`UPDATE svc_ticket SET site_id = '${F.sites.siteA}' WHERE id = '${tA.id}'`)
        // siteB 会话访问 siteA 工单：custsiteB 非提交人非 admin → hidden；同时用同客户 admin 在 siteB 会话验证站点硬隔离优先于 admin
        await ctxB.page.goto(`${ENV.webBase}/portal/tickets/${tA.id}`, { waitUntil: 'networkidle' })
        await ctxB.page.locator('[data-test="portal-detail-hidden"]').waitFor({ state: 'visible' })
        ctx.check('siteB 会话直访 siteA 站点工单详情被站点隔离拦截（portal-detail-hidden）', true)
        void ctxAdminA
      } finally {
        await ctxAdminA.context.close()
      }

      // siteB 会话访问属于 siteB 的工单：同客户 custadmin 若当前会话在 siteA 则不可见，切到 siteB 会话即可见
      const adminSiteA = await realmLogin(F.browser, { realm: 'customer', login: F.members.custadmin.login, siteId: F.sites.siteA })
      const apiA = await api(adminSiteA, 'GET', `/api/portal/tickets/${tSiteB.id}`, { base: ENV.webBase })
      ctx.check('即使客户 admin 角色，在 siteA 会话访问 siteB 工单详情也被站点硬隔离拒绝（05_004_TICKET_HIDDEN）', apiA.status === 422 && apiA.json?.code === '05_004_TICKET_HIDDEN', { status: apiA.status, code: apiA.json?.code })
      await adminSiteA.close()

      const adminSiteB = await realmLogin(F.browser, { realm: 'customer', login: F.members.custadmin.login, siteId: F.sites.siteB })
      const apiB = await api(adminSiteB, 'GET', `/api/portal/tickets/${tSiteB.id}`, { base: ENV.webBase })
      ctx.check('切换登录到被授权的 siteB 会话后，同一张 siteB 工单详情恢复正常可见（200）', apiB.status === 200, { status: apiB.status })
      await adminSiteB.close()
      await shot(ctxB.page, '24-portal-site-isolation')
    } finally {
      await ctxB.context.close()
    }
  })

  await runScenario('S-POR-UI02-NEW', 'UI-05-02 提交报障：本地字段/凭据校验、本人提交可见、无假分类/资产下拉、网络未确认用原幂等键重试绝不重复建单、CSRF/幂等头核验', {
    uiCodes: ['UI-05-02', 'UI-05-01'],
    kind: '门户提交/幂等与防重',
  }, async (ctx) => {
    // 使用非 admin 成员 custsub 提交（无披露但提交人本人可在 UI-05-01 列表看到，验证 submitter_id 本人可见规则）
    const ps = await portalContextWithPage(F.browser, 'custsub', F)
    try {
      await ps.page.goto(`${ENV.webBase}/portal/tickets/new`, { waitUntil: 'networkidle' })
      ctx.check('UI-05-02 无假分类下拉（如实说明分类由服务顾问提供）且无导出按钮', (await ps.page.locator('[data-test="portal-new-category"]').getAttribute('placeholder')).includes('分类') && (await countExportButtons(ps.page)).length === 0)
      const slaText = await ps.page.locator('aside').innerText()
      ctx.check('UI-05-02 页面展示 SLA 承诺与自动关闭/7 日重开规则说明', slaText.includes('09:00–18:00') && slaText.includes('80%') && slaText.includes('3 个工作日') && slaText.includes('7'))

      // 本地空表单拦截
      await ps.page.locator('[data-test="portal-new-submit"]').click()
      await ps.page.locator('[data-test="portal-create-local-errors"]').waitFor({ state: 'visible' })
      const localErrText = await ps.page.locator('[data-test="portal-create-local-errors"]').innerText()
      const createW0 = ps.page.__reqLog.writes.filter((w) => w.method === 'POST' && w.url.includes('/api/portal/tickets')).length
      ctx.check('空表单本地校验拦截（提示标题/详情/分类）且零 POST 发出', localErrText.includes('标题') && createW0 === 0, localErrText)

      // 凭据检测拦截
      await ps.page.locator('[data-test="portal-new-category"]').fill(catBug.id)
      await ps.page.locator('[data-test="portal-new-title"]').fill('凭证拦截测试工单')
      await ps.page.locator('[data-test="portal-new-details"]').fill('测试 token=abcdef123456 是否被拦截')
      await ps.page.locator('[data-test="portal-new-submit"]').click()
      await ps.page.waitForTimeout(400)
      const credErr = await ps.page.locator('[data-test="portal-create-local-errors"]').innerText()
      const createW1 = ps.page.__reqLog.writes.filter((w) => w.method === 'POST' && w.url.includes('/api/portal/tickets')).length
      ctx.check('详情含 token= 被本地凭据规则拦截且零 POST 发出', credErr.includes('凭据') && createW1 === 0, credErr)

      // 网络未确认（服务端已落库但响应链路中断）→ uncertainFailure → 原幂等键重试不重复建单
      const dupTitle = `幂等防重客户提交-${F.runTag}`
      await ps.page.locator('[data-test="portal-new-title"]').fill(dupTitle)
      await ps.page.locator('[data-test="portal-new-details"]').fill('第一次提交服务端已接收并落库，但客户端模拟网络中断未收到响应；点击原幂等键重试须返回同一工单。')
      await ps.page.locator('[data-test="portal-new-urgency"]').selectOption('较高')

      let interceptedFirst = false
      const seenKeys = []
      ps.page.on('request', (req) => {
        if (req.method() === 'POST' && req.url().endsWith('/api/portal/tickets')) {
          seenKeys.push(req.headers()['idempotency-key'] || '')
        }
      })
      const createRouteMatcher = (url) => new URL(url).pathname === '/api/portal/tickets'
      await ps.page.route(createRouteMatcher, async (route) => {
        if (route.request().method() !== 'POST') return route.continue()
        if (!interceptedFirst) {
          interceptedFirst = true
          await route.fetch() // 请求真实到达 Nuxt BFF 与 hope-api，服务端完成建单与幂等登记
          await route.abort('failed') // 模拟响应回传途中网络断开，浏览器拿到网络错误（st=0）
          return
        }
        return route.continue()
      })

      await ps.page.locator('[data-test="portal-new-submit"]').click()
      await ps.page.locator('[data-test="portal-create-server-error"]').waitFor({ state: 'visible', timeout: 12000 })
      await ps.page.locator('[data-test="portal-create-retry-same"]').waitFor({ state: 'visible' })
      const successHiddenOnUncertain = !(await ps.page.locator('[data-test="portal-create-success"]').isVisible().catch(() => false))
      const countAfterDrop = Number(sql(`SELECT count(*) FROM svc_ticket WHERE title = '${escapeSql(dupTitle)}'`))
      ctx.check('首次请求服务端已落库（1 单）但响应丢失时 UI 诚实显示「结果未确认」及原幂等键重试按钮（绝不伪造成功）', successHiddenOnUncertain && countAfterDrop === 1, { countAfterDrop })
      await shot(ps.page, '25-portal-new-uncertain-network')

      await ps.page.locator('[data-test="portal-create-retry-same"]').click()
      await ps.page.locator('[data-test="portal-create-success"]').waitFor({ state: 'visible', timeout: 12000 })
      const createdNo = (await ps.page.locator('[data-test="portal-created-no"]').innerText()).trim()
      const countAfterRetry = Number(sql(`SELECT count(*) FROM svc_ticket WHERE title = '${escapeSql(dupTitle)}'`))
      const dbNo = sql(`SELECT ticket_no FROM svc_ticket WHERE title = '${escapeSql(dupTitle)}' LIMIT 1`)
      ctx.check('点击「用原幂等键重试」成功展示首次已创建的同一工单号，DB 仍只有 1 张工单（零重复建单）', countAfterRetry === 1 && createdNo === dbNo, { countAfterRetry, createdNo, dbNo })
      ctx.check('两次提交请求的 Idempotency-Key 完全一致（网络重试复用同一幂等键）', seenKeys.length === 2 && Boolean(seenKeys[0]) && seenKeys[0] === seenKeys[1], { seenKeys })
      await ps.page.unroute(createRouteMatcher)

      // 校验浏览器真实写请求头：CSRF、Idempotency-Key、If-Match
      const portalCreateWrites = ps.page.__reqLog.writes.filter((w) => w.method === 'POST' && w.url.includes('/api/portal/tickets'))
      const allHaveHeaders = portalCreateWrites.length >= 2 && portalCreateWrites.every((w) => w.headers.csrf && w.headers.idem && w.headers.ifMatch)
      ctx.check('门户浏览器写请求统一携带内存 CSRF 令牌、Idempotency-Key 与 If-Match 头', allHaveHeaders, portalCreateWrites.map((w) => w.headers))

      // 成功后跳转详情入口 + 本人提交在 UI-05-01 列表可见
      await ps.page.locator('[data-test="portal-create-another"]').click()
      await ps.page.locator('[data-test="portal-create-form"]').waitFor({ state: 'visible' })
      ctx.check('点击「再提交一单」重置表单并保留在提交页', (await ps.page.locator('[data-test="portal-new-title"]').inputValue()) === '')

      await ps.page.goto(`${ENV.webBase}/portal/tickets`, { waitUntil: 'networkidle' })
      await ps.page.locator(`[data-test="portal-ticket-row-${createdNo}"]`).waitFor({ state: 'visible', timeout: 10000 })
      ctx.check('非 admin 成员无任何披露时，本人提交的工单在 UI-05-01 列表可见（submitter_id 本人准入规则）', true)
      await shot(ps.page, '26-portal-new-success-and-list')
    } finally {
      await ps.context.close()
    }
  })
}
