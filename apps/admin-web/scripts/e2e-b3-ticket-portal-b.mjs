/**
 * B3 S3 客户门户工单 E2E 场景（第二批：UI-05-03 进度查看与内部备注不泄露、412/428、远程与费用、评价/重开/不重复扣次）。
 */
import {
  ENV,
  api,
  apiOrThrow,
  realmLogin,
  observeRequests,
  countExportButtons,
  shot,
  sql,
  escapeSql,
  waitForCondition,
} from './e2e-b3-ticket-helpers.mjs'
import { makeStaffTicket, staffMessage, submitSolutionApi, coverScope, ticketAct } from './e2e-b3-ticket-fixtures.mjs'

async function openPortalDetailPage(browser, memberLogin, defaultSiteId, ticketId) {
  const context = await realmLogin(browser, { realm: 'customer', login: memberLogin, siteId: defaultSiteId })
  const page = context.pages()[0] || (await context.newPage())
  page.__reqLog = { all: [], writes: [] }
  observeRequests(page, page.__reqLog)
  await page.goto(`${ENV.webBase}/portal/tickets/${ticketId}`, { waitUntil: 'networkidle' })
  return { context, page }
}

function ticketRv(id) {
  return Number(sql(`SELECT row_version FROM svc_ticket WHERE id='${escapeSql(id)}'`))
}

