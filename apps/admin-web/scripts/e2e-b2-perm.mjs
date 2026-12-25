import {
  api,
  apiOrThrow,
  clickByTest,
  shot,
  sql,
  uiLogin,
  loginWithSite,
  listRecordsAny,
  getRecordAny,
} from './e2e-b2-helpers.mjs'

/**
 * E2E-33：迁移 0010（B2-QA-01）角色最小权限收敛与 328fef7（B2-QA-04）强制 If-Match 前端适配闭环。
 * 全部走真实 HTTP 与 Chrome UI，不使用任何 HTTP 拦截/mock。
 */
export async function runPermissionAndIfMatchScenario({ runScenario, adminContext, adminPage, browser, state, fixtures }) {
  const S = state

  await runScenario('E2E-33', '权限收敛最小角色验证（纯 org_admin/site_operator/销售主管团队范围）与菜单按钮无误禁用 + 强制 If-Match 428/412 与 UI 412 双栏对照闭环', {
    uiCodes: ['权限与隔离（B2-QA-01/04，迁移 0010，TECH §14.8）'],
    mode: '真实角色 HTTP 正负向 + 真实浏览器路由守卫/页面渲染 + 真实版本并发 412 对照与 428 拒绝',
    fixturesUsed: ['组织汇报关系与 admin 显式角色绑定夹具（见 setupCrmActors 登记）', '非团队私海测试客户归属夹具（仅作范围测试输入）'],
  }, async (c) => {
    fixtures.push({
      type: '非团队客户 owner 归属 SQL 夹具',
      reason: '为构造「非 mgr 下属（outside 范围）私海客户」以验证 sales_manager self_and_subordinates 范围，将测试专用客户 owner_id 指定为纯 org_admin 对照员工（仅作只读范围测试输入，业务接口鉴权全部真实执行）',
    })

    // ---------------- 1. 纯 org_admin（未加绑 sales_manager）默认 CRM/desk 拒绝，B1 站点保留 ----------------
    const paCtx = S.pureAdminUI.context
    const paPage = S.pureAdminUI.page
    const [paCust, paLead, paTodos, paSite] = await Promise.all([
      api(paCtx, 'GET', '/api/v1/staff/records/crm-customer'),
      api(paCtx, 'GET', '/api/v1/staff/records/crm-lead'),
      api(paCtx, 'GET', '/api/v1/staff/desk/todos'),
      api(paCtx, 'GET', '/api/v1/staff/records/cms-site'),
    ])
    c.check(
      '纯 org_admin 默认最小权限：客户/线索/desk 待办接口均 403，B1 cms-site 站点接口 200 保留（迁移 0010）',
      paCust.status === 403 && paLead.status === 403 && paTodos.status === 403 && paSite.status === 200,
      `crmCustomer=${paCust.status}, crmLead=${paLead.status}, deskTodos=${paTodos.status}, cmsSite=${paSite.status}`,
    )

    // 纯 org_admin UI：直输 /crm/customers 被路由守卫到 /403 且 0 次业务请求；进入 /cms/sites 正常不报错（不误禁用 CMS 权限）
    let crmCustPageReqs = 0
    const onCrmCust = (req) => { if (req.url().includes('/api/v1/staff/records/crm-customer')) crmCustPageReqs += 1 }
    paPage.on('request', onCrmCust)
    await paPage.goto('/crm/customers', { waitUntil: 'networkidle' })
    await paPage.waitForURL((u) => u.pathname.includes('/403'), { timeout: 10000 }).catch(() => {})
    await paPage.waitForTimeout(300)
    paPage.off('request', onCrmCust)
    c.check('纯 org_admin 直输 CRM 路由被前端按 me.permissions 裁剪到 /403 且零业务请求', paPage.url().includes('/403') && crmCustPageReqs === 0, `url=${paPage.url()}, bizReqs=${crmCustPageReqs}`)

    await paPage.goto('/cms/sites', { waitUntil: 'networkidle' })
    const paSiteOk = paPage.url().includes('/cms/sites') && (await paPage.locator('body').innerText()).includes('站点管理')
    c.check('纯 org_admin 仍拥有的站点管理页面 UI 正常渲染不误禁用', paSiteOk && !paPage.url().includes('/403'), `url=${paPage.url()}`)

    // ---------------- 2. 显式授权的 admin 与被收敛的 sales_manager 团队范围 ----------------
    const adminCustList = await api(adminContext, 'GET', '/api/v1/staff/records/crm-customer')
    c.check('显式加绑 sales_manager 后 admin 可调 CRM 客户列表 200（显式授权路径有效、前端规则未误禁用）', adminCustList.status === 200, `status=${adminCustList.status}`)

    const custAMgrView = await api(S.mgrUI.context, 'GET', `/api/v1/staff/records/crm-customer/${S.customerAId}`)
    c.check('sales_manager（mgr）可正常读取下属 salesA 负责的客户（self_and_subordinates 团队范围内可用）', custAMgrView.status === 200, `status=${custAMgrView.status}`)

    // 非团队外部客户（owner 为非 mgr 下属的员工）
    const outCustRes = await apiOrThrow(adminContext, 'POST', '/api/v1/staff/customers', {
      body: { name: `非本团队范围客户-${S.rs}`, kind: 'enterprise', source: '范围负向夹具' },
    })
    const outCustId = outCustRes.customer_id || outCustRes.id
    sql(`UPDATE crm_customer SET owner_id='${S.pureOrgAdmin.employeeId}', ownership='private' WHERE id='${outCustId}'`)
    const mgrOutDetail = await api(S.mgrUI.context, 'GET', `/api/v1/staff/records/crm-customer/${outCustId}`)
    const mgrCustList = await listRecordsAny(S.mgrUI.context, 'crm-customer')
    c.check('sales_manager 跨团队隔离：非下属负责的客户直读详情 403 且列表不含（不再全企业 all_authorized）', mgrOutDetail.status === 403 && !mgrCustList.some((x) => x.id === outCustId), `detailHTTP=${mgrOutDetail.status}, inList=${mgrCustList.some((x) => x.id === outCustId)}`)

    // 强制转移：未授予 crm_sensitive 的 mgr 403；显式授予的 admin 可成功转交并转回
    const mgrTransfer = await api(S.mgrUI.context, 'POST', `/api/v1/staff/customers/${S.customerAId}/transfer`, {
      body: { employee_id: S.salesB.employeeId, reason: '未授予敏感转移权限验证' },
    })
    const adminTransfer = await api(adminContext, 'POST', `/api/v1/staff/customers/${S.customerAId}/transfer`, {
      body: { employee_id: S.salesB.employeeId, reason: '显式授予 crm_sensitive 后的转交验证' },
    })
    let adminBack = { status: 0 }
    if (adminTransfer.status === 200) {
      adminBack = await api(adminContext, 'POST', `/api/v1/staff/customers/${S.customerAId}/transfer`, {
        body: { employee_id: S.salesA.employeeId, reason: '恢复客户负责人为销售甲' },
      })
    }
    c.check('客户强制转移显式权限控制：默认未授予的 mgr 转交 403，显式授予 crm_sensitive 的 admin 转交 200 并可转回', mgrTransfer.status === 403 && adminTransfer.status === 200 && adminBack.status === 200, `mgrHTTP=${mgrTransfer.status}, adminHTTP=${adminTransfer.status}, backHTTP=${adminBack.status}`)
    await shot(adminPage, '59-admin-explicit-crm-permission-granted.png')

    // ---------------- 3. site_operator 最小权限与 require_site 站点绑定（本站功能不误禁用） ----------------
    const siteOpPlain = await uiLogin(browser, { login: S.siteOp.login, password: S.siteOp.password })
    const soNoSitePages = await api(siteOpPlain.context, 'GET', '/api/v1/staff/records/cms-page')
    const soNoSiteOnePage = await api(siteOpPlain.context, 'GET', `/api/v1/staff/records/cms-page/${S.homePageId}`)
    const soNoSiteSub = await api(siteOpPlain.context, 'GET', '/api/v1/staff/records/cms-submission')
    await siteOpPlain.context.close()
    const soListEmpty = soNoSitePages.status === 200 && ((soNoSitePages.data?.items || []).length === 0)
    // require_site 语义：列表逐对象过滤后无可见项返回 200 空集（零数据泄露），单条详情明确 403，未授权的原始留资接口 403
    c.check('site_operator 无站点范围会话：cms-page 列表 200 空集零泄露且单条详情因 require_site 返回 403、原始留资 cms-submission 403', soListEmpty && soNoSiteOnePage.status === 403 && soNoSiteSub.status === 403, `listHTTP=${soNoSitePages.status}(items=${soNoSitePages.data?.items?.length}), onePageHTTP=${soNoSiteOnePage.status}, subHTTP=${soNoSiteSub.status}`)

    const soBound = await loginWithSite(browser, { login: S.siteOp.login, password: S.siteOp.password, siteId: S.siteId })
    const soCtx = soBound.context
    const soPage = soBound.page
    const soPages200 = await api(soCtx, 'GET', '/api/v1/staff/records/cms-page')
    const soSub403 = await api(soCtx, 'GET', '/api/v1/staff/records/cms-submission')
    const soRel403 = await api(soCtx, 'GET', '/api/v1/staff/records/cms-release')
    const siteRow = (await listRecordsAny(adminContext, 'cms-site')).find((s) => s.id === S.siteId)
    const soCreateRel = await api(soCtx, 'POST', `/api/v1/staff/sites/${S.siteId}/releases`, {
      version: Number(siteRow?.row_version || 1),
      body: { versions: [], content_ids: [] },
    })
    c.check('site_operator 绑定当前站点后：本站 cms-page 列表 200 不误禁用，原始留资与发布列表/创建均 403 已收敛', soPages200.status === 200 && soSub403.status === 403 && soRel403.status === 403 && soCreateRel.status === 403, `page=${soPages200.status}, sub=${soSub403.status}, relList=${soRel403.status}, relCreate=${soCreateRel.status}`)

    const soMe = await apiOrThrow(soCtx, 'GET', '/api/v1/auth/me')
    const soApiIds = (soMe.permissions || []).map((p) => p.api_id)
    c.check('site_operator me.permissions 按最小权限投影（不含发布目录点 API-01-022/API-01-094），前端据此裁剪发布入口', !soApiIds.includes('API-01-022') && !soApiIds.includes('API-01-094'), `has022=${soApiIds.includes('API-01-022')}, has094=${soApiIds.includes('API-01-094')}`)

    await soPage.goto('/cms/pages', { waitUntil: 'networkidle' })
    const soPagesUiOk = soPage.url().includes('/cms/pages') && !soPage.url().includes('/403') && (await soPage.locator('body').innerText()).includes('页面及导航管理')
    c.check('site_operator 前端 UI 进入本站页面管理正常渲染（权限收紧未导致已有权限误禁用）', soPagesUiOk, `url=${soPage.url()}`)
    await shot(soPage, '60-site-operator-pages-scoped-ok.png')

    let soReleaseBizReqs = 0
    const onSoRel = (req) => { if (req.url().includes('/api/v1/staff/sites/') && req.url().includes('/releases')) soReleaseBizReqs += 1 }
    soPage.on('request', onSoRel)
    await soPage.goto('/cms/releases', { waitUntil: 'networkidle' })
    await soPage.waitForURL((u) => u.pathname.includes('/403'), { timeout: 10000 }).catch(() => {})
    await soPage.waitForTimeout(300)
    soPage.off('request', onSoRel)
    c.check('site_operator 直输发布页路由被前端按 me.permissions 拦截到 /403 且零发布写请求（正确裁剪而非误禁用）', soPage.url().includes('/403') && soReleaseBizReqs === 0, `url=${soPage.url()}, releaseReqs=${soReleaseBizReqs}`)
    await soCtx.close()

    // ---------------- 4. 强制 If-Match：HTTP 428/412 硬断言 + 真实版本推进下 UI 412 双栏对照与重试闭环 ----------------
    const dirIfRes = await apiOrThrow(adminContext, 'POST', `/api/v1/staff/sites/${S.siteId}/directories`, {
      body: { title: `IfMatch412验证栏目-${S.rs}`, position: 8888, terminal: 'pc' },
    })
    const dirIfId = dirIfRes.id

    // 428：原生 fetch 不带 If-Match 头
    const crFresh = await adminContext.request.get('/api/v1/auth/csrf')
    const crFreshJson = await crFresh.json().catch(() => ({}))
    const csrfToken = crFreshJson?.data?.csrf || adminContext.__csrfToken || ''
    const raw428 = await adminContext.request.fetch(`/api/v1/staff/actions/cms-directory/${dirIfId}/sm0107-1-a01`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Accept: 'application/json', ...(csrfToken ? { 'X-CSRF-Token': csrfToken } : {}), 'Idempotency-Key': `qa-ifmatch-428-${Date.now()}` },
      data: JSON.stringify({ reason: '测试缺失 If-Match 返回 428' }),
    })
    const raw428Json = await raw428.json().catch(() => ({}))
    const dirStillEnabled = await getRecordAny(adminContext, 'cms-directory', dirIfId)
    c.check('服务端强制 If-Match：动作请求不带 If-Match 头返回 428 VERSION_REQUIRED 且栏目状态未变（仍 enabled=true）', raw428.status() === 428 && raw428Json.code === 'VERSION_REQUIRED' && dirStillEnabled.enabled === true, `HTTP=${raw428.status()}, code=${raw428Json.code}, enabled=${dirStillEnabled.enabled}`)

    // 412：显式传过期版本号 999999
    const over412 = await api(adminContext, 'POST', `/api/v1/staff/actions/cms-directory/${dirIfId}/sm0107-1-a01`, {
      version: 999999,
      body: { reason: '测试过期 If-Match 返回 412' },
    })
    c.check('服务端强制 If-Match：过期版本 999999 返回 412 STALE_VERSION', over412.status === 412 && over412.json?.code === 'STALE_VERSION', `HTTP=${over412.status}, code=${over412.json?.code}`)

    // 前端 412 双栏对照：UI 先加载列表缓存 row_version=1，外部真实 PATCH 推进 row_version 到 2（不刷新 UI），再点 UI 停用
    const curDir = await getRecordAny(adminContext, 'cms-directory', dirIfId)
    await adminPage.goto(`/cms/pages?site=${S.siteId}`, { waitUntil: 'networkidle' })
    await adminPage.locator(`[data-test="dir-toggle-${dirIfId}"]`).waitFor({ state: 'visible', timeout: 10000 })
    const bump = await api(adminContext, 'PATCH', `/api/v1/staff/records/cms-directory/${dirIfId}`, {
      version: Number(curDir.row_version || 1),
      body: { position: 8889 },
    })
    if (bump.status !== 200) throw new Error(`外部推进栏目版本失败 HTTP ${bump.status}: ${bump.text}`)

    await clickByTest(adminPage, `dir-toggle-${dirIfId}`)
    await adminPage.locator('[data-test="dir-act-dialog"]').waitFor({ state: 'visible' })
    await clickByTest(adminPage, 'submit-dir-act')
    const conflictCard = adminPage.locator('[data-test="dir-act-dialog"] [data-test="version-conflict-card"]')
    await conflictCard.waitFor({ state: 'visible', timeout: 10000 })
    const stillEnabledAfter412 = await getRecordAny(adminContext, 'cms-directory', dirIfId)
    const cardText = await conflictCard.innerText()
    c.check('前端 412 走双栏对照卡片：旧版本提交触发 412 后弹窗内展示版本冲突对照卡片，且未盲覆盖写入状态', stillEnabledAfter412.enabled === true && cardText.includes('版本号'), `enabled=${stillEnabledAfter412.enabled}`)
    await shot(adminPage, '61-ui-412-version-conflict-double-column.png')

    // 点击「确认按服务端最新版本重新提交」-> retryTask 用最新版本号重发成功
    await clickByTest(adminPage, 'conflict-confirm-retry')
    let disabledOk = false
    for (let i = 0; i < 30; i += 1) {
      const r = await getRecordAny(adminContext, 'cms-directory', dirIfId)
      if (r.enabled === false) { disabledOk = true; break }
      await adminPage.waitForTimeout(200)
    }
    c.check('前端 412 双栏确认后按服务端最新版本号重发成功（栏目真实停用 enabled=false，版本递增不再 412）', disabledOk, `disabledOk=${disabledOk}`)
    await shot(adminPage, '62-ui-412-retry-succeeded.png')
  })
}