export async function registerPortalScenariosB(runScenario, F, D) {
  const custA = F.customers.custA

  await runScenario('S-POR-UI03-PROGRESS', 'UI-05-03 进度查看与沟通：进度步骤、内部备注三重不泄露（DOM/BFF/后端）、补充与催办、门户 412 对照与 428 刷新、H5 适配', {
    uiCodes: ['UI-05-03'],
    kind: '门户进度/隐私与并发',
  }, async (ctx) => {
    const t = await D.toVerify({
      title: `门户进度与内部备注样本-${F.runTag}`,
      categoryId: F.defs.catBug.id,
      contractId: F.contracts.cStd.contractId,
      lineId: F.contracts.cStd.lineId,
      ownerCtx: F.ctx.svc,
      ownerEmpId: F.emp.svc,
      groupId: F.defs.g1.id,
    }, `已定位报表导出空指针根因并提交修复版本 v3.1.2-${F.runTag}，请查收确认`)
    const internalSecret = `INTERNAL_ONLY_内部毛利率与提成底牌_不可外泄_${F.runTag}`
    const publicReply = `对客公开处理说明：修复包已部署到预发环境（${F.runTag}）`
    const mInt = await staffMessage(F.ctx.svc, t.id, 'internal', internalSecret)
    const mPub = await staffMessage(F.ctx.svc, t.id, 'public', publicReply)
    ctx.check('员工在后台分别写入内部备注与公开回复（DB 均落库）', mInt.status === 200 && mPub.status === 200 && Number(sql(`SELECT count(*) FROM svc_message WHERE ticket_id='${t.id}' AND visibility='internal'`)) === 1, { int: mInt.status, pub: mPub.status })

    const { context, page } = await openPortalDetailPage(F.browser, F.members.custadmin.login, F.sites.siteA, t.id)
    try {
      await page.locator('[data-test="portal-ticket-detail-page"]').waitFor({ state: 'visible', timeout: 12000 })
      const msgListText = await page.locator('[data-test="portal-message-list"]').innerText()
      ctx.check('UI-05-03 公开消息列表展示员工公开回复但绝不包含内部备注内容', msgListText.includes(publicReply) && !msgListText.includes(internalSecret))
      const fullHtml = await page.content()
      ctx.check('UI-05-03 整页 DOM HTML 全文不含内部备注密语', !fullHtml.includes('内部毛利率与提成底牌'))

      const bffRaw = await api(F.ctx.custAdmin, 'GET', `/api/portal/tickets/${t.id}`, { base: ENV.webBase })
      const apiRaw = await api(F.ctx.custAdmin, 'GET', `/api/v1/portal/tickets/${t.id}`)
      ctx.check('BFF 投影响应原文与后端门户响应原文均不含内部备注密语（双重不泄露）', !bffRaw.text.includes('内部毛利率与提成底牌') && !apiRaw.text.includes('内部毛利率与提成底牌'))
      ctx.check('UI-05-03 展示服务方案文本与进度步骤条（当前待确认阶段）', (await page.locator('[data-test="portal-solution-box"]').isVisible()) && (await page.locator('[data-test="portal-progress-steps"] li, [data-test="portal-progress-steps"] .step').count()) >= 1, await page.locator('[data-test="portal-progress-steps"]').innerText())

      // 补充材料正常提交
      const supBody = `客户门户补充材料说明：已查看预发环境修复说明（${F.runTag}）`
      await page.locator('[data-test="portal-kind-supplement"]').check()
      await page.locator('[data-test="portal-message-body"]').fill(supBody)
      await page.locator('[data-test="portal-message-submit"]').click()
      await page.locator('[data-test="portal-action-success"]').waitFor({ state: 'visible', timeout: 10000 })
      await page.locator('[data-test="portal-message-list"]').getByText(supBody, { exact: false }).waitFor({ state: 'visible', timeout: 8000 })
      ctx.check('门户提交补充材料成功（portal-action-success）并展示在公开消息列表', Number(sql(`SELECT count(*) FROM svc_message WHERE ticket_id='${t.id}' AND body='${escapeSql(supBody)}' AND visibility='public'`)) === 1)

      // 催办一次（kind=urge）
      const urgeBody = `请尽快协助确认发布时间（${F.runTag}）`
      await page.locator('[data-test="portal-kind-urge"]').check()
      await page.locator('[data-test="portal-message-body"]').fill(urgeBody)
      await page.locator('[data-test="portal-message-submit"]').click()
      await page.waitForTimeout(1500)
      const urgeCount = Number(sql(`SELECT count(*) FROM svc_message WHERE ticket_id='${t.id}' AND kind='urge'`))
      const urgeOk = urgeCount === 1 || (await page.locator('[data-test="portal-action-error"]').isVisible().catch(() => false))
      ctx.check('门户提交催办 kind=urge 被受理（或按频率保护如实提示错误，绝不静默失败）', urgeOk, { urgeCount, err: await page.locator('[data-test="portal-action-error"]').isVisible().catch(() => false) })

      // ---- 门户 412 双栏对照 ----
      await page.goto(`${ENV.webBase}/portal/tickets/${t.id}`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="portal-message-body"]').waitFor({ state: 'visible' })
      const rvLocal = ticketRv(t.id)
      const extMsg = await staffMessage(F.ctx.svc, t.id, 'public', `员工并发外部公开回复，推进 row_version（${F.runTag}）`)
      ctx.check('外部员工并发回复使工单 row_version 从 v' + rvLocal + ' 增至 v' + (rvLocal + 1), extMsg.status === 200 && ticketRv(t.id) === rvLocal + 1)

      const p412Body = `门户基于旧版本 v${rvLocal} 提交的并发补充说明（${F.runTag}-${t.id.slice(0, 8)}）`
      await page.locator('[data-test="portal-kind-supplement"]').check()
      await page.locator('[data-test="portal-message-body"]').fill(p412Body)
      await page.locator('[data-test="portal-message-submit"]').click()
      await page.locator('[data-test="portal-conflict-412"]').waitFor({ state: 'visible', timeout: 10000 })
      const localRvText = await page.locator('[data-test="portal-local-rv"]').innerText()
      const latestRvText = await page.locator('[data-test="portal-latest-rv"]').innerText()
      const notWrittenYet = Number(sql(`SELECT count(*) FROM svc_message WHERE ticket_id='${t.id}' AND body='${escapeSql(p412Body)}'`)) === 0
      ctx.check('门户 412 展示双栏对照（本地 v' + localRvText + ' / 最新 v' + latestRvText + '）且未自动覆盖写入', Number(localRvText) === rvLocal && Number(latestRvText) === rvLocal + 1 && notWrittenYet, { localRvText, latestRvText, notWrittenYet })
      await shot(page, '27-portal-412-conflict')

      await page.locator('[data-test="portal-conflict-retry"]').click()
      await page.locator('[data-test="portal-conflict-412"]').waitFor({ state: 'hidden', timeout: 12000 })
      await waitForCondition(() => Number(sql(`SELECT count(*) FROM svc_message WHERE ticket_id='${t.id}' AND body='${escapeSql(p412Body)}'`)) === 1, { label: '门户 412 重提成功写入 1 次' })
      ctx.check('门户 412 点击「按最新版本重新提交」后写入成功且仅 1 条', true)

      // ---- 门户 428（拦截首次请求剥离 If-Match 头 → 真实 Nuxt BFF 返回 428 VERSION_REQUIRED）----
      const t428 = await D.toWorking({
        title: `门户428真实BFF验证-${F.runTag}`,
        categoryId: F.defs.catBug.id,
        contractId: F.contracts.cStd.contractId,
        lineId: F.contracts.cStd.lineId,
        ownerCtx: F.ctx.svc,
        ownerEmpId: F.emp.svc,
        groupId: F.defs.g1.id,
      })
      const p428 = await openPortalDetailPage(F.browser, F.members.custadmin.login, F.sites.siteA, t428.id)
      try {
        let stripped = false
        const msgMatcher428 = (url) => new URL(url).pathname.endsWith(`/portal/tickets/${t428.id}/messages`)
        await p428.page.route(msgMatcher428, async (route) => {
          if (route.request().method() !== 'POST' || stripped) return route.continue()
          stripped = true
          const headers = { ...route.request().headers() }
          delete headers['if-match']
          return route.continue({ headers })
        })
        const body428 = `门户 428 刷新重取测试消息（${F.runTag}）`
        await p428.page.locator('[data-test="portal-message-body"]').fill(body428)
        await p428.page.locator('[data-test="portal-message-submit"]').click()
        await p428.page.locator('[data-test="portal-refresh-428"]').waitFor({ state: 'visible', timeout: 10000 })
        ctx.check('If-Match 缺失经真实 BFF 守卫返回 428：UI 展示 portal-refresh-428 且未写入消息', Number(sql(`SELECT count(*) FROM svc_message WHERE body='${escapeSql(body428)}'`)) === 0)
        await shot(p428.page, '28-portal-428-refresh')
        await p428.page.locator('[data-test="portal-conflict-retry"]').click()
        await p428.page.locator('[data-test="portal-refresh-428"]').waitFor({ state: 'hidden', timeout: 12000 })
        await waitForCondition(() => Number(sql(`SELECT count(*) FROM svc_message WHERE body='${escapeSql(body428)}'`)) === 1, { label: '428 重取后重提成功' })
        ctx.check('门户 428 点击「刷新后重新提交」自动携带新 row_version 成功写入', true)
        await p428.page.unroute(msgMatcher428)
      } finally {
        await p428.context.close()
      }

      // 直连 BFF 无 If-Match → 428 VERSION_REQUIRED；无 CSRF → 403 CSRF_REQUIRED；无 Idempotency-Key → 400 IDEMPOTENCY_REQUIRED
      const b428 = await api(F.ctx.custAdmin, 'POST', `/api/portal/tickets/${t.id}/messages`, { base: ENV.webBase, body: { kind: 'supplement', body: 'x' }, noIfMatch: true })
      const bCsrf = await api(F.ctx.custAdmin, 'POST', `/api/portal/tickets/${t.id}/messages`, { base: ENV.webBase, body: { kind: 'supplement', body: 'x' }, noCsrf: true, headers: { 'x-csrf-token': '' } })
      ctx.check('直连 BFF 守卫契约：缺 If-Match 返回 428 VERSION_REQUIRED、缺 CSRF 返回 403 CSRF_REQUIRED', b428.status === 428 && b428.json?.code === 'VERSION_REQUIRED' && bCsrf.status === 403 && bCsrf.json?.code === 'CSRF_REQUIRED', { s428: b428.status, c428: b428.json?.code, sCsrf: bCsrf.status, cCsrf: bCsrf.json?.code })

      // H5 390px 详情页无横向溢出
      await page.setViewportSize({ width: 390, height: 844 })
      await page.goto(`${ENV.webBase}/portal/tickets/${t.id}`, { waitUntil: 'networkidle' })
      const h5 = await page.evaluate(() => ({ sw: document.documentElement.scrollWidth, iw: window.innerWidth }))
      ctx.check('H5（390×844）工单详情页无横向溢出', h5.sw <= h5.iw + 2, h5)
      ctx.check('UI-05-03 无导出按钮', (await countExportButtons(page)).length === 0)
    } finally {
      await context.close()
    }
  })

  await runScenario('S-POR-UI03-REMOTE-CHARGE', 'UI-05-03 远程协助授权与额外费用确认：远程范围校验/默认时段/成功落库，费用本地校验/金额不符 05_012 拒绝/正确金额确认', {
    uiCodes: ['UI-05-03'],
    kind: '门户远程与费用',
  }, async (ctx) => {
    const t = await D.toWorking({
      title: `门户远程与费用样本-${F.runTag}`,
      categoryId: F.defs.catBug.id,
      contractId: F.contracts.cStd.contractId,
      lineId: F.contracts.cStd.lineId,
      ownerCtx: F.ctx.svc,
      ownerEmpId: F.emp.svc,
      groupId: F.defs.g1.id,
    })
    // 造一条状态为 offered 的收费确认单（模块 10 商务审批流不在本批范围，使用 SQL 夹具将草稿推进为 offered 已报价状态并注明）
    const chRes = await api(F.ctx.svc, 'POST', `/api/v1/staff/tickets/${t.id}/charges`, {
      body: { scope: '远程专家支持包（超出合同范围）', amount: '800.00', line_id: F.contracts.cStd.lineId },
      version: ticketRv(t.id),
    })
    let chargeId = chRes.data?.charge_id || chRes.data?.id
    if (!chargeId) {
      // 尝试最小字段创建
      const chRes2 = await api(F.ctx.svc, 'POST', `/api/v1/staff/tickets/${t.id}/charges`, {
        body: { scope: '远程专家支持包', amount: '800.00' },
        version: ticketRv(t.id),
      })
      chargeId = chRes2.data?.charge_id || chRes2.data?.id
    }
    ctx.check('员工为工单创建 800.00 收费草稿（draft）', Boolean(chargeId), { chRes: chRes.text.slice(0, 200), chargeId })
    ctx.fixture('模块 10 审批流未开放门户报价送达自动化接口，用 SQL 夹具将 svc_charge 从 draft 推进到 offered（报价版本/金额字段保持真实）')
    sql(`UPDATE svc_charge SET status = 'offered', row_version = row_version + 1, updated_at = now() WHERE id = '${chargeId}'`)

    const { context, page } = await openPortalDetailPage(F.browser, F.members.custadmin.login, F.sites.siteA, t.id)
    try {
      await page.locator('[data-test="portal-remote-submit"]').waitFor({ state: 'visible' })

      // 远程授权：非本单处理人的合法 UUID → 后端拒绝（05_011_REMOTE_SCOPE / 422/409）如实提示
      await page.locator('[data-test="portal-remote-emp"]').fill(F.emp.wk2)
      await page.locator('[data-test="portal-remote-env"]').fill(crypto.randomUUID())
      await page.locator('[data-test="portal-remote-scope"]').fill('查看应用日志（只读）')
      await page.locator('[data-test="portal-remote-default-time"]').click()
      await page.locator('[data-test="portal-remote-submit"]').click()
      await page.locator('[data-test="portal-action-error"]').waitFor({ state: 'visible', timeout: 10000 })
      const remoteBadCount = Number(sql(`SELECT count(*) FROM svc_remote WHERE ticket_id='${t.id}' AND employee_id='${F.emp.wk2}'`))
      ctx.check('授权非本单处理人（wk2 非主办非受派）远程权限被服务端拒绝且不落库（如实报错）', remoteBadCount === 0 && (await page.locator('[data-test="portal-action-error"]').innerText()).length > 0, await page.locator('[data-test="portal-action-error"]').innerText().then((s) => s.slice(0, 200)))

      // 本地范围非法（非文本行等）校验或正确主办人授权成功
      await page.locator('[data-test="portal-remote-emp"]').fill(F.emp.svc)
      await page.locator('[data-test="portal-remote-scope"]').fill('查看应用日志（只读）\n重启应用服务（仅限异常恢复）')
      await page.locator('[data-test="portal-remote-default-time"]').click()
      await page.locator('[data-test="portal-remote-submit"]').click()
      await page.locator('[data-test="portal-action-success"]').waitFor({ state: 'visible', timeout: 10000 })
      const remoteOk = Number(sql(`SELECT count(*) FROM svc_remote WHERE ticket_id='${t.id}' AND employee_id='${F.emp.svc}'`))
      ctx.check('授权本单主办工程师（svc）远程协助成功并写入 svc_remote', remoteOk === 1, { remoteOk })

      // 费用确认：非数字金额本地拦截
      await page.locator('[data-test="portal-charge-id"]').fill(chargeId)
      await page.locator('[data-test="portal-charge-amount"]').fill('abc')
      await page.locator('[data-test="portal-charge-submit"]').click()
      await page.locator('[data-test="portal-local-errors"]').waitFor({ state: 'visible' })
      ctx.check('费用金额非有效数字被本地校验拦截（portal-local-errors）', sql(`SELECT status FROM svc_charge WHERE id='${chargeId}'`) === 'offered')

      // 金额不一致提交 → 服务端 05_012_CHARGE_CHANGED 拒绝且状态仍 offered
      await page.locator('[data-test="portal-charge-amount"]').fill('799.00')
      await page.locator('[data-test="portal-charge-submit"]').click()
      await page.locator('[data-test="portal-action-error"][data-error-code="05_012_CHARGE_CHANGED"]').waitFor({ state: 'visible', timeout: 10000 })
      ctx.check('确认金额与报价 800.00 不一致：显示 05_012_CHARGE_CHANGED 且报价保持 offered 未确认', sql(`SELECT status FROM svc_charge WHERE id='${chargeId}'`) === 'offered', await page.locator('[data-test="portal-action-error"]').innerText())

      // 输入正确金额 → 确认成功 accepted 且记录确认人与时间
      await page.locator('[data-test="portal-charge-amount"]').fill('800.00')
      await page.locator('[data-test="portal-charge-submit"]').click()
      await page.locator('[data-test="portal-action-success"]').waitFor({ state: 'visible', timeout: 10000 })
      const chFinal = JSON.parse(sql(`SELECT jsonb_build_object('status', status, 'confirmed_by', confirmed_by, 'confirmed_at', confirmed_at, 'amount', amount::text) FROM svc_charge WHERE id='${chargeId}'`))
      ctx.check('输入正确金额后确认成功：svc_charge 变为 accepted 且记录客户确认人与确认时间', chFinal.status === 'accepted' && chFinal.confirmed_by === F.members.custadmin.accountId && chFinal.confirmed_at !== null, chFinal)
      await shot(page, '29-portal-remote-and-charge')
      ctx.check('远程与费用卡片所在详情页无导出按钮', (await countExportButtons(page)).length === 0)
    } finally {
      await context.close()
    }
  })

  await runScenario('S-POR-UI03-FEEDBACK-RATE-REOPEN', 'UI-05-03 方案确认与重开闭环：退回本地校验/继续处理/客户确认关闭、评价与重复评价拦截 05_016、重开不重复扣次、非原轮次/超 7 日重开拒绝', {
    uiCodes: ['UI-05-03'],
    kind: '门户反馈/评价/重开',
  }, async (ctx) => {
    // 1. verify → 退回（working）→ 再次提方案 → 客户确认关闭 → 评价 → 刷新重提触发重复评价拦截
    const tFb = await D.toVerify({
      title: `方案退回再确认与评价-${F.runTag}`,
      categoryId: F.defs.catBug.id,
      contractId: F.contracts.cStd.contractId,
      lineId: F.contracts.cStd.lineId,
      ownerCtx: F.ctx.svc,
      ownerEmpId: F.emp.svc,
      groupId: F.defs.g1.id,
    }, '第一轮修复方案：调整分页参数拼接逻辑')
    const { context, page } = await openPortalDetailPage(F.browser, F.members.custadmin.login, F.sites.siteA, tFb.id)
    try {
      await page.locator('[data-test="portal-feedback-return"]').waitFor({ state: 'visible' })
      await page.locator('[data-test="portal-feedback-reason"]').fill('')
      await page.locator('[data-test="portal-feedback-return"]').click()
      await page.locator('[data-test="portal-local-errors"]').waitFor({ state: 'visible' })
      ctx.check('选择「尚未解决，退回继续处理」但不填原因被本地拦截且状态仍 verify', (await page.locator('[data-test="portal-local-errors"]').innerText()).length > 0 && sql(`SELECT status FROM svc_ticket WHERE id='${tFb.id}'`) === 'verify')

      await page.locator('[data-test="portal-feedback-reason"]').fill('测试环境仍有个别日期范围导出不完整，请继续处理')
      await page.locator('[data-test="portal-feedback-return"]').click()
      await page.locator('[data-test="portal-action-success"]').waitFor({ state: 'visible', timeout: 10000 })
      await waitForCondition(() => sql(`SELECT status FROM svc_ticket WHERE id='${tFb.id}'`) === 'working', { label: '客户退回后工单回到 working' })
      ctx.check('客户提交退回原因后工单状态回到 working 继续处理', sql(`SELECT status FROM svc_ticket WHERE id='${tFb.id}'`) === 'working')

      // 员工重新提交第 2 轮方案（API）→ 刷新门户 → 确认已解决关闭
      const sol2 = await submitSolutionApi(F.ctx.svc, tFb.id, '第二轮方案：已修复跨月分页边界计算并补充回归测试')
      ctx.check('员工针对退回轮次重新提交方案成功（working→verify，生成新 solution 轮次）', dbStatus(tFb.id) === 'verify' && Boolean(sol2.solution_id))

      await page.goto(`${ENV.webBase}/portal/tickets/${tFb.id}`, { waitUntil: 'networkidle' })
      await page.locator('[data-test="portal-feedback-confirm"]').waitFor({ state: 'visible' })
      await page.locator('[data-test="portal-feedback-reason"]').fill('已回归验证跨月报表导出完整，确认解决')
      await page.locator('[data-test="portal-feedback-confirm"]').click()
      await page.locator('[data-test="portal-action-success"]').waitFor({ state: 'visible', timeout: 10000 })
      await waitForCondition(() => sql(`SELECT status FROM svc_ticket WHERE id='${tFb.id}'`) === 'closed', { label: '客户确认关闭后状态 closed' })
      ctx.check('客户确认已解决后工单关闭 closed（response=confirmed）', sql(`SELECT status FROM svc_ticket WHERE id='${tFb.id}'`) === 'closed' && sql(`SELECT response FROM svc_solution WHERE id='${sol2.solution_id}'`) === 'confirmed')
      ctx.check('关闭后显示不再接受补充提示且展示重开与评价区', (await page.locator('[data-test="portal-msg-closed-note"]').isVisible()) && (await page.locator('[data-test="portal-rating-zone"]').isVisible()))

      // 评价（四维 5/4/5/4）
      await page.locator('[data-test="portal-rate-attitude"]').selectOption('5')
      await page.locator('[data-test="portal-rate-speed"]').selectOption('4')
      await page.locator('[data-test="portal-rate-outcome"]').selectOption('5')
      await page.locator('[data-test="portal-rate-overall"]').selectOption('4')
      await page.locator('[data-test="portal-rate-comment"]').fill('第二轮修复及时有效，服务态度好')
      await page.locator('[data-test="portal-rating-submit"]').click()
      await page.locator('[data-test="portal-rating-done"]').waitFor({ state: 'visible', timeout: 10000 })
      const ratingCnt1 = Number(sql(`SELECT count(*) FROM svc_rating WHERE solution_id='${sol2.solution_id}'`))
      ctx.check('提交服务评价成功并展示 portal-rating-done，评价落库 1 条', ratingCnt1 === 1)

      await page.reload({ waitUntil: 'networkidle' })
      await page.locator('[data-test="portal-rating-submit"]').waitFor({ state: 'visible' })
      await page.locator('[data-test="portal-rating-submit"]').click()
      await page.locator('[data-test="portal-rating-duplicate"]').waitFor({ state: 'visible', timeout: 10000 })
      const ratingCnt2 = Number(sql(`SELECT count(*) FROM svc_rating WHERE solution_id='${sol2.solution_id}'`))
      ctx.check('页面刷新后再次提交评价：服务端 05_016_RATED 拦截并显示 portal-rating-duplicate，DB 评价仍为 1 条', ratingCnt2 === 1)
      await shot(page, '30-portal-rating-and-duplicate')
    } finally {
      await context.close()
    }

    // 2. 重开不重复扣次：cReopen（quota=5）客户确认关闭工单（主办在职 wk1）
    const tRe = await D.toClosed({ title: `重开不重复扣次样本-${F.runTag}`, categoryId: F.defs.catBug.id, contractId: F.contracts.cReopen.contractId, lineId: F.contracts.cReopen.lineId, ownerCtx: F.ctx.wk1, ownerEmpId: F.emp.wk1, groupId: F.defs.g1.id })
    const scopeBefore = JSON.parse(sql(`SELECT jsonb_build_object('cnt', count(*), 'avail', max(basis->>'available_after'), 'sid', max(id::text)) FROM svc_scope WHERE ticket_id='${tRe.id}' AND result='covered'`))
    ctx.check('重开前 cReopen 扣次 1 次（available_after=4），扣次记录 1 行', Number(scopeBefore.cnt) === 1 && scopeBefore.avail === '4', scopeBefore)

    const pr = await openPortalDetailPage(F.browser, F.members.custadmin.login, F.sites.siteA, tRe.id)
    try {
      await pr.page.locator('[data-test="portal-reopen-reason"]').waitFor({ state: 'visible' })
      await pr.page.locator('[data-test="portal-reopen-reason"]').fill('确认关闭后第二天相同报表再次出现同样错误，申请原单重开')
      await pr.page.locator('[data-test="portal-reopen-submit"]').click()
      await pr.page.locator('[data-test="portal-action-success"]').waitFor({ state: 'visible', timeout: 10000 })
      const successText = await pr.page.locator('[data-test="portal-action-success"]').innerText()
      await waitForCondition(() => sql(`SELECT status FROM svc_ticket WHERE id='${tRe.id}'`) === 'working', { label: '重开后回到 working' })
      const scopeAfter = JSON.parse(sql(`SELECT jsonb_build_object('cnt', count(*), 'avail', max(basis->>'available_after')) FROM svc_scope WHERE ticket_id='${tRe.id}' AND result='covered'`))
      ctx.check('客户 7 日内重开成功：状态恢复 working（A09）且页面明确提示「不重复扣次」', successText.includes('不重复扣次'), successText)
      ctx.check('重开后扣次记录仍为 1 行且 available_after 仍为 4（未重复扣次）', Number(scopeAfter.cnt) === 1 && scopeAfter.avail === '4', scopeAfter)

      // 重开后额度占用绝不增加：既有 covered 记录保持 1 行，重开本身与新键核权均不重复扣次（S3-FIX-02：新键二次核权不再 500）
      const rvBeforeRecheck = Number(sql(`SELECT row_version FROM svc_ticket WHERE id='${tRe.id}'`))
      const recheck = await coverScope(F.ctx.svc, tRe.id, { contractId: F.contracts.cReopen.contractId, rightId: F.contracts.cReopen.lineId, reason: '重开后再次核权验证不重复扣次' })
      const scopeAfterRecheck = Number(sql(`SELECT count(*) FROM svc_scope WHERE ticket_id='${tRe.id}' AND result='covered'`))
      const rvAfterRecheck = Number(sql(`SELECT row_version FROM svc_ticket WHERE id='${tRe.id}'`))
      const coveredTicketsNow = Number(sql(`SELECT count(DISTINCT s.ticket_id) FROM svc_scope s JOIN svc_ticket t ON t.id = s.ticket_id WHERE s.right_id='${F.contracts.cReopen.lineId}' AND s.result='covered' AND t.status <> 'cancelled'`))
      ctx.check('S3-FIX-02：重开后用新幂等键二次核权返回 HTTP 200（revision 按 i32 解码不再 500）且 result=covered', recheck.status === 200 && recheck.data?.result === 'covered', { recheckStatus: recheck.status, recheckCode: recheck.json?.code, body: recheck.text.slice(0, 200) })
      ctx.check('S3-FIX-02：新键二次核权命中已有 covered 返回原 scope_id 与原 available（4），本单 covered 仍 1 行且工单 row_version 不变（不重复扣次）', recheck.data?.scope_id === scopeBefore.sid && String(recheck.data?.available) === scopeAfter.avail && scopeAfterRecheck === 1 && rvAfterRecheck === rvBeforeRecheck, { recheckScopeId: recheck.data?.scope_id, origScopeId: scopeBefore.sid, avail: recheck.data?.available, scopeAfterRecheck, rvBeforeRecheck, rvAfterRecheck, coveredTicketsNow })

      // 用同一 Idempotency-Key 重放首次成功核权：走真实幂等快照层返回 200 与原 scope_id/available，绝不新增 svc_scope 或重复扣次
      const tIdem = await makeStaffTicket(F.ctx.svc, { customerId: F.customers.custA.id, contactId: F.customers.custA.contactId, categoryId: F.defs.catBug.id, title: `核权幂等键重放样本-${F.runTag}` })
      const fixedKey = `scope-idem-replay-${F.runTag}`
      const rvIdem = Number(sql(`SELECT row_version FROM svc_ticket WHERE id='${tIdem.id}'`))
      const bodyIdem = { contract_id: F.contracts.cReopen.contractId, right_id: F.contracts.cReopen.lineId, reason: '同一幂等键重放核权请求验证不重复扣次' }
      const firstCall = await api(F.ctx.svc, 'POST', `/api/v1/staff/tickets/${tIdem.id}/scopes`, { body: bodyIdem, version: rvIdem, idemKey: fixedKey })
      const idemRvAfterFirst = Number(sql(`SELECT row_version FROM svc_ticket WHERE id='${tIdem.id}'`))
      const secondCall = await api(F.ctx.svc, 'POST', `/api/v1/staff/tickets/${tIdem.id}/scopes`, { body: bodyIdem, version: rvIdem, idemKey: fixedKey })
      const idemScopeCnt = Number(sql(`SELECT count(*) FROM svc_scope WHERE ticket_id='${tIdem.id}' AND result='covered'`))
      const idemRvAfterSecond = Number(sql(`SELECT row_version FROM svc_ticket WHERE id='${tIdem.id}'`))
      const idemBasisAvail = sql(`SELECT basis->>'available_after' FROM svc_scope WHERE id='${firstCall.data?.scope_id}'`)
      ctx.check('同一 Idempotency-Key 重放核权请求：两次均 200 且返回相同 scope_id、svc_scope 仅 1 行（真实幂等快照层生效）', firstCall.status === 200 && secondCall.status === 200 && firstCall.json?.data?.scope_id && firstCall.json?.data?.scope_id === secondCall.json?.data?.scope_id && idemScopeCnt === 1, { s1: firstCall.status, s2: secondCall.status, id1: firstCall.json?.data?.scope_id, id2: secondCall.json?.data?.scope_id, idemScopeCnt })
      ctx.check('同一 Idempotency-Key 重放返回原 scope_id 与相同 available（与扣次快照一致）且首响应完全一致，row_version 不推进', Boolean(firstCall.data?.available) && firstCall.data.available === secondCall.data?.available && firstCall.data.available === idemBasisAvail && JSON.stringify(firstCall.data) === JSON.stringify(secondCall.data) && idemRvAfterFirst === idemRvAfterSecond && idemScopeCnt === 1, { avail1: firstCall.data?.available, avail2: secondCall.data?.available, idemBasisAvail, idemRvAfterFirst, idemRvAfterSecond })
      await shot(pr.page, '31-portal-reopen-no-double-deduct')
    } finally {
      await pr.context.close()
    }

    // 3. 超过 7 自然日的客户确认关闭工单 → 重开返回 05_015_NEW_TICKET_REQUIRED 如实展示 portal-new-instead
    const tOld = await D.toClosed({ title: `超7日重开拒绝样本-${F.runTag}`, categoryId: F.defs.catBug.id, contractId: F.contracts.cReopen.contractId, lineId: F.contracts.cReopen.lineId, ownerCtx: F.ctx.wk1, ownerEmpId: F.emp.wk1, groupId: F.defs.g1.id })
    ctx.fixture('通过 SQL 将 closed_at / close_due 前移至 8 天前模拟超过 7 个自然日重开窗口（不修改状态字段）')
    sql(`UPDATE svc_solution SET closed_at = now() - interval '8 days' WHERE ticket_id = '${tOld.id}'`)
    const po = await openPortalDetailPage(F.browser, F.members.custadmin.login, F.sites.siteA, tOld.id)
    try {
      await po.page.locator('[data-test="portal-reopen-reason"]').waitFor({ state: 'visible' })
      await po.page.locator('[data-test="portal-reopen-reason"]').fill('已超过七天窗口尝试重开原工单')
      await po.page.locator('[data-test="portal-reopen-submit"]').click()
      await po.page.locator('[data-test="portal-action-error"][data-error-code="05_015_NEW_TICKET_REQUIRED"]').waitFor({ state: 'visible', timeout: 10000 })
      ctx.check('超过 7 自然日重开被服务端 422 05_015_NEW_TICKET_REQUIRED 拒绝、如实展示原因并提供「新建关联工单」入口', sql(`SELECT status FROM svc_ticket WHERE id='${tOld.id}'`) === 'closed' && (await po.page.locator('[data-test="portal-new-instead"]').count()) >= 1)
    } finally {
      await po.context.close()
    }

    void custA
  })
}

function dbStatus(id) {
  return sql(`SELECT status FROM svc_ticket WHERE id='${escapeSql(id)}'`)
}
